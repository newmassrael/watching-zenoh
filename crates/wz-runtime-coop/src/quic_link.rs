// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over a QUIC connection (`quic/`), as zenoh's QUIC link makes one, and the
//! stack that opens it beside the links of another.
//!
//! A host supplies a [`QuicOpen`]: it dials and listens over its own UDP sockets, runs each
//! connection's TLS 1.3 handshake with the application protocols the locator's carriage offers
//! (`QuicCarriage::offer`), and hands every connection back as one stream ([`StreamSocket`]). The
//! rest is here, written once: a dial asked again until its handshake is done, a listener that
//! takes the connections the host made, and the batches crossing each connection behind their
//! length, as over any stream, through the stream link ([`StreamFlow`]).
//!
//! A connection that negotiated a stream per priority (`zenoh-ms`) writes each frame where its
//! priority goes: the link hands every frame over with the priority the session sent it at
//! ([`StreamSocket::write_lane`]), and the bidirectional stream carries `Control`, the handshake
//! among it, as upstream's link does
//! (`io/zenoh-link-commons/src/quic/unicast.rs` @ `let prio = priority.unwrap_or(Priority::Control) as usize;`).
//! A connection that agreed on the datagram companion (`zenoh-mr`, `zenoh-ms-mr`) carries the
//! best-effort frames apart, each whole on a datagram of its own ([`StreamSocket::apart_mtu`]), and
//! the session sizes and keeps alive that carriage by its own bound and clock. A connection of
//! datagrams alone (`quic/...?rel=0`) opens no stream and carries every frame so
//! ([`StreamSocket::apart_only`]), as upstream's link of QUIC datagrams writes each on a datagram
//! (`io/zenoh-links/zenoh-link-quic_datagram/src/unicast.rs` @
//! `.send_datagram(Bytes::copy_from_slice(buffer))?;`).
//!
//! [`QuicOpen`]: crate::quic_link::QuicOpen
//! [`StreamFlow`]: crate::stream_link::StreamFlow
//! [`StreamSocket`]: crate::stream_link::StreamSocket
//! [`StreamSocket::write_lane`]: crate::stream_link::StreamSocket::write_lane
//! [`StreamSocket::apart_mtu`]: crate::stream_link::StreamSocket::apart_mtu
//! [`StreamSocket::apart_only`]: crate::stream_link::StreamSocket::apart_only

use core::marker::PhantomData;
use core::net::SocketAddr;

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::locator::QuicCarriage;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::erased_socket::HoldsSocket;
use crate::ip_link::{PlacesStream, WrappedShape};
use crate::link_cells::{CellRc, CountKind, OneTask};
use crate::session_drive::{
    BodyPlace, KeepDial, LinkListener, LinkWait, ListenerBeside, Locator, PendingDial,
    SessionLinks, WaitOn,
};
use crate::stream_link::{DialPeer, StreamFlow, StreamListen, StreamSocket, Taken};

/// How a stack opens the QUIC connections its `quic/` links run over: a value the stack holds.
///
/// Each connection is a stream ([`StreamSocket`]) whose ends are [`StreamEnds::Quic`], read and
/// written as the host's QUIC stack carries it:
///
/// - [`StreamSocket::connected`] answers whether its handshake is done, and its failure once the
///   peer refused it or the host's handshake timeout passed: a dial is asked until it answers.
/// - [`StreamSocket::write_lane`] writes a frame on the stream of its priority when the connection
///   negotiated a stream per priority, on the bidirectional stream otherwise and for `Control`;
///   [`StreamSocket::write`] is the bidirectional stream's.
/// - [`StreamSocket::try_read`] reads the bytes of every stream the peer writes, each frame whole
///   behind its length before another stream's: the link reads them as one stream. A datagram the
///   peer sent apart is read as such a frame too, behind the length it came without.
/// - [`StreamSocket::apart_mtu`] answers the companion's batch size on a connection that agreed on
///   it, and [`StreamSocket::send_apart`] puts a best-effort frame on a datagram of its own.
/// - On a connection of datagrams alone ([`QuicCarriage::Datagrams`]) no stream is opened:
///   [`StreamSocket::apart_only`] answers `true`, [`StreamSocket::apart_mtu`] the largest
///   datagram the connection carries, and every frame goes by [`StreamSocket::send_apart`].
///
/// [`StreamEnds::Quic`]: crate::stream_link::StreamEnds::Quic
pub trait QuicOpen {
    /// The connection a dial or a listener yields.
    type Connection: StreamSocket;

    /// What accepts the connections dialled to an address: each it yields has made its handshake.
    type Listener: StreamListen<Stream = Self::Connection>;

    /// Begin a connection to `at` carrying its frames as `carriage` says and offering its
    /// protocols, the server checked by the
    /// host name `peer` names or by `at` where it names none: the connection, whose
    /// [`StreamSocket::connected`] tells when its handshake is done. [`LinkOpenError::Exhausted`]
    /// when the host had no socket or memory for it; [`LinkOpenError::Unsupported`] when it cannot
    /// make one at all (no TLS material for the dial).
    fn dial(
        &self,
        at: SocketAddr,
        carriage: QuicCarriage,
        peer: DialPeer<'_>,
    ) -> Result<Self::Connection, LinkOpenError>;

    /// Listen on `at` for connections that carry their frames as `carriage` says, offering its
    /// protocols, for `endpoint`, the text the session listens on in its row `row`, empty and in
    /// none for a port no text names: the material the endpoint states of its own is its listener's
    /// alone, whatever other listener shares its address, and where it places the socket
    /// and marks its packets ([`crate::socket_place`]) the listener does.
    /// [`LinkOpenError::AddressInUse`] when another socket holds the address;
    /// [`LinkOpenError::Unsupported`] when the host cannot listen (no identity to present).
    fn listen(
        &self,
        at: SocketAddr,
        carriage: QuicCarriage,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError>;

    /// Have each connection [`Self::dial`] makes from now on wake `waker` whenever a call other
    /// than its read (a write from another thread) takes input of its off its socket into its
    /// stack, where no wait on the socket finds it (`SessionLinks::wake_on_progress`). The
    /// provided form keeps nothing, for a stack whose connections' input every wait finds.
    fn wake_on_progress(&mut self, waker: &core::task::Waker) {
        let _ = waker;
    }
}

/// The link over a QUIC connection, as a stack of the heap profile holds it: placed by the stack
/// the QUIC links wrap as its own stream link ([`PlacesStream`]), holding its connection in the
/// place `P` that stack states for every socket of its links ([`crate::erased_socket`]).
pub type QuicDriver<P, N> = StreamFlow<P, <N as CountKind>::Flag>;

/// A `quic/` dial: the connection being made, asked until its handshake is done. Its link is
/// placed by the stack `T` the QUIC links wrap.
pub struct QuicDial<O: QuicOpen, T, N: CountKind = OneTask> {
    connection: Option<O::Connection>,
    shape: WrappedShape<N>,
    placing: PhantomData<fn() -> T>,
}

impl<O: QuicOpen, T: PlacesStream<N>, N: CountKind> QuicDial<O, T, N>
where
    O::Connection: 'static,
    <N as CountKind>::Flag: HoldsSocket<O::Connection>,
{
    /// The link once the handshake is done, written in `place`; [`LinkOpenError::Refused`] once it
    /// failed; `None` while it is under way, and after it has answered.
    fn step(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        match self.connection.as_mut()?.connected() {
            Ok(false) => None,
            Err(_) => {
                self.connection = None;
                Some(Err(LinkOpenError::Refused))
            }
            Ok(true) => {
                let connection = self.connection.take()?;
                Some(self.shape.link::<_, T>(connection, place))
            }
        }
    }
}

impl<O: QuicOpen, T: PlacesStream<N>, N: CountKind> PendingDial<T::Body, N> for QuicDial<O, T, N>
where
    O::Connection: 'static,
    <N as CountKind>::Flag: HoldsSocket<O::Connection>,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        self.step(place)
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }
}

/// The accepting end of a `quic/` address: the host's listener, whose connections have made their
/// handshake, each taken into a link of its own placed by the stack `T` the QUIC links wrap.
pub struct QuicListener<O: QuicOpen, T, N: CountKind = OneTask> {
    listener: O::Listener,
    carriage: QuicCarriage,
    shape: WrappedShape<N>,
    placing: PhantomData<fn() -> T>,
}

impl<O: QuicOpen, T: PlacesStream<N>, N: CountKind> LinkListener<T::Body, N>
    for QuicListener<O, T, N>
where
    O::Connection: 'static,
    <N as CountKind>::Flag: HoldsSocket<O::Connection>,
{
    // The carriage the listener offers, as a peer that dials the locator offers it.
    fn local(&self) -> Locator {
        Locator::quic_carrying(self.listener.local(), self.carriage)
    }

    // A connection the session's tables have no buffers or place left for is let go.
    fn accept_in(&self, place: &mut dyn BodyPlace<T::Body>) -> Taken {
        match self.listener.accepted() {
            Ok(Some(connection)) => Taken::written(self.shape.link::<_, T>(connection, place)),
            Ok(None) => Taken::Nothing,
            Err(refused) => Taken::of(refused),
        }
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.listener.input_wait()
    }

    // Every connection taken on the port is read off the endpoint's one socket.
    fn links_wait(&self) -> Option<WaitOn> {
        self.listener.input_wait()
    }

    fn asked_when_ready(&self) -> bool {
        self.listener.asked_when_ready()
    }

    // An accept steps the endpoint, which begins the handshakes of the connections it read.
    fn accept_may_start_work(&self) -> bool {
        true
    }

    fn wake_on_progress(&self, waker: &core::task::Waker) {
        self.listener.wake_on_progress(waker);
    }

    // The endpoint's timers of the handshakes under way on the port send their lost flights
    // again, which no input on the port wakes the node for.
    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        self.listener.step_due_ms()
    }
}

/// A dial of [`QuicLinks`]: the stack's, or a QUIC one.
// Held by value in its face's row of the dials, as `ip_stack::LinkDial` is: not boxed.
#[allow(clippy::large_enum_variant)]
pub enum QuicLinksDial<D, O: QuicOpen, T, N: CountKind = OneTask> {
    /// A dial of the stack the QUIC links stand beside.
    Links(D),
    /// A `quic/` dial.
    Quic(QuicDial<O, T, N>),
}

impl<D, O, T, N> PendingDial<T::Body, N> for QuicLinksDial<D, O, T, N>
where
    D: PendingDial<T::Body, N>,
    O: QuicOpen,
    O::Connection: 'static,
    <N as CountKind>::Flag: HoldsSocket<O::Connection>,
    T: PlacesStream<N>,
    N: CountKind,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        match self {
            Self::Links(dial) => dial.poll_in(place),
            Self::Quic(dial) => dial.poll_in(place),
        }
    }

    fn link_cells(&self) -> N::Cells {
        match self {
            Self::Links(dial) => dial.link_cells(),
            Self::Quic(dial) => dial.link_cells(),
        }
    }

    fn answer_wait(&self) -> Option<LinkWait> {
        match self {
            Self::Links(dial) => dial.answer_wait(),
            Self::Quic(dial) => dial.answer_wait(),
        }
    }

    // The stack's own dials name none.
    const NAMES_ANSWER: bool = <D as PendingDial<T::Body, N>>::NAMES_ANSWER;
}

/// The links of the stack `S` and QUIC links beside them, over the connections `O` makes: a
/// `quic/` locator is dialled and listened on here, any other is the stack's. QUIC links take their
/// buffers and cells from what the session lends the stack, and are placed by the stack as its own
/// stream links ([`PlacesStream`]). `N` is how the sessions they serve count the handles on a
/// link, as `S`'s sessions do.
pub struct QuicLinks<S, O, N: CountKind = OneTask> {
    links: S,
    opener: O,
    shape: WrappedShape<N>,
}

impl<S, O: QuicOpen> QuicLinks<S, O> {
    /// The links of `links`, and QUIC links over the connections `opener` makes.
    pub fn new(links: S, opener: O) -> Self {
        Self {
            links,
            opener,
            shape: WrappedShape::default(),
        }
    }
}

impl<S, O: QuicOpen, N: CountKind> QuicLinks<S, O, N> {
    /// The same links, for sessions that count the handles on a link as `M` does, over `links`,
    /// the stack's links counted so: asked before a session is opened over them, which is when it
    /// lends them its cells.
    pub fn counted_by<M: CountKind, T>(self, links: T) -> QuicLinks<T, O, M> {
        QuicLinks {
            links,
            opener: self.opener,
            shape: self.shape.counted_by(),
        }
    }

    /// QUIC links whose owner waits for their input, as the stack's links that are told so.
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.shape.owner_waits = true;
        self
    }

    /// QUIC links that lend the session `slots` buffers of `bytes` each to encode its frames into.
    #[must_use]
    pub fn with_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx_slots = slots;
        self.shape.tx_capacity = bytes;
        self
    }

    /// The dial of `at`, offering the protocols its carriage states.
    fn dial<T>(
        &self,
        at: crate::session_drive::QuicLocator,
        peer: DialPeer<'_>,
    ) -> Result<QuicDial<O, T, N>, LinkOpenError> {
        Ok(QuicDial {
            connection: Some(self.opener.dial(at.at, at.carriage, peer)?),
            shape: self.shape,
            placing: PhantomData,
        })
    }
}

/// The source of the stack these links wrap, whose platform they run on.
impl<S: crate::session_runtime::LinksEntropy, O, N: CountKind> crate::session_runtime::LinksEntropy
    for QuicLinks<S, O, N>
{
    type Source = S::Source;
}

impl<S, O, N: CountKind> SessionLinks<N> for QuicLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: QuicOpen + 'static,
    O::Connection: 'static,
    <N as CountKind>::Flag: HoldsSocket<O::Connection>,
{
    // A QUIC link is one of the wrapped stack's own stream links, placed by it.
    type Body = S::Body;

    type Pump = S::Pump;

    type Dial = QuicLinksDial<S::Dial, O, S, N>;

    // The groups of the stack these links wrap, which joins every group they are asked for.
    type Group = S::Group;

    type Listener = ListenerBeside<S::Listener, QuicListener<O, S, N>>;

    const IPV6: bool = S::IPV6;

    // The links of the stack beneath, and its groups, are this stack's.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = S::DATAGRAMS_HOLD;

    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = S::GROUPS_HOLD;

    // A name is resolved by the network the stack's IP links are opened on, a `quic/` one's too.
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

    // A QUIC link is made by its handshake, which runs on the session's turns: only a dial begun
    // and asked again there waits for it (`Self::begin_initiator_in`). An open that is not asked
    // again would hold its caller's thread for the whole handshake, so it is refused, and no
    // connection is begun for it.
    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_quic() {
            Some(_) => Err(LinkOpenError::Unsupported),
            None => self.links.open_initiator_in(to, place),
        }
    }

    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.shape.lent = tables;
        self.links.lend_buffers(tables);
    }

    // A stack that places its links on the heap has the QUIC links placed there too.
    const LINK_CELL_BYTES: usize = match S::LINK_CELL_BYTES {
        0 => 0,
        links => {
            crate::link_cells::larger_cell(links, CellRc::<QuicDriver<S::Place, N>>::cell_bytes())
        }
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

    // The stack's own stream links and those of the links it wraps are told alike.
    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        self.shape.reads_through = through;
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

    #[cfg(feature = "udp-listen")]
    fn lend_ports(&mut self, ports: crate::udp_link::LentPorts<N::Flag>) -> Result<(), usize> {
        self.links.lend_ports(ports)
    }

    fn lend_groups(&mut self, groups: N::Groups) {
        self.links.lend_groups(groups);
    }

    // The QUIC connections this stack dials, and the links of the stack it wraps.
    fn wake_on_progress(&mut self, waker: &core::task::Waker) {
        self.opener.wake_on_progress(waker);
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

    // A `quic/` dial checks the server by the host name its endpoint names, as a `tls/` one does.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_quic() {
            Some(at) => self
                .dial::<S>(at, peer)
                .map(|dial| keep.keep(QuicLinksDial::Quic(dial))),
            None => self.links.begin_initiator_for(
                to,
                peer,
                |dial| keep.keep(QuicLinksDial::Links(dial)),
                place,
            ),
        }
    }

    // The host's QUIC stack and the stack beside are each handed the text that states their
    // socket's options, and the row that names the material of their own.
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        let Some(at) = at.as_quic() else {
            return self
                .links
                .open_listener_for(at, endpoint, row)
                .map(ListenerBeside::Stack);
        };
        Ok(ListenerBeside::Own(QuicListener {
            listener: self.opener.listen(at.at, at.carriage, endpoint, row)?,
            carriage: at.carriage,
            shape: self.shape,
            placing: PhantomData,
        }))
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
impl<S, O, N> PlacesStream<N> for QuicLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: QuicOpen + 'static,
    O::Connection: 'static,
    <N as CountKind>::Flag: HoldsSocket<O::Connection>,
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
