// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The WebSocket links of a stack of the heap profile: the dial, which connects and sends the
//! opening request, the listener, which answers the requests of the connections it accepts, and
//! [`WsLinks`], which puts both beside the links of another stack. The opening handshake runs
//! in the buffers of the link it makes, so what the peer sent behind its head is the link's first
//! bytes, and the link is handed over the moment the handshake ends.
//!
//! zenoh's link opens with `tokio_tungstenite::connect_async` and accepts with `accept_async`
//! (`io/zenoh-links/zenoh-link-ws/src/unicast.rs` @ `let stream = match accept_async(`); an
//! accept whose handshake fails is let go and the listener goes on
//! (@ `tracing::trace!("Error when creating the WebSocket session: {e}");`), as here. Upstream
//! gives a handshake no time limit; here one not done in [`OPEN_WAIT_US`] is let go, so a peer
//! that connects and says nothing holds no buffer for good. Upstream answers one request at a
//! time and leaves the next connection queued on its port; here as many handshakes run at once as
//! the table the listener reserves when it opens has rows ([`WsLinks::new`]), and while every row
//! holds one the port is not asked for another, so the next connection waits queued on it as
//! upstream's does.

use alloc::vec::Vec;
use core::cell::RefCell;
use core::marker::PhantomData;

use wz_session_core::group_locator::GroupLocator;
use wz_session_core::ws_link::{MaskKeys, KEY_LEN, MAX_HEAD_LEN};

use super::handshake::{answer_request, client_keys, read_answer, send_request, KeptName};
use super::{WsFraming, WsSource, WS_MTU};
use crate::erased_socket::{ErasedSocket, HoldsSocket};
use crate::ip_link::PlacesStream;
use crate::link_cells::{CellRc, CellSource, CountKind, OneTask};
use crate::link_storage::{BufferSource, LinkBuffers, RxOf, TxOf};
use crate::session_drive::{
    BodyPlace, KeepDial, LinkListener, LinkWait, ListenerBeside, Locator, PendingDial,
    SessionLinks, WaitOn, WsLocator,
};
use crate::stream_link::{
    stream_ends_fit, DialPeer, StreamDial, StreamFlow, StreamFraming, StreamListen, StreamSocket,
    Taken, OPEN_WAIT_US,
};
use wz_session_core::transport_refusal::LinkOpenError;

/// The receive buffer of a WebSocket link: the largest batch zenoh's link sends behind the
/// longest header a frame has.
pub const WS_RX_CAPACITY: usize = WS_MTU + MAX_HEAD_LEN;

/// How a stack opens the TCP connections its `ws/` links run over, beside the clock and the
/// entropy every stack's `ws/` links draw on ([`WsSource`]): a value the stack holds.
pub trait WsOpen: WsSource {
    /// The dial of the connections.
    type Dial: StreamDial;

    /// The dial the stack's `ws/` links connect and listen with.
    fn stream_dial(&self) -> &Self::Dial;
}

/// The stream a `ws/` link of `O` runs over.
type Stream<O> = <<O as WsOpen>::Dial as StreamDial>::Stream;

/// The `ws/` link over the connections `O` opens, for sessions that count as `N` does: the stream
/// link under WebSocket framing, which the stack the WebSocket links wrap places as its own stream
/// link ([`PlacesStream`]), holding its stream in the place `P` that stack states for every socket
/// of its links ([`crate::erased_socket`]).
pub type WsDriverOf<P, N> = StreamFlow<P, <N as CountKind>::Flag>;

/// Where a WebSocket link of a [`WsLinks`] is placed once its handshake is done: in a cell of the
/// session's when it lent them, and waited on by its owner when the stack says so.
struct WsPlace<N: CountKind> {
    cells: N::Cells,
    owner_waits: bool,
    /// The most every link keeps of the interfaces its stack names
    /// ([`SessionLinks::hold_interfaces_to`]).
    #[cfg(feature = "link-interfaces")]
    interfaces: wz_session_core::link::InterfaceBounds,
    /// Whether every link reads a handshake message longer than its buffer through
    /// ([`SessionLinks::read_handshakes_through`]).
    #[cfg(feature = "handshake-sieve")]
    reads_through: bool,
}

// Not derived: a derive would ask `N: Clone` and `N: Default` of a kind of count.
impl<N: CountKind> Clone for WsPlace<N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<N: CountKind> Copy for WsPlace<N> {}

impl<N: CountKind> Default for WsPlace<N> {
    fn default() -> Self {
        Self {
            cells: Default::default(),
            owner_waits: false,
            #[cfg(feature = "link-interfaces")]
            interfaces: wz_session_core::link::InterfaceBounds::BUILD,
            #[cfg(feature = "handshake-sieve")]
            reads_through: true,
        }
    }
}

/// What every WebSocket link of a [`WsLinks`] is given besides its connection: the session's
/// tables when it lent them, the slots its frames are encoded into, and where it is placed.
struct WsShape<N: CountKind> {
    lent: N::Buffers,
    place: WsPlace<N>,
    tx_slots: usize,
    tx_capacity: usize,
}

// Not derived, as `WsPlace`'s are not.
impl<N: CountKind> Clone for WsShape<N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<N: CountKind> Copy for WsShape<N> {}

impl<N: CountKind> Default for WsShape<N> {
    fn default() -> Self {
        Self {
            lent: Default::default(),
            place: WsPlace::default(),
            tx_slots: 0,
            tx_capacity: 0,
        }
    }
}

impl<N: CountKind> WsShape<N> {
    /// The buffers of one link, claimed as every link's of the stack are.
    fn buffers(&self) -> Result<LinkBuffers<N>, LinkOpenError> {
        self.lent
            .buffers(WS_RX_CAPACITY, self.tx_slots, self.tx_capacity)
    }
}

impl<N: CountKind> WsPlace<N> {
    /// The link over `stream`, whose handshake left `held` bytes of its first frames at the front
    /// of `rx`, placed in `place` by the stack `T` as one of its own links:
    /// [`LinkOpenError::Unsupported`] when the rows of the build cannot name its ends (a `ws/` text
    /// is shorter than the `tcp/` one the question is asked of), refused as the place is when it
    /// has no room.
    fn link<O, T>(
        &self,
        stream: Stream<O>,
        rx: RxOf<N>,
        held: usize,
        tx: TxOf<N>,
        framing: WsFraming,
        place: &mut dyn BodyPlace<T::Body>,
    ) -> Result<(), LinkOpenError>
    where
        O: WsOpen,
        Stream<O>: 'static,
        <N as CountKind>::Flag: HoldsSocket<Stream<O>>,
        T: PlacesStream<N>,
    {
        let owner_waits = self.owner_waits;
        #[cfg(feature = "link-interfaces")]
        let interfaces = self.interfaces;
        #[cfg(feature = "handshake-sieve")]
        let reads_through = self.reads_through;
        let fits = stream_ends_fit(&stream);
        let stream = ErasedSocket::stream(stream).ok_or(LinkOpenError::Unsupported)?;
        T::place(place, &self.cells, fits, |place| {
            let framing = StreamFraming::Ws(framing);
            let link = WsDriverOf::<T::Place, N>::erased_in(place, stream, rx, held, tx, framing);
            if owner_waits {
                link.wait_by_owner();
            }
            #[cfg(feature = "link-interfaces")]
            link.hold_interfaces_to(interfaces);
            #[cfg(feature = "handshake-sieve")]
            link.read_handshakes_through(reads_through);
            link
        })
    }
}

/// A `ws/` dial under way: its connection being made, then its request written and the
/// server's answer read into the buffer of the link it makes.
struct WsDialing<P, N: CountKind> {
    stream: P,
    /// The host name its request names, an address of which is `at`; empty to name `at` itself.
    name: KeptName,
    at: WsLocator,
    rx: RxOf<N>,
    tx: TxOf<N>,
    key: [u8; KEY_LEN],
    keys: MaskKeys,
    /// The bytes of the answer read, once the request is written.
    filled: Option<usize>,
}

impl<P: StreamSocket, N: CountKind> WsDialing<P, N> {
    /// One step of the dial, without waiting: what followed the server's head once it upgraded
    /// the connection, `None` while it has not answered.
    fn step(&mut self) -> Option<Result<usize, LinkOpenError>> {
        if self.filled.is_none() {
            match self.stream.connected() {
                Ok(false) => return None,
                Err(_) => return Some(Err(LinkOpenError::Refused)),
                Ok(true) => {}
            }
            let name = Some(self.name.as_str()).filter(|name| !name.is_empty());
            let sent = send_request(&self.stream, self.rx.bytes(), name, self.at.at, &self.key);
            if let Err(refused) = sent {
                return Some(Err(refused));
            }
            self.filled = Some(0);
        }
        let mut filled = self.filled.unwrap_or(0);
        let read = read_answer(&mut self.stream, self.rx.bytes(), &mut filled, &self.key);
        self.filled = Some(filled);
        read
    }
}

/// The handshake of a `ws/` dial of `O` for sessions that count as `N` does, as a cell holds it:
/// taken out whole once the server answers.
type DialCell<O, N> = RefCell<Option<WsDialing<Stream<O>, N>>>;

/// A `ws/` dial ([`SessionLinks::begin_initiator_in`]): asked at each poll, without waiting, until
/// the server answers its request. Its handshake lies in a cell of the table its link is made in,
/// or on the heap where the stack's links are, so a dial is a handle and its place in a face is
/// the size of the stack's own dials.
/// Its link is placed by the stack `T` the WebSocket links wrap.
pub struct WsDial<O: WsOpen, T, N: CountKind = OneTask> {
    dialing: Option<CellRc<DialCell<O, N>, N>>,
    place: WsPlace<N>,
    placing: PhantomData<fn() -> T>,
}

impl<O: WsOpen, T: PlacesStream<N>, N: CountKind> PendingDial<T::Body, N> for WsDial<O, T, N>
where
    Stream<O>: 'static,
    <N as CountKind>::Flag: HoldsSocket<Stream<O>>,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        let made = self.dialing.as_deref()?.borrow_mut().as_mut()?.step()?;
        // The dial's cell goes back before its link's place is asked for, so a holder that claims
        // one for it holds one cell of the table between the two, as the link alone does.
        let cell = self.dialing.take()?;
        let dialing = cell.borrow_mut().take();
        drop(cell);
        let dialing = dialing?;
        Some(made.and_then(|held| {
            self.place.link::<O, T>(
                dialing.stream,
                dialing.rx,
                held,
                dialing.tx,
                WsFraming::client(dialing.keys),
                place,
            )
        }))
    }

    fn link_cells(&self) -> N::Cells {
        self.place.cells
    }
}

/// A dial of [`WsLinks`] over the stack `T`: the stack's, or a WebSocket one.
pub enum WsLinksDial<D, O: WsOpen, T, N: CountKind = OneTask> {
    /// A dial of the stack the WebSocket links stand beside.
    Links(D),
    /// A `ws/` dial.
    Ws(WsDial<O, T, N>),
}

impl<D, O, T, N> PendingDial<T::Body, N> for WsLinksDial<D, O, T, N>
where
    D: PendingDial<T::Body, N>,
    O: WsOpen,
    T: PlacesStream<N>,
    N: CountKind,
    Stream<O>: 'static,
    <N as CountKind>::Flag: HoldsSocket<Stream<O>>,
{
    fn poll_in(&mut self, place: &mut dyn BodyPlace<T::Body>) -> Option<Result<(), LinkOpenError>> {
        match self {
            Self::Links(dial) => dial.poll_in(place),
            Self::Ws(dial) => dial.poll_in(place),
        }
    }

    fn link_cells(&self) -> N::Cells {
        match self {
            Self::Links(dial) => dial.link_cells(),
            Self::Ws(dial) => dial.link_cells(),
        }
    }

    fn answer_wait(&self) -> Option<LinkWait> {
        match self {
            Self::Links(dial) => dial.answer_wait(),
            Self::Ws(dial) => dial.answer_wait(),
        }
    }

    // The stack's own dials name none.
    const NAMES_ANSWER: bool = <D as PendingDial<T::Body, N>>::NAMES_ANSWER;
}

/// A connection accepted and its request not yet answered.
struct WsAccepting<P, N: CountKind> {
    stream: P,
    rx: RxOf<N>,
    tx: TxOf<N>,
    filled: usize,
    since_us: u64,
}

impl<P: StreamSocket, N: CountKind> WsAccepting<P, N> {
    /// One step of the server's handshake, without waiting: what followed the client's head
    /// once its request is read and answered, `None` while it has not all arrived.
    fn step(&mut self) -> Option<Result<usize, LinkOpenError>> {
        answer_request(&mut self.stream, self.rx.bytes(), &mut self.filled)
    }
}

/// A row of a [`WsListener`]'s table: a connection whose request is still to be answered, or free.
type HandshakeRow<O, N> = Option<WsAccepting<Stream<O>, N>>;

/// The accepting end of a `ws/` port: the stream listener of the stack's dial, and the
/// connections it accepted whose requests are still to be answered, in a table of rows reserved
/// when it opened, as many as the stack's `handshakes`. Its links are placed by the stack `T`.
pub struct WsListener<O: WsOpen, T, N: CountKind> {
    listener: <O::Dial as StreamDial>::Listener,
    opener: O,
    shape: WsShape<N>,
    /// One row for each handshake that may run at once, a connection or free: its length is
    /// fixed when the listener opens, so it never grows.
    accepting: RefCell<Vec<HandshakeRow<O, N>>>,
    placing: PhantomData<fn() -> T>,
}

impl<O: WsOpen, T, N: CountKind> WsListener<O, T, N> {
    /// Whether a row of the table is free for the next connection.
    fn has_room(&self) -> bool {
        self.accepting.borrow().iter().any(Option::is_none)
    }

    /// Whether no row holds a handshake.
    fn idle(&self) -> bool {
        self.accepting.borrow().iter().all(Option::is_none)
    }
}

impl<O: WsOpen, T: PlacesStream<N>, N: CountKind> LinkListener<T::Body, N> for WsListener<O, T, N>
where
    Stream<O>: 'static,
    <N as CountKind>::Flag: HoldsSocket<Stream<O>>,
{
    fn local(&self) -> Locator {
        Locator::ws(self.listener.local())
    }

    fn accept_in(&self, place: &mut dyn BodyPlace<T::Body>) -> Taken {
        // A table with no row free leaves the next connection queued on the port until one is.
        let mut next = None;
        if self.has_room() {
            match self.listener.accept(&mut next) {
                Taken::Link | Taken::Nothing => {}
                refused => return refused,
            }
        }
        if let Some(stream) = next {
            let (rx, tx) = match self.shape.buffers() {
                Ok(buffers) => buffers,
                Err(refused) => return Taken::of(refused),
            };
            let since_us = self.opener.now_us();
            if let Some(row) = self
                .accepting
                .borrow_mut()
                .iter_mut()
                .find(|row| row.is_none())
            {
                *row = Some(WsAccepting {
                    stream,
                    rx,
                    tx,
                    filled: 0,
                    since_us,
                });
            }
        }
        let now = self.opener.now_us();
        let mut answered = None;
        for row in self.accepting.borrow_mut().iter_mut() {
            let Some(one) = row.as_mut() else {
                continue;
            };
            let since_us = one.since_us;
            match one.step() {
                None if now.saturating_sub(since_us) < OPEN_WAIT_US => {}
                // A handshake that failed or ran out of time is let go, its connection closed.
                None | Some(Err(_)) => *row = None,
                Some(Ok(held)) => {
                    answered = row.take().map(|one| (one, held));
                    break;
                }
            }
        }
        let Some((one, held)) = answered else {
            return Taken::Nothing;
        };
        match self.shape.place.link::<O, T>(
            one.stream,
            one.rx,
            held,
            one.tx,
            WsFraming::server(),
            place,
        ) {
            Err(LinkOpenError::Unsupported) => Taken::Nothing,
            made => Taken::written(made),
        }
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.place.cells
    }

    // A connection whose request is still to come is read at the node's own pace: the
    // listener's handle tells only of the next connection, which a table with no row free does
    // not take.
    fn input_wait(&self) -> Option<WaitOn> {
        if self.idle() && self.has_room() {
            self.listener.input_wait()
        } else {
            None
        }
    }

    // With no handshake under way, the port's work is the next connection on the listener's
    // queue, which the wait above finds; a handshake is stepped by each accept, at every step,
    // so its request and its deadline are read on time.
    fn asked_when_ready(&self) -> bool {
        self.idle() && self.has_room() && stream_asked_when_ready(&self.listener)
    }

    // An accept begins the handshake of the connection it took.
    fn accept_may_start_work(&self) -> bool {
        true
    }

    // The listener's wait is the port's while no request is under way (`Self::input_wait`).
    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        self.idle() && self.has_room() && self.listener.waits_for_room()
    }
}

/// Whether the stream listener under a `ws/` port is asked for a connection once its wait found
/// it ready (`StreamListen::asked_when_ready`): always, in a build that links no listener with
/// work of its own (`secure-stream`).
fn stream_asked_when_ready<L: StreamListen + ?Sized>(listener: &L) -> bool {
    #[cfg(feature = "secure-stream")]
    {
        listener.asked_when_ready()
    }
    #[cfg(not(feature = "secure-stream"))]
    {
        let _ = listener;
        true
    }
}

/// The links of the stack `S` and WebSocket links beside them, over the connections `O` opens: a
/// `ws/` locator is dialled and listened on here, any other is the stack's. WebSocket links take
/// their buffers and cells from what the session lends the stack, and are placed by the stack as
/// its own stream links ([`PlacesStream`]), read as it reads every link of its own. `N` is how the
/// sessions they serve count the handles on a link, as `S`'s sessions do.
pub struct WsLinks<S, O, N: CountKind = OneTask> {
    links: S,
    opener: O,
    shape: WsShape<N>,
    handshakes: usize,
}

impl<S, O: WsOpen> WsLinks<S, O> {
    /// The links of `links`, and WebSocket links over the connections `opener` opens, whose
    /// listeners each answer as many as `handshakes` requests at once (a session's
    /// `accept_pending`), each in a row of a table a listener reserves when it opens.
    pub fn new(links: S, opener: O, handshakes: usize) -> Self {
        Self {
            links,
            opener,
            shape: WsShape::default(),
            handshakes,
        }
    }
}

impl<S, O: WsOpen, N: CountKind> WsLinks<S, O, N> {
    /// The same links, for sessions that count the handles on a link as `M` does, over `links`,
    /// the stack's links counted so: asked before a session is opened over them, which is when it
    /// lends them its cells.
    pub fn counted_by<M: CountKind, T>(self, links: T) -> WsLinks<T, O, M> {
        debug_assert!(
            self.shape.place.cells.table().is_none() && self.shape.lent.tables().is_none(),
            "cells and buffers are lent after the links are made"
        );
        WsLinks {
            links,
            opener: self.opener,
            shape: WsShape {
                lent: Default::default(),
                place: WsPlace {
                    cells: Default::default(),
                    owner_waits: self.shape.place.owner_waits,
                    #[cfg(feature = "link-interfaces")]
                    interfaces: self.shape.place.interfaces,
                    #[cfg(feature = "handshake-sieve")]
                    reads_through: self.shape.place.reads_through,
                },
                tx_slots: self.shape.tx_slots,
                tx_capacity: self.shape.tx_capacity,
            },
            handshakes: self.handshakes,
        }
    }

    /// WebSocket links whose owner waits for their input, as the stack's links that are told so.
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.shape.place.owner_waits = true;
        self
    }

    /// WebSocket links that lend the session `slots` buffers of `bytes` each to encode its
    /// frames into; by default a slot holds the largest batch behind its header.
    #[must_use]
    pub fn with_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx_slots = slots;
        self.shape.tx_capacity = bytes;
        self
    }

    /// A dial of `at`, an address of `peer`: a cell claimed for its handshake, the connection
    /// begun, the link's buffers claimed and the client's key and mask keys drawn, so what the
    /// server answers is read into the link's buffer. The cell is claimed first, so a dial the
    /// table has no cell for is refused before it connects.
    fn dial_ws(&self, at: WsLocator, peer: DialPeer<'_>) -> Result<WsDial<O, S, N>, LinkOpenError>
    where
        O: Clone,
    {
        if !<O::Dial as StreamDial>::CARRIED || (at.at.is_ipv6() && !<O::Dial as StreamDial>::IPV6)
        {
            return Err(LinkOpenError::Unsupported);
        }
        let name = KeptName::try_from(peer.host_name().unwrap_or_default())
            .map_err(|_| LinkOpenError::Unsupported)?;
        let cell = CellRc::<DialCell<O, N>, N>::try_claim_of(&self.shape.place.cells)?;
        let (key, keys) = client_keys(&self.opener)?;
        let (rx, tx) = self.shape.buffers()?;
        let stream = self.opener.stream_dial().dial_started(at.at)?;
        let dialing = cell
            .made(|place| {
                place.write(RefCell::new(Some(WsDialing {
                    stream,
                    name,
                    at,
                    rx,
                    tx,
                    key,
                    keys,
                    filled: None,
                })))
            })
            .ok_or(LinkOpenError::Exhausted)?;
        Ok(WsDial {
            dialing: Some(dialing),
            place: self.shape.place,
            placing: PhantomData,
        })
    }
}

/// The source of the stack these links wrap, whose platform they run on.
impl<S: crate::session_runtime::LinksEntropy, O, N: CountKind> crate::session_runtime::LinksEntropy
    for WsLinks<S, O, N>
{
    type Source = S::Source;
}

impl<S, O, N: CountKind> SessionLinks<N> for WsLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: WsOpen + Clone + 'static,
    Stream<O>: 'static,
    <N as CountKind>::Flag: HoldsSocket<Stream<O>>,
{
    // A WebSocket link is one of the wrapped stack's own stream links, placed by it: its set closed
    // reads it with no table, an open one behind the link's tables.
    type Body = S::Body;

    type Pump = S::Pump;

    type Dial = WsLinksDial<S::Dial, O, S, N>;

    // The groups of the stack these links wrap, which joins every group they are asked for.
    type Group = S::Group;

    type Listener = ListenerBeside<S::Listener, WsListener<O, S, N>>;

    const IPV6: bool = S::IPV6;

    // The links of the stack beneath, and its groups, are this stack's.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = S::DATAGRAMS_HOLD;

    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = S::GROUPS_HOLD;

    // A name is resolved by the network the stack's IP links are opened on.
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

    // A WebSocket link is made by its handshake, which runs on the session's turns: only a dial
    // begun and asked again there waits for the server (`Self::begin_initiator_in`), bounded by the
    // session's open deadline. An open that is not asked again would hold its caller's thread for
    // the whole handshake, so it is refused, and no connection is begun for it.
    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_ws() {
            Some(_) => Err(LinkOpenError::Unsupported),
            None => self.links.open_initiator_in(to, place),
        }
    }

    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.shape.lent = tables;
        self.links.lend_buffers(tables);
    }

    // A stack that places its links on the heap has the WebSocket links placed there too. A cell
    // holds a link or the handshake of a dial that becomes one.
    const LINK_CELL_BYTES: usize = match S::LINK_CELL_BYTES {
        0 => 0,
        links => crate::link_cells::larger_cell(
            crate::link_cells::larger_cell(links, CellRc::<WsDriverOf<S::Place, N>>::cell_bytes()),
            CellRc::<DialCell<O, N>>::cell_bytes(),
        ),
    };

    fn lend_cells(&mut self, cells: N::Cells) {
        self.shape.place.cells = cells;
        self.links.lend_cells(cells);
    }

    fn link_cells(&self) -> N::Cells {
        self.shape.place.cells
    }

    // The stack's own links and those of the stack it wraps are told alike.
    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        self.shape.place.reads_through = through;
        self.links.read_handshakes_through(through);
    }

    // The stack's own links and the IP links it wraps are held alike.
    #[cfg(feature = "link-interfaces")]
    fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        self.shape.place.interfaces = bounds;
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

    // A dial is handed the endpoint it reaches: a `ws/` request names its host, and a secure channel
    // of the wrapped stack checks the server by it.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<S::Body>,
    ) -> Result<(), LinkOpenError> {
        match to.as_ws() {
            Some(at) => self
                .dial_ws(at, peer)
                .map(|dial| keep.keep(WsLinksDial::Ws(dial))),
            None => self.links.begin_initiator_for(
                to,
                peer,
                |dial| keep.keep(WsLinksDial::Links(dial)),
                place,
            ),
        }
    }

    // The stack beside is handed the text and the row, which state its socket's options and name its
    // material; a `ws/` endpoint's options are refused by its reader, as upstream's link reads none.
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        if at.as_ws().is_some() {
            return self.open_listener(at);
        }
        self.links
            .open_listener_for(at, endpoint, row)
            .map(ListenerBeside::Stack)
    }

    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        let Some(at) = at.as_ws() else {
            return self.links.open_listener(at).map(ListenerBeside::Stack);
        };
        let listener = self.opener.stream_dial().listen(at.at)?;
        Ok(ListenerBeside::Own(WsListener {
            listener,
            opener: self.opener.clone(),
            shape: self.shape,
            accepting: RefCell::new(
                core::iter::repeat_with(|| None)
                    .take(self.handshakes)
                    .collect(),
            ),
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
impl<S, O, N> PlacesStream<N> for WsLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: WsOpen + Clone + 'static,
    Stream<O>: 'static,
    <N as CountKind>::Flag: HoldsSocket<Stream<O>>,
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
