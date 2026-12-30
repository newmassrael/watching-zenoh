// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over a vsock socket (`vsock/`), between a virtual machine and its host or
//! another machine of the host, as zenoh's vsock link makes one: a family of the links over a
//! connected socket ([`crate::sock_stream_link`]), which frames, places and stacks them.
//!
//! A platform supplies a [`VsockOpen`]: it connects to a context and a port, listens on one and
//! takes the connections queued there, each a [`FamilySocket`], and tells the address of each
//! end. What is the family's own is here: which locators are its, and how a link names its two
//! ends, by the addresses the socket has, as upstream's does
//! (`io/zenoh-links/zenoh-link-vsock/src/unicast.rs` @
//! `Arc::new(LinkUnicastVsock::new(stream, local_addr, peer_addr));`). Each address is written
//! `<cid>:<port>` in numbers, as the tokio engine writes it, so an end's name dials again what it
//! names; upstream writes the address's `Display`, which no locator reads back.

use alloc::string::String;

use wz_session_core::transport_refusal::LinkOpenError;

use crate::link_cells::OneTask;
use crate::session_drive::{Locator, VsockLocator};
use crate::sock_stream_link::{
    FamilyListen, FamilySocket, SockEnds, SockFamilyOpen, SockStreamLinks,
};
use crate::stream_link::SockFamily;

/// How a stack opens the sockets its `vsock/` links run over: a value the stack holds.
pub trait VsockOpen {
    /// The socket this platform connects.
    type Socket: FamilySocket;
    /// The listener this platform opens, which yields the same socket.
    type Listener: FamilyListen<Socket = Self::Socket>;

    /// Begin a connection to `at`, which the socket tells the end of
    /// ([`FamilySocket::connected`]): [`LinkOpenError::Refused`] when no listener takes it,
    /// [`LinkOpenError::Exhausted`] when the platform had no socket to give,
    /// [`LinkOpenError::Unsupported`] when the host has no vsock transport.
    fn connect(&self, at: VsockLocator) -> Result<Self::Socket, LinkOpenError>;

    /// Listen on `at`: [`LinkOpenError::AddressInUse`] when another listener holds it.
    fn listen(&self, at: VsockLocator) -> Result<Self::Listener, LinkOpenError>;

    /// The address of `socket`'s own end; `None` when the platform cannot tell it.
    fn local_of(&self, socket: &Self::Socket) -> Option<VsockLocator>;

    /// The address of `socket`'s peer; `None` when the platform cannot tell it.
    fn peer_of(&self, socket: &Self::Socket) -> Option<VsockLocator>;

    /// Where `listener` holds: the port the kernel chose for one asked at `VMADDR_PORT_ANY`.
    fn bound_of(&self, listener: &Self::Listener) -> Option<VsockLocator>;
}

/// The longest name a socket's address gives an end is held whole where a link's ends are.
const _: () = assert!(
    crate::session_drive::LONGEST_VSOCK_LOCATOR_LEN
        <= wz_session_core::locator_directory::LOCATOR_TEXT_BYTES,
    "a vsock end's locator is within MAX_LOCATOR_LEN"
);

/// The name of an end at `at`: its address, `<cid>:<port>`.
fn end_name(at: VsockLocator) -> String {
    let mut name = String::new();
    at.write_address(&mut name);
    name
}

/// The vsock sockets `O` opens, as a family of the session's links.
#[derive(Debug, Clone, Copy, Default)]
pub struct Vsock<O>(pub O);

impl<O: VsockOpen> SockFamilyOpen for Vsock<O> {
    type At = VsockLocator;
    type Socket = O::Socket;
    type Listener = O::Listener;

    const FAMILY: SockFamily = SockFamily::Vsock;

    fn at(locator: Locator) -> Option<VsockLocator> {
        locator.as_vsock()
    }

    fn locator(at: VsockLocator) -> Locator {
        Locator::Vsock(at)
    }

    fn connect(&self, at: VsockLocator) -> Result<O::Socket, LinkOpenError> {
        self.0.connect(at)
    }

    // A socket whose ends the platform cannot tell is no link, as upstream's dial fails on its
    // `local_addr()?` (`io/zenoh-links/zenoh-link-vsock/src/unicast.rs` @
    // `let local_addr = stream.local_addr()?;`).
    fn dialled(&self, _at: VsockLocator, socket: &O::Socket) -> Result<SockEnds, LinkOpenError> {
        let local = self.0.local_of(socket).ok_or(LinkOpenError::Refused)?;
        let peer = self.0.peer_of(socket).ok_or(LinkOpenError::Refused)?;
        Ok(SockEnds {
            local: end_name(local),
            peer: end_name(peer),
        })
    }

    // The listener holds where the kernel bound it, a port asked for at `VMADDR_PORT_ANY` the
    // one it chose, as upstream writes the listener's locator from its `local_addr()`
    // (`io/zenoh-links/zenoh-link-vsock/src/unicast.rs` @
    // `let local_addr = listener.local_addr()?;`).
    fn listen(&self, at: VsockLocator) -> Result<(O::Listener, VsockLocator), LinkOpenError> {
        let listener = self.0.listen(at)?;
        let bound = self.0.bound_of(&listener).ok_or(LinkOpenError::Refused)?;
        Ok((listener, bound))
    }

    // An accepted link's own end is the listener's address, as upstream names it by the
    // listener's `local_addr()`, and the peer's the address its socket reports.
    fn accepted(&self, at: VsockLocator, socket: &O::Socket) -> Option<SockEnds> {
        let peer = self.0.peer_of(socket)?;
        Some(SockEnds {
            local: end_name(at),
            peer: end_name(peer),
        })
    }
}

/// The links of the stack `S` and vsock links beside them, over the sockets `O` opens: a
/// `vsock/` locator is dialled and listened on here, any other is the stack's.
pub type VsockLinks<S, O, N = OneTask> = SockStreamLinks<S, Vsock<O>, N>;

impl<S, O: VsockOpen> SockStreamLinks<S, Vsock<O>> {
    /// The links of `links`, and vsock links over the sockets `opener` opens.
    pub fn new(links: S, opener: O) -> Self {
        Self::over(links, Vsock(opener))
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
    use core::ffi::c_int;
    use core::net::{Ipv4Addr, SocketAddr};

    use wz_session_core::link::{LinkEndsText, LinkSendOutcome};
    use wz_session_core::locator::{VMADDR_CID_ANY, VMADDR_PORT_ANY};
    use wz_session_core::reliability::Reliability;

    use crate::ip_stack::OwnedHeapLink;
    use crate::session_drive::{
        Dialled, LinkListener, NoWaits, OpenedLink, SessionDatagramLink, SessionLinks,
    };
    use crate::sock_stream_link::SockStream;

    /// The bytes written one way and not read yet.
    type Queue = Rc<RefCell<VecDeque<u8>>>;

    /// One end of a connection of the test: it reads one queue and writes the other, and knows
    /// both ends' addresses.
    struct TestSocket {
        read: Queue,
        write: Queue,
        local: VsockLocator,
        peer: Option<VsockLocator>,
        made: Rc<Cell<Result<bool, LinkOpenError>>>,
        waited_us: Rc<Cell<u64>>,
    }

    impl FamilySocket for TestSocket {
        type Error = ();

        fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn connected(&self) -> Result<bool, LinkOpenError> {
            self.made.get()
        }

        // A connection made has room; one under way spends the wait.
        fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
            if self.made.get() == Ok(true) {
                return (true, 0);
            }
            self.waited_us.set(self.waited_us.get() + timeout_us);
            (false, timeout_us)
        }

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

    /// The connections queued on each listened address.
    type Pending = Rc<RefCell<VecDeque<TestSocket>>>;

    /// The host's vsock transport, as the test keeps it: this machine's context, the listened
    /// addresses, the next port the kernel gives, whether it tells a peer's address, what it says
    /// of the connections begun, and the time its sockets were waited on for.
    struct Host {
        cid: u32,
        listening: RefCell<BTreeMap<(u32, u32), Pending>>,
        next_port: Cell<u32>,
        tells_peers: Cell<bool>,
        made: Rc<Cell<Result<bool, LinkOpenError>>>,
        waited_us: Rc<Cell<u64>>,
    }

    #[derive(Clone)]
    struct TestOpen(Rc<Host>);

    impl Default for TestOpen {
        fn default() -> Self {
            Self(Rc::new(Host {
                cid: 3,
                listening: RefCell::default(),
                next_port: Cell::new(1024),
                tells_peers: Cell::new(true),
                made: Rc::new(Cell::new(Ok(true))),
                waited_us: Rc::default(),
            }))
        }
    }

    struct TestListener {
        pending: Pending,
        at: VsockLocator,
    }

    impl FamilyListen for TestListener {
        type Socket = TestSocket;

        fn accept(&self) -> Result<Option<TestSocket>, LinkOpenError> {
            Ok(self.pending.borrow_mut().pop_front())
        }
    }

    impl TestOpen {
        fn port(&self) -> u32 {
            let port = self.0.next_port.get();
            self.0.next_port.set(port + 1);
            port
        }
    }

    impl VsockOpen for TestOpen {
        type Socket = TestSocket;
        type Listener = TestListener;

        fn connect(&self, at: VsockLocator) -> Result<TestSocket, LinkOpenError> {
            let listening = self.0.listening.borrow();
            let pending = listening
                .get(&(at.cid, at.port))
                .or_else(|| listening.get(&(VMADDR_CID_ANY, at.port)))
                .ok_or(LinkOpenError::Refused)?;
            let local = VsockLocator {
                cid: self.0.cid,
                port: self.port(),
            };
            let (there, back) = (Queue::default(), Queue::default());
            let told = |at| self.0.tells_peers.get().then_some(at);
            pending.borrow_mut().push_back(TestSocket {
                read: Rc::clone(&there),
                write: Rc::clone(&back),
                local: at,
                peer: told(local),
                made: Rc::new(Cell::new(Ok(true))),
                waited_us: Rc::default(),
            });
            Ok(TestSocket {
                read: back,
                write: there,
                local,
                peer: told(at),
                made: Rc::clone(&self.0.made),
                waited_us: Rc::clone(&self.0.waited_us),
            })
        }

        fn listen(&self, at: VsockLocator) -> Result<TestListener, LinkOpenError> {
            let at = if at.port == VMADDR_PORT_ANY {
                VsockLocator {
                    port: self.port(),
                    ..at
                }
            } else {
                at
            };
            let mut listening = self.0.listening.borrow_mut();
            if listening.contains_key(&(at.cid, at.port)) {
                return Err(LinkOpenError::AddressInUse);
            }
            let pending = Pending::default();
            listening.insert((at.cid, at.port), Rc::clone(&pending));
            Ok(TestListener { pending, at })
        }

        fn local_of(&self, socket: &TestSocket) -> Option<VsockLocator> {
            Some(socket.local)
        }

        fn peer_of(&self, socket: &TestSocket) -> Option<VsockLocator> {
            socket.peer
        }

        fn bound_of(&self, listener: &TestListener) -> Option<VsockLocator> {
            Some(listener.at)
        }
    }

    /// A stack with no link of its own, which counts the dials it was asked for.
    #[derive(Default)]
    struct NoLinks {
        dials: Cell<usize>,
    }

    impl SessionLinks for NoLinks {
        type Body = crate::session_drive::HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Dialled<crate::session_drive::HeapBody>;
        type Group = crate::group_transport::NoGroup;
        type Listener = crate::session_drive::NoListener<crate::session_drive::HeapBody>;
        type Waits = NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> NoWaits {
            NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn crate::session_drive::BodyPlace<crate::session_drive::HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn crate::session_drive::BodyPlace<crate::session_drive::HeapBody>,
        ) -> Result<(), LinkOpenError> {
            self.dials.set(self.dials.get() + 1);
            Err(LinkOpenError::Unsupported)
        }
    }

    crate::ip_link::places_behind_tables!(
        NoLinks,
        crate::erased_socket::OneStream<SockStream<TestSocket>>
    );

    fn vsock(cid: u32, port: u32) -> Locator {
        Locator::Vsock(VsockLocator { cid, port })
    }

    fn links(open: &TestOpen) -> VsockLinks<NoLinks, TestOpen> {
        VsockLinks::new(NoLinks::default(), open.clone())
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

    /// A listener asked for any port holds the one the kernel chose and names it; a dial to that
    /// port and the connection the listener takes each name their own end and the peer's by the
    /// addresses their socket has, in numbers; and the bytes one end sends the other reads.
    /// Turned red by a listener that reports the port it was asked for, or ends named the wrong
    /// way round.
    #[test]
    fn a_dial_and_a_listener_name_their_ends_by_the_addresses_they_have() {
        let open = TestOpen::default();
        let links = links(&open);
        let listener = links
            .open_listener(vsock(VMADDR_CID_ANY, VMADDR_PORT_ANY))
            .expect("a listener");
        assert_eq!(listener.local(), vsock(VMADDR_CID_ANY, 1024));
        assert!(listener.accepted().expect("a sound listener").is_none());
        let mut dial = links.begin_initiator(vsock(1, 1024)).expect("a dial");
        let dialled = match dial.poll() {
            Some(Ok(link)) => link,
            _ => panic!("a connection to a port is made when it is asked for"),
        };
        let accepted = listener
            .accepted()
            .expect("a sound listener")
            .expect("the dial's connection is queued");
        assert_eq!(
            ends(&dialled),
            Some((String::from("vsock/3:1025"), String::from("vsock/1:1024")))
        );
        assert_eq!(
            ends(&accepted),
            Some((
                String::from("vsock/4294967295:1024"),
                String::from("vsock/3:1025"),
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

    /// A connection the platform answers later is a dial left under way: begun and asked without a
    /// wait, a link once it is made and a refusal once it is refused. The CONTROL is the open that
    /// answers with its link, which waits for the same connection and gives up in its time. Turned
    /// red by a dial that waits for its connection in the call that begins or asks it, or one that
    /// makes a link of a connection still under way.
    #[test]
    fn a_connection_answered_later_is_a_dial_left_under_way() {
        let open = TestOpen::default();
        let links = links(&open);
        let _listener = links.open_listener(vsock(1, 9000)).expect("a listener");
        for answer in [Ok(true), Err(LinkOpenError::Refused)] {
            open.0.made.set(Ok(false));
            let mut dial = links.begin_initiator(vsock(1, 9000)).expect("a dial");
            for _ in 0..3 {
                assert!(dial.poll().is_none(), "under way");
            }
            open.0.made.set(answer);
            let answered = dial.poll().expect("the connection answered");
            assert_eq!(answered.map(|_| ()), answer.map(|_| ()));
            assert!(dial.poll().is_none(), "a dial answers once");
        }
        assert_eq!(open.0.waited_us.get(), 0, "neither dial waited");
        open.0.made.set(Ok(false));
        assert!(matches!(
            links.open_initiator(vsock(1, 9000)),
            Err(LinkOpenError::Refused)
        ));
        assert_eq!(open.0.waited_us.get(), 10_000_000);
    }

    /// A port no listener holds refuses a dial, by either way of dialling; one listener holds a
    /// port; and a socket whose peer the platform cannot tell is no link, at a dial or at an
    /// accept. Turned red by a dial that makes a link over nothing, or a link named by an address
    /// the platform did not give.
    #[test]
    fn a_dial_with_no_listener_or_no_peer_address_is_refused() {
        let open = TestOpen::default();
        let links = links(&open);
        assert!(matches!(
            links.begin_initiator(vsock(1, 9000)),
            Err(LinkOpenError::Refused)
        ));
        assert!(matches!(
            links.open_initiator(vsock(1, 9000)),
            Err(LinkOpenError::Refused)
        ));
        let listener = links.open_listener(vsock(1, 9000)).expect("a listener");
        assert!(matches!(
            links.open_listener(vsock(1, 9000)),
            Err(LinkOpenError::AddressInUse)
        ));
        open.0.tells_peers.set(false);
        assert!(matches!(
            links.open_initiator(vsock(1, 9000)),
            Err(LinkOpenError::Refused)
        ));
        assert!(
            listener.accepted().expect("a sound listener").is_none(),
            "the connection queued with no peer address is given up"
        );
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
}
