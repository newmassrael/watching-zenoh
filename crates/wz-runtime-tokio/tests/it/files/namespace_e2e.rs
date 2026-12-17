// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "routing-namespace",
    feature = "transport-unicast",
    feature = "transport-link-tcp",
    feature = "codec-push"
))]

//! §5.21 routing-namespace — the per-participant keyexpr namespace decorator,
//! end to end over a real loopback TCP wz<->wz link (R311y106 active flip).
//!
//! The y105 kernel (`apply_egress` / stateful `NamespaceIngress`) is unit-tested
//! in isolation; these tests drive it through the ACTUAL wiring seams — the
//! egress at the unicast `Tp::send_network_message` arm and the ingress strip in
//! `drive_session_until_terminal` — so the COMPOSED path is proven, not just the
//! atom (the project's composition-over-isolated-atoms rule).
//!
//! The application always names BARE keyexprs (`zenoh/pub`); a session with a
//! namespace publishes/subscribes RELATIVE to it. The proofs:
//!
//!   1. `pubsub_same_namespace_delivers` — both peers on `myns`: a Put on `foo`
//!      ships as `myns/foo` on the wire and is delivered back as `foo` to a
//!      subscriber registered on `foo`. Egress prepend + ingress strip round-trip.
//!   2. `pubsub_cross_namespace_is_isolated` — peers on DIFFERENT namespaces:
//!      the Put never reaches the subscriber (ingress drops the out-of-namespace
//!      keyexpr). The core isolation guarantee.
//!   3. `pubsub_unnamespaced_peer_cannot_reach_namespaced_subscriber` — a peer
//!      with NO namespace ships a bare `foo`, which the namespaced acceptor drops.
//!   4. `pubsub_no_namespace_delivers_unchanged` — neither peer namespaced: the
//!      decorator is a transparent no-op (the off-path regression guard).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use wz_runtime_tokio::observer::ApplicationLayerObserver;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session::{PublishOptions, TokioSession};
use wz_runtime_tokio::session_glue::drive_session_until_terminal;
use wz_runtime_tokio::session_open::{
    accept_and_open_session, accept_and_open_session_with_namespace, connect_and_open_session,
    connect_and_open_session_with_namespace, DialConfig, DialedLink, DEFAULT_OPEN_TICK_MS,
};
use wz_runtime_tokio_test_support::fixture_params_with_zid;
use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;
use wz_session_core::locator::parse_any_locator;
use wz_session_core::namespace::Namespace;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::table_hasher::TableHasher;

const ITER_CAP: usize = 4096;
/// How long a wait for a delivery may run before the test names it stalled: a guard against a
/// hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

fn ns(s: &str) -> Namespace {
    Namespace::with_keys(
        OwnedNonWildKeyExpr::new(s).expect("valid non-wild namespace"),
        TableHasher::from_seeds(1, 2),
    )
}

/// Open a real loopback-TCP wz<->wz pair, each session made in its optional namespace, then
/// register a subscriber on `sub_ke` (the acceptor) and publish a Put on `pub_ke`
/// (the initiator). Returns the number of subscriber deliveries observed.
///
/// `expect_deliver` shapes only the WAIT, never the assertion (the caller
/// asserts): a delivery is waited for until seen, and a NON delivery until the
/// acceptor's namespace has dropped the put (its trace counts the pushes its
/// ingress drops), each under a stall guard (`STALL`) that only names a hang.
/// The put is the one push the initiator sends, so the count names it.
async fn run_pubsub(
    acc_ns: Option<&str>,
    init_ns: Option<&str>,
    sub_ke: &'static str,
    pub_ke: &'static str,
    expect_deliver: bool,
) -> usize {
    let payload = vec![0x5Au8; 48];

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local_addr");

    let acc_open = async {
        let (stream, _peer) = listener.accept().await.expect("accept tcp peer");
        let link = DialedLink::Tcp(stream);
        let params = fixture_params_with_zid(0x02);
        match acc_ns {
            Some(n) => {
                accept_and_open_session_with_namespace(
                    link,
                    params,
                    ns(n),
                    TokioTime::new(),
                    Some(ITER_CAP),
                    DEFAULT_OPEN_TICK_MS,
                )
                .await
            }
            None => {
                accept_and_open_session(
                    link,
                    params,
                    TokioTime::new(),
                    Some(ITER_CAP),
                    DEFAULT_OPEN_TICK_MS,
                )
                .await
            }
        }
        .expect("acceptor reaches Established")
    };
    let init_open = async {
        let locator = parse_any_locator(&format!("tcp/{addr}")).expect("parse loopback locator");
        let cfg = DialConfig::default();
        let params = fixture_params_with_zid(0x01);
        match init_ns {
            Some(n) => {
                connect_and_open_session_with_namespace(
                    locator,
                    params,
                    ns(n),
                    &cfg,
                    TokioTime::new(),
                    Some(ITER_CAP),
                    DEFAULT_OPEN_TICK_MS,
                )
                .await
            }
            None => {
                connect_and_open_session(
                    locator,
                    params,
                    &cfg,
                    TokioTime::new(),
                    Some(ITER_CAP),
                    DEFAULT_OPEN_TICK_MS,
                )
                .await
            }
        }
        .expect("initiator reaches Established")
    };
    let (mut opened_acc, mut opened_init) = tokio::join!(acc_open, init_open);

    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        let expect = payload.clone();
        observer
            .subscribe(sub_ke, move |sample| {
                assert_eq!(
                    sample.keyexpr, sub_ke,
                    "delivery carries the RELATIVE (namespace-stripped) keyexpr"
                );
                assert_eq!(
                    sample.payload,
                    &expect[..],
                    "payload survives the round-trip"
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
    let acc_actions = opened_acc.actions.clone();
    let scenario = async move {
        // Both sessions are established and their drives run beside this: what the
        // publish sends waits in the link until the acceptor's drive reads it, so
        // nothing is waited for first.
        let local = publisher
            .publish(pub_ke, &payload, PublishOptions::put())
            .expect("publish builds + routes through the egress seam");
        assert_eq!(local, 0, "no local subscriber on the publisher side");
        let stall = tokio::time::Instant::now() + STALL;
        if expect_deliver {
            while fired_probe.load(Ordering::SeqCst) == 0 {
                assert!(
                    tokio::time::Instant::now() < stall,
                    "stalled waiting for the subscriber to fire"
                );
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        } else {
            // The put is read and dropped once the trace counts it; a put the
            // namespace let through ends the wait as a delivery the caller sees.
            while acc_actions.trace_snapshot().namespace_dropped_pushes == 0
                && fired_probe.load(Ordering::SeqCst) == 0
            {
                assert!(
                    tokio::time::Instant::now() < stall,
                    "stalled waiting for the namespace to drop the put"
                );
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    };

    tokio::select! {
        _ = drive_acc => panic!("acceptor drive loop ended unexpectedly"),
        _ = drive_init => panic!("initiator drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    fired.load(Ordering::SeqCst)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pubsub_same_namespace_delivers() {
    let delivered = run_pubsub(Some("myns"), Some("myns"), "zenoh/pub", "zenoh/pub", true).await;
    assert_eq!(
        delivered, 1,
        "a Put under a shared namespace round-trips (egress myns/zenoh/pub -> ingress strip -> zenoh/pub)"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pubsub_cross_namespace_is_isolated() {
    let delivered = run_pubsub(Some("myns"), Some("other"), "zenoh/pub", "zenoh/pub", false).await;
    assert_eq!(
        delivered, 0,
        "a Put from a DIFFERENT namespace (other/zenoh/pub) is dropped at the myns ingress"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pubsub_unnamespaced_peer_cannot_reach_namespaced_subscriber() {
    let delivered = run_pubsub(Some("myns"), None, "zenoh/pub", "zenoh/pub", false).await;
    assert_eq!(
        delivered, 0,
        "a bare (un-namespaced) Put is not under myns, so the namespaced acceptor drops it"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pubsub_no_namespace_delivers_unchanged() {
    let delivered = run_pubsub(None, None, "zenoh/pub", "zenoh/pub", true).await;
    assert_eq!(
        delivered, 1,
        "with no namespace installed the decorator is a transparent no-op (off-path guard)"
    );
}
