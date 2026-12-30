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
//! opened, from the address it came from. The rest is here, written once: a dial whose link is
//! made at once and placed by the stack the DTLS links wrap as one of its datagram links
//! ([`PlacesStream`]), its handshake waited for by the session that opens over it, and a port
//! the wrapped stack listens with over the host's socket ([`ListensOver`]), its peers told apart
//! as a `udp/` port's are. What a link over such a socket
//! reports and the frame one record carries are the socket's to state
//! ([`DatagramSocket::LINK`](crate::udp_link::DatagramSocket::LINK)).

use core::net::SocketAddr;

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::erased_socket::HoldsSocket;
use crate::ip_link::{ListensOver, PlacesStream, WrappedShape};
use crate::ip_stack::HoldsDatagram;
use crate::link_cells::{CellRc, CountKind, OneTask};
use crate::session_drive::{BodyPlace, KeepDial, ListenerBeside, Locator, SessionLinks};
use crate::stream_link::{DialPeer, StreamFlow};
use crate::udp_link::UdpPort;

pub use crate::dtls_open::DtlsOpen;

impl<S, O, N> DtlsLinks<S, O, N>
where
    S: PlacesStream<N>,
    O: DtlsOpen,
    N: CountKind,
    <N as CountKind>::Flag: HoldsSocket<O::Session>,
{
    /// The link of a session begun with the peer at `at` under the keys of the endpoint `peer`
    /// names, written in `place` as the stack these wrap places one of its datagram links. It is
    /// made before its handshake is done, which the session opening over it waits for.
    // Out of line: the session is made on this frame, which no dial of the stack beside stands on.
    #[inline(never)]
    fn dial_dtls_in(
        &self,
        at: SocketAddr,
        peer: DialPeer<'_>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        let session = self.opener.dial(at, peer)?;
        self.shape.datagram_link::<_, S>(session, at, place)
    }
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

/// The source of the stack these links wrap, whose platform they run on.
impl<S: crate::session_runtime::LinksEntropy, O, N: CountKind> crate::session_runtime::LinksEntropy
    for DtlsLinks<S, O, N>
{
    type Source = S::Source;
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

    type Dial = S::Dial;

    // The groups of the stack these links wrap, which joins every group they are asked for.
    type Group = S::Group;

    type Listener = ListenerBeside<S::Listener, S::PortOver<O::Port>>;

    const IPV6: bool = S::IPV6;

    // A `dtls/` link sends within its records' MTU, so a stream is the wrapped stack's alone.
    const STREAMS: bool = S::STREAMS;

    // A `dtls/` link is a datagram link over the host's sockets, beside the wrapped stack's own.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = S::DATAGRAMS_HOLD
        && <O::Session as crate::udp_link::DatagramSocket>::HOLDS
        && <O::Port as crate::udp_link::DatagramSocket>::HOLDS;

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

    // A DTLS link is made at once: its handshake runs on the session's turns while the session
    // opens its link (`DatagramSocket::sealed`), so an open holds no caller for it.
    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_dtls() {
            Some(at) => self.dial_dtls_in(at.at, DialPeer::NONE, place),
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
            CellRc::<UdpPort<O::Port, N::Shared>, N::Shared>::cell_bytes_of(),
        ),
    };

    // A link of these is written in its holder's place as the wrapped stack writes its own.
    const LINKS_TAKE_CELLS: bool = S::LINKS_TAKE_CELLS;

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

    // The wake, where the stack it wraps makes one.
    #[cfg(feature = "app-link")]
    const WAKE_LAYOUT: core::alloc::Layout = S::WAKE_LAYOUT;

    #[cfg(feature = "app-link")]
    fn wake_bytes(&self) -> usize {
        self.links.wake_bytes()
    }

    #[cfg(feature = "app-link")]
    unsafe fn lend_wake(&mut self, place: crate::session_drive::WakePlace) -> Result<(), usize> {
        // SAFETY: the caller's, which is the wrapped stack's.
        unsafe { self.links.lend_wake(place) }
    }

    #[cfg(feature = "app-link")]
    fn lend_heap_wake(&mut self) -> Result<(), usize> {
        self.links.lend_heap_wake()
    }

    #[cfg(feature = "app-link")]
    unsafe fn lend_word(
        &mut self,
        word: core::ptr::NonNull<wz_session_core::app_link_table::LinkCallsWord>,
    ) {
        // SAFETY: the caller's, which is the wrapped stack's.
        unsafe { self.links.lend_word(word) }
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
    fn lend_ports(&mut self, ports: crate::udp_link::LentPorts<N::Flag>) -> Result<(), usize> {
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
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        self.begin_initiator_for(to, DialPeer::NONE, keep, place)
    }

    // A `dtls/` dial proves the keys of the endpoint it dials, found by `peer`.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_dtls() {
            Some(at) => self.dial_dtls_in(at.at, peer, place),
            None => self.links.begin_initiator_for(to, peer, keep, place),
        }
    }

    // The stack beside is handed the text and the row, which state its socket's options and name its
    // material; a `dtls/` port's keys are found by them too.
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        let Some(at) = at.as_dtls() else {
            return self
                .links
                .open_listener_for(at, endpoint, row)
                .map(ListenerBeside::Stack);
        };
        self.links
            .port_over(|| self.opener.listen(at.at, endpoint, row))
            .map(ListenerBeside::Own)
    }

    // A port no endpoint's text names.
    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        self.open_listener_for(at, "", None)
    }

    fn open_group(
        &self,
        endpoint: &str,
        group: &GroupLocator,
        options: crate::group_transport::GroupOptions,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<crate::group_transport::GroupHalves<S::Group>, LinkOpenError> {
        self.links.open_group(endpoint, group, options, joined)
    }

    fn group_link_in(
        &self,
        sender: S::Group,
        holds: bool,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        self.links.group_link_in(sender, holds, place)
    }

    fn choose_group_interface(
        &self,
        group: &mut wz_session_core::group_locator::UdpGroup,
        #[cfg(feature = "link-settings")] carrier: wz_session_core::link_settings::LinkCarrier,
    ) -> bool {
        self.links.choose_group_interface(
            group,
            #[cfg(feature = "link-settings")]
            carrier,
        )
    }

    fn groups_apart(&self) -> crate::group_transport::GroupsApart {
        self.links.groups_apart()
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
