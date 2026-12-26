// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A1c — Layer M: two-node pub/sub over a real UDP multicast socket.
//!
//! Node B joins the group (`UdpDriver::bind_multicast`) and runs the
//! full multicast drive loop with an `ApplicationLayerObserver` carrying a
//! registered subscriber. Node A runs the same loop on an ephemeral-bound
//! socket targeting the group (`UdpDriver::from_socket` — the TX-only
//! publisher shape; joining the group too would need SO_REUSEADDR on a
//! shared host port). A's periodic JOIN beacon admits it into B's peer
//! table; a queued owned publication then travels A -> group -> B's
//! SN gate -> `parse_frame_payload` -> subscriber callback. This is the
//! real-socket leg of the in-loop unit e2e
//! (`drive_loop_delivers_frame_push_to_subscriber_once`).
//!
//! Opt-in only (`#[ignore]`, Layer M): multicast routing is
//! environment-dependent (a container without a multicast route drops the
//! IGMP join), so this must not be a default gate (no-flaky rule). The
//! deterministic decode/admission/fan logic is covered without a socket by
//! the C1q `multicast_glue` unit tests.
//!
//! Gated on the data-plane feature union and the UDP link the group is
//! joined over: the whole file is empty under the default set (no
//! `transport-multicast`), so Layer C1's workspace test does not build it;
//! the Layer M lane builds it with `--features transport-multicast`
//! (codec-push / pubsub-put / transport-link-udp ride the default set).
#![cfg(all(
    feature = "transport-multicast",
    feature = "codec-push",
    feature = "pubsub-put",
    feature = "transport-link-udp"
))]

use wz_test_panics as _;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use tokio::net::UdpSocket;
use wz_runtime_tokio::multicast_glue::{
    drive_multicast_session, multicast_put_literal, spawn_router_mcast_egress,
    MulticastDriveConfig, MulticastLink, MulticastOutcome, MulticastTxProducer,
};
use wz_runtime_tokio::policy::MulticastLoopback;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::{McastGroupOptions, McastSocketConfig, UdpDriver};
use wz_session_core::multicast_dispatch::{MulticastConfig, MulticastDispatcher};

/// zenoh's terms, as the sessions of these tests state: a link whose locator chose no interface
/// opens on the host's own (`multicast-link-requires-iface` off), where the build's defaults,
/// zenoh-pico's, refuse it.
fn zenohs_terms() -> wz_runtime_tokio::policy::SessionPolicy {
    wz_runtime_tokio::policy::SessionPolicy::of_original(wz_runtime_tokio::policy::Original::Zenoh)
}

/// The `multicast-loopback` policy named `on`: every member here hears the sender on its
/// own host, which the operating system's setting does not promise on every host.
fn loopback_on() -> McastSocketConfig<'static> {
    McastSocketConfig {
        loopback: MulticastLoopback::On,
        ..McastSocketConfig::of_policy(&zenohs_terms())
    }
}

/// [`loopback_on`] for the group seams that take the owned form.
fn group_options_on() -> McastGroupOptions {
    McastGroupOptions {
        loopback: MulticastLoopback::On,
        ..McastGroupOptions::of_policy(&zenohs_terms())
    }
}
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::observer::ApplicationLayerObserver;
use wz_session_core::WhatAmI;
#[cfg(feature = "transport-qos")]
use {
    wz_runtime_tokio::session::{PublishOptions, TokioMulticastSession},
    wz_session_core::qos::Priority,
};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 224);
// Distinct group port from the scouting Layer M tests (7446 / 7448) so the
// `--ignored` lane never contends on the same multicast bind.
const PORT: u16 = 7449;
const KEYEXPR: &str = "demo/mc/e2e";
const PAYLOAD: &[u8] = b"pub-over-multicast";

/// A router group face's profile for these witnesses: no per-priority offer
/// (the pico-faithful two-channel group) and the default transmission queue.
fn router_profile(zid: Vec<u8>) -> wz_runtime_tokio::multicast_glue::RouterGroupProfile {
    wz_runtime_tokio::multicast_glue::RouterGroupProfile {
        zid: wz_session_core::session_zid::SessionZid::new(&zid)
            .expect("a 1 to 16 byte zid, not all zero"),
        qos: false,
        compression: false,
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        // The beacon of the group members these witnesses run beside.
        beacon: wz_runtime_tokio::multicast_glue::GroupBeacon {
            lease_ms: 5_000,
            join_interval_ms: 100,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
        },
        max_sessions: None,
        policy: {
            let mut policy = wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::Zenoh,
            );
            policy
                .select_group_join_rule(wz_session_core::multicast_params::GroupJoinRule::Pico)
                .expect("zenoh-pico's rule of the JOIN, which every build holds");
            policy
        },
        limits: wz_session_core::limits::SessionLimits::BUILD,
    }
}

/// A TX-only publisher's group link: an ephemeral-bound socket targeting the
/// group on `port`, bound when its session opens it.
async fn bind_publisher(port: u16) -> std::io::Result<UdpDriver> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    Ok(UdpDriver::from_socket(
        sock,
        SocketAddr::from((GROUP, port)),
    ))
}

fn mc_params(zid_byte: u8) -> MulticastParams {
    MulticastParams {
        whatami: WhatAmI::Peer,
        zid: [zid_byte; 4].into(),
        lease_ms: 5_000,
        join_interval_ms: 50,
        seq_num_res: 0x02,
        req_id_res: 0x02,
        batch_size: 2_048,
        is_qos: false,
        compression: false,
        tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
        max_sessions: None,
        policy: {
            let mut policy = wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::Zenoh,
            );
            policy
                .select_group_join_rule(wz_session_core::multicast_params::GroupJoinRule::Pico)
                .expect("zenoh-pico's rule of the JOIN, which every build holds");
            policy
        },
        limits: wz_session_core::limits::SessionLimits::BUILD,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn publisher_push_reaches_group_subscriber() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(publisher_push_reaches_group_subscriber),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // Subscriber node B: group-joined socket + observer-backed drive loop. The
    // socket is bound when B's session opens its link; a bind that fails ends
    // B's drive, which the select below reports.
    let mut link_b = MulticastLink::new(|| UdpDriver::bind_multicast(GROUP, PORT, loopback_on()));
    let mut dispatcher_b = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_b = mc_params(0xBB);

    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        observer
            .subscribe(KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, KEYEXPR);
                assert_eq!(sample.payload, PAYLOAD);
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    // Publisher node A: ephemeral-bound socket targeting the group (TX-only
    // publisher; its own RX sees no group traffic, which is fine — the SN
    // gate under test is B's).
    let mut link_a = MulticastLink::new(|| bind_publisher(PORT));
    let mut dispatcher_a = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_a = mc_params(0xAA);

    let producer_a = MulticastTxProducer::new();
    let producer_b = MulticastTxProducer::new();

    let clock = TokioTime::new();
    let drive_b = drive_multicast_session(
        &mut dispatcher_b,
        MulticastDriveConfig {
            params: &params_b,
            tick_ms: 10,
            // production path: no iteration budget, select! bounds the run
            max_iters: None,
        },
        &mut link_b,
        &clock,
        |event| observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered),
        &producer_b,
    );
    let drive_a = drive_multicast_session(
        &mut dispatcher_a,
        MulticastDriveConfig {
            params: &params_a,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_a,
        &clock,
        |_| {},
        &producer_a,
    );

    // Scenario: give A's JOIN beacons time to admit it into B's peer
    // table, publish once, then wait for the subscriber to fire.
    let fired_probe = fired.clone();
    let pusher_a = producer_a.clone();
    let scenario = async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        pusher_a
            .push(multicast_put_literal(KEYEXPR, PAYLOAD).expect("put item"))
            .expect("A's loop has attached its pipeline");
        for _ in 0..100 {
            if fired_probe.load(Ordering::SeqCst) > 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("subscriber did not fire within the 3s budget");
    };

    tokio::select! {
        _ = drive_b => panic!("subscriber drive loop ended unexpectedly"),
        _ = drive_a => panic!("publisher drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    assert_eq!(fired.load(Ordering::SeqCst), 1, "exactly one delivery");
    assert_eq!(
        dispatcher_b.active_peers(),
        1,
        "B admitted A from its JOIN beacon"
    );
}

/// `transport/multicast/compression/enabled` — the composed real-UDP path with the group
/// compressing: BOTH nodes carry their datagrams as batches (`MulticastParams.compression`),
/// A's JOIN beacon and its frame leave behind a `BatchHeader`, the frame lz4-compressed (the
/// payload is a long run, so it shrinks), and B reads them through the same header and delivers
/// the whole payload. Multicast has no handshake to switch the wrap on, so this is the group's
/// agreement made by configuration, and the delivery is the proof that the two ends read one
/// wire.
#[cfg(feature = "transport-compression")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn compressing_group_delivers_a_compressed_publish() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(compressing_group_delivers_a_compressed_publish),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // Distinct group port from every other loopback test, so the --ignored lane never contends
    // on the same multicast bind.
    const COMPRESSION_PORT: u16 = 7464;
    let compressing = |zid_byte: u8| MulticastParams {
        compression: true,
        ..mc_params(zid_byte)
    };
    let payload = vec![b'z'; 1_200];

    let mut link_b =
        MulticastLink::new(|| UdpDriver::bind_multicast(GROUP, COMPRESSION_PORT, loopback_on()));
    let mut dispatcher_b = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_b = compressing(0xBB);

    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        let expected = payload.clone();
        observer
            .subscribe(KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, KEYEXPR);
                assert_eq!(sample.payload, &expected[..]);
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    let mut link_a = MulticastLink::new(|| bind_publisher(COMPRESSION_PORT));
    let mut dispatcher_a = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_a = compressing(0xAA);

    let producer_a = MulticastTxProducer::new();
    let producer_b = MulticastTxProducer::new();

    let clock = TokioTime::new();
    let drive_b = drive_multicast_session(
        &mut dispatcher_b,
        MulticastDriveConfig {
            params: &params_b,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_b,
        &clock,
        |event| observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered),
        &producer_b,
    );
    let drive_a = drive_multicast_session(
        &mut dispatcher_a,
        MulticastDriveConfig {
            params: &params_a,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_a,
        &clock,
        |_| {},
        &producer_a,
    );

    let fired_probe = fired.clone();
    let pusher_a = producer_a.clone();
    let scenario = async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        pusher_a
            .push(multicast_put_literal(KEYEXPR, &payload).expect("put item"))
            .expect("A's loop has attached its pipeline");
        for _ in 0..100 {
            if fired_probe.load(Ordering::SeqCst) > 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("subscriber did not fire within the 3s budget");
    };

    tokio::select! {
        _ = drive_b => panic!("subscriber drive loop ended unexpectedly"),
        _ = drive_a => panic!("publisher drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    assert_eq!(fired.load(Ordering::SeqCst), 1, "exactly one delivery");
    assert_eq!(
        dispatcher_b.active_peers(),
        1,
        "B admitted A from its compressed JOIN beacon"
    );
}

/// R311y232 (transport-qos ACTIVATION e2e, POSITIVE arm) — the composed real-UDP
/// path with the QoS conduit ACTIVE: BOTH nodes offer `is_qos` (the `--multicast-qos`
/// knob -> `MulticastParams.is_qos`), node A publishes through a DIRECT
/// [`TokioMulticastSession::publish_qos`] at a NON-DEFAULT priority, A's drive loop
/// mints the per-priority conduit + writes the frame `ext_qos` (`params_a.is_qos`), and
/// the qos subscriber B admits + delivers. This proves the whole `publish_qos` path
/// COMPOSES over a real socket (qos JOIN ext encode/decode + framed Push + delivery)
/// AND gives `Session::publish_qos` a real end-to-end driver.
///
/// SCOPE (R311y234 review correction — do not oversell): with BOTH nodes qos, B admits
/// ANY peer (`multicast_rx.rs:121`, admit iff `qos_next_sns.is_none() || params.is_qos`),
/// so this arm does NOT by itself discriminate is_qos on vs off — a DEFAULT delivery
/// would pass the same keyexpr/payload assertions. The is_qos DISCRIMINATION is the
/// sibling NEGATIVE arm [`qos_publisher_refused_by_non_qos_subscriber`] (a non-qos B
/// REFUSES a qos A's JOIN -> no admit, no delivery), and the per-priority
/// band-survival / frame-`ext_qos` proof is the deterministic
/// `wz_session_core::multicast_tx::qos_emit_tests` (run in default CI by Layer C1bc).
/// This arm's unique value is the composed real-socket delivery + the live
/// `publish_qos` driver, not a standalone qos-handshake proof.
#[cfg(feature = "transport-qos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M qos arm runs it via --ignored"]
async fn qos_group_publish_qos_reaches_subscriber() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(qos_group_publish_qos_reaches_subscriber),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // Distinct group port from the sibling loopback tests (7449/7450/7451) so the
    // --ignored lane never contends on the same multicast bind.
    const QOS_PORT: u16 = 7453;
    let qos_params = |zid_byte: u8| MulticastParams {
        is_qos: true,
        ..mc_params(zid_byte)
    };

    // Subscriber node B: qos group-joined socket + observer-backed drive loop.
    let mut link_b =
        MulticastLink::new(|| UdpDriver::bind_multicast(GROUP, QOS_PORT, loopback_on()));
    let mut dispatcher_b = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_b = qos_params(0xBB);

    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer_b = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        observer_b
            .subscribe(KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, KEYEXPR);
                assert_eq!(sample.payload, PAYLOAD);
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    // Publisher node A: ephemeral-bound socket targeting the group, DRIVEN through a
    // direct multicast Session so `publish_qos` (not a hand-built tx item) is the
    // originator under test.
    let mut link_a = MulticastLink::new(|| bind_publisher(QOS_PORT));
    let mut dispatcher_a = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_a = qos_params(0xAA);

    let producer_a = MulticastTxProducer::new();
    let producer_b = MulticastTxProducer::new();

    let clock = Arc::new(TokioTime::new());
    // The direct multicast Session whose `publish_qos` feeds A's drive-loop channel.
    let session_a: TokioMulticastSession = TokioMulticastSession::new_multicast(
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        clock.clone(),
        params_a.policy,
        producer_a.clone(),
    );

    let drive_b = drive_multicast_session(
        &mut dispatcher_b,
        MulticastDriveConfig {
            params: &params_b,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_b,
        clock.as_ref(),
        |event| observer_b.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered),
        &producer_b,
    );
    let drive_a = drive_multicast_session(
        &mut dispatcher_a,
        MulticastDriveConfig {
            params: &params_a,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_a,
        clock.as_ref(),
        |_| {},
        &producer_a,
    );

    let fired_probe = fired.clone();
    let scenario = async move {
        // Give A's qos JOIN beacons time to admit it into B's peer table.
        tokio::time::sleep(Duration::from_millis(300)).await;
        // The DIRECT multicast-Session prioritized publish (the finding's path):
        // publish_qos stamps InteractiveHigh onto the owned publication, and A's drive
        // loop `multicast_tx_emit` selects the per-priority conduit + frame ext_qos
        // because params_a.is_qos = true. On a non-qos group the same call would
        // clamp to DEFAULT (byte-identical); here the qos offer travelled the wire.
        session_a
            .publish_qos(
                KEYEXPR,
                PAYLOAD,
                PublishOptions::put(),
                Priority::InteractiveHigh,
            )
            .expect("multicast publish_qos");
        for _ in 0..100 {
            if fired_probe.load(Ordering::SeqCst) > 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("qos subscriber did not fire within the 3s budget");
    };

    tokio::select! {
        _ = drive_b => panic!("subscriber drive loop ended unexpectedly"),
        _ = drive_a => panic!("publisher drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    assert_eq!(fired.load(Ordering::SeqCst), 1, "exactly one qos delivery");
    // Both nodes are qos, so this admission is unconditional (not a discriminator);
    // the refusal discriminator lives in the negative arm below.
    assert_eq!(
        dispatcher_b.active_peers(),
        1,
        "qos B admitted the qos peer's JOIN"
    );
}

/// R311y234 (the is_qos DISCRIMINATOR the positive arm lacks) — the group-agreed
/// REFUSAL over REAL UDP: a qos publisher A (`is_qos=true`, so its JOIN carries the
/// qos ext) meets a NON-qos subscriber B (`is_qos=false`). B REFUSES A's JOIN
/// under zenoh's rule (`judge_join`: peer-qos AND !local-qos is the ONE refused case;
/// zenoh-pico has no such rule, so B states `GroupJoinRule::Zenoh`), so A is never admitted and its
/// prioritized Put is dropped as from-an-unknown-peer. `active_peers()==0` is the
/// DETERMINISTIC discriminator — not timing-dependent: B never admits A no matter how
/// many JOIN beacons arrive — and `fired==0` confirms no delivery. This is the ONLY
/// configuration that exercises the is_qos WIRE gate, so together with the positive
/// arm (delivery when both agree) + C1bc's band proof the activation is genuinely
/// proven, not smoke-tested. Both nodes compile WITH transport-qos; the discrimination
/// is B's RUNTIME `is_qos=false`, the mismatch a non-qos zenoh member presents to a
/// qos one.
#[cfg(feature = "transport-qos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M qos arm runs it via --ignored"]
async fn qos_publisher_refused_by_non_qos_subscriber() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(qos_publisher_refused_by_non_qos_subscriber),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // Distinct group port from the other loopback tests (7449..7453).
    const REFUSE_PORT: u16 = 7454;

    // Subscriber node B is NON-qos (the mc_params default is_qos=false).
    let mut link_b =
        MulticastLink::new(|| UdpDriver::bind_multicast(GROUP, REFUSE_PORT, loopback_on()));
    let mut dispatcher_b = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let mut params_b = mc_params(0xBB);
    // zenoh's rule is judged only in a build whose domain of `group-join-rule` holds it.
    if params_b
        .policy
        .select_group_join_rule(wz_session_core::multicast_params::GroupJoinRule::Zenoh)
        .is_err()
    {
        return;
    }
    assert!(
        !params_b.is_qos,
        "node B must be non-qos for the refusal arm"
    );

    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer_b = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        observer_b
            .subscribe(KEYEXPR, move |_sample| {
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    // Publisher node A is qos, driven through a direct Session::publish_qos.
    let mut link_a = MulticastLink::new(|| bind_publisher(REFUSE_PORT));
    let mut dispatcher_a = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_a = MulticastParams {
        is_qos: true,
        ..mc_params(0xAA)
    };

    let producer_a = MulticastTxProducer::new();
    let producer_b = MulticastTxProducer::new();

    let clock = Arc::new(TokioTime::new());
    let session_a: TokioMulticastSession = TokioMulticastSession::new_multicast(
        Arc::new(wz_runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        clock.clone(),
        params_a.policy,
        producer_a.clone(),
    );

    let drive_b = drive_multicast_session(
        &mut dispatcher_b,
        MulticastDriveConfig {
            params: &params_b,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_b,
        clock.as_ref(),
        |event| observer_b.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered),
        &producer_b,
    );
    let drive_a = drive_multicast_session(
        &mut dispatcher_a,
        MulticastDriveConfig {
            params: &params_a,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_a,
        clock.as_ref(),
        |_| {},
        &producer_a,
    );

    let scenario = async move {
        // Let A's qos JOIN beacons reach B (~6 beacons at 50ms) so B has had every
        // chance to admit; a non-qos B refuses each. Then publish and observe past the
        // positive arm's ~330ms delivery time to confirm nothing arrives.
        tokio::time::sleep(Duration::from_millis(300)).await;
        session_a
            .publish_qos(
                KEYEXPR,
                PAYLOAD,
                PublishOptions::put(),
                Priority::InteractiveHigh,
            )
            .expect("multicast publish_qos");
        tokio::time::sleep(Duration::from_millis(700)).await;
    };

    tokio::select! {
        _ = drive_b => panic!("subscriber drive loop ended unexpectedly"),
        _ = drive_a => panic!("publisher drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    // The discriminator: a non-qos B never admitted the qos peer, so its prioritized
    // Put was dropped. If is_qos were ignored on the wire, B would admit A and deliver.
    assert_eq!(
        dispatcher_b.active_peers(),
        0,
        "non-qos B must REFUSE the qos peer's JOIN (the group-agreed gate)"
    );
    assert_eq!(
        fired.load(Ordering::SeqCst),
        0,
        "no delivery: the refused qos peer's frame is dropped as from-an-unknown-peer"
    );
}

/// R311ko — the fragmentation leg of the same two-node topology: the
/// group runs a 64-byte batch budget (the owned push codec caps payloads
/// at the bounded profile, so "oversize" is a frame past a SMALL budget —
/// the unicast fixtures shrink the mtu the same way), the publisher's
/// 200-byte put leaves its loop as a `T_MID_FRAGMENT` chain, and the
/// subscriber node's loop reassembles it back into one delivered sample.
/// Distinct group port from `publisher_push_reaches_group_subscriber` so
/// the two tests never contend on the same multicast bind.
#[cfg(feature = "transport-fragmentation")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn oversize_put_fragments_and_reassembles_across_nodes() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(oversize_put_fragments_and_reassembles_across_nodes),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    const FRAG_PORT: u16 = 7450;
    const FRAG_KEYEXPR: &str = "demo/mc/frag";
    let payload: Vec<u8> = (0..200u32).map(|i| (i * 13) as u8).collect();
    let frag_params = |zid_byte: u8| MulticastParams {
        batch_size: 64,
        ..mc_params(zid_byte)
    };

    let mut link_b =
        MulticastLink::new(|| UdpDriver::bind_multicast(GROUP, FRAG_PORT, loopback_on()));
    let mut dispatcher_b = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_b = frag_params(0xBB);

    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        let expect = payload.clone();
        observer
            .subscribe(FRAG_KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, FRAG_KEYEXPR);
                assert_eq!(sample.payload, &expect[..]);
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    let mut link_a = MulticastLink::new(|| bind_publisher(FRAG_PORT));
    let mut dispatcher_a = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_a = frag_params(0xAA);

    let producer_a = MulticastTxProducer::new();
    let producer_b = MulticastTxProducer::new();

    let clock = TokioTime::new();
    let drive_b = drive_multicast_session(
        &mut dispatcher_b,
        MulticastDriveConfig {
            params: &params_b,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_b,
        &clock,
        |event| observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered),
        &producer_b,
    );
    let drive_a = drive_multicast_session(
        &mut dispatcher_a,
        MulticastDriveConfig {
            params: &params_a,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_a,
        &clock,
        |_| {},
        &producer_a,
    );

    let fired_probe = fired.clone();
    let put_payload = payload.clone();
    let pusher_a = producer_a.clone();
    let scenario = async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        pusher_a
            .push(multicast_put_literal(FRAG_KEYEXPR, &put_payload).expect("put item"))
            .expect("A's loop has attached its pipeline");
        for _ in 0..100 {
            if fired_probe.load(Ordering::SeqCst) > 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("subscriber did not fire within the 3s budget");
    };

    tokio::select! {
        _ = drive_b => panic!("subscriber drive loop ended unexpectedly"),
        _ = drive_a => panic!("publisher drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    assert_eq!(fired.load(Ordering::SeqCst), 1, "exactly one delivery");
}

/// R311oq — concurrent multi-peer reassembly pool isolation over a real UDP
/// multicast socket: the pool/quota-under-load (concurrent multi-chain) leg the
/// single-publisher `oversize_put_fragments_and_reassembles_across_nodes` does
/// not exercise.
///
/// Two publishers (A, C) on distinct ephemeral sockets send DISTINCT oversize
/// (fragmented) Puts to the SAME group concurrently. The subscriber node B's
/// reassembly pool keys each chain by source address
/// ([`multicast_chain_key`](wz_session_core::multicast_dispatch)), so the two
/// interleaved fragment streams reassemble into two INDEPENDENT byte-exact
/// samples — neither bleeds into the other even though their datagrams race on
/// the wire.
///
/// ## Determinism (no-flaky)
///
/// OUTCOME-deterministic regardless of how the OS interleaves A's and C's
/// datagrams: per-source keying isolates the chains, so ANY interleaving
/// reassembles both. Loopback multicast does not drop and the volume is small
/// (~8 datagrams total — no UDP burst overflow). Both publishes are queued only
/// AFTER a JOIN-admission settle so B has both peers in its table before their
/// fragments arrive. The sole synchronization is a poll-on-condition for both
/// deliveries. A cross-contaminated merge would match NEITHER expected payload
/// (or fail frame decode), so the two byte-exact assertions are the isolation
/// proof. ([[feedback-no-flaky-ever]])
#[cfg(feature = "transport-fragmentation")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn concurrent_peers_fragment_reassemble_in_isolation() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(concurrent_peers_fragment_reassemble_in_isolation),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    const CONC_PORT: u16 = 7451;
    const CONC_KEYEXPR: &str = "demo/mc/frag-conc";
    // Two DISTINCT oversize payloads so each delivered sample is attributable to
    // its publisher and a cross-contaminated merge would match NEITHER.
    let payload_a: Vec<u8> = (0..200u32).map(|i| (i * 13) as u8).collect();
    let payload_c: Vec<u8> = (0..200u32).map(|i| (i * 7 + 3) as u8).collect();
    assert_ne!(
        payload_a, payload_c,
        "the two Puts must differ so each delivery is attributable"
    );
    // 64-byte batch budget forces each ~200-byte Put into a T_MID_FRAGMENT chain
    // (same shrink the sibling oversize test uses).
    let conc_params = |zid_byte: u8| MulticastParams {
        batch_size: 64,
        ..mc_params(zid_byte)
    };

    // ── Subscriber B: joins the group, collects every delivered payload.
    let mut link_b =
        MulticastLink::new(|| UdpDriver::bind_multicast(GROUP, CONC_PORT, loopback_on()));
    let mut dispatcher_b = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_b = conc_params(0xBB);

    let delivered: Arc<std::sync::Mutex<Vec<Vec<u8>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut observer = ApplicationLayerObserver::new();
    {
        let delivered = delivered.clone();
        observer
            .subscribe(CONC_KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, CONC_KEYEXPR);
                delivered.lock().unwrap().push(sample.payload.to_vec());
            })
            .expect("no quota is stated on this table");
    }

    // ── Publishers A and C: distinct ephemeral sockets -> distinct source
    //    addresses -> distinct source-keyed chains in B's pool.
    let mut link_a = MulticastLink::new(|| bind_publisher(CONC_PORT));
    let mut dispatcher_a = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_a = conc_params(0xAA);

    let mut link_c = MulticastLink::new(|| bind_publisher(CONC_PORT));
    let mut dispatcher_c = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_c = conc_params(0xCC);

    let producer_a = MulticastTxProducer::new();
    let producer_c = MulticastTxProducer::new();
    let producer_b = MulticastTxProducer::new();

    let clock = TokioTime::new();
    let drive_b = drive_multicast_session(
        &mut dispatcher_b,
        MulticastDriveConfig {
            params: &params_b,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_b,
        &clock,
        |event| observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered),
        &producer_b,
    );
    let drive_a = drive_multicast_session(
        &mut dispatcher_a,
        MulticastDriveConfig {
            params: &params_a,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_a,
        &clock,
        |_| {},
        &producer_a,
    );
    let drive_c = drive_multicast_session(
        &mut dispatcher_c,
        MulticastDriveConfig {
            params: &params_c,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_c,
        &clock,
        |_| {},
        &producer_c,
    );

    let delivered_probe = delivered.clone();
    let exp_a = payload_a.clone();
    let exp_c = payload_c.clone();
    let pusher_a = producer_a.clone();
    let pusher_c = producer_c.clone();
    let scenario = async move {
        // Both publishers' JOIN beacons admit them into B's peer table first
        // (an un-admitted peer's fragments are dropped at B's SN gate).
        tokio::time::sleep(Duration::from_millis(400)).await;
        // Then both publish their oversize Put — the two fragment chains
        // interleave on the group and B's pool must keep them separate.
        pusher_a
            .push(multicast_put_literal(CONC_KEYEXPR, &exp_a).expect("put A"))
            .expect("A's loop has attached its pipeline");
        pusher_c
            .push(multicast_put_literal(CONC_KEYEXPR, &exp_c).expect("put C"))
            .expect("C's loop has attached its pipeline");
        for _ in 0..150 {
            {
                let got = delivered_probe.lock().unwrap();
                if got.iter().any(|p| p == &exp_a) && got.iter().any(|p| p == &exp_c) {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("both concurrent oversize Puts not delivered within the budget");
    };

    tokio::select! {
        _ = drive_b => panic!("subscriber drive loop ended unexpectedly"),
        _ = drive_a => panic!("publisher A drive loop ended unexpectedly"),
        _ = drive_c => panic!("publisher C drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    let got = delivered.lock().unwrap().clone();
    // Exactly two deliveries, one per concurrent peer, each byte-exact — neither
    // source-keyed chain bled into the other.
    assert_eq!(
        got.len(),
        2,
        "exactly two deliveries (one per concurrent peer), got {}",
        got.len()
    );
    assert!(
        got.contains(&payload_a),
        "publisher A's oversize Put reassembled byte-exact in isolation"
    );
    assert!(
        got.contains(&payload_c),
        "publisher C's oversize Put reassembled byte-exact in isolation"
    );
    // B admitted both concurrent publishers (the two source-keyed chains).
    assert_eq!(
        dispatcher_b.active_peers(),
        2,
        "B admitted both concurrent publishers from their JOIN beacons"
    );
}

/// R311y188 — router-multicast-faces slice 3: the run-mode egress helper
/// `spawn_router_mcast_egress` binds + drives the group loop on a SEPARATE task;
/// an owned publication on its returned sender (the sender a
/// `RouterForwarder::attach_mcast_group` holds) reaches a group subscriber. The
/// forwarder->sender half is the non-socket unit
/// `routed_push_broadcasts_to_attached_mcast_group`; this is the sender->group
/// socket half — the same owned-message seam, closed end to end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn router_egress_helper_reaches_group_subscriber() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(router_egress_helper_reaches_group_subscriber),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // Distinct group port from every other test that binds this group, so the
    // --ignored lane never contends on the same multicast bind.
    //
    // R2672 (item 774) — this used to say "distinct from 7449 / 7450" and was
    // 7451, which is `concurrent_peers_fragment_reassemble_in_isolation`'s
    // CONC_PORT in this same file: a hand-checked list that omitted one of its
    // own members. `scripts/lib/multicast_address_collision_gate.py` now derives
    // that set instead of anyone maintaining it by eye.
    const HELPER_PORT: u16 = 7452;

    // Subscriber node: group-joined socket + observer-backed drive loop.
    let mut link_b =
        MulticastLink::new(|| UdpDriver::bind_multicast(GROUP, HELPER_PORT, loopback_on()));
    let mut dispatcher_b = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params_b = mc_params(0xBB);

    let fired = Arc::new(AtomicUsize::new(0));
    let mut observer = ApplicationLayerObserver::new();
    {
        let fired = fired.clone();
        observer
            .subscribe(KEYEXPR, move |sample| {
                assert_eq!(sample.keyexpr, KEYEXPR);
                assert_eq!(sample.payload, PAYLOAD);
                fired.fetch_add(1, Ordering::SeqCst);
            })
            .expect("no quota is stated on this table");
    }

    let producer_b = MulticastTxProducer::new();
    let clock = TokioTime::new();
    let drive_b = drive_multicast_session(
        &mut dispatcher_b,
        MulticastDriveConfig {
            params: &params_b,
            tick_ms: 10,
            max_iters: None,
        },
        &mut link_b,
        &clock,
        |event| observer.dispatch_event(event, &wz_session_core::declare_reply_sink::Unanswered),
        &producer_b,
    );

    // The router egress: the PRODUCTION helper spawns the group drive loop on its
    // own task and returns the sender `RouterForwarder::attach_mcast_group` holds.
    // `qos = false`: this loopback witness pins the pico-faithful 2-channel group
    // (the per-priority conduit is exercised by the dedicated qos witness, R311y232).
    // R2333 (open-debt item 15) — the helper now returns its stop handle beside
    // the sender. This test keeps it alive for the run and stops it at the end,
    // which is also the socket-level witness that the production helper's group
    // face CAN be stopped: `Stopped` is only reachable through the signal.
    let (tx, mcast_stop) = spawn_router_mcast_egress(
        GROUP,
        HELPER_PORT,
        router_profile(vec![0xAA; 4]),
        group_options_on(),
        None,
    );

    let fired_probe = fired.clone();
    let scenario = async move {
        // Give the helper's JOIN beacons time to admit it into B's peer table.
        tokio::time::sleep(Duration::from_millis(300)).await;
        tx.push(multicast_put_literal(KEYEXPR, PAYLOAD).expect("put item"))
            .expect("the egress helper's loop has attached its pipeline");
        for _ in 0..100 {
            if fired_probe.load(Ordering::SeqCst) > 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("subscriber did not fire within the 3s budget");
    };

    tokio::select! {
        _ = drive_b => panic!("subscriber drive loop ended unexpectedly"),
        _ = scenario => {}
    }

    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "exactly one delivery via the egress helper"
    );
    assert_eq!(
        dispatcher_b.active_peers(),
        1,
        "B admitted the egress helper from its JOIN beacon"
    );

    // R2333 — the production helper's face stops on ASK, on a real socket. The
    // only door to `Stopped` is the signal (link loss yields `LinkLost`, and this
    // helper runs with no iteration budget so `IterationLimit` is unreachable),
    // so this outcome IS the proof that an in-tree router can leave its group.
    assert_eq!(
        mcast_stop.stop().await,
        Some(MulticastOutcome::Stopped),
        "the egress helper's stop handle must end its group face gracefully"
    );
}

/// R311y454 — the `#iface=` MULTICAST honor, both halves, on real sockets: the
/// receiver joins the group on one interface and the sender pins its egress to
/// another, and the datagram does not arrive; pin both to the same interface and it
/// does.
///
/// # Why this is a wz-internal proof and not a cross-impl one
///
/// The interface pin is NOT foreign-observable on a single host, and that is
/// measured rather than assumed. `IP_MULTICAST_ALL` defaults to 1, so a
/// wildcard-bound socket receives group traffic joined ANYWHERE on the host — and a
/// foreign peer co-bound on the same group and port (which
/// `SO_REUSEADDR`/`SO_REUSEPORT` exist to allow, and which zenoh-pico sets
/// unconditionally at `vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c`
/// :180,185) supplies exactly that device-level membership. With a pico peer joined
/// on a real NIC, a `lo`-joined wz socket still receives that NIC's traffic, so the
/// A/B collapses. Observing the pin needs two link domains — two hosts, or netns
/// with `CAP_NET_ADMIN`.
///
/// # The precondition, and why a unique PORT is not enough
///
/// The leaking membership is per `(group, device)` — the PORT only decides which
/// socket receives what the membership already let in. So a sibling test joining
/// `224.0.0.224` with `INADDR_ANY` (which the kernel resolves to the default-route
/// device) installs a host membership on that device, and this test's arm B, whose
/// egress is pinned to that same device, then receives its own datagram on a port
/// nothing else binds. Measured: this test passed alone and FAILED inside the
/// file's concurrent run for exactly that reason.
///
/// Hence a DEDICATED GROUP in the organization-local `239.0.0.0/8` scope, which no
/// other test, lane, or zenoh default touches — with no host membership for that
/// group on the other device, arm B has nothing to leak through. A unique port is
/// kept too, but it is the group that carries the guarantee.
///
/// This is also why no cross-impl version can run ON ONE HOST: a foreign peer has
/// to share the GROUP to be interoperating at all, and sharing the group is what
/// creates the membership that hides the pin. R2586 built the version that does
/// not share a host stack. `wz_multicast_extra_join_pico_netns_interop` puts a pico
/// peer in its own network namespace, and its unpinned arm shows the interface a
/// membership is installed on decides delivery.
#[cfg(feature = "locator-iface")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real multicast sockets + a non-loopback NIC (environment-dependent, the \
            file's opt-in convention); Layer M runs it via --ignored"]
async fn a_multicast_iface_pin_decides_whether_the_group_datagram_arrives() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_multicast_iface_pin_decides_whether_the_group_datagram_arrives),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    use wz_runtime_tokio::{LinkDriver, Reliability, TxFrame, UdpDriver};

    // A group NOTHING else joins — not this file's other tests, not any lane, not
    // zenoh's `224.0.0.224` default. Organization-local scope (239.0.0.0/8, RFC2365),
    // the range reserved for exactly this. The discriminator rests on there being no
    // OTHER host membership for this group (see the doc comment); the distinct port
    // is belt-and-braces.
    const IFACE_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 78);
    const IFACE_PORT: u16 = 7459;

    // Arm B needs a non-`lo` device that is USABLE as a multicast selector: up,
    // running, and carrying an IPv4 address. Unlike the `SO_BINDTODEVICE` arm in
    // `quic_e2e` — which accepts any device that merely exists, DOWN included —
    // `IP_MULTICAST_IF` takes an ADDRESS, so a carrier-less bridge is rejected
    // outright (upstream `bail!`s on exactly that, `zenoh-util/src/net/mod.rs:233-238`,
    // and so does wz). Picking the first sorted non-`lo` name without this filter
    // chose a DOWN docker bridge on the author's host and the arm errored instead of
    // discriminating. Sorted for reproducibility; a host with no usable non-loopback
    // NIC panics rather than skipping, because a skipped arm reports green while
    // proving nothing.
    let mut names: Vec<String> = std::fs::read_dir("/sys/class/net")
        .expect("read /sys/class/net (Linux host with sysfs)")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "lo")
        .collect();
    names.sort();
    let other = names
        .into_iter()
        .find(|n| {
            // The production resolver is the filter, used here only to choose test
            // DATA — the assertions below are about datagram delivery, never about
            // what this call returned.
            wz_runtime_tokio::link_interfaces::unicast_addresses_of_interface(n)
                .is_ok_and(|addrs| addrs.iter().any(|a| a.is_ipv4()))
        })
        .expect(
            "a non-loopback interface that is up, running and has an IPv4 address; \
             this A/B cannot run without one",
        );

    /// One arm: join the group pinned to `rx_iface`, send one frame pinned to
    /// `tx_iface`, and report whether it arrived inside the budget.
    async fn arrives(group: Ipv4Addr, rx_iface: &str, tx_iface: &str, port: u16) -> bool {
        let mut rx = UdpDriver::bind_multicast(
            group,
            port,
            McastSocketConfig {
                iface: Some(rx_iface),
                ..loopback_on()
            },
        )
        .await
        .unwrap_or_else(|e| panic!("join {group}:{port} on {rx_iface}: {e}"));
        let mut tx = UdpDriver::bind_multicast_tx(
            group,
            port,
            McastSocketConfig {
                iface: Some(tx_iface),
                ..loopback_on()
            },
        )
        .await
        .unwrap_or_else(|e| panic!("multicast tx pinned to {tx_iface}: {e}"));
        // A raw datagram, not a zenoh frame: the property under test is whether the
        // kernel delivers across the pinned interfaces at all, so decoding it would
        // only add ways for the test to fail for unrelated reasons.
        let payload = b"wz-iface-pin-probe".to_vec();
        for _ in 0..5 {
            tx.send(&TxFrame { bytes: &payload }, Reliability::BestEffort)
                .await
                .expect("send to the group");
            match tokio::time::timeout(Duration::from_millis(200), rx.poll_event()).await {
                Ok(_) => return true,
                Err(_) => continue,
            }
        }
        false
    }

    // Arm A (calibration): both halves on `lo`, the interface loopback multicast
    // actually traverses. Must arrive, or arm B's silence proves nothing.
    let same_iface = arrives(IFACE_GROUP, "lo", "lo", IFACE_PORT).await;
    // Arm B (the discriminator): receiver joined on `lo`, egress pinned elsewhere.
    let crossed_ifaces = arrives(IFACE_GROUP, "lo", &other, IFACE_PORT + 1).await;

    assert!(
        same_iface,
        "a group joined on `lo` did not receive a datagram whose egress was also pinned \
         to `lo` — the pin is over-restrictive, and the negative arm below would then \
         prove nothing"
    );
    assert!(
        !crossed_ifaces,
        "a group joined on `lo` received a datagram whose egress was pinned to \
         `{other}` — one of the two pins did not take effect (IP_MULTICAST_IF on the \
         sender, or imr_interface on the join)"
    );
}

/// R2584 — an IPv6 multicast group, end to end on real sockets. The group's
/// datagram arrives because the receiver joined it, and a `#join=` group arrives
/// the same way. The constructor used to be typed `Ipv4Addr`, so none of this
/// could be written before.
///
/// # Why a non-`lo` NIC
///
/// `lo` has no `IFF_MULTICAST`, so a datagram cannot travel over it. Every arm
/// pins BOTH halves to one interface that can carry multicast. `ff02::/16` is
/// link-local scope, and pinning keeps the join and the send on the same
/// interface on a host with several.
///
/// ⚠ This does NOT witness the pin itself, and that was measured: with the v6
/// egress pin and the membership interface both DROPPED, this test stayed green,
/// because the kernel's default put the join and the send on one interface anyway.
/// The pin is witnessed from the kernel's own records instead, by the unit test
/// `a_v6_iface_pin_reaches_the_membership_and_the_egress`.
///
/// # The control, and what keeps it meaningful
///
/// Arm B binds the same way, joins a DIFFERENT group, and is sent a group no
/// socket joins. It must receive nothing. That is what makes arm A's arrival a
/// statement about the membership rather than about a wildcard-bound port. It
/// holds only while no other membership for that group exists on the interface,
/// because `IPV6_MULTICAST_ALL`, like its v4 counterpart, delivers any group held
/// anywhere on the host. So every group here is a dedicated `ff02::7a7a:*` that
/// nothing else in the tree joins.
///
/// # What is still not witnessed by delivery
///
/// That a pin to one interface keeps traffic off another. That needs two
/// v6-capable multicast NICs, one to join on and one to send on, which is the v4
/// test above's shape; a runner with a single NIC could not run it.
#[cfg(feature = "locator-iface")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real IPv6 multicast sockets + a non-loopback v6 NIC (environment-dependent, \
            the file's opt-in convention); Layer M runs it via --ignored"]
async fn an_ipv6_group_datagram_arrives_through_its_membership_and_only_through_it() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(an_ipv6_group_datagram_arrives_through_its_membership_and_only_through_it),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    use std::net::Ipv6Addr;
    use wz_runtime_tokio::{LinkDriver, Reliability, TxFrame};

    const JOINED: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0x7a7a, 0x4e01);
    const OTHER_JOINED: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0x7a7a, 0x4e02);
    const NOBODY_JOINS: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0x7a7a, 0x4e03);
    const EXTRA: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0x7a7a, 0x4e04);
    const PORT: u16 = 7471;
    // `IFF_MULTICAST` from `<net/if.h>`; sysfs prints the flags word in hex.
    const IFF_MULTICAST: u32 = 0x1000;

    // A non-`lo` interface that can carry IPv6 multicast: IFF_MULTICAST per sysfs,
    // plus up, running and holding a v6 address per the production resolver,
    // which here only chooses test DATA. Sorted for reproducibility. A host with
    // no such interface PANICS rather than skipping, because a skipped arm
    // reports green having proved nothing.
    let mut names: Vec<String> = std::fs::read_dir("/sys/class/net")
        .expect("read /sys/class/net (Linux host with sysfs)")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "lo")
        .collect();
    names.sort();
    let nic = names
        .into_iter()
        .find(|n| {
            let multicast = std::fs::read_to_string(format!("/sys/class/net/{n}/flags"))
                .ok()
                .and_then(|s| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok())
                .is_some_and(|flags| flags & IFF_MULTICAST != 0);
            multicast
                && wz_runtime_tokio::link_interfaces::unicast_addresses_of_interface(n)
                    .is_ok_and(|addrs| addrs.iter().any(|a| a.is_ipv6()))
        })
        .expect(
            "a non-loopback interface with IFF_MULTICAST that is up, running and has an \
             IPv6 address; this test cannot run without one",
        );

    /// Bind a receiver for `group` (plus `joins`) and a sender to `dest`, both
    /// pinned to `nic`, send one datagram and report whether it arrived.
    async fn arrives(
        nic: &str,
        group: Ipv6Addr,
        joins: &[std::net::IpAddr],
        dest: Ipv6Addr,
        port: u16,
    ) -> bool {
        let mut rx = UdpDriver::bind_multicast(
            group,
            port,
            McastSocketConfig {
                iface: Some(nic),
                extra_joins: joins,
                ..loopback_on()
            },
        )
        .await
        .unwrap_or_else(|e| panic!("join [{group}]:{port} on {nic}: {e}"));
        let mut tx = UdpDriver::bind_multicast_tx(
            dest,
            port,
            McastSocketConfig {
                iface: Some(nic),
                ..loopback_on()
            },
        )
        .await
        .unwrap_or_else(|e| panic!("v6 multicast tx pinned to {nic}: {e}"));
        let payload = b"wz-v6-membership-probe".to_vec();
        for _ in 0..5 {
            tx.send(&TxFrame { bytes: &payload }, Reliability::BestEffort)
                .await
                .unwrap_or_else(|e| panic!("send to [{dest}]:{port} via {nic}: {e}"));
            if tokio::time::timeout(Duration::from_millis(200), rx.poll_event())
                .await
                .is_ok()
            {
                return true;
            }
        }
        false
    }

    let joined = arrives(&nic, JOINED, &[], JOINED, PORT).await;
    let not_joined = arrives(&nic, OTHER_JOINED, &[], NOBODY_JOINS, PORT + 1).await;
    let extra = arrives(
        &nic,
        JOINED,
        &[std::net::IpAddr::V6(EXTRA)],
        EXTRA,
        PORT + 2,
    )
    .await;

    assert!(
        joined,
        "a v6 group joined on `{nic}` did not receive a datagram sent to it via `{nic}`"
    );
    assert!(
        !not_joined,
        "a socket that joined a different group received a datagram for a group nobody \
         joined on `{nic}`, so arm A's arrival says nothing about the membership"
    );
    assert!(
        extra,
        "a v6 receiver given #join={EXTRA} did not receive a datagram sent to that group"
    );
}

/// R2850 (open-debt item 821) — a router's face on a group is ONE member: every
/// datagram it sends, its JOIN beacons and the data it forwards alike, leaves
/// from ONE source address, and that address is its send socket rather than the
/// group port it reads on.
///
/// The defect this pins: the router joined a group as two faces, an egress on a
/// send-only socket and an ingress on the joined one, and both beaconed under
/// the router's zid. Upstream keys a multicast peer by its locator, so a zenoh
/// member admitted the router twice. A listener on the group sees exactly what
/// a member sees, so the witness is the set of source addresses it records for
/// the router's zid: it must hold one address, carrying both a beacon and a
/// forwarded frame.
#[cfg(feature = "routing-accept")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn a_router_group_face_is_one_member_from_one_source_address() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_router_group_face_is_one_member_from_one_source_address),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    use std::collections::BTreeSet;
    use wz_runtime_tokio::multicast_glue::spawn_router_mcast_group;
    use wz_runtime_tokio::{LinkDriver, LinkEvent};
    use wz_session_core::wire_const;

    const FACE_PORT: u16 = 7455;
    let router_zid = vec![0xAC; 4];

    let mut listener = UdpDriver::bind_multicast(GROUP, FACE_PORT, loopback_on())
        .await
        .expect("bind the listening member");
    let face = spawn_router_mcast_group(
        GROUP,
        FACE_PORT,
        router_profile(router_zid.clone()),
        group_options_on(),
        None,
    );

    let mut beacon_sources = BTreeSet::new();
    let mut frame_sources = BTreeSet::new();
    let mut sent = false;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1_500);
    while tokio::time::Instant::now() < deadline {
        if !sent && !beacon_sources.is_empty() {
            face.outbound
                .push(multicast_put_literal(KEYEXPR, PAYLOAD).expect("put item"))
                .expect("the group face's loop has attached its pipeline");
            sent = true;
        }
        let event = tokio::time::timeout(Duration::from_millis(100), listener.poll_event()).await;
        let Ok(LinkEvent::Rx(rx)) = event else {
            continue;
        };
        let src = rx.src.expect("a multicast datagram carries its source");
        match rx.bytes.first().map(|h| h & 0x1f) {
            Some(wire_const::T_MID_JOIN) => {
                if let Some(join) = wz_session_core::multicast_join::decode_join(&rx.bytes) {
                    if join.zid == router_zid.as_slice() {
                        beacon_sources.insert(src);
                    }
                }
            }
            // The listener sends nothing, and no other test uses this port, so
            // every frame on it is the router's.
            Some(wire_const::T_MID_FRAME) => {
                frame_sources.insert(src);
            }
            _ => {}
        }
    }
    face.stop.stop().await;

    assert_eq!(
        beacon_sources.len(),
        1,
        "the router's zid beaconed from {beacon_sources:?}: one member is one source address"
    );
    assert_eq!(
        frame_sources, beacon_sources,
        "the forwarded frame must leave from the address the beacons announce"
    );
    let only = beacon_sources.iter().next().expect("one source");
    assert_ne!(
        only.port(),
        FACE_PORT,
        "the face sends from its send socket, not from the group port it reads on"
    );
}

/// R2850 — the same one face also READS the group: a member's Put reaches the
/// face's ingress channel. The receive half moved with the send half onto one
/// driver (`UdpDriver::bind_multicast_link`), so it is witnessed on its own
/// rather than inferred from the send half working.
#[cfg(feature = "routing-accept")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn a_router_group_face_receives_what_a_member_publishes() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_router_group_face_receives_what_a_member_publishes),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    use wz_runtime_tokio::accept_loop::McastIngressBody;
    use wz_runtime_tokio::multicast_glue::spawn_router_mcast_group;

    const FACE_PORT: u16 = 7456;
    let mut face = spawn_router_mcast_group(
        GROUP,
        FACE_PORT,
        router_profile(vec![0xAD; 4]),
        group_options_on(),
        None,
    );

    // The member: a peer loop on its own send socket, publishing one Put once
    // its beacons have had time to admit it into the face's peer table.
    let mut member =
        MulticastLink::new(|| UdpDriver::bind_multicast_tx(GROUP, FACE_PORT, loopback_on()));
    let mut dispatcher = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params = mc_params(0xAE);
    let tx = MulticastTxProducer::new();
    let clock = TokioTime::new();
    let drive = drive_multicast_session(
        &mut dispatcher,
        MulticastDriveConfig {
            params: &params,
            tick_ms: 10,
            max_iters: None,
        },
        &mut member,
        &clock,
        |_| {},
        &tx,
    );
    let scenario = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        tx.push(multicast_put_literal(KEYEXPR, PAYLOAD).expect("put item"))
            .expect("the member's loop has attached its pipeline");
        tokio::time::timeout(Duration::from_secs(3), face.ingress.recv())
            .await
            .expect("the face's ingress yielded nothing within 3s")
            .expect("the face's ingress channel closed")
    };
    let item = tokio::select! {
        _ = drive => panic!("the member's drive loop ended unexpectedly"),
        item = scenario => item,
    };
    face.stop.stop().await;
    assert!(
        matches!(item.body, McastIngressBody::Push(_)),
        "the member's Put arrives as a Push"
    );
}

/// The one sample of `family` whose labels include every one of `labels`.
#[cfg(all(feature = "routing-accept", feature = "transport-stats"))]
fn sample(doc: &str, family: &str, labels: &[&str]) -> u64 {
    let found: Vec<&str> = doc
        .lines()
        .filter(|line| line.starts_with(&format!("{family}{{")))
        .filter(|line| labels.iter().all(|l| line.contains(l)))
        .collect();
    assert_eq!(
        found.len(),
        1,
        "`{family}` with {labels:?} must be written exactly once:\n{doc}"
    );
    let value = found[0].rsplit(' ').next().expect("a sample has a value");
    value
        .parse::<f64>()
        .unwrap_or_else(|e| panic!("`{value}` is not a number: {e}")) as u64
}

/// R2852 (`transport-stats`) — a router's group face reports its traffic in
/// the NODE's registry, as a zenoh router's registry holds its multicast
/// transport: one opened transport labelled by the group, the member's Put
/// counted on the member, the face's own beacons counted as sent, and the
/// transport listed disconnected once the face stops.
///
/// Until this round the face's loop recorded into `()`, so the registry a
/// router serves on its metrics key reported zero for its group while zenoh
/// reports every datagram. The control is that: pass `None` for the registry
/// and the group is absent from the document.
#[cfg(all(feature = "routing-accept", feature = "transport-stats"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn a_router_group_face_counts_its_traffic_in_the_node_registry() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_router_group_face_counts_its_traffic_in_the_node_registry),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    use wz_runtime_tokio::multicast_glue::spawn_router_mcast_group;
    use wz_runtime_tokio::node_stats::NodeStats;
    use wz_session_core::stats_registry::MetricsQuery;
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    const FACE_PORT: u16 = 7457;
    let router_zid = vec![0xAF; 4];
    let node = NodeStats::new(&zid_to_zenoh_hex(&router_zid), WhatAmI::Router, "v1");
    let mut face = spawn_router_mcast_group(
        GROUP,
        FACE_PORT,
        router_profile(router_zid),
        group_options_on(),
        Some(node.clone()),
    );

    let mut member =
        MulticastLink::new(|| UdpDriver::bind_multicast_tx(GROUP, FACE_PORT, loopback_on()));
    let mut dispatcher = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params = mc_params(0xB0);
    let tx = MulticastTxProducer::new();
    let clock = TokioTime::new();
    let drive = drive_multicast_session(
        &mut dispatcher,
        MulticastDriveConfig {
            params: &params,
            tick_ms: 10,
            max_iters: None,
        },
        &mut member,
        &clock,
        |_| {},
        &tx,
    );
    let scenario = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        tx.push(multicast_put_literal(KEYEXPR, PAYLOAD).expect("put item"))
            .expect("the member's loop has attached its pipeline");
        tokio::time::timeout(Duration::from_secs(3), face.ingress.recv())
            .await
            .expect("the face's ingress yielded nothing within 3s")
            .expect("the face's ingress channel closed")
    };
    tokio::select! {
        _ = drive => panic!("the member's drive loop ended unexpectedly"),
        _ = scenario => {}
    };

    let group = format!("remote_group=\"udp/{GROUP}:{FACE_PORT}\"");
    let group_part = [group.as_str(), "remote_zid=\"\"", "disconnected=\"false\""];
    let remote = format!("remote_zid=\"{}\"", zid_to_zenoh_hex(&[0xB0; 4]));
    let mut open = String::new();
    node.snapshot()
        .encode_metrics(&mut open, MetricsQuery::default());
    let local = format!("local_id=\"{}\"", zid_to_zenoh_hex(&[0xAF; 4]));
    assert_eq!(
        sample(&open, "zenoh_transports_opened", &[local.as_str()]),
        1,
        "the group face is ONE opened transport; its member is a partition"
    );
    assert!(
        sample(&open, "zenoh_rx_per_transport_bytes_total", &group_part) > 0,
        "the member's datagrams are counted on the group"
    );
    assert!(
        sample(
            &open,
            "zenoh_tx_transport_message_per_transport_total",
            &group_part
        ) > 0,
        "the face's own beacons are counted as sent"
    );
    assert_eq!(
        sample(
            &open,
            "zenoh_rx_network_message_per_transport_total",
            &[group.as_str(), remote.as_str(), "message=\"put\""]
        ),
        1,
        "the member's Put is counted on the member"
    );

    face.stop.stop().await;
    let mut closed = String::new();
    node.snapshot().encode_metrics(
        &mut closed,
        MetricsQuery {
            disconnected: true,
            ..MetricsQuery::default()
        },
    );
    assert!(
        sample(
            &closed,
            "zenoh_rx_per_transport_bytes_total",
            &[group.as_str(), "remote_zid=\"\"", "disconnected=\"true\""]
        ) > 0,
        "a stopped face's transport is listed disconnected, with its counts"
    );
    assert!(
        !closed
            .lines()
            .any(|l| l.contains(&group) && l.contains("disconnected=\"false\"")),
        "and nothing of it is still open:\n{closed}"
    );
}

/// `resource-snapshot`: a router's group face spaces the transport messages its members send, on
/// the same seam the node registry counts them on, and the count is the group's own meter, which
/// the router reads for its snapshot. Before the face's recorder carried the meter, a node that
/// received only through a group reported no messages at all.
///
/// The member's beacon and its Put reach the face, so at least two transport messages are
/// counted and the first has no interval; with the registry on as well, the two counters name
/// the same number of transport messages.
#[cfg(all(feature = "routing-accept", feature = "resource-snapshot"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
async fn a_router_group_face_spaces_the_messages_its_members_send() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_router_group_face_spaces_the_messages_its_members_send),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    use wz_runtime_tokio::multicast_glue::spawn_router_mcast_group;

    const FACE_PORT: u16 = 7472;
    let mut face = spawn_router_mcast_group(
        GROUP,
        FACE_PORT,
        router_profile(vec![0xAE; 4]),
        group_options_on(),
        None,
    );
    assert_eq!(
        face.message_reading().messages,
        0,
        "a group nobody has spoken in has counted nothing"
    );

    let mut member =
        MulticastLink::new(|| UdpDriver::bind_multicast_tx(GROUP, FACE_PORT, loopback_on()));
    let mut dispatcher = MulticastDispatcher::<8>::new(MulticastConfig::new(5_000));
    let params = mc_params(0xB1);
    let tx = MulticastTxProducer::new();
    let clock = TokioTime::new();
    let drive = drive_multicast_session(
        &mut dispatcher,
        MulticastDriveConfig {
            params: &params,
            tick_ms: 10,
            max_iters: None,
        },
        &mut member,
        &clock,
        |_| {},
        &tx,
    );
    let scenario = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        tx.push(multicast_put_literal(KEYEXPR, PAYLOAD).expect("put item"))
            .expect("the member's loop has attached its pipeline");
        tokio::time::timeout(Duration::from_secs(3), face.ingress.recv())
            .await
            .expect("the face's ingress yielded nothing within 3s")
            .expect("the face's ingress channel closed")
    };
    tokio::select! {
        _ = drive => panic!("the member's drive loop ended unexpectedly"),
        _ = scenario => {}
    };

    let reading = face.message_reading();
    assert!(
        reading.messages >= 2,
        "the member's beacon and its Put were counted: {reading:?}"
    );
    let spaced: u64 = reading.intervals.iter().sum();
    assert!(
        spaced >= 1 && spaced < reading.messages,
        "the first message has no interval and a later one has: {reading:?}"
    );
    assert!(
        reading.interval_sum_us < 5_000_000,
        "the messages are a fraction of a second apart, so the clock read is on the loop's epoch: {reading:?}"
    );

    // The meter is the group's and outlives its face: what it counted is still there to retire.
    let meter = std::sync::Arc::clone(&face.messages);
    face.stop.stop().await;
    assert!(meter.reading().messages >= reading.messages);
}
