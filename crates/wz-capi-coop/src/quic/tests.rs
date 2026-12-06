// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use std::net::{Ipv4Addr, SocketAddr};
use std::thread;
use std::time::{Duration, Instant};
use std::vec::Vec;

use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    SanType,
};
use wz_link_quic::QuicError;
use wz_runtime_coop::quic_link::QuicOpen;
use wz_runtime_coop::stream_link::{DialPeer, StreamListen, StreamSocket};
use wz_runtime_posix::net::PosixUdpSocket;
use wz_session_core::locator::QuicStreams;
use wz_session_core::transport_refusal::LinkOpenError;

use super::*;

/// A root's PEM, and the PEM chain and key of a server it issued for 127.0.0.1.
struct Pem {
    root: Vec<u8>,
    chain: Vec<u8>,
    key: Vec<u8>,
}

fn pem() -> Pem {
    let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let mut params = CertificateParams::new(Vec::<std::string::String>::new()).expect("params");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = std::vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca = params.self_signed(&ca_key).expect("a root");
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let mut params = CertificateParams::new(Vec::<std::string::String>::new()).expect("params");
    params
        .subject_alt_names
        .push(SanType::IpAddress(Ipv4Addr::LOCALHOST.into()));
    params.extended_key_usages = std::vec![ExtendedKeyUsagePurpose::ServerAuth];
    let cert = params.signed_by(&key, &ca, &ca_key).expect("a server");
    Pem {
        root: ca.pem().into_bytes(),
        chain: cert.pem().into_bytes(),
        key: key.serialize_pem().into_bytes(),
    }
}

/// A config that dials with `roots` and listens with `listen`'s pair.
fn config(roots: Option<&Pem>, listen: Option<&Pem>) -> CapiTlsConfig {
    CapiTlsConfig {
        root_ca_pem: roots.map(|pem| pem.root.clone()),
        listen_cert_pem: listen.map(|pem| pem.chain.clone()),
        listen_key_pem: listen.map(|pem| pem.key.clone()),
        verify_name_on_connect: true,
        ..CapiTlsConfig::default()
    }
}

fn host(config: &CapiTlsConfig) -> QuicHost<PosixUdpSocket> {
    QuicHost::new((), quic_tls(config).expect("the config's TLS"))
}

const LOOPBACK: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// Whether a dial of `dialler` reaches a listener of `listener` and the listener takes it, within
/// five seconds: `Err` with the dial's failure. The connection the listener takes is held until
/// the dial is answered, as a link holds it: dropping it closes it under the dial.
fn reaches(
    dialler: &QuicHost<PosixUdpSocket>,
    listener: &QuicHost<PosixUdpSocket>,
) -> Result<(), QuicError> {
    let listening = listener
        .listen(LOOPBACK, QuicStreams::DEFAULT.into())
        .expect("a listener");
    let mut dial = dialler
        .dial(
            listening.local(),
            QuicStreams::DEFAULT.into(),
            DialPeer::NONE,
        )
        .expect("a dial");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut taken = None;
    loop {
        // Every call drives the listener's endpoint, which the connection it took shares.
        if let Some(connection) = listening.accept().expect("a sound listener") {
            taken = Some(connection);
        }
        if dial.connected()? && taken.is_some() {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "no answer within the bound");
        thread::sleep(Duration::from_millis(1));
    }
}

/// The config's material makes the dial and the listener of a `quic/` link that meet over the
/// host's sockets, and a dial whose roots do not reach the listener's chain is refused. Turned red
/// by a dial or a listener made from the other role's material, or one that takes a chain no root
/// vouches for.
#[test]
fn a_configs_material_makes_the_quic_dial_and_listener_that_meet() {
    let ours = pem();
    let theirs = pem();
    let both = host(&config(Some(&ours), Some(&ours)));
    assert_eq!(reaches(&both, &both), Ok(()));
    let stranger = host(&config(Some(&theirs), None));
    assert!(reaches(&stranger, &both).is_err());
}

/// A role whose material the config does not give is not carried: no listener without a pair, and
/// half a pair or a mutual listener without roots refuses the value. Turned red by a listener made
/// with no certificate, or half a pair taken for none.
#[test]
fn a_role_the_config_gives_no_material_for_is_refused() {
    let ours = pem();
    let dial_only = host(&config(Some(&ours), None));
    assert!(matches!(
        dial_only.listen(LOOPBACK, QuicStreams::DEFAULT.into()),
        Err(LinkOpenError::Unsupported)
    ));
    let half = CapiTlsConfig {
        listen_cert_pem: Some(ours.chain.clone()),
        ..CapiTlsConfig::default()
    };
    assert!(matches!(quic_tls(&half), Err(HostTlsError::Config(_))));
    let mutual = CapiTlsConfig {
        require_client_auth: true,
        ..config(None, Some(&ours))
    };
    assert!(matches!(quic_tls(&mutual), Err(HostTlsError::Config(_))));
}

/// A PEM of the material that makes nothing is refused with which PEM it is and its reader's own
/// error, apart from the library's refusal: a chain cut before its end, a key PEM that holds no
/// key, and roots cut before their end; the whole material is the control. Turned red by
/// `RustlsTls::identity` or `RustlsTls::roots` folding a material error into `HostTlsError::Tls`.
#[test]
fn a_pem_that_makes_nothing_is_refused_by_which_pem_and_why() {
    use wz_tls_rustls::{MaterialCause, MaterialPart};

    let ours = pem();
    assert!(
        quic_tls(&config(Some(&ours), Some(&ours))).is_ok(),
        "CONTROL"
    );
    let cut = |pem: &[u8]| {
        let text = core::str::from_utf8(pem).expect("PEM text");
        text[..text.rfind("-----END").expect("an end marker")]
            .as_bytes()
            .to_vec()
    };
    let refused = |config: &CapiTlsConfig| match quic_tls(config) {
        Err(HostTlsError::Material(error)) => Some((error.part, error.cause)),
        _ => None,
    };
    let chain = CapiTlsConfig {
        listen_cert_pem: Some(cut(&ours.chain)),
        ..config(Some(&ours), Some(&ours))
    };
    assert!(matches!(
        refused(&chain),
        Some((MaterialPart::Chain, MaterialCause::Pem(_)))
    ));
    let key = CapiTlsConfig {
        listen_key_pem: Some(ours.chain.clone()),
        ..config(Some(&ours), Some(&ours))
    };
    assert!(matches!(
        refused(&key),
        Some((MaterialPart::Key, MaterialCause::Pem(_)))
    ));
    let roots = CapiTlsConfig {
        root_ca_pem: Some(cut(&ours.root)),
        ..config(Some(&ours), Some(&ours))
    };
    assert!(matches!(
        refused(&roots),
        Some((MaterialPart::Roots, MaterialCause::Pem(_)))
    ));
}
