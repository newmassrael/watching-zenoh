// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(feature = "transport-link-udp", feature = "transport-unicast"))]

//! R311y381 — wz ACCEPTS a session over UDP through the SCHEME-KEYED accept seam
//! (`bind_endpoint("udp/..")` -> `BoundListener::accept_raw` ->
//! `AcceptedLink::handshake`), the acceptor twin of the already-wired dial seam
//! and the FIRST datagram arm of accept-symmetry Stage 4.
//!
//! ## What makes UDP the structurally-hardest arm
//!
//! UDP has no `accept()` yielding a per-peer socket: there is ONE bound socket
//! serving N peers. So the accept seam (R311y382 demux, superseding R311y381's
//! single-shot model):
//! - `bind_udp_demux` binds the socket into a `BoundListener::Udp` and spawns a
//!   pump task that is the sole `recv_from` owner, routing each datagram to its
//!   SOURCE's per-face channel;
//! - `accept_raw` awaits a NEW src on the demux's new-face channel and hands back
//!   an accepted face whose RX is that src's channel (its first datagram — the
//!   InitSyn — pre-queued) and whose TX is the shared listener socket;
//! - the peer is a REAL IP (`AcceptedPeer::Ip`, the datagram source), unlike the
//!   unix/vsock/unixpipe families' anonymous accept.
//!
//! ## Why through the scheme
//!
//! A test that wraps a peeked socket by hand (`UdpSocket::bind` + `peek_from` +
//! `DialedLink::Udp`) stays GREEN even while the scheme-keyed `bind_locator`
//! returns `Unsupported` for a `udp/..` listen. THIS test binds through `bind_endpoint` — the seam a
//! `--listen udp/..` router uses — so before the Stage 4 arm lands it FAILS at
//! `bind_endpoint`, and after it reaches Established + delivers a `Put`.
//!
//! ## Non-flakiness
//!
//! Loopback UDP does not drop (a single small Put is a handful of in-order,
//! loss-free bytes over the kernel loopback), so the handshake + one Put are
//! deterministic. Both
//! sides drive continuously until the delivery is observed, under a stall guard
//! (`STALL`) that names a hang and judges nothing. ([[feedback-no-flaky-ever]])

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session::{PublishOptions, TokioSession};
use wz_runtime_tokio::session_glue::drive_session_until_terminal;
use wz_runtime_tokio::session_open::{
    accept_and_open_session, bind_endpoint, connect_and_open_session, AcceptedPeer, DialConfig,
    DEFAULT_OPEN_TICK_MS,
};
use wz_runtime_tokio_test_support::fixture_session_init_params;
use wz_session_core::locator::parse_any_locator;
use wz_session_core::session_timeouts::SessionTimeouts;

const ITER_CAP: usize = 4096;
/// How long a wait for the delivery may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(10);
const KEYEXPR: &str = "demo/udp-seam";

/// R311y381 — wz ACCEPTS a session over UDP through the scheme-keyed accept seam
/// (`bind_endpoint("udp/..")` -> `BoundListener::accept_raw` ->
/// `AcceptedLink::handshake`). Before the Stage 4 arm lands, `bind_endpoint`
/// returns `Unsupported` for a `udp/..` listen; after, two nodes reach
/// Established over the datagram link and a `Put` is delivered byte-exact.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wz_accepts_a_session_over_udp_via_the_bind_endpoint_seam() {
    let payload = b"udp-seam-hello".to_vec();

    // ── The Stage 4 gap: the scheme-keyed listen seam. Before the arm lands
    //    this is `Unsupported` (bind_locator wired only for tcp/ws/tls); after,
    //    it binds the datagram socket into a `BoundListener::Udp`. Bind on an
    //    ephemeral loopback port; UDP's `local_addr` returns the assigned port
    //    (unlike the non-IP families) so the initiator can target it.
    let mut bound = bind_endpoint("udp/127.0.0.1:0")
        .await
        .expect("bind_endpoint accepts a udp/ listen (Stage 4 accept seam)");
    assert_eq!(
        bound.transport_name(),
        "udp",
        "the scheme-keyed bind yields a udp listener"
    );
    let addr = bound
        .local_addr()
        .expect("a udp listener HAS a bound IP addr (unlike the non-IP families)");

    let acc_open = async {
        // The pub accept seam: accept one peer (peek the first datagram to learn
        // the source WITHOUT consuming the InitSyn), then run the (no-op for udp)
        // post-accept handshake into the SAME DialedLink the dial side produces.
        let (accepted, peer) = bound
            .accept_raw()
            .await
            .expect("accept_raw peeks the udp peer");
        assert!(
            matches!(peer, AcceptedPeer::Ip(_)),
            "a udp accept yields a REAL IP peer (the datagram source), not NonIp"
        );
        let link = accepted
            .handshake()
            .await
            .expect("udp post-accept handshake (a direct wrap)");
        let mut params = fixture_session_init_params();
        params.zid = [0x02; 4].into();
        accept_and_open_session(
            link,
            params,
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("acceptor reaches Established over the udp seam")
    };
    let init_open = async {
        let locator = parse_any_locator(&format!("udp/{addr}")).expect("parse udp locator");
        let mut params = fixture_session_init_params();
        params.zid = [0x01; 4].into();
        connect_and_open_session(
            locator,
            params,
            &DialConfig::default(),
            TokioTime::new(),
            Some(ITER_CAP),
            DEFAULT_OPEN_TICK_MS,
        )
        .await
        .expect("initiator reaches Established over udp")
    };
    let (mut opened_acc, mut opened_init) = tokio::join!(acc_open, init_open);

    assert!(
        opened_init.actions.trace_snapshot().record_established_at >= 1,
        "initiator established over the udp seam"
    );
    assert!(
        opened_acc.actions.trace_snapshot().record_established_at >= 1,
        "acceptor established over the udp seam"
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
                    "the payload delivered over the udp seam matches the Put byte-for-byte"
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
    let drive_acc = drive_session_until_terminal(
        &mut opened_acc.inbound,
        &opened_acc.actions,
        &mut opened_acc.engine,
        None,
        &opened_acc.clock,
        &timeouts,
        |event| observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered),
    );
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
        // publish sends waits in the listener's socket until the pump reads it, so
        // nothing is waited for first.
        let delivered = publisher
            .publish(KEYEXPR, &payload, PublishOptions::put())
            .expect("udp seam publish builds and routes through the send seam");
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
        "exactly one delivery from the Put over the udp seam"
    );
}
