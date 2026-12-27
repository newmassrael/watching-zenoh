// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One rustls session and the ciphertext it holds on each side ([`RustlsChannel`]), and what
//! makes one for a dial or an accept ([`RustlsPolicy`]).
//!
//! rustls's unbuffered API hands back one state at a time for the ciphertext it is given, and each
//! state is answered in memory: a handshake record is encoded behind the outbound ciphertext,
//! application data is copied out of the inbound ciphertext it was decrypted in, and a write is
//! encrypted behind the outbound ciphertext once the session is open. Each call of the channel
//! moves the ciphertext through the stream below it is handed, without waiting and in place: the
//! stream writes straight from the outbound ciphertext and reads straight into the inbound one's
//! room.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::mem;
use core::net::IpAddr;

use rustls::client::{ResolvesClientCert, UnbufferedClientConnection};
use rustls::pki_types::{self, ServerName};
use rustls::server::danger::ClientCertVerifier;
use rustls::server::{ClientHello, ResolvesServerCert, UnbufferedServerConnection};
use rustls::sign::CertifiedKey;
use rustls::time_provider::TimeProvider;
use rustls::unbuffered::{ConnectionState, EncodeError, EncryptError, InsufficientSizeError};
use rustls::{ClientConfig, CommonState, ServerConfig, SignatureScheme};
use wz_host_sync::in_place::Mutex;
use wz_runtime_coop::tls_stream::{
    ChannelPolicy, DialName, Io, Refused, Role, SealedChannel, Step, Transport, Want, Zid,
};
use wz_session_core::transport_refusal::LinkOpenError;

use crate::expiry::chain_expiry;
use crate::trust::{provider, zid_of, Clock, Identity, Roots, RustlsTrust, SharedIdentity};
use crate::verify::AnyServerName;
use crate::RustlsError;

/// The inbound ciphertext's room: one whole record of the largest a peer may send, its header and
/// a TLS 1.2 ciphertext of 2^14 + 2048 bytes (RFC 5246, 6.2.3; a TLS 1.3 record is smaller). rustls
/// opens a record only once all of it is held, so a smaller room could never open one.
const IN_BYTES: usize = 5 + (1 << 14) + 2048;

/// The most plaintext one seal takes: one record's worth, so the outbound ciphertext holds a
/// record and not a whole write.
const SEAL_BYTES: usize = 1 << 14;

/// Bytes held in order: what was put and not taken lies in `bytes[head..tail]`. The room behind
/// grows as a put needs it and is kept.
struct Held {
    bytes: Vec<u8>,
    head: usize,
    tail: usize,
}

/// What a write into a [`Held`]'s room came to when it wrote nothing.
enum Need {
    /// The room must hold this many bytes.
    Room(usize),
    /// The write was refused for another reason.
    Refused,
}

impl Held {
    const fn new() -> Self {
        Self {
            bytes: Vec::new(),
            head: 0,
            tail: 0,
        }
    }

    fn is_empty(&self) -> bool {
        self.head == self.tail
    }

    /// Copy the oldest held bytes into `into`: how many.
    fn peek(&self, into: &mut [u8]) -> usize {
        let n = into.len().min(self.tail - self.head);
        into[..n].copy_from_slice(&self.bytes[self.head..self.head + n]);
        n
    }

    /// The bytes held, oldest first.
    fn held(&self) -> &[u8] {
        &self.bytes[self.head..self.tail]
    }

    /// The oldest `n` held bytes are taken; more than are held is out of order.
    fn take(&mut self, n: usize) -> Result<(), RustlsError> {
        if n > self.tail - self.head {
            return Err(RustlsError::State);
        }
        self.head += n;
        if self.head == self.tail {
            self.head = 0;
            self.tail = 0;
        }
        Ok(())
    }

    /// The room behind the held bytes, at least `need` long: the held bytes moved to the front
    /// first, the buffer grown only when that is not room enough.
    fn room(&mut self, need: usize) -> Result<&mut [u8], RustlsError> {
        if self.bytes.len() - self.tail < need {
            if self.head > 0 {
                self.bytes.copy_within(self.head..self.tail, 0);
                self.tail -= self.head;
                self.head = 0;
            }
            if self.bytes.len() - self.tail < need {
                let more = self.tail + need - self.bytes.len();
                self.bytes
                    .try_reserve_exact(more)
                    .map_err(|_| RustlsError::OutOfMemory)?;
                self.bytes.resize(self.tail + need, 0);
            }
        }
        Ok(&mut self.bytes[self.tail..])
    }

    /// Put what `write` writes into the room behind the held bytes, grown to what it says it
    /// needs.
    fn put(
        &mut self,
        mut write: impl FnMut(&mut [u8]) -> Result<usize, Need>,
    ) -> Result<(), RustlsError> {
        let mut need = 0;
        loop {
            match write(self.room(need)?) {
                Ok(n) => {
                    self.tail += n;
                    return Ok(());
                }
                Err(Need::Room(more)) if more > need => need = more,
                Err(_) => return Err(RustlsError::State),
            }
        }
    }

    /// Put `bytes` behind the held ones.
    fn push(&mut self, bytes: &[u8]) -> Result<(), RustlsError> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.room(bytes.len())?[..bytes.len()].copy_from_slice(bytes);
        self.tail += bytes.len();
        Ok(())
    }
}

/// The room an encoding needs, or its refusal.
fn encode_need(error: EncodeError) -> Need {
    match error {
        EncodeError::InsufficientSize(InsufficientSizeError { required_size }) => {
            Need::Room(required_size)
        }
        _ => Need::Refused,
    }
}

/// The room an encryption needs, or its refusal.
fn encrypt_need(error: EncryptError) -> Need {
    match error {
        EncryptError::InsufficientSize(InsufficientSizeError { required_size }) => {
            Need::Room(required_size)
        }
        _ => Need::Refused,
    }
}

/// The session of either end.
enum Conn {
    Client(UnbufferedClientConnection),
    Server(UnbufferedServerConnection),
}

impl Conn {
    fn common(&self) -> &CommonState {
        match self {
            Conn::Client(conn) => conn,
            Conn::Server(conn) => conn,
        }
    }
}

/// What a call asks of the session once it is open.
#[derive(Clone, Copy)]
enum Act<'a> {
    /// Nothing: the call reads, or turns the handshake.
    Nothing,
    /// Encrypt these bytes behind the outbound ciphertext.
    Seal(&'a [u8]),
    /// Encrypt the notice that the session ends.
    Close,
}

/// What one state of the session came to.
enum Turn {
    /// Something was done; ask again.
    Again,
    /// A flight is complete behind the outbound ciphertext, which the stream below must take.
    Sent,
    /// The session needs the peer's records.
    Blocked,
    /// The session may write: what the call asked was done.
    Open,
    /// The peer ended the session; seen once.
    PeerClosed,
    /// Both ends have ended the session.
    Closed,
}

/// Answer one state: what it came to.
fn on_state<Data>(
    state: ConnectionState<'_, '_, Data>,
    act: Act<'_>,
    out: &mut Held,
    plain: &mut Held,
    into: &mut [u8],
    given: &mut usize,
) -> Result<Turn, RustlsError> {
    match state {
        // Decrypted in the inbound ciphertext, which the call drops after: straight into the
        // reader's buffer while nothing waits ahead of it, kept after that.
        ConnectionState::ReadTraffic(mut traffic) => {
            while let Some(record) = traffic.next_record() {
                let payload = record?.payload;
                let direct = if plain.is_empty() {
                    (into.len() - *given).min(payload.len())
                } else {
                    0
                };
                into[*given..*given + direct].copy_from_slice(&payload[..direct]);
                *given += direct;
                plain.push(&payload[direct..])?;
            }
            Ok(Turn::Again)
        }
        ConnectionState::EncodeTlsData(mut encode) => {
            out.put(|room| encode.encode(room).map_err(encode_need))?;
            Ok(Turn::Again)
        }
        // The flight is behind the outbound ciphertext; the stream below takes it from there.
        ConnectionState::TransmitTlsData(transmit) => {
            transmit.done();
            Ok(Turn::Sent)
        }
        ConnectionState::BlockedHandshake => Ok(Turn::Blocked),
        ConnectionState::WriteTraffic(mut traffic) => {
            match act {
                Act::Nothing => {}
                Act::Seal(bytes) => {
                    out.put(|room| traffic.encrypt(bytes, room).map_err(encrypt_need))?
                }
                Act::Close => {
                    out.put(|room| traffic.queue_close_notify(room).map_err(encrypt_need))?
                }
            }
            Ok(Turn::Open)
        }
        ConnectionState::PeerClosed => Ok(Turn::PeerClosed),
        ConnectionState::Closed => Ok(Turn::Closed),
        // Early data: no config here offers it.
        _ => Err(RustlsError::State),
    }
}

/// What the session's lock guards: the session, the ciphertext on each side, and the opened bytes
/// a read has not taken. Memory only: no call made while it is held reaches the stream below.
struct Session {
    conn: Conn,
    /// The inbound ciphertext, `incoming[..filled]`, in a buffer of [`IN_BYTES`].
    incoming: Vec<u8>,
    filled: usize,
    /// The outbound ciphertext.
    out: Held,
    /// Bytes opened that a read had no room for.
    plain: Held,
    /// The plaintext the last seal took, counted as taken by the next once it found the outbound
    /// ciphertext empty.
    sealed: usize,
    /// Ciphertext came that the session has not been asked to open.
    fresh: bool,
    /// The stream below ended.
    ended: bool,
    /// The peer ended the session.
    peer_closed: bool,
    /// The notice that this end ends the session was sealed.
    close_sealed: bool,
}

impl Session {
    /// Hand the session the inbound ciphertext once and answer the state it comes to; the bytes
    /// it is done with leave the inbound ciphertext after.
    fn drive(
        &mut self,
        act: Act<'_>,
        into: &mut [u8],
        given: &mut usize,
    ) -> Result<Turn, RustlsError> {
        let Self {
            conn,
            incoming,
            filled,
            out,
            plain,
            ..
        } = self;
        let (discard, turn) = match conn {
            Conn::Client(conn) => {
                let status = conn.process_tls_records(&mut incoming[..*filled]);
                let turn = status
                    .state
                    .map_err(RustlsError::from)
                    .and_then(|state| on_state(state, act, out, plain, into, given));
                (status.discard, turn)
            }
            Conn::Server(conn) => {
                let status = conn.process_tls_records(&mut incoming[..*filled]);
                let turn = status
                    .state
                    .map_err(RustlsError::from)
                    .and_then(|state| on_state(state, act, out, plain, into, given));
                (status.discard, turn)
            }
        };
        incoming.copy_within(discard..*filled, 0);
        *filled -= discard;
        turn
    }

    /// Move the outbound ciphertext onto the stream below through `io`, as far as it takes it
    /// now: `true` once none is left.
    fn flush<T: Transport>(&mut self, io: &T) -> Result<bool, RustlsError> {
        while !self.out.is_empty() {
            match io.send(self.out.held()) {
                Io::Done(n) => self.out.take(n)?,
                Io::WouldBlock => return Ok(false),
                Io::Failed => return Err(RustlsError::Transport),
            }
        }
        Ok(true)
    }

    /// Read what the stream below holds through `io` into the inbound ciphertext's room, as far as
    /// there is room: whether anything came (bytes, or the end of the stream, seen once).
    fn fill<T: Transport>(&mut self, io: &T) -> Result<bool, RustlsError> {
        if self.ended || self.filled == self.incoming.len() {
            return Ok(false);
        }
        let room = &mut self.incoming[self.filled..];
        match io.recv(room) {
            Io::Done(0) => self.ended = true,
            Io::Done(n) => self.filled += n.min(room.len()),
            Io::WouldBlock => return Ok(false),
            Io::Failed => return Err(RustlsError::Transport),
        }
        self.fresh = true;
        Ok(true)
    }

    /// One turn of the handshake, the ciphertext moved through `io` both ways between the
    /// session's steps. A turn that waits for the peer has sent what it owes first.
    fn handshake<T: Transport>(&mut self, io: &T) -> Result<Step<()>, RustlsError> {
        loop {
            if !self.flush(io)? {
                return Ok(Step::Wait(Want::Write));
            }
            match self.step_handshake()? {
                Step::Done(()) => {
                    return Ok(if self.flush(io)? {
                        Step::Done(())
                    } else {
                        Step::Wait(Want::Write)
                    });
                }
                // A flight is complete behind the outbound ciphertext: the next pass sends it.
                Step::Wait(Want::Write) => {}
                Step::Wait(Want::Read) => {
                    if !self.fill(io)? {
                        return Ok(Step::Wait(if self.flush(io)? {
                            Want::Read
                        } else {
                            Want::Write
                        }));
                    }
                }
            }
        }
    }

    /// Seal `bytes` record by record, each once the outbound ciphertext has reached the stream
    /// below through `io`: how many of them are taken.
    fn write<T: Transport>(&mut self, io: &T, bytes: &[u8]) -> Result<usize, RustlsError> {
        let mut taken = 0;
        loop {
            if !self.flush(io)? || !self.seal(bytes, &mut taken)? {
                return Ok(taken);
            }
        }
    }

    /// Open what the inbound ciphertext holds; when that is no whole record the stream below is
    /// read into it through `io` and the session asked again.
    fn read<T: Transport>(&mut self, io: &T, into: &mut [u8]) -> Result<Step<usize>, RustlsError> {
        loop {
            if let Step::Done(n) = self.open(into)? {
                return Ok(Step::Done(n));
            }
            if !self.fill(io)? {
                return Ok(Step::Wait(Want::Read));
            }
        }
    }

    /// Advance the handshake over the ciphertext held: done once the session is open and its last
    /// flight is behind the outbound ciphertext.
    fn step_handshake(&mut self) -> Result<Step<()>, RustlsError> {
        loop {
            match self.drive(Act::Nothing, &mut [], &mut 0)? {
                Turn::Again => {}
                Turn::Sent => return Ok(Step::Wait(Want::Write)),
                // A server may write before the client's last flight has come (0.5-RTT): the
                // session is open only once that flight, and the chain it carries, verified.
                Turn::Open if !self.conn.common().is_handshaking() => return Ok(Step::Done(())),
                Turn::Open | Turn::Blocked => {
                    if self.ended {
                        return Err(RustlsError::Closed);
                    }
                    self.fresh = false;
                    return Ok(Step::Wait(Want::Read));
                }
                Turn::PeerClosed | Turn::Closed => return Err(RustlsError::Closed),
            }
        }
    }

    fn seal(&mut self, bytes: &[u8], taken: &mut usize) -> Result<bool, RustlsError> {
        *taken += mem::take(&mut self.sealed);
        let rest = bytes.get(*taken..).ok_or(RustlsError::State)?;
        if rest.is_empty() {
            return Ok(false);
        }
        let chunk = &rest[..rest.len().min(SEAL_BYTES)];
        loop {
            match self.drive(Act::Seal(chunk), &mut [], &mut 0)? {
                Turn::Again | Turn::Sent => {}
                Turn::PeerClosed => self.peer_closed = true,
                Turn::Open => {
                    self.sealed = chunk.len();
                    return Ok(true);
                }
                Turn::Blocked => return Err(RustlsError::State),
                Turn::Closed => return Err(RustlsError::Closed),
            }
        }
    }

    fn open(&mut self, into: &mut [u8]) -> Result<Step<usize>, RustlsError> {
        if into.is_empty() {
            return Ok(Step::Done(0));
        }
        let mut given = self.plain.peek(into);
        self.plain.take(given)?;
        if given > 0 {
            return Ok(Step::Done(given));
        }
        loop {
            if self.peer_closed {
                return Ok(Step::Done(0));
            }
            match self.drive(Act::Nothing, into, &mut given)? {
                Turn::Again | Turn::Sent => {}
                Turn::PeerClosed => self.peer_closed = true,
                Turn::Closed => return Ok(Step::Done(given)),
                Turn::Open | Turn::Blocked => {
                    self.fresh = false;
                    return Ok(if given > 0 || self.ended {
                        Step::Done(given)
                    } else {
                        Step::Wait(Want::Read)
                    });
                }
            }
            if given > 0 {
                return Ok(Step::Done(given));
            }
        }
    }

    /// Seal the notice once, where the session can write; best effort.
    fn close(&mut self) {
        if mem::replace(&mut self.close_sealed, true) {
            return;
        }
        loop {
            match self.drive(Act::Close, &mut [], &mut 0) {
                Ok(Turn::Again | Turn::Sent) => {}
                Ok(Turn::PeerClosed) => self.peer_closed = true,
                _ => return,
            }
        }
    }

    fn peer_zid(&self) -> Result<Zid, RustlsError> {
        let end = self
            .conn
            .common()
            .peer_certificates()
            .and_then(|chain| chain.first())
            .ok_or(RustlsError::NoPeer)?;
        zid_of(end).ok_or(RustlsError::NoPeer)
    }

    fn peer_chain_expiry(&self) -> Result<Option<u64>, RustlsError> {
        chain_expiry(self.conn.common().peer_certificates().unwrap_or_default())
    }

    fn lend_peer_end(&self, read: &mut dyn FnMut(&[u8])) {
        if let Some(end) = self
            .conn
            .common()
            .peer_certificates()
            .and_then(|chain| chain.first())
        {
            read(end.as_ref());
        }
    }
}

/// One rustls session and the ciphertext it holds on each side: the channel a
/// `wz_runtime_coop::tls_stream::TlsStream` runs over. A link's read and a send on it reach it
/// from two threads at once; the host's lock keeps their calls apart, and the calls a call makes on
/// the stream below never wait, so none waits long.
pub struct RustlsChannel {
    state: Mutex<Session>,
}

impl SealedChannel for RustlsChannel {
    type Error = RustlsError;

    fn handshake<T: Transport>(&self, io: &T) -> Result<Step<()>, RustlsError> {
        self.state.lock().handshake(io)
    }

    fn write<T: Transport>(&self, io: &T, bytes: &[u8]) -> Result<usize, RustlsError> {
        self.state.lock().write(io, bytes)
    }

    fn read<T: Transport>(&self, io: &T, buf: &mut [u8]) -> Result<Step<usize>, RustlsError> {
        self.state.lock().read(io, buf)
    }

    // A part of a record waits for the rest from the stream below: only ciphertext that came
    // since the session last asked for more, and bytes opened and not read, are worth a read.
    fn holds_unread(&self) -> bool {
        let state = self.state.lock();
        state.fresh || !state.plain.is_empty()
    }

    fn close_notify<T: Transport>(&self, io: &T) {
        let mut state = self.state.lock();
        state.close();
        let _ = state.flush(io);
    }

    fn peer_zid(&self) -> Result<Zid, RustlsError> {
        self.state.lock().peer_zid()
    }

    // rustls verified the chain's dates and hands none out: each is read off its certificate.
    fn peer_chain_expiry(&self) -> Result<Option<u64>, RustlsError> {
        self.state.lock().peer_chain_expiry()
    }

    // rustls keeps the chain the peer presented for the session's life, its end first.
    fn lend_peer_end(&self, read: &mut dyn FnMut(&[u8])) {
        self.state.lock().lend_peer_end(read);
    }

    fn suite(&self) -> Option<&'static str> {
        self.state
            .lock()
            .conn
            .common()
            .negotiated_cipher_suite()
            .and_then(|suite| suite.suite().as_str())
    }
}

/// What makes a rustls session for a dial or an accept: the client config a dial's session is
/// made from and the server config an accept's is, each there when the trust it was made from
/// holds what that end needs.
#[derive(Clone)]
pub struct RustlsPolicy {
    client: Option<Arc<ClientConfig>>,
    server: Option<Arc<ServerConfig>>,
}

impl RustlsPolicy {
    /// The chain-verified policy of `trust`. Refused when its clock gives no time
    /// ([`RustlsError::NoClock`]): the dates are part of the verification, so a program with no
    /// time is refused here rather than handshaking without them. Under mutual TLS without the
    /// identity or the roots, the policy refuses every session it is asked for
    /// ([`RustlsError::NoTrust`]), as an Mbed TLS one does: dropping the client certificate
    /// silently would be a quiet downgrade. Roots that name no certificate of their own to verify a
    /// client by (the public authorities alone, [`Roots::for_dial`] of none) make the dial alone.
    pub fn chain(trust: RustlsTrust) -> Result<Self, RustlsError> {
        let (client, server) = configs(&trust, rustls::DEFAULT_VERSIONS)?;
        Ok(Self {
            client: client.map(Arc::new),
            server: server.map(Arc::new),
        })
    }
}

/// The TLS of a QUIC connection made from `trust`: the client config a dial's handshake is made
/// from and the server config a listener's is, verified and presented as [`RustlsPolicy::chain`]'s
/// are, and offering TLS 1.3 alone, the one version QUIC carries (RFC 9001, section 4.2). The
/// configs are lent to be cloned: a QUIC link states the application protocols its handshake offers
/// (`alpn_protocols`) for each dial and each listener.
#[derive(Clone)]
pub struct QuicTls {
    client: Option<ClientConfig>,
    server: Option<ServerConfig>,
    /// The wall clock a connection's peer's expiry is read against, for a stack whose
    /// connections close at it ([`Self::closing_at_expiry`]).
    expiry_clock: Option<Clock>,
}

impl QuicTls {
    /// The chain-verified TLS of `trust`, refused as [`RustlsPolicy::chain`] refuses it: a clock
    /// that gives no time is [`RustlsError::NoClock`], and mutual TLS without the identity or the
    /// roots makes neither config.
    pub fn chain(trust: RustlsTrust) -> Result<Self, RustlsError> {
        let (client, server) = configs(&trust, &[&rustls::version::TLS13])?;
        Ok(Self {
            client,
            server,
            expiry_clock: None,
        })
    }

    /// The TLS of a stack whose dial and listener are given trusts of their own, as a session's
    /// config gives each role its own pair (`connect_*` and `listen_*`): the client config of
    /// `dial` and the server config of `listen`, each refused as [`Self::chain`] refuses it.
    pub fn of_roles(dial: RustlsTrust, listen: RustlsTrust) -> Result<Self, RustlsError> {
        let (client, _) = configs(&dial, &[&rustls::version::TLS13])?;
        let (_, server) = configs(&listen, &[&rustls::version::TLS13])?;
        Ok(Self {
            client,
            server,
            expiry_clock: None,
        })
    }

    /// The TLS of a stack whose listener is given `listen`, refused as [`Self::chain`] refuses it,
    /// and whose dial is given `dial` where it can make the dial's config: a dial with no trust,
    /// or one whose trust makes no config, holds none, so each of its dials is refused when it is
    /// made, as a link that reads its material where it is made refuses it.
    pub fn of_listener_and_dial(
        dial: Option<RustlsTrust>,
        listen: RustlsTrust,
    ) -> Result<Self, RustlsError> {
        let (_, server) = configs(&listen, &[&rustls::version::TLS13])?;
        let client = dial
            .and_then(|dial| configs(&dial, &[&rustls::version::TLS13]).ok())
            .and_then(|(client, _)| client);
        Ok(Self {
            client,
            server,
            expiry_clock: None,
        })
    }

    /// The TLS of a stack whose connections close when the certificate chain their peer presented
    /// expires on `wall` (`transport/link/tls/close_link_on_expiration`, which upstream zenoh
    /// reads for its QUIC links too: `io/zenoh-links/zenoh-link-quic/src/unicast.rs` @
    /// `if tls_close_link_on_expiration {`); `None`, as a stack is made, closes at no date.
    #[must_use]
    pub fn closing_at_expiry(mut self, wall: Option<Clock>) -> Self {
        self.expiry_clock = wall;
        self
    }

    /// The wall clock a connection of the stack reads its peer's expiry against
    /// ([`Self::closing_at_expiry`]); `None` for a stack whose connections close at no date.
    pub fn expiry_clock(&self) -> Option<Clock> {
        self.expiry_clock
    }

    /// The config a dial's handshake is made from; `None` when the trust named no roots.
    pub fn client(&self) -> Option<&ClientConfig> {
        self.client.as_ref()
    }

    /// The config a listener's handshake is made from; `None` when the trust named no identity.
    pub fn server(&self) -> Option<&ServerConfig> {
        self.server.as_ref()
    }
}

/// An identity as a config presents it, to every peer the same: the config holds a count of it.
struct Presented(SharedIdentity);

impl Presented {
    fn certified(&self) -> Arc<CertifiedKey> {
        let identity: &Identity = (*self.0).as_ref();
        identity.certified()
    }
}

impl core::fmt::Debug for Presented {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Presented")
    }
}

impl ResolvesClientCert for Presented {
    fn resolve(
        &self,
        _root_hint_subjects: &[&[u8]],
        _sigschemes: &[SignatureScheme],
    ) -> Option<Arc<CertifiedKey>> {
        Some(self.certified())
    }

    fn has_certs(&self) -> bool {
        true
    }
}

impl ResolvesServerCert for Presented {
    fn resolve(&self, _client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.certified())
    }
}

/// The client and the server config of `trust` offering `versions`, each there when the trust
/// holds what that end needs, refused as [`RustlsPolicy::chain`] says: neither under mutual TLS
/// that misses a half.
fn configs(
    trust: &RustlsTrust,
    versions: &[&'static rustls::SupportedProtocolVersion],
) -> Result<(Option<ClientConfig>, Option<ServerConfig>), RustlsError> {
    if trust.clock.now().is_none() {
        return Err(RustlsError::NoClock);
    }
    if trust.mutual && (trust.identity.is_none() || trust.roots.is_none()) {
        return Ok((None, None));
    }
    let time: Arc<dyn TimeProvider> = Arc::new(trust.clock);
    let client = trust
        .roots
        .map(|roots| {
            let own = trust.identity.as_ref().filter(|_| trust.mutual);
            client_config(&time, versions, roots, own, trust.verify_name)
        })
        .transpose()?;
    // Under mutual TLS the listener verifies a client by the roots' own certificates; roots that
    // name none (the public authorities, or a dial's roots that hold no certificate) make the dial
    // alone, as a trust missing a half makes neither.
    let server = match (&trust.identity, trust.mutual) {
        (Some(identity), false) => Some(server_config(&time, versions, identity, None)?),
        (Some(identity), true) => trust
            .roots
            .and_then(Roots::clients)
            .map(|clients| server_config(&time, versions, identity, Some(clients)))
            .transpose()?,
        (None, _) => None,
    };
    Ok((client, server))
}

/// The dial's config: the server's chain verified against `roots`, its name too when
/// `verify_name`, and `own` presented when the server asks for a certificate.
fn client_config(
    time: &Arc<dyn TimeProvider>,
    versions: &[&'static rustls::SupportedProtocolVersion],
    roots: &Roots,
    own: Option<&SharedIdentity>,
    verify_name: bool,
) -> Result<ClientConfig, RustlsError> {
    let provider = provider();
    let algorithms = provider.signature_verification_algorithms;
    let builder = ClientConfig::builder_with_details(provider, Arc::clone(time))
        .with_protocol_versions(versions)
        .map_err(|_| RustlsError::NoTrust)?;
    let builder = if verify_name {
        builder.with_root_certificates(roots.servers())
    } else {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyServerName::new(
                roots.servers(),
                algorithms,
            )))
    };
    let config = match own {
        Some(identity) => {
            builder.with_client_cert_resolver(Arc::new(Presented(Arc::clone(identity))))
        }
        None => builder.with_no_client_auth(),
    };
    Ok(config)
}

/// The listener's config: `identity` presented, and a client's chain required to pass
/// `clients` when it is given.
fn server_config(
    time: &Arc<dyn TimeProvider>,
    versions: &[&'static rustls::SupportedProtocolVersion],
    identity: &SharedIdentity,
    clients: Option<Arc<dyn ClientCertVerifier>>,
) -> Result<ServerConfig, RustlsError> {
    let builder = ServerConfig::builder_with_details(provider(), Arc::clone(time))
        .with_protocol_versions(versions)
        .map_err(|_| RustlsError::NoTrust)?;
    let builder = match clients {
        Some(verifier) => builder.with_client_cert_verifier(verifier),
        None => builder.with_no_client_auth(),
    };
    let mut config = builder.with_cert_resolver(Arc::new(Presented(Arc::clone(identity))));
    // Nothing resumes a session (a build without `std` keeps no ticket store), so none is sent.
    config.send_tls13_tickets = 0;
    Ok(config)
}

/// The name rustls sends and checks for a dial of `name`: `None` for a dial that states none,
/// or a host name rustls cannot send.
fn server_name(name: Option<DialName<'_>>) -> Option<ServerName<'static>> {
    match name? {
        DialName::Host(host) => ServerName::try_from(host).ok().map(|name| name.to_owned()),
        DialName::Address(IpAddr::V4(at)) => Some(ServerName::IpAddress(pki_types::IpAddr::V4(
            at.octets().into(),
        ))),
        DialName::Address(IpAddr::V6(at)) => Some(ServerName::IpAddress(pki_types::IpAddr::V6(
            at.segments().into(),
        ))),
    }
}

/// The inbound ciphertext's buffer, from the heap; `None` when it has no room.
fn inbound() -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(IN_BYTES).ok()?;
    bytes.resize(IN_BYTES, 0);
    Some(bytes)
}

impl ChannelPolicy for RustlsPolicy {
    type Channel = RustlsChannel;

    // The buffer first: a dial with no room for a session never connects. A dial with no roots,
    // a listen with no identity, or a dial whose name rustls cannot send, is a policy that cannot
    // make the session.
    fn open(
        &self,
        role: Role,
        name: Option<DialName<'_>>,
    ) -> Result<RustlsChannel, Refused<RustlsError>> {
        let incoming = inbound().ok_or(Refused::Link(LinkOpenError::Exhausted))?;
        let refused = |error: rustls::Error| Refused::Channel(RustlsError::from(error));
        let conn = match role {
            Role::Client => {
                let config = self
                    .client
                    .clone()
                    .ok_or(Refused::Channel(RustlsError::NoTrust))?;
                let name = server_name(name).ok_or(Refused::Channel(RustlsError::NoTrust))?;
                Conn::Client(UnbufferedClientConnection::new(config, name).map_err(refused)?)
            }
            Role::Server => {
                let config = self
                    .server
                    .clone()
                    .ok_or(Refused::Channel(RustlsError::NoTrust))?;
                Conn::Server(UnbufferedServerConnection::new(config).map_err(refused)?)
            }
        };
        Ok(RustlsChannel {
            state: Mutex::new(Session {
                conn,
                incoming,
                filled: 0,
                out: Held::new(),
                plain: Held::new(),
                sealed: 0,
                fresh: false,
                ended: false,
                peer_closed: false,
                close_sealed: false,
            }),
        })
    }

    // The chain is the proof; the peer's zid is what it states.
    fn pinned(&self) -> bool {
        false
    }
}
