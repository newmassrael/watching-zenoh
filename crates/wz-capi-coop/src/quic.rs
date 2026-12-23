// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `quic/` link of the cooperative engine on a host: the host's QUIC connections
//! (`wz_link_quic::QuicHost`, quinn-proto over its datagram sockets) under the TLS a C ABI's
//! config states for its `tls/` links, as zenoh feeds one TLS block to both its TLS and its QUIC
//! link. A dial presents and verifies what a `tls/` dial does (`connect_*`, the roots, the
//! public authorities when the config names none) and a listener what a `tls/` listener does
//! (`listen_*`), each in TLS 1.3 alone, the one version QUIC carries.
//!
//! The connections are `std`'s: a build with this links it, and an image has none of it.

use wz_platform::tls_material::CapiTlsConfig;
use wz_tls_rustls::{MaterialError, Roots, RustlsError, RustlsTrust, SharedIdentity, WALL_CLOCK};

use crate::tls::{HostChannel, HostTlsError, RustlsTls};

pub use wz_link_quic::{QuicConnection, QuicHost, QuicTls};
pub use wz_runtime_coop::quic_link::QuicLinks;

use wz_runtime_coop::udp_link::DatagramSocket;

/// The links `S` with `quic/` links over the host's datagram sockets `U` beside them, counted as
/// the engine's sessions count the parts of a link: what every ABI over this engine opens a host's
/// QUIC connections with ([`with_quic`]).
pub type WithQuic<S, U> = QuicLinks<S, QuicHost<U>, crate::LinkCount>;

/// `links`, and `quic/` links over the datagram sockets `U` binds in `net` beside them, dialled
/// and listened on under `tls` ([`quic_tls`]). Each is placed by `links` as its own stream link,
/// so `links` hold their sockets in a place that holds a [`QuicConnection`] of `U` too.
pub fn with_quic<S, U: DatagramSocket + 'static>(
    links: S,
    net: U::Net,
    tls: QuicTls,
) -> WithQuic<S, U> {
    QuicLinks::new((), QuicHost::new(net, tls)).counted_by::<crate::LinkCount, S>(links)
}

/// The TLS of a host's `quic/` links, made from `config` as the `tls/` link's dial and listen
/// are (`crate::tls::HostTls`): the dial's half from the roots the config names, or the public
/// authorities where it names none, presenting the `connect_*` pair under mutual TLS; the
/// listener's half from the `listen_*` pair, requiring a client chain the roots vouch for under
/// mutual TLS. A role whose material is not whole is not carried, and its open is refused as
/// `Unsupported`; material that cannot make a half refuses the value, as a `tls/` link's does.
pub fn quic_tls(
    config: &CapiTlsConfig,
) -> Result<QuicTls, HostTlsError<RustlsError, MaterialError>> {
    let dial = dial_trust(config)?;
    let listen = listen_trust(config)?;
    Ok(closing_at_expiry(QuicTls::of_roles(dial, listen)?, config))
}

/// [`quic_tls`] for links that read their material where each is made, as
/// `crate::tls::HostTls::from_config_at_link` is: a dial whose half the material cannot make, or
/// one told `dials` is false because its files could not be read, leaves the TLS without a dial,
/// so each `quic/` dial is refused when it is made; a listener's half that cannot be made refuses
/// the value.
pub fn quic_tls_at_link(
    config: &CapiTlsConfig,
    dials: bool,
) -> Result<QuicTls, HostTlsError<RustlsError, MaterialError>> {
    let listen = listen_trust(config)?;
    let dial = if dials { dial_trust(config).ok() } else { None };
    Ok(closing_at_expiry(
        QuicTls::of_listener_and_dial(dial, listen)?,
        config,
    ))
}

/// `tls`, whose connections close when the certificate chain their peer presented expires on the
/// host's wall clock, for a `config` that closes its links at it
/// (`CapiTlsConfig::close_link_on_expiration`), as a `tls/` link of it does.
#[cfg(feature = "link-expiry")]
fn closing_at_expiry(tls: QuicTls, config: &CapiTlsConfig) -> QuicTls {
    tls.closing_at_expiry(config.close_link_on_expiration.then_some(WALL_CLOCK))
}

/// `tls` as it is: a build that closes no link at its peer's expiry keeps no date of it.
#[cfg(not(feature = "link-expiry"))]
fn closing_at_expiry(tls: QuicTls, _config: &CapiTlsConfig) -> QuicTls {
    tls
}

/// The trust of the dial's half of `config` ([`quic_tls`]).
fn dial_trust(
    config: &CapiTlsConfig,
) -> Result<RustlsTrust, HostTlsError<RustlsError, MaterialError>> {
    let mutual = config.require_client_auth;
    let roots = match config.root_ca_pem.as_deref() {
        Some(bundle) if config.refuse_empty_roots => Some(RustlsTls::roots(bundle)?),
        Some(bundle) => Some(RustlsTls::dial_roots(bundle)?),
        None => RustlsTls::public_roots()?,
    };
    let identity = match config.client_auth_pair() {
        Some((chain, key)) if mutual => Some(RustlsTls::identity(chain, key)?),
        _ => None,
    };
    Ok(trust(
        identity,
        roots,
        mutual,
        config.verify_name_on_connect,
    ))
}

/// The trust of the listener's half of `config` ([`quic_tls`]).
fn listen_trust(
    config: &CapiTlsConfig,
) -> Result<RustlsTrust, HostTlsError<RustlsError, MaterialError>> {
    let mutual = config.require_client_auth;
    let identity = match (&config.listen_cert_pem, &config.listen_key_pem) {
        (None, None) => None,
        (Some(chain), Some(key)) => Some(RustlsTls::identity(chain, key)?),
        _ => {
            return Err(HostTlsError::Config(
                "a listener needs both its certificate chain and its key",
            ))
        }
    };
    // The roots are a listener's to read only where the config makes one: a mutual dial alone
    // reads them as its dial does.
    let roots = match (mutual, config.root_ca_pem.as_deref()) {
        (true, Some(bundle)) if identity.is_some() => Some(RustlsTls::roots(bundle)?),
        (true, None) if identity.is_some() => {
            return Err(HostTlsError::Config(
                "mutual TLS on a listener needs the roots that vouch for a client",
            ))
        }
        _ => None,
    };
    Ok(trust(identity, roots, mutual, false))
}

/// The trust of a role that presents `identity` and verifies its peer against `roots`, on the
/// host's wall clock.
fn trust(
    identity: Option<SharedIdentity>,
    roots: Option<&'static Roots>,
    mutual: bool,
    verify_name: bool,
) -> RustlsTrust {
    RustlsTrust {
        identity,
        roots,
        mutual,
        verify_name,
        clock: WALL_CLOCK,
    }
}

#[cfg(test)]
mod tests;
