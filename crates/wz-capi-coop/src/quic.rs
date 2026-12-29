// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `quic/` link of the cooperative engine on a host: the host's QUIC connections
//! (`wz_link_quic::QuicHost`, quinn-proto over its datagram sockets) under the TLS a C ABI's
//! config states for its `tls/` links, as zenoh feeds one TLS block to both its TLS and its QUIC
//! link. A dial presents and verifies what a `tls/` dial does (`connect_*`, the roots, the
//! public authorities when the config names none) and a listener what a `tls/` listener does
//! (`listen_*`), each in TLS 1.3 alone, the one version QUIC carries. An endpoint whose text stated
//! material of its own is dialled or listened on with that ([`HostQuic`]).
//!
//! The connections are `std`'s: a build with this links it, and an image has none of it.

use alloc::string::String;
use alloc::vec::Vec;
use core::net::SocketAddr;

use wz_link_quic::{QuicMaterial, QuicTuning};
use wz_platform::tls_material::{CapiTlsConfig, EndpointTls, SessionDial, SessionTls, TlsRole};
use wz_runtime_coop::stream_link::DialPeer;
use wz_tls_rustls::{MaterialError, Roots, RustlsError, RustlsTrust, SharedIdentity, WALL_CLOCK};

use crate::tls::{EndpointDial, HostChannel, HostTlsError, LinkRefused, ListenedAt, RustlsTls};

pub use wz_link_quic::{QuicConnection, QuicHost, QuicTls};
pub use wz_runtime_coop::quic_link::QuicLinks;

use wz_runtime_coop::udp_link::DatagramSocket;

/// The links `S` with `quic/` links over the host's datagram sockets `U` beside them, counted as
/// the engine's sessions count the parts of a link: what every ABI over this engine opens a host's
/// QUIC connections with ([`with_quic`]).
pub type WithQuic<S, U> = QuicLinks<S, QuicHost<U, HostQuic>, crate::LinkCount>;

/// `links`, and `quic/` links over the datagram sockets `U` binds in `net` beside them, dialled
/// and listened on under `tls`. Each is placed by `links` as its own stream link,
/// so `links` hold their sockets in a place that holds a [`QuicConnection`] of `U` too.
pub fn with_quic<S, U: DatagramSocket + 'static>(
    links: S,
    net: U::Net,
    tls: HostQuic,
) -> WithQuic<S, U> {
    QuicLinks::new((), QuicHost::new(net, tls)).counted_by::<crate::LinkCount, S>(links)
}

/// Why the TLS of a `quic/` link could not be made of its material.
type QuicRefused = HostTlsError<RustlsError, MaterialError>;

/// The TLS of a host's `quic/` links: the session's, and that of each `quic/` endpoint whose text
/// stated material of its own, as `crate::tls::HostTls` holds a `tls/` endpoint's. A dial finds its
/// endpoint's by the row of the session's that holds it and its text, a listener by the address or
/// the host its endpoint names.
#[derive(Clone)]
pub struct HostQuic {
    session: QuicTls,
    dials: Vec<EndpointDial<QuicTls>>,
    listens: Vec<(ListenedAt, QuicTls)>,
}

/// The links of a session no endpoint of which stated material of its own.
impl From<QuicTls> for HostQuic {
    fn from(session: QuicTls) -> Self {
        Self {
            session,
            dials: Vec::new(),
            listens: Vec::new(),
        }
    }
}

impl HostQuic {
    /// The TLS `tls` makes: the session's as [`quic_tls_of_session`] makes it, and each `quic/` endpoint's own
    /// the same way, for the half its role uses. Material that cannot make a half refuses the
    /// value.
    pub fn from_session(tls: &SessionTls) -> Result<Self, QuicRefused> {
        Self::from(quic_tls_of_session(tls)?)
            .with_endpoints(&tls.endpoints, false)
            .map_err(|refused| refused.refused)
    }

    /// [`Self::from_session`] for links that read their material where each is made: the session's
    /// as [`quic_tls_at_link`] makes it, told `dials`, and an endpoint's dial whose half its
    /// material cannot make left unmade, refused as it is made, as zenoh's link fails alone; a
    /// listener's half that cannot be made refuses the value, the refusal naming the endpoint whose
    /// own material it is.
    pub fn from_session_at_link(
        tls: &SessionTls,
        dials: bool,
    ) -> Result<Self, LinkRefused<QuicRefused>> {
        let session = quic_tls_at_link(&tls.session, dials).map_err(LinkRefused::session)?;
        Self::from(session).with_endpoints(&tls.endpoints, true)
    }

    /// This value with the TLS of each `quic/` endpoint of `endpoints`, one of another scheme passed
    /// over, whose material is its own link's.
    fn with_endpoints(
        mut self,
        endpoints: &[EndpointTls],
        at_link: bool,
    ) -> Result<Self, LinkRefused<QuicRefused>> {
        for own in endpoints.iter().filter(|own| is_quic(&own.endpoint)) {
            match own.role {
                TlsRole::Dial => {
                    let made = own.dials.then(|| own_dial(&own.tls)).transpose();
                    let tls = match made {
                        Err(_) if at_link => None,
                        made => made.map_err(LinkRefused::session)?,
                    };
                    self.dials.push(EndpointDial::of(own, tls));
                }
                TlsRole::Listen => {
                    // A text that names nothing this engine listens on is never asked for.
                    let Some(at) = ListenedAt::of(&own.endpoint) else {
                        continue;
                    };
                    let tls = own_listen(&own.tls).map_err(|refused| LinkRefused {
                        listener: Some(own.row),
                        refused,
                    })?;
                    self.listens.push((at, tls));
                }
            }
        }
        Ok(self)
    }
}

impl QuicMaterial for HostQuic {
    fn of_dial(&self, peer: DialPeer<'_>) -> Option<&QuicTls> {
        match self.dials.iter().find(|own| own.is_of(peer)) {
            Some(own) => own.dial.as_ref(),
            None => Some(&self.session),
        }
    }

    fn of_listen(&self, at: SocketAddr, endpoint: &str) -> Option<&QuicTls> {
        let own = self.listens.iter().find(|(own, _)| own.names(at, endpoint));
        Some(own.map_or(&self.session, |(_, tls)| tls))
    }
}

/// Whether `endpoint` names a QUIC link.
fn is_quic(endpoint: &str) -> bool {
    let scheme = endpoint.split_once('/').map(|(scheme, _)| scheme);
    matches!(scheme, Some("quic" | "quic-datagram"))
}

/// Why zenoh refuses the first QUIC listener of `listen` whose own keys do not say how its
/// connections size and send their datagrams, in its words ([`QuicTuning::of`]): for an ABI that
/// tells its caller, before the engine listens and refuses it unsaid. A dial of such an endpoint
/// fails as it is made.
pub fn listeners_tuned(listen: &[String]) -> Result<(), String> {
    let mut quic = listen.iter().filter(|endpoint| is_quic(endpoint));
    quic.try_for_each(|endpoint| QuicTuning::of(endpoint).map(|_| ()))
}

/// The TLS of one endpoint's dial, made of its own material `config`, with no listener's half.
fn own_dial(config: &CapiTlsConfig) -> Result<QuicTls, QuicRefused> {
    let tls = QuicTls::of_roles(dial_trust(config)?, trust(None, None, false, false))?;
    Ok(closing_at_expiry(tls, config))
}

/// The TLS of one endpoint's listener, made of its own material `config`, with no dial's half.
fn own_listen(config: &CapiTlsConfig) -> Result<QuicTls, QuicRefused> {
    let tls = QuicTls::of_roles(trust(None, None, false, false), listen_trust(config)?)?;
    Ok(closing_at_expiry(tls, config))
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

/// The TLS of the session's own material in `tls`: [`quic_tls`]'s, but that a dial only a found
/// node takes refuses that dial alone ([`SessionTls::dial`]).
pub fn quic_tls_of_session(
    tls: &SessionTls,
) -> Result<QuicTls, HostTlsError<RustlsError, MaterialError>> {
    match tls.dial {
        SessionDial::Stated => quic_tls(&tls.session),
        found => quic_tls_at_link(&tls.session, found == SessionDial::Found),
    }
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
