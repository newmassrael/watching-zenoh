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
use std::borrow::Cow;

#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_capi_coop::tls::{HostTlsError, MaterialCause, MaterialError, MaterialPart, PemError};
use wz_open_plan::open_plan::OpenPlan;
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_open_plan::open_plan::{TlsFileUnread, TlsUnread};
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
use wz_platform::tls_material::CapiTlsConfig;
use zenoh_result::ZResult;

use super::host;

// How the host opens the connections a secure channel runs over.
#[cfg(all(feature = "transport_tls", not(windows)))]
use wz_runtime_posix::stream::PosixTcpDial as TcpDial;
#[cfg(all(feature = "transport_tls", windows))]
use wz_runtime_posix::windows::stream::WindowsTcpDial as TcpDial;

// The datagram sockets the host's QUIC connections run over.
#[cfg(all(feature = "transport_quic", not(windows)))]
use wz_runtime_posix::net::PosixUdpSocket as Udp;
#[cfg(all(feature = "transport_quic", windows))]
use wz_runtime_posix::windows::net::WindowsUdpSocket as Udp;

// The WebSocket links the host lays over its TCP connections.
#[cfg(all(feature = "transport_ws", windows))]
use wz_runtime_posix::windows::ws::{WindowsWsLinks as HostWs, WindowsWsOpen as HostWsOpen};
#[cfg(all(feature = "transport_ws", not(windows)))]
use wz_runtime_posix::ws::{PosixWsLinks as HostWs, PosixWsOpen as HostWsOpen};

/// The secure channel of the host's `tls/` links: rustls's, whose refusals of the material say
/// which PEM made nothing and why, as upstream's words of them need.
#[cfg(feature = "transport_tls")]
type SecureChannel = wz_capi_coop::tls::HostTls<TcpDial, host::Clock, wz_capi_coop::tls::RustlsTls>;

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
    wz_runtime_posix::sock_stream::PosixSockStream,
>;
#[cfg(all(
    not(any(
        all(feature = "transport_unixsock-stream", not(windows)),
        all(feature = "transport_vsock", target_os = "linux")
    )),
    any(
        feature = "transport_serial",
        all(
            feature = "transport_unixpipe",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        ),
        feature = "transport_quic",
        all(feature = "transport_unixsock-stream", not(windows)),
        all(feature = "transport_vsock", target_os = "linux")
    )
))]
type FamilyPlace = <Secured as wz_capi_coop::ComposedLinks>::Place;

/// [`FamilyPlace`], and the line a `serial/` link holds beside it where the build has serial
/// links. A `ws/` link runs over the host's own TCP stream, so it adds no place.
#[cfg(feature = "transport_serial")]
type TtyPlace = wz_capi_coop::host_serial::SerialPlace<FamilyPlace>;
#[cfg(all(
    not(feature = "transport_serial"),
    any(
        feature = "transport_serial",
        all(
            feature = "transport_unixpipe",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        ),
        feature = "transport_quic",
        all(feature = "transport_unixsock-stream", not(windows)),
        all(feature = "transport_vsock", target_os = "linux")
    )
))]
type TtyPlace = FamilyPlace;

/// [`TtyPlace`], and the two FIFOs a `unixpipe/` link holds beside it where the build opens them.
#[cfg(all(
    feature = "transport_unixpipe",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
type PipePlace = wz_capi_coop::host_unixpipe::PipePlace<TtyPlace>;
#[cfg(all(
    not(all(
        feature = "transport_unixpipe",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    )),
    any(
        feature = "transport_serial",
        all(
            feature = "transport_unixpipe",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        ),
        feature = "transport_quic",
        all(feature = "transport_unixsock-stream", not(windows)),
        all(feature = "transport_vsock", target_os = "linux")
    )
))]
type PipePlace = TtyPlace;

/// [`PipePlace`], and the QUIC connection a `quic/` link holds beside it where the build has QUIC
/// links: every stream the stacks wrapping [`Secured`] place, so a link of any of them is one
/// body.
#[cfg(feature = "transport_quic")]
type Place = wz_capi_coop::OneOf<PipePlace, wz_capi_coop::quic::QuicConnection<Udp>>;
#[cfg(all(
    not(feature = "transport_quic"),
    any(
        feature = "transport_serial",
        all(
            feature = "transport_unixpipe",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        ),
        feature = "transport_quic",
        all(feature = "transport_unixsock-stream", not(windows)),
        all(feature = "transport_vsock", target_os = "linux")
    )
))]
type Place = PipePlace;

/// [`Secured`] holding their sockets in [`Place`] where a stack wraps them, which they place for
/// the links beside them.
#[cfg(any(
    feature = "transport_serial",
    all(
        feature = "transport_unixpipe",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ),
    feature = "transport_quic",
    all(feature = "transport_unixsock-stream", not(windows)),
    all(feature = "transport_vsock", target_os = "linux")
))]
type Placed = <Secured as wz_capi_coop::ComposedLinks>::PlacedIn<Place>;
#[cfg(not(any(
    feature = "transport_serial",
    all(
        feature = "transport_unixpipe",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ),
    feature = "transport_quic",
    all(feature = "transport_unixsock-stream", not(windows)),
    all(feature = "transport_vsock", target_os = "linux")
)))]
type Placed = Secured;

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

/// The links a session opens over: [`Pipe`], and the host's QUIC connections beside them where
/// the build has them.
#[cfg(feature = "transport_quic")]
pub(super) type Links = wz_capi_coop::quic::WithQuic<Pipe, Udp>;
#[cfg(not(feature = "transport_quic"))]
pub(super) type Links = Pipe;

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
/// ([`listener_refused`]); otherwise the material is read whole and any of it that cannot make a
/// channel refuses the open.
///
/// A `ws/` listener answers as many opening requests at once as the session admits handshakes
/// (`transport/unicast/accept_pending`), read as the open's config reads it.
pub(super) fn made(plan: &OpenPlan, clock: &host::Clock) -> ZResult<Links> {
    let links = host::links(&plan.session_policy, plan.link_socket_buffers.tcp());
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let material = material(plan)?;
    #[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
    let at_link = plan.session_policy.tls_material_at_link();
    #[cfg(feature = "transport_tls")]
    let links = {
        let timeout_ms = plan.accept.timeout_ms;
        let made = if at_link {
            SecureChannel::from_config_at_link(
                TcpDial::of_layer(plan.link_socket_buffers.tls()),
                &material.tls,
                timeout_ms,
                clock,
                material.dials,
            )
        } else {
            SecureChannel::from_config(
                TcpDial::of_layer(plan.link_socket_buffers.tls()),
                &material.tls,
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
    #[cfg(any(
        feature = "transport_serial",
        all(
            feature = "transport_unixpipe",
            any(target_os = "linux", target_os = "android", target_os = "macos")
        ),
        feature = "transport_quic",
        all(feature = "transport_unixsock-stream", not(windows)),
        all(feature = "transport_vsock", target_os = "linux")
    ))]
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
    let links: Net = HostWs::<()>::new((), HostWsOpen, handshakes(plan)?)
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
    let links: Links =
        wz_capi_coop::quic::with_quic::<Pipe, Udp>(links, (), quic_tls).waited_by_owner();
    #[cfg(not(feature = "transport_tls"))]
    let _ = clock;
    #[cfg(not(any(feature = "transport_tls", feature = "transport_quic")))]
    let _ = plan;
    Ok(links)
}

/// The opening requests a `ws/` listener of a session of `plan` answers at once: the pending
/// handshakes the session admits, which its open's config holds too.
#[cfg(feature = "transport_ws")]
fn handshakes(plan: &OpenPlan) -> ZResult<usize> {
    wz_capi_coop::open_plan::accept_pending_of(plan)
        .map_err(|refused| zerror!("this configuration cannot be opened: {refused:?}").into())
}

/// The scheme of a listener the secure links carry.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Secure {
    #[cfg(feature = "transport_tls")]
    Tls,
    #[cfg(feature = "transport_quic")]
    Quic,
}

/// The scheme and the address of `endpoint` when it is a listener this build's secure links
/// carry: the address as the locator states it, before its metadata and its configuration.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn secure_listener(endpoint: &str) -> Option<(Secure, &str)> {
    let (scheme, rest) = endpoint.split_once('/')?;
    let secure = match scheme {
        #[cfg(feature = "transport_tls")]
        "tls" => Secure::Tls,
        #[cfg(feature = "transport_quic")]
        "quic" => Secure::Quic,
        _ => return None,
    };
    let address = rest.split(['?', '#']).next().unwrap_or(rest);
    Some((secure, address))
}

/// What a session's secure links are made of ([`material`]).
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
struct Material<'a> {
    /// The certificate material.
    tls: Cow<'a, CapiTlsConfig>,
    /// Whether a dial may be made of it: `false` where a file of the dial's half could not be read
    /// (`tls-material-at-link`), so each secure dial is refused, never made of the public roots
    /// in place of the roots that could not be read; and where its roots file holds nothing and
    /// the session refuses such roots (`tls-empty-roots-refused`).
    dials: bool,
    /// The first secure listener the plan states, and the address upstream names it by, which a
    /// listener's half that cannot be made refuses the open at.
    listener: Option<(Secure, std::net::SocketAddr)>,
}

/// The material a session's secure links are made of: the plan's, where the plan states a
/// `tls/` or `quic/` listener; and without the listener's half where it states none, which
/// upstream reads only as it makes such a listener, so a session that states half a listener's
/// material and listens on no secure port opens, as upstream's does. A stated listener whose half
/// lacks what upstream's server reads, or whose file the open left unread, refuses the open in
/// upstream's words at the first such listener ([`listener_refused`]). A file of the dial's half
/// left unread leaves the dial unmade ([`Material::dials`]); a certificate or roots file that
/// holds nothing is the PEM of no certificate, as upstream reads an empty file, which a dial takes
/// for the public authorities alone unless the session refuses such roots
/// (`CapiTlsConfig::refuse_empty_roots`, the `tls-empty-roots-refused` policy).
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn material(plan: &OpenPlan) -> ZResult<Material<'_>> {
    material_of(&plan.tls, &plan.tls_unread, &plan.listen)
}

/// [`material`] of the plan's certificate material `stated`, the files of it the open left
/// `unread`, and the endpoints it `listen`s on.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn material_of<'a>(
    stated: &'a CapiTlsConfig,
    unread: &TlsUnread,
    listen: &[String],
) -> ZResult<Material<'a>> {
    let mutual = stated.require_client_auth;
    let empty = Some(TlsFileUnread::Empty);
    let roots_read = match &unread.root_ca_certificate {
        None => true,
        Some(TlsFileUnread::Empty) => !stated.refuse_empty_roots,
        Some(TlsFileUnread::Failed(_)) => false,
    };
    let dials = roots_read
        && !(mutual
            && (unread.connect_certificate.is_some() || unread.connect_private_key.is_some()));
    let read_empty = |pem: &Option<Vec<u8>>, kept: &Option<TlsFileUnread>| {
        if *kept == empty {
            Some(Vec::new())
        } else {
            pem.clone()
        }
    };
    let Some((secure, address)) = listen.iter().find_map(|at| secure_listener(at)) else {
        return Ok(Material {
            tls: Cow::Owned(CapiTlsConfig {
                listen_cert_pem: None,
                listen_key_pem: None,
                root_ca_pem: read_empty(&stated.root_ca_pem, &unread.root_ca_certificate),
                ..stated.clone()
            }),
            dials,
            listener: None,
        });
    };
    let addr = resolved(secure, address)?;
    if let Some(why) = listen_half_refused(stated, unread) {
        return Err(listener_refused(secure, addr, &why));
    }
    let tls = if unread.listen_certificate == empty || unread.root_ca_certificate == empty {
        Cow::Owned(CapiTlsConfig {
            listen_cert_pem: read_empty(&stated.listen_cert_pem, &unread.listen_certificate),
            root_ca_pem: read_empty(&stated.root_ca_pem, &unread.root_ca_certificate),
            ..stated.clone()
        })
    } else {
        Cow::Borrowed(stated)
    };
    Ok(Material {
        tls,
        dials,
        listener: Some((secure, addr)),
    })
}

/// The refusal of the `secure` listener at `addr`, for `why`, in upstream's words
/// (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
/// `.map_err(|e| zerror!("Cannot create a new TLS listener on {addr}. {e}"))?;`,
/// `io/zenoh-link-commons/src/quic/unicast.rs` @
/// `.map_err(|e| zerror!("Cannot create a new QUIC listener on {addr}: {e}"))?;`).
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn listener_refused(secure: Secure, addr: std::net::SocketAddr, why: &str) -> zenoh_result::Error {
    match secure {
        #[cfg(feature = "transport_tls")]
        Secure::Tls => zerror!("Cannot create a new TLS listener on {addr}. {why}").into(),
        #[cfg(feature = "transport_quic")]
        Secure::Quic => zerror!("Cannot create a new QUIC listener on {addr}: {why}").into(),
    }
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
    Ok(listener_refused(secure, addr, &why))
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

/// The address upstream names a `secure` listener at `address` by: the first the host resolves it
/// to, which it does before it reads the material, so a name that resolves to nothing refuses in
/// those words first (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
/// `None => bail!("Couldn't resolve TLS locator address: {}", address),`,
/// `io/zenoh-link-commons/src/quic/utils.rs` @
/// `None => bail!("Couldn't resolve QUIC locator address: {}", address),`), and a lookup that fails
/// refuses with the host's own error, as upstream's `?` on it does.
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn resolved(secure: Secure, address: &str) -> ZResult<std::net::SocketAddr> {
    let found = std::net::ToSocketAddrs::to_socket_addrs(address)?.next();
    found.ok_or_else(|| {
        let scheme = match secure {
            #[cfg(feature = "transport_tls")]
            Secure::Tls => "TLS",
            #[cfg(feature = "transport_quic")]
            Secure::Quic => "QUIC",
        };
        zerror!("Couldn't resolve {scheme} locator address: {address}").into()
    })
}

/// Why upstream's server makes no listener of `tls`'s listener half before it parses it, in its
/// words and in the order it reads the half (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
/// `.map_err(|e| zerror!("Invalid TLS private key file: {}", e))?)`,
/// `Err(zerror!("Empty TLS key.").into())`, `Err(zerror!("Missing TLS private key.").into())`,
/// `.map_err(|e| zerror!("Invalid TLS certificate file: {}", e))?);`,
/// `Err(zerror!("Missing tls certificates.").into())`,
/// `|| Err(zerror!("Missing root certificates while mTLS is enabled.")),`): its key, then its
/// chain, each a file the open left unread (`unread`, with what reading it answered) or none,
/// then the roots mutual TLS verifies a client by, a file that could not be opened quoted in the
/// host's words as upstream's `?` on it hands them on. `None` for a half that passes those
/// reads; what its PEM makes is the library's to judge ([`in_upstreams_words`]).
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
fn listen_half_refused(tls: &CapiTlsConfig, unread: &TlsUnread) -> Option<String> {
    match (&unread.listen_private_key, tls.listen_key_pem.as_deref()) {
        (Some(TlsFileUnread::Failed(host)), _) => {
            return Some(format!("Invalid TLS private key file: {host}"))
        }
        (Some(TlsFileUnread::Empty), _) => return Some(String::from("Empty TLS key.")),
        (None, None) => return Some(String::from("Missing TLS private key.")),
        (None, Some(key)) if key.is_empty() => return Some(String::from("Empty TLS key.")),
        (None, Some(_)) => {}
    }
    match (&unread.listen_certificate, &tls.listen_cert_pem) {
        (Some(TlsFileUnread::Failed(host)), _) => {
            return Some(format!("Invalid TLS certificate file: {host}"))
        }
        (None, None) => return Some(String::from("Missing tls certificates.")),
        (Some(TlsFileUnread::Empty), _) | (None, Some(_)) => {}
    }
    if tls.require_client_auth {
        match (&unread.root_ca_certificate, &tls.root_ca_pem) {
            (Some(TlsFileUnread::Failed(host)), _) => return Some(host.clone()),
            (None, None) => {
                return Some(String::from(
                    "Missing root certificates while mTLS is enabled.",
                ))
            }
            (Some(TlsFileUnread::Empty), _) | (None, Some(_)) => {}
        }
    }
    None
}

/// What the tests of the links share: a port to listen on, an open that cannot hang a test, and a
/// put carried from one session to another.
#[cfg(test)]
mod support {
    use std::time::{Duration, Instant};

    use zenoh_core::Wait;

    use crate::api::config::Config;

    /// A loopback port nothing holds for TCP or UDP, below every platform's ephemeral range, each
    /// handed out once, as the tests of a process run side by side.
    pub(super) fn free_port() -> u16 {
        use std::sync::atomic::{AtomicU16, Ordering};

        static HANDED_OUT: AtomicU16 = AtomicU16::new(0);
        let start = 34_000 + (std::process::id() % 2_000) as u16;
        (0..2_000)
            .map(|_| start + HANDED_OUT.fetch_add(1, Ordering::Relaxed) % 2_000)
            .find(|port| {
                std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok()
                    && std::net::UdpSocket::bind(("127.0.0.1", *port)).is_ok()
            })
            .expect("a free port below the ephemeral range")
    }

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

/// The serial wire of `host_link_tests`.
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
    /// asked again until one arrives or five seconds pass.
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
        loop {
            let answered: Vec<String> = from
                .get(key)
                .timeout(Duration::from_secs(1))
                .wait()
                .expect("asks")
                .iter()
                .map(|reply| {
                    let sample = reply.result().expect("a sample");
                    String::from_utf8_lossy(&sample.payload().to_bytes()).into_owned()
                })
                .collect();
            if !answered.is_empty() || Instant::now() > deadline {
                return answered;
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

    /// A listener's half is read in upstream's order and sentences before its PEM is parsed: its
    /// key, then its chain, each a file the open left unread with what reading it answered, a file
    /// that holds nothing, or none, then the roots mutual TLS verifies a client by, a file of them
    /// that could not be opened quoted in the host's words; a half that passes them is left to the
    /// library. Turned red by a reason in another order or words (`listen_half_refused`), or a
    /// dial's roots read as a listener's.
    #[test]
    fn a_listeners_half_is_read_in_upstreams_order() {
        use wz_open_plan::open_plan::{TlsFileUnread, TlsUnread};
        use wz_platform::tls_material::CapiTlsConfig;

        const HOST: &str = "No such file or directory (os error 2)";
        let pem = || Some(b"PEM".to_vec());
        let half = |cert: Option<Vec<u8>>, key: Option<Vec<u8>>| CapiTlsConfig {
            listen_cert_pem: cert,
            listen_key_pem: key,
            ..CapiTlsConfig::default()
        };
        let failed = || Some(TlsFileUnread::Failed(String::from(HOST)));
        let read = TlsUnread::default();
        let refused =
            |tls: &CapiTlsConfig, unread: &TlsUnread| super::listen_half_refused(tls, unread);
        assert_eq!(refused(&half(pem(), pem()), &read), None, "CONTROL");
        assert_eq!(
            refused(&half(None, None), &read).as_deref(),
            Some("Missing TLS private key."),
            "the key is read before the chain"
        );
        assert_eq!(
            refused(&half(None, Some(Vec::new())), &read).as_deref(),
            Some("Empty TLS key.")
        );
        let key_unread = TlsUnread {
            listen_private_key: failed(),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(None, None), &key_unread),
            Some(format!("Invalid TLS private key file: {HOST}"))
        );
        let key_empty = TlsUnread {
            listen_private_key: Some(TlsFileUnread::Empty),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(None, None), &key_empty).as_deref(),
            Some("Empty TLS key.")
        );
        assert_eq!(
            refused(&half(None, pem()), &read).as_deref(),
            Some("Missing tls certificates.")
        );
        let chain_unread = TlsUnread {
            listen_certificate: failed(),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(None, pem()), &chain_unread),
            Some(format!("Invalid TLS certificate file: {HOST}"))
        );
        let chain_empty = TlsUnread {
            listen_certificate: Some(TlsFileUnread::Empty),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(None, pem()), &chain_empty),
            None,
            "a chain of no certificate is the library's to judge"
        );
        let roots_unread = TlsUnread {
            root_ca_certificate: failed(),
            ..TlsUnread::default()
        };
        assert_eq!(
            refused(&half(pem(), pem()), &roots_unread),
            None,
            "a dial's roots are no listener's"
        );
        let mutual = CapiTlsConfig {
            require_client_auth: true,
            ..half(pem(), pem())
        };
        assert_eq!(
            refused(&mutual, &read).as_deref(),
            Some("Missing root certificates while mTLS is enabled.")
        );
        assert_eq!(refused(&mutual, &roots_unread).as_deref(), Some(HOST));
        let rooted = CapiTlsConfig {
            root_ca_pem: pem(),
            ..mutual
        };
        assert_eq!(refused(&rooted, &read), None);
    }

    /// A roots file that holds nothing, read at the link as the zenoh preset reads it, is roots of
    /// no certificate: a dial takes them for the public authorities alone and is made, as zenoh's
    /// is, unless the session refuses such roots (`tls-empty-roots-refused`), where the dial is
    /// left unmade; a roots file that could not be read leaves it unmade either way, and a roots
    /// file read whole makes it (the CONTROL). Made into the secure channel, the dial's roots are
    /// there exactly where the dial is. Turned red by an empty roots file taken for one that could
    /// not be read (`material_of`'s `roots_read`), by a refusal that ignores the policy, or by the
    /// dial's roots read as a listener's (`HostTls::dial_of` asking `HostChannel::roots`).
    #[test]
    fn a_dial_whose_root_file_holds_nothing_trusts_the_public_authorities() {
        use wz_open_plan::open_plan::{TlsFileUnread, TlsUnread};
        use wz_platform::tls_material::CapiTlsConfig;

        let material = Material::issued("empty-roots");
        let root = std::fs::read(material.path("root.pem")).expect("the root's PEM");
        let rooted = CapiTlsConfig {
            root_ca_pem: Some(root),
            ..CapiTlsConfig::default()
        };
        let made = |tls: &CapiTlsConfig, unread: &TlsUnread| {
            let made = super::material_of(tls, unread, &[]).expect("no listener to refuse");
            (made.dials, made.tls.root_ca_pem.clone())
        };
        let (dials, _) = made(&rooted, &TlsUnread::default());
        assert!(dials, "CONTROL: roots read whole make the dial");
        let empty = TlsUnread {
            root_ca_certificate: Some(TlsFileUnread::Empty),
            ..TlsUnread::default()
        };
        let unrooted = CapiTlsConfig::default();
        assert_eq!(made(&unrooted, &empty), (true, Some(Vec::new())));
        let refusing = CapiTlsConfig {
            refuse_empty_roots: true,
            ..CapiTlsConfig::default()
        };
        assert!(!made(&refusing, &empty).0, "the session refuses such roots");
        let failed = TlsUnread {
            root_ca_certificate: Some(TlsFileUnread::Failed(String::from("gone"))),
            ..TlsUnread::default()
        };
        assert!(!made(&unrooted, &failed).0, "roots that could not be read");

        #[cfg(feature = "transport_tls")]
        {
            let channel = |tls: &CapiTlsConfig, dials: bool| {
                super::SecureChannel::from_config_at_link(
                    super::TcpDial,
                    tls,
                    1_000,
                    &super::host::clock(),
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

    /// A listener is a secure one by its scheme alone, and its address is the locator's before
    /// its metadata and its configuration. Turned red by a `tcp/` listener read as a secure one
    /// (`secure_listener`), or an address that keeps what follows it.
    #[test]
    fn a_secure_listener_is_named_by_its_scheme_and_address() {
        assert_eq!(super::secure_listener("tcp/127.0.0.1:7447"), None);
        assert_eq!(super::secure_listener("tls"), None);
        #[cfg(feature = "transport_tls")]
        assert_eq!(
            super::secure_listener("tls/127.0.0.1:7447?iface=lo#rel=1"),
            Some((super::Secure::Tls, "127.0.0.1:7447"))
        );
        #[cfg(not(feature = "transport_tls"))]
        assert_eq!(super::secure_listener("tls/127.0.0.1:7447"), None);
        #[cfg(feature = "transport_quic")]
        assert_eq!(
            super::secure_listener("quic/[::1]:7447#rel=1"),
            Some((super::Secure::Quic, "[::1]:7447"))
        );
        #[cfg(not(feature = "transport_quic"))]
        assert_eq!(super::secure_listener("quic/[::1]:7447"), None);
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
