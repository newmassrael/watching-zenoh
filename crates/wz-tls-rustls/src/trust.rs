// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a policy verifies and presents: the clock the dates are read against ([`Clock`]), the
//! chain and key an end presents ([`Identity`]), the authorities a peer's chain must reach
//! ([`Roots`]), and how a dial or a listener puts them together ([`RustlsTrust`]).

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;
use core::time::Duration;

use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, UnixTime};
use rustls::server::danger::ClientCertVerifier;
use rustls::server::{ParsedCertificate, WebPkiClientVerifier};
use rustls::sign::CertifiedKey;
use rustls::time_provider::TimeProvider;
use rustls::RootCertStore;
use wz_runtime_coop::tls_stream::Zid;
use wz_session_core::credential_identity::zid_from_spki_der;

use crate::RustlsError;

/// The crypto provider every config is built on: upstream zenoh's, `ring`
/// (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @ `rustls::crypto::ring::default_provider()`,
/// line 229 at the pinned 1.10.2).
pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// A wall clock: the seconds and nanoseconds since the Unix epoch, `None` when it has no time to
/// give. A certificate's dates are read against it, so a program whose target has no clock names
/// one it keeps (an RTC, a time it learned), and one that has none cannot make a policy.
#[derive(Clone, Copy)]
pub struct Clock(pub fn() -> Option<(u64, u32)>);

impl Clock {
    /// The time now, as rustls reads it.
    pub(crate) fn now(&self) -> Option<UnixTime> {
        let (seconds, nanoseconds) = (self.0)()?;
        Some(UnixTime::since_unix_epoch(Duration::new(
            seconds,
            nanoseconds,
        )))
    }
}

impl fmt::Debug for Clock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Clock")
    }
}

impl TimeProvider for Clock {
    fn current_time(&self) -> Option<UnixTime> {
        self.now()
    }
}

/// The host's wall clock (`wz_host_sync::wall_clock`).
#[cfg(any(unix, windows))]
pub const WALL_CLOCK: Clock = Clock(wz_host_sync::wall_clock);

/// The certificate chain an end presents and the key it proves, read from PEM.
pub struct Identity {
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
}

impl Identity {
    /// The identity of the PEM certificates `chain` (the end's first) and the PEM private key
    /// `key`: refused ([`RustlsError::NoTrust`]) when either holds none, or when the key is not
    /// the one the end certificate names, which a handshake would otherwise find only at its end.
    pub fn from_pem(chain: &[u8], key: &[u8]) -> Result<Self, RustlsError> {
        let chain = CertificateDer::pem_slice_iter(chain)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| RustlsError::NoTrust)?;
        if chain.is_empty() {
            return Err(RustlsError::NoTrust);
        }
        let key = PrivateKeyDer::from_pem_slice(key).map_err(|_| RustlsError::NoTrust)?;
        CertifiedKey::from_der(chain.clone(), key.clone_key(), &provider())
            .map_err(|_| RustlsError::NoTrust)?;
        Ok(Self { chain, key })
    }

    /// The zid the end certificate's key names: the one a peer that verified this chain computes
    /// from it, so a program that made its identity reads the zid it presents.
    pub fn zid(&self) -> Result<Zid, RustlsError> {
        self.chain
            .first()
            .and_then(zid_of)
            .ok_or(RustlsError::NoTrust)
    }

    /// The chain, for a config that presents it.
    pub(crate) fn chain(&self) -> Vec<CertificateDer<'static>> {
        self.chain.clone()
    }

    /// The key, for a config that proves it.
    pub(crate) fn key(&self) -> PrivateKeyDer<'static> {
        self.key.clone_key()
    }
}

/// The zid the key of the certificate `end` names: the hash of its subject public key info
/// ([`zid_from_spki_der`]); `None` when it does not parse as a certificate.
pub(crate) fn zid_of(end: &CertificateDer<'_>) -> Option<Zid> {
    let parsed = ParsedCertificate::try_from(end).ok()?;
    Some(zid_from_spki_der(parsed.subject_public_key_info().as_ref()))
}

/// The authorities a peer's chain must reach. A server's chain reaches the public authorities or
/// the certificates the config names, as zenoh's TLS link seeds its dial
/// (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @ `roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),`,
/// line 352 at the pinned 1.10.2, beneath `// Allows mixed user-generated CA and webPKI CA`):
/// the configured ones widen the trust and do not replace it. A client's chain, under mutual TLS,
/// reaches the configured certificates and nothing else: a public authority vouching for a client
/// would make every holder of a public certificate an authorized one.
pub struct Roots {
    servers: Arc<RootCertStore>,
    clients: Option<Arc<dyn ClientCertVerifier>>,
}

impl Roots {
    /// The roots the PEM certificates `pem` name, or the public authorities alone without it.
    /// PEM that holds no certificate, or one that is no authority, is refused
    /// ([`RustlsError::NoTrust`]): a config that names roots and gets none is a mistake, not the
    /// public posture.
    pub fn of(pem: Option<&[u8]>) -> Result<Self, RustlsError> {
        let mut servers = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let clients = match pem {
            None => None,
            Some(pem) => {
                let mut own = RootCertStore::empty();
                for cert in CertificateDer::pem_slice_iter(pem) {
                    let cert = cert.map_err(|_| RustlsError::NoTrust)?;
                    own.add(cert.clone()).map_err(|_| RustlsError::NoTrust)?;
                    servers.add(cert).map_err(|_| RustlsError::NoTrust)?;
                }
                if own.is_empty() {
                    return Err(RustlsError::NoTrust);
                }
                let verifier =
                    WebPkiClientVerifier::builder_with_provider(Arc::new(own), provider())
                        .build()
                        .map_err(|_| RustlsError::NoTrust)?;
                Some(verifier)
            }
        };
        Ok(Self {
            servers: Arc::new(servers),
            clients,
        })
    }

    /// The authorities a server's chain reaches.
    pub(crate) fn servers(&self) -> Arc<RootCertStore> {
        Arc::clone(&self.servers)
    }

    /// The verifier of a client's chain: `None` when the config named no roots of its own.
    pub(crate) fn clients(&self) -> Option<Arc<dyn ClientCertVerifier>> {
        self.clients.clone()
    }
}

/// What a chain-verified channel presents and verifies against: the material of a zenoh-pico
/// `tls/` link (`Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_*`, `ENABLE_MTLS`, `VERIFY_NAME_ON_CONNECT`,
/// the certificate and key of the end) and the clock its dates are read against.
#[derive(Clone, Copy)]
pub struct RustlsTrust {
    /// The chain and key this end presents: always by a listener, by a dialer only under mutual
    /// TLS.
    pub identity: Option<&'static Identity>,
    /// The roots a peer's chain verifies against: always by a dialer, by a listener only under
    /// mutual TLS.
    pub roots: Option<&'static Roots>,
    /// Mutual TLS: the dialer presents `identity` and the listener requires the dialer's chain to
    /// reach the roots its config names.
    pub mutual: bool,
    /// Whether a dialer checks that the server's certificate covers the name it dialled: the host
    /// name the endpoint writes, or the address it connects to as an IP address. With the check
    /// off the chain is verified all the same, as zenoh's any-name verifier does.
    pub verify_name: bool,
    /// The clock the certificates' dates are read against.
    pub clock: Clock,
}
