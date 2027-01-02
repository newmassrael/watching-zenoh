// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `tls/` link of the cooperative engine on a host (step T4 of L6 in
//! `docs/capi-pico-on-coop-engine.md`): a secure channel made from the PEM material a C ABI's
//! config resolved ([`CapiTlsConfig`]) and handed to a stack as its `tls/` dial, over the stream
//! the runtime holds for every channel (`wz_runtime_coop::tls_stream`).
//!
//! What a library adds is a [`HostChannel`]: how it starts, how it makes an identity once for the
//! sessions open with it (`shared`) and a set of roots once for the program, the policy a chain-verified
//! dial or listener opens its sessions under, and how the time of each handshake reaches the
//! roots. Which endpoint is dialled or listened on with which material, and what a role the config
//! gives no material for answers, is written once here.
//!
//! A dial and a listen present different material in one pico program (`connect_*` and `listen_*`
//! keys), and a policy holds one identity, so the value holds a dial for each role.

use core::convert::Infallible;
use core::fmt::{Debug, Display};
use core::mem::MaybeUninit;
use core::net::SocketAddr;

use alloc::string::String;
use alloc::vec::Vec;

use wz_platform::secret_bytes::SecretBytes;
#[cfg(feature = "link-tls-psk")]
use wz_platform::tls_material::TlsPsk;
use wz_platform::tls_material::{CapiTlsConfig, EndpointTls, SessionDial, SessionTls, TlsRole};
use wz_runtime_coop::session_drive::WaitOn;
#[cfg(feature = "link-expiry")]
use wz_runtime_coop::stream_link::WallClock;
use wz_runtime_coop::stream_link::{DialPeer, StreamDial, StreamListen, Taken};
use wz_runtime_coop::tls_stream::{ChannelPolicy, ClockedAccept, TlsDial, TlsListener, TlsStream};
use wz_runtime_coop::ClockSource;
use wz_session_core::bounded::{heap_text_copy, push_heap_row};
use wz_session_core::transport_refusal::LinkOpenError;

// The `dtls/` link, of Mbed TLS's datagram sessions under its endpoint's pre-shared key.
#[cfg(feature = "link-dtls")]
pub mod dtls;
#[cfg(feature = "tls-mbedtls")]
mod mbedtls;
#[cfg(all(windows, feature = "tls-mbedtls"))]
pub(crate) use mbedtls::let_go_at_unload;
#[cfg(feature = "tls-mbedtls")]
pub use mbedtls::{
    arena_for, place_arena, provide_arena, release_arena, ArenaRefused, ArenaSource, MbedTls,
    UnreadMaterial, HOST_ARENA, HOST_ROOM,
};
/// The base64 decoder of the Mbed TLS the channel runs, for the edge that reads a config's
/// base64-wrapped material: a build with this channel carries no other.
#[cfg(feature = "tls-mbedtls")]
pub use wz_tls_mbedtls::channel::decode_base64;
/// The SHA-256 of the Mbed TLS the channel runs, which a session's cookie key is drawn with
/// (`CookieKey::draw_hashed_by`): a build with this channel carries no other compression for it.
#[cfg(feature = "tls-mbedtls")]
pub use wz_tls_mbedtls::sha256::sha256_two;
#[cfg(feature = "tls-rustls")]
mod rustls;
#[cfg(feature = "tls-rustls")]
pub use rustls::RustlsTls;
mod shared;
/// What a rustls channel's material error ([`HostTlsError::Material`]) says, for a caller that
/// words it as its original does.
#[cfg(feature = "tls-rustls")]
pub use wz_tls_rustls::{MaterialCause, MaterialError, MaterialPart, PemError};

/// The channel a [`HostTls`] names when it is not told one: Mbed TLS where the build has it,
/// else rustls.
#[cfg(feature = "tls-mbedtls")]
pub type DefaultChannel = MbedTls;
/// The channel a [`HostTls`] names when it is not told one: rustls, the build's one.
#[cfg(all(feature = "tls-rustls", not(feature = "tls-mbedtls")))]
pub type DefaultChannel = RustlsTls;

/// The wall clock a link of `config` reads its peer's expiry against, for a config that closes its
/// links at it (`CapiTlsConfig::close_link_on_expiration`): the host's, which each channel verifies
/// its certificates' dates on. None for a config that does not, whose links keep no date.
#[cfg(feature = "link-expiry")]
fn expiry_clock(config: &CapiTlsConfig) -> Option<WallClock> {
    let host: WallClock = wz_host_sync::wall_clock;
    config.close_link_on_expiration.then_some(host)
}

/// Why a [`HostTls`] could not be made: `E` the library's error, `M` why a PEM made nothing where
/// the library says so apart from `E` ([`HostChannel::Material`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostTlsError<E, M = Infallible> {
    /// The config states material that cannot make a channel, for this reason.
    Config(&'static str),
    /// The library refused the material or could not start.
    Tls(E),
    /// A PEM of the material made nothing, which PEM and why as the library's reader found it.
    Material(M),
    /// The heap had no room for what the channel is made of beside the library's own.
    NoMemory,
}

impl<E: wz_runtime_coop::tls_stream::ChannelError, M> HostTlsError<E, M> {
    /// Whether the library refused for want of memory, its arena's own included, and not over the
    /// material: the same config may open once there is room.
    pub fn is_out_of_memory(&self) -> bool {
        match self {
            Self::Tls(refused) => refused.link_open() == LinkOpenError::Exhausted,
            Self::NoMemory => true,
            Self::Config(_) | Self::Material(_) => false,
        }
    }
}

impl<E: Debug, M: Display> Display for HostTlsError<E, M> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Config(why) => write!(f, "tls config: {why}"),
            Self::Tls(e) => write!(f, "tls library: {e:?}"),
            Self::Material(m) => write!(f, "tls material: {m}"),
            Self::NoMemory => f.write_str("the heap has no room for the tls material"),
        }
    }
}

impl<E: Debug, M: Debug + Display> core::error::Error for HostTlsError<E, M> {}

impl<E, M> From<E> for HostTlsError<E, M> {
    fn from(e: E) -> Self {
        Self::Tls(e)
    }
}

/// What a PEM of a config's material does not hold, as [`HostChannel::roots_fault`] and
/// [`HostChannel::pair_fault`] tell it of a channel refused over the whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PemFault {
    /// A certificate the library reads.
    NoCertificate,
    /// A private key the library reads.
    NoKey,
    /// The private key of the chain's first certificate: the key is another's.
    NotAPair,
    /// A chain a handshake can present.
    Unpresentable,
}

/// The fault of a PEM of the channel `H`'s material, and the refusal it was found by.
type Fault<H> = (PemFault, ChannelError<H>);

/// Why the secure links of a session that read their material where each is made could not be made:
/// `refused`, and whose material it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkRefused<R> {
    /// The row, among the endpoints the session listens on, of the one whose own material makes no
    /// listener; `None` for the session's own.
    pub listener: Option<usize>,
    /// Why.
    pub refused: R,
}

impl<R> LinkRefused<R> {
    /// The refusal of the session's own material.
    pub(crate) const fn session(refused: R) -> Self {
        Self {
            listener: None,
            refused,
        }
    }
}

/// What the channel `H` refuses its material or its start with.
type ChannelError<H> = HostTlsError<<H as HostChannel>::Error, <H as HostChannel>::Material>;

/// A library a host's `tls/` link is sealed by.
pub trait HostChannel: 'static {
    /// Why the library refused material or could not start.
    type Error: wz_runtime_coop::tls_stream::ChannelError;
    /// Why a PEM of the material made nothing, where the library tells it apart from [`Self::Error`]
    /// (which PEM and its reader's own error), so that a caller can say what its original says of
    /// it; `Infallible` for a library that does not.
    type Material: Debug + Display;
    /// A count of a certificate chain and its key, as the library holds them: what a policy and
    /// each of its sessions keep, and what ends with the last of them.
    type Identity: 'static;
    /// The roots a peer's chain verifies against, as the library holds them.
    type Roots: Sync + 'static;
    /// The policy a chain-verified dial or listener opens its sessions under.
    type Policy: ChannelPolicy + Clone + 'static;

    /// Start the library, once for the process; a later call answers the first's result.
    fn start() -> Result<(), Self::Error>;

    /// The identity made from the PEM `chain` and `key`: the one a session open with that pair
    /// holds, or else one made now, which is wiped with the last session that holds it.
    fn identity(chain: &[u8], key: &SecretBytes) -> Result<Self::Identity, ChannelError<Self>>;

    /// The roots made from the PEM bundle `roots`, made once for each distinct bundle and lent
    /// for the program.
    fn roots(roots: &[u8]) -> Result<&'static Self::Roots, ChannelError<Self>>;

    /// The roots a dial verifies a server against when its config names the PEM bundle `roots` and
    /// leaves a bundle that holds no certificate to the library (`CapiTlsConfig::refuse_empty_roots`
    /// off): those of [`Self::roots`], unless the library seeds a dial with public authorities and
    /// takes such a bundle for those alone, as zenoh's dial does.
    fn dial_roots(roots: &[u8]) -> Result<&'static Self::Roots, ChannelError<Self>> {
        Self::roots(roots)
    }

    /// The roots a dial verifies a server against when its config names none: `None` for a
    /// library that trusts only what a config names, so such a dial is refused.
    fn public_roots() -> Result<Option<&'static Self::Roots>, ChannelError<Self>>;

    /// What the PEM bundle `roots` lacks to make roots of, `None` where it is not at fault: read
    /// anew and kept nowhere, for a caller that names which PEM of a refused material it was. One
    /// that holds no certificate is at fault where the caller `refuses_empty`, or the library does.
    fn roots_fault(roots: &[u8], refuses_empty: bool) -> Option<Fault<Self>>;

    /// What the PEM `chain` and `key` lack to make an identity of, as [`Self::roots_fault`].
    fn pair_fault(chain: &[u8], key: &SecretBytes) -> Option<Fault<Self>>;

    /// The chain-verified policy that presents `identity` and verifies the peer against `roots`:
    /// under `mutual` both ends present a chain, and a dialer under `verify_name` checks the
    /// server's name. A mutual policy missing a half refuses every session it is asked for. A
    /// library that cannot verify as asked (rustls with no time to hold the dates to) refuses the
    /// policy.
    fn chain(
        identity: Option<Self::Identity>,
        roots: Option<&'static Self::Roots>,
        mutual: bool,
        verify_name: bool,
    ) -> Result<Self::Policy, ChannelError<Self>>;

    /// The policy whose two ends prove the pre-shared key `stated` in place of certificates
    /// (RFC 4279), on the versions of TLS it takes, its key shared and wiped as
    /// [`Self::identity`]'s is. A library with no such key exchange refuses it, as the default
    /// does: rustls has none.
    #[cfg(feature = "link-tls-psk")]
    fn psk(stated: &TlsPsk) -> Result<Self::Policy, ChannelError<Self>> {
        let _ = stated;
        Err(HostTlsError::Config(
            "this secure channel has no pre-shared key exchange",
        ))
    }

    /// State the time of a dial or an accept about to verify a chain against `roots`.
    fn state_the_time(roots: &'static Self::Roots);

    /// Why a listener ended a connection without a stream, for the node's event log: one of the
    /// `TLS_DROP_*` words and the channel's own code.
    #[cfg(feature = "event-ring")]
    fn drop_reason(error: wz_runtime_coop::tls_stream::PolicyError<Self::Policy>) -> (u64, u32);
}

/// The maker of `H`'s policy of a pre-shared key ([`HostChannel::psk`]), as a caller that carries
/// pre-shared keys hands it; `None` for one that carries none, whose endpoint that states a key is
/// refused. What the maker reaches is linked only into a program that hands one.
#[cfg(feature = "link-tls-psk")]
pub type PreSharedKeys<H> =
    Option<fn(&TlsPsk) -> Result<<H as HostChannel>::Policy, ChannelError<H>>>;
/// A build with no pre-shared keys has no maker to hand.
#[cfg(not(feature = "link-tls-psk"))]
pub type PreSharedKeys<H> = Option<core::marker::PhantomData<fn() -> H>>;

/// The policy of the key `psk` by `keys`, refused where the caller carries no pre-shared keys.
#[cfg(feature = "link-tls-psk")]
fn named_key<H: HostChannel>(
    keys: PreSharedKeys<H>,
    psk: &TlsPsk,
) -> Result<H::Policy, ChannelError<H>> {
    let make = keys.ok_or(HostTlsError::Config(
        "a pre-shared key is stated and the session names no pre-shared keys",
    ))?;
    make(psk)
}

/// Every key maker this build has: what a caller that does not choose its behaviours hands.
pub fn own_keys<H: HostChannel>() -> PreSharedKeys<H> {
    #[cfg(feature = "link-tls-psk")]
    return Some(H::psk);
    #[cfg(not(feature = "link-tls-psk"))]
    None
}

/// The `tls/` dial of a host stack: the secure channel `H` seals over the streams `D` connects,
/// under the material a config resolved.
///
/// A role the config gives no material for is not carried: a `tls/` listen without a certificate
/// chain and key, or a `tls/` dial without roots where the library has none of its own
/// ([`HostChannel::public_roots`]), is [`LinkOpenError::Unsupported`], as the tokio engine
/// reports it, and never a connection in the clear.
///
/// An inbound handshake is timed on `C`, the clock the sessions it serves run on, so a session
/// on a time base the program moves gives its peers the time that base says has passed.
///
/// An endpoint whose locator stated material of its own is dialled or listened on with that
/// material ([`Self::from_session`]), as zenoh-pico makes each link of its endpoint's keys merged
/// over the session's (`vendor/zenoh-pico/src/link/unicast/tls.c` @
/// `static _z_config_t _z_tls_merge_config(`). A dial and a listen find it by the endpoint the
/// stack is handed (`StreamDial::dial_for`, `StreamDial::listen_for`), the row of the session's that
/// holds it and its text, so two endpoints of one address, a host name and an address it resolves
/// to, two locators that differ only in their config, or two listeners asked for at port 0, each
/// take their own.
pub struct HostTls<D, C, H: HostChannel = DefaultChannel> {
    dialer: Option<TlsDial<D, H::Policy>>,
    dial_roots: Option<&'static H::Roots>,
    listener: Option<TlsDial<D, H::Policy, ClockedAccept<C>>>,
    listen_roots: Option<&'static H::Roots>,
    /// The dial of each endpoint that stated material of its own, by the endpoint's row and its
    /// text as the engine is handed it.
    own_dials: Vec<EndpointOwn<Option<OwnDial<D, H>>>>,
    /// The listener of each endpoint that stated material of its own, found as its dials are:
    /// `None` when that material has no certificate chain and key.
    own_listens: Vec<EndpointOwn<Option<OwnListen<D, C, H>>>>,
}

/// A dial of the channel `H` over the streams `D` connects.
type RoleDial<D, H> = TlsDial<D, <H as HostChannel>::Policy>;

/// The roots of the channel `H`, lent for the program.
type RootsOf<H> = &'static <H as HostChannel>::Roots;

/// A dialer's half of the channel and the roots it verifies the server against: none for a dial
/// of a pre-shared key, which verifies no chain.
type OwnDial<D, H> = (RoleDial<D, H>, Option<RootsOf<H>>);

/// The dial a config states and the roots it verifies against, each `None` without roots.
type DialHalf<D, H> = (Option<RoleDial<D, H>>, Option<RootsOf<H>>);

/// What the material one endpoint of the session's own stated for itself makes: how a `tls/`, a
/// `quic/` or a `dtls/` link, dialled or listened on, finds what is its endpoint's alone.
pub(crate) struct EndpointOwn<T> {
    /// The endpoint's row among those of its role.
    row: usize,
    /// The endpoint's text as the engine is handed it.
    endpoint: String,
    /// What its material makes, an absent half said by `T`, so a link of it is refused as it is
    /// made and never falls to the session's.
    made: T,
}

impl<T> EndpointOwn<T> {
    /// What the material of the endpoint `own` `made`, kept among those `held` of its role; `None`,
    /// and `made` let go of, where the heap has no room for it.
    // Out of line: what is made is moved once, to where it is kept.
    #[inline(never)]
    pub(crate) fn keep(held: &mut Vec<Self>, own: &EndpointTls, made: T) -> Option<()> {
        let endpoint = heap_text_copy(&own.endpoint)?;
        let row = own.row;
        push_heap_row(
            held,
            Self {
                row,
                endpoint,
                made,
            },
        )
        .ok()
    }

    /// What was made for the endpoint in `row` of its role's, whose text is `endpoint`: `None` for
    /// one that stated no material, and for a link no row of the session's holds. The address is
    /// no part of it: two listeners asked for at port 0 of one host share it.
    pub(crate) fn find<'a>(held: &'a [Self], endpoint: &str, row: Option<usize>) -> Option<&'a T> {
        held.iter()
            .find(|own| row == Some(own.row) && own.endpoint == endpoint)
            .map(|own| &own.made)
    }
}

/// The dial `made`, or none for one its material cannot make, `told` why: a dial refused as it is made
/// (`HostTls::from_config_at_link`). Want of memory says nothing of the material and refuses.
pub(crate) fn left_out<T: Default, E: wz_runtime_coop::tls_stream::ChannelError, M>(
    made: Result<T, HostTlsError<E, M>>,
    told: impl FnOnce(HostTlsError<E, M>),
) -> Result<T, HostTlsError<E, M>> {
    match made {
        Err(refused) if !refused.is_out_of_memory() => {
            told(refused);
            Ok(T::default())
        }
        made => made,
    }
}

/// A listener's half of the channel and the roots it verifies a client against.
type OwnListen<D, C, H> = (
    TlsDial<D, <H as HostChannel>::Policy, ClockedAccept<C>>,
    Option<&'static <H as HostChannel>::Roots>,
);

/// A dial of the channel `H` as the engine holds it, and the roots that dial verifies against.
type HeldDial<'a, D, H> = (&'a RoleDial<D, H>, Option<RootsOf<H>>);

/// Whether `config` states any material the library has to be started for.
fn has_material(config: &CapiTlsConfig) -> bool {
    #[cfg(feature = "link-tls-psk")]
    if config.psk.get().is_some() {
        return true;
    }
    config.root_ca_pem.is_some()
        || config.listen_cert_pem.is_some()
        || config.listen_key_pem.is_some()
}

/// Start the library `H`, once.
fn ensure_started<H: HostChannel>() -> Result<(), ChannelError<H>> {
    H::start().map_err(HostTlsError::Tls)
}

/// State the time of this dial or accept to the roots it verifies against.
fn state_the_time<H: HostChannel>(roots: Option<&'static H::Roots>) {
    if let Some(roots) = roots {
        H::state_the_time(roots);
    }
}

impl<D: StreamDial + Clone, C: ClockSource + Clone, H: HostChannel> HostTls<D, C, H>
where
    D::Stream: 'static,
{
    /// The dial over `inner`'s streams that `config` states. An inbound handshake that takes
    /// longer than `accept_timeout_ms` on `clock`, the sessions' clock, is dropped.
    ///
    /// A config with no TLS material makes a value that carries no `tls/` link.
    pub fn from_config(
        inner: D,
        config: &CapiTlsConfig,
        accept_timeout_ms: u64,
        clock: &C,
    ) -> Result<Self, ChannelError<H>> {
        let mut place = MaybeUninit::uninit();
        let (dial, keys) = (SessionDial::Stated, own_keys::<H>());
        Self::from_config_in(
            inner,
            config,
            dial,
            keys,
            accept_timeout_ms,
            clock,
            &mut place,
        )?;
        // SAFETY: written whole by the `Ok` above.
        Ok(unsafe { place.assume_init() })
    }

    /// [`Self::from_config`] written at `place`, where its maker keeps it, and answered there:
    /// nothing is written where it is refused. Whether a dial `config` cannot make refuses the
    /// value is `dial`'s, but where memory is why, which always does; one left out is told in the
    /// library's log, since the refusal of the dial itself says no more than that the value has none.
    fn from_config_in<'p>(
        inner: D,
        config: &CapiTlsConfig,
        dial: SessionDial,
        keys: PreSharedKeys<H>,
        accept_timeout_ms: u64,
        clock: &C,
        place: &'p mut MaybeUninit<Self>,
    ) -> Result<&'p mut Self, ChannelError<H>> {
        if has_material(config) {
            ensure_started::<H>()?;
        }
        let (dialer, dial_roots) = match dial {
            SessionDial::Stated => Self::dial_of(inner.clone(), config, keys)?,
            SessionDial::Found => {
                left_out(Self::dial_of(inner.clone(), config, keys), |refused| {
                    wz_session_core::diag_warn!("a tls/ dial is refused as it is made: {refused}");
                })?
            }
            SessionDial::Unread => (None, None),
        };
        let (listener, listen_roots) =
            Self::listen_of(inner, config, keys, accept_timeout_ms, clock)?
                .map_or((None, None), |(l, r)| (Some(l), r));
        Ok(place.write(Self {
            dialer,
            dial_roots,
            listener,
            listen_roots,
            own_dials: Vec::new(),
            own_listens: Vec::new(),
        }))
    }

    /// [`Self::from_config`] for links that read their material where each is made, as zenoh's
    /// TLS link reads it: a dial whose half the material cannot make, or one told `dials` is
    /// false because its files could not be read, leaves the value without a dial, so each
    /// `tls/` dial is refused as [`LinkOpenError::Unsupported`] when it is made and the value
    /// still is; a listener's half that cannot be made refuses the value, as it refuses
    /// upstream's listener where it is added. A dial is never made of other material in place of
    /// what could not be read.
    pub fn from_config_at_link(
        inner: D,
        config: &CapiTlsConfig,
        accept_timeout_ms: u64,
        clock: &C,
        dials: bool,
    ) -> Result<Self, ChannelError<H>> {
        let dial = if dials {
            SessionDial::Found
        } else {
            SessionDial::Unread
        };
        let mut place = MaybeUninit::uninit();
        let keys = own_keys::<H>();
        Self::from_config_in(
            inner,
            config,
            dial,
            keys,
            accept_timeout_ms,
            clock,
            &mut place,
        )?;
        // SAFETY: written whole by the `Ok` above.
        Ok(unsafe { place.assume_init() })
    }

    /// The dial and the listen of a session's material: [`Self::from_config`] of the session's
    /// own, but that a dial only a found node takes refuses that dial alone ([`SessionTls::dial`]),
    /// and, for each endpoint whose locator stated material of its own, the half of the
    /// channel its role uses, made of that material. An endpoint's material that cannot make its
    /// half refuses the value, as the session's does; a dial the edge read no file of leaves the
    /// endpoint without one ([`EndpointTls::dials`]); a listener is given the handshake time its
    /// endpoint states, or `accept_timeout_ms`; a listen whose text names no address this engine
    /// listens on is never asked for, and makes nothing.
    pub fn from_session(
        inner: D,
        tls: &SessionTls,
        accept_timeout_ms: u64,
        clock: &C,
    ) -> Result<Self, ChannelError<H>> {
        let mut place = MaybeUninit::uninit();
        let keys = own_keys::<H>();
        Self::from_session_in(inner, tls, keys, accept_timeout_ms, clock, &mut place)?;
        // SAFETY: written whole by the `Ok` above.
        Ok(unsafe { place.assume_init() })
    }

    /// [`Self::from_session`] written at `place`, where its maker keeps it, so no frame holds a
    /// copy of it on its way there: `Ok` once it lies there whole, and `Err` with nothing left
    /// there. A key an endpoint or the session states is made by `keys`.
    pub fn from_session_in(
        inner: D,
        tls: &SessionTls,
        keys: PreSharedKeys<H>,
        accept_timeout_ms: u64,
        clock: &C,
        place: &mut MaybeUninit<Self>,
    ) -> Result<(), ChannelError<H>> {
        let made = Self::from_config_in(
            inner.clone(),
            &tls.session,
            tls.dial,
            keys,
            accept_timeout_ms,
            clock,
            place,
        )?;
        if let Err(refused) =
            made.add_endpoints(inner, &tls.endpoints, keys, accept_timeout_ms, clock, false)
        {
            // SAFETY: written whole above, reached through nothing else, and read by nothing
            // after.
            unsafe { place.assume_init_drop() };
            return Err(refused.refused);
        }
        Ok(())
    }

    /// [`Self::from_session`] for links that read their material where each is made: the
    /// session's as [`Self::from_config_at_link`] makes it, told `dials`, and an endpoint's dial
    /// whose half its material cannot make left unmade, refused as it is made, as zenoh's link
    /// fails alone; a listener's half that cannot be made refuses the value, the refusal naming the
    /// endpoint whose own material it is.
    pub fn from_session_at_link(
        inner: D,
        tls: &SessionTls,
        accept_timeout_ms: u64,
        clock: &C,
        dials: bool,
    ) -> Result<Self, LinkRefused<ChannelError<H>>> {
        let mut made =
            Self::from_config_at_link(inner.clone(), &tls.session, accept_timeout_ms, clock, dials)
                .map_err(LinkRefused::session)?;
        let keys = own_keys::<H>();
        made.add_endpoints(inner, &tls.endpoints, keys, accept_timeout_ms, clock, true)?;
        Ok(made)
    }

    /// The dial or the listener of each of `endpoints` added to this value, as
    /// [`Self::from_session`] makes them, or [`Self::from_session_at_link`] where `at_link`.
    fn add_endpoints(
        &mut self,
        inner: D,
        endpoints: &[EndpointTls],
        keys: PreSharedKeys<H>,
        accept_timeout_ms: u64,
        clock: &C,
        at_link: bool,
    ) -> Result<(), LinkRefused<ChannelError<H>>> {
        for own in endpoints {
            // The material of an endpoint of another scheme is its own link's (`dtls::HostDtls`,
            // `crate::quic::HostQuic`): no `tls/` dial or listener takes it, as none of another
            // scheme's address would.
            #[cfg(any(feature = "link-dtls", feature = "quic"))]
            if !own.endpoint.starts_with("tls/") {
                continue;
            }
            if has_material(&own.tls) {
                ensure_started::<H>().map_err(LinkRefused::session)?;
            }
            match own.role {
                TlsRole::Dial => {
                    // An endpoint with no roots has no dial, as a session without them has none:
                    // its dial is refused, never made with another endpoint's roots. One of a
                    // pre-shared key has a dial and no roots.
                    let made = if !own.dials {
                        (None, None)
                    } else if at_link {
                        left_out(Self::dial_of(inner.clone(), &own.tls, keys), |_| ())
                            .map_err(LinkRefused::session)?
                    } else {
                        Self::dial_of(inner.clone(), &own.tls, keys)
                            .map_err(LinkRefused::session)?
                    };
                    let dial = match made {
                        (Some(dial), roots) => Some((dial, roots)),
                        (None, _) => None,
                    };
                    EndpointOwn::keep(&mut self.own_dials, own, dial)
                        .ok_or(HostTlsError::NoMemory)
                        .map_err(LinkRefused::session)?;
                }
                TlsRole::Listen => {
                    let timeout_ms = own.handshake_timeout_ms.unwrap_or(accept_timeout_ms);
                    let listen = Self::listen_of(inner.clone(), &own.tls, keys, timeout_ms, clock)
                        .map_err(|refused| LinkRefused {
                            listener: Some(own.row),
                            refused,
                        })?;
                    EndpointOwn::keep(&mut self.own_listens, own, listen)
                        .ok_or(HostTlsError::NoMemory)
                        .map_err(LinkRefused::session)?;
                }
            }
        }
        Ok(())
    }

    /// The dial `config` states and the roots it verifies against; none without roots.
    fn dial_of(
        inner: D,
        config: &CapiTlsConfig,
        keys: PreSharedKeys<H>,
    ) -> Result<DialHalf<D, H>, ChannelError<H>> {
        // A pre-shared key is the whole of the link's material: no chain is verified or
        // presented, so no roots are asked for.
        #[cfg(feature = "link-tls-psk")]
        if let Some(psk) = config.psk.get() {
            let dial = TlsDial::new(inner, named_key::<H>(keys, psk)?);
            return Ok((Some(dial), None));
        }
        #[cfg(not(feature = "link-tls-psk"))]
        let _ = keys;
        let mutual = config.require_client_auth;

        // The dial verifies the server against the roots the config names, or the library's own
        // when it names none; under mutual TLS it presents the `connect_*` pair, and a pair that
        // is not whole is not presented, which the channel refuses (a mutual policy missing its
        // identity never connects).
        let roots = match config.root_ca_pem.as_deref() {
            Some(bundle) if config.refuse_empty_roots => H::roots(bundle)?,
            Some(bundle) => H::dial_roots(bundle)?,
            None => match H::public_roots()? {
                Some(roots) => roots,
                None => return Ok((None, None)),
            },
        };
        let own = match config.client_auth_pair() {
            Some((chain, key)) if mutual => Some(H::identity(chain, key)?),
            _ => None,
        };
        let dial = TlsDial::new(
            inner,
            H::chain(own, Some(roots), mutual, config.verify_name_on_connect)?,
        );
        #[cfg(feature = "link-expiry")]
        let dial = dial.closing_at_expiry(expiry_clock(config));
        Ok((Some(dial), Some(roots)))
    }

    /// The listener `config` states and the roots it verifies a client against; `None` without
    /// a certificate chain and key.
    fn listen_of(
        inner: D,
        config: &CapiTlsConfig,
        keys: PreSharedKeys<H>,
        accept_timeout_ms: u64,
        clock: &C,
    ) -> Result<Option<OwnListen<D, C, H>>, ChannelError<H>> {
        // A listener of a pre-shared key presents no chain and verifies none.
        #[cfg(feature = "link-tls-psk")]
        if let Some(psk) = config.psk.get() {
            let dial = TlsDial::new(inner, named_key::<H>(keys, psk)?).with_accept(ClockedAccept {
                clock: clock.clone(),
                timeout_ms: accept_timeout_ms,
            });
            return Ok(Some((dial, None)));
        }
        #[cfg(not(feature = "link-tls-psk"))]
        let _ = keys;
        let mutual = config.require_client_auth;

        // The listen presents the `listen_*` pair; under mutual TLS it also requires a client
        // chain the roots vouch for.
        match (&config.listen_cert_pem, &config.listen_key_pem) {
            (None, None) => Ok(None),
            (Some(chain), Some(key)) => {
                let roots = match (mutual, config.root_ca_pem.as_deref()) {
                    (true, Some(bundle)) => Some(H::roots(bundle)?),
                    (true, None) => {
                        return Err(HostTlsError::Config(
                            "mutual TLS on a listener needs the roots that vouch for a client",
                        ))
                    }
                    (false, _) => None,
                };
                let dial = TlsDial::new(
                    inner,
                    H::chain(Some(H::identity(chain, key)?), roots, mutual, false)?,
                )
                .with_accept(ClockedAccept {
                    clock: clock.clone(),
                    timeout_ms: accept_timeout_ms,
                });
                #[cfg(feature = "link-expiry")]
                let dial = dial.closing_at_expiry(expiry_clock(config));
                Ok(Some((dial, roots)))
            }
            _ => Err(HostTlsError::Config(
                "a listener needs both its certificate chain and its key",
            )),
        }
    }

    /// The dial of a link of `peer`'s endpoint and the roots it verifies against: the endpoint's
    /// own when its locator stated material, the session's otherwise, and for a dial no row of the
    /// session's holds.
    fn material_of(&self, peer: DialPeer<'_>) -> Result<HeldDial<'_, D, H>, LinkOpenError> {
        if let Some(own) = EndpointOwn::find(&self.own_dials, peer.endpoint(), peer.row()) {
            let (dial, roots) = own.as_ref().ok_or(LinkOpenError::Unsupported)?;
            return Ok((dial, *roots));
        }
        let dialer = self.dialer.as_ref().ok_or(LinkOpenError::Unsupported)?;
        Ok((dialer, self.dial_roots))
    }

    /// Whether the config gave this value any `tls/` link to carry.
    pub fn carries_any(&self) -> bool {
        self.dialer.is_some()
            || self.listener.is_some()
            || self.own_dials.iter().any(|own| own.made.is_some())
            || self.own_listens.iter().any(|own| own.made.is_some())
    }

    /// The roots a dial verifies the server against, which the time of each dial is stated to;
    /// one set of roots is made for each distinct bundle, so two values made from the same bundle
    /// lend the same one.
    pub fn dial_roots(&self) -> Option<&'static H::Roots> {
        self.dial_roots
    }

    /// The roots a listener verifies a client against under mutual TLS, as [`Self::dial_roots`].
    pub fn listen_roots(&self) -> Option<&'static H::Roots> {
        self.listen_roots
    }
}

impl<D: StreamDial + Clone, C: ClockSource + Clone + 'static, H: HostChannel> StreamDial
    for HostTls<D, C, H>
where
    D::Stream: 'static,
{
    type Stream = TlsStream<D::Stream, <H::Policy as ChannelPolicy>::Channel>;
    type Listener = Timed<D, C, H>;

    fn dial(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        let (dialer, roots) = self.material_of(DialPeer::NONE)?;
        state_the_time::<H>(roots);
        dialer.dial(to)
    }

    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.dial_for(to, DialPeer::NONE)
    }

    // The roots are told the time when the dial begins: the chain is verified in
    // a handshake step of the same dial, moments later.
    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        let (dialer, roots) = self.material_of(peer)?;
        state_the_time::<H>(roots);
        dialer.dial_for(to, peer)
    }

    fn listen(&self, at: SocketAddr) -> Result<Timed<D, C, H>, LinkOpenError> {
        self.listen_for(at, "", None)
    }

    // The channel listens over its dial's port, sized by the endpoint as that dial sizes one.
    fn listen_for(
        &self,
        at: SocketAddr,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Timed<D, C, H>, LinkOpenError> {
        let (listener, roots) = match EndpointOwn::find(&self.own_listens, endpoint, row) {
            Some(own) => {
                let (listener, roots) = own.as_ref().ok_or(LinkOpenError::Unsupported)?;
                (listener, *roots)
            }
            None => (
                self.listener.as_ref().ok_or(LinkOpenError::Unsupported)?,
                self.listen_roots,
            ),
        };
        state_the_time::<H>(roots);
        let inner = listener.listen_counted_for(at, endpoint, row)?;
        Ok(Timed { inner, roots })
    }
}

/// A listener that states the time to its roots before each accept, so a client chain that
/// lapsed while the program ran is refused at its handshake, and that tells the library's log, and
/// the node's event log (`event-ring`), of each connection the channel took and ended without a
/// stream.
pub struct Timed<D: StreamDial, C, H: HostChannel>
where
    D::Stream: 'static,
{
    inner: TlsListener<D::Listener, H::Policy, ClockedAccept<C>>,
    roots: Option<&'static H::Roots>,
}

impl<D: StreamDial, C: ClockSource + Clone, H: HostChannel> StreamListen for Timed<D, C, H>
where
    D::Stream: 'static,
{
    type Stream = TlsStream<D::Stream, <H::Policy as ChannelPolicy>::Channel>;

    fn local(&self) -> SocketAddr {
        self.inner.local()
    }

    fn accept(&self, into: &mut Option<Self::Stream>) -> Taken {
        state_the_time::<H>(self.roots);
        let before = self.inner.dropped();
        let taken = self.inner.accept(into);
        if self.inner.dropped() != before {
            self.tell_drop();
        }
        taken
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.inner.input_wait()
    }

    fn asked_when_ready(&self) -> bool {
        self.inner.asked_when_ready()
    }

    fn waits_for_room(&self) -> bool {
        self.inner.waits_for_room()
    }
}

impl<D: StreamDial, C, H: HostChannel> Timed<D, C, H>
where
    D::Stream: 'static,
{
    /// Say why the connection the last accept dropped ended: at most one ends in an accept. A node
    /// with no memory for it is warned, as its own limit turned the peer away; any other end is the
    /// peer's, noted as zenoh-pico notes a failed handshake
    /// (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
    /// `_Z_INFO("TLS handshake failed with error %d", ret);`). One event of the log follows it, with
    /// the channel's own code ([`HostChannel::drop_reason`]); a drop with no error is a stall.
    #[cold]
    fn tell_drop(&self) {
        use wz_runtime_coop::tls_stream::ChannelError as _;
        use wz_session_core::diag::LINK_TARGET;

        let why = self.inner.last_drop();
        match why {
            None => wz_session_core::diag_info!(
                target: LINK_TARGET,
                "tls: a connection was dropped: its handshake did not end in its time"
            ),
            Some(error) if error.link_open() == LinkOpenError::Exhausted => {
                wz_session_core::diag_warn!(
                    target: LINK_TARGET,
                    "tls: a connection was dropped: no memory for its session"
                )
            }
            Some(error) => wz_session_core::diag_info!(
                target: LINK_TARGET,
                "tls: a connection was dropped: its handshake failed: {error:?}"
            ),
        }
        #[cfg(feature = "event-ring")]
        {
            use wz_node_time::observation::events::{emit_tls_handshake_dropped, TLS_DROP_STALLED};

            let (why, code) = why.map_or((TLS_DROP_STALLED, 0), H::drop_reason);
            emit_tls_handshake_dropped(why, code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an endpoint's own material made is found by the row of the session's that holds it and
    /// the text that row holds: not by another row of the same text, which two locators that differ
    /// only in their config are, nor by a link no row holds. Turned red by one found by its text
    /// alone, or by its row alone.
    #[test]
    fn an_endpoints_own_material_is_found_by_its_row_and_its_text() {
        const AT: &str = "tls/127.0.0.1:0";
        let own = |row, made| EndpointOwn {
            row,
            endpoint: String::from(AT),
            made,
        };
        let held = [own(1, "first"), own(2, "second")];
        let found = |endpoint, row| EndpointOwn::find(&held, endpoint, row).copied();
        assert_eq!(found(AT, Some(1)), Some("first"));
        assert_eq!(found(AT, Some(2)), Some("second"), "a second of one text");
        assert_eq!(found(AT, Some(0)), None, "another row of the text");
        assert_eq!(found("tls/127.0.0.1:7448", Some(1)), None, "another text");
        assert_eq!(found(AT, None), None, "a link no row holds");
    }
}
