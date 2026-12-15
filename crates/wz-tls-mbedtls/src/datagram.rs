// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! DTLS as the cooperative runtime's datagram socket: [`DtlsSocket`] is a [`DatagramSocket`] over
//! another one, a record layer between the datagram link (`wz_runtime_coop::udp_link`) and the
//! platform's socket, so the link's framing, its loss handling and its waits stay written once and
//! run over the sealed socket as over a plain one.
//!
//! A socket is made with its handshake done ([`DtlsSocket::dial`], [`DtlsSocket::accept`]), the
//! handshake's waits bounded by the dial's [`HandshakeBudget`] and each turn's by the session's
//! retransmission timer. From then on each datagram the link sends is one record of one datagram
//! ([`DTLS_DATAGRAM_MAX`] bytes at most) and each record the peer sent is one datagram the link
//! reads; a record that does not open (a forged or a replayed one) is dropped by the session, as
//! RFC 6347 section 4.1.2.7 has it, and the link reads on.

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::net::{IpAddr, SocketAddr};

use wz_runtime_coop::tls_stream::{ChannelError, HandshakeBudget};
use wz_runtime_coop::udp_link::{DatagramSocket, Received};
use wz_runtime_coop::ClockSource;
use wz_session_core::link::LostCause;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::channel::{
    Cookies, Datagrams, Io, Psk, Session, Step, TlsError, Transport, DTLS_DATAGRAM_MAX,
};

/// `MBEDTLS_ERR_SSL_BAD_INPUT_DATA` (PSA's `PSA_ERROR_INVALID_ARGUMENT`): what the session
/// answers a write longer than one record carries.
const TOO_LONG: TlsError = TlsError::Code(-135);

/// Why a [`DtlsSocket`] call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DtlsError<E> {
    /// The socket below failed.
    Socket(E),
    /// The session refused the call: a write longer than one record carries
    /// ([`DtlsSocket::payload_max`]), or an alert that ended it.
    Channel(TlsError),
    /// The peer ended the session (close_notify).
    Closed,
    /// A datagram for another peer than the session's, or a socket asked to bind: a sealed socket
    /// is made by its handshake, over a socket bound already.
    Unbound,
}

/// What the session's transport callbacks reach: the socket below, the peer, the one datagram
/// the socket delivered that the session has not read, and the clock its timers read.
struct Below<S: DatagramSocket, C> {
    socket: S,
    peer: SocketAddr,
    clock: C,
    inbound: RefCell<Inbound>,
    /// The socket's failure the last call met, for the error the session reports as its
    /// transport's.
    failed: Cell<Option<S::Error>>,
}

/// A datagram's bytes and how many of them are held: 0 when none is.
struct Inbound {
    bytes: [u8; DTLS_DATAGRAM_MAX],
    len: usize,
}

impl<S: DatagramSocket, C> Transport for Below<S, C> {
    fn send(&self, buf: &[u8]) -> Io {
        match self.socket.send_to(self.peer, buf) {
            Ok(()) => Io::Done(buf.len()),
            // A datagram the socket had no room for is a datagram the network lost, which the
            // session's timers and the link's reliability above it answer.
            Err(error) if S::lost_datagram(&error).is_some() => Io::Done(buf.len()),
            Err(error) => {
                self.failed.set(Some(error));
                Io::Failed
            }
        }
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        let mut inbound = self.inbound.borrow_mut();
        let Some(held) = inbound.bytes.get(..inbound.len) else {
            return Io::Failed;
        };
        if held.is_empty() {
            return Io::WouldBlock;
        }
        let n = held.len().min(buf.len());
        if let (Some(to), Some(from)) = (buf.get_mut(..n), held.get(..n)) {
            to.copy_from_slice(from);
        }
        inbound.len = 0;
        Io::Done(n)
    }
}

impl<S: DatagramSocket, C: ClockSource> Datagrams for Below<S, C> {
    fn now_ms(&self) -> u64 {
        self.clock.now_us() / 1000
    }
}

impl<S: DatagramSocket, C> Below<S, C> {
    /// Take the socket's next datagram from the peer into the inbound one, when none is held:
    /// whether one is held after. A datagram cut to the buffer, which no record of a peer of this
    /// MTU is, or one from another address is dropped.
    fn fetch(&self) -> Result<bool, S::Error> {
        let mut inbound = self.inbound.borrow_mut();
        while inbound.len == 0 {
            let Some(got) = self.socket.try_recv(&mut inbound.bytes)? else {
                return Ok(false);
            };
            if !got.cut && got.from == self.peer {
                inbound.len = got.len;
            }
        }
        Ok(true)
    }

    fn holds(&self) -> bool {
        self.inbound.borrow().len != 0
    }
}

/// A datagram socket whose datagrams leave and arrive as DTLS 1.2 records of one session with one
/// peer, sealed with a pre-shared key ([`Session::dial_dtls_psk`]).
pub struct DtlsSocket<S: DatagramSocket, C: ClockSource> {
    below: Below<S, C>,
    session: RefCell<Session<'static, Below<S, C>>>,
}

impl<S: DatagramSocket, C: ClockSource> DtlsSocket<S, C> {
    /// The dialling end over `socket`, bound already, to `peer`, its handshake done within
    /// `budget`: a peer that does not answer within it, or proves another key, refuses the dial.
    pub fn dial(
        socket: S,
        peer: SocketAddr,
        psk: &Psk,
        clock: C,
        budget: HandshakeBudget,
    ) -> Result<Self, LinkOpenError> {
        let session = Session::dial_dtls_psk(psk).map_err(TlsError::link_open)?;
        Self::over(socket, peer, clock, session).handshake(budget)
    }

    /// The accepting end over `socket`, bound already, for the client at `peer`, its handshake
    /// done within `budget`: a client hello without a cookie made with `cookies` for `peer` is
    /// answered with a cookie request and nothing more.
    pub fn accept(
        socket: S,
        peer: SocketAddr,
        psk: &Psk,
        cookies: &'static Cookies,
        clock: C,
        budget: HandshakeBudget,
    ) -> Result<Self, LinkOpenError> {
        let (bytes, len) = transport_id(peer);
        let id = bytes.get(..len).ok_or(LinkOpenError::Unsupported)?;
        let session = Session::accept_dtls_psk(psk, cookies, id).map_err(TlsError::link_open)?;
        Self::over(socket, peer, clock, session).handshake(budget)
    }

    fn over(socket: S, peer: SocketAddr, clock: C, session: Session<'static, Below<S, C>>) -> Self {
        Self {
            below: Below {
                socket,
                peer,
                clock,
                inbound: RefCell::new(Inbound {
                    bytes: [0; DTLS_DATAGRAM_MAX],
                    len: 0,
                }),
                failed: Cell::new(None),
            },
            session: RefCell::new(session),
        }
    }

    /// Run the handshake to its end: each turn the session takes the peer's datagram, if one
    /// came, and otherwise waits for one, at most until its retransmission timer runs out.
    fn handshake(self, budget: HandshakeBudget) -> Result<Self, LinkOpenError> {
        let mut waits = budget.waits;
        loop {
            let turn = self.session.borrow_mut().handshake(&self.below);
            match turn {
                Ok(Step::Done(())) => return Ok(self),
                Ok(Step::Wait(_)) => {}
                Err(error) => return Err(error.link_open()),
            }
            if self.below.fetch().map_err(|_| LinkOpenError::Refused)? {
                continue;
            }
            waits = waits.checked_sub(1).ok_or(LinkOpenError::Refused)?;
            let timer = self.session.borrow_mut().timer_ms(&self.below);
            let wait = timer.map_or(budget.wait_ms, |left| {
                c_int::try_from(left).map_or(budget.wait_ms, |left| left.min(budget.wait_ms))
            });
            self.below.socket.wait_readable(wait);
        }
    }

    /// The most bytes one datagram the link sends carries ([`Session::payload_max`]): the link's
    /// MTU over this socket.
    pub fn payload_max(&self) -> usize {
        self.session.borrow().payload_max()
    }

    /// The socket below.
    pub fn below(&self) -> &S {
        &self.below.socket
    }

    /// Open the next record the session holds or the inbound datagram carries into `buf`:
    /// `None` when the session wants another datagram.
    fn open(&self, buf: &mut [u8]) -> Result<Option<Received>, DtlsError<S::Error>> {
        let mut session = self.session.borrow_mut();
        match session.read(&self.below, buf) {
            Ok(Step::Done(0)) => Err(DtlsError::Closed),
            Ok(Step::Done(n)) => {
                // A record longer than the link's buffer: its head, told cut, and the rest
                // dropped, as a datagram longer than the read is.
                if n == buf.len() && session.pending() {
                    let mut rest = [0u8; 64];
                    while session.pending() {
                        if !matches!(session.read(&self.below, &mut rest), Ok(Step::Done(_))) {
                            break;
                        }
                    }
                    return Ok(Some(Received::cut_to(n, self.below.peer)));
                }
                Ok(Some(Received::whole(n, self.below.peer)))
            }
            Ok(Step::Wait(_)) => Ok(None),
            Err(TlsError::Transport) => Err(self
                .below
                .failed
                .take()
                .map_or(DtlsError::Channel(TlsError::Transport), DtlsError::Socket)),
            Err(error) => Err(DtlsError::Channel(error)),
        }
    }
}

/// The transport address a server binds its cookies to: the address's bytes and the port's.
fn transport_id(peer: SocketAddr) -> ([u8; 18], usize) {
    let mut id = [0u8; 18];
    let port = peer.port().to_be_bytes();
    let len = match peer.ip() {
        IpAddr::V4(v4) => {
            id[..4].copy_from_slice(&v4.octets());
            id[4..6].copy_from_slice(&port);
            6
        }
        IpAddr::V6(v6) => {
            id[..16].copy_from_slice(&v6.octets());
            id[16..].copy_from_slice(&port);
            18
        }
    };
    (id, len)
}

impl<S: DatagramSocket, C: ClockSource> DatagramSocket for DtlsSocket<S, C> {
    type Error = DtlsError<S::Error>;

    type Net = S::Net;

    const CARRIED: bool = S::CARRIED;

    const IPV6: bool = S::IPV6;

    const CAN_SET_RECEIVE_TIMEOUT: bool = S::CAN_SET_RECEIVE_TIMEOUT;

    fn bind(_net: &S::Net, _at: SocketAddr) -> Result<Self, Self::Error> {
        Err(DtlsError::Unbound)
    }

    fn local(&self) -> SocketAddr {
        self.below.socket.local()
    }

    fn local_toward(&self, peer: SocketAddr) -> SocketAddr {
        self.below.socket.local_toward(peer)
    }

    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.below.socket.interfaces_of(address, each)
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Self::Error> {
        if to != self.below.peer {
            return Err(DtlsError::Unbound);
        }
        match self.session.borrow_mut().write(&self.below, bytes) {
            Ok(Step::Done(_)) => Ok(()),
            // The socket below never answers that it cannot take a datagram now.
            Ok(Step::Wait(_)) => Err(DtlsError::Channel(TlsError::State)),
            Err(TlsError::Transport) => Err(self
                .below
                .failed
                .take()
                .map_or(DtlsError::Channel(TlsError::Transport), DtlsError::Socket)),
            Err(error) => Err(DtlsError::Channel(error)),
        }
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        if !self.holds_datagram() {
            self.below.socket.wait_readable(timeout_ms);
        }
    }

    fn times_out(&self) -> bool {
        self.below.socket.times_out()
    }

    fn set_receive_timeout(&self, ms: c_int) -> bool {
        self.below.socket.set_receive_timeout(ms)
    }

    fn lost_cause_of(error: &Self::Error) -> Option<LostCause> {
        match error {
            DtlsError::Socket(error) => S::lost_cause_of(error),
            DtlsError::Closed => Some(LostCause::PeerClosed),
            DtlsError::Channel(_) | DtlsError::Unbound => None,
        }
    }

    fn lost_datagram(error: &Self::Error) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        match error {
            DtlsError::Socket(error) => S::lost_datagram(error),
            DtlsError::Channel(error) if *error == TOO_LONG => {
                Some(wz_runtime_coop::datagram_loss::DatagramLoss::Oversize)
            }
            DtlsError::Channel(_) | DtlsError::Closed | DtlsError::Unbound => None,
        }
    }

    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        if let Some(got) = self.try_recv(buf)? {
            return Ok(Some(got));
        }
        let mut inbound = self.below.inbound.borrow_mut();
        let got = self
            .below
            .socket
            .recv_waiting(&mut inbound.bytes)
            .map_err(DtlsError::Socket)?;
        match got {
            Some(got) if !got.cut && got.from == self.below.peer => inbound.len = got.len,
            _ => return Ok(None),
        }
        drop(inbound);
        self.open(buf)
    }

    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Self::Error> {
        loop {
            if let Some(got) = self.open(buf)? {
                return Ok(Some(got));
            }
            if !self.below.fetch().map_err(DtlsError::Socket)? {
                return Ok(None);
            }
        }
    }

    fn holds_datagram(&self) -> bool {
        self.below.holds() || self.session.borrow().pending() || self.below.socket.holds_datagram()
    }

    const RESOLVES: bool = S::RESOLVES;

    fn resolve(
        name: &wz_runtime_coop::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        S::resolve(name, found)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = S::Waits;

        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self.below.socket.input_wait()
        }
    }
}

#[cfg(all(test, feature = "vendored", feature = "host-lock"))]
mod tests {
    use std::boxed::Box;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Instant;
    use std::vec::Vec;

    use wz_runtime_coop::datagram_loss::DatagramLoss;

    use super::*;
    use crate::tests::library;

    const KEY: [u8; 16] = *b"0123456789abcdef";
    const CLIENT: SocketAddr = SocketAddr::new(IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 40_001);
    const SERVER: SocketAddr = SocketAddr::new(IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 40_002);
    const BUDGET: HandshakeBudget = HandshakeBudget {
        wait_ms: 5,
        waits: 2_000,
    };

    /// The datagrams queued for one address, and the longest that was.
    #[derive(Default)]
    struct Queue {
        datagrams: Mutex<VecDeque<(SocketAddr, Vec<u8>)>>,
        longest: AtomicU64,
    }

    /// A socket bound to `at` whose datagrams go to `to`'s queue and come from its own.
    struct Mem {
        at: SocketAddr,
        own: Arc<Queue>,
        to: Arc<Queue>,
    }

    impl DatagramSocket for Mem {
        type Error = ();
        wz_runtime_coop::with_heap_link_seams! {
            type Waits = wz_runtime_coop::session_drive::NoWaits;
        }
        type Net = ();

        fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
            Err(())
        }
        fn local(&self) -> SocketAddr {
            self.at
        }
        fn send_to(&self, _to: SocketAddr, bytes: &[u8]) -> Result<(), ()> {
            self.to
                .longest
                .fetch_max(bytes.len() as u64, Ordering::Relaxed);
            self.to
                .datagrams
                .lock()
                .unwrap()
                .push_back((self.at, bytes.to_vec()));
            Ok(())
        }
        fn wait_readable(&self, timeout_ms: c_int) {
            if self.own.datagrams.lock().unwrap().is_empty() {
                thread::sleep(std::time::Duration::from_millis(
                    timeout_ms.clamp(0, 2) as u64
                ));
            }
        }
        fn times_out(&self) -> bool {
            false
        }
        fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, ()> {
            self.try_recv(buf)
        }
        fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, ()> {
            let Some((from, datagram)) = self.own.datagrams.lock().unwrap().pop_front() else {
                return Ok(None);
            };
            let got = Received::copied(datagram.len(), buf.len(), from);
            buf[..got.len].copy_from_slice(&datagram[..got.len]);
            Ok(Some(got))
        }
    }

    /// The time since the test began, as a session's clock.
    #[derive(Clone)]
    struct Wall(Instant);

    impl ClockSource for Wall {
        fn now_us(&self) -> u64 {
            self.0.elapsed().as_micros() as u64
        }
    }

    /// The two queues and the sockets over them.
    fn pair() -> (Mem, Mem, Arc<Queue>, Arc<Queue>) {
        let (to_client, to_server) = (Arc::new(Queue::default()), Arc::new(Queue::default()));
        let client = Mem {
            at: CLIENT,
            own: to_client.clone(),
            to: to_server.clone(),
        };
        let server = Mem {
            at: SERVER,
            own: to_server.clone(),
            to: to_client.clone(),
        };
        (client, server, to_client, to_server)
    }

    type Sealed = DtlsSocket<Mem, Wall>;

    /// A dial and an accept of one key, the accept on another thread.
    fn meet() -> (Sealed, Sealed, Arc<Queue>, Arc<Queue>) {
        let (client, server, to_client, to_server) = pair();
        let cookies: &'static Cookies = Box::leak(Box::new(Cookies::new().unwrap()));
        let wall = Wall(Instant::now());
        let accepted = {
            let wall = wall.clone();
            thread::spawn(move || {
                let psk = Psk::new(&KEY, b"wz-node").unwrap();
                DtlsSocket::accept(server, CLIENT, &psk, cookies, wall, BUDGET)
            })
        };
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dialled = DtlsSocket::dial(client, SERVER, &psk, wall, BUDGET).expect("the dial");
        let accepted = accepted.join().unwrap().expect("the accept");
        (dialled, accepted, to_client, to_server)
    }

    /// A dial and an accept over two datagram sockets finish their handshake, and each datagram
    /// one sends is one datagram the other reads, from the peer's address, no datagram on the wire
    /// longer than the MTU. Turned red by a socket that hands the link a record's bytes still
    /// sealed (`DtlsSocket::open`), or a session opened without its MTU.
    #[test]
    fn a_dial_and_an_accept_carry_one_datagram_for_each_the_link_sends() {
        let _library = library();
        let (client, server, to_client, to_server) = meet();
        assert_eq!(client.payload_max(), DTLS_DATAGRAM_MAX - 37);
        let sent = [0x42u8; 500];
        client
            .send_to(SERVER, &sent)
            .expect("a datagram sealed and sent");
        let mut buf = [0u8; 2048];
        assert_eq!(
            server.try_recv(&mut buf),
            Ok(Some(Received::whole(500, CLIENT)))
        );
        assert_eq!(&buf[..500], &sent[..]);
        server.send_to(CLIENT, b"back").unwrap();
        assert_eq!(
            client.try_recv(&mut buf),
            Ok(Some(Received::whole(4, SERVER)))
        );
        assert_eq!(&buf[..4], b"back");
        assert_eq!(server.try_recv(&mut buf), Ok(None), "nothing more to read");
        for queue in [&to_client, &to_server] {
            assert!(queue.longest.load(Ordering::Relaxed) <= DTLS_DATAGRAM_MAX as u64);
        }
    }

    /// A datagram longer than one record carries is refused whole and read by the link as that
    /// datagram lost for its length, the next going as it would have; a plain datagram from
    /// another address reaches no link. Turned red by a refusal read as the socket's end
    /// (`DtlsSocket::lost_datagram`), or a socket that hands on another source's datagram.
    #[test]
    fn a_datagram_past_the_mtu_is_lost_alone_and_another_source_never_reaches_the_link() {
        let _library = library();
        let (client, server, _to_client, to_server) = meet();
        let over = std::vec![0u8; client.payload_max() + 1];
        let refused = client
            .send_to(SERVER, &over)
            .expect_err("too long for one record");
        assert_eq!(
            <Sealed as DatagramSocket>::lost_datagram(&refused),
            Some(DatagramLoss::Oversize)
        );
        client.send_to(SERVER, b"next").unwrap();
        let elsewhere = SocketAddr::new(IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 40_009);
        to_server
            .datagrams
            .lock()
            .unwrap()
            .push_front((elsewhere, std::vec![23, 254, 253, 0, 1]));
        let mut buf = [0u8; 2048];
        assert_eq!(
            server.try_recv(&mut buf),
            Ok(Some(Received::whole(4, CLIENT)))
        );
        assert_eq!(&buf[..4], b"next");
    }

    /// A dial no peer answers is refused once its budget of waits is spent. Turned red by a
    /// handshake loop that waits without counting (`DtlsSocket::handshake`).
    #[test]
    fn a_dial_no_peer_answers_is_refused_within_its_budget() {
        let _library = library();
        let (client, _server, _to_client, _to_server) = pair();
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let budget = HandshakeBudget {
            wait_ms: 1,
            waits: 3,
        };
        assert_eq!(
            DtlsSocket::dial(client, SERVER, &psk, Wall(Instant::now()), budget).err(),
            Some(LinkOpenError::Refused)
        );
    }
}
