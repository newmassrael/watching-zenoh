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

#[cfg(feature = "transport_tls")]
use wz_capi_coop::secure_material::endpoint_tls;
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_capi_coop::secure_material::{material_of, Material, MaterialRefused, Secure};
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_capi_coop::tls::{HostTlsError, MaterialCause, MaterialError, MaterialPart, PemError};
use wz_open_plan::open_plan::OpenPlan;
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_open_plan::open_plan::{EndpointMaterial, TlsUnread};
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_open_plan::zenoh_config::EndpointTexts;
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
type AppLinks = wz_capi_coop::app_link::AppLinks<
    wz_capi_coop::LinkCount,
    Place,
    wz_runtime_posix::host::Entropy,
>;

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
    /// The endpoints, by the rows the endpoints' own material names them at.
    #[cfg(feature = "transport_tls")]
    connect: EndpointTexts,
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    listen: EndpointTexts,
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
            #[cfg(feature = "transport_tls")]
            connect: plan.connect.clone(),
            #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
            listen: plan.listen.clone(),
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
        links: Links,
        _clock: &super::SessionClock,
        place: &mut core::mem::MaybeUninit<Links>,
    ) {
        place.write(links);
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
            .drawing::<wz_runtime_posix::host::Entropy>()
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
    let material = material(plan)?;
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let at_link = plan.session_policy.tls_material_at_link();
    #[cfg(feature = "transport_tls")]
    let links = {
        let timeout_ms = plan.accept_timeout_ms;
        // Each `tls/` endpoint that stated material of its own is made of it, as zenoh makes each
        // link of its endpoint's keys laid over the session's.
        let tls = wz_platform::tls_material::SessionTls {
            session: material.tls.clone().into_owned(),
            endpoints: endpoint_tls(
                &plan.connect,
                &plan.listen,
                &plan.endpoint_tls,
                at_link,
                CARRIED_SECURE,
            )
            .map_err(|refused| zerror!("{refused}"))?,
        };
        let made = if at_link {
            SecureChannel::from_session_at_link(
                TcpDial::of_layer(plan.link_socket_buffers.tls())
                    .keeping_alive(plan.session_policy.tcp_keepalive()),
                &tls,
                timeout_ms,
                clock,
                material.dials,
            )
        } else {
            SecureChannel::from_session(
                TcpDial::of_layer(plan.link_socket_buffers.tls())
                    .keeping_alive(plan.session_policy.tcp_keepalive()),
                &tls,
                timeout_ms,
                clock,
            )
        };
        links.with_tls(made.map_err(|refused| {
            in_upstreams_words(&material, at_link, refused).unwrap_or_else(|refused| {
                zerror!("`transport/link/tls` cannot make the `tls/` link's channel: {refused}")
                    .into()
            })
        })?)
    };
    #[cfg(feature = "transport_quic")]
    let quic_tls = {
        let made = if at_link {
            wz_capi_coop::quic::quic_tls_at_link(&material.tls, material.dials)
        } else {
            wz_capi_coop::quic::quic_tls(&material.tls)
        };
        made.map_err(|refused| {
            in_upstreams_words(&material, at_link, refused).unwrap_or_else(|refused| {
                zerror!("`transport/link/tls` cannot make the `quic/` link's TLS: {refused}").into()
            })
        })?
    };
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
fn material(plan: &HostPlan) -> ZResult<Material<'_>> {
    material_of(
        &plan.tls,
        &plan.tls_unread,
        &plan.listen,
        &plan.endpoint_tls,
        CARRIED_SECURE,
    )
    .map_err(|refused| zerror!("{refused}").into())
}

/// The refusal of the open for `refused`, in upstream's words where upstream's listener says
/// its own: material read at the link (`at_link`), where the only half that refuses the value is
/// the listener's, and a PEM of it that makes nothing, as upstream's server reads its chain, its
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
    material: &Material<'_>,
    at_link: bool,
    refused: HostTlsError<E, MaterialError>,
) -> Result<zenoh_result::Error, HostTlsError<E, MaterialError>> {
    let Some((secure, addr)) = material.listener.filter(|_| at_link) else {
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

/// What the tests of the links share: a port to listen on, an open that cannot hang a test, and a
/// put carried from one session to another.
#[cfg(test)]
mod support {
    use std::time::{Duration, Instant};

    use zenoh_core::Wait;

    use crate::api::config::Config;
    pub(super) use wz_host_test_support::free_port;

    /// The session an open of `config` comes to, or `None` where it has not come to one in ten
    /// seconds: an open that waits on its dials is a named failure, not a test that never ends.
    pub(super) fn opened_within(config: Config) -> Option<zenoh_result::ZResult<crate::Session>> {
        let (opened, open) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = opened.send(crate::open(config).wait());
        });
        open.recv_timeout(Duration::from_secs(10)).ok()
    }

    /// What a put from `from` of `payload` reaches a subscriber of `to` with, put again until
    /// it arrives or five seconds pass: the subscriber's declaration crosses the link first.
    pub(super) fn put_reaches(
        from: &crate::Session,
        to: &crate::Session,
        payload: &str,
    ) -> Option<String> {
        let key = "lab/coop/links/put";
        let (sender, received) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _subscriber = to
            .declare_subscriber(key)
            .callback(move |sample| {
                let payload = sample.payload().to_bytes();
                let _ = sender
                    .lock()
                    .unwrap()
                    .send(String::from_utf8_lossy(&payload).into_owned());
            })
            .wait()
            .expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            from.put(key, payload).wait().expect("puts");
            if let Ok(heard) = received.recv_timeout(Duration::from_millis(100)) {
                return Some(heard);
            }
        }
        None
    }
}

/// The links the host gives beside its sockets and its secure links, `ws/`, `serial/` and
/// `unixpipe/`: each carries a put where the build has it, and an endpoint of its scheme is refused
/// where the build does not. Each test begins with the CONTROL, a put over `tcp/` between the same
/// two nodes, so a red is the link's and not the harness's.
#[cfg(test)]
mod host_link_tests {
    use super::support::{free_port, opened_within, put_reaches};
    use crate::api::config::Config;

    /// A node of `mode` that looks for nobody, listening on `listen` and dialling `connect`, each
    /// a list of endpoints or nothing.
    fn node(mode: &str, listen: &str, connect: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ mode: "{mode}",
                  listen: {{ endpoints: [{listen}] }},
                  connect: {{ endpoints: [{connect}] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    /// The session an open of `config` comes to, failing the test with `what` where it is refused
    /// or still waits.
    fn opened(config: Config, what: &str) -> crate::Session {
        opened_within(config)
            .unwrap_or_else(|| panic!("{what}: the open still waits"))
            .unwrap_or_else(|refused| panic!("{what}: {refused}"))
    }

    /// A client that dials `dialled` reaches a peer listening on `listened`, and its put arrives
    /// whole at the peer's subscriber.
    fn carries(listened: &str, dialled: &str) {
        let listener = opened(
            node("peer", &format!("\"{listened}\""), ""),
            "the listening peer opens",
        );
        let dialler = opened(
            node("client", "", &format!("\"{dialled}\"")),
            "the dialling client opens",
        );
        let payload = format!("over {dialled}");
        assert_eq!(
            put_reaches(&dialler, &listener, &payload),
            Some(payload.clone()),
            "the put of a client at {dialled} reaches the peer at {listened}"
        );
    }

    /// The CONTROL: the same two nodes over the host's `tcp/`.
    fn control() {
        let tcp = format!("tcp/127.0.0.1:{}", free_port());
        carries(&tcp, &tcp);
    }

    /// After the CONTROL, a peer that listens on `endpoint` and a client that dials it are each
    /// refused, as upstream refuses a locator of a link its build does not carry.
    #[cfg(any(
        not(feature = "transport_ws"),
        not(all(
            feature = "transport_unixpipe",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        )),
        all(not(feature = "transport_serial"), target_os = "linux")
    ))]
    fn refused(endpoint: &str) {
        control();
        let quoted = format!("\"{endpoint}\"");
        for (what, config) in [
            ("listens", node("peer", &quoted, "")),
            ("dials", node("client", "", &quoted)),
        ] {
            let open = opened_within(config)
                .unwrap_or_else(|| panic!("the open that {what} on {endpoint} still waits"));
            assert!(
                open.is_err(),
                "a build without the link opened a node that {what} on {endpoint}"
            );
        }
    }

    /// A client reaches a peer's `ws/` listener and its put arrives at the peer's subscriber.
    /// Turned red by links made without the WebSocket links (`made`'s `HostWs`), where no link
    /// carries the scheme and the listener's open is refused.
    #[cfg(feature = "transport_ws")]
    #[test]
    fn a_put_crosses_a_ws_link() {
        control();
        let ws = format!("ws/127.0.0.1:{}", free_port());
        carries(&ws, &ws);
    }

    /// A build without the WebSocket links refuses a `ws/` endpoint at a port a build with them
    /// opens (`a_put_crosses_a_ws_link`). Turned red by an open that drops the endpoint it cannot
    /// carry and goes on.
    #[cfg(not(feature = "transport_ws"))]
    #[test]
    fn a_build_without_ws_refuses_a_ws_endpoint() {
        refused(&format!("ws/127.0.0.1:{}", free_port()));
    }

    /// A client reaches a peer's `unixpipe/` listener over a pair of named FIFOs of its own, and
    /// its put arrives at the peer's subscriber. Turned red by links made without the host's FIFOs
    /// (`made`'s `with_unixpipe`), where no link carries the scheme.
    #[cfg(all(
        feature = "transport_unixpipe",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    #[test]
    fn a_put_crosses_a_unixpipe_link() {
        control();
        let base = std::env::temp_dir().join(format!("wz-zenoh-coop-pipe-{}", std::process::id()));
        let pipe = format!("unixpipe/{}", base.display());
        carries(&pipe, &pipe);
    }

    /// A peer's `unixpipe/` listener makes its request FIFO owner only where neither the document
    /// nor the locator states a mode (the CONTROL), with the mode the document states for every
    /// unixpipe link (`transport/link/unixpipe/file_access_mask`), and with the locator's own
    /// `file_mask` over the document's, each less the process's umask as every `mkfifo` is.
    /// Turned red by links made without the plan's mode (`made`'s `with_file_mask`), or by the
    /// document's mode laid over the locator's.
    #[cfg(all(feature = "transport_unixpipe", target_os = "linux"))]
    #[test]
    fn a_unixpipe_listener_makes_its_fifo_with_the_documents_mode() {
        use std::os::unix::fs::PermissionsExt;

        let status = std::fs::read_to_string("/proc/self/status").expect("the process's status");
        let umask = status
            .lines()
            .find_map(|line| line.strip_prefix("Umask:"))
            .map(|mask| u32::from_str_radix(mask.trim(), 8).expect("an octal umask"))
            .expect("the kernel states the umask");
        let cases = [
            (None, "", 0o600),
            (Some(416), "", 0o640),
            (Some(416), "#file_mask=511", 0o777),
        ];
        for (n, (stated, suffix, mode)) in cases.into_iter().enumerate() {
            let base = std::env::temp_dir()
                .join(format!("wz-zenoh-coop-mask-{}-{n}", std::process::id()))
                .display()
                .to_string();
            let section = stated.map_or(String::new(), |mask: u32| {
                format!(", transport: {{ link: {{ unixpipe: {{ file_access_mask: {mask} }} }} }}")
            });
            let config = Config::from_json5(&format!(
                r#"{{ mode: "peer",
                      listen: {{ endpoints: ["unixpipe/{base}{suffix}"] }},
                      scouting: {{ multicast: {{ enabled: false }} }}{section} }}"#
            ))
            .expect("a configuration zenoh reads");
            let _peer = opened(config, "the listening peer opens");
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
        }
    }

    /// A build that opens no named FIFO refuses a `unixpipe/` endpoint. Turned red by an open that
    /// drops the endpoint it cannot carry and goes on.
    #[cfg(not(all(
        feature = "transport_unixpipe",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    )))]
    #[test]
    fn a_build_without_unixpipe_refuses_a_unixpipe_endpoint() {
        refused("unixpipe//tmp/wz-zenoh-coop-no-pipe");
    }

    /// A client reaches a peer over a serial wire, the peer listening on one end's tty and the
    /// client dialling the other's, and its put arrives at the peer's subscriber; a listener on a
    /// path that is no tty opens no line and its open is refused. Turned red by links made without
    /// the host's serial lines (`made`'s `with_serial`), where no link carries the scheme.
    #[cfg(all(feature = "transport_serial", target_os = "linux"))]
    #[test]
    fn a_put_crosses_a_serial_wire() {
        control();
        let (_wire, listened, dialled) = super::serial_wire::Wire::new();
        carries(
            &format!("serial/{listened}#baudrate=115200"),
            &format!("serial/{dialled}#baudrate=115200"),
        );
        let none = opened_within(node("peer", "\"serial//dev/null#baudrate=115200\"", ""))
            .expect("the open on what is no tty ends");
        assert!(none.is_err(), "a line opened on what is no tty");
    }

    /// A build without the host's serial lines refuses a `serial/` endpoint at a tty a build with
    /// them carries a put over (`a_put_crosses_a_serial_wire`). Turned red by an open that drops
    /// the endpoint it cannot carry and goes on.
    #[cfg(all(not(feature = "transport_serial"), target_os = "linux"))]
    #[test]
    fn a_build_without_serial_refuses_a_serial_endpoint() {
        let (_wire, end, _) = super::serial_wire::Wire::new();
        refused(&format!("serial/{end}#baudrate=115200"));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod serial_wire;

#[cfg(all(test, any(feature = "transport_tls", feature = "transport_quic")))]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use rcgen::{
        BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair,
        KeyUsagePurpose, SanType,
    };
    use zenoh_core::Wait;

    use super::support::{free_port, opened_within, put_reaches};
    use crate::api::config::Config;

    /// The PEM files of a root and of the chain and key of a server it issued for 127.0.0.1, in a
    /// directory of their own that goes with the value.
    struct Material(PathBuf);

    impl Material {
        fn issued(name: &str) -> Self {
            let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
            let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
            let ca = params.self_signed(&ca_key).expect("a root");
            let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
            let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
            params
                .subject_alt_names
                .push(SanType::IpAddress(std::net::Ipv4Addr::LOCALHOST.into()));
            params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
            let chain = params.signed_by(&key, &ca, &ca_key).expect("a server");
            let dir = std::env::temp_dir()
                .join(format!("wz-zenoh-coop-links-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("a directory of the test's");
            for (file, pem) in [
                ("root.pem", ca.pem()),
                ("chain.pem", chain.pem()),
                ("key.pem", key.serialize_pem()),
            ] {
                std::fs::write(dir.join(file), pem).expect("the PEM is written");
            }
            Self(dir)
        }

        fn path(&self, file: &str) -> String {
            self.0.join(file).display().to_string()
        }
    }

    impl Drop for Material {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A peer that looks for nobody, listening on `listen` and dialling `connect`, under the
    /// `transport/link/tls` keys `tls` states.
    fn peer(listen: &str, connect: &str, tls: &str) -> Config {
        node("peer", listen, connect, tls)
    }

    /// A node of `mode` that looks for nobody, as [`peer`] is.
    fn node(mode: &str, listen: &str, connect: &str, tls: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ mode: "{mode}",
                  listen: {{ endpoints: [{listen}] }},
                  connect: {{ endpoints: [{connect}] }},
                  scouting: {{ multicast: {{ enabled: false }} }},
                  transport: {{ link: {{ tls: {{ {tls} }} }} }} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    /// The keys of `material` a listener presents and a dial verifies by.
    fn whole(material: &Material) -> String {
        format!(
            r#"root_ca_certificate: "{}", listen_certificate: "{}", listen_private_key: "{}""#,
            material.path("root.pem"),
            material.path("chain.pem"),
            material.path("key.pem"),
        )
    }

    /// The ids `session` sees as peers, once it sees one or after five seconds.
    fn peers_of(session: &crate::Session) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let peers: Vec<String> = session
                .info()
                .peers_zid()
                .wait()
                .map(|zid| zid.to_string())
                .collect();
            if !peers.is_empty() || Instant::now() > deadline {
                return peers;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The replies a get from `from` is handed by a queryable of `to` that answers `answer`,
    /// asked again until one arrives or five seconds pass. Each get waits out the rest of the five
    /// seconds, so a loaded host that answers late is still read as answering; one that ends on an
    /// error (its own timeout) is asked again, and the last error is what a get that never
    /// answered returns, so the failure names it.
    fn get_answers(
        from: &crate::Session,
        to: &crate::Session,
        answer: &'static str,
    ) -> Vec<String> {
        let key = "lab/coop/links/get";
        let _queryable = to
            .declare_queryable(key)
            .callback(move |query| {
                let key = query.key_expr().clone();
                query.reply(key, answer).wait().expect("replies");
            })
            .wait()
            .expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut last_error = None;
        loop {
            let mut answered = Vec::new();
            for reply in from
                .get(key)
                .timeout(deadline.saturating_duration_since(Instant::now()))
                .wait()
                .expect("asks")
                .iter()
            {
                match reply.result() {
                    Ok(sample) => answered
                        .push(String::from_utf8_lossy(&sample.payload().to_bytes()).into_owned()),
                    Err(error) => {
                        last_error = Some(format!(
                            "an error: {}",
                            String::from_utf8_lossy(&error.payload().to_bytes())
                        ))
                    }
                }
            }
            if !answered.is_empty() {
                return answered;
            }
            if Instant::now() > deadline {
                return last_error.into_iter().collect();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Two sessions over `scheme`'s link of the loopback, each under the whole of `material`,
    /// see each other by the ids they opened with, carry a put and a get between them, and close.
    fn meet_and_carry_over(scheme: &str, material: &Material) {
        let endpoint = format!(r#""{scheme}/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, "", &whole(material)))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &endpoint, &whole(material)))
            .wait()
            .expect("the dialling peer opens");
        assert_eq!(peers_of(&dialler), vec![listener.zid().to_string()]);
        assert_eq!(peers_of(&listener), vec![dialler.zid().to_string()]);
        let payload = format!("over {scheme}");
        assert_eq!(
            put_reaches(&dialler, &listener, &payload).as_deref(),
            Some(payload.as_str())
        );
        assert_eq!(get_answers(&dialler, &listener, "answered"), ["answered"]);
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
    }

    /// A `tls/` listener presents the chain the document names and a dial verifies it by the
    /// root it names, so the two sessions meet over the secure channel and a put and a get pass;
    /// first over `tcp/` under the same document, the control that needs no channel. Turned red
    /// by links made without the secure channel (`made`'s `with_tls`), or one made of no
    /// material.
    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_put_and_a_get_pass_over_a_tls_link_of_the_documents_material() {
        let material = Material::issued("tls");
        meet_and_carry_over("tcp", &material);
        meet_and_carry_over("tls", &material);
    }

    /// A `tls/` endpoint whose `#` config states material of its own is made of it, laid over the
    /// document's as zenoh lays an endpoint's keys over its link's
    /// (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `config.extend_from_iter(endpoint.config().iter());`): the listener presents the chain its
    /// endpoint names and the dial verifies it by the root its endpoint names, each over a
    /// document that names another issuer's, so the two meet only where each endpoint's own
    /// material wins. Turned red by an open that refuses the keys (`crate::endpoint_tails`), or
    /// links made of the document's material alone.
    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_tls_link_is_made_of_the_material_its_endpoint_states() {
        let own = Material::issued("endpoint-own");
        let other = Material::issued("endpoint-other");
        let port = free_port();
        let listen = format!(
            r#""tls/127.0.0.1:{port}#listen_certificate_file={};listen_private_key_file={}""#,
            own.path("chain.pem"),
            own.path("key.pem"),
        );
        let connect = format!(
            r#""tls/127.0.0.1:{port}#root_ca_certificate_file={}""#,
            own.path("root.pem"),
        );
        let listener = crate::open(peer(&listen, "", &whole(&other)))
            .wait()
            .expect("the listening peer opens");
        let dialler = crate::open(peer("", &connect, &whole(&other)))
            .wait()
            .expect("the dialling peer opens");
        assert_eq!(peers_of(&dialler), vec![listener.zid().to_string()]);
        let payload = "over the endpoint's own material";
        assert_eq!(
            put_reaches(&dialler, &listener, payload).as_deref(),
            Some(payload)
        );
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
    }

    /// The same over a `quic/` link, whose TLS is made of the one `transport/link/tls` block.
    /// Turned red by links made without the QUIC connections beside them (`made`'s
    /// `with_quic`), or a QUIC TLS made of no material.
    #[cfg(feature = "transport_quic")]
    #[test]
    fn a_put_and_a_get_pass_over_a_quic_link_of_the_documents_material() {
        let material = Material::issued("quic");
        meet_and_carry_over("tcp", &material);
        meet_and_carry_over("quic", &material);
    }

    /// A put and every get pass a router between two clients whose links share its port's one
    /// socket, over `udp/` and over `quic/`, as they do over `tcp/`.
    #[cfg(feature = "transport_quic")]
    #[test]
    fn a_put_and_each_get_pass_a_router_whose_port_is_one_socket() {
        let material = Material::issued("quic-router");
        for scheme in ["tcp", "udp", "quic"] {
            let endpoint = format!(r#""{scheme}/127.0.0.1:{}""#, free_port());
            // No keep-alive falls inside a get's five seconds, so input that only a later wake of
            // the link would find is not read by one.
            let opened = |mode: &str, listen: &str, connect: &str| {
                let mut config = node(mode, listen, connect, &whole(&material));
                config
                    .insert_json5("transport/link/tx/lease", "120000")
                    .expect("a lease");
                crate::open(config).wait().expect("opens")
            };
            let router = opened("router", &endpoint, "");
            let asking = opened("client", "", &endpoint);
            let answering = opened("client", "", &endpoint);
            let payload = format!("over {scheme}");
            assert_eq!(
                put_reaches(&asking, &answering, &payload).as_deref(),
                Some(payload.as_str())
            );
            for n in 0..4 {
                assert_eq!(
                    get_answers(&asking, &answering, "answered"),
                    ["answered"],
                    "get {n} over {scheme}"
                );
            }
            for session in [asking, answering, router] {
                session.close().wait().expect("closes");
            }
        }
    }

    /// Why an open of `config` is refused, failing the test when it opens.
    fn refusal(config: Config) -> String {
        match crate::open(config).wait() {
            Ok(_) => panic!("the open is refused"),
            Err(refused) => refused.to_string(),
        }
    }

    /// A `scheme` listener whose half of the material lacks what upstream's server reads refuses
    /// the open with upstream's sentence, each joined to its reason by `joiner`; the same
    /// listener under the whole material opens first, and the same half beside a `tcp/`
    /// listener alone opens, as upstream reads the half only as it makes a secure listener.
    fn refuses_half_of_a_listener(scheme: &str, upstream: &str, joiner: &str) {
        let material = Material::issued(&format!("{scheme}-half"));
        let port = free_port();
        let endpoint = format!(r#""{scheme}/127.0.0.1:{port}""#);
        crate::open(peer(&endpoint, "", &whole(&material)))
            .wait()
            .expect("the listener under the whole material opens")
            .close()
            .wait()
            .expect("closes");
        let chain_alone = format!(r#"listen_certificate: "{}""#, material.path("chain.pem"));
        crate::open(peer(
            &format!(r#""tcp/127.0.0.1:{}""#, free_port()),
            "",
            &chain_alone,
        ))
        .wait()
        .expect("half the material beside no secure listener opens")
        .close()
        .wait()
        .expect("closes");
        let said = |why: &str| {
            format!("Cannot create a new {upstream} listener on 127.0.0.1:{port}{joiner}{why}")
        };
        let refused = refusal(peer(&endpoint, "", &chain_alone));
        assert!(
            refused.contains(&said("Missing TLS private key.")),
            "{refused}"
        );
        let chain_for_key = format!(
            r#"listen_certificate: "{}", listen_private_key: "{}""#,
            material.path("chain.pem"),
            material.path("chain.pem"),
        );
        let refused = refusal(peer(&endpoint, "", &chain_for_key));
        assert!(
            refused.contains(&said("No private key found for TLS server.")),
            "{refused}"
        );
    }

    /// A listener named by a host is refused at the first address the host resolves the name to,
    /// as upstream names it, and a name that resolves to nothing is refused before the material is
    /// read at all; the same listener at its numeric address is the control. Turned red by a
    /// refusal that names the locator's text (`material`'s `resolved`), or one that reads the
    /// material of a listener whose name does not resolve.
    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_listener_named_by_a_host_is_refused_at_the_address_it_resolves_to() {
        let material = Material::issued("tls-named");
        let chain_alone = format!(r#"listen_certificate: "{}""#, material.path("chain.pem"));
        let port = free_port();
        let refused = refusal(peer(
            &format!(r#""tls/127.0.0.1:{port}""#),
            "",
            &chain_alone,
        ));
        assert!(
            refused.contains(&format!(
                "Cannot create a new TLS listener on 127.0.0.1:{port}. "
            )),
            "CONTROL: {refused}"
        );
        let first = std::net::ToSocketAddrs::to_socket_addrs(&("localhost", port))
            .expect("the host resolves its own name")
            .next()
            .expect("an address");
        let refused = refusal(peer(
            &format!(r#""tls/localhost:{port}""#),
            "",
            &chain_alone,
        ));
        assert!(
            refused.contains(&format!("Cannot create a new TLS listener on {first}. ")),
            "{refused}"
        );
        let refused = refusal(peer(r#""tls/nowhere.invalid:7447""#, "", &chain_alone));
        assert!(
            !refused.contains("Cannot create a new TLS listener"),
            "{refused}"
        );
    }

    /// Turned red by a refusal in wz's words where upstream's TLS listener says its own
    /// (`material`), or by half a listener's material refused where no `tls/` listener reads
    /// it.
    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_tls_listener_of_half_its_material_refuses_in_upstreams_words() {
        refuses_half_of_a_listener("tls", "TLS", ". ");
    }

    /// Turned red as the TLS one is, for a `quic/` listener, whose sentence joins by a colon.
    #[cfg(feature = "transport_quic")]
    #[test]
    fn a_quic_listener_of_half_its_material_refuses_in_upstreams_words() {
        refuses_half_of_a_listener("quic", "QUIC", ": ");
    }

    /// A client that dials a `scheme` listener whose chain another root issued is refused as
    /// upstream's client is when no endpoint answers; the same client trusting the listener's root
    /// opens first. Turned red by a dial that does not verify the chain by the document's root.
    fn a_dial_trusting_another_root_is_refused(scheme: &str) {
        let material = Material::issued(&format!("{scheme}-server"));
        let other = Material::issued(&format!("{scheme}-other"));
        let endpoint = format!(r#""{scheme}/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, "", &whole(&material)))
            .wait()
            .expect("the listening peer opens");
        let trusting = |root: &Material| {
            let root = format!(r#"root_ca_certificate: "{}""#, root.path("root.pem"));
            node("client", "", &endpoint, &root)
        };
        crate::open(trusting(&material))
            .wait()
            .expect("a client trusting the listener's root opens")
            .close()
            .wait()
            .expect("closes");
        let refused = refusal(trusting(&other));
        assert!(
            refused.starts_with("Unable to connect to any of"),
            "{refused}"
        );
        listener.close().wait().expect("closes");
    }

    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_tls_dial_trusting_another_root_is_refused() {
        a_dial_trusting_another_root_is_refused("tls");
    }

    #[cfg(feature = "transport_quic")]
    #[test]
    fn a_quic_dial_trusting_another_root_is_refused() {
        a_dial_trusting_another_root_is_refused("quic");
    }

    /// Roots of no certificate made into the secure channel, as a roots file that holds nothing is
    /// read at the link, make a dial that verifies by the public authorities alone, as zenoh's
    /// does, unless the session refuses such roots (`tls-empty-roots-refused`); roots read whole
    /// make it (the CONTROL). Turned red by the dial's roots read as a listener's
    /// (`HostTls::dial_of` asking `HostChannel::roots`), or a refusal that ignores the policy.
    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_secure_channel_of_roots_that_hold_nothing_dials_by_the_public_authorities() {
        use wz_platform::tls_material::CapiTlsConfig;

        let material = Material::issued("empty-roots");
        let root = std::fs::read(material.path("root.pem")).expect("the root's PEM");
        let rooted = CapiTlsConfig {
            root_ca_pem: Some(root),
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

    /// The text the host gives for a read of `path` that fails.
    fn host_words(path: &str) -> String {
        std::fs::read(path)
            .expect_err("the file is not there")
            .to_string()
    }

    /// Read at the link, as the zenoh preset reads it, a `scheme` listener whose key file is not
    /// there refuses the open in upstream's words with what reading it answered, and one whose
    /// chain does not parse in upstream's words of it, at the address it is named by; the same
    /// listener of the whole material opens first. Turned red by a key file read at the open in
    /// wz's words, or a chain's PEM error said in the PEM reader's own (`in_upstreams_words`).
    fn refuses_a_listener_of_material_it_reads_at_the_link(
        scheme: &str,
        upstream: &str,
        joiner: &str,
    ) {
        let material = Material::issued(&format!("{scheme}-at-link"));
        let port = free_port();
        let endpoint = format!(r#""{scheme}/127.0.0.1:{port}""#);
        crate::open(peer(&endpoint, "", &whole(&material)))
            .wait()
            .expect("CONTROL: the listener of the whole material opens")
            .close()
            .wait()
            .expect("closes");
        let said = |why: &str| {
            format!("Cannot create a new {upstream} listener on 127.0.0.1:{port}{joiner}{why}")
        };
        let no_key = material.path("no-such-key.pem");
        let key_missing = format!(
            r#"listen_certificate: "{}", listen_private_key: "{no_key}""#,
            material.path("chain.pem"),
        );
        let refused = refusal(peer(&endpoint, "", &key_missing));
        assert!(
            refused.contains(&said(&format!(
                "Invalid TLS private key file: {}",
                host_words(&no_key)
            ))),
            "{refused}"
        );
        let chain = std::fs::read_to_string(material.path("chain.pem")).expect("the chain");
        let cut = &chain[..chain.rfind("-----END").expect("an end marker")];
        std::fs::write(material.path("cut.pem"), cut).expect("the cut chain is written");
        let cut_chain = format!(
            r#"listen_certificate: "{}", listen_private_key: "{}""#,
            material.path("cut.pem"),
            material.path("key.pem"),
        );
        let refused = refusal(peer(&endpoint, "", &cut_chain));
        assert!(
            refused.contains(&said(
                r#"Error processing server certificate: section end "CERTIFICATE" missing."#
            )),
            "{refused}"
        );
    }

    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_tls_listener_of_material_read_at_the_link_refuses_in_upstreams_words() {
        refuses_a_listener_of_material_it_reads_at_the_link("tls", "TLS", ". ");
    }

    #[cfg(feature = "transport_quic")]
    #[test]
    fn a_quic_listener_of_material_read_at_the_link_refuses_in_upstreams_words() {
        refuses_a_listener_of_material_it_reads_at_the_link("quic", "QUIC", ": ");
    }

    /// Read at the link, a peer whose root file is not there opens, as upstream's peer does, and
    /// its `scheme` dial is refused, never made of the public roots in its place: it meets no peer,
    /// and a client of the same root is refused as upstream's client is when no endpoint answers;
    /// a peer of the listener's root meets it first (the control). Turned red by a root file read
    /// at the open (`tls_of` under `tls-material-at-link`), a dial made without its roots
    /// (`Material::dials`), or a peer's open that waits on a dial it does not reach (`engine-coop`
    /// without `wz-capi-coop/listen-in-background`).
    fn a_dial_whose_root_file_is_not_there_is_refused_and_the_peer_opens(scheme: &str) {
        let material = Material::issued(&format!("{scheme}-no-root"));
        let endpoint = format!(r#""{scheme}/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, "", &whole(&material)))
            .wait()
            .expect("the listening peer opens");
        let rooted = format!(r#"root_ca_certificate: "{}""#, material.path("root.pem"));
        let control = crate::open(peer("", &endpoint, &rooted))
            .wait()
            .expect("CONTROL: a peer of the listener's root opens");
        assert_eq!(
            peers_of(&control),
            vec![listener.zid().to_string()],
            "CONTROL"
        );
        control.close().wait().expect("closes");
        let no_root = format!(
            r#"root_ca_certificate: "{}""#,
            material.path("no-such-root.pem")
        );
        let unrooted = opened_within(peer("", &endpoint, &no_root))
            .expect("its open does not wait on the dial it cannot make")
            .expect("a peer whose root file is not there opens");
        assert!(peers_of(&unrooted).is_empty());
        unrooted.close().wait().expect("closes");
        let refused = refusal(node("client", "", &endpoint, &no_root));
        assert!(
            refused.starts_with("Unable to connect to any of"),
            "{refused}"
        );
        listener.close().wait().expect("closes");
    }

    #[cfg(feature = "transport_tls")]
    #[test]
    fn a_tls_dial_whose_root_file_is_not_there_is_refused_and_the_peer_opens() {
        a_dial_whose_root_file_is_not_there_is_refused_and_the_peer_opens("tls");
    }

    #[cfg(feature = "transport_quic")]
    #[test]
    fn a_quic_dial_whose_root_file_is_not_there_is_refused_and_the_peer_opens() {
        a_dial_whose_root_file_is_not_there_is_refused_and_the_peer_opens("quic");
    }
}

/// The links of the families beside IP's on a POSIX host: a put crosses a `unixsock-stream/`
/// link where the build has it, and a `vsock/` one on Linux where it has that; a build without
/// one refuses its endpoint by the scheme, to listen on and to dial alike.
#[cfg(all(test, unix))]
mod family_tests {
    use zenoh_core::Wait;

    use crate::api::config::Config;

    /// A node of `mode` that looks for nobody, listening on `listen` and dialling `connect`.
    fn node(mode: &str, listen: &str, connect: &str) -> Config {
        Config::from_json5(&format!(
            r#"{{ mode: "{mode}",
                  listen: {{ endpoints: [{listen}] }},
                  connect: {{ endpoints: [{connect}] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration zenoh reads")
    }

    /// A Unix-domain socket path of this test process alone, short enough for the kernel's address.
    fn socket_path(tag: &str) -> String {
        format!("/tmp/wz-zc-{}-{tag}.sock", std::process::id())
    }

    /// Whether what `from` puts on `key` reaches a subscriber of `to` whole, put again until it
    /// arrives or five seconds pass: the subscriber's declaration crosses the link first.
    #[cfg(any(
        feature = "transport_unixsock-stream",
        all(feature = "transport_vsock", target_os = "linux")
    ))]
    fn crosses(from: &crate::Session, to: &crate::Session, key: &str) -> bool {
        use std::time::{Duration, Instant};

        let (sender, received) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let _subscriber = to
            .declare_subscriber(key)
            .callback(move |sample| {
                let payload = sample.payload().to_bytes();
                let _ = sender
                    .lock()
                    .unwrap()
                    .send(String::from_utf8_lossy(&payload).into_owned());
            })
            .wait()
            .expect("declares");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            from.put(key, "over the family").wait().expect("puts");
            if let Ok(payload) = received.recv_timeout(Duration::from_millis(100)) {
                return payload == "over the family";
            }
        }
        false
    }

    /// A peer that listens on `endpoint` and a client that dials it open, and a put crosses the
    /// link between them each way.
    #[cfg(any(
        feature = "transport_unixsock-stream",
        all(feature = "transport_vsock", target_os = "linux")
    ))]
    fn a_put_crosses_each_way(endpoint: &str) {
        let listener = crate::open(node("peer", endpoint, ""))
            .wait()
            .unwrap_or_else(|refused| panic!("the peer listens on {endpoint}: {refused}"));
        let dialler = crate::open(node("client", "", endpoint))
            .wait()
            .unwrap_or_else(|refused| {
                panic!("the client reaches the peer over {endpoint}: {refused}")
            });
        assert!(
            crosses(&dialler, &listener, "lab/coop/family/in"),
            "the client's put reached the peer over {endpoint}"
        );
        assert!(
            crosses(&listener, &dialler, "lab/coop/family/out"),
            "the peer's put reached the client over {endpoint}"
        );
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");
    }

    /// Whether `endpoint` is refused at the open, to listen on and to dial alike.
    #[cfg(any(
        not(feature = "transport_unixsock-stream"),
        all(not(feature = "transport_vsock"), target_os = "linux")
    ))]
    fn refused_to_listen_and_dial(endpoint: &str) {
        assert!(
            crate::open(node("peer", endpoint, "")).wait().is_err(),
            "a peer listening on {endpoint} is refused"
        );
        assert!(
            crate::open(node("client", "", endpoint)).wait().is_err(),
            "a client dialling {endpoint} is refused"
        );
    }

    /// Turned red by links without the Unix-domain stream links beside them, which refuse the
    /// endpoint by its scheme, or by a listener whose socket file the client cannot reach.
    #[cfg(feature = "transport_unixsock-stream")]
    #[test]
    fn a_put_crosses_a_unixsock_stream_link_each_way() {
        let path = socket_path("crosses");
        a_put_crosses_each_way(&format!(r#""unixsock-stream/{path}""#));
        let _ = std::fs::remove_file(format!("{path}.lock"));
    }

    /// The CONTROL is the build with the link (`a_put_crosses_a_unixsock_stream_link_each_way`).
    /// Turned red by a build that binds the path without the feature, or opens a session that
    /// listens on nothing in its place.
    #[cfg(not(feature = "transport_unixsock-stream"))]
    #[test]
    fn a_build_without_unixsock_refuses_a_unixsock_stream_endpoint() {
        let path = socket_path("refused");
        refused_to_listen_and_dial(&format!(r#""unixsock-stream/{path}""#));
        assert!(
            std::fs::symlink_metadata(&path).is_err(),
            "no listener bound {path}"
        );
    }

    /// A vsock port of this test process alone, on the machine's own context.
    #[cfg(target_os = "linux")]
    fn vsock_endpoint() -> String {
        format!(
            r#""vsock/VMADDR_CID_LOCAL:{}""#,
            41_000 + std::process::id() % 20_000
        )
    }

    /// It runs over the kernel's loopback transport (`vsock_loopback`), without which the peer's
    /// open fails by its name. Turned red by links without the vsock links beside them, which
    /// refuse the endpoint by its scheme.
    #[cfg(all(feature = "transport_vsock", target_os = "linux"))]
    #[test]
    fn a_put_crosses_a_vsock_link_each_way() {
        a_put_crosses_each_way(&vsock_endpoint());
    }

    /// The CONTROL is the build with the link (`a_put_crosses_a_vsock_link_each_way`). Turned red
    /// by a build that opens a session over the endpoint without the feature.
    #[cfg(all(not(feature = "transport_vsock"), target_os = "linux"))]
    #[test]
    fn a_build_without_vsock_refuses_a_vsock_endpoint() {
        refused_to_listen_and_dial(&vsock_endpoint());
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
