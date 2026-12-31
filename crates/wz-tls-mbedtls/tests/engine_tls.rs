// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative engine over `tls/`, both roles (step T3 of L6 in
//! `docs/capi-pico-on-coop-engine.md`): the listener binds a `tls/` port and takes the
//! connections that arrive as faces of its own, and a client dials one, exactly as over `tcp/`
//! (`wz-capi-coop`'s `tests/listen.rs`). Both ends are the engine, each stepped by a read task of
//! its own, so two threads reach the channel and the library's `host-lock` is what lets them.
//!
//! What is held: a session opens over a chain-verified `tls/` link and carries a put each way;
//! under mutual TLS a listener holds a face for each client whose chain it vouches for and none
//! for a client it does not; a client that does not trust the listener's root never opens; and a
//! pinned link (decision D1) carries a session whose zid is its key's zid.
#![cfg(all(feature = "vendored", feature = "host-lock"))]

use wz_test_panics as _;

mod common;

use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rcgen::ExtendedKeyUsagePurpose;

use common::{library, Authority, End};
use wz_capi_coop::arena::{
    admitted_faces, admitted_handshakes, AllocatorMemory, AnyMemory, OpenStorage, PlanFrom,
};
use wz_capi_coop::open_source::{Counted, OpenInput, RowText};
use wz_capi_coop::EngineHold;
use wz_capi_coop::{CoopConfig, OpenAsks, OpenError, OpenKeyIds, Session};
use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_posix::net::PosixUdpSocket;
use wz_runtime_posix::stream::PosixTcpDial;
use wz_runtime_posix::{PosixClock, PosixEntropy};
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::session_init_params::{KeepAliveConf, LinkRxConf, TxQueueConf};
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;
use wz_tls_mbedtls::channel::{Identity, Trust};
use wz_tls_mbedtls::stream::{AcceptBudget, ChainTrust, TlsDial};

const LOOPBACK: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

/// The host's links over the secure channel, read as the one type the engine composes of them.
type Links = <<IpLinks<
    PosixUdpSocket,
    PosixTcpDial,
    TlsDial<PosixTcpDial>,
    wz_runtime_coop::group_transport::NoGroups,
    wz_capi_coop::LinkCount,
> as wz_capi_coop::ComposedLinks>::Closed as wz_capi_coop::ComposedLinks>::Drawing<PosixEntropy>;
type Engine = Session<Links, PosixClock>;

fn clock_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

const ACCEPT: AcceptBudget = AcceptBudget {
    clock: clock_ms,
    timeout_ms: 5_000,
};

/// A config that dials nothing and listens on nothing: what a test states the endpoints of.
fn base_config() -> (CoopConfig, OpenAsks) {
    (
        CoopConfig {
            persistence: wz_capi_coop::OpenPersistence::default(),
            whatami: WhatAmI::Client,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: KeepAliveConf::PICO,
            sn_resolution: wz_session_core::policy::SnResolution::default(),
            link_rx: LinkRxConf::default(),
            tx_queue: TxQueueConf::pico_of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::defaults(),
            ),
            timeouts: SessionTimeouts::spec_defaults(),
            open_timeout_ms: 5_000,
            redial_ms: None,
            reconnect: wz_capi_coop::Reconnect::AT_ONCE,
            dial_from: wz_capi_coop::DialFrom::Listed,
            idle_wait_ms: 100,
            listen: Counted::default(),
            accept_pending:
                admitted_handshakes(&wz_session_core::limits::SessionLimits::defaults())
                    .expect("the build admits its own value"),
            listen_shares: Default::default(),
            max_faces: admitted_faces(&wz_session_core::limits::SessionLimits::defaults())
                .expect("the build admits its own value"),
            groups: 0,
            initial_final: wz_capi_coop::InitialFinal::NO_LINK,
            reply_keys: Default::default(),
            wire_dialect: Default::default(),
            liveliness_to_self: None,
            interest_timeout: None,
            gossip: None,
            node: None,
            node_at_south: None,
            transport_mode: None,
            lease_beside_read: None,
            region: None,
            traffic_policy: None,
            shared_memory: None,
            peer_slots: None,
            stats: None,
        },
        OpenAsks {
            endpoints: Counted::default(),
            dial_set: wz_capi_coop::DialSet::FirstAnswering,
            zid: Some(SessionZid::from_array([0xb1; 4])),
            owned_address: None,
            clock_moves: None,
            node_clock: None,
            process_rows: wz_session_core::process_limits::ProcessRows::BUILD,
            namespace: None,
            compression: None,
            usrpwd: None,
            pubkey: None,
            handshake_offer: None,
            max_links: None,
            scout_answer: None,
            sample_judge: None,
        },
    )
}

/// The session `config` opens over the secure channel `dial` makes, dialling the endpoints
/// `endpoints` and listening on `listen`.
fn open(
    dial: TlsDial<PosixTcpDial>,
    (config, asks): (CoopConfig, OpenAsks),
    endpoints: &[&str],
    listen: &[&str],
) -> Result<EngineHold<Engine>, OpenError> {
    let endpoints: Vec<_> = endpoints.iter().map(|text| RowText::of(text)).collect();
    let listen: Vec<_> = listen.iter().map(|text| RowText::of(text)).collect();
    Engine::assemble(
        IpLinks::new(LOOPBACK, PosixTcpDial::DEFAULT)
            .counted_by::<wz_capi_coop::LinkCount>()
            .with_tls(dial)
            .waited_by_owner()
            .closed()
            .drawing(),
        PosixClock,
        PosixEntropy,
        OpenInput::of(
            config,
            asks,
            &mut core::mem::MaybeUninit::uninit(),
            &wz_session_core::limits::SessionLimits::defaults(),
            &endpoints,
            &listen,
        ),
        SessionPolicy::defaults(),
        OpenKeyIds::none(),
        OpenStorage {
            memory: AnyMemory::of(&AllocatorMemory),
            plan: PlanFrom::config(),
        },
    )
    .and_then(Engine::open_assembled)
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

fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn identity(end: &End) -> &'static Identity {
    Box::leak(Box::new(end.identity()))
}

fn roots(authority: &Authority) -> &'static Trust {
    Box::leak(Box::new(
        Trust::roots(&authority.root_pem(), None).expect("the roots"),
    ))
}

/// The dial of a listener: presents `server`, and under mutual TLS requires a chain `authority`
/// vouches for.
fn listener_dial(server: &End, mutual_roots: Option<&Authority>) -> TlsDial<PosixTcpDial> {
    TlsDial::chain(
        PosixTcpDial::DEFAULT,
        ChainTrust {
            identity: Some(identity(server)),
            roots: mutual_roots.map(roots),
            mutual: mutual_roots.is_some(),
            verify_name: false,
        },
    )
    .with_accept(ACCEPT)
}

/// The dial of a client that verifies the listener's chain against `authority`, its name as the
/// address it dials, presenting `mutual_as` under mutual TLS.
fn client_dial(authority: &Authority, mutual_as: Option<&End>) -> TlsDial<PosixTcpDial> {
    TlsDial::chain(
        PosixTcpDial::DEFAULT,
        ChainTrust {
            identity: mutual_as.map(identity),
            roots: Some(roots(authority)),
            mutual: mutual_as.is_some(),
            verify_name: true,
        },
    )
}

/// A session that listens on a loopback `tls/` port the kernel picks and dials nothing, with the
/// endpoint it is bound to.
fn listening(dial: TlsDial<PosixTcpDial>, zid: SessionZid) -> (Stepped, String) {
    let (config, asks) = base_config();
    let engine = open(
        dial,
        (
            CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            },
            OpenAsks {
                zid: Some(zid),
                ..asks
            },
        ),
        &[],
        &["tls/127.0.0.1:0"],
    )
    .expect("the listener opens");
    let mut bound = None;
    engine.listening(|at| bound = Some(at.to_string()));
    let endpoint = bound.expect("one port is bound");
    (Stepped::new(engine), endpoint)
}

/// A client session that dials `endpoint`, or why it did not open.
fn client(
    dial: TlsDial<PosixTcpDial>,
    endpoint: &str,
    zid: SessionZid,
    open_timeout_ms: u64,
) -> Result<Stepped, OpenError> {
    let (config, asks) = base_config();
    open(
        dial,
        (
            CoopConfig {
                open_timeout_ms,
                ..config
            },
            OpenAsks {
                zid: Some(zid),
                ..asks
            },
        ),
        &[endpoint],
        &[],
    )
    .map(Stepped::new)
}

/// Declare a subscriber on `demo/t/**` and collect the payloads it hears.
fn hearing(session: &Engine) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            "demo/t/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                let into = into.clone();
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                })
            }),
        )
        .expect("the session declares the subscriber");
    heard
}

fn put(session: &Engine, payload: &[u8]) {
    session
        .publish_on_wire_all(
            "demo/t/x",
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
}

#[test]
fn a_session_opens_over_a_chain_verified_tls_link_and_carries_a_put_each_way() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let (listener, endpoint) = listening(listener_dial(&server, None), SessionZid::from([0xa1; 4]));
    assert!(
        endpoint.starts_with("tls/127.0.0.1:") && !endpoint.ends_with(":0"),
        "the endpoint names the scheme and the port the kernel picked: {endpoint}"
    );
    assert_eq!(listener.faces_up(), 0, "CONTROL: no face before a client");

    let at_listener = hearing(&listener);
    let peer = client(
        client_dial(&authority, None),
        &endpoint,
        SessionZid::from([0xc1; 4]),
        5_000,
    )
    .expect("the client opens over tls");
    eventually("the listener to hold the face", || listener.faces_up() == 1);
    let at_client = hearing(&peer);

    put(&peer, b"to-listener");
    eventually("the listener to hear the client", || {
        at_listener.lock().unwrap().len() == 1
    });
    assert_eq!(at_listener.lock().unwrap()[0], b"to-listener");

    // The listener's put reaches the client once the client's subscriber is declared there.
    eventually("the listener to know the client's subscriber", || {
        put(&listener, b"to-client");
        !at_client.lock().unwrap().is_empty()
    });
    assert_eq!(at_client.lock().unwrap()[0], b"to-client");
}

#[test]
fn under_mutual_tls_a_listener_holds_a_face_for_each_vouched_client_and_none_for_another() {
    let _library = library();
    let authority = Authority::new();
    let stranger = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let (listener, endpoint) = listening(
        listener_dial(&server, Some(&authority)),
        SessionZid::from([0xa1; 4]),
    );
    let heard = hearing(&listener);

    let mut peers = Vec::new();
    for id in [0xc1u8, 0xc2] {
        let own = authority.issue(ExtendedKeyUsagePurpose::ClientAuth);
        peers.push(
            client(
                client_dial(&authority, Some(&own)),
                &endpoint,
                SessionZid::from([id; 4]),
                5_000,
            )
            .expect("a vouched client opens"),
        );
    }
    eventually("the listener to hold both faces", || {
        listener.faces_up() == 2
    });
    for (peer, text) in peers.iter().zip([&b"first"[..], &b"second"[..]]) {
        put(peer, text);
    }
    eventually("the listener to hear both", || {
        heard.lock().unwrap().len() == 2
    });

    // A client whose chain the listener's roots do not vouch for never opens, and takes no face.
    let strange = stranger.issue(ExtendedKeyUsagePurpose::ClientAuth);
    let refused = client(
        client_dial(&authority, Some(&strange)),
        &endpoint,
        SessionZid::from([0xc3; 4]),
        1_500,
    );
    assert!(
        refused.is_err(),
        "a client the roots do not vouch for opened"
    );
    assert_eq!(listener.faces_up(), 2, "and the faces held stand");
}

#[test]
fn a_client_that_does_not_trust_the_listeners_root_never_opens() {
    let _library = library();
    let authority = Authority::new();
    let stranger = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let (listener, endpoint) = listening(listener_dial(&server, None), SessionZid::from([0xa1; 4]));

    let refused = client(
        client_dial(&stranger, None),
        &endpoint,
        SessionZid::from([0xc1; 4]),
        5_000,
    );
    assert!(
        matches!(refused, Err(OpenError::Unreachable(_))),
        "the listener's chain does not verify against these roots"
    );
    assert_eq!(listener.faces_up(), 0);

    // The refused handshake did not wedge the port: a client that trusts the root is taken.
    let _peer = client(
        client_dial(&authority, None),
        &endpoint,
        SessionZid::from([0xc2; 4]),
        5_000,
    )
    .expect("a client that trusts the root opens");
    eventually("the face to be up", || listener.faces_up() == 1);
}

/// A pinned dial: the identity is the zid, and the listener lists the port when it can accept.
fn pinned(identity: &'static Identity, accepts: bool) -> TlsDial<PosixTcpDial> {
    let dial = TlsDial::new(PosixTcpDial::DEFAULT, identity);
    if accepts {
        dial.with_accept(ACCEPT)
    } else {
        dial
    }
}

/// Under the pinned policy a session's zid is the zid of its key (decision D1), and the session
/// opens and carries a put as over any link. The binding itself is not a refusal at the
/// handshake: the session reports it (`SessionLinkActions::peer_identity_verified`) for the
/// consumers that need it (the lifecycle verbs), and the engine's port does not expose it, so a
/// zid the key does not name is not a refusal here and is not asserted as one.
#[test]
fn a_pinned_tls_link_carries_a_session_whose_zid_is_its_keys_zid() {
    let _library = library();
    let server_id: &'static Identity = Box::leak(Box::new(
        Identity::generate(c"CN=wz-pinned-listener").unwrap(),
    ));
    let client_id: &'static Identity = Box::leak(Box::new(
        Identity::generate(c"CN=wz-pinned-client").unwrap(),
    ));
    let (listener, endpoint) =
        listening(pinned(server_id, true), SessionZid::from(server_id.zid()));
    assert_eq!(listener.faces_up(), 0, "CONTROL: no face before a client");

    let peer = client(
        pinned(client_id, false),
        &endpoint,
        SessionZid::from(client_id.zid()),
        5_000,
    )
    .expect("a client that states its key's zid opens");
    eventually("the face to be up", || listener.faces_up() == 1);
    let heard = hearing(&listener);
    put(&peer, b"pinned");
    eventually("the listener to hear the client", || {
        heard.lock().unwrap().len() == 1
    });
}
