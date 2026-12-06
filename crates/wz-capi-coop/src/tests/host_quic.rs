// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over a QUIC connection of the host's loopback: one listens on `quic/` and one
//! dials the endpoint it bound, the host's links composed with `quic/` links as an ABI composes
//! them (placed beside a QUIC connection, wrapped by `QuicLinks`), under one TLS block for both
//! ends. Puts cross both ways, one of them past what one datagram carries. Each session is stepped
//! by its read task, as an ABI's session is.

use std::net::Ipv4Addr;
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    SanType,
};
use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_platform::tls_material::CapiTlsConfig;
use wz_runtime_posix::net::PosixUdpSocket;
use wz_runtime_posix::stream::PosixTcpDial;
use wz_runtime_posix::{PosixClock, PosixEntropy};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, host_links, HostLinks};
use crate::quic::{quic_tls, QuicConnection, QuicHost, QuicLinks};
use crate::{ComposedLinks, CoopConfig, CoopEngine, EngineHold};

/// The place of the host's sockets with a QUIC connection beside them.
type Place = crate::OneOf<<HostLinks as ComposedLinks>::Place, QuicConnection<PosixUdpSocket>>;

/// The host's links placed in [`Place`], with `quic/` links beside them.
type Links = QuicLinks<
    <HostLinks as ComposedLinks>::PlacedIn<Place>,
    QuicHost<PosixUdpSocket>,
    crate::LinkCount,
>;

type Engine = CoopEngine<Links, PosixClock>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The TLS block of both ends: the roots of an authority, and the chain and key of a server it
/// issued for 127.0.0.1, which a dial of that address checks.
fn tls() -> CapiTlsConfig {
    let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca = params.self_signed(&ca_key).expect("a root");
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
    params
        .subject_alt_names
        .push(SanType::IpAddress(Ipv4Addr::LOCALHOST.into()));
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let cert = params.signed_by(&key, &ca, &ca_key).expect("a server");
    CapiTlsConfig {
        root_ca_pem: Some(ca.pem().into_bytes()),
        listen_cert_pem: Some(cert.pem().into_bytes()),
        listen_key_pem: Some(key.serialize_pem().into_bytes()),
        verify_name_on_connect: true,
        ..CapiTlsConfig::default()
    }
}

/// The open of a session over the host's links and its QUIC connections, under `config` and the
/// TLS of `material`.
fn open_on(config: CoopConfig, material: &CapiTlsConfig) -> EngineHold<Engine> {
    let policy = crate::engine::resolve_policy(&config);
    let links = host_links(Ipv4Addr::LOCALHOST, PosixTcpDial)
        .waited_by_owner()
        .placed_in::<Place>();
    let host = QuicHost::new((), quic_tls(material).expect("the config's TLS"));
    let links = QuicLinks::new((), host)
        .counted_by::<crate::LinkCount, _>(links)
        .waited_by_owner();
    Engine::open_with_policy(links, PosixClock, PosixEntropy, config, policy)
        .expect("the session opens")
}

/// A session whose read task is running, closed when it is let go of.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }
}

impl Deref for Stepped {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.0
    }
}

impl Drop for Stepped {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
    }
}

/// What a subscriber of `engine` on `pattern` hears, each sample's key and payload.
fn hear(engine: &Engine, pattern: &str) -> Arc<Mutex<Vec<(String, Vec<u8>)>>> {
    let heard: Arc<Mutex<Vec<(String, Vec<u8>)>>> = Arc::default();
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            pattern,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                }),
            },
        )
        .expect("the session declares");
    heard
}

/// Put `payload` on `key` from `from` until `heard` holds it, each put a while after the last:
/// a link that is not reliable may lose one.
fn put_until_heard(
    from: &Engine,
    key: &str,
    payload: &[u8],
    heard: &Mutex<Vec<(String, Vec<u8>)>>,
) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let stalled = Instant::now() + STALL;
    while !heard
        .lock()
        .unwrap()
        .iter()
        .any(|(at, got)| at == key && got == payload)
    {
        assert!(Instant::now() < stalled, "STALL: {key} was not heard");
        from.publish_on_wire_all(key, &WireKey::literal(), payload, &remote)
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A listener on `quic/127.0.0.1:0` with `metadata` after it and a client that dials the endpoint
/// it bound: the endpoint is answered as bound, and a put of a few bytes and one of many cross
/// from the client, and a put back from the listener.
fn two_sessions_exchange_puts_over(metadata: &str) -> String {
    let material = tls();
    let listener = Stepped::new(open_on(
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![format!("quic/127.0.0.1:0{metadata}")],
            ..client_config()
        },
        &material,
    ));
    let endpoint = listener.listening().pop().expect("one port is bound");
    let at_lab = hear(&listener, "lab/**");
    let client = Stepped::new(open_on(
        CoopConfig {
            endpoints: vec![endpoint.clone()],
            zid: config_zid(0xc1),
            ..client_config()
        },
        &material,
    ));
    let back = hear(&client, "back/**");
    put_until_heard(&client, "lab/few", b"a few bytes", &at_lab);
    // Past one datagram and one batch: carried as fragments.
    let many = vec![0x5Au8; 3_000];
    put_until_heard(&client, "lab/many", &many, &at_lab);
    put_until_heard(&listener, "back/rig", b"reply", &back);
    endpoint
}

/// Two sessions joined by a link of QUIC datagrams alone (`rel=0`) exchange puts both ways, one
/// of them past what a datagram carries, and the listener's endpoint is answered with its `rel=0`.
/// Turned red by a link of datagrams that writes a frame on a stream the connection does not have
/// (no put crosses), a batch sized past a datagram (the put of many bytes is lost every time), or
/// a listener that binds a streamed link for `rel=0`.
#[cfg(feature = "quic-datagram")]
#[test]
fn two_sessions_over_quic_datagrams_exchange_puts() {
    let endpoint = two_sessions_exchange_puts_over("?rel=0");
    assert!(endpoint.starts_with("quic/127.0.0.1:"), "{endpoint}");
    assert!(endpoint.ends_with("?rel=0"), "{endpoint}");
}

/// The CONTROL of the link of datagrams: the same sessions and puts over the streamed `quic/`
/// link, whose endpoint carries no `rel`.
#[test]
fn two_sessions_over_streamed_quic_exchange_puts() {
    let endpoint = two_sessions_exchange_puts_over("");
    assert!(endpoint.starts_with("quic/127.0.0.1:"), "{endpoint}");
    assert!(!endpoint.contains("rel="), "{endpoint}");
}
