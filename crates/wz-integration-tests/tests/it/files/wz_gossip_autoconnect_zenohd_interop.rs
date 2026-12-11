// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `scouting-autoconnect` cross-impl interop: a wz PEER learns a THIRD-PARTY
//! zenohd peer off a zenohd router's link-state flood and DIALS it, with the
//! third party's address never appearing in the wz process's argv.
//!
//! ## Why this needed a three-node topology, and why the earlier blocker was wrong
//!
//! The witness (`AcceptLoopSummary::gossip_dialed`, incremented only in the
//! `Step::Dial` arm reachable through a forwarder-emitted `DialIntent`) has
//! existed since R311y423, but no cross-impl leg drove it. That round recorded
//! the reason as a topology impossibility — "zenoh floods link-state on the
//! ROUTER tier, so a wz PEER attachment never receives a dialable third party" —
//! measured as a wz peer seeing only `peak 2 node(s)` beside a zenohd.
//!
//! The measurement was real; the explanation was not. zenoh's peer routing mode
//! WAS a SUBSYSTEM-WIDE setting, not a per-node one: `routing.peer.mode` selected
//! the whole hat (`"linkstate"` -> `linkstate_peer::HatCode`, otherwise
//! `p2p_peer::HatCode`), and zenoh's own config documented that it "needs to be
//! set to the same value in all peers and routers of the subsystem". So the
//! earlier spike's `peak 2 node(s)` was the documented consequence of a
//! non-uniform subsystem, not a wall in the demo's mode set, and the FIXTURE was
//! what had to change: every node was given `routing/peer/mode:"linkstate"`.
//!
//! ## R2235 — the pin moved and that fixture stopped existing
//!
//! At the 1.10.0 pin there is no full-linkstate peer subsystem to configure.
//! `hat/peer/mod.rs:207` and `:242` both pass a literal `false` for
//! `Network::new`'s `full_linkstate` parameter (`protocol/network.rs:153-157`),
//! and `routing/peer/mode` now deserializes into `DeprecatedRoutingPeer`, which
//! logs "deprecated and have no effect" and is read by nothing. A peer that
//! floods topology EDGES cannot be asked for any more.
//!
//! Two consequences, and this file's repair is one edit per consequence rather
//! than one edit that happens to make both greens appear:
//!
//!   * The SUBSYSTEM is gossip, so the wz peer runs `--peer-mode peer-to-peer`
//!     — not as a variation but because that is the only subsystem there is. wz
//!     still DEFAULTS to `linkstate` (the plane its data path implements), and a
//!     wz peer in that mode GCs the linkless gossip entries on arrival and
//!     discovers nothing. That is leg 7's assertion, unchanged and still green.
//!   * The fixture's zenohd bind moved to `0.0.0.0`, because a node advertises
//!     `get_locators_noloopback()` for its own entry (`protocol/gossip.rs:200`,
//!     `protocol/network.rs:342`). Listening only on loopback floods
//!     `locators: []`, and the third party then arrives as a node with nothing
//!     to dial — indistinguishable, from wz's side, from a declined autoconnect.
//!
//! Each is pinned by a mutation that reds only the legs it belongs to: reverting
//! the bind reds legs 1, 4 and 6; putting wz back in `linkstate` reds legs 1 and
//! 4 (leg 6 sets its own mode). ⚠ Leg 5 survives BOTH — it asserts a DECLINE,
//! which a fixture that discovered nothing also satisfies. Its guard is leg 4
//! failing, which is why that leg settles on the flood and says so.
//!
//! A lane runs its tests in a stack with `lo` alone, where a node has no non-loopback locator to
//! advertise, so every leg with the third party enters the `multicast-loopback` network
//! ([`wz_codegen_build::enter_network`]), whose one more device holds an address: the legs that
//! assert a dial and the legs that assert its absence then read the same flood. The control leg,
//! with no third party, stays in the lane's stack.
//!
//! ## The topology
//!
//! ```text
//!   R  zenohd, router mode  <-- wz's only --connect target
//!   |\
//!   | \
//!   P  W    P = zenohd, mode=peer, LISTENING on its own port
//!           W = wz-ap-demo --peer --autoconnect --peer-mode peer-to-peer
//! ```
//!
//! W's argv names R's port and nothing else; P's listen port reaches W only
//! inside R's `LinkStateList`, and the assertion is that W's second face landed
//! on exactly that port. The HOST of that address is not asserted — it is
//! whichever non-loopback locator P announced.
//!
//! WHO MAY DIAL IS PINNED BY CONFIG, not left to a race. zenoh's own
//! `connect_discovered_peer` sleeps a random 0-100ms before dialing, so a leg
//! asserting `accepted 0` while P's gossip-autoconnect was live would really be
//! asserting that wz reliably wins that backoff — true in practice, flaky by
//! construction. So every leg that asserts wz INITIATED runs P with
//! `scouting/gossip/autoconnect:{router:[],peer:[]}`: P then cannot dial anyone
//! and `accepted 0` is structural. The neuter leg inverts it — P's autoconnect is
//! ON there precisely so the mesh still forms with wz initiating nothing.
//!
//! JOIN ORDER IS NOT A PRECONDITION, and that was measured rather than assumed.
//! It was originally measured on the full-linkstate arm of `Network::add_link`,
//! which sends the delta to every existing link; at the 1.10.0 pin that arm is
//! unreachable for peers and the surviving `!full_linkstate` path narrows the
//! re-send to `whatami == Router` links (`protocol/network.rs:883-889`) — which
//! is R, the node this fixture routes discovery THROUGH. Both orders were re-run
//! against the pin and both still produce one gossip dial, so this test spawns P
//! and W without an inter-node readiness gate.
//!
//! ## The legs
//!
//!   1. positive — the gossip dial fires exactly once, onto P's LISTEN port,
//!      under the DEFAULT strategy. It also asserts the ROUTER logged no
//!      `unknown link mapping`, the R311y431 propagate regression (below).
//!   2. neuter (`--autoconnect` removed, fixture otherwise untouched) — W still
//!      ingests the same flood and still meshes with P, but W initiates NO dial.
//!      The option-atom pair: the ONLY difference is the flag.
//!   3. control (`--autoconnect` kept, P absent) — nothing to discover, no dial.
//!      Separates "the flag dials" from "a DISCOVERED PEER dials".
//!   4. `--autoconnect-strategy always`, on a fixture where wz's zid is the
//!      LOWER — wz dials the greater-zid peer anyway.
//!   5. `--autoconnect-strategy greater-zid`, same fixture — the very same peer
//!      is declined. The strategy pair: legs 4 and 5 differ in that value alone.
//!   6. `--peer-mode peer-to-peer` stated EXPLICITLY at the leg — wz decodes the
//!      gossip flood and dials, and the router logs no `unknown link mapping`:
//!      the `add_link` twin of the leg-1 regression, since the gossip re-flood
//!      relays direct neighbours only and never taught the router our psid for
//!      the new one. R2235: this used to be the "STOCK subsystem" leg, contrasted
//!      with legs 1-5's configured one. There is only one subsystem now, so what
//!      survives is the pair with leg 7 — same helper, one `--peer-mode` value
//!      each — and that pair is what keeps the flag from being untested.
//!   7. `--peer-mode linkstate`, same subsystem — the linkstate ingest
//!      rebuilds edges and GCs what the update left unreachable, and a gossip
//!      entry carries no links, so the third party is deleted on arrival and
//!      only the static `--connect` dial happens. The mode pair: without leg 7
//!      `--peer-mode` would be a flag with no demonstrated effect.
//!
//! ## The R311y431 propagate regression, asserted in leg 1
//!
//! wz used to withhold the ENTIRE re-flood from the face an ingest arrived on.
//! zenoh withholds only the `updated` half (`network.rs:661`); `new` nodes ride
//! back out on the source link, because PSID SPACE IS PER-SENDER — the source
//! advertised that node under its own numbering and must still learn ours. With
//! the echo suppressed, wz's next self-entry listing that psid in `links` was
//! unresolvable and the router rejected the edge with `Received LinkState from
//! <zid> with unknown link mapping <psid>`. A pure-zenoh three-node control
//! produced zero such lines, which is what made it wz's bug and not upstream
//! noise. Leg 1 captures the router's log and asserts the line is absent.
//!
//! Requires `wz-ap-demo` built with `--features routing-peer` and a `zenohd`
//! binary (`WZ_ZENOHD_BIN` or `scripts/build-zenohd.sh`). `#[ignore]` binary-dep
//! e2e; run via Layer Z / `--ignored`, `--test-threads=1` for per-leg zenohd
//! isolation.

use std::fs::File;
use std::process::{Command, Stdio};
use std::time::Duration;

use wz_integration_tests::common::{
    graceful_terminate, read_captured, wait_for_substring, wait_for_tcp_accept_alive,
    wait_for_zenohd_handshake_ready, wz_ap_demo_binary, zenohd_binary, ChildGuard, PortReservation,
    ZENOHD_TCP_ACCEPT_BUDGET,
};

/// zenohd rejects a leading zero in `--id` (`Invalid id: 01 - Leading 0s are not
/// valid`), so the third party is `1` on the CLI.
///
/// R2956 — and wz logs it as `zid 1` too. Until R2956 wz's face line printed
/// the one-byte id per byte as `zid 01`, so this file carried a second
/// constant for the logged spelling; the face line now prints a zid as zenoh
/// does, so the two spellings are one and so are the constants.
const PEER_ID: &str = "1";
/// The router's id. Never a gossip dial candidate in any leg: wz already holds a
/// face to it (dialed from argv), so the intent dedups before `Step::Dial`.
const ROUTER_ID: &str = "ee";
/// wz's pinned zid. Only the strategy pair (legs 4/5) depends on its ORDER — it
/// sits below [`HIGH_PEER_ID`] there so `greater-zid` must decline what `always`
/// dials. The other legs run the default `always`, which ignores zids entirely.
/// `--zid` reads the text as zenoh does, and zenoh refuses a leading 0,
/// so this is `2` (it was `02`). The wire id is the same one byte, `0x02`.
const WZ_ZID: &str = "2";
/// A third-party id ABOVE [`WZ_ZID`], for the strategy pair.
const HIGH_PEER_ID: &str = "ff";

/// How to spawn one zenohd of the fixture. A param object rather than six
/// positional arguments (the R311lw precedent).
struct ZenohdSpec<'a> {
    label: &'static str,
    port: u16,
    /// Hex id, no leading zero.
    id: &'a str,
    /// `mode:"peer"` when true, zenohd's `mode:"router"` default when false.
    peer_mode: bool,
    /// `-e tcp/127.0.0.1:<port>` seed link, when this node should dial another.
    dial_port: Option<u16>,
    /// Leave zenoh's own gossip-autoconnect ON. `false` pins this node as one
    /// that can never INITIATE, which is what makes a leg's `accepted 0`
    /// structural instead of a bet on zenoh's 0-100ms dial backoff.
    gossip_autoconnect: bool,
}

/// Spawn one zenohd of the GOSSIP subsystem, block until it is HANDSHAKE-ready,
/// and return its guard plus a readable capture of its log (leg 1 asserts on the
/// router's).
///
/// R2235 — there is no `routing/peer/mode` cfg here any more, and its absence is
/// the fixture's whole subject rather than a tidy-up. The pinned upstream carries
/// ONE peer subsystem: `hat/peer/mod.rs:207` and `:242` both pass a literal
/// `false` for `Network::new`'s `full_linkstate` parameter
/// (`protocol/network.rs:153-157`), and the key that used to select the other one
/// deserializes into `DeprecatedRoutingPeer` — it logs "deprecated and have no
/// effect" and is read by nothing. Passing it would leave the fixture stating a
/// choice it no longer makes, which is the failure mode this file exists to avoid.
fn spawn_gossip_zenohd(spec: ZenohdSpec<'_>) -> (ChildGuard, File) {
    let capture = tempfile::tempfile().expect("tempfile for zenohd log");
    let writer = capture.try_clone().expect("dup zenohd log handle");
    let mut command = Command::new(zenohd_binary());
    command
        // Pin the level: leg 1 asserts an ERROR line's ABSENCE, which an
        // inherited `RUST_LOG` could otherwise manufacture by filtering it away.
        .env("RUST_LOG", "z=info")
        .arg("--id")
        .arg(spec.id)
        // R2235 — `0.0.0.0`, not `127.0.0.1`, and the kernel-reserved port is
        // unchanged. A node's own LinkState entry advertises
        // `get_locators_noloopback()` (`protocol/gossip.rs:200`,
        // `protocol/network.rs:342`), so a zenohd listening only on loopback
        // floods a self-entry with `locators: []`: the third party then reaches wz
        // as a node with NOTHING TO DIAL, and every leg that asserts a dial times
        // out with a message about the autoconnect policy. Binding the wildcard
        // gives the flood a real address to carry. The claim under test is
        // untouched — wz still learns the PORT only from the flood, because it is
        // still absent from wz's argv.
        .arg("-l")
        .arg(format!("tcp/0.0.0.0:{}", spec.port))
        .arg("--no-multicast-scouting")
        .arg("--rest-http-port")
        .arg("none");
    // The `--cfg KEY:VALUE` VALUE is JSON5, so string values are quoted.
    if spec.peer_mode {
        command.arg("--cfg").arg("mode:\"peer\"");
    }
    if !spec.gossip_autoconnect {
        command
            .arg("--cfg")
            .arg("scouting/gossip/autoconnect:{router:[],peer:[]}");
    }
    if let Some(dial) = spec.dial_port {
        command.arg("-e").arg(format!("tcp/127.0.0.1:{dial}"));
    }
    // R311y606 — both streams into the SAME capture. MEASURED before changing
    // it: zenohd's tracing output is entirely stdout (3348 bytes to stdout, 0
    // to stderr on a plain `-l tcp/127.0.0.1:0` run), so leg 1's absence guard
    // was reading the right stream and is NOT retroactively suspect. What the
    // binned stderr did drop is the other half — a panic, an abort, a dynamic
    // loader failure — which is exactly the class that leaves an exit code and
    // no reason.
    command
        .stderr(Stdio::from(
            writer.try_clone().expect("dup zenohd stderr handle"),
        ))
        .stdout(Stdio::from(writer));
    let label = spec.label;
    let mut guard = ChildGuard::wrap(label, command.spawn().expect("spawn zenohd"));
    if let Err(e) =
        wait_for_tcp_accept_alive(guard.child_mut(), spec.port, ZENOHD_TCP_ACCEPT_BUDGET)
    {
        panic!("{label}: {e}");
    }
    // Close the TCP-accept-vs-handshake-ready gap with a real wz Client session
    // (the shared readiness SSOT); routing mode governs flooding, not Client
    // admission, so the anonymous probe reaches Established either way.
    wait_for_zenohd_handshake_ready(&format!("127.0.0.1:{}", spec.port), || {
        tempfile::tempfile().expect("tempfile for zenohd readiness probe stderr")
    });
    (guard, capture)
}

/// The router of the fixture: `mode:"router"`, no seed link, and no gossip
/// autoconnect of its own (zenoh's router default is the empty matcher anyway —
/// passing it explicitly keeps every node's dial rights stated at the call site).
fn spawn_router(port: u16) -> (ChildGuard, File) {
    spawn_gossip_zenohd(ZenohdSpec {
        label: "zenohd (router)",
        port,
        id: ROUTER_ID,
        peer_mode: false,
        dial_port: None,
        gossip_autoconnect: false,
    })
}

/// The THIRD PARTY: a zenohd peer listening on `port` and seeded to the router.
fn spawn_third_party(port: u16, id: &str, router_port: u16, may_dial: bool) -> (ChildGuard, File) {
    spawn_gossip_zenohd(ZenohdSpec {
        label: "zenohd (third-party peer)",
        port,
        id,
        peer_mode: true,
        dial_port: Some(router_port),
        gossip_autoconnect: may_dial,
    })
}

/// What `--autoconnect` opt-in a leg gives the wz peer.
enum Autoconnect {
    /// No `--autoconnect` at all.
    Off,
    /// `--autoconnect` with no strategy flag — exercises the DEFAULT, which is
    /// `always` (zenoh's default too).
    DefaultStrategy,
    /// `--autoconnect --autoconnect-strategy <value>`.
    Strategy(&'static str),
}

/// Spawn the wz peer: listen ephemeral, dial ONLY `router_port`, pin the zid.
/// Note what is absent from the argv in every leg — the third party's port.
fn spawn_wz_peer(
    demo: &std::path::Path,
    router_port: u16,
    zid: &str,
    autoconnect: Autoconnect,
) -> (ChildGuard, File) {
    let stderr = tempfile::tempfile().expect("tempfile for wz peer stderr");
    let writer = stderr.try_clone().expect("dup wz peer stderr handle");
    let mut command = Command::new(demo);
    command
        .arg("--peer")
        .arg("127.0.0.1:0")
        .arg("--connect")
        .arg(format!("127.0.0.1:{router_port}"))
        .arg("--zid")
        .arg(zid)
        // R2235 — `peer-to-peer`, wz's non-default peer mode, and it is the mode
        // this fixture's subsystem now IS rather than a variation on it. wz
        // defaults to `linkstate` because that is the plane its data path
        // implements; the pinned upstream has no full-linkstate peer HAT left, so
        // every zenohd here floods gossip entries that carry no links. A wz peer
        // in `linkstate` mode GCs exactly those on arrival and discovers nothing
        // — which is not a regression but the claim leg 7 asserts, deliberately,
        // as this flag's negative half.
        .arg("--peer-mode")
        .arg("peer-to-peer");
    let label = match autoconnect {
        Autoconnect::Off => "wz-ap-demo peer (no --autoconnect)",
        Autoconnect::DefaultStrategy => {
            command.arg("--autoconnect");
            "wz-ap-demo peer (--autoconnect, default strategy)"
        }
        Autoconnect::Strategy(s) => {
            command
                .arg("--autoconnect")
                .arg("--autoconnect-strategy")
                .arg(s);
            "wz-ap-demo peer (--autoconnect --autoconnect-strategy)"
        }
    };
    let guard = ChildGuard::wrap(
        label,
        command
            .env("RUST_LOG", "info")
            .stdout(Stdio::null())
            .stderr(Stdio::from(writer))
            .spawn()
            .expect("spawn wz-ap-demo peer"),
    );
    (guard, stderr)
}

/// The barrier a leg waits on before tearing the fixture down.
///
/// R311y431 — not a style choice. A leg that asserts a link EXISTS must settle on
/// THAT LINK, because the flood which motivates it lands strictly earlier: the
/// foreign peer backs off 0-100ms before dialing, and wz's own dial is a TCP
/// connect plus a handshake after the ingest returns. Settling on the ingest and
/// then asserting `accepted 1` passed in isolation and FAILED as soon as six
/// sibling legs shared the CPU — a real race, fixed rather than retried. A leg
/// asserting a link's ABSENCE has no such event, and the ingest is the right
/// barrier there: the policy decision is synchronous with it.
///
/// `third_party_zid` is the zid as wz LOGS it; matching on `, zid <x>)` accepts
/// the face whichever side dialed, which the neuter leg needs (there the foreign
/// peer dials, so the port is an ephemeral source port, not its listener).
fn settle_needle(assert_a_link: bool, third_party_zid: &str) -> String {
    if assert_a_link {
        format!(", zid {third_party_zid})")
    } else {
        "ingested neighbour link-state".to_string()
    }
}

/// The demo's shutdown summary reports `dialed <n>, accepted <m>`. Both needles
/// are comma-bounded so `dialed 1,` cannot match inside `dialed 12,`.
fn assert_dial_ledger(captured: &str, dialed: u32, accepted: u32, why: &str) {
    let needle = format!("dialed {dialed}, accepted {accepted},");
    assert!(
        captured.contains(&needle),
        "{why}\nexpected the peer-loop summary to report '{needle}'\n\
         --- wz peer stderr ---\n{captured}"
    );
}

/// The gossip-dial witness line, with its count.
fn gossip_dial_line(dials: u32) -> String {
    format!("autoconnected to gossip-discovered peer(s) ({dials} dial(s))")
}

// wz-proves: scouting-autoconnect zenohd->wz
// wz-proves: scouting-autoconnect wz->zenohd
//
// BOTH directions, because both are asserted on the one exchange. `zenohd->wz`:
// the only way wz can name P's listen port is by decoding R's LinkStateList,
// which carried P's zid + locators. `wz->zenohd`: wz's own autoconnect policy
// admitted P and wz OPENED the session — P cannot have initiated it, its
// autoconnect is off. Neither claim rests on the other's leg.
#[test]
#[ignore = "binary-dep e2e (2x zenohd + wz-ap-demo --features routing-peer); Layer Z runs via --ignored"]
fn wz_peer_gossip_autoconnects_to_a_zenohd_peer_discovered_through_a_zenohd_router() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            wz_peer_gossip_autoconnects_to_a_zenohd_peer_discovered_through_a_zenohd_router
        ),
        &[wz_codegen_build::ZENOHD_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let demo = wz_ap_demo_binary();
    let port_res = PortReservation::pick();
    let peer_port = port_res.next_port();
    let router_port = port_res.port();

    let (mut router, mut router_log) = spawn_router(router_port);
    // may_dial = false: P can never initiate, so `accepted 0` below is structural.
    let (mut peer, _peer_log) = spawn_third_party(peer_port, PEER_ID, router_port, false);

    let (mut wz_guard, mut wz_reader) =
        spawn_wz_peer(&demo, router_port, WZ_ZID, Autoconnect::DefaultStrategy);
    drop(port_res);

    // Settle on the face to P — the post-dial barrier. Matching P's LISTEN port
    // here (not merely its zid) also makes the wait itself discriminating.
    //
    // R2235 — the HOST half of that address is no longer pinned, and dropping it
    // is what the fixture's `0.0.0.0` bind costs. The pinned upstream advertises
    // `get_locators_noloopback()` for its own node, so the address wz dials is
    // whatever non-loopback locator P announced; the PORT is still the fixture's
    // kernel-reserved one and still absent from wz's argv, which is the whole of
    // what this needle has to discriminate.
    let face_needle = format!(":{peer_port}, zid {PEER_ID})");
    let face_up = wait_for_substring(&mut wz_reader, &face_needle, Duration::from_secs(20));

    graceful_terminate(wz_guard.child_mut(), Duration::from_secs(5));
    let captured = read_captured(&mut wz_reader);
    let _ = peer.child_mut().kill();
    let _ = peer.child_mut().wait();
    let _ = router.child_mut().kill();
    let _ = router.child_mut().wait();
    let router_captured = read_captured(&mut router_log);
    eprintln!("--- wz peer stderr ---\n{captured}");

    // Diagnostics first, then assert.
    face_up.unwrap_or_else(|c| {
        panic!(
            "wz peer never brought up a face to the third-party zenohd peer on \
             port {peer_port} within 20s — either R's LinkStateList did not carry \
             P's locators, or the autoconnect policy declined it. A THIRD reading \
             since R2235: upstream advertises only NON-LOOPBACK locators for its \
             own node, so this fixture binds `0.0.0.0` and a host with no \
             non-loopback address floods `locators: []` and reaches here too.\n\
             --- wz peer stderr at deadline ---\n{c}"
        )
    });

    // THE witness: `gossip_dialed > 0`, incremented only in the `Step::Dial` arm a
    // forwarder-emitted `DialIntent` reaches. Exactly ONE dial — R is already held
    // (dedup before `Step::Dial`) and P is the only other node in the flood.
    assert!(
        captured.contains(&gossip_dial_line(1)),
        "wz peer must report exactly one gossip-autoconnect dial — the atom's own \
         counter, not the static --connect ledger.\n--- wz peer stderr ---\n{captured}"
    );
    // The DIRECTION: two outbound dials (R from argv, P from gossip) and zero
    // inbound accepts. P's own gossip-autoconnect is disabled, so an accept here
    // could not even come from it — `accepted 0` is a property of the fixture.
    assert_dial_ledger(
        &captured,
        2,
        0,
        "wz must have INITIATED both links; P cannot dial (its autoconnect is off)",
    );

    // R311y431 regression, read off the FOREIGN side: with the source-face echo
    // suppressed, wz's self-entry referenced a psid the router had never been
    // taught, and the router rejected that edge. The absence of this line is what
    // says wz's re-flood now teaches its own psid numbering.
    assert!(
        !router_captured.contains("unknown link mapping"),
        "the router rejected an edge in wz's link-state: wz advertised a psid it had \
         not introduced on that link (the pre-R311y431 propagate bug).\n\
         --- zenohd router log ---\n{router_captured}"
    );
}

// wz-proves: scouting-autoconnect zenohd->wz partial
//
// The option-atom PAIR for the leg above: identical fixture except that
// `--autoconnect` is removed and P is allowed to dial, so the mesh still forms
// with wz initiating nothing. Claimed only `partial` and only in the discovery
// direction, because what this leg establishes is the ABSENCE of the dial.
#[test]
#[ignore = "binary-dep e2e (2x zenohd + wz-ap-demo --features routing-peer); Layer Z runs via --ignored"]
fn wz_peer_without_autoconnect_discovers_the_same_peer_and_dials_nothing() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            wz_peer_without_autoconnect_discovers_the_same_peer_and_dials_nothing
        ),
        &[wz_codegen_build::ZENOHD_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let demo = wz_ap_demo_binary();
    let port_res = PortReservation::pick();
    let peer_port = port_res.next_port();
    let router_port = port_res.port();

    let (mut router, mut router_log) = spawn_router(router_port);
    // may_dial = true: with wz declining to initiate, P's OWN zenoh autoconnect is
    // the only thing that can form the wz<->P link — which is the point.
    let (mut peer, mut peer_log) = spawn_third_party(peer_port, PEER_ID, router_port, true);

    let (mut wz_guard, mut wz_reader) = spawn_wz_peer(&demo, router_port, WZ_ZID, Autoconnect::Off);
    drop(port_res);

    // Settle on the FACE, not the ingest: this leg asserts `accepted 1`, i.e.
    // that the foreign peer's own dial LANDED, and that happens after its
    // 0-100ms backoff — well past the flood. See `settle_needle`.
    let ingested = wait_for_substring(
        &mut wz_reader,
        &settle_needle(true, PEER_ID),
        Duration::from_secs(20),
    );

    graceful_terminate(wz_guard.child_mut(), Duration::from_secs(5));
    let captured = read_captured(&mut wz_reader);
    let _ = peer.child_mut().kill();
    let _ = peer.child_mut().wait();
    let _ = router.child_mut().kill();
    let _ = router.child_mut().wait();
    eprintln!("--- wz peer stderr ---\n{captured}");

    // The FOREIGN side is the half that says whether its dial was ever tried, which the wz
    // log cannot: a leg that is the absence of a dial reads the other end's log to say so.
    ingested.unwrap_or_else(|c| {
        let router_captured = read_captured(&mut router_log);
        let peer_captured = read_captured(&mut peer_log);
        panic!(
            "wz peer never brought up a face to the third-party peer within 20s — the \
             foreign peer's own autoconnect dial never landed, so `accepted 1` below \
             would be a teardown artefact rather than a fact.\n\
             --- wz peer stderr at deadline ---\n{c}\n\
             --- zenohd router log ---\n{router_captured}\n\
             --- zenohd third-party peer log ---\n{peer_captured}"
        )
    });

    // Discovery is UNCHANGED — the same flood, the same topology. Only the dial is
    // gone. Without this half the leg would not prove the flag is what moved.
    assert!(
        captured.contains("learned mesh topology"),
        "wz peer must still learn the topology without --autoconnect — discovery is \
         not what the flag gates.\n--- wz peer stderr ---\n{captured}"
    );
    assert!(
        !captured.contains("autoconnected to gossip-discovered"),
        "wz peer must report NO gossip-autoconnect dial without --autoconnect; if this \
         fires, the positive leg's witness is not bound to the policy.\n\
         --- wz peer stderr ---\n{captured}"
    );
    // Exactly the one static --connect dial, and one ACCEPT: P's own zenoh
    // autoconnect dialed wz, so the mesh still forms. The flag changed WHO dialed,
    // not whether the mesh exists.
    assert_dial_ledger(
        &captured,
        1,
        1,
        "without --autoconnect wz must dial only its argv target and ACCEPT the \
         foreign peer's own autoconnect dial",
    );
}

// wz-proves: scouting-autoconnect zenohd->wz partial
//
// The second control: the flag is ON but there is no third party. Separates "the
// flag emits a dial" from "a DISCOVERED PEER emits a dial" — without it, a build
// that dialed on the flag alone would still pass the positive leg's counter.
#[test]
#[ignore = "binary-dep e2e (zenohd + wz-ap-demo --features routing-peer); Layer Z runs via --ignored"]
fn wz_peer_with_autoconnect_and_no_third_party_dials_nothing() {
    let demo = wz_ap_demo_binary();
    let port_res = PortReservation::pick();
    let router_port = port_res.port();

    // R alone — the flood carries no node wz is not already attached to.
    let (mut router, _router_log) = spawn_router(router_port);

    let (mut wz_guard, mut wz_reader) =
        spawn_wz_peer(&demo, router_port, WZ_ZID, Autoconnect::DefaultStrategy);
    drop(port_res);

    let ingested = wait_for_substring(
        &mut wz_reader,
        "ingested neighbour link-state",
        Duration::from_secs(20),
    );

    graceful_terminate(wz_guard.child_mut(), Duration::from_secs(5));
    let captured = read_captured(&mut wz_reader);
    let _ = router.child_mut().kill();
    let _ = router.child_mut().wait();
    eprintln!("--- wz peer stderr ---\n{captured}");

    ingested.unwrap_or_else(|c| {
        panic!(
            "wz peer never ingested R's link-state within 20s — with no flood at all \
             this leg proves nothing about the policy.\n\
             --- wz peer stderr at deadline ---\n{c}"
        )
    });

    assert!(
        !captured.contains("autoconnected to gossip-discovered"),
        "wz peer must report NO gossip-autoconnect dial when the flood carries no \
         admissible third party — the counter must bind to a DISCOVERED peer, not to \
         the --autoconnect flag.\n--- wz peer stderr ---\n{captured}"
    );
    assert_dial_ledger(
        &captured,
        1,
        0,
        "with no third party wz must dial only its argv target and accept nothing",
    );
}

/// Legs 4/5 share everything but the strategy value, and the third party's zid is
/// ABOVE wz's — the only arrangement in which the two strategies disagree.
/// Returns the wz peer's captured stderr.
fn run_strategy_leg(strategy: &'static str, expects_a_dial: bool) -> String {
    let demo = wz_ap_demo_binary();
    let port_res = PortReservation::pick();
    let peer_port = port_res.next_port();
    let router_port = port_res.port();

    let (mut router, _router_log) = spawn_router(router_port);
    // may_dial = false throughout: the question is what WZ decides, so the foreign
    // peer must not be able to form the link on its own and mask the answer.
    let (mut peer, _peer_log) = spawn_third_party(peer_port, HIGH_PEER_ID, router_port, false);

    let (mut wz_guard, mut wz_reader) =
        spawn_wz_peer(&demo, router_port, WZ_ZID, Autoconnect::Strategy(strategy));
    drop(port_res);

    // The `always` leg asserts a dial and must settle on the FACE; the decline
    // leg has no such event and settles on the flood. See `settle_needle`.
    let ingested = wait_for_substring(
        &mut wz_reader,
        &settle_needle(expects_a_dial, HIGH_PEER_ID),
        Duration::from_secs(20),
    );

    graceful_terminate(wz_guard.child_mut(), Duration::from_secs(5));
    let captured = read_captured(&mut wz_reader);
    let _ = peer.child_mut().kill();
    let _ = peer.child_mut().wait();
    let _ = router.child_mut().kill();
    let _ = router.child_mut().wait();
    eprintln!("--- wz peer stderr (strategy {strategy}) ---\n{captured}");

    ingested.unwrap_or_else(|c| {
        panic!(
            "wz peer never ingested a link-state within 20s under strategy \
             `{strategy}` — nothing was discovered, so neither leg's verdict is a \
             policy decision.\n--- wz peer stderr at deadline ---\n{c}"
        )
    });
    captured
}

// wz-proves: scouting-autoconnect wz->zenohd partial
//
// Half of the `--autoconnect-strategy` pair. `always` is zenoh's default
// (`DEFAULT_CONFIG.json5` `autoconnect_strategy`) and, until R311y431, was
// unreachable from this demo — it hardcoded `greater-zid`. Here wz's zid is the
// LOWER, so `always` is the ONLY strategy that produces this dial.
#[test]
#[ignore = "binary-dep e2e (2x zenohd + wz-ap-demo --features routing-peer); Layer Z runs via --ignored"]
fn wz_peer_always_strategy_dials_a_peer_with_a_greater_zid() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(wz_peer_always_strategy_dials_a_peer_with_a_greater_zid),
        &[wz_codegen_build::ZENOHD_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let captured = run_strategy_leg("always", true);
    assert!(
        captured.contains(&gossip_dial_line(1)),
        "under `always` wz must dial the discovered peer even though ITS zid is the \
         greater — that is exactly what distinguishes the strategy from \
         `greater-zid`.\n--- wz peer stderr ---\n{captured}"
    );
    assert_dial_ledger(
        &captured,
        2,
        0,
        "wz must have initiated both links under `always`",
    );
}

// wz-proves: scouting-autoconnect wz->zenohd partial
//
// The other half: the SAME fixture, the SAME discovered peer, one flag value
// different — and the dial is gone. This is what makes the strategy a real
// option rather than a label.
#[test]
#[ignore = "binary-dep e2e (2x zenohd + wz-ap-demo --features routing-peer); Layer Z runs via --ignored"]
fn wz_peer_greater_zid_strategy_declines_a_peer_with_a_greater_zid() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            wz_peer_greater_zid_strategy_declines_a_peer_with_a_greater_zid
        ),
        &[wz_codegen_build::ZENOHD_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let captured = run_strategy_leg("greater-zid", false);
    assert!(
        !captured.contains("autoconnected to gossip-discovered"),
        "under `greater-zid` wz must DECLINE a discovered peer whose zid is greater \
         than its own; a dial here means the strategy flag is not reaching the \
         policy.\n--- wz peer stderr ---\n{captured}"
    );
    assert_dial_ledger(
        &captured,
        1,
        0,
        "under `greater-zid` only the static --connect dial may happen",
    );
}

/// Legs 6/7: the gossip subsystem — the only one the pinned upstream has — with
/// wz joining under an EXPLICIT `--peer-mode <mode>`, one value per leg. Returns
/// the wz peer's captured stderr plus the router's.
///
/// R2235 — the word that left is "stock". Until the 1.10.0 pin these two legs
/// were the ones that withheld `routing/peer/mode` while legs 1-5 supplied it,
/// and "stock" named that contrast. The key is now a deprecated no-op, no leg
/// passes it, and the only thing still varying here is wz's own flag.
fn run_subsystem_leg(wz_peer_mode: &'static str, expects_a_dial: bool) -> (String, String) {
    let demo = wz_ap_demo_binary();
    let port_res = PortReservation::pick();
    let peer_port = port_res.next_port();
    let router_port = port_res.port();

    let (mut router, mut router_log) = spawn_router(router_port);
    // may_dial = false: the question is whether WZ dials, so the foreign peer
    // must not be able to form the link itself and mask the answer.
    let (mut peer, _peer_log) = spawn_third_party(peer_port, PEER_ID, router_port, false);

    let stderr = tempfile::tempfile().expect("tempfile for wz peer stderr");
    let writer = stderr.try_clone().expect("dup wz peer stderr handle");
    let mut wz_guard = ChildGuard::wrap(
        "wz-ap-demo peer (--peer-mode)",
        Command::new(&demo)
            .arg("--peer")
            .arg("127.0.0.1:0")
            .arg("--connect")
            .arg(format!("127.0.0.1:{router_port}"))
            .arg("--zid")
            .arg(WZ_ZID)
            .arg("--autoconnect")
            .arg("--peer-mode")
            .arg(wz_peer_mode)
            .env("RUST_LOG", "info")
            .stdout(Stdio::null())
            .stderr(Stdio::from(writer))
            .spawn()
            .expect("spawn wz-ap-demo peer"),
    );
    let mut wz_reader = stderr;
    drop(port_res);

    // The gossip-mode leg asserts a dial and must settle on the FACE; the
    // wrong-mode leg has no such event and settles on the flood.
    let ingested = wait_for_substring(
        &mut wz_reader,
        &settle_needle(expects_a_dial, PEER_ID),
        Duration::from_secs(20),
    );

    graceful_terminate(wz_guard.child_mut(), Duration::from_secs(5));
    let captured = read_captured(&mut wz_reader);
    let _ = peer.child_mut().kill();
    let _ = peer.child_mut().wait();
    let _ = router.child_mut().kill();
    let _ = router.child_mut().wait();
    let router_captured = read_captured(&mut router_log);
    eprintln!("--- wz peer stderr (--peer-mode {wz_peer_mode}) ---\n{captured}");

    ingested.unwrap_or_else(|c| {
        panic!(
            "wz peer never ingested a link-state within 20s under --peer-mode \
             `{wz_peer_mode}` — the gossip subsystem's flood did not arrive, so this \
             leg's verdict is not a mode decision.\n\
             --- wz peer stderr at deadline ---\n{c}"
        )
    });
    (captured, router_captured)
}

// wz-proves: scouting-autoconnect zenohd->wz
// wz-proves: scouting-autoconnect wz->zenohd
//
// The claim this leg adds over leg 1 is the SUBSYSTEM: nothing here is
// configured for wz. Both zenohd run zenoh's own defaults, and wz still decodes
// the gossip flood, learns the third party's locators and dials it — so the
// autoconnect policy is proven in the mode a stock zenoh deployment actually
// runs, not only in the one wz was written for.
#[test]
#[ignore = "binary-dep e2e (2x stock zenohd + wz-ap-demo --features routing-peer); Layer Z runs via --ignored"]
fn wz_peer_in_gossip_mode_autoconnects_inside_a_stock_zenoh_subsystem() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            wz_peer_in_gossip_mode_autoconnects_inside_a_stock_zenoh_subsystem
        ),
        &[wz_codegen_build::ZENOHD_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let (captured, router_captured) = run_subsystem_leg("peer-to-peer", true);
    assert!(
        captured.contains(&gossip_dial_line(1)),
        "wz must gossip-autoconnect inside a STOCK (peer_to_peer) subsystem under \
         --peer-mode peer-to-peer.\n--- wz peer stderr ---\n{captured}"
    );
    assert_dial_ledger(
        &captured,
        2,
        0,
        "wz must have INITIATED both links; the foreign peer cannot dial",
    );
    // The R311y431 add_link twin of leg 1's propagate regression: in GOSSIP mode
    // the new neighbour must be introduced by the 2-entry delta unconditionally,
    // since the gossip re-flood relays direct neighbours only and never taught the
    // router our psid for it.
    assert!(
        !router_captured.contains("unknown link mapping"),
        "the router rejected an edge in wz's gossip-mode link-state: the new \
         neighbour's psid was never introduced on that link.\n\
         --- zenohd router log ---\n{router_captured}"
    );
}

// wz-proves: scouting-autoconnect zenohd->wz partial
//
// The mode PAIR: the same subsystem, the same flood, wz in the WRONG mode.
// The linkstate ingest rebuilds edges and then GCs whatever the update left
// unreachable — and a gossip entry carries no links, so the third party is
// unreachable by construction and is deleted the moment it arrives. Without this
// half, `--peer-mode` would be a flag with no demonstrated effect.
#[test]
#[ignore = "binary-dep e2e (2x stock zenohd + wz-ap-demo --features routing-peer); Layer Z runs via --ignored"]
fn wz_peer_in_linkstate_mode_discovers_nothing_in_a_stock_zenoh_subsystem() {
    if wz_codegen_build::enter_network(
        "multicast-loopback",
        &wz_codegen_build::libtest_name!(
            wz_peer_in_linkstate_mode_discovers_nothing_in_a_stock_zenoh_subsystem
        ),
        &[wz_codegen_build::ZENOHD_FIXTURE],
    ) == wz_codegen_build::NetworkRun::RanInChild
    {
        return;
    }
    let (captured, _router) = run_subsystem_leg("linkstate", false);
    assert!(
        !captured.contains("autoconnected to gossip-discovered"),
        "under --peer-mode linkstate in a gossip subsystem wz must NOT dial: the \
         reachability GC removes the announcement before it can become a \
         candidate.\n--- wz peer stderr ---\n{captured}"
    );
    assert_dial_ledger(
        &captured,
        1,
        0,
        "in the wrong mode only the static --connect dial may happen",
    );
}
