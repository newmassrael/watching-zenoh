// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links a heap profile's IP stack opens ([`crate::ip_stack::IpLinks`]) as one closed type,
//! [`IpLink`]: a sum over the stack's protocols, each link placed in its cell as one of its
//! variants. Where nothing adds a link to the stack's set, the session reads the link as this type
//! and calls a link's methods with a tag test and the variant's body, not through a table
//! ([`ClosedSet`]), and its actions send through it so too; where a stack wrapping this one adds
//! links of its own, the session reads and sends through each link behind its variant's tables, as
//! one of an open set ([`OpenSet`]). Either way what a face keeps to wait on the link reads it
//! behind a table.
//!
//! A closed set may add links the stack does not open (`ClosedSet<X, K>`, the variant
//! [`IpLink::Added`], an [`AddedLink`]): the one kind its composer makes and places itself
//! ([`HoldsLink`]), and the kinds the stacks wrapping it make (`ws/`, `serial/`, `unixpipe/`,
//! [`PlacesLink`]), whose sends then go through the stack's one type as the stack's links' do, so a
//! build holds one instance of the walk a session sends with. A set that adds none names [`NoLink`]
//! and [`NoKinds`], which no link can be, and the variant costs such a build nothing.

use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::link::{
    BoxedLinkDriver, LinkEnds, LinkSendOutcome, LinkSubject, LostCause, RoomAnswer, RoomWait,
    RxFrame, TxSlot, TxSlotGrant,
};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

use crate::ip_stack::heap_link;
use crate::link_cells::{CellOwner, CellRc, CellRef, CountKind, HeapCells};
use crate::link_storage::{LinkStores, RxOf, TxOf, TxStore};
use crate::session_drive::{
    CountedHandles, HeldLink, HoldsLink, InputWaiter, LinkOpenError, OpenedLink, OwnedHandles,
    SessionDatagramLink, SessionLinks, SharedPump, WaitOn,
};
use crate::stream_link::{StreamLink, StreamSocket};
#[cfg(feature = "udp-listen")]
use crate::udp_link::LinkSocket;
use crate::udp_link::{DatagramSocket, UdpDriver};

/// The discriminant of [`IpLink::Udp`].
const UDP: u8 = 0;
/// The discriminant of [`IpLink::Tcp`].
const TCP: u8 = 1;
/// The discriminant of [`IpLink::Tls`].
const TLS: u8 = 2;
/// The discriminant of [`IpLink::Added`].
const ADDED: u8 = 3;

/// A `udp/` link of [`IpLink`]: a dial's or an acceptor's over a socket of its own.
#[cfg(not(feature = "udp-listen"))]
pub type UdpOf<U, N, W> = UdpDriver<U, RxOf<N>, TxOf<N>, W>;

/// A `udp/` link of [`IpLink`] in a build that listens on `udp/`: a dial's or an acceptor's
/// over a socket of its own, or a port's peer's over its share of the port, each held as a
/// [`LinkSocket`], so the driver is one body for both kinds and a port's peer is no variant of its
/// own. A share is over the memory the ports of the kind `N` keep (`CountKind::Ports`).
#[cfg(feature = "udp-listen")]
pub type UdpOf<U, N, W> = UdpDriver<
    LinkSocket<U, <N as CountKind>::Shared, <N as CountKind>::Ports>,
    RxOf<N>,
    TxOf<N>,
    W,
>;

/// A stream link over `S` of [`IpLink`]: a `tcp/` link over the plain streams, a `tls/` one over
/// the secure channels.
pub type StreamOf<S, N, W> = <S as StreamSocket>::Link<RxOf<N>, TxOf<N>, W>;

/// A link of an IP stack over the datagram sockets `U`, the plain streams `S` and the secure
/// channels `T`, counted as `N` counts a session's handles and waited for by `W`: the variant is
/// the protocol its dial or its port named, or the one kind of link `X` the set it is read
/// through adds beside the stack's ([`Self::Added`]). One value in one cell, so a stack's links
/// are one type and one table of each trait where they are read behind one.
///
/// Laid out by its primitive representation (`repr(u8)`): each variant is a C struct of the tag
/// and the variant's field, so the field of a variant of type `V` lies `align_of::<V>()` bytes
/// past the start, which is what lets a link be written where its cell holds it rather than built
/// in a frame and moved there.
// The variants differ in size as their drivers do, and a stack that carries no secure channel has
// a `tls/` variant of no size; clippy weighs that as a large difference. Boxing the larger variant
// would put each link on the heap a second time, beside the cell the session lent it.
#[allow(clippy::large_enum_variant)]
#[repr(u8)]
pub enum IpLink<U, S, T, N, W, X = NoLink>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
{
    /// A `udp/` link a dial or a port's acceptor opened, or, in a build that listens on `udp/`,
    /// the link of a peer a port told apart from the others.
    Udp(UdpOf<U, N, W>) = UDP,
    /// A `tcp/` link.
    Tcp(StreamOf<S, N, W>) = TCP,
    /// A `tls/` link: the stream link over a secure channel.
    Tls(StreamOf<T, N, W>) = TLS,
    /// A link the stack does not open, of the kind the set it is read through adds
    /// ([`LinkSet::Added`]): made and placed by the set's composer ([`HoldsLink::hold`]), never
    /// one where the set adds [`NoLink`].
    Added(X) = ADDED,
}

/// The stores of a link of a closed set: a variant of the stack's own, whose receive buffer and
/// book of slots a datagram link and a stream link keep alike, or the link the set adds, which
/// answers for its own.
enum Stores<'a, B, T: TxStore, X> {
    /// A link the stack opened.
    Own(LinkStores<'a, B, T>),
    /// The link the set adds.
    Added(&'a X),
}

/// Every method of the link, answered by the variant it is.
macro_rules! on_variant {
    ($self:ident, $link:ident => $body:expr) => {
        match $self {
            IpLink::Udp($link) => $body,
            IpLink::Tcp($link) => $body,
            IpLink::Tls($link) => $body,
            IpLink::Added($link) => $body,
        }
    };
}

impl<U, S, T, N, W, X> IpLink<U, S, T, N, W, X>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
{
    /// The `udp/` link `make` writes in a cell of `cells` (the heap's when none is lent), as the
    /// set `F` hands it to the session: refused [`LinkOpenError::Unsupported`] when `fits` says the
    /// rows of the build do not name both its ends, [`LinkOpenError::Exhausted`] past the cells.
    #[inline]
    pub(crate) fn open_udp<F: LinkSet<N>>(
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(&mut MaybeUninit<UdpOf<U, N, W>>) -> &mut UdpOf<U, N, W>,
    ) -> Result<OpenedLink<F::Pump<Self>, N>, LinkOpenError> {
        // SAFETY: `UDP` is the discriminant of the variant whose field is a `UdpOf`.
        unsafe { Self::open_as::<_, F>(cells, fits, UDP, make) }
    }

    /// [`Self::open_udp`] for a `tcp/` link.
    #[inline]
    pub(crate) fn open_tcp<F: LinkSet<N>>(
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(&mut MaybeUninit<StreamOf<S, N, W>>) -> &mut StreamOf<S, N, W>,
    ) -> Result<OpenedLink<F::Pump<Self>, N>, LinkOpenError> {
        // SAFETY: `TCP` is the discriminant of the variant whose field is a `StreamOf<S>`.
        unsafe { Self::open_as::<_, F>(cells, fits, TCP, make) }
    }

    /// [`Self::open_udp`] for a `tls/` link.
    #[inline]
    pub(crate) fn open_tls<F: LinkSet<N>>(
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(&mut MaybeUninit<StreamOf<T, N, W>>) -> &mut StreamOf<T, N, W>,
    ) -> Result<OpenedLink<F::Pump<Self>, N>, LinkOpenError> {
        // SAFETY: `TLS` is the discriminant of the variant whose field is a `StreamOf<T>`.
        unsafe { Self::open_as::<_, F>(cells, fits, TLS, make) }
    }

    /// The link `make` writes as the variant `tag` in a claimed cell, and the two handles the
    /// session holds it by, the sink its actions send through and the pump, as the set `F` hands
    /// the link on. A link refused is never made, and what `make` would have made it of is let go
    /// of where it lies.
    ///
    /// # Safety
    /// `tag` is the discriminant of the variant whose field is a `V`, and `make` leaves a whole `V`
    /// at the place it is handed, which is what the makers of a driver in place do.
    #[inline]
    unsafe fn open_as<V, F>(
        cells: &N::Cells,
        fits: bool,
        tag: u8,
        make: impl FnOnce(&mut MaybeUninit<V>) -> &mut V,
    ) -> Result<OpenedLink<F::Pump<Self>, N>, LinkOpenError>
    where
        V: BoxedLinkDriver + SessionDatagramLink + 'static,
        F: LinkSet<N>,
    {
        let whole = heap_link::<Self, N>(cells, fits)?
            // SAFETY: the caller's contract, which is this call's.
            .made(|place| unsafe { Self::write_variant(place, tag, make) })?;
        Ok(F::opened(whole, |whole| {
            // SAFETY: the cell holds the variant `tag`, whose field is a `V` at that place.
            OpenedLink::behind_tables(unsafe { Self::variant::<V>(whole) })
        }))
    }

    /// The variant `tag` written in `place`: its field by `make`, where the field lies, then its tag.
    ///
    /// # Safety
    /// As [`Self::open_as`].
    unsafe fn write_variant<V>(
        place: &mut MaybeUninit<Self>,
        tag: u8,
        make: impl FnOnce(&mut MaybeUninit<V>) -> &mut V,
    ) -> &mut Self {
        // SAFETY: the caller's contract, which is this call's.
        unsafe { write_tagged(place, tag, make) }
    }

    /// `whole` as a handle on the field of its variant, a `V`: the cell is still given back by
    /// the last handle on either, which drops the link whole.
    ///
    /// # Safety
    /// The variant the cell holds has a field of type `V`.
    unsafe fn variant<V>(whole: CellRc<Self, N>) -> CellRc<V, N> {
        // SAFETY: the caller's contract: the field lies `align_of::<V>()` bytes into the link
        // (`write_tagged`), as long as the link does.
        unsafe { whole.part(|link| field_of::<Self, V>(link)) }
    }

    /// [`Self::variant`] for a reference that counts nothing, read while the link's owner lives.
    ///
    /// # Safety
    /// The variant the cell holds has a field of type `V`.
    unsafe fn variant_ref<V>(whole: CellRef<Self, N>) -> CellRef<V, N> {
        // SAFETY: the caller's contract: the field lies `align_of::<V>()` bytes into the link
        // (`write_tagged`), as long as the link does.
        unsafe { whole.part(|link| field_of::<Self, V>(link)) }
    }
}

/// The variant `tag` of the `repr(u8)` enum `E` written in `place`: its field, a `V`, by
/// `make`, where the field lies, then its tag.
///
/// # Safety
/// `E` is a `repr(u8)` enum whose variant `tag` has one field, of type `V`, and `make` leaves a
/// whole `V` at the place it is handed.
unsafe fn write_tagged<E, V>(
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

/// Where the field of a variant of the `repr(u8)` enum `whole` points at lies, a `V`
/// (`write_tagged`).
///
/// # Safety
/// The variant `whole` holds has one field, of type `V`.
unsafe fn field_of<E, V>(whole: NonNull<E>) -> NonNull<V> {
    // SAFETY: the caller's contract: the field lies `align_of::<V>()` bytes into the value, which
    // is not null, so neither is the field.
    unsafe {
        NonNull::new_unchecked(
            whole
                .as_ptr()
                .cast::<u8>()
                .add(core::mem::align_of::<V>())
                .cast::<V>(),
        )
    }
}

impl<U, S, T, N, W, X> IpLink<U, S, T, N, W, X>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
{
    /// The link's stores, as its variant keeps them: what the questions both kinds of link answer
    /// alike read, after the tag picks the variant, in one body.
    #[inline]
    fn stores(&self) -> Stores<'_, RxOf<N>, TxOf<N>, X> {
        match self {
            IpLink::Udp(link) => Stores::Own(link.stores()),
            IpLink::Tcp(link) => Stores::Own(link.stores()),
            IpLink::Tls(link) => Stores::Own(link.stores()),
            IpLink::Added(link) => Stores::Added(link),
        }
    }
}

// Inline, every entry: the session's walk of a link's input (its turn, the read, the take of what
// was read) reaches these at each message received, where a call would be paid per message; the
// copy the table a face reads the link behind holds is not on that walk.
impl<U, S, T, N, W, X> SessionDatagramLink for IpLink<U, S, T, N, W, X>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
{
    fn service(&self) {
        on_variant!(self, link => link.service())
    }

    fn service_within(&self, max_wait_ms: u64) {
        on_variant!(self, link => link.service_within(max_wait_ms))
    }

    fn uses_wake_budget(&self) -> bool {
        on_variant!(self, link => link.uses_wake_budget())
    }

    fn try_recv(&self) -> Option<RxFrame> {
        on_variant!(self, link => link.try_recv())
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        on_variant!(self, link => link.recv_with(f))
    }

    fn lost(&self) -> Option<LostCause> {
        on_variant!(self, link => link.lost())
    }

    fn take_rx_dropped(&self) -> usize {
        on_variant!(self, link => link.take_rx_dropped())
    }

    fn holds_input(&self) -> bool {
        on_variant!(self, link => link.holds_input())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        match self.stores() {
            Stores::Own(stores) => stores.waits_for_buffer(),
            Stores::Added(link) => link.waits_for_buffer(),
        }
    }

    fn owes_write(&self) -> bool {
        on_variant!(self, link => link.owes_write())
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        on_variant!(self, link => link.owes_write_if_free())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn write_owed_now(&self) {
        on_variant!(self, link => link.write_owed_now())
    }

    fn keeps_input(&self) -> bool {
        on_variant!(self, link => link.keeps_input())
    }

    fn keep(&self) {
        on_variant!(self, link => link.keep())
    }

    fn lends_until_next_receive(&self) -> bool {
        on_variant!(self, link => link.lends_until_next_receive())
    }

    fn input_wait(&self) -> Option<WaitOn> {
        on_variant!(self, link => link.input_wait())
    }

    fn room_wait(&self) -> Option<WaitOn> {
        on_variant!(self, link => link.room_wait())
    }
}

/// The sends of the link, answered by the variant it is: the methods any variant states for
/// itself, as [`crate::ip_stack::IpDriver`] answers them, the rest the trait's own.
// Each entry is out of line: a session sends through the link from many places (every lease it
// lets go of gives its slot back here) and reads its ends, its bounds and its close where it sets
// it up or ends it, none of them on the walk of its input, and each carries a call instead of the
// test and both variants. Left inline are the entries whose answer is the variant's alone.
impl<U, S, T, N, W, X> BoxedLinkDriver for IpLink<U, S, T, N, W, X>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
{
    // The copying send over the link's own type (`crate::link_storage::send_copied`), not the
    // variant's: the slot entries are reached as this type's, and no table of a variant is built
    // for the send. Each variant checks the answer as its own send would.
    // A link the set adds sends as it sends itself: a serial line's frames its bytes, which no
    // slot of the walk would.
    #[inline(never)]
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        if let IpLink::Added(link) = self {
            return link.send_blocking(bytes, reliability);
        }
        let sent = crate::link_storage::send_copied(self, bytes, reliability, Priority::DEFAULT);
        match self {
            IpLink::Udp(link) => link.check_copied(sent),
            IpLink::Tcp(link) => link.copied(sent),
            IpLink::Tls(link) => link.copied(sent),
            IpLink::Added(_) => sent,
        }
    }

    // Forwarded, or every session over this link would find room on a stream that has none.
    #[inline(never)]
    fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        on_variant!(self, link => link.wait_for_room(priority, wait))
    }

    #[inline(never)]
    fn tx_slot_acquire(&self, want: usize, priority: Priority) -> Option<TxSlotGrant> {
        on_variant!(self, link => link.tx_slot_acquire(want, priority))
    }

    #[inline(never)]
    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        match self.stores() {
            Stores::Own(stores) => stores.storage(slot),
            Stores::Added(link) => link.tx_slot_storage(slot),
        }
    }

    #[inline(never)]
    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        on_variant!(self, link => link.tx_slot_send(slot, start, len, reliability, priority))
    }

    #[inline(never)]
    fn tx_slot_abort(&self, slot: TxSlot) {
        on_variant!(self, link => link.tx_slot_abort(slot))
    }

    #[cfg(feature = "session-unicast-accept")]
    #[inline(never)]
    fn tx_slot_spare(&self) -> bool {
        match self.stores() {
            Stores::Own(stores) => stores.spare(),
            Stores::Added(link) => link.tx_slot_spare(),
        }
    }

    #[cfg(feature = "session-unicast-accept")]
    #[inline(never)]
    fn tx_slot_claimable(&self) -> bool {
        match self.stores() {
            Stores::Own(stores) => stores.claimable(),
            Stores::Added(link) => link.tx_slot_claimable(),
        }
    }

    fn open_blocking(&self) {
        on_variant!(self, link => link.open_blocking())
    }

    #[inline(never)]
    fn close_blocking(&self) {
        on_variant!(self, link => link.close_blocking())
    }

    #[inline(never)]
    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        on_variant!(self, link => link.link_ends())
    }

    #[inline(never)]
    fn link_subject(&self) -> Option<&LinkSubject> {
        on_variant!(self, link => link.link_subject())
    }

    #[inline(never)]
    fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        on_variant!(self, link => link.peer_credential_zid())
    }

    fn batch_length_prefixed(&self) -> bool {
        on_variant!(self, link => link.batch_length_prefixed())
    }

    #[inline(never)]
    fn link_mtu(&self) -> usize {
        on_variant!(self, link => link.link_mtu())
    }

    #[inline(never)]
    fn link_rx_capacity(&self) -> usize {
        on_variant!(self, link => link.link_rx_capacity())
    }
}

/// A link of the kind its composer adds is held as the added variant's held kind, in a cell of the
/// heap, written where it lies as a stack's link is in its cell, and handed back as the whole link
/// the session sends through and as a handle on the held link, which the composer reads it by.
#[cfg(any(feature = "ws", feature = "serial", feature = "unixpipe"))]
impl<U, S, T, N, W, X, K> HoldsLink<X, N> for IpLink<U, S, T, N, W, AddedLink<X, K>>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: AddedKinds,
{
    fn hold(link: X) -> Option<HeldLink<Self, X, N>> {
        let whole = CellRc::<Self, N>::claim_of(&HeapCells)?
            // SAFETY: `ADDED` is the discriminant of the variant whose field is an `AddedLink`,
            // `HELD` that of its variant whose field is an `X`, and the maker leaves a whole `X`
            // at the place it is handed.
            .made(|place| unsafe {
                Self::write_variant::<AddedLink<X, K>>(place, ADDED, |added| {
                    write_tagged(added, HELD, |field| field.write(link))
                })
            })?;
        // SAFETY: the cell was made just now, and `whole` is its one handle.
        let owner = unsafe { CellOwner::of_only_unchecked(whole) };
        // SAFETY: the cell holds the variant `ADDED`, whose field is an `AddedLink` holding the
        // variant `HELD`, whose field is an `X`.
        let held = unsafe {
            Self::variant_ref::<AddedLink<X, K>>(owner.reference())
                .part(|added| field_of::<AddedLink<X, K>, X>(added))
        };
        Some((owner, held))
    }
}

/// A link of the kind its composer adds is held as the added variant itself where the build has no
/// wrapping stack's kind ([`ClosedSet`]), in a cell of the heap, written where it lies as a
/// stack's link is in its cell, and handed back as the whole link the session sends through and as
/// a handle on the variant's field, which the composer reads it by.
#[cfg(not(any(feature = "ws", feature = "serial", feature = "unixpipe")))]
impl<U, S, T, N, W, X> HoldsLink<X, N> for IpLink<U, S, T, N, W, X>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
{
    fn hold(link: X) -> Option<HeldLink<Self, X, N>> {
        let whole = CellRc::<Self, N>::claim_of(&HeapCells)?
            // SAFETY: `ADDED` is the discriminant of the variant whose field is an `X`, and the
            // maker leaves a whole `X` at the place it is handed.
            .made(|place| unsafe {
                Self::write_variant::<X>(place, ADDED, |field| field.write(link))
            })?;
        // SAFETY: the cell was made just now, and `whole` is its one handle.
        let owner = unsafe { CellOwner::of_only_unchecked(whole) };
        // SAFETY: the cell holds the variant `ADDED`, whose field is an `X`.
        let added = unsafe { Self::variant_ref::<X>(owner.reference()) };
        Some((owner, added))
    }
}

/// The kind of link a set that adds none to its stack's names ([`LinkSet::Added`]): no value of
/// it can be made, so [`IpLink::Added`] over it is no link a stack holds, and every match of a
/// link's variant drops its arm.
#[derive(Debug)]
pub enum NoLink {}

impl SessionDatagramLink for NoLink {
    fn service(&self) {
        match *self {}
    }

    fn try_recv(&self) -> Option<RxFrame> {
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

/// The discriminant of [`AddedLink::Held`].
const HELD: u8 = 0;
/// The discriminant of [`AddedLink::Ws`].
#[cfg(feature = "ws")]
pub(crate) const WS: u8 = 1;
/// The discriminant of [`AddedLink::Serial`].
#[cfg(feature = "serial")]
pub(crate) const SERIAL: u8 = 2;
/// The discriminant of [`AddedLink::Pipe`].
#[cfg(feature = "unixpipe")]
pub(crate) const PIPE: u8 = 3;
/// The discriminant of [`AddedLink::Unmade`].
const UNMADE: u8 = 4;

/// The kinds of link that the stacks wrapping an IP stack add beside its own, each the build's
/// one type of its kind: a `ws/` link, a serial line's, a named FIFO pair's. A kind the build has
/// no feature for is no type at all, and a closed set over [`NoKinds`] adds none.
pub trait AddedKinds: 'static {
    /// The `ws/` link the build's WebSocket links make (`crate::ws_link`).
    #[cfg(feature = "ws")]
    type Ws: SessionDatagramLink + BoxedLinkDriver + 'static;
    /// The `serial/` link the build's serial links make (`crate::serial_link`).
    #[cfg(feature = "serial")]
    type Serial: SessionDatagramLink + BoxedLinkDriver + 'static;
    /// The `unixpipe/` link the build's unixpipe links make (`crate::unixpipe_link`).
    #[cfg(feature = "unixpipe")]
    type Pipe: SessionDatagramLink + BoxedLinkDriver + 'static;
}

/// What a set of kinds names its three kinds by, holding none of them: a function that would make
/// them, so the set is `Send`, `Sync` and covariant whatever the kinds are.
type NamesKinds<Ws, Serial, Pipe> = PhantomData<fn() -> (Ws, Serial, Pipe)>;

/// The kinds a closed set adds: `Ws`, `Serial` and `Pipe`, each [`NoLink`] where the build's
/// wrapping stacks add no link of that kind.
#[derive(Debug, Clone, Copy, Default)]
pub struct Kinds<Ws = NoLink, Serial = NoLink, Pipe = NoLink>(NamesKinds<Ws, Serial, Pipe>);

impl<Ws, Serial, Pipe> AddedKinds for Kinds<Ws, Serial, Pipe>
where
    Ws: SessionDatagramLink + BoxedLinkDriver + 'static,
    Serial: SessionDatagramLink + BoxedLinkDriver + 'static,
    Pipe: SessionDatagramLink + BoxedLinkDriver + 'static,
{
    #[cfg(feature = "ws")]
    type Ws = Ws;
    #[cfg(feature = "serial")]
    type Serial = Serial;
    #[cfg(feature = "unixpipe")]
    type Pipe = Pipe;
}

/// The kinds a closed set adds where no stack wraps the IP stack's.
pub type NoKinds = Kinds;

/// A link of a closed set that its stack does not open ([`IpLink::Added`]): the one kind its
/// composer makes and places itself (`Held`, a group's driver, [`HoldsLink`]), or a link one of the
/// stacks wrapping it makes (`Ws`, `Serial`, `Pipe`, [`PlacesLink`]). Laid out as [`IpLink`] is,
/// so it is written where its cell holds it. Over [`NoLink`] and [`NoKinds`] it is no link at all.
#[repr(u8)]
pub enum AddedLink<X, K: AddedKinds> {
    /// The kind the set's composer holds.
    Held(X) = HELD,
    /// A `ws/` link.
    #[cfg(feature = "ws")]
    Ws(K::Ws) = WS,
    /// A `serial/` link.
    #[cfg(feature = "serial")]
    Serial(K::Serial) = SERIAL,
    /// A `unixpipe/` link.
    #[cfg(feature = "unixpipe")]
    Pipe(K::Pipe) = PIPE,
    /// No link: what names the kinds where the build makes none of them, which no value is.
    Unmade(core::convert::Infallible, PhantomData<fn() -> K>) = UNMADE,
}

/// Every method of an added link, answered by the kind it is.
macro_rules! on_added {
    ($self:ident, $link:ident => $body:expr) => {
        match $self {
            AddedLink::Held($link) => $body,
            #[cfg(feature = "ws")]
            AddedLink::Ws($link) => $body,
            #[cfg(feature = "serial")]
            AddedLink::Serial($link) => $body,
            #[cfg(feature = "unixpipe")]
            AddedLink::Pipe($link) => $body,
            AddedLink::Unmade(never, _) => match *never {},
        }
    };
}

impl<X, K> SessionDatagramLink for AddedLink<X, K>
where
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: AddedKinds,
{
    fn service(&self) {
        on_added!(self, link => link.service())
    }

    fn service_within(&self, max_wait_ms: u64) {
        on_added!(self, link => link.service_within(max_wait_ms))
    }

    fn uses_wake_budget(&self) -> bool {
        on_added!(self, link => link.uses_wake_budget())
    }

    fn try_recv(&self) -> Option<RxFrame> {
        on_added!(self, link => link.try_recv())
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        on_added!(self, link => link.recv_with(f))
    }

    fn lost(&self) -> Option<LostCause> {
        on_added!(self, link => link.lost())
    }

    fn take_rx_dropped(&self) -> usize {
        on_added!(self, link => link.take_rx_dropped())
    }

    fn holds_input(&self) -> bool {
        on_added!(self, link => link.holds_input())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        on_added!(self, link => link.waits_for_buffer())
    }

    fn owes_write(&self) -> bool {
        on_added!(self, link => link.owes_write())
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        on_added!(self, link => link.owes_write_if_free())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn write_owed_now(&self) {
        on_added!(self, link => link.write_owed_now())
    }

    fn keeps_input(&self) -> bool {
        on_added!(self, link => link.keeps_input())
    }

    fn keep(&self) {
        on_added!(self, link => link.keep())
    }

    fn lends_until_next_receive(&self) -> bool {
        on_added!(self, link => link.lends_until_next_receive())
    }

    fn input_wait(&self) -> Option<WaitOn> {
        on_added!(self, link => link.input_wait())
    }

    fn room_wait(&self) -> Option<WaitOn> {
        on_added!(self, link => link.room_wait())
    }
}

impl<X, K> BoxedLinkDriver for AddedLink<X, K>
where
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: AddedKinds,
{
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        on_added!(self, link => link.send_blocking(bytes, reliability))
    }

    fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        on_added!(self, link => link.wait_for_room(priority, wait))
    }

    fn tx_slot_acquire(&self, want: usize, priority: Priority) -> Option<TxSlotGrant> {
        on_added!(self, link => link.tx_slot_acquire(want, priority))
    }

    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        on_added!(self, link => link.tx_slot_storage(slot))
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        on_added!(self, link => link.tx_slot_send(slot, start, len, reliability, priority))
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        on_added!(self, link => link.tx_slot_abort(slot))
    }

    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_spare(&self) -> bool {
        on_added!(self, link => link.tx_slot_spare())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_claimable(&self) -> bool {
        on_added!(self, link => link.tx_slot_claimable())
    }

    fn open_blocking(&self) {
        on_added!(self, link => link.open_blocking())
    }

    fn close_blocking(&self) {
        on_added!(self, link => link.close_blocking())
    }

    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        on_added!(self, link => link.link_ends())
    }

    fn link_subject(&self) -> Option<&LinkSubject> {
        on_added!(self, link => link.link_subject())
    }

    fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        on_added!(self, link => link.peer_credential_zid())
    }

    fn batch_length_prefixed(&self) -> bool {
        on_added!(self, link => link.batch_length_prefixed())
    }

    fn link_mtu(&self) -> usize {
        on_added!(self, link => link.link_mtu())
    }

    fn link_rx_capacity(&self) -> usize {
        on_added!(self, link => link.link_rx_capacity())
    }
}

/// A kind of link a wrapping stack makes beside an IP stack's own ([`PlacesLink`]): the type of
/// its driver, named by a marker of the kind so the kinds of one set are told apart by type.
pub trait AddedKind {
    /// The kind's driver.
    type Driver: SessionDatagramLink + BoxedLinkDriver + 'static;
}

/// The `ws/` kind, its driver `V`.
#[cfg(feature = "ws")]
pub struct WsKind<V>(PhantomData<fn() -> V>);

#[cfg(feature = "ws")]
impl<V: SessionDatagramLink + BoxedLinkDriver + 'static> AddedKind for WsKind<V> {
    type Driver = V;
}

/// The `serial/` kind, its driver `V`.
#[cfg(feature = "serial")]
pub struct SerialKind<V>(PhantomData<fn() -> V>);

#[cfg(feature = "serial")]
impl<V: SessionDatagramLink + BoxedLinkDriver + 'static> AddedKind for SerialKind<V> {
    type Driver = V;
}

/// The `unixpipe/` kind, its driver `V`.
#[cfg(feature = "unixpipe")]
pub struct PipeKind<V>(PhantomData<fn() -> V>);

#[cfg(feature = "unixpipe")]
impl<V: SessionDatagramLink + BoxedLinkDriver + 'static> AddedKind for PipeKind<V> {
    type Driver = V;
}

/// A stack that places a link of the kind `K` that a stack wrapping it makes, in a cell of the
/// session's table, as one of its own links: as its closed type's added variant where its set is
/// closed over the kind, behind the link's tables where its set is open. The wrapping stack makes
/// the link where the cell holds it, steps it there through [`Self::driver`] (a handshake before
/// the link is the session's) and hands it to the session as [`Self::opened`] hands it.
pub trait PlacesLink<K: AddedKind, N: CountKind>: SessionLinks<N> {
    /// The link as the wrapping stack holds it until it is the session's: a handle on its cell.
    type Placed;

    /// The link `make` writes in a cell of `cells`: refused [`LinkOpenError::Unsupported`] when
    /// `fits` says the rows of the build do not name both its ends, [`LinkOpenError::Exhausted`]
    /// past the cells.
    fn place(
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(&mut MaybeUninit<K::Driver>) -> &mut K::Driver,
    ) -> Result<Self::Placed, LinkOpenError>;

    /// The placed link's driver; `None` for a cell that holds no link of the kind, which a placed
    /// link never is.
    fn driver(placed: &Self::Placed) -> Option<&K::Driver>;

    /// The placed link, as the session holds it.
    fn opened(placed: Self::Placed) -> OpenedLink<Self::Pump, N>;
}

/// A stack of the tests whose links are read behind their tables places a wrapping stack's link
/// so too, held by its sink, as an owned open set does: `places_behind_tables!(Stack)` for a stack
/// of `OneTask`'s sessions. Only the wrapping stacks' tests name it.
#[cfg(all(test, any(feature = "serial", feature = "ws", feature = "unixpipe")))]
macro_rules! places_behind_tables {
    ($stack:ty) => {
        impl<K: $crate::ip_link::AddedKind>
            $crate::ip_link::PlacesLink<K, $crate::link_cells::OneTask> for $stack
        {
            type Placed = $crate::link_cells::CellRc<K::Driver>;

            fn place(
                cells: &<$crate::link_cells::OneTask as $crate::link_cells::CountKind>::Cells,
                fits: bool,
                make: impl FnOnce(&mut core::mem::MaybeUninit<K::Driver>) -> &mut K::Driver,
            ) -> Result<Self::Placed, $crate::session_drive::LinkOpenError> {
                $crate::ip_link::placed_behind_tables::<K::Driver, $crate::link_cells::OneTask>(
                    cells, fits, make,
                )
            }

            fn driver(placed: &Self::Placed) -> Option<&K::Driver> {
                Some(placed)
            }

            fn opened(
                placed: Self::Placed,
            ) -> $crate::session_drive::OpenedLink<
                $crate::ip_stack::OwnedHeapLink,
                $crate::link_cells::OneTask,
            > {
                // Placed just now, the cell has the one handle.
                $crate::ip_link::owned_open_opened(placed)
            }
        }
    };
}
#[cfg(all(test, any(feature = "serial", feature = "ws", feature = "unixpipe")))]
pub(crate) use places_behind_tables;

/// A link of the driver `V` that `make` writes in a cell of `cells`, of the driver's own type:
/// what a stack whose set is open places a wrapping stack's link as ([`PlacesLink::place`]),
/// to be read behind its tables.
pub fn placed_behind_tables<V, N>(
    cells: &N::Cells,
    fits: bool,
    make: impl FnOnce(&mut MaybeUninit<V>) -> &mut V,
) -> Result<CellRc<V, N>, LinkOpenError>
where
    V: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    heap_link::<V, N>(cells, fits)?.made(make)
}

impl<U, S, T, N, W, X, K> IpLink<U, S, T, N, W, AddedLink<X, K>>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: AddedKinds,
{
    /// The added link of the kind `kind` names, a `V`, that `make` writes in a claimed cell of
    /// `cells`, as the whole link of the stack's one type.
    ///
    /// # Safety
    /// `kind` is the discriminant of the variant of [`AddedLink`] whose field is a `V`, and `make`
    /// leaves a whole `V` at the place it is handed.
    #[cfg(any(feature = "ws", feature = "serial", feature = "unixpipe"))]
    pub(crate) unsafe fn place_added<V>(
        cells: &N::Cells,
        fits: bool,
        kind: u8,
        make: impl FnOnce(&mut MaybeUninit<V>) -> &mut V,
    ) -> Result<CellRc<Self, N>, LinkOpenError> {
        heap_link::<Self, N>(cells, fits)?
            // SAFETY: `ADDED` names the variant whose field is an `AddedLink`, and the caller's
            // contract names the variant of that link whose field is a `V`, which `make` leaves
            // whole.
            .made(|place| unsafe {
                Self::write_variant::<AddedLink<X, K>>(place, ADDED, |added| {
                    write_tagged(added, kind, make)
                })
            })
    }
}

/// The added link's `ws/` kind, when the link is one.
#[cfg(feature = "ws")]
pub(crate) fn ws_of<U, S, T, N, W, X, K>(
    link: &IpLink<U, S, T, N, W, AddedLink<X, K>>,
) -> Option<&K::Ws>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
    K: AddedKinds,
{
    match link {
        IpLink::Added(AddedLink::Ws(ws)) => Some(ws),
        _ => None,
    }
}

/// The added link's `serial/` kind, when the link is one.
#[cfg(feature = "serial")]
pub(crate) fn serial_of<U, S, T, N, W, X, K>(
    link: &IpLink<U, S, T, N, W, AddedLink<X, K>>,
) -> Option<&K::Serial>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
    K: AddedKinds,
{
    match link {
        IpLink::Added(AddedLink::Serial(serial)) => Some(serial),
        _ => None,
    }
}

/// The added link's `unixpipe/` kind, when the link is one.
#[cfg(feature = "unixpipe")]
pub(crate) fn pipe_of<U, S, T, N, W, X, K>(
    link: &IpLink<U, S, T, N, W, AddedLink<X, K>>,
) -> Option<&K::Pipe>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N: CountKind,
    W: InputWaiter,
    K: AddedKinds,
{
    match link {
        IpLink::Added(AddedLink::Pipe(pipe)) => Some(pipe),
        _ => None,
    }
}

/// How the links of a stack reach the session that reads and sends through them
/// (`SessionLinks::Pump`, `SharedPump::Sink`): the set the build closes or leaves open, and the one
/// kind of link it adds to the stack's own.
pub trait LinkSet<N: CountKind>: 'static {
    /// The kind of link the set holds beside the stack's own, as [`IpLink::Added`]: made and placed
    /// by the set's composer ([`HoldsLink`]), never opened by the stack. [`NoLink`] where the set
    /// adds none.
    type Added: SessionDatagramLink + BoxedLinkDriver + 'static;

    /// The handle a link `E` of the stack is pumped through, which names the type its sink is.
    type Pump<E: SessionDatagramLink + BoxedLinkDriver + 'static>: SharedPump<N>;

    /// The two handles the session holds `whole`, a link of the stack in its cell, by, as the set
    /// hands it on; `variant` hands the same link on behind its variant's tables. `whole` is the
    /// one handle on the link, made just now.
    fn opened<E: SessionDatagramLink + BoxedLinkDriver + 'static>(
        whole: CellRc<E, N>,
        variant: impl FnOnce(CellRc<E, N>) -> OpenedLink<CellRc<dyn SessionDatagramLink, N>, N>,
    ) -> OpenedLink<Self::Pump<E>, N>;
}

/// The links of a stack that another stack wraps and adds links of its own to: read and sent
/// through behind the tables of their variant, one of an open set, as every link of the wrapping
/// stack is. It adds no kind to the stack's: what the wrapping stack adds are links of its own.
#[derive(Debug, Clone, Copy, Default)]
pub struct OpenSet;

impl<N: CountKind> LinkSet<N> for OpenSet {
    type Added = NoLink;
    type Pump<E: SessionDatagramLink + BoxedLinkDriver + 'static> =
        CellRc<dyn SessionDatagramLink, N>;

    fn opened<E: SessionDatagramLink + BoxedLinkDriver + 'static>(
        whole: CellRc<E, N>,
        variant: impl FnOnce(CellRc<E, N>) -> OpenedLink<CellRc<dyn SessionDatagramLink, N>, N>,
    ) -> OpenedLink<Self::Pump<E>, N> {
        variant(whole)
    }
}

/// The links of a stack read and sent through behind the tables of their variant, as an
/// [`OpenSet`]'s are, each held by one owner, its session's sink, and read by its pump through a
/// reference that counts nothing ([`OwnedHandles`]): what a session made with
/// `crate::owned_session::owned_actions` opens over a stack whose set is open.
#[derive(Debug, Clone, Copy, Default)]
pub struct OwnedOpenSet;

impl<N: CountKind> LinkSet<N> for OwnedOpenSet {
    type Added = NoLink;
    type Pump<E: SessionDatagramLink + BoxedLinkDriver + 'static> =
        OwnedLink<dyn SessionDatagramLink, N>;

    fn opened<E: SessionDatagramLink + BoxedLinkDriver + 'static>(
        whole: CellRc<E, N>,
        _variant: impl FnOnce(CellRc<E, N>) -> OpenedLink<CellRc<dyn SessionDatagramLink, N>, N>,
    ) -> OpenedLink<Self::Pump<E>, N> {
        owned_open_opened(whole)
    }
}

/// A set whose links are all read and sent through behind the tables of their variant, one pump
/// type for every link the stack opens, whatever its type: what a stack whose links are of several
/// types and that names no closed set of them opens its links as ([`OpenSet`], counted, or
/// [`OwnedOpenSet`], held by one owner).
pub trait OpenKind<N: CountKind>: 'static {
    /// The pump every link of the set is read through.
    type Pump: SharedPump<N, Sink = dyn BoxedLinkDriver>;

    /// The two handles a session holds `whole` by, the one handle on a link the stack made just
    /// now, as the set hands it on.
    fn opened<E: SessionDatagramLink + BoxedLinkDriver + 'static>(
        whole: CellRc<E, N>,
    ) -> OpenedLink<Self::Pump, N>;
}

impl<N: CountKind> OpenKind<N> for OpenSet {
    type Pump = CellRc<dyn SessionDatagramLink, N>;

    fn opened<E: SessionDatagramLink + BoxedLinkDriver + 'static>(
        whole: CellRc<E, N>,
    ) -> OpenedLink<Self::Pump, N> {
        OpenedLink::behind_tables(whole)
    }
}

impl<N: CountKind> OpenKind<N> for OwnedOpenSet {
    type Pump = OwnedLink<dyn SessionDatagramLink, N>;

    fn opened<E: SessionDatagramLink + BoxedLinkDriver + 'static>(
        whole: CellRc<E, N>,
    ) -> OpenedLink<Self::Pump, N> {
        owned_open_opened(whole)
    }
}

/// The links of a stack nothing adds to but the one kind `X` its composer makes: read and sent
/// through as the stack's own type, so each read of a link is the tag test and its variant's body
/// where it is made, each send a direct call of the link's entry, whose tag test calls its
/// variant's body, and no table is reached. A link of `X` is that type's added link
/// ([`AddedLink::Held`], [`HoldsLink`]), so what is sent through it is sent through the same type;
/// [`NoLink`], the default, where the composer adds none. The links the stacks wrapping this one
/// make are of the kinds `K` names ([`AddedKinds`], [`PlacesLink`]), each an added link too;
/// [`NoKinds`], the default, where no stack wraps it.
/// `H` is how the session's handles on each link are made: counted on the link's cell
/// ([`CountedHandles`]), or one owner, the sink, and references that count nothing
/// ([`OwnedHandles`]), for a session that keeps each link in a face's row and lets it go in one
/// known order.
pub struct ClosedSet<X = NoLink, K = NoKinds, H = CountedHandles>(SetOf<X, K, H>);

/// What a [`ClosedSet`] names of its kinds: the types alone, no value of any.
type SetOf<X, K, H> = PhantomData<fn() -> (X, K, H)>;

// Not derived: a derive would ask of `X`, `K` and `H` what the set never holds a value of.
impl<X, K, H> Clone for ClosedSet<X, K, H> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<X, K, H> Copy for ClosedSet<X, K, H> {}

impl<X, K, H> Default for ClosedSet<X, K, H> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<X, K, H> core::fmt::Debug for ClosedSet<X, K, H> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ClosedSet")
    }
}

impl<X, K, N> LinkSet<N> for ClosedSet<X, K>
where
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: AddedKinds,
    N: CountKind,
{
    // The held kind alone where the build has no wrapping stack's kind, so the added variant
    // carries no tag of its own to write and test.
    #[cfg(any(feature = "ws", feature = "serial", feature = "unixpipe"))]
    type Added = AddedLink<X, K>;
    #[cfg(not(any(feature = "ws", feature = "serial", feature = "unixpipe")))]
    type Added = X;
    type Pump<E: SessionDatagramLink + BoxedLinkDriver + 'static> = ClosedLink<E, N>;

    fn opened<E: SessionDatagramLink + BoxedLinkDriver + 'static>(
        whole: CellRc<E, N>,
        _variant: impl FnOnce(CellRc<E, N>) -> OpenedLink<CellRc<dyn SessionDatagramLink, N>, N>,
    ) -> OpenedLink<Self::Pump<E>, N> {
        closed_opened(whole)
    }
}

impl<X, K, N> LinkSet<N> for ClosedSet<X, K, OwnedHandles>
where
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: AddedKinds,
    N: CountKind,
{
    #[cfg(any(feature = "ws", feature = "serial", feature = "unixpipe"))]
    type Added = AddedLink<X, K>;
    #[cfg(not(any(feature = "ws", feature = "serial", feature = "unixpipe")))]
    type Added = X;
    type Pump<E: SessionDatagramLink + BoxedLinkDriver + 'static> = OwnedLink<E, N>;

    fn opened<E: SessionDatagramLink + BoxedLinkDriver + 'static>(
        whole: CellRc<E, N>,
        _variant: impl FnOnce(CellRc<E, N>) -> OpenedLink<CellRc<dyn SessionDatagramLink, N>, N>,
    ) -> OpenedLink<Self::Pump<E>, N> {
        owned_opened(whole)
    }
}

/// The two handles a session holds a link by whose sink owns it, the pump a reference that counts
/// nothing ([`OwnedHandles`]), for a stack outside the IP stack's closed set (a network stack's own
/// link type): `whole` handed back when it is not the one handle on its link.
pub fn owned_link<E, N>(whole: CellRc<E, N>) -> Result<OpenedLink<OwnedLink<E, N>, N>, CellRc<E, N>>
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    let owner = CellOwner::of_only(whole)?;
    Ok(OpenedLink {
        pump: OwnedLink(owner.reference()),
        sink: owner,
    })
}

/// A link of an open set one owner holds, as it is opened ([`owned_behind_tables`]): the owner
/// sink behind the driver's table and the reference pump behind the session link's.
pub type OwnedOpenLink<N> = OpenedLink<OwnedLink<dyn SessionDatagramLink, N>, N>;

/// The two handles a session holds a link of an open set by whose links are owned, `whole` the one
/// handle on it, made just now: the sink, which owns the link and sends through it behind the
/// driver's table, and the pump, a reference that counts nothing, read behind the table of
/// [`SessionDatagramLink`]. `whole` handed back when it is not the one handle on its link.
pub fn owned_behind_tables<E, N>(whole: CellRc<E, N>) -> Result<OwnedOpenLink<N>, CellRc<E, N>>
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    CellOwner::of_only(whole).map(owner_behind_tables)
}

/// [`owned_behind_tables`] of `whole`, the one handle on a link the stack made just now
/// ([`LinkSet::opened`], [`PlacesLink::opened`]), with the count not asked.
pub(crate) fn owned_open_opened<E, N>(whole: CellRc<E, N>) -> OwnedOpenLink<N>
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    // SAFETY: `whole` is the one handle on the link the stack made just now (the caller's).
    owner_behind_tables(unsafe { CellOwner::of_only_unchecked(whole) })
}

/// The handles a session holds the link `owner` owns by, behind the tables of an open set: the
/// owner as the sink behind the driver's, and a reference on it as the pump behind the link's.
fn owner_behind_tables<E, N>(owner: CellOwner<E, N>) -> OwnedOpenLink<N>
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    // SAFETY: each closure is the unsizing coercion of the pointer it is handed.
    let pump = unsafe {
        owner
            .reference()
            .unsize(|value| -> NonNull<dyn SessionDatagramLink> { value })
    };
    // SAFETY: as above; the owner of the trait object drops the value that was placed.
    let sink = unsafe { owner.unsize(|value| -> NonNull<dyn BoxedLinkDriver> { value }) };
    OpenedLink {
        pump: OwnedLink(pump),
        sink,
    }
}

/// The two handles a session holds a link of a closed set by whose links are owned, `whole` the one
/// handle on it in its cell: the sink, which owns the link, and the pump, a reference that counts
/// nothing ([`OwnedHandles`]).
pub(crate) fn owned_opened<E, N>(whole: CellRc<E, N>) -> OpenedLink<OwnedLink<E, N>, N>
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    // SAFETY: `whole` is the one handle on the link the stack made just now (`LinkSet::opened`).
    let owner = unsafe { CellOwner::of_only_unchecked(whole) };
    OpenedLink {
        pump: OwnedLink(owner.reference()),
        sink: owner,
    }
}

/// The two handles a session holds a link of a closed set by, `whole` in its cell: the sink of the
/// stack's own type and the pump over the same cell.
pub(crate) fn closed_opened<E, N>(whole: CellRc<E, N>) -> OpenedLink<ClosedLink<E, N>, N>
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    OpenedLink {
        sink: whole.clone(),
        pump: ClosedLink(whole),
    }
}

/// A link of a closed set in its cell, as the stack hands it to the session's pump ([`ClosedSet`]):
/// the handle on the cell, which names the stack's own type both as the type the link is read as
/// and as the type its sink sends through. A handle on a cell of any other type names the driver's
/// trait for its sink (`SharedPump` for `CellRc`), which is what a stack keeps whose links a
/// session sends through behind a table.
pub struct ClosedLink<E: 'static, N: CountKind>(CellRc<E, N>);

impl<E: 'static, N: CountKind> ClosedLink<E, N> {
    /// The handle on the link's cell.
    pub fn cell(&self) -> &CellRc<E, N> {
        &self.0
    }
}

impl<E: SessionDatagramLink + BoxedLinkDriver + 'static, N: CountKind> SharedPump<N>
    for ClosedLink<E, N>
{
    type Link = E;
    type Sink = E;
    type Handles = CountedHandles;

    fn share(self) -> Option<CellRc<E, N>> {
        Some(self.0)
    }
}

impl<E: SessionDatagramLink + 'static, N: CountKind> SessionDatagramLink for ClosedLink<E, N> {
    fn service(&self) {
        self.0.service();
    }

    fn service_within(&self, max_wait_ms: u64) {
        self.0.service_within(max_wait_ms);
    }

    fn uses_wake_budget(&self) -> bool {
        self.0.uses_wake_budget()
    }

    fn try_recv(&self) -> Option<RxFrame> {
        self.0.try_recv()
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        self.0.recv_with(f)
    }

    fn lost(&self) -> Option<LostCause> {
        self.0.lost()
    }

    fn take_rx_dropped(&self) -> usize {
        self.0.take_rx_dropped()
    }

    fn holds_input(&self) -> bool {
        self.0.holds_input()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        self.0.waits_for_buffer()
    }

    fn owes_write(&self) -> bool {
        self.0.owes_write()
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        self.0.owes_write_if_free()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn write_owed_now(&self) {
        self.0.write_owed_now();
    }

    fn keeps_input(&self) -> bool {
        self.0.keeps_input()
    }

    fn keep(&self) {
        self.0.keep();
    }

    fn lends_until_next_receive(&self) -> bool {
        self.0.lends_until_next_receive()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.0.input_wait()
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.0.room_wait()
    }
}

/// A link of a closed set whose links are owned, as the stack hands it to the session's pump
/// ([`ClosedSet`] over [`OwnedHandles`]): a reference that counts nothing on the link its sink
/// owns, read as the stack's own type.
pub struct OwnedLink<E: ?Sized + 'static, N: CountKind>(CellRef<E, N>);

impl<E: ?Sized + 'static, N: CountKind> OwnedLink<E, N> {
    /// The reference on the link the sink owns.
    pub fn reference(&self) -> CellRef<E, N> {
        self.0
    }
}

impl<E: SessionDatagramLink + BoxedLinkDriver + 'static, N: CountKind> SharedPump<N>
    for OwnedLink<E, N>
{
    type Link = E;
    type Sink = E;
    type Handles = OwnedHandles;

    fn share(self) -> Option<CellRef<E, N>> {
        Some(self.0)
    }
}

/// A link of an open set whose links are owned: read behind the table of [`SessionDatagramLink`]
/// and sent through behind the driver's ([`owned_behind_tables`]).
impl<N: CountKind> SharedPump<N> for OwnedLink<dyn SessionDatagramLink, N> {
    type Link = dyn SessionDatagramLink;
    type Sink = dyn BoxedLinkDriver;
    type Handles = OwnedHandles;

    fn share(self) -> Option<CellRef<dyn SessionDatagramLink, N>> {
        Some(self.0)
    }
}

impl<E: ?Sized + SessionDatagramLink + 'static, N: CountKind> SessionDatagramLink
    for OwnedLink<E, N>
{
    fn service(&self) {
        self.0.service();
    }

    fn service_within(&self, max_wait_ms: u64) {
        self.0.service_within(max_wait_ms);
    }

    fn uses_wake_budget(&self) -> bool {
        self.0.uses_wake_budget()
    }

    fn try_recv(&self) -> Option<RxFrame> {
        self.0.try_recv()
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        self.0.recv_with(f)
    }

    fn lost(&self) -> Option<LostCause> {
        self.0.lost()
    }

    fn take_rx_dropped(&self) -> usize {
        self.0.take_rx_dropped()
    }

    fn holds_input(&self) -> bool {
        self.0.holds_input()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        self.0.waits_for_buffer()
    }

    fn owes_write(&self) -> bool {
        self.0.owes_write()
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        self.0.owes_write_if_free()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn write_owed_now(&self) {
        self.0.write_owed_now();
    }

    fn keeps_input(&self) -> bool {
        self.0.keeps_input()
    }

    fn keep(&self) {
        self.0.keep();
    }

    fn lends_until_next_receive(&self) -> bool {
        self.0.lends_until_next_receive()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.0.input_wait()
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.0.room_wait()
    }
}
