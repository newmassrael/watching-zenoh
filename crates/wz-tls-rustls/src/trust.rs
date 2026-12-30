// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a policy verifies and presents: the clock the dates are read against ([`Clock`]), the
//! chain and key an end presents ([`Identity`]), the authorities a peer's chain must reach
//! ([`Roots`]), and how a dial or a listener puts them together ([`RustlsTrust`]).

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;
use core::time::Duration;

use rustls::crypto::ring::sign::any_supported_type;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::{Error as PemError, PemObject, SectionKind};
use rustls::pki_types::{
    CertificateDer, PrivateKeyDer, PrivatePkcs1KeyDer, PrivatePkcs8KeyDer, PrivateSec1KeyDer,
    UnixTime,
};
use rustls::server::danger::ClientCertVerifier;
use rustls::server::{ParsedCertificate, VerifierBuilderError, WebPkiClientVerifier};
use rustls::sign::CertifiedKey;
use rustls::time_provider::TimeProvider;
use rustls::{InconsistentKeys, RootCertStore};
use wz_session_core::credential_identity::{zid_from_spki_der, CREDENTIAL_ZID_BYTES};

/// The zid a peer's key names, the one the stream's (`tls_stream::Zid`) is.
type Zid = [u8; CREDENTIAL_ZID_BYTES];

use crate::RustlsError;

/// Which PEM of an end's material could not be read into what it states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialPart {
    /// The certificate chain an end presents.
    Chain,
    /// The private key an end proves.
    Key,
    /// The roots a peer's chain is verified against.
    Roots,
}

/// Why a PEM of an end's material makes nothing, each as the reader that found it states it.
#[derive(Debug)]
pub enum MaterialCause {
    /// The PEM did not parse, or held no section of the kind read, as the PEM reader states it.
    Pem(PemError),
    /// What the PEM held is not usable as asked, as rustls refused it: a key that is not the end
    /// certificate's or of no kind it signs with, or a certificate that is no authority.
    Unusable(rustls::Error),
    /// The roots made no verifier of a client's chain, as rustls refused them.
    Verifier(VerifierBuilderError),
}

/// Why an end's material ([`Identity::from_pem`], [`Roots::of`]) could not be made: the PEM and
/// the cause, kept whole so that a caller can say what its own original says of it.
#[derive(Debug)]
pub struct MaterialError {
    /// The PEM that made nothing.
    pub part: MaterialPart,
    /// Why.
    pub cause: MaterialCause,
}

impl MaterialError {
    fn of(part: MaterialPart, cause: MaterialCause) -> Self {
        Self { part, cause }
    }

    /// Whether the key was read, and is another certificate's than the chain's first.
    pub fn is_unpaired(&self) -> bool {
        matches!(
            self.cause,
            MaterialCause::Unusable(rustls::Error::InconsistentKeys(_))
        )
    }
}

impl fmt::Display for MaterialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.cause {
            MaterialCause::Pem(error) => write!(f, "{:?}: {error}", self.part),
            MaterialCause::Unusable(error) => write!(f, "{:?}: {error}", self.part),
            MaterialCause::Verifier(error) => write!(f, "{:?}: {error}", self.part),
        }
    }
}

/// Every material error is the channel's `NoTrust` to a caller that reads only whether a policy
/// can be made.
impl From<MaterialError> for RustlsError {
    fn from(_: MaterialError) -> Self {
        RustlsError::NoTrust
    }
}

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

/// The certificate chain an end presents and the key it proves, read from PEM. The key is held as
/// the provider signs with it and in no other form: the bytes it was read from are wiped.
pub struct Identity {
    certified: Arc<CertifiedKey>,
}

/// An identity counted by what presents it: each config made of it holds it, and so each session
/// of that config, so it ends with the last of them.
pub type SharedIdentity = Arc<dyn AsRef<Identity> + Send + Sync>;

impl AsRef<Identity> for Identity {
    fn as_ref(&self) -> &Identity {
        self
    }
}

/// The bytes of a PEM's private key, wiped when they are let go of: the library's own type of them
/// (`PrivateKeyDer`) gives its block back as it is.
struct KeyBytes {
    kind: SectionKind,
    der: Vec<u8>,
}

impl KeyBytes {
    /// The first private key of `pem`, as `PrivateKeyDer::from_pem_slice` finds it.
    fn first_of(pem: &[u8]) -> Result<Self, PemError> {
        for section in <(SectionKind, Vec<u8>)>::pem_slice_iter(pem) {
            let (kind, der) = section?;
            let bytes = Self { kind, der };
            if bytes.key().is_some() {
                return Ok(bytes);
            }
        }
        Err(PemError::NoItemsFound)
    }

    /// The key these bytes are, read where they lie; `None` for a section that is no key.
    fn key(&self) -> Option<PrivateKeyDer<'_>> {
        let der = self.der.as_slice();
        match self.kind {
            SectionKind::RsaPrivateKey => Some(PrivatePkcs1KeyDer::from(der).into()),
            SectionKind::EcPrivateKey => Some(PrivateSec1KeyDer::from(der).into()),
            SectionKind::PrivateKey => Some(PrivatePkcs8KeyDer::from(der).into()),
            _ => None,
        }
    }
}

impl Drop for KeyBytes {
    fn drop(&mut self) {
        self.der.clear();
        wz_host_sync::wipe_room(self.der.spare_capacity_mut());
    }
}

impl Identity {
    /// The identity of the PEM certificates `chain` (the end's first) and the PEM private key
    /// `key`, read in that order, as zenoh's TLS listener reads its pair: refused with the PEM
    /// and the cause ([`MaterialError`]) when either does not parse or the key PEM holds no key,
    /// and then as rustls refuses the pair, the chain when it holds no certificate and the key
    /// when it is not the one the end certificate names, which a handshake would otherwise find
    /// only at its end.
    pub fn from_pem(chain: &[u8], key: &[u8]) -> Result<Self, MaterialError> {
        let chain = CertificateDer::pem_slice_iter(chain)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| MaterialError::of(MaterialPart::Chain, MaterialCause::Pem(error)))?;
        let key = KeyBytes::first_of(key)
            .map_err(|error| MaterialError::of(MaterialPart::Key, MaterialCause::Pem(error)))?;
        let certified = certify(chain, &key).map_err(|error| {
            let part = match error {
                rustls::Error::NoCertificatesPresented => MaterialPart::Chain,
                _ => MaterialPart::Key,
            };
            MaterialError::of(part, MaterialCause::Unusable(error))
        })?;
        Ok(Self {
            certified: Arc::new(certified),
        })
    }

    /// The zid the end certificate's key names: the one a peer that verified this chain computes
    /// from it, so a program that made its identity reads the zid it presents.
    pub fn zid(&self) -> Result<Zid, RustlsError> {
        self.certified
            .cert
            .first()
            .and_then(zid_of)
            .ok_or(RustlsError::NoTrust)
    }

    /// The chain and the key as rustls presents and proves them, shared.
    #[cfg(feature = "channel")]
    pub(crate) fn certified(&self) -> Arc<CertifiedKey> {
        Arc::clone(&self.certified)
    }
}

/// `chain` with `key`, as `CertifiedKey::from_der` makes them: refused when the provider reads no
/// key in the bytes, when the chain holds no certificate, and when the key is not the one the end
/// certificate names. That call takes the key's bytes to keep and gives them back unwiped, so the
/// provider reads them here where they lie.
fn certify(
    chain: Vec<CertificateDer<'static>>,
    key: &KeyBytes,
) -> Result<CertifiedKey, rustls::Error> {
    let der = key
        .key()
        .ok_or(rustls::Error::General(String::from("no private key")))?;
    let certified = CertifiedKey::new(chain, any_supported_type(&der)?);
    match certified.keys_match() {
        Ok(()) | Err(rustls::Error::InconsistentKeys(InconsistentKeys::Unknown)) => Ok(certified),
        Err(error) => Err(error),
    }
}

/// The zid the key of the certificate `end` names: the hash of its subject public key info
/// ([`zid_from_spki_der`]); `None` when it does not parse as a certificate.
pub fn zid_of(end: &CertificateDer<'_>) -> Option<Zid> {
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
    /// PEM that does not parse, holds one that is no authority, or holds none, which rustls makes
    /// no verifier of, is refused with the cause ([`MaterialError`] of [`MaterialPart::Roots`]): a
    /// config that names roots and gets none is a mistake, not the public posture.
    pub fn of(pem: Option<&[u8]>) -> Result<Self, MaterialError> {
        let Some(pem) = pem else {
            return Ok(Self {
                servers: Arc::new(public_authorities()),
                clients: None,
            });
        };
        let (servers, own) = read_roots(pem)?;
        let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(own), provider())
            .build()
            .map_err(|error| {
                MaterialError::of(MaterialPart::Roots, MaterialCause::Verifier(error))
            })?;
        Ok(Self {
            servers: Arc::new(servers),
            clients: Some(verifier),
        })
    }

    /// The roots a dial verifies a server against when its config names the PEM certificates
    /// `pem`: the public authorities and those certificates, as [`Self::of`] makes them, where
    /// PEM that holds none leaves the public authorities alone, as zenoh's dial reads its roots
    /// (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @ `roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),`).
    /// PEM that does not parse, or holds a certificate that is no authority, is refused as `of`
    /// refuses it. They verify no client.
    pub fn for_dial(pem: &[u8]) -> Result<Self, MaterialError> {
        let (servers, _) = read_roots(pem)?;
        Ok(Self {
            servers: Arc::new(servers),
            clients: None,
        })
    }

    /// The authorities a server's chain reaches.
    pub fn servers(&self) -> Arc<RootCertStore> {
        Arc::clone(&self.servers)
    }

    /// The verifier of a client's chain: `None` when the config named no roots of its own.
    pub fn clients(&self) -> Option<Arc<dyn ClientCertVerifier>> {
        self.clients.clone()
    }
}

/// The public authorities a server's chain may reach.
fn public_authorities() -> RootCertStore {
    RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    }
}

/// The public authorities with the certificates `pem` holds, and those certificates alone: PEM
/// that does not parse, or a certificate that is no authority, is refused with the cause.
fn read_roots(pem: &[u8]) -> Result<(RootCertStore, RootCertStore), MaterialError> {
    let refused = |cause| MaterialError::of(MaterialPart::Roots, cause);
    let mut servers = public_authorities();
    let mut own = RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(pem) {
        let cert = cert.map_err(|error| refused(MaterialCause::Pem(error)))?;
        own.add(cert.clone())
            .map_err(|error| refused(MaterialCause::Unusable(error)))?;
        servers
            .add(cert)
            .map_err(|error| refused(MaterialCause::Unusable(error)))?;
    }
    Ok((servers, own))
}

/// What a chain-verified channel presents and verifies against: the material of a zenoh-pico
/// `tls/` link (`Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_*`, `ENABLE_MTLS`, `VERIFY_NAME_ON_CONNECT`,
/// the certificate and key of the end) and the clock its dates are read against.
#[derive(Clone)]
pub struct RustlsTrust {
    /// The chain and key this end presents: always by a listener, by a dialer only under mutual
    /// TLS.
    pub identity: Option<SharedIdentity>,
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
