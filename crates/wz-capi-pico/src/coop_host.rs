// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the cooperative engine is given by the system this build runs on: the links its sessions
//! open, the clock that times them, the random source a zid is minted from, and the wall clock a
//! timestamp reads (`docs/upstream-parity.md` section 5a, E2).
//!
//! The engine names none of them: `Session::open` takes the four as values, so the ABI hands it
//! the ones of its host, in one place. On a host (`os-host`) they are `wz-runtime-posix`'s, the process's sockets and clocks (on Windows its
//! `windows` module's, Winsock and the system's counter, generator and time); in a Zephyr image
//! (`os-zephyr`) they are `wz-runtime-zephyr`'s, the kernel's own sockets, its
//! tick, and the board's random source and wall clock; in a FreeRTOS image over lwIP (`os-lwip`)
//! they are lwIP's sockets (`wz-link-lwip`) and `wz-runtime-freertos`'s tick, random source and
//! wall clock. A build that names both keeps the host's, as the platform exports' host layer does
//! (`os`). Both stacks dial `udp/` and `tcp/` and bind on every interface of the node, so a config
//! reads the same on either; a `tls/` dial is the host's (`tls-mbedtls`), which an image refuses as
//! a stack without a secure channel does.

// Each system's answers are a module of its own name, and the one this build runs on is re-exported
// below: the rest of the crate and `scouting` name the items, never the module. A host's are
// `wz-runtime-posix`'s by the names it gives them on either host (`wz_runtime_posix::host`), so a
// POSIX host and Windows open the same way; what Windows has no module of here (a tty line, a
// named FIFO, a raw packet socket) is the POSIX host's alone. A config that carries the program's
// transport (`app-transport`) opens no socket of these: its links are the program's, and only the
// clock and the random source are the host's.
#[cfg(feature = "os-host")]
mod os_host {
    /// The host's sockets as the session's links: its datagram socket where the build has pico's
    /// unicast UDP link (`link-udp`) and its `tcp/` dial where it has pico's TCP link
    /// (`link-tcp`), each refused as unsupported where it has not.
    pub(crate) type Links = <wz_capi_coop::ip_links::IpLinks<
        Datagrams,
        TcpDial,
        wz_capi_coop::ip_links::NoDial,
        wz_capi_coop::ip_links::NoGroups,
        wz_capi_coop::LinkCount,
    > as wz_capi_coop::ComposedLinks>::Drawing<super::SessionSource>;
    /// [`Links`] as the host makes them, before they are counted as the engine's sessions count
    /// the parts of a link (`wz_capi_coop::LinkCount`).
    type Made = wz_capi_coop::ip_links::IpLinks<Datagrams, TcpDial>;
    /// The socket of the session's `udp/` links: none in a build without `link-udp`, whose links'
    /// waits are still the host socket's.
    #[cfg(feature = "link-udp")]
    type Datagrams = wz_runtime_posix::host::UdpSocket;
    #[cfg(not(feature = "link-udp"))]
    type Datagrams = wz_capi_coop::ip_links::NoDatagramOf<wz_runtime_posix::host::UdpSocket>;
    /// The host's monotonic clock: the kernel's, or the performance counter on Windows.
    pub(crate) type Clock = wz_runtime_posix::host::Clock;
    /// The host's random source: the kernel's, or the system's preferred generator on Windows.
    pub(crate) type Entropy = wz_runtime_posix::host::Entropy;
    /// The host's wall clock: the precise system time on Windows.
    pub(crate) type Epoch = wz_runtime_posix::host::Epoch;
    /// How the host opens the connections its `tcp/` links (and a secure channel's) run over: no
    /// stream dial in a build without `link-tcp`.
    #[cfg(feature = "link-tcp")]
    pub(crate) type TcpDial = wz_runtime_posix::host::TcpDial;
    #[cfg(not(feature = "link-tcp"))]
    pub(crate) type TcpDial = wz_capi_coop::ip_links::NoDial;
    #[cfg(feature = "link-tcp")]
    const TCP_DIAL: TcpDial = wz_runtime_posix::host::TcpDial::DEFAULT;
    #[cfg(not(feature = "link-tcp"))]
    const TCP_DIAL: TcpDial = wz_capi_coop::ip_links::NoDial;

    /// Links bound on every IPv4 interface of the host, whose `tcp/` dial is the host's, under the
    /// session's `policy`. A dial to an IPv6 locator binds the unspecified IPv6 address, so both
    /// families are reached.
    pub(crate) fn links(policy: &wz_session_core::policy::SessionPolicy) -> Links {
        Made::new(core::net::Ipv4Addr::UNSPECIFIED, tcp_dial(policy))
            .binding_interfaces(policy.udp_interface_bind())
            .counted_by::<wz_capi_coop::LinkCount>()
            .drawing()
    }

    /// The host's `tcp/` dial, its sockets and ports kept alive as the session's `tcp-keepalive`
    /// states.
    #[cfg(feature = "link-tcp")]
    pub(crate) fn tcp_dial(policy: &wz_session_core::policy::SessionPolicy) -> TcpDial {
        TCP_DIAL.keeping_alive(policy.tcp_keepalive())
    }

    /// No stream dial in a build without `link-tcp`, and so nothing to keep alive.
    #[cfg(not(feature = "link-tcp"))]
    pub(crate) fn tcp_dial(_policy: &wz_session_core::policy::SessionPolicy) -> TcpDial {
        TCP_DIAL
    }

    /// The links `S` with links over the host's ttys beside them, which `serial/` locators are
    /// dialled and listened on with, the line each holds, and the composer, set as zenoh-pico's
    /// POSIX tty sets a line: the engine's, as every ABI composes them.
    #[cfg(all(feature = "transport-link-serial", not(windows)))]
    pub(crate) use wz_capi_coop::host_serial::{with_serial, SerialStream, WithSerial};

    /// The links `S` with WebSocket links over the host's TCP beside them, which `ws/` locators
    /// are dialled and listened on with.
    #[cfg(feature = "transport-link-ws")]
    pub(crate) type WithWs<S> = wz_runtime_posix::host::WsLinks<S, wz_capi_coop::LinkCount>;

    /// `links`, and WebSocket links over the host's TCP beside them, whose listeners answer as
    /// many opening requests at once as `handshakes`, the session's `accept_pending`, and whose
    /// connections and ports are kept alive as `policy`'s `tcp-keepalive` states.
    #[cfg(feature = "transport-link-ws")]
    pub(crate) fn with_ws<S>(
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

    /// The links `S` with links over the host's named FIFOs beside them, which `unixpipe/`
    /// locators are dialled and listened on with, the two FIFOs each holds, and the composer, made
    /// and locked as zenoh's unixpipe link makes and locks its own: the engine's, as every ABI
    /// composes them. On a host with no named FIFO (Windows) the feature is inert.
    #[cfg(all(feature = "transport-link-unixpipe", unix))]
    pub(crate) use wz_capi_coop::host_unixpipe::{with_unixpipe, PipeStream, WithUnixpipe};

    /// The links `S` with `quic/` links over the host's UDP sockets beside them: QUIC
    /// connections under the TLS the session's config states.
    #[cfg(feature = "transport-link-quic")]
    pub(crate) type WithQuic<S> =
        wz_capi_coop::quic::WithQuic<S, wz_runtime_posix::host::UdpSocket>;

    /// The connection a `quic/` link of [`WithQuic`] holds, in the place of the links it wraps.
    #[cfg(feature = "transport-link-quic")]
    pub(crate) type QuicStream =
        wz_capi_coop::quic::QuicConnection<wz_runtime_posix::host::UdpSocket>;

    /// `links`, and `quic/` links over the host's UDP sockets beside them, every one dialled and
    /// listened on under `tls`: a `quic/` endpoint of this ABI states no material of its own.
    #[cfg(feature = "transport-link-quic")]
    pub(crate) fn with_quic<S>(links: S, tls: wz_capi_coop::quic::QuicTls) -> WithQuic<S> {
        wz_capi_coop::quic::with_quic(links, (), tls.into())
    }

    /// The host's datagram socket a `dtls/` link's session runs over.
    #[cfg(feature = "link-dtls")]
    pub(crate) type DtlsDatagram = wz_runtime_posix::host::UdpSocket;

    /// The sockets a `dtls/` link holds, in the place of the links it wraps: a dial's session and
    /// a port's, each over a socket of the host's, timed on `C`.
    #[cfg(feature = "link-dtls")]
    pub(crate) type DtlsSockets<C> = wz_capi_coop::tls::dtls::DtlsSockets<DtlsDatagram, C>;

    /// The sessions of the `dtls/` links over the host's UDP sockets, timed on `C`.
    #[cfg(feature = "link-dtls")]
    pub(crate) type HostDtls<C> = wz_capi_coop::tls::dtls::HostDtls<DtlsDatagram, C>;

    /// The links `S` with `dtls/` links over the host's UDP sockets beside them.
    #[cfg(feature = "link-dtls")]
    pub(crate) type WithDtls<S, C> = wz_capi_coop::tls::dtls::WithDtls<S, DtlsDatagram, C>;

    /// The sessions the `dtls/` links beside the host's sockets open over its UDP sockets, each
    /// made of the key its endpoint states in `tls`, a dial bound on every interface of the peer's
    /// family, its handshake's flights timed on `clock`: what `with_dtls` wraps links with.
    /// `None` when the library refused a key.
    #[cfg(feature = "link-dtls")]
    pub(crate) fn dtls<C>(
        tls: &wz_platform::tls_material::SessionTls,
        clock: &C,
    ) -> Option<HostDtls<C>>
    where
        C: wz_capi_coop::ClockSource + Clone + 'static,
    {
        wz_capi_coop::tls::dtls::HostDtls::from_session(
            (),
            core::net::IpAddr::V4(core::net::Ipv4Addr::UNSPECIFIED),
            tls,
            clock.clone(),
        )
        .ok()
    }

    /// The groups `G` joins with the `reth/` groups beside them, joined on the host's raw packet
    /// sockets.
    #[cfg(all(feature = "raweth-transport", not(windows)))]
    pub(crate) type WithRaweth<G> =
        wz_capi_coop::raweth_group::RawethJoiner<G, wz_runtime_posix::raweth::PosixRawEthOpen>;

    /// The socket a `reth/` group sends by.
    #[cfg(all(feature = "raweth-transport", not(windows)))]
    pub(crate) type RawethSocket =
        wz_capi_coop::raweth_group::RawEthSocket<wz_runtime_posix::raweth::PosixRawEth>;

    /// `groups`, and the `reth/` groups beside them, each opened on a raw packet socket bound to
    /// the interface its endpoint names, as pico opens its raweth transport.
    #[cfg(all(feature = "raweth-transport", not(windows)))]
    pub(crate) fn with_raweth<G>(groups: G) -> WithRaweth<G> {
        WithRaweth::<G>::new(groups, wz_runtime_posix::raweth::PosixRawEthOpen)
    }

    pub(crate) fn clock() -> Clock {
        wz_runtime_posix::host::Clock
    }

    pub(crate) fn entropy() -> Entropy {
        wz_runtime_posix::host::Entropy
    }

    pub(crate) fn epoch() -> Epoch {
        wz_runtime_posix::host::Epoch
    }

    /// The datagram socket a scout over one socket asks by.
    #[cfg(all(feature = "scout-mcu", not(feature = "scout")))]
    pub(crate) type Datagram = wz_runtime_posix::host::UdpSocket;

    /// The socket a scouting window asks each interface by and a group is joined on.
    #[cfg(any(feature = "scout", feature = "multicast-transport"))]
    pub(crate) type Multicast = wz_runtime_posix::host::UdpSocket;
}

// The cooperative engine's host is a system's calls, and a host whose calls no module above names
// has none: refused here by name, rather than by the empty runtime crate the open would reach.
#[cfg(all(
    feature = "os-host",
    not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "nto",
        target_os = "macos",
        windows
    ))
))]
compile_error!(
    "wz-capi-pico: the cooperative engine's host is `wz-runtime-posix`, which has Linux, Android, \
     QNX Neutrino, macOS and Windows; another host names its clock, random source, wall clock and \
     sockets there and a module of its own in src/coop_host.rs"
);

#[cfg(all(feature = "os-zephyr", not(feature = "os-host")))]
mod zephyr_host {
    /// The kernel's tick rate as the image's build states it (`CONFIG_SYS_CLOCK_TICKS_PER_SEC`,
    /// handed to cargo by `deploy/zephyr-common/wz_zephyr_board.cmake`), so the clock is the
    /// kernel's and not a number written here.
    const TICK_HZ: u32 = wz_runtime_zephyr::tick_hz_from_build!();

    /// Zephyr's sockets as the session's links: its datagram socket where the build has pico's
    /// unicast UDP link (`link-udp`) and its stream socket's dial where it has pico's TCP link
    /// (`link-tcp`), each refused as unsupported where it has not, as an image built with
    /// `CONFIG_NET_TCP=n` has no stream socket to give.
    pub(crate) type Links = <wz_capi_coop::ip_links::IpLinks<
        Datagrams,
        TcpDial,
        wz_capi_coop::ip_links::NoDial,
        wz_capi_coop::ip_links::NoGroups,
        wz_capi_coop::LinkCount,
    > as wz_capi_coop::ComposedLinks>::Drawing<super::SessionSource>;
    /// [`Links`] as the host makes them, before they are counted as the engine's sessions count
    /// the parts of a link (`wz_capi_coop::LinkCount`).
    type Made = wz_capi_coop::ip_links::IpLinks<Datagrams, TcpDial>;
    /// The socket of the session's `udp/` links: none in a build without `link-udp`.
    #[cfg(feature = "link-udp")]
    type Datagrams = wz_runtime_zephyr::net::ZephyrUdpSocket;
    #[cfg(not(feature = "link-udp"))]
    type Datagrams = wz_capi_coop::ip_links::NoDatagramOf<wz_runtime_zephyr::net::ZephyrUdpSocket>;
    /// Zephyr's TCP connect as the session's `tcp/` dial: no stream dial without `link-tcp`.
    #[cfg(feature = "link-tcp")]
    type TcpDial = wz_runtime_zephyr::stream::ZephyrTcpDial;
    #[cfg(not(feature = "link-tcp"))]
    type TcpDial = wz_capi_coop::ip_links::NoDial;
    #[cfg(feature = "link-tcp")]
    const TCP_DIAL: TcpDial = wz_runtime_zephyr::stream::ZephyrTcpDial::DEFAULT;
    #[cfg(not(feature = "link-tcp"))]
    const TCP_DIAL: TcpDial = wz_capi_coop::ip_links::NoDial;
    /// The kernel's tick count.
    pub(crate) type Clock = wz_runtime_zephyr::ZephyrClock<TICK_HZ>;
    /// The board's random source (`wzApplicationGetRandom`), which pico's Zephyr backend reads
    /// as `sys_rand_get`.
    pub(crate) type Entropy = wz_runtime_zephyr::ZephyrEntropy;
    /// The board's wall clock (`wzApplicationGetTimeSinceEpoch`).
    pub(crate) type Epoch = wz_runtime_zephyr::ZephyrEpoch;

    /// Links bound on every interface of the node, as pico's Zephyr links bind (the stack picks
    /// the source address of each dial), whose `tcp/` dial is Zephyr's stream socket, its sockets
    /// kept alive as the session's `policy` states `tcp-keepalive`.
    pub(crate) fn links(policy: &wz_session_core::policy::SessionPolicy) -> Links {
        Made::new(core::net::Ipv4Addr::UNSPECIFIED, tcp_dial(policy))
            .binding_interfaces(policy.udp_interface_bind())
            .counted_by::<wz_capi_coop::LinkCount>()
            .drawing()
    }

    /// Zephyr's `tcp/` dial, its sockets kept alive as the session's `tcp-keepalive` states.
    #[cfg(feature = "link-tcp")]
    fn tcp_dial(policy: &wz_session_core::policy::SessionPolicy) -> TcpDial {
        TCP_DIAL.keeping_alive(policy.tcp_keepalive())
    }

    /// No stream dial in a build without `link-tcp`, and so nothing to keep alive.
    #[cfg(not(feature = "link-tcp"))]
    fn tcp_dial(_policy: &wz_session_core::policy::SessionPolicy) -> TcpDial {
        TCP_DIAL
    }

    pub(crate) fn clock() -> Clock {
        wz_runtime_zephyr::ZephyrClock::<TICK_HZ>
    }

    pub(crate) fn entropy() -> Entropy {
        wz_runtime_zephyr::ZephyrEntropy
    }

    pub(crate) fn epoch() -> Epoch {
        wz_runtime_zephyr::ZephyrEpoch
    }

    /// The datagram socket a scout over one socket asks by: Zephyr's, as pico's Zephyr scout link
    /// is.
    #[cfg(all(feature = "scout-mcu", not(feature = "scout")))]
    pub(crate) type Datagram = wz_runtime_zephyr::net::ZephyrUdpSocket;
}

// lwIP's raw API in one context (`NO_SYS=1`, `wz-link-lwip`) on FreeRTOS: the arm of one thread,
// with no read task, as lwIP under `NO_SYS` is called from one context only. An RTOS arm, whose
// calls into lwIP would take lwIP's core lock, needs an lwIP built with its own thread, which no
// port of `lwip-sys` is.
#[cfg(all(
    feature = "os-lwip",
    not(any(feature = "os-host", feature = "os-zephyr"))
))]
mod lwip_host {
    use wz_link_lwip::LwipLink;

    /// The kernel's tick rate as the image's `FreeRTOSConfig.h` states it (`WZ_FREERTOS_CONFIG`),
    /// so the clock is the kernel's and not a number written here.
    pub(crate) const TICK_HZ: u32 = freertos_sys::tick_rate_hz!();

    /// The receive buffer of a `tcp/` connection, which `LwipTcpSocket::connect` refuses below the
    /// receive window lwIP advertises: above the window of every port of `lwip-sys` (two segments
    /// of 1460 in `port/cross-test-tcp/lwipopts.h`).
    #[cfg(feature = "link-tcp")]
    const TCP_RX: usize = 4096;

    /// lwIP's sockets as the session's links: its datagram socket where the build has pico's
    /// unicast UDP link (`link-udp`) and its stream's dial where it has pico's TCP link
    /// (`link-tcp`), each refused as unsupported where it has not.
    pub(crate) type Links = <wz_capi_coop::ip_links::IpLinks<
        Datagrams,
        TcpDial,
        wz_capi_coop::ip_links::NoDial,
        wz_capi_coop::ip_links::NoGroups,
        wz_capi_coop::LinkCount,
    > as wz_capi_coop::ComposedLinks>::Drawing<super::SessionSource>;
    /// [`Links`] as the host makes them, before they are counted as the engine's sessions count
    /// the parts of a link (`wz_capi_coop::LinkCount`).
    type Made = wz_capi_coop::ip_links::IpLinks<Datagrams, TcpDial>;
    /// The socket of the session's `udp/` links: none in a build without `link-udp`.
    #[cfg(feature = "link-udp")]
    type Datagrams = wz_link_lwip::datagram::LwipDatagram<&'static LwipLink>;
    #[cfg(not(feature = "link-udp"))]
    type Datagrams = wz_capi_coop::ip_links::NoDatagramOf<
        wz_link_lwip::datagram::LwipDatagram<&'static LwipLink>,
    >;
    /// lwIP's TCP connect as the session's `tcp/` dial: no stream dial without `link-tcp`.
    #[cfg(feature = "link-tcp")]
    type TcpDial = wz_link_lwip::stream::LwipTcpDial<&'static LwipLink, TCP_RX>;
    #[cfg(not(feature = "link-tcp"))]
    type TcpDial = wz_capi_coop::ip_links::NoDial;
    /// The kernel's tick count.
    pub(crate) type Clock = wz_runtime_freertos::FreertosClock<TICK_HZ>;
    /// The board's random source (`xApplicationGetRandomNumber`), which zenoh-pico's FreeRTOS
    /// backend reads.
    pub(crate) type Entropy = wz_runtime_freertos::FreertosEntropy;
    /// The board's wall clock (`wzApplicationGetTimeSinceEpoch`).
    pub(crate) type Epoch = wz_runtime_freertos::FreertosEpoch;

    /// The one lwIP stack of the image: brought up by the first call, the image's or this one's,
    /// and the same handle at every later call (`LwipLink::init_static`).
    fn stack() -> &'static LwipLink {
        LwipLink::init_static()
    }

    /// Links bound on every interface of the node, each socket's end named by the address lwIP
    /// routes its peer from, whose `tcp/` dial is lwIP's stream, its connections kept alive as
    /// the session's `policy` states `tcp-keepalive`.
    pub(crate) fn links(policy: &wz_session_core::policy::SessionPolicy) -> Links {
        made(tcp_dial(policy))
            .binding_interfaces(policy.udp_interface_bind())
            .counted_by::<wz_capi_coop::LinkCount>()
            .drawing()
    }

    /// The links over `dial`, whose datagram sockets are bound in lwIP's one stack.
    #[cfg(feature = "link-udp")]
    fn made(dial: TcpDial) -> Made {
        Made::in_net(
            wz_link_lwip::links::LwipLinks::new(stack()),
            core::net::Ipv4Addr::UNSPECIFIED,
            dial,
        )
    }

    /// The links over `dial`, with no datagram socket to bind.
    #[cfg(not(feature = "link-udp"))]
    fn made(dial: TcpDial) -> Made {
        Made::new(core::net::Ipv4Addr::UNSPECIFIED, dial)
    }

    /// lwIP's `tcp/` dial, its connections kept alive as the session's `tcp-keepalive` states.
    #[cfg(feature = "link-tcp")]
    fn tcp_dial(policy: &wz_session_core::policy::SessionPolicy) -> TcpDial {
        wz_link_lwip::stream::LwipTcpDial::new(stack()).keeping_alive(policy.tcp_keepalive())
    }

    /// No stream dial in a build without `link-tcp`, and so nothing to keep alive.
    #[cfg(not(feature = "link-tcp"))]
    fn tcp_dial(_policy: &wz_session_core::policy::SessionPolicy) -> TcpDial {
        wz_capi_coop::ip_links::NoDial
    }

    pub(crate) fn clock() -> Clock {
        wz_runtime_freertos::FreertosClock::<TICK_HZ>
    }

    pub(crate) fn entropy() -> Entropy {
        wz_runtime_freertos::FreertosEntropy
    }

    pub(crate) fn epoch() -> Epoch {
        wz_runtime_freertos::FreertosEpoch
    }
}

#[cfg(all(
    feature = "os-lwip",
    not(any(feature = "os-host", feature = "os-zephyr"))
))]
pub(crate) use lwip_host::*;
#[cfg(feature = "os-host")]
pub(crate) use os_host::*;
#[cfg(all(feature = "os-zephyr", not(feature = "os-host")))]
pub(crate) use zephyr_host::*;

/// What a session of this build draws its random bytes from, which its links state as their
/// source's type: the source a config names or else the host's, where a program may supply one
/// (`entropy-source`), and the host's alone elsewhere.
#[cfg(feature = "entropy-source")]
pub(crate) type SessionSource = crate::entropy::SessionEntropy;
#[cfg(not(feature = "entropy-source"))]
pub(crate) type SessionSource = Entropy;

/// Scouting over one datagram socket of the host (`scout-mcu`), as zenoh-pico scouts where its
/// platform has no interface iterator: the window is `wz-capi-coop`'s `scout_datagram`, asked over
/// this host's socket and clock. A build with `scout` scouts with the host's window instead.
#[cfg(all(feature = "scout-mcu", not(feature = "scout")))]
mod scouting {
    use wz_capi_port::ScoutAsk;
    use wz_session_core::scouting_host::hello_table::HelloTable;

    use super::Datagram;

    /// The group is asked from a socket of its family, IPv4 or IPv6, as the window binds it. The
    /// window is `budget_ms` of `clock`: the host's, or the time base the scout's config names.
    /// Each datagram is read into the bytes of `table`, the caller's, where the Hello it carries
    /// is kept.
    pub(crate) fn scout_window<C: wz_capi_coop::ClockSource>(
        clock: &C,
        ask: ScoutAsk,
        table: &mut HelloTable<'_>,
    ) {
        wz_capi_coop::scout_datagram::scout_window::<Datagram, _>(clock, ask, table)
    }
}
#[cfg(all(feature = "scout-mcu", not(feature = "scout")))]
pub(crate) use scouting::*;

// A host build's answers, read as the ABI reads them. The open over the links is the engine's
// tests' and the round trips' (`tests/`), which dial through `links()` on every cooperative build.
#[cfg(all(test, feature = "os-host"))]
mod tests {
    use super::*;

    use wz_session_core::entropy::EntropySource;
    use wz_session_core::epoch::EpochSource;

    #[test]
    fn the_hosts_wall_clock_is_past_the_epoch_a_timestamp_starts_from() {
        let now = epoch().try_now_ntp64().expect("a host knows the date");
        assert_ne!(now.as_word(), 0);
    }

    #[test]
    fn the_hosts_random_source_fills_what_a_zid_is_minted_from() {
        let mut zid = [0u8; 16];
        entropy()
            .try_fill_bytes(&mut zid)
            .expect("a host has a random source");
        assert_ne!(zid, [0u8; 16], "sixteen random bytes are not all zero");
    }
}
