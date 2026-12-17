// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over a DTLS session (`dtls/`), and the stack that opens it beside the links
//! of another.
//!
//! DTLS gives any protocol over datagrams the protection TLS gives one over a stream: the
//! session's batches cross it as they cross a `udp/` link, one datagram each, sealed as one
//! record each, and the link adds no message, field or rule of its own. A host supplies a
//! [`DtlsOpen`]: it dials over its own UDP sockets and runs each session's handshake, and binds
//! the socket a port listens on, which keeps a session of each peer and hands every datagram up
//! opened, from the address it came from. The rest is here, written once: a dial asked again until
//! its handshake is done, its link placed by the stack the DTLS links wrap as one of its datagram
//! links ([`PlacesStream`]), and a port the wrapped stack listens with over the host's socket
//! ([`ListensOver`]), its peers told apart as a `udp/` port's are. What a link over such a socket
//! reports and the frame one record carries are the socket's to state
//! ([`DatagramSocket::LINK`]).

use core::marker::PhantomData;
use core::net::SocketAddr;

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::erased_socket::HoldsSocket;
use crate::ip_link::{ListensOver, PlacesStream, WrappedShape};
use crate::ip_stack::HoldsDatagram;
use crate::link_cells::{CellRc, CountKind, OneTask};
use crate::session_drive::{
    BodyPlace, DialBegun, ListenerBeside, Locator, PendingDial, SessionLinks, WaitOn,
};
use crate::stream_link::{DialPeer, StreamFlow};
use crate::udp_link::{DatagramSocket, UdpPort};

/// How a stack opens the DTLS sessions its `dtls/` links run over: a value the stack holds.
pub trait DtlsOpen {
    /// The socket of a dial: datagrams to and from one peer, each a record of one session with it,
    /// whose handshake [`Self::connected`] steps.
    type Session: DatagramSocket + 'static;

    /// The socket a port listens on: the datagrams of every peer it holds a session with, each
    /// handed up opened, from the address it came from, and each sent sealed by the session of the
    /// address it goes to. A datagram of a handshake never reaches its reader.
    type Port: DatagramSocket + 'static;

    /// Begin a session with the peer at `at` under the keys of the endpoint `peer` names: the
    /// session, whose handshake [`Self::connected`] steps. [`LinkOpenError::Unsupported`] when the
    /// endpoint has no keys; [`LinkOpenError::Exhausted`] when the host had no socket or memory.
    fn dial(&self, at: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Session, LinkOpenError>;

    /// Step the handshake of `session` without waiting: `Ok(true)` once it is done, `Ok(false)`
    /// while it is under way, [`LinkOpenError::Refused`] once the peer refused it or proved
    /// other keys, or the host's bound on it passed.
    fn connected(session: &Self::Session) -> Result<bool, LinkOpenError>;

    /// Bind the socket of a port at `at`, whose sessions prove the keys of the endpoint listened
    /// on there. [`LinkOpenError::AddressInUse`] when another socket holds the address;
    /// [`LinkOpenError::Unsupported`] when the endpoint has no keys.
    fn listen(&self, at: SocketAddr) -> Result<Self::Port, LinkOpenError>;
}

/// A `dtls/` dial: the session being made, asked until its handshake is done. Its link is placed
/// by the stack `T` the DTLS links wrap.
pub struct DtlsDial<O: DtlsOpen, T, N: CountKind = OneTask> {
    session: Option<O::Session>,
    peer: SocketAddr,
    shape: WrappedShape<N>,
    placing: PhantomData<fn() -> T>,
}

impl<O: DtlsOpen, T: PlacesStream<N>, N: CountKind> PendingDial<T::Body, N> for DtlsDial<O, T, N>
where
    <N as CountKind>::Flag: HoldsSocket<O::Session>,
{
    /// The link once the handshake is done, written in `place`; the refusal once it failed;
    /// `None` while it is under way, and after it has answered.
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        match O::connected(self.session.as_ref()?) {
            Ok(false) => None,
            Err(refused) => {
                self.session = None;
                Some(Err(refused))
            }
            Ok(true) => {
                let session = self.session.take()?;
                Some(self.shape.datagram_link::<_, T>(session, self.peer, place))
            }
        }
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }

    // The handshake reads the dial's own socket and keeps a timer for its lost flights, so the
    // dial wakes its owner by both and is asked at no pace of its own.
    fn input_wait(&self) -> Option<WaitOn> {
        self.session.as_ref()?.input_wait()
    }

    fn step_due_ms(&self) -> Option<u64> {
        self.session.as_ref()?.step_due_ms()
    }

    const NAMES_ANSWER: bool = true;
}

/// A dial of [`DtlsLinks`]: the stack's, or a DTLS one.
// Held by value in its face's row of the dials, as `ip_stack::LinkDial` is: not boxed.
#[allow(clippy::large_enum_variant)]
pub enum DtlsLinksDial<D, O: DtlsOpen, T, N: CountKind = OneTask> {
    /// A dial of the stack the DTLS links stand beside.
    Links(D),
    /// A `dtls/` dial.
    Dtls(DtlsDial<O, T, N>),
}

impl<D, O, T, N> PendingDial<T::Body, N> for DtlsLinksDial<D, O, T, N>
where
    D: PendingDial<T::Body, N>,
    O: DtlsOpen,
    <N as CountKind>::Flag: HoldsSocket<O::Session>,
    T: PlacesStream<N>,
    N: CountKind,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        match self {
            Self::Links(dial) => dial.poll_in(place),
            Self::Dtls(dial) => dial.poll_in(place),
        }
    }

    fn link_cells(&self) -> N::Cells {
        match self {
            Self::Links(dial) => dial.link_cells(),
            Self::Dtls(dial) => dial.link_cells(),
        }
    }

    fn answered_between_steps(&self) -> bool {
        match self {
            Self::Links(dial) => dial.answered_between_steps(),
            Self::Dtls(dial) => dial.answered_between_steps(),
        }
    }

    fn answer_wait(&self) -> Option<WaitOn> {
        match self {
            Self::Links(dial) => dial.answer_wait(),
            Self::Dtls(dial) => dial.answer_wait(),
        }
    }

    fn input_wait(&self) -> Option<WaitOn> {
        match self {
            Self::Links(dial) => dial.input_wait(),
            Self::Dtls(dial) => dial.input_wait(),
        }
    }

    fn step_due_ms(&self) -> Option<u64> {
        match self {
            Self::Links(dial) => dial.step_due_ms(),
            Self::Dtls(dial) => dial.step_due_ms(),
        }
    }

    // A DTLS dial names the input and the timer of its handshake.
    const NAMES_ANSWER: bool = true;
}

/// The links of the stack `S` and DTLS links beside them, over the sessions `O` makes: a
/// `dtls/` locator is dialled and listened on here, any other is the stack's. DTLS links take
/// their buffers and cells from what the session lends the stack, are placed by the stack as its
/// own datagram links ([`PlacesStream`]), and a port's peers are told apart by the stack's port
/// ([`ListensOver`]). `N` is how the sessions they serve count the handles on a link, as `S`'s
/// sessions do.
pub struct DtlsLinks<S, O, N: CountKind = OneTask> {
    links: S,
    opener: O,
    shape: WrappedShape<N>,
}

impl<S, O: DtlsOpen> DtlsLinks<S, O> {
    /// The links of `links`, and DTLS links over the sessions `opener` makes.
    pub fn new(links: S, opener: O) -> Self {
        Self {
            links,
            opener,
            shape: WrappedShape::default(),
        }
    }
}

impl<S, O: DtlsOpen, N: CountKind> DtlsLinks<S, O, N> {
    /// The same links, for sessions that count the handles on a link as `M` does, over `links`,
    /// the stack's links counted so: asked before a session is opened over them, which is when it
    /// lends them its cells.
    pub fn counted_by<M: CountKind, T>(self, links: T) -> DtlsLinks<T, O, M> {
        DtlsLinks {
            links,
            opener: self.opener,
            shape: self.shape.counted_by(),
        }
    }

    /// DTLS links whose owner waits for their input, as the stack's links that are told so.
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.shape.owner_waits = true;
        self
    }

    /// DTLS links that lend the session `slots` buffers of `bytes` each to encode its frames into.
    #[must_use]
    pub fn with_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx_slots = slots;
        self.shape.tx_capacity = bytes;
        self
    }
}

impl<S, O, N: CountKind> SessionLinks<N> for DtlsLinks<S, O, N>
where
    S: ListensOver<N> + 'static,
    O: DtlsOpen + 'static,
    <N as CountKind>::Flag: HoldsSocket<O::Session> + HoldsDatagram<O::Port, N>,
{
    // A DTLS link is one of the wrapped stack's own datagram links, placed by it.
    type Body = S::Body;

    type Pump = S::Pump;

    type Dial = DtlsLinksDial<S::Dial, O, S, N>;

    // The groups of the stack these links wrap, which joins every group they are asked for.
    type Group = S::Group;

    type Listener = ListenerBeside<S::Listener, S::PortOver<O::Port>>;

    const IPV6: bool = S::IPV6;

    // A `dtls/` link is a datagram link over the host's sockets, beside the wrapped stack's own.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = S::DATAGRAMS_HOLD
        && <O::Session as DatagramSocket>::HOLDS
        && <O::Port as DatagramSocket>::HOLDS;

    // The groups are the wrapped stack's.
    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = S::GROUPS_HOLD;

    // A name is resolved by the network the stack's IP links are opened on, a `dtls/` one's too.
    const RESOLVES: bool = S::RESOLVES;

    fn resolve(
        &self,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [core::net::SocketAddr],
    ) -> usize {
        self.links.resolve(name, found)
    }

    fn resolves(&self) -> bool {
        self.links.resolves()
    }

    type Waits = S::Waits;

    fn waits(&self) -> S::Waits {
        self.links.waits()
    }

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        self.links.open_acceptor_in(port, place)
    }

    // A DTLS link is made by its handshake, which runs on the session's turns: only a dial begun
    // and asked again there waits for it (`Self::begin_initiator_in`). An open that is not asked
    // again would hold its caller's thread for the whole handshake, so it is refused, and no
    // session is begun for it.
    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_dtls() {
            Some(_) => Err(LinkOpenError::Unsupported),
            None => self.links.open_initiator_in(to, place),
        }
    }

    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.shape.lent = tables;
        self.links.lend_buffers(tables);
    }

    // A DTLS link is a cell of the stack's own link type; a `dtls/` port takes a cell of the
    // links' table as the stack's `udp/` port does, over the host's socket.
    const LINK_CELL_BYTES: usize = match S::LINK_CELL_BYTES {
        0 => 0,
        links => crate::link_cells::larger_cell(
            links,
            CellRc::<UdpPort<O::Port, N::Shared, N::Ports>, N::Shared>::cell_bytes_of(),
        ),
    };

    fn lend_cells(&mut self, cells: N::Cells) {
        self.shape.cells = cells;
        self.links.lend_cells(cells);
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }

    // The table of queues, where the stack it wraps keeps one.
    #[cfg(feature = "app-link")]
    const PROGRAM_QUEUES: bool = S::PROGRAM_QUEUES;

    #[cfg(feature = "app-link")]
    fn program_queues(&self) -> bool {
        self.links.program_queues()
    }

    #[cfg(feature = "app-link")]
    fn lend_program_queues(&mut self, queues: crate::session_drive::LentRows) {
        self.links.lend_program_queues(queues);
    }

    // A `dtls/` dial is the stack's own; the IP links it wraps are told.
    #[cfg(feature = "dial-in-flight")]
    fn dial_in_flight(&mut self, in_flight: bool) {
        self.links.dial_in_flight(in_flight);
    }

    fn hold_dials_to(&mut self, wait_ms: u64) {
        self.links.hold_dials_to(wait_ms);
    }

    // A DTLS link is a datagram link, which reads no handshake through; the links it wraps are
    // told.
    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        self.links.read_handshakes_through(through);
    }

    // The stack's own links and the IP links it wraps are held alike.
    #[cfg(feature = "link-interfaces")]
    fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        self.shape.interfaces = bounds;
        self.links.hold_interfaces_to(bounds);
    }

    // A dial the wrapped stack plans reads its endpoint as that stack was told.
    #[cfg(feature = "dial-address-reader")]
    fn read_dial_addresses(&mut self, reads: bool) {
        self.links.read_dial_addresses(reads);
    }

    #[cfg(feature = "dial-address-reader")]
    fn reads_dial_addresses(&self) -> bool {
        self.links.reads_dial_addresses()
    }

    // A `dtls/` port reads into what the stack's ports are given, as a `udp/` port does.
    fn lend_ports(&mut self, ports: N::Ports) -> Result<(), usize> {
        self.links.lend_ports(ports)
    }

    fn lend_groups(&mut self, groups: N::Groups) {
        self.links.lend_groups(groups);
    }

    // The links it wraps, whose work a wait on their input may not find.
    #[cfg(feature = "quic")]
    fn wake_on_progress(&mut self, waker: &core::task::Waker) {
        self.links.wake_on_progress(waker);
    }

    fn begin_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<DialBegun<Self::Dial>, LinkOpenError> {
        self.begin_initiator_for(to, DialPeer::NONE, place)
    }

    // A `dtls/` dial proves the keys of the endpoint it dials, found by `peer`.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<DialBegun<Self::Dial>, LinkOpenError> {
        match to.as_dtls() {
            Some(at) => Ok(DialBegun::Pending(DtlsLinksDial::Dtls(DtlsDial {
                session: Some(self.opener.dial(at.at, peer)?),
                peer: at.at,
                shape: self.shape,
                placing: PhantomData,
            }))),
            None => self
                .links
                .begin_initiator_for(to, peer, place)
                .map(|begun| begun.map(DtlsLinksDial::Links)),
        }
    }

    // The stack beside is handed the text its stream may be sized by; a `dtls/` endpoint's keys
    // are the host's, read where it binds the port.
    #[cfg(feature = "stream-socket-buffers")]
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
    ) -> Result<Self::Listener, LinkOpenError> {
        if at.as_dtls().is_some() {
            return self.open_listener(at);
        }
        self.links
            .open_listener_for(at, endpoint)
            .map(ListenerBeside::Stack)
    }

    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        let Some(at) = at.as_dtls() else {
            return self.links.open_listener(at).map(ListenerBeside::Stack);
        };
        self.links
            .port_over(|| self.opener.listen(at.at))
            .map(ListenerBeside::Own)
    }

    fn open_group(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
    ) -> Result<crate::group_transport::GroupHalves<S::Group>, LinkOpenError> {
        self.links.open_group(endpoint, group, options)
    }
}

/// The stream links a stack wrapping these makes are placed by the stack these wrap, as these
/// place their own.
impl<S, O, N> PlacesStream<N> for DtlsLinks<S, O, N>
where
    S: ListensOver<N> + 'static,
    O: DtlsOpen + 'static,
    <N as CountKind>::Flag: HoldsSocket<O::Session> + HoldsDatagram<O::Port, N>,
    N: CountKind,
{
    type Place = S::Place;

    fn place(
        place: &mut dyn BodyPlace<S::Body>,
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(
            &mut core::mem::MaybeUninit<StreamFlow<S::Place, N::Flag>>,
        ) -> &mut StreamFlow<S::Place, N::Flag>,
    ) -> Result<(), LinkOpenError> {
        S::place(place, cells, fits, make)
    }
}

#[cfg(test)]
mod tests;
