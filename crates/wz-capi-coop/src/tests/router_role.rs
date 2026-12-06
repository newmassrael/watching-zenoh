// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router role on this engine (`router`): the engine's router over two of its faces, a hub
//! that two clients dial in the simulated world (`tests::sim`), under each seed of its list. What
//! a client sends reaches the router through the read of the hub's face to it, and what the
//! router sends goes through the other face's own send place to the client at its end, whose
//! subscriber hears it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{EntityRow, FilterPlane, FilteredPut, FilteredWrite, SubscriberSink, WireKey};
use wz_session_core::declare_form::InterestAsk;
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

/// Each payload a subscriber heard, in the order it was handed.
type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

/// What `session` hears on `key`, each payload in the order it was handed.
fn hearing(session: &IpEngine, key: &str) -> Heard {
    hearing_from(session, key, Locality::Any).0
}

/// What `session` hears on `key` by a subscriber that takes what `origin` admits, with the row
/// that subscriber is declared in.
fn hearing_from(session: &IpEngine, key: &str, origin: Locality) -> (Heard, EntityRow) {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = heard.clone();
    let row = session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: origin,
                sink: SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            },
        )
        .expect("the session declares the subscriber")
        .id;
    (heard, row)
}

/// A write of the routing session's publisher goes to the router while its filter holds no answer
/// of the router's yet: the filter is declared after C's subscriber, and the write is made before
/// the session serves its own entry, which asks the router. That the filter still reads nothing
/// matching then is the CONTROL. Turned red by a filter that holds the write back on that reading
/// in the router role (`CoopEngine::holds_back_in` without the router's early answer: C hears
/// nothing), as the router routes each write by its own tables.
#[test]
fn a_routing_sessions_write_goes_to_the_router_before_its_filter_is_answered() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
        assert_eq!(hub.route_faces(), 1, "the router holds the face");
        let at_c = hearing(&c, KEY);
        sim.turns_to_rest();
        let filter = hub
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(KEY),
                    aggregate: false,
                }),
                false,
                None,
            )
            .expect("the hub declares the filter")
            .id;
        assert!(
            hub.write_filter_active(filter),
            "CONTROL: the filter holds no answer of the router's yet"
        );
        let options = PublishOptions::put().with_locality(Locality::Remote);
        assert!(matches!(
            hub.publish_filtered(filter, b"early", FilteredWrite::Options(&options)),
            FilteredPut::Sent(Ok(_))
        ));
        sim.turns_until("C to hear the write", || {
            heard(&at_c).iter().any(|got| got == b"early")
        });
    });
}

/// The key the routing session's matching listener watches.
#[cfg(feature = "key-matching-listener")]
const MATCHED: &str = "demo/matched/**";

/// The hub's matching listener on a key is told as C, a face's peer, declares a subscriber on it
/// and as that one goes, as the router holds them, and the hub's matching status of the other
/// nodes reads the same; a status of the session's own entities alone reads none of C's, nor does
/// a listener of them. Turned red by filters read off the faces' peers once the router speaks for
/// the session (`Peers::routed` in `Core::peers`: no peer of a face declares anything to the
/// session), answers the router is not asked again for when its tables are written
/// (`CoopEngine::match_in_router`), or a status read off the faces
/// (`CoopEngine::routed_matching` in `CoopEngine::matching_status`).
#[cfg(feature = "key-matching-listener")]
#[test]
fn the_routing_sessions_matching_listener_follows_what_the_router_holds() {
    use wz_capi_port::MatchingSink;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
        assert_eq!(hub.route_faces(), 1, "the router holds the face");
        let listening = |locality: Locality| {
            let told = Arc::new(Mutex::new(Vec::<bool>::new()));
            let into = told.clone();
            hub.declare_matching_listener_in(
                FilterPlane::Subscribers,
                MATCHED,
                MatchingSink::shared(move |matching: bool| into.lock().unwrap().push(matching)),
                locality,
            )
            .expect("the session declares the listener");
            told
        };
        let remote = listening(Locality::Remote);
        let own = listening(Locality::SessionLocal);
        let status =
            |locality: Locality| hub.matching_status(FilterPlane::Subscribers, MATCHED, locality);
        sim.turns_to_rest();
        assert!(remote.lock().unwrap().is_empty(), "nothing matches yet");
        assert_eq!(status(Locality::Remote), Some(false));
        let (_, row) = hearing_from(&c, "demo/matched/x", Locality::Any);
        sim.turns_until("the listener to be told C's subscriber", || {
            !remote.lock().unwrap().is_empty()
        });
        assert_eq!(*remote.lock().unwrap(), [true]);
        assert_eq!(status(Locality::Remote), Some(true));
        assert_eq!(status(Locality::Any), Some(true));
        assert_eq!(
            status(Locality::SessionLocal),
            Some(false),
            "the session's own entities alone match none of C's"
        );
        assert_eq!(c.undeclare_entity(row), wz_capi_port::Retraction::Retracted);
        sim.turns_until("the listener to be told it went", || {
            remote.lock().unwrap().len() == 2
        });
        assert_eq!(*remote.lock().unwrap(), [true, false]);
        assert_eq!(status(Locality::Remote), Some(false));
        sim.turns_to_rest();
        assert!(
            own.lock().unwrap().is_empty(),
            "a listener of the session's own entities is told none of C's"
        );
    });
}

/// What `heard` holds now.
fn heard(heard: &Heard) -> Vec<Vec<u8>> {
    heard.lock().unwrap().clone()
}

/// `from` puts `payload` on `key` to its links.
fn put(from: &IpEngine, key: &str, payload: &[u8]) {
    put_to(from, key, payload, Locality::Remote);
}

/// `from` puts `payload` on `key` to what `to` admits.
fn put_to(from: &IpEngine, key: &str, payload: &[u8], to: Locality) {
    from.publish_on_wire_all(
        key,
        &WireKey::literal(),
        payload,
        &PublishOptions::put().with_locality(to),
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

/// A put a face sends reaches the routing session's own subscribers through the router: one the
/// session declared before the router was made and one it declared after each hear B's put once,
/// and one that takes the session's own puts alone is not hosted and hears nothing. Once the later
/// one is undeclared, the router hosts it no more and the next put reaches the earlier one alone.
/// That C hears each put is the control that the router routed it. Turned red by a router made
/// without the subscribers the session holds (`CoopEngine::host_session_subscribers` in
/// `CoopEngine::route_faces`), a declaration the router is not told of
/// (`CoopEngine::host_in_router` in `CoopEngine::declare_row`), a hand-out of what the router
/// handed that never runs (`CoopEngine::hand_routed` in `CoopEngine::carry_router`), a session
/// subscriber hosted whatever its origin, or an undeclaration the router keeps hosting
/// (`CoopEngine::unhost_in_router` in `CoopEngine::undeclare_row`).
#[test]
fn a_put_a_face_sends_reaches_the_routing_sessions_own_subscribers() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        let (early, _) = hearing_from(&hub, KEY, Locality::Any);
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        let (late, late_row) = hearing_from(&hub, KEY, Locality::Remote);
        let (own_only, _) = hearing_from(&hub, KEY, Locality::SessionLocal);
        let at_c = hearing(&c, KEY);
        assert_eq!(
            hub.router_hosted_subscribers(),
            Some(2),
            "the router hosts the two subscribers that hear other nodes"
        );
        sim.turns_to_rest();
        put(&b, KEY, b"routed");
        sim.turns_until("the hub's subscribers and C to hear B's put", || {
            !heard(&early).is_empty() && !heard(&late).is_empty() && !heard(&at_c).is_empty()
        });
        sim.turns_to_rest();
        assert_eq!(
            heard(&at_c),
            [b"routed".to_vec()],
            "CONTROL: C hears B's put"
        );
        assert_eq!(
            heard(&early),
            [b"routed".to_vec()],
            "a subscriber declared before the router hears it once"
        );
        assert_eq!(
            heard(&late),
            [b"routed".to_vec()],
            "a subscriber declared after the router hears it once"
        );
        assert!(
            heard(&own_only).is_empty(),
            "a subscriber of the session's own puts hears no face's"
        );
        assert_eq!(
            hub.undeclare_entity(late_row),
            wz_capi_port::Retraction::Retracted
        );
        assert_eq!(
            hub.router_hosted_subscribers(),
            Some(1),
            "the router lets go of the undeclared subscriber"
        );
        sim.turns_to_rest();
        put(&b, KEY, b"after");
        sim.turns_until("the earlier subscriber to hear B's next put", || {
            heard(&early).len() == 2
        });
        sim.turns_to_rest();
        assert_eq!(
            heard(&late),
            [b"routed".to_vec()],
            "an undeclared subscriber hears nothing more"
        );
    });
}

/// The routing session's own put reaches a face through the router, and is not handed back to the
/// session: C, which declared the key, hears the hub's put once, and the hub's subscriber of what
/// other nodes put hears nothing of it. Turned red by a put the router is not handed
/// (`CoopEngine::route_own_put` in `CoopEngine::put_on_links`: C hears nothing), or one the
/// router hands back to the session's subscribers as well as to the faces (`Locality::Remote`
/// gone from both `CoopEngine::route_own_put` and `CoopEngine::host_in_router`).
#[test]
fn the_routing_sessions_own_put_reaches_a_face_and_not_the_session_again() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let _b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        let at_c = hearing(&c, KEY);
        let (at_hub, _) = hearing_from(&hub, KEY, Locality::Remote);
        sim.turns_to_rest();
        put_to(&hub, KEY, b"own", Locality::Any);
        sim.turns_until("C to hear the hub's put", || !heard(&at_c).is_empty());
        sim.turns_to_rest();
        assert_eq!(
            heard(&at_c),
            [b"own".to_vec()],
            "C hears the hub's put once"
        );
        assert!(
            heard(&at_hub).is_empty(),
            "the hub's subscriber of other nodes' puts hears nothing of its own session's"
        );
    });
}

/// The routing session's write filter reads what the faces' peers declare off the router, which
/// they declare to: it matches nothing until C declares its key, and then C's subscriber. A write
/// of its publisher goes to the router, and a write that brings nothing of its own is answered as
/// the general publish's. Turned red by a filter read off the faces' peers (`Core::peers`: it
/// never reads C's subscriber), or a plain write sent the plain way, which the router is never
/// handed (`CoopEngine::put_on_links`).
#[test]
fn a_routing_sessions_filtered_write_goes_to_the_router() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let _b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        let filter = hub
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(KEY),
                    aggregate: false,
                }),
                false,
                None,
            )
            .expect("the hub declares the filter")
            .id;
        sim.turns_to_rest();
        assert!(
            hub.write_filter_active(filter),
            "CONTROL: nothing matches the filter before C declares its key"
        );
        let at_c = hearing(&c, KEY);
        sim.turns_until("the filter to read C's subscriber off the router", || {
            !hub.write_filter_active(filter)
        });
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        assert_eq!(
            hub.put_plain_filtered(filter, b"plain", &params),
            FilteredPut::NotPlain,
            "a plain write is the general publish's"
        );
        let options = PublishOptions::put().with_locality(Locality::Remote);
        assert!(
            matches!(
                hub.publish_filtered(filter, b"filtered", FilteredWrite::Options(&options)),
                FilteredPut::Sent(Ok(_))
            ),
            "the write is sent"
        );
        sim.turns_until("C to hear the hub's write", || !heard(&at_c).is_empty());
        sim.turns_to_rest();
        assert_eq!(
            heard(&at_c),
            [b"filtered".to_vec()],
            "C hears the write once"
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

/// Queries a face's peer asks the routing session's own queryables, which the router hosts.
#[cfg(all(feature = "queryable", feature = "query"))]
mod routed_queries {
    use super::*;

    use wz_capi_port::{QueryRow, QueryableSink, ReplyCallback, SessionApi};
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::query_sink::AnswerParts;
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

    use crate::EngineHold;

    /// The key every query of these tests asks, and each queryable answers for.
    const ASKED: &str = "demo/asked/**";

    /// A queryable of `session` on [`ASKED`] taking what `origin` admits, answering each query
    /// with its `name` under `demo/asked/{name}`: the row it is declared in.
    fn answering_as(session: &HandedSession, name: &'static str, origin: Locality) -> EntityRow {
        let key = format!("demo/asked/{name}");
        session
            .declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Queryable {
                    complete: false,
                    history: false,
                    allowed_origin: origin,
                    sink: crate::tests::answering(session.holder(), move |_query, out| {
                        out.send(AnswerParts::keyed(&key, name.as_bytes()))
                            .expect("a reply under the query's key");
                    }),
                },
            )
            .expect("the engine has queryables in this build")
            .id
    }

    /// The payloads of the replies a get of `session` on `key` is handed, in the order it is
    /// handed them, and whether the get has ended (its callback let go of).
    fn asking(session: &IpEngine, key: &str) -> (Heard, Arc<Mutex<bool>>) {
        // Unconsolidated, so each reply is handed as it comes and not at the get's end.
        asking_with(
            session,
            key,
            &QueryOptions::get()
                .with_timeout_ms(60_000)
                .with_consolidation(ConsolidationMode::None),
        )
    }

    /// [`asking`] with `opts`.
    fn asking_with(
        session: &IpEngine,
        key: &str,
        opts: &QueryOptions,
    ) -> (Heard, Arc<Mutex<bool>>) {
        struct End(Arc<Mutex<bool>>);
        impl Drop for End {
            fn drop(&mut self) {
                *self.0.lock().unwrap() = true;
            }
        }
        let replies = Heard::default();
        let ended = Arc::new(Mutex::new(false));
        let end = End(ended.clone());
        let into = replies.clone();
        session
            .get(
                wz_capi_port::GetAsk {
                    keyexpr: key,
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Query(opts),
                },
                None,
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    let _held = &end;
                    if reply.kind == ReplyKind::Put {
                        into.lock().unwrap().push(reply.payload.to_vec());
                    }
                }),
            )
            .expect("the engine asks a get");
        (replies, ended)
    }

    /// The payloads of the replies a get of `session` on `key` was handed once it ended, sorted.
    fn asked(sim: &Sim, session: &IpEngine, key: &str) -> Vec<Vec<u8>> {
        let (replies, ended) = asking(session, key);
        sim.turns_until("the get to end", || *ended.lock().unwrap());
        let mut replies = replies.lock().unwrap().clone();
        replies.sort();
        replies
    }

    /// A query a face's peer asks reaches the routing session's own queryables through the
    /// router, and their replies reach the peer: one the session declared before the router was
    /// made and one it declared after each answer once, and one that answers the session's own
    /// queries alone is not hosted and answers nothing. Once the later one is undeclared the
    /// router hosts it no more and the next query is answered by the earlier one alone. C's reply
    /// is the control that the router routed the query. Turned red by a router made without the
    /// queryables the session holds (`CoopEngine::host_session_entities`), a queryable's
    /// declaration the router is not told of (`HostAs::Queryable` in `CoopEngine::declare_row`),
    /// a hand-out of what the router handed that never runs (`CoopEngine::hand_routed_query`), a
    /// reply not written through the router's hold (`CoopEngine::reply_routed` in
    /// `CoopEngine::reply_row`), a queryable hosted whatever its origin, or an undeclaration the
    /// router keeps hosting (`Hosted::Queryable` in `CoopEngine::unhost_in_router`).
    #[test]
    fn a_query_a_face_asks_reaches_the_routing_sessions_own_queryables() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            answering_as(&hub, "early", Locality::Any);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            let late = answering_as(&hub, "late", Locality::Remote);
            answering_as(&hub, "own", Locality::SessionLocal);
            answering_as(&c, "c", Locality::Any);
            assert_eq!(
                hub.router_hosted_queryables(),
                Some(2),
                "the router hosts the two queryables that answer other nodes"
            );
            sim.turns_to_rest();
            assert_eq!(
                asked(&sim, &b, ASKED),
                [b"c".to_vec(), b"early".to_vec(), b"late".to_vec()],
                "C's reply is the CONTROL; each hosted queryable answers once"
            );
            assert_eq!(
                hub.undeclare_entity(late),
                wz_capi_port::Retraction::Retracted
            );
            assert_eq!(
                hub.router_hosted_queryables(),
                Some(1),
                "the router lets go of the undeclared queryable"
            );
            sim.turns_to_rest();
            assert_eq!(
                asked(&sim, &b, ASKED),
                [b"c".to_vec(), b"early".to_vec()],
                "an undeclared queryable answers nothing more"
            );
        });
    }

    /// A query the router handed that the routing session's queryable keeps is answered after its
    /// callback returned, and the get that asked it ends only once the program lets it go: the
    /// reply made under the keep reaches the asker, and the router's Final follows the release.
    /// C's reply, heard while the kept query holds the get open, is the control that the router
    /// routed the query. Turned red by a keep the routed query does not take
    /// (`CoopEngine::keep_routed` in `CoopEngine::keep_row`: the Final leaves with the callback),
    /// a reply to a kept query refused (`CoopEngine::reply_routed`), or a release that does not
    /// let the router's hold go (`CoopEngine::release_routed` in `CoopEngine::answer`: the get
    /// never ends).
    #[test]
    fn a_routed_query_the_session_keeps_is_answered_and_ended_by_its_release() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
            let slot = kept.clone();
            let session = EngineHold::downgrade(hub.holder());
            hub.declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Queryable {
                    complete: false,
                    history: false,
                    allowed_origin: Locality::Any,
                    sink: QueryableSink::shared(move |_query, row| {
                        let engine = session.upgrade().expect("the session answering its query");
                        *slot.lock().unwrap() =
                            engine.keep_query(row).expect("room to keep the query");
                    }),
                },
            )
            .expect("the engine has queryables in this build");
            answering_as(&c, "c", Locality::Any);
            sim.turns_to_rest();
            let (replies, ended) = asking(&b, ASKED);
            sim.turns_until("C's reply and the hub's keep", || {
                !replies.lock().unwrap().is_empty() && kept.lock().unwrap().is_some()
            });
            sim.turns_to_rest();
            assert_eq!(
                *replies.lock().unwrap(),
                [b"c".to_vec()],
                "CONTROL: C's reply is routed"
            );
            assert!(!*ended.lock().unwrap(), "the kept query holds the get open");
            let row = kept.lock().unwrap().take().expect("the kept query");
            let answered = hub.answer_query(row, "demo/asked/kept", &mut |out| {
                out.send(AnswerParts::keyed("demo/asked/kept", b"kept"))
                    .expect("a reply under the query's key");
            });
            assert_eq!(answered, Ok(()), "a kept query is answered");
            sim.turns_until("the kept query's reply", || {
                replies.lock().unwrap().len() == 2
            });
            sim.turns_to_rest();
            assert!(!*ended.lock().unwrap(), "a reply lets go of no keep");
            hub.release_query(row);
            sim.turns_until("the get to end", || *ended.lock().unwrap());
            assert_eq!(*replies.lock().unwrap(), [b"c".to_vec(), b"kept".to_vec()]);
        });
    }

    /// The routing session's get is asked of the faces by the router, and ends with the router's
    /// end of it: B's and C's queryables each answer it once, and a get no queryable answers still
    /// ends, with nothing. Turned red by a get the router is not asked (`CoopEngine::route_get` in
    /// `CoopEngine::ask_legs`: it ends at once with nothing), a reply the router routes back that
    /// the get is not handed (`CoopEngine::hand_routed_reply`), or a leg the router's end does not
    /// end (`CoopEngine::end_routed_leg`: the get never ends).
    #[test]
    fn the_routing_sessions_get_is_asked_by_the_router_and_ended_by_it() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            answering_as(&b, "b", Locality::Any);
            answering_as(&c, "c", Locality::Any);
            sim.turns_to_rest();
            assert_eq!(
                asked(&sim, &hub, ASKED),
                [b"b".to_vec(), b"c".to_vec()],
                "each face's queryable answers once"
            );
            assert!(
                asked(&sim, &hub, "demo/unasked/**").is_empty(),
                "a get no queryable answers ends with nothing"
            );
        });
    }

    /// The flags of the stack of each reply a get of `session` on [`ASKED`] made with `opts` was
    /// handed, once it ended: `None` for a reply that carries no stack.
    #[cfg(feature = "pubsub-ts-stack")]
    fn stacks_asked(sim: &Sim, session: &IpEngine, opts: &QueryOptions) -> Vec<Option<Vec<u8>>> {
        let stacks = Arc::new(Mutex::new(Vec::<Option<Vec<u8>>>::new()));
        let into = stacks.clone();
        let ended = Arc::new(Mutex::new(false));
        struct End(Arc<Mutex<bool>>);
        impl Drop for End {
            fn drop(&mut self) {
                *self.0.lock().unwrap() = true;
            }
        }
        let end = End(ended.clone());
        session
            .get(
                wz_capi_port::GetAsk {
                    keyexpr: ASKED,
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Query(opts),
                },
                None,
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    let _held = &end;
                    into.lock().unwrap().push(
                        reply
                            .ts_stack
                            .map(|stack| stack.stack.iter().map(|record| record.flags).collect()),
                    );
                }),
            )
            .expect("the engine asks a get");
        sim.turns_until("the get to end", || *ended.lock().unwrap());
        let handed = stacks.lock().unwrap();
        handed.clone()
    }

    /// The router of the routing session records its routing on the stack of the get it sends a
    /// face and on the reply it routes back to the session, as upstream's dispatcher does for each
    /// face it hands a Request or a Response to (`zenoh/src/net/routing/dispatcher/queries.rs` @
    /// `interception_point::ROUTE,`); the session's arrival hook then records its receive alone,
    /// told the reply was not routed to it over a link, as upstream's session records only
    /// `RECEIVE` on what its dispatcher handed it. The CONTROL is the same get with no arrival
    /// hook: the reply carries the get's send, the router's two routings and B's send, and nothing
    /// the session added. Turned red by a router that records no routing (`wz-router-core`'s
    /// `pubsub-ts-stack` not turned on by this crate's), by a routed reply handed to the hook as
    /// routed (`routed: false` in `CoopEngine::hand_routed_reply`: a second routing), or by a
    /// hook not applied there (no receive).
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn the_router_records_its_routing_and_the_session_its_receive_on_a_routed_reply() {
        use wz_session_core::reply_sink::ReplyArrival;
        use wz_session_core::ts_stack::{point, TsStack};

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            sim.turns_until("the hub to hold B", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds B's face");
            b.declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Queryable {
                    complete: false,
                    history: false,
                    allowed_origin: Locality::Any,
                    sink: crate::tests::answering(b.holder(), |query, out| {
                        let mut stack = query
                            .ts_stack
                            .cloned()
                            .expect("the get leaves with its stack");
                        assert!(stack.record(point::SEND, vec![0xb2], false));
                        out.with_ts_stack(&stack);
                        out.send(AnswerParts::keyed("demo/asked/b", b"b"))
                            .expect("a reply under the query's key");
                    }),
                },
            )
            .expect("the engine has queryables in this build");
            sim.turns_to_rest();
            let mut sent = TsStack::new(point::SEND | point::ROUTE | point::RECEIVE);
            assert!(sent.record(point::SEND, vec![0xa1], false));
            let opts = QueryOptions::get()
                .with_timeout_ms(60_000)
                .with_consolidation(ConsolidationMode::None)
                .with_ts_stack(Some(sent), None);
            let routed = [point::SEND, point::ROUTE, point::SEND, point::ROUTE];
            assert_eq!(
                stacks_asked(&sim, &hub, &opts),
                [Some(routed.to_vec())],
                "CONTROL: the router recorded its routing both ways, and the session nothing"
            );
            let arriving = opts.with_reply_arrival(ReplyArrival::new(|stack, routed| {
                if routed {
                    let _ = stack.record(point::ROUTE, vec![0xee], false);
                }
                let _ = stack.record(point::RECEIVE, vec![0xa1], false);
            }));
            let mut received = routed.to_vec();
            received.push(point::RECEIVE);
            assert_eq!(
                stacks_asked(&sim, &hub, &arriving),
                [Some(received)],
                "the session records its receive alone"
            );
        });
    }

    /// A get of the routing session that asks its own queryables alone holds no leg on the
    /// router and asks no face: it ends with nothing though B and C answer its key. Turned red by
    /// a router leg held whatever the get's destination (`remote` in `CoopEngine::ask_legs`).
    #[test]
    fn the_routing_sessions_get_for_its_own_queryables_alone_asks_no_face() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            answering_as(&b, "b", Locality::Any);
            answering_as(&c, "c", Locality::Any);
            sim.turns_to_rest();
            let (replies, ended) = asking_with(
                &hub,
                ASKED,
                &QueryOptions::get()
                    .with_timeout_ms(60_000)
                    .with_consolidation(ConsolidationMode::None)
                    .with_allowed_destination(Locality::SessionLocal),
            );
            sim.turns_until("the get to end", || *ended.lock().unwrap());
            assert!(
                replies.lock().unwrap().is_empty(),
                "no face is asked for the session's own queryables"
            );
            // The control: the same get open to every node is answered by both.
            assert_eq!(asked(&sim, &hub, ASKED), [b"b".to_vec(), b"c".to_vec()]);
        });
    }

    /// A get of the routing session addressed to one node is sent by the router to that node's
    /// face alone: C answers it and B does not; one addressed to a node no face reaches ends with
    /// nothing and is not widened. The CONTROL is the same get addressed to no node, which both
    /// answer. Turned red by an addressed get the router routes as any other
    /// (`FaceRouter::local_get_to` not taken in `CoopEngine::route_get`: B answers too), or one
    /// that holds no leg on the router (`CoopEngine::ask_legs`: nobody answers).
    #[cfg(feature = "get-to-peer")]
    #[test]
    fn the_routing_sessions_get_addressed_to_one_node_asks_that_nodes_face_alone() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            answering_as(&b, "b", Locality::Any);
            answering_as(&c, "c", Locality::Any);
            sim.turns_to_rest();
            let addressed = |node: u8| {
                let (replies, ended) = asking_with(
                    &hub,
                    ASKED,
                    &QueryOptions::get()
                        .with_timeout_ms(60_000)
                        .with_consolidation(ConsolidationMode::None)
                        .with_target_peer([node; 4]),
                );
                sim.turns_until("the addressed get to end", || *ended.lock().unwrap());
                let mut replies = replies.lock().unwrap().clone();
                replies.sort();
                replies
            };
            assert_eq!(
                asked(&sim, &hub, ASKED),
                [b"b".to_vec(), b"c".to_vec()],
                "CONTROL: a get addressed to no node is answered by both"
            );
            assert_eq!(addressed(0xc3), [b"c".to_vec()], "C's node alone answers");
            assert!(
                addressed(0xc9).is_empty(),
                "a node no face reaches is asked nothing"
            );
        });
    }
}

/// The routing session's tokens, liveliness subscribers and liveliness gets, through its router.
#[cfg(feature = "liveliness")]
mod routed_tokens {
    use super::*;
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};

    /// What a liveliness subscriber was told, each as its kind and key, in order.
    type Told = Arc<Mutex<Vec<String>>>;

    /// `session`'s token on `key`.
    fn token(session: &IpEngine, key: &str) -> EntityRow {
        session
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Token,
            )
            .expect("the session declares the token")
            .id
    }

    /// What a liveliness subscriber of `session` on `pattern` is told.
    fn living(session: &IpEngine, pattern: &str, history: bool) -> Told {
        let told = Told::default();
        let into = told.clone();
        session
            .declare_entity_on_wire(
                pattern,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::LivelinessSubscriber {
                    history,
                    sink: LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        let kind = match sample.kind {
                            LivelinessSampleKind::Put => "Put",
                            LivelinessSampleKind::Delete => "Delete",
                        };
                        into.lock()
                            .unwrap()
                            .push(format!("{kind} {}", sample.keyexpr));
                    }),
                },
            )
            .expect("the session declares the liveliness subscriber");
        told
    }

    fn told(told: &Told) -> Vec<String> {
        told.lock().unwrap().clone()
    }

    /// The routing session's tokens and liveliness subscribers are the router's: a token of B
    /// reaches the hub's liveliness subscriber and its retraction does, the hub's own token reaches
    /// C's subscriber, and a subscriber declared after a token is alive is told it only where it
    /// asked for history. Turned red by a liveliness subscriber the router is not asked for
    /// (`HostAs::Liveliness` in `CoopEngine::host_in_router`: the hub hears nothing), a token the
    /// router does not hold (`HostAs::Token`: C hears nothing), or the tokens the router told not
    /// counted per subscriber (`RoutedTokens::up`: the subscriber with no history is told B's).
    #[test]
    fn the_routing_sessions_liveliness_is_the_routers() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            let at_hub = living(&hub, "demo/live/**", false);
            sim.turns_to_rest();
            let of_b = token(&b, "demo/live/b");
            sim.turns_until("the hub to be told B's token", || !told(&at_hub).is_empty());
            assert_eq!(told(&at_hub), ["Put demo/live/b"]);
            assert_eq!(
                b.undeclare_entity(of_b),
                wz_capi_port::Retraction::Retracted
            );
            sim.turns_until("the hub to be told it went", || told(&at_hub).len() == 2);
            assert_eq!(told(&at_hub), ["Put demo/live/b", "Delete demo/live/b"]);

            let at_c = living(&c, "demo/live/**", false);
            sim.turns_to_rest();
            token(&hub, "demo/live/hub");
            sim.turns_until("C to be told the hub's token", || {
                told(&at_c).iter().any(|got| got == "Put demo/live/hub")
            });

            token(&b, "demo/live/b2");
            sim.turns_until("the hub to be told B's second token", || {
                told(&at_hub).iter().any(|got| got == "Put demo/live/b2")
            });
            let with_history = living(&hub, "demo/live/**", true);
            let without = living(&hub, "demo/live/**", false);
            sim.turns_until("the history to be told", || {
                told(&with_history)
                    .iter()
                    .any(|got| got == "Put demo/live/b2")
            });
            sim.turns_to_rest();
            assert!(
                !told(&without)
                    .iter()
                    .any(|got| got.ends_with("demo/live/b2")),
                "a subscriber that asked no history is not told a token alive before it"
            );
        });
    }

    /// The routing session's liveliness get is answered by the router with the tokens of the
    /// other nodes its tables hold, and ends; one no token meets ends with nothing. Turned red
    /// by a liveliness get that holds no leg on the router (`CoopEngine::ask_legs`: nothing
    /// answers), or one the router's tables are not read for (`CoopEngine::route_snapshot`).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_routing_sessions_liveliness_get_is_answered_by_the_router() {
        use wz_capi_port::ReplyCallback;
        use wz_session_core::reply_sink::{DeadlineTold, ReplyRef};
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            let watch = living(&hub, "demo/live/**", false);
            token(&b, "demo/live/b");
            token(&c, "demo/live/c");
            sim.turns_until("the router to hold both tokens", || told(&watch).len() == 2);
            let alive = |pattern: &str| {
                struct End(Arc<Mutex<bool>>);
                impl Drop for End {
                    fn drop(&mut self) {
                        *self.0.lock().unwrap() = true;
                    }
                }
                let keys = Arc::new(Mutex::new(Vec::<String>::new()));
                let ended = Arc::new(Mutex::new(false));
                let end = End(ended.clone());
                let into = keys.clone();
                hub.get(
                    wz_capi_port::GetAsk {
                        keyexpr: pattern,
                        wire: &WireKey::literal(),
                        of: wz_capi_port::GetOf::Tokens {
                            timeout_ms: 60_000,
                            told: DeadlineTold::Reply,
                        },
                    },
                    None,
                    ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                        let _held = &end;
                        into.lock().unwrap().push(reply.keyexpr.to_owned());
                    }),
                )
                .expect("the engine asks a liveliness get");
                sim.turns_until("the liveliness get to end", || *ended.lock().unwrap());
                let mut keys = keys.lock().unwrap().clone();
                keys.sort();
                keys
            };
            assert_eq!(alive("demo/live/**"), ["demo/live/b", "demo/live/c"]);
            assert!(
                alive("demo/none/**").is_empty(),
                "a get no token meets ends with nothing"
            );
        });
    }
}
