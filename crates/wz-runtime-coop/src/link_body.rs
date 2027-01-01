// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over one platform socket, whatever its protocol: [`LinkBody`], the one type
//! a session names for a link, in a session slot on the slot profile (`crate::ip_stack::IpStack`)
//! and in a closed set's cell (`crate::ip_link::IpLink`). A link over any socket of the stack is
//! one flow ([`StreamFlow`], under its framing: a datagram socket's, zenoh's length or a
//! WebSocket's frame), beside the one kind of link a closed set adds that its stack does not open
//! ([`LinkBody::Added`], a group's driver), and every call of the session's traits is answered by
//! the variant the link was made as: one tag, one test.

use core::cell::Cell;
use core::mem::MaybeUninit;

use wz_session_core::byte_cells::CellFlag;
use wz_session_core::close_confirm::CloseAsks;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
#[cfg(wz_ring_offers)]
use wz_session_core::link::RingRecord;
#[cfg(wz_room_promises)]
use wz_session_core::link::RoomPermit;
use wz_session_core::link::{
    BoxedLinkDriver, Carried, CloseWait, LinkEnds, LinkSendOutcome, LostCause, RoomAnswer,
    RoomWait, TxLent, TxQueueShape, TxSlot,
};
#[cfg(any(feature = "alloc", feature = "link-interfaces"))]
use wz_session_core::link::{LinkKind, LinkSubject};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

use crate::erased_socket::{PlacedSockets, SocketFault};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::WaitOn;
use crate::session_drive::{AfterUnit, CloseTurn, HeldUnit, SessionDatagramLink, WalkedBy};
use crate::stream_link::StreamFlow;

/// The discriminant of [`LinkBody::Flow`].
const FLOW: u8 = 1;
/// The discriminant of [`LinkBody::Added`].
pub(crate) const ADDED: u8 = 2;

/// A session's link over one platform socket, its buffers in regions of flags `C`: the flow
/// of a datagram socket or of a stream, as the stack that made it opened it; or the one kind of
/// link `X` the set it is read through adds beside the stack's ([`Self::Added`]), [`NoLink`]
/// where it adds none, which no link can be, so every match of the variant drops its arm.
///
/// The socket is held in the place `P` its composer states ([`crate::erased_socket`]): every
/// socket of the links that compose it, so one body serves them all, and the flows the place
/// carries ([`PlacedSockets::Datagrams`], [`PlacedSockets::Streams`]) decide which of the flow's
/// state is laid out and which of its code is built.
///
/// Laid out by its primitive representation (`repr(u8)`): each variant is a C struct of the tag
/// and the variant's field, so a link is written where the cell or the slot that keeps it lies
/// ([`Self::flow_in`]) rather than built in a frame and moved there.
// The variants differ in size; clippy weighs that as a large difference. Boxing either would put
// the link on a heap the slot profile does not have.
#[allow(clippy::large_enum_variant)]
#[repr(u8)]
pub enum LinkBody<P: PlacedSockets, C: CellFlag = Cell<bool>, X = NoLink> {
    /// A link over one of the stack's sockets: a datagram socket bound to one peer, or a
    /// connected stream, under its framing.
    Flow(StreamFlow<P, C>) = FLOW,
    /// A link the stack does not open, of the one kind its composer holds: made and placed by the
    /// composer (`crate::session_drive::HoldsLink`), never one where it holds [`NoLink`].
    Added(X) = ADDED,
}

impl<P: PlacedSockets, C: CellFlag, X> From<StreamFlow<P, C>> for LinkBody<P, C, X> {
    fn from(flow: StreamFlow<P, C>) -> Self {
        Self::Flow(flow)
    }
}

/// Every call of the link, answered by the variant it was made as.
macro_rules! on_flow {
    ($self:ident, $flow:ident => $body:expr) => {
        match $self {
            LinkBody::Flow($flow) => $body,
            LinkBody::Added($flow) => $body,
        }
    };
}

/// The kind of link a set that adds none to its stack's names ([`LinkBody::Added`]): no value of
/// it can be made, so the variant over it is no link a stack holds.
#[derive(Debug)]
pub enum NoLink {}

impl SessionDatagramLink for NoLink {
    fn kept_by<R>(self, _keep: impl FnOnce(Self) -> R) -> R {
        match self {}
    }

    fn service(&self) {
        match *self {}
    }

    fn next_unit(&self) -> Option<HeldUnit> {
        match *self {}
    }

    fn unit_over(&self, _unit: HeldUnit, _after: AfterUnit) -> bool {
        match *self {}
    }
}

impl BoxedLinkDriver for NoLink {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        match *self {}
    }

    fn open_blocking(&self) {
        match *self {}
    }

    fn close(&self, _: CloseWait) {
        match *self {}
    }
}

impl<P: PlacedSockets, C: CellFlag, X> LinkBody<P, C, X> {
    /// The link `make` writes in `place`, where the link stays, and lent: a stack that opens the
    /// link in a cell or a slot writes it there. `place` is overwritten without dropping what it
    /// held.
    pub fn flow_in(
        place: &mut MaybeUninit<Self>,
        make: impl FnOnce(&mut MaybeUninit<StreamFlow<P, C>>) -> &mut StreamFlow<P, C>,
    ) -> &mut Self {
        // SAFETY: `FLOW` is the discriminant of the variant whose field is a `StreamFlow<P, C>`,
        // and `make` leaves a whole one at the place it is handed (its type).
        unsafe { write_tagged(place, FLOW, make) }
    }
}

impl<P: PlacedSockets, C: CellFlag, X> LinkBody<P, C, X> {
    /// The same link, waited on by its owner when its socket can be
    /// ([`SessionDatagramLink::input_wait`]).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.wait_by_owner();
        self
    }

    /// [`Self::waited_by_owner`] where the link lies. A link the set adds is waited on as its
    /// composer set it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub fn wait_by_owner(&mut self) {
        if let LinkBody::Flow(flow) = self {
            flow.wait_by_owner();
        }
    }

    /// The failure the socket reported first, the one that ended the link, if it has failed. A
    /// link the set adds reports its own.
    pub fn error(&self) -> Option<SocketFault> {
        match self {
            LinkBody::Flow(flow) => flow.error(),
            LinkBody::Added(_) => None,
        }
    }
}

/// The variant `tag` of the `repr(u8)` enum `E` written in `place`: its field, a `V`, by
/// `make`, where the field lies, then its tag.
///
/// # Safety
/// `E` is a `repr(u8)` enum whose variant `tag` has one field, of type `V` or laid out as one
/// (`repr(transparent)` over a `V`), and `make` leaves a whole `V` at the place it is handed.
pub(crate) unsafe fn write_tagged<E, V>(
    place: &mut MaybeUninit<E>,
    tag: u8,
    make: impl FnOnce(&mut MaybeUninit<V>) -> &mut V,
) -> &mut E {
    let base = place.as_mut_ptr().cast::<u8>();
    // SAFETY: a variant of a `repr(u8)` enum is a C struct of its tag and its field, so a field of
    // `V` lies `align_of::<V>()` bytes in, inside the place and aligned for `V`; `make` leaves a
    // whole `V` there and `tag` names that variant (the caller's contract), so the place holds a
    // whole value once the tag is written.
    unsafe {
        let field = &mut *base
            .add(core::mem::align_of::<V>())
            .cast::<MaybeUninit<V>>();
        let _made: &mut V = make(field);
        base.write(tag);
        place.assume_init_mut()
    }
}

// On the heap profile each entry is out of line: a session sends through the link from many places
// (every lease it lets go of gives its slot back here) and reads its ends, its bounds and its close
// where it sets it up or ends it, none of them on the walk of its input, and each carries a call
// instead of the test and every variant. Left inline are the entries whose answer is one
// variant's alone.
impl<P: PlacedSockets, C: CellFlag, X: SessionDatagramLink + BoxedLinkDriver + 'static>
    BoxedLinkDriver for LinkBody<P, C, X>
{
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.send_prioritized(bytes, reliability, Priority::DEFAULT)
    }

    // The copying send over the link's own type (`crate::link_storage::send_copied`), not the
    // flow's: the ring's entries are reached as this type's, and no table of a flow is built for
    // the send. A link the set adds sends as it sends itself. The trait's own form would send every
    // frame at the default priority: the handshake's on a QUIC link's data stream, where a peer
    // that has not established the session does not read.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[inline(never)]
    fn send_prioritized(
        &self,
        bytes: &[u8],
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        if let LinkBody::Added(link) = self {
            return link.send_prioritized(bytes, reliability, priority);
        }
        crate::link_storage::send_copied(self, bytes, reliability, priority)
    }

    #[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
    fn send_prioritized(
        &self,
        bytes: &[u8],
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        on_flow!(self, flow => flow.send_prioritized(bytes, reliability, priority))
    }

    // Forwarded, or every session over this link would find room on a stream that has none.
    // A match and a call, inlined in the session's ask: the flow's body is the one layer under it.
    #[inline(always)]
    fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        on_flow!(self, flow => flow.wait_for_room(priority, wait))
    }

    // Forwarded, or every session over this link asks for its slot apart from its room again.
    // A match and a call, inlined in the session's ask: the flow's body is the one layer under it.
    #[inline(always)]
    fn wait_for_room_lent(
        &self,
        class: Reliability,
        priority: Priority,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        on_flow!(self, flow => flow.wait_for_room_lent(class, priority, wait))
    }

    // A stream promises the room its ring holds, and holds it from every other sender until the
    // permit drops; a datagram socket takes each datagram whole at its send, a driver with no
    // queue, whose promise is the trivial one. Each of the three is forwarded, or the trait's
    // defaults answer the body with the trivial promise.
    #[cfg(wz_room_promises)]
    #[inline(never)]
    fn try_reserve_room(&self, priority: Priority) -> Option<RoomPermit> {
        match self {
            LinkBody::Flow(flow) => flow.try_reserve_rooms_for(Reliability::Reliable, priority, 1),
            LinkBody::Added(link) => link.try_reserve_room(priority),
        }
    }

    #[cfg(wz_room_promises)]
    #[inline(never)]
    fn try_reserve_room_for(&self, class: Reliability, priority: Priority) -> Option<RoomPermit> {
        match self {
            LinkBody::Flow(flow) => flow.try_reserve_rooms_for(class, priority, 1),
            LinkBody::Added(link) => link.try_reserve_room_for(class, priority),
        }
    }

    // A link that keeps frames in its ring counts its promises in the word its row lends; the
    // promises of any other datagram link hold nothing.
    #[cfg(wz_room_promises)]
    fn lend_promises(&self, word: wz_session_core::promise_word::PromiseLend) {
        on_flow!(self, flow => flow.lend_promises(word))
    }

    // Forwarded, or a close waits out every send that waits in the link.
    #[cfg(wz_close_time)]
    fn lend_close_time(&self, word: wz_session_core::close_time::CloseTimeLend) {
        on_flow!(self, flow => flow.lend_close_time(word))
    }

    #[cfg(wz_room_promises)]
    #[inline(never)]
    fn try_reserve_rooms_for(
        &self,
        class: Reliability,
        priority: Priority,
        frames: usize,
    ) -> Option<RoomPermit> {
        on_flow!(self, flow => flow.try_reserve_rooms_for(class, priority, frames))
    }

    // The slot and its memory in one answer of the variant's region: the parts the trait derives
    // it from by default are not asked of the body.
    // A match and a call, inlined in the session's ask: the flow's body is the one layer under it.
    #[inline(always)]
    fn tx_lend(&self, want: usize, priority: Priority) -> Option<TxLent> {
        on_flow!(self, flow => flow.tx_lend(want, priority))
    }

    // A stream lends its promise's frame the room the promise holds, which its plain lend keeps
    // back; a datagram socket holds no room back, and lends as it always does.
    #[cfg(wz_room_promises)]
    #[inline(never)]
    fn tx_lend_promised(&self, want: usize, priority: Priority) -> Option<TxLent> {
        on_flow!(self, flow => flow.tx_lend_promised(want, priority))
    }

    // A match and a call, inlined in the session's ask: the flow's body is the one layer under it.
    #[inline(always)]
    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        self.tx_slot_send_carrying(slot, start, len, reliability, priority, Carried::NONE)
    }

    // As `Self::tx_slot_send`.
    #[inline(always)]
    fn tx_slot_send_carrying(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
        carried: Carried,
    ) -> LinkSendOutcome {
        match self {
            LinkBody::Flow(flow) => {
                flow.tx_slot_send_carrying(slot, start, len, reliability, priority, carried)
            }
            LinkBody::Added(link) => {
                link.tx_slot_send_carrying(slot, start, len, reliability, priority, carried)
            }
        }
    }

    // A flow keeps what its wire did not take in its ring; an added link is asked as it is made.
    #[cfg(feature = "link-loss-count")]
    fn take_unwritten(&self, given_up: bool) -> wz_session_core::link::LostFrames {
        on_flow!(self, flow => flow.take_unwritten(given_up))
    }

    #[cfg(feature = "link-loss-count")]
    fn take_unacknowledged(&self) -> wz_session_core::link::Unacknowledged {
        on_flow!(self, flow => flow.take_unacknowledged())
    }

    // A stream leaves a batch a window filled in its ring while the ring has room for another, to
    // write the batches of the window in one write; a datagram socket takes each datagram whole at
    // its send, and an added link is asked as it is made.
    #[cfg(wz_ring_offers)]
    fn ring_offer(
        &self,
        record: &RingRecord,
        len: usize,
        reliability: Reliability,
        priority: Priority,
        parks: bool,
        keeps: bool,
    ) -> Option<LinkSendOutcome> {
        let flow = match self {
            LinkBody::Flow(flow) => flow,
            LinkBody::Added(link) => {
                return link.ring_offer(record, len, reliability, priority, parks, keeps);
            }
        };
        let (grant, carried) = (record.lent().grant, record.carried());
        #[cfg(wz_link_parks)]
        if parks && !flow.is_datagram() {
            return Some(flow.tx_slot_park(
                grant.slot,
                grant.headroom,
                len,
                reliability,
                priority,
                carried,
            ));
        }
        let (start, lane) = (grant.headroom, (reliability, priority));
        flow.hand_frame(grant.slot, start, len, lane, carried, keeps)
    }

    #[cfg(wz_batches_wait)]
    fn let_wait(&self, wait_us: u64) -> Option<u64> {
        on_flow!(self, flow => flow.let_wait(wait_us))
    }

    // A match and a call, inlined in the session's ask: the flow's body is the one layer under it.
    #[inline(always)]
    fn tx_offer(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
        carried: Carried,
    ) -> Option<LinkSendOutcome> {
        on_flow!(self, flow => flow.tx_offer(slot, start, len, reliability, priority, carried))
    }

    // Copied into a slot and offered as a lent frame is, through this body's own entries, so a
    // stream still writing an earlier frame answers `None` and the sender keeps the bytes.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn tx_offer_copied(
        &self,
        bytes: &[u8],
        reliability: Reliability,
        priority: Priority,
        carried: Carried,
    ) -> Option<LinkSendOutcome> {
        if let LinkBody::Added(link) = self {
            return link.tx_offer_copied(bytes, reliability, priority, carried);
        }
        crate::link_storage::offer_copied(self, bytes, reliability, priority, carried)
    }

    // A stream publishes the Close behind every frame lent before it; a datagram socket takes each
    // datagram whole and at once, whatever its band, so its Close is sent as any datagram of the
    // link is.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn tx_last(&self, close: &[u8], reliability: Reliability, at_once: bool) -> LinkSendOutcome {
        match self {
            LinkBody::Flow(flow) if flow.is_datagram() => {
                #[cfg(wz_datagram_close_waits)]
                {
                    flow.datagram_last(close, || self.send_blocking(close, reliability))
                }
                #[cfg(not(wz_datagram_close_waits))]
                self.send_blocking(close, reliability)
            }
            LinkBody::Flow(flow) => flow.tx_last(close),
            LinkBody::Added(link) => link.tx_last(close, reliability, at_once),
        }
    }

    // A datagram link paces its fragments, and offers what its socket refused again, by the time
    // its session tells it; a stream writes no datagram, and a link the set adds answers for
    // itself.
    #[cfg(feature = "fragment-pacing")]
    fn pace_fragments(
        &self,
        pacer: Option<wz_session_core::fragment_pacing::FragmentPacer>,
    ) -> bool {
        on_flow!(self, flow => flow.pace_fragments(pacer))
    }

    #[cfg(feature = "fragment-pacing")]
    fn pace_to(&self, now_us: u64) {
        on_flow!(self, flow => flow.pace_to(now_us))
    }

    #[cfg(feature = "fragment-pacing")]
    fn paced_due_us(&self) -> Option<u64> {
        on_flow!(self, flow => flow.paced_due_us())
    }

    #[cfg(feature = "fragment-pacing")]
    fn keeps_paced(&self) -> bool {
        on_flow!(self, flow => flow.keeps_paced())
    }

    // A stream's ring never refuses a frame handed back, so no sender keeps one for it; a datagram
    // socket with no room does.
    fn tx_kept_none(&self) {
        match self {
            #[cfg(feature = "keeps-rest")]
            LinkBody::Flow(flow) => flow.kept_none(),
            #[cfg(not(feature = "keeps-rest"))]
            LinkBody::Flow(_) => {}
            LinkBody::Added(link) => link.tx_kept_none(),
        }
    }

    #[cfg(wz_waits_in_call)]
    fn ended_a_wait(&self) -> bool {
        on_flow!(self, flow => flow.ended_a_wait())
    }

    #[cfg(feature = "call-cause")]
    #[inline(never)]
    fn failed_for(&self) -> wz_session_core::link::LinkCause {
        on_flow!(self, flow => flow.failed_for())
    }

    #[cfg(not(feature = "keeps-rest"))]
    fn leaves_rest(&self) -> bool {
        on_flow!(self, flow => flow.leaves_rest())
    }

    #[cfg(wz_bands_share_ring)]
    fn tx_held_back(&self) -> bool {
        on_flow!(self, flow => flow.tx_held_back())
    }

    #[cfg(feature = "app-link")]
    fn is_stepped(&self) -> bool {
        on_flow!(self, flow => flow.is_stepped())
    }

    #[cfg(feature = "app-link")]
    fn left_to_step(&self) -> bool {
        on_flow!(self, flow => flow.left_to_step())
    }

    #[cfg(feature = "app-link")]
    fn step_writes(&self) {
        on_flow!(self, flow => flow.step_writes())
    }

    // Out of line: the session's establishment is its one caller.
    #[inline(never)]
    fn set_lease(&self, lease_ms: u64) {
        on_flow!(self, flow => flow.set_lease(lease_ms))
    }

    #[cfg(feature = "alloc")]
    fn listen_no_more(&self) {
        on_flow!(self, flow => flow.listen_no_more())
    }

    // Out of line: the session's look at a link it bounds is its one caller.
    #[cfg(feature = "reader-never-waits")]
    #[inline(never)]
    fn takes_nothing_ms(&self, now_ms: u64) -> u32 {
        on_flow!(self, flow => flow.takes_nothing_ms(now_ms))
    }

    // A match and a call, inlined in the session's ask: the flow's body is the one layer under it.
    #[inline(always)]
    fn tx_slot_abort(&self, slot: TxSlot) {
        on_flow!(self, flow => flow.tx_slot_abort(slot))
    }

    // A flow's ring is its own memory, which no other link takes and no frame of its own
    // reserves: a frame lent may stay open, and the room of one is the ring's.
    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_spare(&self) -> bool {
        match self {
            LinkBody::Added(link) => link.tx_slot_spare(),
            LinkBody::Flow(_) => true,
        }
    }

    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_claimable(&self) -> bool {
        match self {
            LinkBody::Added(link) => link.tx_slot_claimable(),
            LinkBody::Flow(_) => true,
        }
    }

    fn tx_reserve(&self, on: bool) -> bool {
        match self {
            LinkBody::Added(link) => link.tx_reserve(on),
            LinkBody::Flow(_) => false,
        }
    }

    fn open_blocking(&self) {
        on_flow!(self, flow => flow.open_blocking())
    }

    // Inlined: its callers are `SessionLinkActions`'s carry of the machine's intents and its end
    // of one link.
    #[inline(always)]
    fn close(&self, wait: CloseWait) {
        match self {
            LinkBody::Flow(flow) => flow.close(wait),
            LinkBody::Added(link) => link.close(wait),
        }
    }

    // Inlined: its one caller is the session's end of a lease.
    #[inline(always)]
    fn peer_gone(&self) {
        match self {
            LinkBody::Flow(flow) => flow.peer_gone(),
            LinkBody::Added(link) => link.peer_gone(),
        }
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        on_flow!(self, flow => flow.link_ends())
    }

    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn link_subject(&self) -> Option<&LinkSubject> {
        on_flow!(self, flow => flow.link_subject())
    }

    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
    fn link_kind(&self) -> Option<LinkKind> {
        on_flow!(self, flow => flow.link_kind())
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        on_flow!(self, flow => flow.peer_credential_zid())
    }

    fn tcp_connection(&self) -> Option<wz_session_core::session_init_params::TcpConnection> {
        on_flow!(self, flow => flow.tcp_connection())
    }

    fn batch_length_prefixed(&self) -> bool {
        on_flow!(self, flow => flow.batch_length_prefixed())
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn link_mtu(&self) -> usize {
        on_flow!(self, flow => flow.link_mtu())
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn link_rx_capacity(&self) -> usize {
        on_flow!(self, flow => flow.link_rx_capacity())
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn shape_tx_queue(&self, shape: TxQueueShape) {
        on_flow!(self, flow => flow.shape_tx_queue(shape))
    }

    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    #[inline(never)]
    fn shape_rx_pool(&self, shape: wz_session_core::link::RxPoolShape) {
        on_flow!(self, flow => flow.shape_rx_pool(shape))
    }

    // Links whose records are lanes alone serve their priorities out of the order handed over.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    #[inline(never)]
    fn tx_fence(&self) {
        on_flow!(self, flow => flow.tx_fence())
    }

    // A stream link may carry its best-effort frames apart (`StreamSocket::apart_mtu`); a
    // datagram link carries both classes alike, and a link the set adds answers for itself.
    #[cfg(feature = "quic")]
    #[inline(never)]
    fn wait_for_room_for(
        &self,
        class: Reliability,
        priority: Priority,
        wait: RoomWait,
    ) -> RoomAnswer {
        on_flow!(self, flow => flow.wait_for_room_for(class, priority, wait))
    }

    #[cfg(feature = "quic")]
    #[inline(never)]
    fn link_mtu_for(&self, class: Reliability) -> usize {
        on_flow!(self, flow => flow.link_mtu_for(class))
    }

    #[cfg(feature = "quic")]
    #[inline(never)]
    fn batch_length_prefixed_for(&self, class: Reliability) -> bool {
        on_flow!(self, flow => flow.batch_length_prefixed_for(class))
    }

    #[cfg(feature = "quic")]
    #[inline(never)]
    fn carries_apart(&self, class: Reliability) -> bool {
        on_flow!(self, flow => flow.carries_apart(class))
    }

    #[cfg(feature = "quic")]
    #[inline(never)]
    fn ms_since_wire_write_for(&self, class: Reliability) -> Option<u64> {
        on_flow!(self, flow => flow.ms_since_wire_write_for(class))
    }
}

// Inline, every entry but the two marked: the session's walk of a link's input (its turn, the
// read, the take of what was read) reaches these at each message received, where a call would be
// paid per message.
impl<P: PlacedSockets, C: CellFlag, X: SessionDatagramLink + BoxedLinkDriver + 'static>
    SessionDatagramLink for LinkBody<P, C, X>
{
    fn service(&self) {
        on_flow!(self, flow => flow.service())
    }

    fn service_within(&self, max_wait_us: u64) {
        on_flow!(self, flow => flow.service_within(max_wait_us))
    }

    fn uses_wake_budget(&self) -> bool {
        on_flow!(self, flow => flow.uses_wake_budget())
    }

    fn next_unit(&self) -> Option<HeldUnit> {
        on_flow!(self, flow => flow.next_unit())
    }

    fn unit_over(&self, unit: HeldUnit, after: AfterUnit) -> bool {
        on_flow!(self, flow => flow.unit_over(unit, after))
    }

    #[inline(always)]
    fn unit_after(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        on_flow!(self, flow => flow.unit_after(unit, by))
    }

    fn lost(&self) -> Option<LostCause> {
        on_flow!(self, flow => flow.lost())
    }

    fn part_came(&self) -> bool {
        on_flow!(self, flow => flow.part_came())
    }

    #[cfg(feature = "hears-parts")]
    fn held_part(&self) -> Option<HeldUnit> {
        on_flow!(self, flow => flow.held_part())
    }

    // Out of line, this entry and `waits_for_buffer`: the turn asks each and so do the readiness
    // facts a wait reads (`crate::session_drive::LinkReadiness`), and a copy of the flow's answer
    // in each is larger than the body and its calls.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn holds_input(&self) -> bool {
        on_flow!(self, flow => flow.holds_input())
    }

    #[cfg(feature = "session-unicast-accept")]
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn waits_for_buffer(&self) -> bool {
        on_flow!(self, flow => flow.waits_for_buffer())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn may_hold_unread(&self) -> bool {
        on_flow!(self, flow => flow.may_hold_unread())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn behind_another(&self) -> bool {
        on_flow!(self, flow => flow.behind_another())
    }

    #[cfg(feature = "keeps-rest")]
    fn owes_write(&self) -> bool {
        on_flow!(self, flow => flow.owes_write())
    }

    #[cfg(feature = "keeps-rest")]
    fn owes_write_if_free(&self) -> Option<bool> {
        on_flow!(self, flow => flow.owes_write_if_free())
    }

    #[cfg(feature = "keeps-rest")]
    fn took_owed(&self) -> bool {
        on_flow!(self, flow => flow.took_owed())
    }

    #[cfg(feature = "keeps-rest")]
    fn peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
        on_flow!(self, flow => flow.peer_counts())
    }

    #[cfg(feature = "keeps-rest")]
    fn silent_for(&self, silent_us: u64) {
        on_flow!(self, flow => flow.silent_for(silent_us))
    }

    #[cfg(feature = "keeps-rest")]
    fn write_owed_now(&self) -> Result<(), LostCause> {
        on_flow!(self, flow => flow.write_owed_now())
    }

    #[cfg(feature = "keeps-rest")]
    fn read_ahead(&self, by: crate::session_drive::ReadBy<'_>) -> Option<bool> {
        on_flow!(self, flow => flow.read_ahead(by))
    }

    #[cfg(feature = "keeps-rest")]
    fn take_back(&self, store: &dyn crate::session_drive::InputStore) -> bool {
        on_flow!(self, flow => flow.take_back(store))
    }

    #[cfg(all(wz_requests_stay, feature = "keeps-rest"))]
    fn serve_for_room(&self) -> bool {
        on_flow!(self, flow => flow.serve_for_room())
    }

    fn loses_untold(&self) -> bool {
        on_flow!(self, flow => flow.loses_untold())
    }

    fn close_turn(&self, now_us: u64) -> CloseTurn {
        on_flow!(self, flow => flow.close_turn(now_us))
    }

    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        on_flow!(self, flow => flow.read_out_turn(now_us))
    }

    fn asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn {
        on_flow!(self, flow => flow.asking_turn(asks, now_us))
    }

    fn wait_to_read_out(&self) {
        on_flow!(self, flow => flow.wait_to_read_out());
    }

    #[cfg(feature = "transport-lowlatency")]
    fn lean_framing(&self) {
        on_flow!(self, flow => flow.lean_framing())
    }

    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn wake_on_input(&self, waker: &core::task::Waker) {
        on_flow!(self, flow => flow.wake_on_input(waker))
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<WaitOn> {
        on_flow!(self, flow => flow.input_wait())
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn room_wait(&self) -> Option<WaitOn> {
        on_flow!(self, flow => flow.room_wait())
    }

    #[cfg(wz_link_steps)]
    fn step_due_ms(&self) -> Option<u64> {
        on_flow!(self, flow => flow.step_due_ms())
    }

    #[cfg(wz_link_steps)]
    fn keeps_timer(&self) -> bool {
        on_flow!(self, flow => flow.keeps_timer())
    }

    #[cfg(feature = "dtls")]
    fn sealed(&self) -> Result<bool, LostCause> {
        on_flow!(self, flow => flow.sealed())
    }

    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn expiry_left_ms(&self) -> Option<u64> {
        on_flow!(self, flow => flow.expiry_left_ms())
    }
}

// A link of the slot profile on a 32-bit Arm core, the cores a slot image is built for, is no
// larger than the two-flow body was over the same place of four bytes, each body laying out both
// flows whatever its place carried: the sizes of that body, read in each form the two features
// below make. Held over a place of datagram sockets alone, of streams alone and of both, wherever
// the crate is built for such a core.
// A build that paces its fragments keeps their queue in the link as well (`fragment-pacing`), which
// the sizes were read without.
#[cfg(all(
    target_arch = "arm",
    feature = "session-slot",
    not(feature = "fragment-pacing")
))]
#[allow(dead_code)]
mod layout_bound {
    use super::LinkBody;
    use crate::erased_socket::{Absent, Flow, OneOf, PlacedSockets, Present, Side, SocketOps};
    use crate::stream_link::NoStream;
    use crate::udp_link::NoDatagram;
    use core::any::TypeId;
    use core::mem::size_of;

    const TWO_FLOW_BODY: usize = match (
        cfg!(feature = "link-interfaces"),
        cfg!(feature = "transport-lowlatency"),
    ) {
        (false, _) => 256,
        (true, false) => 456,
        (true, true) => 720,
    };

    struct DatagramsAlone(u32);

    // Laid out only: no socket is held in it, so every rank answers refused.
    impl PlacedSockets for DatagramsAlone {
        const TYPES: u8 = 0;
        type Datagrams = Present;
        type Streams = Absent;

        fn rank_of(_: TypeId, _: Flow) -> Option<u8> {
            None
        }

        fn with_table<W: Side, R>(_: u8, f: impl FnOnce(&'static SocketOps) -> R) -> R {
            f(SocketOps::stream::<NoStream>())
        }
    }

    struct StreamsAlone(u32);

    impl PlacedSockets for StreamsAlone {
        const TYPES: u8 = 0;
        type Datagrams = Absent;
        type Streams = Present;

        fn rank_of(_: TypeId, _: Flow) -> Option<u8> {
            None
        }

        fn with_table<W: Side, R>(_: u8, f: impl FnOnce(&'static SocketOps) -> R) -> R {
            f(SocketOps::datagram::<NoDatagram>())
        }
    }

    const _: () = assert!(size_of::<LinkBody<DatagramsAlone>>() <= TWO_FLOW_BODY);
    const _: () = assert!(size_of::<LinkBody<StreamsAlone>>() <= TWO_FLOW_BODY);
    const _: () =
        assert!(size_of::<LinkBody<OneOf<DatagramsAlone, StreamsAlone>>>() <= TWO_FLOW_BODY);
}

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
mod tests;
