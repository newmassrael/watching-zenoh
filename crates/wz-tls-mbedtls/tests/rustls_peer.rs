// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The channel's dial against the peer a zenoh router is: rustls 0.23 configured the way zenohd
//! 1.10.1's TLS link configures it with mutual TLS on (TLS 1.3 only, the ring provider, webpki's
//! client verifier over the `root_ca_certificate` it is given;
//! `io/zenoh-links/zenoh-link-tls/src/utils.rs` @
//! `let client_auth = WebPkiClientVerifier::builder(root_cert_store.into()).build()?;`).
//!
//! The router's certificate is self-signed over a P-256 key, as an operator makes one, and its
//! root store holds the dialling device's own self-signed certificate: that is how a router pins
//! a device by certificate. The dial must complete, each end must name the other's key, and
//! bytes must cross both ways through the stream the link would run over; a router that pins
//! another certificate must refuse the device. The connections are in memory and both ends run on
//! the test's thread (`common/memory.rs`).
//!
//! The channel runs here, so this links the library `vendored` builds.
#![cfg(feature = "vendored")]

use wz_test_panics as _;

mod common;
#[path = "common/memory.rs"]
mod memory;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, MutexGuard};

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig};

use common::{library, peer_details};
use memory::{at, Dial, Network};
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::session_drive::{Locator, SessionLinks};
use wz_runtime_coop::stream_link::{NoDial, StreamDial, StreamSocket};
use wz_runtime_posix::net::PosixUdpSocket;
use wz_session_core::credential_identity::zid_from_spki_der;
use wz_session_core::link::{BoxedLinkDriver, LinkEndsText};
use wz_tls_mbedtls::channel::{Identity, Zid};
use wz_tls_mbedtls::stream::{HandshakeBudget, TlsDial};

/// The library, held for the test, and a device identity.
fn device() -> (MutexGuard<'static, ()>, &'static Identity) {
    let guard = library();
    let id = Identity::generate(c"CN=wz-device").expect("the device's identity");
    (guard, Box::leak(Box::new(id)))
}

/// A router's identity, as an operator makes it: a P-256 key and a self-signed certificate, and
/// the zid the key names.
struct RouterIdentity {
    key: rcgen::KeyPair,
    cert: rcgen::Certificate,
}

impl RouterIdentity {
    fn generate() -> Self {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let cert = rcgen::CertificateParams::new(Vec::<String>::new())
            .expect("certificate parameters")
            .self_signed(&key)
            .expect("a self-signed certificate");
        Self { key, cert }
    }

    fn zid(&self) -> Zid {
        zid_from_spki_der(&self.key.public_key_der())
    }
}

/// zenohd's server configuration with mutual TLS on, pinning `root` (a certificate, DER).
fn router_config(own: &RouterIdentity, root: &[u8]) -> Arc<ServerConfig> {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(root.to_vec()))
        .expect("a self-signed certificate is a root the router can hold");
    let client_auth = WebPkiClientVerifier::builder(roots.into())
        .build()
        .expect("a client verifier");
    let (provider, time) = peer_details();
    let config = ServerConfig::builder_with_details(provider, time)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("TLS 1.3")
        .with_client_cert_verifier(client_auth)
        .with_single_cert(
            vec![own.cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(own.key.serialize_der())),
        )
        .expect("the router's configuration");
    Arc::new(config)
}

fn dial(network: &Network, device: &'static Identity) -> TlsDial<Dial> {
    TlsDial::new(network.dial(), device).with_budget(HandshakeBudget {
        wait_ms: 100,
        waits: 50,
    })
}

#[test]
fn a_device_dials_a_router_that_pins_its_certificate_and_each_names_the_others_key() {
    let (_library, device) = device();
    let network = Network::new();
    let router = RouterIdentity::generate();
    let served = network.serve(router_config(&router, device.certificate_der()));

    let mut stream = dial(&network, device)
        .dial(at(served.port))
        .expect("the channel opens");
    assert_eq!(
        stream.peer_zid(),
        Some(router.zid()),
        "the device names the router by the key the router proved"
    );
    assert_eq!(stream.suite(), Some("TLS1-3-AES-128-GCM-SHA256"));

    // A length and a batch, as the stream link writes them, and their echo.
    let batch = [0xa5u8; 1024];
    stream
        .write_all(&[&1024u16.to_le_bytes()[..], &batch[..]].concat())
        .expect("the batch leaves");
    let mut echoed = Vec::new();
    let mut buf = [0u8; 512];
    for _ in 0..100 {
        if echoed.len() == 2 + batch.len() {
            break;
        }
        stream.wait_readable(100);
        if let Some(n) = stream.try_read(&mut buf).expect("a read") {
            assert_ne!(n, 0, "the router ended the session early");
            echoed.extend_from_slice(&buf[..n]);
        }
    }
    assert_eq!(&echoed[..2], &1024u16.to_le_bytes());
    assert_eq!(&echoed[2..], &batch[..]);

    stream.shutdown();
    let presented = served.ended().expect("the router served");
    assert_eq!(
        presented.as_deref(),
        Some(device.certificate_der()),
        "the router verified the device's own certificate"
    );
}

#[test]
fn a_router_that_pins_another_certificate_refuses_the_device() {
    let (_library, device) = device();
    let network = Network::new();
    let router = RouterIdentity::generate();
    let stranger = RouterIdentity::generate();
    let served = network.serve(router_config(&router, stranger.cert.der()));

    // TLS 1.3 completes the client's handshake once it has sent its Finished, and the router's
    // verdict on the client's certificate follows it: the dial returns before the refusal can
    // reach the device, which finds it at its first read. No data ever comes.
    let mut stream = dial(&network, device)
        .dial(at(served.port))
        .expect("the client's half of the handshake completes");
    let mut buf = [0u8; 16];
    let read = network.until(|| stream.try_read(&mut buf).transpose());
    assert!(
        matches!(read, Some(Ok(0) | Err(_))),
        "the first read of a device the router refused ends its session: {read:?}"
    );
    assert!(served.ended().is_err(), "the router refused the handshake");
}

#[test]
fn a_tls_locator_opens_the_stream_link_over_the_channel_of_its_links() {
    let (_library, device) = device();
    let network = Network::new();
    let router = RouterIdentity::generate();
    let served = network.serve(router_config(&router, device.certificate_der()));

    // The heap profile's links, given the channel for `tls/`; a `tls/` locator reaches neither
    // their datagram sockets nor their plain dial.
    let links = IpLinks::<PosixUdpSocket, NoDial>::new(IpAddr::V4(Ipv4Addr::LOCALHOST), NoDial)
        .with_tls(dial(&network, device));
    let link = links
        .open_initiator(Locator::tls(at(served.port)))
        .expect("the secure stream link opens")
        .into_sink();
    assert_eq!(
        link.link_subject().and_then(|subject| subject.kind),
        Some(wz_session_core::link::LinkKind::Tls),
        "a `tls/` dial opened another kind of link"
    );
    assert_eq!(
        link.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
        Some(format!("tls/{}", at(served.port)).as_str())
    );
    assert_eq!(
        link.peer_credential_zid(),
        Some(router.zid()),
        "the link hands the session the key the router proved"
    );

    link.close(wz_session_core::link::CloseWait::Room);
    let presented = served
        .ended()
        .expect("the router served until the device ended the session");
    assert_eq!(presented.as_deref(), Some(device.certificate_der()));
}
