// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over a QUIC connection of the host's loopback: one listens on `quic/` and one
//! dials the endpoint it bound, the host's links composed with `quic/` links as an ABI composes
//! them (placed beside a QUIC connection, wrapped by `QuicLinks`), under one TLS block for both
//! ends. Puts cross both ways, one of them past what one datagram carries. Each session is driven
//! as a program of its build drives it (`Driven`).

use std::net::Ipv4Addr;
#[cfg(feature = "threads")]
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_platform::tls_material::CapiTlsConfig;
use wz_runtime_posix::host;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::driven::Driven;
use super::{client_config, config_zid, host_links, tls_material as tls, HostLinks};
use crate::quic::{quic_tls, QuicConnection, QuicHost, QuicLinks};
use crate::{ComposedLinks, CoopConfig, EngineHold, Session};

/// The place of the host's sockets with a QUIC connection beside them.
type Place = crate::OneOf<
    <HostLinks as ComposedLinks>::Place,
    crate::OneStream<QuicConnection<host::UdpSocket>>,
>;

/// The host's links placed in [`Place`], with `quic/` links beside them.
type Links = QuicLinks<
    <HostLinks as ComposedLinks>::PlacedIn<Place>,
    QuicHost<host::UdpSocket>,
    crate::LinkCount,
>;

type Engine = Session<Links, host::Clock>;

/// A session of [`Engine`] as a program of the build drives it.
type Stepped = Driven<Engine>;

/// What a subscriber hears, each sample's key and payload.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The open of a session over the host's links and its QUIC connections, under `config` and the
/// TLS of `material`.
fn open_on(config: crate::tests::Stated, material: &CapiTlsConfig) -> EngineHold<Engine> {
    let policy = crate::engine::resolve_policy(&config);
    open_with(config, material, policy)
}

/// [`open_on`] under `policy` and not the one `config` resolves to.
fn open_with(
    config: crate::tests::Stated,
    material: &CapiTlsConfig,
    policy: wz_session_core::policy::SessionPolicy,
) -> EngineHold<Engine> {
    let links = host_links(Ipv4Addr::LOCALHOST, host::TcpDial::DEFAULT)
        .waited_by_owner()
        .placed_in::<Place>();
    let host = QuicHost::new((), quic_tls(material).expect("the config's TLS"));
    let links = QuicLinks::new((), host)
        .counted_by::<crate::LinkCount, _>(links)
        .waited_by_owner();
    Engine::open_stated_under(links, host::Clock, host::Entropy, config, policy)
        .expect("the session opens")
}

/// [`open_on`], the session driven.
fn opened(config: crate::tests::Stated, material: &CapiTlsConfig) -> Stepped {
    let material = material.try_clone().expect("the heap has room");
    Driven::open(move || open_on(config, &material))
}

/// What a subscriber of `session` on `pattern` hears, each sample's key and payload.
fn hear(session: &Stepped, pattern: &'static str) -> Heard {
    let heard: Heard = Arc::default();
    let into = heard.clone();
    session.call(move |engine| {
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
    });
    heard
}

/// The endpoint `listener` is bound to.
fn bound(listener: &Stepped) -> String {
    listener.call(|engine| {
        crate::tests::listened(engine)
            .pop()
            .expect("one port is bound")
    })
}

/// Put `payload` on `key` from `from` until `heard` holds it, each put a while after the last:
/// a link that is not reliable may lose one.
fn put_until_heard(
    from: &Stepped,
    key: &'static str,
    payload: &[u8],
    heard: &Mutex<Vec<(String, Vec<u8>)>>,
) {
    let stalled = Instant::now() + STALL;
    while !heard
        .lock()
        .unwrap()
        .iter()
        .any(|(at, got)| at == key && got == payload)
    {
        assert!(Instant::now() < stalled, "STALL: {key} was not heard");
        let put = payload.to_vec();
        from.call(move |engine| {
            let remote = PublishOptions::put().with_locality(Locality::Remote);
            engine
                .publish_on_wire_all(key, &WireKey::literal(), &put, &remote)
                .expect("a put the link carries");
        });
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A listener on `quic/127.0.0.1:0` with `metadata` after it and a client that dials the endpoint
/// it bound: the endpoint is answered as bound, and a put of a few bytes and one of many cross
/// from the client, and a put back from the listener.
fn two_sessions_exchange_puts_over(metadata: &str) -> String {
    let material = tls();
    let listener = opened(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("quic/127.0.0.1:0{metadata}")]),
        &material,
    );
    let endpoint = bound(&listener);
    let at_lab = hear(&listener, "lab/**");
    let client = opened(
        client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![endpoint.clone()]),
        &material,
    );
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

/// The client reads, by the row of its `quic/` link, streamed and of datagrams alike, the common
/// name of the certificate the listener presented, as zenoh's QUIC link names its peer
/// (`io/zenoh-link-commons/src/quic/utils.rs` @ `pub fn get_cert_common_name(`); the listener,
/// whose client presented no certificate, reads none. Turned red by a connection that lends no
/// certificate of its peer (`QuicConnection`'s `StreamSocket::peer_common_name`).
#[cfg(feature = "link-accessors")]
#[test]
fn a_quic_link_names_the_common_name_its_peer_presented() {
    let material = tls();
    let name = |session: &Stepped| {
        session.call(|engine| {
            let (row, _) = engine.face_link_at(0).expect("a link");
            engine.with_said_link(row.said, |said| said.cert_common_name.map(str::to_owned))
        })
    };
    #[cfg(feature = "quic-datagram")]
    let forms = ["", "?rel=0"];
    #[cfg(not(feature = "quic-datagram"))]
    let forms = [""];
    for metadata in forms {
        let listener = opened(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("quic/127.0.0.1:0{metadata}")]),
            &material,
        );
        let endpoint = bound(&listener);
        let at_lab = hear(&listener, "lab/**");
        let client = opened(
            client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![endpoint]),
            &material,
        );
        put_until_heard(&client, "lab/named", b"named", &at_lab);
        assert_eq!(
            name(&client),
            Some(Some(super::SERVER_COMMON_NAME.to_owned())),
            "{metadata}: the listener's certificate"
        );
        assert_eq!(
            name(&listener),
            Some(None),
            "{metadata}: the client presented none"
        );
    }
}

/// The listener's wait bound in the tests of its seat: long, so a read that spends it is told
/// from one woken at once.
#[cfg(feature = "threads")]
const BOUND_MS: u32 = 2_000;

/// A listener on `quic/127.0.0.1:0` whose read waits at most `bound_ms`, the endpoint it bound,
/// a client that dialled it, whose read waits at most `client_bound_ms`, and what the listener
/// hears on `lab/**`, a first put heard.
#[cfg(feature = "threads")]
fn seat_pair(
    material: &CapiTlsConfig,
    bound_ms: u32,
    client_bound_ms: u32,
) -> (Stepped, String, Stepped, Heard) {
    let listener = opened(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                idle_wait_ms: bound_ms,
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec!["quic/127.0.0.1:0".to_owned()]),
        material,
    );
    let endpoint = bound(&listener);
    let at_lab = hear(&listener, "lab/**");
    let client = opened(
        client_config()
            .with(|config| CoopConfig {
                idle_wait_ms: client_bound_ms,
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![endpoint.clone()]),
        material,
    );
    put_until_heard(&client, "lab/first", b"first", &at_lab);
    (listener, endpoint, client, at_lab)
}

/// A `quic/` listener's read waits for input past a look between the puts of a client: its port,
/// with no connection in its handshake or waiting to be taken, is asked once a wait finds it
/// ready. Turned red by a QUIC port that is asked at every step (`asked_when_ready` false for
/// `QuicListener`, or not passed through `quic_link::QuicListener`), which owes the session a
/// look at each step and bounds every read's wait at a look.
#[cfg(feature = "threads")]
#[test]
fn a_quic_listener_s_read_waits_past_a_look_between_puts() {
    let material = tls();
    let (listener, _endpoint, client, at_lab) = seat_pair(&material, BOUND_MS, BOUND_MS);
    let kept_before = listener.takes.waits_past_look.load(Ordering::SeqCst);
    for n in 0u32..20 {
        put_until_heard(&client, "lab/n", &n.to_le_bytes(), &at_lab);
    }
    let kept = listener.takes.waits_past_look.load(Ordering::SeqCst) - kept_before;
    assert!(
        kept > 0,
        "the listener's read waited past a look between puts"
    );
}

/// A second client's dial to a `quic/` listener whose read waits on its seat is taken at
/// once: the face's step drives the endpoint the dial's datagrams reach, whose handshake moves on
/// there, where no wait of the port's finds it, and the port wakes the session as a connection
/// comes and as its handshake ends, so the read gathers its wait and takes the connection.
/// CONTROL: the listener's read waited past a look. Turned red by a port that wakes no one
/// (`StreamListen::wake_on_progress` of `QuicListener` keeping no waker, or the session's wake
/// handed to no port by `LinkSupervisor::wake_links_with`): the connection waits on the port until
/// the read gathers a pass for another reason, past the wait's bound.
#[cfg(feature = "threads")]
#[test]
fn a_dial_to_a_quic_listener_on_its_seat_is_taken_at_once() {
    let material = tls();
    let (listener, endpoint, client, at_lab) = seat_pair(&material, BOUND_MS, BOUND_MS);
    let kept_before = listener.takes.waits_past_look.load(Ordering::SeqCst);
    for n in 0u32..10 {
        put_until_heard(&client, "lab/n", &n.to_le_bytes(), &at_lab);
    }
    assert!(
        listener.takes.waits_past_look.load(Ordering::SeqCst) > kept_before,
        "CONTROL: the listener's read waited past a look"
    );
    // Let the listener's read come to its wait on the seat.
    std::thread::sleep(Duration::from_millis(100));
    let began = Instant::now();
    let second = opened(
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc2),
                ..asks
            })
            .dial(vec![endpoint]),
        &material,
    );
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    while !at_lab
        .lock()
        .unwrap()
        .iter()
        .any(|(at, got)| at == "lab/second" && got[..] == b"second"[..])
    {
        assert!(
            began.elapsed() < STALL,
            "STALL: the second client was not heard"
        );
        // Refused while its link is not up yet.
        let _ = second.publish_on_wire_all("lab/second", &WireKey::literal(), b"second", &remote);
        std::thread::sleep(Duration::from_millis(10));
    }
    let took = began.elapsed();
    assert!(
        took < Duration::from_millis(u64::from(BOUND_MS / 2)),
        "the second client was heard {took:?} after it began its open"
    );
}

/// A dialled `quic/` link's read whose wait is on its seat steps a face whose stack holds
/// input a call over another user of the link's socket took off it. Each round, a put of the
/// listener's holds the client's read in its subscriber's callback; meanwhile the listener puts
/// again, and once that put lies on the client's socket a publish of the client's program drives
/// the endpoint, which takes it into the connection's stack, where no wait on the socket finds
/// it. The second put is then heard well within the read's wait bound. CONTROL: the client's read
/// waited past a look. Turned red by a wait on the seat that waits on the socket with input in
/// the stack (the stack's timer unread by `wz_runtime_coop::faces::row_wait`): the put is heard
/// only when the wait ends at its bound.
#[cfg(feature = "threads")]
#[test]
fn input_another_call_took_is_read_without_waiting_out_the_seat() {
    const ROUNDS: u32 = 12;
    let material = tls();
    let (listener, _endpoint, client, _at_lab) = seat_pair(&material, BOUND_MS, BOUND_MS);
    let back = hear(&listener, "back/**");
    let at_client = hear(&client, "lab/**");
    let (held, held_rx) = std::sync::mpsc::channel::<()>();
    let (go, go_rx) = std::sync::mpsc::channel::<()>();
    let go_rx = Mutex::new(go_rx);
    client
        .declare_entity_on_wire(
            "hold/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _ = held.send(());
                    let _ = go_rx.lock().unwrap().recv_timeout(STALL);
                }),
            ),
        )
        .expect("the client declares");
    put_until_heard(&listener, "lab/back", b"first", &at_client);
    put_until_heard(&client, "back/first", b"first", &back);
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let kept_before = client.takes.waits_past_look.load(Ordering::SeqCst);
    let mut took = Vec::new();
    for n in 0..ROUNDS {
        let payload = n.to_le_bytes();
        // Let the client's read come to its wait first.
        std::thread::sleep(Duration::from_millis(20));
        listener
            .publish_on_wire_all("hold/n", &WireKey::literal(), &payload, &remote)
            .expect("a put the link carries");
        held_rx
            .recv_timeout(STALL)
            .expect("STALL: the hold was not heard");
        listener
            .publish_on_wire_all("lab/n", &WireKey::literal(), &payload, &remote)
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(20));
        let began = std::thread::scope(|scope| {
            let publish = scope.spawn(|| {
                // Refused or carried, the publish drives the endpoint.
                let _ =
                    client.publish_on_wire_all("back/n", &WireKey::literal(), &payload, &remote);
            });
            std::thread::sleep(Duration::from_millis(20));
            let began = Instant::now();
            go.send(()).expect("the callback waits");
            publish.join().expect("the publish returns");
            began
        });
        while !at_client
            .lock()
            .unwrap()
            .iter()
            .any(|(at, got)| at == "lab/n" && got[..] == payload)
        {
            assert!(began.elapsed() < STALL, "STALL: put {n} was not heard");
            std::thread::sleep(Duration::from_micros(100));
        }
        took.push(began.elapsed());
    }
    let kept = client.takes.waits_past_look.load(Ordering::SeqCst) - kept_before;
    assert!(kept > 0, "CONTROL: the client's read waited past a look");
    let bound = Duration::from_millis(u64::from(BOUND_MS / 2));
    assert!(
        took.iter().all(|took| *took < bound),
        "puts heard only near the wait's bound ({kept} seat waits): {took:?}"
    );
}

/// Two clients of one port at `endpoint` of a listener whose faces go to a pool of one owner are
/// each heard, put once a round in turn, and the first is heard on once the second is gone: every
/// session's read waits on nothing but input, no due of its own inside a round. The owner is given
/// the listener's faces exactly when `owned`. CONTROL: each client's link is up, its first put
/// heard.
#[cfg(wz_owners)]
fn each_client_of_one_port_is_heard(endpoint: &str, owned: bool) {
    use wz_session_core::policy::ConcurrentReads;

    const ROUNDS: u32 = 10;
    const QUIET_MS: u32 = 60_000;
    let material = tls();
    // A pool of the test's own, whose one owner holds every face of the listener.
    let pool = Box::leak(Box::new(crate::engine::owners::OwnerPool::new()));
    pool.name(core::num::NonZeroUsize::new(1))
        .expect("the build holds that many owners");
    let quiet = |whatami, zid| {
        client_config()
            .with(|config| CoopConfig {
                whatami,
                idle_wait_ms: QUIET_MS,
                lease_ms: 4 * u64::from(QUIET_MS),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(zid),
                ..asks
            })
    };
    let config = quiet(WhatAmI::Peer, 0xa1).listen([endpoint]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_concurrent_reads(ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    let listener = {
        let material = material.try_clone().expect("the heap has room");
        Stepped::open(move || {
            let listener = open_with(config, &material, policy);
            listener.use_pool(pool);
            listener
        })
    };
    let at = bound(&listener);
    let at_lab = hear(&listener, "lab/**");
    let [first, second] = [(0xc1, "lab/first/c1"), (0xc2, "lab/first/c2")].map(|(zid, key)| {
        let client = opened(quiet(WhatAmI::Client, zid).dial([at.clone()]), &material);
        put_until_heard(&client, key, b"first", &at_lab);
        (zid, client)
    });
    let heard_once = |(zid, client): &(u8, Stepped), n: u32| {
        let key = format!("lab/{zid}/{n}");
        let put = key.clone();
        client.call(move |engine| {
            let remote = PublishOptions::put().with_locality(Locality::Remote);
            engine
                .publish_on_wire_all(&put, &WireKey::literal(), b"once", &remote)
                .expect("a put the link carries");
        });
        let stalled = Instant::now() + STALL;
        while !at_lab.lock().unwrap().iter().any(|(at, _)| *at == key) {
            assert!(Instant::now() < stalled, "STALL: {key} was not heard");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    for n in 0..ROUNDS {
        heard_once(&first, n);
        heard_once(&second, n);
    }
    let given = listener.takes.faces_owned.load(Ordering::SeqCst);
    assert!(
        if owned { given >= 2 } else { given == 0 },
        "{given} gives of a face of {endpoint} to the owner"
    );
    drop(second);
    for n in ROUNDS..2 * ROUNDS {
        heard_once(&first, n);
    }
}

/// CONTROL for the two below: the links of a `tcp/` port, each a socket of its own, go to the
/// pool's owner, and both are heard.
#[cfg(wz_owners)]
#[test]
fn each_client_of_one_tcp_port_is_heard_by_an_owner() {
    each_client_of_one_port_is_heard("tcp/127.0.0.1:0", true);
}

/// The clients of one `quic/` port are each heard, whichever of them the port's socket was read
/// for last, and their links stay with the seat. Turned red by a link that reads its port's socket
/// given to an owner of the pool (`DirectFace::shares_port` unread in `Session::ownable`, or never
/// set): the owner's set holds a socket once, under one face's key, and lets go of it for both as
/// the other's link goes.
#[cfg(wz_owners)]
#[test]
fn each_client_of_one_quic_port_is_heard() {
    each_client_of_one_port_is_heard("quic/127.0.0.1:0", false);
}

/// The same of a `udp/` port, whose links each read its socket for every peer and queue what came
/// for the others. Turned red as well by a port that does not tell the socket while a source may
/// wait in its book, as one may when a link is taken (`LinkListener::links_wait`).
#[cfg(all(wz_owners, feature = "udp-listen"))]
#[test]
fn each_client_of_one_udp_port_is_heard() {
    each_client_of_one_port_is_heard("udp/127.0.0.1:0", false);
}
