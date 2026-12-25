// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A platform's datagram and stream sockets as ONE network stack: a dial to `udp/...` opens the
//! datagram link (`udp_link`), a dial to `tcp/...` the stream link (`stream_link`), a dial to
//! `tls/...` the stream link over the secure channel the stack was given (`with_tls`; without one
//! it is unsupported). Each is the one [`LinkBody`]: a value in a session slot on the slot profile,
//! a value in a cell of its own on the heap profile, read there as `IpLink` with the links a stack
//! wrapping this one makes among them.
//!
//! On the slot profile the stack is `IpStack`, whose links claim their buffers from the image's
//! tables and live in the session slots. On the heap profile it is `IpLinks`, the session shell's
//! `SessionLinks` over the same two sockets, whose links allocate their buffers when they open, or
//! claim them from the tables a session lays out in the memory it reserved when it opened
//! (`SessionLinks::lend_buffers`).
//!
//! A platform with both sockets (the host's) names both; one with datagram sockets only names no
//! stream dial (`NoDial`), and one with streams only no datagram socket (`NoDatagram`), and a dial
//! to what it does not carry is refused as unsupported before any buffer is claimed. Which links an
//! image can dial is then the stack it names, not a flag beside it.

#[cfg(any(feature = "session-slot", feature = "alloc"))]
use core::net::{IpAddr, SocketAddr};

#[cfg(feature = "session-slot")]
use wz_session_core::byte_cells::ByteSource;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::group_locator::GroupLocator;
#[cfg(feature = "session-slot")]
use wz_session_core::session_slot::SlotDriver;

#[cfg(any(feature = "alloc", feature = "session-slot"))]
use crate::erased_socket::ErasedSocket;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::erased_socket::StackSockets;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::erased_socket::{HoldsSocket, PlacedSockets};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::group_transport::{
    GroupJoiner, GroupLent, GroupOptions, GroupSocket, GroupSource, NoGroups, OverGroup,
};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::ip_link::{HeldKind, IpLink, NoLink, OwnedLink, PlacesStream};
use crate::link_body::LinkBody;
#[cfg(feature = "session-slot")]
use crate::link_body::NoLink;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::link_cells::{CellRc, CellSource, CountKind, OneTask};
#[cfg(any(feature = "alloc", feature = "session-slot"))]
use crate::link_storage::RxRegion;
#[cfg(feature = "session-slot")]
use crate::link_storage::TxRegion;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::link_storage::{BufferSource, LinkBuffers, RxOf, TxAsk, TxOf};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::SessionDatagramLink;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::WaitOn;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::{begin_in_place, BodyPlace, KeepDial, LinkListener, SessionLinks};
#[cfg(feature = "session-slot")]
use crate::session_drive::{Accept, Bind, DriverPump, SlotStack};
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::session_drive::{LinkProto, Locator};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::{LinkWait, PendingDial};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_runtime::{LinksEntropy, NoEntropy};
#[cfg(feature = "session-slot")]
use crate::stream_link::link_over;
#[cfg(feature = "session-slot")]
use crate::stream_link::made_within;
#[cfg(any(feature = "alloc", feature = "session-slot"))]
use crate::stream_link::DialPeer;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::stream_link::NoDial;
#[cfg(feature = "session-slot")]
use crate::stream_link::NoStream;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::stream_link::Opening;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::stream_link::StreamDial;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::stream_link::StreamFlow;
#[cfg(feature = "session-slot")]
use crate::stream_link::StreamFraming;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::stream_link::StreamListen;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::stream_link::StreamSocket;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::stream_link::Taken;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::stream_link::STREAM_RX_CAPACITY;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::udp_link::bind_refused;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use crate::udp_link::dial_socket;
use crate::udp_link::DatagramSocket;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::udp_link::UDP_RX_CAPACITY;
#[cfg(feature = "session-slot")]
use crate::udp_link::{datagram_ends_fit, SERVICE_WAIT_MS};
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
use crate::udp_link::{listen_socket, LinkSocket, UdpPort};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::entropy::EntropyHolding;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::link::DEFAULT_LINK_MTU;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use wz_session_core::policy::UdpInterfaceBind;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use wz_session_core::policy_binding::PolicyValue;
#[cfg(any(feature = "session-slot", feature = "alloc"))]
use wz_session_core::transport_refusal::LinkOpenError;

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

/// The place of every socket a stack of [`IpLinks`] over the datagram sockets `U`, the plain
/// streams `D` dials and the secure channels `L` dials holds, for sessions that count as `N` does:
/// a datagram socket of its own (or, in a build that listens on `udp/`, the link socket a port's
/// peer's link holds too, `LinkSocket`), a plain stream and a secure channel, of which the place
/// is the longest, and whose links read the one datagram socket and the one stream the stack
/// carries as their types ([`StackSockets`]). The place the stack states for its sockets unless
/// its composer states a wider one ([`IpLinks::placed_in`]): one that composes a wrapping stack
/// (`ws/`, `unixpipe/`, `serial/`) states one that holds that stack's streams too.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type IpSockets<U, D, L, N> = StackSockets<
    <N as HeldDatagram<U>>::Socket,
    <D as StreamDial>::Stream,
    <L as StreamDial>::Stream,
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

/// The place a link of a stack of the slot profile holds its socket in: the longest and most
/// aligned of the stack's datagram socket `U`, the plain stream `S` its `tcp/` links run over,
/// the secure channel `T` its `tls/` links run over and the sealed datagram socket `Q` its `dtls/`
/// links run over ([`StackSockets`]), each read as its type where the stack carries one of its
/// flow. Every link of the stack is the one [`LinkBody`] over it, so a session slot holds one
/// type whichever of them it carries.
#[cfg(feature = "session-slot")]
pub type SlotSockets<U, S, T, Q = crate::udp_link::NoDatagram> = StackSockets<U, S, T, Q>;

/// The link of a stack of the slot profile over the datagram sockets `U`, the plain streams `S`,
/// the secure channels `T` and the sealed datagram sockets `Q`, a value in a session slot: its
/// [`LinkBody`] over the place of them ([`SlotSockets`]), which states the flows they carry: a stack that names no stream
/// dial (`NoDial`, whose stream is `NoStream`) holds links with none of the stream flow's code,
/// and one with no datagram socket (`NoDatagram`) none of the datagram flow's.
#[cfg(feature = "session-slot")]
pub type SlotBody<U, S, T, Q = crate::udp_link::NoDatagram> =
    LinkBody<SlotSockets<U, S, T, Q>, core::cell::Cell<bool>, NoLink>;

/// The link of [`IpStack`] over the datagram sockets `U`, the streams `D` dials and the secure
/// channels `L` dials, a value in a session slot ([`SlotBody`]).
#[cfg(feature = "session-slot")]
pub type IpDriverOf<U, D, L = NoDial> =
    SlotBody<U, <D as StreamDial>::Stream, <L as StreamDial>::Stream>;

/// A link of a stack read behind its tables, as the session shell's pump reads it: each read going
/// through the link's own table, a reference that counts nothing on the link its session's sink
/// owns ([`crate::ip_link::owned_behind_tables`]), what a stack whose links are of more than one
/// type hands its session (a test's stand-in, a program's transport).
///
/// `N` is how the cells the links lie in are counted (`crate::link_cells::CountKind`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type OwnedHeapLink<N = OneTask> = crate::ip_link::OwnedLink<dyn SessionDatagramLink, N>;

/// The link of [`IpLinks`] over the datagram sockets `U` and its streams, beside the one kind `X`
/// its composer holds, as the stack hands it to its session (`SessionLinks::Pump`): a reference
/// that counts nothing on the one type every link of the stack is, which its sink owns, holding
/// its socket in the place `P` ([`IpSockets`] unless the composer states one).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type IpPump<N, P, X = NoLink> = OwnedLink<IpLink<N, P, X>, N>;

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
/// the one that waits. A session reads each link as the one type every link of the stack is,
/// [`IpLink`], beside the one kind `X` its composer holds ([`IpLinks::closed`]), so each call
/// on a link is a tag test and its variant's body and no table is reached.
///
/// `P` is the place every link of the stack holds its socket in ([`crate::erased_socket`]): the
/// stack's own sockets' ([`IpSockets`]), which a builder that changes them states again, until
/// the composer of these links, of the stacks that wrap them or of others beside them, whose links
/// share one body, states one place for all ([`IpLinks::placed_in`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct IpLinks<
    U: DatagramSocket,
    D,
    L = NoDial,
    G = NoGroups,
    N: CountKind = OneTask,
    X = NoLink,
    P = IpSockets<U, D, L, N>,
    E = NoEntropy,
> {
    /// The network every datagram socket of these links is bound in ([`DatagramSocket::Net`]).
    net: U::Net,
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
    /// Where the buffers of the groups these links join come from, each group's receive buffer and
    /// its link's ring, as the session gave it ([`SessionLinks::lend_groups`]): tables it lent, or
    /// the lengths of each group's own; a group of links given none has the transport's own buffer.
    group_rx: N::Groups,
    datagrams: core::marker::PhantomData<fn() -> U>,
    /// The kind the composer holds, the place the links' sockets are held in, and the entropy
    /// source the sessions over these links draw from ([`LinksEntropy`]).
    added: Added<X, P, E>,
}

/// What a stack of [`IpLinks`] is made of beside its secure channel where it is kept
/// ([`IpLinks::make_in`]): what the builders of [`IpLinks`] set one by one.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct IpMaking<U: DatagramSocket, D, G> {
    /// The network every datagram socket of the links is bound in ([`DatagramSocket::Net`]).
    pub net: U::Net,
    /// The node's own address the links are bound on ([`IpLinks::new`]).
    pub local: IpAddr,
    /// The dial of the `tcp/` links.
    pub dial: D,
    /// The joiner of the links' groups ([`IpLinks::with_groups`]).
    pub groups: G,
    /// Where a `udp/` socket whose endpoint names a NIC is bound ([`IpLinks::binding_interfaces`]).
    pub interface_bind: UdpInterfaceBind,
    /// The length of each datagram link's receive buffer ([`IpLinks::with_rx_capacity`]).
    pub rx_capacity: usize,
    /// Whether the links' owner waits for their input ([`IpLinks::waited_by_owner`]).
    pub owner_waits: bool,
}

/// The longest a dial of [`IpLinks`] made in one call waits for its stream, in microseconds: ten
/// seconds, zenoh's own time to open a link.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
const DIAL_WAIT_US: u64 = 10_000_000;

/// What a stack of [`IpLinks`] states by type alone: the kind its composer holds, the place its
/// links' sockets are held in, and its entropy source.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
type Added<X, P, E> = core::marker::PhantomData<fn() -> (X, P, E)>;

/// [`IpLinks`] whose sockets are held in the place of the sockets they hold ([`IpSockets`]), as
/// a builder that changes those sockets makes them.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
type OwnSockets<U, D, L, G, N, X, E> = IpLinks<U, D, L, G, N, X, IpSockets<U, D, L, N>, E>;

/// What every link of a stack is given besides its socket: the buffers its frames are encoded
/// into, and where the link is placed once made ([`LinkPlace`]). Held by the stack and copied to
/// its listeners, so a link taken off a port is shaped as one dialled.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
struct LinkShape<N: CountKind> {
    /// The outbound slots of a link's own ([`IpLinks::with_tx_buffers`]).
    tx: TxAsk,
    /// The receive buffer of a datagram link: the largest datagram until the stack is told the
    /// largest batch its sessions receive ([`IpLinks::with_rx_capacity`]).
    datagram_rx: usize,
    /// Where every link's buffers are taken ([`SessionLinks::lend_buffers`]): the tables of the
    /// session the links serve when it lent the stack some, where every link claims its buffers
    /// and none allocates; the link's own otherwise, or always where the kind's buffers are the
    /// heap's.
    lent: N::Buffers,
    place: LinkPlace<N>,
    /// Whether a dial reads the address its endpoint writes with wz's reader
    /// ([`SessionLinks::read_dial_addresses`]).
    #[cfg(feature = "dial-address-reader")]
    reads_dial_addresses: bool,
    /// Where a `udp/` socket whose endpoint names a NIC is bound ([`IpLinks::binding_interfaces`]).
    interface_bind: UdpInterfaceBind,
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
            tx: TxAsk::default(),
            datagram_rx: UDP_RX_CAPACITY,
            lent: Default::default(),
            place: LinkPlace::default(),
            #[cfg(feature = "dial-address-reader")]
            reads_dial_addresses: true,
            interface_bind: UdpInterfaceBind::DEFAULT,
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
            tx: self.tx,
            datagram_rx: self.datagram_rx,
            lent: Default::default(),
            place: self.place.counted_by(),
            #[cfg(feature = "dial-address-reader")]
            reads_dial_addresses: self.reads_dial_addresses,
            interface_bind: self.interface_bind,
        }
    }
}

/// Where a link of a stack is placed once made, and whether its owner waits for its input: the
/// part of the stack's shape a link still needs once its buffers are claimed.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(crate) struct LinkPlace<N: CountKind> {
    pub(crate) owner_waits: bool,
    /// Where every link is placed ([`SessionLinks::lend_cells`]): in a cell of the session's
    /// table when it lent the stack one, and none on the heap; on the heap otherwise.
    pub(crate) cells: N::Cells,
    /// The most every link keeps of the interfaces its stack names
    /// ([`SessionLinks::hold_interfaces_to`]).
    #[cfg(feature = "link-interfaces")]
    pub(crate) interfaces: wz_session_core::link::InterfaceBounds,
    /// Whether every stream link reads a handshake message longer than its buffer through
    /// ([`SessionLinks::read_handshakes_through`]).
    #[cfg(feature = "handshake-sieve")]
    pub(crate) reads_through: bool,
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
            cells: Default::default(),
            #[cfg(feature = "link-interfaces")]
            interfaces: wz_session_core::link::InterfaceBounds::BUILD,
            #[cfg(feature = "handshake-sieve")]
            reads_through: true,
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> LinkPlace<N> {
    /// The same place for sessions that count a link's handles as `M` does, with no cell lent yet
    /// ([`LinkShape::counted_by`]).
    pub(crate) fn counted_by<M: CountKind>(self) -> LinkPlace<M> {
        LinkPlace {
            owner_waits: self.owner_waits,
            cells: Default::default(),
            #[cfg(feature = "link-interfaces")]
            interfaces: self.interfaces,
            #[cfg(feature = "handshake-sieve")]
            reads_through: self.reads_through,
        }
    }

    /// The link over `over`, a stream of any type (a plain one, a secure channel) or a datagram
    /// socket, over the buffers `rx` and `tx`, as the stack's one type, written field by field in
    /// `place`, the row's body its holder handed the open: refused
    /// [`LinkOpenError::Unsupported`] when the rows of the build do not name both its ends, so a
    /// session never stands on a link its faces' rows would have to hold on the heap, and waited
    /// on by its owner when the stack says so. The fit is asked before the place, so a link
    /// refused is never made, and what it would have been made of is let go of where it lies.
    /// The socket comes held as the link holds it, so every opener of the stack (a dial, a dial
    /// made later, a port's accept) writes its link by this body. Not kept out of line: where the
    /// dial is the stack's one opener this is the dial's own body, the row written with no call
    /// between; where ports or a dial under way open links too, the compiler weighs whether their
    /// calls share one copy. The socket is held in the place `P` of the stack that opens the link.
    pub(crate) fn link<P: PlacedSockets, X: HeldKind>(
        &self,
        over: Opening<P, N::Flag>,
        rx: RxOf<N>,
        tx: TxOf<N>,
        place: &mut dyn BodyPlace<IpLink<N, P, X>>,
    ) -> Result<(), LinkOpenError> {
        if !over.fits() {
            return Err(LinkOpenError::Unsupported);
        }
        LinkBody::flow_in(place.place()?, |flow| {
            let flow = StreamFlow::opened_in(flow, over, rx, tx);
            if self.owner_waits {
                flow.wait_by_owner();
            }
            #[cfg(feature = "link-interfaces")]
            flow.hold_interfaces_to(self.interfaces);
            #[cfg(feature = "handshake-sieve")]
            flow.read_handshakes_through(self.reads_through);
            flow
        });
        Ok(())
    }
}

/// What the link of a stack's own datagram socket `socket` is opened over: its replies go to
/// `peer` (a dial's end), or to whoever first opens a session when there is none (an acceptor's). In
/// a build that listens on `udp/` the socket is held as the link socket a port's peer's link holds
/// too (`LinkSocket`), so every datagram link is one driver. Only through
/// [`DatagramSocket::kept_by`], so never over a socket type with no value.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn over_own<U, N, P>(
    socket: U,
    peer: Option<SocketAddr>,
) -> Result<Opening<P, N::Flag>, LinkOpenError>
where
    U: DatagramSocket + 'static,
    N: CountKind,
    N::Flag: HoldsDatagram<U, N>,
    P: PlacedSockets,
{
    socket.kept_by(|socket| {
        #[cfg(feature = "udp-listen")]
        let socket = LinkSocket::<U, N::Shared, N::Ports>::Own(socket);
        Opening::datagram(socket, peer)
    })
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind> LinkShape<N> {
    /// The buffers of a link that opens now, its own receive buffer `rx` bytes long: claimed from
    /// the session's tables when it lent some, and [`LinkOpenError::Exhausted`] when they have none
    /// left, so a session whose tables are full opens no link; allocated otherwise.
    fn buffers(&self, rx: usize) -> Result<LinkBuffers<N>, LinkOpenError> {
        self.claim(RxAsk::Own(rx))
    }

    /// The buffers of a datagram link over a socket of `U` that opens now: [`Self::claim`] of
    /// what such a link reads into ([`Self::datagram_rx_ask`]).
    fn datagram_buffers<U: DatagramSocket>(&self) -> Result<LinkBuffers<N>, LinkOpenError> {
        self.claim(self.datagram_rx_ask::<U>())
    }

    /// The link of a dial over `over`, over buffers claimed for it now ([`Self::claim`] of `rx`),
    /// written in `place` ([`LinkPlace::link`]). The one body the dials of a stack write a link by:
    /// a datagram link's as it begins, a stream's once it is made.
    fn link<P: PlacedSockets, X: HeldKind>(
        &self,
        over: Opening<P, N::Flag>,
        rx: RxAsk,
        place: &mut dyn BodyPlace<IpLink<N, P, X>>,
    ) -> Result<(), LinkOpenError> {
        let (rx, tx) = self.claim(rx)?;
        self.place.link::<P, X>(over, rx, tx, place)
    }

    /// What a datagram link over a socket of `U` reads into: a receive buffer of its own of the
    /// stack's datagram receive length, or, over a socket that lends each datagram where it
    /// queued it ([`DatagramSocket::LENT_CAPACITY`], which the link socket of a build that
    /// listens on `udp/` answers as its socket does), none, which the link would not read into,
    /// as the slot profile's stack claims none (`IpStack`).
    fn datagram_rx_ask<U: DatagramSocket>(&self) -> RxAsk {
        match U::LENT_CAPACITY {
            Some(lent) => RxAsk::Lent(lent),
            None => RxAsk::Own(self.datagram_rx),
        }
    }

    /// The receive side `rx` asks for and the outbound storage of one link, from the session's
    /// tables when it lent some. Out of line in a build that listens: a port's accept claims a
    /// link's buffers as a dial does, where a build that only dials has one caller.
    #[cfg_attr(feature = "listen", inline(never))]
    fn claim(&self, rx: RxAsk) -> Result<LinkBuffers<N>, LinkOpenError> {
        match rx {
            RxAsk::Own(bytes) => self.lent.buffers_for(bytes, self.tx),
            RxAsk::Lent(lent) => self.lent.lending_buffers(lent, self.tx),
        }
    }
}

/// What a link opening now reads into ([`LinkShape::claim`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Clone, Copy)]
enum RxAsk {
    /// A receive buffer of its own, this many bytes long.
    Own(usize),
    /// None: its socket lends each datagram, of at most this many bytes, where it queued it.
    Lent(usize),
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, D> IpLinks<U, D>
where
    U: DatagramSocket<Net = ()> + 'static,
    D: StreamDial,
    D::Stream: 'static,
{
    /// Links bound on the node's own address `local` (the unspecified address of a family for
    /// every interface of the host), whose `tcp/` links run over the streams `dial` opens, and
    /// which carry no `tls/` link until [`IpLinks::with_tls`] gives them one. A dial to a peer of
    /// the other family binds the unspecified address of the peer's (`udp_link::dial_bind`).
    pub fn new(local: impl Into<IpAddr>, dial: D) -> Self {
        Self::in_net((), local, dial)
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, D> IpLinks<U, D>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
{
    /// The links [`IpLinks::new`] makes, whose datagram sockets are bound in `net`: the handle
    /// of the one network instance a socket of `U` is made inside.
    pub fn in_net(net: U::Net, local: impl Into<IpAddr>, dial: D) -> Self {
        Self {
            net,
            local: local.into(),
            dial,
            tls: NoDial,
            groups: NoGroups,
            shape: LinkShape::default(),
            #[cfg(feature = "udp-listen")]
            ports: None,
            group_rx: Default::default(),
            datagrams: core::marker::PhantomData,
            added: core::marker::PhantomData,
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U: DatagramSocket, D: StreamDial, L: StreamDial, G, N: CountKind, X, P, E>
    IpLinks<U, D, L, G, N, X, P, E>
{
    /// Whether these links open a link of `proto`: the one statement of what a stack of them
    /// carries, which a dial asks before it claims any buffer (a protocol it does not carry is
    /// [`LinkOpenError::Unsupported`]), and which a C ABI reads for the schemes it reports.
    pub const fn carries(proto: LinkProto) -> bool {
        match proto {
            LinkProto::Udp => <U::Carried as crate::erased_socket::Carry>::IS,
            LinkProto::Tcp => D::CARRIED,
            LinkProto::Tls => L::CARRIED,
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, X, P, E> IpLinks<U, D, L, G, N, X, P, E>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    D::Listener: 'static,
    L: StreamDial,
    L::Stream: 'static,
    L::Listener: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner<GroupLent<N>>,
    G::Transport: GroupSocket<U>,
    X: HeldKind,
    P: PlacedSockets,
{
    /// Make links where they lie, at `at`, set as `making` says, their secure channel moved there
    /// from where `tls` lies: the links [`Self::in_net`] then the builders make, each field written
    /// once where it stays, so the links are never a value on the stack of what makes them, however
    /// long the channel is. A place that does not hold every socket of these links ([`IpSockets`])
    /// does not compile.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, aligned for it and apart from where `tls` lies.
    #[inline(always)]
    pub unsafe fn make_in(
        at: core::ptr::NonNull<Self>,
        making: IpMaking<U, D, G>,
        tls: wz_session_core::placed::ValueWritten<'_, L>,
    ) {
        const {
            assert!(
                ErasedSocket::<P>::fits::<IpSockets<U, D, L, N>>(),
                "the place does not hold every socket of the links"
            );
        }
        let IpMaking {
            net,
            local,
            dial,
            groups,
            interface_bind,
            rx_capacity,
            owner_waits,
        } = making;
        wz_session_core::write_fields!(at.as_ptr(), IpLinks {
            net: net,
            local: local,
            dial: dial,
            groups: groups,
            shape: LinkShape {
                datagram_rx: rx_capacity.clamp(1, DEFAULT_LINK_MTU),
                place: LinkPlace {
                    owner_waits,
                    ..LinkPlace::default()
                },
                interface_bind,
                ..LinkShape::default()
            },
            #[cfg(feature = "udp-listen")]
            ports: None,
            group_rx: Default::default(),
            datagrams: core::marker::PhantomData,
            added: core::marker::PhantomData,
        } in_place {
            // SAFETY: the field's own place, which holds nothing yet; the caller answers that the
            // channel lies apart from it.
            tls => |field| unsafe { tls.move_to(field) },
        });
    }

    /// The same links, for sessions that count the handles on a link as `M` does
    /// ([`SessionLinks`]'s `N`): asked before a session is opened over them, which is when it
    /// lends them its cells. Their sockets are held in the place of the sockets they count so
    /// ([`IpSockets`]), which a composer that states a wider one states after this.
    pub fn counted_by<M: CountKind>(self) -> OwnSockets<U, D, L, G, M, X, E> {
        #[cfg(feature = "udp-listen")]
        debug_assert!(
            self.ports.is_none(),
            "a port's memory is given after the links are made"
        );
        debug_assert!(
            !self.group_rx.lends(),
            "the groups' buffers are lent after the links are made"
        );
        IpLinks {
            net: self.net,
            local: self.local,
            dial: self.dial,
            tls: self.tls,
            groups: self.groups,
            shape: self.shape.counted_by(),
            #[cfg(feature = "udp-listen")]
            ports: None,
            group_rx: Default::default(),
            datagrams: self.datagrams,
            added: core::marker::PhantomData,
        }
    }

    /// The same links, whose `tls/` links run over the secure channels `tls` opens, held in the
    /// place of the sockets they then hold ([`IpSockets`]), which a composer that states a wider
    /// one states after this.
    pub fn with_tls<S: StreamDial>(self, tls: S) -> OwnSockets<U, D, S, G, N, X, E> {
        IpLinks {
            net: self.net,
            local: self.local,
            dial: self.dial,
            tls,
            groups: self.groups,
            shape: self.shape,
            #[cfg(feature = "udp-listen")]
            ports: self.ports,
            group_rx: self.group_rx,
            datagrams: self.datagrams,
            added: core::marker::PhantomData,
        }
    }

    /// The same links, which join the multicast groups `groups` joins
    /// ([`SessionLinks::open_group`]).
    pub fn with_groups<J: GroupJoiner<GroupLent<N>>>(
        self,
        groups: J,
    ) -> IpLinks<U, D, L, J, N, X, P, E> {
        IpLinks {
            net: self.net,
            local: self.local,
            dial: self.dial,
            tls: self.tls,
            groups,
            shape: self.shape,
            #[cfg(feature = "udp-listen")]
            ports: self.ports,
            group_rx: self.group_rx,
            datagrams: self.datagrams,
            added: self.added,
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

    /// The same links beside the one kind of link `Y` the build's composer holds, held as their
    /// one type's [`LinkBody::Added`] ([`crate::session_drive::HoldsLink`]) and sent through as
    /// every link of the stack is; [`crate::ip_link::NoLink`], the kind links are made with,
    /// where it holds none. A wrapping stack's link (`ws/`, `unixpipe/`, `serial/`) is the
    /// type's stream variant ([`PlacesStream`]).
    #[must_use]
    pub fn closed<Y: HeldKind>(self) -> IpLinks<U, D, L, G, N, Y, P, E> {
        IpLinks {
            net: self.net,
            local: self.local,
            dial: self.dial,
            tls: self.tls,
            groups: self.groups,
            shape: self.shape,
            #[cfg(feature = "udp-listen")]
            ports: self.ports,
            group_rx: self.group_rx,
            datagrams: self.datagrams,
            added: core::marker::PhantomData,
        }
    }

    /// The same links, whose sockets are held in the place `Q` the composer of these links states
    /// for all the sockets it composes: theirs, the streams of a stack that wraps them, and the
    /// sockets of links beside them that share their body ([`crate::erased_socket`]). A place that
    /// does not hold every socket of these links ([`IpSockets`]) does not compile.
    #[must_use]
    pub fn placed_in<Q: PlacedSockets>(self) -> IpLinks<U, D, L, G, N, X, Q, E> {
        const {
            assert!(
                ErasedSocket::<Q>::fits::<IpSockets<U, D, L, N>>(),
                "the place does not hold every socket of the links"
            );
        }
        IpLinks {
            net: self.net,
            local: self.local,
            dial: self.dial,
            tls: self.tls,
            groups: self.groups,
            shape: self.shape,
            #[cfg(feature = "udp-listen")]
            ports: self.ports,
            group_rx: self.group_rx,
            datagrams: self.datagrams,
            added: core::marker::PhantomData,
        }
    }

    /// The same links, whose sessions draw from a source of `F` ([`LinksEntropy`]): the source
    /// of the platform the links run on, which the engine over them sizes the source's place by
    /// and is handed a value of when it opens a session.
    #[must_use]
    pub fn drawing<F: EntropyHolding + Send + 'static>(self) -> IpLinks<U, D, L, G, N, X, P, F> {
        IpLinks {
            net: self.net,
            local: self.local,
            dial: self.dial,
            tls: self.tls,
            groups: self.groups,
            shape: self.shape,
            #[cfg(feature = "udp-listen")]
            ports: self.ports,
            group_rx: self.group_rx,
            datagrams: self.datagrams,
            added: core::marker::PhantomData,
        }
    }

    /// Links that lend the session `slots` buffers of `bytes` each to encode its frames into, as
    /// a datagram stack's do: `bytes` is the batch the sessions negotiate, and a link holds at
    /// least the slots its session needs whatever `slots` says (`TxRegion::for_link`).
    #[must_use]
    pub fn with_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx = TxAsk::for_link(slots, bytes);
        self
    }

    /// Links that lend the session `slots` buffers of `bytes` each and no more, at least one,
    /// though they be fewer than the session needs of its link (`TxAsk::exactly`): a frame the
    /// session asks a slot for while it holds every one is refused and counted, never staged
    /// anywhere else. What a stack over sockets that copy each datagram out as it is sent states,
    /// as zenoh-pico's session encodes into its one write buffer and its socket copies that out.
    /// Links whose session lent them its tables claim the tables' buffers whatever this says.
    #[must_use]
    pub fn with_exact_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx = TxAsk::exactly(slots, bytes);
        self
    }

    /// Links whose datagram links receive into buffers of `bytes` each, in place of the largest
    /// datagram: the batch the sessions advertise, which no peer's batch exceeds once the two
    /// have negotiated, as zenoh-pico's UDP link reads into a buffer of its own batch size. A node
    /// with a small heap pays its batch a link and not 64 KiB. The figure is taken between one byte
    /// and the largest batch ([`DEFAULT_LINK_MTU`]), which a preset may state past the zenoh
    /// preset's MTU ([`UDP_RX_CAPACITY`]) as zenoh-pico's batch of 65,535 bytes does; a stream link
    /// keeps the largest batch with its length, which its framing needs before the batch is known.
    #[must_use]
    pub fn with_rx_capacity(mut self, bytes: usize) -> Self {
        self.shape.datagram_rx = bytes.clamp(1, DEFAULT_LINK_MTU);
        self
    }

    /// Links whose `udp/` sockets are bound as `binding` says where their endpoint names a NIC,
    /// the session's `udp-interface-bind` ([`dial_socket`], [`crate::udp_link::listen_socket`]);
    /// the build's default until told.
    #[must_use]
    pub fn binding_interfaces(mut self, binding: UdpInterfaceBind) -> Self {
        self.shape.interface_bind = binding;
        self
    }

    /// The receive buffer each datagram link of these links opens with.
    pub fn datagram_rx_capacity(&self) -> usize {
        self.shape.datagram_rx
    }

    /// The link of a dial to `to`, written in `place`. A stack that cannot make a socket, or
    /// whose session's tables have no buffers left, is [`LinkOpenError::Exhausted`]; a connection
    /// the other end does not take is [`LinkOpenError::Refused`]; a protocol the links do not
    /// carry (a `tls/` dial on links given no secure channel) is [`LinkOpenError::Unsupported`],
    /// before any socket is opened. A stream is dialled as an address of `peer`
    /// (`StreamDial::dial_for`), and the call waits until it is made or refused, or gives it up after
    /// `DIAL_WAIT_US`: a session's own dials are begun ([`SessionLinks::begin_initiator_for`]) and
    /// asked.
    pub fn dial(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        place: &mut dyn BodyPlace<IpLink<N, P, X>>,
    ) -> Result<(), LinkOpenError> {
        let mut dial = None;
        begin_in_place(&mut dial, |room| self.begin_by(to, peer, room, place))?;
        let Some(mut dial) = dial else {
            return Ok(());
        };
        let mut left_us = DIAL_WAIT_US;
        loop {
            if let Some(answer) = dial.poll_in(place) {
                return answer;
            }
            if left_us == 0 {
                return Err(LinkOpenError::Refused);
            }
            left_us = left_us.saturating_sub(dial.wait_opening(left_us).max(1));
        }
    }

    /// Begin a dial of `to` as one address of `peer`: for a stream, the dial that is asked for its
    /// link (`PendingStream`), its connection waited for by whoever holds it; for a datagram link,
    /// which has no connection to wait for, the link made in `place`. The one body every dial of
    /// these links begins by: a protocol the links do not carry is refused before any socket is
    /// opened, and the buffers are claimed once the link is made (`LinkShape::link`), its socket let
    /// go of when there are none. Out of line: every address a dial begins at, the one an endpoint's text names and each of a
    /// host's (`crate::dial`), calls it.
    #[inline(never)]
    fn begin_by(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        keep: impl KeepDial<<Self as SessionLinks<N>>::Dial>,
        place: &mut dyn BodyPlace<IpLink<N, P, X>>,
    ) -> Result<(), LinkOpenError> {
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        if !Self::carries(ip.proto) {
            return Err(LinkOpenError::Unsupported);
        }
        // The socket first and the buffers after it, as zenoh-pico opens its link before it makes the
        // transport's buffers (`vendor/zenoh-pico/src/transport/manager.c` @
        // `ret = _z_open_link(zl, locator, session_cfg);`), so a refused dial has none to give back.
        let dialling = match ip.proto {
            LinkProto::Udp => {
                // Port 0 has the stack choose a free one, one per initiator session.
                let socket = dial_socket::<U>(
                    &self.net,
                    self.local,
                    ip.at,
                    peer.endpoint(),
                    self.shape.interface_bind,
                )?;
                let over = over_own::<U, N, P>(socket, Some(ip.at))?;
                let ask = self.shape.datagram_rx_ask::<U>();
                return self.shape.link::<P, X>(over, ask, place);
            }
            LinkProto::Tcp => Dialing::Tcp(PendingStream(Some(self.dial.dial_for(ip.at, peer)?))),
            LinkProto::Tls => Dialing::Tls(PendingStream(Some(self.tls.dial_for(ip.at, peer)?))),
        };
        keep.keep(LinkDial {
            dialling,
            shape: self.shape,
        });
        Ok(())
    }
}

/// The source the sessions over these links draw from, the one [`IpLinks::drawing`] named.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U: DatagramSocket, D, L, G, N: CountKind, X, P, E> LinksEntropy
    for IpLinks<U, D, L, G, N, X, P, E>
where
    E: EntropyHolding + Send + 'static,
{
    type Source = E;
}

/// Whether a stack of datagram sockets `U`, plain streams `D` and secure channels `L` opens a
/// link to an IPv6 end: one protocol it carries does. What `Bind::IPV6` and `SessionLinks::IPV6`
/// answer for it.
#[cfg(any(feature = "session-slot", feature = "alloc"))]
pub(crate) const fn opens_ipv6<U: DatagramSocket, D: StreamDial, L: StreamDial>() -> bool {
    (<U::Carried as crate::erased_socket::Carry>::IS && U::IPV6)
        || (D::CARRIED && D::IPV6)
        || (L::CARRIED && L::IPV6)
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, X, P, E> SessionLinks<N> for IpLinks<U, D, L, G, N, X, P, E>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    D::Listener: 'static,
    L: StreamDial,
    L::Stream: 'static,
    L::Listener: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner<GroupLent<N>>,
    G::Transport: GroupSocket<U>,
    X: HeldKind,
    P: PlacedSockets,
{
    type Body = IpLink<N, P, X>;

    type Pump = IpPump<N, P, X>;

    type Dial = LinkDial<D::Stream, L::Stream, N>;

    // The transport of the host's joiner the links were given, held by the group's session as
    // its own type.
    type Group = G::Transport;

    #[cfg(feature = "udp-listen")]
    type Listener = LinkPort<U, D::Listener, L::Listener, P, N, X>;

    // Links that listen on no `udp/` port listen on streams alone.
    #[cfg(not(feature = "udp-listen"))]
    type Listener = StreamPort<D::Listener, L::Listener, P, N, X>;

    const IPV6: bool = opens_ipv6::<U, D, L>();

    // A stack that carries no datagram socket opens no datagram link to hold a sender on.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = !<U::Carried as crate::erased_socket::Carry>::IS || U::HOLDS;

    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = G::HOLDS;

    // A stream is opened by the plain dial or the secure one; a stack that names neither
    // (`NoDial`) opens datagram links alone.
    const STREAMS: bool = D::CARRIED || L::CARRIED;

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

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        let (rx, tx) = self.shape.datagram_buffers::<U>()?;
        // The peer is whoever opens a session first; the driver is bound by its InitSyn.
        let socket =
            U::bind(&self.net, SocketAddr::new(self.local, port)).map_err(bind_refused::<U>)?;
        self.shape
            .place
            .link::<P, X>(over_own::<U, N, P>(socket, None)?, rx, tx, place)
    }

    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        self.dial(to, DialPeer::NONE, place)
    }

    /// The cells the session lent these links, which their ports take theirs of too.
    fn link_cells(&self) -> N::Cells {
        self.shape.place.cells
    }

    /// Every link these links open from now on, dialled or taken off a port that is listened on
    /// after this, takes its buffers through `tables`.
    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.shape.lent = tables;
    }

    /// The cell every link of these takes: one link of the stack's one type, whose variant is a
    /// datagram link, a link of a `udp/` port's peer, a plain stream's or a secure channel's. The
    /// kind its composer holds is a variant of the type too, though none of its links is made in a
    /// cell a session lent (`crate::session_drive::HoldsLink`).
    #[cfg(not(all(feature = "udp-listen", not(feature = "session-slot"))))]
    const LINK_CELL_BYTES: usize = CellRc::<IpLink<N, P, X>>::cell_bytes();

    /// As above, and a `udp/` port too, which takes a cell of the links' table as a link does
    /// (`Self::open_listener_for`).
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    const LINK_CELL_BYTES: usize = crate::link_cells::larger_cell(
        CellRc::<IpLink<N, P, X>>::cell_bytes(),
        CellRc::<UdpPort<U, N::Shared, N::Ports>, N::Shared>::cell_bytes_of(),
    );

    // Each link is written whole in its holder's place (`PlacesStream::place`): only a `udp/`
    // port claims a cell of the table.
    const LINKS_TAKE_CELLS: bool = false;

    /// Every link these links open from now on, dialled or taken off a port that is listened on
    /// after this, is placed through `cells`.
    fn lend_cells(&mut self, cells: N::Cells) {
        self.shape.place.cells = cells;
    }

    /// Every stream link these links make from now on, dialled or taken off a port that is
    /// listened on after this, reads a handshake message longer than its buffer through, or ends
    /// on it, as `through` says.
    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        self.shape.place.reads_through = through;
    }

    /// Every link these links make from now on, dialled or taken off a port, keeps no more of
    /// the interfaces its stack names than `bounds` hold.
    #[cfg(feature = "link-interfaces")]
    fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        self.shape.place.interfaces = bounds;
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

    /// A stream dial is left under way, by the one body of every dial of these links
    /// (`IpLinks::begin_by`): a step that dials waits for no connection, whatever its host answers.
    /// zenoh-pico's own waits for its connect in the step that dials again
    /// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
    /// `(connect(sock->_fd, it->ai_addr, it->ai_addrlen) < 0)`); a step here is told how long it may
    /// wait.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        self.begin_by(to, peer, keep, place)
    }

    /// A dial of `to` that no endpoint names: the one body of [`Self::begin_initiator_for`], with
    /// no peer for a secure channel to check but the address.
    fn begin_initiator_in(
        &self,
        to: Locator,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        self.begin_initiator_for(to, DialPeer::NONE, keep, place)
    }

    /// [`Self::open_listener_for`] of a port no endpoint's text names.
    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        self.open_listener_for(at, "")
    }

    /// A `tcp/` listener over the stack's stream dial, a `tls/` one over its secure channel's
    /// (the channel's own listening half, which completes each handshake before the link sees the
    /// connection), each handed `endpoint` (`StreamDial::listen_for`), or, with `udp-listen`, a
    /// `udp/` one over one datagram socket, whose peers are told apart by the address each
    /// datagram came from (`UdpPort`).
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
    ) -> Result<Self::Listener, LinkOpenError> {
        let Some(ip) = at.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        let listener = match ip.proto {
            #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
            LinkProto::Udp if <U::Carried as crate::erased_socket::Carry>::IS => {
                // A port's memory is what its session gave the links' ports: links given none have
                // no port, and a port its book has no memory for (a lent table with no slot free
                // to read into, a heap with no room for its read buffer) is not opened. Its cell
                // is one of the links' (`LinkPlace::cells`), whose table the session sized for its
                // ports as well, so a port listened on again after the open takes nothing of the
                // heap; one with no cell free is not opened, as a stack with no port left opens
                // none. Both are asked before the socket is bound, so a refused port binds nothing.
                return self
                    .datagram_port(|| {
                        listen_socket::<U>(&self.net, ip.at, endpoint, self.shape.interface_bind)
                    })
                    .map(LinkPort::Datagram);
            }
            LinkProto::Tcp if D::CARRIED => {
                PortListener::Tcp(self.dial.listen_for(ip.at, endpoint)?)
            }
            LinkProto::Tls if L::CARRIED => {
                PortListener::Tls(self.tls.listen_for(ip.at, endpoint)?)
            }
            _ => return Err(LinkOpenError::Unsupported),
        };
        let port = StreamPort {
            listener,
            shape: self.shape,
            added: core::marker::PhantomData,
        };
        #[cfg(feature = "udp-listen")]
        let port = LinkPort::Stream(port);
        Ok(port)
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
        options: GroupOptions,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<crate::group_transport::GroupHalves<G::Transport>, LinkOpenError> {
        let rx = self.group_rx.buffer()?;
        self.groups.join(group, options, rx, joined)
    }

    /// The group's send socket as a dial's is held, so a group's link is the `udp/` link every
    /// other face's is. It claims no receive buffer: the group's datagrams arrive on the joined
    /// socket.
    fn group_link_in(
        &self,
        sender: G::Transport,
        holds: bool,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        sender.open_link(
            holds,
            GroupLinkIn {
                shape: &self.shape,
                groups: &self.group_rx,
                holds,
                place,
            },
        )
    }

    fn tells_groups_apart(&self) -> bool {
        self.groups.tells_groups_apart()
    }
}

/// A group's link as a stack of these links writes it in `place`, over whichever socket the group's
/// datagrams leave by.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
struct GroupLinkIn<'a, N: CountKind, P: PlacedSockets, X: HeldKind> {
    shape: &'a LinkShape<N>,
    groups: &'a N::Groups,
    holds: bool,
    place: &'a mut dyn BodyPlace<IpLink<N, P, X>>,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: CountKind, P: PlacedSockets, X: HeldKind> GroupLinkIn<'_, N, P, X> {
    fn over(self, opening: Opening<P, N::Flag>) -> Result<(), LinkOpenError> {
        self.shape.place.link::<P, X>(
            opening.of_group(self.holds),
            RxRegion::absent(),
            self.shape.lent.group_ring(self.groups)?,
            self.place,
        )
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, N: CountKind, P: PlacedSockets, X: HeldKind> OverGroup<U> for GroupLinkIn<'_, N, P, X>
where
    U: DatagramSocket + 'static,
    N::Flag: HoldsDatagram<U, N>,
{
    fn stack(self, socket: U, group: SocketAddr) -> Result<(), LinkOpenError> {
        self.over(over_own::<U, N, P>(socket, Some(group))?)
    }

    fn other<S: DatagramSocket + Send + Sync + 'static>(
        self,
        socket: S,
        group: SocketAddr,
    ) -> Result<(), LinkOpenError> {
        self.over(Opening::shared_datagram(socket, Some(group))?)
    }
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, X, P, E> IpLinks<U, D, L, G, N, X, P, E>
where
    U: DatagramSocket,
    D: StreamDial,
    L: StreamDial,
    X: HeldKind,
    P: PlacedSockets,
{
    /// The port over the socket `bind` binds, whose peers are told apart by the address each
    /// datagram came from (`UdpPort`): a `udp/` port's socket, or a socket of a stack wrapping
    /// these whose datagrams cross a layer of its own (a `dtls/` port's).
    ///
    /// A port's memory is what its session gave the links' ports: links given none have no port,
    /// and a port its book has no memory for (a lent table with no slot free to read into, a heap
    /// with no room for its read buffer) is not opened. Its cell is one of the links'
    /// (`LinkPlace::cells`), whose table the session sized for its ports as well, so a port
    /// listened on again after the open takes nothing of the heap; one with no cell free is not
    /// opened, as a stack with no port left opens none. Both are asked before the socket is bound,
    /// so a refused port binds nothing.
    fn datagram_port<Q>(
        &self,
        bind: impl FnOnce() -> Result<Q, LinkOpenError>,
    ) -> Result<DatagramPort<Q, P, N, X>, LinkOpenError>
    where
        Q: DatagramSocket + 'static,
    {
        let book = self.ports.as_ref().ok_or(LinkOpenError::Exhausted)?;
        let cell = CellRc::<UdpPort<Q, N::Shared, N::Ports>, N::Shared>::try_claim_of(
            &self.shape.place.cells,
        )?;
        let socket = bind()?;
        let port = UdpPort::in_book(socket, book).ok_or(LinkOpenError::Exhausted)?;
        Ok(DatagramPort {
            port: cell
                .made(|place| place.write(port))
                .ok_or(LinkOpenError::Exhausted)?,
            shape: self.shape,
            added: core::marker::PhantomData,
        })
    }
}

/// A stack places a wrapping stack's stream link as its body's stream variant, in a cell of its
/// own one type, handed on as it hands every link of it: no table between a read and the link.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<U, D, L, G, N: CountKind, X, P, E> PlacesStream<N> for IpLinks<U, D, L, G, N, X, P, E>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    D::Listener: 'static,
    L: StreamDial,
    L::Stream: 'static,
    L::Listener: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner<GroupLent<N>>,
    G::Transport: GroupSocket<U>,
    X: HeldKind,
    P: PlacedSockets,
{
    type Place = P;

    fn place(
        place: &mut dyn BodyPlace<IpLink<N, P, X>>,
        _: &N::Cells,
        fits: bool,
        make: impl FnOnce(
            &mut core::mem::MaybeUninit<StreamFlow<P, N::Flag>>,
        ) -> &mut StreamFlow<P, N::Flag>,
    ) -> Result<(), LinkOpenError> {
        if !fits {
            return Err(LinkOpenError::Unsupported);
        }
        LinkBody::flow_in(place.place()?, make);
        Ok(())
    }
}

/// A stack listens on a port over a wrapping stack's datagram socket (a `dtls/` port's) as on its
/// own `udp/` port ([`DatagramPort`]), the peers its socket hands up told apart as a `udp/`
/// port's are.
#[cfg(all(
    feature = "dtls",
    feature = "udp-listen",
    not(feature = "session-slot")
))]
impl<U, D, L, G, N: CountKind, X, P, E> crate::ip_link::ListensOver<N>
    for IpLinks<U, D, L, G, N, X, P, E>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    D::Listener: 'static,
    L: StreamDial,
    L::Stream: 'static,
    L::Listener: 'static,
    <N as CountKind>::Flag: HoldsSocket<D::Stream> + HoldsSocket<L::Stream> + HoldsDatagram<U, N>,
    G: GroupJoiner<GroupLent<N>>,
    G::Transport: GroupSocket<U>,
    X: HeldKind,
    P: PlacedSockets,
{
    type PortOver<Q: DatagramSocket + 'static>
        = DatagramPort<Q, P, N, X>
    where
        N::Flag: HoldsDatagram<Q, N>;

    fn port_over<Q>(
        &self,
        bind: impl FnOnce() -> Result<Q, LinkOpenError>,
    ) -> Result<Self::PortOver<Q>, LinkOpenError>
    where
        Q: DatagramSocket + 'static,
        N::Flag: HoldsDatagram<Q, N>,
    {
        self.datagram_port(bind)
    }
}

/// A dial of [`IpLinks`] left under way ([`SessionLinks::begin_initiator_in`]): a `tcp/` (`S`)
/// or `tls/` (`T`) stream still being made, whose link is one of the stack's links of the
/// stack's one type, with the shape that link is given once the stream says it is made: its buffers
/// are claimed then, so a dial nothing answers holds none. The stream is held as its own type until
/// then, and only then as its link holds it (`Opening::stream`), so the wait for it asks the
/// stream itself.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct LinkDial<S, T, N: CountKind = OneTask>
where
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
{
    dialling: Dialing<S, T>,
    shape: LinkShape<N>,
}

/// Where a [`LinkDial`] stands: a stream of either protocol being made.
// A dial is held by value in its face's row of the dials, a place the session reserved, so a
// secure channel being made is not boxed to bring a plain stream's variant to its size: that would
// be an allocation for each dial.
#[allow(clippy::large_enum_variant)]
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
enum Dialing<S, T>
where
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
{
    Tcp(PendingStream<S>),
    Tls(PendingStream<T>),
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<S, T, N: CountKind> LinkDial<S, T, N>
where
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
{
    /// Wait in the call, up to `timeout_us` microseconds, for what the stream being made waits for,
    /// for a caller that holds the dial in the call that began it (`IpLinks::dial`): how many were
    /// spent.
    fn wait_opening(&self, timeout_us: u64) -> u64 {
        match &self.dialling {
            Dialing::Tcp(stream) => stream.wait_opening(timeout_us),
            Dialing::Tls(channel) => channel.wait_opening(timeout_us),
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<S, T, P, N: CountKind, X> PendingDial<IpLink<N, P, X>, N> for LinkDial<S, T, N>
where
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    N::Flag: HoldsSocket<S> + HoldsSocket<T>,
    P: PlacedSockets,
    X: HeldKind,
{
    // Out of line: a dial is asked as it is begun and at each later look, by this one body.
    #[inline(never)]
    fn poll_in(
        &mut self,
        place: &mut dyn BodyPlace<IpLink<N, P, X>>,
    ) -> Option<Result<(), LinkOpenError>> {
        let made = match &mut self.dialling {
            Dialing::Tcp(stream) => stream.made::<P, N>()?,
            Dialing::Tls(channel) => channel.made::<P, N>()?,
        };
        Some(made.and_then(|over| {
            let ask = RxAsk::Own(STREAM_RX_CAPACITY);
            self.shape.link::<P, X>(over, ask, place)
        }))
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.place.cells
    }

    fn answer_wait(&self) -> Option<LinkWait> {
        match &self.dialling {
            Dialing::Tcp(stream) => stream.0.as_ref()?.opening_wait(),
            Dialing::Tls(channel) => channel.0.as_ref()?.opening_wait(),
        }
    }

    const NAMES_ANSWER: bool = S::NAMES_OPENING || T::NAMES_OPENING;
}

/// A stream `S` being made: a `tcp/` connection, or a `tls/` channel's connection and
/// handshake. `None` once it has answered.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
struct PendingStream<S: StreamSocket + 'static>(Option<S>);

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<S: StreamSocket + 'static> PendingStream<S> {
    /// The stream once it is made, held as its link holds it, in the place `P`; the refusal, once
    /// the other end or the stack refused it, for the stream's own reason
    /// ([`StreamSocket::open_refused`]); `None` while it is still being made, and after it has
    /// answered.
    #[allow(clippy::type_complexity)]
    fn made<P: PlacedSockets, N: CountKind>(
        &mut self,
    ) -> Option<Result<Opening<P, N::Flag>, LinkOpenError>>
    where
        N::Flag: HoldsSocket<S>,
    {
        match self.0.as_mut()?.connected() {
            Ok(false) => None,
            Err(why) => {
                self.0 = None;
                Some(Err(S::open_refused(why)))
            }
            Ok(true) => Some(Opening::stream(self.0.take()?)),
        }
    }

    /// [`StreamSocket::wait_opening`] of the stream; none once it has answered.
    fn wait_opening(&self, timeout_us: u64) -> u64 {
        self.0
            .as_ref()
            .map_or(0, |stream| stream.wait_opening(timeout_us))
    }
}

/// The accepting end of the `udp/` port a stack listens on: the one socket every peer that opens
/// a session sends to ([`UdpPort`]), which yields a link for each source whose `InitSyn` it takes,
/// shaped as the stack's links are and run as an acceptor's. The link's socket is the peer's share
/// of the port, so the session reads that peer's datagrams alone and its replies leave by the port
/// the peer sent to. Each link's buffers are claimed as a dialled link's are, from the session's
/// tables when it lent the stack some; the port reads and holds the datagrams it sorts for each
/// peer in what its session gave the stack's ports ([`SessionLinks::lend_ports`]).
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub struct DatagramPort<U: DatagramSocket, P, N: CountKind, X> {
    /// The port, shared by the listener and every peer's link, which may be held by faces on
    /// several threads: counted as what the links share is.
    port: CellRc<UdpPort<U, N::Shared, N::Ports>, N::Shared>,
    shape: LinkShape<N>,
    /// The kind the links' composer holds, and the place their sockets are held in.
    added: core::marker::PhantomData<fn() -> (X, P)>,
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<U, P, N: CountKind, X> LinkListener<IpLink<N, P, X>, N> for DatagramPort<U, P, N, X>
where
    U: DatagramSocket + 'static,
    N::Flag: HoldsDatagram<U, N>,
    P: PlacedSockets,
    X: HeldKind,
{
    fn local(&self) -> Locator {
        let at = self.port.local();
        // A port whose socket's datagrams cross a layer of its own is named by that layer's kind.
        #[cfg(feature = "dtls")]
        if U::LINK.kind == wz_session_core::link::LinkKind::Dtls {
            return Locator::dtls(at);
        }
        Locator::udp(at)
    }

    /// A socket that failed to read is looked at again on the next call, as a stack with no
    /// buffer for a connection is: UDP has no connection to lose, and a datagram the next read
    /// takes is sorted as any other.
    fn accept_in(&self, place: &mut dyn BodyPlace<IpLink<N, P, X>>) -> Taken {
        let share = match UdpPort::take_fresh(&self.port) {
            Ok(Some(share)) => share,
            Ok(None) => return Taken::Nothing,
            Err(_) => return Taken::NoRoom,
        };
        // The port told this source apart from the others, so the link's remote end is known from
        // the start, as a dialled link's is; the session over it still runs as the acceptor.
        let peer = share.peer();
        // Held as the stack's own socket is (`over_own`), so every datagram link is one driver.
        let share = LinkSocket::<U, N::Shared, N::Ports>::Port(share);
        // As a stream port's: the source is off the port before the buffers are claimed, so one
        // the session's tables have none left for is let go of, not left waiting.
        let (rx, tx) = match self.shape.datagram_buffers::<U>() {
            Ok(buffers) => buffers,
            Err(refused) => return Taken::of(refused),
        };
        Taken::written(
            Opening::datagram(share, Some(peer))
                .and_then(|opening| self.shape.place.link::<P, X>(opening, rx, tx, place)),
        )
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.place.cells
    }

    // A source a read took off the socket first waits in the book, where no wait on the socket
    // finds it: the port names no wait until a take finds none, and is looked at again as a port
    // that names none is (`LinkSupervisor::put_session_waits`), not waited on for a datagram gone.
    fn input_wait(&self) -> Option<WaitOn> {
        if self.port.holds_fresh() {
            None
        } else {
            self.port.input_wait()
        }
    }

    fn links_wait(&self) -> Option<WaitOn> {
        self.port.input_wait()
    }

    // A source a wait on the socket finds is taken once the wait found it; one in the book is
    // asked for at every step until a take finds none. An accept that took a source is followed
    // by another while the wait's find stands, so a source past it is taken as well, and no
    // accept of a udp port leaves work of its own under way
    // (`LinkListener::accept_may_start_work`). A socket whose own timer is due now is asked at
    // the next step as well: no input on the socket wakes its owner for that work, which the
    // accept's read of the socket runs.
    fn asked_when_ready(&self) -> bool {
        #[cfg(feature = "dtls")]
        if self.port.step_due_ms() == Some(0) {
            return false;
        }
        !self.port.holds_fresh()
    }

    // The timer of the socket's own layer (a DTLS port's handshakes under way) bounds the owner's
    // wait on the port.
    #[cfg(feature = "dtls")]
    fn step_due_ms(&self) -> Option<u64> {
        self.port.step_due_ms()
    }
}

/// The opening over the connection `listener` took, written where the stack's accept writes it,
/// or what the accept came to when it took none.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[inline(always)]
fn stream_opening<L, P, C>(listener: &L) -> Result<Opening<P, C>, Taken>
where
    L: StreamListen,
    L::Stream: 'static,
    P: PlacedSockets,
    C: HoldsSocket<L::Stream>,
{
    let mut stream = None;
    let taken = listener.accept(&mut stream);
    match stream {
        Some(stream) => Opening::stream(stream).map_err(Taken::of),
        None => Err(taken),
    }
}

/// The listener a stream port takes its connections from, as its locator named it: the stack's
/// plain stream's (`tcp/`) or its secure channel's (`tls/`), each the one its dial handed back
/// ([`StreamDial::listen`]). Held by value, in the row the session keeps the port in, so a port
/// listened on after the open takes nothing of the heap.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
enum PortListener<S, T> {
    /// A `tcp/` port's, the listener of the stack's plain streams.
    Tcp(S),
    /// A `tls/` port's, the listener of its secure channels, whose accept completes each
    /// handshake.
    Tls(T),
}

/// The accepting end of a `tcp/` or `tls/` port a stack listens on: the connections its listener
/// yields (a plain stream's, or a secure channel's once its handshake is complete, so the link
/// above runs the session's own handshake over a stream whose peer the channel accepted) are the
/// same link a dial opens, shaped as the stack's links are, so a session opened over one is run as
/// one over a dialled link, and the acceptor's role is the handshake's alone.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct StreamPort<S, T, P, N: CountKind, X> {
    listener: PortListener<S, T>,
    shape: LinkShape<N>,
    /// The kind the links' composer holds, and the place their sockets are held in.
    added: core::marker::PhantomData<fn() -> (X, P)>,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<S, T, P, N, X> LinkListener<IpLink<N, P, X>, N> for StreamPort<S, T, P, N, X>
where
    S: StreamListen,
    S::Stream: 'static,
    T: StreamListen,
    T::Stream: 'static,
    N: CountKind,
    N::Flag: HoldsSocket<S::Stream> + HoldsSocket<T::Stream>,
    P: PlacedSockets,
    X: HeldKind,
{
    fn local(&self) -> Locator {
        match &self.listener {
            PortListener::Tcp(listener) => Locator::ip(LinkProto::Tcp, listener.local()),
            PortListener::Tls(listener) => Locator::ip(LinkProto::Tls, listener.local()),
        }
    }

    fn accept_in(&self, place: &mut dyn BodyPlace<IpLink<N, P, X>>) -> Taken {
        let over = match &self.listener {
            PortListener::Tcp(listener) => stream_opening(listener),
            PortListener::Tls(listener) => stream_opening(listener),
        };
        let over = match over {
            Ok(over) => over,
            Err(taken) => return taken,
        };
        // The connection is off the port before the buffers are claimed, so one the session's
        // tables have none left for is closed, not left queued, as `IpAcceptor` closes it.
        let (rx, tx) = match self.shape.buffers(STREAM_RX_CAPACITY) {
            Ok(buffers) => buffers,
            Err(refused) => return Taken::of(refused),
        };
        Taken::written(self.shape.place.link::<P, X>(over, rx, tx, place))
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.place.cells
    }

    fn input_wait(&self) -> Option<WaitOn> {
        match &self.listener {
            PortListener::Tcp(listener) => listener.input_wait(),
            PortListener::Tls(listener) => listener.input_wait(),
        }
    }

    // A plain stream's connection is the listener's queue's alone, which its wait reports; a
    // secure channel's accept runs the handshake's steps of its own, so it is asked at every step
    // while one is under way.
    fn asked_when_ready(&self) -> bool {
        match &self.listener {
            PortListener::Tcp(_) => true,
            #[cfg(feature = "secure-stream")]
            PortListener::Tls(listener) => listener.asked_when_ready(),
            // A build that links no secure channel cannot tell a handshake under way.
            #[cfg(not(feature = "secure-stream"))]
            PortListener::Tls(_) => false,
        }
    }

    // A secure channel's accept begins handshakes of its own; a plain stream's takes the queued
    // connection and leaves nothing under way. A build that links no secure channel has a
    // handshake under way on no port, whose answer no accept changes.
    #[cfg(feature = "secure-stream")]
    fn accept_may_start_work(&self) -> bool {
        matches!(self.listener, PortListener::Tls(_))
    }

    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        match &self.listener {
            PortListener::Tcp(_) => false,
            PortListener::Tls(listener) => listener.waits_for_room(),
        }
    }

    #[cfg(feature = "secure-stream")]
    fn wake_on_progress(&self, waker: &core::task::Waker) {
        if let PortListener::Tls(listener) = &self.listener {
            listener.wake_on_progress(waker);
        }
    }
}

/// A port of [`IpLinks`] that listen on `udp/` ([`SessionLinks::open_listener`]): a datagram port
/// or a stream one, as its locator named. One type for both, so the listening face holds it by
/// value and each call is the variant's own, with no table between.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
pub enum LinkPort<U: DatagramSocket, S, T, P, N: CountKind, X> {
    /// A `udp/` port, whose peers are told apart by the address each datagram came from.
    Datagram(DatagramPort<U, P, N, X>),
    /// A `tcp/` or `tls/` port.
    Stream(StreamPort<S, T, P, N, X>),
}

/// Every call of a port of [`IpLinks`], answered by the variant it is.
#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
macro_rules! on_port {
    ($self:ident, $port:ident => $body:expr) => {
        match $self {
            LinkPort::Datagram($port) => $body,
            LinkPort::Stream($port) => $body,
        }
    };
}

#[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
impl<U, S, T, P, N: CountKind, X> LinkListener<IpLink<N, P, X>, N> for LinkPort<U, S, T, P, N, X>
where
    U: DatagramSocket + 'static,
    S: StreamListen,
    S::Stream: 'static,
    T: StreamListen,
    T::Stream: 'static,
    N::Flag: HoldsDatagram<U, N> + HoldsSocket<S::Stream> + HoldsSocket<T::Stream>,
    P: PlacedSockets,
    X: HeldKind,
{
    fn local(&self) -> Locator {
        on_port!(self, port => port.local())
    }

    fn accept_in(&self, place: &mut dyn BodyPlace<IpLink<N, P, X>>) -> Taken {
        on_port!(self, port => port.accept_in(place))
    }

    fn link_cells(&self) -> N::Cells {
        on_port!(self, port => port.link_cells())
    }

    fn input_wait(&self) -> Option<WaitOn> {
        on_port!(self, port => port.input_wait())
    }

    fn links_wait(&self) -> Option<WaitOn> {
        on_port!(self, port => port.links_wait())
    }

    fn asked_when_ready(&self) -> bool {
        on_port!(self, port => port.asked_when_ready())
    }

    fn accept_may_start_work(&self) -> bool {
        on_port!(self, port => port.accept_may_start_work())
    }

    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        on_port!(self, port => port.waits_for_room())
    }

    fn wake_on_progress(&self, waker: &core::task::Waker) {
        on_port!(self, port => port.wake_on_progress(waker));
    }
}

/// A platform's datagram sockets `U` and the streams its dial `D` opens as one stack of the slot
/// profile's session host, each link the one [`LinkBody`] in the session's slot. Each link it
/// opens claims its receive buffer and the buffer its frames are encoded into from the two tables
/// the image declares, whichever protocol it speaks: a datagram link's receive buffer holds the
/// batch the session advertises, a stream link's a batch with its length, so the tables are sized
/// for the longer of the two the image carries. A platform whose net stack runs on threads of its
/// own (the kernel's, the host's) has no input path for the drive loop to advance, so the loop
/// pumps each link through the link itself ([`DriverPump`]). The sockets are the platform's
/// descriptors, so no pool of them is declared here; a descriptor the platform cannot give is the
/// dial's [`LinkOpenError::Exhausted`], and the session host's tables bound how many are open.
/// `H` is what a session the host admitted holds while it runs ([`IpStack::with_lane`]); a stack
/// whose sessions read no socket in common holds nothing, and its pump carries no byte for it.
#[cfg(feature = "session-slot")]
pub struct IpStack<U: DatagramSocket, D, L = NoDial, H = core::convert::Infallible> {
    /// The network every datagram socket of this stack is bound in ([`DatagramSocket::Net`]).
    net: U::Net,
    local: IpAddr,
    pub(crate) rx: &'static dyn ByteSource,
    pub(crate) tx: &'static dyn ByteSource,
    pub(crate) dial: D,
    tls: L,
    /// What each datagram link this stack opens is allowed to wait for a datagram when its session
    /// has nothing due sooner ([`StreamFlow::with_idle_wait_ms`]).
    idle_wait_ms: u32,
    /// Where a `udp/` dial's socket whose endpoint names a NIC is bound
    /// ([`IpStack::binding_interfaces`]).
    interface_bind: UdpInterfaceBind,
    /// The longest a stream dial waits for its connection ([`Bind::hold_dials_to`]); `u64::MAX`
    /// until the dialler says, which waits as the stack's dial does.
    pub(crate) dial_wait_ms: u64,
    datagrams: core::marker::PhantomData<fn() -> U>,
    /// What each session the stack's host admitted holds while it runs ([`SlotStack::Lane`]).
    lanes: core::marker::PhantomData<fn() -> H>,
}

// A node hands its stack to the session host and to its dialler, each by value. Never `Copy`: the
// dial of a secure channel may hold its key by count, and which build has one is not the node's to
// know. Not derived: a derive would ask `U: Clone`, and the stack holds no socket, only the
// network its sockets are bound in.
#[cfg(feature = "session-slot")]
impl<U: DatagramSocket<Net: Clone>, D: Clone, L: Clone, H> Clone for IpStack<U, D, L, H> {
    fn clone(&self) -> Self {
        Self {
            net: self.net.clone(),
            local: self.local,
            rx: self.rx,
            tx: self.tx,
            dial: self.dial.clone(),
            tls: self.tls.clone(),
            idle_wait_ms: self.idle_wait_ms,
            interface_bind: self.interface_bind,
            dial_wait_ms: self.dial_wait_ms,
            datagrams: core::marker::PhantomData,
            lanes: core::marker::PhantomData,
        }
    }
}

#[cfg(feature = "session-slot")]
impl<U, D> IpStack<U, D>
where
    U: DatagramSocket<Net = ()> + 'static,
    D: StreamDial,
    D::Stream: 'static,
{
    /// The stack of a node whose own address is `local`, whose links take their receive buffers
    /// from `rx` and their frame buffers from `tx`, whose `tcp/` links run over the streams `dial`
    /// opens, and which carries no `tls/` link until [`IpStack::with_tls`] gives it one. A
    /// `udp/` dial to a peer of the other family binds the unspecified address of the peer's
    /// ([`dial_bind`](crate::udp_link::dial_bind)).
    pub const fn new(
        local: IpAddr,
        rx: &'static dyn ByteSource,
        tx: &'static dyn ByteSource,
        dial: D,
    ) -> Self {
        Self::in_net((), local, rx, tx, dial)
    }
}

#[cfg(feature = "session-slot")]
impl<U, D> IpStack<U, D>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
{
    /// The stack [`IpStack::new`] makes, whose datagram sockets are bound in `net`: the handle
    /// of the one network instance a socket of `U` is made inside.
    pub const fn in_net(
        net: U::Net,
        local: IpAddr,
        rx: &'static dyn ByteSource,
        tx: &'static dyn ByteSource,
        dial: D,
    ) -> Self {
        Self {
            net,
            local,
            rx,
            tx,
            dial,
            tls: NoDial,
            idle_wait_ms: SERVICE_WAIT_MS as u32,
            interface_bind: UdpInterfaceBind::DEFAULT,
            dial_wait_ms: u64::MAX,
            datagrams: core::marker::PhantomData,
            lanes: core::marker::PhantomData,
        }
    }
}

#[cfg(feature = "session-slot")]
impl<U, D, L, H> IpStack<U, D, L, H>
where
    U: DatagramSocket + 'static,
    D: StreamDial,
    D::Stream: 'static,
    L: StreamDial,
    L::Stream: 'static,
{
    /// The network this stack's datagram sockets are bound in ([`DatagramSocket::Net`]): what a
    /// caller that holds a socket of its own (a listener's) reaches the same network through.
    pub const fn net(&self) -> &U::Net {
        &self.net
    }

    /// The same stack, whose `tls/` links run over the secure channels `tls` opens.
    pub fn with_tls<S: StreamDial>(self, tls: S) -> IpStack<U, D, S, H> {
        IpStack {
            net: self.net,
            local: self.local,
            rx: self.rx,
            tx: self.tx,
            dial: self.dial,
            tls,
            idle_wait_ms: self.idle_wait_ms,
            interface_bind: self.interface_bind,
            dial_wait_ms: self.dial_wait_ms,
            datagrams: self.datagrams,
            lanes: self.lanes,
        }
    }

    /// The same stack, each of whose admitted sessions holds a `B` while it runs, given back
    /// when the session ends: the lane of a listener whose sessions read one socket, which must
    /// be free again when the session's task is and not when the last handle to it goes.
    pub fn with_lane<B>(self) -> IpStack<U, D, L, B> {
        IpStack {
            net: self.net,
            local: self.local,
            rx: self.rx,
            tx: self.tx,
            dial: self.dial,
            tls: self.tls,
            idle_wait_ms: self.idle_wait_ms,
            interface_bind: self.interface_bind,
            dial_wait_ms: self.dial_wait_ms,
            datagrams: self.datagrams,
            lanes: core::marker::PhantomData,
        }
    }

    /// Let the datagram links of this stack wait up to `ms` milliseconds for a datagram when their
    /// session has nothing due sooner. The image says so when it has ONE session and nothing else
    /// its loop waits on: with several, a link that blocks for long would leave the others'
    /// sockets unread for as long. The default is the tick. A stream link waits the loop's tick.
    #[must_use]
    pub const fn with_idle_wait_ms(mut self, ms: u32) -> Self {
        self.idle_wait_ms = ms;
        self
    }

    /// The same stack, whose `udp/` dials bind their sockets as `binding` says where their
    /// endpoint names a NIC, the session's `udp-interface-bind` ([`dial_socket`]); the build's
    /// default until told.
    #[must_use]
    pub const fn binding_interfaces(mut self, binding: UdpInterfaceBind) -> Self {
        self.interface_bind = binding;
        self
    }

    /// The link of a dial to `to`. A table with no buffer free, like a platform with no socket to
    /// give, is [`LinkOpenError::Exhausted`]; a connection the other end does not take is
    /// [`LinkOpenError::Refused`]; a protocol the stack does not carry (a `tls/` dial on a stack
    /// given no secure channel) is [`LinkOpenError::Unsupported`], before any buffer is claimed;
    /// whatever was claimed before a refusal goes back with it.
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
        self.bind_initiator_in_for(to, DialPeer::NONE, out)
    }

    /// [`Self::bind_initiator_in`] of a dial of `peer`'s endpoint, `to` one of its addresses: a
    /// stream is dialled as an address of `peer` (`StreamDial::dial_for`), as the heap
    /// profile dials it, so a secure channel knows its server by the name the endpoint writes, and
    /// held to the time its dialler gives a link to open ([`Bind::hold_dials_to`]).
    pub fn bind_initiator_in_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        out: &mut core::mem::MaybeUninit<IpDriverOf<U, D, L>>,
    ) -> Result<(), LinkOpenError> {
        self.bind_in_place(to, peer, out)
    }

    /// [`Self::bind_initiator_in_for`] into the slot of a stack whose links may also hold the
    /// sealed datagram socket `Q` (`crate::dtls_slot::DtlsStack`): the link of every protocol
    /// this stack dials is the one it writes into its own slot.
    pub(crate) fn bind_in_place<Q: DatagramSocket + 'static>(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        out: &mut core::mem::MaybeUninit<SlotBody<U, D::Stream, L::Stream, Q>>,
    ) -> Result<(), LinkOpenError> {
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        match ip.proto {
            LinkProto::Udp if !<U::Carried as crate::erased_socket::Carry>::IS => {
                return Err(LinkOpenError::Unsupported)
            }
            LinkProto::Udp => {
                let (rx, tx) = self.claim_datagram::<U>()?;
                // Port 0 has the stack choose a free one, one per initiator session.
                let socket = dial_socket::<U>(
                    &self.net,
                    self.local,
                    ip.at,
                    peer.endpoint(),
                    self.interface_bind,
                )?;
                if !datagram_ends_fit(&socket, Some(ip.at)) {
                    return Err(LinkOpenError::Unsupported);
                }
                let flow = StreamFlow::initiator_in(socket, ip.at, rx, tx)?
                    .with_idle_wait_ms(self.idle_wait_ms);
                out.write(LinkBody::Flow(flow));
            }
            LinkProto::Tcp if !D::CARRIED => return Err(LinkOpenError::Unsupported),
            LinkProto::Tcp => {
                let (rx, tx) = self.claim()?;
                let socket = named(made_within(
                    self.dial.dial_for(ip.at, peer)?,
                    self.dial_wait_ms,
                )?)?;
                let socket = ErasedSocket::stream(socket).ok_or(LinkOpenError::Unsupported)?;
                LinkBody::flow_in(out, |place| {
                    StreamFlow::erased_in(place, socket, rx, 0, tx, StreamFraming::LengthPrefix)
                });
            }
            LinkProto::Tls if !L::CARRIED => return Err(LinkOpenError::Unsupported),
            LinkProto::Tls => {
                let (rx, tx) = self.claim()?;
                let channel = named(made_within(
                    self.tls.dial_for(ip.at, peer)?,
                    self.dial_wait_ms,
                )?)?;
                let channel = ErasedSocket::stream(channel).ok_or(LinkOpenError::Unsupported)?;
                LinkBody::flow_in(out, |place| {
                    StreamFlow::erased_in(place, channel, rx, 0, tx, StreamFraming::LengthPrefix)
                });
            }
        }
        Ok(())
    }

    /// The link over `socket`, a datagram socket the caller holds already, bound to `peer` and
    /// written into `out`: a listener's socket, read for the one peer it admitted, whose session
    /// the host opens as it opens a dialled one. Its buffers are claimed from the image's tables
    /// as a dial's are ([`Self::bind_initiator_in`]), once its ends are found to fit the build's
    /// rows; a table with no buffer free is [`LinkOpenError::Exhausted`], and `socket` goes with
    /// the refusal. `out` is written exactly when `Ok` is answered.
    pub fn datagram_link_in(
        &self,
        socket: U,
        peer: SocketAddr,
        out: &mut core::mem::MaybeUninit<IpDriverOf<U, D, L>>,
    ) -> Result<(), LinkOpenError> {
        self.datagram_link_in_place(socket, peer, out)
    }

    /// [`Self::datagram_link_in`] over a socket of any datagram type `S` the slot holds: the
    /// stack's own, or the sealed one `Q` of a stack whose links may hold it
    /// (`crate::dtls_slot::DtlsStack`).
    pub(crate) fn datagram_link_in_place<S, Q>(
        &self,
        socket: S,
        peer: SocketAddr,
        out: &mut core::mem::MaybeUninit<SlotBody<U, D::Stream, L::Stream, Q>>,
    ) -> Result<(), LinkOpenError>
    where
        S: DatagramSocket + 'static,
        Q: DatagramSocket + 'static,
    {
        if !datagram_ends_fit(&socket, Some(peer)) {
            return Err(LinkOpenError::Unsupported);
        }
        let (rx, tx) = self.claim_datagram::<S>()?;
        let flow =
            StreamFlow::initiator_in(socket, peer, rx, tx)?.with_idle_wait_ms(self.idle_wait_ms);
        out.write(LinkBody::Flow(flow));
        Ok(())
    }

    /// A stream link's receive buffer and frame buffer from the image's tables.
    pub(crate) fn claim(&self) -> Result<(RxRegion, TxRegion), LinkOpenError> {
        let rx = self.rx.claim().ok_or(LinkOpenError::Exhausted)?;
        let tx = self.tx.claim().ok_or(LinkOpenError::Exhausted)?;
        Ok((RxRegion::table(rx), TxRegion::whole(tx)))
    }

    /// A datagram link's buffers: [`Self::claim`]'s, or, over sockets that lend each datagram
    /// where they queued it ([`DatagramSocket::LENT_CAPACITY`]), the frame buffer alone, so the
    /// image's receive table is not drawn on for a link that reads none into it.
    fn claim_datagram<S: DatagramSocket>(&self) -> Result<(RxRegion, TxRegion), LinkOpenError> {
        if S::LENT_CAPACITY.is_none() {
            return self.claim();
        }
        let tx = self.tx.claim().ok_or(LinkOpenError::Exhausted)?;
        Ok((RxRegion::absent(), TxRegion::whole(tx)))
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
impl<U, D, L, H> Bind<IpDriverOf<U, D, L>> for IpStack<U, D, L, H>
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

    fn bind_in_for(
        &mut self,
        to: Locator,
        peer: DialPeer<'_>,
        out: &mut core::mem::MaybeUninit<IpDriverOf<U, D, L>>,
    ) -> Result<(), LinkOpenError> {
        self.bind_initiator_in_for(to, peer, out)
    }

    fn hold_dials_to(&mut self, wait_ms: u64) {
        self.dial_wait_ms = wait_ms;
    }
}

/// The listening half of an [`IpStack`]: the port a node accepts `tcp/` connections on, and the
/// tables each accepted link takes its buffers from. It is made by [`IpStack::acceptor`] and
/// yields the same [`LinkBody`] a dial does, over the stream the listener accepted, held in the
/// place of the stack's sockets ([`SlotSockets`]).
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
impl<A, U, L> Accept<SlotBody<U, A::Stream, L>> for IpAcceptor<A, U, L>
where
    A: StreamListen,
    A::Stream: 'static,
    U: DatagramSocket + 'static,
    L: StreamSocket + 'static,
{
    fn accept(&mut self) -> Result<Option<SlotBody<U, A::Stream, L>>, LinkOpenError> {
        // The connection comes off the port before the buffers are claimed, so a node with a full
        // table closes it rather than leave it queued: its peer sees the close, not a handshake
        // that never starts, and a poll that finds no connection claims nothing.
        let Some(stream) = self.listener.accepted()? else {
            return Ok(None);
        };
        let stream = named(stream)?;
        let (Some(rx), Some(tx)) = (self.rx.claim(), self.tx.claim()) else {
            self.refused = self.refused.saturating_add(1);
            return Err(LinkOpenError::Exhausted);
        };
        let (rx, tx) = (RxRegion::table(rx), TxRegion::whole(tx));
        Ok(Some(LinkBody::Flow(link_over(stream, rx, tx)?)))
    }
}

/// The listening half of an [`IpStack`] for `tls/` connections: the port a node accepts secure
/// channels on. It is made by [`IpStack::tls_acceptor`] over a listener whose accept completes the
/// channel's handshake (`wz-tls-mbedtls`'s `TlsListener`), so a stream it yields is a secure
/// channel whose peer has proved its key, and it yields the stack's `tls/` link, which is what a
/// `tls/` dial opens. [`IpAcceptor`] is its plain twin.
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
impl<A, U, T> Accept<SlotBody<U, T, A::Stream>> for IpTlsAcceptor<A, U, T>
where
    A: StreamListen,
    A::Stream: 'static,
    U: DatagramSocket + 'static,
    T: StreamSocket + 'static,
{
    fn accept(&mut self) -> Result<Option<SlotBody<U, T, A::Stream>>, LinkOpenError> {
        // As [`IpAcceptor`]: the connection comes off the port before the buffers are claimed, so
        // a full node closes it, and a poll that finds none claims nothing.
        let Some(stream) = self.listener.accepted()? else {
            return Ok(None);
        };
        let stream = named(stream)?;
        let (Some(rx), Some(tx)) = (self.rx.claim(), self.tx.claim()) else {
            self.refused = self.refused.saturating_add(1);
            return Err(LinkOpenError::Exhausted);
        };
        let (rx, tx) = (RxRegion::table(rx), TxRegion::whole(tx));
        Ok(Some(LinkBody::Flow(link_over(stream, rx, tx)?)))
    }
}

#[cfg(feature = "session-slot")]
impl<U, D, L, H> IpStack<U, D, L, H>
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
impl<U, D, L, H> SlotStack for IpStack<U, D, L, H>
where
    U: DatagramSocket + 'static,
    D: StreamDial + 'static,
    D::Stream: 'static,
    L: StreamDial + 'static,
    L::Stream: 'static,
    H: 'static,
{
    type Driver = IpDriverOf<U, D, L>;
    type Pump = DriverPump<IpDriverOf<U, D, L>, H>;
    type Lane = H;

    fn pump(&self, driver: SlotDriver<IpDriverOf<U, D, L>>, lane: Option<H>) -> Self::Pump {
        DriverPump(driver, lane)
    }
}

// A stack whose sessions hold no lane pays no byte for one in each pump cell.
#[cfg(feature = "session-slot")]
const _: () = assert!(
    core::mem::size_of::<DriverPump<IpDriverOf<crate::udp_link::NoDatagram, NoDial>>>()
        == core::mem::size_of::<SlotDriver<IpDriverOf<crate::udp_link::NoDatagram, NoDial>>>()
);

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use crate::group_transport::GroupTransport;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use crate::link_storage::LinkTables;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use crate::session_drive::OpenedLink;
    use crate::stream_link::StreamEnds;
    #[cfg(feature = "session-slot")]
    use crate::stream_link::Taken;
    // The heap profile's stack names no stream's own type; its tests make streams of their own.
    #[cfg(not(feature = "session-slot"))]
    use crate::stream_link::StreamSocket;
    #[cfg(not(feature = "session-slot"))]
    use crate::udp_link::datagram_ends_fit;
    use core::ffi::c_int;
    #[cfg(feature = "session-slot")]
    use wz_session_core::byte_cells::ByteCells;
    #[cfg(any(feature = "alloc", feature = "session-slot"))]
    use wz_session_core::link::{BoxedLinkDriver, LinkEndsText};
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use wz_session_core::link::{LinkSendOutcome, TxLent, TxSlot};
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use wz_session_core::qos::Priority;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    use wz_session_core::reliability::Reliability;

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
        type Carried = crate::erased_socket::Present;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;
        const IPV6: bool = V6;
        type Net = ();

        fn bind(_net: &(), at: SocketAddr) -> Result<Self, NoIpv6> {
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
        fn recv_waiting_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, NoIpv6> {
            Ok(None)
        }
        fn try_recv_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, NoIpv6> {
            Ok(None)
        }

        fn lost_cause_of(_: &NoIpv6) -> Option<wz_session_core::link::LostCause> {
            None
        }

        fn lost_datagram(_: &NoIpv6) -> Option<crate::datagram_loss::DatagramLoss> {
            None
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            DatagramSocket::local(self)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
        }
    }

    /// A socket made inside a network that hands each socket bound to port 0 the port the network
    /// is named by, so the end a link names says which network its socket was bound in.
    #[cfg(any(feature = "alloc", feature = "session-slot"))]
    struct Netted(SocketAddr);

    #[cfg(any(feature = "alloc", feature = "session-slot"))]
    impl DatagramSocket for Netted {
        type Error = ();
        type Carried = crate::erased_socket::Present;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;
        type Net = u16;

        fn bind(net: &u16, at: SocketAddr) -> Result<Self, ()> {
            let port = if at.port() == 0 { *net } else { at.port() };
            Ok(Self(SocketAddr::new(at.ip(), port)))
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
        fn recv_waiting_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, ()> {
            Ok(None)
        }
        fn try_recv_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, ()> {
            Ok(None)
        }

        fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
            None
        }

        fn lost_datagram(_: &()) -> Option<crate::datagram_loss::DatagramLoss> {
            None
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            DatagramSocket::local(self)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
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
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Listener = crate::stream_link::NoListen<Stream>;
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
        type Carried = crate::erased_socket::Present;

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
        fn try_read_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<usize>, ()> {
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
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Listener = crate::stream_link::NoListen<Channel>;
        fn dial(&self, to: SocketAddr) -> Result<Channel, LinkOpenError> {
            Dial.dial(to).map(Channel)
        }
    }

    impl StreamSocket for Channel {
        type Error = ();
        type Carried = crate::erased_socket::Present;

        fn ends(&self) -> StreamEnds<'_> {
            self.0.ends().speaking(LinkProto::Tls)
        }
        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            self.0.write(bytes)
        }
        fn wait_readable(&self, timeout_ms: c_int) {
            self.0.wait_readable(timeout_ms)
        }
        fn try_read_by(
            &self,
            right: crate::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<usize>, ()> {
            self.0.try_read_by(right, buf)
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
                IpDriverOf<Datagrams<true>, NoDial>,
                IpStack<Datagrams<true>, NoDial>,
            >());
        }
    }

    /// The flows a link of a slot stack over `U`, `D` and `L` can be made as, (datagram,
    /// stream), read through a function so that the assertions below are on its answer and not on
    /// a constant.
    #[cfg(feature = "session-slot")]
    fn flows_of<U: DatagramSocket + 'static, D: StreamDial, L: StreamDial>() -> (bool, bool)
    where
        D::Stream: 'static,
        L::Stream: 'static,
    {
        type Of<U, D, L> = SlotSockets<U, <D as StreamDial>::Stream, <L as StreamDial>::Stream>;
        (
            <<Of<U, D, L> as crate::erased_socket::PlacedSockets>::Datagrams as crate::erased_socket::Carry>::IS,
            <<Of<U, D, L> as crate::erased_socket::PlacedSockets>::Streams as crate::erased_socket::Carry>::IS,
        )
    }

    /// A slot stack's place states the flows the stack carries: no stream where it names no stream
    /// dial, no datagram socket where it names none, both where it carries both (CONTROL). Turned
    /// red by `StackSockets` reading a flow's fact off the wrong socket, or by `NoStream` or
    /// `NoDatagram` said to be carried.
    #[cfg(feature = "session-slot")]
    #[test]
    fn a_slot_stacks_links_hold_the_flows_it_carries() {
        assert_eq!(
            flows_of::<Datagrams, Dial, NoDial>(),
            (true, true),
            "CONTROL: both"
        );
        assert_eq!(flows_of::<Datagrams, NoDial, NoDial>(), (true, false));
        assert_eq!(
            flows_of::<Datagrams, NoDial, ChannelDial>(),
            (true, true),
            "a secure channel is a stream"
        );
        assert_eq!(
            flows_of::<crate::udp_link::NoDatagram, Dial, NoDial>(),
            (false, true)
        );
    }

    /// A datagram link of a stack without IPv6 has its ends answered without writing them: IPv4
    /// ends fit, and an IPv6 end, which such a socket cannot have, does not; a stack with IPv6
    /// measures the same IPv6 end and admits it (CONTROL). Turned red by `datagram_ends_fit`
    /// writing an end of a socket without IPv6 to measure it, which admits the IPv6 one.
    #[test]
    fn a_stack_without_ipv6_admits_ipv4_ends_alone() {
        let local = SocketAddr::new(NODE, 40_001);
        let v4 = Datagrams::<false>(local);
        assert!(datagram_ends_fit(&v4, Some(ROUTER)), "both ends IPv4");
        assert!(
            !datagram_ends_fit(&v4, Some(ROUTER_V6)),
            "an IPv6 end of a socket without IPv6"
        );
        let v6 = Datagrams::<true>(local);
        assert!(
            datagram_ends_fit(&v6, Some(ROUTER_V6)),
            "CONTROL: a socket with IPv6 measures its IPv6 end"
        );
    }

    /// A stack asks whether a datagram link's ends fit of the socket it opens the link over, held
    /// as no type of its own, and is answered as the socket's own type answers: by the type the
    /// place names, and by the socket's table where the place names none. An opening with no peer
    /// yet fits. Turned red by a table whose `ipv6` is not the socket's, or an `Opening::fits` that
    /// asks a datagram socket for a stream's ends, which it has none of.
    #[cfg(not(feature = "session-slot"))]
    #[test]
    fn an_opening_answers_whether_its_ends_fit_as_its_socket_does() {
        use crate::erased_socket::{OneDatagram, OneOf};

        fn fits<P: PlacedSockets, const V6: bool>(peer: Option<SocketAddr>) -> bool {
            let socket = Datagrams::<V6>(SocketAddr::new(NODE, 40_001));
            Opening::<P, core::cell::Cell<bool>>::datagram(socket, peer)
                .expect("the place holds the socket's type")
                .fits()
        }
        type Either = OneOf<OneDatagram<Datagrams<false>>, OneDatagram<Datagrams<true>>>;

        for (peer, v4, v6) in [
            (Some(ROUTER), true, true),
            (Some(ROUTER_V6), false, true),
            (None, true, true),
        ] {
            assert_eq!(fits::<OneDatagram<Datagrams<false>>, false>(peer), v4);
            assert_eq!(fits::<OneDatagram<Datagrams<true>>, true>(peer), v6);
            assert_eq!(fits::<Either, false>(peer), v4, "read by its table");
            assert_eq!(fits::<Either, true>(peer), v6, "read by its table");
        }
    }

    /// A link whose ends the rows of the build do not name is refused before its place is asked
    /// for, so the holder's row is never written: a datagram socket without IPv6 opened to an
    /// IPv6 peer. The CONTROL, the same socket to an IPv4 peer, asks for the place once and is
    /// written there. Turned red by `LinkPlace::link` asking for the place before it reads the
    /// fit, or writing a link that does not fit.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_that_does_not_fit_is_refused_before_its_place_is_asked() {
        use crate::erased_socket::OneDatagram;
        use crate::link_body::NoLink;
        use core::mem::MaybeUninit;

        type Body = IpLink<OneTask, OneDatagram<Datagrams<false>>, NoLink>;

        /// A row's body room that counts the times the open asks for it.
        struct Room {
            body: MaybeUninit<Body>,
            asked: usize,
        }

        impl BodyPlace<Body> for Room {
            fn place(&mut self) -> Result<&mut MaybeUninit<Body>, LinkOpenError> {
                self.asked += 1;
                Ok(&mut self.body)
            }
        }

        let links = IpLinks::<Datagrams<false>, Dial>::new(NODE, Dial).with_tx_buffers(2, 34);
        let socket = || Datagrams::<false>(SocketAddr::new(NODE, 40_001));

        let mut room = Room {
            body: MaybeUninit::uninit(),
            asked: 0,
        };
        let (rx, tx) = links
            .shape
            .datagram_buffers::<Datagrams<false>>()
            .expect("the heap's buffers");
        assert!(matches!(
            links.shape.place.link(
                Opening::datagram(socket(), Some(ROUTER_V6))
                    .expect("the place holds the socket's type"),
                rx,
                tx,
                &mut room
            ),
            Err(LinkOpenError::Unsupported)
        ));
        assert_eq!(room.asked, 0, "the place is not asked for a link refused");

        let (rx, tx) = links
            .shape
            .datagram_buffers::<Datagrams<false>>()
            .expect("the heap's buffers");
        links
            .shape
            .place
            .link(
                Opening::datagram(socket(), Some(ROUTER))
                    .expect("the place holds the socket's type"),
                rx,
                tx,
                &mut room,
            )
            .expect("CONTROL: an IPv4 peer fits");
        assert_eq!(room.asked, 1, "CONTROL: the place asked once");
        // SAFETY: the open answered `Ok`, so it wrote a whole link in the room, dropped once here.
        let body = unsafe { room.body.assume_init_mut() };
        assert_eq!(kind(&*body), Some(wz_session_core::link::LinkKind::Udp));
        // SAFETY: as above; the link is not read after this.
        unsafe { room.body.assume_init_drop() };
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
        assert!(matches!(&tls, LinkBody::Flow(flow) if !flow.is_datagram()));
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

    /// A dial of [`Channel`]s that counts the dials handed `endpoint` as the endpoint dialled.
    #[cfg(feature = "session-slot")]
    struct EndpointChannelDial {
        endpoint: &'static str,
        handed: core::cell::Cell<u32>,
    }

    #[cfg(feature = "session-slot")]
    impl StreamDial for EndpointChannelDial {
        type Stream = Channel;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Listener = crate::stream_link::NoListen<Channel>;
        fn dial(&self, to: SocketAddr) -> Result<Channel, LinkOpenError> {
            self.dial_for(to, DialPeer::NONE)
        }
        fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Channel, LinkOpenError> {
            if peer.endpoint() == self.endpoint {
                self.handed.set(self.handed.get() + 1);
            }
            ChannelDial.dial(to)
        }
    }

    #[cfg(feature = "session-slot")]
    static PEER_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static PEER_TX: ByteCells<34, 1> = ByteCells::new();

    /// A slot dial hands the secure channel the endpoint it dials, as the heap profile's dial does
    /// (`StreamDial::dial_for`), so the channel reads the name the endpoint writes by the one
    /// reading; a bind made of an address alone hands it none. Turned red by a slot bind that dials
    /// the channel by the address alone (`IpStack::bind_initiator_in_for` calling `dial`).
    #[cfg(feature = "session-slot")]
    #[test]
    fn a_slot_dial_hands_the_channel_the_endpoint_it_dials() {
        const ENDPOINT: &str = "tls/10.0.0.1:7447";
        let mut stack = IpStack::<Datagrams, Dial>::new(NODE, &PEER_RX, &PEER_TX, Dial).with_tls(
            EndpointChannelDial {
                endpoint: ENDPOINT,
                handed: core::cell::Cell::new(0),
            },
        );
        let mut place = core::mem::MaybeUninit::uninit();
        stack
            .bind_in_for(Locator::tls(ROUTER), DialPeer::of(ENDPOINT), &mut place)
            .expect("a secure stream link");
        // SAFETY: `bind_in_for` answered `Ok`, so it wrote the place.
        drop(unsafe { place.assume_init() });
        assert_eq!(stack.tls.handed.get(), 1, "the endpoint is handed on");
        let bare = stack
            .bind(Locator::tls(ROUTER))
            .expect("a secure stream link");
        drop(bare);
        assert_eq!(
            stack.tls.handed.get(),
            1,
            "a bind of an address hands no endpoint"
        );
    }

    /// How long the last [`Silent`] was waited for, in microseconds.
    #[cfg(feature = "session-slot")]
    static SILENT_WAITED_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

    /// A connection the other end never answers, each wait for it spending its whole time.
    #[cfg(feature = "session-slot")]
    struct Silent(Stream);

    #[cfg(feature = "session-slot")]
    impl StreamSocket for Silent {
        type Error = ();
        type Carried = crate::erased_socket::Present;

        fn ends(&self) -> StreamEnds<'_> {
            self.0.ends()
        }
        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            self.0.write(bytes)
        }
        fn wait_readable(&self, timeout_ms: c_int) {
            self.0.wait_readable(timeout_ms);
        }
        fn try_read_by(
            &self,
            right: crate::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<usize>, ()> {
            self.0.try_read_by(right, buf)
        }
        fn connected(&mut self) -> Result<bool, ()> {
            Ok(false)
        }
        fn wait_opening(&self, timeout_us: u64) -> u64 {
            SILENT_WAITED_US.store(timeout_us, core::sync::atomic::Ordering::Relaxed);
            timeout_us
        }
        fn shutdown(&self) {
            self.0.shutdown();
        }
    }

    /// A dial of [`Silent`]s.
    #[cfg(feature = "session-slot")]
    struct SilentDial;

    #[cfg(feature = "session-slot")]
    impl StreamDial for SilentDial {
        type Stream = Silent;
        fn dial(&self, to: SocketAddr) -> Result<Silent, LinkOpenError> {
            Dial.dial(to).map(Silent)
        }
    }

    #[cfg(feature = "session-slot")]
    static BOUND_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static BOUND_TX: ByteCells<34, 1> = ByteCells::new();

    /// A slot dial of a stream, plain or secure, waits for its connection no longer than its
    /// dialler gave a link to open (`Bind::hold_dials_to`), refused then and its buffers back,
    /// and has no bound where it was given none. Turned red by `IpStack::bind_initiator_in_for`
    /// waiting for the stream with another bound than the one it was told (`made_within`).
    #[cfg(feature = "session-slot")]
    #[test]
    fn a_slot_dial_is_held_to_the_time_its_dialler_gives() {
        let waited = || SILENT_WAITED_US.swap(0, core::sync::atomic::Ordering::Relaxed);
        let mut stack =
            IpStack::<Datagrams, SilentDial>::new(NODE, &BOUND_RX, &BOUND_TX, SilentDial)
                .with_tls(SilentDial);
        assert!(matches!(
            stack.bind(Locator::tcp(ROUTER)),
            Err(LinkOpenError::Refused)
        ));
        assert_eq!(waited(), u64::MAX, "told nothing: no bound");
        stack.hold_dials_to(2_500);
        for to in [Locator::tcp(ROUTER), Locator::tls(ROUTER)] {
            assert!(matches!(stack.bind(to), Err(LinkOpenError::Refused)));
            assert_eq!(waited(), 2_500_000);
        }
        assert_eq!((BOUND_RX.in_use(), BOUND_TX.in_use()), (0, 0));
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
        assert!(matches!(&tls, LinkBody::Flow(flow) if !flow.is_datagram()));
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
        assert!(matches!(&tcp, LinkBody::Flow(flow) if !flow.is_datagram()));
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
        assert!(matches!(&udp, LinkBody::Flow(flow) if flow.is_datagram()));
        assert!(!udp.batch_length_prefixed());
        assert_eq!(
            udp.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
            Some("udp/10.0.0.1:7447")
        );
        drop(udp);
        let tcp = stack.bind(Locator::tcp(ROUTER)).expect("a stream link");
        assert!(matches!(&tcp, LinkBody::Flow(flow) if !flow.is_datagram()));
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

    /// A socket that lends each datagram where it queued it, with none queued.
    #[cfg(any(feature = "alloc", feature = "session-slot"))]
    struct Lends(SocketAddr);

    /// The longest datagram a [`Lends`] socket queues.
    #[cfg(any(feature = "alloc", feature = "session-slot"))]
    const LENDS_CAPACITY: usize = 40;

    #[cfg(any(feature = "alloc", feature = "session-slot"))]
    impl DatagramSocket for Lends {
        type Error = ();
        type Carried = crate::erased_socket::Present;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Waits = crate::session_drive::NoWaits;
        type Net = ();
        const LENT_CAPACITY: Option<usize> = Some(LENDS_CAPACITY);

        fn bind(_net: &(), at: SocketAddr) -> Result<Self, ()> {
            Ok(Self(SocketAddr::new(at.ip(), 40_003)))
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
        fn recv_waiting_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, ()> {
            Ok(None)
        }
        fn try_recv_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, ()> {
            Ok(None)
        }

        fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
            None
        }

        fn lost_datagram(_: &()) -> Option<crate::datagram_loss::DatagramLoss> {
            None
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            DatagramSocket::local(self)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
        }
    }

    #[cfg(feature = "session-slot")]
    static LEND_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static LEND_TX: ByteCells<34, 1> = ByteCells::new();

    /// A stack of sockets that lend each datagram where they queued it opens a datagram link with
    /// its frame buffer alone: the image's receive table lends it none, and the link names the
    /// socket's longest datagram as what it receives. The CONTROL is a stream link of the same
    /// stack, which claims a receive buffer. Turned red by a stack that claims both buffers for a
    /// datagram link whatever its socket is.
    #[cfg(feature = "session-slot")]
    #[test]
    fn a_stack_of_lending_sockets_claims_no_receive_buffer_for_a_datagram_link() {
        let mut stack = IpStack::<Lends, Dial>::new(NODE, &LEND_RX, &LEND_TX, Dial);
        let udp = stack.bind(Locator::udp(ROUTER)).expect("a datagram link");
        assert_eq!(udp.link_rx_capacity(), LENDS_CAPACITY);
        assert_eq!(LEND_RX.in_use(), 0, "no receive buffer is claimed");
        assert_eq!(LEND_TX.in_use(), 1, "the frame buffer is");
        drop(udp);
        assert_eq!(LEND_TX.in_use(), 0);
        let tcp = stack.bind(Locator::tcp(ROUTER)).expect("a stream link");
        assert_eq!(LEND_RX.in_use(), 1, "CONTROL: a stream link claims one");
        drop(tcp);
    }

    #[cfg(feature = "session-slot")]
    static HELD_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static HELD_TX: ByteCells<34, 1> = ByteCells::new();

    /// A socket the caller holds already (a listener's, for the peer it admitted) is made a link
    /// bound to that peer, with its frame buffer from the stack's table; a second while the table
    /// is full is refused as exhausted, its socket let go and nothing claimed. Turned red by a link
    /// bound to any peer but the one it was handed, or by one written when the table had no buffer
    /// for it.
    #[cfg(feature = "session-slot")]
    #[test]
    fn a_socket_the_caller_holds_is_made_a_link_bound_to_the_peer_it_names() {
        let stack = IpStack::<Lends, Dial>::new(NODE, &HELD_RX, &HELD_TX, Dial);
        let held = |port| Lends::bind(&(), SocketAddr::new(NODE, port)).expect("a socket");
        let mut place = core::mem::MaybeUninit::uninit();
        stack
            .datagram_link_in(held(7447), ROUTER, &mut place)
            .expect("a link over the socket");
        // SAFETY: `datagram_link_in` answered `Ok`, so it wrote the place.
        let link = unsafe { place.assume_init() };
        assert!(matches!(&link, LinkBody::Flow(flow) if flow.is_datagram()));
        assert_eq!(
            link.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
            Some("udp/10.0.0.1:7447")
        );
        assert_eq!(HELD_TX.in_use(), 1, "the frame buffer is the table's");
        assert_eq!(
            HELD_RX.in_use(),
            0,
            "a lending socket claims no receive buffer"
        );

        let mut second = core::mem::MaybeUninit::uninit();
        assert!(matches!(
            stack.datagram_link_in(held(7448), ROUTER, &mut second),
            Err(LinkOpenError::Exhausted)
        ));
        assert_eq!(HELD_TX.in_use(), 1, "the refusal claimed nothing");
        drop(link);
        assert_eq!(HELD_TX.in_use(), 0);
    }

    #[cfg(feature = "session-slot")]
    static NET_RX: ByteCells<66, 1> = ByteCells::new();
    #[cfg(feature = "session-slot")]
    static NET_TX: ByteCells<34, 1> = ByteCells::new();

    /// A stack binds each datagram socket in the network it holds, and a stack given a secure
    /// channel keeps it. The CONTROL is a stack of another network, whose socket is that one's.
    /// Turned red by a bind handed any network but the stack's own.
    #[cfg(feature = "session-slot")]
    #[test]
    fn a_stack_binds_its_datagram_sockets_in_the_network_it_holds() {
        let mut stack = IpStack::<Netted, Dial>::in_net(40_123, NODE, &NET_RX, &NET_TX, Dial)
            .with_tls(ChannelDial);
        let udp = stack.bind(Locator::udp(ROUTER)).expect("a datagram link");
        assert_eq!(
            udp.link_endpoints().as_ref().map(|ends| ends.src.as_str()),
            Some("udp/10.0.0.2:40123")
        );
        drop(udp);
        let mut other = IpStack::<Netted, Dial>::in_net(40_124, NODE, &NET_RX, &NET_TX, Dial);
        let udp = other.bind(Locator::udp(ROUTER)).expect("a datagram link");
        assert_eq!(
            udp.link_endpoints().as_ref().map(|ends| ends.src.as_str()),
            Some("udp/10.0.0.2:40124"),
            "CONTROL: another network's socket is that network's"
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
    #[cfg(any(feature = "session-slot", feature = "alloc"))]
    struct Listener {
        waiting: core::cell::Cell<u8>,
        peer: SocketAddr,
        broken: bool,
    }

    /// Where a [`Listener`] listens.
    #[cfg(any(feature = "session-slot", feature = "alloc"))]
    const LISTENING: SocketAddr = SocketAddr::new(NODE, 7447);

    #[cfg(any(feature = "session-slot", feature = "alloc"))]
    impl Listener {
        fn with_waiting(waiting: u8) -> Self {
            Self {
                waiting: core::cell::Cell::new(waiting),
                peer: SocketAddr::from(([10, 0, 0, 7], 52_000)),
                broken: false,
            }
        }
    }

    #[cfg(any(feature = "session-slot", feature = "alloc"))]
    impl StreamListen for Listener {
        type Stream = Stream;
        fn local(&self) -> SocketAddr {
            LISTENING
        }
        fn accept(&self, into: &mut Option<Stream>) -> Taken {
            if self.broken {
                return Taken::Gone;
            }
            match self.waiting.get() {
                0 => Taken::Nothing,
                left => {
                    self.waiting.set(left - 1);
                    *into = Some(Stream(self.peer));
                    Taken::Link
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
        let link: LinkBody<_, _, _> = acceptor
            .accept()
            .expect("the port is sound")
            .expect("a connection waited");
        assert!(matches!(&link, LinkBody::Flow(flow) if !flow.is_datagram()));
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

    /// The secure listener's connection is the stack's stream link over the channel, the link a
    /// `tls/` dial opens, and a full node takes the next one off the port and counts it.
    #[cfg(feature = "session-slot")]
    #[test]
    fn an_accepted_secure_channel_is_the_tls_link_a_dial_opens() {
        let stack =
            IpStack::<Datagrams, Dial>::new(NODE, &SECURE_ACCEPT_RX, &SECURE_ACCEPT_TX, Dial)
                .with_tls(Dial);
        let mut acceptor = stack.tls_acceptor(Listener::with_waiting(2));
        assert_eq!(acceptor.local(), LISTENING);
        let link: LinkBody<_, _, _> = acceptor
            .accept()
            .expect("the port is sound")
            .expect("a connection waited");
        assert!(matches!(&link, LinkBody::Flow(flow) if !flow.is_datagram()));
        assert!(link.batch_length_prefixed(), "a stream frames its batches");
        assert_eq!(link.link_rx_capacity(), 66);
        assert_eq!(acceptor.refused(), 0);
        let full: Result<Option<LinkBody<_, _, _>>, _> = acceptor.accept();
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
        let quiet: Result<Option<LinkBody<_, _, _>>, _> = acceptor.accept();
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
            let none: Result<Option<LinkBody<_, _, _>>, _> = acceptor.accept();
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
        let held: LinkBody<_, _, _> = acceptor
            .accept()
            .expect("a free table")
            .expect("a connection waited");
        let second: Result<Option<LinkBody<_, _, _>>, _> = acceptor.accept();
        assert!(
            matches!(second, Err(LinkOpenError::Exhausted)),
            "the table is full"
        );
        assert_eq!(acceptor.refused(), 1);
        drop(held);
        let third: LinkBody<_, _, _> = acceptor
            .accept()
            .expect("the buffers came back")
            .expect("the third connection still waited, the second was not left queued");
        assert!(matches!(&third, LinkBody::Flow(flow) if !flow.is_datagram()));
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
        let broken: Result<Option<LinkBody<_, _, _>>, _> = acceptor.accept();
        assert!(matches!(broken, Err(LinkOpenError::Unsupported)));
        assert_eq!(acceptor.refused(), 0);
    }

    /// The kind of link a heap stack opened, as the link names it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn kind(link: &dyn BoxedLinkDriver) -> Option<wz_session_core::link::LinkKind> {
        link.link_subject().and_then(|subject| subject.kind)
    }

    /// A stack opens each link as its one type, held by its sink, the one owner, and read by its
    /// pump through a reference: the sink names the link's protocol and ends, and the pump reads
    /// the link while the sink holds it. Turned red by a stack that hands a counted handle on, or
    /// opens a link of another protocol than the one dialled.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_stack_opens_each_link_held_by_its_sink() {
        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_tx_buffers(2, 34);
        let udp: OpenedLink<IpPump<OneTask, IpSockets<Datagrams, Dial, NoDial, OneTask>>> = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link");
        assert_eq!(
            udp.sink().link_subject().and_then(|subject| subject.kind),
            Some(wz_session_core::link::LinkKind::Udp)
        );
        assert_eq!(
            udp.sink().link_kind(),
            Some(wz_session_core::link::LinkKind::Udp),
            "the kind asked alone"
        );
        assert_eq!(
            udp.sink()
                .link_endpoints()
                .as_ref()
                .map(|ends| ends.dst.as_str()),
            Some("udp/10.0.0.1:7447")
        );
        assert!(
            !udp.pump().recv_with(&mut |_| {}),
            "the pump reads the link its sink owns"
        );
        let tcp = links
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link");
        assert_eq!(
            tcp.sink().link_subject().and_then(|subject| subject.kind),
            Some(wz_session_core::link::LinkKind::Tcp)
        );
        assert_eq!(
            tcp.sink().link_kind(),
            Some(wz_session_core::link::LinkKind::Tcp),
            "the kind asked alone"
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
            links.open_group(
                endpoint,
                &group_of(endpoint),
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), [])
            ),
            Err(LinkOpenError::Unsupported)
        ));
    }

    /// The receive half of a test's group that carries nothing.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    struct NoInput;

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    impl crate::group_transport::GroupReceive for NoInput {
        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }

        fn close(&mut self) {}
    }

    /// The group `endpoint` names, read as the transport reads it before it asks the links.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn group_of(endpoint: &str) -> wz_session_core::group_locator::GroupLocator {
        wz_session_core::group_locator::parse_group_locator(
            endpoint,
            wz_session_core::group_locator::PairRule::OF_THE_BUILD,
        )
        .expect("a group endpoint")
    }

    /// Links of an atomic kind lent a table of group buffers of their kind's flag hand each group
    /// they join one of them, and refuse a group past the table as exhausted, before the joiner is
    /// asked; a group left is dropped, which is the buffer's way back, and the next join claims
    /// the same cell. The CONTROL is links lent no table, whose joiner is handed none and makes
    /// its own. Turned red by a kind whose groups are claimed by another flag than its cells.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_lent_group_buffers_hand_one_to_each_group() {
        use crate::atomic::AtomicBool;
        use crate::group_transport::RxBytes;
        use crate::link_cells::Atomic;
        use alloc::vec::Vec;
        use core::cell::RefCell;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        const GROUP: &str = "udp/239.1.2.3:7447#iface=lo";

        /// A group holding the buffer it was handed until it is dropped.
        struct Held<L> {
            _rx: Option<L>,
        }
        impl<L: RxBytes> GroupTransport for Held<L> {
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
        impl<U, L: RxBytes> GroupSocket<U> for Held<L> {
            fn open_link<O: OverGroup<U>>(
                self,
                _holds: bool,
                _over: O,
            ) -> Result<(), LinkOpenError> {
                Err(LinkOpenError::Unsupported)
            }
        }
        impl<L: RxBytes> crate::group_transport::SplitGroup for Held<L> {
            type Receive = NoInput;
        }

        /// Joins every group, and records where the buffer each was handed lies, `None` for
        /// none.
        struct Joiner {
            lent: RefCell<Vec<Option<usize>>>,
        }
        impl<L: RxBytes> GroupJoiner<L> for Joiner {
            type Transport = Held<L>;

            fn join(
                &self,
                _group: &wz_session_core::group_locator::GroupLocator,
                _options: GroupOptions,
                rx: crate::group_transport::GroupBuffer<L>,
                _joined: &crate::group_transport::JoinedGroup<'_>,
            ) -> Result<crate::group_transport::GroupHalves<Held<L>>, LinkOpenError> {
                let lent = match rx {
                    crate::group_transport::GroupBuffer::Lent(buf) => Some(buf),
                    _ => None,
                };
                let at = lent.as_ref().map(|buf| buf.as_ref().as_ptr() as usize);
                self.lent.borrow_mut().push(at);
                Ok(crate::group_transport::GroupHalves {
                    transport: Held { _rx: lent },
                    receive: NoInput,
                })
            }
        }
        let joiner = || Joiner {
            lent: RefCell::new(Vec::new()),
        };

        let group = group_of(GROUP);
        let plain = IpLinks::<Datagrams, Dial>::new(NODE, Dial)
            .with_groups(joiner())
            .counted_by::<Atomic>();
        let _own = plain
            .open_group(
                GROUP,
                &group,
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("CONTROL: a group with a buffer of its own");
        assert_eq!(
            *plain.groups.lent.borrow(),
            [None],
            "CONTROL: no buffer handed"
        );

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let group_len = 48;
        let bytes = 2 * Arena::byte_cells_bytes(group_len, 1).expect("within the address space");
        let region: &'static mut [Block] =
            alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives every buffer claimed from it.
        let mut arena =
            unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
        let groups = arena
            .lend_byte_cells_of::<AtomicBool>(group_len, 1)
            .expect("the group table");
        let rings = arena
            .lend_byte_cells_of::<AtomicBool>(group_len, 1)
            .expect("the groups' rings");

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial)
            .with_groups(joiner())
            .counted_by::<Atomic>();
        links.lend_groups(Some((groups, rings)));
        assert!(
            links.group_rx.lends(),
            "the links hold the table their groups claim of"
        );
        let first = links
            .open_group(
                GROUP,
                &group,
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("a group in the table's buffer");
        assert_eq!(groups.in_use(), 1, "the group took the table's buffer");
        assert!(
            matches!(
                links.open_group(
                    GROUP,
                    &group,
                    crate::group_transport::GroupOptions::default(),
                    &crate::group_transport::JoinedGroup::read(
                        None,
                        &core::cell::Cell::new(None),
                        []
                    )
                ),
                Err(LinkOpenError::Exhausted)
            ),
            "a second group finds the table held"
        );
        assert_eq!(
            links.groups.lent.borrow().len(),
            1,
            "the refused group never reached the joiner"
        );

        drop(first);
        assert_eq!(groups.in_use(), 0, "the table has its buffer again");
        let _next = links
            .open_group(
                GROUP,
                &group,
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("the buffer serves the next group");
        let lent = links.groups.lent.borrow();
        assert!(lent[0].is_some(), "the first group was lent a buffer");
        assert_eq!(lent[1], lent[0], "the next group claims the same cell");
    }

    /// Links whose kind takes their memory on use hand each group the length of its own buffer
    /// their session sized, the session's group batch, and lend it no buffer; given none, the
    /// widest. Turned red by links that hand the joiner no length, which leaves each group the
    /// widest datagram's buffer, or by links of that kind that claim a table.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn on_use_links_hand_each_group_the_length_its_session_sized() {
        use crate::group_transport::{GroupBuffer, HeapGroups, RxBytes};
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
        impl<U> GroupSocket<U> for Quiet {
            fn open_link<O: OverGroup<U>>(
                self,
                _holds: bool,
                _over: O,
            ) -> Result<(), LinkOpenError> {
                Err(LinkOpenError::Unsupported)
            }
        }
        impl crate::group_transport::SplitGroup for Quiet {
            type Receive = NoInput;
        }

        /// Joins every group, and records the length of each buffer it was handed, `None` for
        /// the widest: the links' kind lends its groups none.
        struct Sizes {
            seen: RefCell<Vec<Option<usize>>>,
        }
        impl<L: RxBytes> GroupJoiner<L> for Sizes {
            type Transport = Quiet;

            fn join(
                &self,
                _group: &wz_session_core::group_locator::GroupLocator,
                _options: GroupOptions,
                rx: GroupBuffer<L>,
                _joined: &crate::group_transport::JoinedGroup<'_>,
            ) -> Result<crate::group_transport::GroupHalves<Quiet>, LinkOpenError> {
                let sized = match rx {
                    GroupBuffer::Sized(bytes) => Some(bytes),
                    _ => None,
                };
                self.seen.borrow_mut().push(sized);
                Ok(crate::group_transport::GroupHalves {
                    transport: Quiet,
                    receive: NoInput,
                })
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
            .open_group(
                GROUP,
                &group,
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("CONTROL: a group given no length");
        links.lend_groups(HeapGroups::sized(48, 48));
        let _sized = links
            .open_group(
                GROUP,
                &group,
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(None, &core::cell::Cell::new(None), []),
            )
            .expect("a group of the session's batch");
        assert_eq!(*links.groups.seen.borrow(), [None, Some(48)]);
    }

    /// Links given a joiner hand it the group as the transport read it and the session's rows of
    /// its groups, and answer what it answers: the group it joined, or its refusal. The secure
    /// channel given after it keeps it.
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
        impl<U> GroupSocket<U> for Quiet {
            fn open_link<O: OverGroup<U>>(
                self,
                _holds: bool,
                _over: O,
            ) -> Result<(), LinkOpenError> {
                Err(LinkOpenError::Unsupported)
            }
        }
        impl crate::group_transport::SplitGroup for Quiet {
            type Receive = NoInput;
        }

        /// Joins the one group it names, and records every group it was asked for and what the
        /// session stated of it.
        struct Joiner {
            asked: RefCell<Vec<SocketAddr>>,
            stated: RefCell<Vec<GroupOptions>>,
        }
        impl GroupJoiner for Joiner {
            type Transport = Quiet;

            fn join(
                &self,
                group: &GroupLocator,
                options: GroupOptions,
                rx: crate::group_transport::GroupBuffer,
                joined: &crate::group_transport::JoinedGroup<'_>,
            ) -> Result<crate::group_transport::GroupHalves<Quiet>, LinkOpenError> {
                assert!(
                    matches!(rx, crate::group_transport::GroupBuffer::Unsized),
                    "links given no group buffers"
                );
                let at = group.udp().expect("a udp group").group();
                self.asked.borrow_mut().push(at);
                self.stated.borrow_mut().push(options);
                if at.ip() == Ipv4Addr::new(239, 1, 2, 3) {
                    joined.keep(at.port());
                    Ok(crate::group_transport::GroupHalves {
                        transport: Quiet,
                        receive: NoInput,
                    })
                } else {
                    Err(LinkOpenError::Refused)
                }
            }
        }

        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial)
            .with_groups(Joiner {
                asked: RefCell::new(Vec::new()),
                stated: RefCell::new(Vec::new()),
            })
            .with_tls(Dial);
        let (joins, refused) = ("udp/239.1.2.3:7447#iface=lo", "udp/239.9.9.9:7447#iface=lo");
        let (joins_group, kept) = (group_of(joins), core::cell::Cell::new(None));
        let mut joined = links
            .open_group(
                joins,
                &joins_group,
                crate::group_transport::GroupOptions::default(),
                &crate::group_transport::JoinedGroup::read(joins_group.udp(), &kept, []),
            )
            .expect("the joiner joins the group it names")
            .transport;
        assert!(joined.open());
        let off = GroupOptions {
            loopback: Some(wz_session_core::policy::MulticastLoopback::Off),
        };
        let refused_kept = core::cell::Cell::new(None);
        assert!(matches!(
            links.open_group(
                refused,
                &group_of(refused),
                off,
                &crate::group_transport::JoinedGroup::read(None, &refused_kept, []),
            ),
            Err(LinkOpenError::Refused)
        ));
        assert_eq!(
            (kept.get(), refused_kept.get()),
            (Some(7447), None),
            "the joiner keeps its port where the links were handed it"
        );
        assert_eq!(
            *links.groups.stated.borrow(),
            [GroupOptions::default(), off],
            "what the session states of each group reaches the joiner"
        );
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
    /// Links made where they are kept are the ones the builders make: bound in the network and on
    /// the address they were given, over their two dials, their datagram links' receive buffer held
    /// to the largest batch and the binding and the waiting as stated, the channel moved to them
    /// and let go of by nothing else. Turned red by a statement of the making left at the
    /// builders' default, or a channel dropped where it lay.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn links_made_in_their_place_are_the_ones_the_builders_make() {
        use wz_session_core::placed::ValuePlace;
        type Links = IpLinks<Netted, Dial, ChannelDial>;
        let binding = match UdpInterfaceBind::DEFAULT {
            UdpInterfaceBind::Address => UdpInterfaceBind::Device,
            UdpInterfaceBind::Device => UdpInterfaceBind::Address,
        };
        let mut place = core::mem::MaybeUninit::<Links>::uninit();
        let mut channel = core::mem::MaybeUninit::uninit();
        // SAFETY: the place is this frame's and apart from the channel's; the links are whole once
        // made, and read out once.
        let links = unsafe {
            Links::make_in(
                core::ptr::NonNull::from(&mut place).cast(),
                IpMaking {
                    net: 40_123,
                    local: NODE,
                    dial: Dial,
                    groups: NoGroups,
                    interface_bind: binding,
                    rx_capacity: usize::MAX,
                    owner_waits: true,
                },
                ValuePlace::new(&mut channel).write(ChannelDial),
            );
            place.assume_init()
        };
        assert_eq!((links.net, links.local), (40_123, NODE));
        assert_eq!(links.datagram_rx_capacity(), DEFAULT_LINK_MTU);
        assert_eq!(links.shape.interface_bind, binding);
        assert!(links.shape.place.owner_waits);
        assert!(
            !LinkPlace::<OneTask>::default().owner_waits,
            "CONTROL: the builders' links wait in their own loop"
        );
        #[cfg(feature = "udp-listen")]
        assert!(links.ports.is_none(), "no port before a session gives one");
        let udp = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link")
            .into_sink();
        assert_eq!(
            udp.link_endpoints().as_ref().map(|ends| ends.src.as_str()),
            Some("udp/10.0.0.2:40123"),
            "bound in the network and on the address the making named"
        );
    }

    /// Links bind each datagram socket in the network they hold, through every change of their
    /// kind (a count, a secure channel). The CONTROL is links of another network, whose socket is
    /// that one's. Turned red by a bind handed any network but the links' own.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_bind_their_datagram_sockets_in_the_network_they_hold() {
        let links = IpLinks::<Netted, Dial>::in_net(40_123, NODE, Dial)
            .counted_by::<OneTask>()
            .with_tls(ChannelDial);
        let udp = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link")
            .into_sink();
        assert_eq!(
            udp.link_endpoints().as_ref().map(|ends| ends.src.as_str()),
            Some("udp/10.0.0.2:40123")
        );
        let other = IpLinks::<Netted, Dial>::in_net(40_124, NODE, Dial);
        let udp = other
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link")
            .into_sink();
        assert_eq!(
            udp.link_endpoints().as_ref().map(|ends| ends.src.as_str()),
            Some("udp/10.0.0.2:40124"),
            "CONTROL: another network's socket is that network's"
        );
    }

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
    /// begun dial answers nothing however often it is asked, and holds none of the session's
    /// buffers; once the channel is made it answers the secure stream link, which claims them,
    /// once; a channel whose opening fails is refused and claimed none. The channel's waiting dial
    /// is never called. Turned red by buffers claimed as the dial begins (`IpLinks::begin_by`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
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
            type Carried = crate::erased_socket::Present;

            fn ends(&self) -> StreamEnds<'_> {
                self.channel.ends()
            }
            fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
                self.channel.write(bytes)
            }
            fn wait_readable(&self, timeout_ms: c_int) {
                self.channel.wait_readable(timeout_ms)
            }
            fn try_read_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<usize>, ()> {
                self.channel.try_read_by(right, buf)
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
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            type Listener = crate::stream_link::NoListen<Handshaking>;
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
        assert_eq!(tables.in_use(), 0, "a dial not answered holds no buffers");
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
        assert_eq!(tables.in_use(), 1, "the link it made holds its buffers");
        assert!(pending.poll().is_none(), "a dial answers once");
        drop(tls);
        assert_eq!(tables.in_use(), 0);

        answer.set(Some(false));
        let mut failing = links
            .begin_initiator(Locator::tls(ROUTER))
            .expect("the dial begins");
        assert!(matches!(failing.poll(), Some(Err(LinkOpenError::Refused))));
        assert_eq!(tables.in_use(), 0, "a refused dial claimed no buffers");
        assert_eq!(waited.get(), 0, "no dial waited for its channel");
    }

    /// The constant a session's plan reads of a stack, through a function so that the assertions
    /// below are on its answer and not on a constant.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn opens_streams<L: SessionLinks>() -> bool {
        L::STREAMS
    }

    /// A stack opens streams where it names a plain dial or a secure one, and one that names
    /// neither opens datagram links alone (CONTROL: the plain dial). Turned red by `STREAMS` left
    /// at the trait's default, read off the datagram socket, or by one of the two dials left out.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_stack_opens_streams_where_it_names_a_stream_dial() {
        assert!(
            opens_streams::<IpLinks<Datagrams, Dial>>(),
            "CONTROL: a plain dial"
        );
        assert!(!opens_streams::<IpLinks<Datagrams, NoDial>>());
        assert!(
            opens_streams::<IpLinks<Datagrams, NoDial, Dial>>(),
            "a secure dial alone"
        );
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
            DEFAULT_LINK_MTU,
            "and none is larger than the largest batch"
        );
        assert_eq!(
            IpLinks::<Datagrams, Dial>::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), Dial)
                .with_rx_capacity(DEFAULT_LINK_MTU)
                .datagram_rx_capacity(),
            DEFAULT_LINK_MTU,
            "a preset's batch past the zenoh preset's MTU is its own"
        );
        assert_eq!(
            UDP_RX_CAPACITY, 65_487,
            "the zenoh preset's is zenoh's UDP_MAX_MTU"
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

    /// A heap stack of sockets that lend each datagram where they queued it opens a datagram link
    /// with no receive buffer of its own, its frames as long as the longest datagram its socket
    /// lends, as the slot profile's stack does; over its session's tables it opens one while a
    /// stream link holds the one receive buffer. CONTROL: a stack of sockets that lend nothing
    /// gives its datagram links frames as long as their receive buffer. Turned red by a heap stack
    /// that sizes a datagram link's buffers by its receive length whatever its socket is
    /// (`LinkShape::datagram_rx_ask`); the tables' half only where a dial claims its receive
    /// buffer as it opens (a build with no `session-unicast-accept`). A build that listens on
    /// `udp/` holds the socket as a link socket (`LinkSocket`), which lends as the socket does.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_of_lending_sockets_take_no_receive_buffer_for_a_datagram_link() {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        let links = IpLinks::<Lends, Dial>::new(NODE, Dial);
        let udp = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link of its own buffers")
            .into_sink();
        assert_eq!(udp.link_rx_capacity(), LENDS_CAPACITY);
        assert_eq!(
            udp.link_mtu(),
            LENDS_CAPACITY,
            "its frames are as long as what its socket lends"
        );
        drop(udp);
        let control =
            IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_rx_capacity(2 * LENDS_CAPACITY);
        let udp = control
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link of its own buffers")
            .into_sink();
        assert_eq!(udp.link_rx_capacity(), 2 * LENDS_CAPACITY, "CONTROL");
        assert_eq!(udp.link_mtu(), 2 * LENDS_CAPACITY, "CONTROL");
        drop(udp);

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let (rx_len, slot_len) = (66, 34);
        let bytes = Arena::counted_cells_bytes(rx_len, 1)
            .and_then(|rx| Arena::byte_cells_bytes(2 * slot_len, 2).map(|tx| rx + tx))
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
                .lend_byte_cells(2 * slot_len, 2)
                .expect("the outbound table"),
            slot_len,
        );
        let mut links = IpLinks::<Lends, Dial>::new(NODE, Dial);
        links.lend_buffers(Some(tables));
        let stream = links
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link over the tables' buffers")
            .into_sink();
        let udp = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link beside it, with no receive buffer to claim")
            .into_sink();
        assert_eq!(tables.in_use(), 2, "each link holds its ring");
        assert_eq!(udp.link_rx_capacity(), LENDS_CAPACITY);
        assert_eq!(udp.link_mtu(), slot_len, "its frames are the tables' slots");
        drop((stream, udp));
        assert_eq!(tables.in_use(), 0, "the buffers are back with the links");
    }

    /// A heap stack told to lend each link a count of slots exactly opens its datagram links with
    /// that many of the length it named and no more, over a socket that lends and one that does
    /// not: with every slot out the next ask is refused, and a slot given back is lent again.
    /// CONTROL: the same count asked for as a floor (`with_tx_buffers`) is raised to the slots a
    /// session needs of its link. Turned red by an exact count raised to that need
    /// (`TxAsk::shape`), or one the stack does not pass on (`LinkShape::buffers`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn heap_links_told_an_exact_slot_count_lend_that_many_and_no_more() {
        use alloc::vec::Vec;
        use wz_session_core::link::SESSION_TX_SLOTS;

        /// Every frame of the longest `link` lends at once, each with its length, all given back
        /// after.
        fn lent<D: BoxedLinkDriver + ?Sized>(link: &D) -> Vec<usize> {
            let mut held: Vec<TxLent> = Vec::new();
            while let Some(lent) = link.tx_lend(usize::MAX, Priority::DEFAULT) {
                held.push(lent);
                assert!(held.len() <= SESSION_TX_SLOTS + 1, "a bounded count");
            }
            let lens = held.iter().map(|lent| lent.len).collect();
            for lent in held {
                link.tx_slot_abort(lent.grant.slot);
            }
            lens
        }

        let lending = IpLinks::<Lends, Dial>::new(NODE, Dial).with_exact_tx_buffers(1, 24);
        let udp = lending
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link of its own buffers")
            .into_sink();
        assert_eq!(lent(&*udp), alloc::vec![24]);
        assert_eq!(lent(&*udp), alloc::vec![24], "the slot is lent again");
        assert_eq!(udp.link_rx_capacity(), LENDS_CAPACITY);
        drop(udp);

        let copying = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_exact_tx_buffers(0, 0);
        let udp = copying
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link of its own buffers")
            .into_sink();
        assert_eq!(
            lent(&*udp),
            alloc::vec![UDP_RX_CAPACITY],
            "at least one slot, as long as the receive buffer"
        );
        drop(udp);

        let floor = IpLinks::<Lends, Dial>::new(NODE, Dial).with_tx_buffers(1, 24);
        let udp = floor
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link of its own buffers")
            .into_sink();
        assert_eq!(
            lent(&*udp),
            alloc::vec![24; SESSION_TX_SLOTS],
            "CONTROL: a floor is raised to the session's need"
        );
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
            type Carried = crate::erased_socket::Present;
            type Waits = crate::session_drive::NoWaits;
            type Net = ();

            fn bind(_net: &(), at: SocketAddr) -> Result<Self, ()> {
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
            fn recv_waiting_by(
                &self,
                _right: crate::read_right::ReadRight<'_>,
                _buf: &mut [u8],
            ) -> Result<Option<Received>, ()> {
                Ok(None)
            }
            fn try_recv_by(
                &self,
                _right: crate::read_right::ReadRight<'_>,
                _buf: &mut [u8],
            ) -> Result<Option<Received>, ()> {
                Ok(None)
            }
            fn input_wait(&self) -> Option<WaitOn> {
                Some(WaitOn::Socket(3))
            }

            fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
                None
            }

            fn lost_datagram(_: &()) -> Option<crate::datagram_loss::DatagramLoss> {
                None
            }

            fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
                DatagramSocket::local(self)
            }

            fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
                false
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

    /// A datagram socket of a platform whose resolver knows one host, `router.example` at
    /// [`ROUTER`]'s address, and reads an address written as one; its network counts the sockets
    /// bound in it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    struct Hosts(SocketAddr);

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    impl DatagramSocket for Hosts {
        type Error = ();
        type Carried = crate::erased_socket::Present;
        type Waits = crate::session_drive::NoWaits;
        type Net = alloc::rc::Rc<core::cell::Cell<usize>>;
        const RESOLVES: bool = true;

        fn bind(bound: &Self::Net, at: SocketAddr) -> Result<Self, ()> {
            bound.set(bound.get() + 1);
            Ok(Self(SocketAddr::new(at.ip(), 40_001)))
        }
        fn resolve(name: &crate::locator_text::NamedHost<'_>, found: &mut [SocketAddr]) -> usize {
            let address = match name.host() {
                "router.example" => ROUTER.ip(),
                host => match host.parse() {
                    Ok(address) => address,
                    Err(_) => return 0,
                },
            };
            found[0] = SocketAddr::new(address, name.port());
            1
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
        fn recv_waiting_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, ()> {
            Ok(None)
        }
        fn try_recv_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<Received>, ()> {
            Ok(None)
        }

        fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
            None
        }

        fn lost_datagram(_: &()) -> Option<crate::datagram_loss::DatagramLoss> {
            None
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            DatagramSocket::local(self)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
        }
    }

    /// The streams of [`Dial`], each connect counted, one the other end refuses too.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    struct Connects(alloc::rc::Rc<core::cell::Cell<usize>>);

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    impl StreamDial for Connects {
        type Stream = Stream;
        type Listener = crate::stream_link::NoListen<Stream>;
        fn dial(&self, to: SocketAddr) -> Result<Stream, LinkOpenError> {
            self.0.set(self.0.get() + 1);
            Dial.dial(to)
        }
    }

    /// Links over [`Hosts`] and [`Connects`], lent one cell their links are placed in: the
    /// links, their cell, the datagram sockets bound and the streams connected.
    /// The stack writes each link whole in its holder's place and claims no cell of the session's
    /// table beside it, so a session's arena lays out none for its links. Turned red by a stack
    /// said to claim a cell for each link.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_lies_in_its_holders_place_and_takes_no_cell() {
        const {
            assert!(
                !<IpLinks<Hosts, Connects> as crate::session_drive::SessionLinks>::LINKS_TAKE_CELLS
            );
        }
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[allow(clippy::type_complexity)]
    fn hosts_links() -> (
        IpLinks<Hosts, Connects>,
        wz_session_core::byte_cells::LentByteCells,
        alloc::rc::Rc<core::cell::Cell<usize>>,
        alloc::rc::Rc<core::cell::Cell<usize>>,
    ) {
        use alloc::rc::Rc;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let (bound, connected) = (Rc::default(), Rc::default());
        let mut links = IpLinks::<Hosts, Connects>::in_net(
            Rc::clone(&bound),
            NODE,
            Connects(Rc::clone(&connected)),
        );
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
        (links, cells, bound, connected)
    }

    /// The plan of an endpoint opens the link of the carriage it names into the cell the session
    /// lent its links: a `udp/` one binds one datagram socket and connects nothing, a `tcp/` one
    /// connects one stream and binds nothing, at an address and at a host's. Turned red by a
    /// datagram plan that connects, a stream plan that binds a datagram socket, a host's address
    /// begun as another carriage's, or a link placed outside the cell.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_plan_of_each_carriage_opens_into_its_row() {
        use wz_session_core::link::LinkKind;

        /// The link a dial begun on `links` came to: the one made at once, or the answer of the
        /// dial under way, asked once.
        fn opened_of<L: SessionLinks>(
            _: &L,
            (made, begun): (Option<OpenedLink<L::Pump>>, crate::dial::Begun<L::Dial>),
        ) -> Option<Result<OpenedLink<L::Pump>, LinkOpenError>> {
            use crate::session_drive::PendingDial;
            match made {
                Some(opened) => Some(Ok(opened)),
                None => begun.pending?.poll(),
            }
        }

        for (endpoint, carriage, sockets) in [
            ("udp/10.0.0.1:7447", LinkKind::Udp, (1, 0)),
            ("udp/router.example:7447", LinkKind::Udp, (1, 0)),
            ("tcp/10.0.0.1:7447", LinkKind::Tcp, (0, 1)),
            ("tcp/router.example:7447", LinkKind::Tcp, (0, 1)),
        ] {
            let (links, cells, bound, connected) = hosts_links();
            let Ok(begun) = crate::dial::begin_held::<OneTask, _>(DialPeer::of(endpoint), &links)
            else {
                panic!("{endpoint} is begun");
            };
            let Some(Ok(opened)) = opened_of(&links, begun) else {
                panic!("{endpoint} is opened");
            };
            assert_eq!((bound.get(), connected.get()), sockets, "{endpoint}");
            assert_eq!(cells.in_use(), 1, "{endpoint}");
            let sink = opened.into_sink();
            assert_eq!(kind(&*sink), Some(carriage), "{endpoint}");
            assert_eq!(
                sink.link_endpoints()
                    .map(|ends| ends.dst.as_str().ends_with("/10.0.0.1:7447")),
                Some(true),
                "{endpoint}"
            );
            drop(sink);
            assert_eq!(
                cells.in_use(),
                0,
                "{endpoint}: its cell goes back with the link"
            );
        }
    }

    /// A host the resolver answers nothing for refuses the open with no socket made and no cell
    /// taken, and so does, for its cell, one whose one address the other end refuses, after the
    /// one connect. Turned red by a dial of an address no resolver wrote, or by a refusal that
    /// keeps the cell.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_resolve_that_answers_nothing_refuses_with_no_socket_left() {
        use wz_session_core::transport_refusal::Refusal;

        for (endpoint, connects) in [
            ("tcp/nowhere.example:7447", 0),
            ("udp/nowhere.example:7447", 0),
            ("tcp/router.example:9", 1),
        ] {
            let (links, cells, bound, connected) = hosts_links();
            assert!(
                matches!(
                    crate::dial::begin_held::<OneTask, _>(DialPeer::of(endpoint), &links),
                    Err(Refusal::Link(LinkOpenError::Refused))
                ),
                "{endpoint}"
            );
            assert_eq!((bound.get(), connected.get()), (0, connects), "{endpoint}");
            assert_eq!(cells.in_use(), 0, "{endpoint}");
        }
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

    /// Links are read and sent through as the stack's one type: a `udp/` dial is the stack's own
    /// link over its datagram flow and a `tcp/` one over its stream flow, each field where the
    /// variant's layout puts it, and the sink the session sends through owns the whole link the
    /// pump reads, whose sends each answer as the variant's. Turned red by a variant written under
    /// another tag, by a field written anywhere but `align_of` of it into the link, by a pump or a
    /// sink that reads the variant apart from the whole link, or by a send the link answers itself
    /// instead of passing to its variant.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn closed_links_are_read_as_the_stacks_one_type() {
        use crate::ip_link::NoLink;
        use crate::link_cells::CellRef;

        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).closed::<NoLink>();
        let datagram = links
            .open_initiator(Locator::udp(ROUTER))
            .expect("a datagram link");
        // SAFETY: the copy is read while the opened link, which holds its sink, lives.
        let whole = unsafe { datagram.pump().reference() };
        let LinkBody::Flow(flow) = &*whole else {
            panic!("a udp/ dial is the stack's own link");
        };
        assert!(flow.is_datagram(), "over a datagram socket");
        assert_eq!(
            core::ptr::from_ref(flow) as usize - CellRef::as_ptr(&whole) as usize,
            core::mem::align_of_val(flow),
            "the flow lies where the link's one tag puts it"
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
        let LinkBody::Flow(flow) = &*whole else {
            panic!("a tcp/ dial is the stack's own link");
        };
        assert!(!flow.is_datagram(), "over a stream");
        assert_eq!(
            core::ptr::from_ref(flow) as usize - CellRef::as_ptr(&whole) as usize,
            core::mem::align_of_val(flow)
        );
        assert!(core::ptr::eq(
            core::ptr::from_ref(&**stream.sink()),
            CellRef::as_ptr(&whole)
        ));
        assert!(
            BoxedLinkDriver::batch_length_prefixed(&**stream.sink()),
            "a send through the whole link answers as its stream variant"
        );
    }

    /// Links closed over owned handles hand each link's sink as its one owner and its pump as a
    /// reference that counts nothing: the pump reads the link the sink owns, its drop lets nothing
    /// go, and the sink's drop gives the link's cell back, once. Turned red by an owned set that
    /// counts its pump, or a sink that leaves its cell claimed.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn owned_links_are_given_back_by_their_sink_alone() {
        use crate::ip_link::NoLink;
        use crate::link_cells::CellRef;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).closed::<NoLink>();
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
    /// for both kinds: the place and length of a frame it lent, and that a frame of its ring may
    /// stay open and the ring has the memory for another. Turned red by a whole link that reads another
    /// store than its variant's, or a stream link whose stores are not the ones its own sends lend
    /// from.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_closed_link_answers_its_stores_as_its_variant() {
        use crate::ip_link::NoLink;

        let links = IpLinks::<Datagrams, Dial>::new(NODE, Dial).closed::<NoLink>();
        for at in [Locator::udp(ROUTER), Locator::tcp(ROUTER)] {
            let opened = links.open_initiator(at).expect("a link");
            // SAFETY: the copy is read while the opened link, which holds its sink, lives.
            let whole = unsafe { opened.pump().reference() };
            let lent = whole
                .tx_lend(1, Priority::DEFAULT)
                .expect("a frame the link lends");
            whole.tx_slot_abort(lent.grant.slot);
            let variant = match &*whole {
                LinkBody::Flow(flow) => flow.tx_lend(1, Priority::DEFAULT),
                LinkBody::Added(..) => panic!("a udp/ or tcp/ dial is the stack's own link"),
            };
            assert_eq!(
                variant,
                Some(lent),
                "the slot given back, its place and length, as the variant lends it"
            );
            #[cfg(feature = "session-unicast-accept")]
            {
                assert!(
                    whole.tx_slot_spare() && whole.tx_slot_claimable(),
                    "a flow's ring is its own memory, which no frame of its own reserves"
                );
                assert!(
                    !SessionDatagramLink::waits_for_buffer(&*whole),
                    "a buffer of the link's own is never waited for"
                );
            }
            whole.tx_slot_abort(lent.grant.slot);
        }
    }

    /// A link the stack's composer holds beside the stack's is held as the stack's one type, in a cell of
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

        use crate::link_storage::{copied_send, TxRegion};
        use crate::session_drive::HoldsLink;

        /// A link no stack opens: it sends each frame it is handed into what it saw, and counts its
        /// drops.
        struct Added {
            tx: TxRegion,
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

            fn recv_with(&self, _f: &mut dyn FnMut(&[u8])) -> bool {
                false
            }
        }

        impl BoxedLinkDriver for Added {
            fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
                copied_send(self, bytes, reliability, Priority::DEFAULT)
            }

            fn tx_lend(&self, want: usize, _priority: Priority) -> Option<TxLent> {
                self.tx.lend(want, 0)
            }

            fn tx_slot_send(
                &self,
                slot: TxSlot,
                start: usize,
                len: usize,
                _reliability: Reliability,
                _priority: Priority,
            ) -> LinkSendOutcome {
                self.tx
                    .send_now(slot, start, len, |frame| {
                        self.seen.borrow_mut().push(frame.to_vec());
                    })
                    .expect("the ring holds the frame");
                LinkSendOutcome::Sent
            }

            fn tx_slot_abort(&self, slot: TxSlot) {
                self.tx.abort(slot);
            }

            fn open_blocking(&self) {}

            fn close(&self, _: wz_session_core::link::CloseWait) {}

            fn link_mtu(&self) -> usize {
                1_234
            }
        }

        /// The stack's links, closed over the kind `Added`.
        type Closed = IpLinks<Datagrams, Dial, NoDial, NoGroups, OneTask, Added>;
        /// The one type those links are sent through.
        type Whole = IpLink<OneTask, IpSockets<Datagrams, Dial, NoDial, OneTask>, Added>;

        /// The two handles name the one type: the stack's links' sink and the added link's.
        fn one_type<K: ?Sized>(
            _stack: &crate::link_cells::CellOwner<K>,
            _added: &crate::link_cells::CellOwner<K>,
        ) {
        }

        let added = |seen: &Rc<RefCell<Vec<Vec<u8>>>>, drops: &Rc<Cell<u32>>| Added {
            tx: TxRegion::heap(1, 64),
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
        let (LinkBody::Added(field), offset) = (&*whole, core::mem::align_of::<Added>()) else {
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

    /// A stack places a wrapping stack's stream link (a `ws/` or a `unixpipe/` link) as its body's
    /// stream variant, in the one cell the sink of the stack's one type owns and its pump reads, and
    /// its owner drops the link once. Turned red by a placed link written under another tag (the
    /// added variant's, say), by a pump and a sink on two cells, or by a placed link its owner does
    /// not drop once.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_closed_set_places_a_wrapping_stacks_stream_as_its_stream_variant() {
        use alloc::rc::Rc;
        use core::cell::Cell;

        use crate::ip_link::NoLink;
        use crate::link_storage::{RxRegion, TxRegion};
        use crate::stream_link::link_over_in;

        /// The stream a wrapping stack's link runs over, which counts its drops.
        struct Counted(Stream, Rc<Cell<u32>>);

        impl Drop for Counted {
            fn drop(&mut self) {
                self.1.set(self.1.get() + 1);
            }
        }

        impl StreamSocket for Counted {
            type Error = ();
            type Carried = crate::erased_socket::Present;

            fn ends(&self) -> StreamEnds<'_> {
                self.0.ends()
            }
            fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
                self.0.write(bytes)
            }
            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }
            fn try_read_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<usize>, ()> {
                self.0.try_read_by(right, buf)
            }
            fn shutdown(&self) {
                self.0.shutdown();
            }
        }

        /// The stack's links, closed over no added kind, their place holding the counted stream
        /// as a composer of a wrapping stack states one that holds its streams.
        type Closed = IpLinks<
            Datagrams,
            Dial,
            NoDial,
            NoGroups,
            OneTask,
            NoLink,
            crate::erased_socket::OneOf<
                IpSockets<Datagrams, Dial, NoDial, OneTask>,
                crate::erased_socket::OneStream<Counted>,
            >,
        >;

        let drops = Rc::new(Cell::new(0));
        let body = |place: &mut dyn BodyPlace<<Closed as SessionLinks>::Body>| {
            <Closed as PlacesStream<OneTask>>::place(place, &None, true, |at| {
                let stream = Counted(Stream(ROUTER), Rc::clone(&drops));
                let rx = RxRegion::try_heap(64).expect("room on the heap");
                link_over_in(at, stream, rx, TxRegion::heap(1, 64))
                    .expect("the place holds the socket's type")
            })
        };
        let opened =
            <<Closed as SessionLinks>::Body as crate::session_drive::LinkBody>::made(&None, body)
                .expect("a heap cell");
        assert!(
            matches!(&**opened.sink(), LinkBody::Flow(flow) if !flow.is_datagram()),
            "the placed link is the stack's stream variant"
        );
        let at = core::ptr::from_ref(&**opened.sink());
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

        let mut links =
            IpLinks::<Datagrams, Dial>::new(NODE, Dial).closed::<crate::ip_link::NoLink>();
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
        use crate::atomic::AtomicBool;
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
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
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

    /// Every dial of a stack claims its link's buffers at one site, once its socket is made: while
    /// another link holds the only buffers of the tables the links were lent, a dial of a protocol
    /// they do not carry is refused as unsupported, for good, and a dial of one they carry as
    /// exhausted, a datagram's as it begins and a stream's as its stream is made, the connection
    /// it opened let go of; once that link is gone a datagram dial is made in its call and takes
    /// them. Turned red by a claim made before the protocol is checked
    /// or the connection made, by a dial path that does not claim from the tables,
    /// or by one that keeps the connection of a dial it refuses.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn every_dial_claims_its_buffers_at_one_site_after_its_protocol_is_checked() {
        use alloc::rc::Rc;
        use core::cell::Cell;

        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        /// The connections opened, and those of them let go of.
        #[derive(Clone, Default)]
        struct Counts(Rc<Cell<(u32, u32)>>);

        /// A connection that counts its end.
        struct Open(Stream, Counts);

        impl Drop for Open {
            fn drop(&mut self) {
                let Counts(counts) = &self.1;
                let (opened, ended) = counts.get();
                counts.set((opened, ended + 1));
            }
        }

        impl StreamSocket for Open {
            type Error = ();
            type Carried = crate::erased_socket::Present;

            fn ends(&self) -> StreamEnds<'_> {
                self.0.ends().speaking(LinkProto::Tls)
            }
            fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
                self.0.write(bytes)
            }
            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }
            fn try_read_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<usize>, ()> {
                self.0.try_read_by(right, buf)
            }
            fn shutdown(&self) {
                self.0.shutdown();
            }
        }

        impl StreamDial for Counts {
            type Stream = Open;
            type Listener = crate::stream_link::NoListen<Open>;
            fn dial(&self, to: SocketAddr) -> Result<Open, LinkOpenError> {
                let stream = Dial.dial(to)?;
                let (opened, ended) = self.0.get();
                self.0.set((opened + 1, ended));
                Ok(Open(stream, self.clone()))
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
        let mut links = IpLinks::<Datagrams, Dial>::new(NODE, Dial);
        links.lend_buffers(Some(tables));
        let held = links
            .open_initiator(Locator::tcp(ROUTER))
            .expect("a stream link over the tables' buffers");
        assert_eq!(tables.in_use(), 1);
        assert!(
            matches!(
                links.begin_initiator(Locator::tls(ROUTER)),
                Err(LinkOpenError::Unsupported)
            ),
            "an uncarried protocol is refused before any claim"
        );
        assert!(
            matches!(
                links.begin_initiator(Locator::udp(ROUTER)),
                Err(LinkOpenError::Exhausted)
            ),
            "a datagram dial past the tables is refused as it begins"
        );
        let mut stream = links
            .begin_initiator(Locator::tcp(ROUTER))
            .expect("a stream dial begins with no buffers");
        assert!(
            matches!(stream.poll(), Some(Err(LinkOpenError::Exhausted))),
            "a stream made past the tables is refused"
        );
        assert!(
            matches!(
                links.begin_initiator(Locator::tcp(refusing())),
                Err(LinkOpenError::Refused)
            ),
            "the connection is asked for before the buffers"
        );
        let counts = Counts::default();
        let mut counted = IpLinks::<Datagrams, Dial>::new(NODE, Dial).with_tls(counts.clone());
        counted.lend_buffers(Some(tables));
        let mut past = counted
            .begin_initiator(Locator::tls(ROUTER))
            .expect("a stream dial begins with no buffers");
        assert!(matches!(past.poll(), Some(Err(LinkOpenError::Exhausted))));
        assert_eq!(
            counts.0.get(),
            (1, 1),
            "the connection opened for it is let go of"
        );
        drop(held);
        assert_eq!(tables.in_use(), 0);
        let mut datagram = links
            .begin_initiator(Locator::udp(ROUTER))
            .expect("a datagram dial once the buffers are back");
        assert_eq!(tables.in_use(), 1, "a datagram dial claims as it begins");
        assert!(
            matches!(datagram.poll(), Some(Ok(_))),
            "a datagram dial is made in its call"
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
        use alloc::collections::VecDeque;
        use alloc::rc::Rc;
        use alloc::vec;
        use alloc::vec::Vec;
        use core::cell::{Cell, RefCell};

        type Queue = Rc<RefCell<VecDeque<(Vec<u8>, SocketAddr)>>>;
        type Sent = Rc<RefCell<Vec<(SocketAddr, Vec<u8>)>>>;

        /// A socket that hands out what the test queued, in order, keeps what it sends, and counts
        /// its receives, each of which a host's socket makes as one system call.
        struct Inbox {
            queued: Queue,
            sent: Sent,
            recvs: Rc<Cell<usize>>,
        }

        impl DatagramSocket for Inbox {
            type Error = ();
            type Carried = crate::erased_socket::Present;
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            type Waits = crate::session_drive::NoWaits;
            type Net = ();

            fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
                Ok(Self {
                    queued: Queue::default(),
                    sent: Sent::default(),
                    recvs: Rc::default(),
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
            fn recv_waiting_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<Received>, ()> {
                self.try_recv_by(right, buf)
            }
            // A socket a wait may name, as a host's is.
            fn input_wait(&self) -> Option<WaitOn> {
                Some(WaitOn::Socket(7))
            }
            fn try_recv_by(
                &self,
                _right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<Received>, ()> {
                self.recvs.set(self.recvs.get() + 1);
                Ok(self.queued.borrow_mut().pop_front().map(|(bytes, from)| {
                    buf[..bytes.len()].copy_from_slice(&bytes);
                    Received::whole(bytes.len(), from)
                }))
            }

            fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
                None
            }

            fn lost_datagram(_: &()) -> Option<crate::datagram_loss::DatagramLoss> {
                None
            }

            fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
                DatagramSocket::local(self)
            }

            fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
                false
            }
        }

        const LISTENING: SocketAddr = SocketAddr::new(NODE, 7447);
        const PEER_A: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)), 50_001);
        const PEER_B: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 8)), 50_002);
        /// An `InitSyn` header and a byte: what opens a session.
        const SYN: &[u8] = &[0x01, 0x09];

        /// The port the tests open links with, its links' sockets placed as its stack states.
        type Port = DatagramPort<Inbox, IpSockets<Inbox, NoDial, NoDial, OneTask>, OneTask, NoLink>;

        /// The links the port opens, as they are handed to their sessions.
        type Pump = IpPump<OneTask, IpSockets<Inbox, NoDial, NoDial, OneTask>>;

        /// A listener over a fresh [`Inbox`], with the queue the test fills and what was sent:
        /// counted for one task and held by their sinks, as the links it opens (`IpPump`)
        /// are, its port over rows of two peers and slots enough for one peer's whole backlog beside
        /// the slot read into.
        fn listener() -> (Port, Queue, Sent) {
            let (listener, queued, sent, _) = counted_listener();
            (listener, queued, sent)
        }

        /// [`listener`], with the count of its socket's receives.
        fn counted_listener() -> (Port, Queue, Sent, Rc<Cell<usize>>) {
            let queued = Queue::default();
            let sent = Sent::default();
            let recvs = Rc::<Cell<usize>>::default();
            let socket = Inbox {
                queued: Rc::clone(&queued),
                sent: Rc::clone(&sent),
                recvs: Rc::clone(&recvs),
            };
            let (ports, _slots) =
                crate::udp_link::leaked_ports(2, crate::udp_link::PORT_PEER_BACKLOG + 2, 64);
            let port = UdpPort::new(socket, Some(ports)).expect("a book and a slot to read into");
            let listener = DatagramPort {
                port: CellRc::try_on_heap(port).expect("the heap has room"),
                shape: LinkShape::default(),
                added: core::marker::PhantomData,
            };
            (listener, queued, sent, recvs)
        }

        /// A udp port with no source waiting in its book is asked once a wait finds its socket
        /// ready, so the steps whose waits found nothing read its socket not once: the session
        /// asks such a port on no step a wait found nothing (`LinkSupervisor::accept_at`), which
        /// these steps follow. CONTROL: the same port asked at every step, as it was before it
        /// answered it is asked when ready, makes one receive at each step, the count the steps
        /// save. Each receive of the socket is one system call on a host, so the count is that of
        /// the calls. Turned red by a port that answers it is asked at every step with nothing
        /// waiting (`DatagramPort::asked_when_ready`), or by an ask that makes no receive.
        #[test]
        fn an_idle_udp_port_reads_its_socket_on_no_step_a_wait_found_nothing() {
            const STEPS: usize = 8;
            let (listener, _queued, _sent, recvs) = counted_listener();
            for _ in 0..STEPS {
                if !listener.asked_when_ready() {
                    assert!(matches!(listener.accepted(), Ok(None)), "nothing queued");
                }
            }
            assert_eq!(recvs.get(), 0, "no receive in {STEPS} idle steps");
            for _ in 0..STEPS {
                assert!(matches!(listener.accepted(), Ok(None)), "nothing queued");
            }
            assert_eq!(
                recvs.get(),
                STEPS,
                "CONTROL: one receive at each of {STEPS} steps that ask the port"
            );
        }

        /// Everything `link` reads now, a datagram at a time.
        fn read_all(link: &OpenedLink<Pump>) -> Vec<Vec<u8>> {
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
            assert!(listener.accepted().expect("a readable port").is_none());
            for (bytes, from) in [
                (SYN, PEER_A),
                (SYN, PEER_B),
                (&[0x05, 0xa1][..], PEER_A),
                (&[0x05, 0xb1][..], PEER_B),
            ] {
                queued.borrow_mut().push_back((bytes.to_vec(), from));
            }
            let a = listener
                .accepted()
                .expect("a readable port")
                .expect("A's link");
            let b = listener
                .accepted()
                .expect("a readable port")
                .expect("B's link");
            assert!(
                listener.accepted().expect("a readable port").is_none(),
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

        /// A new source whose `InitSyn` a peer's link read off the socket it shares with the port
        /// waits in the port's book, where no wait on the socket finds it: until the listener's
        /// take finds none, the port names no wait and is asked at every step, and the peer's link
        /// waits as a link waits for a buffer, which its owner's next wait reads off the link's row. CONTROL: before the source came and once it is taken, the port names
        /// its socket and is asked once a wait finds it, and the link waits for nothing. Turned red
        /// by a port that names its socket while a source waits (`DatagramPort::input_wait`), one
        /// that does not tell its links' socket meanwhile (`DatagramPort::links_wait`), one
        /// asked only when ready meanwhile (`DatagramPort::asked_when_ready`), or a link that does
        /// not wait for the port (`StreamFlow::waits_for_buffer`).
        #[cfg(feature = "session-unicast-accept")]
        #[test]
        fn a_source_a_peers_link_read_waits_for_the_port_that_names_no_wait() {
            let (listener, queued, _sent) = listener();
            queued.borrow_mut().push_back((SYN.to_vec(), PEER_A));
            let a = listener
                .accepted()
                .expect("a readable port")
                .expect("A's link");
            assert!(listener.accepted().expect("a readable port").is_none());
            assert_eq!(read_all(&a), [SYN.to_vec()], "A's own InitSyn");
            let on = listener.input_wait();
            assert!(on.is_some(), "CONTROL: the port names its socket");
            assert!(
                listener.asked_when_ready(),
                "CONTROL: asked once a wait finds it ready"
            );
            assert!(
                !a.pump().waits_for_buffer(),
                "CONTROL: A's link waits for nothing"
            );

            queued.borrow_mut().push_back((SYN.to_vec(), PEER_B));
            assert!(
                read_all(&a).is_empty(),
                "A's read takes B's InitSyn off the socket and does not read it"
            );
            assert_eq!(
                listener.input_wait(),
                None,
                "no wait on the socket finds B's source"
            );
            assert_eq!(
                listener.links_wait(),
                on,
                "the socket its links read is the port's all the same"
            );
            assert!(
                !listener.asked_when_ready(),
                "the port is asked at every step"
            );
            assert!(
                a.pump().waits_for_buffer(),
                "A's link waits for the port to take B"
            );

            let b = listener
                .accepted()
                .expect("a readable port")
                .expect("B's link");
            assert!(
                listener.accepted().expect("a readable port").is_none(),
                "a take that finds none"
            );
            assert_eq!(listener.input_wait(), on, "the port names its socket again");
            assert!(listener.asked_when_ready());
            assert!(!a.pump().waits_for_buffer(), "A's link waits for nothing");
            assert!(!b.pump().waits_for_buffer());
        }

        /// A datagram from a source with no link that opens no session is dropped and counted, and
        /// a link that is let go of frees its source: what it sends next is a stray until its next
        /// `InitSyn`, which opens a new link.
        #[test]
        fn a_stray_opens_no_link_and_a_link_let_go_of_frees_its_source() {
            let (listener, queued, _sent) = listener();
            queued.borrow_mut().push_back((vec![0x05, 0xc1], PEER_A));
            assert!(listener.accepted().expect("a readable port").is_none());
            assert_eq!(listener.port.strays(), 1);

            queued.borrow_mut().push_back((SYN.to_vec(), PEER_A));
            let a = listener
                .accepted()
                .expect("a readable port")
                .expect("A's link");
            drop(a);
            queued.borrow_mut().push_back((vec![0x05, 0xa2], PEER_A));
            assert!(listener.accepted().expect("a readable port").is_none());
            assert_eq!(
                listener.port.strays(),
                2,
                "the source of a link let go of is no peer of the port"
            );

            queued.borrow_mut().push_back((SYN.to_vec(), PEER_A));
            let again = listener
                .accepted()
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
                .accepted()
                .expect("a readable port")
                .expect("A's link");
            for n in 0..crate::udp_link::PORT_PEER_BACKLOG {
                queued.borrow_mut().push_back((vec![0x05, n as u8], PEER_A));
            }
            assert!(listener.accepted().expect("a readable port").is_none());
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
                .accepted()
                .expect("a readable port")
                .expect("A's link");
            assert_eq!(a.sink().link_rx_capacity(), rx_len, "the tables' buffer");
            assert_eq!(tables.in_use(), 1);
            assert!(matches!(listener.accepted(), Err(LinkOpenError::Exhausted)));
            drop(a);
            assert_eq!(tables.in_use(), 0);
            queued.borrow_mut().push_back((SYN.to_vec(), PEER_B));
            let b = listener
                .accepted()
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
    /// only once a wait found it ready, a `udp/` one is bound where its datagram socket chose and,
    /// with no source waiting in its book, asked once a wait found its socket ready too. Turned
    /// red by an arm of `on_port` that answers for another variant.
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
            fn accept(&self, _: &mut Option<Stream>) -> Taken {
                Taken::Nothing
            }
        }

        impl StreamDial for Ports {
            type Stream = Stream;
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            type Listener = Queue;
            fn dial(&self, to: SocketAddr) -> Result<Stream, LinkOpenError> {
                Ok(Stream(to))
            }
            fn listen(&self, _at: SocketAddr) -> Result<Queue, LinkOpenError> {
                Ok(Queue)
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
        assert!(matches!(tcp, LinkPort::Stream(_)));
        assert_eq!(tcp.local(), Locator::tcp(SocketAddr::new(NODE, 7447)));
        assert!(tcp.asked_when_ready(), "a stream port is asked when ready");
        assert!(
            !tcp.accept_may_start_work(),
            "a plain stream port's accept leaves nothing under way"
        );
        assert!(matches!(tcp.accepted(), Ok(None)), "no connection queued");
        let udp = links
            .open_listener(Locator::udp(SocketAddr::new(NODE, 0)))
            .unwrap_or_else(|_| panic!("a datagram port"));
        assert!(matches!(udp, LinkPort::Datagram(_)));
        assert_eq!(udp.local(), Locator::udp(SocketAddr::new(NODE, 40_001)));
        assert!(
            udp.asked_when_ready(),
            "a datagram port with no source waiting is asked when ready"
        );
        assert!(
            !udp.accept_may_start_work(),
            "a datagram port's accept leaves nothing a next accept does not take"
        );
    }
    /// A stream port's listener whose connections are secure channels, as far as the stack sees
    /// one: [`Listener`]'s connections, each naming itself `tls/`.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    struct ChannelListener(Listener);

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    impl StreamListen for ChannelListener {
        type Stream = Channel;
        fn local(&self) -> SocketAddr {
            self.0.local()
        }
        fn accept(&self, into: &mut Option<Channel>) -> Taken {
            let mut stream = None;
            let taken = self.0.accept(&mut stream);
            if let Some(stream) = stream {
                *into = Some(Channel(stream));
            }
            taken
        }
        // As a secure channel's whose handshake is under way.
        #[cfg(feature = "secure-stream")]
        fn asked_when_ready(&self) -> bool {
            false
        }
    }

    /// A dial whose port queues two plain connections.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    struct QueuedStreams;

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    impl StreamDial for QueuedStreams {
        type Stream = Stream;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Listener = Listener;
        fn dial(&self, to: SocketAddr) -> Result<Stream, LinkOpenError> {
            Dial.dial(to)
        }
        fn listen(&self, _at: SocketAddr) -> Result<Listener, LinkOpenError> {
            Ok(Listener::with_waiting(2))
        }
    }

    /// A secure channel's dial whose port queues two channels.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    struct QueuedChannels;

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    impl StreamDial for QueuedChannels {
        type Stream = Channel;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Listener = ChannelListener;
        fn dial(&self, to: SocketAddr) -> Result<Channel, LinkOpenError> {
            ChannelDial.dial(to)
        }
        fn listen(&self, _at: SocketAddr) -> Result<ChannelListener, LinkOpenError> {
            Ok(ChannelListener(Listener::with_waiting(2)))
        }
    }

    /// A `tcp/` and a `tls/` port of one stack are one port type over the stream of each: each
    /// is bound where its listener is and names its own protocol, the plain one is asked for a
    /// connection once a wait found it ready and the secure one, whose accept runs the channel's
    /// steps, at every step while its listener says one is under way; each accepted connection is
    /// the stream link of its port's protocol (the channel's with the key its peer proved); a
    /// connection the session's tables have no buffers left for is taken off its port, refused and
    /// not left queued, and the next one is accepted once a link gives its buffers back. Turned
    /// red by a port that answers the protocol of another (`StreamPort::local`,
    /// `asked_when_ready`), or an accept that claims the buffers before it takes the connection
    /// off the port.
    /// A stack whose dial sizes no socket refuses to listen on a `tcp/` or `tls/` endpoint that
    /// states a buffer, handing the text to the dial and the channel it listens over, and listens
    /// on one that states none. Turned red by a stack that listens with `StreamDial::listen`,
    /// which drops the endpoint.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "stream-socket-buffers"
    ))]
    #[test]
    fn a_port_over_a_dial_that_sizes_nothing_refuses_a_stated_buffer() {
        let links =
            IpLinks::<Datagrams, QueuedStreams>::new(NODE, QueuedStreams).with_tls(QueuedChannels);
        assert!(matches!(
            links.open_listener_for(Locator::tcp(LISTENING), "tcp/127.0.0.1:7447#so_rcvbuf=1"),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(matches!(
            links.open_listener_for(Locator::tls(LISTENING), "tls/127.0.0.1:7447#so_sndbuf=1"),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(
            links
                .open_listener_for(Locator::tcp(LISTENING), "tcp/127.0.0.1:7447")
                .is_ok(),
            "CONTROL: a port whose endpoint states no buffer"
        );
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_stream_port_accepts_the_link_of_the_protocol_its_locator_names() {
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
        let mut links =
            IpLinks::<Datagrams, QueuedStreams>::new(NODE, QueuedStreams).with_tls(QueuedChannels);
        links.lend_buffers(Some(tables));

        let tcp = links
            .open_listener(Locator::tcp(LISTENING))
            .unwrap_or_else(|_| panic!("a plain stream port"));
        let tls = links
            .open_listener(Locator::tls(LISTENING))
            .unwrap_or_else(|_| panic!("a secure channel's port"));
        assert_eq!(tcp.local(), Locator::tcp(LISTENING));
        assert_eq!(tls.local(), Locator::tls(LISTENING));
        assert!(tcp.asked_when_ready(), "a plain port is asked when ready");
        assert!(
            !tcp.accept_may_start_work(),
            "a plain port's accept leaves nothing under way"
        );
        assert_eq!(
            tls.accept_may_start_work(),
            cfg!(feature = "secure-stream"),
            "a secure port's accept begins handshakes, where the build links a channel"
        );
        assert!(
            !tls.asked_when_ready(),
            "a secure port answers as its listener, whose handshake is under way"
        );

        let plain = tcp
            .accepted()
            .expect("the port is sound")
            .expect("a connection waited")
            .into_sink();
        assert_eq!(kind(&*plain), Some(wz_session_core::link::LinkKind::Tcp));
        assert_eq!(
            plain
                .link_endpoints()
                .as_ref()
                .map(|ends| ends.dst.as_str()),
            Some("tcp/10.0.0.7:52000")
        );
        assert_eq!(tables.in_use(), 1, "the link holds the one buffer pair");
        assert!(
            matches!(tls.accepted(), Err(LinkOpenError::Exhausted)),
            "no buffers are left for the channel"
        );
        drop(plain);
        assert_eq!(tables.in_use(), 0, "the link gave its buffers back");

        let secure = tls
            .accepted()
            .expect("the port is sound")
            .expect("the second channel waited, the refused one was not left queued")
            .into_sink();
        assert_eq!(kind(&*secure), Some(wz_session_core::link::LinkKind::Tls));
        assert_eq!(
            secure
                .link_endpoints()
                .as_ref()
                .map(|ends| ends.dst.as_str()),
            Some("tls/10.0.0.7:52000")
        );
        assert_eq!(secure.peer_credential_zid(), Some(PROVEN));
        drop(secure);
        assert!(
            matches!(tls.accepted(), Ok(None)),
            "both channels were taken off the port"
        );
    }
}
