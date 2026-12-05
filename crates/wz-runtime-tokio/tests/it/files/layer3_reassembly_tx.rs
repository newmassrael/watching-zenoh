// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(feature = "transport-fragmentation")]

//! R311ni — unicast TX FRAGMENTATION end-to-end over a real loopback TCP
//! link. The complement of `layer3_reassembly_rx.rs` (which feeds
//! hand-crafted `T_MID_FRAGMENT` bytes into the dispatcher): this exercises
//! the PRODUCTION send path — `Session::publish` -> `send_network_message`
//! seam -> `SessionLinkActions::dispatch_network_message` ->
//! `emit_frame_or_fragments` (`session_actions.rs:1325`) — so an oversize
//! Put leaves the publisher node as a fragment chain on the wire, and the
//! subscriber node's steady-state drive loop reassembles it
//! (`dispatch_datagram_reassembling`) back into one delivered Sample.
//!
//! The gap this closes (session review, R311nf): the UNICAST TX split had no
//! end-to-end proof — only codec round-trip (`frame_encode`) plus the
//! RX-ingest half (`layer3_reassembly_rx`). Its multicast counterpart is
//! `multicast_pubsub_loopback::oversize_put_fragments_and_reassembles_across_nodes`
//! (which forces a small MTU by setting `MulticastParams.batch_size` directly
//! — no handshake negotiation). This is the missing oversize real-socket
//! UNICAST send, where the MTU is NEGOTIATED, so the fragmentation
//! precondition is asserted explicitly (see `negotiated_batch_mtu` below)
//! rather than merely trusted.
//!
//! "Oversize" = a frame past a SMALL negotiated batch budget: both peers
//! advertise `batch_size = 64` in their InitSyn/InitAck, the negotiated MTU
//! is `min(own, peer) = 64`, and a 200-byte Put's frame far exceeds it. The
//! test ASSERTS the negotiated MTU is 64 before publishing (R311nj) so the
//! split is guaranteed by construction — a regression that broke negotiation
//! would fail the assert, not silently pass with a single un-fragmented
//! frame. Both sessions are driven with `max_iters = None` (continuous) so
//! the RX reassembly pool persists across the fragment chain's arrivals — a
//! chunked drive would reset it between fragments.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::net::TcpListener;

use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session::{PublishError, PublishOptions, TokioSession};
use wz_runtime_tokio::session_glue::drive_session_until_terminal;
use wz_runtime_tokio::session_open::{
    accept_and_open_session, connect_and_open_session, DialConfig, DialedLink, DEFAULT_OPEN_TICK_MS,
};
use wz_runtime_tokio_test_support::fixture_session_init_params;
use wz_session_core::driver_loop::{IterationEvent, ReassemblyDropReason};
use wz_session_core::locator::parse_any_locator;
use wz_session_core::qos::Priority;
use wz_session_core::session_timeouts::SessionTimeouts;

const ITER_CAP: usize = 4096;
const KEYEXPR: &str = "demo/frag";
// 64-byte negotiated MTU; a 200-byte payload's Put frame exceeds it and
// fragments into a multi-chunk T_MID_FRAGMENT chain.
const BATCH_SIZE: u16 = 64;
/// R2238 — the fragment credit arm 2 of
/// [`an_exhausted_fragment_budget_abandons_the_chain_and_says_so_on_the_wire`]
/// starts with. Its only requirement is `0 < n < chain_len`, which that test
/// asserts against the encoder's own walk rather than trusting this number.
const MID_CHAIN_BUDGET: usize = 2;
/// The receive bounds of
/// [`two_nodes_with_different_rx_bounds_answer_one_message_apart`]: the
/// 200-byte Put's chain lies between them, and both lie below the build's
/// reassembly slot so the slot decides neither answer.
const SMALL_RX_BOUND: usize = 100;
const LARGE_RX_BOUND: usize = 4096;
/// How long a scenario waits for a delivery that is on its way before it names the wait
/// stalled: a guard against a hang, never a verdict. The wait ends the moment the delivery
/// arrives, so only a delivery that never does pays it.
const STALL: Duration = Duration::from_secs(20);

/// An oversize unicast `Session::publish` fragments on TX and the peer's
/// drive loop reassembles it into exactly one delivered Sample carrying the
/// full payload.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unicast_oversize_put_fragments_on_tx_and_reassembles_on_rx() {
    let payload: Vec<u8> = (0..200u32).map(|i| (i * 13) as u8).collect();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");

    // ── Open BOTH sessions concurrently (the handshake needs both sides
    //    progressing). Each side advertises batch_size = 64 so the
    //    negotiated steady-state MTU is 64.
    let acc_open = async {
        let (stream, _peer) = listener.accept().await.expect("accept");
        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into(); // distinct from the initiator
        params.batch_size = BATCH_SIZE;
        accept_and_open_session(
            DialedLink::Tcp(stream),
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor reaches Established")
    };
    let init_open = async {
        let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
        let mut params = fixture_session_init_params();
        params.zid = [0x01; 4].into();
        params.batch_size = BATCH_SIZE;
        connect_and_open_session(
            locator,
            params,
            &DialConfig::default(),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator reaches Established")
    };
    let (mut opened_acc, mut opened_init) = tokio::join!(acc_open, init_open);

    // ── Fragmentation precondition, asserted BY CONSTRUCTION (R311nj). The
    //    TX split in `emit_frame_or_fragments` branches on `frame.len() >
    //    mtu`, where `mtu = negotiated_batch_mtu() = min(own, peer)`. Pin the
    //    negotiated MTU to the tiny budget here: with MTU == 64 and a 200-byte
    //    payload (a Put frame far past 64), the publisher's `Session::publish`
    //    is FORCED through the fragment branch — without this assert the test
    //    would still pass if negotiation silently regressed to the 65535
    //    default (the 200-byte payload fits one frame within the msg_put 256-
    //    byte codec bound and would deliver as a single un-fragmented Sample,
    //    a false positive). The publisher side is the load-bearing one (it
    //    decides the split); the acceptor is asserted too for negotiation
    //    symmetry. Read before the bundles are borrowed by the drive loops.
    assert_eq!(
        opened_init.actions.negotiated_batch_mtu(),
        BATCH_SIZE as usize,
        "publisher negotiated MTU must be the tiny budget so the 200-byte Put fragments"
    );
    assert_eq!(
        opened_acc.actions.negotiated_batch_mtu(),
        BATCH_SIZE as usize,
        "acceptor negotiated the same tiny budget (symmetry)"
    );

    // ── Subscriber on the acceptor's observer.
    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        let expect = payload.clone();
        observer
            .subscribe(KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, KEYEXPR);
                assert_eq!(
                    sample.payload,
                    &expect[..],
                    "the reassembled payload matches the oversize Put byte-for-byte"
                );
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    // ── Publisher session over the initiator's bundle (fresh observer — the
    //    publisher has no local subscribers, so the publish loopback leg
    //    delivers nothing and the proof is entirely the remote fragment
    //    chain).
    let publisher = TokioSession::new(
        opened_init.actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(opened_init.clock),
    );

    let timeouts = SessionTimeouts::spec_defaults();

    // Both sides driven continuously (None) so the RX reassembly pool lives
    // across the whole fragment chain. select! drops the drives when the
    // scenario observes the delivery.
    // Count the RX-observed fragment chunks so the acceptor PROVES the
    // publisher's TX actually took the split branch — `negotiated_batch_mtu()
    // == 64` alone only proves the fragmentation INPUT, not that
    // `emit_frame_or_fragments` emitted a multi-chunk chain. This catches a
    // CODE regression that collapses the split (marker / SN / chunk logic)
    // while `transport-fragmentation` is ON — the count drops to 0 (a single
    // un-fragmented send arrives as a Frame, not a Fragment) and the assert
    // fires. It does NOT guard the feature being DISABLED (this whole file is
    // `#![cfg(feature = "transport-fragmentation")]`, so it compiles out then,
    // silently absent rather than failing). It is the host-lane logic backstop
    // for the binary-dep wz->pico e2e (`wz_fragment_tx_to_pico_zsub`, R311y206),
    // whose pico-as-receiver exposes no wz-side chunk count.
    let frag_chunks = Arc::new(AtomicUsize::new(0));
    let drive_acc = {
        let frag_chunks = frag_chunks.clone();
        drive_session_until_terminal(
            &mut opened_acc.inbound,
            &opened_acc.actions,
            &mut opened_acc.engine,
            None,
            &opened_acc.clock,
            &timeouts,
            move |event| {
                if let IterationEvent::InPlaceFragment(_) = &event {
                    frag_chunks.fetch_add(1, Ordering::SeqCst);
                }
                observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
            },
        )
    };
    let drive_init = drive_session_until_terminal(
        &mut opened_init.inbound,
        &opened_init.actions,
        &mut opened_init.engine,
        None,
        &opened_init.clock,
        &timeouts,
        |_| {},
    );

    let fired_probe = fired.clone();
    let scenario = async move {
        // Both sessions are established and their drives run beside this: what the
        // publish sends waits in the link until the acceptor's drive reads it, so
        // nothing is waited for first.
        let delivered = publisher
            .publish(KEYEXPR, &payload, PublishOptions::put())
            .expect("oversize publish builds and routes through the send seam");
        assert_eq!(delivered, 0, "no local subscriber on the publisher side");
        let stall = tokio::time::Instant::now() + STALL;
        while fired_probe.load(Ordering::SeqCst) == 0 {
            assert!(
                tokio::time::Instant::now() < stall,
                "stalled waiting for the subscriber to fire"
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    };

    tokio::select! {
        _ = drive_acc => panic!("acceptor drive loop ended unexpectedly"),
        _ = drive_init => panic!("initiator drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "exactly one reassembled delivery from the oversize fragmented Put"
    );
    assert!(
        frag_chunks.load(Ordering::SeqCst) >= 2,
        "the publisher's oversize Put must leave TX as a multi-chunk \
         T_MID_FRAGMENT chain at MTU 64 (acceptor RX saw {} fragment chunks)",
        frag_chunks.load(Ordering::SeqCst)
    );
}

/// R2238 (open-debt item 580) — a FINITE fragment TX budget makes "the sender
/// abandoned this chain" a REACHABLE state, and the abandon is announced on
/// the wire with the `0x3 Drop` marker.
///
/// ## What was missing, and why the budget is the fix rather than the marker
///
/// wz's encoder could spell the marker since R311y578
/// (`extfragment::encode_fragment_drop_ext`) and its receiver has honoured it
/// just as long (`reassembly_dispatch`, `AbortReason::SenderDropped`) — but
/// nothing ever EMITTED one, because there was no state to emit it from:
/// `frame_encode::fragment_body` built the whole chain before a byte left, and
/// every link writer takes an unbounded channel, so "some fragments went and
/// the rest cannot" could not occur. Adding a caller would have been adding a
/// caller to a branch that never runs. The finite budget is what creates the
/// state; this leg is what proves the state is reached.
///
/// ## Four arms on ONE session, and the chain length is DERIVED, not assumed
///
/// All four publish the SAME oversize payload through the SAME session and
/// differ only in the budget standing when they run:
///
///   A. budget 0 — exhausted BEFORE the first fragment. Upstream's equivalent
///      arm writes nothing at all (`common/pipeline.rs`, the
///      `ext_first.is_some()` branch), and so must this one: a chain that
///      never started cannot be abandoned, so announcing one would be a lie
///      about a peer state that does not exist;
///   B. budget unbounded — a CONTROL, and the barrier that closes arm A;
///   C. budget 2 — exhausted MID-chain. Two fragments go, then the stop
///      fragment, and the acceptor's reassembler aborts the chain;
///   D. budget unbounded — the second CONTROL, and the barrier that closes C.
///
/// ⚠ The two controls are what let arm A's SILENCE be derived rather than
/// asserted against a number. A first attempt at this leg computed the chain
/// length from `FragmentChain` over the PAYLOAD and compared the total
/// against it — and was wrong by exactly one fragment, because what
/// fragments is the Push's network-message body, envelope included, not the
/// payload. So no literal is trusted here: with `L` the (unknown) chain
/// length, arm B contributes `a + L` fragments where `a` is whatever arm A
/// emitted, and arms C+D contribute `(2 + 1) + L`. Asserting those two
/// counts differ by exactly `2 + 1` says `a == 0` WITHOUT either side
/// knowing `L`, and a regression that made arm A emit anything moves the
/// difference.
///
/// Each control's delivery is the barrier its counts are read behind: it can
/// only fire after the preceding arm has been fully processed by the same
/// single RX loop, so every total is read at a determined point rather than
/// after a sleep. That is also why the exhaustion is driven by BUDGET and not
/// by time — nothing here waits for a deadline to lapse, and the arm
/// boundaries are counts, not instants.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_exhausted_fragment_budget_abandons_the_chain_and_says_so_on_the_wire() {
    let payload: Vec<u8> = (0..200u32).map(|i| (i * 13) as u8).collect();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");

    let acc_open = async {
        let (stream, _peer) = listener.accept().await.expect("accept");
        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into();
        params.batch_size = BATCH_SIZE;
        accept_and_open_session(
            DialedLink::Tcp(stream),
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor reaches Established")
    };
    let init_open = async {
        let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
        let mut params = fixture_session_init_params();
        params.zid = [0x01; 4].into();
        params.batch_size = BATCH_SIZE;
        connect_and_open_session(
            locator,
            params,
            &DialConfig::default(),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator reaches Established")
    };
    let (mut opened_acc, mut opened_init) = tokio::join!(acc_open, init_open);

    // The same by-construction fragmentation precondition the leg above
    // asserts: at MTU 64 a 200-byte Put cannot travel as one frame.
    assert_eq!(
        opened_init.actions.negotiated_batch_mtu(),
        BATCH_SIZE as usize,
        "publisher negotiated MTU must be the tiny budget so the Put fragments"
    );
    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        let expect = payload.clone();
        observer
            .subscribe(KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, KEYEXPR);
                assert_eq!(
                    sample.payload,
                    &expect[..],
                    "the control arm's payload arrives byte-for-byte"
                );
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    let publisher = TokioSession::new(
        opened_init.actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(opened_init.clock),
    );
    let timeouts = SessionTimeouts::spec_defaults();

    // Two counters over the acceptor's RX: every fragment it sees, and the
    // subset carrying the abandon marker. `IterationEvent::InPlaceFragment`
    // carries the projected markers, so this reads what ARRIVED on the wire
    // rather than what the publisher believes it sent.
    let frag_chunks = Arc::new(AtomicUsize::new(0));
    let drop_marked = Arc::new(AtomicUsize::new(0));
    let drive_acc = {
        let frag_chunks = frag_chunks.clone();
        let drop_marked = drop_marked.clone();
        drive_session_until_terminal(
            &mut opened_acc.inbound,
            &opened_acc.actions,
            &mut opened_acc.engine,
            None,
            &opened_acc.clock,
            &timeouts,
            move |event| {
                if let IterationEvent::InPlaceFragment(fragment) = &event {
                    frag_chunks.fetch_add(1, Ordering::SeqCst);
                    if fragment.markers().dropped {
                        drop_marked.fetch_add(1, Ordering::SeqCst);
                    }
                }
                observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
            },
        )
    };
    let drive_init = drive_session_until_terminal(
        &mut opened_init.inbound,
        &opened_init.actions,
        &mut opened_init.engine,
        None,
        &opened_init.clock,
        &timeouts,
        |_| {},
    );

    // Fragments counted at each control's delivery barrier: `after_b` closes
    // arm A, `after_d` closes arm C.
    let after_b = Arc::new(AtomicUsize::new(0));
    let after_d = Arc::new(AtomicUsize::new(0));

    let fired_probe = fired.clone();
    let frag_seen = frag_chunks.clone();
    let after_b_w = after_b.clone();
    let after_d_w = after_d.clone();
    let actions = opened_init.actions.clone();
    let scenario = async move {
        // Wait for the subscriber to have fired `n` times, then report the
        // fragment count AT that point. The barrier is a delivery, not a
        // duration; the sleep only yields between polls.
        async fn barrier(
            fired: &Arc<AtomicUsize>,
            frags: &Arc<AtomicUsize>,
            n: usize,
            what: &str,
        ) -> usize {
            let stall = tokio::time::Instant::now() + STALL;
            while fired.load(Ordering::SeqCst) < n {
                assert!(
                    tokio::time::Instant::now() < stall,
                    "stalled waiting for {what} ({} fragments seen)",
                    frags.load(Ordering::SeqCst)
                );
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            frags.load(Ordering::SeqCst)
        }

        // Both sessions are established and their drives run beside this, so
        // nothing is waited for before the first arm.

        // ── Arm A: budget 0, exhausted before the first fragment.
        actions.set_fragment_tx_budget(0);
        let arm_a = publisher.publish(KEYEXPR, &payload, PublishOptions::put());
        assert!(
            matches!(arm_a, Err(PublishError::FragmentChainAbandoned)),
            "a publish with no fragment credit is refused, and NOT as \
             ExceedsCapacity (which claims no wire bytes AND a permanent \
             condition); got {arm_a:?}"
        );
        assert_eq!(
            actions.fragment_tx_budget(),
            0,
            "a chain refused before its first fragment draws no credit"
        );

        // ── Arm B: control + barrier. Everything arm A emitted (if anything)
        //    has reached the acceptor once this delivers.
        actions.set_fragment_tx_budget(usize::MAX);
        let delivered = publisher
            .publish(KEYEXPR, &payload, PublishOptions::put())
            .expect("with credit available the same publish succeeds");
        assert_eq!(delivered, 0, "no local subscriber on the publisher side");
        after_b_w.store(
            barrier(&fired_probe, &frag_seen, 1, "control arm B").await,
            Ordering::SeqCst,
        );

        // ── Arm C: budget 2, exhausted mid-chain.
        actions.set_fragment_tx_budget(MID_CHAIN_BUDGET);
        let arm_c = publisher.publish(KEYEXPR, &payload, PublishOptions::put());
        assert!(
            matches!(arm_c, Err(PublishError::FragmentChainAbandoned)),
            "the chain outruns its budget and is abandoned; got {arm_c:?}"
        );
        assert_eq!(
            actions.fragment_tx_budget(),
            0,
            "the chain spent every credit it had — and the stop fragment spent \
             none, being the abandon notice rather than chain payload"
        );

        // ── Arm D: the second control + barrier.
        actions.set_fragment_tx_budget(usize::MAX);
        publisher
            .publish(KEYEXPR, &payload, PublishOptions::put())
            .expect("the budget refills and the same publish succeeds again");
        after_d_w.store(
            barrier(&fired_probe, &frag_seen, 2, "control arm D").await,
            Ordering::SeqCst,
        );
    };

    tokio::select! {
        _ = drive_acc => panic!("acceptor drive loop ended unexpectedly"),
        _ = drive_init => panic!("initiator drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    let b = after_b.load(Ordering::SeqCst);
    let d = after_d.load(Ordering::SeqCst);

    assert_eq!(
        fired.load(Ordering::SeqCst),
        2,
        "exactly TWO deliveries, both controls'. The two abandoned chains \
         must not deliver"
    );
    assert_eq!(
        drop_marked.load(Ordering::SeqCst),
        1,
        "exactly ONE stop fragment reached the peer — arm C's. Arm A abandoned \
         nothing (no chain had started) and the controls abandoned nothing \
         (they had credit), so a second marker would mean the marker is not \
         attributable to mid-chain exhaustion"
    );
    // `b == a + L` and `d - b == (MID + 1) + L`, so this equality holds iff
    // `a == 0` — arm A put NOTHING on the wire — and it never names `L`.
    assert_eq!(
        d - b,
        b + MID_CHAIN_BUDGET + 1,
        "arm A must emit NOTHING: control B carried {b} fragments and arms C+D \
         carried {} — the difference is arm A's silence plus arm C's \
         {MID_CHAIN_BUDGET} paid fragments and its one stop fragment",
        d - b
    );
    assert!(
        b > MID_CHAIN_BUDGET,
        "arm C's budget ({MID_CHAIN_BUDGET}) must stop the chain ({b} fragments) \
         PART-WAY — a budget at or past the chain length would exhaust after the \
         last fragment, where there is nothing left to abandon"
    );
}

/// A publish refused before any byte of it left gives its sequence number back.
///
/// MEASURED on a device: a value past the session's size limit was refused
/// (`ExceedsCapacity`, nothing sent), and the very next value's frame went out one
/// sequence number ahead of the last frame the device had seen. zenoh-pico closes
/// the session at a hole in its reliable channel, so a refusal the caller was told
/// about cost it the session, and the next value was reported sent.
///
/// The gate reads the reliable channel's counter, through the same mint every
/// frame draws from: the SN the channel hands out after a refusal is the SN right
/// after the one it handed out before it. Two refusals are driven, because they
/// leave through two arms of the chain (the size limit, and an empty fragment
/// budget), and a control shows the counter is not simply insensitive: a chain
/// that WAS sent moves it by its fragments.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_publish_refused_before_it_left_gives_its_sequence_number_back() {
    let payload: Vec<u8> = (0..200u32).map(|i| (i * 13) as u8).collect();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let acc_open = async {
        let (stream, _peer) = listener.accept().await.expect("accept");
        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into();
        params.batch_size = BATCH_SIZE;
        accept_and_open_session(
            DialedLink::Tcp(stream),
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor reaches Established")
    };
    let init_open = async {
        let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
        let mut params = fixture_session_init_params();
        params.zid = [0x01; 4].into();
        params.batch_size = BATCH_SIZE;
        connect_and_open_session(
            locator,
            params,
            &DialConfig::default(),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator reaches Established")
    };
    let (_opened_acc, opened_init) = tokio::join!(acc_open, init_open);
    assert_eq!(
        opened_init.actions.negotiated_batch_mtu(),
        BATCH_SIZE as usize,
        "the 200-byte put must need a chain, or neither refusal is reachable"
    );

    let actions = opened_init.actions.clone();
    let publisher = TokioSession::new(
        opened_init.actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(opened_init.clock),
    );
    // `put()` is reliable, so it draws from the channel this reads. The mask is
    // the whole word: the counter is read as it is, with no ring to wrap past.
    let next =
        || actions.next_outbound_frame_sn(Priority::DEFAULT, true, wz_session_core::sn::Sn::MAX);

    // The size limit: a message past it is refused with nothing sent.
    actions.set_max_reassembly_bytes(100);
    let before = next();
    let refused = publisher.publish(KEYEXPR, &payload, PublishOptions::put());
    assert!(
        matches!(refused, Err(PublishError::ExceedsCapacity)),
        "a message past the limit is refused as ExceedsCapacity; got {refused:?}"
    );
    assert_eq!(
        next(),
        before + 1,
        "the refusal used a sequence number: the next frame on the reliable channel \
         would leave a hole its peer closes the session at"
    );

    // An empty fragment budget: refused before the first fragment, nothing sent.
    actions.set_max_reassembly_bytes(usize::MAX);
    actions.set_fragment_tx_budget(0);
    let before = next();
    let abandoned = publisher.publish(KEYEXPR, &payload, PublishOptions::put());
    assert!(
        matches!(abandoned, Err(PublishError::FragmentChainAbandoned)),
        "a publish with no fragment credit is refused; got {abandoned:?}"
    );
    assert_eq!(
        next(),
        before + 1,
        "the refusal for an empty budget used a sequence number"
    );

    // The control: a chain that is sent moves the counter by its fragments, so the
    // two equalities above are not a counter that nothing moves.
    actions.set_fragment_tx_budget(usize::MAX);
    let before = next();
    publisher
        .publish(KEYEXPR, &payload, PublishOptions::put())
        .expect("with room and credit the same publish is sent");
    assert!(
        next() > before + 2,
        "a sent chain of several fragments must advance the counter by more than one"
    );
}

/// `transport/link/rx/max_message_size` is the RECEIVER's bound, and two nodes
/// configured apart answer the same message apart.
///
/// The small node takes at most [`SMALL_RX_BOUND`] bytes, the large one
/// [`LARGE_RX_BOUND`]; the 200-byte Put fragments at the 64-byte MTU into a
/// chain between the two. Each node sends it to the other:
///
/// - small to large: delivered. The sender does not refuse by its own receive
///   bound, as upstream's key is receive-only;
/// - large to small: the small node ends the chain, delivers nothing from it,
///   and reports it as a capacity drop, so the refusal is not silent.
///
/// Both bounds sit below the build's reassembly slot, so the slot decides
/// neither answer: with the key unread both nodes would deliver, and the test
/// fails. An unfragmented Put sent after the refused chain is the barrier the
/// small node's counts are read behind (one reliable channel, in order), and
/// it shows the bound leaves an unfragmented message alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_nodes_with_different_rx_bounds_answer_one_message_apart() {
    let oversize: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
    let barrier: Vec<u8> = vec![0x5A; 4];

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    // The acceptor is the SMALL node, the initiator the LARGE one.
    let acc_open = async {
        let (stream, _peer) = listener.accept().await.expect("accept");
        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into();
        params.batch_size = BATCH_SIZE;
        params.link_rx.max_message_size = SMALL_RX_BOUND;
        accept_and_open_session(
            DialedLink::Tcp(stream),
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor reaches Established")
    };
    let init_open = async {
        let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
        let mut params = fixture_session_init_params();
        params.zid = [0x01; 4].into();
        params.batch_size = BATCH_SIZE;
        params.link_rx.max_message_size = LARGE_RX_BOUND;
        connect_and_open_session(
            locator,
            params,
            &DialConfig::default(),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator reaches Established")
    };
    let (mut small, mut large) = tokio::join!(acc_open, init_open);
    assert_eq!(small.actions.negotiated_batch_mtu(), BATCH_SIZE as usize);
    assert_eq!(large.actions.negotiated_batch_mtu(), BATCH_SIZE as usize);

    // What each node delivered, by payload length, and the small node's drops.
    let small_got = Arc::new(Mutex::new(Vec::<usize>::new()));
    let large_got = Arc::new(Mutex::new(Vec::<usize>::new()));
    let small_capacity_drops = Arc::new(AtomicUsize::new(0));
    let small_chunks = Arc::new(AtomicUsize::new(0));
    let observer_into = |got: &Arc<Mutex<Vec<usize>>>| {
        let got = got.clone();
        let mut observer = ApplicationLayerObserver::new();
        observer
            .subscribe(KEYEXPR, move |sample| {
                got.lock().unwrap().push(sample.payload.len());
            })
            .expect("no quota is stated on this table");
        observer
    };
    let mut small_observer = observer_into(&small_got);
    let mut large_observer = observer_into(&large_got);

    let small_session = TokioSession::new(
        small.actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(small.clock),
    );
    let large_session = TokioSession::new(
        large.actions.clone(),
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        Arc::new(large.clock),
    );

    let timeouts = SessionTimeouts::spec_defaults();
    let drive_small = {
        let drops = small_capacity_drops.clone();
        let chunks = small_chunks.clone();
        drive_session_until_terminal(
            &mut small.inbound,
            &small.actions,
            &mut small.engine,
            None,
            &small.clock,
            &timeouts,
            move |event| {
                match &event {
                    IterationEvent::ReassemblyDropped(ReassemblyDropReason::CapacityOverflow) => {
                        drops.fetch_add(1, Ordering::SeqCst);
                    }
                    IterationEvent::InPlaceFragment(_) => {
                        chunks.fetch_add(1, Ordering::SeqCst);
                    }
                    _ => {}
                }
                small_observer
                    .dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
            },
        )
    };
    let drive_large = drive_session_until_terminal(
        &mut large.inbound,
        &large.actions,
        &mut large.engine,
        None,
        &large.clock,
        &timeouts,
        move |event| {
            large_observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered)
        },
    );

    let (small_probe, large_probe) = (small_got.clone(), large_got.clone());
    let (oversize_len, barrier_len) = (oversize.len(), barrier.len());
    let scenario = async move {
        // Both sessions are established and their drives run beside this, so
        // nothing is waited for before the first publish.
        // Small to large: within the large node's bound.
        small_session
            .publish(KEYEXPR, &oversize, PublishOptions::put())
            .expect("the small node sends a chain its own receive bound would refuse");
        // Large to small: past the small node's bound, then the barrier.
        large_session
            .publish(KEYEXPR, &oversize, PublishOptions::put())
            .expect("the large node sends the same chain");
        large_session
            .publish(KEYEXPR, &barrier, PublishOptions::put())
            .expect("the large node sends the unfragmented barrier");
        let stall = tokio::time::Instant::now() + STALL;
        while large_probe.lock().unwrap().is_empty() || small_probe.lock().unwrap().is_empty() {
            assert!(
                tokio::time::Instant::now() < stall,
                "stalled waiting for both nodes' deliveries"
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    };

    tokio::select! {
        _ = drive_small => panic!("small node's drive loop ended unexpectedly"),
        _ = drive_large => panic!("large node's drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    assert_eq!(
        *large_got.lock().unwrap(),
        vec![oversize_len],
        "the large node rejoins the chain the small node sent"
    );
    assert_eq!(
        *small_got.lock().unwrap(),
        vec![barrier_len],
        "the small node delivers the unfragmented barrier and nothing of the chain"
    );
    assert!(
        small_chunks.load(Ordering::SeqCst) >= 2,
        "the refused message reached the small node as a fragment chain"
    );
    // At least one: once the chain is ended, how its remaining fragments are
    // answered depends on whether the session negotiated the chain-boundary
    // markers, and without them a remainder can open and overflow a chain of
    // its own.
    assert!(
        small_capacity_drops.load(Ordering::SeqCst) >= 1,
        "the small node reports the chain it ended for its size"
    );
}
