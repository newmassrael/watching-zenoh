// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311ep — Layer M: active-scouting multicast loopback e2e.
//!
//! Exercises the full scout-initiator path end-to-end over a real UDP
//! multicast socket: `UdpDriver::bind_multicast` (join + loop) ->
//! `scout_emit` encode + multicast send -> `poll_event` recv -> Hello
//! decode in `record_hello_and_emit` -> discovered locator. A blind
//! "responder" socket models a peer replying with a Hello on the group.
//!
//! Opt-in only (`#[ignore]`, driven by `scripts/run-ci.sh --layer M` /
//! `WZ_RUN_LAYER_M=1`): multicast routing is environment-dependent (a
//! container without a multicast route on the default interface drops the
//! join), so this must not be a default-gate (no-flaky rule). The
//! deterministic FSM + encode/decode logic is covered without a socket by
//! the `scouting_glue` unit tests in the library crate.
//!
//! Gated on `scouting-active`: the whole file is empty under the default
//! feature set, so Layer C1's `cargo test --workspace` does not build it;
//! the Layer M lane builds it with `--features scouting-active`.
#![cfg(feature = "scouting-active")]

use std::net::Ipv4Addr;
use std::time::Duration;

use sce_forge_runtime::codec::Heap;
use tokio::net::UdpSocket;
use wz_codecs::hello::HelloOwned;
use wz_codecs::locator::LocatorOwned;
use wz_codecs::wire_const;
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_runtime_tokio::policy::MulticastLoopback;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::scouting_glue::{
    drive_scouting_until_resolved, HelloList, ScoutOutcome, ScoutRxIgnored, ScoutWindow,
};
use wz_runtime_tokio::{McastSocketConfig, UdpDriver};
use wz_session_core::scout_params::ScoutParams;

/// The `multicast-loopback` policy named `on`. Every test here has a scouter hear its own
/// host's group traffic, which the operating system's setting does not promise on every
/// host; upstream leaves it alone and wz's default is upstream's.
fn loopback_on() -> McastSocketConfig<'static> {
    McastSocketConfig {
        loopback: MulticastLoopback::On,
        // A scouting socket is not a link, which is all the policy governs
        // (`scouting_fanout` binds its own the same way).
        link_requires_iface: false,
        ..McastSocketConfig::of_policy(&wz_runtime_tokio::policy::SessionPolicy::defaults())
    }
}

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 224);
const PORT: u16 = 7446;
const PEER_LOCATOR: &str = "udp/127.0.0.1:7447";

/// The socket every test here sends its foreign datagrams from: a responder
/// answering a scout, or a stranger writing to the group.
///
/// Unpinned everywhere except Windows. There the operating system chooses the
/// egress interface at send time from among several multicast-capable ones, and
/// on a hosted runner a send has failed with `WSAENETUNREACH` (10051) at the
/// responder's own `send_to`, in the control arm of
/// `a_scouter_told_to_use_another_group_joins_that_group_and_only_that_group`:
/// the arm that sends to a group nobody has joined, which that arm's comment
/// calls harmless. Whether the missing member is the cause was not established;
/// what was observed is that the failing send is this helper socket's and not
/// wz's, and that the same run's OS probe sent unpinned, and pinned to the
/// default-route address, without error. Pinning the SENDER to the address a route
/// lookup returns takes the choice away from the OS and leaves what is under
/// test, the scouter's own socket, exactly as it was. It is an experiment that
/// only a Windows runner can judge: if the pin breaks an arm that passes today,
/// it is reverted.
async fn group_sender() -> UdpSocket {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .await
        .expect("bind ephemeral group sender");
    #[cfg(windows)]
    pin_egress_to_the_default_route(&sock);
    sock
}

/// Windows only: set the sender's multicast egress to the local address a route
/// lookup toward a documentation address returns (a UDP `connect` selects a
/// source and sends nothing). A host with no such route keeps the OS's choice,
/// which is the behaviour every other host has.
#[cfg(windows)]
fn pin_egress_to_the_default_route(sock: &UdpSocket) {
    let probe = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("bind route probe");
    if probe.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).is_err() {
        return;
    }
    let Ok(std::net::SocketAddr::V4(local)) = probe.local_addr() else {
        return;
    };
    socket2::SockRef::from(sock)
        .set_multicast_if_v4(local.ip())
        .expect("pin the sender's multicast egress to the default-route address");
}

/// Build a `[S_MID_HELLO|L][version][cbyte][zid][VLE 1][locator]` Hello
/// datagram carrying one locator (mirror of the layer3_hello wire shape).
fn craft_hello_datagram(locator: &str) -> Vec<u8> {
    let zid = vec![0x01, 0x02, 0x03];
    let cbyte = 0x01 | (((zid.len() as u8) - 1) << 4); // whatami=peer | zid_len_m1
    let owned: HelloOwned<Heap> = HelloOwned {
        version: 0x09,
        cbyte,
        zid: wz_session_core::codec_owned::owned_bytes(&zid).unwrap(),
        num_locators: Some(1).into(),
        locators: Some(wz_session_core::held_list::one_entry(LocatorOwned {
            locator_len: locator.len() as u64,
            locator: wz_session_core::codec_owned::owned_string(locator).unwrap(),
        }))
        .into(),
    };
    let body = owned
        .try_as_borrowed()
        .expect("borrowed projection of owned Hello")
        .encode_to_vec();

    let mut dgram = Vec::with_capacity(1 + body.len());
    dgram.push(wire_const::S_MID_HELLO | wire_const::FLAG_S_HELLO_L);
    dgram.extend_from_slice(&body);
    dgram
}

/// R2610 — the same Hello shape with NO locator: the L flag CLEAR and the body
/// carrying no list, which is how a peer says it advertised no address.
///
/// Built through the codec rather than by truncating the one above, because the
/// flag and the list are two spellings of one fact and bytes that disagree
/// decode to a shape no scouting window ever observes.
fn craft_locator_less_hello(zid: &[u8]) -> Vec<u8> {
    let owned: HelloOwned<Heap> = HelloOwned {
        version: 0x09,
        cbyte: 0x01 | (((zid.len() as u8) - 1) << 4),
        zid: wz_session_core::codec_owned::owned_bytes(zid).unwrap(),
        num_locators: Default::default(),
        locators: Default::default(),
    };
    let body = owned
        .try_as_borrowed()
        .expect("borrowed projection of owned Hello")
        .encode_to_vec();

    let mut dgram = Vec::with_capacity(1 + body.len());
    dgram.push(wire_const::S_MID_HELLO);
    dgram.extend_from_slice(&body);
    dgram
}

/// R2610 — a Scout carrying `zid`, built through the codec.
///
/// By hand it decodes to `zid: None` — the id rides an `I` flag as well as the
/// `zid_len_m1` nibble — and every self-echo would then read as a stranger,
/// which is the discriminator these legs turn on.
fn craft_scout(zid: &[u8]) -> Vec<u8> {
    use wz_codecs::scout::Scout;

    let mut scout = Scout::new();
    scout.version = 0x09;
    scout.set_what(0x03);
    scout.set_i(true);
    scout.set_zid_len_m1((zid.len() - 1) as u8);
    scout.zid = Some(wz_codecs::Bytes::try_from(zid).unwrap()).into();
    let mut dgram = vec![wire_const::S_MID_SCOUT];
    dgram.extend_from_slice(&scout.encode_to_vec());
    dgram
}

/// How many times `want` occurs in an observed verdict list.
///
/// The legs below assert on COUNTS rather than on a vector in arrival order:
/// on a real group the ordering of our own looped-back Scout against a sender's
/// datagrams is the kernel's business, and an assertion on it would be pinning
/// the scheduler rather than the product.
fn verdicts(observed: &[ScoutRxIgnored], want: &ScoutRxIgnored) -> usize {
    observed.iter().filter(|seen| *seen == want).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn scout_discovers_peer_locator_over_multicast() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(scout_discovers_peer_locator_over_multicast),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // R2672 (item 774) — ITS OWN PORT, and this is the test the omission cost.
    // It used to bind the file-level `PORT`, which is the COMPILED-IN DEFAULT
    // that `honours_a_configured_scouting_socket`'s control arm deliberately
    // sprays a Hello at. Whenever the scheduler overlapped them this scout
    // resolved that Hello's locator instead of its own and the assertion failed
    // on a value that was never about this test. The control arm cannot move --
    // it must target the default or it passes vacuously -- so this one does.
    const PORT: u16 = 17452;

    // Scout side: bind the group port, join the group, loopback on.
    let mut driver = UdpDriver::bind_multicast(GROUP, PORT, loopback_on())
        .await
        .expect("bind multicast scouting link");
    let mut window = ScoutWindow::new(ScoutParams {
        what: 0x03, // ROUTER | PEER
        zid: Some([0xAA, 0xBB, 0xCC, 0xDD].into()),
        timeout_ms: 1000,
        // The implicit-scout arm: this e2e asserts ONE discovered locator.
        exit_on_first: true,
    });
    let mut hellos = HelloList::new();

    // Responder: an ephemeral socket (no group-port bind, so no
    // SO_REUSEADDR contention) that sends a Hello to the group once the
    // scout is in AwaitingHello.
    let responder = group_sender().await;
    let hello = craft_hello_datagram(PEER_LOCATOR);
    let responder_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        responder
            .send_to(&hello, (GROUP, PORT))
            .await
            .expect("responder send Hello to group");
    });

    let clock = TokioTime::new();
    let outcome = drive_scouting_until_resolved(
        &mut driver,
        &mut window,
        &mut hellos,
        &clock,
        Some(10_000), // iteration guard so a missing Hello cannot hang CI
        50,           // scheduler-tick cadence (ms); window itself is SCXML-owned
    )
    .await;

    responder_task.await.expect("responder task");

    assert_eq!(
        outcome,
        ScoutOutcome::Discovered(PEER_LOCATOR.to_string()),
        "scout should resolve the peer locator from the Hello"
    );
    let trace = window.trace();
    assert_eq!(trace.scout_emit, 1, "exactly one Scout emitted");
    assert_eq!(trace.record_hello, 1, "exactly one Hello recorded");
    assert_eq!(trace.tx_failed, 0, "multicast send succeeded");
}

/// R311y845 — a node told to look somewhere ELSE actually looks there, on the
/// wire.
///
/// This is the last mile of the `scouting/multicast/address` work, and the only
/// one a socket can witness. The config reader's tests prove the key parses and
/// survives a round trip; the demo's tests prove it reaches `--scout-addr`.
/// Neither can tell a node that JOINED the moved group from one that read the
/// key, reported it honoured, and stayed on `224.0.0.224` — which is exactly the
/// state wz was in before this round, and exactly what the operator cannot see.
///
/// Both arms use the SAME scouter, differing only in the group its responder
/// answers on:
///
///   POSITIVE — responder on the MOVED group -> discovered.
///   CONTROL  — responder on the DEFAULT group -> NOT discovered.
///
/// The control is what makes this a measurement rather than an observation. A
/// scouter that ignored the configured group and stayed on `224.0.0.224` would
/// pass the positive arm too, because the loopback host carries both groups —
/// so a positive-only test would report success for the very defect it is
/// supposed to catch. The control fails in that world, and only in that world.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn a_scouter_told_to_use_another_group_joins_that_group_and_only_that_group() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_scouter_told_to_use_another_group_joins_that_group_and_only_that_group),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    /// Deliberately NOT `224.0.0.224`, and a port that is not `7446`: a network
    /// that has moved its scouting socket has moved both, and pinning only the
    /// group would leave the port half untested.
    const MOVED_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 99);
    const MOVED_PORT: u16 = 7999;
    const MOVED_LOCATOR: &str = "udp/127.0.0.1:7448";

    // One scouting run against a responder that answers on `answer_on`. The
    // scouter ALWAYS joins the moved socket — that is the fact under test.
    async fn scout_with_responder_on(answer_on: (Ipv4Addr, u16)) -> ScoutOutcome {
        let mut driver = UdpDriver::bind_multicast(MOVED_GROUP, MOVED_PORT, loopback_on())
            .await
            .expect("bind the MOVED multicast scouting link");
        let mut window = ScoutWindow::new(ScoutParams {
            what: 0x03,
            zid: Some([0xAA, 0xBB, 0xCC, 0xDD].into()),
            timeout_ms: 500,
            exit_on_first: true,
        });
        let mut hellos = HelloList::new();

        let responder = group_sender().await;
        let hello = craft_hello_datagram(MOVED_LOCATOR);
        let responder_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            // A send to a group nobody joined is NOT an error — the datagram
            // leaves and is dropped — so the control arm's evidence is the
            // scout's silence, not a failed send.
            responder
                .send_to(&hello, answer_on)
                .await
                .expect("responder send Hello");
        });

        let clock = TokioTime::new();
        let outcome = drive_scouting_until_resolved(
            &mut driver,
            &mut window,
            &mut hellos,
            &clock,
            Some(10_000),
            50,
        )
        .await;
        responder_task.await.expect("responder task");
        outcome
    }

    // POSITIVE: the responder answers where the node was told to listen.
    assert_eq!(
        scout_with_responder_on((MOVED_GROUP, MOVED_PORT)).await,
        ScoutOutcome::Discovered(MOVED_LOCATOR.to_string()),
        "a scouter configured onto {MOVED_GROUP}:{MOVED_PORT} did not hear a Hello \
         sent to that group, so the configured socket never reached the join"
    );

    // CONTROL: the responder answers on zenoh's DEFAULT socket instead. A node
    // that honoured the configuration is not on that group and must hear
    // nothing.
    assert_eq!(
        scout_with_responder_on((GROUP, PORT)).await,
        ScoutOutcome::TimedOut,
        "a scouter configured onto {MOVED_GROUP}:{MOVED_PORT} still heard a Hello \
         sent to the DEFAULT {GROUP}:{PORT}, so it stayed on the compiled-in group \
         and the configured address changed nothing"
    );
}

/// R2610 — the `scouting-active` residual: every verdict the window records is
/// observed from a REAL group here, not from a scripted link.
///
/// ## What was only proven socket-free
///
/// `HelloList::ignored` and the conservation it satisfies —
/// `hellos + ignored == observed` — were witnessed by feeding a scripted list
/// into the drive loop. That grades the CLASSIFIER, and it cannot grade the two
/// halves that only a socket has: whether the datagrams reach the window at all,
/// and whether our own Scout comes back. `SelfEcho` in particular is a verdict
/// that exists BECAUSE wz asks for `IP_MULTICAST_LOOP`; a scripted list can
/// hand the loop a copy of our Scout whether or not the socket would ever
/// deliver one.
///
/// ## The five shapes, and where each comes from
///
/// Four are sent by a blind ephemeral socket on the group; the fifth is wz's
/// OWN Scout, which arrives because the scouting socket asked the kernel for
/// it. The window runs the SURVEY arm so one window can observe them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn every_datagram_from_a_real_group_lands_in_exactly_one_accumulator() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(every_datagram_from_a_real_group_lands_in_exactly_one_accumulator),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // Its own group port: the legs in this file run in one binary and a shared
    // port would let one leg's traffic answer another's window.
    // R2672 — moved out of the 74xx range: `multicast_pubsub_loopback.rs` also
    // binds 7450 on this group, and cargo runs test BINARIES concurrently, so
    // "one binary, one port" was never the whole rule.
    const PORT: u16 = 17453;
    const OUR_ZID: &[u8] = &[0xAA, 0xBB, 0xCC, 0xDD];

    let mut driver = UdpDriver::bind_multicast(GROUP, PORT, loopback_on())
        .await
        .expect("bind multicast scouting link");
    let mut window = ScoutWindow::new(ScoutParams {
        what: 0x03,
        zid: Some(
            wz_session_core::session_zid::SessionZid::new(OUR_ZID)
                .expect("a 1 to 16 byte zid, not all zero"),
        ),
        timeout_ms: 1500,
        // The survey arm: the window is closed by its deadline, so every
        // datagram below is observed by ONE window.
        exit_on_first: false,
    });
    let mut hellos = HelloList::new();

    let stranger = group_sender().await;
    let sent: Vec<Vec<u8>> = vec![
        // 1. a usable Hello -> `hellos`
        craft_hello_datagram(PEER_LOCATOR),
        // 2. the Hello MID with a body that cannot decode -> `Undecodable`
        vec![wire_const::S_MID_HELLO | wire_const::FLAG_S_HELLO_L, 0x09],
        // 3. another node's Scout: a question, not an answer -> `ForeignScout`
        craft_scout(&[0x77]),
        // 4. a MID in neither scouting arm -> `UnknownMid`
        vec![0x1E, 0x00, 0x00],
    ];
    let sender = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        for dgram in &sent {
            stranger
                .send_to(dgram, (GROUP, PORT))
                .await
                .expect("send to the group");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        sent.len()
    });

    let clock = TokioTime::new();
    drive_scouting_until_resolved(
        &mut driver,
        &mut window,
        &mut hellos,
        &clock,
        Some(10_000),
        50,
    )
    .await;
    let sent_count = sender.await.expect("sender task");

    let ignored = hellos.ignored();
    let hellos = hellos.hellos();

    // The SELF-ECHO is the half no scripted link can witness: it is on the wire
    // only because the scouting socket asked for the loopback.
    assert_eq!(
        verdicts(ignored, &ScoutRxIgnored::SelfEcho),
        1,
        "our own Scout must come back from the group exactly once; ignored={ignored:?}"
    );
    assert_eq!(verdicts(ignored, &ScoutRxIgnored::Undecodable), 1);
    assert_eq!(verdicts(ignored, &ScoutRxIgnored::ForeignScout), 1);
    assert_eq!(
        verdicts(ignored, &ScoutRxIgnored::UnknownMid { mid: 0x1E }),
        1
    );
    assert_eq!(
        hellos.len(),
        1,
        "only the well-formed Hello is a peer; hellos={hellos:?}"
    );

    // CONSERVATION, over datagrams that crossed a socket: the four sent plus
    // our own echo, each accounted for exactly once.
    assert_eq!(
        hellos.len() + ignored.len(),
        sent_count + 1,
        "every datagram the window observed must land in exactly one accumulator; \
         hellos={hellos:?} ignored={ignored:?}"
    );
}

/// R2610 — the exit-on-first window survives an empty answer FROM THE GROUP.
///
/// The drive-loop twin of this leg is socket-free by construction, and the case
/// it describes is not: the session-open scout listens on a group anyone can
/// send to, and before this round one Hello advertising no address — six bytes,
/// from anywhere — ended that window with nothing discovered. Both references
/// keep searching past it:
/// `vendor/zenoh-pico/src/session/scout.c` @ `if ((locator_count == 0) && exit_on_first) {`
/// and
/// `zenoh/src/net/runtime/orchestrator.rs` @ `if !hello.locators.is_empty() {`.
///
/// The second responder is what makes the claim positive: the window must go on
/// to discover the peer that DID advertise an address.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn an_empty_answer_from_the_group_does_not_end_an_exit_on_first_window() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(an_empty_answer_from_the_group_does_not_end_an_exit_on_first_window),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // R2672 — 7451 collided with TWO tests in `multicast_pubsub_loopback.rs`.
    const PORT: u16 = 17454;

    let mut driver = UdpDriver::bind_multicast(GROUP, PORT, loopback_on())
        .await
        .expect("bind multicast scouting link");
    let mut window = ScoutWindow::new(ScoutParams {
        what: 0x03,
        zid: Some([0xAA, 0xBB, 0xCC, 0xDD].into()),
        timeout_ms: 2000,
        // The SESSION-OPEN arm, which is the one the defect reached.
        exit_on_first: true,
    });
    let mut hellos = HelloList::new();

    let stranger = group_sender().await;
    let empty = craft_locator_less_hello(&[0xA1]);
    let usable = craft_hello_datagram(PEER_LOCATOR);
    let sender = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        stranger
            .send_to(&empty, (GROUP, PORT))
            .await
            .expect("send the locator-less Hello");
        tokio::time::sleep(Duration::from_millis(50)).await;
        stranger
            .send_to(&usable, (GROUP, PORT))
            .await
            .expect("send the usable Hello");
    });

    let clock = TokioTime::new();
    let outcome = drive_scouting_until_resolved(
        &mut driver,
        &mut window,
        &mut hellos,
        &clock,
        Some(10_000),
        50,
    )
    .await;
    sender.await.expect("sender task");

    assert_eq!(
        outcome,
        ScoutOutcome::Discovered(PEER_LOCATOR.to_string()),
        "the empty answer must not have ended the window before the real peer"
    );
    let ignored = hellos.ignored();
    assert_eq!(
        verdicts(ignored, &ScoutRxIgnored::LocatorlessHello),
        1,
        "the empty answer is ACCOUNTED for, not dropped silently; ignored={ignored:?}"
    );
    assert_eq!(
        hellos.hellos().len(),
        1,
        "only the peer that advertised an address is a discovery"
    );
}

/// R311ex — Layer M round 2: the full active path. A multicast SCOUT/HELLO
/// discovers a peer's *session* locator (a `tcp/...` endpoint), then
/// `open_session_at` dials that locator and drives the Initiator handshake to
/// Established against an inline wz acceptor. This is the active-mode analogue
/// of the in-process static path in `tests/static_scout_open.rs`, wiring
/// `drive_scouting_until_resolved -> ScoutOutcome::Discovered -> open_session_at`
/// end to end (the north-star arbitrary-composition seam, exercised from the
/// active side). Additionally gated on the TCP unicast session features since
/// it opens a real session; the discovery-only test above needs only
/// `scouting-active`. Reuses the parent module's `craft_hello_datagram`; the
/// extra session-side imports live in this gated submodule so the
/// `--no-default-features --features scouting-active` build (no
/// `transport-link-tcp` / `transport-unicast`) stays warning-clean.
#[cfg(all(feature = "transport-link-tcp", feature = "transport-unicast"))]
mod round2 {
    use std::net::Ipv4Addr;
    use std::time::Duration;

    use tokio::net::TcpListener;

    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
    use wz_runtime_tokio::link_pipeline::wire_tcp_stream;
    use wz_runtime_tokio::runtime_impl::TokioTime;
    use wz_runtime_tokio::scouting_glue::{
        drive_scouting_until_resolved, HelloList, ScoutOutcome, ScoutWindow,
    };
    use wz_runtime_tokio::session_fsm_unicast::SessionFsmUnicastEvent as E;
    use wz_runtime_tokio::session_glue::{
        new_session_actions, new_session_engine, poll_and_dispatch_one, DriverLoopOutcome,
        SessionInitParams,
    };
    use wz_runtime_tokio::session_open::{open_session_at, DialConfig, DEFAULT_OPEN_TICK_MS};
    use wz_runtime_tokio::writer_queue::WriterHandle;
    use wz_runtime_tokio::UdpDriver;
    use wz_runtime_tokio_test_support::fixture_session_init_params;
    use wz_session_core::scout_params::ScoutParams;

    // Distinct group port from the discovery-only test so the two `#[ignore]`
    // tests do not contend on the same multicast bind when the Layer M lane
    // runs them together under `--ignored` (cargo's default multi-thread).
    const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 224);
    const PORT: u16 = 7448;
    const ITER_CAP: usize = 64;

    fn initiator_params() -> SessionInitParams {
        let mut p = fixture_session_init_params();
        p.zid = [0x01; 4].into();
        p
    }

    /// Inline wz acceptor: accept -> wire -> InboundStart -> drive to
    /// Established. Returns (established count, writer handle) — the handle in
    /// a tuple (not a bare future) keeps the writer task alive across `join!`.
    /// Mirror of the helper in `tests/static_scout_open.rs`.
    async fn drive_acceptor_to_established(listener: TcpListener) -> (u32, WriterHandle) {
        let (stream, _peer) = listener.accept().await.expect("accept");
        let (mut inbound, outbound, writer_handle) = wire_tcp_stream(stream);

        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into(); // distinct zid from the initiator
        let actions =
            new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        engine.process_event(E::InboundStart);

        let mut iter = 0usize;
        while actions.trace_snapshot().record_established_at < 1 {
            assert!(
                !engine.is_in_final_state(),
                "acceptor terminal before Established"
            );
            assert!(
                iter < ITER_CAP,
                "acceptor did not reach Established in budget"
            );
            iter += 1;
            if let DriverLoopOutcome::LinkLost(cause) =
                poll_and_dispatch_one(&mut inbound, &actions, &mut engine).await
            {
                panic!("acceptor link lost mid-handshake: {cause:?}");
            }
        }
        (
            actions.trace_snapshot().record_established_at,
            writer_handle,
        )
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
    async fn active_scout_then_open_reaches_established() {
        if enter_network(
            "multicast-loopback",
            &libtest_name!(active_scout_then_open_reaches_established),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        // Session endpoint: an inline wz acceptor. Its bound TCP address is
        // what the HELLO advertises as the discovered session locator.
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("tcp bind");
        let session_addr = listener.local_addr().expect("tcp addr");
        let session_locator = format!("tcp/{session_addr}");

        // Scout side: bind the multicast group port, join, loopback on.
        let mut driver = UdpDriver::bind_multicast(GROUP, PORT, super::loopback_on())
            .await
            .expect("bind multicast scouting link");
        let mut window = ScoutWindow::new(ScoutParams {
            what: 0x03, // ROUTER | PEER
            zid: Some([0xAA, 0xBB, 0xCC, 0xDD].into()),
            timeout_ms: 1000,
            // The implicit-scout arm: this e2e asserts ONE discovered locator.
            exit_on_first: true,
        });
        let mut hellos = HelloList::new();

        // Responder: an ephemeral socket that replies with a Hello carrying
        // the TCP session locator once the scout is in AwaitingHello.
        let responder = super::group_sender().await;
        let hello = super::craft_hello_datagram(&session_locator);
        let responder_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            responder
                .send_to(&hello, (GROUP, PORT))
                .await
                .expect("responder send Hello to group");
        });

        // Resolve the peer locator over multicast.
        let clock = TokioTime::new();
        let outcome = drive_scouting_until_resolved(
            &mut driver,
            &mut window,
            &mut hellos,
            &clock,
            Some(10_000), // iteration guard so a missing Hello cannot hang CI
            50,           // scheduler-tick cadence (ms); window itself is SCXML-owned
        )
        .await;
        responder_task.await.expect("responder task");
        let discovered = match outcome {
            ScoutOutcome::Discovered(loc) => loc,
            other => panic!("expected Discovered, got {other:?}"),
        };
        assert_eq!(
            discovered, session_locator,
            "scout resolved the advertised session locator"
        );

        // Open a session to the discovered locator against the inline acceptor.
        let acceptor = drive_acceptor_to_established(listener);
        // Held across `join!` -> bind the cert-free config to outlive the borrow.
        let cfg = DialConfig::default();
        let initiator = open_session_at(
            &discovered,
            initiator_params(),
            &cfg,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        );
        let ((acc_est, _w), opened) = tokio::join!(acceptor, initiator);
        assert!(
            opened
                .expect("Established")
                .actions
                .trace_snapshot()
                .record_established_at
                >= 1,
            "initiator established via open_session_at on the discovered locator"
        );
        assert!(acc_est >= 1, "acceptor established");
    }
}

/// R311od — active scouting reaches a TLS peer. The TLS analogue of `round2`:
/// a multicast SCOUT/HELLO discovers a peer's *secured* session locator (a
/// `tls/...` endpoint), then `open_session_at` + a [`DialConfig`] carrying the
/// rustls client config dials it through the R311oc config-threaded seam
/// (`open_session_at` -> `connect_and_open_session` -> `dial_locator`'s tls arm
/// -> `dial_tls`) and drives the Initiator handshake to Established against an
/// inline wz TLS acceptor. This closes R311oc's structural arc: before the
/// seam carried cert material, a scouted `tls/...` locator dialed to
/// `Unsupported`; now the scouting open path threads TLS material end to end
/// (pico `session_cfg` parity), so "scouting reaches TLS peers" is proven with
/// a real multicast-discovered locator, not only the explicit-dial `tls_e2e`.
///
/// Gated additionally on `transport-link-tls` (which implies
/// `transport-link-tcp`) + `transport-unicast` since it opens a real TLS
/// session; the TLS-specific imports + cert fixture live in this gated
/// submodule so the `--features scouting-active` build (TLS off) stays
/// warning-clean. The Layer M lane builds this module by adding
/// `transport-link-tls` to the scouting test invocation (scripts/run-ci.sh) —
/// without that feature the module is empty and the seam would be unexercised
/// from the scouted side (gate-skew).
#[cfg(all(feature = "transport-link-tls", feature = "transport-unicast"))]
mod round3_tls {
    use std::net::Ipv4Addr;
    use std::time::Duration;

    use tokio::net::TcpListener;
    use tokio_rustls::rustls::pki_types::ServerName;

    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
    use wz_runtime_tokio::runtime_impl::TokioTime;
    use wz_runtime_tokio::scouting_glue::{
        drive_scouting_until_resolved, HelloList, ScoutOutcome, ScoutWindow,
    };
    use wz_runtime_tokio::session_open::{
        accept_and_open_session, open_session_at, DialConfig, DialedLink, TlsDialConfig,
        DEFAULT_OPEN_TICK_MS,
    };
    use wz_runtime_tokio::tls_pipeline::accept_tls;
    use wz_runtime_tokio::UdpDriver;
    use wz_runtime_tokio_test_support::{fixture_session_init_params, loopback_tls_configs};
    use wz_session_core::scout_params::ScoutParams;

    // Distinct group port from every other test that binds this group, so the
    // `#[ignore]` tests never contend on the same multicast bind under cargo's
    // default multi-thread.
    //
    // R2672 (item 774) — this used to reason only about its SIBLINGS IN THIS
    // FILE ("distinct from 7446 and round2's 7448") and was 7449, which is the
    // file-level PORT of `multicast_pubsub_loopback.rs`. Cargo runs test
    // BINARIES concurrently and a multicast group is machine-wide, so one
    // binary's bookkeeping was never the boundary that mattered.
    const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 224);
    const PORT: u16 = 17456;
    const ITER_CAP: usize = 4096;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
    async fn active_scout_then_open_over_tls_reaches_established() {
        if enter_network(
            "multicast-loopback",
            &libtest_name!(active_scout_then_open_over_tls_reaches_established),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let (server_config, client_config) = loopback_tls_configs();

        // Session endpoint: an inline wz TLS acceptor. Its bound TCP address is
        // what the HELLO advertises as the discovered *secured* session
        // locator (`tls/...`, not `tcp/...`).
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("tcp bind");
        let session_addr = listener.local_addr().expect("tcp addr");
        let session_locator = format!("tls/{session_addr}");

        // Scout side: bind the multicast group port, join, loopback on.
        let mut driver = UdpDriver::bind_multicast(GROUP, PORT, super::loopback_on())
            .await
            .expect("bind multicast scouting link");
        let mut window = ScoutWindow::new(ScoutParams {
            what: 0x03, // ROUTER | PEER
            zid: Some([0xAA, 0xBB, 0xCC, 0xDD].into()),
            timeout_ms: 1000,
            // The implicit-scout arm: this e2e asserts ONE discovered locator.
            exit_on_first: true,
        });
        let mut hellos = HelloList::new();

        // Responder: an ephemeral socket that replies with a Hello carrying
        // the TLS session locator once the scout is in AwaitingHello.
        let responder = super::group_sender().await;
        let hello = super::craft_hello_datagram(&session_locator);
        let responder_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            responder
                .send_to(&hello, (GROUP, PORT))
                .await
                .expect("responder send Hello to group");
        });

        // Resolve the secured peer locator over multicast.
        let clock = TokioTime::new();
        let outcome = drive_scouting_until_resolved(
            &mut driver,
            &mut window,
            &mut hellos,
            &clock,
            Some(10_000), // iteration guard so a missing Hello cannot hang CI
            50,           // scheduler-tick cadence (ms); window itself is SCXML-owned
        )
        .await;
        responder_task.await.expect("responder task");
        let discovered = match outcome {
            ScoutOutcome::Discovered(loc) => loc,
            other => panic!("expected Discovered, got {other:?}"),
        };
        assert_eq!(
            discovered, session_locator,
            "scout resolved the advertised tls session locator"
        );

        // ── Open BOTH sessions concurrently (the handshake needs both sides
        //    progressing). Acceptor: rustls server handshake over the accepted
        //    TcpStream, then drive to Established. Initiator: dial the SCOUTED
        //    `tls/...` locator through `open_session_at` with a DialConfig
        //    carrying the client config — exercising the R311oc seam from the
        //    scouted side (dial_locator's tls arm -> dial_tls).
        let acc_open = async {
            let (tcp, _peer) = listener.accept().await.expect("accept tcp");
            let tls = accept_tls(tcp, server_config, std::time::Duration::from_millis(10_000))
                .await
                .expect("server tls handshake");
            let mut params = fixture_session_init_params();
            params.zid = [0x02; 4].into(); // distinct from the initiator
            accept_and_open_session(
                // R2608 — `false`: this fixture's subject is multicast
                // scouting, not `close_link_on_expiration`.
                DialedLink::Tls(Box::new(tls), false),
                params,
                TokioTime::new(),
                Some(ITER_CAP),
                DEFAULT_OPEN_TICK_MS,
            )
            .await
            .expect("acceptor reaches Established over the scouted tls locator")
        };
        let init_open = async {
            // The cert POLICY (client trust + verified server name) is the
            // out-of-band material the locator string cannot carry; it rides
            // the DialConfig, exactly as pico threads `session_cfg`. Built
            // inside the async block so the borrow stays local to this future.
            let server_name = ServerName::try_from("localhost").expect("server name");
            // R311y253 — builder form (`DialConfig` is `#[non_exhaustive]`; both
            // its fields are cfg-gated, so an exhaustive literal broke under any
            // feature combo it was not written against — this one omitted `quic`).
            let cfg = DialConfig::default().with_tls(TlsDialConfig {
                client_config,
                server_name,
            });
            let mut params = fixture_session_init_params();
            params.zid = [0x01; 4].into();
            open_session_at(
                &discovered,
                params,
                &cfg,
                TokioTime::new(),
                Some(ITER_CAP),
                DEFAULT_OPEN_TICK_MS,
            )
            .await
            .expect("initiator established over tls via the scouted locator")
        };
        let (opened_acc, opened_init) = tokio::join!(acc_open, init_open);

        assert!(
            opened_init.actions.trace_snapshot().record_established_at >= 1,
            "initiator established over tls via the multicast-discovered locator"
        );
        assert!(
            opened_acc.actions.trace_snapshot().record_established_at >= 1,
            "acceptor established over tls"
        );
    }
}
