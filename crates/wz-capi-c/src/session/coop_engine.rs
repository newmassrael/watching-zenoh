// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine's half of the session (`os-host`): the handle a session opens as, over
//! the host's sockets, and its open.
//!
//! The config is read into the plan by the door the engines share (`super::plan_of`), for what
//! this library carries over this engine (`Build`), and made into the engine's config
//! by its factory (`PlannedOpen`) with the choices that are zenoh-c's. The session is opened on
//! the host's sockets and clock, and its read task starts with the open, as zenoh-c's runtime
//! drives a session from its open.

use wz_capi_coop::arena::{ArenaRefused, HostPages};
use wz_capi_coop::open_plan::{CoopBuild, CoopChoices, PlanNotOpened, PlannedOpen};
use wz_capi_coop::{ComposedLinks, CoopDrive, LeaseBesideRead, LeaseTask, OpenError, Session};
use wz_open_plan::open_plan::{EngineBuild, EngineCarries, OpenPlan, OpenRefusal};
use wz_open_plan::session_defaults::SessionDefaults;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::session_init_params::TxQueueConf;

use super::{library_carries, plan_of, refusal_code, take_config};

// The session's own admin space, `@/<zid>/session/**`, which every session declares where its
// own gets reach its queryables: it answers those alone.
#[cfg(all(feature = "queryable", feature = "local-queryable"))]
mod session_admin;
use crate::abi::{z_moved_config_t, z_owned_session_t, Handle};
use crate::config::ConfigState;
use crate::result::{ZResult, Z_EINVAL, Z_ENETWORK, Z_OK};

/// What the host gives the engine: its sockets as the session's links, the clock that times them
/// and the random source a zid is minted from. `tcp/` links, `udp/` ones to dial where the build
/// dials them (`link-udp`), `tls/` and `ws/` ones over the same streams where the build has them,
/// `quic/` ones over its UDP sockets where the build has them (`transport_quic`),
/// on a POSIX host `unixsock-stream/` ones where the build has them (`transport_unixsock-stream`),
/// and on Linux `vsock/` ones (`transport_vsock`). They are `wz-runtime-posix`'s by the names it
/// gives them on either host (`wz_runtime_posix::host`): a POSIX host's sockets, clock and kernel
/// random source, or Winsock's, the performance counter and the system's generator.
mod host {
    /// The host's sockets as the engine makes its links of them: without its datagram links in a
    /// build that dials no `udp/`, which refuses such an endpoint by its scheme.
    #[cfg(feature = "link-udp")]
    type Made = wz_runtime_posix::host::Links;
    #[cfg(not(feature = "link-udp"))]
    type Made = wz_runtime_posix::host::StreamLinks;
    pub(super) type Clock = wz_runtime_posix::host::Clock;
    pub(super) type Entropy = wz_runtime_posix::host::Entropy;
    /// The host's datagram socket a scout asks and listens on.
    #[cfg(any(feature = "scout", feature = "multicast-transport"))]
    pub(super) type Multicast = wz_runtime_posix::host::UdpSocket;
    /// [`Made`], counted as the engine's sessions count the parts of a link, and drawing from the
    /// host's source.
    #[cfg(feature = "link-udp")]
    pub(super) type Counted = <wz_runtime_posix::host::Links<wz_capi_coop::LinkCount> as wz_capi_coop::ComposedLinks>::Drawing<Entropy>;
    #[cfg(not(feature = "link-udp"))]
    pub(super) type Counted = <wz_runtime_posix::host::StreamLinks<wz_capi_coop::LinkCount> as wz_capi_coop::ComposedLinks>::Drawing<Entropy>;
    /// The host's `tcp/` dial, which a `tls/` link's secure channel runs over too.
    pub(super) type TcpDial = wz_runtime_posix::host::TcpDial;
    /// [`Counted`], joining the UDP multicast groups a session listens on where the build joins
    /// them (`multicast-transport`), under the session's two link policies; without it a listened
    /// group is refused at the open.
    #[cfg(feature = "multicast-transport")]
    pub(super) type Joined = <Counted as wz_capi_coop::ComposedLinks>::WithGroups<
        wz_capi_coop::host_group::HostGroups<Multicast>,
    >;
    #[cfg(not(feature = "multicast-transport"))]
    pub(super) type Joined = Counted;

    /// The links `S` with links over the host's Unix-domain stream sockets beside them, which
    /// `unixsock-stream/` locators are dialled and listened on with.
    #[cfg(all(feature = "transport_unixsock-stream", not(windows)))]
    pub(super) type WithUnixsock<S> =
        wz_runtime_posix::unixsock::PosixUnixsockLinks<S, wz_capi_coop::LinkCount>;
    /// The links `S` with links over the host's vsock sockets beside them, which `vsock/`
    /// locators are dialled and listened on with.
    #[cfg(all(feature = "transport_vsock", target_os = "linux"))]
    pub(super) type WithVsock<S> =
        wz_runtime_posix::vsock::PosixVsockLinks<S, wz_capi_coop::LinkCount>;
    /// The socket a link of another family than IP's holds (`unixsock-stream/`, `vsock/`), one
    /// type for every family, in the place of the links it wraps.
    #[cfg(any(
        all(feature = "transport_unixsock-stream", not(windows)),
        all(feature = "transport_vsock", target_os = "linux")
    ))]
    pub(super) type SockStream = wz_runtime_posix::sock_stream::PosixSockStream;

    /// Links bound on every IPv4 interface of the host, counted as the engine's sessions count the
    /// parts of a link, each `tcp/` socket given `layer` where its endpoint states no buffer, and
    /// joining the session's groups under `policy` where the build joins them; a dial to an IPv6
    /// locator binds the unspecified IPv6 address, so both families are reached.
    pub(super) fn links(
        policy: &wz_session_core::policy::SessionPolicy,
        layer: wz_session_core::locator_grammar::StreamBuffers,
    ) -> Joined {
        let counted = Made::new(core::net::Ipv4Addr::UNSPECIFIED, tcp_dial(policy, layer))
            .binding_interfaces(policy.udp_interface_bind())
            .counted_by::<wz_capi_coop::LinkCount>()
            .drawing::<Entropy>();
        #[cfg(feature = "multicast-transport")]
        let counted = counted
            .with_groups(wz_capi_coop::host_group::HostGroups::<Multicast>::of_policy(policy));
        #[cfg(not(feature = "multicast-transport"))]
        let _ = policy;
        counted
    }

    /// The host's `tcp/` dial, each socket given `layer` where its endpoint states no buffer and
    /// kept alive, with each port it listens on, as `policy`'s `tcp-keepalive` states.
    pub(super) fn tcp_dial(
        policy: &wz_session_core::policy::SessionPolicy,
        layer: wz_session_core::locator_grammar::StreamBuffers,
    ) -> TcpDial {
        wz_runtime_posix::host::TcpDial::of_layer(layer).keeping_alive(policy.tcp_keepalive())
    }

    /// `links`, and links over the host's Unix-domain stream sockets beside them, each listener
    /// holding its path as zenoh's holds it.
    #[cfg(all(feature = "transport_unixsock-stream", not(windows)))]
    pub(super) fn with_unixsock<S>(links: S) -> WithUnixsock<S> {
        wz_runtime_posix::unixsock::PosixUnixsockLinks::<()>::new(
            (),
            wz_runtime_posix::unixsock::PosixUnixsockOpen,
        )
        .counted_by::<wz_capi_coop::LinkCount, S>(links)
    }

    /// `links`, and links over the host's vsock sockets beside them, which `vsock/` locators are
    /// dialled and listened on with.
    #[cfg(all(feature = "transport_vsock", target_os = "linux"))]
    pub(super) fn with_vsock<S>(links: S) -> WithVsock<S> {
        wz_runtime_posix::vsock::PosixVsockLinks::<()>::new(
            (),
            wz_runtime_posix::vsock::PosixVsockOpen,
        )
        .counted_by::<wz_capi_coop::LinkCount, S>(links)
    }

    /// The links `S` with WebSocket links over the host's TCP beside them, which `ws/` locators
    /// are dialled and listened on with.
    #[cfg(feature = "transport_ws")]
    pub(super) type WithWs<S> = wz_runtime_posix::host::WsLinks<S, wz_capi_coop::LinkCount>;

    /// `links`, and WebSocket links over the host's TCP beside them, whose listeners answer as
    /// many opening requests at once as `handshakes`, the session's `accept_pending`, and whose
    /// connections and ports are kept alive as `policy`'s `tcp-keepalive` states.
    #[cfg(feature = "transport_ws")]
    pub(super) fn with_ws<S>(
        links: S,
        handshakes: usize,
        policy: &wz_session_core::policy::SessionPolicy,
    ) -> WithWs<S> {
        wz_runtime_posix::host::WsLinks::<()>::new(
            (),
            wz_runtime_posix::host::WsOpen::DEFAULT.keeping_alive(policy.tcp_keepalive()),
            handshakes,
        )
        .counted_by::<wz_capi_coop::LinkCount, S>(links)
    }

    /// The links `S` with `quic/` links over the host's UDP sockets beside them: QUIC
    /// connections under the TLS the session's config states.
    #[cfg(feature = "transport_quic")]
    pub(super) type WithQuic<S> = wz_capi_coop::quic::QuicLinks<
        S,
        wz_capi_coop::quic::QuicHost<wz_runtime_posix::host::UdpSocket>,
        wz_capi_coop::LinkCount,
    >;

    /// The connection a `quic/` link of [`WithQuic`] holds, in the place of the links it wraps.
    #[cfg(feature = "transport_quic")]
    pub(super) type QuicStream =
        wz_capi_coop::quic::QuicConnection<wz_runtime_posix::host::UdpSocket>;

    /// `links`, and `quic/` links over the host's UDP sockets beside them, dialled and listened
    /// on under `tls`.
    #[cfg(feature = "transport_quic")]
    pub(super) fn with_quic<S>(links: S, tls: wz_capi_coop::quic::QuicTls) -> WithQuic<S> {
        wz_capi_coop::quic::QuicLinks::new((), wz_capi_coop::quic::QuicHost::new((), tls))
            .counted_by::<wz_capi_coop::LinkCount, S>(links)
    }

    pub(super) fn clock() -> Clock {
        wz_runtime_posix::host::Clock
    }

    pub(super) fn entropy() -> Entropy {
        wz_runtime_posix::host::Entropy
    }
}

/// This library over this engine, as a plan is read for it: the engine's carriage, with the roles
/// the library's own features state, and with links that read the certificate material where each
/// is made, from what the plan kept unread (`open_planned`), where the build has a `tls/` or a
/// `quic/` link, as zenoh-c's links read it.
pub(crate) enum Build {}

impl EngineBuild for Build {
    const CARRIES: EngineCarries = EngineCarries {
        tls_at_link: cfg!(any(feature = "transport_tls", feature = "transport_quic")),
        ..library_carries(CoopBuild::CARRIES)
    };
}

/// The secure listeners this build's links carry, which the material read at the link
/// (`wz_capi_coop::secure_material::material_of`) reads a listener's half for.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
const CARRIED_SECURE: &[wz_capi_coop::secure_material::Secure] =
    if cfg!(all(feature = "transport_tls", feature = "transport_quic")) {
        &[
            wz_capi_coop::secure_material::Secure::Tls,
            wz_capi_coop::secure_material::Secure::Quic,
        ]
    } else if cfg!(feature = "transport_tls") {
        &[wz_capi_coop::secure_material::Secure::Tls]
    } else {
        &[wz_capi_coop::secure_material::Secure::Quic]
    };

/// What this ABI's session applies itself of the keys only a session applies, for
/// [`wz_open_plan::open_plan::session_key_state`]: the QoS `qos/publication` gives its
/// publications, always ([`SessionHandle`]'s `defaults`); shared memory on the shared-memory arm,
/// where its open makes the subsystem when asked; and, where it also holds the session's provider
/// (that arm with the unstable API), the copy of a large put, query value and reply
/// (`crate::shm::Promotion`), so that the list of messages a copy is made for is acted on whole
/// there. It hosts no plugin.
#[cfg(feature = "config-surface")]
pub(crate) const SESSION_REACH: wz_open_plan::open_plan::SessionReach =
    wz_open_plan::open_plan::SessionReach {
        publication_qos: true,
        shared_memory: cfg!(feature = "zenoh-c-shared-memory"),
        promotion: if cfg!(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        )) {
            wz_open_plan::session_defaults::PromotedMessages::ALL
        } else {
            wz_open_plan::session_defaults::PromotedMessages::NONE
        },
        plugin_host: false,
        plugin_loader: false,
    };

/// The link schemes a session of this build opens a link of: those the host's links carry, as
/// their stack states it (`IpLinks::carries`), and `ws`, `quic`, `serial` and `unixpipe` where the stacks
/// wrapping them are composed (`Links`), so the list moves with the links the build gives the engine and is spelled
/// nowhere else.
#[cfg(feature = "config-verdict")]
pub(crate) fn link_schemes() -> &'static [&'static str] {
    use wz_capi_coop::LinkProto;
    use wz_open_plan::zenoh_config::ZENOH_LINK_PROTOCOLS;
    // Stock zenoh's schemes hold every one a build carries, so their count is the list's room.
    type Schemes = ([&'static str; ZENOH_LINK_PROTOCOLS.len()], usize);
    static SCHEMES: wz_host_sync::OnceLock<Schemes> = wz_host_sync::OnceLock::new();
    let (schemes, carried) = SCHEMES.get_or_init(|| {
        let carried = [LinkProto::Tcp, LinkProto::Udp, LinkProto::Tls]
            .into_iter()
            .filter(|proto| SecuredLinks::carries(*proto))
            .map(LinkProto::scheme);
        #[cfg(feature = "transport_ws")]
        let carried = carried.chain([wz_session_core::link::LinkKind::Ws.scheme()]);
        // So do the QUIC connections, whose one scheme names the link of datagrams too.
        #[cfg(feature = "transport_quic")]
        let carried = carried.chain([wz_session_core::link::LinkKind::Quic.scheme()]);
        // The Unix-domain stream links stand beside the host's sockets where the build has them.
        #[cfg(all(feature = "transport_unixsock-stream", not(windows)))]
        let carried = carried.chain([wz_session_core::endpoint::Scheme::UnixsockStream.as_str()]);
        #[cfg(feature = "transport_serial")]
        let carried = carried.chain([wz_session_core::link::LinkKind::Serial.scheme()]);
        #[cfg(all(feature = "transport_unixpipe", unix))]
        let carried = carried.chain([wz_session_core::link::LinkKind::Unixpipe.scheme()]);
        // So do the vsock links, on Linux, where the host has the family.
        #[cfg(all(feature = "transport_vsock", target_os = "linux"))]
        let carried = carried.chain([wz_session_core::endpoint::Scheme::Vsock.as_str()]);
        let mut schemes = [""; ZENOH_LINK_PROTOCOLS.len()];
        let mut held = 0;
        for (slot, scheme) in schemes.iter_mut().zip(carried) {
            *slot = scheme;
            held += 1;
        }
        (schemes, held)
    });
    schemes.get(..*carried).unwrap_or_default()
}

/// The host's links, whose `tls/` links run over a secure channel on the host's streams where the
/// build has one, made of the certificate material the config names (`open_config`).
#[cfg(feature = "transport_tls")]
type SecuredLinks = <host::Joined as ComposedLinks>::WithTls<
    wz_capi_coop::tls::HostTls<host::TcpDial, SessionClock>,
>;
#[cfg(not(feature = "transport_tls"))]
type SecuredLinks = host::Joined;

/// The place of the host's sockets, and of the line a `serial/` link holds beside them where the
/// build has serial links (`transport_serial`). A `ws/` link runs over the host's own TCP stream,
/// which that place holds already.
#[cfg(feature = "transport_serial")]
type TtyPlace = wz_capi_coop::host_serial::SerialPlace<<SecuredLinks as ComposedLinks>::Place>;
#[cfg(not(feature = "transport_serial"))]
type TtyPlace = <SecuredLinks as ComposedLinks>::Place;

/// [`TtyPlace`], and the two FIFOs a `unixpipe/` link holds beside it where the build opens them
/// (`transport_unixpipe` on a Unix host).
#[cfg(all(feature = "transport_unixpipe", unix))]
type PipePlace = wz_capi_coop::host_unixpipe::PipePlace<TtyPlace>;
#[cfg(not(all(feature = "transport_unixpipe", unix)))]
type PipePlace = TtyPlace;

/// [`PipePlace`], and the socket a link of another family holds beside it where the build has
/// those links (`unixsock-stream/` on a POSIX host, `vsock/` on Linux), one type for every
/// family.
#[cfg(any(
    all(feature = "transport_unixsock-stream", not(windows)),
    all(feature = "transport_vsock", target_os = "linux")
))]
type FamPlace = wz_capi_coop::OneOf<PipePlace, wz_capi_coop::OneStream<host::SockStream>>;
#[cfg(not(any(
    all(feature = "transport_unixsock-stream", not(windows)),
    all(feature = "transport_vsock", target_os = "linux")
)))]
type FamPlace = PipePlace;

/// [`FamPlace`], and the connection a `quic/` link holds beside it where the build has QUIC links
/// (`transport_quic`): every stream the stacks wrapping the host's links place, so a link of any
/// of them is one body.
#[cfg(feature = "transport_quic")]
type WrappedPlace = wz_capi_coop::OneOf<FamPlace, wz_capi_coop::OneStream<host::QuicStream>>;
#[cfg(not(feature = "transport_quic"))]
type WrappedPlace = FamPlace;

/// The place every link of the build holds its socket in: [`WrappedPlace`], and with
/// `app-transport` the sockets of the program's transport beside it, so a stream link and a
/// datagram link are each one body whichever stack opened it, and the two stacks hand their
/// session links of one type (`EitherLinks`).
#[cfg(feature = "app-transport")]
type Place = wz_capi_coop::OneOf<WrappedPlace, wz_capi_coop::app_link::AppSockets>;
#[cfg(not(feature = "app-transport"))]
type Place = WrappedPlace;

/// The host's links as the sessions read them, every link of their stack one type, placed in
/// [`Place`]: a line, a FIFO pair, a socket of another family or a QUIC connection is one of their
/// stream links where the build has them.
type ClosedLinks = <<SecuredLinks as ComposedLinks>::Closed as ComposedLinks>::PlacedIn<Place>;

/// [`ClosedLinks`], and WebSocket links over the host's TCP beside them where the build has them
/// (`transport_ws`), placed by that stack as its own stream links.
#[cfg(feature = "transport_ws")]
type NetLinks = host::WithWs<ClosedLinks>;
#[cfg(not(feature = "transport_ws"))]
type NetLinks = ClosedLinks;

/// [`NetLinks`], and links over the host's serial lines beside them where the build has them
/// (`transport_serial`): ttys on a POSIX host, COM ports on Windows.
#[cfg(feature = "transport_serial")]
type TtyLinks = wz_capi_coop::host_serial::WithSerial<NetLinks>;
#[cfg(not(feature = "transport_serial"))]
type TtyLinks = NetLinks;

/// [`TtyLinks`], and links over the host's Unix-domain stream sockets beside them where the build
/// has them on a POSIX host (`transport_unixsock-stream`).
#[cfg(all(feature = "transport_unixsock-stream", not(windows)))]
type SockLinks = host::WithUnixsock<TtyLinks>;
#[cfg(not(all(feature = "transport_unixsock-stream", not(windows))))]
type SockLinks = TtyLinks;

/// [`SockLinks`], and links over the host's vsock sockets beside them where the build has them on
/// Linux (`transport_vsock`).
#[cfg(all(feature = "transport_vsock", target_os = "linux"))]
type FamLinks = host::WithVsock<SockLinks>;
#[cfg(not(all(feature = "transport_vsock", target_os = "linux")))]
type FamLinks = SockLinks;

/// [`FamLinks`], and links over the host's named FIFOs beside them where the build has them
/// (`transport_unixpipe`). On a host with no named FIFO (Windows) the feature is inert, as
/// upstream's unixpipe link is.
#[cfg(all(feature = "transport_unixpipe", unix))]
type PipeLinks = wz_capi_coop::host_unixpipe::WithUnixpipe<FamLinks>;
#[cfg(not(all(feature = "transport_unixpipe", unix)))]
type PipeLinks = FamLinks;

/// The links a session of this ABI reads over the host, as the engine composes the host's:
/// [`PipeLinks`], and `quic/` links over the host's UDP sockets beside them where the build has
/// them (`transport_quic`), under the TLS the config's `transport/link/tls` material makes.
#[cfg(feature = "transport_quic")]
type HostLinks = host::WithQuic<PipeLinks>;
#[cfg(not(feature = "transport_quic"))]
type HostLinks = PipeLinks;

/// The program's transport as a session's links (`wz_capi_c_config_transport`), counted as the
/// engine's sessions count a link's parts.
#[cfg(feature = "app-transport")]
type AppLinks = wz_capi_coop::app_link::AppLinks<wz_capi_coop::LinkCount, Place, host::Entropy>;

/// The links a session of this ABI reads: the host's, or with `app-transport` whichever of the
/// host's and the program's transport the config chose. One type either way, so the engine over
/// them is built once and reached as its own type, with no table of its functions.
#[cfg(feature = "app-transport")]
type Links = wz_capi_coop::either_links::EitherLinks<HostLinks, AppLinks>;
#[cfg(not(feature = "app-transport"))]
type Links = HostLinks;

/// The engine a session's doors reach it through, as the port's `SessionApi`: the cooperative
/// engine itself, each call to it resolved when the build is made, so no table of its functions is
/// made and the operations the build never calls are not linked.
pub(crate) type Engine = Session<Links, SessionClock>;

/// The clock every timer of a session reads: the host's, or the time base its config names
/// (`wz_capi_c_config_time_base`), which moves only when the program's time does.
type SessionClock = wz_capi_coop::session_time::SessionClock<host::Clock>;

/// A count of the session's engine: what an entity declared on the session holds, so the engine
/// and the arena it lies in stand while the entity does.
pub(crate) type EngineHold = wz_capi_coop::EngineHold<Engine>;

/// The longest the read task waits for a link to have something to read before it steps the
/// session, in milliseconds: it returns as soon as something is there, so the bound paces only
/// the steps of a session with nothing to read. zenoh-c states no such wait (its runtime is
/// woken by its links and timers); this is the cooperative engine's own, the one its tests and
/// zenoh-pico's socket timeout run with.
const READ_WAIT_MS: u32 = 100;

/// What the slot of a session holds: the engine's drive of the session, which closes it when it
/// is dropped.
pub(crate) struct SessionHandle {
    /// The thread the session autoconnects on for its life (`peer-scouting`): declared before
    /// the drive, so the thread, which holds the engine, ends before the drive lets the session go.
    #[cfg(feature = "peer-scouting")]
    _connecting: Option<scouted::Connecting>,
    /// The session's keep-alives, sent beside its read; stopped before the drive, which is
    /// dropped after it, closes the session. `None` for a session whose read sends them.
    lease: Option<LeaseTask>,
    drive: CoopDrive<Links, SessionClock>,
    /// The drive thread of a session the application drives (`wz_capi_c_config_drive`), `None`
    /// for one its read task drives. After the drive, so the transport's binding is let go of once
    /// the session is closed.
    #[cfg(feature = "config-drive")]
    drive_thread: Option<crate::drive_mode::DriveThread>,
    /// What the session applies itself above its links, as its open compiled it from the
    /// configuration: the QoS `qos/publication` gives each key.
    defaults: SessionDefaults,
    /// The policies the session runs under, as its open resolved them, which the engine was
    /// opened with and holds fixed: what a door admits a statement a policy governs by.
    #[cfg(any(
        feature = "switch-doors",
        feature = "rx-callback-offload",
        all(
            feature = "transfer-endpoint",
            not(feature = "zenoh-c-no-unstable-api")
        )
    ))]
    policy: wz_session_core::policy::SessionPolicy,
    /// The session's own provider of shared memory, as its configuration states it: made on its
    /// first ask, as upstream's is (`z_obtain_shm_provider`), and what a large payload the
    /// configuration names is copied into (`crate::shm::Promotion`).
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    shm: std::sync::Arc<crate::shm::SessionShm>,
    /// The limits the session runs under, as its open resolved them: what an entity declared on
    /// the session takes its own limits from.
    #[cfg(feature = "rx-callback-offload")]
    limits: wz_session_core::limits::SessionLimits,
}

impl SessionHandle {
    /// Stop the session's keep-alives and its read task and close its links. Closing a closed
    /// session is no error.
    pub(crate) fn close(&self) {
        if let Some(lease) = &self.lease {
            lease.stop();
        }
        self.drive.close();
    }

    /// Whether [`Self::close`] has run.
    pub(crate) fn is_closed(&self) -> bool {
        self.drive.is_closed()
    }

    /// The refusal of a close made off the drive thread of a session the application drives,
    /// where its links are called; `None` where the session may be closed from here.
    #[cfg(feature = "config-drive")]
    pub(crate) fn refuses_close(&self) -> Option<ZResult> {
        self.drive_thread
            .as_ref()
            .and_then(crate::drive_mode::DriveThread::refuses_call)
    }

    /// One step of the session on the calling thread, waiting for input at most `timeout_ms`, and
    /// what it did and left (`wz_capi_c_session_step`), or the code it was refused with.
    #[cfg(feature = "session-step")]
    pub(crate) fn step(&self, timeout_ms: u32) -> Result<crate::session_step::Stepped, ZResult> {
        let step = || self.drive.engine_ref().step_reported(timeout_ms);
        #[cfg(feature = "config-drive")]
        let (stepped, sends_not_made) = match self.drive_thread.as_ref() {
            Some(drive_thread) => {
                if let Some(code) = drive_thread.refuses_step() {
                    return Err(code);
                }
                (drive_thread.step(step), drive_thread.take_sends_not_made())
            }
            None => (step(), 0),
        };
        #[cfg(not(feature = "config-drive"))]
        let (stepped, sends_not_made) = (step(), 0);
        stepped
            .map(|done| crate::session_step::Stepped {
                next_due_ms: done.next_due_ms,
                faces_up: done.faces_up,
                writes_not_sent: done.writes_not_sent,
                sends_not_made,
            })
            .map_err(|refused| crate::session_step::result_of(Err(refused)))
    }

    /// A count of the session's engine, which every declaration of an entity goes through and
    /// the entity keeps.
    pub(crate) fn engine(&self) -> EngineHold {
        self.drive.engine_hold().clone()
    }

    /// The session's engine, borrowed for the length of one call: what a put door publishes
    /// through, with no count taken.
    pub(crate) fn engine_ref(&self) -> &Engine {
        self.drive.engine_ref()
    }

    /// The policies the session runs under, as its open resolved them: what a door admits a
    /// statement a policy governs by.
    #[cfg(any(
        feature = "switch-doors",
        feature = "rx-callback-offload",
        all(
            feature = "transfer-endpoint",
            not(feature = "zenoh-c-no-unstable-api")
        )
    ))]
    pub(crate) fn session_policy(&self) -> &wz_session_core::policy::SessionPolicy {
        &self.policy
    }

    /// The session's own provider of shared memory: every session has one, which its configuration may leave disabled.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    pub(crate) fn shm(&self) -> Option<&std::sync::Arc<crate::shm::SessionShm>> {
        Some(&self.shm)
    }

    /// Whether some face of the session negotiated shared memory, so could read a copy of a
    /// payload in the session's provider.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    pub(crate) fn has_shm_peer(&self) -> bool {
        wz_capi_port::SessionApi::has_shm_peer(self.engine_ref())
    }

    /// What the session applies itself above its links, as its open compiled it from the
    /// configuration.
    #[cfg(any(
        all(test, feature = "peer"),
        all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        )
    ))]
    pub(crate) fn session_defaults(&self) -> &SessionDefaults {
        &self.defaults
    }

    /// How long a query whose call states no timeout waits, in milliseconds: the
    /// `queries_default_timeout` the open compiled from the configuration.
    #[cfg(any(feature = "query", feature = "liveliness-get"))]
    pub(crate) fn queries_default_timeout_ms(&self) -> u32 {
        self.defaults.query_timeout_ms()
    }

    /// The limits the session runs under, as its open resolved them: an offloaded subscriber's
    /// lane is held to them.
    #[cfg(feature = "rx-callback-offload")]
    pub(crate) fn session_limits(&self) -> &wz_session_core::limits::SessionLimits {
        &self.limits
    }

    /// The identity the session announces, as the 16 bytes of `z_id_t`.
    pub(crate) fn zid(&self) -> [u8; 16] {
        self.drive.zid()
    }

    /// The most bytes of one message the session sends: none is refused for its size. The engine
    /// declares no bound to its links' senders (`SessionLinkActions::set_max_reassembly_bytes`),
    /// whose bound is then none, as upstream's sender refuses none.
    pub(crate) fn max_message_bytes(&self) -> usize {
        usize::MAX
    }

    /// What the receive paths of the session's links and groups have counted, the ones that have
    /// gone included, as the engine keeps them.
    #[cfg(feature = "resource-snapshot")]
    pub(crate) fn message_reading(
        &self,
    ) -> Option<wz_session_core::resource_snapshot::BuildMessageReading> {
        wz_capi_port::SessionApi::message_reading(self.engine_ref())
    }

    /// The next time off the session's node clock, read with no stamping policy applied: `None`
    /// where the session's role does not stamp.
    pub(crate) fn node_timestamp(&self) -> Option<wz_session_core::sample::TimestampHint> {
        wz_capi_port::SessionApi::node_timestamp(self.engine_ref())
    }

    /// The id and the announced role of every established peer, the role in its 2-bit wire form
    /// (0 router, 1 peer, 2 client), read through the port.
    pub(crate) fn peer_identities(&self) -> Vec<(Vec<u8>, u8)> {
        let mut peers = Vec::new();
        wz_capi_port::each_peer(self.engine_ref(), |peer| {
            peers.push((peer.zid.as_slice().to_vec(), peer.whatami));
        });
        peers
    }

    /// `options` of a publication on `keyexpr`, with the QoS `qos/publication` gives that key
    /// written over them: what `z_put`, `z_delete` and `z_declare_publisher` publish with, as
    /// upstream's session overwrites the QoS of each of the three.
    pub(crate) fn publication_options<'a>(
        &self,
        keyexpr: &str,
        options: PublishOptions<'a>,
    ) -> PublishOptions<'a> {
        self.defaults.publication_qos.apply(keyexpr, options)
    }
}

/// Where the listeners of `session` can be dialled, as upstream's `SessionInfo::locators` lists
/// them: the locator each listener got when it bound, a port named 0 by the one the stack chose
/// and an unspecified address by the host's addresses other than the loopback ones. Empty for a
/// session that listens on nothing, as a build without `peer` listens on nothing; `None` where
/// there is no session.
///
/// A Rust function of this library and not a C door: zenoh-c has no door for it, and its callers
/// are the tests that link this library as a Rust crate.
///
/// # Safety
/// `session` must be null or a valid loaned session.
pub unsafe fn info_locators(session: *const crate::abi::z_loaned_session_t) -> Option<Vec<String>> {
    // SAFETY: the caller's contract, delegated.
    unsafe { super::session_handle(session) }
        .map(|held| wz_capi_port::SessionApi::listen_locators(held.engine_ref()))
}

/// `options` of a publication the session makes on `engine`, stamped off the session's node clock
/// where the caller stated no time and the clock stamps the session's data: one time for every leg
/// of the publication, as upstream's session gives a put or a delete its time before it routes it
/// (`zenoh/src/api/session.rs` @ `let timestamp = timestamp.or_else(|| self.0.runtime.new_timestamp());`).
/// The stamping policy applies.
pub(crate) fn own_publication<'o, 'a>(
    engine: &Engine,
    options: &'o PublishOptions<'a>,
) -> std::borrow::Cow<'o, PublishOptions<'a>> {
    if options.timestamp.is_some() {
        return std::borrow::Cow::Borrowed(options);
    }
    match engine.node_clock().view().stamp() {
        Some(timestamp) => std::borrow::Cow::Owned(options.clone().with_timestamp(timestamp)),
        None => std::borrow::Cow::Borrowed(options),
    }
}

/// Whether [`own_publication`] stamps what `engine`'s session publishes, as its open settled.
pub(crate) fn stamps_publications(engine: &Engine) -> bool {
    engine.node_clock().view().is_stamping()
}

/// Open a session over the cooperative engine from the config `z_open` was handed.
///
/// # Safety
/// As `z_open`.
pub(super) unsafe fn open(this_: *mut z_owned_session_t, config: *mut z_moved_config_t) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    let cfg = match unsafe { take_config(this_, config) } {
        Ok(cfg) => cfg,
        Err(code) => return code,
    };
    match open_config(cfg, NO_SHM_CLIENTS) {
        Ok(session) => {
            let handle = Box::into_raw(Box::new(session)) as Handle;
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_session_t::from_handle(handle) };
            Z_OK
        }
        Err(refused) => refused.code(),
    }
}

/// Scout as `ask` says over the host's sockets, on the clock of the time base `time_base` the
/// scout's config names or the host's, lending each Hello to `each` until it declines or the
/// budget passes: zenoh's scout (`wz_capi_coop::scout::survey`), which `z_scout` runs. A window
/// is a deadline of its own, and a program that runs its sessions on its time runs their
/// discovery on it too.
#[cfg(feature = "scout")]
pub(crate) fn survey<F>(
    time_base: Option<&wz_capi_coop::session_time::TimeBaseHold>,
    ask: wz_capi_port::ScoutAsk,
    sockets: wz_capi_coop::scout::AskSockets<'_>,
    each: F,
) where
    F: FnMut(&wz_session_core::scouting_host::ScoutedHello) -> bool,
{
    match (wz_capi_coop::session_time::TimedLinks {
        time_base,
        host: host::clock(),
        links: Survey { ask, sockets, each },
    })
    .within_call()
    {
        Ok(()) => {}
        Err(never) => match never {},
    }
}

/// A scout's window, run over the clock it is made on: what `z_scout` makes of that clock, as an
/// open makes its links of a session's.
#[cfg(feature = "scout")]
struct Survey<'a, F> {
    ask: wz_capi_port::ScoutAsk,
    sockets: wz_capi_coop::scout::AskSockets<'a>,
    each: F,
}

// SAFETY: the window borrows the clock for the survey alone and answers nothing that holds it.
#[cfg(feature = "scout")]
unsafe impl<F> wz_capi_coop::session_time::MakeLinks<SessionClock> for Survey<'_, F>
where
    F: FnMut(&wz_session_core::scouting_host::ScoutedHello) -> bool,
{
    type Parts = Self;
    type Links = ();
    type Refused = core::convert::Infallible;

    fn parts(
        self,
        _clock: &SessionClock,
        place: &mut core::mem::MaybeUninit<Self>,
    ) -> Result<(), core::convert::Infallible> {
        place.write(self);
        Ok(())
    }

    fn links(survey: Self, clock: &SessionClock, _place: &mut core::mem::MaybeUninit<()>) {
        let mut buffer = vec![0u8; wz_capi_coop::scout::DATAGRAM_BYTES];
        wz_capi_coop::scout::survey::<host::Multicast, _>(
            clock,
            survey.ask,
            survey.sockets,
            &mut buffer,
            survey.each,
        );
    }
}

/// [`open`], the session reading shared memory through `storage` and advertising its protocols,
/// which `z_open_with_custom_shm_clients` is.
///
/// # Safety
/// As `z_open`.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) unsafe fn open_with_shm_clients(
    this_: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    storage: std::sync::Arc<wz_shm_host::shm_reader::ShmClientStorage>,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    let cfg = match unsafe { take_config(this_, config) } {
        Ok(cfg) => cfg,
        Err(code) => return code,
    };
    match open_config(cfg, Some(storage)) {
        Ok(session) => {
            let handle = Box::into_raw(Box::new(session)) as Handle;
            // SAFETY: the caller's contract.
            unsafe { *this_ = z_owned_session_t::from_handle(handle) };
            Z_OK
        }
        Err(refused) => refused.code(),
    }
}

/// The client storage a session reads shared memory through where the program gave it one
/// (`open_with_shm_clients`); `None` for the process's own.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
type ShmClients = Option<std::sync::Arc<wz_shm_host::shm_reader::ShmClientStorage>>;
/// See the shared-memory spelling: a build without the provider's doors is given no storage.
#[cfg(not(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
)))]
type ShmClients = Option<core::convert::Infallible>;

/// What `z_open` opens over: the process's own client storage.
const NO_SHM_CLIENTS: ShmClients = None;

/// Why the open of a config made no session.
#[derive(Debug)]
enum NotOpened {
    /// The reading of the document refused it, by its key.
    Read(OpenRefusal),
    /// The engine's factory would not make the plan into its config.
    Planned(PlanNotOpened),
    /// The engine refused the open.
    Engine(OpenError),
    /// A secure listener whose half of the material read at the link cannot be made, which
    /// zenoh-c's listener is not added for. The ABI answers a code alone, so the words upstream
    /// says it in (`wz_capi_coop::secure_material::MaterialRefused`) are not kept.
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    SecureListener,
    /// The session's read task did not start.
    ReadTask,
    /// The session's scouting could not take the thread it connects on, as zenoh's open fails on a
    /// scouting socket it cannot bind.
    #[cfg(feature = "peer-scouting")]
    Scouting,
    /// The client storage the program gave lists more protocols than an auth segment has slots
    /// for, which upstream's `AuthUnicast::new` refuses.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    ShmClients,
    /// The thread that sends the session's keep-alives beside its read did not start.
    LeaseTask,
    /// The session did not take the aggregates of the document's `aggregation/*`: it closed
    /// before the program could declare on it.
    Aggregation,
    /// The session refused the admin space's queryable.
    #[cfg(feature = "queryable")]
    AdminSpace,
    /// The program's transport or the application's drive refused the open before anything was
    /// bound or dialled, with this ABI's own code (`crate::app_transport::refused_open`,
    /// `crate::drive_mode::DriveThread::bind`).
    #[cfg(any(feature = "app-transport", feature = "config-drive"))]
    Refused(ZResult),
}

impl NotOpened {
    /// The refusal in zenoh-c's two codes: a session that could not be
    /// established (no endpoint, none reached, a port or a group not opened, what the host would
    /// not give it to run on, a read task that did not start) is `Z_ENETWORK`, and a setting the
    /// open cannot honour (a key the engine does not carry, a zid, a width, a limit, a key form,
    /// the engine's transport, a clock) is `Z_EINVAL`. The engine's settings are the rest of its
    /// refusals, so a refusal it adds for a setting is one too.
    fn code(&self) -> ZResult {
        match self {
            Self::Read(refusal) | Self::Planned(PlanNotOpened::Refused(refusal)) => {
                refusal_code(*refusal)
            }
            // A capability the document asks of the links and this build does not carry is a
            // setting the open cannot honour, refused before anything is dialled, as is one the
            // node asks of the router that it does not carry yet, and a key of an endpoint's config its links would drop.
            Self::Planned(
                PlanNotOpened::Arena(_)
                | PlanNotOpened::NotInBuild(_)
                | PlanNotOpened::NotOnNode(_)
                | PlanNotOpened::EndpointKey(_),
            ) => Z_EINVAL,
            Self::Engine(
                OpenError::NoEndpoint
                | OpenError::Listen(_)
                | OpenError::Group(_)
                | OpenError::Unreachable(_)
                | OpenError::PartialConnectivity
                | OpenError::EntropyUnavailable
                | OpenError::NoTask(_)
                | OpenError::NoEngineRow
                | OpenError::HeapRefused,
            )
            | Self::ReadTask
            | Self::LeaseTask
            | Self::Aggregation => Z_ENETWORK,
            // A listener that could not be added is a port not opened, as zenoh-c's open answers
            // a listener its link refused (`src/session.rs` @ `result::Z_ENETWORK`).
            #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
            Self::SecureListener => Z_ENETWORK,
            // A session with no room for the admin space's queryable is one the host did not
            // give what it runs on.
            #[cfg(feature = "queryable")]
            Self::AdminSpace => Z_ENETWORK,
            #[cfg(feature = "peer-scouting")]
            Self::Scouting => Z_ENETWORK,
            #[cfg(any(feature = "app-transport", feature = "config-drive"))]
            Self::Refused(code) => *code,
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            Self::ShmClients => Z_ENETWORK,
            // What the host refused the session to run on, which zenoh's open fails on and
            // zenoh-c answers `Z_ENETWORK` for, as it answers every open that failed
            // (`src/session.rs` @ `result::Z_ENETWORK`): the socket of its scouting group (upstream's
            // multicast bind), the entropy of its multilink key, its auth segment.
            #[cfg(feature = "peer-scouting")]
            Self::Engine(OpenError::ScoutAnswer) => Z_ENETWORK,
            // The completion port or the timer of the session's waits, which the host did not make.
            #[cfg(windows)]
            Self::Engine(OpenError::NoWait { .. }) => Z_ENETWORK,
            #[cfg(feature = "transport_multilink")]
            Self::Engine(OpenError::MultiLinkKey) => Z_ENETWORK,
            #[cfg(feature = "zenoh-c-shared-memory")]
            Self::Engine(OpenError::ShmSegment) => Z_ENETWORK,
            Self::Engine(OpenError::Arena(ArenaRefused::Limit { .. })) => Z_EINVAL,
            Self::Engine(OpenError::Arena(_)) => Z_ENETWORK,
            Self::Engine(_) => Z_EINVAL,
        }
    }
}

/// Declare the admin space of the session `engine` holds, opened as `whatami` under `statement`:
/// its queryable, incomplete as upstream's runtime declares it, answering each query with what the
/// session stands on as it is asked, under what the configuration states at that query; and the
/// subscriber of its `config/**`, whose writes change that configuration, as upstream's runtime
/// declares it beside the queryable (`zenoh/src/net/runtime/adminspace.rs` @
/// `wire_expr: [&root_key, "/config/**"]`). The session is held weakly, as the queryable lives in
/// it: a strong hold would keep it standing through its own declaration.
#[cfg(feature = "queryable")]
fn declare_admin_space(
    engine: &EngineHold,
    zid: [u8; 16],
    whatami: wz_session_core::WhatAmI,
    statement: wz_open_plan::open_plan::AdminSpaceStatement,
) -> Result<(), NotOpened> {
    use std::sync::Arc;
    use wz_capi_coop::admin_space::config::AdminConfig;
    use wz_capi_coop::admin_space::{AdminSpace, AdminStated};
    use wz_capi_port::{
        EngineHolder, ListenerAsk, QueryRow, QueryableSink, SubscriberSink, WireKey,
    };
    use wz_host_sync::Mutex;
    use wz_session_core::locality::Locality;
    use wz_session_core::query_sink::QueryRef;
    use wz_session_core::sink::SampleRef;

    let space = AdminSpace::new(
        zid,
        whatami,
        env!("CARGO_PKG_VERSION"),
        statement.read,
        statement.metadata_json.as_str(),
        statement.config_json.as_str(),
    );
    let config = Arc::new(Mutex::new(AdminConfig::new(&space, statement)));
    let key = space.queryable_key();
    let writes_key = config.lock().subscription_key().to_owned();
    let session = <EngineHold as EngineHolder>::downgrade(engine);
    let answered = Arc::clone(&config);
    let sink = QueryableSink::shared(
        move |query: &QueryRef<'_>, row: QueryRow, _queryable: wz_capi_port::QblId| {
            // A session that is gone answers nothing.
            if let Some(engine) = <EngineHold as EngineHolder>::upgrade(&session) {
                // Taken apart from the configuration, so a write that arrives while the answer is
                // sent waits for no reply.
                let stated = answered.lock().statement();
                let _ = space.answer_stated(&*engine, query, row, AdminStated::of(&stated));
            }
        },
    );
    engine
        .declare_entity_on_wire(
            &key,
            WireKey::literal(),
            None,
            ListenerAsk::queryable(
                Locality::Any,
                wz_capi_coop::admin_space::COMPLETE,
                false,
                sink,
            ),
        )
        .map_err(|_| NotOpened::AdminSpace)?;
    let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
        let _ = config.lock().write_sample(sample);
    });
    engine
        .declare_entity_on_wire(
            &writes_key,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, sink),
        )
        .map(|_| ())
        .map_err(|_| NotOpened::AdminSpace)
}

/// Declare the session's own admin space on the session `engine` holds, as zenoh declares it at
/// every open (`zenoh/src/api/admin.rs` @
/// `pub(crate) fn init(session: WeakSession) {`): its queryable of `@/<zid>/session/**` and its
/// advanced publisher's, each complete and answering queries of this session alone, over the
/// faces the session holds as it is asked. Upstream lets a declaration it could not make go
/// unsaid, and so does this: the session opens without it. Held weakly, as
/// [`declare_admin_space`] holds it.
#[cfg(all(feature = "queryable", feature = "local-queryable"))]
fn declare_session_admin(engine: &EngineHold, zid: &[u8; 16]) {
    use wz_capi_port::{EngineHolder, ListenerAsk, QueryRow, QueryableSink, SessionApi, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::query_sink::QueryRef;

    let admin = session_admin::SessionAdmin::new(zid, cfg!(feature = "zenoh-c-shared-memory"));
    for (advertised, key) in [false, true].into_iter().zip(admin.queryable_keys()) {
        let session = <EngineHold as EngineHolder>::downgrade(engine);
        let admin = admin.clone();
        let sink = QueryableSink::shared(
            move |query: &QueryRef<'_>, row: QueryRow, _queryable: wz_capi_port::QblId| {
                // A session that is gone answers nothing.
                if let Some(engine) = <EngineHold as EngineHolder>::upgrade(&session) {
                    let faces = engine.face_snapshots();
                    let _ = wz_capi_port::answer_query(&*engine, row, query.keyexpr, &mut |out| {
                        admin.answer(&faces, query.keyexpr, advertised, out);
                    });
                }
            },
        );
        let _ = engine.declare_entity_on_wire(
            &key,
            WireKey::literal(),
            None,
            ListenerAsk::queryable(Locality::SessionLocal, true, false, sink),
        );
    }
    // Each transport and link that comes or goes is put or deleted on the session alone, as
    // upstream's session publishes its transport and link events (`zenoh/src/api/admin.rs` @
    // `// Subscribe to transport events and publish them to the adminspace`):
    // only where the session's own subscribers are delivered its puts.
    #[cfg(feature = "local-subscriber")]
    {
        use wz_session_core::encoding::{packed_no_schema, ID_APPLICATION_JSON};
        use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
        use wz_session_core::sample::EncodingHint;

        let session = <EngineHold as EngineHolder>::downgrade(engine);
        let sink = FaceEventSink::of_arc(std::sync::Arc::new(
            move |event: FaceEventKind, face: &FaceSnapshot| {
                let Some(engine) = <EngineHold as EngineHolder>::upgrade(&session) else {
                    return;
                };
                for (key, body) in admin.told(event, face) {
                    let options = match body {
                        Some(_) => PublishOptions::put().with_encoding(EncodingHint {
                            packed_id: packed_no_schema(ID_APPLICATION_JSON),
                            schema: None,
                        }),
                        None => PublishOptions::del(),
                    }
                    .with_locality(Locality::SessionLocal);
                    let _ = engine.publish_on_wire_all(
                        &key,
                        &WireKey::literal(),
                        body.as_deref().unwrap_or_default().as_bytes(),
                        &options,
                    );
                }
            },
        ));
        // A refused watch leaves the space answered and its events untold, as upstream lets a
        // listener it could not declare go.
        let _ = engine.watch_faces(sink);
    }
}

/// Open the session `cfg` states: everything the document decides, and every refusal, before
/// anything is bound or dialled. A client with no endpoint to dial that scouts opens to the first
/// node it finds, which the engine's dial walk looks up (`scout`, `wz_capi_coop::look_up`).
fn open_config(cfg: Box<ConfigState>, shm_clients: ShmClients) -> Result<SessionHandle, NotOpened> {
    open_keeping(cfg, shm_clients, Some(LeaseBesideRead))
}

/// How long a read that would sleep looks for input awake first, for the sessions of the process:
/// the microseconds the variable's text `text` states, zero for a read that sleeps at once, or
/// [`READ_SPIN_US`] where it states none.
#[cfg(feature = "concurrent-reads")]
fn read_spin(text: Option<&[u8]>) -> core::time::Duration {
    let stated = text
        .and_then(|text| core::str::from_utf8(text).ok())
        .and_then(|text| text.trim().parse().ok());
    core::time::Duration::from_micros(stated.unwrap_or(READ_SPIN_US))
}

/// The budget of [`read_spin`] where the process states none. On a pinned loopback round trip of
/// 8 bytes, 30, 50 and 100 us read the same median and 99th percentile and 10 us a longer median,
/// so the middle of the plateau is taken; it is spent whole only by a look that finds nothing,
/// after which the next waits look no more (`wz_capi_coop::set_read_spin`).
#[cfg(feature = "concurrent-reads")]
const READ_SPIN_US: u64 = 50;

/// [`open_config`] with the keep-alives sent where `lease` says: beside the read, as zenoh-c's
/// are, or by the read, as zenoh-pico's are, which a test opens to read the difference.
fn open_keeping(
    cfg: Box<ConfigState>,
    shm_clients: ShmClients,
    lease: Option<LeaseBesideRead>,
) -> Result<SessionHandle, NotOpened> {
    let plan = plan_of(&cfg).map_err(NotOpened::Read)?;
    plan.admit_process_limits().map_err(NotOpened::Read)?;
    let keeps = ConfigKeeps::of(&cfg);
    drop(cfg);
    #[cfg(any(feature = "app-transport", feature = "config-drive"))]
    if let Some(code) = keeps.refuses(&plan) {
        return Err(NotOpened::Refused(code));
    }
    #[cfg(feature = "concurrent-reads")]
    wz_capi_coop::set_read_spin(wz_host_sync::env_var(c"WZ_CAPI_RX_BUSY_POLL_US", read_spin));
    open_planned(plan, keeps, shm_clients, lease)
}

/// What a session finds over the host's sockets for its life, the engine's own
/// (`wz_capi_coop::scout::scouted`): the faces to the nodes its scouting finds where it
/// autoconnects, and the start window its open is held for, on this host's sockets and the
/// session's own clock.
#[cfg(feature = "peer-scouting")]
mod scouted {
    pub(super) use wz_capi_coop::scout::autoconnect::Connecting;
    pub(super) use wz_capi_coop::scout::scouted::ScoutedPlan;
    use wz_session_core::policy::SessionPolicy;

    use super::{host, EngineHold, NotOpened};

    /// Start what `plan` states for the session `engine` holds, under `policy`, and hold the
    /// open for its window. A thread the system refuses fails the open, as zenoh's open fails on
    /// a scouting socket it cannot bind.
    pub(super) fn start(
        plan: ScoutedPlan,
        policy: &SessionPolicy,
        engine: &EngineHold,
    ) -> Result<Option<Connecting>, NotOpened> {
        wz_capi_coop::scout::scouted::start_on_session_clock::<host::Multicast, _, _, _>(
            plan, policy, engine,
        )
        .map_err(|_| NotOpened::Scouting)
    }
}

/// What an open reads off its config beside the plan: the time base the config names, which the
/// session's clock reads and its reads wait on the word of. The session holds it through that
/// word, so the config's own hold goes with the config.
struct ConfigKeeps {
    #[cfg(feature = "time-base")]
    time_base: Option<wz_node_time::time_base::TimeBaseHold>,
    /// The program's transport the session opens its links over, in place of the host's.
    #[cfg(feature = "app-transport")]
    transport: Option<wz_session_core::app_transport::TransportHold>,
    /// Whether the read task or the application drives the session.
    #[cfg(feature = "config-drive")]
    drive: crate::drive_mode::Drive,
}

impl ConfigKeeps {
    fn of(cfg: &ConfigState) -> Self {
        #[cfg(not(any(
            feature = "time-base",
            feature = "app-transport",
            feature = "config-drive"
        )))]
        let _ = cfg;
        Self {
            #[cfg(feature = "time-base")]
            time_base: cfg.time_base.clone(),
            #[cfg(feature = "app-transport")]
            transport: cfg.transport.as_ref().map(|held| held.0.clone()),
            #[cfg(feature = "config-drive")]
            drive: cfg.drive,
        }
    }

    /// Whether the session the application drives (`config-drive`).
    #[cfg(feature = "config-drive")]
    fn app_driven(&self) -> bool {
        self.drive == crate::drive_mode::Drive::Application
    }

    /// The refusal of an open of `plan` that what these keep cannot carry, before anything is
    /// bound or dialled: over the program's transport, a locator it does not carry or a scout,
    /// which would ask on the system's sockets the transport replaces; driven by the application,
    /// a scout, whose search and start window run on threads and the wall clock of their own.
    #[cfg(any(feature = "app-transport", feature = "config-drive"))]
    fn refuses(&self, plan: &OpenPlan) -> Option<ZResult> {
        // A build of peers that use their group for nothing (`peer` without `peer-scouting`) plans a
        // peer's scouting that neither asks nor answers.
        let scouts = plan
            .scouting
            .as_ref()
            .is_some_and(|scouting| scouting.scouts() || scouting.answers);
        #[cfg(feature = "app-transport")]
        if self.transport.is_some() {
            let listened = plan
                .listen
                .iter()
                .chain(plan.groups.iter().map(|group| &group.endpoint));
            if let Some(code) = crate::app_transport::refused_open(
                plan.connect.iter().map(String::as_str),
                listened.map(String::as_str),
                scouts,
            ) {
                return Some(code);
            }
        }
        #[cfg(feature = "config-drive")]
        if self.app_driven() && scouts {
            return Some(crate::result::WZ_CAPI_C_E_UNSUPPORTED);
        }
        None
    }
}

/// What the links of a session are made of beside the clock their timers read: the host's links,
/// over the secure channel and beside the links of other families the build carries, or the
/// program's transport in their place where the config hands one.
struct HostMade<'a> {
    policy: &'a wz_session_core::policy::SessionPolicy,
    link_socket_buffers: wz_open_plan::zenoh_config::LinkSocketBuffers,
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    tls: &'a wz_platform::tls_material::CapiTlsConfig,
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    material: &'a Option<wz_capi_coop::secure_material::Material<'a>>,
    /// The `tls/` links' material: the session's, read at the link where `material` is, and each
    /// endpoint's own laid over it.
    #[cfg(feature = "transport_tls")]
    session_tls: wz_platform::tls_material::SessionTls,
    /// The time an inbound `tls/` handshake is given, an accepted link's.
    #[cfg(feature = "transport_tls")]
    accept_ms: u64,
    /// How many opening requests a WebSocket listener answers at once.
    #[cfg(feature = "transport_ws")]
    accept_pending: usize,
    #[cfg(all(feature = "transport_unixpipe", unix))]
    unixpipe_file_mask: Option<u32>,
    #[cfg(feature = "app-transport")]
    transport: Option<wz_session_core::app_transport::TransportHold>,
    /// The limits the links over the program's transport hold their queues to.
    #[cfg(feature = "app-transport")]
    app_limits: &'a wz_session_core::limits::SessionLimits,
}

// SAFETY: the clock goes to the host's links and their secure channel made here alone, and the
// program's transport's links count their waits on a copy of it (`TimeBaseClock::link_clock`).
unsafe impl wz_capi_coop::session_time::MakeLinks<SessionClock> for HostMade<'_> {
    // A refusal may fall among the links, at their secure channel or the program's transport's
    // clock, so they are made whole with their parts.
    type Parts = Links;
    type Links = Links;
    type Refused = NotOpened;

    fn links(links: Links, _clock: &SessionClock, place: &mut core::mem::MaybeUninit<Links>) {
        place.write(links);
    }

    fn parts(
        self,
        clock: &SessionClock,
        place: &mut core::mem::MaybeUninit<Links>,
    ) -> Result<(), NotOpened> {
        place.write(self.made(clock)?);
        Ok(())
    }
}

impl HostMade<'_> {
    /// The links of the session over `clock`, made whole with their parts
    /// (`MakeLinks::parts`).
    fn made(self, clock: &SessionClock) -> Result<Links, NotOpened> {
        let HostMade {
            policy,
            link_socket_buffers,
            #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
            tls,
            #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
            material,
            #[cfg(feature = "transport_tls")]
            session_tls,
            #[cfg(feature = "transport_tls")]
            accept_ms,
            #[cfg(feature = "transport_ws")]
            accept_pending,
            #[cfg(all(feature = "transport_unixpipe", unix))]
            unixpipe_file_mask,
            #[cfg(feature = "app-transport")]
            transport,
            #[cfg(feature = "app-transport")]
            app_limits,
        } = self;
        // Only the `tls/` links' handshake counts on the session's clock among the host's links,
        // and the waits of the links over the program's transport on a session's time base.
        #[cfg(not(any(
            feature = "transport_tls",
            all(feature = "app-transport", feature = "time-base")
        )))]
        let _ = clock;
        let links = host::links(policy, link_socket_buffers.tcp());
        // The `tls/` links' secure channel over the host's streams, for the dial and the listen. A
        // material that cannot make one (a key that is not a key, roots that hold no certificate)
        // refuses the open as material that cannot be read does, and never degrades to a session
        // without the protection asked for. An inbound handshake is held to the session's own accept
        // timeout, on its clock.
        #[cfg(feature = "transport_tls")]
        let links = links.with_tls(
            match material {
                Some(material) => wz_capi_coop::tls::HostTls::from_session_at_link(
                    host::tcp_dial(policy, link_socket_buffers.tls()),
                    &session_tls,
                    accept_ms,
                    clock,
                    material.dials,
                ),
                None => wz_capi_coop::tls::HostTls::from_session(
                    host::tcp_dial(policy, link_socket_buffers.tls()),
                    &session_tls,
                    accept_ms,
                    clock,
                ),
            }
            .map_err(|_| NotOpened::Read(OpenRefusal::TlsMaterial))?,
        );
        // Every link the session reads is the one type the host's links are, a line, a FIFO pair or a
        // socket of another family placed as its variant where the build opens them.
        let links: ClosedLinks = links.closed().placed_in::<Place>().waited_by_owner();
        // WebSocket links run over the host's TCP beside its sockets, waited for as those are, each
        // listener answering as many opening requests at once as the session admits handshakes.
        #[cfg(feature = "transport_ws")]
        let links: NetLinks = host::with_ws(links, accept_pending, policy).waited_by_owner();
        // The host's serial lines are links beside those, waited for the same way: a `serial/`
        // locator is dialled and listened on over them.
        #[cfg(feature = "transport_serial")]
        let links: TtyLinks = wz_capi_coop::host_serial::with_serial(links).waited_by_owner();
        // The Unix-domain stream links stand beside those, waited for as they are, each listener
        // holding its path as zenoh's holds it.
        #[cfg(all(feature = "transport_unixsock-stream", not(windows)))]
        let links: SockLinks = host::with_unixsock(links).waited_by_owner();
        // The vsock links stand beside those, on Linux, waited for as they are.
        #[cfg(all(feature = "transport_vsock", target_os = "linux"))]
        let links: FamLinks = host::with_vsock(links).waited_by_owner();
        // The host's named FIFOs are links beside those, waited for the same way: a `unixpipe/`
        // locator is dialled and listened on over them, its FIFOs made with the document's mode where
        // the locator states none.
        #[cfg(all(feature = "transport_unixpipe", unix))]
        let links: PipeLinks = wz_capi_coop::host_unixpipe::with_unixpipe(links)
            .with_file_mask(unixpipe_file_mask)
            .waited_by_owner();
        // The host's QUIC connections are links beside those, over its UDP sockets and waited for the
        // same way, under the TLS the config's material makes for its `tls/` links too, as zenoh
        // feeds one block to both: material that cannot make it refuses the open as a `tls/` link's
        // does, before anything is bound.
        #[cfg(feature = "transport_quic")]
        let links: HostLinks = host::with_quic(
            links,
            match material {
                Some(material) => {
                    wz_capi_coop::quic::quic_tls_at_link(&material.tls, material.dials)
                }
                None => wz_capi_coop::quic::quic_tls(tls),
            }
            .map_err(|_| NotOpened::Read(OpenRefusal::TlsMaterial))?,
        )
        .waited_by_owner();
        // The program's transport in place of the host's links where the config hands one: its opens
        // wait on the session's clock, its time base's for a session on one.
        #[cfg(feature = "app-transport")]
        let links: Links = match transport {
            Some(transport) => {
                let app = wz_capi_coop::app_link::AppLinks::new(
                    wz_session_core::app_transport::SessionTransport::new(transport, app_limits),
                )
                .counted_by::<wz_capi_coop::LinkCount>()
                .placed_in::<Place>()
                .drawing::<host::Entropy>()
                .waited_by_owner();
                #[cfg(feature = "time-base")]
                let app = match clock.link_clock() {
                    Some(clock) => app.counted_on(clock),
                    None => app,
                };
                wz_capi_coop::either_links::EitherLinks::Right(app)
            }
            None => wz_capi_coop::either_links::EitherLinks::Left(links),
        };
        Ok(links)
    }
}

/// Open the session `plan` states over the host, with what `keeps` kept of its config, reading
/// shared memory through `shm_clients` and its keep-alives sent where `lease` says.
fn open_planned(
    plan: OpenPlan,
    keeps: ConfigKeeps,
    shm_clients: ShmClients,
    lease: Option<LeaseBesideRead>,
) -> Result<SessionHandle, NotOpened> {
    // The certificate material the plan read, which makes the `tls/` links' channel once the
    // session's clock is made, and the `quic/` links' TLS; the engine's factory has no use for it.
    // Under the `tls-material-at-link` policy the files the open could not read are kept unread,
    // for the link made of each to fail as zenoh-c's does where it reads the file.
    // So is the material each `tls/` endpoint's own keys state, laid over the session's.
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let (plan, tls, unread, own_tls, at_link) = {
        let mut plan = plan;
        let tls = core::mem::take(&mut plan.tls);
        let unread = core::mem::take(&mut plan.tls_unread);
        let own_tls = core::mem::take(&mut plan.endpoint_tls);
        let at_link = plan.session_policy.tls_material_at_link();
        (plan, tls, unread, own_tls, at_link)
    };
    // A session the application drives binds the program's transport to the opening thread, its
    // drive thread, before anything is dialled; one the library drives is refused a transport an
    // application-driven session holds bound, whose read task would call it from its own thread.
    #[cfg(feature = "config-drive")]
    let app_driven = keeps.app_driven();
    #[cfg(all(feature = "config-drive", feature = "app-transport"))]
    let drive_thread = if app_driven {
        Some(
            crate::drive_mode::DriveThread::bind(keeps.transport.as_ref())
                .map_err(NotOpened::Refused)?,
        )
    } else {
        if let Some(code) = keeps
            .transport
            .as_deref()
            .and_then(crate::drive_mode::refuses_library_drive)
        {
            return Err(NotOpened::Refused(code));
        }
        None
    };
    #[cfg(all(feature = "config-drive", not(feature = "app-transport")))]
    let drive_thread = if app_driven {
        Some(crate::drive_mode::DriveThread::bind().map_err(NotOpened::Refused)?)
    } else {
        None
    };
    // Nothing beside the application's steps sends a session's keep-alives that it drives.
    #[cfg(feature = "config-drive")]
    let lease = lease.filter(|_| !app_driven);
    let ConfigKeeps {
        #[cfg(feature = "time-base")]
        time_base,
        #[cfg(feature = "app-transport")]
        transport,
        #[cfg(feature = "config-drive")]
            drive: _,
    } = keeps;
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    let shm_keys = plan.shm;
    let choices = CoopChoices {
        // zenoh's own bounded queue and waits: the plan's snapshots.
        tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
        // A step of a session the application drives waits for nothing beyond the bound it is
        // given, the application waiting on its own host instead.
        #[cfg(feature = "config-drive")]
        idle_wait_ms: if app_driven { 0 } else { READ_WAIT_MS },
        #[cfg(not(feature = "config-drive"))]
        idle_wait_ms: READ_WAIT_MS,
        // zenoh-c's peer ends what it sends every new peer with the initial interest's Final.
        initial_final: wz_capi_coop::InitialFinal::EVERY_PEER_LINK,
        reply_keys: ReplyKeyDialect::Zenoh,
        // zenoh's wire, where zenoh and zenoh-pico write an act apart.
        wire_dialect: wz_session_core::wire_dialect::WireDialect::Zenoh,
        // zenoh's session tells its own liveliness subscribers its own tokens and answers its own
        // liveliness gets with them; a build without the
        // liveliness plane has no token to tell.
        #[cfg(feature = "liveliness")]
        liveliness_to_self: Some(wz_capi_coop::LivelinessToSelf),
        #[cfg(not(feature = "liveliness"))]
        liveliness_to_self: None,
        // The word of the session's time base, which its assembly sets (`Session::assemble_timed`).
        clock_moves: None,
        lease_beside_read: lease,
    };
    #[cfg(feature = "peer-scouting")]
    let scouting = scouted::ScoutedPlan::of(&plan);
    #[cfg(all(feature = "peer", not(feature = "peer-scouting")))]
    let start_window = wz_capi_coop::start_window::StartWindow::of(&plan);
    // The mode the document states for the FIFOs of every `unixpipe/` link, which the links are
    // made with below once the plan is the open's.
    #[cfg(all(feature = "transport_unixpipe", unix))]
    let unixpipe_file_mask = plan.unixpipe_file_mask;
    // Read at the link, the material is what the links take of it: a dial whose files could not
    // be read is left unmade and refused as it is made, as zenoh-c's dial fails alone
    // (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
    // `let client_config = TlsClientConfig::new(&epconf)`), and a listener's half that cannot
    // be made refuses the open before anything is bound, as zenoh-c's listener is not added and
    // its open fails (`let tls_server_config = TlsServerConfig::new(&epconf)`).
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let material = if at_link {
        Some(
            wz_capi_coop::secure_material::material_of(
                &tls,
                &unread,
                &plan.listen,
                &own_tls,
                CARRIED_SECURE,
            )
            .map_err(|_| NotOpened::SecureListener)?,
        )
    } else {
        None
    };
    // Each `tls/` endpoint that stated material of its own, by the text and the row the engine is
    // handed it with, its listener judged as the session's is: zenoh-c makes each link of its
    // endpoint's keys laid over the session's.
    #[cfg(feature = "transport_tls")]
    let own_tls = wz_capi_coop::secure_material::endpoint_tls(
        &plan.connect,
        &plan.listen,
        &own_tls,
        at_link,
        CARRIED_SECURE,
    )
    .map_err(|_| NotOpened::SecureListener)?;
    // The socket buffers the document states for each stream kind, which the `tcp/` dial and the
    // dial under the `tls/` channel are made of below.
    let link_socket_buffers = plan.link_socket_buffers;
    // The texts the open is handed views of, made of the plan before its factory takes it.
    let dial_texts = wz_capi_coop::open_plan::engine_texts(&plan.connect);
    let listen_texts = wz_capi_coop::open_plan::engine_texts(&plan.listen);
    let groups = plan.groups.clone();
    let PlannedOpen {
        config,
        limits,
        policy,
        session: defaults,
        admin_space,
    } = PlannedOpen::of(plan, choices).map_err(NotOpened::Planned)?;
    // The admin space is declared as the session the open made: its role is the config's.
    #[cfg(feature = "queryable")]
    let whatami = config.whatami;
    // A build without the queryable refused a plan that enables one.
    #[cfg(not(feature = "queryable"))]
    let _ = admin_space;
    // A session opened over a client storage reads through it and advertises its protocols, so
    // the list a peer's sender reads is never wider than what the session resolves.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    let config = match shm_clients {
        Some(storage) if config.shared_memory.is_some() => wz_capi_coop::CoopConfig {
            shared_memory: Some(
                wz_capi_coop::SessionShm::over_clients(storage)
                    .map_err(|_| NotOpened::ShmClients)?,
            ),
            ..config
        },
        _ => config,
    };
    #[cfg(not(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    )))]
    let _ = shm_clients;
    // The process's shared-memory subsystem made now where the document asks for it then
    // (`transport/shared_memory/mode`).
    #[cfg(feature = "zenoh-c-shared-memory")]
    if defaults.shm_init == wz_open_plan::session_defaults::ShmInit::Init {
        wz_shm_host::shm_buffer::init();
    }
    // The key ids the document's `zext/key-ids` states, which a link names keys by where its form
    // says so. A build without the capability hands none, and its engine refuses any form but
    // `declared` rather than open a session that names its keys otherwise than it was told.
    #[cfg(feature = "shared-key-ids")]
    let key_ids = wz_capi_coop::OpenKeyIds::new(defaults.key_ids.clone());
    #[cfg(not(feature = "shared-key-ids"))]
    let key_ids = wz_capi_coop::OpenKeyIds::none();
    #[cfg(any(
        feature = "switch-doors",
        feature = "rx-callback-offload",
        all(
            feature = "transfer-endpoint",
            not(feature = "zenoh-c-no-unstable-api")
        )
    ))]
    let opened_policy = policy;
    #[cfg(feature = "peer-scouting")]
    let scouting_policy = policy;
    // The time base the config names, which the session's clock reads and its word is watched
    // from: the links are made over that clock as the engine is assembled, and material that
    // cannot make a channel refuses the open there.
    #[cfg(feature = "time-base")]
    let time_base = time_base.as_ref();
    #[cfg(not(feature = "time-base"))]
    let time_base = None;
    // The arena in the system's fresh pages: reserved whole here, its bounds and its address space,
    // and resident only as the session writes it, so the tables a peer's bounds lay out for links
    // and faces it never holds cost no memory (docs/design/coop-zenoh-c-open-memory.md).
    // A session the application drives is taken only as far as its first dial is begun: its steps
    // complete the handshake (`wz_capi_coop::OpenUntil::DialBegun`).
    #[cfg(feature = "config-drive")]
    let until = if app_driven {
        wz_capi_coop::OpenUntil::DialBegun
    } else {
        wz_capi_coop::OpenUntil::LinkUp
    };
    #[cfg(not(feature = "config-drive"))]
    let until = wz_capi_coop::OpenUntil::LinkUp;
    // The open reads the endpoints' texts as views of the plan's, which outlive it.
    let dial_views: Vec<_> = dial_texts
        .iter()
        .map(|text| wz_capi_coop::open_source::RowText::of(text))
        .collect();
    let listen_views: Vec<_> = listen_texts
        .iter()
        .map(|text| wz_capi_coop::open_source::RowText::of(text))
        .collect();
    let group_views: Vec<_> = groups
        .iter()
        .map(|join| join.with_endpoint(String::as_str))
        .collect();
    // The parts of the session's links, where the open keeps them until it makes the links.
    let mut parts = core::mem::MaybeUninit::uninit();
    let mut input = core::mem::MaybeUninit::uninit();
    let engine = Engine::assemble_timed(
        (wz_capi_coop::session_time::TimedLinks {
            time_base,
            host: host::clock(),
            links: HostMade {
                policy: &policy,
                link_socket_buffers,
                #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
                tls: &tls,
                #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
                material: &material,
                #[cfg(feature = "transport_tls")]
                session_tls: wz_platform::tls_material::SessionTls {
                    session: material
                        .as_ref()
                        .map_or_else(|| tls.clone(), |material| material.tls.clone().into_owned()),
                    endpoints: own_tls,
                },
                #[cfg(feature = "transport_tls")]
                accept_ms: config.timeouts.accepting_inactivity_ms,
                #[cfg(feature = "transport_ws")]
                accept_pending: config.accept_pending,
                #[cfg(all(feature = "transport_unixpipe", unix))]
                unixpipe_file_mask,
                #[cfg(feature = "app-transport")]
                transport,
                #[cfg(feature = "app-transport")]
                app_limits: &limits,
            },
        })
        .clocked(&mut parts)?,
        host::entropy(),
        wz_capi_coop::open_source::OpenInput::of(config, &limits, &dial_views, &listen_views)
            .joining(&group_views)
            .written_at(&mut input),
        &policy,
        key_ids,
        wz_capi_coop::arena::OpenStorage {
            memory: &HostPages,
            plan: wz_capi_coop::arena::PlanFrom::config(),
        },
    )
    .and_then(|engine| Session::open_assembled_until(engine, until))
    .map_err(NotOpened::Engine)?;
    let drive = Session::into_drive(engine);
    // The session declares its subscribers and publishers under the document's aggregates, before
    // the program can declare anything.
    if !drive
        .engine_ref()
        .set_declaration_aggregation(defaults.aggregation.clone())
    {
        return Err(NotOpened::Aggregation);
    }
    // zenoh-c's runtime drives a session from its open: a session whose read task cannot start
    // is one that could not be established, and is closed as the drive drops. A session the
    // application drives has none: its steps are the program's.
    #[cfg(feature = "config-drive")]
    let reads = !app_driven;
    #[cfg(not(feature = "config-drive"))]
    let reads = true;
    if reads {
        drive.start_read_task().map_err(|_| NotOpened::ReadTask)?;
    }
    // A session the application drives was refused a scout, and holds no start window on the
    // host's clock: what it finds is what its steps bring up.
    #[cfg(feature = "peer-scouting")]
    let connecting = if reads {
        scouted::start(scouting, &scouting_policy, drive.engine_hold())?
    } else {
        None
    };
    // A peer that looks for nobody is held for its window alone.
    #[cfg(all(feature = "peer", not(feature = "peer-scouting")))]
    if reads {
        start_window.hold(drive.engine_hold());
    }
    // The keep-alives start with the read, beside it, where the session sends them there.
    let lease = lease
        .map(|_| drive.start_lease_task().ok_or(NotOpened::LeaseTask))
        .transpose()?;
    #[cfg(feature = "queryable")]
    if let Some(statement) = admin_space {
        declare_admin_space(drive.engine_hold(), drive.zid(), whatami, statement)?;
    }
    #[cfg(all(feature = "queryable", feature = "local-queryable"))]
    declare_session_admin(drive.engine_hold(), &drive.zid());
    Ok(SessionHandle {
        #[cfg(feature = "peer-scouting")]
        _connecting: connecting,
        lease,
        drive,
        #[cfg(feature = "config-drive")]
        drive_thread,
        defaults,
        #[cfg(any(
            feature = "switch-doors",
            feature = "rx-callback-offload",
            all(
                feature = "transfer-endpoint",
                not(feature = "zenoh-c-no-unstable-api")
            )
        ))]
        policy: opened_policy,
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        shm: crate::shm::SessionShm::from_config(
            shm_keys.enabled,
            shm_keys.transport_optimization,
            shm_keys.pool_size,
        ),
        #[cfg(feature = "rx-callback-offload")]
        limits,
    })
}

// Most of the helpers serve the tests of a build that listens (`peer`); a build without it
// compiles the module for its client's tests, which call few of them.
#[cfg(test)]
#[cfg_attr(not(feature = "peer"), allow(dead_code))]
mod tests {
    use std::ffi::CString;

    // A peer's runtime admin space, each test in the build of its own cfg: the module is compiled
    // in the builds where one of them is.
    // Its sessions meet in the simulated world (`crate::sim_world`), which the three features of
    // the program's transport, drive and step make.
    #[cfg(all(
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step",
        any(
            not(feature = "queryable"),
            all(feature = "query", feature = "queryable", feature = "peer")
        )
    ))]
    mod admin_space;
    // A callback that blocks past the lease, against the keep-alives beside the read: its listener
    // is a peer's.
    #[cfg(feature = "peer")]
    mod blocked_callback;
    // A second link to a node the session holds, against the one transport zenoh-c holds to it, in
    // the simulated world.
    #[cfg(all(
        feature = "link-admission",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod one_transport;
    // Who a reply names as its replier, between two sessions of the simulated world.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod reply_replier;
    // A peer's lease that expires, against what zenoh-c's session puts on the wire for it: its
    // listener is a peer's.
    #[cfg(feature = "peer")]
    mod lease_expiry;

    use wz_open_plan::open_plan::EngineBuild;

    use super::*;
    use crate::abi::z_owned_config_t;
    use crate::config::{z_config_default, z_config_drop};
    use crate::result::Z_ENULL;
    use crate::session::{z_open, z_session_drop, z_session_is_closed, z_session_loan};

    /// A config that states each of `entries`, a key and its JSON5 value.
    fn stating(entries: &[(&str, &str)]) -> Box<ConfigState> {
        let mut cfg = ConfigState::default();
        for (key, value) in entries {
            let value = wz_session_core::json5::parse(value).expect("a JSON5 value");
            cfg.insert_value(key, value);
        }
        Box::new(cfg)
    }

    /// A session holds the `queries_default_timeout` its configuration states, which a query
    /// whose call states none waits, and upstream's ten seconds where it states none (the
    /// CONTROL). Turned red by an open that leaves the key out of the session's defaults.
    #[cfg(all(feature = "peer", feature = "query"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_holds_the_query_timeout_its_configuration_states() {
        let alone = |extra: &[(&str, &str)]| {
            let mut entries = vec![
                ("mode", "\"peer\""),
                ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
                ("scouting/multicast/enabled", "false"),
            ];
            entries.extend_from_slice(extra);
            open_config(stating(&entries), NO_SHM_CLIENTS).expect("a listening peer opens")
        };
        let unstated = alone(&[]);
        assert_eq!(unstated.queries_default_timeout_ms(), 10_000, "CONTROL");
        let stated = alone(&[("queries_default_timeout", "1234")]);
        assert_eq!(stated.queries_default_timeout_ms(), 1234);
        let opts = crate::get::with_session_timeout(
            wz_session_core::query_options::QueryOptions::default(),
            stated.queries_default_timeout_ms(),
        );
        assert_eq!(
            opts.timeout_ms,
            wz_session_core::query_options::QueryOptions::default()
                .with_timeout_ms(1234)
                .timeout_ms
        );
    }

    /// A read looks awake as long as the process's variable states, in microseconds, zero among
    /// them, and as long as the build says where the variable is unset or states no count. Turned
    /// red by a variable left unread, or one that cannot turn the looks off.
    #[cfg(feature = "concurrent-reads")]
    #[test]
    fn a_read_looks_awake_as_long_as_the_variable_states() {
        let us = core::time::Duration::from_micros;
        assert_eq!(read_spin(None), us(READ_SPIN_US));
        assert_eq!(read_spin(Some(b"not a number")), us(READ_SPIN_US));
        assert_eq!(read_spin(Some(b"\xff")), us(READ_SPIN_US));
        assert_eq!(read_spin(Some(b" 7 ")), us(7));
        assert_eq!(read_spin(Some(b"0")), us(0));
    }

    /// A client of zenoh's default document (`z_config_default`, its batch zenoh's own) whose one
    /// endpoint refuses its dial is a session that could not be established: the engine dialled
    /// it and reached nothing. Turned red by a build whose links hold less than the document's
    /// batch (the open is refused before it dials), and by an open that answers without a link.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_of_the_default_document_whose_endpoint_refuses_it_opens_nothing() {
        let dead = wz_host_test_support::refusing_port();
        let endpoint = CString::new(format!("[\"tcp/{}\"]", dead.addr())).unwrap();
        let (mode, client) = (
            CString::new("mode").unwrap(),
            CString::new("\"client\"").unwrap(),
        );
        let connect = CString::new("connect/endpoints").unwrap();
        // SAFETY: the pointers are locals of the test's; the config is taken by `take_config`.
        let cfg = unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            for (key, value) in [(&mode, &client), (&connect, &endpoint)] {
                assert_eq!(
                    crate::config::zc_config_insert_json5(
                        crate::config::z_config_loan_mut(&mut cfg),
                        key.as_ptr(),
                        value.as_ptr()
                    ),
                    Z_OK
                );
            }
            let mut session: z_owned_session_t = std::mem::zeroed();
            crate::session::take_config(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            )
            .expect("the config is taken")
        };
        let refused = open_config(cfg, NO_SHM_CLIENTS).err();
        assert!(
            matches!(refused, Some(NotOpened::Engine(OpenError::Unreachable(_)))),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_ENETWORK));
    }

    /// A config this engine refuses by its key fails the open before anything is dialled: a peer
    /// in a build without `peer`, and a client with nothing to dial. The peer's case is the
    /// library's feature and not the engine crate's, which a dependency of the test build may
    /// widen. Turned red by an open that dials as a client what it was told is a peer, by a
    /// library without `peer` that listens because its engine crate can, or by a build that
    /// refuses a role it carries.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_config_the_engine_does_not_carry_is_refused_by_its_key() {
        let peer = || {
            stating(&[
                ("mode", "\"peer\""),
                ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
            ])
        };
        assert_eq!(
            Build::CARRIES.peer,
            cfg!(feature = "peer"),
            "the peer role is the library's feature"
        );
        if cfg!(feature = "peer") {
            let read = plan_of(&peer()).err();
            assert_eq!(read, None, "a peer of a build that listens is read");
        } else {
            let refused = open_config(peer(), NO_SHM_CLIENTS).err();
            assert!(
                matches!(refused, Some(NotOpened::Read(OpenRefusal::RoleNotInBuild))),
                "{refused:?}"
            );
            assert_eq!(refused.map(|refused| refused.code()), Some(Z_EINVAL));
        }
        let nothing = open_config(
            stating(&[
                ("mode", "\"client\""),
                ("scouting/multicast/enabled", "false"),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(nothing, Some(NotOpened::Read(OpenRefusal::NothingToDial))),
            "{nothing:?}"
        );
        assert_eq!(nothing.map(|refused| refused.code()), Some(Z_ENETWORK));
    }

    /// A session of the zenoh-c preset reads its faces from several threads at once, as zenoh reads
    /// each link of a transport on a task of its own: a document that states no policy opens with
    /// `concurrent-reads` on in a library with the feature of that name, one that states it off
    /// keeps one reader, and a library without the feature has only the one reader: the engine is
    /// taken without its defaults, so its reads lead and follow each other only where the library
    /// names them. Turned red by a zenoh-c own value of the policy that is not on, a document's off
    /// that does not reach the session, or an engine whose defaults carry the reads whatever the
    /// library names. A library without the feature refuses a document that states the policy,
    /// which only its build decides there.
    #[test]
    fn a_session_of_the_zenoh_c_preset_reads_its_faces_from_several_threads() {
        use wz_session_core::policy::{ConcurrentReads, Original};
        use wz_session_core::policy_binding::PolicyValue;

        let client = vec![
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", "[\"tcp/127.0.0.1:7447\"]".to_owned()),
        ];
        // The policies an open plans from a config the doors wrote `entries` into.
        let planned = |entries: &[(&str, String)]| {
            // SAFETY: the config and the session are locals of the closure's; the config is taken
            // by `take_config`.
            let cfg = unsafe {
                let mut cfg = config_stating(entries);
                let mut session: z_owned_session_t = std::mem::zeroed();
                crate::session::take_config(
                    &mut session,
                    (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                )
                .expect("the config is taken")
            };
            plan_of(&cfg)
        };
        let carried = cfg!(feature = "concurrent-reads");
        let unstated =
            !ConcurrentReads::STATED && !ConcurrentReads::own_allowance_stated(Original::ZenohC);
        if unstated {
            assert_eq!(
                ConcurrentReads::DOMAIN.contains(ConcurrentReads::On),
                carried,
                "the library carries reads that lead and follow each other with its feature alone"
            );
            let policy = planned(&client).expect("the document plans").session_policy;
            assert_eq!(policy.concurrent_reads(), carried);
        }
        let mut one_reader = client.clone();
        one_reader.push((
            "zext",
            r#"{ policies: { "concurrent-reads": "off" } }"#.to_owned(),
        ));
        if carried {
            let policy = planned(&one_reader)
                .expect("the document plans")
                .session_policy;
            assert!(!policy.concurrent_reads());
        } else {
            // A build whose domain is the one reader decides the policy itself.
            assert!(
                matches!(planned(&one_reader), Err(OpenRefusal::Policies)),
                "a statement of a policy only the build decides is refused"
            );
        }
    }

    /// A session of the zenoh-c preset rejoins a link's fragmented messages in the engine's own
    /// stage, as zenoh rejoins a transport's in one growing buffer for each reliability: a
    /// document that states no policy opens with `reassembly-router` off, a library with the feature
    /// of that name carries its on, which a document turns on, and a library without it refuses a
    /// document that states it, which only its build decides there. Turned red by a library that
    /// takes the engine's Router whatever it names, or a document's on that does not reach the
    /// session.
    #[test]
    #[ignore = "judges the library in a graph of its own features, which a workspace build joins \
                with its neighbours'; run by run-ci Layer C1ch"]
    fn a_session_of_the_zenoh_c_preset_rejoins_in_the_router_only_where_named() {
        use wz_session_core::policy::ReassemblyRouter;
        use wz_session_core::policy_binding::PolicyValue;

        let client = vec![
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", "[\"tcp/127.0.0.1:7447\"]".to_owned()),
        ];
        // The policies an open plans from a config the doors wrote `entries` into.
        let planned = |entries: &[(&str, String)]| {
            // SAFETY: the config and the session are locals of the closure's; the config is taken
            // by `take_config`.
            let cfg = unsafe {
                let mut cfg = config_stating(entries);
                let mut session: z_owned_session_t = std::mem::zeroed();
                crate::session::take_config(
                    &mut session,
                    (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                )
                .expect("the config is taken")
            };
            plan_of(&cfg)
        };
        let carried = cfg!(feature = "reassembly-router");
        assert_eq!(
            ReassemblyRouter::DOMAIN.contains(ReassemblyRouter::On),
            carried,
            "the library carries the Router with its feature alone"
        );
        if ReassemblyRouter::DEFAULT == ReassemblyRouter::Off {
            let policy = planned(&client).expect("the document plans").session_policy;
            assert!(!policy.reassembly_router());
        }
        let mut router = client.clone();
        router.push((
            "zext",
            r#"{ policies: { "reassembly-router": "on" } }"#.to_owned(),
        ));
        if carried {
            let policy = planned(&router).expect("the document plans").session_policy;
            assert!(policy.reassembly_router());
        } else {
            assert!(
                matches!(planned(&router), Err(OpenRefusal::Policies)),
                "a statement of a policy only the build decides is refused"
            );
        }
    }

    /// The session machine under this library's engine closes on a peer's expired lease with a
    /// Close exactly when the library names `lease-expiry-close`: zenoh's transport ends such a link
    /// with nothing sent, and zenoh-c's session is zenoh's. Turned red by an engine taken with
    /// features that carry the Close whatever the library names (its defaults do).
    #[test]
    #[ignore = "judges the library in a graph of its own features, which a workspace build joins \
                with its neighbours'; run by run-ci Layer C1ch"]
    fn lease_expiry_closes_exactly_where_the_library_names_it() {
        assert_eq!(
            wz_session_core::close_reason::LEASE_EXPIRY_CLOSES,
            cfg!(feature = "lease-expiry-close")
        );
    }

    /// Only a client with no endpoint to dial looks for a node, and only where it scouts: one that
    /// states an endpoint dials it, a peer listens, and a client whose scouting is off has nothing
    /// to dial. Turned red by a lookup run for an open that states where to go.
    #[cfg(all(feature = "peer", feature = "scout"))]
    #[test]
    fn only_a_client_with_nothing_to_dial_looks_for_a_node() {
        let planned =
            |entries: &[(&str, &str)]| plan_of(&stating(entries)).expect("the document plans");
        use wz_capi_coop::open_plan::lookup_of;
        assert!(lookup_of(&planned(&[("mode", "\"client\"")])).is_some());
        assert!(lookup_of(&planned(&[
            ("mode", "\"client\""),
            ("connect/endpoints", "[\"tcp/127.0.0.1:7447\"]"),
        ]))
        .is_none());
        assert!(lookup_of(&planned(&[
            ("mode", "\"peer\""),
            ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
        ]))
        .is_none());
        assert!(plan_of(&stating(&[
            ("mode", "\"client\""),
            ("scouting/multicast/enabled", "false"),
        ]))
        .is_err());
    }

    /// A client's lookup that finds nobody within `scouting/timeout` fails its open as a session
    /// that could not be established, once the timeout has passed, refused as no node found at the
    /// dial walk's first row, the lookup's. Turned red by a lookup that gave up early, opened a
    /// session to nothing, or was refused as a dial.
    #[cfg(feature = "scout")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_lookup_that_finds_nobody_fails_the_open_after_the_timeout() {
        use wz_capi_coop::{EndpointAt, EndpointRefusal, Refusal};

        let started = std::time::Instant::now();
        let refused = open_config(
            stating(&[
                ("mode", "\"client\""),
                ("scouting/multicast/address", "\"239.255.77.32:7532\""),
                ("scouting/timeout", "200"),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        let took = started.elapsed();
        assert!(
            matches!(
                refused,
                Some(NotOpened::Engine(OpenError::Unreachable(EndpointRefusal {
                    endpoint: EndpointAt::Dial(0),
                    why: Refusal::NoNodeFound,
                })))
            ),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_ENETWORK));
        assert!(
            took >= std::time::Duration::from_millis(199),
            "gave up after {took:?}"
        );
    }

    /// A session whose document asks for the lean transport (`transport/unicast/lowlatency`, QoS
    /// off) opens, as zenoh-c's does, since upstream builds that transport into every library;
    /// the CONTROL is the same document asking for QoS beside it, which zenoh refuses at the open.
    /// Turned red by an engine built without the lean transport, which refuses the first open by
    /// its mode.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_that_asks_for_the_lean_transport_opens() {
        let asking = |qos: &str| {
            open_config(
                stating(&[
                    ("mode", "\"peer\""),
                    ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
                    ("scouting/multicast/enabled", "false"),
                    ("transport/unicast/qos/enabled", qos),
                    ("transport/unicast/lowlatency", "true"),
                ]),
                NO_SHM_CLIENTS,
            )
        };
        let lean = asking("false");
        assert!(lean.is_ok(), "{:?}", lean.err());
        let both = asking("true").err();
        assert_eq!(
            both.map(|refused| refused.code()),
            Some(Z_ENETWORK),
            "CONTROL"
        );
    }

    /// A peer whose scouting group the host will not bind is a session that could not be
    /// established, as zenoh's open fails on its multicast bind: Linux binds no link-local IPv6
    /// group that names no interface. Turned red by a refusal read as a setting the open cannot
    /// honour (`Z_EINVAL`), which zenoh-c never answers for an open that failed.
    #[cfg(all(feature = "peer-scouting", target_os = "linux"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_peer_whose_scouting_group_the_host_refuses_could_not_be_established() {
        let address = format!("\"[ff02::231]:{}\"", wz_host_test_support::free_port());
        let refused = open_config(
            stating(&[
                ("mode", "\"peer\""),
                ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
                ("scouting/multicast/enabled", "true"),
                ("scouting/multicast/address", address.as_str()),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(refused, Some(NotOpened::Engine(OpenError::ScoutAnswer))),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_ENETWORK));
    }

    /// A peer that scouts finds the peer that answers its Scout and connects to it at the port it
    /// listens on, as zenoh's peer autoconnects, and its open, which states nothing to dial,
    /// returns once that node is reached, well within `scouting/delay`: the found peer answers
    /// and does not scout, the finding one scouts and answers nobody, and the group is one of the
    /// test's, heard on the loopback interface. The CONTROL is a peer whose
    /// autoconnect names only routers: it finds nobody it connects to and its open waits the delay
    /// out. Turned red by a peer that answers no Scout, one that connects to nothing it finds, or
    /// an open that returns before its start condition or its delay.
    #[cfg(feature = "peer-scouting")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_peer_connects_to_the_peer_that_answers_its_scout() {
        use std::time::{Duration, Instant};

        use wz_session_core::credential_identity::canonical_zid;

        let group = format!("\"239.255.77.36:{}\"", wz_host_test_support::free_port());
        let peer = |zid: &str, scouts: &str, answers: &str, delay: &str| {
            open_config(
                stating(&[
                    ("mode", "\"peer\""),
                    ("id", zid),
                    ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
                    ("scouting/multicast/address", group.as_str()),
                    ("scouting/multicast/interface", "\"127.0.0.1\""),
                    ("scouting/multicast/autoconnect", scouts),
                    ("scouting/multicast/listen", answers),
                    ("scouting/gossip/enabled", "false"),
                    ("scouting/delay", delay),
                ]),
                NO_SHM_CLIENTS,
            )
        };
        let reaches_found = |session: &SessionHandle| {
            session
                .peer_identities()
                .iter()
                .any(|(zid, _)| canonical_zid(zid) == [0xa1])
        };
        let found = peer("\"a1\"", "[]", "true", "0").expect("the found peer opens");
        assert!(found.peer_identities().is_empty(), "nobody yet");

        let started = Instant::now();
        let alone = peer("\"c3\"", "[\"router\"]", "false", "300").expect("CONTROL opens");
        assert!(
            started.elapsed() >= Duration::from_millis(299),
            "CONTROL: an open with nobody to reach returned before its delay"
        );
        assert!(!reaches_found(&alone), "CONTROL: a peer was connected to");

        let started = Instant::now();
        let finding =
            peer("\"b2\"", "[\"peer\"]", "false", "5000").expect("the finding peer opens");
        assert!(
            started.elapsed() < Duration::from_millis(5000),
            "the open waited out its delay with a node reached"
        );
        assert!(
            reaches_found(&finding),
            "the peer that answered was not reached"
        );
    }

    /// Two peers that each dial a third and nothing else come to hold a face to each other, which
    /// the third told them of: the gossip of the cooperative engine, under the policy the plan
    /// resolved for a document that states none. Turned red by a gossip the build carries and
    /// the open does not hand the engine, or a peer with no face to dial the node it is told of.
    #[cfg(feature = "gossip")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn two_peers_a_third_tells_of_each_other_connect() {
        use wz_session_core::credential_identity::canonical_zid;

        let hub_at = format!("tcp/127.0.0.1:{}", wz_host_test_support::free_port());
        let peer = |zid: &str, dial: Option<&str>| {
            let listened = format!(
                "[\"{}\"]",
                dial.map_or(hub_at.as_str(), |_| "tcp/127.0.0.1:0")
            );
            let dialled = dial.map(|at| format!("[\"{at}\"]"));
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                ("id", format!("\"{zid}\"")),
                ("listen/endpoints", listened),
                ("scouting/multicast/enabled", "false".to_owned()),
            ];
            if let Some(dialled) = dialled {
                entries.push(("connect/endpoints", dialled));
            }
            let entries: Vec<(&str, &str)> = entries
                .iter()
                .map(|(key, value)| (*key, value.as_str()))
                .collect();
            open_config(stating(&entries), NO_SHM_CLIENTS).expect("the peer opens")
        };
        let holds = |session: &SessionHandle, zid: u8| {
            session
                .peer_identities()
                .iter()
                .any(|(held, _)| canonical_zid(held) == [zid])
        };
        let _hub = peer("a1", None);
        let b = peer("b2", Some(&hub_at));
        let c = peer("c3", Some(&hub_at));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !(holds(&b, 0xc3) && holds(&c, 0xb2)) {
            assert!(
                std::time::Instant::now() < deadline,
                "B and C were not introduced: {:?} {:?}",
                b.peer_identities(),
                c.peer_identities()
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// A router's open is held `scouting/delay` in full whether or not it scouts, as zenoh's
    /// `start_router` ends. Turned red by a router open that returns before its delay.
    #[cfg(feature = "router-node")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_routers_open_is_held_for_its_scouting_delay() {
        let started = std::time::Instant::now();
        let router = open_config(
            stating(&[
                ("mode", "\"router\""),
                ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
                ("scouting/multicast/enabled", "false"),
                ("scouting/gossip/enabled", "false"),
                ("scouting/delay", "200"),
                // A router stamps by default, which a build without a clock refuses.
                ("timestamping/enabled", "false"),
            ]),
            NO_SHM_CLIENTS,
        );
        assert!(router.is_ok(), "{:?}", router.err());
        assert!(started.elapsed() >= std::time::Duration::from_millis(199));
    }

    /// A peer opened by `z_open` that listens on the loopback and states `group`, on a port of
    /// its own, for its scouting group by the loopback interface; and the open of a client with no
    /// endpoint to dial that scouts the same group for `timeout_ms`. `check` reads the peer's
    /// open code and the client's open while the peer is still open.
    #[cfg(all(feature = "peer", feature = "scout"))]
    fn a_client_scouts_for_a_peer(
        group: &str,
        timeout_ms: &str,
        check: impl FnOnce(ZResult, Result<SessionHandle, NotOpened>),
    ) {
        let address = format!("\"{group}:{}\"", wz_host_test_support::free_port());
        let listen = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        // SAFETY: the session is a local of the test's, dropped by move.
        let (code, mut peer) = unsafe {
            open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", listen),
                ("scouting/multicast/enabled", "true".to_owned()),
                ("scouting/multicast/address", address.clone()),
                ("scouting/multicast/interface", "\"127.0.0.1\"".to_owned()),
            ])
        };
        check(
            code,
            open_config(
                stating(&[
                    ("mode", "\"client\""),
                    ("scouting/multicast/address", address.as_str()),
                    ("scouting/multicast/interface", "\"127.0.0.1\""),
                    ("scouting/timeout", timeout_ms),
                ]),
                NO_SHM_CLIENTS,
            ),
        );
        // SAFETY: the session is the test's own, dropped once.
        unsafe {
            z_session_drop(
                (&mut peer as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
            )
        };
    }

    /// A peer of a build that answers Scouts (`peer-scouting`) is found on its scouting group, as zenoh's
    /// peer is: a client with no endpoint to dial that scouts the group opens to it. Turned red by
    /// a session that leaves its group unanswered, whose client's lookup waits out its timeout.
    #[cfg(feature = "peer-scouting")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_finds_a_peer_that_answers_its_scouting_group() {
        a_client_scouts_for_a_peer("239.255.77.34", "5000", |code, found| {
            assert_eq!(code, Z_OK, "the peer opens");
            let found = found.expect("the client opens to the peer that answered");
            assert_eq!(found.peer_identities().len(), 1);
        });
    }

    /// A peer of a build without `peer-scouting` answers nobody on its scouting group, though the
    /// build's own scout asks there: a client that scouts the group the peer states finds no node
    /// and its open fails once its time is up. The CONTROL is the test above, the same two opens of
    /// a build whose peer answers. Turned red by a peer that answers with its scouting left out.
    #[cfg(all(feature = "peer", feature = "scout", not(feature = "peer-scouting")))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_peer_without_its_scouting_is_found_by_no_client() {
        a_client_scouts_for_a_peer("239.255.77.35", "300", |code, found| {
            assert_eq!(code, Z_OK, "the peer opens");
            assert!(found.is_err(), "a client found a peer that answers nobody");
        });
    }

    /// A peer of a build without `peer-scouting` uses its scouting group for nothing, whatever its
    /// document says: it opens on a group the host would refuse its bind (Linux binds no link-local
    /// IPv6 group that names no interface), where a peer that scouts fails its open, and a peer
    /// that dials it reaches it. The start window is the role's still: the dialling peer's open
    /// returns once that node is reached, well within its `scouting/delay`, and one that dials a
    /// port nobody listens on (the CONTROL) waits the delay out. Turned red by a peer that binds
    /// its group, or by a window that went with the scouting.
    #[cfg(all(feature = "peer", not(feature = "peer-scouting"), target_os = "linux"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_peer_without_its_scouting_listens_dials_and_holds_its_window() {
        use std::time::{Duration, Instant};

        let group = format!("\"[ff02::231]:{}\"", wz_host_test_support::free_port());
        // A listener on the loopback in every peer: one that holds none waits for its dial in front.
        let peer = |connect: &str, listen: &str, delay: &str| {
            open_config(
                stating(&[
                    ("mode", "\"peer\""),
                    ("connect/endpoints", connect),
                    ("listen/endpoints", listen),
                    ("scouting/multicast/enabled", "true"),
                    ("scouting/multicast/address", group.as_str()),
                    ("scouting/delay", delay),
                ]),
                NO_SHM_CLIENTS,
            )
        };
        let any = "[\"tcp/127.0.0.1:0\"]";
        let at = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let nobody = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());

        let started = Instant::now();
        let alone = peer(&nobody, any, "300").expect("CONTROL opens");
        assert!(
            started.elapsed() >= Duration::from_millis(299),
            "CONTROL: an open with nobody to reach returned before its delay"
        );
        assert!(alone.peer_identities().is_empty(), "CONTROL");

        let listening = peer("[]", &at, "0").expect("the listening peer opens");
        let started = Instant::now();
        let dialling = peer(&at, any, "5000").expect("the dialling peer opens");
        assert!(
            started.elapsed() < Duration::from_millis(5000),
            "the open waited out its delay with its node reached"
        );
        assert_eq!(dialling.peer_identities().len(), 1);
        drop(listening);
    }

    /// A client that found its node by scouting and loses it looks again under the
    /// `lookup-after-loss` policy, and opens a face to the node that answers next; with the policy
    /// off it stays without a node, as zenoh's client does, while that node answers all along (the
    /// CONTROL, read first). Turned red by a client that looks again with the policy off, or one
    /// that does not with it on.
    #[cfg(feature = "peer-scouting")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_looks_again_once_it_lost_its_node_under_the_policy() {
        use std::time::{Duration, Instant};

        let address = format!("\"239.255.77.36:{}\"", wz_host_test_support::free_port());
        let peer = || {
            let listen = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
            open_config(
                stating(&[
                    ("mode", "\"peer\""),
                    ("listen/endpoints", listen.as_str()),
                    ("scouting/multicast/enabled", "true"),
                    ("scouting/multicast/address", address.as_str()),
                    ("scouting/multicast/interface", "\"127.0.0.1\""),
                ]),
                NO_SHM_CLIENTS,
            )
            .expect("the peer opens")
        };
        let client = |again: &str| {
            let policies = format!(r#"{{ policies: {{ "lookup-after-loss": "{again}" }} }}"#);
            open_config(
                stating(&[
                    ("mode", "\"client\""),
                    ("scouting/multicast/address", address.as_str()),
                    ("scouting/multicast/interface", "\"127.0.0.1\""),
                    ("scouting/timeout", "5000"),
                    ("zext", policies.as_str()),
                ]),
                NO_SHM_CLIENTS,
            )
            .expect("the client finds the peer")
        };
        let reaches = |client: &SessionHandle, peer: &SessionHandle, within: Duration| {
            let until = Instant::now() + within;
            loop {
                let zid = peer.zid();
                let reached = client.peer_identities().iter().any(|(seen, _)| {
                    wz_session_core::credential_identity::canonical_zid(seen)
                        == wz_session_core::credential_identity::canonical_zid(&zid)
                });
                if reached || Instant::now() >= until {
                    return reached;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        for (again, looks) in [("off", false), ("on", true)] {
            let first = peer();
            let looking = client(again);
            assert!(
                reaches(&looking, &first, Duration::from_secs(5)),
                "{again}: found first"
            );
            drop(first);
            let next = peer();
            assert_eq!(
                reaches(
                    &looking,
                    &next,
                    Duration::from_secs(if looks { 10 } else { 2 })
                ),
                looks,
                "lookup-after-loss {again}"
            );
        }
    }

    /// Through the door: a refused open leaves the slot a gravestone, which reads as closed and
    /// drops as nothing, and no slot or no config is `Z_ENULL` with the config left to its
    /// owner. The refusal is a client's with nothing to dial, which every build of this engine
    /// refuses. Turned red by a handle written for a session that was not opened.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_refused_open_leaves_a_gravestone_and_a_missing_slot_is_null() {
        // SAFETY: the pointers are null or locals of the test's.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            for (key, value) in [
                ("mode", "\"client\""),
                ("scouting/multicast/enabled", "false"),
            ] {
                let key = CString::new(key).unwrap();
                let value = CString::new(value).unwrap();
                assert_eq!(
                    crate::config::zc_config_insert_json5(
                        crate::config::z_config_loan_mut(&mut cfg),
                        key.as_ptr(),
                        value.as_ptr()
                    ),
                    Z_OK
                );
            }
            let mut session: z_owned_session_t = std::mem::zeroed();
            let code = z_open(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                std::ptr::null(),
            );
            assert_eq!(code, Z_ENETWORK);
            assert!(session.handle.is_null(), "a gravestone");
            assert!(cfg.handle.is_null(), "the config was taken");
            assert!(z_session_is_closed(z_session_loan(&session)));
            z_session_drop((&mut session as *mut z_owned_session_t).cast());
            assert_eq!(
                z_open(&mut session, std::ptr::null_mut(), std::ptr::null()),
                Z_ENULL
            );
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                z_open(
                    std::ptr::null_mut(),
                    (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                    std::ptr::null(),
                ),
                Z_ENULL
            );
            assert!(!cfg.handle.is_null(), "the config is not taken");
            z_config_drop((&mut cfg as *mut z_owned_config_t).cast());
        }
    }

    /// A config already dropped, in its gravestone state, is refused with `Z_EINVAL` and the session
    /// left a gravestone, as zenoh-c's `z_open` refuses a config it is not provided
    /// (zenoh-c `src/session.rs` @ `crate::report_error!("Config not provided");`); a null pointer,
    /// which zenoh-c's references cannot be, stays `Z_ENULL`. Turned red by a gravestone answered
    /// as a null pointer.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_dropped_config_is_refused_as_one_not_provided() {
        // SAFETY: the pointers are locals of the test's.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            z_config_drop((&mut cfg as *mut z_owned_config_t).cast());
            let mut session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(
                    &mut session,
                    (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                    std::ptr::null(),
                ),
                Z_EINVAL
            );
            assert!(session.handle.is_null(), "a gravestone");
            assert!(z_session_is_closed(z_session_loan(&session)));
        }
    }

    /// The engine's refusals in zenoh-c's two codes: an open that could not be established is
    /// `Z_ENETWORK`, a setting it cannot honour `Z_EINVAL`. Turned red by a mapping that swaps
    /// the two.
    #[test]
    fn the_engines_refusals_are_zenoh_cs_two_codes() {
        assert_eq!(NotOpened::Engine(OpenError::NoEndpoint).code(), Z_ENETWORK);
        assert_eq!(
            NotOpened::Engine(OpenError::PartialConnectivity).code(),
            Z_ENETWORK
        );
        assert_eq!(NotOpened::Engine(OpenError::HeapRefused).code(), Z_ENETWORK);
        #[cfg(windows)]
        assert_eq!(
            NotOpened::Engine(OpenError::NoWait { code: 1450 }).code(),
            Z_ENETWORK
        );
        assert_eq!(NotOpened::ReadTask.code(), Z_ENETWORK);
        #[cfg(feature = "peer-scouting")]
        assert_eq!(NotOpened::Engine(OpenError::ScoutAnswer).code(), Z_ENETWORK);
        #[cfg(feature = "transport_multilink")]
        assert_eq!(
            NotOpened::Engine(OpenError::MultiLinkKey).code(),
            Z_ENETWORK
        );
        #[cfg(feature = "zenoh-c-shared-memory")]
        assert_eq!(NotOpened::Engine(OpenError::ShmSegment).code(), Z_ENETWORK);
        assert_eq!(
            NotOpened::Engine(OpenError::KeyIdsOverLimit {
                stated: 2,
                limit: 1
            })
            .code(),
            Z_EINVAL
        );
        assert_eq!(
            NotOpened::Planned(PlanNotOpened::Refused(OpenRefusal::NothingToDial)).code(),
            Z_ENETWORK
        );
        assert_eq!(
            NotOpened::Planned(PlanNotOpened::NotInBuild(
                wz_session_core::transport_mode::UnsupportedCapability {
                    capability: "compression",
                    feature: "transport-compression",
                }
            ))
            .code(),
            Z_EINVAL
        );
        assert_eq!(
            NotOpened::Planned(PlanNotOpened::EndpointKey("iface")).code(),
            Z_EINVAL
        );
    }

    /// The bytes a client's links wrote for one put of `len` bytes of a repeated byte to a peer, the
    /// two sessions opened with `transport/unicast/compression/enabled` set to `compressed`: the
    /// client's transmit counter, which counts what its links wrote after compression, read before
    /// the put and once the peer's subscriber has the whole payload.
    #[cfg(all(feature = "peer", feature = "transport_compression", feature = "stats"))]
    fn wire_bytes_of_one_put(compressed: bool, len: usize) -> usize {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let compression = (
            "transport/unicast/compression/enabled",
            compressed.to_string(),
        );
        let heard: &'static Heard = Box::leak(Box::default());
        let sent_bytes = |session: &z_owned_session_t| {
            // SAFETY: a live session of the test's.
            let handle = unsafe { crate::session::session_handle(z_session_loan(session)) }
                .expect("an open session");
            handle.engine_ref().transport_stats().tx.bytes
        };
        // SAFETY: every handle is a local of this function's, used on this thread and dropped by
        // move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
                compression.clone(),
            ]);
            assert_eq!(code, Z_OK, "the peer listens, compression {compressed}");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
                compression,
            ]);
            assert_eq!(
                code, Z_OK,
                "the client reaches the peer, compression {compressed}"
            );

            let key = CString::new("wz/coop/compressed").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let put = |len: usize| {
                let mut payload = payload_of(len);
                crate::put::z_put(
                    z_session_loan(&client),
                    ke,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            };
            let mut at_peer = subscribe(&peer, ke, heard);
            // The subscriber's declaration has reached the client once a small put is heard, so
            // the measured put is routed to it the first time it is sent.
            assert!(send_until_heard(heard, || put(1)), "a put reached the peer");
            // The small puts sent while the declaration was on its way were each written before
            // `send_until_heard` returned and arrive ahead of the measured one on the one link, so
            // the last payload heard is the measured one once it has arrived.
            let before = sent_bytes(&client);
            assert_eq!(put(len), Z_OK);
            let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while heard.bytes.load(Ordering::SeqCst) != len && std::time::Instant::now() < stall {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(
                heard.bytes.load(Ordering::SeqCst),
                len,
                "the payload arrived whole"
            );
            let wrote = sent_bytes(&client) - before;

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
            wrote
        }
    }

    /// Two sessions whose config turns `transport/unicast/compression/enabled` on write a payload
    /// of one repeated byte in far fewer bytes than the same pair with it off, the CONTROL, writes
    /// it: the counter counts what the links wrote after compression, and the control's write
    /// holds the whole payload. Turned red by a build whose engine does not carry the compression
    /// its config asks for (the open is refused), by an open that leaves the document's
    /// compression out of the engine's config (both write the payload whole), and by a link that
    /// offers compression and writes its batches uncompressed.
    #[cfg(all(feature = "peer", feature = "transport_compression", feature = "stats"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_that_asks_for_compression_writes_a_repeated_payload_in_fewer_bytes() {
        // Half a batch, carried in one batch the peer reads whole.
        let len = wz_session_core::limits::SessionLimits::defaults().pico_unicast_batch_bytes() / 2;
        let plain = wire_bytes_of_one_put(false, len);
        assert!(
            plain >= len,
            "CONTROL: {plain} bytes written for a {len}-byte payload"
        );
        let compressed = wire_bytes_of_one_put(true, len);
        assert!(
            compressed * 4 < plain,
            "compressed {compressed} bytes against {plain} uncompressed for {len} bytes"
        );
    }

    /// A build without `transport_compression` refuses a config that turns compression on, by the
    /// capability its engine does not carry, `Z_EINVAL`, before anything is dialled, rather than
    /// open links that run uncompressed. Turned red by a build whose engine says it carries the
    /// compression without carrying it.
    #[cfg(not(feature = "transport_compression"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_compression_refuses_a_config_that_asks_for_it() {
        let refused = open_config(
            stating(&[
                ("mode", "\"client\""),
                ("connect/endpoints", "[\"tcp/127.0.0.1:1\"]"),
                ("transport/unicast/compression/enabled", "true"),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(
                refused,
                Some(NotOpened::Planned(PlanNotOpened::NotInBuild(
                    wz_session_core::transport_mode::UnsupportedCapability {
                        capability: "compression",
                        ..
                    }
                )))
            ),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_EINVAL));
    }

    /// A peer that dials both endpoints another peer listens on, the two asking for two links to
    /// one peer (`transport/unicast/max_links`), holds one transport to it over two links: the
    /// listener lists the dialler's transport once and two links of it, and a put the dialler
    /// makes reaches the listener's subscriber. Turned red by a build whose engine does not carry
    /// the multilink extension, which refuses the open (`Z_EINVAL`), and by a second link that
    /// does not join the transport its peer already has (a second transport, or one link).
    #[cfg(all(
        feature = "peer",
        feature = "transport_multilink",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_peer_that_dials_twice_holds_one_transport_over_two_links() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::events::{
            z_closure_link, z_closure_transport, z_info_links, z_info_transports,
            z_moved_closure_link_t, z_moved_closure_transport_t, z_owned_closure_link_t,
            z_owned_closure_transport_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        type Listed = std::sync::Mutex<Vec<[u8; 16]>>;
        let (first, second) = (
            wz_host_test_support::free_port(),
            wz_host_test_support::free_port(),
        );
        let links = ("transport/unicast/max_links", "2".to_owned());
        let quiet = ("scouting/multicast/enabled", "false".to_owned());
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
        // each closure's context is 'static.
        unsafe {
            let (code, mut listener) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                (
                    "listen/endpoints",
                    format!("[\"tcp/127.0.0.1:{first}\", \"tcp/127.0.0.1:{second}\"]"),
                ),
                links.clone(),
                quiet.clone(),
            ]);
            assert_eq!(code, Z_OK, "the peer that listens twice opens");
            let (code, mut dialler) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                (
                    "connect/endpoints",
                    format!("[\"tcp/127.0.0.1:{first}\", \"tcp/127.0.0.1:{second}\"]"),
                ),
                links,
                quiet,
            ]);
            assert_eq!(code, Z_OK, "the peer that dials twice opens");
            let dialler_zid = crate::zid::z_info_zid(z_session_loan(&dialler)).id;

            let links_of = |session: &z_owned_session_t| {
                let listed: &'static Listed = Box::leak(Box::default());
                let mut closure: z_owned_closure_link_t = std::mem::zeroed();
                z_closure_link(
                    &mut closure,
                    Some(list_link),
                    None,
                    (listed as *const Listed).cast_mut().cast(),
                );
                assert_eq!(
                    z_info_links(
                        z_session_loan(session),
                        (&mut closure as *mut z_owned_closure_link_t)
                            .cast::<z_moved_closure_link_t>(),
                        std::ptr::null_mut(),
                    ),
                    Z_OK
                );
                listed.lock().unwrap().clone()
            };
            let transports_of = |session: &z_owned_session_t| {
                let listed: &'static Listed = Box::leak(Box::default());
                let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
                z_closure_transport(
                    &mut closure,
                    Some(list_transport),
                    None,
                    (listed as *const Listed).cast_mut().cast(),
                );
                assert_eq!(
                    z_info_transports(
                        z_session_loan(session),
                        (&mut closure as *mut z_owned_closure_transport_t)
                            .cast::<z_moved_closure_transport_t>(),
                    ),
                    Z_OK
                );
                listed.lock().unwrap().clone()
            };
            assert!(
                within_stall(|| links_of(&listener).len() == 2),
                "the listener holds two links: its links {:?} and transports {:?}, the dialler's \
                 links {:?} and transports {:?}",
                links_of(&listener),
                transports_of(&listener),
                links_of(&dialler),
                transports_of(&dialler),
            );
            assert_eq!(
                links_of(&listener),
                vec![dialler_zid; 2],
                "both are the dialler's"
            );
            assert_eq!(
                transports_of(&listener),
                vec![dialler_zid],
                "one transport holds the two links"
            );

            let key = CString::new("wz/coop/multilink").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_listener = subscribe(&listener, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(5);
                    crate::put::z_put(
                        z_session_loan(&dialler),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the dialler's put reached the listener's subscriber"
            );

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_listener as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut dialler as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut listener as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// What a link-events closure was told, into the `Told` at `context`: the zid of the peer of
    /// each link put, and of each deleted.
    #[cfg(all(
        feature = "transport_multilink",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    unsafe extern "C" fn tell_link(
        event: *mut crate::events::z_loaned_link_event_t,
        context: *mut std::ffi::c_void,
    ) {
        use crate::events::{z_link_event_kind, z_link_event_link, z_link_zid};
        // SAFETY: as `tell_transport`.
        unsafe {
            let told = &*(context as *const Told);
            let zid = z_link_zid(z_link_event_link(event)).id;
            let into = if z_link_event_kind(event) == crate::abi::Z_SAMPLE_KIND_PUT {
                &told.up
            } else {
                &told.down
            };
            into.lock().unwrap().push(zid);
        }
    }

    /// A listener of `session`'s links that tells `told`, reporting none already up.
    #[cfg(all(
        feature = "transport_multilink",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    unsafe fn listen_links(
        session: &z_owned_session_t,
        told: &'static Told,
    ) -> crate::events::z_owned_link_events_listener_t {
        use crate::events::{
            z_closure_link_event, z_declare_link_events_listener, z_moved_closure_link_event_t,
            z_owned_closure_link_event_t, z_owned_link_events_listener_t,
        };
        // SAFETY: as `listen_transports`.
        unsafe {
            let mut closure: z_owned_closure_link_event_t = std::mem::zeroed();
            z_closure_link_event(
                &mut closure,
                Some(tell_link),
                None,
                (told as *const Told).cast_mut().cast(),
            );
            let mut listener: z_owned_link_events_listener_t = std::mem::zeroed();
            assert_eq!(
                z_declare_link_events_listener(
                    z_session_loan(session),
                    &mut listener,
                    (&mut closure as *mut z_owned_closure_link_event_t)
                        .cast::<z_moved_closure_link_event_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            listener
        }
    }

    /// A link that joins a transport that stands is a link event alone, as upstream tells a link
    /// added to a transport (`zenoh/src/api/connectivity.rs` @
    /// `fn new_link(&self, link: zenoh_link::Link) {`): the listener of a peer that dials it at
    /// two endpoints is told two links put and one transport put, and as the dialler closes two
    /// links deleted and one transport. Turned red by a joined link told to no link listener (one
    /// link put), or to the transport listener as a transport of its own (two transports put).
    #[cfg(all(
        feature = "peer",
        feature = "transport_multilink",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_link_that_joins_a_transport_is_a_link_event_and_no_transport_event() {
        use crate::abi::z_moved_session_t;
        use crate::events::{
            z_moved_link_events_listener_t, z_moved_transport_events_listener_t,
            z_owned_link_events_listener_t, z_owned_transport_events_listener_t,
            z_undeclare_link_events_listener, z_undeclare_transport_events_listener,
        };

        let (first, second) = (
            wz_host_test_support::free_port(),
            wz_host_test_support::free_port(),
        );
        let both = format!("[\"tcp/127.0.0.1:{first}\", \"tcp/127.0.0.1:{second}\"]");
        let links = ("transport/unicast/max_links", "2".to_owned());
        let quiet = ("scouting/multicast/enabled", "false".to_owned());
        let links_told: &'static Told = Box::leak(Box::default());
        let transports_told: &'static Told = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
        // each closure's context is 'static.
        unsafe {
            let (code, mut listener) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", both.clone()),
                links.clone(),
                quiet.clone(),
            ]);
            assert_eq!(code, Z_OK, "the peer that listens twice opens");
            let mut of_links = listen_links(&listener, links_told);
            let mut of_transports = listen_transports(&listener, transports_told, false);
            let (code, mut dialler) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("connect/endpoints", both),
                links,
                quiet,
            ]);
            assert_eq!(code, Z_OK, "the peer that dials twice opens");
            let dialler_zid = crate::zid::z_info_zid(z_session_loan(&dialler)).id;

            assert!(
                within_stall(|| links_told.up.lock().unwrap().len() == 2),
                "the listener is told two links: links {:?}, transports {:?}",
                links_told.up.lock().unwrap(),
                transports_told.up.lock().unwrap(),
            );
            assert_eq!(*links_told.up.lock().unwrap(), vec![dialler_zid; 2]);
            assert_eq!(
                *transports_told.up.lock().unwrap(),
                vec![dialler_zid],
                "one transport put"
            );

            z_session_drop((&mut dialler as *mut z_owned_session_t).cast::<z_moved_session_t>());
            assert!(
                within_stall(|| links_told.down.lock().unwrap().len() == 2
                    && !transports_told.down.lock().unwrap().is_empty()),
                "the listener is told both links went: links {:?}, transports {:?}",
                links_told.down.lock().unwrap(),
                transports_told.down.lock().unwrap(),
            );
            assert_eq!(*links_told.down.lock().unwrap(), vec![dialler_zid; 2]);
            assert_eq!(
                *transports_told.down.lock().unwrap(),
                vec![dialler_zid],
                "one transport deleted"
            );

            assert_eq!(
                z_undeclare_link_events_listener(
                    (&mut of_links as *mut z_owned_link_events_listener_t)
                        .cast::<z_moved_link_events_listener_t>()
                ),
                Z_OK
            );
            assert_eq!(
                z_undeclare_transport_events_listener(
                    (&mut of_transports as *mut z_owned_transport_events_listener_t)
                        .cast::<z_moved_transport_events_listener_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut listener as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A build without `transport_multilink` refuses a config that asks for more than one link to
    /// a peer, by the capability its engine does not carry, `Z_EINVAL`, before anything is
    /// dialled, rather than open a session that holds one link where the config asked for more.
    /// Turned red by a build whose engine says it carries the extension without carrying it.
    #[cfg(not(feature = "transport_multilink"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_multilink_refuses_a_config_that_asks_for_more_links() {
        let refused = open_config(
            stating(&[
                ("mode", "\"client\""),
                ("connect/endpoints", "[\"tcp/127.0.0.1:1\"]"),
                ("transport/unicast/max_links", "2"),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(
                refused,
                Some(NotOpened::Planned(PlanNotOpened::NotInBuild(
                    wz_session_core::transport_mode::UnsupportedCapability {
                        capability: "multilink",
                        ..
                    }
                )))
            ),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_EINVAL));
    }

    /// A closure context that counts how often its `drop` ran.
    unsafe extern "C" fn count_drop(context: *mut std::ffi::c_void) {
        // SAFETY: every context handed to this is a live `AtomicUsize` of the test's.
        unsafe { &*(context as *const std::sync::atomic::AtomicUsize) }
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    unsafe extern "C" fn no_sample(
        _sample: *const crate::abi::z_loaned_sample_t,
        _context: *mut std::ffi::c_void,
    ) {
    }

    /// The publication and subscription doors reach a session through the port, and answer
    /// `Z_ENULL` for one that is not there with nothing declared and what they were moved let go
    /// of: the payload taken, the closure's `drop` run once, the publisher and the subscriber left
    /// in their gravestone state. Turned red by a door the cooperative build does not hold, one
    /// that reads the slot of a session that is not there, or one that keeps a moved value.
    #[test]
    fn the_pubsub_doors_answer_a_session_that_is_not_there() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_closure_sample_t, z_owned_bytes_t, z_owned_closure_sample_t,
            z_owned_publisher_t, z_owned_subscriber_t, z_view_keyexpr_t,
        };
        use crate::bytes::{z_bytes_copy_from_str, z_internal_bytes_check};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::publisher::{z_declare_publisher, z_internal_publisher_check};
        use crate::put::{z_delete, z_put};
        use crate::sub::{z_closure_sample, z_declare_subscriber, z_internal_subscriber_check};

        let dropped = std::sync::atomic::AtomicUsize::new(0);
        // SAFETY: the pointers are null or locals of the test's, live for every call.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let loaned = z_session_loan(&session);
            let key = CString::new("wz/coop/doors").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(loaned, &mut publisher, ke, std::ptr::null_mut()),
                Z_ENULL
            );
            assert!(!z_internal_publisher_check(&publisher), "a gravestone");

            let text = CString::new("payload").unwrap();
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
            assert_eq!(
                z_put(
                    loaned,
                    ke,
                    (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert!(!z_internal_bytes_check(&payload), "the payload was taken");
            assert_eq!(z_delete(loaned, ke, std::ptr::null_mut()), Z_ENULL);

            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            z_closure_sample(
                &mut closure,
                Some(no_sample),
                Some(count_drop),
                (&dropped as *const std::sync::atomic::AtomicUsize)
                    .cast_mut()
                    .cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    loaned,
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert!(!z_internal_subscriber_check(&subscriber), "a gravestone");
            assert_eq!(
                dropped.load(std::sync::atomic::Ordering::SeqCst),
                1,
                "the closure was let go of once"
            );
        }
    }

    /// The session's information doors answer a session that is not there as zenoh-c does: no
    /// id, `Z_ENULL` for the time and for the peers, the time written empty and the peers' closure
    /// let go of once. Turned red by a door the cooperative build does not hold, or one that keeps
    /// the closure it was moved.
    #[test]
    fn the_info_doors_answer_a_session_that_is_not_there() {
        use crate::timestamp::{z_timestamp_new, z_timestamp_t};
        use crate::zid::{
            z_closure_zid, z_info_peers_zid, z_info_routers_zid, z_info_zid, z_moved_closure_zid_t,
            z_owned_closure_zid_t,
        };

        let dropped = std::sync::atomic::AtomicUsize::new(0);
        // SAFETY: the pointers are locals of the test's, live for every call.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let loaned = z_session_loan(&session);
            assert_eq!(z_info_zid(loaned).id, [0u8; 16]);

            let mut stamp = z_timestamp_t {
                _time: 7,
                _id: [7; 16],
            };
            assert_eq!(z_timestamp_new(&mut stamp, loaned), Z_ENULL);
            assert_eq!((stamp._time, stamp._id), (0, [0; 16]), "written empty");

            for enumerate in [z_info_peers_zid, z_info_routers_zid] {
                let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
                z_closure_zid(
                    &mut closure,
                    None,
                    Some(count_drop),
                    (&dropped as *const std::sync::atomic::AtomicUsize)
                        .cast_mut()
                        .cast(),
                );
                assert_eq!(
                    enumerate(
                        loaned,
                        (&mut closure as *mut z_owned_closure_zid_t)
                            .cast::<z_moved_closure_zid_t>(),
                    ),
                    Z_ENULL
                );
            }
            assert_eq!(dropped.load(std::sync::atomic::Ordering::SeqCst), 2);
        }
    }

    /// A session listening on an endpoint that states a QoS band and class opens, as upstream
    /// reads both into the link's QoS state on every build, whatever the protocol
    /// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs` @
    /// `let metadata = endpoint.metadata();`). Turned red by a library whose engine does not
    /// carry an endpoint's QoS metadata, which refuses the endpoint as one its links cannot honour.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_listening_on_an_endpoint_that_states_a_qos_band_opens() {
        let endpoint = format!(
            "[\"tcp/127.0.0.1:{}?prio=1-5;rel=1\"]",
            wz_host_test_support::free_port()
        );
        // SAFETY: the session is a local of this function's, used on this thread and dropped by
        // move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ]);
            assert_eq!(
                code, Z_OK,
                "an endpoint's QoS band is one this library honours"
            );
            z_session_drop(
                (&mut peer as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
            );
        }
    }

    /// A session of the cooperative engine opened by `z_open` from a config stating `entries`,
    /// with the batch this build's links hold, and the code the open answered.
    unsafe fn open_stating(entries: &[(&str, String)]) -> (ZResult, z_owned_session_t) {
        // SAFETY: the config is a local of this function's, handed on by move.
        unsafe { open_config_of(config_stating(entries)) }
    }

    /// [`open_stating`], the session opened by `open` from the config.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    unsafe fn open_stating_by(
        entries: &[(&str, String)],
        open: impl FnOnce(*mut z_owned_session_t, *mut z_moved_config_t) -> ZResult,
    ) -> (ZResult, z_owned_session_t) {
        // SAFETY: the config is a local of this function's, handed on by move.
        unsafe { open_config_by(config_stating(entries), open) }
    }

    /// A config stating `entries`, with the batch this build's links hold, scouting nothing
    /// unless an entry says otherwise: the tests of this binary run at once, and a peer that
    /// scouted and answered on the default group would find another test's and connect to it.
    unsafe fn config_stating(entries: &[(&str, String)]) -> z_owned_config_t {
        let batch = wz_session_core::limits::SessionLimits::defaults()
            .pico_unicast_batch_bytes()
            .to_string();
        // SAFETY: the config is a local of this function, handed on by move.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let mut stated = vec![("scouting/multicast/enabled", "false".to_owned())];
            stated.extend_from_slice(entries);
            stated.push(("transport/link/tx/batch_size", batch));
            for (key, value) in &stated {
                let key = CString::new(*key).unwrap();
                let value = CString::new(value.as_str()).unwrap();
                assert_eq!(
                    crate::config::zc_config_insert_json5(
                        crate::config::z_config_loan_mut(&mut cfg),
                        key.as_ptr(),
                        value.as_ptr()
                    ),
                    Z_OK
                );
            }
            cfg
        }
    }

    /// The session `z_open` opens from `cfg`, and the code it answered.
    unsafe fn open_config_of(cfg: z_owned_config_t) -> (ZResult, z_owned_session_t) {
        // SAFETY: the config is handed on by move.
        unsafe {
            open_config_by(cfg, |session, config| {
                z_open(session, config, std::ptr::null())
            })
        }
    }

    /// The session `open` opens from `cfg`, and the code it answered.
    unsafe fn open_config_by(
        mut cfg: z_owned_config_t,
        open: impl FnOnce(*mut z_owned_session_t, *mut z_moved_config_t) -> ZResult,
    ) -> (ZResult, z_owned_session_t) {
        // SAFETY: the config and the session are locals of this function, handed on by move.
        unsafe {
            let mut session: z_owned_session_t = std::mem::zeroed();
            let code = open(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            );
            (code, session)
        }
    }

    /// How many samples a subscriber's closure was handed, and how many bytes the last carried.
    #[derive(Default)]
    struct Heard {
        samples: std::sync::atomic::AtomicUsize,
        bytes: std::sync::atomic::AtomicUsize,
    }

    unsafe extern "C" fn hear(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Heard` of the test's; the sample is the door's, live
        // for this call.
        unsafe {
            let heard = &*(context as *const Heard);
            let len = crate::bytes::z_bytes_len(crate::sample::z_sample_payload(sample));
            heard.bytes.store(len, std::sync::atomic::Ordering::SeqCst);
            heard
                .samples
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// A subscriber of `key` on `session` whose samples `heard` counts.
    unsafe fn subscribe(
        session: &z_owned_session_t,
        key: *const crate::abi::z_loaned_keyexpr_t,
        heard: &'static Heard,
    ) -> crate::abi::z_owned_subscriber_t {
        use crate::abi::{z_moved_closure_sample_t, z_owned_closure_sample_t};
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear),
                None,
                (heard as *const Heard).cast_mut().cast(),
            );
            let mut subscriber: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    key,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    }

    /// A payload of `len` bytes, moved into the door it is handed to.
    fn payload_of(len: usize) -> crate::abi::z_owned_bytes_t {
        let text = CString::new("p".repeat(len)).unwrap();
        // SAFETY: the payload is a local, the text NUL-terminated.
        unsafe {
            let mut payload: crate::abi::z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_str(&mut payload, text.as_ptr()),
                Z_OK
            );
            payload
        }
    }

    /// Send by `send` until `heard` counts a sample, within a bound that only names a stall:
    /// the subscriber's declaration reaches the sender's session after the declaring call
    /// returns, and a sample sent before it arrives is routed to no one.
    fn send_until_heard(heard: &Heard, mut send: impl FnMut() -> ZResult) -> bool {
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < stall {
            assert_eq!(send(), Z_OK);
            if heard.samples.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    /// Two sessions of the cooperative engine, a peer that listens and a client that dials it,
    /// carry a publication each way through the doors: the client's `z_put` reaches the peer's
    /// subscriber, and the peer's declared publisher reaches the client's, each with its payload
    /// whole. The engine on both ends is this one; the same doors against a different
    /// implementation are the zenohd lane's. Turned red by a door that publishes or subscribes
    /// beside the port (a put that reaches no face, a subscriber whose declaration is not sent).
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publication_crosses_two_sessions_of_the_engine_each_way() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_publisher_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_publisher_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let to_peer: &'static Heard = Box::leak(Box::default());
        let to_client: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let key = CString::new("wz/coop/crossing").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut at_peer = subscribe(&peer, ke, to_peer);
            assert!(
                send_until_heard(to_peer, || {
                    let mut payload = payload_of(5);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer's subscriber"
            );
            assert_eq!(to_peer.bytes.load(std::sync::atomic::Ordering::SeqCst), 5);

            let mut at_client = subscribe(&client, ke, to_client);
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                crate::publisher::z_declare_publisher(
                    z_session_loan(&peer),
                    &mut publisher,
                    ke,
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            assert!(
                send_until_heard(to_client, || {
                    let mut payload = payload_of(9);
                    crate::publisher::z_publisher_put(
                        crate::publisher::z_publisher_loan(&publisher),
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the peer's publisher reached the client's subscriber"
            );
            assert_eq!(to_client.bytes.load(std::sync::atomic::Ordering::SeqCst), 9);

            assert_eq!(
                crate::publisher::z_undeclare_publisher(
                    (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );
            for subscriber in [&mut at_client, &mut at_peer] {
                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (subscriber as *mut crate::abi::z_owned_subscriber_t)
                            .cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
            }
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A publisher of `key` on `session`, with the options of its declaration.
    #[cfg(feature = "peer")]
    unsafe fn publisher_on(
        session: &z_owned_session_t,
        key: *const crate::abi::z_loaned_keyexpr_t,
        options: *mut crate::publisher::z_publisher_options_t,
    ) -> crate::abi::z_owned_publisher_t {
        // SAFETY: the publisher is a local handed on; the session, the key and the options are the
        // caller's, live for the call.
        unsafe {
            let mut publisher: crate::abi::z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                crate::publisher::z_declare_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    key,
                    options,
                ),
                Z_OK
            );
            publisher
        }
    }

    /// Whether `publisher`'s row keeps the plain way a put of it that brings nothing of its own
    /// goes, once such a put was sent.
    #[cfg(feature = "peer")]
    unsafe fn goes_plain(publisher: &crate::abi::z_owned_publisher_t) -> bool {
        // SAFETY: the publisher is the caller's, live for the call.
        let held = unsafe {
            crate::publisher::publisher_handle(crate::publisher::z_publisher_loan(publisher))
        };
        let state = held.expect("a declared publisher");
        let mut payload = payload_of(1);
        // SAFETY: the publisher is the caller's, live for the call; the payload is a local moved in.
        let put = unsafe {
            crate::publisher::z_publisher_put(
                crate::publisher::z_publisher_loan(publisher),
                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                    .cast::<crate::abi::z_moved_bytes_t>(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(put, Z_OK, "a put to no one is sent");
        state.keeps_plain()
    }

    /// A publisher's put that brings nothing of its own goes the plain way its filter's row keeps,
    /// whatever its key is named by and whether or not a subscriber was declared: zenoh's
    /// publisher is held back by no filter. CONTROL: one a subscriber of its own session wants is
    /// sent with the publisher's options and reaches it, and a publisher that writes to its own
    /// session alone keeps no plain way. Turned red by a publisher that states no plain way or
    /// leaves its filter holding (`publisher::declare_publisher_stated`), or by a bare put sent
    /// the plain way past the session's own subscriber, or left unsent where it is not plain
    /// (`PublisherState::put_bare`).
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publishers_bare_put_goes_the_plain_way_with_no_subscriber_declared() {
        use crate::abi::{
            z_moved_keyexpr_t, z_moved_publisher_t, z_moved_session_t, z_owned_keyexpr_t,
            z_owned_publisher_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{
            z_declare_keyexpr, z_keyexpr_drop, z_keyexpr_loan, z_view_keyexpr_from_str,
            z_view_keyexpr_loan,
        };

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let key = CString::new("wz/coop/plain").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(z_session_loan(&peer), &mut declared, ke),
                Z_OK
            );

            let mut by_text = publisher_on(&peer, ke, std::ptr::null_mut());
            let mut by_id = publisher_on(&peer, z_keyexpr_loan(&declared), std::ptr::null_mut());
            assert!(goes_plain(&by_text), "no subscriber holds it back");
            assert!(goes_plain(&by_id), "on a key the caller declared");
            assert!(goes_plain(&by_text), "and again, from its plan");

            let mut options: crate::publisher::z_publisher_options_t = std::mem::zeroed();
            crate::publisher::z_publisher_options_default(&mut options);
            options.allowed_destination = crate::publisher::ZC_LOCALITY_SESSION_LOCAL;
            let mut own = publisher_on(&peer, ke, &mut options);
            assert!(!goes_plain(&own), "CONTROL: it asks no one");
            crate::publisher::z_undeclare_publisher(
                (&mut own as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>(),
            );

            #[cfg(feature = "local-subscriber")]
            {
                use crate::abi::{z_moved_subscriber_t, z_owned_subscriber_t};
                let heard: &'static Heard = Box::leak(Box::default());
                let mut subscriber = subscribe(&peer, ke, heard);
                assert!(
                    send_until_heard(heard, || {
                        let mut payload = payload_of(4);
                        crate::publisher::z_publisher_put(
                            crate::publisher::z_publisher_loan(&by_text),
                            (&mut payload as *mut crate::abi::z_owned_bytes_t)
                                .cast::<crate::abi::z_moved_bytes_t>(),
                            std::ptr::null_mut(),
                        )
                    }),
                    "its bare put reaches the session's own subscriber"
                );
                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (&mut subscriber as *mut z_owned_subscriber_t)
                            .cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
                assert!(goes_plain(&by_text), "its subscriber gone");
            }

            for publisher in [&mut by_text, &mut by_id] {
                assert_eq!(
                    crate::publisher::z_undeclare_publisher(
                        (publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                    ),
                    Z_OK
                );
            }
            z_keyexpr_drop((&mut declared as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A publisher of a session whose clock stamps what it publishes sends no plain put, which
    /// carries no time. Turned red by `publisher::declare_publisher_stated` reading no clock.
    #[cfg(all(feature = "peer", feature = "timestamping"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_stamping_sessions_publisher_sends_no_plain_put() {
        use crate::abi::{
            z_moved_publisher_t, z_moved_session_t, z_owned_publisher_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
                ("timestamping/enabled", "true".to_owned()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let key = CString::new("wz/coop/stamped").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut publisher =
                publisher_on(&peer, z_view_keyexpr_loan(&view), std::ptr::null_mut());
            assert!(!goes_plain(&publisher), "its puts are stamped");
            crate::publisher::z_undeclare_publisher(
                (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>(),
            );
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// Put on `key` from `session` every 50 ms until `heard` counts a sample or `within` has
    /// passed: whether a sample arrived.
    #[cfg(feature = "gossip")]
    fn put_until_heard(
        session: &z_owned_session_t,
        key: *const crate::abi::z_loaned_keyexpr_t,
        heard: &Heard,
        within: std::time::Duration,
    ) -> bool {
        let deadline = std::time::Instant::now() + within;
        while std::time::Instant::now() < deadline {
            let mut payload = payload_of(3);
            // SAFETY: the payload is a local handed on by move; the session and the key are the
            // caller's, live for the call.
            let code = unsafe {
                crate::put::z_put(
                    z_session_loan(session),
                    key,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t)
                        .cast::<crate::abi::z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            };
            assert_eq!(code, Z_OK);
            if heard.samples.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        heard.samples.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    /// A hub of this engine that listens on loopback and two leaves that each dial it and nothing
    /// else, multicast scouting off on all three, the hub's config stating `hub` besides. The
    /// leaf that subscribes listens on a loopback port of its own; the one that publishes listens
    /// nowhere, and a peer forwards nothing it hears from one peer to another, so a sample of the
    /// publishing leaf reaches the other only over a link it dialled to where the hub told it the
    /// other is. Whether a sample arrived within `within`.
    #[cfg(feature = "gossip")]
    fn leaves_meet(key: &str, hub: &[(&str, String)], within: std::time::Duration) -> bool {
        use crate::abi::{z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let at = |port: u16| format!("[\"tcp/127.0.0.1:{port}\"]");
        let hub_port = wz_host_test_support::free_port();
        let leaf_port = wz_host_test_support::free_port();
        let node = |listen: String, connect: Option<String>| {
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                ("scouting/multicast/enabled", "false".to_owned()),
                ("listen/endpoints", listen),
            ];
            entries.extend(connect.map(|connect| ("connect/endpoints", connect)));
            entries
        };
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let mut hub_entries = node(at(hub_port), None);
            hub_entries.extend(hub.iter().cloned());
            let (code, mut hub) = open_stating(&hub_entries);
            assert_eq!(code, Z_OK, "the hub listens");
            let (code, mut listening) = open_stating(&node(at(leaf_port), Some(at(hub_port))));
            assert_eq!(code, Z_OK, "the leaf that listens dials the hub");
            let (code, mut silent) = open_stating(&node("[]".to_owned(), Some(at(hub_port))));
            assert_eq!(code, Z_OK, "the leaf that listens nowhere dials the hub");

            let key = CString::new(key).unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut subscriber = subscribe(&listening, ke, heard);
            let arrived = put_until_heard(&silent, ke, heard, within);

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            for session in [&mut silent, &mut listening, &mut hub] {
                z_session_drop((session as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
            arrived
        }
    }

    /// THE CONTROL of the introduction below: the same three sessions with the hub's config
    /// turning gossip off, so nothing tells the publishing leaf where the other is, and no sample
    /// of it arrives. Turned red by a path between the leaves that is not gossip (a hub that
    /// forwards between its peers), or a hub that gossips whatever its config says.
    #[cfg(feature = "gossip")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_hub_told_not_to_gossip_introduces_no_one() {
        assert!(
            !leaves_meet(
                "wz/coop/gossip/hub-off",
                &[("scouting/gossip/enabled", "false".to_owned())],
                std::time::Duration::from_secs(3),
            ),
            "the hub's gossip is off and the leaves met anyway"
        );
    }

    /// A leaf that listens is introduced to one that does not by the hub both dialled, on this
    /// engine: the hub tells the leaf that listens nowhere where the other listens, it dials it,
    /// and what it puts the other hears. Turned red by a session whose gossip is not held under
    /// its policy (`CoopConfig::gossip` left `None`), or whose told node is not dialled.
    #[cfg(feature = "gossip")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_leaf_is_introduced_to_another_by_the_hub_both_dialled() {
        assert!(
            leaves_meet(
                "wz/coop/gossip/introduced",
                &[],
                std::time::Duration::from_secs(10),
            ),
            "the leaf that listens nowhere never reached the one that listens: the hub did not \
             tell it where the other is, or it did not dial it"
        );
    }

    /// A client of this engine dials a peer listening on `udp/` and its put reaches the peer's
    /// subscriber whole, over the host's datagram links `link-udp` gives the engine. A build
    /// without it neither lists nor opens `udp/` (`the_scheme_door_lists_what_the_sessions_links_open`).
    /// Turned red by a build whose `link-udp` leaves the host's links without their datagram links,
    /// whose dial of a `udp/` locator is refused.
    #[cfg(all(feature = "peer", feature = "link-udp"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_dials_a_udp_peer_and_its_put_reaches_it() {
        let endpoint = format!("[\"udp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        put_reaches_a_udp_peer(&endpoint);
    }

    /// As [`a_client_dials_a_udp_peer_and_its_put_reaches_it`], the peer listening on and the
    /// client dialling an endpoint that names the loopback device (`#iface=lo`): under zenoh-c's
    /// `udp-interface-bind`, `device`, each socket is bound to that device, as zenoh's UDP link
    /// binds it, and the put still reaches the peer. Turned red by an open that refuses the key, as
    /// it did before the engine carried it, or a socket bound where the loopback does not reach.
    #[cfg(all(feature = "peer", feature = "link-udp", target_os = "linux"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_dials_a_udp_peer_through_a_named_device_and_its_put_reaches_it() {
        assert_eq!(
            wz_session_core::policy::UdpInterfaceBind::of_original(
                wz_session_core::policy::Original::ZenohC
            ),
            wz_session_core::policy::UdpInterfaceBind::Device
        );
        let endpoint = format!(
            "[\"udp/127.0.0.1:{}#iface=lo\"]",
            wz_host_test_support::free_port()
        );
        put_reaches_a_udp_peer(&endpoint);
    }

    /// A peer of this engine listens on `endpoint`, a client dials it, and the client's put reaches
    /// the peer's subscriber whole.
    #[cfg(all(feature = "peer", feature = "link-udp"))]
    fn put_reaches_a_udp_peer(endpoint: &str) {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = endpoint.to_owned();
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens on udp/");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer over udp/");

            let key = CString::new("wz/coop/datagram").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(7);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer's subscriber"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 7);

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// What an offloaded subscriber's callback saw, the gate its first call waits at, and how many
    /// times its C `drop(context)` ran.
    #[cfg(feature = "rx-callback-offload")]
    #[derive(Default)]
    struct Blocking {
        heard: Heard,
        released: std::sync::atomic::AtomicBool,
        drops: std::sync::atomic::AtomicUsize,
    }

    #[cfg(feature = "rx-callback-offload")]
    unsafe extern "C" fn block_on_first(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        use std::sync::atomic::Ordering;
        // SAFETY: the context is a leaked `Blocking` of the test's; the sample is the door's, live
        // for this call.
        unsafe {
            let blocking = &*(context as *const Blocking);
            hear(sample, (&blocking.heard as *const Heard).cast_mut().cast());
            if blocking.heard.samples.load(Ordering::SeqCst) == 1 {
                let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
                while !blocking.released.load(Ordering::SeqCst) && std::time::Instant::now() < stall
                {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }
    }

    #[cfg(feature = "rx-callback-offload")]
    unsafe extern "C" fn count_blocking_drop(context: *mut std::ffi::c_void) {
        // SAFETY: the context is a leaked `Blocking` of the test's.
        unsafe { &*(context as *const Blocking) }
            .drops
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// An offloaded subscriber whose callback is busy holds up its own lane and nothing else: while
    /// it blocks on its first sample, the session's read task goes on, and a plain subscriber of
    /// the same session hears the client's puts on another key. Undeclaring the offloaded one waits
    /// for its thread, so its C `drop(context)` has run when the undeclare returns. Turned red by an
    /// offloaded callback run on the read task (the plain subscriber hears nothing while it blocks)
    /// and by an undeclare that leaves the thread running.
    #[cfg(all(feature = "peer", feature = "rx-callback-offload"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn an_offloaded_callback_that_blocks_holds_up_nothing_but_its_own_lane() {
        use std::sync::atomic::Ordering;

        use crate::abi::{
            z_moved_bytes_t, z_moved_closure_sample_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_closure_sample_t, z_owned_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::offload::{
            wz_capi_c_declare_subscriber_offloaded, wz_capi_c_offload_options_t,
            WZ_CAPI_C_OVERLOAD_REJECT,
        };

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let blocking: &'static Blocking = Box::leak(Box::default());
        let to_plain: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let (slow_key, plain_key) = (
                CString::new("wz/coop/offload/slow").unwrap(),
                CString::new("wz/coop/offload/plain").unwrap(),
            );
            let mut slow_view: z_view_keyexpr_t = std::mem::zeroed();
            let mut plain_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut slow_view, slow_key.as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_view_keyexpr_from_str(&mut plain_view, plain_key.as_ptr()),
                Z_OK
            );
            let (slow, plain) = (
                z_view_keyexpr_loan(&slow_view),
                z_view_keyexpr_loan(&plain_view),
            );

            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(block_on_first),
                Some(count_blocking_drop),
                (blocking as *const Blocking).cast_mut().cast(),
            );
            let mut offloaded: z_owned_subscriber_t = std::mem::zeroed();
            let reject = wz_capi_c_offload_options_t {
                overload: WZ_CAPI_C_OVERLOAD_REJECT,
            };
            assert_eq!(
                wz_capi_c_declare_subscriber_offloaded(
                    z_session_loan(&peer),
                    &mut offloaded,
                    slow,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                    &reject,
                ),
                Z_OK
            );
            let mut at_plain = subscribe(&peer, plain, to_plain);
            let put = |key| {
                let mut payload = payload_of(3);
                crate::put::z_put(
                    z_session_loan(&client),
                    key,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            };

            assert!(
                send_until_heard(&blocking.heard, || put(slow)),
                "the offloaded callback took the client's put"
            );
            assert!(
                send_until_heard(to_plain, || put(plain)),
                "the plain subscriber heard while the offloaded callback blocked"
            );
            assert_eq!(
                blocking.heard.samples.load(Ordering::SeqCst),
                1,
                "the offloaded callback is still on its first sample"
            );

            blocking.released.store(true, Ordering::SeqCst);
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut offloaded as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            assert_eq!(
                blocking.drops.load(Ordering::SeqCst),
                1,
                "the undeclare waited for the thread, which dropped the callback"
            );
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_plain as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// The session answers the bound its senders refuse by, which is none, and a put far past its
    /// links' batch and past what the peer rejoins is answered as sent: the sender fragments it and
    /// refuses nothing for its size, and the session carries the next put as before. Turned red by
    /// a door that answers a bound the sender does not hold, or a sender that refuses a value for
    /// its size.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn the_session_bounds_no_message_and_its_sender_refuses_none_for_size() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::limits::wz_capi_c_session_max_message_bytes;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let mut bound = 7usize;
            assert_eq!(
                wz_capi_c_session_max_message_bytes(z_session_loan(&client), &mut bound),
                Z_OK
            );
            assert_eq!(
                bound,
                usize::MAX,
                "the session refuses no message for its size"
            );

            let key = CString::new("wz/coop/weight").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            let put = |len: usize| {
                let mut payload = payload_of(len);
                crate::put::z_put(
                    z_session_loan(&client),
                    ke,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            };
            assert!(
                send_until_heard(heard, || put(3)),
                "the client's put reached the peer"
            );
            let batch =
                wz_session_core::limits::SessionLimits::defaults().pico_unicast_batch_bytes();
            assert_eq!(
                put(3 * batch),
                Z_OK,
                "a value past the batch is sent, not refused"
            );
            heard.samples.store(0, std::sync::atomic::Ordering::SeqCst);
            assert!(
                send_until_heard(heard, || put(5)),
                "the session carries the next put"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 5);

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// What a transport-events closure was told: the zid of each transport that came up, and of
    /// each that went down.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    #[derive(Default)]
    struct Told {
        up: std::sync::Mutex<Vec<[u8; 16]>>,
        down: std::sync::Mutex<Vec<[u8; 16]>>,
    }

    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    unsafe extern "C" fn tell_transport(
        event: *mut crate::events::z_loaned_transport_event_t,
        context: *mut std::ffi::c_void,
    ) {
        use crate::events::{z_transport_event_kind, z_transport_event_transport, z_transport_zid};
        // SAFETY: the context is a leaked `Told` of the test's; the event is the door's, live for
        // this call.
        unsafe {
            let told = &*(context as *const Told);
            let zid = z_transport_zid(z_transport_event_transport(event)).id;
            let into = if z_transport_event_kind(event) == crate::abi::Z_SAMPLE_KIND_PUT {
                &told.up
            } else {
                &told.down
            };
            into.lock().unwrap().push(zid);
        }
    }

    /// A listener of `session`'s transports that tells `told`, reporting those already up when
    /// `history`.
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    unsafe fn listen_transports(
        session: &z_owned_session_t,
        told: &'static Told,
        history: bool,
    ) -> crate::events::z_owned_transport_events_listener_t {
        use crate::events::{
            z_closure_transport_event, z_declare_transport_events_listener,
            z_moved_closure_transport_event_t, z_owned_closure_transport_event_t,
            z_owned_transport_events_listener_t, z_transport_events_listener_options_t,
        };
        // SAFETY: the closure and the listener are locals handed on; the context is 'static.
        unsafe {
            let mut closure: z_owned_closure_transport_event_t = std::mem::zeroed();
            z_closure_transport_event(
                &mut closure,
                Some(tell_transport),
                None,
                (told as *const Told).cast_mut().cast(),
            );
            let mut listener: z_owned_transport_events_listener_t = std::mem::zeroed();
            let options = z_transport_events_listener_options_t { history };
            assert_eq!(
                z_declare_transport_events_listener(
                    z_session_loan(session),
                    &mut listener,
                    (&mut closure as *mut z_owned_closure_transport_event_t)
                        .cast::<z_moved_closure_transport_event_t>(),
                    &options,
                ),
                Z_OK
            );
            listener
        }
    }

    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    unsafe extern "C" fn list_transport(
        transport: *mut crate::events::z_loaned_transport_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked list of the test's; the transport is the door's.
        unsafe {
            let listed = &*(context as *const std::sync::Mutex<Vec<[u8; 16]>>);
            listed
                .lock()
                .unwrap()
                .push(crate::events::z_transport_zid(transport).id);
        }
    }

    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    unsafe extern "C" fn list_link(
        link: *mut crate::events::z_loaned_link_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: as `list_transport`.
        unsafe {
            let listed = &*(context as *const std::sync::Mutex<Vec<[u8; 16]>>);
            listed
                .lock()
                .unwrap()
                .push(crate::events::z_link_zid(link).id);
        }
    }

    /// The link and transport doors read the engine's faces through the port: a peer's
    /// transport listener is told the client's transport when the client dials it and when the
    /// client closes, and the peer lists the client's transport and its link while it stands. The
    /// CONTROL is two listeners declared while the client stands: the one without history is told
    /// nothing of it, the one with history is told it at once. Turned red by a door that reads no
    /// face of the engine, a watch the engine never tells, or a history that is not reported.
    #[cfg(all(feature = "peer", not(feature = "zenoh-c-no-unstable-api")))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn the_transport_and_link_doors_read_the_sessions_faces() {
        use crate::abi::z_moved_session_t;
        use crate::events::{
            z_closure_link, z_closure_transport, z_info_links, z_info_transports,
            z_moved_closure_link_t, z_moved_closure_transport_t,
            z_moved_transport_events_listener_t, z_owned_closure_link_t,
            z_owned_closure_transport_t, z_owned_transport_events_listener_t,
            z_undeclare_transport_events_listener,
        };

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let before: &'static Told = Box::leak(Box::default());
        let late: &'static Told = Box::leak(Box::default());
        let with_history: &'static Told = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let mut first = listen_transports(&peer, before, false);
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let client_zid = crate::zid::z_info_zid(z_session_loan(&client)).id;
            assert!(
                within_stall(|| before.up.lock().unwrap().contains(&client_zid)),
                "the peer's listener is told the client's transport"
            );

            let mut second = listen_transports(&peer, late, false);
            let mut third = listen_transports(&peer, with_history, true);
            assert_eq!(
                *with_history.up.lock().unwrap(),
                vec![client_zid],
                "CONTROL: a listener with history is told the standing transport at once"
            );
            assert!(
                late.up.lock().unwrap().is_empty(),
                "CONTROL: one without history is told nothing of it"
            );

            let transports: &'static std::sync::Mutex<Vec<[u8; 16]>> = Box::leak(Box::default());
            let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
            z_closure_transport(
                &mut closure,
                Some(list_transport),
                None,
                (transports as *const std::sync::Mutex<Vec<[u8; 16]>>)
                    .cast_mut()
                    .cast(),
            );
            assert_eq!(
                z_info_transports(
                    z_session_loan(&peer),
                    (&mut closure as *mut z_owned_closure_transport_t)
                        .cast::<z_moved_closure_transport_t>(),
                ),
                Z_OK
            );
            assert_eq!(*transports.lock().unwrap(), vec![client_zid]);

            let links: &'static std::sync::Mutex<Vec<[u8; 16]>> = Box::leak(Box::default());
            let mut closure: z_owned_closure_link_t = std::mem::zeroed();
            z_closure_link(
                &mut closure,
                Some(list_link),
                None,
                (links as *const std::sync::Mutex<Vec<[u8; 16]>>)
                    .cast_mut()
                    .cast(),
            );
            assert_eq!(
                z_info_links(
                    z_session_loan(&peer),
                    (&mut closure as *mut z_owned_closure_link_t).cast::<z_moved_closure_link_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            assert_eq!(
                *links.lock().unwrap(),
                vec![client_zid],
                "one link, the client's"
            );

            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            assert!(
                within_stall(|| before.down.lock().unwrap().contains(&client_zid)),
                "the peer's listener is told the client's transport went"
            );

            for listener in [&mut first, &mut second, &mut third] {
                assert_eq!(
                    z_undeclare_transport_events_listener(
                        (listener as *mut z_owned_transport_events_listener_t)
                            .cast::<z_moved_transport_events_listener_t>()
                    ),
                    Z_OK
                );
            }
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A client of the cooperative engine dials a `udp/` endpoint where the build dials them
    /// (`link-udp`), and a put it makes over that link reaches the subscriber of the peer that
    /// listens there whole. Turned red by host links without their datagram links, which refuse
    /// the endpoint by its scheme.
    #[cfg(all(feature = "peer", feature = "link-udp"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_reaches_a_peer_over_udp() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = format!("[\"udp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens on udp/");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer over udp/");

            let key = CString::new("wz/coop/udp").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(7);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer's subscriber"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 7);
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A build that dials no `udp/` (`link-udp` off) refuses a client's `udp/` endpoint at its
    /// open, as a scheme its links do not carry. The CONTROL is the build with it, which reaches a
    /// peer there (`a_client_reaches_a_peer_over_udp`).
    #[cfg(not(feature = "link-udp"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_udp_refuses_a_udp_endpoint() {
        let endpoint = format!("[\"udp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        // SAFETY: the session is a local of the test's, dropped by move.
        unsafe {
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_ne!(code, Z_OK, "the udp/ endpoint is refused");
            z_session_drop(
                (&mut client as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
            );
        }
    }

    /// A peer's listener socket is given the buffers the config states for `tcp/` links, and an
    /// endpoint's own `#config` is laid over them key by key, each read back from the kernel
    /// against a socket asked for the same sizes; a peer that states none keeps the kernel's own
    /// (the CONTROL). Turned red by the host's dial made without the plan's layer (`tcp_dial`
    /// handed `StreamBuffers::NONE` in `open_planned`).
    #[cfg(all(feature = "peer", target_os = "linux"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_peers_listener_takes_the_configs_buffers_under_its_endpoints() {
        use wz_host_test_support::socket_buffers::{asked, of_listener};

        let listened = |endpoint: &str, stated: &[(&str, String)]| {
            let port = wz_host_test_support::free_port();
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                (
                    "listen/endpoints",
                    format!("[\"tcp/127.0.0.1:{port}{endpoint}\"]"),
                ),
            ];
            entries.extend(stated.iter().cloned());
            // SAFETY: the session is a local of the test's, dropped by move.
            unsafe {
                let (code, mut peer) = open_stating(&entries);
                assert_eq!(code, Z_OK, "the peer listens");
                let buffers = of_listener(port);
                z_session_drop(
                    (&mut peer as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
                );
                buffers
            }
        };
        let stated = asked(8192, 16384);
        assert_ne!(
            listened("", &[]).receive,
            stated.receive,
            "CONTROL: the kernel's own buffer differs"
        );
        let config = [
            ("transport/link/tcp/so_sndbuf", "8192".to_owned()),
            ("transport/link/tcp/so_rcvbuf", "16384".to_owned()),
        ];
        assert_eq!(listened("", &config), stated);
        assert_eq!(
            listened("#so_rcvbuf=32768", &config),
            asked(8192, 32768),
            "the endpoint's own over the config's"
        );
    }

    /// A socket path of this test process alone, short enough for every row's locator.
    #[cfg(unix)]
    fn unix_socket_path(tag: &str) -> String {
        format!("/tmp/wz-cc-{}-{tag}.sock", std::process::id())
    }

    /// Whether a client that dials `endpoint` (a JSON list) reaches the peer listening there, and
    /// a put it makes over that link arrives whole at the peer's subscriber of `key`.
    #[cfg(all(feature = "peer", feature = "transport_unixsock-stream", unix))]
    fn a_put_crosses(endpoint: &str, key: &str) {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.to_owned()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens on {endpoint}");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint.to_owned()),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer over {endpoint}");

            let key = CString::new(key).unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(9);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer's subscriber over {endpoint}"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 9);
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// Whether `endpoint` (a JSON list) is refused at the open, to listen on and to dial alike, as
    /// a scheme the build's links do not carry.
    #[cfg(all(
        feature = "peer",
        any(
            not(feature = "transport_ws"),
            not(feature = "transport_serial"),
            all(not(feature = "transport_unixsock-stream"), unix),
            all(not(feature = "transport_unixpipe"), unix)
        )
    ))]
    fn refused_to_listen_and_dial(endpoint: &str) {
        for (mode, key) in [
            ("peer", "listen/endpoints"),
            ("client", "connect/endpoints"),
        ] {
            // SAFETY: the session is a local of the test's, dropped by move.
            unsafe {
                let (code, mut session) =
                    open_stating(&[("mode", format!("\"{mode}\"")), (key, endpoint.to_owned())]);
                assert_ne!(code, Z_OK, "{endpoint} is refused to {key}");
                z_session_drop(
                    (&mut session as *mut z_owned_session_t)
                        .cast::<crate::abi::z_moved_session_t>(),
                );
            }
        }
    }

    /// A client of the cooperative engine dials a `unixsock-stream/` endpoint where the build has
    /// the link (`transport_unixsock-stream`), and a put it makes over that link reaches the
    /// subscriber of the peer that listens there whole. Turned red by host links without the
    /// Unix-domain stream links beside them, which refuse the endpoint by its scheme, or by a
    /// listener the peer's open cannot bind.
    #[cfg(all(feature = "peer", feature = "transport_unixsock-stream", unix))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_reaches_a_peer_over_a_unix_socket() {
        let path = unix_socket_path("put");
        a_put_crosses(&format!("[\"unixsock-stream/{path}\"]"), "wz/coop/unixsock");
        let _ = std::fs::remove_file(format!("{path}.lock"));
    }

    /// A build without the link (`transport_unixsock-stream` off) refuses a `unixsock-stream/`
    /// endpoint at the open, to listen on and to dial alike, as a scheme its links do not carry.
    /// The CONTROL is the build with it, which reaches a peer there
    /// (`a_client_reaches_a_peer_over_a_unix_socket`).
    #[cfg(all(feature = "peer", not(feature = "transport_unixsock-stream"), unix))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_unixsock_refuses_a_unixsock_endpoint() {
        let path = unix_socket_path("refused");
        refused_to_listen_and_dial(&format!("[\"unixsock-stream/{path}\"]"));
        assert!(
            std::fs::symlink_metadata(&path).is_err(),
            "no listener bound the path"
        );
    }

    /// A vsock port of this test process alone, on the machine's own context.
    #[cfg(target_os = "linux")]
    fn vsock_endpoint(tag: u32) -> String {
        format!(
            "[\"vsock/VMADDR_CID_LOCAL:{}\"]",
            40_000 + (std::process::id() % 10_000) * 4 + tag
        )
    }

    /// A client of the cooperative engine dials a `vsock/` endpoint where the build has the link
    /// (`transport_vsock`), and a put it makes over that link reaches the subscriber of the peer
    /// that listens there whole. It runs over the kernel's loopback transport (`vsock_loopback`),
    /// without which it fails by its name. Turned red by host links without the vsock links beside
    /// them, which refuse the endpoint by its scheme, or by a listener the peer's open cannot bind.
    #[cfg(all(feature = "peer", feature = "transport_vsock", target_os = "linux"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_reaches_a_peer_over_vsock() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = vsock_endpoint(0);
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(
                code, Z_OK,
                "the peer listens on vsock/ (the host needs vsock_loopback)"
            );
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer over vsock/");

            let key = CString::new("wz/coop/vsock").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(9);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer's subscriber"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 9);
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A build without the link (`transport_vsock` off) refuses a `vsock/` endpoint at the open,
    /// to listen on and to dial alike, as a scheme its links do not carry. The CONTROL is the build
    /// with it, which reaches a peer there (`a_client_reaches_a_peer_over_vsock`).
    #[cfg(all(
        feature = "peer",
        not(feature = "transport_vsock"),
        target_os = "linux"
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_vsock_refuses_a_vsock_endpoint() {
        let endpoint = vsock_endpoint(1);
        for (mode, key) in [
            ("peer", "listen/endpoints"),
            ("client", "connect/endpoints"),
        ] {
            // SAFETY: the session is a local of the test's, dropped by move.
            unsafe {
                let (code, mut session) =
                    open_stating(&[("mode", format!("\"{mode}\"")), (key, endpoint.clone())]);
                assert_ne!(code, Z_OK, "the vsock/ endpoint is refused to {key}");
                z_session_drop(
                    (&mut session as *mut z_owned_session_t)
                        .cast::<crate::abi::z_moved_session_t>(),
                );
            }
        }
    }

    /// A build without the link (`transport_ws` off) refuses a `ws/` endpoint at the open, to
    /// listen on and to dial alike. The CONTROL is the build with it
    /// (`a_client_reaches_a_peer_over_ws`).
    #[cfg(all(feature = "peer", not(feature = "transport_ws")))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_ws_refuses_a_ws_endpoint() {
        let port = wz_host_test_support::free_port();
        refused_to_listen_and_dial(&format!("[\"ws/127.0.0.1:{port}\"]"));
    }

    /// A build that opens no named FIFO (`transport_unixpipe` off) refuses a `unixpipe/` endpoint
    /// at the open, to listen on and to dial alike. The CONTROL is the build with it
    /// (`a_client_reaches_a_peer_over_unixpipe`).
    #[cfg(all(feature = "peer", not(feature = "transport_unixpipe"), unix))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_unixpipe_refuses_a_unixpipe_endpoint() {
        let path = format!("/tmp/wz-cc-{}-pipe-refused", std::process::id());
        refused_to_listen_and_dial(&format!("[\"unixpipe/{path}\"]"));
        assert!(
            std::fs::symlink_metadata(&path).is_err(),
            "no listener made the FIFO"
        );
    }

    /// A build without serial links (`transport_serial` off) refuses a `serial/` endpoint at the
    /// open, to listen on and to dial alike. The CONTROL is the build with them
    /// (`a_serial_listener_opens_on_a_tty_and_refuses_what_is_none`).
    #[cfg(all(feature = "peer", not(feature = "transport_serial")))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_serial_refuses_a_serial_endpoint() {
        refused_to_listen_and_dial("[\"serial//dev/wz-no-tty#baudrate=115200\"]");
    }

    /// A group no other test joins, on a port of this test's, on the interface the host joins a
    /// group on where the locator names none.
    #[cfg(any(
        all(feature = "multicast-transport", target_os = "linux"),
        all(feature = "peer", not(feature = "multicast-transport")),
        all(feature = "peer", not(feature = "transport_compression"))
    ))]
    fn group_endpoint() -> String {
        format!("udp/239.255.77.14:{}", wz_host_test_support::free_port())
    }

    /// Why a config stating `entries` opens no session, read by opening it again where an open
    /// answered another code than `Z_OK`, so the assertion names the engine's refusal and not
    /// only its code; `None` where the second open does open.
    #[cfg(all(feature = "multicast-transport", target_os = "linux"))]
    fn why_not_opened(entries: &[(&str, String)]) -> Option<NotOpened> {
        // SAFETY: the config and the session are locals of this function's, handed on by move.
        let cfg = unsafe {
            let mut cfg = config_stating(entries);
            let mut session: z_owned_session_t = std::mem::zeroed();
            crate::session::take_config(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            )
            .expect("the config is taken")
        };
        open_config(cfg, NO_SHM_CLIENTS).err()
    }

    /// Two peers of the cooperative engine that listen on one UDP multicast group join it
    /// (`multicast-transport`), and a put of one reaches the other's subscriber over the group
    /// whole. The first also listens on `tcp/` beside the group, as zenoh's runtime holds a group
    /// beside its unicast links. Turned red by host links without the host's joiner, which
    /// refuses the group and the open with it, or by a build that holds a group only alone. The
    /// group is a real one, so the test runs only on a machine whose joined socket hears its own
    /// datagram, as every group test of the host's sockets does (bx's `multicast-loopback`).
    #[cfg(all(feature = "multicast-transport", target_os = "linux"))]
    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn two_peers_on_one_group_carry_a_put() {
        two_peers_on_one_group_stating_carry_a_put(&[]);
    }

    /// Two peers that listen on one group with `transport/multicast/compression/enabled` on join
    /// it with its batches compressed, and a put of one reaches the other's subscriber over it.
    /// The CONTROL is `two_peers_on_one_group_carry_a_put`, the group plain. Turned red by an
    /// engine that refuses the key (the open), or one whose member writes or reads a compressing
    /// group's batch bare (the put). A real group, as the CONTROL's is.
    #[cfg(all(
        feature = "multicast-transport",
        feature = "transport_compression",
        target_os = "linux"
    ))]
    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn two_peers_on_one_compressing_group_carry_a_put() {
        two_peers_on_one_group_stating_carry_a_put(&[(
            "transport/multicast/compression/enabled",
            "true".to_owned(),
        )]);
    }

    /// Two peers that listen on one group, each config stating `stated` besides, and a put of
    /// the second that reaches the first's subscriber over the group.
    #[cfg(all(feature = "multicast-transport", target_os = "linux"))]
    fn two_peers_on_one_group_stating_carry_a_put(stated: &[(&str, String)]) {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let group = group_endpoint();
        let tcp = format!("tcp/127.0.0.1:{}", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let mut first_states = vec![
                ("mode", "\"peer\"".to_owned()),
                ("scouting/multicast/enabled", "false".to_owned()),
                ("listen/endpoints", format!("[\"{tcp}\", \"{group}\"]")),
            ];
            first_states.extend_from_slice(stated);
            let (code, mut first) = open_stating(&first_states);
            assert_eq!(
                code,
                Z_OK,
                "the first peer joins {group} beside {tcp}: {:?}",
                why_not_opened(&first_states)
            );
            let mut second_states = vec![
                ("mode", "\"peer\"".to_owned()),
                ("scouting/multicast/enabled", "false".to_owned()),
                ("listen/endpoints", format!("[\"{group}\"]")),
            ];
            second_states.extend_from_slice(stated);
            let (code, mut second) = open_stating(&second_states);
            assert_eq!(
                code,
                Z_OK,
                "the second peer joins {group}: {:?}",
                why_not_opened(&second_states)
            );

            let key = CString::new("wz/coop/group").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_first = subscribe(&first, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(9);
                    crate::put::z_put(
                        z_session_loan(&second),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the second's put reached the first's subscriber over {group}"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 9);
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_first as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut second as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut first as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A peer of a build that joins no group (`multicast-transport` off) told to listen on one
    /// fails its open as a group not joined, `Z_ENETWORK`. The CONTROL is the build with it
    /// (`two_peers_on_one_group_carry_a_put`).
    #[cfg(all(feature = "peer", not(feature = "multicast-transport")))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_multicast_transport_refuses_a_listened_group() {
        let group = group_endpoint();
        // SAFETY: the session is a local of the test's, dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("scouting/multicast/enabled", "false".to_owned()),
                ("listen/endpoints", format!("[\"{group}\"]")),
            ]);
            assert_eq!(code, Z_ENETWORK, "the group {group} is refused");
            z_session_drop(
                (&mut peer as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
            );
        }
    }

    /// A peer of a build that compresses no group (`transport_compression` off) told to listen
    /// on one with `transport/multicast/compression/enabled` on fails its open by the key,
    /// `Z_EINVAL`, before any group is joined: a member that dropped the setting would be one the
    /// group's others cannot read. The CONTROL is the build with it
    /// (`two_peers_on_one_compressing_group_carry_a_put`).
    #[cfg(all(feature = "peer", not(feature = "transport_compression")))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_compression_refuses_a_compressing_group_by_its_key() {
        let entries = [
            ("mode", "\"peer\"".to_owned()),
            ("scouting/multicast/enabled", "false".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", group_endpoint())),
            ("transport/multicast/compression/enabled", "true".to_owned()),
        ];
        // SAFETY: the configs and the session are locals of the test's, handed on or dropped by
        // move.
        unsafe {
            let (code, mut peer) = open_stating(&entries);
            assert_eq!(code, Z_EINVAL, "the compressing group is refused");
            z_session_drop(
                (&mut peer as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
            );
            let mut cfg = config_stating(&entries);
            let mut session: z_owned_session_t = std::mem::zeroed();
            let taken = crate::session::take_config(
                &mut session,
                (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            )
            .expect("the config is taken");
            assert!(
                matches!(
                    open_config(taken, NO_SHM_CLIENTS).err(),
                    Some(NotOpened::Read(OpenRefusal::MulticastCompressionNotInBuild))
                ),
                "refused by the key"
            );
        }
        const { assert!(!CoopBuild::CARRIES.multicast_compression) };
    }

    #[cfg(feature = "queryable")]
    unsafe extern "C" fn no_query(
        _query: *mut crate::abi::z_loaned_query_t,
        _context: *mut std::ffi::c_void,
    ) {
    }

    /// A query closure of `no_query` whose `drop` counts into `dropped`.
    #[cfg(feature = "queryable")]
    fn query_closure(
        dropped: &std::sync::atomic::AtomicUsize,
    ) -> crate::abi::z_owned_closure_query_t {
        // SAFETY: the closure is a local handed on by move; the context outlives the test.
        unsafe {
            let mut closure: crate::abi::z_owned_closure_query_t = std::mem::zeroed();
            crate::query::z_closure_query(
                &mut closure,
                Some(no_query),
                Some(count_drop),
                (dropped as *const std::sync::atomic::AtomicUsize)
                    .cast_mut()
                    .cast(),
            );
            closure
        }
    }

    /// The queryable doors answer a session that is not there with `Z_ENULL`, the owned and the
    /// background form alike, each letting go of the closure it was moved once and leaving the
    /// queryable in its gravestone state. Turned red by a door the cooperative build does not
    /// hold, one that reads the slot of a session that is not there, or one that keeps a moved
    /// closure.
    #[cfg(feature = "queryable")]
    #[test]
    fn the_queryable_doors_answer_a_session_that_is_not_there() {
        use crate::abi::{z_moved_closure_query_t, z_owned_queryable_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::query::{
            z_declare_background_queryable, z_declare_queryable, z_internal_queryable_check,
        };

        let dropped = std::sync::atomic::AtomicUsize::new(0);
        // SAFETY: the pointers are null or locals of the test's, live for every call.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let loaned = z_session_loan(&session);
            let key = CString::new("wz/coop/queryable").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut closure = query_closure(&dropped);
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    loaned,
                    &mut queryable,
                    ke,
                    (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert!(!z_internal_queryable_check(&queryable), "a gravestone");

            let mut closure = query_closure(&dropped);
            assert_eq!(
                z_declare_background_queryable(
                    loaned,
                    ke,
                    (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert_eq!(
                dropped.load(std::sync::atomic::Ordering::SeqCst),
                2,
                "each closure was let go of once"
            );
        }
    }

    /// A queryable is declared on a session of the cooperative engine through the port: the
    /// declaration answers `Z_OK` with a queryable that names its key, and its undeclaration
    /// `Z_OK` with the handle left in its gravestone state; the key it names lies where the engine's
    /// record keeps it, not in the caller's text. Turned red by a declaration that does not reach
    /// the engine's rows (a refusal), a queryable that keeps no key, or one that names the
    /// caller's text.
    #[cfg(all(feature = "peer", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_queryable_is_declared_and_undeclared_on_a_session_of_the_engine() {
        use crate::abi::{
            z_moved_closure_query_t, z_moved_queryable_t, z_moved_session_t, z_owned_queryable_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{keyexpr_str, z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::query::{
            z_declare_queryable, z_internal_queryable_check, z_queryable_keyexpr, z_queryable_loan,
            z_undeclare_queryable,
        };

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let dropped: &'static std::sync::atomic::AtomicUsize = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let key = CString::new("wz/coop/answers").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);

            let mut closure = query_closure(dropped);
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&peer),
                    &mut queryable,
                    z_view_keyexpr_loan(&view),
                    (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            assert!(z_internal_queryable_check(&queryable));
            let named = keyexpr_str(z_queryable_keyexpr(z_queryable_loan(&queryable)));
            assert_eq!(named, Some("wz/coop/answers"));
            assert_ne!(
                named.map(str::as_ptr),
                Some(key.as_ptr().cast::<u8>()),
                "the record's text, not the caller's"
            );
            assert_eq!(
                z_undeclare_queryable(
                    (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
            assert!(!z_internal_queryable_check(&queryable), "a gravestone");
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A queryable's closure is let go of at its session's close, and its key is lent past the
    /// close where the close keeps its record (`closed-entity-key` = `keep`, zenoh-c's, which the
    /// build's zenoh-session-rules carry), until its undeclaration lets the record go; where the
    /// close takes the record the key is null past it.
    ///
    /// Turned red by a close that keeps the closure ("at the close"), one that lets go of a record
    /// it keeps ("where it lay"), or a closure let go of twice ("let go of once").
    #[cfg(all(feature = "peer", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_queryables_key_past_the_close_is_lent_until_its_undeclaration() {
        use crate::abi::{
            z_moved_closure_query_t, z_moved_queryable_t, z_moved_session_t, z_owned_queryable_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{keyexpr_str, z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::query::{
            z_declare_queryable, z_queryable_keyexpr, z_queryable_loan, z_undeclare_queryable,
        };
        use crate::session::{z_close, z_session_loan_mut};
        use std::sync::atomic::Ordering;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let dropped: &'static std::sync::atomic::AtomicUsize = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let key = CString::new("wz/coop/kept").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut closure = query_closure(dropped);
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(&peer),
                    &mut queryable,
                    z_view_keyexpr_loan(&view),
                    (&mut closure as *mut crate::abi::z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            let lent =
                || keyexpr_str(z_queryable_keyexpr(z_queryable_loan(&queryable))).map(str::as_ptr);
            let before = lent();
            assert!(before.is_some(), "CONTROL: lent while the session is open");
            assert_eq!(
                z_close(z_session_loan_mut(&mut peer), std::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(
                dropped.load(Ordering::SeqCst),
                1,
                "the closure goes at the close"
            );
            if cfg!(feature = "zenoh-session-rules") {
                assert_eq!(lent(), before, "the record's key, where it lay");
            } else {
                assert_eq!(lent(), None, "no key past the close");
            }
            assert_eq!(
                z_undeclare_queryable(
                    (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
            assert_eq!(dropped.load(Ordering::SeqCst), 1, "let go of once");
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// What a get's reply closure was handed: how many replies were ok, the bytes the last one
    /// carried, and how many of its gets ended (its `drop`).
    #[cfg(feature = "query")]
    #[derive(Default)]
    struct Answered {
        replies: std::sync::atomic::AtomicUsize,
        bytes: std::sync::atomic::AtomicUsize,
        ended: std::sync::atomic::AtomicUsize,
    }

    #[cfg(feature = "query")]
    unsafe extern "C" fn take_reply(
        reply: *mut crate::abi::z_loaned_reply_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Answered` of the test's; the reply is the door's, live
        // for this call.
        unsafe {
            let answered = &*(context as *const Answered);
            if crate::get::z_reply_is_ok(reply) {
                let sample = crate::get::z_reply_ok(reply);
                let len = crate::bytes::z_bytes_len(crate::sample::z_sample_payload(sample));
                answered
                    .bytes
                    .store(len, std::sync::atomic::Ordering::SeqCst);
                answered
                    .replies
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    #[cfg(feature = "query")]
    unsafe extern "C" fn end_get(context: *mut std::ffi::c_void) {
        // SAFETY: the context is a leaked `Answered` of the test's.
        unsafe { &*(context as *const Answered) }
            .ended
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A reply closure whose replies and end `answered` counts.
    #[cfg(feature = "query")]
    fn reply_closure(answered: &Answered) -> crate::abi::z_owned_closure_reply_t {
        // SAFETY: the closure is a local handed on by move; the context outlives every call.
        unsafe {
            let mut closure: crate::abi::z_owned_closure_reply_t = std::mem::zeroed();
            crate::get::z_closure_reply(
                &mut closure,
                Some(take_reply),
                Some(end_get),
                (answered as *const Answered).cast_mut().cast(),
            );
            closure
        }
    }

    /// The get doors answer a session that is not there as zenoh-c does: `z_get` with `Z_ENULL`,
    /// its closure let go of once, and `z_declare_querier` with `Z_ENULL` and the querier left in
    /// its gravestone state. Turned red by a door the cooperative build does not hold, one that
    /// reads the slot of a session that is not there, or one that keeps the closure it was moved.
    #[cfg(feature = "query")]
    #[test]
    fn the_get_doors_answer_a_session_that_is_not_there() {
        use crate::abi::{z_moved_closure_reply_t, z_owned_querier_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::querier::{z_declare_querier, z_internal_querier_check};

        let answered = Answered::default();
        // SAFETY: the pointers are null or locals of the test's, live for every call.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let loaned = z_session_loan(&session);
            let key = CString::new("wz/coop/asking").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut closure = reply_closure(&answered);
            assert_eq!(
                crate::get::z_get(
                    loaned,
                    ke,
                    std::ptr::null(),
                    (&mut closure as *mut crate::abi::z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert_eq!(
                answered.ended.load(std::sync::atomic::Ordering::SeqCst),
                1,
                "the get's closure was let go of once"
            );
            assert_eq!(
                answered.replies.load(std::sync::atomic::Ordering::SeqCst),
                0
            );

            let mut querier: z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                z_declare_querier(loaned, &mut querier, ke, std::ptr::null_mut()),
                Z_ENULL
            );
            assert!(!z_internal_querier_check(&querier), "a gravestone");
        }
    }

    /// A queryable's call that answers each query on the query's key with a payload of
    /// `*context` bytes.
    #[cfg(all(feature = "query", feature = "queryable"))]
    unsafe extern "C" fn answer_with(
        query: *mut crate::abi::z_loaned_query_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a `'static usize` of the test's; the query is the door's, live
        // for this call.
        unsafe {
            let mut payload = payload_of(*(context as *const usize));
            // A reply refused is no reply, which the asking side's count reads.
            let _ = crate::query::z_query_reply(
                query,
                crate::query::z_query_keyexpr(query),
                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                    .cast::<crate::abi::z_moved_bytes_t>(),
                std::ptr::null_mut(),
            );
        }
    }

    /// A queryable of `key` on `session` that answers each query with `len` bytes.
    #[cfg(all(feature = "query", feature = "queryable"))]
    unsafe fn answer_on(
        session: &z_owned_session_t,
        key: *const crate::abi::z_loaned_keyexpr_t,
        len: &'static usize,
    ) -> crate::abi::z_owned_queryable_t {
        use crate::abi::{z_moved_closure_query_t, z_owned_closure_query_t};
        // SAFETY: the closure and the queryable are locals handed on; the context is 'static.
        unsafe {
            let mut closure: z_owned_closure_query_t = std::mem::zeroed();
            crate::query::z_closure_query(
                &mut closure,
                Some(answer_with),
                None,
                (len as *const usize).cast_mut().cast(),
            );
            let mut queryable: crate::abi::z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                crate::query::z_declare_queryable(
                    z_session_loan(session),
                    &mut queryable,
                    key,
                    (&mut closure as *mut z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            queryable
        }
    }

    /// The bound of each get of the round trips, short so that one asked before what answers it
    /// arrived ends soon.
    #[cfg(any(
        all(feature = "query", feature = "queryable"),
        feature = "liveliness-get"
    ))]
    const GET_TIMEOUT_MS: u64 = 1000;

    /// Ask by `ask`, each get waited for to its end, until `answered` counts a reply, within a
    /// bound that only names a stall: a queryable's declaration reaches the asking session after
    /// the declaring call returns, and a get asked before it may be answered by no one.
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn ask_until_answered(answered: &Answered, mut ask: impl FnMut() -> ZResult) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < stall {
            let ended = answered.ended.load(SeqCst);
            assert_eq!(ask(), Z_OK);
            while answered.ended.load(SeqCst) == ended && std::time::Instant::now() < stall {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if answered.replies.load(SeqCst) > 0 {
                return true;
            }
        }
        false
    }

    /// Two sessions of the cooperative engine, a peer that listens and a client that dials it,
    /// carry a query each way through the doors: the client's `z_get` reaches the peer's
    /// queryable, and a querier the peer declares reaches the client's, each answered with its
    /// payload whole and each get ended by its closure's `drop`. Each way asks its own key, so a
    /// session's own queryable answers none of its gets. Turned red by a door that asks or answers
    /// beside the port (a get that reaches no face, a reply that is not sent back).
    #[cfg(all(feature = "peer", feature = "query", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_query_crosses_two_sessions_of_the_engine_each_way() {
        use crate::abi::{
            z_moved_closure_reply_t, z_moved_querier_t, z_moved_queryable_t, z_moved_session_t,
            z_owned_closure_reply_t, z_owned_querier_t, z_owned_queryable_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::querier::{
            z_declare_querier, z_querier_get, z_querier_loan, z_querier_options_default,
            z_querier_options_t, z_undeclare_querier,
        };
        use std::sync::atomic::Ordering::SeqCst;

        static PEER_ANSWERS: usize = 6;
        static CLIENT_ANSWERS: usize = 11;
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let to_client: &'static Answered = Box::leak(Box::default());
        let to_peer: &'static Answered = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let peer_key = CString::new("wz/coop/asking/peer").unwrap();
            let mut peer_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut peer_view, peer_key.as_ptr()),
                Z_OK
            );
            let client_key = CString::new("wz/coop/asking/client").unwrap();
            let mut client_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut client_view, client_key.as_ptr()),
                Z_OK
            );

            let mut at_peer = answer_on(&peer, z_view_keyexpr_loan(&peer_view), &PEER_ANSWERS);
            assert!(
                ask_until_answered(to_client, || {
                    let mut closure = reply_closure(to_client);
                    let mut options: crate::get::z_get_options_t = std::mem::zeroed();
                    crate::get::z_get_options_default(&mut options);
                    options.timeout_ms = GET_TIMEOUT_MS;
                    crate::get::z_get(
                        z_session_loan(&client),
                        z_view_keyexpr_loan(&peer_view),
                        std::ptr::null(),
                        (&mut closure as *mut z_owned_closure_reply_t)
                            .cast::<z_moved_closure_reply_t>(),
                        &mut options,
                    )
                }),
                "the client's get reached the peer's queryable"
            );
            assert_eq!(to_client.bytes.load(SeqCst), PEER_ANSWERS);

            let mut at_client =
                answer_on(&client, z_view_keyexpr_loan(&client_view), &CLIENT_ANSWERS);
            let mut options: z_querier_options_t = std::mem::zeroed();
            z_querier_options_default(&mut options);
            options.timeout_ms = GET_TIMEOUT_MS;
            let mut querier: z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                z_declare_querier(
                    z_session_loan(&peer),
                    &mut querier,
                    z_view_keyexpr_loan(&client_view),
                    &mut options,
                ),
                Z_OK
            );
            assert!(
                ask_until_answered(to_peer, || {
                    let mut closure = reply_closure(to_peer);
                    z_querier_get(
                        z_querier_loan(&querier),
                        std::ptr::null(),
                        (&mut closure as *mut z_owned_closure_reply_t)
                            .cast::<z_moved_closure_reply_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the peer's querier reached the client's queryable"
            );
            assert_eq!(to_peer.bytes.load(SeqCst), CLIENT_ANSWERS);

            assert_eq!(
                z_undeclare_querier(
                    (&mut querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
                ),
                Z_OK
            );
            for queryable in [&mut at_client, &mut at_peer] {
                assert_eq!(
                    crate::query::z_undeclare_queryable(
                        (queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                    ),
                    Z_OK
                );
            }
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// What the replies of a get carried, as text, and how many of its gets ended.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        any(
            feature = "local-queryable",
            all(
                feature = "app-transport",
                feature = "config-drive",
                feature = "session-step"
            )
        )
    ))]
    #[derive(Default)]
    struct Texts {
        texts: std::sync::Mutex<Vec<String>>,
        ended: std::sync::atomic::AtomicUsize,
    }

    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        any(
            feature = "local-queryable",
            all(
                feature = "app-transport",
                feature = "config-drive",
                feature = "session-step"
            )
        )
    ))]
    unsafe extern "C" fn take_text(
        reply: *mut crate::abi::z_loaned_reply_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Texts` of the test's; the reply is the door's, live for
        // this call, and the string a local handed on by move.
        unsafe {
            let texts = &*(context as *const Texts);
            if !crate::get::z_reply_is_ok(reply) {
                return;
            }
            let payload = crate::sample::z_sample_payload(crate::get::z_reply_ok(reply));
            let mut text: crate::abi::z_owned_string_t = std::mem::zeroed();
            if crate::bytes::z_bytes_to_string(payload, &mut text) != Z_OK {
                return;
            }
            let loaned = crate::string::z_string_loan(&text);
            let bytes = std::slice::from_raw_parts(
                crate::string::z_string_data(loaned).cast::<u8>(),
                crate::string::z_string_len(loaned),
            );
            texts
                .texts
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(bytes).into_owned());
            crate::string::z_string_drop(
                (&mut text as *mut crate::abi::z_owned_string_t)
                    .cast::<crate::abi::z_moved_string_t>(),
            );
        }
    }

    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        any(
            feature = "local-queryable",
            all(
                feature = "app-transport",
                feature = "config-drive",
                feature = "session-step"
            )
        )
    ))]
    unsafe extern "C" fn end_texts(context: *mut std::ffi::c_void) {
        // SAFETY: the context is a leaked `Texts` of the test's.
        unsafe { &*(context as *const Texts) }
            .ended
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// Ask one get of `key` on `session`, whose replies' texts and end the answer counts.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        any(
            feature = "local-queryable",
            all(
                feature = "app-transport",
                feature = "config-drive",
                feature = "session-step"
            )
        )
    ))]
    unsafe fn ask_texts(session: &z_owned_session_t, key: &str) -> &'static Texts {
        use crate::abi::{z_moved_closure_reply_t, z_owned_closure_reply_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let texts: &'static Texts = Box::leak(Box::default());
        let key = CString::new(key).unwrap();
        // SAFETY: the closure, the options and the view are locals handed on; the context is
        // 'static.
        unsafe {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
            crate::get::z_closure_reply(
                &mut closure,
                Some(take_text),
                Some(end_texts),
                (texts as *const Texts).cast_mut().cast(),
            );
            let mut options: crate::get::z_get_options_t = std::mem::zeroed();
            crate::get::z_get_options_default(&mut options);
            options.timeout_ms = GET_TIMEOUT_MS;
            assert_eq!(
                crate::get::z_get(
                    z_session_loan(session),
                    z_view_keyexpr_loan(&view),
                    std::ptr::null(),
                    (&mut closure as *mut z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    &mut options,
                ),
                Z_OK
            );
        }
        texts
    }

    /// The texts the replies to one get of `key` on `session` carried, once the get ended.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "local-queryable",
        feature = "peer"
    ))]
    unsafe fn texts_of_get(session: &z_owned_session_t, key: &str) -> Vec<String> {
        use std::sync::atomic::Ordering::SeqCst;

        // SAFETY: the session is the caller's.
        let texts = unsafe { ask_texts(session, key) };
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while texts.ended.load(SeqCst) == 0 && std::time::Instant::now() < stall {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(texts.ended.load(SeqCst), 1, "the get ended");
        let answered = texts.texts.lock().unwrap().clone();
        answered
    }

    /// The zid of `session` as zenoh prints it, which its admin space's keys carry.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        any(
            feature = "local-queryable",
            all(
                feature = "app-transport",
                feature = "config-drive",
                feature = "session-step"
            )
        )
    ))]
    fn zid_text(session: &z_owned_session_t) -> String {
        // SAFETY: the session is the test's, live for the call.
        let zid = unsafe { crate::zid::z_info_zid(z_session_loan(session)) };
        wz_session_core::zid_hex::zid_to_zenoh_hex(&zid.id)
    }

    /// A session answers its own get of `@/<zid>/session/**` with its transport to the peer it
    /// reached and that transport's link, in upstream's JSON, whatever its config says of the
    /// admin space; the peer's get of the client's is answered nothing, as the space answers its
    /// own session alone. Turned red by an open that declares no session space, a transport or a
    /// link answered under another key or with other fields, or a space another session reads.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "local-queryable",
        feature = "peer"
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_answers_its_own_transports_under_its_session_space() {
        use crate::abi::z_moved_session_t;

        let port = wz_host_test_support::free_port();
        let endpoint = format!("[\"tcp/127.0.0.1:{port}\"]");
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let space = format!("@/{}/session/**", zid_text(&client));
            let answered = texts_of_get(&client, &space);
            assert_eq!(answered.len(), 2, "{answered:?}");
            assert!(
                answered[0].starts_with(&format!(
                    "{{\"zid\":\"{}\",\"whatami\":\"peer\",\"is_qos\":",
                    zid_text(&peer)
                )),
                "{answered:?}"
            );
            assert!(
                answered[1].starts_with("{\"src\":\"tcp/127.0.0.1:")
                    && answered[1].contains(&format!("\"dst\":\"tcp/127.0.0.1:{port}\""))
                    && answered[1].contains("\"group\":null,\"mtu\":")
                    && answered[1].contains("\"is_streamed\":true"),
                "{answered:?}"
            );
            assert!(
                texts_of_get(&peer, &space).is_empty(),
                "the client's space answers the peer"
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// What a subscriber of a session's own space heard: each key and whether it was a put.
    #[cfg(all(
        feature = "queryable",
        feature = "local-queryable",
        feature = "local-subscriber"
    ))]
    type SpaceTold = std::sync::Mutex<Vec<(String, bool)>>;

    #[cfg(all(
        feature = "queryable",
        feature = "local-queryable",
        feature = "local-subscriber"
    ))]
    unsafe extern "C" fn tell_space(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `SpaceTold` of the test's; the sample is live for the call.
        unsafe {
            let told = &*(context as *const SpaceTold);
            let key = crate::keyexpr::keyexpr_str(crate::sample::z_sample_keyexpr(sample))
                .unwrap_or_default()
                .to_owned();
            let put = crate::sample::z_sample_kind(sample) == crate::abi::Z_SAMPLE_KIND_PUT;
            told.lock().unwrap().push((key, put));
        }
    }

    /// A session's own subscriber of its space is told a transport, and its link, put when a
    /// client comes, under the keys the space answers them by, and the link and then the transport
    /// deleted when the client closes its session: the client's Close names its link alone, as
    /// zenoh's does, so the peer loses the link and the transport with its last link, as upstream's
    /// session publishes the two. Turned red by a session that tells no change, one told under
    /// another key, a departure told as a put, a Close that names the session, or a transport told
    /// deleted before its link.
    #[cfg(all(
        feature = "queryable",
        feature = "local-queryable",
        feature = "local-subscriber",
        feature = "peer"
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_tells_its_own_space_each_transport_that_comes_and_goes() {
        use crate::abi::{
            z_moved_closure_sample_t, z_moved_session_t, z_owned_closure_sample_t,
            z_owned_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let told: &'static SpaceTold = Box::leak(Box::default());
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
        // the context is 'static.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let space = CString::new(format!("@/{}/session/**", zid_text(&peer))).unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, space.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(tell_space),
                None,
                (told as *const SpaceTold).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(&peer),
                    &mut subscriber,
                    z_view_keyexpr_loan(&view),
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let transport = format!(
                "@/{}/session/transport/unicast/{}",
                zid_text(&peer),
                zid_text(&client)
            );
            let link = format!("{transport}/link/");
            let holds = |put: bool| {
                let told = told.lock().unwrap();
                told.iter()
                    .any(|(key, kind)| *key == transport && *kind == put)
                    && told
                        .iter()
                        .any(|(key, kind)| key.starts_with(&link) && *kind == put)
            };
            let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !holds(true) && std::time::Instant::now() < stall {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(holds(true), "{:?}", told.lock().unwrap());
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            let gone = || {
                told.lock()
                    .unwrap()
                    .iter()
                    .any(|(key, kind)| *key == transport && !*kind)
            };
            let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !gone() && std::time::Instant::now() < stall {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(gone(), "{:?}", told.lock().unwrap());
            {
                let told = told.lock().unwrap();
                let deleted: Vec<&str> = told
                    .iter()
                    .filter(|(_, put)| !*put)
                    .map(|(key, _)| key.as_str())
                    .collect();
                assert!(
                    matches!(deleted[..], [first, last] if first.starts_with(&link) && last == transport),
                    "the link's delete and then its transport's: {told:?}"
                );
            }
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut z_owned_subscriber_t)
                        .cast::<crate::abi::z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A key declared on the client is published by its id and reaches the peer's subscriber,
    /// and its undeclaration answers as zenoh-c's (`zenoh-c/src/keyexpr.rs` @
    /// `tracing::debug!("Attempted to undeclare dropped keyexpr");`): `Z_OK` on the session that
    /// declared it, `Z_EGENERIC` on another session and for a key that holds no declaration
    /// (`zenoh/src/api/key_expr.rs` @ `Failed to undeclare {}, make sure`), `Z_EINVAL` for a
    /// dropped key whatever the session, `Z_ENULL` with no key, the moved key gravestoned on every
    /// path. Once the session is closed its own key answers `Z_EGENERIC`, as zenoh's undeclaration
    /// asks the closed session for its primitives (`zenoh/src/api/session.rs` @
    /// `trace!("undedeclare_prefix({expr_id})");`). Turned red by a declaration that binds no id,
    /// an alias the peer cannot read, a hold given back to an engine that never took it, an
    /// undeclaration that looks at the session before the key, or one a closed session answers
    /// `Z_OK`.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_declared_key_is_published_by_its_id_and_undeclared_on_its_own_session() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_keyexpr_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_keyexpr_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{
            keyexpr_mapping, z_declare_keyexpr, z_internal_keyexpr_check, z_keyexpr_from_str,
            z_keyexpr_loan, z_undeclare_keyexpr, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        };

        let moved = |key: &mut z_owned_keyexpr_t| {
            (key as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>()
        };
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let text = CString::new("wz/coop/declared").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
            let mut subscriber = subscribe(&peer, z_view_keyexpr_loan(&view), heard);

            let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&client),
                    &mut declared,
                    z_view_keyexpr_loan(&view)
                ),
                Z_OK
            );
            assert!(
                keyexpr_mapping(
                    z_keyexpr_loan(&declared),
                    crate::session::session_handle(z_session_loan(&client))
                        .expect("an open session")
                        .engine_ref()
                )
                .is_some(),
                "the declaration binds an id"
            );
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(7);
                    crate::put::z_put(
                        z_session_loan(&client),
                        z_keyexpr_loan(&declared),
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "a put by the declared key reached the peer's subscriber"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 7);

            let mut elsewhere: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&client),
                    &mut elsewhere,
                    z_view_keyexpr_loan(&view)
                ),
                Z_OK
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&peer), moved(&mut elsewhere)),
                crate::result::Z_EGENERIC,
                "a key another session declared"
            );
            assert!(!z_internal_keyexpr_check(&elsewhere), "a gravestone");
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&client), moved(&mut declared)),
                Z_OK
            );
            assert!(!z_internal_keyexpr_check(&declared), "a gravestone");

            let mut plain: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_keyexpr_from_str(&mut plain, text.as_ptr()), Z_OK);
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&client), moved(&mut plain)),
                crate::result::Z_EGENERIC,
                "a key no declaration made"
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&client), moved(&mut declared)),
                crate::result::Z_EINVAL,
                "a dropped key"
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&client), std::ptr::null_mut()),
                Z_ENULL
            );

            let missing: z_owned_session_t = std::mem::zeroed();
            let mut refused: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&missing),
                    &mut refused,
                    z_view_keyexpr_loan(&view)
                ),
                Z_ENULL
            );
            assert!(!z_internal_keyexpr_check(&refused), "a gravestone");
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&missing), moved(&mut refused)),
                crate::result::Z_EINVAL,
                "a dropped key, through no session: the key is read first"
            );

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );

            let mut kept: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&client),
                    &mut kept,
                    z_view_keyexpr_loan(&view)
                ),
                Z_OK
            );
            assert_eq!(
                crate::session::z_close(
                    crate::session::z_session_loan_mut(&mut client),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&client), moved(&mut kept)),
                crate::result::Z_EGENERIC,
                "the session's own key once the session is closed"
            );
            assert!(!z_internal_keyexpr_check(&kept), "a gravestone");
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A put by a key joined to a declared one reaches the subscriber of the whole key: the peer
    /// reads the declaration's id and the bytes of the key past what it covers. Turned red by a
    /// wire key that names the declaration alone, which the peer hands to the shorter key's
    /// subscriber, or a rest cut at another length.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_put_by_a_key_joined_to_a_declared_one_reaches_the_whole_key() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_keyexpr_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_keyexpr_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{
            keyexpr_mapping, z_declare_keyexpr, z_keyexpr_drop, z_keyexpr_join, z_keyexpr_loan,
            z_view_keyexpr_from_str, z_view_keyexpr_loan,
        };

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        let shorter: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let mut views: [z_view_keyexpr_t; 3] = std::mem::zeroed();
            for (view, text) in
                views
                    .iter_mut()
                    .zip([c"wz/coop/head", c"more/still", c"wz/coop/head/more/still"])
            {
                assert_eq!(z_view_keyexpr_from_str(view, text.as_ptr()), Z_OK);
            }
            let mut subscriber = subscribe(&peer, z_view_keyexpr_loan(&views[2]), heard);
            let mut head = subscribe(&peer, z_view_keyexpr_loan(&views[0]), shorter);

            let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&client),
                    &mut declared,
                    z_view_keyexpr_loan(&views[0])
                ),
                Z_OK
            );
            let mut joined: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_keyexpr_join(
                    &mut joined,
                    z_keyexpr_loan(&declared),
                    z_view_keyexpr_loan(&views[1])
                ),
                Z_OK
            );
            let engine = crate::session::session_handle(z_session_loan(&client))
                .expect("an open session")
                .engine_ref();
            let id = keyexpr_mapping(z_keyexpr_loan(&declared), engine);
            assert!(id.is_some(), "the declaration binds an id");
            assert_eq!(
                keyexpr_mapping(z_keyexpr_loan(&joined), engine),
                id,
                "the joined key is named by the declaration"
            );
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(9);
                    crate::put::z_put(
                        z_session_loan(&client),
                        z_keyexpr_loan(&joined),
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the put reached the subscriber of the whole key"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 9);
            assert_eq!(
                shorter.samples.load(std::sync::atomic::Ordering::SeqCst),
                0,
                "no put named the declared key alone"
            );

            for key in [&mut joined, &mut declared] {
                z_keyexpr_drop((key as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>());
            }
            for entity in [&mut subscriber, &mut head] {
                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (entity as *mut crate::abi::z_owned_subscriber_t)
                            .cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
            }
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A key declared on one session names nothing on another: a put on another session names it
    /// by its text, as upstream names a key by its declaration only on the session that declared it
    /// (`zenoh/src/api/key_expr.rs` @ `Some(d) if d.session == *session => WireExpr {`). The client
    /// declares a key of its own first, numbered as the other session numbered the put's key, so a
    /// put that carried the other session's id would name the client's own key at the peer. Turned
    /// red by a put that names its key by another session's declaration (`KeyexprState::wire`).
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_key_declared_on_another_session_is_put_by_its_text() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_keyexpr_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_keyexpr_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{
            keyexpr_mapping, z_declare_keyexpr, z_keyexpr_loan, z_undeclare_keyexpr,
            z_view_keyexpr_from_str, z_view_keyexpr_loan,
        };

        let moved = |key: &mut z_owned_keyexpr_t| {
            (key as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>()
        };
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let apart = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        let misnamed: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let (code, mut other) =
                open_stating(&[("mode", "\"peer\"".to_owned()), ("listen/endpoints", apart)]);
            assert_eq!(code, Z_OK, "a session apart from both");

            let key = CString::new("wz/coop/elsewhere").unwrap();
            let mine = CString::new("wz/coop/mine").unwrap();
            let mut key_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key_view, key.as_ptr()), Z_OK);
            let mut mine_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut mine_view, mine.as_ptr()), Z_OK);
            let mut subscriber = subscribe(&peer, z_view_keyexpr_loan(&key_view), heard);
            let mut wrong = subscribe(&peer, z_view_keyexpr_loan(&mine_view), misnamed);

            let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&other),
                    &mut declared,
                    z_view_keyexpr_loan(&key_view)
                ),
                Z_OK
            );
            let mut own: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    z_session_loan(&client),
                    &mut own,
                    z_view_keyexpr_loan(&mine_view)
                ),
                Z_OK
            );
            let other_engine = crate::session::session_handle(z_session_loan(&other))
                .expect("an open session")
                .engine_ref();
            let client_engine = crate::session::session_handle(z_session_loan(&client))
                .expect("an open session")
                .engine_ref();
            let other_id = keyexpr_mapping(z_keyexpr_loan(&declared), other_engine);
            assert!(
                other_id.is_some(),
                "the other session names the key by its declaration"
            );
            assert_eq!(
                keyexpr_mapping(z_keyexpr_loan(&own), client_engine),
                other_id,
                "CONTROL: the client numbers its own key as the other session numbered the put's"
            );
            assert_eq!(
                keyexpr_mapping(z_keyexpr_loan(&declared), client_engine),
                None,
                "the client names the other session's key by its text"
            );
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(5);
                    crate::put::z_put(
                        z_session_loan(&client),
                        z_keyexpr_loan(&declared),
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the put reached the subscriber of its key"
            );
            assert_eq!(
                misnamed.samples.load(std::sync::atomic::Ordering::SeqCst),
                0,
                "no put named the client's own key"
            );

            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&other), moved(&mut declared)),
                Z_OK
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&client), moved(&mut own)),
                Z_OK
            );
            for entity in [&mut subscriber, &mut wrong] {
                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (entity as *mut crate::abi::z_owned_subscriber_t)
                            .cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
            }
            for session in [&mut client, &mut other, &mut peer] {
                z_session_drop((session as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
        }
    }

    /// What a liveliness subscriber was told: how many tokens appeared and how many went away.
    #[cfg(feature = "liveliness")]
    #[derive(Default)]
    struct Tokens {
        alive: std::sync::atomic::AtomicUsize,
        gone: std::sync::atomic::AtomicUsize,
    }

    #[cfg(feature = "liveliness")]
    unsafe extern "C" fn count_tokens(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        use std::sync::atomic::Ordering::SeqCst;
        // SAFETY: the context is a leaked `Tokens` of the test's; the sample is live for the call.
        unsafe {
            let tokens = &*(context as *const Tokens);
            match crate::sample::z_sample_kind(sample) {
                crate::abi::Z_SAMPLE_KIND_PUT => tokens.alive.fetch_add(1, SeqCst),
                crate::abi::Z_SAMPLE_KIND_DELETE => tokens.gone.fetch_add(1, SeqCst),
                _ => 0,
            };
        }
    }

    /// Whether `check` holds within a bound that only names a stall: a declaration reaches the
    /// other session after the declaring call returns.
    #[cfg(any(
        feature = "liveliness",
        feature = "interceptors",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    fn within_stall(check: impl Fn() -> bool) -> bool {
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < stall {
            if check() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        check()
    }

    /// A token the peer declares is told to the client's liveliness subscriber as a PUT, and its
    /// retraction as a DELETE, whether the program undeclares the token or drops it; the doors
    /// answer a session that is not there with `Z_ENULL`, the token left in its gravestone state
    /// and the subscriber's closure let go of once. The subscriber asks for the tokens that stand
    /// as well (`history`), so a token declared before its question arrives is told too. Turned
    /// red by a token or a subscription declared beside the port, or a token whose undeclaration
    /// or drop does not retract it.
    #[cfg(all(feature = "peer", feature = "liveliness"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_peers_token_is_told_to_a_clients_liveliness_subscriber_until_it_goes() {
        use std::sync::atomic::Ordering::SeqCst;

        use crate::abi::{
            z_moved_closure_sample_t, z_moved_liveliness_token_t, z_moved_session_t,
            z_moved_subscriber_t, z_owned_closure_sample_t, z_owned_liveliness_token_t,
            z_owned_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::liveliness::{
            z_internal_liveliness_token_check, z_liveliness_declare_subscriber,
            z_liveliness_declare_token, z_liveliness_subscriber_options_t, z_liveliness_token_drop,
            z_liveliness_undeclare_token,
        };

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let tokens: &'static Tokens = Box::leak(Box::default());
        let dropped = std::sync::atomic::AtomicUsize::new(0);
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
        // the subscriber's context is 'static.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let text = CString::new("wz/coop/alive").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(count_tokens),
                None,
                (tokens as *const Tokens).cast_mut().cast(),
            );
            let mut options = z_liveliness_subscriber_options_t { history: true };
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_subscriber(
                    z_session_loan(&client),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    &mut options,
                ),
                Z_OK
            );

            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(z_session_loan(&peer), &mut token, ke, std::ptr::null()),
                Z_OK
            );
            assert!(
                within_stall(|| tokens.alive.load(SeqCst) == 1),
                "the token was told to the client"
            );
            assert_eq!(
                tokens.gone.load(SeqCst),
                0,
                "no retraction while the token stands"
            );
            assert_eq!(
                z_liveliness_undeclare_token(
                    (&mut token as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );
            assert!(!z_internal_liveliness_token_check(&token), "a gravestone");
            assert!(
                within_stall(|| tokens.gone.load(SeqCst) == 1),
                "the undeclaration was told to the client"
            );

            let mut dropped_token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&peer),
                    &mut dropped_token,
                    ke,
                    std::ptr::null()
                ),
                Z_OK
            );
            assert!(
                within_stall(|| tokens.alive.load(SeqCst) == 2),
                "the second token"
            );
            z_liveliness_token_drop(
                (&mut dropped_token as *mut z_owned_liveliness_token_t)
                    .cast::<z_moved_liveliness_token_t>(),
            );
            assert!(
                within_stall(|| tokens.gone.load(SeqCst) == 2),
                "the drop retracted the token"
            );

            let missing: z_owned_session_t = std::mem::zeroed();
            let mut refused: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&missing),
                    &mut refused,
                    ke,
                    std::ptr::null()
                ),
                Z_ENULL
            );
            assert!(!z_internal_liveliness_token_check(&refused), "a gravestone");
            let mut refused_closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut refused_closure,
                Some(count_tokens),
                Some(count_drop),
                (&dropped as *const std::sync::atomic::AtomicUsize)
                    .cast_mut()
                    .cast(),
            );
            let mut refused_subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_subscriber(
                    z_session_loan(&missing),
                    &mut refused_subscriber,
                    ke,
                    (&mut refused_closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
            assert_eq!(
                dropped.load(SeqCst),
                1,
                "the refused closure was let go of once"
            );

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A liveliness get of `key` on `session` that `answered` counts, bounded by
    /// [`GET_TIMEOUT_MS`], and the code it answered.
    #[cfg(feature = "liveliness-get")]
    unsafe fn get_tokens(
        session: &z_owned_session_t,
        key: *const crate::abi::z_loaned_keyexpr_t,
        answered: &Answered,
    ) -> ZResult {
        use crate::abi::{z_moved_closure_reply_t, z_owned_closure_reply_t};
        use crate::liveliness::{
            z_liveliness_get, z_liveliness_get_options_default, z_liveliness_get_options_t,
        };
        // SAFETY: the closure and the options are locals handed on; the context outlives the get.
        unsafe {
            let mut closure = reply_closure(answered);
            let mut options: z_liveliness_get_options_t = std::mem::zeroed();
            z_liveliness_get_options_default(&mut options);
            options.timeout_ms = GET_TIMEOUT_MS;
            z_liveliness_get(
                z_session_loan(session),
                key,
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                &mut options,
            )
        }
    }

    /// The liveliness get answers a session that is not there with `Z_ENULL`, letting go of its
    /// closure once and replying nothing. Turned red by a get the cooperative build does not hold,
    /// one that reads the slot of a session that is not there, or one that keeps its closure.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_liveliness_get_answers_a_session_that_is_not_there() {
        use crate::abi::z_view_keyexpr_t;
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        let answered = Answered::default();
        // SAFETY: the session is a zeroed local, the key a view of a local string.
        unsafe {
            let session: z_owned_session_t = std::mem::zeroed();
            let key = CString::new("wz/coop/alive").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            assert_eq!(
                get_tokens(&session, z_view_keyexpr_loan(&view), &answered),
                Z_ENULL
            );
        }
        assert_eq!(answered.ended.load(SeqCst), 1, "let go of within the call");
        assert_eq!(answered.replies.load(SeqCst), 0);
    }

    /// A client's liveliness get through the doors is asked of the peer its link reaches and ends:
    /// the call answers `Z_OK` and the get's closure is let go of once, within the get's deadline
    /// and a bound that only names a stall. Whether the peer answers with its tokens is the
    /// answering end's (`interest-answer`, the test after this one), so no count of replies is
    /// read. Turned red by a get the engine refuses, or one whose end never comes.
    #[cfg(all(feature = "peer", feature = "liveliness-get"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_clients_liveliness_get_is_asked_of_its_peer_and_ends() {
        use crate::abi::{z_moved_session_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let asked: &'static Answered = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let key = CString::new("wz/coop/alive").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);

            assert_eq!(get_tokens(&client, z_view_keyexpr_loan(&view), asked), Z_OK);
            let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while asked.ended.load(SeqCst) == 0 && std::time::Instant::now() < stall {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(asked.ended.load(SeqCst), 1, "the get ended once");
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A client's liveliness get is answered with no token where its peer's open states the
    /// `interest-answer` policy off, the CONTROL, as zenoh-pico's unicast session answers no
    /// Interest, and with the one token the peer holds on the key where its open states nothing,
    /// as zenoh-c's peer answers the Interest the get asks; the get ends once either way. Both in
    /// this binary, the policy and not a build choosing. Turned red by an engine that leaves a
    /// link's Interest unanswered under the policy on (no reply), or answers it past the policy
    /// off (a reply).
    #[cfg(all(feature = "interest-answer", feature = "liveliness-get"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_clients_liveliness_get_is_answered_by_its_peer_only_under_the_policy() {
        use crate::abi::{
            z_moved_liveliness_token_t, z_moved_session_t, z_owned_liveliness_token_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::liveliness::{z_liveliness_declare_token, z_liveliness_undeclare_token};
        use std::sync::atomic::Ordering::SeqCst;

        let held = CString::new("wz/coop/answered/a").unwrap();
        let asked = CString::new("wz/coop/answered/**").unwrap();
        for (stated, replies) in [
            (Some(r#"{ policies: { "interest-answer": "off" } }"#), 0),
            (None, 1),
        ] {
            let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ];
            if let Some(object) = stated {
                entries.push(("zext", object.to_owned()));
            }
            let answered: &'static Answered = Box::leak(Box::default());
            // SAFETY: every handle is a local of the test's, used on this thread and dropped by
            // move; the get's context is 'static.
            unsafe {
                let (code, mut peer) = open_stating(&entries);
                assert_eq!(code, Z_OK, "{stated:?}: the peer listens");
                let mut on: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut on, held.as_ptr()), Z_OK);
                let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
                assert_eq!(
                    z_liveliness_declare_token(
                        z_session_loan(&peer),
                        &mut token,
                        z_view_keyexpr_loan(&on),
                        std::ptr::null()
                    ),
                    Z_OK
                );
                let (code, mut client) = open_stating(&[
                    ("mode", "\"client\"".to_owned()),
                    ("connect/endpoints", endpoint),
                ]);
                assert_eq!(code, Z_OK, "{stated:?}: the client reaches the peer");
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, asked.as_ptr()), Z_OK);

                assert_eq!(
                    get_tokens(&client, z_view_keyexpr_loan(&view), answered),
                    Z_OK
                );
                assert!(
                    within_stall(|| answered.ended.load(SeqCst) == 1),
                    "{stated:?}: the get ended"
                );
                assert_eq!(answered.replies.load(SeqCst), replies, "{stated:?}");

                assert_eq!(
                    z_liveliness_undeclare_token(
                        (&mut token as *mut z_owned_liveliness_token_t)
                            .cast::<z_moved_liveliness_token_t>()
                    ),
                    Z_OK
                );
                z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
                z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
        }
    }

    /// A session's liveliness get is answered with the session's own tokens on its key though no
    /// peer is linked, as zenoh's session answers it: one reply for the token on the key and none
    /// for the token off it, and none once that token was undeclared, the get ending once each
    /// time. Turned red by an open that states the cooperative engine's `liveliness_to_self` off,
    /// or a snapshot that asks the session's peers alone.
    #[cfg(all(feature = "peer", feature = "liveliness-get"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_sessions_liveliness_get_finds_its_own_token_until_it_goes() {
        use crate::abi::{
            z_moved_liveliness_token_t, z_moved_session_t, z_owned_liveliness_token_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::liveliness::{z_liveliness_declare_token, z_liveliness_undeclare_token};
        use std::sync::atomic::Ordering::SeqCst;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
        // each get's context is 'static.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let view_of = |text: &CString| {
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
                view
            };
            let (on, off, asked) = (
                CString::new("wz/coop/self/a").unwrap(),
                CString::new("wz/coop/elsewhere").unwrap(),
                CString::new("wz/coop/self/**").unwrap(),
            );
            let (on, off, asked) = (view_of(&on), view_of(&off), view_of(&asked));
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&peer),
                    &mut token,
                    z_view_keyexpr_loan(&on),
                    std::ptr::null()
                ),
                Z_OK
            );
            let mut elsewhere: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_token(
                    z_session_loan(&peer),
                    &mut elsewhere,
                    z_view_keyexpr_loan(&off),
                    std::ptr::null()
                ),
                Z_OK
            );

            let found: &'static Answered = Box::leak(Box::default());
            assert_eq!(get_tokens(&peer, z_view_keyexpr_loan(&asked), found), Z_OK);
            assert!(
                within_stall(|| found.ended.load(SeqCst) == 1),
                "the get ended"
            );
            assert_eq!(found.replies.load(SeqCst), 1, "the token on the key alone");

            assert_eq!(
                z_liveliness_undeclare_token(
                    (&mut token as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );
            let gone: &'static Answered = Box::leak(Box::default());
            assert_eq!(get_tokens(&peer, z_view_keyexpr_loan(&asked), gone), Z_OK);
            assert!(
                within_stall(|| gone.ended.load(SeqCst) == 1),
                "the second get ended"
            );
            assert_eq!(gone.replies.load(SeqCst), 0, "CONTROL: the token went");
            assert_eq!(
                z_liveliness_undeclare_token(
                    (&mut elsewhere as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A session's own liveliness subscriber hears the session's own token on its key appear and
    /// go, inside the calls that declare and retract it, as zenoh's session tells it, and nothing of
    /// its token off the key. Turned red by an open that states the cooperative engine's
    /// `liveliness_to_self` off, or an engine that tells its own subscribers nothing.
    #[cfg(all(feature = "peer", feature = "liveliness"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_sessions_liveliness_subscriber_hears_its_own_token_come_and_go() {
        use crate::abi::{
            z_moved_closure_sample_t, z_moved_liveliness_token_t, z_moved_session_t,
            z_moved_subscriber_t, z_owned_closure_sample_t, z_owned_liveliness_token_t,
            z_owned_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::liveliness::{
            z_liveliness_declare_subscriber, z_liveliness_declare_token,
            z_liveliness_undeclare_token,
        };
        use std::sync::atomic::Ordering::SeqCst;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
        // the closure's context is 'static.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let view_of = |text: &CString| {
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
                view
            };
            let (on, off, watched) = (
                CString::new("wz/coop/own/a").unwrap(),
                CString::new("wz/coop/elsewhere").unwrap(),
                CString::new("wz/coop/own/**").unwrap(),
            );
            let (on, off, watched) = (view_of(&on), view_of(&off), view_of(&watched));

            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear),
                None,
                (heard as *const Heard).cast_mut().cast(),
            );
            let mut watcher: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_liveliness_declare_subscriber(
                    z_session_loan(&peer),
                    &mut watcher,
                    z_view_keyexpr_loan(&watched),
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            let declare = |view: &z_view_keyexpr_t| {
                let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
                assert_eq!(
                    z_liveliness_declare_token(
                        z_session_loan(&peer),
                        &mut token,
                        z_view_keyexpr_loan(view),
                        std::ptr::null()
                    ),
                    Z_OK
                );
                token
            };
            let undeclare = |mut token: z_owned_liveliness_token_t| {
                assert_eq!(
                    z_liveliness_undeclare_token(
                        (&mut token as *mut z_owned_liveliness_token_t)
                            .cast::<z_moved_liveliness_token_t>()
                    ),
                    Z_OK
                );
            };
            let token = declare(&on);
            assert_eq!(heard.samples.load(SeqCst), 1, "the token on the key came");
            let elsewhere = declare(&off);
            undeclare(token);
            assert_eq!(heard.samples.load(SeqCst), 2, "and went");
            undeclare(elsewhere);
            assert_eq!(
                heard.samples.load(SeqCst),
                2,
                "CONTROL: the token off the key is heard neither coming nor going"
            );

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut watcher as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A session's own put reaches its own subscriber inside the call, as zenoh-c's session
    /// delivers it when the open states nothing, and reaches none when the open states the
    /// `local-subscriber` policy off: both in this binary, the policy and not a build choosing.
    /// Turned red by an engine whose filter plane leaves the session's own subscribers out (no
    /// sample heard on the default open) or one that delivers past the policy (a sample heard on
    /// the open that states it off).
    #[cfg(all(feature = "peer", feature = "local-subscriber"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_sessions_own_put_reaches_its_own_subscriber_only_under_the_policy() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        let key = CString::new("wz/coop/own").unwrap();
        for (stated, delivered) in [
            (None, 1),
            (Some(r#"{ policies: { "local-subscriber": "off" } }"#), 0),
        ] {
            let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ];
            if let Some(object) = stated {
                entries.push(("zext", object.to_owned()));
            }
            let heard: &'static Heard = Box::leak(Box::default());
            // SAFETY: every handle is a local of the test's, used on this thread and dropped by
            // move.
            unsafe {
                let (code, mut session) = open_stating(&entries);
                assert_eq!(code, Z_OK, "{stated:?}");
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
                let ke = z_view_keyexpr_loan(&view);
                let mut subscriber = subscribe(&session, ke, heard);
                let mut payload = payload_of(7);
                assert_eq!(
                    crate::put::z_put(
                        z_session_loan(&session),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    ),
                    Z_OK
                );
                assert_eq!(heard.samples.load(SeqCst), delivered, "{stated:?}");
                if delivered > 0 {
                    assert_eq!(heard.bytes.load(SeqCst), 7);
                }
                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                            .cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
                z_session_drop(
                    (&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                );
            }
        }
    }

    /// What the registered clock of [`a_registered_clock_is_the_stamping_nodes_clock`] reads.
    #[cfg(feature = "clock-source")]
    const REGISTERED_SECS: u64 = 1_700_000_000;

    #[cfg(feature = "clock-source")]
    unsafe extern "C" fn reads_the_registered_time(
        _context: *mut std::ffi::c_void,
        secs: *mut u64,
        nanos: *mut u32,
    ) -> i8 {
        // SAFETY: the registry hands two writable outputs.
        unsafe {
            *secs = REGISTERED_SECS;
            *nanos = 0;
        }
        0
    }

    /// A clock the program registers is the clock of a node that holds one: `z_timestamp_new` on a session whose role stamps gives the registered clock's time. The
    /// CONTROL is a client, whose role holds no clock and which zenoh gives the system's time
    /// (`zenoh/src/api/session.rs` @ `Called when the runtime is not initialized with an HLC.`).
    /// The clock is registered before either session is opened, since a clock never goes back from
    /// a time it gave. Turned red by an engine whose node clock does not read the registry.
    #[cfg(all(feature = "peer", feature = "clock-source"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_registered_clock_is_the_stamping_nodes_clock() {
        use crate::abi::z_moved_session_t;
        use crate::clock_source::{
            wz_capi_c_clock_source_register, wz_capi_c_clock_source_unregister,
        };
        use crate::timestamp::{z_timestamp_new, z_timestamp_ntp64_time, z_timestamp_t};

        // The registry is the process's instruments', which the first config opens.
        {
            use crate::abi::z_owned_config_t;
            use crate::config::{z_config_default, z_config_drop};
            let mut config = std::mem::MaybeUninit::<z_owned_config_t>::uninit();
            // SAFETY: `config` is writable; made, it is dropped once.
            unsafe {
                assert_eq!(z_config_default(config.as_mut_ptr()), Z_OK);
                z_config_drop(config.as_mut_ptr().cast());
            }
        }
        let mut handle = u32::MAX;
        // SAFETY: a function safe to call from any thread, no context, a writable handle.
        assert_eq!(
            unsafe {
                wz_capi_c_clock_source_register(
                    Some(reads_the_registered_time),
                    std::ptr::null_mut(),
                    &mut handle,
                )
            },
            Z_OK
        );
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let secs_of = |session: &z_owned_session_t| {
            // SAFETY: a live session of the test's and a local timestamp.
            unsafe {
                let mut stamp: z_timestamp_t = std::mem::zeroed();
                assert_eq!(z_timestamp_new(&mut stamp, z_session_loan(session)), Z_OK);
                z_timestamp_ntp64_time(&stamp) >> 32
            }
        };
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
                ("timestamping", "{ enabled: { peer: true } }".to_owned()),
            ]);
            assert_eq!(code, Z_OK, "the peer stamps");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let stamped = secs_of(&peer);
            assert!(
                (REGISTERED_SECS..REGISTERED_SECS + 60).contains(&stamped),
                "the stamping node reads the registered clock: {stamped}"
            );
            assert!(
                secs_of(&client) > REGISTERED_SECS + 86_400,
                "CONTROL: a node with no clock is given the system's time"
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
        assert_eq!(wz_capi_c_clock_source_unregister(handle), Z_OK);
    }

    /// The snapshot door reads what the cooperative engine's receive path counted: a peer that has
    /// been sent puts takes a snapshot whose message count is above none. The engine's reading is
    /// the only thing that counts messages; a door that read none would take a snapshot of the
    /// empty reading, whose count is none. The snapshot is the process's, and no other test of
    /// this binary takes one, so the first poll here is the one the period lets through.
    #[cfg(all(feature = "peer", feature = "resource-snapshot"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_snapshot_counts_the_messages_the_session_received() {
        use crate::abi::{z_moved_bytes_t, z_moved_session_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::snapshot::{
            wz_capi_c_snapshot_poll, wz_capi_c_snapshot_read, wz_capi_c_snapshot_size,
        };
        use wz_session_core::resource_snapshot::Snapshot;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let key = CString::new("wz/coop/counted").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(4);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer"
            );

            assert_eq!(
                wz_capi_c_snapshot_poll(z_session_loan(&peer)),
                1,
                "the first poll of the process takes a snapshot"
            );
            let mut record = vec![0u8; wz_capi_c_snapshot_size()];
            let mut length = 0usize;
            assert_eq!(
                wz_capi_c_snapshot_read(record.as_mut_ptr(), record.len(), &mut length),
                Z_OK
            );
            let taken =
                Snapshot::<{ wz_session_core::caps::SNAPSHOT_HISTOGRAM_BUCKETS }>::from_bytes(
                    &record[..length],
                )
                .expect("the record reads back");
            assert!(
                taken.messages > 0,
                "the peer's received messages are counted"
            );

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<crate::abi::z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A session told to name its links' keys by shared ids holds the dictionary they are named
    /// from, or it is not opened: a `shared` form with no dictionary is a setting the open cannot
    /// honour, `Z_EINVAL`, and the same document with the dictionary opens. Turned red by an open
    /// that drops the document's key ids (the CONTROL is refused too) and by one that opens a
    /// session told to name keys by ids it does not hold.
    #[cfg(all(feature = "peer", feature = "shared-key-ids"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_shared_key_form_opens_only_with_its_dictionary() {
        use crate::abi::z_moved_session_t;

        let shared = r#"{ policies: { "key-wire-form": "shared" } }"#;
        let with_dictionary = r#"{ policies: { "key-wire-form": "shared" },
            "key-ids": { dictionary: [ { id: 40, key: "lab/rig" } ] } }"#;
        for (zext, opens) in [(shared, false), (with_dictionary, true)] {
            let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
            // SAFETY: the session is a local of the test's, dropped by move.
            unsafe {
                let (code, mut session) = open_stating(&[
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", endpoint),
                    ("zext", zext.to_owned()),
                ]);
                if opens {
                    assert_eq!(code, Z_OK, "CONTROL: the dictionary opens the session");
                    z_session_drop(
                        (&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                    );
                } else {
                    assert_eq!(code, Z_EINVAL, "no dictionary, no session");
                }
            }
        }
    }

    /// A peer whose config names a usrpwd dictionary admits through `z_open` only a client that
    /// presents a user of it with that user's password: a wrong password and no credential are
    /// sessions that could not be established, `Z_ENETWORK`, and the CONTROL, the right password,
    /// opens. Turned red by an open that leaves the document's dictionary or credential out of the
    /// engine's config (the CONTROL is refused, or every client is admitted).
    /// Two sessions of the cooperative engine, a peer that listens and a client that dials it,
    /// joined through `wz_capi_c_group_join` to one group as two members, each come to see both
    /// in its view: the client's join reaches the peer's event subscriber, and the peer, which
    /// joined first, is learned by the client from its keep-alive and the get of its record. A
    /// wildcard group id is refused, `Z_EINVAL`, before anything is declared. Turned red by a
    /// host whose entities reach no face (neither view grows), whose unknown member is never asked
    /// for its record or whose keep-alive never runs (the client's view stays at one), or by a
    /// join that maps the id's refusal to another code.
    #[cfg(all(
        feature = "peer",
        feature = "group",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn two_sessions_joined_to_one_group_see_each_other() {
        use crate::abi::{z_moved_session_t, z_view_keyexpr_t};
        use crate::group::{
            wz_capi_c_group_drop, wz_capi_c_group_join, wz_capi_c_group_loan, wz_capi_c_group_size,
            wz_capi_c_group_wait_for_view_size, wz_capi_c_internal_member_check,
            wz_capi_c_member_new, wz_capi_c_member_options_default, wz_capi_c_member_options_t,
            wz_capi_c_moved_group_t, wz_capi_c_moved_member_t, wz_capi_c_owned_group_t,
            wz_capi_c_owned_member_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::result::Z_EINVAL;

        // SAFETY: every value is a local of the test's, handed on by move.
        unsafe fn member(mid: &str) -> wz_capi_c_owned_member_t {
            unsafe {
                let text = CString::new(mid).unwrap();
                let mut ke: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut ke, text.as_ptr()), Z_OK);
                let mut opts: wz_capi_c_member_options_t = std::mem::zeroed();
                wz_capi_c_member_options_default(&mut opts);
                // A lease of one second, so the peer's keep-alive reaches the client within half
                // of it.
                opts.lease_ms = 1_000;
                opts.refresh_ratio = 0.5;
                let mut out: wz_capi_c_owned_member_t = std::mem::zeroed();
                assert_eq!(
                    wz_capi_c_member_new(&mut out, z_view_keyexpr_loan(&ke), &mut opts),
                    Z_OK
                );
                out
            }
        }
        // SAFETY: as `member`'s.
        unsafe fn join(
            session: &z_owned_session_t,
            gid: &str,
            mid: &str,
        ) -> (ZResult, wz_capi_c_owned_group_t) {
            unsafe {
                let mut who = member(mid);
                let text = CString::new(gid).unwrap();
                let mut ke: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut ke, text.as_ptr()), Z_OK);
                let mut out: wz_capi_c_owned_group_t = std::mem::zeroed();
                let code = wz_capi_c_group_join(
                    &mut out,
                    z_session_loan(session),
                    z_view_keyexpr_loan(&ke),
                    (&mut who as *mut wz_capi_c_owned_member_t).cast::<wz_capi_c_moved_member_t>(),
                );
                assert!(
                    !wz_capi_c_internal_member_check(&who),
                    "the join consumes the member on every path"
                );
                (code, out)
            }
        }

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        // SAFETY: every session and group is a local of the test's, dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let (code, _) = join(&peer, "demo/*", "a");
            assert_eq!(code, Z_EINVAL, "a wildcard group id");
            let (code, mut at_peer) = join(&peer, "demo/group", "a");
            assert_eq!(code, Z_OK, "the peer joins");
            let (code, mut at_client) = join(&client, "demo/group", "b");
            assert_eq!(code, Z_OK, "the client joins");
            for (joined, what) in [(&at_peer, "the peer"), (&at_client, "the client")] {
                let loaned = wz_capi_c_group_loan(joined);
                assert!(
                    wz_capi_c_group_wait_for_view_size(loaned, 2, 10_000),
                    "{what} sees both members"
                );
                assert_eq!(wz_capi_c_group_size(loaned), 2, "{what}");
            }
            for group in [&mut at_client, &mut at_peer] {
                wz_capi_c_group_drop(
                    (group as *mut wz_capi_c_owned_group_t).cast::<wz_capi_c_moved_group_t>(),
                );
            }
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    #[cfg(all(feature = "peer", feature = "auth_usrpwd"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_peer_with_a_dictionary_admits_only_the_password_it_holds() {
        use std::io::Write as _;

        use crate::abi::z_moved_session_t;

        let mut dictionary = tempfile::NamedTempFile::new().expect("a temp file");
        writeln!(dictionary, "alice:secret").expect("the dictionary is written");
        let dictionary = format!("{:?}", dictionary.path().to_str().expect("a UTF-8 path"));
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        // SAFETY: every session is a local of the test's, dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
                ("transport/auth/usrpwd/dictionary_file", dictionary),
            ]);
            assert_eq!(code, Z_OK, "the peer listens with its dictionary");
            let credential = |password: &str| {
                vec![
                    ("transport/auth/usrpwd/user", "\"alice\"".to_owned()),
                    ("transport/auth/usrpwd/password", format!("{password:?}")),
                ]
            };
            for (stated, expected, what) in [
                (credential("secret"), Z_OK, "CONTROL: the right password"),
                (credential("wrong"), Z_ENETWORK, "a wrong password"),
                (Vec::new(), Z_ENETWORK, "no credential"),
            ] {
                let mut entries = vec![
                    ("mode", "\"client\"".to_owned()),
                    ("connect/endpoints", endpoint.clone()),
                ];
                entries.extend(stated);
                let (code, mut client) = open_stating(&entries);
                assert_eq!(code, expected, "{what}");
                z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A build without `auth_usrpwd` refuses a config that states a user and a password, by the
    /// key, `Z_EINVAL`, rather than dial without presenting them. Turned red by a build whose
    /// engine says it carries the method without carrying it.
    #[cfg(not(feature = "auth_usrpwd"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_usrpwd_refuses_a_config_that_states_a_credential() {
        let refused = open_config(
            stating(&[
                ("mode", "\"client\""),
                ("connect/endpoints", "[\"tcp/127.0.0.1:1\"]"),
                ("transport/auth/usrpwd/user", "\"alice\""),
                ("transport/auth/usrpwd/password", "\"secret\""),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(refused, Some(NotOpened::Read(OpenRefusal::Security))),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_EINVAL));
    }

    /// The two entries that state an RSA identity inline, made fresh; `{:?}` writes each PEM as a
    /// JSON5 string with its line breaks escaped.
    #[cfg(feature = "auth_pubkey")]
    fn pubkey_identity() -> Vec<(&'static str, String)> {
        use wz_auth::pubkey::generate_keypair;
        use wz_auth::pubkey::rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};
        use wz_auth::pubkey::rsa::RsaPublicKey;

        let key = generate_keypair(512).expect("a 512-bit test key");
        let public = RsaPublicKey::from(&key)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let private = key
            .to_pkcs1_pem(LineEnding::LF)
            .expect("private PEM")
            .to_string();
        vec![
            (
                "transport/auth/pubkey/public_key_pem",
                format!("{public:?}"),
            ),
            (
                "transport/auth/pubkey/private_key_pem",
                format!("{private:?}"),
            ),
        ]
    }

    /// A config's RSA identity is the session's on both sides of its links, as upstream's is: a
    /// peer that states one asks a key of the clients that dial it and admits none, since the set
    /// of peer keys a config builds is empty, whether the client presents a key or none; and a
    /// client that states one presents it, so a peer that asks none is not reached. The CONTROL,
    /// neither stating one, opens. Turned red by an open that leaves the document's identity out
    /// of the engine's config (every pair opens), or that admits every key it is shown.
    #[cfg(all(feature = "peer", feature = "auth_pubkey"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_pubkey_identity_is_asked_and_presented_on_the_sessions_links() {
        use crate::abi::z_moved_session_t;

        // SAFETY: every session is a local of the test's, dropped by move.
        unsafe {
            for (listens, dials, expected, what) in [
                (false, false, Z_OK, "CONTROL: neither states an identity"),
                (true, false, Z_ENETWORK, "a client that presents no key"),
                (
                    true,
                    true,
                    Z_ENETWORK,
                    "a key the peer's empty set does not hold",
                ),
                (false, true, Z_ENETWORK, "a peer that asks no key"),
            ] {
                let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
                let mut entries = vec![
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", endpoint.clone()),
                ];
                if listens {
                    entries.extend(pubkey_identity());
                }
                let (code, mut peer) = open_stating(&entries);
                assert_eq!(code, Z_OK, "{what}: the peer listens");
                let mut entries = vec![
                    ("mode", "\"client\"".to_owned()),
                    ("connect/endpoints", endpoint),
                ];
                if dials {
                    entries.extend(pubkey_identity());
                }
                let (code, mut client) = open_stating(&entries);
                assert_eq!(code, expected, "{what}");
                z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
                z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
        }
    }

    /// A build without `auth_pubkey` refuses a config that states an RSA identity, by the key,
    /// `Z_EINVAL`, rather than dial without presenting it. Turned red by a build whose engine says
    /// it carries the method without carrying it.
    #[cfg(not(feature = "auth_pubkey"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_pubkey_refuses_a_config_that_states_an_identity() {
        let refused = open_config(
            stating(&[
                ("mode", "\"client\""),
                ("connect/endpoints", "[\"tcp/127.0.0.1:1\"]"),
                (
                    "transport/auth/pubkey/public_key_file",
                    "\"/nonexistent/wz-pub.pem\"",
                ),
                (
                    "transport/auth/pubkey/private_key_file",
                    "\"/nonexistent/wz-priv.pem\"",
                ),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(refused, Some(NotOpened::Read(OpenRefusal::Security))),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_EINVAL));
    }

    /// The access control of a config that denies the puts on `wz/coop/denied/**` in the
    /// direction `flow` and allows everything else.
    fn denying_puts(flow: &str) -> Vec<(&'static str, String)> {
        vec![
            ("access_control/enabled", "true".to_owned()),
            ("access_control/default_permission", "\"allow\"".to_owned()),
            (
                "access_control/rules",
                format!(
                    r#"[{{ id: "denied", key_exprs: ["wz/coop/denied/**"], messages: ["put"],
                          flows: ["{flow}"], permission: "deny" }}]"#
                ),
            ),
            (
                "access_control/subjects",
                r#"[{ id: "everyone" }]"#.to_owned(),
            ),
            (
                "access_control/policies",
                r#"[{ rules: ["denied"], subjects: ["everyone"] }]"#.to_owned(),
            ),
        ]
    }

    /// The access control a config states is the session's, opened through `z_open` on this
    /// engine: a peer whose ingress rules deny the puts on a key hands its subscriber of that key
    /// none of them, and a client whose egress rules deny them sends none, while the puts on a
    /// free key, sent after them on the same link, arrive. The CONTROL is the same traffic with
    /// no policy, under which the denied key's subscriber hears them. Turned red by an open that
    /// leaves the document's policy out of the engine's config.
    #[cfg(all(feature = "peer", feature = "interceptors"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_put_the_configs_access_control_denies_is_handed_to_no_subscriber() {
        use crate::abi::{z_moved_bytes_t, z_moved_session_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        /// The rounds sent once the free key is heard: the puts a subscriber of the denied key
        /// hears where nothing denies them, its declaration known to the client by then.
        const ROUNDS: usize = 3;
        /// The length of the last put, which no round's put has.
        const MARK: usize = 8;
        for (at_peer, at_client, denied_heard, what) in [
            (Vec::new(), Vec::new(), true, "CONTROL: no policy"),
            (
                denying_puts("ingress"),
                Vec::new(),
                false,
                "the peer's ingress rules",
            ),
            (
                Vec::new(),
                denying_puts("egress"),
                false,
                "the client's egress rules",
            ),
        ] {
            let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
            let denied: &'static Heard = Box::leak(Box::default());
            let free: &'static Heard = Box::leak(Box::default());
            // SAFETY: every handle is a local of the test's, used on this thread and dropped by
            // move.
            unsafe {
                let mut entries = vec![
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", endpoint.clone()),
                ];
                entries.extend(at_peer);
                let (code, mut peer) = open_stating(&entries);
                assert_eq!(code, Z_OK, "{what}: the peer listens");
                let mut entries = vec![
                    ("mode", "\"client\"".to_owned()),
                    ("connect/endpoints", endpoint),
                ];
                entries.extend(at_client);
                let (code, mut client) = open_stating(&entries);
                assert_eq!(code, Z_OK, "{what}: the client reaches the peer");

                let denied_key = CString::new("wz/coop/denied/a").unwrap();
                let free_key = CString::new("wz/coop/free/a").unwrap();
                let mut denied_view: z_view_keyexpr_t = std::mem::zeroed();
                let mut free_view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(
                    z_view_keyexpr_from_str(&mut denied_view, denied_key.as_ptr()),
                    Z_OK
                );
                assert_eq!(
                    z_view_keyexpr_from_str(&mut free_view, free_key.as_ptr()),
                    Z_OK
                );
                let denied_ke = z_view_keyexpr_loan(&denied_view);
                let free_ke = z_view_keyexpr_loan(&free_view);
                // Declared in this order on one link, so the client knows the denied key's
                // subscriber once it knows the free key's.
                let mut at_denied = subscribe(&peer, denied_ke, denied);
                let mut at_free = subscribe(&peer, free_ke, free);
                let put = |ke, len| {
                    let mut payload = payload_of(len);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                };
                let round = || {
                    assert_eq!(put(denied_ke, 4), Z_OK);
                    put(free_ke, 4)
                };
                assert!(send_until_heard(free, &round), "{what}: the free key's put");
                for _ in 0..ROUNDS {
                    assert_eq!(round(), Z_OK);
                }
                // The last put, of its own length, follows every round on the link: once it is
                // heard, every put of the rounds that was going to arrive has.
                assert_eq!(put(free_ke, MARK), Z_OK);
                assert!(
                    within_stall(|| free.bytes.load(SeqCst) == MARK),
                    "{what}: the free key's last put"
                );
                assert_eq!(
                    denied.samples.load(SeqCst) >= ROUNDS,
                    denied_heard,
                    "{what}: the denied key's puts"
                );

                for subscriber in [&mut at_denied, &mut at_free] {
                    assert_eq!(
                        crate::sub::z_undeclare_subscriber(
                            (subscriber as *mut crate::abi::z_owned_subscriber_t)
                                .cast::<crate::abi::z_moved_subscriber_t>()
                        ),
                        Z_OK
                    );
                }
                z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
                z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
        }
    }

    /// A build without `interceptors` refuses a config that states an access control, by the
    /// key, `Z_EINVAL`, rather than open a session its operator believes governed. Turned red
    /// by a build whose engine says it carries the policy without carrying it.
    #[cfg(not(feature = "interceptors"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_interceptors_refuses_a_config_that_states_an_access_control() {
        let mut entries = vec![
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", "[\"tcp/127.0.0.1:1\"]".to_owned()),
        ];
        entries.extend(denying_puts("ingress"));
        let entries: Vec<(&str, &str)> = entries
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect();
        let refused = open_config(stating(&entries), NO_SHM_CLIENTS).err();
        assert!(
            matches!(refused, Some(NotOpened::Read(OpenRefusal::Security))),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_EINVAL));
    }

    /// The program's time, read by the time base of
    /// [`a_session_opened_on_a_time_base_runs_on_the_programs_time`].
    #[cfg(feature = "time-base")]
    unsafe extern "C" fn program_now(context: *mut std::ffi::c_void) -> u64 {
        // SAFETY: the test's leaked counter, alive for the process.
        unsafe {
            (*(context as *const std::sync::atomic::AtomicU64))
                .load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    /// A session opened from a config given a time base runs on the program's time: the engine's
    /// clock stands still while the wall clock runs, and
    /// moves exactly as far as the program's time does. CONTROL: a session given none runs on
    /// the host's clock, which the wall clock moves. Turned red by an open that leaves a session
    /// on the host's clock beside a time base.
    #[cfg(all(feature = "peer", feature = "time-base"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_opened_on_a_time_base_runs_on_the_programs_time() {
        use crate::abi::z_moved_session_t;
        use crate::time_base::{
            wz_capi_c_config_time_base, wz_capi_c_owned_time_base_t, wz_capi_c_time_base_advanced,
            wz_capi_c_time_base_drop, wz_capi_c_time_base_loan, wz_capi_c_time_base_move,
            wz_capi_c_time_base_new, wz_capi_c_time_base_t,
        };
        use std::sync::atomic::{AtomicU64, Ordering};

        // The sessions' read tasks may read the time base until they end: the time outlives them.
        let program: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(5_000_000_000)));
        let now_ms = |session: &z_owned_session_t| {
            // SAFETY: a live session of the test's.
            let handle = unsafe { crate::session::session_handle(z_session_loan(session)) }
                .expect("an open session");
            wz_capi_port::SessionApi::now_ms(handle.engine_ref())
        };
        let peer_entries = || {
            [
                ("mode", "\"peer\"".to_owned()),
                (
                    "listen/endpoints",
                    format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port()),
                ),
            ]
        };
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let mut time_base: wz_capi_c_owned_time_base_t = std::mem::zeroed();
            let calls = wz_capi_c_time_base_t {
                context: program as *const AtomicU64 as *mut std::ffi::c_void,
                now_ns: Some(program_now),
                drop: None,
            };
            assert_eq!(
                wz_capi_c_time_base_new(
                    &mut time_base,
                    Box::leak(Box::new(
                        crate::time_base::wz_capi_c_time_base_storage_t::new()
                    )),
                    &calls
                ),
                Z_OK
            );
            let mut cfg = config_stating(&peer_entries());
            assert_eq!(
                wz_capi_c_config_time_base(
                    crate::config::z_config_loan_mut(&mut cfg),
                    wz_capi_c_time_base_loan(&time_base)
                ),
                Z_OK
            );
            let (code, mut on_time_base) = open_config_of(cfg);
            assert_eq!(code, Z_OK, "the session on the time base opens");
            let (code, mut on_host) = open_stating(&peer_entries());
            assert_eq!(code, Z_OK, "the session on the host's clock opens");

            let (opened, host_opened) = (now_ms(&on_time_base), now_ms(&on_host));
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert_eq!(
                now_ms(&on_time_base),
                opened,
                "the wall clock moved the session's time"
            );
            assert!(
                now_ms(&on_host) >= host_opened + 100,
                "CONTROL: the host's clock moves with the wall clock"
            );
            program.fetch_add(1_500_000_000, Ordering::SeqCst);
            assert_eq!(
                wz_capi_c_time_base_advanced(wz_capi_c_time_base_loan(&time_base)),
                Z_OK
            );
            assert_eq!(now_ms(&on_time_base), opened + 1_500);

            z_session_drop((&mut on_host as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop(
                (&mut on_time_base as *mut z_owned_session_t).cast::<z_moved_session_t>(),
            );
            wz_capi_c_time_base_drop(wz_capi_c_time_base_move(&mut time_base));
        }
    }

    /// A build with `stats` counts on the engine's links, as zenoh's transport does with its
    /// `stats`: a client that put to a peer has counted what it sent, and the peer what it
    /// received. Turned red by a build whose `stats` does not reach the engine's links.
    #[cfg(all(feature = "peer", feature = "stats"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_session_counts_what_its_links_sent_and_received() {
        use crate::abi::{z_moved_bytes_t, z_moved_session_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        let stats_of = |session: &z_owned_session_t| {
            // SAFETY: a live session of the test's.
            let handle = unsafe { crate::session::session_handle(z_session_loan(session)) }
                .expect("an open session");
            handle.engine_ref().transport_stats()
        };
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let key = CString::new("wz/coop/stats").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(4);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer"
            );

            let (sent, received) = (stats_of(&client).tx, stats_of(&peer).rx);
            assert!(
                sent.t_msgs > 0 && sent.bytes > 0,
                "the client's link counted what it sent"
            );
            assert!(
                received.t_msgs > 0 && received.bytes > 0,
                "the peer's link counted what it received"
            );

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<crate::abi::z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// The scheme door answers for the links this engine opens: `tcp` is listed and a peer listening
    /// on it opens; `udp` is listed and opens exactly in a build with `link-udp`, `ws` in one
    /// with `transport_ws` and `unixpipe` in one with `transport_unixpipe` on a Unix host, and each
    /// is refused otherwise. Turned red by a door that reads another engine's schemes, or a list spelled apart
    /// from the links the build gives the engine.
    #[cfg(all(feature = "peer", feature = "config-verdict"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn the_scheme_door_lists_what_the_sessions_links_open() {
        use crate::abi::z_moved_session_t;
        use crate::config_verdict::{
            wz_capi_c_config_link_scheme, wz_capi_c_config_link_scheme_count,
        };

        let listed: Vec<String> = (0..wz_capi_c_config_link_scheme_count())
            .map(|index| {
                // SAFETY: an index the count bounds; the name is a static NUL-terminated string.
                unsafe { std::ffi::CStr::from_ptr(wz_capi_c_config_link_scheme(index)) }
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            listed.contains(&"unixsock-stream".to_owned()),
            cfg!(all(feature = "transport_unixsock-stream", not(windows))),
            "unixsock-stream in {listed:?}"
        );
        // A `tls/` listener opens only with the certificate it presents, which the
        // `transport_tls` tests state; the scheme is listed exactly where the links carry it.
        assert_eq!(
            listed.contains(&"tls".to_owned()),
            cfg!(feature = "transport_tls"),
            "tls in {listed:?}"
        );
        // A `quic/` listener opens only with the certificate it presents, which the
        // `transport_quic` tests state; the scheme is listed exactly where the links carry it.
        assert_eq!(
            listed.contains(&"quic".to_owned()),
            cfg!(feature = "transport_quic"),
            "quic in {listed:?}"
        );
        // A `serial/` listener opens only on a line of the host's, which
        // `a_serial_listener_opens_on_a_tty_and_refuses_what_is_none` states; the scheme is listed
        // exactly where the links carry it.
        assert_eq!(
            listed.contains(&"serial".to_owned()),
            cfg!(feature = "transport_serial"),
            "serial in {listed:?}"
        );
        // A `vsock/` listener opens only where the host has the family, which
        // `a_client_reaches_a_peer_over_vsock` states; the scheme is listed exactly where the
        // links carry it.
        assert_eq!(
            listed.contains(&"vsock".to_owned()),
            cfg!(all(feature = "transport_vsock", target_os = "linux")),
            "vsock in {listed:?}"
        );
        for (scheme, opens) in [
            ("tcp", true),
            ("udp", cfg!(feature = "link-udp")),
            ("ws", cfg!(feature = "transport_ws")),
            ("unixpipe", cfg!(all(feature = "transport_unixpipe", unix))),
        ] {
            assert_eq!(
                listed.contains(&scheme.to_owned()),
                opens,
                "{scheme} in {listed:?}"
            );
            // A `unixpipe/` locator names a base path, the others an address.
            let endpoint = if scheme == "unixpipe" {
                format!("[\"unixpipe//tmp/wzcd{}\"]", std::process::id())
            } else {
                format!(
                    "[\"{scheme}/127.0.0.1:{}\"]",
                    wz_host_test_support::free_port()
                )
            };
            // SAFETY: the session is a local of the test's, dropped by move.
            unsafe {
                let (code, mut session) = open_stating(&[
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", endpoint),
                ]);
                assert_eq!(code == Z_OK, opens, "{scheme}: {code}");
                if code == Z_OK {
                    z_session_drop(
                        (&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                    );
                }
            }
        }
    }

    /// A publisher's and a querier's matching on this engine follows what the client declares, as
    /// zenoh's status reads it: false while the client declares nothing of the key, true by the
    /// status and by the listener once the client's subscriber (queryable) arrives, and false again
    /// once it goes; a publisher to the peers alone reads it off the write filter it asks them by,
    /// one to both off the engine's answer by key. Turned red by a matching asked of this engine
    /// by key that it does not answer, or a filter's answer that does not follow the peers.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publishers_and_a_queriers_matching_follows_the_peers_declarations() {
        use crate::abi::{
            z_moved_publisher_t, z_moved_session_t, z_moved_subscriber_t, z_owned_publisher_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::matching::{
            z_closure_matching_status, z_matching_status_t, z_moved_closure_matching_status_t,
            z_moved_matching_listener_t, z_owned_closure_matching_status_t,
            z_owned_matching_listener_t, z_publisher_declare_matching_listener,
            z_publisher_get_matching_status, z_undeclare_matching_listener,
        };
        use std::sync::atomic::Ordering::SeqCst;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        let matched: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let key = CString::new("wz/coop/matching").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                crate::publisher::z_declare_publisher(
                    z_session_loan(&peer),
                    &mut publisher,
                    ke,
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            let mut options: crate::publisher::z_publisher_options_t = std::mem::zeroed();
            crate::publisher::z_publisher_options_default(&mut options);
            options.allowed_destination = crate::publisher::ZC_LOCALITY_REMOTE;
            let mut to_peers: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                crate::publisher::z_declare_publisher(
                    z_session_loan(&peer),
                    &mut to_peers,
                    ke,
                    &mut options
                ),
                Z_OK
            );
            let matches = |publisher: &z_owned_publisher_t| {
                let mut status = z_matching_status_t { matching: false };
                assert_eq!(
                    z_publisher_get_matching_status(
                        crate::publisher::z_publisher_loan(publisher),
                        &mut status
                    ),
                    Z_OK
                );
                status.matching
            };
            let publisher_matches = || matches(&publisher) && matches(&to_peers);
            assert!(
                !matches(&publisher) && !matches(&to_peers),
                "nothing matches before the client subscribes"
            );
            let mut on_match: z_owned_closure_matching_status_t = std::mem::zeroed();
            z_closure_matching_status(
                &mut on_match,
                Some(count_matched),
                None,
                (matched as *const Heard).cast_mut().cast(),
            );
            let mut listener: z_owned_matching_listener_t = std::mem::zeroed();
            assert_eq!(
                z_publisher_declare_matching_listener(
                    crate::publisher::z_publisher_loan(&publisher),
                    &mut listener,
                    (&mut on_match as *mut z_owned_closure_matching_status_t)
                        .cast::<z_moved_closure_matching_status_t>(),
                ),
                Z_OK,
                "the publisher's filter takes a listener"
            );
            assert_eq!(matched.samples.load(SeqCst), 0);

            let mut subscriber = subscribe(&client, ke, heard);
            assert!(
                settle_until(publisher_matches),
                "the publisher matches the client's subscriber"
            );
            assert!(
                settle_until(|| matched.samples.load(SeqCst) > 0),
                "the listener is told the publisher matches"
            );
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            assert!(
                settle_until(|| !matches(&publisher) && !matches(&to_peers)),
                "the publishers match nothing once the subscriber goes"
            );
            assert_eq!(
                z_undeclare_matching_listener(
                    (&mut listener as *mut z_owned_matching_listener_t)
                        .cast::<z_moved_matching_listener_t>()
                ),
                Z_OK
            );
            for publisher in [&mut publisher, &mut to_peers] {
                assert_eq!(
                    crate::publisher::z_undeclare_publisher(
                        (publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                    ),
                    Z_OK
                );
            }

            #[cfg(all(feature = "query", feature = "queryable"))]
            {
                use crate::abi::{z_moved_querier_t, z_moved_queryable_t, z_owned_querier_t};
                static LEN: usize = 3;
                let mut querier: z_owned_querier_t = std::mem::zeroed();
                assert_eq!(
                    crate::querier::z_declare_querier(
                        z_session_loan(&peer),
                        &mut querier,
                        ke,
                        std::ptr::null_mut()
                    ),
                    Z_OK
                );
                let querier_matches = || {
                    let mut status = z_matching_status_t { matching: false };
                    assert_eq!(
                        crate::matching::z_querier_get_matching_status(
                            crate::querier::z_querier_loan(&querier),
                            &mut status
                        ),
                        Z_OK
                    );
                    status.matching
                };
                assert!(
                    !querier_matches(),
                    "nothing answers before the client's queryable"
                );
                let mut queryable = answer_on(&client, ke, &LEN);
                assert!(
                    settle_until(querier_matches),
                    "the querier matches the client's queryable"
                );
                assert_eq!(
                    crate::query::z_undeclare_queryable(
                        (&mut queryable as *mut crate::abi::z_owned_queryable_t)
                            .cast::<z_moved_queryable_t>()
                    ),
                    Z_OK
                );
                assert!(
                    settle_until(|| !querier_matches()),
                    "the querier matches nothing once the queryable goes"
                );
                assert_eq!(
                    crate::querier::z_undeclare_querier(
                        (&mut querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
                    ),
                    Z_OK
                );
            }
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A publisher and a querier that send to their own session alone are matched by what that
    /// session declares, as zenoh's status of one reads that session's subscribers and queryables
    /// (`zenoh/src/api/session.rs` @ `fn matching_status_local(`): false while only the client's
    /// subscriber (queryable) stands, though a publisher (querier) to the peers on the same key
    /// matches it, the CONTROL that the client's declaration arrived; true, by the status and the
    /// listener, once the session declares its own, of whatever origin; false again once that one
    /// goes. Turned red by an engine that answers no matching asked by key, one whose answer for
    /// the session alone counts a peer's declaration, or one that leaves out a subscriber of its
    /// own that hears the peers alone, which matches a publisher to both and not one to the peers
    /// alone, as zenoh's status reads them (same file, `Locality::Any => {`).
    #[cfg(all(feature = "peer", feature = "local-subscriber"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn an_entity_to_its_own_session_alone_is_matched_by_that_sessions_own_declarations() {
        use crate::abi::{
            z_moved_publisher_t, z_moved_session_t, z_moved_subscriber_t, z_owned_publisher_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::matching::{
            z_closure_matching_status, z_matching_status_t, z_moved_closure_matching_status_t,
            z_moved_matching_listener_t, z_owned_closure_matching_status_t,
            z_owned_matching_listener_t, z_publisher_declare_matching_listener,
            z_publisher_get_matching_status, z_undeclare_matching_listener,
        };
        use crate::publisher::{
            z_publisher_loan, z_publisher_options_default, z_publisher_options_t, zc_locality_t,
            ZC_LOCALITY_REMOTE, ZC_LOCALITY_SESSION_LOCAL,
        };
        use std::sync::atomic::Ordering::SeqCst;

        /// A publisher of `ke` on `session` that sends to `destination`.
        unsafe fn publisher_to(
            session: &z_owned_session_t,
            ke: *const crate::abi::z_loaned_keyexpr_t,
            destination: zc_locality_t,
        ) -> z_owned_publisher_t {
            // SAFETY: the options and the publisher are locals handed on.
            unsafe {
                let mut options: z_publisher_options_t = std::mem::zeroed();
                z_publisher_options_default(&mut options);
                options.allowed_destination = destination;
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                assert_eq!(
                    crate::publisher::z_declare_publisher(
                        z_session_loan(session),
                        &mut publisher,
                        ke,
                        &mut options
                    ),
                    Z_OK
                );
                publisher
            }
        }

        /// Whether `publisher` matches now.
        unsafe fn publisher_matches(publisher: &z_owned_publisher_t) -> bool {
            let mut status = z_matching_status_t { matching: false };
            // SAFETY: the publisher is the test's, loaned for the call.
            unsafe {
                assert_eq!(
                    z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status),
                    Z_OK
                );
            }
            status.matching
        }

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        let own_heard: &'static Heard = Box::leak(Box::default());
        let matched: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let key = CString::new("wz/coop/own-matching").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut own = publisher_to(&peer, ke, ZC_LOCALITY_SESSION_LOCAL);
            let mut remote = publisher_to(&peer, ke, ZC_LOCALITY_REMOTE);
            let mut any = publisher_to(&peer, ke, crate::publisher::ZC_LOCALITY_ANY);
            let mut on_match: z_owned_closure_matching_status_t = std::mem::zeroed();
            z_closure_matching_status(
                &mut on_match,
                Some(count_matched),
                None,
                (matched as *const Heard).cast_mut().cast(),
            );
            let mut listener: z_owned_matching_listener_t = std::mem::zeroed();
            assert_eq!(
                z_publisher_declare_matching_listener(
                    z_publisher_loan(&own),
                    &mut listener,
                    (&mut on_match as *mut z_owned_closure_matching_status_t)
                        .cast::<z_moved_closure_matching_status_t>(),
                ),
                Z_OK,
                "the session alone takes a listener on the key"
            );
            assert!(!publisher_matches(&own));

            let mut theirs = subscribe(&client, ke, heard);
            assert!(
                settle_until(|| publisher_matches(&remote)),
                "control: the client's subscriber reached the peer"
            );
            assert!(
                !publisher_matches(&own),
                "a peer's subscriber does not match a publisher to its own session alone"
            );
            assert_eq!(matched.samples.load(SeqCst), 0);

            let mut ours = subscribe(&peer, ke, own_heard);
            assert!(
                settle_until(|| publisher_matches(&own)),
                "the session's own subscriber matches it"
            );
            assert!(
                settle_until(|| matched.samples.load(SeqCst) > 0),
                "the listener is told it matches"
            );
            for subscriber in [&mut ours, &mut theirs] {
                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (subscriber as *mut crate::abi::z_owned_subscriber_t)
                            .cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
            }
            assert!(
                settle_until(|| !publisher_matches(&own) && !publisher_matches(&remote)),
                "neither matches once both subscribers went"
            );

            // A subscriber of the session's own that hears only the peers matches it all the
            // same, as zenoh's status counts each of its own whatever its origin.
            let mut sub_options: crate::sub::z_subscriber_options_t = std::mem::zeroed();
            crate::sub::z_subscriber_options_default(&mut sub_options);
            sub_options.allowed_origin = ZC_LOCALITY_REMOTE;
            let mut closure: crate::abi::z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear),
                None,
                (own_heard as *const Heard).cast_mut().cast(),
            );
            let mut remote_only: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(&peer),
                    &mut remote_only,
                    ke,
                    (&mut closure as *mut crate::abi::z_owned_closure_sample_t)
                        .cast::<crate::abi::z_moved_closure_sample_t>(),
                    &mut sub_options,
                ),
                Z_OK
            );
            assert!(
                settle_until(|| publisher_matches(&own)),
                "the session's own subscriber of the peers alone matches it"
            );
            assert!(
                publisher_matches(&any),
                "and a publisher to both, which counts its own session first"
            );
            assert!(
                !publisher_matches(&remote),
                "but not one to the peers alone"
            );
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut remote_only as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            assert!(settle_until(|| !publisher_matches(&own)));
            assert_eq!(
                z_undeclare_matching_listener(
                    (&mut listener as *mut z_owned_matching_listener_t)
                        .cast::<z_moved_matching_listener_t>()
                ),
                Z_OK
            );
            for publisher in [&mut own, &mut remote, &mut any] {
                assert_eq!(
                    crate::publisher::z_undeclare_publisher(
                        (publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                    ),
                    Z_OK
                );
            }

            #[cfg(all(feature = "query", feature = "queryable", feature = "local-queryable"))]
            {
                use crate::abi::{z_moved_querier_t, z_moved_queryable_t, z_owned_querier_t};
                use crate::querier::{
                    z_querier_loan, z_querier_options_default, z_querier_options_t,
                };

                /// A querier of `ke` on `session` that asks `destination`.
                unsafe fn querier_to(
                    session: &z_owned_session_t,
                    ke: *const crate::abi::z_loaned_keyexpr_t,
                    destination: zc_locality_t,
                ) -> z_owned_querier_t {
                    // SAFETY: the options and the querier are locals handed on.
                    unsafe {
                        let mut options: z_querier_options_t = std::mem::zeroed();
                        z_querier_options_default(&mut options);
                        options.allowed_destination = destination;
                        let mut querier: z_owned_querier_t = std::mem::zeroed();
                        assert_eq!(
                            crate::querier::z_declare_querier(
                                z_session_loan(session),
                                &mut querier,
                                ke,
                                &mut options
                            ),
                            Z_OK
                        );
                        querier
                    }
                }

                /// Whether `querier` matches now.
                unsafe fn querier_matches(querier: &z_owned_querier_t) -> bool {
                    let mut status = z_matching_status_t { matching: false };
                    // SAFETY: the querier is the test's, loaned for the call.
                    unsafe {
                        assert_eq!(
                            crate::matching::z_querier_get_matching_status(
                                z_querier_loan(querier),
                                &mut status
                            ),
                            Z_OK
                        );
                    }
                    status.matching
                }

                static LEN: usize = 3;
                let mut own = querier_to(&peer, ke, ZC_LOCALITY_SESSION_LOCAL);
                let mut remote = querier_to(&peer, ke, ZC_LOCALITY_REMOTE);
                let mut theirs = answer_on(&client, ke, &LEN);
                assert!(
                    settle_until(|| querier_matches(&remote)),
                    "control: the client's queryable reached the peer"
                );
                assert!(
                    !querier_matches(&own),
                    "a peer's queryable does not match a querier of its own session alone"
                );
                let mut ours = answer_on(&peer, ke, &LEN);
                assert!(
                    settle_until(|| querier_matches(&own)),
                    "the session's own queryable matches it"
                );
                for queryable in [&mut ours, &mut theirs] {
                    assert_eq!(
                        crate::query::z_undeclare_queryable(
                            (queryable as *mut crate::abi::z_owned_queryable_t)
                                .cast::<z_moved_queryable_t>()
                        ),
                        Z_OK
                    );
                }
                assert!(
                    settle_until(|| !querier_matches(&own)),
                    "it matches nothing once the session's own queryable goes"
                );
                for querier in [&mut own, &mut remote] {
                    assert_eq!(
                        crate::querier::z_undeclare_querier(
                            (querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
                        ),
                        Z_OK
                    );
                }
            }
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A querier to the peers alone counts a peer's queryable as the session's
    /// `querier-matching-includes` says: under zenoh-c's own value, on, a queryable narrower than
    /// the querier's key does not match it, and under the policy stated off, the CONTROL, it does,
    /// as the querier's own write filter counts every queryable whose key meets the querier's. A
    /// querier on the narrower key itself matches under either value, which says the queryable
    /// reached the peer. Turned red by a querier to the peers alone that reads its status off its
    /// write filter whatever the policy (`MatchSubject::answering_filter`).
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_remote_queriers_matching_counts_a_peers_queryable_as_the_policy_says() {
        use crate::abi::{
            z_moved_querier_t, z_moved_queryable_t, z_moved_session_t, z_owned_querier_t,
            z_owned_queryable_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::matching::z_matching_status_t;
        use crate::querier::{z_querier_loan, z_querier_options_default, z_querier_options_t};

        /// A querier of `ke` on `session` that asks the peers alone.
        unsafe fn remote_querier(
            session: &z_owned_session_t,
            ke: *const crate::abi::z_loaned_keyexpr_t,
        ) -> z_owned_querier_t {
            // SAFETY: the options and the querier are locals handed on.
            unsafe {
                let mut options: z_querier_options_t = std::mem::zeroed();
                z_querier_options_default(&mut options);
                options.allowed_destination = crate::publisher::ZC_LOCALITY_REMOTE;
                let mut querier: z_owned_querier_t = std::mem::zeroed();
                assert_eq!(
                    crate::querier::z_declare_querier(
                        z_session_loan(session),
                        &mut querier,
                        ke,
                        &mut options
                    ),
                    Z_OK
                );
                querier
            }
        }

        /// Whether `querier` matches now.
        unsafe fn matches(querier: &z_owned_querier_t) -> bool {
            let mut status = z_matching_status_t { matching: false };
            // SAFETY: the querier is the test's, loaned for the call.
            unsafe {
                assert_eq!(
                    crate::matching::z_querier_get_matching_status(
                        z_querier_loan(querier),
                        &mut status
                    ),
                    Z_OK
                );
            }
            status.matching
        }

        static LEN: usize = 3;
        let wide = CString::new("wz/coop/includes/**").unwrap();
        let part = CString::new("wz/coop/includes/part").unwrap();
        for (stated, wide_matches) in [
            (None, false),
            (
                Some(r#"{ policies: { "querier-matching-includes": "off" } }"#),
                true,
            ),
        ] {
            let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ];
            if let Some(object) = stated {
                entries.push(("zext", object.to_owned()));
            }
            // SAFETY: every handle is a local of the test's, used on this thread and dropped by
            // move.
            unsafe {
                let (code, mut peer) = open_stating(&entries);
                assert_eq!(code, Z_OK, "{stated:?}: the peer listens");
                let (code, mut client) = open_stating(&[
                    ("mode", "\"client\"".to_owned()),
                    ("connect/endpoints", endpoint),
                ]);
                assert_eq!(code, Z_OK, "{stated:?}: the client reaches the peer");
                let mut wide_view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut wide_view, wide.as_ptr()), Z_OK);
                let mut part_view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut part_view, part.as_ptr()), Z_OK);

                let mut on_wide = remote_querier(&peer, z_view_keyexpr_loan(&wide_view));
                let mut on_part = remote_querier(&peer, z_view_keyexpr_loan(&part_view));
                let mut queryable: z_owned_queryable_t =
                    answer_on(&client, z_view_keyexpr_loan(&part_view), &LEN);
                assert!(
                    settle_until(|| matches(&on_part)),
                    "{stated:?}: control: the client's queryable reached the peer"
                );
                if wide_matches {
                    assert!(settle_until(|| matches(&on_wide)), "{stated:?}");
                } else {
                    assert!(!matches(&on_wide), "{stated:?}");
                }

                assert_eq!(
                    crate::query::z_undeclare_queryable(
                        (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                    ),
                    Z_OK
                );
                for querier in [&mut on_wide, &mut on_part] {
                    assert_eq!(
                        crate::querier::z_undeclare_querier(
                            (querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
                        ),
                        Z_OK
                    );
                }
                z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
                z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
        }
    }

    /// A query callback that counts the queries it is handed and answers none.
    #[cfg(all(
        feature = "advanced",
        feature = "queryable",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    unsafe extern "C" fn count_query(
        _query: *mut crate::abi::z_loaned_query_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Heard` of the test's.
        unsafe {
            (*(context as *const Heard))
                .samples
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// An advanced subscriber given a period asks the source it met again each period on this
    /// engine: once its live sample names the publisher, the gets on the publisher's recovery key
    /// keep coming, which a queryable of the peer beside the publisher's cache counts. The build
    /// chooses how the jobs are run (`advanced-periodic-at-declare`: one job from the declaration,
    /// else one for each source), and either asks each period. Turned red by a job the engine does
    /// not run, or a subscriber whose declaration starts none.
    #[cfg(all(
        feature = "peer",
        feature = "advanced",
        feature = "queryable",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn an_advanced_subscriber_asks_the_source_it_met_each_period() {
        use crate::abi::{
            z_moved_closure_query_t, z_moved_closure_sample_t, z_moved_queryable_t,
            z_moved_session_t, z_owned_closure_query_t, z_owned_closure_sample_t,
            z_owned_queryable_t, z_view_keyexpr_t,
        };
        use crate::advanced::{
            ze_advanced_publisher_loan, ze_advanced_publisher_options_default,
            ze_advanced_publisher_options_t, ze_advanced_publisher_put,
            ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
            ze_declare_advanced_publisher, ze_declare_advanced_subscriber,
            ze_moved_advanced_publisher_t, ze_moved_advanced_subscriber_t,
            ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
            ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let live: &'static Lengths = Box::leak(Box::default());
        let asked: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let key = CString::new("wz/coop/periodic").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let recovery = CString::new("wz/coop/periodic/@adv/**").unwrap();
            let mut recovery_view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut recovery_view, recovery.as_ptr()),
                Z_OK
            );

            let mut on_query: z_owned_closure_query_t = std::mem::zeroed();
            crate::query::z_closure_query(
                &mut on_query,
                Some(count_query),
                None,
                (asked as *const Heard).cast_mut().cast(),
            );
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                crate::query::z_declare_queryable(
                    z_session_loan(&peer),
                    &mut queryable,
                    z_view_keyexpr_loan(&recovery_view),
                    (&mut on_query as *mut z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );

            let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            options.cache.is_enabled = true;
            options.cache.max_samples = 4;
            options.sample_miss_detection.is_enabled = true;
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_publisher(
                    z_session_loan(&peer),
                    &mut publisher,
                    ke,
                    &mut options
                ),
                Z_OK
            );

            let mut sub_options: ze_advanced_subscriber_options_t = std::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut sub_options);
            sub_options.recovery.is_enabled = true;
            sub_options.recovery.last_sample_miss_detection.is_enabled = true;
            sub_options
                .recovery
                .last_sample_miss_detection
                .periodic_queries_period_ms = 50;
            let mut closure = length_closure(live);
            let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_subscriber(
                    z_session_loan(&client),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    &mut sub_options,
                ),
                Z_OK,
                "a subscriber with periodic queries declares on this engine"
            );

            let loaned = ze_advanced_publisher_loan(&publisher);
            assert!(
                settle_until(|| {
                    let mut payload = payload_of(2);
                    assert_eq!(
                        ze_advanced_publisher_put(
                            loaned,
                            (&mut payload as *mut crate::abi::z_owned_bytes_t)
                                .cast::<crate::abi::z_moved_bytes_t>(),
                            std::ptr::null_mut(),
                        ),
                        Z_OK
                    );
                    !live.0.lock().unwrap().is_empty()
                }),
                "a live sample names the publisher to the subscriber"
            );
            let met = asked.samples.load(SeqCst);
            assert!(
                settle_until(|| asked.samples.load(SeqCst) >= met + 3),
                "the source it met is asked again each period: {} after {met}",
                asked.samples.load(SeqCst)
            );

            assert_eq!(
                ze_undeclare_advanced_subscriber(
                    (&mut subscriber as *mut ze_owned_advanced_subscriber_t)
                        .cast::<ze_moved_advanced_subscriber_t>()
                ),
                Z_OK
            );
            assert_eq!(
                ze_undeclare_advanced_publisher(
                    (&mut publisher as *mut ze_owned_advanced_publisher_t)
                        .cast::<ze_moved_advanced_publisher_t>()
                ),
                Z_OK
            );
            assert_eq!(
                crate::query::z_undeclare_queryable(
                    (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// The lengths of the payloads a sample closure was handed, in order.
    #[cfg(any(
        all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")),
        all(
            feature = "query",
            feature = "queryable",
            feature = "local-subscriber",
            feature = "timestamping",
            not(feature = "zenoh-c-no-unstable-api")
        )
    ))]
    #[derive(Debug, Default)]
    struct Lengths(std::sync::Mutex<Vec<usize>>);

    #[cfg(any(
        all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")),
        all(
            feature = "query",
            feature = "queryable",
            feature = "local-subscriber",
            feature = "timestamping",
            not(feature = "zenoh-c-no-unstable-api")
        )
    ))]
    unsafe extern "C" fn note_length(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Lengths` of the test's; the sample is the door's, live
        // for this call.
        unsafe {
            let len = crate::bytes::z_bytes_len(crate::sample::z_sample_payload(sample));
            (*(context as *const Lengths)).0.lock().unwrap().push(len);
        }
    }

    /// A sample closure whose samples `lengths` records.
    #[cfg(any(
        all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")),
        all(
            feature = "query",
            feature = "queryable",
            feature = "local-subscriber",
            feature = "timestamping",
            not(feature = "zenoh-c-no-unstable-api")
        )
    ))]
    fn length_closure(lengths: &'static Lengths) -> crate::abi::z_owned_closure_sample_t {
        // SAFETY: the closure is a local handed on by move; the context is 'static.
        unsafe {
            let mut closure: crate::abi::z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(note_length),
                None,
                (lengths as *const Lengths).cast_mut().cast(),
            );
            closure
        }
    }

    /// A matching listener's call that counts each time it is told the entity matches.
    unsafe extern "C" fn count_matched(
        status: *const crate::matching::z_matching_status_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Heard` of the test's; the status is the door's, live
        // for this call.
        unsafe {
            if (*status).matching {
                (*(context as *const Heard))
                    .samples
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    /// Wait until `done` holds, within a bound that only names a stall.
    fn settle_until(mut done: impl FnMut() -> bool) -> bool {
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < stall {
            if done() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        done()
    }

    /// An advanced publisher and subscriber on two sessions of this engine, a peer that listens
    /// and a client that dials it: the samples the publisher put before the subscriber came are
    /// answered out of its cache by the subscriber's history get, in order, and the one put after
    /// follows them live; the publisher matches the subscriber, by its status and its listener,
    /// read off the write filter of the plain publisher it sends through; the subscriber's
    /// detection of
    /// publishers is told the publisher's token, and the publisher's identity is its session's.
    /// Turned red by a cache that answers nothing on this engine, a sample that is not stamped
    /// and numbered, a matching read off nothing, or a token the publisher did not declare.
    #[cfg(all(
        feature = "peer",
        feature = "advanced",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn an_advanced_publishers_cache_answers_a_late_subscriber_and_live_samples_follow() {
        use crate::abi::{
            z_moved_closure_sample_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_closure_sample_t, z_owned_subscriber_t, z_view_keyexpr_t,
        };
        use crate::advanced::{
            ze_advanced_publisher_id, ze_advanced_publisher_loan,
            ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
            ze_advanced_publisher_put, ze_advanced_subscriber_detect_publishers,
            ze_advanced_subscriber_loan, ze_advanced_subscriber_options_default,
            ze_advanced_subscriber_options_t, ze_declare_advanced_publisher,
            ze_declare_advanced_subscriber, ze_moved_advanced_publisher_t,
            ze_moved_advanced_subscriber_t, ze_owned_advanced_publisher_t,
            ze_owned_advanced_subscriber_t, ze_undeclare_advanced_publisher,
            ze_undeclare_advanced_subscriber,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let history: &'static Lengths = Box::leak(Box::default());
        let detected: &'static Heard = Box::leak(Box::default());
        let matched: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let key = CString::new("wz/coop/advanced").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);

            let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            options.cache.is_enabled = true;
            options.cache.max_samples = 10;
            options.sample_miss_detection.is_enabled = true;
            options.publisher_detection = true;
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_publisher(
                    z_session_loan(&peer),
                    &mut publisher,
                    ke,
                    &mut options
                ),
                Z_OK,
                "a cache with miss detection declares on a peer that does not stamp"
            );
            let loaned = ze_advanced_publisher_loan(&publisher);
            let id = ze_advanced_publisher_id(loaned);
            assert_eq!(id.zid.id, crate::zid::z_info_zid(z_session_loan(&peer)).id);
            let put = |len: usize| {
                let mut payload = payload_of(len);
                ze_advanced_publisher_put(
                    loaned,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t)
                        .cast::<crate::abi::z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            };
            for len in 1..=3 {
                assert_eq!(put(len), Z_OK);
            }
            let mut on_match: crate::matching::z_owned_closure_matching_status_t =
                std::mem::zeroed();
            crate::matching::z_closure_matching_status(
                &mut on_match,
                Some(count_matched),
                None,
                (matched as *const Heard).cast_mut().cast(),
            );
            let mut listener: crate::matching::z_owned_matching_listener_t = std::mem::zeroed();
            assert_eq!(
                crate::matching::ze_advanced_publisher_declare_matching_listener(
                    loaned,
                    &mut listener,
                    (&mut on_match as *mut crate::matching::z_owned_closure_matching_status_t)
                        .cast::<crate::matching::z_moved_closure_matching_status_t>(),
                ),
                Z_OK
            );
            assert_eq!(
                matched.samples.load(std::sync::atomic::Ordering::SeqCst),
                0,
                "nothing matches before the client subscribes"
            );

            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let mut sub_options: ze_advanced_subscriber_options_t = std::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut sub_options);
            sub_options.history.is_enabled = true;
            let mut closure = length_closure(history);
            let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_subscriber(
                    z_session_loan(&client),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    &mut sub_options,
                ),
                Z_OK
            );
            assert!(
                settle_until(|| history.0.lock().unwrap().len() >= 3),
                "the history get was answered out of the cache: {:?}",
                history.0.lock().unwrap()
            );
            assert_eq!(*history.0.lock().unwrap(), [1, 2, 3]);

            assert_eq!(put(4), Z_OK);
            assert!(
                settle_until(|| history.0.lock().unwrap().len() >= 4),
                "the sample put after the history followed it live"
            );
            assert_eq!(*history.0.lock().unwrap(), [1, 2, 3, 4]);

            let mut status = crate::matching::z_matching_status_t { matching: false };
            assert!(
                settle_until(|| {
                    assert_eq!(
                        crate::matching::ze_advanced_publisher_get_matching_status(
                            loaned,
                            &mut status
                        ),
                        Z_OK
                    );
                    status.matching
                }),
                "the publisher matches the client's subscriber"
            );
            assert!(
                settle_until(|| matched.samples.load(std::sync::atomic::Ordering::SeqCst) > 0),
                "the matching listener is told the publisher matches"
            );
            assert_eq!(
                crate::matching::z_undeclare_matching_listener(
                    (&mut listener as *mut crate::matching::z_owned_matching_listener_t)
                        .cast::<crate::matching::z_moved_matching_listener_t>()
                ),
                Z_OK
            );

            let mut detection: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut detection,
                Some(hear),
                None,
                (detected as *const Heard).cast_mut().cast(),
            );
            let mut detect_options =
                crate::liveliness::z_liveliness_subscriber_options_t { history: true };
            let mut detector: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                ze_advanced_subscriber_detect_publishers(
                    ze_advanced_subscriber_loan(&subscriber),
                    &mut detector,
                    (&mut detection as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    &mut detect_options,
                ),
                Z_OK
            );
            assert!(
                settle_until(|| detected.samples.load(std::sync::atomic::Ordering::SeqCst) > 0),
                "the detection is told the publisher's token"
            );

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut detector as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            assert_eq!(
                ze_undeclare_advanced_subscriber(
                    (&mut subscriber as *mut ze_owned_advanced_subscriber_t)
                        .cast::<ze_moved_advanced_subscriber_t>()
                ),
                Z_OK
            );
            assert_eq!(
                ze_undeclare_advanced_publisher(
                    (&mut publisher as *mut ze_owned_advanced_publisher_t)
                        .cast::<ze_moved_advanced_publisher_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// An advanced publisher is refused before anything is declared, the gravestone left: on no
    /// session (`Z_ENULL`), with a heartbeat of no period (`Z_EINVAL`), and with a cache that
    /// orders by time on a session whose role does not stamp (`Z_EGENERIC`, as upstream's
    /// publisher on a node with no clock); the same cache on a session that stamps is declared.
    /// Turned red by a refusal that declares, or a clock read off anything but the session's.
    #[cfg(all(
        feature = "peer",
        feature = "advanced",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "timestamping"
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn an_advanced_publisher_is_refused_where_its_options_or_its_session_refuse_it() {
        use crate::abi::{z_moved_session_t, z_view_keyexpr_t};
        use crate::advanced::{
            ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
            ze_declare_advanced_publisher, ze_internal_advanced_publisher_check,
            ze_moved_advanced_publisher_t, ze_owned_advanced_publisher_t,
            ze_undeclare_advanced_publisher, ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let key = CString::new("wz/coop/advanced/refused").unwrap();
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let declare =
                |session: *const crate::abi::z_loaned_session_t,
                 options: &mut ze_advanced_publisher_options_t| {
                    let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
                    let code = ze_declare_advanced_publisher(session, &mut publisher, ke, options);
                    let declared = ze_internal_advanced_publisher_check(&publisher);
                    if declared {
                        assert_eq!(
                            ze_undeclare_advanced_publisher(
                                (&mut publisher as *mut ze_owned_advanced_publisher_t)
                                    .cast::<ze_moved_advanced_publisher_t>()
                            ),
                            Z_OK
                        );
                    }
                    (code, declared)
                };
            let mut plain: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut plain);
            assert_eq!(declare(std::ptr::null(), &mut plain), (Z_ENULL, false));

            let mut no_period: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut no_period);
            no_period.sample_miss_detection.is_enabled = true;
            no_period.sample_miss_detection.heartbeat_mode =
                ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC;
            no_period.sample_miss_detection.heartbeat_period_ms = 0;
            let mut by_time: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut by_time);
            by_time.cache.is_enabled = true;

            for (stamps, cached) in [(false, crate::result::Z_EGENERIC), (true, Z_OK)] {
                let mut entries = vec![
                    ("mode", "\"peer\"".to_owned()),
                    (
                        "listen/endpoints",
                        format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port()),
                    ),
                ];
                if stamps {
                    entries.push(("timestamping", "{ enabled: { peer: true } }".to_owned()));
                }
                let (code, mut session) = open_stating(&entries);
                assert_eq!(code, Z_OK);
                let loaned = z_session_loan(&session);
                assert_eq!(
                    declare(loaned, &mut no_period),
                    (crate::result::Z_EINVAL, false),
                    "a heartbeat of no period, stamping {stamps}"
                );
                assert_eq!(
                    declare(loaned, &mut by_time),
                    (cached, cached == Z_OK),
                    "a cache ordered by time, stamping {stamps}"
                );
                assert_eq!(declare(loaned, &mut plain), (Z_OK, true));
                z_session_drop(
                    (&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                );
            }
        }
    }

    /// The switch doors' statements on this engine, on sessions whose document turns their
    /// policies on: a put limited to the client's one connect row reaches the peer and one
    /// limited to a slot the client has no link at reaches nobody; a put stating a retry, and one
    /// stating the all-or-none form, are each sent once where the form of the build carries them
    /// out (`wz_capi_coop::CARRIES_ADMISSION_RETRY`, `wz_capi_coop::CARRIES_ATOMIC_TX`, asserted
    /// against the form's features) and refused by name (`Z_EUNAVAILABLE`), sending nothing,
    /// where it does not; a get addressed to the peer is answered by it and one addressed
    /// to a node no face reaches ends with no reply. Turned red by an engine that drops a stated
    /// set, a retry, a target or an all-or-none publish it carries, or that sends one it cannot.
    #[cfg(all(feature = "peer", feature = "switch-doors"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn the_switch_doors_statements_are_carried_where_their_policies_are_on() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_closure_reply_t, z_moved_queryable_t, z_moved_session_t,
            z_owned_closure_reply_t, z_owned_queryable_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::switch_doors::{
            wz_capi_c_get_ext, wz_capi_c_publish_ext_default, wz_capi_c_publish_ext_t,
            wz_capi_c_put_ext, wz_capi_c_query_ext_default, wz_capi_c_query_ext_t,
        };
        use std::sync::atomic::Ordering::SeqCst;

        // The branch the all-or-none and retry legs below take is the form's: the engine carries
        // both out on a build that listens (`peer`), on each face's own send place where the
        // face's locks are made, a build that joins a peer's second link to its face
        // (`transport_multilink` without `router-node`) among them, and under the session's one
        // lock where they are not.
        let carried = cfg!(feature = "peer");
        assert_eq!(
            wz_capi_coop::CARRIES_ATOMIC_TX,
            carried,
            "whether this form carries the all-or-none form out"
        );
        assert_eq!(
            wz_capi_coop::CARRIES_ADMISSION_RETRY,
            carried,
            "whether this form carries a stated retry out"
        );

        static ANSWERS: usize = 5;
        let policies = r#"{ policies: { "entity-link-restriction": "on",
            "publisher-admission-retry": "on", "multi-route-atomic-tx": "on",
            "targeted-query": "on" } }"#;
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
                ("zext", policies.to_owned()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
                ("zext", policies.to_owned()),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let key = CString::new("wz/coop/switch").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            let put_stating = |ext: &wz_capi_c_publish_ext_t| {
                let mut payload = payload_of(3);
                wz_capi_c_put_ext(
                    z_session_loan(&client),
                    ke,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                    ext,
                )
            };
            let mut stated: wz_capi_c_publish_ext_t = std::mem::zeroed();
            wz_capi_c_publish_ext_default(&mut stated);

            let connect_row = |row| {
                1u64 << wz_session_core::link_restriction::LinkSlot::dial(row)
                    .expect("a connect row of the build")
                    .get()
            };
            let dialled = wz_capi_c_publish_ext_t {
                link_mask: connect_row(0),
                ..stated
            };
            assert!(
                send_until_heard(heard, || put_stating(&dialled)),
                "a put limited to the dialled link reached the peer"
            );
            let settle = || std::thread::sleep(std::time::Duration::from_millis(200));
            // The client lists one endpoint: its second connect row is no link of it.
            let no_link = wz_capi_c_publish_ext_t {
                link_mask: connect_row(1),
                ..stated
            };
            let atomic = wz_capi_c_publish_ext_t {
                all_or_none: 1,
                ..stated
            };
            settle();
            let before = heard.samples.load(SeqCst);
            for _ in 0..3 {
                assert_eq!(put_stating(&no_link), Z_OK);
                if !carried {
                    assert_eq!(
                        put_stating(&atomic),
                        crate::result::Z_EUNAVAILABLE,
                        "a build that cannot carry the all-or-none form refuses it by name"
                    );
                }
            }
            settle();
            assert_eq!(
                heard.samples.load(SeqCst),
                before,
                "neither a put on no link nor a refused all-or-none one was heard"
            );
            let before = if carried {
                assert_eq!(
                    put_stating(&atomic),
                    Z_OK,
                    "a build that carries the all-or-none form sends it"
                );
                let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
                while heard.samples.load(SeqCst) == before && std::time::Instant::now() < stall {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                settle();
                assert_eq!(
                    heard.samples.load(SeqCst),
                    before + 1,
                    "the all-or-none put reached the client's one face once"
                );
                before + 1
            } else {
                before
            };
            let retried = wz_capi_c_publish_ext_t {
                attempts: 2,
                delay_ms: 10,
                ..stated
            };
            let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
            if carried {
                assert_eq!(put_stating(&retried), Z_OK);
                while heard.samples.load(SeqCst) == before && std::time::Instant::now() < stall {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                assert_eq!(
                    heard.samples.load(SeqCst),
                    before + 1,
                    "the retried put was heard"
                );
            } else {
                assert_eq!(
                    put_stating(&retried),
                    crate::result::Z_EUNAVAILABLE,
                    "a build that cannot carry a retry out refuses it by name"
                );
                settle();
                assert_eq!(
                    heard.samples.load(SeqCst),
                    before,
                    "a refused retried put was not heard"
                );
            }

            let mut queryable = answer_on(&peer, ke, &ANSWERS);
            let ask = |target: crate::zid::z_id_t, answered: &Answered| {
                let mut ext: wz_capi_c_query_ext_t = std::mem::zeroed();
                wz_capi_c_query_ext_default(&mut ext);
                ext.has_target = 1;
                ext.target = target;
                let mut closure = reply_closure(answered);
                let mut options: crate::get::z_get_options_t = std::mem::zeroed();
                crate::get::z_get_options_default(&mut options);
                options.timeout_ms = GET_TIMEOUT_MS;
                wz_capi_c_get_ext(
                    z_session_loan(&client),
                    ke,
                    std::ptr::null(),
                    (&mut closure as *mut z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    &mut options,
                    &ext,
                )
            };
            let to_peer: &'static Answered = Box::leak(Box::default());
            let peer_id = crate::zid::z_info_zid(z_session_loan(&peer));
            assert!(
                ask_until_answered(to_peer, || ask(peer_id, to_peer)),
                "a get addressed to the peer is answered by it"
            );
            assert_eq!(to_peer.bytes.load(SeqCst), ANSWERS);
            let elsewhere: &'static Answered = Box::leak(Box::default());
            let nobody = crate::zid::z_id_t { id: [7u8; 16] };
            assert_eq!(ask(nobody, elsewhere), Z_OK);
            while elsewhere.ended.load(SeqCst) == 0 && std::time::Instant::now() < stall {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(elsewhere.ended.load(SeqCst), 1, "the get ended");
            assert_eq!(
                elsewhere.replies.load(SeqCst),
                0,
                "a get addressed to a node no face reaches has no reply"
            );

            assert_eq!(
                crate::query::z_undeclare_queryable(
                    (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<crate::abi::z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A router whose south is kept apart by subregions (`gateway/south`) reads the partition into
    /// its plan and opens as the node that places its remotes by it. The CONTROL is the preset,
    /// which the plan reads as no partition and which opens too. Turned red by a build whose reader
    /// of the key is left out (the open refuses `gateway/south` as not carried) or that drops the
    /// subregions from the plan.
    #[cfg(feature = "router-node")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_router_that_keeps_its_south_apart_plans_the_partition_and_opens() {
        use wz_session_core::region_partition::SouthPartition;

        let batch = wz_session_core::limits::SessionLimits::defaults()
            .pico_unicast_batch_bytes()
            .to_string();
        for (south, partitioned) in [
            (
                r#"{ south: [ { filters: [ { modes: ["peer"] } ] } ] }"#,
                true,
            ),
            (r#"{ south: "auto" }"#, false),
        ] {
            let listen = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
            let document = || {
                stating(&[
                    ("mode", "\"router\""),
                    ("listen/endpoints", &listen),
                    ("gateway", south),
                    ("scouting/multicast/enabled", "false"),
                    ("transport/link/tx/batch_size", &batch),
                ])
            };
            let plan = plan_of(&document()).expect("the router's document plans");
            assert_eq!(
                matches!(plan.gateway_south, SouthPartition::Custom(_)),
                partitioned,
                "{south}"
            );
            let opened = open_config(document(), NO_SHM_CLIENTS);
            assert!(opened.is_ok(), "{south}: {:?}", opened.err());
        }
    }

    /// The switch doors' statements on a session opened as a router, which this engine opens as a
    /// node whatever its south (`OpenPlan::node_role`): the session routes between its own
    /// faces, so a stated set of links or a stated target is carried as on any session. The session
    /// states the two
    /// policies on, and the bodies are handed statements those policies admitted. The
    /// all-or-none form and a retry are left out: whether a build carries them is its face
    /// places' (`wz_capi_coop::CARRIES_ATOMIC_TX`, `CARRIES_ADMISSION_RETRY`), not the
    /// router's. Turned red by a router session that refuses a stated link or target, or
    /// declares nothing for one.
    #[cfg(all(feature = "router-node", feature = "switch-doors"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_router_session_carries_a_call_that_states_links_or_a_target() {
        use crate::abi::{
            z_moved_liveliness_token_t, z_moved_publisher_t, z_moved_querier_t,
            z_moved_queryable_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_liveliness_token_t, z_owned_publisher_t, z_owned_querier_t,
            z_owned_queryable_t, z_owned_subscriber_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::statement::QueryStatement;
        use wz_session_core::link_restriction::LinkRestriction;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::session_zid::SessionZid;

        let listen = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        // The session's own policies, which the engine reads again of each call the doors
        // admitted.
        let policies =
            r#"{ policies: { "entity-link-restriction": "on", "targeted-query": "on" } }"#;
        let one_link =
            LinkRestriction::only([wz_session_core::link_restriction::LinkSlot::listener(0)
                .expect("a listen row of the build")
                .get()])
            .expect("one slot");
        let links = PublishOptions::default().with_links(one_link);
        let target = QueryStatement {
            links: LinkRestriction::Any,
            target_peer: Some(SessionZid::from([0x01])),
        };
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
        // each moved closure is a gravestone, which a declaration takes as no callback.
        unsafe {
            let (code, mut session) = open_stating(&[
                ("mode", "\"router\"".to_owned()),
                ("listen/endpoints", listen.clone()),
                ("zext", policies.to_owned()),
            ]);
            if code != Z_OK {
                let batch = wz_session_core::limits::SessionLimits::defaults()
                    .pico_unicast_batch_bytes()
                    .to_string();
                let why = open_config(
                    stating(&[
                        ("mode", "\"router\""),
                        ("listen/endpoints", &listen),
                        ("zext", policies),
                        ("scouting/multicast/enabled", "false"),
                        ("transport/link/tx/batch_size", &batch),
                    ]),
                    NO_SHM_CLIENTS,
                )
                .err();
                panic!("the router did not open ({code}): {why:?}");
            }
            let key = CString::new("wz/coop/switch/router").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let loaned = z_session_loan(&session);

            let mut payload = payload_of(3);
            assert_eq!(
                crate::put::put_stated(
                    loaned,
                    ke,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t)
                        .cast::<crate::abi::z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                    Ok(links.clone())
                ),
                Z_OK,
                "a put that states a link"
            );
            assert_eq!(
                crate::put::delete_stated(loaned, ke, std::ptr::null_mut(), Ok(links.clone())),
                Z_OK,
                "a delete that states a link"
            );

            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                crate::publisher::declare_publisher_stated(
                    loaned,
                    &mut publisher,
                    ke,
                    std::ptr::null_mut(),
                    Ok(links)
                ),
                Z_OK,
                "a publisher that states a link"
            );
            assert!(crate::publisher::z_internal_publisher_check(&publisher));
            assert_eq!(
                crate::publisher::z_undeclare_publisher(
                    (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );

            let mut querier: z_owned_querier_t = std::mem::zeroed();
            assert_eq!(
                crate::querier::declare_querier_stated(
                    loaned,
                    &mut querier,
                    ke,
                    std::ptr::null_mut(),
                    Ok(target)
                ),
                Z_OK,
                "a querier that states a target"
            );
            assert!(crate::querier::z_internal_querier_check(&querier));
            assert_eq!(
                crate::querier::z_undeclare_querier(
                    (&mut querier as *mut z_owned_querier_t).cast::<z_moved_querier_t>()
                ),
                Z_OK
            );

            let mut sample: crate::abi::z_moved_closure_sample_t = std::mem::zeroed();
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::declare_subscriber_on(
                    loaned,
                    &mut subscriber,
                    ke,
                    &mut sample,
                    std::ptr::null_mut(),
                    Ok(one_link)
                ),
                Z_OK,
                "a subscriber that states a link"
            );
            assert!(crate::sub::z_internal_subscriber_check(&subscriber));
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );

            let mut handler: crate::abi::z_moved_closure_query_t = std::mem::zeroed();
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                crate::query::declare_queryable_on(
                    loaned,
                    &mut queryable,
                    ke,
                    &mut handler,
                    std::ptr::null_mut(),
                    Ok(one_link)
                ),
                Z_OK,
                "a queryable that states a link"
            );
            assert!(crate::query::z_internal_queryable_check(&queryable));
            assert_eq!(
                crate::query::z_undeclare_queryable(
                    (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );

            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            assert_eq!(
                crate::liveliness::declare_token_on(loaned, &mut token, ke, Ok(one_link)),
                Z_OK,
                "a token that states a link"
            );
            assert!(crate::liveliness::z_internal_liveliness_token_check(&token));
            assert_eq!(
                crate::liveliness::z_liveliness_undeclare_token(
                    (&mut token as *mut z_owned_liveliness_token_t)
                        .cast::<z_moved_liveliness_token_t>()
                ),
                Z_OK
            );

            let mut live: crate::abi::z_moved_closure_sample_t = std::mem::zeroed();
            let mut watcher: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::liveliness::declare_subscriber_on(
                    loaned,
                    &mut watcher,
                    ke,
                    &mut live,
                    std::ptr::null_mut(),
                    Ok(one_link)
                ),
                Z_OK,
                "a liveliness subscriber that states a link"
            );
            assert!(crate::sub::z_internal_subscriber_check(&watcher));
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut watcher as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );

            z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A session's own get reaches its own queryable as zenoh's does, which hands a get to the
    /// session's queryables beside sending it (`zenoh/src/api/session.rs` @
    /// `if destination != Locality::Remote {`), under the zenoh-c original's `local-queryable`
    /// policy, which is on. The CONTROL is the same session and get with the policy off: the get
    /// ends with no reply. Turned red by an engine that asks none of its own queryables, or asks
    /// them under the policy off.
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        feature = "local-queryable"
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_sessions_own_get_reaches_its_own_queryable_only_under_the_policy() {
        use crate::abi::{
            z_moved_closure_reply_t, z_moved_queryable_t, z_moved_session_t,
            z_owned_closure_reply_t, z_owned_queryable_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        static ANSWERS: usize = 9;
        let key = CString::new("wz/coop/own/asked").unwrap();
        for (stated, replies) in [
            (None, 1),
            (Some(r#"{ policies: { "local-queryable": "off" } }"#), 0),
        ] {
            let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ];
            if let Some(object) = stated {
                entries.push(("zext", object.to_owned()));
            }
            let answered: &'static Answered = Box::leak(Box::default());
            // SAFETY: every handle is a local of the test's, used on this thread and dropped by
            // move.
            unsafe {
                let (code, mut session) = open_stating(&entries);
                assert_eq!(code, Z_OK, "{stated:?}");
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
                let ke = z_view_keyexpr_loan(&view);
                let mut queryable = answer_on(&session, ke, &ANSWERS);
                let mut closure = reply_closure(answered);
                let mut options: crate::get::z_get_options_t = std::mem::zeroed();
                crate::get::z_get_options_default(&mut options);
                options.timeout_ms = GET_TIMEOUT_MS;
                assert_eq!(
                    crate::get::z_get(
                        z_session_loan(&session),
                        ke,
                        std::ptr::null(),
                        (&mut closure as *mut z_owned_closure_reply_t)
                            .cast::<z_moved_closure_reply_t>(),
                        &mut options,
                    ),
                    Z_OK
                );
                let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
                while answered.ended.load(SeqCst) == 0 && std::time::Instant::now() < stall {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                assert_eq!(answered.ended.load(SeqCst), 1, "the get ended: {stated:?}");
                assert_eq!(answered.replies.load(SeqCst), replies, "{stated:?}");
                if replies > 0 {
                    assert_eq!(answered.bytes.load(SeqCst), ANSWERS);
                }
                assert_eq!(
                    crate::query::z_undeclare_queryable(
                        (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                    ),
                    Z_OK
                );
                z_session_drop(
                    (&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                );
            }
        }
    }

    /// What a subscriber's closure was handed about the timestamps of its samples: how many
    /// carried one and how many none, and the last one carried.
    #[cfg(feature = "timestamping")]
    #[derive(Default)]
    struct Stamps {
        stamped: std::sync::atomic::AtomicUsize,
        unstamped: std::sync::atomic::AtomicUsize,
        last: std::sync::Mutex<Option<crate::timestamp::z_timestamp_t>>,
    }

    #[cfg(feature = "timestamping")]
    unsafe extern "C" fn hear_stamp(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        use std::sync::atomic::Ordering::SeqCst;
        // SAFETY: the context is a leaked `Stamps` of the test's; the sample is the door's, live
        // for this call, and so is the timestamp it lends.
        unsafe {
            let stamps = &*(context as *const Stamps);
            let timestamp = crate::sample::z_sample_timestamp(sample);
            if timestamp.is_null() {
                stamps.unstamped.fetch_add(1, SeqCst);
            } else {
                *stamps.last.lock().unwrap() = Some(*timestamp);
                stamps.stamped.fetch_add(1, SeqCst);
            }
        }
    }

    /// A subscriber of `key` on `session` whose samples' timestamps `stamps` keeps.
    #[cfg(feature = "timestamping")]
    unsafe fn subscribe_stamps(
        session: &z_owned_session_t,
        key: *const crate::abi::z_loaned_keyexpr_t,
        stamps: &'static Stamps,
    ) -> crate::abi::z_owned_subscriber_t {
        use crate::abi::{z_moved_closure_sample_t, z_owned_closure_sample_t};
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear_stamp),
                None,
                (stamps as *const Stamps).cast_mut().cast(),
            );
            let mut subscriber: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    key,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    }

    /// A session whose config enables timestamping for its role stamps its own puts off its node
    /// clock, with its own id, and `z_timestamp_new` reads the same clock: the time it gives is
    /// after the one the put carried. It stamps a bare put it receives too, with its own id; the
    /// CONTROL is the client, whose role zenoh's default map does not enable, and whose put
    /// therefore reaches the peer bare. Turned red by an open that drops the document's roles, a put
    /// that leaves its time to no one, a received put handed on bare, or a `z_timestamp_new` that
    /// reads the system time beside the clock.
    #[cfg(all(feature = "peer", feature = "timestamping"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_stamping_role_stamps_its_puts_and_its_new_timestamps_off_one_clock() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_owned_subscriber_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use std::sync::atomic::Ordering::SeqCst;

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let at_client: &'static Stamps = Box::leak(Box::default());
        let at_peer: &'static Stamps = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
                ("timestamping", "{ enabled: { peer: true } }".to_owned()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens and stamps");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let key = CString::new("wz/coop/stamped").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let put_on = |session: &z_owned_session_t| {
                let mut payload = payload_of(3);
                crate::put::z_put(
                    z_session_loan(session),
                    ke,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            };
            let heard =
                |stamps: &Stamps| stamps.stamped.load(SeqCst) + stamps.unstamped.load(SeqCst) > 0;
            let until_heard = |stamps: &Stamps, session: &z_owned_session_t| {
                let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
                while std::time::Instant::now() < stall {
                    assert_eq!(put_on(session), Z_OK);
                    if heard(stamps) {
                        return true;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                false
            };

            let mut client_sub = subscribe_stamps(&client, ke, at_client);
            assert!(
                until_heard(at_client, &peer),
                "the peer's put reached the client"
            );
            assert_eq!(
                at_client.unstamped.load(SeqCst),
                0,
                "every put of the peer is stamped"
            );
            let carried = at_client.last.lock().unwrap().expect("a stamped sample");
            let peer_zid = crate::zid::z_info_zid(z_session_loan(&peer)).id;
            assert_eq!(carried._id, peer_zid, "stamped with the peer's own id");

            let mut minted = crate::timestamp::z_timestamp_t::empty();
            assert_eq!(
                crate::timestamp::z_timestamp_new(&mut minted, z_session_loan(&peer)),
                Z_OK
            );
            assert_eq!(minted._id, peer_zid);
            assert!(
                minted._time > carried._time,
                "one clock: the put's {} before the new {}",
                carried._time,
                minted._time
            );

            // The client's role stamps nothing, so its put leaves bare, and the peer, whose role
            // stamps, stamps it as it receives it, as zenoh's node treats a Put it routes.
            let mut peer_sub = subscribe_stamps(&peer, ke, at_peer);
            assert!(
                until_heard(at_peer, &client),
                "the client's put reached the peer"
            );
            assert_eq!(
                at_peer.unstamped.load(SeqCst),
                0,
                "the peer stamps what it receives"
            );
            let received = at_peer.last.lock().unwrap().expect("a stamped sample");
            assert_eq!(
                received._id, peer_zid,
                "CONTROL: stamped with the receiver's id, the client's role stamping nothing"
            );

            for subscriber in [&mut client_sub, &mut peer_sub] {
                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
            }
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A publication cache of this engine through its door, `key`'s, of history `history`,
    /// declared on `session`: the code the door answered and the handle it wrote.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    unsafe fn publication_cache(
        session: &z_owned_session_t,
        key: &str,
        history: usize,
    ) -> (ZResult, crate::zenoh_ext::ze_owned_publication_cache_t) {
        use crate::abi::z_view_keyexpr_t;
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::zenoh_ext::{
            ze_declare_publication_cache, ze_publication_cache_options_default,
            ze_publication_cache_options_t,
        };
        let key = CString::new(key).unwrap();
        // SAFETY: the key, the options and the handle are locals; the session is the caller's.
        unsafe {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut options = std::mem::MaybeUninit::<ze_publication_cache_options_t>::uninit();
            ze_publication_cache_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            options.history = history;
            let mut cache: crate::zenoh_ext::ze_owned_publication_cache_t = std::mem::zeroed();
            let code = ze_declare_publication_cache(
                z_session_loan(session),
                &mut cache,
                z_view_keyexpr_loan(&view),
                &mut options,
            );
            (code, cache)
        }
    }

    /// A publication cache answers a query's `_time` range by the stamps of its samples, so on
    /// this engine, as upstream's (`zenoh-ext/src/publication_cache.rs` @
    /// `if conf.session.hlc().is_none() {`), a session whose clock stamps nothing is refused one,
    /// `Z_EGENERIC`, the handle left a gravestone; a build without `timestamping` has no session
    /// that stamps. The CONTROL, in a build with it, is a session told to stamp, whose cache is
    /// declared. Turned red by a cache declared over a session that stamps nothing, or the
    /// engine's clock read as stamping whatever the config says.
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_publication_cache_is_refused_a_session_that_stamps_nothing() {
        use crate::abi::z_moved_session_t;
        use crate::zenoh_ext::ze_internal_publication_cache_check;
        let session_of = |stamps: bool| {
            let mut entries = vec![("mode", "\"peer\"".to_owned())];
            if stamps {
                entries.push(("timestamping", "{ enabled: { peer: true } }".to_owned()));
            }
            // SAFETY: the session is a local handed back to the test.
            let (code, session) = unsafe { open_stating(&entries) };
            assert_eq!(code, Z_OK, "the peer opens");
            session
        };
        // SAFETY: every handle is a local of the test's, dropped by move.
        unsafe {
            let mut silent = session_of(false);
            let (code, cache) = publication_cache(&silent, "wz/coop/ext/refused", 1);
            assert_eq!(code, crate::result::Z_EGENERIC);
            assert!(!ze_internal_publication_cache_check(&cache), "a gravestone");
            z_session_drop((&mut silent as *mut z_owned_session_t).cast::<z_moved_session_t>());

            #[cfg(feature = "timestamping")]
            {
                use crate::zenoh_ext::{
                    ze_moved_publication_cache_t, ze_undeclare_publication_cache,
                };
                let mut stamping = session_of(true);
                let (code, mut cache) = publication_cache(&stamping, "wz/coop/ext/declared", 1);
                assert_eq!(code, Z_OK, "CONTROL: a session that stamps holds a cache");
                assert!(ze_internal_publication_cache_check(&cache));
                assert_eq!(
                    ze_undeclare_publication_cache(
                        (&mut cache as *mut crate::zenoh_ext::ze_owned_publication_cache_t)
                            .cast::<ze_moved_publication_cache_t>()
                    ),
                    Z_OK
                );
                z_session_drop(
                    (&mut stamping as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                );
            }
        }
    }

    /// Wait for `lengths` to hold `count` within a bound that only names a stall: whether it did.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "local-subscriber",
        feature = "timestamping",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    fn holds_within(lengths: &Lengths, count: usize) -> bool {
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < stall {
            if lengths.0.lock().unwrap().len() >= count {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    /// zenoh-ext's two families over this engine, end to end: a peer that stamps keeps what it
    /// publishes in a publication cache, and a client's querying subscriber is handed that history
    /// at its declaration, merged by timestamp (`crate::fetching`), then the peer's live puts,
    /// and the history again when `ze_querying_subscriber_get` asks for it, as upstream's
    /// (`zenoh-ext/src/querying_subscriber.rs` @ `pub struct QueryingSubscriberBuilder`). Each
    /// sample is told apart by its length. Turned red by a cache that keeps nothing of its own
    /// session's puts (a session-local subscriber the engine does not deliver to), a reply that
    /// loses its stamp or order, or a get the subscriber does not merge.
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        feature = "local-subscriber",
        feature = "timestamping",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_querying_subscriber_is_handed_a_peers_cached_history_then_its_puts() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_closure_sample_t, z_moved_session_t, z_owned_closure_sample_t,
            z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::zenoh_ext::{
            ze_declare_querying_subscriber, ze_moved_publication_cache_t,
            ze_moved_querying_subscriber_t, ze_owned_publication_cache_t,
            ze_owned_querying_subscriber_t, ze_querying_subscriber_get,
            ze_querying_subscriber_loan, ze_undeclare_publication_cache,
            ze_undeclare_querying_subscriber,
        };

        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let lengths: &'static Lengths = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
                ("timestamping", "{ enabled: { peer: true } }".to_owned()),
            ]);
            assert_eq!(code, Z_OK, "the peer listens and stamps");
            let (code, mut cache) = publication_cache(&peer, "wz/coop/ext/history", 3);
            assert_eq!(code, Z_OK, "the peer holds a cache");

            let key = CString::new("wz/coop/ext/history").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let put = |len: usize| {
                let mut payload = payload_of(len);
                crate::put::z_put(
                    z_session_loan(&peer),
                    ke,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            };
            for len in [1, 2, 3] {
                assert_eq!(put(len), Z_OK);
            }

            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            let mut closure = length_closure(lengths);
            let mut subscriber: ze_owned_querying_subscriber_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_querying_subscriber(
                    z_session_loan(&client),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            assert!(holds_within(lengths, 3), "the cached history: {lengths:?}");
            assert_eq!(
                lengths.0.lock().unwrap()[..3],
                [1, 2, 3],
                "the history in the order it was stamped"
            );

            // The subscriber's declaration reaches the peer after its door returns, so the live
            // put is sent until it is heard.
            let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !lengths.0.lock().unwrap().contains(&10) {
                assert!(
                    std::time::Instant::now() < stall,
                    "no live put: {lengths:?}"
                );
                assert_eq!(put(10), Z_OK);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }

            // The puts sent before the first was heard arrive first; the history the cache holds is
            // its last three puts, all of them handed back by a query that consolidates none (the
            // default, `Z_CONSOLIDATION_MODE_AUTO`, is upstream's latest per key).
            std::thread::sleep(std::time::Duration::from_millis(500));
            let before = lengths.0.lock().unwrap().len();
            let mut options = std::mem::MaybeUninit::<crate::get::z_get_options_t>::uninit();
            crate::get::z_get_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            options.consolidation = crate::get::z_query_consolidation_none();
            assert_eq!(
                ze_querying_subscriber_get(
                    ze_querying_subscriber_loan(&subscriber),
                    ke,
                    &mut options
                ),
                Z_OK
            );
            assert!(
                holds_within(lengths, before + 3),
                "the history asked again: {lengths:?}"
            );

            assert_eq!(
                ze_undeclare_querying_subscriber(
                    (&mut subscriber as *mut ze_owned_querying_subscriber_t)
                        .cast::<ze_moved_querying_subscriber_t>()
                ),
                Z_OK
            );
            assert_eq!(
                ze_undeclare_publication_cache(
                    (&mut cache as *mut ze_owned_publication_cache_t)
                        .cast::<ze_moved_publication_cache_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A build whose clock stamps nothing refuses a config that enables timestamping, by its key,
    /// as a setting the open cannot honour.
    #[cfg(not(feature = "timestamping"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_timestamping_refuses_a_config_that_enables_it() {
        // SAFETY: the session is a local of the test's, gravestoned by the refusal.
        unsafe {
            let (code, session) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", "[\"tcp/127.0.0.1:7447\"]".to_owned()),
                ("timestamping", "{ enabled: { client: true } }".to_owned()),
            ]);
            assert_eq!(code, Z_EINVAL);
            assert!(!crate::session::z_internal_session_check(&session));
        }
    }
    /// What a subscriber's closure was handed: how many samples, how many bytes the last carried,
    /// and whether the last was a buffer of shared memory (`z_bytes_as_loaned_shm`).
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[derive(Default)]
    struct HeardShm {
        heard: Heard,
        in_shm: std::sync::atomic::AtomicBool,
    }

    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    unsafe extern "C" fn hear_shm(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `HeardShm` of the test's; the sample is the door's,
        // live for this call.
        unsafe {
            let heard = &*(context as *const HeardShm);
            let mut loaned: *const crate::shm::z_loaned_shm_t = std::ptr::null();
            let in_shm = crate::shm::z_bytes_as_loaned_shm(
                crate::sample::z_sample_payload(sample),
                &mut loaned,
            ) == Z_OK;
            heard
                .in_shm
                .store(in_shm, std::sync::atomic::Ordering::SeqCst);
            hear(sample, (&heard.heard as *const Heard).cast_mut().cast());
        }
    }

    /// A chunk of shared memory put through an advanced publisher of a client of the engine reaches
    /// a peer that reads shared memory as the chunk, which the peer's subscriber is handed as shared
    /// memory; the peer is opened over the process's client storage, as the put test below opens
    /// it. The CONTROL is a put of plain bytes through the same publisher, handed as its bytes.
    /// Turned red by an advanced publisher that sends a chunk as its bytes on this engine
    /// (`CPlane::publish_shm` reaching no descriptor).
    #[cfg(all(
        feature = "peer",
        feature = "advanced",
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_chunk_put_through_an_advanced_publisher_reaches_a_peer_as_shared_memory() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_closure_sample_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_bytes_t, z_owned_closure_sample_t, z_view_keyexpr_t,
        };
        use crate::advanced::{
            ze_advanced_publisher_loan, ze_advanced_publisher_options_default,
            ze_advanced_publisher_options_t, ze_advanced_publisher_put,
            ze_declare_advanced_publisher, ze_moved_advanced_publisher_t,
            ze_owned_advanced_publisher_t, ze_undeclare_advanced_publisher,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::shm::*;
        use std::sync::atomic::Ordering::SeqCst;

        const CHUNK: usize = 32;
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static HeardShm = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let mut storage: z_owned_shm_client_storage_t = std::mem::zeroed();
            z_ref_shm_client_storage_global(&mut storage);
            let (code, mut peer) = open_stating_by(
                &[
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", endpoint.clone()),
                ],
                |session, config| {
                    z_open_with_custom_shm_clients(
                        session,
                        config,
                        z_shm_client_storage_loan(&storage),
                    )
                },
            );
            assert_eq!(code, Z_OK, "the peer listens over the storage it was given");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");

            let key = CString::new("wz/coop/advanced/shm").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear_shm),
                None,
                (heard as *const HeardShm).cast_mut().cast(),
            );
            let mut subscriber: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(&peer),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );

            let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_publisher(
                    z_session_loan(&client),
                    &mut publisher,
                    ke,
                    &mut options
                ),
                Z_OK
            );
            let loaned = ze_advanced_publisher_loan(&publisher);
            let put = |mut payload: z_owned_bytes_t| {
                ze_advanced_publisher_put(
                    loaned,
                    (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            };
            assert!(
                send_until_heard(&heard.heard, || put(payload_of(16))),
                "a put of bytes"
            );
            assert_eq!(heard.heard.bytes.load(SeqCst), 16);
            assert!(
                !heard.in_shm.load(SeqCst),
                "CONTROL: bytes are handed as bytes"
            );

            let mut provider = z_owned_shm_provider_t::null_value();
            assert_eq!(z_shm_provider_default_new(&mut provider, 4096), Z_OK);
            let chunk = || {
                let mut alloc: z_buf_layout_alloc_result_t = std::mem::zeroed();
                z_shm_provider_alloc(&mut alloc, z_shm_provider_loan(&provider), CHUNK);
                assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
                std::ptr::write_bytes(
                    z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
                    b'c',
                    CHUNK,
                );
                let mut payload = z_owned_bytes_t::null_value();
                assert_eq!(
                    z_bytes_from_shm_mut(
                        &mut payload,
                        &mut alloc.buf as *mut z_owned_shm_mut_t as *mut z_moved_shm_mut_t,
                    ),
                    Z_OK
                );
                payload
            };
            // A put of bytes sent before the subscriber was heard may still be on its way: the
            // chunk is the sample of its length, and nothing sent before it follows it on the link.
            let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while heard.heard.bytes.load(SeqCst) != CHUNK {
                assert!(std::time::Instant::now() < stall, "a put of a chunk");
                assert_eq!(put(chunk()), Z_OK);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(
                heard.in_shm.load(SeqCst),
                "the chunk is handed as shared memory"
            );

            assert_eq!(
                ze_undeclare_advanced_publisher(
                    (&mut publisher as *mut ze_owned_advanced_publisher_t)
                        .cast::<ze_moved_advanced_publisher_t>()
                ),
                Z_OK
            );
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_shm_provider_drop((&mut provider as *mut z_owned_shm_provider_t).cast());
            z_shm_client_storage_drop((&mut storage as *mut z_owned_shm_client_storage_t).cast());
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A put larger than the session's threshold goes from a client of the engine to a peer that
    /// reads shared memory as a buffer of the client's own provider, which the peer's subscriber
    /// is handed as shared memory; the peer is opened over the process's client storage given
    /// to it (`z_open_with_custom_shm_clients`), which it reads the buffer through. The CONTROL is
    /// a put under the threshold, handed as its bytes. Turned red by a put door that sends a large
    /// payload as its bytes on this engine (`crate::shm::promoted_put` reaching no provider), or
    /// a peer opened over a storage whose session reads none of it.
    #[cfg(all(
        feature = "peer",
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_large_put_goes_from_the_sessions_provider_to_a_peer_that_reads_shared_memory() {
        use crate::abi::{
            z_moved_bytes_t, z_moved_closure_sample_t, z_moved_session_t, z_moved_subscriber_t,
            z_owned_closure_sample_t, z_view_keyexpr_t,
        };
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
        use crate::shm::{
            z_obtain_shm_provider, z_owned_shared_shm_provider_t, z_owned_shm_client_storage_t,
            z_ref_shm_client_storage_global, z_shared_shm_provider_drop, z_shm_client_storage_drop,
            z_shm_client_storage_loan, Z_SHM_PROVIDER_STATE_READY,
        };
        use std::sync::atomic::Ordering::SeqCst;

        /// Past the default `transport_optimization/message_size_threshold` (3072).
        const LARGE: usize = 4096;
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let heard: &'static HeardShm = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let mut storage: z_owned_shm_client_storage_t = std::mem::zeroed();
            z_ref_shm_client_storage_global(&mut storage);
            let (code, mut peer) = open_stating_by(
                &[
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", endpoint.clone()),
                ],
                |session, config| {
                    crate::shm::z_open_with_custom_shm_clients(
                        session,
                        config,
                        z_shm_client_storage_loan(&storage),
                    )
                },
            );
            assert_eq!(code, Z_OK, "the peer listens over the storage it was given");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            // The provider is made on its first ask; a put that finds it being made goes as its
            // bytes, as upstream's does.
            let mut provider: z_owned_shared_shm_provider_t = std::mem::zeroed();
            let mut state = -1;
            assert_eq!(
                z_obtain_shm_provider(z_session_loan(&client), true, &mut provider, &mut state),
                Z_OK
            );
            assert_eq!(state, Z_SHM_PROVIDER_STATE_READY);

            let key = CString::new("wz/coop/shm").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear_shm),
                None,
                (heard as *const HeardShm).cast_mut().cast(),
            );
            let mut subscriber: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(&peer),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            let put = |len: usize| {
                let mut payload = payload_of(len);
                crate::put::z_put(
                    z_session_loan(&client),
                    ke,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            };
            assert!(send_until_heard(&heard.heard, || put(16)), "a small put");
            assert_eq!(heard.heard.bytes.load(SeqCst), 16);
            assert!(!heard.in_shm.load(SeqCst), "CONTROL: under the threshold");
            // A small put sent before the subscriber was heard may still be on its way: the large
            // one is the sample of its length, and nothing sent before it follows it on the link.
            let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while heard.heard.bytes.load(SeqCst) != LARGE {
                assert!(std::time::Instant::now() < stall, "a large put");
                assert_eq!(put(LARGE), Z_OK);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(heard.in_shm.load(SeqCst), "past the threshold");

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_shared_shm_provider_drop(
                (&mut provider as *mut z_owned_shared_shm_provider_t).cast(),
            );
            z_shm_client_storage_drop((&mut storage as *mut z_owned_shm_client_storage_t).cast());
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A file holding `text`, for a key that names its material by path; removed as it drops.
    fn file_of(text: &str) -> tempfile::NamedTempFile {
        use std::io::Write as _;
        let mut file = tempfile::NamedTempFile::new().expect("a temp file");
        file.write_all(text.as_bytes()).expect("the file written");
        file
    }

    /// `file`'s path as the JSON5 string a path key takes.
    fn path_value(file: &tempfile::NamedTempFile) -> String {
        format!("{:?}", file.path().to_str().expect("a UTF-8 path"))
    }

    /// The open of a peer that listens on `tls/127.0.0.1:port` and presents the certificate in
    /// `cert` with its key in `key`, and the code it answered.
    #[cfg(all(feature = "peer", feature = "transport_tls"))]
    unsafe fn tls_listener(
        port: u16,
        cert: &tempfile::NamedTempFile,
        key: &tempfile::NamedTempFile,
    ) -> (ZResult, z_owned_session_t) {
        // SAFETY: the caller's.
        unsafe {
            open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", format!("[\"tls/127.0.0.1:{port}\"]")),
                ("transport/link/tls/listen_certificate", path_value(cert)),
                ("transport/link/tls/listen_private_key", path_value(key)),
            ])
        }
    }

    /// The open of a client that dials `tls/localhost:port` and trusts the roots in `roots`,
    /// checking the name it dials against the listener's certificate as zenoh-c's dial does when
    /// `verify_name_on_connect` is left unstated.
    #[cfg(feature = "transport_tls")]
    unsafe fn tls_client(
        port: u16,
        roots: &tempfile::NamedTempFile,
    ) -> (ZResult, z_owned_session_t) {
        // SAFETY: the caller's.
        unsafe {
            open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", format!("[\"tls/localhost:{port}\"]")),
                ("transport/link/tls/root_ca_certificate", path_value(roots)),
            ])
        }
    }

    /// A client that trusts the peer's certificate dials it over `tls/` and its put reaches the
    /// peer's subscriber whole: the secure channel the config's material makes carries the
    /// session. Turned red by links built without `with_tls` (the `tls/` endpoint is a scheme
    /// the stack does not carry and neither open answers `Z_OK`), by a plan that does not read the
    /// material for this engine (`CARRIES.tls`), or by a channel that drops what it carries.
    #[cfg(all(feature = "peer", feature = "transport_tls"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_that_trusts_the_peers_certificate_reaches_it_over_tls() {
        use crate::abi::{z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t};
        use crate::abi::{z_owned_subscriber_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
        let (cert, key) = (file_of(&cert), file_of(&key));
        let port = wz_host_test_support::free_port();
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = tls_listener(port, &cert, &key);
            assert_eq!(code, Z_OK, "the peer listens on tls/");
            let (code, mut client) = tls_client(port, &cert);
            assert_eq!(code, Z_OK, "the client reaches the peer over tls/");

            let name = CString::new("wz/coop/tls").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, name.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(7);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer over tls/"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 7);

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// A client that trusts another certificate than the one the peer presents reaches nothing:
    /// the handshake refuses the chain, and the open answers zenoh-c's code for a session that
    /// could not be established. Beside it, the CONTROL: a client that trusts the peer's own
    /// certificate opens at the same port, so the refusal is the chain's and not the listener's
    /// absence. Turned red by a dial that does not verify the chain against the roots it was
    /// given, or that falls back to the public roots or to no channel.
    #[cfg(all(feature = "peer", feature = "transport_tls"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_that_trusts_another_certificate_does_not_open() {
        use crate::abi::z_moved_session_t;

        let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
        let (stranger, _) = wz_host_test_support::localhost_cert_key_pem();
        assert_ne!(cert, stranger, "the fixture makes a certificate of its own");
        let (cert, key, stranger) = (file_of(&cert), file_of(&key), file_of(&stranger));
        let port = wz_host_test_support::free_port();
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = tls_listener(port, &cert, &key);
            assert_eq!(code, Z_OK, "the peer listens on tls/");

            let (code, refused) = tls_client(port, &stranger);
            assert_eq!(
                code, Z_ENETWORK,
                "a dial that does not trust the chain opens nothing"
            );
            assert!(!crate::session::z_internal_session_check(&refused));

            let (code, mut trusting) = tls_client(port, &cert);
            assert_eq!(code, Z_OK, "CONTROL: a dial that trusts the chain opens");
            z_session_drop((&mut trusting as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// Material that is read but makes no channel, a listener's key file that holds no key, refuses
    /// the open before anything is bound, with the code zenoh-c answers every failed open with
    /// (`src/session.rs` @ `result::Z_ENETWORK`): its link makes the channel inside its open.
    /// Turned red by an open that drops the channel it could not make and listens without it, or
    /// that answers the refusal as a setting refused.
    #[cfg(all(feature = "peer", feature = "transport_tls"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn tls_material_that_makes_no_channel_refuses_the_open() {
        let (cert, _) = wz_host_test_support::localhost_cert_key_pem();
        let (cert, key) = (file_of(&cert), file_of("not a private key"));
        let listen = format!("[\"tls/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let (cert_path, key_path) = (path_value(&cert), path_value(&key));
        let refused = open_config(
            stating(&[
                ("mode", "\"peer\""),
                ("listen/endpoints", listen.as_str()),
                ("transport/link/tls/listen_certificate", cert_path.as_str()),
                ("transport/link/tls/listen_private_key", key_path.as_str()),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(refused, Some(NotOpened::Read(OpenRefusal::TlsMaterial))),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_ENETWORK));
    }

    /// Read at the link, as zenoh-c's open reads it, a dial whose roots file is not there is
    /// refused as it is made and nothing else: a client of it is refused as one that reached no
    /// node, as zenoh-c's client is when its only endpoint fails, and a peer of it opens, as
    /// zenoh-c's peer does; a client of the listener's own roots opens first (the CONTROL).
    /// Turned red by the roots file read at the open (`Build::CARRIES.tls_at_link` off, or the
    /// zenoh-c original's `tls-material-at-link` off), which refuses both as unreadable material.
    #[cfg(all(feature = "peer", feature = "transport_tls"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_dial_whose_roots_file_is_not_there_is_refused_alone() {
        use crate::abi::z_moved_session_t;

        let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
        let (cert, key) = (file_of(&cert), file_of(&key));
        let gone = tempfile::tempdir().expect("a temp dir");
        let no_roots = format!(
            "{:?}",
            gone.path()
                .join("no-such-roots.pem")
                .to_str()
                .expect("a UTF-8 path")
        );
        let port = wz_host_test_support::free_port();
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = tls_listener(port, &cert, &key);
            assert_eq!(code, Z_OK, "the peer listens on tls/");
            let (code, mut trusting) = tls_client(port, &cert);
            assert_eq!(
                code, Z_OK,
                "CONTROL: a client of the listener's roots opens"
            );
            z_session_drop((&mut trusting as *mut z_owned_session_t).cast::<z_moved_session_t>());

            let endpoint = format!("[\"tls/localhost:{port}\"]");
            let (code, refused) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint.clone()),
                ("transport/link/tls/root_ca_certificate", no_roots.clone()),
            ]);
            assert_eq!(code, Z_ENETWORK, "the client's one dial is refused");
            assert!(!crate::session::z_internal_session_check(&refused));

            let (code, mut unrooted) = open_stating(&[
                ("mode", "\"peer\"".to_owned()),
                ("scouting/multicast/enabled", "false".to_owned()),
                ("connect/endpoints", endpoint),
                ("transport/link/tls/root_ca_certificate", no_roots),
            ]);
            assert_eq!(code, Z_OK, "a peer whose roots file is not there opens");
            z_session_drop((&mut unrooted as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// Read at the link, a `tls/` listener whose key file is not there refuses the open before
    /// anything is bound, as a listener zenoh-c's link would not add, with zenoh-c's code for a
    /// port not opened; the same listener of the whole material opens (the CONTROL).
    /// Turned red by the key file read at the open, which refuses it as unreadable material
    /// (`OpenRefusal::TlsMaterial`) and not as a port.
    #[cfg(all(feature = "peer", feature = "transport_tls"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_tls_listener_whose_key_file_is_not_there_refuses_the_open_as_a_port() {
        use crate::abi::z_moved_session_t;

        let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
        let (cert, key) = (file_of(&cert), file_of(&key));
        let port = wz_host_test_support::free_port();
        // SAFETY: the handle is a local of the test's, dropped by move.
        unsafe {
            let (code, mut whole) = tls_listener(port, &cert, &key);
            assert_eq!(
                code, Z_OK,
                "CONTROL: the listener of the whole material opens"
            );
            z_session_drop((&mut whole as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
        let gone = tempfile::tempdir().expect("a temp dir");
        let no_key = format!(
            "{:?}",
            gone.path()
                .join("no-such-key.pem")
                .to_str()
                .expect("a UTF-8 path")
        );
        let listen = format!("[\"tls/127.0.0.1:{port}\"]");
        let cert_path = path_value(&cert);
        let refused = open_config(
            stating(&[
                ("mode", "\"peer\""),
                ("listen/endpoints", listen.as_str()),
                ("transport/link/tls/listen_certificate", cert_path.as_str()),
                ("transport/link/tls/listen_private_key", no_key.as_str()),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(refused, Some(NotOpened::SecureListener)),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_ENETWORK));
    }

    /// A build without `transport_tls` and `transport_quic` has no reader of the
    /// `transport/link/tls` keys: a peer told to listen on `tls/` with the certificate and key
    /// that open it in a build with the feature is refused by those keys, a setting the open cannot
    /// honour, and nothing is bound.
    /// Turned red by a build that reads the material without either feature, or one that opens with
    /// none of the links it was told to listen on.
    #[cfg(all(
        feature = "peer",
        not(any(feature = "transport_tls", feature = "transport_quic"))
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_tls_refuses_the_tls_material_by_its_keys() {
        let (cert, key) = wz_host_test_support::localhost_cert_key_pem();
        let (cert, key) = (file_of(&cert), file_of(&key));
        let listen = format!("[\"tls/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let (cert_path, key_path) = (path_value(&cert), path_value(&key));
        let refused = open_config(
            stating(&[
                ("mode", "\"peer\""),
                ("listen/endpoints", listen.as_str()),
                ("transport/link/tls/listen_certificate", cert_path.as_str()),
                ("transport/link/tls/listen_private_key", key_path.as_str()),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(refused, Some(NotOpened::Read(OpenRefusal::TlsNotInBuild))),
            "{refused:?}"
        );
        assert_eq!(refused.map(|refused| refused.code()), Some(Z_EINVAL));
    }

    /// The `quic/` links on the cooperative engine (`transport_quic`) and the link of QUIC
    /// datagrams alone, in a module of their own so a leg names them by its path and runs a test
    /// added here.
    #[cfg(feature = "transport_quic")]
    mod quic {
        use super::*;

        /// A certificate for the loopback address and its key, as files: what a `quic/` listener on
        /// `127.0.0.1` presents, and what a dial of that address trusts and checks its name against.
        #[cfg(feature = "transport_quic")]
        fn loopback_identity() -> (tempfile::NamedTempFile, tempfile::NamedTempFile) {
            let (cert, key) = wz_host_test_support::named_cert_key_pem(&["127.0.0.1"]);
            (file_of(&cert), file_of(&key))
        }

        /// The open of a peer that listens on `endpoint` and presents the certificate in `cert` with
        /// its key in `key`, and the code it answered.
        #[cfg(all(feature = "peer", feature = "transport_quic"))]
        unsafe fn quic_listener(
            endpoint: &str,
            cert: &tempfile::NamedTempFile,
            key: &tempfile::NamedTempFile,
        ) -> (ZResult, z_owned_session_t) {
            // SAFETY: the caller's.
            unsafe {
                open_stating(&[
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", format!("[{endpoint:?}]")),
                    ("transport/link/tls/listen_certificate", path_value(cert)),
                    ("transport/link/tls/listen_private_key", path_value(key)),
                ])
            }
        }

        /// The open of a client that dials `endpoint` and trusts the roots in `roots`, checking the
        /// address it dials against the listener's certificate as zenoh-c's dial does when
        /// `verify_name_on_connect` is left unstated.
        #[cfg(feature = "transport_quic")]
        unsafe fn quic_client(
            endpoint: &str,
            roots: &tempfile::NamedTempFile,
        ) -> (ZResult, z_owned_session_t) {
            // SAFETY: the caller's.
            unsafe {
                open_stating(&[
                    ("mode", "\"client\"".to_owned()),
                    ("connect/endpoints", format!("[{endpoint:?}]")),
                    ("transport/link/tls/root_ca_certificate", path_value(roots)),
                ])
            }
        }

        /// A peer that listens on `quic/127.0.0.1` with `metadata` after the port, and a client that
        /// trusts its certificate and dials it there: a put of the client's reaches the peer's
        /// subscriber whole, and one of the peer's the client's, each on a key of its own so neither
        /// session hears its own.
        #[cfg(all(feature = "peer", feature = "transport_quic"))]
        fn puts_cross_a_quic_link(metadata: &str) {
            use crate::abi::{z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t};
            use crate::abi::{z_owned_subscriber_t, z_view_keyexpr_t};
            use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

            let (cert, key) = loopback_identity();
            let endpoint = format!(
                "quic/127.0.0.1:{}{metadata}",
                wz_host_test_support::free_port()
            );
            // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
            unsafe {
                let (code, mut peer) = quic_listener(&endpoint, &cert, &key);
                assert_eq!(code, Z_OK, "the peer listens on {endpoint}");
                let (code, mut client) = quic_client(&endpoint, &cert);
                assert_eq!(code, Z_OK, "the client reaches the peer over {endpoint}");

                let crossings = [
                    (&client, &peer, "wz/coop/quic/to-peer", 7),
                    (&peer, &client, "wz/coop/quic/to-client", 11),
                ];
                for (from, to, name, len) in crossings {
                    let heard: &'static Heard = Box::leak(Box::default());
                    let name = CString::new(name).unwrap();
                    let mut view: z_view_keyexpr_t = std::mem::zeroed();
                    assert_eq!(z_view_keyexpr_from_str(&mut view, name.as_ptr()), Z_OK);
                    let ke = z_view_keyexpr_loan(&view);
                    let mut subscriber = subscribe(to, ke, heard);
                    assert!(
                        send_until_heard(heard, || {
                            let mut payload = payload_of(len);
                            crate::put::z_put(
                                z_session_loan(from),
                                ke,
                                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                                    .cast::<z_moved_bytes_t>(),
                                std::ptr::null_mut(),
                            )
                        }),
                        "the put on {name:?} crossed {endpoint}"
                    );
                    assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), len);
                    assert_eq!(
                        crate::sub::z_undeclare_subscriber(
                            (&mut subscriber as *mut z_owned_subscriber_t)
                                .cast::<z_moved_subscriber_t>()
                        ),
                        Z_OK
                    );
                }
                z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
                z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
        }

        /// A client that trusts the peer's certificate dials it over `quic/`, and a put crosses each
        /// way whole: the QUIC connections under the config's material carry the session. Turned red
        /// by links built without `with_quic` (the `quic/` endpoint is a scheme the stack does not
        /// carry and neither open answers `Z_OK`), by a plan that reads no material for this engine
        /// (`CARRIES.tls`), or by QUIC TLS made of other material than the config's.
        #[cfg(all(feature = "peer", feature = "transport_quic"))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_client_that_trusts_the_peers_certificate_reaches_it_over_quic() {
            puts_cross_a_quic_link("");
        }

        /// The same over the link of QUIC datagrams alone (`rel=0`): every frame of the session goes
        /// on a datagram of its own and a put crosses each way whole. Turned red by a build that reads
        /// `rel=0` as a link it does not carry (`wz-capi-coop`'s `quic-datagram` not forwarded), or
        /// by a datagram link that drops what it carries.
        #[cfg(all(feature = "peer", feature = "transport_quic_datagram"))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_client_reaches_its_peer_over_a_link_of_quic_datagrams() {
            puts_cross_a_quic_link("?rel=0");
        }

        /// Forty dials of a client over `quic/` to a peer on the loopback each open, and each sooner
        /// than the 25 ms after which quinn's delayed acknowledgement (its default `max_ack_delay`)
        /// brings the peer a datagram that wakes a read that missed its input: at most four of the
        /// forty take that long, a margin for a loaded host. Turned red by a read that reads only the
        /// links whose port a wait found ready (`PortsFound`): the peer's read then misses
        /// the client's open that its listener's drive took off their shared socket, and the dial waits
        /// for that acknowledgement, or fails at the open's deadline when the acknowledgement too is
        /// taken off the socket by the listener.
        #[cfg(all(feature = "peer", feature = "transport_quic"))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn quic_dials_on_the_loopback_open_without_waiting_for_a_late_datagram() {
            use crate::abi::z_moved_session_t;

            const DIALS: usize = 40;
            const LATE: std::time::Duration = std::time::Duration::from_millis(25);
            let (cert, key) = loopback_identity();
            let mut took = Vec::with_capacity(DIALS);
            for _ in 0..DIALS {
                let endpoint = format!("quic/127.0.0.1:{}", wz_host_test_support::free_port());
                // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
                unsafe {
                    let (code, mut peer) = quic_listener(&endpoint, &cert, &key);
                    assert_eq!(code, Z_OK, "the peer listens on {endpoint}");
                    let began = std::time::Instant::now();
                    let (code, mut client) = quic_client(&endpoint, &cert);
                    took.push(began.elapsed());
                    assert_eq!(code, Z_OK, "the client reaches the peer over {endpoint}");
                    z_session_drop(
                        (&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                    );
                    z_session_drop(
                        (&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                    );
                }
            }
            let late = took.iter().filter(|took| **took >= LATE).count();
            assert!(
                late <= 4,
                "{late} of {DIALS} dials took {LATE:?} or more: {took:?}"
            );
        }

        /// A client that trusts another certificate than the one the peer presents on `quic/` reaches
        /// nothing, and the open answers zenoh-c's code for a session that could not be established.
        /// The CONTROL: a client that trusts the peer's own certificate opens at the same endpoint.
        /// Turned red by a QUIC dial that does not verify the chain against the roots it was given.
        #[cfg(all(feature = "peer", feature = "transport_quic"))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_quic_client_that_trusts_another_certificate_does_not_open() {
            use crate::abi::z_moved_session_t;

            let (cert, key) = loopback_identity();
            let (stranger, _) = loopback_identity();
            let endpoint = format!("quic/127.0.0.1:{}", wz_host_test_support::free_port());
            // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
            unsafe {
                let (code, mut peer) = quic_listener(&endpoint, &cert, &key);
                assert_eq!(code, Z_OK, "the peer listens on quic/");

                let (code, refused) = quic_client(&endpoint, &stranger);
                assert_eq!(
                    code, Z_ENETWORK,
                    "a dial that does not trust the chain opens nothing"
                );
                assert!(!crate::session::z_internal_session_check(&refused));

                let (code, mut trusting) = quic_client(&endpoint, &cert);
                assert_eq!(code, Z_OK, "CONTROL: a dial that trusts the chain opens");
                z_session_drop(
                    (&mut trusting as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                );
                z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
        }

        /// Material that is read but makes no QUIC TLS, a listener's key file that holds no key,
        /// refuses the open before anything is bound, with the code zenoh-c answers every failed
        /// open with (`src/session.rs` @ `result::Z_ENETWORK`). Turned red by an open that composes
        /// the `quic/` links without the TLS it could not make, or that answers the refusal as a
        /// setting refused.
        #[cfg(all(feature = "peer", feature = "transport_quic"))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn quic_material_that_makes_no_tls_refuses_the_open() {
            let (cert, _) = loopback_identity();
            let key = file_of("not a private key");
            let listen = format!("[\"quic/127.0.0.1:{}\"]", wz_host_test_support::free_port());
            let (cert_path, key_path) = (path_value(&cert), path_value(&key));
            let refused = open_config(
                stating(&[
                    ("mode", "\"peer\""),
                    ("listen/endpoints", listen.as_str()),
                    ("transport/link/tls/listen_certificate", cert_path.as_str()),
                    ("transport/link/tls/listen_private_key", key_path.as_str()),
                ]),
                NO_SHM_CLIENTS,
            )
            .err();
            assert!(
                matches!(refused, Some(NotOpened::Read(OpenRefusal::TlsMaterial))),
                "{refused:?}"
            );
            assert_eq!(refused.map(|refused| refused.code()), Some(Z_ENETWORK));
        }

        /// A build with `quic/` links and without the link of QUIC datagrams alone
        /// (`transport_quic_datagram` off) refuses a listener on `quic/...?rel=0` by its endpoint, a
        /// text it reads as a link it does not carry, as upstream refuses `rel=0` without that
        /// feature. The CONTROL: the same material opens a listener on the streamed `quic/` link, so
        /// the refusal is the endpoint's and not the material's. Turned red by a reader that takes
        /// `rel=0` for the streamed link.
        #[cfg(all(
            feature = "peer",
            feature = "transport_quic",
            not(feature = "transport_quic_datagram")
        ))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_build_without_quic_datagrams_refuses_a_listener_of_them() {
            use wz_session_core::transport_refusal::{DialRefused, EndpointRefusal, Refusal};

            let (cert, key) = loopback_identity();
            let listen = format!(
                "[\"quic/127.0.0.1:{}?rel=0\"]",
                wz_host_test_support::free_port()
            );
            let (cert_path, key_path) = (path_value(&cert), path_value(&key));
            let refused = open_config(
                stating(&[
                    ("mode", "\"peer\""),
                    ("listen/endpoints", listen.as_str()),
                    ("transport/link/tls/listen_certificate", cert_path.as_str()),
                    ("transport/link/tls/listen_private_key", key_path.as_str()),
                ]),
                NO_SHM_CLIENTS,
            )
            .err();
            assert!(
                matches!(
                    refused,
                    Some(NotOpened::Engine(OpenError::Listen(EndpointRefusal {
                        why: Refusal::Locator(DialRefused::Unsupported),
                        ..
                    })))
                ),
                "{refused:?}"
            );

            let streamed = format!("quic/127.0.0.1:{}", wz_host_test_support::free_port());
            // SAFETY: the session is a local of the test's, dropped by move.
            unsafe {
                let (code, mut peer) = quic_listener(&streamed, &cert, &key);
                assert_eq!(
                    code, Z_OK,
                    "CONTROL: the streamed link opens on the same material"
                );
                z_session_drop(
                    (&mut peer as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
                );
            }
        }
    }

    /// A build without `quic/` links (`transport_quic` off) refuses a `quic/` endpoint at the
    /// open by its text, to listen on and to dial alike, as a scheme its links do not carry. The
    /// CONTROL is the build with them, which reaches a peer there
    /// (`a_client_that_trusts_the_peers_certificate_reaches_it_over_quic`). Turned red by a build
    /// that reads the scheme without the links, or one that opens with none of the links it was
    /// told to open.
    #[cfg(all(feature = "peer", not(feature = "transport_quic")))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_quic_refuses_a_quic_endpoint() {
        use wz_session_core::transport_refusal::{DialRefused, EndpointRefusal, Refusal};

        let endpoint = format!("[\"quic/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let listen = open_config(
            stating(&[
                ("mode", "\"peer\""),
                ("listen/endpoints", endpoint.as_str()),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(
                listen,
                Some(NotOpened::Engine(OpenError::Listen(EndpointRefusal {
                    why: Refusal::Locator(DialRefused::Unsupported),
                    ..
                })))
            ),
            "{listen:?}"
        );
        let dial = open_config(
            stating(&[
                ("mode", "\"client\""),
                ("connect/endpoints", endpoint.as_str()),
            ]),
            NO_SHM_CLIENTS,
        )
        .err();
        assert!(
            matches!(
                dial,
                Some(NotOpened::Engine(OpenError::Unreachable(EndpointRefusal {
                    why: Refusal::Locator(DialRefused::Unsupported),
                    ..
                })))
            ),
            "{dial:?}"
        );
    }

    /// The open of a node in `mode` that states `endpoints` under `role` (`listen` or
    /// `connect`), and the code it answered.
    #[cfg(all(
        feature = "peer",
        any(
            feature = "transport_ws",
            all(
                feature = "transport_unixpipe",
                any(target_os = "linux", target_os = "macos")
            ),
            all(
                feature = "transport_serial",
                any(target_os = "linux", target_os = "macos")
            )
        )
    ))]
    unsafe fn open_on(mode: &str, role: &str, endpoint: &str) -> (ZResult, z_owned_session_t) {
        // SAFETY: the caller's.
        unsafe {
            open_stating(&[
                ("mode", format!("{mode:?}")),
                (role, format!("[{endpoint:?}]")),
            ])
        }
    }

    /// A client that dials a peer's `ws/` listener reaches it, and its put arrives whole at the
    /// peer's subscriber: the WebSocket upgrade and its framing carry the session over the host's
    /// TCP. Turned red by links built without the WebSocket stack (the `ws/` endpoint is a scheme
    /// the stack does not carry and neither open answers `Z_OK`), or by framing that drops or
    /// alters what it carries.
    #[cfg(all(feature = "peer", feature = "transport_ws"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_client_reaches_a_peer_over_ws() {
        use crate::abi::{z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t};
        use crate::abi::{z_owned_subscriber_t, z_view_keyexpr_t};
        use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

        let endpoint = format!("ws/127.0.0.1:{}", wz_host_test_support::free_port());
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) = open_on("peer", "listen/endpoints", &endpoint);
            assert_eq!(code, Z_OK, "the peer listens on ws/");
            let (code, mut client) = open_on("client", "connect/endpoints", &endpoint);
            assert_eq!(code, Z_OK, "the client reaches the peer over ws/");

            let name = CString::new("wz/coop/ws").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, name.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut at_peer = subscribe(&peer, ke, heard);
            assert!(
                send_until_heard(heard, || {
                    let mut payload = payload_of(9);
                    crate::put::z_put(
                        z_session_loan(&client),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                }),
                "the client's put reached the peer over ws/"
            );
            assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 9);

            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut at_peer as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    /// The `serial/` links on the cooperative engine (`transport_serial`), in a module of their own
    /// so a leg names them by its path and runs a test added here.
    #[cfg(all(
        feature = "peer",
        feature = "transport_serial",
        any(target_os = "linux", target_os = "macos", windows)
    ))]
    mod serial {
        use super::*;

        /// A peer listening on the slave end of a pseudo-terminal opens, its `serial/` link holding the
        /// line, and one listening on a path that is no terminal is refused, on each POSIX host whose
        /// ttys the links open. Turned red by links built without the host's serial lines (the
        /// endpoint is a scheme the stack does not carry and the listen fails), or by a line opened on
        /// what is no tty.
        #[cfg(all(
            feature = "peer",
            feature = "transport_serial",
            any(target_os = "linux", target_os = "macos")
        ))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_serial_listener_opens_on_a_tty_and_refuses_what_is_none() {
            use crate::abi::z_moved_session_t;

            // SAFETY: value arguments and a buffer of its length, each call answering for itself.
            let (master, slave) = unsafe {
                let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
                assert!(master >= 0, "a pseudo-terminal");
                assert_eq!(libc::grantpt(master), 0);
                assert_eq!(libc::unlockpt(master), 0);
                (master, slave_name(master))
            };
            // SAFETY: each session is a local of the test's, dropped by move.
            unsafe {
                let (code, mut peer) = open_on(
                    "peer",
                    "listen/endpoints",
                    &format!("serial/{slave}#baudrate=115200"),
                );
                assert_eq!(code, Z_OK, "the peer listens on the tty");
                z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
                let (code, _refused) = open_on(
                    "peer",
                    "listen/endpoints",
                    "serial//dev/null#baudrate=115200",
                );
                assert_ne!(code, Z_OK, "a path that is no terminal opens no line");
                libc::close(master);
            }
        }

        /// The path of the slave end of the pseudo-terminal whose master is `master`.
        ///
        /// # Safety
        /// `master` is the master of a pseudo-terminal that was granted and unlocked.
        #[cfg(all(feature = "peer", feature = "transport_serial", target_os = "linux"))]
        unsafe fn slave_name(master: libc::c_int) -> String {
            let mut name = [0 as libc::c_char; 128];
            // SAFETY: a buffer of its length, which `ptsname_r` writes a NUL-terminated path into.
            let path = unsafe {
                assert_eq!(libc::ptsname_r(master, name.as_mut_ptr(), name.len()), 0);
                std::ffi::CStr::from_ptr(name.as_ptr())
            };
            path.to_str().expect("a UTF-8 path").to_owned()
        }

        /// [`slave_name`] on macOS, whose C library has no `ptsname_r` in the `libc` crate: the path
        /// `ptsname` answers in its own buffer, copied before any other call of the thread.
        ///
        /// # Safety
        /// `master` is the master of a pseudo-terminal that was granted and unlocked.
        #[cfg(all(feature = "peer", feature = "transport_serial", target_os = "macos"))]
        unsafe fn slave_name(master: libc::c_int) -> String {
            // SAFETY: the caller's; `ptsname` answers a NUL-terminated path, read before it is reused.
            let path = unsafe {
                let name = libc::ptsname(master);
                assert!(!name.is_null(), "the slave's path");
                std::ffi::CStr::from_ptr(name)
            };
            path.to_str().expect("a UTF-8 path").to_owned()
        }

        /// A `serial/` listener on a COM port the host does not have is refused as a line that did not
        /// open (`LinkOpenError::Refused`, a port that may be plugged in later), not as a scheme the
        /// build's links do not carry: the build reaches the host's COM ports. The CONTROL of the
        /// scheme's refusal is the build without serial links
        /// (`a_build_without_serial_refuses_a_serial_endpoint`). Turned red by links built without the
        /// host's serial lines on Windows, under which the scheme itself is refused.
        #[cfg(all(feature = "peer", feature = "transport_serial", windows))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_serial_listener_on_a_port_the_host_has_not_is_refused_as_a_line() {
            use wz_session_core::transport_refusal::{EndpointRefusal, LinkOpenError, Refusal};

            let refused = open_config(
                stating(&[
                    ("mode", "\"peer\""),
                    ("listen/endpoints", "[\"serial/COM250#baudrate=115200\"]"),
                ]),
                NO_SHM_CLIENTS,
            )
            .err();
            assert!(
                matches!(
                    &refused,
                    Some(NotOpened::Engine(OpenError::Listen(EndpointRefusal {
                        why: Refusal::Link(LinkOpenError::Refused),
                        ..
                    })))
                ),
                "{refused:?}"
            );
        }
    }

    /// The `unixpipe/` links on the cooperative engine (`transport_unixpipe`), in a module of their
    /// own so a leg names them by its path and runs a test added here.
    #[cfg(all(
        feature = "transport_unixpipe",
        any(target_os = "linux", all(target_os = "macos", feature = "peer"))
    ))]
    mod unixpipe {
        use super::*;

        /// A base path for a `unixpipe/` listener no other test of this process uses.
        #[cfg(all(
            feature = "peer",
            feature = "transport_unixpipe",
            any(target_os = "linux", target_os = "macos")
        ))]
        fn pipe_base() -> String {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            format!("/tmp/wzcp{}-{n}", std::process::id())
        }

        /// A client that dials a peer's `unixpipe/` listener reaches it over a pair of named FIFOs of
        /// its own, and its put arrives whole at the peer's subscriber. Turned red by links built
        /// without the host's FIFOs (the endpoint is a scheme the stack does not carry and the listen
        /// fails), or by FIFOs that drop or alter what they carry.
        #[cfg(all(
            feature = "peer",
            feature = "transport_unixpipe",
            any(target_os = "linux", target_os = "macos")
        ))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_client_reaches_a_peer_over_unixpipe() {
            use crate::abi::{z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t};
            use crate::abi::{z_owned_subscriber_t, z_view_keyexpr_t};
            use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

            let endpoint = format!("unixpipe/{}", pipe_base());
            let heard: &'static Heard = Box::leak(Box::default());
            // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
            unsafe {
                let (code, mut peer) = open_on("peer", "listen/endpoints", &endpoint);
                assert_eq!(code, Z_OK, "the peer listens on unixpipe/");
                let (code, mut client) = open_on("client", "connect/endpoints", &endpoint);
                assert_eq!(code, Z_OK, "the client reaches the peer over unixpipe/");

                let name = CString::new("wz/coop/pipe").unwrap();
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(z_view_keyexpr_from_str(&mut view, name.as_ptr()), Z_OK);
                let ke = z_view_keyexpr_loan(&view);
                let mut at_peer = subscribe(&peer, ke, heard);
                assert!(
                    send_until_heard(heard, || {
                        let mut payload = payload_of(11);
                        crate::put::z_put(
                            z_session_loan(&client),
                            ke,
                            (&mut payload as *mut crate::abi::z_owned_bytes_t)
                                .cast::<z_moved_bytes_t>(),
                            std::ptr::null_mut(),
                        )
                    }),
                    "the client's put reached the peer over unixpipe/"
                );
                assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 11);

                assert_eq!(
                    crate::sub::z_undeclare_subscriber(
                        (&mut at_peer as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                    ),
                    Z_OK
                );
                z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
                z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
            }
        }

        /// The umask of this process, which every `mkfifo` clears from the mode it is asked for.
        #[cfg(all(feature = "transport_unixpipe", target_os = "linux"))]
        fn process_umask() -> u32 {
            let status =
                std::fs::read_to_string("/proc/self/status").expect("the process's status");
            status
                .lines()
                .find_map(|line| line.strip_prefix("Umask:"))
                .map(|mask| u32::from_str_radix(mask.trim(), 8).expect("an octal umask"))
                .expect("the kernel states the umask")
        }

        /// A listener's request FIFO is its owner's alone unless the locator states a mode, and a
        /// stated `file_mask=511` (upstream's `0o777`) is the mode it is made with, both less the
        /// process's umask as every `mkfifo` is. Turned red by a default wider than the owner's, or a
        /// stated mode that does not reach `mkfifo`.
        #[cfg(all(feature = "peer", feature = "transport_unixpipe", target_os = "linux"))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_unixpipe_listeners_fifo_is_owner_only_unless_its_locator_states_a_mode() {
            use crate::abi::z_moved_session_t;
            use std::os::unix::fs::PermissionsExt;

            let umask = process_umask();
            for (suffix, mode) in [("", 0o600), ("#file_mask=511", 0o777)] {
                let base = pipe_base();
                // SAFETY: the session is a local of the test's, dropped by move.
                unsafe {
                    let (code, mut peer) = open_on(
                        "peer",
                        "listen/endpoints",
                        &format!("unixpipe/{base}{suffix}"),
                    );
                    assert_eq!(code, Z_OK, "the peer listens on unixpipe/{base}{suffix}");
                    let made = std::fs::metadata(format!("{base}_uplink"))
                        .expect("the request FIFO is there")
                        .permissions()
                        .mode()
                        & 0o777;
                    assert_eq!(made, mode & !umask, "the request FIFO of {suffix:?}");
                    z_session_drop(
                        (&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                    );
                }
            }
        }

        /// A listener's request FIFO takes the mode the document states for every `unixpipe/` link
        /// (`transport/link/unixpipe/file_access_mask`) where its locator states none, and the
        /// locator's own over it; owner only where neither states one (the CONTROL). Each is less the
        /// process's umask. Turned red by links made without the plan's mode (`open_planned`'s
        /// `with_file_mask`), or by the document's mode laid over the locator's.
        #[cfg(all(feature = "transport_unixpipe", target_os = "linux"))]
        #[test]
        #[cfg_attr(
            miri,
            ignore = "the test opens a session on the host's network, a free port and its \
                      sockets, which the interpreter does not have"
        )]
        fn a_unixpipe_listeners_fifo_takes_the_documents_mode() {
            use crate::abi::z_moved_session_t;
            use std::os::unix::fs::PermissionsExt;

            let umask = process_umask();
            let cases = [
                (None, "", 0o600),
                (Some("416"), "", 0o640),
                (Some("416"), "#file_mask=511", 0o777),
            ];
            for (stated, suffix, mode) in cases {
                let base = pipe_base();
                let mut entries = vec![
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", format!("[\"unixpipe/{base}{suffix}\"]")),
                ];
                if let Some(mask) = stated {
                    entries.push(("transport/link/unixpipe/file_access_mask", mask.to_owned()));
                }
                // SAFETY: the session is a local of the test's, dropped by move.
                unsafe {
                    let (code, mut peer) = open_stating(&entries);
                    assert_eq!(
                        code, Z_OK,
                        "the peer listens under {stated:?} and {suffix:?}"
                    );
                    let made = std::fs::metadata(format!("{base}_uplink"))
                        .expect("the request FIFO is there")
                        .permissions()
                        .mode()
                        & 0o777;
                    assert_eq!(
                        made,
                        mode & !umask,
                        "the document's {stated:?} and {suffix:?}"
                    );
                    z_session_drop(
                        (&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>(),
                    );
                }
            }
        }
    }

    /// A plain `tcp/` client at a `ws/` listener's port opens nothing: the listener waits for a
    /// WebSocket upgrade, which a session's first message is not. Beside it, the CONTROL: a `ws/`
    /// client at the same port opens, so the refusal is the upgrade's and not the listener's
    /// absence. Turned red by a listener that reads a session over the bare stream.
    #[cfg(all(feature = "peer", feature = "transport_ws"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_plain_tcp_client_does_not_open_with_a_ws_listener() {
        use crate::abi::z_moved_session_t;

        let port = wz_host_test_support::free_port();
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            let (code, mut peer) =
                open_on("peer", "listen/endpoints", &format!("ws/127.0.0.1:{port}"));
            assert_eq!(code, Z_OK, "the peer listens on ws/");

            let (code, refused) = open_on(
                "client",
                "connect/endpoints",
                &format!("tcp/127.0.0.1:{port}"),
            );
            assert_ne!(code, Z_OK, "a plain tcp/ client opened with a ws/ listener");
            assert!(!crate::session::z_internal_session_check(&refused));

            let (code, mut upgraded) = open_on(
                "client",
                "connect/endpoints",
                &format!("ws/127.0.0.1:{port}"),
            );
            assert_eq!(code, Z_OK, "CONTROL: a ws/ client opens at the same port");
            z_session_drop((&mut upgraded as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }
}

/// The place the links of the build hold their sockets in.
#[cfg(test)]
mod place_tests {
    use super::*;

    /// Every socket the build's links hold has a rank in [`Place`], each read off the stack or the
    /// family that holds it: no link of the build is refused at its open as one the build cannot
    /// open. Turned red by a family composed beside the host's links whose socket the place leaves
    /// out.
    #[test]
    fn every_socket_the_builds_links_hold_has_a_rank_in_its_place() {
        use wz_capi_coop::held_sockets as held;
        use wz_capi_coop::held_sockets::{Held, HeldSockets};
        let host = SecuredLinks::held();
        let beside: &[Held] = &[
            #[cfg(feature = "transport_serial")]
            Held::of::<wz_capi_coop::host_serial::SerialStream>("a serial/ line", held::Flow::Line),
            #[cfg(all(feature = "transport_unixpipe", unix))]
            Held::of::<wz_capi_coop::host_unixpipe::PipeStream>(
                "a unixpipe/ FIFO pair",
                held::Flow::Stream,
            ),
            #[cfg(any(
                all(feature = "transport_unixsock-stream", not(windows)),
                all(feature = "transport_vsock", target_os = "linux")
            ))]
            Held::of::<host::SockStream>("a socket of another family", held::Flow::Stream),
            #[cfg(feature = "transport_quic")]
            Held::of::<host::QuicStream>("a quic/ connection", held::Flow::Stream),
        ];
        #[cfg(feature = "app-transport")]
        let app = held::app();
        #[cfg(not(feature = "app-transport"))]
        let app: [Held; 0] = [];
        let every = [host.as_ref(), beside, &app].concat();
        let unranked: std::vec::Vec<_> = held::unranked::<Place>(&every).collect();
        assert!(
            unranked.is_empty(),
            "sockets the place gives no rank: {unranked:?}"
        );
    }
}
