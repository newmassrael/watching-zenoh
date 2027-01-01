// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links a heap profile's IP stack opens ([`crate::ip_stack::IpLinks`]) as one closed type,
//! [`IpLink`]: one [`LinkBody`] under one tag, the stack's own link whatever its protocol, each
//! link placed in its cell as one of its variants. The session reads a link as this type and calls
//! its methods with a tag test and the variant's body, not through a table, and its actions send
//! through it so too. Each link is held by one owner, the session's sink, and what a face keeps
//! to wait on the link reads it behind a table.
//!
//! The links the stacks wrapping it make (`ws/`, `unixpipe/`, `quic/`, `serial/`) are the stack's
//! own body's stream variant, placed in its cells ([`PlacesStream`]). The one kind of link the
//! stack's composer makes and places itself ([`HeldKind`]) is the variant [`LinkBody::Added`]
//! ([`HoldsLink`]), whose sends then go through the stack's one type as the stack's links' do, so
//! a build holds one instance of the walk a session sends with. A stack whose composer holds none
//! names [`NoLink`], which no link can be, and the variant costs such a build nothing.
//!
//! A stack whose links are of more than one type (a test's stand-in) hands each to its session
//! behind its tables instead ([`crate::session_drive::HeapBody`]).

use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_session_core::close_confirm::CloseAsks;
use wz_session_core::link::{BoxedLinkDriver, LostCause};

#[cfg(any(
    feature = "unixpipe",
    feature = "unixsock-stream",
    feature = "vsock",
    feature = "quic",
    all(feature = "dtls", feature = "udp-listen")
))]
use crate::erased_socket::ErasedSocket;
use crate::erased_socket::PlacedSockets;
pub use crate::link_body::NoLink;
use crate::link_body::{write_tagged, LinkBody, ADDED};
use crate::link_cells::{CellOwner, CellRc, CellRef, CountKind, HeapCells};
use crate::session_drive::{
    AfterUnit, BodyPlace, CloseTurn, HeldLink, HeldUnit, HoldsLink, OpenedLink,
    SessionDatagramLink, SessionLinks, SharedPump, WaitOn, WalkedBy,
};
use crate::stream_link::StreamFlow;
#[cfg(any(
    feature = "unixpipe",
    feature = "unixsock-stream",
    feature = "vsock",
    feature = "quic"
))]
use crate::stream_link::{stream_ends_fit, StreamFraming, StreamSocket, STREAM_RX_CAPACITY};
#[cfg(all(feature = "dtls", feature = "udp-listen"))]
use crate::udp_link::{datagram_ends_fit, DatagramSocket};
#[cfg(any(
    feature = "unixpipe",
    feature = "unixsock-stream",
    feature = "vsock",
    feature = "quic",
    all(feature = "dtls", feature = "udp-listen")
))]
use crate::{erased_socket::HoldsSocket, link_cells::CellSource, link_storage::BufferSource};
use wz_session_core::transport_refusal::LinkOpenError;

/// A link the stack opens, of [`IpLink`]: a `udp/` link (a dial's, an acceptor's, or, in a build
/// that listens on `udp/`, a port's peer's over its share of the port), a `tcp/` link over a plain
/// stream or a `tls/` one over a secure channel, one body whatever the protocol and the socket,
/// holding its socket in the place `P` the stack's composer states.
pub type BodyOf<N, P> = LinkBody<P, <N as CountKind>::Flag>;

/// A link of an IP stack over its datagram sockets and its streams, counted as `N` counts a
/// session's handles: the body of a link the stack opened, whatever the protocol its dial or its
/// port named, or the one kind of link `X` its composer holds beside the stack's
/// ([`LinkBody::Added`]). One value in one cell, under one tag, so a stack's links are one type
/// and one table of each trait where they are read behind one. Its socket is held in the place `P`
/// the stack's composer states ([`crate::erased_socket`]).
pub type IpLink<N, P, X = NoLink> = LinkBody<P, <N as CountKind>::Flag, X>;

/// The one kind of link a stack's composer holds beside the stack's own ([`LinkBody::Added`],
/// [`HoldsLink`]): any link the session reads and sends through, [`NoLink`] where it holds none.
pub trait HeldKind: SessionDatagramLink + BoxedLinkDriver + 'static {}

impl<X: SessionDatagramLink + BoxedLinkDriver + 'static> HeldKind for X {}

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

/// A link of the kind its composer adds is held as the added variant itself ([`HeldKind`]), in a
/// cell of the heap, written where it lies as a stack's link is in its cell, and handed back as
/// the whole link the session sends through and as a handle on the variant's field, which the
/// composer reads it by.
impl<N, P, X> HoldsLink<X, N> for LinkBody<P, N::Flag, X>
where
    N: CountKind,
    P: PlacedSockets,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
{
    unsafe fn hold(link: X) -> Option<HeldLink<Self, X, N>> {
        X::kept_by(link, |link| {
            let whole = CellRc::<Self, N>::claim_of(&HeapCells)?
                // SAFETY: `ADDED` is the discriminant of the variant whose field is an `X`, and
                // the maker leaves a whole `X` at the place it is handed.
                .made(|place| unsafe { write_tagged(place, ADDED, |field| field.write(link)) })?;
            // SAFETY: the cell was made just now, and `whole` is its one handle.
            let owner = unsafe { CellOwner::of_only_unchecked(whole) };
            // SAFETY: the cell holds the variant `ADDED`, whose field is an `X`; the caller reads
            // the reference only while the owner lives (this function's contract).
            let added = unsafe { owner.reference().part(|whole| field_of::<Self, X>(whole)) };
            Some((owner, added))
        })
    }
}

/// A stack that places a stream link a stack wrapping it makes (a `ws/` link, a `unixpipe/` one)
/// as one of its own links, in the place the wrapping stack's open was handed: its body's stream
/// variant ([`LinkBody::Flow`]), read as the stack's set reads every link of the stack, so such a
/// link is no kind of its own. The wrapping stack makes the link where the place holds it.
pub trait PlacesStream<N: CountKind>: SessionLinks<N> {
    /// The place the stack holds every link's socket in ([`crate::erased_socket`]), the wrapping
    /// stack's streams too: a stream that does not fit it does not compile where it is held.
    type Place: PlacedSockets;

    /// The stream link `make` writes, as the stack's body, in `place`: refused
    /// [`LinkOpenError::Unsupported`] when `fits` says the rows of the build do not name both its
    /// ends, and as the place is. `cells` are where a stack whose body owns a cell of its own
    /// claims it ([`crate::session_drive::HeapBody`]); a stack whose body is the link takes
    /// nothing of them.
    fn place(
        place: &mut dyn BodyPlace<Self::Body>,
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(
            &mut MaybeUninit<StreamFlow<Self::Place, N::Flag>>,
        ) -> &mut StreamFlow<Self::Place, N::Flag>,
    ) -> Result<(), LinkOpenError>;
}

/// A stack that listens on a port over a datagram socket a stack wrapping it opens (a `dtls/`
/// port's socket, which seals each peer's datagrams and hands them up opened, from the address
/// each came from) as on a `udp/` port of its own: each peer it tells apart a link of its own,
/// placed as [`PlacesStream`] places every link, a datagram link being a flow as a stream is.
#[cfg(all(feature = "dtls", feature = "udp-listen"))]
pub trait ListensOver<N: CountKind>: PlacesStream<N> {
    /// The port over a socket of `Q`.
    type PortOver<Q: DatagramSocket + 'static>: crate::session_drive::LinkListener<Self::Body, N>
    where
        N::Flag: crate::ip_stack::HoldsDatagram<Q, N>;

    /// The port over the socket `bind` binds, asked only once the port's memory and cell are
    /// had, so a refused port binds nothing.
    fn port_over<Q>(
        &self,
        bind: impl FnOnce() -> Result<Q, LinkOpenError>,
    ) -> Result<Self::PortOver<Q>, LinkOpenError>
    where
        Q: DatagramSocket + 'static,
        N::Flag: crate::ip_stack::HoldsDatagram<Q, N>;
}

/// What every stream link a wrapping stack makes over a stream of its own (a `unixpipe/` pair of
/// FIFOs, a `quic/` connection) is given besides the stream: the session's tables and cells when it
/// lent them, the slots its frames are encoded into, and whether its owner waits.
#[cfg(any(
    feature = "unixpipe",
    feature = "unixsock-stream",
    feature = "vsock",
    feature = "quic",
    all(feature = "dtls", feature = "udp-listen")
))]
pub(crate) struct WrappedShape<N: CountKind> {
    pub(crate) lent: N::Buffers,
    pub(crate) cells: N::Cells,
    pub(crate) owner_waits: bool,
    pub(crate) tx_slots: usize,
    pub(crate) tx_capacity: usize,
    /// The most every link keeps of the interfaces its stack names
    /// (`SessionLinks::hold_interfaces_to`).
    #[cfg(feature = "link-interfaces")]
    pub(crate) interfaces: wz_session_core::link::InterfaceBounds,
    /// Whether every stream link reads a handshake message longer than its buffer through
    /// (`SessionLinks::read_handshakes_through`).
    #[cfg(feature = "handshake-sieve")]
    pub(crate) reads_through: bool,
}

// Not derived: a derive would ask `N: Clone` and `N: Default` of a kind of count.
#[cfg(any(
    feature = "unixpipe",
    feature = "unixsock-stream",
    feature = "vsock",
    feature = "quic",
    all(feature = "dtls", feature = "udp-listen")
))]
impl<N: CountKind> Clone for WrappedShape<N> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(any(
    feature = "unixpipe",
    feature = "unixsock-stream",
    feature = "vsock",
    feature = "quic",
    all(feature = "dtls", feature = "udp-listen")
))]
impl<N: CountKind> Copy for WrappedShape<N> {}

#[cfg(any(
    feature = "unixpipe",
    feature = "unixsock-stream",
    feature = "vsock",
    feature = "quic",
    all(feature = "dtls", feature = "udp-listen")
))]
impl<N: CountKind> Default for WrappedShape<N> {
    fn default() -> Self {
        Self {
            lent: Default::default(),
            cells: Default::default(),
            owner_waits: false,
            tx_slots: 0,
            tx_capacity: 0,
            #[cfg(feature = "link-interfaces")]
            interfaces: wz_session_core::link::InterfaceBounds::BUILD,
            #[cfg(feature = "handshake-sieve")]
            reads_through: true,
        }
    }
}

#[cfg(any(
    feature = "unixpipe",
    feature = "unixsock-stream",
    feature = "vsock",
    feature = "quic",
    all(feature = "dtls", feature = "udp-listen")
))]
impl<N: CountKind> WrappedShape<N> {
    /// The same shape for sessions that count the handles on a link as `M` does: what the links
    /// were told, and nothing lent yet, which a session lends after it is opened over them.
    pub(crate) fn counted_by<M: CountKind>(self) -> WrappedShape<M> {
        debug_assert!(
            self.cells.table().is_none() && self.lent.tables().is_none(),
            "cells and buffers are lent after the links are made"
        );
        WrappedShape {
            lent: Default::default(),
            cells: Default::default(),
            owner_waits: self.owner_waits,
            tx_slots: self.tx_slots,
            tx_capacity: self.tx_capacity,
            #[cfg(feature = "link-interfaces")]
            interfaces: self.interfaces,
            #[cfg(feature = "handshake-sieve")]
            reads_through: self.reads_through,
        }
    }

    /// The stream link over `stream`, its connection made, written in `place`: buffers claimed as
    /// every link's of the stack are, refused when the rows of the build do not name both its
    /// ends. The link is placed by the stack `T` as one of its own.
    #[cfg(any(
        feature = "unixpipe",
        feature = "unixsock-stream",
        feature = "vsock",
        feature = "quic"
    ))]
    pub(crate) fn link<S, T>(
        &self,
        stream: S,
        place: &mut dyn BodyPlace<T::Body>,
    ) -> Result<(), LinkOpenError>
    where
        S: StreamSocket + 'static,
        N::Flag: HoldsSocket<S>,
        T: PlacesStream<N>,
    {
        let (rx, tx) = self
            .lent
            .buffers(STREAM_RX_CAPACITY, self.tx_slots, self.tx_capacity)?;
        let fits = stream_ends_fit(&stream);
        let stream = ErasedSocket::stream(stream).ok_or(LinkOpenError::Unsupported)?;
        T::place(place, &self.cells, fits, |place| {
            let link = StreamFlow::erased_in(place, stream, rx, 0, tx, StreamFraming::LengthPrefix);
            if self.owner_waits {
                link.wait_by_owner();
            }
            #[cfg(feature = "link-interfaces")]
            link.hold_interfaces_to(self.interfaces);
            #[cfg(feature = "handshake-sieve")]
            link.read_handshakes_through(self.reads_through);
            link
        })
    }

    /// The datagram link over `socket`, its session with `peer` made, written in `place`:
    /// buffers claimed as [`Self::link`] claims a stream's, its receive buffer the longest frame
    /// one of the socket's datagrams carries (`DatagramSocket::LINK`), refused and placed as a
    /// stream's are. The link is placed by the stack `T` as one of its own datagram links.
    #[cfg(all(feature = "dtls", feature = "udp-listen"))]
    pub(crate) fn datagram_link<S, T>(
        &self,
        socket: S,
        peer: core::net::SocketAddr,
        place: &mut dyn BodyPlace<T::Body>,
    ) -> Result<(), LinkOpenError>
    where
        S: DatagramSocket + 'static,
        N::Flag: HoldsSocket<S>,
        T: PlacesStream<N>,
    {
        let (rx, tx) = self
            .lent
            .buffers(S::LINK.mtu, self.tx_slots, self.tx_capacity)?;
        let fits = datagram_ends_fit(&socket, Some(peer));
        let socket =
            S::kept_by(socket, ErasedSocket::datagram).ok_or(LinkOpenError::Unsupported)?;
        T::place(place, &self.cells, fits, |place| {
            let link = StreamFlow::erased_datagram_in(place, socket, Some(peer), rx, tx);
            if self.owner_waits {
                link.wait_by_owner();
            }
            #[cfg(feature = "link-interfaces")]
            link.hold_interfaces_to(self.interfaces);
            link
        })
    }
}

/// A stack of the tests whose links are read behind their tables places a wrapping stack's stream
/// link ([`PlacesStream`]) so too: in a cell of `cells` of the body every link is ([`LinkBody`]),
/// whose owner its place holds ([`crate::session_drive::HeapBody`]), as an owned open set does:
/// `places_behind_tables!(Stack, Place)` for a stack of `OneTask`'s sessions whose links hold
/// their sockets in `Place` and whose body is a `HeapBody`. Only the wrapping stacks' tests name it.
#[cfg(all(
    test,
    any(
        feature = "serial",
        feature = "ws",
        feature = "unixpipe",
        feature = "unixsock-stream",
        feature = "vsock",
        feature = "quic"
    )
))]
macro_rules! places_behind_tables {
    ($stack:ty, $place:ty) => {
        impl $crate::ip_link::PlacesStream<$crate::link_cells::OneTask> for $stack {
            type Place = $place;

            fn place(
                place: &mut dyn $crate::session_drive::BodyPlace<
                    $crate::session_drive::HeapBody<$crate::link_cells::OneTask>,
                >,
                cells: &<$crate::link_cells::OneTask as $crate::link_cells::CountKind>::Cells,
                fits: bool,
                make: impl FnOnce(
                    &mut core::mem::MaybeUninit<
                        $crate::stream_link::StreamFlow<
                            $place,
                            <$crate::link_cells::OneTask as $crate::link_cells::CountKind>::Flag,
                        >,
                    >,
                ) -> &mut $crate::stream_link::StreamFlow<
                    $place,
                    <$crate::link_cells::OneTask as $crate::link_cells::CountKind>::Flag,
                >,
            ) -> Result<(), wz_session_core::transport_refusal::LinkOpenError> {
                $crate::session_drive::HeapBody::place::<
                    $crate::link_body::LinkBody<
                        $place,
                        <$crate::link_cells::OneTask as $crate::link_cells::CountKind>::Flag,
                    >,
                >(place, cells, fits, |place| {
                    $crate::link_body::LinkBody::flow_in(place, make)
                })
            }
        }
    };
}
#[cfg(all(
    test,
    any(
        feature = "serial",
        feature = "ws",
        feature = "unixpipe",
        feature = "unixsock-stream",
        feature = "vsock",
        feature = "quic"
    )
))]
pub(crate) use places_behind_tables;

/// The two handles a session holds a link by whose sink owns it, the pump a reference that counts
/// nothing ([`CellRef`]), for a stack outside the IP stack's closed set (a network stack's own
/// link type): `whole` handed back when it is not the one handle on its link.
pub fn owned_link<E, N>(whole: CellRc<E, N>) -> Result<OpenedLink<OwnedLink<E, N>, N>, CellRc<E, N>>
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    let owner = CellOwner::of_only(whole)?;
    // SAFETY: the reference goes to the pump alone, kept beside its sink in one `OpenedLink`,
    // which reads only what `owner` owns.
    let pump = OwnedLink(unsafe { owner.reference() });
    // SAFETY: as above.
    Ok(unsafe { OpenedLink::new(owner, pump) })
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

/// A link a stack handed its session as its own type, its pump a reference on it
/// ([`OwnedLink`]), read and sent through behind its tables instead: what a holder of the links
/// of more than one stack, read as one session's, keeps each in. The link stays where it lies,
/// held by the same owner.
pub fn opened_behind_tables<E, N>(opened: OpenedLink<OwnedLink<E, N>, N>) -> OwnedOpenLink<N>
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    // SAFETY: the pump, a reference on what the sink owns, is let go of here, before the sink is
    // handed on; nothing reads it.
    let (owner, _) = unsafe { opened.into_parts() };
    owner_behind_tables(owner)
}

/// [`owned_behind_tables`] of `whole`, the one handle on a link the stack made just now
/// (`crate::session_drive::HeapBody::place`), with the count not asked.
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
    // SAFETY: each closure is the unsizing coercion of the pointer it is handed, and the reference
    // goes to the pump alone, kept beside its sink in one `OpenedLink`.
    let pump = unsafe {
        owner
            .reference()
            .unsize(|value| -> NonNull<dyn SessionDatagramLink> { value })
    };
    // SAFETY: as above; the owner of the trait object drops the value that was placed.
    let sink = unsafe { owner.unsize(|value| -> NonNull<dyn BoxedLinkDriver> { value }) };
    // SAFETY: the pump reads only what `sink` owns, the reference above its one copy.
    unsafe { OpenedLink::new(sink, OwnedLink(pump)) }
}

/// The two handles a session holds a link of a stack's one type by, `whole` the one handle on it
/// in its cell, made just now: the sink, which owns the link, and the pump, a reference that counts
/// nothing ([`CellRef`]).
pub(crate) fn owned_opened<E, N>(whole: CellRc<E, N>) -> OpenedLink<OwnedLink<E, N>, N>
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: CountKind,
{
    // SAFETY: `whole` is the one handle on the link the stack made just now (the caller's).
    let owner = unsafe { CellOwner::of_only_unchecked(whole) };
    // SAFETY: the reference goes to the pump alone, kept beside its sink in one `OpenedLink`.
    let pump = OwnedLink(unsafe { owner.reference() });
    // SAFETY: the pump reads only what `owner` owns.
    unsafe { OpenedLink::new(owner, pump) }
}

/// A link whose sink owns it, as a stack hands it to the session's pump: of the stack's one type
/// ([`IpLink`]), or behind its table where the stack's links are of more than one type
/// ([`owned_behind_tables`]); a reference that counts nothing on the link its sink owns.
pub struct OwnedLink<E: ?Sized + 'static, N: CountKind>(CellRef<E, N>);

impl<E: ?Sized + 'static, N: CountKind> OwnedLink<E, N> {
    /// A copy of the reference on the link the sink owns.
    ///
    /// # Safety
    ///
    /// The copy is read only while the sink lives (`CellOwner::reference`'s contract): a borrow of
    /// the link through this pump ([`core::ops::Deref`]) needs none.
    pub unsafe fn reference(&self) -> CellRef<E, N> {
        self.0
    }

    /// The pump of the link at `at`, which its holder keeps in a place of its own rather than in
    /// a cell (a face's row).
    ///
    /// # Safety
    /// `at` is a whole link, and the pump and every copy of it are read only while the link lies
    /// there (`CellRef::over_place`'s contract).
    pub(crate) unsafe fn over_place(at: NonNull<E>) -> Self {
        // SAFETY: the caller's contract.
        Self(unsafe { CellRef::over_place(at) })
    }
}

/// The link, borrowed through the pump: read for no longer than the pump is held, which the
/// holder of the pump keeps beside its sink (`OpenedLink`).
impl<E: ?Sized + 'static, N: CountKind> core::ops::Deref for OwnedLink<E, N> {
    type Target = E;

    fn deref(&self) -> &E {
        &self.0
    }
}

impl<E: SessionDatagramLink + BoxedLinkDriver + 'static, N: CountKind> SharedPump<N>
    for OwnedLink<E, N>
{
    type Link = E;
    type Sink = E;

    fn share(self) -> CellRef<E, N> {
        self.0
    }

    unsafe fn again(&self) -> Self {
        Self(self.0)
    }
}

/// A link of an open set whose links are owned: read behind the table of [`SessionDatagramLink`]
/// and sent through behind the driver's ([`owned_behind_tables`]).
impl<N: CountKind> SharedPump<N> for OwnedLink<dyn SessionDatagramLink, N> {
    type Link = dyn SessionDatagramLink;
    type Sink = dyn BoxedLinkDriver;

    fn share(self) -> CellRef<dyn SessionDatagramLink, N> {
        self.0
    }

    unsafe fn again(&self) -> Self {
        Self(self.0)
    }
}

impl<E: ?Sized + SessionDatagramLink + 'static, N: CountKind> SessionDatagramLink
    for OwnedLink<E, N>
{
    fn service(&self) {
        self.0.service();
    }

    fn service_within(&self, max_wait_us: u64) {
        self.0.service_within(max_wait_us);
    }

    fn uses_wake_budget(&self) -> bool {
        self.0.uses_wake_budget()
    }

    fn next_unit(&self) -> Option<HeldUnit> {
        self.0.next_unit()
    }

    fn unit_over(&self, unit: HeldUnit, after: AfterUnit) -> bool {
        self.0.unit_over(unit, after)
    }

    fn unit_after(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        self.0.unit_after(unit, by)
    }

    fn lost(&self) -> Option<LostCause> {
        self.0.lost()
    }

    fn part_came(&self) -> bool {
        self.0.part_came()
    }

    #[cfg(feature = "hears-parts")]
    fn held_part(&self) -> Option<HeldUnit> {
        self.0.held_part()
    }

    fn holds_input(&self) -> bool {
        self.0.holds_input()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        self.0.waits_for_buffer()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn may_hold_unread(&self) -> bool {
        self.0.may_hold_unread()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn behind_another(&self) -> bool {
        self.0.behind_another()
    }

    #[cfg(feature = "keeps-rest")]
    fn owes_write(&self) -> bool {
        self.0.owes_write()
    }

    #[cfg(feature = "keeps-rest")]
    fn owes_write_if_free(&self) -> Option<bool> {
        self.0.owes_write_if_free()
    }

    #[cfg(feature = "keeps-rest")]
    fn took_owed(&self) -> bool {
        self.0.took_owed()
    }

    #[cfg(feature = "keeps-rest")]
    fn peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
        self.0.peer_counts()
    }

    #[cfg(feature = "keeps-rest")]
    fn write_owed_now(&self) -> Result<(), LostCause> {
        self.0.write_owed_now()
    }

    #[cfg(feature = "keeps-rest")]
    fn read_ahead(&self, by: crate::session_drive::ReadBy<'_>) -> Option<bool> {
        self.0.read_ahead(by)
    }

    #[cfg(feature = "keeps-rest")]
    fn take_back(&self, store: &dyn crate::session_drive::InputStore) -> bool {
        self.0.take_back(store)
    }

    #[cfg(all(wz_requests_stay, feature = "keeps-rest"))]
    fn serve_for_room(&self) -> bool {
        self.0.serve_for_room()
    }

    fn loses_untold(&self) -> bool {
        self.0.loses_untold()
    }

    fn close_turn(&self, now_us: u64) -> CloseTurn {
        self.0.close_turn(now_us)
    }

    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        self.0.read_out_turn(now_us)
    }

    fn asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn {
        self.0.asking_turn(asks, now_us)
    }

    fn wait_to_read_out(&self) {
        self.0.wait_to_read_out();
    }

    #[cfg(feature = "transport-lowlatency")]
    fn lean_framing(&self) {
        self.0.lean_framing();
    }

    #[cfg(feature = "udp-listen")]
    fn wake_on_input(&self, waker: &core::task::Waker) {
        self.0.wake_on_input(waker);
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.0.input_wait()
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.0.room_wait()
    }

    #[cfg(wz_link_steps)]
    fn step_due_ms(&self) -> Option<u64> {
        self.0.step_due_ms()
    }

    #[cfg(wz_link_steps)]
    fn keeps_timer(&self) -> bool {
        self.0.keeps_timer()
    }

    #[cfg(feature = "dtls")]
    fn sealed(&self) -> Result<bool, LostCause> {
        self.0.sealed()
    }

    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn expiry_left_ms(&self) -> Option<u64> {
        self.0.expiry_left_ms()
    }
}
