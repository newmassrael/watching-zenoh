// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Credit-based egress of the router hat: what a face with a full queue costs the faces that do
//! not feed it.
//!
//! ## What it replaces
//!
//! The router drives every face from one loop task and calls [`FaceRouter::forward`] inline
//! from it. A forward to a destination whose queue was full used to wait for room inside the
//! send (`wait_for_room`), up to `wait_before_close` (5 s) for a message that may not be dropped,
//! and for that time the loop took no frame from any other face. One subscriber that stopped
//! reading therefore silenced every publisher in the router. Upstream parks the receive task of
//! the one link that publishes to it, because each link has a task of its own; here the unit of
//! isolation was the whole router (measured: a live pair 15 s without a message beside one
//! stopped subscriber, `docs/router-data-plane-scaling.md` 7.5).
//!
//! ## The rule
//!
//! A message that may not be dropped (a reliable `Push` with a blocking congestion control) is
//! sent with a probe ([`SessionLinkActions::try_send_network_message_qos`]), which asks once and
//! does not wait. What finds room leaves, and what does not is HELD, whole, in a queue of the
//! destination face, in the order it arrived:
//!
//! - a destination with held messages takes every later credited message behind them, so one
//!   source's messages to one destination keep their order;
//! - a destination that holds [`EgressBudget::per_destination_bytes`] GATES the face whose
//!   message filled it: [`FaceRouter::read_gate`] answers that face's drive, which stops
//!   reading that face and nothing else, until the destination holds no more than half of its
//!   budget. The face's peer meanwhile finds its own link full and waits as upstream's sender
//!   waits for a parked receive task, with the same deadline;
//! - the router as a whole holds at most [`EgressBudget::pool_bytes`]: past it, every face whose
//!   message is held is gated, whatever its destination holds, until the pool is down to half;
//! - a destination that holds messages and whose peer took nothing for its `wait_before_close` is
//!   closed as unresponsive, which is what a send that waited that long would have done, and its held
//!   messages go with it. The gates it held are released. A peer that takes a little at a time is
//!   waited for, however old what is held for it grows. Where the session counts nothing of what its
//!   peer took, the age of the oldest message held stands for it.
//!
//! A droppable message (best effort, or congestion control `Drop`) is not held: it keeps the send
//! it had, which waits `wait_before_drop` (1 ms) once and is then dropped at once while the
//! lane's congested mark stands, and was not what stalled the loop.
//!
//! ## The control lane
//!
//! A reliable link-state message is held the same way, in a queue of its own beside the data
//! queue of the destination ([`Lane`]). The router sends it from a change of its own tables (a
//! face coming up, a topology list taken in, the tick), on the loop that serves every face, and
//! no face can be told to slow down for it, so a send that waited for room there stopped the
//! loop for as long as it waited. Measured on a peer node whose own puts kept a link's queue full:
//! seventy-one link-state sends of 4.9 to 5.0 s over 960 recipes of upstream's routing test, all
//! on the node's loop, each holding the registration of a face, the topology a peer had sent and
//! the dial that answered it, and every recipe that lost its subscriber lost it there.
//!
//! The control lane differs from the data lane in two things. It is its own queue, so a control
//! message does not wait behind a data message that the link has no room for. And it gates no
//! face: topology must keep flowing, and two routers that each stopped reading the other for the
//! other's full control lane would wait on each other for ever. What bounds it is how long the peer
//! may take nothing before the destination is closed as unresponsive, as for the data lane.
//!
//! ## What is bounded, and by what
//!
//! Credit is counted in BYTES, the memory a held message really occupies: the size of the held
//! entry, which carries the message itself, and its payload. A count of messages would let a
//! destination keep sixty-four messages of a megabyte each, and every destination of a router
//! do the same. Two budgets, as a transport's connection and stream credit are two
//! (HTTP/2, QUIC): one per destination, so that a stopped reader costs the router a bounded
//! amount, and one for the router, so that many stopped readers together do too.
//!
//! A destination is gated at its budget, so what it can hold past it is what the gated faces had
//! already read: at most one inbound frame each. A message larger than the whole budget is still
//! held, as the only one its destination holds (a queue that refused it could never send it, and
//! the face that sent it would wait for nothing). A message that comes from no face (a multicast
//! ingress, a local publish) cannot be gated, and is sent as it was, waiting inside the send.
//!
//! ## Not covered
//!
//! A message whose payload is in shared memory is sent through the relay, whose mapping of the
//! payload for the destination cannot be undone and retried, and keeps the waiting send; so does a
//! query whose value, or a reply whose payload, is such a buffer. Any other query and reply is held
//! as a Push is, on behalf of the face it came from. A declaration, an interest and the final of a
//! query are held whoever sent them. All of them wait in the data lane behind what the destination
//! holds, so that they keep their order with it.
//!
//! A put of the node's own session is not held either: its publisher is the one to slow down,
//! and waits for room outside the tables ([`super::local_publish`]).
//!
//! ## A chain of fragments
//!
//! A message longer than the link's batch leaves as a chain of fragments, and a chain needs room
//! for each fragment in turn: its send waits between them. It used to wait where it was routed,
//! with the tables held for reading (or, from a pass of the held messages, on the loop), and a
//! destination that did not read then stopped the router for up to `wait_before_close` per chain:
//! every writer of the tables waited for that read, and every face's reader that queues behind a
//! waiting writer with them. The lock-order checker of a debug build (the tokio engine's `sync`) reports
//! such a wait, a condition variable waited on with the tables held. A chain is now sent off the
//! router's threads ([`FaceRouter::send_chain_off_thread`]) and its destination's lane is
//! marked while it goes, so that what follows it there is held behind it and keeps its order.
//!
//! A face that begins a chain where it is asked and keeps the rest of it on its link until the
//! message comes back answers no room for it as for any other message
//! ([`FaceIo::try_send_network_message_qos`]): its message is held, and each pass goes on with it.

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_host_sync::Mutex;
use wz_session_core::encoded_push::{EncodedPush, PushHead, SplicedPush};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_actions::{Unsent, UnsentShared};

use super::face_runtime::FaceRuntime;
use super::face_table::FaceRowRef;
use super::held_route::SharedCarrier;
use super::{peer_label, Branch, FaceRouter, OnTables, Tables};
use crate::counter::{Counter, Gauge};
use crate::face::FaceId;
use crate::face_io::{FaceIo, Offer};
use crate::face_marks::FaceMark;
use crate::persistent_map::{AssignedKeyHasher, NewHasherFor};
use crate::router_engine::RouterEngine;
use crate::router_inbound::SourceGate;
use crate::router_locks::RouterLocks;
use crate::tables_hold::TablesHold;

/// The gated faces, each with what it is gated on. Keyed by the node's own face numbers, hashed by
/// their own bits.
type GatedMap = HashMap<FaceId, HashSet<GateOn>, AssignedKeyHasher>;

/// The gated faces ([`Credit::gated`]), and how many there are, readable without the lock: the
/// drive of every face asks after each frame whether its face is gated, and almost always none is.
struct GatedFaces<L: RouterLocks> {
    faces: L::Lock<GatedMap>,
    /// `faces.len()`, stored each time the map is let go ([`GatedGuard`]).
    count: AtomicUsize,
}

impl<L: RouterLocks> Default for GatedFaces<L> {
    fn default() -> Self {
        Self {
            faces: L::mutex(HashMap::with_hasher(<AssignedKeyHasher as NewHasherFor<
                FaceId,
            >>::for_new_map())),
            count: AtomicUsize::new(0),
        }
    }
}

impl<L: RouterLocks> GatedFaces<L> {
    /// The map, held until the result is dropped.
    fn guard(&self) -> GatedGuard<'_, L> {
        GatedGuard {
            faces: L::guard(&self.faces),
            count: &self.count,
        }
    }

    /// Whether no face is gated, read without the lock. A moment old, as every reading of the
    /// gates is: a gate asserted by another face's thread since is seen at the next frame, and the
    /// face's own thread, which asserts the gates of its own messages, sees its own.
    fn none(&self) -> bool {
        self.count.load(Ordering::Acquire) == 0
    }
}

/// [`GatedFaces`] held: the map, and its count stored again when it is let go.
struct GatedGuard<'a, L: RouterLocks> {
    faces: L::Guard<'a, GatedMap>,
    count: &'a AtomicUsize,
}

impl<L: RouterLocks> std::ops::Deref for GatedGuard<'_, L> {
    type Target = GatedMap;

    fn deref(&self) -> &GatedMap {
        &self.faces
    }
}

impl<L: RouterLocks> std::ops::DerefMut for GatedGuard<'_, L> {
    fn deref_mut(&mut self) -> &mut GatedMap {
        &mut self.faces
    }
}

impl<L: RouterLocks> Drop for GatedGuard<'_, L> {
    fn drop(&mut self) {
        self.count.store(self.faces.len(), Ordering::Release);
    }
}

/// How many bytes the router lets a face's messages wait for, and where the faces that fed them
/// are gated.
///
/// A face that holds [`per_destination_bytes`](Self::per_destination_bytes) has a link that has
/// stopped taking frames for as long as they take to be written, which is the case the stage
/// exists for; a router that holds [`pool_bytes`](Self::pool_bytes) has many such faces, or one
/// whose messages are very large. Either gates the face whose message filled it. A face is
/// released when what it waits on is down to half, so that a budget hovering at its limit does
/// not gate and release a face with every message.
///
/// The defaults are four batches for a face (the link's own queue is two) and sixty-four
/// mebibytes for the router, which is two hundred and fifty-six faces each at its own budget.
/// They bound memory and are not tuned to a measured load; a host sized for more or less sets
/// its own ([`FaceRouter::with_egress_budget`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EgressBudget {
    /// The bytes one destination face may hold.
    pub per_destination_bytes: usize,
    /// The bytes every destination of the router may hold together.
    pub pool_bytes: usize,
}

impl EgressBudget {
    /// Four 64 KiB batches for a face.
    pub const DEFAULT_PER_DESTINATION_BYTES: usize = 4 * 64 * 1024;
    /// Sixty-four mebibytes for the router.
    pub const DEFAULT_POOL_BYTES: usize = 64 * 1024 * 1024;
}

impl Default for EgressBudget {
    fn default() -> Self {
        Self {
            per_destination_bytes: Self::DEFAULT_PER_DESTINATION_BYTES,
            pool_bytes: Self::DEFAULT_POOL_BYTES,
        }
    }
}

/// What a face is gated on: a destination that holds its budget, or the router's pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum GateOn {
    Destination(FaceRowRef),
    Pool,
}

/// One message waiting for room, with what the send needs to be asked again.
pub(super) struct Held {
    body: HeldBody,
    reliable: bool,
    express: bool,
    priority: Priority,
    /// When it was held, a reading of the router's clock: what stands for how long the destination's
    /// peer took nothing where its session does not count it ([`FaceRouter::sweep_egress`]).
    since: u64,
    /// What it costs the budgets, fixed when it is held so that what is taken back is what was
    /// put in whatever happens to the message between.
    cost: usize,
}

/// What a held entry sends when its destination has room.
pub(super) enum HeldBody {
    /// A message of the destination's own.
    Message(NetworkMessage),
    /// The node's links, sent behind the data the destination holds
    /// ([`OnTables::send_links_behind_data`]).
    LinksBehindData(NetworkMessage),
    /// A fan-out's Push, as the bytes it was encoded to once for every destination that holds it.
    Shared(HeldShare),
}

impl HeldBody {
    /// What the entry costs the budgets: a share costs what the message it stands for would, so
    /// a destination is gated where it was when it held messages.
    fn cost(&self) -> usize {
        match self {
            Self::Message(msg) | Self::LinksBehindData(msg) => message_cost(msg),
            Self::Shared(share) => entry_cost(share.payload),
        }
    }

    /// The lane the entry waits in: a share is a Push, which is data, and links sent behind data wait
    /// with it.
    fn lane(&self) -> Lane {
        match self {
            Self::Message(msg) => Lane::of(msg),
            Self::Shared(_) | Self::LinksBehindData(_) => Lane::Data,
        }
    }

    fn is_push(&self) -> bool {
        matches!(
            self,
            Self::Message(NetworkMessage::Push(_)) | Self::Shared(_)
        )
    }

    /// The branch of its query the entry, held for `dest`, goes out under.
    fn branch(&self, dest: FaceId) -> Option<Branch> {
        match self {
            Self::Message(msg) => Branch::of(dest, msg),
            Self::Shared(_) | Self::LinksBehindData(_) => None,
        }
    }
}

/// A destination's share of a fan-out's encoding: a counted reference to the bytes every
/// destination that holds the Put shares, and the head of this destination's key form where it is
/// not the one the bytes were encoded under. Upstream's router hands each destination a reference to
/// the payload and no copy (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
/// `payload: msg.payload.clone(),`); a destination that holds the Put here holds as little.
pub(super) struct HeldShare {
    encoded: Arc<EncodedPush>,
    head: Option<PushHead>,
    /// The payload bytes of the Put, read when it was held, which it costs as a message would.
    payload: usize,
}

impl HeldShare {
    /// `spliced`, the Push as the destination is sent it, kept over `counted`, the counted copy
    /// of the bytes it was spliced from and the payload bytes of its Put
    /// ([`SharedCarrier::counted`]).
    fn of((encoded, payload): (Arc<EncodedPush>, usize), spliced: SplicedPush<'_>) -> Self {
        Self {
            head: spliced.own_head(),
            encoded,
            payload,
        }
    }

    /// The Push as the destination's session frames it.
    fn spliced(&self) -> SplicedPush<'_> {
        match &self.head {
            Some(head) => self.encoded.spliced_under(head),
            None => self.encoded.spliced(),
        }
    }

    /// The Push read back as a message of the destination's own, its keys named as the
    /// destination is sent keys, or `None` when the bytes do not read back.
    fn message<F: FaceIo, L: RouterEngine>(
        &self,
        runtime: &FaceRuntime<F, L>,
    ) -> Option<NetworkMessage> {
        let mut msg = NetworkMessage::Push(Box::new(self.encoded.to_push().ok()?));
        runtime.name_keys(&mut msg);
        Some(msg)
    }
}

/// The branch of a request that did not leave, and whether its asker is told so
/// ([`Branch::lost_for`]).
type LostBranch = (Branch, bool);

/// What offering a held entry its destination's room did.
enum Offered {
    /// It left.
    Sent,
    /// The destination has no room: the entry, to be held again at the head of its queue.
    NoRoom(HeldBody),
    /// It is a chain of fragments, to be sent with a wait: the message.
    Chain(NetworkMessage),
    /// It will not leave, for the session's reason, or none where a share's bytes did not read
    /// back.
    Failed(Option<SendWireError>),
}

/// What a held entry costs the budgets: the entry, and the `payload` bytes it points at.
fn entry_cost(payload: usize) -> usize {
    std::mem::size_of::<Held>().saturating_add(payload)
}

/// The bytes a held message occupies: the entry that carries it and the payload it points at.
/// Another part of the message (the extension chain, the key suffix) is not counted; a Put that
/// carries a large one of those is not what a budget is for.
pub(super) fn message_cost(msg: &NetworkMessage) -> usize {
    let payload = match msg {
        NetworkMessage::Push(push) => match &push.body {
            wz_session_core::wire::PushOwnedVariant::CodecZenohMsgPut(put) => {
                wz_session_core::put_payload::payload_len(put)
            }
            _ => 0,
        },
        _ => 0,
    };
    entry_cost(payload)
}

/// The messages a destination face holds, oldest first, and what they cost together.
///
/// The bytes are kept here and nowhere else, beside the entries they are the sum of, so that
/// no caller can change the one and forget the other.
#[derive(Default)]
pub(super) struct EgressQueue {
    items: VecDeque<Held>,
    bytes: usize,
}

impl EgressQueue {
    /// What the queue holds, in bytes.
    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }

    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn push_back(&mut self, held: Held) {
        self.bytes += held.cost;
        self.items.push_back(held);
    }

    /// Put back at the front what [`Self::pop_front`] took and could not send.
    fn push_front(&mut self, held: Held) {
        self.bytes += held.cost;
        self.items.push_front(held);
    }

    fn pop_front(&mut self) -> Option<Held> {
        let held = self.items.pop_front()?;
        self.bytes -= held.cost;
        Some(held)
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    /// When the oldest message was held.
    fn oldest(&self) -> Option<u64> {
        self.items.front().map(|held| held.since)
    }

    /// The branches the requests it holds for `dest` go out under.
    fn branches(&self, dest: FaceId) -> impl Iterator<Item = Branch> + '_ {
        self.items
            .iter()
            .filter_map(move |held| held.body.branch(dest))
    }

    /// Drop everything, answering how many messages and bytes that was.
    fn clear(&mut self) -> (usize, usize) {
        let taken = (self.items.len(), self.bytes);
        self.items.clear();
        self.bytes = 0;
        taken
    }
}

/// The lane a held message waits in. A destination's link has a lane for its control messages
/// beside the lanes of its data (upstream's transport has a queue for each priority), and a
/// control message that waited behind a data message the link has no room for would wait for a
/// lane that is not its own: head-of-line blocking, which the lanes exist to avoid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lane {
    Data,
    Control,
}

impl Lane {
    /// The lane a message leaves on: a link-state message is control, everything else the router
    /// holds is data.
    fn of(msg: &NetworkMessage) -> Self {
        match msg {
            NetworkMessage::Oam(_) => Self::Control,
            _ => Self::Data,
        }
    }

    /// How a message the lane holds, or is to hold where the link has no room, is offered.
    fn offer(self) -> Offer {
        match self {
            Self::Data => Offer::DataAgain,
            Self::Control => Offer::ControlAgain,
        }
    }

    /// The lane's place in a destination's per-lane state (`FaceMark::chain_goes`).
    fn index(self) -> usize {
        match self {
            Self::Data => 0,
            Self::Control => 1,
        }
    }
}

/// Whether what is sent to `face` in `lane` goes behind what the face holds there, or behind a
/// chain being sent to it there, whatever room its link has now: a message that went past its
/// predecessors would put one source's messages out of order. The lane is read without its lock
/// ([`LaneQueue::holds_nothing`]): every message to every destination asks this.
fn behind_held<F: FaceIo, L: RouterEngine>(face: &FaceRuntime<F, L>, lane: Lane) -> bool {
    !face.held.lane(lane).holds_nothing() || face.marks.chain_goes(lane.index())
}

/// One lane of a destination: its queue, and how many messages the queue holds, readable without
/// the lock.
struct LaneQueue<L: RouterLocks> {
    queue: L::Lock<EgressQueue>,
    /// The queue's length, stored each time the queue is let go ([`LaneGuard`]).
    len: AtomicUsize,
}

impl<L: RouterLocks> Default for LaneQueue<L> {
    fn default() -> Self {
        Self {
            queue: L::mutex(EgressQueue::default()),
            len: AtomicUsize::new(0),
        }
    }
}

impl<L: RouterLocks> LaneQueue<L> {
    /// The queue, held until the result is dropped.
    fn guard(&self) -> LaneGuard<'_, L> {
        LaneGuard {
            queue: L::guard(&self.queue),
            len: &self.len,
        }
    }

    /// Whether the lane holds nothing, read without the lock. A moment old, as a reading under the
    /// lock is once the lock is let go, which is when a sender acts on it: a message held by
    /// another face's thread after this reading is one the sender would have raced under the lock
    /// as well.
    fn holds_nothing(&self) -> bool {
        self.len.load(Ordering::Acquire) == 0
    }
}

/// [`LaneQueue`] held: the queue, and its length stored again when it is let go.
struct LaneGuard<'a, L: RouterLocks> {
    queue: L::Guard<'a, EgressQueue>,
    len: &'a AtomicUsize,
}

impl<L: RouterLocks> std::ops::Deref for LaneGuard<'_, L> {
    type Target = EgressQueue;

    fn deref(&self) -> &EgressQueue {
        &self.queue
    }
}

impl<L: RouterLocks> std::ops::DerefMut for LaneGuard<'_, L> {
    fn deref_mut(&mut self) -> &mut EgressQueue {
        &mut self.queue
    }
}

impl<L: RouterLocks> Drop for LaneGuard<'_, L> {
    fn drop(&mut self) {
        self.len.store(self.queue.len(), Ordering::Release);
    }
}

/// What a destination face holds, a queue for each [`Lane`].
pub(super) struct Queues<L: RouterLocks> {
    data: LaneQueue<L>,
    control: LaneQueue<L>,
    /// What the destination's link is handed to tell of room: the room marked on the face
    /// (`FaceMark::tell_room`), which the next message routed to it takes
    /// ([`OnTables::offered_room`]), and the loop woken. Made at the destination's first hold, the
    /// first time the loop's wake is at hand.
    room_waker: std::sync::OnceLock<Arc<dyn Fn() + Send + Sync>>,
}

impl<L: RouterLocks> Default for Queues<L> {
    fn default() -> Self {
        Self {
            data: LaneQueue::default(),
            control: LaneQueue::default(),
            room_waker: std::sync::OnceLock::new(),
        }
    }
}

impl<L: RouterLocks> Queues<L> {
    fn lane(&self, lane: Lane) -> &LaneQueue<L> {
        match lane {
            Lane::Data => &self.data,
            Lane::Control => &self.control,
        }
    }
}

/// The forwarder's flow-control state: which faces are gated on which destinations, and what is
/// held. (The face being routed from is not here: it is a property of the thread that routes it,
/// see [`Credit::source`].)
///
/// It is shared between the threads that drive the router's faces (`docs/router-task-per-face.md`,
/// phase 3), so each field is a lock or an atomic of its own. The locks are taken in ONE order, and
/// no thread holds one while it waits for another that comes before it:
///
/// 1. a destination's queues (`FaceRuntime::held`), the outermost; a pass that needs both of
///    one destination's takes the data queue first and the control queue second;
/// 2. [`holding`](Self::holding), a leaf under a queue;
/// 3. [`gated`](Self::gated), which no thread holds while it takes a queue: a pass that has to read
///    the queues reads them first and takes `gated` after;
/// 4. [`held_copy`](Self::held_copy), a leaf, taken under a queue only to be let go of;
/// 5. [`unsent`](Self::unsent), a leaf, emptied with no other held: letting go of what it held sends,
///    and so takes a queue.
///
/// The counts are gauges and counters (`Relaxed`, see [`crate::counter`]): they are read for the
/// capacity report and for a gate that every message that finds a budget reached asserts again, so a
/// reading a moment old costs one message.
pub(super) struct Credit<L: RouterEngine> {
    /// For each gated face, what it is gated on: the destinations it fed that are at their
    /// budget, and the pool when the router is at its.
    gated: GatedFaces<L>,
    /// The faces that hold at least one message, so that a pass over them does not visit the
    /// faces that hold none (a router holds thousands).
    holding: L::Lock<HashSet<FaceRowRef>>,
    /// Room for the faces of one pass over [`holding`](Self::holding), kept from pass to pass: a
    /// full destination has one at every message, which would take a block each. A leaf.
    pass: L::Lock<Vec<FaceRowRef>>,
    /// Messages held now, over every destination.
    held: Gauge,
    /// What they cost together, in bytes: the pool the router's budget is spent from.
    held_bytes: Gauge,
    /// Where faces are gated.
    budget: EgressBudget,
    /// Messages that were held and then sent.
    released: Counter,
    /// Messages held at a destination that was closed for not taking them in time, or that went
    /// away.
    abandoned: Counter,
    /// Destinations closed for not taking a held message within `wait_before_close`.
    closed: Counter,
    /// The counted copy of the bytes of the last fan-out a face held the Put of, under that
    /// fan-out's number, and the payload bytes it is counted at ([`OnTables::held_share`]): kept
    /// for the faces of the fan-out held after the first, and let go of once nothing is held.
    held_copy: L::Lock<Option<(u64, Arc<EncodedPush>, usize)>>,
    /// The branches whose requests a chain's send off the router's threads lost
    /// ([`FaceRouter::send_chain_off_thread`]), for the next pass to let go of: that thread holds
    /// nothing of the tables. Under a host lock, as an engine's own need not be one threads share.
    unsent: Arc<Mutex<Vec<LostBranch>>>,
    /// Told, with a stored permit, when a link the router holds messages for has room, so that
    /// the loop sends them then and not at its next tick ([`RouterInbound::wake_signal`](crate::router_inbound::RouterInbound::wake_signal)).
    loop_wake: Arc<L::Wake>,
    /// What a link calls when it makes room, set on a destination while it holds messages and
    /// cleared when it holds none: it wakes the loop, which offers what is held the room and
    /// releases the faces whose destinations drained ([`OnTables::release_gates`]). A gated face
    /// is not woken here: it is woken once, by the pass that releases it, and only then.
    /// Runs on the link's writer thread, so it does no more than wake a task.
    room_waker: Arc<dyn Fn() + Send + Sync>,
    /// A test's stand-in for another face's thread, run once in the window between a hold letting
    /// its queue go and the gate it asserts ([`OnTables::hold_and_recheck`]): a single thread
    /// cannot otherwise put a drain there.
    #[cfg(test)]
    between_hold_and_gate: BetweenHoldAndGate<L>,
}

/// What [`Credit::between_hold_and_gate`] holds: the router it is handed is the one that holds
/// the credit, as `Any` because the credit names no face type.
#[cfg(test)]
type BetweenHoldAndGate<L> =
    <L as wz_session_core::plane_lock::LockFamily>::Lock<Option<RunBetween>>;

/// What runs once between a hold and its gate, handed the router as `Any`.
#[cfg(test)]
type RunBetween = Box<dyn FnOnce(&dyn std::any::Any) + Send>;

/// [`RunBetween`] as a test writes it, handed the router by its type.
#[cfg(test)]
type RunBetweenOn<F, L, C> = Box<dyn FnOnce(&FaceRouter<F, L, C>) + Send>;

impl<L: RouterEngine> Default for Credit<L> {
    fn default() -> Self {
        let loop_wake = Arc::new(L::wake_new());
        let room_waker: Arc<dyn Fn() + Send + Sync> = {
            let loop_wake = Arc::clone(&loop_wake);
            Arc::new(move || L::wake(&loop_wake))
        };
        Self {
            gated: GatedFaces::default(),
            holding: L::mutex(HashSet::new()),
            pass: L::mutex(Vec::new()),
            held: Gauge::new(),
            held_bytes: Gauge::new(),
            budget: EgressBudget::default(),
            released: Counter::new(),
            abandoned: Counter::new(),
            closed: Counter::new(),
            held_copy: L::mutex(None),
            unsent: Arc::new(Mutex::new(Vec::new())),
            loop_wake,
            room_waker,
            #[cfg(test)]
            between_hold_and_gate: L::mutex(None),
        }
    }
}

impl<L: RouterEngine> Credit<L> {
    /// The faces that hold messages now, in the room kept for it. A pass that finds another at it
    /// takes room of its own.
    fn faces_holding(&self) -> Vec<FaceRowRef> {
        let mut pass = L::with(&self.pass, std::mem::take);
        pass.clear();
        L::with(&self.holding, |holding| {
            pass.extend(holding.iter().copied())
        });
        pass
    }

    /// Keep the room of a pass that ended for the next, the larger where there are two.
    fn keep_room(&self, mut pass: Vec<FaceRowRef>) {
        L::with(&self.pass, |kept| {
            if kept.capacity() < pass.capacity() {
                std::mem::swap(kept, &mut pass);
            }
        });
    }
}

thread_local! {
    /// The face whose inbound frame this thread is routing, and the credit stage it is routing
    /// for. A `forward` is a synchronous call that runs to its end on the thread that made it, so
    /// the face it routes is a property of that call and of nothing else that runs at the same
    /// time on another thread: a field of the shared [`Credit`] would be overwritten by the
    /// frame another face's task is routing, and would gate the wrong face.
    ///
    /// Passed as an argument it would have to be threaded through every send of the router (some
    /// thirty call sites, several of them inside closures that fan out), for a value that is
    /// fixed for the whole call. The credit stage's address is kept with it so that a thread that
    /// is routing for one router and, from inside it, sends through another, does not gate by the
    /// first router's face in the second.
    static ROUTING: Cell<Option<(usize, FaceId)>> = const { Cell::new(None) };
}

/// Ends the routing of a source face's frame when it drops, on every way out of `forward`, and
/// puts back what was being routed before it.
pub(super) struct Routing {
    previous: Option<(usize, FaceId)>,
}

impl Drop for Routing {
    fn drop(&mut self) {
        ROUTING.with(|routing| routing.set(self.previous));
    }
}

impl<L: RouterEngine> Credit<L> {
    /// The frame of face `id` is being routed, on this thread, until the guard drops.
    pub(super) fn routing_from(&self, id: FaceId) -> Routing {
        let previous = ROUTING.with(|routing| routing.replace(Some((self.identity(), id))));
        Routing { previous }
    }

    /// The face whose frame this thread is routing for this credit stage: `None` outside a
    /// `forward`, and for a message with no face behind it.
    pub(super) fn source(&self) -> Option<FaceId> {
        match ROUTING.with(Cell::get) {
            Some((credit, face)) if credit == self.identity() => Some(face),
            _ => None,
        }
    }

    /// What tells this credit stage from another: its address, which does not change while it is
    /// held in an `Arc`.
    fn identity(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }
}

/// A read-only handle on what the router holds back (see [`FaceRouter::egress_view`]).
#[derive(Clone)]
pub struct EgressView<L: RouterEngine>(Arc<Credit<L>>);

impl<L: RouterEngine> EgressView<L> {
    /// What the router holds back now, as the capacity report carries it.
    pub fn counts(&self) -> wz_session_core::capacity::EgressCounts {
        let credit = &*self.0;
        let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        wz_session_core::capacity::EgressCounts {
            held: credit.held.get(),
            held_bytes: credit.held_bytes.get(),
            pool_bytes: credit.budget.pool_bytes,
            released: count(credit.released.get()),
            abandoned: count(credit.abandoned.get()),
            destinations_closed: count(credit.closed.get()),
            gated_faces: credit.gated.guard().len(),
        }
    }
}

/// What the credited send of one message did.
pub(super) enum Credited {
    /// It left now.
    Sent,
    /// It is held, in order, and will leave when the destination has room.
    Held,
    /// It will not leave: the send failed for a reason sending again does not change, the link's
    /// where one was asked.
    Refused(Option<SendWireError>),
}

impl<F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> FaceRouter<F, L, C> {
    /// The lane a message is held in when it goes through the credit stage, or `None` when it
    /// keeps its send:
    ///
    /// - data: a reliable `Push` whose congestion control may not drop it, sent on behalf of a
    ///   face that can be gated, and not carrying shared memory;
    /// - control: a reliable link-state message, whoever it is sent for. Nobody can be told to
    ///   slow down for it (the router makes it, from a change of its own tables, on the loop that
    ///   serves every face), so the wait that would have stopped that loop is the whole of what
    ///   holding spares;
    /// - data, too: a reliable declaration, interest or final of a query that may not be dropped,
    ///   whoever it is sent for (`docs/router-task-per-face.md`, phase 5a). It is held behind the
    ///   data the destination holds, in the one queue, so that it does not reach the peer before a
    ///   message that came first, and so that the face's thread that routes it does not park for
    ///   room. Like a link-state message, it is mostly made by the router from a change of its
    ///   tables, and what bounds it is the age of the destination's oldest message;
    /// - data, a request and a response that may not be dropped, on the terms of a Push (phase 5b,
    ///   [`Self::held_request`], [`Self::held_response`]).
    pub(super) fn held_lane(&self, msg: &NetworkMessage, reliable: bool) -> Option<Lane> {
        if !reliable {
            return None;
        }
        let push = match msg {
            NetworkMessage::Oam(_) => return Some(Lane::Control),
            NetworkMessage::Push(push) => push,
            NetworkMessage::Declare(declare) => {
                return Self::held_unless_droppable(
                    wz_session_core::declare_ext_qos::read_declare_qos(
                        declare,
                        self.declare_form(),
                    ),
                )
            }
            NetworkMessage::Interest(interest) => {
                return Self::held_unless_droppable(
                    wz_session_core::declare_ext_qos::read_interest_qos(interest),
                )
            }
            #[cfg(feature = "codec-response-final")]
            NetworkMessage::ResponseFinal(response_final) => {
                return Self::held_unless_droppable(
                    wz_session_core::declare_ext_qos::read_response_final_qos(response_final),
                )
            }
            NetworkMessage::Request(request) => return self.held_request(request),
            NetworkMessage::Response(response) => return self.held_response(response),
            _ => return None,
        };
        self.held_push_lane(push)
    }

    /// [`Self::held_lane`] of a reliable Push: sent on behalf of a face that can be gated, its QoS
    /// not one that drops it, and its payload not a buffer of shared memory.
    pub(super) fn held_push_lane(&self, push: &wz_session_core::wire::PushOwned) -> Option<Lane> {
        self.credit.source()?;
        #[cfg(feature = "transport-shm")]
        if let wz_session_core::wire::PushOwnedVariant::CodecZenohMsgPut(put) = &push.body {
            if !wz_session_core::put_payload::shm_descriptors(put).is_empty() {
                return None;
            }
        }
        Self::held_unless_droppable(wz_session_core::declare_ext_qos::read_push_qos(push))
    }

    /// [`Self::held_push_lane`] of the carrier of a fan-out, by what the carrier read off the Put:
    /// its QoS, and whether its payload may name shared memory.
    #[cfg(not(feature = "pubsub-ts-stack"))]
    pub(super) fn held_relay_lane(
        &self,
        relay: &wz_session_core::encoded_push::RelayPush<'_>,
    ) -> Option<Lane> {
        self.credit.source()?;
        #[cfg(feature = "transport-shm")]
        if relay.carries_shared_memory() {
            return None;
        }
        Self::held_unless_droppable(relay.qos())
    }

    /// The data lane for a message whose QoS may not drop it; `None` for one it may, and for a
    /// block-first one where its destination's link keeps it for its room
    /// ([`wz_session_core::session_actions::KEEPS_FIRSTS`]): its send leaves the face that is read
    /// going on, as upstream's leaves the task that receives it.
    fn held_unless_droppable(qos: wz_session_core::sample::QosLevel) -> Option<Lane> {
        let keeps_its_send = match qos.congestion() {
            CongestionControl::Drop => true,
            CongestionControl::BlockFirst => wz_session_core::session_actions::KEEPS_FIRSTS,
            CongestionControl::Block => false,
        };
        (!keeps_its_send).then_some(Lane::Data)
    }

    /// A request is held as a Push is (phase 5b): routed on behalf of a face that can be gated,
    /// its QoS not one that drops it, and its value not a buffer of shared memory, which the relay
    /// maps for the destination in a way a later send cannot undo and retry.
    fn held_request(&self, request: &wz_session_core::wire::RequestOwned) -> Option<Lane> {
        self.credit.source()?;
        #[cfg(feature = "transport-shm")]
        if let wz_session_core::wire::RequestOwnedVariant::CodecZenohQuery(query) = &request.body {
            if !wz_session_core::request_build::query_value_shm_descriptors(query).is_empty() {
                return None;
            }
        }
        Self::held_unless_droppable(wz_session_core::declare_ext_qos::read_request_qos(request))
    }

    /// A response is held as a request is (phase 5b), on behalf of the face of the queryable that
    /// answered, and not when its payload is a buffer of shared memory.
    fn held_response(&self, response: &wz_session_core::wire::ResponseOwned) -> Option<Lane> {
        self.credit.source()?;
        #[cfg(feature = "transport-shm")]
        if !wz_session_core::response_build::response_shm_descriptors(response).is_empty() {
            return None;
        }
        Self::held_unless_droppable(wz_session_core::declare_ext_qos::read_response_qos(
            response,
        ))
    }
}

impl<
        T: std::ops::Deref<Target = Tables<F, L>>,
        F: FaceIo,
        L: RouterEngine,
        C: TablesHold<Tables<F, L>>,
    > OnTables<'_, T, F, L, C>
{
    /// The bytes of `carrier`'s fan-out, `encoded`, as a destination that holds its Put shares
    /// them: one counted copy for every face of the fan-out that holds it, made for the first, and
    /// the payload bytes the Put is counted at ([`wz_session_core::encoded_push::RelayPush::payload_len`]). The copy is kept with
    /// the credit under the fan-out's number ([`SharedCarrier::held_id`]) and not on the carrier,
    /// so a fan-out no face holds carries and drops nothing for it; one is kept, the last fan-out's,
    /// since a fan-out holds its faces one after another.
    fn held_share(
        &self,
        carrier: &SharedCarrier<'_>,
        encoded: &EncodedPush,
    ) -> (Arc<EncodedPush>, usize) {
        let id = carrier.held_id();
        L::with(&self.credit.held_copy, |kept| {
            if let Some((kept_id, bytes, payload)) = kept.as_ref() {
                if *kept_id == id {
                    return (Arc::clone(bytes), *payload);
                }
            }
            let bytes = Arc::new(encoded.clone());
            let payload = carrier.relay().payload_len();
            *kept = Some((id, Arc::clone(&bytes), payload));
            (bytes, payload)
        })
    }

    /// Send `msg` to destination `dest` without waiting, or hold it for when there is room.
    pub(super) fn credited_send(
        &self,
        dest: FaceId,
        face: &FaceRuntime<F, L>,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Credited {
        if behind_held(face, Lane::of(&msg)) && !self.offered_room(dest, face, Lane::of(&msg)) {
            self.hold_and_recheck(
                dest,
                face,
                HeldBody::Message(msg),
                reliable,
                express,
                priority,
            );
            return Credited::Held;
        }
        match face.actions.try_send_network_message_qos(
            &msg,
            reliable,
            express,
            priority,
            Lane::of(&msg).offer(),
        ) {
            Ok(()) => Credited::Sent,
            Err(Unsent::NoRoom) => {
                self.hold_and_recheck(
                    dest,
                    face,
                    HeldBody::Message(msg),
                    reliable,
                    express,
                    priority,
                );
                Credited::Held
            }
            // A chain of fragments cannot be sent without waiting for room between its
            // fragments: it is sent off the router's threads, and what follows it to this
            // destination in its lane is held behind it until it has gone.
            Err(Unsent::Chain) => {
                self.send_chain_off_thread(dest, face, msg, reliable, express, priority);
                Credited::Sent
            }
            Err(Unsent::Failed(why)) => Credited::Refused(Some(why)),
        }
    }

    /// [`Self::credited_send`] of the carrier of a fan-out, sent as the bytes it was encoded to
    /// once for every face (`encoded`), under its key named as the face is sent keys
    /// ([`SharedCarrier::spliced_to`]): a face with no room holds a share of those bytes
    /// ([`HeldShare`]), and the message is made of the carrier only when it is sent as a chain with
    /// a wait, carries shared memory, which the shared bytes cannot, or the face names keys by a
    /// dictionary no head was made for. A carrier whose message cannot be made is refused.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn credited_send_shared(
        &self,
        dest: FaceId,
        face: &FaceRuntime<F, L>,
        carrier: &SharedCarrier<'_>,
        encoded: &EncodedPush,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Credited {
        // A message of the face's own is named as the face is sent keys, as the shared bytes are.
        let message = || {
            carrier
                .message(|| self.client_carrier_copies.bump())
                .map(|message| {
                    let mut msg = message.into_message();
                    face.name_keys(&mut msg);
                    msg
                })
        };
        let spliced = carrier.spliced_to(encoded, face, || self.note_named_head());
        if behind_held(face, Lane::Data) && !self.offered_room(dest, face, Lane::Data) {
            let body = match spliced {
                Some(spliced) => {
                    HeldBody::Shared(HeldShare::of(self.held_share(carrier, encoded), spliced))
                }
                None => {
                    let Some(msg) = message() else {
                        return Credited::Refused(None);
                    };
                    HeldBody::Message(msg)
                }
            };
            self.hold_and_recheck(dest, face, body, reliable, express, priority);
            return Credited::Held;
        }
        let Some(spliced) = spliced else {
            let Some(msg) = message() else {
                return Credited::Refused(None);
            };
            return self.credited_send(dest, face, msg, reliable, express, priority);
        };
        let unsent = match face.actions.try_send_encoded_push_qos(
            spliced,
            reliable,
            express,
            priority,
            Lane::Data.offer(),
        ) {
            Ok(()) => return Credited::Sent,
            Err(unsent) => unsent,
        };
        match unsent {
            // Held as the bytes every face of the fan-out shares, not as a message of its own.
            UnsentShared::NoRoom => {
                let share = HeldShare::of(self.held_share(carrier, encoded), spliced);
                self.hold_and_recheck(
                    dest,
                    face,
                    HeldBody::Shared(share),
                    reliable,
                    express,
                    priority,
                );
                Credited::Held
            }
            UnsentShared::Chain | UnsentShared::Unshareable => {
                let Some(msg) = message() else {
                    return Credited::Refused(None);
                };
                self.credited_send(dest, face, msg, reliable, express, priority)
            }
            UnsentShared::Failed(why) => Credited::Refused(Some(why)),
        }
    }

    /// The carrier of a fan-out sent to `face` as the bytes it was encoded to once for every face,
    /// for a Put no lane holds (one its QoS lets the router drop), when the link takes it at once.
    /// `None` where it does not (no room this instant, which a send that may drop the Put still
    /// asks for as its message would, a chain of fragments, a payload of shared memory, a face
    /// that names keys by a dictionary the carrier made no head for): the face is then sent a
    /// message of its own.
    pub(super) fn unheld_send_shared(
        &self,
        face: &FaceRuntime<F, L>,
        carrier: &SharedCarrier<'_>,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Option<bool> {
        let encoded = carrier.encoded(|| self.client_carrier_encodes.bump());
        let spliced = carrier.spliced_to(encoded, face, || self.note_named_head())?;
        match face.actions.try_send_encoded_push_qos(
            spliced,
            reliable,
            express,
            priority,
            Offer::Once,
        ) {
            Ok(()) => Some(true),
            Err(UnsentShared::Failed(_)) => Some(false),
            Err(_) => None,
        }
    }

    /// A head of a fan-out's key named by the dictionary was made: counted in test builds only.
    fn note_named_head(&self) {
        #[cfg(all(test, feature = "shared-key-ids"))]
        self.named_heads.bump();
    }

    /// [`FaceRouter::hold`], and a gate it asserted read against the destination again.
    ///
    /// A gate is asserted from what the queue held when it was let go, and with a task per face
    /// another face's thread may drain that queue in between: its pass releases the gates it
    /// finds, and this one was not there yet. Nothing would release it afterwards, because a
    /// router that holds nothing skips its passes, and the face would wait for ever. So the face
    /// that asserted a gate reads the destinations once more after: either the draining pass came
    /// after the gate and released it, or this reading sees what it drained and releases it.
    fn hold_and_recheck(
        &self,
        dest: FaceId,
        face: &FaceRuntime<F, L>,
        body: HeldBody,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) {
        if self.hold(dest, face, body, reliable, express, priority) {
            self.release_gates();
        }
    }
}

impl<
        T: std::ops::Deref<Target = Tables<F, L>>,
        F: FaceIo,
        L: RouterEngine,
        C: TablesHold<Tables<F, L>>,
    > OnTables<'_, T, F, L, C>
{
    /// Send `list`, the node's links, to destination `dest` behind the data it was sent and the data
    /// held for it, where a link-state message goes past what is held: `dest` routes what it reads
    /// after the list otherwise than what it reads before it.
    pub(super) fn send_links_behind_data(&self, dest: FaceId, list: NetworkMessage) {
        let state = self.tables.faces.get(&dest);
        match state.map(|state| state.runtime) {
            Some(face) if behind_held(face, Lane::Data) => {
                self.hold_and_recheck(
                    dest,
                    face,
                    HeldBody::LinksBehindData(list),
                    true,
                    false,
                    Priority::DEFAULT,
                );
            }
            _ => self.send_one_to_face(dest, list),
        }
    }
}

impl<F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> FaceRouter<F, L, C> {
    /// Send a chain of fragments to the destination whose runtime is `runtime` off the router's
    /// threads.
    ///
    /// A chain needs room for each of its fragments in turn, so its send waits between them, up
    /// to the message's `wait_before_close` for one that may not be dropped. Made where it was
    /// routed, that wait held the routing tables (a face's frame, a pass of the held messages) or
    /// the loop that serves every face (the tick), and a destination that did not read stopped the
    /// router: every writer of the tables waited for the read, and every reader that queues
    /// behind a waiting writer with it. So the send is made on a blocking thread of the runtime
    /// (a thread of its own where there is no runtime) that holds nothing of the router's, and the
    /// destination's lane is marked meanwhile: what is routed to it there is held behind the
    /// chain, and the mark is taken away and the loop woken to send what was held once the chain
    /// has gone. One chain at a time per destination and lane, so the threads are bounded by the
    /// faces.
    ///
    /// The branch of a request the link did not take there goes with the pass that wake makes
    /// ([`Self::let_go_of_lost_chains`]).
    pub(super) fn send_chain_off_thread(
        &self,
        dest: FaceId,
        runtime: &FaceRuntime<F, L>,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) {
        /// Takes the mark away and wakes the loop however the send ends, including a send that
        /// never starts because its thread could not.
        struct Gone<W> {
            marks: FaceMark<W>,
            lane: usize,
            wake: Arc<dyn Fn() + Send + Sync>,
            lost: Arc<Mutex<Vec<LostBranch>>>,
            /// The branch of the request the chain is, until the link took it.
            unsent: Option<LostBranch>,
        }
        impl<W> Drop for Gone<W> {
            fn drop(&mut self) {
                if let Some(branch) = self.unsent {
                    self.lost.lock().push(branch);
                }
                self.marks.set_chain(self.lane, false);
                (self.wake)();
            }
        }
        let lane = Lane::of(&msg).index();
        runtime.marks.set_chain(lane, true);
        let gone = Gone {
            marks: runtime.marks.clone(),
            lane,
            wake: Arc::clone(&self.credit.room_waker),
            lost: Arc::clone(&self.credit.unsent),
            unsent: Branch::of(dest, &msg).map(|branch| (branch, true)),
        };
        let actions = runtime.actions.clone();
        let own_zid = self.own_zid;
        let kind = super::kind_label(&msg);
        let clock = Arc::clone(&self.clock);
        let send = move || {
            let mut gone = gone;
            let began = clock();
            let sent = actions.send_network_message_qos(msg, reliable, express, priority);
            let why = sent.err();
            gone.unsent = gone
                .unsent
                .filter(|_| why.is_some())
                .map(|(branch, _)| (branch, Branch::lost_for(why)));
            let sent = why.is_none();
            let took = super::between(began, clock());
            if took >= super::SLOW_TABLES_WAIT || !sent {
                wz_session_core::diag_debug!(
                    "router: node={own_zid} a {kind} chain waited {took:?} for room on its \
                     destination's link, off the router's threads, and was {}",
                    if sent { "sent" } else { "refused" }
                );
            }
        };
        if let Err(e) = L::offload(send) {
            wz_session_core::diag_warn!(
                "router: node={own_zid} could not start the send of a {kind} chain off the \
                 router's threads ({e}); it is dropped"
            );
        }
    }

    /// Hold `body` for `dest`, and gate the face being routed when that fills a budget. Whether a
    /// gate was asserted that was not there before, which the caller must check against the
    /// destination again ([`OnTables::credited_send`]).
    fn hold(
        &self,
        dest: FaceId,
        face: &FaceRuntime<F, L>,
        body: HeldBody,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> bool {
        let cost = body.cost();
        let lane = body.lane();
        let (destination_bytes, pool_bytes) = {
            let mut queue = face.held.lane(lane).guard();
            let first = queue.is_empty();
            // Counted before the message can be taken out by a pass that drains this queue, which
            // cannot start until the queue is let go: a gauge is never subtracted from before the
            // addition it undoes.
            let pool_bytes = self.credit.held_bytes.add(cost);
            self.credit.held.add(1);
            queue.push_back(Held {
                body,
                reliable,
                express,
                priority,
                since: (self.clock)(),
                cost,
            });
            if first {
                wz_session_core::diag_debug!(
                    "router: node={} destination={} peer={} holds its first {lane:?} message \
                     ({cost} bytes): its link has no room",
                    self.own_zid,
                    dest.0,
                    peer_label(face.peer_zid)
                );
                // The link tells the router when it has room, for as long as it holds something.
                // Room may have been made between the probe that found none and this call, which
                // the link cannot have told it of, so the loop is woken once to look.
                // What the link told before this hold is of a room already used.
                let _ = face.marks.take_room();
                let waker = face.held.room_waker.get_or_init(|| {
                    let marks = face.marks.clone();
                    let wake = Arc::clone(&self.credit.room_waker);
                    Arc::new(move || {
                        marks.tell_room();
                        wake();
                    })
                });
                face.actions.watch_link_room(Some(Arc::clone(waker)));
                L::wake(&self.credit.loop_wake);
            }
            L::with(&self.credit.holding, |holding| holding.insert(face.place()));
            (queue.bytes(), pool_bytes)
        };
        // A control message gates no face. What it holds back is topology, which every face
        // needs to keep flowing, and two routers that each stopped reading the other because
        // the other's control lane was full would wait on each other for ever; a
        // destination whose peer takes nothing is closed (see [`Self::sweep_egress`]), which is
        // what bounds it.
        if lane == Lane::Control {
            return false;
        }
        // The face whose message this is waits on what is full, so that what it had already read
        // is all the router holds past a budget for it. A face is not gated on itself.
        let Some(source) = self.credit.source() else {
            return false;
        };
        #[cfg(test)]
        {
            let between = L::with(&self.credit.between_hold_and_gate, Option::take);
            if let Some(between) = between {
                between(self);
            }
        }
        // After the queue is let go: `gated` is never held while a queue is taken (see
        // [`Credit`]), and what the queue held a moment ago is what the gate is asserted from.
        let budget = self.credit.budget;
        let mut gated = self.credit.gated.guard();
        let mut asserted = false;
        if source != dest
            && destination_bytes >= budget.per_destination_bytes
            && gated
                .entry(source)
                .or_default()
                .insert(GateOn::Destination(face.place()))
        {
            asserted = true;
            wz_session_core::diag_debug!(
                "router: node={} face={} is not read until destination={} drains: it holds \
                 {destination_bytes} of {} bytes",
                self.own_zid,
                source.0,
                dest.0,
                budget.per_destination_bytes
            );
        }
        if pool_bytes >= budget.pool_bytes && gated.entry(source).or_default().insert(GateOn::Pool)
        {
            asserted = true;
            wz_session_core::diag_warn!(
                "router: node={} face={} is not read: the messages held for all destinations \
                 reached {pool_bytes} of {} bytes",
                self.own_zid,
                source.0,
                budget.pool_bytes
            );
        }
        asserted
    }
}

impl<
        T: std::ops::Deref<Target = Tables<F, L>>,
        F: FaceIo,
        L: RouterEngine,
        C: TablesHold<Tables<F, L>>,
    > OnTables<'_, T, F, L, C>
{
    /// Offer every destination that holds messages the room it may have now, in order, and
    /// release the faces whose destinations have drained.
    pub(super) fn drain_egress(&self) {
        self.let_go_of_lost_chains();
        if self.credit.held.get() == 0 {
            return;
        }
        let holding = self.credit.faces_holding();
        let faces = &self.tables.faces;
        let mut lessened = false;
        for &place in &holding {
            let id = place.id;
            let Some(state) = faces.at(place) else {
                L::with(&self.credit.holding, |holding| holding.remove(&id));
                continue;
            };
            lessened |= self.drain_destination(id, state.runtime);
        }
        self.credit.keep_room(holding);
        // Only a pass after which a destination holds less can have brought it under its
        // threshold.
        if lessened {
            self.release_gates();
        }
    }

    /// Whether `face` holds nothing in `lane` once what it holds was offered the room its link
    /// told of since it began holding. A message routed to a destination that holds others goes
    /// behind them only while the link has had no room: a link that was busy for a moment (a
    /// writer of its session that held the face's place) then costs the messages routed in that
    /// moment, where waiting for the loop's pass would hold every message the face being routed
    /// carries until its frame ends, and gate it.
    fn offered_room(&self, dest: FaceId, face: &FaceRuntime<F, L>, lane: Lane) -> bool {
        if !face.marks.take_room() {
            return false;
        }
        if self.drain_destination(dest, face) {
            self.release_gates();
        }
        !behind_held(face, lane)
    }

    /// Offer what destination `id` holds the room its link has now, and stop watching the link
    /// once it holds nothing. Whether it holds less than before: a message left or was dropped.
    fn drain_destination(&self, id: FaceId, face: &FaceRuntime<F, L>) -> bool {
        // Both lanes, data first (see [`Credit`]), and both taken until the face is let go of
        // below: a message held for it between a check of one lane and a check of the other
        // would otherwise find the face gone from `holding` and never be offered room.
        let mut data = face.held.data.guard();
        let mut control = face.held.control.guard();
        let mut unsent = Vec::new();
        let mut lessened = self.drain_queue(id, face, Lane::Data, &mut data, &mut unsent);
        lessened |= self.drain_queue(id, face, Lane::Control, &mut control, &mut unsent);
        if data.is_empty() && control.is_empty() {
            wz_session_core::diag_debug!(
                "router: node={} destination={} peer={} drained: its link has room again",
                self.own_zid,
                id.0,
                peer_label(face.peer_zid)
            );
            let none_held = L::with(&self.credit.holding, |holding| {
                holding.remove(&id);
                holding.is_empty()
            });
            if none_held {
                L::with(&self.credit.held_copy, |kept| *kept = None);
            }
            // Nothing held, so nothing to be told: the writer stops paying for the call.
            face.actions.watch_link_room(None);
        }
        // What is told of these is sent, which may take another destination's queues.
        drop((data, control));
        self.let_go_of_each(unsent);
        lessened
    }

    /// Let go of each of `branches`, whose requests a link did not take, with no queue held.
    fn let_go_of_each(&self, branches: Vec<LostBranch>) {
        for (branch, tells) in branches {
            self.let_go_unsent(branch, tells);
        }
    }

    /// Let go of the branches whose requests were lost as chains sent off the router's threads.
    fn let_go_of_lost_chains(&self) {
        let lost = std::mem::take(&mut *self.credit.unsent.lock());
        self.let_go_of_each(lost);
    }

    /// Offer one lane of a destination the room it may have now, oldest first, until it has none.
    /// Whether the lane holds less than before: a message left, or its session refused it and it
    /// was dropped, the branch of a request put in `unsent`. A lane whose chain is still being sent
    /// is not offered anything: what it holds waits behind the chain, and the chain's end wakes the
    /// loop for it.
    fn drain_queue(
        &self,
        dest: FaceId,
        face: &FaceRuntime<F, L>,
        lane: Lane,
        queue: &mut EgressQueue,
        unsent: &mut Vec<LostBranch>,
    ) -> bool {
        let mut lessened = false;
        if face.marks.chain_goes(lane.index()) {
            return lessened;
        }
        while let Some(held) = queue.pop_front() {
            let Held {
                body,
                reliable,
                express,
                priority,
                since,
                cost,
            } = held;
            let (was_push, branch) = (body.is_push(), body.branch(dest));
            match self.offer(face, lane, body, reliable, express, priority) {
                Offered::Sent => {
                    self.credit.held.sub(1);
                    self.credit.held_bytes.sub(cost);
                    self.credit.released.bump();
                    self.note_sent(was_push);
                    lessened = true;
                }
                Offered::NoRoom(body) => {
                    queue.push_front(Held {
                        body,
                        reliable,
                        express,
                        priority,
                        since,
                        cost,
                    });
                    break;
                }
                // A message held behind others, and so not probed when it came, turns out to be
                // a chain. It is the head of its destination's queue: it is sent off the router's
                // threads, and the rest of the lane waits behind it, which keeps the order.
                Offered::Chain(msg) => {
                    self.credit.held.sub(1);
                    self.credit.held_bytes.sub(cost);
                    self.send_chain_off_thread(dest, face, msg, reliable, express, priority);
                    self.credit.released.bump();
                    self.note_sent(was_push);
                    lessened = true;
                    break;
                }
                Offered::Failed(e) => {
                    wz_session_core::diag_debug!(
                        "router: node={} destination peer={} dropped a held message its \
                         session could not send: {e:?}",
                        self.own_zid,
                        peer_label(face.peer_zid)
                    );
                    self.credit.held.sub(1);
                    self.credit.held_bytes.sub(cost);
                    self.credit.abandoned.bump();
                    unsent.extend(branch.map(|branch| (branch, Branch::lost_for(e))));
                    lessened = true;
                }
            }
        }
        lessened
    }

    /// Offer one entry held in `lane` the room its destination has now, without waiting. A share of a
    /// fan-out's bytes is framed from them, as the path where the link has room frames them, and
    /// is made a message of the destination's own only where its session cannot be sent the bytes
    /// (a chain of fragments, a payload of shared memory), as that path makes one.
    fn offer(
        &self,
        face: &FaceRuntime<F, L>,
        lane: Lane,
        body: HeldBody,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Offered {
        let msg = match body {
            HeldBody::Message(msg) | HeldBody::LinksBehindData(msg) => msg,
            HeldBody::Shared(share) => match face.actions.try_send_encoded_push_qos(
                share.spliced(),
                reliable,
                express,
                priority,
                lane.offer(),
            ) {
                Ok(()) => return Offered::Sent,
                Err(UnsentShared::NoRoom) => return Offered::NoRoom(HeldBody::Shared(share)),
                Err(UnsentShared::Failed(e)) => return Offered::Failed(Some(e)),
                Err(UnsentShared::Chain | UnsentShared::Unshareable) => match share.message(face) {
                    Some(msg) => msg,
                    None => return Offered::Failed(None),
                },
            },
        };
        let offer = lane.offer();
        match face
            .actions
            .try_send_network_message_qos(&msg, reliable, express, priority, offer)
        {
            Ok(()) => Offered::Sent,
            Err(Unsent::NoRoom) => Offered::NoRoom(HeldBody::Message(msg)),
            Err(Unsent::Chain) => Offered::Chain(msg),
            Err(Unsent::Failed(e)) => Offered::Failed(Some(e)),
        }
    }

    /// Close every destination that holds something and whose peer took nothing for its
    /// `wait_before_close` ([`FaceIo::peer_rested`]), as a send that waited that long would have, and
    /// drop what it held. A peer that takes a little at a time is waited for, however old what is held
    /// for it grows.
    pub(super) fn sweep_egress(&self) {
        if self.credit.held.get() == 0 {
            return;
        }
        let now = (self.clock)();
        let holding = self.credit.faces_holding();
        let faces = &self.tables.faces;
        let mut closed_any = false;
        let mut unsent = Vec::new();
        for &place in &holding {
            let id = place.id;
            let Some(state) = faces.at(place) else {
                continue;
            };
            let mut data = state.runtime.held.data.guard();
            let mut control = state.runtime.held.control.guard();
            let oldest = match (data.oldest(), control.oldest()) {
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => continue,
            };
            let actions = &state.runtime.actions;
            let rested = actions
                .peer_rested(now)
                .unwrap_or_else(|| super::between(oldest, now));
            if rested < actions.wait_before_close() {
                continue;
            }
            // A session that is kept past its expiry keeps the face, whose branches no one ends.
            let branches = data.branches(id).chain(control.branches(id));
            unsent.extend(branches.map(|branch| (branch, true)));
            let ((data_dropped, data_bytes), (control_dropped, control_bytes)) =
                (data.clear(), control.clear());
            let (dropped, bytes) = (data_dropped + control_dropped, data_bytes + control_bytes);
            wz_session_core::diag_warn!(
                "router: node={} closing destination={} peer={}: its link took none of {dropped} \
                 held message(s) ({bytes} bytes, {control_dropped} of them control) in {:?}, the \
                 limit being {:?}",
                self.own_zid,
                id.0,
                peer_label(state.runtime.peer_zid),
                rested,
                state.runtime.actions.wait_before_close()
            );
            self.credit.held.sub(dropped);
            self.credit.held_bytes.sub(bytes);
            self.credit.abandoned.add(dropped);
            self.credit.closed.bump();
            L::with(&self.credit.holding, |holding| holding.remove(&id));
            state.runtime.actions.watch_link_room(None);
            let _ = state.runtime.actions.settle_blocking_expiry();
            closed_any = true;
        }
        self.credit.keep_room(holding);
        self.let_go_of_each(unsent);
        if closed_any {
            self.release_gates();
        }
    }

    /// Release every gated face whose destinations are down to half their budget or gone, and,
    /// when the pool is down to half, the faces gated on it; and wake each face released, once.
    ///
    /// The wake is the face's own
    /// ([`FaceMark::gate`](crate::face_marks::FaceMark::gate)) and carries a
    /// permit, so a face whose drive has not started to wait yet finds it when it does. A face
    /// still gated is not woken: a notice that a destination it does not wait on drained, or that
    /// a link made room the loop has not offered yet, would only have it ask again and wait again.
    fn release_gates(&self) {
        let faces = &self.tables.faces;
        let budget = self.credit.budget;
        let pool_full = self.credit.held_bytes.get() > budget.pool_bytes / 2;
        // What each gating destination holds, read BEFORE `gated` is taken: a queue is never
        // taken under `gated` (see [`Credit`]). A destination gated after this read is not in the
        // answer and keeps its gate; one that filled after it is gated again by the next message
        // that finds its budget reached, so a gate released here on a reading that is a moment old
        // costs the frame its face had already read.
        let destinations: HashSet<FaceRowRef> = self
            .credit
            .gated
            .guard()
            .values()
            .flatten()
            .filter_map(|on| match on {
                GateOn::Destination(dest) => Some(*dest),
                GateOn::Pool => None,
            })
            .collect();
        let held: HashMap<FaceRowRef, Option<usize>> = destinations
            .into_iter()
            .map(|dest| {
                // The data lane only: a face is gated on what a destination holds of the
                // messages that come from faces, and control gates none.
                let bytes = faces
                    .at(dest)
                    .map(|state| state.runtime.held.data.guard().bytes());
                (dest, bytes)
            })
            .collect();
        let mut released = Vec::new();
        self.credit.gated.guard().retain(|face, on| {
            on.retain(|on| match on {
                GateOn::Destination(dest) => match held.get(dest) {
                    Some(bytes) => {
                        bytes.is_some_and(|bytes| bytes > budget.per_destination_bytes / 2)
                    }
                    None => true,
                },
                GateOn::Pool => pool_full,
            });
            if on.is_empty() {
                released.push(*face);
            }
            !on.is_empty()
        });
        self.wake_released(&released);
    }

    /// Wake each of `released`, faces whose last gate was just taken away.
    fn wake_released(&self, released: &[FaceId]) {
        for face in released {
            if let Some(state) = self.tables.faces.get(face) {
                L::wake(state.runtime.marks.gate());
            }
        }
    }

    /// The answer to [`RouterInbound::read_gate`](crate::router_inbound::RouterInbound::read_gate):
    /// whether face `id` must wait, and on what. It only reads: offering the destinations room is
    /// the loop's, once per notice from a link ([`RouterInbound::woken`](crate::router_inbound::RouterInbound::woken)) and once per tick, and
    /// the pass that releases a face wakes it. A face that drained them itself here, as every
    /// gated face did when one task drove them all, would repeat that pass once for each gated face
    /// on every notice, each under the queues' locks.
    pub(super) fn gate_of(&self, id: FaceId) -> Option<SourceGate<L::Wake>> {
        if self.credit.gated.none() || !self.credit.gated.guard().contains_key(&id) {
            return None;
        }
        let face = self.tables.faces.get(&id)?;
        Some(SourceGate::new(face.runtime.marks.clone()))
    }

    /// `face`, already taken out of the table, left: drop what it held, and release and wake
    /// the faces that waited on it and the ones the pool it gave back lets go.
    pub(super) fn forget_egress_and_release(&self, face: &FaceRuntime<F, L>) {
        self.forget_egress_of(face);
        self.release_gates();
    }
}

impl<F: FaceIo, L: RouterEngine, C: TablesHold<Tables<F, L>>> FaceRouter<F, L, C> {
    /// Run `between` once, in the window of the next hold of a face's data message, after its queue
    /// is let go and before its gate is asserted (see [`Credit::between_hold_and_gate`]).
    #[cfg(test)]
    pub(super) fn between_hold_and_gate(&self, between: RunBetweenOn<F, L, C>) {
        let between: RunBetween = Box::new(move |fwd: &dyn std::any::Any| {
            if let Some(fwd) = fwd.downcast_ref::<FaceRouter<F, L, C>>() {
                between(fwd);
            }
        });
        L::with(&self.credit.between_hold_and_gate, |slot| {
            *slot = Some(between);
        });
    }

    /// The signal a link's room raises on the loop ([`RouterInbound::wake_signal`](crate::router_inbound::RouterInbound::wake_signal)).
    pub(super) fn wake_signal_of(&self) -> Arc<L::Wake> {
        Arc::clone(&self.credit.loop_wake)
    }

    /// A face left: what it held is gone with it, and it waits on nothing. The faces that waited on
    /// it are released by the caller's next [`OnTables::release_gates`], which reads a destination
    /// no longer in the table as gone ([`OnTables::forget_egress_and_release`]).
    ///
    /// A drive that waits at the face's gate is woken here: the gate is its seat's, and one that
    /// waited on would take the wake meant for the face that comes to the seat next.
    fn forget_egress_of(&self, face: &FaceRuntime<F, L>) {
        let id = face.id;
        let (data_dropped, data_bytes) = face.held.data.guard().clear();
        let (control_dropped, control_bytes) = face.held.control.guard().clear();
        let (dropped, bytes) = (data_dropped + control_dropped, data_bytes + control_bytes);
        if dropped > 0 {
            wz_session_core::diag_warn!(
                "router: node={} destination={} peer={} left holding {dropped} message(s) \
                 ({bytes} bytes, {control_dropped} of them control): they are dropped with it",
                self.own_zid,
                id.0,
                peer_label(face.peer_zid)
            );
            self.credit.held.sub(dropped);
            self.credit.held_bytes.sub(bytes);
            self.credit.abandoned.add(dropped);
        }
        L::with(&self.credit.holding, |holding| holding.remove(&id));
        let was_gated = self.credit.gated.guard().remove(&id).is_some();
        if was_gated {
            L::wake(face.marks.gate());
        }
    }

    /// Where this router's faces are gated, in bytes held for a destination and in all
    /// ([`EgressBudget`]). Set before the router serves, as its other builders are.
    pub fn with_egress_budget(mut self, budget: EgressBudget) -> Self {
        // Before the router serves and so before any view of the credit was handed out.
        match Arc::get_mut(&mut self.credit) {
            Some(credit) => credit.budget = budget,
            None => wz_session_core::diag_warn!(
                "wz-runtime-tokio: the egress budget was set after a view of it was taken; \
                 it is kept as it was"
            ),
        }
        self
    }

    /// How many keep the counted copy the credit keeps of the last held fan-out's bytes: the credit
    /// and each held entry that shares it; `None` while it keeps none.
    #[cfg(test)]
    pub(super) fn egress_held_copy_keepers(&self) -> Option<usize> {
        L::with(&self.credit.held_copy, |kept| {
            kept.as_ref().map(|(_, bytes, _)| Arc::strong_count(bytes))
        })
    }

    /// What the held messages cost together, in bytes: the pool [`EgressBudget::pool_bytes`]
    /// bounds.
    pub fn egress_held_bytes(&self) -> usize {
        self.credit.held_bytes.get()
    }

    /// Messages held for destinations that have no room, over every destination.
    pub fn egress_held(&self) -> usize {
        self.credit.held.get()
    }

    /// Messages that were held, and were sent when their destination had room.
    pub fn egress_released(&self) -> usize {
        self.credit.released.get()
    }

    /// Messages that were held and did not leave: their destination was closed for not taking
    /// them in time, or went away.
    pub fn egress_abandoned(&self) -> usize {
        self.credit.abandoned.get()
    }

    /// Destinations closed for not taking a held message within `wait_before_close`.
    pub fn egress_destinations_closed(&self) -> usize {
        self.credit.closed.get()
    }

    /// Whether no face is gated, by one load and with neither the gates' lock nor the tables
    /// taken: what the drive of a face asks after every frame, before it asks whether its own face
    /// is ([`RouterInbound::read_gate`](crate::router_inbound::RouterInbound::read_gate)).
    pub(super) fn no_face_gated(&self) -> bool {
        self.credit.gated.none()
    }

    /// The faces that are gated now: not read until a destination they fed has room.
    pub fn egress_gated_faces(&self) -> usize {
        self.credit.gated.guard().len()
    }
}

impl<F: FaceIo, L: RouterEngine, C> FaceRouter<F, L, C> {
    /// A handle that reads what the router holds back, for the capacity report: the handler of
    /// that report is stored inside this forwarder, so it cannot hold the forwarder itself.
    pub fn egress_view(&self) -> EgressView<L> {
        EgressView(Arc::clone(&self.credit))
    }
}

#[cfg(test)]
mod lane_queue_tests {
    use super::*;

    /// A held Put that costs `cost` bytes.
    fn held_put(cost: usize) -> Held {
        Held {
            body: HeldBody::Message(NetworkMessage::Push(Box::new(
                wz_session_core::push_build::build_push_literal("demo/a", b"x")
                    .expect("build push"),
            ))),
            reliable: true,
            express: false,
            priority: Priority::DEFAULT,
            since: 0,
            cost,
        }
    }

    /// The count read without the lock is the queue's length each time the queue is let go,
    /// through every way a lane is written: a hold, a message put back, one taken and a clear.
    /// Turned red by a write of the queue that leaves the count behind, which would send a message
    /// past what its destination holds.
    #[test]
    fn the_count_of_a_lanes_messages_follows_its_queue_each_time_it_is_let_go() {
        let lane = LaneQueue::<super::super::test_engine::TestLocks>::default();
        assert!(lane.holds_nothing(), "nothing held");
        lane.guard().push_back(held_put(10));
        assert!(!lane.holds_nothing(), "one held");
        {
            let mut queue = lane.guard();
            queue.push_back(held_put(20));
            let first = queue.pop_front().expect("the first held");
            queue.push_front(first);
        }
        assert_eq!(lane.guard().bytes(), 30, "two held");
        let taken = lane.guard().pop_front();
        assert!(taken.is_some(), "one taken");
        assert!(!lane.holds_nothing(), "one held still");
        assert_eq!(lane.guard().clear(), (1, 20));
        assert!(lane.holds_nothing(), "the clear emptied the lane");
    }
}

#[cfg(test)]
mod gated_faces_tests {
    use super::*;

    /// The count read without the lock is the map's length each time the map is let go, through
    /// every way the gates are written: an entry, a removal and a retain.
    #[test]
    fn the_count_of_gated_faces_follows_the_map_each_time_it_is_let_go() {
        let gated = GatedFaces::<super::super::test_engine::TestLocks>::default();
        assert!(gated.none(), "no face gated");
        gated
            .guard()
            .entry(FaceId(3))
            .or_default()
            .insert(GateOn::Pool);
        assert!(!gated.none(), "one face gated");
        {
            let mut held = gated.guard();
            held.entry(FaceId(4))
                .or_default()
                .insert(GateOn::Destination(FaceRowRef {
                    id: FaceId(9),
                    row: crate::rows::Rows::<()>::new().next_place(),
                }));
            held.remove(&FaceId(3));
        }
        assert!(!gated.none(), "one face gated still, another");
        assert_eq!(gated.guard().len(), 1);
        gated.guard().retain(|_, _| false);
        assert!(gated.none(), "the last gate went");
    }
}
