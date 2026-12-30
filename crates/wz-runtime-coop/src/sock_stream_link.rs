// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's links over a connected socket of a family other than IP's, written once for
//! every such family, and the stack that opens them beside the links of another.
//!
//! A family ([`SockFamilyOpen`]) says which locators are its own, connects to one, listens on
//! one and names the two ends of each connection as upstream's link of the family names them; its
//! sockets ([`FamilySocket`]) and listeners ([`FamilyListen`]) are a platform's. The rest is
//! here: the batches cross the socket as over any stream, behind their length, through the stream
//! link ([`crate::stream_link::StreamFlow`]) over a [`SockStream`], and the links are
//! placed by the stack they stand beside as its own stream links ([`PlacesStream`]).

use alloc::string::String;
use core::ffi::c_int;
use core::fmt::Debug;
use core::marker::PhantomData;

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::link::LostCause;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::erased_socket::HoldsSocket;
use crate::ip_link::{PlacesStream, WrappedShape};
use crate::link_cells::{CellRc, CountKind, OneTask};
use crate::session_drive::{
    BodyPlace, KeepDial, LinkListener, LinkWait, ListenerBeside, Locator, PendingDial,
    SessionLinks, WaitOn,
};
use crate::stream_link::{
    SockFamily, StreamEnds, StreamFlow, StreamSocket, Taken, WriteWake, OPEN_WAIT_US,
};

/// One connected socket of a family, as a platform reads and writes it: what a [`SockStream`]
/// holds. Only the one thread that drives the link touches it.
pub trait FamilySocket: Sized {
    /// Why a call failed, as the platform reports it. `Copy`, because a link keeps the last
    /// failure for the deploy to report.
    type Error: Copy + Debug;

    /// Whether [`Self::write`] returns without waiting ([`StreamSocket::WRITES_NOW`]).
    const WRITES_NOW: bool = false;

    /// What a link ended by `error` lost its link for ([`StreamSocket::lost_cause_of`]).
    fn lost_cause_of(error: &Self::Error) -> LostCause;

    /// Whether the connection [`SockFamilyOpen::connect`] began is made, asked without waiting:
    /// `Ok(false)` while it is under way, and the refusal once the other end or the platform
    /// refused it. The provided form is a socket connected in the call that began it.
    fn connected(&self) -> Result<bool, LinkOpenError> {
        Ok(true)
    }

    /// Write `bytes` as far as the socket takes them ([`StreamSocket::write`]).
    fn write(&self, bytes: &[u8]) -> Result<usize, Self::Error>;

    /// Read what is queued into `buf` without blocking ([`StreamSocket::try_read`]).
    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Self::Error>;

    /// Block until bytes are queued or `timeout_ms` has passed ([`StreamSocket::wait_readable`]).
    fn wait_readable(&self, timeout_ms: c_int);

    /// Wait up to `timeout_us` microseconds for room ([`StreamSocket::wait_writable`]).
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let _ = timeout_us;
        (true, 0)
    }

    /// Wait up to `timeout_us` microseconds for room, the peer's end or, where `input`, input
    /// ([`StreamSocket::wait_to_write`]).
    fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
        let _ = input;
        let (room, took_us) = self.wait_writable(timeout_us);
        (WriteWake::of_room(room), took_us)
    }

    /// End the stream's sending direction ([`StreamSocket::shutdown`]).
    fn shutdown(&self);

    /// What a thread other than the link's waits on for the socket's input; `None` when the
    /// platform gives none.
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }

    /// What a thread other than the link's waits on for room: by default the handle
    /// [`Self::input_wait`] names.
    fn room_wait(&self) -> Option<WaitOn> {
        self.input_wait()
    }
}

/// The accepting end of a family's address, as a platform holds it.
pub trait FamilyListen {
    /// The socket an accept yields.
    type Socket: FamilySocket;

    /// The connection waiting on the listener, taken without blocking: `Ok(None)` when none
    /// waits. [`LinkOpenError::Exhausted`] when the platform had no descriptor to give it,
    /// [`LinkOpenError::Unsupported`] when the listener itself is broken.
    fn accept(&self) -> Result<Option<Self::Socket>, LinkOpenError>;

    /// What a thread other than the one that accepts waits on for a connection; `None` when the
    /// platform gives none.
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }
}

/// The names of a connected socket's two ends, each the text its locator is written with after
/// its family's scheme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SockEnds {
    /// This end's name.
    pub local: String,
    /// The peer's.
    pub peer: String,
}

/// A family of sockets the session's links run over, as a stack holds it: which locators are its
/// own, how it connects to and listens at one, and how it names a connection's ends.
pub trait SockFamilyOpen {
    /// What a link of the family is dialled at and a listener holds: its locator's part.
    type At: Copy;
    /// The socket this family connects.
    type Socket: FamilySocket;
    /// The listener this family opens, which yields the same socket.
    type Listener: FamilyListen<Socket = Self::Socket>;

    /// The family, as the ends of its links report it.
    const FAMILY: SockFamily;

    /// The part of `locator` a link of the family is dialled or listened at, or `None` for a
    /// locator of another kind.
    fn at(locator: Locator) -> Option<Self::At>;

    /// The locator of `at`.
    fn locator(at: Self::At) -> Locator;

    /// Begin a connection to `at`, without waiting for the other end: the socket, whose
    /// [`FamilySocket::connected`] tells when it is made.
    fn connect(&self, at: Self::At) -> Result<Self::Socket, LinkOpenError>;

    /// The names of the ends of `socket`, whose connection to `at` is made; a socket whose ends
    /// the platform cannot tell is refused.
    fn dialled(&self, at: Self::At, socket: &Self::Socket) -> Result<SockEnds, LinkOpenError>;

    /// Listen at `at`: the listener and where it holds, which names what `at` left to the
    /// platform to choose.
    fn listen(&self, at: Self::At) -> Result<(Self::Listener, Self::At), LinkOpenError>;

    /// The names of the ends of `socket`, accepted by a listener that holds `at`; `None` when
    /// the platform cannot tell the peer's, which is a connection that gave up.
    fn accepted(&self, at: Self::At, socket: &Self::Socket) -> Option<SockEnds>;
}

/// A connected socket and the names of its two ends, as the link reports them.
pub struct SockStream<T> {
    socket: T,
    family: SockFamily,
    ends: SockEnds,
}

impl<T: FamilySocket> StreamSocket for SockStream<T> {
    type Error = T::Error;
    type Carried = crate::erased_socket::Present;

    const WRITES_NOW: bool = T::WRITES_NOW;

    fn lost_cause_of(error: &T::Error) -> LostCause {
        T::lost_cause_of(error)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Socket {
            family: self.family,
            local: &self.ends.local,
            peer: &self.ends.peer,
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, T::Error> {
        self.socket.write(bytes)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        self.socket.wait_readable(timeout_ms);
    }

    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        self.socket.wait_writable(timeout_us)
    }

    fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
        self.socket.wait_to_write(timeout_us, input)
    }

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, T::Error> {
        self.socket.try_read(buf)
    }

    fn shutdown(&self) {
        self.socket.shutdown();
    }

    fn holds_sent(&self) -> bool {
        self.family.holds_sent()
    }

    // What the family's stack holds nothing of lies in the peer's own queue.
    #[cfg(feature = "unixsock-stream")]
    fn end_spares_unread(&self) -> bool {
        !self.family.holds_sent()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.socket.input_wait()
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.socket.room_wait()
    }
}

/// The link over a socket, as a stack of the heap profile holds it: placed by the stack the
/// family's links wrap as its own stream link ([`PlacesStream`]).
pub type SockDriver<P, N> = StreamFlow<P, <N as CountKind>::Flag>;

/// The accepting end of a family's address: the platform's listener, each connection it takes
/// made a link of its own, placed by the stack `T` the family's links wrap.
pub struct SockStreamListener<F: SockFamilyOpen, T, N: CountKind> {
    family: F,
    at: F::At,
    shape: WrappedShape<N>,
    listener: F::Listener,
    placing: PhantomData<fn() -> T>,
}

impl<F, T, N> LinkListener<T::Body, N> for SockStreamListener<F, T, N>
where
    F: SockFamilyOpen,
    F::Socket: 'static,
    <N as CountKind>::Flag: HoldsSocket<SockStream<F::Socket>>,
    T: PlacesStream<N>,
    N: CountKind,
{
    fn local(&self) -> Locator {
        F::locator(self.at)
    }

    fn accept_in(&self, place: &mut dyn BodyPlace<T::Body>) -> Taken {
        let socket = match self.listener.accept() {
            Ok(Some(socket)) => socket,
            Ok(None) => return Taken::Nothing,
            Err(refused) => return Taken::of(refused),
        };
        let Some(ends) = self.family.accepted(self.at, &socket) else {
            return Taken::Nothing;
        };
        let stream = SockStream {
            socket,
            family: F::FAMILY,
            ends,
        };
        Taken::written(self.shape.link::<_, T>(stream, place))
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.cells
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.listener.input_wait()
    }

    // A connection is the family's listener's queue's alone, and its accept does no work of its
    // own past naming the ends: asked once a wait finds the queue ready.
    fn asked_when_ready(&self) -> bool {
        true
    }
}

/// A dial of the family: the connection being made, asked until it is. Its link is placed by the
/// stack `T` the family's links wrap.
pub struct SockDial<F: SockFamilyOpen, T, N: CountKind> {
    family: F,
    at: F::At,
    /// `None` once the dial has answered.
    socket: Option<F::Socket>,
    shape: WrappedShape<N>,
    placing: PhantomData<fn() -> T>,
}

impl<F, T, N> SockDial<F, T, N>
where
    F: SockFamilyOpen,
    F::Socket: 'static,
    <N as CountKind>::Flag: HoldsSocket<SockStream<F::Socket>>,
    T: PlacesStream<N>,
    N: CountKind,
{
    /// The link once the connection is made, its ends named by the family, written in `place`;
    /// the refusal once it failed; `None` while it is under way, and after it has answered.
    fn step(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        let made = match self.socket.as_ref()?.connected() {
            Ok(false) => return None,
            Ok(true) => Ok(()),
            Err(refused) => Err(refused),
        };
        let socket = self.socket.take()?;
        Some(made.and_then(|()| {
            let ends = self.family.dialled(self.at, &socket)?;
            let stream = SockStream {
                socket,
                family: F::FAMILY,
                ends,
            };
            self.shape.link::<_, T>(stream, place)
        }))
    }

    /// The link once the connection is made, waited for up to [`OPEN_WAIT_US`], for an open that
    /// answers with its link.
    fn wait(mut self, place: &mut dyn BodyPlace<T::Body>) -> Result<(), LinkOpenError> {
        let mut left_us = OPEN_WAIT_US;
        loop {
            if let Some(answer) = self.step(place) {
                return answer;
            }
            if left_us == 0 {
                return Err(LinkOpenError::Refused);
            }
            let waited_us = match &self.socket {
                Some(socket) => socket.wait_writable(left_us).1,
                None => left_us,
            };
            left_us = left_us.saturating_sub(waited_us.max(1));
        }
    }
}

/// A dial of [`SockStreamLinks`]: the stack's, or one of the family's.
// Held by value in its face's row of the dials, as `ip_stack::LinkDial` is: not boxed.
#[allow(clippy::large_enum_variant)]
pub enum SockLinksDial<D, F: SockFamilyOpen, T, N: CountKind> {
    /// A dial of the stack the family's links stand beside.
    Links(D),
    /// A dial of the family's.
    Family(SockDial<F, T, N>),
}

impl<D, F, T, N> PendingDial<T::Body, N> for SockLinksDial<D, F, T, N>
where
    D: PendingDial<T::Body, N>,
    F: SockFamilyOpen,
    F::Socket: 'static,
    <N as CountKind>::Flag: HoldsSocket<SockStream<F::Socket>>,
    T: PlacesStream<N>,
    N: CountKind,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        match self {
            Self::Links(dial) => dial.poll_in(place),
            Self::Family(dial) => dial.step(place),
        }
    }

    fn link_cells(&self) -> N::Cells {
        match self {
            Self::Links(dial) => dial.link_cells(),
            Self::Family(dial) => dial.shape.cells,
        }
    }

    // A connection under way reports its end as room, as a TCP socket's does.
    fn answer_wait(&self) -> Option<LinkWait> {
        match self {
            Self::Links(dial) => dial.answer_wait(),
            Self::Family(dial) => dial.socket.as_ref()?.room_wait().map(LinkWait::room),
        }
    }

    // Beside a stack whose dials name none, a dial of the family is asked at that stack's pace.
    const NAMES_ANSWER: bool = <D as PendingDial<T::Body, N>>::NAMES_ANSWER;
}

/// The links of the stack `S` and the links of the family `F` beside them: a locator of the
/// family is dialled and listened on here, any other is the stack's. The family's links take
/// their buffers and cells from what the session lends the stack, and are placed by the stack as
/// its own stream links ([`PlacesStream`]). `N` is how the sessions they serve count the handles
/// on a link, as `S`'s sessions do.
pub struct SockStreamLinks<S, F, N: CountKind = OneTask> {
    pub(crate) links: S,
    pub(crate) family: F,
    pub(crate) shape: WrappedShape<N>,
}

impl<S, F: SockFamilyOpen> SockStreamLinks<S, F> {
    /// The links of `links`, and the links of `family` beside them.
    pub fn over(links: S, family: F) -> Self {
        Self {
            links,
            family,
            shape: WrappedShape::default(),
        }
    }
}

impl<S, F: SockFamilyOpen, N: CountKind> SockStreamLinks<S, F, N> {
    /// The same links, for sessions that count the handles on a link as `M` does, over `links`,
    /// the stack's links counted so: asked before a session is opened over them, which is when it
    /// lends them its cells.
    pub fn counted_by<M: CountKind, T>(self, links: T) -> SockStreamLinks<T, F, M> {
        SockStreamLinks {
            links,
            family: self.family,
            shape: self.shape.counted_by(),
        }
    }

    /// The family's links, their owner waiting for their input as the stack's links that are told
    /// so.
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.shape.owner_waits = true;
        self
    }

    /// The family's links, lending the session `slots` buffers of `bytes` each to encode its
    /// frames into.
    #[must_use]
    pub fn with_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx_slots = slots;
        self.shape.tx_capacity = bytes;
        self
    }
}

impl<S, F, N: CountKind> SockStreamLinks<S, F, N>
where
    S: PlacesStream<N> + 'static,
    F: SockFamilyOpen,
    F::Socket: 'static,
    <N as CountKind>::Flag: HoldsSocket<SockStream<F::Socket>>,
{
    /// The dial of the listener `at` names, its connection begun.
    fn dial(&self, at: F::At) -> Result<SockDial<F, S, N>, LinkOpenError>
    where
        F: Clone,
    {
        Ok(SockDial {
            family: self.family.clone(),
            at,
            socket: Some(self.family.connect(at)?),
            shape: self.shape,
            placing: PhantomData,
        })
    }
}

/// The source of the stack these links wrap, whose platform they run on.
impl<S: crate::session_runtime::LinksEntropy, F, N: CountKind> crate::session_runtime::LinksEntropy
    for SockStreamLinks<S, F, N>
{
    type Source = S::Source;
}

impl<S, F, N: CountKind> SessionLinks<N> for SockStreamLinks<S, F, N>
where
    S: PlacesStream<N> + 'static,
    F: SockFamilyOpen + Clone + 'static,
    F::Socket: 'static,
    F::Listener: 'static,
    <N as CountKind>::Flag: HoldsSocket<SockStream<F::Socket>>,
{
    // A link of the family is one of the wrapped stack's own stream links, placed by it.
    type Body = S::Body;

    type Pump = S::Pump;

    type Dial = SockLinksDial<S::Dial, F, S, N>;

    type Group = S::Group;

    type Listener = ListenerBeside<S::Listener, SockStreamListener<F, S, N>>;

    const IPV6: bool = S::IPV6;

    // The links of the stack beneath, and its groups, are this stack's.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = S::DATAGRAMS_HOLD;

    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = S::GROUPS_HOLD;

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

    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match F::at(to) {
            Some(at) => self.dial(at)?.wait(place),
            None => self.links.open_initiator_in(to, place),
        }
    }

    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.shape.lent = tables;
        self.links.lend_buffers(tables);
    }

    // A stack that places its links on the heap has the family's links placed there too.
    const LINK_CELL_BYTES: usize = match S::LINK_CELL_BYTES {
        0 => 0,
        links => {
            crate::link_cells::larger_cell(links, CellRc::<SockDriver<S::Place, N>>::cell_bytes())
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

    // The family's own links and the IP links it wraps are held alike.
    #[cfg(feature = "link-interfaces")]
    fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        self.shape.interfaces = bounds;
        self.links.hold_interfaces_to(bounds);
    }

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
        self.begin_initiator_for(to, crate::stream_link::DialPeer::NONE, keep, place)
    }

    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: crate::stream_link::DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        let Some(at) = F::at(to) else {
            let keep = |dial| keep.keep(SockLinksDial::Links(dial));
            return self.links.begin_initiator_for(to, peer, keep, place);
        };
        // A connection the platform makes in the call is the link's at once.
        let mut dial = self.dial(at)?;
        match dial.step(place) {
            Some(answer) => answer,
            None => {
                keep.keep(SockLinksDial::Family(dial));
                Ok(())
            }
        }
    }

    // The stack beside is handed the text and the row, which state its socket's options and name its
    // material; a socket of the family has neither.
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        if F::at(at).is_some() {
            return self.open_listener(at);
        }
        self.links
            .open_listener_for(at, endpoint, row)
            .map(ListenerBeside::Stack)
    }

    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        let Some(at) = F::at(at) else {
            return self.links.open_listener(at).map(ListenerBeside::Stack);
        };
        let (listener, at) = self.family.listen(at)?;
        Ok(ListenerBeside::Own(SockStreamListener {
            family: self.family.clone(),
            at,
            shape: self.shape,
            listener,
            placing: PhantomData,
        }))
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
impl<S, F, N> PlacesStream<N> for SockStreamLinks<S, F, N>
where
    S: PlacesStream<N> + 'static,
    F: SockFamilyOpen + Clone + 'static,
    F::Socket: 'static,
    F::Listener: 'static,
    <N as CountKind>::Flag: HoldsSocket<SockStream<F::Socket>>,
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

#[cfg(all(test, feature = "app-link"))]
mod tests {
    extern crate std;

    use super::*;
    use core::alloc::Layout;
    use core::net::{Ipv4Addr, SocketAddr};
    use core::ptr::NonNull;
    use std::boxed::Box;

    use crate::kept::{Kept, KeptHold};
    use crate::session_drive::{Dialled, HeapBody, NoListener, NoWaits, WakePlace};

    /// A socket of a family that connects nothing.
    struct NoSocket;

    impl FamilySocket for NoSocket {
        type Error = ();

        fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn write(&self, _bytes: &[u8]) -> Result<usize, ()> {
            Err(())
        }

        fn try_read(&self, _buf: &mut [u8]) -> Result<Option<usize>, ()> {
            Err(())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn shutdown(&self) {}
    }

    struct NoListen;

    impl FamilyListen for NoListen {
        type Socket = NoSocket;

        fn accept(&self) -> Result<Option<NoSocket>, LinkOpenError> {
            Ok(None)
        }
    }

    /// A family whose locators are none and which connects and listens nowhere.
    #[derive(Clone)]
    struct NoFamily;

    impl SockFamilyOpen for NoFamily {
        type At = ();
        type Socket = NoSocket;
        type Listener = NoListen;

        #[cfg(feature = "unixsock-stream")]
        const FAMILY: SockFamily = SockFamily::UnixsockStream;
        #[cfg(not(feature = "unixsock-stream"))]
        const FAMILY: SockFamily = SockFamily::Vsock;

        fn at(_locator: Locator) -> Option<()> {
            None
        }

        fn locator((): ()) -> Locator {
            Locator::udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 7447)))
        }

        fn connect(&self, (): ()) -> Result<NoSocket, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn dialled(&self, (): (), _socket: &NoSocket) -> Result<SockEnds, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn listen(&self, (): ()) -> Result<(NoListen, ()), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn accepted(&self, (): (), _socket: &NoSocket) -> Option<SockEnds> {
            None
        }
    }

    /// A stack with no link of its own whose wake takes a word: it keeps where its wake was lent,
    /// and refuses the lend with `refused`, the bytes a wake of the heap would take, where set.
    #[derive(Default)]
    struct Waking {
        lent_at: Option<NonNull<u8>>,
        refused: Option<usize>,
    }

    impl SessionLinks for Waking {
        type Body = HeapBody;
        type Pump = crate::ip_stack::OwnedHeapLink;
        type Dial = Dialled<HeapBody>;
        type Group = crate::group_transport::NoGroup;
        type Listener = NoListener<HeapBody>;
        type Waits = NoWaits;

        const WAKE_LAYOUT: Layout = Layout::new::<u64>();

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            // Not what a stack that joins no group says, so that who answered is told.
            crate::group_transport::GroupsApart::ByAddress
        }

        fn choose_group_interface(
            &self,
            group: &mut wz_session_core::group_locator::UdpGroup,
            #[cfg(feature = "link-settings")] _: wz_session_core::link_settings::LinkCarrier,
        ) -> bool {
            crate::session_drive::listen_row_tests::names_beside(group)
        }

        fn waits(&self) -> NoWaits {
            NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        unsafe fn lend_wake(&mut self, place: WakePlace) -> Result<(), usize> {
            self.lent_at = Some(place.at);
            self.refused.map_or(Ok(()), Err)
        }
    }

    crate::ip_link::places_behind_tables!(
        Waking,
        crate::erased_socket::OneStream<SockStream<NoSocket>>
    );

    /// An interface a group's endpoint leaves open is named by the stack beside. Turned red by links
    /// that name none.
    #[test]
    fn the_stack_beside_names_a_groups_interface() {
        crate::session_drive::listen_row_tests::the_stack_beside_names_the_interface(
            &SockStreamLinks::over(Waking::default(), NoFamily),
        );
    }

    /// The links tell groups apart by what the stack they wrap does. Turned red by links that
    /// answer for themselves.
    #[test]
    fn the_links_tell_groups_apart_as_the_stack_they_wrap_does() {
        assert_eq!(
            SockStreamLinks::over(Waking::default(), NoFamily).groups_apart(),
            crate::group_transport::GroupsApart::ByAddress
        );
    }

    /// What the memory's last count runs: nothing, the test takes the memory back itself.
    unsafe fn memory_kept(_memory: NonNull<Kept>) {}

    /// The family's links lend the session's wake to the stack they wrap: its layout is the
    /// stack's, the place the stack makes it in the one the session hands, and the stack's refusal
    /// theirs. Turned red by links that make no wake of the stack's (the default lend, which
    /// answers `Ok` and reaches no stack) or lay one out of their own.
    #[test]
    fn the_links_lend_the_wake_to_the_stack_they_wrap() {
        assert_eq!(
            <SockStreamLinks<Waking, NoFamily> as SessionLinks>::WAKE_LAYOUT,
            Layout::new::<u64>()
        );
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(memory_kept))));
        // SAFETY: the count of one holder made just above is the test's, handed over once, and
        // its last runs nothing.
        let hold = unsafe { KeptHold::of(memory) };
        let mut links = SockStreamLinks::over(Waking::default(), NoFamily);
        let mut room = 0u64;
        let at = NonNull::from(&mut room).cast::<u8>();
        // SAFETY: the room is aligned and large enough for the stack's wake, the test's alone,
        // and stands past the links, which write nothing in it.
        let lent = unsafe {
            links.lend_wake(WakePlace {
                at,
                memory: hold.clone(),
            })
        };
        assert_eq!(lent, Ok(()));
        assert_eq!(links.links.lent_at, Some(at), "lent where it was handed");
        links.links.refused = Some(8);
        let mut other = 0u64;
        let again = NonNull::from(&mut other).cast::<u8>();
        // SAFETY: as above, of the second room.
        let refused = unsafe {
            links.lend_wake(WakePlace {
                at: again,
                memory: hold.clone(),
            })
        };
        assert_eq!(refused, Err(8), "the stack's refusal");
        assert_eq!(links.links.lent_at, Some(again));
        drop(hold);
        // SAFETY: every count of the memory was given back above; the box is taken back once.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }
}
