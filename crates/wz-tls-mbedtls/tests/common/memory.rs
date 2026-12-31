// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Connections in memory between the channel and its peers, all on the test's own thread: a peer
//! runs only when it is given a turn, when the channel's end waits on its stream or when the test
//! asks, so the order of the two ends is the test's and no clock is read. That nothing comes any
//! more is a fact here and not a time: no byte moved and no end closed in a turn of every peer
//! ([`Network::turn`]). The peers are rustls driven without a socket, or bytes written raw.
//!
//! Each test binary uses a part of it.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::ffi::c_int;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, Connection, ServerConfig, ServerConnection};

use wz_runtime_coop::erased_socket::Present;
use wz_runtime_coop::session_drive::LinkProto;
use wz_runtime_coop::stream_link::{StreamDial, StreamEnds, StreamListen, StreamSocket, Taken};
use wz_session_core::transport_refusal::LinkOpenError;

/// `port` on the IPv4 loopback, the address of every end here.
pub fn at(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

fn lock<T: ?Sized>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One direction of a connection.
struct Pipe {
    way: Mutex<Way>,
    /// The network's count of what moved.
    moved: Arc<AtomicU64>,
}

#[derive(Default)]
struct Way {
    bytes: VecDeque<u8>,
    ended: bool,
}

impl Pipe {
    fn new(moved: &Arc<AtomicU64>) -> Arc<Self> {
        Arc::new(Self {
            way: Mutex::default(),
            moved: Arc::clone(moved),
        })
    }

    fn step(&self) {
        self.moved.fetch_add(1, Ordering::SeqCst);
    }

    /// Put `bytes` in; an ended direction loses them, as a closed socket's peer does.
    fn put(&self, bytes: &[u8]) {
        let mut way = lock(&self.way);
        if !way.ended && !bytes.is_empty() {
            way.bytes.extend(bytes);
            self.step();
        }
    }

    /// Take what is there into `buf`: `Some(0)` once the direction has ended and is empty,
    /// `None` while it is only empty.
    fn take(&self, buf: &mut [u8]) -> Option<usize> {
        let mut way = lock(&self.way);
        if way.bytes.is_empty() {
            return way.ended.then_some(0);
        }
        let n = buf.len().min(way.bytes.len());
        for (slot, byte) in buf.iter_mut().zip(way.bytes.drain(..n)) {
            *slot = byte;
        }
        self.step();
        Some(n)
    }

    fn holds_input(&self) -> bool {
        let way = lock(&self.way);
        way.ended || !way.bytes.is_empty()
    }

    fn end(&self) {
        let mut way = lock(&self.way);
        if !way.ended {
            way.ended = true;
            self.step();
        }
    }
}

/// A peer's end of a connection, closed when it is dropped.
pub struct Far {
    inn: Arc<Pipe>,
    out: Arc<Pipe>,
}

impl Read for Far {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inn.take(buf).ok_or(ErrorKind::WouldBlock.into())
    }
}

impl Write for Far {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.out.put(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Far {
    fn drop(&mut self) {
        self.inn.end();
        self.out.end();
    }
}

/// What is on the other side of a connection from the channel.
trait Peer: Send {
    /// Go as far as what came allows: `true` once the peer is done with the connection, which
    /// closes its end.
    fn turn(&mut self, wire: &mut Far) -> bool;
}

/// What a port of the network does with a connection.
enum Port {
    /// Hands it to the one peer that waits there.
    Serving(Option<Box<dyn Peer>>),
    /// Queues it for the channel's listener.
    Listening(VecDeque<(Arc<Pipe>, Arc<Pipe>)>),
}

struct Shared {
    moved: Arc<AtomicU64>,
    waits: AtomicU64,
    running: Mutex<Vec<(Far, Box<dyn Peer>)>>,
    ports: Mutex<HashMap<u16, Port>>,
    /// Whether the peers run before each write of the channel ([`Network::run_before_writes`]).
    before_writes: AtomicBool,
}

/// The peers of a test and the connections to them.
#[derive(Clone)]
pub struct Network(Arc<Shared>);

/// The first port the network hands out: past 1, which no test holds.
const FIRST_PORT: usize = 7447;

/// The port every connection is made from.
const CLIENT_PORT: u16 = 40_000;

impl Network {
    pub fn new() -> Self {
        Self(Arc::new(Shared {
            moved: Arc::default(),
            waits: AtomicU64::new(0),
            running: Mutex::default(),
            ports: Mutex::default(),
            before_writes: AtomicBool::new(false),
        }))
    }

    /// From now on the peers run before each write of the channel, and one to a peer that closed
    /// its end fails, as a host's does once the peer's stack answered that nobody reads.
    pub fn run_before_writes(&self) {
        self.0.before_writes.store(true, Ordering::SeqCst);
    }

    fn moved(&self) -> u64 {
        self.0.moved.load(Ordering::SeqCst)
    }

    /// How many times an end of the channel waited on its stream.
    pub fn waits(&self) -> u64 {
        self.0.waits.load(Ordering::SeqCst)
    }

    /// Give every peer one turn: whether a byte moved or an end closed.
    pub fn turn(&self) -> bool {
        let before = self.moved();
        lock(&self.0.running).retain_mut(|(wire, peer)| !peer.turn(wire));
        self.moved() != before
    }

    /// Run the peers until none of them has anything left to do.
    fn settle(&self) {
        while self.turn() {}
    }

    /// Run `near` and the peers in turns until `near` answers; `None` once a round of both moved
    /// nothing, after which no later round can.
    pub fn until<T>(&self, mut near: impl FnMut() -> Option<T>) -> Option<T> {
        loop {
            let before = self.moved();
            if let Some(answer) = near() {
                return Some(answer);
            }
            self.turn();
            if self.moved() == before {
                return None;
            }
        }
    }

    /// What dials the network's ports and listens on them, as the stack under the channel.
    pub fn dial(&self) -> Dial {
        Dial(self.clone())
    }

    fn open(&self, port: Port) -> u16 {
        let mut ports = lock(&self.0.ports);
        let number = u16::try_from(FIRST_PORT + ports.len()).expect("a port number");
        ports.insert(number, port);
        number
    }

    /// The two directions of a new connection: to the peer, and to the channel.
    fn pipes(&self) -> (Arc<Pipe>, Arc<Pipe>) {
        (Pipe::new(&self.0.moved), Pipe::new(&self.0.moved))
    }

    fn run(&self, wire: Far, peer: Box<dyn Peer>) {
        lock(&self.0.running).push((wire, peer));
    }

    /// The channel's end of a connection to `peer` at `to`, which runs from now on.
    fn connect(&self, to: SocketAddr, peer: Box<dyn Peer>) -> Wire {
        let (to_peer, to_channel) = self.pipes();
        self.run(
            Far {
                inn: Arc::clone(&to_peer),
                out: Arc::clone(&to_channel),
            },
            peer,
        );
        Wire {
            network: self.clone(),
            inn: to_channel,
            out: to_peer,
            ends: (at(CLIENT_PORT), to),
            state: State::Open,
        }
    }

    /// Connect `peer` to the channel's listener on `port`.
    fn connect_to(&self, port: u16, peer: Box<dyn Peer>) {
        let (to_peer, to_channel) = self.pipes();
        match lock(&self.0.ports).get_mut(&port) {
            Some(Port::Listening(queue)) => {
                queue.push_back((Arc::clone(&to_channel), Arc::clone(&to_peer)));
            }
            _ => panic!("no listener on port {port}"),
        }
        self.run(
            Far {
                inn: to_peer,
                out: to_channel,
            },
            peer,
        );
    }

    /// A rustls server on a port of its own that serves one connection: an echo until the client
    /// ends the session. It answers the certificate the client presented, if any.
    pub fn serve(&self, config: Arc<ServerConfig>) -> Served<Option<Vec<u8>>> {
        let answer = Answer::default();
        let conn = ServerConnection::new(config).expect("a server session");
        self.served(answer.clone(), Box::new(Echo(conn.into(), answer)))
    }

    /// A peer on a port of its own that reads the first ClientHello it is sent and ends the
    /// connection with no handshake. It answers the host name the hello's `server_name` extension
    /// carries (RFC 6066 section 3), or `None` when it carries none: what a server reads of the
    /// name a client sends, before any library on the server's side judges it.
    pub fn read_hello(&self) -> Served<Option<String>> {
        let answer = Answer::default();
        self.served(answer.clone(), Box::new(HelloReader(Vec::new(), answer)))
    }

    fn served<T>(&self, answer: Answer<T>, peer: Box<dyn Peer>) -> Served<T> {
        Served {
            port: self.open(Port::Serving(Some(peer))),
            ending: Ending {
                network: self.clone(),
                answer,
            },
        }
    }

    /// A peer on a port of its own that takes one connection and never says a word.
    pub fn serve_silence(&self) -> (u16, Heard) {
        let heard = Heard::default();
        let peer = Box::new(Raw(Vec::new(), heard.clone()));
        (self.open(Port::Serving(Some(peer))), heard)
    }

    /// A rustls client connected straight to the end returned: it sends four bytes, reads them
    /// back and ends the session.
    pub fn pinged(&self, config: Arc<ClientConfig>) -> (Wire, Ending<()>) {
        let (peer, ending) = self.pinger(config);
        (self.connect(at(1), peer), ending)
    }

    /// As [`Self::pinged`], connected to the channel's listener on `port`.
    pub fn ping(&self, port: u16, config: Arc<ClientConfig>) -> Ending<()> {
        let (peer, ending) = self.pinger(config);
        self.connect_to(port, peer);
        ending
    }

    fn pinger(&self, config: Arc<ClientConfig>) -> (Box<dyn Peer>, Ending<()>) {
        let answer = Answer::default();
        let peer = Box::new(Pinger {
            conn: client(config),
            sent: false,
            got: Vec::new(),
            answer: answer.clone(),
        });
        let ending = Ending {
            network: self.clone(),
            answer,
        };
        (peer, ending)
    }

    /// A rustls client connected to the listener on `port` that makes its handshake and then holds
    /// the connection, saying nothing.
    pub fn hold(&self, port: u16, config: Arc<ClientConfig>) {
        self.connect_to(port, Box::new(Holder(client(config))));
    }

    /// A peer connected to the listener on `port` that sends `says` and then only listens.
    pub fn say(&self, port: u16, says: &[u8]) -> Heard {
        let heard = Heard::default();
        self.connect_to(port, Box::new(Raw(says.to_vec(), heard.clone())));
        heard
    }
}

fn client(config: Arc<ClientConfig>) -> Connection {
    let name = ServerName::try_from("localhost").expect("a name");
    ClientConnection::new(config, name)
        .expect("a client session")
        .into()
}

/// What a peer answered once it was done.
struct Answer<T>(Arc<Mutex<Option<io::Result<T>>>>);

impl<T> Default for Answer<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(None)))
    }
}

impl<T> Clone for Answer<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Answer<T> {
    /// Keep the end `step` came to, if it came to one: whether it did.
    fn keep(&self, step: io::Result<Option<T>>) -> bool {
        let Some(end) = step.transpose() else {
            return false;
        };
        *lock(&self.0) = Some(end);
        true
    }
}

/// The end of a peer still to come.
pub struct Ending<T> {
    network: Network,
    answer: Answer<T>,
}

impl<T> Ending<T> {
    /// Run the peer to its end: what it answers, or why its session failed.
    #[track_caller]
    pub fn ended(self) -> io::Result<T> {
        self.network.settle();
        let answer = lock(&self.answer.0).take();
        answer.expect("the peer still waits, and nothing more will come")
    }
}

/// A peer that serves one connection on a port of its own.
pub struct Served<T> {
    pub port: u16,
    ending: Ending<T>,
}

impl<T> Served<T> {
    /// As [`Ending::ended`].
    #[track_caller]
    pub fn ended(self) -> io::Result<T> {
        self.ending.ended()
    }

    /// The channel's end of a connection to the peer.
    pub fn connect(&self) -> Wire {
        self.ending
            .network
            .dial()
            .dial(at(self.port))
            .expect("the peer waits on its port")
    }
}

/// Take in every record that came and send what the session has to say. A session the peer's
/// records failed sends its alert first.
fn pump(conn: &mut Connection, wire: &mut Far) -> io::Result<()> {
    let took = loop {
        match conn.read_tls(wire) {
            Ok(0) if conn.is_handshaking() => break Err(ErrorKind::UnexpectedEof.into()),
            Ok(0) => break Ok(()),
            Ok(_) => {
                if let Err(e) = conn.process_new_packets() {
                    break Err(io::Error::new(ErrorKind::InvalidData, e));
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    while conn.wants_write() {
        conn.write_tls(wire)?;
    }
    took
}

/// What the session opened for its reader: `None` while nothing did, `Some(0)` at its end.
fn opened(conn: &mut Connection, buf: &mut [u8]) -> io::Result<Option<usize>> {
    match conn.reader().read(buf) {
        Ok(n) => Ok(Some(n)),
        Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(None),
        Err(e) => Err(e),
    }
}

/// [`Network::serve`]'s peer.
struct Echo(Connection, Answer<Option<Vec<u8>>>);

impl Echo {
    fn step(&mut self, wire: &mut Far) -> io::Result<Option<Option<Vec<u8>>>> {
        let conn = &mut self.0;
        pump(conn, wire)?;
        let mut buf = [0u8; 256];
        while let Some(n) = opened(conn, &mut buf)? {
            if n == 0 {
                return Ok(Some(
                    conn.peer_certificates().map(|chain| chain[0].to_vec()),
                ));
            }
            conn.writer().write_all(&buf[..n])?;
        }
        pump(conn, wire)?;
        Ok(None)
    }
}

impl Peer for Echo {
    fn turn(&mut self, wire: &mut Far) -> bool {
        let step = self.step(wire);
        self.1.keep(step)
    }
}

/// [`Network::ping`]'s peer.
struct Pinger {
    conn: Connection,
    sent: bool,
    got: Vec<u8>,
    answer: Answer<()>,
}

impl Pinger {
    fn step(&mut self, wire: &mut Far) -> io::Result<Option<()>> {
        if !self.sent {
            self.conn.writer().write_all(b"ping")?;
            self.sent = true;
        }
        pump(&mut self.conn, wire)?;
        let mut buf = [0u8; 16];
        while let Some(n) = opened(&mut self.conn, &mut buf)? {
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            self.got.extend_from_slice(&buf[..n]);
        }
        if self.got.len() < 4 {
            return Ok(None);
        }
        assert_eq!(self.got, b"ping");
        self.conn.send_close_notify();
        pump(&mut self.conn, wire)?;
        Ok(Some(()))
    }
}

impl Peer for Pinger {
    fn turn(&mut self, wire: &mut Far) -> bool {
        let step = self.step(wire);
        self.answer.keep(step)
    }
}

/// [`Network::hold`]'s peer.
struct Holder(Connection);

impl Peer for Holder {
    fn turn(&mut self, wire: &mut Far) -> bool {
        pump(&mut self.0, wire).is_err()
    }
}

/// [`Network::read_hello`]'s peer.
struct HelloReader(Vec<u8>, Answer<Option<String>>);

impl HelloReader {
    fn step(&mut self, wire: &mut Far) -> io::Result<Option<Option<String>>> {
        let mut buf = [0u8; 512];
        loop {
            match wire.read(&mut buf) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.0.extend_from_slice(&buf[..n]),
                Err(_) => break,
            }
        }
        let Some((header, rest)) = self.0.split_first_chunk::<5>() else {
            return Ok(None);
        };
        assert_eq!(header[0], 22, "a handshake record");
        let len = usize::from(u16::from_be_bytes([header[3], header[4]]));
        Ok(rest.get(..len).map(server_name_of))
    }
}

impl Peer for HelloReader {
    fn turn(&mut self, wire: &mut Far) -> bool {
        let step = self.step(wire);
        self.1.keep(step)
    }
}

/// The host name of a ClientHello's `server_name` extension (RFC 8446 section 4.1.2, RFC 6066
/// section 3), or `None` when it has none.
fn server_name_of(hello: &[u8]) -> Option<String> {
    let u16_at = |at: usize| usize::from(u16::from_be_bytes([hello[at], hello[at + 1]]));
    assert_eq!(hello[0], 1, "a ClientHello");
    // The message type and length (4), the legacy version (2) and the random (32).
    let mut at = 4 + 2 + 32;
    at += 1 + usize::from(hello[at]);
    at += 2 + u16_at(at);
    at += 1 + usize::from(hello[at]);
    let end = at + 2 + u16_at(at);
    at += 2;
    while at + 4 <= end {
        let (kind, len) = (u16_at(at), u16_at(at + 2));
        let body = &hello[at + 4..at + 4 + len];
        if kind == 0 {
            // The list's length (2), the name's type (1, host_name is 0) and length (2).
            assert_eq!(body[2], 0, "a host_name");
            let name = &body[5..5 + usize::from(u16::from_be_bytes([body[3], body[4]]))];
            return Some(String::from_utf8(name.to_vec()).expect("a host name is ASCII"));
        }
        at += 4 + len;
    }
    None
}

/// What a peer that speaks no TLS was sent, and whether the channel ended the connection.
#[derive(Clone, Default)]
pub struct Heard(Arc<Mutex<(Vec<u8>, bool)>>);

impl Heard {
    pub fn bytes(&self) -> Vec<u8> {
        lock(&self.0).0.clone()
    }

    pub fn ended(&self) -> bool {
        lock(&self.0).1
    }
}

/// [`Network::say`]'s peer: what it still has to say, and what it heard.
struct Raw(Vec<u8>, Heard);

impl Peer for Raw {
    fn turn(&mut self, wire: &mut Far) -> bool {
        wire.out.put(&std::mem::take(&mut self.0));
        let mut heard = lock(&self.1 .0);
        let mut buf = [0u8; 512];
        while let Ok(n) = wire.read(&mut buf) {
            if n == 0 {
                heard.1 = true;
                return true;
            }
            heard.0.extend_from_slice(&buf[..n]);
        }
        false
    }
}

/// Where a [`Wire`] is in being connected.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Begun: made at the first ask.
    Connecting,
    /// Begun to a port nothing holds: every ask is refused.
    Refused,
    Open,
}

/// The connection was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectRefused;

/// The channel's end of a connection, closed when it is dropped. A wait on it gives every peer a
/// turn and takes no time.
pub struct Wire {
    network: Network,
    inn: Arc<Pipe>,
    out: Arc<Pipe>,
    /// This end's address, then the peer's.
    ends: (SocketAddr, SocketAddr),
    state: State,
}

impl Wire {
    fn waited(&self) {
        self.network.0.waits.fetch_add(1, Ordering::SeqCst);
    }

    /// Bytes for a caller that cannot go on without them: `None` when none will ever come, both
    /// ends waiting for each other.
    pub fn read_blocking(&self, buf: &mut [u8]) -> Option<usize> {
        self.network.until(|| self.inn.take(buf))
    }

    pub fn write_blocking(&self, bytes: &[u8]) -> usize {
        self.out.put(bytes);
        bytes.len()
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl StreamSocket for Wire {
    type Error = ConnectRefused;
    type Carried = Present;

    const WRITES_NOW: bool = true;

    fn lost_cause_of(_: &ConnectRefused) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::OsError(0)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: self.ends.0,
            peer: self.ends.1,
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, ConnectRefused> {
        if self.network.0.before_writes.load(Ordering::SeqCst) {
            self.network.settle();
            if lock(&self.out.way).ended {
                return Err(ConnectRefused);
            }
        }
        self.out.put(bytes);
        Ok(bytes.len())
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        self.waited();
        if !self.inn.holds_input() {
            self.network.turn();
        }
    }

    fn wait_writable(&self, _timeout_us: u64) -> (bool, u64) {
        self.waited();
        (true, 0)
    }

    fn connected(&mut self) -> Result<bool, ConnectRefused> {
        match self.state {
            State::Open => Ok(true),
            State::Refused => Err(ConnectRefused),
            State::Connecting => {
                self.state = State::Open;
                self.out.step();
                Ok(false)
            }
        }
    }

    fn try_read_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, ConnectRefused> {
        Ok(self.inn.take(buf))
    }

    fn shutdown(&self) {
        self.inn.end();
        self.out.end();
    }
}

/// The stack under the channel: a dial of the network's ports, and a listener on one.
#[derive(Clone)]
pub struct Dial(Network);

impl StreamDial for Dial {
    type Stream = Wire;
    type Listener = Listener;

    fn dial(&self, to: SocketAddr) -> Result<Wire, LinkOpenError> {
        let peer = match lock(&self.0 .0.ports).get_mut(&to.port()) {
            Some(Port::Serving(peer)) => peer.take(),
            _ => None,
        };
        peer.map(|peer| self.0.connect(to, peer))
            .ok_or(LinkOpenError::Refused)
    }

    fn dial_started(&self, to: SocketAddr) -> Result<Wire, LinkOpenError> {
        Ok(match self.dial(to) {
            Ok(mut wire) => {
                wire.state = State::Connecting;
                wire
            }
            Err(_) => {
                let (out, inn) = self.0.pipes();
                Wire {
                    network: self.0.clone(),
                    inn,
                    out,
                    ends: (at(CLIENT_PORT), to),
                    state: State::Refused,
                }
            }
        })
    }

    fn listen(&self, _at: SocketAddr) -> Result<Listener, LinkOpenError> {
        let port = self.0.open(Port::Listening(VecDeque::new()));
        Ok(Listener(self.0.clone(), port))
    }
}

/// A listener on a port of the network.
pub struct Listener(Network, u16);

impl StreamListen for Listener {
    type Stream = Wire;

    fn local(&self) -> SocketAddr {
        at(self.1)
    }

    fn accept(&self, into: &mut Option<Wire>) -> Taken {
        let next = match lock(&self.0 .0.ports).get_mut(&self.1) {
            Some(Port::Listening(queue)) => queue.pop_front(),
            _ => None,
        };
        match next {
            Some((inn, out)) => {
                *into = Some(Wire {
                    network: self.0.clone(),
                    inn,
                    out,
                    ends: (self.local(), at(CLIENT_PORT)),
                    state: State::Open,
                });
                // Taking a connection is a step of its own: what is behind it in the queue is
                // found by the next call.
                self.0 .0.moved.fetch_add(1, Ordering::SeqCst);
                Taken::Link
            }
            None => Taken::Nothing,
        }
    }
}
