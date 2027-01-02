// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over a `dtls/` link of the host's loopback: one listens and one dials the endpoint
//! it bound, the host's links composed with `dtls/` links as an ABI composes them (placed beside
//! the sockets a `dtls/` link holds, wrapped by `DtlsLinks`), each end's key its own endpoint's.
//! Puts cross both ways, one of them past what one record carries; a client of another key opens
//! no link. Each session is stepped by its read task, as an ABI's session is.

use std::net::Ipv4Addr;
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_platform::tls_material::{
    CapiTlsConfig, EndpointTls, PskMaterial, SessionTls, TlsPsk, TlsRole,
};
use wz_runtime_posix::host;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, host_links, HostLinks};
use crate::tls::dtls::{with_dtls, DtlsCalls, DtlsSockets, HostDtls, WithDtls};
use crate::{ComposedLinks, CoopConfig, EngineHold, Session};

/// The place of the host's sockets with the sockets of a `dtls/` link beside them.
type Place =
    crate::OneOf<<HostLinks as ComposedLinks>::Place, DtlsSockets<host::UdpSocket, host::Clock>>;

/// Every socket the host's links and the `dtls/` links beside them hold has a rank in [`Place`],
/// each read off the stack that holds it, so neither opens a link the place refuses. Turned red
/// by a place that leaves out the sockets of either stack.
#[test]
fn every_socket_the_links_hold_has_a_rank_in_their_place() {
    use crate::held_sockets::{unranked, HeldSockets};
    let host = HostLinks::held();
    let dtls = crate::tls::dtls::held::<host::UdpSocket, host::Clock>();
    let held = [host.as_ref(), dtls.as_slice()].concat();
    assert!(held.len() > dtls.len(), "the host's links hold sockets");
    assert_eq!(
        unranked::<Place>(&held).collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    assert_eq!(
        unranked::<<HostLinks as ComposedLinks>::Place>(&held).collect::<Vec<_>>(),
        [
            "a dtls/ dial's sealed socket",
            "a dtls/ port's peer's socket"
        ],
        "CONTROL: the host's place alone ranks no dtls/ socket"
    );
}

/// The host's links placed in [`Place`], with `dtls/` links beside them.
type Links = WithDtls<<HostLinks as ComposedLinks>::PlacedIn<Place>, host::UdpSocket, host::Clock>;

type Engine = Session<Links, host::Clock>;

/// What a subscriber hears, each sample's key and payload.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

const KEY: &[u8] = b"0123456789abcdef0123456789abcdef";

/// The material of an endpoint of `key`, named by `wz-node`.
fn keyed(key: &[u8]) -> CapiTlsConfig {
    CapiTlsConfig {
        psk: PskMaterial::of(TlsPsk {
            key: key.to_vec().into(),
            identity: b"wz-node".to_vec(),
            takes_tls12: false,
        }),
        ..CapiTlsConfig::default()
    }
}

/// The text of `endpoint`'s row, which its key is found by.
fn row_of(endpoint: &str) -> String {
    let mut row = wz_session_core::locator_directory::LocatorText::new();
    assert!(crate::open_source::RowText::of(endpoint).write(&mut row));
    row.as_str().to_owned()
}

/// The open of a session over the host's links and its `dtls/` links under `config`, each of its
/// endpoints of the key `key`, as an edge that read the key off each endpoint hands them.
fn try_open(
    config: crate::tests::Stated,
    key: &[u8],
) -> Result<EngineHold<Engine>, crate::OpenError> {
    let policy = crate::engine::resolve_policy(&config);
    let dials = config
        .dials()
        .iter()
        .enumerate()
        .map(|(row, endpoint)| (TlsRole::Dial, row, endpoint));
    let listens = config
        .listens()
        .iter()
        .enumerate()
        .map(|(row, endpoint)| (TlsRole::Listen, row, endpoint));
    let tls = SessionTls {
        session: CapiTlsConfig::default(),
        endpoints: dials
            .chain(listens)
            .map(|(role, row, endpoint)| EndpointTls {
                endpoint: row_of(endpoint),
                row,
                role,
                tls: keyed(key),
                dials: true,
                handshake_timeout_ms: None,
            })
            .collect(),
        ..SessionTls::default()
    };
    let dtls = HostDtls::from_session(
        (),
        Ipv4Addr::LOCALHOST.into(),
        &tls,
        host::Clock,
        DtlsCalls::every(),
    )
    .unwrap_or_else(|_| panic!("the endpoints' keys"));
    let links = host_links(Ipv4Addr::LOCALHOST, host::TcpDial::DEFAULT)
        .waited_by_owner()
        .placed_in::<Place>();
    let links = with_dtls(links, dtls).waited_by_owner();
    Engine::open_stated_under(links, host::Clock, host::Entropy, config, policy)
}

/// [`try_open`], which opens.
fn open_on(config: crate::tests::Stated, key: &[u8]) -> EngineHold<Engine> {
    try_open(config, key).unwrap_or_else(|refused| panic!("the session opens: {refused:?}"))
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
fn hear(engine: &Engine, pattern: &str) -> Heard {
    let heard: Heard = Arc::default();
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            pattern,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                }),
            ),
        )
        .expect("the session declares");
    heard
}

/// Whether `heard` holds `payload` on `key`.
fn holds(heard: &Mutex<Vec<(String, Vec<u8>)>>, key: &str, payload: &[u8]) -> bool {
    heard
        .lock()
        .unwrap()
        .iter()
        .any(|(at, got)| at == key && got == payload)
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
    while !holds(heard, key, payload) {
        assert!(Instant::now() < stalled, "STALL: {key} was not heard");
        from.publish_on_wire_all(key, &WireKey::literal(), payload, &remote)
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A listener on `dtls/127.0.0.1:0` of `KEY` and the endpoint it bound.
fn listener() -> (Stepped, String) {
    listener_on("dtls/127.0.0.1:0")
}

/// A listener on `endpoint` of `KEY` and the endpoint it bound.
fn listener_on(endpoint: &str) -> (Stepped, String) {
    let listener = Stepped::new(open_on(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![endpoint.to_owned()]),
        KEY,
    ));
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    (listener, endpoint)
}

/// A client that dials `endpoint` with `key`.
fn client_of(endpoint: &str, key: &[u8], zid: u8) -> Stepped {
    Stepped::new(open_on(
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(zid),
                ..asks
            })
            .dial(vec![endpoint.to_owned()]),
        key,
    ))
}

/// Two sessions of one key joined by a `dtls/` link exchange puts both ways, one of them past
/// what one record carries, and the listener's endpoint is answered as a `dtls/` one. Turned red
/// by a stack that hands a `dtls/` locator to the host's `udp/` links (no handshake, no put
/// crosses), a port that hands a peer's records up sealed, a link whose MTU is the `udp/` one
/// (the put of many bytes is never carried whole), or a port that answers its endpoint as `udp/`.
#[test]
fn two_sessions_over_dtls_exchange_puts() {
    let (listener, endpoint) = listener();
    assert!(endpoint.starts_with("dtls/127.0.0.1:"), "{endpoint}");
    let at_lab = hear(&listener, "lab/**");
    let client = client_of(&endpoint, KEY, 0xc1);
    let back = hear(&client, "back/**");
    put_until_heard(&client, "lab/few", b"a few bytes", &at_lab);
    // Past one record and one batch: carried as fragments.
    let many = vec![0x5Au8; 3_000];
    put_until_heard(&client, "lab/many", &many, &at_lab);
    put_until_heard(&listener, "back/rig", b"reply", &back);
}

/// A listener named by a `tls/` endpoint whose transport is `dtls` opens the datagram port a
/// `dtls/` one does, and hears a client of its key. Turned red by a port the open does not count
/// as a datagram one, which finds no slots lent and refuses the open.
#[test]
fn a_tls_endpoint_of_the_dtls_transport_listens_as_a_dtls_one() {
    let (listener, endpoint) = listener_on("tls/127.0.0.1:0#transport=dtls");
    assert!(endpoint.starts_with("dtls/127.0.0.1:"), "{endpoint}");
    let at_lab = hear(&listener, "lab/**");
    let client = client_of(&endpoint, KEY, 0xc4);
    put_until_heard(&client, "lab/few", b"a few bytes", &at_lab);
}

/// A client of another key opens no link to the listener: its one link's handshake never proves
/// the listener's key, so its open is refused for that endpoint, while a client of the listener's
/// key, opened after it, is heard. Turned red by a link made before its peer proved the key.
#[test]
fn a_client_of_another_key_is_heard_by_no_listener() {
    let (listener, endpoint) = listener();
    let at_lab = hear(&listener, "lab/**");
    let other = try_open(
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc2),
                ..asks
            })
            .dial(vec![endpoint.clone()]),
        b"fedcba9876543210fedcba9876543210",
    );
    assert!(
        matches!(other, Err(crate::OpenError::Unreachable(_))),
        "a client of another key opens no link: {:?}",
        other.as_ref().err()
    );
    let own = client_of(&endpoint, KEY, 0xc3);
    put_until_heard(&own, "lab/own", b"own", &at_lab);
}
