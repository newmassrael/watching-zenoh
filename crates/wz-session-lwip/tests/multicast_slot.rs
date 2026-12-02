// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast pump on the `session-slot` profile (fixed-memory step S9c): its
//! reply queue is a table that refuses and counts, and the pump lives in a cell of
//! a table the image declares, claimed before it runs and given back when it ends.
//!
//! Before this step the multicast loop's reply queue was an `Rc<RefCell<VecDeque>>`
//! that grew for as long as a peer kept asking, and the pump was built into the
//! future of its task, so a session on the slot profile could not be spawned at all
//! (a task cell has a size, and a peer table and a router are bigger). Four claims,
//! each counted by one counting `#[global_allocator]`:
//!
//! - THE QUEUE: filled to its capacity it takes every reply; the reply past it is
//!   dropped and counted, nothing is heard of it again, the others keep their order,
//!   a drained queue takes replies again, and none of it costs the heap anything (the
//!   items here are the inline kind: a `ResponseFinal` is a request id and a QoS
//!   word; the boxed kinds' bodies are the codec owned mirrors' step);
//! - THE CELL: a pump claimed from the table costs the heap nothing, a claim on a
//!   full table is refused, counted, and gives back the group socket the refused
//!   session held, and a cell is claimable again once its pump is gone;
//! - THE RUN: the pump in its cell admits a peer from the group over the lwIP
//!   loopback, as the heap profile's pump does, as a task of a static runtime.
//!
//! What a beacon or a framed reply costs on the way out is NOT claimed: the JOIN and
//! the data frames are still built into `Vec`s by `wz-session-core`'s multicast
//! encoders, which is that crate's step.
//!
//! Host-test level: no board runs it, and the stack the pump takes is not measured.

use wz_link_lwip::rx_sockets::{bind_session_multicast_rx_in, SessionMulticastRxPool};
use wz_link_lwip::LwipLink;
use wz_runtime_coop::{ClockSource, CoopLocalSet, RuntimeCell};
use wz_session_core::multicast_dispatch::{MulticastConfig, MulticastDispatcher};
use wz_session_core::multicast_join::encode_join;
use wz_session_core::multicast_params::{MulticastOutcome, MulticastParams};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::owned_send::OwnedSend;
use wz_session_core::sample::QosLevel;
use wz_session_core::sn::{self, MulticastTxConduits};
use wz_session_core::wire_id::RequestId;
use wz_session_core::WhatAmI;
use wz_session_lwip::multicast_drive::{
    spawn_multicast_pump, LwipMulticastDriver, MulticastReplyQueue, MulticastSession,
    MulticastSlots, MulticastSpawnRefused,
};

#[path = "support/alloc_count.rs"]
mod alloc_count;
use alloc_count::Measurement;

#[global_allocator]
static GLOBAL: alloc_count::CountingAllocator = alloc_count::CountingAllocator;

/// A block of the arena's alignment.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Block([u8; wz_session_core::bounded::ARENA_ALIGN]);

/// A reply queue over the entries a session's open reserves for it, lent from an arena of the
/// test's (`MulticastReplyQueue::over`) and placed for the rest of the process, as the sink takes
/// the queue by a `'static` reference. Made before any measurement: what the open takes is not
/// queue traffic.
fn reply_queue() -> &'static MulticastReplyQueue {
    let bytes = MulticastReplyQueue::entries_bytes().expect("the entries fit the address space");
    let blocks = bytes.div_ceil(wz_session_core::bounded::ARENA_ALIGN);
    let memory: &'static mut [Block] =
        vec![Block([0; wz_session_core::bounded::ARENA_ALIGN]); blocks].leak();
    let len = core::mem::size_of_val(memory);
    // SAFETY: the memory is aligned to the arena's alignment and leaked, so it outlives every
    // table lent from it, and nothing else reaches it.
    let mut arena = unsafe {
        wz_session_core::bounded::Arena::over(core::ptr::NonNull::from(memory).cast::<u8>(), len)
    };
    let entries = arena
        .lend(MulticastReplyQueue::ENTRIES)
        .expect("the arena holds the entries");
    Box::leak(Box::new(MulticastReplyQueue::over(entries)))
}

/// A clock that never moves, so no JOIN interval or lease deadline advances and the
/// run is the same on every host.
#[derive(Clone, Default)]
struct Frozen;
impl ClockSource for Frozen {
    fn now_us(&self) -> u64 {
        0
    }
}

fn params(zid: &[u8]) -> MulticastParams {
    MulticastParams {
        whatami: WhatAmI::Peer,
        zid: wz_session_core::session_zid::SessionZid::new(zid)
            .expect("a 1 to 16 byte zid, not all zero"),
        lease_ms: 5_000,
        join_interval_ms: 1,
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
        join_rule: wz_session_core::multicast_params::GroupJoinRule::Pico,
        max_sessions: None,
        policy: wz_session_core::policy::SessionPolicy::defaults(),
        limits: wz_session_core::limits::SessionLimits::BUILD,
    }
}

fn final_for(request_id: RequestId) -> OwnedSend {
    OwnedSend::reliable(NetworkMessage::ResponseFinal(
        wz_session_core::response_final_build::build_response_final(
            request_id,
            QosLevel::default(),
        ),
    ))
}

fn id_of(item: OwnedSend) -> RequestId {
    match item.into_message() {
        Some(NetworkMessage::ResponseFinal(response_final)) => response_final.request_id,
        other => panic!("only finals were queued, got {other:?}"),
    }
}

/// The queue holds exactly the declared `MAX_MULTICAST_REPLIES` replies, drops the
/// ones past it and counts them, keeps FIFO order, takes replies again once drained,
/// and allocates nothing for any of it.
#[test]
fn the_reply_queue_refuses_the_reply_it_has_no_room_for_and_counts_it() {
    use wz_session_core::caps::MAX_MULTICAST_REPLIES;
    use wz_session_core::multicast_reply_sink::MulticastReplyEnqueue;

    const CAP: usize = MAX_MULTICAST_REPLIES;
    let replies = reply_queue();
    let sink: &'static MulticastReplyQueue = replies;
    assert_eq!(
        replies.capacity(),
        CAP,
        "the queue is sized by the declared limit, not by the image"
    );
    // CAP to fill it, two past it, and one more once it is drained.
    let last = RequestId::try_from(CAP + 3).expect("the limit fits a request id");
    let items: Vec<OwnedSend> = (1..=last).map(final_for).collect();
    let mut items = items.into_iter();
    let m = Measurement::new();

    let ((), n) = m.count("fill to capacity", || {
        for _ in 0..CAP {
            sink.enqueue(items.next().expect("an item"));
        }
    });
    assert_eq!(n, 0, "filling the queue to its limit costs the heap 0");
    assert_eq!(
        (replies.len(), replies.dropped()),
        (CAP, 0),
        "full, none dropped"
    );

    let ((), n) = m.count("past capacity", || {
        sink.enqueue(items.next().expect("an item"));
        sink.enqueue(items.next().expect("an item"));
    });
    assert_eq!(n, 0, "a refused reply costs the heap nothing either");
    assert_eq!(
        (replies.len(), replies.dropped()),
        (CAP, 2),
        "two replies past the limit were dropped and counted, the queue is still full"
    );

    let (order, n) = m.count("drain", || {
        let mut order: [RequestId; CAP] = [0; CAP];
        for slot in &mut order {
            *slot = id_of(replies.pop().expect("a queued reply"));
        }
        order
    });
    assert_eq!(n, 0, "draining costs the heap nothing");
    let expected: [RequestId; CAP] =
        core::array::from_fn(|at| RequestId::try_from(at + 1).expect("fits"));
    assert_eq!(order, expected, "FIFO, and the dropped ones are not in it");
    assert!(replies.pop().is_none() && replies.is_empty());

    // The count only rises, and a drained queue takes replies again.
    sink.enqueue(items.next().expect("an item"));
    assert_eq!((replies.len(), replies.dropped()), (1, 2));
    assert_eq!(id_of(replies.pop().expect("the reply")), last);
}

/// A queue its session holds to two replies drops the third and counts it, keeps the two it
/// holds in their order, and costs the heap nothing for it: the quota the session states bounds
/// the queue below the storage the build sized.
#[test]
fn a_reply_queue_held_to_two_by_its_session_drops_the_third() {
    use wz_session_core::limit_binding::{LimitSpec, Quota};
    use wz_session_core::limits::{MaxMulticastReplies, SessionLimits};
    use wz_session_core::multicast_reply_sink::MulticastReplyEnqueue;

    let replies = reply_queue();
    let sink: &'static MulticastReplyQueue = replies;
    let mut limits = SessionLimits::defaults();
    let stated = limits.select_max_multicast_replies(Quota::at_most(2));
    if MaxMulticastReplies::DOMAIN.is_singleton() {
        assert!(stated.is_err(), "a build of one value refuses two");
        return;
    }
    stated.expect("two is inside the domain");
    replies.limit_to(&limits);
    assert_eq!(replies.capacity(), 2);

    let items: Vec<OwnedSend> = (1..=3).map(final_for).collect();
    let mut items = items.into_iter();
    let m = Measurement::new();
    let ((), n) = m.count("past the stated quota", || {
        for _ in 0..3 {
            sink.enqueue(items.next().expect("an item"));
        }
    });
    assert_eq!(n, 0, "a reply refused by the quota costs the heap nothing");
    assert_eq!((replies.len(), replies.dropped()), (2, 1));
    assert_eq!(replies.pop().map(id_of), Some(1));
    assert_eq!(replies.pop().map(id_of), Some(2));
    assert!(replies.pop().is_none(), "the third was dropped");
}

type Groups = MulticastSlots<Frozen, 4, 1>;
type Sockets = SessionMulticastRxPool<2>;

/// A group session over a socket claimed out of `pool`, with the `peer` JOIN
/// already queued on the group, built OUTSIDE any window (the session's `Vec`
/// zid is the test's, not the pump's).
fn session(
    link: &LwipLink,
    pool: &'static Sockets,
    port: u16,
    max_iters: Option<usize>,
) -> MulticastSession<4> {
    let group = wz_link_lwip::rx_sockets::SESSION_MULTICAST_GROUP_DEFAULT;
    let socket = bind_session_multicast_rx_in(link, group, port, pool).expect("bind + join");
    MulticastSession {
        dispatcher: MulticastDispatcher::<4>::new(MulticastConfig::new(5_000)),
        driver: LwipMulticastDriver::new(socket, group, port),
        params: params(&[0xAA, 0xBB, 0xCC, 0xDD]),
        policy: wz_session_core::policy::SessionPolicy::defaults(),
        tick_ms: 5,
        max_iters,
    }
}

/// A pump claimed from a table costs the heap nothing; a claim on a full table is
/// refused, counted, and its socket goes back to its pool; the cell is claimable
/// again once its pump is gone.
#[test]
fn a_claim_on_a_full_table_is_refused_counted_and_gives_back_its_socket() {
    static GROUPS: Groups = MulticastSlots::new();
    static SOCKETS: Sockets = SessionMulticastRxPool::new();
    static RUNTIME: RuntimeCell<Frozen, 2, 256, 4> = RuntimeCell::new();

    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link: &'static LwipLink = Box::leak(Box::new(link));
    let runtime = RUNTIME.start(Frozen).expect("the runtime starts once");
    let first = session(link, &SOCKETS, 7491, None);
    let second = session(link, &SOCKETS, 7492, None);
    assert_eq!(SOCKETS.in_use(), 2, "a socket for each session offered");
    let m = Measurement::new();

    let (claimed, n) = m.count("claim", || GROUPS.claim(runtime.clone(), link, first));
    let pump = claimed.expect("a free cell takes the pump");
    assert_eq!(n, 0, "building the pump in its cell costs the heap nothing");
    assert_eq!((GROUPS.in_use(), GROUPS.refused()), (1, 0));
    assert_eq!(
        pump.dispatcher().active_peers(),
        0,
        "up, with no member yet"
    );

    let (refused, n) = m.count("refused claim", || {
        GROUPS.claim(runtime.clone(), link, second)
    });
    assert_eq!(
        refused.err(),
        Some(MulticastSpawnRefused::NoCell),
        "a full table says so by name"
    );
    assert_eq!(n, 0, "a refusal costs the heap nothing");
    assert_eq!((GROUPS.in_use(), GROUPS.refused()), (1, 1), "counted once");
    assert_eq!(
        SOCKETS.in_use(),
        1,
        "the refused session's socket went back to its pool"
    );

    drop(pump);
    assert_eq!(GROUPS.in_use(), 0, "the cell is free once its pump is gone");
    assert_eq!(SOCKETS.in_use(), 0, "and its socket is back too");
    let again = GROUPS
        .claim(runtime.clone(), link, session(link, &SOCKETS, 7493, None))
        .expect("the freed cell takes the next pump");
    assert_eq!((GROUPS.in_use(), GROUPS.refused()), (1, 1));
    drop(again);
}

/// The pump in its cell does what the heap profile's pump does: a peer's JOIN, put on
/// the group from the peer's own socket, is delivered over the lwIP loopback and
/// admitted into the peer table (our own beacon, which comes back on the group, is
/// dropped by the link), and it runs as a task of a static runtime until its budget
/// ends it, which frees the cell. Turned red by a link that drops a datagram of
/// another member's socket as its own.
#[test]
fn the_pump_in_its_cell_admits_a_peer_over_the_loopback_as_a_task() {
    static GROUPS: Groups = MulticastSlots::new();
    static SOCKETS: Sockets = SessionMulticastRxPool::new();
    static RUNTIME: RuntimeCell<Frozen, 2, 256, 4> = RuntimeCell::new();

    let (_serial, link) = wz_link_lwip::lwip_test_link();
    let link: &'static LwipLink = Box::leak(Box::new(link));
    let group = wz_link_lwip::rx_sockets::SESSION_MULTICAST_GROUP_DEFAULT;
    let port = 7494;
    let runtime = RUNTIME.start(Frozen).expect("the runtime starts once");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");

    // The peer's JOIN is on the group before the pump exists, so the first pass reads it. It
    // leaves from a socket of the peer's own, as a member on another node sends: a group's link
    // drops what came from its own socket.
    let socket = bind_session_multicast_rx_in(link, group, port, &SOCKETS).expect("bind");
    let member: wz_link_lwip::LwipUdpSocket =
        wz_link_lwip::test_bind::bind(link, 0).expect("bind the peer's socket");
    let peer = params(&[0x01, 0x02, 0x03, 0x04]);
    let join = encode_join(
        &peer,
        &MulticastTxConduits::new(sn::mask_from_res(peer.seq_num_res)),
    );
    member.send_to(group, port, &join).expect("inject the JOIN");
    let hand_session = MulticastSession {
        dispatcher: MulticastDispatcher::<4>::new(MulticastConfig::new(5_000)),
        driver: LwipMulticastDriver::new(socket, group, port),
        params: params(&[0xAA, 0xBB, 0xCC, 0xDD]),
        policy: wz_session_core::policy::SessionPolicy::defaults(),
        tick_ms: 5,
        max_iters: Some(12),
    };

    // Driven by hand first: the member is admitted and the table says so.
    let mut hand = GROUPS
        .claim(runtime.clone(), link, hand_session)
        .expect("a cell");
    let mut outcome = None;
    for _ in 0..20 {
        outcome = hand.step(&mut |_| {}, &mut || None, None);
        if outcome.is_some() {
            break;
        }
    }
    assert_eq!(outcome, Some(MulticastOutcome::IterationLimit));
    assert_eq!(
        hand.dispatcher().active_peers(),
        1,
        "the JOIN admitted the peer"
    );
    drop(hand);
    assert_eq!(GROUPS.in_use(), 0);

    // And as a task of the static runtime, with a reply queue the loop pops from.
    let task_session = session(link, &SOCKETS, port, Some(6));
    let pump = GROUPS
        .claim(runtime.clone(), link, task_session)
        .expect("a cell");
    let handle = spawn_multicast_pump(&local, pump, |_event| {}, || None, || false)
        .expect("the task table has a cell");
    for _ in 0..40 {
        local.run_until_idle();
        if handle.is_finished() {
            break;
        }
    }
    assert!(handle.is_finished(), "the budget ends the task");
    drop(handle);
    local.run_until_idle();
    assert_eq!(GROUPS.in_use(), 0, "the ended task gave its cell back");
    assert_eq!(SOCKETS.in_use(), 0, "and its socket");
    link.leave_multicast_group(group).expect("leave group");
}
