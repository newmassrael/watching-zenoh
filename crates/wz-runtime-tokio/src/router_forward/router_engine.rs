// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tokio engine as the engine a router's forwarder runs on ([`RouterEngine`]): its wake is
//! tokio's `Notify`, which the accept loop's face drive awaits; its dial queue is the channel the
//! accept loop drains; and a long send runs on the runtime's blocking pool, or on a thread of its
//! own outside a runtime.

use wz_host_sync::ThreadRole;
use wz_router_core::router_engine::RouterEngine;
use wz_router_core::tick::RouterClock;

use crate::accept_loop::{DialIntent, DialIntentOrigin, DialIntentReceiver, DialIntentSender};
use crate::sync::PlainLocks;

/// The clock this engine hands the router it runs ([`RouterClock`]): the one its interceptor
/// contexts read (`interceptor_now`), in microseconds from the same origin, so a chain called
/// through a face of the router and through a session measures a rate on one clock.
pub fn router_clock() -> RouterClock {
    std::sync::Arc::new(|| u64::try_from(crate::interceptor_now().as_micros()).unwrap_or(u64::MAX))
}

impl RouterEngine for PlainLocks {
    type Wake = tokio::sync::Notify;
    type DialQueue = DialIntentSender;
    type DialDrain = DialIntentReceiver;
    type OffloadRefused = std::io::Error;
    #[cfg(feature = "router-multicast-faces")]
    type GroupTx = crate::multicast_pipeline::MulticastTxProducer;
    /// A build whose accept loop joins no group hands its router none.
    #[cfg(not(feature = "router-multicast-faces"))]
    type GroupTx = core::convert::Infallible;
    type Runtime = crate::runtime_impl::TokioRuntime;

    /// The process's reader, whose storage holds the default client set (the POSIX client)
    /// unless the application replaced it.
    #[cfg(all(wz_router_transport_shm, feature = "transport-shm"))]
    fn shm_resolver() -> std::sync::Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        std::sync::Arc::new(wz_shm_host::shm_reader::ShmReaderResolver::global())
    }

    #[cfg(all(wz_router_transport_shm, not(feature = "transport-shm")))]
    fn shm_resolver() -> std::sync::Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        std::sync::Arc::new(wz_router_core::shm_relay::NoSharedMemory)
    }

    #[cfg(feature = "router-multicast-faces")]
    fn group_push(
        tx: &crate::multicast_pipeline::MulticastTxProducer,
        send: wz_session_core::owned_send::OwnedSend,
    ) -> bool {
        matches!(
            tx.push(send),
            Ok(wz_session_core::tx_deadline::PushOutcome::Pushed)
        )
    }

    #[cfg(not(feature = "router-multicast-faces"))]
    fn group_push(
        tx: &core::convert::Infallible,
        _: wz_session_core::owned_send::OwnedSend,
    ) -> bool {
        match *tx {}
    }

    #[cfg(wz_router_transport_shm)]
    fn relay_holds(
        relay: &wz_router_core::shm_relay::ShmRelay<Self>,
    ) -> &dyn wz_session_core::extshm::ShmRelayHolds {
        relay
    }

    /// Unbounded: the router names a node off a flood it is ingesting and cannot wait for the
    /// accept loop to drain.
    fn dial_queue() -> (DialIntentSender, DialIntentReceiver) {
        tokio::sync::mpsc::unbounded_channel()
    }

    fn wake_new() -> tokio::sync::Notify {
        tokio::sync::Notify::new()
    }

    fn wake(wake: &tokio::sync::Notify) {
        wake.notify_one();
    }

    /// Tagged as gossip's: the forwarder names a node to dial only off a link-state flood, and the
    /// accept loop counts each plane's dials apart ([`DialIntentOrigin`]).
    fn dial(queue: &DialIntentSender, zid: Vec<u8>, locators: Vec<String>) -> bool {
        queue
            .send(DialIntent {
                zid,
                locators,
                origin: DialIntentOrigin::Gossip,
            })
            .is_ok()
    }

    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), std::io::Error> {
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn_blocking(send);
                Ok(())
            }
            Err(_) => {
                static CHAIN: ThreadRole = ThreadRole::new("zext-chain");
                CHAIN.builder().spawn(send).map(drop)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// A wake given before anyone waits is kept for the next wait, and two wakes are taken as one.
    /// Turned red by a wake that wakes only a waiter already waiting (`notify_waiters`).
    #[test]
    fn a_wake_before_the_wait_is_kept_for_it() {
        let wake = PlainLocks::wake_new();
        PlainLocks::wake(&wake);
        PlainLocks::wake(&wake);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("a runtime");
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), wake.notified())
                .await
                .expect("the kept wake is taken");
            assert!(
                tokio::time::timeout(Duration::from_millis(50), wake.notified())
                    .await
                    .is_err(),
                "two wakes before one wait are one"
            );
        });
    }

    /// A node queued to dial reaches the accept loop's end as a gossip intent, and a queue whose
    /// end is gone says so. Turned red by another origin, or by `true` from a closed queue.
    #[test]
    fn a_dial_reaches_the_drain_as_gossip_and_a_closed_drain_refuses_it() {
        let (queue, mut drain) = tokio::sync::mpsc::unbounded_channel();
        assert!(PlainLocks::dial(
            &queue,
            vec![7, 8],
            vec![String::from("tcp/127.0.0.1:7447")]
        ));
        assert_eq!(
            drain.try_recv().expect("the dial is queued"),
            DialIntent {
                zid: vec![7, 8],
                locators: vec![String::from("tcp/127.0.0.1:7447")],
                origin: DialIntentOrigin::Gossip,
            }
        );
        drop(drain);
        assert!(!PlainLocks::dial(
            &queue,
            vec![9],
            vec![String::from("tcp/127.0.0.1:7448")]
        ));
    }

    /// The router's clock is the one the engine's other interceptor contexts read: one origin.
    /// Turned red by a router clock with an origin of its own, which starts later.
    #[test]
    fn the_router_reads_the_interceptors_clock() {
        let engine = Duration::from_micros(router_clock()());
        let interceptors = crate::interceptor_now();
        assert!(
            engine <= interceptors,
            "one origin: {engine:?} read before {interceptors:?}"
        );
        assert!(
            interceptors - engine < Duration::from_secs(1),
            "one origin, read a moment apart: {engine:?} and {interceptors:?}"
        );
    }

    /// A publication put on a group is pushed only when a pipeline is attached to the group's
    /// producer: one with none drops it. Turned red by a push that reports a dropped message as
    /// pushed, or the reverse.
    #[cfg(feature = "router-multicast-faces")]
    #[test]
    fn a_group_push_is_kept_only_by_a_group_with_a_pipeline() {
        use wz_session_core::owned_send::OwnedSend;
        use wz_session_core::push_build::build_push_literal;
        use wz_session_core::qos::Priority;
        let publication = || {
            OwnedSend::publication(
                build_push_literal("demo/group", b"x").expect("a literal Push"),
                true,
                Priority::Data,
            )
        };
        let unlinked = crate::multicast_pipeline::MulticastTxProducer::new();
        assert!(
            !PlainLocks::group_push(&unlinked, publication()),
            "no pipeline: dropped"
        );
        let policy = wz_runtime_tokio_test_support::fixture_policy();
        let limits = wz_session_core::limits::SessionLimits::BUILD;
        let (attached, _tap) = crate::multicast_pipeline::MulticastTxTap::attach(
            &wz_session_core::multicast_params::MulticastParams {
                whatami: wz_session_core::WhatAmI::Router,
                zid: [0x01].into(),
                lease_ms: 5_000,
                join_interval_ms: 100,
                seq_num_res: 0x02,
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
                tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                    &policy, &limits,
                ),
                link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
                max_sessions: None,
                policy,
                limits,
            },
        );
        assert!(
            PlainLocks::group_push(&attached, publication()),
            "a pipeline: on its queue"
        );
    }

    /// A send handed over runs, off the calling thread, inside a runtime and outside one. Turned
    /// red by an offload that drops the send or runs it on the caller.
    #[test]
    fn an_offloaded_send_runs_off_the_calling_thread_with_and_without_a_runtime() {
        let caller = std::thread::current().id();
        let ran_on = |offload: &dyn Fn(Box<dyn FnOnce() + Send>)| {
            let (ran, heard) = mpsc::channel();
            offload(Box::new(move || {
                let _ = ran.send(std::thread::current().id());
            }));
            heard
                .recv_timeout(Duration::from_secs(5))
                .expect("the send ran")
        };
        let outside = ran_on(&|send| PlainLocks::offload(send).expect("a thread starts"));
        assert_ne!(outside, caller, "outside a runtime the send has a thread");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let _entered = runtime.enter();
        let inside = ran_on(&|send| PlainLocks::offload(send).expect("the pool takes it"));
        assert_ne!(
            inside, caller,
            "inside a runtime the send is on its blocking pool"
        );
    }
}
