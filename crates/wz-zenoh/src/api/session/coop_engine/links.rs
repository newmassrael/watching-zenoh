//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one, a module of this crate's `session.rs`: the links a session of the
// cooperative engine opens over, made of the document's link configuration as upstream's runtime
// makes its transports' links.

//! The links a session of the cooperative engine opens over: the host's sockets ([`super::host`]),
//! with the secure channel's `tls/` links over its TCP where the build carries them
//! (`transport_tls`) and its QUIC connections over its UDP beside them (`transport_quic`), both
//! made of the one certificate material the document states (`transport/link/tls`), as zenoh feeds
//! one TLS block to both links. Material that cannot make a channel refuses the open, and never
//! leaves a session without the protection the document asked for. Beside those, where the build
//! has them as upstream's features name them, the `ws/` links over the host's TCP
//! (`transport_ws`), the `serial/` links over its lines (`transport_serial`) and the
//! `unixpipe/` links over its named FIFOs (`transport_unixpipe`, on a host that has them); a
//! build without one refuses an endpoint of its scheme. Beside them all stand the host's sockets
//! of other families where the build has them: Unix-domain stream sockets on a POSIX host
//! (`transport_unixsock-stream`) and vsock sockets on Linux (`transport_vsock`); a build without
//! them refuses such an endpoint by its scheme.

#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use std::net::SocketAddr;

#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_capi_coop::secure_material::{
    endpoint_tls, listener_at, material_of, Material, MaterialRefused, Secure,
};
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_capi_coop::tls::{
    HostTlsError, LinkRefused, MaterialCause, MaterialError, MaterialPart, PemError,
};
use wz_open_plan::open_plan::OpenPlan;
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_open_plan::open_plan::{EndpointMaterial, StatedEndpoints, TlsUnread};
use wz_open_plan::zenoh_config::LinkSocketBuffers;
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_platform::tls_material::CapiTlsConfig;
use wz_session_core::policy::SessionPolicy;
use zenoh_result::ZResult;

use super::host;

// How the host opens the connections a secure channel runs over.
#[cfg(feature = "transport_tls")]
use wz_runtime_posix::host::TcpDial;

// The datagram sockets the host's QUIC connections run over.
#[cfg(feature = "transport_quic")]
use wz_runtime_posix::host::UdpSocket as Udp;

// The WebSocket links the host lays over its TCP connections.
#[cfg(all(feature = "transport_ws", windows))]
use wz_runtime_posix::windows::ws::{WindowsWsLinks as HostWs, WindowsWsOpen as HostWsOpen};
#[cfg(all(feature = "transport_ws", not(windows)))]
use wz_runtime_posix::ws::{PosixWsLinks as HostWs, PosixWsOpen as HostWsOpen};

/// The secure channel of the host's `tls/` links: rustls's, whose refusals of the material say
/// which PEM made nothing and why, as upstream's words of them need.
#[cfg(feature = "transport_tls")]
type SecureChannel =
    wz_capi_coop::tls::HostTls<TcpDial, super::SessionClock, wz_capi_coop::tls::RustlsTls>;

/// The host's links, whose `tls/` links run over the secure channel where the build has it.
#[cfg(feature = "transport_tls")]
type Secured = <host::Links as wz_capi_coop::ComposedLinks>::WithTls<SecureChannel>;
#[cfg(not(feature = "transport_tls"))]
type Secured = host::Links;

/// The place of [`Secured`]'s sockets, and of the socket a link of another family than IP's
/// holds beside them where the build has such links: one type for every family, which the stacks
/// of those links hand to [`Secured`] to place as its own stream links.
#[cfg(any(
    all(feature = "transport_unixsock-stream", not(windows)),
    all(feature = "transport_vsock", target_os = "linux")
))]
type FamilyPlace = wz_capi_coop::OneOf<
    <Secured as wz_capi_coop::ComposedLinks>::Place,
    wz_capi_coop::OneStream<wz_runtime_posix::sock_stream::PosixSockStream>,
>;
#[cfg(not(any(
    all(feature = "transport_unixsock-stream", not(windows)),
    all(feature = "transport_vsock", target_os = "linux")
)))]
type FamilyPlace = <Secured as wz_capi_coop::ComposedLinks>::Place;

/// [`FamilyPlace`], and the line a `serial/` link holds beside it where the build has serial
/// links. A `ws/` link runs over the host's own TCP stream, so it adds no place.
#[cfg(feature = "transport_serial")]
type TtyPlace = wz_capi_coop::host_serial::SerialPlace<FamilyPlace>;
#[cfg(not(feature = "transport_serial"))]
type TtyPlace = FamilyPlace;

/// [`TtyPlace`], and the two FIFOs a `unixpipe/` link holds beside it where the build opens them.
#[cfg(all(
    feature = "transport_unixpipe",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
type PipePlace = wz_capi_coop::host_unixpipe::PipePlace<TtyPlace>;
#[cfg(not(all(
    feature = "transport_unixpipe",
    any(target_os = "linux", target_os = "android", target_os = "macos")
)))]
type PipePlace = TtyPlace;

/// [`PipePlace`], and the QUIC connection a `quic/` link holds beside it where the build has QUIC
/// links: every stream the stacks wrapping [`Secured`] place, so a link of any of them is one
/// body.
#[cfg(feature = "transport_quic")]
type WrappedPlace = wz_capi_coop::OneOf<
    PipePlace,
    wz_capi_coop::OneStream<wz_capi_coop::quic::QuicConnection<Udp>>,
>;
#[cfg(not(feature = "transport_quic"))]
type WrappedPlace = PipePlace;

/// The place every link of the build holds its socket in: [`WrappedPlace`], and with
/// `app-transport` the sockets of the program's transport beside it, so the links of both stacks
/// are one body and one type (`EitherLinks`).
#[cfg(feature = "app-transport")]
type Place = wz_capi_coop::OneOf<WrappedPlace, wz_capi_coop::app_link::AppSockets>;
#[cfg(not(feature = "app-transport"))]
type Place = WrappedPlace;

/// [`Secured`] holding their sockets in [`Place`], which they place for the links of the stacks
/// that wrap them.
type Placed = <Secured as wz_capi_coop::ComposedLinks>::PlacedIn<Place>;

/// [`Placed`], and links over the host's Unix-domain stream sockets beside them where the build has
/// them on a POSIX host, which `unixsock-stream/` locators are dialled and listened on with.
#[cfg(all(feature = "transport_unixsock-stream", not(windows)))]
type Unixsock = wz_runtime_posix::unixsock::PosixUnixsockLinks<Placed, wz_capi_coop::LinkCount>;
#[cfg(not(all(feature = "transport_unixsock-stream", not(windows))))]
type Unixsock = Placed;

/// [`Unixsock`], and links over the host's vsock sockets beside them where the build has them on
/// Linux, which `vsock/` locators are dialled and listened on with.
#[cfg(all(feature = "transport_vsock", target_os = "linux"))]
type Families = wz_runtime_posix::vsock::PosixVsockLinks<Unixsock, wz_capi_coop::LinkCount>;
#[cfg(not(all(feature = "transport_vsock", target_os = "linux")))]
type Families = Unixsock;

/// [`Families`], and the WebSocket links over the host's TCP beside them where the build has them.
#[cfg(feature = "transport_ws")]
type Net = HostWs<Families, wz_capi_coop::LinkCount>;
#[cfg(not(feature = "transport_ws"))]
type Net = Families;

/// [`Net`], and the links over the host's serial lines beside them where the build has them.
#[cfg(feature = "transport_serial")]
type Tty = wz_capi_coop::host_serial::WithSerial<Net>;
#[cfg(not(feature = "transport_serial"))]
type Tty = Net;

/// [`Tty`], and the links over the host's named FIFOs beside them where the build opens them.
#[cfg(all(
    feature = "transport_unixpipe",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
type Pipe = wz_capi_coop::host_unixpipe::WithUnixpipe<Tty>;
#[cfg(not(all(
    feature = "transport_unixpipe",
    any(target_os = "linux", target_os = "android", target_os = "macos")
)))]
type Pipe = Tty;

/// The host's links a session opens over: [`Pipe`], and the host's QUIC connections beside them
/// where the build has them.
#[cfg(feature = "transport_quic")]
type HostLinks = wz_capi_coop::quic::WithQuic<Pipe, Udp>;
#[cfg(not(feature = "transport_quic"))]
type HostLinks = Pipe;

/// The program's transport as a session's links (`Config::set_transport`), counted as the
/// engine's sessions count a link's parts.
#[cfg(feature = "app-transport")]
type AppLinks =
    wz_capi_coop::app_link::AppLinks<wz_capi_coop::LinkCount, Place, super::host::Entropy>;

/// The links a session reads: the host's, or with `app-transport` whichever of the host's and the
/// program's transport its configuration chose. One type either way, so the engine over them is
/// built once.
#[cfg(feature = "app-transport")]
pub(super) type Links = wz_capi_coop::either_links::EitherLinks<HostLinks, AppLinks>;
#[cfg(not(feature = "app-transport"))]
pub(super) type Links = HostLinks;

/// What of a session's plan its host's links are made of, taken out of the plan before the plan is
/// made into the engine's config (`PlannedOpen::of`), which reads none of it: the links are made as
/// the engine is assembled, after the plan is the config's.
pub(super) struct HostPlan {
    session_policy: SessionPolicy,
    link_socket_buffers: LinkSocketBuffers,
    /// The time an inbound `tls/` handshake is given (`transport/unicast/accept_timeout`).
    #[cfg(feature = "transport_tls")]
    accept_timeout_ms: u64,
    #[cfg(all(
        feature = "transport_unixpipe",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    unixpipe_file_mask: Option<u32>,
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    tls: CapiTlsConfig,
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    tls_unread: TlsUnread,
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    endpoint_tls: Vec<EndpointMaterial>,
    /// The endpoints the plan opens, by the rows the endpoints' own material names them at.
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    stated: StatedEndpoints,
}

impl HostPlan {
    /// What `plan` states of its host's links: its certificate material moved out of it, the
    /// endpoints the material names copied, the rest read.
    pub(super) fn take(plan: &mut OpenPlan) -> Self {
        Self {
            session_policy: plan.session_policy,
            link_socket_buffers: plan.link_socket_buffers,
            #[cfg(feature = "transport_tls")]
            accept_timeout_ms: plan.accept.timeout_ms,
            #[cfg(all(
                feature = "transport_unixpipe",
                any(target_os = "linux", target_os = "android", target_os = "macos")
            ))]
            unixpipe_file_mask: plan.unixpipe_file_mask,
            #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
            tls: core::mem::take(&mut plan.tls),
            #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
            tls_unread: core::mem::take(&mut plan.tls_unread),
            #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
            endpoint_tls: core::mem::take(&mut plan.endpoint_tls),
            #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
            stated: StatedEndpoints {
                connect: plan.connect.clone(),
                listen: plan.listen.clone(),
            },
        }
    }
}

/// The links a session of `plan` opens over: the program's transport where its configuration
/// hands one (`app-transport`), each link held to the session's `limits` and its opens waiting
/// on `time_base` where it hands one too, and otherwise the host's ([`host_made`]).
pub(super) struct Made<'a> {
    pub(super) plan: &'a HostPlan,
    /// How many opening requests a `ws/` listener answers at once: the pending handshakes the
    /// session admits, as its config holds them.
    #[cfg(feature = "transport_ws")]
    pub(super) accept_pending: usize,
    #[cfg(feature = "app-transport")]
    pub(super) limits: &'a wz_session_core::limits::SessionLimits,
    #[cfg(feature = "app-transport")]
    pub(super) transport: Option<&'a crate::api::program_transport::ProgramTransport>,
}

// SAFETY: the clock goes to the host's links made here alone (`host_made`), and the program's
// transport's links count their waits on a copy of it (`TimeBaseClock::link_clock`).
unsafe impl wz_capi_coop::session_time::MakeLinks<super::SessionClock> for Made<'_> {
    // A refusal may fall among the links, at their secure channel or the program's transport's
    // clock, so they are made whole with their parts.
    type Parts = Links;
    type Links = Links;
    type Refused = zenoh_result::Error;

    fn links(
        links: wz_session_core::placed::ValueWritten<'_, Links>,
        _clock: &super::SessionClock,
        place: &mut core::mem::MaybeUninit<Links>,
    ) {
        // SAFETY: the engine's place of its links, apart from where the open kept these.
        unsafe { links.move_to(place.as_mut_ptr()) };
    }

    fn parts(
        self,
        clock: &super::SessionClock,
        place: &mut core::mem::MaybeUninit<Links>,
    ) -> ZResult<()> {
        place.write(self.made(clock)?);
        Ok(())
    }
}

impl Made<'_> {
    /// The links of the session over `clock`, made whole with their parts
    /// (`MakeLinks::parts`).
    fn made(self, clock: &super::SessionClock) -> ZResult<Links> {
        #[cfg(feature = "app-transport")]
        if let Some(transport) = self.transport {
            let app = wz_capi_coop::app_link::AppLinks::new(
                wz_session_core::app_transport::SessionTransport::new(
                    transport.shared().clone(),
                    self.limits,
                ),
            )
            .counted_by::<wz_capi_coop::LinkCount>()
            .placed_in::<Place>()
            .drawing::<super::host::Entropy>()
            .waited_by_owner();
            // An open over the program's transport waits on the session's clock: the program's
            // time where the configuration hands a time base, which the host's clock does not move.
            #[cfg(feature = "time-base")]
            let app = match clock.link_clock() {
                Some(clock) => app.counted_on(clock),
                None => app,
            };
            return Ok(wz_capi_coop::either_links::EitherLinks::Right(app));
        }
        let links = host_made(
            self.plan,
            #[cfg(feature = "transport_ws")]
            self.accept_pending,
            clock,
        )?;
        #[cfg(feature = "app-transport")]
        let links = wz_capi_coop::either_links::EitherLinks::Left(links);
        Ok(links)
    }
}

/// The links a session of `plan` opens over, whose timers read `clock`: the host's, over the
/// secure channel and beside the links of other families and the QUIC connections the build
/// carries, made of the plan's certificate material and of the socket buffers it states for each
/// stream kind. An inbound `tls/` handshake is given the time
/// the plan gives an accepted link's (`transport/unicast/accept_timeout`), as the session's own
/// handshake is.
///
/// Where the session's `tls-material-at-link` policy reads the material at the link, as the zenoh
/// preset does, a dial whose half cannot be made, of a file left unread or of PEM that makes
/// nothing, is refused as it is made, and a listener's half refuses the open in upstream's words
/// ([`MaterialRefused::Listener`]); otherwise the material is read whole and any of it that
/// cannot make a channel refuses the open.
///
/// A `ws/` listener answers `accept_pending` opening requests at once, the handshakes the session
/// admits (`transport/unicast/accept_pending`), as the open's config holds them.
fn host_made(
    plan: &HostPlan,
    #[cfg(feature = "transport_ws")] accept_pending: usize,
    clock: &super::SessionClock,
) -> ZResult<HostLinks> {
    let links = host::links(&plan.session_policy, plan.link_socket_buffers.tcp());
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let Material {
        tls: session,
        dials,
        listener,
    } = material(plan)?;
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let at_link = plan.session_policy.tls_material_at_link();
    // Each `tls/` or `quic/` endpoint that stated material of its own is made of it, as zenoh makes
    // each link of its endpoint's keys laid over the session's.
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let tls = wz_platform::tls_material::SessionTls {
        session,
        endpoints: endpoint_tls(
            &plan.stated.connect,
            &plan.stated.listen,
            &plan.endpoint_tls,
            at_link,
            CARRIED_SECURE,
        )
        .map_err(|refused| zerror!("{refused}"))?,
        ..Default::default()
    };
    #[cfg(feature = "transport_tls")]
    let links = {
        let timeout_ms = plan.accept_timeout_ms;
        let made = if at_link {
            SecureChannel::from_session_at_link(
                TcpDial::of_layer(plan.link_socket_buffers.tls())
                    .keeping_alive(plan.session_policy.tcp_keepalive()),
                &tls,
                timeout_ms,
                clock,
                dials,
            )
        } else {
            SecureChannel::from_session(
                TcpDial::of_layer(plan.link_socket_buffers.tls())
                    .keeping_alive(plan.session_policy.tcp_keepalive()),
                &tls,
                timeout_ms,
                clock,
            )
            .map_err(whole)
        };
        links.with_tls(made.map_err(|refused| {
            in_upstreams_words(plan, listener, refused).unwrap_or_else(|refused| {
                zerror!("`transport/link/tls` cannot make the `tls/` link's channel: {refused}")
                    .into()
            })
        })?)
    };
    #[cfg(feature = "transport_quic")]
    let quic_tls = {
        let made = if at_link {
            wz_capi_coop::quic::HostQuic::from_session_at_link(&tls, dials)
        } else {
            wz_capi_coop::quic::HostQuic::from_session(&tls).map_err(whole)
        };
        made.map_err(|refused| {
            in_upstreams_words(plan, listener, refused).unwrap_or_else(|refused| {
                zerror!("`transport/link/tls` cannot make the `quic/` link's TLS: {refused}").into()
            })
        })?
    };
    #[cfg(feature = "transport_quic")]
    wz_capi_coop::quic::listeners_tuned(&plan.stated.listen)
        .map_err(|refused| zerror!("{refused}"))?;
    // Every link the session reads is the one type the host's links are: a socket of another
    // family, a line, a FIFO pair or a QUIC connection is placed as their variant where the build
    // opens it.
    let links: Placed = links.placed_in::<Place>();
    // A Unix-domain stream listener holds its path by a lock file, as zenoh's holds it.
    #[cfg(all(feature = "transport_unixsock-stream", not(windows)))]
    let links: Unixsock = wz_runtime_posix::unixsock::PosixUnixsockLinks::<()>::new(
        (),
        wz_runtime_posix::unixsock::PosixUnixsockOpen,
    )
    .counted_by::<wz_capi_coop::LinkCount, Placed>(links)
    .waited_by_owner();
    #[cfg(all(feature = "transport_vsock", target_os = "linux"))]
    let links: Families = wz_runtime_posix::vsock::PosixVsockLinks::<()>::new(
        (),
        wz_runtime_posix::vsock::PosixVsockOpen,
    )
    .counted_by::<wz_capi_coop::LinkCount, Unixsock>(links)
    .waited_by_owner();
    #[cfg(feature = "transport_ws")]
    let links: Net = HostWs::<()>::new(
        (),
        HostWsOpen::DEFAULT.keeping_alive(plan.session_policy.tcp_keepalive()),
        accept_pending,
    )
    .counted_by::<wz_capi_coop::LinkCount, Families>(links)
    .waited_by_owner();
    #[cfg(feature = "transport_serial")]
    let links: Tty = wz_capi_coop::host_serial::with_serial(links).waited_by_owner();
    #[cfg(all(
        feature = "transport_unixpipe",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    let links: Pipe = wz_capi_coop::host_unixpipe::with_unixpipe(links)
        .with_file_mask(plan.unixpipe_file_mask)
        .waited_by_owner();
    #[cfg(feature = "transport_quic")]
    let links: HostLinks =
        wz_capi_coop::quic::with_quic::<Pipe, Udp>(links, (), quic_tls).waited_by_owner();
    #[cfg(not(feature = "transport_tls"))]
    let _ = clock;
    #[cfg(not(any(feature = "transport_tls", feature = "transport_quic")))]
    let _ = plan;
    Ok(links)
}

/// The secure listeners this build's links carry, which [`material`] reads a listener's half for.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
const CARRIED_SECURE: &[Secure] =
    if cfg!(all(feature = "transport_tls", feature = "transport_quic")) {
        &[Secure::Tls, Secure::Quic]
    } else if cfg!(feature = "transport_tls") {
        &[Secure::Tls]
    } else {
        &[Secure::Quic]
    };

/// The material a session's secure links are made of, as the plan states it and as the open left
/// its files unread ([`wz_capi_coop::secure_material::material_of`]); a listener whose half
/// cannot be made refuses the open in upstream's words.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn material(plan: &HostPlan) -> ZResult<Material> {
    material_of(
        &plan.tls,
        &plan.tls_unread,
        &plan.stated.listen,
        &plan.endpoint_tls,
        CARRIED_SECURE,
    )
    .map_err(|refused| zerror!("{refused}").into())
}

/// The refusal of material read whole at the open, which names no listener.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn whole<R>(refused: R) -> LinkRefused<R> {
    LinkRefused {
        listener: None,
        refused,
    }
}

/// The refusal of the open for `refused`, in upstream's words where upstream's listener says
/// its own: material read at the link (the session's `tls-material-at-link` policy), where the only
/// half that refuses the value is a listener's, the session's first or the endpoint's whose own
/// material it is (`LinkRefused::listener`), and a PEM of it that makes nothing, as upstream's server reads its chain, its
/// key and the roots of mutual TLS (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
/// `.map_err(|err| zerror!("Error processing server certificate: {err}."))?;`,
/// `.map_err(|err| zerror!("Error processing server key: {err}."))?;`,
/// `bail!("No private key found for TLS server.");`,
/// `.map(|result| result.map_err(|err| zerror!("Error processing PEM certificates: {err}.")))`,
/// `.map_err(|err| zerror!("Error processing trust anchor: {err}."))`), and rustls's words for
/// what it refuses of the pair or the roots, as upstream hands its error on. `Err` with
/// `refused` where upstream has no words of its own for it.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn in_upstreams_words<E>(
    plan: &HostPlan,
    session_listener: Option<(Secure, SocketAddr)>,
    refused: LinkRefused<HostTlsError<E, MaterialError>>,
) -> Result<zenoh_result::Error, HostTlsError<E, MaterialError>> {
    let LinkRefused { listener, refused } = refused;
    let listener = match listener.and_then(|row| plan.stated.listen.get(row)) {
        // Its material was judged at this address before it was made (`endpoint_tls`).
        Some(own) => listener_at(own, CARRIED_SECURE).ok().flatten(),
        None => session_listener,
    };
    let Some((secure, addr)) = listener.filter(|_| plan.session_policy.tls_material_at_link())
    else {
        return Err(refused);
    };
    let error = match refused {
        HostTlsError::Material(error) => error,
        other => return Err(other),
    };
    let why = match (error.part, &error.cause) {
        (MaterialPart::Key, MaterialCause::Pem(PemError::NoItemsFound)) => {
            String::from("No private key found for TLS server.")
        }
        (MaterialPart::Chain, MaterialCause::Pem(pem)) => {
            format!(
                "Error processing server certificate: {}.",
                pemfile_words(pem)
            )
        }
        (MaterialPart::Key, MaterialCause::Pem(pem)) => {
            format!("Error processing server key: {}.", pemfile_words(pem))
        }
        (MaterialPart::Roots, MaterialCause::Pem(pem)) => {
            format!("Error processing PEM certificates: {}.", pemfile_words(pem))
        }
        (MaterialPart::Roots, MaterialCause::Unusable(rustls)) => {
            format!("Error processing trust anchor: {rustls}.")
        }
        (_, MaterialCause::Unusable(rustls)) => rustls.to_string(),
        (_, MaterialCause::Verifier(rustls)) => rustls.to_string(),
    };
    Ok(zerror!("{}", MaterialRefused::Listener { secure, addr, why }).into())
}

/// What upstream's PEM reader says of `error`: rustls-pemfile's words for the PEM reader's
/// error, which upstream's server quotes (`rustls-pemfile` 2.2 `src/pemfile.rs` @
/// `"section end {:?} missing",`, `"illegal section start: {:?}",`, and the debug form it
/// funnels any other into, `other => Error::Base64Decode(format!("{other:?}")),`).
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn pemfile_words(error: &PemError) -> String {
    match error {
        PemError::MissingSectionEnd { end_marker } => {
            format!(
                "section end {:?} missing",
                String::from_utf8_lossy(end_marker)
            )
        }
        PemError::IllegalSectionStart { line } => {
            format!("illegal section start: {:?}", String::from_utf8_lossy(line))
        }
        PemError::Base64Decode(words) => words.clone(),
        other => format!("{other:?}"),
    }
}

#[cfg(all(test, any(feature = "transport_tls", feature = "transport_quic")))]
mod tests {
    /// Roots of no certificate made into the secure channel, as a roots file that holds nothing is
    /// read at the link, make a dial that verifies by the public authorities alone, as zenoh's
    /// does, unless the session refuses such roots (`tls-empty-roots-refused`); roots read whole
    /// make it (the CONTROL). Turned red by the dial's roots read as a listener's
    /// (`HostTls::dial_of` asking `HostChannel::roots`), or a refusal that ignores the policy.
    #[cfg(feature = "transport_tls")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the root is signed by a library of foreign code, which the interpreter does not run"
    )]
    fn a_secure_channel_of_roots_that_hold_nothing_dials_by_the_public_authorities() {
        use wz_platform::tls_material::CapiTlsConfig;

        let root = rcgen::generate_simple_self_signed(["root".to_owned()]).expect("a root");
        let rooted = CapiTlsConfig {
            root_ca_pem: Some(root.cert.pem().into_bytes()),
            ..CapiTlsConfig::default()
        };
        #[cfg(feature = "time-base")]
        let host_clock = wz_capi_coop::time_base::TimeBaseClock::Host(super::host::clock());
        #[cfg(not(feature = "time-base"))]
        let host_clock = super::host::clock();
        let channel = |tls: &CapiTlsConfig, dials: bool| {
            super::SecureChannel::from_config_at_link(
                super::TcpDial::DEFAULT,
                tls,
                1_000,
                &host_clock,
                dials,
            )
            .expect("no listener to refuse")
            .dial_roots()
            .is_some()
        };
        let no_certificate = CapiTlsConfig {
            root_ca_pem: Some(Vec::new()),
            ..CapiTlsConfig::default()
        };
        assert!(channel(&rooted, true), "CONTROL");
        assert!(
            channel(&no_certificate, true),
            "the public authorities alone"
        );
        let refused = CapiTlsConfig {
            refuse_empty_roots: true,
            ..no_certificate
        };
        assert!(
            !channel(&refused, true),
            "roots the session refuses make no dial"
        );
    }

    /// Upstream's PEM reader's words of each PEM error, as its server quotes them. Turned red by
    /// `pemfile_words` quoting the PEM reader's own words in their place.
    #[test]
    fn a_pem_error_is_said_in_upstreams_readers_words() {
        use wz_capi_coop::tls::PemError;

        let missing = PemError::MissingSectionEnd {
            end_marker: b"CERTIFICATE".to_vec(),
        };
        assert_eq!(
            super::pemfile_words(&missing),
            r#"section end "CERTIFICATE" missing"#
        );
        let start = PemError::IllegalSectionStart {
            line: b"-----BEGIN X".to_vec(),
        };
        assert_eq!(
            super::pemfile_words(&start),
            r#"illegal section start: "-----BEGIN X""#
        );
        let base64 = PemError::Base64Decode(String::from("InvalidByte(0, 33)"));
        assert_eq!(super::pemfile_words(&base64), "InvalidByte(0, 33)");
        assert_eq!(
            super::pemfile_words(&PemError::NoItemsFound),
            "NoItemsFound"
        );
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
        let host = Secured::held();
        let beside: &[Held] = &[
            #[cfg(any(
                all(feature = "transport_unixsock-stream", not(windows)),
                all(feature = "transport_vsock", target_os = "linux")
            ))]
            Held::of::<wz_runtime_posix::sock_stream::PosixSockStream>(
                "a socket of another family",
                held::Flow::Stream,
            ),
            #[cfg(feature = "transport_serial")]
            Held::of::<wz_capi_coop::host_serial::SerialStream>("a serial/ line", held::Flow::Line),
            #[cfg(all(
                feature = "transport_unixpipe",
                any(target_os = "linux", target_os = "android", target_os = "macos")
            ))]
            Held::of::<wz_capi_coop::host_unixpipe::PipeStream>(
                "a unixpipe/ FIFO pair",
                held::Flow::Stream,
            ),
            #[cfg(feature = "transport_quic")]
            Held::of::<wz_capi_coop::quic::QuicConnection<Udp>>(
                "a quic/ connection",
                held::Flow::Stream,
            ),
        ];
        #[cfg(feature = "app-transport")]
        let app = held::app();
        #[cfg(not(feature = "app-transport"))]
        let app: [Held; 0] = [];
        let every = [host.as_ref(), beside, &app].concat();
        let unranked: Vec<_> = held::unranked::<Place>(&every).collect();
        assert!(
            unranked.is_empty(),
            "sockets the place gives no rank: {unranked:?}"
        );
    }
}
