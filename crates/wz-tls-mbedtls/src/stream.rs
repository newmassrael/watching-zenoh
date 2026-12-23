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
//!   ([`ChainTrust`]), as a zenoh router's and a zenoh-pico `tls/` link's does. The peer's zid
//!   is not derived from its key (a router's is its own), so the stream offers no credential zid
//!   and the session takes the zid the peer states; the chain was the proof.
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
use core::net::SocketAddr;

use wz_runtime_coop::locator_text::HOST_NAME_MAX;
use wz_runtime_coop::stream_link::{DialPeer, StreamDial, StreamListen};
use wz_runtime_coop::tls_stream::{self as tls, ChannelError, ChannelPolicy, DialName, Refused};
pub use wz_runtime_coop::tls_stream::{AcceptBudget, AcceptTimer, ClockedAccept, HandshakeBudget};
use wz_runtime_coop::tls_stream::{SealedChannel, Transport};
use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(feature = "psk")]
use crate::channel::Psk;
use crate::channel::{
    Answer, AnyTransport, Identity, Role, ServerName, Session, Step, TlsError, Trust, Zid,
};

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
    fn write(&mut self, io: &dyn Transport, bytes: &[u8]) -> Result<usize, TlsError> {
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

/// A value of the library's counted by what uses it: each policy made of it holds it, and each
/// session that reads it, so it ends with the last of them. A program that keeps a value for its
/// life lends it (`&'static`) and counts nothing, as every program of one thread does.
#[cfg(all(feature = "host-lock", feature = "alloc"))]
pub type Shared<T> = Arc<dyn AsRef<T> + Send + Sync>;

/// How a policy has a value its sessions read: a program's own, lent for its life, or a counted
/// one.
enum Hold<T: 'static> {
    Lent(&'static T),
    #[cfg(all(feature = "host-lock", feature = "alloc"))]
    Counted(Shared<T>),
}

impl<T> Clone for Hold<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Lent(value) => Self::Lent(value),
            #[cfg(all(feature = "host-lock", feature = "alloc"))]
            Self::Counted(value) => Self::Counted(Arc::clone(value)),
        }
    }
}

impl<T> Hold<T> {
    /// A count of the value for a user of its own, where it is counted.
    #[cfg(all(feature = "host-lock", feature = "alloc"))]
    fn counted(&self) -> Option<Shared<T>> {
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
            Self::Lent(value) => value,
            #[cfg(all(feature = "host-lock", feature = "alloc"))]
            Self::Counted(value) => {
                let value: &T = (**value).as_ref();
                // SAFETY: the value lies in the block the count holds, which stays where it is
                // and is reached by no exclusive borrow for as long as a hold is there, and the
                // caller keeps one past the last use.
                unsafe { &*core::ptr::from_ref(value) }
            }
        }
    }
}

/// One Mbed TLS session: the channel a [`TlsStream`] runs over.
pub struct MbedChannel {
    state: SessionCell<Sealing>,
    /// The count of the identity the session presents, which the session reads until it is freed:
    /// declared after it, so dropped after it.
    #[cfg(all(feature = "host-lock", feature = "alloc"))]
    _presented: Option<Shared<Identity>>,
}

impl SealedChannel for MbedChannel {
    type Error = TlsError;

    // Done only once the last flight has reached the stream below: the library sends what it holds
    // before each step, and the step that ends the handshake sends nothing
    // (`vendor/mbedtls/library/ssl_tls.c` @ `static int ssl_prepare_handshake_step(`).
    fn handshake(&self, io: &dyn Transport) -> Result<Step<()>, TlsError> {
        self.state.call(|state| state.session.handshake(io))
    }

    fn write(&self, io: &dyn Transport, bytes: &[u8]) -> Result<usize, TlsError> {
        self.state.call(|state| state.write(io, bytes))
    }

    fn read(&self, io: &dyn Transport, buf: &mut [u8]) -> Result<Step<usize>, TlsError> {
        self.state.call(|state| state.session.read(io, buf))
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
    fn close_notify(&self, io: &dyn Transport) {
        let _ = self.state.with(|state| state.session.close_notify(io));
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
/// `I` is how the end's identity is had: lent for the program, or counted (`Shared`).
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
#[derive(Clone)]
enum Policy {
    Pinned(&'static Identity),
    Chain(ChainTrust<Hold<Identity>>),
    #[cfg(feature = "psk")]
    Psk(Hold<Psk>),
}

impl Policy {
    /// The channel of a session of `role`, for a dial of the server `name` when it is the client.
    fn channel(&self, role: Role, name: Option<DialName<'_>>) -> Result<MbedChannel, TlsError> {
        let host;
        #[cfg(all(feature = "host-lock", feature = "alloc"))]
        let mut presented = None;
        let answer = match self {
            Policy::Pinned(identity) => Answer::Zid(identity),
            // No name is sent or checked: no certificate is read.
            #[cfg(feature = "psk")]
            // SAFETY: the session takes the key's bytes as it opens and borrows nothing of them,
            // and this policy holds the key across that call.
            Policy::Psk(psk) => Answer::Psk(unsafe { psk.value() }),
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

/// What makes an Mbed TLS session for a dial or an accept: who the peer must be.
#[derive(Clone)]
pub struct MbedPolicy {
    policy: Policy,
}

impl MbedPolicy {
    const fn of(policy: Policy) -> Self {
        Self { policy }
    }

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

    /// [`Self::chain`] of an identity counted by the policy and each of its sessions.
    #[cfg(all(feature = "host-lock", feature = "alloc"))]
    pub fn chain_counted(trust: ChainTrust<Shared<Identity>>) -> Self {
        Self::of(Policy::Chain(ChainTrust {
            identity: trust.identity.map(Hold::Counted),
            roots: trust.roots,
            mutual: trust.mutual,
            verify_name: trust.verify_name,
        }))
    }

    /// The policy whose ends prove the pre-shared key `psk`.
    #[cfg(feature = "psk")]
    pub const fn psk(psk: &'static Psk) -> Self {
        Self::of(Policy::Psk(Hold::Lent(psk)))
    }

    /// [`Self::psk`] of a key counted by the policy.
    #[cfg(all(feature = "psk", feature = "host-lock", feature = "alloc"))]
    pub fn psk_counted(psk: Shared<Psk>) -> Self {
        Self::of(Policy::Psk(Hold::Counted(psk)))
    }
}

impl ChannelPolicy for MbedPolicy {
    type Channel = MbedChannel;

    // The policy first: one that cannot make a session never connects.
    fn open(
        &self,
        role: Role,
        name: Option<DialName<'_>>,
    ) -> Result<MbedChannel, Refused<TlsError>> {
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
    /// is, or else by `to`'s address. A dial waited for makes its handshake here, held to the
    /// [`HandshakeBudget`]; one left under way completes it as it is asked.
    fn dial_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
        wait: Option<u64>,
    ) -> Result<Self::Stream, LinkOpenError> {
        self.0.dial_for(to, peer, wait)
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
    use wz_runtime_coop::stream_link::{StreamEnds, StreamSocket, Taken};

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

        fn try_read_by(
            &self,
            _right: wz_runtime_coop::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<usize>, Stalled> {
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
    // one writing: the session through its lock (`SessionCell`), and the ends' pipes and hold
    // through their own locks.
    unsafe impl Send for Lent<'_> {}
    // SAFETY: as `Send`.
    unsafe impl Sync for Lent<'_> {}

    fn identity(subject: &CStr) -> &'static Identity {
        Box::leak(Box::new(Identity::generate(subject).expect("an identity")))
    }

    /// A stream over `end` whose pinned handshake is to be made as `role`, with an identity of
    /// `subject`.
    fn handshaking(end: End, role: Role, subject: &CStr) -> TlsStream<End> {
        let channel = Policy::Pinned(identity(subject))
            .channel(role, None)
            .expect("a session");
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

    /// The right to read a stream one thread of a test reads, its writers beside it on others.
    fn own() -> wz_runtime_coop::read_right::ReadRight<'static> {
        // SAFETY: the caller is the stream's one reader, for the one call the right is lent to.
        unsafe { wz_runtime_coop::read_right::ReadRight::of_one_socket() }
    }

    /// `len` bytes read off `stream`, waiting for them as a link's receive does.
    fn read_exactly(
        stream: &TlsStream<End>,
        len: usize,
    ) -> Result<Vec<u8>, TlsStreamError<Stalled>> {
        let mut got = Vec::with_capacity(len);
        let mut buf = [0u8; 512];
        while got.len() < len {
            match stream.try_read_by(own(), &mut buf)? {
                Some(0) => break,
                Some(n) => got.extend_from_slice(&buf[..n]),
                None => stream.wait_readable(10),
            }
        }
        Ok(got)
    }

    /// A write made while a read is in its call on the socket (the engine's read task reading the
    /// stream below while the program publishes on another thread) carries every byte once that
    /// call returns, and the read ends alone: the session is held across the read's call on the
    /// stream below, which never waits for the peer, and let go when it returns. The read is held
    /// in its socket until the write has begun. Turned red by a read that keeps the session past
    /// its call on the socket, where the write never finishes, or one whose call the write's
    /// bytes reach.
    #[test]
    fn a_write_beside_a_read_in_its_socket_call_finishes_once_that_call_returns() {
        const SENT: &[u8] = b"a publish beside the read";
        let _library = crate::tests::library();
        let (client_end, server_end, ..) = End::pair(Duration::from_secs(60));
        let (client, server) = opened(client_end, server_end);
        let (begun_tx, begun) = sync_channel(1);
        let (let_go, let_go_rx) = sync_channel(1);
        *client.below().hold.lock().expect("the hold") = Some((begun_tx, let_go_rx));
        let lent = Lent(&client);
        let (read, written) = std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut buf = [0u8; 64];
                lent.stream().try_read_by(own(), &mut buf)
            });
            begun.recv().expect("the read reaches its socket");
            let writer = scope.spawn(|| lent.stream().write(SENT));
            let_go.send(()).expect("the read is let go");
            (
                reader.join().expect("the read's thread"),
                writer.join().expect("the write's thread"),
            )
        });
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
    /// thread that reads (each end's publisher beside its read task), over pipes of 64 bytes: both
    /// writes finish and each end reads every byte the other wrote, in order.
    /// A write holds the session only across a call on the stream below that does not wait, and
    /// waits for room outside it, so the read beside it opens what came meanwhile and makes the
    /// other end's room. Turned red by a write that holds the session while it waits for room on
    /// the stream below: each end's read then waits for its own write, which waits for the other
    /// end's read, and the guard ends both writes failed.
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
    /// with the bytes it is handed rather than the length the session began (`Sealing::again`:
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
        assert!(listener.accepted().expect("the handshake begins").is_none());
        assert!(
            !listener.waits_for_room(),
            "CONTROL: it waits for the client's hello"
        );
        to_client.room.store(0, Ordering::SeqCst);
        let mut client = handshaking(client_end, Role::Client, c"CN=wz-client");
        assert!(!client.connected().expect("the client's hello is sent"));
        assert!(listener
            .accepted()
            .expect("the handshake goes on")
            .is_none());
        assert!(listener.waits_for_room(), "its flight found no room");
        to_client.room.store(usize::MAX, Ordering::SeqCst);
        assert!(listener
            .accepted()
            .expect("the handshake goes on")
            .is_none());
        assert!(
            !listener.waits_for_room(),
            "the flight went: it waits for the client's"
        );
    }
}
