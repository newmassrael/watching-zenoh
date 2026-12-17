// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The channel as a stream over a stream (`wz_runtime_coop::tls_stream`, which holds the stream,
//! the dial and the listener for every library): [`TlsStream`] is a [`StreamSocket`] over
//! another one, [`TlsDial`] the [`StreamDial`] that connects the stream under it and completes
//! the handshake before the link sees a byte, and [`TlsListener`] the [`StreamListen`] that takes
//! a connection and completes the handshake as the accepting end. What this module adds is the
//! channel those run over, an Mbed TLS session and its rings ([`MbedChannel`]), and the policy
//! that makes it ([`MbedPolicy`]).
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
//! - [`TlsDial::psk`], pre-shared key (feature `psk`): both ends prove one key (RFC 4279) over
//!   TLS 1.2 and present no certificate, so the stream offers no credential zid and the session
//!   takes the zid the peer states; the key was the proof.
//!
//! Mbed TLS seals records into a ring of ciphertext the channel holds and opens them from another
//! (`wire`), both in memory its dial took for it, so a call into the library returns want-write
//! on a full ring and want-read on an empty one and cannot wait. Each call of the channel moves
//! the rings through the stream below it is handed, without waiting, around those of the library.
//!
//! [`StreamSocket`]: wz_runtime_coop::stream_link::StreamSocket
//! [`StreamSocket::peer_credential_zid`]: wz_runtime_coop::stream_link::StreamSocket::peer_credential_zid

#[cfg(not(feature = "host-lock"))]
use core::cell::RefCell;
use core::ffi::CStr;
use core::net::SocketAddr;

use wz_runtime_coop::locator_text::HOST_NAME_MAX;
use wz_runtime_coop::stream_link::{DialPeer, StreamDial, StreamListen};
use wz_runtime_coop::tls_stream::{self as tls, ChannelError, ChannelPolicy, DialName, Refused};
pub use wz_runtime_coop::tls_stream::{AcceptBudget, AcceptTimer, ClockedAccept, HandshakeBudget};
use wz_runtime_coop::tls_stream::{Io, SealedChannel, Transport, Want};
use wz_session_core::byte_cells::ByteSource;
use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(feature = "psk")]
use crate::channel::Psk;
use crate::channel::{Identity, Role, ServerName, Session, Step, TlsError, Trust, Zid};
use crate::wire::{RingBytes, Wire, RING_BYTES};

/// Why a [`TlsStream`] call failed: the stream under the channel's, or the channel's.
pub type TlsStreamError<E> = tls::TlsStreamError<E, TlsError>;

/// A secure channel over the connected stream `S`, its handshake done: the bytes the link
/// writes leave as TLS records and the bytes it reads arrive from them, and the peer is the
/// holder of the key whose zid [`tls::TlsStream::peer_zid`] names.
///
/// With `host-lock` it moves to another thread and is shared between threads wherever `S` is, as
/// a link whose regions' flags are atomic asks of the socket it holds: its session and the rings
/// it seals into are `Send` there, and its lock shares them.
pub type TlsStream<S> = tls::TlsStream<S, MbedChannel>;

/// The listening end of a secure channel over the listener `L` (`tls::TlsListener`). An arena or
/// a key store with no room, or a ring table with no cell free ([`TlsDial::with_rings`]), is its
/// [`TlsError::OutOfMemory`] drop (the arena measured, `tests/arena_exhaustion.rs`; the keys take
/// their slots from the arena, `config/wz_tls_crypto_config.h`). Mbed TLS itself reports a key
/// store with no slot as its generic handshake failure, so the channel asks the store when a
/// handshake fails that way.
pub type TlsListener<L, A = AcceptBudget> = tls::TlsListener<L, MbedPolicy, A>;

impl ChannelError for TlsError {
    const TRANSPORT: Self = TlsError::Transport;
    const OUT_OF_MEMORY: Self = TlsError::OutOfMemory;
    // Mbed TLS's own code for a certificate it cannot parse.
    const UNREAD_CERTIFICATE: Self = TlsError::Code(crate::ffi::X509_INVALID_FORMAT);

    /// An arena with no room is worth a later try as a full table is; a policy that cannot make a
    /// session is permanent; anything else is the other end not taking the link.
    fn link_open(self) -> LinkOpenError {
        match self {
            TlsError::OutOfMemory => LinkOpenError::Exhausted,
            TlsError::NoTrust => LinkOpenError::Unsupported,
            _ => LinkOpenError::Refused,
        }
    }
}

/// What the session's lock guards: the session, and the wire that holds the rings it seals into
/// and opens from and where the stream's writer stands in a write the session has not finished.
/// A call made while it is held reaches the stream below only through the rings' moves, which
/// do not wait.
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

    /// Move what the out-ring holds onto the stream below through `io`, as far as it takes it
    /// now: `true` once the ring is empty.
    fn flush(&mut self, io: &dyn Transport) -> Result<bool, TlsError> {
        let mut chunk = [0u8; PUMP_BYTES];
        loop {
            let held = self.wire.peek_out(&mut chunk);
            let out = chunk.get(..held).ok_or(TlsError::State)?;
            if out.is_empty() {
                return Ok(true);
            }
            match io.send(out) {
                Io::Done(n) => self.wire.consume_out(n),
                Io::WouldBlock => return Ok(false),
                Io::Failed => return Err(TlsError::Transport),
            }
        }
    }

    /// Bring what the stream below holds into the in-ring through `io`, as far as the ring has
    /// room: whether anything came (bytes, or the end of the stream, seen once).
    fn fill(&mut self, io: &dyn Transport) -> Result<bool, TlsError> {
        let mut chunk = [0u8; PUMP_BYTES];
        let room = self.wire.in_room().min(PUMP_BYTES);
        let into = chunk.get_mut(..room).ok_or(TlsError::State)?;
        if into.is_empty() {
            return Ok(false);
        }
        match io.recv(into) {
            Io::Done(0) => {
                self.wire.end_in();
                Ok(true)
            }
            Io::Done(n) => {
                let came = into.get(..n).ok_or(TlsError::State)?;
                self.wire.push_in(came);
                Ok(true)
            }
            Io::WouldBlock => Ok(false),
            Io::Failed => Err(TlsError::Transport),
        }
    }

    /// One turn of the handshake, the rings moved through `io` both ways between the session's
    /// steps. A turn that waits for the peer has sent what it owes first: the session queued its
    /// flight in the out-ring and asks for the peer's, which waits for that flight.
    fn handshake(&mut self, io: &dyn Transport) -> Result<Step<()>, TlsError> {
        loop {
            if !self.flush(io)? {
                return Ok(Step::Wait(Want::Write));
            }
            match self.session.handshake(&self.wire)? {
                Step::Done(()) => {
                    return Ok(if self.flush(io)? {
                        Step::Done(())
                    } else {
                        Step::Wait(Want::Write)
                    });
                }
                // The out-ring is full: the next pass moves it on.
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

    /// Seal `bytes` record by record, each sealed once the out-ring has drained onto the stream
    /// below: how many of them are taken.
    fn write(&mut self, io: &dyn Transport, bytes: &[u8]) -> Result<usize, TlsError> {
        let mut taken = 0;
        loop {
            if !self.flush(io)? || !self.seal(bytes, &mut taken)? {
                return Ok(taken);
            }
        }
    }

    /// Open what the in-ring holds; when that is no whole record the stream below is read into it
    /// and the session asked again.
    fn read(&mut self, io: &dyn Transport, buf: &mut [u8]) -> Result<Step<usize>, TlsError> {
        loop {
            if let Step::Done(n) = self.session.read(&self.wire, buf)? {
                return Ok(Step::Done(n));
            }
            if !self.fill(io)? {
                return Ok(Step::Wait(Want::Read));
            }
        }
    }
}

/// The most bytes one move between a ring and the stream below carries, through the caller's
/// stack.
const PUMP_BYTES: usize = if RING_BYTES < 512 { RING_BYTES } else { 512 };
/// The channel's state, which a stream's read and its writes both reach: a link whose read steps
/// it on one thread while another thread sends on it (the cooperative engine's read task beside a
/// publisher, each holding its own half of the link) reaches it from both at once, and one Mbed
/// TLS context seals the one's records and opens the other's one call at a time. With
/// `host-lock` a call waits for the one another thread is making, whose calls on the stream below
/// never wait (`Sealing`). A build without `host-lock` runs one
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

/// One Mbed TLS session and the two rings of ciphertext it seals into and opens from: the channel
/// a [`TlsStream`] runs over.
pub struct MbedChannel {
    state: SessionCell<Sealing>,
}

impl SealedChannel for MbedChannel {
    type Error = TlsError;

    // A turn after the session is done only moves what is left of its last flight
    // (`vendor/mbedtls/library/ssl_tls.c` @ `while (ssl->state != MBEDTLS_SSL_HANDSHAKE_OVER)`).
    fn handshake(&self, io: &dyn Transport) -> Result<Step<()>, TlsError> {
        self.state.call(|state| state.handshake(io))
    }

    fn write(&self, io: &dyn Transport, bytes: &[u8]) -> Result<usize, TlsError> {
        self.state.call(|state| state.write(io, bytes))
    }

    fn read(&self, io: &dyn Transport, buf: &mut [u8]) -> Result<Step<usize>, TlsError> {
        self.state.call(|state| state.read(io, buf))
    }

    // A part of a record the session keeps is not among the bytes it holds: it waits for the rest
    // from the socket (`vendor/mbedtls/library/ssl_msg.c` @ `int mbedtls_ssl_check_pending(`).
    fn holds_unread(&self) -> bool {
        self.state
            .with(|state| state.session.pending() || state.wire.in_held())
            .unwrap_or(false)
    }

    // A record a write left half sent goes in the notice's place, and the end of the stream below
    // is what ends that write (`vendor/mbedtls/library/ssl_msg.c` @
    // `int mbedtls_ssl_send_alert_message(`).
    fn close_notify(&self, io: &dyn Transport) {
        let _ = self.state.with(|state| {
            state.session.close_notify(&state.wire);
            state.flush(io)
        });
    }

    fn peer_zid(&self) -> Result<Zid, TlsError> {
        self.state.call(|state| state.session.peer_zid())
    }

    // A session borrowed elsewhere in a build of one thread lends nothing, as a peer with no
    // certificate does: the single loop asks it between its own calls, never inside one.
    fn lend_peer_end(&self, read: &mut dyn FnMut(&[u8])) {
        let _ = self.state.with(|state| state.session.lend_peer_end(read));
    }

    fn suite(&self) -> Option<&'static str> {
        self.state
            .with(|state| state.session.suite())
            .ok()
            .flatten()
            .and_then(|name| name.to_str().ok())
    }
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
    /// is an address; pico checks it unless its key turns it off. The host name is sent either
    /// way, and with the check off a mismatch alone is forgiven, the chain still verified.
    pub verify_name: bool,
}

/// How a dial or a listener answers "who is the peer".
#[derive(Clone, Copy)]
enum Policy {
    Pinned(&'static Identity),
    Chain(ChainTrust),
    #[cfg(feature = "psk")]
    Psk(&'static Psk),
}

impl Policy {
    /// A session of `role`, for a dial of the server `name` when it is the client.
    fn session(
        &self,
        role: Role,
        name: Option<DialName<'_>>,
    ) -> Result<Session<'static, Wire>, TlsError> {
        match *self {
            Policy::Pinned(identity) => Session::open(role, identity),
            // No name is sent or checked: no certificate is read.
            #[cfg(feature = "psk")]
            Policy::Psk(psk) => Session::open_psk(role, psk),
            Policy::Chain(chain) => {
                // A mutual policy missing a half is a configuration error, not a plain TLS end:
                // silently dropping the client certificate would be a quiet downgrade.
                if chain.mutual && (chain.identity.is_none() || chain.roots.is_none()) {
                    return Err(TlsError::NoTrust);
                }
                match role {
                    Role::Client => {
                        let own = chain.identity.filter(|_| chain.mutual);
                        // A host name that cannot be handed on whole is a dial refused, never one
                        // known by no name: that would send none and check none.
                        let host = match name {
                            Some(DialName::Host(host)) => {
                                Some(NameText::of(host).ok_or(TlsError::NoTrust)?)
                            }
                            _ => None,
                        };
                        let name = match (name, &host) {
                            (_, Some(host)) => Some(ServerName::Host(host.as_c_str())),
                            (Some(DialName::Address(at)), None) => Some(ServerName::Address(at)),
                            _ => None,
                        };
                        Session::open_chain(role, own, chain.roots, name, chain.verify_name)
                    }
                    Role::Server => Session::open_chain(
                        role,
                        chain.identity,
                        chain.roots.filter(|_| chain.mutual),
                        None,
                        false,
                    ),
                }
            }
        }
    }
}

/// A host name as the NUL-terminated text mbedtls is handed, in a buffer of its own (nothing here
/// allocates).
struct NameText {
    text: [u8; NAME_TEXT_BYTES],
    len: usize,
}

/// The longest host name a dial reads, `HOST_NAME_MAX` bytes, and its NUL.
const NAME_TEXT_BYTES: usize = HOST_NAME_MAX + 1;

impl NameText {
    /// The text of `host`; `None` for a name the buffer does not hold with its NUL, or one with a
    /// NUL of its own, which mbedtls would read shorter.
    fn of(host: &str) -> Option<Self> {
        let bytes = host.as_bytes();
        if bytes.len() >= NAME_TEXT_BYTES || bytes.contains(&0) {
            return None;
        }
        let mut text = [0; NAME_TEXT_BYTES];
        text[..bytes.len()].copy_from_slice(bytes);
        Some(Self {
            text,
            len: bytes.len(),
        })
    }

    fn as_c_str(&self) -> &CStr {
        CStr::from_bytes_with_nul(&self.text[..=self.len]).unwrap_or(c"")
    }
}

/// The dial of a secure channel: the stream `D` connects, then a TLS 1.3 handshake under the
/// policy the dial was made with. The link sees the stream only once the peer is known by it.
/// The same value listens (`StreamDial::listen`, which a build without `alloc` or with
/// `session-slot` does not have, and [`TlsDial::listener`]) once it has an [`AcceptTimer`]
/// (`A`), an [`AcceptBudget`] unless it was given another.
#[derive(Clone, Copy)]
pub struct TlsDial<D, A = AcceptBudget>(tls::TlsDial<D, MbedPolicy, A>);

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

/// What makes an Mbed TLS session for a dial or an accept: who the peer must be, and where each
/// stream's rings are taken from.
#[derive(Clone, Copy)]
pub struct MbedPolicy {
    policy: Policy,
    rings: Rings,
}

impl MbedPolicy {
    const fn of(policy: Policy) -> Self {
        Self {
            policy,
            rings: DEFAULT_RINGS,
        }
    }

    /// The chain-verified policy of `trust`, its streams' rings taken from the heap until a dial
    /// made with it is given a table ([`TlsDial::with_rings`]); a build without a heap refuses
    /// every stream until then.
    pub const fn chain(trust: ChainTrust) -> Self {
        Self::of(Policy::Chain(trust))
    }

    /// The policy whose ends prove the pre-shared key `psk`, its streams' rings taken as
    /// [`Self::chain`]'s are.
    #[cfg(feature = "psk")]
    pub const fn psk(psk: &'static Psk) -> Self {
        Self::of(Policy::Psk(psk))
    }
}

impl ChannelPolicy for MbedPolicy {
    type Channel = MbedChannel;

    // The rings and the policy first: a dial with no room for a stream, or a policy that cannot
    // make a session, never connects.
    fn open(
        &self,
        role: Role,
        name: Option<DialName<'_>>,
    ) -> Result<MbedChannel, Refused<TlsError>> {
        let wire = self.rings.claim().map_err(Refused::Link)?;
        let session = self.policy.session(role, name).map_err(Refused::Channel)?;
        Ok(MbedChannel {
            state: SessionCell::new(Sealing { session, wire }),
        })
    }

    fn pinned(&self) -> bool {
        matches!(self.policy, Policy::Pinned(_))
    }

    fn can_open(&self) -> bool {
        self.rings.given()
    }
}

impl<D> TlsDial<D> {
    /// The pinned channel over the streams `inner` connects, presenting `identity`.
    pub const fn new(inner: D, identity: &'static Identity) -> Self {
        Self(tls::TlsDial::new(
            inner,
            MbedPolicy::of(Policy::Pinned(identity)),
        ))
    }

    /// The chain-verified channel over the streams `inner` connects.
    pub const fn chain(inner: D, trust: ChainTrust) -> Self {
        Self(tls::TlsDial::new(inner, MbedPolicy::chain(trust)))
    }

    /// The channel of the pre-shared key `psk` over the streams `inner` connects.
    #[cfg(feature = "psk")]
    pub const fn psk(inner: D, psk: &'static Psk) -> Self {
        Self(tls::TlsDial::new(inner, MbedPolicy::psk(psk)))
    }
}

impl<D, A> TlsDial<D, A> {
    /// The dial with another handshake budget.
    #[must_use]
    pub fn with_budget(self, budget: HandshakeBudget) -> Self {
        Self(self.0.with_budget(budget))
    }

    /// The dial that can also listen, dropping an inbound handshake that outlasts `accept`.
    #[must_use]
    pub fn with_accept<B: AcceptTimer>(self, accept: B) -> TlsDial<D, B> {
        TlsDial(self.0.with_accept(accept))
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
        self.0.policy_mut().rings = Rings::Lent(table);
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
        self.0.listener(inner)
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
        self.0.dial(to)
    }

    /// The server is named by the host name `peer` writes, at whichever of its addresses `to`
    /// is, or else by `to`'s address.
    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        self.0.dial_for(to, peer)
    }

    /// [`Self::dial_for`], the stream under the channel connected within `wait_ms`.
    fn dial_within_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
        wait_ms: u64,
    ) -> Result<Self::Stream, LinkOpenError> {
        self.0.dial_within_for(to, peer, wait_ms)
    }

    /// The session is made under the policy and the connection under it begun without waiting;
    /// the stream completes its handshake as it is asked. The [`HandshakeBudget`] bounds the
    /// waiting [`Self::dial`] only.
    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.0.dial_started(to)
    }

    /// [`Self::dial_started`], naming the server as [`Self::dial_for`] does.
    fn dial_started_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<Self::Stream, LinkOpenError> {
        self.0.dial_started_for(to, peer)
    }

    // The trait declares the listener where the runtime has its heap link layer
    // (`with_heap_link_seams!`): a secure listener over the wrapped dial's, held by value.
    wz_runtime_coop::with_heap_link_seams! {
        type Listener = CountedTlsListener<D::Listener, A>;

        fn listen(&self, at: SocketAddr) -> Result<Self::Listener, LinkOpenError> {
            self.0.listen(at)
        }

        fn listen_for(&self, at: SocketAddr, endpoint: &str) -> Result<Self::Listener, LinkOpenError> {
            self.0.listen_for(at, endpoint)
        }
    }
}

wz_runtime_coop::with_heap_link_seams! {
    /// The listener [`TlsDial::listen_counted`] hands out: a secure listener over the listener
    /// `L` of the dial it wraps, typed so its counts can be read.
    pub type CountedTlsListener<L, A> = TlsListener<L, A>;

    impl<D: StreamDial, A: AcceptTimer + 'static> TlsDial<D, A>
    where
        D::Stream: 'static,
    {
        /// [`StreamDial::listen`] of this dial, named apart for a program that reads the
        /// listener's [`tls::TlsListener::dropped`] and [`tls::TlsListener::last_drop`].
        pub fn listen_counted(
            &self,
            at: SocketAddr,
        ) -> Result<CountedTlsListener<D::Listener, A>, LinkOpenError> {
            self.0.listen_counted(at)
        }

        /// [`Self::listen_counted`] for `endpoint`, the port listened over handed it
        /// (`StreamDial::listen_for`).
        pub fn listen_counted_for(
            &self,
            at: SocketAddr,
            endpoint: &str,
        ) -> Result<CountedTlsListener<D::Listener, A>, LinkOpenError> {
            self.0.listen_counted_for(at, endpoint)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The longest host name a dial reads fits with its NUL; a name past it, or one with a NUL
    /// mbedtls would read shorter, has no text, and the session refuses to open rather than check
    /// no name.
    #[test]
    fn a_host_name_that_cannot_be_handed_on_whole_has_no_text() {
        let longest = "a".repeat(HOST_NAME_MAX);
        let name = NameText::of(&longest).expect("the longest name fits");
        assert_eq!(name.as_c_str().to_bytes(), longest.as_bytes());
        let past = "a".repeat(HOST_NAME_MAX + 1);
        assert!(NameText::of(&past).is_none());
        assert!(NameText::of("router\0.example").is_none());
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
    use core::ffi::c_int;
    use core::net::{IpAddr, Ipv4Addr};
    use wz_runtime_coop::erased_socket::{ErasedSocket, OneOf};
    use wz_runtime_coop::session_drive::LinkProto;
    use wz_runtime_coop::stream_link::{StreamEnds, StreamSocket};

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
    use core::cell::RefCell;
    use core::ffi::c_int;
    use core::net::{IpAddr, Ipv4Addr};
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::boxed::Box;
    use std::collections::VecDeque;
    use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};
    use std::vec::Vec;
    use wz_runtime_coop::session_drive::LinkProto;
    use wz_runtime_coop::stream_link::{StreamEnds, StreamSocket};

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

    /// A stream over `end` whose pinned handshake is to be made as `role`, with an identity of
    /// `subject`.
    fn handshaking(end: End, role: Role, subject: &CStr) -> TlsStream<End> {
        let session = Policy::Pinned(identity(subject))
            .session(role, None)
            .expect("a session");
        let channel = MbedChannel {
            state: SessionCell::new(Sealing {
                session,
                wire: crate::wire::test_wire(),
            }),
        };
        TlsStream::handshaking(end, channel, true)
    }

    /// The two ends' streams, pinned, their handshake carried by their own turns over the pipes,
    /// each turn ending in the peer it learned once its handshake is done.
    fn opened(client: End, server: End) -> (TlsStream<End>, TlsStream<End>) {
        let mut client = handshaking(client, Role::Client, c"CN=wz-client");
        let mut server = handshaking(server, Role::Server, c"CN=wz-server");
        let (mut client_done, mut server_done) = (false, false);
        for _ in 0..1_000 {
            if !client_done {
                client_done = client.connected().expect("the client's turn");
            }
            if !server_done {
                server_done = server.connected().expect("the server's turn");
            }
            if client_done && server_done {
                break;
            }
        }
        assert!(client_done && server_done, "the handshake did not finish");
        assert!(client.peer_zid().is_some(), "the server proved its key");
        assert!(server.peer_zid().is_some(), "the client proved its key");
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
        *client.below().hold.lock().expect("the hold") = Some((begun_tx, let_go_rx));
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
        wz_runtime_coop::with_heap_link_seams! {
            type Listener = wz_runtime_coop::stream_link::NoListen<Self::Stream>;
        }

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
        *listener.inner().0.borrow_mut() = Some(second);
        assert!(
            listener.accept().expect("the handshake begins").is_none(),
            "the handshake waits for its peer"
        );
        assert_eq!(table.in_use(), 1, "the handshake holds the cell");
        assert_eq!(listener.dropped(), 1, "and nothing more was dropped");
    }

    /// A handshake under way whose flight the stream below had no room for waits for room on its
    /// stream as well as for input, and only while that flight waits. CONTROL: waiting for the
    /// client's hello, it waits for input alone. Turned red by a listener that answers it waits
    /// for input alone (`TlsListener::waits_for_room` reading no `Pending::want`), one that
    /// keeps no want from the handshake's turn (`Pending::want` left as `Want::Read`), or a turn
    /// that waits for the peer with its flight left unsent (`TlsStream::open_turn` returning
    /// `Want::Read` before it flushes).
    #[test]
    fn a_handshake_whose_flight_finds_no_room_waits_for_room() {
        let _library = crate::tests::library();
        let (client_end, server_end, _, to_client) = End::pair(Duration::from_secs(30));
        let listener = TlsDial::new(
            wz_runtime_coop::stream_link::NoDial,
            identity(c"CN=wz-server"),
        )
        .with_accept(AcceptBudget {
            clock: never,
            timeout_ms: 1_000,
        })
        .listener(Handing(RefCell::new(Some(server_end))))
        .expect("a listener");
        assert!(listener.accept().expect("the handshake begins").is_none());
        assert!(
            !listener.waits_for_room(),
            "CONTROL: it waits for the client's hello"
        );
        to_client.room.store(0, Ordering::SeqCst);
        let mut client = handshaking(client_end, Role::Client, c"CN=wz-client");
        assert!(!client.connected().expect("the client's hello is sent"));
        assert!(listener.accept().expect("the handshake goes on").is_none());
        assert!(listener.waits_for_room(), "its flight found no room");
        to_client.room.store(usize::MAX, Ordering::SeqCst);
        assert!(listener.accept().expect("the handshake goes on").is_none());
        assert!(
            !listener.waits_for_room(),
            "the flight went: it waits for the client's"
        );
    }
}
