// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over a Unix-domain stream socket on this host (`unixsock-stream/`), as
//! zenoh's unixsock-stream link makes one, and the stack that opens it beside the links of another.
//!
//! A platform supplies a [`UnixsockOpen`]: it connects to a path, listens on one and takes the
//! connections queued there ([`UnixsockListen`]), each a [`UnixSocket`]. The rest is here,
//! written once. The batches cross the socket as over any stream, behind their length, through the
//! stream link ([`StreamFlow`](crate::stream_link::StreamFlow)) over a [`UnixsockStream`].
//!
//! A link names its two ends as upstream's does: a dial its own end by a fresh UUID, since a
//! socket that connects is bound to no path, and the peer's by the path it dialled
//! (`io/zenoh-links/zenoh-link-unixsock_stream/src/unicast.rs` @
//! `PathBuf::from(format!("{}", Uuid::new_v4()))`); a listener its own end by its path and the
//! peer's by a fresh UUID (`io/zenoh-links/zenoh-link-unixsock_stream/src/unicast.rs` @
//! `let dst_path = format!("{}", Uuid::new_v4());`).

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
    LinkListener, ListenerBeside, Locator, OpenedLink, SessionLinks, UnixsockLocator, WaitOn,
};
use crate::stream_link::{StreamEnds, StreamFlow, StreamSocket};

/// One connected Unix-domain stream socket, as a platform reads and writes it: what a
/// [`UnixsockStream`] holds. Only the one thread that drives the link touches it.
pub trait UnixSocket: Sized {
    /// Why a call failed, as the platform reports it. `Copy`, because a link keeps the last
    /// failure for the deploy to report.
    type Error: Copy + Debug;

    /// Whether [`Self::write`] returns without waiting ([`StreamSocket::WRITES_NOW`]).
    const WRITES_NOW: bool = false;

    /// What a link ended by `error` lost its link for ([`StreamSocket::lost_cause_of`]).
    fn lost_cause_of(error: &Self::Error) -> LostCause {
        let _ = error;
        LostCause::OsError(0)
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

    /// End the connection both ways ([`StreamSocket::shutdown`]).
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

/// The accepting end of a path, as a platform holds it: one listener holds a path.
pub trait UnixsockListen {
    /// The socket an accept yields.
    type Socket: UnixSocket;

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

/// How a stack opens the sockets its `unixsock-stream/` links run over: a value the stack holds.
pub trait UnixsockOpen {
    /// The socket this platform connects.
    type Socket: UnixSocket;
    /// The listener this platform opens, which yields the same socket.
    type Listener: UnixsockListen<Socket = Self::Socket>;

    /// Connect to the socket at `path`: [`LinkOpenError::Refused`] when no listener takes it,
    /// [`LinkOpenError::Exhausted`] when the platform had no socket to give,
    /// [`LinkOpenError::Unsupported`] for a path the platform cannot name a socket by.
    fn connect(&self, path: &str) -> Result<Self::Socket, LinkOpenError>;

    /// Listen on `path`: [`LinkOpenError::AddressInUse`] when another listener holds it.
    fn listen(&self, path: &str) -> Result<Self::Listener, LinkOpenError>;

    /// Sixteen random bytes, which name an end bound to no path ([`unnamed_end`]).
    fn random_name(&self) -> [u8; 16];
}

/// The name of an end bound to no path: a version 4 UUID of `random`, as upstream's
/// `Uuid::new_v4()` writes one, in lowercase and hyphenated.
pub fn unnamed_end(random: [u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = random;
    // The version (4) and the variant (RFC 4122) of a random UUID.
    if let Some(version) = bytes.get_mut(6) {
        *version = (*version & 0x0f) | 0x40;
    }
    if let Some(variant) = bytes.get_mut(8) {
        *variant = (*variant & 0x3f) | 0x80;
    }
    let mut name = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            name.push('-');
        }
        for nibble in [byte >> 4, byte & 0x0f] {
            name.push(char::from(
                HEX.get(usize::from(nibble)).copied().unwrap_or(b'0'),
            ));
        }
    }
    name
}

/// A connected socket and the names of its two ends, as the link reports them.
pub struct UnixsockStream<T> {
    socket: T,
    local: String,
    peer: String,
}

impl<T: UnixSocket> StreamSocket for UnixsockStream<T> {
    type Error = T::Error;

    const WRITES_NOW: bool = T::WRITES_NOW;

    fn lost_cause_of(error: &T::Error) -> LostCause {
        T::lost_cause_of(error)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::UnixsockStream {
            local: &self.local,
            peer: &self.peer,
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

    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, T::Error> {
        self.socket.try_read(buf)
    }

    fn shutdown(&self) {
        self.socket.shutdown();
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.socket.input_wait()
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.socket.room_wait()
    }
}

/// The link over a socket, as a stack of the heap profile holds it: placed by the stack the
/// unixsock-stream links wrap as its own stream link ([`PlacesStream`]).
pub type UnixsockDriver<P, N> = StreamFlow<P, <N as CountKind>::Flag>;

/// The accepting end of a `unixsock-stream/` path: the platform's listener, each connection it
/// takes made a link of its own, placed by the stack `T` the unixsock-stream links wrap.
pub struct UnixsockListener<O: UnixsockOpen, T, N: CountKind> {
    opener: O,
    at: UnixsockLocator,
    shape: WrappedShape<N>,
    listener: O::Listener,
    placing: PhantomData<fn() -> T>,
}

impl<O, T, N> LinkListener<T::Pump, N> for UnixsockListener<O, T, N>
where
    O: UnixsockOpen,
    O::Socket: 'static,
    <N as CountKind>::Flag: HoldsSocket<UnixsockStream<O::Socket>>,
    T: PlacesStream<N>,
    N: CountKind,
{
    fn local(&self) -> Locator {
        Locator::UnixsockStream(self.at)
    }

    fn accept(&self) -> Result<Option<OpenedLink<T::Pump, N>>, LinkOpenError> {
        let Some(socket) = self.listener.accept()? else {
            return Ok(None);
        };
        let stream = UnixsockStream {
            socket,
            local: String::from(self.at.path.as_str()),
            peer: unnamed_end(self.opener.random_name()),
        };
        self.shape.link::<_, T>(stream).map(Some)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.listener.input_wait()
    }
}

/// The links of the stack `S` and unixsock-stream links beside them, over the sockets `O`
/// opens: a `unixsock-stream/` locator is dialled and listened on here, any other is the
/// stack's. Unixsock-stream links take their buffers and cells from what the session lends the
/// stack, and are placed by the stack as its own stream links ([`PlacesStream`]). `N` is how the
/// sessions they serve count the handles on a link, as `S`'s sessions do.
pub struct UnixsockLinks<S, O, N: CountKind = OneTask> {
    links: S,
    opener: O,
    shape: WrappedShape<N>,
}

impl<S, O: UnixsockOpen> UnixsockLinks<S, O> {
    /// The links of `links`, and unixsock-stream links over the sockets `opener` opens.
    pub fn new(links: S, opener: O) -> Self {
        Self {
            links,
            opener,
            shape: WrappedShape::default(),
        }
    }
}

impl<S, O: UnixsockOpen, N: CountKind> UnixsockLinks<S, O, N> {
    /// The same links, for sessions that count the handles on a link as `M` does, over `links`,
    /// the stack's links counted so: asked before a session is opened over them, which is when it
    /// lends them its cells.
    pub fn counted_by<M: CountKind, T>(self, links: T) -> UnixsockLinks<T, O, M> {
        UnixsockLinks {
            links,
            opener: self.opener,
            shape: self.shape.counted_by(),
        }
    }

    /// Unixsock-stream links whose owner waits for their input, as the stack's links that are
    /// told so.
    #[must_use]
    pub fn waited_by_owner(mut self) -> Self {
        self.shape.owner_waits = true;
        self
    }

    /// Unixsock-stream links that lend the session `slots` buffers of `bytes` each to encode its
    /// frames into.
    #[must_use]
    pub fn with_tx_buffers(mut self, slots: usize, bytes: usize) -> Self {
        self.shape.tx_slots = slots;
        self.shape.tx_capacity = bytes;
        self
    }
}

impl<S, O, N: CountKind> UnixsockLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: UnixsockOpen,
    O::Socket: 'static,
    <N as CountKind>::Flag: HoldsSocket<UnixsockStream<O::Socket>>,
{
    /// The link to the listener `at` names, its connection made: this end named by a fresh UUID,
    /// the peer's by the path (`io/zenoh-links/zenoh-link-unixsock_stream/src/unicast.rs` @
    /// `async fn new_link(&self, endpoint: EndPoint) -> ZResult<LinkUnicast> {`).
    fn dial(&self, at: UnixsockLocator) -> Result<OpenedLink<S::Pump, N>, LinkOpenError> {
        let path = at.path.as_str();
        let socket = self.opener.connect(path)?;
        let stream = UnixsockStream {
            socket,
            local: unnamed_end(self.opener.random_name()),
            peer: String::from(path),
        };
        self.shape.link::<_, S>(stream)
    }
}

impl<S, O, N: CountKind> SessionLinks<N> for UnixsockLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: UnixsockOpen + Clone + 'static,
    O::Socket: 'static,
    O::Listener: 'static,
    <N as CountKind>::Flag: HoldsSocket<UnixsockStream<O::Socket>>,
{
    // A unixsock-stream link is one of the wrapped stack's own stream links, placed by it.
    type Pump = S::Pump;

    // A connection to a path is made when it is asked for, so the dial is the stack's own form
    // of a link made at once.
    type Dial = S::Dial;

    type Group = S::Group;

    type Listener = ListenerBeside<S::Listener, UnixsockListener<O, S, N>>;

    const IPV6: bool = S::IPV6;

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

    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<S::Pump, N>, LinkOpenError> {
        self.links.open_acceptor(port)
    }

    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<S::Pump, N>, LinkOpenError> {
        match to.as_unixsock_stream() {
            Some(at) => self.dial(at),
            None => self.links.open_initiator(to),
        }
    }

    fn lend_buffers(&mut self, tables: N::Buffers) {
        self.shape.lent = tables;
        self.links.lend_buffers(tables);
    }

    // A stack that places its links on the heap has the unixsock-stream links placed there too.
    const LINK_CELL_BYTES: usize = match S::LINK_CELL_BYTES {
        0 => 0,
        links => crate::link_cells::larger_cell(
            links,
            CellRc::<UnixsockDriver<S::Place, N>>::cell_bytes(),
        ),
    };

    fn lend_cells(&mut self, cells: N::Cells) {
        self.shape.cells = cells;
        self.links.lend_cells(cells);
    }

    #[cfg(feature = "dial-in-flight")]
    fn dial_in_flight(&mut self, in_flight: bool) {
        self.links.dial_in_flight(in_flight);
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
    fn lend_ports(&mut self, ports: N::Ports) -> Result<(), usize> {
        self.links.lend_ports(ports)
    }

    fn lend_groups(&mut self, groups: N::Groups) {
        self.links.lend_groups(groups);
    }

    fn begin_initiator(&self, to: Locator) -> Result<Self::Dial, LinkOpenError> {
        self.begin_initiator_for(to, crate::stream_link::DialPeer::NONE)
    }

    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: crate::stream_link::DialPeer<'_>,
    ) -> Result<Self::Dial, LinkOpenError> {
        match to.as_unixsock_stream() {
            Some(at) => self.dial(at).map(S::Dial::from),
            None => self.links.begin_initiator_for(to, peer),
        }
    }

    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        let Some(at) = at.as_unixsock_stream() else {
            return self.links.open_listener(at).map(ListenerBeside::Stack);
        };
        let listener = self.opener.listen(at.path.as_str())?;
        Ok(ListenerBeside::Own(UnixsockListener {
            opener: self.opener.clone(),
            at,
            shape: self.shape,
            listener,
            placing: PhantomData,
        }))
    }

    fn open_group(&self, endpoint: &str, group: &GroupLocator) -> Result<S::Group, LinkOpenError> {
        self.links.open_group(endpoint, group)
    }
}

/// The stream links a stack wrapping these makes are placed by the stack these wrap, as these
/// place their own.
impl<S, O, N> PlacesStream<N> for UnixsockLinks<S, O, N>
where
    S: PlacesStream<N> + 'static,
    O: UnixsockOpen + Clone + 'static,
    O::Socket: 'static,
    O::Listener: 'static,
    <N as CountKind>::Flag: HoldsSocket<UnixsockStream<O::Socket>>,
    N: CountKind,
{
    type Place = S::Place;
    type Placed = S::Placed;

    fn place(
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(
            &mut core::mem::MaybeUninit<StreamFlow<S::Place, N::Flag>>,
        ) -> &mut StreamFlow<S::Place, N::Flag>,
    ) -> Result<Self::Placed, LinkOpenError> {
        S::place(cells, fits, make)
    }

    fn opened(placed: Self::Placed) -> OpenedLink<Self::Pump, N> {
        S::opened(placed)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use alloc::collections::{BTreeMap, VecDeque};
    use alloc::rc::Rc;
    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};
    use core::net::{Ipv4Addr, SocketAddr};

    use wz_session_core::link::{LinkEndsText, LinkSendOutcome};
    use wz_session_core::reliability::Reliability;

    use crate::ip_stack::OwnedHeapLink;
    use crate::session_drive::{Dialled, NoWaits, PendingDial, SessionDatagramLink, UnixsockPath};

    /// The bytes written one way and not read yet.
    type Queue = Rc<RefCell<VecDeque<u8>>>;

    /// One end of a connection of the test: it reads one queue and writes the other.
    struct TestSocket {
        read: Queue,
        write: Queue,
    }

    impl UnixSocket for TestSocket {
        type Error = ();

        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            self.write.borrow_mut().extend(bytes.iter().copied());
            Ok(bytes.len())
        }

        fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, ()> {
            let mut queue = self.read.borrow_mut();
            if queue.is_empty() {
                return Ok(None);
            }
            let read = buf.len().min(queue.len());
            for (slot, byte) in buf.iter_mut().zip(queue.drain(..read)) {
                *slot = byte;
            }
            Ok(Some(read))
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn shutdown(&self) {}
    }

    /// The connections queued on each listened path; a path absent from the map has no listener.
    type Pending = Rc<RefCell<VecDeque<TestSocket>>>;

    /// The host's sockets, as the test keeps them: the listened paths, and the draws of the names.
    #[derive(Default)]
    struct Host {
        listening: RefCell<BTreeMap<String, Pending>>,
        draws: Cell<u8>,
    }

    #[derive(Clone, Default)]
    struct TestOpen(Rc<Host>);

    struct TestListener(Pending);

    impl UnixsockListen for TestListener {
        type Socket = TestSocket;

        fn accept(&self) -> Result<Option<TestSocket>, LinkOpenError> {
            Ok(self.0.borrow_mut().pop_front())
        }
    }

    impl UnixsockOpen for TestOpen {
        type Socket = TestSocket;
        type Listener = TestListener;

        fn connect(&self, path: &str) -> Result<TestSocket, LinkOpenError> {
            let listening = self.0.listening.borrow();
            let pending = listening.get(path).ok_or(LinkOpenError::Refused)?;
            let (there, back) = (Queue::default(), Queue::default());
            pending.borrow_mut().push_back(TestSocket {
                read: Rc::clone(&there),
                write: Rc::clone(&back),
            });
            Ok(TestSocket {
                read: back,
                write: there,
            })
        }

        fn listen(&self, path: &str) -> Result<TestListener, LinkOpenError> {
            let mut listening = self.0.listening.borrow_mut();
            if listening.contains_key(path) {
                return Err(LinkOpenError::AddressInUse);
            }
            let pending = Pending::default();
            listening.insert(String::from(path), Rc::clone(&pending));
            Ok(TestListener(pending))
        }

        fn random_name(&self) -> [u8; 16] {
            let draw = self.0.draws.get();
            self.0.draws.set(draw.wrapping_add(1));
            [draw; 16]
        }
    }

    /// A stack with no link of its own, which counts the dials it was asked for.
    #[derive(Default)]
    struct NoLinks {
        dials: Cell<usize>,
    }

    impl SessionLinks for NoLinks {
        type Pump = OwnedHeapLink;
        type Dial = Dialled<OwnedHeapLink>;
        type Group = crate::group_transport::NoGroup;
        type Listener = crate::session_drive::NoListener<OwnedHeapLink>;
        type Waits = NoWaits;

        fn waits(&self) -> NoWaits {
            NoWaits
        }

        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            self.dials.set(self.dials.get() + 1);
            Err(LinkOpenError::Unsupported)
        }
    }

    crate::ip_link::places_behind_tables!(NoLinks, UnixsockStream<TestSocket>);

    fn sock(path: &str) -> Locator {
        Locator::UnixsockStream(UnixsockLocator {
            path: UnixsockPath::new(path).expect("a path a row holds"),
        })
    }

    fn links(open: &TestOpen) -> UnixsockLinks<NoLinks, TestOpen> {
        UnixsockLinks::new(NoLinks::default(), open.clone())
    }

    /// The texts a link reports as its own end and the one it writes to.
    fn ends(link: &OpenedLink<OwnedHeapLink>) -> Option<(String, String)> {
        link.sink().link_endpoints().map(|ends| {
            (
                String::from(ends.src.as_str()),
                String::from(ends.dst.as_str()),
            )
        })
    }

    /// A dial and a listener on one path make a link each over the one connection, named as
    /// upstream names them: the dial's own end by a UUID and the peer's by the path, the
    /// listener's own end by the path and the peer's by a UUID; and the bytes one end sends the
    /// other reads. Turned red by ends named the wrong way round, or a dial that waits for a
    /// handshake the link does not have.
    #[test]
    fn a_dial_and_a_listener_make_a_link_named_as_upstream_names_it() {
        let open = TestOpen::default();
        let links = links(&open);
        let listener = links.open_listener(sock("/tmp/s")).expect("a listener");
        assert_eq!(listener.local(), sock("/tmp/s"));
        assert!(listener.accept().expect("a sound listener").is_none());
        let mut dial = links.begin_initiator(sock("/tmp/s")).expect("a dial");
        let dialled = match dial.poll() {
            Some(Ok(link)) => link,
            _ => panic!("a connection to a path is made when it is asked for"),
        };
        let accepted = listener
            .accept()
            .expect("a sound listener")
            .expect("the dial's connection is queued");
        assert_eq!(
            ends(&dialled),
            Some((
                String::from("unixsock-stream/00000000-0000-4000-8000-000000000000"),
                String::from("unixsock-stream//tmp/s"),
            ))
        );
        assert_eq!(
            ends(&accepted),
            Some((
                String::from("unixsock-stream//tmp/s"),
                String::from("unixsock-stream/01010101-0101-4101-8101-010101010101"),
            ))
        );
        assert_eq!(
            dialled.sink().send_blocking(b"abc", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        let mut got = Vec::new();
        assert!(accepted
            .pump()
            .recv_with(&mut |batch| got.extend_from_slice(batch)));
        assert_eq!(got, b"abc");
    }

    /// A path no listener holds refuses a dial, by either way of dialling, and one listener holds
    /// a path. Turned red by a dial that makes a link over nothing, or a listener that shares a
    /// path.
    #[test]
    fn no_listener_refuses_a_dial_and_one_listener_holds_a_path() {
        let open = TestOpen::default();
        let links = links(&open);
        assert!(matches!(
            links.begin_initiator(sock("/tmp/s")),
            Err(LinkOpenError::Refused)
        ));
        assert!(matches!(
            links.open_initiator(sock("/tmp/s")),
            Err(LinkOpenError::Refused)
        ));
        let _first = links.open_listener(sock("/tmp/s")).expect("a listener");
        assert!(matches!(
            links.open_listener(sock("/tmp/s")),
            Err(LinkOpenError::AddressInUse)
        ));
    }

    /// A locator of another kind is the stack's to dial and listen on. Turned red by a combinator
    /// that takes every locator.
    #[test]
    fn a_locator_of_another_kind_is_the_stacks() {
        let open = TestOpen::default();
        let links = links(&open);
        let udp = Locator::udp(SocketAddr::from((Ipv4Addr::LOCALHOST, 7447)));
        assert!(links.begin_initiator(udp).is_err());
        assert_eq!(links.links.dials.get(), 1);
        assert!(links.open_listener(udp).is_err());
        assert!(open.0.listening.borrow().is_empty());
    }

    /// An end bound to no path is named by a version 4 UUID of its random bytes, written as
    /// upstream's `Uuid::new_v4()` writes one. Turned red by a name without the version or the
    /// variant bits, or with its hyphens elsewhere.
    #[test]
    fn an_unnamed_end_is_a_version_4_uuid_of_its_random_bytes() {
        let bytes: [u8; 16] = core::array::from_fn(|index| index as u8);
        assert_eq!(unnamed_end(bytes), "00010203-0405-4607-8809-0a0b0c0d0e0f");
        assert_eq!(
            unnamed_end([0xff; 16]),
            "ffffffff-ffff-4fff-bfff-ffffffffffff"
        );
    }
}
