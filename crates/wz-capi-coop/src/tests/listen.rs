// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session that listens: it binds a `tcp/` port, takes the connections that arrive as faces of
//! its own, and is the same session on each. The peers here are the engine itself in its client
//! role, so what is proved is the engine against the engine and not against a stand-in. The tests
//! of what the listener takes, keeps and lets go run in the simulated world (`tests::sim`) under
//! each seed of its list, every session handed to the world and stepped by its turns as a read task
//! steps it (`Sim::hand`), a connection that never speaks a stream the test holds, and the bounds
//! read on the session's clock. The tests whose subject is a read on the test's own thread beside
//! a client stepped by its read task, over loopback, stay on the host.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{
    BatchStep, QueryHolder, QueryableSink, ReplyCallback, SessionDrive, SessionEngine,
    SubscriberSink, WireKey,
};
use wz_runtime_coop::stream_link::{StreamDial, StreamSocket};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::query_sink::{QueryView, ReplyOut};
use wz_session_core::reply_sink::ReplyView;
use wz_session_core::session_init_params::SessionZid;
use wz_session_core::sink::SampleView;
use wz_session_core::WhatAmI;

use super::get::remote_get;
use super::sim::{each_seed, HandedSession, IpEngine, Sim, SimStream, SimTcpDial, SESSION_HOST};
use super::{client_config, config_zid, open_with, Engine};
use crate::CoopConfig;
use crate::EngineHold;

/// A session whose read task is running, closed when it is let go of: a test's session is stepped
/// by a thread of its own, and one never closed would keep its port and its task.
pub(super) struct Stepped(EngineHold<Engine>);

impl Stepped {
    pub(super) fn new(engine: EngineHold<Engine>) -> Self {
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

/// Wait, for at most five seconds, until `done`: every session is stepped by its own thread, so
/// the test only looks.
pub(super) fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A session that listens on a loopback port the kernel picks and dials nothing, stepped by its
/// read task, with the endpoint it is bound to. `tune` states what a test changes.
pub(super) fn listening(tune: impl FnOnce(&mut CoopConfig)) -> (Stepped, String) {
    let mut config = CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        ..client_config()
    };
    tune(&mut config);
    let engine = open_with(config);
    let endpoint = engine.listening().pop().expect("one port is bound");
    (Stepped::new(engine), endpoint)
}

/// A client session that dials `endpoint`, stepped by its read task.
pub(super) fn client(endpoint: &str, id: u8) -> Stepped {
    Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.to_owned()],
        zid: config_zid(id),
        ..client_config()
    }))
}

/// A listener with a face and a port to watch waits on both at once: a read that finds nothing
/// returns after the idle wait, where looking at each in turn a millisecond apart returns about a
/// thousand times a second. The reads are counted over half a second of an idle session; the idle
/// wait is 100 ms, so a handful is the answer and a few hundred is the look.
#[test]
fn an_idle_listener_waits_on_its_port_and_its_links_together() {
    let (listener, endpoint) = listening(|_| {});
    let _client = client(&endpoint, 0xc1);
    eventually("the face to be up", || listener.faces_up() == 1);
    // The listener's own read task is not what is counted: it is stopped, and this thread reads.
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    let until = Instant::now() + Duration::from_millis(500);
    let mut reads = 0u32;
    while Instant::now() < until {
        let _ = SessionDrive::read(&*listener, false);
        reads += 1;
    }
    assert!(
        reads < 40,
        "an idle listener was woken {reads} times in half a second"
    );
}

/// A session of the world that listens on a `tcp/` port the world's stack picks on the session's
/// host and dials nothing, handed to the world, with the endpoint it is bound to. `tune` states
/// what a test changes.
pub(super) fn world_listening(
    sim: &Sim,
    tune: impl FnOnce(&mut CoopConfig),
) -> (HandedSession, String) {
    world_listening_on(sim, SESSION_HOST, tune)
}

/// [`world_listening`] on the host `at`, a further node of the world.
pub(super) fn world_listening_on(
    sim: &Sim,
    at: IpAddr,
    tune: impl FnOnce(&mut CoopConfig),
) -> (HandedSession, String) {
    let mut config = CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec![format!("tcp/{at}:0")],
        ..client_config()
    };
    tune(&mut config);
    let engine = sim.open_ip_on(at, config);
    let endpoint = engine.listening().pop().expect("one port is bound");
    (sim.hand(engine), endpoint)
}

/// The host `10.0.0.{last}` of the world, beside the session's.
pub(super) fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// A client session on the host `10.0.0.{last}` that dials `endpoint`, handed to the world: its
/// open's waits turn the sessions handed over before it, the listener among them.
pub(super) fn world_client(sim: &Sim, endpoint: &str, last: u8, id: u8) -> HandedSession {
    sim.open_handed(
        host(last),
        CoopConfig {
            endpoints: vec![endpoint.to_owned()],
            zid: config_zid(id),
            ..client_config()
        },
    )
}

/// A connection the test holds from the host `10.0.0.{last}` to the port `endpoint` names, which
/// never speaks.
fn raw_dial(endpoint: &str, last: u8) -> SimStream {
    let at: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    SimTcpDial::on(host(last))
        .dial(at)
        .expect("the port accepts")
}

/// Whether the other end has closed `stream`: a read past what waits finds the end of the stream.
/// A stream still open reads nothing, which is the answer of a peer that holds it.
fn closed_by_peer(stream: &SimStream) -> bool {
    let mut buf = [0u8; 256];
    loop {
        match stream.try_read(&mut buf) {
            Ok(Some(0)) | Err(_) => return true,
            Ok(Some(_)) => {}
            Ok(None) => return false,
        }
    }
}

/// A subscriber on `key` of `session`, and what it has heard.
fn hearing(session: &IpEngine, key: &'static str) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = heard.clone();
    session
        .declare_subscriber_on_wire(
            key,
            WireKey::literal(),
            Locality::Any,
            None,
            SubscriberSink::shared(move |sample: &dyn SampleView| {
                into.lock().unwrap().push(sample.payload().to_vec());
            }),
        )
        .expect("the session declares the subscriber");
    heard
}

/// `peer` puts `payload` on `key`, remote only.
fn put(peer: &IpEngine, key: &str, payload: &[u8]) {
    peer.publish_on_wire_all(
        key,
        &WireKey::literal(),
        payload,
        &PublishOptions::put().with_locality(Locality::Remote),
    )
    .expect("a put the link carries");
}

/// A listener hears what each of two clients publishes, asks both of them with one get, and goes
/// on over the other when one is lost. The control is the listener before any client: it is open,
/// bound to the port it states, and has no face. Run in the world under each seed of `SEEDS`,
/// every session handed to it.
#[test]
fn a_listener_hears_and_asks_every_client_it_has_taken() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |_| {});
        assert!(
            endpoint.starts_with(&format!("tcp/{SESSION_HOST}:")) && !endpoint.ends_with(":0"),
            "the endpoint states the port the stack picked, not the 0 asked for: {endpoint}"
        );
        assert_eq!(
            listener.faces_up(),
            0,
            "CONTROL: a listener holds no face until a peer comes"
        );
        let heard = hearing(&listener, "demo/l/**");

        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the listener to hold both faces", || {
            listener.faces_up() == 2
        });
        put(&first, "demo/l/x", b"from-first");
        put(&second, "demo/l/x", b"from-second");
        sim.turns_until("the listener to hear both", || {
            heard.lock().unwrap().len() == 2
        });
        let mut payloads = heard.lock().unwrap().clone();
        payloads.sort();
        assert_eq!(payloads, [b"from-first".to_vec(), b"from-second".to_vec()]);

        // Each client answers on a key of its own under the one the listener asks: the get names no
        // consolidation, so it consolidates `Latest` over both legs, one reply a key, and two clients
        // answering one key would leave one answer. The listener's one get is one leg for each face,
        // with one callback for the get, dropped once both Finals are in.
        for (peer, key, text) in [
            (&first, "demo/g/first", &b"a-first"[..]),
            (&second, "demo/g/second", &b"a-second"[..]),
        ] {
            peer.declare_queryable_on_wire(
                "demo/g/**",
                WireKey::literal(),
                false,
                Locality::Any,
                None,
                QueryableSink::shared(
                    move |_query: &dyn QueryView,
                          out: &mut dyn ReplyOut,
                          _holder: &dyn QueryHolder| {
                        out.reply_keyed(key, text)
                            .expect("a reply on a key under the query's");
                    },
                ),
            )
            .expect("the engine has queryables in this build");
        }
        let replies = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
        let ended = Arc::new(Mutex::new(0usize));
        struct End(Arc<Mutex<usize>>);
        impl Drop for End {
            fn drop(&mut self) {
                *self.0.lock().unwrap() += 1;
            }
        }
        let issued = listener.get_on_wire(
            "demo/g/*",
            &WireKey::literal(),
            &remote_get(),
            None,
            &mut || {
                let end = End(ended.clone());
                let into = replies.clone();
                ReplyCallback::shared(move |view: &dyn ReplyView| {
                    let _held = &end;
                    into.lock()
                        .unwrap()
                        .push((view.keyexpr().to_owned(), view.payload().to_vec()));
                })
            },
        );
        assert_eq!(issued, Ok(2), "one leg for each face the listener holds");
        sim.turns_until("the get to end with both legs", || {
            *ended.lock().unwrap() == 1
        });
        let mut answers = replies.lock().unwrap().clone();
        answers.sort();
        assert_eq!(
            answers,
            [
                ("demo/g/first".to_owned(), b"a-first".to_vec()),
                ("demo/g/second".to_owned(), b"a-second".to_vec()),
            ],
            "each client's answer, on its own key"
        );

        // A client that goes takes its face and nothing else with it.
        drop(first);
        sim.turns_until("the lost client's face to go", || listener.faces_up() == 1);
        put(&second, "demo/l/y", b"still-here");
        sim.turns_until("the listener to hear the client that is left", || {
            heard.lock().unwrap().len() == 3
        });
    });
}

/// A connection that arrives when the session holds as many faces as it may is closed unread, and
/// the faces it holds go on. The control is the same flow with room for one more, where the
/// connection is kept once the world rests: it is the listener's bound and not its handling of a
/// raw connection that closes the first. Run under each seed of `SEEDS`.
#[test]
fn a_connection_past_max_faces_is_closed_unread() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (full, endpoint) = world_listening(&sim, |config| config.max_faces = 1);
        let _held = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the one face to be up", || full.faces_up() == 1);
        let over = raw_dial(&endpoint, 4);
        sim.turns_until("the listener, full, to close the connection", || {
            closed_by_peer(&over)
        });
        assert_eq!(full.faces_up(), 1, "and the face it holds stands");
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (roomy, endpoint) = world_listening(&sim, |config| config.max_faces = 2);
        let _held = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the one face to be up", || roomy.faces_up() == 1);
        let kept = raw_dial(&endpoint, 4);
        sim.turns_to_rest();
        assert!(
            !closed_by_peer(&kept),
            "CONTROL: with room for another face the connection is kept"
        );
    });
}

/// A full listener counts a face it has lost track of until the face's lease ends, as zenoh-pico
/// counts a peer in its list until then (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
/// `if (_z_transport_peer_unicast_slist_len(ztu->_peers) >= Z_LISTEN_MAX_CONNECTION_NB) {`): a
/// connection that arrives while the silent face still holds its link and that link's buffers is
/// closed unread, and one that arrives after the lease took the face is taken. The link of the
/// face taken in its place, and the face that stood all along, carry every sample whole: no link
/// reads into buffers another still holds. The CONTROL is the full listener before the face goes
/// silent, whose two faces are heard. The face goes silent when the test takes it back from the
/// world, and its lease ends on the clock the turns move. Run under each seed of `SEEDS`.
#[test]
fn a_full_listener_takes_a_lost_faces_place_once_its_lease_ends_and_not_before() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (full, endpoint) = world_listening(&sim, |config| {
            config.max_faces = 2;
            config.accept_pending = 1;
        });
        let heard = hearing(&full, "demo/full/**");
        let put = |peer: &IpEngine, tag: u8, at: u8| {
            // Long enough that a batch holds a few, so a sample read into another link's buffer
            // would show in its bytes.
            let payload = vec![tag ^ at; 200 + usize::from(at)];
            peer.publish_on_wire_all(
                "demo/full/x",
                &WireKey::literal(),
                &payload,
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            )
            .expect("a put the link carries");
            payload
        };

        let silent = sim.open_ip_on(
            host(3),
            CoopConfig {
                endpoints: vec![endpoint.clone()],
                zid: config_zid(0xc1),
                lease_ms: 600,
                ..client_config()
            },
        );
        let silent_turned = sim.beside(&silent);
        let standing = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the listener to be full", || full.faces_up() == 2);
        let mut expected = vec![put(&*silent, 0x10, 0), put(&*standing, 0x20, 0)];
        sim.turns_until("CONTROL: both faces heard", || {
            heard.lock().unwrap().len() == 2
        });

        // The face goes silent: its link stays open and nothing of its session is stepped, so the
        // listener learns of it only when the lease it advertised ends.
        drop(silent_turned);
        let early = raw_dial(&endpoint, 5);
        sim.turns_until(
            "the listener, full while the silent face is counted, to close the connection",
            || closed_by_peer(&early),
        );
        sim.turns_with_time(10, "the silent face's lease to end", || {
            full.faces_up() == 1
        });

        let late = world_client(&sim, &endpoint, 6, 0xc3);
        sim.turns_until("the face taken in its place", || full.faces_up() == 2);
        for at in 1..=12u8 {
            expected.push(put(&*standing, 0x20, at));
            expected.push(put(&*late, 0x30, at));
        }
        sim.turns_until("every sample of both links", || {
            heard.lock().unwrap().len() == expected.len()
        });
        let mut got = heard.lock().unwrap().clone();
        got.sort();
        expected.sort();
        assert_eq!(got, expected, "each sample whole, as it was sent");
    });
}

/// A connection that arrives while as many handshakes are under way as the session allows is
/// closed unread; one inside the bound is kept, and the handshake under way is not disturbed.
/// Run under each seed of `SEEDS`, the absences read once the world rests.
#[test]
fn a_connection_past_accept_pending_is_closed_unread() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| config.accept_pending = 1);
        let pending = raw_dial(&endpoint, 3);
        sim.turns_to_rest();
        assert!(
            !closed_by_peer(&pending),
            "CONTROL: the first connection is inside the bound and is kept"
        );
        let over = raw_dial(&endpoint, 4);
        sim.turns_until(
            "the listener to close the second handshake's connection",
            || closed_by_peer(&over),
        );
        sim.turns_to_rest();
        assert!(
            !closed_by_peer(&pending),
            "and the handshake under way is not disturbed"
        );
        assert_eq!(listener.faces_up(), 0);
    });
}

/// A connection that never speaks is let go when the handshake's bound passes, by the session's
/// clock and not before: the face it took is removed with its link, and the port takes the next
/// connection as before. The CONTROL is the connection at rest inside the bound, kept. Run under
/// each seed of `SEEDS`, the clock moved 10 ms a turn.
#[test]
fn a_connection_that_never_speaks_is_let_go_when_the_bound_passes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| {
            config.timeouts.accepting_inactivity_ms = 300;
        });
        let silent = raw_dial(&endpoint, 3);
        sim.turns_to_rest();
        assert!(
            !closed_by_peer(&silent),
            "CONTROL: inside the bound the connection is kept"
        );
        let since = sim.clock().now_us();
        sim.turns_with_time(10, "the listener to let the silent connection go", || {
            closed_by_peer(&silent)
        });
        assert!(
            sim.clock().now_us() - since >= 300_000,
            "let go at {} us, inside the bound",
            sim.clock().now_us() - since
        );
        // The port is not spent: a client that speaks is taken.
        let _client = world_client(&sim, &endpoint, 4, 0xc1);
        sim.turns_until("a client to be taken after it", || listener.faces_up() == 1);
    });
}

/// A session that listens on a `udp/` port takes each client that dials it as a face of its own,
/// over the port's one socket: it hears what each publishes, and when one goes it keeps the other's
/// face. The CONTROL is the listener before any client: bound to the port it states, holding no
/// face. Run under each seed of `SEEDS`.
#[cfg(feature = "udp-listen")]
#[test]
fn a_udp_listener_takes_each_client_as_a_face_of_its_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| {
            config.listen = vec![format!("udp/{SESSION_HOST}:0")];
        });
        assert!(
            endpoint.starts_with(&format!("udp/{SESSION_HOST}:")) && !endpoint.ends_with(":0"),
            "the endpoint states the port the stack picked, not the 0 asked for: {endpoint}"
        );
        assert_eq!(
            listener.faces_up(),
            0,
            "CONTROL: a listener holds no face until a peer comes"
        );
        let heard = hearing(&listener, "demo/u/**");
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the listener to hold both faces", || {
            listener.faces_up() == 2
        });
        put(&first, "demo/u/x", b"u-first");
        put(&second, "demo/u/x", b"u-second");
        sim.turns_until("the listener to hear both", || {
            heard.lock().unwrap().len() == 2
        });
        let mut payloads = heard.lock().unwrap().clone();
        payloads.sort();
        assert_eq!(payloads, [b"u-first".to_vec(), b"u-second".to_vec()]);

        // A client that goes takes its face and its source on the port with it, and nothing else.
        drop(first);
        sim.turns_until("the lost client's face to go", || listener.faces_up() == 1);
        put(&second, "demo/u/y", b"u-still-here");
        sim.turns_until("the listener to hear the client that is left", || {
            heard.lock().unwrap().len() == 3
        });
    });
}

/// A datagram that opens no session, sent to a `udp/` port, takes no face, and the port takes a
/// client that dials after it. The CONTROL is that client. Run under each seed of `SEEDS`, the
/// absence read once the world rests.
#[cfg(feature = "udp-listen")]
#[test]
fn a_stray_datagram_on_a_udp_port_takes_no_face() {
    use wz_runtime_coop::udp_link::DatagramSocket;

    use super::sim::SimUdpSocket;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| {
            config.listen = vec![format!("udp/{SESSION_HOST}:0")];
        });
        let at: SocketAddr = endpoint
            .trim_start_matches("udp/")
            .parse()
            .expect("a udp endpoint names an address");
        let stray =
            SimUdpSocket::bind(SocketAddr::new(host(3), 0)).expect("a socket of the test's");
        stray
            .send_to(at, &[0x05, 0x00])
            .expect("the datagram is sent");
        sim.turns_to_rest();
        assert_eq!(listener.faces_up(), 0, "a stray opens no face");
        let _client = world_client(&sim, &endpoint, 4, 0xc1);
        sim.turns_until("CONTROL: a client to be taken after it", || {
            listener.faces_up() == 1
        });
    });
}

/// Step `engine` on this thread until `done`, for at most five seconds: how many reads it took.
fn reads_until(engine: &Engine, what: &str, mut done: impl FnMut() -> bool) -> usize {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut reads = 0;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        let _ = SessionDrive::read(engine, false);
        reads += 1;
    }
    reads
}

/// The puts a client writes in one batch window reach a listener's subscriber over the stream
/// link where they lie in the link's receive buffer: each put is handed once where it lies, none
/// copied, and the listener hands them all out in a few reads
/// however many the batch holds (one or two when nothing else arrives; at most a quarter of the
/// puts is asserted), where a link that handed one sample where it lies a read took a read a put.
/// The listener is stepped by this thread, so each read is counted. The CONTROL is the
/// subscriber's count.
#[test]
fn the_puts_of_one_stream_batch_are_handed_where_they_lie_in_a_few_reads() {
    let engine = open_with(CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        ..client_config()
    });
    let endpoint = engine.listening().pop().expect("one port is bound");
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    engine
        .declare_subscriber_on_wire("demo/s/**", WireKey::literal(), Locality::Any, None, {
            let count = count.clone();
            SubscriberSink::shared(move |_sample: &dyn SampleView| {
                count.fetch_add(1, Ordering::SeqCst);
            })
        })
        .expect("the session declares the subscriber");
    // The client's open waits for the listener's answer, and this thread is what steps the
    // listener: the client opens on a thread of its own meanwhile.
    let dialing = std::thread::spawn(move || client(&endpoint, 0xc1));
    reads_until(&engine, "the client's face", || engine.faces_up() == 1);
    let peer = dialing.join().expect("the client opens");
    // What the handshake and the declarations left on the link is read before the batch is sent.
    std::thread::sleep(Duration::from_millis(100));
    for _ in 0..4 {
        let _ = SessionDrive::read(&*engine, false);
    }

    const PUTS: usize = 32;
    assert_eq!(
        peer.batch_all(BatchStep::Start),
        1,
        "the client's link opens a window"
    );
    for _ in 0..PUTS {
        peer.publish_on_wire_all(
            "demo/s/x",
            &WireKey::literal(),
            b"x",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the window holds");
    }
    assert_eq!(
        peer.batch_all(BatchStep::Stop),
        1,
        "the window is written as it closes"
    );
    std::thread::sleep(Duration::from_millis(100));
    let (handed, lent) = (engine.samples_handed(), engine.samples_lent());
    let reads = reads_until(&engine, "the puts", || {
        received.load(Ordering::SeqCst) == PUTS
    });
    assert_eq!(
        engine.samples_handed() - handed,
        PUTS,
        "each put of the batch handed once"
    );
    assert_eq!(
        engine.samples_lent() - lent,
        PUTS,
        "each put handed where it lies in the stream link's buffer, none copied"
    );
    assert!(
        reads <= PUTS / 4,
        "{reads} reads for {PUTS} puts of one batch: a few, not one a put"
    );
}

/// A read whose step left a link holding input goes on with it at once, with no wait worked out
/// for it: here a second batch lies whole in the stream link's buffer behind the first. Where the
/// session keeps a round, the one read hands both out, the session taken once for its wait and
/// once a batch, and moves the links once at most, after the second. Where the read steps the
/// link itself (`direct`), the one step of the face takes both, one take a batch, so the wait, the
/// look at the life and the pump's deadlines are paid once for the two. Turned red by a read that
/// ends after the first batch while the link holds the second, or one that moves the links after
/// each batch; with `direct`, by a step that takes one batch a read
/// (`CoopEngine::take_held_input`).
#[test]
fn a_read_goes_on_with_the_input_its_step_left_held() {
    let engine = open_with(CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        ..client_config()
    });
    let endpoint = engine.listening().pop().expect("one port is bound");
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    engine
        .declare_subscriber_on_wire("demo/s/**", WireKey::literal(), Locality::Any, None, {
            let count = count.clone();
            SubscriberSink::shared(move |_sample: &dyn SampleView| {
                count.fetch_add(1, Ordering::SeqCst);
            })
        })
        .expect("the session declares the subscriber");
    let dialing = std::thread::spawn(move || client(&endpoint, 0xc1));
    reads_until(&engine, "the client's face", || engine.faces_up() == 1);
    let peer = dialing.join().expect("the client opens");
    std::thread::sleep(Duration::from_millis(100));
    for _ in 0..4 {
        let _ = SessionDrive::read(&*engine, false);
    }

    const PUTS: usize = 8;
    let put = || {
        peer.publish_on_wire_all(
            "demo/s/x",
            &WireKey::literal(),
            b"x",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the window holds");
    };
    assert_eq!(
        peer.batch_all(BatchStep::Start),
        1,
        "the client's link opens a window"
    );
    for _ in 0..PUTS {
        put();
    }
    assert_eq!(
        peer.batch_all(BatchStep::Flush),
        1,
        "the first batch is written"
    );
    for _ in 0..PUTS {
        put();
    }
    assert_eq!(
        peer.batch_all(BatchStep::Stop),
        1,
        "the second batch is written"
    );
    std::thread::sleep(Duration::from_millis(100));
    #[cfg(wz_round)]
    {
        let takes = |engine: &Engine| engine.takes.core.load(Ordering::SeqCst);
        let (before, polls) = (takes(&engine), engine.link_polls());
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(
            (takes(&engine) - before, received.load(Ordering::SeqCst)),
            (3, 2 * PUTS),
            "the read works out its wait, steps once a batch and hands both batches out"
        );
        assert!(
            engine.link_polls() - polls <= 1,
            "one move of the links at most, after the second batch"
        );
    }
    #[cfg(not(wz_round))]
    {
        let takes = engine.takes.pump_reads.load(Ordering::SeqCst);
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(
            received.load(Ordering::SeqCst),
            2 * PUTS,
            "the one read hands out both batches, the one held behind the first too"
        );
        assert_eq!(
            engine.takes.pump_reads.load(Ordering::SeqCst) - takes,
            2,
            "one take a batch, in the one step"
        );
    }
}

/// A listener's read turns the face that holds its client's link and passes over the dial role's
/// face, which dials nothing and holds no link: a look at it would move nothing, and the client's
/// face's look serves the session's own bookkeeping. With no client, the dial role's face is the
/// one a read turns all the same. Turned red by a read that turns a face at rest beside another
/// (`DirectFace::rests` in `CoopEngine::read_faces`, or a dial role that dials nothing not
/// noted at rest by the open), or one that turns no face when every face rests.
#[cfg(not(wz_round))]
#[test]
fn a_listeners_read_passes_over_its_resting_dial_face() {
    let engine = open_with(CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa2),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        ..client_config()
    });
    let endpoint = engine.listening().pop().expect("one port is bound");
    let turns = |engine: &Engine| engine.takes.face_turns.load(Ordering::SeqCst);
    let before = turns(&engine);
    let _ = SessionDrive::read(&*engine, false);
    assert_eq!(
        turns(&engine) - before,
        1,
        "with no client the dial role's face is turned all the same"
    );
    let dialing = std::thread::spawn(move || client(&endpoint, 0xc2));
    reads_until(&engine, "the client's face", || engine.faces_up() == 1);
    let _peer = dialing.join().expect("the client opens");
    std::thread::sleep(Duration::from_millis(100));
    for _ in 0..4 {
        let _ = SessionDrive::read(&*engine, false);
    }
    assert_eq!(
        engine.direct_faces().1,
        2,
        "CONTROL: the dial role's face and the client's are both in the read's walk"
    );
    let before = turns(&engine);
    let _ = SessionDrive::read(&*engine, false);
    assert_eq!(
        turns(&engine) - before,
        1,
        "the client's face alone is turned"
    );
}

/// A listener's read walks its face table up to the last row that holds a face and no further:
/// with one client, the dial role's row and the client's, whatever rows the table keeps for faces
/// to come. A second client moves the bound to its row, and the bound comes back as each client's
/// face goes. Turned red by walks of every row of the table (`DirectFaces::walked`), or a bound
/// that a face's going leaves where it was (`DirectFaces::hold_face`).
#[cfg(not(wz_round))]
#[test]
fn a_listeners_walk_ends_at_its_last_held_row() {
    let (listener, endpoint) = listening(|config| config.max_faces = 3);
    assert_eq!(
        listener.walked_rows(),
        1,
        "with no client, the dial role's row alone"
    );
    let first = client(&endpoint, 0xc1);
    eventually("the first face", || listener.faces_up() == 1);
    assert!(
        listener.direct_faces().0 >= 3,
        "CONTROL: the table keeps a row for each face it admits beside the dial role's"
    );
    assert_eq!(
        listener.walked_rows(),
        2,
        "the dial role's row and the first client's"
    );
    let second = client(&endpoint, 0xc2);
    eventually("the second face", || listener.faces_up() == 2);
    assert_eq!(
        listener.walked_rows(),
        3,
        "the bound moves to the second client's row"
    );
    drop(second);
    eventually("the second client's face to go", || {
        listener.walked_rows() == 2
    });
    drop(first);
    eventually("the first client's face to go", || {
        listener.walked_rows() == 1
    });
}

/// An operation of a listener holds the send place of each face that holds a link, reaches each
/// face through the wire its hold keeps in that face, and lets every place go as it ends: with two
/// clients, both faces are held and reached, none by a try, and no place is held after. Turned red
/// by a hold that keeps a face's place past the operation (`FacesMark`'s drop), skips a face
/// (`CoopEngine::hold_faces`), or finds a face's wire by anything but the face it holds
/// (`FacesMark::wire_of`).
#[cfg(not(wz_round))]
#[test]
fn an_operation_holds_every_face_with_a_link_and_lets_each_go() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let first = client(&endpoint, 0xc1);
    let second = client(&endpoint, 0xc2);
    eventually("both faces", || listener.faces_up() == 2);
    assert_eq!(
        listener.faces_reached_by_an_operation(),
        (2, 0),
        "each face that is up is reached through the wire the operation's hold keeps in it"
    );
    assert_eq!(
        listener.places_held_by_an_operation(),
        (2, 0),
        "each face whose place holds a link is held inside the operation"
    );
    eventually("every place let go after the operation", || {
        listener.places_held_now() == 0
    });
    drop((first, second));
}

/// The faces an operation holds name the one hold that keeps each: inside an operation, its own
/// hold finds both faces of a listener with two clients, and a hold under another mark finds
/// neither. Turned red by a face that answers its kept wire whatever the mark it is asked with
/// (`KeptSend::wire_for`), which would hand another holder's place to an operation that never
/// took it.
#[cfg(not(wz_round))]
#[test]
fn a_face_held_by_an_operation_is_found_by_that_hold_alone() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let first = client(&endpoint, 0xc1);
    let second = client(&endpoint, 0xc2);
    eventually("both faces", || listener.faces_up() == 2);
    assert_eq!(
        listener.faces_found_by_an_operation_and_another_hold(),
        (2, 0),
        "the operation's hold finds both faces, a hold under another mark none"
    );
    drop((first, second));
}

/// An operation on a closed listener runs nothing, and leaves no face's place held: the places
/// taken before the session was found closed are let go of with the hold. CONTROL: the open
/// listener runs it. Turned red by a hold that runs the operation on a closed session
/// (`CoopEngine::hold_faces` without `CoopEngine::live`), or that keeps the places it took.
#[cfg(not(wz_round))]
#[test]
fn an_operation_on_a_closed_listener_runs_nothing_and_holds_nothing() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    let first = client(&endpoint, 0xc1);
    eventually("the face", || listener.faces_up() == 1);
    assert!(
        listener.an_operation_runs(),
        "CONTROL: an open session runs it"
    );
    SessionDrive::close(&*listener);
    assert!(!listener.an_operation_runs(), "the closed session ran it");
    assert_eq!(
        listener.places_held_now(),
        0,
        "the places taken before the session was found closed are let go of"
    );
    drop(first);
}

/// A row a face left is noted at rest by that face's last look, and the face an attach gives it
/// next wakes it: the attached dial lies in the face's record, asked only by the face's own look,
/// so a read that passed the row over would never dial. CONTROL: the row's first
/// face, taken off the port, comes up and goes. Turned red by a row given a face and left at rest
/// (`DirectFaces::hold_face` not ending `DirectFace::rests`).
#[cfg(not(wz_round))]
#[test]
fn a_row_a_face_left_wakes_for_the_face_an_attach_gives_it() {
    let (listener, endpoint) = listening(|config| config.max_faces = 1);
    let first = client(&endpoint, 0xc1);
    eventually("CONTROL: the taken face", || listener.faces_up() == 1);
    drop(first);
    eventually("the taken face to go", || {
        listener.faces_up() == 0 && listener.walked_rows() == 1
    });
    let (other, other_endpoint) = listening(|config| config.zid = config_zid(0xa3));
    listener
        .attach_face(&other_endpoint)
        .expect("the attach takes the row the taken face left");
    eventually("the attached face, in the row the taken face left", || {
        listener.faces_up() == 1 && other.faces_up() == 1
    });
    assert_eq!(
        listener.walked_rows(),
        2,
        "the attached face holds the one row past the dial role's"
    );
}

/// A listener's client face, up with nothing owed while the dial role's face rests, is found quiet
/// by its own look, and so is each of two beside each other: what one face is decides nothing of
/// another's mark, the quiet read reading every face that does not rest. Once one client has gone
/// the other is quiet still. CONTROL: a listener with no client has no quiet face. Turned red by a
/// look that never marks its face quiet (`CoopEngine::quiet_until`), or one that holds a face
/// unquiet for another that does not rest.
#[cfg(not(wz_round))]
#[test]
fn each_face_is_found_quiet_by_its_own_look_beside_another() {
    let (listener, endpoint) = listening(|config| config.max_faces = 2);
    assert_eq!(
        listener.quiet_faces(),
        0,
        "CONTROL: a listener with no client has no quiet face"
    );
    let first = client(&endpoint, 0xc1);
    eventually("the first client's face", || listener.faces_up() == 1);
    eventually("the lone face found quiet", || listener.quiet_faces() == 1);
    let second = client(&endpoint, 0xc2);
    eventually("the second client's face", || listener.faces_up() == 2);
    eventually("both faces found quiet beside each other", || {
        listener.quiet_faces() == 2
    });
    drop(second);
    eventually("the first face alone, and quiet still", || {
        listener.faces_up() == 1 && listener.quiet_faces() == 1
    });
    drop(first);
}

/// A listener's read task reads its two quiet client faces in one run to the looks' deadline: puts
/// from each client in turn, each its own batch, are each read by a step of its own face in that
/// run, and cost the faces a few turns between them, not one a batch. The CONTROL is the takes,
/// one a put at least. Turned red by a run entered for one face alone (`CoopEngine::read_quiet`
/// returning where a second face does not rest), or a kept set that leaves a face's link out
/// (`LinkSupervisor::run_waits`), whose puts would then wait for the deadline.
#[cfg(not(wz_round))]
#[test]
fn a_quiet_read_of_two_faces_turns_them_once_a_deadline_not_once_a_batch() {
    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.max_faces = 2;
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_subscriber_on_wire("demo/quiet/**", WireKey::literal(), Locality::Any, None, {
            SubscriberSink::shared(move |_sample: &dyn SampleView| {
                count.fetch_add(1, Ordering::SeqCst);
            })
        })
        .expect("the listener declares the subscriber");
    let peers = [client(&endpoint, 0xc1), client(&endpoint, 0xc2)];
    let put = |peer: &Stepped| {
        peer.publish_on_wire_all(
            "demo/quiet/x",
            &WireKey::literal(),
            b"q",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    };
    for peer in &peers {
        let before = heard.load(Ordering::SeqCst);
        eventually("a put heard once the client knows the subscriber", || {
            put(peer);
            std::thread::sleep(Duration::from_millis(10));
            heard.load(Ordering::SeqCst) > before
        });
    }
    eventually("both faces found quiet", || listener.quiet_faces() == 2);
    let from = heard.load(Ordering::SeqCst);
    let (turns, takes) = (
        listener.takes.face_turns.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        put(&peers[n % 2]);
        eventually("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    let takes = listener.takes.pump_reads.load(Ordering::SeqCst) - takes;
    assert!(takes >= PUTS, "CONTROL: one take a put at least, {takes}");
    assert!(
        turns * 4 < PUTS,
        "the faces were turned {turns} times for {PUTS} batches"
    );
}

/// A listener's read task reads its one quiet client face alone to the look's deadline: a run of
/// puts, each its own batch, each read in a take of its own, costs the face a few turns, not one
/// a batch. The CONTROL is the takes, one a put at least. Turned red by a read that never enters
/// the quiet read (`CoopEngine::read_quiet`), or a look that never marks its face quiet.
#[cfg(not(wz_round))]
#[test]
fn a_quiet_read_turns_its_face_once_a_deadline_not_once_a_batch() {
    const PUTS: usize = 40;
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 1_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_subscriber_on_wire("demo/quiet/**", WireKey::literal(), Locality::Any, None, {
            SubscriberSink::shared(move |_sample: &dyn SampleView| {
                count.fetch_add(1, Ordering::SeqCst);
            })
        })
        .expect("the listener declares the subscriber");
    let peer = client(&endpoint, 0xc1);
    let put = || {
        peer.publish_on_wire_all(
            "demo/quiet/x",
            &WireKey::literal(),
            b"q",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    };
    eventually("a put heard once the client knows the subscriber", || {
        put();
        std::thread::sleep(Duration::from_millis(10));
        heard.load(Ordering::SeqCst) > 0
    });
    eventually("the listener's face found quiet", || {
        listener.quiet_faces() == 1
    });
    let from = heard.load(Ordering::SeqCst);
    let (turns, takes) = (
        listener.takes.face_turns.load(Ordering::SeqCst),
        listener.takes.pump_reads.load(Ordering::SeqCst),
    );
    for n in 1..=PUTS {
        put();
        eventually("the put heard", || heard.load(Ordering::SeqCst) >= from + n);
    }
    let turns = listener.takes.face_turns.load(Ordering::SeqCst) - turns;
    let takes = listener.takes.pump_reads.load(Ordering::SeqCst) - takes;
    assert!(takes >= PUTS, "CONTROL: one take a put at least, {takes}");
    assert!(
        turns * 4 < PUTS,
        "the face was turned {turns} times for {PUTS} batches"
    );
}

/// A connection that arrives while the listener reads its one face quietly ends that read at
/// once: the port is in what the quiet read waits on, so the connection is taken long before the
/// read's own deadline. The first client's lease is long, so the listener's keep-alive to it is
/// due past that deadline too, and the puts it makes are what the listener reads. CONTROL: the
/// first face was found quiet. Turned red by a quiet read that waits on its face's link alone
/// (`LinkSupervisor::run_waits` leaving the port out).
#[cfg(not(wz_round))]
#[test]
fn a_connection_arriving_during_a_quiet_read_is_taken_at_once() {
    let (listener, endpoint) = listening(|config| {
        config.max_faces = 2;
        config.idle_wait_ms = 10_000;
        config.lease_ms = 60_000;
    });
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_subscriber_on_wire("demo/quiet/**", WireKey::literal(), Locality::Any, None, {
            SubscriberSink::shared(move |_sample: &dyn SampleView| {
                count.fetch_add(1, Ordering::SeqCst);
            })
        })
        .expect("the listener declares the subscriber");
    let first = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        lease_ms: 60_000,
        ..client_config()
    }));
    eventually("the first client's face", || listener.faces_up() == 1);
    eventually("a put heard once the client knows the subscriber", || {
        first
            .publish_on_wire_all(
                "demo/quiet/x",
                &WireKey::literal(),
                b"q",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(10));
        heard.load(Ordering::SeqCst) > 0
    });
    eventually("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    // The quiet read is under way once its pass has waited at least once.
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    let second = client(&endpoint, 0xc2);
    eventually("the second client's face", || listener.faces_up() == 2);
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(3),
        "the connection waited for the quiet read's deadline: {took:?}"
    );
    drop(second);
    drop(first);
}

/// The read task's stop ends a quiet read within one wait bound of the session: the read's
/// deadline is never past the look's reading and `idle_wait_ms`, however far the face's own due
/// lies. CONTROL: the face was found quiet. Turned red by a deadline without that bound
/// (`CoopEngine::quiet_until`), whose read would wait for the pump's keep-alive.
#[cfg(not(wz_round))]
#[test]
fn the_read_tasks_stop_ends_a_quiet_read_within_one_wait_bound() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 300;
        config.lease_ms = 60_000;
    });
    let peer = client(&endpoint, 0xc1);
    eventually("the client's face", || listener.faces_up() == 1);
    eventually("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    SessionDrive::stop_read_task(&*listener).expect("the read task stops");
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(2),
        "the stop waited past one wait bound: {took:?}"
    );
    drop(peer);
}

/// A face's own deadlines are served by its look and its step, not by the session's bookkeeping:
/// a listener whose one client holds it to a short lease sends that client a keep-alive at each
/// third of the lease, and runs its bookkeeping at none of them. CONTROL: the bookkeeping ran as
/// the client's face came up, and the client's link is still up after several of its leases.
/// Turned red by a ledger due by a face's own deadline (`Core::settle_ledger`), which the look
/// reads before its step moves it, or by a keep-alive's verdict dispatched to the face's tables
/// (`DirectSink`), which counts as a write of them: either has each keep-alive's look run the
/// bookkeeping.
#[cfg(not(wz_round))]
#[test]
fn a_faces_keep_alive_runs_no_bookkeeping() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 10_000;
        config.lease_ms = 60_000;
    });
    let before_up = listener.services();
    let peer = Stepped::new(open_with(CoopConfig {
        endpoints: vec![endpoint.clone()],
        zid: config_zid(0xc1),
        lease_ms: 900,
        ..client_config()
    }));
    eventually("the client's face", || {
        listener.faces_up() == 1 && peer.faces_up() == 1
    });
    assert!(
        listener.services() > before_up,
        "CONTROL: the bookkeeping ran as the face came up"
    );
    // Whatever the bring-up left owed is served by the looks right after it.
    std::thread::sleep(Duration::from_millis(500));
    let before = listener.services();
    std::thread::sleep(Duration::from_millis(2_700));
    assert_eq!(
        (listener.faces_up(), peer.faces_up()),
        (1, 1),
        "CONTROL: the client's lease of the listener ran out"
    );
    assert_eq!(
        listener.services() - before,
        0,
        "the bookkeeping ran at a face's keep-alive"
    );
}

/// A quiet read leaves at its pump's keep-alive, however long the session's wait bound: a listener
/// whose lease is short and whose wait bound is long keeps its one client's link up while
/// nothing but keep-alives crosses it. CONTROL: the face was found quiet. Turned red by a quiet
/// read whose deadline leaves out the pump's due (`CoopEngine::quiet_until`, or the run's own
/// after each step), which would wait past the lease the client holds the listener to.
#[cfg(not(wz_round))]
#[test]
fn a_quiet_read_sends_the_keep_alive_on_time() {
    let (listener, endpoint) = listening(|config| {
        config.idle_wait_ms = 10_000;
        config.lease_ms = 1_000;
    });
    let peer = client(&endpoint, 0xc1);
    eventually("the client's face", || {
        listener.faces_up() == 1 && peer.faces_up() == 1
    });
    eventually("CONTROL: the face found quiet", || {
        listener.quiet_faces() == 1
    });
    std::thread::sleep(Duration::from_millis(3_000));
    assert_eq!(
        (listener.faces_up(), peer.faces_up()),
        (1, 1),
        "the link went while the listener read it quietly"
    );
}

/// A session whose one link is a stream waits on that link's input with nothing of the session
/// held, and the step after the wait reads what came: each put a listener makes reaches it after
/// such a wait. CONTROL: the listener, whose port is waited on beside its link, waits the same way.
/// Turned red by a lone link whose read waits some other way, which these waits would not count.
#[test]
fn a_lone_stream_link_is_waited_on_with_its_port_as_a_listener_is() {
    let (listener, endpoint) = listening(|_| {});
    let peer = client(&endpoint, 0xc1);
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    peer.declare_subscriber_on_wire("demo/rt/**", WireKey::literal(), Locality::Any, None, {
        let count = count.clone();
        SubscriberSink::shared(move |_sample: &dyn SampleView| {
            count.fetch_add(1, Ordering::SeqCst);
        })
    })
    .expect("the session declares the subscriber");
    eventually("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    let polls = peer.takes.polls.load(Ordering::SeqCst);
    const PUTS: usize = 4;
    for n in 1..=PUTS {
        listener
            .publish_on_wire_all(
                "demo/rt/x",
                &WireKey::literal(),
                b"rt",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        eventually("the client to hear the put", || {
            heard.load(Ordering::SeqCst) == n
        });
    }
    // A wait is counted as it begins: the first put may end the one under way as the count was
    // read, and each put after it ends a wait begun after its predecessor was heard.
    assert!(
        peer.takes.polls.load(Ordering::SeqCst) - polls >= PUTS - 1,
        "each put was read after a wait on the link's input"
    );
    assert!(
        listener.takes.polls.load(Ordering::SeqCst) > 0,
        "CONTROL: the listener waits on its port and its link together"
    );
}

/// The zid a config states is the one the open session announces, its trailing zero bytes left
/// off as zenoh writes an id.
#[test]
fn a_session_announces_the_zid_its_config_states_without_its_trailing_zeros() {
    let (node, _) = listening(|config| config.zid = Some(SessionZid::from([0x5a, 0x5b, 0, 0])));
    assert_eq!(SessionEngine::session_zid(&*node), [0x5a, 0x5b]);
}

/// A key a peer names by its declaration and a suffix one byte past the row the listener composes
/// keys in is refused where it lies and counted, and the session reads the count off its faces
/// (`CoopEngine::in_place_fallbacks`). A build that hands records through its round refuses the
/// owned projection there as well, which lies nowhere the round reads, and counts it apart
/// (`RoundCounts::unplaced`). The CONTROL is a key named the same way that fits the row: it is
/// composed there, heard, and counted nowhere. Turned red by a face whose counts the session does
/// not read (`Registry::in_place_fallbacks` folding no face).
#[test]
fn a_composed_key_past_the_row_is_counted_where_the_session_reads_it() {
    let (listener, endpoint) = listening(|_| {});
    let heard = Arc::new(Mutex::new(Vec::<String>::new()));
    let into = heard.clone();
    listener
        .declare_subscriber_on_wire(
            "**",
            WireKey::literal(),
            Locality::Any,
            None,
            SubscriberSink::shared(move |sample: &dyn SampleView| {
                into.lock().unwrap().push(sample.keyexpr().to_owned());
            }),
        )
        .expect("the session declares the subscriber");
    let peer = client(&endpoint, 0xc1);
    eventually("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    // One chunk one byte short of the bound: the declaration fits, and with `/x` after it the
    // key is one byte past the row.
    let long = "a".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES - 1);
    let fits = peer
        .acquire_keyexpr("demo/c")
        .expect("room for a declaration")
        .mapping_id();
    let past = peer
        .acquire_keyexpr(&long)
        .expect("room for a declaration")
        .mapping_id();
    // Blocking: under the client's pico profile a droppable put that finds its link's send held
    // by the client's own read task (a reply to the listener's interest as the face comes up) is
    // dropped and told, and every put is what the listener's counts are read for here.
    let remote = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block);
    let long_key = format!("{long}/x");
    for (id, key) in [(fits, "demo/c/x"), (past, long_key.as_str())] {
        peer.publish_on_wire_all(
            key,
            &WireKey::aliased(id, Some("/x".to_owned())),
            b"v",
            &remote,
        )
        .expect("a put the link carries");
    }
    // The literal put after them on the same reliable link is the mark that both have arrived.
    peer.publish_on_wire_all("demo/mark", &WireKey::literal(), b"m", &remote)
        .expect("a put the link carries");
    eventually("the listener to hear the mark", || {
        heard.lock().unwrap().iter().any(|key| key == "demo/mark")
    });
    assert!(
        heard.lock().unwrap().iter().any(|key| key == "demo/c/x"),
        "CONTROL: a composed key that fits the row is heard"
    );
    assert_eq!(listener.in_place_fallbacks().keyexpr_past_bound, 1);
    #[cfg(wz_round)]
    {
        let counts = listener.round_counts();
        assert_eq!(
            (counts.held_over, counts.unplaced),
            (1, 1),
            "the round refused the blocking put past the row and counted it apart"
        );
    }
}
