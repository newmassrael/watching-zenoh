// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session that listens: it binds a `tcp/` port, takes the connections that arrive as faces of
//! its own, and is the same session on each. The peers here are the engine itself in its client
//! role, so what is proved is the engine against the engine and not against a stand-in. Every test
//! runs in the simulated world (`tests::sim`) under each seed of its list: a session is handed to
//! the world and stepped by its turns as a read task steps it (`Sim::hand`), or read on the test's
//! own thread where what one read does is the subject (`Sim::reads_until`), a connection that never
//! speaks is a stream the test holds, and the bounds are read on the session's clock. What the read
//! task does on a thread of its own, against the wall clock, is `tests::listen_host`'s.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(any(feature = "push", wz_face_places))]
use wz_capi_port::BatchStep;
#[cfg(feature = "push")]
use wz_capi_port::ReplyCallback;
use wz_capi_port::{
    FilterPlane, QueryRow, QueryableSink, SessionApi, SessionDrive, SubscriberSink, WireKey,
};
use wz_runtime_coop::stream_link::{StreamDial, StreamSocket};
use wz_runtime_coop::ClockSource;
#[cfg(feature = "link-takeover")]
use wz_session_core::link_admission::{HeldLink, TakesOver};
use wz_session_core::locality::Locality;
#[cfg(feature = "push")]
use wz_session_core::policy::KeepAlivePace;
#[cfg(feature = "push")]
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::publish_options::PublishOptions;
#[cfg(feature = "push")]
use wz_session_core::qos::CongestionControl;
use wz_session_core::query_sink::QueryRef;
#[cfg(feature = "push")]
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::session_init_params::KeepAliveConf;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

#[cfg(all(debug_assertions, feature = "std", wz_face_places, wz_place_waits))]
use super::ended_look::hold_the_ended_look;
use super::get::remote_get;
use super::get::{ask, Leg};
use super::sim::{
    each_seed, HandedSession, IpEngine, SetClock, Sim, SimStream, SimTcpDial, SESSION_HOST,
};
pub(super) use super::sim::{host, world_listener_under};
#[cfg(all(
    feature = "push",
    any(
        all(feature = "std", wz_send_lock),
        all(
            debug_assertions,
            not(feature = "host-sys"),
            wz_face_places,
            feature = "shared-key-ids"
        )
    )
))]
use super::DoorPut;
use super::{client_config, config_zid};
use crate::{CoopConfig, CoopLinks, EngineHold, Session};

/// A session of the world that listens on a `tcp/` port the world's stack picks on the host `at`
/// and dials nothing, with the endpoint it is bound to, held by the test: handed to the world
/// ([`world_listening_on`]) or read on the test's own thread ([`world_reader`]). `tune` states
/// what a test changes.
pub(super) fn world_listener_on(
    sim: &Sim,
    at: IpAddr,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (EngineHold<IpEngine>, String) {
    world_listener_under(sim, at, tune, crate::engine::resolve_policy)
}

/// [`world_listening`] under the policies that deliver the session's own get to its own
/// queryables (`super::delivering_locally`), for the tests of a get to one node and of a
/// query's link peer.
#[cfg(all(
    feature = "local-queryable",
    any(feature = "get-to-peer", feature = "link-peer")
))]
pub(super) fn world_listening_delivering(
    sim: &Sim,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (HandedSession, String) {
    let (engine, endpoint) =
        world_listener_under(sim, SESSION_HOST, tune, super::delivering_locally);
    (sim.hand(engine), endpoint)
}

/// A session of the world that listens on a `tcp/` port the world's stack picks on the session's
/// host and dials nothing, handed to the world, with the endpoint it is bound to. `tune` states
/// what a test changes.
pub(super) fn world_listening(
    sim: &Sim,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (HandedSession, String) {
    world_listening_on(sim, SESSION_HOST, tune)
}

/// [`world_listening`] on the host `at`, a further node of the world.
pub(super) fn world_listening_on(
    sim: &Sim,
    at: IpAddr,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (HandedSession, String) {
    let (engine, endpoint) = world_listener_on(sim, at, tune);
    (sim.hand(engine), endpoint)
}

/// A session of the world listening on the session's host that the test reads on its own thread
/// (`Sim::reads_until`, `SessionDrive::read`), as a program reads its session where no read task
/// runs: each of its reads is the test's to count.
fn world_reader(
    sim: &Sim,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (EngineHold<IpEngine>, String) {
    world_listener_on(sim, SESSION_HOST, tune)
}

/// What `arrive` brings to `listener`, a session the test reads on its own thread: the listener is
/// handed to the world while a client's open waits on its answer, until it holds `faces` faces and
/// the world rests, and is then the test's to read again.
pub(super) fn arrived<T, L: CoopLinks + 'static>(
    sim: &Sim,
    listener: &EngineHold<Session<L, SetClock>>,
    faces: usize,
    arrive: impl FnOnce() -> T,
) -> T {
    let turned = sim.beside(listener);
    let arrival = arrive();
    sim.turns_until("the listener to take the client", || {
        listener.faces_up() == faces
    });
    sim.turns_to_rest();
    drop(turned);
    arrival
}

/// A subscriber on `key` of `session`, and how many samples it has heard.
pub(super) fn counting<L: CoopLinks + 'static>(
    session: &Session<L, SetClock>,
    key: &'static str,
) -> Arc<AtomicUsize> {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// A client session on the host `10.0.0.{last}` that dials `endpoint`, handed to the world: its
/// open's waits turn the sessions handed over before it, the listener among them.
pub(super) fn world_client(sim: &Sim, endpoint: &str, last: u8, id: u8) -> HandedSession {
    sim.open_handed(
        host(last),
        client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(id),
                ..asks
            })
            .dial(vec![endpoint.to_owned()]),
    )
}

/// A connection the test holds from the host `10.0.0.{last}` to the port `endpoint` names, which
/// never speaks.
pub(super) fn raw_dial(endpoint: &str, last: u8) -> SimStream {
    let at: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    SimTcpDial::on(host(last))
        .dial(at)
        .expect("the port accepts")
}

/// The InitSyn of a client whose zid is four bytes `zid`, behind the stream's two bytes of length:
/// the header, the protocol's version, the length of its zid and its role in one byte, and its zid.
pub(super) fn init_syn(zid: u8) -> [u8; 9] {
    [7, 0, 0x01, 0x09, 0x32, zid, zid, zid, zid]
}

/// How many bytes wait on `stream` now, taken off it.
pub(super) fn waiting(stream: &SimStream) -> usize {
    let mut buf = [0u8; 256];
    let mut read = 0;
    while let Ok(Some(n @ 1..)) = stream.read_now(&mut buf) {
        read += n;
    }
    read
}

/// Whether the other end has closed `stream`: a read past what waits finds the end of the stream.
/// A stream still open reads nothing, which is the answer of a peer that holds it.
pub(super) fn closed_by_peer(stream: &SimStream) -> bool {
    let mut buf = [0u8; 256];
    loop {
        match stream.read_now(&mut buf) {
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
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// `peer` puts `payload` on `key`, remote only.
pub(super) fn put<L: CoopLinks + 'static>(peer: &Session<L, SetClock>, key: &str, payload: &[u8]) {
    peer.publish_on_wire_all(
        key,
        &WireKey::literal(),
        payload,
        &PublishOptions::put().with_locality(Locality::Remote),
    )
    .expect("a put the link carries");
}

/// A listener with a face and a port to watch waits on both at once: the one wait a read asks names
/// the port and the client's link together, bounded by the idle wait, where looking at each in
/// turn a millisecond apart would ask waits of one input and a millisecond each. The CONTROL is the
/// lone link's wait in `tests::sim` (`a_reads_wait_is_recorded_with_its_bound_and_the_inputs_it_names`),
/// which names one. The listener is read on the test's thread, the client handed to the world, and
/// nothing falls due before the idle wait ends: both leases are long. Run with one handshake at once
/// and with as many as the build admits, as a port held through a handshake and let go of after it
/// owes one look (`Links::hold_ports`): the one read that may make it asks it once, and no read
/// after it does. Turned red by a look that owes itself again. Run under each seed of `SEEDS`.
#[test]
fn an_idle_listener_waits_on_its_port_and_its_links_together() {
    const IDLE_MS: u32 = 100;
    each_seed(|seed| {
        for pending in [1, wz_session_core::caps::MAX_ACCEPT_PENDING] {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_reader(&sim, |config| {
                config.idle_wait_ms = IDLE_MS;
                config.lease_ms = 60_000;
                config.accept_pending = pending;
            });
            let _client = arrived(&sim, &listener, 1, || {
                sim.open_handed(
                    host(3),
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
                )
            });
            let _settled = sim.take_asked_waits();
            let _ = SessionDrive::read(&*listener, false);
            let looked = sim.take_asked_waits();
            assert!(
                looked.iter().filter(|wait| wait.bound_us == 0).count() <= 1,
                "{pending} at once: the look owed is made once: {looked:?}"
            );
            for read in 0..3 {
                let _ = SessionDrive::read(&*listener, false);
                let waits = sim.take_asked_waits();
                assert!(
                    !waits.is_empty()
                        && waits
                            .iter()
                            .all(|wait| wait.inputs >= 2
                                && wait.bound_us == u64::from(IDLE_MS) * 1_000),
                    "{pending} at once: read {read} waits on its port and its link: {waits:?}"
                );
            }
        }
    });
}

/// A listener hears what each of two clients publishes, asks both of them with one get, and goes
/// on over the other when one is lost. The control is the listener before any client: it is open,
/// bound to the port it states, and has no face. Run in the world under each seed of `SEEDS`,
/// every session handed to it.
#[test]
#[cfg(feature = "push")]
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
            peer.declare_entity_on_wire(
                "demo/g/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    crate::tests::answering(peer.holder(), move |_query, out| {
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(key, text))
                            .expect("a reply on a key under the query's");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        }
        sim.turns_until("the listener to hear of both queryables", || {
            listener.peers_answering("demo/g/*") == 2
        });
        let replies = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
        let ended = Arc::new(Mutex::new(0usize));
        struct End(Arc<Mutex<usize>>);
        impl Drop for End {
            fn drop(&mut self) {
                *self.0.lock().unwrap() += 1;
            }
        }
        let end = End(ended.clone());
        let into = replies.clone();
        let issued = listener.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/g/*",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(remote_get().ask()),
            ),
            None,
            ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                let _held = &end;
                into.lock()
                    .unwrap()
                    .push((view.keyexpr.to_owned(), view.payload.to_vec()));
            }),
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

/// A connection that arrives when the session holds as many faces as it may is closed unread under
/// `link-refusal` `fin`, and the faces it holds go on. The control is the same flow with room for
/// one more, where the connection is kept once the world rests: it is the listener's bound and not
/// its handling of a raw connection that closes the first. Run under each seed of `SEEDS`.
#[test]
fn a_connection_past_max_faces_is_closed_unread() {
    use wz_session_core::policy::LinkRefusal;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (full, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| config.max_faces = 1,
            |config| refusing(config, LinkRefusal::Fin),
        );
        let full = sim.hand(full);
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

/// A face that goes while a history of the faces holds the hand-out keeps its place until its
/// departure is told, so a connection that arrives when that place alone fills the table is
/// refused and no face takes the place; once the history ends the departure is told, the place is
/// let go of and the next connection is taken. Turned red by a place given to a face while its
/// departure is untold (the connection kept), or one kept after its departure was told (the next
/// client never comes up). The CONTROL is that the departure was held untold.
#[cfg(feature = "connectivity")]
#[test]
fn a_place_owing_a_departure_refuses_a_face_until_it_is_told() {
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
    use wz_session_core::policy::LinkRefusal;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (full, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| config.max_faces = 1,
            |config| refusing(config, LinkRefusal::Fin),
        );
        let full = sim.hand(full);
        let told: Arc<Mutex<Vec<FaceEventKind>>> = Arc::default();
        let into = told.clone();
        let end: &IpEngine = &full;
        SessionApi::watch_faces(
            end,
            FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                into.lock().unwrap().push(kind);
            })),
        )
        .expect("an open session watches its faces");
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the one face to be up", || full.faces_up() == 1);
        let _ = full.begin_face_history();
        drop(first);
        sim.turns_until("the face to go", || full.faces_up() == 0);
        let over = raw_dial(&endpoint, 4);
        sim.turns_until(
            "the listener, its place owing a departure, to refuse",
            || closed_by_peer(&over),
        );
        assert_eq!(full.faces_up(), 0, "no face took the place");
        assert_eq!(
            *told.lock().unwrap(),
            [FaceEventKind::Up],
            "CONTROL: the history held the departure untold"
        );
        full.end_face_history();
        assert_eq!(
            *told.lock().unwrap(),
            [FaceEventKind::Up, FaceEventKind::Down],
            "the departure told as the history ended"
        );
        let _next = world_client(&sim, &endpoint, 5, 0xc3);
        sim.turns_until("the next client's face to be up", || full.faces_up() == 1);
    });
}

/// The session's policies, with `link-refusal` at `value`.
pub(super) fn refusing(
    config: &CoopConfig,
    value: wz_session_core::policy::LinkRefusal,
) -> wz_session_core::policy::SessionPolicy {
    let mut policy = crate::engine::resolve_policy(config);
    policy
        .select_link_refusal(value)
        .expect("policy-selection keeps every value in the test build's domain");
    policy
}

/// The cookie the InitAck at the head of `stream` carries, behind the stream's two bytes of length:
/// past its header, the protocol's version, the byte of its zid's length and its role, the zid,
/// and, where the header's S flag is set, the resolutions and the batch size. `None` for a stream
/// that holds no such InitAck, or a cookie whose length takes more than one byte.
pub(super) fn init_ack_cookie(stream: &[u8]) -> Option<&[u8]> {
    let unit = stream.get(2..)?;
    let header = *unit.first()?;
    let zid = usize::from(unit.get(2)? >> 4).saturating_add(1);
    let sizes = if header & 0x40 != 0 { 3 } else { 0 };
    let at = zid.saturating_add(3).saturating_add(sizes);
    let len = usize::from(*unit.get(at)?);
    if len >= 0x80 {
        return None;
    }
    let from = at.saturating_add(1);
    unit.get(from..from.saturating_add(len))
}

/// The OpenSyn that answers the InitAck `ack`, whose cookie it echoes: behind the stream's two bytes
/// of length, the header, a lease of 10 s in milliseconds, the initial sequence number and the
/// cookie.
fn open_syn(ack: &[u8]) -> Vec<u8> {
    let cookie = init_ack_cookie(ack).expect("the InitAck carries a cookie");
    let mut unit = vec![0x02, 0x90, 0x4e, 0x00];
    unit.push(u8::try_from(cookie.len()).expect("a cookie below 0x80 bytes"));
    unit.extend_from_slice(cookie);
    let length = u16::try_from(unit.len()).expect("a short OpenSyn");
    let mut framed = length.to_le_bytes().to_vec();
    framed.extend_from_slice(&unit);
    framed
}

/// The InitAck, whole, a listener answers the InitSyn of a client of zid `zid` ([`init_syn`]) with
/// on `stream`: the handshake the test holds there is then the test's to end
/// ([`answer_init_ack`]).
#[cfg(any(
    feature = "link-admission",
    all(
        wz_rows_late,
        wz_links_lent,
        feature = "memory-rows",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        unix
    )
))]
pub(super) fn init_acked(sim: &Sim, stream: &mut SimStream, zid: u8) -> Vec<u8> {
    assert!(
        matches!(stream.write(&init_syn(zid)), Ok(9)),
        "the InitSyn goes whole"
    );
    let mut ack = Vec::new();
    sim.turns_until("the listener's InitAck", || {
        let mut buf = [0u8; 256];
        while let Ok(Some(n @ 1..)) = stream.try_read(&mut buf) {
            ack.extend_from_slice(buf.get(..n).unwrap_or_default());
        }
        matches!(ack.as_slice(), [lo, hi, unit @ ..]
            if unit.len() >= usize::from(u16::from_le_bytes([*lo, *hi])))
    });
    ack
}

/// End the handshake of `stream` from its client's side: the OpenSyn that answers `ack`
/// ([`open_syn`]).
#[cfg(any(
    feature = "link-admission",
    all(
        wz_rows_late,
        wz_links_lent,
        feature = "memory-rows",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        unix
    )
))]
pub(super) fn answer_init_ack(stream: &mut SimStream, ack: &[u8]) {
    let framed = open_syn(ack);
    assert!(
        matches!(stream.write(&framed), Ok(n) if n == framed.len()),
        "the OpenSyn goes whole"
    );
}

/// Of two peers that dial an address that states one link, the first to end its handshake is the
/// address's link and the second is refused: no watcher of the faces is told of it and it counts among
/// none, though the session holds room for more. Once the first goes, the next peer is taken. Dialling
/// once the first is up, the second is refused at its InitSyn; with both handshakes under way at once,
/// where the build admits two, it has its InitAck before the place goes and is refused as it ends its
/// own, reading there what `link-refusal` says. The CONTROL is an address that states no count, where both come up. Turned red by a handshake
/// that counts as a link (the first refused), a link past the count that comes up before it is refused
/// (a second `Up` told), one refused at one of the two alone, or a count kept for a link that went.
/// Run under each seed of `SEEDS`.
#[cfg(all(feature = "link-capacity", feature = "connectivity"))]
#[test]
fn a_link_past_the_count_its_address_states_never_comes_up() {
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
    use wz_session_core::policy::LinkRefusal;
    each_seed(|seed| {
        for (at_once, most, value) in [
            (1, Some(1), LinkRefusal::Fin),
            (1, None, LinkRefusal::Fin),
            (2, Some(1), LinkRefusal::Fin),
            (2, Some(1), LinkRefusal::CloseWithReason),
            (2, None, LinkRefusal::Fin),
        ] {
            if at_once > wz_session_core::caps::MAX_ACCEPT_PENDING {
                continue;
            }
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |config| {
                    config.max_faces = 3;
                    config.accept_pending = at_once;
                    config.hold_at_most(most);
                },
                |config| refusing(config, value),
            );
            let listener = sim.hand(listener);
            let told = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
            let into = told.clone();
            let end: &IpEngine = &listener;
            SessionApi::watch_faces(
                end,
                FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                    into.lock().push(kind);
                })),
            )
            .expect("an open session watches its faces");
            let mut first = raw_dial(&endpoint, 3);
            let mut second = raw_dial(&endpoint, 4);
            let first_ack = init_acked(&sim, &mut first, 0xc1);
            let beside = (at_once == 2).then(|| init_acked(&sim, &mut second, 0xc2));
            answer_init_ack(&mut first, &first_ack);
            sim.turns_until("the first link to come up", || listener.faces_up() == 1);
            if most.is_some() && beside.is_none() {
                second.write(&init_syn(0xc2)).expect("the InitSyn goes");
            } else {
                let ack = beside.unwrap_or_else(|| init_acked(&sim, &mut second, 0xc2));
                answer_init_ack(&mut second, &ack);
            }
            if most.is_none() {
                sim.turns_until("CONTROL: the second to come up", || {
                    listener.faces_up() == 2
                });
                assert_eq!(*told.lock(), [FaceEventKind::Up; 2]);
                continue;
            }
            let mut read = Vec::new();
            sim.turns_with_time(10, "the link past the count to be refused", || {
                read_to_end(&second, &mut read)
            });
            let refusal: &[u8] = match value {
                LinkRefusal::CloseWithReason => &[2, 0, 0x03, 0x04],
                LinkRefusal::Fin => &[],
            };
            assert_eq!(read, refusal, "{value:?}, {at_once} at once: what it reads");
            sim.turns_to_rest();
            assert_eq!(listener.faces_up(), 1, "the first stands");
            assert_eq!(
                *told.lock(),
                [FaceEventKind::Up],
                "nothing is told of the second"
            );
            drop(first);
            sim.turns_until("the first link to go", || listener.faces_up() == 0);
            let _next = world_client(&sim, &endpoint, 5, 0xc3);
            sim.turns_until("the next peer to be taken", || listener.faces_up() == 1);
        }
    });
}

/// What an owner of the pool holds one face of a session with, turned by the test
/// (`PooledSession::own_pass`): its set, which finds each link it holds ready at every wait, as a
/// host's does one whose input or end nobody takes, until that link's socket closes.
#[cfg(wz_owners)]
struct OwnerOfOne {
    set: wz_runtime_coop::session_drive::AnySet,
    mine: crate::engine::owners::OwnedRun,
    /// How many closed sockets the set was asked to let go of.
    closed_asked: Arc<AtomicUsize>,
}

#[cfg(wz_owners)]
impl OwnerOfOne {
    const MEMBER: usize = 0;
    // No read task was started, so the session's run of them is its first.
    const RUN: usize = 0;
    /// The one listened row a link is taken into first.
    const AT: usize = 0;
    /// The waits an owner that asks without end is given.
    const ENOUGH: usize = 8;

    /// The owner of `session`'s first row, its first turn of it owed.
    fn of(sim: &Sim, session: &IpEngine) -> Self {
        use crate::engine::owners::{Owned, OwnedRun, PooledSession, RowOwner};
        use wz_host_sync::Mutex;
        use wz_runtime_coop::session_drive::{AnySet, ReadySet, WaitOn};

        /// The links held, each with its key.
        struct AlwaysReady<O> {
            held: Mutex<Vec<(WaitOn, usize)>>,
            open: O,
            closed_asked: Arc<AtomicUsize>,
        }
        impl<O: Fn(WaitOn) -> bool + Send + Sync> ReadySet for AlwaysReady<O> {
            fn hold(&self, on: WaitOn, key: usize, _room: bool) -> bool {
                let mut held = self.held.lock();
                held.retain(|(of, _)| *of != on);
                held.push((on, key));
                true
            }
            fn let_go(&self, on: WaitOn) {
                if !(self.open)(on) {
                    self.closed_asked.fetch_add(1, Ordering::SeqCst);
                }
                self.held.lock().retain(|(of, _)| *of != on);
            }
            fn wake(&self) {}
            fn wait(&self, keys: &mut [usize], _timeout_ms: u32) -> usize {
                let mut held = self.held.lock();
                held.retain(|(of, _)| (self.open)(*of));
                let found = keys.iter_mut().zip(held.iter());
                found.map(|(into, (_, key))| *into = *key).count()
            }
        }

        PooledSession::owners(session).give(Self::AT, RowOwner::new(Self::MEMBER, Self::RUN));
        let closed_asked = Arc::new(AtomicUsize::new(0));
        let set = AlwaysReady {
            held: Mutex::default(),
            open: sim.open_streams(),
            closed_asked: closed_asked.clone(),
        };
        Self {
            set: AnySet::try_new(set).expect("the heap has room"),
            closed_asked,
            mine: OwnedRun {
                faces: vec![Owned {
                    at: Self::AT,
                    on: None,
                    link: 0,
                    room: false,
                    owed: true,
                }],
                ..OwnedRun::default()
            },
        }
    }

    /// A turn of `session` with what the last wait found, `came`, and what the pool does of the
    /// faces it gave back (`OwnerPool::leave`): how long the next wait may be.
    fn turn(&mut self, session: &IpEngine, came: &[usize]) -> u32 {
        use crate::engine::owners::PooledSession;

        let (mine, set) = (&mut self.mine, &self.set);
        let pass = PooledSession::own_pass(session, Self::MEMBER, Self::RUN, 0, mine, came, set);
        mine.faces.retain_mut(|owned| {
            let gone = pass.gone.holds(owned.at);
            if gone {
                owned.let_go(PooledSession::held_link(session, owned.at, owned.link), set);
            }
            !gone
        });
        pass.wait_ms.expect("the run goes on")
    }

    /// Whether a wait on the set finds the face ready.
    fn found(&self) -> bool {
        self.set.wait(&mut [0; 2], 0) != 0
    }

    /// How many looks the owner makes at `session` until one leaves it a wait that nothing ends, at
    /// most `ENOUGH`: `owed` says one is due now.
    fn looks(&mut self, session: &IpEngine, mut owed: bool) -> usize {
        let mut looks = 0;
        while looks < Self::ENOUGH {
            let found = self.found();
            if !(owed || found) {
                break;
            }
            looks += 1;
            let came: &[usize] = if found { &[Self::AT] } else { &[] };
            owed = self.turn(session, came) == 0;
        }
        looks
    }
}

/// A session of the world listening for one peer, its reads concurrent, and the endpoint.
#[cfg(wz_owners)]
fn listener_owners_read(sim: &Sim) -> (EngineHold<IpEngine>, String) {
    use wz_session_core::policy::ConcurrentReads;

    world_listener_under(
        sim,
        SESSION_HOST,
        |config| config.max_faces = 3,
        |config| {
            let mut policy = crate::engine::resolve_policy(config);
            policy
                .select_concurrent_reads(ConcurrentReads::On)
                .expect("a build carrying concurrent-reads admits it on");
            policy
        },
    )
}

/// The link an owner's turn found ended is let go of by the owner's set in that turn, so the owner is
/// woken for the end once, though a send of another thread still keeps the link's socket open; and a
/// set is asked to let go of no socket closed already, whose number may be another's. CONTROL: the set
/// holds the link while it is up, and the turn gave the face back. Turned red by a turn that only
/// forgets the link its set holds (`Owned::is_of`): every wait beside the send ends at once; and by
/// one that asks with no look at what became of it (`direct::held_link`). Run under each seed of
/// `SEEDS`.
#[cfg(wz_owners)]
#[test]
fn an_owner_asks_once_for_a_link_that_ended() {
    each_seed(|seed| {
        // The place is taken between the read's step of the end and its look at it.
        let holds = cfg!(all(
            debug_assertions,
            feature = "std",
            wz_face_places,
            wz_place_waits
        ));
        for sent_on in [false, holds] {
            let sim = Sim::new(seed);
            let (listener, endpoint) = listener_owners_read(&sim);
            let listener = sim.hand(listener);
            let peer = world_client(&sim, &endpoint, 3, 0xc1);
            sim.turns_until("CONTROL: the face up", || listener.faces_up() == 1);
            sim.turns_to_rest();
            let mut owner = OwnerOfOne::of(&sim, &listener);
            for _ in 0..2 {
                owner.turn(&listener, &[]);
                assert!(owner.found(), "CONTROL: the set holds it (seed {seed:#x})");
            }
            drop(peer);
            #[cfg(all(debug_assertions, feature = "std", wz_face_places, wz_place_waits))]
            let looks = if sent_on {
                // The owner's thread is handed the session by reference.
                let (session, owner): (&IpEngine, _) = (&listener, &mut owner);
                std::thread::scope(|scope| {
                    let look = hold_the_ended_look(&session.takes);
                    let looks = scope.spawn(|| owner.looks(session, false));
                    look.ended();
                    let held = session.holding_the_send_place_of(OwnerOfOne::AT, || {
                        look.goes_on();
                        looks.join().expect("the owner waits for no send")
                    });
                    held.expect("CONTROL: the link's parts are in the place")
                })
            } else {
                owner.looks(&listener, false)
            };
            #[cfg(not(all(debug_assertions, feature = "std", wz_face_places, wz_place_waits)))]
            let looks = owner.looks(&listener, false);
            assert_eq!(looks, 1, "seed {seed:#x}, a send on it {sent_on}: looks");
            assert!(
                owner.mine.faces.is_empty(),
                "CONTROL: given back ({seed:#x})"
            );
            #[cfg(wz_place_waits)]
            assert_eq!(
                owner.closed_asked.load(Ordering::SeqCst),
                0,
                "seed {seed:#x}, a send on it {sent_on}: asked for a closed socket"
            );
        }
    });
}

/// An owner that finds a face's read slot held elsewhere looks at it once and waits, whether the
/// face's first turn is owed it or its set held the link, which is ready at every wait: the holder
/// runs meanwhile, on a host of one processor too. The turn after the holder let go of the slot
/// makes the turn owed and has the set hold the link. Turned red by a turn owed that leaves no wait
/// whoever holds the slot (`Session::owned_wait_ms`), and by a link the set holds on
/// (`Owned::left_to_the_holder`). Run under each seed of `SEEDS`.
#[cfg(wz_owners)]
#[test]
fn an_owner_looks_once_at_a_face_whose_slot_is_held() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener_owners_read(&sim);
        let listener = sim.hand(listener);
        let _peer = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("CONTROL: the face up", || listener.faces_up() == 1);
        sim.turns_to_rest();
        let mut owner = OwnerOfOne::of(&sim, &listener);
        for held_before in [false, true] {
            assert_eq!(owner.found(), held_before, "CONTROL (seed {seed:#x})");
            let looks = listener
                .beside_held_slot(OwnerOfOne::AT, || owner.looks(&listener, !held_before))
                .expect("the face's row");
            assert_eq!(looks, 1, "held before: {held_before}, seed {seed:#x}");
            assert_eq!(owner.mine.faces.len(), 1, "still its face ({seed:#x})");
            owner.turn(&listener, &[]);
            assert!(owner.found(), "held once the slot is free ({seed:#x})");
        }
    });
}

/// The open refuses a count of links past what the session holds, and one stated for an endpoint it
/// dials, before anything is bound or dialled. The CONTROL is a count of all it holds. Turned red by
/// a count judged against no bound, or one an open keeps for a link no port takes
/// (`outer_layer_of`).
#[cfg(feature = "link-capacity")]
#[test]
fn a_count_of_links_the_session_cannot_hold_is_refused_at_its_open() {
    use wz_session_core::link_settings::{
        LinkMember, LinkSettings, LinkSettingsRefused, LinkStatements,
    };
    let opened = |listens: bool, most: u16| {
        let sim = Sim::new(1);
        let at = format!("tcp/{SESSION_HOST}:0");
        let config = client_config().with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            max_faces: 2,
            ..config
        });
        let mut statements = LinkStatements::new();
        statements
            .state(&at, LinkSettings::default().with_max_links(Some(most)))
            .expect("a count is judged at the open");
        let config = if listens {
            config.listen(vec![at])
        } else {
            config.dial(vec![at])
        };
        let policy = crate::engine::resolve_policy(&config);
        sim.open_ip_keyed(
            SESSION_HOST,
            config.stating(statements),
            policy,
            crate::OpenKeyIds::none(),
        )
        .map(drop)
        .err()
    };
    assert_eq!(opened(true, 2), None, "CONTROL: all it holds");
    assert_eq!(
        opened(true, 3),
        Some(crate::OpenError::LinkSettings(
            LinkSettingsRefused::PastOuter {
                member: LinkMember::MaxLinks,
                stated: 3,
                outer: 2,
            }
        ))
    );
    assert_eq!(
        opened(false, 1),
        Some(crate::OpenError::LinkSettings(
            LinkSettingsRefused::NotOfItsKind(LinkMember::MaxLinks)
        ))
    );
}

/// Read what `stream` holds into `into`: whether the other end has closed it, the end of the
/// stream read past every byte before it. A stream still open reads nothing more.
pub(super) fn read_to_end(stream: &SimStream, into: &mut Vec<u8>) -> bool {
    let mut buf = [0u8; 256];
    loop {
        match stream.read_now(&mut buf) {
            Ok(Some(0)) | Err(_) => return true,
            Ok(Some(n)) => into.extend_from_slice(buf.get(..n).unwrap_or_default()),
            Ok(None) => return false,
        }
    }
}

/// What a peer whose connection a full listener has no room for reads is the session's
/// `link-refusal` policy: under upstream's `close-with-reason`, a Close of the link with the
/// reason MAX_LINKS (the stream's two bytes of length, the Close's header with the session flag
/// clear, the reason), then the stream's end; under `fin`, as zenoh-pico's accept task, the end
/// alone. Either way the face the listener holds stands. Turned red by a refusal that does not read
/// the policy (`Session::accept_links`), or a Close that does not reach the stream before its end
/// (`refuse_with_reason`). Run under each seed of `SEEDS`.
#[test]
fn a_full_listener_tells_a_refused_connection_why_where_the_policy_says() {
    use wz_session_core::policy::LinkRefusal;
    each_seed(|seed| {
        for (value, told) in [
            (LinkRefusal::CloseWithReason, &[2u8, 0, 0x03, 0x04][..]),
            (LinkRefusal::Fin, &[][..]),
        ] {
            let sim = Sim::new(seed);
            let (full, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |config| config.max_faces = 1,
                |config| refusing(config, value),
            );
            let full = sim.hand(full);
            let _held = world_client(&sim, &endpoint, 3, 0xc1);
            sim.turns_until("the one face to be up", || full.faces_up() == 1);
            let over = raw_dial(&endpoint, 4);
            let mut read = Vec::new();
            sim.turns_until("the listener, full, to close the connection", || {
                read_to_end(&over, &mut read)
            });
            assert_eq!(read, told, "{value:?}: what the refused peer reads");
            assert_eq!(full.faces_up(), 1, "{value:?}: the face it holds stands");
        }
    });
}

/// What a peer reads when the session refuses its link to a node it holds already is the session's
/// `link-refusal` policy too, the refusal zenoh makes of a link past the count it holds
/// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
/// `return Err((e.into(), l, asl, close::reason::MAX_LINKS));`): under `close-with-reason`, a Close
/// of the link with the reason MAX_LINKS (the stream's two bytes of length, the Close's header with
/// the session flag clear, the reason), then the stream's end; under `fin`, the end alone, as
/// zenoh-pico closes a link it refuses with nothing written
/// (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
/// `_Z_INFO("Refusing connection as max connections currently reached");`). The listener asks its
/// admission at the OpenSyn, once its InitAck went, so the refused peer reads the InitAck first.
/// Either way the face that holds the node stands. Turned red by an admission's refusal that does
/// not read the policy (`refuse_link` of the session core), or a refusal that leaves the
/// link standing until its handshake's deadline. Run under each seed of `SEEDS`.
#[cfg(feature = "link-admission")]
#[test]
fn a_link_to_a_node_the_session_holds_is_refused_as_the_link_refusal_policy_says() {
    use wz_session_core::policy::{LinkAdmission, LinkRefusal};
    each_seed(|seed| {
        for (value, told) in [
            (LinkRefusal::CloseWithReason, &[2u8, 0, 0x03, 0x04][..]),
            (LinkRefusal::Fin, &[][..]),
        ] {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |_| {},
                |config| {
                    let mut policy = refusing(config, value);
                    policy
                        .select_link_admission(LinkAdmission::On)
                        .expect("a build carrying link-admission admits it on");
                    policy
                },
            );
            let listener = sim.hand(listener);
            let _held = world_client(&sim, &endpoint, 3, 0xc1);
            sim.turns_until("the held node's face to be up", || listener.faces_up() == 1);
            let mut second = raw_dial(&endpoint, 4);
            // The zid of the client whose face is held.
            let ack = init_acked(&sim, &mut second, 0xc1);
            answer_init_ack(&mut second, &ack);
            let mut read = Vec::new();
            // With the clock standing: before its handshake's deadline.
            sim.turns_until("the listener to end the refused link at once", || {
                read_to_end(&second, &mut read)
            });
            assert_eq!(
                read, told,
                "{value:?}: what the refused peer reads past the InitAck {ack:?}"
            );
            assert_eq!(
                listener.faces_up(),
                1,
                "{value:?}: the face that holds the node stands"
            );
        }
    });
}

/// Under `close-with-reason` a connection is told why and over in the turn that refuses it,
/// whichever bound it is past: the faces the session holds, the links its address states, or the one
/// link of its node. Each refused peer keeps its own end open, and reads the Close, then the end of
/// the stream, and the listener holds no more of its places than before, all with the clock
/// standing: peers refused one behind another take none. Where the session has no face for it, the peer's
/// InitSyn comes only once its Close was written, on a host whose reset takes what its peer had not
/// read, and the Close is read all the same; and where a refused stream takes no byte the refusal is
/// as short. Past the count of the address the Close comes in place of the InitAck too: a client of
/// zenoh-pico takes one behind its OpenSyn for an open link, and dials again with no pause. The
/// CONTROL is the InitAck the second link to the node reads first. Turned red by a refused link left
/// to its peer to end (`refuse_link` of the session core), a stream let go of over what came
/// (`refuse_with_reason`), or a full address that answers an InitSyn (`link_arrives`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "connectivity",
    feature = "link-admission",
    feature = "link-capacity",
    feature = "push",
    feature = "std"
))]
#[test]
fn a_connection_refused_with_a_reason_is_told_and_over_in_the_turn_that_refuses_it() {
    use super::sim::write_beside;
    use wz_session_core::policy::{LinkAdmission, LinkRefusal};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Past {
        Session,
        Address,
        Node,
    }

    each_seed(|seed| {
        for past in [Past::Session, Past::Address, Past::Node] {
            for takes in [true, false] {
                let sim = Sim::new(seed);
                let (listener, endpoint) = world_listener_under(
                    &sim,
                    SESSION_HOST,
                    |config| match past {
                        Past::Session => config.max_faces = 1,
                        Past::Address => config.hold_at_most(Some(1)),
                        Past::Node => {}
                    },
                    |config| {
                        let mut policy = refusing(config, LinkRefusal::CloseWithReason);
                        if past == Past::Node {
                            policy
                                .select_link_admission(LinkAdmission::On)
                                .expect("a build carrying link-admission admits it on");
                        }
                        policy
                    },
                );
                let listener = sim.hand(listener);
                let _held = world_client(&sim, &endpoint, 3, 0xc1);
                sim.turns_until("the held node's face to be up", || listener.faces_up() == 1);
                sim.reset_takes_unread();
                let clock = sim.clock();
                let at: SocketAddr = endpoint
                    .trim_start_matches("tcp/")
                    .parse()
                    .expect("a tcp endpoint names an address");
                let mut refused = Vec::new();
                for last in 4..7 {
                    let of = format!("{past:?}, takes {takes}, peer {last}");
                    let mut over = raw_dial(&endpoint, last);
                    let from = sim
                        .dialled_from(host(last), at)
                        .expect("the peer's stream is bound");
                    let answer = (past == Past::Node).then(|| init_acked(&sim, &mut over, 0xc1));
                    if !takes {
                        sim.withhold_room(from);
                    }
                    match &answer {
                        Some(ack) => answer_init_ack(&mut over, ack),
                        None if past == Past::Address => {
                            over.write(&init_syn(0xc0 + last))
                                .expect("the InitSyn goes");
                        }
                        None => {
                            let (beside, mut speaks) = (clock.clone(), true);
                            sim.beside_stream_waits(move || beside.advance_us(1_000));
                            sim.beside_stream_writes(move || {
                                if core::mem::take(&mut speaks) {
                                    write_beside(from, &init_syn(0xc0 + last));
                                }
                            });
                        }
                    }
                    let since_us = clock.now_us();
                    let mut read = Vec::new();
                    sim.turns_until(&format!("{of}: the end of the refused stream"), || {
                        read_to_end(&over, &mut read)
                    });
                    let told: &[u8] = if takes { &[2, 0, 0x03, 0x04] } else { &[] };
                    assert_eq!(read, told, "{of}: what the refused peer reads");
                    sim.turns_until(
                        &format!("{of}: the refused link's place to be free"),
                        || listener.links_held() == 1,
                    );
                    assert_eq!(
                        clock.now_us(),
                        since_us,
                        "{of}: the refusal waits for nothing"
                    );
                    refused.push(over);
                }
                assert_eq!(listener.faces_up(), 1, "{past:?}: the face it holds stands");
            }
        }
    });
}

/// The next datagram the test's `socket` holds, the world turned until it holds one with its clock
/// standing.
#[cfg(all(
    feature = "connectivity",
    feature = "link-admission",
    feature = "link-capacity",
    feature = "push",
    feature = "std",
    feature = "udp-listen"
))]
fn next_datagram(sim: &Sim, socket: &mut super::sim::SimUdpSocket, what: &str) -> Vec<u8> {
    use wz_runtime_coop::udp_link::DatagramSocket;
    let mut read = Vec::new();
    sim.turns_until(what, || {
        let mut buf = [0u8; 256];
        if let Ok(Some(got)) = socket.try_recv(&mut buf) {
            read.extend_from_slice(buf.get(..got.len).unwrap_or_default());
        }
        !read.is_empty()
    });
    read
}

/// What a peer over datagrams reads when the session refuses its link is the session's `link-refusal`
/// policy too: under `close-with-reason` a Close of the link with the reason MAX_LINKS, written with
/// the clock standing, for a link past the faces the session holds, for one past the links its
/// address states and for a second link to a node it holds. Under `fin` a link past either count
/// reads nothing, though datagrams have no end to read: a Close is what zenoh-pico's client stops
/// at for good, where an answer that never came has it dial again
/// (`vendor/zenoh-pico/src/net/session.c` @ `_Z_ERROR("Reopen failed, will not retry");`). The
/// second link to a node held reads the Close there too: a node started again as itself waits for
/// no more than its old link's end. Either way the refused link holds no place, and the datagram it
/// was refused at, sent again as a network that carries one twice sends it, is judged anew and
/// holds none either. The CONTROL is the InitAck the second link to the node reads first.
/// Turned red by a `fin` refusal for a count that writes on a datagram link (`refuse_link` of the
/// session core, `close_unplaced`), one that is told neither for a node held nor under
/// `close-with-reason`, or one that leaves the refused link held. Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "connectivity",
    feature = "link-admission",
    feature = "link-capacity",
    feature = "push",
    feature = "std",
    feature = "udp-listen"
))]
#[test]
fn a_link_refused_over_datagrams_reads_what_the_link_refusal_policy_says() {
    use super::sim::SimUdpSocket;
    use wz_runtime_coop::udp_link::DatagramSocket;
    use wz_session_core::policy::{LinkAdmission, LinkRefusal};

    const REFUSED: [u8; 2] = [0x03, 0x04];
    /// Turns that take a link off the port and read what it said, more than that needs: a world at
    /// rest may hold a link it has yet to read. The Close of `close-with-reason` shows them enough.
    const ANSWERED: usize = 16;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Past {
        Session,
        Address,
        Node,
    }
    let cases = [LinkRefusal::CloseWithReason, LinkRefusal::Fin]
        .into_iter()
        .flat_map(|value| [Past::Session, Past::Address, Past::Node].map(|past| (value, past)));
    each_seed(|seed| {
        for (value, past) in cases.clone() {
            let of = format!("{value:?}, past {past:?}");
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |config| {
                    config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
                    match past {
                        Past::Session => config.max_faces = 1,
                        Past::Address => config.hold_at_most(Some(1)),
                        Past::Node => {}
                    }
                },
                |config| {
                    let mut policy = refusing(config, value);
                    if past == Past::Node {
                        policy
                            .select_link_admission(LinkAdmission::On)
                            .expect("a build carrying link-admission admits it on");
                    }
                    policy
                },
            );
            let listener = sim.hand(listener);
            let _held = world_client(
                &sim,
                &endpoint,
                3,
                if past == Past::Node { 0xc1 } else { 0xc2 },
            );
            sim.turns_until("the held node's face to be up", || listener.faces_up() == 1);
            let at = udp_port(&endpoint);
            let mut second =
                SimUdpSocket::bind(SocketAddr::new(host(4), 0)).expect("a socket of the test's");
            let mut said = INIT_SYN_DATAGRAM.to_vec();
            second.send_to(at, &said).expect("the InitSyn goes");
            if past == Past::Node {
                let ack = next_datagram(&sim, &mut second, "CONTROL: the listener's InitAck");
                said = open_syn_datagram(&ack);
                second.send_to(at, &said).expect("the OpenSyn goes");
            }
            for sent in 0..3 {
                if sent > 0 {
                    second.send_to(at, &said).expect("the datagram goes again");
                }
                for _ in 0..ANSWERED {
                    sim.turn();
                }
                let mut read = Vec::new();
                let mut buf = [0u8; 16];
                while let Ok(Some(got)) = second.try_recv(&mut buf) {
                    read.push(buf.get(..got.len).unwrap_or_default().to_vec());
                }
                let says = value == LinkRefusal::CloseWithReason || past == Past::Node;
                // An OpenSyn sent again comes from an address the port holds no link of.
                let told: &[[u8; 2]] = if says && (past != Past::Node || sent == 0) {
                    &[REFUSED]
                } else {
                    &[]
                };
                assert_eq!(
                    read, told,
                    "{of}, sent again {sent} times: what the peer reads"
                );
                assert_eq!(listener.faces_up(), 1, "{of}: the face it holds stands");
                assert_eq!(listener.links_held(), 1, "{of}: the refused link is gone");
            }
        }
    });
}

/// The InitSyn of a client whose zid is four bytes `c1`, as a datagram carries it.
#[cfg(all(feature = "link-admission", feature = "udp-listen"))]
const INIT_SYN_DATAGRAM: [u8; 7] = [0x01, 0x09, 0x32, 0xc1, 0xc1, 0xc1, 0xc1];

/// The address a `udp/` endpoint names.
#[cfg(all(feature = "link-admission", feature = "udp-listen"))]
fn udp_port(endpoint: &str) -> SocketAddr {
    endpoint
        .trim_start_matches("udp/")
        .parse()
        .expect("a udp endpoint names an address")
}

/// The OpenSyn that answers the InitAck `ack`, each as a datagram carries it.
#[cfg(all(feature = "link-admission", feature = "udp-listen"))]
fn open_syn_datagram(ack: &[u8]) -> Vec<u8> {
    // Behind the two bytes a stream gives its length, as both are read and written there.
    open_syn(&[&[0, 0], ack].concat()).split_off(2)
}

/// A client of zenoh-pico over datagrams that a full listener refuses comes back once there is room.
/// It gives each dial 10 s, dials again 1 s after one nothing answered, from a socket of its own, and
/// stops for good at an answer that is no InitAck, whatever it says
/// (`vendor/zenoh-pico/src/net/session.c` @ `_Z_DEBUG("Reopen failed, next try in 1s");` and the
/// lines behind it). The listener holds one client and is `fin`, the default: the first dial reads
/// nothing, that client goes during it, and the second is taken. The CONTROL is
/// `close-with-reason`, where the first dial reads a Close and none follows. Turned red by a `fin`
/// refusal that writes on a datagram link (`close_unplaced`), or one that keeps the refused link's
/// place. Run under each seed of `SEEDS`.
#[cfg(all(feature = "link-admission", feature = "std", feature = "udp-listen"))]
#[test]
fn a_pico_client_refused_over_datagrams_is_taken_once_there_is_room() {
    use super::sim::SimUdpSocket;
    use wz_runtime_coop::udp_link::DatagramSocket;
    use wz_session_core::policy::LinkRefusal;

    const DIAL_US: u64 = 10_000_000;
    const REST_US: u64 = 1_000_000;
    const DIALS: usize = 3;
    // More than a listener takes to answer a dial with the clock standing.
    const TURNS: usize = 64;
    each_seed(|seed| {
        for (value, taken_at) in [
            (LinkRefusal::Fin, Some(1)),
            (LinkRefusal::CloseWithReason, None),
        ] {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |config| {
                    config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
                    config.max_faces = 1;
                },
                |config| refusing(config, value),
            );
            let listener = sim.hand(listener);
            let mut held = Some(world_client(&sim, &endpoint, 3, 0xc2));
            sim.turns_until("the one face to be up", || listener.faces_up() == 1);
            let (at, clock) = (udp_port(&endpoint), sim.clock());
            let mut taken = None;
            for dial in 0..DIALS {
                let mut socket = SimUdpSocket::bind(SocketAddr::new(host(4), 0))
                    .expect("a socket of the client");
                socket
                    .send_to(at, &INIT_SYN_DATAGRAM)
                    .expect("the InitSyn goes");
                let mut answer = None;
                for _ in 0..TURNS {
                    sim.turn();
                    let mut buf = [0u8; 256];
                    if let Ok(Some(got)) = socket.try_recv(&mut buf) {
                        answer = buf.get(..got.len).map(<[u8]>::to_vec);
                        break;
                    }
                }
                match answer {
                    // The A flag beside the message's id: an InitAck.
                    Some(ack) if ack.first().is_some_and(|head| head & 0x3f == 0x21) => {
                        let syn = open_syn_datagram(&ack);
                        socket.send_to(at, &syn).expect("the OpenSyn goes");
                        sim.turns_until("the client's face to be up", || listener.faces_up() == 1);
                        taken = Some(dial);
                        break;
                    }
                    Some(_) => break,
                    None => {
                        // The one client goes while this dial waits for its answer.
                        drop(held.take());
                        clock.advance_us(DIAL_US);
                        sim.turns_to_rest();
                        clock.advance_us(REST_US);
                    }
                }
            }
            assert_eq!(taken, taken_at, "{value:?}: the dial that was taken");
            assert_eq!(held.is_none(), taken.is_some(), "{value:?}: room was made");
        }
    });
}

/// A node a listener refuses dials again until it is taken, whatever it read of the refusal. Over
/// datagrams nothing tells the listener that a node went without a Close, as a killed process does,
/// so until that link's lease ends it the listener refuses the same node opened again, whose link it
/// holds, and any other where it holds no more (`full`). Told why, the refused node dials
/// again; told nothing, as one past the count is under `fin`, it gives each dial a turn of its
/// handshake's time and dials again as that ends (`FIRST_ASK_US` of the link's life). Under either
/// its open is done past that lease and long before the time it was given. Over a stream, the
/// CONTROL, the host ends the dead node's socket, the listener reads that end and lets go of the old
/// link with it, and the open is done before the lease could end it. The node dials as a client and
/// as a peer alike. Turned red by a refused link that keeps the listener's place, or a dial that
/// takes a refusal, or the silence of one, for the last word. Run under each seed of `SEEDS`.
#[cfg(all(feature = "link-admission", feature = "udp-listen"))]
#[test]
fn a_node_refused_beside_its_old_link_dials_again_and_waits_out_no_handshake() {
    use crate::{OpenPersistence, OpenRetry};
    use wz_session_core::policy::{LinkAdmission, LinkRefusal};

    const LEASE_MS: u64 = 2_000;
    const HANDSHAKE_MS: u64 = 20_000;
    let runs = [
        ("udp", LinkRefusal::CloseWithReason, LEASE_MS..HANDSHAKE_MS),
        ("udp", LinkRefusal::Fin, LEASE_MS..HANDSHAKE_MS),
        ("tcp", LinkRefusal::Fin, 0..LEASE_MS),
    ];
    each_seed(|seed| {
        for (scheme, value, due) in runs.clone() {
            for (whatami, full) in [
                (WhatAmI::Client, false),
                (WhatAmI::Client, true),
                (WhatAmI::Peer, false),
                (WhatAmI::Peer, true),
            ] {
                let of = format!("{scheme} under {value:?} as {whatami:?}, full {full}");
                let sim = Sim::new(seed);
                let (listener, endpoint) = world_listener_under(
                    &sim,
                    SESSION_HOST,
                    |config| {
                        config.set_listen(vec![format!("{scheme}/{SESSION_HOST}:0")]);
                        if full {
                            config.max_faces = 1;
                        }
                    },
                    |config| {
                        let mut policy = refusing(config, value);
                        policy
                            .select_link_admission(LinkAdmission::On)
                            .expect("a build carrying link-admission admits it on");
                        policy
                    },
                );
                let listener = sim.hand(listener);
                let node = |zid| {
                    client_config()
                        .with(|config| CoopConfig {
                            whatami,
                            lease_ms: LEASE_MS,
                            open_timeout_ms: HANDSHAKE_MS,
                            persistence: OpenPersistence {
                                connect: OpenRetry::Endless,
                                ..config.persistence
                            },
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(zid),
                            ..asks
                        })
                        .dial(vec![endpoint.clone()])
                };
                // Nothing is written at its end: the network alone says what it says of a process
                // that went.
                let held = sim.open_handed(host(3), node(0xc1).telling(false));
                sim.turns_until("the held node's face to be up", || listener.faces_up() == 1);
                drop(held);
                sim.spend_idle_waits();
                let from_us = sim.clock().now_us();
                let again = sim.open_handed(host(4), node(if full { 0xc2 } else { 0xc1 }));
                let took_ms = sim.clock().now_us().saturating_sub(from_us) / 1_000;
                assert_eq!(again.faces_up(), 1, "{of}: the open is done");
                assert!(
                    due.contains(&took_ms),
                    "{of}: the open took {took_ms} ms, due in {due:?}"
                );
            }
        }
    });
}

/// A package that answers as the value `retire-held` did: a link taken off a port takes the place of
/// the held link to its node that was taken off a port too and is established.
#[cfg(feature = "link-takeover")]
struct RetiresHeld;

#[cfg(feature = "link-takeover")]
impl wz_session_core::package_face::Package for RetiresHeld {
    const FACE_MAJOR: u16 = wz_session_core::package_face::MAJOR;
    const FACE_REVISION: u32 = wz_session_core::package_face::REVISION;
    const TAKES_OVER: Option<TakesOver> = Some(retire_held);
}

/// `opening` under [`RetiresHeld`] where the build carries link-takeover, as though the session's
/// `link-takeover` were `package`: a build without the capability asks no package.
fn under_package<R>(opening: impl FnOnce() -> R) -> R {
    #[cfg(feature = "link-takeover")]
    {
        super::under_takeover_package::<RetiresHeld, _>(opening)
    }
    #[cfg(not(feature = "link-takeover"))]
    {
        opening()
    }
}

/// [`RetiresHeld`]'s answer.
#[cfg(feature = "link-takeover")]
fn retire_held(held: HeldLink) -> bool {
    !held.dialled() && held.established()
}

/// What a liveliness subscriber of `session` on `keyexpr` hears: each sample as its kind and key.
#[cfg(all(
    feature = "liveliness",
    any(feature = "link-takeover", feature = "push")
))]
type TokensHeard = Arc<
    Mutex<
        Vec<(
            wz_session_core::declare::liveliness_sample::LivelinessSampleKind,
            String,
        )>,
    >,
>;

/// A liveliness subscriber of `session` on `keyexpr` that asks for no history, and what it hears.
#[cfg(all(
    feature = "liveliness",
    any(feature = "link-takeover", feature = "push")
))]
fn tokens_heard(session: &IpEngine, keyexpr: &str) -> TokensHeard {
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    let heard = TokensHeard::default();
    let into = heard.clone();
    let sink = wz_capi_port::LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        into.lock()
            .unwrap()
            .push((sample.kind, sample.keyexpr.to_owned()));
    });
    session
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink),
        )
        .expect("the session declares the liveliness subscriber");
    heard
}

/// `session` declares a token on `keyexpr`.
#[cfg(all(
    feature = "liveliness",
    any(feature = "link-takeover", feature = "push")
))]
fn declare_token(session: &IpEngine, keyexpr: &str) {
    session
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::token(()),
        )
        .expect("the session declares the token");
}

/// A node whose end of its session went with no word that reached the listener, the listener's
/// end of the link left open and silent, and that opens a new session from the same zid takes the
/// held session's place at once where the listener's package answers so (`RetiresHeld`): the held
/// link goes, its peer told nothing more, the token the held session declared goes with its face,
/// and the new session's own token and the listener's put are carried over the new link, all with
/// the clock standing still, long before the held link's lease could end it; with the link
/// admission on as well. Under `keep-held`, the CONTROL, the listener keeps both links as zenoh-pico's peer
/// keeps each link it takes (`vendor/zenoh-pico/src/transport/peer.c` @
/// `z_result_t _z_transport_peer_unicast_add(`): two faces and the held token, at rest. The node
/// dials as a client and as a peer alike. Turned red by a listener that judges a link taken off
/// its port by no other it took from the same node (`LinkSupervisor::read_node`), a retired link
/// whose face and declarations stay (`LinkSupervisor::take_over`), or an admission that refuses
/// such a link (`LinkBook::reserve`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "liveliness", feature = "link-takeover"))]
#[test]
fn a_node_that_opens_again_takes_its_silent_sessions_place_under_link_takeover() {
    use wz_session_core::declare::liveliness_sample::LivelinessSampleKind::{Delete, Put};
    use wz_session_core::policy::LinkAdmission;
    let token = |kind| (kind, "demo/takeover/node".to_owned());
    // Whether the listener opens under the package, and whether it admits its links.
    let cases = [(false, false), (true, false), (true, true)];
    let runs = cases
        .iter()
        .filter(|(_, admits)| !admits || cfg!(feature = "link-admission"))
        .flat_map(|&case| [(case, WhatAmI::Client), (case, WhatAmI::Peer)]);
    each_seed(|seed| {
        for ((package, admits), whatami) in runs.clone() {
            let sim = Sim::new(seed);
            let opening = || {
                world_listener_under(
                    &sim,
                    SESSION_HOST,
                    |_| {},
                    |config| {
                        let mut policy = crate::engine::resolve_policy(config);
                        policy
                            .select_link_admission(LinkAdmission::from(admits))
                            .expect("on is asked only of a build that carries link-admission");
                        policy
                    },
                )
            };
            let (listener, endpoint) = if package {
                under_package(opening)
            } else {
                opening()
            };
            let listener = sim.hand(listener);
            let tokens = tokens_heard(&listener, "demo/takeover/**");
            let node = || {
                client_config()
                    .with(|config| CoopConfig { whatami, ..config })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xc1),
                        ..asks
                    })
                    .dial(vec![endpoint.clone()])
            };
            let held = sim.open_ip_on(host(3), node());
            let held_turned = sim.beside(&held);
            declare_token(&held, "demo/takeover/node");
            sim.turns_until("the held session's token", || {
                *tokens.lock().unwrap() == [token(Put)]
            });
            // The node's end of the held session goes with no word that reaches the listener:
            // the link stays open, and nothing of that session is stepped from here on.
            drop(held_turned);
            let again = sim.open_handed(host(4), node());
            let heard = hearing(&again, "demo/takeover/data");
            if !package {
                sim.turns_until(
                    "CONTROL: the new session's face beside the held one",
                    || listener.faces_up() == 2,
                );
                sim.turns_to_rest();
                assert_eq!(
                    (listener.faces_up(), tokens.lock().unwrap().clone()),
                    (2, vec![token(Put)]),
                    "CONTROL, a {whatami:?} again: the held link and its token stand until its lease"
                );
                continue;
            }
            sim.turns_until("the held session to go as the new one comes up", || {
                again.faces_up() == 1 && tokens.lock().unwrap().len() == 2
            });
            declare_token(&again, "demo/takeover/node");
            sim.turns_until("the new session's token", || {
                tokens.lock().unwrap().len() == 3
            });
            put(&listener, "demo/takeover/data", b"after");
            sim.turns_until("the listener's put over the new link", || {
                !heard.lock().unwrap().is_empty()
            });
            sim.turns_to_rest();
            assert_eq!(
                (
                    listener.faces_up(),
                    tokens.lock().unwrap().clone(),
                    heard.lock().unwrap().clone()
                ),
                (
                    1,
                    vec![token(Put), token(Delete), token(Put)],
                    vec![b"after".to_vec()]
                ),
                "a {whatami:?} again, admission {admits}: the held link ended, the new one carries"
            );
        }
    });
}

/// A key is alive while one link says a token on it: the end of a link tells a liveliness subscriber
/// nothing of a key another link says, whichever of the two came up first, whether one node or two
/// are at their far ends, and however each named the key; the key is told gone once, as the last
/// link that said it ends, in one turn with the others or after them. A token one session of a node
/// says over both links is told alive once, and two nodes' tokens each. So are those of a node and of
/// that node opened again under its zid, whose session numbers its entities apart from the one before
/// (`wz_session_core::wire_id::RequestNames::entities_from`). Where the other link says nothing,
/// or says another key, the end of the one link that said it tells it gone. The CONTROLs are the faces the listener holds and what was heard before the first end. Turned red by a
/// retraction that asks no other face (`still_said`), one that asks whether the far end is
/// the same node, one that asks whether another link stands and not for its key, one that compares
/// what the wire named and not the key's text, and one that passes over a lost face whose
/// retractions are owed. Run under each seed of `SEEDS`, the clock standing still: no link ends by
/// a lease.
#[cfg(all(feature = "liveliness", feature = "push"))]
#[test]
fn a_key_is_told_gone_as_the_last_link_that_says_a_token_on_it_ends() {
    use wz_session_core::declare::liveliness_sample::LivelinessSampleKind::{self, Delete, Put};
    const KEY: &str = "demo/links/node";
    const OTHER: &str = "demo/links/other";
    const NODE: u8 = 0xc1;
    const AGAIN: u8 = 0xc2;
    /// What the second node says.
    #[derive(Clone, Copy)]
    enum Says {
        Nothing,
        /// A token on the key, its text written whole.
        Whole(&'static str),
        /// A token on `KEY`, named by a prefix the node declared and the rest.
        ByPrefix,
    }
    /// What a run does: the zid of the second node, whether its two sessions number their entities
    /// alike, as the two links of one session do, what the second says, whether the first link ends
    /// before the second comes up, and the links ended after, by the turns they end in.
    struct Run {
        what: &'static str,
        second: u8,
        one_life: bool,
        says: Says,
        first_ended: bool,
        ends: &'static [&'static [u8]],
        told: &'static [(LivelinessSampleKind, &'static str)],
    }
    let runs = [
        Run {
            what: "the old link ends after the node's new one said the token",
            second: NODE,
            one_life: true,
            says: Says::Whole(KEY),
            first_ended: false,
            ends: &[&[3]],
            told: &[(Put, KEY)],
        },
        Run {
            what: "the new link ends and the old one stays",
            second: NODE,
            one_life: true,
            says: Says::Whole(KEY),
            first_ended: false,
            ends: &[&[4]],
            told: &[(Put, KEY)],
        },
        Run {
            what: "the old link ends before the new one comes up",
            second: NODE,
            one_life: false,
            says: Says::Whole(KEY),
            first_ended: true,
            ends: &[],
            told: &[(Put, KEY), (Delete, KEY), (Put, KEY)],
        },
        Run {
            what: "both links end, one after the other",
            second: NODE,
            one_life: true,
            says: Says::Whole(KEY),
            first_ended: false,
            ends: &[&[3], &[4]],
            told: &[(Put, KEY), (Delete, KEY)],
        },
        Run {
            what: "both links end in one turn",
            second: NODE,
            one_life: true,
            says: Says::Whole(KEY),
            first_ended: false,
            ends: &[&[3, 4]],
            told: &[(Put, KEY), (Delete, KEY)],
        },
        Run {
            what: "the node opened again says no token",
            second: NODE,
            one_life: false,
            says: Says::Nothing,
            first_ended: false,
            ends: &[&[3]],
            told: &[(Put, KEY), (Delete, KEY)],
        },
        #[cfg(any(feature = "group", feature = "advanced"))]
        Run {
            what: "the node opened again says the key before its old link ends",
            second: NODE,
            one_life: false,
            says: Says::Whole(KEY),
            first_ended: false,
            ends: &[&[3]],
            told: &[(Put, KEY), (Put, KEY)],
        },
        #[cfg(any(feature = "group", feature = "advanced"))]
        Run {
            what: "the node opened again says the key and both its links end",
            second: NODE,
            one_life: false,
            says: Says::Whole(KEY),
            first_ended: false,
            ends: &[&[3], &[4]],
            told: &[(Put, KEY), (Put, KEY), (Delete, KEY)],
        },
        Run {
            what: "the program started again, another node, says the key",
            second: AGAIN,
            one_life: false,
            says: Says::Whole(KEY),
            first_ended: false,
            ends: &[&[3]],
            told: &[(Put, KEY), (Put, KEY)],
        },
        Run {
            what: "two nodes say the key and both go",
            second: AGAIN,
            one_life: false,
            says: Says::Whole(KEY),
            first_ended: false,
            ends: &[&[4], &[3]],
            told: &[(Put, KEY), (Put, KEY), (Delete, KEY)],
        },
        Run {
            what: "the other node names the key by a prefix it declared",
            second: AGAIN,
            one_life: false,
            says: Says::ByPrefix,
            first_ended: false,
            ends: &[&[3], &[4]],
            told: &[(Put, KEY), (Put, KEY), (Delete, KEY)],
        },
        Run {
            what: "the other node says another key",
            second: AGAIN,
            one_life: false,
            says: Says::Whole(OTHER),
            first_ended: false,
            ends: &[&[3]],
            told: &[(Put, KEY), (Put, OTHER), (Delete, KEY)],
        },
    ];
    each_seed(|seed| {
        for run in &runs {
            let what = run.what;
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listening(&sim, |_| {});
            let to: SocketAddr = endpoint
                .trim_start_matches("tcp/")
                .parse()
                .expect("a stream endpoint");
            let tokens = tokens_heard(&listener, "demo/links/**");
            let owned = |told: &[(LivelinessSampleKind, &str)]| -> Vec<_> {
                told.iter()
                    .map(|&(kind, key)| (kind, key.to_owned()))
                    .collect()
            };
            let told = || tokens.lock().unwrap().clone();
            // Neither node dials again: each is let go of by the world before its link ends.
            let open = |last: u8, id: u8, says: Says, faces: usize| {
                let node = sim.open_ip_on(
                    host(last),
                    client_config()
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(id),
                            ..asks
                        })
                        .dial(vec![endpoint.clone()]),
                );
                if run.one_life {
                    node.entity_ids_from(Some(1));
                }
                let turned = sim.beside(&node);
                match says {
                    Says::Nothing => {}
                    Says::Whole(key) => declare_token(&node, key),
                    Says::ByPrefix => {
                        let held = node.acquire_keyexpr("demo/links").expect("a row is free");
                        let prefix = crate::tests::held_mapping(&held);
                        node.declare_entity_on_wire(
                            KEY,
                            WireKey::aliased(prefix, Some("/node".to_owned())),
                            Some(wz_session_core::declare_form::RetractionKey::declared(
                                prefix, "/node",
                            )),
                            wz_capi_port::ListenerAsk::token(()),
                        )
                        .expect("the session declares the token");
                        held.release(&*node);
                    }
                }
                sim.turns_until("the node's face", || listener.faces_up() == faces);
                sim.turns_to_rest();
                drop(turned);
                node
            };
            let end = |links: &[u8], faces: usize| {
                for &last in links {
                    let at = sim
                        .dialled_from(host(last), to)
                        .expect("the node dialled the listener");
                    sim.end_stream_at(at);
                }
                sim.turns_until("the ended links' faces to go", || {
                    listener.faces_up() == faces
                });
                sim.turns_to_rest();
            };
            let _first = open(3, NODE, Says::Whole(KEY), 1);
            assert_eq!(told(), owned(&[(Put, KEY)]), "CONTROL: {what}: the first");
            let mut up = 1;
            if run.first_ended {
                up = 0;
                end(&[3], up);
                assert_eq!(
                    told(),
                    owned(&[(Put, KEY), (Delete, KEY)]),
                    "CONTROL: {what}: no link says it"
                );
            }
            up += 1;
            let _second = open(4, run.second, run.says, up);
            assert_eq!(listener.faces_up(), up, "CONTROL: {what}: a face a link");
            for links in run.ends {
                up -= links.len();
                end(links, up);
            }
            assert_eq!(told(), owned(run.told), "{what}");
        }
    });
}

/// Of two nodes that say a token on one key, the one that falls silent is let go of at its lease
/// with nothing told of the key, and the key is told gone once, as the other falls silent in its
/// turn. The CONTROLs are the two faces before and that the first loss waited for the lease. Turned
/// red as the test above is, for a link ended by its lease. Run under each seed of `SEEDS`, the
/// clock moved 10 ms a turn.
#[cfg(all(feature = "liveliness", feature = "push"))]
#[test]
fn a_silent_node_takes_no_key_another_says_with_its_lease() {
    use wz_session_core::declare::liveliness_sample::LivelinessSampleKind::{Delete, Put};
    const KEY: &str = "demo/links/node";
    const LEASE_MS: u64 = 600;
    const TURN_MS: u64 = 10;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |_| {});
        let tokens = tokens_heard(&listener, KEY);
        let told = || -> Vec<_> {
            tokens
                .lock()
                .unwrap()
                .iter()
                .map(|(kind, _)| *kind)
                .collect()
        };
        let open = |last: u8, id: u8| {
            sim.open_ip_on(
                host(last),
                client_config()
                    .with(|config| CoopConfig {
                        lease_ms: LEASE_MS,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(id),
                        ..asks
                    })
                    .dial(vec![endpoint.clone()]),
            )
        };
        let silent = open(3, 0xc1);
        let silent_turned = sim.beside(&silent);
        declare_token(&silent, KEY);
        let staying = open(4, 0xc2);
        let staying_turned = sim.beside(&staying);
        declare_token(&staying, KEY);
        sim.turns_until("CONTROL: both nodes' tokens", || told() == [Put, Put]);
        assert_eq!(listener.faces_up(), 2, "CONTROL: a face a node");
        drop(silent_turned);
        let mut looks = 0u64;
        sim.turns_with_time(TURN_MS, "the silent node's lease to end its face", || {
            looks += 1;
            listener.faces_up() == 1
        });
        assert!(
            looks * TURN_MS >= LEASE_MS / 2,
            "CONTROL: ended by the lease, not at once: {looks} looks"
        );
        sim.turns_to_rest();
        assert_eq!(told(), [Put, Put], "the other node says the key");
        drop(staying_turned);
        sim.turns_with_time(TURN_MS, "the other's lease to end its face", || {
            listener.faces_up() == 0
        });
        sim.turns_to_rest();
        assert_eq!(told(), [Put, Put, Delete], "no link says the key");
    });
}

/// What a peer whose establishment a listener refuses reads is the session's
/// `establishment-failure` policy, here for an OpenSyn sent where an InitSyn is awaited: under
/// upstream's `close-with-reason`, a Close of the link with the reason INVALID (the stream's two
/// bytes of length, the Close's header with the session flag clear, the reason), then the stream's
/// end; under `fin`, as zenoh-pico's accept task, the end alone, with no time waited before it.
/// Either way the listener goes on to take the next peer. Turned red by a Close written whatever
/// the policy says (`send_close_frame_with_reason` of the session core), or a silent end held for
/// the time a Close is given (`HandshakeDeadlineTracker::poll_link`). Run under each seed of `SEEDS`.
#[test]
fn a_listener_tells_a_peer_whose_establishment_fails_why_where_the_policy_says() {
    use wz_session_core::policy::EstablishmentFailure;
    /// An OpenSyn of a cookie one byte long, behind the two bytes a stream gives its length.
    const OPEN_SYN: [u8; 7] = [5, 0, 0x02, 0x0a, 0x00, 0x01, 0x5a];
    each_seed(|seed| {
        for (value, told) in [
            (
                EstablishmentFailure::CloseWithReason,
                &[2u8, 0, 0x03, 0x02][..],
            ),
            (EstablishmentFailure::Fin, &[][..]),
        ] {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |_| {},
                |config| {
                    let mut policy = crate::engine::resolve_policy(config);
                    policy
                        .select_establishment_failure(value)
                        .expect("policy-selection keeps every value in the test build's domain");
                    policy
                },
            );
            let listener = sim.hand(listener);
            let stray = raw_dial(&endpoint, 3);
            let wrote = stray.write(&OPEN_SYN).expect("the stream stands");
            assert_eq!(wrote, OPEN_SYN.len(), "{value:?}: written whole");
            let mut read = Vec::new();
            let mut ended = || read_to_end(&stray, &mut read);
            if value == EstablishmentFailure::Fin {
                // With the clock standing still: no word was sent that the peer is given time for.
                sim.turns_until("the listener to close the connection", &mut ended);
            } else {
                sim.turns_with_time(10, "the listener to close the connection", &mut ended);
            }
            assert_eq!(read, told, "{value:?}: what the refused peer reads");
            let _next = world_client(&sim, &endpoint, 4, 0xc1);
            sim.turns_until("the next peer's face to be up", || listener.faces_up() == 1);
        }
    });
}

/// A listener whose dialler's stream takes each fault (`StreamFault`) carries both ways again
/// once the dialler has dialled again, and lets go of the old stream at both ends: the dialler
/// dials once more and no more, and at rest each end holds the new stream alone. The faults are
/// the stream's end at both ends; its end at the dialler alone, read as an end or failing as a
/// reset, the listener told nothing until its lease of the dialler ends the old link; and the
/// dialler's sends lost with nothing told to either end, until that lease ends it. The dialler is
/// a client and a peer, and the listener opens as its build's `keep-held` and, in a build that
/// carries link-takeover, under [`RetiresHeld`]: under the package the old link goes when the
/// dialler's new one is up; under `keep-held`, at the lease.
/// The CONTROLs are the same carry before the fault, and the faces the listener held while the old
/// stream went: two, the old beside the new, only where the listener was told nothing of the fault
/// and takes no place over; one wherever it was told, or the link was taken over; and the time the
/// old stream took to go: half the lease or more only where the listener's lease of the dialler
/// ends it. Run under each seed of `SEEDS`, the clock moved 10 ms a turn while the old link goes,
/// every session handed to the world.
#[test]
fn a_listener_carries_both_ways_again_after_each_fault_on_its_diallers_stream() {
    use super::sim::StreamFault;
    // Whether the listener opens under the package, which a build that carries link-takeover
    // alone asks.
    const PACKAGES: &[bool] = if cfg!(feature = "link-takeover") {
        &[false, true]
    } else {
        &[false]
    };
    const LEASE_MS: u64 = 600;
    const TURN_MS: u64 = 10;
    let faults = [
        StreamFault::BothEnds,
        StreamFault::DiallerEnd,
        StreamFault::DiallerReset,
        StreamFault::DiallerSendsLost,
    ];
    let quiet = |session: &IpEngine, key: &str, payload: &[u8]| {
        // A put while no link carries it is no failure of the test: it is put again.
        let _ = session.publish_on_wire_all(
            key,
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        );
    };
    each_seed(|seed| {
        for fault in faults {
            for whatami in [WhatAmI::Client, WhatAmI::Peer] {
                for &package in PACKAGES {
                    let run =
                        format!("seed {seed:#x}, {fault:?}, a {whatami:?}, package {package}");
                    let sim = Sim::new(seed);
                    let opening = || {
                        world_listener_on(&sim, SESSION_HOST, |config| config.lease_ms = LEASE_MS)
                    };
                    let (listener, endpoint) = if package {
                        under_package(opening)
                    } else {
                        opening()
                    };
                    let listener = sim.hand(listener);
                    let to: SocketAddr = endpoint
                        .trim_start_matches("tcp/")
                        .parse()
                        .expect("a stream endpoint");
                    let dialler = sim.open_handed(
                        host(3),
                        client_config()
                            .with(|config| CoopConfig {
                                whatami,
                                lease_ms: LEASE_MS,
                                redial_ms: core::num::NonZeroU64::new(50),
                                ..config
                            })
                            .asking(|asks| crate::OpenAsks {
                                zid: config_zid(0xc1),
                                ..asks
                            })
                            .dial(vec![endpoint.clone()]),
                    );
                    let up = hearing(&listener, "demo/fault/up");
                    let down = hearing(&dialler, "demo/fault/down");
                    let carry = |what: &str, payload: &'static [u8]| {
                        sim.turns_until(what, || {
                            quiet(&dialler, "demo/fault/up", payload);
                            quiet(&listener, "demo/fault/down", payload);
                            let has = |heard: &Mutex<Vec<Vec<u8>>>| {
                                heard.lock().unwrap().iter().any(|got| got == payload)
                            };
                            has(&up) && has(&down)
                        });
                    };
                    carry("CONTROL: both ways before the fault", b"before");
                    sim.fault_stream_from(host(3), to, fault);
                    let mut most = 0;
                    let mut looks = 0u64;
                    sim.turns_with_time(
                        TURN_MS,
                        "the dialler to dial again and the old stream to go at both ends",
                        || {
                            looks += 1;
                            most = most.max(listener.faces_up());
                            sim.dialled(host(3), to).made >= 2
                                && sim.open_stream_ends(host(3), to) == (1, 1)
                        },
                    );
                    let dialler_end_alone =
                        matches!(fault, StreamFault::DiallerEnd | StreamFault::DiallerReset);
                    let lease_bound =
                        fault == StreamFault::DiallerSendsLost || (dialler_end_alone && !package);
                    let waited_ms = (looks - 1) * TURN_MS;
                    assert_eq!(
                        waited_ms >= LEASE_MS / 2,
                        lease_bound,
                        "CONTROL: {run}: the old stream went {waited_ms} ms after the fault: at \
                         the listener's lease of the dialler only where the listener was told \
                         nothing and takes no place over"
                    );
                    if !package {
                        assert_eq!(
                            most,
                            1 + usize::from(dialler_end_alone),
                            "CONTROL: {run}: the listener holds the old link beside the new one \
                             where the dialler's end alone went"
                        );
                    }
                    carry("both ways over the new stream", b"after");
                    sim.turns_to_rest();
                    assert_eq!(
                        (
                            listener.faces_up(),
                            dialler.faces_up(),
                            sim.open_stream_ends(host(3), to),
                            sim.dialled(host(3), to).made
                        ),
                        (1, 1, (1, 1), 2),
                        "{run}: one face each over the one stream dialled again"
                    );
                }
            }
        }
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
#[cfg(feature = "push")]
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
            client_config()
                .with(|config| CoopConfig {
                    lease_ms: 600,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![endpoint.clone()]),
        );
        let silent_turned = sim.beside(&silent);
        let standing = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the listener to be full", || full.faces_up() == 2);
        let mut expected = vec![put(&silent, 0x10, 0), put(&standing, 0x20, 0)];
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
            expected.push(put(&standing, 0x20, at));
            expected.push(put(&late, 0x30, at));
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

/// A connection that arrives while as many handshakes are under way as the session takes at once
/// waits on its port, neither taken nor closed, as zenoh-pico's accept task leaves the next
/// connection queued while it runs the handshake of the one it took; the handshake under way is not
/// disturbed. Once that handshake is let go at its bound, the waiting connection is taken, and let
/// go at its own bound in turn; a client that dials then is taken after them. CONTROL: the first
/// connection is inside the bound and is kept. Turned red by a listener that takes a connection
/// past its handshakes and closes it unread (`AddedFaces::hold_ports_while_handshaking`), or that does
/// not take it once the handshake under way ends. Run under each seed of `SEEDS`: the world does
/// not rest while a connection waits on a port, so the waiting one is read after a run of turns,
/// and the bounds pass on a clock moved 10 ms a turn.
#[test]
fn a_connection_past_accept_pending_waits_on_its_port_until_a_handshake_ends() {
    a_waiting_connection_is_taken_as_the_handshake_ends(crate::engine::resolve_policy);
}

/// [`a_connection_past_accept_pending_waits_on_its_port_until_a_handshake_ends`] where reads run
/// beside each other: the read that lets the handshake go turns its face beside the reader's seat
/// and serves the session's entry there (`Session::session_turn`), so no turn in the seat tells
/// the next wait that the port is to be waited on again. Turned red by a seat that keeps the
/// session's entries across a pass that left a row lent (`Session::lead`), whose waits leave out
/// the port the handshake held. Run under each seed of `SEEDS`.
#[cfg(all(wz_leaders, not(wz_owners)))]
#[test]
fn a_port_held_by_a_handshake_another_reads_turn_ends_is_waited_on_again() {
    a_waiting_connection_is_taken_as_the_handshake_ends(|config| {
        let mut policy = crate::engine::resolve_policy(config);
        policy
            .select_concurrent_reads(wz_session_core::policy::ConcurrentReads::On)
            .expect("a build carrying concurrent-reads admits it on");
        policy
    });
}

/// The run of [`a_connection_past_accept_pending_waits_on_its_port_until_a_handshake_ends`], the
/// listener opened under `policy`.
fn a_waiting_connection_is_taken_as_the_handshake_ends(
    policy: fn(&CoopConfig) -> wz_session_core::policy::SessionPolicy,
) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.accept_pending = 1;
                config.timeouts.accepting_inactivity_ms = 300;
            },
            policy,
        );
        let listener = sim.hand(engine);
        let pending = raw_dial(&endpoint, 3);
        sim.turns_to_rest();
        assert!(
            !closed_by_peer(&pending),
            "CONTROL: the first connection is inside the bound and is kept"
        );
        let waiting = raw_dial(&endpoint, 4);
        let mut turns = 0;
        sim.turns_until("a run of turns with the connection on the port", || {
            turns += 1;
            turns > 50
        });
        assert!(
            !closed_by_peer(&waiting),
            "a connection past the handshakes waits on its port"
        );
        assert!(
            !closed_by_peer(&pending),
            "and the handshake under way is not disturbed"
        );
        sim.turns_with_time(10, "the first handshake to be let go at its bound", || {
            closed_by_peer(&pending)
        });
        assert!(
            !closed_by_peer(&waiting),
            "the waiting connection is taken, not closed, as the handshake ends"
        );
        sim.turns_with_time(
            10,
            "the waiting connection, taken, to be let go at its own bound",
            || closed_by_peer(&waiting),
        );
        let _client = world_client(&sim, &endpoint, 5, 0xc1);
        sim.turns_until("a client to be taken after them", || {
            listener.faces_up() == 1
        });
    });
}

/// Two connections that wait on a port as one walk of the ports takes them are held to
/// `accept_pending` as two that come apart are: the first is taken, its handshake counted as it is
/// taken though its session is made only at its face's first look, and the second waits on the port
/// until that handshake is let go at its bound. CONTROL: one of them is let go at the bound, so one
/// was taken. Turned red by an accept that tells a taken link's life of it only at that look, or
/// that reads the handshakes once for the whole walk: both are taken at once and let go together.
/// Run under each seed of `SEEDS`.
#[test]
fn connections_one_walk_of_the_ports_finds_are_each_counted_as_taken() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| {
            config.accept_pending = 1;
            config.timeouts.accepting_inactivity_ms = 300;
        });
        let both = [raw_dial(&endpoint, 3), raw_dial(&endpoint, 4)];
        sim.turns_with_time(10, "CONTROL: a handshake to be let go at its bound", || {
            both.iter().any(closed_by_peer)
        });
        assert!(
            !both.iter().all(closed_by_peer),
            "the second connection waited on its port while the first's handshake ran"
        );
        sim.turns_with_time(10, "the second, taken after it, to be let go", || {
            both.iter().all(closed_by_peer)
        });
        assert_eq!(listener.faces_up(), 0, "no face came up of either");
    });
}

/// The walk of the ports that takes the last link its handshakes admit ends there: the ports are
/// held from then on and none owes its open an answer, so they are not walked again for a connection
/// the session has no face for. CONTROL: the link was taken, its handshake let go at its bound.
/// Turned red by a walk that goes on once the ports are held (`Session::accept_links`). Run under
/// each seed of `SEEDS`.
#[test]
fn a_walk_that_takes_the_last_link_its_handshakes_admit_walks_no_held_port() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| {
            config.accept_pending = 1;
            config.timeouts.accepting_inactivity_ms = 300;
        });
        let pending = raw_dial(&endpoint, 3);
        sim.turns_with_time(
            10,
            "CONTROL: the handshake to be let go at its bound",
            || closed_by_peer(&pending),
        );
        assert_eq!(
            listener.takes.unplaced_walks.load(Ordering::SeqCst),
            0,
            "the held ports were walked for a connection with no face"
        );
    });
}

/// A port the session holds while a handshake is under way is left out of the waits the reads
/// that sit next make: each wait holds the ports the handshakes ask before it puts the session's
/// entries (`AddedFaces::hold_ports_while_handshaking`), so a connection waiting on that port
/// names no wait. CONTROL: before the dial the reads waited with the port named, and the
/// handshake is under way. Turned red by a wait that names a held port, whose entry the waiting
/// connection ends every wait at. Run under each seed of `SEEDS`.
#[cfg(feature = "threads")]
#[test]
fn a_port_held_right_after_the_seat_is_handed_on_is_left_out_of_the_next_wait() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| {
            config.accept_pending = 1;
            config.timeouts.accepting_inactivity_ms = 60_000;
        });
        sim.turns_to_rest();
        assert!(
            listener.takes.seat_port_waits.load(Ordering::SeqCst) > 0,
            "CONTROL: the reads waited with the port named"
        );
        let pending = raw_dial(&endpoint, 3);
        sim.turns_to_rest();
        assert!(
            !closed_by_peer(&pending),
            "CONTROL: the handshake is under way"
        );
        let named = listener.takes.seat_port_waits.load(Ordering::SeqCst);
        let waiting = raw_dial(&endpoint, 4);
        let mut turns = 0;
        sim.turns_until("a run of turns with a connection on the held port", || {
            turns += 1;
            turns > 50
        });
        assert_eq!(
            listener.takes.seat_port_waits.load(Ordering::SeqCst),
            named,
            "a wait named the held port"
        );
        assert!(
            !closed_by_peer(&waiting),
            "the connection waits on its port"
        );
    });
}

/// A client's port is bound and takes no connection, as zenoh's client routes over the one face it
/// dialled: a connection to it waits on the port past the bound a taken one is let go at, where a
/// peer's port takes it and lets it go at that bound. A client that is a node, the gateway of what
/// its south partition places south, takes it as the peer does. CONTROL: the peer. Turned red by a
/// hold of the ports that does not read the session's role, or that holds a client node's
/// (`AddedFaces::hold_ports_while_handshaking`).
#[test]
fn a_clients_port_is_bound_and_takes_no_connection() {
    #[allow(unused_mut)]
    let mut rows = vec![
        (WhatAmI::Peer, false, true),
        (WhatAmI::Client, false, false),
    ];
    #[cfg(feature = "router")]
    rows.push((WhatAmI::Client, true, true));
    each_seed(|seed| {
        for &(whatami, node, takes) in &rows {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listening(&sim, |config| {
                config.whatami = whatami;
                config.timeouts.accepting_inactivity_ms = 300;
                #[cfg(feature = "router")]
                if node {
                    config.node = Some(crate::NodeAsk {
                        south: wz_session_core::region_partition::SouthPartition::Auto,
                        timestamping: wz_node_time::node_clock::TimestampingEnabled::default(),
                        runtime_limits: wz_session_core::limits::RuntimeLimits::BUILD,
                        drop_future_timestamp: false,
                        interest_timeout: None,
                        link_weights: Default::default(),
                    });
                }
                #[cfg(not(feature = "router"))]
                let _ = node;
            });
            let waiting = raw_dial(&endpoint, 3);
            if takes {
                sim.turns_with_time(
                    10,
                    "the port of a peer or of a client node to take it and let it go",
                    || closed_by_peer(&waiting),
                );
            } else {
                let mut turns = 0;
                sim.turns_with_time(10, "a run of turns past the bound", || {
                    turns += 1;
                    turns > 100
                });
                assert!(
                    !closed_by_peer(&waiting),
                    "a connection to a client's port waits on it, never taken"
                );
            }
            assert_eq!(
                listener.faces_up(),
                0,
                "{whatami:?} (a node: {node}): no face stands"
            );
        }
    });
}

/// A connection that arrives while as many handshakes are under way as the session takes at once
/// is taken and closed at once under the session's `accept-pending-close` policy, as zenoh closes
/// it, and waits on its port under the policy off, as zenoh-pico's accept task leaves it queued;
/// the handshake under way is kept either way. It holds its place until it opens or its time
/// passes: a node that says InitSyn, is answered and goes silent is counted as one that never spoke
/// is, so a flood of InitSyns takes no more than the bound. CONTROL: the first connection is inside
/// the bound and is kept. Turned red by a hold of the ports that does not read the policy
/// (`AddedFaces::hold_ports_while_handshaking`), and by a count of the handshakes that leaves out
/// a link once it is answered (`AddedFaces::handshakes_full`). Run under each seed of `SEEDS`.
#[cfg(feature = "accept-pending-close")]
#[test]
fn a_connection_past_accept_pending_is_closed_at_once_only_under_the_policy() {
    use wz_session_core::policy::{AcceptPendingClose, SessionPolicy};
    each_seed(|seed| {
        for (value, closes, speaks) in [
            (AcceptPendingClose::On, true, false),
            (AcceptPendingClose::On, true, true),
            (AcceptPendingClose::Off, false, false),
            (AcceptPendingClose::Off, false, true),
        ] {
            let sim = Sim::new(seed);
            let (engine, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |config| {
                    config.accept_pending = 1;
                    config.timeouts.accepting_inactivity_ms = 60_000;
                },
                |_| {
                    let mut policy = SessionPolicy::defaults();
                    policy
                        .select_accept_pending_close(value)
                        .expect("a build carrying accept-pending-close admits both values");
                    policy
                },
            );
            let _listener = sim.hand(engine);
            let pending = raw_dial(&endpoint, 3);
            if speaks {
                assert!(matches!(pending.write(&init_syn(0xc1)), Ok(9)));
                sim.turns_until("the InitAck of the first connection", || {
                    waiting(&pending) > 0
                });
            }
            sim.turns_to_rest();
            assert!(
                !closed_by_peer(&pending),
                "CONTROL: {value:?}: the first connection is inside the bound and is kept"
            );
            let past = raw_dial(&endpoint, 4);
            if closes {
                sim.turns_until("on: the connection past the bound to be closed", || {
                    closed_by_peer(&past)
                });
            } else {
                let mut turns = 0;
                sim.turns_until(
                    "off: a run of turns with the connection on its port",
                    || {
                        turns += 1;
                        turns > 50
                    },
                );
                assert!(!closed_by_peer(&past), "off: it waits on its port");
            }
            assert!(
                !closed_by_peer(&pending),
                "{value:?}: the handshake under way is not disturbed"
            );
        }
    });
}

/// A close ends a taken connection whose handshake has not opened with the session, one that never
/// spoke and one the session has answered alike: each reads the end of its stream once the close
/// returns, the engine still held, rather than wait out the time a handshake is given. The CONTROL
/// is each kept while the session is open. Each is run alone, and both at once where the build
/// takes two handshakes at once. Turned red by a close that lets go of the links of the
/// faces that are up alone. Run under each seed of `SEEDS`.
#[test]
fn a_close_ends_the_connections_whose_handshakes_are_under_way() {
    each_seed(|seed| {
        for (silent, answered) in [(true, false), (false, true), (true, true)] {
            let pending = usize::from(silent) + usize::from(answered);
            if pending > wz_session_core::caps::MAX_ACCEPT_PENDING {
                continue;
            }
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listening(&sim, |config| {
                config.accept_pending = pending;
                config.timeouts.accepting_inactivity_ms = 60_000;
            });
            let silent = silent.then(|| raw_dial(&endpoint, 3));
            let answered = answered.then(|| raw_dial(&endpoint, 4));
            if let Some(answered) = &answered {
                assert!(matches!(answered.write(&init_syn(0xc1)), Ok(9)));
                sim.turns_until("the InitAck of the connection that spoke", || {
                    waiting(answered) > 0
                });
            }
            sim.turns_to_rest();
            assert!(
                !silent.iter().chain(&answered).any(closed_by_peer),
                "CONTROL: the open session keeps its {pending}"
            );
            SessionDrive::close(&*listener);
            assert!(
                silent.iter().all(closed_by_peer),
                "{pending} at once: the connection that never spoke"
            );
            assert!(
                answered.iter().all(closed_by_peer),
                "{pending} at once: the connection it answered"
            );
        }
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
        let let_go_us = sim.clock().now_us() - since;
        assert!(
            (300_000..400_000).contains(&let_go_us),
            "let go at {let_go_us} us, not as the bound of 300 ms passed"
        );
        // The port is not spent: a client that speaks is taken.
        let _client = world_client(&sim, &endpoint, 4, 0xc1);
        sim.turns_until("a client to be taken after it", || listener.faces_up() == 1);
    });
}

/// A listener whose reads stop for three times the handshake's bound takes the peer that spoke
/// meanwhile: what waits on the link is read before its time is judged, and the peer has the whole
/// bound for its next word from the answer the late read gave it. Every place of the stop is walked,
/// one read later each time: before the connection is taken, between its taking and its handshake,
/// and after the InitAck with the OpenSyn already there. The reads are the world's turns, as a read
/// task makes them, and the program's own. Turned red by a bound counted from when the connection was
/// taken (`LinkInput::Taken`), whose first late read closes it unread, or by one time over both
/// words (`handshake_deadline_for`), which closes it as it is answered. Run under each seed of
/// `SEEDS`.
#[test]
fn a_listener_that_reads_late_judges_no_peer_by_the_time_it_lost() {
    const BOUND_MS: u64 = 300;
    /// Where a stop is placed: past every read the exchange takes in this world.
    const PLACES: usize = 24;
    enum Reads {
        Task(HandedSession),
        Program(EngineHold<IpEngine>),
    }
    /// Take what waits on `peer` into `said`, telling a peer the listener closed.
    fn hear(peer: &SimStream, said: &mut Vec<u8>, run: &str) {
        assert!(!read_to_end(peer, said), "{run}: the peer was let go");
    }
    each_seed(|seed| {
        for program in [false, true] {
            for late_open in [false, true] {
                for place in 0..PLACES {
                    let run = format!(
                        "seed {seed:#x}, program reads {program}, stopped {place} reads after the \
                         peer's {}",
                        if late_open { "OpenSyn" } else { "InitSyn" }
                    );
                    let sim = Sim::new(seed);
                    let tune = |config: &mut crate::tests::Stated| {
                        config.timeouts.accepting_inactivity_ms = BOUND_MS;
                    };
                    let (listener, endpoint) = if program {
                        let (listener, endpoint) = world_reader(&sim, tune);
                        (Reads::Program(listener), endpoint)
                    } else {
                        let (listener, endpoint) = world_listening(&sim, tune);
                        (Reads::Task(listener), endpoint)
                    };
                    let read = || match &listener {
                        Reads::Task(_) => sim.turn(),
                        Reads::Program(listener) => {
                            let _ = SessionDrive::read(&**listener, false);
                        }
                    };
                    let faces_up = || match &listener {
                        Reads::Task(listener) => listener.faces_up(),
                        Reads::Program(listener) => listener.faces_up(),
                    };
                    let peer = raw_dial(&endpoint, 3);
                    let mut ack = Vec::new();
                    assert!(matches!(peer.write(&init_syn(0xc1)), Ok(9)), "{run}");
                    if !late_open {
                        for _ in 0..place {
                            read();
                        }
                        hear(&peer, &mut ack, &run);
                        if !ack.is_empty() {
                            // Answered before the stop: a peer that said nothing for so long since
                            // is a silent one.
                            continue;
                        }
                        sim.advance_ms(3 * BOUND_MS);
                    }
                    for _ in 0..PLACES {
                        read();
                    }
                    hear(&peer, &mut ack, &run);
                    let answer = open_syn(&ack);
                    assert!(
                        matches!(peer.write(&answer), Ok(n) if n == answer.len()),
                        "{run}: the OpenSyn goes whole"
                    );
                    if late_open {
                        for _ in 0..place {
                            read();
                        }
                        sim.advance_ms(3 * BOUND_MS);
                    }
                    for _ in 0..PLACES {
                        read();
                    }
                    assert_eq!(faces_up(), 1, "{run}: the peer is up");
                }
            }
        }
    });
}

/// An accept that goes nowhere holds its place for twice the handshake's bound at most, whatever
/// its peer says to stretch it: an InitSyn said as the first bound ends has the bound for the
/// OpenSyn counted from its answer, and InitSyns said again every turn after move nothing. The
/// CONTROL is the peer that says its one InitSyn and no more, kept until the second bound passes.
/// Turned red by a bound armed again by a word that takes the handshake nowhere. Run under each seed
/// of `SEEDS`, the clock moved 10 ms a turn.
#[test]
fn an_accept_that_goes_nowhere_holds_its_place_for_two_bounds_at_most() {
    const BOUND_MS: u64 = 300;
    const TURN_MS: u64 = 10;
    each_seed(|seed| {
        for again in [false, true] {
            let run = format!("seed {seed:#x}, the InitSyn said again {again}");
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listening(&sim, |config| {
                config.timeouts.accepting_inactivity_ms = BOUND_MS;
            });
            let since = sim.clock().now_us();
            let peer = raw_dial(&endpoint, 3);
            sim.turns_to_rest();
            sim.advance_ms(BOUND_MS - TURN_MS);
            sim.turns_to_rest();
            let mut said = Vec::new();
            assert!(!read_to_end(&peer, &mut said), "{run}: inside the bound");
            assert!(matches!(peer.write(&init_syn(0xc1)), Ok(9)), "{run}");
            let mut let_go = false;
            sim.turns_with_time(TURN_MS, "the connection to be let go", || {
                let_go |= read_to_end(&peer, &mut said);
                if again && !let_go {
                    let _ = peer.write(&init_syn(0xc1));
                }
                let_go
            });
            assert!(!said.is_empty(), "{run}: the InitSyn was answered");
            let held_ms = (sim.clock().now_us() - since) / 1_000;
            assert!(
                held_ms <= 2 * BOUND_MS + 5 * TURN_MS,
                "{run}: held for {held_ms} ms"
            );
            if !again {
                assert!(
                    held_ms >= 2 * BOUND_MS - TURN_MS,
                    "CONTROL: {run}: let go after {held_ms} ms, inside the second bound"
                );
            }
            assert_eq!(listener.faces_up(), 0, "{run}");
        }
    });
}

/// A peer opens beside a connection whose handshake is under way and goes nowhere, with the clock
/// standing still: the handshake holds one of the places `accept_pending` gives and neither the
/// port nor the read, so the peer waits for no bound of it. The CONTROL is that the silent
/// connection is held before and after with no face up of its own. Turned red by a read that waits
/// on the link it took before it looks at its port again. Run under each seed of `SEEDS`.
#[test]
fn a_peer_opens_while_another_connections_handshake_goes_nowhere() {
    // A build that takes one handshake at once, as zenoh-pico does, has no second place: the peer
    // waits on the port for the first one's bound, which
    // `a_connection_that_never_speaks_is_let_go_when_the_bound_passes` holds.
    if wz_session_core::caps::MAX_ACCEPT_PENDING < 2 {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| config.accept_pending = 2);
        let silent = raw_dial(&endpoint, 3);
        sim.turns_to_rest();
        assert!(
            !closed_by_peer(&silent) && listener.faces_up() == 0,
            "CONTROL: the silent connection is held, no face up"
        );
        let since = sim.clock().now_us();
        let client = world_client(&sim, &endpoint, 4, 0xc1);
        sim.turns_until("the client's face", || {
            listener.faces_up() == 1 && client.faces_up() == 1
        });
        assert_eq!(sim.clock().now_us(), since, "the peer waited for a bound");
        assert!(
            !closed_by_peer(&silent),
            "CONTROL: the handshake under way is not disturbed"
        );
    });
}

/// A connection taken on a port is let go at the bound the port's statement names for the exchange
/// of its handshake under way: the Init's where its InitSyn never comes, the Open's, counted from
/// the InitAck, where its OpenSyn does not. The CONTROL is the session's other port, which states
/// nothing: the same two connections to it are kept to the bound of the whole handshake. Turned red
/// by a bound that does not reach the timers of a link taken on a port
/// (`TransportState::place_wire`), or by one port's read for another's links. Run under each seed
/// of `SEEDS`, the clock moved 10 ms a turn.
#[cfg(feature = "link-times")]
#[test]
fn a_connection_is_let_go_at_the_bound_its_port_states_for_the_exchange_under_way() {
    use wz_session_core::link_settings::{LinkSettings, LinkStatements};

    const INIT_MS: u64 = 100;
    const OPEN_MS: u64 = 250;
    const WHOLE_MS: u64 = 600;
    /// The InitSyn of a client, its length before it: the header, the protocol's version, the
    /// length of its zid and its role in one byte, and its zid.
    const INIT_SYN: [u8; 6] = [4, 0, 0x01, 0x09, 0x02, 0xc4];

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let [stating, plain] = [7447, 7448].map(|port| format!("tcp/{SESSION_HOST}:{port}"));
        let bounds = LinkSettings::default()
            .with_init_phase_ms(Some(INIT_MS))
            .with_open_phase_ms(Some(OPEN_MS));
        // Stated for the text the config writes, a key no port reads in it.
        let written = format!("{stating}#unheard=1");
        let mut statements = LinkStatements::new();
        statements
            .state(&written, bounds)
            .expect("bounds of at least a millisecond");
        let mut config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![written, plain.clone()]);
        config.timeouts.accepting_inactivity_ms = WHOLE_MS;
        let listener = sim.hand(sim.open_ip_stating(config, statements));

        let since = sim.clock().now_us();
        let dialled = [(&stating, 3), (&stating, 4), (&plain, 5), (&plain, 6)]
            .map(|(endpoint, last)| raw_dial(endpoint, last));
        for opening in [&dialled[1], &dialled[3]] {
            assert!(
                matches!(opening.write(&INIT_SYN), Ok(6)),
                "the InitSyn goes whole"
            );
        }
        let mut ended_ms = [None; 4];
        sim.turns_with_time(10, "every connection to be let go", || {
            let now_ms = (sim.clock().now_us() - since) / 1_000;
            for (ended_ms, stream) in ended_ms.iter_mut().zip(&dialled) {
                if ended_ms.is_none() && closed_by_peer(stream) {
                    *ended_ms = Some(now_ms);
                }
            }
            ended_ms.iter().all(Option::is_some)
        });
        let [silent, opening, plain_silent, plain_opening] =
            ended_ms.map(|ended_ms| ended_ms.expect("let go"));
        assert!((INIT_MS..OPEN_MS).contains(&silent), "{ended_ms:?}");
        assert!((OPEN_MS..WHOLE_MS).contains(&opening), "{ended_ms:?}");
        assert!(plain_silent >= WHOLE_MS, "CONTROL: {ended_ms:?}");
        assert!(plain_opening >= WHOLE_MS, "CONTROL: {ended_ms:?}");
        assert_eq!(listener.faces_up(), 0);
    });
}

/// The bound a port's statement names for a handshake (`LinkSettings::handshake_ms`) is the bound of
/// the links taken on that port, shorter than the session's and longer than it: a connection that
/// never speaks is let go as its port's bound passes. The CONTROL is the session's third port, which
/// states nothing: a silent connection to it is kept to the session's bound. As many are dialled at
/// once as the build takes handshakes (`MAX_ACCEPT_PENDING`), each bound counted from the dial: one
/// past them waits on its port for the others' bounds, which
/// `a_connection_past_accept_pending_waits_on_its_port_until_a_handshake_ends` holds. Turned red by a
/// stated bound no body reads for a taken link (`TransportState::place_wire`), or by one port's read
/// for another's. Run under each seed of `SEEDS`, the clock moved 10 ms a turn.
#[cfg(feature = "link-times")]
#[test]
fn a_silent_connection_is_let_go_at_the_handshake_bound_its_port_states() {
    use wz_session_core::link_settings::{LinkSettings, LinkStatements};

    const SHORTER_MS: u64 = 100;
    const SESSION_MS: u64 = 300;
    const LONGER_MS: u64 = 600;
    /// The turn's step, and what the turns a close takes to be read may add.
    const SLACK_MS: u64 = 100;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let ports = [7447, 7448, 7449].map(|port| format!("tcp/{SESSION_HOST}:{port}"));
        let mut statements = LinkStatements::new();
        for (port, bound_ms) in [(&ports[0], SHORTER_MS), (&ports[1], LONGER_MS)] {
            statements
                .state(
                    port,
                    LinkSettings::default().with_handshake_ms(Some(bound_ms)),
                )
                .expect("a bound of at least a millisecond");
        }
        let mut config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(ports.to_vec());
        config.timeouts.accepting_inactivity_ms = SESSION_MS;
        let listener = sim.hand(sim.open_ip_stating(config, statements));

        let silent = [
            (&ports[0], 3, SHORTER_MS),
            (&ports[1], 4, LONGER_MS),
            (&ports[2], 5, SESSION_MS),
        ];
        for at_once in silent.chunks(wz_session_core::caps::MAX_ACCEPT_PENDING) {
            let since = sim.clock().now_us();
            let mut dialled: Vec<_> = at_once
                .iter()
                .map(|&(endpoint, last, bound_ms)| (raw_dial(endpoint, last), bound_ms, None))
                .collect();
            sim.turns_with_time(10, "every connection to be let go", || {
                let now_ms = (sim.clock().now_us() - since) / 1_000;
                for (stream, _, ended_ms) in &mut dialled {
                    if ended_ms.is_none() && closed_by_peer(stream) {
                        *ended_ms = Some(now_ms);
                    }
                }
                dialled.iter().all(|(.., ended_ms)| ended_ms.is_some())
            });
            for (_, bound_ms, ended_ms) in dialled {
                let ended_ms = ended_ms.expect("let go");
                assert!(
                    (bound_ms..bound_ms + SLACK_MS).contains(&ended_ms),
                    "let go after {ended_ms} ms where the bound is {bound_ms}"
                );
            }
        }
        assert_eq!(listener.faces_up(), 0);
    });
}

/// A session that listens on a `udp/` port takes each client that dials it as a face of its own,
/// over the port's one socket: it hears what each publishes, and when one goes it keeps the other's
/// face. The CONTROL is the listener before any client: bound to the port it states, holding no
/// face. Run under each seed of `SEEDS`.
#[cfg(all(feature = "push", feature = "udp-listen"))]
#[test]
fn a_udp_listener_takes_each_client_as_a_face_of_its_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| {
            config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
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

/// A datagram that opens no session, sent to a `udp/` port, takes no face and ends none: the client
/// the port holds is heard after it, and the port takes a client that dials after it. The CONTROL
/// is that client. Turned red by a port that lets go of its links at a source it does not take.
/// Run under each seed of `SEEDS`, the absence read once the world rests.
#[cfg(all(feature = "push", feature = "udp-listen"))]
#[test]
fn a_stray_datagram_on_a_udp_port_takes_no_face() {
    use wz_runtime_coop::udp_link::DatagramSocket;

    use super::sim::SimUdpSocket;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| {
            config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
        });
        let at: SocketAddr = endpoint
            .trim_start_matches("udp/")
            .parse()
            .expect("a udp endpoint names an address");
        let heard = hearing(&listener, "demo/u/**");
        let held = world_client(&sim, &endpoint, 5, 0xc2);
        sim.turns_until("the listener to hold its client", || {
            listener.faces_up() == 1
        });
        let stray =
            SimUdpSocket::bind(SocketAddr::new(host(3), 0)).expect("a socket of the test's");
        stray
            .send_to(at, &[0x05, 0x00])
            .expect("the datagram is sent");
        sim.turns_to_rest();
        assert_eq!(listener.faces_up(), 1, "a stray opens no face");
        put(&held, "demo/u/x", b"still held");
        sim.turns_until("the client held before it to be heard", || {
            *heard.lock().unwrap() == [b"still held".to_vec()]
        });
        let _client = world_client(&sim, &endpoint, 4, 0xc1);
        sim.turns_until("CONTROL: a client to be taken after it", || {
            listener.faces_up() == 2
        });
    });
}

/// What each of two clients puts on a `udp/` port reaches the subscriber of a listener read as a
/// team under the concurrent-reads policy within a few milliseconds of the world's clock, its
/// idle wait three seconds. The two links share the port's one socket, so a read of one link can
/// take the other's datagram off it; the reader of that other link then waits on a socket that
/// holds nothing for it. CONTROL: every put is heard, in the order sent. Turned red by a read that
/// takes another link's datagram and wakes nobody (the link's reader never handed to
/// `SessionDatagramLink::wake_on_input`), whose put is heard only once a later datagram, a
/// client's KeepAlive a third of its lease on, ends that wait. Run under each seed of `SEEDS`, the
/// listener's read driven as a team of two owners the world turns (`Sim::hand_team`), the clock
/// moved 1 ms a turn.
#[cfg(all(
    wz_owners,
    wz_face_joins,
    feature = "driven-reader",
    feature = "connectivity",
    not(feature = "close-scope-link"),
    feature = "push",
    feature = "udp-listen"
))]
#[test]
fn a_udp_listeners_team_hears_each_client_at_once_and_not_at_its_wait_bound() {
    use wz_session_core::policy::ConcurrentReads;

    const BOUND_MS: u32 = 3_000;
    const AT_ONCE_MS: u64 = 20;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
                config.idle_wait_ms = BOUND_MS;
            },
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_concurrent_reads(ConcurrentReads::On)
                    .expect("a build carrying concurrent-reads admits it on");
                policy
            },
        );
        let listener = sim.hand_team(engine, 2);
        let heard = hearing(&listener, "demo/u/**");
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the listener to hold both faces", || {
            listener.faces_up() == 2
        });
        let clock = sim.clock();
        let mut late_ms = Vec::new();
        for (round, peer) in [&first, &second, &first, &second, &second, &first]
            .into_iter()
            .enumerate()
        {
            let before = heard.lock().unwrap().len();
            let sent_us = clock.now_us();
            put(
                peer,
                "demo/u/x",
                &[u8::try_from(round).expect("a few rounds")],
            );
            sim.turns_with_time(1, "the listener to hear the put", || {
                heard.lock().unwrap().len() > before
            });
            late_ms.push(clock.now_us().saturating_sub(sent_us) / 1_000);
        }
        assert_eq!(
            *heard.lock().unwrap(),
            [[0u8], [1], [2], [3], [4], [5]].map(|payload| payload.to_vec()),
            "CONTROL: every put heard, in the order sent"
        );
        assert!(
            late_ms.iter().all(|&ms| ms <= AT_ONCE_MS),
            "a put was heard past {AT_ONCE_MS} ms of the world's clock: {late_ms:?}"
        );
    });
}

/// What a write is told of the one link, numbered by `slot`, whose host refused its datagram for
/// `errno`, as Linux numbers it: no room to send for the two that say so, and what the number
/// itself says for any other.
#[cfg(all(feature = "push", feature = "udp-listen", feature = "call-cause"))]
pub(super) fn refused_by(
    errno: i32,
    slot: Option<u8>,
) -> wz_session_core::write_failure::WriteFailure {
    use wz_session_core::link::{LinkCause, LinkCauseKind};
    let cause = if [11, 105].contains(&errno) {
        LinkCause::new(LinkCauseKind::SendRoom, errno)
    } else {
        LinkCause::of_os_error(errno)
    };
    wz_session_core::write_failure::WriteFailure {
        links: 1,
        slot,
        cause,
    }
}

/// What a write is told of `links` links of a session's one port, none of which had room for it.
#[cfg(all(feature = "push", feature = "call-cause"))]
pub(super) fn full(links: u16) -> wz_session_core::write_failure::WriteFailure {
    use wz_session_core::link::{LinkCause, LinkCauseKind};
    use wz_session_core::link_restriction::LinkSlot;
    wz_session_core::write_failure::WriteFailure {
        links,
        slot: LinkSlot::listener(0)
            .filter(|_| cfg!(feature = "link-sets"))
            .map(LinkSlot::get),
        cause: LinkCause::new(LinkCauseKind::SendRoom, 0),
    }
}

/// A datagram the stack refuses, as too long, or for any reason that says neither that its socket
/// ended nor that it has no room now, is lost alone on a `udp/` link of a session that listens on
/// `udp/` too, whichever end sends it: a dialled link's own socket (the client's) and a port's share
/// (the listener's). The client's put is answered dropped, and not its link lost, and the listener's
/// goes on as sent: the link stands, and the next put is heard. One refused for want of room is
/// offered again within its put's wait, and the put, answered sent, is heard once and counted lost by
/// no one (a socket with no room for the whole wait is `datagram_congested`'s). The CONTROL is the
/// put before the refusal, and that the refusal met a datagram.
/// Turned red by a put answered sent whose datagram the socket had no room for and no one offered
/// again, by one heard twice, by a table of refused sends that reads a code it does not name as the socket's end
/// (`LossRows::lost`), by a link socket that does not tell what its socket's refusal lost
/// (`LinkSocket::lost_datagram`), whose link ends its writer there, or by a leg that reads every
/// failure of a write as its link's end (`leg_failure_on`), or by an end told as the other is
/// (`Session::past_its_drop`). With `call-cause` the writer told of the drop is told
/// the link's slot and the stack's number, turned red by a refusal its driver does not note
/// (`datagram_send_fault`) or a link that is not named as it comes up. Run under each seed of
/// `SEEDS`.
#[cfg(all(feature = "push", feature = "udp-listen"))]
#[test]
fn a_datagram_the_stack_refuses_is_lost_alone_and_its_udp_link_stands() {
    use wz_capi_port::FanoutError;

    /// EAGAIN and ENOBUFS, as Linux numbers them, which say the socket has no room now.
    const NO_ROOM: [i32; 2] = [11, 105];
    /// EMSGSIZE, EPERM, EACCES, ENETDOWN, ENETUNREACH, EHOSTUNREACH and ECONNREFUSED, as Linux
    /// numbers them.
    const LOST: [i32; 7] = [90, 1, 13, 100, 101, 113, 111];

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening_on(&sim, SESSION_HOST, |config| {
            config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
        });
        let client = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the listener to hold the face", || listener.faces_up() == 1);
        let up = hearing(&listener, "demo/up/**");
        let down = hearing(&client, "demo/down/**");
        sim.turns_to_rest();
        // The client's one endpoint is its first connect row, and the listener's its first port.
        #[cfg(feature = "call-cause")]
        let slots = {
            use wz_session_core::link_restriction::LinkSlot;
            [LinkSlot::dial(0), LinkSlot::listener(0)].map(|slot| {
                slot.filter(|_| cfg!(feature = "link-sets"))
                    .map(LinkSlot::get)
            })
        };
        #[cfg(not(feature = "call-cause"))]
        let slots = [(), ()];
        for ((from, sender, key, heard), slot) in [
            (host(3), &client, "demo/up/x", &up),
            (SESSION_HOST, &listener, "demo/down/x", &down),
        ]
        .into_iter()
        .zip(slots)
        {
            #[cfg(not(feature = "call-cause"))]
            let () = slot;
            let goes_on = from == SESSION_HOST && cfg!(wz_peer_puts_go_on);
            let answer = if goes_on {
                Ok(0)
            } else {
                Err(FanoutError::HeldConduit)
            };
            let mut sent = vec![b"before".to_vec()];
            put(sender, key, b"before");
            for errno in NO_ROOM.into_iter().chain(LOST) {
                let left = NO_ROOM.contains(&errno);
                sim.refuse_next_datagram_of(from, 0, errno);
                #[cfg(feature = "call-cause")]
                wz_session_core::write_failure::forget();
                let told = sender.publish_on_wire_all(
                    key,
                    &WireKey::literal(),
                    b"refused",
                    &PublishOptions::put().with_locality(Locality::Remote),
                );
                assert!(
                    !sim.owes_a_refusal(from),
                    "CONTROL: the put met the refusal"
                );
                let expected = if left { Ok(0) } else { answer };
                assert_eq!(told, expected, "{key}: errno {errno}");
                #[cfg(feature = "call-cause")]
                assert_eq!(
                    wz_session_core::write_failure::take(),
                    (!goes_on && !left).then(|| refused_by(errno, slot)),
                    "{key}: errno {errno}: told of the link that lost it"
                );
                if left {
                    sent.push(b"refused".to_vec());
                }
                put(sender, key, b"after");
                sent.push(b"after".to_vec());
                #[cfg(feature = "call-cause")]
                assert_eq!(
                    wz_session_core::write_failure::take(),
                    None,
                    "{key}: a put its link took notes nothing"
                );
            }
            sim.turns_until("the puts to be heard", || {
                heard.lock().unwrap().len() >= sent.len()
            });
            sim.turns_to_rest();
            assert_eq!(
                *heard.lock().unwrap(),
                sent,
                "{key}: each put answered lost is lost alone, and each other is heard once"
            );
            #[cfg(feature = "link-facts")]
            assert_eq!(
                sender
                    .face_link_facts_at(0)
                    .and_then(|(_, _, facts)| facts.messages_lost_this_life),
                Some(LOST.len() as u64),
                "{key}: each put answered lost is counted so, and no other"
            );
            assert_eq!(
                (client.faces_up(), listener.faces_up()),
                (1, 1),
                "{key}: the link stands"
            );
        }
    });
}

/// A flush and a stop of the window of a `udp/` link whose datagram the stack refuses answer as the put
/// in it alone does, of a client and of the session it dialled, whose droppable puts go on past what
/// their links drop: that window is then written, and what it held counted lost all the same. The
/// CONTROLs are the put alone, and that each refusal met a datagram. Turned red by a window whose
/// answer is not its puts' (`BatchSteps::note`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "session-counts",
    feature = "udp-listen",
    any(feature = "threads", feature = "link-facts")
))]
#[test]
fn a_window_the_stack_refuses_a_udp_link_answers_as_the_put_in_it() {
    use wz_capi_port::BatchStep;
    use wz_session_core::qos::CongestionControl::{self, Block, Drop};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening_on(&sim, SESSION_HOST, |config| {
            config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
        });
        let client = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the listener to hold the face", || listener.faces_up() == 1);
        let _up = hearing(&listener, "demo/up/**");
        let _down = hearing(&client, "demo/down/**");
        sim.turns_to_rest();
        for (from, sender, key) in [
            (host(3), &client, "demo/up/x"),
            (SESSION_HOST, &listener, "demo/down/x"),
        ] {
            let put = |congestion: CongestionControl| {
                sender.publish_on_wire_all(
                    key,
                    &WireKey::literal(),
                    b"refused",
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(congestion),
                )
            };
            let lost = || {
                sender
                    .session_counts()
                    .map_or(0, |counts| counts.messages_lost)
            };
            // ENOBUFS says the socket has no room now, EPERM and ENETUNREACH lose the datagram.
            for (errno, left) in [(105, true), (1, false), (101, false)] {
                for congestion in [Drop, Block] {
                    for step in [BatchStep::Flush, BatchStep::Stop] {
                        let case = format!("{key}: errno {errno}, {congestion:?}, {step:?}");
                        sim.refuse_next_datagram_of(from, 0, errno);
                        let alone = put(congestion);
                        assert!(!sim.owes_a_refusal(from), "CONTROL: {case}");
                        assert_eq!(sender.batch_all(BatchStep::Start), 1, "CONTROL: {case}");
                        assert_eq!(
                            put(congestion),
                            Ok(0),
                            "CONTROL: the window holds it, {case}"
                        );
                        let before = lost();
                        sim.refuse_next_datagram_of(from, 0, errno);
                        let stepped = sender.batch_step(step);
                        assert!(!sim.owes_a_refusal(from), "CONTROL: {case}");
                        assert_eq!(stepped.written, alone.is_ok(), "{alone:?}, {case}");
                        assert_eq!(lost() - before, u64::from(!left), "{case}");
                        assert!(sender.batch_step(BatchStep::Stop).written, "{case}");
                        sim.turns_to_rest();
                    }
                }
            }
        }
    });
}

/// The datagram that carries the first declarations of a session that listens on `udp/` to the
/// client that dialled it is refused by the stack, whatever its code: the link stands
/// at both ends, and the client is told the declarations on it all the same. The CONTROLs are that
/// the refusal met the declarations' datagram, the one longer than the handshake's, and that it
/// left the client untold. Turned red by a refused datagram read as its link's refusal
/// (`replay::lost_alone`), or by declarations counted as told by a datagram that never left
/// (`Replay::tell_again`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "udp-listen",
    feature = "query",
    feature = "queryable",
    feature = "declaration-refusal-excludes",
    not(wz_told_at_once)
))]
#[test]
fn a_listeners_declarations_lost_with_their_datagram_are_told_again_on_their_link() {
    /// ENOBUFS, EMSGSIZE and EPERM, as Linux numbers them.
    const REFUSALS: [i32; 3] = [105, 90, 1];

    let key = format!("demo/{}", "k".repeat(200));
    for errno in REFUSALS {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listening_on(&sim, SESSION_HOST, |config| {
                config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
            });
            listener
                .declare_entity_on_wire(
                    &key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        QueryableSink::shared(
                            |_: &QueryRef<'_>, _: QueryRow, _: wz_capi_port::QblId| {},
                        ),
                    ),
                )
                .expect("the engine has queryables in this build");
            sim.refuse_next_datagram_of(SESSION_HOST, key.len(), errno);
            let client = world_client(&sim, &endpoint, 3, 0xc1);
            sim.turns_until("the declarations to meet the refusal", || {
                !sim.owes_a_refusal(SESSION_HOST)
            });
            assert_eq!(
                client.peers_answering(&key),
                0,
                "CONTROL: errno {errno}: untold"
            );
            sim.turns_with_time(1, "the client to be told", || {
                client.peers_answering(&key) == 1
            });
            assert_eq!(
                (
                    client.faces_up(),
                    listener.faces_up(),
                    listener.excluded_faces()
                ),
                (1, 1, 0),
                "errno {errno}: the link stands"
            );
        });
    }
}

/// A put that meets the end of its `udp/` link's socket, and one made on that link after it, are
/// answered as sent under `send-without-link = accept` and counted lost to the link, whichever code
/// told the end. The CONTROLs are the put before, which is heard and counted by none, and that the
/// end met a datagram. Turned red by a message to a closed send gate that its link does not count
/// (`SessionLinkActions::dispatch_network_message_of`), or by a code of an ended socket read as one
/// datagram's refusal (`LossRows::lost`), after which the second put is sent. Run under each seed of
/// `SEEDS`.
#[cfg(all(feature = "push", feature = "udp-listen", feature = "link-facts"))]
#[test]
fn a_datagram_the_ended_socket_takes_no_more_is_counted_lost_to_its_link() {
    /// EBADF, ENODEV, EPIPE and ENOTSOCK, as Linux numbers them.
    const ENDS: [i32; 4] = [9, 19, 32, 88];

    each_seed(|seed| {
        for errno in ENDS {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listening_on(&sim, SESSION_HOST, |config| {
                config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
            });
            let config = client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                });
            let config = config.dial(vec![endpoint]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_send_without_link(wz_session_core::policy::SendWithoutLink::Accept)
                .expect("the test build's domain holds every value");
            let peer = sim.open_handed_under(host(3), config, policy);
            sim.turns_until("the listener to hold the face", || listener.faces_up() == 1);
            let heard = hearing(&listener, "demo/up/**");
            sim.turns_to_rest();
            let lost = || {
                peer.face_link_facts_at(0)
                    .and_then(|(_, _, facts)| facts.messages_lost_this_life)
            };
            put(&peer, "demo/up/x", b"before");
            sim.turns_until("the put to be heard", || !heard.lock().unwrap().is_empty());
            assert_eq!(lost(), Some(0), "CONTROL: a put heard is lost by none");

            sim.refuse_next_datagram_of(host(3), 0, errno);
            for payload in [&b"ended"[..], b"past the end"] {
                let told = peer.publish_on_wire_all(
                    "demo/up/x",
                    &WireKey::literal(),
                    payload,
                    &PublishOptions::put().with_locality(Locality::Remote),
                );
                assert!(
                    told.is_ok(),
                    "a put to a link gone is answered sent: {told:?}"
                );
            }
            assert!(
                !sim.owes_a_refusal(host(3)),
                "CONTROL: the put met the end of its socket"
            );
            assert_eq!(lost(), Some(2), "errno {errno}: both puts are counted lost");
        }
    });
}

/// A `udp/` link whose socket has ended ends at its session's next read, well within the lease its
/// peer's silence would be judged by, and a peer whose policy dials a lost link again holds one
/// to the same node after: no link stands that writes nothing. The put that met the end is
/// answered as sent, as `send-without-link = accept` has it, and it and one made before the link is
/// read ended are counted lost to the link; a put on the link dialled again is heard. The CONTROLs
/// are the put before, and that the end met a datagram. Turned red by a refused send whose failure
/// the link does not keep (`StreamFlow::send_datagram`), whose session waits out its peer's lease,
/// by a wait that reads the link's due over its end (`TransportTimers::read_due`), or by a message
/// to a closed send gate that its link does not count
/// (`SessionLinkActions::dispatch_network_message_of`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "push", feature = "udp-listen", feature = "link-facts"))]
#[test]
fn a_datagram_the_ended_socket_refused_ends_its_link_and_its_peer_dials_again() {
    /// EBADF, ENODEV, EPIPE and ENOTSOCK, as Linux numbers them.
    const ENDS: [i32; 4] = [9, 19, 32, 88];

    each_seed(|seed| {
        for errno in ENDS {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listening_on(&sim, SESSION_HOST, |config| {
                config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
            });
            let mut config = client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                });
            config.redial_ms = core::num::NonZeroU64::new(100);
            let config = config.dial(vec![endpoint]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_send_without_link(wz_session_core::policy::SendWithoutLink::Accept)
                .expect("the test build's domain holds every value");
            let peer = sim.open_handed_under(host(3), config, policy);
            sim.turns_until("the listener to hold the face", || listener.faces_up() == 1);
            let heard = hearing(&listener, "demo/up/**");
            sim.turns_to_rest();
            put(&peer, "demo/up/x", b"before");

            sim.refuse_next_datagram_of(host(3), 0, errno);
            // The put that meets the end, and one the link takes no more, before it is read ended.
            for payload in [&b"ended"[..], b"past the end"] {
                let told = peer.publish_on_wire_all(
                    "demo/up/x",
                    &WireKey::literal(),
                    payload,
                    &PublishOptions::put().with_locality(Locality::Remote),
                );
                assert!(
                    told.is_ok(),
                    "a put to a link gone is answered sent: {told:?}"
                );
            }
            assert!(
                !sim.owes_a_refusal(host(3)),
                "CONTROL: the put met the end of its socket"
            );
            let since = sim.clock().now_us();
            sim.turns_until("the link to end", || peer.faces_up() == 0);
            assert_eq!(
                sim.clock().now_us(),
                since,
                "errno {errno}: the link ends at the next read, with no wait"
            );
            sim.turns_with_time(10, "the peer to dial again", || peer.faces_up() == 1);
            sim.turns_to_rest();
            put(&peer, "demo/up/x", b"after");
            sim.turns_until("the put to be heard", || heard.lock().unwrap().len() >= 2);
            assert_eq!(
                *heard.lock().unwrap(),
                [b"before".to_vec(), b"after".to_vec()],
                "errno {errno}"
            );
            assert_eq!(
                peer.face_link_facts_at(0).map(|(_, _, facts)| (
                    facts.messages_lost_this_life,
                    facts.messages_lost_every_life
                )),
                Some((Some(0), Some(2))),
                "errno {errno}: both puts are the ended link's loss, and none the next one's"
            );
        }
    });
}

/// A read that waits on a `udp/` link while a put meets the end of its socket is woken by that put
/// and ends the link with no time passed: nothing comes in by a socket that has ended, so no wait
/// on it would say so. The dialling peer is read as its read task reads it
/// (`Sim::read_task_at_each_rest`), the put made inside its first wait at rest. The CONTROL is that
/// the put met the end. Turned red by a datagram link that keeps its socket's end and tells its
/// sender nothing of it (`StreamFlow::owes_its_end`), whose reader sleeps to its next KeepAlive. Run
/// under each seed of `SEEDS`.
#[cfg(all(
    feature = "push",
    feature = "udp-listen",
    feature = "std",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "reader-never-waits"
))]
#[test]
fn a_put_that_meets_the_end_of_its_datagram_socket_wakes_the_read_that_waits_on_it() {
    use std::cell::Cell;
    use std::rc::Rc;

    /// ENODEV, as Linux numbers it: the interface the socket is held to is gone.
    const ENDED: i32 = 19;
    /// What the refused datagram is longer than, which no KeepAlive is.
    const PAST: usize = 100;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening_on(&sim, SESSION_HOST, |config| {
            config.set_listen(vec![format!("udp/{SESSION_HOST}:0")]);
        });
        let mut config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            });
        config.redial_ms = core::num::NonZeroU64::new(100);
        let peer = sim.open_ip_on(host(3), config.dial(vec![endpoint]));
        sim.turns_until("the listener to hold the face", || listener.faces_up() == 1);
        sim.turns_to_rest();
        assert_eq!(peer.faces_up(), 1, "CONTROL: the link stands");

        sim.refuse_next_datagram_of(host(3), PAST, ENDED);
        let found = Rc::new(Cell::new(None));
        let (putting, clock, out) = (peer.clone(), sim.clock(), found.clone());
        let mut put_us = 0;
        sim.read_task_at_each_rest(&peer, move |rest| {
            if rest == 0 {
                put_us = clock.now_us();
                // Answered as the session's policy answers a put to a link gone.
                let _ = putting.publish_on_wire_all(
                    "demo/up/x",
                    &WireKey::literal(),
                    &[0x5a; 2 * PAST],
                    &PublishOptions::put().with_locality(Locality::Remote),
                );
                return true;
            }
            // The next rest: of the same wait where the put did not end it.
            out.set(Some((putting.faces_up(), clock.now_us() - put_us)));
            false
        });
        assert!(
            !sim.owes_a_refusal(host(3)),
            "CONTROL: the put met the end of its socket"
        );
        assert_eq!(
            found.get(),
            Some((0, 0)),
            "links up at the read's next rest, and how long after the put it came (seed {seed:#x})"
        );
    });
}

/// The puts a client writes in one batch window reach a listener's subscriber over the stream
/// link where they lie in the link's receive buffer: each put is handed once where it lies, none
/// copied, and the listener hands them all out in a few reads however many the batch holds (one
/// when nothing else arrives; at most a quarter of the puts is asserted), where a link that handed
/// one sample where it lies a read took a read a put. The listener is read on the test's thread,
/// so each read is counted; the client is handed to the world. The CONTROL is the subscriber's
/// count. Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn the_puts_of_one_stream_batch_are_handed_where_they_lie_in_a_few_reads() {
    const PUTS: usize = 32;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |_| {});
        let received = counting(&listener, "demo/s/**");
        let peer = arrived(&sim, &listener, 1, || {
            world_client(&sim, &endpoint, 3, 0xc1)
        });
        assert_eq!(
            peer.batch_all(BatchStep::Start),
            1,
            "the client's link opens a window"
        );
        for _ in 0..PUTS {
            put(&peer, "demo/s/x", b"x");
        }
        assert_eq!(
            peer.batch_all(BatchStep::Stop),
            1,
            "the window is written as it closes"
        );
        let (handed, lent) = (listener.samples_handed(), listener.samples_lent());
        let reads = sim.reads_until(&listener, "the puts", || {
            received.load(Ordering::SeqCst) == PUTS
        });
        assert_eq!(
            listener.samples_handed() - handed,
            PUTS,
            "each put of the batch handed once"
        );
        assert_eq!(
            listener.samples_lent() - lent,
            PUTS,
            "each put handed where it lies in the stream link's buffer, none copied"
        );
        assert!(
            reads <= PUTS / 4,
            "{reads} reads for {PUTS} puts of one batch: a few, not one a put"
        );
    });
}

/// A read whose step left a link holding input goes on with it at once, with no wait worked out
/// for it: here a second batch lies whole in the stream link's buffer behind the first. The read
/// steps the link itself (`direct`): the one step of the face takes both units, so the
/// wait, the look at the life and the pump's deadlines are paid once for the two. The listener is
/// read on the test's thread, the client handed to the world. Turned red by a read that ends after
/// the first batch while the link holds the second, or by a step that takes one batch a read
/// (`FaceRead::walk`). Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_read_goes_on_with_the_input_its_step_left_held() {
    const PUTS: usize = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |_| {});
        let received = counting(&listener, "demo/s/**");
        let peer = arrived(&sim, &listener, 1, || {
            world_client(&sim, &endpoint, 3, 0xc1)
        });
        assert_eq!(
            peer.batch_all(BatchStep::Start),
            1,
            "the client's link opens a window"
        );
        for _ in 0..PUTS {
            put(&peer, "demo/s/x", b"x");
        }
        assert_eq!(
            peer.batch_all(BatchStep::Flush),
            1,
            "the first batch is written"
        );
        for _ in 0..PUTS {
            put(&peer, "demo/s/x", b"x");
        }
        assert_eq!(
            peer.batch_all(BatchStep::Stop),
            1,
            "the second batch is written"
        );
        {
            let takes = listener.takes.pump_reads.load(Ordering::SeqCst);
            let _ = SessionDrive::read(&*listener, false);
            assert_eq!(
                received.load(Ordering::SeqCst),
                2 * PUTS,
                "the one read hands out both batches, the one held behind the first too"
            );
            assert_eq!(
                listener.takes.pump_reads.load(Ordering::SeqCst) - takes,
                2,
                "each batch a unit, both in the one step"
            );
        }
    });
}

/// Links that never run dry hold no connection off their session's port: every read finds input
/// held (`Takes::input_held`, as a stream's does that brings more than each read takes) and waits for
/// nothing, and a wait alone tells of a connection, so a read looks once the reads before it may
/// have taken 1,024 units (`UNLOOKED_UNITS`), each as many as a run of a walk takes (`RUN_UNITS`).
/// The peer that dialled is answered soon after, judged in reads and not in time. The CONTROL is
/// that every pass of those reads found input held. Turned red by a read whose wait held input always
/// makes none (`Session::seat_wait`), and by one that looks at every read. Run under each seed of
/// `SEEDS`.
#[test]
fn links_that_never_run_dry_hold_no_connection_off_their_port() {
    // The read that looks, and as many after it as the handshake's first answer waits for at most:
    // the face's session made, its peer's first message read, and one to spare.
    const LOOKS: usize = 1024 / 32;
    const READS: usize = LOOKS + 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |_| {});
        let held = || listener.takes.held_input_reads.load(Ordering::SeqCst);
        listener.takes.input_held.store(true, Ordering::SeqCst);
        let dialled = raw_dial(&endpoint, 4);
        assert!(matches!(dialled.write(&init_syn(0xc2)), Ok(9)));
        let passes = || listener.takes.passes_ended.load(Ordering::SeqCst);
        let before = (held(), passes());
        let mut reads = 0;
        while waiting(&dialled) == 0 {
            assert!(
                reads < READS,
                "the port was not looked at within {READS} reads (seed {seed:#x})"
            );
            let _ = SessionDrive::read(&*listener, false);
            reads += 1;
        }
        assert!(
            reads >= LOOKS,
            "a look before its units went by: {reads} reads (seed {seed:#x})"
        );
        // A read that took input makes one more pass at least (`Session::read_what_is_there`).
        assert!(passes() - before.1 >= reads, "seed {seed:#x}");
        assert_eq!(
            held() - before.0,
            passes() - before.1,
            "CONTROL: a pass found no input held (seed {seed:#x})"
        );
    });
}

/// What each pass of the reads of a listener with three client faces hands out, in the order it hands
/// it: the client of each run of puts, a run a step of the client's face. The listener shares
/// `pool` receive buffers among its faces where the build lends its links their buffers
/// (`LINKS_SHARE_POOLS`). Each client writes [`TURN_PUTS`] puts before the listener reads, more
/// than one step of its face takes, so every face holds input until its last put is read; the
/// listener is read on the test's thread. Each client's puts are checked handed once, in order.
/// `backlog` says what each put weighs and what handing one costs.
fn passes_of_three_faces(seed: u64, pool: usize, backlog: Backlog) -> Vec<Vec<u8>> {
    const CLIENTS: u8 = 3;
    let sim = Sim::new(seed);
    let (listener, endpoint) = world_reader(&sim, |config| {
        config.max_faces = usize::from(CLIENTS);
        if let Some(batch) = backlog.batch {
            config.batch_size = batch;
        }
        config.limits = super::entity_tables::lowered(|limits| limits.select_rx_pool_buffers(pool));
    });
    // Each put with the pass that handed it, which a read of what is there makes several of.
    type Handed = Vec<(usize, Vec<u8>)>;
    let heard: Arc<wz_host_sync::Mutex<Handed>> = Arc::default();
    let (into, hears) = (heard.clone(), EngineHold::downgrade(&listener));
    let clock = sim.clock();
    listener
        .declare_entity_on_wire(
            "demo/f/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let listener = hears.upgrade().expect("the listener stands");
                    let pass = listener.takes.passes_ended.load(Ordering::SeqCst);
                    into.lock().push((pass, sample.payload.to_vec()));
                    clock.advance_ms(backlog.cost_ms);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    let clients: Vec<HandedSession> = (0..CLIENTS)
        .map(|at| {
            arrived(&sim, &listener, usize::from(at) + 1, || {
                world_client(&sim, &endpoint, 3 + at, 0xc1 + at)
            })
        })
        .collect();
    for seq in 0..TURN_PUTS {
        for (at, client) in (0u8..).zip(&clients) {
            let mut payload = vec![b'.'; backlog.payload];
            payload[0] = at;
            payload[1] = seq;
            put(client, "demo/f/x", &payload);
        }
    }
    let all = usize::from(TURN_PUTS) * usize::from(CLIENTS);
    let mut reads = 0;
    while heard.lock().len() < all {
        let so_far = heard.lock().len();
        assert!(
            reads < all,
            "every put within as many reads as puts (pool {pool}, seed {seed:#x}): {so_far}"
        );
        let _ = SessionDrive::read(&*listener, false);
        reads += 1;
    }
    let heard = heard.lock();
    // From the first pass that handed a put to the last, one that handed none among them.
    let (first, last) = (heard[0].0, heard[all - 1].0);
    let passes: Vec<Vec<u8>> = (first..=last)
        .map(|pass| {
            let of_it = heard.iter().filter(|(at, _)| *at == pass);
            let mut runs: Vec<u8> = of_it.map(|(_, payload)| payload[0]).collect();
            runs.dedup();
            runs
        })
        .collect();
    let heard: Vec<&Vec<u8>> = heard.iter().map(|(_, payload)| payload).collect();
    for at in 0..CLIENTS {
        let seqs: Vec<u8> = heard
            .iter()
            .filter(|payload| payload[0] == at)
            .map(|payload| payload[1])
            .collect();
        assert_eq!(
            seqs,
            (0..TURN_PUTS).collect::<Vec<u8>>(),
            "client {at}'s puts each handed once, in order (pool {pool}, seed {seed:#x})"
        );
    }
    passes
}

/// The puts each client of [`passes_of_three_faces`] writes.
const TURN_PUTS: u8 = 48;

/// What the clients of [`passes_of_three_faces`] write, and what its listener's callback takes.
#[derive(Clone, Copy)]
struct Backlog {
    /// The bytes of each put: the client and the put's place in its order lead them.
    payload: usize,
    /// The batch the listener advertises; the default's where none is stated.
    batch: Option<u16>,
    /// How far the session's clock goes on in each callback.
    cost_ms: u64,
}

impl Backlog {
    /// Each put a batch small enough that a receive buffer read to its end holds more of them than
    /// one run of a face's walk takes (`RUN_UNITS` of `wz_session_core::face_read::walk`), so a run
    /// ends at its bound with the rest of its buffer held, and the face keeps that buffer into the
    /// next read. A callback takes no time.
    const SMALL: Self = Self {
        payload: 2,
        batch: None,
        cost_ms: 0,
    };
}

/// The passes, of those [`passes_of_three_faces`] recorded, in which client `at` still had puts
/// waiting when the pass began and was handed none.
fn passed_over(passes: &[Vec<u8>], at: u8) -> Vec<usize> {
    let last = passes
        .iter()
        .rposition(|runs| runs.contains(&at))
        .unwrap_or_default();
    (0..last)
        .filter(|&pass| !passes[pass].contains(&at))
        .collect()
}

/// A listener's read steps each face whose link holds input in its turn, whatever the others hold:
/// with a receive buffer for each face, every pass of a read steps every face that holds input, once, so
/// no client's puts wait on another client's; with a pool of buffers fewer than the faces, a face that
/// finds the pool empty in one pass is stepped in the next. A face's run ends at its bound
/// (`FaceRx::RUN`) with the rest of its buffer held, which the face keeps into the next pass;
/// that pass's run hands the rest, reads no further than the end of the batch it holds part of
/// (`StreamFlow::room_end`) and gives the buffer back. What each link holds is known here, so the
/// turns are judged in passes, not in time. The CONTROL is each face stepped in more than one pass,
/// each backlog more than a run takes, and, where the links share the pool, a face passed over for
/// want of a buffer, which only a buffer kept past a run's bound brings: the puts are small, so a
/// buffer holds more of them than a run takes. Turned red by a pass that steps one face twice or
/// passes over a face that holds input (`Session::pump`), or by a run with no bound, which
/// spends its buffer and gives it back, so no face waits for the pool. Run under each seed of
/// `SEEDS`.
#[test]
fn a_listeners_read_steps_each_face_that_holds_input_in_its_turn() {
    each_seed(|seed| {
        let own = passes_of_three_faces(seed, 3, Backlog::SMALL);
        for at in 0..3 {
            assert!(
                own.iter().filter(|runs| runs.contains(&at)).count() > 1,
                "CONTROL: client {at}'s puts take more than one pass: {own:?} (seed {seed:#x})"
            );
            assert_eq!(
                passed_over(&own, at),
                Vec::<usize>::new(),
                "a pass passed client {at} over with a buffer for each face: {own:?} \
                 (seed {seed:#x})"
            );
        }
        for (pass, runs) in own.iter().enumerate() {
            let mut stepped = runs.clone();
            stepped.sort_unstable();
            stepped.dedup();
            assert_eq!(
                stepped.len(),
                runs.len(),
                "pass {pass} stepped a face twice: {own:?} (seed {seed:#x})"
            );
        }
        let pooled = passes_of_three_faces(seed, 2, Backlog::SMALL);
        let mut contended = false;
        for at in 0..3 {
            let over = passed_over(&pooled, at);
            contended |= !over.is_empty();
            assert!(
                over.windows(2).all(|two| two[1] != two[0] + 1),
                "client {at} passed over in two passes in a row with a pool of two: {pooled:?} \
                 (seed {seed:#x})"
            );
        }
        assert_eq!(
            contended,
            crate::arena::LINKS_SHARE_POOLS,
            "CONTROL: a face waits for the pool where the links share one: {pooled:?} \
             (seed {seed:#x})"
        );
    });
}

/// A face that finds the pool dry is read once a face that holds a buffer has handed what it holds,
/// however long their peers go on sending: a face gives its buffer back spent, and the face that
/// waits takes it, where the one that gave it back would take it again in the same walk and keep
/// the waiting peer's sends out for as long as its own peer sends. Each backlog is several buffers
/// long, and a buffer of [`BATCH`] holds fewer puts than a run takes, so each buffer is read to its
/// end. With a callback that takes time a walk hands one put, and with one that takes none a walk
/// runs on. The wait is judged in passes, each of which hands a put at least of every face that
/// holds a buffer. CONTROL: with a buffer for each face none waits. Turned red by a link that reads
/// on into the buffer it just gave back while another waits for one
/// (`StreamFlow::unit_after_read`). Run under each seed of `SEEDS`.
#[test]
fn a_face_that_waits_for_a_buffer_is_read_once_one_is_spent() {
    const BATCH: u16 = 512;
    const PAYLOAD: usize = 64;
    // The puts a buffer can hold, and the one its end cuts, which is read to its own end.
    const SPENT_IN: usize = crate::arena::LINK_RX_BATCHES * BATCH as usize / PAYLOAD + 1;
    const _: () = assert!(3 * SPENT_IN <= TURN_PUTS as usize, "a backlog of buffers");
    /// The most passes in a row a face that still had puts waiting was handed none in.
    fn longest_wait(passes: &[Vec<u8>], at: u8) -> usize {
        let over = passed_over(passes, at);
        over.chunk_by(|one, next| next - one == 1)
            .map(<[usize]>::len)
            .max()
            .unwrap_or(0)
    }
    each_seed(|seed| {
        for cost_ms in [1, 0] {
            let backlog = Backlog {
                payload: PAYLOAD,
                batch: Some(BATCH),
                cost_ms,
            };
            let own = passes_of_three_faces(seed, 3, backlog);
            let pooled = passes_of_three_faces(seed, 2, backlog);
            for at in 0..3 {
                assert_eq!(
                    longest_wait(&own, at),
                    0,
                    "CONTROL: client {at} waits with a buffer for each face: {own:?} \
                     (a callback of {cost_ms} ms, seed {seed:#x})"
                );
                let waited = longest_wait(&pooled, at);
                assert!(
                    waited <= SPENT_IN,
                    "client {at} waited {waited} passes in a row for a buffer spent in {SPENT_IN}: \
                     {pooled:?} (a callback of {cost_ms} ms, seed {seed:#x})"
                );
            }
        }
    });
}

/// A listener that dials nothing holds no row before a client dials in, so its read walks none and
/// turns no face; once it holds a client, its first row is the client's and the read reads that
/// face alone, turned whole or stepped with no look. The session's own bookkeeping is its own
/// entry's (`Session::end_pass`), not a face's look. The listener is read on the test's thread, the
/// client handed to the world. CONTROL: the read after the client came walks its row. Turned red by
/// an open that takes a place or makes a row for a dial role that dials nothing
/// (`direct::with_dial_row`, `Engine::open`'s take of the first place). Run under each seed of
/// `SEEDS`.
#[test]
fn a_listener_that_dials_nothing_reads_its_clients_face_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |config| config.asks.zid = config_zid(0xa2));
        let passes = |engine: &IpEngine| engine.takes.face_passes.load(Ordering::SeqCst);
        let reads = |engine: &IpEngine| {
            let turned = engine.takes.face_turns.load(Ordering::SeqCst);
            turned.saturating_add(engine.takes.quiet_steps.load(Ordering::SeqCst))
        };
        // A read that found nothing ends at its wait, so each read here finds input held.
        let read = || {
            listener.takes.input_held.store(true, Ordering::SeqCst);
            let _ = SessionDrive::read(&*listener, false);
            listener.takes.input_held.store(false, Ordering::SeqCst);
        };
        assert_eq!(listener.direct_faces().1, 0, "no row before a client");
        let before = (passes(&listener), reads(&listener));
        read();
        assert_eq!(
            (passes(&listener), reads(&listener)),
            before,
            "with no client the read walks no row and reads no face"
        );
        let _peer = arrived(&sim, &listener, 1, || {
            world_client(&sim, &endpoint, 3, 0xc2)
        });
        assert_eq!(listener.direct_faces().1, 1, "the client's row alone");
        assert_eq!(
            listener.face_phase(0),
            Some(wz_session_core::link_life::LinkPhase::Up),
            "the first client's face holds the first place"
        );
        let (walked, before) = (passes(&listener), reads(&listener));
        read();
        assert!(
            passes(&listener) > walked,
            "CONTROL: the read walked the client's row"
        );
        assert_eq!(
            reads(&listener) - before,
            1,
            "the client's face alone is read, turned or stepped with no look"
        );
    });
}

/// A listener's reads of a client's puts, each found by the read's wait and read by the face's
/// step with no look, run no turn of the session's own for the wait: what the wait found is marked
/// where its readers read it (`Session::mark_found`), and the session's entry is served where it
/// came alone, a port or the scouting group's input found, and the session's clock stands. CONTROL:
/// every put heard. Turned red by a pass that runs the session's turn for a wait that found only a
/// face's input (`Session::end_pass`), which takes the session's lock once a read. Run under each
/// seed of `SEEDS`.
#[cfg(all(feature = "threads", feature = "push"))]
#[test]
fn a_read_whose_wait_no_look_told_runs_no_session_turn_for_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |_| {});
        let client = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the client's face", || listener.faces_up() == 1);
        let heard = hearing(&listener, "demo/quiet/**");
        sim.turns_to_rest();
        let turns = listener.takes.session_turns.load(Ordering::SeqCst);
        for n in 1..=4 {
            put(&client, "demo/quiet/put", b"quiet");
            sim.turns_until("the put heard", || heard.lock().unwrap().len() == n);
        }
        assert_eq!(heard.lock().unwrap().len(), 4, "CONTROL: every put heard");
        assert_eq!(
            listener.takes.session_turns.load(Ordering::SeqCst) - turns,
            0,
            "no turn of the session's for a wait no look told (seed {seed:#x})"
        );
    });
}

/// A listener's read walks its face table up to the last row that holds a face and no further:
/// with no client none, with one the client's, whatever rows the table keeps for faces to come. A
/// second client moves the bound to its row, and the bound comes back as each client's
/// face goes. Turned red by walks of every row of the table (`PumpRows::walked`), or a bound
/// that a face's going leaves where it was (`PumpRows::hold_face`). Run under each seed of
/// `SEEDS`, every session handed to the world.
#[test]
fn a_listeners_walk_ends_at_its_last_held_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| config.max_faces = 3);
        assert_eq!(listener.walked_rows(), 0, "with no client, no row");
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the first face", || listener.faces_up() == 1);
        assert!(
            listener.direct_faces().0 >= 3,
            "CONTROL: the table keeps a row for each face it admits"
        );
        assert_eq!(listener.walked_rows(), 1, "the first client's row");
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the second face", || listener.faces_up() == 2);
        assert_eq!(
            listener.walked_rows(),
            2,
            "the bound moves to the second client's row"
        );
        drop(second);
        sim.turns_until("the second client's face to go", || {
            listener.walked_rows() == 1
        });
        drop(first);
        sim.turns_until("the first client's face to go", || {
            listener.walked_rows() == 0
        });
    });
}

/// An operation of a listener holds no face's send place across its sends: each face is reached
/// by a try of its own place, one at a time, which finds it free, and no place is held after.
/// With two clients, neither face is reached through a held wire, both places are free inside
/// the operation, and none is held after it. Turned red by an operation that takes a face's place
/// before the session's lock (`Session::live_on_link` holding every face, or a decision into a
/// plan holding a row's place), which a send then reaches through its held wire and a try finds
/// held. Run under each seed of `SEEDS`, every session handed to the world, so nothing but the
/// operation could hold a place while it runs and after.
// Each face's place a lock of its own: the one-lock form holds the session's lock alone.
#[cfg(wz_face_places)]
#[test]
fn an_operation_holds_no_face_place_and_tries_each_as_it_sends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| config.max_faces = 2);
        let _first = world_client(&sim, &endpoint, 3, 0xc1);
        let _second = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("both faces", || listener.faces_up() == 2);
        assert_eq!(
            listener.faces_reached_by_an_operation(),
            (0, 2),
            "each face that is up is reached by a try of its own place"
        );
        assert_eq!(
            listener.places_held_by_an_operation(),
            (0, 2),
            "each face whose place holds a link is free inside the operation"
        );
        assert_eq!(
            listener.places_held_now(),
            0,
            "no place is held after the operation"
        );
    });
}

/// A put of a listener with two clients takes the session once, to answer it and read the faces
/// it goes to, and sends each face its leg with that face's send place alone held
/// (`Session::put_on_faces`), and again only to count a leg it dropped on that face's link: a
/// droppable put whose wait for its turn on one face's place is spent while another sender holds it
/// is dropped on that face alone, the listener opened under `held-publish-drop = held-faces`, and
/// the other face is sent it once; its caller is answered as sent, so a caller that sends again on a
/// failure hands that face no second copy. With the place free, a blocking put takes the session once too and reaches each face once. The
/// place is held by the test's own thread, as a send holds it, and the put is made inside that hold
/// barred from a wait on a face (`NoFaceWait`), so a leg that waited for the held place panics
/// rather than hangs. Turned red by a put that takes the session for each face's leg, by a
/// droppable leg that waits for a held place, by a leg sent to the held face or to no face, or by
/// a drop told though the other face took the put (`SendWait::answer`). Run under each seed of
/// `SEEDS`, every session handed to the world.
#[cfg(all(
    feature = "push",
    all(debug_assertions, feature = "std", wz_face_places),
    not(wz_lays_puts)
))]
#[test]
fn a_listeners_put_takes_the_session_once_and_is_dropped_on_a_held_face_alone() {
    use wz_session_core::policy::HeldPublishDrop;
    use wz_session_core::session_init_params::HeldDrop;

    assert_eq!(
        client_config().tx_queue.held_drop,
        HeldDrop::DropAtOnce,
        "CONTROL: the tests' sessions drop at once"
    );
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) =
            two_face_listener_dropping(&sim, HeldPublishDrop::HeldFaces, no_wait_for_a_turn);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let heard = [
            counting(&first, "demo/held/**"),
            counting(&second, "demo/held/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        // What each client heard, the fewer first: which client the first place holds is
        // the world's to pick.
        let heard_each = || {
            let mut each: Vec<usize> = heard.iter().map(|n| n.load(Ordering::SeqCst)).collect();
            each.sort_unstable();
            each
        };
        let publish = |congestion| {
            listener.publish_on_wire_all(
                "demo/held/x",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(congestion),
            )
        };
        let takes = || listener.takes.core.load(Ordering::SeqCst);

        let before = takes();
        let dropped = listener
            .holding_the_send_place_of(0, || publish(CongestionControl::Drop))
            .expect("a client's face holds its link at the first place");
        assert_eq!(
            takes() - before,
            1 + usize::from(cfg!(feature = "link-facts")),
            "one take for the put, whatever its faces, and one to count its loss on the held one"
        );
        assert_eq!(
            dropped,
            Ok(0),
            "dropped on the held face alone, and answered as sent: the other face took it"
        );
        sim.turns_until("the other client to hear the put", || {
            heard_each() == [0, 1]
        });
        sim.turns_to_rest();
        assert_eq!(heard_each(), [0, 1], "the held face was sent nothing");

        let before = takes();
        assert!(
            publish(CongestionControl::Block).is_ok(),
            "a blocking put is sent"
        );
        assert_eq!(takes() - before, 1, "one take for a blocking put too");
        sim.turns_until("both clients to hear it", || heard_each() == [1, 2]);
        sim.turns_to_rest();
        assert_eq!(heard_each(), [1, 2], "each face was sent it once");
    });
}

/// No wait of a droppable put for its turn on a held place: it finds one held and is dropped there.
#[cfg(all(
    feature = "push",
    all(debug_assertions, feature = "std", wz_face_places),
    any(
        not(wz_lays_puts),
        feature = "link-facts",
        feature = "admission-retry",
        all(feature = "shared-key-ids", not(feature = "host-sys"))
    )
))]
fn no_wait_for_a_turn(config: &mut crate::tests::Stated) {
    config.tx_queue.wait_before_drop_us = 0;
}

/// A listener opened under `held-publish-drop = drop`, with room for two faces and what `tune`
/// states, handed to the world.
#[cfg(all(
    feature = "push",
    all(debug_assertions, feature = "std", wz_face_places)
))]
fn two_face_listener_dropping(
    sim: &Sim,
    drop: wz_session_core::policy::HeldPublishDrop,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> (HandedSession, String) {
    let (engine, endpoint) = world_listener_under(
        sim,
        SESSION_HOST,
        |config| {
            config.max_faces = 2;
            tune(config);
        },
        |config| {
            let mut policy = crate::engine::resolve_policy(config);
            policy
                .select_held_publish_drop(drop)
                .expect("the test build's domain holds every value");
            policy
        },
    );
    (sim.hand(engine), endpoint)
}

/// Under `held-publish-drop = every-face` a droppable put of a listener with two clients whose
/// wait for its turn on the first face it reaches is spent while another sender holds that face's
/// place is dropped on every face, and its caller is told: the first leg of the walk ends it
/// (`Session::send_on_place`). With the place free a blocking put reaches each face once. The
/// place is held by the test's own thread, as a send holds it, the put made inside that hold
/// barred from a wait on a face (`NoFaceWait`). Turned red by the other face sent the put past
/// the drop on the first, or a drop answered as sent.
/// Run under each seed of `SEEDS`, every session handed to the world.
#[cfg(all(
    feature = "push",
    all(debug_assertions, feature = "std", wz_face_places, wz_drops_whole),
    not(wz_lays_puts)
))]
#[test]
fn under_every_face_a_listeners_put_spent_on_its_first_face_reaches_no_face() {
    use wz_session_core::policy::HeldPublishDrop;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) =
            two_face_listener_dropping(&sim, HeldPublishDrop::EveryFace, no_wait_for_a_turn);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let heard = [
            counting(&first, "demo/whole/**"),
            counting(&second, "demo/whole/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let heard_each =
            || -> Vec<usize> { heard.iter().map(|n| n.load(Ordering::SeqCst)).collect() };
        let publish = |congestion| {
            listener.publish_on_wire_all(
                "demo/whole/x",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(congestion),
            )
        };
        let dropped = listener
            .holding_the_send_place_of(0, || publish(CongestionControl::Drop))
            .expect("a client's face holds its link at the first place");
        assert_eq!(
            dropped,
            Err(wz_capi_port::FanoutError::HeldConduit),
            "dropped on every face, and told"
        );
        sim.turns_to_rest();
        assert_eq!(heard_each(), [0, 0], "no face was sent it");
        assert!(
            publish(CongestionControl::Block).is_ok(),
            "a blocking put is sent"
        );
        sim.turns_until("both clients to hear it", || heard_each() == [1, 1]);
    });
}

/// Under `held-publish-drop = every-face` a droppable put takes the send place of each face it is
/// sent on once, as a blocking put does: the judgement of its faces together reads whether a send
/// waits for room (`Session::dropped_before_any`) and takes no place. A put whose links had room
/// reads nothing of what they kept of its chain (`Session::kept_before`). Turned red by a
/// judgement that takes a face's place its leg is not sent under, or by a first pass that reads a
/// chain no link can have kept. Run under each seed of `SEEDS`, every session handed to the world.
#[cfg(all(
    feature = "push",
    all(debug_assertions, feature = "std", wz_face_places, wz_drops_whole)
))]
#[test]
fn under_every_face_a_put_takes_each_faces_place_once() {
    use wz_session_core::policy::HeldPublishDrop;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) =
            two_face_listener_dropping(&sim, HeldPublishDrop::EveryFace, |_| {});
        let mut heard = Vec::new();
        // What a put takes of the faces' places, and the chains it reads.
        let cost = |congestion| {
            let takes = &listener.takes;
            let read = || {
                (
                    takes.place_tries.load(Ordering::SeqCst),
                    takes.chain_reads.load(Ordering::SeqCst),
                )
            };
            let before = read();
            let sent = listener.publish_on_wire_all(
                "demo/once/x",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(congestion),
            );
            let after = read();
            assert_eq!(sent, Ok(0), "the put is sent");
            (after.0 - before.0, after.1 - before.1)
        };
        let mut clients = Vec::new();
        for (faces, node, tag) in [(1, 3, 0xc1), (2, 4, 0xc2)] {
            let client = world_client(&sim, &endpoint, node, tag);
            heard.push(counting(&client, "demo/once/**"));
            clients.push(client);
            sim.turns_until("the face", || listener.faces_up() == faces);
            sim.turns_to_rest();
            assert_eq!(
                cost(CongestionControl::Block),
                (faces, 0),
                "CONTROL: a blocking put takes each place once, with {faces} up"
            );
            assert_eq!(
                cost(CongestionControl::Drop),
                (faces, 0),
                "a droppable put takes each place once too, with {faces} up"
            );
            sim.turns_to_rest();
        }
        let heard: Vec<usize> = heard.iter().map(|n| n.load(Ordering::SeqCst)).collect();
        assert_eq!(heard, [4, 2], "each put reached each face up once");
    });
}

/// Under `held-publish-drop = every-face` a droppable put of a listener with two clients that
/// found every face free when it judged them is sent to both, and a face whose send place another
/// sender takes after that judgement, before the put is sent there, is waited for and not dropped:
/// no face is sent the put while another drops it. Another thread takes the place where the
/// judgement ends (`Takes::judged_whole`) and holds it until the put's walk of the faces reached
/// that face (`Takes::place_tries`), so the send meets it held: the second face of the walk, as
/// the first is judged by the try its leg is sent under. CONTROL: that thread held the
/// place. Turned red by a send after the judgement that tries a
/// face's place and drops the put on the held one (`Session::legs_unheld`). Run under each seed
/// of `SEEDS`, every session handed to the world.
#[cfg(all(
    feature = "push",
    all(debug_assertions, feature = "std", wz_face_places, wz_drops_whole)
))]
#[test]
fn under_every_face_a_place_taken_after_the_judgement_is_waited_for() {
    use std::sync::mpsc::channel;
    use wz_session_core::policy::HeldPublishDrop;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) =
            two_face_listener_dropping(&sim, HeldPublishDrop::EveryFace, |_| {});
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let heard = [
            counting(&first, "demo/whole/**"),
            counting(&second, "demo/whole/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let heard_each =
            || -> Vec<usize> { heard.iter().map(|n| n.load(Ordering::SeqCst)).collect() };
        let session: &IpEngine = &listener;
        let (take, takes) = channel::<()>();
        let (held, holds) = channel::<()>();
        session.takes.judged_whole.set(Box::new(move || {
            let _ = take.send(());
            let _ = holds.recv();
        }));
        let (answer, holder) = std::thread::scope(|scope| {
            let holder = scope.spawn(move || {
                takes.recv().ok()?;
                // Read while the put waits at its judgement's end for the place to be held, so the
                // walk after it moves the count at the face it walks first, then at the held one.
                let tried = session.takes.place_tries.load(Ordering::SeqCst);
                session.holding_the_send_place_of(1, || {
                    let _ = held.send(());
                    while session.takes.place_tries.load(Ordering::SeqCst) < tried + 2 {
                        std::thread::yield_now();
                    }
                })
            });
            let answer = session.publish_on_wire_all(
                "demo/whole/x",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop),
            );
            // A judgement that never ran lets the holder go, untaken.
            drop(session.takes.judged_whole.take());
            (answer, holder.join().expect("the holder"))
        });
        assert!(
            holder.is_some(),
            "CONTROL: another thread held a face's place as the put was sent"
        );
        assert!(answer.is_ok(), "sent to every face: {answer:?}");
        sim.turns_until("both clients to hear the put", || heard_each() == [1, 1]);
        sim.turns_to_rest();
        assert_eq!(heard_each(), [1, 1], "each face was sent it once");
    });
}

/// A link taken while a send still holds the parts of the last link of the one row the listener
/// has room for is refused, as one past `max_faces` is: a row whose last link's parts are held is
/// not a free place, the read waits for no send, and a face never waits for one
/// (`Session::row_for`). The client whose face holds the row goes, the test's thread taking the row's
/// place between the read's step of that end and its look at it (`hold_the_ended_look`), and a
/// connection made while the place is held is closed, its row passed over, no face up; the reads,
/// on a thread of their own, return while the place is held. Once the place is let go of,
/// the next client's link is taken into that row and its face comes up. The order of the locks
/// bars a read inside a send's hold on one thread, so the reads run on a second thread, joined
/// inside the hold.
///
/// # Control
///
/// The first client's face comes up at that row with the place free.
///
/// Turned red by a taking that waits for the held place (the read's thread never returns while it
/// is held), one that writes the link in a row whose last link's parts are held (no row passed
/// over, or a face up while it is held), one that keeps the connection it has no row for (the
/// connection never closed), or a row never given again once its parts went (no face up after the
/// let go). Run under each seed of `SEEDS`, the listener read on the test's own thread.
#[cfg(all(debug_assertions, feature = "std", wz_face_places, wz_place_waits))]
#[test]
fn a_link_taken_while_its_only_row_holds_the_last_links_parts_is_refused_and_the_row_takes_the_next(
) {
    /// The reads the read's thread makes at most to reach what it waits for.
    const READS: usize = 4_096;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |config| config.max_faces = 1);
        let at: SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let first = sim.tcp_stand_in_dialling(host(3), at, 0xc1, WhatAmI::Client);
        sim.reads_until(&listener, "CONTROL: the first client's face", || {
            listener.faces_up() == 1
        });

        let passed = listener.takes.rows_passed_over.load(Ordering::SeqCst);
        // The read's thread is handed the session by reference.
        let session: &IpEngine = &listener;
        let reads_until = |done: &(dyn Fn() -> bool + Sync)| {
            for _ in 0..READS {
                if done() {
                    break;
                }
                let _ = SessionDrive::read(session, false);
            }
        };
        // Dialled once the held face went, and read on the read's thread, which outlives the hold.
        let refused = std::sync::OnceLock::new();
        std::thread::scope(|scope| {
            let look = hold_the_ended_look(&session.takes);
            first.send(super::Command::Close);
            let going = scope.spawn(|| reads_until(&|| session.faces_up() == 0));
            look.ended();
            let held = listener.holding_the_send_place_of(0, || {
                look.goes_on();
                going
                    .join()
                    .expect("the read's thread returns while the place is held");
                assert_eq!(listener.faces_up(), 0, "the held face went");
                let refused = refused.get_or_init(|| raw_dial(&endpoint, 4));
                scope
                    .spawn(|| reads_until(&|| closed_by_peer(refused)))
                    .join()
                    .expect("the read's thread returns while the place is held");
                assert!(
                    closed_by_peer(refused),
                    "the connection the listener has no row for is closed"
                );
                assert!(
                    listener.takes.rows_passed_over.load(Ordering::SeqCst) > passed,
                    "the row holding the last link's parts passed over"
                );
                // The send that holds the place takes the session's lock here, as a send may.
                assert_eq!(listener.faces_up(), 0, "no face up while the place is held");
            });
            held.expect("the first client's face holds its link at the first place");
        });
        let second = sim.tcp_stand_in_dialling(host(5), at, 0xc2, WhatAmI::Client);
        sim.reads_until(&listener, "the next client's face at the row", || {
            listener.faces_up() == 1
                && listener.face_phase(0) == Some(wz_session_core::link_life::LinkPhase::Up)
        });
        drop(second);
    });
}

/// A link taken while a send still holds the parts of the last link of the first free row is
/// taken into the next free row, at once: the held row is passed over, as it is not a free place
/// yet (`Session::row_for`), and the read waits for no send. The client whose face holds the first
/// row goes, the test's thread taking that row's place between the read's step of that end and its
/// look at it (`hold_the_ended_look`); the next client's link is taken at the second row while the
/// place is still held, the reads on a thread of their own, and its face comes up.
///
/// # Control
///
/// The first client's face comes up at the first row with the place free.
///
/// Turned red by a taking that waits for the held place (the read's thread never returns while it
/// is held), one that writes the link in the held row (no row passed over, or the face at the first
/// row), or one that refuses the link though a row is free (no link taken while the place is held).
/// Run under each seed of `SEEDS`, the listener read on the test's own thread.
#[cfg(all(debug_assertions, feature = "std", wz_face_places, wz_place_waits))]
#[test]
fn a_link_taken_while_the_first_free_row_holds_the_last_links_parts_takes_the_next_row() {
    /// The reads the read's thread makes at most to reach what it waits for.
    const READS: usize = 4_096;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |config| config.max_faces = 2);
        let at: SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let first = sim.tcp_stand_in_dialling(host(3), at, 0xc1, WhatAmI::Client);
        sim.reads_until(&listener, "CONTROL: the first client's face", || {
            listener.faces_up() == 1
                && listener.face_phase(0) == Some(wz_session_core::link_life::LinkPhase::Up)
        });

        let passed = listener.takes.rows_passed_over.load(Ordering::SeqCst);
        // The read's thread is handed the session by reference.
        let session: &IpEngine = &listener;
        let reads_until = |done: &(dyn Fn() -> bool + Sync)| {
            for _ in 0..READS {
                if done() {
                    break;
                }
                let _ = SessionDrive::read(session, false);
            }
        };
        let second = std::thread::scope(|scope| {
            let look = hold_the_ended_look(&session.takes);
            first.send(super::Command::Close);
            let going = scope.spawn(|| reads_until(&|| session.faces_up() == 0));
            look.ended();
            let held = listener.holding_the_send_place_of(0, || {
                look.goes_on();
                going
                    .join()
                    .expect("the read's thread returns while the place is held");
                assert_eq!(listener.faces_up(), 0, "the held face went");
                let second = sim.tcp_stand_in_dialling(host(4), at, 0xc2, WhatAmI::Client);
                scope
                    .spawn(|| reads_until(&|| session.face_phase(1).is_some()))
                    .join()
                    .expect("the read's thread returns while the place is held");
                // The send that holds the place takes the session's lock here, as a send may.
                assert!(
                    listener.face_phase(1).is_some(),
                    "the next client's link taken at the second row while the first is held"
                );
                assert_eq!(listener.face_phase(0), None, "nothing at the held row");
                assert!(
                    listener.takes.rows_passed_over.load(Ordering::SeqCst) > passed,
                    "the row holding the last link's parts passed over"
                );
                second
            });
            held.expect("the first client's face holds its link at the first place")
        });
        sim.reads_until(
            &listener,
            "the next client's face up at the second row",
            || listener.face_phase(1) == Some(wz_session_core::link_life::LinkPhase::Up),
        );
        drop(second);
    });
}

/// A link taken off a port whose session is not made, its cookie key not drawn for want of
/// randomness, takes its face out again with the link closed unread (`Session::begin_handshake`):
/// no face is left of it, and the row it was given takes the next link. The listener has room for
/// one face, so a face left of the refused link would refuse the next.
///
/// # Control
///
/// With randomness to draw a first client's link is taken at that row and its face comes up.
///
/// Turned red by a refused taking that leaves its face in the table (the next client never comes
/// up), keeps its link (the refused connection is never closed), or leaves its row held for the
/// walk (`PumpRows::hold_face` not told the row went: the walk reaches a row that holds none). Run
/// under each seed of `SEEDS`, the listener read on the test's own thread.
#[cfg(feature = "accept-cookie")]
#[test]
fn a_taken_link_whose_session_is_not_made_leaves_no_face_and_its_row_takes_the_next() {
    use std::sync::atomic::AtomicBool;
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};

    /// The seed's randomness until the test runs it dry.
    struct RunsDry {
        dry: Arc<AtomicBool>,
        words: super::sim::SeededEntropy,
    }

    impl EntropySource for RunsDry {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            if self.dry.load(Ordering::SeqCst) {
                return Err(EntropyUnavailable);
            }
            self.words.try_fill_bytes(buf)
        }
    }

    impl wz_session_core::entropy::EntropyHolding for RunsDry {}

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let dry = Arc::new(AtomicBool::new(false));
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                max_faces: 1,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{SESSION_HOST}:0")]);
        let policy = crate::engine::resolve_policy(&config);
        let listener = crate::Session::<_, _>::open_made_in(
            sim.ip_links::<RunsDry>(SESSION_HOST),
            sim.clock(),
            RunsDry {
                dry: dry.clone(),
                words: sim.entropy_on(SESSION_HOST),
            },
            config,
            policy,
            crate::OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .expect("the session opens");
        super::sim::opened_on(&listener, SESSION_HOST);
        let endpoint = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        let at: SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");

        let first = sim.tcp_stand_in_dialling(host(3), at, 0xc1, WhatAmI::Client);
        sim.reads_until(&listener, "CONTROL: the first client's face", || {
            listener.faces_up() == 1
        });
        first.send(super::Command::Close);
        sim.reads_until(&listener, "the first client's face to go", || {
            listener.faces_up() == 0
        });
        drop(first);

        dry.store(true, Ordering::SeqCst);
        let refused = raw_dial(&endpoint, 4);
        sim.reads_until(
            &listener,
            "the link whose session is not made to be closed",
            || closed_by_peer(&refused),
        );
        assert_eq!(listener.faces_up(), 0, "no face came up of it");
        assert_eq!(
            listener.walked_rows(),
            0,
            "the row given the refused link is walked no more"
        );

        dry.store(false, Ordering::SeqCst);
        let next = sim.tcp_stand_in_dialling(host(5), at, 0xc2, WhatAmI::Client);
        sim.reads_until(&listener, "the next client's face at the row", || {
            listener.faces_up() == 1
        });
        drop(next);
    });
}

/// A droppable put of a listener with two clients that states an admission retry, made while
/// another sender holds one face's send place, is offered to the other face, which takes it, and
/// dropped on the held face alone, the listener opened under `held-publish-drop = held-faces`; its
/// caller is answered as sent, as a put without the retry is
/// (`a_listeners_put_takes_the_session_once_and_is_dropped_on_a_held_face_alone`), since the
/// face that took it would be handed a second copy by a caller told of a failure. Turned red by a
/// face that took the retried offer the put's wait is not told of (`Session::retry_on_faces`),
/// whose drop on the held face then answers the put. The place is held by the test's own thread,
/// as a send holds it. Run under each seed of `SEEDS`, every session handed to the world.
#[cfg(all(
    debug_assertions,
    feature = "std",
    feature = "admission-retry",
    wz_face_places
))]
#[test]
#[cfg(feature = "push")]
fn a_retried_droppable_put_dropped_on_a_held_face_alone_is_answered_sent() {
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::policy::{HeldPublishDrop, PublisherAdmissionRetry};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.max_faces = 2;
                no_wait_for_a_turn(config);
            },
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_held_publish_drop(HeldPublishDrop::HeldFaces)
                    .expect("the test build's domain holds every value");
                policy
                    .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                    .expect("the test build's domain holds every value");
                policy
            },
        );
        let listener = sim.hand(listener);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let heard = [
            counting(&first, "demo/retried/**"),
            counting(&second, "demo/retried/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        // What each client heard, the fewer first: which client the first place holds is
        // the world's to pick.
        let heard_each = || {
            let mut each: Vec<usize> = heard.iter().map(|n| n.load(Ordering::SeqCst)).collect();
            each.sort_unstable();
            each
        };
        let retried = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop)
            .with_admission_retry(AdmissionRetry::new(3, 1_000).expect("a further pass"));
        let dropped = listener
            .holding_the_send_place_of(0, || {
                listener.publish_on_wire_all("demo/retried/x", &WireKey::literal(), b"v", &retried)
            })
            .expect("a client's face holds its link at the first place");
        assert_eq!(
            dropped,
            Ok(0),
            "dropped on the held face alone, and answered as sent: the other face took it"
        );
        sim.turns_until("the other client to hear the put", || {
            heard_each() == [0, 1]
        });
        sim.turns_to_rest();
        assert_eq!(heard_each(), [0, 1], "the held face was sent nothing");
    });
}

/// A put of a listener that states an admission retry and is, on each client's link, a chain
/// longer than that link's queue, which every link is refused (`FanoutError::RetriedChain`): no
/// link took it, so under `send-without-link = refuse` it is told refused and heard by nobody, and
/// under `accept` the session's own subscriber hears it, its caller told the refusal only where
/// the put keeps off the session's own subscribers. The CONTROL is a put that is one frame, which
/// every link takes. A link's queue counts in the session's own batch, whatever the batch its peer
/// asked for, so two links of one listener refuse one chain alike: a link's refusal past another
/// link that took the put is `SendWait::answer`'s, held by its own test. Turned red by a put no
/// link took that is handed on, or held back, under the other value (`Session::put_on_links`).
#[cfg(all(
    feature = "push",
    feature = "admission-retry",
    feature = "local-subscriber"
))]
#[test]
fn a_retried_put_every_link_refuses_is_handed_on_only_under_accept() {
    use wz_capi_port::FanoutError;
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::policy::{LocalSubscriber, PublisherAdmissionRetry, SendWithoutLink};
    use wz_session_core::qos::Priority;

    /// Some batches of the listener's, a chain longer than a queue of two.
    const CHAIN: [u8; 6_000] = [b'c'; 6_000];

    each_seed(|seed| {
        for answer in [SendWithoutLink::Refuse, SendWithoutLink::Accept] {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |config| {
                    config.max_faces = 2;
                    config.tx_queue.sizes = [2; Priority::NUM];
                },
                |config| {
                    let mut policy = crate::engine::resolve_policy(config);
                    policy
                        .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                        .expect("the test build's domain holds every value");
                    policy
                        .select_local_subscriber(LocalSubscriber::On)
                        .expect("the test build's domain holds every value");
                    policy
                        .select_send_without_link(answer)
                        .expect("the test build's domain holds every value");
                    policy
                },
            );
            let listener = sim.hand(listener);
            let own = counting(&listener, "demo/chain/**");
            let put = |payload: &[u8], locality| {
                let before = own.load(Ordering::SeqCst);
                let answered = listener.publish_on_wire_all(
                    "demo/chain/x",
                    &WireKey::literal(),
                    payload,
                    &PublishOptions::put()
                        .with_locality(locality)
                        .with_congestion_control(CongestionControl::Block)
                        .with_admission_retry(
                            AdmissionRetry::new(3, 1_000).expect("a further pass"),
                        ),
                );
                (answered, own.load(Ordering::SeqCst) - before)
            };
            let clients = [
                world_client(&sim, &endpoint, 3, 0xc1),
                world_client(&sim, &endpoint, 4, 0xc2),
            ];
            let heard = clients
                .each_ref()
                .map(|client| counting(client, "demo/chain/**"));
            let heard_each = || heard.each_ref().map(|n| n.load(Ordering::SeqCst));
            sim.turns_until("both faces", || listener.faces_up() == 2);
            sim.turns_to_rest();
            assert_eq!(
                put(b"one frame", Locality::Remote),
                (Ok(0), 0),
                "CONTROL: {answer:?}: every link took it"
            );
            sim.turns_until("both clients to hear it", || heard_each() == [1, 1]);
            assert_eq!(
                put(&CHAIN, Locality::Remote),
                (Err(FanoutError::RetriedChain), 0),
                "{answer:?}: no link took it, and none else may"
            );
            assert_eq!(
                put(&CHAIN, Locality::Any),
                match answer {
                    SendWithoutLink::Refuse => (Err(FanoutError::RetriedChain), 0),
                    SendWithoutLink::Accept => (Ok(1), 1),
                },
                "{answer:?}: no link took it"
            );
            sim.turns_to_rest();
            assert_eq!(
                heard_each(),
                [1, 1],
                "{answer:?}: no link was sent the chain"
            );
        }
    });
}

/// A droppable put of a listener with three clients that states an admission retry, made while
/// another sender holds one face's send place and a second client's link takes nothing more, is
/// dropped on the held face, taken by the third face on its first pass and, once the second
/// client reads again during the retry's pause, offered to the second face again and taken
/// there: the drop on the held face is that face's alone and ends no other face's retry, and the
/// put is answered as sent. The held face's client is found by a put made while the first place
/// is held (CONTROL: two clients hear it), and the second client's link is
/// filled until a put pauses (CONTROL: one does). Turned red by a drop told on one face that ends
/// the retry of a face that had no room (`Session::retry_on_faces`), which pauses for none and
/// leaves the second client without the put. The place is held by the test's own thread, as a
/// send holds it. Run under each seed of `SEEDS`, every session handed to the world.
#[cfg(all(
    debug_assertions,
    feature = "std",
    feature = "admission-retry",
    wz_face_places
))]
#[test]
#[cfg(feature = "push")]
fn a_retried_droppable_put_offers_a_face_with_no_room_again_past_a_drop_on_another() {
    use super::sim::room_again;
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::policy::PublisherAdmissionRetry;

    /// The puts at most the test makes to fill the second client's link.
    const FILLS_AT_MOST: usize = 16;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.max_faces = 3;
                // Each message written as it is sent, so a link whose room is withheld keeps
                // what it was sent and has no room once its queue is full; the session kept past
                // an expiry.
                config.tx_queue.batching = false;
                config.tx_queue.no_progress_us = None;
                config.tx_queue.expiry_keeps_session = true;
                no_wait_for_a_turn(config);
            },
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                    .expect("the test build's domain holds every value");
                policy
            },
        );
        let listener = sim.hand(listener);
        let clients: Vec<HandedSession> = (0..3u8)
            .map(|n| world_client(&sim, &endpoint, 3 + n, 0xc1 + n))
            .collect();
        let heard: Vec<Arc<AtomicUsize>> = clients
            .iter()
            .map(|client| counting(client, "demo/again/**"))
            .collect();
        sim.turns_until("three faces", || listener.faces_up() == 3);
        sim.turns_to_rest();
        let heard_each = || {
            heard
                .iter()
                .map(|n| n.load(Ordering::SeqCst))
                .collect::<Vec<usize>>()
        };
        let retried = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop)
            .with_admission_retry(AdmissionRetry::new(3, 1_000).expect("a further pass"));
        let put =
            |key: &str| listener.publish_on_wire_all(key, &WireKey::literal(), b"v", &retried);
        let pauses = || listener.takes.retry_pauses.load(Ordering::Relaxed);

        // Which client's face the first place holds is the world's to pick.
        let probe = listener
            .holding_the_send_place_of(0, || put("demo/again/probe"))
            .expect("a client's face holds its link at the first place");
        assert_eq!(
            probe,
            Ok(0),
            "CONTROL: the probe reached the faces not held"
        );
        sim.turns_until("CONTROL: two clients to hear the probe", || {
            heard_each().iter().sum::<usize>() == 2
        });
        sim.turns_to_rest();
        let held = heard_each()
            .iter()
            .position(|&n| n == 0)
            .expect("CONTROL: the held face's client heard nothing");
        let stalled = (held + 1) % 3;
        let at: SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let stalled_at = sim
            .dialled_from(host(3 + u8::try_from(stalled).expect("three clients")), at)
            .expect("the client dialled the listener");

        sim.withhold_room(stalled_at);
        let mut fills = None;
        for n in 0..FILLS_AT_MOST {
            let before = pauses();
            assert_eq!(put(&format!("demo/again/fill/{n}")), Ok(0), "fill {n}");
            if pauses() > before {
                fills = Some(n + 1);
                break;
            }
        }
        let fills = fills.expect("CONTROL: a put found the second client's link full");

        sim.beside_a_retry_pause(move || room_again(stalled_at));
        let before = pauses();
        let answer = listener
            .holding_the_send_place_of(0, || put("demo/again/x"))
            .expect("the held face's place holds its link still");
        assert_eq!(
            answer,
            Ok(0),
            "dropped on the held face alone, and answered as sent"
        );
        assert_eq!(
            pauses() - before,
            1,
            "one pause, after which the face that had no room took the put"
        );
        // The held client heard every fill and neither the probe nor the put; the second client
        // the probe, every fill but the one it had no room for, and the put; the third all.
        let mut expected = vec![fills + 2; 3];
        expected[held] = fills;
        expected[stalled] = fills + 1;
        sim.turns_until("every client to hear what it was sent", || {
            heard_each() == expected
        });
        sim.turns_to_rest();
        assert_eq!(heard_each(), expected, "each client once");
    });
}

/// What `run` answers while a thread of the test's own holds the send place of `session`'s face at
/// place `at`, as a send beside it does: no thread holds two places, so a test that asks for both held
/// holds one itself inside `run`. The place is let go of once `run` ended, an unwind among the ways,
/// so a `run` that failed fails the test and leaves no thread waiting.
#[cfg(all(
    feature = "push",
    all(debug_assertions, feature = "std", wz_face_places),
    any(feature = "link-facts", not(wz_lays_puts))
))]
fn beside_a_holder_of<U>(session: &IpEngine, at: usize, run: impl FnOnce() -> U) -> U {
    use wz_host_sync::Parker;

    struct LetsGo<'a>(&'a Parker);
    impl Drop for LetsGo<'_> {
        fn drop(&mut self) {
            self.0.unpark();
        }
    }

    let (held, over) = (Parker::new(), Parker::new());
    std::thread::scope(|scope| {
        let holder = scope.spawn(|| {
            let up = session.holding_the_send_place_of(at, || {
                held.unpark();
                over.park();
            });
            // A face with no link holds no place: the test is told of it, and not left to wait.
            held.unpark();
            up
        });
        held.park();
        let answer = {
            let _lets_go = LetsGo(&over);
            run()
        };
        holder
            .join()
            .expect("the holder returns")
            .expect("a client's face holds its link at the holder's place");
        answer
    })
}

/// A droppable put of a listener with two clients that finds a face's send place held by another sender,
/// and waits for no turn there, is laid for whoever takes the place next, whatever `held-publish-drop`
/// says: its caller is answered as sent after one take of the session, no link counts it lost, and each
/// client hears it once, the held one once the place is let go of.
/// The places are held by the test's own threads, as sends hold them, and the put is made inside the test
/// thread's hold barred from a wait on a face (`NoFaceWait`). Turned red by a put dropped at a held
/// place (`Session::face_leg`), by one laid that no thread sends (`Session::send_owed_places`), or by one
/// whose laying takes the session.
#[cfg(all(
    feature = "push",
    feature = "link-facts",
    all(debug_assertions, feature = "std", wz_face_places),
    wz_lays_puts
))]
#[test]
fn a_listeners_droppable_put_that_finds_a_face_held_is_sent_there_by_the_next_to_take_it() {
    use wz_session_core::policy::HeldPublishDrop;

    let drops = [
        HeldPublishDrop::HeldFaces,
        #[cfg(wz_drops_whole)]
        HeldPublishDrop::EveryFace,
    ];
    for (drop, both) in drops
        .iter()
        .flat_map(|drop| [(*drop, false), (*drop, true)])
    {
        each_seed(|seed| {
            let case = format!("{drop:?}, both faces held: {both}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let (listener, endpoint) = two_face_listener_dropping(&sim, drop, no_wait_for_a_turn);
            let first = world_client(&sim, &endpoint, 3, 0xc1);
            let second = world_client(&sim, &endpoint, 4, 0xc2);
            let heard = [
                counting(&first, "demo/laid/**"),
                counting(&second, "demo/laid/**"),
            ];
            sim.turns_until("both faces", || listener.faces_up() == 2);
            sim.turns_to_rest();
            let session: &IpEngine = &listener;
            // The put's answer and how often it took the session.
            let publish = || {
                let before = session.takes.core.load(Ordering::SeqCst);
                let sent = session.publish_on_wire_all(
                    "demo/laid/x",
                    &WireKey::literal(),
                    b"v",
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Drop),
                );
                (sent, session.takes.core.load(Ordering::SeqCst) - before)
            };
            let held_put = || session.holding_the_send_place_of(0, publish);
            let told = if both {
                beside_a_holder_of(session, 1, held_put)
            } else {
                held_put()
            };
            assert_eq!(told, Some((Ok(0), 1)), "{case}");
            sim.turns_to_rest();
            let heard_each = [0, 1].map(|at: usize| heard[at].load(Ordering::SeqCst));
            assert_eq!(heard_each, [1, 1], "each client once: {case}");
            let counts = wz_capi_port::SessionApi::session_link_counts(session);
            assert_eq!(counts.messages_lost_this_life, 0, "{case}");
        });
    }
}

/// A droppable put of a listener with two clients made while another sender holds both faces'
/// send places is dropped on each under `held-publish-drop = held-faces`, counted lost on each link,
/// and goes on as sent, as zenoh-pico's peer answers a put none of its peers took: neither client
/// hears it, while the CONTROL, the same put once both places are let go of, is heard by both. Turned
/// red by a peer's put told of its links' drops (`Session::past_its_drop`), or by a leg
/// sent to a held face. The places are held by the test's own threads, as sends hold them, and the
/// put is made inside the test thread's hold barred from a wait on a face (`NoFaceWait`). Run under each
/// seed of `SEEDS`, every session handed to the world.
#[cfg(all(
    feature = "push",
    all(debug_assertions, feature = "std", wz_face_places),
    not(wz_lays_puts)
))]
#[test]
fn a_listeners_droppable_put_held_on_both_faces_goes_on_and_is_heard_by_none() {
    use wz_session_core::policy::HeldPublishDrop;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) =
            two_face_listener_dropping(&sim, HeldPublishDrop::HeldFaces, no_wait_for_a_turn);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let heard = [
            counting(&first, "demo/both/**"),
            counting(&second, "demo/both/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let heard_each = || {
            heard
                .iter()
                .map(|n| n.load(Ordering::SeqCst))
                .collect::<Vec<usize>>()
        };
        let publish = || {
            listener.publish_on_wire_all(
                "demo/both/x",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop),
            )
        };
        let session: &IpEngine = &listener;
        let dropped =
            beside_a_holder_of(session, 1, || session.holding_the_send_place_of(0, publish))
                .expect("a client's face holds its link at the first place");
        assert_eq!(dropped, Ok(0), "dropped on both faces, each its link's");
        #[cfg(feature = "link-facts")]
        assert_eq!(
            wz_capi_port::SessionApi::session_link_counts(session).messages_lost_this_life,
            2,
            "lost once on each link"
        );
        sim.turns_to_rest();
        assert_eq!(heard_each(), [0, 0], "neither client heard it");

        assert!(
            publish().is_ok(),
            "CONTROL: the put with both places free is sent"
        );
        sim.turns_until("CONTROL: both clients to hear it", || {
            heard_each() == [1, 1]
        });
        sim.turns_to_rest();
        assert_eq!(heard_each(), [1, 1], "each client once");
    });
}

/// The puts at most a test of a wait on a face's room makes before one waits.
#[cfg(all(feature = "push", feature = "std", wz_send_lock))]
const FILL_AT_MOST: usize = 8;

/// What a droppable put of a listener with four clients came to, made inside the wait of a
/// blocking put for the room of the clients' links `withheld` names (by their order of dialling),
/// each of which takes nothing more until that wait: the droppable put's answer, and how many
/// times each client heard it. The listener is in the send-lock form (zenoh-pico's transmit lock
/// for every face), where the faces the blocking put waits on are the faces a droppable put is
/// dropped on (`BehindWaiters`) under the pico profile the tests' sessions open with. It opens
/// under `held-publish-drop = publish_drop`, which says whether the put is dropped on those faces
/// alone.
#[cfg(all(feature = "push", feature = "std", wz_send_lock))]
fn behind_a_wait_on(
    seed: u64,
    withheld: &[usize],
    publish_drop: wz_session_core::policy::HeldPublishDrop,
) -> (Option<Result<usize, wz_capi_port::FanoutError>>, Vec<usize>) {
    use super::sim::room_again;

    let sim = Sim::new(seed);
    let tune = |config: &mut crate::tests::Stated| {
        config.max_faces = 4;
        // Each message written as it is sent, so a link whose room is withheld owes its stream
        // and a blocking put waits on that stream's room; the session kept past an expiry.
        // A lane holds one batch, as a link of the arena does whatever its queue says, so the
        // fills find no room where a link has lanes of its own (`link-pipeline`) too.
        config.tx_queue.sizes = [1; wz_session_core::qos::Priority::NUM];
        config.tx_queue.batching = false;
        config.tx_queue.no_progress_us = None;
        config.tx_queue.expiry_keeps_session = true;
    };
    let (listener, endpoint) = world_listener_under(&sim, SESSION_HOST, tune, |config| {
        let mut policy = crate::engine::resolve_policy(config);
        policy
            .select_held_publish_drop(publish_drop)
            .expect("the build's domain holds both values");
        policy
    });
    let listener = sim.hand(listener);
    let clients: Vec<HandedSession> = (0..4u8)
        .map(|n| world_client(&sim, &endpoint, 3 + n, 0xc1 + n))
        .collect();
    let heard: Vec<Arc<AtomicUsize>> = clients
        .iter()
        .map(|client| counting(client, "demo/behind/drop"))
        .collect();
    sim.turns_until("four faces", || listener.faces_up() == 4);
    sim.turns_to_rest();
    let at: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let waited: Vec<SocketAddr> = withheld
        .iter()
        .map(|&n| {
            let last = 3 + u8::try_from(n).expect("four clients");
            sim.dialled_from(host(last), at)
                .expect("the client dialled the listener")
        })
        .collect();
    for &peer in &waited {
        sim.withhold_room(peer);
    }
    let answer = Arc::new(Mutex::new(None));
    {
        let answer = Arc::clone(&answer);
        let publisher = EngineHold::clone(listener.holder());
        sim.beside_withheld_room(move || {
            let dropped = publisher.publish_on_wire_all(
                "demo/behind/drop",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop),
            );
            *answer.lock().unwrap() = Some(dropped);
            for peer in waited {
                room_again(peer);
            }
        });
    }
    for n in 0..FILL_AT_MOST {
        let key = format!("demo/behind/fill/{n}");
        let _ = listener.publish_on_wire_all(
            &key,
            &WireKey::literal(),
            b"blocking",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        if answer.lock().unwrap().is_some() {
            break;
        }
    }
    sim.turns_to_rest();
    let dropped = answer.lock().unwrap().take();
    (
        dropped,
        heard.iter().map(|n| n.load(Ordering::SeqCst)).collect(),
    )
}

/// In the send-lock form, a droppable put made while a blocking put waits for the room of one of
/// the listener's four faces is dropped on that face alone and sent to the other three under
/// `held-publish-drop = held-faces`, each of which hears it once, and its caller is answered as
/// sent: a caller told of a failure sends again and hands those three faces a second copy. Under
/// `every-face`, zenoh-pico's value, whose peers share one transmit lock, it is dropped on every
/// face, heard by none, and its caller told (`FanoutError::HeldConduit`). Made while the blocking
/// put waits on all four faces, it is dropped on each: told under `every-face`, and answered as sent
/// under `held-faces`, where each link drops its own. In
/// a build whose sends end in their calls the blocking put waits under the one send lock, as
/// zenoh-pico's under its transmit lock, so a droppable put behind it is dropped on every face
/// under either value, and its caller told. Turned red by the put's answer read off the last
/// face's drop alone (`SendWait::answer` not asked where the put's passes end,
/// `Session::put_on_links`), by one that reads a face that took nothing as one that took the put,
/// by a put dropped on every face under `held-faces` (`wz_drops_whole`), or by a drop of every face
/// read as each link's own (`SendWait::dropped_as_one`). Run under each seed
/// of `SEEDS`, every session handed to the world.
#[cfg(all(feature = "push", all(feature = "std", wz_send_lock)))]
#[test]
fn a_droppable_put_behind_a_wait_on_one_of_four_faces_is_answered_sent() {
    use wz_capi_port::FanoutError;
    use wz_session_core::policy::HeldPublishDrop;
    use wz_session_core::session_init_params::HeldDrop;

    assert_eq!(
        client_config().tx_queue.held_drop,
        HeldDrop::DropAtOnce,
        "CONTROL: the tests' sessions drop at once"
    );
    let told = (Some(Err(FanoutError::HeldConduit)), vec![0; 4]);
    for publish_drop in [HeldPublishDrop::HeldFaces, HeldPublishDrop::EveryFace] {
        // What the put behind a wait on the first face alone, and on each, comes to under
        // `publish_drop`.
        let (one_face, each_face) =
            if cfg!(wz_in_place) || publish_drop == HeldPublishDrop::EveryFace {
                (told.clone(), told.clone())
            } else {
                ((Some(Ok(0)), vec![0, 1, 1, 1]), (Some(Ok(0)), vec![0; 4]))
            };
        each_seed(|seed| {
            assert_eq!(
                behind_a_wait_on(seed, &[0], publish_drop),
                one_face,
                "behind a wait on one face under {publish_drop:?}"
            );
            assert_eq!(
                behind_a_wait_on(seed, &[0, 1, 2, 3], publish_drop),
                each_face,
                "behind a wait on every face under {publish_drop:?}"
            );
        });
    }
}

/// A publisher's bare put its plan prepared, made while a blocking put waits for the room of every
/// face of a listener in the send-lock form, is dropped on every face as a put decided by a take
/// is: heard by no client. Where sends end in
/// their calls the waiting put holds the send lock, and the prepared put finds it held with
/// nothing kept read: it is left to the take every put makes, which reads its filter's word once
/// before it tries the lock, the order zenoh-pico's put reads its filter and tries its transmit
/// lock in, and is dropped there, its caller told (`FanoutError::HeldConduit`). Elsewhere it takes
/// the lock, reads no word (`Session::put_prepared` asks for the prepared put first) and is dropped
/// behind the waiter of each link under `held-publish-drop = held-faces`, answered as sent.
/// CONTROL: of the three bare puts before the wait the first plans, the second prepares
/// and the third is sent as prepared, each heard by every client. Turned red by a prepared put
/// that waits for the lock the blocking put holds, by one told of its links' drops, or by one that
/// reads its way before it asks for the prepared put. Run under each seed of `SEEDS`, every
/// session handed to the world.
#[cfg(all(feature = "push", feature = "std", wz_send_lock))]
#[test]
fn a_prepared_put_behind_a_wait_on_every_face_is_dropped_on_each() {
    use super::sim::room_again;
    use wz_capi_port::{FanoutError, FilteredPut, FilteredWrite};
    use wz_session_core::policy::HeldPublishDrop;

    const KEY: &str = "demo/behind/prepared";
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.max_faces = 4;
                // As `behind_a_wait_on`'s: a link whose room is withheld owes its stream and a
                // blocking put waits on that stream's room.
                config.tx_queue.sizes = [1; wz_session_core::qos::Priority::NUM];
                config.tx_queue.batching = false;
                config.tx_queue.no_progress_us = None;
                config.tx_queue.expiry_keeps_session = true;
            },
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_held_publish_drop(HeldPublishDrop::HeldFaces)
                    .expect("the test build's domain holds every value");
                policy
            },
        );
        let listener = sim.hand(engine);
        let clients: Vec<HandedSession> = (0..4u8)
            .map(|n| world_client(&sim, &endpoint, 3 + n, 0xc1 + n))
            .collect();
        let heard: Vec<Arc<AtomicUsize>> =
            clients.iter().map(|client| counting(client, KEY)).collect();
        let heard_each =
            || -> Vec<usize> { heard.iter().map(|n| n.load(Ordering::SeqCst)).collect() };
        sim.turns_until("four faces", || listener.faces_up() == 4);
        let hold = listener
            .acquire_keyexpr(KEY)
            .expect("a session with ids left declares");
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        let filter = listener
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &wire,
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        sim.turns_until("the filter to open", || {
            !listener.write_filter_active(filter)
        });
        let params = PublishOptions::put()
            .with_congestion_control(CongestionControl::Drop)
            .plain_put_params()
            .expect("a plain put");
        listener.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wire.declared(),
            )),
        );
        sim.turns_to_rest();
        let bare = FilteredWrite::Bare(
            crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
                &params,
            )),
            wz_session_core::publish_options::WriteOwn::NONE,
        );
        let prepared = || listener.takes.prepared.load(Ordering::SeqCst);
        let ways = || listener.takes.ways.load(Ordering::SeqCst);

        let ready = prepared();
        for _ in 0..3 {
            assert_eq!(
                listener.put_as_door(filter, b"v", bare),
                FilteredPut::Sent(Ok(0))
            );
        }
        assert_eq!(
            prepared() - ready,
            2,
            "CONTROL: each after the first is sent as prepared"
        );
        sim.turns_until("CONTROL: every client to hear the three", || {
            heard_each() == [3; 4]
        });
        sim.turns_to_rest();

        let at: SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let waited: Vec<SocketAddr> = (0..4u8)
            .map(|n| {
                sim.dialled_from(host(3 + n), at)
                    .expect("the client dialled the listener")
            })
            .collect();
        for &peer in &waited {
            sim.withhold_room(peer);
        }
        let (ready, read) = (prepared(), ways());
        let answer = Arc::new(Mutex::new(None));
        {
            let answer = Arc::clone(&answer);
            let publisher = EngineHold::clone(listener.holder());
            sim.beside_withheld_room(move || {
                let dropped = publisher.put_as_door(filter, b"v", bare);
                *answer.lock().unwrap() = Some(dropped);
                for peer in waited {
                    room_again(peer);
                }
            });
        }
        let mut fills = 0;
        for n in 0..FILL_AT_MOST {
            let key = format!("demo/behind/fill/{n}");
            fills += 1;
            let _ = listener.publish_on_wire_all(
                &key,
                &WireKey::literal(),
                b"blocking",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
            if answer.lock().unwrap().is_some() {
                break;
            }
        }
        sim.turns_to_rest();
        assert_eq!(
            answer.lock().unwrap().take(),
            Some(FilteredPut::Sent(if cfg!(wz_in_place) {
                Err(FanoutError::HeldConduit)
            } else {
                Ok(0)
            })),
            "dropped on every face"
        );
        assert_eq!(heard_each(), [3; 4], "heard by no client");
        assert_eq!(
            ways() - read,
            fills + usize::from(cfg!(wz_in_place)),
            "the blocking puts' ways, and the dropped put's where it finds the lock held"
        );
        assert_eq!(
            prepared() - ready,
            usize::from(!cfg!(wz_in_place)),
            "read as prepared only where it takes the lock"
        );
    });
}

/// A publisher's bare put its plan prepared, on a listener of one client and of four in the
/// send-lock form, is written to every face its take reached, each face once and marked as the
/// send's (`SendingOn`), from the head the plan kept, and every client hears it once: a lane of one
/// face read off its set once, one of four walked. CONTROL: of the three bare puts before it the
/// second and the third are sent as prepared, each heard by every client. Turned red by a prepared put's lane that
/// stops at a face before the set's last (`Session::write_lane` walking one face), sends a face
/// twice, or writes a face unmarked or from no head. Run under each seed of `SEEDS`, every session
/// handed to the world.
#[cfg(all(feature = "push", feature = "std", wz_send_lock))]
#[test]
fn a_prepared_put_is_written_to_every_face_of_its_lane_once() {
    each_seed(|seed| {
        for faces in [1u8, 4] {
            prepared_lane_of(seed, faces);
        }
    });
}

/// The run of `a_prepared_put_is_written_to_every_face_of_its_lane_once` with `faces` clients.
#[cfg(all(feature = "push", feature = "std", wz_send_lock))]
fn prepared_lane_of(seed: u64, faces: u8) {
    use wz_capi_port::{FilteredPut, FilteredWrite};

    const KEY: &str = "demo/lane/prepared";
    let every = usize::from(faces);
    let sim = Sim::new(seed);
    let (listener, endpoint) = world_listening(&sim, |config| config.max_faces = 4);
    let clients: Vec<HandedSession> = (0..faces)
        .map(|n| world_client(&sim, &endpoint, 3 + n, 0xd1 + n))
        .collect();
    let heard: Vec<Arc<AtomicUsize>> = clients.iter().map(|client| counting(client, KEY)).collect();
    let heard_each = || -> Vec<usize> { heard.iter().map(|n| n.load(Ordering::SeqCst)).collect() };
    sim.turns_until("every face", || listener.faces_up() == every);
    let hold = listener
        .acquire_keyexpr(KEY)
        .expect("a session with ids left declares");
    let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
    let filter = listener
        .declare_write_filter(
            FilterPlane::Subscribers,
            KEY,
            &wire,
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    sim.turns_until("the filter to open", || {
        !listener.write_filter_active(filter)
    });
    let params = PublishOptions::put()
        .with_congestion_control(CongestionControl::Block)
        .plain_put_params()
        .expect("a plain put");
    listener.keep_write_filter_plain(
        filter,
        Some((
            wz_session_core::publish_options::QosLevels::of_plain(&params),
            wire.declared(),
        )),
    );
    sim.turns_to_rest();
    let bare = FilteredWrite::Bare(
        crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
            &params,
        )),
        wz_session_core::publish_options::WriteOwn::NONE,
    );
    let read = |count: &AtomicUsize| count.load(Ordering::SeqCst);
    let takes = &listener.takes;

    let ready = read(&takes.prepared);
    for _ in 0..3 {
        assert_eq!(
            listener.put_as_door(filter, b"v", bare),
            FilteredPut::Sent(Ok(0))
        );
    }
    assert_eq!(
        read(&takes.prepared) - ready,
        2,
        "CONTROL: each after the first is sent as prepared, {faces} faces"
    );
    sim.turns_until("CONTROL: every client to hear the three", || {
        heard_each() == vec![3; every]
    });
    sim.turns_to_rest();

    let (ready, marks, planned) = (
        read(&takes.prepared),
        read(&takes.face_marks),
        read(&takes.planned),
    );
    assert_eq!(
        listener.put_as_door(filter, b"v", bare),
        FilteredPut::Sent(Ok(0))
    );
    assert_eq!(
        read(&takes.prepared) - ready,
        1,
        "sent as prepared, {faces} faces"
    );
    assert_eq!(
        read(&takes.face_marks) - marks,
        every,
        "each of {faces} faces written once, marked as the send's"
    );
    assert_eq!(
        read(&takes.planned) - planned,
        every,
        "each of {faces} faces written from the head its plan kept"
    );
    sim.turns_until("every client to hear it", || heard_each() == vec![4; every]);
    sim.turns_to_rest();
    assert_eq!(heard_each(), vec![4; every], "and once, {faces} faces");
}

/// In the one-lock form, a droppable put made on another thread while a send on one client's face
/// holds the session is dropped on that face alone, under the pico profile the tests' sessions
/// open with, and kept for the other face (`held-publish-drop = held-faces`,
/// `Session::hand_off`): the listener's next read sends it there, though no publish came since,
/// and its caller is answered as sent, the other face being the put's to receive. The CONTROL
/// opens the listener under `every-face`, where the same put is dropped on both faces, nothing is
/// kept and its caller is told. Turned red by a held put dropped on every face under `held-faces`
/// (the `DropSet::Face` arm of `Session::live_to_publish`), by a kept put no read sends
/// (`Session::send_handed_owed` in the read's pass), by a read that ends before its pass with that
/// put owed (`Session::session_due_us`) or is not woken for it (`Session::hand_off`), by one kept
/// under `every-face` (`Session::handed_limits`), or by a kept put told as dropped
/// (`Session::dropped_leg`). Run under each seed of `SEEDS`, every session handed to the world.
#[cfg(all(feature = "push", all(feature = "std", wz_one_lock)))]
#[test]
fn a_put_held_behind_a_send_on_one_face_is_kept_for_the_other_face() {
    use wz_session_core::policy::HeldPublishDrop;
    use wz_session_core::session_init_params::HeldDrop;

    assert_eq!(
        client_config().tx_queue.held_drop,
        HeldDrop::DropAtOnce,
        "CONTROL: the tests' sessions drop at once"
    );
    for (value, kept) in [
        (HeldPublishDrop::HeldFaces, true),
        (HeldPublishDrop::EveryFace, false),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (listener, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |config| config.max_faces = 2,
                |config| {
                    let mut policy = crate::engine::resolve_policy(config);
                    policy
                        .select_held_publish_drop(value)
                        .expect("the build's domain holds both values");
                    policy
                },
            );
            let listener = sim.hand(listener);
            let first = world_client(&sim, &endpoint, 3, 0xc1);
            let second = world_client(&sim, &endpoint, 4, 0xc2);
            let heard = [
                counting(&first, "demo/kept/**"),
                counting(&second, "demo/kept/**"),
            ];
            sim.turns_until("both faces", || listener.faces_up() == 2);
            sim.turns_to_rest();
            // What each client heard, the fewer first: which client the first place holds is
            // the world's to pick.
            let heard_each = || {
                let mut each: Vec<usize> = heard.iter().map(|n| n.load(Ordering::SeqCst)).collect();
                each.sort_unstable();
                each
            };
            // The last record each face was read was a declaration: a put told that run goes on
            // waits for the session, which is held here until that put returns.
            #[cfg(feature = "tx-held-wait")]
            assert!(
                !listener.told_of_run(),
                "{value:?}: no read is under way, and none is told of"
            );
            let mut dropped = None;
            let session: &IpEngine = &listener;
            sim.quiet_wakes();
            std::thread::scope(|scope| {
                session.holding_as_a_send_on(0, || {
                    let put = scope.spawn(move || {
                        session.publish_on_wire_all(
                            "demo/kept/x",
                            &WireKey::literal(),
                            b"v",
                            &PublishOptions::put()
                                .with_locality(Locality::Remote)
                                .with_congestion_control(CongestionControl::Drop),
                        )
                    });
                    dropped = Some(put.join().expect("the put returns"));
                });
            });
            assert_eq!(
                dropped,
                Some(if kept {
                    Ok(0)
                } else {
                    Err(wz_capi_port::FanoutError::HeldConduit)
                }),
                "{value:?}: dropped on the held face, and told only where kept for no other face"
            );
            assert_eq!(
                sim.woken_wakes(),
                usize::from(kept),
                "{value:?}: the read in its wait is told of the put kept, and of no other"
            );
            assert_eq!(
                (listener.handed_owed(), heard_each()),
                (kept, vec![0, 0]),
                "{value:?}: kept for the other face, and sent to none yet"
            );
            if kept {
                sim.turns_until("the other client to hear the put", || {
                    heard_each() == [0, 1]
                });
            }
            sim.turns_to_rest();
            assert_eq!(
                (listener.handed_owed(), heard_each()),
                (false, if kept { vec![0, 1] } else { vec![0, 0] }),
                "{value:?}: the held face was sent nothing"
            );
        });
    }
}

/// In the one-lock form, a put the session keeps for one face, dropped on the other as a send holds
/// it, is sent there by the close that follows with no read between, ahead of the link's Close: its
/// caller was answered as sent. One made once the close began is kept for none, and its caller told.
/// The CONTROL is what the clients heard before the close. Turned red by a close that lets go of what
/// was handed to the session with it (`Session::close`), and by one kept past the close
/// (`Session::hand_off`). Run under each seed of `SEEDS`, every session handed to the world.
#[cfg(all(feature = "push", all(feature = "std", wz_one_lock)))]
#[test]
fn a_put_kept_for_the_other_face_leaves_ahead_of_the_close() {
    use wz_session_core::policy::HeldPublishDrop;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| config.max_faces = 2,
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_held_publish_drop(HeldPublishDrop::HeldFaces)
                    .expect("the build's domain holds the value");
                policy
            },
        );
        let listener = sim.hand(listener);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let heard = [
            counting(&first, "demo/kept/**"),
            counting(&second, "demo/kept/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let heard_each = || {
            let mut each: Vec<usize> = heard.iter().map(|n| n.load(Ordering::SeqCst)).collect();
            each.sort_unstable();
            each
        };
        let session: &IpEngine = &listener;
        let mut answered = None;
        std::thread::scope(|scope| {
            session.holding_as_a_send_on(0, || {
                let put = scope.spawn(move || {
                    session.publish_on_wire_all(
                        "demo/kept/x",
                        &WireKey::literal(),
                        b"v",
                        &PublishOptions::put()
                            .with_locality(Locality::Remote)
                            .with_congestion_control(CongestionControl::Drop),
                    )
                });
                answered = Some(put.join().expect("the put returns"));
            });
        });
        assert_eq!(answered, Some(Ok(0)), "kept for the other face");
        assert_eq!(
            (listener.handed_owed(), heard_each()),
            (true, vec![0, 0]),
            "CONTROL: sent to none yet"
        );
        // What a put does that found the session held before the close marked it, and hands off after.
        const KEPT: usize = 1;
        const REFUSED: usize = 2;
        let late = Arc::new(AtomicUsize::new(0));
        let answer = Arc::clone(&late);
        session.takes.close_marked.set(Box::new(move |session| {
            let session = session
                .downcast_ref::<IpEngine>()
                .expect("the session that closes");
            let kept = session.hands_off_past_the_first("demo/kept/late", b"v");
            answer.store(if kept { KEPT } else { REFUSED }, Ordering::SeqCst);
        }));
        wz_capi_port::SessionDrive::close(session);
        assert_eq!(
            late.load(Ordering::SeqCst),
            REFUSED,
            "one handed off past the close's mark is kept for no face"
        );
        assert!(!listener.handed_owed(), "nothing is left with the session");
        sim.turns_to_rest();
        assert_eq!(
            heard_each(),
            vec![0, 1],
            "the other client heard the put kept, and nothing of the late one"
        );
    });
}

/// The take that decides a publisher's first bare put with no plan plans its way only when
/// every link up names the key as the session does, and asks each link by a try of its face's
/// place, as it holds the session's lock and no face's place (`Session::keep_plan`). A face
/// whose place another sender holds is not asked: the take may not wait for a place under the
/// lock, so it keeps no plan, and the put still reaches the other face. Once the place is free the
/// next bare put asks again and keeps the plan, and the put after it is written from the plan.
/// The place is held by the test's own thread, as a send holds it. The session states
/// `held-publish-drop = held-faces`, the one under which a droppable put is dropped on the held
/// face alone: under `every-face`, which a build may state, no face is sent it. Turned
/// red by a try under the deciding take that a debug build fails on (`found_held`), by a plan kept
/// past a face not asked, or by one not kept once the place is free. Run under each seed of
/// `SEEDS`, every session handed to the world.
#[cfg(all(
    debug_assertions,
    not(feature = "host-sys"),
    wz_face_places,
    feature = "shared-key-ids"
))]
#[test]
#[cfg(feature = "push")]
fn a_plan_that_finds_a_faces_place_held_keeps_nothing_and_the_next_put_plans() {
    use wz_capi_port::{FilterPlane, FilteredPut, FilteredWrite};
    use wz_session_core::policy::HeldPublishDrop;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.max_faces = 2;
                no_wait_for_a_turn(config);
            },
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_held_publish_drop(HeldPublishDrop::HeldFaces)
                    .expect("the test build's domain holds every value");
                policy
            },
        );
        let listener = sim.hand(listener);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let heard = [
            counting(&first, "demo/plan/**"),
            counting(&second, "demo/plan/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        let hold = listener
            .acquire_keyexpr("demo/plan/x")
            .expect("a session with ids left declares");
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        let filter = listener
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/plan/x",
                &wire,
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        sim.turns_until("the filter to open", || {
            !listener.write_filter_active(filter)
        });
        let params = PublishOptions::put()
            .with_congestion_control(CongestionControl::Drop)
            .plain_put_params()
            .expect("a plain put");
        listener.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wire.declared(),
            )),
        );
        sim.turns_to_rest();
        let bare = FilteredWrite::Bare(
            crate::tests::facts_of(wz_session_core::publish_options::QosLevels::of_plain(
                &params,
            )),
            wz_session_core::publish_options::WriteOwn::NONE,
        );
        let heard_each = || {
            let mut each: Vec<usize> = heard.iter().map(|n| n.load(Ordering::SeqCst)).collect();
            each.sort_unstable();
            each
        };
        let planned = || listener.plan_state(filter).1;
        let plans = || listener.takes.plans.load(Ordering::SeqCst);

        let asked = listener.plan_links();
        let held = listener
            .holding_the_send_place_of(0, || listener.put_as_door(filter, b"v", bare))
            .expect("a client's face holds its link at the first place");
        assert_eq!(
            held,
            FilteredPut::Sent(Ok(0)),
            "CONTROL: the put is dropped on the held face alone, the other face taking it"
        );
        assert!(
            listener.plan_links() > asked,
            "CONTROL: the first bare put at the epoch asks the links"
        );
        assert!(!planned(), "no plan is kept past a face not asked");
        sim.turns_until("the other client to hear the put", || {
            heard_each() == [0, 1]
        });
        sim.turns_to_rest();

        let (asked, before) = (listener.plan_links(), plans());
        assert_eq!(
            listener.put_as_door(filter, b"v", bare),
            FilteredPut::Sent(Ok(0))
        );
        assert_eq!(
            listener.plan_links() - asked,
            2,
            "with the place free each face is asked"
        );
        assert!(planned(), "the plan is kept once every face was asked");
        assert_eq!(
            listener.put_as_door(filter, b"v", bare),
            FilteredPut::Sent(Ok(0))
        );
        assert_eq!(
            plans() - before,
            1,
            "the put after it is written from the plan"
        );
        sim.turns_until("both clients to hear both puts", || heard_each() == [2, 3]);
        sim.turns_to_rest();
        assert_eq!(heard_each(), [2, 3], "each face was sent each put once");
    });
}

/// A batch step of a listener with two clients takes nothing of the session's lock and steps each
/// face's window under a hold of that face's send place alone (`Session::step_face_windows`), as
/// zenoh-pico's batch takes its transmit lock alone, so a step waits behind no send on another face
/// nor behind the session's read. The rows a read walks are each tried once: the two clients'.
/// Counted at the start and at the stop of
/// a window: the takes of the session and the places tried. Turned red by a step that reads which
/// faces are up under the session's lock (`Session::window_step`), or one that steps a face twice.
/// Run under each seed of `SEEDS`, every session handed to the world.
#[cfg(any(wz_face_places, all(wz_send_lock, feature = "push")))]
#[test]
fn a_listeners_batch_step_takes_no_session_and_each_face_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| config.max_faces = 2);
        let _first = world_client(&sim, &endpoint, 3, 0xc1);
        let _second = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let counts = || {
            (
                listener.takes.core.load(Ordering::SeqCst),
                listener.takes.place_tries.load(Ordering::SeqCst),
            )
        };
        for (step, what) in [(BatchStep::Start, "opens"), (BatchStep::Stop, "closes")] {
            let (takes, tries) = counts();
            assert_eq!(listener.batch_all(step), 2, "each face's window {what}");
            let (takes_after, tries_after) = counts();
            assert_eq!(
                (takes_after - takes, tries_after - tries),
                (0, 2),
                "no take of the session, and each walked row's place once, as the window {what}"
            );
        }
    });
}

/// A listener's put to a client, in a batch window the listener's program opened before the client
/// dialled in, is held in the client's link until the window is flushed, as zenoh-pico's window
/// holds what its transport sends to a peer it takes later: the window is the session's, and a link
/// brought up while it is open opens its own. CONTROL: `a_window_stopped_before_a_client_dials_in_leaves_its_link_unbatched`.
/// Turned red by a link that comes up unbatched (`DirectIo::bring_up`, `FaceLinks::bring_up_with`) or a
/// window step that records nothing (`Session::batch_all`). Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_window_opened_before_a_client_dials_in_holds_the_puts_to_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |_| {});
        assert_eq!(
            listener.batch_all(BatchStep::Start),
            0,
            "no link is up to open a window on"
        );
        let client = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the client's face", || listener.faces_up() == 1);
        let heard = hearing(&client, "demo/window/**");
        sim.turns_to_rest();
        put(&listener, "demo/window/late", b"held");
        sim.turns_to_rest();
        assert!(
            heard.lock().unwrap().is_empty(),
            "the put lies in the window of the link that came up after it opened"
        );
        assert_eq!(
            listener.batch_all(BatchStep::Flush),
            1,
            "the late link's window is flushed"
        );
        sim.turns_until("the flushed put", || heard.lock().unwrap().len() == 1);
        assert_eq!(heard.lock().unwrap()[0], b"held".to_vec());
        assert_eq!(listener.batch_all(BatchStep::Stop), 1);
    });
}

/// A window the listener's program opened and stopped before a client dialled in leaves the
/// client's link unbatched: a put to it arrives with no flush. The CONTROL of
/// `a_window_opened_before_a_client_dials_in_holds_the_puts_to_it`; turned red by a stop that leaves
/// the session's window recorded open. Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_window_stopped_before_a_client_dials_in_leaves_its_link_unbatched() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |_| {});
        assert_eq!(listener.batch_all(BatchStep::Start), 0);
        assert_eq!(listener.batch_all(BatchStep::Stop), 0);
        let client = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the client's face", || listener.faces_up() == 1);
        let heard = hearing(&client, "demo/window/**");
        sim.turns_to_rest();
        put(&listener, "demo/window/late", b"direct");
        sim.turns_until("the put", || heard.lock().unwrap().len() == 1);
        assert_eq!(heard.lock().unwrap()[0], b"direct".to_vec());
    });
}

/// An operation on a closed listener runs nothing, and leaves no face's place held. CONTROL: the
/// open listener runs it. Turned red by an operation's take that runs on a closed session
/// (`Session::live_on_link` or `Session::begin_plan` without `Session::live`), or
/// that keeps a place it took. Run under each seed of `SEEDS`, every session handed to the world.
// Each face's place a lock of its own: the one-lock form holds the session's lock alone.
#[cfg(wz_face_places)]
#[test]
fn an_operation_on_a_closed_listener_runs_nothing_and_holds_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| config.max_faces = 2);
        let _first = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the face", || listener.faces_up() == 1);
        assert!(
            listener.an_operation_runs(),
            "CONTROL: an open session runs it"
        );
        SessionDrive::close(&*listener);
        assert!(!listener.an_operation_runs(), "the closed session ran it");
        assert_eq!(listener.places_held_now(), 0, "no place is left held");
    });
}

/// A row a face left is noted at rest by that face's last look, and the face an attach gives it
/// next wakes it: the attached dial lies in the face's record, asked only by the face's own look,
/// so a read that passed the row over would never dial. CONTROL: the row's first face, taken off
/// the port, comes up and goes. Turned red by a row given a face and left at rest
/// (`PumpRows::hold_face` not ending the row's `FaceMarks::rests`). Run under each seed of `SEEDS`,
/// every session handed to the world.
#[test]
fn a_row_a_face_left_wakes_for_the_face_an_attach_gives_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| config.max_faces = 1);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("CONTROL: the taken face", || listener.faces_up() == 1);
        drop(first);
        sim.turns_until("the taken face to go", || {
            listener.faces_up() == 0 && listener.walked_rows() == 0
        });
        let (other, other_endpoint) =
            world_listening_on(&sim, host(4), |config| config.asks.zid = config_zid(0xa3));
        listener
            .attach_face(&other_endpoint)
            .expect("the attach takes the row the taken face left");
        sim.turns_until("the attached face, in the row the taken face left", || {
            listener.faces_up() == 1 && other.faces_up() == 1
        });
        assert_eq!(
            listener.walked_rows(),
            1,
            "the attached face holds the one row"
        );
    });
}

/// A listener's client face, up with nothing owed, is found quiet by its own look, and so is each
/// of two beside each other: what one face is decides nothing of another's mark, a read stepping
/// with no look every face found quiet. Once one client has gone the other is quiet still. CONTROL:
/// a listener with no client has no quiet face. Turned red by a look that leaves its face's life
/// armed (`Session::arm_life`), or one that holds a face unquiet for another that does not rest.
/// Run under each seed of `SEEDS`, every session handed to the world, the clock moved 10 ms a turn
/// while a face is waited to be found quiet, so what the bookkeeping owes after a face comes up
/// falls due and is served.
#[test]
fn each_face_is_found_quiet_by_its_own_look_beside_another() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| config.max_faces = 2);
        assert_eq!(
            listener.quiet_faces(),
            0,
            "CONTROL: a listener with no client has no quiet face"
        );
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the first client's face", || listener.faces_up() == 1);
        sim.turns_with_time(10, "the lone face found quiet", || {
            listener.quiet_faces() == 1
        });
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        sim.turns_until("the second client's face", || listener.faces_up() == 2);
        sim.turns_with_time(10, "both faces found quiet beside each other", || {
            listener.quiet_faces() == 2
        });
        drop(second);
        sim.turns_with_time(10, "the first face alone, and quiet still", || {
            listener.faces_up() == 1 && listener.quiet_faces() == 1
        });
        drop(first);
    });
}

/// A session whose one link is a stream waits on that link's input with nothing of the session
/// held, and the step after the wait reads what came: each put a listener makes reaches it after
/// such a wait. The client is read on the test's thread and the listener handed to the world, so
/// each put arrives after the read before it handed the last out, and is read after a wait of its
/// own. The CONTROL is the listener, whose port is waited on beside its link, waiting the same way
/// once it is the test's to read. Turned red by a lone link whose read waits some other way, which
/// these waits would not count. Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_lone_stream_link_is_waited_on_with_its_port_as_a_listener_is() {
    const PUTS: usize = 4;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |_| {});
        let listener_turned = sim.beside(&listener);
        let peer = sim.open_ip_on(
            host(3),
            client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![endpoint.clone()]),
        );
        let heard = counting(&peer, "demo/rt/**");
        let peer_turned = sim.beside(&peer);
        sim.turns_until("the listener to hold the client's face", || {
            listener.faces_up() == 1
        });
        sim.turns_to_rest();
        drop(peer_turned);
        let polls = peer.takes.polls.load(Ordering::SeqCst);
        for n in 1..=PUTS {
            put(&listener, "demo/rt/x", b"rt");
            sim.reads_until(&peer, "the client to hear the put", || {
                heard.load(Ordering::SeqCst) == n
            });
        }
        assert!(
            peer.takes.polls.load(Ordering::SeqCst) - polls >= PUTS,
            "each put was read after a wait on the link's input"
        );
        drop(listener_turned);
        let polls = listener.takes.polls.load(Ordering::SeqCst);
        let _ = SessionDrive::read(&*listener, false);
        assert!(
            listener.takes.polls.load(Ordering::SeqCst) > polls,
            "CONTROL: the listener waits on its port and its link together"
        );
    });
}

/// The zid a config states, in its wire form, is the one the open session announces, a zero
/// byte before its last one kept. Turned red by an open that writes the configured zid in a form
/// of its own.
#[test]
fn a_session_announces_the_zid_its_config_states_as_it_is() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (node, _) = world_listening(&sim, |config| {
            config.asks.zid = Some(SessionZid::from_array([0x5a, 0, 0x5b]));
        });
        assert_eq!(
            wz_capi_port::SessionApi::session_zid(&*node),
            [0x5a, 0, 0x5b]
        );
    });
}

/// A key a peer names by its declaration and a suffix one byte past the row the listener composes
/// keys in is refused where it lies and counted, and the session reads the count off its faces
/// (`Session::in_place_fallbacks`). The CONTROL is a key named the same way that fits the row:
/// it is composed there, heard, and counted nowhere. The key past the row is still heard, handed
/// through its owned projection and not where it lies, or, where the build's receive hands on only
/// what it can lend (`RX_LENT_ONLY`), lent again with the longer row it composes such a key in; a
/// build that has neither hands it to nobody. Turned red by a face whose counts the session does not
/// read (`registry::in_place_fallbacks` folding no face), by a projected Push not handed or counted
/// as lent (`Session::hand_projected_push_held`), or by a second lend that is not made or counts the
/// key again (`Session::hand_long_push_held`). Run under each seed of `SEEDS`, every session handed
/// to the world.
#[test]
#[cfg(feature = "push")]
fn a_composed_key_past_the_row_is_counted_where_the_session_reads_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |_| {});
        let heard = Arc::new(Mutex::new(Vec::<String>::new()));
        let into = heard.clone();
        listener
            .declare_entity_on_wire(
                "**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.keyexpr.to_owned());
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let peer = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("the listener to hold the client's face", || {
            listener.faces_up() == 1
        });
        // One chunk one byte short of the bound: the declaration fits, and with `/x` after it the
        // key is one byte past the row.
        let long = "a".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES - 1);
        let fits = crate::tests::held_mapping(
            &peer
                .acquire_keyexpr("demo/c")
                .expect("room for a declaration"),
        );
        let past = crate::tests::held_mapping(
            &peer.acquire_keyexpr(&long).expect("room for a declaration"),
        );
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
        sim.turns_until("the listener to hear the mark", || {
            heard.lock().unwrap().iter().any(|key| key == "demo/mark")
        });
        assert!(
            heard.lock().unwrap().iter().any(|key| key == "demo/c/x"),
            "CONTROL: a composed key that fits the row is heard"
        );
        assert_eq!(listener.in_place_fallbacks().keyexpr_past_bound, 1);
        // The Push the lent form does not represent is handed through its owned projection, the
        // one sample of the three not handed where it lies, or lent again in a build that links none.
        let projects = !wz_session_core::driver_loop::RX_LENT_ONLY;
        assert_eq!(
            heard.lock().unwrap().contains(&long_key),
            projects || wz_session_core::wireexpr_resolve::COMPOSES_LONG_KEYS,
            "the key past the row is heard where the build projects it or holds it in its arena"
        );
        assert_eq!(
            listener.samples_handed() - listener.samples_lent(),
            usize::from(projects)
        );
    });
}

/// The get a hook asked inside a wait of the world: the world's clock when it was asked, and its
/// leg.
type AskedGet = Arc<Mutex<Option<(u64, Arc<Mutex<Leg>>)>>>;

/// A listener read on the test's thread, its wait bound 10 s, beside a client handed to the world
/// that keeps each query on `demo/held/**` and never answers it; the world spends each wait that
/// finds it at rest from now on. With the client, its hand, and the count of what the listener's
/// subscriber on `demo/quiet/**` heard.
fn beside_a_keeping_client(
    sim: &Sim,
) -> (
    EngineHold<IpEngine>,
    EngineHold<IpEngine>,
    HandedSession,
    Arc<AtomicUsize>,
) {
    let (listener, endpoint) = world_reader(sim, |config| {
        config.idle_wait_ms = 10_000;
        config.lease_ms = 60_000;
    });
    let heard = counting(&listener, "demo/quiet/**");
    let client = arrived(sim, &listener, 1, || {
        sim.open_ip_on(
            host(3),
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
        )
    });
    let session = EngineHold::downgrade(&client);
    client
        .declare_entity_on_wire(
            "demo/held/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                QueryableSink::shared(
                    move |_query: &QueryRef<'_>, row: QueryRow, _queryable: wz_capi_port::QblId| {
                        let engine = session.upgrade().expect("the session answering its query");
                        let _kept = engine.keep_query(row).expect("room to keep the query");
                    },
                ),
            ),
        )
        .expect("the engine has queryables in this build");
    let handed = sim.hand(client.clone());
    sim.spend_idle_waits();
    (listener, client, handed, heard)
}

/// `beside_a_keeping_client`, the listener read as its read task reads it
/// (`Session::read_as_task`) until its face was found quiet.
fn quiet_beside_a_keeping_client(
    sim: &Sim,
) -> (
    EngineHold<IpEngine>,
    EngineHold<IpEngine>,
    HandedSession,
    Arc<AtomicUsize>,
) {
    let (listener, client, handed, heard) = beside_a_keeping_client(sim);
    read_until_quiet(&listener, 1);
    (listener, client, handed, heard)
}

/// `listener` read as its read task reads it (`Session::read_as_task`) until its `faces` faces
/// are found quiet.
pub(super) fn read_until_quiet<L: CoopLinks + 'static>(
    listener: &Session<L, SetClock>,
    faces: usize,
) {
    const READS: usize = 64;
    let mut reads = 0;
    while listener.quiet_faces() != faces {
        assert!(reads < READS, "CONTROL: the face found quiet");
        listener.read_as_task().expect("the session is open");
        reads += 1;
    }
}

/// A quiet read leaves at its pump's keep-alive, however long the session's wait bound: a listener
/// whose lease is short and whose wait bound is long, read as its read task reads it, keeps its one
/// client's link up across eight KeepAlives while nothing but keep-alives crosses it. CONTROL: the
/// face was found quiet, and the listener waited in quiet reads meanwhile. Turned red by a quiet
/// read whose deadline leaves out the pump's due (`Session::rows_due_us`, or the run's own after
/// each step), which would wait past the lease the client holds the listener to, and so lose the
/// link before the KeepAlives are sent. Run under each seed of `SEEDS`, the client handed to the
/// world and every wait at rest spending its bound of the world's clock, so the lease is read on
/// that clock and no schedule of the host's threads stretches a wait past it.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(not(wz_owners))]
#[test]
fn a_quiet_read_sends_the_keep_alive_on_time() {
    /// The world's clock eight KeepAlives of a lease of a second take, twice over.
    const MOST_US: u64 = 4_000_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |config| {
            config.idle_wait_ms = 10_000;
            config.lease_ms = 1_000;
        });
        let client = arrived(&sim, &listener, 1, || {
            sim.open_ip_on(
                host(3),
                client_config()
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xc1),
                        ..asks
                    })
                    .dial(vec![endpoint.clone()]),
            )
        });
        let _handed = sim.hand(client.clone());
        sim.spend_idle_waits();
        read_until_quiet(&listener, 1);
        let keep_alives = |session: &IpEngine| session.takes.keep_alives.load(Ordering::SeqCst);
        let quiet = listener.takes.quiet_waits_begun.load(Ordering::SeqCst);
        let (sent, clock) = (keep_alives(&listener), sim.clock());
        let began_us = clock.now_us();
        let (watched, peer, stopping) = (listener.clone(), client.clone(), listener.clone());
        // The read task's read runs on while a keep-alive falls due before its wait bound, so the
        // run is ended from inside a wait once the KeepAlives are sent, a face went, or the clock
        // passed what eight take.
        sim.beside_idle_wait(
            move || {
                keep_alives(&watched) >= sent + 8
                    || watched.faces_up() != 1
                    || peer.faces_up() != 1
                    || clock.now_us() - began_us > MOST_US
            },
            move || {
                stopping.end_reader_run();
            },
        );
        listener.read_as_task().expect("the session is open");
        assert_eq!(
            (listener.faces_up(), client.faces_up()),
            (1, 1),
            "the link went while the listener read it quietly"
        );
        assert!(
            keep_alives(&listener) >= sent + 8,
            "eight KeepAlives within {MOST_US} us of the world's clock"
        );
        assert!(
            listener.takes.quiet_waits_begun.load(Ordering::SeqCst) > quiet,
            "CONTROL: the listener read quietly between the KeepAlives"
        );
    });
}

/// A face's own deadlines are served by its look and its step, not by the session's bookkeeping:
/// a listener whose one client holds it to a short lease, which its Open states, sends that client
/// a keep-alive at each third of the lease, and runs its bookkeeping at none
/// of the eight KeepAlives counted after the bring-up's. CONTROL: the bookkeeping ran as the
/// client's face came up, and the client's link is still up after them. Turned red by a ledger due by a face's own deadline
/// (`Timing::settle_ledger`), which the look reads before its step moves it, or by a keep-alive's
/// verdict dispatched to the face's tables (`DirectSink`), which counts as a write of them: either
/// has each keep-alive's look run the bookkeeping. Run under each seed of `SEEDS`, both sessions
/// handed to the world and its clock moved 10 ms a turn, so the lease is read on that clock.
#[test]
fn a_faces_keep_alive_runs_no_bookkeeping() {
    let keep_alives = |session: &IpEngine| session.takes.keep_alives.load(Ordering::SeqCst);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.idle_wait_ms = 10_000;
                config.lease_ms = 60_000;
            },
            crate::engine::resolve_policy,
        );
        let listener = sim.hand(listener);
        let before_up = listener.services();
        let client = sim.open_handed(
            host(3),
            client_config()
                .with(|config| CoopConfig {
                    lease_ms: 900,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![endpoint]),
        );
        sim.turns_until("the client's face", || {
            listener.faces_up() == 1 && client.faces_up() == 1
        });
        assert!(
            listener.services() > before_up,
            "CONTROL: the bookkeeping ran as the face came up"
        );
        // Whatever the bring-up left owed is served by the looks before the second KeepAlive, a
        // whole tick of the line after the first.
        let sent = keep_alives(&listener);
        sim.turns_with_time(10, "two KeepAlives past the bring-up", || {
            keep_alives(&listener) >= sent + 2
        });
        let (before, sent) = (listener.services(), keep_alives(&listener));
        sim.turns_with_time(10, "eight KeepAlives more, or a face lost", || {
            keep_alives(&listener) >= sent + 8 || listener.faces_up() != 1 || client.faces_up() != 1
        });
        assert_eq!(
            (listener.faces_up(), client.faces_up()),
            (1, 1),
            "CONTROL: the client's lease of the listener ran out"
        );
        assert_eq!(
            listener.services() - before,
            0,
            "the bookkeeping ran at a face's keep-alive"
        );
    });
}

/// A quiet link between two nodes of different leases stays up, whichever end dialled and however
/// many KeepAlives each puts in a lease: each end holds the other for the lease the other
/// advertised, and speaks within the smaller of the two, so an end that lets the link go after the
/// smaller, as zenoh-pico's dialler does, hears it in time too. The longest silence is measured on
/// each end's own KeepAlives over twelve of the shorter leases. CONTROL: each end spoke at least
/// once in every one of its own leases, so the measure read its KeepAlives. Turned red by an end
/// that holds its peer for its own shorter lease (`SessionLinkActions::adopted_lease_ms`), or by an
/// accepted link that paces by its own longer one (`admit_open_syn`). Run under each seed of
/// `SEEDS`, both sessions handed to the world and its clock moved 20 ms a turn.
#[test]
fn a_quiet_link_of_two_leases_stays_up_and_is_spoken_on_within_the_smaller() {
    const SHORT_MS: u64 = 1_000;
    const LONG_MS: u64 = 10_000;
    const STEP_MS: u64 = 20;
    let paces = [KeepAliveConf::PICO, KeepAliveConf::ZENOH];
    let pairs = [(SHORT_MS, LONG_MS), (LONG_MS, SHORT_MS)];
    each_seed(|seed| {
        for (dialler_ms, listener_ms) in pairs {
            for (dialler_pace, listener_pace) in paces
                .into_iter()
                .flat_map(|one| paces.map(|two| (one, two)))
            {
                let case = format!(
                    "dialler {dialler_ms} ms {dialler_pace:?}, listener {listener_ms} ms \
                     {listener_pace:?}, seed {seed:#x}"
                );
                let sim = Sim::new(seed);
                let (listener, endpoint) = world_listening(&sim, |config| {
                    config.lease_ms = listener_ms;
                    config.keep_alive = listener_pace;
                });
                let client = sim.open_handed(
                    host(3),
                    client_config()
                        .with(|config| CoopConfig {
                            lease_ms: dialler_ms,
                            keep_alive: dialler_pace,
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xc1),
                            ..asks
                        })
                        .dial(vec![endpoint]),
                );
                let up = || (listener.faces_up(), client.faces_up()) == (1, 1);
                sim.turns_until("the client's face", up);
                let clock = sim.clock();
                let sent = || {
                    [&*listener, &*client]
                        .map(|session| session.takes.keep_alives.load(Ordering::SeqCst))
                };
                let began_ms = clock.now_us() / 1_000;
                let mut spoke = [(sent()[0], began_ms, 0), (sent()[1], began_ms, 0)];
                sim.turns_with_time(STEP_MS, "twelve of the shorter leases", || {
                    let now_ms = clock.now_us() / 1_000;
                    for ((count, at_ms, longest_ms), now_sent) in spoke.iter_mut().zip(sent()) {
                        *longest_ms = now_ms.saturating_sub(*at_ms).max(*longest_ms);
                        if now_sent != *count {
                            (*count, *at_ms) = (now_sent, now_ms);
                        }
                    }
                    assert!(up(), "a link lost after {} ms: {case}", now_ms - began_ms);
                    now_ms - began_ms >= 12 * SHORT_MS
                });
                for ((_, _, longest_ms), own_ms) in spoke.into_iter().zip([listener_ms, dialler_ms])
                {
                    assert!(longest_ms <= own_ms, "CONTROL: {case}");
                    assert!(
                        longest_ms < SHORT_MS,
                        "silent for {longest_ms} ms where the peer may hold it {SHORT_MS} ms: {case}"
                    );
                }
            }
        }
    });
}

/// The sequence numbers of the reliable frames that open a batch of `stream`, in order.
#[cfg(all(feature = "link-settings", feature = "push"))]
fn reliable_numbers(stream: &[u8]) -> Vec<u64> {
    /// The reliable frame's flag in its header.
    const RELIABLE: u8 = 0x20;
    let mut numbers = Vec::new();
    let mut at = 0;
    while let Some(&[low, high]) = stream.get(at..at + 2) {
        let len = usize::from(u16::from_le_bytes([low, high]));
        let batch = stream.get(at + 2..at + 2 + len).expect("a whole batch");
        if let [head, rest @ ..] = batch {
            if head & 0x1f == wz_codecs::wire_const::T_MID_FRAME && head & RELIABLE != 0 {
                let (number, _) = wz_codecs::vle::decode_zint(rest).expect("a frame's number");
                numbers.push(number);
            }
        }
        at += 2 + len;
    }
    numbers
}

/// Two links of one session whose ports state 8 and 32 bits of sequence numbers are numbered apart:
/// through three hundred puts that reach both, the frames of the first go round its ring of 128
/// more than twice, those of the second go on from an origin no ring of 8 bits holds without a
/// step back, and each client hears every put once, in order. The CONTROL is the origin each port
/// states, the number of its link's first frame. Turned red by a session that numbers its links
/// with one width, or by a frame made for both links that carries the number of one. Run under each
/// seed of `SEEDS`, every session handed to the world.
#[test]
#[cfg(all(feature = "link-settings", feature = "push"))]
fn two_links_of_one_session_are_numbered_on_the_ring_each_ports_width_states() {
    use wz_session_core::link_settings::{LinkSettings, LinkStatements};
    use wz_session_core::policy::SnResolution;

    /// The puts: more than twice round the ring of 8 bits, whose numbers are 7 bits wide.
    const PUTS: u16 = 300;
    const NARROW_RING: u64 = 1 << 7;
    const NARROW_FROM: u64 = 0x70;
    const WIDE_FROM: u64 = 0x12_3456;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(SESSION_HOST);
        let [narrow, wide] = [7447, 7448].map(|port| format!("tcp/{SESSION_HOST}:{port}"));
        let mut statements = LinkStatements::new();
        for (port, width, from) in [
            (&narrow, SnResolution::Bits8, NARROW_FROM),
            (&wide, SnResolution::Bits32, WIDE_FROM),
        ] {
            let stated = LinkSettings::default()
                .with_sn_resolution(Some(width))
                .with_initial_sn(Some(from));
            statements
                .state(port, stated)
                .expect("an origin its ring holds");
        }
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![narrow.clone(), wide.clone()]);
        let listener = sim.hand(sim.open_ip_stating(config, statements));
        let clients = [(&narrow, 3, 0xc1), (&wide, 4, 0xc2)]
            .map(|(endpoint, last, id)| world_client(&sim, endpoint, last, id));
        let heard = clients
            .each_ref()
            .map(|client| hearing(client, "demo/ring"));
        sim.turns_until("a face on each port", || listener.faces_up() == 2);
        sim.turns_to_rest();

        let puts: Vec<Vec<u8>> = (0..PUTS).map(|n| n.to_le_bytes().to_vec()).collect();
        for payload in &puts {
            put(&*listener, "demo/ring", payload);
            sim.turns_to_rest();
        }
        for heard in &heard {
            assert_eq!(
                *heard.lock().unwrap(),
                puts,
                "seed {seed:#x}: every put, in order"
            );
        }
        let streams = sim.recorded_writes();
        assert_eq!(streams.len(), 2, "CONTROL: a stream of each port");
        let [on_narrow, on_wide] =
            [&streams[0], &streams[1]].map(|stream| reliable_numbers(stream));
        assert!(
            on_narrow.len() >= usize::from(PUTS),
            "CONTROL: a frame each put"
        );
        let counted = |from: u64, ring: u64, frames: usize| -> Vec<u64> {
            (from..).take(frames).map(|number| number % ring).collect()
        };
        assert_eq!(
            on_narrow,
            counted(NARROW_FROM, NARROW_RING, on_narrow.len()),
            "seed {seed:#x}: round the ring of 8 bits"
        );
        assert_eq!(
            on_wide,
            counted(WIDE_FROM, u64::MAX, on_wide.len()),
            "seed {seed:#x}: on past every number of the narrow ring"
        );
    });
}

/// The id of the first message of each batch `stream` carries, in order.
#[cfg(feature = "push")]
fn batch_heads(stream: &[u8]) -> Vec<u8> {
    let mut heads = Vec::new();
    let mut at = 0;
    while let Some(head) = stream.get(at..at + 2) {
        let len = usize::from(u16::from_le_bytes([head[0], head[1]]));
        if let Some(&id) = stream.get(at + 2) {
            heads.push(id & 0x1f);
        }
        at += 2 + len;
    }
    heads
}

/// A listener and the client that dialled it, both handed to the world and up with the clock
/// standing still, the world at rest and the lease a minute, so a keep-alive tick is twenty
/// seconds: the simulation, the two sessions, and what the stream of `recorded` carried away from
/// it. With `declares` the listener declared a subscriber before the client came, which its
/// bring-up replays to it. The client paces its keep-alives by `pace`, the listener by the
/// build's default.
#[cfg(feature = "push")]
fn link_up_and_still(
    seed: u64,
    recorded: IpAddr,
    declares: bool,
    pace: KeepAlivePace,
) -> (Sim, HandedSession, HandedSession) {
    let sim = Sim::new(seed);
    sim.record_writes_from(recorded);
    let (listener, endpoint) = world_listening(&sim, |config| config.lease_ms = 60_000);
    if declares {
        listener
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("the listener declares the subscriber");
    }
    let config = client_config()
        .with(|config| CoopConfig {
            lease_ms: 60_000,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xc1),
            ..asks
        })
        .dial(vec![endpoint]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_keep_alive_pace(pace)
        .expect("a pace this build holds");
    let client = sim.open_handed_under(host(3), config, policy);
    sim.turns_until("the client's face", || {
        listener.faces_up() == 1 && client.faces_up() == 1
    });
    sim.turns_to_rest();
    (sim, listener, client)
}

/// The ids of the first message of each batch the one recorded stream carried after its Open.
#[cfg(feature = "push")]
fn heads_after_open(seed: u64, sim: &Sim) -> Vec<u8> {
    let heads = sim
        .recorded_writes()
        .first()
        .map(|stream| batch_heads(stream))
        .unwrap_or_default();
    let opened = heads
        .iter()
        .position(|&id| id == wz_codecs::wire_const::T_MID_OPEN)
        .unwrap_or_else(|| panic!("CONTROL seed {seed:#x}: no Open sent: {heads:?}"));
    heads[opened + 1..].to_vec()
}

/// Under the pace `tick` the side that dialled sends one KeepAlive as the link comes up, for its
/// opening keep-alive tick, which ends at the establishment, and the side that accepted sends none, its first tick
/// begun by its answer to the Open: with the clock standing still, the client's stream carries a
/// KeepAlive right after its Open, the listener's carries the Frame of the declaration its
/// bring-up replays, and neither sends another within the tick. CONTROL: each side sent its Open,
/// and the listener's declaration was replayed. Turned red by an accepted link whose first tick
/// ends at its establishment (`LinkState::begin_tick_at_open_answer` beginning none), whose
/// KeepAlive stands between the Open and the declaration, or by a dialled link's that ends a tick
/// after it. Run under each seed of `SEEDS`, both sessions handed to the world.
#[test]
#[cfg(feature = "push")]
fn the_dialling_side_alone_sends_a_keep_alive_as_its_link_comes_up() {
    use wz_codecs::wire_const::{T_MID_FRAME, T_MID_KEEP_ALIVE};
    let keep_alives = |session: &IpEngine| session.takes.keep_alives.load(Ordering::SeqCst);
    let count = |heads: &[u8]| heads.iter().filter(|&&id| id == T_MID_KEEP_ALIVE).count();
    each_seed(|seed| {
        let (sim, listener, client) =
            link_up_and_still(seed, SESSION_HOST, true, KeepAlivePace::Tick);
        let accepted = heads_after_open(seed, &sim);
        assert_eq!(
            accepted.first(),
            Some(&T_MID_FRAME),
            "seed {seed:#x}: the declaration follows the Open's answer: {accepted:?}"
        );
        assert_eq!(count(&accepted), 0, "seed {seed:#x}: {accepted:?}");
        assert_eq!(
            (keep_alives(&listener), keep_alives(&client)),
            (0, 1),
            "seed {seed:#x}: the client's alone"
        );
        sim.advance_ms(1_000);
        sim.turns_to_rest();
        assert_eq!(
            (keep_alives(&listener), keep_alives(&client)),
            (0, 1),
            "seed {seed:#x}: none more within the tick"
        );
        sim.turns_with_time(1_000, "the KeepAlives of the ticks after", || {
            keep_alives(&listener) >= 1 && keep_alives(&client) >= 2
        });
    });
    each_seed(|seed| {
        let (sim, _listener, _client) = link_up_and_still(seed, host(3), true, KeepAlivePace::Tick);
        let dialled = heads_after_open(seed, &sim);
        assert_eq!(
            dialled.first(),
            Some(&T_MID_KEEP_ALIVE),
            "seed {seed:#x}: the client's opening KeepAlive follows its Open: {dialled:?}"
        );
        assert_eq!(count(&dialled), 1, "seed {seed:#x}: {dialled:?}");
    });
}

/// Paced after its last send, the side that dialled sends no KeepAlive as the link comes up, for
/// its Open is its last send, and its first one interval after that Open: none in the nineteen
/// seconds after, and one once the twenty of the interval are over. The CONTROL is the opening
/// KeepAlive the same link sends under `tick`
/// ([`the_dialling_side_alone_sends_a_keep_alive_as_its_link_comes_up`]). Turned red by an Open
/// that stamps no send (`TxRoute::clock`), or a first due read from the establishment's tick. Run
/// under each seed of `SEEDS`, both sessions handed to the world.
#[test]
#[cfg(all(feature = "push", feature = "keep-alive-after-send"))]
fn a_dialled_link_paced_after_its_last_send_sends_its_first_keep_alive_an_interval_after_its_open()
{
    use wz_codecs::wire_const::T_MID_KEEP_ALIVE;
    each_seed(|seed| {
        let (sim, _listener, _client) =
            link_up_and_still(seed, host(3), false, KeepAlivePace::AfterLastSend);
        sim.advance_ms(19_000);
        sim.turns_to_rest();
        assert_eq!(
            heads_after_open(seed, &sim),
            Vec::<u8>::new(),
            "seed {seed:#x}: nothing within the interval"
        );
        sim.advance_ms(1_100);
        sim.turns_to_rest();
        assert_eq!(
            heads_after_open(seed, &sim),
            [T_MID_KEEP_ALIVE],
            "seed {seed:#x}: one as the interval ends"
        );
    });
}

/// An accepted link nothing is sent on after the answer to its Open gets its first KeepAlive one
/// tick later, on time: none in the nineteen seconds after, and one once the twenty of the tick are
/// over. CONTROL: the listener sent nothing after its Open while the clock stood still. Turned red
/// by an accepted link whose first tick ends at its establishment, and by one whose first tick
/// counts the answer as speech in it (`LinkState::arm_keepalive` keeping the mark), which sends
/// its first a tick late. Run under each seed of `SEEDS`, both sessions handed to the world.
#[test]
#[cfg(feature = "push")]
fn an_accepted_link_left_idle_sends_its_first_keep_alive_a_tick_after_its_open() {
    use wz_codecs::wire_const::T_MID_KEEP_ALIVE;
    each_seed(|seed| {
        let (sim, listener, _client) =
            link_up_and_still(seed, SESSION_HOST, false, KeepAlivePace::DEFAULT);
        assert_eq!(
            heads_after_open(seed, &sim),
            Vec::<u8>::new(),
            "CONTROL seed {seed:#x}: nothing after the Open"
        );
        sim.advance_ms(19_000);
        sim.turns_to_rest();
        assert_eq!(
            heads_after_open(seed, &sim),
            Vec::<u8>::new(),
            "seed {seed:#x}: nothing within the tick"
        );
        sim.advance_ms(1_100);
        sim.turns_to_rest();
        assert_eq!(
            heads_after_open(seed, &sim),
            [T_MID_KEEP_ALIVE],
            "seed {seed:#x}: one as the tick ends"
        );
        assert_eq!(listener.takes.keep_alives.load(Ordering::SeqCst), 1);
    });
}

/// A face an owner of the read team holds sends its KeepAlives at their due: a listener whose
/// lease is short and whose wait bound is long keeps its client's link up across eight
/// KeepAlives with the face owned throughout, and no owner's wait is bounded past the lease
/// though the session's idle bound is ten times it. CONTROL: an owner holds the face, and none
/// was given back since. Turned red by an owner's wait bounded past its faces' dues
/// (`Session::owned_wait_ms` leaving `Session::row_due_us` out), whose bound is then the idle
/// one: here the client's own KeepAlives, sent at the same third of the lease, end each such wait
/// early, so the bound is read where a quiet peer would leave the KeepAlive late. Run under each
/// seed of `SEEDS`, the listener's read driven as a team the world turns (`Sim::hand_team`),
/// each of its owners and its seat turned only once its wait ends on the world's clock, moved
/// 10 ms a turn.
#[cfg(all(
    wz_owners,
    wz_face_joins,
    feature = "driven-reader",
    feature = "connectivity",
    not(feature = "close-scope-link")
))]
#[test]
fn an_owned_faces_keep_alives_are_sent_at_their_due() {
    use wz_session_core::policy::ConcurrentReads;

    const LEASE_MS: u32 = 1_000;
    let keep_alives = |session: &IpEngine| session.takes.keep_alives.load(Ordering::SeqCst);
    let owned = |session: &IpEngine| {
        session.takes.faces_owned.load(Ordering::SeqCst)
            > session.takes.owned_given_back.load(Ordering::SeqCst)
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.idle_wait_ms = 10 * LEASE_MS;
                config.lease_ms = LEASE_MS.into();
            },
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_concurrent_reads(ConcurrentReads::On)
                    .expect("a build carrying concurrent-reads admits it on");
                policy
            },
        );
        let listener = sim.hand_team(engine, 1);
        let client = sim.open_handed(
            host(3),
            client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![endpoint]),
        );
        sim.turns_until("the client's face, owned", || {
            listener.faces_up() == 1 && client.faces_up() == 1 && owned(&listener)
        });
        let (sent, back) = (
            keep_alives(&listener),
            listener.takes.owned_given_back.load(Ordering::SeqCst),
        );
        let clock = sim.clock();
        let longest_us = core::cell::Cell::new(0u64);
        sim.turns_with_time(10, "eight KeepAlives, or a face lost", || {
            if let Some(wait_us) = listener.owners_wait_us(clock.now_us()) {
                longest_us.set(longest_us.get().max(wait_us));
            }
            keep_alives(&listener) >= sent + 8 || listener.faces_up() != 1 || client.faces_up() != 1
        });
        assert_eq!(
            (listener.faces_up(), client.faces_up()),
            (1, 1),
            "the link went while an owner of the team held its face"
        );
        assert_eq!(
            listener.takes.owned_given_back.load(Ordering::SeqCst),
            back,
            "CONTROL: the face stayed owned"
        );
        assert!(
            longest_us.get() <= u64::from(LEASE_MS) * 1_000,
            "an owner's wait was bounded {} us out, past the lease",
            longest_us.get()
        );
    });
}

/// When, on the world's clock, a get was answered and when its callback was let go of, each read
/// at the first wait at rest after it (`watch_the_get`).
#[derive(Clone, Default)]
struct GetSeen {
    answered: Arc<Mutex<Option<u64>>>,
    ended: Arc<Mutex<Option<u64>>>,
}

/// Have the first wait at rest after `leg`'s get was answered note when on `clock` in `seen`, and
/// the first after its callback was let go of note that too, the same wait when it was let go of
/// by then. Set from inside the wait the get is
/// asked in, so the read it was asked in, which runs on to the session's bound, is watched too.
fn watch_the_get(clock: super::sim::SetClock, leg: Arc<Mutex<Leg>>, seen: GetSeen) {
    let answered = leg.clone();
    super::sim::beside_a_later_idle_wait(
        move || !answered.lock().unwrap().replies.is_empty(),
        move || {
            let now_us = clock.now_us();
            *seen.answered.lock().unwrap() = Some(now_us);
            // The delivery that hands the timeout ends the call that held the retired row, and
            // lets its callback go there: this wait is already after it.
            if leg.lock().unwrap().ended {
                *seen.ended.lock().unwrap() = Some(now_us);
                return;
            }
            super::sim::beside_a_later_idle_wait(
                move || leg.lock().unwrap().ended,
                move || *seen.ended.lock().unwrap() = Some(clock.now_us()),
            );
        },
    );
}

/// Ask `listener` a get of 300 ms on `demo/held/x` inside the first wait of its quiet pass that
/// finds the world at rest, `also` run after it there, reading the listener as its read task
/// reads it until the get was asked: the world's clock when it was asked, its leg, and when it was
/// answered and ended (`watch_the_get`).
fn ask_in_a_quiet_wait(
    sim: &Sim,
    listener: &EngineHold<IpEngine>,
    also: impl FnOnce() + 'static,
) -> (u64, Arc<Mutex<Leg>>, GetSeen) {
    const READS: usize = 64;
    let asked = AskedGet::default();
    let seen = GetSeen::default();
    let (waiting, asking, clock, out, watched) = (
        listener.clone(),
        listener.clone(),
        sim.clock(),
        asked.clone(),
        seen.clone(),
    );
    sim.beside_idle_wait(
        move || {
            // The begun ones read first, as `tests::listen_host` reads them.
            let begun = waiting.takes.quiet_waits_begun.load(Ordering::Acquire);
            begun > waiting.takes.quiet_waits_ended.load(Ordering::Acquire)
        },
        move || {
            let mut opts = remote_get();
            opts.timeout_ms = 300;
            let (issued, leg) = ask(&*asking, "demo/held/x", &opts, None);
            assert_eq!(issued, Ok(1), "one leg, the client's");
            *out.lock().unwrap() = Some((clock.now_us(), leg.clone()));
            also();
            watch_the_get(clock, leg, watched);
        },
    );
    let mut reads = 0;
    while asked.lock().unwrap().is_none() {
        assert!(reads < READS, "the get asked inside a wait of a quiet pass");
        listener.read_as_task().expect("the session is open");
        reads += 1;
    }
    let taken = asked.lock().unwrap().take();
    let (asked_us, leg) = taken.expect("the get asked");
    (asked_us, leg, seen)
}

/// The reads the read task makes from the wait a get was asked in, `asked_us` being when on the
/// world's clock, answer the get with its timeout within its 300 ms and 1 ms of the world's clock,
/// and let its callback go by then: each wait ends by the deadline the leg lowered the
/// bookkeeping's due to, though the session's wait bound is 10 s. `seen` says when each came
/// (`watch_the_get`). CONTROL: the get answered no earlier than its deadline.
fn the_reads_end_the_get_by_its_deadline(
    listener: &EngineHold<IpEngine>,
    asked_us: u64,
    seen: &GetSeen,
) {
    const READS: usize = 64;
    let mut reads = 0;
    while seen.ended.lock().unwrap().is_none() {
        assert!(reads < READS, "the get ended by the read task's reads");
        listener.read_as_task().expect("the session is open");
        reads += 1;
    }
    let answered = *seen.answered.lock().unwrap();
    let answered_us = answered.expect("answered before it ended") - asked_us;
    assert!(
        answered_us >= 300_000,
        "CONTROL: the get answered {answered_us} us after it was asked, before its deadline"
    );
    assert!(
        answered_us <= 301_000,
        "the get answered {answered_us} us after it was asked with 300 ms"
    );
    let ended = *seen.ended.lock().unwrap();
    let ended_us = ended.expect("ended") - asked_us;
    assert!(
        ended_us <= 301_000,
        "the get's callback let go of {ended_us} us after it was asked with 300 ms"
    );
}

/// The reads after the run a get was asked in end the get by its deadline with zenoh's timeout
/// reply.
fn the_get_ends_by_its_deadline(sim: &Sim, listener: &EngineHold<IpEngine>, leg: &Arc<Mutex<Leg>>) {
    sim.reads_until(listener, "the get's deadline", || leg.lock().unwrap().ended);
    let replies = leg.lock().unwrap().replies.clone();
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0].2, b"Timeout");
}

/// A get asked while the listener's read task waits in a quiet pass ends at its deadline, though
/// the session's wait bound is long: the reads after the wait the get was asked in wait no later
/// than the bookkeeping's due the leg lowered. The listener is read as its read task reads it, the
/// client is handed to the world, and the world spends each wait that finds it at rest; inside the
/// first wait of a quiet pass the get is asked and the client puts, whose batch ends that wait as
/// it would on a host. The client keeps the query and never answers. CONTROL: the face is found
/// quiet, the get not ended before its deadline, the put heard. Turned red by a read whose wait
/// keeps the bound it was gathered at, which waits the session's bound of 10 s past the get's
/// 300 ms. Run under each seed of `SEEDS`.
#[test]
#[cfg(feature = "push")]
fn a_get_asked_during_a_quiet_read_ends_the_run_at_its_deadline() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _handed, heard) = quiet_beside_a_keeping_client(&sim);
        let putting = client.clone();
        let (asked_us, leg, seen) = ask_in_a_quiet_wait(&sim, &listener, move || {
            put(&putting, "demo/quiet/x", b"q");
        });
        the_reads_end_the_get_by_its_deadline(&listener, asked_us, &seen);
        assert!(heard.load(Ordering::SeqCst) > 0, "CONTROL: the put heard");
        the_get_ends_by_its_deadline(&sim, &listener, &leg);
    });
}

/// A read of the read task that begins after a stop ended its run reads nothing: it holds the run
/// its thread was made in (`ReaderBody::run`), so it neither gathers a wait nor takes the run
/// the stop began for its own, which would have it pass again for as long as input keeps coming
/// and the stop's join wait on it. The stop is its mark on the engine's run alone, made between
/// the task's look at its run and its read, where a thread's stop lands when the read task's
/// thread is slow to begin its read. CONTROL: the face is found quiet and a read of the run still
/// going gathers its wait. Turned red by a read that does not read its run over once seated
/// (`Session::run_over` unread by `Session::read_on_task`). Run under each seed of `SEEDS`.
#[test]
fn a_read_of_the_task_begun_after_its_stop_reads_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        let going = listener.takes.pass_gathers.load(Ordering::SeqCst);
        listener.read_as_task().expect("the session is open");
        assert!(
            listener.takes.pass_gathers.load(Ordering::SeqCst) > going,
            "CONTROL: a read of the run going gathers its wait"
        );
        let ended = listener.end_reader_run();
        let stopped = listener.takes.pass_gathers.load(Ordering::SeqCst);
        listener
            .read_as_task_of(ended)
            .expect("the session is open");
        assert_eq!(
            listener.takes.pass_gathers.load(Ordering::SeqCst),
            stopped,
            "a read of the run the stop ended gathered a wait"
        );
    });
}

/// A get asked from another thread while the listener's read task waits in a quiet pass, with
/// nothing else arriving, ends that wait through the session's wake, and the reads after it end
/// the get at its deadline: the leg lowered the bookkeeping's due and the ledger woke the read for
/// it (`Ledger::owe_leg_due`). The listener is read as its read task reads it, its wake the one
/// its open made, and the world spends each wait at rest. CONTROL: the get not ended before its
/// deadline, and then ended by it. Turned red by a get that wakes no
/// read, whose wait then spends the session's bound of 10 s past the get's 300 ms. Run under each
/// seed of `SEEDS`.
#[test]
fn a_get_asked_during_a_quiet_wait_wakes_it_and_the_run_ends_at_the_gets_deadline() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, _handed, heard) = quiet_beside_a_keeping_client(&sim);
        let (asked_us, leg, seen) = ask_in_a_quiet_wait(&sim, &listener, || {});
        assert_eq!(heard.load(Ordering::SeqCst), 0, "CONTROL: nothing put");
        the_reads_end_the_get_by_its_deadline(&listener, asked_us, &seen);
        the_get_ends_by_its_deadline(&sim, &listener, &leg);
    });
}

/// How often one read of `listener` took the session's lock.
#[cfg(not(wz_owners))]
fn quiet_read_takes(listener: &IpEngine) -> usize {
    let before = listener.takes.core.load(Ordering::SeqCst);
    SessionDrive::read(listener, false).expect("the session is open");
    listener.takes.core.load(Ordering::SeqCst) - before
}

/// Read `listener` until a quiet read of it takes the session no more.
#[cfg(not(wz_owners))]
fn read_until_untaken(listener: &IpEngine) {
    const READS: usize = 64;
    let mut reads = 0;
    while quiet_read_takes(listener) != 0 {
        assert!(reads < READS, "CONTROL: a quiet read that takes nothing");
        reads += 1;
    }
}

/// A peer's declaration on a filter of the session's changes nothing a read's wait names, so the
/// wait after it finds the session's entries as the one before left them and takes no lock
/// (`SessionWaits::KEPT`). CONTROL: the declaration is read and opens the filter. Turned red by a
/// declaration that has the next wait put them anew. Run under each seed of `SEEDS`.
// The seat's read of an established face, which no read makes where the team's threads own the
// faces (`owners`).
#[cfg(not(wz_owners))]
#[test]
fn a_wait_after_a_declaration_takes_nothing_of_the_session() {
    const READS: usize = 64;
    const KEY: &str = "demo/told/**";
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        let filter = listener
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        read_until_untaken(&listener);
        let _told = counting(&client, KEY);
        let mut reads = 0;
        while listener.write_filter_active(filter) {
            assert!(reads < READS, "CONTROL: the declaration read");
            SessionDrive::read(&*listener, false).expect("the session is open");
            reads += 1;
        }
        assert_eq!(
            quiet_read_takes(&listener),
            0,
            "the wait after the declaration took the session's lock"
        );
    });
}

/// A message read off a face leaves the session's entries of the wait after it as they were, so
/// that wait takes no lock, whichever thread's read stepped the face (`SessionWaits::KEPT`).
/// CONTROL: the put is heard. Turned red by a pass that has the next wait put them anew for each
/// face it lends another read's step (`Session::lead`). Run under each seed of `SEEDS`.
#[cfg(not(wz_owners))]
#[test]
fn a_wait_after_a_message_takes_nothing_of_the_session() {
    const READS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _handed, heard) = quiet_beside_a_keeping_client(&sim);
        read_until_untaken(&listener);
        put(&client, "demo/quiet/x", b"v");
        let mut reads = 0;
        while heard.load(Ordering::SeqCst) == 0 {
            assert!(reads < READS, "CONTROL: the put heard");
            SessionDrive::read(&*listener, false).expect("the session is open");
            reads += 1;
        }
        assert_eq!(
            quiet_read_takes(&listener),
            0,
            "the wait after the message took the session's lock"
        );
    });
}

/// A session whose wait for input is bounded at nothing, as one the application drives is, keeps
/// the session's entries of a wait for the next as one with a bound does, so the read after a
/// message takes no lock of the session (`SessionWaits::KEPT`). CONTROL: a read that takes nothing,
/// and the put heard. Turned red by entries kept under a bound of 0 read as none kept, which puts
/// them anew under the session's lock at every read (`Session::seat_wait`). Run under each seed of
/// `SEEDS`.
#[cfg(not(wz_owners))]
#[test]
fn a_read_bounded_at_nothing_keeps_the_sessions_entries() {
    const READS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |config| {
            config.idle_wait_ms = 0;
            config.lease_ms = 60_000;
        });
        let heard = counting(&listener, "demo/quiet/**");
        let client = arrived(&sim, &listener, 1, || {
            sim.open_ip_on(
                host(3),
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
            )
        });
        let _handed = sim.hand(client.clone());
        read_until_untaken(&listener);
        put(&client, "demo/quiet/x", b"v");
        let mut reads = 0;
        while heard.load(Ordering::SeqCst) == 0 {
            assert!(reads < READS, "CONTROL: the put heard");
            SessionDrive::read(&*listener, false).expect("the session is open");
            reads += 1;
        }
        assert_eq!(
            quiet_read_takes(&listener),
            0,
            "the read after the message took the session's lock"
        );
    });
}

/// A get asked from another thread while the program's own read waits ends that wait through the
/// session's wake, which the open made: no read task was started, the read is the program's
/// (`SessionDrive::read`), and the world spends each wait at rest. The client keeps the query and
/// never answers. CONTROL: the get, asked inside a wait of the read, is still open after it.
/// Turned red by a wake made only by the read task's start, or none, where the read's wait spends
/// the session's bound of 10 s past the get's 300 ms. Run under each seed of `SEEDS`.
#[test]
fn a_get_asked_during_a_programs_read_ends_its_wait() {
    const READS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, _handed, _heard) = beside_a_keeping_client(&sim);
        let asked = AskedGet::default();
        let (asking, clock, out) = (listener.clone(), sim.clock(), asked.clone());
        sim.beside_idle_wait(
            || true,
            move || {
                let mut opts = remote_get();
                opts.timeout_ms = 300;
                let (issued, leg) = ask(&*asking, "demo/held/x", &opts, None);
                assert_eq!(issued, Ok(1), "one leg, the client's");
                *out.lock().unwrap() = Some((clock.now_us(), leg));
            },
        );
        let mut reads = 0;
        while asked.lock().unwrap().is_none() {
            assert!(reads < READS, "the get asked inside a wait of a read");
            let _ = SessionDrive::read(&*listener, false);
            reads += 1;
        }
        let taken = asked.lock().unwrap().take();
        let (asked_us, leg) = taken.expect("the get asked");
        assert_eq!(
            sim.clock().now_us(),
            asked_us,
            "the read's wait spent its bound past the get asked in it"
        );
        assert!(
            !leg.lock().unwrap().ended,
            "CONTROL: the get open after the read"
        );
    });
}

/// An established face's row holds its link's lease and keep-alive due: the row's word is lent to
/// the link as it is placed, in every form (an atomic read with nothing held, a cell read under the
/// session's lock). CONTROL: the listener holds an established face. Turned red by a link that
/// keeps its due in a word of its own (`HalvesMaking::lend_due` not asked by
/// `TransportState::place_actions`, or `PumpPlace::due` given none). Run under each seed of
/// `SEEDS`.
#[test]
fn an_established_faces_row_holds_its_links_due() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        let words = listener.established_due_words();
        assert!(!words.is_empty(), "CONTROL: an established face");
        for word in words {
            assert_ne!(
                word,
                wz_session_core::due_word::NO_DUE,
                "the row holds its link's due"
            );
        }
    });
}

/// A read's wait reads every due off the rows themselves: the earliest of an established link's
/// lease and keep-alive due, which its row's word holds, and of the rows' entries, so a wait ends
/// no later than the link asks and no earlier than any row is due. CONTROL: the listener holds an
/// established face whose word holds a due. Turned red by a walk of the rows that leaves out the
/// links' words or the entries (`Session::rows_due_us`). Run under each seed of `SEEDS`.
#[test]
fn a_reads_wait_is_the_earliest_of_its_rows_entries_and_links_dues() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        let (waited_us, dues_us, entries_us) = listener.rows_wait_and_link_dues_us();
        assert!(
            dues_us.iter().any(|due_us| *due_us != u64::MAX),
            "CONTROL: an established link's due, {dues_us:?}"
        );
        let earliest_us = dues_us.iter().copied().fold(entries_us, u64::min);
        assert_eq!(
            waited_us, earliest_us,
            "the wait {waited_us} against the rows' entries {entries_us} and links' dues {dues_us:?}"
        );
    });
}

/// A link's due word left to be read anew is read off the link by whoever sits in the reader's
/// seat alone: asked while a reader sits there, the rows are due at once and the word stays, and
/// asked with the seat free the word is read and the rows are due when the link is. CONTROL: the
/// link is due later. Turned red by an asker that reads the word beside the reader
/// (`Session::rows_due_us` without its sit), whose hold of the row's slot the reader's turn
/// meets. Run under each seed of `SEEDS`.
#[cfg(all(feature = "connectivity", not(wz_owners)))]
#[test]
fn a_stale_due_word_is_read_off_its_link_in_the_readers_seat_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        let now_us = sim.clock().now_us();
        let (due_us, ..) = listener.rows_wait_and_link_dues_us();
        assert!(due_us > now_us, "CONTROL: the link is due later");
        listener.leave_due_words_stale();
        let (beside_us, ..) = listener.sit_as_reader(|| listener.rows_wait_and_link_dues_us());
        assert!(beside_us <= now_us, "due at once beside the reader");
        let (read_us, ..) = listener.rows_wait_and_link_dues_us();
        assert_eq!(read_us, due_us, "read off the link with the seat free");
    });
}

/// An established link's own work is done at the instant its row's word names, which the word alone
/// holds: the wait sleeps until then and no longer, and the turn it ends serves the link, whose
/// word then names a later one. The clock is moved off the instants the listener's 10 s wait bound
/// would end at (the CONTROL: nothing was due yet). Turned red by a wait that does not read
/// the word (`Session::row_due_us`), which sleeps past the due, and by a step that does not
/// (`Session::step_owed`, `Session::walk`), which serves nothing there. Run under each seed of
/// `SEEDS`.
// The seat's read of an established face, which no read makes where the team's threads own the
// faces (`owners`).
#[cfg(not(wz_owners))]
#[test]
fn a_links_work_is_done_at_the_instant_its_rows_word_names() {
    const READS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        sim.advance_us(437_000);
        let links_due_us = || {
            let (_, dues_us, _) = listener.rows_wait_and_link_dues_us();
            dues_us.into_iter().fold(u64::MAX, u64::min)
        };
        let (clock, due_us) = (sim.clock(), links_due_us());
        assert!(clock.now_us() < due_us, "CONTROL: nothing due yet");
        let mut reads = 0;
        while links_due_us() == due_us {
            assert!(reads < READS, "the link served at the word's due");
            SessionDrive::read(&*listener, false).expect("the session is open");
            reads += 1;
        }
        assert_eq!(
            clock.now_us(),
            due_us,
            "the link served at the instant the word named"
        );
    });
}

/// The session's own due, which every hold leaves in a word the read task reads with no take of
/// the lock, reads back as the instant it was left at, to the microsecond: a wait on the seat that
/// the word bounds ends at the due and not up to a millisecond short of it, which would cost
/// a pass that finds nothing owed. The due is a periodic job's, on whole milliseconds of the
/// clock, and the session opened 300 us past one, so the job's time lies off a millisecond of
/// the epoch the word counts from (the CONTROL), with no look owed at once. Turned red by a word
/// that holds the due in whole milliseconds of that epoch (`Timing::quiet_due_us` rounding to
/// them). Run under each seed of `SEEDS`.
#[cfg(feature = "ticker")]
#[test]
fn the_sessions_own_due_reads_back_to_the_microsecond() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.advance_us(300);
        let (listener, _client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        // The port held through the client's handshake, where the build takes one at once, was let
        // go of in the wait that found the face quiet: the next read serves the look that owes.
        listener.read_as_task().expect("the session is open");
        let id = listener
            .start_ticker(50, wz_capi_port::Tick::shared(|| true))
            .expect("the engine runs periodic jobs");
        let (left_us, read_us, epoch_us) = listener.session_due_left_and_read_us();
        assert_ne!(left_us, u64::MAX, "CONTROL: the session is due by time");
        assert_ne!(
            left_us.saturating_sub(epoch_us) % 1_000,
            0,
            "CONTROL: the due lies off a millisecond of the epoch ({epoch_us} us)"
        );
        assert!(read_us.is_some(), "CONTROL: no look is owed at once");
        assert_eq!(
            read_us,
            Some(left_us),
            "the word reads back the due the hold left"
        );
        listener.stop_ticker(id);
    });
}

/// The face table is one table: the session's record of each face lies in that face's own place
/// of the session's face table, and no table of records is kept apart. CONTROL: the
/// client's face's is held. Turned red by a face table that keeps its records apart from the rows
/// (`OwnRows` for the build's `Places`, `engine::transport`). Run under each seed of `SEEDS`.
#[test]
fn each_faces_record_lies_in_its_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        let (records, in_rows) = listener.records_in_rows();
        assert!(records >= 1, "CONTROL: the client's face's, {records}");
        assert!(in_rows, "each record lies in its row");
    });
}

/// The lend of a row's due word ends with its link: once the client closes and the listener lets
/// the link go, every row's word holds no due, though the link's halves may still be held, so a
/// write of the link let go of would show here. CONTROL: an established face's row holds its
/// link's due before the close. Turned red by a slot that lets its link go and keeps the lend
/// (`DirectFace::drop_pump` without `end_lend`), the row then keeping the old link's due. Run
/// under each seed of `SEEDS`.
#[test]
fn a_rows_due_word_holds_no_due_once_its_link_is_let_go() {
    const READS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        assert!(
            listener
                .row_due_words()
                .iter()
                .any(|word| *word != wz_session_core::due_word::NO_DUE),
            "CONTROL: a row holds its link's due"
        );
        SessionDrive::close(&*client);
        let mut reads = 0;
        while !listener.established_due_words().is_empty() || listener.faces_up() != 0 {
            assert!(reads < READS, "the listener let the link go");
            listener.read_as_task().expect("the session is open");
            reads += 1;
        }
        assert!(
            listener
                .row_due_words()
                .iter()
                .all(|word| *word == wz_session_core::due_word::NO_DUE),
            "every row took its word back: {:?}",
            listener.row_due_words()
        );
    });
}

/// A link whose peer closes it while the listener's reads wait on the seat is looked at by the
/// read whose step took the close: no read returns with a face whose link it ended and did not
/// look at, and the face is let go. CONTROL: the face was found quiet, and a read of the close
/// gathered its wait. Turned red by a turn with no look after a step that ended the link
/// (`Session::row_turn` reading only the life's due before it looks). Run under each seed of
/// `SEEDS`.
// The seat's quiet read of an established face, which no read makes where the team's threads
// own the faces (`owners`).
#[cfg(not(wz_owners))]
#[test]
fn a_close_a_read_on_the_seat_reads_is_looked_at_by_that_read() {
    const READS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        assert_eq!(listener.quiet_faces(), 1, "CONTROL: the face found quiet");
        SessionDrive::close(&*client);
        let mut reads = 0;
        let seat_before = listener.takes.pass_gathers.load(Ordering::SeqCst);
        while listener.faces_up() != 0 {
            assert!(
                reads < READS,
                "the listener let the link go (seed {seed:#x})"
            );
            listener.read_as_task().expect("the session is open");
            reads += 1;
            assert_eq!(
                listener.faces_ended_unlooked(),
                0,
                "read {reads} left a face whose link it ended unlooked (seed {seed:#x})"
            );
        }
        assert!(
            listener.takes.pass_gathers.load(Ordering::SeqCst) > seat_before,
            "CONTROL: a read of the close gathered its wait (seed {seed:#x})"
        );
    });
}

/// A row a face left holds none of its link's receive once the link is let go of, and the next
/// face's placement writes its pump where the last one lay: the receive is the row's own, written
/// in place and dropped where it lies (`drop_receive`). CONTROL: the first face's row holds its
/// pump. Turned red by a let go that leaves the pump and what its steps are handed in the row
/// (`DirectFace::drop_pump` without its `drop_receive`). Run under each seed of `SEEDS`, every
/// session handed to the world.
#[test]
fn a_row_its_link_left_holds_no_receive_and_the_next_is_written_where_it_lay() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| config.max_faces = 1);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("CONTROL: the first face", || listener.faces_up() == 1);
        let (pump, holds) = listener.row_receive(0).expect("the face's row is made");
        let pump = pump.expect("CONTROL: the face's row holds its pump");
        assert!(holds, "CONTROL: the face's row holds its link's receive");
        drop(first);
        sim.turns_until("the first face to go", || {
            listener.faces_up() == 0 && listener.walked_rows() == 0
        });
        assert_eq!(
            listener.row_receive(0),
            Some((None, false)),
            "the row the face left holds none of its link's receive"
        );
        let second = world_client(&sim, &endpoint, 5, 0xc2);
        sim.turns_until("the second face, in the row the first left", || {
            listener.faces_up() == 1
        });
        assert_eq!(
            listener.row_receive(0),
            Some((Some(pump), true)),
            "the next face's pump lies where the last one lay"
        );
        drop(second);
    });
}

/// The earliest due over the rows moves when a row goes: of two faces due at different times, the
/// earlier one's going leaves its row due never once its link is let go of (its face stops
/// standing as the peer's Close is read, before the link drains), and the read then waits for the
/// later one. CONTROL: the faces are due apart, the earlier first, once the
/// step after each face's coming up read its link's due (a due re-armed is due at once, read by
/// the next step), and the read waits no later than it. Turned red by a link let go of with its
/// row's entries armed
/// (`DirectFace::drop_pump` without its clear), which holds the read's wait at the due of the
/// face that went. Run under each seed of `SEEDS`, every session handed to the world.
#[test]
fn the_earliest_due_moves_when_a_row_goes() {
    const GAP_MS: u64 = 500;
    const TURNS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |_| {});
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        sim.turns_until("CONTROL: the first face", || listener.faces_up() == 1);
        // A link paces its keep-alive after its last send, and a client's first tick after its
        // establishment sends: moved past here, so the first face is due by what it sent before the
        // gap and not again as the second comes.
        sim.advance_ms(1);
        sim.turns_to_rest();
        sim.advance_ms(GAP_MS);
        let second = world_client(&sim, &endpoint, 5, 0xc2);
        sim.turns_until("CONTROL: the second face, its due read by its step", || {
            listener.faces_up() == 2 && listener.row_dues()[1] > sim.clock().now_us()
        });
        let dues = listener.row_dues();
        let (first_due, second_due) = (dues[0], dues[1]);
        assert!(
            first_due < second_due && second_due != u64::MAX,
            "CONTROL: the faces are due apart, the first earlier: {dues:?}"
        );
        let (waited, _) = listener.faces_due_waited_and_held();
        assert!(
            waited <= first_due,
            "CONTROL: the read waits no later than the earlier face: {waited} > {first_due}"
        );
        drop(first);
        sim.turns_until("the first face to go and its link let go of", || {
            listener.faces_up() == 1
                && listener
                    .row_receive(0)
                    .is_some_and(|(pump, _)| pump.is_none())
        });
        assert_eq!(
            listener.row_dues()[0],
            u64::MAX,
            "the row the face left is due never"
        );
        let now_us = sim.clock().now_us();
        if first_due > now_us {
            sim.advance_ms((first_due - now_us).div_ceil(1000));
        }
        let mut turns = 0;
        loop {
            let (waited, held) = listener.faces_due_waited_and_held();
            if waited == held {
                assert!(
                    held > first_due,
                    "the read waits for the later face: {held} <= {first_due}"
                );
                break;
            }
            assert!(
                turns < TURNS,
                "the read waits for the later face: {waited} against {held}"
            );
            sim.turn();
            turns += 1;
        }
        drop(second);
    });
}

/// A departed face's place, kept for the tokens its lost link still owes the liveliness
/// subscribers, holds nothing of the link: no link in its record, none of what the link's peer said
/// of itself, and no link its row's gate resolves. Read from inside the retraction's callback,
/// which the session hands while the place is kept. CONTROL: a retraction is handed while a
/// departed place is kept. Turned red by a loss that keeps the peer's facts
/// (`EngineHalf::lose_face_link` without its `facts = None`). Run under each seed of `SEEDS`,
/// every session handed to the world.
#[cfg(feature = "liveliness")]
#[test]
fn a_departed_face_kept_for_its_tokens_holds_nothing_of_its_link() {
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
    type Holder = EngineHold<IpEngine>;
    // Each departed place a retraction's callback found: its place, and whether it held a link,
    // the peer's facts and a live gate.
    // `None` where the callback found the session gone, which no retraction of this test may.
    type Seen = Arc<Mutex<Vec<Option<Vec<(usize, bool, bool, bool)>>>>>;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |_| {});
        let puts = Arc::new(AtomicUsize::new(0));
        let seen: Seen = Arc::default();
        let session = <Holder as wz_capi_port::EngineHolder>::downgrade(listener.holder());
        let (into, put) = (seen.clone(), puts.clone());
        listener
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    wz_capi_port::LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        if sample.kind != LivelinessSampleKind::Delete {
                            put.fetch_add(1, Ordering::SeqCst);
                            return;
                        }
                        let places = <Holder as wz_capi_port::EngineHolder>::upgrade(&session).map(
                            |engine| {
                                engine
                                    .departed_places()
                                    .iter()
                                    .map(|p| (p.at, p.link_held, p.facts_held, p.gate_live))
                                    .collect()
                            },
                        );
                        into.lock().unwrap().push(places);
                    }),
                ),
            )
            .expect("the listener declares its liveliness subscriber");
        let at: SocketAddr = endpoint
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let client = sim.tcp_stand_in_dialling(host(3), at, 0xc1, WhatAmI::Client);
        sim.turns_until("CONTROL: the client's face", || listener.faces_up() == 1);
        // The client's own end of the handshake completes after the listener's: its declarations
        // are sent once the world rests.
        sim.turns_to_rest();
        client.send(super::Command::DeclareToken(1, "demo/t/a"));
        client.send(super::Command::DeclareToken(2, "demo/t/b"));
        sim.turns_until("the client's tokens to be heard", || {
            puts.load(Ordering::SeqCst) == 2
        });
        client.send(super::Command::Close);
        sim.turns_until("the client's tokens to be retracted", || {
            seen.lock().unwrap().len() == 2
        });
        let seen = seen.lock().unwrap().clone();
        assert!(
            seen.iter().all(Option::is_some),
            "each retraction's callback found its session: {seen:?}"
        );
        assert!(
            seen.iter().flatten().any(|places| !places.is_empty()),
            "CONTROL: a retraction is handed while the departed place is kept: {seen:?}"
        );
        for (at, link, facts, gate) in seen.iter().flatten().flatten().copied() {
            assert!(!link, "the departed place {at} holds no link");
            assert!(
                !facts,
                "the departed place {at} holds none of the peer's facts"
            );
            assert!(!gate, "the departed place {at}'s gate resolves no link");
        }
    });
}

/// A write filter of `listener`'s on `demo/late/**` with a matching listener on it, and what that
/// listener was told, each with the world's clock then: what its own declaration owes the session
/// served, and its faces quiet.
fn watched_filter(sim: &Sim, listener: &IpEngine) -> Arc<wz_host_sync::Mutex<Vec<(bool, u64)>>> {
    let filter = listener
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/late/**",
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let told = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
    let (into, clock) = (told.clone(), sim.clock());
    listener
        .declare_filter_matching_listener(
            filter,
            wz_capi_port::MatchingSink::shared(move |matching| {
                into.lock().push((matching, clock.now_us()));
            }),
        )
        .expect("a session with rows left declares");
    listener.read_as_task().expect("the session is open");
    read_until_quiet(listener, 1);
    told
}

/// A peer's declaration that opens a filter tells the filter's matching listener in the step that
/// read it, by the hold that judged the filters, and owes the session's own entry nothing: neither
/// that entry nor a look at the face runs for it. The client declares a subscriber while the
/// listener is quiet, which lands in the listener's link at once. CONTROL: the read's quiet pass
/// waited and its wait came back at the declaration. Turned red by a write of
/// the faces' tables that owes the bookkeeping (`Timing::quiet_due_us`), by a verdict judged with
/// no listener's status read beside it (`Declarations::write_verdicts_at`), or by a step that lets
/// go of the declaration's hold without telling (`DirectSink::let_go`, and in a build that steps a
/// link under the session's lock `DirectSink::tell_moved`), whose listener the session's entry
/// tells. Run under each seed of `SEEDS`.
#[test]
fn a_declaration_a_step_reads_tells_its_listener_and_owes_the_sessions_entry_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _handed, _heard) = beside_a_keeping_client(&sim);
        let told = watched_filter(&sim, &listener);
        assert!(told.lock().is_empty(), "CONTROL: no match yet");
        let ready = listener.takes.quiet_ends_ready.load(Ordering::Acquire);
        let services = listener.services();
        let turns = listener.takes.session_turns.load(Ordering::Relaxed);
        let looks = looks_of(&listener);
        let before = sim.clock().now_us();
        let _late = counting(&client, "demo/late/**");
        listener.read_as_task().expect("the session is open");
        assert!(
            listener.takes.quiet_ends_ready.load(Ordering::Acquire) > ready,
            "CONTROL: the quiet pass's wait came back at the declaration"
        );
        assert_eq!(
            *told.lock(),
            [(true, before)],
            "the listener was told with no wait"
        );
        assert_eq!(listener.services(), services, "the bookkeeping ran");
        assert_eq!(
            listener.takes.session_turns.load(Ordering::Relaxed),
            turns,
            "the session's own entry ran"
        );
        assert_eq!(looks_of(&listener), looks, "a look at the face was made");
    });
}

/// A filter whose last peer's link goes tells its matching listener so once, though the hold that
/// took the link down tells no one itself: what it left owed is the session's due, which the
/// session's own entry pays. CONTROL: the listener was told the match before. Turned red by a due
/// that does not read what a hold left owed (`Timing::quiet_due_us`), or by an entry that serves
/// it and tells no one (`Session::serve_session`). Run under each seed of `SEEDS`.
#[test]
fn a_lost_link_tells_the_listener_its_match_ended() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _handed, _heard) = beside_a_keeping_client(&sim);
        let told = watched_filter(&sim, &listener);
        let _late = counting(&client, "demo/late/**");
        listener.read_as_task().expect("the session is open");
        let told = || told.lock().iter().map(|told| told.0).collect::<Vec<_>>();
        assert_eq!(told(), [true], "CONTROL: told the match");
        SessionDrive::close(&*client);
        const READS: usize = 64;
        let mut reads = 0;
        while told().len() < 2 {
            assert!(reads < READS, "told the match's end");
            listener.read_as_task().expect("the session is open");
            reads += 1;
        }
        assert_eq!(told(), [true, false]);
    });
}

/// The looks a read made at its faces' lives, at the walk's turn or after the step.
fn looks_of(session: &IpEngine) -> usize {
    session.takes.face_turns.load(Ordering::Relaxed)
        + session.takes.walk_looks.load(Ordering::Relaxed)
}

/// A read of the read task on a quiet world ends where its wait ran the read's whole bound and
/// found nothing, as zenoh-pico's read returns at its socket's timeout, with no look at the face:
/// the read task's body reads again, up to the read whose wait spent its bound: a wait the world
/// lets pass finds nothing with the clock standing, and ends its read as well. A wait bounded at
/// nothing ends none. CONTROL: the face found quiet, its life's entry at no time. Turned red by a
/// pass that goes on past a wait that found nothing (`idle` unread by `Session::pump_wait`), whose
/// read never returns on a quiet world, or by one that ends at a poll, whose wait is asked with no
/// time. Run under each seed of `SEEDS`.
#[test]
fn a_read_task_read_on_a_quiet_world_ends_when_its_wait_finds_nothing() {
    const READS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _client, _handed, _heard) = quiet_beside_a_keeping_client(&sim);
        assert_eq!(listener.quiet_faces(), 1, "CONTROL: the face found quiet");
        let ends = listener.takes.bound_ends.load(Ordering::Relaxed);
        let looks = looks_of(&listener);
        let before = sim.clock().now_us();
        let mut reads = 0;
        while sim.clock().now_us() == before {
            assert!(reads < READS, "a read's wait spent its bound");
            sim.take_waits();
            listener.read_as_task().expect("the session is open");
            reads += 1;
            assert_eq!(
                listener.takes.bound_ends.load(Ordering::Relaxed),
                ends + reads,
                "the read ended at a wait that found nothing"
            );
            assert!(
                sim.take_waits()
                    .last()
                    .is_some_and(|&bound_us| bound_us > 0),
                "the wait that ended the read had time to spend"
            );
        }
        assert_eq!(looks_of(&listener), looks, "no look at the face");
    });
}

/// A listener of the world holding two clients' faces, every message written as it is sent, after
/// `declare` ran on each client and the world came to rest: the listener, the clients in the
/// order they dialled, and where the first client's stream is bound on its host, which a test ends
/// (`Sim::end_stream_at`).
#[cfg(all(feature = "link-report", feature = "push"))]
fn two_faces_written_as_sent(
    sim: &Sim,
    declare: impl Fn(&IpEngine),
) -> (HandedSession, [HandedSession; 2], SocketAddr) {
    let (listener, endpoint) = world_listening(sim, |config| {
        config.max_faces = 2;
        config.tx_queue.batching = false;
    });
    let clients = [
        world_client(sim, &endpoint, 3, 0xc1),
        world_client(sim, &endpoint, 4, 0xc2),
    ];
    for client in &clients {
        declare(client);
    }
    sim.turns_until("two faces", || listener.faces_up() == 2);
    sim.turns_to_rest();
    let at: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let first = sim
        .dialled_from(host(3), at)
        .expect("the first client dialled the listener");
    (listener, clients, first)
}

/// What `report` noted of the face whose peer is the client `id`: its outcome and each reason it
/// was told; `None` where no entry names that peer.
#[cfg(all(feature = "link-report", feature = "push"))]
fn noted_for(
    report: &super::get::Reported,
    id: u8,
) -> Option<(
    wz_session_core::link_report::LinkOutcome,
    Vec<wz_session_core::link_report::LinkReason>,
)> {
    let entries = report.entries();
    let at = entries.iter().position(|entry| entry.1 == config_zid(id))?;
    let reasons = report
        .reasons()
        .into_iter()
        .filter(|(entry, _)| *entry == at)
        .map(|(_, reason)| reason)
        .collect();
    Some((entries[at].2, reasons))
}

/// A put on two faces whose first face's stream ended under it, before any read of the listener's
/// found the end, is reported cut off by its link's end on that face, and sent on the other, told
/// no reason, while the put answers the program as it did with both links
/// up. Three puts: the first with both streams whole (the CONTROL: both sent, no reason); the
/// second once the first client's stream ended both ways (`Sim::end_stream_at`), whose leg's own
/// write in its call finds the end and closes that link's sends, the leg answered as taken; the
/// third, whose leg finds those sends already closed and is refused at the link's gate. Turned red
/// by a leg settled as sent although its link ended within the call that sent it
/// (`ReportedLegs::settle_on` reading the link's sends only for a send it took nothing of), by one
/// refused at the gate settled as another outcome, or by a put whose answer changes once a link ended. The
/// CONTROL past the puts is the second client hearing all three. Run under each seed of `SEEDS`,
/// every session handed to the world.
#[cfg(all(feature = "push", wz_write_reports))]
#[test]
fn a_put_whose_faces_stream_ended_under_it_is_reported_aborted_on_that_face_alone() {
    use wz_session_core::link_report::LinkOutcome;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let heard = Mutex::new(Vec::new());
        let (listener, _clients, cut) = two_faces_written_as_sent(&sim, |client| {
            heard.lock().unwrap().push(counting(client, "demo/cut/**"));
        });
        let put = |report: &super::get::Reported| {
            listener.publish_on_wire_all(
                "demo/cut/put",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_link_report(report),
            )
        };
        let whole = super::get::Reported::with_room(2);
        let answered = put(&whole);
        assert_eq!(
            (noted_for(&whole, 0xc1), noted_for(&whole, 0xc2)),
            (
                Some((LinkOutcome::Sent, vec![])),
                Some((LinkOutcome::Sent, vec![])),
            ),
            "CONTROL: seed {seed:#x}: both links up, the put {answered:?}, {} faces up: {:?}",
            listener.faces_up(),
            whole.entries()
        );
        sim.end_stream_at(cut);
        for put_of in ["ended within its call", "refused at the closed gate"] {
            let report = super::get::Reported::with_room(2);
            assert_eq!(
                put(&report),
                answered,
                "seed {seed:#x}: the put {put_of} answers as with both links up"
            );
            assert_eq!(
                (noted_for(&report, 0xc1), noted_for(&report, 0xc2)),
                (
                    Some((LinkOutcome::Aborted, vec![])),
                    Some((LinkOutcome::Sent, vec![])),
                ),
                "seed {seed:#x}: the put {put_of}: {:?}, {:?}",
                report.entries(),
                report.reasons()
            );
        }
        let heard = heard.into_inner().unwrap();
        sim.turns_until("CONTROL: the second client to hear the three puts", || {
            heard[1].load(Ordering::SeqCst) == 3
        });
    });
}

/// A put the program's batch window holds is reported cut off on a face whose link ended within
/// the call that sent it, though nothing of the put itself was written there: the put before it
/// fills more than half of each face's batch, and the window holds it unwritten (the CONTROL: the
/// second client hears nothing of it while the world rests); the first client's stream then ends
/// both ways (`Sim::end_stream_at`), and the put after it, as long, does not fit beside it, so its
/// call writes the held batch, which finds the end and closes that link's sends. The put is
/// reported cut off by its link's end on that face, as it will not leave by that link, and sent
/// on the other, told no reason. Turned red by a leg settled as sent
/// because its link took it into the place, although the link ended within the call
/// (`ReportedLegs::settle_on`). The CONTROL past the puts is the second client hearing both once the
/// window stops. Run under each seed of `SEEDS`, every session handed to the world.
#[cfg(all(feature = "push", wz_write_reports))]
#[test]
fn a_put_a_window_holds_is_reported_aborted_where_its_call_wrote_a_batch_into_the_links_end() {
    use wz_session_core::link_report::LinkOutcome;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let heard = Mutex::new(Vec::new());
        let (listener, _clients, cut) = two_faces_written_as_sent(&sim, |client| {
            heard.lock().unwrap().push(counting(client, "demo/cut/**"));
        });
        let heard = heard.into_inner().unwrap();
        let past_half =
            vec![0x5a; usize::from(super::params(WhatAmI::Client, 0xc1).batch_size) / 2];
        let put = |report: &super::get::Reported| {
            listener.publish_on_wire_all(
                "demo/cut/put",
                &WireKey::literal(),
                &past_half,
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_link_report(report),
            )
        };
        assert_eq!(
            listener.batch_all(BatchStep::Start),
            2,
            "each face's link opens a window"
        );
        let held = super::get::Reported::with_room(2);
        let answered = put(&held);
        assert_eq!(
            (noted_for(&held, 0xc1), noted_for(&held, 0xc2)),
            (
                Some((LinkOutcome::Sent, vec![])),
                Some((LinkOutcome::Sent, vec![])),
            ),
            "CONTROL: seed {seed:#x}: the held put, both links up"
        );
        sim.turns_to_rest();
        assert_eq!(
            heard[1].load(Ordering::SeqCst),
            0,
            "CONTROL: seed {seed:#x}: the window holds the first put unwritten"
        );
        sim.end_stream_at(cut);
        let report = super::get::Reported::with_room(2);
        assert_eq!(
            put(&report),
            answered,
            "seed {seed:#x}: the put answers as with both links up"
        );
        assert_eq!(
            (noted_for(&report, 0xc1), noted_for(&report, 0xc2)),
            (
                Some((LinkOutcome::Aborted, vec![])),
                Some((LinkOutcome::Sent, vec![])),
            ),
            "seed {seed:#x}: {:?}, {:?}",
            report.entries(),
            report.reasons()
        );
        let _ = listener.batch_all(BatchStep::Stop);
        sim.turns_until("CONTROL: the second client to hear both puts", || {
            heard[1].load(Ordering::SeqCst) == 2
        });
    });
}

/// A get on two faces whose first face's stream ended under it, before any read of the listener's
/// found the end, is reported cut off by its link's end on that face, and sent on the other, told
/// no reason, in each form of the session's locks: noted in the hold that decides it (the one-lock
/// form, `ReportedLegs::note_face`) as settled at its write after it (`ReportedLegs::settle`). Three gets: the first with both streams whole (the
/// CONTROL: both legs issued and sent); the second once the first client's stream ended both ways
/// (`Sim::end_stream_at`), whose request's own write in its call finds the end and closes that
/// link's sends, its leg taken and issued as the program is answered with both links up; the third,
/// whose leg finds those sends already closed, is refused at the link's gate and not issued.
/// Turned red by a leg noted or settled as sent although its link ended within the call that sent
/// it (`GetSend::send_to` reading the link's sends only for a request it took nothing of), or by
/// one refused at the gate noted as another outcome. Run under each seed of `SEEDS`, every session handed to
/// the world.
#[cfg(all(feature = "link-report", feature = "push"))]
#[test]
fn a_get_whose_faces_stream_ended_under_it_is_reported_aborted_on_that_face_alone() {
    use wz_session_core::link_report::LinkOutcome;
    use wz_session_core::query_mode::QueryTarget;
    use wz_session_core::query_options::QueryOptionsOf;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _clients, cut) = two_faces_written_as_sent(&sim, |client| {
            client
                .declare_entity_on_wire(
                    "demo/cut/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        QueryableSink::shared(
                            |_query: &QueryRef<'_>,
                             _row: QueryRow,
                             _queryable: wz_capi_port::QblId| {},
                        ),
                    ),
                )
                .expect("the client declares its queryable");
        });
        let get = |report: &super::get::Reported| {
            let opts: QueryOptionsOf<'_> = remote_get().with_target(QueryTarget::All);
            ask(
                &listener,
                "demo/cut/q",
                &opts.with_link_report(report),
                None,
            )
            .0
        };
        let whole = super::get::Reported::with_room(2);
        assert_eq!(get(&whole), Ok(2), "CONTROL: seed {seed:#x}: a leg a face");
        assert_eq!(
            (noted_for(&whole, 0xc1), noted_for(&whole, 0xc2)),
            (
                Some((LinkOutcome::Sent, vec![])),
                Some((LinkOutcome::Sent, vec![])),
            ),
            "CONTROL: seed {seed:#x}: both links up"
        );
        sim.end_stream_at(cut);
        for (get_of, issued) in [
            ("ended within its call", Ok(2)),
            ("refused at the closed gate", Ok(1)),
        ] {
            let report = super::get::Reported::with_room(2);
            assert_eq!(get(&report), issued, "seed {seed:#x}: the get {get_of}");
            assert_eq!(
                (noted_for(&report, 0xc1), noted_for(&report, 0xc2)),
                (
                    Some((LinkOutcome::Aborted, vec![])),
                    Some((LinkOutcome::Sent, vec![])),
                ),
                "seed {seed:#x}: the get {get_of}: {:?}, {:?}",
                report.entries(),
                report.reasons()
            );
        }
    });
}

/// What one side of a round trip made where the team's owners own the faces (`owners`): the
/// takes of the session's lock, the waits its owners made on their sets, the waits its seat made,
/// the reads, the writes, the tries of a face's read slot, the faces turned whole, the walks of
/// the rows and the readings of the faces' dues.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "push",
    feature = "std",
    not(wz_one_lock)
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OwnedWork {
    /// Takes of the session's lock (`Takes::core`).
    takes: usize,
    /// Waits of the owners on their sets (`Takes::owner_waits`).
    waits: usize,
    /// Waits the seat made (`Takes::polls`): none, as no message is the seat's.
    seat_waits: usize,
    /// Takes of the pump (`Takes::pump_reads`): one `recv` each.
    reads: usize,
    /// Faces' send places a put tried for its leg (`Takes::place_tries`): one `send` each.
    writes: usize,
    /// Tries of a face's read slot (`Takes::read_slot_takes`).
    slots: usize,
    /// Faces turned whole (`Takes::face_turns`).
    turns: usize,
    /// Passes that walked the rows to turn them (`Takes::face_passes`): none, as an owner steps
    /// its face by its row.
    walks: usize,
    /// Readings of the faces' dues for a wait gathered whole (`Takes::pass_wait_dues`): none, as
    /// an owner bounds its wait by its own faces' dues.
    face_dues: usize,
    /// Readings of the session's own due (`Session::due_readings`): none, as no hold of the
    /// trip changes what it is read off.
    dues: usize,
}

#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "push",
    feature = "std",
    not(wz_one_lock)
))]
impl OwnedWork {
    /// What `side` counted of itself so far.
    fn of(side: &IpEngine) -> Self {
        let read = |count: &AtomicUsize| count.load(Ordering::SeqCst);
        let takes = &side.takes;
        Self {
            takes: read(&takes.core),
            waits: read(&takes.owner_waits),
            seat_waits: read(&takes.polls),
            reads: read(&takes.pump_reads),
            writes: read(&takes.place_tries),
            slots: read(&takes.read_slot_takes),
            turns: read(&takes.face_turns),
            walks: read(&takes.face_passes),
            face_dues: read(&takes.pass_wait_dues),
            dues: side.due_readings(),
        }
    }

    /// What was made between `before` and this reading.
    fn since(self, before: Self) -> Self {
        Self {
            takes: self.takes - before.takes,
            waits: self.waits - before.waits,
            seat_waits: self.seat_waits - before.seat_waits,
            reads: self.reads - before.reads,
            writes: self.writes - before.writes,
            slots: self.slots - before.slots,
            turns: self.turns - before.turns,
            walks: self.walks - before.walks,
            face_dues: self.face_dues - before.face_dues,
            dues: self.dues - before.dues,
        }
    }
}

/// One rest of the world in a run of owned round trips (`owned_trips`): what the side's team had
/// made, its takes of the session's lock since its callback last returned, the answers the asking
/// side had heard, and whether the side's face was owned by an owner of its team.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "push",
    feature = "std",
    not(wz_one_lock)
))]
struct OwnedRest {
    work: OwnedWork,
    after_callback: usize,
    heard: usize,
    owned: bool,
    /// The side's takes of the session's lock by the place in the source that made them
    /// (`Takes::live_sites`), for a trip that costs other than it should to name them.
    sites: std::collections::BTreeMap<(&'static str, u32), usize>,
}

/// The takes of the session's lock a trip made between the rests `before` and `after`, by the
/// place in the source that made them.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "push",
    feature = "std",
    not(wz_one_lock)
))]
fn sites_between(before: &OwnedRest, after: &OwnedRest) -> Vec<(&'static str, u32, usize)> {
    after
        .sites
        .iter()
        .filter_map(|(&(file, line), &n)| {
            let was = before.sites.get(&(file, line)).copied().unwrap_or(0);
            (n > was).then_some((file, line, n - was))
        })
        .collect()
}

/// The rests of `trips` round trips in the world of `seed` between two sessions whose faces their
/// teams' owners own, the asking side's seat read as the read task reads it where `asking`, the
/// answering side's otherwise (`Sim::hand_owners`, `Sim::read_task_at_each_rest`), the other
/// side's team driven by the world (`Sim::hand_team`): a listener answers each sample on `PING`
/// with a put on `PONG` from its callback, and a client asks inside the read's wait at each rest
/// and hears the answer. The first rest, after the declarations, is where the client knows the
/// listener's subscriber. With them how many answers the listener's session refused and whether
/// the client knew the subscriber at the first rest.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "push",
    feature = "std",
    not(wz_one_lock)
))]
fn owned_trips(seed: u64, asking: bool, trips: usize) -> (Vec<OwnedRest>, usize, bool) {
    use wz_session_core::policy::ConcurrentReads;

    const PING: &str = "demo/rtt/ping";
    const PONG: &str = "demo/rtt/pong";
    let concurrently = |config: &CoopConfig| {
        let mut policy = crate::engine::resolve_policy(config);
        policy
            .select_concurrent_reads(ConcurrentReads::On)
            .expect("a build carrying concurrent-reads admits it on");
        policy
    };
    let sim = Sim::new(seed);
    let (engine, endpoint) = world_listener_under(
        &sim,
        SESSION_HOST,
        |config| {
            config.idle_wait_ms = 60_000;
            config.lease_ms = 60_000;
        },
        concurrently,
    );
    let config = client_config()
        .with(|config| CoopConfig {
            idle_wait_ms: 60_000,
            lease_ms: 60_000,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xc1),
            ..asks
        })
        .dial(vec![endpoint]);
    let policy = concurrently(&config);
    let open = |sim: &Sim| {
        sim.open_ip_keyed(host(3), config, policy, crate::OpenKeyIds::none())
            .expect("the client opens")
    };
    // The side read as its read task is handed once the other answers its open, so the world
    // turns its team's owners and its seat is the test's.
    let (pong_hold, ping_hold, pong, ping) = if asking {
        let pong_hold = engine.clone();
        let pong = sim.hand_team(engine, 1);
        let client = open(&sim);
        (pong_hold, client.clone(), pong, sim.hand_owners(client, 1))
    } else {
        let client = arrived(&sim, &engine, 1, || open(&sim));
        let ping = sim.hand_team(client.clone(), 1);
        (engine.clone(), client, sim.hand_owners(engine, 1), ping)
    };
    // Each side's takes of the session's lock as its callback returned.
    let (ping_after, pong_after) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let unanswered = Arc::new(AtomicUsize::new(0));
    let answering = EngineHold::downgrade(&pong_hold);
    let (after, refused) = (pong_after.clone(), unanswered.clone());
    pong.declare_entity_on_wire(
        PING,
        WireKey::literal(),
        None,
        wz_capi_port::ListenerAsk::subscriber(
            Locality::Any,
            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                let Some(engine) = answering.upgrade() else {
                    return;
                };
                let remote = PublishOptions::put().with_locality(Locality::Remote);
                if engine
                    .publish_on_wire_all(PONG, &WireKey::literal(), sample.payload, &remote)
                    .is_err()
                {
                    refused.fetch_add(1, Ordering::SeqCst);
                }
                after.store(engine.takes.core.load(Ordering::SeqCst), Ordering::SeqCst);
            }),
        ),
    )
    .expect("the listener declares the subscriber");
    let heard = Arc::new(AtomicUsize::new(0));
    let asker = EngineHold::downgrade(&ping_hold);
    let (after, count) = (ping_after.clone(), heard.clone());
    ping.declare_entity_on_wire(
        PONG,
        WireKey::literal(),
        None,
        wz_capi_port::ListenerAsk::subscriber(
            Locality::Any,
            SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                if let Some(engine) = asker.upgrade() {
                    after.store(engine.takes.core.load(Ordering::SeqCst), Ordering::SeqCst);
                }
                count.fetch_add(1, Ordering::SeqCst);
            }),
        ),
    )
    .expect("the client declares the subscriber");
    let filter = ping
        .declare_write_filter(
            FilterPlane::Subscribers,
            PING,
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("the client declares a write filter")
        .id;
    let (read, read_after) = if asking {
        (ping_hold.clone(), ping_after)
    } else {
        (pong_hold.clone(), pong_after)
    };
    let rests = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let known = std::rc::Rc::new(core::cell::Cell::new(false));
    read.takes.track_sites.store(true, Ordering::SeqCst);
    let (side, asks, record, knew) = (
        read.clone(),
        ping_hold.clone(),
        rests.clone(),
        known.clone(),
    );
    sim.read_task_at_each_rest(&read, move |rest| {
        if rest == 0 {
            knew.set(!asks.write_filter_active(filter));
            asks.undeclare_write_filter(filter);
            return true;
        }
        let took = side.takes.core.load(Ordering::SeqCst);
        record.borrow_mut().push(OwnedRest {
            work: OwnedWork::of(&side),
            after_callback: took - read_after.load(Ordering::SeqCst),
            heard: heard.load(Ordering::SeqCst),
            owned: side.takes.faces_owned.load(Ordering::SeqCst)
                > side.takes.owned_given_back.load(Ordering::SeqCst),
            sites: side.takes.live_sites.lock().clone(),
        });
        if rest == trips + 1 {
            return false;
        }
        put(&asks, PING, b"p");
        true
    });
    drop((ping, pong));
    let rests = rests.take();
    (rests, unanswered.load(Ordering::SeqCst), known.get())
}

/// A steady round trip where the team's owners own the faces costs each side one wait of the
/// owner of its face on its set, one take of the session's lock (the put's decision: the owner
/// hands the sample with nothing of the session held, where zenoh-pico takes its session's mutexes
/// for the dispatch as well), and one read, one write and one try of the face's read slot, with
/// no wait or pass of the read task's seat, no walk of the rows and no reading of the faces' dues
/// for a gathered wait, and the owner takes no lock after its callback returned, as upstream's
/// receive task of a link reads it with one wait and one read
/// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `async fn rx_task(`), with no face
/// turned whole. A listener answers each sample on `PING` with a put on `PONG` from its callback;
/// a client asks and hears the answer. Each side is measured in a world of its own, its seat read
/// as the read task reads it on the test's thread and its owners turned by the world each only
/// once its wait would end (`Sim::hand_owners`), the other side's team driven by the world; the
/// clock stands still, so each trip, from one rest of the world to the next, counts the work its
/// two messages caused and nothing a schedule of the host added. CONTROL: the client knew the
/// listener's subscriber, each side's face owned, each answer heard by the rest after its put,
/// and every answer taken by the listener's session. Turned red by a message the seat waits for
/// or passes over (a face left with the seat, `Session::give_owner`), a second wait of the owner
/// (a wait bounded at nothing, `Session::owned_wait_ms`), a turn whole or a walk of the rows a
/// message costs (`Session::step_lent` reached as a gathered pass), a lock take more or less
/// (`Session::session_turn` taking the lock where the session's entry did not come), or a run's
/// end that takes the lock after the callback (`DirectSink::drain_pushes`). Run under each seed of
/// `SEEDS`.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "push",
    feature = "std",
    not(wz_one_lock)
))]
#[test]
fn an_owned_round_trip_costs_each_side_one_wait_one_read_and_one_write() {
    const SETTLING: usize = 16;
    const TRIPS: usize = 8;
    const ONE_OWNED_TRIP: OwnedWork = OwnedWork {
        takes: 1,
        waits: 1,
        seat_waits: 0,
        reads: 1,
        writes: 1,
        slots: 1,
        turns: 0,
        walks: 0,
        face_dues: 0,
        dues: 0,
    };
    each_seed(|seed| {
        for (asking, side) in [(true, "the asking side"), (false, "the answering side")] {
            let (rests, refused, known) = owned_trips(seed, asking, SETTLING + TRIPS);
            assert!(
                known,
                "CONTROL: seed {seed:#x}: {side}: the client knew the listener's subscriber"
            );
            let trips: Vec<(OwnedWork, &OwnedRest)> = rests
                .windows(2)
                .map(|pair| (pair[1].work.since(pair[0].work), &pair[1]))
                .collect();
            // Where the session's lock was taken on a trip, for a trip that costs otherwise.
            let sites_of = |n: usize| sites_between(&rests[n], &rests[n + 1]);
            assert_eq!(
                trips.len(),
                SETTLING + TRIPS,
                "CONTROL: seed {seed:#x}: {side}: a rest after each trip"
            );
            for (n, (_, rest)) in trips.iter().enumerate() {
                assert_eq!(
                    rest.heard,
                    n + 1,
                    "CONTROL: seed {seed:#x}: {side}: trip {n}'s answer heard by its rest"
                );
            }
            assert!(
                trips.iter().all(|(_, rest)| rest.owned),
                "CONTROL: seed {seed:#x}: {side}: the face owned by an owner of its team"
            );
            assert_eq!(
                refused, 0,
                "CONTROL: seed {seed:#x}: {side}: an answer was refused"
            );
            // What the open and the declarations left owed is settled by the first trips, which
            // also give the face to its owner: the first steady one begins the steady run.
            let Some(settled) = trips[..SETTLING]
                .iter()
                .position(|(work, _)| *work == ONE_OWNED_TRIP)
            else {
                let unsteady: Vec<OwnedWork> = trips.iter().map(|(work, _)| *work).collect();
                panic!(
                    "seed {seed:#x}: {side}: none of {SETTLING} round trips was steady: \
                     {unsteady:?}; the last one took the session's lock at {:?}",
                    sites_of(SETTLING - 1)
                );
            };
            for (n, (work, rest)) in trips[settled + 1..settled + 1 + TRIPS].iter().enumerate() {
                assert_eq!(
                    *work,
                    ONE_OWNED_TRIP,
                    "seed {seed:#x}: {side}: trip {n}, which took the session's lock at {:?}",
                    sites_of(settled + 1 + n)
                );
                assert_eq!(
                    rest.after_callback, 0,
                    "seed {seed:#x}: {side}: trip {n}: an owner took the session's lock after its \
                     callback returned"
                );
            }
        }
    });
}

/// Turn the world until `client` knows a subscriber of `key` at its peer, and then to rest: what
/// a put of `client`'s on `key` after it reaches.
#[cfg(all(feature = "push", feature = "std"))]
pub(super) fn known_at_peer(sim: &Sim, client: &IpEngine, key: &str) {
    let filter = client
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("the client declares a write filter")
        .id;
    sim.turns_until("the client to know its peer's subscriber", || {
        !client.write_filter_active(filter)
    });
    client.undeclare_write_filter(filter);
    sim.turns_to_rest();
}

#[cfg(all(not(wz_one_lock), not(wz_owners), feature = "push", feature = "std"))]
/// What one side of a round trip made, read off what its engine counts of itself (`Takes`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Work {
    /// Takes of the session's lock (`Takes::core`).
    takes: usize,
    /// Waits the read task made, each one `poll` (`Takes::polls`).
    waits: usize,
    /// Quiet waits that came back at an entry found ready: the read task's wakes.
    wakes: usize,
    /// Quiet waits that came back at their bound, finding nothing ready.
    deadlines: usize,
    /// Units the faces' pumps took of their links' input (`Takes::pump_reads`): one batch, so one
    /// `recv`, each in this test.
    reads: usize,
    /// Faces' send places a put tried for its leg (`Takes::place_tries`): one `send` each.
    writes: usize,
    /// Tries of a face's read slot (`Takes::read_slot_takes`).
    slots: usize,
    /// Faces turned whole, a look at the link's life and a step (`Takes::face_turns`).
    turns: usize,
    /// Readings of the session's own due, which a hold that changed none of what it is read off
    /// does not make (`Session::due_readings`).
    dues: usize,
}

#[cfg(all(not(wz_one_lock), not(wz_owners), feature = "push", feature = "std"))]
impl Work {
    /// What `side` counted of itself so far.
    fn of(side: &IpEngine) -> Self {
        let read = |count: &AtomicUsize| count.load(Ordering::SeqCst);
        let takes = &side.takes;
        Self {
            takes: read(&takes.core),
            waits: read(&takes.polls),
            wakes: read(&takes.quiet_ends_ready),
            deadlines: read(&takes.quiet_ends_at_deadline),
            reads: read(&takes.pump_reads),
            writes: read(&takes.place_tries),
            slots: read(&takes.read_slot_takes),
            turns: read(&takes.face_turns),
            dues: side.due_readings(),
        }
    }

    /// What was made between `before` and this reading.
    fn since(self, before: Self) -> Self {
        Self {
            takes: self.takes - before.takes,
            waits: self.waits - before.waits,
            wakes: self.wakes - before.wakes,
            deadlines: self.deadlines - before.deadlines,
            reads: self.reads - before.reads,
            writes: self.writes - before.writes,
            slots: self.slots - before.slots,
            turns: self.turns - before.turns,
            dues: self.dues - before.dues,
        }
    }
}

#[cfg(all(not(wz_one_lock), not(wz_owners), feature = "push", feature = "std"))]
/// What each side of a steady round trip makes for its one message in and its one message out,
/// against zenoh-pico's read task and put on the same trip. zenoh-pico's read task waits once in
/// `select` (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`), takes its peer's mutex
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `static z_result_t _zp_unicast_process_peer_event(`), reads once
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `ssize_t rb = recv(sock._fd, ptr, len, 0);`) and takes its session's mutex once for the
/// subscriptions (`vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_get_infos`);
/// its put writes once under its transmit mutex
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `return (size_t)send(sock._fd, ptr, len, MSG_NOSIGNAL);`). wz's side makes the one wait, the one
/// wake, the one read, the one write and the one try of the face's read slot; its takes of the
/// session's lock are the dispatch of the sample and the put's decision, beside zenoh-pico's takes
/// of its session's mutex and its transmit mutex, and its wait takes none, on the side that listens too,
/// whose ports' entries the last wait left in its rows (`SessionWaits::KEPT`). Where a key's Pushes are handed as a run (`wz_push_runs`), each sample of
/// a steady trip repeats the Push kept on its key and is handed with nothing of the session held
/// (`Session::begin_repeat`). The read
/// pass reads the session's own due off the word its last hold left, with no take (`SessionDue`),
/// and neither hold reads that due anew: the dispatch and the put change nothing it is read off
/// (`Timing::left_due_us`).
const ONE_TRIP: Work = Work {
    takes: if cfg!(wz_push_runs) { 1 } else { 2 },
    waits: 1,
    wakes: 1,
    deadlines: 0,
    reads: 1,
    writes: 1,
    slots: 1,
    turns: 0,
    dues: 0,
};

/// One rest of the world in a read task's run of round trips (`read_task_trips`): what the side's
/// read task had made, its takes of the session's lock since its callback last returned, and the
/// answers the asking side had heard.
#[cfg(all(not(wz_one_lock), not(wz_owners), feature = "push", feature = "std"))]
struct TripRest {
    work: Work,
    after_callback: usize,
    heard: usize,
}

/// The rests of `trips` round trips in the world of `seed`, the asking side read as its read task
/// where `asking`, the answering side otherwise (`Sim::read_task_at_each_rest`), the other side
/// handed to the world: a listener answers each sample on `PING` with a put on `PONG` from its
/// callback, and a client asks inside the read's wait at each rest and hears the answer. With
/// them how many answers the listener's session refused.
#[cfg(all(not(wz_one_lock), not(wz_owners), feature = "push", feature = "std"))]
fn read_task_trips(seed: u64, asking: bool, trips: usize) -> (Vec<TripRest>, usize) {
    const PING: &str = "demo/rtt/ping";
    const PONG: &str = "demo/rtt/pong";
    let sim = Sim::new(seed);
    let (pong, endpoint) = world_reader(&sim, |config| {
        config.idle_wait_ms = 60_000;
        config.lease_ms = 60_000;
    });
    let ping = arrived(&sim, &pong, 1, || {
        sim.open_ip_on(
            host(3),
            client_config()
                .with(|config| CoopConfig {
                    idle_wait_ms: 60_000,
                    lease_ms: 60_000,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![endpoint]),
        )
    });
    // Each side's takes of the session's lock as its callback returned.
    let (ping_after, pong_after) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let unanswered = Arc::new(AtomicUsize::new(0));
    let answering = EngineHold::downgrade(&pong);
    let (after, refused) = (pong_after.clone(), unanswered.clone());
    pong.declare_entity_on_wire(
        PING,
        WireKey::literal(),
        None,
        wz_capi_port::ListenerAsk::subscriber(
            Locality::Any,
            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                let Some(engine) = answering.upgrade() else {
                    return;
                };
                let remote = PublishOptions::put().with_locality(Locality::Remote);
                if engine
                    .publish_on_wire_all(PONG, &WireKey::literal(), sample.payload, &remote)
                    .is_err()
                {
                    refused.fetch_add(1, Ordering::SeqCst);
                }
                after.store(engine.takes.core.load(Ordering::SeqCst), Ordering::SeqCst);
            }),
        ),
    )
    .expect("the listener declares the subscriber");
    let heard = Arc::new(AtomicUsize::new(0));
    let asker = EngineHold::downgrade(&ping);
    let (after, count) = (ping_after.clone(), heard.clone());
    ping.declare_entity_on_wire(
        PONG,
        WireKey::literal(),
        None,
        wz_capi_port::ListenerAsk::subscriber(
            Locality::Any,
            SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                if let Some(engine) = asker.upgrade() {
                    after.store(engine.takes.core.load(Ordering::SeqCst), Ordering::SeqCst);
                }
                count.fetch_add(1, Ordering::SeqCst);
            }),
        ),
    )
    .expect("the client declares the subscriber");
    let (read, other, read_after) = if asking {
        (&ping, &pong, ping_after)
    } else {
        (&pong, &ping, pong_after)
    };
    let _other = sim.beside(other);
    {
        let _read = sim.beside(read);
        known_at_peer(&sim, &ping, PING);
    }
    let rests = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (side, asks, record) = (read.clone(), ping.clone(), rests.clone());
    sim.read_task_at_each_rest(read, move |rest| {
        let took = side.takes.core.load(Ordering::SeqCst);
        record.borrow_mut().push(TripRest {
            work: Work::of(&side),
            after_callback: took - read_after.load(Ordering::SeqCst),
            heard: heard.load(Ordering::SeqCst),
        });
        if rest == trips {
            return false;
        }
        put(&asks, PING, b"p");
        true
    });
    let rests = rests.take();
    (rests, unanswered.load(Ordering::SeqCst))
}

/// A steady round trip costs each side's read task what zenoh-pico's costs it in waits, wakes,
/// reads, writes and tries of the face's read slot, one each, with no face turned whole and no
/// wait run to its bound (`ONE_TRIP`), and after its callback returned neither read task takes
/// the session's lock, its next wait included (`Session::seat_wait`). A listener answers each
/// sample on `PING` with a put on `PONG` from its callback; a client asks and hears the answer.
/// Each side is read as its read task on the test's thread in a world of its own, its waits
/// blocking as a host's (`Sim::read_task_at_each_rest`), the other side handed to the world, and
/// the clock stands still: each trip, from one rest of the world to the next, counts the work its
/// two messages caused and nothing a schedule of the host added. CONTROL: each answer heard by the
/// rest after its put, and every answer taken by the listener's session. Turned red by a second
/// wait or a whole turn a message costs, a lock take more or less on either side (a pass that
/// takes the lock for the session's entry where none came, `Session::end_pass`, as zenoh-pico's
/// read task does not), a run's end that takes the lock after the callback
/// (`DirectSink::drain_pushes`), a repeat of a kept Push handed under a take of the session
/// (`Session::begin_repeat`), a put held for another thread rather than written in its own call,
/// or a hold that reads the session's due whatever it changed (`Timing::left_due_us`). Run under
/// each seed of `SEEDS`.
// The seat's quiet read of an established face, which no read makes where the team's owners own
// the faces (`owners`); in the one-lock form the read's step holds the session's lock and takes it
// again after each callback returns (`DirectSink`), takes this count leaves out.
#[cfg(all(not(wz_one_lock), not(wz_owners), feature = "push", feature = "std"))]
#[test]
fn a_round_trip_costs_each_side_one_wait_one_read_and_one_write() {
    const SETTLING: usize = 16;
    const TRIPS: usize = 8;
    each_seed(|seed| {
        for (asking, side) in [(true, "the asking side"), (false, "the answering side")] {
            let (rests, refused) = read_task_trips(seed, asking, SETTLING + TRIPS);
            let trips: Vec<(Work, &TripRest)> = rests
                .windows(2)
                .map(|pair| (pair[1].work.since(pair[0].work), &pair[1]))
                .collect();
            assert_eq!(
                trips.len(),
                SETTLING + TRIPS,
                "CONTROL: seed {seed:#x}: {side}: a rest after each trip"
            );
            for (n, (_, rest)) in trips.iter().enumerate() {
                assert_eq!(
                    rest.heard,
                    n + 1,
                    "CONTROL: seed {seed:#x}: {side}: trip {n}'s answer heard by its rest"
                );
            }
            assert_eq!(
                refused, 0,
                "CONTROL: seed {seed:#x}: {side}: an answer was refused"
            );
            // What the open and the declarations left owed is settled by the first trips; the first
            // Push is read whole under the session's lock, and the second tells its key under it, once
            // (`Session::name_repeat`). The first steady trip begins the steady run.
            let Some(settled) = trips[..SETTLING]
                .iter()
                .position(|(work, _)| *work == ONE_TRIP)
            else {
                let unsteady: Vec<Work> = trips.iter().map(|(work, _)| *work).collect();
                panic!(
                    "seed {seed:#x}: {side}: none of {SETTLING} round trips was steady: \
                     {unsteady:?}"
                );
            };
            let unsteady = trips[..settled]
                .iter()
                .filter(|(work, _)| work.turns == 0)
                .count();
            assert!(
                unsteady <= 2,
                "seed {seed:#x}: {side}: {unsteady} trips that turned no face whole cost more than a \
                 steady one"
            );
            for (n, (work, rest)) in trips[settled + 1..settled + 1 + TRIPS].iter().enumerate() {
                assert_eq!(*work, ONE_TRIP, "seed {seed:#x}: {side}: trip {n}");
                assert_eq!(
                    rest.after_callback, 0,
                    "seed {seed:#x}: {side}: trip {n}: the read task took the session's lock \
                     after its callback returned"
                );
            }
        }
    });
}

/// What the one reader of a session counted of its passes in `takes`: those that may take the
/// session's lock (gathered under it, a face looked at, or ended at a wait that found nothing),
/// and its waits past a look.
#[cfg(all(
    wz_leaders,
    any(wz_owners, not(feature = "read-team")),
    feature = "push"
))]
pub(super) fn one_reader_counts(takes: &crate::engine::Takes) -> [usize; 2] {
    let read = |count: &AtomicUsize| count.load(Ordering::SeqCst);
    [
        read(&takes.pass_gathers) + read(&takes.face_turns) + read(&takes.bound_ends),
        read(&takes.waits_past_look),
    ]
}

/// The takes of the session's lock a session with one reader makes over its messages grow by one
/// a message, the dispatch's, and by the passes that may take it (`one_reader_counts`), not by a
/// take for each message's read: over N messages the takes past N are bounded by those alone. The
/// listener is read as its read task on the test's thread, its waits blocking as a host's
/// (`Sim::read_task_at_each_rest`), its client handed to the world and putting one sample inside
/// each of the read's waits at rest, so each put is heard before the next. CONTROL: the session
/// has one reader, each put was heard by the rest after it, and at least one wait on the seat for
/// every two messages. Turned red by a sit or a stand-up that takes the lock at every pass, two
/// takes a message more. Run under each seed of `SEEDS`.
#[cfg(all(
    wz_leaders,
    any(wz_owners, not(feature = "read-team")),
    feature = "push",
    feature = "std"
))]
#[test]
fn the_one_readers_takes_of_the_lock_do_not_grow_with_its_messages() {
    const KEY: &str = "demo/one-reader";
    const WARM: usize = 8;
    const PUTS: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_reader(&sim, |config| {
            config.idle_wait_ms = 5_000;
            config.lease_ms = 60_000;
        });
        assert!(listener.has_one_reader(), "CONTROL: the policy is off");
        let heard = counting(&listener, KEY);
        let peer = arrived(&sim, &listener, 1, || {
            sim.open_ip_on(
                host(3),
                client_config()
                    .with(|config| CoopConfig {
                        lease_ms: 60_000,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xc1),
                        ..asks
                    })
                    .dial(vec![endpoint]),
            )
        });
        let _peer = sim.beside(&peer);
        {
            let _listener = sim.beside(&listener);
            known_at_peer(&sim, &peer, KEY);
        }
        let putter = peer.clone();
        let marks = std::rc::Rc::new(std::cell::RefCell::new((Vec::new(), Vec::new())));
        let (read, record) = (listener.clone(), marks.clone());
        sim.read_task_at_each_rest(&listener, move |rest| {
            let mut marks = record.borrow_mut();
            marks.0.push(heard.load(Ordering::SeqCst));
            if rest == WARM {
                marks.1.push(one_reader_counts(&read.takes));
                read.note_lock_sites(true);
            }
            if rest == WARM + PUTS {
                read.note_lock_sites(false);
                marks.1.push(one_reader_counts(&read.takes));
                return false;
            }
            put(&putter, KEY, b"q");
            true
        });
        let (heard_at, counts) = marks.take();
        assert_eq!(
            heard_at,
            (0..=WARM + PUTS).collect::<Vec<_>>(),
            "CONTROL: seed {seed:#x}: each put heard by the rest after it"
        );
        let [others, on_seat]: [usize; 2] =
            core::array::from_fn(|at| counts[1][at] - counts[0][at]);
        let sites = listener.lock_sites();
        let taken: usize = sites.iter().map(|site| site.2).sum();
        assert!(
            on_seat * 2 >= PUTS,
            "CONTROL: seed {seed:#x}: {on_seat} waits past a look for {PUTS} messages"
        );
        assert!(
            taken.saturating_sub(PUTS) <= 4 * (others + 1),
            "seed {seed:#x}: {taken} takes of the lock for {PUTS} messages, {others} passes that \
             may take it: {sites:?}"
        );
    });
}

/// What the checker searches of a listener read as a team (`wz_host_sync::model`): every schedule
/// of one preemption of the threads that call it, and a sample of the others.
#[cfg(all(
    wz_owners,
    wz_face_places,
    wz_runtime_link_owes,
    feature = "driven-reader",
    feature = "model",
    feature = "push"
))]
mod searches {
    use super::super::sim::every_schedule;
    use super::*;
    use std::cell::Cell;
    use wz_host_sync::model::scope;
    use wz_host_sync::Parker;
    use wz_session_core::policy::ConcurrentReads;

    /// The bound of the listener's waits and its lease, past everything a search does.
    const WAIT_MS: u32 = 10_000;

    /// A listener whose read gives its faces to a team's owners, under the policies `resolve` makes
    /// of its config, and where it is reached.
    fn teamed(
        sim: &Sim,
        resolve: fn(&CoopConfig) -> wz_session_core::policy::SessionPolicy,
    ) -> (EngineHold<IpEngine>, String) {
        world_listener_under(
            sim,
            SESSION_HOST,
            |config| {
                config.idle_wait_ms = WAIT_MS;
                config.lease_ms = WAIT_MS.into();
            },
            |config| {
                let mut policy = resolve(config);
                policy
                    .select_concurrent_reads(ConcurrentReads::On)
                    .expect("a build carrying concurrent-reads admits it on");
                policy
            },
        )
    }

    /// A client of the listener at `endpoint` whose lease is the listener's.
    fn client_of(endpoint: &str) -> crate::tests::Stated {
        client_config()
            .with(|config| CoopConfig {
                idle_wait_ms: WAIT_MS,
                lease_ms: WAIT_MS.into(),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![endpoint.to_owned()])
    }

    /// How many samples `session` heard on `demo/up/**`, each unparking `in_step` from its
    /// callback.
    fn hearing(session: &IpEngine, in_step: &Arc<Parker>) -> Arc<AtomicUsize> {
        let heard = Arc::new(AtomicUsize::new(0));
        let (count, in_step) = (heard.clone(), in_step.clone());
        session
            .declare_entity_on_wire(
                "demo/up/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        count.fetch_add(1, Ordering::SeqCst);
                        in_step.unpark();
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        heard
    }

    /// How many faces of `session` its owners hold.
    fn owned(session: &IpEngine) -> usize {
        let takes = &session.takes;
        takes.faces_owned.load(Ordering::SeqCst) - takes.owned_given_back.load(Ordering::SeqCst)
    }

    /// A face whose owner's step found a send of another thread under way on the face's link stays
    /// its owner's, which reads what comes next at once, whichever of the two ends first. The send is the listener's own put, held in its write
    /// until the owner's step hands out the client's put; the callback runs inside the step, so the
    /// send may end before the step looks at the link. CONTROL: the owner read the put in every
    /// schedule, and the search met both ends: a step that found the place held, and one that found
    /// it free. The put after is heard with the clock standing. Turned red by a face given back to
    /// the seat for that wait (`Session::ownable`).
    #[test]
    fn a_face_whose_owner_finds_a_send_under_way_is_read_by_that_owner_at_once() {
        /// More turns than the world needs to carry one put across, the clock standing.
        const TURNS: usize = 64;
        /// Turns beside the owner's step that leave the seat's driver waiting to its bound: the
        /// first takes the connection, and what it owes ends the wait after it at once.
        const BESIDE_TURNS: usize = 4;
        let (held, free) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (seen_held, seen_free) = (held.clone(), free.clone());
        every_schedule(move |sim| {
            let (engine, endpoint) = teamed(sim, crate::engine::resolve_policy);
            let listener = sim.hand_team(engine, 1);
            let (sending, stepping) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
            let heard = hearing(&listener, &stepping);
            let client = sim.open_handed(host(3), client_of(&endpoint));
            let answered = counting(&client, "demo/down/**");
            sim.turns_until("the client's face, owned", || {
                listener.faces_up() == 1 && client.faces_up() == 1 && owned(&listener) == 1
            });
            sim.turns_to_rest();
            put(&client, "demo/up/x", b"1");
            // A connection that never speaks ends the seat's wait, so the seat turns beside the
            // owner.
            let _stray = raw_dial(&endpoint, 9);
            let now_us = sim.clock().now_us();
            let mut owner = listener.take_owner();
            let (send_begun, step_begun, first) =
                (sending.clone(), stepping.clone(), Cell::new(true));
            sim.beside_stream_writes(move || {
                if first.replace(false) {
                    send_begun.unpark();
                    step_begun.park();
                }
            });
            scope(|threads| {
                let stepped = threads.spawn(move || {
                    sending.park();
                    owner.turn(now_us, &mut Vec::new());
                    owner
                });
                put(&listener, "demo/down/x", b"2");
                for _ in 0..BESIDE_TURNS {
                    sim.turn();
                }
                listener.give_owner_back(stepped.join());
            });
            sim.stop_beside_stream_writes();
            assert_eq!(
                heard.load(Ordering::SeqCst),
                1,
                "CONTROL: the owner read the put"
            );
            assert_eq!(owned(&listener), 1, "the face stays its owner's");
            let met = if listener.face_waits_for_place(0) {
                &seen_held
            } else {
                &seen_free
            };
            met.fetch_add(1, Ordering::SeqCst);
            put(&client, "demo/up/x", b"3");
            let arrived =
                || heard.load(Ordering::SeqCst) == 2 && answered.load(Ordering::SeqCst) == 1;
            for _ in 0..TURNS {
                sim.turn();
            }
            if !arrived() {
                sim.turns_with_time(10, "the put after the step", arrived);
                panic!(
                    "the put after the step was read {} ms late",
                    (sim.clock().now_us() - now_us) / 1_000
                );
            }
        });
        assert!(
            held.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the owner found the place held"
        );
        assert!(
            free.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the send ended before the step looked at the link"
        );
    }

    /// Subscribe `call` to `key` of `session`: to what its peers put too (`Locality::Any`), or to
    /// its own puts alone.
    #[cfg(feature = "local-subscriber")]
    fn calling(
        session: &IpEngine,
        key: &str,
        locality: Locality,
        call: impl Fn() + Send + Sync + 'static,
    ) {
        session
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    locality,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| call()),
                ),
            )
            .expect("the session declares the subscriber");
    }

    /// `session` puts on `demo/close`, to its own subscribers alone.
    #[cfg(feature = "local-subscriber")]
    fn put_to_itself(session: &IpEngine) {
        session
            .publish_on_wire_all(
                "demo/close",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_locality(Locality::SessionLocal),
            )
            .expect("the publish is accepted");
    }

    /// A listener of one team's owner, which holds the face of the client that dialled it, and that
    /// client. The listener's own put on `demo/close` reaches a callback of its own, which runs
    /// `before` and closes it.
    #[cfg(feature = "local-subscriber")]
    fn closed_by_its_own_put(
        sim: &Sim,
        before: impl Fn() + Send + Sync + 'static,
    ) -> (super::super::sim::TeamSession, HandedSession) {
        let (engine, endpoint) = teamed(sim, super::super::delivering_locally);
        let session = EngineHold::downgrade(&engine);
        let listener = sim.hand_team(engine, 1);
        calling(&listener, "demo/close", Locality::SessionLocal, move || {
            before();
            let engine = session.upgrade().expect("the test holds the session");
            SessionDrive::close(&*engine);
        });
        let client = sim.open_handed(host(3), client_of(&endpoint));
        sim.turns_until("the client's face, owned", || {
            listener.faces_up() == 1 && client.faces_up() == 1 && owned(&listener) == 1
        });
        sim.turns_to_rest();
        (listener, client)
    }

    /// A close made in one callback returns while the callback an owner of the session's faces runs
    /// waits for it: the owner is not waited for, and lets the link of its face go once its callback
    /// returned, with no read of the session after it. CONTROL: the owner's callback ran still, and
    /// the link was held, as the close returned. Turned red, as a deadlock of the two, by a close
    /// that waits for the owners there (`waits` in `OwnerPool::reclaim`), and by an owner that gives
    /// a closed session's row back and leaves it (`Session::let_go_after_the_close`).
    #[cfg(feature = "local-subscriber")]
    #[test]
    fn a_close_inside_a_callback_waits_for_no_callback_of_an_owner() {
        every_schedule(|sim| {
            let (begun, closed) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
            let runs = begun.clone();
            let (listener, client) = closed_by_its_own_put(sim, move || runs.park());
            let returned = Arc::new(AtomicUsize::new(0));
            let (waits, back) = (closed.clone(), returned.clone());
            calling(&listener, "demo/up/**", Locality::Any, move || {
                begun.unpark();
                waits.park();
                back.fetch_add(1, Ordering::SeqCst);
            });
            sim.turns_to_rest();
            put(&client, "demo/up/x", b"1");
            listener.end_driver();
            let now_us = sim.clock().now_us();
            let mut owner = listener.take_owner();
            scope(|threads| {
                let turned = threads.spawn(move || {
                    owner.turn(now_us, &mut Vec::new());
                    owner
                });
                put_to_itself(&listener);
                assert_eq!(returned.load(Ordering::SeqCst), 0, "CONTROL: it runs");
                assert_eq!(listener.links_held(), 1, "CONTROL: its face's link");
                closed.unpark();
                listener.give_owner_back(turned.join());
            });
            assert_eq!(returned.load(Ordering::SeqCst), 1, "CONTROL: it returned");
            assert_eq!(listener.links_held(), 0, "the owner let the link go");
        });
    }

    /// The link of a face its owner's set waits on stands past a close made in a callback, which
    /// waits for no owner, until the owner's next turn gives the face back: let go of before, its
    /// descriptor would be another socket's to take while that set still holds it. It goes at that
    /// turn where no read serves the session, and otherwise with a turn of its driver after it.
    /// Turned red by a close, or by a driver's turn, that closes a row its owner holds
    /// (`Session::owned_past_the_close`).
    #[cfg(feature = "local-subscriber")]
    #[test]
    fn a_close_inside_a_callback_leaves_an_owned_faces_link_until_its_owner_turns() {
        for driven in [false, true] {
            every_schedule(move |sim| {
                let (listener, _client) = closed_by_its_own_put(sim, || {});
                if !driven {
                    listener.end_driver();
                }
                let now_us = sim.clock().now_us();
                let mut owner = listener.take_owner();
                put_to_itself(&listener);
                assert!(SessionDrive::is_closed(&*listener), "CONTROL: closed");
                sim.turn();
                assert_eq!(listener.links_held(), 1, "its owner's set waits on it");
                owner.turn(now_us, &mut Vec::new());
                listener.give_owner_back(owner);
                if driven {
                    sim.turns_until("the driver's turn", || listener.links_held() == 0);
                }
                assert_eq!(listener.links_held(), 0, "gone once given back");
            });
        }
    }
}
