// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over a `tls/` link of the host's loopback: one listens and one dials the endpoint
//! it bound, the host's links under the secure channel an ABI gives them (`with_tls`), each
//! session stepped by its read task, as an ABI's session is. What is read is how the listener's
//! read waits while its port is open.

use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::ops::Deref;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_host_test_support::stall::until;
use wz_platform::secret_bytes::SecretBytes;
use wz_platform::tls_material::CapiTlsConfig;
use wz_runtime_coop::stream_link::{StreamDial, StreamListen, Taken};
use wz_runtime_coop::tls_stream::{
    ChannelError, ChannelPolicy, DialName, PolicyError, Refused, Role,
};
use wz_runtime_posix::host;
use wz_session_core::credential_identity::zid_from_wire;
use wz_session_core::link_life::LinkPhase;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::WhatAmI;

use super::sim::{Sim, SimTcpDial, SESSION_HOST};
use super::{client_config, config_zid, tls_material, warnings};
use crate::tls::{DefaultChannel, HostChannel, HostTls, HostTlsError, PemFault};
use crate::{ComposedLinks, CoopConfig, EngineHold, Session};

/// The host's links with their `tls/` links over the secure channel of the build.
type Links = <<<wz_runtime_posix::host::Links<crate::LinkCount> as ComposedLinks>::WithTls<
    HostTls<host::TcpDial, host::Clock>,
> as ComposedLinks>::Closed as ComposedLinks>::Drawing<host::Entropy>;

type Engine = Session<Links, host::Clock>;

/// What a subscriber hears, each sample's key and payload.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The listener's wait bound: long, so a read that spends it is told from one woken at once.
const BOUND_MS: u32 = 2_000;

/// The open of a session over the host's links and their `tls/` links, under `config` and the
/// TLS of `material`.
fn open_on(config: crate::tests::Stated, material: &CapiTlsConfig) -> EngineHold<Engine> {
    let policy = crate::engine::resolve_policy(&config);
    let tls = HostTls::from_config(host::TcpDial::DEFAULT, material, 10_000, &host::Clock)
        .unwrap_or_else(|_| panic!("the config's TLS"));
    let links = wz_runtime_posix::host::Links::new(Ipv4Addr::LOCALHOST, host::TcpDial::DEFAULT)
        .counted_by::<crate::LinkCount>()
        .with_tls(tls)
        .closed()
        .waited_by_owner()
        .drawing();
    Engine::open_stated_under(links, host::Clock, host::Entropy, config, policy)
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

/// Put `payload` on `key` from `from` until `heard` holds it, each put a while after the last.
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

/// A listener on `tls/127.0.0.1:0` whose read waits at most [`BOUND_MS`], the endpoint it
/// bound, a client that dialled it, and what the listener hears on `lab/**`, a first put heard.
fn listener_and_client(material: &CapiTlsConfig) -> (Stepped, String, Stepped, Heard) {
    listener_and_dialler(material, material)
}

/// [`listener_and_client`] whose two sessions' links are each made of material of its own.
fn listener_and_dialler(
    listens: &CapiTlsConfig,
    dials: &CapiTlsConfig,
) -> (Stepped, String, Stepped, Heard) {
    let listener = Stepped::new(open_on(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                idle_wait_ms: BOUND_MS,
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec!["tls/127.0.0.1:0".to_owned()]),
        listens,
    ));
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let at_lab = hear(&listener, "lab/**");
    let client = Stepped::new(open_on(
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![endpoint.clone()]),
        dials,
    ));
    put_until_heard(&client, "lab/first", b"first", &at_lab);
    (listener, endpoint, client, at_lab)
}

/// The passes the listener's read gathered whole over `for_ms`.
fn gathers_over(listener: &Engine, for_ms: u64) -> usize {
    let from = listener.takes.pass_gathers.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(for_ms));
    listener.takes.pass_gathers.load(Ordering::SeqCst) - from
}

/// A `tls/` listener's read waits for input past a look between the puts of a client, and gathers
/// almost no pass while nothing comes: its port, with no handshake under way, is asked once a
/// wait finds a connection on it, and waited on by its socket. Turned red by a secure port that
/// is asked at every step (`TlsListener::asked_when_ready` false, or not passed through
/// `StreamPort` or the ABI's timed listener), which owes the session a look at each step and
/// bounds every read's wait at a look, or one that gives no wait (`TlsListener::input_wait`
/// none), which has the read look again each millisecond.
#[test]
fn a_tls_listener_s_read_waits_past_a_look_between_puts() {
    let material = tls_material();
    let (listener, _endpoint, client, at_lab) = listener_and_client(&material);
    let idle = gathers_over(&listener, 500);
    let kept_before = listener.takes.waits_past_look.load(Ordering::SeqCst);
    for n in 0u32..20 {
        put_until_heard(&client, "lab/n", &n.to_le_bytes(), &at_lab);
    }
    let kept = listener.takes.waits_past_look.load(Ordering::SeqCst) - kept_before;
    assert!(
        kept > 0,
        "the listener's read waited past a look between puts"
    );
    assert!(
        idle < 50,
        "{idle} passes gathered in 500 ms with nothing coming"
    );
}

/// The client reads, by the row of its `tls/` link, the common name of the certificate the
/// listener presented, as zenoh's TLS link names its peer
/// (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @ `get_server_cert_common_name(tls_conn)`);
/// the listener, whose client presented no certificate, reads none. Turned red by a link whose
/// subject keeps no name of its peer (`StreamFlow::erased_in`), or a face's record that does not
/// copy it (`UpFacts::of_actions`).
#[cfg(feature = "link-accessors")]
#[test]
fn a_tls_link_names_the_common_name_its_peer_presented() {
    let material = tls_material();
    let (listener, _, client, _) = listener_and_client(&material);
    let name = |engine: &Engine| {
        let (row, _) = engine.face_link_at(0).expect("a link");
        engine.with_said_link(row.said, |said| said.cert_common_name.map(str::to_owned))
    };
    assert_eq!(
        name(&client),
        Some(Some(super::SERVER_COMMON_NAME.to_owned())),
        "the listener's certificate"
    );
    assert_eq!(name(&listener), Some(None), "the client presented none");
}

/// A node named apart from the config, as a scouting names the one that answered, is dialled over
/// `tls/` with the material the session was opened with, and comes up as a face of its own.
/// CONTROL: the session holds no peer before it. Turned red by a dial of a named endpoint that
/// does not run over the secure channel of the session's links.
#[test]
fn a_node_named_by_a_tls_locator_is_reached_over_the_sessions_tls() {
    let material = tls_material();
    let peer = |zid: u8| {
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(zid),
                ..asks
            })
    };
    let found = Stepped::new(open_on(
        peer(0xa4).listen(vec!["tls/127.0.0.1:0".to_owned()]),
        &material,
    ));
    let locator = crate::tests::listened(&found)
        .pop()
        .expect("one port is bound");
    let finder = Stepped::new(open_on(
        peer(0xa5).listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        &material,
    ));
    let reaches = || {
        let mut held = false;
        wz_capi_port::each_peer(&*finder, |peer| held |= peer.zid.as_slice() == [0xa4; 4]);
        held
    };
    assert!(
        !reaches(),
        "CONTROL: the finder holds a peer it did not dial"
    );
    finder
        .attach_face_for(&locator, zid_from_wire(&[0xa4; 4]).expect("a node's zid"))
        .expect("the finder dials the node");
    // The face the dial gave the node is the only one this session has, at the first place: a session
    // that listens and names no endpoint to dial keeps no row of the dial role. Once that face is
    // gone, its node was not reached and never will be.
    until("the node reached over its tls/ locator", || {
        let ended = matches!(finder.face_phase(0), None | Some(LinkPhase::Closed));
        assert!(!ended, "the face of the node ended before it was reached");
        reaches()
    });
}

/// A handshake under way on a `tls/` port is waited on by its connection's socket: a peer that
/// connected and sent nothing has the listener's read wait for its records, not look again each
/// millisecond. Turned red by a pending handshake that gives no wait (`TlsListener::input_wait`
/// none while one is under way), with which the read gathers a pass a millisecond.
#[test]
fn a_tls_handshake_under_way_is_waited_on_by_its_socket() {
    let material = tls_material();
    let (listener, endpoint, _client, _at_lab) = listener_and_client(&material);
    let at = endpoint
        .strip_prefix("tls/")
        .and_then(|at| at.split('?').next())
        .expect("a tls/ endpoint");
    let silent = TcpStream::connect(at).expect("the port takes a connection");
    // The listener takes the connection off its port, and its handshake waits for the peer.
    std::thread::sleep(Duration::from_millis(200));
    let gathered = gathers_over(&listener, 500);
    drop(silent);
    assert!(
        gathered < 50,
        "{gathered} passes gathered in 500 ms with a handshake waiting for its peer"
    );
}

/// The material of a `tls/` link whose two ends prove `key`, named by `wz-node`.
#[cfg(feature = "link-tls-psk")]
fn psk_material(key: &[u8]) -> CapiTlsConfig {
    CapiTlsConfig {
        psk: wz_platform::tls_material::PskMaterial::of(wz_platform::tls_material::TlsPsk {
            key: key.to_vec().into(),
            identity: b"wz-node".to_vec(),
            takes_tls12: false,
        }),
        ..CapiTlsConfig::default()
    }
}

/// Two sessions whose `tls/` link is made of one pre-shared key, and no certificate, open and
/// carry a put. Turned red by a listener of such material left unmade (`HostTls::listen_of`) or a
/// dial refused for its want of roots (`HostTls::dial_of`).
#[cfg(feature = "link-tls-psk")]
#[test]
fn a_tls_link_of_a_pre_shared_key_carries_a_put() {
    let material = psk_material(b"0123456789abcdef0123456789abcdef");
    let (_listener, _endpoint, client, at_lab) = listener_and_client(&material);
    put_until_heard(&client, "lab/psk", b"psk", &at_lab);
}

/// A session whose link of a key takes TLS 1.2 and one whose link takes TLS 1.3 alone open and carry
/// a put, whichever dials. Turned red by a key made once for both that keeps the first link's
/// versions (`MbedTls::psk`), or by a link that takes TLS 1.2 offering it alone.
#[cfg(feature = "link-tls-psk-legacy-suite")]
#[test]
fn a_tls_link_that_takes_tls12_meets_one_of_tls13_alone() {
    let default = psk_material(b"0123456789abcdef0123456789abcdef");
    let wider = {
        let mut psk = default
            .psk
            .get()
            .expect("a key")
            .try_clone()
            .expect("the heap has room");
        psk.takes_tls12 = true;
        CapiTlsConfig {
            psk: wz_platform::tls_material::PskMaterial::of(psk),
            ..CapiTlsConfig::default()
        }
    };
    for (listens, dials) in [(&default, &wider), (&wider, &default), (&wider, &wider)] {
        let (_listener, _endpoint, client, at_lab) = listener_and_dialler(listens, dials);
        put_until_heard(&client, "lab/psk", b"psk", &at_lab);
    }
}

/// A build with no exchange of a key on TLS 1.2 refuses the material of a link that takes it, which
/// would otherwise run on TLS 1.3 alone unsaid; the same key without it makes the link (CONTROL).
/// Turned red by `MbedTls::psk` passing the statement over.
#[cfg(all(feature = "link-tls-psk", not(feature = "link-tls-psk-legacy-suite")))]
#[test]
fn a_link_that_takes_tls12_is_refused_where_the_build_has_none() {
    let made = |takes_tls12| {
        let material = psk_material(b"0123456789abcdef0123456789abcdef");
        let mut psk = material
            .psk
            .get()
            .expect("a key")
            .try_clone()
            .expect("the heap has room");
        psk.takes_tls12 = takes_tls12;
        let material = CapiTlsConfig {
            psk: wz_platform::tls_material::PskMaterial::of(psk),
            ..CapiTlsConfig::default()
        };
        let tls: Result<HostTls<host::TcpDial, host::Clock>, _> =
            HostTls::from_config(host::TcpDial::DEFAULT, &material, 10_000, &host::Clock);
        tls.is_ok()
    };
    assert!(made(false), "CONTROL");
    assert!(!made(true));
}

/// A dial of the listener's own key completes its handshake, and one of another key is refused.
/// Turned red by a dial that completes without proving the listener's key, or by one whose refusal
/// tells the stream's word and not the channel's (`TlsStream`'s `open_refused`).
#[cfg(feature = "link-tls-psk")]
#[test]
fn a_dial_of_another_pre_shared_key_is_refused() {
    use wz_runtime_coop::stream_link::StreamDial;

    let own = psk_material(b"0123456789abcdef0123456789abcdef");
    let listener = Stepped::new(open_on(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa2),
                ..asks
            })
            .listen(vec!["tls/127.0.0.1:0".to_owned()]),
        &own,
    ));
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let at: std::net::SocketAddr = endpoint
        .strip_prefix("tls/")
        .and_then(|at| at.split(['?', '#']).next())
        .and_then(|at| at.parse().ok())
        .expect("a tls/ endpoint of an address");
    let dial_of = |material: &CapiTlsConfig| {
        let tls: HostTls<host::TcpDial, host::Clock> =
            HostTls::from_config(host::TcpDial::DEFAULT, material, 10_000, &host::Clock)
                .expect("the material makes a dial");
        tls.dial(at).map(drop)
    };
    assert_eq!(dial_of(&own), Ok(()), "CONTROL: the listener's own key");
    let other = psk_material(b"fedcba9876543210fedcba9876543210");
    let refused = dial_of(&other).expect_err("another key");
    // Told as the channel's failure, with its own number, not as a node that does not listen.
    #[cfg(all(feature = "call-cause", feature = "tls-mbedtls"))]
    {
        let cause = refused.link_cause();
        assert_eq!(cause.kind, wz_session_core::link::LinkCauseKind::Secure);
        assert_ne!(cause.native, 0, "the channel's own number");
    }
    #[cfg(not(all(feature = "call-cause", feature = "tls-mbedtls")))]
    let _ = refused;
}

/// A dial of a listener whose certificate has expired is refused at the handshake, and told as the
/// secure channel's failure with its own number; the same dial takes one that has not (CONTROL).
/// Turned red by a dial that takes an expired certificate, or by a cause that names another kind.
#[cfg(feature = "tls-mbedtls")]
#[test]
fn a_dial_of_an_expired_certificate_is_refused() {
    use wz_runtime_coop::stream_link::StreamDial;

    // 2020-09-13, and with none stated, the issuer's own date.
    for ends_at in [None, Some(1_600_000_000)] {
        let material = crate::tests::tls_material_ending(ends_at);
        let listener = Stepped::new(open_on(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    lease_ms: 60_000,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa3),
                    ..asks
                })
                .listen(vec!["tls/127.0.0.1:0".to_owned()]),
            &material,
        ));
        let endpoint = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        let at: SocketAddr = endpoint
            .strip_prefix("tls/")
            .and_then(|at| at.split(['?', '#']).next())
            .and_then(|at| at.parse().ok())
            .expect("a tls/ endpoint of an address");
        let tls: HostTls<host::TcpDial, host::Clock> =
            HostTls::from_config(host::TcpDial::DEFAULT, &material, 10_000, &host::Clock)
                .expect("the material makes a dial");
        let dialled = tls.dial(at).map(drop);
        if ends_at.is_none() {
            assert_eq!(dialled, Ok(()), "CONTROL: a certificate that stands");
            continue;
        }
        let refused = dialled.expect_err("an expired certificate");
        #[cfg(feature = "call-cause")]
        {
            let cause = refused.link_cause();
            assert_eq!(cause.kind, wz_session_core::link::LinkCauseKind::Secure);
            assert_ne!(cause.native, 0, "the channel's own number");
        }
        #[cfg(not(feature = "call-cause"))]
        let _ = refused;
    }
}

/// A channel written where its maker keeps it (`HostTls::from_session_in`) is the one made by
/// value: the session's material makes it whole there, and an endpoint whose material cannot make
/// its dial refuses it, with nothing left there to let go of. The CONTROL is the same material
/// made by value. Turned red by a value made in place that carries other halves, or an endpoint's
/// refusal lost on the way there.
#[cfg(feature = "tls-mbedtls")]
#[test]
fn a_channel_made_in_place_is_the_one_made_by_value() {
    use crate::tls::{own_keys, MbedTls};
    use core::mem::MaybeUninit;
    use wz_platform::tls_material::{EndpointTls, SessionTls, TlsRole};

    type Channel = HostTls<host::TcpDial, host::Clock>;
    let whole = SessionTls::from(tls_material());
    let by_value = Channel::from_session(host::TcpDial::DEFAULT, &whole, 10_000, &host::Clock)
        .unwrap_or_else(|_| panic!("CONTROL: the session's material"));
    let mut place = MaybeUninit::uninit();
    assert!(
        Channel::from_session_in(
            host::TcpDial::DEFAULT,
            &whole,
            own_keys::<MbedTls>(),
            10_000,
            &host::Clock,
            &mut place
        )
        .is_ok(),
        "the session's material makes it in place"
    );
    // SAFETY: written whole by the `Ok` above.
    let in_place = unsafe { place.assume_init() };
    assert!(by_value.carries_any(), "CONTROL: a channel of the material");
    assert_eq!(in_place.carries_any(), by_value.carries_any());
    let refused = SessionTls {
        session: tls_material(),
        // Its text alone is read: a channel's making opens nothing.
        endpoints: vec![EndpointTls {
            endpoint: "tls/127.0.0.1:0".to_owned(),
            row: 0,
            role: TlsRole::Dial,
            tls: CapiTlsConfig {
                root_ca_pem: Some(b"no certificate".to_vec()),
                refuse_empty_roots: true,
                ..CapiTlsConfig::default()
            },
            dials: true,
            handshake_timeout_ms: None,
        }],
        ..SessionTls::default()
    };
    assert!(
        Channel::from_session(host::TcpDial::DEFAULT, &refused, 10_000, &host::Clock).is_err(),
        "CONTROL: the endpoint's material refuses the value made by value"
    );
    assert!(
        Channel::from_session_in(
            host::TcpDial::DEFAULT,
            &refused,
            own_keys::<MbedTls>(),
            10_000,
            &host::Clock,
            &mut MaybeUninit::uninit()
        )
        .is_err(),
        "and the one made in place"
    );
}

/// Each allocation of a channel's making refused alone, at every form of its material: the channel
/// is made whole, or is refused for want of memory. The forms are the session's own certificates, for
/// a dial of an endpoint and for one only a found node takes, a client's beside them, an endpoint's
/// own, and a pre-shared key; the CONTROL is the making whose every allocation is given, the last of
/// each. Turned red by a block asked for by a door that ends the program, or a dial left out where
/// memory is why.
#[cfg(feature = "tls-mbedtls")]
#[test]
fn a_channel_is_whole_or_refused_at_each_allocation_refused_alone() {
    use super::redial_heap::refused_at;
    use wz_platform::tls_material::{EndpointTls, SessionDial, SessionTls, TlsRole};

    type Channel = HostTls<host::TcpDial, host::Clock, crate::tls::MbedTls>;
    // The endpoint's text alone is read: a channel's making opens nothing.
    let own = |role, tls| EndpointTls {
        endpoint: "tls/127.0.0.1:0".to_owned(),
        row: 0,
        role,
        tls,
        dials: true,
        handshake_timeout_ms: None,
    };
    let of_endpoints = |tls: CapiTlsConfig| SessionTls {
        endpoints: vec![
            own(TlsRole::Dial, tls.try_clone().expect("the heap has room")),
            own(TlsRole::Listen, tls),
        ],
        ..SessionTls::default()
    };
    // Another material at each making: what the program keeps of one is not asked for again.
    let forms: &[(&str, &dyn Fn() -> SessionTls)] = &[
        ("a session's certificates", &|| tls_material().into()),
        ("a found node's dial", &|| SessionTls {
            dial: SessionDial::Found,
            ..tls_material().into()
        }),
        ("a client's certificate", &|| {
            let mut tls = tls_material();
            tls.connect_cert_pem = tls.listen_cert_pem.take();
            tls.connect_key_pem = tls.listen_key_pem.take();
            tls.require_client_auth = true;
            tls.into()
        }),
        ("an endpoint's certificates", &|| {
            of_endpoints(tls_material())
        }),
        #[cfg(feature = "link-tls-psk")]
        ("a pre-shared key", &|| {
            of_endpoints(psk_material(b"0123456789abcdef0123456789abcdef"))
        }),
    ];
    // The library starts once for the process, on memory of its own.
    crate::tls::MbedTls::start().expect("the library starts");
    for (name, material) in forms {
        for given in 0.. {
            let tls = material();
            let mut made = None;
            let (_, reached) = refused_at(given, || {
                made = Some(Channel::from_session(
                    host::TcpDial::DEFAULT,
                    &tls,
                    10_000,
                    &host::Clock,
                ));
            });
            match made.expect("the making answered") {
                Ok(channel) => {
                    assert!(!reached, "{name}: whole without allocation {given}");
                    assert!(channel.carries_any(), "CONTROL: {name}");
                }
                Err(refused) => {
                    assert!(reached, "CONTROL: {name}: {refused}");
                    assert!(refused.is_out_of_memory(), "{name}, {given}: {refused}");
                }
            }
            if !reached {
                assert!(given > 0, "CONTROL: {name} asks for memory");
                break;
            }
        }
    }
}

/// A session's material that only a found node's dial is made of (`SessionTls::dial`) refuses that
/// dial and not the channel: one that makes no dial, and one the edge could not read, whose dial
/// is made of nothing else in its place. The CONTROLs are the same material of a stated dial,
/// which refuses the channel, and material a found dial can be made of. Turned red by
/// `HostTls::from_session_in` reading the material alone.
#[test]
fn a_found_nodes_dial_is_refused_alone() {
    use wz_platform::tls_material::{SessionDial, SessionTls};
    use wz_runtime_coop::stream_link::StreamDial;

    let port = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let to = port.local_addr().expect("its address");
    let dialled = |session: &CapiTlsConfig, dial| {
        let tls = SessionTls {
            session: session.try_clone().expect("the heap has room"),
            dial,
            ..SessionTls::default()
        };
        HostTls::<host::TcpDial, host::Clock>::from_session(
            host::TcpDial::DEFAULT,
            &tls,
            10_000,
            &host::Clock,
        )
        .ok()
        .map(|made| made.dial_started(to).map(drop))
    };
    let refused = Some(Err(LinkOpenError::Unsupported));
    let broken = CapiTlsConfig {
        root_ca_pem: Some(b"no certificate".to_vec()),
        refuse_empty_roots: true,
        ..CapiTlsConfig::default()
    };
    assert_eq!(dialled(&broken, SessionDial::Stated), None, "CONTROL");
    assert_eq!(dialled(&broken, SessionDial::Found), refused);
    let reached = dialled(&tls_material(), SessionDial::Found);
    assert_eq!(reached, Some(Ok(())), "CONTROL");
    assert_eq!(dialled(&tls_material(), SessionDial::Unread), refused);
}

/// A secure channel whose library has no memory for a session.
struct Full;

/// [`Full`]'s policy: it opens no session.
#[derive(Clone)]
struct NoRoom;

impl ChannelPolicy for NoRoom {
    type Channel = <<DefaultChannel as HostChannel>::Policy as ChannelPolicy>::Channel;

    fn open(
        &self,
        _role: Role,
        _name: Option<DialName<'_>>,
    ) -> Result<Self::Channel, Refused<PolicyError<Self>>> {
        Err(Refused::Channel(
            <PolicyError<Self> as ChannelError>::OUT_OF_MEMORY,
        ))
    }

    fn pinned(&self) -> bool {
        false
    }
}

/// Why [`Full`] makes nothing.
type FullRefused = HostTlsError<PolicyError<NoRoom>>;

impl HostChannel for Full {
    type Error = PolicyError<NoRoom>;
    type Material = Infallible;
    type Identity = ();
    type Roots = ();
    type Policy = NoRoom;

    fn start() -> Result<(), PolicyError<NoRoom>> {
        Ok(())
    }

    fn identity(_chain: &[u8], _key: &SecretBytes) -> Result<(), FullRefused> {
        Ok(())
    }

    fn roots(_roots: &[u8]) -> Result<&'static (), FullRefused> {
        Ok(&())
    }

    fn public_roots() -> Result<Option<&'static ()>, FullRefused> {
        Ok(None)
    }

    fn roots_fault(_roots: &[u8], _refuses_empty: bool) -> Option<(PemFault, FullRefused)> {
        None
    }

    fn pair_fault(_chain: &[u8], _key: &SecretBytes) -> Option<(PemFault, FullRefused)> {
        None
    }

    fn chain(
        _identity: Option<()>,
        _roots: Option<&'static ()>,
        _mutual: bool,
        _verify_name: bool,
    ) -> Result<NoRoom, FullRefused> {
        Ok(NoRoom)
    }

    fn state_the_time(_roots: &'static ()) {}

    #[cfg(feature = "event-ring")]
    fn drop_reason(_error: PolicyError<NoRoom>) -> (u64, u32) {
        (wz_node_time::observation::events::TLS_DROP_NO_ROOM, 0)
    }
}

/// A connection a `tls/` port takes and has no memory for is told in the library's log, once, and
/// the port stands. The CONTROL is an accept that takes none, which tells nothing. Turned red by a
/// drop only the event log is told of, or by one told at every accept after it (`Timed::accept`).
#[test]
fn a_connection_dropped_for_want_of_memory_is_told_in_the_log_once() {
    warnings::keep();
    let sim = Sim::new(1);
    let host = SimTcpDial::on(SESSION_HOST);
    let tls = HostTls::<_, _, Full>::from_config(host, &tls_material(), 1_000, &sim.clock())
        .expect("the channel is made of its material");
    let listener = tls
        .listen(SocketAddr::new(SESSION_HOST, 0))
        .unwrap_or_else(|_| panic!("a port is free"));
    let at = listener.local();
    let accepts = || {
        let mut stream = None;
        let taken = listener.accept(&mut stream);
        assert!(stream.is_none(), "no stream is handed on");
        (taken, warnings::take_of_links())
    };
    drop(warnings::take_of_links());
    assert_eq!(accepts(), (Taken::Nothing, vec![]), "CONTROL");
    let _peer = host.dial(at).unwrap_or_else(|_| panic!("the port answers"));
    let told = "tls: a connection was dropped: no memory for its session".to_owned();
    assert_eq!(accepts(), (Taken::NoRoom, vec![told]));
    assert_eq!(accepts(), (Taken::Nothing, vec![]), "told once");
}
