// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The channel as a stream over a stream: [`TlsStream`] is a [`StreamSocket`] over another one,
//! [`TlsDial`] the [`StreamDial`] that connects the stream under it and completes the handshake
//! before the link sees a byte, and [`TlsListener`] the [`StreamListen`] that takes a connection
//! and completes the handshake as the accepting end. A dial begun without waiting
//! ([`StreamDial::dial_started`]) runs the same handshake one step for each ask of
//! [`StreamSocket::connected`], so whoever holds the session while it asks never waits on the
//! peer's records. The stream link's framing, loss handling and lent-slot send
//! (`wz_runtime_coop::stream_link`) stay written once: they run over this stream as over a plain
//! connection.
//!
//! Who the peer is depends on the policy the dial or the listener was made with:
//!
//! - [`TlsDial::new`], pinned: each end proves the key its self-signed certificate carries and
//!   the stream names the peer by the zid of that key (decision D1), which the session reports
//!   as verified when it is the zid the peer states
//!   ([`StreamSocket::peer_credential_zid`], read by `peer_identity_verified`).
//! - [`TlsDial::chain`], chain: the peer's certificate chain verifies against roots
//!   ([`ChainTrust`]), as a zenoh router's and a zenoh-pico `tls/` link's does. The peer's zid
//!   is not derived from its key (a router's is its own), so the stream offers no credential zid
//!   and the session takes the zid the peer states; the chain was the proof.
//!
//! The session never touches the stream below. Mbed TLS seals records into a ring of ciphertext
//! the stream holds and opens them from another (`wire`), both in memory its dial took for it,
//! so a call into the library is a computation over memory that returns want-write on a full ring
//! and want-read on an empty one and cannot wait. The stream's own calls (the write the link
//! hands a frame to, the read its receive makes, the handshake's turns) move bytes between the
//! rings and the stream below without waiting, outside every session call, and the waits between
//! them are the stream below's. So the session's lock guards memory alone and is never held across
//! a call on the stream below: two peers whose streams fill each other at once each go on reading
//! what the other sent, and neither holds the session the other's progress needs.

use core::cell::{Cell, RefCell};
use core::ffi::{c_int, CStr};
use core::fmt::Write as _;
use core::net::{IpAddr, SocketAddr};
use core::sync::atomic::{AtomicBool, Ordering};

use wz_runtime_coop::locator_text::HOST_NAME_MAX;
use wz_runtime_coop::session_drive::{LinkOpenError, LinkProto};
use wz_runtime_coop::stream_link::{DialPeer, StreamDial, StreamEnds, StreamListen, StreamSocket};
use wz_runtime_coop::ClockSource;
use wz_session_core::byte_cells::ByteSource;

use crate::channel::{Identity, Role, Session, Step, TlsError, Trust, Want, Zid};
use crate::wire::{RingBytes, Wire, RING_BYTES};

/// Why a [`TlsStream`] call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsStreamError<E> {
    /// The stream under the channel failed, for this reason.
    Transport(E),
    /// The channel failed.
    Tls(TlsError),
}

/// The channel's failure as the channel states it: the stream below failing is its transport's.
fn tls_error<E>(e: TlsStreamError<E>) -> TlsError {
    match e {
        TlsStreamError::Tls(e) => e,
        TlsStreamError::Transport(_) => TlsError::Transport,
    }
}

/// What the session's lock guards: the session, and the wire that holds the rings it seals into
/// and opens from and where the stream's writer stands in a write the session has not finished.
/// Memory only: no call made while it is held reaches the stream below.
struct Sealing {
    session: Session<'static, Wire>,
    wire: Wire,
}

impl Sealing {
    /// Seal the next record of `bytes`, of which `taken` have reached the stream below, into the
    /// out-ring, which the caller has just found empty: what the last write sealed is on the stream
    /// below then, and is taken. `false` once every byte of `bytes` is taken. A caller that hands
    /// over fewer bytes than a write it must finish is [`TlsError::State`].
    fn seal(&mut self, bytes: &[u8], taken: &mut usize) -> Result<bool, TlsError> {
        *taken += self.wire.take_sealed();
        let rest = bytes.get(*taken..).ok_or(TlsError::State)?;
        if rest.is_empty() {
            return Ok(false);
        }
        let offer = match self.wire.again() {
            Some(len) => rest.get(..len).ok_or(TlsError::State)?,
            None => rest,
        };
        match self.session.write(&self.wire, offer)? {
            Step::Done(n) => self.wire.finished(n),
            Step::Wait(_) => self.wire.make_again(offer.len()),
        }
        Ok(true)
    }
}

/// The channel's state, which a stream's read and its writes both reach: a link whose read steps
/// it on one thread while another thread sends on it (the cooperative engine's read task beside a
/// publisher, each holding its own half of the link) reaches it from both at once, and one Mbed
/// TLS context seals the one's records and opens the other's one call at a time. With
/// `host-lock` a call waits for the one another thread is making, which is a computation over
/// memory and never a wait on the stream below (`Sealing`). A build without `host-lock` runs one
/// thread, where a call made inside another is a re-entrant use, refused.
struct SessionCell<T> {
    #[cfg(feature = "host-lock")]
    lock: wz_host_sync::in_place::Mutex<T>,
    #[cfg(not(feature = "host-lock"))]
    cell: RefCell<T>,
}

impl<T> SessionCell<T> {
    fn new(state: T) -> Self {
        Self {
            #[cfg(feature = "host-lock")]
            lock: wz_host_sync::in_place::Mutex::new(state),
            #[cfg(not(feature = "host-lock"))]
            cell: RefCell::new(state),
        }
    }

    /// `f` on the state, once no other call has it.
    fn with<U>(&self, f: impl FnOnce(&mut T) -> U) -> Result<U, TlsError> {
        #[cfg(feature = "host-lock")]
        {
            // A call that panicked leaves the state as the C side left it, so the lock is taken as
            // the panic left it.
            Ok(f(&mut self.lock.lock()))
        }
        #[cfg(not(feature = "host-lock"))]
        {
            let mut state = self.cell.try_borrow_mut().map_err(|_| REENTERED)?;
            Ok(f(&mut state))
        }
    }

    /// [`Self::with`] for a call that fails on its own.
    fn call<U>(&self, f: impl FnOnce(&mut T) -> Result<U, TlsError>) -> Result<U, TlsError> {
        self.with(f)?
    }
}

/// A call made while the session was already borrowed, in a build of one thread: a re-entrant use
/// the single loop never makes, reported rather than allowed.
#[cfg(not(feature = "host-lock"))]
const REENTERED: TlsError = TlsError::State;

/// The most bytes one move between a ring and the stream below carries, copied through the caller's
/// stack so that no lock is held while the stream below is called.
const PUMP_BYTES: usize = if RING_BYTES < 512 { RING_BYTES } else { 512 };

/// A secure channel over the connected stream `S`, its handshake done: the bytes the link
/// writes leave as TLS records and the bytes it reads arrive from them, and the peer is the
/// holder of the key whose zid [`TlsStream::peer_zid`] names.
///
/// With `host-lock` it moves to another thread and is shared between threads wherever `S` is, as
/// a link whose regions' flags are atomic asks of the socket it holds: its session and the rings
/// it seals into are `Send` there, and its lock shares them.
pub struct TlsStream<S: StreamSocket + 'static> {
    socket: S,
    state: SessionCell<Sealing>,
    /// Whether a call is moving the out-ring onto the stream below. One at a time, so that a byte
    /// is written once: the send half is the one mover once the stream is open, and a shutdown
    /// beside it leaves the move to it. Only ever tried, never waited for.
    flushing: AtomicBool,
    /// The zid of the key the peer's certificate carries: always there for a pinned stream, and
    /// for a chain stream whenever the peer presented a certificate (a server that asked for no
    /// client certificate has none to name).
    peer_zid: Option<Zid>,
    /// Whether that zid is the peer's credential (pinned), or only the key's name (chain).
    pinned: bool,
    /// How far a stream begun without waiting is in its opening; `Open` for one handed out whole.
    opening: Opening,
}

/// Where a [`TlsStream`] is in its opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    /// The stream under the channel is still connecting.
    Connecting,
    /// Connected; the handshake has not finished.
    Handshaking,
    /// The handshake is done and the peer is known.
    Open,
}

impl<S: StreamSocket + 'static> TlsStream<S> {
    /// The channel over `socket` whose session is `session`, sealing into and opening from the
    /// rings of `wire`, made under `policy`, at `opening`.
    fn over(
        socket: S,
        session: Session<'static, Wire>,
        wire: Wire,
        policy: &Policy,
        opening: Opening,
    ) -> Self {
        Self {
            socket,
            state: SessionCell::new(Sealing { session, wire }),
            flushing: AtomicBool::new(false),
            peer_zid: None,
            pinned: policy.pinned(),
            opening,
        }
    }

    /// The zid of the key the peer proved in the handshake (decision D1).
    pub fn peer_zid(&self) -> Option<Zid> {
        self.peer_zid
    }

    /// The negotiated cipher suite.
    pub fn suite(&self) -> Option<&'static str> {
        self.state
            .with(|state| state.session.suite())
            .ok()
            .flatten()
            .and_then(|name| name.to_str().ok())
    }

    /// Move what the out-ring holds onto the stream below, as far as it takes it without waiting:
    /// `true` once the ring is empty. A move another call is making is left to it, and answered
    /// `false`, as a stream below with no room is.
    fn flush(&self) -> Result<bool, TlsStreamError<S::Error>> {
        if self.flushing.swap(true, Ordering::Acquire) {
            return Ok(false);
        }
        let drained = self.drain();
        self.flushing.store(false, Ordering::Release);
        drained
    }

    /// [`Self::flush`], made by its one mover.
    ///
    /// Out of line, as [`Self::fill`] is: the chunk each moves through is then in a frame of its
    /// own, beneath which only the stream below is called, and not in the frame of the dial or the
    /// accept that turns the handshake, beneath which the session's deeper calls run.
    #[inline(never)]
    fn drain(&self) -> Result<bool, TlsStreamError<S::Error>> {
        let mut chunk = [0u8; PUMP_BYTES];
        loop {
            let held = self
                .state
                .with(|state| state.wire.peek_out(&mut chunk))
                .map_err(TlsStreamError::Tls)?;
            if held == 0 {
                return Ok(true);
            }
            let taken = self
                .socket
                .write(&chunk[..held])
                .map_err(TlsStreamError::Transport)?;
            if taken == 0 {
                return Ok(false);
            }
            self.state
                .with(|state| state.wire.consume_out(taken))
                .map_err(TlsStreamError::Tls)?;
        }
    }

    /// Bring what the stream below has queued into the in-ring, as far as the ring has room and
    /// without waiting: whether anything came (bytes, or the end of the stream, seen once). Reads
    /// are made one at a time (the link's receive is one), so the room found is still there when
    /// the bytes are put in it.
    #[inline(never)]
    fn fill(&self) -> Result<bool, TlsStreamError<S::Error>> {
        let mut chunk = [0u8; PUMP_BYTES];
        let room = self
            .state
            .with(|state| state.wire.in_room())
            .map_err(TlsStreamError::Tls)?;
        let into = &mut chunk[..room.min(PUMP_BYTES)];
        if into.is_empty() {
            return Ok(false);
        }
        match self
            .socket
            .try_read(into)
            .map_err(TlsStreamError::Transport)?
        {
            None => Ok(false),
            Some(0) => {
                self.state
                    .with(|state| state.wire.end_in())
                    .map_err(TlsStreamError::Tls)?;
                Ok(true)
            }
            Some(n) => {
                let came = &into[..n];
                let kept = self
                    .state
                    .with(|state| state.wire.push_in(came))
                    .map_err(TlsStreamError::Tls)?;
                debug_assert_eq!(kept, n, "a read beside the read took the room it was given");
                Ok(true)
            }
        }
    }

    /// One turn of the handshake, as far as it goes without waiting: the stream below is moved both
    /// ways between the session's steps. Done once the session is and its last flight has reached
    /// the stream below, which the peer waits for; otherwise what the turn waits for. A turn after
    /// the session is done only moves what is left of that flight
    /// (`vendor/mbedtls/library/ssl_tls.c` @ `while (ssl->state != MBEDTLS_SSL_HANDSHAKE_OVER)`).
    fn open_turn(&self) -> Result<Step<()>, TlsStreamError<S::Error>> {
        loop {
            if !self.flush()? {
                return Ok(Step::Wait(Want::Write));
            }
            let step = self
                .state
                .call(|state| state.session.handshake(&state.wire))
                .map_err(TlsStreamError::Tls)?;
            match step {
                Step::Done(()) => {
                    return Ok(if self.flush()? {
                        Step::Done(())
                    } else {
                        Step::Wait(Want::Write)
                    });
                }
                // The out-ring is full: the next pass moves it on.
                Step::Wait(Want::Write) => {}
                Step::Wait(Want::Read) => {
                    if !self.fill()? {
                        return Ok(Step::Wait(Want::Read));
                    }
                }
            }
        }
    }

    /// Keep the peer the finished handshake names, and open: refused when it is not who the policy
    /// needs, the stream still not open.
    fn learn_peer(&mut self) -> Result<(), TlsError> {
        let pinned = self.pinned;
        self.peer_zid = self.state.call(|state| peer_of(&state.session, pinned))?;
        self.opening = Opening::Open;
        Ok(())
    }
}

impl<S: StreamSocket + 'static> StreamSocket for TlsStream<S> {
    type Error = TlsStreamError<S::Error>;

    /// The stream under the channel tells its own number; the channel's failure has none.
    fn lost_cause_of(error: &Self::Error) -> wz_session_core::link::LostCause {
        match error {
            TlsStreamError::Transport(below) => S::lost_cause_of(below),
            TlsStreamError::Tls(_) => wz_session_core::link::LostCause::OsError(0),
        }
    }

    // The channel takes what the stream below takes: over one that writes without waiting, a
    // record it has no room for waits in the out-ring and in the session, and the write answers
    // what reached the stream below before it.
    const WRITES_NOW: bool = S::WRITES_NOW;

    // The channel's ends are the connection's, under its own protocol.
    fn ends(&self) -> StreamEnds<'_> {
        self.socket.ends().speaking(LinkProto::Tls)
    }

    // A write's bytes are taken once the records they were sealed into have reached the stream
    // below, so the link keeps what it owes, and asks for room, as over a plain connection. The
    // session is held to seal a record, never while the stream below is written.
    fn write(&self, bytes: &[u8]) -> Result<usize, Self::Error> {
        let mut taken = 0;
        loop {
            if !self.flush()? {
                return Ok(taken);
            }
            let more = self
                .state
                .call(|state| state.seal(bytes, &mut taken))
                .map_err(TlsStreamError::Tls)?;
            if !more {
                return Ok(taken);
            }
        }
    }

    // Bytes the session opened and the link has not read, and ciphertext the stream delivered
    // that the session has not opened, lie in the channel where the socket's wait does not see
    // them: the socket is waited on only when there are none. A part of a record the session
    // keeps is not among them: it waits for the rest from the socket
    // (`vendor/mbedtls/library/ssl_msg.c` @ `int mbedtls_ssl_check_pending(`).
    fn wait_readable(&self, timeout_ms: c_int) {
        let held = self
            .state
            .with(|state| state.session.pending() || state.wire.in_held())
            .unwrap_or(false);
        if !held {
            self.socket.wait_readable(timeout_ms);
        }
    }

    // A write takes bytes only as far as their records reach the stream below, so that stream's
    // room is the channel's.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        self.socket.wait_writable(timeout_us)
    }

    // The same room, waited on from another thread: the stream's own wait, handed out.
    wz_runtime_coop::with_heap_link_seams! {
        fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self.socket.room_wait()
        }

    }

    /// A stream begun without waiting connects the stream under it, then runs one turn of its
    /// handshake for each ask: a turn that waits for the peer's records (or for room) answers
    /// `Ok(false)` and is taken up again at the next ask. The stream keeps no deadline of its
    /// own; whoever asks gives the dial up (the engine at its open deadline), and dropping the
    /// stream ends the connection.
    fn connected(&mut self) -> Result<bool, Self::Error> {
        if self.opening == Opening::Connecting {
            match self.socket.connected() {
                Ok(false) => return Ok(false),
                Ok(true) => self.opening = Opening::Handshaking,
                Err(e) => return Err(TlsStreamError::Transport(e)),
            }
        }
        if self.opening == Opening::Handshaking {
            if let Step::Wait(_) = self.open_turn()? {
                return Ok(false);
            }
            // Done, but the peer is not who the policy needs.
            if let Err(e) = self.learn_peer() {
                self.socket.shutdown();
                return Err(TlsStreamError::Tls(e));
            }
        }
        Ok(true)
    }

    // The session opens what the in-ring holds; when that is no whole record the stream below is
    // read into the ring, without waiting, and the session asked again.
    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Self::Error> {
        loop {
            let step = self
                .state
                .call(|state| state.session.read(&state.wire, buf))
                .map_err(TlsStreamError::Tls)?;
            if let Step::Done(n) = step {
                return Ok(Some(n));
            }
            if !self.fill()? {
                return Ok(None);
            }
        }
    }

    // The notice is sealed into the out-ring as any record is and leaves as far as the stream
    // below takes it now; it is not waited for, and a move the send half is making is left to it.
    // A record a write left half sent goes in the notice's place, and the end of the stream below
    // is what ends that write (`vendor/mbedtls/library/ssl_msg.c` @
    // `int mbedtls_ssl_send_alert_message(`).
    fn shutdown(&self) {
        let _ = self
            .state
            .with(|state| state.session.close_notify(&state.wire));
        let _ = self.flush();
        self.socket.shutdown();
    }

    fn peer_credential_zid(&self) -> Option<Zid> {
        // A pinned stream's key names the peer, so the session can report the peer's zid as
        // verified against it. A chain stream's peer is vouched for by an authority, and its zid
        // is whatever it states.
        self.peer_zid.filter(|_| self.pinned)
    }
}

/// How long a dial waits for the peer during the handshake: `waits` waits of `wait_ms` each, for
/// its records or for the room it makes by reading, after which the peer is taken as not
/// answering and the dial is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandshakeBudget {
    /// One wait on the stream, in milliseconds.
    pub wait_ms: c_int,
    /// How many waits the handshake may spend on the peer.
    pub waits: u32,
}

impl HandshakeBudget {
    /// Ten seconds in waits of 100 ms: zenoh's own link open timeout, and well past a software
    /// P-256 handshake on the kit (about 1.5 s per role, Round 3495).
    pub const DEFAULT: Self = Self {
        wait_ms: 100,
        waits: 100,
    };
}

/// What a chain-verified channel presents and verifies against. A pico `tls/` link is made of
/// exactly these (`Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_*`, `ENABLE_MTLS`, `VERIFY_NAME_ON_CONNECT`,
/// the certificate and key of the end).
#[derive(Clone, Copy)]
pub struct ChainTrust {
    /// The certificate chain and key this end presents: always by a listener, by a dialer only
    /// under mutual TLS.
    pub identity: Option<&'static Identity>,
    /// The roots the peer's chain verifies against: always by a dialer, by a listener only under
    /// mutual TLS.
    pub roots: Option<&'static Trust>,
    /// Mutual TLS: the dialer presents `identity` and the listener requires the dialer's chain to
    /// verify against `roots`.
    pub mutual: bool,
    /// Whether a dialer checks the server's name: the host name the endpoint dialled writes
    /// (`StreamDial::dial_for`), which the certificate must cover, or, for an endpoint that
    /// writes an address, that address as an IP address (a SAN), as zenoh does for a locator that
    /// is an address; pico checks it unless its key turns it off.
    pub verify_name: bool,
}

/// How a dial or a listener answers "who is the peer".
#[derive(Clone, Copy)]
enum Policy {
    Pinned(&'static Identity),
    Chain(ChainTrust),
}

/// The name a dial checks the server's certificate against, and sends: the host name its
/// endpoint writes, which is the server's at every address the name resolved to, as zenoh-pico
/// sets it (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `mbedret = mbedtls_ssl_set_hostname(&sock->_tls_ctx->_ssl, hostname);`); or the address it
/// connects to, for an endpoint that writes an address.
#[derive(Clone, Copy)]
enum ServerName<'a> {
    Host(&'a str),
    Address(IpAddr),
}

impl<'a> ServerName<'a> {
    /// The name of a dial of `to` as an address of `peer`.
    fn of(to: SocketAddr, peer: DialPeer<'a>) -> Self {
        peer.host_name()
            .map_or(ServerName::Address(to.ip()), ServerName::Host)
    }
}

impl Policy {
    /// A session of `role`, for a dial of the server `name` when it is the client.
    fn open(
        &self,
        role: Role,
        name: Option<ServerName<'_>>,
    ) -> Result<Session<'static, Wire>, TlsError> {
        match *self {
            Policy::Pinned(identity) => Session::open(role, identity),
            Policy::Chain(chain) => {
                // A mutual policy missing a half is a configuration error, not a plain TLS end:
                // silently dropping the client certificate would be a quiet downgrade.
                if chain.mutual && (chain.identity.is_none() || chain.roots.is_none()) {
                    return Err(TlsError::NoTrust);
                }
                match role {
                    Role::Client => {
                        let own = chain.identity.filter(|_| chain.mutual);
                        // A name that cannot be written is a dial refused, never one that checks
                        // no name: that would be a quiet downgrade.
                        let name = match name.filter(|_| chain.verify_name) {
                            Some(name) => Some(NameText::of(name).ok_or(TlsError::NoTrust)?),
                            None => None,
                        };
                        Session::open_chain(
                            role,
                            own,
                            chain.roots,
                            name.as_ref().map(NameText::as_c_str),
                        )
                    }
                    Role::Server => Session::open_chain(
                        role,
                        chain.identity,
                        chain.roots.filter(|_| chain.mutual),
                        None,
                    ),
                }
            }
        }
    }

    fn pinned(&self) -> bool {
        matches!(self, Policy::Pinned(_))
    }
}

/// A server's name as the text mbedtls is handed, in a buffer of its own (nothing here
/// allocates): a host name as its endpoint wrote it, matched against the certificate's DNS names;
/// or an address, dotted decimal for IPv4 and RFC 5952 for IPv6, which mbedtls reads back into the
/// address it compares with an IP SAN's bytes. The scope of a link-local end is not part of the
/// name a certificate can carry, so it is not written.
struct NameText {
    text: [u8; NAME_TEXT_BYTES],
    len: usize,
}

/// The longest name and its NUL: a host name the dial reads is at most `HOST_NAME_MAX` bytes,
/// longer than the longest address text (an IPv6 address with an IPv4 tail,
/// `ffff:ffff:ffff:ffff:ffff:ffff:255.255.255.255`, 45 bytes).
const NAME_TEXT_BYTES: usize = HOST_NAME_MAX + 1;

impl NameText {
    /// The text of `name`; `None` for a host name the buffer does not hold with its NUL, or one
    /// with a NUL of its own, which mbedtls would read shorter.
    fn of(name: ServerName<'_>) -> Option<Self> {
        let mut text = Self {
            text: [0; NAME_TEXT_BYTES],
            len: 0,
        };
        match name {
            ServerName::Host(host) if host.as_bytes().contains(&0) => return None,
            ServerName::Host(host) => text.write_str(host).ok()?,
            // The longest address text is shorter than the buffer.
            ServerName::Address(addr) => write!(text, "{addr}").ok()?,
        }
        Some(text)
    }

    fn as_c_str(&self) -> &CStr {
        CStr::from_bytes_with_nul(&self.text[..=self.len]).unwrap_or(c"")
    }
}

impl core::fmt::Write for NameText {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.len + s.len();
        if end >= self.text.len() {
            return Err(core::fmt::Error);
        }
        self.text[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// How a listener times one inbound handshake: the time now, on the clock the deadline is kept
/// on, and how long a handshake may take on that clock. The accept never blocks on the network
/// (the node's loop is what waits), so a handshake that is waiting for its peer is looked at
/// again on the next accept and ends by this deadline, not by a count of waits.
///
/// The clock is the one the listener's sessions run on, so that a program that moves its
/// session's time itself (paused, or faster than the wall) moves this deadline with it:
/// [`AcceptBudget`] reads a clock an image supplies as a function, [`ClockedAccept`] reads the
/// clock source a session of the cooperative runtime is driven by.
pub trait AcceptTimer: Clone {
    /// The time now, in milliseconds of a monotonic clock.
    fn now_ms(&self) -> u64;

    /// The time one inbound handshake may take, in milliseconds of that clock.
    fn timeout_ms(&self) -> u64;
}

/// How long a listener lets one inbound handshake take before it drops the connection, on a
/// clock the deploy supplies as a function: an image whose sessions run on the platform's own
/// monotonic clock.
#[derive(Clone, Copy)]
pub struct AcceptBudget {
    /// A monotonic clock, in milliseconds.
    pub clock: fn() -> u64,
    /// The time one inbound handshake may take, in milliseconds.
    pub timeout_ms: u64,
}

impl AcceptTimer for AcceptBudget {
    fn now_ms(&self) -> u64 {
        (self.clock)()
    }

    fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }
}

/// How long a listener lets one inbound handshake take, on the clock source its sessions are
/// driven by: the same clock their lease, keepalive and handshake deadlines read, whether the
/// host's or one a program moves.
#[derive(Clone, Copy)]
pub struct ClockedAccept<C> {
    /// The sessions' clock source.
    pub clock: C,
    /// The time one inbound handshake may take, in milliseconds of that clock.
    pub timeout_ms: u64,
}

impl<C: ClockSource + Clone> AcceptTimer for ClockedAccept<C> {
    fn now_ms(&self) -> u64 {
        self.clock.now_us() / 1_000
    }

    fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }
}

/// The dial of a secure channel: the stream `D` connects, then a TLS 1.3 handshake under the
/// policy the dial was made with. The link sees the stream only once the peer is known by it.
/// The same value listens (`StreamDial::listen`, which a build without `alloc` or with
/// `session-slot` does not have, and [`TlsDial::listener`]) once it has an [`AcceptTimer`]
/// (`A`), an [`AcceptBudget`] unless it was given another.
#[derive(Clone, Copy)]
pub struct TlsDial<D, A = AcceptBudget> {
    inner: D,
    policy: Policy,
    budget: HandshakeBudget,
    accept: Option<A>,
    rings: Rings,
}

/// The bytes of one cell of a table a dial takes its streams' rings from ([`TlsDial::with_rings`]):
/// the state a stream keeps with its rings, and two rings of the size the heap form gives it.
pub const RING_CELL_BYTES: usize = crate::wire::CELL_BYTES;

/// Where a dial, and the listener it makes, take the two rings of each stream from.
#[derive(Clone, Copy)]
enum Rings {
    /// The program's heap, [`RING_CELL_BYTES`] for each stream.
    #[cfg(feature = "alloc")]
    Heap,
    /// A cell of a table the image declares, for each stream.
    Lent(&'static (dyn ByteSource + Sync)),
    /// None was given, and the build has no heap to take them from.
    #[cfg(not(feature = "alloc"))]
    Unset,
}

/// Where a dial takes its rings from until it is given a table: the heap where the build has one.
#[cfg(feature = "alloc")]
const DEFAULT_RINGS: Rings = Rings::Heap;
#[cfg(not(feature = "alloc"))]
const DEFAULT_RINGS: Rings = Rings::Unset;

impl Rings {
    /// The rings of one stream. A dial with nowhere to take them from, or a table whose cells are
    /// too small to hold two, is [`LinkOpenError::Unsupported`]: the image's to change. A table
    /// with every cell lent is [`LinkOpenError::Exhausted`], worth a later try as a full table of
    /// buffers is.
    fn claim(self) -> Result<Wire, LinkOpenError> {
        let bytes = match self {
            #[cfg(feature = "alloc")]
            Self::Heap => RingBytes::heap(),
            Self::Lent(table) => RingBytes::lent(table).ok_or(LinkOpenError::Exhausted)?,
            #[cfg(not(feature = "alloc"))]
            Self::Unset => return Err(LinkOpenError::Unsupported),
        };
        Wire::over(bytes).ok_or(LinkOpenError::Unsupported)
    }

    /// Whether there is a place to take them from.
    #[cfg(feature = "alloc")]
    fn given(self) -> bool {
        true
    }

    /// Whether there is a place to take them from.
    #[cfg(not(feature = "alloc"))]
    fn given(self) -> bool {
        !matches!(self, Self::Unset)
    }
}

impl<D> TlsDial<D> {
    /// The pinned channel over the streams `inner` connects, presenting `identity`.
    pub const fn new(inner: D, identity: &'static Identity) -> Self {
        Self {
            inner,
            policy: Policy::Pinned(identity),
            budget: HandshakeBudget::DEFAULT,
            accept: None,
            rings: DEFAULT_RINGS,
        }
    }

    /// The chain-verified channel over the streams `inner` connects.
    pub const fn chain(inner: D, trust: ChainTrust) -> Self {
        Self {
            inner,
            policy: Policy::Chain(trust),
            budget: HandshakeBudget::DEFAULT,
            accept: None,
            rings: DEFAULT_RINGS,
        }
    }
}

impl<D, A> TlsDial<D, A> {
    /// The dial with another handshake budget.
    #[must_use]
    pub const fn with_budget(mut self, budget: HandshakeBudget) -> Self {
        self.budget = budget;
        self
    }

    /// The dial that can also listen, dropping an inbound handshake that outlasts `accept`.
    #[must_use]
    pub fn with_accept<B: AcceptTimer>(self, accept: B) -> TlsDial<D, B> {
        TlsDial {
            inner: self.inner,
            policy: self.policy,
            budget: self.budget,
            accept: Some(accept),
            rings: self.rings,
        }
    }

    /// The dial whose streams, and those of the listener it makes, each take their two rings (the
    /// ciphertext a session seals into and opens from) from a cell of `table`, half of it each,
    /// and give the cell back when they end; the cell also keeps where the rings and the stream's
    /// write stand. Held in the stream, all of it would be part of every move of a link on its way
    /// into its session's slot, each move a copy on the stack. A build without a heap has no other
    /// place for them, and refuses every stream until it is given a table; the heap form takes them
    /// from the heap until then. A cell of [`RING_CELL_BYTES`] holds two rings of the heap form's
    /// size; a smaller one makes smaller rings, and one with no room past the state for two rings
    /// of a byte is [`LinkOpenError::Unsupported`]. The table needs a cell for each stream
    /// at once: every session over the channel, and the one handshake a listener runs. With
    /// `host-lock` a cell is claimed and given back under the library's lock, so a stream may end
    /// on another thread than the one that dialled it; the table is then the channel's, claimed
    /// by nothing outside it.
    #[must_use]
    pub fn with_rings(mut self, table: &'static (dyn ByteSource + Sync)) -> Self {
        self.rings = Rings::Lent(table);
        self
    }
}

impl<D, A: AcceptTimer> TlsDial<D, A> {
    /// The listener over the one `inner` a platform opened, under this dial's policy, its
    /// streams' rings taken where the dial's are. A dial with no [`AcceptTimer`] does not listen,
    /// nor one with nowhere to take rings from: [`LinkOpenError::Unsupported`].
    pub fn listener<L: StreamListen>(&self, inner: L) -> Result<TlsListener<L, A>, LinkOpenError>
    where
        L::Stream: 'static,
    {
        let accept = self.accept.clone().ok_or(LinkOpenError::Unsupported)?;
        if !self.rings.given() {
            return Err(LinkOpenError::Unsupported);
        }
        Ok(TlsListener {
            inner,
            policy: self.policy,
            rings: self.rings,
            accept,
            pending: RefCell::new(None),
            dropped: Cell::new(0),
            last_drop: Cell::new(None),
        })
    }
}

/// A channel failure as a stack's dial states it: an arena with no room is worth a later try as
/// a full table is; a policy that cannot make a session is permanent; anything else is the
/// other end not taking the link.
fn open_error(e: TlsError) -> LinkOpenError {
    match e {
        TlsError::OutOfMemory => LinkOpenError::Exhausted,
        TlsError::NoTrust => LinkOpenError::Unsupported,
        _ => LinkOpenError::Refused,
    }
}

/// The zid a finished handshake names the peer by, when the policy needs one: a `pinned` one
/// (`Policy::pinned`) always does.
fn peer_of(session: &Session<'static, Wire>, pinned: bool) -> Result<Option<Zid>, TlsError> {
    if pinned {
        // A pinned peer is known by its key: a handshake that gave none is no handshake.
        session.peer_zid().map(Some)
    } else {
        // A chain peer was verified by its chain; the key is only named when it presented one.
        Ok(session.peer_zid().ok())
    }
}

impl<D: StreamDial, A: AcceptTimer + 'static> StreamDial for TlsDial<D, A>
where
    D::Stream: 'static,
{
    type Stream = TlsStream<D::Stream>;

    // The channel connects over the dial it wraps, so it reaches the families that dial does.
    const IPV6: bool = D::IPV6;

    fn dial(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.dial_for(to, DialPeer::NONE)
    }

    /// The server is named by the host name `peer` writes, at whichever of its addresses `to`
    /// is, or else by `to`'s address.
    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        // The rings and the policy first: a dial with no room for a stream, or a policy that
        // cannot make a session, never connects.
        let wire = self.rings.claim()?;
        let session = self
            .policy
            .open(Role::Client, Some(ServerName::of(to, peer)))
            .map_err(open_error)?;
        let mut stream = TlsStream::over(
            self.inner.dial(to)?,
            session,
            wire,
            &self.policy,
            Opening::Handshaking,
        );
        let wait_us = u64::try_from(self.budget.wait_ms)
            .unwrap_or(0)
            .saturating_mul(1_000);
        let mut idle = 0;
        loop {
            match stream.open_turn().map_err(|e| open_error(tls_error(e)))? {
                Step::Done(()) => break,
                Step::Wait(want) => {
                    if idle == self.budget.waits {
                        stream.socket.shutdown();
                        return Err(LinkOpenError::Refused);
                    }
                    idle += 1;
                    match want {
                        Want::Read => stream.socket.wait_readable(self.budget.wait_ms),
                        Want::Write => {
                            stream.socket.wait_writable(wait_us);
                        }
                    }
                }
            }
        }
        match stream.learn_peer() {
            Ok(()) => Ok(stream),
            Err(e) => {
                stream.socket.shutdown();
                Err(open_error(e))
            }
        }
    }

    /// The session is made under the policy and the connection under it begun without waiting
    /// (the wrapped dial's `dial_started`); the stream is returned at once and completes its
    /// handshake as it is asked ([`StreamSocket::connected`]). The [`HandshakeBudget`] bounds
    /// the waiting [`Self::dial`] only: a begun dial is given up by whoever asks it.
    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.dial_started_for(to, DialPeer::NONE)
    }

    /// [`Self::dial_started`], naming the server as [`Self::dial_for`] does.
    fn dial_started_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<Self::Stream, LinkOpenError> {
        let wire = self.rings.claim()?;
        let session = self
            .policy
            .open(Role::Client, Some(ServerName::of(to, peer)))
            .map_err(open_error)?;
        Ok(TlsStream::over(
            self.inner.dial_started(to)?,
            session,
            wire,
            &self.policy,
            Opening::Connecting,
        ))
    }

    // The trait declares the method where the runtime has its heap link layer
    // (`with_heap_link_seams!`), and this crate's own form of it is the typed `listen_counted`.
    wz_runtime_coop::with_heap_link_seams! {
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        fn listen(
            &self,
            at: SocketAddr,
        ) -> Result<alloc::boxed::Box<dyn StreamListen<Stream = Self::Stream>>, LinkOpenError> {
            Ok(alloc::boxed::Box::new(self.listen_counted(at)?))
        }
    }
}

/// The listener [`TlsDial::listen_counted`] hands out: a secure listener over the dial's own
/// listener, kept boxed as the trait's `listen` keeps it, and typed so its counts can be read.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type CountedTlsListener<S, A> = TlsListener<alloc::boxed::Box<dyn StreamListen<Stream = S>>, A>;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<D: StreamDial, A: AcceptTimer + 'static> TlsDial<D, A>
where
    D::Stream: 'static,
{
    /// [`StreamDial::listen`] with the listener left typed, so its [`TlsListener::dropped`] and
    /// [`TlsListener::last_drop`] can be read by the program that holds it (the boxed form of
    /// `listen` hides them).
    pub fn listen_counted(
        &self,
        at: SocketAddr,
    ) -> Result<CountedTlsListener<D::Stream, A>, LinkOpenError> {
        // Checked before the port is bound, so a dial that cannot accept does not take the port.
        if self.accept.is_none() {
            return Err(LinkOpenError::Unsupported);
        }
        let inner = self.inner.listen(at)?;
        self.listener(inner)
    }
}

/// An inbound connection whose handshake is not done.
struct Pending<S: StreamSocket + 'static> {
    stream: TlsStream<S>,
    /// The listener's clock when the connection was taken.
    since_ms: u64,
}

/// The listening end of a secure channel over the listener `L`: a connection `L` takes is not
/// handed on until its handshake is done, so the link above sees only streams whose peer the
/// policy accepted.
///
/// One handshake runs at a time, and each [`StreamListen::accept`] advances it without blocking
/// on the network: a connection arriving behind it waits in `L`'s own queue, the arena holds one
/// inbound session and not a table of them, and a peer that stalls is dropped by the
/// [`AcceptTimer`]. A handshake that fails (a peer that is not trusted, a plain TCP client, a
/// reset) is dropped and is not the listener's failure, but it is counted: [`Self::dropped`] and
/// [`Self::last_drop`] are how a program sees that the arena or the key store had no room for a
/// handshake, which the caller of `accept` otherwise sees only as nothing to accept.
pub struct TlsListener<L: StreamListen, A = AcceptBudget>
where
    L::Stream: 'static,
{
    inner: L,
    policy: Policy,
    rings: Rings,
    accept: A,
    pending: RefCell<Option<Pending<L::Stream>>>,
    dropped: Cell<u32>,
    last_drop: Cell<Option<TlsError>>,
}

impl<L: StreamListen, A> TlsListener<L, A>
where
    L::Stream: 'static,
{
    /// End the inbound connection and look for the next.
    fn drop_pending(&self, pending: Pending<L::Stream>, why: Option<TlsError>) {
        pending.stream.socket.shutdown();
        self.dropped.set(self.dropped.get().saturating_add(1));
        self.last_drop.set(why);
    }

    /// How many inbound connections this listener took and ended without a stream: a handshake
    /// that failed, a peer the policy did not accept, a peer that stalled past the
    /// [`AcceptTimer`]. Saturates at `u32::MAX`.
    pub fn dropped(&self) -> u32 {
        self.dropped.get()
    }

    /// The channel's error for the latest drop, `None` when that drop had none (a stall past the
    /// budget) or when there has been none. An arena or a key store with no room, or a ring table
    /// with no cell free ([`TlsDial::with_rings`]), is [`TlsError::OutOfMemory`] (the arena and
    /// the store measured, `tests/arena_exhaustion.rs` and `tests/key_store_exhaustion.rs`). Mbed
    /// TLS itself reports a full key store as its generic handshake failure, so the channel asks
    /// the store when a handshake fails that way.
    pub fn last_drop(&self) -> Option<TlsError> {
        self.last_drop.get()
    }
}

impl<L: StreamListen, A: AcceptTimer> StreamListen for TlsListener<L, A>
where
    L::Stream: 'static,
{
    type Stream = TlsStream<L::Stream>;

    fn local(&self) -> SocketAddr {
        self.inner.local()
    }

    fn accept(&self) -> Result<Option<Self::Stream>, LinkOpenError> {
        let mut slot = self
            .pending
            .try_borrow_mut()
            .map_err(|_| LinkOpenError::Unsupported)?;
        if slot.is_none() {
            let Some(socket) = self.inner.accept()? else {
                return Ok(None);
            };
            let wire = match self.rings.claim() {
                Ok(wire) => wire,
                Err(e) => {
                    // No room for the stream: taken off the port and not served, as a node with
                    // no buffer for a link closes it, and counted as a drop. A table with every
                    // cell lent is the channel's memory running out, as a full arena is.
                    socket.shutdown();
                    self.dropped.set(self.dropped.get().saturating_add(1));
                    self.last_drop
                        .set((e == LinkOpenError::Exhausted).then_some(TlsError::OutOfMemory));
                    return Err(e);
                }
            };
            match self.policy.open(Role::Server, None) {
                Ok(session) => {
                    *slot = Some(Pending {
                        stream: TlsStream::over(
                            socket,
                            session,
                            wire,
                            &self.policy,
                            Opening::Handshaking,
                        ),
                        since_ms: self.accept.now_ms(),
                    });
                }
                Err(e) => {
                    // Taken off the port and not served: the peer sees the close. The caller is
                    // told by the error, and the drop is counted as any other is.
                    socket.shutdown();
                    self.dropped.set(self.dropped.get().saturating_add(1));
                    self.last_drop.set(Some(e));
                    return Err(open_error(e));
                }
            }
        }
        let Some(mut pending) = slot.take() else {
            return Ok(None);
        };
        match pending.stream.open_turn() {
            Ok(Step::Done(())) => match pending.stream.learn_peer() {
                Ok(()) => Ok(Some(pending.stream)),
                // Done, but the peer is not who the policy needs.
                Err(e) => {
                    self.drop_pending(pending, Some(e));
                    Ok(None)
                }
            },
            // Waiting for the peer's records, or for the room it makes by reading.
            Ok(Step::Wait(_)) => {
                let waited = self.accept.now_ms().saturating_sub(pending.since_ms);
                if waited > self.accept.timeout_ms() {
                    self.drop_pending(pending, None);
                } else {
                    *slot = Some(pending);
                }
                Ok(None)
            }
            Err(e) => {
                self.drop_pending(pending, Some(tls_error(e)));
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::{Ipv4Addr, Ipv6Addr};

    /// The name a dial checks a certificate's IP SAN against is the address's own text on either
    /// family, NUL terminated, and the longest of each fits the buffer whole.
    #[test]
    fn the_name_a_dial_checks_is_the_address_text_on_either_family() {
        for (ip, text) in [
            (IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), "10.0.0.1"),
            (IpAddr::V4(Ipv4Addr::BROADCAST), "255.255.255.255"),
            (IpAddr::V6(Ipv6Addr::LOCALHOST), "::1"),
            (
                IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
                "2001:db8::1",
            ),
            (
                IpAddr::V6(Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0xffff, 0xffff)),
                "::ffff:255.255.255.255",
            ),
            (
                IpAddr::V6(Ipv6Addr::new(
                    0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
                )),
                "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            ),
        ] {
            let name = NameText::of(ServerName::Address(ip)).expect("an address fits");
            assert_eq!(name.as_c_str().to_str(), Ok(text), "{ip}");
        }
    }

    /// A dial names its server by the host name its endpoint writes, at every address the name
    /// resolved to, and by the address it connects to when the endpoint writes an address or no
    /// endpoint is given.
    #[test]
    fn a_dial_names_its_server_by_its_endpoints_host_name_else_its_address() {
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        let text = |name: ServerName<'_>| {
            let name = NameText::of(name).expect("the name fits");
            std::string::String::from(name.as_c_str().to_str().expect("utf-8"))
        };
        for (peer, named) in [
            (DialPeer::of("tls/router.example:7447"), "router.example"),
            (DialPeer::of("tls/127.0.0.1:7447"), "127.0.0.1"),
            (DialPeer::of("tls/[::1]:7447"), "127.0.0.1"),
            (DialPeer::NONE, "127.0.0.1"),
        ] {
            assert_eq!(text(ServerName::of(to, peer)), named, "{peer:?}");
        }
    }

    /// The longest host name a dial reads fits with its NUL; a name past it, or one with a NUL
    /// mbedtls would read shorter, has no text, and the session refuses to open rather than check
    /// no name.
    #[test]
    fn a_host_name_that_cannot_be_handed_on_whole_has_no_text() {
        let longest = "a".repeat(HOST_NAME_MAX);
        let name = NameText::of(ServerName::Host(&longest)).expect("the longest name fits");
        assert_eq!(name.as_c_str().to_bytes().len(), HOST_NAME_MAX);
        let past = "a".repeat(HOST_NAME_MAX + 1);
        assert!(NameText::of(ServerName::Host(&past)).is_none());
        assert!(NameText::of(ServerName::Host("router\0.example")).is_none());
    }

    /// A clock source that stands at the microsecond it was made with.
    #[derive(Clone, Copy)]
    struct At(u64);

    impl ClockSource for At {
        fn now_us(&self) -> u64 {
            self.0
        }
    }

    /// A listener's deadline reads the clock its timer was given: an image's function as it
    /// answers, and a session's clock source in whole milliseconds of its microseconds, so a
    /// handshake is timed on the clock the session runs on and on no other.
    #[test]
    fn an_accept_timer_reads_the_clock_it_was_given() {
        fn seven() -> u64 {
            7
        }
        let budget = AcceptBudget {
            clock: seven,
            timeout_ms: 30,
        };
        assert_eq!(budget.now_ms(), 7);
        assert_eq!(AcceptTimer::timeout_ms(&budget), 30);

        let clocked = ClockedAccept {
            clock: At(2_500_999),
            timeout_ms: 40,
        };
        assert_eq!(
            clocked.now_ms(),
            2_500,
            "microseconds read as whole milliseconds"
        );
        assert_eq!(AcceptTimer::timeout_ms(&clocked), 40);
        let later = ClockedAccept {
            clock: At(2_541_000),
            ..clocked
        };
        assert_eq!(
            later.now_ms() - clocked.now_ms(),
            41,
            "the time waited is the session clock's"
        );
    }

    /// A dial's streams take their rings from a cell each of the table it was given: a table with
    /// every cell lent is a later try, a cell given back with a stream's rings is lent again, and
    /// a cell too small for two rings is the image's to change. Turned red by a full table read as
    /// permanent, by rings that keep their cell past the stream, or by a ring of no bytes.
    #[test]
    fn a_dial_takes_each_streams_rings_from_a_cell_of_its_table() {
        use wz_session_core::byte_cells::ByteCells;
        let table: &'static ByteCells<RING_CELL_BYTES, 1> =
            std::boxed::Box::leak(std::boxed::Box::new(ByteCells::new()));
        let rings = Rings::Lent(table);
        assert!(rings.given(), "a table is a place to take rings from");
        let first = rings.claim().expect("the cell is free");
        assert_eq!(
            rings.claim().err(),
            Some(LinkOpenError::Exhausted),
            "every cell is lent"
        );
        drop(first);
        assert!(
            rings.claim().is_ok(),
            "the cell went back with the stream's rings"
        );
        let tiny: &'static ByteCells<1, 1> =
            std::boxed::Box::leak(std::boxed::Box::new(ByteCells::new()));
        assert_eq!(
            Rings::Lent(tiny).claim().err(),
            Some(LinkOpenError::Unsupported),
            "a cell of one byte holds no two rings"
        );
        assert_eq!(tiny.in_use(), 0, "the refused cell went back");
    }

    /// The heap form's dial, given no table, gives each stream rings of its own from the heap.
    /// Turned red by a default that refuses the heap form's streams.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_dial_given_no_table_takes_its_rings_from_the_heap() {
        assert!(DEFAULT_RINGS.given());
        let (first, second) = (DEFAULT_RINGS.claim(), DEFAULT_RINGS.claim());
        assert!(
            first.is_ok() && second.is_ok(),
            "the heap gives each stream its own"
        );
    }
}

/// The stream in the place a link holds its socket in.
#[cfg(test)]
mod place {
    use super::*;
    use core::net::Ipv4Addr;
    use wz_runtime_coop::erased_socket::{ErasedSocket, OneOf};

    /// The widest stream socket a platform makes, by its parts: its handle, the two ends of its
    /// connection and two words of what its waits keep, as the Windows host's TCP socket is (its
    /// `SOCKET`, its two ends and its event).
    pub(super) struct WidestPlatformStream(pub(super) (usize, [SocketAddr; 2], [usize; 2]));

    impl StreamSocket for WidestPlatformStream {
        type Error = ();

        fn ends(&self) -> StreamEnds<'_> {
            let (_, [local, peer], _) = self.0;
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local,
                peer,
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
            Ok(bytes.len())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn try_read(&self, _buf: &mut [u8]) -> Result<Option<usize>, ()> {
            Ok(None)
        }

        fn shutdown(&self) {}
    }

    /// The place a composer states for a host's `tls/` links holds the channel over the widest
    /// stream a platform makes, and over this host's own TCP socket, when it names the channel
    /// beside the stream, and a place stated for the plain stream alone does not: the channel
    /// keeps its state beside the stream below, so its links' place is the composer's to name
    /// (`IpSockets` in `wz_runtime_coop::ip_stack`), and a place that leaves it out is refused
    /// where the link holds it. Turned red by a channel no longer than the stream below it, or by
    /// a place (`OneOf`) shorter than the longer of the two.
    #[test]
    fn a_place_holds_the_channel_when_its_composer_names_it_beside_the_stream() {
        #[cfg(unix)]
        type HostStream = wz_runtime_posix::stream::PosixTcpSocket;
        #[cfg(windows)]
        type HostStream = wz_runtime_posix::windows::stream::WindowsTcpSocket;
        let end = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        let stand_in = WidestPlatformStream((0, [end, end], [0, 0]));
        assert!(
            matches!(stand_in.ends(), StreamEnds::Ip { peer, .. } if peer == end),
            "the stand-in is a stream of two ends"
        );
        type Widest = TlsStream<WidestPlatformStream>;
        type Host = TlsStream<HostStream>;
        std::eprintln!(
            "socket place: host stream {} bytes, its channel {} bytes; widest stream {} bytes, \
             its channel {} bytes",
            core::mem::size_of::<HostStream>(),
            core::mem::size_of::<Host>(),
            core::mem::size_of::<WidestPlatformStream>(),
            core::mem::size_of::<Widest>(),
        );
        assert!(ErasedSocket::<OneOf<WidestPlatformStream, Widest>>::fits::<
            Widest,
        >());
        assert!(ErasedSocket::<OneOf<HostStream, Host>>::fits::<Host>());
        assert!(
            !ErasedSocket::<WidestPlatformStream>::fits::<Widest>(),
            "the channel keeps state beside the widest stream"
        );
        assert!(
            !ErasedSocket::<HostStream>::fits::<Host>(),
            "the channel keeps state beside this host's stream"
        );
    }
}

/// The channel between threads, in a build with the library's lock.
#[cfg(all(test, feature = "host-lock"))]
mod threads {
    use super::*;
    use std::boxed::Box;
    use wz_session_core::byte_cells::ByteCells;

    fn moves<T: Send>() {}

    fn crosses<T: Send + Sync>() {}

    /// With `host-lock` the channel's objects move to another thread and those its sessions
    /// borrow are shared, so a stream over a socket that crosses threads crosses them with its
    /// channel, as a link held with atomic flags asks of it. Turned red by the `Send` of
    /// `Session` (`channel.rs`) or of `RingBytes` (`wire.rs`) left out, or by the `Send` or the
    /// `Sync` of `Identity` or `Trust`.
    #[test]
    fn with_the_lock_a_stream_crosses_threads_with_its_channel() {
        moves::<Session<'static, Wire>>();
        moves::<Wire>();
        crosses::<Identity>();
        crosses::<Trust>();
        crosses::<TlsStream<super::place::WidestPlatformStream>>();
    }

    /// The cell a stream's rings were lent goes back to its table when the stream ends on
    /// another thread than the one that claimed it, and is lent again. Turned red by a drop that
    /// keeps the claim (`ManuallyDrop::drop` in the drop of `RingBytes`).
    #[test]
    fn rings_lent_on_one_thread_go_back_to_their_table_from_another() {
        let table: &'static ByteCells<RING_CELL_BYTES, 1> = Box::leak(Box::new(ByteCells::new()));
        let wire =
            Wire::over(RingBytes::lent(table).expect("the cell is free")).expect("two rings");
        assert_eq!(table.in_use(), 1, "the wire holds the cell");
        std::thread::spawn(move || drop(wire))
            .join()
            .expect("the thread that dropped the wire");
        assert_eq!(
            table.in_use(),
            0,
            "the cell went back from the other thread"
        );
        assert!(RingBytes::lent(table).is_some(), "and is lent again");
    }
}

/// The stream over in-memory connections, from one thread and from two at once as a link's read
/// task and a thread that sends on the link reach it: the session between them, and the stream
/// below reached only outside it.
#[cfg(all(test, feature = "vendored", feature = "host-lock"))]
mod over_memory {
    use super::*;
    use core::net::Ipv4Addr;
    use core::sync::atomic::AtomicUsize;
    use std::boxed::Box;
    use std::collections::VecDeque;
    use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};
    use std::vec::Vec;

    /// One direction of an in-memory connection, holding at most `room` bytes; every change wakes
    /// whoever waits on it.
    struct Pipe {
        bytes: Mutex<VecDeque<u8>>,
        changed: Condvar,
        room: AtomicUsize,
    }

    impl Pipe {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                bytes: Mutex::new(VecDeque::new()),
                changed: Condvar::new(),
                room: AtomicUsize::new(usize::MAX),
            })
        }
    }

    /// One end of an in-memory connection, as a stream that writes without waiting: a write takes
    /// what its pipe has room for, and the waits wait on the pipes. A read made while `hold` is
    /// armed tells the test it has begun and reads nothing until the test lets it go. Past
    /// `deadline` a write and a read fail, so that a test whose calls hold each other ends red
    /// rather than hanging: a guard against a hang, never a verdict.
    struct End {
        out: Arc<Pipe>,
        inn: Arc<Pipe>,
        hold: Mutex<Option<(SyncSender<()>, Receiver<()>)>>,
        deadline: Instant,
    }

    /// An [`End`] called past its deadline.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Stalled;

    impl End {
        /// The two ends of one connection, and its two pipes: to the server, to the client.
        fn pair(guard: Duration) -> (Self, Self, Arc<Pipe>, Arc<Pipe>) {
            let (to_server, to_client) = (Pipe::new(), Pipe::new());
            let deadline = Instant::now() + guard;
            let end = |out: &Arc<Pipe>, inn: &Arc<Pipe>| End {
                out: Arc::clone(out),
                inn: Arc::clone(inn),
                hold: Mutex::new(None),
                deadline,
            };
            (
                end(&to_server, &to_client),
                end(&to_client, &to_server),
                to_server,
                to_client,
            )
        }
    }

    impl StreamSocket for End {
        type Error = Stalled;

        const WRITES_NOW: bool = true;

        fn ends(&self) -> StreamEnds<'_> {
            let end = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: end,
                peer: end,
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Stalled> {
            if Instant::now() > self.deadline {
                return Err(Stalled);
            }
            let mut queued = self.out.bytes.lock().expect("the pipe");
            let room = self.out.room.load(Ordering::SeqCst);
            let n = room.saturating_sub(queued.len()).min(bytes.len());
            queued.extend(&bytes[..n]);
            self.out.changed.notify_all();
            Ok(n)
        }

        fn wait_readable(&self, timeout_ms: c_int) {
            let until =
                Instant::now() + Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0));
            let mut queued = self.inn.bytes.lock().expect("the pipe");
            while queued.is_empty() {
                let Some(left) = until.checked_duration_since(Instant::now()) else {
                    return;
                };
                queued = self
                    .inn
                    .changed
                    .wait_timeout(queued, left)
                    .expect("the pipe")
                    .0;
            }
        }

        fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
            let started = Instant::now();
            let until = started + Duration::from_micros(timeout_us);
            let mut queued = self.out.bytes.lock().expect("the pipe");
            let room = loop {
                if queued.len() < self.out.room.load(Ordering::SeqCst) {
                    break true;
                }
                let Some(left) = until.checked_duration_since(Instant::now()) else {
                    break false;
                };
                queued = self
                    .out
                    .changed
                    .wait_timeout(queued, left)
                    .expect("the pipe")
                    .0;
            };
            let waited = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            (room, waited)
        }

        fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Stalled> {
            let armed = self.hold.lock().expect("the hold").take();
            if let Some((begun, let_go)) = armed {
                begun.send(()).expect("the test waits for the read");
                let_go.recv().expect("the test lets the read go");
            }
            if Instant::now() > self.deadline {
                return Err(Stalled);
            }
            let mut queued = self.inn.bytes.lock().expect("the pipe");
            let n = buf.len().min(queued.len());
            if n == 0 {
                return Ok(None);
            }
            for (slot, byte) in buf.iter_mut().zip(queued.drain(..n)) {
                *slot = byte;
            }
            self.inn.changed.notify_all();
            Ok(Some(n))
        }

        fn shutdown(&self) {}
    }

    /// A stream lent to the test's threads.
    struct Lent<'a>(&'a TlsStream<End>);

    impl Lent<'_> {
        fn stream(&self) -> &TlsStream<End> {
            self.0
        }
    }

    // SAFETY: the threads reach the stream as a link's read and a send on it do, one reading and
    // one writing: the session and its rings through their lock (`SessionCell`), the out-ring's
    // mover through `flushing`, and the ends' pipes and hold through their own locks.
    unsafe impl Send for Lent<'_> {}
    // SAFETY: as `Send`.
    unsafe impl Sync for Lent<'_> {}

    fn identity(subject: &CStr) -> &'static Identity {
        Box::leak(Box::new(Identity::generate(subject).expect("an identity")))
    }

    /// The two ends' streams, pinned, their handshake carried by their own turns over the pipes.
    fn opened(client: End, server: End) -> (TlsStream<End>, TlsStream<End>) {
        let client_policy = Policy::Pinned(identity(c"CN=wz-client"));
        let server_policy = Policy::Pinned(identity(c"CN=wz-server"));
        let open = |end: End, role: Role, policy: &Policy| {
            let session = policy.open(role, None).expect("a session");
            TlsStream::over(
                end,
                session,
                crate::wire::test_wire(),
                policy,
                Opening::Handshaking,
            )
        };
        let mut client = open(client, Role::Client, &client_policy);
        let mut server = open(server, Role::Server, &server_policy);
        let (mut client_done, mut server_done) = (false, false);
        for _ in 0..1_000 {
            if !client_done {
                client_done = client.open_turn().expect("the client's turn") == Step::Done(());
            }
            if !server_done {
                server_done = server.open_turn().expect("the server's turn") == Step::Done(());
            }
            if client_done && server_done {
                break;
            }
        }
        assert!(client_done && server_done, "the handshake did not finish");
        client.learn_peer().expect("the server proved its key");
        server.learn_peer().expect("the client proved its key");
        (client, server)
    }

    /// `len` bytes read off `stream`, waiting for them as a link's receive does.
    fn read_exactly(
        stream: &TlsStream<End>,
        len: usize,
    ) -> Result<Vec<u8>, TlsStreamError<Stalled>> {
        let mut got = Vec::with_capacity(len);
        let mut buf = [0u8; 512];
        while got.len() < len {
            match stream.try_read(&mut buf)? {
                Some(0) => break,
                Some(n) => got.extend_from_slice(&buf[..n]),
                None => stream.wait_readable(10),
            }
        }
        Ok(got)
    }

    /// A write made while a read waits on its socket (the engine's read task reading the stream
    /// below while the program publishes on another thread) carries its bytes before that read
    /// returns: the read reaches the stream below outside the session and holds nothing the write
    /// needs. The read is held in its socket until the write has finished or the guard has passed.
    /// Turned red by a read that reaches the stream below inside the session (a transport that is
    /// the stream below itself), where the write waits for the read to be let go.
    #[test]
    fn a_write_beside_a_read_waiting_on_its_socket_finishes_before_the_read_returns() {
        const SENT: &[u8] = b"a publish beside the read";
        let _library = crate::tests::library();
        let (client_end, server_end, ..) = End::pair(Duration::from_secs(60));
        let (client, server) = opened(client_end, server_end);
        let (begun_tx, begun) = sync_channel(1);
        let (let_go, let_go_rx) = sync_channel(1);
        *client.socket.hold.lock().expect("the hold") = Some((begun_tx, let_go_rx));
        let lent = Lent(&client);
        let (beside, read, written) = std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut buf = [0u8; 64];
                lent.stream().try_read(&mut buf)
            });
            begun.recv().expect("the read reaches its socket");
            let writer = scope.spawn(|| lent.stream().write(SENT));
            // A guard against a hang, never a verdict: the write finishes at once.
            let stalled = Instant::now() + Duration::from_secs(20);
            while !writer.is_finished() && Instant::now() < stalled {
                std::thread::sleep(Duration::from_millis(1));
            }
            let beside = writer.is_finished();
            let_go.send(()).expect("the read is let go");
            (
                beside,
                reader.join().expect("the read's thread"),
                writer.join().expect("the write's thread"),
            )
        });
        assert!(
            beside,
            "the write finished while the read waited on its socket"
        );
        assert_eq!(written, Ok(SENT.len()), "the write carried every byte");
        assert_eq!(
            read,
            Ok(None),
            "the read ends as alone: the peer sent nothing"
        );
        let got = read_exactly(&server, SENT.len()).expect("the peer reads");
        assert_eq!(got, SENT, "the peer reads what the write carried");
    }

    /// Two ends that fill each other's stream at once, each from a thread that writes and a
    /// thread that reads (each end's publisher beside its read task), over pipes of 64 bytes and
    /// rings of seven: both writes finish and each end reads every byte the other wrote, in order.
    /// A write waits for room outside the session, so the read beside it opens what came
    /// meanwhile and makes the other end's room. Turned red by a write that holds the session
    /// while it waits for room on the stream below (a transport that writes the stream below
    /// inside the session): each end's read then waits for its own write, which waits for the
    /// other end's read, and the guard ends both writes failed.
    #[test]
    fn two_ends_that_fill_each_others_stream_at_once_both_finish() {
        const BYTES: usize = 64 << 10;
        const ROOM: usize = 64;
        let _library = crate::tests::library();
        let (client_end, server_end, to_server, to_client) = End::pair(Duration::from_secs(60));
        let (client, server) = opened(client_end, server_end);
        for pipe in [&to_server, &to_client] {
            pipe.room.store(ROOM, Ordering::SeqCst);
        }
        let for_server: Vec<u8> = (0..BYTES).map(|i| (i % 251) as u8).collect();
        let for_client: Vec<u8> = (0..BYTES).map(|i| (i * 7 % 253) as u8).collect();
        let (client_lent, server_lent) = (Lent(&client), Lent(&server));
        let (client_wrote, server_wrote, at_client, at_server) = std::thread::scope(|scope| {
            let client_writes = scope.spawn(|| client_lent.stream().write_all(&for_server));
            let server_writes = scope.spawn(|| server_lent.stream().write_all(&for_client));
            let client_reads = scope.spawn(|| read_exactly(client_lent.stream(), BYTES));
            let server_reads = scope.spawn(|| read_exactly(server_lent.stream(), BYTES));
            (
                client_writes.join().expect("the client's writer"),
                server_writes.join().expect("the server's writer"),
                client_reads.join().expect("the client's reader"),
                server_reads.join().expect("the server's reader"),
            )
        });
        assert_eq!(client_wrote, Ok(()), "the client's write finished");
        assert_eq!(server_wrote, Ok(()), "the server's write finished");
        let at_server = at_server.expect("the server's read");
        let at_client = at_client.expect("the client's read");
        assert!(
            at_server == for_server,
            "the server read {} of {BYTES} bytes, or not in order",
            at_server.len()
        );
        assert!(
            at_client == for_client,
            "the client read {} of {BYTES} bytes, or not in order",
            at_client.len()
        );
    }

    /// A write the stream below had no room for answers that it took nothing, the session keeping
    /// the record it began; a write handed fewer bytes than that record's is refused, and the next
    /// handed the same bytes and more finishes the record and goes on, so the peer reads each byte
    /// once. CONTROL: with room the stream takes a write whole. Turned red by a write made again
    /// with the bytes it is handed rather than the length the session began (`Wire::again`:
    /// the repeat counted as written, the bytes behind the record lost), or by a write that counts
    /// a record before it reached the stream below.
    #[test]
    fn a_write_the_stream_had_no_room_for_is_finished_by_the_next_with_the_same_bytes() {
        let _library = crate::tests::library();
        let (client_end, server_end, to_server, _) = End::pair(Duration::from_secs(60));
        let (client, server) = opened(client_end, server_end);
        assert_eq!(
            client.write(b"control"),
            Ok(7),
            "CONTROL: a stream with room takes it whole"
        );
        assert_eq!(
            read_exactly(&server, 7).expect("the peer reads"),
            b"control"
        );

        to_server.room.store(0, Ordering::SeqCst);
        let first: Vec<u8> = (0..100u8).collect();
        assert_eq!(
            client.write(&first),
            Ok(0),
            "no room: nothing reached the stream below"
        );
        to_server.room.store(usize::MAX, Ordering::SeqCst);
        assert_eq!(
            client.write(&first[..50]),
            Err(TlsStreamError::Tls(TlsError::State)),
            "fewer bytes than the record the session began"
        );
        let mut longer = first;
        longer.extend_from_slice(b"and what follows it");
        assert_eq!(
            client.write(&longer),
            Ok(longer.len()),
            "the record finished, and what follows it written"
        );
        let got = read_exactly(&server, longer.len()).expect("the peer reads");
        assert_eq!(got, longer, "the peer reads each byte once, in order");
    }

    /// A dial that counts each connection it is asked for, and makes none.
    struct Counted(&'static AtomicUsize);

    impl StreamDial for Counted {
        type Stream = wz_runtime_coop::stream_link::NoStream;

        fn dial(&self, _to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(LinkOpenError::Refused)
        }
    }

    /// A listener that hands out the one end it holds, once.
    struct Handing(RefCell<Option<End>>);

    impl StreamListen for Handing {
        type Stream = End;

        fn local(&self) -> SocketAddr {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447)
        }

        fn accept(&self) -> Result<Option<End>, LinkOpenError> {
            Ok(self.0.borrow_mut().take())
        }
    }

    fn never() -> u64 {
        0
    }

    /// A table of one cell of two rings, for the one stream of a test.
    fn one_cell() -> &'static wz_session_core::byte_cells::ByteCells<RING_CELL_BYTES, 1> {
        Box::leak(Box::new(wz_session_core::byte_cells::ByteCells::new()))
    }

    /// A dial whose table has no cell free is refused as a later try before it makes a session or
    /// connects, waiting or begun; with the cell back the dial goes on to its policy, which here
    /// makes no session (a client chain policy with no roots), and its rings go back with the
    /// refusal. Turned red by a dial that connects before it has its rings, or that reads a full
    /// table as permanent.
    #[test]
    fn a_dial_with_no_ring_free_never_connects() {
        let _library = crate::tests::library();
        static DIALLED: AtomicUsize = AtomicUsize::new(0);
        let table = one_cell();
        let held = table.claim().expect("the cell is free");
        let dial = TlsDial::chain(
            Counted(&DIALLED),
            ChainTrust {
                identity: None,
                roots: None,
                mutual: false,
                verify_name: false,
            },
        )
        .with_rings(table);
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        assert_eq!(dial.dial(to).err(), Some(LinkOpenError::Exhausted));
        assert_eq!(dial.dial_started(to).err(), Some(LinkOpenError::Exhausted));
        assert_eq!(DIALLED.load(Ordering::SeqCst), 0, "nothing was connected");
        drop(held);
        assert_eq!(
            dial.dial(to).err(),
            Some(LinkOpenError::Unsupported),
            "the dial reached its policy"
        );
        assert_eq!(
            DIALLED.load(Ordering::SeqCst),
            0,
            "a policy that makes no session never connects"
        );
        assert_eq!(table.in_use(), 0, "the refused dial's rings went back");
    }

    /// A connection the listener has no ring for is taken off the port, not served, and counted
    /// as the channel's memory running out, the refusal a later try; with the cell back the next
    /// connection's handshake begins and holds it. Turned red by an accept that serves a
    /// connection with no rings, or one that does not count the drop.
    #[test]
    fn a_connection_with_no_ring_free_is_dropped_as_memory_running_out() {
        let _library = crate::tests::library();
        let table = one_cell();
        let held = table.claim().expect("the cell is free");
        let (first, _, _, _) = End::pair(Duration::from_secs(30));
        let listener = TlsDial::new(
            wz_runtime_coop::stream_link::NoDial,
            identity(c"CN=wz-server"),
        )
        .with_accept(AcceptBudget {
            clock: never,
            timeout_ms: 1_000,
        })
        .with_rings(table)
        .listener(Handing(RefCell::new(Some(first))))
        .expect("a listener");
        assert_eq!(listener.accept().err(), Some(LinkOpenError::Exhausted));
        assert_eq!(listener.dropped(), 1, "the drop is counted");
        assert_eq!(listener.last_drop(), Some(TlsError::OutOfMemory));
        drop(held);
        let (second, _, _, _) = End::pair(Duration::from_secs(30));
        *listener.inner.0.borrow_mut() = Some(second);
        assert!(
            listener.accept().expect("the handshake begins").is_none(),
            "the handshake waits for its peer"
        );
        assert_eq!(table.in_use(), 1, "the handshake holds the cell");
        assert_eq!(listener.dropped(), 1, "and nothing more was dropped");
    }
}
