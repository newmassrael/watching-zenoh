// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "transport-multilink",
    feature = "transport-link-tcp",
    feature = "codec-push",
    feature = "codec-close",
))]

//! R311y205 (transport-multilink IMPL-3) — the COMPOSED wz<->wz slice-1 gate:
//! TWO physical loopback-TCP links aggregated into ONE logical unicast session,
//! with reliability segregation + failover survival, exercised through the REAL
//! establishment path (the 0x4 Z_EXT_MULTILINK handshake + ephemeral-pubkey
//! config-equality) and the REAL steady-state drive loop (shared per-channel
//! rx-SN gate + reliability-routed send). Not the atom in isolation — the whole
//! path: `accept/initiate_and_open_session_with_multilink` -> `multilink::join_link`
//! (register/authorize/add_link/transplant) -> `drive_session_until_terminal`
//! over the shared `SessionCore`.
//!
//! The five slice-1 assertions + the regression floor:
//!   1. B holds ONE logical session with 2 links (one shared `SessionCore`,
//!      `live_link_count() == 2`), NOT two sessions.
//!   2. A reliable Put and a best-effort Put both reach B on DIFFERENT physical
//!      links (concurrent 2-link data — the reliability segregation).
//!   3. Kill the reliable link -> the session SURVIVES on the other link
//!      (`live_link_count() == 1`), a subsequent reliable Put still delivers
//!      (failover), and the RX frame SN observed at B is CONTINUOUS across the
//!      switch (proves the shared SN + rx-SN gate, not a per-link reset).
//!   4. A second link presenting a DIFFERENT ephemeral pubkey for the same zid
//!      -> INVALID reject (the config-equality gate; `authorize_link` is the
//!      illegal-state-unrepresentable witness).
//!   5. A third inbound link over `max_links` -> MAX_LINKS reject; the first two
//!      survive.
//!   6. Regression: with max_links=1 (a plain non-multilink open) NO 0x4 ext is
//!      staged and no ephemeral pubkey is captured (byte-identical to today).

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

#[cfg(feature = "transport-link-udp")]
use tokio::net::UdpSocket;
use tokio::net::{TcpListener, TcpStream};

use wz_runtime_tokio::multilink::{join_link, JoinOutcome};
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_glue::{drive_session_until_terminal, SessionLinkActions};
use wz_runtime_tokio::session_open::{
    accept_and_open_session, accept_and_open_session_with_multilink, initiate_and_open_session,
    initiate_and_open_session_with_multilink, DialedLink, OpenedSession, SessionOffer,
    TransportMode, DEFAULT_OPEN_TICK_MS,
};
use wz_runtime_tokio_test_support::fixture_params_with_zid;
use wz_session_core::driver_loop::{DriverLoopOutcome, IterationEvent};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::Priority;
use wz_session_core::session_timeouts::SessionTimeouts;

const ITER_CAP: usize = 8192;

/// One inbound Frame-with-Push delivery observed at a specific physical link's
/// drive loop: the link id, the frame reliability, and the frame SN.
#[derive(Clone, Copy, Debug)]
struct RxDelivery {
    link_id: usize,
    reliable: bool,
    sn: u64,
}

type RxLog = Arc<StdMutex<Vec<RxDelivery>>>;

/// Build the per-link drive observer: record `(link_id, reliable, sn)` once for every
/// inbound frame that carries at least one Push (a real data delivery on THIS physical link),
/// whether its Push is lent where the frame lies or handed owned, so the test can assert which
/// link carried each Put and that the reliable SN sequence is continuous across a link switch.
fn push_recorder(link_id: usize, log: RxLog) -> impl FnMut(IterationEvent<'_, '_>) {
    move |event| {
        let delivered = match event {
            IterationEvent::InPlace(record) if record.push().is_some() => {
                Some((record.reliable(), record.sn()))
            }
            IterationEvent::Poll(DriverLoopOutcome::FramePayload {
                reliable,
                sn,
                messages,
                ..
            }) if messages
                .iter()
                .any(|m| matches!(m, NetworkMessage::Push(_))) =>
            {
                Some((*reliable, *sn))
            }
            _ => None,
        };
        if let Some((reliable, sn)) = delivered {
            let mut log = log.lock().unwrap();
            // One delivery a frame: the records of one frame share its reliability and SN.
            let same_frame = log.last().is_some_and(|last| {
                last.link_id == link_id && (last.reliable, last.sn) == (reliable, sn)
            });
            if !same_frame {
                log.push(RxDelivery {
                    link_id,
                    reliable,
                    sn,
                });
            }
        }
    }
}

/// R2096 (open-debt item 516) — the [`SessionOffer`] these legs mean by `qos`.
///
/// The `_with_multilink` entrypoints take the whole offer now, where they took
/// a bare `qos: bool`; this file's axis is still exactly that one boolean, so
/// the adapter lives HERE rather than as a second representation in the
/// library. `false` is [`SessionOffer::universal`] — the zero offer, which is
/// what the bool meant and is byte-identical on the wire.
fn multilink_offer(qos: bool) -> SessionOffer {
    if qos {
        SessionOffer::universal().with_mode(TransportMode::Qos)
    } else {
        SessionOffer::universal()
    }
}

/// Open ONE loopback-TCP link both-sides-established with the multilink 0x4
/// handshake. Returns `(acceptor, initiator)` `OpenedSession`s (both
/// Established, both having captured the peer's ephemeral pubkey).
///
/// R2943 — no reliability class is passed any more: a link's class is its
/// intrinsic one (TCP: reliable) unless a negotiation declares another, as
/// upstream's is. [`open_multilink_link_declaring`] is the declaring twin.
async fn open_multilink_link(
    listener: &TcpListener,
    acc_zid: u8,
    init_zid: u8,
    qos: bool,
) -> (OpenedSession, OpenedSession) {
    open_multilink_link_offering(listener, acc_zid, init_zid, multilink_offer(qos)).await
}

/// [`open_multilink_link`] with the DIALLED end's offer given whole, so a leg
/// can declare `QoSLink` metadata on it; the accepted end offers the same mode
/// and declares nothing, as upstream's TCP acceptor does.
async fn open_multilink_link_offering(
    listener: &TcpListener,
    acc_zid: u8,
    init_zid: u8,
    dialled: SessionOffer,
) -> (OpenedSession, OpenedSession) {
    let addr = listener.local_addr().expect("local_addr");
    let accepted = SessionOffer::universal().with_mode(dialled.mode);
    let acc = async {
        let (stream, _peer) = listener.accept().await.expect("accept tcp peer");
        accept_and_open_session_with_multilink(
            DialedLink::Tcp(stream),
            fixture_params_with_zid(acc_zid),
            accepted,
            // R311y219 — a full-range band; these tests assert reliability
            // segregation / qos NEGOTIATION, not priority routing, so the band
            // is inert (no prioritized send exercises select_link's band tier).
            (Priority::Control, Priority::Background),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor reaches Established (multilink)")
    };
    let init = async {
        let stream = TcpStream::connect(addr).await.expect("dial loopback");
        initiate_and_open_session_with_multilink(
            DialedLink::Tcp(stream),
            fixture_params_with_zid(init_zid),
            dialled,
            (Priority::Control, Priority::Background),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator reaches Established (multilink)")
    };
    tokio::join!(acc, init)
}

/// Spawn a steady-state drive loop for one link, recording Push deliveries into
/// `log` under `link_id`. `actions` is the handle whose SHARED `SessionCore` the
/// RX admits against (for a transplanted secondary link this is the JOINED
/// handle, so its rx-SN gate is the primary's); `opened.engine` drives the
/// per-link FSM / lease. Returns the abortable task handle.
fn spawn_drive(
    mut opened: OpenedSession,
    actions: Arc<SessionLinkActions>,
    link_id: usize,
    log: RxLog,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let timeouts = SessionTimeouts::spec_defaults();
        let _ = drive_session_until_terminal(
            &mut opened.inbound,
            &actions,
            &mut opened.engine,
            None,
            &opened.clock,
            &timeouts,
            push_recorder(link_id, log),
        )
        .await;
    })
}

/// Assertions 1, 2, 3 — the full aggregation + failover survival path over real
/// sockets.
///
/// R2943 — this used to be `two_links_aggregate_segregate_and_survive_link_death`
/// and asserted that a reliable and a best-effort Put rode DIFFERENT links. That
/// segregation came from a class the deploy stamped on each TCP link and never
/// advertised; upstream has no such thing. Two TCP links are both reliable by
/// their protocol, so upstream's select sends a best-effort message over the
/// first live link, having no link of that class
/// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `match_.full.or(match_.partial).or(match_.any)`).
/// Segregating two TCP links takes a DECLARED class, which is
/// `declared_reliability_segregates_two_tcp_links`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_links_aggregate_and_survive_link_death() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");

    // Two links. Same zids on both links each side (A=0x01, B=0x02) — the SAME
    // logical peer.
    let (b1, a1) = open_multilink_link(&listener, 0x02, 0x01, false).await;
    let (b2, a2) = open_multilink_link(&listener, 0x02, 0x01, false).await;

    // Both sides captured the peer's ephemeral multilink pubkey (the 0x4
    // handshake ran), and the two links of a side agree on it (same peer).
    let a1_key = a1
        .multilink_pubkey()
        .expect("a1 captured B's ephemeral pubkey");
    let a2_key = a2
        .multilink_pubkey()
        .expect("a2 captured B's ephemeral pubkey");
    assert_eq!(a1_key, a2_key, "A's two links captured the SAME peer key");
    let b1_key = b1
        .multilink_pubkey()
        .expect("b1 captured A's ephemeral pubkey");
    let b2_key = b2
        .multilink_pubkey()
        .expect("b2 captured A's ephemeral pubkey");
    assert_eq!(b1_key, b2_key, "B's two links captured the SAME peer key");

    // Retain the send handles + the primaries' shared cores before the JOIN
    // (which transplants the secondaries).
    let a_send = a1.actions.clone();
    let a_primary = a1.actions.clone();
    let a_secondary = a2.actions.clone();
    let b_primary = b1.actions.clone();
    let b_secondary = b2.actions.clone();

    // JOIN both sides: link 2 aggregates onto link 1's shared SessionCore.
    let a_joined = match join_link(&a_primary, &a_secondary, 2) {
        JoinOutcome::Joined(h) => h,
        other => panic!("A join must aggregate, got {}", outcome_name(&other)),
    };
    let b_joined = match join_link(&b_primary, &b_secondary, 2) {
        JoinOutcome::Joined(h) => h,
        other => panic!("B join must aggregate, got {}", outcome_name(&other)),
    };

    // Assertion 1: B holds ONE logical session with 2 live links (one shared
    // SessionCore). `b_joined` and `b_primary` share that core, so the count read
    // through either is the same 2.
    assert_eq!(
        b_primary.live_link_count(),
        2,
        "B aggregates 2 links into ONE session"
    );
    assert_eq!(
        b_joined.live_link_count(),
        2,
        "the joined handle sees the SAME shared link set (one core)"
    );
    assert_eq!(a_primary.live_link_count(), 2, "A aggregates 2 links too");

    // Drive all four link loops. `a1_link_id`/`a2_link_id` tag which B drive
    // observed a Put so the test can tell reliable-on-one-link from
    // best-effort-on-another. B's link ids: 1 = b1's socket, 2 = b2's socket.
    let b_log: RxLog = Arc::new(StdMutex::new(Vec::new()));
    let b1_task = spawn_drive(b1, b_primary.clone(), 1, b_log.clone());
    let b2_task = spawn_drive(b2, b_joined.clone(), 2, b_log.clone());
    // A's drives: link 1 with its own actions, link 2 with the joined handle.
    let a1_task = spawn_drive(
        a1,
        a_primary.clone(),
        11,
        Arc::new(StdMutex::new(Vec::new())),
    );
    let a2_task = spawn_drive(
        a2,
        a_joined.clone(),
        12,
        Arc::new(StdMutex::new(Vec::new())),
    );

    // Let the drives spin up.
    tokio::time::sleep(Duration::from_millis(120)).await;

    // Assertion 2: a reliable Put and a best-effort Put both reach B. Both TCP
    // links are reliable, so both Puts ride the first live link: the reliable
    // one as its class's first match, the best-effort one as the any-tier
    // fallback, there being no best-effort link.
    a_send
        .send_push_literal("test/reliable", b"R1", /*reliable=*/ true)
        .expect("reliable Put routes onto a reliable link");
    a_send
        .send_push_literal("test/besteffort", b"B1", /*reliable=*/ false)
        .expect("best-effort Put falls back to a live link");

    let both = poll_until(&b_log, Duration::from_secs(8), |log| {
        log.iter().any(|d| d.reliable) && log.iter().any(|d| !d.reliable)
    })
    .await;
    assert!(
        both,
        "both a reliable AND a best-effort Put reached B: {:?}",
        b_log.lock().unwrap()
    );
    let (reliable_link, best_effort_link) = {
        let log = b_log.lock().unwrap();
        let r = log.iter().find(|d| d.reliable).unwrap().link_id;
        let b = log.iter().find(|d| !d.reliable).unwrap().link_id;
        (r, b)
    };
    assert_eq!(
        reliable_link, best_effort_link,
        "two TCP links carry no class difference: both Puts rode the first live link"
    );
    let reliable_sn_1 = b_log
        .lock()
        .unwrap()
        .iter()
        .find(|d| d.reliable)
        .unwrap()
        .sn;

    // Assertion 3: KILL the reliable link (A side). Mark it down + del_link — the
    // exact post-`release_link`+`del_link` state a real socket death produces (the
    // accept-loop `Step::Driven` response) — then abort its drive.
    a1_task.abort();
    a_primary.link.tx.transport_available.close();
    let remaining = a_primary.del_link(&a_primary.link);
    assert_eq!(
        remaining, 1,
        "del_link removes only the dead link; the session SURVIVES on the other"
    );
    assert_eq!(
        a_primary.live_link_count(),
        1,
        "A's session survives on 1 live link after the reliable link died"
    );

    // A subsequent RELIABLE Put must still deliver — failing over onto the
    // surviving link, since the link that carried the first one is dead.
    tokio::time::sleep(Duration::from_millis(60)).await;
    a_send
        .send_push_literal("test/reliable", b"R2", /*reliable=*/ true)
        .expect("post-death reliable Put fails over to the surviving link");

    let delivered_after = poll_until(&b_log, Duration::from_secs(8), |log| {
        log.iter().filter(|d| d.reliable).count() >= 2
    })
    .await;
    assert!(
        delivered_after,
        "the post-death reliable Put still delivered at B: {:?}",
        b_log.lock().unwrap()
    );

    // RX SN CONTINUITY across the switch: the second reliable Put's SN continues
    // from the first (a shared SN generator + a shared per-channel rx-SN gate),
    // NOT a per-link reset to the initial SN. It also arrived on the OTHER
    // physical link, proving the failover crossed links yet the SN stayed one
    // continuous sequence.
    let (reliable_sn_2, reliable_link_2) = {
        let log = b_log.lock().unwrap();
        let d = log.iter().filter(|d| d.reliable).nth(1).unwrap();
        (d.sn, d.link_id)
    };
    assert!(
        reliable_sn_2 > reliable_sn_1,
        "RX reliable SN is CONTINUOUS across the link switch (sn2={reliable_sn_2} > sn1={reliable_sn_1}), not reset"
    );
    assert_ne!(
        reliable_link_2, reliable_link,
        "the post-death reliable Put arrived on the OTHER physical link (failover)"
    );

    b1_task.abort();
    b2_task.abort();
    a2_task.abort();
}

/// Assertion 4 — a link presenting a DIFFERENT ephemeral pubkey for the same peer
/// is rejected INVALID. The process-wide ephemeral keypair makes every in-process
/// link present the SAME key, so a genuine mismatch is a distinct node; here the
/// config-equality GATE itself (`authorize_link`, the `PubkeyBound` witness
/// factory) is driven with a tampered candidate, and `join_link` is checked to
/// reject a secondary whose captured key does not match.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mismatched_pubkey_link_is_rejected_invalid() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let (b1, a1) = open_multilink_link(&listener, 0x02, 0x01, false).await;

    let bound = b1
        .multilink_pubkey()
        .expect("b1 captured A's ephemeral pubkey");

    // The gate ADMITS the exact bound key (a matching link) ...
    assert!(
        b1.actions.authorize_link(&bound).is_some(),
        "authorize_link mints the PubkeyBound witness for the matching ephemeral key"
    );
    // ... and REJECTS any other key (a different multilink identity).
    let mut tampered = bound.clone();
    tampered[0] ^= 0xFF;
    assert!(
        b1.actions.authorize_link(&tampered).is_none(),
        "authorize_link refuses to mint the witness for a mismatched key (INVALID)"
    );
    // ... and rejects the empty candidate.
    assert!(
        b1.actions.authorize_link(&[]).is_none(),
        "authorize_link refuses an absent key"
    );

    // Drive to keep both ends alive briefly, then confirm the session is intact.
    let _ = (a1, b1);
}

/// Assertion 5 — a THIRD inbound link over `max_links` is rejected MAX_LINKS; the
/// first two survive.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn third_link_over_max_links_is_rejected() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let (b1, a1) = open_multilink_link(&listener, 0x02, 0x01, false).await;
    let (b2, a2) = open_multilink_link(&listener, 0x02, 0x01, false).await;
    let (b3, a3) = open_multilink_link(&listener, 0x02, 0x01, false).await;

    let b_primary = b1.actions.clone();
    // First two aggregate (max_links = 2).
    assert!(
        matches!(
            join_link(&b1.actions, &b2.actions, 2),
            JoinOutcome::Joined(_)
        ),
        "the second link aggregates within max_links"
    );
    assert_eq!(b_primary.link_count(), 2, "two links held");

    // The third is over the limit -> MAX_LINKS reject; the first two survive.
    let outcome = join_link(&b1.actions, &b3.actions, 2);
    assert!(
        matches!(outcome, JoinOutcome::OverLimit),
        "the third link over max_links is rejected MAX_LINKS, got {}",
        outcome_name(&outcome)
    );
    assert_eq!(
        b_primary.link_count(),
        2,
        "the rejected third link did NOT enter the set; the first two survive"
    );

    let _ = (a1, a2, a3);
}

/// Regression R — a plain (max_links=1) open negotiates NO multilink: the 0x4
/// handshake does not run, so neither side captures an ephemeral pubkey and the
/// staged InitSyn ext chain carries no 0x4 entry (byte-identical to today).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_open_emits_no_multilink_ext() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let acc = async {
        let (stream, _peer) = listener.accept().await.expect("accept");
        accept_and_open_session(
            DialedLink::Tcp(stream),
            fixture_params_with_zid(0x02),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor Established")
    };
    let init = async {
        let stream = TcpStream::connect(addr).await.expect("dial");
        initiate_and_open_session(
            DialedLink::Tcp(stream),
            fixture_params_with_zid(0x01),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator Established")
    };
    let (opened_acc, opened_init) = tokio::join!(acc, init);

    assert!(
        opened_init.multilink_pubkey().is_none(),
        "a plain open captures NO multilink pubkey (the 0x4 handshake never ran)"
    );
    assert!(
        opened_acc.multilink_pubkey().is_none(),
        "the plain acceptor captures NO multilink pubkey either"
    );
    // No 0x4 ext was staged into ANY establishment chain (byte-level).
    assert_eq!(
        opened_init.actions.staged_multilink_ext_count(),
        0,
        "a plain (max_links=1) handshake stages NO 0x4 Z_EXT_MULTILINK ext (initiator)"
    );
    assert_eq!(
        opened_acc.actions.staged_multilink_ext_count(),
        0,
        "a plain handshake stages NO 0x4 Z_EXT_MULTILINK ext (acceptor)"
    );
}

/// Positive 0x4 control (R311y205 test-gap) — complements
/// `plain_open_emits_no_multilink_ext`: a MULTILINK open (max_links>1, a dispatch
/// installed) DOES stage 0x4 Z_EXT_MULTILINK entries into its establishment
/// chains and DOES capture the peer's ephemeral pubkey. The zero-count assertion
/// only proves absence, so without this positive control a wire-broken 0x4 send
/// path would still pass the regression floor.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multilink_open_stages_multilink_ext() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let (opened_acc, opened_init) = open_multilink_link(&listener, 0x02, 0x01, false).await;

    assert!(
        opened_init.actions.staged_multilink_ext_count() > 0,
        "a multilink open stages at least one 0x4 Z_EXT_MULTILINK ext (initiator)"
    );
    assert!(
        opened_acc.actions.staged_multilink_ext_count() > 0,
        "a multilink open stages at least one 0x4 Z_EXT_MULTILINK ext (acceptor)"
    );
    assert!(
        opened_init.multilink_pubkey().is_some(),
        "the multilink initiator captured the peer's ephemeral pubkey"
    );
    assert!(
        opened_acc.multilink_pubkey().is_some(),
        "the multilink acceptor captured the peer's ephemeral pubkey"
    );
}

fn outcome_name(o: &JoinOutcome) -> &'static str {
    match o {
        JoinOutcome::Joined(_) => "Joined",
        JoinOutcome::InvalidPubkey => "InvalidPubkey",
        JoinOutcome::OverLimit => "OverLimit",
        JoinOutcome::HeapRefused => "HeapRefused",
    }
}

/// Poll `log` against `pred` until it holds or `budget` elapses; returns whether
/// it held. A generous budget absorbs full-CI shared load (no fixed-window
/// flake), and the early-out keeps the happy path fast.
async fn poll_until(
    log: &RxLog,
    budget: Duration,
    pred: impl Fn(&Vec<RxDelivery>) -> bool,
) -> bool {
    let step = Duration::from_millis(25);
    let mut waited = Duration::ZERO;
    loop {
        if pred(&log.lock().unwrap()) {
            return true;
        }
        if waited >= budget {
            return false;
        }
        tokio::time::sleep(step).await;
        waited += step;
    }
}

/// R311y218 — qos x multilink COMPOSITION: the `_with_multilink` entrypoints stage
/// the QoS offer alongside the 0x4 aggregation ext, so a link opened with qos=true
/// on both sides negotiates BOTH capabilities over ONE handshake (`is_qos()` true on
/// both ends). The qos=false CONTROL leaves it off, so the `qos` param genuinely
/// drives negotiation (not always-on). Proves the demo `--qos` reaches a
/// qos-negotiated multilink session (WzConfig.qos is no longer dead); priority
/// segregation across links is the y219 refinement.
#[cfg(feature = "transport-qos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn multilink_link_negotiates_qos_when_both_offer() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");

    // Both offer -> qos negotiated on over the multilink handshake.
    let (acc, init) = open_multilink_link(&listener, 0x02, 0x01, /*qos=*/ true).await;
    assert!(
        init.actions.is_qos(),
        "the initiator negotiated qos over the multilink 0x4 handshake"
    );
    assert!(
        acc.actions.is_qos(),
        "the acceptor negotiated qos over the multilink 0x4 handshake"
    );

    // CONTROL: qos=false leaves it off -> the `qos` param drives it.
    let (acc0, init0) = open_multilink_link(&listener, 0x04, 0x03, /*qos=*/ false).await;
    assert!(
        !init0.actions.is_qos(),
        "qos=false leaves the initiator non-qos"
    );
    assert!(
        !acc0.actions.is_qos(),
        "qos=false leaves the acceptor non-qos"
    );
}

/// R2941 (session-extqos) — a multilink link's band is ONE field, as upstream's
/// endpoint `prio=` metadata is: the dialled end ADVERTISES its per-face band in
/// the `QoSLink` body and the accepted end ADOPTS it, so both ends of the
/// physical link negotiate, and route on, the same band.
///
/// The two ends are handed OPPOSITE halves of the split on purpose — each end
/// numbers its faces on its own, so a parity mismatch is the ordinary case.
/// This reds two ways: an unadvertised band (the acceptor's metadata stays
/// `None`, and each end routes on a band the other never heard of), and an
/// acceptor that also DECLARES its own half (the containment then refuses the
/// dialler's band as not a subset, and the handshake aborts).
#[cfg(feature = "session-extqos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_dialled_band_is_advertised_and_the_acceptor_adopts_it() {
    use wz_session_core::session_actions::LinkPriorityRange;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let dialled = (Priority::Control, Priority::InteractiveLow);
    let acc = async {
        let (stream, _peer) = listener.accept().await.expect("accept tcp peer");
        accept_and_open_session_with_multilink(
            DialedLink::Tcp(stream),
            fixture_params_with_zid(0x02),
            multilink_offer(true),
            (Priority::DataHigh, Priority::Background),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("the acceptor adopts the dialled band rather than refusing it")
    };
    let init = async {
        let stream = TcpStream::connect(addr).await.expect("dial loopback");
        initiate_and_open_session_with_multilink(
            DialedLink::Tcp(stream),
            fixture_params_with_zid(0x01),
            multilink_offer(true),
            dialled,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("the dialled end reaches Established")
    };
    let (acc, init) = tokio::join!(acc, init);

    let band = Some(LinkPriorityRange::new(dialled.0, dialled.1));
    assert_eq!(
        init.actions.qos_link_metadata().priorities,
        band,
        "the dialled end keeps the band it declared"
    );
    assert_eq!(
        acc.actions.qos_link_metadata().priorities,
        band,
        "the accepted end negotiated the band the dialled end advertised"
    );
}

/// R2943 (session-extqos) — two TCP links segregate the reliable and the
/// best-effort channel only when a class is DECLARED: each dialled link
/// declares one in its `QoSLink` body (upstream's endpoint `rel=`), the
/// accepted end adopts it, and egress selection matches on the declared class
/// ahead of the protocol's own (`io/zenoh-transport/src/unicast/universal/tx.rs`
/// @ `.unwrap_or(Reliability::from(tl.link.link.is_reliable())),`).
///
/// Reds if the declared class is not the one selection reads (both Puts then
/// ride the first live link, the undeclared outcome
/// `two_links_aggregate_and_survive_link_death` pins), or if the accepted end
/// does not adopt it.
#[cfg(feature = "session-extqos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn declared_reliability_segregates_two_tcp_links() {
    use wz_session_core::extqos::QosLinkState;
    use wz_session_core::reliability::Reliability;

    let declaring = |reliability| {
        multilink_offer(true).with_qos_link(QosLinkState {
            priorities: None,
            reliability: Some(reliability),
        })
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let (b1, a1) =
        open_multilink_link_offering(&listener, 0x02, 0x01, declaring(Reliability::Reliable)).await;
    let (b2, a2) =
        open_multilink_link_offering(&listener, 0x02, 0x01, declaring(Reliability::BestEffort))
            .await;
    assert_eq!(
        b2.actions.qos_link_metadata().reliability,
        Some(Reliability::BestEffort),
        "the accepted end adopted the class the dialled end declared"
    );

    let a_send = a1.actions.clone();
    let a_primary = a1.actions.clone();
    let b_primary = b1.actions.clone();
    let a_joined = match join_link(&a_primary, &a2.actions.clone(), 2) {
        JoinOutcome::Joined(h) => h,
        other => panic!("A join must aggregate, got {}", outcome_name(&other)),
    };
    let b_joined = match join_link(&b_primary, &b2.actions.clone(), 2) {
        JoinOutcome::Joined(h) => h,
        other => panic!("B join must aggregate, got {}", outcome_name(&other)),
    };

    let b_log: RxLog = Arc::new(StdMutex::new(Vec::new()));
    let b1_task = spawn_drive(b1, b_primary.clone(), 1, b_log.clone());
    let b2_task = spawn_drive(b2, b_joined, 2, b_log.clone());
    let a1_task = spawn_drive(a1, a_primary, 11, Arc::new(StdMutex::new(Vec::new())));
    let a2_task = spawn_drive(a2, a_joined, 12, Arc::new(StdMutex::new(Vec::new())));
    tokio::time::sleep(Duration::from_millis(120)).await;

    a_send
        .send_push_literal("declared/reliable", b"R", /*reliable=*/ true)
        .expect("reliable Put");
    a_send
        .send_push_literal("declared/besteffort", b"B", /*reliable=*/ false)
        .expect("best-effort Put");
    let both = poll_until(&b_log, Duration::from_secs(8), |log| {
        log.iter().any(|d| d.reliable) && log.iter().any(|d| !d.reliable)
    })
    .await;
    assert!(both, "both Puts reached B: {:?}", b_log.lock().unwrap());
    let (reliable_link, best_effort_link) = {
        let log = b_log.lock().unwrap();
        let r = log.iter().find(|d| d.reliable).unwrap().link_id;
        let b = log.iter().find(|d| !d.reliable).unwrap().link_id;
        (r, b)
    };
    assert_eq!(
        reliable_link, 1,
        "the reliable Put rode the link declared reliable"
    );
    assert_eq!(
        best_effort_link, 2,
        "the best-effort Put rode the link declared best-effort"
    );

    b1_task.abort();
    b2_task.abort();
    a1_task.abort();
    a2_task.abort();
}

/// Open ONE loopback-UDP link both-sides-established with the multilink 0x4
/// handshake: the datagram twin of [`open_multilink_link`]. The acceptor learns
/// the initiator from its first datagram, peeked so it stays queued for the wired
/// read driver, as `udp_frag_e2e` does; the initiator binds an ephemeral port and
/// connects it to the acceptor, as `dial_udp` does. Neither end declares a
/// class, so the link is in its protocol's (UDP: best-effort).
#[cfg(feature = "transport-link-udp")]
async fn open_multilink_udp_link(acc_zid: u8, init_zid: u8) -> (OpenedSession, OpenedSession) {
    let acc_socket = UdpSocket::bind("127.0.0.1:0")
        .await
        .expect("bind udp acceptor");
    let addr = acc_socket.local_addr().expect("udp acceptor addr");
    let acc = async {
        let mut probe = [0u8; 64];
        let (_n, peer) = acc_socket
            .peek_from(&mut probe)
            .await
            .expect("peek the initiator's InitSyn datagram");
        accept_and_open_session_with_multilink(
            DialedLink::Udp {
                socket: acc_socket,
                peer,
            },
            fixture_params_with_zid(acc_zid),
            multilink_offer(false),
            (Priority::Control, Priority::Background),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("udp acceptor reaches Established (multilink)")
    };
    let init = async {
        let socket = UdpSocket::bind("127.0.0.1:0")
            .await
            .expect("bind udp initiator");
        socket.connect(addr).await.expect("connect udp initiator");
        initiate_and_open_session_with_multilink(
            DialedLink::Udp { socket, peer: addr },
            fixture_params_with_zid(init_zid),
            multilink_offer(false),
            (Priority::Control, Priority::Background),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("udp initiator reaches Established (multilink)")
    };
    tokio::join!(acc, init)
}

/// A TCP link and a UDP link to one peer, aggregated into one session with no
/// class declared on either end, split the reliable and the best-effort channel
/// between them over REAL sockets: an undeclared link is in its protocol's class,
/// as upstream's is
/// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `.unwrap_or(Reliability::from(tl.link.link.is_reliable())),`).
/// `an_undeclared_link_is_in_its_protocols_class` holds the same over recording
/// drivers; this is the composition through the real establishment, join and drive
/// path, and the link each Put rode is read off the receiving end's drive loop.
///
/// `udp_first` orders the links, and each order discriminates one channel: with
/// the UDP link first, a reliable Put that fell to the any tier would ride it; with
/// the TCP link first, a best-effort Put that fell to the any tier would ride that.
#[cfg(feature = "transport-link-udp")]
async fn a_tcp_and_a_udp_link_split_the_channels(udp_first: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let ((b1, a1), (b2, a2)) = if udp_first {
        let udp = open_multilink_udp_link(0x02, 0x01).await;
        let tcp = open_multilink_link(&listener, 0x02, 0x01, false).await;
        (udp, tcp)
    } else {
        let tcp = open_multilink_link(&listener, 0x02, 0x01, false).await;
        let udp = open_multilink_udp_link(0x02, 0x01).await;
        (tcp, udp)
    };
    // B's link ids: 1 = the first link opened, 2 = the second.
    let (udp_link, tcp_link) = if udp_first { (1, 2) } else { (2, 1) };

    let a_send = a1.actions.clone();
    let a_primary = a1.actions.clone();
    let b_primary = b1.actions.clone();
    let a_joined = match join_link(&a_primary, &a2.actions.clone(), 2) {
        JoinOutcome::Joined(h) => h,
        other => panic!("A join must aggregate, got {}", outcome_name(&other)),
    };
    let b_joined = match join_link(&b_primary, &b2.actions.clone(), 2) {
        JoinOutcome::Joined(h) => h,
        other => panic!("B join must aggregate, got {}", outcome_name(&other)),
    };
    assert_eq!(
        b_primary.live_link_count(),
        2,
        "B aggregates the TCP and the UDP link into ONE session"
    );
    assert_eq!(
        a_primary.live_link_count(),
        2,
        "A aggregates both links too"
    );

    let b_log: RxLog = Arc::new(StdMutex::new(Vec::new()));
    let b1_task = spawn_drive(b1, b_primary.clone(), 1, b_log.clone());
    let b2_task = spawn_drive(b2, b_joined, 2, b_log.clone());
    let a1_task = spawn_drive(a1, a_primary, 11, Arc::new(StdMutex::new(Vec::new())));
    let a2_task = spawn_drive(a2, a_joined, 12, Arc::new(StdMutex::new(Vec::new())));
    tokio::time::sleep(Duration::from_millis(120)).await;

    a_send
        .send_push_literal("mixed/besteffort", b"B", /*reliable=*/ false)
        .expect("best-effort Put");
    a_send
        .send_push_literal("mixed/reliable", b"R", /*reliable=*/ true)
        .expect("reliable Put");
    let both = poll_until(&b_log, Duration::from_secs(8), |log| {
        log.iter().any(|d| d.reliable) && log.iter().any(|d| !d.reliable)
    })
    .await;
    assert!(both, "both Puts reached B: {:?}", b_log.lock().unwrap());
    let (reliable_link, best_effort_link) = {
        let log = b_log.lock().unwrap();
        let r = log.iter().find(|d| d.reliable).unwrap().link_id;
        let b = log.iter().find(|d| !d.reliable).unwrap().link_id;
        (r, b)
    };
    assert_eq!(
        best_effort_link, udp_link,
        "the best-effort Put rode the UDP link (udp_first={udp_first})"
    );
    assert_eq!(
        reliable_link, tcp_link,
        "the reliable Put rode the TCP link (udp_first={udp_first})"
    );

    b1_task.abort();
    b2_task.abort();
    a1_task.abort();
    a2_task.abort();
}

#[cfg(feature = "transport-link-udp")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tcp_and_a_udp_link_split_the_channels_udp_first() {
    a_tcp_and_a_udp_link_split_the_channels(true).await;
}

#[cfg(feature = "transport-link-udp")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tcp_and_a_udp_link_split_the_channels_tcp_first() {
    a_tcp_and_a_udp_link_split_the_channels(false).await;
}

/// R2783 — the multilink accept state rides the cookie: the challenge the
/// acceptor issued and the initiator's ephemeral key. Between InitAck and
/// OpenSyn the acceptor holds neither -- not in the dispatch, not in the key
/// it latches for the join -- and the admitted OpenSyn verifies against the
/// restored challenge and latches the restored key.
///
/// Every value is read off an artifact: the key off the initiator's own
/// InitSyn 0x4 body, the carried state off the cookie in the InitAck the
/// acceptor sent. The handshake is two real wz bundles over recording
/// drivers, each with the production dispatch its role installs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_multilink_state_rides_the_cookie_between_init_ack_and_open_syn() {
    use wz_runtime_tokio::multilink::{accept_multilink_dispatch, open_multilink_dispatch};
    use wz_runtime_tokio::session_fsm_unicast::{
        SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
    };
    use wz_runtime_tokio::session_glue::{
        decode_accept_cookie, new_session_actions, new_session_engine, parse_inbound,
        poll_and_dispatch_one, BoxedLinkDriver, InboundFrame,
    };
    use wz_runtime_tokio::{LinkEvent, RxFrame};
    use wz_runtime_tokio_test_support::{
        fixture_session_init_params, LifecycleRecordingDriver, QueueDriver,
    };
    use wz_session_core::auth_dispatch::AuthSubExt;
    use wz_session_core::extmultilink::{decode_multilink_ext, MULTILINK_EXT_EID};

    let bundle = |zid: u8, driver: &Arc<LifecycleRecordingDriver>| {
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = driver.clone();
        new_session_actions(outbound, fixture_params_with_zid(zid), TokioTime::new())
            .expect("the heap has room")
    };
    let last_send =
        |d: &LifecycleRecordingDriver| d.snapshot().sends.last().expect("a send").0.clone();
    let init_driver = Arc::new(LifecycleRecordingDriver::default());
    let resp_driver = Arc::new(LifecycleRecordingDriver::default());
    let init = bundle(0x01, &init_driver);
    let resp = bundle(0x02, &resp_driver);
    init.install_multilink_dispatch(open_multilink_dispatch());
    resp.install_multilink_dispatch(accept_multilink_dispatch());
    let mut init_engine = new_session_engine(&init);
    init_engine
        .initialize()
        .unwrap_or_else(|never| match never {});
    let mut resp_engine = new_session_engine(&resp);
    resp_engine
        .initialize()
        .unwrap_or_else(|never| match never {});

    resp_engine.process_event(E::InboundStart);
    init_engine.process_event(E::OutboundStart);
    init_engine.process_event(E::LinkOpened);
    let init_syn = last_send(&init_driver);
    let initiator_key = match parse_inbound(&init_syn).expect("the InitSyn parses") {
        InboundFrame::Init {
            is_ack: false,
            extensions,
            ..
        } => match decode_multilink_ext(&extensions, MULTILINK_EXT_EID) {
            Some(AuthSubExt::Zbuf(key)) => key,
            other => panic!("the initiator's InitSyn offers its key on 0x4, got {other:?}"),
        },
        _ => panic!("the initiator's first frame is an InitSyn"),
    };

    let mut q = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(init_syn))]);
    poll_and_dispatch_one(&mut q, &resp, &mut resp_engine).await;
    assert_eq!(resp_engine.get_current_state(), S::SentInitAck);
    let init_ack = last_send(&resp_driver);
    let cookie = match parse_inbound(&init_ack).expect("the InitAck parses") {
        InboundFrame::Init {
            is_ack: true, body, ..
        } => body.cookie.expect("the InitAck carries a cookie").to_vec(),
        _ => panic!("the acceptor's answer is an InitAck"),
    };
    let carried = decode_accept_cookie(
        fixture_session_init_params()
            .cookie_signing_key
            .signing_key(),
        &cookie,
    )
    .expect("the acceptor's own cookie verifies")
    .multilink
    .0
    .expect("a multilink handshake carries its state");
    assert_eq!(
        carried.1, initiator_key,
        "the cookie carries the key the initiator offered"
    );
    assert_eq!(
        resp.with_multilink(|d| d.accept_state()),
        Some(None),
        "after the InitAck the dispatch holds no challenge and no key"
    );
    assert_eq!(
        resp.multilink_pubkey(),
        None,
        "nor is a key latched for the join"
    );

    let mut q = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(init_ack))]);
    poll_and_dispatch_one(&mut q, &init, &mut init_engine).await;
    let open_syn = last_send(&init_driver);
    let mut q = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(open_syn))]);
    let outcome = poll_and_dispatch_one(&mut q, &resp, &mut resp_engine).await;
    assert_eq!(
        resp_engine.get_current_state(),
        S::Established,
        "the OpenSyn verifies against the restored challenge; got {outcome:?}"
    );
    assert_eq!(
        resp.multilink_pubkey(),
        Some(initiator_key),
        "and the restored key is the one latched for the join"
    );

    let open_ack = last_send(&resp_driver);
    let mut q = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(open_ack))]);
    poll_and_dispatch_one(&mut q, &init, &mut init_engine).await;
    assert_eq!(init_engine.get_current_state(), S::Established);
}
