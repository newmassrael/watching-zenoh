// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What `transport/link/tx/queue/allocation/mode` and `transport/link/rx/buffer_size` do to the
//! heap of a session whose links take their buffers of their pipeline
//! (docs/design/link-buffer-supply.md): when a link makes the batches of its transmit queue, and
//! how many receive buffers it keeps. zenoh's rules: an `init` queue makes one batch for each slot
//! of each priority's queue when its link is made and none after, a `lazy` one makes a lane's batch
//! the first time the lane wants one (`io/zenoh-transport/src/common/pipeline.rs` @
//! `None if self.batch_allocs < self.batch_config.0 => {`), and a link keeps
//! `rx_buffer_size / batch` receive buffers, at least one
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let mut n = rx_buffer_size / mtu;`).
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list, a client over
//! one stream to a stand-in: the thread's allocator counts each block of a batch's length the
//! session makes, and what the world allocates is left out. Every reading is a relation, between
//! two runs or two phases of one run.

use core::ops::RangeInclusive;

use wz_capi_port::WireKey;
use wz_runtime_coop::ClockSource;
use wz_session_core::link::QueueAllocation;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};

use super::redial_heap::{watched, watching, Blocks};
use super::sim::{each_seed, IpEngine, Sim, StandIn, STAND_IN_AT};
use super::{client_config, CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The batch the session states, less than its stand-in's, so the link's: no power of two, so no
/// table that grows by doubling takes a block of its length.
const BATCH: usize = 1_000;

/// The lengths a batch's block has: the batch, and the bytes a link keeps beside it in the block
/// (a stream frame's length), eight at most.
const FRAME: RangeInclusive<usize> = BATCH..=BATCH + 8;

/// The puts made into a link that takes nothing: one for each batch of the default queue and one
/// more.
const PUTS: usize = 3;

/// The samples the stand-in pushes at a session that reads.
const PUSHES: usize = 20;

const KEY: &str = "demo/supply";

/// A run's blocks of a batch's length once its link is established and once its traffic is over.
#[derive(Clone, Copy, Debug)]
struct Reading {
    open: Blocks,
    after: Blocks,
}

/// Run a client of `tx_queue` and `link_rx` in a world of `seed` to rest, one put sent whole, then
/// `traffic` and to rest again. The put has the lane of the traffic's puts make its first batch
/// whatever the session's open sent there, so what a reading adds is what the traffic wanted beside.
fn observe(
    seed: u64,
    tx_queue: TxQueueConf,
    link_rx: LinkRxConf,
    traffic: impl FnOnce(&Sim, &StandIn, &EngineHold<IpEngine>),
) -> Reading {
    let sim = Sim::new(seed);
    let peer = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    watching(FRAME, || {
        let engine = sim.open_ip(
            client_config()
                .with(|config| CoopConfig {
                    batch_size: BATCH as u16,
                    tx_queue,
                    link_rx,
                    ..config
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        sim.rest(&engine);
        put(&engine);
        sim.rest(&engine);
        let open = watched();
        traffic(&sim, &peer, &engine);
        sim.rest(&engine);
        Reading {
            open,
            after: watched(),
        }
    })
}

/// The session's queue, its batches made by `allocation`, the `data` queue `wider` slots wider
/// than the client's own.
fn queue(allocation: QueueAllocation, wider: usize) -> TxQueueConf {
    let mut queue = TxQueueConf {
        allocation,
        ..client_config().tx_queue
    };
    if let Some(size) = queue.sizes.get_mut(usize::from(Priority::Data.wire_byte())) {
        *size += wider;
    }
    queue
}

/// A droppable put of `engine`. Whether the link had room for it is not what a run reads.
fn put(engine: &EngineHold<IpEngine>) {
    let options = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Drop);
    let _ = engine.publish_on_wire_all(KEY, &WireKey::literal(), b"supply", &options);
}

/// Droppable puts into a stream that takes nothing, so the first batch is still the link's when
/// the next put wants one, then the room for what the link owes.
fn stalled_puts(sim: &Sim, _peer: &StandIn, engine: &EngineHold<IpEngine>) {
    let from_us = sim.clock().now_us();
    sim.withhold_room(STAND_IN_AT);
    for _ in 0..PUTS {
        put(engine);
    }
    sim.give_room(STAND_IN_AT);
}

/// A session whose `transport/link/tx/queue/allocation/mode` is `init` makes its queue's batches
/// when its link is established, one for each slot, and none after; one whose mode is `lazy` has
/// made fewer once a put was sent and makes the next the first time a put wants it, never more than
/// the `init` queue's. A link that keeps no rest of a frame has its batch back as each send returns,
/// so none of the puts after the first wants another and the `lazy` queue makes none. Turned red by a link that takes its batches of the session's arena, by a queue
/// that makes no batch for a slot of its size (`TxLanes::shape`), or by one that makes a batch past
/// those (`Book::free_for`).
#[test]
fn an_init_queue_makes_its_batches_at_the_open_and_a_lazy_one_on_traffic() {
    const WIDER: usize = 4;
    each_seed(|seed| {
        let run = |allocation, wider| {
            observe(
                seed,
                queue(allocation, wider),
                LinkRxConf::default(),
                stalled_puts,
            )
        };
        let init = run(QueueAllocation::Init, 0);
        let wide = run(QueueAllocation::Init, WIDER);
        let lazy = run(QueueAllocation::Lazy, 0);
        let readings = format!("init {init:?}\nwide {wide:?}\nlazy {lazy:?}");
        assert_eq!(
            wide.open.made - init.open.made,
            WIDER as i64,
            "a data queue four slots wider makes four more batches at the open:\n{readings}"
        );
        assert!(
            init.open.made > lazy.open.made,
            "an init queue has made more batches by the open than a lazy one:\n{readings}"
        );
        assert_eq!(
            init.after.made, init.open.made,
            "an init queue makes no batch after its open:\n{readings}"
        );
        assert_eq!(
            lazy.after.made > lazy.open.made,
            cfg!(wz_runtime_link_owes),
            "a lazy queue makes a batch when a put first wants it, as one does behind a batch the \
             link keeps:\n{readings}"
        );
        assert!(
            lazy.after.made <= init.after.made,
            "a lazy queue makes no more batches than its size:\n{readings}"
        );
    });
}

/// A session whose `transport/link/rx/buffer_size` is larger keeps more receive buffers on its
/// link, from its open and through what it reads after: `rx_buffer_size / batch` of each size, and
/// one where the size holds no whole batch. Turned red by a link that reads into a buffer of the
/// session's arena, by a pool sized by another divisor than the negotiated batch
/// (`LinkRxConf::pool_shape`), or by a pool a link lets go of after a read.
#[test]
fn a_larger_rx_buffer_size_keeps_more_receive_buffers() {
    const FEW: usize = 2;
    const MANY: usize = 6;
    each_seed(|seed| {
        let run = |buffer_size: usize| {
            observe(
                seed,
                queue(QueueAllocation::Init, 0),
                LinkRxConf {
                    buffer_size,
                    ..LinkRxConf::default()
                },
                |sim, peer, engine| {
                    for _ in 0..PUSHES {
                        peer.push(KEY, b"supply");
                        sim.rest(engine);
                    }
                },
            )
        };
        let short = run(BATCH / 2);
        let few = run(FEW * BATCH + BATCH / 2);
        let many = run(MANY * BATCH);
        let readings = format!("short {short:?}\nfew {few:?}\nmany {many:?}");
        assert_eq!(
            few.open.held - short.open.held,
            FEW as i64 - 1,
            "a size that holds no whole batch keeps one buffer:\n{readings}"
        );
        assert_eq!(
            many.open.held - few.open.held,
            MANY as i64 - FEW as i64,
            "one buffer for each whole batch of the size:\n{readings}"
        );
        for reading in [short, few, many] {
            assert_eq!(
                reading.after.held, reading.open.held,
                "kept through what is read after:\n{readings}"
            );
        }
    });
}
