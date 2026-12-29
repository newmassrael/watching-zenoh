// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An RSA private key opens an identity in either PEM form it is written in. OpenSSL 3 writes
//! `BEGIN PRIVATE KEY` (PKCS#8) by default and the stock zenoh-pico examples carry
//! `BEGIN RSA PRIVATE KEY` (PKCS#1); the pinned Mbed TLS leaves the public half of a PKCS#8 RSA
//! key unset, so without the channel's completion the key could not be checked against its
//! certificate and the open failed with PSA's invalid-argument code (-135). The key is made here by the `openssl` tool, as
//! the host that runs the test has it, so no private key is kept in the repository.
//!
//! And a chain of such keys, an end certificate under an intermediate, is presented by a listener
//! and by a dial of mutual TLS, and a chain of three RSA-4096 certificates is taken from a peer:
//! the peer is rustls over a connection in memory. So are chains whose signatures are over SHA-384
//! or SHA-512 and chains whose keys are P-384.
#![cfg(all(feature = "rsa", unix))]

use wz_test_panics as _;

mod common;
#[path = "common/memory.rs"]
mod memory;

use std::ffi::CString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, MutexGuard};

use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, IsCa, KeyPair, KeyUsagePurpose,
    SignatureAlgorithm, PKCS_ECDSA_P256_SHA256, PKCS_ECDSA_P384_SHA384, PKCS_RSA_SHA256,
    PKCS_RSA_SHA384, PKCS_RSA_SHA512,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{ClientConfig, RootCertStore, ServerConfig};

use common::{library_sized, peer_details, NOW_UNIX};
use memory::{at, Network};
use wz_runtime_coop::stream_link::{StreamDial, StreamListen, StreamSocket};
use wz_session_core::credential_identity::zid_from_spki_der;
use wz_tls_mbedtls::channel::{Identity, Trust};
use wz_tls_mbedtls::stream::{AcceptBudget, ChainTrust, HandshakeBudget, TlsDial};

/// State the version of the `openssl` whose forms this run reads, in the run's own record: written
/// to the standard error itself, which the harness does not hold back from a test that passes. A
/// machine without the program fails here.
fn state_openssl_version() {
    let told = Command::new("openssl")
        .arg("version")
        .output()
        .expect("the openssl program is on PATH: its key files are this test's subject");
    assert!(told.status.success(), "openssl states no version");
    let version = String::from_utf8_lossy(&told.stdout);
    writeln!(std::io::stderr(), "rsa_key_forms reads {}", version.trim())
        .expect("the run's record takes a line");
}

fn openssl(dir: &Path, script: &str) {
    let status = Command::new("sh")
        .arg("-c")
        .arg(script)
        .current_dir(dir)
        .status()
        .expect("a shell runs");
    assert!(status.success(), "openssl step failed: {script}");
}

fn pem(dir: &Path, name: &str) -> CString {
    CString::new(std::fs::read(dir.join(name)).expect("the file openssl wrote"))
        .expect("PEM has no NUL")
}

/// The library, on an arena with room for every session of this file, held for the test.
fn library() -> MutexGuard<'static, ()> {
    library_sized(1 << 20)
}

/// A directory of the test's own, gone with it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("wz-rsa-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// `count` RSA keys of `bits` bits, made by `openssl`: the peer's library makes none. A
/// certificate one of them signs is signed over SHA-256.
fn rsa_keys(name: &str, bits: u32, count: usize) -> Vec<KeyPair> {
    rsa_keys_signing(name, bits, count, &PKCS_RSA_SHA256)
}

/// As [`rsa_keys`], each signing certificates by `signing`.
fn rsa_keys_signing(
    name: &str,
    bits: u32,
    count: usize,
    signing: &'static SignatureAlgorithm,
) -> Vec<KeyPair> {
    let dir = Scratch::new(name);
    (0..count)
        .map(|n| {
            let file = format!("{n}.pem");
            openssl(
                &dir.0,
                &format!(
                    "openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:{bits} -out {file}"
                ),
            );
            let text = std::fs::read_to_string(dir.0.join(&file)).expect("the key openssl wrote");
            KeyPair::from_pem_and_sign_algo(&text, signing).expect("an RSA key")
        })
        .collect()
}

/// Elliptic curve keys, each of its algorithm.
fn ec_keys<const N: usize>(signing: [&'static SignatureAlgorithm; N]) -> Vec<KeyPair> {
    signing
        .into_iter()
        .map(|alg| KeyPair::generate_for(alg).expect("a key"))
        .collect()
}

/// A root, and the certificates an end presents under it: its own first, each signed by the next
/// and the last by the root.
struct Chain {
    root: Certificate,
    presented: Vec<Certificate>,
    key: KeyPair,
}

impl Chain {
    /// A chain of `presented` certificates, each certificate's key the next of `keys`, round again
    /// past the last.
    fn of(keys: &[KeyPair], presented: usize) -> Self {
        let key = |n: usize| &keys[n % keys.len()];
        let params = |name: &str, names: &[&str]| {
            let names: Vec<String> = names.iter().map(ToString::to_string).collect();
            let mut params = CertificateParams::new(names).expect("parameters");
            let subject = &mut params.distinguished_name;
            subject.push(
                DnType::OrganizationName,
                "An organisation of an ordinary name",
            );
            subject.push(DnType::CommonName, name);
            params
        };
        let authority = |n: usize| {
            let mut params = params(&format!("authority {n}"), &[]);
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
            params
        };
        let root = authority(0).self_signed(key(0)).expect("a root");
        let mut made: Vec<Certificate> = Vec::new();
        for n in 1..=presented {
            let params = if n == presented {
                params("end", &["localhost"])
            } else {
                authority(n)
            };
            let issuer = made.last().unwrap_or(&root);
            let cert = params
                .signed_by(key(n), issuer, key(n - 1))
                .expect("a certificate of the chain");
            made.push(cert);
        }
        made.reverse();
        Self {
            root,
            presented: made,
            key: KeyPair::from_pem(&key(presented).serialize_pem()).expect("the end's key"),
        }
    }

    fn ders(&self) -> Vec<CertificateDer<'static>> {
        self.presented.iter().map(|c| c.der().clone()).collect()
    }

    /// The bytes of the certificates presented, DER.
    fn len(&self) -> usize {
        self.ders().iter().map(|der| der.len()).sum()
    }

    fn identity(&self) -> &'static Identity {
        let chain: String = self.presented.iter().map(Certificate::pem).collect();
        let c_string = |pem: String| CString::new(pem).expect("PEM has no NUL");
        let identity = Identity::from_pem(&c_string(chain), &c_string(self.key.serialize_pem()))
            .expect("the chain and its key");
        Box::leak(Box::new(identity))
    }

    fn trust(&self) -> &'static Trust {
        let root = CString::new(self.root.pem()).expect("PEM has no NUL");
        Box::leak(Box::new(
            Trust::roots(&root, Some(NOW_UNIX)).expect("the root"),
        ))
    }

    fn peers_roots(&self) -> RootCertStore {
        let mut roots = RootCertStore::empty();
        roots.add(self.root.der().clone()).expect("a root");
        roots
    }

    /// The peer as a client that takes this chain.
    fn peer_client(&self) -> Arc<ClientConfig> {
        let (provider, time) = peer_details();
        Arc::new(
            ClientConfig::builder_with_details(provider, time)
                .with_protocol_versions(&[&rustls::version::TLS13])
                .expect("TLS 1.3")
                .with_root_certificates(self.peers_roots())
                .with_no_client_auth(),
        )
    }

    /// The peer as a server that presents this chain and requires a client's under the same root
    /// where `mutual`.
    fn peer_server(&self, mutual: bool) -> Arc<ServerConfig> {
        let (provider, time) = peer_details();
        let builder = ServerConfig::builder_with_details(provider, time)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("TLS 1.3");
        let builder = if mutual {
            let verifier = WebPkiClientVerifier::builder(self.peers_roots().into());
            builder.with_client_cert_verifier(verifier.build().expect("a client verifier"))
        } else {
            builder.with_no_client_auth()
        };
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.serialize_der()));
        let config = builder.with_single_cert(self.ders(), key);
        Arc::new(config.expect("the server's configuration"))
    }

    /// Dial a peer that presents this chain, presenting it back under mutual TLS where `mutual`,
    /// and end the session: the certificate the peer was presented.
    fn dial_a_peer(&self, mutual: bool) -> Option<Vec<u8>> {
        let network = Network::new();
        let served = network.serve(self.peer_server(mutual));
        let dial = TlsDial::chain(
            network.dial(),
            ChainTrust {
                identity: mutual.then(|| self.identity()),
                roots: Some(self.trust()),
                mutual,
                verify_name: false,
            },
        )
        .with_budget(HandshakeBudget {
            wait_ms: 100,
            waits: 50,
        });
        let stream = dial.dial(at(served.port)).expect("the dial opens");
        stream.shutdown();
        served.ended().expect("the peer took the session")
    }
}

impl Chain {
    /// Listen for a peer that takes this chain, and serve the peer one exchange.
    fn listen_for_a_peer(&self) {
        let network = Network::new();
        let listener = TlsDial::chain(
            network.dial(),
            ChainTrust {
                identity: Some(self.identity()),
                roots: None,
                mutual: false,
                verify_name: false,
            },
        )
        .with_accept(AcceptBudget {
            clock: || 0,
            timeout_ms: 5_000,
        })
        .listen(at(0))
        .expect("the port opens");
        let client = network.ping(listener.local().port(), self.peer_client());
        let mut stream = network
            .until(|| listener.accepted().expect("the listener is sound"))
            .expect("the client takes the chain");
        let mut buf = [0u8; 16];
        let read = network.until(|| stream.try_read(&mut buf).expect("a read"));
        assert_eq!(read, Some(4));
        stream.write_all(&buf[..4]).expect("the echo leaves");
        client.ended().expect("the client verified the chain");
    }

    /// The chain proves its end both ways: a peer's is taken where it dials and where it listens,
    /// and this end's by a peer in each place.
    fn is_taken_by_both_ends(&self) {
        self.listen_for_a_peer();
        let presented = self.dial_a_peer(true);
        assert_eq!(
            presented.as_deref(),
            Some(self.presented[0].der().as_ref()),
            "the server verified the client's own certificate"
        );
    }
}

/// The most the certificates of a chain of two held while a message of this end's was 1,500 bytes.
const HELD_BY_1500: usize = 1_500 - (4 + 1 + 3) - 2 * 5;

/// A listener whose RSA-2048 end certificate is under an RSA-2048 intermediate presents both, and
/// a client of the root takes them; a dial under mutual TLS presents them to a server alike.
/// Turned red by a send buffer of 1,500 bytes (`MBEDTLS_SSL_OUT_CONTENT_LEN`).
#[test]
fn a_chain_of_two_rsa_certificates_is_presented_by_a_listener_and_by_a_mutual_dial() {
    let _library = library();
    let chain = Chain::of(&rsa_keys("two", 2048, 3), 2);
    assert!(
        chain.len() > HELD_BY_1500,
        "CONTROL: {} bytes are more than a message of 1,500 holds",
        chain.len()
    );

    chain.is_taken_by_both_ends();
}

/// Chains whose every certificate an RSA key signs over SHA-384 or over SHA-512, the root's and the
/// intermediate's among them, are read, presented and taken. Turned red by a library built without
/// the hash (`PSA_WANT_ALG_SHA_384`, `PSA_WANT_ALG_SHA_512`).
#[test]
fn a_chain_of_rsa_certificates_signed_over_sha_384_or_sha_512_is_taken_by_both_ends() {
    let _library = library();
    for (name, signing) in [("sha384", &PKCS_RSA_SHA384), ("sha512", &PKCS_RSA_SHA512)] {
        Chain::of(&rsa_keys_signing(name, 2048, 3, signing), 2).is_taken_by_both_ends();
    }
}

/// A chain of P-384 keys is read, presented and taken, the end's key signing its handshakes.
/// Turned red by a library built without the curve (`PSA_WANT_ECC_SECP_R1_384`).
#[test]
fn a_chain_of_p_384_keys_is_taken_by_both_ends() {
    let _library = library();
    Chain::of(&ec_keys([&PKCS_ECDSA_P384_SHA384; 3]), 2).is_taken_by_both_ends();
}

/// A P-256 end under an authority whose key is P-384, as an authority of the stronger curve issues
/// one: its own key is the driver's, its issuer's signature the library's. Turned red as the chain
/// of P-384 keys is, or by a P-256 key the driver no longer takes.
#[test]
fn a_p_256_end_under_a_p_384_authority_is_taken_by_both_ends() {
    let _library = library();
    let keys = ec_keys([&PKCS_ECDSA_P384_SHA384, &PKCS_ECDSA_P256_SHA256]);
    Chain::of(&keys, 1).is_taken_by_both_ends();
}

/// A peer's chain of three RSA-4096 certificates is taken: what a peer sends is bound by the
/// receive buffer, the protocol's longest record, not by what this end sends. One key signs them
/// all, as making a key of that length is what takes the time. Turned red by a receive buffer
/// (`MBEDTLS_SSL_IN_CONTENT_LEN`) the chain does not fit.
#[test]
fn a_peers_chain_of_three_rsa_4096_certificates_is_taken() {
    let _library = library();
    let chain = Chain::of(&rsa_keys("three", 4096, 1), 3);
    assert!(chain.len() > 3_000, "CONTROL: {} bytes", chain.len());
    assert_eq!(
        chain.dial_a_peer(false),
        None,
        "no certificate was asked for"
    );
}

#[test]
fn an_rsa_key_opens_an_identity_as_pkcs1_and_as_pkcs8_and_names_the_same_zid() {
    state_openssl_version();
    let dir = std::env::temp_dir().join(format!("wz-rsa-key-forms-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    openssl(
        &dir,
        "openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out pkcs8.pem \
         && openssl rsa -in pkcs8.pem -traditional -out pkcs1.pem \
         && openssl req -new -x509 -key pkcs8.pem -subj /CN=localhost -days 30 -out cert.pem \
         && openssl pkey -in pkcs8.pem -pubout -outform DER -out spki.der",
    );

    let _library = library();

    let cert = pem(&dir, "cert.pem");
    assert!(
        std::str::from_utf8(pem(&dir, "pkcs8.pem").to_bytes())
            .expect("PEM is text")
            .starts_with("-----BEGIN PRIVATE KEY-----"),
        "the PKCS#8 form is the one under test"
    );
    assert!(
        std::str::from_utf8(pem(&dir, "pkcs1.pem").to_bytes())
            .expect("PEM is text")
            .starts_with("-----BEGIN RSA PRIVATE KEY-----"),
        "the PKCS#1 form is the control"
    );

    let pkcs1 = Identity::from_pem(&cert, &pem(&dir, "pkcs1.pem")).expect("the PKCS#1 key opens");
    let pkcs8 = Identity::from_pem(&cert, &pem(&dir, "pkcs8.pem")).expect("the PKCS#8 key opens");
    let spki = std::fs::read(dir.join("spki.der")).expect("the public key openssl wrote");
    let named = zid_from_spki_der(&spki);

    assert_eq!(pkcs1.zid(), named, "the PKCS#1 key names the SPKI's zid");
    assert_eq!(pkcs8.zid(), named, "the PKCS#8 key names the SPKI's zid");
    std::fs::remove_dir_all(&dir).ok();
}
