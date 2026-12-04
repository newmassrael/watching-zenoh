// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A platform's datagram and stream sockets as ONE network stack: a dial to `udp/...` opens the
//! datagram link (`udp_link`), a dial to `tcp/...` the stream link (`stream_link`), a dial to
//! `tls/...` the stream link over the secure channel the stack was given (`with_tls`; without one
//! it is unsupported). On the slot profile each is an [`IpDriver`], so a session slot holds one type
//! for all; on the heap profile each is a variant of one `IpLink` in its
//! cell, read as that type where nothing adds to the stack's links (`IpLinks::closed`) and behind
//! its variant's table where a stack wrapping this one does (`OwnedHeapLink`).
//!
//! On the slot profile the stack is `IpStack`, whose links claim their buffers from the image's
//! tables and live in the session slots. On the heap profile it is `IpLinks`, the session shell's
//! `SessionLinks` over the same two sockets, whose links allocate their buffers when they open, or
//! claim them from the tables a session lays out in the memory it reserved when it opened
//! (`SessionLinks::lend_buffers`).
//!
//! A platform with both sockets (the host's) uses this stack; one with datagram sockets only uses
//! the datagram stack alone, which refuses a `tcp/` dial as unsupported. Which links an image can
//! dial is then the stack it names, not a flag beside it.

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::boxed::Box;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use core::net::{IpAddr, SocketAddr};

#[cfg(feature = "session-slot")]
use wz_session_core::byte_cells::ByteSource;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::group_locator::GroupLocator;
use wz_session_core::link::{
    BoxedLinkDriver, LinkEnds, LinkSendOutcome, LostCause, RoomAnswer, RoomWait, TxSlot,
    TxSlotGrant,
};
#[cfg(feature = "alloc")]
use wz_session_core::link::{LinkSubject, RxFrame};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;
#[cfg(feature = "session-slot")]
use wz_session_core::session_slot::SlotDriver;

#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::erased_socket::OneOf;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::erased_socket::{ErasedSocket, HoldsSocket};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::group_transport::{GroupJoiner, GroupSource, NoGroups};
#[cfg(all(
    any(feature = "ws", feature = "serial", feature = "unixpipe"),
    feature = "alloc",
    not(feature = "session-slot")
))]
use crate::ip_link::AddedLink;
#[cfg(all(feature = "unixpipe", feature = "alloc", not(feature = "session-slot")))]
use crate::ip_link::PipeKind;
#[cfg(all(feature = "serial", feature = "alloc", not(feature = "session-slot")))]
use crate::ip_link::SerialKind;
#[cfg(all(feature = "ws", feature = "alloc", not(feature = "session-slot")))]
use crate::ip_link::WsKind;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::ip_link::{AddedKind, AddedKinds, ClosedSet, IpLink, LinkSet, OwnedOpenSet, PlacesLink};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::link_cells::{CellClaim, CellRc, CellSource, CountKind, OneTask};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::link_storage::{BufferSource, LinkBuffers, RxOf, TxOf};
#[cfg(feature = "session-slot")]
use crate::link_storage::{RxRegion, TxRegion};
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "dial-in-flight"
))]
use crate::session_drive::PendingDial;
use crate::session_drive::SessionDatagramLink;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::WaitOn;
#[cfg(feature = "session-slot")]
use crate::session_drive::{Accept, Bind, DriverPump, SlotStack};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::{Dialled, LinkListener, OpenedLink, SessionLinks};
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::session_drive::{LinkOpenError, LinkProto, Locator};
#[cfg(feature = "session-slot")]
use crate::stream_link::link_over;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::stream_link::link_over_in;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::stream_link::stream_ends_fit;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::stream_link::NoDial;
#[cfg(feature = "session-slot")]
use crate::stream_link::NoStream;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::stream_link::StreamDial;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::stream_link::StreamListen;
use crate::stream_link::StreamSocket;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::stream_link::STREAM_RX_CAPACITY;
#[cfg(feature = "session-slot")]
use crate::udp_link::UdpStack;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::udp_link::{bind_refused, datagram_ends_fit, dial_bind, UDP_RX_CAPACITY};
use crate::udp_link::{DatagramSocket, UdpDriver};
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use crate::udp_link::{LinkSocket, PortPeer, UdpPort};

/// The socket of the link a `udp/` port of links of the kind `N` took for one peer: a share of a
/// port counted as what those links share, over the memory their kind's ports keep.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
type PortPeerOf<U, N> = PortPeer<U, <N as CountKind>::Shared, <N as CountKind>::Ports>;

/// The flag of links of the kind `N` that can hold the socket a datagram link over the platform's
/// socket `U` holds: `U` itself, or, in a build that listens on `udp/`, the link socket a port's
/// peer's link holds too (`LinkSocket`). One name for either, so the stack's bounds do not
/// change with the feature.
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    not(feature = "udp-listen")
))]
pub trait HoldsDatagram<U, N>: HoldsSocket<U> {}

#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    not(feature = "udp-listen")
))]
impl<U, N, F: HoldsSocket<U>> HoldsDatagram<U, N> for F {}

/// See the form of a build that does not listen on `udp/`.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub trait HoldsDatagram<U: DatagramSocket, N: CountKind>:
    HoldsSocket<LinkSocket<U, N::Shared, N::Ports>>
{
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<U, N, F> HoldsDatagram<U, N> for F
where
    U: DatagramSocket,
    N: CountKind,
    F: HoldsSocket<LinkSocket<U, N::Shared, N::Ports>>,
{
}

/// The link of one session over a platform's datagram sockets `U` and its streams: a datagram, a
/// stream or a secure stream link, as its dial named. Every stream link is the one
/// [`StreamDriver`](crate::stream_link::StreamDriver), whatever its socket, its receive buffer and
/// the memory it encodes its frames into lent by the image's byte tables. The slot profile's link,
/// a value in a session slot; the heap profile holds each driver behind its own table instead
/// (`OwnedHeapLink`).
///
/// Laid out by its primitive representation (`repr(u8)`), as the heap profile's `IpLink` is: each
/// variant is a C struct of the tag and the variant's field, so a stream link is written where the
/// session's slot keeps the driver (`IpDriver::write_variant`) rather than built in the frame of
/// the dial and moved there.
// The datagram and the stream links differ in size; clippy weighs the variants by size and calls
// that a large difference. Boxing either would put the one live link on a heap the slot profile
// does not have.
#[allow(clippy::large_enum_variant)]
#[repr(u8)]
pub enum IpDriver<P> {
    /// A `udp/` link.
    Udp(UdpDriver<P>) = DRIVER_UDP,
    /// A `tcp/` link.
    Tcp(crate::stream_link::StreamDriver<P>) = DRIVER_TCP,
    /// A `tls/` link: the stream link over a secure channel.
    Tls(crate::stream_link::StreamDriver<P>) = DRIVER_TLS,
    /// A `ws/` link: the stream link over a plain stream, each batch one WebSocket message.
    #[cfg(feature = "ws")]
    Ws(crate::stream_link::StreamDriver<P>) = DRIVER_WS,
}

/// The discriminant of [`IpDriver::Udp`].
const DRIVER_UDP: u8 = 0;
/// The discriminant of [`IpDriver::Tcp`].
const DRIVER_TCP: u8 = 1;
/// The discriminant of [`IpDriver::Tls`].
const DRIVER_TLS: u8 = 2;
/// The discriminant of `IpDriver::Ws`.
#[cfg(feature = "ws")]
const DRIVER_WS: u8 = 3;

/// The place a link of a stack of the slot profile holds its socket in: the longest and most
/// aligned of the stack's datagram socket `U`, the plain stream `S` its `tcp/` links run over and
/// the secure channel `T` its `tls/` links run over ([`OneOf`]). Every link of the stack is the one
/// [`IpDriver`] over it, so a session slot holds one type whichever of the three it carries.
#[cfg(feature = "session-slot")]
pub type SlotSockets<U, S, T> = OneOf<U, OneOf<S, T>>;

/// The link of [`IpStack`] over the datagram sockets `U`, the streams `D` dials and the secure
/// channels `L` dials: its [`IpDriver`] over the place of the three ([`SlotSockets`]).
#[cfg(feature = "session-slot")]
pub type IpDriverOf<U, D, L = NoDial> =
    IpDriver<SlotSockets<U, <D as StreamDial>::Stream, <L as StreamDial>::Stream>>;

#[cfg(feature = "session-slot")]
impl<P> IpDriver<P> {
    /// The stream variant `tag` written in `place`: its link by `make`, where the field lies, then
    /// its tag. What a dial makes in the slot it claimed, so the link is no value of the dial's
    /// frame, beneath which a `tls/` dial runs its handshake.
    ///
    /// # Safety
    /// `tag` is the discriminant of a variant whose field is a stream link, and `make` leaves a
    /// whole link at the place it is handed, which is what the makers of a link in place do
    /// ([`link_over_in`]).
    unsafe fn write_variant(
        place: &mut core::mem::MaybeUninit<Self>,
        tag: u8,
        make: impl FnOnce(
            &mut core::mem::MaybeUninit<crate::stream_link::StreamDriver<P>>,
        ) -> &mut crate::stream_link::StreamDriver<P>,
    ) {
        let base = place.as_mut_ptr().cast::<u8>();
        // SAFETY: a variant of a `repr(u8)` enum is a C struct of its tag and its field, so a
        // stream link's field lies its alignment in, inside the place and aligned for it; `make`
        // leaves a whole link there and `tag` names its variant (the caller's contract), so the
        // place holds a whole value once the tag is written.
        unsafe {
            let field = &mut *base
                .add(core::mem::align_of::<crate::stream_link::StreamDriver<P>>())
                .cast::<core::mem::MaybeUninit<crate::stream_link::StreamDriver<P>>>();
            let _made = make(field);
            base.write(tag);
        }
    }
}

/// A link of the heap profile's stack ([`IpLinks`]), as the session shell's pump reads it: the
/// datagram or stream driver the dial named, behind one pointer, each read going through the
/// driver's own table and nothing else, a reference that counts nothing on the link its session's
/// sink owns (`crate::ip_link::OwnedOpenSet`). The heap profile's sessions already reach their link
/// through a table, so the slot profile's one type for every link, [`IpDriver`], would be a second
/// dispatch under the first there.
///
/// `N` is how the cells the links lie in are counted (`crate::link_cells::CountKind`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type OwnedHeapLink<N = OneTask> = crate::ip_link::OwnedLink<dyn SessionDatagramLink, N>;

/// The link of [`IpLinks`] over the datagram sockets `U` and its streams, beside the kind of link
/// the set `F` adds, as `F` hands it to its session (`SessionLinks::Pump`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type SetPump<N, P, F> = <F as LinkSet<N>>::Pump<IpLink<N, P, <F as LinkSet<N>>::Added>>;

/// What the opening of a link of [`IpLinks`] over `U` and its streams answers: the link as the
/// set `F` hands it to its session ([`SetPump`]), or why it was refused.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type SetOpened<N, P, F> = Result<OpenedLink<SetPump<N, P, F>, N>, LinkOpenError>;

/// The links [`IpLinks`] over `U` and its streams makes, beside the kind of link the set `F`
/// adds, as one type.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type IpLinkOf<N, P, F> = IpLink<N, P, <F as LinkSet<N>>::Added>;

/// The cell a link that opens now is made in (`LinkCell::made`), had once what the link is made
/// of is: refused [`LinkOpenError::Unsupported`] when `fits` says the rows of the build do not name
/// both its ends, read off what the driver is made of
/// ([`stream_ends_fit`](crate::stream_link::stream_ends_fit), [`datagram_ends_fit`]), so a
/// session never stands on a link its faces' rows would have to hold on the heap. A session that
/// lent its links cells places each in one: past them the link is refused
/// [`LinkOpenError::Exhausted`], as one past the session's buffers is, and none is placed on the
/// heap. A link refused is never made, and what it would have been made of (its socket, its
/// buffers) is let go of where it lies.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(crate) fn heap_link<K, N: CountKind>(
    cells: &N::Cells,
    fits: bool,
) -> Result<LinkCell<K, N>, LinkOpenError> {
    if !fits {
        return Err(LinkOpenError::Unsupported);
    }
    CellRc::<K, N>::claim_of(cells)
        .map(LinkCell)
        .ok_or(LinkOpenError::Exhausted)
}

/// The cell of a link that opens, had and not yet written (`heap_link`); let go of unwritten,
/// it goes back.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(crate) struct LinkCell<K, N: CountKind = OneTask>(CellClaim<K, N>);

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<K, N: CountKind> LinkCell<K, N> {
    /// The link `make` writes in the cell's place, which it is handed, as a handle on the cell:
    /// what a stack hands its session as the set of its links reads them, the stack's own type
    /// where the set is closed ([`crate::ip_link::IpLink`]) and its traits' tables where it is
    /// open ([`crate::ip_link::OwnedOpenSet`]). [`LinkOpenError::Exhausted`] when `make` left the
    /// link elsewhere, the cell given back unread.
    /// Inlined: what `make` captures is then written into the cell from where it lies, not first
    /// gathered into the maker on the stack.
    #[inline]
    pub(crate) fn made(
        self,
        make: impl FnOnce(&mut core::mem::MaybeUninit<K>) -> &mut K,
    ) -> Result<CellRc<K, N>, LinkOpenError> {
        self.0.made(make).ok_or(LinkOpenError::Exhausted)
    }
}

/// Every method of the three links, answered by the one this driver is.
macro_rules! either {
    ($self:ident, $link:ident => $body:expr) => {
        match $self {
            IpDriver::Udp($link) => $body,
            IpDriver::Tcp($link) => $body,
            IpDriver::Tls($link) => $body,
            #[cfg(feature = "ws")]
            IpDriver::Ws($link) => $body,
        }
    };
}

impl<P> BoxedLinkDriver for IpDriver<P> {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        either!(self, link => link.send_blocking(bytes, reliability))
    }

    // Forwarded, or every session over this driver would find room on a stream that has none.
    fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        either!(self, link => link.wait_for_room(priority, wait))
    }

    fn tx_slot_acquire(&self, want: usize, priority: Priority) -> Option<TxSlotGrant> {
        either!(self, link => link.tx_slot_acquire(want, priority))
    }

    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        either!(self, link => link.tx_slot_storage(slot))
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        either!(self, link => link.tx_slot_send(slot, start, len, reliability, priority))
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        either!(self, link => link.tx_slot_abort(slot))
    }

    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_spare(&self) -> bool {
        either!(self, link => link.tx_slot_spare())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn tx_slot_claimable(&self) -> bool {
        either!(self, link => link.tx_slot_claimable())
    }

    fn open_blocking(&self) {
        either!(self, link => link.open_blocking())
    }

    fn close_blocking(&self) {
        either!(self, link => link.close_blocking())
    }

    fn link_ends(&self) -> Option<LinkEnds<'_>> {
        either!(self, link => link.link_ends())
    }

    /// The kind of link it is, which a connectivity plane reports (whether the link is streamed,
    /// and how reliable). The NICs its address sits on are not resolved here, so they read as
    /// undetermined and not as none: an answer a link that does not ask the platform cannot give.
    #[cfg(feature = "alloc")]
    fn link_subject(&self) -> Option<&LinkSubject> {
        either!(self, link => link.link_subject())
    }

    fn peer_credential_zid(
        &self,
    ) -> Option<[u8; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES]> {
        either!(self, link => link.peer_credential_zid())
    }

    fn batch_length_prefixed(&self) -> bool {
        either!(self, link => link.batch_length_prefixed())
    }

    fn link_mtu(&self) -> usize {
        either!(self, link => link.link_mtu())
    }

    fn link_rx_capacity(&self) -> usize {
        either!(self, link => link.link_rx_capacity())
    }
}

impl<P> SessionDatagramLink for IpDriver<P> {
    fn service(&self) {
        either!(self, link => link.service())
    }

    fn service_within(&self, max_wait_ms: u64) {
        either!(self, link => link.service_within(max_wait_ms))
    }

    fn uses_wake_budget(&self) -> bool {
        either!(self, link => link.uses_wake_budget())
    }

    #[cfg(feature = "alloc")]
    fn try_recv(&self) -> Option<RxFrame> {
        either!(self, link => link.try_recv())
    }

    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        either!(self, link => link.recv_with(f))
    }

    fn lost(&self) -> Option<LostCause> {
        either!(self, link => link.lost())
    }

    fn take_rx_dropped(&self) -> usize {
        either!(self, link => link.take_rx_dropped())
    }

    fn holds_input(&self) -> bool {
        either!(self, link => link.holds_input())
    }

    fn holds_whole_unit(&self) -> bool {
        either!(self, link => link.holds_whole_unit())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        either!(self, link => link.waits_for_buffer())
    }

    fn owes_write(&self) -> bool {
        either!(self, link => link.owes_write())
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        either!(self, link => link.owes_write_if_free())
    }

    #[cfg(feature = "session-unicast-accept")]
    fn write_owed_now(&self) {
        either!(self, link => link.write_owed_now())
    }

    fn keeps_input(&self) -> bool {
        either!(self, link => link.keeps_input())
    }

    fn keep(&self) {
        either!(self, link => link.keep())
    }

    fn lends_until_next_receive(&self) -> bool {
        either!(self, link => link.lends_until_next_receive())
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<WaitOn> {
        either!(self, link => link.input_wait())
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn room_wait(&self) -> Option<WaitOn> {
        either!(self, link => link.room_wait())
    }
}

/// The place of every socket a stack of [`IpLinks`] over the datagram sockets `U`, the plain
/// streams `D` dials and the secure channels `L` dials holds, for sessions that count as `N` does:
/// a datagram socket of its own (or, in a build that listens on `udp/`, the link socket a port's
/// peer's link holds too, `LinkSocket`), a plain stream and a secure channel, of which the place
/// is the longest ([`crate::erased_socket`]). The place the stack states for its sockets unless
/// its composer states a wider one ([`IpLinks::placed_in`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type IpSockets<U, D, L, N> = OneOf<
    <N as HeldDatagram<U>>::Socket,
    OneOf<<D as StreamDial>::Stream, <L as StreamDial>::Stream>,
>;

/// The socket a datagram link of [`IpLinks`] over the datagram sockets `U` holds, for sessions that
/// count as `Self` does: `U` itself, or, in a build that listens on `udp/`, the link socket that is
/// either a socket of its own or a port's peer (`LinkSocket`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub trait HeldDatagram<U: DatagramSocket>: CountKind {
    /// The socket the link holds.
    type Socket;
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U: DatagramSocket, N: CountKind> HeldDatagram<U> for N {
    #[cfg(not(feature = "udp-listen"))]
    type Socket = U;
    #[cfg(feature = "udp-listen")]
    type Socket = LinkSocket<U, N::Shared, N::Ports>;
}

/// A platform's datagram sockets `U` and the streams its dial `D` opens as the session shell's
/// links on the heap profile: what a node dials opens the link of the protocol it names, and what
/// it accepts on is a datagram link (a stream listener is not written yet). Each link allocates
/// its receive buffer when it opens, a datagram link's sized to the largest datagram and a stream
/// link's to the largest batch with its length, and lends the session `tx_slots` buffers of
/// `tx_capacity` bytes to encode its frames into, at least the slots its session needs and by default
/// each as long as its receive buffer (`TxRegion::for_link`). A session that lends the stack its tables
/// ([`SessionLinks::lend_buffers`]) has every link claim its buffers there instead, and none
/// allocate. A multicast group is joined by the host's joiner `G` ([`IpLinks::with_groups`]);
/// links given none join no group.
///
/// `N` is how the sessions the links serve count the handles on a link
/// (`crate::link_cells::CountKind`), which the cells they are lent are flagged by. Each link they
/// make waits for its input in its own loop, until [`IpLinks::waited_by_owner`] makes its owner
/// the one that waits. `F` is how a session reads the links
/// ([`LinkSet`]): behind their variants' tables, one of a set a stack wrapping these adds to, until
/// [`IpLinks::closed`] says nothing does and the session reads each as [`IpLink`] itself.
///
/// `P` is the place every link of the stack holds its socket in ([`crate::erased_socket`]): the
/// stack's own sockets' ([`IpSockets`]), which a builder that changes them states again, until
/// the composer of these links and others beside them, whose drivers share one body, states one
/// place for all ([`IpLinks::placed_in`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct IpLinks<
    U,
    D,
    L = NoDial,
    G = NoGroups,
    N: CountKind = OneTask,
    F = OwnedOpenSet,
    P = IpSockets<U, D, L, N>,
> {
    local: IpAddr,
    dial: D,
    tls: L,
    groups: G,
    shape: LinkShape<N>,
    /// The book every udp port of these links keeps its peers in and makes its reads through,
    /// over what the session gave its ports ([`SessionLinks::lend_ports`]): the rows and slots it
    /// lent, or the heap's memory counted to what it stated. Links given nothing open no port.
    #[cfg(feature = "udp-listen")]
    ports: Option<crate::udp_link::SharedBook<N::Shared, N::Ports>>,
    /// Where the receive buffers of the groups these links join come from, as the session gave it
    /// ([`SessionLinks::lend_groups`]): a table it lent, or the length of each group's own; a
    /// group of links given none has the transport's own buffer.
    group_rx: N::Groups,
    datagrams: core::marker::PhantomData<fn() -> U>,
    /// The set the links are read as, and the place their sockets are held in.
    set: core::marker::PhantomData<fn() -> (F, P)>,
}

/// What every link of a stack is given besides its socket: the buffers its frames are encoded
/// into, and where the link is placed once made ([`LinkPlace`]). Held by the stack and copied to
/// its listeners, so a link taken off a port is shaped as one dialled.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
struct LinkShape<N: CountKind> {
    tx_slots: usize,
    tx_capacity: usize,
    /// The receive buffer of a datagram link: the largest datagram until the stack is told the
    /// largest batch its sessions receive ([`IpLinks::with_rx_capacity`]).
    datagram_rx: usize,
    /// Where every link's buffers are taken ([`SessionLinks::lend_buffers`]): the tables of the
    /// session the links serve when it lent the stack some, where every link claims its buffers
    /// and none allocates; the link's own otherwise, or always where the kind's buffers are the
    /// heap's.
    lent: N::Buffers,
    place: LinkPlace<N>,
    /// Whether a stream dial is left under way or made in the call that begins it
    /// ([`SessionLinks::dial_in_flight`]).
    #[cfg(feature = "dial-in-flight")]
    dials_in_flight: bool,
    /// Whether a dial reads the address its endpoint writes with wz's reader
    /// ([`SessionLinks::read_dial_addresses`]).
    #[cfg(feature = "dial-address-reader")]
    reads_dial_addresses: bool,
}

// Not derived: a derive would ask `N: Clone`, and `N` names a kind of count, not a value.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> Clone for LinkShape<N> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> Copy for LinkShape<N> {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> Default for LinkShape<N> {
    fn default() -> Self {
        Self {
            tx_slots: 0,
            tx_capacity: 0,
            datagram_rx: UDP_RX_CAPACITY,
            lent: Default::default(),
            place: LinkPlace::default(),
            #[cfg(feature = "dial-in-flight")]
            dials_in_flight: true,
            #[cfg(feature = "dial-address-reader")]
            reads_dial_addresses: true,
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> LinkShape<N> {
    /// The same shape for sessions that count a link's handles as `M` does. The cells are the
    /// one part a kind of count flags, and none are lent before a session lends them
    /// ([`SessionLinks::lend_cells`]), so the shape is changed before that and has none.
    fn counted_by<M: CountKind>(self) -> LinkShape<M> {
        debug_assert!(
            self.place.cells.table().is_none() && self.lent.tables().is_none(),
            "cells and buffers are lent after the links are made"
        );
        LinkShape {
            tx_slots: self.tx_slots,
            tx_capacity: self.tx_capacity,
            datagram_rx: self.datagram_rx,
            lent: Default::default(),
            place: LinkPlace {
                owner_waits: self.place.owner_waits,
                #[cfg(feature = "tx-stream-owed")]
                owes_streams: self.place.owes_streams,
                cells: Default::default(),
            },
            #[cfg(feature = "dial-in-flight")]
            dials_in_flight: self.dials_in_flight,
            #[cfg(feature = "dial-address-reader")]
            reads_dial_addresses: self.reads_dial_addresses,
        }
    }
}

/// Where a link of a stack is placed once made, and whether its owner waits for its input: the
/// part of the stack's shape a link still needs once its buffers are claimed, so a dial whose
/// stream is still being made holds this and not the whole shape (`PendingStream`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
struct LinkPlace<N: CountKind> {
    owner_waits: bool,
    /// Whether a stream link keeps what its stream did not take ([`SessionLinks::owe_streams`]).
    #[cfg(feature = "tx-stream-owed")]
    owes_streams: bool,
    /// Where every link is placed ([`SessionLinks::lend_cells`]): in a cell of the session's
    /// table when it lent the stack one, and none on the heap; on the heap otherwise.
    cells: N::Cells,
}

// Not derived, as `LinkShape`'s are not.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> Clone for LinkPlace<N> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> Copy for LinkPlace<N> {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> Default for LinkPlace<N> {
    fn default() -> Self {
        Self {
            owner_waits: false,
            #[cfg(feature = "tx-stream-owed")]
            owes_streams: true,
            cells: Default::default(),
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> LinkPlace<N> {
    /// The `tcp/` link over the connected `socket`, over the buffers `rx` and `tx`, held in the
    /// socket place `P` of the stack that opens it, read as the set `F` reads its links: refused when the build's rows do not name both its ends, written where
    /// it lies, in a cell when the stack was lent some, and waited on by its owner when the stack
    /// says so. Out of line: a
    /// dial, a dial made later and a port's accept each open one, and one body serves them.
    #[inline(never)]
    fn tcp<S, P, F>(&self, socket: S, rx: RxOf<N>, tx: TxOf<N>) -> SetOpened<N, P, F>
    where
        S: StreamSocket + 'static,
        N::Flag: HoldsSocket<S>,
        P: 'static,
        F: LinkSet<N>,
    {
        let fits = stream_ends_fit(&socket);
        IpLink::<N, P, F::Added>::open_tcp::<F>(&self.cells, fits, |place| {
            let link = link_over_in(place, socket, rx, tx);
            if self.owner_waits {
                link.wait_by_owner();
            }
            #[cfg(feature = "tx-stream-owed")]
            link.owe_stream(self.owes_streams);
            link
        })
    }

    /// [`Self::tcp`] for a `tls/` link over the secure channel `channel`.
    #[inline(never)]
    fn tls<T, P, F>(&self, channel: T, rx: RxOf<N>, tx: TxOf<N>) -> SetOpened<N, P, F>
    where
        T: StreamSocket + 'static,
        N::Flag: HoldsSocket<T>,
        P: 'static,
        F: LinkSet<N>,
    {
        let fits = stream_ends_fit(&channel);
        IpLink::<N, P, F::Added>::open_tls::<F>(&self.cells, fits, |place| {
            let link = link_over_in(place, channel, rx, tx);
            if self.owner_waits {
                link.wait_by_owner();
            }
            #[cfg(feature = "tx-stream-owed")]
            link.owe_stream(self.owes_streams);
            link
        })
    }

    /// The `udp/` link over `socket`, over the buffers `rx` and `tx`, as [`Self::tcp`] opens a
    /// stream's: its replies go to `peer` (a dial's end), or to whoever first opens a session when
    /// there is none (an acceptor's). In a build that listens on `udp/` the socket is held as the
    /// link socket a port's peer's link holds too (`LinkSocket`), so every datagram link is one
    /// driver. Left to the compiler to inline: a build that only dials has one caller, and a body
    /// of its own there would add a call and save nothing.
    fn udp<U, P, F>(
        &self,
        socket: U,
        peer: Option<SocketAddr>,
        rx: RxOf<N>,
        tx: TxOf<N>,
    ) -> SetOpened<N, P, F>
    where
        U: DatagramSocket + 'static,
        N::Flag: HoldsDatagram<U, N>,
        P: 'static,
        F: LinkSet<N>,
    {
        #[cfg(feature = "udp-listen")]
        let socket = LinkSocket::<U, N::Shared, N::Ports>::Own(socket);
        let fits = datagram_ends_fit(&socket, peer);
        IpLink::<N, P, F::Added>::open_udp::<F>(&self.cells, fits, |place| {
            let link = UdpDriver::with_peer_in(place, socket, peer, rx, tx);
            if self.owner_waits {
                link.wait_by_owner();
            }
            link
        })
    }

    /// [`Self::udp`] for the link of the peer `peer` a `udp/` port told apart, over its share
    /// of the port: the same variant and driver as a socket of the stack's own (`LinkSocket`).
    #[cfg(feature = "udp-listen")]
    fn peer<U, P, F>(
        &self,
        share: PortPeerOf<U, N>,
        peer: SocketAddr,
        rx: RxOf<N>,
        tx: TxOf<N>,
    ) -> SetOpened<N, P, F>
    where
        U: DatagramSocket + 'static,
        N::Flag: HoldsDatagram<U, N>,
        P: 'static,
        F: LinkSet<N>,
    {
        let share = LinkSocket::<U, N::Shared, N::Ports>::Port(share);
        let fits = datagram_ends_fit(&share, Some(peer));
        IpLink::<N, P, F::Added>::open_udp::<F>(&self.cells, fits, |place| {
            let link = UdpDriver::with_peer_in(place, share, Some(peer), rx, tx);
            if self.owner_waits {
                link.wait_by_owner();
            }
            link
        })
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> LinkShape<N> {
    /// The buffers of a link that opens now, its own receive buffer `rx` bytes long: claimed from
    /// the session's tables when it lent some, and [`LinkOpenError::Exhausted`] when they have none
    /// left, so a session whose tables are full opens no link; allocated otherwise.
    fn buffers(&self, rx: usize) -> Result<LinkBuffers<N>, LinkOpenError> {
        self.lent.buffers(rx, self.tx_slots, self.tx_capacity)
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, D> IpLinks<U, D>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
{
    /// Links bound on the node's own address `local` (the unspecified address of a family for
    /// every interface of the host), whose `tcp/` links run over the streams `dial` opens, and
    /// which carry no `tls/` link until [`IpLinks::with_tls`] gives them one. A dial to a peer of
    /// the other family binds the unspecified address of the peer's (`udp_link::dial_bind`).
    pub fn new(local: impl Into<IpAddr>, dial: D) -> Self {
        Self {
            local: local.into(),
            dial,
            tls: NoDial,
            groups: NoGroups,
            shape: LinkShape::default(),
            #[cfg(feature = "udp-listen")]
            ports: None,
            group_rx: Default::default(),
            datagrams: core::marker::PhantomData,
            set: core::marker::PhantomData,
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, F, P> IpLinks<U, D, L, G, N, F, P>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner,
    F: LinkSet<N>,
    P: 'static,
{
    /// The same links, for sessions that count the handles on a link as `M` does
    /// ([`SessionLinks`]'s `N`): asked before a session is opened over them, which is when it
    /// lends them its cells. Their sockets are held in the place of the sockets they count so
    /// ([`IpSockets`]), which a composer that states a wider one states after this.
    pub fn counted_by<M: CountKind>(self) -> IpLinks<U, D, L, G, M, F> {
        #[cfg(feature = "udp-listen")]
        debug_assert!(
            self.ports.is_none(),
            "a port's memory is given after the links are made"
        );
        debug_assert!(
            self.group_rx.table().is_none(),
            "the groups' buffers are lent after the links are made"
        );
        IpLinks {
            local: self.local,
            dial: self.dial,
            tls: self.tls,
            groups: self.groups,
            shape: self.shape.counted_by(),
            #[cfg(feature = "udp-listen")]
            ports: None,
            group_rx: Default::default(),
            datagrams: self.datagrams,
            set: core::marker::PhantomData,
        }
    }

    /// The same links, whose `tls/` links run over the secure channels `tls` opens, held in the
    /// place of the sockets they then hold ([`IpSockets`]), which a composer that states a wider
    /// one states after this.
    pub fn with_tls<S: StreamDial>(self, tls: S) -> IpLinks<U, D, S, G, N, F> {
        IpLinks {
            local: self.local,
            dial: self.dial,
            tls,
            groups: self.groups,
            shape: self.shape,
            #[cfg(feature = "udp-listen")]
            ports: self.ports,
            group_rx: self.group_rx,
            datagrams: self.datagrams,
            set: core::marker::PhantomData,
        }
    }

    /// The same links, which join the multicast groups `groups` joins
    /// ([`SessionLinks::open_group`]).
    pub fn with_groups<J: GroupJoiner>(self, groups: J) -> IpLinks<U, D, L, J, N, F, P> {
        IpLinks {
            local: self.local,
            dial: self.dial,
            tls: self.tls,
            groups,
            shape: self.shape,
            #[cfg(feature = "udp-listen")]
            ports: self.ports,
            group_rx: self.group_rx,
            datagrams: self.datagrams,
            set: self.set,
        }
    }

    /// The same links, whose owner waits for their input ([`SessionDatagramLink::input_wait`]):
    /// what holds a session behind a lock and waits for it outside the lock. Each link whose socket
    /// can be waited on that way does not wait in its loop; one whose socket cannot still does.
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.shape.place.owner_waits = true;
        self
    }

    /// The same links, read by their sessions as the one type they are ([`IpLink`]): what a build
    /// whose sessions open over these links and no others states, so that each call a session's
    /// read makes on a link is the tag test and the variant's body, and no table is reached. `X` is
    /// the one kind of link the build's composer adds beside these, held as that type's
    /// [`IpLink::Added`] ([`crate::session_drive::HoldsLink`]); [`crate::ip_link::NoLink`] where
    /// it adds none. `K` are the kinds of link the stacks wrapping these add, each placed as an
    /// added variant of the same type ([`PlacesLink`]); [`crate::ip_link::NoKinds`] where no
    /// stack wraps them.
    #[must_use]
    pub fn closed<X: SessionDatagramLink + BoxedLinkDriver + 'static, K: AddedKinds>(
        self,
    ) -> IpLinks<U, D, L, G, N, ClosedSet<X, K>, P> {
        IpLinks {
            local: self.local,
            dial: self.dial,
            tls: self.tls,
            groups: self.groups,
            shape: self.shape,
            #[cfg(feature = "udp-listen")]
            ports: self.ports,
            group_rx: self.group_rx,
            datagrams: self.datagrams,
            set: core::marker::PhantomData,
        }
    }

    /// The same links, whose sockets are held in the place `Q` the composer of these links and
    /// others beside them states for all their sockets, so that the drivers of both are one body
    /// ([`crate::erased_socket`]). A place that does not hold every socket of these links
    /// ([`IpSockets`]) does not compile.
    #[must_use]
    pub fn placed_in<Q: 'static>(self) -> IpLinks<U, D, L, G, N, F, Q> {
        const {
            assert!(
                ErasedSocket::<Q>::fits::<IpSockets<U, D, L, N>>(),
                "the place does not hold every socket of the links"
            );
        }
        IpLinks {
            local: self.local,
            dial: self.dial,
            tls: self.tls,
            groups: self.groups,
            shape: self.shape,
            #[cfg(feature = "udp-listen")]
            ports: self.ports,
            group_rx: self.group_rx,
            datagrams: self.datagrams,
            set: core::marker::PhantomData,
        }
    }

    /// Links that lend the session `slots` buffers of `bytes` each to encode its frames into, as
    /// a datagram stack's do: `bytes` is the batch the sessions negotiate, and a link holds at
    /// least the slots its session needs whatever `slots` says (`TxRegion::for_link`).
    #[must_use]
    pub fn with_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx_slots = slots;
        self.shape.tx_capacity = bytes;
        self
    }

    /// Links whose datagram links receive into buffers of `bytes` each, in place of the largest
    /// datagram: the batch the sessions advertise, which no peer's batch exceeds once the two
    /// have negotiated, as zenoh-pico's UDP link reads into a buffer of its own batch size. A node
    /// with a small heap pays its batch a link and not 64 KiB. The figure is taken between one byte
    /// and the largest datagram; a stream link keeps the largest batch with its length, which its
    /// framing needs before the batch is known.
    #[must_use]
    pub fn with_rx_capacity(mut self, bytes: usize) -> Self {
        self.shape.datagram_rx = bytes.clamp(1, UDP_RX_CAPACITY);
        self
    }

    /// The receive buffer each datagram link of these links opens with.
    pub fn datagram_rx_capacity(&self) -> usize {
        self.shape.datagram_rx
    }

    /// The link of a dial to `to`, before it is shared. A stack that cannot make a socket, or
    /// whose session's tables have no buffers left, is [`LinkOpenError::Exhausted`]; a connection
    /// the other end does not take is [`LinkOpenError::Refused`]; a protocol the links do not
    /// carry (a `tls/` dial on links given no secure channel) is [`LinkOpenError::Unsupported`],
    /// before any buffer is claimed; buffers claimed before a refusal go back with it.
    pub fn dial(&self, to: Locator) -> SetOpened<N, P, F> {
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        match ip.proto {
            LinkProto::Udp if !U::CARRIED => Err(LinkOpenError::Unsupported),
            LinkProto::Udp => {
                let (rx, tx) = self.shape.buffers(self.shape.datagram_rx)?;
                // Port 0 has the stack choose a free one, one per initiator session.
                let socket = U::bind(dial_bind(self.local, ip.at)).map_err(bind_refused::<U>)?;
                self.shape.place.udp::<U, P, F>(socket, Some(ip.at), rx, tx)
            }
            LinkProto::Tcp if !D::CARRIED => Err(LinkOpenError::Unsupported),
            LinkProto::Tcp => {
                let (rx, tx) = self.shape.buffers(STREAM_RX_CAPACITY)?;
                let socket = self.dial.dial(ip.at)?;
                self.shape.place.tcp::<D::Stream, P, F>(socket, rx, tx)
            }
            LinkProto::Tls if !L::CARRIED => Err(LinkOpenError::Unsupported),
            LinkProto::Tls => {
                let (rx, tx) = self.shape.buffers(STREAM_RX_CAPACITY)?;
                let channel = self.tls.dial(ip.at)?;
                self.shape.place.tls::<L::Stream, P, F>(channel, rx, tx)
            }
        }
    }
}

/// Whether a stack of datagram sockets `U`, plain streams `D` and secure channels `L` opens a
/// link to an IPv6 end: one protocol it carries does. What `Bind::IPV6` and `SessionLinks::IPV6`
/// answer for it.
#[cfg(any(feature = "session-slot", feature = "alloc"))]
pub(crate) const fn opens_ipv6<U: DatagramSocket, D: StreamDial, L: StreamDial>() -> bool {
    (U::CARRIED && U::IPV6) || (D::CARRIED && D::IPV6) || (L::CARRIED && L::IPV6)
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, F, P> SessionLinks<N> for IpLinks<U, D, L, G, N, F, P>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner,
    F: LinkSet<N>,
    P: 'static,
{
    type Pump = SetPump<N, P, F>;

    #[cfg(feature = "dial-in-flight")]
    type Dial = IpDial<D::Stream, L::Stream, P, N, F>;

    // The transport of the host's joiner the links were given, held by the group's session as
    // its own type.
    type Group = G::Transport;

    type Listener = IpListenerOf<U, D::Stream, L::Stream, P, N, F>;

    // Every link of these is made in the call that begins its dial, a stream's connect waited for
    // there as zenoh-pico's open waits for it, so a dial is its made link.
    #[cfg(not(feature = "dial-in-flight"))]
    type Dial = Dialled<Self::Pump, N>;

    const IPV6: bool = opens_ipv6::<U, D, L>();

    // The platform whose sockets these are resolves a name for each of its links, as its waits
    // wait on each of them.
    const RESOLVES: bool = U::RESOLVES;

    fn resolve(
        &self,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        U::resolve(name, found)
    }

    // The waits of the platform whose sockets these are: its streams, the secure channels over
    // them and its groups name handles of the same platform as its datagram sockets do.
    type Waits = U::Waits;

    fn waits(&self) -> U::Waits {
        U::Waits::default()
    }

    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        let (rx, tx) = self.shape.buffers(self.shape.datagram_rx)?;
        // The peer is whoever opens a session first; the driver is bound by its InitSyn.
        let socket = U::bind(SocketAddr::new(self.local, port)).map_err(bind_refused::<U>)?;
        self.shape.place.udp::<U, P, F>(socket, None, rx, tx)
    }

    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        self.dial(to)
    }

    /// Every link these links open from now on, dialled or taken off a port that is listened on
    /// after this, takes its buffers through `tables`.
    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.shape.lent = tables;
    }

    /// The cell every link of these takes: one link of the stack's one type, whose variant is a
    /// datagram link, a link of a `udp/` port's peer, a plain stream's or a secure channel's. The
    /// kind the set adds is a variant of the type too, though none of its links is made in a cell
    /// a session lent (`crate::session_drive::HoldsLink`).
    const LINK_CELL_BYTES: usize = CellRc::<IpLinkOf<N, P, F>>::cell_bytes();

    /// Every link these links open from now on, dialled or taken off a port that is listened on
    /// after this, is placed through `cells`.
    fn lend_cells(&mut self, cells: N::Cells) {
        self.shape.place.cells = cells;
    }

    /// Every stream link these links open from now on, dialled or taken off a port that is
    /// listened on after this, keeps what its stream did not take as `owes` says.
    #[cfg(feature = "tx-stream-owed")]
    fn owe_streams(&mut self, owes: bool) {
        self.shape.place.owes_streams = owes;
    }

    /// Every stream dial these links begin from now on is left under way, or made in the call
    /// that begins it, as `in_flight` says.
    #[cfg(feature = "dial-in-flight")]
    fn dial_in_flight(&mut self, in_flight: bool) {
        self.shape.dials_in_flight = in_flight;
    }

    /// Every dial over these links from now on reads the address its endpoint writes with wz's
    /// reader, or hands the resolver every host, as `reads` says.
    #[cfg(feature = "dial-address-reader")]
    fn read_dial_addresses(&mut self, reads: bool) {
        self.shape.reads_dial_addresses = reads;
    }

    #[cfg(feature = "dial-address-reader")]
    fn reads_dial_addresses(&self) -> bool {
        self.shape.reads_dial_addresses
    }

    /// Every udp port these links listen on from now on keeps its peers and their datagrams in
    /// what `ports` gives, which the ports share through one book on the heap: the bytes of its
    /// cell when the heap refuses it, and the links open no port. A source that gives nothing (a
    /// session that lent its ports nothing, or sized nothing) leaves the links with no port.
    #[cfg(feature = "udp-listen")]
    fn lend_ports(&mut self, ports: N::Ports) -> Result<(), usize> {
        self.ports = crate::udp_link::shared_book::<N::Shared, N::Ports>(ports)?;
        Ok(())
    }

    /// Every group these links join from now on takes its receive buffer through `groups`.
    fn lend_groups(&mut self, groups: N::Groups) {
        self.group_rx = groups;
    }

    /// A `tcp/` dial begins its connection and a `tls/` one its channel's (the connection under
    /// it, then its handshake), and each is asked for its stream later (`PendingStream`); a
    /// datagram link has no connection to wait for. Links told to make their dials in the call
    /// ([`SessionLinks::dial_in_flight`]) make each as a build without `dial-in-flight` does,
    /// waiting for its connection here, so a refused one is refused here and the walk over a
    /// host's addresses passes on at once. A protocol the links do not carry is refused
    /// before any buffer is claimed, and every protocol's buffers are claimed in this one place,
    /// before its socket is opened, and held by a stream's dial until its link is made: a refused
    /// or abandoned dial gives them back. Out of line: every address a dial begins at, the one an
    /// endpoint's text names and each of a host's (`crate::dial`), is begun by this one body.
    #[cfg(feature = "dial-in-flight")]
    #[inline(never)]
    fn begin_initiator(&self, to: Locator) -> Result<Self::Dial, LinkOpenError> {
        if !self.shape.dials_in_flight {
            return self.dial(to).map(IpDial::from);
        }
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        let rx = match ip.proto {
            LinkProto::Udp if U::CARRIED => self.shape.datagram_rx,
            LinkProto::Tcp if D::CARRIED => STREAM_RX_CAPACITY,
            LinkProto::Tls if L::CARRIED => STREAM_RX_CAPACITY,
            _ => return Err(LinkOpenError::Unsupported),
        };
        let buffers = self.shape.buffers(rx)?;
        match ip.proto {
            LinkProto::Udp => {
                let (rx, tx) = buffers;
                // Port 0 has the stack choose a free one, one per initiator session.
                let socket = U::bind(dial_bind(self.local, ip.at)).map_err(bind_refused::<U>)?;
                self.shape
                    .place
                    .udp::<U, P, F>(socket, Some(ip.at), rx, tx)
                    .map(IpDial::from)
            }
            LinkProto::Tcp => Ok(IpDial(IpDialing::Tcp(PendingStream {
                socket: Some(self.dial.dial_started(ip.at)?),
                buffers: Some(buffers),
                place: self.shape.place,
            }))),
            LinkProto::Tls => Ok(IpDial(IpDialing::Tls(PendingStream {
                socket: Some(self.tls.dial_started(ip.at)?),
                buffers: Some(buffers),
                place: self.shape.place,
            }))),
        }
    }

    /// The link of a dial to `to`, made before this returns (`Self::dial`): a `tcp/` or `tls/`
    /// stream connects and waits for its connection (`StreamDial::dial`), as zenoh-pico's open
    /// does, so a connection the other end refuses is refused here, and the walk over a host's
    /// addresses (`crate::dial`) passes to the next one at once. Out of line: every address a dial
    /// begins at, the one an endpoint's text names and each of a host's, is begun by this one body.
    #[cfg(not(feature = "dial-in-flight"))]
    #[inline(never)]
    fn begin_initiator(&self, to: Locator) -> Result<Self::Dial, LinkOpenError> {
        self.dial(to).map(Dialled::new)
    }

    /// A `tcp/` listener over the stack's stream dial, a `tls/` one over its secure channel's
    /// (the channel's own listening half, which completes each handshake before the link sees the
    /// connection), or, with `udp-listen`, a `udp/` one over one datagram socket, whose peers are
    /// told apart by the address each datagram came from (`UdpPort`).
    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        let Some(ip) = at.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        match ip.proto {
            #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
            LinkProto::Udp if U::CARRIED => {
                // A port's memory is what its session gave the links' ports: links given none have
                // no port, and a port its book has no memory for (a lent table with no slot free
                // to read into, a heap with no room for its read buffer) is not opened, nor one
                // whose cell the heap refuses, as a stack with no port left opens none. Asked
                // before the socket is bound, so a refused port binds nothing.
                let book = self.ports.as_ref().ok_or(LinkOpenError::Exhausted)?;
                let socket = U::bind(ip.at).map_err(bind_refused::<U>)?;
                let port = UdpPort::in_book(socket, book).ok_or(LinkOpenError::Exhausted)?;
                Ok(IpListenerOf::Udp(IpUdpListener {
                    port: CellRc::try_on_heap(port).ok_or(LinkOpenError::Exhausted)?,
                    shape: self.shape,
                    set: core::marker::PhantomData,
                }))
            }
            LinkProto::Tcp if D::CARRIED => {
                let listener = self.dial.listen(ip.at)?;
                Ok(IpListenerOf::Tcp(IpListener {
                    listener,
                    shape: self.shape,
                    set: core::marker::PhantomData,
                }))
            }
            LinkProto::Tls if L::CARRIED => {
                let listener = self.tls.listen(ip.at)?;
                Ok(IpListenerOf::Tls(IpTlsListener {
                    listener,
                    shape: self.shape,
                    set: core::marker::PhantomData,
                }))
            }
            _ => Err(LinkOpenError::Unsupported),
        }
    }

    /// The group `group` names, joined by the host's joiner the links were given
    /// ([`IpLinks::with_groups`]); links given none refuse it as unsupported. A group receives into
    /// what the session gave the links' groups ([`SessionLinks::lend_groups`]): a buffer of the
    /// table it lent, finding every one held being [`LinkOpenError::Exhausted`] before the joiner
    /// is asked, or one of the transport's own of the length it sized; given none, the
    /// transport's own of the largest datagram it reads whole.
    fn open_group(
        &self,
        _endpoint: &str,
        group: &GroupLocator,
    ) -> Result<G::Transport, LinkOpenError> {
        let rx = self.group_rx.buffer()?;
        self.groups.join(group, rx)
    }
}

/// A stack whose set is open places a wrapping stack's link behind its tables, in a cell of the
/// link's own type, held by its sink, the one owner, and read by its pump through a reference
/// ([`OwnedOpenSet`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, K: AddedKind, P> PlacesLink<K, N>
    for IpLinks<U, D, L, G, N, OwnedOpenSet, P>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner,
    P: 'static,
{
    type Placed = CellRc<K::Driver, N>;

    fn place(
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(&mut core::mem::MaybeUninit<K::Driver>) -> &mut K::Driver,
    ) -> Result<Self::Placed, LinkOpenError> {
        crate::ip_link::placed_behind_tables::<K::Driver, N>(cells, fits, make)
    }

    fn driver(placed: &Self::Placed) -> Option<&K::Driver> {
        Some(placed)
    }

    fn opened(placed: Self::Placed) -> OpenedLink<Self::Pump, N> {
        // Placed just now, the cell has the one handle.
        crate::ip_link::owned_open_opened(placed)
    }
}

/// A stack whose set is closed over the `ws/` kind places that kind's link as its one type's
/// added variant, in a cell of the session's table, read and sent through with no table.
#[cfg(all(feature = "ws", feature = "alloc", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, X, K, P> PlacesLink<WsKind<K::Ws>, N>
    for IpLinks<U, D, L, G, N, ClosedSet<X, K>, P>
where
    ClosedSet<X, K>: LinkSet<N, Added = AddedLink<X, K>>,
    P: 'static,
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: AddedKinds,
{
    type Placed = CellRc<IpLinkOf<N, P, ClosedSet<X, K>>, N>;

    fn place(
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(&mut core::mem::MaybeUninit<K::Ws>) -> &mut K::Ws,
    ) -> Result<Self::Placed, LinkOpenError> {
        // SAFETY: `WS` is the discriminant of the added link's variant whose field is a
        // `K::Ws`, which `make` leaves whole, as a maker of a driver in place does.
        unsafe {
            IpLink::<N, P, AddedLink<X, K>>::place_added(cells, fits, crate::ip_link::WS, make)
        }
    }

    fn driver(placed: &Self::Placed) -> Option<&K::Ws> {
        crate::ip_link::ws_of(placed)
    }

    fn opened(placed: Self::Placed) -> OpenedLink<Self::Pump, N> {
        // A closed set hands its link on as its own type: the tables' form is never asked.
        <ClosedSet<X, K> as LinkSet<N>>::opened(placed, crate::session_drive::DynLink::ref_into_dyn)
    }
}

/// A stack whose set is closed over the `serial/` kind places that kind's link as its one type's
/// added variant, in a cell of the session's table, read and sent through with no table.
#[cfg(all(feature = "serial", feature = "alloc", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, X, K, P> PlacesLink<SerialKind<K::Serial>, N>
    for IpLinks<U, D, L, G, N, ClosedSet<X, K>, P>
where
    ClosedSet<X, K>: LinkSet<N, Added = AddedLink<X, K>>,
    P: 'static,
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: AddedKinds,
{
    type Placed = CellRc<IpLinkOf<N, P, ClosedSet<X, K>>, N>;

    fn place(
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(&mut core::mem::MaybeUninit<K::Serial>) -> &mut K::Serial,
    ) -> Result<Self::Placed, LinkOpenError> {
        // SAFETY: `SERIAL` is the discriminant of the added link's variant whose field is a
        // `K::Serial`, which `make` leaves whole, as a maker of a driver in place does.
        unsafe {
            IpLink::<N, P, AddedLink<X, K>>::place_added(cells, fits, crate::ip_link::SERIAL, make)
        }
    }

    fn driver(placed: &Self::Placed) -> Option<&K::Serial> {
        crate::ip_link::serial_of(placed)
    }

    fn opened(placed: Self::Placed) -> OpenedLink<Self::Pump, N> {
        // A closed set hands its link on as its own type: the tables' form is never asked.
        <ClosedSet<X, K> as LinkSet<N>>::opened(placed, crate::session_drive::DynLink::ref_into_dyn)
    }
}

/// A stack whose set is closed over the `unixpipe/` kind places that kind's link as its one
/// type's added variant, in a cell of the session's table, read and sent through with no table.
#[cfg(all(feature = "unixpipe", feature = "alloc", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, X, K, P> PlacesLink<PipeKind<K::Pipe>, N>
    for IpLinks<U, D, L, G, N, ClosedSet<X, K>, P>
where
    ClosedSet<X, K>: LinkSet<N, Added = AddedLink<X, K>>,
    P: 'static,
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner,
    X: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: AddedKinds,
{
    type Placed = CellRc<IpLinkOf<N, P, ClosedSet<X, K>>, N>;

    fn place(
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(&mut core::mem::MaybeUninit<K::Pipe>) -> &mut K::Pipe,
    ) -> Result<Self::Placed, LinkOpenError> {
        // SAFETY: `PIPE` is the discriminant of the added link's variant whose field is a
        // `K::Pipe`, which `make` leaves whole, as a maker of a driver in place does.
        unsafe {
            IpLink::<N, P, AddedLink<X, K>>::place_added(cells, fits, crate::ip_link::PIPE, make)
        }
    }

    fn driver(placed: &Self::Placed) -> Option<&K::Pipe> {
        crate::ip_link::pipe_of(placed)
    }

    fn opened(placed: Self::Placed) -> OpenedLink<Self::Pump, N> {
        // A closed set hands its link on as its own type: the tables' form is never asked.
        <ClosedSet<X, K> as LinkSet<N>>::opened(placed, crate::session_drive::DynLink::ref_into_dyn)
    }
}

/// A dial of [`IpLinks`] ([`SessionLinks::begin_initiator`]): a link made when it was begun, or a
/// `tcp/` (`S`) or `tls/` (`T`) stream still being made, whose link is one of the stack's links
/// (datagram links beside them), holding its socket in the stack's place `P`, read as the set `F`
/// reads them.
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "dial-in-flight"
))]
pub struct IpDial<S, T, P, N: CountKind = OneTask, F = OwnedOpenSet>(IpDialing<S, T, P, N, F>)
where
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    P: 'static,
    F: LinkSet<N>;

/// Where an [`IpDial`] stands: its link made, or a stream of either protocol being made.
// A dial is held by value in its face's row of the dials, a place the session reserved, so a
// stream being made is not boxed to bring the made link's variant to its size: that would be an
// allocation for each dial.
#[allow(clippy::large_enum_variant)]
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "dial-in-flight"
))]
enum IpDialing<S, T, P, N: CountKind, F>
where
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    P: 'static,
    F: LinkSet<N>,
{
    Made(Dialled<SetPump<N, P, F>, N>),
    Tcp(PendingStream<S, N>),
    Tls(PendingStream<T, N>),
}

#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "dial-in-flight"
))]
impl<S, T, P, N: CountKind, F> PendingDial<SetPump<N, P, F>, N> for IpDial<S, T, P, N, F>
where
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N::Flag: HoldsSocket<S> + HoldsSocket<T>,
    P: 'static,
    F: LinkSet<N>,
{
    fn poll(&mut self) -> Option<SetOpened<N, P, F>> {
        match &mut self.0 {
            IpDialing::Made(made) => made.poll(),
            IpDialing::Tcp(stream) => {
                let place = stream.place;
                let connected = stream.connected()?;
                Some(connected.and_then(|(socket, (rx, tx))| place.tcp::<S, P, F>(socket, rx, tx)))
            }
            IpDialing::Tls(stream) => {
                let place = stream.place;
                let connected = stream.connected()?;
                Some(
                    connected.and_then(|(channel, (rx, tx))| place.tls::<T, P, F>(channel, rx, tx)),
                )
            }
        }
    }
}

#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "dial-in-flight"
))]
impl<S, T, P, N: CountKind, F> From<OpenedLink<SetPump<N, P, F>, N>> for IpDial<S, T, P, N, F>
where
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    P: 'static,
    F: LinkSet<N>,
{
    fn from(opened: OpenedLink<SetPump<N, P, F>, N>) -> Self {
        Self(IpDialing::Made(Dialled::new(opened)))
    }
}

/// A stream dial whose stream `P` is being made (a `tcp/` connection, or a `tls/` channel's
/// connection and handshake), with the buffers claimed for its link and where the link is placed
/// once the stream says it is made: the dial that holds it makes the link of its protocol.
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "dial-in-flight"
))]
struct PendingStream<P: StreamSocket + 'static, N: CountKind> {
    socket: Option<P>,
    buffers: Option<LinkBuffers<N>>,
    place: LinkPlace<N>,
}

/// A stream made, with the buffers claimed for its link ([`PendingStream::connected`]).
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "dial-in-flight"
))]
type StreamMade<P, N> = (P, LinkBuffers<N>);

#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "dial-in-flight"
))]
impl<P: StreamSocket + 'static, N: CountKind> PendingStream<P, N> {
    /// The stream and the buffers of its link, once the stream is made; the refusal, once the other
    /// end or the stack refused it, the buffers given back; `None` while it is still being made, and
    /// after it has answered.
    fn connected(&mut self) -> Option<Result<StreamMade<P, N>, LinkOpenError>> {
        match self.socket.as_mut()?.connected() {
            Ok(false) => None,
            // The stack's own answer to the connect, or the channel's to its handshake: the other
            // end did not take the link.
            Err(_) => {
                self.socket = None;
                self.buffers = None;
                Some(Err(LinkOpenError::Refused))
            }
            Ok(true) => {
                let socket = self.socket.take()?;
                let buffers = self.buffers.take()?;
                Some(Ok((socket, buffers)))
            }
        }
    }
}

/// The rest of a stack's links beside a port's own socket, which its listener holds none of and
/// names, so that what it yields is a link of the stack: two of the stack's sockets' types (`A`,
/// `B`), the place they are held in (`P`) and the set that reads them (`F`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
type StackBeside<A, B, P, F> = core::marker::PhantomData<fn() -> (A, B, P, F)>;

/// The accepting end of the `udp/` port a stack listens on: the one socket every peer that opens
/// a session sends to ([`UdpPort`]), which yields a link for each source whose `InitSyn` it takes,
/// shaped as the stack's links are and run as an acceptor's. The link's socket is the peer's share
/// of the port, so the session reads that peer's datagrams alone and its replies leave by the port
/// the peer sent to. Each link's buffers are claimed as a dialled link's are, from the session's
/// tables when it lent the stack some; the port reads and holds the datagrams it sorts for each
/// peer in what its session gave the stack's ports ([`SessionLinks::lend_ports`]).
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct IpUdpListener<U: DatagramSocket, S, T, P, N: CountKind, F> {
    /// The port, shared by the listener and every peer's link, which may be held by faces on
    /// several threads: counted as what the links share is.
    port: CellRc<UdpPort<U, N::Shared, N::Ports>, N::Shared>,
    shape: LinkShape<N>,
    /// The stack's links (its streams `S` and `T`), held in the place `P` and read as the
    /// set `F` reads them.
    set: StackBeside<S, T, P, F>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<U, S, T, P, N: CountKind, F> LinkListener<SetPump<N, P, F>, N>
    for IpUdpListener<U, S, T, P, N, F>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N::Flag: HoldsDatagram<U, N>,
    P: 'static,
    F: LinkSet<N>,
{
    fn local(&self) -> Locator {
        Locator::udp(self.port.local())
    }

    /// A socket that failed to read is looked at again on the next call, as a stack with no
    /// buffer for a connection is: UDP has no connection to lose, and a datagram the next read
    /// takes is sorted as any other.
    fn accept(&self) -> Result<Option<OpenedLink<SetPump<N, P, F>, N>>, LinkOpenError> {
        let Some(share) = UdpPort::take_fresh(&self.port).map_err(|_| LinkOpenError::Exhausted)?
        else {
            return Ok(None);
        };
        // The port told this source apart from the others, so the link's remote end is known from
        // the start, as a dialled link's is; the session over it still runs as the acceptor.
        let peer = share.peer();
        // As the `tcp/` listener's: the source is off the port before the buffers are claimed, so
        // one the session's tables have none left for is let go of, not left waiting.
        let (rx, tx) = self.shape.buffers(self.shape.datagram_rx)?;
        self.shape
            .place
            .peer::<U, P, F>(share, peer, rx, tx)
            .map(Some)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.port.input_wait()
    }
}

/// The accepting end of the `tls/` port a stack listens on: what [`IpListener`] is for `tcp/`,
/// over the secure channel's streams `T`. A connection it yields has completed its handshake, so
/// the link above runs the session's own handshake over a stream whose peer the channel accepted.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct IpTlsListener<U, S, T: StreamSocket, P, N: CountKind, F> {
    listener: Box<dyn StreamListen<Stream = T>>,
    shape: LinkShape<N>,
    /// The stack's links (its datagram sockets `U`, its plain streams `S`), held in the place `P`
    /// and read as the set `F` reads them.
    set: StackBeside<U, S, P, F>,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, S, T, P, N: CountKind, F> LinkListener<SetPump<N, P, F>, N>
    for IpTlsListener<U, S, T, P, N, F>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N::Flag: HoldsSocket<T>,
    P: 'static,
    F: LinkSet<N>,
{
    fn local(&self) -> Locator {
        Locator::tls(self.listener.local())
    }

    fn accept(&self) -> Result<Option<OpenedLink<SetPump<N, P, F>, N>>, LinkOpenError> {
        let Some(channel) = self.listener.accept()? else {
            return Ok(None);
        };
        // As the `tcp/` listener's: the connection is off the port before the buffers are claimed,
        // so one the session's tables have none left for is closed, not left queued.
        let (rx, tx) = self.shape.buffers(STREAM_RX_CAPACITY)?;
        self.shape.place.tls::<T, P, F>(channel, rx, tx).map(Some)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.listener.input_wait()
    }
}

/// The accepting end of the `tcp/` port a stack listens on: the connections on its streams `S`
/// yield the same link a dial does, shaped as the stack's links are, so a session opened over one
/// is run as one over a dialled link, and the acceptor's role is the handshake's alone.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct IpListener<U, S: StreamSocket, T, P, N: CountKind, F> {
    listener: Box<dyn StreamListen<Stream = S>>,
    shape: LinkShape<N>,
    /// The stack's links (its datagram sockets `U`, its secure channels `T`), held in the place
    /// `P` and read as the set `F` reads them.
    set: StackBeside<U, T, P, F>,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, S, T, P, N: CountKind, F> LinkListener<SetPump<N, P, F>, N> for IpListener<U, S, T, P, N, F>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N::Flag: HoldsSocket<S>,
    P: 'static,
    F: LinkSet<N>,
{
    fn local(&self) -> Locator {
        Locator::tcp(self.listener.local())
    }

    fn accept(&self) -> Result<Option<OpenedLink<SetPump<N, P, F>, N>>, LinkOpenError> {
        let Some(stream) = self.listener.accept()? else {
            return Ok(None);
        };
        // The connection is off the port before the buffers are claimed, so one the session's
        // tables have none left for is closed, not left queued, as `IpAcceptor` closes it.
        let (rx, tx) = self.shape.buffers(STREAM_RX_CAPACITY)?;
        self.shape.place.tcp::<S, P, F>(stream, rx, tx).map(Some)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.listener.input_wait()
    }

    // A connection is the stream listener's queue's alone, which its wait reports.
    fn asked_when_ready(&self) -> bool {
        true
    }
}

/// A port of [`IpLinks`] ([`SessionLinks::open_listener`]): a `udp/` port's, a `tcp/` one's or a
/// `tls/` one's, as its locator named. One type for the three, so the listening face holds it by
/// value and each call is the variant's own, with no table between.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub enum IpListenerOf<U: DatagramSocket, S: StreamSocket, T: StreamSocket, P, N: CountKind, F> {
    /// A `udp/` port, whose peers are told apart by the address each datagram came from.
    #[cfg(feature = "udp-listen")]
    Udp(IpUdpListener<U, S, T, P, N, F>),
    /// A `tcp/` port.
    Tcp(IpListener<U, S, T, P, N, F>),
    /// A `tls/` port, over the secure channel's own listening half.
    Tls(IpTlsListener<U, S, T, P, N, F>),
}

/// Every call of a port of [`IpLinks`], answered by the variant it is.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
macro_rules! on_port {
    ($self:ident, $port:ident => $body:expr) => {
        match $self {
            #[cfg(feature = "udp-listen")]
            IpListenerOf::Udp($port) => $body,
            IpListenerOf::Tcp($port) => $body,
            IpListenerOf::Tls($port) => $body,
        }
    };
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, S, T, P, N: CountKind, F> LinkListener<SetPump<N, P, F>, N>
    for IpListenerOf<U, S, T, P, N, F>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N::Flag: HoldsSocket<S> + HoldsSocket<T> + HoldsDatagram<U, N>,
    P: 'static,
    F: LinkSet<N>,
{
    fn local(&self) -> Locator {
        on_port!(self, port => port.local())
    }

    fn accept(&self) -> Result<Option<OpenedLink<SetPump<N, P, F>, N>>, LinkOpenError> {
        on_port!(self, port => port.accept())
    }

    fn input_wait(&self) -> Option<WaitOn> {
        on_port!(self, port => port.input_wait())
    }

    fn asked_when_ready(&self) -> bool {
        on_port!(self, port => port.asked_when_ready())
    }
}

/// A platform's datagram sockets `U` and the streams its dial `D` opens as one stack of the slot
/// profile's session host. Each link it opens claims its receive buffer and the buffer its frames
/// are encoded into from the two tables the image declares, whichever protocol it speaks: a
/// stream link's receive buffer holds a batch with its length, so the tables are sized for that.
#[cfg(feature = "session-slot")]
pub struct IpStack<U, D, L = NoDial> {
    udp: UdpStack<U>,
    pub(crate) rx: &'static dyn ByteSource,
    pub(crate) tx: &'static dyn ByteSource,
    pub(crate) dial: D,
    tls: L,
}

// Not derived: a derive would ask `U: Clone`, and the stack holds no socket.
#[cfg(feature = "session-slot")]
impl<U, D: Copy, L: Copy> Clone for IpStack<U, D, L> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(feature = "session-slot")]
impl<U, D: Copy, L: Copy> Copy for IpStack<U, D, L> {}

#[cfg(feature = "session-slot")]
impl<U, D> IpStack<U, D>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
{
    /// The stack of a node whose own address is `local`, whose links take their receive buffers
    /// from `rx` and their frame buffers from `tx`, whose `tcp/` links run over the streams `dial`
    /// opens, and which carries no `tls/` link until [`IpStack::with_tls`] gives it one.
    pub const fn new(
        local: IpAddr,
        rx: &'static dyn ByteSource,
        tx: &'static dyn ByteSource,
        dial: D,
    ) -> Self {
        Self {
            udp: UdpStack::new(local, rx, tx),
            rx,
            tx,
            dial,
            tls: NoDial,
        }
    }
}

#[cfg(feature = "session-slot")]
impl<U, D, L> IpStack<U, D, L>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
{
    /// The same stack, whose `tls/` links run over the secure channels `tls` opens.
    pub fn with_tls<S: StreamDial>(self, tls: S) -> IpStack<U, D, S> {
        IpStack {
            udp: self.udp,
            rx: self.rx,
            tx: self.tx,
            dial: self.dial,
            tls,
        }
    }

    /// Let the datagram links of this stack wait up to `ms` milliseconds when their session has
    /// nothing due sooner (`UdpStack::with_idle_wait_ms`). A stream link waits the loop's tick.
    #[must_use]
    pub const fn with_idle_wait_ms(mut self, ms: u32) -> Self {
        self.udp = self.udp.with_idle_wait_ms(ms);
        self
    }

    /// The link of a dial to `to`. A table with no buffer free is [`LinkOpenError::Exhausted`]; a
    /// connection the other end does not take is [`LinkOpenError::Refused`]; a `tls/` dial on a
    /// stack given no secure channel is [`LinkOpenError::Unsupported`], before any buffer is
    /// claimed; whatever was claimed before a refusal goes back with it.
    pub fn bind_initiator(&self, to: Locator) -> Result<IpDriverOf<U, D, L>, LinkOpenError> {
        let mut out = core::mem::MaybeUninit::uninit();
        self.bind_initiator_in(to, &mut out)?;
        // SAFETY: `bind_initiator_in` answered `Ok`, so it wrote `out`.
        Ok(unsafe { out.assume_init() })
    }

    /// [`Self::bind_initiator`], written into `out`, the place the driver is kept: `out` is
    /// written exactly when `Ok` is answered, and the driver is built there, so a stream link's
    /// (its buffers' handles and the frames it owes its stream) is no value of the caller's
    /// frame, beneath which a `tls/` dial runs its handshake.
    pub fn bind_initiator_in(
        &self,
        to: Locator,
        out: &mut core::mem::MaybeUninit<IpDriverOf<U, D, L>>,
    ) -> Result<(), LinkOpenError> {
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        match ip.proto {
            LinkProto::Udp if !U::CARRIED => return Err(LinkOpenError::Unsupported),
            LinkProto::Udp => {
                out.write(IpDriver::Udp(self.udp.bind_initiator(ip.at)?));
            }
            LinkProto::Tcp => {
                let (rx, tx) = self.claim()?;
                let socket = named(self.dial.dial(ip.at)?)?;
                // SAFETY: `DRIVER_TCP` is the discriminant of `Tcp`, whose field is the link
                // `link_over_in` writes whole.
                unsafe {
                    IpDriver::write_variant(out, DRIVER_TCP, |place| {
                        link_over_in(place, socket, rx, tx)
                    });
                }
            }
            LinkProto::Tls if !L::CARRIED => return Err(LinkOpenError::Unsupported),
            LinkProto::Tls => {
                let (rx, tx) = self.claim()?;
                let channel = named(self.tls.dial(ip.at)?)?;
                // SAFETY: `DRIVER_TLS` is the discriminant of `Tls`, whose field is the link
                // `link_over_in` writes whole.
                unsafe {
                    IpDriver::write_variant(out, DRIVER_TLS, |place| {
                        link_over_in(place, channel, rx, tx)
                    });
                }
            }
        }
        Ok(())
    }

    /// A stream link's receive buffer and frame buffer from the image's tables.
    pub(crate) fn claim(&self) -> Result<(RxRegion, TxRegion), LinkOpenError> {
        let rx = self.rx.claim().ok_or(LinkOpenError::Exhausted)?;
        let tx = self.tx.claim().ok_or(LinkOpenError::Exhausted)?;
        Ok((RxRegion::table(rx), TxRegion::whole(tx)))
    }
}

/// `stream`, when the rows of the build name both its ends ([`StreamEnds::fit`](crate::stream_link::StreamEnds::fit)); otherwise it is closed
/// and the link refused as [`LinkOpenError::Unsupported`], before a session stands on it.
#[cfg(feature = "session-slot")]
pub(crate) fn named<S: StreamSocket>(stream: S) -> Result<S, LinkOpenError> {
    if stream.ends().fit() {
        Ok(stream)
    } else {
        Err(LinkOpenError::Unsupported)
    }
}

#[cfg(feature = "session-slot")]
impl<U, D, L> Bind<IpDriverOf<U, D, L>> for IpStack<U, D, L>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
{
    const IPV6: bool = opens_ipv6::<U, D, L>();

    fn bind(&mut self, to: Locator) -> Result<IpDriverOf<U, D, L>, LinkOpenError> {
        self.bind_initiator(to)
    }

    fn bind_in(
        &mut self,
        to: Locator,
        out: &mut core::mem::MaybeUninit<IpDriverOf<U, D, L>>,
    ) -> Result<(), LinkOpenError> {
        self.bind_initiator_in(to, out)
    }
}

/// The listening half of an [`IpStack`]: the port a node accepts `tcp/` connections on, and the
/// tables each accepted link takes its buffers from. It is made by [`IpStack::acceptor`] and
/// yields the same [`IpDriver`] a dial does, over the stream the listener accepted, in the same place:
/// the stream it accepts is the stack's plain stream and `L` its secure channel ([`SlotSockets`]).
#[cfg(feature = "session-slot")]
pub struct IpAcceptor<A, U, L = NoStream> {
    listener: A,
    rx: &'static dyn ByteSource,
    tx: &'static dyn ByteSource,
    refused: u32,
    stack: core::marker::PhantomData<fn() -> (U, L)>,
}

#[cfg(feature = "session-slot")]
impl<A, U, L> IpAcceptor<A, U, L> {
    /// Connections taken off the port and closed at once because the tables had no buffer left
    /// for a link: the node was full.
    pub const fn refused(&self) -> u32 {
        self.refused
    }

    /// The address and port the listener is bound to.
    pub fn local(&self) -> SocketAddr
    where
        A: StreamListen,
    {
        self.listener.local()
    }
}

#[cfg(feature = "session-slot")]
impl<A, U, L> Accept<IpDriver<SlotSockets<U, A::Stream, L>>> for IpAcceptor<A, U, L>
where
    A: StreamListen,
    A::Stream: 'static,
    U: DatagramSocket + 'static,
    L: StreamSocket + 'static,
{
    fn accept(&mut self) -> Result<Option<IpDriver<SlotSockets<U, A::Stream, L>>>, LinkOpenError> {
        // The connection comes off the port before the buffers are claimed, so a node with a full
        // table closes it rather than leave it queued: its peer sees the close, not a handshake
        // that never starts, and a poll that finds no connection claims nothing.
        let Some(stream) = self.listener.accept()? else {
            return Ok(None);
        };
        let stream = named(stream)?;
        let (Some(rx), Some(tx)) = (self.rx.claim(), self.tx.claim()) else {
            self.refused = self.refused.saturating_add(1);
            return Err(LinkOpenError::Exhausted);
        };
        let (rx, tx) = (RxRegion::table(rx), TxRegion::whole(tx));
        Ok(Some(IpDriver::Tcp(link_over(stream, rx, tx))))
    }
}

/// The listening half of an [`IpStack`] for `tls/` connections: the port a node accepts secure
/// channels on. It is made by [`IpStack::tls_acceptor`] over a listener whose accept completes the
/// channel's handshake (`wz-tls-mbedtls`'s `TlsListener`), so a stream it yields is a secure
/// channel whose peer has proved its key, and it yields the stack's `tls/` link, which is what a
/// `tls/` dial opens, in the same place: `T` is the stack's plain stream and the channel it accepts
/// its secure one ([`SlotSockets`]). [`IpAcceptor`] is its plain twin.
#[cfg(feature = "session-slot")]
pub struct IpTlsAcceptor<A, U, T = NoStream> {
    listener: A,
    rx: &'static dyn ByteSource,
    tx: &'static dyn ByteSource,
    refused: u32,
    stack: core::marker::PhantomData<fn() -> (U, T)>,
}

#[cfg(feature = "session-slot")]
impl<A, U, T> IpTlsAcceptor<A, U, T> {
    /// Connections taken off the port and closed at once because the tables had no buffer left
    /// for a link: the node was full.
    pub const fn refused(&self) -> u32 {
        self.refused
    }

    /// The address and port the listener is bound to.
    pub fn local(&self) -> SocketAddr
    where
        A: StreamListen,
    {
        self.listener.local()
    }
}

#[cfg(feature = "session-slot")]
impl<A, U, T> Accept<IpDriver<SlotSockets<U, T, A::Stream>>> for IpTlsAcceptor<A, U, T>
where
    A: StreamListen,
    A::Stream: 'static,
    U: DatagramSocket + 'static,
    T: StreamSocket + 'static,
{
    fn accept(&mut self) -> Result<Option<IpDriver<SlotSockets<U, T, A::Stream>>>, LinkOpenError> {
        // As [`IpAcceptor`]: the connection comes off the port before the buffers are claimed, so
        // a full node closes it, and a poll that finds none claims nothing.
        let Some(stream) = self.listener.accept()? else {
            return Ok(None);
        };
        let stream = named(stream)?;
        let (Some(rx), Some(tx)) = (self.rx.claim(), self.tx.claim()) else {
            self.refused = self.refused.saturating_add(1);
            return Err(LinkOpenError::Exhausted);
        };
        let (rx, tx) = (RxRegion::table(rx), TxRegion::whole(tx));
        Ok(Some(IpDriver::Tls(link_over(stream, rx, tx))))
    }
}

#[cfg(feature = "session-slot")]
impl<U, D, L> IpStack<U, D, L>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
{
    /// The acceptor of the connections `listener` takes, whose links claim their buffers from the
    /// tables of this stack. The stream a listener yields is the stream a dial does, so a link
    /// over it is the one a dial opens and the session host runs it unchanged.
    pub fn acceptor<A>(&self, listener: A) -> IpAcceptor<A, U, L::Stream>
    where
        A: StreamListen<Stream = D::Stream>,
    {
        IpAcceptor {
            listener,
            rx: self.rx,
            tx: self.tx,
            refused: 0,
            stack: core::marker::PhantomData,
        }
    }

    /// The acceptor of the secure channels `listener` completes, whose links claim their buffers
    /// from the tables of this stack. The stream such a listener yields is the stream the stack's
    /// secure dial does, so a link over it is the `tls/` link a dial opens, and carries the zid
    /// the peer's key proved (`StreamSocket::peer_credential_zid`).
    pub fn tls_acceptor<A>(&self, listener: A) -> IpTlsAcceptor<A, U, D::Stream>
    where
        A: StreamListen<Stream = L::Stream>,
    {
        IpTlsAcceptor {
            listener,
            rx: self.rx,
            tx: self.tx,
            refused: 0,
            stack: core::marker::PhantomData,
        }
    }
}

#[cfg(feature = "session-slot")]
impl<U, D, L> SlotStack for IpStack<U, D, L>
where
    U: DatagramSocket + 'static,
    D: StreamDial + 'static,
    D::Stream: 'static,
    L: StreamDial + 'static,
    L::Stream: 'static,
{
    type Driver = IpDriverOf<U, D, L>;
    type Pump = DriverPump<IpDriverOf<U, D, L>>;
    type Lane = ();

    fn pump(&self, driver: SlotDriver<IpDriverOf<U, D, L>>, _lane: Option<()>) -> Self::Pump {
        DriverPump(driver)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use crate::group_transport::GroupTransport;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use crate::link_storage::LinkTables;
    use crate::stream_link::StreamEnds;
    use core::ffi::c_int;
    #[cfg(feature = "session-slot")]
    use wz_session_core::byte_cells::ByteCells;
    #[cfg(any(feature = "alloc", feature = "session-slot"))]
    use wz_session_core::link::LinkEndsText;

    use core::net::{Ipv4Addr, Ipv6Addr};

    use crate::udp_link::Received;

    /// A datagram socket that takes everything and has nothing to read, bound where it was asked
    /// to be (port 0: 40001). `V6` false is a stack without IPv6, whose bind of an IPv6 address is
    /// refused for its family ([`DatagramSocket::refuses_address`]).
    struct Datagrams<const V6: bool = true>(SocketAddr);

    /// Why a [`Datagrams`] bind failed: the address was IPv6 and the stack has none.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NoIpv6;

    impl<const V6: bool> DatagramSocket for Datagrams<V6> {
        type Error = NoIpv6;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;
        const IPV6: bool = V6;
        fn bind(at: SocketAddr) -> Result<Self, NoIpv6> {
            if at.is_ipv6() && !V6 {
                return Err(NoIpv6);
            }
            let port = if at.port() == 0 { 40_001 } else { at.port() };
            Ok(Self(SocketAddr::new(at.ip(), port)))
        }
        fn local(&self) -> SocketAddr {
            self.0
        }
        fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), NoIpv6> {
            Ok(())
        }
        // The one failure this socket has is the family it lacks.
        fn refuses_address(error: &NoIpv6) -> bool {
            let NoIpv6 = *error;
            true
        }
        fn wait_readable(&self, _timeout_ms: c_int) {}
        fn times_out(&self) -> bool {
            false
        }
        fn recv_waiting(&self, _buf: &mut [u8]) -> Result<Option<Received>, NoIpv6> {
            Ok(None)
        }
        fn try_recv(&self, _buf: &mut [u8]) -> Result<Option<Received>, NoIpv6> {
            Ok(None)
        }
    }

    /// A stream connected to `peer`, which takes everything and has nothing to read.
    struct Stream(SocketAddr);

    /// A dial that connects to any port but [`REFUSING`].
    #[derive(Clone, Copy)]
    struct Dial;

    const REFUSING: u16 = 9;

    impl StreamDial for Dial {
        type Stream = Stream;
        fn dial(&self, to: SocketAddr) -> Result<Stream, LinkOpenError> {
            if to.port() == REFUSING {
                Err(LinkOpenError::Refused)
            } else {
                Ok(Stream(to))
            }
        }
    }

    impl StreamSocket for Stream {
        type Error = ();

        /// The node's own end, of the peer's family, and the peer's.
        fn ends(&self) -> StreamEnds<'_> {
            let local = match self.0 {
                SocketAddr::V4(_) => SocketAddr::from(([10, 0, 0, 2], 40_002)),
                SocketAddr::V6(_) => SocketAddr::from((Ipv6Addr::LOCALHOST, 40_002)),
            };
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local,
                peer: self.0,
            }
        }
        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            Ok(bytes.len())
        }
        fn wait_readable(&self, _timeout_ms: c_int) {}
        fn try_read(&self, _buf: &mut [u8]) -> Result<Option<usize>, ()> {
            Ok(None)
        }
        fn shutdown(&self) {}
    }

    /// A secure channel over a [`Stream`], as far as the stack sees one: a stream that names
    /// itself `tls/`.
    struct Channel(Stream);

    /// The dial of [`Channel`]s.
    #[derive(Clone, Copy)]
    struct ChannelDial;

    impl StreamDial for ChannelDial {
        type Stream = Channel;
        fn dial(&self, to: SocketAddr) -> Result<Channel, LinkOpenError> {
            Dial.dial(to).map(Channel)
        }
    }

    impl StreamSocket for Channel {
        type Error = ();

        fn ends(&self) -> StreamEnds<'_> {
            self.0.ends().speaking(LinkProto::Tls)
        }
        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            self.0.write(bytes)
        }
        fn wait_readable(&self, timeout_ms: c_int) {
            self.0.wait_readable(timeout_ms)
        }
        fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, ()> {
            self.0.try_read(buf)
        }
        fn shutdown(&self) {
            self.0.shutdown()
        }
        fn peer_credential_zid(&self) -> Option<[u8; 16]> {
            Some(PROVEN)
        }
    }

    /// The zid of the key every [`Channel`]'s peer proved.
    const PROVEN: [u8; 16] = [0x5e; 16];

    const ROUTER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 7447);

    /// The same router's port at an IPv6 address.
    const ROUTER_V6: SocketAddr =
        SocketAddr::new(IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1)), 7447);

    /// The node's own IPv4 address.
    const NODE: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));

    /// A port on the router that refuses every connection.
    const fn refusing() -> SocketAddr {
        SocketAddr::new(ROUTER.ip(), REFUSING)
    }

    /// The constant a stack's endpoints are read by, through a function so that the assertions
    /// below are on its answer and not on a constant.
    #[cfg(feature = "session-slot")]
    fn bind_opens_ipv6<D, B: Bind<D>>() -> bool {
        B::IPV6
    }

    /// A stack opens a link to an IPv6 end when one protocol it carries does, and a stack of
    /// sockets without IPv6 does not: an endpoint read for it is read as IPv4 alone.
    #[cfg(any(feature = "session-slot", feature = "alloc"))]
    #[test]
    fn a_stack_opens_ipv6_when_a_protocol_it_carries_does() {
        assert!(opens_ipv6::<Datagrams<true>, NoDial, NoDial>());
        assert!(!opens_ipv6::<Datagrams<false>, NoDial, NoDial>());
        assert!(
            opens_ipv6::<Datagrams<false>, Dial, NoDial>(),
            "its plain streams reach IPv6 where its datagrams do not"
        );
        assert!(
            !opens_ipv6::<crate::udp_link::NoDatagram, NoDial, NoDial>(),
            "a stack that carries nothing opens nothing"
        );
        #[cfg(feature = "session-slot")]
        {
            assert!(!bind_opens_ipv6::<
                IpDriverOf<Datagrams<false>, NoDial>,
                IpStack<Datagrams<false>, NoDial>,
            >());
            assert!(bind_opens_ipv6::<
                IpDriverOf<Datagrams<false>, Dial>,
                IpStack<Datagrams<false>, Dial>,
            >());
            // A stack of datagram sockets alone answers as its socket does.
            assert!(bind_opens_ipv6::<
                crate::udp_link::FixedUdpDriver<Datagrams<true>>,
                UdpStack<Datagrams<true>>,
            >());
            assert!(!bind_opens_ipv6::<
                crate::udp_link::FixedUdpDriver<Datagrams<false>>,
                UdpStack<Datagrams<false>>,
            >());
        }
    }

    #[cfg(feature = "session-slot")]
    static TLS_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static TLS_TX: ByteCells<34, 1> = ByteCells::new();

    #[cfg(feature = "session-slot")]
    #[test]
    fn a_tls_dial_opens_the_stream_link_over_the_channel_the_stack_was_given() {
        let mut stack =
            IpStack::<Datagrams, Dial>::new(NODE, &TLS_RX, &TLS_TX, Dial).with_tls(ChannelDial);
        let tls = stack
            .bind(Locator::tls(ROUTER))
            .expect("a secure stream link");
        assert!(matches!(tls, IpDriver::Tls(_)));
        assert!(
            tls.batch_length_prefixed(),
            "the channel carries the stream framing"
        );
        let ends = tls.link_endpoints().expect("a connection knows both ends");
        assert_eq!(ends.dst.as_str(), "tls/10.0.0.1:7447");
        assert_eq!(ends.src.as_str(), "tls/10.0.0.2:40002");
        assert_eq!(
            tls.peer_credential_zid(),
            Some(PROVEN),
            "the session reads the key the channel's peer proved"
        );
        drop(tls);
        let tcp = stack
            .bind(Locator::tcp(ROUTER))
            .expect("a plain stream link");
        assert_eq!(
            tcp.peer_credential_zid(),
            None,
            "a plain connection proves nobody"
        );
    }

    #[cfg(feature = "session-slot")]
    static IN_PLACE_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static IN_PLACE_TX: ByteCells<34, 1> = ByteCells::new();

    /// A dial written into the place it is kept is the link a returned dial is; one the tables
    /// refuse leaves the place unwritten, and the place is written once the buffers come back.
    #[cfg(feature = "session-slot")]
    #[test]
    fn a_dial_written_in_place_is_the_link_a_returned_dial_is() {
        let mut stack = IpStack::<Datagrams, Dial>::new(NODE, &IN_PLACE_RX, &IN_PLACE_TX, Dial)
            .with_tls(ChannelDial);
        let mut place = core::mem::MaybeUninit::uninit();
        stack
            .bind_in(Locator::tls(ROUTER), &mut place)
            .expect("a secure stream link");
        // SAFETY: `bind_in` answered `Ok`, so it wrote the place.
        let tls = unsafe { place.assume_init() };
        assert!(matches!(tls, IpDriver::Tls(_)));
        assert_eq!(tls.peer_credential_zid(), Some(PROVEN));
        let mut next = core::mem::MaybeUninit::uninit();
        assert!(
            matches!(
                stack.bind_in(Locator::tcp(ROUTER), &mut next),
                Err(LinkOpenError::Exhausted)
            ),
            "the one receive buffer is the secure link's"
        );
        drop(tls);
        stack
            .bind_in(Locator::tcp(ROUTER), &mut next)
            .expect("the buffers came back with the link");
        // SAFETY: as above.
        let tcp = unsafe { next.assume_init() };
        assert!(matches!(tcp, IpDriver::Tcp(_)));
    }

    #[cfg(feature = "session-slot")]
    static PLAIN_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static PLAIN_TX: ByteCells<34, 1> = ByteCells::new();

    #[cfg(feature = "session-slot")]
    #[test]
    fn a_stack_given_no_channel_refuses_tls_as_unsupported_even_with_its_tables_full() {
        let mut stack = IpStack::<Datagrams, Dial>::new(NODE, &PLAIN_RX, &PLAIN_TX, Dial);
        let held = stack
            .bind(Locator::tcp(ROUTER))
            .expect("the one stream link");
        assert!(
            matches!(
                stack.bind(Locator::tls(ROUTER)),
                Err(LinkOpenError::Unsupported)
            ),
            "permanent for the endpoint, not a full table to retry"
        );
        drop(held);
        assert!(matches!(
            stack.bind(Locator::tls(ROUTER)),
            Err(LinkOpenError::Unsupported)
        ));
    }

    #[cfg(feature = "session-slot")]
    static RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static TX: ByteCells<34, 1> = ByteCells::new();

    #[cfg(feature = "session-slot")]
    #[test]
    fn a_dial_opens_the_link_of_the_protocol_it_names() {
        let mut stack = IpStack::<Datagrams, Dial>::new(NODE, &RX, &TX, Dial);
        let udp = stack.bind(Locator::udp(ROUTER)).expect("a datagram link");
        assert!(matches!(udp, IpDriver::Udp(_)));
        assert!(!udp.batch_length_prefixed());
        assert_eq!(
            udp.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
            Some("udp/10.0.0.1:7447")
        );
        drop(udp);
        let tcp = stack.bind(Locator::tcp(ROUTER)).expect("a stream link");
        assert!(matches!(tcp, IpDriver::Tcp(_)));
        assert!(tcp.batch_length_prefixed(), "a stream frames its batches");
        assert_eq!(
            tcp.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
            Some("tcp/10.0.0.1:7447")
        );
        assert_eq!(tcp.link_rx_capacity(), 66);
        assert_eq!(
            tcp.link_mtu(),
            34,
            "a whole slot: the length is counted in the batch"
        );
    }

    #[cfg(feature = "session-slot")]
    static V6_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static V6_TX: ByteCells<34, 1> = ByteCells::new();

    /// The slot profile's dial to an IPv6 locator: a datagram link over a socket of the peer's
    /// family, a stream link to the same end, each naming its ends in brackets; a stack without
    /// IPv6 refuses it as unsupported and gives back what it claimed.
    #[cfg(feature = "session-slot")]
    #[test]
    fn a_dial_to_an_ipv6_locator_opens_a_socket_of_its_family() {
        let mut stack = IpStack::<Datagrams, Dial>::new(NODE, &V6_RX, &V6_TX, Dial);
        let udp = stack
            .bind(Locator::udp(ROUTER_V6))
            .expect("a datagram link");
        let ends = udp
            .link_endpoints()
            .expect("a dialled link knows both ends");
        assert_eq!(ends.src.as_str(), "udp/[::]:40001");
        assert_eq!(ends.dst.as_str(), "udp/[fd00::1]:7447");
        drop(udp);
        let tcp = stack.bind(Locator::tcp(ROUTER_V6)).expect("a stream link");
        assert_eq!(
            tcp.link_endpoints().as_ref().map(|ends| ends.src.as_str()),
            Some("tcp/[::1]:40002")
        );
        drop(tcp);

        let mut v4_only = IpStack::<Datagrams<false>, Dial>::new(NODE, &V6_RX, &V6_TX, Dial);
        assert!(matches!(
            v4_only.bind(Locator::udp(ROUTER_V6)),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(
            v4_only.bind(Locator::udp(ROUTER)).is_ok(),
            "the refused dial gave both buffers back"
        );
    }

    #[cfg(feature = "session-slot")]
    static REFUSED_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static REFUSED_TX: ByteCells<34, 1> = ByteCells::new();

    #[cfg(feature = "session-slot")]
    #[test]
    fn a_refused_connection_is_refused_and_gives_its_buffers_back() {
        let mut stack = IpStack::<Datagrams, Dial>::new(NODE, &REFUSED_RX, &REFUSED_TX, Dial);
        assert!(matches!(
            stack.bind(Locator::tcp(refusing())),
            Err(LinkOpenError::Refused)
        ));
        let open = stack
            .bind(Locator::tcp(ROUTER))
            .expect("both buffers came back");
        assert!(matches!(
            stack.bind(Locator::udp(ROUTER)),
            Err(LinkOpenError::Exhausted)
        ));
        drop(open);
    }

    /// A listener with `waiting` connections queued, each from `peer`, or one that is broken.
    #[cfg(feature = "session-slot")]
    struct Listener {
        waiting: core::cell::Cell<u8>,
        peer: SocketAddr,
        broken: bool,
    }

    /// Where a [`Listener`] listens.
    #[cfg(feature = "session-slot")]
    const LISTENING: SocketAddr = SocketAddr::new(NODE, 7447);

    #[cfg(feature = "session-slot")]
    impl Listener {
        fn with_waiting(waiting: u8) -> Self {
            Self {
                waiting: core::cell::Cell::new(waiting),
                peer: SocketAddr::from(([10, 0, 0, 7], 52_000)),
                broken: false,
            }
        }
    }

    #[cfg(feature = "session-slot")]
    impl StreamListen for Listener {
        type Stream = Stream;
        fn local(&self) -> SocketAddr {
            LISTENING
        }
        fn accept(&self) -> Result<Option<Stream>, LinkOpenError> {
            if self.broken {
                return Err(LinkOpenError::Unsupported);
            }
            match self.waiting.get() {
                0 => Ok(None),
                left => {
                    self.waiting.set(left - 1);
                    Ok(Some(Stream(self.peer)))
                }
            }
        }
    }

    #[cfg(feature = "session-slot")]
    static ACCEPT_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static ACCEPT_TX: ByteCells<34, 1> = ByteCells::new();

    #[cfg(feature = "session-slot")]
    #[test]
    fn an_accepted_connection_is_the_stream_link_a_dial_opens() {
        let stack = IpStack::<Datagrams, Dial>::new(NODE, &ACCEPT_RX, &ACCEPT_TX, Dial);
        let mut acceptor = stack.acceptor(Listener::with_waiting(1));
        assert_eq!(acceptor.local(), LISTENING);
        let link: IpDriver<_> = acceptor
            .accept()
            .expect("the port is sound")
            .expect("a connection waited");
        assert!(matches!(link, IpDriver::Tcp(_)));
        assert!(link.batch_length_prefixed(), "a stream frames its batches");
        let ends = link.link_endpoints().expect("a connection knows both ends");
        assert_eq!(ends.dst.as_str(), "tcp/10.0.0.7:52000");
        assert_eq!(ends.src.as_str(), "tcp/10.0.0.2:40002");
        assert_eq!(link.link_rx_capacity(), 66);
        assert_eq!(acceptor.refused(), 0);
    }

    #[cfg(feature = "session-slot")]
    static SECURE_ACCEPT_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static SECURE_ACCEPT_TX: ByteCells<34, 1> = ByteCells::new();

    /// The secure listener's connection is the stack's `tls/` link, not its `tcp/` one: the
    /// session host runs the driver the stack names, and that is the variant a `tls/` dial opens.
    #[cfg(feature = "session-slot")]
    #[test]
    fn an_accepted_secure_channel_is_the_tls_link_a_dial_opens() {
        let stack =
            IpStack::<Datagrams, Dial>::new(NODE, &SECURE_ACCEPT_RX, &SECURE_ACCEPT_TX, Dial)
                .with_tls(Dial);
        let mut acceptor = stack.tls_acceptor(Listener::with_waiting(2));
        assert_eq!(acceptor.local(), LISTENING);
        let link: IpDriver<_> = acceptor
            .accept()
            .expect("the port is sound")
            .expect("a connection waited");
        assert!(matches!(link, IpDriver::Tls(_)));
        assert!(link.batch_length_prefixed(), "a stream frames its batches");
        assert_eq!(link.link_rx_capacity(), 66);
        assert_eq!(acceptor.refused(), 0);
        let full: Result<Option<IpDriver<_>>, _> = acceptor.accept();
        assert!(
            matches!(full, Err(LinkOpenError::Exhausted)),
            "one buffer pair, and the first link holds it"
        );
        assert_eq!(
            acceptor.refused(),
            1,
            "a full node counts the one it closed"
        );
        drop(link);
        let quiet: Result<Option<IpDriver<_>>, _> = acceptor.accept();
        assert!(
            matches!(quiet, Ok(None)),
            "the refused connection was taken off the port, not left queued"
        );
    }

    #[cfg(feature = "session-slot")]
    static IDLE_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static IDLE_TX: ByteCells<34, 1> = ByteCells::new();

    #[cfg(feature = "session-slot")]
    #[test]
    fn a_poll_that_finds_no_connection_claims_no_buffer() {
        let mut stack = IpStack::<Datagrams, Dial>::new(NODE, &IDLE_RX, &IDLE_TX, Dial);
        let mut acceptor = stack.acceptor(Listener::with_waiting(0));
        for _ in 0..3 {
            let none: Result<Option<IpDriver<_>>, _> = acceptor.accept();
            assert!(matches!(none, Ok(None)));
        }
        let open = stack
            .bind(Locator::tcp(ROUTER))
            .expect("the polls left both buffers in the tables");
        drop(open);
    }

    #[cfg(feature = "session-slot")]
    static FULL_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static FULL_TX: ByteCells<34, 1> = ByteCells::new();

    #[cfg(feature = "session-slot")]
    #[test]
    fn a_connection_with_no_buffer_for_it_is_taken_off_the_port_and_counted() {
        let stack = IpStack::<Datagrams, Dial>::new(NODE, &FULL_RX, &FULL_TX, Dial);
        let mut acceptor = stack.acceptor(Listener::with_waiting(3));
        let held: IpDriver<_> = acceptor
            .accept()
            .expect("a free table")
            .expect("a connection waited");
        let second: Result<Option<IpDriver<_>>, _> = acceptor.accept();
        assert!(
            matches!(second, Err(LinkOpenError::Exhausted)),
            "the table is full"
        );
        assert_eq!(acceptor.refused(), 1);
        drop(held);
        let third: IpDriver<_> = acceptor
            .accept()
            .expect("the buffers came back")
            .expect("the third connection still waited, the second was not left queued");
        assert!(matches!(third, IpDriver::Tcp(_)));
        assert_eq!(
            acceptor.refused(),
            1,
            "an accepted connection is not a refusal"
        );
    }

    #[cfg(feature = "session-slot")]
    static BROKEN_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static BROKEN_TX: ByteCells<34, 1> = ByteCells::new();

    #[cfg(feature = "session-slot")]
    #[test]
    fn a_broken_listener_is_reported_as_it_is() {
        let stack = IpStack::<Datagrams, Dial>::new(NODE, &BROKEN_RX, &BROKEN_TX, Dial);
        let mut acceptor = stack.acceptor(Listener {
            broken: true,
            ..Listener::with_waiting(1)
        });
        let broken: Result<Option<IpDriver<_>>, _> = acceptor.accept();
        assert!(matches!(broken, Err(LinkOpenError::Unsupported)));
        assert_eq!(acceptor.refused(), 0);
    }

    /// The kind of link a heap stack opened, as the link names it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn kind(link: &dyn BoxedLinkDriver) -> Option<wz_session_core::link::LinkKind> {
        link.link_subject().and_then(|subject| subject.kind)
    }

    /// A stack whose set is open opens each link behind the tables of its variant, held by its
    /// sink, the one owner, and read by its pump through a reference: the sink names the link's
    /// protocol and ends, and the pump reads the link while the sink holds it. Turned red by a
    /// stack that hands a counted handle on, or opens a link of another protocol than the one
    /// dialled.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn an_open_stack_opens_each_link_held_by_its_sink() {
        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_tx_buffers(2, 34);
        let udp: crate::ip_link::OwnedOpenLink<OneTask> = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link");
        assert_eq!(
            udp.sink().link_subject().and_then(|subject| subject.kind),
            Some(wz_session_core::link::LinkKind::Udp)
        );
        assert_eq!(
            udp.sink()
                .link_endpoints()
                .as_ref()
                .map(|ends| ends.dst.as_str()),
            Some("udp/10.0.0.1:7447")
        );
        assert!(
            udp.pump().try_recv().is_none(),
            "the pump reads the link its sink owns"
        );
        let tcp = links
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link");
        assert_eq!(
            tcp.sink().link_subject().and_then(|subject| subject.kind),
            Some(wz_session_core::link::LinkKind::Tcp)
        );
        assert!(
            tcp.sink().batch_length_prefixed(),
            "a stream frames its batches"
        );
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_dial_opens_the_link_of_the_protocol_it_names() {
        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_tx_buffers(2, 34);
        let udp = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link")
            .into_sink();
        assert_eq!(kind(&*udp), Some(wz_session_core::link::LinkKind::Udp));
        assert!(!udp.batch_length_prefixed());
        assert_eq!(
            udp.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
            Some("udp/10.0.0.1:7447")
        );
        let tcp = links
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link")
            .into_sink();
        assert_eq!(kind(&*tcp), Some(wz_session_core::link::LinkKind::Tcp));
        assert!(tcp.batch_length_prefixed(), "a stream frames its batches");
        assert_eq!(
            tcp.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
            Some("tcp/10.0.0.1:7447")
        );
        assert_eq!(
            tcp.link_mtu(),
            34,
            "a whole lent buffer: the length is counted in the batch"
        );
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_dial_the_other_end_refuses_is_refused() {
        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        assert!(matches!(
            links.open_initiator(Locator::tcp(refusing())),
            Err(LinkOpenError::Refused)
        ));
    }

    /// A stack that joins no group answers a group endpoint as unsupported, the seam's default,
    /// which is the refusal a session over it names the group by.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_that_join_no_group_refuse_a_group_endpoint() {
        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        let endpoint = "udp/239.1.2.3:7447#iface=lo";
        assert!(matches!(
            links.open_group(endpoint, &group_of(endpoint)),
            Err(LinkOpenError::Unsupported)
        ));
    }

    /// The group `endpoint` names, read as the transport reads it before it asks the links.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn group_of(endpoint: &str) -> wz_session_core::group_locator::GroupLocator {
        wz_session_core::group_locator::parse_group_locator(endpoint).expect("a group endpoint")
    }

    /// Links lent a table of group buffers hand each group they join one of them, and refuse a
    /// group past the table as exhausted, before the joiner is asked; the buffer a group gives back
    /// as it is left serves the next. The CONTROL is links lent no table, whose joiner is handed
    /// none and makes its own.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_lent_group_buffers_hand_one_to_each_group() {
        use alloc::vec::Vec;
        use core::cell::RefCell;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};
        use wz_session_core::byte_cells::ByteBuf;

        const GROUP: &str = "udp/239.1.2.3:7447#iface=lo";

        /// A group holding the buffer it was handed, which it gives back once.
        struct Held(Option<ByteBuf>);
        impl GroupTransport for Held {
            fn open(&mut self) -> bool {
                true
            }
            fn close(&mut self) {}
            fn service(&self) {}
            fn carrier_up(&self) -> bool {
                true
            }
            fn send_to_group(&mut self, _datagram: &[u8]) {}
            fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
                false
            }
            fn give_back_rx(&mut self) -> Option<ByteBuf> {
                self.0.take()
            }
        }
        impl crate::group_transport::SplitGroup for Held {
            type Receive = crate::group_transport::NoReceive;
            fn split_receive(&mut self) -> Option<Self::Receive> {
                None
            }
        }

        /// Joins every group, and records whether each was handed a buffer.
        struct Joiner {
            lent: RefCell<Vec<bool>>,
        }
        impl GroupJoiner for Joiner {
            type Transport = Held;

            fn join(
                &self,
                _group: &wz_session_core::group_locator::GroupLocator,
                rx: crate::group_transport::GroupBuffer,
            ) -> Result<Held, LinkOpenError> {
                let lent = match rx {
                    crate::group_transport::GroupBuffer::Lent(buf) => Some(buf),
                    _ => None,
                };
                self.lent.borrow_mut().push(lent.is_some());
                Ok(Held(lent))
            }
        }
        let joiner = || Joiner {
            lent: RefCell::new(Vec::new()),
        };

        let group = group_of(GROUP);
        let plain = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_groups(joiner());
        let _own = plain
            .open_group(GROUP, &group)
            .expect("CONTROL: a group with a buffer of its own");
        assert_eq!(
            *plain.groups.lent.borrow(),
            [false],
            "CONTROL: no buffer handed"
        );

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let group_len = 48;
        let bytes = Arena::byte_cells_bytes(group_len, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every buffer claimed from it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let groups = arena
            .lend_byte_cells(group_len, 1)
            .expect("the group table");

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_groups(joiner());
        links.lend_groups(Some(groups));
        let mut first = links
            .open_group(GROUP, &group)
            .expect("a group in the table's buffer");
        assert_eq!(groups.in_use(), 1, "the group took the table's buffer");
        assert!(
            matches!(
                links.open_group(GROUP, &group),
                Err(LinkOpenError::Exhausted)
            ),
            "a second group finds the table held"
        );
        assert_eq!(
            *links.groups.lent.borrow(),
            [true],
            "the refused group never reached the joiner"
        );

        first.close();
        let buf = first
            .give_back_rx()
            .expect("the lent buffer, as the group is left");
        assert!(first.give_back_rx().is_none(), "given back once");
        drop(buf);
        assert_eq!(groups.in_use(), 0, "the table has its buffer again");
        let _next = links
            .open_group(GROUP, &group)
            .expect("the buffer serves the next group");
        assert_eq!(*links.groups.lent.borrow(), [true, true]);
    }

    /// Links whose kind takes their memory on use hand each group the length of its own buffer
    /// their session sized, the session's group batch, and lend it no buffer; given none, the
    /// widest. Turned red by links that hand the joiner no length, which leaves each group the
    /// widest datagram's buffer, or by links of that kind that claim a table.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn on_use_links_hand_each_group_the_length_its_session_sized() {
        use crate::group_transport::{GroupBuffer, HeapGroups};
        use crate::link_cells::{OnHeap, OneTask};
        use alloc::vec::Vec;
        use core::cell::RefCell;

        /// A group that carries nothing, for the joiner below to hand out.
        struct Quiet;
        impl GroupTransport for Quiet {
            fn open(&mut self) -> bool {
                true
            }
            fn close(&mut self) {}
            fn service(&self) {}
            fn carrier_up(&self) -> bool {
                true
            }
            fn send_to_group(&mut self, _datagram: &[u8]) {}
            fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
                false
            }
        }
        impl crate::group_transport::SplitGroup for Quiet {
            type Receive = crate::group_transport::NoReceive;
            fn split_receive(&mut self) -> Option<Self::Receive> {
                None
            }
        }

        /// Joins every group, and records the length of each buffer it was handed, `None` for
        /// the widest and for a lent one.
        struct Sizes {
            seen: RefCell<Vec<Option<usize>>>,
        }
        impl GroupJoiner for Sizes {
            type Transport = Quiet;

            fn join(
                &self,
                _group: &wz_session_core::group_locator::GroupLocator,
                rx: GroupBuffer,
            ) -> Result<Quiet, LinkOpenError> {
                let sized = match rx {
                    GroupBuffer::Sized(bytes) => Some(bytes),
                    _ => None,
                };
                self.seen.borrow_mut().push(sized);
                Ok(Quiet)
            }
        }

        const GROUP: &str = "udp/239.1.2.3:7447#iface=lo";
        let group = group_of(GROUP);
        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial)
            .with_groups(Sizes {
                seen: RefCell::new(Vec::new()),
            })
            .counted_by::<OnHeap<OneTask>>();
        let _widest = links
            .open_group(GROUP, &group)
            .expect("CONTROL: a group given no length");
        links.lend_groups(HeapGroups::sized(48));
        let _sized = links
            .open_group(GROUP, &group)
            .expect("a group of the session's batch");
        assert_eq!(*links.groups.seen.borrow(), [None, Some(48)]);
    }

    /// Links given a joiner hand it the group as the transport read it and answer what it answers:
    /// the group it joined, or its refusal. The secure channel given after it keeps it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_given_a_joiner_join_the_group_it_joins() {
        use alloc::vec::Vec;
        use core::cell::RefCell;
        use core::net::Ipv4Addr;
        use wz_session_core::group_locator::GroupLocator;

        /// A group that carries nothing, for the joiner below to hand out.
        struct Quiet;
        impl GroupTransport for Quiet {
            fn open(&mut self) -> bool {
                true
            }
            fn close(&mut self) {}
            fn service(&self) {}
            fn carrier_up(&self) -> bool {
                true
            }
            fn send_to_group(&mut self, _datagram: &[u8]) {}
            fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
                false
            }
        }
        impl crate::group_transport::SplitGroup for Quiet {
            type Receive = crate::group_transport::NoReceive;
            fn split_receive(&mut self) -> Option<Self::Receive> {
                None
            }
        }

        /// Joins the one group it names, and records every group it was asked for.
        struct Joiner {
            asked: RefCell<Vec<SocketAddr>>,
        }
        impl GroupJoiner for Joiner {
            type Transport = Quiet;

            fn join(
                &self,
                group: &GroupLocator,
                rx: crate::group_transport::GroupBuffer,
            ) -> Result<Quiet, LinkOpenError> {
                assert!(
                    matches!(rx, crate::group_transport::GroupBuffer::Unsized),
                    "links given no group buffers"
                );
                let at = group.udp().expect("a udp group").group();
                self.asked.borrow_mut().push(at);
                if at.ip() == Ipv4Addr::new(239, 1, 2, 3) {
                    Ok(Quiet)
                } else {
                    Err(LinkOpenError::Refused)
                }
            }
        }

        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial)
            .with_groups(Joiner {
                asked: RefCell::new(Vec::new()),
            })
            .with_tls(Dial);
        let (joins, refused) = ("udp/239.1.2.3:7447#iface=lo", "udp/239.9.9.9:7447#iface=lo");
        let mut joined = links
            .open_group(joins, &group_of(joins))
            .expect("the joiner joins the group it names");
        assert!(joined.open());
        assert!(matches!(
            links.open_group(refused, &group_of(refused)),
            Err(LinkOpenError::Refused)
        ));
        assert_eq!(
            *links.groups.asked.borrow(),
            [
                SocketAddr::from((Ipv4Addr::new(239, 1, 2, 3), 7447)),
                SocketAddr::from((Ipv4Addr::new(239, 9, 9, 9), 7447))
            ],
            "each group reaches the joiner as the transport read it"
        );
    }

    /// An IPv6 locator dials over a socket of its family on a node whose own address is IPv4:
    /// the datagram link binds the unspecified IPv6 address and names its ends in brackets, the
    /// stream link names its peer the same way. A stack without IPv6 refuses the datagram dial as
    /// unsupported, permanent for the locator, and not as a socket it has none of now.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_dial_to_an_ipv6_locator_opens_a_socket_of_its_family() {
        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        let udp = links
            .open_initiator(Locator::udp(ROUTER_V6))
            .expect("a datagram link")
            .into_sink();
        let ends = udp
            .link_endpoints()
            .expect("a dialled link knows both ends");
        assert_eq!(ends.src.as_str(), "udp/[::]:40001");
        assert_eq!(ends.dst.as_str(), "udp/[fd00::1]:7447");
        let tcp = links
            .open_initiator(Locator::tcp(ROUTER_V6))
            .expect("a stream link")
            .into_sink();
        assert_eq!(
            tcp.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
            Some("tcp/[fd00::1]:7447")
        );

        let v4_only = IpLinks::<Datagrams<false>, Dial>::new(NODE, Dial);
        assert!(matches!(
            v4_only.open_initiator(Locator::udp(ROUTER_V6)),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(
            v4_only.open_initiator(Locator::udp(ROUTER)).is_ok(),
            "the family it has still dials"
        );
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_dial_tls_only_over_the_channel_they_were_given() {
        let plain = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        assert!(matches!(
            plain.open_initiator(Locator::tls(ROUTER)),
            Err(LinkOpenError::Unsupported)
        ));
        let secure = plain.with_tls(ChannelDial);
        let tls = secure
            .open_initiator(Locator::tls(ROUTER))
            .expect("a secure stream link")
            .into_sink();
        assert_eq!(kind(&*tls), Some(wz_session_core::link::LinkKind::Tls));
        assert_eq!(
            tls.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
            Some("tls/10.0.0.1:7447")
        );
        assert_eq!(tls.peer_credential_zid(), Some(PROVEN));
    }

    /// A `tls/` dial is begun and asked, never waited for: while the channel is still opening the
    /// begun dial answers nothing however often it is asked, and holds the link's buffers; once
    /// the channel is made it answers the secure stream link, once; a channel whose opening fails
    /// is refused and gives its buffers back. The channel's waiting dial is never called.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "dial-in-flight"
    ))]
    #[test]
    fn a_heap_tls_dial_is_begun_and_asked_never_waited_for() {
        use alloc::rc::Rc;
        use core::cell::Cell;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        /// A secure channel whose opening the test answers: still opening while `answer` is
        /// `None`, made at `Some(true)`, failed at `Some(false)`.
        struct Handshaking {
            channel: Channel,
            answer: Rc<Cell<Option<bool>>>,
        }

        impl StreamSocket for Handshaking {
            type Error = ();

            fn ends(&self) -> StreamEnds<'_> {
                self.channel.ends()
            }
            fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
                self.channel.write(bytes)
            }
            fn wait_readable(&self, timeout_ms: c_int) {
                self.channel.wait_readable(timeout_ms)
            }
            fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, ()> {
                self.channel.try_read(buf)
            }
            fn connected(&mut self) -> Result<bool, ()> {
                match self.answer.get() {
                    None => Ok(false),
                    Some(true) => Ok(true),
                    Some(false) => Err(()),
                }
            }
            fn shutdown(&self) {
                self.channel.shutdown()
            }
            fn peer_credential_zid(&self) -> Option<[u8; 16]> {
                self.channel.peer_credential_zid()
            }
        }

        /// The dial of [`Handshaking`] channels; its waiting dial counts each call.
        struct HandshakingDial {
            answer: Rc<Cell<Option<bool>>>,
            waited: Rc<Cell<usize>>,
        }

        impl StreamDial for HandshakingDial {
            type Stream = Handshaking;
            fn dial(&self, to: SocketAddr) -> Result<Handshaking, LinkOpenError> {
                self.waited.set(self.waited.get() + 1);
                self.dial_started(to)
            }
            fn dial_started(&self, to: SocketAddr) -> Result<Handshaking, LinkOpenError> {
                ChannelDial.dial(to).map(|channel| Handshaking {
                    channel,
                    answer: self.answer.clone(),
                })
            }
        }

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let (rx_len, slot_len) = (66, 34);
        let bytes = Arena::counted_cells_bytes(rx_len, 1)
            .and_then(|rx| Arena::byte_cells_bytes(2 * slot_len, 1).map(|tx| rx + tx))
            .expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every link that claims from it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let tables = LinkTables::new(
            arena
                .lend_counted_cells_of(rx_len, 1)
                .expect("the receive table"),
            arena
                .lend_byte_cells(2 * slot_len, 1)
                .expect("the outbound table"),
            slot_len,
        );

        let answer = Rc::new(Cell::new(None));
        let waited = Rc::new(Cell::new(0));
        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_tls(HandshakingDial {
            answer: answer.clone(),
            waited: waited.clone(),
        });
        links.lend_buffers(Some(tables));

        let mut pending = links
            .begin_initiator(Locator::tls(ROUTER))
            .expect("the dial begins");
        for _ in 0..3 {
            assert!(pending.poll().is_none(), "the channel is still opening");
        }
        assert_eq!(tables.in_use(), 1, "the dial holds its link's buffers");
        answer.set(Some(true));
        let tls = pending
            .poll()
            .expect("the dial answered")
            .expect("the channel is made")
            .into_sink();
        assert_eq!(kind(&*tls), Some(wz_session_core::link::LinkKind::Tls));
        assert_eq!(
            tls.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
            Some("tls/10.0.0.1:7447")
        );
        assert_eq!(tls.peer_credential_zid(), Some(PROVEN));
        assert!(pending.poll().is_none(), "a dial answers once");
        drop(tls);
        assert_eq!(tables.in_use(), 0);

        answer.set(Some(false));
        let mut failing = links
            .begin_initiator(Locator::tls(ROUTER))
            .expect("the dial begins");
        assert_eq!(tables.in_use(), 1);
        assert!(matches!(failing.poll(), Some(Err(LinkOpenError::Refused))));
        assert_eq!(tables.in_use(), 0, "a refused dial gives its buffers back");
        assert_eq!(waited.get(), 0, "no dial waited for its channel");
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_told_their_batch_receive_datagrams_into_that_and_no_more() {
        let whole = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        assert_eq!(whole.datagram_rx_capacity(), UDP_RX_CAPACITY);
        let dialled = whole
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link")
            .into_sink();
        assert_eq!(dialled.link_rx_capacity(), UDP_RX_CAPACITY);

        let sized = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_rx_capacity(2048);
        let dialled = sized
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link")
            .into_sink();
        assert_eq!(dialled.link_rx_capacity(), 2048);
        let accepting = sized
            .open_acceptor(7447)
            .expect("an accepting link")
            .into_sink();
        assert_eq!(accepting.link_rx_capacity(), 2048);
        let stream = sized
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link")
            .into_sink();
        assert_ne!(
            stream.link_rx_capacity(),
            2048,
            "a stream link keeps the largest batch its framing reads"
        );

        assert_eq!(
            IpLinks::<Datagrams, Dial>::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), Dial)
                .with_rx_capacity(0)
                .datagram_rx_capacity(),
            1,
            "a buffer of no bytes is refused for one"
        );
        assert_eq!(
            IpLinks::<Datagrams, Dial>::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), Dial)
                .with_rx_capacity(usize::MAX)
                .datagram_rx_capacity(),
            UDP_RX_CAPACITY,
            "and none is larger than the largest datagram"
        );
    }

    /// Links over a platform's sockets in a build that links no datagram link refuse `udp/` for
    /// good, to dial, to accept on and to listen on, carry the platform's streams as before, and
    /// wait with the platform's waits. Turned red by a datagram link made over the absent socket,
    /// or by a refusal that a later try could lift.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn links_without_their_datagram_link_refuse_udp_and_keep_their_streams() {
        type Absent = crate::udp_link::NoDatagramOf<Datagrams>;
        let links = IpLinks::<Absent, Dial>::new(NODE, Dial);
        assert!(matches!(
            links.open_initiator(Locator::udp(ROUTER)),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(matches!(
            links.open_acceptor(7447),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(matches!(
            links.open_listener(Locator::udp(SocketAddr::new(NODE, 0))),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(links.open_initiator(Locator::tcp(ROUTER)).is_ok());
        let _: <Datagrams as DatagramSocket>::Waits = links.waits();
    }

    /// Links lent their session's tables claim every link's buffers there, a dial's and an
    /// accepting link's alike, as many links as the tables hold: one past them is refused as
    /// exhausted and never allocated, a protocol the links do not carry is still refused for good,
    /// and the buffers are back once the link goes.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_lent_tables_claim_every_links_buffers_there() {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let (rx_len, slot_len) = (66, 34);
        let bytes = Arena::counted_cells_bytes(rx_len, 1)
            .and_then(|rx| Arena::byte_cells_bytes(2 * slot_len, 1).map(|tx| rx + tx))
            .expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every link that claims from it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let tables = LinkTables::new(
            arena
                .lend_counted_cells_of(rx_len, 1)
                .expect("the receive table"),
            arena
                .lend_byte_cells(2 * slot_len, 1)
                .expect("the outbound table"),
            slot_len,
        );

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        links.lend_buffers(Some(tables));
        let stream = links
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link over the tables' buffers")
            .into_sink();
        assert_eq!(stream.link_rx_capacity(), rx_len);
        assert_eq!(
            stream.link_mtu(),
            slot_len,
            "its frames are the tables' slots"
        );
        assert_eq!(tables.in_use(), 1);
        assert!(matches!(
            links.open_initiator(Locator::udp(ROUTER)),
            Err(LinkOpenError::Exhausted)
        ));
        assert!(matches!(
            links.open_acceptor(7447),
            Err(LinkOpenError::Exhausted)
        ));
        assert!(
            matches!(
                links.open_initiator(Locator::tls(ROUTER)),
                Err(LinkOpenError::Unsupported)
            ),
            "a protocol the links do not carry is refused before any buffer is asked for"
        );
        drop(stream);
        assert_eq!(tables.in_use(), 0);
        let datagram = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link once the buffers are back")
            .into_sink();
        assert_eq!(datagram.link_rx_capacity(), rx_len);
    }

    /// A datagram link of links whose owner waits is set for that wait where it lies: the owner's
    /// wait over it reads its socket's. The CONTROL is the same link of links whose owner does not
    /// wait, which names no wait. Turned red by a link set for the wait in a value that is not the
    /// one its handle names.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_datagram_link_of_links_whose_owner_waits_names_its_sockets_wait() {
        /// A socket the platform can wait on, which takes everything and has nothing to read.
        struct Waitable(SocketAddr);

        impl DatagramSocket for Waitable {
            type Error = ();
            type Waits = crate::session_drive::NoWaits;
            fn bind(at: SocketAddr) -> Result<Self, ()> {
                Ok(Self(SocketAddr::new(at.ip(), 40_002)))
            }
            fn local(&self) -> SocketAddr {
                self.0
            }
            fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), ()> {
                Ok(())
            }
            fn wait_readable(&self, _timeout_ms: c_int) {}
            fn times_out(&self) -> bool {
                false
            }
            fn recv_waiting(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
                Ok(None)
            }
            fn try_recv(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
                Ok(None)
            }
            fn input_wait(&self) -> Option<WaitOn> {
                Some(WaitOn::Socket(3))
            }
        }

        let waited = IpLinks::<Waitable, Dial>::new(NODE, Dial).waited_by_owner();
        let link = waited
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link");
        assert!(
            matches!(link.pump().input_wait(), Some(WaitOn::Socket(3))),
            "the owner waits on the link's socket"
        );
        let unwaited = IpLinks::<Waitable, Dial>::new(NODE, Dial);
        let link = unwaited
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link");
        assert!(
            link.pump().input_wait().is_none(),
            "CONTROL: a link its owner does not wait on names no wait"
        );
    }

    /// Links lent cells place every link they open in one: a link past the cells is refused as
    /// exhausted, and a link that goes gives its cell back for the next. The CONTROL is the same
    /// links lent none, which open each link on the heap whatever the count.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_lent_cells_place_every_link_there() {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        let size = links.link_cell_bytes();
        assert!(size > 0, "the links' drivers have a size");
        let bytes = Arena::byte_cells_bytes(size, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every link placed in it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let cells = arena.lend_byte_cells(size, 1).expect("one cell");
        links.lend_cells(Some(cells));

        let stream = links
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link in the cell");
        assert_eq!(cells.in_use(), 1, "the link took the cell");
        assert!(
            matches!(
                links.open_initiator(Locator::udp(ROUTER)),
                Err(LinkOpenError::Exhausted)
            ),
            "a link past the cells is refused"
        );
        drop(stream);
        assert_eq!(cells.in_use(), 0, "the link that went gave its cell back");
        let datagram = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link in the cell given back");
        assert_eq!(cells.in_use(), 1);
        drop(datagram);

        let heap = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        let first = heap.open_initiator(Locator::udp(ROUTER));
        let second = heap.open_initiator(Locator::udp(ROUTER));
        assert!(
            first.is_ok() && second.is_ok(),
            "CONTROL: links lent no cells open each link on the heap"
        );
    }

    /// Links closed by their build are read and sent through as the stack's one type: a `udp/`
    /// dial is the `Udp` variant and a `tcp/` one the `Tcp` variant, each field where the
    /// variant's layout puts it, and the sink the session sends through owns the whole link the
    /// pump reads, whose sends each answer as the variant's. Links left open pump the variant
    /// behind its own table instead, beside the whole link their sink owns. Turned red by a variant
    /// written under another tag, by a field written anywhere but `align_of` of it into the link,
    /// by a closed set that pumps or sends through the variant behind its table, by an open set
    /// that pumps the whole link, or by a send the link answers itself instead of passing to its
    /// variant.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn closed_links_are_read_as_the_stacks_one_type() {
        use crate::ip_link::{NoKinds, NoLink};
        use crate::link_cells::CellRef;
        use wz_session_core::link::BoxedLinkDriver;

        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).closed::<NoLink, NoKinds>();
        let datagram = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link");
        // SAFETY: the copy is read while the opened link, which holds its sink, lives.
        let whole = unsafe { datagram.pump().reference() };
        let IpLink::Udp(driver) = &*whole else {
            panic!("a udp/ dial is the stack's Udp link");
        };
        assert_eq!(
            core::ptr::from_ref(driver) as usize - CellRef::as_ptr(&whole) as usize,
            core::mem::align_of_val(driver),
            "the variant's field lies where the variant's layout puts it"
        );
        assert!(
            core::ptr::eq(
                core::ptr::from_ref(&**datagram.sink()),
                CellRef::as_ptr(&whole)
            ),
            "the sink owns the whole link the pump reads"
        );
        assert!(!BoxedLinkDriver::batch_length_prefixed(&**datagram.sink()));
        let stream = links
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link");
        // SAFETY: the copy is read while the opened link, which holds its sink, lives.
        let whole = unsafe { stream.pump().reference() };
        let IpLink::Tcp(driver) = &*whole else {
            panic!("a tcp/ dial is the stack's Tcp link");
        };
        assert_eq!(
            core::ptr::from_ref(driver) as usize - CellRef::as_ptr(&whole) as usize,
            core::mem::align_of_val(driver)
        );
        assert!(core::ptr::eq(
            core::ptr::from_ref(&**stream.sink()),
            CellRef::as_ptr(&whole)
        ));
        assert!(
            BoxedLinkDriver::batch_length_prefixed(&**stream.sink()),
            "a send through the whole link answers as its stream variant"
        );

        let open = IpLinks::<Datagrams, Dial>::new(NODE, Dial)
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link");
        // SAFETY: the copy is read while the opened link, which holds its sink, lives.
        let pumped = CellRef::as_ptr(&unsafe { open.pump().reference() }).cast::<u8>() as usize;
        let owned = core::ptr::from_ref(&**open.sink()).cast::<u8>() as usize;
        assert!(
            pumped > owned,
            "CONTROL: links left open pump the variant inside the link the sink owns"
        );
    }

    /// Links closed over owned handles hand each link's sink as its one owner and its pump as a
    /// reference that counts nothing: the pump reads the link the sink owns, its drop lets nothing
    /// go, and the sink's drop gives the link's cell back, once. Turned red by an owned set that
    /// counts its pump, or a sink that leaves its cell claimed.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn owned_links_are_given_back_by_their_sink_alone() {
        use crate::ip_link::{NoKinds, NoLink};
        use crate::link_cells::CellRef;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).closed::<NoLink, NoKinds>();
        let size = links.link_cell_bytes();
        let bytes = Arena::byte_cells_bytes(size, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every link placed in it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let cells = arena.lend_byte_cells(size, 1).expect("one cell");
        links.lend_cells(Some(cells));

        let datagram = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link in the cell");
        // SAFETY: the copy is read while the opened link, which holds its sink, lives.
        let pump = unsafe { datagram.pump().reference() };
        assert!(
            core::ptr::eq(
                CellRef::as_ptr(&pump),
                core::ptr::from_ref(&**datagram.sink())
            ),
            "the pump reads the link the sink owns"
        );
        assert!(
            CellRef::owner_lives(&pump),
            "CONTROL: the sink owns the link"
        );
        // The pump goes with the rest of the opened link at the block's end, the sink kept.
        let sink = datagram.into_sink();
        assert_eq!(cells.in_use(), 1, "the pump let nothing go");
        drop(sink);
        assert_eq!(cells.in_use(), 0, "the sink gave the cell back");
    }

    /// A closed link answers what it is asked of its stores as the variant it holds does, one body
    /// for both kinds: the place and length of a slot it lent, whether the slot may stay held, and
    /// whether its store has the memory for another. Turned red by a whole link that reads another
    /// store than its variant's, or a stream link whose stores are not the ones its own sends lend
    /// from.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_closed_link_answers_its_stores_as_its_variant() {
        use crate::ip_link::{NoKinds, NoLink};
        use wz_session_core::link::BoxedLinkDriver;

        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).closed::<NoLink, NoKinds>();
        for at in [Locator::udp(ROUTER), Locator::tcp(ROUTER)] {
            let opened = links.open_initiator(at).expect("a link");
            // SAFETY: the copy is read while the opened link, which holds its sink, lives.
            let whole = unsafe { opened.pump().reference() };
            let grant = whole
                .tx_slot_acquire(0, Priority::DEFAULT)
                .expect("a slot the link lends");
            let variant: &dyn BoxedLinkDriver = match &*whole {
                IpLink::Udp(driver) => driver,
                IpLink::Tcp(driver) => driver,
                _ => panic!("a udp/ or tcp/ dial is the stack's own link"),
            };
            assert_eq!(
                whole.tx_slot_storage(grant.slot),
                variant.tx_slot_storage(grant.slot),
                "the slot's place and length, as the variant lent it"
            );
            #[cfg(feature = "session-unicast-accept")]
            {
                assert_eq!(whole.tx_slot_spare(), variant.tx_slot_spare());
                assert_eq!(whole.tx_slot_claimable(), variant.tx_slot_claimable());
                assert!(
                    !SessionDatagramLink::waits_for_buffer(&*whole),
                    "a buffer of the link's own is never waited for"
                );
            }
            whole.tx_slot_abort(grant.slot);
        }
    }

    /// A link a closed set adds beside the stack's is held as the stack's one type, in a cell of
    /// its own: the whole link is the type the stack's links are sent through, its tag the added
    /// variant's and its field where the variant's layout puts it, the typed handle on that field
    /// shares the cell, and a send or a read through the whole link answers as the added link; the
    /// cell goes, and the link with it once, when its owner goes. Turned red by a held link written
    /// under another tag, a typed handle on another place or another cell, a send through the
    /// stack's type that does not reach the added link's slots, or a link its owner does not drop
    /// once. The CONTROL is the driver's table, which holds the same link
    /// behind it in a cell of the link's own.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_closed_set_holds_the_link_it_adds_as_the_stacks_one_type() {
        use alloc::rc::Rc;
        use alloc::vec::Vec;
        use core::cell::{Cell, RefCell};

        use crate::link_storage::{copied_send, TxLender, TxRegion};
        use crate::session_drive::HoldsLink;

        /// A link no stack opens: it sends each frame it is handed into what it saw, and counts its
        /// drops.
        struct Added {
            tx: TxLender<TxRegion>,
            seen: Rc<RefCell<Vec<Vec<u8>>>>,
            drops: Rc<Cell<u32>>,
        }

        impl Drop for Added {
            fn drop(&mut self) {
                self.drops.set(self.drops.get() + 1);
            }
        }

        impl SessionDatagramLink for Added {
            fn service(&self) {}

            fn try_recv(&self) -> Option<RxFrame> {
                None
            }
        }

        impl BoxedLinkDriver for Added {
            fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
                copied_send(self, bytes, reliability, Priority::DEFAULT)
            }

            fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
                self.tx.acquire(0)
            }

            fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
                self.tx.storage(slot)
            }

            fn tx_slot_send(
                &self,
                slot: TxSlot,
                start: usize,
                len: usize,
                _reliability: Reliability,
                _priority: Priority,
            ) -> LinkSendOutcome {
                let frame = self
                    .tx
                    .take(slot, start, len)
                    .expect("the slot holds the frame");
                self.seen.borrow_mut().push(frame.to_vec());
                LinkSendOutcome::Sent
            }

            fn tx_slot_abort(&self, slot: TxSlot) {
                self.tx.release(slot);
            }

            fn open_blocking(&self) {}

            fn close_blocking(&self) {}

            fn link_mtu(&self) -> usize {
                1_234
            }
        }

        /// The stack's links, closed over the kind `Added`.
        type Closed = IpLinks<
            Datagrams,
            Dial,
            NoDial,
            NoGroups,
            OneTask,
            ClosedSet<Added, crate::ip_link::NoKinds>,
        >;
        /// The one type those links are sent through.
        type Whole =
            IpLinkOf<OneTask, IpSockets<Datagrams, Dial, NoDial, OneTask>, ClosedSet<Added>>;

        /// The two handles name the one type: the stack's links' sink and the added link's.
        fn one_type<K: ?Sized>(
            _stack: &crate::link_cells::CellOwner<K>,
            _added: &crate::link_cells::CellOwner<K>,
        ) {
        }

        let added = |seen: &Rc<RefCell<Vec<Vec<u8>>>>, drops: &Rc<Cell<u32>>| Added {
            tx: TxLender::new(TxRegion::heap(1, 64)),
            seen: Rc::clone(seen),
            drops: Rc::clone(drops),
        };
        let seen = Rc::default();
        let drops = Rc::new(Cell::new(0));
        let links: Closed = IpLinks::<Datagrams, Dial>::new(NODE, Dial).closed();
        let datagram = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link of the stack");
        // SAFETY: the held link's reference is read while its owner, held beside it here, lives.
        let (whole, link) =
            unsafe { <Whole as HoldsLink<Added, OneTask>>::hold(added(&seen, &drops)) }
                .expect("a heap cell");
        one_type(datagram.sink(), &whole);
        // Where a wrapping stack's kind is built the held link is a variant of the added link,
        // which carries a tag of its own; elsewhere it is the added variant's field itself.
        #[cfg(any(feature = "ws", feature = "serial", feature = "unixpipe"))]
        let (IpLink::Added(crate::ip_link::AddedLink::Held(field)), offset) = (
            &*whole,
            core::mem::align_of::<crate::ip_link::AddedLink<Added, crate::ip_link::NoKinds>>()
                + core::mem::align_of::<Added>(),
        ) else {
            panic!("the added link is the stack's added variant, the held kind");
        };
        #[cfg(not(any(feature = "ws", feature = "serial", feature = "unixpipe")))]
        let (IpLink::Added(field), offset) = (&*whole, core::mem::align_of::<Added>()) else {
            panic!("the added link is the stack's added variant");
        };
        assert!(
            core::ptr::eq(field, crate::link_cells::CellRef::as_ptr(&link)),
            "the typed reference is on the held kind's field"
        );
        assert_eq!(
            crate::link_cells::CellRef::as_ptr(&link) as usize
                - core::ptr::from_ref::<Whole>(&whole) as usize,
            offset,
            "the field lies where the variants' layouts put it"
        );
        assert_eq!(
            whole.link_mtu(),
            1_234,
            "a read through the whole link is the added link's"
        );
        assert_eq!(
            whole.send_blocking(&[1, 2, 3], Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            *seen.borrow(),
            [alloc::vec![1, 2, 3]],
            "the send reached the added link's slot"
        );
        drop(whole);
        assert_eq!(
            drops.get(),
            1,
            "the owner lets the link go once, the reference keeping nothing"
        );

        // SAFETY: the held link's reference is read while its owner, held beside it here, lives.
        let (sink, link) = unsafe {
            <dyn BoxedLinkDriver as HoldsLink<Added, OneTask>>::hold(added(&seen, &drops))
        }
        .expect("a heap cell");
        assert!(
            core::ptr::addr_eq(
                core::ptr::from_ref::<dyn BoxedLinkDriver>(&*sink),
                crate::link_cells::CellRef::as_ptr(&link)
            ),
            "CONTROL: the table's sink is the link's own cell"
        );
        assert_eq!(sink.link_mtu(), 1_234);
        drop(sink);
        assert_eq!(drops.get(), 2);
    }

    /// A closed set over a `ws/` kind places the link a wrapping stack makes as its added variant
    /// of that kind, in the one cell the sink of the stack's one type owns and its pump reads, and
    /// answers the kind's driver from it. Turned red by a placed link written under another tag
    /// (the held kind's, say), whose driver the stack would not find, by a pump and a sink on two
    /// cells, or by a placed link its owner does not drop once.
    #[cfg(all(feature = "ws", feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_closed_set_places_a_wrapping_stacks_link_as_its_kind() {
        use alloc::rc::Rc;
        use core::cell::Cell;

        use crate::ip_link::{Kinds, NoLink};
        use crate::link_storage::{copied_send, TxLender, TxRegion};

        /// A link a wrapping stack makes: it sends nothing anywhere, and counts its drops.
        struct Wrapped {
            tx: TxLender<TxRegion>,
            drops: Rc<Cell<u32>>,
        }

        impl Drop for Wrapped {
            fn drop(&mut self) {
                self.drops.set(self.drops.get() + 1);
            }
        }

        impl SessionDatagramLink for Wrapped {
            fn service(&self) {}

            fn try_recv(&self) -> Option<RxFrame> {
                None
            }
        }

        impl BoxedLinkDriver for Wrapped {
            fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
                copied_send(self, bytes, reliability, Priority::DEFAULT)
            }

            fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
                self.tx.acquire(0)
            }

            fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
                self.tx.storage(slot)
            }

            fn tx_slot_send(
                &self,
                slot: TxSlot,
                _start: usize,
                _len: usize,
                _reliability: Reliability,
                _priority: Priority,
            ) -> LinkSendOutcome {
                self.tx.release(slot);
                LinkSendOutcome::Sent
            }

            fn tx_slot_abort(&self, slot: TxSlot) {
                self.tx.release(slot);
            }

            fn open_blocking(&self) {}

            fn close_blocking(&self) {}

            fn link_mtu(&self) -> usize {
                4_321
            }
        }

        /// The stack's links, closed over `Wrapped` as the `ws/` kind a wrapping stack adds.
        type Closed =
            IpLinks<Datagrams, Dial, NoDial, NoGroups, OneTask, ClosedSet<NoLink, Kinds<Wrapped>>>;
        /// How the stack places a link of that kind.
        type Ws = WsKind<Wrapped>;

        let drops = Rc::new(Cell::new(0));
        let placed = <Closed as PlacesLink<Ws, OneTask>>::place(&None, true, |place| {
            place.write(Wrapped {
                tx: TxLender::new(TxRegion::heap(1, 64)),
                drops: Rc::clone(&drops),
            })
        })
        .expect("a heap cell");
        assert!(
            matches!(&*placed, IpLink::Added(AddedLink::Ws(_))),
            "the placed link is the stack's added variant of the ws/ kind"
        );
        assert_eq!(
            <Closed as PlacesLink<Ws, OneTask>>::driver(&placed).map(BoxedLinkDriver::link_mtu),
            Some(4_321),
            "the stack answers the kind's driver from the placed link"
        );
        assert_eq!(
            placed.link_mtu(),
            4_321,
            "a read through the whole link is the placed link's"
        );
        let at = CellRc::as_ptr(&placed);
        let opened = <Closed as PlacesLink<Ws, OneTask>>::opened(placed);
        assert!(
            core::ptr::eq(core::ptr::from_ref(&**opened.sink()), at),
            "the sink owns the placed cell"
        );
        // SAFETY: the copy is read while the opened link, which holds its sink, lives.
        assert!(
            core::ptr::eq(
                crate::link_cells::CellRef::as_ptr(&unsafe { opened.pump().reference() }),
                at
            ),
            "the pump reads the same cell"
        );
        assert_eq!(drops.get(), 0, "the owner keeps the link");
        drop(opened);
        assert_eq!(drops.get(), 1, "the owner drops the link once");
    }

    /// A closed link placed in a lent cell gives the cell back when its sink goes, the link
    /// dropped whole as the variant it was written as. Turned red by a link whose tag does not name
    /// the variant written, whose drop would read another variant's field.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_closed_link_in_a_lent_cell_gives_it_back_whole() {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial)
            .closed::<crate::ip_link::NoLink, crate::ip_link::NoKinds>();
        let size = links.link_cell_bytes();
        let bytes = Arena::byte_cells_bytes(size, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every link placed in it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let cells = arena.lend_byte_cells(size, 1).expect("one cell");
        links.lend_cells(Some(cells));

        for to in [Locator::tcp(ROUTER), Locator::udp(ROUTER)] {
            let opened = links.open_initiator(to).expect("a link in the cell");
            assert_eq!(cells.in_use(), 1, "the link took the cell");
            drop(opened);
            assert_eq!(cells.in_use(), 0, "the link that went gave its cell back");
        }
    }

    /// Links counted by a kind whose cells and buffers are the heap's hold sources that name no
    /// table and open each link in a block of the heap of its own over buffers of its own, none
    /// refused for want of a cell or a buffer, of the stack's shape until a session sizes the
    /// source and of the session's batch after. Turned red by a stack whose links' cells or buffers
    /// are made otherwise than its kind's sources say.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn links_whose_cells_are_the_heaps_open_each_link_on_the_heap() {
        use crate::link_cells::{HeapCells, OnHeap};
        use crate::link_storage::HeapBuffers;

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).counted_by::<OnHeap<OneTask>>();
        // The kind's sources are the heap's: no table could be lent to these links.
        links.lend_cells(HeapCells);
        links.lend_buffers(HeapBuffers::default());
        let stream = links
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link on the heap");
        let datagram = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link on the heap beside it");
        // SAFETY: the copy is read while the opened link, which holds its sink, lives.
        assert!(
            crate::link_cells::CellRef::owner_lives(&unsafe { datagram.pump().reference() }),
            "a link's pump reads the one cell its sink owns"
        );
        assert_eq!(
            datagram.sink().link_rx_capacity(),
            UDP_RX_CAPACITY,
            "a datagram link receives into a buffer of its own of the largest datagram"
        );
        drop((stream, datagram));

        // Sized by its session, a link receives into a buffer of the session's batch.
        links.lend_buffers(HeapBuffers::sized(512, 1));
        let sized = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link of the session's batch");
        assert_eq!(sized.sink().link_rx_capacity(), 512);
    }

    /// Links counted as several threads count a link's handles place each link in a cell of a
    /// table of atomic flags, which the link's sink owns and its pump reads: the cell goes back
    /// when the sink goes, and a link past the cells is refused as exhausted.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        target_has_atomic = "8"
    ))]
    #[test]
    fn links_counted_by_several_threads_place_each_link_in_atomic_cells() {
        use core::sync::atomic::AtomicBool;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        use crate::link_cells::Atomic;

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).counted_by::<Atomic>();
        let size = links.link_cell_bytes();
        let bytes = Arena::byte_cells_bytes(size, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every link placed in it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let cells = arena
            .lend_byte_cells_of::<AtomicBool>(size, 1)
            .expect("one cell");
        links.lend_cells(Some(cells));

        let link = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link in the cell");
        assert_eq!(cells.in_use(), 1, "the link took the cell");
        // SAFETY: the copy is read while the opened link, which holds its sink, lives.
        assert!(
            crate::link_cells::CellRef::owner_lives(&unsafe { link.pump().reference() }),
            "the sink owns the link the pump reads"
        );
        assert!(
            matches!(
                links.open_initiator(Locator::udp(ROUTER)),
                Err(LinkOpenError::Exhausted)
            ),
            "a link past the cells is refused"
        );
        drop(link);
        assert_eq!(cells.in_use(), 0, "the link's sink gave its cell back");
    }

    /// A stream dial begun before its stream is made is placed, once made, where the links' own
    /// are: in the cells the links were lent, and refused as exhausted once another link holds
    /// the last of them. A dial being made holds no cell. The CONTROL is the same dial on links
    /// lent none, made on the heap whatever the count.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "dial-in-flight"
    ))]
    #[test]
    fn a_begun_stream_dial_is_placed_where_the_links_own_are() {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        let size = links.link_cell_bytes();
        let bytes = Arena::byte_cells_bytes(size, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every link placed in it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let cells = arena.lend_byte_cells(size, 1).expect("one cell");
        links.lend_cells(Some(cells));

        let mut first = links
            .begin_initiator(Locator::tcp(ROUTER))
            .expect("the dial begins");
        let mut second = links
            .begin_initiator(Locator::tcp(ROUTER))
            .expect("the dial begins");
        assert_eq!(cells.in_use(), 0, "a dial being made holds no cell");
        let made = first
            .poll()
            .expect("the dial answered")
            .expect("a stream link in the cell");
        assert_eq!(cells.in_use(), 1, "the link the dial made took the cell");
        assert!(
            matches!(second.poll(), Some(Err(LinkOpenError::Exhausted))),
            "a link past the cells is refused"
        );
        drop(made);
        assert_eq!(cells.in_use(), 0, "the link that went gave its cell back");

        let heap = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        let mut one = heap
            .begin_initiator(Locator::tcp(ROUTER))
            .expect("the dial begins");
        let mut two = heap
            .begin_initiator(Locator::tcp(ROUTER))
            .expect("the dial begins");
        assert!(
            matches!(one.poll(), Some(Ok(_))) && matches!(two.poll(), Some(Ok(_))),
            "CONTROL: links lent no cells make each dialled link on the heap"
        );
    }

    /// Without `dial-in-flight`, or on links told to make their dials in the call (the policy off,
    /// `SessionLinks::dial_in_flight`), a stream dial is made in the call that begins it: a `tcp/`
    /// dial takes its link's cell as it begins, a dial past the cells is refused as it begins, and
    /// the made dial answers its link at once, once; a `tls/` dial connects by the channel's
    /// waiting dial and never by the one begun without waiting, and a connection the other end
    /// refuses is refused as the dial begins. Turned red by a `begin_initiator` that begins the stream without
    /// waiting for it (`StreamDial::dial_started`), which places the link at its first ask.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_stream_dial_without_dials_in_flight_is_made_where_it_is_begun() {
        #[cfg(not(feature = "dial-in-flight"))]
        use crate::session_drive::PendingDial;
        use alloc::rc::Rc;
        use core::cell::Cell;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        /// The dial of [`Channel`]s, counting each dial that waited and each begun without.
        struct Counted {
            waited: Rc<Cell<usize>>,
            started: Rc<Cell<usize>>,
        }

        impl StreamDial for Counted {
            type Stream = Channel;
            fn dial(&self, to: SocketAddr) -> Result<Channel, LinkOpenError> {
                self.waited.set(self.waited.get() + 1);
                ChannelDial.dial(to)
            }
            fn dial_started(&self, to: SocketAddr) -> Result<Channel, LinkOpenError> {
                self.started.set(self.started.get() + 1);
                ChannelDial.dial(to)
            }
        }

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        let size = links.link_cell_bytes();
        let bytes = Arena::byte_cells_bytes(size, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every link placed in it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let cells = arena.lend_byte_cells(size, 1).expect("one cell");
        links.lend_cells(Some(cells));
        #[cfg(feature = "dial-in-flight")]
        links.dial_in_flight(false);

        let mut made = links
            .begin_initiator(Locator::tcp(ROUTER))
            .expect("the dial is made");
        assert_eq!(
            cells.in_use(),
            1,
            "the link took its cell as its dial began"
        );
        assert!(
            matches!(
                links.begin_initiator(Locator::tcp(ROUTER)),
                Err(LinkOpenError::Exhausted)
            ),
            "a link past the cells is refused as its dial begins"
        );
        let link = made
            .poll()
            .expect("the dial answered at once")
            .expect("the stream link");
        assert!(made.poll().is_none(), "a dial answers once");
        drop(link);
        assert_eq!(cells.in_use(), 0, "the link that went gave its cell back");

        let (waited, started) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let secure = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_tls(Counted {
            waited: waited.clone(),
            started: started.clone(),
        });
        #[cfg(feature = "dial-in-flight")]
        let secure = {
            let mut secure = secure;
            secure.dial_in_flight(false);
            secure
        };
        let mut channel = secure
            .begin_initiator(Locator::tls(ROUTER))
            .expect("the channel is made");
        assert!(
            matches!(channel.poll(), Some(Ok(_))),
            "made in the call that began it"
        );
        assert!(
            matches!(
                secure.begin_initiator(Locator::tls(refusing())),
                Err(LinkOpenError::Refused)
            ),
            "a connection the other end refuses is refused as the dial begins"
        );
        assert_eq!(
            (waited.get(), started.get()),
            (2, 0),
            "every channel was waited for"
        );
    }

    /// Links told nothing, or told to leave their dials under way (the `dial-in-flight` policy
    /// on), begin a `tls/` channel without waiting for it and make its link at its first ask; told
    /// to make them in the call (the policy off, zenoh-pico's open) they wait for the channel as
    /// the dial begins. Turned red by a `begin_initiator` that reads not what its links were told,
    /// either way.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "dial-in-flight"
    ))]
    #[test]
    fn a_stream_dial_is_left_under_way_only_as_its_links_are_told() {
        use alloc::rc::Rc;
        use core::cell::Cell;

        /// The dial of [`Channel`]s, counting each dial that waited and each begun without.
        struct Counted {
            waited: Rc<Cell<usize>>,
            started: Rc<Cell<usize>>,
        }

        impl StreamDial for Counted {
            type Stream = Channel;
            fn dial(&self, to: SocketAddr) -> Result<Channel, LinkOpenError> {
                self.waited.set(self.waited.get() + 1);
                ChannelDial.dial(to)
            }
            fn dial_started(&self, to: SocketAddr) -> Result<Channel, LinkOpenError> {
                self.started.set(self.started.get() + 1);
                ChannelDial.dial(to)
            }
        }

        let (waited, started) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let mut secure = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_tls(Counted {
            waited: waited.clone(),
            started: started.clone(),
        });
        let mut told_nothing = secure
            .begin_initiator(Locator::tls(ROUTER))
            .expect("the dial begins");
        assert_eq!(
            (waited.get(), started.get()),
            (0, 1),
            "links told nothing leave the channel under way"
        );
        assert!(
            matches!(told_nothing.poll(), Some(Ok(_))),
            "the channel's link is made at its first ask"
        );

        secure.dial_in_flight(false);
        let mut made = secure
            .begin_initiator(Locator::tls(ROUTER))
            .expect("the channel is made");
        assert_eq!(
            (waited.get(), started.get()),
            (1, 1),
            "the policy off waits for the channel as the dial begins"
        );
        assert!(matches!(made.poll(), Some(Ok(_))), "made in the call");

        secure.dial_in_flight(true);
        let _under_way = secure
            .begin_initiator(Locator::tls(ROUTER))
            .expect("the dial begins");
        assert_eq!(
            (waited.get(), started.get()),
            (1, 2),
            "the policy on leaves the channel under way again"
        );
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_acceptor_is_a_datagram_link_with_no_peer_yet() {
        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        let accepting = links
            .open_acceptor(7447)
            .expect("an accepting link")
            .into_sink();
        assert_eq!(
            kind(&*accepting),
            Some(wz_session_core::link::LinkKind::Udp)
        );
        assert!(
            accepting.link_endpoints().is_none(),
            "no peer until an InitSyn names one"
        );
    }

    /// An acceptor of links lent cells is placed in one, as a dialled link is, and has no peer
    /// until an `InitSyn` names one; an acceptor past the cells is refused as exhausted.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_acceptor_of_links_lent_cells_is_placed_in_one() {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        let size = links.link_cell_bytes();
        let bytes = Arena::byte_cells_bytes(size, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every link placed in it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let cells = arena.lend_byte_cells(size, 1).expect("one cell");
        links.lend_cells(Some(cells));

        let accepting = links
            .open_acceptor(7447)
            .expect("an accepting link in the cell");
        assert_eq!(cells.in_use(), 1, "the acceptor took the cell");
        assert!(
            accepting.sink().link_endpoints().is_none(),
            "no peer until an InitSyn names one"
        );
        assert!(
            matches!(links.open_acceptor(7448), Err(LinkOpenError::Exhausted)),
            "an acceptor past the cells is refused"
        );
    }

    /// The `udp/` listener of the heap profile against a socket whose datagrams the test queues,
    /// its port over rows and slots a session lent.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    mod udp_listener {
        use super::*;
        use crate::link_cells::OneTask;
        use crate::stream_link::NoStream;
        use alloc::collections::VecDeque;
        use alloc::rc::Rc;
        use alloc::vec;
        use alloc::vec::Vec;
        use core::cell::RefCell;

        type Queue = Rc<RefCell<VecDeque<(Vec<u8>, SocketAddr)>>>;
        type Sent = Rc<RefCell<Vec<(SocketAddr, Vec<u8>)>>>;

        /// A socket that hands out what the test queued, in order, and keeps what it sends.
        struct Inbox {
            queued: Queue,
            sent: Sent,
        }

        impl DatagramSocket for Inbox {
            type Error = ();
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            type Waits = crate::session_drive::NoWaits;
            fn bind(_at: SocketAddr) -> Result<Self, ()> {
                Ok(Self {
                    queued: Queue::default(),
                    sent: Sent::default(),
                })
            }
            fn local(&self) -> SocketAddr {
                LISTENING
            }
            fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), ()> {
                self.sent.borrow_mut().push((to, bytes.to_vec()));
                Ok(())
            }
            fn wait_readable(&self, _timeout_ms: c_int) {}
            fn times_out(&self) -> bool {
                false
            }
            fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, ()> {
                self.try_recv(buf)
            }
            fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, ()> {
                Ok(self.queued.borrow_mut().pop_front().map(|(bytes, from)| {
                    buf[..bytes.len()].copy_from_slice(&bytes);
                    (bytes.len(), from)
                }))
            }
        }

        const LISTENING: SocketAddr = SocketAddr::new(NODE, 7447);
        const PEER_A: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)), 50_001);
        const PEER_B: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 8)), 50_002);
        /// An `InitSyn` header and a byte: what opens a session.
        const SYN: &[u8] = &[0x01, 0x09];

        /// The listener the tests open links with, its links' sockets placed as its stack states.
        type Listener = IpUdpListener<
            Inbox,
            NoStream,
            NoStream,
            IpSockets<Inbox, NoDial, NoDial, OneTask>,
            OneTask,
            OwnedOpenSet,
        >;

        /// A listener over a fresh [`Inbox`], with the queue the test fills and what was sent:
        /// counted for one task and held by their sinks, as the links it opens (`OwnedHeapLink`)
        /// are, its port over rows of two peers and slots enough for one peer's whole backlog beside
        /// the slot read into.
        fn listener() -> (Listener, Queue, Sent) {
            let queued = Queue::default();
            let sent = Sent::default();
            let socket = Inbox {
                queued: Rc::clone(&queued),
                sent: Rc::clone(&sent),
            };
            let (ports, _slots) =
                crate::udp_link::leaked_ports(2, crate::udp_link::PORT_PEER_BACKLOG + 2, 64);
            let port = UdpPort::new(socket, Some(ports)).expect("a book and a slot to read into");
            let listener = IpUdpListener {
                port: CellRc::try_on_heap(port).expect("the heap has room"),
                shape: LinkShape::default(),
                set: core::marker::PhantomData,
            };
            (listener, queued, sent)
        }

        /// Everything `link` reads now, a datagram at a time.
        fn read_all(link: &OpenedLink<OwnedHeapLink>) -> Vec<Vec<u8>> {
            let mut got = Vec::new();
            while link.pump().recv_with(&mut |bytes| got.push(bytes.to_vec())) {}
            got
        }

        /// Each source whose `InitSyn` reaches the port is given a link of its own, which reads that
        /// source's datagrams alone, in the order they came, whoever took them off the socket; a
        /// datagram read for another link waits as input its owner steps at once; and a link's
        /// sends leave by the port, to its peer.
        #[test]
        fn each_source_that_opens_a_session_gets_a_link_of_its_own() {
            let (listener, queued, sent) = listener();
            assert_eq!(listener.local(), Locator::udp(LISTENING));
            assert!(listener.accept().expect("a readable port").is_none());
            for (bytes, from) in [
                (SYN, PEER_A),
                (SYN, PEER_B),
                (&[0x05, 0xa1][..], PEER_A),
                (&[0x05, 0xb1][..], PEER_B),
            ] {
                queued.borrow_mut().push_back((bytes.to_vec(), from));
            }
            let a = listener
                .accept()
                .expect("a readable port")
                .expect("A's link");
            let b = listener
                .accept()
                .expect("a readable port")
                .expect("B's link");
            assert!(
                listener.accept().expect("a readable port").is_none(),
                "two sources, two links"
            );
            assert_eq!(
                kind(&**a.sink()),
                Some(wz_session_core::link::LinkKind::Udp)
            );
            assert!(
                b.pump().holds_input(),
                "what the listener took for B waits as B's input"
            );

            assert_eq!(read_all(&a), [SYN.to_vec(), vec![0x05, 0xa1]]);
            assert_eq!(read_all(&b), [SYN.to_vec(), vec![0x05, 0xb1]]);
            assert!(!b.pump().holds_input());

            queued.borrow_mut().push_back((vec![0x05, 0xb2], PEER_B));
            assert!(
                read_all(&a).is_empty(),
                "A's read takes B's datagram off the socket and does not read it"
            );
            assert_eq!(read_all(&b), [vec![0x05, 0xb2]]);

            assert!(matches!(
                b.sink().send_blocking(b"to-b", Reliability::BestEffort),
                LinkSendOutcome::Sent
            ));
            assert_eq!(*sent.borrow(), [(PEER_B, b"to-b".to_vec())]);
        }

        /// A datagram from a source with no link that opens no session is dropped and counted, and
        /// a link that is let go of frees its source: what it sends next is a stray until its next
        /// `InitSyn`, which opens a new link.
        #[test]
        fn a_stray_opens_no_link_and_a_link_let_go_of_frees_its_source() {
            let (listener, queued, _sent) = listener();
            queued.borrow_mut().push_back((vec![0x05, 0xc1], PEER_A));
            assert!(listener.accept().expect("a readable port").is_none());
            assert_eq!(listener.port.strays(), 1);

            queued.borrow_mut().push_back((SYN.to_vec(), PEER_A));
            let a = listener
                .accept()
                .expect("a readable port")
                .expect("A's link");
            drop(a);
            queued.borrow_mut().push_back((vec![0x05, 0xa2], PEER_A));
            assert!(listener.accept().expect("a readable port").is_none());
            assert_eq!(
                listener.port.strays(),
                2,
                "the source of a link let go of is no peer of the port"
            );

            queued.borrow_mut().push_back((SYN.to_vec(), PEER_A));
            let again = listener
                .accept()
                .expect("a readable port")
                .expect("A's new link");
            assert_eq!(read_all(&again), [SYN.to_vec()]);
        }

        /// A peer that sends more than its link reads has the excess dropped and counted, and the
        /// datagrams kept are the first ones.
        #[test]
        fn a_peer_past_its_backlog_has_the_excess_dropped() {
            let (listener, queued, _sent) = listener();
            queued.borrow_mut().push_back((SYN.to_vec(), PEER_A));
            let a = listener
                .accept()
                .expect("a readable port")
                .expect("A's link");
            for n in 0..crate::udp_link::PORT_PEER_BACKLOG {
                queued.borrow_mut().push_back((vec![0x05, n as u8], PEER_A));
            }
            assert!(listener.accept().expect("a readable port").is_none());
            assert_eq!(
                listener.port.overflows(),
                1,
                "the InitSyn and the backlog fill it"
            );
            let read = read_all(&a);
            assert_eq!(read.len(), crate::udp_link::PORT_PEER_BACKLOG);
            assert_eq!(read[0], SYN.to_vec());
        }

        /// A listener whose session lent the stack its tables claims each link's buffers there: a
        /// source past the tables' one link is let go of with the tables exhausted, and the next
        /// `InitSyn` of that source opens a link once the first link's buffers are back.
        #[test]
        fn a_listened_link_claims_its_buffers_from_the_sessions_tables() {
            use wz_session_core::bounded::{Arena, ARENA_ALIGN};

            #[derive(Clone, Copy)]
            #[repr(C, align(16))]
            struct Block([u8; ARENA_ALIGN]);

            let (rx_len, slot_len) = (66, 34);
            let bytes = Arena::counted_cells_bytes(rx_len, 1)
                .and_then(|rx| Arena::byte_cells_bytes(2 * slot_len, 1).map(|tx| rx + tx))
                .expect("within the address space");
            let region: &'static mut [Block] =
                vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
            // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
            // leaked, so nothing else uses it and it outlives every link that claims from it.
            let mut arena =
                unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
            let tables = LinkTables::new(
                arena
                    .lend_counted_cells_of(rx_len, 1)
                    .expect("the receive table"),
                arena
                    .lend_byte_cells(2 * slot_len, 1)
                    .expect("the outbound table"),
                slot_len,
            );
            let (mut listener, queued, _sent) = listener();
            listener.shape.lent = Some(tables);
            queued.borrow_mut().push_back((SYN.to_vec(), PEER_A));
            queued.borrow_mut().push_back((SYN.to_vec(), PEER_B));
            let a = listener
                .accept()
                .expect("a readable port")
                .expect("A's link");
            assert_eq!(a.sink().link_rx_capacity(), rx_len, "the tables' buffer");
            assert_eq!(tables.in_use(), 1);
            assert!(matches!(listener.accept(), Err(LinkOpenError::Exhausted)));
            drop(a);
            assert_eq!(tables.in_use(), 0);
            queued.borrow_mut().push_back((SYN.to_vec(), PEER_B));
            let b = listener
                .accept()
                .expect("a readable port")
                .expect("B's link once the buffers are back");
            assert_eq!(b.sink().link_rx_capacity(), rx_len);
            assert_eq!(tables.in_use(), 1);
        }

        /// A stack whose session lent its ports rows and a table of slots opens each port over
        /// them, the port taking a slot to read into, refuses a port the table has no slot left
        /// for as exhausted, and has the slot back once the port goes. The refused case before it
        /// is the same stack lent nothing, which opens no port at all. Turned red by a port of the
        /// stack's own memory, which would open in both refused cases.
        #[test]
        fn a_port_reads_into_the_slots_its_session_lent() {
            let at = Locator::udp(SocketAddr::new(NODE, 0));
            let bare = IpLinks::<Datagrams<true>, Dial>::new(NODE, Dial);
            assert!(
                matches!(bare.open_listener(at), Err(LinkOpenError::Exhausted)),
                "links lent nothing keep no port"
            );

            let (ports, slots) = crate::udp_link::leaked_ports(1, 1, 64);
            let mut lent = IpLinks::<Datagrams<true>, Dial>::new(NODE, Dial);
            assert!(
                lent.lend_ports(Some(ports)).is_ok(),
                "the heap has room for the book"
            );
            let first = lent.open_listener(at);
            assert!(first.is_ok(), "a port over the table");
            assert_eq!(slots.in_use(), 1, "the port took a slot to read into");
            assert!(matches!(
                lent.open_listener(at),
                Err(LinkOpenError::Exhausted)
            ));
            drop(first);
            assert_eq!(slots.in_use(), 0, "a port that goes gives its slot back");
        }

        /// A stack whose session gave its ports their memory listens on `udp/` where its datagram
        /// socket binds, at the port the socket chose, and a stack that carries no datagram refuses
        /// it as unsupported, whatever its ports were given.
        #[test]
        fn a_stack_listens_on_udp_where_it_carries_datagrams() {
            let mut links = IpLinks::<Datagrams<true>, Dial>::new(NODE, Dial);
            let (ports, _slots) = crate::udp_link::leaked_ports(1, 1, 64);
            assert!(
                links.lend_ports(Some(ports)).is_ok(),
                "the heap has room for the book"
            );
            let listener = links
                .open_listener(Locator::udp(SocketAddr::new(NODE, 0)))
                .unwrap_or_else(|_| panic!("a datagram socket binds"));
            assert_eq!(
                listener.local(),
                Locator::udp(SocketAddr::new(NODE, 40_001))
            );
            let none = IpLinks::<crate::udp_link::NoDatagram, Dial>::new(NODE, Dial);
            assert!(matches!(
                none.open_listener(Locator::udp(SocketAddr::new(NODE, 0))),
                Err(LinkOpenError::Unsupported)
            ));
        }
    }

    /// A stack whose links take their memory on use opens a `udp/` listener over the rows and
    /// buffers of the heap its session sized, and refuses it as exhausted while no session sized
    /// them. Turned red by a port of the heap's memory no session counted, which would open in the
    /// refused case. The CONTROL is the same links once sized.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn an_on_use_stack_listens_on_udp_over_the_ports_its_session_sized_alone() {
        use crate::link_cells::{OnHeap, OneTask};
        use crate::udp_link::HeapPorts;

        let at = Locator::udp(SocketAddr::new(NODE, 0));
        let mut links =
            IpLinks::<Datagrams<true>, Dial>::new(NODE, Dial).counted_by::<OnHeap<OneTask>>();
        assert!(
            matches!(links.open_listener(at), Err(LinkOpenError::Exhausted)),
            "no session sized the ports"
        );
        assert!(
            links.lend_ports(HeapPorts::sized(2, 4, 64)).is_ok(),
            "the heap has room for the book"
        );
        assert!(
            links.open_listener(at).is_ok(),
            "CONTROL: a port over the memory the session sized"
        );
    }

    /// The port a stack listens on is the variant its locator names, and answers as that
    /// variant: a `tcp/` port is bound where its stream listener is and asked for a connection
    /// only once a wait found it ready, a `udp/` one is bound where its datagram socket chose and
    /// asked at every step. Turned red by an arm of `on_port` that answers for another variant,
    /// or by a call left to the trait's provided answer (a stream port asked at every step).
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    #[test]
    fn a_port_is_the_variant_its_locator_names() {
        /// A dial whose ports queue no connection.
        struct Ports;
        /// A stream port bound on 7447 with no connection queued.
        struct Queue;

        impl StreamListen for Queue {
            type Stream = Stream;
            fn local(&self) -> SocketAddr {
                SocketAddr::new(NODE, 7447)
            }
            fn accept(&self) -> Result<Option<Stream>, LinkOpenError> {
                Ok(None)
            }
        }

        impl StreamDial for Ports {
            type Stream = Stream;
            fn dial(&self, to: SocketAddr) -> Result<Stream, LinkOpenError> {
                Ok(Stream(to))
            }
            fn listen(
                &self,
                _at: SocketAddr,
            ) -> Result<Box<dyn StreamListen<Stream = Stream>>, LinkOpenError> {
                Ok(Box::new(Queue))
            }
        }

        let mut links = IpLinks::<Datagrams<true>, Ports>::new(NODE, Ports);
        let (ports, _slots) = crate::udp_link::leaked_ports(1, 1, 64);
        assert!(
            links.lend_ports(Some(ports)).is_ok(),
            "the heap has room for the book"
        );
        let tcp = links
            .open_listener(Locator::tcp(SocketAddr::new(NODE, 7447)))
            .unwrap_or_else(|_| panic!("a stream port"));
        assert!(matches!(tcp, IpListenerOf::Tcp(_)));
        assert_eq!(tcp.local(), Locator::tcp(SocketAddr::new(NODE, 7447)));
        assert!(tcp.asked_when_ready(), "a stream port is asked when ready");
        assert!(matches!(tcp.accept(), Ok(None)), "no connection queued");
        let udp = links
            .open_listener(Locator::udp(SocketAddr::new(NODE, 0)))
            .unwrap_or_else(|_| panic!("a datagram port"));
        assert!(matches!(udp, IpListenerOf::Udp(_)));
        assert_eq!(udp.local(), Locator::udp(SocketAddr::new(NODE, 40_001)));
        assert!(
            !udp.asked_when_ready(),
            "a datagram port is asked at every step"
        );
    }
}
