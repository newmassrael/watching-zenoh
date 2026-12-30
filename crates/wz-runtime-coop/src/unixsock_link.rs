// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over a Unix-domain stream socket on this host (`unixsock-stream/`), as
//! zenoh's unixsock-stream link makes one: a family of the links over a connected socket
//! ([`crate::sock_stream_link`]), which frames, places and stacks them.
//!
//! A platform supplies a [`UnixsockOpen`]: it connects to a path, listens on one and takes the
//! connections queued there, each a [`FamilySocket`]. What is the family's own is here: which
//! locators are its, and how a link names its two ends, as upstream's does. A dial names its own
//! end by a fresh UUID, since a socket that connects is bound to no path, and the peer's by the
//! path it dialled (`io/zenoh-links/zenoh-link-unixsock_stream/src/unicast.rs` @
//! `PathBuf::from(format!("{}", Uuid::new_v4()))`); a listener its own end by its path and the
//! peer's by a fresh UUID (`io/zenoh-links/zenoh-link-unixsock_stream/src/unicast.rs` @
//! `let dst_path = format!("{}", Uuid::new_v4());`).

use alloc::string::String;

use wz_session_core::transport_refusal::LinkOpenError;

use crate::link_cells::OneTask;
use crate::session_drive::{Locator, UnixsockLocator};
use crate::sock_stream_link::{
    FamilyListen, FamilySocket, SockEnds, SockFamilyOpen, SockStreamLinks,
};
use crate::stream_link::SockFamily;

/// How a stack opens the sockets its `unixsock-stream/` links run over: a value the stack holds.
pub trait UnixsockOpen {
    /// The socket this platform connects.
    type Socket: FamilySocket;
    /// The listener this platform opens, which yields the same socket.
    type Listener: FamilyListen<Socket = Self::Socket>;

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

/// The Unix-domain stream sockets `O` opens, as a family of the session's links.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unixsock<O>(pub O);

impl<O: UnixsockOpen> SockFamilyOpen for Unixsock<O> {
    type At = UnixsockLocator;
    type Socket = O::Socket;
    type Listener = O::Listener;

    const FAMILY: SockFamily = SockFamily::UnixsockStream;

    fn at(locator: Locator) -> Option<UnixsockLocator> {
        locator.as_unixsock_stream()
    }

    fn locator(at: UnixsockLocator) -> Locator {
        Locator::UnixsockStream(at)
    }

    fn connect(&self, at: UnixsockLocator) -> Result<O::Socket, LinkOpenError> {
        self.0.connect(at.path.as_str())
    }

    // The link to the listener `at` names: this end named by a fresh UUID, the peer's by the path
    // (`io/zenoh-links/zenoh-link-unixsock_stream/src/unicast.rs` @
    // `async fn new_link(&self, endpoint: EndPoint) -> ZResult<LinkUnicast> {`).
    fn dialled(&self, at: UnixsockLocator, _socket: &O::Socket) -> Result<SockEnds, LinkOpenError> {
        Ok(SockEnds {
            local: unnamed_end(self.0.random_name()),
            peer: String::from(at.path.as_str()),
        })
    }

    // A path has nothing for the platform to choose, so the listener holds it as asked.
    fn listen(&self, at: UnixsockLocator) -> Result<(O::Listener, UnixsockLocator), LinkOpenError> {
        Ok((self.0.listen(at.path.as_str())?, at))
    }

    fn accepted(&self, at: UnixsockLocator, _socket: &O::Socket) -> Option<SockEnds> {
        Some(SockEnds {
            local: String::from(at.path.as_str()),
            peer: unnamed_end(self.0.random_name()),
        })
    }
}

/// The links of the stack `S` and unixsock-stream links beside them, over the sockets `O`
/// opens: a `unixsock-stream/` locator is dialled and listened on here, any other is the
/// stack's.
pub type UnixsockLinks<S, O, N = OneTask> = SockStreamLinks<S, Unixsock<O>, N>;

impl<S, O: UnixsockOpen> SockStreamLinks<S, Unixsock<O>> {
    /// The links of `links`, and unixsock-stream links over the sockets `opener` opens.
    pub fn new(links: S, opener: O) -> Self {
        Self::over(links, Unixsock(opener))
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
    use wz_session_core::reliability::Reliability;

    use crate::ip_stack::OwnedHeapLink;
    use crate::session_drive::{
        Dialled, LinkListener, NoWaits, OpenedLink, SessionDatagramLink, SessionLinks, UnixsockPath,
    };
    use crate::sock_stream_link::SockStream;

    /// The bytes written one way and not read yet.
    type Queue = Rc<RefCell<VecDeque<u8>>>;

    /// One end of a connection of the test: it reads one queue and writes the other.
    struct TestSocket {
        read: Queue,
        write: Queue,
    }

    impl FamilySocket for TestSocket {
        type Error = ();

        fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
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

    impl FamilyListen for TestListener {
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

        fn open_listener_for(
            &self,
            _at: Locator,
            endpoint: &str,
            row: Option<usize>,
        ) -> Result<Self::Listener, LinkOpenError> {
            Err(crate::session_drive::listen_row_tests::answer(
                endpoint, row,
            ))
        }
    }

    crate::ip_link::places_behind_tables!(
        NoLinks,
        crate::erased_socket::OneStream<SockStream<TestSocket>>
    );

    fn sock(path: &str) -> Locator {
        Locator::UnixsockStream(UnixsockLocator {
            path: UnixsockPath::new(path).expect("a path a row holds"),
        })
    }

    fn links(open: &TestOpen) -> UnixsockLinks<NoLinks, TestOpen> {
        UnixsockLinks::new(NoLinks::default(), open.clone())
    }

    /// A port of the stack beside is asked for by its endpoint's text and row. Turned red by a stack
    /// that drops either.
    #[test]
    fn the_stack_beside_is_handed_an_endpoint_and_its_row() {
        crate::session_drive::listen_row_tests::the_stack_beside_is_handed_the_row(&links(
            &TestOpen::default(),
        ));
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

    /// A Unix-domain socket's writes lie in its peer's queue, so its close waits for no peer that has
    /// not ended (`StreamSocket::holds_sent`). Turned red by a family left at the answer of a stack
    /// that cannot tell.
    #[test]
    fn a_unix_domain_socket_holds_nothing_for_its_peer() {
        const { assert!(!SockFamily::UnixsockStream.holds_sent()) };
    }

    /// A dial and a listener on one path make a link each over the one connection, named as
    /// upstream names them: the dial's own end by a UUID and the peer's by the path, the
    /// listener's own end by the path and the peer's by a UUID; and the bytes one end sends the
    /// other reads. The listener is asked for a connection once a wait finds its queue ready.
    /// Turned red by ends named the wrong way round, a dial that waits for a handshake the link
    /// does not have, or a listener asked at every step (`SockStreamListener::asked_when_ready`).
    #[test]
    fn a_dial_and_a_listener_make_a_link_named_as_upstream_names_it() {
        let open = TestOpen::default();
        let links = links(&open);
        let listener = links.open_listener(sock("/tmp/s")).expect("a listener");
        assert_eq!(listener.local(), sock("/tmp/s"));
        assert!(
            listener.asked_when_ready(),
            "asked once its queue is found ready"
        );
        assert!(listener.accepted().expect("a sound listener").is_none());
        let mut dial = links.begin_initiator(sock("/tmp/s")).expect("a dial");
        let dialled = match dial.poll() {
            Some(Ok(link)) => link,
            _ => panic!("a connection to a path is made when it is asked for"),
        };
        let accepted = listener
            .accepted()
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
