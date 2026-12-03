// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over one platform socket, whatever its protocol: [`LinkBody`], the one type
//! a session names for a unicast link, on the slot profile (`crate::ip_stack::IpDriver`) and in a
//! closed set's cell (`crate::ip_link::IpLink`). A datagram socket's link ([`DatagramFlow`]) and
//! a stream's ([`StreamFlow`], under its framing: zenoh's length or a WebSocket's frame) are its
//! two flows, and every call of the session's traits is answered by the flow the link was made
//! with.

use core::cell::Cell;
use core::mem::MaybeUninit;

use wz_session_core::byte_cells::CellFlag;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::link::{
    BoxedLinkDriver, LinkEnds, LinkSendOutcome, LostCause, RoomAnswer, RoomWait, TxSlot,
    TxSlotGrant,
};
#[cfg(feature = "alloc")]
use wz_session_core::link::{LinkSubject, RxFrame};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

use crate::erased_socket::SocketFault;
use crate::session_drive::SessionDatagramLink;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::WaitOn;
use crate::stream_link::StreamFlow;
use crate::udp_link::DatagramFlow;

/// The discriminant of [`LinkBody::Datagram`].
const DATAGRAM: u8 = 0;
/// The discriminant of [`LinkBody::Stream`].
const STREAM: u8 = 1;

/// A session's link over one platform socket, its buffers in regions of flags `C`: a datagram
/// socket's or a stream's, as the stack that made it opened it.
///
/// Laid out by its primitive representation (`repr(u8)`): each variant is a C struct of the tag
/// and the variant's flow, so a link is written where the cell or the slot that keeps it lies
/// ([`Self::datagram_in`], [`Self::stream_in`]) rather than built in a frame and moved there.
// The flows differ in size; clippy weighs that as a large difference. Boxing either would put the
// link on a heap the slot profile does not have.
#[allow(clippy::large_enum_variant)]
#[repr(u8)]
pub enum LinkBody<C: CellFlag = Cell<bool>> {
    /// A link over a datagram socket, bound to one peer.
    Datagram(DatagramFlow<C>) = DATAGRAM,
    /// A link over a connected stream, under its framing.
    Stream(StreamFlow<C>) = STREAM,
}

impl<C: CellFlag> From<DatagramFlow<C>> for LinkBody<C> {
    fn from(flow: DatagramFlow<C>) -> Self {
        Self::Datagram(flow)
    }
}

impl<C: CellFlag> From<StreamFlow<C>> for LinkBody<C> {
    fn from(flow: StreamFlow<C>) -> Self {
        Self::Stream(flow)
    }
}

/// Every call of the link, answered by the flow it was made with.
macro_rules! on_flow {
    ($self:ident, $flow:ident => $body:expr) => {
        match $self {
            LinkBody::Datagram($flow) => $body,
            LinkBody::Stream($flow) => $body,
        }
    };
}

impl<C: CellFlag> LinkBody<C> {
    /// The datagram link `make` writes in `place`, where the link stays, and lent: a stack that
    /// opens the link in a cell or a slot writes it there. `place` is overwritten without dropping
    /// what it held.
    pub fn datagram_in(
        place: &mut MaybeUninit<Self>,
        make: impl FnOnce(&mut MaybeUninit<DatagramFlow<C>>) -> &mut DatagramFlow<C>,
    ) -> &mut Self {
        // SAFETY: `DATAGRAM` is the discriminant of the variant whose field is a
        // `DatagramFlow<C>`, and `make` leaves a whole one at the place it is handed (its type).
        unsafe { write_tagged(place, DATAGRAM, make) }
    }

    /// [`Self::datagram_in`] for the stream link `make` writes.
    pub fn stream_in(
        place: &mut MaybeUninit<Self>,
        make: impl FnOnce(&mut MaybeUninit<StreamFlow<C>>) -> &mut StreamFlow<C>,
    ) -> &mut Self {
        // SAFETY: `STREAM` is the discriminant of the variant whose field is a `StreamFlow<C>`,
        // and `make` leaves a whole one at the place it is handed (its type).
        unsafe { write_tagged(place, STREAM, make) }
    }

    /// The same link, waited on by its owner when its socket can be
    /// ([`SessionDatagramLink::input_wait`]).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.wait_by_owner();
        self
    }

    /// [`Self::waited_by_owner`] where the link lies.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub fn wait_by_owner(&mut self) {
        on_flow!(self, flow => flow.wait_by_owner())
    }

    /// The failure the socket reported first, the one that ended the link, if it has failed.
    pub fn error(&self) -> Option<SocketFault> {
        match self {
            LinkBody::Datagram(flow) => flow.rx_error(),
            LinkBody::Stream(flow) => flow.error(),
        }
    }

    /// The link's receive buffer and the book of its slots, as a closed set's link asks of them
    /// (`crate::ip_link::IpLink`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn stores(
        &self,
    ) -> crate::link_storage::LinkStores<
        '_,
        crate::link_storage::RxRegion<C>,
        crate::link_storage::TxRegion<C>,
    > {
        on_flow!(self, flow => flow.stores())
    }

    /// `sent`, what the copying send answered for a frame of this link handed over as bytes,
    /// checked as the flow's own send checks it: a closed set's link sends through its own type
    /// (`crate::ip_link::IpLink`), so the flow's table is not built for the send.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn checked_copy(&self, sent: LinkSendOutcome) -> LinkSendOutcome {
        match self {
            LinkBody::Datagram(flow) => flow.check_copied(sent),
            LinkBody::Stream(flow) => flow.copied(sent),
        }
    }
}

/// The variant `tag` of the `repr(u8)` enum `E` written in `place`: its field, a `V`, by
/// `make`, where the field lies, then its tag.
///
/// # Safety
/// `E` is a `repr(u8)` enum whose variant `tag` has one field, of type `V`, and `make` leaves a
/// whole `V` at the place it is handed.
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

impl<C: CellFlag> BoxedLinkDriver for LinkBody<C> {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        on_flow!(self, flow => flow.send_blocking(bytes, reliability))
    }

    // Forwarded, or every session over this link would find room on a stream that has none.
    fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        on_flow!(self, flow => flow.wait_for_room(priority, wait))
    }

    fn tx_slot_acquire(&self, want: usize, priority: Priority) -> Option<TxSlotGrant> {
        on_flow!(self, flow => flow.tx_slot_acquire(want, priority))
    }

    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        on_flow!(self, flow => flow.tx_slot_storage(slot))
    }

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

    fn tx_slot_abort(&self, slot: TxSlot) {
        on_flow!(self, flow => flow.tx_slot_abort(slot))
    }

    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_spare(&self) -> bool {
        on_flow!(self, flow => flow.tx_slot_spare())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_claimable(&self) -> bool {
        on_flow!(self, flow => flow.tx_slot_claimable())
    }

    fn open_blocking(&self) {
        on_flow!(self, flow => flow.open_blocking())
    }

    fn close_blocking(&self) {
        on_flow!(self, flow => flow.close_blocking())
    }

    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        on_flow!(self, flow => flow.link_ends())
    }

    #[cfg(feature = "alloc")]
    fn link_subject(&self) -> Option<&LinkSubject> {
        on_flow!(self, flow => flow.link_subject())
    }

    fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        on_flow!(self, flow => flow.peer_credential_zid())
    }

    fn batch_length_prefixed(&self) -> bool {
        on_flow!(self, flow => flow.batch_length_prefixed())
    }

    fn link_mtu(&self) -> usize {
        on_flow!(self, flow => flow.link_mtu())
    }

    fn link_rx_capacity(&self) -> usize {
        on_flow!(self, flow => flow.link_rx_capacity())
    }
}

impl<C: CellFlag> SessionDatagramLink for LinkBody<C> {
    fn service(&self) {
        on_flow!(self, flow => flow.service())
    }

    fn service_within(&self, max_wait_ms: u64) {
        on_flow!(self, flow => flow.service_within(max_wait_ms))
    }

    fn uses_wake_budget(&self) -> bool {
        on_flow!(self, flow => flow.uses_wake_budget())
    }

    #[cfg(feature = "alloc")]
    fn try_recv(&self) -> Option<RxFrame> {
        on_flow!(self, flow => flow.try_recv())
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        on_flow!(self, flow => flow.recv_with(f))
    }

    fn lost(&self) -> Option<LostCause> {
        on_flow!(self, flow => flow.lost())
    }

    fn take_rx_dropped(&self) -> usize {
        on_flow!(self, flow => flow.take_rx_dropped())
    }

    fn holds_input(&self) -> bool {
        on_flow!(self, flow => flow.holds_input())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        on_flow!(self, flow => flow.waits_for_buffer())
    }

    fn owes_write(&self) -> bool {
        on_flow!(self, flow => flow.owes_write())
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        on_flow!(self, flow => flow.owes_write_if_free())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn write_owed_now(&self) {
        on_flow!(self, flow => flow.write_owed_now())
    }

    fn keeps_input(&self) -> bool {
        on_flow!(self, flow => flow.keeps_input())
    }

    fn keep(&self) {
        on_flow!(self, flow => flow.keep())
    }

    fn lends_until_next_receive(&self) -> bool {
        on_flow!(self, flow => flow.lends_until_next_receive())
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<WaitOn> {
        on_flow!(self, flow => flow.input_wait())
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn room_wait(&self) -> Option<WaitOn> {
        on_flow!(self, flow => flow.room_wait())
    }
}

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
mod tests;
