// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the chain tests share: the library started once for the binary, a certificate authority
//! and the end certificates it issues (rcgen), and rustls 0.23 configured as the peer on either
//! side, on a time that stands still. Each test binary uses a part of it. The connections the
//! peers run over are `memory.rs`.
#![allow(dead_code)]

use std::ffi::CString;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::time::Duration;

use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    SanType,
};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::WebPkiClientVerifier;
use rustls::time_provider::TimeProvider;
use rustls::{ClientConfig, RootCertStore, ServerConfig};

use wz_session_core::credential_identity::zid_from_spki_der;
use wz_tls_mbedtls::channel::{arena_peak_reset, start, Identity, Zid};

/// The arena a binary starts the library on: room for every test, which share the process.
pub const ARENA: usize = 256 << 10;

/// The library keeps process-wide state with no lock (its profile has one thread), and the test
/// harness runs tests on several: a test holds this while it uses the library.
static LIBRARY: Mutex<()> = Mutex::new(());
static STARTED: Once = Once::new();

/// The library, started once, held for the test that calls this; the arena's peak restarts.
pub fn library() -> MutexGuard<'static, ()> {
    library_sized(ARENA)
}

/// [`library`] on an arena of `bytes`, for a binary whose one test needs more room than the
/// shared 256 KiB. Only the first call of a program starts the library, so a binary uses either
/// this with one size or [`library`], not both.
pub fn library_sized(bytes: usize) -> MutexGuard<'static, ()> {
    let guard = LIBRARY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    STARTED.call_once(|| {
        let arena: &'static mut [u8] = vec![0u8; bytes].leak();
        start(arena).expect("the library starts");
        rustls::crypto::ring::default_provider()
            .install_default()
            .ok();
    });
    arena_peak_reset();
    guard
}

/// The time every end of a test reads, in seconds of the Unix epoch: July 2026, past the lapsed
/// certificates the tests issue and before the ones not yet valid.
pub const NOW_UNIX: i64 = 1_782_864_000;

/// [`NOW_UNIX`] as rustls reads the time.
#[derive(Debug)]
struct Standing;

impl TimeProvider for Standing {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(Duration::from_secs(
            NOW_UNIX.unsigned_abs(),
        )))
    }
}

/// The crypto library and the time of a rustls peer.
pub fn peer_details() -> (Arc<CryptoProvider>, Arc<dyn TimeProvider>) {
    (
        Arc::new(rustls::crypto::ring::default_provider()),
        Arc::new(Standing),
    )
}

/// A certificate authority: a P-256 key and the self-signed certificate that is the root.
pub struct Authority {
    key: KeyPair,
    pub cert: rcgen::Certificate,
}

/// An end certificate the authority issued, with its key.
pub struct End {
    pub key: KeyPair,
    pub cert: rcgen::Certificate,
}

impl Authority {
    pub fn new() -> Self {
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("parameters");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let cert = params.self_signed(&key).expect("a root");
        Self { key, cert }
    }

    pub fn root_pem(&self) -> CString {
        CString::new(self.cert.pem()).expect("PEM has no NUL")
    }

    /// An end certificate for `usage`, covering `localhost` and the loopback address.
    pub fn issue(&self, usage: ExtendedKeyUsagePurpose) -> End {
        self.issue_valid(usage, None)
    }

    /// As [`Authority::issue`], valid only within `window` (years, from and to) when given.
    pub fn issue_valid(&self, usage: ExtendedKeyUsagePurpose, window: Option<(i32, i32)>) -> End {
        self.issue_for(usage, &["localhost"], true, window)
    }

    /// An end certificate covering the DNS names `dns` and, when `loopback`, the loopback
    /// address as an IP address, valid only within `window` (years, from and to) when given.
    pub fn issue_for(
        &self,
        usage: ExtendedKeyUsagePurpose,
        dns: &[&str],
        loopback: bool,
        window: Option<(i32, i32)>,
    ) -> End {
        self.issue_as(usage, dns, loopback, window, None, None)
    }

    /// As [`Authority::issue`], its certificate longer by an extension of `pad` bytes no reader
    /// knows, and none has to.
    pub fn issue_padded(&self, usage: ExtendedKeyUsagePurpose, pad: usize) -> End {
        self.issue_as(usage, &["localhost"], true, None, None, Some(pad))
    }

    /// As [`Authority::issue`], its subject's common name `name`.
    pub fn issue_named(&self, usage: ExtendedKeyUsagePurpose, name: &str) -> End {
        self.issue_as(usage, &["localhost"], true, None, Some(name), None)
    }

    /// As [`Authority::issue_for`], its subject's common name `name` when given, else rcgen's, and
    /// with an extension of `pad` bytes when given.
    fn issue_as(
        &self,
        usage: ExtendedKeyUsagePurpose,
        dns: &[&str],
        loopback: bool,
        window: Option<(i32, i32)>,
        name: Option<&str>,
        pad: Option<usize>,
    ) -> End {
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params =
            CertificateParams::new(dns.iter().map(ToString::to_string).collect::<Vec<_>>())
                .expect("parameters");
        if let Some(name) = name {
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, name);
        }
        if loopback {
            params
                .subject_alt_names
                .push(SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        }
        params.extended_key_usages = vec![usage];
        if let Some(pad) = pad {
            params
                .custom_extensions
                .push(rcgen::CustomExtension::from_oid_content(
                    &[1, 3, 6, 1, 4, 1, 32473, 1],
                    vec![0; pad],
                ));
        }
        if let Some((from, to)) = window {
            params.not_before = rcgen::date_time_ymd(from, 1, 1);
            params.not_after = rcgen::date_time_ymd(to, 1, 1);
        }
        let cert = params
            .signed_by(&key, &self.cert, &self.key)
            .expect("an end certificate");
        End { key, cert }
    }
}

impl End {
    pub fn chain_pem(&self) -> CString {
        CString::new(self.cert.pem()).expect("PEM has no NUL")
    }

    pub fn key_pem(&self) -> CString {
        CString::new(self.key.serialize_pem()).expect("PEM has no NUL")
    }

    pub fn identity(&self) -> Identity {
        Identity::from_pem(&self.chain_pem(), &self.key_pem()).expect("the end's identity")
    }

    pub fn zid(&self) -> Zid {
        zid_from_spki_der(&self.key.public_key_der())
    }
}

/// rustls as zenohd configures it: TLS 1.3, `own` as the server's chain, and a client verifier
/// over `client_roots` when mutual TLS is on.
pub fn server_config(own: &End, client_roots: Option<&Authority>) -> Arc<ServerConfig> {
    let (provider, time) = peer_details();
    let builder = ServerConfig::builder_with_details(provider, time)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("TLS 1.3");
    let builder = match client_roots {
        None => builder.with_no_client_auth(),
        Some(authority) => {
            let mut roots = RootCertStore::empty();
            roots
                .add(authority.cert.der().clone())
                .expect("a root the server can hold");
            builder.with_client_cert_verifier(
                WebPkiClientVerifier::builder(roots.into())
                    .build()
                    .expect("a client verifier"),
            )
        }
    };
    Arc::new(
        builder
            .with_single_cert(
                vec![own.cert.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(own.key.serialize_der())),
            )
            .expect("the server's configuration"),
    )
}

/// A rustls client that verifies the server against `roots` and presents `own` when it is given.
pub fn client_config(roots: &Authority, own: Option<&End>) -> Arc<ClientConfig> {
    let mut store = RootCertStore::empty();
    store.add(roots.cert.der().clone()).expect("a root");
    let (provider, time) = peer_details();
    let builder = ClientConfig::builder_with_details(provider, time)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("TLS 1.3")
        .with_root_certificates(store);
    Arc::new(match own {
        None => builder.with_no_client_auth(),
        Some(end) => builder
            .with_client_auth_cert(
                vec![CertificateDer::from(end.cert.der().to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(end.key.serialize_der())),
            )
            .expect("the client's configuration"),
    })
}
