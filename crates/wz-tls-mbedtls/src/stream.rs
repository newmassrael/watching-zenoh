// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The channel as a stream over a stream (`wz_runtime_coop::tls_stream`, which holds the stream,
//! the dial and the listener for every library): [`TlsStream`] is a [`StreamSocket`] over
//! another one, [`TlsDial`] the [`StreamDial`] that connects the stream under it and completes
//! the handshake before the link sees a byte, and [`TlsListener`] the [`StreamListen`] that takes
//! a connection and completes the handshake as the accepting end. What this module adds is the
//! channel those run over, an Mbed TLS session ([`MbedChannel`]), and the policy that makes it
//! ([`MbedPolicy`]).
//!
//! Who the peer is depends on the policy the dial or the listener was made with:
//!
//! - [`TlsDial::new`], pinned: each end proves the key its self-signed certificate carries and
//!   the stream names the peer by the zid of that key (decision D1), which the session reports
//!   as verified when it is the zid the peer states
//!   ([`StreamSocket::peer_credential_zid`], read by `peer_identity_verified`).
//! - [`TlsDial::chain`], chain: the peer's certificate chain verifies against roots
//!   ([`ChainTrust`]), as a zenoh router's and a zenoh-pico `tls/` link's does. The stream names
//!   the zid of the key the peer proved all the same: the session reports the peer verified when
//!   it states that zid, and one that states another (a router whose zid is its own) is a claim
//!   the chain let in.
//! - `TlsDial::psk`, pre-shared key (feature `psk`): both ends prove one key over TLS 1.3 with
//!   the ephemeral exchange beside it and present no certificate, so the stream offers no credential zid and the session
//!   takes the zid the peer states; the key was the proof.
//!
//! Mbed TLS sends and reads its records through the stream below each call of the channel hands
//! it, from and into the buffers the session holds, so a call that finds no room or nothing to
//! read returns want-write or want-read and cannot wait.
//!
//! [`StreamSocket`]: wz_runtime_coop::stream_link::StreamSocket
//! [`StreamSocket::peer_credential_zid`]: wz_runtime_coop::stream_link::StreamSocket::peer_credential_zid

#[cfg(all(feature = "host-lock", feature = "alloc"))]
use alloc::sync::Arc;
#[cfg(not(feature = "host-lock"))]
use core::cell::RefCell;
use core::ffi::CStr;
use core::marker::PhantomData;
use core::net::SocketAddr;

use wz_runtime_coop::locator_text::HOST_NAME_MAX;
use wz_runtime_coop::stream_link::{DialPeer, StreamDial, StreamListen};
use wz_runtime_coop::tls_stream::{self as tls, ChannelError, ChannelPolicy, DialName, Refused};
pub use wz_runtime_coop::tls_stream::{AcceptBudget, AcceptTimer, ClockedAccept, HandshakeBudget};
use wz_runtime_coop::tls_stream::{SealedChannel, Transport};
#[cfg(feature = "vendored")]
use wz_session_core::diag::{Doublings, LINK_TARGET};
use wz_session_core::transport_refusal::LinkOpenError;

use crate::channel::{
    Answer, AnyTransport, Identity, Lent, Role, ServerName, Session, Step, TlsError, Trust, Zid,
};
#[cfg(feature = "psk")]
use crate::channel::{Psk, PskVersions};
#[cfg(feature = "vendored")]
use crate::refusal::Refusal;

/// Why a [`TlsStream`] call failed: the stream under the channel's, or the channel's.
pub type TlsStreamError<E> = tls::TlsStreamError<E, TlsError>;

/// A secure channel over the connected stream `S`, its handshake done: the bytes the link
/// writes leave as TLS records and the bytes it reads arrive from them, and the peer is the
/// holder of the key whose zid [`tls::TlsStream::peer_zid`] names.
///
/// With `host-lock` it moves to another thread and is shared between threads wherever `S` is, as
/// a link whose regions' flags are atomic asks of the socket it holds: its session is `Send`
/// there, and its lock shares it.
pub type TlsStream<S> = tls::TlsStream<S, MbedChannel>;

/// The listening end of a secure channel over the listener `L` (`tls::TlsListener`). An arena or
/// a key store with no room is its [`TlsError::OutOfMemory`] drop (the arena measured, `tests/arena_exhaustion.rs`; the keys take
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

    fn code(self) -> i32 {
        match self {
            TlsError::Code(code) => code,
            _ => 0,
        }
    }
}

/// What the session's lock guards: the session, and how many bytes long the write is that the
/// session began and the stream below has not taken all of. A call made while it is held reaches
/// the stream below only through calls that do not wait.
struct Sealing {
    session: Session<'static, AnyTransport>,
    /// The length of the write to be made again, 0 for none. Mbed TLS finishes a record it began
    /// and answers the length it is handed then, so the next write is handed that length and no
    /// more (`vendor/mbedtls/library/ssl_msg.c` @ `static int ssl_write_real(`).
    again: usize,
}

impl Sealing {
    /// Write `bytes` record by record through `io`, each counted once it has reached the stream
    /// below: how many of them are taken. A caller that hands over fewer bytes than a write it
    /// must finish is [`TlsError::State`].
    fn write(&mut self, io: &Lent<'_>, bytes: &[u8]) -> Result<usize, TlsError> {
        let mut taken = 0;
        loop {
            let rest = bytes.get(taken..).ok_or(TlsError::State)?;
            if rest.is_empty() {
                return Ok(taken);
            }
            let offer = match self.again {
                0 => rest,
                len => rest.get(..len).ok_or(TlsError::State)?,
            };
            match self.session.write(io, offer)? {
                Step::Done(n) => {
                    self.again = 0;
                    taken += n;
                }
                Step::Wait(_) => {
                    self.again = offer.len();
                    return Ok(taken);
                }
            }
        }
    }
}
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

/// What a program can hold a value of the library's in, and such a value itself: of any thread
/// where the library's calls take a lock (`host-lock`), of the one thread where they take none,
/// whose values are not `Send`.
#[cfg(feature = "host-lock")]
pub trait Keepable: Send + Sync + 'static {}

#[cfg(feature = "host-lock")]
impl<T: Send + Sync + 'static> Keepable for T {}

/// See the form with a lock.
#[cfg(not(feature = "host-lock"))]
pub trait Keepable: 'static {}

#[cfg(not(feature = "host-lock"))]
impl<T: 'static> Keepable for T {}

/// What a program keeps the library's values in: the types a policy has them of, which name the
/// value each keeps. A program that keeps one beside something of its own (what it was made of)
/// states a type of this ([`MbedPolicy::chain_counted`]); one that keeps the values alone is
/// [`Alone`].
pub trait Keeps: 'static {
    /// What a value of the library's, an identity or a pre-shared key, is kept in.
    type In<T: Keepable>: Keepable;

    /// The value kept in `kept`.
    fn value<T: Keepable>(kept: &Self::In<T>) -> &T;
}

/// The library's values kept by themselves.
pub enum Alone {}

impl Keeps for Alone {
    type In<T: Keepable> = T;

    fn value<T: Keepable>(kept: &T) -> &T {
        kept
    }
}

/// How a policy has a value its sessions read, kept as `P` keeps it: lent for the program's life, or
/// counted by what uses it. Each policy made of a counted one holds it, and each session that
/// reads it, so it ends with the last of them. A program that keeps a value for its life lends it
/// and counts nothing, as every program of one thread does.
enum Hold<P: Keeps, T: Keepable> {
    Lent(&'static P::In<T>),
    #[cfg(all(feature = "host-lock", feature = "alloc"))]
    Counted(Arc<P::In<T>>),
}

impl<P: Keeps, T: Keepable> Clone for Hold<P, T> {
    fn clone(&self) -> Self {
        match self {
            Self::Lent(value) => Self::Lent(value),
            #[cfg(all(feature = "host-lock", feature = "alloc"))]
            Self::Counted(value) => Self::Counted(Arc::clone(value)),
        }
    }
}

impl<P: Keeps, T: Keepable> Hold<P, T> {
    /// A count of the value for a user of its own, where it is counted.
    #[cfg(all(feature = "host-lock", feature = "alloc"))]
    fn counted(&self) -> Option<Arc<P::In<T>>> {
        match self {
            Self::Lent(_) => None,
            Self::Counted(value) => Some(Arc::clone(value)),
        }
    }

    /// The value, for a user that keeps it there.
    ///
    /// # Safety
    /// This hold, or a count of its value ([`Self::counted`]), is dropped after the last use of
    /// what is answered.
    unsafe fn value(&self) -> &'static T {
        match self {
            Self::Lent(value) => P::value(value),
            #[cfg(all(feature = "host-lock", feature = "alloc"))]
            Self::Counted(value) => {
                let value: &T = P::value(value);
                // SAFETY: the value lies in the block the count holds, which stays where it is
                // and is reached by no exclusive borrow for as long as a hold is there, and the
                // caller keeps one past the last use.
                unsafe { &*core::ptr::from_ref(value) }
            }
        }
    }
}

/// One Mbed TLS session: the channel a [`TlsStream`] runs over.
pub struct MbedChannel<P: Keeps = Alone> {
    state: SessionCell<Sealing>,
    _keeps: PhantomData<fn() -> P>,
    /// The count of the identity the session presents, which the session reads until it is freed:
    /// declared after it, so dropped after it.
    #[cfg(all(feature = "host-lock", feature = "alloc"))]
    _presented: Option<Arc<P::In<Identity>>>,
}

#[cfg(feature = "vendored")]
impl<P: Keeps> MbedChannel<P> {
    /// Say in the log why the handshake that failed with `error` ended, where one end refused the
    /// other: a stream's caller is told a refused link whatever the cause. Written once the session
    /// is let go of, as a program's logger may take its time.
    #[cold]
    #[inline(never)]
    fn tell_refusal(&self, error: TlsError) {
        let why = self.state.with(|state| state.session.refusal(error));
        if let Ok(Some(why)) = why {
            wz_session_core::diag_warn!(target: LINK_TARGET, "tls handshake: {why}");
        }
    }

    /// Say in the log that the peer refused this end once its own half of the handshake was over: in
    /// TLS 1.3 a server judges a client's certificate after the client's last flight, so its alert
    /// is what a read of a link that is up finds. Any other end of a read says nothing here: the
    /// link's end is told where it is let go of.
    #[cold]
    #[inline(never)]
    fn tell_alert(&self, error: TlsError) {
        let why = self.state.with(|state| state.session.refusal(error));
        if let Ok(Some(why @ Refusal::Alert(_))) = why {
            wz_session_core::diag_warn!(target: LINK_TARGET, "tls: {why}");
        }
    }
}

impl<P: Keeps> SealedChannel for MbedChannel<P> {
    type Error = TlsError;

    // Done only once the last flight has reached the stream below: the library sends what it holds
    // before each step, and the step that ends the handshake sends nothing
    // (`vendor/mbedtls/library/ssl_tls.c` @ `static int ssl_prepare_handshake_step(`).
    fn handshake<T: Transport>(&self, io: &T) -> Result<Step<()>, TlsError> {
        let stepped = self
            .state
            .call(|state| state.session.handshake(&Lent::of(io)));
        #[cfg(feature = "vendored")]
        if let (true, Err(error)) = (Doublings::TELLS, stepped) {
            self.tell_refusal(error);
        }
        stepped
    }

    fn write<T: Transport>(&self, io: &T, bytes: &[u8]) -> Result<usize, TlsError> {
        self.state.call(|state| state.write(&Lent::of(io), bytes))
    }

    fn read<T: Transport>(&self, io: &T, buf: &mut [u8]) -> Result<Step<usize>, TlsError> {
        let read = self
            .state
            .call(|state| state.session.read(&Lent::of(io), buf));
        #[cfg(feature = "vendored")]
        if let (true, Err(error)) = (Doublings::TELLS, read) {
            self.tell_alert(error);
        }
        read
    }

    // A part of a record the session keeps is not among the bytes it holds: it waits for the rest
    // from the socket (`vendor/mbedtls/library/ssl_msg.c` @ `int mbedtls_ssl_check_pending(`).
    fn holds_unread(&self) -> bool {
        self.state
            .with(|state| state.session.pending())
            .unwrap_or(false)
    }

    // A record a write left half sent goes in the notice's place, and the end of the stream below
    // is what ends that write (`vendor/mbedtls/library/ssl_msg.c` @
    // `int mbedtls_ssl_send_alert_message(`).
    fn close_notify<T: Transport>(&self, io: &T) {
        let _ = self
            .state
            .with(|state| state.session.close_notify(&Lent::of(io)));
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
///
/// `I` is how the end's identity is had: lent for the program, or counted
/// ([`MbedPolicy::chain_counted`]).
#[derive(Clone, Copy)]
pub struct ChainTrust<I = &'static Identity> {
    /// The certificate chain and key this end presents: always by a listener, by a dialer only
    /// under mutual TLS.
    pub identity: Option<I>,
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
enum Policy<P: Keeps> {
    Pinned(&'static Identity),
    Chain(ChainTrust<Hold<P, Identity>>),
    #[cfg(feature = "psk")]
    Psk(Hold<P, Psk>, PskVersions),
}

// Not derived: a derive would ask `Clone` of what the values are kept in.
impl<P: Keeps> Clone for Policy<P> {
    fn clone(&self) -> Self {
        match self {
            Self::Pinned(identity) => Self::Pinned(identity),
            Self::Chain(chain) => Self::Chain(chain.clone()),
            #[cfg(feature = "psk")]
            Self::Psk(psk, versions) => Self::Psk(psk.clone(), *versions),
        }
    }
}

impl<P: Keeps> Policy<P> {
    /// The channel of a session of `role`, for a dial of the server `name` when it is the client.
    fn channel(&self, role: Role, name: Option<DialName<'_>>) -> Result<MbedChannel<P>, TlsError> {
        let host;
        #[cfg(all(feature = "host-lock", feature = "alloc"))]
        let mut presented = None;
        let answer = match self {
            Policy::Pinned(identity) => Answer::Zid(identity),
            // No name is sent or checked: no certificate is read.
            #[cfg(feature = "psk")]
            // SAFETY: the session takes the key's bytes as it opens and borrows nothing of them,
            // and this policy holds the key across that call.
            Policy::Psk(psk, versions) => Answer::Psk(unsafe { psk.value() }, *versions),
            Policy::Chain(chain) => {
                // A mutual policy missing a half is a configuration error, not a plain TLS end:
                // silently dropping the client certificate would be a quiet downgrade.
                if chain.mutual && (chain.identity.is_none() || chain.roots.is_none()) {
                    return Err(TlsError::NoTrust);
                }
                // A client presents its identity only under mutual TLS and always verifies the
                // server; a server always presents its identity and verifies the client only
                // under mutual TLS, and reads no name.
                let client = role == Role::Client;
                // A host name that cannot be handed on whole is a dial refused, never one known
                // by no name: that would send none and check none.
                host = match name {
                    Some(DialName::Host(host)) if client => {
                        Some(NameText::of(host).ok_or(TlsError::NoTrust)?)
                    }
                    _ => None,
                };
                let own = chain.identity.as_ref().filter(|_| chain.mutual || !client);
                #[cfg(all(feature = "host-lock", feature = "alloc"))]
                {
                    presented = own.and_then(Hold::counted);
                }
                Answer::Chain {
                    // SAFETY: a lent identity is the program's for its life, and the channel below
                    // keeps a count of a counted one past its session.
                    own: own.map(|own| unsafe { own.value() }),
                    trust: chain.roots.filter(|_| chain.mutual || client),
                    name: match (name, &host) {
                        (_, Some(host)) => Some(ServerName::Host(host.as_c_str())),
                        (Some(DialName::Address(at)), None) if client => {
                            Some(ServerName::Address(at))
                        }
                        _ => None,
                    },
                    check_name: client && chain.verify_name,
                }
            }
        };
        let session = Session::open_by(role, answer)?;
        Ok(MbedChannel {
            state: SessionCell::new(Sealing { session, again: 0 }),
            _keeps: PhantomData,
            #[cfg(all(feature = "host-lock", feature = "alloc"))]
            _presented: presented,
        })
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
#[derive(Clone)]
pub struct TlsDial<D, A = AcceptBudget>(tls::TlsDial<D, MbedPolicy, A>);

/// What makes an Mbed TLS session for a dial or an accept: who the peer must be. `P` is what the
/// program keeps the values it is made of in.
pub struct MbedPolicy<P: Keeps = Alone> {
    policy: Policy<P>,
}

impl<P: Keeps> Clone for MbedPolicy<P> {
    fn clone(&self) -> Self {
        Self {
            policy: self.policy.clone(),
        }
    }
}

impl MbedPolicy {
    /// The chain-verified policy of `trust`.
    pub const fn chain(trust: ChainTrust) -> Self {
        Self::of(Policy::Chain(ChainTrust {
            identity: match trust.identity {
                Some(identity) => Some(Hold::Lent(identity)),
                None => None,
            },
            roots: trust.roots,
            mutual: trust.mutual,
            verify_name: trust.verify_name,
        }))
    }

    /// The policy whose ends prove the pre-shared key `psk` on one of `versions`.
    #[cfg(feature = "psk")]
    pub const fn psk(psk: &'static Psk, versions: PskVersions) -> Self {
        Self::of(Policy::Psk(Hold::Lent(psk), versions))
    }
}

impl<P: Keeps> MbedPolicy<P> {
    const fn of(policy: Policy<P>) -> Self {
        Self { policy }
    }

    /// The chain-verified policy of `trust` ([`MbedPolicy::chain`]), its identity counted by the
    /// policy and each of its sessions.
    #[cfg(all(feature = "host-lock", feature = "alloc"))]
    pub fn chain_counted(trust: ChainTrust<Arc<P::In<Identity>>>) -> Self {
        Self::of(Policy::Chain(ChainTrust {
            identity: trust.identity.map(Hold::Counted),
            roots: trust.roots,
            mutual: trust.mutual,
            verify_name: trust.verify_name,
        }))
    }

    /// The policy whose ends prove the pre-shared key `psk` ([`MbedPolicy::psk`]), the key
    /// counted by the policy.
    #[cfg(all(feature = "psk", feature = "host-lock", feature = "alloc"))]
    pub fn psk_counted(psk: Arc<P::In<Psk>>, versions: PskVersions) -> Self {
        Self::of(Policy::Psk(Hold::Counted(psk), versions))
    }
}

impl<P: Keeps> ChannelPolicy for MbedPolicy<P> {
    type Channel = MbedChannel<P>;

    // The policy first: one that cannot make a session never connects.
    fn open(
        &self,
        role: Role,
        name: Option<DialName<'_>>,
    ) -> Result<MbedChannel<P>, Refused<TlsError>> {
        self.policy.channel(role, name).map_err(Refused::Channel)
    }

    fn pinned(&self) -> bool {
        matches!(self.policy, Policy::Pinned(_))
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

    /// The channel of the pre-shared key `psk` over the streams `inner` connects, on one of
    /// `versions`.
    #[cfg(feature = "psk")]
    pub const fn psk(inner: D, psk: &'static Psk, versions: PskVersions) -> Self {
        Self(tls::TlsDial::new(inner, MbedPolicy::psk(psk, versions)))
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
}

impl<D, A: AcceptTimer> TlsDial<D, A> {
    /// The listener over the one `inner` a platform opened, under this dial's policy. A dial with
    /// no [`AcceptTimer`] does not listen: [`LinkOpenError::Unsupported`].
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

    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.0.dial_started(to)
    }

    /// The server is named by the host name `peer` writes, at whichever of its addresses `to`
    /// is, or else by `to`'s address. The dial is begun without waiting, and completes its
    /// handshake as it is asked.
    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        self.0.dial_for(to, peer)
    }

    // The trait declares the listener where the runtime has its heap link layer
    // (`with_heap_link_seams!`): a secure listener over the wrapped dial's, held by value.
    wz_runtime_coop::with_heap_link_seams! {
        type Listener = CountedTlsListener<D::Listener, A>;

        fn listen(&self, at: SocketAddr) -> Result<Self::Listener, LinkOpenError> {
            self.0.listen(at)
        }

        fn listen_for(
            &self,
            at: SocketAddr,
            endpoint: &str,
            row: Option<usize>,
        ) -> Result<Self::Listener, LinkOpenError> {
            self.0.listen_for(at, endpoint, row)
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
            row: Option<usize>,
        ) -> Result<CountedTlsListener<D::Listener, A>, LinkOpenError> {
            self.0.listen_counted_for(at, endpoint, row)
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
}

/// The stream in the place a link holds its socket in.
#[cfg(test)]
mod place {
    use super::*;
    use core::ffi::c_int;
    use core::net::{IpAddr, Ipv4Addr};
    use wz_runtime_coop::erased_socket::{ErasedSocket, OneOf, OneStream};
    use wz_runtime_coop::session_drive::LinkProto;
    use wz_runtime_coop::stream_link::{StreamEnds, StreamSocket};

    /// The widest stream socket a platform makes, by its parts: its handle, the two ends of its
    /// connection and two words of what its waits keep, as the Windows host's TCP socket is (its
    /// `SOCKET`, its two ends and its event).
    pub(super) struct WidestPlatformStream(pub(super) (usize, [SocketAddr; 2], [usize; 2]));

    impl StreamSocket for WidestPlatformStream {
        type Error = ();
        type Carried = wz_runtime_coop::erased_socket::Present;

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

        fn try_read_by(
            &self,
            _right: wz_runtime_coop::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<usize>, ()> {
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
        assert!(ErasedSocket::<
            OneOf<OneStream<WidestPlatformStream>, OneStream<Widest>>,
        >::fits::<Widest>());
        assert!(ErasedSocket::<OneOf<OneStream<HostStream>, OneStream<Host>>>::fits::<Host>());
        assert!(
            !ErasedSocket::<OneStream<WidestPlatformStream>>::fits::<Widest>(),
            "the channel keeps state beside the widest stream"
        );
        assert!(
            !ErasedSocket::<OneStream<HostStream>>::fits::<Host>(),
            "the channel keeps state beside this host's stream"
        );
    }
}

/// The channel between threads, in a build with the library's lock.
#[cfg(all(test, feature = "host-lock"))]
mod threads {
    use super::*;

    fn moves<T: Send>() {}

    fn crosses<T: Send + Sync>() {}

    /// With `host-lock` the channel's objects move to another thread and those its sessions
    /// borrow are shared, so a stream over a socket that crosses threads crosses them with its
    /// channel, as a link held with atomic flags asks of it. Turned red by the `Send` of
    /// `Session` (`channel.rs`) left out, or by the `Send` or the `Sync` of `Identity` or
    /// `Trust`.
    #[test]
    fn with_the_lock_a_stream_crosses_threads_with_its_channel() {
        moves::<Session<'static, AnyTransport>>();
        crosses::<Identity>();
        crosses::<Trust>();
        crosses::<TlsStream<super::place::WidestPlatformStream>>();
    }
}

/// The stream over in-memory connections, from one thread and from two at once as a link's read
/// task and a thread that sends on the link reach it: the session between them, and the stream
/// below reached only outside it.
#[cfg(all(test, feature = "vendored", feature = "host-lock"))]
mod over_memory {
    use super::*;
    use core::cell::RefCell;
    use core::convert::Infallible;
    use core::ffi::c_int;
    use core::net::{IpAddr, Ipv4Addr};
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::boxed::Box;
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::vec::Vec;
    use wz_host_sync::in_place::{Condvar, Mutex, MutexGuard};
    use wz_runtime_coop::session_drive::LinkProto;
    use wz_runtime_coop::stream_link::{StreamEnds, StreamSocket, Taken};

    /// One direction of an in-memory connection; every change of it wakes whoever waits on it.
    struct Pipe {
        way: Mutex<Way>,
        changed: Condvar,
    }

    struct Way {
        bytes: VecDeque<u8>,
        /// The most bytes the direction holds.
        room: usize,
    }

    impl Pipe {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                way: Mutex::new(Way {
                    bytes: VecDeque::new(),
                    room: usize::MAX,
                }),
                changed: Condvar::new(),
            })
        }

        fn hold(&self, room: usize) {
            self.way.lock().room = room;
        }

        /// The direction once `ready` of it, however long that takes.
        fn once(&self, ready: impl Fn(&Way) -> bool) -> MutexGuard<'_, Way> {
            let mut way = self.way.lock();
            while !ready(&way) {
                way = self.changed.wait(way);
            }
            way
        }
    }

    /// One end of an in-memory connection, as a stream that writes without waiting: a write takes
    /// what its pipe has room for, and the waits wait on the pipes until what they wait for is
    /// there, so that calls which hold each other are a deadlock the model checker names and not a
    /// wait that ends.
    struct End {
        out: Arc<Pipe>,
        inn: Arc<Pipe>,
    }

    impl End {
        /// The two ends of one connection, and its two pipes: to the server, to the client.
        fn pair() -> (Self, Self, Arc<Pipe>, Arc<Pipe>) {
            let (to_server, to_client) = (Pipe::new(), Pipe::new());
            let end = |out: &Arc<Pipe>, inn: &Arc<Pipe>| End {
                out: Arc::clone(out),
                inn: Arc::clone(inn),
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
        type Error = Infallible;
        type Carried = wz_runtime_coop::erased_socket::Present;

        const WRITES_NOW: bool = true;

        fn ends(&self) -> StreamEnds<'_> {
            let end = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: end,
                peer: end,
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Infallible> {
            let mut way = self.out.way.lock();
            let n = way.room.saturating_sub(way.bytes.len()).min(bytes.len());
            way.bytes.extend(&bytes[..n]);
            drop(way);
            if n > 0 {
                self.out.changed.notify_all();
            }
            Ok(n)
        }

        fn wait_readable(&self, _timeout_ms: c_int) {
            drop(self.inn.once(|way| !way.bytes.is_empty()));
        }

        fn wait_writable(&self, _timeout_us: u64) -> (bool, u64) {
            drop(self.out.once(|way| way.bytes.len() < way.room));
            (true, 0)
        }

        fn try_read_by(
            &self,
            _right: wz_runtime_coop::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<usize>, Infallible> {
            let mut way = self.inn.way.lock();
            let n = buf.len().min(way.bytes.len());
            if n == 0 {
                return Ok(None);
            }
            for (slot, byte) in buf.iter_mut().zip(way.bytes.drain(..n)) {
                *slot = byte;
            }
            drop(way);
            self.inn.changed.notify_all();
            Ok(Some(n))
        }

        fn shutdown(&self) {}
    }

    fn identity(subject: &CStr) -> &'static Identity {
        Box::leak(Box::new(Identity::generate(subject).expect("an identity")))
    }

    /// A stream over `end` whose pinned handshake is to be made as `role`, proving `own`.
    fn handshaking(end: End, role: Role, own: &'static Identity) -> TlsStream<End> {
        let channel = Policy::Pinned(own).channel(role, None).expect("a session");
        TlsStream::handshaking(end, channel, true)
    }

    /// The identities of a client and of a server.
    fn identities() -> (&'static Identity, &'static Identity) {
        (identity(c"CN=wz-client"), identity(c"CN=wz-server"))
    }

    /// The two ends' streams, pinned, their handshake carried by their own turns over the pipes,
    /// each turn ending in the peer it learned once its handshake is done.
    fn opened(
        (client, server): (End, End),
        (client_id, server_id): (&'static Identity, &'static Identity),
    ) -> (TlsStream<End>, TlsStream<End>) {
        let mut client = handshaking(client, Role::Client, client_id);
        let mut server = handshaking(server, Role::Server, server_id);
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

    /// The right to read a stream one thread of a test reads, its writers beside it on others.
    fn own() -> wz_runtime_coop::read_right::ReadRight<'static> {
        // SAFETY: the caller is the stream's one reader, for the one call the right is lent to.
        unsafe { wz_runtime_coop::read_right::ReadRight::of_one_socket() }
    }

    /// Run `body`, which one thread makes: with the model checker as its simulation, where a wait
    /// on a pipe nobody else moves is a deadlock it names, and without it as it is, where that wait
    /// never ends. A test takes the library's guard before it, so a body that fails keeps no other
    /// test waiting.
    fn on_the_models_clock(body: impl FnOnce() + Send + 'static) {
        #[cfg(feature = "model")]
        wz_host_sync::model::simulate(body);
        #[cfg(not(feature = "model"))]
        body();
    }

    /// What `stream` has to read now.
    fn read_now(stream: &TlsStream<End>) -> Vec<u8> {
        let mut got = Vec::new();
        let mut buf = [0u8; 512];
        while let Some(n) = stream.try_read_by(own(), &mut buf).expect("a read") {
            got.extend_from_slice(&buf[..n]);
        }
        got
    }

    /// A write the stream below had no room for answers that it took nothing, the session keeping
    /// the record it began; a write handed fewer bytes than that record's is refused, and the next
    /// handed the same bytes and more finishes the record and goes on, so the peer reads each byte
    /// once. CONTROL: with room the stream takes a write whole. Turned red by a write made again
    /// with the bytes it is handed rather than the length the session began (`Sealing::again`:
    /// the repeat counted as written, the bytes behind the record lost), or by a write that counts
    /// a record before it reached the stream below.
    #[test]
    fn a_write_the_stream_had_no_room_for_is_finished_by_the_next_with_the_same_bytes() {
        let _library = crate::tests::library();
        on_the_models_clock(|| {
            let (client_end, server_end, to_server, _) = End::pair();
            let (client, server) = opened((client_end, server_end), identities());
            assert_eq!(
                client.write(b"control"),
                Ok(7),
                "CONTROL: a stream with room takes it whole"
            );
            assert_eq!(read_now(&server), b"control");

            to_server.hold(0);
            let first: Vec<u8> = (0..100u8).collect();
            assert_eq!(
                client.write(&first),
                Ok(0),
                "no room: nothing reached the stream below"
            );
            to_server.hold(usize::MAX);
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
            assert_eq!(
                read_now(&server),
                longer,
                "the peer reads each byte once, in order"
            );
        });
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

        fn accept(&self, into: &mut Option<End>) -> Taken {
            match self.0.borrow_mut().take() {
                Some(end) => {
                    *into = Some(end);
                    Taken::Link
                }
                None => Taken::Nothing,
            }
        }
    }

    fn never() -> u64 {
        0
    }

    /// A dial whose policy makes no session (a client chain policy with no roots) is refused as
    /// the image's to change before it connects, waiting or begun. Turned red by a dial that
    /// connects before its policy has made the session (`MbedPolicy::open`).
    #[test]
    fn a_dial_whose_policy_makes_no_session_never_connects() {
        let _library = crate::tests::library();
        static DIALLED: AtomicUsize = AtomicUsize::new(0);
        let dial = TlsDial::chain(
            Counted(&DIALLED),
            ChainTrust {
                identity: None,
                roots: None,
                mutual: false,
                verify_name: false,
            },
        );
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        assert_eq!(dial.dial(to).err(), Some(LinkOpenError::Unsupported));
        assert_eq!(
            dial.dial_started(to).err(),
            Some(LinkOpenError::Unsupported)
        );
        assert_eq!(DIALLED.load(Ordering::SeqCst), 0, "nothing was connected");
    }

    /// A handshake under way whose flight the stream below had no room for waits for room on its
    /// stream as well as for input, and only while that flight waits. CONTROL: waiting for the
    /// client's hello, it waits for input alone. Turned red by a listener that answers it waits
    /// for input alone (`TlsListener::waits_for_room` reading no `Pending::want`), one that
    /// keeps no want from the handshake's turn (`Pending::want` left as `Want::Read`), or a turn
    /// that waits for the peer with its flight left unsent (`MbedChannel::handshake` answering
    /// `Want::Read` while the session holds bytes the stream below did not take).
    #[test]
    fn a_handshake_whose_flight_finds_no_room_waits_for_room() {
        let _library = crate::tests::library();
        on_the_models_clock(|| {
            let (client_end, server_end, _, to_client) = End::pair();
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
            assert!(listener.accepted().expect("the handshake begins").is_none());
            assert!(
                !listener.waits_for_room(),
                "CONTROL: it waits for the client's hello"
            );
            to_client.hold(0);
            let mut client = handshaking(client_end, Role::Client, identity(c"CN=wz-client"));
            assert!(!client.connected().expect("the client's hello is sent"));
            assert!(listener
                .accepted()
                .expect("the handshake goes on")
                .is_none());
            assert!(listener.waits_for_room(), "its flight found no room");
            to_client.hold(usize::MAX);
            assert!(listener
                .accepted()
                .expect("the handshake goes on")
                .is_none());
            assert!(
                !listener.waits_for_room(),
                "the flight went: it waits for the client's"
            );
        });
    }

    /// A stream that two threads reach at once, searched under every schedule of the threads up to
    /// the model checker's bound.
    #[cfg(feature = "model")]
    mod searches {
        use super::*;
        use wz_host_sync::model;

        /// The most bytes the direction to the server holds in a scenario where a write waits for
        /// room: less than the record of `SENT`.
        const ROOM: usize = 64;
        const SENT: &[u8] = &[0xa5; 80];

        /// The two streams of one connection, opened once and lent to the threads of every run: a
        /// handshake is one thread's work, which adds no schedule and costs each run far more than
        /// what is searched. A run leaves nothing in the pipes, so each starts from the same one.
        struct Opened {
            client: TlsStream<End>,
            server: TlsStream<End>,
        }

        impl Opened {
            fn client(&self) -> &TlsStream<End> {
                &self.client
            }

            fn server(&self) -> &TlsStream<End> {
                &self.server
            }
        }

        // SAFETY: a run's threads reach a stream as a link's read and a send on it do, one reading
        // and one writing: the session through its lock (`SessionCell`), and the ends' pipes
        // through their own. One run ends before the next starts.
        unsafe impl Send for Opened {}
        // SAFETY: as `Send`.
        unsafe impl Sync for Opened {}

        /// A connection whose direction to the server holds at most `room` bytes once its handshake
        /// is done.
        fn connection(room: usize) -> Opened {
            let (client_end, server_end, to_server, _) = End::pair();
            let (client, server) = opened((client_end, server_end), identities());
            to_server.hold(room);
            Opened { client, server }
        }

        /// `len` bytes read off `stream`, waiting for them as a link's receive does.
        fn read_exactly(stream: &TlsStream<End>, len: usize) -> Vec<u8> {
            let mut got = Vec::with_capacity(len);
            while got.len() < len {
                let mut buf = [0u8; 128];
                match stream.try_read_by(own(), &mut buf).expect("a read") {
                    Some(n) => got.extend_from_slice(&buf[..n]),
                    None => stream.wait_readable(10),
                }
            }
            got
        }

        /// A write made beside a read (the engine's read task reading the stream below while the
        /// program publishes on another thread) carries every byte in every schedule of the two,
        /// and the read ends as alone. Turned red by a session reached by both at once
        /// (`SessionCell::with` taking no lock), or by a read that waits for the peer while it
        /// holds the session, which the write then waits for in turn.
        #[test]
        fn a_write_beside_a_read_carries_every_byte() {
            let _library = crate::tests::library();
            let ends = connection(usize::MAX);
            model::check(move || {
                let (read, written) = model::scope(|scope| {
                    let reader = scope.spawn(|| {
                        let mut buf = [0u8; 64];
                        ends.client().try_read_by(own(), &mut buf)
                    });
                    let written = ends.client().write(SENT);
                    (reader.join(), written)
                });
                assert_eq!(written, Ok(SENT.len()), "the write carried every byte");
                assert_eq!(read, Ok(None), "the peer sent nothing to read");
                assert_eq!(read_now(ends.server()), SENT);
            });
        }

        /// A write that finds no room below leaves the session to the read beside it: the peer takes
        /// what the client writes only once the client has read what the peer wrote, as two ends
        /// that fill each other's stream at once do, over a direction that holds less than one
        /// record, and in every schedule both calls finish and each byte is read once. A write holds
        /// the session only across a call on the stream below that does not wait, and waits for
        /// room outside it. Turned red by a write that holds the session while it waits for room on
        /// the stream below: the read then waits for the write, which waits for the peer, which
        /// waits for the read, and the search names the deadlock.
        #[test]
        fn a_write_that_waits_for_room_leaves_the_session_to_the_read_beside_it() {
            let _library = crate::tests::library();
            let ends = connection(ROOM);
            let back: Vec<u8> = (0..80).collect();
            model::check(move || {
                ends.server().write_all(&back).expect("the server's write");
                let (at_client, at_server) = model::scope(|scope| {
                    let writer = scope.spawn(|| ends.client().write_all(SENT));
                    let at_client = read_exactly(ends.client(), back.len());
                    let at_server = read_exactly(ends.server(), SENT.len());
                    writer.join().expect("the client's write");
                    (at_client, at_server)
                });
                assert_eq!(at_client, back, "each byte once, in order");
                assert_eq!(at_server, SENT, "each byte once, in order");
            });
        }
    }
}
