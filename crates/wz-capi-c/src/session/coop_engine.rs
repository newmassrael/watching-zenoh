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

use wz_capi_coop::arena::{AnyMemory, ArenaRefused, HostPages};
use wz_capi_coop::open_plan::{CoopBuild, CoopChoices, PlanNotOpened, PlannedOpen};
#[cfg(feature = "session-step")]
use wz_capi_coop::StepReport;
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
        wz_capi_coop::quic::QuicHost<
            wz_runtime_posix::host::UdpSocket,
            wz_capi_coop::quic::HostQuic,
        >,
        wz_capi_coop::LinkCount,
    >;

    /// The connection a `quic/` link of [`WithQuic`] holds, in the place of the links it wraps.
    #[cfg(feature = "transport_quic")]
    pub(super) type QuicStream =
        wz_capi_coop::quic::QuicConnection<wz_runtime_posix::host::UdpSocket>;

    /// `links`, and `quic/` links over the host's UDP sockets beside them, dialled and listened
    /// on under `tls`.
    #[cfg(feature = "transport_quic")]
    pub(super) fn with_quic<S>(links: S, tls: wz_capi_coop::quic::HostQuic) -> WithQuic<S> {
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

/// The program's transport as a session's links (`wz_capi_c_config_set_transport`), counted as the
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
/// (`wz_capi_c_config_set_time_base`), which moves only when the program's time does.
type SessionClock = wz_capi_coop::session_time::SessionClock<host::Clock>;

/// A count of the session's engine: what an entity declared on the session holds, so the engine
/// and the arena it lies in stand while the entity does.
pub(crate) type EngineHold = wz_capi_coop::EngineHold<Engine>;

/// `code`, what the engine's refusal of a door reads as, or `Z_EGENERIC` where the engine refused
/// the door as closed because its thread is inside a call of the session's own transport
/// ([`wz_capi_coop::Shut`]): that session is not closed, and zenoh-c names no call of that kind.
#[cfg(any(feature = "liveliness", feature = "query"))]
#[inline(always)]
pub(crate) fn shut_or(engine: &Engine, code: ZResult) -> ZResult {
    if engine.is_in_program_call() && code == crate::result::Z_ESESSION_CLOSED {
        crate::result::Z_EGENERIC
    } else {
        code
    }
}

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
    /// The drive thread of a session the application drives (`wz_capi_c_config_set_drive`), `None`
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
        feature = "transfer-endpoint"
    ))]
    policy: wz_session_core::policy::SessionPolicy,
    /// What the session answers a put or a delete its link failed (`send-without-link`), as its open
    /// resolved it: every build's doors read it, those that keep no `policy` too.
    unsent: wz_session_core::policy::SendWithoutLink,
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
    pub(crate) fn step(&self, timeout_ms: u32) -> Result<StepReport, ZResult> {
        let step = |by| self.drive.engine_ref().step_reported_by(timeout_ms, by);
        #[cfg(feature = "config-drive")]
        let stepped = match self.drive_thread.as_ref() {
            Some(drive_thread) => {
                if let Some(code) = drive_thread.refuses_step() {
                    return Err(code);
                }
                drive_thread.step(|| step(drive_thread.thread_word()))
            }
            None => step(None),
        };
        #[cfg(not(feature = "config-drive"))]
        let stepped = step(None);
        stepped.map_err(|refused| {
            // The step a session with no drive thread is refused inside its transport's call,
            // which `DriveThread::refuses_step` answers for one with a drive thread.
            if self.engine_ref().is_in_program_call() {
                crate::result::WZ_CAPI_C_E_STEP_REENTERED
            } else {
                crate::session_step::result_of(Err(refused))
            }
        })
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

    /// What the session answers a put or a delete its link failed: what a door's code for one is read
    /// by (`crate::result::publish_refusal`).
    pub(crate) fn unsent(&self) -> wz_session_core::policy::SendWithoutLink {
        self.unsent
    }

    /// The policies the session runs under, as its open resolved them: what a door admits a
    /// statement a policy governs by.
    #[cfg(any(
        feature = "switch-doors",
        feature = "rx-callback-offload",
        feature = "transfer-endpoint"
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
        all(test, feature = "peer", feature = "listen-in-background"),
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

    /// The most bytes of one message the session sends: none is refused for its size, as
    /// upstream's sender refuses none.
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

    fn links(
        survey: wz_session_core::placed::ValueWritten<'_, Self>,
        clock: &SessionClock,
        _place: &mut core::mem::MaybeUninit<()>,
    ) {
        let survey = wz_session_core::placed::ValueWritten::into_value(survey);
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

/// [`open`] of the config `cfg` the door took, the session reading shared memory through `storage`
/// and advertising its protocols, which `z_open_with_custom_shm_clients` is.
///
/// # Safety
/// `this_` must be valid and writable.
#[cfg(all(
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) unsafe fn open_with_shm_clients(
    this_: *mut z_owned_session_t,
    cfg: Box<ConfigState>,
    storage: std::sync::Arc<wz_shm_host::shm_reader::ShmClientStorage>,
) -> ZResult {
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
    /// zenoh-c's listener is not added for, or material the heap has no room for. The ABI answers a code alone, so the words upstream
    /// says it in (`wz_capi_coop::secure_material::MaterialRefused`) are not kept.
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    SecureListener,
    /// The session's read task did not start.
    ReadTask,
    /// The session's scouting could not take the thread it connects on, as zenoh's open fails on a
    /// scouting socket it cannot bind.
    #[cfg(feature = "peer-scouting")]
    Scouting,
    /// The connect phase did not end in the document's `connect/timeout_ms`.
    #[cfg(feature = "peer")]
    ConnectTimedOut,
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
                | PlanNotOpened::EndpointKey(_)
                | PlanNotOpened::EndpointKeyUnread,
            ) => Z_EINVAL,
            Self::Engine(
                OpenError::NoEndpoint
                | OpenError::Listen(_)
                | OpenError::Group(_)
                | OpenError::Unreachable(_)
                | OpenError::PartialConnectivity(_)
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
            #[cfg(feature = "peer")]
            Self::ConnectTimedOut => Z_ENETWORK,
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
            // The completion port, the timer or the descriptor of the session's waits, which the host
            // did not make.
            #[cfg(any(unix, windows))]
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
/// its queryables (`AdminSpace::queryables`), answering each query with what the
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
    limits: &wz_session_core::limits::RuntimeLimits,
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
        limits,
    );
    let config = Arc::new(Mutex::new(AdminConfig::new(&space, statement)));
    let queryables = space.queryables();
    let writes_key = config.lock().subscription_key().to_owned();
    let session = <EngineHold as EngineHolder>::downgrade(engine);
    let answered = Arc::clone(&config);
    let answer = move |query: &QueryRef<'_>, row: QueryRow, _queryable: wz_capi_port::QblId| {
        // A session that is gone answers nothing.
        if let Some(engine) = <EngineHold as EngineHolder>::upgrade(&session) {
            // Taken apart from the configuration, so a write that arrives while the answer is
            // sent waits for no reply.
            let stated = answered.lock().statement();
            let _ = space.answer_stated(&*engine, query, row, AdminStated::of(&stated));
        }
    };
    let answers = std::iter::repeat_n(answer, queryables.len());
    for ((key, complete), answer) in queryables.into_iter().zip(answers) {
        let sink = QueryableSink::shared(answer);
        engine
            .declare_entity_on_wire(
                &key,
                WireKey::literal(),
                None,
                ListenerAsk::queryable(Locality::Any, complete, false, sink),
            )
            .map_err(|_| NotOpened::AdminSpace)?;
    }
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
    open_planned(plan, keeps, shm_clients)
}

/// How long a read that would sleep looks for input awake first, for the sessions of the process:
/// the microseconds the variable's text `text` states, zero for a read that sleeps at once, or
/// [`READ_SPIN_US`] where it is unset or states no count, which the log names: no call of the
/// program's hands it, so none can refuse it.
#[cfg(feature = "concurrent-reads")]
fn read_spin(text: Option<&[u8]>) -> core::time::Duration {
    let us = text.map_or(READ_SPIN_US, |text| {
        let stated = core::str::from_utf8(text).ok();
        stated
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or_else(|| {
                let shown = text.escape_ascii();
                wz_session_core::diag_warn!(
                    "WZ_CAPI_RX_BUSY_POLL_US states no number, {READ_SPIN_US} is kept: {shown}"
                );
                READ_SPIN_US
            })
    });
    core::time::Duration::from_micros(us)
}

/// The budget of [`read_spin`] where the process states none. On a pinned loopback round trip of
/// 8 bytes, 30, 50 and 100 us read the same median and 99th percentile and 10 us a longer median,
/// so the middle of the plateau is taken; it is spent whole only by a look that finds nothing,
/// after which the next waits look no more (`wz_capi_coop::set_read_spin`).
#[cfg(feature = "concurrent-reads")]
const READ_SPIN_US: u64 = 50;

/// What a session finds over the host's sockets for its life, the engine's own
/// (`wz_capi_coop::scout::scouted`): the faces to the nodes its scouting finds where it
/// autoconnects, and the start window its open is held for, on this host's sockets and the
/// session's own clock.
#[cfg(feature = "peer-scouting")]
mod scouted {
    pub(super) use wz_capi_coop::scout::autoconnect::Connecting;
    use wz_capi_coop::scout::scouted::NotStarted;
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
        .map_err(|refused| match refused {
            NotStarted::Thread(_) => NotOpened::Scouting,
            NotStarted::ConnectTimedOut => NotOpened::ConnectTimedOut,
        })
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
    /// Whether a dial may be made of the material read at the link; `None` where it was read whole
    /// at the open.
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    dials_at_link: Option<bool>,
    /// The `tls/` and the `quic/` links' material: the session's, and each endpoint's own laid over
    /// it.
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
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
    /// The word of the session's drive thread, on which alone the program's transport is called for
    /// its links (`SessionTransport::driven_on`); 0 for a session the library drives.
    #[cfg(all(feature = "config-drive", feature = "app-transport"))]
    drive: usize,
}

// SAFETY: the clock goes to the host's links and their secure channel made here alone, and the
// program's transport's links count their waits on a copy of it (`TimeBaseClock::link_clock`).
unsafe impl wz_capi_coop::session_time::MakeLinks<SessionClock> for HostMade<'_> {
    // A refusal may fall among the links, at their secure channel or the program's transport's
    // clock, so they are made whole with their parts.
    type Parts = Links;
    type Links = Links;
    type Refused = NotOpened;

    fn links(
        links: wz_session_core::placed::ValueWritten<'_, Links>,
        _clock: &SessionClock,
        place: &mut core::mem::MaybeUninit<Links>,
    ) {
        // SAFETY: the engine's place of its links, apart from where the open kept these.
        unsafe { links.move_to(place.as_mut_ptr()) };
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
            dials_at_link,
            #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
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
            #[cfg(all(feature = "config-drive", feature = "app-transport"))]
            drive,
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
            match dials_at_link {
                Some(dials) => wz_capi_coop::tls::HostTls::from_session_at_link(
                    host::tcp_dial(policy, link_socket_buffers.tls()),
                    &session_tls,
                    accept_ms,
                    clock,
                    dials,
                )
                .map_err(|refused| refused.refused),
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
            match dials_at_link {
                Some(dials) => {
                    wz_capi_coop::quic::HostQuic::from_session_at_link(&session_tls, dials)
                        .map_err(|refused| refused.refused)
                }
                None => wz_capi_coop::quic::HostQuic::from_session(&session_tls),
            }
            .map_err(|_| NotOpened::Read(OpenRefusal::TlsMaterial))?,
        )
        .waited_by_owner();
        // The program's transport in place of the host's links where the config hands one: its opens
        // wait on the session's clock, its time base's for a session on one.
        #[cfg(feature = "app-transport")]
        let links: Links = match transport {
            Some(transport) => {
                let transport =
                    wz_session_core::app_transport::SessionTransport::new(transport, app_limits);
                #[cfg(feature = "config-drive")]
                let transport = transport.driven_on(drive);
                let app = wz_capi_coop::app_link::AppLinks::new(transport)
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
/// shared memory through `shm_clients`.
fn open_planned(
    plan: OpenPlan,
    keeps: ConfigKeeps,
    shm_clients: ShmClients,
) -> Result<SessionHandle, NotOpened> {
    // The rows of its endpoints are the engine's from here.
    let plan = wz_capi_coop::open_plan::tried_once_first(plan);
    // The certificate material the plan read, which makes the `tls/` links' channel once the
    // session's clock is made, and the `quic/` links' TLS; the engine's factory has no use for it.
    // Under the `tls-material-at-link` policy the files the open could not read are kept unread,
    // for the link made of each to fail as zenoh-c's does where it reads the file.
    // So is the material each `tls/` or `quic/` endpoint's own keys state, laid over the session's.
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let (plan, tls, unread, own_tls, at_link) = {
        let mut plan = plan;
        let tls = core::mem::take(&mut plan.tls);
        let unread = core::mem::take(&mut plan.tls_unread);
        let own_tls = core::mem::take(&mut plan.endpoint_tls);
        let at_link = plan.session_policy.tls_material_at_link();
        (plan, tls, unread, own_tls, at_link)
    };
    // The links of a session the application drives are opened as the opening thread's, its drive
    // thread, over whichever transport the program hands it: the transport may carry the links of
    // other sessions, each called for where its own session is driven.
    #[cfg(feature = "config-drive")]
    let app_driven = keeps.app_driven();
    #[cfg(all(feature = "config-drive", feature = "app-transport"))]
    let drive_thread = if app_driven {
        Some(
            crate::drive_mode::DriveThread::bind(keeps.transport.as_ref())
                .map_err(NotOpened::Refused)?,
        )
    } else {
        None
    };
    #[cfg(all(feature = "config-drive", not(feature = "app-transport")))]
    let drive_thread = if app_driven {
        Some(crate::drive_mode::DriveThread::bind().map_err(NotOpened::Refused)?)
    } else {
        None
    };
    // A session's keep-alives go beside its read, as zenoh-c's do. Nothing beside the application's
    // steps sends those of a session it drives.
    #[cfg(feature = "config-drive")]
    let lease = (!app_driven).then_some(LeaseBesideRead);
    #[cfg(not(feature = "config-drive"))]
    let lease = Some(LeaseBesideRead);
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
        liveliness_to_self: Some(wz_capi_coop::LivelinessToSelf::EachKey),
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
    let (tls, dials_at_link) = if at_link {
        let read = wz_capi_coop::secure_material::material_of(
            &tls,
            &unread,
            &plan.listen,
            &own_tls,
            CARRIED_SECURE,
        )
        .map_err(|_| NotOpened::SecureListener)?;
        (read.tls, Some(read.dials))
    } else {
        (tls, None)
    };
    // Each `tls/` or `quic/` endpoint that stated material of its own, by the text and the row the
    // engine is handed it with, its listener judged as the session's is: zenoh-c makes each link of
    // its endpoint's keys laid over the session's.
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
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
    #[cfg(feature = "queryable")]
    let runtime_limits = plan.runtime_limits;
    let PlannedOpen {
        config,
        asks,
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
        feature = "transfer-endpoint"
    ))]
    let opened_policy = policy;
    let unsent = policy.send_without_link();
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
    let mut config_at = core::mem::MaybeUninit::uninit();
    let mut input = core::mem::MaybeUninit::uninit();
    let engine = Engine::assemble_timed(
        (wz_capi_coop::session_time::TimedLinks {
            time_base,
            host: host::clock(),
            links: HostMade {
                policy: &policy,
                link_socket_buffers,
                #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
                dials_at_link,
                #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
                session_tls: wz_platform::tls_material::SessionTls {
                    session: tls,
                    endpoints: own_tls,
                    ..Default::default()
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
                #[cfg(all(feature = "config-drive", feature = "app-transport"))]
                drive: drive_thread
                    .as_ref()
                    .map_or(0, crate::drive_mode::DriveThread::word),
            },
        })
        .clocked(&mut parts)?,
        host::entropy(),
        wz_capi_coop::open_source::OpenInput::of(
            config,
            asks,
            &mut config_at,
            &limits,
            &dial_views,
            &listen_views,
        )
        .joining(&group_views)
        .written_at(&mut input),
        &policy,
        key_ids,
        wz_capi_coop::arena::OpenStorage {
            memory: AnyMemory::of(&HostPages),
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
        wz_capi_port::ReadTaskStartRefused::of_an_open(drive.start_read_task())
            .map_err(|_| NotOpened::ReadTask)?;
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
        start_window
            .hold(drive.engine_hold())
            .map_err(|_| NotOpened::ConnectTimedOut)?;
    }
    // The keep-alives start with the read, beside it, where the session sends them there.
    let lease = lease
        .map(|_| drive.start_lease_task().ok_or(NotOpened::LeaseTask))
        .transpose()?;
    #[cfg(feature = "queryable")]
    if let Some(statement) = admin_space {
        declare_admin_space(
            drive.engine_hold(),
            drive.zid(),
            whatami,
            statement,
            &runtime_limits,
        )?;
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
            feature = "transfer-endpoint"
        ))]
        policy: opened_policy,
        unsent,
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
    // What a listening session allows a link it accepted, in the simulated world.
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step",
        feature = "time-base"
    ))]
    mod accept_bounds;
    // What sessions publish, ask and tell of their tokens through the doors, each plane in a module
    // of its own, in the simulated world.
    #[cfg(all(
        feature = "peer",
        feature = "advanced",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod advanced;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod background;
    // A client that dials the test, in the builds that cannot listen for it as in those that can.
    #[cfg(all(
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod client_alone;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod connect_set;
    #[cfg(all(
        feature = "peer",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod connectivity;
    #[cfg(all(
        feature = "peer",
        any(feature = "auth_usrpwd", feature = "auth_pubkey"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod credentials;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod fragmentation;
    #[cfg(all(
        feature = "peer",
        feature = "query",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod get_refusals;
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod get_shm_value;
    #[cfg(all(
        feature = "peer",
        feature = "group",
        feature = "time-base",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod group;
    #[cfg(all(
        feature = "peer",
        feature = "interceptors",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod interceptors;
    #[cfg(all(
        feature = "peer",
        feature = "shared-key-ids",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod key_ids;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod link_options;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod listen_set;
    #[cfg(all(
        feature = "peer",
        feature = "local-subscriber",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod local_delivery;
    #[cfg(all(
        feature = "peer",
        feature = "local-queryable",
        feature = "local-subscriber",
        feature = "query",
        feature = "queryable",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod locality;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod matching;
    #[cfg(all(
        feature = "peer",
        feature = "rx-callback-offload",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod offload;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod pair;
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod program_calls;
    #[cfg(all(
        feature = "peer",
        feature = "time-base",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod program_time;
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod publication_cache;
    #[cfg(all(
        feature = "peer",
        feature = "local-subscriber",
        any(feature = "timestamping", not(feature = "zenoh-c-no-unstable-api")),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod put_options;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod put_routing;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod puts;
    #[cfg(all(
        feature = "peer",
        feature = "queryable",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod queries;
    #[cfg(all(
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod roles;
    #[cfg(all(
        feature = "peer",
        feature = "segment-sender",
        feature = "timestamping",
        feature = "local-subscriber",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod segment_put;
    #[cfg(all(
        feature = "peer",
        feature = "query",
        feature = "queryable",
        feature = "local-queryable",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod session_space;
    #[cfg(all(
        feature = "peer",
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod shared_memory;
    #[cfg(all(
        feature = "peer",
        feature = "resource-snapshot",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod snapshot;
    #[cfg(all(
        feature = "peer",
        feature = "timestamping",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod stamps;
    #[cfg(all(
        feature = "peer",
        feature = "switch-doors",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod stated_links;
    #[cfg(all(
        feature = "peer",
        feature = "local-queryable",
        feature = "local-subscriber",
        feature = "switch-doors",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod switch_doors;
    #[cfg(all(
        feature = "peer",
        feature = "liveliness",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    mod tokens;
    // A peer's lease that expires, against what zenoh-c's session puts on the wire for it, in the
    // simulated world.
    #[cfg(all(
        feature = "peer",
        feature = "time-base",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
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

    /// What a session scouts with is what its config states through this library's doors: the group,
    /// the interface and the hop limit, how long a client looks and a peer's open waits, whom a peer
    /// connects to, by its own role where the key is a table, whether it answers, and the listener
    /// it names there, one of its own unless the config says none. The CONTROL states none of it. What an open does with each is the engine's (wz-capi-coop's
    /// `walk_lookup`, `scout_autoconnect` and `scout_answer`). Turned red by a key a session's
    /// plan is not handed, or one it is handed as an unstated one.
    #[cfg(all(feature = "peer", feature = "scout"))]
    #[test]
    fn a_session_scouts_as_its_config_states() {
        use wz_session_core::WhatAmI::{Client, Peer, Router};

        let scouting = |entries: &[(&str, &str)]| {
            let mut stated = vec![
                ("mode", "\"peer\""),
                ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
            ];
            stated.extend_from_slice(entries);
            let plan = plan_of(&stating(&stated)).expect("the document plans");
            plan.scouting
        };
        let connects = |entries: &[(&str, &str)]| {
            let plan = scouting(entries).expect("the session scouts");
            [Router, Peer, Client].map(|role| plan.matcher.matches(role))
        };

        let unstated = scouting(&[]).expect("a session scouts by default");
        assert_eq!(unstated.interface, None, "CONTROL");
        assert_eq!(unstated.ttl, None, "CONTROL");
        assert!(unstated.answers, "CONTROL");
        assert_eq!(connects(&[]), [true; 3], "CONTROL");
        assert!(scouting(&[("scouting/multicast/enabled", "false")]).is_none());

        let named = "239.255.77.36:7532";
        let stated = scouting(&[
            ("scouting/multicast/address", &format!("\"{named}\"")),
            ("scouting/multicast/interface", "\"lo\""),
            ("scouting/multicast/ttl", "7"),
            ("scouting/multicast/listen", "false"),
            ("scouting/timeout", "200"),
            ("scouting/delay", "300"),
        ])
        .expect("the session scouts");
        let group = std::net::SocketAddr::new(stated.group, stated.port);
        assert_eq!(group.to_string(), named);
        assert_eq!(stated.interface.as_deref(), Some("lo"));
        assert_eq!(stated.ttl, Some(7));
        assert!(!stated.answers);
        assert_eq!(stated.timeout.as_millis(), 200);
        assert_eq!(stated.delay.as_millis(), 300);

        let listens = |entries: &[(&str, &str)]| {
            let plan = plan_of(&stating(entries)).expect("the document plans");
            !plan.listen.is_empty()
        };
        assert!(listens(&[("mode", "\"peer\"")]), "what a Hello names");
        assert!(!listens(&[
            ("mode", "\"peer\""),
            ("listen/endpoints", "[]"),
        ]));

        for (autoconnect, whom) in [
            ("[]", [false; 3]),
            ("[\"router\"]", [true, false, false]),
            ("{ peer: [] }", [false; 3]),
            ("{ router: [] }", [true; 3]),
        ] {
            let stated = connects(&[("scouting/multicast/autoconnect", autoconnect)]);
            assert_eq!(stated, whom, "{autoconnect}");
        }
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

    /// Through the door: a refused open leaves the slot a gravestone, which reads as closed and
    /// drops as nothing, and no slot or no config is `Z_ENULL`, the config taken all the same. The
    /// refusal is a client's with nothing to dial, which every build of this engine refuses. Turned
    /// red by a handle written for a session that was not opened, and by a config an open with no
    /// slot leaves behind.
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
            assert!(
                cfg.handle.is_null(),
                "the config was taken, as by every refusal"
            );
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
            NotOpened::Engine(OpenError::PartialConnectivity(Default::default())).code(),
            Z_ENETWORK
        );
        assert_eq!(NotOpened::Engine(OpenError::HeapRefused).code(), Z_ENETWORK);
        #[cfg(any(unix, windows))]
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
        assert_eq!(
            NotOpened::Planned(PlanNotOpened::EndpointKeyUnread).code(),
            Z_EINVAL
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

    /// A session of the cooperative engine opened by `z_open` from a config stating `entries`,
    /// with the batch this build's links hold, and the code the open answered.
    // Its users are the refusals of what a build leaves off, and a build may leave none of it off.
    #[allow(dead_code)]
    unsafe fn open_stating(entries: &[(&str, String)]) -> (ZResult, z_owned_session_t) {
        // SAFETY: the config is a local of this function's, handed on by move.
        unsafe { open_config_of(config_stating(entries)) }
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
    #[allow(dead_code)] // As [`open_stating`]'s.
    unsafe fn open_config_of(cfg: z_owned_config_t) -> (ZResult, z_owned_session_t) {
        // SAFETY: the config is handed on by move.
        unsafe {
            open_config_by(cfg, |session, config| {
                z_open(session, config, std::ptr::null())
            })
        }
    }

    /// The session `open` opens from `cfg`, and the code it answered.
    #[allow(dead_code)] // As [`open_stating`]'s.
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
    // Its users are each gated by a link or a door of their own, and a build may have none of them.
    #[allow(dead_code)]
    #[derive(Default)]
    struct Heard {
        samples: std::sync::atomic::AtomicUsize,
        bytes: std::sync::atomic::AtomicUsize,
    }

    // As `Heard`.
    #[allow(dead_code)]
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
    // As `Heard`.
    #[allow(dead_code)]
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
    // As `Heard`.
    #[allow(dead_code)]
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

    #[cfg(all(
        feature = "link-admission",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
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

    #[cfg(all(
        feature = "link-admission",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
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
        let endpoint = "[\"udp/127.0.0.1:0\"]".to_owned();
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

    /// Whether `endpoint` (a JSON list) is refused at the open, to listen on and to dial alike, as
    /// a scheme the build's links do not carry.
    #[cfg(all(
        feature = "peer",
        any(
            not(feature = "transport_ws"),
            not(feature = "transport_serial"),
            all(not(feature = "transport_vsock"), target_os = "linux"),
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
        let place = tempfile::tempdir().expect("a directory of the test's own");
        let path = place.path().join("refused.sock");
        let named = path.to_str().expect("a UTF-8 path");
        refused_to_listen_and_dial(&format!("[\"unixsock-stream/{named}\"]"));
        assert!(
            std::fs::symlink_metadata(&path).is_err(),
            "no listener bound the path"
        );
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
        refused_to_listen_and_dial("[\"vsock/VMADDR_CID_LOCAL:VMADDR_PORT_ANY\"]");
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
        refused_to_listen_and_dial("[\"ws/127.0.0.1:0\"]");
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

    /// A peer of a build that joins no group (`multicast-transport` off) told to listen on one
    /// fails its open as a group not joined, `Z_ENETWORK`. The CONTROL is the build with it
    /// (`files::groups::two_peers_on_one_group_carry_a_put`).
    #[cfg(all(feature = "peer", not(feature = "multicast-transport")))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_build_without_multicast_transport_refuses_a_listened_group() {
        let group = "udp/239.255.77.14:0";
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
    /// (`files::groups::two_peers_on_one_group_carry_a_put`).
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
            ("listen/endpoints", "[\"udp/239.255.77.14:0\"]".to_owned()),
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
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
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
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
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
        all(
            feature = "query",
            feature = "queryable",
            feature = "peer",
            feature = "app-transport",
            feature = "config-drive",
            feature = "session-step"
        ),
        feature = "liveliness-get"
    ))]
    const GET_TIMEOUT_MS: u64 = 1000;

    /// What the replies of a get carried, as text, and how many of its gets ended.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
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
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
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
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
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
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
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

    /// The zid of `session` as zenoh prints it, which its admin space's keys carry.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "peer",
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    fn zid_text(session: &z_owned_session_t) -> String {
        // SAFETY: the session is the test's, live for the call.
        let zid = unsafe { crate::zid::z_info_zid(z_session_loan(session)) };
        wz_session_core::zid_hex::zid_to_zenoh_hex(&zid.id)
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
    #[cfg(not(feature = "interceptors"))]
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

    /// The lengths of the payloads a sample closure was handed, in order.
    #[cfg(all(
        any(
            feature = "advanced",
            all(
                feature = "peer",
                feature = "query",
                feature = "queryable",
                feature = "local-subscriber",
                feature = "timestamping"
            )
        ),
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
    ))]
    #[derive(Debug, Default)]
    struct Lengths(std::sync::Mutex<Vec<usize>>);

    #[cfg(all(
        any(
            feature = "advanced",
            all(
                feature = "peer",
                feature = "query",
                feature = "queryable",
                feature = "local-subscriber",
                feature = "timestamping"
            )
        ),
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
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
    #[cfg(all(
        any(
            feature = "advanced",
            all(
                feature = "peer",
                feature = "query",
                feature = "queryable",
                feature = "local-subscriber",
                feature = "timestamping"
            )
        ),
        not(feature = "zenoh-c-no-unstable-api"),
        feature = "app-transport",
        feature = "config-drive",
        feature = "session-step"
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

    /// A router whose south is kept apart by subregions (`gateway/south`) reads the partition into
    /// its plan, by which it places its remotes. The CONTROL is the preset, which the plan reads as no
    /// partition. That each opens is `roles`'s. Turned red by a build whose reader of the key is left
    /// out (the plan refuses `gateway/south` as not carried) or that drops the subregions.
    #[cfg(feature = "router-node")]
    #[test]
    fn a_router_that_keeps_its_south_apart_plans_the_partition() {
        use wz_session_core::region_partition::SouthPartition;

        for (south, partitioned) in [
            (
                r#"{ south: [ { filters: [ { modes: ["peer"] } ] } ] }"#,
                true,
            ),
            (r#"{ south: "auto" }"#, false),
        ] {
            let plan = plan_of(&stating(&[
                ("mode", "\"router\""),
                ("listen/endpoints", "[\"tcp/127.0.0.1:0\"]"),
                ("gateway", south),
            ]))
            .expect("the router's document plans");
            assert_eq!(
                matches!(plan.gateway_south, SouthPartition::Custom(_)),
                partitioned,
                "{south}"
            );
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
        let (cert_path, key_path) = (path_value(&cert), path_value(&key));
        let refused = open_config(
            stating(&[
                ("mode", "\"peer\""),
                ("listen/endpoints", "[\"tls/127.0.0.1:0\"]"),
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

    /// Read at the link, a `tls/` listener whose key file is not there refuses the open before
    /// anything is bound, as a listener zenoh-c's link would not add, with zenoh-c's code for a
    /// port not opened. The CONTROL, the listener of the whole material, is each peer that
    /// `tests/system/files/tls.rs` opens. Turned red by the key file read at the open, which refuses it as unreadable material
    /// (`OpenRefusal::TlsMaterial`) and not as a port.
    #[cfg(all(feature = "peer", feature = "transport_tls"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    fn a_tls_listener_whose_key_file_is_not_there_refuses_the_open_as_a_port() {
        let cert = file_of(&wz_host_test_support::localhost_cert_key_pem().0);
        let gone = tempfile::tempdir().expect("a temp dir");
        let no_key = format!(
            "{:?}",
            gone.path()
                .join("no-such-key.pem")
                .to_str()
                .expect("a UTF-8 path")
        );
        let cert_path = path_value(&cert);
        let refused = open_config(
            stating(&[
                ("mode", "\"peer\""),
                ("listen/endpoints", "[\"tls/127.0.0.1:0\"]"),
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
        let (cert_path, key_path) = (path_value(&cert), path_value(&key));
        let refused = open_config(
            stating(&[
                ("mode", "\"peer\""),
                ("listen/endpoints", "[\"tls/127.0.0.1:0\"]"),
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

    /// What a `quic/` listener is refused before anything is bound; the links themselves are
    /// `tests/system/files/quic.rs`'s. One leg's filter names both by the module's name.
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
            let (cert_path, key_path) = (path_value(&cert), path_value(&key));
            let refused = open_config(
                stating(&[
                    ("mode", "\"peer\""),
                    ("listen/endpoints", "[\"quic/127.0.0.1:0\"]"),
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
        /// feature. The CONTROL is the streamed link on the same material, which
        /// `tests/system/files/quic.rs` opens: the refusal is the endpoint's and not the material's.
        /// Turned red by a reader that takes `rel=0` for the streamed link.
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
            let (cert_path, key_path) = (path_value(&cert), path_value(&key));
            let refused = open_config(
                stating(&[
                    ("mode", "\"peer\""),
                    ("listen/endpoints", "[\"quic/127.0.0.1:0?rel=0\"]"),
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

        let endpoint = "[\"quic/127.0.0.1:0\"]";
        let listen = open_config(
            stating(&[("mode", "\"peer\""), ("listen/endpoints", endpoint)]),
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
            stating(&[("mode", "\"client\""), ("connect/endpoints", endpoint)]),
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

    /// What a `serial/` listener is told of a Windows host's COM ports; a line of a POSIX host is
    /// `tests/system/files/serial.rs`'s.
    #[cfg(all(feature = "peer", feature = "transport_serial", windows))]
    mod serial {
        use super::*;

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
