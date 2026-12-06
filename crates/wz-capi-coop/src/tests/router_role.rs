// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router role on this engine (`router`): the engine's router over two of its faces, a hub
//! that two clients dial in the simulated world (`tests::sim`), under each seed of its list. What
//! a client sends reaches the router through the read of the hub's face to it, and what the
//! router sends goes through the other face's own send place to the client at its end, whose
//! subscriber hears it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, IpEngine, Sim};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// The key the clients' put is routed on.
const KEY: &str = "demo/routed";

/// The key the clients put on before the hub routes.
const KEY_BEFORE: &str = "demo/unrouted";

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// A peer of the world on `10.0.0.2`, listening on a port the world's stack picks there and
/// dialling nothing: handed to the world, with the endpoint it is bound to.
fn hub(sim: &Sim) -> (HandedSession, String) {
    let at = host(2);
    let engine = sim.open_ip_on(
        at,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![format!("tcp/{at}:0")],
            ..client_config()
        },
    );
    let endpoint = engine.listening().pop().expect("one port is bound");
    (sim.hand(engine), endpoint)
}

/// A client of the world on `10.0.0.{last}`, the node `id`, dialling `hub`.
fn client(sim: &Sim, last: u8, id: u8, hub: &str) -> HandedSession {
    sim.open_handed(
        host(last),
        CoopConfig {
            zid: config_zid(id),
            endpoints: vec![hub.to_owned()],
            ..client_config()
        },
    )
}

/// What `session` hears on `key`, each payload in the order it was handed.
fn hearing(session: &IpEngine, key: &str) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            },
        )
        .expect("the session declares the subscriber");
    heard
}

/// `from` puts `payload` on `key` to its links.
fn put(from: &IpEngine, key: &str, payload: &[u8]) {
    from.publish_on_wire_all(
        key,
        &WireKey::literal(),
        payload,
        &PublishOptions::put().with_locality(Locality::Remote),
    )
    .expect("a put the links carry");
}

/// The hub's router holds the two faces the clients dialled it on, and a put B sends reaches C
/// once C declared its key: read off the hub's face to B by the walk of that face, routed by the
/// router, sent through the face to C's send place, and heard by C's subscriber. Before the hub
/// routes, what B puts on a key C declared reaches C not at all, which is the control. Turned red
/// by a walk that hands a routed face's records to the session and not the router
/// (`CoopEngine::walk`), or a look that hands the router no link (`CoopEngine::hold_in_router`).
#[test]
fn a_put_one_face_reads_is_routed_to_the_face_that_declared_its_key() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        let unrouted = hearing(&c, KEY_BEFORE);
        sim.turns_to_rest();
        put(&b, KEY_BEFORE, b"unrouted");
        sim.turns_to_rest();
        assert!(
            unrouted.lock().unwrap().is_empty(),
            "CONTROL: a hub that routes nothing forwards nothing"
        );
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        let heard = hearing(&c, KEY);
        sim.turns_to_rest();
        put(&b, KEY, b"routed");
        sim.turns_until("C to hear the put the router sent it", || {
            heard.lock().unwrap().iter().any(|got| got == b"routed")
        });
        sim.turns_to_rest();
        assert_eq!(
            heard.lock().unwrap().as_slice(),
            [b"routed".to_vec()],
            "C hears the routed put once"
        );
    });
}

/// How many puts B sends while the hub's face to C has no room, and the bytes of each: more than
/// the face's link takes into what it owes its stack, so the router holds the rest for C.
const PUTS: usize = 96;
const PUT_BYTES: usize = 1024;

/// The payload of put `n`: its number, then filler.
fn payload(n: usize) -> Vec<u8> {
    let mut payload = vec![0xa5; PUT_BYTES];
    payload[..2].copy_from_slice(&u16::try_from(n).expect("a test's count").to_be_bytes());
    payload
}

/// `from` puts `payload` on `key` to its links, waiting for room rather than dropping it.
fn put_blocking(from: &IpEngine, key: &str, payload: &[u8]) {
    from.publish_on_wire_all(
        key,
        &WireKey::literal(),
        payload,
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Block),
    )
    .expect("a put the links carry");
}

/// While the hub's face to C has no room, every put B sends reaches D, and none waits for C: the
/// router writes each leg to C without waiting and holds what C's link has no room for. Once C's
/// link has room again, what was held reaches C, in the order B sent it: the hub's read writes
/// what the link owed, which owes the router the offer of what it holds. That C heard less than
/// every put before it had room is the control. Turned red by a router whose legs wait for a
/// face's room (D hears nothing past C's fill), or an engine that never offers the router's held
/// messages again (`CoopEngine::carry_router`, `CoopEngine::owe_router_room`: C never hears
/// the rest).
#[test]
fn a_face_with_no_room_holds_back_no_leg_to_another_face() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        let d = client(&sim, 5, 0xd4, &hub_at);
        sim.turns_until("the hub to hold B, C and D", || hub.faces_up() == 3);
        assert_eq!(hub.route_faces(), 3, "the router holds the three faces");
        let at_c = hearing(&c, KEY);
        let at_d = hearing(&d, KEY);
        sim.turns_to_rest();
        let hub_addr: SocketAddr = hub_at
            .trim_start_matches("tcp/")
            .parse()
            .expect("the hub's endpoint names its address");
        let to_c = sim
            .dialled_from(host(4), hub_addr)
            .expect("CONTROL: C dialled the hub");
        sim.withhold_room(to_c);
        for n in 0..PUTS {
            put_blocking(&b, KEY, &payload(n));
        }
        sim.turns_until("D to hear every put", || at_d.lock().unwrap().len() == PUTS);
        assert!(
            at_c.lock().unwrap().len() < PUTS,
            "CONTROL: the face to C had no room for every put"
        );
        sim.give_room(to_c);
        sim.turns_until("C to hear every put once its face has room", || {
            at_c.lock().unwrap().len() == PUTS
        });
        let sent: Vec<Vec<u8>> = (0..PUTS).map(payload).collect();
        assert_eq!(
            *at_c.lock().unwrap(),
            sent,
            "C hears each put once, in order"
        );
        assert_eq!(
            *at_d.lock().unwrap(),
            sent,
            "D hears each put once, in order"
        );
    });
}

/// A build with the router role refuses a session that asks for more than one link to a peer,
/// whose second link would join its face under the session's one lock, which the router's writes
/// of a face's legs are not made under; one that asks for one opens, which is the control. Turned
/// red by an open that takes the count (`CoopEngine::open`).
#[cfg(feature = "transport-multilink")]
#[test]
fn a_router_build_refuses_more_than_one_link_to_a_peer() {
    use wz_runtime_posix::stream::PosixTcpDial;
    use wz_runtime_posix::{PosixClock, PosixEntropy};

    let open = |max_links| {
        super::Engine::open(
            super::host_links(super::LOOPBACK, PosixTcpDial).waited_by_owner(),
            PosixClock,
            PosixEntropy,
            CoopConfig {
                listen: vec!["tcp/127.0.0.1:0".to_owned()],
                max_links,
                ..client_config()
            },
        )
        .err()
    };
    assert_eq!(open(None), None, "CONTROL: one link to a peer opens");
    assert_eq!(
        open(Some(
            crate::SessionMaxLinks::new(2).expect("more than one link")
        )),
        Some(crate::OpenError::RouterMultiLink),
        "more than one link to a peer is refused"
    );
}

/// A reading of what the router's faces counted holds nothing of the router's tables while it waits
/// for a face's send place: the router's tick, which writes the tables, runs while a reading waits
/// for the place of the hub's face to C, which another thread holds. That the reading waits until
/// that place is let go of is the control. Turned red by a reading that holds the tables while it
/// reads the faces (`RouterMessagesView::reading`).
#[cfg(wz_router_resource_snapshot)]
#[test]
fn a_reading_of_the_routers_faces_holds_no_table_while_it_waits_for_a_face() {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    const BOUND: Duration = Duration::from_secs(5);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let _b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        sim.turns_to_rest();
        let c_zid = wz_capi_port::SessionApi::zid(&*c);
        let hub: &IpEngine = &hub;
        std::thread::scope(|threads| {
            let (held, place_held) = channel();
            let (release, released) = channel::<()>();
            let holder = threads.spawn(move || {
                hub.with_place_of_peer(&c_zid, move || {
                    let _ = held.send(());
                    let _ = released.recv();
                })
            });
            place_held
                .recv_timeout(BOUND)
                .expect("CONTROL: the hub's face to C is found and its place held");
            let (read, reading) = channel();
            let reader = threads.spawn(move || {
                let _ = read.send(hub.router_reading());
            });
            std::thread::sleep(Duration::from_millis(100));
            let waited = reading.try_recv().is_err();
            let (ticked, tick) = channel();
            let ticker = threads.spawn(move || {
                let _ = ticked.send(hub.router_tick());
            });
            let tick = tick.recv_timeout(BOUND);
            let _ = release.send(());
            assert!(holder.join().expect("the holder ends"), "a face to C");
            let read = reading.recv_timeout(BOUND);
            reader.join().expect("the reader ends");
            ticker.join().expect("the ticker ends");
            assert!(
                waited,
                "CONTROL: the reading waits for the place of the face to C"
            );
            assert!(
                matches!(read, Ok(Some(_))),
                "the reading ends once the place is let go of"
            );
            assert_eq!(
                tick,
                Ok(true),
                "the router's tick ran while a reading waited for a face"
            );
        });
    });
}

/// What a face's link counted stays in the router's reading once the link goes and the router
/// retires the face: the reading after B closed is no less than before. That the reading counted
/// B's puts while B was up is the control. Turned red by a face whose link went that is read as
/// having counted nothing when it is retired (`CoopFace::message_reading`,
/// `DirectFace::keep_reading`).
#[cfg(wz_router_resource_snapshot)]
#[test]
fn a_face_whose_link_went_keeps_its_count_in_the_routers_reading() {
    use wz_capi_port::SessionDrive;

    const SENT: u64 = 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        let heard = hearing(&c, KEY);
        sim.turns_to_rest();
        let counted = || hub.router_reading().expect("a router").messages;
        let before_puts = counted();
        for n in 0..SENT {
            put(&b, KEY, &n.to_be_bytes());
        }
        sim.turns_until("C to hear B's puts", || {
            heard.lock().unwrap().len() == usize::try_from(SENT).expect("a count")
        });
        let before = counted();
        assert!(
            before >= before_puts + SENT,
            "CONTROL: the router counted B's puts ({before_puts} then {before})"
        );
        SessionDrive::close(&*b);
        sim.turns_until("the hub to let go of B", || hub.faces_up() == 1);
        sim.turns_to_rest();
        let after = counted();
        assert!(
            after >= before,
            "B's count is kept as the router retires its face ({before} then {after})"
        );
    });
}

/// At most how many puts B sends before the router stops reading it in the gate's tests: more
/// than the router holds for one face with no room (`EgressBudget`) before it stops reading the
/// face that fed it.
const GATED_PUTS: usize = 1024;

/// Turns of the world D's hearing is watched over while B is held back.
const HELD_TURNS: usize = 256;

/// The puts B sends once the router stopped reading it.
const HELD_PUTS: usize = 8;

/// The clock moved on after each turn while B's puts are held back: four seconds over
/// [`HELD_TURNS`], past the hub's keep-alive of B, short of the five seconds of the hub's
/// `wait_before_close` and of the ten of B's lease.
const HELD_STEP_MS: u64 = 16;

/// The hub of the gate's tests, which the router stopped reading B on, and what B put by then.
struct Gated {
    hub: HandedSession,
    b: HandedSession,
    _c: HandedSession,
    _d: HandedSession,
    /// What C and D heard on [`KEY`].
    at_c: Arc<Mutex<Vec<Vec<u8>>>>,
    at_d: Arc<Mutex<Vec<Vec<u8>>>>,
    /// The end of C's link at C, whose room is withheld.
    to_c: SocketAddr,
    /// The puts B sent, payloads `0..sent`.
    sent: usize,
}

impl Gated {
    /// The hub holding B, C and D, its face to C with no room, and B putting, a turn of the world
    /// after each, until the router stops reading B: that it does before [`GATED_PUTS`] is the
    /// control. Then the world turned, the clock still, so D heard what the router read before.
    fn new(sim: &Sim) -> Self {
        let (hub, hub_at) = hub(sim);
        let b = client(sim, 3, 0xb2, &hub_at);
        let c = client(sim, 4, 0xc3, &hub_at);
        let d = client(sim, 5, 0xd4, &hub_at);
        sim.turns_until("the hub to hold B, C and D", || hub.faces_up() == 3);
        assert_eq!(hub.route_faces(), 3, "the router holds the three faces");
        let at_c = hearing(&c, KEY);
        let at_d = hearing(&d, KEY);
        sim.turns_to_rest();
        let hub_addr: SocketAddr = hub_at
            .trim_start_matches("tcp/")
            .parse()
            .expect("the hub's endpoint names its address");
        let to_c = sim
            .dialled_from(host(4), hub_addr)
            .expect("CONTROL: C dialled the hub");
        sim.withhold_room(to_c);
        let mut sent = 0;
        while hub.router_gated_faces() != Some(1) && sent < GATED_PUTS {
            put_blocking(&b, KEY, &payload(sent));
            sent += 1;
            sim.turn();
        }
        assert_eq!(
            hub.router_gated_faces(),
            Some(1),
            "CONTROL: the router stopped reading B within {GATED_PUTS} puts"
        );
        for _ in 0..HELD_TURNS {
            sim.turn();
        }
        Self {
            hub,
            b,
            _c: c,
            _d: d,
            at_c,
            at_d,
            to_c,
            sent,
        }
    }

    /// B puts [`HELD_PUTS`] more, and the world turns [`HELD_TURNS`] times, the clock moved
    /// on [`HELD_STEP_MS`] after each: D hears none of them while B is held back.
    fn put_held(&mut self, sim: &Sim) {
        let heard = self.at_d.lock().unwrap().len();
        for _ in 0..HELD_PUTS {
            put_blocking(&self.b, KEY, &payload(self.sent));
            self.sent += 1;
        }
        for _ in 0..HELD_TURNS {
            sim.turn();
            sim.advance_ms(HELD_STEP_MS);
        }
        assert_eq!(
            self.at_d.lock().unwrap().len(),
            heard,
            "B is not read while the router holds it back"
        );
    }

    /// Every put B sent, in order.
    fn puts(&self) -> Vec<Vec<u8>> {
        (0..self.sent).map(payload).collect()
    }
}

/// A face whose puts fill what the router holds for a face with no room is not read until that is
/// sent, and is read again once it is: while the hub's face to C has no room, the router stops
/// reading B (`Gated::new`); then B puts more, which D, which has room, does not hear while B is
/// held back, over more of the clock than B's own time at the hub takes to come due. Once C has
/// room, the router sends what it held, reads B again, and C and D hear every put, in order.
/// Turned red by an engine that reads a face the router does not read on
/// (`CoopEngine::gate_face`, or `CoopEngine::walk` as B's time comes: D hears the puts sent while
/// B is held back), or one that never reads it again (`CoopEngine::carry_router`: C and D never
/// hear the rest).
#[test]
fn a_face_the_router_stops_reading_is_read_again_once_its_puts_are_sent() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut gated = Gated::new(&sim);
        gated.put_held(&sim);
        sim.give_room(gated.to_c);
        sim.turns_until("C and D to hear every put", || {
            gated.at_c.lock().unwrap().len() == gated.sent
                && gated.at_d.lock().unwrap().len() == gated.sent
        });
        let puts = gated.puts();
        assert_eq!(
            *gated.at_c.lock().unwrap(),
            puts,
            "C hears each put once, in order"
        );
        assert_eq!(
            *gated.at_d.lock().unwrap(),
            puts,
            "D hears each put once, in order"
        );
        assert_eq!(
            gated.hub.router_gated_faces(),
            Some(0),
            "the router reads B again"
        );
    });
}

/// A face the router stops reading for a face that never makes room is read again once the router
/// closes that face, as zenoh's blocked send closes it after `wait_before_close` and its read
/// goes on: while the hub's face to C has no room, the router stops reading B and D hears nothing
/// of B's later puts for four seconds of the clock (`Gated::put_held`), the control; past five, the
/// router closes the face to C at its tick and lets B go at that tick, before the engine's look
/// at the closed link takes C out of the router, and D hears every put B sent, in order. Turned
/// red by a router that closes the face without letting go of the faces it held back
/// (`FaceRouter::sweep_egress` without its `release_gates`: B is let go only once C is taken
/// out), by a session whose due misses the router's next tick (`Core::due_inputs`), or a router
/// whose deadlines run on the wall's clock (`router_clock`): C is never closed in time.
#[test]
fn a_face_the_router_stops_reading_is_read_again_once_the_face_with_no_room_is_closed() {
    /// The clock moved on after each turn once B's later puts were sent, until D hears them.
    const STEP_MS: u64 = 16;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut gated = Gated::new(&sim);
        gated.put_held(&sim);
        sim.turns_with_time(STEP_MS, "the router to close C", || {
            gated.hub.router_destinations_closed() == Some(1)
        });
        assert_eq!(
            gated.hub.router_gated_faces(),
            Some(0),
            "the tick that closed C let B go"
        );
        sim.turns_with_time(STEP_MS, "D to hear every put once C is closed", || {
            gated.at_d.lock().unwrap().len() == gated.sent
        });
        assert_eq!(
            *gated.at_d.lock().unwrap(),
            gated.puts(),
            "D hears each put once, in order"
        );
        assert!(
            gated.at_c.lock().unwrap().len() < gated.sent,
            "C, closed with no room, heard less than every put"
        );
        assert_eq!(
            gated.hub.router_gated_faces(),
            Some(0),
            "the router reads B again"
        );
    });
}
