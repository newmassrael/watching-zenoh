// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over one platform socket, whatever its protocol: [`LinkBody`], the one type
//! a session names for a link, in a session slot on the slot profile (`crate::ip_stack::IpStack`)
//! and in a closed set's cell (`crate::ip_link::IpLink`). A datagram socket's link ([`DatagramFlow`]) and a
//! stream's ([`StreamFlow`], under its framing: zenoh's length or a WebSocket's frame) are its
//! two flows, beside the one kind of link a closed set adds that its stack does not open
//! ([`LinkBody::Added`], a group's driver), and every call of the session's traits is answered by
//! the variant the link was made as: one tag, one test.

use core::cell::Cell;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ops::{Deref, DerefMut};

use wz_session_core::byte_cells::CellFlag;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
#[cfg(not(any(feature = "session-unicast-accept", feature = "fragment-pacing")))]
use wz_session_core::link::LinkRoom;
#[cfg(wz_link_parks)]
use wz_session_core::link::RingRecord;
#[cfg(wz_room_promises)]
use wz_session_core::link::RoomPermit;
use wz_session_core::link::{
    BoxedLinkDriver, LinkEnds, LinkSendOutcome, LostCause, RoomAnswer, RoomWait, TxLent,
    TxQueueShape, TxSlot,
};
#[cfg(any(feature = "alloc", feature = "link-interfaces"))]
use wz_session_core::link::{LinkKind, LinkSubject};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

use crate::erased_socket::{PlacedSockets, SocketFault};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::WaitOn;
use crate::session_drive::{CloseTurn, OnUnit, SessionDatagramLink};
use crate::stream_link::{StreamFlow, LOOKS_LINGERING};
use crate::udp_link::DatagramFlow;

/// The discriminant of [`LinkBody::Datagram`].
const DATAGRAM: u8 = 0;
/// The discriminant of [`LinkBody::Stream`].
const STREAM: u8 = 1;
/// The discriminant of [`LinkBody::Added`].
pub(crate) const ADDED: u8 = 2;

/// A session's link over one platform socket, its buffers in regions of flags `C`: a datagram
/// socket's or a stream's, as the stack that made it opened it; or the one kind of link `X` the
/// set it is read through adds beside the stack's ([`Self::Added`]), [`NoLink`] where it adds
/// none, which no link can be, so every match of the variant drops its arm. `K` states which
/// flows a link of the body can be made as ([`Flows`]): a flow it holds none of has no value in
/// the body ([`Held`]), so every call reaches past its arm and no code of that flow is built.
///
/// The socket of either flow is held in the place `P` its composer states
/// ([`crate::erased_socket`]): every socket of the links that compose it, so one body of each flow
/// serves them all.
///
/// Laid out by its primitive representation (`repr(u8)`): each variant is a C struct of the tag
/// and the variant's flow, so a link is written where the cell or the slot that keeps it lies
/// ([`Self::datagram_in`], [`Self::stream_in`]) rather than built in a frame and moved there.
// The flows differ in size; clippy weighs that as a large difference. Boxing either would put the
// link on a heap the slot profile does not have.
#[allow(clippy::large_enum_variant)]
#[repr(u8)]
pub enum LinkBody<P, C: CellFlag = Cell<bool>, X = NoLink, K = EveryFlow> {
    /// A link over a datagram socket, bound to one peer.
    Datagram(Held<DatagramFlow<P, C>, K>) = DATAGRAM,
    /// A link over a connected stream, under its framing.
    Stream(Held<StreamFlow<P, C>, K>) = STREAM,
    /// A link the stack does not open, of the one kind its composer holds: made and placed by the
    /// composer (`crate::session_drive::HoldsLink`), never one where it holds [`NoLink`].
    Added(X) = ADDED,
}

impl<P, C: CellFlag, X> From<DatagramFlow<P, C>> for LinkBody<P, C, X> {
    fn from(flow: DatagramFlow<P, C>) -> Self {
        Self::Datagram(Held::from(flow))
    }
}

impl<P, C: CellFlag, X> From<StreamFlow<P, C>> for LinkBody<P, C, X> {
    fn from(flow: StreamFlow<P, C>) -> Self {
        Self::Stream(Held::from(flow))
    }
}

/// Every call of the link, answered by the variant it was made as.
macro_rules! on_flow {
    ($self:ident, $flow:ident => $body:expr) => {
        match $self {
            LinkBody::Datagram($flow) => $body,
            LinkBody::Stream($flow) => $body,
            LinkBody::Added($flow) => $body,
        }
    };
}

/// The flows a link of a [`LinkBody`] can be made as, which the body's composer states from the
/// sockets it composes: a stack whose dials carry no stream names a body that holds no stream
/// link, and one with no datagram socket a body that holds no datagram link.
pub trait Flows {
    /// Whether a link of the body can be made over a datagram socket.
    const DATAGRAM: bool;
    /// Whether a link of the body can be made over a stream.
    const STREAM: bool;
}

/// Both flows: the body of a composer that states no narrower set.
#[derive(Debug)]
pub struct EveryFlow;

impl Flows for EveryFlow {
    const DATAGRAM: bool = true;
    const STREAM: bool = true;
}

/// The flow `F` of a body of flows `K`, laid out as the flow alone. One is made only where `K`
/// holds the flow (`Held::datagram`, `Held::stream`), so a body that holds none of a flow has no
/// value of its variant, and every call through the variant is known not to be reached.
#[repr(transparent)]
#[derive(Debug)]
pub struct Held<F, K>(F, PhantomData<K>);

impl<F> From<F> for Held<F, EveryFlow> {
    fn from(flow: F) -> Self {
        Self(flow, PhantomData)
    }
}

/// The constructor and the reach of [`Held`] for one flow, read from the fact of `K` that says
/// whether the body holds it.
macro_rules! held_flow {
    ($flow:ident, $fact:ident, $new:ident) => {
        impl<P, C: CellFlag, K: Flows> Held<$flow<P, C>, K> {
            /// `flow` in a body of flows `K`; none where `K` holds no link of it.
            #[inline(always)]
            pub fn $new(flow: $flow<P, C>) -> Option<Self> {
                K::$fact.then_some(Self(flow, PhantomData))
            }
        }

        impl<P, C: CellFlag, K: Flows> Deref for Held<$flow<P, C>, K> {
            type Target = $flow<P, C>;

            #[inline(always)]
            fn deref(&self) -> &$flow<P, C> {
                if !K::$fact {
                    // SAFETY: this constructor and the body's `try_` makers in place are the
                    // only makers of a value for a `K` other than `EveryFlow`, which holds every
                    // flow, and they make none where `K` holds no link of this flow; `K::$fact`
                    // is a constant, so no value is here.
                    unsafe { core::hint::unreachable_unchecked() }
                }
                &self.0
            }
        }

        impl<P, C: CellFlag, K: Flows> DerefMut for Held<$flow<P, C>, K> {
            #[inline(always)]
            fn deref_mut(&mut self) -> &mut $flow<P, C> {
                if !K::$fact {
                    // SAFETY: as in `deref`.
                    unsafe { core::hint::unreachable_unchecked() }
                }
                &mut self.0
            }
        }
    };
}

held_flow!(DatagramFlow, DATAGRAM, datagram);
held_flow!(StreamFlow, STREAM, stream);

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

    fn recv_with(&self, _f: &mut dyn FnMut(&[u8])) -> bool {
        match *self {}
    }

    fn lend(&self, _f: OnUnit<'_>) -> bool {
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

    fn close_blocking(&self) {
        match *self {}
    }
}

impl<P, C: CellFlag, X> LinkBody<P, C, X> {
    /// The datagram link `make` writes in `place`, where the link stays, and lent: a stack that
    /// opens the link in a cell or a slot writes it there. `place` is overwritten without dropping
    /// what it held.
    pub fn datagram_in(
        place: &mut MaybeUninit<Self>,
        make: impl FnOnce(&mut MaybeUninit<DatagramFlow<P, C>>) -> &mut DatagramFlow<P, C>,
    ) -> &mut Self {
        // SAFETY: `DATAGRAM` is the discriminant of the variant whose field is a
        // `DatagramFlow<P, C>` held by a body of every flow, laid out as the flow alone, and
        // `make` leaves a whole one at the place it is handed (its type).
        unsafe { write_tagged(place, DATAGRAM, make) }
    }

    /// [`Self::datagram_in`] for the stream link `make` writes.
    pub fn stream_in(
        place: &mut MaybeUninit<Self>,
        make: impl FnOnce(&mut MaybeUninit<StreamFlow<P, C>>) -> &mut StreamFlow<P, C>,
    ) -> &mut Self {
        // SAFETY: as in `Self::datagram_in`, for the stream variant.
        unsafe { write_tagged(place, STREAM, make) }
    }
}

impl<P: PlacedSockets, C: CellFlag, X, K: Flows> LinkBody<P, C, X, K> {
    /// [`Self::datagram_in`] in a body of flows `K`: none, `make` not called and `place` as it
    /// was, where `K` holds no datagram link.
    pub fn try_datagram_in(
        place: &mut MaybeUninit<Self>,
        make: impl FnOnce(&mut MaybeUninit<DatagramFlow<P, C>>) -> &mut DatagramFlow<P, C>,
    ) -> Option<&mut Self> {
        if !K::DATAGRAM {
            return None;
        }
        // SAFETY: `DATAGRAM` is the discriminant of the variant whose field is a held
        // `DatagramFlow<P, C>`, laid out as the flow alone, and `make` leaves a whole one at the
        // place it is handed (its type); `K` holds the flow, as `Held::datagram` requires.
        Some(unsafe { write_tagged(place, DATAGRAM, make) })
    }

    /// [`Self::try_datagram_in`] for the stream link `make` writes.
    pub fn try_stream_in(
        place: &mut MaybeUninit<Self>,
        make: impl FnOnce(&mut MaybeUninit<StreamFlow<P, C>>) -> &mut StreamFlow<P, C>,
    ) -> Option<&mut Self> {
        if !K::STREAM {
            return None;
        }
        // SAFETY: as in `Self::try_datagram_in`, for the stream variant.
        Some(unsafe { write_tagged(place, STREAM, make) })
    }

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
        match self {
            LinkBody::Datagram(flow) => flow.wait_by_owner(),
            LinkBody::Stream(flow) => flow.wait_by_owner(),
            LinkBody::Added(_) => {}
        }
    }

    /// The failure the socket reported first, the one that ended the link, if it has failed; a
    /// link the set adds reports its own.
    pub fn error(&self) -> Option<SocketFault> {
        match self {
            LinkBody::Datagram(flow) => flow.rx_error(),
            LinkBody::Stream(flow) => flow.error(),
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
impl<
        P: PlacedSockets,
        C: CellFlag,
        X: SessionDatagramLink + BoxedLinkDriver + 'static,
        K: Flows,
    > BoxedLinkDriver for LinkBody<P, C, X, K>
{
    // The copying send over the link's own type (`crate::link_storage::send_copied`), not the
    // flow's: the ring's entries are reached as this type's, and no table of a flow is built for
    // the send. A link the set adds sends as it sends itself.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[inline(never)]
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        if let LinkBody::Added(link) = self {
            return link.send_blocking(bytes, reliability);
        }
        crate::link_storage::send_copied(self, bytes, reliability, Priority::DEFAULT)
    }

    #[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        on_flow!(self, flow => flow.send_blocking(bytes, reliability))
    }

    // Forwarded, or every session over this link would find room on a stream that has none.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        match self {
            #[cfg(any(feature = "session-unicast-accept", feature = "fragment-pacing"))]
            LinkBody::Datagram(flow) => flow.wait_for_room(priority, wait),
            // A datagram socket takes a datagram whole and at once, and a link whose session
            // accepts nothing shares no pool of slots that another link could hold.
            #[cfg(not(any(feature = "session-unicast-accept", feature = "fragment-pacing")))]
            LinkBody::Datagram(_) => RoomAnswer::at_once(LinkRoom::Free),
            LinkBody::Stream(flow) => flow.wait_for_room(priority, wait),
            LinkBody::Added(link) => link.wait_for_room(priority, wait),
        }
    }

    // Forwarded, or every session over this link asks for its slot apart from its room again.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn wait_for_room_lent(
        &self,
        class: Reliability,
        priority: Priority,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        match self {
            #[cfg(any(feature = "session-unicast-accept", feature = "fragment-pacing"))]
            LinkBody::Datagram(flow) => flow.wait_for_room_lent(class, priority, wait),
            // Its slots are its own, which the session's lock of the conduit keeps from being
            // taken in between: the room alone, as `wait_for_room` answers it.
            #[cfg(not(any(feature = "session-unicast-accept", feature = "fragment-pacing")))]
            LinkBody::Datagram(_) => (RoomAnswer::at_once(LinkRoom::Free), None),
            LinkBody::Stream(flow) => flow.wait_for_room_lent(class, priority, wait),
            LinkBody::Added(link) => link.wait_for_room_lent(class, priority, wait),
        }
    }

    // A stream promises the room its ring holds, and holds it from every other sender until the
    // permit drops; a datagram socket takes each datagram whole at its send, a driver with no
    // queue, whose promise is the trivial one. Each of the three is forwarded, or the trait's
    // defaults answer the body with the trivial promise.
    #[cfg(wz_room_promises)]
    #[inline(never)]
    fn try_reserve_room(&self, priority: Priority) -> Option<RoomPermit> {
        match self {
            LinkBody::Datagram(_) => Some(RoomPermit::trivial()),
            LinkBody::Stream(flow) => {
                flow.try_reserve_rooms_for(Reliability::Reliable, priority, 1)
            }
            LinkBody::Added(link) => link.try_reserve_room(priority),
        }
    }

    #[cfg(wz_room_promises)]
    #[inline(never)]
    fn try_reserve_room_for(&self, class: Reliability, priority: Priority) -> Option<RoomPermit> {
        match self {
            LinkBody::Datagram(_) => Some(RoomPermit::trivial()),
            LinkBody::Stream(flow) => flow.try_reserve_rooms_for(class, priority, 1),
            LinkBody::Added(link) => link.try_reserve_room_for(class, priority),
        }
    }

    // A stream counts its promises in the word its row lends; a datagram socket's are trivial.
    #[cfg(wz_room_promises)]
    fn lend_promises(&self, word: wz_session_core::promise_word::PromiseLend) {
        match self {
            LinkBody::Datagram(_) => {}
            LinkBody::Stream(flow) => flow.lend_promises(word),
            LinkBody::Added(link) => link.lend_promises(word),
        }
    }

    #[cfg(wz_room_promises)]
    #[inline(never)]
    fn try_reserve_rooms_for(
        &self,
        class: Reliability,
        priority: Priority,
        frames: usize,
    ) -> Option<RoomPermit> {
        match self {
            LinkBody::Datagram(_) => Some(RoomPermit::trivial()),
            LinkBody::Stream(flow) => flow.try_reserve_rooms_for(class, priority, frames),
            LinkBody::Added(link) => link.try_reserve_rooms_for(class, priority, frames),
        }
    }

    // The slot and its memory in one answer of the variant's region: the parts the trait derives
    // it from by default are not asked of the body.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn tx_lend(&self, want: usize, priority: Priority) -> Option<TxLent> {
        on_flow!(self, flow => flow.tx_lend(want, priority))
    }

    // A stream lends its promise's frame the room the promise holds, which its plain lend keeps
    // back; a datagram socket holds no room back, and lends as it always does.
    #[cfg(wz_room_promises)]
    #[inline(never)]
    fn tx_lend_promised(&self, want: usize, priority: Priority) -> Option<TxLent> {
        match self {
            LinkBody::Datagram(flow) => flow.tx_lend(want, priority),
            LinkBody::Stream(flow) => flow.tx_lend_promised(want, priority),
            LinkBody::Added(link) => link.tx_lend_promised(want, priority),
        }
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        on_flow!(self, flow => flow.tx_slot_send(slot, start, len, reliability, priority))
    }

    // A stream leaves a batch a window filled in its ring while the ring has room for another, to
    // write the batches of the window in one write; a datagram socket takes each datagram whole at
    // its send, and an added link is asked as it is made.
    #[cfg(wz_link_parks)]
    fn ring_park(
        &self,
        record: RingRecord,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        let grant = record.lent().grant;
        match self {
            LinkBody::Stream(flow) => {
                flow.tx_slot_park(grant.slot, grant.headroom, len, reliability, priority)
            }
            LinkBody::Datagram(flow) => {
                flow.tx_slot_send(grant.slot, grant.headroom, len, reliability, priority)
            }
            LinkBody::Added(link) => link.ring_park(record, len, reliability, priority),
        }
    }

    // A datagram socket takes each datagram whole at its send, so only a stream has a frame to
    // finish before it begins another.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn tx_offer(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> Option<LinkSendOutcome> {
        match self {
            LinkBody::Datagram(flow) => {
                Some(flow.tx_slot_send(slot, start, len, reliability, priority))
            }
            LinkBody::Stream(flow) => flow.tx_offer(slot, start, len, reliability, priority),
            LinkBody::Added(link) => link.tx_offer(slot, start, len, reliability, priority),
        }
    }

    // Copied into a slot and offered as a lent frame is, through this body's own entries, so a
    // stream still writing an earlier frame answers `None` and the sender keeps the bytes.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn tx_offer_copied(
        &self,
        bytes: &[u8],
        reliability: Reliability,
        priority: Priority,
    ) -> Option<LinkSendOutcome> {
        if let LinkBody::Added(link) = self {
            return link.tx_offer_copied(bytes, reliability, priority);
        }
        crate::link_storage::offer_copied(self, bytes, reliability, priority)
    }

    // A stream publishes the Close behind every frame lent before it; a datagram socket takes each
    // datagram whole and at once, whatever its band, so its Close is sent as any datagram of the
    // link is.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn tx_last(&self, close: &[u8], reliability: Reliability, at_once: bool) -> LinkSendOutcome {
        match self {
            LinkBody::Stream(flow) => flow.tx_last(close),
            LinkBody::Added(link) => link.tx_last(close, reliability, at_once),
            LinkBody::Datagram(_flow) => {
                // The frames kept for the pacing go before the Close, after which the link is
                // told no time to write them at.
                #[cfg(feature = "fragment-pacing")]
                _flow.write_kept_now();
                self.send_blocking(close, reliability)
            }
        }
    }

    // A datagram link paces its fragments by the time its session tells it; a stream writes no
    // datagram, and a link the set adds answers for itself.
    #[cfg(feature = "fragment-pacing")]
    fn pace_fragments(&self, pacer: wz_session_core::fragment_pacing::FragmentPacer) -> bool {
        match self {
            LinkBody::Datagram(flow) => flow.pace_fragments(pacer),
            LinkBody::Stream(_) => false,
            LinkBody::Added(link) => link.pace_fragments(pacer),
        }
    }

    #[cfg(feature = "fragment-pacing")]
    fn pace_to(&self, now_us: u64) {
        match self {
            LinkBody::Datagram(flow) => flow.pace_to(now_us),
            LinkBody::Stream(_) => {}
            LinkBody::Added(link) => link.pace_to(now_us),
        }
    }

    #[cfg(feature = "fragment-pacing")]
    fn paced_due_us(&self) -> Option<u64> {
        match self {
            LinkBody::Datagram(flow) => flow.paced_due_us(),
            LinkBody::Stream(_) => None,
            LinkBody::Added(link) => link.paced_due_us(),
        }
    }

    // A flow's ring never refuses a frame handed back, so no sender keeps one for it.
    fn tx_kept_none(&self) {
        if let LinkBody::Added(link) = self {
            link.tx_kept_none();
        }
    }

    // A flow never waits for its peer to read: what its stream does not take waits in its ring.
    fn set_lease(&self, lease_ms: u64) {
        if let LinkBody::Added(link) = self {
            link.set_lease(lease_ms);
        }
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn tx_slot_abort(&self, slot: TxSlot) {
        on_flow!(self, flow => flow.tx_slot_abort(slot))
    }

    // A flow's ring is its own memory, which no other link takes and no frame of its own
    // reserves: a frame lent may stay open, and the room of one is the ring's.
    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_spare(&self) -> bool {
        match self {
            LinkBody::Added(link) => link.tx_slot_spare(),
            LinkBody::Stream(_) | LinkBody::Datagram(_) => true,
        }
    }

    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_claimable(&self) -> bool {
        match self {
            LinkBody::Added(link) => link.tx_slot_claimable(),
            LinkBody::Stream(_) | LinkBody::Datagram(_) => true,
        }
    }

    fn tx_reserve(&self, on: bool) -> bool {
        match self {
            LinkBody::Added(link) => link.tx_reserve(on),
            LinkBody::Stream(_) | LinkBody::Datagram(_) => false,
        }
    }

    fn open_blocking(&self) {
        on_flow!(self, flow => flow.open_blocking())
    }

    // Inlined, as `close_lingering` is: each has one caller, `SessionLinkActions`'s carry of the
    // machine's intents and its end of one link.
    #[inline(always)]
    fn close_blocking(&self) {
        match self {
            LinkBody::Datagram(flow) => flow.close_blocking(),
            LinkBody::Stream(flow) => flow.close_blocking(0),
            LinkBody::Added(link) => link.close_blocking(),
        }
    }

    #[inline(always)]
    fn close_lingering(&self) {
        match self {
            LinkBody::Datagram(flow) => flow.close_blocking(),
            LinkBody::Stream(flow) => flow.close_blocking(LOOKS_LINGERING),
            LinkBody::Added(link) => link.close_lingering(),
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
        match self {
            // A datagram link runs over no secure channel, so its peer proved no key.
            LinkBody::Datagram(_) => None,
            LinkBody::Stream(flow) => flow.peer_credential_zid(),
            LinkBody::Added(link) => link.peer_credential_zid(),
        }
    }

    // A datagram link runs over no TCP connection.
    fn tcp_connection(&self) -> Option<wz_session_core::session_init_params::TcpConnection> {
        match self {
            LinkBody::Datagram(_) => None,
            LinkBody::Stream(flow) => flow.tcp_connection(),
            LinkBody::Added(link) => link.tcp_connection(),
        }
    }

    // A datagram is a batch whole, with no length before it.
    fn batch_length_prefixed(&self) -> bool {
        match self {
            LinkBody::Datagram(_) => false,
            LinkBody::Stream(flow) => flow.batch_length_prefixed(),
            LinkBody::Added(link) => link.batch_length_prefixed(),
        }
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn link_mtu(&self) -> usize {
        on_flow!(self, flow => flow.link_mtu())
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn link_rx_capacity(&self) -> usize {
        on_flow!(self, flow => flow.link_rx_capacity())
    }

    // A stream is told the most one frame of the session's batch takes; a datagram socket takes a
    // datagram whole and keeps no mark, and a link the set adds answers for itself.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn shape_tx_queue(&self, shape: TxQueueShape) {
        match self {
            #[cfg(not(all(feature = "link-pipeline", not(feature = "session-slot"))))]
            LinkBody::Datagram(_) => {}
            #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
            LinkBody::Datagram(flow) => flow.shape_tx_queue(shape),
            LinkBody::Stream(flow) => flow.shape_tx_queue(shape),
            LinkBody::Added(link) => link.shape_tx_queue(shape),
        }
    }

    // A stream whose receive buffer is its pipeline's keeps the session's pool; a datagram link
    // keeps the one buffer it reads each datagram into whole.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    #[inline(never)]
    fn shape_rx_pool(&self, shape: wz_session_core::link::RxPoolShape) {
        match self {
            LinkBody::Datagram(_) => {}
            LinkBody::Stream(flow) => flow.shape_rx_pool(shape),
            LinkBody::Added(link) => link.shape_rx_pool(shape),
        }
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
        match self {
            LinkBody::Datagram(_) => self.wait_for_room(priority, wait),
            LinkBody::Stream(flow) => flow.wait_for_room_for(class, priority, wait),
            LinkBody::Added(link) => link.wait_for_room_for(class, priority, wait),
        }
    }

    #[cfg(feature = "quic")]
    #[inline(never)]
    fn link_mtu_for(&self, class: Reliability) -> usize {
        match self {
            LinkBody::Datagram(flow) => flow.link_mtu(),
            LinkBody::Stream(flow) => flow.link_mtu_for(class),
            LinkBody::Added(link) => link.link_mtu_for(class),
        }
    }

    #[cfg(feature = "quic")]
    #[inline(never)]
    fn batch_length_prefixed_for(&self, class: Reliability) -> bool {
        match self {
            LinkBody::Datagram(_) => false,
            LinkBody::Stream(flow) => flow.batch_length_prefixed_for(class),
            LinkBody::Added(link) => link.batch_length_prefixed_for(class),
        }
    }

    #[cfg(feature = "quic")]
    #[inline(never)]
    fn carries_apart(&self, class: Reliability) -> bool {
        match self {
            LinkBody::Datagram(_) => false,
            LinkBody::Stream(flow) => flow.carries_apart(class),
            LinkBody::Added(link) => link.carries_apart(class),
        }
    }

    #[cfg(feature = "quic")]
    #[inline(never)]
    fn ms_since_wire_write_for(&self, class: Reliability) -> Option<u64> {
        match self {
            LinkBody::Datagram(_) => None,
            LinkBody::Stream(flow) => flow.ms_since_wire_write_for(class),
            LinkBody::Added(link) => link.ms_since_wire_write_for(class),
        }
    }
}

// Inline, every entry but the two marked: the session's walk of a link's input (its turn, the
// read, the take of what was read) reaches these at each message received, where a call would be
// paid per message.
impl<
        P: PlacedSockets,
        C: CellFlag,
        X: SessionDatagramLink + BoxedLinkDriver + 'static,
        K: Flows,
    > SessionDatagramLink for LinkBody<P, C, X, K>
{
    fn service(&self) {
        on_flow!(self, flow => flow.service())
    }

    // A stream's wait is its service's whatever its session has due.
    fn service_within(&self, max_wait_us: u64) {
        match self {
            LinkBody::Datagram(flow) => flow.service_within(max_wait_us),
            LinkBody::Stream(flow) => flow.service(),
            LinkBody::Added(link) => link.service_within(max_wait_us),
        }
    }

    fn uses_wake_budget(&self) -> bool {
        match self {
            LinkBody::Datagram(flow) => flow.uses_wake_budget(),
            LinkBody::Stream(_) => false,
            LinkBody::Added(link) => link.uses_wake_budget(),
        }
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        self.lend(OnUnit::new(&mut |unit: &[u8]| f(unit)))
    }

    fn lend(&self, f: OnUnit<'_>) -> bool {
        on_flow!(self, flow => flow.lend(f))
    }

    fn lost(&self) -> Option<LostCause> {
        on_flow!(self, flow => flow.lost())
    }

    // Out of line, this entry and `waits_for_buffer`: the turn asks each and so do the readiness
    // facts a wait reads (`crate::session_drive::LinkReadiness`), and a copy of both flows'
    // answers in each is larger than the body and its calls.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn holds_input(&self) -> bool {
        on_flow!(self, flow => flow.holds_input())
    }

    // A datagram held is a unit whole.
    fn holds_whole_unit(&self) -> bool {
        match self {
            LinkBody::Datagram(flow) => flow.holds_input(),
            LinkBody::Stream(flow) => flow.holds_whole_unit(),
            LinkBody::Added(link) => link.holds_whole_unit(),
        }
    }

    #[cfg(feature = "session-unicast-accept")]
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    fn waits_for_buffer(&self) -> bool {
        on_flow!(self, flow => flow.waits_for_buffer())
    }

    // A datagram socket takes each datagram whole at its send, so a datagram link owes nothing.
    fn owes_write(&self) -> bool {
        match self {
            LinkBody::Datagram(_) => false,
            LinkBody::Stream(flow) => flow.owes_write(),
            LinkBody::Added(link) => link.owes_write(),
        }
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        match self {
            LinkBody::Datagram(_) => Some(false),
            LinkBody::Stream(flow) => flow.owes_write_if_free(),
            LinkBody::Added(link) => link.owes_write_if_free(),
        }
    }

    fn write_owed_now(&self) {
        match self {
            LinkBody::Datagram(_) => {}
            LinkBody::Stream(flow) => flow.write_owed_now(),
            LinkBody::Added(link) => link.write_owed_now(),
        }
    }

    fn close_turn(&self, now_us: u64) -> CloseTurn {
        match self {
            LinkBody::Datagram(_) => CloseTurn::Ended,
            LinkBody::Stream(flow) => flow.close_turn(now_us),
            LinkBody::Added(link) => link.close_turn(now_us),
        }
    }

    fn keeps_input(&self) -> bool {
        on_flow!(self, flow => flow.keeps_input())
    }

    fn keep(&self) {
        on_flow!(self, flow => flow.keep())
    }

    // Each datagram is a receive of its own.
    fn read_on(&self) {
        match self {
            LinkBody::Datagram(_) => {}
            LinkBody::Stream(flow) => flow.read_on(),
            LinkBody::Added(link) => link.read_on(),
        }
    }

    // A datagram carries a lean unit whole, as it carries any batch.
    #[cfg(feature = "transport-lowlatency")]
    fn lean_framing(&self) {
        match self {
            LinkBody::Datagram(_) => {}
            LinkBody::Stream(flow) => flow.lean_framing(),
            LinkBody::Added(link) => link.lean_framing(),
        }
    }

    fn lends_until_next_receive(&self) -> bool {
        on_flow!(self, flow => flow.lends_until_next_receive())
    }

    // A stream's bytes are its link's alone to read.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn wake_on_input(&self, waker: &core::task::Waker) {
        match self {
            LinkBody::Datagram(flow) => flow.wake_on_input(waker),
            LinkBody::Stream(_) => {}
            LinkBody::Added(link) => link.wake_on_input(waker),
        }
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<WaitOn> {
        on_flow!(self, flow => flow.input_wait())
    }

    // A datagram link never owes its socket a write, so it never waits for room.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn room_wait(&self) -> Option<WaitOn> {
        match self {
            LinkBody::Datagram(_) => None,
            LinkBody::Stream(flow) => flow.room_wait(),
            LinkBody::Added(link) => link.room_wait(),
        }
    }

    // A datagram link's socket has no timer of its own.
    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        match self {
            LinkBody::Datagram(_) => None,
            LinkBody::Stream(flow) => flow.step_due_ms(),
            LinkBody::Added(link) => link.step_due_ms(),
        }
    }

    // A datagram link's socket is no secure channel's.
    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn expiry_left_ms(&self) -> Option<u64> {
        match self {
            LinkBody::Datagram(_) => None,
            LinkBody::Stream(flow) => flow.expiry_left_ms(),
            LinkBody::Added(link) => link.expiry_left_ms(),
        }
    }
}

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
mod tests;
