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
use wz_tls_rustls::{MaterialError, RustlsError, RustlsTrust, WALL_CLOCK};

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
    let mutual = config.require_client_auth;
    let dial_roots = match config.root_ca_pem.as_deref() {
        Some(bundle) => Some(RustlsTls::roots(bundle)?),
        None => RustlsTls::public_roots()?,
    };
    let dial_identity = match config.client_auth_pair() {
        Some((chain, key)) if mutual => Some(RustlsTls::identity(chain, key)?),
        _ => None,
    };
    let listen_identity = match (&config.listen_cert_pem, &config.listen_key_pem) {
        (None, None) => None,
        (Some(chain), Some(key)) => Some(RustlsTls::identity(chain, key)?),
        _ => {
            return Err(HostTlsError::Config(
                "a listener needs both its certificate chain and its key",
            ))
        }
    };
    let listen_roots = match (mutual, config.root_ca_pem.as_deref()) {
        (true, Some(bundle)) => Some(RustlsTls::roots(bundle)?),
        (true, None) if listen_identity.is_some() => {
            return Err(HostTlsError::Config(
                "mutual TLS on a listener needs the roots that vouch for a client",
            ))
        }
        _ => None,
    };
    let trust = |identity, roots, verify_name| RustlsTrust {
        identity,
        roots,
        mutual,
        verify_name,
        clock: WALL_CLOCK,
    };
    Ok(QuicTls::of_roles(
        trust(dial_identity, dial_roots, config.verify_name_on_connect),
        trust(listen_identity, listen_roots, false),
    )?)
}

#[cfg(test)]
mod tests;
