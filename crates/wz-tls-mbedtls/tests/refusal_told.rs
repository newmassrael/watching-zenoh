// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the library's log says of a handshake one end refused. A dial answers a refused link
//! whatever the cause, so the record alone tells a peer's certificate of an algorithm this build is
//! made without, whose name it gives, from a certificate that is not trusted, a signature that is
//! wrong and a peer that refused this end. The peer is rustls over a connection in memory.
#![cfg(feature = "vendored")]

use wz_test_panics as _;

mod common;
#[path = "common/memory.rs"]
mod memory;

use std::ffi::CString;
use std::sync::{Arc, Mutex, Once, PoisonError};

use log::{LevelFilter, Log, Metadata, Record};
use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, PKCS_ED25519,
};
use rustls::crypto::ring::sign::any_supported_type;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::ServerConfig;

use common::{library_sized, peer_details, server_config, Authority, NOW_UNIX};
use memory::{at, Network};
use wz_runtime_coop::stream_link::{StreamDial, StreamSocket};
use wz_session_core::diag::LINK_TARGET;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_tls_mbedtls::channel::Trust;
use wz_tls_mbedtls::refusal::Unread;
use wz_tls_mbedtls::stream::{ChainTrust, HandshakeBudget, TlsDial};

/// The records of the links' target, as a program's logger is handed them.
struct Told(Mutex<Vec<String>>);

static TOLD: Told = Told(Mutex::new(Vec::new()));

impl Told {
    /// The records so far, which the next call no longer has.
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Log for Told {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &Record<'_>) {
        if record.target() == LINK_TARGET {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

/// An authority, or an end: its certificate and the key it proves.
struct Holder {
    cert: Certificate,
    key: KeyPair,
}

fn params(name: &str, authority: bool) -> CertificateParams {
    let mut params = CertificateParams::new(vec!["localhost".to_owned()]).expect("parameters");
    params.distinguished_name.push(DnType::CommonName, name);
    if authority {
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    }
    params
}

impl Holder {
    fn root(name: &str, key: KeyPair) -> Self {
        let cert = params(name, true).self_signed(&key).expect("a root");
        Self { cert, key }
    }

    /// One of `name` whose certificate `self` signs.
    fn issue(&self, name: &str, authority: bool, key: KeyPair) -> Self {
        let cert = params(name, authority)
            .signed_by(&key, &self.cert, &self.key)
            .expect("a certificate");
        Self { cert, key }
    }
}

fn p256() -> KeyPair {
    KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("a key")
}

fn ed25519() -> KeyPair {
    KeyPair::generate_for(&PKCS_ED25519).expect("a key")
}

/// A server's certificates and key presented as they are, whether or not they are a pair.
#[derive(Debug)]
struct AsGiven(Arc<CertifiedKey>);

impl ResolvesServerCert for AsGiven {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(&self.0))
    }
}

fn presenting(certs: &[&Holder], key: &KeyPair) -> Arc<ServerConfig> {
    let (provider, time) = peer_details();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let key = any_supported_type(&key).expect("a key the peer signs with");
    let certs = certs.iter().map(|held| held.cert.der().clone()).collect();
    Arc::new(
        ServerConfig::builder_with_details(provider, time)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("TLS 1.3")
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(AsGiven(Arc::new(CertifiedKey::new(certs, key))))),
    )
}

/// The process's logger is [`TOLD`].
fn set_logger() {
    static LOGGER: Once = Once::new();
    LOGGER.call_once(|| {
        log::set_logger(&TOLD).expect("the process's one logger");
        log::set_max_level(LevelFilter::Warn);
    });
}

/// What the log says of a dial, held to `root`, of a server that presents `certs` and proves
/// `key`: the dial is refused in every case.
fn told_of(root: &Holder, certs: &[&Holder], key: &KeyPair) -> Vec<String> {
    set_logger();
    TOLD.take();
    let pem = CString::new(root.cert.pem()).expect("PEM has no NUL");
    let roots = Box::leak(Box::new(
        Trust::roots(&pem, Some(NOW_UNIX)).expect("the root"),
    ));
    let network = Network::new();
    let served = network.serve(presenting(certs, key));
    let dial = TlsDial::chain(
        network.dial(),
        ChainTrust {
            identity: None,
            roots: Some(roots),
            mutual: false,
            verify_name: false,
        },
    )
    .with_budget(HandshakeBudget {
        wait_ms: 100,
        waits: 50,
    });
    assert_eq!(
        dial.dial(at(served.port)).err(),
        Some(LinkOpenError::Refused),
        "the dial answers what it always does"
    );
    TOLD.take()
}

const SIGNED_WITH_ED25519: &str =
    "is signed with Ed25519 (1.3.101.112), which this build does not read";

/// A certificate of the peer's the library reads no algorithm of is told by its place and the
/// algorithm, its signature's or its key's, wherever it is in the chain: the end's own, where the
/// library reads the rest of the chain and none of it, or an authority's between it and the root.
/// Turned red by a reason not told, by the end's own dropped with the next certificate judged in
/// its place, or by an algorithm read from the wrong element of the certificate.
#[test]
fn a_peers_certificate_of_an_unknown_algorithm_is_told_by_its_place_and_the_algorithm() {
    let _library = library_sized(256 << 10);
    let root = Holder::root("root", p256());
    let strange = Holder::root("strange root", ed25519());
    let end = strange.issue("end", false, p256());
    let first = format!("tls handshake: the peer's certificate 1 {SIGNED_WITH_ED25519}");
    assert_eq!(told_of(&root, &[&end], &end.key), [first.as_str()]);

    let trusted = root.issue("trusted authority", true, p256());
    assert_eq!(
        told_of(&root, &[&end, &trusted], &end.key),
        [first.as_str()],
        "an authority after it that is trusted says nothing of the end"
    );

    let between = strange.issue("authority", true, p256());
    let end = between.issue("end", false, p256());
    assert_eq!(
        told_of(&root, &[&end, &between], &end.key),
        [format!(
            "tls handshake: the peer's certificate 2 {SIGNED_WITH_ED25519}"
        )]
    );

    let end = root.issue("end", false, ed25519());
    assert_eq!(
        told_of(&root, &[&end], &p256()),
        [
            "tls handshake: the peer's certificate 1 holds a key of Ed25519 (1.3.101.112), \
          which this build does not read"
        ]
    );
}

/// A certificate this library reads and refuses, a handshake the certificate's key did not sign,
/// and a peer that refuses this end are each told as what they are, and name no algorithm. Turned
/// red by one told as another, or as a certificate that is not read.
#[test]
fn a_wrong_signature_and_a_peer_that_refuses_are_told_apart_from_an_unknown_algorithm() {
    let _library = library_sized(256 << 10);
    let root = Holder::root("root", p256());
    let forged = Holder::root("root", p256()).issue("end", false, p256());
    assert_eq!(
        told_of(&root, &[&forged], &forged.key),
        [
            "tls handshake: the peer's certificate is refused: no root this end trusts signed it, \
          or a signature of its chain is wrong"
        ]
    );

    let end = root.issue("end", false, p256());
    assert_eq!(
        told_of(&root, &[&end], &p256()),
        ["tls handshake: the peer's signature is not its certificate's key's"]
    );

    // The peer's one key signs by nothing this end offers.
    let end = root.issue("end", false, ed25519());
    assert_eq!(
        told_of(&root, &[&end], &end.key),
        ["tls handshake: the peer refused this end with alert 40"]
    );
}

/// A peer that refuses this end's certificate once this end's half of a TLS 1.3 handshake is over,
/// when the dial has returned a link, is told of with its alert, once however often the link is read
/// after it. Turned red by an alert told only while the handshake runs, or at each read.
#[test]
fn a_peer_that_refuses_this_ends_certificate_after_the_dial_is_told_once() {
    let _library = library_sized(256 << 10);
    set_logger();
    TOLD.take();
    let (own, stranger) = (Authority::new(), Authority::new());
    let served = own.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let client = own.issue(ExtendedKeyUsagePurpose::ClientAuth);
    let roots: &'static Trust = Box::leak(Box::new(
        Trust::roots(&own.root_pem(), Some(NOW_UNIX)).expect("the root"),
    ));
    let network = Network::new();
    let served = network.serve(server_config(&served, Some(&stranger)));
    let dial = TlsDial::chain(
        network.dial(),
        ChainTrust {
            identity: Some(&*Box::leak(Box::new(client.identity()))),
            roots: Some(roots),
            mutual: true,
            verify_name: false,
        },
    )
    .with_budget(HandshakeBudget {
        wait_ms: 100,
        waits: 50,
    });
    let mut stream = dial
        .dial(at(served.port))
        .expect("this end's half of the handshake is over");
    let mut buf = [0u8; 16];
    for _ in 0..2 {
        let read = network.until(|| stream.try_read(&mut buf).transpose());
        assert!(matches!(read, Some(Ok(0) | Err(_)) | None), "{read:?}");
    }
    assert_eq!(
        TOLD.take(),
        ["tls: the peer refused this end with alert 51"],
        "the two roots share a name, so the peer finds its own and the signature wrong"
    );
}

/// The certificate of a PEM bundle the library refuses for its algorithm is found by its place, and
/// a bundle of certificates the library reads has none. Turned red by a count that starts over, a
/// bundle read past its end, or a sound certificate taken for one.
#[test]
fn the_unread_certificate_of_a_bundle_is_found_by_its_place() {
    let _library = library_sized(256 << 10);
    let root = Holder::root("root", p256());
    let strange = Holder::root("strange root", ed25519());
    let unread = |held: &[&Holder]| {
        let text: String = held.iter().map(|one| one.cert.pem()).collect();
        let text = CString::new(text).expect("PEM has no NUL");
        Unread::of_pem(&text).map(|unread| unread.to_string())
    };
    assert_eq!(unread(&[&root, &root]), None);
    assert_eq!(
        unread(&[&root, &strange]),
        Some(format!("certificate 2 {SIGNED_WITH_ED25519}"))
    );
    assert_eq!(Unread::of_pem(c"no certificate"), None);
}

/// A key on a curve the library is built without is told by the curve and not by the kind of key,
/// which it does read, and an algorithm with no name here by its numbers alone. The kit's
/// library, whose one curve is P-256. Turned red by the key's kind told in the curve's place, or by
/// numbers read wrong.
#[cfg(not(feature = "rsa"))]
#[test]
fn a_key_on_an_unknown_curve_is_told_by_the_curve() {
    let _library = library_sized(256 << 10);
    let root = Holder::root("root", p256());
    let p384 = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P384_SHA384).expect("a key");
    let end = root.issue("end", false, p384);
    let text = CString::new(end.cert.pem()).expect("PEM has no NUL");
    assert_eq!(
        Unread::of_pem(&text).map(|unread| unread.to_string()),
        Some(
            "certificate 1 holds a key of 1.3.132.0.34, which this build does not read".to_owned()
        )
    );
}
