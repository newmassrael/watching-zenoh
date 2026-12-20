// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311eu — mode-agnostic session-open orchestration over the R311et link
//! pipeline.
//!
//! [`dial_locator`] dispatches an [`AnyLocator`]'s scheme to a raw
//! transport (the mode-agnostic seam: a discovered locator is dialed the
//! same way regardless of how scouting found it).
//! [`connect_and_open_session`] dials, splits the connection into the
//! [`crate::link_pipeline`] read/write halves, wires the unicast session FSM
//! in the Initiator role, and drives the inbound handshake to Established —
//! returning the live [`OpenedSession`] handles for the caller to run the
//! steady state via [`crate::session_glue::drive_session_until_terminal`].
//!
//! This is the reusable lib form of the open path wz-ap-demo's `runner.rs`
//! assembles inline; R311ev makes the demo consume it (removing the
//! duplication). R311ew wired the static scouting -> parse -> dial -> open
//! seam; R311ez generalised the dial to a transport union so a `udp/...`
//! locator opens a datagram session ([`crate::udp_pipeline`]) the same way
//! a `tcp/...` locator opens a stream session. R311nv extends the union to
//! the serial tty backend ([`crate::serial_pipeline`]): a `serial/...`
//! locator dials through the link handshake into the same split path, with
//! the `AnyLocator` sum type ([`wz_session_core::locator`]) the scheme
//! dispatcher consumes.

use std::io;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use tokio::net::{TcpListener, TcpStream};

use wz_runtime_core::TimeSource;
use wz_session_core::limits::RuntimeLimits;
#[cfg(feature = "routing-namespace")]
use wz_session_core::namespace::Namespace;
use wz_session_core::policy::TcpKeepalive;
// R311y473 — the single dialable-locator scheme table `advertised_locator`
// delegates to (and the adminspace per-link emitter shares).
use wz_session_core::link::LinkKind;
#[cfg(feature = "transport-link-serial")]
use wz_session_core::locator::SerialEndpoint;
use wz_session_core::locator::{
    parse_any_locator, AnyLocator, AnyLocatorError, LinkSocketOptions, LocatorParseError,
    ParsedLocator, Proto,
};
// R2599 — the quic family is the only consumer of the locator's TLS material,
// so the import is gated like the arms that use it. Ungated it is an
// `unused_imports` error in every build without the backend, which `-D warnings`
// makes fatal: the R311y408 shape, caught by the count gate rather than by a
// check run at `--all-features`.
// R2606 — widened from `transport-link-quic` to the UNION of the schemes that
// name this type, now that the tls arms read the locator's material too. A
// gate narrower than its consumers is open-debt 730's class; a gate WIDER than
// them is the `unused_imports` error this comment's first half warns about, so
// the union is the only spelling that is right in both directions.
#[cfg(any(feature = "transport-link-quic", feature = "transport-link-tls"))]
use wz_session_core::locator::LinkTlsMaterial;
#[cfg(feature = "scouting-static")]
use wz_session_core::scout_static::{resolve_static_config, StaticConfigError};
// R2590 — the per-scheme socket options every IP-family dial and bind arm
// resolves before it builds a socket.
use crate::link_socket::{LinkDefaults, LinkSide, LinkSocket};
// R311y808 — the static dial arm's retry reuses the crate's ONE transcription of
// zenoh's `ConnectionRetryConf` rather than growing a second schedule.
#[cfg(feature = "scouting-static")]
use crate::retry_period::RetryPolicy;
// R3b — the Z_EXT_AUTH dispatch installed by the auth-on open variants.
#[cfg(feature = "session-extauth")]
use wz_session_core::auth_dispatch::AuthDispatch;
// R311y219 (transport-multilink) — `Priority` (unconditional) types the per-face
// QoS-priority `band` the `_with_multilink` entrypoints apply via
// `set_link_priority_range`; imported gated so a non-multilink build keeps the use
// set unchanged.
#[cfg(feature = "transport-multilink")]
use wz_session_core::qos::Priority;
use wz_session_core::session_timeouts::{
    HandshakeDeadlineTracker, SessionTimeouts, OPEN_TIMEOUT_MS,
};
// R311y435 — re-exported so a caller of the `*_with_offer` entrypoints imports
// the offer type from the same module as the function that consumes it.
pub use wz_session_core::transport_mode::{SessionOffer, TransportMode};

use crate::link_pipeline::{
    accept_tcp_on, bind_tcp, bind_tcp_host, dial_tcp, dial_tcp_host,
    wire_tcp_stream_with_lowlatency, TcpReadDriver,
};
// R311y601 — the DNS-name seam for the schemes whose backend primitives take a
// `SocketAddr` and so cannot resolve for themselves. Gated on exactly the union
// of the arms that call it: `tcp` resolves inside `dial_tcp_host` /
// `bind_tcp_host` and never reaches here, so a tcp-only build would find these
// unused (a `-D warnings` failure, not a harmless import).
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-ws",
    feature = "transport-link-quic",
    feature = "transport-link-quic-datagram",
    feature = "transport-link-udp",
))]
use crate::link_pipeline::{first_reachable, resolve_locator_addrs};
use crate::runtime_impl::TokioTime;
use crate::session_fsm_unicast::{SessionFsmUnicastEvent as E, SessionFsmUnicastMachine};
use crate::session_glue::{
    new_session_actions_made_in, new_session_engine, poll_and_dispatch_one, BoxedLinkDriver,
    CloseReason, DriverLoopOutcome, LinkRxConf, MadeIn, SessionActionsBinding, SessionInitParams,
    SessionLinkActions,
};
use crate::writer_queue::WriterHandle;
use crate::{LinkDriver, LinkEvent, LostCause, Reliability, TxFrame};

#[cfg(feature = "transport-link-udp")]
use crate::udp_pipeline::{
    bind_udp_demux, dial_udp, dial_udp_host, wire_udp_demuxed, wire_udp_socket, NewUdpFace,
    UdpAcceptedInputs, UdpDemux, UdpReadDriver, UdpSourceRefusals,
};
// R2603 — gated on the union of the arms that name `SocketAddr` UNQUALIFIED,
// which is not just the udp one it arrived with: `DialedLink::Udp` /
// `UdpDemuxed` (udp) and `quic_dial_server_name` (quic). R2599 added the quic
// site without widening this, leaving `transport-link-quic` + `transport-unicast`
// with no udp unable to compile at all — `cannot find type SocketAddr`. No lane
// builds that pair (this module needs `transport-unicast`, which the quic-only
// lanes do not set, and every lane that does set it also carries udp), so it is
// open-debt item 374's combination gap rather than a lane anyone can point at.
// `tls_dial_server_name` (tls) names it the same way, and the pico C library's tokio engine with
// its `tls/` link and no udp (`wz-capi-pico`, `engine-tokio,transport-link-tls`) did not compile
// for the same reason (2026-11-30).
#[cfg(any(
    feature = "transport-link-udp",
    feature = "transport-link-quic",
    feature = "transport-link-tls"
))]
use std::net::SocketAddr;
#[cfg(feature = "transport-link-udp")]
use tokio::net::UdpSocket;

// R311nv — the serial arm rides this tcp+unicast-gated module as an
// additive transport (like the udp arm above): a serial session-open build
// also carries tcp, so the SERIAL pieces are guarded only by the
// transport-link-serial feature here.
#[cfg(feature = "transport-link-serial")]
use crate::serial_pipeline::{
    dial_serial, drive_serial_handshake_from, flush_for_accept, open_tty, wire_serial_stream,
    BoxedSerialStream, SerialLiveness, SerialPort, SerialReadDriver,
};
#[cfg(feature = "transport-link-serial")]
use wz_session_core::serial_link::SerialRole;

// A transport the program supplies rides this tcp+unicast-gated module as an additive stream
// transport (transport-link-app forwards transport-link-tcp). A dial or listen config that carries
// one opens every link on it, whatever socket the locator would otherwise have named.
#[cfg(feature = "transport-link-app")]
use crate::app_link::{wire_app_stream, AppListener, AppReadDriver, AppStream};
#[cfg(feature = "transport-link-app")]
use wz_session_core::app_transport::SessionTransport;

// R311oa — the TLS arm, like serial, rides this tcp+unicast-gated module as
// an additive transport (transport-link-tls forwards transport-link-tcp, so
// this module is always compiled when TLS is). The stream type is the unified
// rustls `TlsStream<TcpStream>` produced by `tls_pipeline::dial_tls`/
// `accept_tls`; `dial_locator` never builds it (no cert config in a locator).
#[cfg(feature = "transport-link-tls")]
use crate::tls_pipeline::{accept_tls, dial_tls, wire_tls_stream, TlsReadDriver};
#[cfg(feature = "transport-link-tls")]
use tokio_rustls::rustls::pki_types::ServerName;
// R311xk — the rustls `ClientConfig` is shared by `TlsDialConfig` and
// `QuicDialConfig`, so it is imported for EITHER backend (one import, no
// duplicate when both are on).
#[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
use tokio_rustls::rustls::ClientConfig;
// The acceptor's server cert config, carried by `AcceptConfig::{tls,quic}` and
// stored in `BoundListener::Tls` (quic bakes it into its `Endpoint` at bind) — the
// accept-side mirror of the dialer's `ClientConfig`. Shared type: QUIC's server
// crypto is also a rustls `ServerConfig` (built by `quic_server_config_from_pem`),
// though a SEPARATE instance (TLS-1.3 + ALPN hq-29, not interchangeable with tls).
#[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
use tokio_rustls::rustls::ServerConfig;
#[cfg(feature = "transport-link-tls")]
use tokio_rustls::TlsStream;

// R311xk — the QUIC arm, like tls, rides this tcp+unicast-gated module as an
// additive STREAM transport (transport-link-quic forwards transport-link-tcp).
// zenoh frames a batch over ONE bidirectional QUIC stream with the SAME
// StreamEnvelope length-prefix as TCP/TLS, so `wire_quic_stream` reuses the
// `stream_link` drivers over a `quinn::{SendStream,RecvStream}` pair. LIKE tls
// (and unlike ws), a `quic/...` dial needs cert config the locator cannot carry,
// threaded via `DialConfig.quic`.
#[cfg(feature = "transport-link-quic")]
use crate::quic_pipeline::{
    accept_quic_incoming, arm_expiry_close, bind_quic_with_streams, complete_quic_accept,
    dial_quic_with_streams, wire_quic_stream, QuicLink, QuicReadDriver,
};
// The bound QUIC server endpoint `BoundListener::Quic` carries (R311y401) — quinn's
// `Endpoint` owns the baked-in server crypto config, so the accept variant needs no
// separate `Arc<ServerConfig>` alongside it (unlike `BoundListener::Tls`). The
// deferred accept (R311y404) also threads a quinn `Incoming` (a pending, not-yet-
// handshaked connection arrival) as the `AcceptedLink::Quic` in-flight state.
#[cfg(feature = "transport-link-quic")]
use quinn::{Endpoint, Incoming};

// R2810 — the RELIABLE UDP arm: upstream's `udp/...?rel=1`, which is the QUIC
// stream link under a plaintext session. It reuses the QUIC accept halves and
// read driver unchanged; only the crypto (at dial and bind) and the name the
// wired link carries (`wire_udp_reliable`) are its own.
#[cfg(feature = "transport-link-udp-reliable")]
use crate::udp_reliable_pipeline::{
    bind_udp_reliable_with_streams, dial_udp_reliable_with_streams, wire_udp_reliable,
};

// R311y8 — the QUIC DATAGRAM arm, like udp/ws, rides this tcp+unicast-gated
// module as an additive DATAGRAM transport. Reuses `DialConfig.quic` (same
// cert as the stream backend); `transport-link-quic-datagram` implies
// `transport-link-quic`.
#[cfg(feature = "transport-link-quic-datagram")]
use crate::quic_datagram_pipeline::{
    bind_quic_datagram, complete_quic_datagram_accept, dial_quic_datagram, wire_quic_datagram,
    QuicDatagramLink, QuicDatagramReadDriver,
};

// R311ob — the WS arm, like udp, rides this tcp+unicast-gated module as an
// additive DATAGRAM transport. The link type is the handshaked RFC6455
// `WsLink` produced by `ws_pipeline::dial_ws`/`accept_ws`.
// UNLIKE tls, `dial_locator` DOES build it (a `ws/...` locator needs no cert).
#[cfg(feature = "transport-link-ws")]
use crate::ws_pipeline::{accept_ws, dial_ws, wire_ws_stream, WsLink, WsReadDriver};

// R311xi — the unixsock arm, like serial/tls, rides this tcp+unicast-gated
// module as an additive STREAM transport (transport-link-unixsock forwards
// transport-link-tcp, so this module is always compiled when unixsock is). A
// connected `UnixStream` reuses the same `stream_link` split as TCP via
// `wire_unixsock_stream`; UNLIKE tls (no cert config), a `unixsock-stream/...`
// locator dials directly through `dial_locator`, like `ws`/`udp`.
#[cfg(all(feature = "transport-link-unixsock", unix))]
use crate::unixsock_pipeline::{
    accept_unixsock_on, bind_unixsock, dial_unixsock, wire_unixsock_stream, UnixsockListener,
    UnixsockReadDriver,
};
#[cfg(all(feature = "transport-link-unixsock", unix))]
use tokio::net::UnixStream;

// R311xj — the vsock arm, like tls/unixsock, rides this tcp+unicast-gated
// module as an additive STREAM transport, but Linux-only (AF_VSOCK), so gated
// all(transport-link-vsock, target_os=linux). A connected `VsockStream` reuses
// the `stream_link` split via `tokio::io::split` (the TLS pattern);
// `dial_locator` builds it from a `vsock/<CID>:<PORT>` locator (no cert config,
// like ws/udp/unixsock).
#[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
use crate::vsock_pipeline::{
    accept_vsock_on, bind_vsock, dial_vsock, wire_vsock_stream, VsockReadDriver,
};
#[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
use tokio_vsock::{VsockListener, VsockStream};

// R311y10 / R311y392 — the unixpipe arm: a same-host named-FIFO-pair link,
// Linux-only (the tokio `read_write` open-rendezvous knob is target_os=linux). A
// connected `UnixpipeLink` (a FIFO read/write pair) reuses the shared
// `stream_link` StreamEnvelope drivers, like unixsock/vsock. R311y392 made the
// acceptor MULTI-CLIENT + zenoh-wire-compatible: `bind_unixpipe` returns a
// `UnixpipeAcceptor` (the spawned-task + channel handle, the udp demux twin) and
// `accept_raw` awaits its next completed link.
#[cfg(all(feature = "transport-link-unixpipe", unix))]
use crate::unixpipe_pipeline::{
    bind_unixpipe, dial_unixpipe, wire_unixpipe_stream, UnixpipeAcceptor, UnixpipeLink,
    UnixpipeReadDriver,
};

/// Default cadence at which [`connect_and_open_session`] sweeps the host
/// handshake deadline (R311il — the engine-free FSM arms no `<send delay>`,
/// so there is no SCE scheduler to pump) while waiting on the handshake. It
/// bounds only the *precision* of the open-deadline (a handshake timeout
/// fires within `[deadline, deadline + DEFAULT_OPEN_TICK_MS]`), never the
/// deadline itself — the window durations are the §2.5 single source of
/// truth carried in [`SessionTimeouts`] (`link.open_timeout` and the
/// handshake's one bound, raised as `init_ack.timeout` / `open_ack.timeout`).
/// 50ms keeps the 5s/10s windows accurate to <1% while the inbound
/// `poll_event` races the tick so a frame still resolves the instant it
/// arrives.
pub const DEFAULT_OPEN_TICK_MS: u64 = 50;

/// Host-tier dial configuration threaded through the locator dial seam — the
/// wz analogue of zenoh-pico's `session_cfg`, which `_z_new_link_tls` reads at
/// link creation (`src/link/unicast/tls.c`). It carries the out-of-band
/// material a locator string cannot: today the TLS client config + server name
/// a `tls/...` dial needs. This is what makes the dial seam the SINGLE seam for
/// EVERY transport (R311oc) — `tls` is no longer special-cased to an explicit
/// path; it dials from a locator like `tcp`/`udp`/`ws`, just parameterised by
/// this config (exactly as pico threads `session_cfg`).
///
/// Signature-stable across feature toggles ([[feedback-signature-stability]]):
/// the struct is ALWAYS present, only its fields are cfg-gated, so the dial
/// seam's signature never shifts when `transport-link-tls` flips. Cert-free
/// transports (tcp/udp/ws/serial) ignore it — they take [`DialConfig::default`].
///
/// Taken BY REFERENCE by the dial seam, mirroring pico's
/// `const _z_config_t *session_cfg` (the config is session-scoped and shared:
/// a static-locator list or a reconnect re-reads the SAME config across many
/// dials, so borrowing expresses that — by-value would clone a shared thing
/// per attempt). The TLS material is cloned ONCE, lazily, only when a TLS dial
/// actually happens ([`dial_locator`]'s tls arm). A caller that holds the dial
/// future across a `join!` binds the config to a `let` so it outlives the
/// borrow — the idiomatic Rust handling of a borrow-across-await.
/// R311y253 — `#[non_exhaustive]` + `with_*` builders, the same shape every
/// other options struct in this crate already uses (`QueryOptions`,
/// `PublishOptions`, `QueryableOptions`: "construct via `default` plus optional
/// `with_*` setters — never struct-literal externally"). `DialConfig` was the
/// lone exception, and the exception was a latent build break: BOTH its fields
/// are `#[cfg]`-gated, so an exhaustive struct literal only compiles for the one
/// feature combination its author happened to build with. Every literal in the
/// tree named exactly one field, so each was missing the other's — the tls-side
/// ones broke the moment `transport-link-quic` was on, and the quic-side ones
/// the moment `transport-link-tls` was. They compiled only because the curated CI
/// lanes enable tls XOR quic, never both; `--all-features` failed 6 test targets
/// with E0063. `#[non_exhaustive]` makes that fragile form UNREPRESENTABLE for
/// out-of-crate callers (integration tests under `tests/` are separate crates),
/// so a future third cfg-gated transport field cannot silently break them either.
#[non_exhaustive]
pub struct DialConfig {
    /// TLS client material for a `tls/...` dial. `None` (the default) => a
    /// `tls/...` locator dials to a typed `Unsupported` error (no certs to
    /// verify the peer with), so a TLS dial is opt-in by supplying this.
    #[cfg(feature = "transport-link-tls")]
    pub tls: Option<TlsDialConfig>,
    /// QUIC client material for a `quic/...` dial (R311xk). `None` (the default)
    /// => a `quic/...` locator dials to a typed `Unsupported` (no certs to
    /// verify the peer with), so a QUIC dial is opt-in by supplying this — the
    /// same shape as `tls`.
    #[cfg(feature = "transport-link-quic")]
    pub quic: Option<QuicDialConfig>,
    /// R2592 — this node's per-link-kind socket configuration, layered under
    /// every dialed locator's own options. Empty by default, which is a node
    /// whose locators alone decide. See [`LinkDefaults`].
    pub link_defaults: LinkDefaults,
    /// `transport/unicast/open_timeout`: how long one open of an endpoint may take, its dial and
    /// its handshake on one clock ([`open_within`]). [`OPEN_TIMEOUT`] unless the node states
    /// another.
    pub open_timeout: std::time::Duration,
    /// The transport the program supplies, as the session that dials opens its links over it,
    /// which carries every dial of this config in place of the system's sockets. `None` (the
    /// default) dials the sockets the locator names.
    #[cfg(feature = "transport-link-app")]
    pub app: Option<SessionTransport>,
    /// The runtime limits of the node that dials with this config, as its creator resolved them:
    /// the loop that dials from a directory of hints holds the directory to them. The build's
    /// ([`RuntimeLimits::BUILD`]) unless the node states its own
    /// ([`Self::with_runtime_limits`]).
    pub runtime_limits: RuntimeLimits,
    /// `tcp-keepalive` of the session that dials with this config: whether each stream socket a
    /// dial opens is kept alive. A config holds no build's value: the session that dials hands
    /// its snapshot's ([`Self::with_tcp_keepalive`]), and one made apart from any session sets
    /// nothing on its sockets (`os-default`), as upstream's do.
    pub tcp_keepalive: TcpKeepalive,
}

impl Default for DialConfig {
    fn default() -> Self {
        Self {
            #[cfg(feature = "transport-link-tls")]
            tls: None,
            #[cfg(feature = "transport-link-quic")]
            quic: None,
            link_defaults: LinkDefaults::default(),
            open_timeout: OPEN_TIMEOUT,
            #[cfg(feature = "transport-link-app")]
            app: None,
            runtime_limits: RuntimeLimits::BUILD,
            tcp_keepalive: TcpKeepalive::OsDefault,
        }
    }
}

/// Upstream's `transport/unicast/open_timeout`, ten seconds
/// (`commons/zenoh-config/src/defaults.rs` @ `open_timeout: 10_000,`): the session core's
/// [`OPEN_TIMEOUT_MS`], so a dial config and a handshake that states no bound agree.
pub const OPEN_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(OPEN_TIMEOUT_MS);

/// Run `open`, the dial of one endpoint and the handshake over the link it makes, within
/// `open_timeout`, and answer [`OpenError::OpenTimeout`] when the bound passes first. Upstream
/// bounds one open of an endpoint this way, the link's creation and its establishment on the
/// one clock (`io/zenoh-transport/src/unicast/manager.rs` @
/// `tokio::time::timeout(self.config.unicast.open_timeout, async {`), and has no shorter
/// window for a step of the handshake; the handshake inside is held to the same bound
/// ([`DialConfig::handshake_timeouts`]), so this is the clock that ends it.
///
/// The wall clock's wait, as a session with no clock of its own is timed. A named future
/// ([`OpenWithin`]), as [`crate::runtime_impl::timeout_on`] is, so the open is held once.
pub fn open_within<T, F>(
    open_timeout: std::time::Duration,
    open: F,
) -> OpenWithin<F, tokio::time::Sleep>
where
    F: core::future::Future<Output = Result<T, OpenError>>,
{
    let wait = std::time::Duration::from_millis(crate::runtime_impl::whole_ms(open_timeout));
    OpenWithin {
        timed: crate::runtime_impl::TimeoutOn::new(open, tokio::time::sleep(wait)),
        open_timeout,
    }
}

/// [`open_within`] on `clock`, the clock of the session the open is for: a session timed by a
/// time base the program supplies holds its open to the program's time, as it holds the
/// handshake inside it.
pub fn open_within_on<'c, C, T, F>(
    clock: &'c C,
    open_timeout: std::time::Duration,
    open: F,
) -> OpenWithin<F, impl core::future::Future<Output = ()> + 'c>
where
    C: TimeSource,
    F: core::future::Future<Output = Result<T, OpenError>>,
{
    OpenWithin {
        timed: crate::runtime_impl::timeout_on(
            clock,
            crate::runtime_impl::whole_ms(open_timeout),
            open,
        ),
        open_timeout,
    }
}

/// An open raced against its bound: the open's own answer when it ends first, and
/// [`OpenError::OpenTimeout`] when the bound passes first ([`open_within`], [`open_within_on`]).
#[must_use = "futures do nothing unless polled"]
pub struct OpenWithin<F, S> {
    timed: crate::runtime_impl::TimeoutOn<F, S>,
    open_timeout: std::time::Duration,
}

impl<T, F, S> core::future::Future for OpenWithin<F, S>
where
    F: core::future::Future<Output = Result<T, OpenError>>,
    S: core::future::Future<Output = ()>,
{
    type Output = Result<T, OpenError>;

    fn poll(
        self: core::pin::Pin<&mut Self>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Self::Output> {
        // SAFETY: `timed` is pinned structurally: it is never moved out of a pinned
        // `OpenWithin`, which has no `Drop` of its own; `open_timeout` is `Copy` and only read.
        let this = unsafe { self.get_unchecked_mut() };
        let open_timeout = this.open_timeout;
        // SAFETY: as above.
        let timed = unsafe { core::pin::Pin::new_unchecked(&mut this.timed) };
        timed.poll(cx).map(|timed| match timed {
            Ok(opened) => opened,
            Err(_) => Err(OpenError::OpenTimeout(open_timeout)),
        })
    }
}

impl DialConfig {
    /// `transport/unicast/open_timeout`: the bound every open of an endpoint dialled with this
    /// config is held to ([`open_within`]).
    pub fn with_open_timeout(mut self, open_timeout: std::time::Duration) -> Self {
        self.open_timeout = open_timeout;
        self
    }

    /// The handshake deadlines of an open dialled with this config: the initiator's whole
    /// handshake held to [`Self::open_timeout`], so no step of it ends the open sooner than the
    /// bound the node states.
    pub fn handshake_timeouts(&self) -> SessionTimeouts {
        SessionTimeouts::from_build().with_open_timeout(self.open_timeout)
    }

    /// The runtime limits of the node that dials with this config, resolved by its creator from
    /// the node's document; a machine of the node reads a limit of the node here.
    pub fn with_runtime_limits(mut self, runtime_limits: RuntimeLimits) -> Self {
        self.runtime_limits = runtime_limits;
        self
    }

    /// R2592 — supply the per-link-kind socket configuration every dial layers
    /// its locator's options over. Ungated, like the layer itself.
    pub fn with_link_defaults(mut self, link_defaults: LinkDefaults) -> Self {
        self.link_defaults = link_defaults;
        self
    }

    /// Keep each stream socket a dial with this config opens alive as `keepalive` says: the value
    /// of `tcp-keepalive` in the snapshot of the session that dials.
    pub fn with_tcp_keepalive(mut self, keepalive: TcpKeepalive) -> Self {
        self.tcp_keepalive = keepalive;
        self
    }

    /// R2592 — a dialed locator's socket options, resolved on this node's
    /// defaults for its link kind: the ONE place a dial arm gets its
    /// [`LinkSocket`], so no arm can skip the layer, nor the session's `tcp-keepalive`.
    async fn link_socket<'a>(
        &'a self,
        options: &'a LinkSocketOptions,
        proto: Proto,
    ) -> io::Result<LinkSocket<'a>> {
        LinkSocket::resolve(
            options,
            self.link_defaults.for_proto(proto),
            proto,
            LinkSide::Dial,
        )
        .await
        .map(|socket| socket.keeping_alive(self.tcp_keepalive))
    }

    /// Supply the TLS client material for a `tls/...` dial. Chain onto
    /// [`DialConfig::default`]; a config without this dials a `tls/...` locator
    /// to a typed `Unsupported`.
    ///
    /// Hard-gated on `transport-link-tls` (the setter's parameter type
    /// [`TlsDialConfig`] is itself gated, so the signature cannot exist without
    /// the feature). This is the same "wire-data setter disappears when off"
    /// shape `QueryOptions::with_attachment` / `with_source_info` use, rather
    /// than the ungated no-op shape reserved for setters whose parameter type is
    /// always available.
    #[cfg(feature = "transport-link-tls")]
    pub fn with_tls(mut self, tls: TlsDialConfig) -> Self {
        self.tls = Some(tls);
        self
    }

    /// Supply the QUIC client material for a `quic/...` dial (also used by the
    /// QUIC-datagram transport, which reuses the same cert threading). Mirror of
    /// [`Self::with_tls`], hard-gated on `transport-link-quic` for the same
    /// reason (its [`QuicDialConfig`] parameter type is gated).
    #[cfg(feature = "transport-link-quic")]
    pub fn with_quic(mut self, quic: QuicDialConfig) -> Self {
        self.quic = Some(quic);
        self
    }

    /// Dial over the transport the program supplies rather than the system's sockets, each link
    /// held to the bound `app` carries for its session.
    #[cfg(feature = "transport-link-app")]
    pub fn with_app_transport(mut self, app: SessionTransport) -> Self {
        self.app = Some(app);
        self
    }
}

/// The TLS material a `tls/...` dial needs beyond the locator's addr: the
/// rustls [`ClientConfig`] (root trust / optional client cert for mTLS) and the
/// [`ServerName`] to verify (SNI / cert-name). Mirrors the connect side of
/// pico's TLS `session_cfg` keys (`TLS_CONFIG_ROOT_CA_CERTIFICATE` /
/// `CONNECT_CERTIFICATE` / `VERIFY_NAME_ON_CONNECT`, `tls.c`).
#[cfg(feature = "transport-link-tls")]
pub struct TlsDialConfig {
    pub client_config: Arc<ClientConfig>,
    pub server_name: ServerName<'static>,
}

#[cfg(feature = "transport-link-tls")]
impl TlsDialConfig {
    /// Build server-auth-only TLS client material, verifying that the peer's
    /// presented server cert chains to a trusted root AND its SAN
    /// matches `server_name` ([`ServerNameVerification::Verify`](crate::tls_config::ServerNameVerification)).
    ///
    /// R2603 (open-debt 727) — `custom_root_ca_pem` is an ADDITIONAL anchor on
    /// top of the public WebPKI roots, not the whole trust bundle: `None` dials
    /// with the public roots alone, which is what makes a publicly-trusted peer
    /// reachable at all.
    /// The consumer convenience a `tls/...` --connect needs (the demo's
    /// `--tls-ca`): the connect ADDRESS (a numeric `tls/1.2.3.4:port`, all wz's
    /// locator parser accepts) and the VERIFIED NAME are decoupled — dial by IP,
    /// verify by name — because rustls takes the name as an explicit
    /// [`ServerName`], not from the socket address. So one self-signed
    /// `localhost` cert can be dialed at `tls/127.0.0.1:port` and still verify,
    /// with no IP SAN required on the cert. For a self-signed leaf the cert IS
    /// its own root, so the same PEM serves as `custom_root_ca_pem`.
    pub fn from_ca_pem(custom_root_ca_pem: Option<&[u8]>, server_name: &str) -> io::Result<Self> {
        Self::from_pem(
            custom_root_ca_pem,
            server_name,
            None,
            crate::tls_config::ServerNameVerification::Verify,
        )
    }

    /// [`Self::from_ca_pem`] with both of its policy choices opened up: the mTLS
    /// client cert the dialer PRESENTS, and whether the peer cert's SAN must
    /// match the dialed name.
    ///
    /// It exists because a C-ABI caller does not get to choose them — the
    /// zenoh-pico config keys do. `Z_CONFIG_TLS_ENABLE_MTLS_KEY` +
    /// `Z_CONFIG_TLS_CONNECT_{CERTIFICATE,PRIVATE_KEY}` select the client auth,
    /// and `Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY` selects the name policy,
    /// with pico's own default being `false` (its `z_pub_tls.c` inserts the key
    /// unconditionally, `"true"` only under `-V`). A constructor that hard-coded
    /// [`ServerNameVerification::Verify`](crate::tls_config::ServerNameVerification::Verify)
    /// could therefore serve the wz demo and NOT the drop-in, since the stock
    /// example dials `tls/127.0.0.1:<port>` while its bundled cert names
    /// `localhost` — the exact case `AnyName` exists for.
    ///
    /// `server_name` is still required with `AnyName`: rustls sends it as SNI
    /// regardless of whether the response is name-checked.
    pub fn from_pem(
        custom_root_ca_pem: Option<&[u8]>,
        server_name: &str,
        client_auth: Option<crate::tls_config::ClientAuthPem<'_>>,
        name_verification: crate::tls_config::ServerNameVerification,
    ) -> io::Result<Self> {
        let client_config = crate::tls_config::client_config_from_pem(
            custom_root_ca_pem,
            client_auth,
            name_verification,
        )?;
        let server_name = ServerName::try_from(server_name.to_owned()).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid TLS server name {server_name:?}: {e}"),
            )
        })?;
        Ok(Self {
            client_config,
            server_name,
        })
    }
}

/// The QUIC material a `quic/...` dial needs beyond the locator's addr (R311xk):
/// the rustls [`ClientConfig`] (TLS-1.3 + ALPN `hq-29`, from
/// [`crate::quic_config`]) and the SNI / cert server name. Mirrors
/// [`TlsDialConfig`] — the same cert-threading shape — diverging only in the
/// `server_name` TYPE: a `String`, because quinn's `Endpoint::connect` takes a
/// `&str` SNI (where tokio-rustls's connector takes a typed `ServerName`).
#[cfg(feature = "transport-link-quic")]
pub struct QuicDialConfig {
    pub client_config: Arc<ClientConfig>,
    pub server_name: String,
}

#[cfg(feature = "transport-link-quic")]
impl QuicDialConfig {
    /// Build server-auth-only QUIC client material — the QUIC
    /// sibling of [`TlsDialConfig::from_ca_pem`], `custom_root_ca_pem` carrying
    /// the same meaning: an ADDITIONAL anchor above the public WebPKI roots,
    /// `None` for the public roots alone (R2603, open-debt 727). The rustls
    /// config is TLS-1.3 +
    /// ALPN `hq-29` ([`quic_client_config_from_pem`](crate::quic_config::quic_client_config_from_pem)),
    /// verifying the peer's server cert chains to a trusted root AND its SAN
    /// matches `server_name`. Like the TLS sibling, the connect ADDRESS (a numeric
    /// `quic/1.2.3.4:port`, all wz's locator parser accepts) and the VERIFIED NAME
    /// are decoupled — dial by IP, verify by name — because quinn takes the SNI as
    /// an explicit `&str`, not from the socket address. So one self-signed
    /// `localhost` cert can be dialed at `quic/127.0.0.1:port` and still verify,
    /// with no IP SAN required; the self-signed leaf IS its own root, so the same
    /// PEM serves as `custom_root_ca_pem`.
    pub fn from_ca_pem(custom_root_ca_pem: Option<&[u8]>, server_name: &str) -> io::Result<Self> {
        let client_config =
            crate::quic_config::quic_client_config_from_pem(custom_root_ca_pem, None)?;
        Ok(Self {
            client_config,
            server_name: server_name.to_owned(),
        })
    }

    /// [`Self::from_ca_pem`] with the optional mutual-TLS client certificate and the policy for
    /// the server's name: the QUIC sibling of `TlsDialConfig::from_pem`, so a `quic/` dial takes
    /// `connect_certificate`, `connect_private_key` and `verify_name_on_connect` as a `tls/` one
    /// does.
    pub fn from_pem(
        custom_root_ca_pem: Option<&[u8]>,
        server_name: &str,
        client_auth: Option<crate::tls_config::ClientAuthPem<'_>>,
        name_verification: crate::tls_config::ServerNameVerification,
    ) -> io::Result<Self> {
        let client_config = crate::quic_config::quic_client_config_with_verification(
            custom_root_ca_pem,
            client_auth,
            name_verification,
        )?;
        Ok(Self {
            client_config,
            server_name: server_name.to_owned(),
        })
    }
}

/// The ACCEPT-side config, mirror of [`DialConfig`]: the per-scheme server
/// material [`bind_locator`] / [`accept_endpoint`] consume to bind a listener
/// whose accept path needs more than the addr: `tls` (R311y375) and `quic` (R311y401),
/// each the acceptor's server cert; their dial twins are [`DialConfig`]`.{tls,quic}`.
/// `Default` (all `None`) is the cert-free tcp/ws/udp path, which is why the
/// cert-free multi-peer `bind_endpoint` passes `AcceptConfig::default()` (a mesh
/// caller threading a cert uses `bind_endpoint_with_config`, R311y405).
#[non_exhaustive]
pub struct AcceptConfig {
    /// TLS server material for a `tls/...` acceptor. `None` (the default) => a
    /// `tls/...` listen binds to a typed `Unsupported` (no cert to present), so a
    /// TLS acceptor is opt-in by supplying this — the accept mirror of
    /// [`DialConfig::tls`] being opt-in for a dial.
    #[cfg(feature = "transport-link-tls")]
    pub tls: Option<TlsAcceptConfig>,
    /// QUIC server material for a `quic/...` acceptor. `None` (the default) => a
    /// `quic/...` listen binds to a typed `Unsupported` (no cert to present), so a
    /// QUIC acceptor is opt-in by supplying this — the QUIC twin of [`Self::tls`]
    /// (a SEPARATE config: QUIC pins TLS-1.3 + ALPN hq-29, not interchangeable with
    /// the TLS-over-TCP server config). R311y401.
    #[cfg(feature = "transport-link-quic")]
    pub quic: Option<QuicAcceptConfig>,
    /// R2592 — this node's per-link-kind socket configuration, layered under
    /// every listened locator's own options, the accept mirror of
    /// [`DialConfig::link_defaults`].
    pub link_defaults: LinkDefaults,
    /// The transport the program supplies, which carries every listen of this config in place of
    /// the system's sockets, the accept mirror of [`DialConfig::app`].
    #[cfg(feature = "transport-link-app")]
    pub app: Option<SessionTransport>,
    /// `tcp-keepalive` of the session that listens with this config, the accept mirror of
    /// [`DialConfig::tcp_keepalive`]: the listening socket's, which a stream it accepts takes.
    pub tcp_keepalive: TcpKeepalive,
}

impl Default for AcceptConfig {
    fn default() -> Self {
        Self {
            #[cfg(feature = "transport-link-tls")]
            tls: None,
            #[cfg(feature = "transport-link-quic")]
            quic: None,
            link_defaults: LinkDefaults::default(),
            #[cfg(feature = "transport-link-app")]
            app: None,
            tcp_keepalive: TcpKeepalive::OsDefault,
        }
    }
}

impl AcceptConfig {
    /// Listen over the transport the program supplies rather than the system's sockets, each
    /// link held to the bound `app` carries for its session.
    #[cfg(feature = "transport-link-app")]
    pub fn with_app_transport(mut self, app: SessionTransport) -> Self {
        self.app = Some(app);
        self
    }

    /// R2592 — supply the per-link-kind socket configuration every listen
    /// layers its locator's options over.
    pub fn with_link_defaults(mut self, link_defaults: LinkDefaults) -> Self {
        self.link_defaults = link_defaults;
        self
    }

    /// Keep each stream socket a listen with this config binds alive as `keepalive` says, the
    /// accept mirror of [`DialConfig::with_tcp_keepalive`].
    pub fn with_tcp_keepalive(mut self, keepalive: TcpKeepalive) -> Self {
        self.tcp_keepalive = keepalive;
        self
    }

    /// R2592 — a listened locator's socket options, resolved on this node's
    /// defaults for its link kind, the accept mirror of the dial helper.
    async fn link_socket<'a>(
        &'a self,
        options: &'a LinkSocketOptions,
        proto: Proto,
    ) -> io::Result<LinkSocket<'a>> {
        LinkSocket::resolve(
            options,
            self.link_defaults.for_proto(proto),
            proto,
            LinkSide::Listen,
        )
        .await
        .map(|socket| socket.keeping_alive(self.tcp_keepalive))
    }

    /// Supply the TLS server material for a `tls/...` acceptor. Chain onto
    /// [`AcceptConfig::default`]; a config without this binds a `tls/...` listen
    /// to a typed `Unsupported`. Hard-gated on `transport-link-tls` (its
    /// [`TlsAcceptConfig`] parameter type is gated), the accept mirror of
    /// [`DialConfig::with_tls`].
    #[cfg(feature = "transport-link-tls")]
    pub fn with_tls(mut self, tls: TlsAcceptConfig) -> Self {
        self.tls = Some(tls);
        self
    }

    /// Supply the QUIC server material for a `quic/...` acceptor. The QUIC twin of
    /// [`Self::with_tls`]; a config without this binds a `quic/...` listen to a
    /// typed `Unsupported`. Hard-gated on `transport-link-quic`.
    #[cfg(feature = "transport-link-quic")]
    pub fn with_quic(mut self, quic: QuicAcceptConfig) -> Self {
        self.quic = Some(quic);
        self
    }
}

/// The TLS material a `tls/...` ACCEPTOR needs beyond the locator's addr: the
/// rustls [`ServerConfig`] (the cert chain + key it PRESENTS, optional client
/// auth). The accept-side mirror of [`TlsDialConfig`] — where the dialer carries
/// a `ClientConfig` + the name it verifies, the acceptor carries the
/// `ServerConfig` it presents. Mirrors the listen side of pico's TLS config keys
/// (`LISTEN_CERTIFICATE` / `LISTEN_PRIVATE_KEY`, `tls.c`).
#[cfg(feature = "transport-link-tls")]
pub struct TlsAcceptConfig {
    pub server_config: Arc<ServerConfig>,
}

#[cfg(feature = "transport-link-tls")]
impl TlsAcceptConfig {
    /// Build one-way-TLS server material from the acceptor's cert-chain + private
    /// key PEM (the demo's `--tls-cert` / `--tls-key`) — the acceptor convenience
    /// symmetric to [`TlsDialConfig::from_ca_pem`]. One-way TLS (no client auth,
    /// `client_ca_pem = None`): the acceptor presents its cert; the dialer
    /// verifies it against a CA (its `--tls-ca`), but the acceptor does not
    /// authenticate the dialer. mTLS is the `server_config_from_pem` client-CA arm
    /// when a verified caller needs it.
    pub fn from_cert_key_pem(cert_chain_pem: &[u8], private_key_pem: &[u8]) -> io::Result<Self> {
        Self::from_pem(cert_chain_pem, private_key_pem, None)
    }

    /// [`Self::from_cert_key_pem`] with the client-auth arm opened up — the
    /// accept-side mirror of [`TlsDialConfig::from_pem`], and there for the same
    /// reason: `Z_CONFIG_TLS_ENABLE_MTLS_KEY` is a config value a C caller sets,
    /// not a policy the acceptor gets to fix. `Some(ca)` REQUIRES a client cert
    /// chaining to that bundle; `None` is one-way TLS.
    pub fn from_pem(
        cert_chain_pem: &[u8],
        private_key_pem: &[u8],
        client_ca_pem: Option<&[u8]>,
    ) -> io::Result<Self> {
        Ok(Self {
            server_config: crate::tls_config::server_config_from_pem(
                cert_chain_pem,
                private_key_pem,
                client_ca_pem,
            )?,
        })
    }
}

/// The QUIC material a `quic/...` ACCEPTOR needs beyond the locator's addr: the
/// rustls [`ServerConfig`] it presents (the cert chain + key, TLS-1.3 + ALPN
/// hq-29). The QUIC twin of [`TlsAcceptConfig`] — a SEPARATE `ServerConfig` because
/// QUIC's crypto config (ALPN hq-29 + a TLS-1.3 pin) is not interchangeable with the
/// TLS-over-TCP one, which is why the demo builds it from its own `--quic-cert` /
/// `--quic-key` flags. The cert MATERIAL itself is interchangeable — the interop test
/// presents the same self-signed `localhost` cert as the tls acceptor — only the
/// built `ServerConfig` differs. R311y401.
#[cfg(feature = "transport-link-quic")]
pub struct QuicAcceptConfig {
    pub server_config: Arc<ServerConfig>,
}

#[cfg(feature = "transport-link-quic")]
impl QuicAcceptConfig {
    /// Build one-way-QUIC server material from the acceptor's cert-chain + private
    /// key PEM (the demo's `--quic-cert` / `--quic-key`) — the QUIC twin of
    /// [`TlsAcceptConfig::from_cert_key_pem`]. One-way (no client auth,
    /// `client_ca_pem = None`): the acceptor presents its cert; the dialer verifies
    /// it against a CA (its `--quic-ca`), but the acceptor does not authenticate the
    /// dialer. Delegates to [`quic_server_config_from_pem`](crate::quic_config::quic_server_config_from_pem)
    /// (the same builder the pre-existing `quic_e2e` raw accept path uses).
    pub fn from_cert_key_pem(cert_chain_pem: &[u8], private_key_pem: &[u8]) -> io::Result<Self> {
        Ok(Self {
            server_config: crate::quic_config::quic_server_config_from_pem(
                cert_chain_pem,
                private_key_pem,
                None,
            )?,
        })
    }

    /// [`Self::from_cert_key_pem`] that asks the dialer for a certificate when `client_ca_pem` is
    /// given: the acceptor then requires one and verifies it against that bundle
    /// (`transport/link/tls/enable_mtls`), the QUIC twin of `TlsAcceptConfig::from_pem`.
    pub fn from_pem(
        cert_chain_pem: &[u8],
        private_key_pem: &[u8],
        client_ca_pem: Option<&[u8]>,
    ) -> io::Result<Self> {
        Ok(Self {
            server_config: crate::quic_config::quic_server_config_from_pem(
                cert_chain_pem,
                private_key_pem,
                client_ca_pem,
            )?,
        })
    }
}

/// A dialed raw transport — the mode-agnostic dial seam's output, a union
/// spanning every link transport (R311ez TCP/UDP; R311nv serial).
/// [`wire_dialed_link_with_rx`] consumes it into the uniform
/// `(InboundLink, Arc<dyn BoxedLinkDriver>, writer-handle)` triple regardless
/// of which arm it carries, so [`connect_and_open_session`] drives a TCP
/// stream session, a UDP datagram session, and a serial tty session through
/// one code path.
pub enum DialedLink {
    /// A connected stream, split downstream via `wire_tcp_stream`.
    Tcp(TcpStream),
    /// A bound datagram socket + its unicast peer, shared downstream via
    /// [`wire_udp_socket`] — the DIAL side (this link owns its socket).
    #[cfg(feature = "transport-link-udp")]
    Udp { socket: UdpSocket, peer: SocketAddr },
    /// An ACCEPTED datagram face from the multi-peer demux listener (R311y382):
    /// its RX is the demux pump's per-src channel and its TX is the SHARED
    /// listener socket, bundled in [`UdpAcceptedInputs`]; wired downstream via
    /// [`wire_udp_demuxed`]. Distinct from [`Self::Udp`] because an accepted face
    /// does NOT own a socket (the pump does) — it carries a channel receiver, a
    /// shared-socket clone, and the pump keep-alive. Accept-only: the dial side
    /// never produces it. `peer` is the datagram source the pump keyed on.
    #[cfg(feature = "transport-link-udp")]
    UdpDemuxed {
        inputs: UdpAcceptedInputs,
        peer: SocketAddr,
    },
    /// A connected + link-handshaked serial tty, split downstream via
    /// [`wire_serial_stream`] (R311nv). Unlike TCP/UDP, the serial link
    /// handshake (INIT/INIT|ACK) has ALREADY run by the time the stream is
    /// wrapped here — [`dial_serial`] (Initiator) / `accept_serial`
    /// (Responder) drive it before returning, so the steady-state split
    /// path is uniform with the other transports.
    ///
    /// R311y474 — carries the dialled [`SerialEndpoint`] alongside the stream. A
    /// tty's address is not readable off the stream the way a socket's is
    /// (`SerialStream` exposes no device name), so the endpoint that opened it is
    /// the only object that can name the link — and the adminspace `{src,dst}`
    /// view needs that name.
    ///
    /// R2722 — the field is a [`SerialPort`] rather than a bare stream, which is
    /// the same value plus, on an ACCEPTED link, the listener's claim on the
    /// device. The field NAME is unchanged on purpose: every construction and
    /// match site here reads as it did, and the one thing that moved is who
    /// learns when the link ends.
    #[cfg(feature = "transport-link-serial")]
    Serial {
        stream: SerialPort,
        endpoint: SerialEndpoint,
    },
    /// A connected + rustls-handshaked TLS-over-TCP stream, split downstream
    /// via [`wire_tls_stream`] (R311oa). Like serial, the handshake (here the
    /// TLS handshake) has ALREADY run by the time the stream is wrapped:
    /// [`crate::tls_pipeline::dial_tls`] (client) / [`crate::tls_pipeline::accept_tls`]
    /// (server) drive it before returning, so the steady-state split stays
    /// uniform with TCP. Produced by [`dial_locator`] when its [`DialConfig`]
    /// carries the TLS client config (R311oc — TLS now dials from a `tls/...`
    /// locator like every other transport), or by an explicit
    /// [`crate::tls_pipeline::dial_tls`] caller; either feeds
    /// `initiate_and_open_session` / `accept_and_open_session`.
    ///
    /// `Box`ed: a handshaked `TlsStream` carries the full rustls session
    /// state (buffers + crypto), so an unboxed variant would bloat every
    /// `DialedLink` value (incl. the small `Tcp` arm) to that size on the
    /// stack — boxing keeps the union compact (clippy `large_enum_variant`).
    /// R2608 — the `bool` is `close_link_on_expiration`, read off the LOCATOR
    /// over its kind's layer in [`DialConfig::link_defaults`]
    /// at dial time and carried here because the peer's certificate chain is
    /// only reachable BEFORE `wire_tls_stream` splits the stream. The same
    /// shape [`BoundListener::Quic`] uses for the same key.
    #[cfg(feature = "transport-link-tls")]
    Tls(Box<TlsStream<TcpStream>>, bool),
    /// A connected + WebSocket-handshaked stream, split downstream via
    /// [`wire_ws_stream`] (R311ob). DATAGRAM flow (each batch = one WS BINARY
    /// message), so the steady state is uniform with UDP, not TCP/TLS. UNLIKE
    /// TLS, a `ws/...` locator DOES dial through [`dial_locator`] (no cert
    /// config), so this is produced both there and by an explicit caller.
    ///
    /// `Box`ed: a [`WsLink`] carries the RFC6455 protocol buffers, so
    /// an unboxed variant would bloat every `DialedLink` value on the stack
    /// (clippy `large_enum_variant`).
    #[cfg(feature = "transport-link-ws")]
    Ws(Box<WsLink>),
    /// A connected unix-domain stream, split downstream via
    /// [`wire_unixsock_stream`] (R311xi). A reliable byte STREAM like TCP, so
    /// the steady-state split is uniform with [`Self::Tcp`]. NOT `Box`ed: a
    /// `UnixStream` is a thin fd wrapper (no large handshake state, unlike the
    /// `TlsStream` / `WebSocketStream` arms), so it does not bloat the union.
    /// Produced by [`dial_locator`] for a `unixsock-stream/...` locator (no
    /// cert config needed, like `ws` / `udp`), or by an accepted `UnixStream`
    /// the acceptor wraps directly (no dial-time handshake, unlike serial/tls).
    #[cfg(all(feature = "transport-link-unixsock", unix))]
    Unixsock(UnixStream),
    /// A connected AF_VSOCK stream, split downstream via [`wire_vsock_stream`]
    /// (R311xj). A reliable byte STREAM like TCP/unixsock, so the steady-state
    /// split is uniform with [`Self::Tcp`]. NOT `Box`ed (a `VsockStream` is a
    /// thin fd wrapper). Produced by [`dial_locator`] for a `vsock/<CID>:<PORT>`
    /// locator (no cert config, like ws/udp/unixsock). Linux-only (AF_VSOCK),
    /// gated with the backend.
    #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
    Vsock(VsockStream),
    /// A connected unix named-pipe (FIFO-pair) link, wired downstream via
    /// [`wire_unixpipe_stream`] (R311y10). A reliable byte STREAM like
    /// TCP/unixsock (the FIFO is streamed), so the steady-state is uniform with
    /// [`Self::Tcp`]. NOT `Box`ed (a [`UnixpipeLink`] is a thin Receiver/Sender
    /// fd pair). Produced by [`dial_locator`] for a `unixpipe/...` locator (no
    /// cert config, like unixsock/udp). Linux-only (the FIFO open-rendezvous),
    /// gated with the backend.
    #[cfg(all(feature = "transport-link-unixpipe", unix))]
    Unixpipe(UnixpipeLink),
    /// A connected + QUIC-handshaked link, split downstream via
    /// [`wire_quic_stream`] (R311xk). Like serial/tls, the handshake (here the
    /// QUIC + TLS-1.3 handshake) has ALREADY run by the time this is built —
    /// [`crate::quic_pipeline::dial_quic`] (client) / `accept_quic_on` (server)
    /// drive it and open the single bidirectional stream before returning, so
    /// the steady-state split stays uniform with TCP. `Box`ed: a [`QuicLink`]
    /// carries the endpoint + connection keep-alive handles + both stream halves
    /// (clippy `large_enum_variant`). Produced by [`dial_locator`] when its
    /// [`DialConfig`] carries `quic` (the TLS-style cert threading).
    #[cfg(feature = "transport-link-quic")]
    Quic(Box<QuicLink>),
    /// A connected + QUIC-handshaked DATAGRAM link, shared downstream via
    /// [`wire_quic_datagram`] (R311y8). Like [`Self::Quic`] the QUIC + TLS-1.3
    /// handshake has ALREADY run by the time this is built
    /// ([`crate::quic_datagram_pipeline::dial_quic_datagram`] /
    /// `accept_quic_datagram_on`), but the steady state is DATAGRAM (each batch =
    /// one QUIC datagram, no bidi stream), so it is uniform with UDP/WS, not
    /// TCP/TLS. `Box`ed for the same reason as [`Self::Quic`] (the endpoint +
    /// connection keep-alive handles; clippy `large_enum_variant`). Produced by
    /// [`dial_locator`] when its [`DialConfig`] carries `quic` (the same cert as
    /// the stream backend).
    #[cfg(feature = "transport-link-quic-datagram")]
    QuicDatagram(Box<QuicDatagramLink>),
    /// R2810 — a connected RELIABLE UDP link (`udp/...?rel=1`): the same
    /// [`QuicLink`] a `quic/...` dial yields, made under a plaintext session,
    /// and wired by [`wire_udp_reliable`] so that it carries its own kind.
    /// A variant of its own rather than [`Self::Quic`] because the link's NAME
    /// is part of the link: a rule must see `udp`, the adminspace must see
    /// `udp/...`, and a `quic` rule must not reach it. Produced by
    /// [`dial_locator`] from the locator alone — it needs no cert config.
    #[cfg(feature = "transport-link-udp-reliable")]
    UdpReliable(Box<QuicLink>),
    /// A byte stream over the transport the program supplies, dialled or accepted. A reliable
    /// STREAM like TCP, so the steady-state split is uniform with [`Self::Tcp`]; produced by
    /// [`dial_endpoint`] when its [`DialConfig`] carries the transport, and by an accept on a
    /// [`BoundListener::App`].
    #[cfg(feature = "transport-link-app")]
    App(AppStream),
    /// A datagram link over the transport the program supplies (a `udp/` dial), each datagram
    /// one batch, uniform with [`Self::Udp`] in the steady state.
    #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
    AppDatagram(crate::app_link::AppDatagram),
}

/// A peer's certificate name read for a link, as the error that refuses the link
/// when it is longer than a link keeps.
#[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
fn peer_name_held(
    name: Result<
        Option<wz_session_core::credential_identity::CommonName>,
        wz_session_core::credential_identity::CommonNameRefused,
    >,
) -> io::Result<()> {
    name.map(|_| ())
        .map_err(|refused| io::Error::new(io::ErrorKind::InvalidData, refused.to_string()))
}

impl DialedLink {
    /// The link, once the common name its peer's certificate states fits what a
    /// link keeps (`wz_session_core::caps::LINK_COMMON_NAME_BYTES`). A longer one
    /// is refused before the link is wired, as the cooperative engine's TLS and
    /// QUIC links refuse it, so no link stands whose name a face's snapshot could
    /// not hold. Every dialed and accepted link passes here
    /// (`dial_locator`, `AcceptedLink::handshake`).
    pub fn holding_its_peer_name(self) -> io::Result<Self> {
        #[cfg(feature = "transport-link-tls")]
        if let DialedLink::Tls(stream, _) = &self {
            peer_name_held(crate::stream_link::peer_chain_common_name(
                stream.get_ref().1.peer_certificates(),
            ))?;
        }
        #[cfg(feature = "transport-link-quic")]
        if let DialedLink::Quic(link) = &self {
            peer_name_held(crate::quic_pipeline::peer_chain_common_name(
                &link.connection,
            ))?;
        }
        #[cfg(feature = "transport-link-quic-datagram")]
        if let DialedLink::QuicDatagram(link) = &self {
            peer_name_held(crate::quic_pipeline::peer_chain_common_name(
                &link.connection,
            ))?;
        }
        Ok(self)
    }

    /// The transport name of the dialed link (`"tcp"` / `"udp"` / `"serial"` /
    /// `"tls"` / `"ws"`) — the variant→name SSOT, so a caller can log or assert
    /// WHICH transport it dialed without re-matching the feature-gated arms.
    ///
    /// R311po — wz-ap-demo's `establish_link` logs this, and the Layer Z WS legs
    /// assert `"ws"` appears, turning the WebSocket transport into a logged
    /// WITNESS rather than an inference from the listener-port split. A future
    /// regression that quietly dialed TCP on a WS leg would flip this string and
    /// fail the assertion, where the port split alone would stay silently green.
    pub fn transport_name(&self) -> &'static str {
        match self {
            DialedLink::Tcp(_) => "tcp",
            #[cfg(feature = "transport-link-udp")]
            DialedLink::Udp { .. } => "udp",
            #[cfg(feature = "transport-link-udp")]
            DialedLink::UdpDemuxed { .. } => "udp",
            #[cfg(feature = "transport-link-serial")]
            DialedLink::Serial { .. } => "serial",
            #[cfg(feature = "transport-link-tls")]
            DialedLink::Tls(..) => "tls",
            #[cfg(feature = "transport-link-ws")]
            DialedLink::Ws(_) => "ws",
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            DialedLink::Unixsock(_) => "unixsock",
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            DialedLink::Vsock(_) => "vsock",
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            DialedLink::Unixpipe(_) => "unixpipe",
            #[cfg(feature = "transport-link-quic")]
            DialedLink::Quic(_) => "quic",
            #[cfg(feature = "transport-link-quic-datagram")]
            DialedLink::QuicDatagram(_) => "quic-datagram",
            // A log word, not a scheme (the scheme is `udp`): it has to tell a
            // witness which of the two udp links was dialed.
            #[cfg(feature = "transport-link-udp-reliable")]
            DialedLink::UdpReliable(_) => "udp-reliable",
            // A log word: the scheme is `tcp`, carried by the program's stack.
            #[cfg(feature = "transport-link-app")]
            DialedLink::App(_) => "app-stream",
            // A log word: the scheme is `udp`, carried by the program's stack.
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            DialedLink::AppDatagram(_) => "app-datagram",
        }
    }
}

/// A bound listening socket, keyed by transport scheme — the ACCEPT-side mirror
/// of [`DialedLink`]. [`bind_locator`] produces one per `--listen` scheme; the
/// consuming `accept_bound` dispatches on the variant to accept ONE peer and
/// run that scheme's post-accept handshake, yielding the SAME [`DialedLink`] the
/// dial side produces — so the downstream `wire_*` split is shared, dialed or
/// accepted. Adding a transport is one arm HERE + one in [`bind_locator`] + one
/// in `accept_bound`, the symmetric counterpart of adding a `dial_locator` arm
/// plus a [`DialedLink`] variant (R311y375 — the accept side made symmetric to
/// the dial side, retiring the per-scheme `bind_locator`-returns-`TcpListener`
/// special-casing).
/// R2609 — the per-listen policy a `tls/...` locator tail carries, as ONE value
/// rather than a widening tuple.
///
/// Two policies arrive from the same tail and both are consumed on the ACCEPT
/// side; the dial side takes only the expiry flag, because by the time a dialed
/// link exists its handshake bound is already spent. That asymmetry is why the
/// dial variant keeps a bare `bool` while the two accept variants carry this:
/// the shape follows where each policy is READ, not a wish for symmetry.
#[cfg(feature = "transport-link-tls")]
#[derive(Debug, Clone, Copy)]
pub struct TlsAcceptPolicy {
    /// `close_link_on_expiration` — watch the peer's chain and tear the link
    /// down at its earliest `not_after`.
    pub closes_on_expiration: bool,
    /// `tls_handshake_timeout_ms` — how long the peer has to finish the
    /// handshake. NOT optional: upstream defaults it to ten seconds for every
    /// listener, so a silent tail means the default, never "no bound".
    pub handshake_timeout: std::time::Duration,
}

#[cfg(feature = "transport-link-tls")]
impl TlsAcceptPolicy {
    /// Read both policies off a locator tail's material, the expiry flag laid
    /// over the tls kind's in `defaults` (the handshake bound has no such layer:
    /// upstream's tls inspector renders no `tls_handshake_timeout_ms`).
    pub fn from_material(material: &LinkTlsMaterial, defaults: &LinkDefaults) -> Self {
        Self {
            closes_on_expiration: defaults.closes_on_expiration(Proto::Tls, material),
            handshake_timeout: std::time::Duration::from_millis(material.handshake_timeout_ms()),
        }
    }
}

pub enum BoundListener {
    /// A bound TCP listener; `accept_bound` accepts a raw [`DialedLink::Tcp`].
    Tcp(TcpListener),
    /// A bound TCP listener whose accepted stream gets the RFC6455 SERVER upgrade
    /// ([`accept_ws`]) — ws LISTENS on plain TCP, so the listener type is the same
    /// as [`Self::Tcp`]; only the post-accept handshake differs. The acceptor
    /// mirror of `dial_locator`'s `Proto::Ws => dial_ws` (client upgrade).
    #[cfg(feature = "transport-link-ws")]
    Ws(TcpListener),
    /// A bound TCP listener whose accepted stream gets the rustls SERVER
    /// handshake ([`accept_tls`]) using the carried [`ServerConfig`] — tls, like
    /// ws, LISTENS on plain TCP; only the post-accept handshake differs. The
    /// acceptor mirror of `dial_locator`'s `Proto::Tls => dial_tls` (client
    /// handshake). The `Arc<ServerConfig>` (the cert it presents) is taken from
    /// [`AcceptConfig::tls`] at bind time and carried until the accept runs it.
    #[cfg(feature = "transport-link-tls")]
    /// R2608 — the `bool` is `close_link_on_expiration` off the LISTEN locator,
    /// the accept twin of [`DialedLink::Tls`]'s. The chain it watches is the
    /// CLIENT's, which exists only under mTLS; without it the fold finds no
    /// chain and nothing arms, exactly as upstream leaves it.
    Tls(TcpListener, Arc<ServerConfig>, TlsAcceptPolicy),
    /// A bound unix-domain [`UnixsockListener`]; `accept_bound` accepts a raw
    /// [`DialedLink::Unixsock`] with NO post-accept handshake (a `UnixStream` is
    /// wrapped directly, like `tcp`). The FIRST non-`TcpListener` variant
    /// (R311y378, accept-symmetry Stage 4) — the accept-side mirror of
    /// `dial_locator`'s `AnyLocator::Unixsock => DialedLink::Unixsock`, and the
    /// reason [`Self::accept_raw`] yields an [`AcceptedPeer`] (a unix accept has
    /// no IP peer) and [`Self::local_addr`] returns a typed error for it.
    ///
    /// Not a bare `UnixListener`: a unix listener also owns a FILESYSTEM
    /// artifact, so the variant carries the `{path}.lock` arbitration and the
    /// unlink-on-teardown that zenoh's `ListenerUnixSocketStream` carries
    /// (`unicast.rs`). Dropping this `BoundListener` therefore removes the
    /// socket file, which is why no caller has to.
    #[cfg(all(feature = "transport-link-unixsock", unix))]
    Unixsock(UnixsockListener),
    /// A bound AF_VSOCK [`VsockListener`]; `accept_bound` accepts a raw
    /// [`DialedLink::Vsock`] with NO post-accept handshake (direct wrap, like
    /// `tcp` / `unixsock`). Non-IP like `unixsock` (the accepted peer is
    /// anonymous -> [`AcceptedPeer::NonIp`]); Linux-only (AF_VSOCK), gated with
    /// the backend (R311y379). `tokio_vsock::VsockListener::accept` is
    /// `&mut self`, which is why [`Self::accept_raw`] takes `&mut self` (the
    /// stream family's `&`-accept never forced it).
    #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
    Vsock(VsockListener),
    /// A bound MULTI-CLIENT unix named-pipe rendezvous (R311y392) — a
    /// [`UnixpipeAcceptor`] owning the shared request channel + a spawned acceptor
    /// task that runs each client's zenoh-compatible invitation handshake and
    /// feeds the completed links over a channel. `accept_bound` / the mesh loop
    /// accept a raw [`DialedLink::Unixpipe`] with NO post-accept handshake (the
    /// invitation handshake already ran in the task; direct wrap, like `tcp` /
    /// `unixsock` / `vsock`). Non-IP like the other same-host families (a FIFO open
    /// has no IP peer -> [`AcceptedPeer::NonIp`]); Linux-only (the `read_write`
    /// open-rendezvous), gated with the backend. Unlike the R311y380 single-
    /// connection acceptor, `accept_raw` now BLOCKS on the task's new-link channel
    /// (`recv`, cancel-safe) until a client completes the handshake — so unixpipe
    /// is MESH-CAPABLE (holds N ZID-keyed faces) exactly like the stream families,
    /// and the reject-throttle that bounded the old non-blocking accept is retired.
    /// The udp demux [`crate::udp_pipeline::UdpDemux`] analogue for a streamed,
    /// per-peer transport.
    #[cfg(all(feature = "transport-link-unixpipe", unix))]
    Unixpipe(UnixpipeAcceptor),
    /// A multi-peer DATAGRAM demux listener (R311y382) — the first
    /// structurally-datagram acceptor. UDP has no `accept()` yielding a per-peer
    /// socket: there is ONE bound socket serving N peers. [`bind_udp_demux`]
    /// spawns a pump task that is the sole `recv_from` owner and routes each
    /// datagram to its SOURCE's per-face channel; [`Self::accept_raw`] awaits a
    /// NEW src on the demux's new-face channel and hands back a
    /// [`AcceptedLink::UdpDemuxed`] whose RX is that src's channel (only its own
    /// datagrams — no cross-talk) and whose TX is the shared listener socket. The
    /// accepted peer is a REAL IP ([`AcceptedPeer::Ip`]) — the datagram source —
    /// so a UDP accept keys a mesh face; NO post-accept handshake (direct wrap,
    /// like `tcp`).
    ///
    /// This SUPERSEDES the R311y381 single-shot `Option<UdpSocket>` model, which
    /// held at most one udp face (a second `accept_raw` `Err`ed) and so had two
    /// honestly-flagged mesh gaps the demux retires: F1 CROSS-TALK (the first
    /// face's unconnected socket `recv_from`'d ANY source — now each face reads
    /// only its src's channel) and F2 PERPETUAL-THROTTLE (a consumed socket
    /// `Err`ed every mesh re-arm → the `Step::Accepted(Err)` throttle fired
    /// forever — now a second src is a real second face and no-new-src merely
    /// PENDS). The zenoh `LinkManagerUnicastUdp` (`accept_read_task`) mirror.
    ///
    /// KNOWN DIVERGENCE from zenoh (doc-only, deferred): zenoh keys unconnected
    /// links on `(src, dst)` + `IP_PKTINFO` (recovering the local dst a peer
    /// targeted); wz keys on `src` ONLY and replies from the single shared
    /// listener socket. Equivalent for a concrete-IP `--listen udp/HOST:P` bind
    /// (dst is invariant); for a WILDCARD `0.0.0.0` bind wz cannot reply from the
    /// exact local address the peer targeted — no worse than the superseded
    /// single-shot model. A one-shot spoofable src also leaves a `faces` map
    /// entry until a later datagram reaps it (the demux brings udp to PARITY with
    /// the uncapped TCP `accept_loop`, plus UDP src spoofability; zenoh caps at
    /// the transport-manager accept layer, not here) — bounded per-face by the
    /// pump's bounded channels, the map growth deferred.
    #[cfg(feature = "transport-link-udp")]
    Udp(UdpDemux),
    /// A bound QUIC server [`Endpoint`] (R311y401) — QUIC is UDP-based but
    /// CONNECTION-oriented, so unlike the udp DEMUX (one socket demuxing N sources)
    /// one bound endpoint yields a per-peer `Connection` via `accept`. The quinn
    /// `Endpoint` OWNS the server crypto config (baked in at [`bind_quic_with_streams`] from
    /// [`AcceptConfig::quic`]), so this variant carries ONLY the endpoint — unlike
    /// [`Self::Tls`], which carries a separate `Arc<ServerConfig>` alongside its
    /// `TcpListener`. [`Self::accept_raw`] does only the cheap connection ARRIVAL
    /// ([`accept_quic_incoming`]: `endpoint.accept()`, no crypto), yielding an
    /// [`AcceptedLink::Quic`] that carries the pending `Incoming`; the crypto
    /// handshake + the first bidi stream are DEFERRED to [`AcceptedLink::handshake`]
    /// (R311y404), run in the spawned per-face open future — exactly the tls model
    /// (whose `accept_raw` does only the cheap TCP accept, crypto deferred). That
    /// deferral is what makes quic MESH-CAPABLE ([`Self::supports_mesh_multi_peer`]
    /// returns `true`): a slow peer handshake can no longer block the multi-peer
    /// [`accept_loop`](crate::accept_loop)'s `select!`, so one endpoint holds N
    /// ZID-keyed faces. The accepted peer is a REAL IP ([`AcceptedPeer::Ip`], from
    /// `Incoming::remote_address()` — named before the handshake), like udp. Reaching
    /// the mesh loop needs a quic cert, and every shipped listen caller now threads one
    /// (`--quic-cert`/`--quic-key` -> `AcceptConfig.quic`): the `--router` (R311y405),
    /// `--peer`, and `--router-hat` (R311y406) CLI paths, the one-shot `--listen quic/`
    /// (via `accept_bound`), and pico's `z_open(listen=quic/)`. So a quic listen binds
    /// whenever a cert is supplied; only a cert-LESS bind (a direct-API caller passing
    /// [`AcceptConfig::default`]) hits `bind_locator`'s cert-absence `Unsupported`.
    /// R2600 — the `bool` is `close_link_on_expiration`, read off the LOCATOR,
    /// over its kind's layer in [`AcceptConfig::link_defaults`], at
    /// bind time and carried to accept time because that is the only place a
    /// peer chain exists to expire. Upstream does not have to thread it: it
    /// bundles the flag into its `TlsServerConfig` beside the crypto, and wz's
    /// equivalent is baked into quinn's `Endpoint`, which cannot carry it. The
    /// second-field shape is [`Self::Tls`]'s, which already carries accept-time
    /// state alongside its listener.
    #[cfg(feature = "transport-link-quic")]
    Quic(Endpoint, bool),
    /// A bound QUIC server [`Endpoint`] serving the unreliable-DATAGRAM transport
    /// (RFC9221, R311y408) — the datagram sibling of [`Self::Quic`]. Structurally
    /// identical at the accept layer (one bound endpoint yields a per-peer
    /// `Connection` via `accept`), so the accept seam MIRRORS `Quic` exactly: the
    /// crypto config is baked in at [`bind_quic_datagram`] from [`AcceptConfig::quic`]
    /// (datagrams reuse the SAME cert as the stream backend, matching zenoh, whose
    /// quic + quic_datagram links share the `transport.link.tls` block), and
    /// [`Self::accept_raw`] does only the cheap connection ARRIVAL
    /// ([`accept_quic_incoming`]) while the crypto DEFERS to
    /// [`AcceptedLink::handshake`] ([`complete_quic_datagram_accept`], which drops the
    /// `accept_bi` — datagrams open no stream). That deferral is what makes the
    /// datagram acceptor MESH-CAPABLE ([`Self::supports_mesh_multi_peer`] `true`),
    /// exactly like [`Self::Quic`] since R311y404. The accepted peer is a REAL IP
    /// ([`AcceptedPeer::Ip`], from `Incoming::remote_address()`). `transport-link-
    /// quic-datagram` implies `transport-link-quic`, so `accept_quic_incoming` is in
    /// scope.
    #[cfg(feature = "transport-link-quic-datagram")]
    /// R2600 — carries `close_link_on_expiration` exactly as [`Self::Quic`]
    /// does, and for the same reason: the datagram scheme holds a
    /// `quinn::Connection` too, so an expired peer identity is no more
    /// acceptable here than under streams.
    QuicDatagram(Endpoint, bool),
    /// R2810 — a bound RELIABLE UDP server [`Endpoint`] (`udp/...?rel=1`): a
    /// QUIC endpoint whose baked-in crypto is the plaintext session, so it
    /// accepts exactly as [`Self::Quic`] does — the cheap arrival in
    /// [`Self::accept_raw`], the handshake and first stream deferred to
    /// [`AcceptedLink::handshake`] — and is mesh-capable for the same reason.
    /// No expiry flag: the peer's certificate is a throwaway nothing verified,
    /// so there is no identity whose expiry could close the link.
    #[cfg(feature = "transport-link-udp-reliable")]
    UdpReliable(Endpoint),
    /// A bound `serial/...` endpoint (R311y805) — the LAST scheme whose acceptor
    /// was an unwired extension point, and the only one that binds NOTHING: a tty
    /// has no listen queue, so [`SerialListener`] holds the endpoint and
    /// [`Self::accept_raw`] opens the device — or hands out the one it RETAINED,
    /// when the locator asked for that (R2727). The one variant whose accept is a
    /// LOCAL open rather than a peer arrival, which is also why it is the only one
    /// that can PARK on its own previous link (see [`SerialListener`]).
    ///
    /// Its post-accept SERVER handshake is the serial-LINK handshake
    /// (`drive_serial_handshake(.., SerialRole::Responder)`: await `INIT`, reply
    /// `INIT|ACK`) — peer-controlled and unbounded, so it DEFERS to
    /// [`AcceptedLink::handshake`] exactly like the tls/quic crypto, keeping the
    /// accept path itself unblocked. That handshake runs BEFORE the zenoh
    /// transport, which no other scheme does (serial_protocol.c:255-280).
    ///
    /// NOT mesh-capable ([`Self::supports_mesh_multi_peer`] is `false` here, the
    /// first `false` in the enum since R311y404): one tty = one peer. The mesh
    /// callers consult that at bind and fail fast, so a `--router --listen
    /// serial/...` reports "single-connection, not multi-peer" instead of
    /// accepting a face the loop would then drop; the one-shot [`accept_endpoint`]
    /// path — the demo's Acceptor role and pico's `z_open(listen=serial/)` — is
    /// what serves a serial listen.
    #[cfg(feature = "transport-link-serial")]
    Serial(SerialListener),
    /// A stream listener over the transport the program supplies: each stream the program
    /// accepts on it is a [`DialedLink::App`] with no post-accept handshake (a direct wrap, like
    /// `tcp`). Mesh-capable: every accepted stream is a link of its own.
    #[cfg(feature = "transport-link-app")]
    App(AppListener),
    /// A datagram listener over the transport the program supplies: the program accepts each
    /// source that sends to it as a link of its own, a [`DialedLink::AppDatagram`] with no
    /// post-accept handshake, as the udp demux hands out one face per source.
    #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
    AppDatagram(AppListener),
}

/// The "listener" state of a bound `serial/...` endpoint (R311y805) — a tty is
/// not a socket, so there is nothing to bind: this holds the parsed
/// [`SerialEndpoint`] plus the one-shot arming flag, and the DEVICE is opened
/// per-accept in [`BoundListener::accept_raw`]. That is upstream's shape, not an
/// approximation of it: zenoh's `new_listener` creates NO port either — it
/// records the endpoint and lets its accept task open the device
/// (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `async fn new_listener(&self, endpoint: EndPoint) -> ZResult<Locator> {`,
/// whose accept task opens the `ZSerial` and only then accepts).
///
/// A tty is POINT-TO-POINT: one device carries exactly one link. Upstream models
/// that with an `is_connected` gate its accept task spins on before re-opening
/// (`unicast.rs` @ `while is_connected.load(Ordering::Acquire) {`), i.e. at most
/// one live link AT A TIME, and R2722 gave wz the same structure: a
/// [`SerialLiveness`] shared with the link it handed the device to. An accept
/// PARKS (`pending`) while that link is live and proceeds once it has dropped.
/// Parking, not `Err`: an `Err` re-arms the accept loop's `Step::Accepted(Err)`
/// throttle, which is the R311y382 "F2 perpetual-throttle" spin the udp demux
/// exists to kill. And re-opening while the link is live would be worse than
/// either — a second fd on a LIVE tty splits the read stream between two
/// drivers.
///
/// ⚠ The paragraph above used to describe a one-shot `armed: bool` that parked
/// on "my peer is gone" as well as on "my peer is still here", and it outlived
/// the field by a round: R2722 replaced it and this doc went on asserting it.
/// A comment naming a component that is not there is the class this workspace
/// keeps finding in its own docs, so it is recorded here rather than quietly
/// overwritten.
#[cfg(feature = "transport-link-serial")]
pub struct SerialListener {
    /// The endpoint parsed out of the `serial/...` locator — the device the
    /// accept opens, and the address [`BoundListener::local_addr_display`] logs.
    endpoint: SerialEndpoint,
    /// R2722 — whether a link accepted off this device is still alive. Replaces
    /// the one-shot `armed: bool` that could not tell "my peer is still here"
    /// from "my peer is gone" and parked on both; see [`SerialLiveness`].
    liveness: SerialLiveness,
}

#[cfg(feature = "transport-link-serial")]
impl SerialListener {
    /// The endpoint this listener was bound from — the device an accept opens.
    pub fn endpoint(&self) -> &SerialEndpoint {
        &self.endpoint
    }

    /// R2727 — whether this listener is holding an OPEN device that outlived its
    /// link, which is what `release_on_close=false` asks for.
    ///
    /// The property is otherwise visible only to the accept that consumes it, and
    /// a listener that had quietly re-opened instead would be indistinguishable
    /// from one that retained. See
    /// [`SerialLiveness::retains_device`](crate::serial_pipeline::SerialLiveness::retains_device).
    pub fn retains_device(&self) -> bool {
        self.liveness.retains_device()
    }
}

/// The peer of a link accepted by [`BoundListener::accept_raw`] — an IP
/// [`SocketAddr`] for the stream family (tcp/ws/tls, all
/// `TcpListener`-backed), or a non-IP marker for a unix/vsock family listener
/// whose accepted peer wz does NOT thread: a unix `accept` yields a genuinely
/// unnamed peer (zenoh assigns a fresh UUID, `unixsock_pipeline`), while a vsock
/// `accept` yields a real `(cid, port)` that wz discards (`vsock_pipeline`) —
/// session identity is the handshake zid, not the transport peer, so neither is
/// routed. This is the "revisit the peer type" [`BoundListener::accept_raw`]'s
/// doc anticipated for the first non-IP variant (R311y378).
///
/// [`Display`](std::fmt::Display) renders the "accepted peer {..}" log line the
/// one-shot `accept_bound` writes. The multi-peer
/// [`accept_loop`](crate::accept_loop) holds a mesh face per accepted peer keyed
/// by its handshake zid, NOT by the transport address: an [`Self::Ip`] peer AND a
/// mesh-capable [`Self::NonIp`] peer (unixsock / vsock / unixpipe — each a genuine
/// per-peer stream accept) both become held ZID-keyed faces (Slice B). Since
/// R311y392 the stream + same-host families are all mesh-capable, and R311y404 makes
/// quic mesh-capable too (its deferred-handshake split). R2723 removed the loop's
/// NON-mesh-capable reject path entirely: a one-peer-at-a-time acceptor feeds the
/// loop like any other, so there is nothing left to reject. A quic listener reaches the
/// loop with a threaded cert: the `--router` (R311y405) + `--peer`/`--router-hat`
/// (R311y406) CLI paths and pico all thread one, as can a direct-API caller; only a
/// cert-LESS bind hits cert-absence.
///
/// `Clone`/`Debug`/`Eq` so it can ride [`Face`](crate::accept_loop::Face)`.peer`
/// (the field the loop threads through `FaceUp`/`FaceDown`/`FaceFailed`) and the
/// `#[derive(Debug)]` on [`AcceptEvent`](crate::accept_loop::AcceptEvent).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AcceptedPeer {
    /// The IP address of an accepted peer with a routable transport address —
    /// the stream family (tcp/ws/tls, the accepted `TcpStream`'s peer) and udp
    /// (the datagram SOURCE the demux pump keyed the face on, R311y382). Its
    /// `SocketAddr` is the face's log/event tag; the mesh keys the face on the
    /// handshake zid, not this address.
    Ip(std::net::SocketAddr),
    /// A non-IP transport peer (unixsock / vsock / unixpipe) — wz does not thread
    /// the accepted peer address (unix: genuinely unnamed; vsock: a
    /// real cid:port it drops; unixpipe: a FIFO open has no peer at all), so the
    /// payload is the transport name for the log line. A mesh-capable non-IP
    /// acceptor (unixsock / vsock / unixpipe, R311y392) is held as a ZID-keyed mesh
    /// face (Slice B); the face's identity is the handshake zid, so the discarded
    /// transport address does not matter to routing.
    NonIp(&'static str),
}

impl std::fmt::Display for AcceptedPeer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AcceptedPeer::Ip(addr) => write!(f, "{addr}"),
            AcceptedPeer::NonIp(name) => write!(f, "<anonymous {name} peer>"),
        }
    }
}

impl BoundListener {
    /// The transport name of the bound listener (`"tcp"` / `"ws"`) — the
    /// variant→name SSOT, the accept-side mirror of [`DialedLink::transport_name`],
    /// so a caller logs WHICH transport it is listening on without re-matching
    /// the feature-gated arms.
    pub fn transport_name(&self) -> &'static str {
        match self {
            BoundListener::Tcp(_) => "tcp",
            #[cfg(feature = "transport-link-ws")]
            BoundListener::Ws(_) => "ws",
            #[cfg(feature = "transport-link-tls")]
            BoundListener::Tls(..) => "tls",
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            BoundListener::Unixsock(_) => "unixsock",
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            BoundListener::Vsock(_) => "vsock",
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            BoundListener::Unixpipe(_) => "unixpipe",
            #[cfg(feature = "transport-link-udp")]
            BoundListener::Udp(_) => "udp",
            #[cfg(feature = "transport-link-quic")]
            BoundListener::Quic(_, _) => "quic",
            #[cfg(feature = "transport-link-quic-datagram")]
            BoundListener::QuicDatagram(_, _) => "quic-datagram",
            #[cfg(feature = "transport-link-udp-reliable")]
            BoundListener::UdpReliable(_) => "udp-reliable",
            #[cfg(feature = "transport-link-serial")]
            BoundListener::Serial(_) => "serial",
            #[cfg(feature = "transport-link-app")]
            BoundListener::App(_) => "app-stream",
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            BoundListener::AppDatagram(_) => "app-datagram",
        }
    }

    /// R311y470 — the LOCATOR to advertise for this listener: the string a
    /// FOREIGN peer has to be able to dial, given the bound address rendered by
    /// [`Self::local_addr_display`].
    ///
    /// Distinct from [`Self::transport_name`] on purpose. That is a LOG word and
    /// is pinned as one (`unixsock_e2e.rs` asserts `"unixsock"`), and reusing it
    /// as the locator SCHEME — which the advertise sites did — diverged on two of
    /// the nine variants:
    ///
    /// - `unixsock` is not a scheme at all. zenoh's is `unixsock-stream`
    ///   (`UNIXSOCKSTREAM_LOCATOR_PREFIX`) and so is wz's own
    ///   (`UNIXSOCK_SCHEME`), so the advertised string failed even wz's OWN
    ///   parser with `NotUnixsockScheme`.
    /// - `quic-datagram` is a wz-only spelling. zenoh gives BOTH its QUIC links
    ///   the `"quic"` scheme (`QUIC_LOCATOR_PREFIX` and
    ///   `QUIC_DATAGRAM_LOCATOR_PREFIX` are both `"quic"`) and selects between
    ///   them with the `rel` metadata key (`io/zenoh-link/src/lib.rs:165-171`);
    ///   an unknown scheme hits its `_ => bail!("Unicast not supported for {}
    ///   protocol")` arm (:183). wz keeps ACCEPTING `quic-datagram/...` inbound
    ///   (its explicit spelling), and emits the canonical one.
    ///
    /// This matters because these strings are not diagnostics: `run_router` /
    /// `run_peer` hand them to `set_self_locators`, which floods them through
    /// the forwarder into the neighbour graph and hence to peers.
    ///
    /// The match is WILDCARD-FREE, like [`Self::supports_mesh_multi_peer`] and
    /// [`Self::transport_name`]: a new variant must state its advertised scheme
    /// explicitly rather than inherit a log word that may not be one. That
    /// inheritance is exactly what produced both divergences above.
    /// R311y473 — the scheme table itself moved to
    /// [`LinkKind::locator_for`], which is now the ONE copy. This site
    /// keeps its own wildcard-free match because the thing it must state is which
    /// KIND of link a bound listener serves; the scheme for that kind is then not
    /// its business. The adminspace per-link `{src,dst}` emitter (R311y473) reads
    /// the same table, so the two cannot diverge the way a second copy would.
    pub fn advertised_locator(&self, address: &str) -> String {
        self.link_kind().locator_for(address)
    }

    /// R311y473 — which KIND of link this bound listener serves. Extracted so
    /// [`Self::advertised_locator`] can delegate its scheme to the single
    /// [`LinkKind::locator_for`] table. Wildcard-free: a new `BoundListener`
    /// variant must name its kind.
    ///
    /// R2794 (open-debt item 814) — renamed from `interceptor_link`, because what
    /// it answers is the listener's kind and not what a rule sees: the datagram
    /// listener is `quic` to a rule and advertises `quic/…?rel=0`, and only the
    /// kind can say the second.
    pub fn link_kind(&self) -> LinkKind {
        match self {
            BoundListener::Tcp(_) => LinkKind::Tcp,
            #[cfg(feature = "transport-link-ws")]
            BoundListener::Ws(_) => LinkKind::Ws,
            #[cfg(feature = "transport-link-tls")]
            BoundListener::Tls(..) => LinkKind::Tls,
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            BoundListener::Unixsock(_) => LinkKind::UnixsockStream,
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            BoundListener::Vsock(_) => LinkKind::Vsock,
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            BoundListener::Unixpipe(_) => LinkKind::Unixpipe,
            #[cfg(feature = "transport-link-udp")]
            BoundListener::Udp(_) => LinkKind::Udp,
            #[cfg(feature = "transport-link-quic")]
            BoundListener::Quic(_, _) => LinkKind::Quic,
            #[cfg(feature = "transport-link-quic-datagram")]
            BoundListener::QuicDatagram(_, _) => LinkKind::QuicDatagram,
            // Advertises `udp/...?rel=1`: without the marker a peer dials the
            // datagram link, which this listener cannot read.
            #[cfg(feature = "transport-link-udp-reliable")]
            BoundListener::UdpReliable(_) => LinkKind::UdpReliable,
            #[cfg(feature = "transport-link-serial")]
            BoundListener::Serial(_) => LinkKind::Serial,
            // A peer dials it as `tcp/...`: the program's stack carries TCP.
            #[cfg(feature = "transport-link-app")]
            BoundListener::App(_) => LinkKind::Tcp,
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            BoundListener::AppDatagram(_) => LinkKind::Udp,
        }
    }

    /// Whether this bound listener's acceptor is MESH-CAPABLE — i.e. wz's CURRENT
    /// accept path for it yields multiple DISTINCT per-peer connections, so the
    /// multi-accept [`accept_loop`](crate::accept_loop) can hold N faces off it.
    /// R2723 — this is now the ONLY place the cadence is declared. Its accepted-side
    /// twin was the loop's runtime backstop and went when the loop stopped asking;
    /// a mesh CALLER (run_router) consults THIS one to REPORT that a tty listener
    /// carries one peer at a time, and no longer to refuse the `--listen`. Since
    /// R311y392 the stream + same-host families are all `true`, and R311y404 flips
    /// `Quic` `false -> true` (its deferred-handshake split moves the crypto off the
    /// accept path, so a quic endpoint holds N per-peer faces like the rest). R311y805
    /// ends that run: `Serial` is `false`, the first since R311y404 — one tty
    /// carries one peer, so there is no N to hold, and upstream agrees (its serial
    /// listener gates re-accept on the previous link having dropped,
    /// `io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `while is_connected.load(Ordering::Acquire) {`).
    /// A SHIPPED quic listen DOES hit this predicate: the
    /// `--router` (R311y405) + `--peer`/`--router-hat` (R311y406) CLI paths and pico all
    /// thread a cert (`--quic-cert` -> `AcceptConfig.quic`), so `bind_locator` binds
    /// rather than cert-absence-rejecting; only a cert-LESS bind is rejected first. This
    /// match is wildcard-free so a new `BoundListener` variant forces an explicit mesh
    /// decision here (and its twin above).
    pub fn supports_mesh_multi_peer(&self) -> bool {
        match self {
            BoundListener::Tcp(_) => true,
            #[cfg(feature = "transport-link-ws")]
            BoundListener::Ws(_) => true,
            #[cfg(feature = "transport-link-tls")]
            BoundListener::Tls(..) => true,
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            BoundListener::Unixsock(_) => true,
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            BoundListener::Vsock(_) => true,
            // R311y392: the multi-client acceptor makes unixpipe mesh-capable, so
            // this flipped `false -> true` (its `AcceptedLink` twin too). The
            // acceptor holds N ZID-keyed faces exactly like the stream families.
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            BoundListener::Unixpipe(_) => true,
            #[cfg(feature = "transport-link-udp")]
            BoundListener::Udp(_) => true,
            // R311y404 — quic joins the mesh-capable family (`false -> true`): its
            // deferred-handshake split (accept_raw does only the cheap
            // `accept_quic_incoming` arrival; the crypto + first bidi stream defer to
            // `AcceptedLink::handshake` in the spawned open future) moves the slow
            // crypto off the accept loop's `select!`, so one endpoint holds N
            // ZID-keyed faces like tls. Every shipped quic listen threads a cert
            // (`--quic-cert` -> `AcceptConfig.quic`): --router (R311y405), --peer /
            // --router-hat (R311y406), pico, and the one-shot --listen; so it binds and
            // reaches here. Only a cert-LESS bind is rejected at cert-absence first.
            #[cfg(feature = "transport-link-quic")]
            BoundListener::Quic(_, _) => true,
            // Mesh-capable for the SAME reason as `Quic` (deferred crypto handshake).
            #[cfg(feature = "transport-link-quic-datagram")]
            BoundListener::QuicDatagram(_, _) => true,
            // Mesh-capable for the SAME reason as `Quic`: it is that endpoint.
            #[cfg(feature = "transport-link-udp-reliable")]
            BoundListener::UdpReliable(_) => true,
            // R311y805 — `false`, and not for a deferral reason: a tty is
            // POINT-TO-POINT, so one bound serial endpoint can only ever produce
            // ONE peer. Upstream's serial listener is the same shape (it re-opens
            // only after the previous link dropped, `unicast.rs:430-433`), so this
            // is parity, not a wz shortfall. The consequence is the one this
            // predicate exists for: a mesh caller (`run_router` / `drive_listen`)
            // fail-fasts the `--listen serial/...` at BIND with "single-connection,
            // not multi-peer" rather than accepting the link and letting the loop's
            // runtime backstop drop it. The one-shot `accept_endpoint` path serves a
            // serial listen, which is the path the demo's Acceptor role uses.
            #[cfg(feature = "transport-link-serial")]
            BoundListener::Serial(_) => false,
            // Each stream the program accepts is a link of its own, as each TCP accept is.
            #[cfg(feature = "transport-link-app")]
            BoundListener::App(_) => true,
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            BoundListener::AppDatagram(_) => true,
        }
    }

    /// Log the "listening on {addr} ({transport})" line — observable before any
    /// peer connects (the race-free bind/accept split [`bind_tcp`] established).
    /// Composes [`Self::local_addr_display`] (the per-variant address) with
    /// [`Self::transport_name`], so the address-formatting SSOT lives in one place.
    fn log_listening(&self) -> io::Result<()> {
        log::info!(
            "wz accept: listening on {} ({})",
            self.local_addr_display()?,
            self.transport_name()
        );
        Ok(())
    }

    /// The bound local address rendered as a `String` — the per-variant address
    /// the runner's `--router` / `--peer` / `--router-hat` bind paths log (the
    /// cross-impl e2e greps `peer: listening on 127.0.0.1:`) and the address half
    /// of `Self::log_listening`. Returns a `String`, NOT a `SocketAddr`: each
    /// transport formats its OWN address type (the IP `SocketAddr` for the stream
    /// family tcp/ws/tls; a unix path / vsock CID for a future non-IP variant),
    /// rather than a uniform IP-typed accessor the non-IP transports could not
    /// satisfy — the accept-side counterpart of why the dial mirror [`DialedLink`]
    /// exposes only [`DialedLink::transport_name`], no uniform `local_addr`
    /// (R311y374). Total over the stream family; a future non-IP variant formats
    /// its own address here.
    pub fn local_addr_display(&self) -> io::Result<String> {
        Ok(match self {
            BoundListener::Tcp(l) => l.local_addr()?.to_string(),
            #[cfg(feature = "transport-link-ws")]
            BoundListener::Ws(l) => l.local_addr()?.to_string(),
            #[cfg(feature = "transport-link-tls")]
            BoundListener::Tls(l, ..) => l.local_addr()?.to_string(),
            // A unix listener has no IP address; render the bound socket PATH
            // (the non-IP address type this per-variant String accessor exists
            // for, R311y374). An abstract/unnamed socket has no pathname.
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            BoundListener::Unixsock(l) => l
                .local_addr()?
                .as_pathname()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "<unnamed unix socket>".to_string()),
            // A vsock listener addresses by (cid, port), not an IP -- render the
            // bound AF_VSOCK address (the ephemeral port the kernel assigned to a
            // VMADDR_PORT_ANY bind is readable here, race-free).
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            BoundListener::Vsock(l) => {
                let a = l.local_addr()?;
                format!("{}:{}", a.cid(), a.port())
            }
            // A unixpipe rendezvous has no IP -- render the bound listen BASE path
            // (the request-channel rendezvous); that IS its address (the non-IP
            // address type this per-variant String accessor exists for).
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            BoundListener::Unixpipe(acc) => acc.base_path().to_string(),
            // A UDP demux listener HAS a real bound IP address (unlike the
            // same-host non-IP families), cached at bind -- always available (the
            // pump owns the socket; there is no consumed state, unlike the
            // superseded single-shot model).
            #[cfg(feature = "transport-link-udp")]
            BoundListener::Udp(demux) => demux.local_addr().to_string(),
            // QUIC binds a real UDP socket -> a real IP address (like udp), read
            // back from the quinn Endpoint (the ephemeral port a `:0` bind got is
            // readable here, race-free before any accept).
            #[cfg(feature = "transport-link-quic")]
            BoundListener::Quic(ep, _) => ep.local_addr()?.to_string(),
            #[cfg(feature = "transport-link-quic-datagram")]
            BoundListener::QuicDatagram(ep, _) => ep.local_addr()?.to_string(),
            #[cfg(feature = "transport-link-udp-reliable")]
            BoundListener::UdpReliable(ep) => ep.local_addr()?.to_string(),
            // A serial endpoint's address is the DEVICE (or the pin pair),
            // rendered with the `#baudrate=` tail that makes it parse back --
            // `locator_address_with_config` is the same renderer the per-link
            // adminspace `{src,dst}` pair uses (R311y474), so the "listening on"
            // line is a string a peer can actually dial. Infallible: unlike a
            // socket's, this address is known at bind and no syscall reads it.
            #[cfg(feature = "transport-link-serial")]
            BoundListener::Serial(l) => l.endpoint.locator_address_with_config(),
            // The address the listener was opened for: the program's stack holds the socket.
            #[cfg(feature = "transport-link-app")]
            BoundListener::App(l) => l.address().to_string(),
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            BoundListener::AppDatagram(l) => l.address().to_string(),
        })
    }

    /// The bound local address as a `SocketAddr` — for the stream-family callers
    /// that need the STRUCTURED address, not just its display: the demo's `--peer`
    /// and `--router-hat` bind paths derive the node zid from `.port()` and gate
    /// self-locator advertisement on `.ip().is_unspecified()`, neither of which a
    /// `String` ([`Self::local_addr_display`]) can serve. Fully-qualified
    /// `std::net::SocketAddr` in the signature because the bare import is
    /// `transport-link-udp`-gated here (this ungated accessor must compile no-udp).
    /// Total over the stream family (tcp/ws/tls, all `TcpListener`-backed); a
    /// future non-IP variant (unix path / vsock CID) has no `SocketAddr`, so such a
    /// caller must use [`Self::local_addr_display`] (the per-variant, non-IP-safe
    /// display) — this accessor is the one that will need a typed error there
    /// (R311y374, the reason `log_listening` formats a per-variant String).
    pub fn local_addr(&self) -> io::Result<std::net::SocketAddr> {
        match self {
            BoundListener::Tcp(l) => l.local_addr(),
            #[cfg(feature = "transport-link-ws")]
            BoundListener::Ws(l) => l.local_addr(),
            #[cfg(feature = "transport-link-tls")]
            BoundListener::Tls(l, ..) => l.local_addr(),
            // A unix listener has no IP `SocketAddr` (R311y374 anticipated this
            // typed error for the first non-IP variant); an IP-address caller
            // (the demo's `--peer` / `--router-hat` zid-from-port derivation)
            // never binds unixsock, and a non-IP caller uses `local_addr_display`.
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            BoundListener::Unixsock(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "a unixsock listener has no IP SocketAddr; use local_addr_display",
            )),
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            BoundListener::Vsock(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "a vsock listener has no IP SocketAddr (it addresses by cid:port); \
                 use local_addr_display",
            )),
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            BoundListener::Unixpipe(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "a unixpipe listener has no IP SocketAddr (it addresses by FIFO path); \
                 use local_addr_display",
            )),
            // UDP DOES have an IP `SocketAddr` (the bound listen addr) -- unlike
            // the same-host non-IP families, the first non-tcp variant that
            // returns `Ok` here (an `--peer` / `--router-hat` zid-from-port
            // derivation over a udp listen is well-defined). Cached at bind (the
            // demux pump owns the socket) -> always `Ok`, no consumed state.
            #[cfg(feature = "transport-link-udp")]
            BoundListener::Udp(demux) => Ok(demux.local_addr()),
            // QUIC HAS a real IP `SocketAddr` (the bound UDP socket), like udp ->
            // `Ok` (a well-defined `--peer`/`--router-hat` zid-from-port over a quic
            // listen), read from the quinn Endpoint.
            #[cfg(feature = "transport-link-quic")]
            BoundListener::Quic(ep, _) => ep.local_addr(),
            #[cfg(feature = "transport-link-quic-datagram")]
            BoundListener::QuicDatagram(ep, _) => ep.local_addr(),
            #[cfg(feature = "transport-link-udp-reliable")]
            BoundListener::UdpReliable(ep) => ep.local_addr(),
            // A tty has no IP address at all (not even a same-host path the way
            // unixsock does); its address is a device node. Same typed error as the
            // other non-IP families -- a zid-from-port caller never binds serial.
            #[cfg(feature = "transport-link-serial")]
            BoundListener::Serial(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "a serial listener has no IP SocketAddr (it addresses by tty device); \
                 use local_addr_display",
            )),
            // The address it was opened for, when that is numeric; a named one has no
            // `SocketAddr` this side can read.
            #[cfg(feature = "transport-link-app")]
            BoundListener::App(l) => l.address().parse().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "a listener of the program's transport was opened for a named address; \
                     use local_addr_display",
                )
            }),
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            BoundListener::AppDatagram(l) => l.address().parse().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "a listener of the program's transport was opened for a named address; \
                     use local_addr_display",
                )
            }),
        }
    }

    /// The datagrams a udp listener's pump refused for their source, or `None` for a listener
    /// that has no pump. Taken before the listener is dropped, the count goes on for as long as
    /// the faces it accepted keep the pump.
    #[cfg(feature = "transport-link-udp")]
    pub fn udp_source_refusals(&self) -> Option<UdpSourceRefusals> {
        match self {
            BoundListener::Udp(demux) => Some(demux.source_refusals()),
            _ => None,
        }
    }

    /// Accept ONE raw transport connection from a *borrowed* listener WITHOUT the
    /// per-scheme SERVER handshake — the non-blocking accept the multi-peer
    /// [`accept_loop`](crate::accept_loop) runs in its `select!` arm. The ws/tls
    /// SERVER handshake is (potentially) slow and peer-controlled, so it is
    /// DEFERRED into the spawned per-face open future ([`AcceptedLink::handshake`])
    /// rather than run here: a stalled handshake never blocks the loop from
    /// accepting the next peer (the "one peer's handshake never blocks another"
    /// invariant the loop doc states). The stream family (tcp/ws/tls) all accept
    /// from the same [`TcpListener`] — only the deferred handshake differs — so the
    /// returned [`AcceptedLink`] carries WHICH handshake to run. The borrowed,
    /// multi-accept counterpart of the consuming one-shot `accept_bound` (which
    /// handshakes inline for the one-shot session-open contract).
    ///
    /// The peer is an [`AcceptedPeer`] (R311y378), not a bare
    /// `std::net::SocketAddr`: the stream family (tcp/ws/tls) accepts from a
    /// `TcpListener` so its peer is an IP `SocketAddr` ([`AcceptedPeer::Ip`]),
    /// but the unix family has no IP peer ([`AcceptedPeer::NonIp`]) — the
    /// "future non-IP variant will revisit the peer type" this doc anticipated.
    /// [`Display`](std::fmt::Display) on [`AcceptedPeer`] renders the log line
    /// uniformly across both.
    pub async fn accept_raw(&mut self) -> io::Result<(AcceptedLink, AcceptedPeer)> {
        Ok(match self {
            BoundListener::Tcp(l) => {
                let (stream, peer) = accept_tcp_on(l).await?;
                (AcceptedLink::Tcp(stream), AcceptedPeer::Ip(peer))
            }
            #[cfg(feature = "transport-link-ws")]
            BoundListener::Ws(l) => {
                let (stream, peer) = accept_tcp_on(l).await?;
                (AcceptedLink::Ws(stream), AcceptedPeer::Ip(peer))
            }
            #[cfg(feature = "transport-link-tls")]
            BoundListener::Tls(l, server_config, policy) => {
                let (stream, peer) = accept_tcp_on(l).await?;
                (
                    AcceptedLink::Tls(stream, server_config.clone(), *policy),
                    AcceptedPeer::Ip(peer),
                )
            }
            // R311y378 — the first non-IP accept: a unix `accept` yields a
            // `UnixStream` with an anonymous peer (discarded by
            // `accept_unixsock_on`), wrapped DIRECTLY (no post-accept handshake,
            // like `tcp`). The peer is `NonIp("unixsock")`.
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            BoundListener::Unixsock(l) => {
                let stream = accept_unixsock_on(l).await?;
                (
                    AcceptedLink::Unixsock(stream),
                    AcceptedPeer::NonIp("unixsock"),
                )
            }
            // R311y379 — the second non-IP accept: `accept_vsock_on` needs
            // `&mut VsockListener` (tokio_vsock's accept is `&mut self`), which
            // the `&mut self` receiver here supplies directly (no Mutex). Direct
            // wrap, anonymous peer -> NonIp, mirroring unixsock.
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            BoundListener::Vsock(l) => {
                let stream = accept_vsock_on(l).await?;
                (AcceptedLink::Vsock(stream), AcceptedPeer::NonIp("vsock"))
            }
            // R311y392 — the MULTI-CLIENT unixpipe accept: await the acceptor
            // task's next completed link (its zenoh-compatible invitation handshake
            // already ran INSIDE the task, so nothing multi-step runs in this
            // cancel-prone `select!` arm). `recv_new_link` is a bare `mpsc::recv`,
            // cancel-safe like the udp / dial-intent helpers -- a `select!`
            // dropping this accept never loses a buffered link (it stays in the
            // channel). On a CLOSED channel (the acceptor task ended) we PARK
            // (`pending`) rather than return `Err`: an `Err` would re-arm the
            // `Step::Accepted(Err)` throttle, exactly the spin the blocking accept
            // now avoids (the R311y380 non-blocking-accept throttle is retired).
            // Direct wrap, anonymous peer -> NonIp, mirroring unixsock/vsock;
            // unixpipe is now mesh-capable (holds N ZID-keyed faces).
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            BoundListener::Unixpipe(acc) => {
                let link = match acc.recv_new_link().await {
                    Some(link) => link,
                    None => std::future::pending::<UnixpipeLink>().await,
                };
                (
                    AcceptedLink::Unixpipe(link),
                    AcceptedPeer::NonIp("unixpipe"),
                )
            }
            // R311y382 — the multi-peer datagram accept: await a NEW src from the
            // demux pump (each `recv_new_face` yields the next distinct peer, so a
            // udp listener now holds N faces — F2's single-shot `Err` is retired).
            // The pump's per-src channel becomes this face's RX (only its own
            // datagrams — F1 cross-talk retired), the shared listener socket its
            // TX, bundled in `UdpAcceptedInputs`. The peer is a REAL IP (the
            // datagram source) -> `AcceptedPeer::Ip`, so a udp accept keys a mesh
            // face.
            //
            // CANCEL-SAFETY: `recv_new_face` is a bare `mpsc::Receiver::recv`,
            // cancel-safe like the loop's `recv_dial_intent` / `recv_reconcile`
            // helpers — a `select!` dropping this accept mid-recv never loses a
            // buffered `NewUdpFace` (it stays in the channel for the next accept).
            // On a CLOSED channel (`None`, the pump died on a `recv_from` error)
            // we PARK (`pending`) rather than return `Err`: an `Err` here would
            // re-arm the `Step::Accepted(Err)` throttle every interval, which is
            // exactly the F2 spin the demux exists to kill. A dead pump means "no
            // more faces will ever come", i.e. stop accepting -- a perpetually
            // pending accept arm, not a throttling one.
            #[cfg(feature = "transport-link-udp")]
            BoundListener::Udp(demux) => {
                let face = match demux.recv_new_face().await {
                    Some(face) => face,
                    None => std::future::pending::<NewUdpFace>().await,
                };
                let peer = face.peer;
                let inputs = demux.wire_inputs(face.inbound_rx);
                (
                    AcceptedLink::UdpDemuxed { inputs, peer },
                    AcceptedPeer::Ip(peer),
                )
            }
            // R311y404 — the QUIC accept, DEFERRED-handshake split (was inline at
            // R311y401): `accept_quic_incoming` does only the cheap connection ARRIVAL
            // (`endpoint.accept()`, no crypto), like tls's cheap TCP accept here. The
            // pending `Incoming` rides the `AcceptedLink::Quic` (with an `Endpoint`
            // keep-alive clone) into the spawned open future, where `handshake` runs
            // the crypto + first bidi stream (`complete_quic_accept`) OFF the accept
            // loop's `select!` — the reason quic is now loop-safe and mesh-capable. The
            // peer is a REAL IP, read from `Incoming::remote_address()` BEFORE the
            // handshake (unlike the old `connection.remote_address()`, which needed the
            // completed connection). `Box`ed (an `Incoming` carries the quinn proto
            // state, matching the boxed DialedLink::Quic on the far side).
            #[cfg(feature = "transport-link-quic")]
            BoundListener::Quic(ep, closes_on_expiration) => {
                let incoming = accept_quic_incoming(ep).await?;
                let peer = incoming.remote_address();
                (
                    AcceptedLink::Quic {
                        incoming: Box::new(incoming),
                        endpoint: ep.clone(),
                        // R2600 — carried one more hop: the chain to watch only
                        // exists once `handshake` has run the crypto.
                        closes_on_expiration: *closes_on_expiration,
                    },
                    AcceptedPeer::Ip(peer),
                )
            }
            // R311y408 — the datagram twin of the `Quic` arm: the cheap connection
            // ARRIVAL (`accept_quic_incoming`, shared with the stream backend since
            // `transport-link-quic-datagram` implies `transport-link-quic`), crypto
            // DEFERRED to `handshake` (`complete_quic_datagram_accept`). Real-IP peer
            // from `Incoming::remote_address()` before the handshake.
            #[cfg(feature = "transport-link-quic-datagram")]
            BoundListener::QuicDatagram(ep, closes_on_expiration) => {
                let incoming = accept_quic_incoming(ep).await?;
                let peer = incoming.remote_address();
                (
                    AcceptedLink::QuicDatagram {
                        incoming: Box::new(incoming),
                        endpoint: ep.clone(),
                        // R2600 — the datagram twin carries it the same hop.
                        closes_on_expiration: *closes_on_expiration,
                    },
                    AcceptedPeer::Ip(peer),
                )
            }
            // R2810 — the reliable UDP arrival, the `Quic` arm's exactly: the
            // plaintext crypto is baked into the endpoint, so the arrival and the
            // deferred completion are the stream backend's own halves.
            #[cfg(feature = "transport-link-udp-reliable")]
            BoundListener::UdpReliable(ep) => {
                let incoming = accept_quic_incoming(ep).await?;
                let peer = incoming.remote_address();
                (
                    AcceptedLink::UdpReliable {
                        incoming: Box::new(incoming),
                        endpoint: ep.clone(),
                    },
                    AcceptedPeer::Ip(peer),
                )
            }
            // R311y805 — the serial accept: the CHEAP half is a local tty open
            // (`open_tty`), and the peer-controlled serial-LINK handshake
            // (await `INIT`, reply `INIT|ACK`) DEFERS to `AcceptedLink::handshake`,
            // the same split tls/quic use for their crypto. A tty open is the one
            // accept in this enum that completes without any peer having arrived,
            // which is precisely why the handshake half must not run here: it is
            // the part that waits.
            //
            // ONE LINK AT A TIME, not one ever (R2722): an accept PARKS while a
            // link accepted off this device is still live and proceeds once that
            // link has dropped, which is upstream's accept-task spin
            // (`io/zenoh-links/zenoh-link-serial/src/unicast.rs`
            // @ `while is_connected.load(Ordering::Acquire) {`) expressed as an
            // await rather than a sleep loop. `pending` and not `Err`, for
            // the R311y382 F2 reason -- an `Err` re-arms the loop's throttle and
            // spins.
            //
            // The park is UNCONDITIONAL rather than a poll, because there is
            // nothing to wake it: this seam has no notification channel from the
            // link, and inventing a sleep-poll here would be a worse answer than
            // upstream's, which at least owns its own accept task. A caller that
            // wants the next peer calls `accept_raw` again AFTER dropping the
            // previous link, which is what the accept loop and `accept_bound`
            // both do, and what the witnesses assert.
            // R2727 — and the device may be one this listener RETAINED rather than
            // one it opens: `release_on_close=false` asks for the tty to outlive
            // its link, which is upstream's `if release_on_close { ZSerial::new(..) }`
            // read the other way round (`unicast.rs` @ `if release_on_close {`) --
            // the re-open is the CONDITIONAL half, not the unconditional one.
            //
            // `take_retained` answers `None` whenever nothing is held, which is
            // every accept under the default key AND the best-effort cases under
            // the non-default one (see `SerialRetainSlot`), so the re-open stays
            // the fallback for both rather than being a second policy.
            //
            // The device is flushed on BOTH paths, unconditionally, because
            // upstream's accept clears: `z-serial-0.3.1` @ `pub async fn accept(&mut self)`
            // clears before it waits for `INIT`. It matters most on the retained
            // path -- a re-used fd still holds whatever the previous peer wrote
            // after its last frame -- and it is cheap and correct on the other.
            // It happens HERE and not in `AcceptedLink::handshake`, which would
            // discard an `INIT` that had legitimately arrived in between.
            //
            // Open-debt 795 -- but it is not upstream's `tcflush`: upstream's
            // initiator writes `INIT` once and its responder never sends the
            // `RESET` that would make it write again, so a clear that also takes an
            // `INIT` already on the wire ends the link before it starts. The tty is
            // therefore opened UNCLEARED (`open_tty`) and flushed by frame
            // (`flush_for_accept`): stale bytes go, the last `INIT` is kept and
            // rides on the port for the handshake to answer first. The two-sided
            // contract is in `serial_pipeline`'s module docs.
            #[cfg(feature = "transport-link-serial")]
            BoundListener::Serial(l) => {
                if l.liveness.is_live() {
                    std::future::pending::<()>().await;
                }
                let mut stream: BoxedSerialStream = match l.liveness.take_retained() {
                    Some(retained) => retained,
                    None => Box::new(open_tty(&l.endpoint)?),
                };
                let early_init = flush_for_accept(&mut *stream)?;
                (
                    AcceptedLink::Serial {
                        stream: SerialPort::accepted_boxed(stream, l.liveness.claim())
                            .with_early_init(early_init),
                        endpoint: l.endpoint.clone(),
                    },
                    AcceptedPeer::NonIp("serial"),
                )
            }
            // The next stream the program accepted. Cancel-safe as the accept loop's `select!`
            // needs: a stream is taken only by the poll that returns it.
            #[cfg(feature = "transport-link-app")]
            BoundListener::App(l) => {
                let (stream, _remote) = l.accept().await?;
                let peer = match stream
                    .remote_address()
                    .and_then(|address| address.parse::<std::net::SocketAddr>().ok())
                {
                    Some(address) => AcceptedPeer::Ip(address),
                    None => AcceptedPeer::NonIp("app-stream"),
                };
                (AcceptedLink::App(stream), peer)
            }
            // The next source the program accepted, keyed by the address it named for it.
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            BoundListener::AppDatagram(l) => {
                let (link, remote) = l.accept_datagram().await?;
                let peer = match remote
                    .split_once('/')
                    .and_then(|(_, address)| address.parse::<std::net::SocketAddr>().ok())
                {
                    Some(address) => AcceptedPeer::Ip(address),
                    None => AcceptedPeer::NonIp("app-datagram"),
                };
                (AcceptedLink::AppDatagram(link), peer)
            }
        })
    }

    // R2355 — `into_tcp` is GONE, and its own doc had asked for that: "Generalizing
    // `accept_loop` to accept every `BoundListener` variant retires this accessor."
    // R311y376 did the generalizing; the accessor outlived it by pointing at a
    // caller that was never the multi-peer loop at all. Its last user was the
    // demo's SEQUENTIAL storage-host seam, which now borrows the `BoundListener`
    // through `accept_bound_on` like its two siblings, so nothing in the tree
    // projects a listen endpoint down to tcp any more. Deleting it rather than
    // leaving it unused is the point: an accessor whose whole body is a typed
    // `Unsupported` for seven schemes is a gap that reads as a feature.
}

/// A raw transport connection accepted from a [`BoundListener`], carrying the
/// deferred per-scheme SERVER handshake — the in-flight state between
/// [`BoundListener::accept_raw`] (the fast, non-blocking accept the multi-peer
/// [`accept_loop`](crate::accept_loop) runs in its `select!` arm) and
/// [`Self::handshake`] (the ws/tls SERVER handshake, deferred to the spawned
/// per-face open future so a slow/stalled handshake never blocks the accept
/// loop). [`Self::handshake`] completes it into the SAME [`DialedLink`] the
/// consuming one-shot `accept_bound` yields inline — the split exists ONLY so
/// the loop can move the (potentially slow, peer-controlled) handshake off its
/// accept path. The accept-side counterpart of [`DialedLink`] mid-flight; the
/// stream family only (tcp/ws/tls all accept from a [`TcpListener`]).
pub enum AcceptedLink {
    /// A raw accepted TCP stream — no post-accept handshake; [`Self::handshake`]
    /// wraps it directly as [`DialedLink::Tcp`].
    Tcp(TcpStream),
    /// A raw accepted TCP stream awaiting the RFC6455 SERVER upgrade
    /// ([`accept_ws`]); [`Self::handshake`] runs it into [`DialedLink::Ws`].
    #[cfg(feature = "transport-link-ws")]
    Ws(TcpStream),
    /// A raw accepted TCP stream awaiting the rustls SERVER handshake
    /// ([`accept_tls`]) with the cert carried since bind; [`Self::handshake`] runs
    /// it into [`DialedLink::Tls`].
    #[cfg(feature = "transport-link-tls")]
    /// R2608 — `close_link_on_expiration`, carried from the listen locator
    /// through [`BoundListener::Tls`] to the handshake that produces the link.
    Tls(TcpStream, Arc<ServerConfig>, TlsAcceptPolicy),
    /// A raw accepted unix-domain stream — NO post-accept handshake (like
    /// [`Self::Tcp`]); [`Self::handshake`] wraps it directly as
    /// [`DialedLink::Unixsock`] (R311y378).
    #[cfg(all(feature = "transport-link-unixsock", unix))]
    Unixsock(UnixStream),
    /// A raw accepted AF_VSOCK stream — NO post-accept handshake (like
    /// [`Self::Tcp`] / [`Self::Unixsock`]); [`Self::handshake`] wraps it
    /// directly as [`DialedLink::Vsock`] (R311y379).
    #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
    Vsock(VsockStream),
    /// A connected unix named-pipe (FIFO-pair) link — NO post-accept handshake
    /// (like [`Self::Tcp`] / [`Self::Unixsock`] / [`Self::Vsock`]);
    /// [`Self::handshake`] wraps it directly as [`DialedLink::Unixpipe`]
    /// (R311y380). Already a connected [`UnixpipeLink`] (the FIFO open IS the
    /// rendezvous), unlike the stream family's raw `TcpStream` awaiting a wrap.
    #[cfg(all(feature = "transport-link-unixpipe", unix))]
    Unixpipe(UnixpipeLink),
    /// An ACCEPTED datagram face from the multi-peer demux listener — NO
    /// post-accept handshake (like [`Self::Tcp`]); [`Self::handshake`] wraps it
    /// directly as [`DialedLink::UdpDemuxed`] (R311y382). Carries the
    /// [`UdpAcceptedInputs`] (the pump's per-src channel + a shared listener
    /// socket clone + the pump keep-alive) — NOT an owned socket like the dial
    /// side's [`DialedLink::Udp`], because the demux pump owns the socket. `peer`
    /// is the datagram source the pump keyed this face on.
    #[cfg(feature = "transport-link-udp")]
    UdpDemuxed {
        inputs: UdpAcceptedInputs,
        peer: std::net::SocketAddr,
    },
    /// A pending QUIC connection ARRIVAL awaiting its DEFERRED crypto handshake
    /// (R311y404, was a completed inline link at R311y401) — the quinn `Incoming`
    /// that [`BoundListener::accept_raw`] took off `endpoint.accept()` WITHOUT
    /// running the crypto, plus the [`Endpoint`] keep-alive clone the resulting
    /// [`QuicLink`] needs. [`Self::handshake`] runs the crypto + first bidi stream
    /// (`complete_quic_accept`) into [`DialedLink::Quic`], deferred off the accept
    /// loop like the ws/tls SERVER handshake — the split that makes quic
    /// mesh-capable. The `Incoming` is `Box`ed (it carries the quinn proto state),
    /// matching the boxed [`DialedLink::Quic`] the handshake yields.
    #[cfg(feature = "transport-link-quic")]
    Quic {
        incoming: Box<Incoming>,
        endpoint: Endpoint,
        /// R2600 — `close_link_on_expiration`, carried from the listen locator
        /// through [`BoundListener::Quic`]. It rides this far because the peer's
        /// certificate chain does not exist until [`Self::handshake`] has run
        /// the crypto, which is the first moment there is an expiry to watch.
        closes_on_expiration: bool,
    },
    /// A pending QUIC-DATAGRAM connection ARRIVAL awaiting its DEFERRED crypto
    /// handshake (R311y408) — the datagram twin of [`Self::Quic`]. Identical shape
    /// (the quinn `Incoming` [`BoundListener::accept_raw`] took off
    /// `endpoint.accept()` WITHOUT crypto + the [`Endpoint`] keep-alive clone);
    /// [`Self::handshake`] runs the crypto ([`complete_quic_datagram_accept`]) into
    /// [`DialedLink::QuicDatagram`], deferred off the accept loop like `Quic`. It
    /// drops the `accept_bi` the reliable path runs — datagrams open no stream.
    #[cfg(feature = "transport-link-quic-datagram")]
    QuicDatagram {
        incoming: Box<Incoming>,
        endpoint: Endpoint,
        /// R2600 — the datagram twin of [`Self::Quic`]'s field, same journey.
        closes_on_expiration: bool,
    },
    /// R2810 — a pending RELIABLE UDP connection arrival awaiting its deferred
    /// handshake: [`Self::Quic`]'s shape without the expiry flag (see
    /// [`BoundListener::UdpReliable`]). [`Self::handshake`] completes it into
    /// [`DialedLink::UdpReliable`].
    #[cfg(feature = "transport-link-udp-reliable")]
    UdpReliable {
        incoming: Box<Incoming>,
        endpoint: Endpoint,
    },
    /// An OPEN tty awaiting its DEFERRED serial-LINK handshake (R311y805) — the
    /// `SerialStream` [`BoundListener::accept_raw`] opened WITHOUT waiting for the
    /// peer, plus the [`SerialEndpoint`] it was opened from (a `SerialStream`
    /// exposes no device name, and the downstream `wire_serial_stream` needs it for
    /// the adminspace `{src,dst}` pair). [`Self::handshake`] drives
    /// `SerialRole::Responder` — await `INIT`, reply `INIT|ACK` — into
    /// [`DialedLink::Serial`].
    ///
    /// The deferral is not a mirror of tls/quic's for its own sake: this handshake
    /// is UNBOUNDED (it retries on `RESET` the way `_z_connect_serial` does,
    /// serial_protocol.c:255-280), so running it in the accept path would block on
    /// a peer that may never come. It also runs BEFORE the zenoh transport, which
    /// no other scheme's does.
    ///
    /// R2722 — the [`SerialPort`] here ALWAYS carries a guard, because this
    /// variant is only ever produced by a listener's accept. That the type
    /// merely allows the guard to be absent is what lets the dial side share it.
    #[cfg(feature = "transport-link-serial")]
    Serial {
        stream: SerialPort,
        endpoint: SerialEndpoint,
    },
    /// A stream the program accepted on a [`BoundListener::App`]; no post-accept handshake.
    #[cfg(feature = "transport-link-app")]
    App(AppStream),
    /// A source the program accepted on a [`BoundListener::AppDatagram`]; no post-accept
    /// handshake.
    #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
    AppDatagram(crate::app_link::AppDatagram),
}

impl AcceptedLink {
    /// Run the deferred per-scheme SERVER handshake, yielding the SAME
    /// [`DialedLink`] the dial side produces (so the downstream `wire_*` split is
    /// shared, dialed or accepted) — the acceptor twin of [`dial_locator`]'s
    /// per-scheme client handshake, and the mechanism SSOT the consuming one-shot
    /// `accept_bound` also drives. Runs in the spawned per-face open future (not
    /// the accept loop's `select!` arm), so a slow ws/tls/quic handshake never stalls
    /// accepting the next peer.
    pub async fn handshake(self) -> io::Result<DialedLink> {
        let dialed = match self {
            AcceptedLink::Tcp(stream) => DialedLink::Tcp(stream),
            #[cfg(feature = "transport-link-ws")]
            AcceptedLink::Ws(stream) => DialedLink::Ws(Box::new(accept_ws(stream).await?)),
            #[cfg(feature = "transport-link-tls")]
            AcceptedLink::Tls(stream, server_config, policy) => {
                // R2608 — the listen locator's own policy, carried through the
                // bind. The chain this watches is the CLIENT's, so it is the
                // mTLS case; without a client certificate the fold finds no
                // chain and nothing arms, which is upstream's behaviour too.
                // R2609 — and the handshake bound applies HERE, which is the
                // only place the rustls server handshake runs.
                DialedLink::Tls(
                    Box::new(accept_tls(stream, server_config, policy.handshake_timeout).await?),
                    policy.closes_on_expiration,
                )
            }
            // No post-accept handshake — a `UnixStream` is wrapped directly, the
            // acceptor mirror of `dial_locator`'s direct `DialedLink::Unixsock`
            // (R311y378).
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            AcceptedLink::Unixsock(stream) => DialedLink::Unixsock(stream),
            // Direct wrap, the acceptor mirror of dial_locator's
            // `DialedLink::Vsock` (R311y379).
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            AcceptedLink::Vsock(stream) => DialedLink::Vsock(stream),
            // Direct wrap, the acceptor mirror of dial_locator's
            // `DialedLink::Unixpipe` (R311y380) — the FIFO link is already
            // connected, so like unixsock/vsock there is nothing to handshake.
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            AcceptedLink::Unixpipe(link) => DialedLink::Unixpipe(link),
            // Direct wrap (R311y382) — an accepted demux face has no server
            // handshake; the pump already queued its first datagram (the InitSyn)
            // on the channel, which `wire_udp_demuxed`'s read driver reads as
            // frame one.
            #[cfg(feature = "transport-link-udp")]
            AcceptedLink::UdpDemuxed { inputs, peer } => DialedLink::UdpDemuxed { inputs, peer },
            // R311y404 — the DEFERRED QUIC handshake (was a direct wrap at R311y401,
            // when the crypto ran inline in accept_raw): `complete_quic_accept` drives
            // the crypto (`incoming.await`) + accepts the first bidi stream here, in
            // the spawned open future, so a slow peer handshake never stalls the accept
            // loop — the ws/tls-server-handshake analogue. Yields the SAME
            // `DialedLink::Quic` the dial side produces (shared downstream wiring).
            #[cfg(feature = "transport-link-quic")]
            AcceptedLink::Quic {
                incoming,
                endpoint,
                closes_on_expiration,
            } => {
                let mut link = complete_quic_accept(*incoming, endpoint).await?;
                // R2600 — the ACCEPT half of `close_link_on_expiration`. This is
                // the first moment the peer's chain exists: the crypto has just
                // run, so `peer_identity` can answer. Arming only the dial half
                // would leave a listener serving a peer whose identity expired,
                // while the config-key gate — which credits a `const`, not a
                // reader (open-debt 726) — reported the key as honoured.
                if closes_on_expiration {
                    arm_expiry_close(&link.connection, &mut link.expiry);
                }
                DialedLink::Quic(Box::new(link))
            }
            // R311y408 — the DEFERRED QUIC-DATAGRAM handshake, the datagram twin of
            // the `Quic` arm: `complete_quic_datagram_accept` drives the crypto
            // (`incoming.await`) in the spawned open future, minus the `accept_bi`
            // (datagrams open no stream). Yields the SAME `DialedLink::QuicDatagram`
            // the dial side produces (shared downstream `wire_quic_datagram`).
            #[cfg(feature = "transport-link-quic-datagram")]
            AcceptedLink::QuicDatagram {
                incoming,
                endpoint,
                closes_on_expiration,
            } => {
                let mut link = complete_quic_datagram_accept(*incoming, endpoint).await?;
                // R2600 — the datagram twin arms at the same moment.
                if closes_on_expiration {
                    arm_expiry_close(&link.connection, &mut link.expiry);
                }
                DialedLink::QuicDatagram(Box::new(link))
            }
            // R2810 — the deferred reliable UDP handshake: the QUIC stream
            // completion (`incoming.await`, then `accept_bi`) under the plaintext
            // session the endpoint carries.
            #[cfg(feature = "transport-link-udp-reliable")]
            AcceptedLink::UdpReliable { incoming, endpoint } => {
                DialedLink::UdpReliable(Box::new(complete_quic_accept(*incoming, endpoint).await?))
            }
            // R311y805 — the DEFERRED serial-LINK handshake, the Responder half of
            // the exchange `dial_serial` drives as Initiator: await `INIT`, reply
            // `INIT|ACK`, and leave the stream positioned exactly at the first
            // post-handshake byte so the zenoh transport bytes reach the split read
            // half intact. Composing it here with the accept's tty open reproduces
            // `serial_pipeline::accept_serial` exactly -- that one-call form stays
            // for callers holding their own endpoint; this seam needs the halves
            // apart. Yields the SAME `DialedLink::Serial` the dial side produces, so
            // `wire_dialed_link_with_rx` is shared.
            #[cfg(feature = "transport-link-serial")]
            AcceptedLink::Serial {
                mut stream,
                endpoint,
            } => {
                // An `INIT` the accept's flush kept is answered first (open-debt 795).
                let early_init = stream.take_early_init();
                drive_serial_handshake_from(stream.stream_mut(), SerialRole::Responder, early_init)
                    .await?;
                DialedLink::Serial { stream, endpoint }
            }
            #[cfg(feature = "transport-link-app")]
            AcceptedLink::App(stream) => DialedLink::App(stream),
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            AcceptedLink::AppDatagram(link) => DialedLink::AppDatagram(link),
        };
        dialed.holding_its_peer_name()
    }

    // ⛔ R2723 — `AcceptedLink::supports_mesh_multi_peer` IS GONE, and it went
    // because its only consumer went with it. It was the accept loop's runtime
    // backstop: the loop dropped any link whose acceptor could not yield N
    // CONCURRENT peers. R2722 gave the serial listener link-liveness feedback, so
    // a one-at-a-time acceptor feeds the loop like any other and the loop stopped
    // asking. What remained was a `pub` predicate whose only callers were the two
    // tests asserting it — a rule with no subject, which this tree strikes rather
    // than keeps (R311y794 did the same to the SPDX `runtime/**` clause).
    //
    // The FACT it stated is not lost and is not duplicated either: its BIND-time
    // twin `BoundListener::supports_mesh_multi_peer` still carries it, still has
    // a wildcard-free match forcing a new transport to declare its cadence, and
    // now REPORTS that cadence to an operator instead of refusing the listen.
    // Every `AcceptedLink` comes from a `BoundListener` accept, so one
    // declaration is the whole truth and two was the duplication that let three
    // comments about this predicate go stale together.

    /// The one-shot `accept_bound`'s "accepted peer {peer}{note}" log suffix —
    /// `""` for tcp, `"; ws server upgrade"` / `"; tls server handshake"` for the
    /// handshaking schemes (the completion-witness wording R311y375 obs#1 pinned,
    /// logged AFTER [`Self::handshake`] succeeds). A variant->note SSOT so the
    /// one-shot log stays byte-exact after delegating its accept+handshake
    /// mechanics to [`Self::handshake`].
    fn server_handshake_note(&self) -> &'static str {
        match self {
            AcceptedLink::Tcp(_) => "",
            #[cfg(feature = "transport-link-ws")]
            AcceptedLink::Ws(_) => "; ws server upgrade",
            #[cfg(feature = "transport-link-tls")]
            AcceptedLink::Tls(..) => "; tls server handshake",
            // Direct wrap, no server handshake (like tcp) — no completion note.
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            AcceptedLink::Unixsock(_) => "",
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            AcceptedLink::Vsock(_) => "",
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            AcceptedLink::Unixpipe(_) => "",
            #[cfg(feature = "transport-link-udp")]
            AcceptedLink::UdpDemuxed { .. } => "",
            // R311y404 — quic now DEFERS its crypto handshake to `handshake`
            // (`complete_quic_accept`), like tls, so it earns a completion witness note
            // (was `""` when the crypto ran inline in accept_raw). Mirrors the tls
            // wording; logged after the deferred handshake succeeds.
            #[cfg(feature = "transport-link-quic")]
            AcceptedLink::Quic { .. } => "; quic server handshake",
            // R311y408 — the datagram twin defers its crypto to `handshake` too, so
            // it earns the same completion-witness note (datagram-tagged).
            #[cfg(feature = "transport-link-quic-datagram")]
            AcceptedLink::QuicDatagram { .. } => "; quic-datagram server handshake",
            #[cfg(feature = "transport-link-udp-reliable")]
            AcceptedLink::UdpReliable { .. } => "; udp-reliable server handshake",
            // R311y805 — serial defers a handshake too, but a LINK-level one (the
            // `INIT` / `INIT|ACK` exchange that precedes the zenoh transport), so
            // the note says which layer it completed rather than borrowing the
            // crypto wording.
            #[cfg(feature = "transport-link-serial")]
            AcceptedLink::Serial { .. } => "; serial link handshake",
            #[cfg(feature = "transport-link-app")]
            AcceptedLink::App(_) => "",
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            AcceptedLink::AppDatagram(_) => "",
        }
    }
}

/// The link schemes THIS BUILD can actually bind and dial, derived from the
/// very `#[cfg]` predicates that gate the [`dial_locator`] / [`bind_locator`]
/// arms below — not from a list of what zenoh carries.
///
/// R2070 (open-debt item 487) — the distinction has a cost that was measured
/// rather than argued. `zenoh_config::ZENOH_LINK_PROTOCOLS` names the nine
/// schemes a stock zenoh 1.5.0 can carry, and it is RIGHT for the emit
/// direction: a config generated for a real zenohd is coherent whatever this
/// build compiled in. But wz's own links are every one of them a cargo
/// feature, and the default build carries only `tcp` + `udp`. So a config
/// naming `vsock/...` passed `validate()` clean and then failed at bind —
/// exactly the post-start log line that verdict exists to precede.
///
/// It also answers the census question "which links does wz support", which
/// is not the same question as "which does this build have". A 2026-08-23
/// external review read the tree and reported `ws` as an ABSENT transport;
/// `ws` is implemented, gated, and has two zenohd interop witnesses, but it
/// is not a default feature, so a reader looking at default-build symbols
/// could not tell it from a gap. A list the build derives cannot mislead
/// that way: it says what THIS build has, and the feature that turns it on
/// is named right next to it.
///
/// The scheme set is deliberately NOT one-to-one with the feature set:
/// `transport-link-quic-datagram` adds no scheme, because its link declares
/// the prefix `"quic"` and shares it with the stream backend (the same
/// reason `ZENOH_LINK_PROTOCOLS` omits it).
///
/// Bound to reality by `zenoh_config`'s
/// `the_compiled_in_scheme_census_agrees_with_what_bind_locator_does`, which
/// asks `bind_endpoint` once per upstream scheme instead of re-reading this
/// list — so a backend added without a line here fails a test rather than
/// answering a config question wrongly. It lives over there because that is
/// where the OTHER list (`ZENOH_LINK_PROTOCOLS`) is in scope, and the point
/// of the check is that the two disagree in a known way.
pub const COMPILED_IN_LINK_SCHEMES: &[&str] = &[
    // `tcp` carries no arm-level cfg: this whole module is gated on
    // `transport-link-tcp`, so reaching this constant IS the tcp predicate.
    "tcp",
    #[cfg(feature = "transport-link-udp")]
    "udp",
    #[cfg(feature = "transport-link-tls")]
    "tls",
    #[cfg(feature = "transport-link-quic")]
    "quic",
    #[cfg(feature = "transport-link-serial")]
    "serial",
    #[cfg(all(feature = "transport-link-unixsock", unix))]
    "unixsock-stream",
    #[cfg(all(feature = "transport-link-unixpipe", unix))]
    "unixpipe",
    #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
    "vsock",
    #[cfg(feature = "transport-link-ws")]
    "ws",
];

/// The sentence every cfg-off arm of [`dial_locator`] / [`bind_locator`] puts
/// in its `Unsupported` error, minus the feature name. It is what tells a
/// "this build lacks the backend" refusal apart from "the address did not
/// take" or "no cert was supplied", and so it is the discriminator
/// [`COMPILED_IN_LINK_SCHEMES`] is checked against.
pub const NOT_COMPILED_IN_MARKER: &str = "requires the transport-link-";

/// Dial a parsed [`AnyLocator`] to its raw transport — the mode-agnostic dial
/// seam, dispatching on the locator's scheme.
///
/// `Ip(Proto::Tcp)` returns a connected [`TcpStream`] (split downstream by
/// [`wire_dialed_link_with_rx`] via `wire_tcp_stream`, per the R311et raw-dial
/// decision: the stream is dialed once and the split shape is chosen by the
/// consumer, not buried inside a unified driver).
///
/// `Ip(Proto::Udp)` binds an ephemeral local socket targeting the locator's
/// peer ([`dial_udp`]) when the `transport-link-udp` feature is compiled in;
/// downstream [`wire_udp_socket`] shares it into the read/write drivers. With
/// the feature off, a `udp/...` locator surfaces a typed `Unsupported` error
/// rather than silently mis-dialing.
///
/// `Serial` (R311nv, `transport-link-serial`) opens the tty and drives the
/// serial-link handshake to Connected ([`dial_serial`]) before wrapping the
/// stream — the one transport that handshakes at dial time, so the steady
/// state stays uniform. A `serial/...` string only reaches this arm when the
/// feature is on; otherwise it never parses to [`AnyLocator::Serial`].
///
/// `cfg` (R311oc) supplies out-of-band dial material a locator string cannot
/// carry — the TLS client config a `tls/...` dial needs, or the QUIC client
/// config a `quic/...` dial needs (R311xk). Cert-free transports
/// (tcp/udp/ws/serial/unixsock/vsock) ignore it; `tls` reads `cfg.tls` and
/// `quic` reads `cfg.quic` (absent => typed `Unsupported`). This is what lets
/// the dial seam handle EVERY transport uniformly — pico threads the same
/// material via `session_cfg`.
///
/// R2590 — every IP-family arm resolves the locator's socket options through
/// [`LinkSocket::resolve`] INSIDE the arm, after its feature gate and its cert
/// check, so a scheme this build cannot dial still answers `Unsupported` before
/// any `#bind=` lookup or `iface`-with-`bind` refusal is reached.
///
/// The dial is made on the heap and its type erased: a dial is the link layer's one door, called
/// from every role of a node (the face loop's dials, the C ABI's, a reconnect), and behind the box
/// it is one compiled body that no caller inlines a copy of. One allocation a dial, beside the
/// connection it makes.
pub fn dial_locator(
    locator: AnyLocator,
    cfg: &DialConfig,
) -> std::pin::Pin<Box<dyn core::future::Future<Output = io::Result<DialedLink>> + Send + '_>> {
    Box::pin(async move { dial_locator_on(locator, cfg).await?.holding_its_peer_name() })
}

/// The body of [`dial_locator`].
async fn dial_locator_on(locator: AnyLocator, cfg: &DialConfig) -> io::Result<DialedLink> {
    // R2592 — `cfg` is read by every IP arm now (its per-link-kind defaults),
    // so the discard that silenced it on a build without tls or quic is gone.
    match locator {
        AnyLocator::Ip(ip) => match ip.proto {
            Proto::Tcp => Ok(DialedLink::Tcp(
                dial_tcp(ip.addr, &cfg.link_socket(ip.socket(), ip.proto).await?).await?,
            )),
            #[cfg(feature = "transport-link-udp")]
            Proto::Udp => Ok(DialedLink::Udp {
                socket: dial_udp(ip.addr, &cfg.link_socket(ip.socket(), ip.proto).await?).await?,
                peer: ip.addr,
            }),
            #[cfg(not(feature = "transport-link-udp"))]
            Proto::Udp => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "udp session-open requires the transport-link-udp feature",
            )),
            // `tls/...` dials with the locator's own material, else the ambient
            // `cfg.tls`, else the public roots (`tls_dial_client_config`).
            // `dial_tls` stays the primitive; this arm orchestrates it.
            #[cfg(feature = "transport-link-tls")]
            Proto::Tls => Ok(DialedLink::Tls(
                Box::new(
                    dial_tls(
                        ip.addr,
                        tls_dial_client_config(ip.tls(), cfg.tls.as_ref()).await?,
                        tls_dial_server_name(cfg.tls.as_ref(), ip.addr)?,
                        &cfg.link_socket(ip.socket(), ip.proto).await?,
                    )
                    .await?,
                ),
                // R2608 — the dial tail decides whether this link watches
                // the PEER's chain, exactly as the quic arms read it, over
                // the tls kind's own setting.
                cfg.link_defaults.closes_on_expiration(ip.proto, ip.tls()),
            )),
            // With the backend feature off, the same `Unsupported` shape as the
            // udp arm — `tls/...` still parses, only its dial is absent.
            #[cfg(not(feature = "transport-link-tls"))]
            Proto::Tls => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "tls session-open requires the transport-link-tls feature",
            )),
            // R311ob — UNLIKE tls, a `ws/...` locator dials directly here: WS
            // needs no cert config, so `dial_ws` (TCP connect + RFC6455 client
            // handshake) builds the link from the addr alone, exactly as `udp`
            // does. With the backend feature off, a typed `Unsupported` (same
            // shape as the udp arm), keeping the match exhaustive.
            #[cfg(feature = "transport-link-ws")]
            Proto::Ws => Ok(DialedLink::Ws(Box::new(
                dial_ws(ip.addr, &cfg.link_socket(ip.socket(), ip.proto).await?).await?,
            ))),
            #[cfg(not(feature = "transport-link-ws"))]
            Proto::Ws => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "ws session-open requires the transport-link-ws feature",
            )),
            // R311xk — `quic/...` dials from the locator when `cfg.quic` supplies
            // the TLS-1.3 + ALPN rustls client config + SNI name (the tls model;
            // QUIC mandates a cert). Absent config => typed `Unsupported`, so a
            // QUIC dial is opt-in. `dial_quic` (build a client endpoint, connect,
            // open the one bidi stream) is the primitive; this arm orchestrates
            // it. Numeric only here (the `Named` arm below keeps the deferred
            // name dial); the SNI comes from `cfg.quic` (like `tls`), not the
            // numeric locator.
            #[cfg(feature = "transport-link-quic")]
            // R2599 — the crypto comes from ONE seam now: the locator's own
            // material first, the ambient `cfg.quic` under it. The former
            // `None => Unsupported` arm lives inside that seam, so a locator
            // carrying its own certificate material dials with no ambient
            // config at all.
            Proto::Quic => {
                let client_config = quic_dial_client_config(ip.tls(), cfg.quic.as_ref()).await?;
                let server_name = quic_dial_server_name(cfg.quic.as_ref(), ip.addr);
                let mut link = dial_quic_with_streams(
                    ip.addr,
                    client_config,
                    &server_name,
                    &cfg.link_socket(ip.socket(), ip.proto).await?,
                    ip.quic_streams,
                )
                .await?;
                // R2600 — arm the expiry watcher HERE, where the locator that
                // carries the policy and the connection it applies to are both
                // in scope. The peer's chain is only readable once the
                // handshake has completed, which is why this follows the dial
                // rather than riding the config.
                if cfg.link_defaults.closes_on_expiration(ip.proto, ip.tls()) {
                    arm_expiry_close(&link.connection, &mut link.expiry);
                }
                Ok(DialedLink::Quic(Box::new(link)))
            }
            // With the backend off, the same `Unsupported` shape as the tls/udp
            // arms — `quic/...` still parses, only its dial is absent.
            #[cfg(not(feature = "transport-link-quic"))]
            Proto::Quic => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "quic session-open requires the transport-link-quic feature",
            )),
            // R311y8 — `quic-datagram/...` dials from the locator when `cfg.quic`
            // supplies the cert (the SAME TLS-1.3 config as the `quic` stream
            // backend; quic-datagram implies transport-link-quic, so the field
            // is present). Absent config => typed `Unsupported`, like `quic`.
            // `dial_quic_datagram` (build a client endpoint, connect — no bidi
            // stream) is the primitive; this arm orchestrates it.
            #[cfg(feature = "transport-link-quic-datagram")]
            // R2599 — the datagram twin of the arm above, through the same
            // seam: the two schemes share `cfg.quic`, and they now share the
            // locator layer over it.
            Proto::QuicDatagram => {
                let client_config = quic_dial_client_config(ip.tls(), cfg.quic.as_ref()).await?;
                let server_name = quic_dial_server_name(cfg.quic.as_ref(), ip.addr);
                let mut link = dial_quic_datagram(
                    ip.addr,
                    client_config,
                    &server_name,
                    &cfg.link_socket(ip.socket(), ip.proto).await?,
                )
                .await?;
                // R2600 — the datagram twin arms the same watcher: both schemes
                // hold a `quinn::Connection`, and an expired peer identity is
                // no more acceptable under datagrams than under streams.
                if cfg.link_defaults.closes_on_expiration(ip.proto, ip.tls()) {
                    arm_expiry_close(&link.connection, &mut link.expiry);
                }
                Ok(DialedLink::QuicDatagram(Box::new(link)))
            }
            // With the backend off, the same `Unsupported` shape as the quic/tls
            // arms — `quic-datagram/...` still parses, only its dial is absent.
            #[cfg(not(feature = "transport-link-quic-datagram"))]
            Proto::QuicDatagram => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "quic-datagram session-open requires the transport-link-quic-datagram feature",
            )),
            // R2810 — `udp/...?rel=1` dials upstream's reliable UDP link, from
            // the locator alone: the plaintext session needs no certificate on
            // either side, which is why this arm reads no `cfg.quic`. The TLS
            // name is the address, as upstream's is (`get_quic_host`); nothing
            // checks it. With the backend off this is `Unsupported`, NEVER a
            // fall back to plain UDP: the peer is listening on QUIC and would
            // read a datagram as a malformed packet.
            #[cfg(feature = "transport-link-udp-reliable")]
            Proto::UdpReliable => Ok(DialedLink::UdpReliable(Box::new(
                dial_udp_reliable_with_streams(
                    ip.addr,
                    &ip.addr.ip().to_string(),
                    &cfg.link_socket(ip.socket(), ip.proto).await?,
                    ip.quic_streams,
                )
                .await?,
            ))),
            #[cfg(not(feature = "transport-link-udp-reliable"))]
            Proto::UdpReliable => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "reliable udp (rel=1) session-open requires the transport-link-udp-reliable feature",
            )),
        },
        // R311ps — a DNS-named IP-family endpoint (`tcp/example.org:7447`). The
        // no_std parser classified the address token as a NAME; resolution is a
        // std-layer concern, so a `tcp` name dials via the std-resolver host
        // dial [`dial_tcp_host`] (which feeds the addr string to the resolver).
        // The `Tcp` arm is unconditional like the `Ip(Proto::Tcp)` arm above —
        // tcp is the always-on baseline stream transport.
        //
        // R311y601 — every remaining proto is wired here too, closing the
        // "`<proto>/HOST` DNS dial is Unsupported" residual the transport-link
        // atoms have carried since R311y305. zenoh resolves a locator name for
        // EVERY link family, not just tcp — `get_tls_addr`
        // (`io/zenoh-links/zenoh-link-tls/src/utils.rs:590`), `get_ws_addr`
        // (`zenoh-link-ws/src/lib.rs:79`) and `get_quic_addr`
        // (`io/zenoh-link-commons/src/quic/utils.rs` @ `pub async fn get_quic_addr`)
        // are the same `lookup_host` call
        // three times — so refusing one was a parity gap, not a narrowing. The
        // backend primitives take a `SocketAddr`, so each arm resolves through
        // the [`resolve_locator_addrs`] SSOT and walks the candidates with
        // [`first_reachable`]; the arm is otherwise its numeric twin verbatim.
        //
        // The match is EXHAUSTIVE per proto, with a `#[cfg(not(..))]` twin for
        // each backend — the shape `dial_locator`'s `Ip` arm and `bind_locator`
        // both already use, and the reason the former `other` catch-all is gone:
        // a NEW `Proto` variant must force a compile-time decision here rather
        // than silently inheriting "name dial unsupported" (the R311y408 lesson,
        // applied to the second match in this function).
        AnyLocator::Named {
            proto,
            host,
            port,
            socket,
            // R2496 — the retry tail is the RE-DIAL schedule's input, and this
            // arm is a single dial (or bind): it has no schedule to layer over.
            retry: _,
            // R2599 — the certificate material the quic-family arms below lay
            // over the ambient config. The cfg-twin is the shape every sibling
            // here uses: with no consumer compiled, a bound-but-unused field is
            // an error under `-D warnings`.
            // R2606 — the tls arm is now a consumer too, so the gate is the
            // UNION rather than quic alone (open-debt 730's class).
            #[cfg(any(feature = "transport-link-quic", feature = "transport-link-tls"))]
            tls,
            #[cfg(not(any(feature = "transport-link-quic", feature = "transport-link-tls")))]
                tls: _,
            // R2944 — the QoS metadata is the ESTABLISHMENT's input, not the
            // link's: the dial caller stages it into the link's offer.
            qos: _,
            // The stream keys choose the offer of the quic-family arms below,
            // the reliable udp one included (its feature implies quic's); the
            // same cfg-twin as `tls`, for the same reason.
            #[cfg(feature = "transport-link-quic")]
            quic_streams,
            #[cfg(not(feature = "transport-link-quic"))]
                quic_streams: _,
        } => match proto {
            Proto::Tcp => Ok(DialedLink::Tcp(
                dial_tcp_host(
                    &format!("{host}:{port}"),
                    &cfg.link_socket(named_options(&socket), proto).await?,
                )
                .await?,
            )),
            // R311y524 — a `udp/<name>:<port>` dial resolves like tcp's. pico
            // treats a named UDP endpoint as ordinary, resolving it through
            // `getaddrinfo(.., SOCK_DGRAM, IPPROTO_UDP)`
            // (`src/link/transport/udp/udp_posix.c:32-40`), so rejecting one was
            // a parity gap rather than a deliberate narrowing. The resolved
            // address is carried out of the dial because `DialedLink::Udp` needs
            // the concrete peer, which a name cannot supply.
            #[cfg(feature = "transport-link-udp")]
            Proto::Udp => {
                let (socket, peer) = dial_udp_host(
                    &format!("{host}:{port}"),
                    &cfg.link_socket(named_options(&socket), proto).await?,
                )
                .await?;
                Ok(DialedLink::Udp { socket, peer })
            }
            #[cfg(not(feature = "transport-link-udp"))]
            Proto::Udp => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "udp session-open requires the transport-link-udp feature",
            )),
            // A `ws/NAME:port` dial: resolve, then the numeric arm's `dial_ws`
            // (TCP connect + RFC6455 client handshake) per candidate. The
            // request URI `dial_ws` builds carries the RESOLVED address, exactly
            // as zenoh's `get_ws_url` does — it formats the URL from
            // `get_ws_addr(..)`, the resolved `SocketAddr`, not from the name
            // (`zenoh-link-ws/src/lib.rs:86-93`).
            #[cfg(feature = "transport-link-ws")]
            Proto::Ws => {
                let addrs = resolve_locator_addrs(&host, port).await?;
                let link_socket = &cfg.link_socket(named_options(&socket), proto).await?;
                Ok(DialedLink::Ws(Box::new(
                    first_reachable(addrs, &format!("ws/{host}:{port}"), |addr| {
                        dial_ws(addr, link_socket)
                    })
                    .await?,
                )))
            }
            #[cfg(not(feature = "transport-link-ws"))]
            Proto::Ws => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "ws session-open requires the transport-link-ws feature",
            )),
            // A `tls/NAME:port` dial, and the SNI is the one place a named
            // locator is NOT its numeric twin: the name in the locator IS the
            // verified server name, which is what zenoh does
            // (`get_tls_server_name` = `ServerName::try_from(get_tls_host(..))`,
            // `zenoh-link-tls/src/utils.rs:605`). The numeric arm keeps reading
            // `cfg.tls.server_name` because a numeric locator carries no name to
            // verify against — that decoupling is a wz superset, and it applies
            // exactly where zenoh would need an IP SAN. So the rule is one line:
            // a locator that names the peer verifies against that name; one that
            // does not falls back to the configured name.
            //
            // A name that is not a valid TLS server name (an IP literal reaching
            // this arm cannot, by construction — it would have parsed as `Ip`)
            // is `InvalidInput`, NOT `Unsupported`: the transport is wired, the
            // argument is wrong.
            #[cfg(feature = "transport-link-tls")]
            // The locator's own material first, then the ambient config, then
            // the public roots. The NAME is unchanged: for a named locator the host IS
            // the verified name whatever supplied the certificates, which is
            // upstream's rule and predates this seam.
            Proto::Tls => {
                let client_config =
                    tls_dial_client_config(named_tls_material(&tls), cfg.tls.as_ref()).await?;
                let server_name = ServerName::try_from(host.clone()).map_err(|e| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("tls dial: {host:?} is not a valid TLS server name: {e}"),
                    )
                })?;
                // R3976 — the unicast ones only, as zenoh 1.10.2's `tls` dial takes
                // them (`get_tcp_addrs`, see [`crate::link_pipeline::only_unicast`]).
                let addrs =
                    crate::link_pipeline::only_unicast(resolve_locator_addrs(&host, port).await?)?;
                let link_socket = &cfg.link_socket(named_options(&socket), proto).await?;
                Ok(DialedLink::Tls(
                    Box::new(
                        first_reachable(addrs, &format!("tls/{host}:{port}"), |addr| {
                            dial_tls(addr, client_config.clone(), server_name.clone(), link_socket)
                        })
                        .await?,
                    ),
                    // R2608 — a NAMED tail carries the policy too, the
                    // twin of the numeric arm above.
                    cfg.link_defaults
                        .closes_on_expiration(proto, named_tls_material(&tls)),
                ))
            }
            #[cfg(not(feature = "transport-link-tls"))]
            Proto::Tls => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "tls session-open requires the transport-link-tls feature",
            )),
            // A `quic/NAME:port` dial. The SNI follows the same rule as `tls`
            // above — the locator's name wins over `cfg.quic.server_name` —
            // which is also zenoh's (`get_quic_host` feeds the SNI,
            // `io/zenoh-link-commons/src/quic/utils.rs` @
            // `pub fn get_quic_host`). quinn takes the SNI as a
            // `&str`, so there is no `ServerName` parse to fail here.
            #[cfg(feature = "transport-link-quic")]
            Proto::Quic => {
                // R2599 — same seam as the numeric arm. The SNI needs no
                // fallback here: a named locator's host IS the verified name,
                // whether the material came from the tail or from the config.
                let client_config =
                    quic_dial_client_config(named_tls(&tls), cfg.quic.as_ref()).await?;
                let addrs = resolve_locator_addrs(&host, port).await?;
                let link_socket = &cfg.link_socket(named_options(&socket), proto).await?;
                let mut link = first_reachable(addrs, &format!("quic/{host}:{port}"), |addr| {
                    dial_quic_with_streams(
                        addr,
                        client_config.clone(),
                        &host,
                        link_socket,
                        quic_streams,
                    )
                })
                .await?;
                // R2600 — a NAMED locator carries the policy exactly as a
                // numeric one does; the walk over candidate addresses changes
                // which address answered, not whose certificate it was.
                if cfg
                    .link_defaults
                    .closes_on_expiration(proto, named_tls(&tls))
                {
                    arm_expiry_close(&link.connection, &mut link.expiry);
                }
                Ok(DialedLink::Quic(Box::new(link)))
            }
            #[cfg(not(feature = "transport-link-quic"))]
            Proto::Quic => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "quic session-open requires the transport-link-quic feature",
            )),
            // A `quic-datagram/NAME:port` dial — the datagram twin of the arm
            // above, sharing `cfg.quic`'s cert and the locator-name SNI rule.
            #[cfg(feature = "transport-link-quic-datagram")]
            Proto::QuicDatagram => {
                // R2599 — the datagram twin, through the same seam.
                let client_config =
                    quic_dial_client_config(named_tls(&tls), cfg.quic.as_ref()).await?;
                let addrs = resolve_locator_addrs(&host, port).await?;
                let link_socket = &cfg.link_socket(named_options(&socket), proto).await?;
                let mut link =
                    first_reachable(addrs, &format!("quic-datagram/{host}:{port}"), |addr| {
                        dial_quic_datagram(addr, client_config.clone(), &host, link_socket)
                    })
                    .await?;
                // R2600 — the named datagram twin, same policy, same watcher.
                if cfg
                    .link_defaults
                    .closes_on_expiration(proto, named_tls(&tls))
                {
                    arm_expiry_close(&link.connection, &mut link.expiry);
                }
                Ok(DialedLink::QuicDatagram(Box::new(link)))
            }
            #[cfg(not(feature = "transport-link-quic-datagram"))]
            Proto::QuicDatagram => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "quic-datagram session-open requires the transport-link-quic-datagram feature",
            )),
            // R2810 — a `udp/NAME:port?rel=1` dial: resolve, then the numeric
            // arm per candidate, with the NAME as the TLS server name, which is
            // what upstream hands its builder for any quic-family host.
            #[cfg(feature = "transport-link-udp-reliable")]
            Proto::UdpReliable => {
                let addrs = resolve_locator_addrs(&host, port).await?;
                let link_socket = &cfg.link_socket(named_options(&socket), proto).await?;
                Ok(DialedLink::UdpReliable(Box::new(
                    first_reachable(addrs, &format!("udp/{host}:{port}?rel=1"), |addr| {
                        dial_udp_reliable_with_streams(addr, &host, link_socket, quic_streams)
                    })
                    .await?,
                )))
            }
            #[cfg(not(feature = "transport-link-udp-reliable"))]
            Proto::UdpReliable => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "reliable udp (rel=1) session-open requires the transport-link-udp-reliable feature",
            )),
        },
        // R311nv — a `serial/...` endpoint dials through the tty backend:
        // `dial_serial` opens the device AND drives the serial-link
        // handshake (INIT -> INIT|ACK) to Connected before returning, so the
        // wrapped stream is ready for the uniform steady-state split. The
        // Initiator role is correct here: `dial_locator` is the dial (Initiator)
        // seam; the Responder side comes up via `accept_serial`.
        #[cfg(feature = "transport-link-serial")]
        AnyLocator::Serial(ep) => Ok(DialedLink::Serial {
            // A dial owns its device outright: no listener handed it out, so
            // there is no claim to release (R2722).
            stream: SerialPort::dialled(dial_serial(&ep).await?),
            endpoint: ep,
        }),
        // R311ny — `AnyLocator::Serial` is an ALWAYS-present variant (the
        // serial locator leaf is ungated in wz-session-core), so this arm
        // must exist whatever this crate's features are. Without the serial
        // BACKEND feature it dials to a typed `Unsupported`, exactly as
        // `udp` does without `transport-link-udp` — keeping the match
        // exhaustive in every feature combination (no cross-crate skew: the
        // variant's gate and this arm's gate can no longer disagree).
        #[cfg(not(feature = "transport-link-serial"))]
        AnyLocator::Serial(_ep) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "serial session-open requires the transport-link-serial feature",
        )),
        // R311xi — a `unixsock-stream/...` endpoint dials through the unix
        // socket backend: `dial_unixsock` connects the `UnixStream`. UNLIKE
        // serial (which handshakes at dial time), the byte stream is ready for
        // the uniform split immediately — like tcp/ws. The Initiator side; the
        // Responder comes up via an accepted `UnixStream` (the acceptor/harness
        // owns the `UnixListener`, the not-yet-wired-here accept extension
        // point `bind_locator` documents). No cert config, so the locator dials
        // directly here (like `ws`/`udp`, unlike `tls`).
        #[cfg(all(feature = "transport-link-unixsock", unix))]
        AnyLocator::Unixsock(ep) => Ok(DialedLink::Unixsock(dial_unixsock(&ep.path).await?)),
        // R311xi — `AnyLocator::Unixsock` is an ALWAYS-present variant (the
        // unixsock locator leaf is ungated in wz-session-core), so this arm
        // must exist whatever this crate's features are. Without the unixsock
        // BACKEND it dials to a typed `Unsupported`, exactly as `serial`/`udp`
        // do — keeping the match exhaustive in every feature combination (no
        // cross-crate skew: the variant's gate and this arm's gate cannot
        // disagree).
        #[cfg(not(all(feature = "transport-link-unixsock", unix)))]
        AnyLocator::Unixsock(_ep) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unixsock session-open requires the transport-link-unixsock feature",
        )),
        // R311xj — a `vsock/<CID>:<PORT>` endpoint dials through the AF_VSOCK
        // backend: `dial_vsock` connects the `VsockStream` (no dial-time
        // handshake — ready for the uniform split, like tcp/unixsock). The
        // Initiator side; the Responder comes up via an accepted `VsockStream`
        // (the acceptor owns the `VsockListener`). No cert config, so it dials
        // directly here (like ws/udp/unixsock).
        #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
        AnyLocator::Vsock(ep) => Ok(DialedLink::Vsock(dial_vsock(ep.cid, ep.port).await?)),
        // R311xj — `AnyLocator::Vsock` is an ALWAYS-present, PLATFORM-INDEPENDENT
        // variant (the vsock locator leaf is ungated in wz-session-core), so
        // this arm must exist on every target / feature combo. Without the
        // backend (feature off, or a non-Linux target) it dials to a typed
        // `Unsupported`, exactly as serial/udp do — keeping the match exhaustive
        // and avoiding cross-crate/cross-target skew.
        #[cfg(not(all(feature = "transport-link-vsock", target_os = "linux")))]
        AnyLocator::Vsock(_ep) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "vsock session-open requires the transport-link-vsock feature on a Linux target",
        )),
        // R311y10 / R311y392 — a `unixpipe/...` endpoint dials through the
        // named-FIFO backend: `dial_unixpipe` runs the client half of the zenoh
        // invitation handshake (detect the listener, reserve a dedicated pair,
        // 3-way suffix confirm) and returns the connected dedicated pair (no
        // post-dial session handshake — ready for the uniform split, like
        // unixsock). ASYNC now (the invitation handshake awaits the peer), running
        // within the tokio runtime this async dial seam provides. No cert config
        // (like unixsock/udp).
        // The locator's `file_mask` is laid over the unixpipe kind's, as upstream merges an
        // endpoint's parameters over its kind's configuration.
        #[cfg(all(feature = "transport-link-unixpipe", unix))]
        AnyLocator::Unixpipe(ep) => Ok(DialedLink::Unixpipe(
            dial_unixpipe(
                &ep.path,
                ep.file_mask.or(cfg.link_defaults.unixpipe_file_mask()),
            )
            .await?,
        )),
        // R311y10 — `AnyLocator::Unixpipe` is an ALWAYS-present, PLATFORM-
        // INDEPENDENT variant (the unixpipe locator leaf is ungated in
        // wz-session-core), so this arm must exist on every target / feature
        // combo. Without the backend (feature off, or a non-Linux target) it
        // dials to a typed `Unsupported`, exactly as vsock/serial/udp do —
        // keeping the match exhaustive and avoiding cross-crate/cross-target skew.
        #[cfg(not(all(feature = "transport-link-unixpipe", unix)))]
        AnyLocator::Unixpipe(_ep) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unixpipe session-open requires the transport-link-unixpipe feature on a Unix target",
        )),
    }
}

/// Classify a `--connect` / `--listen`-style endpoint string into the
/// [`AnyLocator`] the dial + accept seams consume — the routing decision, kept
/// PURE (no I/O) so the table is unit-tested without sockets or DNS.
/// [`dial_endpoint`] and [`accept_endpoint`] are thin async wrappers over
/// [`dial_locator`] / [`accept_locator`] respectively; both share THIS
/// classifier (R311pu — a listen string parses by the same rules a connect
/// string does, so the dial/accept routing is one source of truth).
///
/// R311ps — the only `--connect`-specific rule left here is the scheme-less
/// convenience: a bare `HOST:PORT` (no proto separator) is dialed as implicit
/// `tcp`, so `--connect 127.0.0.1:7447` works without a scheme. Everything else
/// — including a `tcp/HOST` DNS name — is classified by the shared
/// [`parse_any_locator`] seam, which now yields [`AnyLocator::Named`] for a
/// hostname. So DNS-vs-numeric routing is a property of the PARSED value, not a
/// raw-string re-inspection here: this dissolved the R311pm `starts_with("tcp/")`
/// special-case (scheme/address axis conflation) AND the dial_endpoint-vs-
/// open_session_at contract split — both paths now route the same parsed
/// `AnyLocator` through `dial_locator`.
///
/// R311py — `pub(crate)`: the connect/listen-string classifier SSOT, shared by
/// the THREE in-crate string→session seams ([`dial_endpoint`] → dialed link,
/// [`accept_endpoint`] → accepted link, [`crate::reconnect::reconnect_endpoint`]
/// → reconnect supervisor). It is NOT part of the public surface — a consumer
/// (e.g. wz-ap-demo) calls one of those orchestration seams, never the raw
/// classifier (R311pw briefly made it `pub` so the demo could hand-assemble the
/// reconnect orchestration; R311py moved that orchestration into the library
/// `reconnect_endpoint` seam, restoring the dial/accept seam discipline).
pub(crate) fn plan_endpoint(connect: &str) -> Result<AnyLocator, AnyLocatorError> {
    refuse_keys_not_read(connect)?;
    match parse_any_locator(connect) {
        Ok(locator) => Ok(locator),
        // Scheme-less `HOST:PORT` = implicit `tcp` (the `--connect` convenience;
        // zenoh locators otherwise always carry a scheme). Desugar to
        // `tcp/<connect>` and re-parse through the same classifier so a bare
        // numeric address and a bare hostname land as `Ip`/`Named` with `Tcp`
        // uniformly — no separate bare-host code path.
        Err(AnyLocatorError::Ip(LocatorParseError::MissingProtoSeparator)) => {
            parse_any_locator(&format!("tcp/{connect}"))
        }
        // Unknown scheme, malformed address, metadata suffix, malformed serial:
        // surface the typed parse error rather than guessing a transport.
        Err(e) => Err(e),
    }
}

/// Dial a `--connect`-style endpoint string to a raw [`DialedLink`] — the
/// std-layer dial seam, the single home of "turn a `--connect` string into a
/// dialed transport". `plan_endpoint` classifies the string into an
/// [`AnyLocator`] (applying only the scheme-less = `tcp` convenience), then
/// [`dial_locator`] — the SINGLE dial path, shared with the scouting /
/// static-deploy open path — performs the dial: a numeric endpoint via its
/// per-proto raw dial, a `tcp` DNS name via the std-resolver [`dial_tcp_host`].
///
/// R311ps — this no longer carries a bespoke DNS path beside `dial_locator`:
/// `dial_locator` itself handles the [`AnyLocator::Named`] case, so
/// [`open_session_at`] (the scouting / static-deploy entry) gained the same
/// scheme'd-hostname capability for free — DNS-capability is now a property of
/// the resolver layer, not of which caller invoked it. The scheme-LESS
/// convenience stays demo-only in `plan_endpoint` (configured zenoh locators
/// always carry a scheme).
///
/// `cfg` is forwarded to [`dial_locator`] for transports needing out-of-band
/// material (TLS); cert-free transports ignore it.
pub async fn dial_endpoint(connect: &str, cfg: &DialConfig) -> io::Result<DialedLink> {
    #[cfg(feature = "transport-link-app")]
    if let Some(app) = &cfg.app {
        return dial_app(app, connect).await;
    }
    let locator = plan_endpoint(connect).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("wz dial: malformed / unsupported --connect {connect:?}: {e:?}"),
        )
    })?;
    dial_locator(locator, cfg).await
}

/// Why a configured MESH dial target did not resolve to the numeric locator a
/// face loop holds in `FaceSources::dial_targets`.
///
/// Three outcomes, kept apart because they are three different operator
/// mistakes: the string is not an endpoint at all, it is a perfectly good
/// endpoint whose SHAPE has no address to identify it by, or it named a host
/// that does not resolve. Before R311y809 all three arrived as one
/// `invalid --connect dial target`, because the mesh hosts parsed the string
/// with a bare `str::parse::<SocketAddr>()` instead of the shared classifier.
#[derive(Debug)]
pub enum DialTargetError {
    /// Not a locator, and not the scheme-less `HOST:PORT` convenience either.
    /// Carries `plan_endpoint`'s typed reason (a code span, not a link: that
    /// classifier is `pub(crate)`, and a public doc linking a private item is
    /// exactly what Layer C1bz counts).
    Malformed(AnyLocatorError),
    // ⛔ R2900 retired `UnsupportedScheme`, the refusal of the four endpoint
    // shapes with no `SocketAddr` (R2233 had already narrowed it from
    // "everything except `tcp`" to them). Its limit was an IDENTITY one, and
    // `mesh_dial_plan` now gives each shape its own `MeshDialKey`, so no scheme
    // is left for this seam to refuse.
    /// An IP-family DNS name that did not resolve.
    Resolve(io::Error),
}

impl std::fmt::Display for DialTargetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(e) => write!(f, "not a dialable endpoint: {e:?}"),
            Self::Resolve(e) => write!(f, "the host did not resolve: {e}"),
        }
    }
}

impl std::error::Error for DialTargetError {}

impl From<DialTargetError> for io::Error {
    /// The mesh hosts thread `io::Result`; this keeps the typed reason as the
    /// message rather than flattening every arm to one string at each site.
    fn from(e: DialTargetError) -> Self {
        io::Error::new(io::ErrorKind::InvalidInput, e.to_string())
    }
}

/// Split a mesh dial target into the numeric IP endpoint the loop dials — the
/// dial PLAN — or hand the locator back when it has no such endpoint.
///
/// THE one place that answers "can the mesh dial side carry this locator", and
/// it answers with the [`ParsedLocator`] rather than a boolean so the caller
/// cannot re-derive the address by a second route. Both the configuration-time
/// resolver ([`resolve_mesh_dial_target`]) and the face loop's own seam read
/// it, so the policy is stated once.
///
/// `Ok` for every IP-family endpoint: it carries a `SocketAddr`, which is the
/// mesh dial's PRE-HANDSHAKE IDENTITY — the dedup key for "am I already dialing
/// this", the `desired` connect-set member, and the per-address re-dial
/// schedule's key. The scheme itself is no longer part of the question, because
/// [`dial_locator`] dispatches on it (R2233, open-debt item 585).
///
/// `Err` — carrying the locator back so the caller reports it in its own idiom —
/// for [`AnyLocator::Named`] alone, whose address exists only after a DNS
/// resolution this synchronous seam deliberately does not perform: the face
/// loop must never block on a resolver, so a name is resolved at configuration
/// time by [`resolve_mesh_dial_target`] and reaches the loop already numeric.
///
/// R2900 (open-debt item 585's tail; `routing-peer` and `routing-router`) — the
/// four endpoint shapes with no `SocketAddr` (`serial` / `unixsock-stream` /
/// `unixpipe` / `vsock`) are dialable now, because the identity is no longer
/// an address: it is a [`MeshDialKey`], which each shape supplies from what
/// names it. The pin connects over them in every mode through the one
/// endpoint-keyed connector (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn peer_connector(&self, peer: EndPoint) -> ZResult<()> {`),
/// and [`dial_locator`] already dispatches all four.
pub fn mesh_dial_plan(locator: AnyLocator) -> Result<MeshDialTarget, AnyLocator> {
    // Exhaustive, no catch-all: a new `AnyLocator` variant must force a
    // decision about its pre-handshake identity here rather than silently
    // inheriting one (the R311y408 lesson).
    let key = match &locator {
        AnyLocator::Ip(parsed) => MeshDialKey::Ip(parsed.addr),
        AnyLocator::Serial(ep) => MeshDialKey::Serial(match &ep.target {
            wz_session_core::locator::SerialTarget::Device(path) => path.clone(),
            wz_session_core::locator::SerialTarget::Pins { tx, rx } => {
                format!("pins:{tx}:{rx}")
            }
        }),
        AnyLocator::Unixsock(ep) => MeshDialKey::Unixsock(ep.path.clone()),
        AnyLocator::Unixpipe(ep) => MeshDialKey::Unixpipe(ep.path.clone()),
        AnyLocator::Vsock(ep) => MeshDialKey::Vsock {
            cid: ep.cid,
            port: ep.port,
        },
        AnyLocator::Named { .. } => return Err(locator),
    };
    Ok(MeshDialTarget {
        key,
        locator,
        expected_zid: None,
    })
}

/// R2900 — a mesh dial target's PRE-HANDSHAKE identity: the dedup key for "am I
/// already dialing this", the `desired` connect-set member and the re-dial
/// schedule's key. The pin's identity is the endpoint itself; wz keeps the
/// socket address for the IP family, which is what it has always keyed on
/// there, and gives every other shape the value that names it (a socket or
/// pipe path, a serial device or pin pair, a vsock cid and port). The scheme
/// is part of the variant, so a unixsock path and a unixpipe path of the same
/// spelling are two targets.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MeshDialKey {
    /// An IP-family endpoint, by its resolved socket address.
    Ip(std::net::SocketAddr),
    /// `serial/...`, by its device path or its `pins:<tx>:<rx>` pair.
    Serial(String),
    /// `unixsock-stream/...`, by its socket path.
    Unixsock(String),
    /// `unixpipe/...`, by its FIFO-pair base path.
    Unixpipe(String),
    /// `vsock/<cid>:<port>`.
    Vsock { cid: u32, port: u32 },
}

impl std::fmt::Display for MeshDialKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ip(addr) => write!(f, "{addr}"),
            Self::Serial(target) => write!(f, "serial/{target}"),
            Self::Unixsock(path) => write!(f, "unixsock-stream/{path}"),
            Self::Unixpipe(path) => write!(f, "unixpipe/{path}"),
            Self::Vsock { cid, port } => write!(f, "vsock/{cid}:{port}"),
        }
    }
}

/// R2900 — a mesh dial PLAN: the locator [`dial_locator`] dials and the
/// identity the loop keys it by, built together by [`mesh_dial_plan`] so the
/// key can never be derived by a second route.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshDialTarget {
    /// The pre-handshake identity.
    pub key: MeshDialKey,
    /// What is dialed.
    pub locator: AnyLocator,
    /// The node the dial is made for, or `None` for a dial made to the locator
    /// alone (decision D4 of `docs/session-lifecycle-intent.md`). The session
    /// it opens closes at an InitAck from another zid, as upstream's
    /// `connect_peer` dials each of a peer's locators for its zid
    /// (`zenoh/src/net/runtime/orchestrator.rs`
    /// @ `match manager.open_transport_unicast_with_zid(endpoint, zid).await {`).
    pub expected_zid: Option<[u8; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES]>,
}

impl MeshDialTarget {
    /// This plan, made for the node `zid` names.
    pub fn for_node(
        self,
        zid: [u8; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES],
    ) -> Self {
        Self {
            expected_zid: Some(zid),
            ..self
        }
    }

    /// The endpoint's own `#`-tail retry span, where its shape carries one
    /// (the IP family's; the other shapes re-dial at the global policy).
    pub fn retry(&self) -> Option<&wz_session_core::locator::LocatorRetry> {
        match &self.locator {
            AnyLocator::Ip(parsed) => parsed.retry.as_deref(),
            _ => None,
        }
    }

    /// The socket address, for the IP family alone: what a peer tag or a
    /// multilink bind reads where only an address can answer.
    pub fn ip_addr(&self) -> Option<std::net::SocketAddr> {
        match self.key {
            MeshDialKey::Ip(addr) => Some(addr),
            _ => None,
        }
    }

    /// The tag a dial's result carries: the address for the IP family, the
    /// transport name otherwise — the accept side's own split.
    pub fn peer_tag(&self) -> AcceptedPeer {
        match self.key {
            MeshDialKey::Ip(addr) => AcceptedPeer::Ip(addr),
            _ => AcceptedPeer::NonIp(locator_scheme(&self.locator)),
        }
    }
}

/// The scheme token of any [`AnyLocator`], for the messages that have to name
/// the scheme they are refusing.
///
/// Total by construction (every variant, every [`Proto`]) so no caller needs an
/// `unreachable!` arm — the shape the previous spelling of this mapping needed,
/// and the reason it is lifted out of the refusal site.
pub fn locator_scheme(locator: &AnyLocator) -> &'static str {
    fn proto_scheme(proto: Proto) -> &'static str {
        match proto {
            Proto::Tcp => "tcp",
            Proto::Udp => "udp",
            Proto::Tls => "tls",
            Proto::Ws => "ws",
            Proto::Quic => "quic",
            Proto::QuicDatagram => "quic-datagram",
            // Upstream's scheme: the reliable variant has no string of its own.
            Proto::UdpReliable => "udp",
        }
    }
    match locator {
        AnyLocator::Ip(p) => proto_scheme(p.proto),
        AnyLocator::Named { proto, .. } => proto_scheme(*proto),
        AnyLocator::Serial(_) => "serial",
        AnyLocator::Unixsock(_) => "unixsock-stream",
        AnyLocator::Unixpipe(_) => "unixpipe",
        AnyLocator::Vsock(_) => "vsock",
    }
}

/// Resolve ONE configured mesh dial target — a `--connect`-style endpoint
/// string — into the numeric [`AnyLocator`] a face loop dials.
///
/// R2233 (open-debt item 585) — this used to return a bare [`SocketAddr`] and
/// reject every non-`tcp` scheme, because the loop dialed with
/// `TcpStream::connect`. It returns the LOCATOR now: the scheme has to survive
/// to the loop for [`dial_locator`] to dispatch on, and the address the loop
/// still needs as its dedup key is carried inside it ([`mesh_dial_plan`] is the
/// accessor, so the two can never be derived apart).
///
/// The returned locator is always [`AnyLocator::Ip`] — a name is resolved HERE,
/// at configuration time, where blocking on a resolver is free, and never in
/// the loop.
///
/// What this ALSO fixes is that the resolution was never the shared one. Both
/// mesh hosts parsed their `--connect` targets with a bare
/// `str::parse::<SocketAddr>()`, so a `tcp/1.2.3.4:7447` — zenoh's own
/// spelling, and what every other wz entry point accepts — was rejected as
/// malformed while the bare `1.2.3.4:7447` worked, and a DNS-named peer was
/// impossible. Routing through `plan_endpoint` — a code span because that
/// classifier is `pub(crate)` — makes the mesh read the same grammar as
/// `--listen`, `--connect` and the static deploy list:
///
/// - `tcp/HOST:PORT`, and the scheme-less `HOST:PORT` convenience, both land
///   as `tcp` through the one classifier rather than through two code paths.
/// - A DNS name of ANY IP-family scheme resolves through
///   [`resolve_locator_addrs`], the same resolver the single-session dial uses
///   (R2233 widened this from `tcp` alone: the resolution is the address
///   token's business, not the scheme's).
/// - An endpoint shape with no address at all (`serial` / `unixsock-stream` /
///   `unixpipe` / `vsock`) passes through as configured; the loop identifies
///   it by the [`MeshDialKey`] [`mesh_dial_plan`] derives (R2900).
///
/// ONE DOCUMENTED DIVERGENCE from wz's single-session dial: a resolved name
/// yields the FIRST address, where `dial_locator` walks all of them. zenoh
/// takes the first too (`.next()`), and here it is additionally forced — the
/// address is the loop's dedup key, so "this target" has to be one address,
/// not a set.
pub async fn resolve_mesh_dial_target(target: &str) -> Result<AnyLocator, DialTargetError> {
    // A name is resolved HERE so the loop never blocks on a resolver; the
    // reconstruction keeps the scheme and the socket options (`#iface=`,
    // `#bind=`, `#dscp=`).
    let locator = match plan_endpoint(target).map_err(DialTargetError::Malformed)? {
        AnyLocator::Named {
            proto,
            host,
            port,
            socket,
            retry,
            tls,
            qos,
            quic_streams,
        } => {
            let addrs = crate::link_pipeline::resolve_locator_addrs(&host, port)
                .await
                .map_err(DialTargetError::Resolve)?;
            // `resolve_locator_addrs` rejects an empty result itself, so the
            // first element exists; taking it is zenoh's `.next()`.
            AnyLocator::Ip(ParsedLocator {
                proto,
                addr: addrs[0],
                socket,
                // R2496 — the resolved form keeps the endpoint's retry tail.
                // The reconstruction already keeps the scheme and the bind for
                // this reason; dropping the retry span here would mean a NAMED
                // peer silently re-dialing at the global cadence while a
                // numeric one honoured the operator's value.
                retry,
                // R2599 — and it keeps the certificate material for the same
                // reason, with a louder failure: a resolved `quic/<name>` that
                // dropped its own material would fall back to the ambient
                // config, so a mesh peer configured ENTIRELY by its locator
                // would dial cert-absent while the numeric spelling worked.
                tls,
                // R2944 — and its QoS metadata, so a named peer's link
                // declares what the endpoint says, as a numeric one's does.
                qos,
                // And its stream keys, so a named QUIC peer is offered what a
                // numeric one is.
                quic_streams,
            })
        }
        other => other,
    };
    // R2900 — every shape that survives the resolution above has a
    // pre-handshake identity (`mesh_dial_plan` answers `Err` for `Named`
    // alone, and a name was resolved above), so there is no scheme left for
    // this seam to refuse; the loop derives the identity from the locator.
    Ok(locator)
}

/// R2590 — the options an [`AnyLocator::Named`] carries, which are boxed and
/// absent when its tail named none. R2592 made this a plain accessor: the
/// resolution itself belongs to the dial or accept config, which holds the
/// per-link-kind defaults the options are layered on.
fn named_options(socket: &Option<Box<LinkSocketOptions>>) -> &LinkSocketOptions {
    socket.as_deref().unwrap_or(&LinkSocketOptions::NONE)
}

/// R2599 — the TLS material an [`AnyLocator::Named`] carries, all-`None` when
/// its tail named none. The [`named_options`] twin.
#[cfg(feature = "transport-link-quic")]
fn named_tls(tls: &Option<Box<LinkTlsMaterial>>) -> &LinkTlsMaterial {
    tls.as_deref().unwrap_or(&LinkTlsMaterial::NONE)
}

/// R2599 — the rustls client config a quic-family dial uses: the LOCATOR's own
/// material when its tail carries any, else the ambient `DialConfig.quic`.
///
/// ONE seam for all four quic dial arms — stream and datagram, numeric and
/// named — so the layering cannot drift between them. A locator carrying its
/// own material dials with no ambient config at all, which is upstream's
/// behaviour — there the endpoint's own config IS the configuration.
///
/// R2603 (open-debt 727) — the third layer, and the one that decides wz's
/// DEFAULT TRUST POSTURE. Where neither the locator nor the ambient config
/// supplies material this used to return a typed `Unsupported`, on the premise
/// that with no configured CA there was nothing to verify a peer against. The
/// public WebPKI roots overturn that premise: zenoh dials such a peer, so wz
/// now builds the same public-roots-only client config rather than refusing.
/// Fixing only the builders would have left this refusal standing in front of
/// them, and a plain `quic/host:port` dial with a default `DialConfig` is
/// exactly the case 727 is about — it reaches HERE, not the builders.
#[cfg(feature = "transport-link-quic")]
async fn quic_dial_client_config(
    material: &LinkTlsMaterial,
    ambient: Option<&QuicDialConfig>,
) -> io::Result<Arc<ClientConfig>> {
    if let Some(config) = crate::quic_config::quic_client_config_from_locator(material).await? {
        return Ok(config);
    }
    if let Some(quic) = ambient {
        return Ok(quic.client_config.clone());
    }
    crate::quic_config::quic_client_config_from_pem(None, None)
}

/// R2599 — the name a NUMERIC quic dial verifies the peer certificate against:
/// the configured `server_name` when an ambient config supplies one, else the
/// locator's own host text, which is upstream's rule
/// (`io/zenoh-link-commons/src/quic/utils.rs` @ `pub fn get_quic_host<'a>(address: &Address<'a>) -> ZResult<&'a str> {`).
///
/// wz's documented superset — a CONFIGURED name for a numeric locator, so one
/// `localhost` cert can be dialed at an IP with no IP SAN — is untouched
/// wherever an ambient config exists. This only answers the case that had no
/// answer before R2599: a locator carrying its own material and no ambient
/// config, where falling back to upstream's rule is the only thing left to do.
#[cfg(feature = "transport-link-quic")]
fn quic_dial_server_name(ambient: Option<&QuicDialConfig>, addr: SocketAddr) -> String {
    ambient
        .map(|q| q.server_name.clone())
        .unwrap_or_else(|| addr.ip().to_string())
}

/// R2599 — the rustls server config a quic-family listen uses: the LOCATOR's
/// own material when its tail carries any, else the ambient
/// `AcceptConfig.quic`. The accept twin of [`quic_dial_client_config`], shared
/// by the stream and datagram bind arms.
#[cfg(feature = "transport-link-quic")]
async fn quic_accept_server_config(
    material: &LinkTlsMaterial,
    ambient: Option<&QuicAcceptConfig>,
    scheme: &'static str,
) -> io::Result<Arc<ServerConfig>> {
    if let Some(config) = crate::quic_config::quic_server_config_from_locator(material).await? {
        return Ok(config);
    }
    ambient.map(|q| q.server_config.clone()).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "{scheme} acceptor requires AcceptConfig.quic (a server cert + key), \
                 or a locator tail carrying its own certificate material"
            ),
        )
    })
}

/// R2606 — the TLS material an [`AnyLocator::Named`] carries, all-`None` when
/// its tail named none. The tls twin of [`named_tls`], which is gated on quic
/// alone; one gate per scheme rather than a union, because a `use` or helper
/// whose gate is WIDER than its callers is dead code under `-D warnings` in
/// exactly the reduced builds Layer C1ac compiles (open-debt 730's class).
#[cfg(feature = "transport-link-tls")]
fn named_tls_material(tls: &Option<Box<LinkTlsMaterial>>) -> &LinkTlsMaterial {
    tls.as_deref().unwrap_or(&LinkTlsMaterial::NONE)
}

/// The rustls client config a `tls/...` dial uses: the LOCATOR's own material
/// when its tail carries any, else the ambient `DialConfig.tls`, else the
/// public WebPKI roots alone with the name verified.
///
/// ONE seam for both tls dial arms — numeric and named — so the layering
/// cannot drift between them, and the same three layers as
/// [`quic_dial_client_config`]: with no configured CA the peer is still
/// verified, against the public roots, rather than not dialed. That is the
/// pinned upstream's tls client with no `root_ca_certificate`, which seeds
/// `webpki_roots::TLS_SERVER_ROOTS` and extends it only when a CA is
/// configured (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
/// `roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),`), and verifies the name
/// unless told not to (`TLS_VERIFY_NAME_ON_CONNECT_DEFAULT`).
#[cfg(feature = "transport-link-tls")]
async fn tls_dial_client_config(
    material: &LinkTlsMaterial,
    ambient: Option<&TlsDialConfig>,
) -> io::Result<Arc<ClientConfig>> {
    if let Some(config) = crate::tls_config::tls_client_config_from_locator(material).await? {
        return Ok(config);
    }
    if let Some(tls) = ambient {
        return Ok(tls.client_config.clone());
    }
    crate::tls_config::client_config_from_pem(
        None,
        None,
        crate::tls_config::ServerNameVerification::Verify,
    )
}

/// R2606 — the name a NUMERIC tls dial verifies the peer certificate against:
/// the configured `server_name` when an ambient config supplies one, else the
/// locator's own host text, which is upstream's rule
/// (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
/// `pub fn get_tls_host<'a>(address: &'a Address<'a>) -> ZResult<&'a str> {`).
/// R2615 — BOTH halves of that citation had rotted: the path named
/// `zenoh-link-commons`, whose `tls.rs` at the pin holds rustls verifiers and
/// config keys and no host helper at all, and the signature dropped the `'a` on
/// the reference. The CLAIM was re-measured and stands: the function returns the
/// locator text before its last `:`, and the tls dial verifies against it
/// through `get_tls_server_name` (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @ `let server_name = get_tls_server_name(&epaddr)?;`).
///
/// FALLIBLE where the quic twin is not, and that is the one part of this seam
/// that is not a mirror: `TlsDialConfig::server_name` is a typed
/// `ServerName<'static>` where `QuicDialConfig`'s is a `String`, so the
/// fallback has to parse and can fail. Returning the error names the locator
/// the operator typed; unwrapping would panic on it.
#[cfg(feature = "transport-link-tls")]
fn tls_dial_server_name(
    ambient: Option<&TlsDialConfig>,
    addr: SocketAddr,
) -> io::Result<ServerName<'static>> {
    if let Some(t) = ambient {
        return Ok(t.server_name.clone());
    }
    let host = addr.ip().to_string();
    ServerName::try_from(host.clone()).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("tls dial: {host:?} is not a valid TLS server name: {e}"),
        )
    })
}

/// R2606 — the rustls server config a `tls/...` listen uses: the LOCATOR's own
/// material when its tail carries any, else the ambient `AcceptConfig.tls`.
/// The accept twin of [`tls_dial_client_config`].
#[cfg(feature = "transport-link-tls")]
async fn tls_accept_server_config(
    material: &LinkTlsMaterial,
    ambient: Option<&TlsAcceptConfig>,
) -> io::Result<Option<Arc<ServerConfig>>> {
    if let Some(config) = crate::tls_config::tls_server_config_from_locator(material).await? {
        return Ok(Some(config));
    }
    Ok(ambient.map(|t| t.server_config.clone()))
}

/// Accept-side dispatcher for [`accept_endpoint`]: bind + accept ONE inbound
/// link for the [`AnyLocator`]'s scheme, returning the same [`DialedLink`]
/// union the dial path produces so [`accept_and_open_session`] consumes one
/// concrete type whatever the role.
///
/// R311qa — delegates to [`bind_locator`] (the bind half, the SSOT the
/// multi-peer [`accept_loop`](crate::accept_loop) shares) then `accept_bound`
/// (accept ONE), rather than inlining the bind. The `Unsupported` still
/// surfaced here originates in `bind_locator`'s scheme match.
///
/// R311y805 — the asymmetry this doc used to describe is GONE, and the record of
/// it is kept because it was the reason the gap survived so long. It read: "the
/// NON-tcp handling is where the symmetry with `dial_locator` deliberately STOPS
/// ... accept_locator returns a single feature-blind `Unsupported` for ws/tls/udp
/// REGARDLESS of feature", and it argued that wiring an acceptor "is not a one-arm
/// change". Stage by stage every scheme was wired anyway — ws (R311y374), tls
/// (R311y375), unixsock/vsock/unixpipe (R311y378-380, y392), udp (R311y381-382),
/// quic (R311y401), quic-datagram (R311y408), and serial LAST (R311y805) — so
/// today accept_locator matches dial_locator arm for arm: every scheme has a
/// `#[cfg(feature)]` wired arm plus a `#[cfg(not)]` typed-`Unsupported` twin, and
/// the only feature-BLIND rejection left is a tls/quic bind with no server cert
/// (opt-in material, not an unwired seam). What remains asymmetric is not the
/// dispatch but the SHAPE of each accept: tls/quic/serial defer a peer-controlled
/// handshake to [`AcceptedLink::handshake`], which dial runs inline.
pub async fn accept_locator(locator: AnyLocator, cfg: &AcceptConfig) -> io::Result<DialedLink> {
    // R311y375 — bind + accept dispatch uniformly on the scheme: `bind_locator`
    // produces the scheme's `BoundListener` (consuming `cfg`'s server cert where a
    // scheme needs it) and `accept_bound` accepts one peer + runs that scheme's
    // post-accept handshake (the ws RFC6455 upgrade, the tls handshake, etc.). No
    // per-scheme special-case here — the symmetric mirror of dial_locator.
    accept_bound(bind_locator(locator, cfg).await?).await
}

/// Bind a listening [`TcpListener`] for an [`AnyLocator`]'s scheme — the
/// bind-only half of [`accept_locator`], split out so the multi-peer
/// [`accept_loop`](crate::accept_loop) can hold the listener and loop accepts
/// over it (R311qa), while the one-shot [`accept_locator`] binds-then-accepts a
/// single peer. Returns a [`BoundListener`] keyed by scheme (the accept-side
/// mirror of `dial_locator`'s [`DialedLink`]): `tcp` / `ws` / `tls` bind a
/// `TcpListener` (ws upgrades and tls handshakes per-accept), `udp` / `quic` /
/// `quic-datagram` bind a datagram socket or QUIC endpoint, `unixsock` / `vsock` /
/// `unixpipe` bind their same-host listener, and `serial` binds NOTHING (a tty has
/// no listen queue — `SerialListener` records the endpoint and the accept opens
/// the device). R311y805 wired the last of them, so no scheme is an unwired
/// extension point any more; what remains is per-scheme material, not dispatch — a
/// `tls` / `quic` listen without a server cert in [`AcceptConfig`] is a typed
/// `Unsupported`, and every scheme has a `#[cfg(not(feature))]` twin for a build
/// without its backend.
pub async fn bind_locator(locator: AnyLocator, cfg: &AcceptConfig) -> io::Result<BoundListener> {
    // Every scheme has a listen path, so a refusal is per-scheme material or a
    // backend left out of the build, and `detail` names both the scheme and what
    // it lacks; a common prefix could only restate or contradict that.
    fn unsupported(detail: &str) -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, detail)
    }
    // R2592 — `cfg` is read by every IP arm now (its per-link-kind defaults).
    match locator {
        AnyLocator::Ip(ip) => match ip.proto {
            Proto::Tcp => Ok(BoundListener::Tcp(
                bind_tcp(ip.addr, &cfg.link_socket(ip.socket(), ip.proto).await?).await?,
            )),
            // R311y374 — a `ws/...` acceptor LISTENS on plain TCP; the RFC6455
            // server upgrade happens per-accept in `accept_bound` (`accept_ws`
            // over the accepted stream), so the bind is the SAME `bind_tcp` the
            // `tcp` arm uses — only the `BoundListener` variant differs. With the
            // backend off, a typed `Unsupported` (the same shape as the udp/quic
            // arms), keeping the `Proto` match EXHAUSTIVE — the accept mirror of
            // dial_locator's ws arm (R311y408 removed the Ip-arm catch-all).
            #[cfg(feature = "transport-link-ws")]
            Proto::Ws => Ok(BoundListener::Ws(
                bind_tcp(ip.addr, &cfg.link_socket(ip.socket(), ip.proto).await?).await?,
            )),
            #[cfg(not(feature = "transport-link-ws"))]
            Proto::Ws => Err(unsupported(
                "ws acceptor requires the transport-link-ws feature",
            )),
            // R311y375 — a `tls/...` acceptor also LISTENS on plain TCP; the rustls
            // SERVER handshake runs per-accept in `accept_bound`, using the
            // `ServerConfig` supplied here from `AcceptConfig.tls`. Absent the cert
            // config => typed `Unsupported`, so a TLS acceptor is opt-in — the
            // accept mirror of dial_locator's `Proto::Tls => match &cfg.tls`.
            #[cfg(feature = "transport-link-tls")]
            Proto::Tls => match tls_accept_server_config(ip.tls(), cfg.tls.as_ref()).await? {
                Some(server_config) => Ok(BoundListener::Tls(
                    bind_tcp(ip.addr, &cfg.link_socket(ip.socket(), ip.proto).await?).await?,
                    server_config,
                    // R2608/R2609 — a listen tail carries BOTH policies, as the
                    // quic bind arms carry their one.
                    TlsAcceptPolicy::from_material(ip.tls(), &cfg.link_defaults),
                )),
                None => Err(unsupported(
                    "tls acceptor requires AcceptConfig.tls (a server cert + key), \
                     or a locator tail carrying its own certificate material",
                )),
            },
            // With the backend off, a typed `Unsupported` (the same shape as the
            // udp/quic arms), keeping the `Proto` match EXHAUSTIVE — the accept
            // mirror of dial_locator's tls not(feature) arm.
            #[cfg(not(feature = "transport-link-tls"))]
            Proto::Tls => Err(unsupported(
                "tls acceptor requires the transport-link-tls feature",
            )),
            // R311y382 — a `udp/...` acceptor binds the datagram socket on the
            // listen addr and spawns the demux pump (`bind_udp_demux`) into a
            // multi-peer `BoundListener::Udp`; `accept_raw` awaits each new src.
            // The accept mirror of dial_locator's `Proto::Udp => DialedLink::Udp`,
            // gated the same way, with the cfg-off twin returning a typed
            // `Unsupported` (a clearer message than the `other` catch-all).
            #[cfg(feature = "transport-link-udp")]
            Proto::Udp => Ok(BoundListener::Udp(
                bind_udp_demux(ip.addr, &cfg.link_socket(ip.socket(), ip.proto).await?).await?,
            )),
            #[cfg(not(feature = "transport-link-udp"))]
            Proto::Udp => Err(unsupported(
                "udp acceptor requires the transport-link-udp feature",
            )),
            // R311y401 — a `quic/...` acceptor binds a QUIC server `Endpoint` on the
            // listen addr, the crypto config baked in from `AcceptConfig.quic` (the
            // QUIC twin of the `Proto::Tls` arm). `bind_quic` was SYNC until R2590
            // made it bind through tokio. R311y454 — it DOES honour `#iface=` now: the claim that it
            // "takes no iface (a quinn Endpoint owns its socket)" was true only of
            // quinn's CONVENIENCE constructor, and it was this comment that recorded
            // the residual. `quic_server_endpoint` pre-binds a device-bound socket
            // and hands it to `Endpoint::new` instead, so the listen half is now
            // symmetric with the dial half and with every sibling acceptor above.
            // Absent the cert config => typed `Unsupported`, so a QUIC acceptor is
            // opt-in — the accept mirror of dial_locator's `Proto::Quic => match &cfg.quic`.
            #[cfg(feature = "transport-link-quic")]
            // R2599 — one seam, as on the dial side: the locator's own listen
            // material first, the ambient `cfg.quic` under it.
            Proto::Quic => {
                let server_config =
                    quic_accept_server_config(ip.tls(), cfg.quic.as_ref(), "quic").await?;
                Ok(BoundListener::Quic(
                    bind_quic_with_streams(
                        ip.addr,
                        server_config,
                        &cfg.link_socket(ip.socket(), ip.proto).await?,
                        ip.quic_streams,
                    )
                    .await?,
                    // R2600 — the policy is read HERE, where the locator is, and
                    // carried to accept time, where the chain to watch exists.
                    cfg.link_defaults.closes_on_expiration(ip.proto, ip.tls()),
                ))
            }
            #[cfg(not(feature = "transport-link-quic"))]
            Proto::Quic => Err(unsupported(
                "quic acceptor requires the transport-link-quic feature",
            )),
            // R311y408 — a `quic-datagram/...` acceptor binds a QUIC server
            // `Endpoint` serving the unreliable-datagram transport (RFC9221), the
            // crypto config baked in from `AcceptConfig.quic` (datagrams reuse the
            // SAME cert as the stream backend, matching zenoh's shared
            // `transport.link.tls` block). The exact datagram twin of the
            // `Proto::Quic` arm above: `bind_quic_datagram` is async like it
            // (R2590) and — since R311y454, like its stream sibling — HONOURS
            // `#iface=`, through the one shared `quic_server_endpoint`. Absent
            // the cert config => typed `Unsupported`, so it is opt-in — the accept
            // mirror of dial_locator's `Proto::QuicDatagram => match &cfg.quic`.
            #[cfg(feature = "transport-link-quic-datagram")]
            // R2599 — the datagram twin, through the same seam.
            Proto::QuicDatagram => {
                let server_config =
                    quic_accept_server_config(ip.tls(), cfg.quic.as_ref(), "quic-datagram").await?;
                Ok(BoundListener::QuicDatagram(
                    bind_quic_datagram(
                        ip.addr,
                        server_config,
                        &cfg.link_socket(ip.socket(), ip.proto).await?,
                    )
                    .await?,
                    // R2600 — the datagram twin carries the same policy.
                    cfg.link_defaults.closes_on_expiration(ip.proto, ip.tls()),
                ))
            }
            #[cfg(not(feature = "transport-link-quic-datagram"))]
            Proto::QuicDatagram => Err(unsupported(
                "quic-datagram acceptor requires the transport-link-quic-datagram feature",
            )),
            // R2810 — a `udp/...?rel=1` acceptor binds a QUIC server endpoint
            // carrying the plaintext session: upstream's reliable UDP listener
            // (`LinkUnicastQuicUnsecure::listen`). It needs no `cfg.quic` — the
            // certificate is one the process makes for itself.
            #[cfg(feature = "transport-link-udp-reliable")]
            Proto::UdpReliable => Ok(BoundListener::UdpReliable(
                bind_udp_reliable_with_streams(
                    ip.addr,
                    &cfg.link_socket(ip.socket(), ip.proto).await?,
                    ip.quic_streams,
                )
                .await?,
            )),
            #[cfg(not(feature = "transport-link-udp-reliable"))]
            Proto::UdpReliable => Err(unsupported(
                "reliable udp (rel=1) acceptor requires the transport-link-udp-reliable feature",
            )),
            // R311y408 — the `Proto` match is EXHAUSTIVE: all 6 IP-family variants
            // carry a feature + not(feature) arm, mirroring dial_locator. No
            // catch-all — a NEW `Proto` variant forces a compile-time decision here
            // (the fail-fast the once-present `other` arm silently absorbed).
            // Adding the always-covered QuicDatagram arm exhausted the enum, which
            // made that catch-all unreachable under any ws+tls build (a
            // -D unreachable-patterns error the partial `--features quic-datagram`
            // build never surfaced — the y408 feature-split lesson).
        },
        AnyLocator::Named {
            proto,
            host,
            port,
            socket,
            // R2496 — the retry tail is the RE-DIAL schedule's input, and this
            // arm is a single dial (or bind): it has no schedule to layer over.
            retry: _,
            // R2599 — the listen material the quic-family arms below lay over
            // the ambient config; the same cfg-twin as the dial dispatcher,
            // for the same reason. R2606 widened it to the union for the tls
            // acceptor, exactly as on the dial side.
            #[cfg(any(feature = "transport-link-quic", feature = "transport-link-tls"))]
            tls,
            #[cfg(not(any(feature = "transport-link-quic", feature = "transport-link-tls")))]
                tls: _,
            // R2944 — a listener's QoS metadata declares nothing for the
            // links it accepts: upstream seeds an accepted link from that
            // link's own src endpoint, not from the listen endpoint.
            qos: _,
            // The stream keys choose the offer of the quic-family listeners
            // below; the same cfg-twin as on the dial side.
            #[cfg(feature = "transport-link-quic")]
            quic_streams,
            #[cfg(not(feature = "transport-link-quic"))]
                quic_streams: _,
        } => match proto {
            Proto::Tcp => Ok(BoundListener::Tcp(
                bind_tcp_host(
                    &format!("{host}:{port}"),
                    &cfg.link_socket(named_options(&socket), proto).await?,
                )
                .await?,
            )),
            // A `ws/...` NAME acceptor: bind the resolved TCP host (the RFC6455
            // upgrade is per-accept, as in the numeric arm). Non-ws non-tcp names
            // stay unwired (acceptor + non-tcp name resolution both).
            #[cfg(feature = "transport-link-ws")]
            Proto::Ws => Ok(BoundListener::Ws(
                bind_tcp_host(
                    &format!("{host}:{port}"),
                    &cfg.link_socket(named_options(&socket), proto).await?,
                )
                .await?,
            )),
            // A `tls/...` NAME acceptor: bind the resolved TCP host + carry the
            // server cert (the handshake is per-accept, as in the numeric arm).
            #[cfg(feature = "transport-link-tls")]
            // R2606 — same seam as the numeric bind arm.
            Proto::Tls => {
                match tls_accept_server_config(named_tls_material(&tls), cfg.tls.as_ref()).await? {
                    Some(server_config) => Ok(BoundListener::Tls(
                        bind_tcp_host(
                            &format!("{host}:{port}"),
                            &cfg.link_socket(named_options(&socket), proto).await?,
                        )
                        .await?,
                        server_config,
                        // R2608/R2609 — the named bind twin of the numeric arm.
                        TlsAcceptPolicy::from_material(
                            named_tls_material(&tls),
                            &cfg.link_defaults,
                        ),
                    )),
                    None => Err(unsupported(
                        "tls acceptor requires AcceptConfig.tls (a server cert + key), \
                         or a locator tail carrying its own certificate material",
                    )),
                }
            }
            // R311y601 — the remaining three NAME acceptors, so the listen half
            // resolves names for every scheme its dial half does. Each resolves
            // through the [`resolve_locator_addrs`] SSOT and binds the first
            // candidate that takes, mirroring `bind_tcp_host`'s walk; the arm is
            // otherwise its numeric twin. Without these a deploy could dial
            // `quic/HOST:port` but not listen on one, and the asymmetry would
            // read as a transport gap rather than a missing four lines.
            #[cfg(feature = "transport-link-udp")]
            Proto::Udp => {
                let addrs = resolve_locator_addrs(&host, port).await?;
                let link_socket = &cfg.link_socket(named_options(&socket), proto).await?;
                Ok(BoundListener::Udp(
                    first_reachable(addrs, &format!("udp/{host}:{port}"), |addr| {
                        bind_udp_demux(addr, link_socket)
                    })
                    .await?,
                ))
            }
            #[cfg(not(feature = "transport-link-udp"))]
            Proto::Udp => Err(unsupported(
                "udp acceptor requires the transport-link-udp feature",
            )),
            // `bind_quic` / `bind_quic_datagram` are async since R2590, so they
            // feed the walk directly, like their udp sibling above.
            #[cfg(feature = "transport-link-quic")]
            Proto::Quic => {
                // R2599 — same seam as the numeric bind arm.
                let server_config =
                    quic_accept_server_config(named_tls(&tls), cfg.quic.as_ref(), "quic").await?;
                let addrs = resolve_locator_addrs(&host, port).await?;
                let link_socket = &cfg.link_socket(named_options(&socket), proto).await?;
                Ok(BoundListener::Quic(
                    first_reachable(addrs, &format!("quic/{host}:{port}"), |addr| {
                        bind_quic_with_streams(
                            addr,
                            server_config.clone(),
                            link_socket,
                            quic_streams,
                        )
                    })
                    .await?,
                    // R2600 — a NAMED listen tail carries the policy too.
                    cfg.link_defaults
                        .closes_on_expiration(proto, named_tls(&tls)),
                ))
            }
            #[cfg(not(feature = "transport-link-quic"))]
            Proto::Quic => Err(unsupported(
                "quic acceptor requires the transport-link-quic feature",
            )),
            #[cfg(feature = "transport-link-quic-datagram")]
            Proto::QuicDatagram => {
                // R2599 — the datagram twin, through the same seam.
                let server_config =
                    quic_accept_server_config(named_tls(&tls), cfg.quic.as_ref(), "quic-datagram")
                        .await?;
                let addrs = resolve_locator_addrs(&host, port).await?;
                let link_socket = &cfg.link_socket(named_options(&socket), proto).await?;
                Ok(BoundListener::QuicDatagram(
                    first_reachable(addrs, &format!("quic-datagram/{host}:{port}"), |addr| {
                        bind_quic_datagram(addr, server_config.clone(), link_socket)
                    })
                    .await?,
                    // R2600 — the named datagram twin, same policy.
                    cfg.link_defaults
                        .closes_on_expiration(proto, named_tls(&tls)),
                ))
            }
            #[cfg(not(feature = "transport-link-quic-datagram"))]
            Proto::QuicDatagram => Err(unsupported(
                "quic-datagram acceptor requires the transport-link-quic-datagram feature",
            )),
            #[cfg(feature = "transport-link-udp-reliable")]
            Proto::UdpReliable => {
                let addrs = resolve_locator_addrs(&host, port).await?;
                let link_socket = &cfg.link_socket(named_options(&socket), proto).await?;
                Ok(BoundListener::UdpReliable(
                    first_reachable(addrs, &format!("udp/{host}:{port}?rel=1"), |addr| {
                        bind_udp_reliable_with_streams(addr, link_socket, quic_streams)
                    })
                    .await?,
                ))
            }
            #[cfg(not(feature = "transport-link-udp-reliable"))]
            Proto::UdpReliable => Err(unsupported(
                "reliable udp (rel=1) acceptor requires the transport-link-udp-reliable feature",
            )),
            // With the ws / tls BACKEND off their arms above vanish, so the
            // `Proto` match is exhaustive only through these twins — the same
            // cfg/not(cfg) pairing every sibling arm carries. No catch-all: a
            // NEW `Proto` variant must force a decision here (R311y408).
            #[cfg(not(feature = "transport-link-ws"))]
            Proto::Ws => Err(unsupported(
                "ws acceptor requires the transport-link-ws feature",
            )),
            #[cfg(not(feature = "transport-link-tls"))]
            Proto::Tls => Err(unsupported(
                "tls acceptor requires the transport-link-tls feature",
            )),
        },
        // R311y805 — the LAST unwired acceptor scheme. A serial "bind" opens
        // nothing: `SerialListener` records the endpoint and `accept_raw` opens the
        // device, which is zenoh's own shape (`new_listener` creates no port
        // either; its accept task does, `unicast.rs:321-373`). The comment this
        // replaced ("a tty open, not a listen bind") was a true observation used as
        // a reason not to wire it -- but the seam does not require a listen queue,
        // only a `BoundListener` that can accept, and every non-socket sibling
        // (unixpipe's FIFO rendezvous, the udp demux) had already established that.
        // `AnyLocator::Serial` is an ALWAYS-present variant (the locator GRAMMAR is
        // ungated in wz-session-core, only the tty BACKEND is gated), so the arm
        // exists in both feature configs, exactly as the dial arm does.
        //
        // R2727 — `release_on_close` is now HONOURED rather than refused, and the
        // refusal R2722 put here is gone rather than softened. The key's whole
        // meaning is what the re-accept does with the device: upstream re-creates
        // the port when it is true and RETAINS the open one when it is false
        // (`io/zenoh-links/zenoh-link-serial/src/unicast.rs` @ `if release_on_close {`,
        // guarding the `ZSerial::new` its accept task runs, and
        // @ `if self.release_on_close {` in the link's `close`, guarding the
        // `unset_port()` that drops the port's fd). That is a property of the
        // LISTENER, so it is the listener's liveness channel that carries it, and
        // `SerialLiveness::new` takes it as "retain", inverted from the key.
        //
        // What R2722 was right about is that a serial-side patch could not
        // express it: wz's accept MOVES the stream into the link and the split's
        // write half is owned by a spawned writer task whose contract is
        // `Output = ()` across ten pipelines. The missing structure was a way
        // HOME for the two halves, which is what `SerialRetainSlot` is; the
        // writer task contract is untouched, because the task takes the channel
        // as an argument and returns the half through it rather than out of its
        // `Output`.
        #[cfg(feature = "transport-link-serial")]
        AnyLocator::Serial(endpoint) => {
            let retain_device = !endpoint.options.release_on_close;
            Ok(BoundListener::Serial(SerialListener {
                endpoint,
                liveness: SerialLiveness::new(retain_device),
            }))
        }
        #[cfg(not(feature = "transport-link-serial"))]
        AnyLocator::Serial(_ep) => Err(unsupported(
            "serial acceptor requires the transport-link-serial feature",
        )),
        // R311y378 (accept-symmetry Stage 4) — a unixsock acceptor binds a
        // `UnixListener` (`bind_unixsock`) into `BoundListener::Unixsock`, the
        // accept-side mirror of `dial_locator`'s `AnyLocator::Unixsock =>
        // DialedLink::Unixsock`. `AnyLocator::Unixsock` is an always-present
        // variant (ungated in wz-session-core), so the arm exists in BOTH
        // feature configs: backend-on binds; backend-off is a typed
        // `Unsupported` (no cross-crate gate skew — the variant's gate and this
        // arm's gate cannot disagree), exactly as the dial arm does.
        #[cfg(all(feature = "transport-link-unixsock", unix))]
        AnyLocator::Unixsock(ep) => Ok(BoundListener::Unixsock(bind_unixsock(&ep.path).await?)),
        #[cfg(not(all(feature = "transport-link-unixsock", unix)))]
        AnyLocator::Unixsock(_ep) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unixsock accept requires the transport-link-unixsock feature",
        )),
        // R311y379 (accept-symmetry Stage 4, second arm) — a vsock acceptor
        // binds a `VsockListener` (`bind_vsock`) into `BoundListener::Vsock`, the
        // accept-side mirror of `dial_locator`'s `AnyLocator::Vsock =>
        // DialedLink::Vsock`. Like the dial arm, gated `all(transport-link-vsock,
        // target_os = "linux")` (AF_VSOCK is Linux-only), with the
        // cfg-off/non-Linux twin returning a typed `Unsupported` so the
        // always-present `AnyLocator::Vsock` variant stays exhaustive on every
        // target.
        #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
        AnyLocator::Vsock(ep) => Ok(BoundListener::Vsock(bind_vsock(ep.cid, ep.port)?)),
        #[cfg(not(all(feature = "transport-link-vsock", target_os = "linux")))]
        AnyLocator::Vsock(_ep) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "vsock accept requires the transport-link-vsock feature on Linux",
        )),
        // R311y380 / R311y392 (accept-symmetry Stage 4, third arm) — a unixpipe
        // acceptor `mkfifo`s the base request channel + spawns the multi-client
        // acceptor task (`bind_unixpipe`, now ASYNC like `bind_udp_demux` — it
        // spawns a task) into `BoundListener::Unixpipe`, the accept-side mirror of
        // `dial_locator`'s `AnyLocator::Unixpipe => DialedLink::Unixpipe`. Like the
        // vsock arm, gated `all(transport-link-unixpipe, unix)` (upstream serves
        // the link on every Unix; the FIFO `O_RDWR` open is made through `std`),
        // with the cfg-off/non-Unix twin returning a typed `Unsupported` so the
        // always-present `AnyLocator::Unixpipe` variant (ungated in
        // wz-session-core) stays exhaustive on every target. `udp` is the remaining
        // acceptor extension point.
        // The locator's `file_mask` over the unixpipe kind's, as the dial arm lays it.
        #[cfg(all(feature = "transport-link-unixpipe", unix))]
        AnyLocator::Unixpipe(ep) => Ok(BoundListener::Unixpipe(
            bind_unixpipe(
                &ep.path,
                ep.file_mask.or(cfg.link_defaults.unixpipe_file_mask()),
            )
            .await?,
        )),
        #[cfg(not(all(feature = "transport-link-unixpipe", unix)))]
        AnyLocator::Unixpipe(_ep) => Err(unsupported(
            "unixpipe accept requires the transport-link-unixpipe feature on a Unix target",
        )),
    }
}

/// Log the bound address, accept one peer, run its scheme's SERVER handshake,
/// log it — the accept-side counterpart to the Initiator's "connected to .. over
/// .." line, and the ONE-SHOT (consuming) twin of the multi-accept
/// [`BoundListener::accept_raw`] + [`AcceptedLink::handshake`]. Delegates its
/// accept + per-scheme handshake mechanics to those two (the mechanism SSOT), so
/// adding a transport touches only [`AcceptedLink`], not here. The "wz accept:"
/// prefix tags the demo's logs; the e2e harness owns a binary-name-tagged copy of
/// this shape. The "; ws server upgrade" / "; tls server handshake" completion
/// note is logged AFTER the handshake succeeds (R311y375 obs#1) — a failed ws/tls
/// handshake returns the error here and never logs a spurious "accepted peer".
async fn accept_bound(mut listener: BoundListener) -> io::Result<DialedLink> {
    listener.log_listening()?;
    let (accepted, peer) = listener.accept_raw().await?;
    // The completion-witness note (R311y375 obs#1): read from the scheme BEFORE
    // the handshake consumes `accepted`, but LOGGED only after the handshake
    // SUCCEEDS below.
    let note = accepted.server_handshake_note();
    let link = accepted.handshake().await?;
    log::info!("wz accept: accepted peer {peer}{note}");
    Ok(link)
}

/// Accept ONE peer from a *borrowed* [`BoundListener`] — the multi-accept
/// counterpart of `accept_bound` (which CONSUMES the listener for the one-shot
/// session-open contract). Borrowing keeps the listener bound across accepts, so
/// a host that serves N SEQUENTIAL clients binds once via [`bind_endpoint`] then
/// loops this + [`accept_and_open_session`], opening and driving ONE session at a
/// time (the caller's loop owns the re-accept). This is the bind-once/accept-many
/// seam at the session-open layer that the [`crate::accept_loop`] docstring
/// references — distinct from the full [`accept_loop`](crate::accept_loop), which
/// holds N CONCURRENT faces: this seam suits a per-client-Session host (e.g. the
/// demo's `--storage-host` admin mode, where a pico `z_put` then a pico `z_get`
/// are separate one-shot connections a single 1:1 unicast Session cannot both
/// serve).
///
/// R2355 — this took a `&TcpListener` and was the LAST seam in the tree that
/// forced a listen endpoint down to tcp. R311y376 generalized the concurrent
/// [`accept_loop`](crate::accept_loop) to hold any [`BoundListener`], and the
/// one-shot `accept_bound` was never tcp-only; this sequential seam was left
/// behind, so a `--storage-host --listen ws/...` failed at bind with a typed
/// `Unsupported` while the same string on `--router` or `--listen` worked. It now
/// runs the same two steps its two siblings do — [`BoundListener::accept_raw`]
/// then [`AcceptedLink::handshake`] — so the per-scheme SERVER upgrade (ws
/// RFC6455, tls rustls) happens here rather than being unreachable, and the
/// mechanism stays in [`AcceptedLink`] rather than being spelled a third time.
/// The "; ws server upgrade" / "; tls server handshake" note is read BEFORE the
/// handshake consumes `accepted` and logged only AFTER it succeeds, exactly as in
/// `accept_bound`, so a failed upgrade never logs a spurious "accepted peer".
///
/// R2355 — `accept_bound` is a CODE SPAN throughout this doc, not an intra-doc
/// link. It is a private fn and this one is `pub`, so each `[`..`]` form is a
/// broken public-doc link that Layer C1bz counts; rewriting this doc took that
/// from two to three and pushed the crate one over budget. A span says the same
/// thing and resolves, which is the repair the budget asks for — the budget
/// follows the links, never the other way round.
pub async fn accept_bound_on(listener: &mut BoundListener) -> io::Result<DialedLink> {
    let (accepted, peer) = listener.accept_raw().await?;
    let note = accepted.server_handshake_note();
    let link = accepted.handshake().await?;
    log::info!("wz accept: accepted peer {peer}{note}");
    Ok(link)
}

/// Accept a `--listen`-style endpoint string to a raw [`DialedLink`] — the
/// std-layer accept seam, symmetric to [`dial_endpoint`]. `plan_endpoint` is the
/// SHARED classifier (a listen string parses to an [`AnyLocator`] by the same
/// rules a connect string does — a scheme'd locator, or the scheme-less =
/// `tcp` convenience), then [`accept_locator`] performs the bind + accept.
///
/// R311pu — no `DialConfig` param (unlike [`dial_endpoint`]): the only cfg an
/// acceptor would consume is a TLS server config, and the TLS accept arm is a
/// not-yet-wired typed-`Unsupported` extension point in [`accept_locator`].
/// Adding the param now would be a dead param; it lands alongside the TLS
/// accept arm when a verified caller does. This is the accept-side counterpart
/// to the demo's `establish_link` Acceptor role, dissolving its inline
/// `TcpListener::bind` into the same library seam the Initiator role already
/// dials through.
/// R311qa — composes [`bind_endpoint`] + `accept_bound` (the one-shot mirror
/// of `bind_endpoint` + the multi-peer [`accept_loop`](crate::accept_loop)),
/// so the `plan_endpoint` classify + error-map lives once in `bind_endpoint`,
/// not duplicated here — the endpoint-layer analogue of
/// `accept_locator = accept_bound ∘ bind_locator`.
pub async fn accept_endpoint(listen: &str, cfg: &AcceptConfig) -> io::Result<DialedLink> {
    // R311y374/375 — route through `accept_locator` (not `accept_bound` directly)
    // so a `ws/...` or `tls/...` listen string gets the per-scheme handshake its
    // scheme requires: `accept_locator` binds (consuming `cfg`'s server cert where
    // needed) + accepts + applies the handshake, while the tcp path stays
    // byte-identical (it delegates to `accept_bound`). The `plan_endpoint`
    // classify + error-map is kept here (mirrors `bind_endpoint`'s wrapping) so a
    // malformed `--listen` still surfaces the endpoint-layer error. `cfg` is the
    // accept mirror of `dial_endpoint`'s `DialConfig`.
    let locator = plan_endpoint(listen).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("wz listen: malformed / unsupported --listen {listen:?}: {e:?}"),
        )
    })?;
    accept_locator(locator, cfg).await
}

/// Bind a `--listen`-style endpoint string to a scheme-keyed [`BoundListener`] —
/// the bind-only seam symmetric to [`accept_endpoint`], consumed by the multi-peer
/// [`accept_loop`](crate::accept_loop) (a router/peer binds once, then holds the
/// listener and loops accepts). `plan_endpoint` classifies the string exactly
/// as [`accept_endpoint`] does; [`bind_locator`] performs the bind.
///
/// R311y376 (Stage 3) — the multi-peer accept loop now accepts every
/// [`BoundListener`] variant, so this seam yields the [`BoundListener`] directly
/// (was: projected to a raw [`tokio::net::TcpListener`] via a
/// `BoundListener::into_tcp` accessor, the tcp-only-loop restriction). The
/// cert-free shorthand for [`bind_endpoint_with_config`]: a `tcp` / `ws` / `udp`
/// listen binds; a `tls` / `quic` listen surfaces `Unsupported` because the
/// default [`AcceptConfig`] carries no server cert. A mesh `--router`/`--peer`
/// that threads its `--<scheme>-cert` uses [`bind_endpoint_with_config`]
/// (R311y405).
///
/// R2355 — EVERY caller of this seam now holds the [`BoundListener`]. The
/// sequential storage-host seam was the last one projecting to tcp, and
/// [`accept_bound_on`] borrows the listener instead, so `into_tcp` is deleted
/// rather than merely unused.
pub async fn bind_endpoint(listen: &str) -> io::Result<BoundListener> {
    bind_endpoint_with_config(listen, &AcceptConfig::default()).await
}

/// [`bind_endpoint`] with a caller-supplied [`AcceptConfig`] — the cert-threading
/// bind seam for a mesh `--router`/`--peer` that binds a `tls/...` or `quic/...`
/// listen, its `AcceptConfig.{tls,quic}` carrying the server cert the acceptor
/// presents (R311y405). `plan_endpoint` classifies the string exactly as
/// [`bind_endpoint`] does; [`bind_locator`] performs the bind, consuming `cfg`'s
/// server cert where the scheme needs it. The bind-only twin of [`accept_endpoint`]
/// (which already takes a `cfg`), so the accept and bind seams thread a cert the
/// same way; [`bind_endpoint`] is the `AcceptConfig::default()` (cert-free) form.
pub async fn bind_endpoint_with_config(
    listen: &str,
    cfg: &AcceptConfig,
) -> io::Result<BoundListener> {
    #[cfg(feature = "transport-link-app")]
    if let Some(app) = &cfg.app {
        return bind_app(app, listen).await;
    }
    let locator = plan_endpoint(listen).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("wz listen: malformed / unsupported --listen {listen:?}: {e:?}"),
        )
    })?;
    bind_locator(locator, cfg).await
}

/// Dial `connect` over the transport the program supplies: a `tcp/` locator as a stream, a `udp/`
/// one as a datagram link (in a build with the udp link). Any other is a typed `Unsupported`,
/// which an open names as an unknown scheme: the program's transport carries every link of the
/// config or none, and no locator falls through to the system's sockets.
#[cfg(feature = "transport-link-app")]
async fn dial_app(app: &SessionTransport, connect: &str) -> io::Result<DialedLink> {
    use wz_session_core::app_link_table::{kind_for_locator, AppLinkKind};
    match kind_for_locator(connect, false) {
        Some(AppLinkKind::StreamDial) => Ok(DialedLink::App(
            crate::app_link::dial_stream(&app.transport, connect, app.queue).await?,
        )),
        #[cfg(feature = "transport-link-udp")]
        Some(AppLinkKind::Datagram) => Ok(DialedLink::AppDatagram(
            crate::app_link::dial_datagram(&app.transport, connect, app.queue).await?,
        )),
        _ => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("the program's transport does not carry a dial of {connect:?} on this runtime"),
        )),
    }
}

/// Listen on `listen` over the transport the program supplies, refusing what [`dial_app`]
/// refuses for the same reason.
#[cfg(feature = "transport-link-app")]
async fn bind_app(app: &SessionTransport, listen: &str) -> io::Result<BoundListener> {
    use wz_session_core::app_link_table::{kind_for_locator, AppLinkKind};
    match kind_for_locator(listen, true) {
        Some(AppLinkKind::StreamListen) => Ok(BoundListener::App(
            crate::app_link::listen_stream(&app.transport, listen, app.queue).await?,
        )),
        #[cfg(feature = "transport-link-udp")]
        Some(AppLinkKind::DatagramListen) => Ok(BoundListener::AppDatagram(
            crate::app_link::listen_datagram(&app.transport, listen, app.queue).await?,
        )),
        _ => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "the program's transport does not carry a listen on {listen:?} on this runtime"
            ),
        )),
    }
}

/// Inbound read driver of a dialed link — the transport union on the read
/// side, so [`OpenedSession`] carries one concrete type whether the locator
/// dialed a stream or a datagram socket (the `LinkDriver` trait uses
/// `async fn`, which is not dyn-compatible, so the union is an enum rather
/// than a `Box<dyn LinkDriver>`). [`poll_and_dispatch_one`] drives it
/// generically via the [`LinkDriver`] impl, which forwards each method to the
/// inner driver.
pub enum InboundLink {
    Tcp(TcpReadDriver),
    #[cfg(feature = "transport-link-udp")]
    Udp(UdpReadDriver),
    #[cfg(feature = "transport-link-serial")]
    Serial(SerialReadDriver),
    #[cfg(feature = "transport-link-tls")]
    Tls(TlsReadDriver),
    #[cfg(feature = "transport-link-ws")]
    Ws(WsReadDriver),
    #[cfg(all(feature = "transport-link-unixsock", unix))]
    Unixsock(UnixsockReadDriver),
    #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
    Vsock(VsockReadDriver),
    #[cfg(all(feature = "transport-link-unixpipe", unix))]
    Unixpipe(UnixpipeReadDriver),
    #[cfg(feature = "transport-link-quic")]
    Quic(QuicReadDriver),
    #[cfg(feature = "transport-link-quic-datagram")]
    QuicDatagram(QuicDatagramReadDriver),
    #[cfg(feature = "transport-link-app")]
    App(AppReadDriver),
    #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
    AppDatagram(crate::app_link::AppDatagramReadDriver),
}

/// A link's read given over to a face's own thread ([`InboundLink::hand_over`]): what that
/// thread's link (`crate::face_pump::FaceLink`) is made of.
#[cfg(all(unix, feature = "transport-unicast", feature = "transport-link-tcp"))]
pub enum HandedLink {
    /// A TCP link's socket and the bytes its driver read past the last unit it handed.
    Stream(std::net::TcpStream, Vec<u8>),
    /// A UDP dial link's connected socket and the watch on its writer's latch.
    #[cfg(feature = "transport-link-udp")]
    Datagram(std::net::UdpSocket, crate::udp_pipeline::DatagramWriteWatch),
}

#[cfg(all(unix, feature = "transport-unicast", feature = "transport-link-tcp"))]
impl HandedLink {
    /// The link a face's own thread reads over what was handed: a stream link holding the bytes
    /// read before, or a datagram link lost at the wait after its writer failed. Fails only where
    /// the link's waker cannot be made.
    pub fn into_face_link(self) -> io::Result<crate::face_pump::FaceLink> {
        use crate::face_pump::{FaceLink, StreamLink};
        match self {
            Self::Stream(stream, held) => {
                StreamLink::with_held(stream, &held).map(FaceLink::Stream)
            }
            #[cfg(feature = "transport-link-udp")]
            Self::Datagram(socket, watch) => crate::face_pump::DatagramLink::new(socket)
                .map(|link| FaceLink::Datagram(link.watching(move || watch.has_tripped()))),
        }
    }
}

impl InboundLink {
    /// The link's read given over to a face's own thread: a TCP link and a UDP dial link whose
    /// drivers give it (`StreamReadDriver::hand_over`, `UdpReadDriver::hand_over`). `None` for
    /// any other link, and for one its driver keeps: the link is then read here as before. A link
    /// whose read was handed over is not polled again.
    #[cfg(all(unix, feature = "transport-unicast", feature = "transport-link-tcp"))]
    pub fn hand_over(&mut self) -> Option<HandedLink> {
        match self {
            InboundLink::Tcp(driver) => driver
                .hand_over()
                .map(|(stream, held)| HandedLink::Stream(stream, held)),
            #[cfg(feature = "transport-link-udp")]
            InboundLink::Udp(driver) => driver
                .hand_over()
                .map(|(socket, watch)| HandedLink::Datagram(socket, watch)),
            // Every other kind of link, where the build has one.
            #[cfg(any(
                feature = "transport-link-serial",
                feature = "transport-link-tls",
                feature = "transport-link-ws",
                feature = "transport-link-unixsock",
                all(feature = "transport-link-vsock", target_os = "linux"),
                feature = "transport-link-unixpipe",
                feature = "transport-link-quic",
                feature = "transport-link-quic-datagram",
                feature = "transport-link-app"
            ))]
            _ => None,
        }
    }

    /// For a link whose reads are about to be polled by a thread that has a reactor of its own
    /// (a face's thread): register the link's socket with that reactor, so that the thread
    /// sleeps in its own wait and is woken by the socket, not by another thread's reactor
    /// through a futex. Only a TCP link has a socket to give; any other link is left as it is.
    /// Called from inside a runtime with I/O enabled, before the reads begin.
    pub fn rebind_to_current_runtime(&mut self) {
        // `match` and not `if let`: a build with no other link feature has TCP as the
        // enum's only variant, where the pattern is irrefutable and the wildcard is
        // unreachable, and each of those is an error under `-D warnings`.
        match self {
            #[cfg(unix)]
            InboundLink::Tcp(driver) => driver.rebind_to_current_runtime(),
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }
}

impl LinkDriver for InboundLink {
    async fn open(&mut self) -> io::Result<()> {
        match self {
            InboundLink::Tcp(d) => d.open().await,
            #[cfg(feature = "transport-link-udp")]
            InboundLink::Udp(d) => d.open().await,
            #[cfg(feature = "transport-link-serial")]
            InboundLink::Serial(d) => d.open().await,
            #[cfg(feature = "transport-link-tls")]
            InboundLink::Tls(d) => d.open().await,
            #[cfg(feature = "transport-link-ws")]
            InboundLink::Ws(d) => d.open().await,
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            InboundLink::Unixsock(d) => d.open().await,
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            InboundLink::Vsock(d) => d.open().await,
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            InboundLink::Unixpipe(d) => d.open().await,
            #[cfg(feature = "transport-link-quic")]
            InboundLink::Quic(d) => d.open().await,
            #[cfg(feature = "transport-link-quic-datagram")]
            InboundLink::QuicDatagram(d) => d.open().await,
            #[cfg(feature = "transport-link-app")]
            InboundLink::App(d) => d.open().await,
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            InboundLink::AppDatagram(d) => d.open().await,
        }
    }

    async fn send(&mut self, frame: &TxFrame<'_>, reliability: Reliability) -> io::Result<()> {
        match self {
            InboundLink::Tcp(d) => d.send(frame, reliability).await,
            #[cfg(feature = "transport-link-udp")]
            InboundLink::Udp(d) => d.send(frame, reliability).await,
            #[cfg(feature = "transport-link-serial")]
            InboundLink::Serial(d) => d.send(frame, reliability).await,
            #[cfg(feature = "transport-link-tls")]
            InboundLink::Tls(d) => d.send(frame, reliability).await,
            #[cfg(feature = "transport-link-ws")]
            InboundLink::Ws(d) => d.send(frame, reliability).await,
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            InboundLink::Unixsock(d) => d.send(frame, reliability).await,
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            InboundLink::Vsock(d) => d.send(frame, reliability).await,
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            InboundLink::Unixpipe(d) => d.send(frame, reliability).await,
            #[cfg(feature = "transport-link-quic")]
            InboundLink::Quic(d) => d.send(frame, reliability).await,
            #[cfg(feature = "transport-link-quic-datagram")]
            InboundLink::QuicDatagram(d) => d.send(frame, reliability).await,
            #[cfg(feature = "transport-link-app")]
            InboundLink::App(d) => d.send(frame, reliability).await,
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            InboundLink::AppDatagram(d) => d.send(frame, reliability).await,
        }
    }

    async fn close(&mut self) -> io::Result<()> {
        match self {
            InboundLink::Tcp(d) => d.close().await,
            #[cfg(feature = "transport-link-udp")]
            InboundLink::Udp(d) => d.close().await,
            #[cfg(feature = "transport-link-serial")]
            InboundLink::Serial(d) => d.close().await,
            #[cfg(feature = "transport-link-tls")]
            InboundLink::Tls(d) => d.close().await,
            #[cfg(feature = "transport-link-ws")]
            InboundLink::Ws(d) => d.close().await,
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            InboundLink::Unixsock(d) => d.close().await,
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            InboundLink::Vsock(d) => d.close().await,
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            InboundLink::Unixpipe(d) => d.close().await,
            #[cfg(feature = "transport-link-quic")]
            InboundLink::Quic(d) => d.close().await,
            #[cfg(feature = "transport-link-quic-datagram")]
            InboundLink::QuicDatagram(d) => d.close().await,
            #[cfg(feature = "transport-link-app")]
            InboundLink::App(d) => d.close().await,
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            InboundLink::AppDatagram(d) => d.close().await,
        }
    }

    async fn poll_event(&mut self) -> LinkEvent {
        match self {
            InboundLink::Tcp(d) => d.poll_event().await,
            #[cfg(feature = "transport-link-udp")]
            InboundLink::Udp(d) => d.poll_event().await,
            #[cfg(feature = "transport-link-serial")]
            InboundLink::Serial(d) => d.poll_event().await,
            #[cfg(feature = "transport-link-tls")]
            InboundLink::Tls(d) => d.poll_event().await,
            #[cfg(feature = "transport-link-ws")]
            InboundLink::Ws(d) => d.poll_event().await,
            #[cfg(all(feature = "transport-link-unixsock", unix))]
            InboundLink::Unixsock(d) => d.poll_event().await,
            #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
            InboundLink::Vsock(d) => d.poll_event().await,
            #[cfg(all(feature = "transport-link-unixpipe", unix))]
            InboundLink::Unixpipe(d) => d.poll_event().await,
            #[cfg(feature = "transport-link-quic")]
            InboundLink::Quic(d) => d.poll_event().await,
            #[cfg(feature = "transport-link-quic-datagram")]
            InboundLink::QuicDatagram(d) => d.poll_event().await,
            #[cfg(feature = "transport-link-app")]
            InboundLink::App(d) => d.poll_event().await,
            #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
            InboundLink::AppDatagram(d) => d.poll_event().await,
        }
    }
}

/// Wire a [`DialedLink`] into the cooperating drivers the session FSM
/// consumes — the per-transport branch that converges on one shape: an
/// inbound [`InboundLink`] (`&mut LinkDriver` for the poll loop), an outbound
/// `Arc<dyn BoxedLinkDriver>` (`send_blocking` for the Lua actions), and the
/// writer-task join handle. TCP splits the stream (`wire_tcp_stream`); UDP
/// shares the socket ([`wire_udp_socket`]).
///
/// `link_rx`, `policy` and `limits` are the session's, the one the link belongs
/// to: `link_rx.buffer_size` is the read storage a stream link pools, and
/// `policy` and `limits` hold the policies and limits a link's writer reads, so a
/// link never reads the build.
pub fn wire_dialed_link_with_rx(
    dialed: DialedLink,
    link_rx: LinkRxConf,
    policy: &wz_session_core::policy::SessionPolicy,
    limits: &wz_session_core::limits::SessionLimits,
) -> (
    InboundLink,
    Arc<dyn BoxedLinkDriver + Send + Sync>,
    WriterHandle,
) {
    // Universal framing (u16 prefix). The lowlatency open helpers call
    // `wire_dialed_link_with_lowlatency` with a flag they flip at Established.
    wire_dialed_link_with_lowlatency(
        dialed,
        Arc::new(AtomicBool::new(false)),
        link_rx,
        policy,
        limits,
    )
}

/// transport-lowlatency — [`wire_dialed_link_with_rx`] sharing a lowlatency-wire
/// flag with the TCP link's read + write framing (the only link the lowlatency
/// negotiation is wired for today). The flag stays false through the handshake
/// and for every non-TCP link, so those wires are byte-identical to before; the
/// lowlatency open helper flips it at Established, switching the TCP frame prefix
/// to the 4-byte u32 zenoh lowlatency form.
///
/// The udp, ws, quic-datagram and serial links have readers of their own that
/// read each message into storage of its own and keep no pool, so
/// `link_rx.buffer_size` sizes the links that read through
/// `crate::stream_link`.
pub fn wire_dialed_link_with_lowlatency(
    dialed: DialedLink,
    lowlatency: Arc<AtomicBool>,
    link_rx: LinkRxConf,
    policy: &wz_session_core::policy::SessionPolicy,
    limits: &wz_session_core::limits::SessionLimits,
) -> (
    InboundLink,
    Arc<dyn BoxedLinkDriver + Send + Sync>,
    WriterHandle,
) {
    // Only the udp writer reads the snapshots here today.
    #[cfg(not(feature = "transport-link-udp"))]
    let _ = (policy, limits);
    match dialed {
        DialedLink::Tcp(stream) => {
            let (inbound, outbound, handle) =
                wire_tcp_stream_with_lowlatency(stream, lowlatency, link_rx);
            (InboundLink::Tcp(inbound), outbound, handle)
        }
        #[cfg(feature = "transport-link-udp")]
        DialedLink::Udp { socket, peer } => {
            let (inbound, outbound, handle) = wire_udp_socket(socket, peer, policy, limits);
            (InboundLink::Udp(inbound), outbound, handle)
        }
        // R311y382 — an accepted demux face: RX is the pump's per-src channel,
        // TX the shared listener socket (both in `inputs`), wired the same
        // `InboundLink::Udp` shape as the dial side.
        #[cfg(feature = "transport-link-udp")]
        DialedLink::UdpDemuxed { inputs, peer } => {
            let (inbound, outbound, handle) = wire_udp_demuxed(inputs, peer, policy, limits);
            (InboundLink::Udp(inbound), outbound, handle)
        }
        #[cfg(feature = "transport-link-serial")]
        DialedLink::Serial { stream, endpoint } => {
            let (inbound, outbound, handle) = wire_serial_stream(stream, &endpoint);
            (InboundLink::Serial(inbound), outbound, handle)
        }
        #[cfg(feature = "transport-link-tls")]
        DialedLink::Tls(stream, closes_on_expiration) => {
            let (inbound, outbound, handle) =
                wire_tls_stream(*stream, closes_on_expiration, link_rx);
            (InboundLink::Tls(inbound), outbound, handle)
        }
        #[cfg(feature = "transport-link-ws")]
        DialedLink::Ws(stream) => {
            let (inbound, outbound, handle) = wire_ws_stream(*stream);
            (InboundLink::Ws(inbound), outbound, handle)
        }
        #[cfg(all(feature = "transport-link-unixsock", unix))]
        DialedLink::Unixsock(stream) => {
            let (inbound, outbound, handle) = wire_unixsock_stream(stream, link_rx.buffer_size);
            (InboundLink::Unixsock(inbound), outbound, handle)
        }
        #[cfg(all(feature = "transport-link-vsock", target_os = "linux"))]
        DialedLink::Vsock(stream) => {
            let (inbound, outbound, handle) = wire_vsock_stream(stream, link_rx.buffer_size);
            (InboundLink::Vsock(inbound), outbound, handle)
        }
        #[cfg(all(feature = "transport-link-unixpipe", unix))]
        DialedLink::Unixpipe(link) => {
            let (inbound, outbound, handle) = wire_unixpipe_stream(link, link_rx.buffer_size);
            (InboundLink::Unixpipe(inbound), outbound, handle)
        }
        #[cfg(feature = "transport-link-quic")]
        DialedLink::Quic(link) => {
            let (inbound, outbound, handle) = wire_quic_stream(*link, link_rx.buffer_size);
            (InboundLink::Quic(inbound), outbound, handle)
        }
        #[cfg(feature = "transport-link-quic-datagram")]
        DialedLink::QuicDatagram(link) => {
            let (inbound, outbound, handle) = wire_quic_datagram(*link);
            (InboundLink::QuicDatagram(inbound), outbound, handle)
        }
        // R2810 — the inbound half IS the QUIC stream's read driver; the kind
        // the link reports lives on the outbound driver `wire_udp_reliable`
        // builds, so no inbound variant of its own is needed.
        #[cfg(feature = "transport-link-udp-reliable")]
        DialedLink::UdpReliable(link) => {
            let (inbound, outbound, handle) = wire_udp_reliable(*link, link_rx.buffer_size);
            (InboundLink::Quic(inbound), outbound, handle)
        }
        // Universal framing only: the lowlatency negotiation is wired for the system's TCP link,
        // and a pico session offers none.
        #[cfg(feature = "transport-link-app")]
        DialedLink::App(stream) => {
            let (inbound, outbound, handle) = wire_app_stream(stream, link_rx.buffer_size);
            (InboundLink::App(inbound), outbound, handle)
        }
        #[cfg(all(feature = "transport-link-app", feature = "transport-link-udp"))]
        DialedLink::AppDatagram(link) => {
            let (inbound, outbound, handle) = crate::app_link::wire_app_datagram(link);
            (InboundLink::AppDatagram(inbound), outbound, handle)
        }
    }
}

/// Live handles for a session brought up to Established by
/// [`connect_and_open_session`]. The caller continues the steady state by
/// threading `inbound` + `actions` + `engine` into
/// [`crate::session_glue::drive_session_until_terminal`], and awaits
/// `writer_handle` during teardown so a tail frame the FSM enqueues during
/// its final transition still drains to the peer. `clock` is the shared
/// monotonic epoch (Copy) the open phase used, returned so the steady-state
/// loop and any lease comparator stay on the same epoch.
pub struct OpenedSession {
    pub engine: SessionFsmUnicastMachine<SessionActionsBinding>,
    pub actions: Arc<SessionLinkActions>,
    pub inbound: InboundLink,
    /// The outbound writer's lifecycle handle — a LIVENESS TOKEN, not a
    /// teardown convenience. Dropping it SEALS the queue (R2367), after which
    /// the writer finishes what is buffered, exits, and the link's socket
    /// closes; the peer then sees the session go away.
    ///
    /// R2423 (open-debt item 688) — so a caller must keep it alive for as long
    /// as it intends to send, and the way that gets violated is not a forgotten
    /// `drop`. Rust 2021's disjoint closure capture takes only the FIELDS a
    /// closure body names, so
    ///
    /// ```text
    /// tokio::spawn(async move { drive_session_until_terminal(
    ///     &mut opened.inbound, &opened.actions, &mut opened.engine, .. ).await });
    /// ```
    ///
    /// captures four fields and leaves this one behind to be dropped at the end
    /// of the enclosing scope — killing the session microseconds after
    /// Established, with nothing in the source reading like a close. That is the
    /// shape that broke wz's REST bridge against a genuine zenohd: `publish`
    /// answered `500` and an SSE subscription answered `200` and then streamed
    /// only keepalives.
    ///
    /// R2455 — that paragraph is now a description of history rather than a rule
    /// the reader must remember: the [`Drop`] impl below makes the whole struct
    /// the capture unit, so the shape above carries this field into the task by
    /// construction and cannot leave it behind.
    pub writer_handle: WriterHandle,
    pub clock: TokioTime,
}

/// R2455 (open-debt item 695) — the capture unit is the WHOLE session, and this
/// impl is what says so to the compiler.
///
/// Rust 2021's disjoint capture takes only the fields a `move` closure names,
/// EXCEPT when the base's type implements `Drop`: then the closure captures the
/// whole variable, because dismantling it would move the `Drop` out from under
/// the value (rustc's capture truncation). So a body that names `inbound` /
/// `engine` / `clock` now carries [`Self::writer_handle`] — the liveness token —
/// along with them, and the "spawn a drive and seal the writer microseconds
/// later" trap stops being reachable from source.
///
/// It was reachable, three times, and only the third was found by a gate: wz's
/// REST bridge against a genuine zenohd (R2423, reported by a consumer), then
/// `session_multilink_e2e` and `session_multilink_deploy_e2e`, whose
/// `spawn_drive` helpers had exactly the documented shape and had been red on
/// hosted CI since R2367 (`249dc6d2`) made a dropped handle SEAL its queue.
/// R2423 wrote the trap down in [`Self::writer_handle`]'s doc and fixed the
/// callers it knew of; prose does not reach the caller written next week.
///
/// The body is empty ON PURPOSE — the fields' own `Drop`s already do the work in
/// declaration order, and what this impl contributes is the capture rule above.
/// An empty impl reads like dead code, so it is pinned where deleting it is not
/// quiet: `a_move_closure_carries_the_liveness_token_it_does_not_name` asserts
/// this type declares `Drop` and fails the BUILD (`E0277`, naming this type) if
/// it does not, and asserts the compiler rule underneath it with both arms.
///
/// The cost it accepts, stated rather than hidden: an `OpenedSession` can no
/// longer be taken apart field by field (`E0509`). That is the point — teardown
/// dismantles through [`OpenedSession::into_parts`], which hands the token back
/// BY NAME so the caller writes down what happens to it.
impl Drop for OpenedSession {
    fn drop(&mut self) {}
}

/// The parts of a dismantled [`OpenedSession`] — what
/// [`OpenedSession::into_parts`] hands back.
///
/// A named struct rather than a tuple because the LAST field is the point: a
/// caller that takes a session apart is deciding the fate of the liveness token,
/// and `parts.writer_handle` says which one where `parts.3` would not.
pub struct OpenedSessionParts {
    pub engine: SessionFsmUnicastMachine<SessionActionsBinding>,
    pub actions: Arc<SessionLinkActions>,
    pub inbound: InboundLink,
    /// The liveness token ([`OpenedSession::writer_handle`]). Dropping it seals
    /// the writer; [`WriterHandle::drain`] seals it and awaits the flush.
    pub writer_handle: WriterHandle,
    pub clock: TokioTime,
}

// R311y519 — the wall-clock drain budget that used to live here
// (`WRITER_DRAIN_MS`) is GONE, not relocated. It could not tell a wedged peer
// from a slow one, so it expired mid-progress on a loaded host and discarded
// frames `z_put` had already answered `Z_OK` for. Its wedged-peer half moved
// onto ONE write as `writer_queue::WRITER_STALL_MS`, and its termination half
// became the queue SEAL — see `crate::writer_queue` for the full argument.

impl OpenedSession {
    /// Terminal drain after the steady-state drive loop returns: drop the two
    /// `Arc<SessionLinkActions>` holders of the outbound sender — the `engine`'s
    /// `SessionActionsBinding` clone and the caller-held `actions` — so the
    /// `writer_task`'s channel closes, then await that task BOUNDED by
    /// `WRITER_DRAIN_MS`. Consuming `self` makes the engine-before-actions-
    /// before-await order correct-by-construction instead of a doc-only invariant
    /// (the regression the R292 `teardown` typestate was built to forbid); the
    /// bounded await is the same wedged-writer defense as `teardown::drain_writer`
    /// rather than an unbounded block. Callers that drive a session to terminal
    /// and hold no Close-frame / liveliness obligation (e.g.
    /// [`crate::accept_loop`] faces) drain through this single primitive; the demo
    /// keeps its richer R292 chain (Close emit + token undeclare precede the same
    /// drop+drain) for the single-session app path.
    /// R311qi — the remote peer's zid as learned at handshake (the routing
    /// identity a peer-mesh graph keys faces on), or `None` if the INIT exchange
    /// did not surface it. Delegates to
    /// [`SessionLinkActions::peer_zid`](wz_session_core::session_actions::SessionLinkActions::peer_zid)
    /// — captured from the inbound InitSyn (Accepting side) or InitAck
    /// (Initiating side), so a face exposes it regardless of which side opened
    /// it. Read once the session is Established (the accept loop reads it at
    /// `FaceUp`).
    pub fn peer_zid(&self) -> Option<Vec<u8>> {
        self.actions.peer_zid()
    }

    /// R311y463 — the remote peer's WhatAmI role, or `None` if the INIT exchange
    /// never surfaced it. The sibling of [`Self::peer_zid`]: together they are the
    /// TWO inputs the routing boundary classifies a face by
    /// (`tier_of(peer_whatami_routing(..))`), and the tier decides whether the face
    /// is eligible for the CLIENT-only token / subscriber future-push and
    /// current-dump paths at all.
    ///
    /// `None` is kept DISTINCT from `Some(Peer)` on purpose, which is why this does
    /// not reuse `peer_whatami_routing`'s warn-and-default-to-Peer: at the routing
    /// boundary defaulting is correct (an unclassifiable face must route nothing
    /// dangerous), but for an OBSERVER "the role never arrived" and "the peer said
    /// peer" are different facts, and conflating them is what makes a face that
    /// silently routes nothing indistinguishable from one that correctly routes
    /// nothing. The wire -> role mapping stays the `WhatAmI::from_wire` SSOT rather
    /// than a second copy here.
    pub fn peer_whatami(&self) -> Option<wz_codecs::whatami::WhatAmI> {
        self.actions
            .peer_whatami_wire()
            .and_then(wz_codecs::whatami::WhatAmI::from_wire)
    }

    /// R311y205 (transport-multilink IMPL-2b-ii) — the peer's captured ephemeral
    /// multilink pubkey (encoded ZPublicKey bytes), latched during the 0x4
    /// handshake, or `None` if this session did not negotiate multilink
    /// (max_links=1). The aggregation join reads it at `FaceUp` to bind a second
    /// link to the SAME logical session (config-equality against the first link's
    /// captured key).
    #[cfg(feature = "transport-multilink")]
    pub fn multilink_pubkey(&self) -> Option<Vec<u8>> {
        self.actions.multilink_pubkey()
    }

    /// R311y9 — public snapshot of this session's transport byte/message
    /// counters (`transport-stats`). Delegates to
    /// [`SessionLinkActions::stats_report`](wz_session_core::session_actions::SessionLinkActions::stats_report);
    /// the standalone read path (the adminspace `@/<zid>/.../stats` consumer
    /// stays P4). Returns a plain-integer
    /// [`wz_session_core::stats::TransportStatsReport`].
    #[cfg(feature = "transport-stats")]
    pub fn stats(&self) -> wz_session_core::stats::TransportStatsReport {
        self.actions.stats_report()
    }

    /// `resource-snapshot` — what this session's receive path has counted: the
    /// transport messages and the spacing of the ones that made an interval.
    /// Delegates to
    /// [`SessionLinkActions::message_reading`](wz_session_core::session_actions::SessionLinkActions::message_reading).
    #[cfg(feature = "resource-snapshot")]
    pub fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.actions.message_reading()
    }

    /// R2825 — a copy of this session's stats-registry partition: the
    /// labelled families a node's metrics document is written from. Delegates
    /// to
    /// [`SessionLinkActions::stats_metrics`](wz_session_core::session_actions::SessionLinkActions::stats_metrics).
    #[cfg(feature = "transport-stats")]
    pub fn stats_metrics(&self) -> wz_session_core::stats_registry::TransportMetrics {
        self.actions.stats_metrics()
    }

    /// R2455 — the ONE dismantle: consume this session into its parts, handing
    /// the liveness token back BY NAME.
    ///
    /// The [`Drop`] impl on [`OpenedSession`] is what makes this the only route
    /// (every field-by-field move is now `E0509`), and that is the trade: a
    /// caller can no longer take the drive-time fields and leave
    /// [`Self::writer_handle`] behind to be sealed by scope exit, because taking
    /// anything means taking everything and saying so.
    ///
    /// The `unsafe` is the std-documented destructure of a `Drop` type and is
    /// the only one this seam has.
    pub fn into_parts(self) -> OpenedSessionParts {
        // The value must not run its own `Drop` while its fields are being moved
        // out from under it, which is exactly what `ManuallyDrop` suppresses.
        let this = core::mem::ManuallyDrop::new(self);
        // SAFETY: `this` is a `ManuallyDrop`, so nothing will ever drop the
        // value these reads take ownership OF, and each field is read exactly
        // once — so no value is duplicated and none is freed twice. The reads
        // are of initialized, properly aligned fields of a live value.
        unsafe {
            OpenedSessionParts {
                engine: core::ptr::read(&this.engine),
                actions: core::ptr::read(&this.actions),
                inbound: core::ptr::read(&this.inbound),
                writer_handle: core::ptr::read(&this.writer_handle),
                clock: core::ptr::read(&this.clock),
            }
        }
    }

    pub async fn drain_to_close(self) {
        let OpenedSessionParts {
            engine,
            actions,
            inbound,
            writer_handle,
            clock: _,
        } = self.into_parts();
        drop(inbound);
        drop(engine);
        // What the session still holds open is handed to the writer BEFORE the last owner of
        // the session lets go. A link whose writer pulls what the session stages flushes it at
        // idle through a hook that holds the session weakly (`session_glue`), so once `actions`
        // is dropped the hook finds nothing and the frame open in each conduit is dropped with
        // the session: the puts of the last milliseconds, returned `Z_OK` to the caller, never
        // reach the queue the seal below then drains. A session without the batching window
        // has nothing open and this answers the feature error, which is not a failure here.
        let _ = actions.batch_flush();
        drop(actions);
        // R311y519 — SEAL, then await to completion. The two local drops above
        // stay: releasing them first is what lets the writer finish a queue no
        // one is still adding to, and the seal is what makes termination
        // independent of whoever ELSE still holds a clone (on the accept path
        // the forwarder's `FaceEntry` does, and under `transport-multilink` it
        // cannot simply be released earlier). The previous wall-clock budget
        // could not distinguish a wedged peer from a slow one and discarded
        // acknowledged frames; that defence now lives on one write.
        writer_handle.drain().await;
    }
}

/// Why a session did not reach Established.
#[derive(Debug)]
pub enum OpenError {
    /// The locator string did not parse into a typed endpoint (R311ew —
    /// surfaced by [`open_session_at`] / [`open_session_static`] when a
    /// scouting-supplied or configured locator is malformed).
    BadLocator(AnyLocatorError),
    /// Dial failed (TCP connect refused, socket bind error), or the locator
    /// protocol is not compiled in (a `udp/...` locator with the
    /// `transport-link-udp` feature off surfaces a typed `Unsupported` here).
    Dial(io::Error),
    /// R311y376 — the accept-side transport (ws/tls) SERVER handshake failed
    /// before the session handshake (a rejected rustls client, a malformed
    /// RFC6455 upgrade). The accept-side twin of [`Self::Dial`]: where a dialed
    /// face surfaces a failed client handshake as `Dial`, an accepted non-tcp face
    /// in the multi-peer [`accept_loop`](crate::accept_loop) surfaces its failed
    /// SERVER handshake here (a `FaceFailed`, isolated — one peer's bad handshake
    /// never sinks the loop). Only the loop's deferred-handshake path
    /// ([`AcceptedLink::handshake`]) produces it; the one-shot `accept_bound`
    /// returns the raw `io::Error` instead.
    AcceptHandshake(io::Error),
    /// The link was lost mid-handshake (peer closed before OpenAck).
    LinkLost(LostCause),
    /// The FSM reached a terminal state before Established — e.g. a peer
    /// Close during the handshake.
    Terminal,
    /// A handshake timeout fired before Established: the peer did not
    /// complete the handshake within its bound (`SessionTimeouts::opening_ms`,
    /// raised as `init_ack.timeout` / `open_ack.timeout`; `link.open_timeout`
    /// 5s). The host
    /// deadline-sweep raises the timeout event once the open loop's tick
    /// advances past the deadline, driving the FSM to `Closing`. An open run
    /// within its node's bound ([`open_within`]) ends at that bound first, as
    /// [`Self::OpenTimeout`]; this is the answer for a link handed in alone.
    /// Distinguished from [`Self::Terminal`] via the close-reason trace: a
    /// timeout transition runs `set_close_reason_generic` (so
    /// `set_close_reason_count >= 1` with `CloseReason::Generic`), whereas a
    /// peer Close / link loss reaches `Closed` without a close-reason action.
    HandshakeTimeout,
    /// The open of an endpoint, its dial and its handshake, did not reach Established within
    /// `transport/unicast/open_timeout` (the bound carried here): [`open_within`]'s answer, the
    /// one upstream gives when its `open_transport_unicast` times out.
    OpenTimeout(std::time::Duration),
    /// R311kc — the peer's InitAck size parameters exceeded our InitSyn
    /// advertisement (zenoh-pico `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION`,
    /// unicast/transport.c:123-140: every InitAck size parameter must be
    /// `<=` the InitSyn's). The dispatcher rejected the session — the FSM
    /// took the `framing.error` arm (Closing with `CloseReason::Invalid`,
    /// wire Close(INVALID)) and the open loop surfaces the typed reason
    /// here instead of folding it into [`Self::Terminal`].
    InitAckCapsRejected,
    /// R311y817 — the peer's InitAck announced a `0x7` PATCH level ABOVE the
    /// one our InitSyn advertised (zenoh `PatchFsm::recv_init_ack`'s
    /// `bail!`, `ext/patch.rs:78-84`; zenoh-pico's `_Z_ERR_GENERIC` at
    /// `unicast/transport.c:142-148`). Same rule family as
    /// [`Self::InitAckCapsRejected`] — "less or equal than the one in the
    /// InitSyn" — applied to the establishment parameter that rides the ext
    /// chain rather than the body, so the body-only caps validator could
    /// never have seen it. The dispatcher took the
    /// `establishment.ext_rejected` arm (Closing with `CloseReason::Generic`,
    /// R311y823 — zenoh closes GENERIC for every extension handler's failure
    /// and reserves INVALID for the body's size parameters); typed separately
    /// because it diagnoses a protocol-revision mismatch, not an over-large
    /// size.
    ///
    /// Ungated, like its sibling above: an open loop's typed vocabulary is
    /// the same in every build, and only the arm that PRODUCES it needs the
    /// codec.
    InitAckPatchRejected,
    /// The dial named a node and the InitAck came from another zid (decision
    /// D4 of `docs/session-lifecycle-intent.md`): another node answers at the
    /// locator. The dispatcher took the `framing.error` arm (Closing with
    /// `CloseReason::Invalid`, upstream's reason for this check) before any
    /// OpenSyn. Ungated, like its siblings above.
    InitAckPeerMismatch,
    /// The node refused the link while its handshake ran: it holds, or prefers, another link to
    /// the node on the other end ([`wz_session_core::link_admission::LinkAdmission`]). The peer
    /// was sent `Close(MAX_LINKS)` and the FSM did not advance. Not a failure of the peer or of
    /// the link, so an opener that dialled does not report it as one.
    LinkRefused,
    /// R3b — a Z_EXT_AUTH method rejected the peer during the handshake (a bad
    /// usrpwd credential, unknown user, missing required sub-ext, or a malformed
    /// auth ext). The dispatcher took the `establishment.ext_rejected` arm
    /// (Closing with `CloseReason::Generic`, wire Close(GENERIC), R311y823);
    /// the open loop surfaces the
    /// carried [`AuthError`](wz_session_core::auth_dispatch::AuthError) here
    /// instead of folding it into [`Self::Terminal`]. The wz mirror of zenoh's
    /// establishment FSM `?`-propagating the usrpwd verify error into a close.
    #[cfg(feature = "session-extauth")]
    AuthRejected(wz_session_core::auth_dispatch::AuthError),
    /// session-extqos (R311y506) — the peer's `init::ext::QoSLink` could not be
    /// reconciled with ours: a priority band on the wrong side of the
    /// containment, a contradicting reliability, both QoS forms at once, or an
    /// invalid z64 body. Every one is a `zerror!` bail-out inside zenoh's
    /// `QoSFsm::recv_init_syn` / `recv_init_ack` that aborts establishment, so
    /// the dispatcher took the `establishment.ext_rejected` arm (Closing with
    /// `CloseReason::Generic`, R311y823) and the typed reason surfaces here
    /// rather than folding into [`Self::Terminal`].
    #[cfg(feature = "session-extqos")]
    QosLinkRejected(wz_session_core::extqos::QosLinkError),
    /// session-extshm — the peer's `open::ext::Shm` committed the link to
    /// shared memory this node cannot honour (an OpenSyn the acceptor cannot
    /// read or verify, an OpenAck after an offer the initiator could not use),
    /// which zenoh 1.10.2 refuses rather than run with shared memory on one
    /// side; the dispatcher took the `establishment.ext_rejected` arm (Closing
    /// with `CloseReason::Generic`) and the typed reason surfaces here, for
    /// either role.
    #[cfg(feature = "session-extshm")]
    ShmChallengeRejected,
    /// session-extshm (R311y507) — the SHM offer was accepted but this node
    /// could not publish its own POSIX auth segment (`/dev/shm` full, not
    /// mounted, permissions). A hard error rather than a silent downgrade.
    #[cfg(feature = "session-extshm")]
    ShmAuthSegment(std::io::Error),
    // R2783 — `AuthEntropy` (R4a), the error an accept seam returned when it
    // could not draw a challenge from OS entropy, is gone with the last seam
    // that drew one. R2779 moved the auth challenges and R2783 the multilink
    // one into the session's InitAck, where a failed draw refuses (auth) or
    // withholds (multilink) that handshake's challenge instead of aborting the
    // open; no seam here draws a challenge any more, so nothing constructed
    // this variant.
    /// The bounded iteration budget elapsed before Established (test guard;
    /// production passes `None`).
    IterationLimit,
    /// Every configured static locator failed (parse / dial / handshake) —
    /// the static-mode "configured locators are wrong / unreachable"
    /// diagnostic (docs/scouting-fsm.md §2.4.3 reason #1). Only returned by
    /// [`open_session_static`].
    NoReachableLocator,
    /// The static deploy config's `listen=` / `connect=` pair does not name a
    /// transport half this build can bring up — today only "both at once",
    /// which needs the `_z_new_peer` multi-peer path wz has no analog of.
    /// Raised BEFORE any socket is touched, by
    /// [`resolve_static_config`];
    /// pico's own answer to the same pair under `Z_FEATURE_UNICAST_PEER == 0`
    /// is `_Z_ERR_GENERIC` (`vendor/zenoh-pico/src/net/session.c:107-108`).
    /// Distinct from [`Self::NoReachableLocator`], which means the config was
    /// coherent and the peers were not there.
    #[cfg(feature = "scouting-static")]
    BadStaticConfig(wz_session_core::scout_static::StaticConfigError),
    /// R311py — the `--connect`-style string parsed to a valid locator that is
    /// NOT a reconnect target (a `serial/...` endpoint: no client reopen-task
    /// model, pico parity). Only returned by
    /// [`crate::reconnect::reconnect_endpoint`], which narrows the parsed
    /// [`AnyLocator`] to the reconnectable subset; the typed
    /// [`NotReconnectable`](wz_session_core::reconnect::NotReconnectable) is
    /// carried through rather than flattened to a string so the caller can
    /// distinguish it from a malformed-locator [`Self::BadLocator`].
    NotReconnectable(wz_session_core::reconnect::NotReconnectable),
    /// R311y435 — the [`SessionOffer`]
    /// asked for a capability whose cargo feature this build does not carry
    /// (e.g. [`TransportMode::LowLatency`]
    /// without `transport-lowlatency`). Surfaced BEFORE the handshake drives, so
    /// no wire byte is emitted for a session that could not honour its own
    /// offer. Deliberately not a silent downgrade to the universal transport: a
    /// caller that configured the lean path and got the Frame-wrapped one would
    /// discover it only by packet capture. zenoh has no counterpart because its
    /// capabilities are always compiled in; this is the honest half of wz's
    /// compile-time feature elision.
    UnsupportedCapability(wz_session_core::transport_mode::UnsupportedCapability),
    /// R2376 — a reopen attempt's PLAN yielded no candidate to dial: the
    /// scouting window closed with no Hello, so there is no address to try.
    /// pico's `_Z_ERR_SCOUT_NO_RESULTS`, raised at the same point (`_z_open`'s
    /// scout branch, which errors when `len == 0`) and classified the same way
    /// — [`crate::reconnect::ReconnectingSession`]'s transient set admits it,
    /// so the supervisor scouts again after its backoff instead of abandoning
    /// the session.
    ///
    /// Distinct from [`Self::NoReachableLocator`], which means candidates
    /// existed and every one of them failed: this one means the plan produced
    /// none at all, and the two call for different operator action (nobody is
    /// answering the group, versus the peer that answered will not accept).
    NoTargets,
    /// The width of sequence numbers the session's parameters offer is one the build's
    /// `sn-resolution` domain leaves out
    /// ([`wz_session_core::sn::sn_resolution_admitted`]): the build holds no word for its ring.
    /// Raised before the link is wired, so nothing of the session reaches the wire.
    SnResolution(
        wz_session_core::policy_binding::OutsideDomain<wz_session_core::policy::SnResolution>,
    ),
    /// The runtime had no room for the session's action bundle
    /// ([`wz_session_core::link::HeapRefused`]): the open is refused before its handshake, so
    /// nothing of the session reaches the wire.
    HeapRefused,
    /// An end of the link has a locator longer than the readers of a session's links hold
    /// (`MAX_LOCATOR_LEN`): the open is refused before its handshake, so nothing of the session
    /// reaches the wire.
    LocatorTooLong(wz_session_core::link::LocatorTooLong),
    /// The session's `datagram-fragment-pacing` policy is on and its limits leave the burst or
    /// the gap unstated, the refusal naming that limit
    /// ([`wz_session_core::fragment_pacing::admit`]): the open is refused before its handshake,
    /// so nothing of the session reaches the wire.
    FragmentPacing(wz_session_core::fragment_pacing::PacingUnstated),
}

impl From<crate::session_glue::SessionNotMade> for OpenError {
    fn from(refused: crate::session_glue::SessionNotMade) -> Self {
        use crate::session_glue::SessionNotMade;
        match refused {
            SessionNotMade::HeapRefused => Self::HeapRefused,
            SessionNotMade::LocatorTooLong(refused) => Self::LocatorTooLong(refused),
            SessionNotMade::FragmentPacing(refused) => Self::FragmentPacing(refused),
        }
    }
}

/// Build the session action layer + SCE engine for an open path, ready for
/// role activation. Shared by [`connect_and_open_session`] (Initiator) and
/// [`accept_and_open_session`] (Accepting): both wire the same
/// [`SessionLinkActions`] + engine-free
/// [`SessionFsmUnicastPolicy`](crate::session_fsm_unicast::SessionFsmUnicastPolicy) and
/// differ only in the role-start event they dispatch afterwards.
///
/// R311il — the engine is the compiled
/// `SessionFsmUnicastMachine<SessionActionsBinding>` built by
/// [`new_session_engine`]; no `LuaEngine` / `IScriptEngine` is involved
/// (the 18 actions are native trait methods on the binding).
#[cfg(feature = "session-unicast-accept")]
fn wire_session_engine(
    outbound: Arc<dyn BoxedLinkDriver + Send + Sync>,
    params: SessionInitParams,
    made_in: MadeIn,
    clock: TokioTime,
) -> Result<
    (
        Arc<SessionLinkActions>,
        SessionFsmUnicastMachine<SessionActionsBinding>,
    ),
    OpenError,
> {
    let actions = new_session_actions_made_in(outbound, params, clock, made_in)?;
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    Ok((actions, engine))
}

/// Drive an already-activated session FSM to Established, bounded by the
/// host handshake deadline-sweep (R311fa / R311il). The role-agnostic open
/// loop shared by both open paths: the caller wires the link + engine and
/// dispatches the role-start event, then this races the cancel-safe inbound
/// poll against a `tick_interval_ms` cadence; on each tick the
/// [`HandshakeDeadlineTracker`] raises the elapsed timeout event — the
/// Initiator's one handshake bound (10s unless stated, raised as
/// `init_ack.timeout` / `open_ack.timeout`) / `link.open_timeout` (5s), and
/// the Accepting side's `accepting.inactivity_timeout` (1s, R311fb). A frame that arrives
/// first resolves the handshake without waiting for the next tick; the losing
/// `select!` branch is cancelled, safe because `poll_and_dispatch_one`'s only
/// await is `poll_event`, whose partial-read state lives in the driver's
/// `ReadState`.
///
/// Terminal mapping is role-agnostic. A pre-Established terminal reached via a
/// timeout transition that ran `set_close_reason_generic` (the Initiator's
/// Closing path) surfaces as [`OpenError::HandshakeTimeout`]; every other
/// pre-Established terminal surfaces as [`OpenError::Terminal`] — a peer
/// Close, a link loss to Closed, and the Accepting side's
/// `accepting.inactivity_timeout` -> Closed (which runs no close-reason action
/// per §2.7 anti-amplification). So a timed-out accept is reported as
/// `Terminal`, intentionally indistinguishable from a peer close: the silent
/// drop spends no Close frame on a possibly-spoofed peer.
///
/// The accept entry points that state no deadlines of their own drive through
/// here; an initiator states its open bound and drives through
/// `drive_open_loop_within`, so this is compiled with the accepting role only.
#[cfg(feature = "session-unicast-accept")]
pub(crate) async fn drive_open_loop(
    inbound: InboundLink,
    actions: Arc<SessionLinkActions>,
    engine: SessionFsmUnicastMachine<SessionActionsBinding>,
    writer_handle: WriterHandle,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    drive_open_loop_within(
        inbound,
        actions,
        engine,
        writer_handle,
        clock,
        max_iters,
        tick_interval_ms,
        SessionTimeouts::from_build(),
    )
    .await
}

/// `drive_open_loop` with the handshake deadlines the host states, in place of the §2.5
/// baseline: the node's accept bound (`transport/unicast/accept_timeout`), which zenoh keeps at
/// ten seconds and zenoh-pico at one, is the `Accepting` window of `timeouts`, and its open
/// bound (`transport/unicast/open_timeout`) is the `Opening` window.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn drive_open_loop_within(
    mut inbound: InboundLink,
    actions: Arc<SessionLinkActions>,
    mut engine: SessionFsmUnicastMachine<SessionActionsBinding>,
    writer_handle: WriterHandle,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError> {
    // R311il — the engine-free FSM arms no `<send delay>` (NoOpHal), so the
    // host owns every handshake deadline. The deadline VALUES are the §2.5
    // spec baseline unless the host states others (see above); the
    // [`HandshakeDeadlineTracker`] owns the arming-key staleness logic
    // shared with the steady-state loop.
    let mut deadline_tracker = HandshakeDeadlineTracker::new(timeouts);
    let mut iter: usize = 0;
    loop {
        // A4 (R311js) — Established is detected via the `established_at`
        // STATE slot (`is_established`), not the cumulative
        // `record_established_at` trace counter: the counter survives a
        // `reset_for_reopen`, so a reconnect re-run of this loop over the
        // surviving actions bundle would false-positive on the FIRST
        // connection's count and skip the re-handshake. Equivalent on a
        // fresh bundle (the same `Established.onentry` action populates
        // both).
        if actions.is_established() {
            // The drive loop emits KEEPALIVE itself and runs callbacks inline,
            // so start the backstop for a loop that a callback has blocked.
            // It starts only if Established's entry started the keepalive
            // worker, and ends when the exit stops it.
            #[cfg(feature = "transport-keepalive")]
            crate::keepalive_pacer::spawn_keepalive_pacer(&actions, clock);
            return Ok(OpenedSession {
                engine,
                actions,
                inbound,
                writer_handle,
                clock,
            });
        }
        if engine.is_in_final_state() {
            // Pre-Established terminal. A handshake-timer transition on the
            // Initiator path ran `set_close_reason_generic`, which staged
            // Generic on this link; a peer Close / link loss / the silent
            // accept inactivity timeout reaches Closed without a close-reason
            // action (nothing staged), so the Initiator timeout is
            // distinguishable while the accept timeout folds into Terminal
            // (silent-drop by design). The staged reason is per transport
            // (`reset_for_reopen` clears it), so a reopen never reads the
            // reason of the transport it replaced.
            return Err(if actions.close_reason() == Some(CloseReason::Generic) {
                OpenError::HandshakeTimeout
            } else {
                OpenError::Terminal
            });
        }
        if let Some(limit) = max_iters {
            if iter >= limit {
                return Err(OpenError::IterationLimit);
            }
            iter += 1;
        }
        // R311fa / R311il — the tracker (re-)arms the host handshake
        // deadline for the current state (per-phase keys re-arm on entry;
        // the Opening children share one whole-handshake bound, as do the
        // Accepting children).
        let armed_deadline = deadline_tracker.poll_link(
            engine.get_current_state(),
            clock.now_monotonic_ms(),
            &actions,
        );
        // R311il — race the cancel-safe inbound poll against a `tick_interval_ms`
        // cadence; on each wake, raise the armed handshake timeout event once
        // its spec-sourced window has elapsed (host deadline-sweep — the
        // engine-free FSM arms no `<send delay>`, so there is no SCE
        // scheduler to pump). A frame that arrives first resolves the
        // handshake without waiting for the next tick.
        tokio::select! {
            outcome = poll_and_dispatch_one(&mut inbound, &actions, &mut engine) => {
                match outcome {
                    DriverLoopOutcome::LinkLost(cause) => {
                        return Err(OpenError::LinkLost(cause));
                    }
                    // R311kc — the dispatcher rejected a non-conforming
                    // InitAck (size params exceed our advertisement); the
                    // FSM is already Closing with CloseReason::Invalid.
                    // Surface the typed reason instead of looping to the
                    // generic terminal classification.
                    #[cfg(feature = "codec-init-body")]
                    DriverLoopOutcome::InitAckCapsRejected => {
                        return Err(OpenError::InitAckCapsRejected);
                    }
                    // R311y817 — the ext-chain member of the same rule: the
                    // InitAck's PATCH level exceeded our InitSyn's. Same
                    // shape as the arm above; a distinct typed reason
                    // because a dialler retrying against a peer that speaks
                    // a newer revision needs a different answer than one
                    // that over-claimed a buffer size.
                    #[cfg(feature = "codec-init-body")]
                    DriverLoopOutcome::InitAckPatchRejected => {
                        return Err(OpenError::InitAckPatchRejected);
                    }
                    // Decision D4 — the InitAck came from a node the dial was
                    // not made for; the FSM is already Closing(Invalid).
                    #[cfg(feature = "codec-init-body")]
                    DriverLoopOutcome::InitAckPeerMismatch => {
                        return Err(OpenError::InitAckPeerMismatch);
                    }
                    // The node holds, or prefers, another link to this peer; the peer has been
                    // told (`MaxLinks`) and the handshake stops here, for both roles.
                    DriverLoopOutcome::LinkRefused => {
                        return Err(OpenError::LinkRefused);
                    }
                    // R3b — an auth method (or the multilink key exchange) rejected
                    // the peer; the FSM is already Closing(Generic). Surface the typed
                    // reason (mirrors the InitAckCapsRejected path) for both the
                    // initiator and the acceptor (both drive through this shared loop).
                    #[cfg(feature = "session-extauth")]
                    DriverLoopOutcome::AuthRejected(e) => {
                        return Err(OpenError::AuthRejected(e));
                    }
                    // session-extqos — the QoSLink containment refused the peer;
                    // the FSM is already Closing(Generic). Same shape as the two
                    // arms above, for both roles (they share this loop).
                    #[cfg(all(feature = "session-extqos", feature = "codec-init-body"))]
                    DriverLoopOutcome::QosLinkRejected(e) => {
                        return Err(OpenError::QosLinkRejected(e));
                    }
                    // session-extshm — an Open-phase shared-memory commitment
                    // this node cannot honour, for either role; the FSM is
                    // already Closing(Generic).
                    #[cfg(all(feature = "session-extshm", feature = "codec-open-body"))]
                    DriverLoopOutcome::ShmChallengeRejected => {
                        return Err(OpenError::ShmChallengeRejected);
                    }
                    _ => {}
                }
            }
            _ = clock.sleep(tick_interval_ms) => {
                if let Some((deadline_ms, event)) = armed_deadline {
                    if clock.now_monotonic_ms() >= deadline_ms {
                        wz_session_core::drive::step_session(&mut engine, event);
                    }
                }
            }
        }
    }
}

/// Dial `locator`, wire the connection into the link pipeline ([`DialedLink`]
/// -> [`wire_dialed_link_with_rx`]: a stream splits into read/write halves, a
/// datagram socket is shared), wire the unicast session FSM in the Initiator
/// role, and drive the inbound handshake (peer InitAck -> OpenSyn -> peer
/// OpenAck) until the FSM records Established.
///
/// The handshake messages are transport-uniform — the only difference is
/// framing: TCP length-prefixes each through `StreamEnvelope`, UDP sends
/// one message per datagram (boundary == frame), and both decode through the
/// same `handle_inbound` path.
///
/// Wall-clock bounded by `cfg`'s `transport/unicast/open_timeout`, the dial
/// and the handshake on one clock as upstream bounds one open
/// ([`open_within`]): a peer that never answers ends the open at that bound
/// with [`OpenError::OpenTimeout`]. The handshake inside is held to the same
/// bound ([`DialConfig::handshake_timeouts`]) by the host deadline-sweep
/// (R311fa / R311il), which raises the FSM's timeout event once the
/// [`HandshakeDeadlineTracker`] reports it elapsed; armed after the dial, it
/// never ends the open first. `tick_interval_ms` only sets how finely the
/// host samples the clock (see [`DEFAULT_OPEN_TICK_MS`]). `poll_and_dispatch_one`
/// is cancel-safe (partial reads live in `TcpReadDriver`'s `ReadState`), so
/// the tick branch can cancel an in-flight read without losing wire bytes.
///
/// The Initiator activation is `OutboundStart` (-> LinkOpening; the
/// `link_driver_open` action is a no-op since the stream is already
/// connected) + `LinkOpened` (-> SentInitSyn, which fires `send_init_syn` —
/// the first wire byte, enqueued on the outbound channel). This is the same
/// sequence wz-ap-demo's `activate_role` dispatches for the Initiator role.
///
/// Established is detected via the `record_established_at` action counter,
/// which fires on the Established onentry regardless of sub-state — so this
/// helper does not depend on the generated FSM state-enum shape.
///
/// `max_iters` bounds the inbound poll loop for test determinism;
/// production passes `None` and relies on the open's bound above.
/// `tick_interval_ms` is the SCE-scheduler pump cadence
/// ([`DEFAULT_OPEN_TICK_MS`] for production).
pub async fn connect_and_open_session(
    locator: AnyLocator,
    params: SessionInitParams,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    connect_within(locator, cfg, clock, move |dialed, timeouts| {
        initiate_installing(
            dialed,
            params,
            MadeIn::default(),
            |_actions| {},
            clock,
            max_iters,
            tick_interval_ms,
            timeouts,
        )
    })
    .await
}

/// One open of `locator` as upstream makes it: the dial and `open`, the handshake over the link
/// the dial made, on the one clock of `cfg.open_timeout` ([`open_within_on`], on the session's
/// `clock`), with `open` handed the handshake deadlines that hold it to the same bound.
async fn connect_within<O, Fut>(
    locator: AnyLocator,
    cfg: &DialConfig,
    clock: TokioTime,
    open: O,
) -> Result<OpenedSession, OpenError>
where
    O: FnOnce(DialedLink, SessionTimeouts) -> Fut,
    Fut: core::future::Future<Output = Result<OpenedSession, OpenError>>,
{
    open_within_on(&clock, cfg.open_timeout, async move {
        let dialed = dial_locator(locator, cfg).await.map_err(OpenError::Dial)?;
        open(dialed, cfg.handshake_timeouts()).await
    })
    .await
}

/// R3b — [`connect_and_open_session`] with a Z_EXT_AUTH dispatch installed: it
/// dials the locator then opens with auth, the additive auth-on sibling of the
/// bare connect. Used by the wz<->zenohd usrpwd interop e2e: wz dials a
/// usrpwd-guarded zenohd as a client and authenticates with a
/// `UsrPwdMethod::initiator` dispatch.
#[cfg(feature = "session-extauth")]
pub async fn connect_and_open_session_with_auth(
    locator: AnyLocator,
    params: SessionInitParams,
    auth: AuthDispatch,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    connect_within(locator, cfg, clock, move |dialed, timeouts| {
        initiate_installing(
            dialed,
            params,
            MadeIn::default(),
            move |actions| actions.install_auth_dispatch(auth),
            clock,
            max_iters,
            tick_interval_ms,
            timeouts,
        )
    })
    .await
}

/// transport-lowlatency — [`connect_and_open_session`] that OFFERS the
/// lowlatency capability: dials the locator then opens with the lean-transport
/// offer staged on the session actions before the handshake drives. The InitSyn
/// carries the Z_EXT_LOWLATENCY unit ext, and if the peer reflects it the
/// established session uses the lean no-Frame data path. The additive
/// lowlatency-on sibling of the bare connect (signature-stable: existing callers
/// keep the bare open).
#[cfg(feature = "transport-lowlatency")]
pub async fn connect_and_open_session_with_lowlatency(
    locator: AnyLocator,
    params: SessionInitParams,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    connect_and_open_session_with_offer(
        locator,
        params,
        SessionOffer::universal().with_mode(TransportMode::LowLatency),
        cfg,
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// R311y435 — the COMPOSING connect: dial the locator, then open with the whole
/// negotiated capability set. The deploy-facing seam; the
/// `connect_and_open_session_with_*` wrappers are each this call with one field
/// set.
///
/// This is what makes a composed session reachable from a real deployment rather
/// than only from a hand-built wz<->wz fixture, which is the gap R311y434 named
/// as its largest deliberate omission: it proved the composed lowlatency +
/// compression wire byte-for-byte between two wz peers, and it proved the lean
/// wire interoperates with zenohd (R311y372), but nothing dialled a zenohd with
/// BOTH offers staged, so the composition of those two proofs was an argument.
#[allow(clippy::too_many_arguments)]
pub async fn connect_and_open_session_with_offer(
    locator: AnyLocator,
    params: SessionInitParams,
    offer: SessionOffer,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    let offer = offer_for_endpoint(offer, &locator)?;
    connect_within(locator, cfg, clock, move |dialed, timeouts| {
        initiator_open_offering(
            dialed,
            params,
            offer,
            MadeIn::default(),
            |_actions| Ok(()),
            clock,
            max_iters,
            tick_interval_ms,
            timeouts,
        )
    })
    .await
}

/// R2944 — the offer a dial of `locator` makes: `offer`, with the link's QoS
/// metadata taken from the ENDPOINT that names the link, as upstream takes it
/// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs`
/// @ `let metadata = endpoint.metadata();`). Every dial seam routes its offer
/// through here, so a link's band and class have one source.
///
/// Read only under a QoS offer, which is upstream's `is_qos` arm: on any other
/// mode the keys are not looked at, so a value that would not parse does not
/// refuse a session that never reads it. Under a QoS offer an unreadable value
/// refuses the open before the link is dialled, as upstream's `?` refuses the
/// establishment before a byte is sent.
///
/// An endpoint that declares nothing gives a link that declares nothing: the
/// offer's `qos_link` is REPLACED, never merged, because the endpoint is the
/// whole of what upstream reads.
pub fn offer_for_endpoint(
    offer: SessionOffer,
    #[allow(unused_variables)] locator: &AnyLocator,
) -> Result<SessionOffer, OpenError> {
    #[cfg(feature = "session-extqos")]
    {
        let mut offer = offer;
        offer.qos_link = if offer.mode == TransportMode::Qos {
            locator
                .qos_metadata()
                .map(wz_session_core::extqos::qos_link_from_endpoint)
                .transpose()
                .map_err(OpenError::QosLinkRejected)?
        } else {
            None
        };
        Ok(offer)
    }
    #[cfg(not(feature = "session-extqos"))]
    {
        Ok(offer)
    }
}

/// R2944 — [`offer_for_endpoint`] for a connect STRING, planned the way the
/// dial plans it, for a caller that dials by string. A string that does not
/// plan returns the offer unchanged: it is never dialled, and the dial is what
/// reports why.
pub fn offer_for_connect(offer: SessionOffer, connect: &str) -> Result<SessionOffer, OpenError> {
    match plan_endpoint(connect) {
        Ok(locator) => offer_for_endpoint(offer, &locator),
        Err(_) => Ok(offer),
    }
}

/// transport-qos (R311y216) — [`connect_and_open_session`] that OFFERS the QoS
/// transport: dials the locator then opens with the QoS offer staged on the
/// session actions before the handshake drives. The InitSyn carries the `ext_qos`
/// unit ext (id 0x1); if the peer reflects it the established session negotiates
/// `is_qos` on and prioritized traffic rides per-priority conduits. Signature-
/// stable additive sibling of the bare connect (the
/// [`connect_and_open_session_with_lowlatency`] twin; qos and lowlatency are
/// runtime-exclusive, so a caller picks one).
#[cfg(feature = "transport-qos")]
pub async fn connect_and_open_session_with_qos(
    locator: AnyLocator,
    params: SessionInitParams,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    connect_and_open_session_with_offer(
        locator,
        params,
        SessionOffer::universal().with_mode(TransportMode::Qos),
        cfg,
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// session-extcompression — [`connect_and_open_session`] that OFFERS compression:
/// dials the locator then opens with the lz4-compression offer staged on the
/// session actions before the handshake drives. The InitSyn carries the
/// Z_EXT_COMPRESSION unit ext, and if the peer reflects it every post-establishment
/// batch is lz4-wrapped. Signature-stable additive sibling of the bare connect.
#[cfg(feature = "session-extcompression")]
pub async fn connect_and_open_session_with_compression(
    locator: AnyLocator,
    params: SessionInitParams,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    connect_and_open_session_with_offer(
        locator,
        params,
        SessionOffer::universal().with_compression(true),
        cfg,
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// session-extshm (R311y507) — create this session's POSIX AUTH SEGMENT and
/// install it, when the offer asks for SHM.
///
/// zenoh builds ONE `AuthUnicast` per transport MANAGER (`manager.rs:295`,
/// under `is_shm`); wz builds one per SESSION, which is a superset in the same
/// direction the per-session `set_qos_offer` already is — one SHM session and
/// one non-SHM session can coexist under one node, and each carries its own
/// challenge. The segment is unlinked when the session's actions drop.
///
/// A failure to create it is a hard error, NOT a silent downgrade: the caller
/// asked for shared memory, and a session that quietly negotiated it away would
/// look identical to one that got it.
fn install_shm_authenticator(
    #[allow(unused_variables)] actions: &SessionLinkActions,
    #[allow(unused_variables)] offer: &SessionOffer,
) -> Result<(), OpenError> {
    #[cfg(feature = "session-extshm")]
    if offer.shm {
        // R3065 -- the segment lists the protocols the session's READER can resolve, which the
        // offer carries, so a session opened over a client storage is sent descriptors of its
        // clients' protocols and a session that never asked is sent POSIX alone, as before.
        let auth = wz_shm_host::shm_auth_segment::PosixShmAuthenticator::with_protocols(
            offer.shm_protocols.as_slice(),
        )
        .map_err(OpenError::ShmAuthSegment)?;
        actions.install_shm_auth(Box::new(auth));
    }
    Ok(())
}

/// session-extshm — [`connect_and_open_session`] that OFFERS SHM: dials the
/// locator then opens with the SHM capability offer staged. The InitSyn carries
/// the 0x2 SHM establishment unit ext; if the peer reflects it, an SHM-backed
/// `publish_shm` sends descriptors instead of bytes. Signature-stable additive
/// sibling.
#[cfg(feature = "session-extshm")]
pub async fn connect_and_open_session_with_shm(
    locator: AnyLocator,
    params: SessionInitParams,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    connect_and_open_session_with_offer(
        locator,
        params,
        SessionOffer::universal().with_shm(true),
        cfg,
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// §5.21 routing-namespace — [`connect_and_open_session`] of a session made in
/// `namespace`: dials the locator then opens a session that keeps it for its life. Every
/// application keyexpr on the resulting session is relative to `namespace`
/// (the public deploy seam for a namespaced peer, the
/// `connect_and_open_session_with_compression` sibling).
#[cfg(feature = "routing-namespace")]
pub async fn connect_and_open_session_with_namespace(
    locator: AnyLocator,
    params: SessionInitParams,
    namespace: Namespace,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    connect_within(locator, cfg, clock, move |dialed, timeouts| {
        initiate_installing(
            dialed,
            params,
            MadeIn::new(Some(namespace)),
            |_actions| {},
            clock,
            max_iters,
            tick_interval_ms,
            timeouts,
        )
    })
    .await
}

/// Bring up a session in the Initiator role from an already-connected
/// transport — the dialed-link half of [`connect_and_open_session`], split out
/// so a caller that already holds a connected stream (e.g. wz-ap-demo's
/// `establish_link`, which dials its own `TcpStream`) opens without re-dialing.
/// Symmetric to [`accept_and_open_session`]: both take a [`DialedLink`] and
/// differ only in the role-start activation; [`connect_and_open_session`] is
/// the `dial_locator` + this convenience wrapper for callers that start from a
/// locator string (scouting / static).
///
/// Activates the FSM in the Initiator role (`outbound.start` -> LinkOpening;
/// the `link_driver_open` action is a no-op since the transport is already
/// connected, then `link.opened` -> SentInitSyn fires `send_init_syn`, the
/// first wire byte) and drives the inbound handshake (peer InitAck -> OpenSyn
/// -> peer OpenAck) to Established. Wall-clock bounded by the FSM's handshake
/// bound (see `drive_open_loop`), upstream's ten seconds: a caller that holds
/// the bound its node states dials through [`connect_and_open_session`], or
/// passes that bound to [`initiate_and_open_session_with_staging`].
pub async fn initiate_and_open_session(
    connected: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    initiate_installing(
        connected,
        params,
        MadeIn::default(),
        |_actions| {},
        clock,
        max_iters,
        tick_interval_ms,
        SessionTimeouts::from_build(),
    )
    .await
}

/// The Initiator open over an already-connected link with `install` run on the fresh actions
/// before any wire byte, held to `timeouts`: the one body of the bare, auth-on and namespaced
/// opens, so a dial that holds its node's open bound and one that does not differ in nothing
/// else.
#[allow(clippy::too_many_arguments)]
async fn initiate_installing<I>(
    connected: DialedLink,
    params: SessionInitParams,
    made_in: MadeIn,
    install: I,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError>
where
    I: FnOnce(&Arc<SessionLinkActions>),
{
    // A width the build's `sn-resolution` domain leaves out has no word to run its ring in: the
    // opener is told before the link is wired.
    wz_session_core::sn::sn_resolution_admitted(params.seq_num_res)
        .map_err(OpenError::SnResolution)?;
    let (inbound, outbound, writer_handle) =
        wire_dialed_link_with_rx(connected, params.link_rx, &params.policy, &params.limits);
    let actions = new_session_actions_made_in(outbound, params, clock, made_in)?;
    install(&actions);
    initiator_open(
        inbound,
        actions,
        writer_handle,
        clock,
        max_iters,
        tick_interval_ms,
        timeouts,
    )
    .await
}

/// R3b — [`initiate_and_open_session`] with a Z_EXT_AUTH dispatch installed on
/// the session actions before the handshake drives, so the four establishment
/// messages carry the negotiated auth sub-exts (a usrpwd initiator's offer +
/// HMAC). The additive auth-on sibling of the bare open: the many existing
/// callers keep the unauthenticated signature, while an auth deploy (or the
/// wz<->zenohd usrpwd interop e2e) calls this. Initiator side only — the
/// responder challenge nonce arrives on the peer InitAck, so there is no nonce
/// draw here (the responder's session draws its own at InitAck, per method).
#[cfg(feature = "session-extauth")]
pub async fn initiate_and_open_session_with_auth(
    connected: DialedLink,
    params: SessionInitParams,
    auth: AuthDispatch,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    initiate_installing(
        connected,
        params,
        MadeIn::default(),
        move |actions| actions.install_auth_dispatch(auth),
        clock,
        max_iters,
        tick_interval_ms,
        SessionTimeouts::from_build(),
    )
    .await
}

/// R311y205 (transport-multilink) — [`initiate_and_open_session`] negotiating the
/// 0x4 Z_EXT_MULTILINK aggregation ext (the deploy set `max_links > 1`): installs
/// the OPEN-side ephemeral-pubkey dispatch (so the InitSyn / OpenSyn carry the 0x4
/// ext and the initiator captures the responder's ephemeral pubkey) and stages
/// this physical link's priority band before the handshake drives. The additive
/// multilink-on sibling of the bare open. Initiator side; the acceptor mirrors via
/// [`accept_and_open_session_with_multilink`].
///
/// R2096 (open-debt item 516) — takes the whole [`SessionOffer`], where it used
/// to take a bare `qos: bool`. Two facts had become one: `qos` and `offer.mode`
/// would both have answered "does this session offer the QoS transport", and a
/// pair of parameters that can disagree is exactly the shape [`SessionOffer`]
/// exists to remove (its own doc: the both-on configuration must be
/// unrepresentable, not merely rejected). The OFFER is the SSOT — every caller
/// moved to it — so a node's `lowlatency` / `compression` / `shm` now reach the
/// aggregating dial as well as the single-link one. Before this the same flag
/// reached the wire on `--max-links 1` and nothing at all on `--max-links 2`.
///
/// `band` stays a separate parameter because it is per PHYSICAL LINK where the
/// offer is per session. It is applied only under a QoS offer, which is read
/// off the offer rather than told twice. With `session-extqos` it is this
/// link's declared band, advertised and negotiated like any `prio=` metadata;
/// without it there is no wire field for it, and it stays a local
/// `select_link` routing decision (R2941, `stage_link_priority_band` — a code
/// span, not a link: the helper is private and this doc is public).
#[cfg(feature = "transport-multilink")]
#[allow(clippy::too_many_arguments)]
pub async fn initiate_and_open_session_with_multilink(
    connected: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    band: (Priority, Priority),
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    initiate_multilink_with_staging(
        connected,
        params,
        offer,
        MadeIn::default(),
        band,
        |_actions| Ok(()),
        clock,
        max_iters,
        tick_interval_ms,
        SessionTimeouts::from_build(),
    )
    .await
}

/// Item 751 — [`initiate_and_open_session_with_multilink`] with the caller's
/// own staging run after the link's: the mesh loop installs its node's south
/// partition on every link it dials this way, as it does on a single-link dial
/// through [`initiate_and_open_session_with_staging`], and holds the handshake
/// to its node's open bound through `timeouts` as that dial does.
#[cfg(feature = "transport-multilink")]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn initiate_multilink_with_staging<S>(
    connected: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    made_in: MadeIn,
    band: (Priority, Priority),
    stage: S,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError>
where
    S: FnOnce(&Arc<SessionLinkActions>) -> Result<(), OpenError>,
{
    initiator_open_offering(
        connected,
        params,
        offer,
        made_in,
        |actions| {
            actions.install_multilink_dispatch(crate::multilink::open_multilink_dispatch());
            stage_link_priority_band(actions, &offer, band, LinkEnd::Dialled);
            stage(actions)
        },
        clock,
        max_iters,
        tick_interval_ms,
        timeouts,
    )
    .await
}

/// R311y219 (transport-multilink) — pin an aggregated link to its
/// deploy-assigned QoS-priority band so `select_link` routes each priority
/// conduit to one link (the priority tier of zenoh's per-channel select).
///
/// Applied ONLY under a negotiated QoS offer, which R2096 reads off the
/// [`SessionOffer`] rather than off a second boolean saying the same thing. The
/// band type + setter are `all(multilink,qos)`-gated, so the whole body elides
/// without `transport-qos` and `band` is consumed as a no-op (signature-stable).
///
/// One function for both directions because the two used to be one copied
/// block, and the copy is how item 516's defect spread: whatever the dial path
/// staged, the accept path had to be edited separately to match.
///
/// R2941 (session-extqos) — with the `QoSLink` ext built, the band is ONE
/// field, as upstream's endpoint `prio=` metadata is: it is staged as this
/// link's QoS metadata OFFER, so it reaches the wire, and the egress band
/// [`SessionLinkActions::set_link_priority_range`] holds is what the
/// negotiation settles, written by the merge and by nothing else. Before this
/// the deploy band went straight into the egress slot and was never advertised,
/// so a multilink node negotiated one band and routed on another.
///
/// The two ends differ, and on purpose. The DIALLED end declares the band: an
/// operator's configured band wins (it is this node's endpoint metadata), and
/// the per-face split stands in for per-endpoint metadata only where the
/// operator declared none. The ACCEPTED end declares only what the operator
/// configured, which `apply_offer` has already staged, because upstream seeds
/// the acceptor from the accepted link's own endpoint
/// (`io/zenoh-transport/src/unicast/establishment/accept.rs`
/// @ `let endpoint = link.get_src().to_endpoint();`) and the TCP link builds
/// that with empty metadata
/// (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs`
/// @ `src_locator: Locator::new(TCP_LOCATOR_PREFIX, src_addr.to_string(), "")`):
/// the acceptor adopts the dialler's band. Declaring the acceptor's own
/// per-face split would make the containment refuse every pairing whose two
/// face ids differ in parity, since each end numbers its faces on its own.
///
/// Without `session-extqos` there is no wire field to carry a band, so the
/// split stays what it was there: a local routing decision on each end.
#[cfg(feature = "transport-multilink")]
fn stage_link_priority_band(
    #[allow(unused_variables)] actions: &Arc<SessionLinkActions>,
    #[allow(unused_variables)] offer: &SessionOffer,
    #[allow(unused_variables)] band: (Priority, Priority),
    #[allow(unused_variables)] end: LinkEnd,
) {
    #[cfg(feature = "transport-qos")]
    if offer.mode == TransportMode::Qos {
        let split = wz_session_core::session_actions::LinkPriorityRange::new(band.0, band.1);
        #[cfg(feature = "session-extqos")]
        if end == LinkEnd::Dialled {
            let configured = offer.qos_link.unwrap_or_default();
            actions.set_qos_link_metadata(wz_session_core::extqos::QosLinkState {
                priorities: configured.priorities.or(Some(split)),
                ..configured
            });
        }
        #[cfg(not(feature = "session-extqos"))]
        actions.set_link_priority_range(Some(split));
    }
}

/// Which end of a physical link a multilink entrypoint is staging: the end
/// that dialled it declares the link's band, the end that accepted it adopts
/// it. See [`stage_link_priority_band`].
#[cfg(feature = "transport-multilink")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LinkEnd {
    Dialled,
    // Staged only by the accepting entrypoint, which a build that dials alone has none of.
    #[cfg(feature = "session-unicast-accept")]
    Accepted,
}

/// transport-lowlatency — [`initiate_and_open_session`] with the lowlatency
/// capability offered on the session actions before the handshake drives, so the
/// InitSyn carries the Z_EXT_LOWLATENCY unit ext. The initiator side; the
/// acceptor reflects via [`accept_and_open_session_with_lowlatency`]. The
/// additive lowlatency-on sibling of the bare open.
#[cfg(feature = "transport-lowlatency")]
pub async fn initiate_and_open_session_with_lowlatency(
    connected: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    initiate_and_open_session_with_offer(
        connected,
        params,
        SessionOffer::universal().with_mode(TransportMode::LowLatency),
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// R311y435 — the COMPOSING initiator open: one entrypoint taking the whole
/// negotiated capability set, replacing the one-wrapper-per-capability shape
/// that made every combination unreachable.
///
/// The wrappers above are not deprecated — they stay as the named one-capability
/// spellings, and each is now literally a `SessionOffer` with one field set, so
/// the two surfaces cannot drift. What they could never do is compose: with one
/// `initiate_and_open_session_with_*` per capability, offering lowlatency AND
/// compression on one session needed a `_with_lowlatency_compression` wrapper,
/// and four capabilities would have needed sixteen. R311y434 hit exactly that
/// wall — it could prove the composed wire wz<->wz but could not dial a real
/// zenohd with both offers staged, so its cross-impl claim stayed an argument
/// rather than a measurement. This is the entrypoint that closes it.
///
/// The exclusive qos/lowlatency pair cannot be mis-staged here because
/// [`SessionOffer`] carries ONE
/// [`TransportMode`]; see that
/// type for why wz encodes upstream's `manager.rs:264` runtime bail as a
/// compile-time impossibility instead.
///
/// The link is wired with the 4-byte u32 lowlatency prefix ONLY for
/// [`TransportMode::LowLatency`],
/// and even then the flag flips at Established, so the handshake goes out u16 in
/// every mode — zenoh likewise reconfigures the link only after `recv_open_ack`
/// (`io/zenoh-transport/src/unicast/establishment/open.rs:706`).
pub async fn initiate_and_open_session_with_offer(
    connected: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    initiate_and_open_session_with_staging(
        connected,
        params,
        offer,
        MadeIn::default(),
        |_actions| Ok(()),
        clock,
        max_iters,
        tick_interval_ms,
        SessionTimeouts::from_build(),
    )
    .await
}

/// R2221 (open-debt item 568) — [`initiate_and_open_session_with_offer`] with
/// the staging seam it already has EXPOSED to the caller.
///
/// # Why this is a public entrypoint and not another `_with_x` sibling
///
/// `initiator_open_offering`'s doc already names `stage` "one extension point
/// for staging that is not part of the offer", and item 516 is the record of
/// what growing a SIBLING per capability costs: the aggregating entrypoint was
/// written beside the offering one rather than through it, and three of four
/// capabilities then had no route through it at all. Every state a caller can
/// legitimately install before the first wire byte does not deserve its own
/// `pub async fn` here; it deserves the seam.
///
/// `stage` runs after the offer is applied and BEFORE any wire byte, so what it
/// installs is on the InitSyn. It returns [`OpenError`] because staging can
/// fail — the accept-side twin draws OS entropy — and because a caller whose
/// staging failed must not proceed to a handshake that would advertise
/// something else.
///
/// # What a caller may reach through it, said plainly
///
/// [`wz_session_core::session_actions::SessionLinkActions`]' own public surface,
/// which is where the negotiable state lives: `set_ext_chain` (the InitSyn ext
/// chain, e.g. announcing a protocol patch level other than
/// [`wz_session_core::extpatch::CURRENT_PATCH`]), `install_auth_dispatch`,
/// `set_max_reassembly_bytes`. Nothing here widens that surface; it makes the
/// EXISTING surface reachable at the one instant when installing on it still
/// changes the wire.
///
/// `made_in` is the namespace the session is made in and keeps for its life, which no
/// staging installs after: `MadeIn::default()` makes it in none.
///
/// `timeouts` are the handshake deadlines of this open, as on the accept-side
/// twin `accept_and_open_session_with_staging`: a caller that holds its
/// node's `transport/unicast/open_timeout` passes
/// [`DialConfig::handshake_timeouts`], so the handshake is held to that bound
/// and to no shorter one; [`SessionTimeouts::from_build`] is upstream's ten
/// seconds.
#[allow(clippy::too_many_arguments)]
pub async fn initiate_and_open_session_with_staging<S>(
    connected: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    made_in: MadeIn,
    stage: S,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError>
where
    S: FnOnce(&Arc<SessionLinkActions>) -> Result<(), OpenError>,
{
    initiator_open_offering(
        connected,
        params,
        offer,
        made_in,
        stage,
        clock,
        max_iters,
        tick_interval_ms,
        timeouts,
    )
    .await
}

/// R2096 (open-debt item 516) — the initiator open that HONOURS a
/// [`SessionOffer`], with one extension point for staging that is not part of
/// the offer.
///
/// Both capability-aware initiator entrypoints run through here:
/// [`initiate_and_open_session_with_offer`] stages nothing extra, and
/// [`initiate_and_open_session_with_multilink`] stages the 0x4 dispatch and the
/// link's QoS-priority band. That split is the [`SessionOffer`] doc's own line
/// drawn in code — the offer is the SSOT for "which capability exts does the
/// InitSyn carry", and multilink / the per-link band are deliberately NOT in it
/// because they are per physical link, not per session. R2943 — a link's
/// reliability class is no longer staged at all: it is the link's intrinsic
/// class unless a negotiation declares one.
///
/// It exists because item 516 was the cost of NOT having it. The aggregating
/// entrypoint was written as a sibling rather than a caller, so it carried its
/// own `qos: bool` and re-derived a fraction of what `apply_offer` does; three
/// of the four capabilities then had no route through it at all, and the same
/// flag reached the wire on `--max-links 1` and nothing on `--max-links 2`. A
/// capability added to [`SessionOffer`] later now reaches both paths by
/// construction, which is the property the duplicate could not have.
///
/// `stage` runs after `apply_offer` and BEFORE the handshake drives, so
/// everything it installs is on the wire from the InitSyn onward. It returns
/// [`OpenError`] because the accept-side twin's staging draws OS entropy, which
/// can fail. `timeouts` are the handshake deadlines of this open.
/// `params` with the region `offer` names: the region is part of what a session is opened with
/// (`SessionInitParams::region`), so it reaches the session where the session is made rather than
/// through `apply_offer`. An offer that names none leaves the parameters' own.
fn with_offered_region(mut params: SessionInitParams, offer: &SessionOffer) -> SessionInitParams {
    if let Some(name) = offer.region.and_then(|region| region.name()) {
        params.region = Some(name);
    }
    params
}

#[allow(clippy::too_many_arguments)]
async fn initiator_open_offering<S>(
    connected: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    made_in: MadeIn,
    stage: S,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError>
where
    S: FnOnce(&Arc<SessionLinkActions>) -> Result<(), OpenError>,
{
    // A width the build's `sn-resolution` domain leaves out has no word to run its ring in: the
    // opener is told before the link is wired.
    wz_session_core::sn::sn_resolution_admitted(params.seq_num_res)
        .map_err(OpenError::SnResolution)?;
    // R311y435 — the lean wiring is chosen at RUNTIME from the offer, but ONLY in
    // a build that has the lean transport at all. Without `transport-lowlatency`,
    // `apply_offer` rejects `TransportMode::LowLatency` below, so the branch is
    // unreachable — and compiling it anyway drags
    // `wire_dialed_link_with_lowlatency` into builds that can never take it. That
    // is not hypothetical: this entrypoint is unconditional where the
    // `*_with_lowlatency` wrapper it replaced was `#[cfg(transport-lowlatency)]`,
    // and Layer F measured the loss — the codec-close footprint delta fell from
    // 1944 to 600 bytes on `preset-ap-client`, which carries no lowlatency
    // feature. The cfg split restores the elision the wrapper's gate used to give
    // for free.
    #[cfg(feature = "transport-lowlatency")]
    let lowlatency_wire = Arc::new(AtomicBool::new(false));
    #[cfg(feature = "transport-lowlatency")]
    let (inbound, outbound, writer_handle) = if offer.mode == TransportMode::LowLatency {
        wire_dialed_link_with_lowlatency(
            connected,
            lowlatency_wire.clone(),
            params.link_rx,
            &params.policy,
            &params.limits,
        )
    } else {
        wire_dialed_link_with_rx(connected, params.link_rx, &params.policy, &params.limits)
    };
    #[cfg(not(feature = "transport-lowlatency"))]
    let (inbound, outbound, writer_handle) =
        wire_dialed_link_with_rx(connected, params.link_rx, &params.policy, &params.limits);
    let actions = new_session_actions_made_in(
        outbound,
        with_offered_region(params, &offer),
        clock,
        made_in,
    )?;
    // Staged BEFORE the handshake drives, and BEFORE any wire byte: an offer
    // this build cannot honour fails here rather than opening a session whose
    // wire form silently differs from the configuration.
    actions
        .apply_offer(&offer)
        .map_err(OpenError::UnsupportedCapability)?;
    install_shm_authenticator(&actions, &offer)?;
    stage(&actions)?;
    let opened = initiator_open(
        inbound,
        actions,
        writer_handle,
        clock,
        max_iters,
        tick_interval_ms,
        timeouts,
    )
    .await?;
    // At Established: if the peer mirrored the ext (`is_lowlatency()`), switch the
    // link wire to the 4-byte u32 lowlatency prefix for all post-Established
    // (data / keepalive) frames. The handshake above already went out u16.
    #[cfg(feature = "transport-lowlatency")]
    if opened.actions.is_lowlatency() {
        lowlatency_wire.store(true, std::sync::atomic::Ordering::Release);
    }
    Ok(opened)
}

/// transport-qos (R311y216) — [`initiate_and_open_session`] with the QoS
/// transport capability offered on the session actions before the handshake
/// drives, so the InitSyn carries the `ext_qos` unit ext (id 0x1). The initiator
/// side; the acceptor reflects via [`accept_and_open_session_with_qos`]. When the
/// peer also offers, the established session negotiates `is_qos` on (the symmetric
/// `&=` AND) and a non-DEFAULT priority rides its own per-priority SN conduit; a
/// DEFAULT / non-negotiated session stays byte-identical to a pre-QoS session. The
/// additive qos-on sibling of the bare open.
#[cfg(feature = "transport-qos")]
pub async fn initiate_and_open_session_with_qos(
    connected: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    initiate_and_open_session_with_offer(
        connected,
        params,
        SessionOffer::universal().with_mode(TransportMode::Qos),
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// session-extcompression — [`initiate_and_open_session`] with the compression
/// capability offered before the handshake drives (the InitSyn carries the
/// Z_EXT_COMPRESSION unit ext). Initiator side; the acceptor reflects via
/// [`accept_and_open_session_with_compression`].
#[cfg(feature = "session-extcompression")]
pub async fn initiate_and_open_session_with_compression(
    connected: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    initiate_and_open_session_with_offer(
        connected,
        params,
        SessionOffer::universal().with_compression(true),
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// session-extshm — [`initiate_and_open_session`] with the SHM capability offered
/// before the handshake drives (the InitSyn carries the 0x2 SHM establishment
/// ext). Initiator side; the acceptor reflects via
/// `accept_and_open_session_with_shm`.
#[cfg(feature = "session-extshm")]
pub async fn initiate_and_open_session_with_shm(
    connected: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    initiate_and_open_session_with_offer(
        connected,
        params,
        SessionOffer::universal().with_shm(true),
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// §5.21 routing-namespace — [`initiate_and_open_session`] of a session made in the
/// per-participant namespace, which it keeps for its life. Namespace is NOT
/// handshake-negotiated (unlike lowlatency / compression / shm); it is a unilateral
/// LOCAL decorator that acts only on the post-Established data plane, so the session
/// is simply made in it. Initiator side; the acceptor states its own via
/// [`accept_and_open_session_with_namespace`].
#[cfg(feature = "routing-namespace")]
pub async fn initiate_and_open_session_with_namespace(
    connected: DialedLink,
    params: SessionInitParams,
    namespace: Namespace,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    initiate_installing(
        connected,
        params,
        MadeIn::new(Some(namespace)),
        |_actions| {},
        clock,
        max_iters,
        tick_interval_ms,
        SessionTimeouts::from_build(),
    )
    .await
}

/// R311ju — the single home of the Initiator bring-up sequence: build a
/// fresh engine over `actions`, dispatch the role-start activation
/// (`OutboundStart` -> LinkOpening, where `link_driver_open` is a no-op on
/// an already-connected transport; `LinkOpened` -> SentInitSyn, which fires
/// `send_init_syn` — the first wire byte), and drive `drive_open_loop` to
/// Established.
///
/// Extracted from the A4b session review (F1): the activation order is
/// protocol-critical and was repeated verbatim across
/// [`initiate_and_open_session`], `reconnect::open_session_with_reconnect`,
/// and every `reconnect` reopen attempt — three drift-prone copies. All
/// three now route here; the engine is built INSIDE so a reopen attempt
/// over a surviving actions bundle and a first open over a fresh one share
/// the exact same body.
///
/// `timeouts` are the handshake deadlines: a caller that holds its node's
/// open bound passes [`DialConfig::handshake_timeouts`], so the handshake is
/// not ended sooner than that bound.
///
/// Made on the heap and its type erased, as [`dial_locator`] is: every open of a node, a first
/// one or a reconnect's, runs one compiled handshake.
pub(crate) fn initiator_open(
    inbound: InboundLink,
    actions: Arc<SessionLinkActions>,
    writer_handle: WriterHandle,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> std::pin::Pin<Box<dyn core::future::Future<Output = Result<OpenedSession, OpenError>> + Send>>
{
    Box::pin(initiator_open_on(
        inbound,
        actions,
        writer_handle,
        clock,
        max_iters,
        tick_interval_ms,
        timeouts,
    ))
}

/// The body of [`initiator_open`].
async fn initiator_open_on(
    inbound: InboundLink,
    actions: Arc<SessionLinkActions>,
    writer_handle: WriterHandle,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError> {
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    // Initiator activation -> SentInitSyn (send_init_syn enqueues InitSyn).
    wz_session_core::drive::step_session(&mut engine, E::OutboundStart);
    wz_session_core::drive::step_session(&mut engine, E::LinkOpened);
    drive_open_loop_within(
        inbound,
        actions,
        engine,
        writer_handle,
        clock,
        max_iters,
        tick_interval_ms,
        timeouts,
    )
    .await
}

/// Bring up a session in the Accepting role from an already-accepted transport
/// — the listener half, symmetric to [`connect_and_open_session`]'s dial half.
///
/// The caller owns the listener and hands the accepted connection in as a
/// [`DialedLink`] (`DialedLink::Tcp(stream)` from a `TcpListener::accept`
/// result; the datagram acceptor is test-only). This wires it through the same
/// [`wire_dialed_link_with_rx`] -> `wire_session_engine` path the dial side uses,
/// activates the FSM in the Accepting role (`inbound.start` ->
/// `Accepting.AwaitingInitSyn`), and drives the 4-way handshake (peer InitSyn
/// -> our InitAck -> peer OpenSyn -> our OpenAck) to Established.
///
/// Wall-clock bounded by the accept-side open-deadline (R311fb / R311il):
/// the `accepting.inactivity_timeout` armed on `Accepting` entry (1s, §2.5)
/// is raised by the same host deadline-sweep as the Initiator timers, so a
/// peer that connects then goes silent no longer hangs the loop (closing the
/// R311fa carry #2 — the Initiator path was bounded, the acceptor was not).
/// The drop is silent (the transition targets `Closed`, no Close frame —
/// §2.7 anti-amplification) and therefore surfaces as [`OpenError::Terminal`],
/// not a distinct timeout variant: a timed-out accept is intentionally
/// indistinguishable from a peer close (no reply is spent on a possibly-spoofed
/// peer). See `drive_open_loop` for the shared terminal mapping.
///
/// `max_iters` / `tick_interval_ms` carry the same meaning as on
/// [`connect_and_open_session`] (test-determinism poll bound + SCE-scheduler
/// pump cadence; production passes `None` + [`DEFAULT_OPEN_TICK_MS`]).
#[cfg(feature = "session-unicast-accept")]
pub async fn accept_and_open_session(
    accepted: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    // A width the build's `sn-resolution` domain leaves out has no word to run its ring in: the
    // opener is told before the link is wired.
    wz_session_core::sn::sn_resolution_admitted(params.seq_num_res)
        .map_err(OpenError::SnResolution)?;
    let (inbound, outbound, writer_handle) =
        wire_dialed_link_with_rx(accepted, params.link_rx, &params.policy, &params.limits);
    let (actions, mut engine) = wire_session_engine(outbound, params, MadeIn::default(), clock)?;

    // Accepting activation -> AwaitingInitSyn, whose onentry arms
    // `accepting.inactivity_timeout` (the open-deadline this path enforces).
    wz_session_core::drive::step_session(&mut engine, E::InboundStart);

    drive_open_loop(
        inbound,
        actions,
        engine,
        writer_handle,
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// R4a — [`accept_and_open_session`] with a Z_EXT_AUTH dispatch installed: the
/// accept-side counterpart of [`connect_and_open_session_with_auth`]. The
/// caller builds the dispatch with the responder method(s) (the credential
/// lookup / accepted-key set).
///
/// R2779 — this seam no longer draws the challenge. It drew ONE value here and
/// fanned it out to every method, so a responder running usrpwd and pubkey
/// sent pubkey's secret challenge in the clear as usrpwd's nonce (open-debt
/// item 803). The session now draws one per method at every InitAck, from the
/// OS-entropy source [`new_session_actions_made_in`] installs, which is where zenoh
/// draws too — `prng.gen()` per method, inside
/// its accept path. The freshness is still enforced by construction: a caller
/// cannot reach an InitAck without passing the draw.
#[cfg(all(feature = "session-extauth", feature = "session-unicast-accept"))]
pub async fn accept_and_open_session_with_auth(
    accepted: DialedLink,
    params: SessionInitParams,
    auth: AuthDispatch,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    // A width the build's `sn-resolution` domain leaves out has no word to run its ring in: the
    // opener is told before the link is wired.
    wz_session_core::sn::sn_resolution_admitted(params.seq_num_res)
        .map_err(OpenError::SnResolution)?;
    let (inbound, outbound, writer_handle) =
        wire_dialed_link_with_rx(accepted, params.link_rx, &params.policy, &params.limits);
    let (actions, mut engine) = wire_session_engine(outbound, params, MadeIn::default(), clock)?;
    actions.install_auth_dispatch(auth);

    wz_session_core::drive::step_session(&mut engine, E::InboundStart);
    drive_open_loop(
        inbound,
        actions,
        engine,
        writer_handle,
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// R311y205 (transport-multilink) — [`accept_and_open_session`] negotiating the
/// 0x4 Z_EXT_MULTILINK aggregation ext: installs the ACCEPT-side ephemeral-pubkey
/// dispatch (key-lookup disabled — accept any initiator key), draws a FRESH
/// per-handshake challenge nonce from OS entropy at the seam (the responder
/// replay-defense, by construction), and stages this link's band end. The
/// responder reflects the 0x4 ext in InitAck / OpenAck iff the peer offered it and
/// captures the initiator's ephemeral pubkey. Accept-side twin of
/// [`initiate_and_open_session_with_multilink`].
///
/// R2096 (open-debt item 516) — takes the whole [`SessionOffer`] for the same
/// reason as that twin, and it MOVES WITH IT deliberately: upstream builds
/// `StateOpen` (`io/zenoh-transport/src/unicast/establishment/open.rs:605-636`)
/// and `StateAccept` (`.../accept.rs:725-755`) from the SAME
/// `manager.config.unicast.{is_qos,is_lowlatency,is_compression}`, so a
/// capability is a property of the NODE and not of which end dialled. Leaving
/// the accept side on `qos: bool` would have made an aggregating node reflect
/// QoS and nothing else — the asymmetry item 517 records for the single-session
/// acceptor, re-introduced here on purpose.
#[cfg(all(feature = "transport-multilink", feature = "session-unicast-accept"))]
#[allow(clippy::too_many_arguments)]
pub async fn accept_and_open_session_with_multilink(
    accepted: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    band: (Priority, Priority),
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    accept_multilink_with_staging(
        accepted,
        params,
        offer,
        MadeIn::default(),
        band,
        |_actions| Ok(()),
        clock,
        max_iters,
        tick_interval_ms,
        SessionTimeouts::from_build(),
    )
    .await
}

/// Item 751 — [`accept_and_open_session_with_multilink`] with the caller's own
/// staging run after the link's, the accept-side twin of
/// `initiate_multilink_with_staging`.
#[cfg(all(feature = "transport-multilink", feature = "session-unicast-accept"))]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn accept_multilink_with_staging<S>(
    accepted: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    made_in: MadeIn,
    band: (Priority, Priority),
    stage: S,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError>
where
    S: FnOnce(&Arc<SessionLinkActions>) -> Result<(), OpenError>,
{
    accept_open_offering(
        accepted,
        params,
        offer,
        made_in,
        |actions| {
            actions.install_multilink_dispatch(crate::multilink::accept_multilink_dispatch());
            stage_link_priority_band(actions, &offer, band, LinkEnd::Accepted);
            // R2783 — no challenge is drawn here any more. The session draws
            // the 0x4 method's challenge at InitAck from the entropy source
            // the bundle was built with, per handshake, as it has drawn the
            // auth methods' since R2779; a draw made here, once, would leave a
            // second handshake on this bundle with none, now that the release
            // after InitAck drops it.
            stage(actions)
        },
        clock,
        max_iters,
        tick_interval_ms,
        timeouts,
    )
    .await
}

/// transport-lowlatency — [`accept_and_open_session`] that OFFERS the lowlatency
/// capability on the accept side: the acceptor reflects the Z_EXT_LOWLATENCY ext
/// in its InitAck iff the peer's InitSyn offered it (the `&=` merge runs on the
/// inbound InitSyn before the InitAck is emitted), so the established session
/// uses the lean no-Frame data path. The accept-side counterpart of
/// [`connect_and_open_session_with_lowlatency`].
#[cfg(all(feature = "transport-lowlatency", feature = "session-unicast-accept"))]
pub async fn accept_and_open_session_with_lowlatency(
    accepted: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    accept_and_open_session_with_offer(
        accepted,
        params,
        SessionOffer::universal().with_mode(TransportMode::LowLatency),
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// R311y435 — the COMPOSING acceptor open: the accept-side mirror of
/// [`initiate_and_open_session_with_offer`], taking the whole negotiated
/// capability set instead of one capability per wrapper.
///
/// An acceptor OFFERS in order to reflect: each ext is echoed in the InitAck
/// only when the peer's InitSyn carried it (the `&=` merge runs on the inbound
/// InitSyn before the InitAck is emitted), so this stages what the acceptor is
/// WILLING to negotiate and the peer decides. That is why the composed
/// cross-impl leg needs both ends to be able to stage a SET: an acceptor that
/// can only offer one capability at a time cannot reflect a peer that offered
/// two, and the composed session degrades to whichever single capability the
/// wrapper happened to name.
#[cfg(feature = "session-unicast-accept")]
pub async fn accept_and_open_session_with_offer(
    accepted: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    accept_open_offering(
        accepted,
        params,
        offer,
        MadeIn::default(),
        |_actions| Ok(()),
        clock,
        max_iters,
        tick_interval_ms,
        SessionTimeouts::from_build(),
    )
    .await
}

/// Item 751 — [`accept_and_open_session_with_offer`] with the staging seam
/// exposed, the accept-side twin of [`initiate_and_open_session_with_staging`]
/// and for the same reason: what a node installs on every session it accepts
/// before the first wire byte (the mesh loop's south partition, which decides
/// the bound the OpenAck announces) is a use of the existing
/// `SessionLinkActions` surface, not a capability that deserves its own entrypoint.
///
/// `stage` runs after the offer is applied and before the drive, so it is in
/// place when the acceptor decides its OpenAck. `made_in` is the namespace the session is
/// made in, as on the initiator twin.
///
/// `timeouts` are the handshake deadlines, the node's accept bound among them: see
/// `accept_open_offering`.
#[allow(clippy::too_many_arguments)]
#[cfg(feature = "session-unicast-accept")]
pub async fn accept_and_open_session_with_staging<S>(
    accepted: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    made_in: MadeIn,
    stage: S,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError>
where
    S: FnOnce(&Arc<SessionLinkActions>) -> Result<(), OpenError>,
{
    accept_open_offering(
        accepted,
        params,
        offer,
        made_in,
        stage,
        clock,
        max_iters,
        tick_interval_ms,
        timeouts,
    )
    .await
}

/// R2096 (open-debt item 516) — the accept-side twin of
/// [`initiator_open_offering`]: the acceptor open that HONOURS a
/// [`SessionOffer`], with one extension point for staging that is not part of
/// the offer.
///
/// The asymmetry with the initiator twin is upstream's, not this seam's: an
/// acceptor OFFERS in order to REFLECT (each ext is echoed in the InitAck only
/// when the peer's InitSyn carried it), so `stage` still has to run before the
/// drive — the `&=` merge reads the inbound InitSyn before the InitAck is
/// emitted, and anything staged after that merge would be staged too late.
///
/// `stage` returns [`OpenError`] because the aggregating caller draws a FRESH
/// per-handshake challenge nonce from OS entropy here (the responder replay
/// defence), which the no_std session core cannot do for itself.
///
/// `timeouts` are the handshake deadlines of this accept. Its `Accepting` window is the node's
/// accept bound, the whole of the handshake from the first byte: the production loop hands what
/// is left of `transport/unicast/accept_timeout` after the link's own handshake, and the
/// entry points that state none are the §2.5 baseline.
#[allow(clippy::too_many_arguments)]
#[cfg(feature = "session-unicast-accept")]
async fn accept_open_offering<S>(
    accepted: DialedLink,
    params: SessionInitParams,
    offer: SessionOffer,
    made_in: MadeIn,
    stage: S,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
    timeouts: SessionTimeouts,
) -> Result<OpenedSession, OpenError>
where
    S: FnOnce(&Arc<SessionLinkActions>) -> Result<(), OpenError>,
{
    // A width the build's `sn-resolution` domain leaves out has no word to run its ring in: the
    // opener is told before the link is wired.
    wz_session_core::sn::sn_resolution_admitted(params.seq_num_res)
        .map_err(OpenError::SnResolution)?;
    // R311y435 — same compile-time elision as the initiator twin: without
    // `transport-lowlatency` the lean branch is unreachable (`apply_offer` rejects
    // the mode) and must not be compiled, or the lean wiring stops being dead code
    // in builds that cannot use it. See that function for the Layer F measurement.
    #[cfg(feature = "transport-lowlatency")]
    let lowlatency_wire = Arc::new(AtomicBool::new(false));
    #[cfg(feature = "transport-lowlatency")]
    let (inbound, outbound, writer_handle) = if offer.mode == TransportMode::LowLatency {
        wire_dialed_link_with_lowlatency(
            accepted,
            lowlatency_wire.clone(),
            params.link_rx,
            &params.policy,
            &params.limits,
        )
    } else {
        wire_dialed_link_with_rx(accepted, params.link_rx, &params.policy, &params.limits)
    };
    #[cfg(not(feature = "transport-lowlatency"))]
    let (inbound, outbound, writer_handle) =
        wire_dialed_link_with_rx(accepted, params.link_rx, &params.policy, &params.limits);
    let (actions, mut engine) = wire_session_engine(
        outbound,
        with_offered_region(params, &offer),
        made_in,
        clock,
    )?;
    actions
        .apply_offer(&offer)
        .map_err(OpenError::UnsupportedCapability)?;
    install_shm_authenticator(&actions, &offer)?;
    stage(&actions)?;

    wz_session_core::drive::step_session(&mut engine, E::InboundStart);
    let opened = drive_open_loop_within(
        inbound,
        actions,
        engine,
        writer_handle,
        clock,
        max_iters,
        tick_interval_ms,
        timeouts,
    )
    .await?;
    // At Established: switch to the 4-byte u32 lowlatency wire iff the peer's
    // InitSyn offered the ext (`is_lowlatency()`); the handshake went out u16.
    #[cfg(feature = "transport-lowlatency")]
    if opened.actions.is_lowlatency() {
        lowlatency_wire.store(true, std::sync::atomic::Ordering::Release);
    }
    Ok(opened)
}

/// transport-qos (R311y216) — [`accept_and_open_session`] that OFFERS the QoS
/// transport on the accept side: the acceptor reflects the `ext_qos` unit ext in
/// its InitAck iff the peer's InitSyn offered it (the `&=` merge runs on the
/// inbound InitSyn before the InitAck is emitted), so the established session
/// negotiates `is_qos` on only when BOTH sides offered. The accept-side
/// counterpart of [`connect_and_open_session_with_qos`].
#[cfg(all(feature = "transport-qos", feature = "session-unicast-accept"))]
pub async fn accept_and_open_session_with_qos(
    accepted: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    accept_and_open_session_with_offer(
        accepted,
        params,
        SessionOffer::universal().with_mode(TransportMode::Qos),
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// session-extcompression — [`accept_and_open_session`] that OFFERS compression
/// on the accept side: the acceptor reflects the Z_EXT_COMPRESSION ext in its
/// InitAck iff the peer's InitSyn offered it (the `&=` merge), so the established
/// session lz4-wraps every batch. The accept-side counterpart of
/// [`connect_and_open_session_with_compression`].
#[cfg(all(feature = "session-extcompression", feature = "session-unicast-accept"))]
pub async fn accept_and_open_session_with_compression(
    accepted: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    accept_and_open_session_with_offer(
        accepted,
        params,
        SessionOffer::universal().with_compression(true),
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// §5.21 routing-namespace — [`accept_and_open_session`] of a session made in a
/// namespace on the ACCEPT side. The accept-side counterpart of
/// [`connect_and_open_session_with_namespace`]; the namespace is LOCAL (each
/// participant configures its own), never reflected from the peer.
#[cfg(all(feature = "routing-namespace", feature = "session-unicast-accept"))]
pub async fn accept_and_open_session_with_namespace(
    accepted: DialedLink,
    params: SessionInitParams,
    namespace: Namespace,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    // A width the build's `sn-resolution` domain leaves out has no word to run its ring in: the
    // opener is told before the link is wired.
    wz_session_core::sn::sn_resolution_admitted(params.seq_num_res)
        .map_err(OpenError::SnResolution)?;
    let (inbound, outbound, writer_handle) =
        wire_dialed_link_with_rx(accepted, params.link_rx, &params.policy, &params.limits);
    let (actions, mut engine) =
        wire_session_engine(outbound, params, MadeIn::new(Some(namespace)), clock)?;

    wz_session_core::drive::step_session(&mut engine, E::InboundStart);
    drive_open_loop(
        inbound,
        actions,
        engine,
        writer_handle,
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// session-extshm — [`accept_and_open_session`] that OFFERS SHM on the accept
/// side: the acceptor reflects the 0x2 SHM ext in its InitAck iff the peer's
/// InitSyn offered it (the `&=` merge). The accept-side counterpart of
/// [`connect_and_open_session_with_shm`].
#[cfg(all(feature = "session-extshm", feature = "session-unicast-accept"))]
pub async fn accept_and_open_session_with_shm(
    accepted: DialedLink,
    params: SessionInitParams,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    accept_and_open_session_with_offer(
        accepted,
        params,
        SessionOffer::universal().with_shm(true),
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// Open a session to a locator discovered by scouting — the mode-agnostic
/// per-locator seam (R311ew).
///
/// Both scouting modes feed this the same way, which is the whole point of
/// the seam: active mode's `ScoutOutcome::Discovered(String)`
/// (wz-runtime-tokio::scouting_glue) and static mode's
/// `synth_static_locators` entries are both zenoh locator strings. This
/// parses one via [`wz_session_core::locator::parse_locator`] and hands the
/// typed endpoint to [`connect_and_open_session`] — "a discovered locator
/// opens the same way regardless of how scouting found it" (the contract the
/// `locator` module doc states from the parse side).
pub async fn open_session_at(
    locator: &str,
    params: SessionInitParams,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    refuse_keys_not_read(locator).map_err(OpenError::BadLocator)?;
    let parsed = parse_any_locator(locator).map_err(OpenError::BadLocator)?;
    connect_and_open_session(parsed, params, cfg, clock, max_iters, tick_interval_ms).await
}

/// Refuses `endpoint` by the name of the first config key of wz's own it states that this engine
/// reads on no link ([`LocatorParseError::KeyNotRead`]): the batch of an endpoint's links and
/// whether they batch at all, which the cooperative engine states for them. The shared parse
/// passes an unknown key over, as upstream does, and a link opened without what its endpoint asked
/// of it would differ in silence.
fn refuse_keys_not_read(endpoint: &str) -> Result<(), AnyLocatorError> {
    use wz_session_core::locator_grammar::{
        config_keys, endpoint_config, BATCHING_KEY, BATCH_SIZE_KEY,
    };
    const NOT_READ: [&str; 2] = [BATCH_SIZE_KEY, BATCHING_KEY];
    match config_keys(endpoint_config(endpoint))
        .find_map(|key| NOT_READ.iter().find(|not| **not == key))
    {
        Some(key) => Err(AnyLocatorError::Ip(LocatorParseError::KeyNotRead(key))),
        None => Ok(()),
    }
}

/// Open a session to the first reachable peer in a static `deploy.connect[]`
/// list — the static scouting mode (docs/scouting-fsm.md §2.4.3, scouting
/// expressed as *absent*: no FSM, the locators come from config verbatim).
///
/// `synth_static_locators` normalises the configured locators in deploy
/// order; each is tried via [`open_session_at`] and the first that reaches
/// Established wins. Per-locator failures are logged (no silent skip) so the
/// diagnostic trail survives; the call returns [`OpenError::NoReachableLocator`]
/// only when every configured locator failed — the static-mode "configured
/// locators are wrong / unreachable" diagnostic (§2.4.3 reason #1).
///
/// MVP single-session: zenoh-pico opens the first peer then `_z_new_peer`s
/// the rest (session.c:157-189); the multi-peer mesh is Phase D+, so this
/// opens exactly one session to the first reachable peer.
///
/// R311if — gated on `scouting-static` (the static-mode toggle); the
/// mode-agnostic [`open_session_at`] above stays ungated since active
/// scouting feeds it too.
///
/// This is the dial-only spelling of [`open_session_static_config`] — the
/// `listen=`-unaware entry point, kept because it is what every existing
/// caller and the `--connect`-shaped deploy needs. It delegates rather than
/// duplicating the loop, so the two cannot disagree about what a static
/// config means.
#[cfg(feature = "scouting-static")]
pub async fn open_session_static(
    connect: &[String],
    params: SessionInitParams,
    cfg: &DialConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    open_session_static_config(
        StaticDeploy::connect(connect),
        params,
        cfg,
        &AcceptConfig::default(),
        clock,
        max_iters,
        tick_interval_ms,
    )
    .await
}

/// zenoh's `connect.retry` block plus its `connect.timeout_ms`, as the ONE
/// value that decides whether a failed static dial is re-attempted
/// (`DEFAULT_CONFIG.json5:37-68`).
///
/// The schedule itself is not re-implemented here: [`RetryPolicy`] is the
/// crate's single transcription of `ConnectionRetryConf`, already shared by the
/// client reconnect supervisor and the router peer auto-reconnect, so a fix to
/// the growth arithmetic cannot land on those two and miss this one.
///
/// # Upstream disables the retry through EITHER of two zeros
///
/// `connect_peers_single_link` takes its no-retry arm when
/// `retry_config.timeout().is_zero() || get_global_connect_timeout().is_zero()`
/// (`zenoh/src/net/runtime/orchestrator.rs:356`), and `timeout()` is just
/// `period_init_ms` re-read as a duration. So `period_init_ms = 0` and
/// `timeout_ms = 0` each independently mean "one attempt, then move on" — and
/// `timeout_ms: { client: 0 }` is exactly how a stock zenoh CLIENT is
/// configured, against `{ router: -1, peer: -1 }`. [`Self::retries`] is that
/// disjunction, named once, because the alternative is a hot re-dial loop: a
/// `period_init_ms` of `0` multiplied by any factor stays `0`.
#[cfg(feature = "scouting-static")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticConnectRetry {
    /// The growth schedule — zenoh's `connect.retry`. [`RetryPolicy::ZENOH_DEFAULT`]
    /// is what a config omitting the section resolves to (1s -> 2s -> 4s).
    pub policy: RetryPolicy,
    /// zenoh's `connect.timeout_ms`, bounding the WHOLE dial rather than one
    /// attempt: `None` is upstream's `-1` (infinite — the router and peer
    /// default), `Some(0)` is upstream's `0` (no retry — the client default),
    /// and `Some(ms)` is a positive bound.
    pub timeout_ms: Option<u64>,
}

#[cfg(feature = "scouting-static")]
impl StaticConnectRetry {
    /// Whether this actually re-attempts a failed dial — upstream's two-zero
    /// disjunction, spelled once. See the type docs.
    pub fn retries(&self) -> bool {
        self.policy.period_init_ms > 0 && self.timeout_ms != Some(0)
    }
}

/// The `connect` / `listen` block of a static deploy, as one value — the wz
/// shape of zenoh's `connect: {}` config section (`DEFAULT_CONFIG.json5:37-68`)
/// and of the `connect=` / `listen=` keys pico's `_z_locators_by_config` reads.
///
/// Carried as a struct rather than as three parameters because that is what it
/// IS upstream: one config block whose members are read together. The practical
/// consequence is that the next knob from that block lands here instead of on
/// [`open_session_static_config`]'s signature.
#[cfg(feature = "scouting-static")]
pub struct StaticDeploy<'a> {
    /// `deploy.listen` — present means bind and accept, and forces the node's
    /// `whatami` to `Peer`. See [`resolve_static_config`].
    pub listen: Option<&'a str>,
    /// `deploy.connect[]` — the locators to dial, in deploy order.
    pub connect: &'a [String],
    /// `connect.retry` + `connect.timeout_ms`. `None` is one attempt per
    /// locator then fall through to the next, which is upstream's own
    /// no-retry arm and what every caller had before R311y808.
    pub retry: Option<StaticConnectRetry>,
}

#[cfg(feature = "scouting-static")]
impl<'a> StaticDeploy<'a> {
    /// A dial-only deploy: `connect[]`, no `listen=`, no retry.
    pub fn connect(connect: &'a [String]) -> Self {
        Self {
            listen: None,
            connect,
            retry: None,
        }
    }

    /// Set `deploy.listen`. Chainable onto [`Self::connect`].
    pub fn with_listen(mut self, listen: &'a str) -> Self {
        self.listen = Some(listen);
        self
    }

    /// Set `connect.retry` + `connect.timeout_ms`. Chainable.
    pub fn with_retry(mut self, retry: StaticConnectRetry) -> Self {
        self.retry = Some(retry);
        self
    }
}

/// Bring up ONE session from a static deploy config — the `listen=`-aware
/// single-session static-mode entry point, and the wz analog of pico's
/// CLIENT arm plus its listen-only bind (`vendor/zenoh-pico/src/net/session.c`
/// @ `z_result_t _z_open_locators_client(_z_session_rc_t *zn, const _z_string_svec_t *connect_locators, const _z_id_t *zid,`
/// and @ `z_result_t _z_open_bind_listener(_z_session_rc_t *zn, _z_string_t *locator, const _z_id_t *zid, _z_config_t *config,`).
///
/// [`resolve_static_config`] resolves the `listen=` / `connect=` pair BEFORE
/// any socket is touched; this then brings up the half it can serve:
///
/// - `connect=` only — dial the connect list in deploy order, first
///   Established wins, exactly [`open_session_static`]'s contract above.
/// - `listen=` only — [`accept_endpoint`] binds the configured endpoint and
///   accepts on it, then [`accept_and_open_session`] drives the Accepting half
///   of the handshake. The node's `whatami` is forced to
///   [`WhatAmI::Peer`](wz_codecs::whatami::WhatAmI) first, because pico's
///   listen arm inserts `mode=peer` over whatever the config said — its
///   default is `Z_WHATAMI_CLIENT` and a client does not accept, so honouring
///   the listen endpoint while leaving the role a client would announce a node
///   that contradicts what it is doing.
///
/// # What this vehicle does NOT serve
///
/// ONE session over ONE link, which is a ceiling on two configs rather than a
/// property of static mode:
///
/// - `listen=` AND `connect=` together surface as
///   [`OpenError::BadStaticConfig`]`(`[`ListenWithConnect`](StaticConfigError::ListenWithConnect)`)`,
///   pico's `Z_FEATURE_UNICAST_PEER == 0` answer to the same pair.
/// - a peer-mode deploy whose whole `connect=` list should become a held peer
///   SET gets the first Established locator and no more, because that is all
///   an [`OpenedSession`] can be.
///
/// Both are what `scouting_static::static_peer_sources` exists for: it takes
/// the identical [`StaticDeploy`] and hands the whole deploy — the bound
/// listen endpoint AND every connect locator — to the peer-mesh face loop,
/// which is wz's multi-peer transport. (A code span rather than an intra-doc
/// link: that module is gated on `routing-peer` too, so a build with static
/// mode and no mesh would carry a link to an item it does not compile.)
///
/// An empty resolved config is the "configured locators are wrong /
/// unreachable" diagnostic [`OpenError::NoReachableLocator`], which is where
/// the empty config lands now that static mode has no scouting to fall
/// through to.
///
/// `accept_cfg` is consumed only by the Listen arm (a `tls/...` or `quic/...`
/// listen endpoint needs its server cert); the dial arm takes `cfg`. Both are
/// present rather than one being chosen at the call site because the config
/// — not the caller — decides which half runs.
///
/// # The dial arm's retry (R311y808)
///
/// [`StaticDeploy::retry`] selects between the two arms zenoh's
/// `connect_peers_single_link` has (`orchestrator.rs:345-370`), and wz had only
/// the first of:
///
/// - `None`, or a policy whose [`retries`](StaticConnectRetry::retries) is
///   false — ONE attempt per locator, falling through to the next on failure.
///   This is upstream's `retry_config.timeout().is_zero()` arm and the shape a
///   stock zenoh CLIENT is configured into (`timeout_ms: { client: 0 }`).
/// - a policy that retries — the current locator is re-attempted on its own
///   growing schedule and the walk does NOT advance past it. That pin is
///   upstream's, not an accident of this port: `peer_connector_retry` loops
///   until the endpoint connects and then returns `Ok`, so the later endpoints
///   are unreachable while it waits. `timeout_ms` is the only thing that ends
///   it, exactly as upstream's outer `tokio::time::timeout` is
///   (`orchestrator.rs:318-335`), and a `None` timeout is upstream's `-1` —
///   infinite, the router and peer default.
///
/// The wait itself comes from [`RetryPolicy`] /
/// [`RetryPeriod`](crate::retry_period::RetryPeriod), the crate's one
/// transcription of `ConnectionRetryConf`, so this arm cannot drift from the
/// client reconnect supervisor or the router auto-reconnect.
#[cfg(feature = "scouting-static")]
pub async fn open_session_static_config(
    deploy: StaticDeploy<'_>,
    params: SessionInitParams,
    cfg: &DialConfig,
    accept_cfg: &AcceptConfig,
    clock: TokioTime,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<OpenedSession, OpenError> {
    // R311ih — the resolution yields the bounded seam (StaticLocators =
    // BoundedVec<BoundedString>); iterate via the slice Deref and pass each
    // locator as &str to the mode-agnostic open path.
    let StaticDeploy {
        listen,
        connect,
        retry,
    } = deploy;
    let resolved = resolve_static_config(listen, connect).map_err(OpenError::BadStaticConfig)?;

    // THIS vehicle's own refusal, and the reason it is spelled here rather
    // than inside the resolution (R2570): a config naming both halves is
    // perfectly resolvable, and what cannot serve it is this function — one
    // session over one link. It is pico's `Z_FEATURE_UNICAST_PEER == 0` arm
    // refusing the same pair (`vendor/zenoh-pico/src/net/session.c` @
    // `_Z_ERROR("Multiple connect locators, or combined listen and connect locators, require peer support");`),
    // and the multi-peer vehicle takes the identical `StaticConfig` and brings
    // BOTH halves up.
    //
    // Decided on the POST-hygiene connect list — the ONE documented divergence
    // from pico, which tests the raw `_z_config_get` pointer and would error
    // on a connect list of nothing but blanks. wz has already defined a blank
    // entry as not a locator, and refusing over a list it is about to discard
    // would refuse a conflict that does not exist.
    if resolved.forces_peer_mode() && !resolved.connect.is_empty() {
        return Err(OpenError::BadStaticConfig(
            StaticConfigError::ListenWithConnect,
        ));
    }

    // The config decides the announced identity BEFORE either half runs, which
    // is pico's own order: `_z_locators_by_config` inserts `mode=peer` while
    // resolving, and `_z_open` reads the mode afterwards.
    let mut params = params;
    if resolved.forces_peer_mode() {
        params.whatami = wz_codecs::whatami::WhatAmI::Peer;
    }

    if let Some(endpoint) = resolved.listen.as_ref() {
        let endpoint = endpoint.as_str();
        log::info!("wz session-open: static listen endpoint {endpoint:?} (mode=peer)");
        let accepted = accept_endpoint(endpoint, accept_cfg)
            .await
            .map_err(OpenError::Dial)?;
        return accept_and_open_session(accepted, params, clock, max_iters, tick_interval_ms).await;
    }

    let locators = resolved.connect;
    if locators.is_empty() {
        return Err(OpenError::NoReachableLocator);
    }

    let dial = async {
        for locator in locators.iter() {
            // Fresh growth state per locator, matching `peer_connector_retry`
            // building its `period` on entry (orchestrator.rs:787-788).
            let mut period = retry.map(|r| r.policy.period());
            loop {
                match open_session_at(
                    locator.as_str(),
                    params.clone(),
                    cfg,
                    clock,
                    max_iters,
                    tick_interval_ms,
                )
                .await
                {
                    Ok(opened) => return Ok(opened),
                    Err(e) => {
                        log::warn!("wz session-open: static locator {locator:?} failed: {e:?}");
                    }
                }
                // Upstream's no-retry arm: one attempt, then the next locator.
                let Some(period) = period
                    .as_mut()
                    .filter(|_| retry.is_some_and(|r| r.retries()))
                else {
                    log::warn!(
                        "wz session-open: static locator {locator:?} not retried; trying next"
                    );
                    break;
                };
                // Upstream's retry arm PINS this locator — `peer_connector_retry`
                // loops until it connects, so the walk never advances while it
                // waits. Only `timeout_ms` ends this, and it does so from the
                // outer bound below rather than from a second deadline here.
                let wait_ms = period.next_ms();
                log::info!(
                    "wz session-open: static locator {locator:?} unreachable; retry in {wait_ms}ms"
                );
                clock.sleep(wait_ms).await;
            }
        }
        Err(OpenError::NoReachableLocator)
    };

    // zenoh wraps the WHOLE walk, not one attempt (orchestrator.rs:318-335), and
    // skips the wrap entirely when the timeout is zero — which is why a zero is
    // never turned into an instantly-elapsed bound here. `None` is upstream's
    // `-1`: no wrap, wait forever.
    // The walk and its retries are on the session's clock, as each open in it is.
    match retry.and_then(|r| r.timeout_ms).filter(|ms| *ms > 0) {
        Some(ms) => crate::runtime_impl::timeout_on(&clock, ms, dial)
            .await
            .unwrap_or(Err(OpenError::NoReachableLocator)),
        None => dial.await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dial and a listen made with a config keep their stream sockets alive as the session's
    /// `tcp-keepalive` states, whichever value the build defaults to; the CONTROL is a config that
    /// states none, which sets nothing on its sockets whatever the build's value. Turned red by a
    /// `link_socket` that resolves the locator's options with the build's value whatever the
    /// config holds, or by a config whose `Default` reads the build.
    #[tokio::test]
    async fn a_config_keeps_its_stream_sockets_alive_as_its_session_states() {
        let options = LinkSocketOptions::NONE;
        assert_eq!(
            DialConfig::default()
                .link_socket(&options, Proto::Tcp)
                .await
                .expect("a tcp dial's options"),
            LinkSocket::NONE.keeping_alive(TcpKeepalive::OsDefault),
            "CONTROL: a dial config apart from any session sets nothing"
        );
        assert_eq!(
            AcceptConfig::default()
                .link_socket(&options, Proto::Tcp)
                .await
                .expect("a tcp listen's options"),
            LinkSocket::NONE.keeping_alive(TcpKeepalive::OsDefault),
            "CONTROL: a listen config apart from any session sets nothing"
        );
        for keepalive in [TcpKeepalive::On, TcpKeepalive::OsDefault] {
            let dial = DialConfig::default().with_tcp_keepalive(keepalive);
            assert_eq!(
                dial.link_socket(&options, Proto::Tcp)
                    .await
                    .expect("a tcp dial's options"),
                LinkSocket::NONE.keeping_alive(keepalive),
                "a dial under {keepalive:?}"
            );
            let listen = AcceptConfig::default().with_tcp_keepalive(keepalive);
            assert_eq!(
                listen
                    .link_socket(&options, Proto::Tcp)
                    .await
                    .expect("a tcp listen's options"),
                LinkSocket::NONE.keeping_alive(keepalive),
                "a listen under {keepalive:?}"
            );
        }
    }

    /// A dial config holds the build's runtime limits until the node states its own, and then
    /// the node's, which the loop that dials with it reads.
    #[test]
    fn a_dial_config_holds_the_runtime_limits_its_node_states() {
        use wz_session_core::limit_binding::Quota;
        assert_eq!(DialConfig::default().runtime_limits, RuntimeLimits::BUILD);
        let mut stated = RuntimeLimits::BUILD;
        if stated.select_max_locator_len(Quota::at_most(2)).is_err() {
            // The build allows one value: there is no other snapshot to state.
            return;
        }
        let config = DialConfig::default().with_runtime_limits(stated);
        assert_eq!(config.runtime_limits, stated);
        assert_eq!(config.runtime_limits.max_locator_len(), Quota::at_most(2));
    }

    /// The region an offer names is the region the session is opened with, and an offer that
    /// names none leaves the parameters' own, set or not.
    #[test]
    fn an_offer_names_the_region_a_session_is_opened_with() {
        use wz_session_core::extregion::RegionName;
        let north = RegionName::new("north").expect("a valid region name");
        let south = RegionName::new("south").expect("a valid region name");
        let fixture = wz_runtime_tokio_test_support::fixture_session_init_params;

        let named = SessionOffer::universal().with_region(&north);
        assert_eq!(
            with_offered_region(fixture(), &named).region,
            Some(north.clone())
        );
        assert_eq!(
            with_offered_region(fixture(), &SessionOffer::universal()).region,
            None
        );
        let mut own = fixture();
        own.region = Some(south.clone());
        assert_eq!(
            with_offered_region(own, &SessionOffer::universal()).region,
            Some(south.clone())
        );
        let mut own = fixture();
        own.region = Some(south);
        assert_eq!(with_offered_region(own, &named).region, Some(north));
    }

    /// R2944 — a dial's offer carries the QoS metadata of the ENDPOINT that
    /// names the link, and only that: read under a QoS offer (upstream's
    /// `is_qos` arm), refused when it does not parse, not looked at on any
    /// other mode, and REPLACING whatever the offer carried rather than
    /// merging with it — the endpoint is the whole of what upstream reads.
    #[cfg(feature = "session-extqos")]
    #[test]
    fn a_dials_qos_metadata_is_its_endpoints() {
        use wz_session_core::extqos::{QosLinkError, QosLinkState};
        use wz_session_core::qos::Priority;
        use wz_session_core::reliability::Reliability;
        use wz_session_core::session_actions::LinkPriorityRange;

        let qos = SessionOffer::universal().with_mode(TransportMode::Qos);
        let at = |s: &str| plan_endpoint(s).expect("plans");

        let declared = offer_for_endpoint(qos, &at("tcp/127.0.0.1:7447?prio=1-4;rel=1"))
            .expect("a readable declaration");
        assert_eq!(
            declared.qos_link,
            Some(QosLinkState {
                priorities: Some(LinkPriorityRange::new(
                    Priority::RealTime,
                    Priority::DataHigh
                )),
                reliability: Some(Reliability::Reliable),
            }),
            "the endpoint's band and class become the link's"
        );

        let stale = qos.with_qos_link(QosLinkState {
            priorities: Some(LinkPriorityRange::new(Priority::Control, Priority::Control)),
            reliability: None,
        });
        assert_eq!(
            offer_for_endpoint(stale, &at("tcp/127.0.0.1:7447"))
                .expect("nothing to read")
                .qos_link,
            None,
            "an endpoint that declares nothing gives a link that declares nothing"
        );

        assert!(
            matches!(
                offer_for_endpoint(qos, &at("tcp/127.0.0.1:7447?prio=9")),
                Err(OpenError::QosLinkRejected(
                    QosLinkError::InvalidEndpointMetadata
                ))
            ),
            "under QoS an unreadable value refuses the open"
        );

        assert!(
            matches!(
                offer_for_endpoint(SessionOffer::universal(), &at("tcp/127.0.0.1:7447?prio=9")),
                Ok(SessionOffer { qos_link: None, .. })
            ),
            "off QoS the keys are not read, so nothing is refused"
        );

        assert_eq!(
            offer_for_endpoint(qos, &at("example.org:7447?rel=0"))
                .expect("a named endpoint declares too")
                .qos_link
                .and_then(|q| q.reliability),
            Some(Reliability::BestEffort),
            "a DNS-named endpoint's metadata is read like a numeric one's"
        );

        // R2945 — and a non-IP endpoint's: R2944's seam answered `None` for
        // every non-IP shape, whatever its metadata said.
        assert_eq!(
            offer_for_endpoint(qos, &at("unixsock-stream//tmp/wz.sock?prio=2"))
                .expect("a non-IP endpoint declares too")
                .qos_link
                .and_then(|q| q.priorities),
            Some(LinkPriorityRange::new(
                Priority::InteractiveHigh,
                Priority::InteractiveHigh
            )),
            "a unix-socket endpoint's band is read like an IP one's"
        );
    }

    // ── R311pm/R311ps — dial-routing classifier (`plan_endpoint`). Pure (no
    //    socket / DNS I/O): proves the `--connect` two-path fork is dissolved
    //    and DNS-vs-numeric is a property of the PARSED value, not a string
    //    re-inspection. A name classifies to AnyLocator::Named for EVERY
    //    scheme; whether it can be DIALED is the dial-seam's concern below.

    #[test]
    fn scheme_less_numeric_classifies_as_implicit_tcp_ip() {
        // Bare `HOST:PORT` (no scheme) desugars to implicit `tcp`; a numeric
        // address parses to AnyLocator::Ip(Tcp), same as the explicit `tcp/`.
        assert_eq!(
            plan_endpoint("127.0.0.1:7447"),
            Ok(parse_any_locator("tcp/127.0.0.1:7447").unwrap())
        );
    }

    #[test]
    fn scheme_less_hostname_classifies_as_implicit_tcp_named() {
        // Bare `HOST:PORT` with a DNS name desugars to implicit tcp and
        // classifies as Named (the std resolver dials it at dial time).
        assert_eq!(
            plan_endpoint("example.org:7447"),
            Ok(AnyLocator::Named {
                proto: Proto::Tcp,
                host: "example.org".to_string(),
                port: 7447,
                socket: None,
                retry: None,
                tls: None,
                qos: None,
                quic_streams: wz_session_core::locator::QuicStreams::DEFAULT,
            })
        );
    }

    /// An endpoint that states the batch of its links, a key of wz's own this engine reads on no
    /// link, is refused by the key's name on every scheme, to dial and to listen; the CONTROL is
    /// the same endpoint with a key the shared parse passes over, and one that holds the name
    /// inside another key. Turned red by the key passed over as an unknown key is
    /// (`refuse_keys_not_read`).
    #[test]
    fn an_endpoint_stating_its_links_batch_is_refused_by_the_keys_name() {
        for passed in [
            "tcp/127.0.0.1:7447#tout=5",
            "tcp/127.0.0.1:7447#xbatch_size=5",
        ] {
            assert!(plan_endpoint(passed).is_ok(), "CONTROL: {passed}");
        }
        for endpoint in [
            "tcp/127.0.0.1:7447#batch_size=1024",
            "udp/127.0.0.1:7447#tout=5;batch_size=1024",
            "tls/127.0.0.1:7447#batch_size=1024",
            "ws/127.0.0.1:7447#batch_size=1024",
            "quic/127.0.0.1:7447#batch_size=1024",
            "tcp/example.org:7447#batch_size=1024",
        ] {
            let refused = plan_endpoint(endpoint).expect_err(endpoint);
            assert_eq!(
                format!("{refused:?}"),
                "Ip(KeyNotRead(\"batch_size\"))",
                "{endpoint}"
            );
        }
    }

    /// An endpoint that says its links do not batch, a key of wz's own this engine reads on no
    /// link, is refused by the key's name as the batch is, the first such key written being the one
    /// named; the CONTROL is a key that holds the name inside it. Turned red by `batching` left out
    /// of the keys `refuse_keys_not_read` names.
    #[test]
    fn an_endpoint_turning_its_links_batching_off_is_refused_by_the_keys_name() {
        assert!(
            plan_endpoint("tcp/127.0.0.1:7447#xbatching=off").is_ok(),
            "CONTROL"
        );
        for (endpoint, key) in [
            ("tcp/127.0.0.1:7447#batching=off", "batching"),
            ("udp/127.0.0.1:7447#tout=5;batching=off", "batching"),
            (
                "tcp/127.0.0.1:7447#batching=off;batch_size=1024",
                "batching",
            ),
            (
                "tcp/127.0.0.1:7447#batch_size=1024;batching=off",
                "batch_size",
            ),
        ] {
            let refused = plan_endpoint(endpoint).expect_err(endpoint);
            assert_eq!(
                format!("{refused:?}"),
                format!("Ip(KeyNotRead({key:?}))"),
                "{endpoint}"
            );
        }
    }

    #[test]
    fn tcp_scheme_numeric_classifies_as_ip() {
        assert_eq!(
            plan_endpoint("tcp/127.0.0.1:7447"),
            Ok(parse_any_locator("tcp/127.0.0.1:7447").unwrap())
        );
    }

    #[test]
    fn tcp_scheme_hostname_classifies_as_named_same_as_scheme_less() {
        // R311pm/R311ps regression guard: `tcp/HOST` with a DNS hostname used
        // to die as a `BadAddress` parse reject (forking it from the bare-host
        // path). It now classifies as Named, and — the fork being dissolved —
        // to the SAME parsed value as the scheme-less form.
        assert_eq!(
            plan_endpoint("tcp/example.org:7447"),
            Ok(AnyLocator::Named {
                proto: Proto::Tcp,
                host: "example.org".to_string(),
                port: 7447,
                socket: None,
                retry: None,
                tls: None,
                qos: None,
                quic_streams: wz_session_core::locator::QuicStreams::DEFAULT,
            })
        );
        assert_eq!(
            plan_endpoint("tcp/example.org:7447"),
            plan_endpoint("example.org:7447"),
        );
    }

    #[test]
    fn ws_scheme_numeric_classifies_as_ip() {
        // A `ws/NUMERIC` locator classifies to Ip(Ws); the dial seam decides
        // WS reachability by feature — the classifier never special-cases it.
        assert_eq!(
            plan_endpoint("ws/127.0.0.1:7447"),
            Ok(parse_any_locator("ws/127.0.0.1:7447").unwrap())
        );
    }

    #[test]
    fn unknown_scheme_is_an_error() {
        // R311xk — `quic` is now a known proto, so the unknown-scheme example
        // moved to `bt` (still not-yet-wired), mirroring the locator.rs
        // `rejects_unknown_proto` fix.
        assert!(matches!(
            plan_endpoint("bt/00:11:22:33:44:55"),
            Err(AnyLocatorError::Ip(LocatorParseError::UnknownProto(_)))
        ));
    }

    #[test]
    fn malformed_address_is_an_error_not_named() {
        // A genuinely malformed `tcp/` (no port) stays a typed parse error,
        // not a guessed dial — the early typed error is preserved (vs the
        // pre-R311ps `starts_with` arm which routed it to a late connect error).
        assert!(matches!(
            plan_endpoint("tcp/no-port-here"),
            Err(AnyLocatorError::Ip(LocatorParseError::BadAddress(_)))
        ));
    }

    // ── dial-side contract: `tcp` and (R311y524) `udp` dial a NAME; ws/tls
    //    dial one where their link is built, and surface a typed `Unsupported`
    //    BEFORE any I/O (no resolver, no socket) where it is not.
    //
    //    `udp` LEFT this list at R311y524 because pico resolves a named UDP
    //    endpoint through `getaddrinfo(.., SOCK_DGRAM, IPPROTO_UDP)`
    //    (`src/link/transport/udp/udp_posix.c:32-40`), so refusing one was a
    //    parity gap. The positive arm is the test below.
    ///
    /// A named `ws` or `tls` dial is refused only by a build without its link.
    /// With the link it resolves the name and connects, and a `tls` dial with
    /// no certificate material is no exception: it verifies the peer against
    /// the public roots rather than refusing to dial, so it reaches the peer
    /// and fails on what the peer does. The wired arm dials a loopback name
    /// and asserts that the listener behind it was reached, which needs no
    /// network and is what a refusal before any I/O can never produce; the
    /// listener drops what it accepts, so the handshake fails at once.
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn a_named_ws_or_tls_dial_is_refused_only_without_its_link() {
        for (scheme, wired) in [
            ("ws", cfg!(feature = "transport-link-ws")),
            ("tls", cfg!(feature = "transport-link-tls")),
        ] {
            if !wired {
                let s = format!("{scheme}/example.org:7447");
                // DialedLink holds live streams (not Debug), so match rather
                // than expect_err.
                match dial_endpoint(&s, &DialConfig::default()).await {
                    Err(e) => assert_eq!(
                        e.kind(),
                        io::ErrorKind::Unsupported,
                        "{s} should be Unsupported (its link is not built)"
                    ),
                    Ok(_) => panic!("{s} must not dial (its link is not built)"),
                }
                continue;
            }
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind loopback listener");
            let port = listener.local_addr().expect("listener addr").port();
            let reached = tokio::spawn(async move { listener.accept().await.map(drop) });
            let s = format!("{scheme}/localhost:{port}");
            if let Err(e) = dial_endpoint(&s, &DialConfig::default()).await {
                assert_ne!(
                    e.kind(),
                    io::ErrorKind::Unsupported,
                    "{s} was refused before dialing ({e}), yet its link is built"
                );
            }
            let Ok(accepted) =
                tokio::time::timeout(std::time::Duration::from_secs(10), reached).await
            else {
                panic!("{s} never reached the listener its name resolves to");
            };
            accepted
                .expect("the accept task ran to its end")
                .expect("the listener accepted the dial");
        }
    }

    /// R311y524 — a `udp/<name>:<port>` locator RESOLVES and dials.
    ///
    /// `localhost` rather than a public name on purpose: the property under
    /// test is that the udp arm reaches the resolver at all, and a name that
    /// needs the network would make this a connectivity test. The assertion is
    /// on the RESOLVED peer, not merely on success — a UDP dial is a bind plus
    /// `connect` and would succeed against a bogus address too, so checking the
    /// port and loopback-ness is what proves the name actually turned into the
    /// endpoint asked for.
    #[cfg(feature = "transport-link-udp")]
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test resolves a host name through the system's resolver, which the \
                  interpreter refuses with its isolation on"
    )]
    async fn a_named_udp_locator_resolves_and_dials() {
        match dial_endpoint("udp/localhost:17457", &DialConfig::default()).await {
            Ok(DialedLink::Udp { peer, .. }) => {
                assert_eq!(peer.port(), 17457, "the resolved peer kept the port");
                assert!(
                    peer.ip().is_loopback(),
                    "localhost must resolve to a loopback address, got {peer}"
                );
            }
            Ok(_) => panic!("a udp/ locator must dial to DialedLink::Udp"),
            Err(e) => panic!(
                "udp/localhost:17457 did not dial ({e}); pico resolves a named UDP \
                 endpoint through getaddrinfo, so this is the parity arm"
            ),
        }
    }

    // ── end-to-end: the public seam connects a numeric loopback both with
    //    and without the `tcp/` scheme, reaching the same DialedLink::Tcp.
    //    Numeric loopback only — the DNS routing is proven purely above, so
    //    this exercises no resolver (no-flaky: no /etc/hosts dependency).
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn dial_endpoint_connects_numeric_loopback_with_and_without_scheme() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let port = listener.local_addr().expect("listener addr").port();

        let bare = dial_endpoint(&format!("127.0.0.1:{port}"), &DialConfig::default())
            .await
            .expect("bare host:port dials");
        assert!(matches!(bare, DialedLink::Tcp(_)));

        let schemed = dial_endpoint(&format!("tcp/127.0.0.1:{port}"), &DialConfig::default())
            .await
            .expect("tcp/ host:port dials");
        assert!(matches!(schemed, DialedLink::Tcp(_)));
    }

    /// `transport/link/rx/buffer_size`, from a session's `LinkRxConf` to the
    /// pool of the link it wires, divided by the batch the link settles at
    /// Established: nothing is pooled before that, three widest batches of
    /// storage pool three buffers on a link of the widest batch, two widest
    /// batches pool eight on a link of 16000, and the default pools upstream's one.
    #[cfg(not(feature = "runtime-zero-copy"))]
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn a_sessions_rx_buffer_size_sizes_the_pool_of_the_link_it_wires() {
        const WIDEST: usize = u16::MAX as usize;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback listener");
        let port = listener.local_addr().expect("listener addr").port();
        let pooled = |inbound: &InboundLink| match inbound {
            InboundLink::Tcp(driver) => driver.pooled_rx_buffers(),
            #[allow(unreachable_patterns)]
            _ => panic!("a tcp dial wires a tcp read half"),
        };
        // What the session hands the link's write half at Established, with the
        // batch the handshake negotiated.
        let established = |outbound: &Arc<dyn BoxedLinkDriver + Send + Sync>, batch: usize| {
            let shape = wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            )
            .shape(
                true,
                batch,
                batch,
                wz_session_core::link::DEFAULT_KEEP_ALIVE_US,
            );
            BoxedLinkDriver::shape_tx_queue(&**outbound, shape);
        };
        let endpoint = format!("tcp/127.0.0.1:{port}");
        let cfg = DialConfig::default();
        let policy = wz_session_core::policy::SessionPolicy::defaults();
        let limits = wz_session_core::limits::SessionLimits::defaults();

        let three = LinkRxConf {
            buffer_size: 3 * WIDEST,
            ..LinkRxConf::default()
        };
        let dialed = dial_endpoint(&endpoint, &cfg).await.expect("dials");
        let (inbound, outbound, _writer) =
            wire_dialed_link_with_rx(dialed, three, &policy, &limits);
        assert_eq!(pooled(&inbound), 0, "nothing is pooled before the batch");
        established(&outbound, WIDEST);
        assert_eq!(pooled(&inbound), 3);

        let two = LinkRxConf {
            buffer_size: 2 * WIDEST,
            ..LinkRxConf::default()
        };
        let dialed = dial_endpoint(&endpoint, &cfg).await.expect("dials");
        let (inbound, outbound, _writer) = wire_dialed_link_with_rx(dialed, two, &policy, &limits);
        established(&outbound, 16_000);
        assert_eq!(pooled(&inbound), 8, "the divisor is the link's batch");

        let dialed = dial_endpoint(&endpoint, &cfg).await.expect("dials");
        let (inbound, outbound, _writer) =
            wire_dialed_link_with_rx(dialed, LinkRxConf::default(), &policy, &limits);
        established(&outbound, WIDEST);
        assert_eq!(pooled(&inbound), 1);
        drop(listener);
    }

    // ── R311y809 — the MESH dial target resolution. The mesh hosts parsed their
    //    `--connect` targets with a bare `str::parse::<SocketAddr>()`, so they
    //    read a grammar no other wz entry point uses. These pin the three
    //    outcomes of routing that through `plan_endpoint` instead, and each one
    //    is a distinct operator mistake rather than three spellings of "bad
    //    string" — which is what the bare parse collapsed them to.

    #[tokio::test]
    async fn mesh_dial_target_takes_the_scheme_and_the_bare_spelling_alike() {
        // THE defect this seam closes: `tcp/HOST:PORT` is zenoh's own spelling
        // and what `--listen` on the same node accepts, yet the bare parse
        // rejected it while taking the scheme-less form. Both must land on the
        // identical address, through one classifier.
        let bare = resolve_mesh_dial_target("127.0.0.1:7447")
            .await
            .expect("bare host:port resolves");
        let schemed = resolve_mesh_dial_target("tcp/127.0.0.1:7447")
            .await
            .expect("tcp/ host:port resolves");
        assert_eq!(bare, schemed);
        let plan = ip_plan(mesh_dial_plan(bare).expect("a tcp target has an address identity"));
        assert_eq!(plan.addr.port(), 7447);
        assert_eq!(plan.proto, Proto::Tcp);
    }

    /// R2900 — the IP half of a mesh dial plan, for the tests that grade the
    /// address and the scheme; a non-IP plan here is a test failure by itself.
    fn ip_plan(plan: MeshDialTarget) -> ParsedLocator {
        let AnyLocator::Ip(parsed) = plan.locator else {
            panic!("expected an IP-family plan, got {:?}", plan.key);
        };
        assert_eq!(
            plan.key,
            MeshDialKey::Ip(parsed.addr),
            "the key is the address"
        );
        parsed
    }

    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test resolves a host name through the system's resolver, which the \
                  interpreter refuses with its isolation on"
    )]
    async fn mesh_dial_target_resolves_a_name_of_any_ip_scheme() {
        // A DNS-named mesh peer was impossible before R311y809 (`str::parse::
        // <SocketAddr>` has no resolver) and, until R2233, possible only for
        // `tcp` — resolution had been written as a property of the SCHEME when it
        // is a property of the ADDRESS TOKEN. `localhost` is the one name a unit
        // may assume.
        for (target, proto) in [
            ("tcp/localhost:7447", Proto::Tcp),
            ("quic/localhost:7447", Proto::Quic),
            ("tls/localhost:7447", Proto::Tls),
        ] {
            let resolved = resolve_mesh_dial_target(target)
                .await
                .unwrap_or_else(|e| panic!("{target} resolves: {e}"));
            let plan = ip_plan(mesh_dial_plan(resolved).expect("a resolved name is numeric"));
            assert!(
                plan.addr.ip().is_loopback(),
                "expected loopback for {target}, got {}",
                plan.addr
            );
            assert_eq!(plan.addr.port(), 7447);
            assert_eq!(plan.proto, proto, "the scheme must survive resolution");
        }
    }

    /// R2233 (open-debt item 585) — the INVERTED half of what this seam used to
    /// assert. `tls` / `ws` / `quic` / `udp` were refused here because
    /// `accept_loop::dial_face` bypassed [`dial_locator`] and opened a raw
    /// `TcpStream`; the loop dispatches on scheme now, so a mesh dial target of
    /// any IP-family scheme resolves — and the SCHEME reaches the loop, which is
    /// the whole point (a target flattened to a `SocketAddr` could only be TCP).
    #[tokio::test]
    async fn mesh_dial_target_now_carries_every_ip_scheme() {
        for (target, proto) in [
            ("tls/127.0.0.1:7447", Proto::Tls),
            ("ws/127.0.0.1:7447", Proto::Ws),
            ("quic/127.0.0.1:7447", Proto::Quic),
            ("udp/127.0.0.1:7447", Proto::Udp),
        ] {
            let resolved = resolve_mesh_dial_target(target)
                .await
                .unwrap_or_else(|e| panic!("{target} must now resolve: {e}"));
            let plan =
                ip_plan(mesh_dial_plan(resolved).expect("an IP endpoint has an address identity"));
            assert_eq!(plan.proto, proto);
            assert_eq!(plan.addr, "127.0.0.1:7447".parse().unwrap());
        }
    }

    /// R2900 (`routing-peer`, `routing-router`) — the INVERSE of what this test
    /// asserted until now. The four endpoint shapes with no `SocketAddr` were
    /// refused because the mesh loop's identity was an address; it is a
    /// [`MeshDialKey`] now, so each resolves as configured and gets its own key,
    /// as the pin connects over them in every mode. The expected keys are
    /// written out, so the test cannot pass by collapsing them to one.
    #[tokio::test]
    async fn mesh_dial_target_identifies_the_endpoint_shapes_with_no_address() {
        for (target, key) in [
            (
                "unixsock-stream//tmp/wz.sock",
                MeshDialKey::Unixsock(String::from("/tmp/wz.sock")),
            ),
            (
                "unixpipe//tmp/wz.pipe",
                MeshDialKey::Unixpipe(String::from("/tmp/wz.pipe")),
            ),
            ("vsock/3:7447", MeshDialKey::Vsock { cid: 3, port: 7447 }),
            (
                "serial//dev/ttyUSB0#baudrate=115200",
                MeshDialKey::Serial(String::from("/dev/ttyUSB0")),
            ),
        ] {
            let resolved = resolve_mesh_dial_target(target)
                .await
                .unwrap_or_else(|e| panic!("{target} must now resolve: {e}"));
            let plan = mesh_dial_plan(resolved).expect("every resolved shape has a key");
            assert_eq!(plan.key, key, "{target}");
            assert!(plan.ip_addr().is_none(), "{target} is not an IP endpoint");
        }
    }

    /// The loop's own seam reads the SAME classification the resolver does, so a
    /// caller that hands `FaceSources::dial_targets` a locator directly (the
    /// field is public) gets the identical verdict. Both directions, so the
    /// classifier cannot pass by admitting everything. R2900 — every shape is
    /// admitted with a key but an unresolved name, which alone is refused.
    #[test]
    fn mesh_dial_plan_admits_every_endpoint_but_an_unresolved_name() {
        for admitted in [
            "tcp/127.0.0.1:7447",
            "udp/127.0.0.1:7447",
            "tls/127.0.0.1:7447",
            "ws/127.0.0.1:7447",
            "quic/127.0.0.1:7447",
            "quic-datagram/127.0.0.1:7447",
        ] {
            let locator = parse_any_locator(admitted).expect("parses");
            let plan = ip_plan(mesh_dial_plan(locator).unwrap_or_else(|l| {
                panic!("{admitted} must be mesh-dialable, got {l:?}");
            }));
            assert_eq!(plan.addr, "127.0.0.1:7447".parse().unwrap());
        }
        for admitted in [
            "unixsock-stream//tmp/wz.sock",
            "unixpipe//tmp/wz.pipe",
            "vsock/3:7447",
            "serial//dev/ttyUSB0#baudrate=115200",
        ] {
            let locator = parse_any_locator(admitted).expect("parses");
            assert!(
                mesh_dial_plan(locator).is_ok_and(|p| p.ip_addr().is_none()),
                "{admitted} is mesh-dialable by its own key"
            );
        }
        // An address that exists only after a resolution this synchronous seam
        // does not perform — the loop must never block on a resolver — for every
        // IP-family scheme that can carry a name.
        for refused in [
            "tcp/example.org:7447",
            "udp/example.org:7447",
            "tls/example.org:7447",
            "ws/example.org:7447",
            "quic/example.org:7447",
        ] {
            let locator = parse_any_locator(refused).expect("parses");
            let scheme = locator_scheme(&locator);
            assert!(
                mesh_dial_plan(locator).is_err(),
                "{refused} ({scheme}) is unresolved, so it has no key yet"
            );
        }
    }

    #[tokio::test]
    async fn mesh_dial_target_still_rejects_a_string_that_is_not_an_endpoint() {
        // The widening must not swallow real garbage: a malformed target stays
        // `Malformed`, distinct from the capability arm above.
        match resolve_mesh_dial_target("not-an-endpoint").await {
            Err(DialTargetError::Malformed(_)) => {}
            other => panic!("expected Malformed, got {other:?}"),
        }
    }

    // ── accept-side contract: a udp/tls `--listen` is a typed `Unsupported`
    //    returned BEFORE any bind (no socket) — the same clean extension-point
    //    shape `dial_locator`'s not-yet-wired non-tcp arms carry. `ws` is EXCLUDED
    //    when `transport-link-ws` is on: R311y374 wired the ws acceptor, so a
    //    `ws/…` listen now BINDS + accepts (blocking) — proven by the
    //    `wz_ws_acceptor_zenohd_interop` e2e instead — and asserting "unsupported
    //    before any bind" would hang here. With the backend off, ws is still an
    //    unwired extension point and stays in the list. The TCP accept path is
    //    proven end-to-end by Layer E's ap_demo_round_trip (establish_link's
    //    Acceptor role delegates to accept_endpoint); a port-race-free unit cannot
    //    mirror it because the acceptor owns the bind, hiding the OS-chosen port a
    //    dialing test would need. As each remaining scheme's acceptor lands, drop
    //    it from this list the same feature-aware way.
    #[tokio::test]
    async fn non_tcp_listen_accept_is_unsupported_without_io() {
        // `mut` is used only on the feature-off push arms; silence unused_mut
        // when every acceptor is wired and the list is already complete.
        #[allow(unused_mut)]
        let mut unwired = vec!["tls/127.0.0.1:7447"];
        // R311y381 wired the UDP acceptor (and R311y382 generalized it to a
        // multi-peer demux), so with `transport-link-udp` ON a `udp/…` listen
        // BINDS + accepts (blocking on the first datagram / new src) — asserting
        // "unsupported before any bind" would HANG (or AddrInUse-fail on a busy
        // port), exactly like the `ws` acceptor below. With the backend OFF a
        // `udp/…` listen is still an unwired extension point (`bind_locator`'s
        // cfg-off arm -> `Unsupported`), so it stays in the list there. This
        // mirrors the R311y374 ws exclusion; the udp accept path is proven e2e by
        // `udp_seam_e2e` / `mesh_accept_loop_holds_two_udp_peers` instead.
        #[cfg(not(feature = "transport-link-udp"))]
        unwired.push("udp/127.0.0.1:7447");
        #[cfg(not(feature = "transport-link-ws"))]
        unwired.push("ws/127.0.0.1:7447");
        for s in unwired {
            match accept_endpoint(s, &AcceptConfig::default()).await {
                Err(e) => assert_eq!(
                    e.kind(),
                    io::ErrorKind::Unsupported,
                    "{s} accept should be Unsupported (accept only wired for tcp)"
                ),
                Ok(_) => panic!("{s} must not accept (accept only wired for tcp)"),
            }
        }
    }

    /// CALLER fail-fast slice — pins the BIND-time mesh-capability predicate
    /// ([`BoundListener::supports_mesh_multi_peer`], the twin `run_router`
    /// consults at bind) at the TRUE polarity: a tcp listener is mesh-capable.
    /// The match is wildcard-free, so a NEW `BoundListener` variant forces a
    /// compile-time decision; this pins the value for tcp (a representative
    /// `true`). Since R311y392 the stream + same-host families are mesh-capable —
    /// `boundlistener_unixpipe_is_mesh_capable` pins the once-`false` unixpipe arm at
    /// its new `true` polarity; `boundlistener_quic_is_mesh_capable` (R311y404) pins
    /// quic at its new `true` polarity (was the once-`false` inline-handshake arm).
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn boundlistener_tcp_is_mesh_capable() {
        let l = bind_tcp(
            "127.0.0.1:0".parse().expect("loopback addr"),
            &LinkSocket::NONE,
        )
        .await
        .expect("bind tcp");
        let listener = BoundListener::Tcp(l);
        assert!(
            listener.supports_mesh_multi_peer(),
            "a tcp listener is mesh-capable (N per-peer accepts off one listener)"
        );
    }

    /// R311y392 — the once-`false` unixpipe arm now pins at `true`: the
    /// multi-client acceptor (`bind_unixpipe`, async — it spawns the acceptor task)
    /// makes a unixpipe listener mesh-capable, so `run_router`'s bind-time fail-fast
    /// no longer rejects it. Replaces the retired
    /// `boundlistener_unixpipe_is_not_mesh_capable` (whose FALSE assertion the flip
    /// broke). The `AcceptedLink` twin is pinned by `acceptedlink_unixpipe_*` in
    /// accept_loop.
    #[cfg(all(feature = "transport-link-unixpipe", unix))]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn boundlistener_unixpipe_is_mesh_capable() {
        use crate::unixpipe_pipeline::bind_unixpipe;
        let base = std::env::temp_dir()
            .join(format!("wz-boundlistener-cap-{}", std::process::id()))
            .to_string_lossy()
            .into_owned();
        let acc = bind_unixpipe(&base, None)
            .await
            .expect("bind the unixpipe acceptor");
        let listener = BoundListener::Unixpipe(acc);
        assert!(
            listener.supports_mesh_multi_peer(),
            "a unixpipe listener is mesh-capable (multi-client acceptor, R311y392)"
        );
        drop(listener);
    }

    /// R311y404 — the once-`false` quic arm now pins at `true`: the
    /// deferred-handshake split (`accept_raw` does only the cheap
    /// `accept_quic_incoming` arrival; the crypto + first bidi stream defer to
    /// `AcceptedLink::handshake` in the spawned open future) moves the slow crypto off
    /// the accept loop's `select!`, so a quic endpoint holds N per-peer faces and its
    /// bind-time predicate is mesh-capable. Replaces the retired
    /// `boundlistener_quic_is_not_mesh_capable` (whose FALSE assertion the flip broke).
    /// The `AcceptedLink::Quic` twin's `true` is compiler-forced (the wildcard-free
    /// match); the end-to-end N-faces property is proven by
    /// `mesh_accept_loop_holds_two_quic_peers` in accept_loop.
    #[cfg(feature = "transport-link-quic")]
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn boundlistener_quic_is_mesh_capable() {
        use wz_runtime_tokio_test_support::localhost_cert_key_pem;
        let (cert_pem, key_pem) = localhost_cert_key_pem();
        let server_config = crate::quic_config::quic_server_config_from_pem(
            cert_pem.as_bytes(),
            key_pem.as_bytes(),
            None,
        )
        .expect("build quic server config");
        let ep = crate::quic_pipeline::bind_quic(
            "127.0.0.1:0".parse().expect("loopback addr"),
            server_config,
            &LinkSocket::NONE,
        )
        .await
        .expect("bind quic endpoint");
        let listener = BoundListener::Quic(ep, false);
        assert!(
            listener.supports_mesh_multi_peer(),
            "a quic listener is mesh-capable (deferred-handshake split, R311y404)"
        );
        drop(listener);
    }

    /// R311y408 — the quic-DATAGRAM twin of `boundlistener_quic_is_mesh_capable`:
    /// pins the BIND-time predicate `BoundListener::QuicDatagram(_, _) => true` at its
    /// `true` polarity. The wildcard-free match compiler-forces the arm to EXIST but
    /// not its VALUE, so a wrong `false` would make `run_router`/`run_peer`'s
    /// bind-time mesh fail-fast wrongly reject a `--router quic-datagram/` bind with
    /// no other test catching it (the sibling-asymmetry the tcp/unixpipe/quic pins
    /// close). The `AcceptedLink::QuicDatagram` twin's `true` — consulted by the
    /// accept loop's `Step::Accepted` backstop — is pinned separately by
    /// `mesh_accept_loop_holds_two_quic_datagram_peers` in accept_loop.
    #[cfg(feature = "transport-link-quic-datagram")]
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn boundlistener_quic_datagram_is_mesh_capable() {
        use wz_runtime_tokio_test_support::localhost_cert_key_pem;
        let (cert_pem, key_pem) = localhost_cert_key_pem();
        let server_config = crate::quic_config::quic_server_config_from_pem(
            cert_pem.as_bytes(),
            key_pem.as_bytes(),
            None,
        )
        .expect("build quic server config");
        let ep = crate::quic_datagram_pipeline::bind_quic_datagram(
            "127.0.0.1:0".parse().expect("loopback addr"),
            server_config,
            &LinkSocket::NONE,
        )
        .await
        .expect("bind quic-datagram endpoint");
        let listener = BoundListener::QuicDatagram(ep, false);
        assert!(
            listener.supports_mesh_multi_peer(),
            "a quic-datagram listener is mesh-capable (deferred-handshake split, R311y408)"
        );
        drop(listener);
    }

    // ── R311y470 — the ADVERTISED locator must be one a FOREIGN peer can dial.
    //
    // `transport_name()` is a LOG word and is pinned as such (`unixsock_e2e.rs`
    // asserts `"unixsock"`). Reusing it as the locator SCHEME diverged twice:
    // wz emitted `unixsock/<path>`, which is not even its OWN scheme
    // (`UNIXSOCK_SCHEME = "unixsock-stream"`, matching zenoh's
    // `UNIXSOCKSTREAM_LOCATOR_PREFIX`), and `quic-datagram/<addr>`, a spelling
    // zenoh has no prefix for — it gives BOTH quic links the `"quic"` scheme and
    // separates them by `rel` (`io/zenoh-link/src/lib.rs:165-171`), so an
    // unknown scheme lands on its `_ => bail!("Unicast not supported")` arm
    // (:183). These strings are FLOODED to peers via `set_self_locators` ->
    // the forwarder -> the neighbour graph, so they are a wire surface.

    #[cfg(all(feature = "transport-link-unixsock", unix))]
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn advertised_unixsock_locator_uses_the_zenoh_scheme_and_parses_back() {
        let path = std::env::temp_dir()
            .join(format!("wz-adv-{}.sock", std::process::id()))
            .display()
            .to_string();
        let _ = std::fs::remove_file(&path);
        let listener = bind_endpoint(&format!("unixsock-stream/{path}"))
            .await
            .expect("bind a unixsock listener");
        let advertised = listener.advertised_locator(
            &listener
                .local_addr_display()
                .expect("a bound unixsock listener has a path"),
        );
        assert_eq!(
            advertised,
            format!("unixsock-stream/{path}"),
            "the advertised scheme is zenoh's UNIXSOCKSTREAM_LOCATOR_PREFIX, not the log word"
        );
        // The sharper half: it must PARSE BACK. `unixsock/<path>` does not —
        // wz's own leaf rejects it NotUnixsockScheme — so this arm alone shows
        // the pre-R311y470 string was undialable even wz-to-wz.
        assert_eq!(
            parse_any_locator(&advertised),
            Ok(AnyLocator::Unixsock(
                wz_session_core::locator::UnixsockEndpoint { path, qos: None }
            )),
        );
        drop(listener);
    }

    #[cfg(feature = "transport-link-quic-datagram")]
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn advertised_quic_datagram_locator_uses_zenoh_quic_scheme_and_rel_metadata() {
        use wz_runtime_tokio_test_support::localhost_cert_key_pem;
        let (cert_pem, key_pem) = localhost_cert_key_pem();
        let server_config = crate::quic_config::quic_server_config_from_pem(
            cert_pem.as_bytes(),
            key_pem.as_bytes(),
            None,
        )
        .expect("build quic server config");
        let ep = crate::quic_datagram_pipeline::bind_quic_datagram(
            "127.0.0.1:0".parse().expect("loopback addr"),
            server_config,
            &LinkSocket::NONE,
        )
        .await
        .expect("bind quic-datagram endpoint");
        let listener = BoundListener::QuicDatagram(ep, false);
        let addr = listener
            .local_addr_display()
            .expect("a bound quic-datagram listener has an address");
        let advertised = listener.advertised_locator(&addr);
        assert_eq!(
            advertised,
            format!("quic/{addr}?rel=0"),
            "zenoh has no `quic-datagram` prefix — both its QUIC links are `quic` and \
             `rel=0` is what selects the datagram one"
        );
        // Round-trip: the zenoh-canonical spelling must still come back as the
        // DATAGRAM proto on the wz side. That only holds because R311y469 taught
        // the IP leaf to honour `rel`, so this pins the two rounds together.
        assert!(
            matches!(
                parse_any_locator(&advertised),
                Ok(AnyLocator::Ip(ref p)) if p.proto == Proto::QuicDatagram
            ),
            "the advertised quic-datagram locator must parse back as QuicDatagram"
        );
        drop(listener);
    }

    /// R2455 (open-debt item 695) — the invariant that stops a spawned drive
    /// from sealing its own writer, in the two halves it actually rests on.
    ///
    /// ⓐ [`OpenedSession`] DECLARES `Drop`. ⓑ Declaring it is what makes a
    /// `move` closure capture the WHOLE value instead of the fields its body
    /// names. ⓐ is a fact about this tree, ⓑ a fact about the compiler, and the
    /// liveness token rides into a `tokio::spawn` only while both hold.
    ///
    /// The end-to-end witnesses are `session_multilink_e2e` (Layer C1ba) and
    /// `session_multilink_deploy_e2e` (Layer C1bn) — which is the problem: both
    /// went red the day R2367 (`249dc6d2`) made a dropped handle SEAL its queue,
    /// and stayed red because hosted C1ba sat behind a fail-fast that never
    /// reached it and the C1bn leg is `lane`-scoped, so the pre-push hook never
    /// ran it either. This test runs in the DEFAULT build, where the changed-crate
    /// `cargo test -p wz-runtime-tokio` is what fails.
    #[test]
    fn a_move_closure_carries_the_liveness_token_it_does_not_name() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        // ⓐ. A `T: Drop` bound is satisfied ONLY by an explicit impl, which is
        // the question here; `drop_bounds`' usual advice, `mem::needs_drop`, is
        // true for anything holding a droppable field, and a FIELD's `Drop` is
        // exactly what does not change capture.
        #[allow(drop_bounds)]
        fn declares_drop<T: Drop>() {}
        declares_drop::<OpenedSession>();

        // ⓑ, with both arms — the property IS the difference between them.
        struct Token(Arc<AtomicBool>);
        impl Drop for Token {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        // The two shapes of `OpenedSession`: a field the spawned body names, and
        // a liveness token it does not.
        struct Loose {
            named: String,
            _token: Token,
        }
        struct Whole {
            named: String,
            _token: Token,
        }
        impl Drop for Whole {
            fn drop(&mut self) {}
        }
        // Taking the value BY VALUE and returning the closure is the real shape
        // (`spawn_drive(opened)`): whatever the closure did not capture dies
        // when this returns, which is what made the session vanish "microseconds
        // after Established" with nothing in the source reading like a close.
        // The body READS its field the way a drive loop does (`&mut
        // opened.inbound`) rather than moving it out — which is also the only
        // form the `Drop` arm admits, since moving a field out of a `Drop` type
        // is the `E0509` this repair leans on.
        fn spawn_like_loose(p: Loose) -> impl FnOnce() -> usize {
            move || p.named.len()
        }
        fn spawn_like_whole(p: Whole) -> impl FnOnce() -> usize {
            move || p.named.len()
        }

        let loose_sealed = Arc::new(AtomicBool::new(false));
        let whole_sealed = Arc::new(AtomicBool::new(false));
        let loose = spawn_like_loose(Loose {
            named: "inbound".to_string(),
            _token: Token(loose_sealed.clone()),
        });
        let whole = spawn_like_whole(Whole {
            named: "inbound".to_string(),
            _token: Token(whole_sealed.clone()),
        });

        assert!(
            loose_sealed.load(Ordering::SeqCst),
            "ANTI-VACUITY: with no `Drop` impl the closure took `named` alone \
             and the token is ALREADY gone — that is the trap, and if this arm \
             stops reproducing it the other one is measuring nothing"
        );
        assert!(
            !whole_sealed.load(Ordering::SeqCst),
            "with a `Drop` impl the closure captured the WHOLE value, so the \
             token is still alive — the rule `OpenedSession` rests on"
        );
        assert_eq!(loose(), 7, "both closures still do their own work");
        assert_eq!(whole(), 7);
        assert!(
            whole_sealed.load(Ordering::SeqCst),
            "and the token dies WITH the closure, not before it — a session \
             outlives its drive by exactly nothing"
        );
    }

    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a socket, which the interpreter refuses with its isolation on"
    )]
    async fn advertised_tcp_locator_is_scheme_plus_address() {
        // CONTROL: the 7 variants whose log word already IS their zenoh scheme
        // must be untouched by the two special arms.
        let listener = bind_endpoint("tcp/127.0.0.1:0")
            .await
            .expect("bind a tcp listener");
        let addr = listener.local_addr_display().expect("tcp listener addr");
        assert_eq!(listener.advertised_locator(&addr), format!("tcp/{addr}"));
        assert!(matches!(
            parse_any_locator(&listener.advertised_locator(&addr)),
            Ok(AnyLocator::Ip(_))
        ));
        drop(listener);
    }

    /// R2603 (open-debt 727) — a quic dial with NEITHER a locator tail NOR an
    /// ambient config builds a public-roots client config instead of refusing.
    ///
    /// This is the layer the fix would have missed by stopping at the builders:
    /// a plain `quic/host:port` dial against a default `DialConfig` never
    /// reaches `quic_client_config_from_pem` at all — it reaches HERE, where
    /// the answer used to be a typed `Unsupported` on the premise that with no
    /// configured CA there was nothing to verify a peer against. zenoh dials
    /// such a peer, so wz now does too.
    #[cfg(feature = "transport-link-quic")]
    #[tokio::test]
    async fn a_quic_dial_with_no_material_anywhere_uses_the_public_roots() {
        let config =
            super::quic_dial_client_config(&wz_session_core::locator::LinkTlsMaterial::NONE, None)
                .await
                .expect(
                    "a quic dial with no locator tail and no ambient config must build \
             against the public WebPKI roots, not report Unsupported",
                );
        assert_eq!(
            config.alpn_protocols,
            crate::quic_config::alpn_offer(wz_session_core::locator::QuicStreams::DEFAULT),
            "the fallback config must be a real QUIC client config, ALPN included"
        );
    }
}
