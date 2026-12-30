// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use alloc::collections::VecDeque;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::Cell;
use core::ffi::c_int;
use core::net::SocketAddr;

use wz_session_core::entropy::EntropyUnavailable;
use wz_session_core::ws_link::{
    accept_value, apply_mask, client_key, read_request, write_request, write_response, RequestRead,
};

use super::*;
use crate::ip_stack::OwnedHeapLink;
use crate::session_drive::{
    Dialled, HeapBody, LinkProto, NoWaits, OpenedLink, SessionDatagramLink,
};
use crate::stream_link::StreamEnds;

/// One TCP connection of the test: the bytes the link reads, the bytes it wrote, whether the
/// connect has completed, and the clock a wait for room lets run.
#[derive(Default)]
struct Net {
    inbox: RefCell<VecDeque<u8>>,
    outbox: RefCell<Vec<u8>>,
    connected: Cell<bool>,
    now_us: Rc<Cell<u64>>,
}

struct Conn(Rc<Net>);

impl StreamSocket for Conn {
    type Error = ();
    type Carried = crate::erased_socket::Present;

    fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::OsError(0)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: SocketAddr::from(([10, 0, 0, 2], 40_000)),
            peer: SocketAddr::from(([10, 0, 0, 1], 7447)),
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
        self.0.outbox.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        let waited = u64::try_from(timeout_ms).unwrap_or(0) * 1_000;
        self.0.now_us.set(self.0.now_us.get() + waited);
    }

    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        self.0.now_us.set(self.0.now_us.get() + timeout_us);
        (false, timeout_us)
    }

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, ()> {
        let mut inbox = self.0.inbox.borrow_mut();
        if inbox.is_empty() {
            return Ok(None);
        }
        let read = buf.len().min(inbox.len());
        for (slot, byte) in buf.iter_mut().zip(inbox.drain(..read)) {
            *slot = byte;
        }
        Ok(Some(read))
    }

    fn connected(&mut self) -> Result<bool, ()> {
        Ok(self.0.connected.get())
    }

    fn shutdown(&self) {}
}

/// The connections a listener of the test yields, in order.
struct Queue(Rc<RefCell<VecDeque<Conn>>>);

impl StreamListen for Queue {
    type Stream = Conn;

    fn local(&self) -> SocketAddr {
        SocketAddr::from(([0, 0, 0, 0], 7447))
    }

    fn accept(&self, into: &mut Option<Conn>) -> Taken {
        match self.0.borrow_mut().pop_front() {
            Some(conn) => {
                *into = Some(conn);
                Taken::Link
            }
            None => Taken::Nothing,
        }
    }
}

/// The dial of the test: every connection it begins is `net`, counted in `dials`; every listener
/// yields `queue`.
struct Dial {
    net: Rc<Net>,
    queue: Rc<RefCell<VecDeque<Conn>>>,
    dials: Cell<usize>,
}

impl StreamDial for Dial {
    type Stream = Conn;
    type Listener = Queue;

    fn dial(&self, _to: SocketAddr) -> Result<Conn, LinkOpenError> {
        self.dials.set(self.dials.get() + 1);
        Ok(Conn(Rc::clone(&self.net)))
    }

    fn listen(&self, _at: SocketAddr) -> Result<Queue, LinkOpenError> {
        Ok(Queue(Rc::clone(&self.queue)))
    }
}

#[derive(Clone)]
struct Open(Rc<Dial>);

impl WsOpen for Open {
    type Dial = Dial;

    fn stream_dial(&self) -> &Dial {
        &self.0
    }
}

impl WsSource for Open {
    fn now_us(&self) -> u64 {
        self.0.net.now_us.get()
    }

    fn fill_entropy(&self, out: &mut [u8]) -> Result<(), EntropyUnavailable> {
        out.fill(0);
        Ok(())
    }
}

/// A stack with no link of its own, whose network knows the host `router.example` at [`SERVER`]'s
/// address and no other name.
struct NoLinks;

impl SessionLinks for NoLinks {
    type Body = HeapBody;
    type Pump = OwnedHeapLink;
    type Dial = Dialled<HeapBody>;
    type Group = crate::group_transport::NoGroup;
    type Listener = crate::session_drive::NoListener<HeapBody>;
    type Waits = NoWaits;

    fn groups_apart(&self) -> crate::group_transport::GroupsApart {
        crate::group_transport::GroupsApart::ByNothing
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
        Err(LinkOpenError::AddressInUse)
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

    const RESOLVES: bool = true;

    fn resolve(
        &self,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        let known = (name.host() == "router.example").then_some(SERVER.ip());
        // A dial that reads no address itself hands one to the resolver, which answers it as it
        // is.
        let host = known.or_else(|| name.host().parse().ok());
        let (Some(first), Some(host)) = (found.first_mut(), host) else {
            return 0;
        };
        *first = SocketAddr::new(host, name.port());
        1
    }
}

crate::ip_link::places_behind_tables!(NoLinks, crate::erased_socket::OneStream<Stream<Open>>);

/// A stack with no link of its own that places its links in cells of the session's, of one
/// arena alignment, which the WebSocket links widen to what theirs hold.
struct CelledLinks;

impl SessionLinks for CelledLinks {
    type Body = HeapBody;
    type Pump = OwnedHeapLink;
    type Dial = Dialled<HeapBody>;
    type Group = crate::group_transport::NoGroup;
    type Listener = crate::session_drive::NoListener<HeapBody>;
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

    // The cell of what it places a wrapping stack's link as (`places_behind_tables`).
    const LINK_CELL_BYTES: usize = CellRc::<
        crate::link_body::LinkBody<crate::erased_socket::OneStream<Stream<Open>>>,
    >::cell_bytes();
}

crate::ip_link::places_behind_tables!(CelledLinks, crate::erased_socket::OneStream<Stream<Open>>);

fn stack() -> (WsLinks<NoLinks, Open>, Rc<Dial>) {
    let dial = Rc::new(Dial {
        net: Rc::new(Net::default()),
        queue: Rc::new(RefCell::new(VecDeque::new())),
        dials: Cell::new(0),
    });
    (WsLinks::new(NoLinks, Open(Rc::clone(&dial)), 1), dial)
}

const SERVER: SocketAddr = SocketAddr::new(
    core::net::IpAddr::V4(core::net::Ipv4Addr::new(10, 0, 0, 1)),
    7447,
);

fn received(link: &OpenedLink<OwnedHeapLink>) -> Option<Vec<u8>> {
    let mut got = None;
    link.pump()
        .recv_with(&mut |bytes| got = Some(bytes.to_vec()));
    got
}

/// The key the dial wrote in its request, read back as the server reads it, and the accept value
/// it answers with.
fn request_accept(net: &Net) -> [u8; 28] {
    match read_request(&net.outbox.borrow()) {
        RequestRead::Upgrade { accept, .. } => accept,
        other => panic!("the dial wrote no request: {other:?}"),
    }
}

/// A dial connects, writes its request to the end it names, and once the server answers with the
/// accept value of its key is the link, its first batch the frame the server wrote behind its
/// answer. Turned red by a dial that sends before it is connected, takes a wrong accept value, or
/// loses what followed the answer.
#[test]
fn a_dial_upgrades_its_connection_and_keeps_what_followed_the_answer() {
    let (links, dial) = stack();
    let mut pending = links
        .begin_initiator(Locator::ws(SERVER))
        .expect("a dial begun");
    assert!(pending.poll().is_none(), "not connected yet");
    assert!(dial.net.outbox.borrow().is_empty());
    dial.net.connected.set(true);
    assert!(pending.poll().is_none(), "no answer yet");
    assert!(dial
        .net
        .outbox
        .borrow()
        .starts_with(b"GET / HTTP/1.1\r\nHost: 10.0.0.1:7447\r\n"));
    let accept = request_accept(&dial.net);
    let mut answer = [0u8; 256];
    let len = write_response(&mut answer, &accept).expect("room");
    dial.net.inbox.borrow_mut().extend(&answer[..len]);
    dial.net.inbox.borrow_mut().extend([0x82, 0x02, b'o', b'k']);
    let link = pending.poll().expect("answered").expect("upgraded");
    assert_eq!(received(&link).as_deref(), Some(&b"ok"[..]));
}

/// A `ws/` host name is resolved by the network its links' dials resolve on, and the request the
/// server reads names the host written, at the port dialled, though the endpoint's text went back
/// to its holder before the connection was made; one of an endpoint that writes an address names
/// the address. A host the network answers no address of is refused before any connection. Turned
/// red by a `ws/` name refused before the resolver is asked, or by a request that names the address
/// a name resolved to, which a server that keeps several hosts on one address reads as another
/// host's.
#[test]
fn a_dial_names_the_host_its_endpoint_writes_in_its_request() {
    for (endpoint, host) in [
        ("ws/router.example:7447", "router.example:7447"),
        ("ws/10.0.0.1:7447", "10.0.0.1:7447"),
    ] {
        let (links, dial) = stack();
        let written = alloc::string::String::from(endpoint);
        let Ok((None, begun)) =
            crate::dial::begin_held::<OneTask, _>(DialPeer::of(&written), &links)
        else {
            panic!("{endpoint}: a dial under way");
        };
        drop(written);
        let mut pending = begun.pending.expect("under way");
        dial.net.connected.set(true);
        assert!(pending.poll().is_none(), "no answer yet");
        let request = dial.net.outbox.borrow().clone();
        assert!(
            request.starts_with(alloc::format!("GET / HTTP/1.1\r\nHost: {host}\r\n").as_bytes()),
            "{endpoint}: {}",
            alloc::string::String::from_utf8_lossy(&request)
        );
        request_accept(&dial.net);
    }
    let (links, dial) = stack();
    assert!(matches!(
        crate::dial::begin_held::<OneTask, _>(DialPeer::of("ws/nowhere.example:7447"), &links),
        Err(wz_session_core::transport_refusal::Refusal::Link(
            LinkOpenError::Refused
        ))
    ));
    assert_eq!(dial.dials.get(), 0, "no connection is begun");
}

/// The host name a dial keeps for its request widens no cell of a session's: the cell a dial
/// under way is held in is no larger than the one its link takes in its place.
#[test]
fn a_dials_cell_is_no_larger_than_its_links() {
    type Link = crate::link_body::LinkBody<crate::erased_socket::OneStream<Stream<Open>>>;
    let dial = CellRc::<DialCell<Open, OneTask>>::cell_bytes();
    let link = CellRc::<Link>::cell_bytes();
    assert!(dial <= link, "a dial's cell {dial}, its link's {link}");
}

/// A dial of links lent cells holds one for its handshake from the moment it is begun, and gives
/// it back before its link claims one, so a table of one cell carries the dial to its link; a
/// dial begun while no cell is free is refused as exhausted. Turned red by a cell size that leaves
/// out the handshake, by a dial that keeps its cell while its link is made, or by one that holds
/// no cell and so finds out only after it connected that its link has none.
#[test]
fn a_dial_holds_a_cell_of_the_table_its_link_is_made_in() {
    use wz_session_core::bounded::{Arena, ARENA_ALIGN};

    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block([u8; ARENA_ALIGN]);

    let (_, dial) = stack();
    let mut links = WsLinks::new(CelledLinks, Open(Rc::clone(&dial)), 1);
    let size = links.link_cell_bytes();
    assert!(
        size >= CellRc::<DialCell<Open, OneTask>>::cell_bytes(),
        "a cell holds the handshake of a dial"
    );
    let bytes = Arena::byte_cells_bytes(size, 1).expect("within the address space");
    let region: &'static mut [Block] =
        alloc::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
    // leaked, so nothing else uses it and it outlives every value placed in it.
    let mut arena = unsafe { Arena::over(core::ptr::NonNull::from(region).cast::<u8>(), bytes) };
    let cells = arena.lend_byte_cells(size, 1).expect("one cell");
    links.lend_cells(Some(cells));

    let mut pending = links
        .begin_initiator(Locator::ws(SERVER))
        .expect("a dial begun in the cell");
    assert_eq!(cells.in_use(), 1, "the dial holds the cell");
    assert!(
        matches!(
            links.begin_initiator(Locator::ws(SERVER)),
            Err(LinkOpenError::Exhausted)
        ),
        "a dial past the cells is refused"
    );
    assert_eq!(cells.in_use(), 1, "the refused dial took nothing");

    dial.net.connected.set(true);
    assert!(pending.poll().is_none(), "no answer yet");
    let accept = request_accept(&dial.net);
    let mut answer = [0u8; 256];
    let len = write_response(&mut answer, &accept).expect("room");
    dial.net.inbox.borrow_mut().extend(&answer[..len]);
    let link = pending
        .poll()
        .expect("answered")
        .expect("the link in the cell the dial gave back");
    assert_eq!(cells.in_use(), 1, "the link holds the one cell");
    assert!(pending.poll().is_none(), "a dial answers once");
    drop(link);
    assert_eq!(cells.in_use(), 0, "the link that went gave its cell back");
}

/// A server that answers with another accept value refuses the dial, which answers once. Turned
/// red by a dial that takes a server RFC 6455 tells a client to fail.
#[test]
fn a_dial_is_refused_on_a_wrong_answer() {
    let (links, dial) = stack();
    dial.net.connected.set(true);
    let mut pending = links
        .begin_initiator(Locator::ws(SERVER))
        .expect("a dial begun");
    assert!(pending.poll().is_none());
    let mut answer = [0u8; 256];
    let len = write_response(&mut answer, &[b'A'; 28]).expect("room");
    dial.net.inbox.borrow_mut().extend(&answer[..len]);
    assert!(matches!(pending.poll(), Some(Err(LinkOpenError::Refused))));
    assert!(pending.poll().is_none(), "answered once");
}

/// A `ws/` link is made by its handshake on the session's turns: the locator begun is made on the
/// polls that ask it, while an open that is not asked again is refused, begins no connection,
/// writes no request and runs no wait on the clock, and an open of another kind still reaches the
/// wrapped stack. Turned red by an open that holds its caller until the server answers
/// (`WsLinks::open_initiator`).
#[test]
fn an_open_of_a_ws_link_not_asked_again_is_refused() {
    let (links, dial) = stack();
    dial.net.connected.set(true);
    let mut pending = links
        .begin_initiator(Locator::ws(SERVER))
        .expect("a dial begun");
    assert!(pending.poll().is_none(), "no answer yet");
    let accept = request_accept(&dial.net);
    let mut answer = [0u8; 256];
    let len = write_response(&mut answer, &accept).expect("room");
    dial.net.inbox.borrow_mut().extend(&answer[..len]);
    let made = pending.poll().expect("answered").expect("upgraded");
    assert_eq!(dial.dials.get(), 1, "CONTROL: the begun dial connected");
    drop(made);
    let written = dial.net.outbox.borrow().len();

    assert!(matches!(
        links.open_initiator(Locator::ws(SERVER)),
        Err(LinkOpenError::Unsupported)
    ));
    assert_eq!(dial.dials.get(), 1, "no connection begun");
    assert_eq!(
        dial.net.outbox.borrow().len(),
        written,
        "no request written"
    );
    assert_eq!(dial.net.now_us.get(), 0, "no wait run on the clock");

    assert!(
        matches!(
            links.open_initiator(Locator::tcp(SERVER)),
            Err(LinkOpenError::AddressInUse)
        ),
        "the wrapped stack's open"
    );
}

/// A listener answers each accepted connection's request with the accept value of its key and
/// yields the link, its first batch the masked frame the client sent behind the request; it names
/// itself a `ws/` locator. Idle, it is asked for a connection once a wait finds its queue ready;
/// with a handshake under way, at every step. Turned red by a listener that answers before the
/// request is whole, with a wrong value, or loses what followed it, or by one asked when ready
/// with a handshake under way or at every step with none (`WsListener::asked_when_ready`).
#[test]
fn a_listener_answers_the_request_and_yields_the_link() {
    let (links, dial) = stack();
    let listener = links
        .open_listener(Locator::ws(SocketAddr::from(([0, 0, 0, 0], 7447))))
        .expect("a listener");
    assert_eq!(
        listener.local(),
        Locator::ws(SocketAddr::from(([0, 0, 0, 0], 7447)))
    );
    assert!(
        listener.asked_when_ready(),
        "an idle listener is asked once its queue is found ready"
    );
    let net = Rc::new(Net::default());
    let key = client_key(b"the sample nonce");
    let mut request = [0u8; 256];
    let len = write_request(&mut request, None, SERVER, &key).expect("room");
    net.inbox.borrow_mut().extend(&request[..len - 1]);
    dial.queue.borrow_mut().push_back(Conn(Rc::clone(&net)));
    assert!(
        listener.accepted().expect("no failure").is_none(),
        "half a request"
    );
    assert!(net.outbox.borrow().is_empty());
    assert!(
        listener.input_wait().is_none(),
        "a handshake is read at the node's pace"
    );
    assert!(
        !listener.asked_when_ready(),
        "a handshake under way is stepped at every step"
    );
    net.inbox.borrow_mut().push_back(request[len - 1]);
    let mut frame = alloc::vec![0x82, 0x83, 1, 2, 3, 4, b'a', b'b', b'c'];
    apply_mask(&mut frame[6..], [1, 2, 3, 4]);
    net.inbox.borrow_mut().extend(frame);
    let link = listener.accepted().expect("no failure").expect("the link");
    let mut expected = [0u8; 256];
    let expected_len = write_response(&mut expected, &accept_value(&key)).expect("room");
    assert_eq!(&net.outbox.borrow()[..], &expected[..expected_len]);
    assert_eq!(received(&link).as_deref(), Some(&b"abc"[..]));
    assert!(
        listener.asked_when_ready(),
        "idle again once the link is out"
    );
}

/// A connection whose request is no upgrade, or whose request has not ended when its time is up,
/// is let go unanswered, and the listener goes on. Turned red by a listener that answers what it
/// should not, or holds a silent connection's buffers for good.
#[test]
fn a_listener_lets_go_of_a_bad_or_silent_connection() {
    let (links, dial) = stack();
    let listener = links
        .open_listener(Locator::ws(SocketAddr::from(([0, 0, 0, 0], 7447))))
        .expect("a listener");
    let bad = Rc::new(Net::default());
    bad.inbox
        .borrow_mut()
        .extend(b"GET / HTTP/1.1\r\nHost: h\r\n\r\n".iter());
    dial.queue.borrow_mut().push_back(Conn(Rc::clone(&bad)));
    assert!(listener.accepted().expect("no failure").is_none());
    assert!(bad.outbox.borrow().is_empty());

    let silent = Rc::new(Net::default());
    dial.queue.borrow_mut().push_back(Conn(Rc::clone(&silent)));
    assert!(listener.accepted().expect("no failure").is_none());
    assert!(listener.input_wait().is_none(), "a handshake under way");
    dial.net.now_us.set(OPEN_WAIT_US);
    assert!(listener.accepted().expect("no failure").is_none());
    let key = client_key(b"the sample nonce");
    let mut request = [0u8; 256];
    let len = write_request(&mut request, None, SERVER, &key).expect("room");
    silent.inbox.borrow_mut().extend(&request[..len]);
    assert!(listener.accepted().expect("no failure").is_none());
    assert!(
        silent.outbox.borrow().is_empty(),
        "a connection let go is not answered"
    );
}

/// A listener takes as many connections off its port as its table has rows: while every row holds
/// a handshake the next connection stays queued on the port, unanswered and not closed, the
/// handshakes under way go on, and a row a handshake leaves takes the queued connection. Turned
/// red by a listener that takes a connection its table has no row for, or that never comes back
/// for one left queued.
#[test]
fn a_listener_leaves_a_connection_queued_while_its_table_is_full() {
    let (_, dial) = stack();
    let links = WsLinks::new(NoLinks, Open(Rc::clone(&dial)), 2);
    let listener = links
        .open_listener(Locator::ws(SocketAddr::from(([0, 0, 0, 0], 7447))))
        .expect("a listener");
    let nets: Vec<Rc<Net>> = (0..3).map(|_| Rc::new(Net::default())).collect();
    for net in &nets {
        dial.queue.borrow_mut().push_back(Conn(Rc::clone(net)));
    }
    for _ in 0..3 {
        assert!(listener.accepted().expect("no failure").is_none());
    }
    assert_eq!(dial.queue.borrow().len(), 1, "the third waits on the port");
    assert_eq!(Rc::strong_count(&nets[0]), 2, "the first handshake is held");
    assert_eq!(
        Rc::strong_count(&nets[1]),
        2,
        "the second handshake is held"
    );
    assert!(
        listener.input_wait().is_none(),
        "a full table waits on no port"
    );

    let key = client_key(b"the sample nonce");
    let mut request = [0u8; 256];
    let len = write_request(&mut request, None, SERVER, &key).expect("room");
    nets[1].inbox.borrow_mut().extend(&request[..len]);
    assert!(listener.accepted().expect("no failure").is_some());
    assert_eq!(
        dial.queue.borrow().len(),
        1,
        "taken only once a row is free"
    );
    assert_eq!(Rc::strong_count(&nets[0]), 2, "the first goes on");

    nets[2].inbox.borrow_mut().extend(&request[..len]);
    let link = listener.accepted().expect("no failure");
    assert!(dial.queue.borrow().is_empty(), "the queued one is taken");
    assert!(link.is_some(), "and its handshake answered");
    let mut expected = [0u8; 256];
    let expected_len = write_response(&mut expected, &accept_value(&key)).expect("room");
    assert_eq!(&nets[2].outbox.borrow()[..], &expected[..expected_len]);
}

/// The stack beside is handed the endpoint and the row of a port that is not this link's.
#[test]
fn the_stack_beside_is_handed_an_endpoint_and_its_row() {
    crate::session_drive::listen_row_tests::the_stack_beside_is_handed_the_row(&stack().0);
}

/// An interface a group's endpoint leaves open is named by the stack beside. Turned red by links
/// that name none.
#[test]
fn the_stack_beside_names_a_groups_interface() {
    crate::session_drive::listen_row_tests::the_stack_beside_names_the_interface(&stack().0);
}

/// A listener of no rows takes no connection. Turned red by a listener that takes one its table
/// has no row for.
#[test]
fn a_listener_of_no_rows_takes_no_connection() {
    let (_, dial) = stack();
    let links = WsLinks::new(NoLinks, Open(Rc::clone(&dial)), 0);
    let listener = links
        .open_listener(Locator::ws(SocketAddr::from(([0, 0, 0, 0], 7447))))
        .expect("a listener");
    let net = Rc::new(Net::default());
    dial.queue.borrow_mut().push_back(Conn(Rc::clone(&net)));
    assert!(listener.accepted().expect("no failure").is_none());
    assert_eq!(dial.queue.borrow().len(), 1);
    assert!(listener.input_wait().is_none());
    assert!(!listener.asked_when_ready(), "asked at every step");
}
