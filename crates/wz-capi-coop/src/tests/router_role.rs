// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router role on this engine (`router`): the engine's router over two of its faces, a hub
//! that two clients dial in the simulated world (`tests::sim`), under each seed of its list. What
//! a client sends reaches the router through the read of the hub's face to it, and what the
//! router sends goes through the other face's own send place to the client at its end, whose
//! subscriber hears it.

mod becomes;
// What the session's links counted, read while another thread sends on one of them.
#[cfg(all(feature = "transport-stats", feature = "model", debug_assertions))]
mod counts;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use wz_capi_port::{
    EntityRow, FilterId, FilterPlane, FilteredPut, FilteredWrite, SubscriberSink, WireKey,
};
use wz_host_sync::Mutex;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
#[cfg(feature = "publish-target")]
use wz_session_core::session_tables::own_key::RowAsk;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, IpEngine, Sim};
#[cfg(wz_prepared_puts)]
use super::DoorPut;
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

/// The host the hub is on.
fn hub_host() -> IpAddr {
    host(2)
}

/// The configuration of a peer of the world on [`hub_host`], listening on a port the world's stack
/// picks there and dialling nothing.
fn hub_config() -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec![format!("tcp/{}:0", hub_host())])
}

/// What a node states where a document states nothing of it.
pub(super) fn node_ask() -> crate::NodeAsk {
    crate::NodeAsk {
        south: wz_session_core::region_partition::SouthPartition::Auto,
        timestamping: wz_node_time::node_clock::TimestampingEnabled::default(),
        runtime_limits: wz_session_core::limits::RuntimeLimits::BUILD,
        drop_future_timestamp: false,
        interest_timeout: None,
        link_weights: Default::default(),
    }
}

/// [`hub_config`] stating a router node (`CoopConfig::node`): the session routes from its open.
fn node_config() -> crate::tests::Stated {
    hub_config().with(|config| CoopConfig {
        whatami: WhatAmI::Router,
        node: Some(node_ask()),
        ..config
    })
}

/// A clock of the simulation that tells the wall clock's time too, as the clock of a session of a
/// world above this crate does.
#[derive(Clone)]
struct ToldClock(super::sim::SetClock);

impl crate::ClockSource for ToldClock {
    fn now_us(&self) -> u64 {
        self.0.now_us()
    }

    fn tells_the_wall() -> bool {
        true
    }

    fn wall_ns(&self) -> Option<u64> {
        Some(1)
    }
}

/// Route the faces of a session `config` opens on [`ToldClock`].
fn route_on_a_told_clock(sim: &Sim, config: crate::tests::Stated) {
    let policy = crate::engine::resolve_policy(&config);
    let session: Result<crate::EngineHold<crate::Session<_, ToldClock>>, _> =
        crate::Session::open_made_in(
            sim.ip_links(hub_host()),
            ToldClock(sim.clock()),
            sim.entropy_on(hub_host()),
            config,
            policy,
            crate::OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            },
        );
    session.expect("the session opens").route_faces();
}

/// A router made of a session that states no node stamps by the host's wall clock, so a session whose
/// clock tells another is refused one (`Session::router_of`); one that states its node is given the
/// router, which stamps by the clock, and so is a session whose clock tells none (the CONTROLs). Turned
/// red by a router made with the refusal left out, which would stamp a world's data by the host's time.
#[test]
#[should_panic(
    expected = "a router of a session that states no node stamps by the host's wall clock"
)]
fn a_router_of_no_node_is_refused_a_session_whose_clock_tells_a_wall() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.open_ip_on(hub_host(), hub_config()).route_faces();
        route_on_a_told_clock(&sim, node_config());
        route_on_a_told_clock(&sim, hub_config());
    });
}

/// `engine`, opened on [`hub_config`], handed to the world, with the endpoint it is bound to.
fn handed_hub(sim: &Sim, engine: crate::EngineHold<IpEngine>) -> (HandedSession, String) {
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    (sim.hand(engine), endpoint)
}

/// A peer of the world on [`hub_config`] under the policy its configuration resolves to.
fn hub(sim: &Sim) -> (HandedSession, String) {
    handed_hub(sim, sim.open_ip_on(hub_host(), hub_config()))
}

/// A client of the world on `10.0.0.{last}`, the node `id`, dialling `hub`.
fn client(sim: &Sim, last: u8, id: u8, hub: &str) -> HandedSession {
    sim.open_handed(
        host(last),
        client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(id),
                ..asks
            })
            .dial(vec![hub.to_owned()]),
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
            wz_capi_port::ListenerAsk::subscriber(
                origin,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber")
        .id;
    (heard, row)
}

/// A write of the routing session's publisher goes to the router while its filter holds no answer
/// of the router's yet: the filter is declared after C's subscriber, and the write is made before
/// the session serves its own entry, which asks the router. That the filter still reads nothing
/// matching then is the CONTROL. Turned red by a filter that holds the write back on that reading
/// in the router role (`Declarations::publish_verdicts` without the router's case: C hears nothing), as
/// the router routes each write by its own tables.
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
                Locality::Remote,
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

/// The id of a filter of `plane` on [`KEY`] that writes to `destination`, declared on `hub` as a
/// publisher's or a querier's is: one that reaches other nodes asks for their interest.
fn filtering(hub: &IpEngine, plane: FilterPlane, destination: Locality) -> FilterId {
    let ask = destination.allows_remote().then_some(InterestAsk {
        mapping_id: 0,
        suffix: Some(KEY),
        aggregate: false,
    });
    hub.declare_write_filter(plane, KEY, &WireKey::literal(), ask, destination, None)
        .expect("the hub declares the filter")
        .id
}

/// The router holds the interest of each publisher of the routing session, in every build of the
/// router: one declared before the router was made and one declared after, each until it is
/// undeclared. Turned red by a router made without the filters the session holds
/// (`Session::host_session_entities`), and by a declaration or an undeclaration of a filter the
/// router is not told of (`Session::ask_in_router`, `Session::undeclare_write_filter`).
#[test]
fn the_router_holds_the_interest_of_each_publisher_until_it_is_undeclared() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, _) = hub(&sim);
        let early = filtering(&hub, FilterPlane::Subscribers, Locality::Remote);
        assert_eq!(
            hub.router_held_interests(false),
            None,
            "no router is made yet"
        );
        hub.route_faces();
        assert_eq!(
            hub.router_held_interests(false),
            Some(1),
            "the one declared before"
        );
        let late = filtering(&hub, FilterPlane::Subscribers, Locality::Remote);
        assert_eq!(hub.router_held_interests(false), Some(2));
        assert_eq!(
            hub.router_held_interests(true),
            Some(0),
            "CONTROL: no querier is declared"
        );
        hub.undeclare_write_filter(early);
        assert_eq!(hub.router_held_interests(false), Some(1));
        hub.undeclare_write_filter(late);
        assert_eq!(hub.router_held_interests(false), Some(0));
    });
}

/// The router holds the interest of each publisher and querier of the routing session that writes
/// to other nodes: one declared before the router was made, one declared after, one whose reach
/// came to admit other nodes, and none once undeclared or once its reach admits the session
/// alone. CONTROL: the filter of an entity that writes to its own session is held by none, which
/// only a build that delivers to the session's own entities declares. Turned
/// red by a router made without the filters the session holds (`Session::host_session_entities`),
/// a declaration, a change of reach or an undeclaration of a filter the router is not told of
/// (`Session::ask_in_router`, `Session::ask_in_router_anew`, `Session::undeclare_write_filter`).
#[cfg(all(
    feature = "local-subscriber",
    any(feature = "query", feature = "queryable")
))]
#[test]
fn the_router_holds_the_interest_of_each_publisher_that_writes_to_other_nodes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, _) = hub(&sim);
        let filtering = |plane, destination| filtering(&hub, plane, destination);
        let held = || {
            (
                hub.router_held_interests(false),
                hub.router_held_interests(true),
            )
        };
        let early = filtering(FilterPlane::Subscribers, Locality::Any);
        assert_eq!(held(), (None, None), "no router is made yet");
        hub.route_faces();
        assert_eq!(held(), (Some(1), Some(0)), "the publisher declared before");
        let querier = filtering(
            FilterPlane::Queryables {
                complete_required: false,
            },
            Locality::Remote,
        );
        let own = filtering(FilterPlane::Subscribers, Locality::SessionLocal);
        assert_eq!(held(), (Some(1), Some(1)), "CONTROL: not the session's own");
        hub.reach_write_filter(own, Locality::Any);
        assert_eq!(held(), (Some(2), Some(1)));
        hub.reach_write_filter(own, Locality::SessionLocal);
        assert_eq!(held(), (Some(1), Some(1)));
        hub.undeclare_write_filter(early);
        hub.undeclare_write_filter(querier);
        assert_eq!(held(), (Some(0), Some(0)));
    });
}

/// A subscriber C declared before the hub's router is made hears the put the hub publishes after:
/// the router that holds C's face holds what C declared on it before, as the session read it.
/// CONTROL: the hub's filter on the key opens on C's declaration before the router is made.
/// Turned red by a router made over a face whose peer's declarations it never reads
/// (`Session::route_faces`, `Session::hold_in_router`).
#[test]
fn a_subscriber_declared_before_the_router_is_made_hears_what_it_routes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
        let at_c = hearing(&c, KEY);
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
                Locality::Remote,
                None,
            )
            .expect("the hub declares the filter")
            .id;
        sim.turns_until("CONTROL: C's subscriber to open the hub's filter", || {
            !hub.write_filter_active(filter)
        });
        assert_eq!(hub.route_faces(), 1, "the router holds the face");
        sim.turns_to_rest();
        let options = PublishOptions::put().with_locality(Locality::Remote);
        assert!(matches!(
            hub.publish_filtered(filter, b"routed", FilteredWrite::Options(&options)),
            FilteredPut::Sent(Ok(_))
        ));
        sim.turns_until("C to hear the routed put", || {
            heard(&at_c).iter().any(|got| got == b"routed")
        });
    });
}

/// A write filter C asked the hub about before the hub's router is made opens on the subscriber
/// the hub declares after: the hub's links answer their peers' Interests (the `interest-answer`
/// policy on), so the session kept the FUTURE half of C's Interest, and the router that holds C's
/// face from then holds it and answers it. CONTROL: before the router is made the filter stays
/// shut, no subscriber being on the key. Turned red by a router made over a face whose peer's
/// Interests the session keeps (`PeerTables::hand_over`, `Session::hold_in_router`).
#[cfg(feature = "interest-answer")]
#[test]
fn an_interest_asked_before_the_router_is_made_is_answered_by_the_router() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = hub_config();
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
            .expect("a build carrying interest-answer admits it on");
        let (hub, hub_at) = handed_hub(
            &sim,
            sim.open_ip_keyed(hub_host(), config, policy, crate::OpenKeyIds::none())
                .expect("the hub opens"),
        );
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
        let filter = c
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(KEY),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("C declares the filter")
            .id;
        sim.turns_to_rest();
        assert!(
            c.write_filter_active(filter),
            "CONTROL: no subscriber is on the key, so C's filter stays shut"
        );
        assert_eq!(hub.route_faces(), 1, "the router holds the face");
        sim.turns_to_rest();
        hearing(&hub, KEY);
        sim.turns_until("the hub's subscriber to open C's filter", || {
            !c.write_filter_active(filter)
        });
    });
}

/// A bare put the hub's take prepared before its router is made is sent as prepared no more once
/// the router speaks for the session: the make of the router forgets it as its hold lets go, and a
/// bare put is not plain, and goes with options, which the router routes by its own tables
/// (`Session::route_own_put`). CONTROL: before the router is made, a bare put after the first two
/// is sent as prepared. Turned red by a make of the router whose let-go leaves the put kept
/// (`Declarations::write_verdicts_at` and the inputs' `speaks`), or by a prepared put read
/// before the router's case (`Session::put_on_links`).
#[cfg(wz_prepared_puts)]
#[test]
fn a_put_prepared_before_the_router_is_made_is_left_to_the_router() {
    use std::sync::atomic::Ordering;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
        // C's subscriber opens the hub's filter.
        hearing(&c, KEY);
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let (_hold, filter) = super::plain_put::way_with(&*hub, KEY, params, |filter| {
            sim.turns_until("C's subscriber to open the hub's filter", || {
                !hub.write_filter_active(filter)
            });
        });
        let prepared = || hub.takes.prepared.load(Ordering::SeqCst);
        let bare_put = || hub.put_bare(filter, b"v");
        for _ in 0..3 {
            assert_eq!(bare_put(), FilteredPut::Sent(Ok(0)), "CONTROL: sent");
        }
        let ready = prepared();
        assert_eq!(bare_put(), FilteredPut::Sent(Ok(0)), "CONTROL: sent");
        assert_eq!(
            prepared() - ready,
            1,
            "CONTROL: a bare put before the router is made is sent as prepared"
        );
        assert_eq!(hub.route_faces(), 1, "the router holds the face");
        assert!(
            !hub.prepared_stands(filter),
            "the make of the router forgot the prepared put"
        );
        let ready = prepared();
        assert!(
            matches!(
                super::put_by_door(&*hub, filter, b"v", &PublishOptions::put()),
                (FilteredPut::Sent(Ok(_)), true)
            ),
            "the put after it is sent with options, which the router routes"
        );
        assert_eq!(prepared(), ready, "and is not sent as prepared");
    });
}

/// The key the routing session's matching listener watches.
#[cfg(feature = "key-matching-listener")]
const MATCHED: &str = "demo/matched/**";

/// The hub's matching listener on a key is told as C, a face's peer, declares a subscriber on it
/// and as that one goes, as the router holds them, and the hub's matching status of the other
/// nodes reads the same; a status of the session's own entities alone reads none of C's, nor does
/// a listener of them. Turned red by filters read off the faces' peers once the router speaks for
/// the session (`Peers::routed` in `Declarations::peers`: no peer of a face declares anything to the
/// session), answers the router is not asked again for when its tables are written
/// (`Session::match_in_router`), or a status read off the faces
/// (`Session::routed_matching` in `Session::matching_status`).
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
                MatchingSink::shared(move |matching: bool| into.lock().push(matching)),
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
        assert!(remote.lock().is_empty(), "nothing matches yet");
        assert_eq!(status(Locality::Remote), Some(false));
        let (_, row) = hearing_from(&c, "demo/matched/x", Locality::Any);
        sim.turns_until("the listener to be told C's subscriber", || {
            !remote.lock().is_empty()
        });
        assert_eq!(*remote.lock(), [true]);
        assert_eq!(status(Locality::Remote), Some(true));
        assert_eq!(status(Locality::Any), Some(true));
        assert_eq!(
            status(Locality::SessionLocal),
            Some(false),
            "the session's own entities alone match none of C's"
        );
        assert_eq!(c.undeclare_entity(row), wz_capi_port::Retraction::Retracted);
        sim.turns_until("the listener to be told it went", || {
            remote.lock().len() == 2
        });
        assert_eq!(*remote.lock(), [true, false]);
        assert_eq!(status(Locality::Remote), Some(false));
        sim.turns_to_rest();
        assert!(
            own.lock().is_empty(),
            "a listener of the session's own entities is told none of C's"
        );
    });
}

/// What `heard` holds now.
fn heard(heard: &Heard) -> Vec<Vec<u8>> {
    heard.lock().clone()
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
/// (`Session::walk`), or a look that hands the router no link (`Session::hold_in_router`).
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
            unrouted.lock().is_empty(),
            "CONTROL: a hub that routes nothing forwards nothing"
        );
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        let heard = hearing(&c, KEY);
        sim.turns_to_rest();
        put(&b, KEY, b"routed");
        sim.turns_until("C to hear the put the router sent it", || {
            heard.lock().iter().any(|got| got == b"routed")
        });
        sim.turns_to_rest();
        assert_eq!(
            heard.lock().as_slice(),
            [b"routed".to_vec()],
            "C hears the routed put once"
        );
    });
}

/// A put B names by an id of the build's key table, on its link to the hub, which agreed the table
/// (the hub and the clients are one build), is read by the hub's router in the table as the face
/// registered it agreed, and routed to C, whose subscriber hears it. In a build given no table B
/// names the key whole and the put is routed all the same. The CONTROL is the table's answer for
/// the key in a run that names a table to the build. Turned red by a router that reads no table on
/// its faces (`RouterFaceState::key_spaces`, `FaceIo::key_table_reading`): C hears nothing.
#[cfg(feature = "static-key-ids")]
#[test]
fn a_put_named_by_the_key_tables_id_is_read_by_the_router_and_routed() {
    const LISTED: &str = "built/rig";
    if std::env::var_os("WZ_STATIC_KEY_IDS").is_some() {
        assert!(
            wz_session_core::named_key::NamedKey::by_key_table(LISTED).is_some(),
            "CONTROL: a run that names a table was built with it"
        );
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        let heard = hearing(&c, LISTED);
        sim.turns_to_rest();
        put(&b, LISTED, b"by id");
        sim.turns_until("C to hear the put the router read", || {
            heard.lock().iter().any(|got| got == b"by id")
        });
    });
}

/// A subscriber C declared before the hub's router is made, which the hub's rows of C's
/// declarations had no room for past their quota, still hears what the router routes on its key
/// from B: the rows that missed it hand the router a subscriber on every key in its place
/// (`PeerTables::hand_over`), as they reach every key themselves. The CONTROL is the subscriber
/// the rows held, which hears the put on its own key. Turned red by a router handed C's held rows
/// alone, which routes B's put on the missed key to no face.
#[test]
fn a_subscriber_the_hub_had_no_room_for_hears_what_its_router_routes() {
    use wz_session_core::limit_binding::Quota;
    const HELD: &str = "demo/held";
    const MISSED: &str = "demo/missed";
    let mut limits = hub_config().limits;
    if limits.select_max_remote_decls(Quota::at_most(1)).is_err() {
        // A build whose domain is one value states no lower quota.
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) =
            handed_hub(&sim, sim.open_ip_on(hub_host(), hub_config().under(limits)));
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        let held = hearing(&c, HELD);
        sim.turns_to_rest();
        let missed = hearing(&c, MISSED);
        sim.turns_to_rest();
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        sim.turns_to_rest();
        put(&b, HELD, b"held");
        sim.turns_until(
            "CONTROL: C to hear the put on the key the rows held",
            || heard(&held).iter().any(|got| got == b"held"),
        );
        put(&b, MISSED, b"missed");
        sim.turns_until("C to hear the put on the key the rows missed", || {
            heard(&missed).iter().any(|got| got == b"missed")
        });
    });
}

/// A session whose config states a node (`CoopConfig::node`) routes from its open, as a node of
/// its role: the router is made before any face comes up, so a put B sends reaches C with no call
/// of `route_faces`, and the router holds both faces once they are up. The CONTROL is the test
/// above, whose hub states no node and forwards nothing until it is told to route. Turned red by
/// an open that makes no router for a node (`Session::open_links_until`: C hears nothing).
#[test]
fn a_session_that_states_a_node_routes_from_its_open() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        let heard = hearing(&c, KEY);
        sim.turns_to_rest();
        put(&b, KEY, b"routed");
        sim.turns_until("C to hear the put the router sent it", || {
            heard.lock().iter().any(|got| got == b"routed")
        });
        assert_eq!(
            hub.route_faces(),
            2,
            "the router the open made holds both faces"
        );
    });
}

/// The router's keys are the two words the session's source gives once the open drew what goes
/// before them (the place it counts its entities from, as its zid is its config's, its groups'
/// member index where its groups keep one, its namespace's where it states one), none drawn for the
/// zid its config states: the router a node makes at its open hashes alike in every run of one seed.
/// Turned red by keys drawn of another source or at another place among the open's draws
/// (`Session::assemble`).
#[test]
fn the_routers_keys_are_the_sessions_draws_after_its_other_keys() {
    use std::hash::BuildHasher as _;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = node_config().asking(|asks| crate::OpenAsks {
            #[cfg(feature = "routing-namespace")]
            namespace: Some(
                wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr::new("ns")
                    .expect("a namespace"),
            ),
            ..asks
        });
        let engine = sim.open_ip_on(hub_host(), config);
        let mut source = sim.entropy_on(hub_host());
        #[cfg(any(feature = "group", feature = "advanced"))]
        let _entities_from = wz_session_core::entropy::EntropySource::try_next_u64(&mut source)
            .expect("the seed gives");
        #[cfg(all(feature = "group", feature = "grow-with-peers"))]
        let _member_keys =
            <crate::PeerGrowth as wz_session_core::table_growth::TableGrowth>::draw_index_keys(
                &mut source,
            )
            .expect("the seed gives");
        #[cfg(feature = "routing-namespace")]
        let _namespace_keys =
            wz_session_core::table_hasher::TableHasher::draw(&mut source).expect("the seed gives");
        let expected =
            wz_router_core::hash::RemoteKeyHasher::draw(&mut source).expect("the seed gives");
        let drawn = engine.drawn_router_keys();
        for key in ["demo/**", KEY] {
            assert_eq!(drawn.hash_one(key), expected.hash_one(key));
        }
    });
}

/// A session closed before its router is made makes none: it routes no face and holds no router
/// of keys its open drew for it. The CONTROL is a hub of the same config left open, whose call
/// makes its router. Turned red by a router made for a session already closed
/// (`Session::make_node`).
#[test]
fn a_session_closed_before_its_router_is_made_makes_none() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let open = sim.open_ip_on(hub_host(), hub_config());
        assert!(
            !open.router_made(),
            "a hub that states no node has no router at its open"
        );
        assert_eq!(open.route_faces(), 0, "no face is up");
        assert!(
            open.router_made(),
            "an open session's call makes its router"
        );

        let closed = sim.open_ip_on(
            host(5),
            hub_config().listen(vec![format!("tcp/{}:0", host(5))]),
        );
        wz_capi_port::SessionDrive::close(&*closed);
        assert_eq!(closed.route_faces(), 0, "a closed session routes no face");
        assert!(!closed.router_made(), "and makes no router");
    });
}

/// A node at rest is turned once for each of its router's ticks and no more: the tick finds nothing
/// due, so it wakes the session for nothing, and the session's next wait is the next tick's. A
/// client is up and declared a subscriber, so the node holds what a tick looks at. The CONTROL is
/// that every period turned the session. Turned red by a tick that writes the router's tables with
/// nothing due (`RouterInbound::tick`), which has the session look at them again at once.
#[test]
fn a_node_at_rest_is_turned_once_a_tick() {
    const PERIODS: usize = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
        let client = client(&sim, 3, 0xb2, &hub_at);
        let _heard = hearing(&client, KEY);
        sim.turns_until("the hub to hold the client's subscriber", || {
            hub.router_holds_remote_subscriber(KEY) == Some(true)
        });
        let period_ms = hub.router_period_ms().expect("a node has a router");
        // The trees the client's face made due are the next tick's.
        sim.advance_ms(period_ms);
        sim.turns_to_rest();
        let turns = || {
            hub.takes
                .session_turns
                .load(std::sync::atomic::Ordering::SeqCst)
        };
        let mut told = Vec::new();
        for _ in 0..PERIODS {
            let before = turns();
            sim.advance_ms(period_ms);
            sim.turns_to_rest();
            told.push(turns() - before);
        }
        assert_eq!(told, [1; PERIODS], "seed {seed:#x}");
    });
}

/// A node stepped late, each time by less than its router's period, still ticks once for each
/// period that passes: a tick's lateness moves none after it. The clock moves by seven tenths of a
/// period at a time, so nearly every tick is judged late. Turned red by a tick counted from the
/// turn that took the one before (`Session::router_turn`), which comes every other step: 35 ticks
/// in these 49 periods.
#[test]
fn a_node_turned_late_still_ticks_once_a_period() {
    const STEPS: u64 = 70;
    const PERIODS: usize = 49;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, _) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
        let period_ms = hub.router_period_ms().expect("a node has a router");
        assert_eq!(period_ms % 10, 0, "CONTROL: seven tenths of it is whole");
        sim.advance_ms(period_ms);
        sim.turns_to_rest();
        let turns = || {
            hub.takes
                .session_turns
                .load(std::sync::atomic::Ordering::SeqCst)
        };
        let before = turns();
        for _ in 0..STEPS {
            sim.advance_ms(period_ms * 7 / 10);
            sim.turns_to_rest();
        }
        let ticked = turns() - before;
        assert!(
            (PERIODS - 1..=PERIODS + 1).contains(&ticked),
            "seed {seed:#x}: {ticked} ticks in {PERIODS} periods"
        );
    });
}

/// A routing session refuses a set of links, a retry and the all-or-none form by name, whatever its
/// policies say: its router sends by its own tables on every face they name, so each would be taken
/// and kept by nothing, and what a set limits would go to the faces it leaves out. A put of each
/// form, and a get, a subscriber, a write filter and a key on a set are refused, the get and the
/// subscriber letting go of their callbacks in the call, and C hears no put but the CONTROL's,
/// which states none; the CONTROL of the policies is that they are on. Turned red by a refusal that
/// reads the policies alone (`Session::routes_its_own`), under which C hears each put.
#[cfg(all(feature = "link-sets", feature = "query"))]
#[test]
fn a_routing_session_refuses_the_statements_its_router_would_not_keep() {
    use wz_capi_port::{FanoutError, Refusal, StatementNotHonoured};
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::link_restriction::{LinkRestriction, DIAL_SLOTS};
    use wz_session_core::policy::{MultiRouteAtomicTx, PublisherAdmissionRetry};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut policy = super::link_sets::sets_policy();
        policy
            .select_publisher_admission_retry(PublisherAdmissionRetry::On)
            .expect("the test build's domain holds every value");
        policy
            .select_multi_route_atomic_tx(MultiRouteAtomicTx::On)
            .expect("the test build's domain holds every value");
        assert!(
            policy.entity_link_restriction()
                && policy.publisher_admission_retry()
                && policy.multi_route_atomic_tx(),
            "CONTROL: the policies"
        );
        let (hub, hub_at) = handed_hub(
            &sim,
            sim.open_ip_keyed(hub_host(), node_config(), policy, crate::OpenKeyIds::none())
                .expect("the node opens"),
        );
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
        let at_c = hearing(&c, KEY);
        sim.turns_to_rest();
        // The hub dials nothing, so no face of it is one of the set.
        let away = LinkRestriction::only([DIAL_SLOTS.start]).expect("one slot");
        let refused = Refusal::NotHonoured(StatementNotHonoured::Links);

        let put = PublishOptions::put().with_locality(Locality::Remote);
        let retry = AdmissionRetry::new(1, 0).expect("one more pass");
        for (stated, why) in [
            (put.clone().with_links(away), StatementNotHonoured::Links),
            (
                put.clone().with_admission_retry(retry),
                StatementNotHonoured::AdmissionRetry,
            ),
            (put.clone().with_atomic_tx(), StatementNotHonoured::AtomicTx),
        ] {
            assert_eq!(
                hub.publish_on_wire_all(KEY, &WireKey::literal(), b"stated", &stated),
                Err(FanoutError::NotHonoured(why))
            );
        }
        let opts = super::get::remote_get().with_links(away);
        let (asked, leg) = super::get::ask(&*hub, KEY, &opts, None);
        assert_eq!(asked, Err(refused));
        assert!(leg.lock().unwrap().ended, "the get let go of its callback");
        let held = Arc::new(());
        let kept = held.clone();
        assert_eq!(
            hub.declare_entity_on_link_set(
                KEY,
                WireKey::literal(),
                away,
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let _ = &kept;
                    }),
                ),
            )
            .map(|declared| declared.id),
            Err(refused)
        );
        assert_eq!(Arc::strong_count(&held), 1, "the subscriber let go of its");
        let filter = filtering(&hub, FilterPlane::Subscribers, Locality::Remote);
        assert_eq!(hub.limit_write_filter_links(filter, away), Err(refused));
        assert_eq!(
            hub.declare_write_filter_on_link_set(
                wz_capi_port::FilterOrder {
                    plane: FilterPlane::Subscribers,
                    keyexpr: KEY,
                    wire: &WireKey::literal(),
                    ask: None,
                    destination: Locality::Remote,
                    schema: None,
                },
                away
            )
            .map(|declared| declared.id),
            Err(refused)
        );
        assert_eq!(hub.acquire_keyexpr_on(KEY, away).map(|_| ()), Err(refused));

        hub.publish_on_wire_all(KEY, &WireKey::literal(), b"every", &put)
            .expect("CONTROL: a put that states none is sent");
        sim.turns_until("C to hear the put that states none", || {
            heard(&at_c).iter().any(|got| got == b"every")
        });
        assert_eq!(heard(&at_c), [b"every".to_vec()], "a refused put");
    });
}

/// Two router nodes, the second dialling the first (the multi-hop of a router pair): B dials R1, C
/// dials R2, and B's put reaches C over the link between the two routers, once. What zenoh's router
/// does over that link is read off each router in turn, so a failure names the step that broke:
/// a link to a router adds the other to the graph of the routers at once
/// (`zenoh/src/net/routing/hat/router/mod.rs` @ `let link_id = self.net_mut().add_link(transport.clone());`),
/// and the trees over that graph are computed `TREES_MS` later;
/// the subscriber C declared to R2 is declared on to the routers of R2's tree as R2's own
/// (`zenoh/src/net/routing/hat/router/pubsub.rs` @
/// `self.propagate_sourced_subscriber(ctx.tables, &res, &other_info, None, &ctx.tables.zid);`),
/// so R1 holds it; R1 routes B's put to the face of that router
/// (`zenoh/src/net/routing/hat/router/pubsub.rs` @ `fn insert_faces_for_subs(`), so R2's faces
/// count it; and R2 hands it to C. The CONTROL, run first under each seed, is one node that B
/// and C both dial, where C hears the put once, and that R2 holds C's subscriber. Turned red by a
/// router that adds no node for a router it links to, declares no subscriber on to another router,
/// routes no put to a router's face, or forwards none of a router's puts to its clients.
#[test]
fn a_put_crosses_two_router_nodes_one_of_which_dialled_the_other() {
    each_seed(|seed| {
        {
            let sim = Sim::new(seed);
            let (r1, r1_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
            let b = client(&sim, 3, 0xb2, &r1_at);
            let c = client(&sim, 4, 0xc3, &r1_at);
            sim.turns_until("R1 to hold B and C", || r1.faces_up() == 2);
            let at_c = hearing(&c, KEY);
            sim.turns_to_rest();
            put(&b, KEY, b"one node");
            sim.turns_to_rest();
            assert_eq!(
                heard(&at_c),
                [b"one node".to_vec()],
                "CONTROL: C hears B's put through one router node, once"
            );
        }
        let sim = Sim::new(seed);
        let (r1, r1_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
        let far = host(6);
        let (r2, r2_at) = handed_hub(
            &sim,
            sim.open_ip_on(
                far,
                node_config()
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xa6),
                        ..asks
                    })
                    .dial(vec![r1_at.clone()])
                    .listen(vec![format!("tcp/{far}:0")]),
            ),
        );
        sim.turns_until("the two routers to hold each other", || {
            r1.faces_up() == 1 && r2.faces_up() == 1
        });
        let b = client(&sim, 3, 0xb2, &r1_at);
        let c = client(&sim, 4, 0xc3, &r2_at);
        sim.turns_until("R1 to hold B and R2 to hold C", || {
            r1.faces_up() == 2 && r2.faces_up() == 2
        });
        let at_c = hearing(&c, KEY);
        for _ in 0..3 {
            sim.turns_to_rest();
            sim.advance_ms(TREES_MS);
        }
        sim.turns_to_rest();
        assert_eq!(
            r2.router_holds_remote_subscriber(KEY),
            Some(true),
            "CONTROL: R2's router holds the subscriber C declared to it"
        );
        let linked = (
            r1.has_router_peer() && r2.has_router_peer(),
            r1.router_routers_known(),
            r2.router_routers_known(),
        );
        let declared_on = r1.router_holds_remote_subscriber(KEY);
        let counted_at_r2 = || router_messages(&r2);
        let before = counted_at_r2();
        put(&b, KEY, b"two nodes");
        sim.turns_to_rest();
        let sent_to_r2 = before.zip(counted_at_r2()).map(|(was, is)| is > was);
        assert_eq!(
            (linked, declared_on, sent_to_r2, heard(&at_c)),
            (
                (true, Some(2), Some(2)),
                Some(true),
                router_messages(&r2).map(|_| true),
                vec![b"two nodes".to_vec()]
            ),
            "((each holds the other as a router, R1's routers, R2's routers), R1 holds C's \
             subscriber, R2's faces counted the put R1 sent, what C heard)"
        );
    });
}

/// How long after a change of the graph of the routers its trees are computed again, which is
/// when a router declares on what its tree's children were not told
/// (`zenoh/src/net/routing/hat/mod.rs` @ `pub static ref TREES_COMPUTATION_DELAY_MS: u64 = 100;`).
const TREES_MS: u64 = 100;

/// A router node declares on to a router that joins it `TREES_MS` after the link came up, wherever in
/// the period of its tick that was: links that come up within that time of each other are told in one
/// recompute, not in two where a tick falls between them. The CONTROL is that the router that joined
/// holds the subscriber then. Turned red by a tick that computes the trees whatever time has passed
/// since the change (`Session::carry_router`), or by one whose next is not the trees' due
/// (`Session::router_turn`).
#[test]
fn a_router_that_joins_is_declared_to_a_window_later_wherever_the_tick_stands() {
    each_seed(|seed| {
        for into_the_period in [0, 1, 40, TREES_MS - 1] {
            let sim = Sim::new(seed);
            let (r1, r1_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
            let c = client(&sim, 3, 0xc3, &r1_at);
            sim.turns_until("R1 to hold C", || r1.faces_up() == 1);
            let _heard = hearing(&c, KEY);
            sim.turns_to_rest();
            sim.advance_ms(into_the_period);
            sim.turns_to_rest();
            let far = host(6);
            let (r2, _) = handed_hub(
                &sim,
                sim.open_ip_on(
                    far,
                    node_config()
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xa6),
                            ..asks
                        })
                        .dial(vec![r1_at.clone()])
                        .listen(vec![format!("tcp/{far}:0")]),
                ),
            );
            sim.turns_until("the two routers to hold each other", || {
                r1.faces_up() == 2 && r2.faces_up() == 1
            });
            sim.turns_to_rest();
            let told = [TREES_MS - 1, 1].map(|ms| {
                sim.advance_ms(ms);
                sim.turns_to_rest();
                r2.router_holds_remote_subscriber(KEY)
            });
            assert_eq!(
                told,
                [Some(false), Some(true)],
                "seed {seed:#x}, {into_the_period} ms into the period: whether R2 holds the \
                 subscriber before the window ended and at its end"
            );
        }
    });
}

/// The weight a router node states for another router (`NodeAsk::link_weights`) is the one its
/// link to it carries: it rides the link-state the node floods, so the router at the far end reads
/// it as its neighbour's and both weigh the link by it. The CONTROL, run first under each seed, is
/// the same pair with none stated, whose link carries none. Turned red by a router made without the
/// weights its node states (`Session::router_of`).
#[test]
fn a_router_nodes_link_carries_the_weight_its_node_states() {
    use wz_routing_graph::{LinkEdgeWeight, LinkInfo, Zid};

    const NEAR: u8 = 0xa1;
    const FAR: u8 = 0xa6;
    let zid = |byte: u8| Zid::from_slice(&[byte; 4]);
    // What R1 reports of its link to R2 and R2 of its link to R1, where R1 states `weight` for R2.
    let reported = |seed: u64, weight: Option<u16>| -> [Option<LinkInfo>; 2] {
        let sim = Sim::new(seed);
        let stated = node_config()
            .with(|config| CoopConfig {
                node: Some(crate::NodeAsk {
                    link_weights: weight
                        .map(|weight| (zid(FAR), LinkEdgeWeight::from_raw(weight)))
                        .into_iter()
                        .collect(),
                    ..node_ask()
                }),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(NEAR),
                ..asks
            });
        let (r1, r1_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), stated));
        let far = host(6);
        let (r2, _) = handed_hub(
            &sim,
            sim.open_ip_on(
                far,
                node_config()
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(FAR),
                        ..asks
                    })
                    .dial(vec![r1_at])
                    .listen(vec![format!("tcp/{far}:0")]),
            ),
        );
        sim.turns_until("the two routers to hold each other", || {
            r1.faces_up() == 1 && r2.faces_up() == 1
        });
        for _ in 0..3 {
            sim.turns_to_rest();
            sim.advance_ms(TREES_MS);
        }
        sim.turns_to_rest();
        [(&r1, FAR), (&r2, NEAR)].map(|(router, to)| {
            router
                .router_links_reported()
                .expect("a node holds a router")
                .get(&zid(to))
                .copied()
        })
    };
    each_seed(|seed| {
        let [near, far] = reported(seed, None).map(|link| link.expect("CONTROL: the link is held"));
        assert_eq!(
            (near.src_weight, far.dst_weight),
            (None, None),
            "CONTROL: a link nobody weighed"
        );
        let [near, far] = reported(seed, Some(250)).map(|link| link.expect("the link is held"));
        assert_eq!(
            (near.src_weight, far.dst_weight),
            (Some(250), Some(250)),
            "R1 states it, and its link-state tells R2"
        );
        // Each end weighs the link by what was stated and the tie-break every edge carries, under
        // a hundredth of it and one for both ends.
        assert_eq!(near.actual_weight, far.actual_weight);
        assert!(
            (250..=253).contains(&near.actual_weight),
            "the link is weighed at {}",
            near.actual_weight
        );
    });
}

/// What the faces of `node`'s router counted, where the build counts it; `None` where it does not.
fn router_messages(node: &IpEngine) -> Option<u64> {
    #[cfg(wz_router_resource_snapshot)]
    {
        Some(node.router_reading().expect("a router").messages)
    }
    #[cfg(not(wz_router_resource_snapshot))]
    {
        let _ = node;
        None
    }
}

/// A put a face sends reaches the routing session's own subscribers through the router: one the
/// session declared before the router was made and one it declared after each hear B's put once,
/// and one that takes the session's own puts alone is not hosted and hears nothing. Once the later
/// one is undeclared, the router hosts it no more and the next put reaches the earlier one alone.
/// That C hears each put is the control that the router routed it. Turned red by a router made
/// without the subscribers the session holds (`Session::host_session_subscribers` in
/// `Session::route_faces`), a declaration the router is not told of
/// (`Session::host_in_router` in `Session::declare_row`), a hand-out of what the router
/// handed that never runs (`Session::hand_routed` in `Session::carry_router`), a session
/// subscriber hosted whatever its origin, an undeclaration the router keeps hosting
/// (`Session::unhost_in_router` in `Session::undeclare_row`), or one of a word that names no row,
/// at another generation of the standing row's handle, that the router lets go of the row by.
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
        // The same handle at another whole generation, which no row standing was taken at.
        let other = EntityRow::from_bits(late_row.bits() + (1 << 32));
        assert_eq!(
            hub.undeclare_entity(other),
            wz_capi_port::Retraction::Unknown
        );
        assert_eq!(
            hub.router_hosted_subscribers(),
            Some(2),
            "a word that names no row lets the router's hosting be"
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
/// (`Session::route_own_put` in `Session::put_on_links`: C hears nothing), or one the
/// router hands back to the session's subscribers as well as to the faces (`Locality::Remote`
/// gone from both `Session::route_own_put` and `Session::host_in_router`).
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
/// the general publish's. Turned red by a filter read off the faces' peers (`Declarations::peers`: it
/// never reads C's subscriber), or a plain write sent the plain way, which the router is never
/// handed (`Session::put_on_links`).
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
                Locality::Remote,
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

/// The routing session's put addressed to one node, by its options or by its publisher's write
/// filter, is sent by the router to that node's face alone, where that node declared the key: C
/// hears it and B, which declared the key too, does not; one addressed to D, which declared
/// nothing, reaches no one. A filter addressed to C reads C's subscriber off the router, and one
/// addressed to D matches nothing. The CONTROL is the same put addressed to no node, which B and
/// C both hear. Turned red by an addressed put the router routes by its key
/// (`Session::route_own_put` with no `OwnSends::to`: B hears C's), a publisher's
/// node the router is not handed (`Session::row_node`: B hears the filter's write), or a
/// filter answered for the other nodes together (`RoutedMatches::declares_at`: the filter
/// addressed to D matches B's and C's subscribers).
#[cfg(feature = "publish-target")]
#[test]
fn the_routing_sessions_put_addressed_to_one_node_reaches_that_nodes_face_alone() {
    use wz_session_core::session_zid::SessionZid;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        let _d = client(&sim, 5, 0xd4, &hub_at);
        sim.turns_until("the hub to hold B, C and D", || hub.faces_up() == 3);
        assert_eq!(hub.route_faces(), 3, "the router holds the three faces");
        let at_b = hearing(&b, KEY);
        let at_c = hearing(&c, KEY);
        sim.turns_to_rest();
        let node = |id: u8| SessionZid::from([id; 4]);
        let addressed = |payload: &[u8], id: u8| {
            hub.publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                payload,
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_target_peer(node(id)),
            )
            .expect("a put the router carries");
        };
        put(&hub, KEY, b"all");
        sim.turns_until("B and C to hear the put to every node", || {
            !heard(&at_b).is_empty() && !heard(&at_c).is_empty()
        });
        addressed(b"to-c", 0xc3);
        addressed(b"to-d", 0xd4);
        addressed(b"to-b", 0xb2);
        sim.turns_until("B and C to hear the puts addressed to them", || {
            heard(&at_b).len() == 2 && heard(&at_c).len() == 2
        });
        let filter = |id: u8| {
            let mut ask = super::publisher_ask(super::levels_to(Locality::Remote), false);
            ask.node = Some(node(id));
            ask.aggregate = false;
            let ask = RowAsk::WriteFilter(&mut ask);
            let every = wz_session_core::link_restriction::EntityLinks::ANY;
            hub.declare_row(KEY, super::filter_key(None), every, ask)
                .expect("the hub declares the filter")
                .0
                .row_id()
        };
        let to_c = filter(0xc3);
        let to_d = filter(0xd4);
        sim.turns_until("the filter addressed to C to read C's subscriber", || {
            !hub.write_filter_active(to_c)
        });
        sim.turns_to_rest();
        assert!(
            hub.write_filter_active(to_d),
            "the filter addressed to D matches nothing: D declared nothing"
        );
        let options = PublishOptions::put().with_locality(Locality::Remote);
        for (filter, payload) in [(to_c, b"row-c"), (to_d, b"row-d")] {
            assert!(
                matches!(
                    hub.publish_filtered(filter, payload, FilteredWrite::Options(&options)),
                    FilteredPut::Sent(Ok(_))
                ),
                "the write is handed to the router"
            );
        }
        sim.turns_until("C to hear its publisher's write", || {
            heard(&at_c).len() == 3
        });
        sim.turns_to_rest();
        assert_eq!(heard(&at_b), [b"all".to_vec(), b"to-b".to_vec()]);
        assert_eq!(
            heard(&at_c),
            [b"all".to_vec(), b"to-c".to_vec(), b"row-c".to_vec()]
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
    put_riding(from, key, payload, CongestionControl::Block).expect("a put the links carry");
}

/// What `from` is told of a put of `payload` on `key` to its links, sent under `congestion`.
fn put_riding(
    from: &IpEngine,
    key: &str,
    payload: &[u8],
    congestion: CongestionControl,
) -> Result<usize, wz_capi_port::FanoutError> {
    from.publish_on_wire_all(
        key,
        &WireKey::literal(),
        payload,
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion),
    )
}

/// While the hub's face to C has no room, every put B sends reaches D, and none waits for C: the
/// router writes each leg to C without waiting and holds what C's link has no room for. Once C's
/// link has room again, what was held reaches C, in the order B sent it: the hub's read writes
/// what the link owed, which owes the router the offer of what it holds. That C heard less than
/// every put before it had room is the control. Turned red by a router whose legs wait for a
/// face's room (D hears nothing past C's fill), or an engine that never offers the router's held
/// messages again (`Session::carry_router`, `Session::owe_router_room`: C never hears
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
        sim.turns_until("D to hear every put", || at_d.lock().len() == PUTS);
        assert!(
            at_c.lock().len() < PUTS,
            "CONTROL: the face to C had no room for every put"
        );
        sim.give_room(to_c);
        sim.turns_until("C to hear every put once its face has room", || {
            at_c.lock().len() == PUTS
        });
        let sent: Vec<Vec<u8>> = (0..PUTS).map(payload).collect();
        assert_eq!(*at_c.lock(), sent, "C hears each put once, in order");
        assert_eq!(*at_d.lock(), sent, "D hears each put once, in order");
    });
}

/// How many puts longer than a batch B sends while the hub's face to C has no room, and the bytes
/// of each: together more than the face's link takes, so one of them finds no room partway, and each
/// more than a lane of [`short_lanes`] holds.
const LONG_PUTS: usize = 24;
const LONG_PUT_BYTES: usize = 3_500;

/// The `n`th of the puts longer than a batch, as long as the others.
fn long_payload(n: usize) -> Vec<u8> {
    let mut long = vec![0xa5; LONG_PUT_BYTES];
    long[0] = u8::try_from(n).expect("a test's count");
    long
}

/// [`hub_config`] with lanes that hold one batch each, so a put longer than two is a chain no send
/// that may not wait begins unless its link keeps it (`SessionLinkActions::try_send_network_message_qos`).
fn short_lanes() -> crate::tests::Stated {
    hub_config().with(|config| CoopConfig {
        tx_queue: wz_session_core::session_init_params::TxQueueConf {
            sizes: [1; wz_session_core::qos::Priority::NUM],
            ..config.tx_queue
        },
        ..config
    })
}

/// Puts longer than a batch that B sends while the hub's face to C has no room reach C once it has
/// some, whole and in the order B sent them: the read that routes each begins its chain on C's link,
/// which keeps it where a fragment finds no room, and what follows is held behind it. The CONTROLs
/// are that D, whose face has room, hears each of them, and that C heard none before it had room.
/// Turned red by a chain sent on with the wait of a send its link has none of
/// (`CoopFace::send_network_message_qos`), which its link's first want of room loses.
#[test]
fn a_chain_to_a_face_with_no_room_goes_on_once_it_has_some() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), short_lanes()));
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
        for n in 0..LONG_PUTS {
            put_blocking(&b, KEY, &long_payload(n));
        }
        sim.turns_until("CONTROL: D to hear every long put", || {
            at_d.lock().len() == LONG_PUTS
        });
        assert!(heard(&at_c).is_empty(), "CONTROL: C's link had no room");
        sim.give_room(to_c);
        sim.turns_until("C to hear every long put once its face has room", || {
            at_c.lock().len() == LONG_PUTS
        });
        assert!(
            (0..LONG_PUTS).all(|n| at_c.lock()[n] == long_payload(n)),
            "C hears each put whole, in order"
        );
    });
}

/// Puts of the hub's own, longer than a batch and sent to wait for room, reach C whole and in order
/// though its link has none until some time into them: the session waits for each face's room with
/// the router's tables let go of, as it does for its links' without a router. The CONTROL is that
/// the clock reached the time C's room came back at, which only a wait takes it to. Turned red by a
/// put its router's leg is asked for room once (`Session::owed_legs` without
/// `Session::until_room`), which is refused with the clock standing still.
#[test]
fn the_nodes_own_blocking_puts_wait_for_a_face_with_no_room() {
    use wz_runtime_coop::ClockSource as _;

    // Well within a put's wait and a link's lease.
    const ROOM_AFTER_US: u64 = 10_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), short_lanes()));
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
        assert_eq!(hub.route_faces(), 1, "the router holds the face");
        let at_c = hearing(&c, KEY);
        sim.turns_to_rest();
        let hub_addr: SocketAddr = hub_at
            .trim_start_matches("tcp/")
            .parse()
            .expect("the hub's endpoint names its address");
        let to_c = sim
            .dialled_from(host(4), hub_addr)
            .expect("CONTROL: C dialled the hub");
        sim.withhold_room(to_c);
        sim.room_again_at(to_c, sim.clock().now_us().saturating_add(ROOM_AFTER_US));
        for n in 0..LONG_PUTS {
            put_blocking(&hub, KEY, &long_payload(n));
        }
        assert_eq!(
            sim.rooms_on_the_clock(),
            0,
            "CONTROL: a put waited for C's room"
        );
        sim.turns_until("C to hear every long put", || {
            at_c.lock().len() == LONG_PUTS
        });
        assert!(
            (0..LONG_PUTS).all(|n| at_c.lock()[n] == long_payload(n)),
            "C hears each put whole, in order"
        );
    });
}

/// A put of the hub's own that D's link takes and C's has no room for within its wait is told so
/// where it may not be dropped, each link being owed it, and is answered as sent where it may:
/// `FanoutError::TookInPart`, as the session answers it with no router. D hears every one of them
/// either way, and C's link stands, its session keeping a link whose wait is spent. Turned red by
/// `Session::routed_answer` answering either as the other.
#[test]
fn the_nodes_own_put_a_face_never_takes_is_answered_as_it_rides() {
    use wz_capi_port::FanoutError;
    // Each put's wait, short of a link's lease in every put together.
    const WAIT_US: u64 = 20_000;
    for (congestion, told) in [
        (CongestionControl::Block, Err(FanoutError::TookInPart)),
        (CongestionControl::Drop, Ok(0)),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let keeps = short_lanes().with(|config| CoopConfig {
                tx_queue: wz_session_core::session_init_params::TxQueueConf {
                    expiry_keeps_session: true,
                    wait_before_close_us: WAIT_US,
                    ..config.tx_queue
                },
                ..config
            });
            let (hub, hub_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), keeps));
            let c = client(&sim, 4, 0xc3, &hub_at);
            let d = client(&sim, 5, 0xd4, &hub_at);
            sim.turns_until("the hub to hold C and D", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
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
            let answers: Vec<_> = (0..LONG_PUTS)
                .map(|n| put_riding(&hub, KEY, &long_payload(n), congestion))
                .collect();
            assert_eq!(answers.last(), Some(&told), "{congestion:?}: {answers:?}");
            sim.turns_until("D to hear every put", || at_d.lock().len() == LONG_PUTS);
            assert!(heard(&at_c).is_empty(), "CONTROL: C's link had no room");
            assert_eq!(hub.faces_up(), 2, "{congestion:?}: C's link stands");
        });
    }
}

/// A heartbeat of the routing session's own goes to each face its router picks that has room, and is owed
/// any other: C's link, filled by values put between the look that gave it to the beat and the beat's
/// send (`Takes::beat_given`), is told it behind those values once it has room, D, which took it, no second
/// time, and B, which asked for nothing, is owed nothing. So of a beat that may be dropped and of one that
/// may not. Turned red by a beat left to the router's shared bytes (`OwnSends::apart`), whose drop at C
/// the job never hears of.
#[cfg(all(wz_beats_wait, wz_face_places))]
#[test]
fn the_nodes_own_heartbeat_is_owed_a_face_that_fills_before_its_send() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_capi_port::{FanoutError, Tick};
    const PERIOD_MS: u64 = 200;
    for congestion in [CongestionControl::Block, CongestionControl::Drop] {
        each_seed(|seed| {
            let case = format!("{congestion:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let engine = sim.open_ip_on(hub_host(), hub_config());
            let weak = crate::EngineHold::downgrade(&engine);
            let (hub, hub_at) = handed_hub(&sim, engine);
            let _b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            let d = client(&sim, 5, 0xd4, &hub_at);
            sim.turns_until("the hub to hold B, C and D", || hub.faces_up() == 3);
            assert_eq!(hub.route_faces(), 3, "the router holds each face");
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
            let values = Arc::new(AtomicUsize::new(0));
            let fills = values.clone();
            let told = Arc::new(Mutex::new(Vec::new()));
            let (slot, session) = (told.clone(), weak);
            hub.start_ticker(
                PERIOD_MS,
                Tick::shared(move || {
                    let hub = session.upgrade().expect("the session of its job");
                    let mut beat = PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(congestion);
                    beat.restates = true;
                    let sent = hub.publish_on_wire_all(KEY, &WireKey::literal(), b"beat", &beat);
                    slot.lock().push(sent.map(|_| ()));
                    slot.lock().len() < 2
                }),
            )
            .expect("the engine runs periodic jobs");
            hub.takes.beat_given.set(Box::new(move || {
                let hub = weak.upgrade().expect("the session that beats");
                while (0..3).all(|at| hub.has_room(at)) {
                    let put = put_riding(&hub, KEY, b"value", CongestionControl::Block);
                    assert_eq!(
                        put.map(|_| ()),
                        Ok(()),
                        "CONTROL: each face takes the value"
                    );
                    fills.fetch_add(1, Ordering::Relaxed);
                }
            }));
            sim.advance_ms(PERIOD_MS + 1);
            let values = || values.load(Ordering::Relaxed);
            sim.turns_until("D to hear the beat", || at_d.lock().len() == values() + 1);
            assert!(values() > 0, "CONTROL: C's link had room at the look");
            assert!(heard(&at_c).is_empty(), "CONTROL: C's link had no room");
            assert_eq!(*told.lock(), [Err(FanoutError::NoRoom)], "{case}");
            sim.give_room(to_c);
            sim.turns_until("C to hear the beat", || at_c.lock().len() == values() + 1);
            sim.turns_to_rest();
            assert_eq!(*told.lock(), [Err(FanoutError::NoRoom), Ok(())], "{case}");
            let mut each = vec![b"value".to_vec(); values()];
            each.push(b"beat".to_vec());
            for at in [&at_c, &at_d] {
                assert_eq!(heard(at), each, "{case}");
            }
        });
    }
}

/// A put of the hub's own that asks what became of its sends names each face its router picked, by
/// the node there and what the face's link made of it, whether the put may be dropped or not: C and
/// D, which declared the key, once each, taken while both have room and C's dropped once its link
/// has had none for the put's wait. B, which declared nothing, is sent nothing and named nowhere.
/// The answer beside the report is the one a put with no report has, and a queue that tells no
/// caller of a drop names C's dropped as one that does. Turned red by a report the
/// routed legs do not fill (`Session::owed_legs`), by a put that may be dropped left to the
/// router's shared bytes (`OwnSends::apart`: none is named), by a leg given up that is left as
/// one its link's end cut off (`ReportedLegs::left_waiting`), or by a drop no caller is told of
/// noted as taken (`SessionLinkActions::note_untold_drop`).
#[cfg(all(feature = "link-report", feature = "query"))]
#[test]
fn the_nodes_own_puts_report_names_each_face_its_router_picked() {
    use wz_capi_port::FanoutError;
    use wz_session_core::link_report::LinkOutcome;
    use wz_session_core::session_init_params::HeldDrop;
    // Each put's wait, short of a link's lease in every put together.
    const WAIT_US: u64 = 20_000;
    for (congestion, held_drop, told) in [
        (
            CongestionControl::Block,
            HeldDrop::DropAtOnce,
            Err(FanoutError::TookInPart),
        ),
        (CongestionControl::Drop, HeldDrop::DropAtOnce, Ok(0)),
        (CongestionControl::Drop, HeldDrop::WaitForRoom, Ok(0)),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let keeps = short_lanes().with(|config| CoopConfig {
                tx_queue: wz_session_core::session_init_params::TxQueueConf {
                    expiry_keeps_session: true,
                    wait_before_close_us: WAIT_US,
                    held_drop,
                    ..config.tx_queue
                },
                ..config
            });
            let (hub, hub_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), keeps));
            let _b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            let d = client(&sim, 5, 0xd4, &hub_at);
            sim.turns_until("the hub to hold B, C and D", || hub.faces_up() == 3);
            assert_eq!(hub.route_faces(), 3, "the router holds the three faces");
            let _at_c = hearing(&c, KEY);
            let at_d = hearing(&d, KEY);
            sim.turns_to_rest();
            let put = |payload: &[u8]| {
                let report = super::Reported::with_room(4);
                let sent = hub.publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    payload,
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(congestion)
                        .with_link_report(&report),
                );
                let mut named: Vec<_> = (report.entries().iter())
                    .map(|entry| (entry.1, entry.2))
                    .collect();
                named.sort_by_key(|entry| entry.0 != config_zid(0xc3));
                (sent, named)
            };
            let named = |of_c| {
                vec![
                    (config_zid(0xc3), of_c),
                    (config_zid(0xd4), LinkOutcome::Sent),
                ]
            };
            let case = format!("{congestion:?}, {held_drop:?}, seed {seed:#x}");
            assert_eq!(put(b"own"), (Ok(0), named(LinkOutcome::Sent)), "{case}");
            let hub_addr: SocketAddr = hub_at
                .trim_start_matches("tcp/")
                .parse()
                .expect("the hub's endpoint names its address");
            let to_c = sim
                .dialled_from(host(4), hub_addr)
                .expect("CONTROL: C dialled the hub");
            sim.withhold_room(to_c);
            let puts: Vec<_> = (0..LONG_PUTS).map(|n| put(&long_payload(n))).collect();
            assert_eq!(
                puts.last(),
                Some(&(told, named(LinkOutcome::Dropped))),
                "{case}: {puts:?}"
            );
            sim.turns_until("D to hear every put", || at_d.lock().len() == LONG_PUTS + 1);
        });
    }
}

/// The key C puts on for B to hear, over the face the hub's router holds to B.
#[cfg(all(wz_face_joins, feature = "connectivity"))]
const KEY_BACK: &str = "demo/back";

/// A hub and B, each holding up to two links to a peer, and C: B dialled the hub twice, the
/// second link joined the face of the first at both ends, and the hub's router holds B's face,
/// the joined link beside it, and C's face. Answers the hub, B, C, the hub's port and where B's
/// first link to it is dialled from.
#[cfg(all(wz_face_joins, feature = "connectivity"))]
fn joined_at_the_hub(
    sim: &Sim,
) -> (
    HandedSession,
    HandedSession,
    HandedSession,
    SocketAddr,
    SocketAddr,
) {
    let holding = || Some(crate::SessionMaxLinks::new(2).expect("more than one link"));
    let (hub, hub_at) = handed_hub(
        sim,
        sim.open_ip_on(
            hub_host(),
            hub_config().asking(|asks| crate::OpenAsks {
                max_links: holding(),
                ..asks
            }),
        ),
    );
    let b = sim.open_handed(
        host(3),
        client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xb2),
                max_links: holding(),
                ..asks
            })
            .dial(vec![hub_at.clone()]),
    );
    let c = client(sim, 4, 0xc3, &hub_at);
    sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
    assert_eq!(hub.route_faces(), 2, "the router holds both faces");
    let port: SocketAddr = hub_at
        .trim_start_matches("tcp/")
        .parse()
        .expect("a stream endpoint");
    let first = sim.dialled_from(host(3), port).expect("B dialled the hub");
    b.attach_face(&hub_at)
        .expect("B's second dial reaches the port");
    sim.turns_until("B's second link to join at both ends", || {
        hub.joined_links() == 1 && b.joined_links() == 1
    });
    assert_eq!(hub.faces_up(), 2, "the joined link is no face of its own");
    (hub, b, c, port, first)
}

/// `from` puts `payload` on `key` until `at` holds it: the world turns between the puts, so the
/// hub's router holds what each end declared by the time one is heard.
#[cfg(any(
    all(wz_face_joins, feature = "connectivity"),
    all(feature = "transport-stats", feature = "model", debug_assertions)
))]
fn put_until_heard(sim: &Sim, from: &IpEngine, key: &str, at: &Heard, payload: &[u8]) {
    sim.turns_until("the put to be heard", || {
        put(from, key, payload);
        heard(at).iter().any(|got| got == payload)
    });
}

/// A peer's second link to a routing hub joins the face of its first at the hub, and what it
/// carries is routed as that face's: B's first link lost, the hub's face to B goes on over the
/// joined link, and B's put reaches C and C's put reaches B, routed both ways. That B's put
/// reaches C while both links stand is the CONTROL. Turned red by a joined link the router does
/// not read (`Session::hold_joined_in_router` handing the router nothing: C hears nothing
/// once the first link is lost).
#[cfg(all(wz_face_joins, feature = "connectivity"))]
#[test]
fn a_joined_link_is_routed_as_the_face_it_joined() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, b, c, _, first) = joined_at_the_hub(&sim);
        let at_c = hearing(&c, KEY);
        let at_b = hearing(&b, KEY_BACK);
        sim.turns_to_rest();
        put_until_heard(&sim, &b, KEY, &at_c, b"over-two-links");
        sim.end_stream_at(first);
        sim.turns_until("the hub and B to lose B's first link", || {
            hub.carried_faces() == 1 && b.carried_faces() == 1
        });
        assert_eq!(
            (hub.faces_up(), hub.joined_links()),
            (2, 1),
            "the hub's face to B goes on over the joined link"
        );
        put_until_heard(&sim, &b, KEY, &at_c, b"over-the-joined-link");
        put_until_heard(&sim, &c, KEY_BACK, &at_b, b"back-over-the-joined-link");
    });
}

/// The joined link lost, the hub's router lets go of it and routes on over the face's own link:
/// the router holds the two faces, and B's put reaches C and C's put reaches B. Turned red by a
/// loss that takes the face the link joined out of the router (the face's id let go of in
/// `Session::hold_joined_in_router`: C hears nothing).
#[cfg(all(wz_face_joins, feature = "connectivity"))]
#[test]
fn a_joined_link_lost_leaves_the_router_routing_over_the_face() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, b, c, port, _) = joined_at_the_hub(&sim);
        let at_c = hearing(&c, KEY);
        let at_b = hearing(&b, KEY_BACK);
        sim.turns_to_rest();
        let second = sim
            .dialled_from(host(3), port)
            .expect("B dialled the hub again");
        sim.end_stream_at(second);
        sim.turns_until("the hub and B to lose the joined link", || {
            hub.joined_links() == 0 && b.joined_links() == 0
        });
        sim.turns_to_rest();
        assert_eq!(
            (hub.faces_up(), hub.carried_faces()),
            (2, 0),
            "the hub's face to B stands on its own link"
        );
        assert_eq!(hub.route_faces(), 2, "the router holds the two faces");
        put_until_heard(&sim, &b, KEY, &at_c, b"over-the-first-link");
        put_until_heard(&sim, &c, KEY_BACK, &at_b, b"back-over-the-first-link");
    });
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

/// A leg of the router that finds a face's send place held by another thread waits for that
/// thread to let go of it and then goes on the link, as every other send of the session does: a
/// place is held for a write that waits for nothing, so a face whose place is held for a moment
/// has room. That the leg is unanswered while the place is held is the control. Turned red by a
/// leg that answers a held place as a link with no room (`CoopFace::try_send_network_message_qos`
/// and `CoopFace::try_send_encoded_push_qos` trying the place), which holds the message in the
/// router and sends it only on a later turn of the session.
#[test]
fn a_leg_that_finds_a_faces_place_held_waits_for_it_and_is_sent() {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    const BOUND: Duration = Duration::from_secs(5);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, hub_at) = hub(&sim);
        let _b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        let at_c = hearing(&c, KEY);
        sim.turns_to_rest();
        let c_zid = wz_capi_port::SessionApi::zid(&*c);
        let c_zid = &c_zid[..];
        let hub: &IpEngine = &hub;
        for (encoded, value) in [(false, b"held-0"), (true, b"held-1")] {
            std::thread::scope(|threads| {
                let (held, place_held) = channel();
                let (release, released) = channel::<()>();
                let holder = threads.spawn(move || {
                    hub.with_place_of_peer(c_zid, move || {
                        let _ = held.send(());
                        let _ = released.recv();
                    })
                });
                place_held
                    .recv_timeout(BOUND)
                    .expect("CONTROL: the hub's face to C is found and its place held");
                let (sent, answer) = channel();
                let sender = threads.spawn(move || {
                    let _ = sent.send(hub.router_try_send_to_peer(c_zid, KEY, value, encoded));
                });
                let early = answer.recv_timeout(Duration::from_millis(100));
                let _ = release.send(());
                assert!(holder.join().expect("the holder ends"), "a face to C");
                assert!(
                    early.is_err(),
                    "CONTROL: the leg waits for the held place, and answered {early:?}"
                );
                assert_eq!(
                    answer.recv_timeout(BOUND),
                    Ok(Some(true)),
                    "the leg goes on the link once the place is let go of"
                );
                sender.join().expect("the sender ends");
            });
        }
        sim.turns_until("C to hear both legs", || at_c.lock().len() == 2);
        assert_eq!(*at_c.lock(), [b"held-0".to_vec(), b"held-1".to_vec()]);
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
            heard.lock().len() == usize::try_from(SENT).expect("a count")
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
        let heard = self.at_d.lock().len();
        for _ in 0..HELD_PUTS {
            put_blocking(&self.b, KEY, &payload(self.sent));
            self.sent += 1;
        }
        for _ in 0..HELD_TURNS {
            sim.turn();
            sim.advance_ms(HELD_STEP_MS);
        }
        assert_eq!(
            self.at_d.lock().len(),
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
/// (`Session::gate_face`, or `Session::walk` as B's time comes: D hears the puts sent while
/// B is held back), or one that never reads it again (`Session::carry_router`: C and D never
/// hear the rest).
#[test]
fn a_face_the_router_stops_reading_is_read_again_once_its_puts_are_sent() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut gated = Gated::new(&sim);
        gated.put_held(&sim);
        sim.give_room(gated.to_c);
        sim.turns_until("C and D to hear every put", || {
            gated.at_c.lock().len() == gated.sent && gated.at_d.lock().len() == gated.sent
        });
        let puts = gated.puts();
        assert_eq!(*gated.at_c.lock(), puts, "C hears each put once, in order");
        assert_eq!(*gated.at_d.lock(), puts, "D hears each put once, in order");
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
/// out), by a session whose due misses the router's next tick (`Timing::due_inputs`), or a router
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
            gated.at_d.lock().len() == gated.sent
        });
        assert_eq!(
            *gated.at_d.lock(),
            gated.puts(),
            "D hears each put once, in order"
        );
        assert!(
            gated.at_c.lock().len() < gated.sent,
            "C, closed with no room, heard less than every put"
        );
        assert_eq!(
            gated.hub.router_gated_faces(),
            Some(0),
            "the router reads B again"
        );
    });
}

/// A put of the hub's own that may be dropped and that its one link has no room for is reported
/// dropped, and answered beside that report as `peer-drop-told` says: as sent, or as dropped. The
/// CONTROL is that puts before it were reported sent. Turned red by a routed put answered by the
/// other value (`Session::route_own_put`).
#[cfg(all(wz_peer_puts_go_on, feature = "link-report", feature = "query"))]
#[test]
fn the_nodes_own_put_no_face_had_room_for_is_answered_as_its_policy_says() {
    use wz_capi_port::FanoutError;
    use wz_session_core::link_report::LinkOutcome;
    // Each put's wait, short of a link's lease.
    const WAIT_US: u64 = 10_000;
    // More puts than the link holds.
    const MOST: usize = 64;
    for (told, answer) in [(false, Ok(0)), (true, Err(FanoutError::HeldConduit))] {
        each_seed(|seed| {
            let case = format!("told {told}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let waits = hub_config().with(|config| CoopConfig {
                tx_queue: wz_session_core::session_init_params::TxQueueConf {
                    held_drop: wz_session_core::session_init_params::HeldDrop::WaitThenTell,
                    wait_before_drop_us: WAIT_US,
                    ..config.tx_queue
                },
                ..config
            });
            let mut policy = crate::engine::resolve_policy(&waits);
            policy
                .select_peer_drop_told(told.into())
                .expect("the test build's domain holds both values");
            let engine = sim
                .open_ip_keyed(hub_host(), waits, policy, crate::OpenKeyIds::none())
                .expect("the hub opens");
            let (hub, hub_at) = handed_hub(&sim, engine);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let _at_c = hearing(&c, KEY);
            sim.turns_to_rest();
            let hub_addr: SocketAddr = hub_at
                .trim_start_matches("tcp/")
                .parse()
                .expect("the hub's endpoint names its address");
            let to_c = sim
                .dialled_from(host(4), hub_addr)
                .expect("CONTROL: C dialled the hub");
            let put = || {
                let report = super::Reported::with_room(4);
                let sent = hub.publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    &[0x5a; 1_000],
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Drop)
                        .with_link_report(&report),
                );
                let outcomes: Vec<_> = report.entries().iter().map(|entry| entry.2).collect();
                (sent, outcomes)
            };
            assert_eq!(put(), (Ok(0), vec![LinkOutcome::Sent]), "CONTROL: {case}");
            sim.withhold_room(to_c);
            let lost = (0..MOST)
                .map(|_| put())
                .find(|(_, outcomes)| *outcomes != [LinkOutcome::Sent])
                .expect("the full link drops one");
            assert_eq!(lost, (answer, vec![LinkOutcome::Dropped]), "{case}");
        });
    }
}

/// A face whose peer takes a little at a time is kept however old what the router holds for it
/// grows: C takes the writes that bring it a put or more each four seconds, under the five its hub
/// waits for a peer that takes nothing, while what waits for it waits three times as long; then C
/// reads, and hears every put in order. The CONTROL is that C hears more after each write, and not all. Turned red by a router
/// that closes a destination by the age of what it holds (`FaceRouter::sweep_egress`), by an engine
/// that tells it nothing of what its peers took (`FaceIo::peer_rested`), or by one that begins a put
/// longer than a write again at each room, whose first fragment C then hears for ever
/// (`Offer::chain_sender`).
#[cfg(wz_peer_progress)]
#[test]
fn a_face_that_takes_a_little_at_a_time_is_not_closed_for_the_age_of_what_waits() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut gated = Gated::new(&sim);
        gated.put_held(&sim);
        for write in 0..3 {
            let heard = gated.at_c.lock().len();
            for _ in 0..HELD_TURNS {
                // A write may carry the link's keep-alive alone, or the rest of a batch.
                if gated.at_c.lock().len() == heard {
                    super::sim::room_for_one_write(gated.to_c);
                }
                sim.turn();
                sim.advance_ms(HELD_STEP_MS);
            }
            assert_eq!(
                gated.hub.router_destinations_closed(),
                Some(0),
                "write {write}, seed {seed:#x}"
            );
            let hears = gated.at_c.lock().len();
            assert!(
                heard < hears && hears < gated.sent,
                "CONTROL: C heard {heard} then {hears} of {}",
                gated.sent
            );
        }
        sim.give_room(gated.to_c);
        sim.turns_until("C to hear every put", || {
            gated.at_c.lock().len() == gated.sent
        });
        assert_eq!(
            *gated.at_c.lock(),
            gated.puts(),
            "C hears each put once, in order"
        );
    });
}

/// Queries a face's peer asks the routing session's own queryables, which the router hosts.
#[cfg(all(feature = "queryable", feature = "query"))]
mod routed_queries {
    use super::*;

    use wz_capi_port::{QueryRow, QueryableSink, ReplyCallback};
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::query_sink::AnswerParts;
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

    use crate::EngineHold;

    /// The key every query of these tests asks, and each queryable answers for.
    const ASKED: &str = "demo/asked/**";

    /// A queryable of `session` on [`ASKED`] taking what `origin` admits, answering each query
    /// with its `name` under `demo/asked/{name}`: the row it is declared in.
    pub(super) fn answering_as(
        session: &HandedSession,
        name: &'static str,
        origin: Locality,
    ) -> EntityRow {
        let key = format!("demo/asked/{name}");
        session
            .declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    origin,
                    false,
                    false,
                    crate::tests::answering(session.holder(), move |_query, out| {
                        out.send(AnswerParts::keyed(&key, name.as_bytes()))
                            .expect("a reply under the query's key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build")
            .id
    }

    /// The matching status and the matching listener of a routing session count a client's
    /// queryable as the session's `querier-matching-includes` says, though its router answers
    /// them: on, one that covers a part of the key asked about does not match it, off, it does. A
    /// querier's own filter opens on it under either value, as the querier's get is sent to it, and
    /// on the queryable's own key both match (the CONTROLs). Turned red by a router that counts
    /// one way whatever the policy (`QueryableRule::of`), or that is asked one question for a
    /// status and for a filter (`Session::filter_keys`, `Peers::matching_declares`).
    #[cfg(feature = "key-matching-listener")]
    #[test]
    fn a_routing_sessions_matching_counts_a_queryable_as_its_policy_says() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use wz_capi_port::MatchingSink;
        use wz_session_core::policy::QuerierMatchingIncludes;
        const WIDE: &str = "demo/**";
        let plane = FilterPlane::Queryables {
            complete_required: false,
        };
        for includes in [false, true] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let config = hub_config().with(|config| CoopConfig {
                    node_at_south: Some(node_ask()),
                    ..config
                });
                let mut policy = crate::engine::resolve_policy(&config);
                policy
                    .select_querier_matching_includes(QuerierMatchingIncludes::from(includes))
                    .expect("the build holds both values");
                let (hub, hub_at) = handed_hub(
                    &sim,
                    sim.open_ip_keyed(hub_host(), config, policy, crate::OpenKeyIds::none())
                        .expect("the hub opens"),
                );
                let c = client(&sim, 4, 0xc3, &hub_at);
                sim.turns_until("the hub to become a node", || {
                    hub.router_gated_faces().is_some()
                });
                // How often the listener was told that nothing matches, and that something does.
                let told = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
                let into = told.clone();
                hub.declare_matching_listener_in(
                    plane,
                    WIDE,
                    MatchingSink::shared(move |matching: bool| {
                        into[usize::from(matching)].fetch_add(1, Ordering::SeqCst);
                    }),
                    Locality::Remote,
                )
                .expect("the session declares the listener");
                let querier = hub
                    .declare_write_filter(
                        plane,
                        WIDE,
                        &WireKey::literal(),
                        Some(InterestAsk {
                            mapping_id: 0,
                            suffix: Some(WIDE),
                            aggregate: false,
                        }),
                        Locality::Remote,
                        None,
                    )
                    .expect("the querier's filter is declared")
                    .id;
                assert!(hub.write_filter_active(querier), "nothing answers yet");
                answering_as(&c, "c", Locality::Any);
                sim.turns_until("CONTROL: the querier's filter to open", || {
                    !hub.write_filter_active(querier)
                });
                sim.turns_to_rest();
                let status = |key: &str| hub.matching_status(plane, key, Locality::Remote);
                assert_eq!(status(ASKED), Some(true), "CONTROL: on its own key");
                assert_eq!(status(WIDE), Some(!includes), "includes {includes}");
                let told = [0, 1].map(|matching: usize| told[matching].load(Ordering::SeqCst));
                assert_eq!(told, [0, usize::from(!includes)], "includes {includes}");
            });
        }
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
                *self.0.lock() = true;
            }
        }
        let replies = Heard::default();
        let ended = Arc::new(Mutex::new(false));
        let end = End(ended.clone());
        let into = replies.clone();
        session
            .issue_get(
                &wz_capi_port::GetOrder::plain(
                    key,
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(opts.ask()),
                ),
                None,
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    let _held = &end;
                    if reply.kind == ReplyKind::Put {
                        into.lock().push(reply.payload.to_vec());
                    }
                }),
            )
            .expect("the engine asks a get");
        (replies, ended)
    }

    /// The payloads of the replies a get of `session` on `key` was handed once it ended, sorted.
    fn asked(sim: &Sim, session: &IpEngine, key: &str) -> Vec<Vec<u8>> {
        let (replies, ended) = asking(session, key);
        sim.turns_until("the get to end", || *ended.lock());
        let mut replies = replies.lock().clone();
        replies.sort();
        replies
    }

    /// A query a face's peer asks reaches the routing session's own queryables through the
    /// router, and their replies reach the peer: one the session declared before the router was
    /// made and one it declared after each answer once, and one that answers the session's own
    /// queries alone is not hosted and answers nothing. Once the later one is undeclared the
    /// router hosts it no more and the next query is answered by the earlier one alone. C's reply
    /// is the control that the router routed the query. Turned red by a router made without the
    /// queryables the session holds (`Session::host_session_entities`), a queryable's
    /// declaration the router is not told of (`HostAs::Queryable` in `Session::declare_row`),
    /// a hand-out of what the router handed that never runs (`Session::hand_routed_query`), a
    /// reply not written through the router's hold (`Session::answer_routed` in
    /// `Session::send_reply`), a queryable hosted whatever its origin, or an undeclaration the
    /// router keeps hosting (`Hosted::Queryable` in `Session::unhost_in_router`).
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
    /// (`Session::keep_row`: the Final leaves with the callback), a reply to a kept query refused
    /// (`Session::answer_routed`), or a release that does not let the router's hold go
    /// (`Session::end_routed`: the get never ends).
    #[test]
    fn a_routed_query_the_session_keeps_is_answered_and_ended_by_its_release() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            let kept = keeping(&hub);
            answering_as(&c, "c", Locality::Any);
            sim.turns_to_rest();
            let (replies, ended) = asking(&b, ASKED);
            sim.turns_until("C's reply and the hub's keep", || {
                !replies.lock().is_empty() && !kept.lock().is_empty()
            });
            sim.turns_to_rest();
            assert_eq!(
                *replies.lock(),
                [b"c".to_vec()],
                "CONTROL: C's reply is routed"
            );
            assert!(!*ended.lock(), "the kept query holds the get open");
            let row = kept.lock().pop().expect("the kept query");
            let answered = hub.reply_query(
                row,
                "demo/asked/kept",
                &(&AnswerParts::keyed("demo/asked/kept", b"kept")).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
            );
            assert_eq!(answered, Ok(()), "a kept query is answered");
            sim.turns_until("the kept query's reply", || replies.lock().len() == 2);
            sim.turns_to_rest();
            assert!(!*ended.lock(), "a reply lets go of no keep");
            hub.release_query(row);
            sim.turns_until("the get to end", || *ended.lock());
            assert_eq!(*replies.lock(), [b"c".to_vec(), b"kept".to_vec()]);
        });
    }

    /// A reply a program left bare, a Put's and a Del's alike, goes out stamped by its session's
    /// clock with the session's id where `reply-auto-timestamp` is on, and so whether the query came
    /// on the session's own link or from its router. The CONTROLs go out as they were made: a reply
    /// that states its time, one the engine names the metadata of, an Err, and every reply where
    /// the policy is off, where taking part in timestamps is opt-in, or where the clock does not
    /// stamp for the session's role. Turned red by a reply handed on unstamped
    /// (`Session::reply_query`), a stamp taken only on the way to a link, or a policy unread
    /// (`timestamp_visibility::stamps_replies`).
    #[test]
    fn a_bare_reply_is_stamped_by_its_sessions_clock_where_the_policy_says() {
        use wz_node_time::node_clock::{NodeClockLimits, TimestampingEnabled};
        use wz_session_core::policy::{EntityTimestampOptIn, ReplyAutoTimestamp};
        use wz_session_core::query_sink::{ErrParts, ReplyMeta};
        use wz_session_core::sample::TimestampHint;
        type Stamps = Arc<Mutex<Vec<(String, Option<Vec<u8>>)>>>;
        let all = TimestampingEnabled::all(true);
        let (on, off) = (ReplyAutoTimestamp::On, ReplyAutoTimestamp::Off);
        let (opts_in, takes_part) = (EntityTimestampOptIn::On, EntityTimestampOptIn::Off);
        for (auto, opt_in, enabled, stamps) in [
            (on, takes_part, all, true),
            (on, opts_in, all, false),
            (off, takes_part, all, false),
            (on, takes_part, TimestampingEnabled::default(), false),
        ] {
            for routed in [false, true] {
                each_seed(|seed| {
                    let config = hub_config().asking(|asks| crate::OpenAsks {
                        node_clock: Some(crate::NodeClockAsk {
                            enabled,
                            limits: NodeClockLimits::BUILD,
                            max_delta_ms: None,
                            drop_future_timestamp: false,
                        }),
                        ..asks
                    });
                    let mut policy = crate::engine::resolve_policy(&config);
                    if policy.select_reply_auto_timestamp(auto).is_err()
                        || policy.select_entity_timestamp_opt_in(opt_in).is_err()
                    {
                        return;
                    }
                    let sim = Sim::new(seed);
                    let opened = sim
                        .open_ip_keyed(hub_host(), config, policy, crate::OpenKeyIds::none())
                        .expect("the session opens");
                    let (hub, hub_at) = handed_hub(&sim, opened);
                    let b = client(&sim, 3, 0xb2, &hub_at);
                    sim.turns_until("the hub to hold B", || hub.faces_up() == 1);
                    if routed {
                        assert_eq!(hub.route_faces(), 1, "the router holds the face");
                    }
                    hub.declare_entity_on_wire(
                        ASKED,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::queryable(
                            Locality::Any,
                            false,
                            false,
                            crate::tests::answering(hub.holder(), move |_query, out| {
                                let stated = TimestampHint::new(7, &[0x77]).expect("a short id");
                                let bare = ReplyMeta::new();
                                let timed = bare.with_timestamp(Some(&stated));
                                for parts in [
                                    AnswerParts::keyed_meta("demo/asked/put", b"v", bare)
                                        .of_program(),
                                    AnswerParts::keyed_del_meta("demo/asked/del", bare)
                                        .of_program(),
                                    AnswerParts::keyed_meta("demo/asked/stated", b"v", timed)
                                        .of_program(),
                                    AnswerParts::keyed_meta("demo/asked/engine", b"v", bare),
                                ] {
                                    out.send(parts).expect("a reply under the query's key");
                                }
                                out.send_err(ErrParts::new(None, None, b"err"))
                                    .expect("an error");
                            }),
                        ),
                    )
                    .expect("the engine has queryables in this build");
                    sim.turns_to_rest();
                    let seen = Stamps::default();
                    let into = seen.clone();
                    let opts = QueryOptions::get()
                        .with_timeout_ms(60_000)
                        .with_consolidation(ConsolidationMode::None)
                        .with_expose_timestamp(true);
                    b.issue_get(
                        &wz_capi_port::GetOrder::plain(
                            ASKED,
                            &WireKey::literal(),
                            wz_capi_port::GetOf::Query(opts.ask()),
                        ),
                        None,
                        ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                            let name = match reply.kind {
                                ReplyKind::Err => "err",
                                _ => reply.keyexpr.rsplit('/').next().unwrap_or_default(),
                            };
                            let stamp = reply.timestamp.map(|stamp| stamp.zid.to_vec());
                            into.lock().push((name.to_owned(), stamp));
                        }),
                    )
                    .expect("the engine asks a get");
                    sim.turns_until("the five answers", || seen.lock().len() == 5);
                    let own = stamps.then(|| wz_capi_port::SessionApi::zid(&*hub).to_vec());
                    assert_eq!(
                        *seen.lock(),
                        [
                            ("put".to_owned(), own.clone()),
                            ("del".to_owned(), own),
                            ("stated".to_owned(), Some(vec![0x77])),
                            ("engine".to_owned(), None),
                            ("err".to_owned(), None),
                        ],
                        "{auto:?} {opt_in:?} routed {routed}"
                    );
                });
            }
        }
    }

    /// A session that goes with a query the router handed still kept by the program lets go of it
    /// and of its router: the query's Final is sent as the router goes, and the send takes the
    /// asking face's place, which waits under nothing of the session. Turned red by a router let
    /// go of under the mark of the session's lock (`Session::dropping` in the `Drop` of
    /// `Session`), which a debug build refuses.
    #[test]
    fn a_routing_session_goes_with_a_routed_query_the_program_keeps() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            sim.turns_until("the hub to hold B", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let session = EngineHold::downgrade(hub.holder());
            let kept = keeping(&hub);
            sim.turns_to_rest();
            let (_replies, _ended) = asking(&b, ASKED);
            sim.turns_until("the hub's keep", || !kept.lock().is_empty());
            drop(hub);
            assert!(
                session.upgrade().is_none(),
                "the kept query holds no session"
            );
        });
    }

    /// What the program runs after the answer to a query the router handed runs with the release
    /// that has the router send its Final, not while the program keeps it. The CONTROL is the get
    /// that asked, which ends. Turned red by a routed query's release that runs nothing
    /// (`Session::answer`), or by one read as a link's, which holds no row (`Session::answers`).
    #[cfg(feature = "replay-cache")]
    #[test]
    fn what_runs_after_a_routed_answer_runs_with_its_release() {
        use super::super::queryable::{after, RanAfter};

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            sim.turns_until("the hub to hold B", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let (kept, ran): (Arc<Mutex<Option<QueryRow>>>, RanAfter) = Default::default();
            let (slot, told) = (kept.clone(), ran.clone());
            let session = EngineHold::downgrade(hub.holder());
            hub.declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    QueryableSink::shared(move |_query, row, _queryable| {
                        let engine = session.upgrade().expect("the session answering its query");
                        assert!(after(&engine, row, &told), "the query is being answered");
                        *slot.lock() = engine.keep_query(row).expect("room to keep the query");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
            sim.turns_to_rest();
            let (_replies, ended) = asking(&b, ASKED);
            sim.turns_until("the hub's keep", || kept.lock().is_some());
            sim.turns_to_rest();
            assert!(ran.lock().unwrap().is_empty(), "kept");
            let row = kept.lock().take().expect("the kept query");
            hub.release_query(row);
            assert_eq!(ran.lock().unwrap().len(), 1, "the release ran it");
            sim.turns_until("the get to end", || *ended.lock());
            assert!(!after(hub.holder(), row, &ran), "answered already");
        });
    }

    /// Whoever asks through the router is told once that an answer is not whole, before it ends: where the
    /// program that keeps the query gives the answer up, however often, which takes no other reply from
    /// there, and where a reply was refused for its size, or as one whose own bytes cannot be written,
    /// after which the answer takes others: at its end, as whoever asks on the session's own link is.
    /// What waits for the end is told the same. The CONTROL is the answer that is whole, of which nobody
    /// is told anything. Turned red by an answer given up that takes a reply (`Session::send_reply`), an
    /// Err told in the place of the reply and again as the answer ends, or a wait that reads any of them
    /// as whole (`Session::answer`).
    #[cfg(feature = "replay-cache")]
    #[test]
    fn whoever_asks_the_router_is_told_once_of_an_answer_cut() {
        use wz_capi_port::{AfterAnswer, Awaited};
        use wz_session_core::limit_binding::Quota;
        use wz_session_core::policy::UnwritableReply;
        use wz_session_core::query_sink::{AnswerParts, ReplyError, ReplyFrom};
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Cut {
            No,
            GivenUp,
            BySize,
            Unwritable,
        }
        unsafe extern "C" fn nothing(_: *mut core::ffi::c_void) {}
        each_seed(|seed| {
            for how in [Cut::No, Cut::GivenUp, Cut::BySize, Cut::Unwritable] {
                let node = AfterAnswer::awaiting(nothing, core::ptr::null_mut(), Awaited::Over);
                let limits = crate::tests::entity_tables::lowered(|l| {
                    l.select_max_reply_payload_bytes(Quota::at_most(2))
                });
                let config = node_config().under(limits);
                let mut policy = crate::engine::resolve_policy(&config);
                policy
                    .select_unwritable_reply(UnwritableReply::Refuse)
                    .expect("policy-selection keeps every value in the test build's domain");
                let sim = Sim::new(seed);
                let opened = sim
                    .open_ip_keyed(hub_host(), config, policy, crate::OpenKeyIds::none())
                    .expect("the session opens");
                let (hub, hub_at) = handed_hub(&sim, opened);
                let b = client(&sim, 3, 0xb2, &hub_at);
                sim.turns_until("the hub to hold B", || hub.faces_up() == 1);
                assert_eq!(hub.route_faces(), 1, "the router holds the face");
                let kept = keeping(&hub);
                sim.turns_to_rest();
                let told: Arc<Mutex<Vec<ReplyKind>>> = Arc::default();
                let into = told.clone();
                b.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        ASKED,
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(unconsolidated().ask()),
                    ),
                    None,
                    ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                        into.lock().push(reply.kind);
                    }),
                )
                .expect("the engine asks a get");
                sim.turns_until("the hub's keep", || !kept.lock().is_empty());
                let row = kept.lock().pop().expect("the kept query");
                // SAFETY: the node outlives the session, which runs it as the answer ends below.
                let waits = unsafe { hub.after_answer(row, core::ptr::NonNull::from(&node)) };
                assert_eq!(waits, Ok(()));
                let made = |answer: AnswerParts<'_>| {
                    hub.reply_query(row, ASKED, &(&answer).into(), ReplyFrom::default())
                };
                let reply = |payload: &[u8]| made(AnswerParts::keyed(ASKED, payload));
                assert_eq!(reply(b"ab"), Ok(()), "{how:?}");
                match how {
                    Cut::No => assert_eq!(reply(b"cd"), Ok(())),
                    Cut::GivenUp => {
                        hub.give_up_answer(row);
                        hub.give_up_answer(row);
                        assert_eq!(reply(b"cd"), Err(ReplyError::NoRoom));
                    }
                    Cut::BySize => {
                        assert_eq!(reply(b"abc"), Err(ReplyError::PayloadTooLarge));
                        assert_eq!(reply(b"cd"), Ok(()));
                    }
                    // A schema past the length its field carries.
                    Cut::Unwritable => {
                        let schema = "s".repeat(300);
                        let answer = AnswerParts::keyed_encoded_parts(
                            ASKED,
                            b"ab",
                            (5 << 1) | 1,
                            Some(&schema),
                        );
                        assert_eq!(made(answer), Err(ReplyError::Unwritable));
                        assert_eq!(reply(b"cd"), Ok(()));
                    }
                }
                hub.release_query(row);
                sim.turns_to_rest();
                assert_eq!(node.was_cut(), how != Cut::No, "{how:?}: the wait");
                let (put, err) = (ReplyKind::Put, ReplyKind::Err);
                let expected: &[ReplyKind] = match how {
                    Cut::No => &[put, put],
                    Cut::GivenUp => &[put, err],
                    Cut::BySize | Cut::Unwritable => &[put, put, err],
                };
                assert_eq!(*told.lock(), expected, "{how:?}: the asker");
            }
        });
    }

    /// A query the router hands a session that answers as many as it may (`MAX_PENDING_FINALS`) is
    /// refused as one of the session's own link is: no callback runs for it, and whoever asked is told
    /// why before the end. A kept query let go of gives its row back. The CONTROL is the kept query,
    /// whose get waits. Turned red by a routed query that takes no row of the session's
    /// (`Session::hand_routed_query`), or by a refusal that is not told.
    #[test]
    fn a_routed_query_past_the_rows_is_refused_and_told() {
        use wz_session_core::limit_binding::Quota;
        type Told = Arc<Mutex<Vec<(ReplyKind, Vec<u8>)>>>;
        each_seed(|seed| {
            let limits = crate::tests::entity_tables::lowered(|l| {
                l.select_max_pending_finals(Quota::at_most(1))
            });
            let sim = Sim::new(seed);
            let (hub, hub_at) = handed_hub(
                &sim,
                sim.open_ip_on(hub_host(), node_config().under(limits)),
            );
            let b = client(&sim, 3, 0xb2, &hub_at);
            sim.turns_until("the hub to hold B", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let kept = keeping(&hub);
            sim.turns_to_rest();
            // What a get of B's is told: its one other holder, the callback, goes as the get ends.
            let ask = || {
                let told = Told::default();
                let into = told.clone();
                b.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        ASKED,
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(unconsolidated().ask()),
                    ),
                    None,
                    ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                        into.lock().push((reply.kind, reply.payload.to_vec()));
                    }),
                )
                .expect("the engine asks a get");
                told
            };
            let held = ask();
            sim.turns_until("the hub's keep", || kept.lock().len() == 1);
            let refused = ask();
            sim.turns_until("the refused get to end", || {
                Arc::strong_count(&refused) == 1
            });
            assert_eq!(
                *refused.lock(),
                [(ReplyKind::Err, b"query past the limits".to_vec())],
                "why nothing answers it"
            );
            assert_eq!(kept.lock().len(), 1, "its callback never ran");
            assert_eq!(Arc::strong_count(&held), 2, "CONTROL: the kept one waits");
            let row = kept.lock().pop().expect("the kept query");
            hub.release_query(row);
            sim.turns_until("the kept query's get to end", || {
                Arc::strong_count(&held) == 1
            });
            let next = ask();
            sim.turns_until("the next keep", || kept.lock().len() == 1);
            assert_eq!(Arc::strong_count(&next), 2, "the row was given back");
        });
    }

    /// A close that refuses while the program keeps a query past its callback counts one the router
    /// handed as one of the session's own link. The CONTROL is the same close once the query was let go
    /// of. Turned red by a routed query kept by nothing the close reads (`FinalHolds::keeps_a_query`).
    #[cfg(feature = "held-close")]
    #[test]
    fn a_close_refuses_for_a_routed_query_the_program_keeps() {
        use crate::{CloseRefusing, CloseWithin, HoldCloseRefused};
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            sim.turns_until("the hub to hold B", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let kept = keeping(&hub);
            sim.turns_to_rest();
            let (_replies, _ended) = asking(&b, ASKED);
            sim.turns_until("the hub's keep", || !kept.lock().is_empty());
            let close = || hub.hold_close(CloseRefusing::KeptQueries, CloseWithin::Ms(50));
            assert_eq!(close().err(), Some(HoldCloseRefused::Unsettled));
            let row = kept.lock().pop().expect("the kept query");
            hub.release_query(row);
            assert!(close().is_ok(), "CONTROL: nothing kept");
        });
    }

    /// The routing session's get is asked of the faces by the router, and ends with the router's
    /// end of it: B's and C's queryables each answer it once, and a get no queryable answers still
    /// ends, with nothing. Turned red by a get the router is not asked (`Session::route_get` in
    /// `Session::issue_order`: it ends at once with nothing), a reply the router routes back that
    /// the get is not handed (`Session::hand_routed_reply`), or a leg the router's end does not
    /// end (`Session::end_routed_leg`: the get never ends).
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

    /// The replies the router routes to the routing session's get are handed in the order the
    /// router handed them, its Final after the last, whichever read hands them out: B answers the
    /// get eight times, and while the world's read is inside the get's callback for the first, a
    /// second thread hands out what the router handed the session (`Session::hand_routed_now`).
    /// The CONTROL is the second thread having run inside that callback. Turned red by a hand-out
    /// two reads make at once (`RouterRole::handing` in `Session::hand_routed`): the second
    /// thread hands the later replies and the Final while the first reply's callback runs.
    #[test]
    fn a_routed_gets_replies_are_handed_in_order_whichever_read_hands_them() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};
        const REPLIES: u8 = 8;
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
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    crate::tests::answering(b.holder(), |_query, out| {
                        for n in 0..REPLIES {
                            out.send(AnswerParts::keyed("demo/asked/b", &[n]))
                                .expect("a reply under the query's key");
                        }
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
            sim.turns_to_rest();
            struct End(Arc<Mutex<Vec<u8>>>, Arc<Mutex<Option<usize>>>);
            impl Drop for End {
                fn drop(&mut self) {
                    *self.1.lock() = Some(self.0.lock().len());
                }
            }
            let heard = Arc::new(Mutex::new(Vec::new()));
            let ended = Arc::new(Mutex::new(None));
            let inside = Arc::new(AtomicBool::new(false));
            let beside = Arc::new(AtomicBool::new(false));
            let end = End(heard.clone(), ended.clone());
            let (into, entered, done) = (heard.clone(), inside.clone(), beside.clone());
            hub.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/asked/b",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(
                        QueryOptions::get()
                            .with_timeout_ms(60_000)
                            .with_consolidation(ConsolidationMode::None)
                            .ask(),
                    ),
                ),
                None,
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    let _held = &end;
                    if reply.kind != ReplyKind::Put {
                        return;
                    }
                    if !entered.swap(true, Ordering::AcqRel) {
                        let until = Instant::now() + Duration::from_secs(10);
                        while !done.load(Ordering::Acquire) && Instant::now() < until {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                    into.lock().extend(reply.payload.to_vec());
                }),
            )
            .expect("the engine asks a get");
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let until = Instant::now() + Duration::from_secs(10);
                    while !inside.load(Ordering::Acquire) && Instant::now() < until {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    hub.hand_routed_now();
                    beside.store(true, Ordering::Release);
                });
                sim.turns_until("the get to end", || ended.lock().is_some());
            });
            assert!(
                inside.load(Ordering::Acquire) && beside.load(Ordering::Acquire),
                "CONTROL: the second thread handed out inside the first reply's callback"
            );
            assert_eq!(
                *heard.lock(),
                (0..REPLIES).collect::<Vec<u8>>(),
                "each reply is handed in the order B sent it"
            );
            assert_eq!(
                *ended.lock(),
                Some(usize::from(REPLIES)),
                "the get ends after its last reply"
            );
        });
    }

    /// A node the router asked the routing session's query of tells the query's timeout once its
    /// own deadline for it passed, which comes no earlier than the get's; the router routes that
    /// telling to the session as any reply, and the get its deadline ended takes it as none: one
    /// get, one timeout. A stand-in that dials the hub declares a queryable that holds every
    /// query, and tells the timeout of the query the router asked it at the get's deadline to the
    /// microsecond, the get asked between two milliseconds, with no Final after it, as a node
    /// whose Final is still to come. The router's tick runs a microsecond before the deadline, so
    /// the router reaps nothing at it. The CONTROL is the get a microsecond before its deadline:
    /// open and handed nothing. Turned red by a deadline that ends past the instant its timeout
    /// does (`leg_deadline_us` rounding up to the millisecond): the get takes the node's timeout
    /// as a reply, then tells its own.
    #[cfg(feature = "key-matching-listener")]
    #[test]
    fn a_routed_get_tells_one_timeout_where_a_node_tells_its_own_at_the_deadline() {
        use crate::tests::Command;
        use wz_runtime_coop::ClockSource as _;
        const TIMEOUT_MS: u32 = 300;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let hub_addr: SocketAddr = hub_at
                .trim_start_matches("tcp/")
                .parse()
                .expect("the hub's endpoint names its address");
            let node = sim.tcp_stand_in_dialling(host(3), hub_addr, 0xb2, WhatAmI::Peer);
            sim.turns_until("the hub to hold the node", || hub.faces_up() == 1);
            node.send(Command::DeclareQueryable(1, "demo/held/**", true));
            node.send(Command::Silence);
            sim.turns_to_rest();
            sim.advance_us(1_500 - sim.clock().now_us() % 1_000);
            let asked = sim.clock().now_us();
            assert_eq!(
                asked % 1_000,
                500,
                "CONTROL: asked between two milliseconds"
            );
            struct End(Arc<Mutex<bool>>);
            impl Drop for End {
                fn drop(&mut self) {
                    *self.0.lock() = true;
                }
            }
            let replies = Arc::new(Mutex::new(Vec::<(ReplyKind, Vec<u8>)>::new()));
            let ended = Arc::new(Mutex::new(false));
            let end = End(ended.clone());
            let into = replies.clone();
            hub.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/held/a",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(
                        QueryOptions::get().with_timeout_ms(TIMEOUT_MS).ask(),
                    ),
                ),
                None,
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    let _held = &end;
                    into.lock().push((reply.kind, reply.payload.to_vec()));
                }),
            )
            .expect("the engine asks a get");
            sim.turns_until("the node to hold the query", || {
                node.seen(|s| !s.request_ids.is_empty())
            });
            let rid = node
                .seen(|s| s.request_ids.last().copied())
                .expect("the node holds the query");
            let deadline = asked + u64::from(TIMEOUT_MS) * 1_000;
            sim.advance_us(deadline - 1 - sim.clock().now_us());
            sim.turns_to_rest();
            assert!(
                !*ended.lock() && replies.lock().is_empty(),
                "CONTROL: open and handed nothing a microsecond before its deadline"
            );
            sim.advance_us(1);
            node.send(Command::TellTimeout(rid));
            sim.turns_to_rest();
            sim.advance_ms(10);
            sim.turns_to_rest();
            assert!(*ended.lock(), "the get outlived its deadline");
            let replies = replies.lock().clone();
            assert_eq!(
                replies,
                [(ReplyKind::Err, b"Timeout".to_vec())],
                "one timeout"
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
                *self.0.lock() = true;
            }
        }
        let end = End(ended.clone());
        session
            .issue_get(
                &wz_capi_port::GetOrder::plain(
                    ASKED,
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(opts.ask()),
                ),
                None,
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    let _held = &end;
                    into.lock().push(
                        reply
                            .ts_stack
                            .map(|stack| stack.stack.iter().map(|record| record.flags).collect()),
                    );
                }),
            )
            .expect("the engine asks a get");
        sim.turns_until("the get to end", || *ended.lock());
        let handed = stacks.lock();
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
    /// routed (`routed: false` in `Session::hand_routed_reply`: a second routing), or by a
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
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    crate::tests::answering(b.holder(), |query, out| {
                        let mut stack = query
                            .ts_stack
                            .cloned()
                            .expect("the get leaves with its stack");
                        assert!(stack.record(point::SEND, vec![0xb2], false));
                        out.with_ts_stack(&stack);
                        out.send(AnswerParts::keyed("demo/asked/b", b"b"))
                            .expect("a reply under the query's key");
                    }),
                ),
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
    /// a router leg held whatever the get's destination (`remote` in `Session::issue_order`).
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
            sim.turns_until("the get to end", || *ended.lock());
            assert!(
                replies.lock().is_empty(),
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
    /// (`OwnSends::to` left out in `Session::route_get`: B answers too), or one
    /// that holds no leg on the router (`Session::issue_order`: nobody answers).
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
                sim.turns_until("the addressed get to end", || *ended.lock());
                let mut replies = replies.lock().clone();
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

    /// The wait of a message of [`Answerers`]' hub for its link's room, in microseconds: well inside
    /// a link's lease.
    const WAIT_US: u64 = 50_000;

    /// More puts than a link holds before one waits.
    const FILLS: usize = 4_096;

    /// A routing session and the nodes that answer its gets, each by its own name: C, whose link a
    /// test fills, and D where the test names it.
    struct Answerers {
        // Let go of in this order, the world last, as a test's own locals are.
        nodes: Vec<HandedSession>,
        hub: HandedSession,
        to_c: SocketAddr,
        sim: Sim,
    }

    impl Answerers {
        fn new(seed: u64, with_d: bool) -> Self {
            let sim = Sim::new(seed);
            let waits = hub_config().with(|config| CoopConfig {
                tx_queue: wz_session_core::session_init_params::TxQueueConf {
                    wait_before_close_us: WAIT_US,
                    wait_before_drop_us: WAIT_US,
                    no_progress_us: None,
                    expiry_keeps_session: true,
                    ..config.tx_queue
                },
                ..config
            });
            let (hub, hub_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), waits));
            let mut nodes = vec![client(&sim, 4, 0xc3, &hub_at)];
            answering_as(&nodes[0], "c", Locality::Any);
            // What the hub fills C's link with.
            let _ = hearing(&nodes[0], KEY);
            if with_d {
                nodes.push(client(&sim, 5, 0xd4, &hub_at));
                answering_as(&nodes[1], "d", Locality::Any);
            }
            sim.turns_until("the hub to hold its nodes", || {
                hub.faces_up() == nodes.len()
            });
            assert_eq!(hub.route_faces(), nodes.len(), "the router holds each face");
            sim.turns_to_rest();
            let hub_addr: SocketAddr = hub_at
                .trim_start_matches("tcp/")
                .parse()
                .expect("the hub's endpoint names its address");
            let to_c = sim
                .dialled_from(host(4), hub_addr)
                .expect("CONTROL: C dialled the hub");
            Self {
                sim,
                hub,
                nodes,
                to_c,
            }
        }

        /// Fill C's link until a put's wait is spent on it, which no later send waits again: how many
        /// puts it held.
        fn fill(&self) -> usize {
            self.sim.withhold_room(self.to_c);
            (0..FILLS)
                .find(|_| {
                    put_riding(&self.hub, KEY, &[b'f'; 512], CongestionControl::Block).is_err()
                })
                .expect("CONTROL: a put finds C's link full")
        }

        /// Fill C's link with no send's wait spent on it: C reads what [`Self::fill`] left, and is
        /// sent as much again.
        fn fill_unwaited(&self) {
            let held = self.fill();
            self.sim.give_room(self.to_c);
            self.sim.turns_to_rest();
            self.sim.withhold_room(self.to_c);
            let waited = std::rc::Rc::new(std::cell::Cell::new(false));
            let full = waited.clone();
            self.sim.beside_withheld_room(move || full.set(true));
            for put in 0..held {
                let sent = put_riding(&self.hub, KEY, &[b'f'; 512], CongestionControl::Block);
                assert!(sent.is_ok(), "CONTROL: put {put} of {held}: {sent:?}");
            }
            assert!(!waited.get(), "CONTROL: none of them waits");
        }

        /// Ask of the other nodes on [`ASKED`] with `opts`, the query longer than a put C's full
        /// link had no room for.
        fn ask(
            &self,
            opts: QueryOptions,
        ) -> (
            Result<usize, wz_capi_port::Refusal>,
            crate::tests::get::AskedLeg,
        ) {
            let opts = opts
                .with_allowed_destination(Locality::Remote)
                .with_payload(vec![b'q'; 600]);
            crate::tests::get::ask(&self.hub, ASKED, &opts, None)
        }

        /// Who answered the get of `leg`, by name, and each error it was told after them, once it
        /// ended.
        fn end(&self, leg: &crate::tests::get::AskedLeg) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
            self.sim
                .turns_until("the get to end", || leg.lock().unwrap().ended);
            let leg = leg.lock().unwrap();
            let (replies, errors) = crate::tests::get::errors_after(&leg.replies);
            assert_eq!(
                replies + errors.len(),
                leg.replies.len(),
                "errors come last"
            );
            let mut names: Vec<_> = (leg.replies[..replies].iter())
                .map(|(_, _, name)| name.clone())
                .collect();
            names.sort();
            (names, errors.into_iter().map(<[u8]>::to_vec).collect())
        }
    }

    /// The routing session's get whose request finds C's link full waits for its room and is then
    /// answered by C as by D, with nothing left out. The CONTROL is that the get waited. Turned red
    /// by a request the router sends itself, whose only try finds no room (`OwnSends::make` in
    /// `Session::route_get`: C is not asked), or by one offered the link once
    /// (`Session::owed_legs` without `Session::until_room`).
    #[test]
    fn the_routing_sessions_get_waits_for_a_face_with_no_room() {
        each_seed(|seed| {
            let world = Answerers::new(seed, true);
            world.fill_unwaited();
            let waited = std::rc::Rc::new(std::cell::Cell::new(false));
            let (gives, to_c) = (waited.clone(), world.to_c);
            world.sim.beside_withheld_room(move || {
                gives.set(true);
                crate::tests::sim::room_again(to_c);
            });
            let (issued, leg) = world.ask(unconsolidated());
            assert!(waited.get(), "CONTROL: the get waits for C's room");
            assert_eq!(issued, Ok(1));
            let both = vec![b"c".to_vec(), b"d".to_vec()];
            assert_eq!(world.end(&leg), (both, Vec::new()), "seed {seed:#x}");
        });
    }

    /// The routing session's get that C's link never takes is answered by D and told once, after
    /// that answer, that a node was not asked, as a session that asks its links itself tells it; the
    /// link stands, and once it has room the next get is answered by both with no error. Turned red
    /// by a router that waits for the answer of a request no link took
    /// (`Session::let_go_of_unsent`: the get stands to its deadline), by an issue that does not read
    /// the router's faces in its ledger (`RoutedGet::refused`: no error is told), or by a wait that
    /// closes the link.
    #[test]
    fn the_routing_sessions_get_a_face_never_takes_is_told_so_once_after_the_others() {
        each_seed(|seed| {
            let world = Answerers::new(seed, true);
            world.fill();
            let (issued, leg) = world.ask(unconsolidated());
            assert_eq!(issued, Ok(1), "seed {seed:#x}: D was asked");
            let full = vec![b"Link full".to_vec()];
            assert_eq!(
                world.end(&leg),
                (vec![b"d".to_vec()], full),
                "seed {seed:#x}"
            );
            assert_eq!(world.hub.faces_up(), world.nodes.len(), "C's link stands");

            world.sim.give_room(world.to_c);
            world.sim.turns_to_rest();
            let (issued, leg) = world.ask(unconsolidated());
            assert_eq!(issued, Ok(1));
            let both = vec![b"c".to_vec(), b"d".to_vec()];
            assert_eq!(world.end(&leg), (both, Vec::new()), "seed {seed:#x}");
        });
    }

    /// The routing session's get that no link takes is refused by its call, its callback let go of
    /// with nothing told, and holds the call no longer than its own deadline, short of a message's
    /// wait. The CONTROL is the same get once C has room. Turned red by a get answered as asked
    /// (`RoutedGet::stands`), by a router's leg that is not given back (the callback is kept), or by
    /// a wait that outlasts the get (`Session::hold_for_the_wait`).
    #[test]
    fn the_routing_sessions_get_no_face_takes_is_refused_by_its_own_deadline() {
        use wz_runtime_coop::ClockSource as _;

        const SHORT_MS: u32 = 20;
        let short_us = u64::from(SHORT_MS) * 1_000;
        each_seed(|seed| {
            let world = Answerers::new(seed, false);
            world.fill_unwaited();
            let from_us = world.sim.clock().now_us();
            let (issued, leg) = world.ask(unconsolidated().with_timeout_ms(SHORT_MS));
            let took_us = world.sim.clock().now_us() - from_us;
            assert_eq!(issued, Err(wz_capi_port::Refusal::Unavailable));
            assert!(
                (short_us..=short_us + 1_000).contains(&took_us),
                "seed {seed:#x}: held for {took_us} us"
            );
            {
                let leg = leg.lock().unwrap();
                assert!(leg.ended, "let go of by the call");
                assert!(leg.replies.is_empty(), "{:?}", leg.replies);
            }
            assert_eq!(world.hub.faces_up(), world.nodes.len(), "C's link stands");

            world.sim.give_room(world.to_c);
            world.sim.turns_to_rest();
            let (issued, leg) = world.ask(unconsolidated());
            assert_eq!(issued, Ok(1), "CONTROL");
            assert_eq!(world.end(&leg), (vec![b"c".to_vec()], Vec::new()));
        });
    }

    /// A get addressed to C alone, whose link is full, is refused and asks no other node; one
    /// addressed to D is answered as ever. Turned red by a request that falls to the other faces, or
    /// by an addressed get the session does not send itself (`FaceRouter::get_own`).
    #[cfg(feature = "get-to-peer")]
    #[test]
    fn the_routing_sessions_get_addressed_to_a_node_whose_link_is_full_asks_no_other() {
        each_seed(|seed| {
            let world = Answerers::new(seed, true);
            world.fill();
            let to = |node: u8| world.ask(unconsolidated().with_target_peer([node; 4]));
            let (issued, leg) = to(0xc3);
            assert_eq!(issued, Err(wz_capi_port::Refusal::Unavailable));
            world
                .sim
                .turns_until("the refused get to end", || leg.lock().unwrap().ended);
            assert!(leg.lock().unwrap().replies.is_empty(), "nobody answers");
            let (issued, leg) = to(0xd4);
            assert_eq!(issued, Ok(1));
            assert_eq!(world.end(&leg), (vec![b"d".to_vec()], Vec::new()));
        });
    }

    /// The messages the links of `session` lost.
    #[cfg(feature = "link-facts")]
    fn lost_on_links(session: &IpEngine) -> u64 {
        wz_capi_port::SessionApi::session_link_counts(session).messages_lost_this_life
    }

    /// What the routing session puts or asks is lost once on C's full link where D's took it, or where
    /// it may be dropped, and on none where its caller is refused it, whoever sends it to a face: the
    /// session what the router hands back, or the router itself. The CONTROL is each of them once C
    /// has room. Turned red by a link that counts what its wait refused before it is known whether
    /// another took it (`Session::judged_at_its_end`, `Session::count_full_legs`).
    #[cfg(feature = "link-facts")]
    #[test]
    fn what_the_routing_session_sends_is_lost_on_a_full_link_where_another_took_it() {
        // What C and D both hear, C alone what its link is filled with.
        const SHARED: &str = "demo/shared";
        type Sends = fn(&Answerers, CongestionControl) -> bool;
        let put: Sends =
            |world, congestion| put_riding(&world.hub, SHARED, &[b'p'; 512], congestion).is_ok();
        let get: Sends = |world, congestion| {
            let opts = unconsolidated().with_congestion_control(congestion);
            world.ask(opts).0.is_ok()
        };
        each_seed(|seed| {
            for (what, send) in [("put", put), ("get", get)] {
                for (congestion, with_d, loses) in [
                    (CongestionControl::Block, false, 0),
                    (CongestionControl::Block, true, 1),
                    (CongestionControl::Drop, false, 1),
                    (CongestionControl::Drop, true, 1),
                ] {
                    let case = format!("seed {seed:#x}, {what}, {congestion:?}, D there: {with_d}");
                    let world = Answerers::new(seed, with_d);
                    for node in &world.nodes {
                        let _ = hearing(node, SHARED);
                    }
                    world.sim.turns_to_rest();
                    world.fill_unwaited();
                    let sent = || {
                        let before = lost_on_links(&world.hub);
                        let took = send(&world, congestion);
                        (took, lost_on_links(&world.hub) - before)
                    };
                    let (took, lost) = sent();
                    assert_eq!(lost, loses, "{case}: answered {took}");
                    world.sim.give_room(world.to_c);
                    world.sim.turns_to_rest();
                    assert_eq!(sent(), (true, 0), "CONTROL: {case}: with room");
                }
            }
        });
    }

    /// The report of the routing session's get names each face its router asked by what the face's
    /// link made of it: D's took the request, and C's, full to the end of the wait, dropped it. The
    /// CONTROL is the same get while both have room. Turned red by a request the router sends itself,
    /// which no report is told of, or by a routing session that refuses the report.
    #[cfg(feature = "link-report")]
    #[test]
    fn the_routing_sessions_gets_report_names_each_face_its_router_asked() {
        use wz_session_core::link_report::LinkOutcome;

        each_seed(|seed| {
            let world = Answerers::new(seed, true);
            let named = || {
                let report = super::super::Reported::with_room(4);
                let opts = unconsolidated()
                    .with_allowed_destination(Locality::Remote)
                    .with_link_report(&report);
                let (issued, leg) =
                    crate::tests::get::ask_running(&world.hub, ASKED, &opts, None, None);
                assert_eq!(issued, Ok(1));
                world.end(&leg);
                let mut named: Vec<_> = (report.entries().iter())
                    .map(|entry| (entry.1, entry.2))
                    .collect();
                named.sort_by_key(|entry| entry.0 != config_zid(0xc3));
                named
            };
            let of_c = |outcome| {
                vec![
                    (config_zid(0xc3), outcome),
                    (config_zid(0xd4), LinkOutcome::Sent),
                ]
            };
            assert_eq!(named(), of_c(LinkOutcome::Sent), "CONTROL");
            // A get no longer than what the refused put left free would be taken.
            world.fill();
            while put_riding(&world.hub, KEY, b"", CongestionControl::Block).is_ok() {}
            assert_eq!(named(), of_c(LinkOutcome::Dropped), "seed {seed:#x}");
        });
    }

    /// A get a subscriber's column owns, asked of C by the router while C's link has no room, stands
    /// until the link has some and ends then as one a node was not asked by, C counted as the node
    /// to ask again, as where the session asks its links itself; where C's link is lost instead it
    /// ends as one a link left. Turned red by a face the router asked that the issue does not leave
    /// unasked (`left_by_router` in `Session::issue_order`: the get ends at once), or by one whose
    /// link owes the get no leg of its own (`unasked::leave_unasked`: its loss ends nothing).
    #[cfg(wz_asks_again)]
    #[test]
    fn a_columns_get_the_router_asks_stands_until_the_face_it_did_not_ask_has_room() {
        use crate::tests::unasked::{a_column, ended, left, named, of_a_column};
        use wz_capi_port::{GetOutcome, LegLeft};

        let scene = |seed: u64, lost: bool| {
            let case = format!("seed {seed:#x}, lost {lost}");
            let tag = seed.wrapping_mul(2) | u64::from(lost);
            let world = Answerers::new(seed, false);
            // The column's get asks a key of its own.
            let node = &world.nodes[0];
            node.declare_entity_on_wire(
                "demo/unasked/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    crate::tests::answering(node.holder(), |_query, _out| {}),
                ),
            )
            .expect("the engine has queryables in this build");
            let column = a_column(&world.hub);
            world.sim.turns_to_rest();
            world.fill();
            while put_riding(&world.hub, KEY, b"", CongestionControl::Block).is_ok() {}
            assert_eq!(of_a_column(&world.hub, &column, tag, 600_000), Ok(1));
            for _ in 0..50 {
                world.sim.turn();
                world.sim.advance_ms(10);
            }
            assert_eq!(ended(tag), None, "{case}: it stands");
            if lost {
                crate::tests::sim::leave_stream_beside(
                    world.to_c,
                    crate::tests::sim::Leaves::Reset,
                );
            } else {
                world.sim.give_room(world.to_c);
            }
            world
                .sim
                .turns_with_time(1, "the get to end", || ended(tag).is_some());
            if lost {
                assert_eq!(ended(tag), Some(GetOutcome::CUT), "{case}");
                return;
            }
            assert_eq!(ended(tag), Some(GetOutcome::UNASKED), "{case}");
            // C is to be asked again.
            assert_eq!(left(tag), [LegLeft::Unasked(named(0xc3))], "{case}");
        };
        each_seed(|seed| {
            scene(seed, false);
            scene(seed, true);
        });
    }

    /// A queryable of `session` on [`ASKED`] that keeps each query it is handed past its call
    /// and answers nothing in it: the rows of the queries it kept, in the order it kept them.
    fn keeping(session: &HandedSession) -> Arc<Mutex<Vec<QueryRow>>> {
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        let reach = EngineHold::downgrade(session.holder());
        session
            .declare_entity_on_wire(
                ASKED,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    QueryableSink::shared(move |_query, row, _queryable| {
                        let engine = reach.upgrade().expect("the session answering its query");
                        if let Some(row) = engine.keep_query(row).expect("room to keep the query") {
                            slot.lock().push(row);
                        }
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        kept
    }

    /// The options of the gets of these tests that a test reads each reply of as it comes.
    fn unconsolidated() -> QueryOptions {
        QueryOptions::get()
            .with_timeout_ms(60_000)
            .with_consolidation(ConsolidationMode::None)
    }

    /// The routing session's get finds its own queryable and another node's, under the session's
    /// `local-queryable` policy, which has a get reach the session's own queryables with or
    /// without the router: one reply of each, the session's own answering once; once the session's
    /// queryable is undeclared the get finds C's alone. C's reply is the control that the router
    /// asked the face. Turned red by a get whose leg of the session's own queryables is dropped
    /// once it holds one on the router (`Session::issue_order`: "own" is missing), or a router
    /// that routes the session's get back to the queryable it hosts for the session
    /// (`FaceRouter::local_get` asking the local face: "own" answers twice).
    #[cfg(feature = "local-queryable")]
    #[test]
    fn the_routing_sessions_get_finds_its_own_queryable_and_another_nodes() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let config = hub_config();
            let policy = crate::tests::delivering_locally(&config);
            let (hub, hub_at) = handed_hub(
                &sim,
                sim.open_ip_keyed(hub_host(), config, policy, crate::OpenKeyIds::none())
                    .expect("the session opens"),
            );
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let own = answering_as(&hub, "own", Locality::Any);
            answering_as(&c, "c", Locality::Any);
            sim.turns_to_rest();
            assert_eq!(
                asked(&sim, &hub, ASKED),
                [b"c".to_vec(), b"own".to_vec()],
                "C's reply is the CONTROL; the session's own queryable answers once"
            );
            assert_eq!(
                hub.undeclare_entity(own),
                wz_capi_port::Retraction::Retracted
            );
            sim.turns_to_rest();
            assert_eq!(
                asked(&sim, &hub, ASKED),
                [b"c".to_vec()],
                "an undeclared queryable is asked no more"
            );
        });
    }

    /// A get of the routing session asked under a token, of C's queryable that keeps the query and
    /// answers nothing: the token counts the get while it stands, and its cancel ends the get
    /// while C still keeps the query, returning once the get's callback was let go of; a get
    /// asked under the token cancelled is refused `Cancelled` and let go of in the call. Turned
    /// red by a routing session that keeps no fan of a get's token (`token.active()` reads 0,
    /// and the cancel ends nothing), or one whose cancel lets the fan go before the callback.
    #[test]
    fn the_routing_sessions_get_under_a_token_is_ended_by_its_cancel() {
        use super::super::get::{ask, under, AskedLeg};
        use wz_capi_port::cancellation::CancellationToken;
        use wz_capi_port::lodge::Strong;
        use wz_capi_port::Refusal;

        /// A get of `session` on `key` under `token`, its leg recorded.
        fn asked_under(
            session: &IpEngine,
            key: &str,
            token: &Strong<CancellationToken>,
        ) -> (Result<usize, Refusal>, AskedLeg) {
            ask(session, key, &unconsolidated(), under(token))
        }

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let kept = keeping(&c);
            sim.turns_to_rest();
            let token = CancellationToken::new().expect("a token place is free");
            let (issued, leg) = asked_under(&hub, "demo/asked/t", &token);
            assert!(issued.is_ok(), "{issued:?}");
            sim.turns_until("C to keep the query", || !kept.lock().is_empty());
            assert!(
                !leg.lock().unwrap().ended,
                "CONTROL: the get is open while its query is kept"
            );
            assert_eq!(
                token.active(),
                1,
                "the token counts the get while it stands"
            );
            token.cancel();
            assert!(
                leg.lock().unwrap().ended,
                "the cancel returns once the get's callback was let go of"
            );
            assert!(leg.lock().unwrap().replies.is_empty());
            assert_eq!(token.active(), 0, "the get's fan was let go of");
            assert!(!kept.lock().is_empty(), "C still keeps the query");

            let (issued, refused) = asked_under(&hub, "demo/asked/u", &token);
            assert_eq!(issued, Err(Refusal::Cancelled));
            assert!(
                refused.lock().unwrap().ended,
                "a refused get's callback is let go of in the call"
            );
            let rows: Vec<QueryRow> = kept.lock().drain(..).collect();
            for row in rows {
                c.release_query(row);
            }
            sim.turns_to_rest();
        });
    }

    /// A query C's queryable keeps past its call answers the routing session's get through C, and
    /// the get ends only once C lets the query go: the router's leg of the get stays open while C
    /// keeps the query, and a keep released answers nothing more. With `consolidation` none, the
    /// reply is handed while the query is kept; with `Latest` it is held until the get ends, as
    /// zenoh's session holds each key's newest reply (`zenoh/src/api/session.rs` @
    /// `ConsolidationMode::Auto | ConsolidationMode::Latest => {`).
    fn a_query_a_face_keeps_answers_the_routing_sessions_get(consolidation: ConsolidationMode) {
        use wz_session_core::query_sink::ReplyError;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let kept = keeping(&c);
            sim.turns_to_rest();
            let (replies, ended) = asking_with(
                &hub,
                ASKED,
                &QueryOptions::get()
                    .with_timeout_ms(60_000)
                    .with_consolidation(consolidation),
            );
            sim.turns_until("C to keep the query", || !kept.lock().is_empty());
            let row = kept.lock()[0];
            let answered = c.reply_query(
                row,
                "demo/asked/kept",
                &(&AnswerParts::keyed("demo/asked/kept", b"kept")).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
            );
            assert_eq!(answered, Ok(()), "a kept query is answered");
            sim.turns_to_rest();
            if consolidation == ConsolidationMode::Latest {
                assert!(
                    replies.lock().is_empty(),
                    "a Latest get hands no reply over before its end"
                );
            } else {
                assert_eq!(
                    *replies.lock(),
                    [b"kept".to_vec()],
                    "the reply made under the keep reaches the get"
                );
            }
            assert!(!*ended.lock(), "the kept query holds the get open");
            c.release_query(row);
            sim.turns_until("the get to end", || *ended.lock());
            assert_eq!(
                *replies.lock(),
                [b"kept".to_vec()],
                "the get is handed the kept query's reply once"
            );
            assert_eq!(
                c.reply_query(
                    row,
                    "demo/asked/kept",
                    &(&AnswerParts::keyed("demo/asked/kept", b"kept")).into(),
                    wz_session_core::query_sink::ReplyFrom::default(),
                ),
                Err(ReplyError::NoQuery),
                "the row of a keep released names no query"
            );
        });
    }

    /// [`a_query_a_face_keeps_answers_the_routing_sessions_get`], unconsolidated. Turned red by a
    /// reply of a face's kept query the router does not route back to the session's get
    /// (`Session::hand_routed_reply`), or a get the router ends with the face's call and not
    /// with its release (`Session::end_routed_leg` on the reply: the get ends while C keeps
    /// the query).
    #[test]
    fn a_query_a_face_keeps_answers_the_routing_sessions_get_and_ends_it() {
        a_query_a_face_keeps_answers_the_routing_sessions_get(ConsolidationMode::None);
    }

    /// [`a_query_a_face_keeps_answers_the_routing_sessions_get`] of the default mode (`Latest`):
    /// the routing session consolidates the replies the router hands its get as a session does
    /// those of its faces. Turned red by a routing session whose get hands every reply over as it
    /// comes.
    #[test]
    fn the_routing_sessions_latest_get_hands_a_kept_querys_reply_at_its_end() {
        a_query_a_face_keeps_answers_the_routing_sessions_get(ConsolidationMode::Latest);
    }
}

/// The routing session's tokens, liveliness subscribers and liveliness gets, through its router.
#[cfg(feature = "liveliness")]
mod routed_tokens {
    use super::*;
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};

    /// What a liveliness subscriber was told, each as its kind and key, in order.
    pub(super) type Told = Arc<Mutex<Vec<String>>>;

    /// `session`'s token on `key`.
    pub(super) fn token(session: &IpEngine, key: &str) -> EntityRow {
        session
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .expect("the session declares the token")
            .id
    }

    /// What a liveliness subscriber of `session` on `pattern` is told.
    pub(super) fn living(session: &IpEngine, pattern: &str, history: bool) -> Told {
        let told = Told::default();
        let into = told.clone();
        session
            .declare_entity_on_wire(
                pattern,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    history,
                    LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        let kind = match sample.kind {
                            LivelinessSampleKind::Put => "Put",
                            LivelinessSampleKind::Delete => "Delete",
                        };
                        into.lock().push(format!("{kind} {}", sample.keyexpr));
                    }),
                ),
            )
            .expect("the session declares the liveliness subscriber");
        told
    }

    /// What `told` holds now.
    pub(super) fn told(told: &Told) -> Vec<String> {
        told.lock().clone()
    }

    /// The session's own token and another node's on one key, each counted and handed on a thread
    /// of its own as it comes and goes: whichever thread hands, the subscriber is told the key came
    /// and went by turns, beginning with a Put and ending with a Delete, under every schedule of
    /// the model checker. Turned red by each thread handing what it judged itself (a Delete handed
    /// before its Put, or a Put before the Delete that came first), or by `HandOut::hand` leaving
    /// what another thread queued as it ended.
    #[cfg(feature = "model")]
    #[test]
    fn what_two_threads_judge_of_one_key_is_handed_in_the_order_judged() {
        use wz_router_core::local_face::{HeardTokens, LocalFace};
        use wz_session_core::session_tables::{DeclaredRow, DeclaredTable};
        wz_host_sync::model::check(|| {
            let face = LocalFace::<()>::default();
            face.tokens().subscribe(
                1,
                DeclaredRow {
                    table: DeclaredTable::LivelinessSubscribers,
                    row: core::num::NonZeroU32::MIN,
                },
                "demo/*",
                false,
                HeardTokens::default(),
            );
            let told = Mutex::new(Vec::new());
            let hand = || {
                face.hand_token_samples(|(_, kind, _, _)| {
                    told.lock().push(kind == LivelinessSampleKind::Put);
                });
            };
            wz_host_sync::model::scope(|scope| {
                scope.spawn(|| {
                    face.tokens().own_up(5, "demo/a");
                    hand();
                    face.tokens().own_down(5);
                    hand();
                });
                face.tokens().up(40, "demo/a".to_owned(), None);
                hand();
                face.tokens().down(40, None);
                hand();
            });
            let told = told.into_inner();
            assert!(!told.is_empty() && told.len() % 2 == 0, "told {told:?}");
            assert!(
                told.iter()
                    .enumerate()
                    .all(|(at, put)| *put == (at % 2 == 0)),
                "told {told:?}"
            );
        });
    }

    /// The routing session's tokens and liveliness subscribers are the router's: a token of B
    /// reaches the hub's liveliness subscriber and its retraction does, the hub's own token reaches
    /// C's subscriber, and a subscriber declared after a token is alive is told it only where it
    /// asked for history. Turned red by a liveliness subscriber the router is not asked for
    /// (`HostAs::Liveliness` in `Session::host_in_router`: the hub hears nothing), a token the
    /// router does not hold (`HostAs::Token`: C hears nothing), or the tokens the router told not
    /// counted per subscriber (`RoutedTokens::up`: the subscriber with no history is told B's), or
    /// a face left owed the subscriber's ask, which the session never writes there
    /// (`Replays::owes_changes`): its read waits for room for good, and the world never rests.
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
    /// other nodes its tables hold, and ends; one no token meets ends with nothing, and a token
    /// its node retracted is found no more. Turned red by a liveliness get that holds no leg on
    /// the router (`Session::issue_order`: nothing answers), or one the router's tables are not
    /// read for (`Session::route_snapshot`).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_routing_sessions_liveliness_get_is_answered_by_the_router() {
        use wz_capi_port::ReplyCallback;
        use wz_session_core::reply_sink::ReplyRef;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            let watch = living(&hub, "demo/live/**", false);
            let of_b = token(&b, "demo/live/b");
            token(&c, "demo/live/c");
            sim.turns_until("the router to hold both tokens", || told(&watch).len() == 2);
            let alive = |pattern: &str| {
                struct End(Arc<Mutex<bool>>);
                impl Drop for End {
                    fn drop(&mut self) {
                        *self.0.lock() = true;
                    }
                }
                let keys = Arc::new(Mutex::new(Vec::<String>::new()));
                let ended = Arc::new(Mutex::new(false));
                let end = End(ended.clone());
                let into = keys.clone();
                hub.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        pattern,
                        &WireKey::literal(),
                        wz_capi_port::GetOf::tokens(60_000),
                    ),
                    None,
                    ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                        let _held = &end;
                        into.lock().push(reply.keyexpr.to_owned());
                    }),
                )
                .expect("the engine asks a liveliness get");
                sim.turns_until("the liveliness get to end", || *ended.lock());
                let mut keys = keys.lock().clone();
                keys.sort();
                keys
            };
            assert_eq!(alive("demo/live/**"), ["demo/live/b", "demo/live/c"]);
            // The router's tables hold every node's tokens: one node's alone are refused by name.
            let (issued, leg) = crate::tests::snapshot::ask_node(
                &hub,
                "demo/live/**",
                wz_session_core::session_zid::SessionZid::from([0xb2; 4]),
            );
            assert_eq!(
                issued,
                Err(wz_capi_port::Refusal::NotHonoured(
                    wz_capi_port::StatementNotHonoured::TargetPeer
                ))
            );
            assert!(crate::tests::snapshot::keys(&leg).is_empty() && leg.lock().ended);
            assert!(
                alive("demo/none/**").is_empty(),
                "a get no token meets ends with nothing"
            );
            assert_eq!(
                b.undeclare_entity(of_b),
                wz_capi_port::Retraction::Retracted
            );
            sim.turns_until("the router to let go of B's token", || {
                told(&watch).len() == 3
            });
            assert_eq!(
                alive("demo/live/**"),
                ["demo/live/c"],
                "a token its node retracted is found no more"
            );
        });
    }
}

/// The routing session's entities as the router holds them: their ids, their one undeclaration,
/// a group's join over the session, and an undeclaration from inside what the router handed.
mod routed_entities {
    use super::*;

    use crate::EngineHold;
    use wz_capi_port::Retraction;

    /// A queryable of `session` on `key` that answers nothing: the row it is declared in, or
    /// the refusal.
    #[cfg(all(feature = "queryable", feature = "liveliness"))]
    fn quiet_queryable(session: &IpEngine, key: &str) -> Result<EntityRow, wz_capi_port::Refusal> {
        use wz_session_core::query_sink::QueryRef;
        session
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    wz_capi_port::QueryableSink::shared(
                        |_: &QueryRef<'_>,
                         _: wz_capi_port::QueryRow,
                         _queryable: wz_capi_port::QblId| {},
                    ),
                ),
            )
            .map(|declared| declared.id)
    }

    /// The routing session's queryables and tokens take the entity ids its subscribers take: a
    /// subscriber takes the last one and the router hosts it, then a queryable and a token are
    /// refused and the router hosts neither (C's liveliness subscriber is told no token), and the
    /// undeclaration of what holds the last id takes it out of the router. Turned red by a
    /// declaration hosted in the router before its row is made (`Session::host_in_router`
    /// ahead of the tables: the refused queryable is hosted), or an undeclaration the router keeps
    /// hosting.
    #[cfg(all(feature = "queryable", feature = "liveliness"))]
    #[test]
    fn a_routing_session_with_no_entity_id_left_hosts_nothing_in_its_router() {
        use super::routed_tokens::{living, told};
        use wz_capi_port::Refusal;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let at_c = living(&c, "demo/spent/**", false);
            sim.turns_to_rest();
            hub.entity_ids_from(Some(u32::MAX));
            let (_, last) = hearing_from(&hub, "demo/spent/s", Locality::Any);
            assert_eq!(
                hub.entity_id_of(last),
                Some(u32::MAX),
                "the last entity id is handed out"
            );
            assert_eq!(
                hub.router_hosted_subscribers(),
                Some(1),
                "CONTROL: the router hosts the subscriber that took it"
            );
            assert_eq!(
                quiet_queryable(&hub, "demo/spent/q"),
                Err(Refusal::NoEntityId),
                "a queryable past the last id is refused"
            );
            assert_eq!(
                hub.router_hosted_queryables(),
                Some(0),
                "a refused queryable is not hosted"
            );
            assert_eq!(
                hub.declare_entity_on_wire(
                    "demo/spent/t",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .map(|declared| declared.id),
                Err(Refusal::NoEntityId),
                "a token past the last id is refused"
            );
            sim.turns_to_rest();
            assert!(
                told(&at_c).is_empty(),
                "a refused token reaches no face's peer"
            );
            assert_eq!(hub.undeclare_entity(last), Retraction::Retracted);
            assert_eq!(
                hub.router_hosted_subscribers(),
                Some(0),
                "the last id's undeclaration takes its subscriber out of the router"
            );
        });
    }

    /// The routing session's one undeclaration takes the entity of whichever kind its row names
    /// out of the router: a token's row takes the token (C is told it went) and leaves the
    /// subscriber and the queryable hosted, a queryable's the queryable, a row retracted already
    /// takes nothing, and the subscriber's the subscriber. Turned red by an undeclaration that
    /// takes a hosted entity of another kind (`Session::unhost_in_router` reading the row's
    /// kind wrong), or one that leaves the router holding the token (C is never told it went).
    #[cfg(all(feature = "queryable", feature = "liveliness"))]
    #[test]
    fn the_routing_sessions_one_undeclaration_takes_each_kind_from_the_router() {
        use super::routed_tokens::{living, token, told};

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let at_c = living(&c, "demo/one/**", false);
            sim.turns_to_rest();
            let (_, subscriber) = hearing_from(&hub, "demo/one/s", Locality::Any);
            let queryable = quiet_queryable(&hub, "demo/one/q").expect("a row is free");
            let of_hub = token(&hub, "demo/one/t");
            let hosted = || {
                (
                    hub.router_hosted_subscribers(),
                    hub.router_hosted_queryables(),
                )
            };
            assert_eq!(
                hosted(),
                (Some(1), Some(1)),
                "CONTROL: the router hosts one of each kind"
            );
            sim.turns_until("C to be told the hub's token", || !told(&at_c).is_empty());

            assert_eq!(hub.undeclare_entity(of_hub), Retraction::Retracted);
            sim.turns_until("C to be told the token went", || told(&at_c).len() == 2);
            assert_eq!(told(&at_c), ["Put demo/one/t", "Delete demo/one/t"]);
            assert_eq!(
                hosted(),
                (Some(1), Some(1)),
                "the token's row takes the token alone"
            );
            assert_eq!(hub.undeclare_entity(queryable), Retraction::Retracted);
            assert_eq!(
                hosted(),
                (Some(1), Some(0)),
                "the queryable's row takes the queryable alone"
            );
            assert_eq!(hub.undeclare_entity(of_hub), Retraction::Unknown);
            assert_eq!(hub.undeclare_entity(queryable), Retraction::Unknown);
            sim.turns_to_rest();
            assert_eq!(
                hosted(),
                (Some(1), Some(0)),
                "a row retracted already takes nothing"
            );
            assert_eq!(told(&at_c).len(), 2, "nor tells C anything again");
            assert_eq!(hub.undeclare_entity(subscriber), Retraction::Retracted);
            assert_eq!(
                hosted(),
                (Some(0), Some(0)),
                "the subscriber's row takes the subscriber"
            );
        });
    }

    /// A group joined over the routing session, whose event subscriber takes the last entity id,
    /// is refused when its queryable finds none left, and the subscriber it had declared is
    /// retracted with the refusal: the router hosts nothing of the group. Turned red by a join
    /// that keeps its subscriber past the refusal (`HostedGroup::join`), or a routing session
    /// whose undeclaration leaves the subscriber hosted (`Session::unhost_in_router` in
    /// `Session::undeclare_row`).
    #[cfg(feature = "queryable")]
    #[test]
    fn a_group_whose_queryable_is_refused_on_the_routing_session_retracts_its_event_subscriber() {
        use wz_ext_pubsub::group::{HostedGroup, HostedGroupError};
        use wz_session_core::group_membership::Member;
        use wz_session_core::qos::Priority;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let _c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            hub.entity_ids_from(Some(u32::MAX));
            let joined = HostedGroup::join(
                hub.holder().clone(),
                "demo/group".to_owned(),
                Member::new("one"),
                Priority::DEFAULT,
            );
            assert!(
                matches!(
                    joined,
                    Err(HostedGroupError::Refused(
                        "the member's queryable was refused"
                    ))
                ),
                "the join is refused at its queryable"
            );
            assert_eq!(
                hub.next_entity_id(),
                None,
                "the event subscriber took the last id"
            );
            assert_eq!(
                hub.router_hosted_subscribers(),
                Some(0),
                "the event subscriber is retracted from the router with the refusal"
            );
            assert_eq!(hub.router_hosted_queryables(), Some(0));
        });
    }

    /// An undeclaration made inside a delivery the router handed the routing session returns at
    /// once, though it ends the row whose call is running: the hub's subscriber undeclares
    /// itself from inside its call for B's put, the callback still held, and is let go of only
    /// once that call returned; the router hosts it no more, and B's next put, which C hears, is
    /// handed it no more. C hearing both puts is the control that the router routed them.
    /// Turned red by a hand-out of what the router handed made outside the session's delivery
    /// (`Session::hand_routed`: the undeclaration waits for its own call), one made under the
    /// router's tables (the router's let-go of the subscriber waits on them), or a callback let
    /// go of while its call still runs.
    #[test]
    fn an_undeclare_inside_a_routed_delivery_returns_at_once() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        /// Notes, as it drops, whether the call it was held for had returned.
        struct Probe {
            returned: Arc<AtomicBool>,
            seen: Arc<Mutex<Option<bool>>>,
        }

        impl Drop for Probe {
            fn drop(&mut self) {
                *self.seen.lock() = Some(self.returned.load(Ordering::SeqCst));
            }
        }

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            let returned = Arc::new(AtomicBool::new(false));
            let seen: Arc<Mutex<Option<bool>>> = Arc::default();
            let calls = Arc::new(AtomicUsize::new(0));
            let own_row: Arc<Mutex<Option<EntityRow>>> = Arc::default();
            // What the undeclaration inside the call answered, and whether the callback was still
            // held when it returned.
            let inner: Arc<Mutex<Option<(Retraction, bool)>>> = Arc::default();
            let sink = {
                let probe = Probe {
                    returned: returned.clone(),
                    seen: seen.clone(),
                };
                let (seen, calls, own_row, inner) =
                    (seen.clone(), calls.clone(), own_row.clone(), inner.clone());
                let reach = EngineHold::downgrade(hub.holder());
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &probe;
                    calls.fetch_add(1, Ordering::SeqCst);
                    let row = own_row.lock().take();
                    if let Some(row) = row {
                        let engine = reach.upgrade().expect("the session whose delivery this is");
                        let answer = engine.undeclare_entity(row);
                        let held = seen.lock().is_none();
                        *inner.lock() = Some((answer, held));
                    }
                    returned.store(true, Ordering::SeqCst);
                })
            };
            let row = hub
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::Remote, sink),
                )
                .expect("the session declares the subscriber")
                .id;
            *own_row.lock() = Some(row);
            let at_c = hearing(&c, KEY);
            assert_eq!(
                hub.router_hosted_subscribers(),
                Some(1),
                "CONTROL: the router hosts the subscriber"
            );
            sim.turns_to_rest();
            put(&b, KEY, b"first");
            sim.turns_until("the subscriber's call to undeclare it", || {
                inner.lock().is_some()
            });
            let (answer, held) = inner.lock().take().expect("the call undeclared");
            assert_eq!(
                answer,
                Retraction::Retracted,
                "the undeclaration inside the routed delivery ended the row"
            );
            assert!(held, "it returned while the running call held its callback");
            sim.turns_until("the callback to be let go of", || seen.lock().is_some());
            assert_eq!(
                *seen.lock(),
                Some(true),
                "let go of only after its running call returned"
            );
            assert_eq!(
                hub.router_hosted_subscribers(),
                Some(0),
                "the router hosts the undeclared subscriber no more"
            );
            put(&b, KEY, b"second");
            sim.turns_until("C to hear both puts", || heard(&at_c).len() == 2);
            sim.turns_to_rest();
            assert_eq!(
                calls.load(Ordering::SeqCst),
                1,
                "an undeclared subscriber is handed nothing more"
            );
        });
    }
}

/// The faces of the routing session, as a connectivity plane reads them.
#[cfg(feature = "connectivity")]
mod routed_faces {
    use super::*;

    use wz_capi_port::PeerLists;
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};

    /// What a watch was told of each face, in order: the kind, the peer's zid and its role in
    /// wire form.
    type Told = Arc<Mutex<Vec<(FaceEventKind, [u8; 16], u8)>>>;

    /// The zid of the node `id` as a face names it: its four bytes, padded with zeros.
    fn face_zid(id: u8) -> [u8; 16] {
        let mut zid = [0; 16];
        zid[..4].fill(id);
        zid
    }

    /// The routing session's face watch is told of C's face as it comes up and as it goes, with
    /// C's zid and its role (a client, 2 in wire form), and the snapshots and the identities list
    /// it while it is up; a watch that was removed is told of no later face, and says it was gone
    /// the second time it is removed. Turned red by a face the router holds that the session's
    /// plane no longer tells (`Session::hold_in_router` taking the face's look), or a watch
    /// told after its removal.
    #[test]
    fn a_face_watch_of_the_routing_session_is_told_of_a_face_coming_and_going() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            assert!(
                hub.face_snapshots().is_empty(),
                "CONTROL: a hub no client dialled stands on no face"
            );
            let told = Told::default();
            let into = told.clone();
            let watch = hub
                .watch_faces(FaceEventSink::of_arc(Arc::new(
                    move |kind: FaceEventKind, face: &FaceSnapshot| {
                        into.lock().push((kind, face.zid, face.whatami));
                    },
                )))
                .expect("an open session watches its faces");
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            sim.turns_until("the watch to be told C came", || !told.lock().is_empty());
            assert_eq!(
                *told.lock(),
                [(FaceEventKind::Up, face_zid(0xc3), 2)],
                "C's face, a client's"
            );
            assert!(hub
                .face_snapshots()
                .iter()
                .any(|face| face.zid == face_zid(0xc3)));
            assert_eq!(
                hub.peer_identities(),
                vec![(vec![0xc3; 4], 2)],
                "the identities of the faces are C's"
            );
            assert!(!hub.has_router_peer(), "a client is no router");

            drop(c);
            sim.turns_until("the watch to be told C went", || told.lock().len() == 2);
            assert_eq!(told.lock()[1], (FaceEventKind::Down, face_zid(0xc3), 2));
            sim.turns_until("the hub to let go of C's face", || {
                hub.face_snapshots().is_empty()
            });

            assert!(hub.unwatch_faces(watch));
            assert!(!hub.unwatch_faces(watch), "a watch that is gone says so");
            let _d = client(&sim, 5, 0xd4, &hub_at);
            sim.turns_until("the hub to hold D", || hub.faces_up() == 1);
            sim.turns_to_rest();
            assert_eq!(
                told.lock().len(),
                2,
                "a watch that was removed is told nothing"
            );
        });
    }

    /// A face that puts and goes is told gone after its put was handed to the routing session's
    /// subscriber, though the read of the face ended while another hand-out ran and handed
    /// nothing. The hand-out is held (`Session::hand_routed_after`), as a callback another thread
    /// is inside of holds it, while B puts, closes and is read to its end; the CONTROL is that the
    /// session holds B's face no more by then. Turned red by a face's end told beside the queue
    /// the put waits in (`Session::tell_routed_faces`).
    #[test]
    fn a_face_that_puts_and_goes_is_told_gone_after_its_put_is_handed() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let b = client(&sim, 3, 0xb2, &hub_at);
            sim.turns_until("the hub to hold B", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds B's face");
            let (at_hub, _) = hearing_from(&hub, KEY, Locality::Any);
            let told: Arc<Mutex<Vec<(FaceEventKind, usize)>>> = Arc::default();
            let (into, heard_by_then) = (told.clone(), at_hub.clone());
            hub.watch_faces(FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, _: &FaceSnapshot| {
                    let handed = heard(&heard_by_then).len();
                    into.lock().push((kind, handed));
                },
            )))
            .expect("an open session watches its faces");
            sim.turns_to_rest();
            hub.hand_routed_after(|| {
                put(&b, KEY, b"last");
                drop(b);
                sim.turns_until("the hub to let B's face go", || hub.faces_up() == 0);
                sim.turns_to_rest();
                assert!(heard(&at_hub).is_empty(), "CONTROL: the put waits");
                assert!(told.lock().is_empty(), "the end waits behind it");
            });
            assert_eq!(heard(&at_hub), [b"last".to_vec()]);
            assert_eq!(*told.lock(), [(FaceEventKind::Down, 1)]);
        });
    }

    /// A routing session that dials a routing session: each holds the other as a face of its role
    /// (a peer, 1 in wire form) and routes it, which is the link two nodes of a mesh make, and the
    /// hub lets go of the face of the session that closed. Turned red by a router that takes no
    /// face of a peer that dialled it (`Session::route_face`: the hub routes none), or a
    /// face whose role is read off the session's own (each reads the other as a client).
    #[test]
    fn a_routing_session_that_dials_a_routing_session_holds_it_as_a_face() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let dialler = sim.open_handed(
                host(3),
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xb2),
                        ..asks
                    })
                    .dial(vec![hub_at.clone()]),
            );
            sim.turns_until("the two to hold each other", || {
                hub.faces_up() == 1 && dialler.faces_up() == 1
            });
            assert_eq!(hub.route_faces(), 1, "the hub routes the dialling session");
            assert_eq!(
                dialler.route_faces(),
                1,
                "the dialling session routes the hub"
            );
            assert_eq!(
                hub.peer_identities(),
                vec![(vec![0xb2; 4], 1)],
                "the hub holds the dialling session as a peer"
            );
            assert_eq!(
                dialler.peer_identities(),
                vec![(vec![0xa1; 4], 1)],
                "the dialling session holds the hub as a peer"
            );
            assert!(
                !hub.has_router_peer() && !dialler.has_router_peer(),
                "a peer that routes is no router in its wire form"
            );
            drop(dialler);
            sim.turns_until(
                "the hub to let go of the face of the session that closed",
                || hub.face_snapshots().is_empty(),
            );
        });
    }
}

/// The routing session's own buffer of shared memory, put or asked with, as the router sends it to
/// the faces: the descriptor to a face whose peer negotiated shared memory, which reads the buffer
/// through it, and the bytes to any other.
/// A routing node under a namespace (`OpenAsks::namespace`): its router's face for the session
/// carries the namespace (`FaceRouter::with_local_namespace`), so what the session sends goes to
/// the faces under it and what the faces send reaches the session with it taken off, while what
/// the router forwards between two faces keeps the keys they named. The hub is a router node
/// that B (`0xb2`) and C (`0xc3`) dial, neither under a namespace.
#[cfg(feature = "routing-namespace")]
mod routed_namespace {
    use super::*;

    use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;

    /// The hub's namespace.
    const NS: &str = "ns";

    /// [`KEY`] under [`NS`]: the key a face names what the hub's session names [`KEY`].
    const UNDER: &str = "ns/demo/routed";

    /// What a subscriber was handed: each sample's key and payload, in the order handed.
    type Keyed = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// What `session` hears on `key`, each sample's key and payload.
    fn keyed(session: &IpEngine, key: &str) -> Keyed {
        let heard = Keyed::default();
        let into = heard.clone();
        session
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock()
                            .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        heard
    }

    /// What `keyed` holds now, sorted.
    fn sorted(keyed: &Keyed) -> Vec<(String, Vec<u8>)> {
        let mut heard = keyed.lock().clone();
        heard.sort();
        heard
    }

    /// `key` and `payload` as a subscriber holds them.
    fn sample(key: &str, payload: &[u8]) -> (String, Vec<u8>) {
        (key.to_owned(), payload.to_vec())
    }

    /// A router node of the world on [`hub_host`] under `namespace`, and B and C dialling it,
    /// once it holds both faces.
    fn hub_under(sim: &Sim, namespace: Option<&str>) -> [HandedSession; 3] {
        let config = node_config().asking(|asks| crate::OpenAsks {
            namespace: namespace.map(|ns| OwnedNonWildKeyExpr::new(ns).expect("a namespace")),
            ..asks
        });
        let (hub, hub_at) = handed_hub(sim, sim.open_ip_on(hub_host(), config));
        let b = client(sim, 3, 0xb2, &hub_at);
        let c = client(sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        [hub, b, c]
    }

    /// What B's subscribers on [`UNDER`] and on [`KEY`] and the hub's on [`KEY`] were handed, each
    /// sorted.
    #[derive(Debug, PartialEq, Eq)]
    struct Heard3 {
        b_under: Vec<(String, Vec<u8>)>,
        b_bare: Vec<(String, Vec<u8>)>,
        hub: Vec<(String, Vec<u8>)>,
    }

    /// The hub under `namespace` in the world of `seed` puts `hub` on [`KEY`], and C puts `c` on
    /// [`KEY`] and `c-under` on [`UNDER`], each to the other nodes: what B's subscribers and the
    /// hub's were handed once three samples reached B and one the hub, and the world rests.
    fn routed_under(seed: u64, namespace: Option<&str>) -> Heard3 {
        let sim = Sim::new(seed);
        let [hub, b, c] = hub_under(&sim, namespace);
        let b_under = keyed(&b, UNDER);
        let b_bare = keyed(&b, KEY);
        let at_hub = keyed(&hub, KEY);
        // The router holds what each declared before anything is put.
        sim.turns_to_rest();
        put(&hub, KEY, b"hub");
        put(&c, KEY, b"c");
        put(&c, UNDER, b"c-under");
        sim.turns_until("B to be handed three samples and the hub one", || {
            b_under.lock().len() + b_bare.lock().len() == 3 && at_hub.lock().len() == 1
        });
        sim.turns_to_rest();
        Heard3 {
            b_under: sorted(&b_under),
            b_bare: sorted(&b_bare),
            hub: sorted(&at_hub),
        }
    }

    /// A router node under a namespace sends its session's put to the faces under the namespace,
    /// hands its session's subscriber a face's put under the namespace with it taken off and
    /// none from outside it, and forwards C's puts to B on the keys C named, inside the namespace
    /// or out. The CONTROL, run first, is the same hub under none: B hears the hub's put on the
    /// bare key, and the hub C's. Turned red by a node's links decorated as a peer's are
    /// (`CoopConfig::link_namespace`: C's put on [`KEY`] does not reach B on it), or a router
    /// made without the namespace (`Session::router_of`: B hears the hub's put on the bare
    /// key).
    #[test]
    fn a_routing_nodes_namespace_is_its_sessions_face_alone() {
        assert_eq!(
            routed_under(wz_host_test_support::seeds::SEEDS[0], None),
            Heard3 {
                b_under: vec![sample(UNDER, b"c-under")],
                b_bare: vec![sample(KEY, b"c"), sample(KEY, b"hub")],
                hub: vec![sample(KEY, b"c")],
            },
            "CONTROL: a hub under no namespace"
        );
        each_seed(|seed| {
            assert_eq!(
                routed_under(seed, Some(NS)),
                Heard3 {
                    b_under: vec![sample(UNDER, b"c-under"), sample(UNDER, b"hub")],
                    b_bare: vec![sample(KEY, b"c")],
                    hub: vec![sample(KEY, b"c-under")],
                }
            );
        });
    }

    /// A router node under a namespace asks the faces for its session's get under the namespace,
    /// and hands the get the replies with it taken off; a face's get under the namespace reaches
    /// the session's queryable with it taken off, and the reply goes back under it. C's
    /// queryable, outside the namespace, is not asked by the hub's get. The CONTROL, run first,
    /// is the same hub under none, whose get C's queryable answers and B's does not. Turned red
    /// by a node's links decorated as a peer's are (`CoopConfig::link_namespace`), or a router
    /// made without the namespace (`Session::router_of`: the hub's get asks C).
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_routing_nodes_namespace_puts_its_sessions_queries_and_replies_under_it() {
        use wz_capi_port::ReplyCallback;
        use wz_session_core::query_mode::ConsolidationMode;
        use wz_session_core::query_options::QueryOptions;
        use wz_session_core::query_sink::AnswerParts;
        use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

        /// A queryable of `session` on `asked` answering each query with `name` under `key`.
        fn answering(session: &HandedSession, asked: &str, key: &'static str, name: &'static str) {
            session
                .declare_entity_on_wire(
                    asked,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        crate::tests::answering(session.holder(), move |_query, out| {
                            out.send(AnswerParts::keyed(key, name.as_bytes()))
                                .expect("a reply under the query's key");
                        }),
                    ),
                )
                .expect("the session declares the queryable");
        }

        /// The key and payload of each reply a get of `session` on `key` of the other nodes was
        /// handed once it ended, sorted.
        fn asked(sim: &Sim, session: &IpEngine, key: &str) -> Vec<(String, Vec<u8>)> {
            struct End(Arc<Mutex<bool>>);
            impl Drop for End {
                fn drop(&mut self) {
                    *self.0.lock() = true;
                }
            }
            let replies = Keyed::default();
            let ended = Arc::new(Mutex::new(false));
            let end = End(ended.clone());
            let into = replies.clone();
            session
                .issue_get(
                    &wz_capi_port::GetOrder::plain(
                        key,
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(
                            QueryOptions::get()
                                .with_allowed_destination(Locality::Remote)
                                .with_timeout_ms(60_000)
                                .with_consolidation(ConsolidationMode::None)
                                .ask(),
                        ),
                    ),
                    None,
                    ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                        let _held = &end;
                        if reply.kind == ReplyKind::Put {
                            into.lock()
                                .push((reply.keyexpr.to_owned(), reply.payload.to_vec()));
                        }
                    }),
                )
                .expect("the session asks a get");
            sim.turns_until("the get to end", || *ended.lock());
            sorted(&replies)
        }

        /// What the hub under `namespace` in the world of `seed` and B were handed of their gets
        /// on `demo/asked/**` and `ns/demo/asked/**`, B's queryable answering under the
        /// namespace, C's outside it and the hub's under the key its session names.
        fn asked_under(seed: u64, namespace: Option<&str>) -> [Vec<(String, Vec<u8>)>; 2] {
            let sim = Sim::new(seed);
            let [hub, b, c] = hub_under(&sim, namespace);
            answering(&b, "ns/demo/asked/**", "ns/demo/asked/b", "b");
            answering(&c, "demo/asked/**", "demo/asked/c", "c");
            answering(&hub, "demo/asked/**", "demo/asked/hub", "hub");
            // The router holds each queryable before anyone asks.
            sim.turns_to_rest();
            [
                asked(&sim, &hub, "demo/asked/**"),
                asked(&sim, &b, "ns/demo/asked/**"),
            ]
        }

        assert_eq!(
            asked_under(wz_host_test_support::seeds::SEEDS[0], None),
            [vec![sample("demo/asked/c", b"c")], Vec::new()],
            "CONTROL: a hub under no namespace"
        );
        each_seed(|seed| {
            assert_eq!(
                asked_under(seed, Some(NS)),
                [
                    vec![sample("demo/asked/b", b"b")],
                    vec![sample("ns/demo/asked/hub", b"hub")],
                ]
            );
        });
    }
}

/// A test whose own session is handed a buffer is ignored under `c-library-form`, whose receive
/// refuses a descriptor (`super::shared_memory`); the router's own receive reads one in every form.
#[cfg(feature = "transport-shm")]
mod routed_shared_memory {
    use super::*;

    use wz_session_core::link::RxBytes;
    #[cfg(all(feature = "query", feature = "queryable"))]
    use wz_session_core::query_options::QueryOptions;
    use wz_shm_host::shm_buffer::IssuedBuffer;

    use crate::SessionShm;
    use wz_host_test_support::seeds::SEEDS;

    /// The bytes the routing session writes into the buffer it puts or asks with.
    const IN_BUFFER: &[u8] = b"in shared memory";

    /// The key the buffer is sent on.
    const SENT: &str = "shm/rig";

    /// The key each client keeps what it is handed on.
    const KEPT: &str = "shm/**";

    /// The node B is, which a get addressed to one node names.
    const B: u8 = 0xb2;

    /// `config` offering shared memory, read through the process's reader.
    fn offering(config: crate::tests::Stated) -> crate::tests::Stated {
        config.with(|config| CoopConfig {
            shared_memory: Some(SessionShm::of_process()),
            ..config
        })
    }

    /// What a client keeps of each payload or value it is handed: its bytes and a share of the
    /// storage they lie in.
    type Kept = Arc<Mutex<Vec<(Vec<u8>, Option<RxBytes>)>>>;

    /// What B and C were handed of the buffer the routing session sent, B's first, and whether its
    /// owner held the buffer alone while they kept what they were handed: no descriptor of it sent
    /// and no receiver holding it.
    #[derive(Debug, PartialEq, Eq)]
    struct Routed {
        heard: [Vec<Vec<u8>>; 2],
        alone: bool,
    }

    impl Routed {
        /// B handed [`IN_BUFFER`] once, C as well when `to_c`, the owner holding the buffer
        /// `alone` or not.
        fn handed(to_c: bool, alone: bool) -> Self {
            let once = vec![IN_BUFFER.to_vec()];
            Self {
                heard: [once.clone(), if to_c { once } else { Vec::new() }],
                alone,
            }
        }
    }

    /// How the routing session sends the buffer.
    #[derive(Clone, Copy)]
    enum Sends {
        /// A put.
        Put,
        /// [`Sends::Put`] addressed to B alone.
        #[cfg(feature = "publish-target")]
        PutToB,
        /// A get whose value is the buffer, which a queryable of each client is handed.
        #[cfg(all(feature = "query", feature = "queryable"))]
        Get,
        /// [`Sends::Get`] addressed to B alone.
        #[cfg(all(feature = "query", feature = "queryable", feature = "get-to-peer"))]
        GetToB,
    }

    impl Sends {
        /// Have `client` keep what it is handed of this send on [`KEPT`] into `kept`.
        fn receive(self, client: &HandedSession, kept: &Kept) {
            let into = kept.clone();
            let order = match self {
                Self::Put => Self::keeping_samples(into),
                #[cfg(feature = "publish-target")]
                Self::PutToB => Self::keeping_samples(into),
                #[cfg(all(feature = "query", feature = "queryable"))]
                Self::Get => Self::keeping_queries(into),
                #[cfg(all(feature = "query", feature = "queryable", feature = "get-to-peer"))]
                Self::GetToB => Self::keeping_queries(into),
            };
            client
                .declare_entity_on_wire(KEPT, WireKey::literal(), None, order)
                .expect("the client declares");
        }

        /// A subscriber that keeps the payload of each sample it is handed into `into`.
        fn keeping_samples(into: Kept) -> wz_capi_port::ListenerAsk<wz_capi_port::OrderCallback> {
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .push((sample.payload.to_vec(), sample.payload_shared_owned()));
                }),
            )
        }

        /// A queryable that keeps the value of each query it is handed into `into`.
        #[cfg(all(feature = "query", feature = "queryable"))]
        fn keeping_queries(into: Kept) -> wz_capi_port::ListenerAsk<wz_capi_port::OrderCallback> {
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                wz_capi_port::QueryableSink::shared(
                    move |query: &wz_session_core::query_sink::QueryRef<'_>,
                          _,
                          _queryable: wz_capi_port::QblId| {
                        into.lock().push((
                            query.payload.unwrap_or_default().to_vec(),
                            query.payload_shared.cloned(),
                        ));
                    },
                ),
            )
        }

        /// Send `buffer` from `from` on [`SENT`], to the other nodes alone.
        fn send(self, from: &HandedSession, buffer: wz_session_core::extshm::ShmSendHandle) {
            match self {
                Self::Put => {
                    let remote = PublishOptions::put().with_locality(Locality::Remote);
                    from.publish_shm_on_wire_all(SENT, &WireKey::literal(), buffer, &remote)
                        .expect("the node puts the buffer");
                }
                #[cfg(feature = "publish-target")]
                Self::PutToB => {
                    let to_b = PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_target_peer(wz_session_core::session_zid::SessionZid::from([B; 4]));
                    from.publish_shm_on_wire_all(SENT, &WireKey::literal(), buffer, &to_b)
                        .expect("the node puts the buffer to B");
                }
                #[cfg(all(feature = "query", feature = "queryable"))]
                Self::Get => Self::ask(from, QueryOptions::get(), buffer),
                #[cfg(all(feature = "query", feature = "queryable", feature = "get-to-peer"))]
                Self::GetToB => {
                    Self::ask(from, QueryOptions::get().with_target_peer([B; 4]), buffer)
                }
            }
        }

        /// Ask from `from` on [`SENT`] with `opts`, of the other nodes alone, with `buffer` for
        /// the value; its replies are not read.
        #[cfg(all(feature = "query", feature = "queryable"))]
        fn ask(
            from: &HandedSession,
            opts: QueryOptions,
            buffer: wz_session_core::extshm::ShmSendHandle,
        ) {
            let opts = opts
                .with_allowed_destination(Locality::Remote)
                .with_timeout_ms(60_000);
            from.get_shm_on_wire(
                SENT,
                &WireKey::literal(),
                &opts.ask(),
                buffer,
                None,
                wz_capi_port::ReplyCallback::shared(
                    |_: &wz_session_core::reply_sink::ReplyRef<'_>| {},
                ),
            )
            .expect("the node asks with the buffer");
        }
    }

    /// The hub, offering shared memory, and B, which offers it when `b_offers`, and C, which does
    /// not, each dialling it in the world `sim`, once the router holds both faces.
    fn hub_with_b_and_c(sim: &Sim, b_offers: bool) -> [HandedSession; 3] {
        let (hub, hub_at) = handed_hub(sim, sim.open_ip_on(hub_host(), offering(hub_config())));
        let at_b = client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(B),
                ..asks
            })
            .dial(vec![hub_at.clone()]);
        let b = sim.open_handed(host(3), if b_offers { offering(at_b) } else { at_b });
        let c = client(sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        [hub, b, c]
    }

    /// A buffer of the host's holding [`IN_BUFFER`].
    fn in_buffer() -> Arc<IssuedBuffer> {
        buffer_of(IN_BUFFER)
    }

    /// A buffer of the host's holding `bytes`.
    fn buffer_of(bytes: &[u8]) -> Arc<IssuedBuffer> {
        let mut issued = IssuedBuffer::alloc(bytes.len()).expect("the host gives a buffer");
        issued.write(bytes);
        Arc::new(issued)
    }

    /// Puts of the hub's own whose payloads are buffers of shared memory, longer than a batch and
    /// sent to wait for room, reach C, which reads none, whole and in order though its link has no
    /// room until some time into them: such a put waits as one of plain bytes does
    /// (`super::the_nodes_own_blocking_puts_wait_for_a_face_with_no_room`). The CONTROL is that the
    /// clock reached the time C's room came back at. Turned red by a put of a buffer sent with the
    /// router's tables read, which asks its link for room once.
    #[test]
    fn the_nodes_own_blocking_puts_of_a_buffer_wait_for_a_face_with_no_room() {
        use wz_runtime_coop::ClockSource as _;

        // Well within a put's wait and a link's lease.
        const ROOM_AFTER_US: u64 = 10_000;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) =
                handed_hub(&sim, sim.open_ip_on(hub_host(), offering(short_lanes())));
            let c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold C", || hub.faces_up() == 1);
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            let at_c = hearing(&c, SENT);
            sim.turns_to_rest();
            let hub_addr: SocketAddr = hub_at
                .trim_start_matches("tcp/")
                .parse()
                .expect("the hub's endpoint names its address");
            let to_c = sim
                .dialled_from(host(4), hub_addr)
                .expect("CONTROL: C dialled the hub");
            sim.withhold_room(to_c);
            sim.room_again_at(to_c, sim.clock().now_us().saturating_add(ROOM_AFTER_US));
            let blocking = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block);
            for n in 0..LONG_PUTS {
                let buffer = buffer_of(&long_payload(n)).send_handle();
                hub.publish_shm_on_wire_all(SENT, &WireKey::literal(), buffer, &blocking)
                    .unwrap_or_else(|why| panic!("put {n} of a buffer: {why:?}"));
            }
            assert_eq!(
                sim.rooms_on_the_clock(),
                0,
                "CONTROL: a put waited for C's room"
            );
            sim.turns_until("C to hear every long put", || {
                at_c.lock().len() == LONG_PUTS
            });
            assert!(
                (0..LONG_PUTS).all(|n| at_c.lock()[n] == long_payload(n)),
                "C hears each put whole, in order"
            );
        });
    }

    /// What B and C kept into `kept` once the world of `sim` rests, and whether the owner of
    /// `issued` held it alone meanwhile; `kept` is emptied after, which lets go of what they
    /// kept.
    fn read_routed(sim: &Sim, kept: &[Kept; 2], issued: &IssuedBuffer) -> Routed {
        sim.turns_to_rest();
        let heard = |kept: &Kept| -> Vec<Vec<u8>> {
            kept.lock().iter().map(|(bytes, _)| bytes.clone()).collect()
        };
        let routed = Routed {
            heard: [heard(&kept[0]), heard(&kept[1])],
            alone: issued.is_unique(),
        };
        for kept in kept {
            kept.lock().clear();
        }
        routed
    }

    /// The hub, offering shared memory, holding B, which offers it when `b_offers`, and C, which
    /// does not, in the world of `seed`; the hub then sends a buffer holding [`IN_BUFFER`] once as
    /// `sends` says, until B was handed it and the world rests.
    fn route_buffer(seed: u64, b_offers: bool, sends: Sends) -> Routed {
        let sim = Sim::new(seed);
        let [hub, b, c] = hub_with_b_and_c(&sim, b_offers);
        let kept: [Kept; 2] = Default::default();
        sends.receive(&b, &kept[0]);
        sends.receive(&c, &kept[1]);
        let issued = in_buffer();
        // The router holds what each client declared before the buffer is sent.
        sim.turns_to_rest();
        sends.send(&hub, issued.send_handle());
        sim.turns_until("B to be handed the buffer", || !kept[0].lock().is_empty());
        read_routed(&sim, &kept, &issued)
    }

    /// A queryable of `session` on [`KEPT`] answering each query with `buffer` under [`SENT`].
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn answering_with(session: &HandedSession, buffer: wz_session_core::extshm::ShmSendHandle) {
        use wz_session_core::query_sink::{AnswerParts, ReplyMeta};

        session
            .declare_entity_on_wire(
                KEPT,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    crate::tests::answering(session.holder(), move |_query, out| {
                        let meta = ReplyMeta::new().with_shared(Some(&buffer));
                        out.send(AnswerParts::keyed_meta(SENT, IN_BUFFER, meta))
                            .expect("a reply under the query's key");
                    }),
                ),
            )
            .expect("the session declares");
    }

    /// A get of `asker` on [`SENT`], of the other nodes alone, keeping each Put reply's payload
    /// and the storage it lies in into `kept`.
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn asking_into(asker: &HandedSession, kept: &Kept) {
        use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

        let into = kept.clone();
        asker
            .issue_get(
                &wz_capi_port::GetOrder::plain(
                    SENT,
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(
                        QueryOptions::get()
                            .with_allowed_destination(Locality::Remote)
                            .with_timeout_ms(60_000)
                            .ask(),
                    ),
                ),
                None,
                wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    if reply.kind == ReplyKind::Put {
                        into.lock()
                            .push((reply.payload.to_vec(), reply.payload_shared.cloned()));
                    }
                }),
            )
            .expect("the session asks");
    }

    /// The hub, offering shared memory, holding B, which offers it when `b_offers`, and C, which
    /// does not, in the world of `seed`, the hub's queryable on [`KEPT`] answering each query with
    /// a buffer holding [`IN_BUFFER`]; B and C each ask on [`SENT`] once, until each was handed
    /// its reply and the world rests.
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn answer_with_buffer(seed: u64, b_offers: bool) -> Routed {
        let sim = Sim::new(seed);
        let [hub, b, c] = hub_with_b_and_c(&sim, b_offers);
        let issued = in_buffer();
        answering_with(&hub, issued.send_handle());
        // The router hosts the queryable and each client holds it before they ask.
        sim.turns_to_rest();
        let kept: [Kept; 2] = Default::default();
        asking_into(&b, &kept[0]);
        asking_into(&c, &kept[1]);
        sim.turns_until("B and C to be handed the reply", || {
            kept.iter().all(|kept| !kept.lock().is_empty())
        });
        read_routed(&sim, &kept, &issued)
    }

    /// The routing session's put of a buffer of shared memory reaches B, whose face negotiated
    /// shared memory, as the buffer's descriptor (while B keeps what it was handed the owner does
    /// not hold the buffer alone), and C, whose face did not, as its bytes. The CONTROL, run first,
    /// is the same put while B offers none, which leaves the owner holding the buffer alone.
    /// Turned red by a put routed as its bytes (`FaceRouter::publish_shm_own` not taken in
    /// `Session::route_own_put`: the owner holds it alone), or a descriptor sent to C (C is
    /// handed nothing).
    #[test]
    #[cfg_attr(
        feature = "c-library-form",
        ignore = "the C library's form receives only what it lends"
    )]
    fn the_routing_sessions_buffer_put_goes_to_each_face_as_that_face_negotiated() {
        assert_eq!(
            route_buffer(SEEDS[0], false, Sends::Put),
            Routed::handed(true, true),
            "CONTROL: B offers no shared memory"
        );
        each_seed(|seed| {
            assert_eq!(
                route_buffer(seed, true, Sends::Put),
                Routed::handed(true, false)
            );
        });
    }

    /// The routing session's put of a buffer of shared memory, addressed to B alone, reaches B as
    /// the buffer's descriptor, B's face having negotiated shared memory, and C not at all. The
    /// CONTROL, run first, is the same put while B offers none, which B is handed as the bytes.
    /// Turned red by an addressed buffer put routed as its bytes (`FaceRouter::publish_shm_own`
    /// not taken in `Session::route_own_put`: the owner holds the buffer alone), or routed by
    /// its key (C is handed it too).
    #[cfg(feature = "publish-target")]
    #[test]
    #[cfg_attr(
        feature = "c-library-form",
        ignore = "the C library's form receives only what it lends"
    )]
    fn the_routing_sessions_buffer_put_addressed_to_one_node_goes_as_its_face_negotiated() {
        assert_eq!(
            route_buffer(SEEDS[0], false, Sends::PutToB),
            Routed::handed(false, true),
            "CONTROL: B offers no shared memory"
        );
        each_seed(|seed| {
            assert_eq!(
                route_buffer(seed, true, Sends::PutToB),
                Routed::handed(false, false)
            );
        });
    }

    /// The routing session's get whose value is a buffer of shared memory reaches a queryable of
    /// B, whose face negotiated shared memory, with the buffer's descriptor for its value, and one
    /// of C, whose face did not, with its bytes. The CONTROL, run first, is the same get while B
    /// offers none. Turned red by a value routed as its bytes (`FaceRouter::get_shm_own` not
    /// taken in `Session::route_get`: the owner holds the buffer alone), or a query that
    /// carries the value twice (the chain refuses it: nobody is asked).
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        feature = "c-library-form",
        ignore = "the C library's form receives only what it lends"
    )]
    fn the_routing_sessions_get_with_a_buffer_goes_to_each_face_as_that_face_negotiated() {
        assert_eq!(
            route_buffer(SEEDS[0], false, Sends::Get),
            Routed::handed(true, true),
            "CONTROL: B offers no shared memory"
        );
        each_seed(|seed| {
            assert_eq!(
                route_buffer(seed, true, Sends::Get),
                Routed::handed(true, false)
            );
        });
    }

    /// The routing session's get whose value is a buffer of shared memory, addressed to B alone,
    /// reaches B's queryable with the buffer's descriptor for its value, and C's not at all. The
    /// CONTROL, run first, is the same get while B offers none, which B is handed as the bytes.
    /// Turned red by an addressed get routed as its bytes (`FaceRouter::get_shm_own` not
    /// taken in `Session::route_get`: the owner holds the buffer alone), or routed as any other
    /// get with a buffer (C is handed it too).
    #[cfg(all(feature = "query", feature = "queryable", feature = "get-to-peer"))]
    #[test]
    #[cfg_attr(
        feature = "c-library-form",
        ignore = "the C library's form receives only what it lends"
    )]
    fn the_routing_sessions_get_with_a_buffer_addressed_to_one_node_goes_as_its_face_negotiated() {
        assert_eq!(
            route_buffer(SEEDS[0], false, Sends::GetToB),
            Routed::handed(false, true),
            "CONTROL: B offers no shared memory"
        );
        each_seed(|seed| {
            assert_eq!(
                route_buffer(seed, true, Sends::GetToB),
                Routed::handed(false, false)
            );
        });
    }

    /// The hub, offering shared memory, and B, which offers it when `b_offers`, in the world of
    /// `seed`; B then sends the hub a buffer holding [`IN_BUFFER`] once as `sends` says, which the
    /// hub's own subscriber or queryable on [`KEPT`], hosted by its router, keeps. What the hub
    /// was handed once the world rests, and whether B held its buffer alone meanwhile.
    fn hub_handed(seed: u64, b_offers: bool, sends: Sends) -> (Vec<Vec<u8>>, bool) {
        let sim = Sim::new(seed);
        let [hub, b, _c] = hub_with_b_and_c(&sim, b_offers);
        let kept: [Kept; 2] = Default::default();
        sends.receive(&hub, &kept[0]);
        let issued = in_buffer();
        // B holds what the hub declared before the buffer is sent.
        sim.turns_to_rest();
        sends.send(&b, issued.send_handle());
        sim.turns_until("the hub to be handed the buffer", || {
            !kept[0].lock().is_empty()
        });
        let Routed {
            heard: [at_hub, _],
            alone,
        } = read_routed(&sim, &kept, &issued);
        (at_hub, alone)
    }

    /// A buffer of shared memory the router reads off a face is acknowledged to that face's peer,
    /// one slice of it for each message that named it, whichever message that is: B, whose link is
    /// owed the slice as it sends, is owed nothing once the world rests, and so lets go of what it
    /// kept for the hub. A routing node's records reach the router alone, so what acknowledges them
    /// is the link's own handoff (`SessionLinkActions::acknowledge_shm_slice`). The CONTROL is the
    /// count before the hub reads. Turned red by a face's tables that take the handoff out of the
    /// link (`registry::ShmStamp`), where a slice the router reads is acknowledged by nobody.
    #[test]
    fn a_buffer_the_router_reads_is_acknowledged_to_the_face_it_came_from() {
        fn owed_after(seed: u64, sends: Sends) {
            let sim = Sim::new(seed);
            let [hub, b, c] = hub_with_b_and_c(&sim, true);
            let kept: [Kept; 2] = Default::default();
            sends.receive(&hub, &kept[0]);
            sends.receive(&c, &kept[1]);
            let issued = in_buffer();
            // B holds what the hub declared before the buffer is sent.
            sim.turns_to_rest();
            assert_eq!(b.links_owed_shm(), [0], "nothing sent yet");
            sends.send(&b, issued.send_handle());
            assert_eq!(b.links_owed_shm(), [1], "CONTROL: counted as it is sent");
            sim.turns_until("the hub to be handed the buffer", || {
                !kept[0].lock().is_empty()
            });
            sim.turns_to_rest();
            assert_eq!(b.links_owed_shm(), [0], "acknowledged by the hub's router");
        }
        each_seed(|seed| {
            owed_after(seed, Sends::Put);
            #[cfg(all(feature = "query", feature = "queryable"))]
            owed_after(seed, Sends::Get);
        });
    }

    /// The same for a reply: B's queryable answers the routing session's get with a buffer, and
    /// once the reply was handed out B is owed nothing for it. Turned red by the same taking of the
    /// link's handoff.
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_reply_with_a_buffer_the_router_reads_is_acknowledged_to_the_face_it_came_from() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let [hub, b, _c] = hub_with_b_and_c(&sim, true);
            let issued = in_buffer();
            answering_with(&b, issued.send_handle());
            sim.turns_to_rest();
            let kept: Kept = Arc::default();
            asking_into(&hub, &kept);
            sim.turns_until("the hub to be handed the reply", || !kept.lock().is_empty());
            sim.turns_to_rest();
            assert!(
                !issued.is_unique(),
                "CONTROL: the hub was handed the buffer"
            );
            assert_eq!(b.links_owed_shm(), [0], "acknowledged by the hub's router");
        });
    }

    /// A face's put of a buffer of shared memory reaches the routing session's own subscriber,
    /// which the router hosts, as the buffer: read through the session's reader where the face
    /// negotiated shared memory, so while the subscriber keeps what it was handed B does not hold
    /// its buffer alone. The CONTROL, run first, is the same put while B offers none, which the
    /// hub is handed as the bytes, B holding its buffer alone. Turned red by a router given no
    /// reader for the session (`Session::reading_shared_memory`: the subscriber is handed
    /// nothing).
    #[test]
    fn a_faces_buffer_put_reaches_the_routing_sessions_subscriber_as_the_buffer() {
        assert_eq!(
            hub_handed(SEEDS[0], false, Sends::Put),
            (vec![IN_BUFFER.to_vec()], true),
            "CONTROL: B offers no shared memory"
        );
        each_seed(|seed| {
            assert_eq!(
                hub_handed(seed, true, Sends::Put),
                (vec![IN_BUFFER.to_vec()], false)
            );
        });
    }

    /// A face's get whose value is a buffer of shared memory reaches the routing session's own
    /// queryable, which the router hosts, with the buffer for its value: while the queryable
    /// keeps what it was handed B does not hold its buffer alone. The CONTROL, run first, is the
    /// same get while B offers none, whose value the hub is handed as the bytes. Turned red by a
    /// router given no reader for the session (the query is handed to nobody), or a routed query
    /// that copies the buffer the router lent (`RoutedQuery::of` passing over
    /// `QueryRef::payload_shared`: B holds its buffer alone).
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_faces_get_with_a_buffer_reaches_the_routing_sessions_queryable_as_the_buffer() {
        assert_eq!(
            hub_handed(SEEDS[0], false, Sends::Get),
            (vec![IN_BUFFER.to_vec()], true),
            "CONTROL: B offers no shared memory"
        );
        each_seed(|seed| {
            assert_eq!(
                hub_handed(seed, true, Sends::Get),
                (vec![IN_BUFFER.to_vec()], false)
            );
        });
    }

    /// The routing session's queryable answering with a buffer of shared memory: the router sends
    /// the reply to the face that asked, to B, whose face negotiated shared memory, as the
    /// buffer's descriptor (while B keeps what it was handed the owner does not hold the buffer
    /// alone), and to C, whose face did not, as its bytes. The CONTROL, run first, is the same
    /// answer while B offers none, which leaves the owner holding the buffer alone. Turned red by
    /// a routed reply staged as its bytes (`QueryResponder` copying `PartsBody::Shared`), or a
    /// descriptor sent to a face that reads none (C is handed nothing).
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        feature = "c-library-form",
        ignore = "the C library's form receives only what it lends"
    )]
    fn the_routing_sessions_reply_with_a_buffer_goes_to_each_face_as_that_face_negotiated() {
        assert_eq!(
            answer_with_buffer(SEEDS[0], false),
            Routed::handed(true, true),
            "CONTROL: B offers no shared memory"
        );
        each_seed(|seed| {
            assert_eq!(answer_with_buffer(seed, true), Routed::handed(true, false));
        });
    }

    /// A reply B's queryable makes with a buffer of shared memory to the routing session's get is
    /// handed to the get as the buffer: read through the session's reader where B's face
    /// negotiated shared memory, so while the get's callback keeps what it was handed B does not
    /// hold its buffer alone. The CONTROL, run first, is the same reply while B offers none, which
    /// the get is handed as the bytes, B holding its buffer alone. Turned red by a routed reply
    /// the router hands the session's local face as its bytes (the get keeps a copy: B holds its
    /// buffer alone), or one it hands nobody (the get is handed nothing).
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_faces_reply_with_a_buffer_reaches_the_routing_sessions_get_as_the_buffer() {
        /// The hub's get of B's queryable answering with a buffer, in the world of `seed`: what
        /// the get was handed once the world rests, and whether B held its buffer alone meanwhile.
        fn hub_asks(seed: u64, b_offers: bool) -> (Vec<Vec<u8>>, bool) {
            let sim = Sim::new(seed);
            let [hub, b, _c] = hub_with_b_and_c(&sim, b_offers);
            let issued = in_buffer();
            answering_with(&b, issued.send_handle());
            // The router holds B's queryable before the hub asks.
            sim.turns_to_rest();
            let kept: [Kept; 2] = Default::default();
            asking_into(&hub, &kept[0]);
            sim.turns_until("the hub's get to be handed the reply", || {
                !kept[0].lock().is_empty()
            });
            let Routed {
                heard: [at_hub, _],
                alone,
            } = read_routed(&sim, &kept, &issued);
            (at_hub, alone)
        }

        assert_eq!(
            hub_asks(SEEDS[0], false),
            (vec![IN_BUFFER.to_vec()], true),
            "CONTROL: B offers no shared memory"
        );
        each_seed(|seed| {
            assert_eq!(hub_asks(seed, true), (vec![IN_BUFFER.to_vec()], false));
        });
    }

    /// What a call told of the payload it was handed: whether it is the last that reads it, and
    /// whether nothing else in the process holds it.
    type Told = Arc<Mutex<Vec<(bool, bool)>>>;

    /// A reply with a buffer of shared memory the router hands the routing session's own get is told
    /// in the last call that reads it, and nothing else of the session holds it, so the get's callback
    /// holds the buffer alone, as upstream's does: one handed as it comes, and one kept until its get
    /// ends (`ConsolidationMode::Latest`). Turned red by a routed reply that says nothing of its call.
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_routed_reply_with_a_buffer_is_told_in_its_last_call() {
        use wz_session_core::query_mode::ConsolidationMode;
        use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

        for mode in [ConsolidationMode::None, ConsolidationMode::Latest] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let [hub, b, _c] = hub_with_b_and_c(&sim, true);
                answering_with(&b, in_buffer().send_handle());
                sim.turns_to_rest();
                let told = Told::default();
                let into = told.clone();
                hub.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        SENT,
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(
                            QueryOptions::get()
                                .with_allowed_destination(Locality::Remote)
                                .with_consolidation(mode)
                                .with_timeout_ms(60_000)
                                .ask(),
                        ),
                    ),
                    None,
                    wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                        if reply.kind == ReplyKind::Put {
                            let alone = reply.payload_shared.is_some_and(RxBytes::is_sole);
                            into.lock().push((reply.last_call, alone));
                        }
                    }),
                )
                .expect("the hub asks");
                sim.turns_until("the hub's get to be handed the reply", || {
                    !told.lock().is_empty()
                });
                assert_eq!(*told.lock(), [(true, true)], "{mode:?}");
            });
        }
    }

    /// A put of a buffer of shared memory the router hands two subscribers of the routing session is
    /// told each in the last call that reads that subscriber's sample, and the second, called once the
    /// first's sample is let go of, holds the buffer alone. The CONTROL is the first, which the
    /// second's sample shares it with. Turned red by a routed sample that says nothing of its call.
    #[test]
    fn a_routed_put_of_a_buffer_is_told_in_its_last_call() {
        use wz_session_core::sink::LastCall;

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let [hub, b, _c] = hub_with_b_and_c(&sim, true);
            let told = Told::default();
            for _ in 0..2 {
                let into = told.clone();
                hub.declare_entity_on_wire(
                    KEPT,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            let alone = sample.payload_shared.is_some_and(RxBytes::is_sole);
                            into.lock().push((sample.last_call == LastCall::Now, alone));
                        }),
                    ),
                )
                .expect("the hub declares");
            }
            sim.turns_to_rest();
            Sends::Put.send(&b, in_buffer().send_handle());
            sim.turns_until("both subscribers to be handed the buffer", || {
                told.lock().len() == 2
            });
            assert_eq!(
                *told.lock(),
                [(true, false), (true, true)],
                "the second holds it alone; CONTROL: the first does not"
            );
        });
    }

    /// A get whose value is a buffer of shared memory, asked for an owner
    /// (`ReplyCallback::asked_for`) of a queryable that keeps the query, is ended by the owner's
    /// `cancel_gets_of` while the query is still kept, whether the routing session asks B's
    /// queryable through its router or B asks the routing session's own, which the router hosts:
    /// the get's callback is let go of by the time the cancel returns. The CONTROL is the get
    /// standing while its query is kept. Turned red by a get with a buffer whose row keeps no
    /// owner of its callback, which the cancel does not find: the get stands until its timeout.
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    #[cfg_attr(
        feature = "c-library-form",
        ignore = "the C library's form receives only what it lends"
    )]
    fn a_get_with_a_buffer_is_ended_by_its_owner_whichever_side_asks() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use wz_capi_port::QueryRow;

        /// The get's callback, counted while it lives.
        struct Live(Arc<AtomicUsize>);

        impl Drop for Live {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }

        /// A queryable of `session` on [`KEPT`] that keeps each query it is handed past its call
        /// and answers nothing: the rows of the queries it kept.
        fn keeping(session: &HandedSession) -> Arc<Mutex<Vec<QueryRow>>> {
            let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
            let slot = kept.clone();
            let reach = crate::EngineHold::downgrade(session.holder());
            session
                .declare_entity_on_wire(
                    KEPT,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        wz_capi_port::QueryableSink::shared(move |_query, row, _queryable| {
                            let engine = reach.upgrade().expect("the session answering its query");
                            if let Some(row) =
                                engine.keep_query(row).expect("room to keep the query")
                            {
                                slot.lock().push(row);
                            }
                        }),
                    ),
                )
                .expect("the session declares");
            kept
        }

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let [hub, b, _c] = hub_with_b_and_c(&sim, true);
            let at_hub = keeping(&hub);
            let at_b = keeping(&b);
            // Each side holds the other's queryable before either asks.
            sim.turns_to_rest();
            let issued = in_buffer();
            for (asker, keeper, kept, who) in [
                (&hub, &b, &at_b, "the routing session"),
                (&b, &hub, &at_hub, "B"),
            ] {
                let place = Box::new(0_u8);
                let owner = wz_capi_port::GetsOwner::of_place(&*place);
                let live = Arc::new(AtomicUsize::new(1));
                let alive = Live(Arc::clone(&live));
                let opts = QueryOptions::get()
                    .with_allowed_destination(Locality::Remote)
                    .with_timeout_ms(60_000);
                asker
                    .get_shm_on_wire(
                        SENT,
                        &WireKey::literal(),
                        &wz_session_core::query_parts::QueryAsk {
                            owner: Some(owner),
                            ..opts.ask()
                        },
                        issued.send_handle(),
                        None,
                        wz_capi_port::ReplyCallback::shared(
                            move |_: &wz_session_core::reply_sink::ReplyRef<'_>| {
                                let _ = &alive;
                            },
                        ),
                    )
                    .unwrap_or_else(|refused| panic!("{who} asks with the buffer: {refused:?}"));
                sim.turns_until("the query to be kept", || !kept.lock().is_empty());
                assert_eq!(
                    live.load(Ordering::SeqCst),
                    1,
                    "CONTROL: {who}: the kept query holds the get open"
                );
                wz_capi_port::SessionApi::cancel_gets_of(&**asker, owner, true);
                assert_eq!(
                    live.load(Ordering::SeqCst),
                    0,
                    "{who}: the cancel returns once the get's callback was let go of"
                );
                assert!(!kept.lock().is_empty(), "{who}: the query is still kept");
                let rows: Vec<QueryRow> = kept.lock().drain(..).collect();
                for row in rows {
                    keeper.release_query(row);
                }
                sim.turns_to_rest();
            }
        });
    }
}

/// The traffic policy of a node (`CoopConfig::traffic_policy` beside `CoopConfig::node`) is its
/// router's: what a face reads is judged by the policy's ingress rules before the router routes
/// it, and what the router sends on a face by its egress rules, as the tokio engine's node installs
/// the policy on its forwarder. A node hub routes B's two puts, on a key a rule names and on one no
/// rule names, to C and D.
#[cfg(feature = "interceptors")]
mod node_traffic_policy {
    use super::*;

    use wz_router_core::interceptor::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig, Permission,
        SubjectSelector, Zid,
    };

    /// The key a rule names.
    const SECRET: &str = "lab/secret/a";

    /// The key no rule names, put after [`SECRET`].
    const OPEN: &str = "lab/open/a";

    /// The node C is, which a rule may name.
    const C: u8 = 0xc3;

    /// A peer's zid as its Init carries it (`config_zid`): four bytes of `byte`.
    fn zid(byte: u8) -> Zid {
        Zid::try_from(vec![byte; 4]).expect("a zid")
    }

    /// A policy that allows what no rule names and denies, in the direction `flow`, a put on a
    /// key under `lab/secret/` of a face whose peer `subject` selects.
    fn denying_secret_puts(subject: SubjectSelector, flow: AclFlow) -> InterceptorConfig {
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject,
                key_exprs: vec!["lab/secret/**".to_owned()],
                messages: vec![AclMessage::Put],
                flow,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        }))
    }

    /// What C and D heard, C's first, of B's put on [`SECRET`] and then on [`OPEN`] through a
    /// node hub under `policy`: read once both heard the second, which each link carries after
    /// the first, and the world rested.
    fn heard_through_node(seed: u64, policy: Option<InterceptorConfig>) -> [Vec<Vec<u8>>; 2] {
        let sim = Sim::new(seed);
        let node = node_config().with(|config| CoopConfig {
            traffic_policy: policy,
            ..config
        });
        let (hub, hub_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node));
        let b = client(&sim, 3, 0xb2, &hub_at);
        let c = client(&sim, 4, C, &hub_at);
        let d = client(&sim, 5, 0xd4, &hub_at);
        sim.turns_until("the hub to hold B, C and D", || hub.faces_up() == 3);
        let at_c = hearing(&c, "lab/**");
        let at_d = hearing(&d, "lab/**");
        sim.turns_to_rest();
        put(&b, SECRET, b"secret");
        put(&b, OPEN, b"open");
        sim.turns_until("C and D to hear the put on the open key", || {
            [&at_c, &at_d]
                .iter()
                .all(|at| heard(at).iter().any(|got| got == b"open"))
        });
        sim.turns_to_rest();
        [heard(&at_c), heard(&at_d)]
    }

    /// A put a face reads on a key the node's ingress rules deny is routed to no face, and the put
    /// after it, on a key no rule names, is routed to both. The CONTROL is the same pair through a
    /// node that states no policy, which C and D both hear. Turned red by a router given no policy
    /// (`Session::router_of`): the face's records reach the router and not the session's
    /// receive, so nothing else judges them.
    #[test]
    fn a_put_the_nodes_ingress_rules_deny_is_routed_to_no_face() {
        each_seed(|seed| {
            let both = vec![b"secret".to_vec(), b"open".to_vec()];
            assert_eq!(
                heard_through_node(seed, None),
                [both.clone(), both],
                "CONTROL: no policy"
            );
            let open = vec![b"open".to_vec()];
            assert_eq!(
                heard_through_node(
                    seed,
                    Some(denying_secret_puts(SubjectSelector::Any, AclFlow::Ingress))
                ),
                [open.clone(), open]
            );
        });
    }

    /// A put the router sends on a face whose peer the node's egress rules deny it to leaves
    /// nothing on that face and reaches the other: a deny naming C keeps B's put on the named key
    /// from C alone, and the put after it reaches both. Turned red by a router given no policy
    /// (`Session::router_of`), since a node's links give the router's sends no gate of their
    /// own (`CoopConfig::link_traffic_policy`): C hears the named key.
    #[test]
    fn a_put_the_nodes_egress_rules_deny_to_one_face_reaches_the_other_alone() {
        each_seed(|seed| {
            assert_eq!(
                heard_through_node(
                    seed,
                    Some(denying_secret_puts(
                        SubjectSelector::Zid(zid(C)),
                        AclFlow::Egress
                    ))
                ),
                [
                    vec![b"open".to_vec()],
                    vec![b"secret".to_vec(), b"open".to_vec()]
                ]
            );
        });
    }
}

/// A node opens under every key-wire form, the session's or one endpoint's, with the dictionary
/// or without: its router reads a peer's id of the dictionary its face's link holds and names
/// each key it sends a face as that face's link names keys. The CONTROL is the node with neither.
/// Turned red by an open that refuses a node any form or the dictionary (`Session::assemble`).
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_node_opens_under_every_key_wire_form() {
    use crate::OpenKeyIds;
    use wz_session_core::policy::{KeyWireForm, SessionPolicy};
    use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};

    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let dictionary = || KeyIds::new([(40, "lab/rig")]).expect("a valid dictionary");
    let opens = |form: KeyWireForm, key_ids: OpenKeyIds| {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_key_wire_form(form)
            .expect("a host build allows every value of the key-wire form");
        sim.open_ip_keyed(hub_host(), node_config(), policy, key_ids)
            .is_ok()
    };
    let shared = || OpenKeyIds::shared(dictionary());
    assert!(
        opens(KeyWireForm::Declared, OpenKeyIds::none()),
        "CONTROL: the node with neither opens"
    );
    assert!(
        opens(KeyWireForm::Declared, shared()),
        "a dictionary under `declared`"
    );
    assert!(
        opens(KeyWireForm::Literal, OpenKeyIds::none()),
        "the literal form"
    );
    assert!(
        opens(KeyWireForm::Literal, shared()),
        "a dictionary under the literal form"
    );
    assert!(
        opens(KeyWireForm::Shared, shared()),
        "the session's `shared`"
    );
    // A router declares no key expression, so `on-use` names every key it sends whole, as
    // `literal` does.
    #[cfg(feature = "keyexpr-declare-on-use")]
    assert!(
        opens(KeyWireForm::OnUse, OpenKeyIds::none()),
        "the `on-use` form"
    );
    assert!(
        opens(
            KeyWireForm::Declared,
            OpenKeyIds::new(KeyIdsAtOpen {
                holders: Default::default(),
                ids: Some(dictionary()),
                links: vec![("tcp/10.0.0.9:7447".to_owned(), KeyWireForm::Shared)],
            }),
        ),
        "`shared` stated for one endpoint"
    );
}

/// A node's router reads a peer's id of the dictionary its face's link holds, on a face it took
/// and on a face it dialled: the link's key ids are installed as the link is made, before the
/// router holds its face (`LinkMaking::tell_made`, then `Session::route_faces`), and the
/// router reads them as the face registers. The node is of role peer, since a session under
/// `shared` names keys by the dictionary to no router.
#[cfg(feature = "shared-key-ids")]
mod node_shared_key_ids {
    use super::*;
    use crate::OpenKeyIds;
    use wz_session_core::policy::{KeyWireForm, SessionPolicy};
    use wz_session_core::shared_key_ids::KeyIds;

    /// The dictionary every session of these worlds that holds one holds.
    fn dictionary() -> KeyIds {
        KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("a valid dictionary")
    }

    fn policy_of(form: KeyWireForm) -> SessionPolicy {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_key_wire_form(form)
            .expect("a host build allows every value of the key-wire form");
        policy
    }

    fn key_ids(held: bool) -> OpenKeyIds {
        if held {
            OpenKeyIds::shared(dictionary())
        } else {
            OpenKeyIds::none()
        }
    }

    /// A node of role peer on [`hub_host`] under `declared`, dialling `endpoints`, holding the
    /// dictionary when `held`, with the endpoint it listens on.
    fn peer_node(sim: &Sim, held: bool, endpoints: Vec<String>) -> (HandedSession, String) {
        peer_node_under(sim, KeyWireForm::Declared, held, endpoints)
    }

    /// [`peer_node`] under `form`.
    fn peer_node_under(
        sim: &Sim,
        form: KeyWireForm,
        held: bool,
        endpoints: Vec<String>,
    ) -> (HandedSession, String) {
        let engine = sim
            .open_ip_keyed(
                hub_host(),
                node_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .dial(endpoints),
                policy_of(form),
                key_ids(held),
            )
            .expect("a node opens under every form, with or without the dictionary");
        handed_hub(sim, engine)
    }

    /// A client on `10.0.0.{last}`, the node `id`, dialling `hub` under `shared` with the
    /// dictionary.
    fn shared_client(sim: &Sim, last: u8, id: u8, hub: &str) -> HandedSession {
        sim.hand(
            sim.open_ip_keyed(
                host(last),
                client_config()
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(id),
                        ..asks
                    })
                    .dial(vec![hub.to_owned()]),
                policy_of(KeyWireForm::Shared),
                key_ids(true),
            )
            .expect("the client opens"),
        )
    }

    /// `from` puts on `lab/rig/alpha` by the dictionary's id, then on `lab/rig/gamma` by an id
    /// of it and the rest, then on `lab/mark` whole: the literal, on the same reliable link,
    /// is the mark that the two before it have arrived.
    fn put_by_ids(from: &IpEngine) {
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        from.publish_on_wire_all(
            "lab/rig/alpha",
            &WireKey::aliased(41, None),
            b"alpha",
            &remote,
        )
        .expect("a put the link carries");
        from.publish_on_wire_all(
            "lab/rig/gamma",
            &WireKey::aliased(40, Some("/gamma".to_owned())),
            b"gamma",
            &remote,
        )
        .expect("a put the link carries");
        from.publish_on_wire_all("lab/mark", &WireKey::literal(), b"mark", &remote)
            .expect("a put the link carries");
    }

    /// What the node's own subscriber and C's heard of B's puts by ids, through a node on a face
    /// it took from B, read once both heard the mark.
    fn heard_from_a_face_taken(seed: u64, held: bool) -> [Vec<Vec<u8>>; 2] {
        let sim = Sim::new(seed);
        let (node, node_at) = peer_node(&sim, held, Vec::new());
        let b = shared_client(&sim, 3, 0xb2, &node_at);
        let c = client(&sim, 4, 0xc3, &node_at);
        sim.turns_until("the node to hold B and C", || node.faces_up() == 2);
        let at_node = hearing(&node, "lab/**");
        let at_c = hearing(&c, "lab/**");
        sim.turns_to_rest();
        put_by_ids(&b);
        sim.turns_until("the node and C to hear the mark", || {
            [&at_node, &at_c]
                .iter()
                .all(|at| heard(at).iter().any(|got| got == b"mark"))
        });
        sim.turns_to_rest();
        [heard(&at_node), heard(&at_c)]
    }

    /// Turned red by a router that reads a face's ids in the peer's declarations alone
    /// (`RouterFaceState::key_spaces` without the dictionary), or a face registered before its
    /// link's key ids are installed (`FaceRuntime::new` reads none): the node and C hear the mark
    /// alone.
    #[test]
    fn a_put_by_shared_ids_on_a_face_the_node_took_is_routed_as_its_key() {
        each_seed(|seed| {
            let [at_node, at_c] = heard_from_a_face_taken(seed, true);
            let all = [b"alpha".to_vec(), b"gamma".to_vec(), b"mark".to_vec()];
            assert_eq!(at_node, all, "the node's own subscriber hears all three");
            assert_eq!(at_c, all, "C hears all three, routed to its face");
        });
    }

    /// The same world with a node that holds no dictionary, which B's `shared` vouches for: B
    /// declares it each entry before the put that names a key by it, so the node reads and routes all
    /// three. Turned red by an entry a silent peer is not told (`LinkKeys::owes_entry`): the node and
    /// C hear the mark alone.
    #[test]
    fn a_node_without_the_dictionary_is_told_the_entries_and_routes_the_puts_by_them() {
        each_seed(|seed| {
            let [at_node, at_c] = heard_from_a_face_taken(seed, false);
            let all = [b"alpha".to_vec(), b"gamma".to_vec(), b"mark".to_vec()];
            assert_eq!(at_node, all, "the node's own subscriber hears all three");
            assert_eq!(at_c, all, "C hears all three, routed to its face");
        });
    }

    /// A put by ids from a peer the node dialled: L listens under `shared` with the dictionary,
    /// the node dials it, and the node's own subscriber hears what L puts by ids. Turned red as
    /// the test of a face the node took is, on the dialled path.
    #[test]
    fn a_put_by_shared_ids_on_a_face_the_node_dialled_is_read_as_its_key() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let listener = sim
                .open_ip_keyed(
                    host(3),
                    client_config()
                        .with(|config| CoopConfig {
                            whatami: WhatAmI::Peer,
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xb2),
                            ..asks
                        })
                        .listen(vec![format!("tcp/{}:0", host(3))]),
                    policy_of(KeyWireForm::Shared),
                    key_ids(true),
                )
                .expect("the listener opens");
            let listener_at = crate::tests::listened(&listener)
                .pop()
                .expect("one port is bound");
            let listener = sim.hand(listener);
            let (node, _) = peer_node(&sim, true, vec![listener_at]);
            sim.turns_until("the node to hold its face to L", || node.faces_up() == 1);
            let at_node = hearing(&node, "lab/**");
            sim.turns_to_rest();
            put_by_ids(&listener);
            sim.turns_until("the node to hear the mark", || {
                heard(&at_node).iter().any(|got| got == b"mark")
            });
            sim.turns_to_rest();
            assert_eq!(
                heard(&at_node),
                [b"alpha".to_vec(), b"gamma".to_vec(), b"mark".to_vec()],
                "the node hears all three"
            );
        });
    }

    /// A number of its reliable messages that a peer left out may have declared a key of its own, so the
    /// node's router reads none of the peer's undeclared numbers in the dictionary from there on, as a
    /// session that routes nothing does. It reads them still where a number showed before the loss that
    /// the peer holds the dictionary, and where the link's form says so. The CONTROLs are the put with no
    /// number left out, and the literal put behind each. Turned red by a router that reads its face's link
    /// once alone (`FaceRead::event`), or that hears no number (`OnTables::hear_number`).
    #[test]
    fn a_number_a_peer_left_out_ends_what_the_router_reads_of_its_numbers() {
        use crate::tests::sim::STAND_IN_AT;
        use crate::tests::{CatchAll, Command, ROUTER_ZID};
        each_seed(|seed| {
            let mut wrong = Vec::new();
            for (form, shows, left_out, named) in [
                (KeyWireForm::Declared, false, false, true),
                (KeyWireForm::Declared, false, true, false),
                (KeyWireForm::Declared, true, true, true),
                (KeyWireForm::Shared, false, true, true),
            ] {
                let sim = Sim::new(seed);
                let role = WhatAmI::Peer;
                let peer =
                    sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, role, CatchAll::None);
                let dials = vec![format!("tcp/{STAND_IN_AT}")];
                let (node, _) = peer_node_under(&sim, form, true, dials);
                sim.turns_until("the node to hold its face", || node.faces_up() == 1);
                let at_node = hearing(&node, "lab/**");
                sim.turns_to_rest();
                let mut expected = Vec::new();
                if shows {
                    peer.send(Command::PushById(41, None, b"shows"));
                    expected.push(b"shows".to_vec());
                }
                if left_out {
                    peer.send(Command::SkipReliable);
                }
                if named {
                    expected.push(b"by a number".to_vec());
                }
                expected.push(b"mark".to_vec());
                peer.send(Command::PushById(41, None, b"by a number"));
                peer.push("lab/mark", b"mark");
                sim.turns_until("the node to hear the mark", || {
                    heard(&at_node).iter().any(|got| got == b"mark")
                });
                if heard(&at_node) != expected {
                    wrong.push((form, shows, left_out, heard(&at_node)));
                }
            }
            assert!(
                wrong.is_empty(),
                "the form, whether a number showed first, whether one was left out, what was heard: {wrong:?}"
            );
        });
    }

    /// A node of role peer under `form` with the dictionary, and B and C, clients under `shared`
    /// with it, dialling the node, once it holds both faces.
    fn node_with_b_and_c(sim: &Sim, form: KeyWireForm) -> [HandedSession; 3] {
        let (node, node_at) = peer_node_under(sim, form, true, Vec::new());
        let b = shared_client(sim, 3, 0xb2, &node_at);
        let c = shared_client(sim, 4, 0xc3, &node_at);
        sim.turns_until("the node to hold B and C", || node.faces_up() == 2);
        [node, b, c]
    }

    /// What the node's own subscriber heard of L's puts by ids on a face the node attached to L
    /// after its open, as its scouting and its gossip attach one to a node they find
    /// (`Session::attach_face`, `AddedFaces::dial_face`): L listens under `shared` with the
    /// dictionary, and the node holds the dictionary when `held`.
    fn heard_on_a_face_attached(seed: u64, held: bool) -> Vec<Vec<u8>> {
        let sim = Sim::new(seed);
        let listener = sim
            .open_ip_keyed(
                host(3),
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xb2),
                        ..asks
                    })
                    .listen(vec![format!("tcp/{}:0", host(3))]),
                policy_of(KeyWireForm::Shared),
                key_ids(true),
            )
            .expect("the listener opens");
        let listener_at = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound");
        let listener = sim.hand(listener);
        let (node, _) = peer_node(&sim, held, Vec::new());
        node.attach_face(&listener_at)
            .expect("the node attaches a face to L");
        sim.turns_until("the node to hold its face to L", || node.faces_up() == 1);
        let at_node = hearing(&node, "lab/**");
        sim.turns_to_rest();
        put_by_ids(&listener);
        sim.turns_until("the node to hear the mark", || {
            heard(&at_node).iter().any(|got| got == b"mark")
        });
        sim.turns_to_rest();
        heard(&at_node)
    }

    /// A put by ids from a peer the node attached a face to after its open, the path a node
    /// found by scouting or named by gossip is dialled on, is read as its key: the link of a
    /// face dialled apart from the config is given its key ids as it is made, before the router
    /// holds the face. Turned red by a link made on that path with no key ids
    /// (`LinkMaking::tell_made` not told a form for it, `SessionKeyIds::form_of`), or a
    /// router that registers the face before its link is made (`FaceRuntime::new` reads none):
    /// the node hears the mark alone.
    #[test]
    fn a_put_by_shared_ids_on_a_face_the_node_attached_is_read_as_its_key() {
        each_seed(|seed| {
            assert_eq!(
                heard_on_a_face_attached(seed, true),
                [b"alpha".to_vec(), b"gamma".to_vec(), b"mark".to_vec()],
            );
        });
    }

    /// A node that holds no dictionary attaches the same face, is told each entry before the put that
    /// names a key by it and reads all three. Turned red as the test of a face such a node took is.
    #[test]
    fn a_node_without_the_dictionary_is_told_the_entries_on_a_face_it_attached() {
        each_seed(|seed| {
            assert_eq!(
                heard_on_a_face_attached(seed, false),
                [b"alpha".to_vec(), b"gamma".to_vec(), b"mark".to_vec()],
            );
        });
    }

    /// What C, a client under `shared` with the dictionary, heard through a node under `form`
    /// with the dictionary: B's put on `lab/rig/alpha`, the node's own on `lab/rig/gamma` and
    /// B's on `lab/mark`, each put whole by its session and named on each link as that link's
    /// form says. Sorted, since the node's own put and B's reach C on two paths.
    fn heard_through_a_node_under(seed: u64, form: KeyWireForm) -> Vec<Vec<u8>> {
        let sim = Sim::new(seed);
        let [node, b, c] = node_with_b_and_c(&sim, form);
        let at_c = hearing(&c, "lab/**");
        sim.turns_to_rest();
        put(&b, "lab/rig/alpha", b"alpha");
        put(&node, "lab/rig/gamma", b"gamma");
        put(&b, "lab/mark", b"mark");
        sim.turns_until("C to hear the three", || heard(&at_c).len() >= 3);
        sim.turns_to_rest();
        let mut at_c = heard(&at_c);
        at_c.sort();
        at_c
    }

    /// A node under `shared` names what it routes to a face by the dictionary, by the head of
    /// the fan-out made once for the faces that name keys by it and by a message of the face's own
    /// for its own put, and C reads each. Turned red by a head whose bytes C cannot read
    /// (`SharedCarrier::spliced_to`, `NamedHead::of`), a message named so that C reads no key
    /// (`FaceKeyForm::name`), or a node refused the form.
    #[test]
    fn a_node_under_shared_routes_what_each_face_reads_by_the_dictionary() {
        each_seed(|seed| {
            assert_eq!(
                heard_through_a_node_under(seed, KeyWireForm::Shared),
                [b"alpha".to_vec(), b"gamma".to_vec(), b"mark".to_vec()],
            );
        });
    }

    /// The CONTROL of the test above: the same world through a node under `declared`, which
    /// sends every key whole.
    #[test]
    fn a_node_under_declared_routes_the_same_puts_whole() {
        each_seed(|seed| {
            assert_eq!(
                heard_through_a_node_under(seed, KeyWireForm::Declared),
                [b"alpha".to_vec(), b"gamma".to_vec(), b"mark".to_vec()],
            );
        });
    }

    /// The key and payload of each reply C's get on `lab/rig/alpha` was handed through a node
    /// under `form`, once it ended, sorted: B and the node each answer on `lab/rig/**` under
    /// the asked key. C names the query by the dictionary's id; under `shared` the node asks B
    /// by it too, and B's reply mirrors it.
    #[cfg(all(feature = "query", feature = "queryable"))]
    fn answered_through_a_node_under(seed: u64, form: KeyWireForm) -> Vec<(String, Vec<u8>)> {
        use wz_capi_port::ReplyCallback;
        use wz_session_core::query_mode::ConsolidationMode;
        use wz_session_core::query_options::QueryOptions;
        use wz_session_core::query_sink::AnswerParts;
        use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

        fn answering(session: &HandedSession, name: &'static str) {
            session
                .declare_entity_on_wire(
                    "lab/rig/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        crate::tests::answering(session.holder(), move |_query, out| {
                            out.send(AnswerParts::keyed("lab/rig/alpha", name.as_bytes()))
                                .expect("a reply under the query's key");
                        }),
                    ),
                )
                .expect("the session declares the queryable");
        }

        struct End(Arc<Mutex<bool>>);
        impl Drop for End {
            fn drop(&mut self) {
                *self.0.lock() = true;
            }
        }
        let sim = Sim::new(seed);
        let [node, b, c] = node_with_b_and_c(&sim, form);
        answering(&b, "b");
        answering(&node, "node");
        // The router holds both queryables before C asks.
        sim.turns_to_rest();
        let replies = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
        let ended = Arc::new(Mutex::new(false));
        let end = End(ended.clone());
        let into = replies.clone();
        c.issue_get(
            &wz_capi_port::GetOrder::plain(
                "lab/rig/alpha",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(
                    QueryOptions::get()
                        .with_timeout_ms(60_000)
                        .with_consolidation(ConsolidationMode::None)
                        .ask(),
                ),
            ),
            None,
            ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                let _held = &end;
                if reply.kind == ReplyKind::Put {
                    into.lock()
                        .push((reply.keyexpr.to_owned(), reply.payload.to_vec()));
                }
            }),
        )
        .expect("C asks a get");
        sim.turns_until("C's get to end", || *ended.lock());
        let mut replies = replies.lock().clone();
        replies.sort();
        replies
    }

    /// A node under `shared` reads C's query by the dictionary's id, asks B by it, reads B's
    /// reply that mirrors the id and relays it to C, which reads each reply under the asked key.
    /// Turned red by a Request named so that B reads no key (`FaceKeyForm::name`: B is not
    /// asked), a mirrored reply the node does not resolve by the dictionary (`key_spaces` on a
    /// Response: C is handed the node's reply alone), or a reply named so that C reads no key
    /// (`FaceRouter::mirror_reply`).
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_get_through_a_node_under_shared_is_answered_under_the_asked_key() {
        each_seed(|seed| {
            assert_eq!(
                answered_through_a_node_under(seed, KeyWireForm::Shared),
                [
                    ("lab/rig/alpha".to_owned(), b"b".to_vec()),
                    ("lab/rig/alpha".to_owned(), b"node".to_vec()),
                ],
            );
        });
    }

    /// The CONTROL of the test above: the same get through a node under `declared`, which asks
    /// B and relays its reply whole.
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn a_get_through_a_node_under_declared_is_answered_the_same() {
        each_seed(|seed| {
            assert_eq!(
                answered_through_a_node_under(seed, KeyWireForm::Declared),
                [
                    ("lab/rig/alpha".to_owned(), b"b".to_vec()),
                    ("lab/rig/alpha".to_owned(), b"node".to_vec()),
                ],
            );
        });
    }

    /// What C's liveliness subscriber on `lab/rig/**` was told through a node under `form`, in
    /// order: B's token on `lab/rig/alpha`, the node's own on `lab/rig/gamma`, then B's
    /// retraction. C's subscriber and B's token are named by the dictionary on their links.
    #[cfg(feature = "liveliness")]
    fn told_through_a_node_under(seed: u64, form: KeyWireForm) -> Vec<String> {
        use super::routed_tokens::{living, token, told};

        let sim = Sim::new(seed);
        let [node, b, c] = node_with_b_and_c(&sim, form);
        let at_c = living(&c, "lab/rig/**", false);
        // The router holds C's subscriber before any token.
        sim.turns_to_rest();
        let of_b = token(&b, "lab/rig/alpha");
        sim.turns_until("C to be told B's token", || told(&at_c).len() == 1);
        token(&node, "lab/rig/gamma");
        sim.turns_until("C to be told the node's token", || told(&at_c).len() == 2);
        assert_eq!(
            b.undeclare_entity(of_b),
            wz_capi_port::Retraction::Retracted
        );
        sim.turns_until("C to be told B's token went", || told(&at_c).len() == 3);
        sim.turns_to_rest();
        told(&at_c)
    }

    /// A node under `shared` reads B's token and C's liveliness subscriber by the dictionary,
    /// and tells C each token and B's retraction under its key. Turned red by a declaration
    /// named so that C reads no key (`FaceKeyForm::name` in `egress_through`), or an interest
    /// or a token the node does not read by the dictionary (`key_spaces`): C is told nothing.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_token_through_a_node_under_shared_is_told_under_its_key() {
        each_seed(|seed| {
            assert_eq!(
                told_through_a_node_under(seed, KeyWireForm::Shared),
                [
                    "Put lab/rig/alpha",
                    "Put lab/rig/gamma",
                    "Delete lab/rig/alpha"
                ],
            );
        });
    }

    /// The CONTROL of the test above: the same tokens through a node under `declared`.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_token_through_a_node_under_declared_is_told_the_same() {
        each_seed(|seed| {
            assert_eq!(
                told_through_a_node_under(seed, KeyWireForm::Declared),
                [
                    "Put lab/rig/alpha",
                    "Put lab/rig/gamma",
                    "Delete lab/rig/alpha"
                ],
            );
        });
    }
}

/// A node's own gossip on the cooperative engine (`gossip`): the peers its router's link-state
/// names, dialled as its autoconnect admits, and its ports named in the lists it sends, so a peer
/// it is named to dials it. The worlds are a peer A that two others each dial alone: the node P
/// and a peer B, each on a host of its own.
#[cfg(feature = "gossip")]
mod node_autoconnect {
    use super::*;
    use wz_codecs::whatami::WhatAmIMatcher;
    use wz_router_core::gossip::GossipPolicy;

    /// The policy a peer gossips under where its configuration states none of the keys.
    fn shipped() -> GossipPolicy {
        GossipPolicy::shipped(WhatAmI::Peer)
    }

    /// [`shipped`] with an autoconnect that names no role: told of a node, it dials none.
    fn dials_nobody() -> GossipPolicy {
        let mut policy = shipped();
        policy.autoconnect = WhatAmIMatcher::empty();
        policy
    }

    /// A peer of the world on `10.0.0.{last}`, the node `id`, listening on a port the world's
    /// stack picks there, dialling `dial` where it names an endpoint, gossiping under `gossip`
    /// and, where `node`, routing between its faces as a peer node: handed to the world, with
    /// the endpoint it is bound to.
    fn peer(
        sim: &Sim,
        last: u8,
        id: u8,
        dial: Option<&str>,
        gossip: GossipPolicy,
        node: bool,
    ) -> (HandedSession, String) {
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                gossip: Some(crate::GossipAsk::of(gossip)),
                node: node.then(node_ask),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(id),
                ..asks
            })
            .dial(
                dial.map(|endpoint| vec![endpoint.to_owned()])
                    .unwrap_or_default(),
            )
            .listen(vec![format!("tcp/{}:0", host(last))]);
        let engine = sim.open_ip_on(host(last), config);
        let endpoint = crate::tests::listened(&engine)
            .pop()
            .expect("one port is bound");
        (sim.hand(engine), endpoint)
    }

    /// A, then the node P under `node` and the peer B under `b`, each dialling A alone, once A
    /// holds its face to each.
    fn a_with_node_and_peer(
        sim: &Sim,
        node: GossipPolicy,
        b: GossipPolicy,
    ) -> (HandedSession, HandedSession, HandedSession) {
        let (a, a_at) = peer(sim, 2, 0xa1, None, shipped(), false);
        let (p, _) = peer(sim, 3, 0xc3, Some(&a_at), node, true);
        let (b, _) = peer(sim, 4, 0xb2, Some(&a_at), b, false);
        sim.turns_until("A to hold P and B", || {
            a.faces_up() == 2 && p.faces_up() >= 1 && b.faces_up() >= 1
        });
        (a, p, b)
    }

    /// The node dials the peer its router is told of by A's list, B, which dials nobody it is told
    /// of: the face between them is the node's dial. The CONTROL is the same node under an
    /// autoconnect that names no role, which holds its face to A alone once the world rests.
    /// Turned red by a node whose router dials nothing it names (`RouterRole::autoconnect` not
    /// enabled, or its queue not drained at the session's turn: `dial_router_named`).
    #[test]
    fn a_peer_node_dials_the_peer_its_routers_link_state_names() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (a, p, b) = a_with_node_and_peer(&sim, dials_nobody(), dials_nobody());
            sim.turns_to_rest();
            assert_eq!(
                (a.faces_up(), p.faces_up(), b.faces_up()),
                (2, 1, 1),
                "CONTROL: a node that dials nobody holds its face to A alone"
            );
        });
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (a, p, b) = a_with_node_and_peer(&sim, shipped(), dials_nobody());
            sim.turns_until("the node to dial B", || {
                p.faces_up() >= 2 && b.faces_up() >= 2
            });
            sim.turns_to_rest();
            assert_eq!(
                (a.faces_up(), p.faces_up(), b.faces_up()),
                (2, 2, 2),
                "the node and B hold one face to each other beside their faces to A"
            );
        });
    }

    /// The peer the node's router names is dialled at its next locator where the dial at the one
    /// before ended, and at each once, as a peer that does not route dials it: the session keeps the
    /// locators the router named that no dial was begun to. Turned red by a router's node the
    /// session forgets with the dial that ended.
    #[test]
    fn a_peer_node_dials_the_peer_its_router_names_at_each_locator_once() {
        crate::tests::gossip::each_locator_of_a_node_told_of_is_dialled_once(|config| CoopConfig {
            node: Some(node_ask()),
            ..config
        });
    }

    /// A peer that dials the nodes it is told of, B, dials the node, which dials nobody: the
    /// node's router names it where its port is reached in the list it sends A, which A passes
    /// on to B. Turned red by a router that names no locator of the node
    /// (`Session::advertise_ports` not called before a face is held).
    #[test]
    fn a_peer_dials_the_node_its_link_state_names_where_its_port_is_reached() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (a, p, b) = a_with_node_and_peer(&sim, dials_nobody(), shipped());
            sim.turns_until("B to dial the node", || {
                p.faces_up() >= 2 && b.faces_up() >= 2
            });
            sim.turns_to_rest();
            assert_eq!(
                (a.faces_up(), p.faces_up(), b.faces_up()),
                (2, 2, 2),
                "the node and B hold one face to each other beside their faces to A"
            );
        });
    }

    /// A node whose port another socket held at its open, bound by the engine a while later
    /// (`listen-in-background`), is named where the port is reached in the list it gives the peer
    /// that dials it there, A, which passes it on to B, whose dial then reaches the node. The
    /// CONTROL is the open, which leaves the node no port. Turned red by a router told its node's
    /// ports at the open alone (`Session::advertise_ports`).
    #[cfg(feature = "listen-in-background")]
    #[test]
    fn a_peer_dials_the_node_at_a_port_bound_after_its_open() {
        use wz_runtime_coop::stream_link::{StreamDial, StreamListen};
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let holder = super::super::sim::SimTcpDial::on(host(3))
                .listen(SocketAddr::new(host(3), 0))
                .unwrap_or_else(|_| panic!("the host has a port free"));
            let at = holder.local();
            let config = client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    gossip: Some(crate::GossipAsk::of(dials_nobody())),
                    node: Some(node_ask()),
                    persistence: crate::OpenPersistence {
                        listen: wz_session_core::link_life::OpenRetry::For { ms: 60_000 },
                        listen_required: false,
                        ..Default::default()
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc3),
                    ..asks
                })
                .listen(vec![format!("tcp/{at}")]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_listen_in_background(wz_session_core::policy::ListenInBackground::On)
                .expect("a build carrying listen-in-background admits it");
            let node = sim
                .open_ip_keyed(host(3), config, policy, crate::OpenKeyIds::none())
                .expect("the open goes on without the port");
            assert!(crate::tests::listened(&node).is_empty(), "CONTROL");
            let p = sim.hand(node);
            drop(holder);
            // The first wait before the port is listened on again.
            sim.advance_ms(100);
            sim.turns_until("the port to be bound", || {
                crate::tests::listened(&p).len() == 1
            });
            let (a, a_at) = peer(&sim, 2, 0xa1, Some(&format!("tcp/{at}")), shipped(), false);
            let (b, _) = peer(&sim, 4, 0xb2, Some(&a_at), shipped(), false);
            sim.turns_until("B to dial the node", || {
                p.faces_up() >= 2 && b.faces_up() >= 2
            });
            sim.turns_to_rest();
            assert_eq!((a.faces_up(), p.faces_up(), b.faces_up()), (2, 2, 2));
        });
    }
}

/// A routing node's declarations under an aggregate (`Session::set_declaration_aggregation`):
/// its router hosts the aggregate as one subscriber of its local face, and hands what it is handed
/// on it to the subscribers on it whose key the sample's reaches.
#[cfg(feature = "open-plan")]
mod routed_aggregation {
    use super::*;
    use wz_open_plan::declaration_aggregation::DeclarationAggregation;

    /// A router node under `aggregation`, with B and C dialling it, the node's subscribers on
    /// `demo/a` and `demo/b`, and B's put on `demo/a` heard: what the node's router hosted
    /// then, what each subscriber heard, and what it hosted after each was undeclared in turn.
    fn routed_under(
        seed: u64,
        aggregation: DeclarationAggregation,
    ) -> (usize, Vec<Vec<Vec<u8>>>, [usize; 2]) {
        let sim = Sim::new(seed);
        let engine = sim.open_ip_on(hub_host(), node_config());
        assert!(
            engine.set_declaration_aggregation(aggregation),
            "a node that holds no aggregate takes the plan"
        );
        let (hub, hub_at) = handed_hub(&sim, engine);
        let b = client(&sim, 3, 0xb2, &hub_at);
        let _c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        let (on_a, a_row) = hearing_from(&hub, "demo/a", Locality::Any);
        let (on_b, b_row) = hearing_from(&hub, "demo/b", Locality::Any);
        let hosted = hub.router_hosted_subscribers().expect("the node routes");
        sim.turns_to_rest();
        put(&b, "demo/a", b"a");
        sim.turns_until("the subscriber on the put's key to hear it", || {
            !heard(&on_a).is_empty()
        });
        sim.turns_to_rest();
        let heard_by = vec![heard(&on_a), heard(&on_b)];
        assert_eq!(
            hub.undeclare_entity(a_row),
            wz_capi_port::Retraction::Retracted
        );
        let after_a = hub.router_hosted_subscribers().expect("the node routes");
        assert_eq!(
            hub.undeclare_entity(b_row),
            wz_capi_port::Retraction::Retracted
        );
        let after_b = hub.router_hosted_subscribers().expect("the node routes");
        (hosted, heard_by, [after_a, after_b])
    }

    /// A node's subscribers on one aggregate are hosted by its router as the aggregate's one
    /// subscriber, which stands while one of them does and goes with the last; B's put on one key
    /// reaches the subscriber on it once and not the other. The CONTROL, run first, is the same
    /// node handed no aggregate: each subscriber hosted on its own key, the put heard the same.
    /// Turned red by a router that hosts the subscribers on an aggregate as well
    /// (`ListenerKind::Samples if row.untold()` in `host_session_entities`, `untold_holder` in
    /// `declare_row`), a hand-out that hands the aggregate's sample to every subscriber on it
    /// (`keyexpr_intersects` in `hand_routed_sample`), or an aggregate the router keeps after its
    /// last subscriber (`take_retired` in `undeclare_row`).
    #[test]
    fn a_routing_nodes_subscribers_on_an_aggregate_are_hosted_as_one() {
        let aggregated = || {
            DeclarationAggregation::new(vec!["demo/**".to_owned()], Vec::new())
                .expect("a key expression, in a build that matches inclusion")
        };
        each_seed(|seed| {
            let heard_once = vec![vec![b"a".to_vec()], Vec::new()];
            let (hosted, heard_by, after) = routed_under(seed, DeclarationAggregation::none());
            assert_eq!(hosted, 2, "CONTROL: each subscriber hosted on its own key");
            assert_eq!(heard_by, heard_once, "CONTROL");
            assert_eq!(after, [1, 0], "CONTROL");

            let (hosted, heard_by, after) = routed_under(seed, aggregated());
            assert_eq!(hosted, 1, "the aggregate hosted for both");
            assert_eq!(
                heard_by, heard_once,
                "the subscriber on the put's key alone, once"
            );
            assert_eq!(after, [1, 0], "the aggregate goes with its last subscriber");
        });
    }

    /// A sample the router hands an aggregate held by more subscribers than the room of one pin
    /// reaches each of them once: the hand-out pins the aggregate's holders room after room. The
    /// CONTROL is the aggregate hosted once for all of them. Turned red by a hand-out that puts
    /// every holder in one room (`hand_routed_sample`), where those past the room hear nothing.
    #[test]
    fn a_routed_sample_reaches_every_subscriber_of_an_aggregate_past_one_room() {
        use wz_session_core::session_tables::PINNED_ROWS;

        const {
            assert!(
                PINNED_ROWS < wz_session_core::caps::MAX_SUBSCRIPTIONS,
                "the subscribers the build holds pass a pin's room"
            );
        }
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let engine = sim.open_ip_on(hub_host(), node_config());
            assert!(engine.set_declaration_aggregation(
                DeclarationAggregation::new(vec!["demo/**".to_owned()], Vec::new())
                    .expect("a key expression, in a build that matches inclusion")
            ));
            let (hub, hub_at) = handed_hub(&sim, engine);
            let b = client(&sim, 3, 0xb2, &hub_at);
            let _c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            let holders = PINNED_ROWS + 1;
            let heard_by: Vec<Heard> = (0..holders)
                .map(|_| hearing_from(&hub, "demo/a", Locality::Any).0)
                .collect();
            assert_eq!(
                hub.router_hosted_subscribers(),
                Some(1),
                "CONTROL: the aggregate hosted for all of them"
            );
            sim.turns_to_rest();
            put(&b, "demo/a", b"a");
            sim.turns_until("every subscriber to hear the put", || {
                heard_by.iter().all(|got| !heard(got).is_empty())
            });
            sim.turns_to_rest();
            for (index, got) in heard_by.iter().enumerate() {
                assert_eq!(heard(got), vec![b"a".to_vec()], "subscriber {index}, once");
            }
        });
    }

    /// The keys of the node's subscribers in [`a_routed_sample_reaches_each_subscriber_its_key_intersects`]:
    /// the first five on the aggregate `demo/**`, wildcards among them and one on the aggregate's
    /// own key, and the last on a key the aggregate does not include though it intersects it,
    /// hosted on its own key.
    const SUBSCRIBERS: [&str; 6] = [
        "demo/a",
        "demo/*",
        "demo/**",
        "demo/a/**",
        "demo/*/b",
        "*/a",
    ];

    /// The keys B puts on, in order, each payload its key: concrete keys, a key outside the
    /// aggregate, and a key with a wildcard.
    const PUTS: [&str; 5] = ["demo/a", "demo/a/b", "demo/c/b", "other/a", "demo/*/b"];

    /// What each subscriber of [`SUBSCRIBERS`] hears of [`PUTS`], each once, as zenoh's
    /// intersection of the put's key and the subscriber's reads them
    /// (`zenoh/src/api/session.rs` @ `&& key_expr.intersects(&sub.key_expr)`), written out by hand
    /// and not by the matcher under test: `**` matches no chunk or any, `*` one chunk, and keys of
    /// different chunk counts with no `**` meet nowhere.
    const HEARD: [&[&str]; 6] = [
        &["demo/a"],
        &["demo/a"],
        &["demo/a", "demo/a/b", "demo/c/b", "demo/*/b"],
        &["demo/a", "demo/a/b", "demo/*/b"],
        &["demo/a/b", "demo/c/b", "demo/*/b"],
        &["demo/a", "other/a"],
    ];

    /// What each subscriber of [`SUBSCRIBERS`] on a router node under `aggregation` heard of B's
    /// [`PUTS`], each payload as text, in the order heard.
    fn heard_under(seed: u64, aggregation: DeclarationAggregation) -> Vec<Vec<String>> {
        let sim = Sim::new(seed);
        let engine = sim.open_ip_on(hub_host(), node_config());
        assert!(engine.set_declaration_aggregation(aggregation));
        let (hub, hub_at) = handed_hub(&sim, engine);
        let b = client(&sim, 3, 0xb2, &hub_at);
        let _c = client(&sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        let heard_by: Vec<Heard> = SUBSCRIBERS
            .iter()
            .map(|key| hearing_from(&hub, key, Locality::Any).0)
            .collect();
        sim.turns_to_rest();
        for key in PUTS {
            put(&b, key, key.as_bytes());
        }
        let expected: usize = HEARD.iter().map(|keys| keys.len()).sum();
        sim.turns_until("every subscriber to hear what reaches it", || {
            heard_by.iter().map(|got| heard(got).len()).sum::<usize>() >= expected
        });
        sim.turns_to_rest();
        heard_by
            .iter()
            .map(|got| {
                heard(got)
                    .into_iter()
                    .map(|payload| String::from_utf8(payload).expect("a key's text"))
                    .collect()
            })
            .collect()
    }

    /// A sample the router hands an aggregate reaches each subscriber on it whose key the
    /// sample's intersects, as zenoh's session hands it, wildcards on either side and a subscriber
    /// on the aggregate's own key among them, and once: a subscriber the aggregate intersects but
    /// does not include, hosted on its own key, is not handed it again through the aggregate. The
    /// CONTROL, run first, is the same node handed no aggregate, each subscriber hosted on its own
    /// key, which hears the same table. Turned red by a hand-out that reads inclusion where
    /// zenoh reads intersection, or that hands the aggregate's sample to a subscriber not on it
    /// (`hand_routed_sample`), or a matcher that disagrees with zenoh's intersection
    /// (`keyexpr_match::keyexpr_intersects`).
    #[test]
    fn a_routed_sample_reaches_each_subscriber_its_key_intersects() {
        let table: Vec<Vec<String>> = HEARD
            .iter()
            .map(|keys| keys.iter().map(|key| (*key).to_owned()).collect())
            .collect();
        each_seed(|seed| {
            assert_eq!(
                heard_under(seed, DeclarationAggregation::none()),
                table,
                "CONTROL: each subscriber on its own key"
            );
            let aggregated = DeclarationAggregation::new(vec!["demo/**".to_owned()], Vec::new())
                .expect("a key expression, in a build that matches inclusion");
            assert_eq!(heard_under(seed, aggregated), table);
        });
    }
}

/// How long a peer node waits for the end of an interest it sent on to the router it is attached to
/// (`NodeAsk::interest_timeout`): a client of the node asks for the tokens alive on a key, the node
/// sends its Interest on to its gateway, a stand-in that answers or has gone quiet, and the client's
/// get ends when the node ends it.
#[cfg(feature = "liveliness-get")]
mod node_interest_timeout {
    use std::time::Duration;

    use wz_capi_port::{GetOf, ReplyCallback};
    use wz_session_core::reply_sink::ReplyRef;

    use super::*;
    use crate::tests::{CatchAll, Command};

    /// The bound the node states, in milliseconds: apart from the router's own ten seconds.
    const STATED_MS: u64 = 2_000;

    /// The router's own bound, upstream's default of the key.
    const UNSTATED_MS: u64 = 10_000;

    /// How far the clock moves between two looks at the client's get.
    const LOOK_MS: u64 = 100;

    /// What the node's sweep of its waits may add to a bound: the router looks for a wait that ran
    /// out at its tick, and the test at [`LOOK_MS`].
    const SWEEP_MS: u64 = 1_000;

    /// Have `client` ask for the tokens alive on `demo/**`, its own deadline past every bound here:
    /// whether the get has ended.
    fn asking(client: &HandedSession) -> Arc<Mutex<bool>> {
        struct End(Arc<Mutex<bool>>);
        impl Drop for End {
            fn drop(&mut self) {
                *self.0.lock() = true;
            }
        }
        let ended = Arc::new(Mutex::new(false));
        let end = End(ended.clone());
        client
            .issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/**",
                    &WireKey::literal(),
                    GetOf::tokens(60_000),
                ),
                None,
                ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                    let _held = &end;
                }),
            )
            .expect("the client asks a liveliness get");
        ended
    }

    /// How long the client's get stood, in milliseconds, through a peer node that states `bound`,
    /// under a gateway that answers the Interest the node sent on or, where `silent`, never does.
    fn stood_for(seed: u64, bound: Option<u64>, silent: bool) -> u64 {
        let sim = Sim::new(seed);
        let gateway_at = SocketAddr::new(host(6), 7447);
        let gateway = sim.tcp_stand_in(gateway_at, 0xd6, CatchAll::None);
        let (node, node_at) = handed_hub(
            &sim,
            sim.open_ip_on(
                hub_host(),
                node_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        node: Some(crate::NodeAsk {
                            interest_timeout: bound.map(Duration::from_millis),
                            ..node_ask()
                        }),
                        ..config
                    })
                    .dial(vec![format!("tcp/{gateway_at}")]),
            ),
        );
        let client = client(&sim, 4, 0xc3, &node_at);
        sim.turns_until("the node to hold its gateway and its client", || {
            node.faces_up() == 2
        });
        if silent {
            gateway.send(Command::MuteInterests);
        }
        sim.turns_to_rest();
        let sent_on = || gateway.seen(|seen| seen.interests);
        let before = sent_on();
        let ended = asking(&client);
        sim.turns_to_rest();
        assert_eq!(
            sent_on() - before,
            1,
            "CONTROL: the node sent the client's Interest on to its gateway"
        );
        let mut stood_ms = 0;
        while !*ended.lock() {
            assert!(
                stood_ms < 2 * UNSTATED_MS,
                "STALL: the node never ended the client's Interest"
            );
            sim.advance_ms(LOOK_MS);
            stood_ms += LOOK_MS;
            sim.turns_to_rest();
        }
        stood_ms
    }

    /// A node ends a client's Interest its gateway never answers once the bound it states (the
    /// document's `routing/interests/timeout`) has passed, and not before. The CONTROLs are a gateway that answers, which ends it at once, and
    /// a node that states none, which waits the router's own bound. Turned red by a router made
    /// without the bound its node states (`Session::router_of`).
    #[test]
    fn a_node_ends_an_interest_its_gateway_never_answers_at_the_bound_it_states() {
        each_seed(|seed| {
            assert_eq!(
                stood_for(seed, Some(STATED_MS), false),
                0,
                "CONTROL: a gateway that answers"
            );
            let unstated = stood_for(seed, None, true);
            assert!(
                (UNSTATED_MS..=UNSTATED_MS + SWEEP_MS).contains(&unstated),
                "CONTROL: a node that states none waited {unstated} ms"
            );
            let stated = stood_for(seed, Some(STATED_MS), true);
            assert!(
                (STATED_MS..=STATED_MS + SWEEP_MS).contains(&stated),
                "a node that states {STATED_MS} ms waited {stated} ms"
            );
        });
    }
}

/// The node of a client of the world on `10.0.0.{last}`, the node `id`, dialling `router` and
/// keeping south of itself what dials it in a role `modes` names (`gateway/south` with one
/// subregion whose one filter is `modes`), with the endpoint it listens on.
#[cfg(feature = "south-bound")]
fn client_gateway(
    sim: &Sim,
    (last, id): (u8, u8),
    router: &str,
    modes: wz_codecs::whatami::WhatAmIMatcher,
) -> (HandedSession, String) {
    use wz_session_core::region_partition::{RegionFilter, SouthPartition, SouthSubregion};
    let at = host(last);
    let south = SouthPartition::Custom(vec![SouthSubregion {
        filters: Some(vec![RegionFilter {
            modes: Some(modes),
            ..RegionFilter::default()
        }]),
    }]);
    handed_hub(
        sim,
        sim.open_ip_on(
            at,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Client,
                    node: Some(crate::NodeAsk {
                        south: south.clone(),
                        ..node_ask()
                    }),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(id),
                    ..asks
                })
                .dial(vec![router.to_owned()])
                .listen(vec![format!("tcp/{at}:0")]),
        ),
    )
}

/// The configuration of a peer of the world, the node `id`, dialling `node`.
#[cfg(feature = "south-bound")]
fn peer_dialling(id: u8, node: &str) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(id),
            ..asks
        })
        .dial(vec![node.to_owned()])
}

/// The roles a client gateway of upstream's test of its regions keeps south: clients and peers.
#[cfg(feature = "south-bound")]
fn clients_and_peers() -> wz_codecs::whatami::WhatAmIMatcher {
    wz_codecs::whatami::WhatAmIMatcher::empty().client().peer()
}

/// A put crosses two client gateways of one router: peer P1 dials gateway G1, peer P2 dials G2,
/// both gateways dial router R and keep clients and peers south of themselves, as upstream's
/// scenario of one router over three client gateways does (`zenoh/tests/regions/scenario1.rs` @
/// `let _z9100 = ztimeout!(Node::new(Client, "11aa9100")`). G2 declares P2's subscriber north to R,
/// R routes P1's put, which G1 sends north as its client hat sends what its south sends, to G2,
/// which hands it to P2. A client node takes the links its partition places south, as upstream's
/// client takes any number of south-bound transports (`zenoh/src/net/runtime/mod.rs` @
/// `bail!("Client runtimes only accept one north-bound transport");`). The CONTROL, run first
/// under each seed, is two clients dialling R itself, which R brokers between. Turned red by a
/// client node whose ports take no connection (`AddedFaces::hold_ports_while_handshaking`): no
/// peer's link comes up.
#[cfg(feature = "south-bound")]
#[test]
fn a_put_crosses_two_client_gateways_of_one_router() {
    each_seed(|seed| {
        {
            let sim = Sim::new(seed);
            let (r, r_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
            let c1 = client(&sim, 5, 0xc5, &r_at);
            let c2 = client(&sim, 6, 0xc6, &r_at);
            sim.turns_until("R to hold both clients", || r.faces_up() == 2);
            let at_c2 = hearing(&c2, KEY);
            sim.turns_to_rest();
            put(&c1, KEY, b"one router");
            sim.turns_to_rest();
            assert_eq!(
                heard(&at_c2),
                [b"one router".to_vec()],
                "CONTROL: C2 hears C1's put through R, once"
            );
        }
        let sim = Sim::new(seed);
        let (r, r_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
        let (g1, g1_at) = client_gateway(&sim, (3, 0xb3), &r_at, clients_and_peers());
        let (g2, g2_at) = client_gateway(&sim, (4, 0xb4), &r_at, clients_and_peers());
        sim.turns_until("R to hold both gateways", || r.faces_up() == 2);
        let p1 = sim.open_handed(host(5), peer_dialling(0xc5, &g1_at));
        let p2 = sim.open_handed(host(6), peer_dialling(0xc6, &g2_at));
        sim.turns_until("each gateway to hold its peer", || {
            g1.faces_up() == 2 && g2.faces_up() == 2
        });
        let at_p2 = hearing(&p2, KEY);
        for _ in 0..3 {
            sim.turns_to_rest();
            sim.advance_ms(TREES_MS);
        }
        sim.turns_to_rest();
        let held = (
            g2.router_holds_remote_subscriber(KEY),
            r.router_holds_remote_subscriber(KEY),
        );
        put(&p1, KEY, b"south to south");
        sim.turns_to_rest();
        assert_eq!(
            (held, heard(&at_p2)),
            ((Some(true), Some(true)), vec![b"south to south".to_vec()]),
            "((G2 holds P2's subscriber, R holds it), what P2 heard)"
        );
    });
}

/// A client node takes one north-bound remote: a peer that its partition places north, past the
/// router it dialled, is refused once its link is up and its session closed, as upstream's client
/// runtime refuses it (`zenoh/src/net/runtime/mod.rs` @
/// `bail!("Client runtimes only accept one north-bound transport");`); the node routes over R
/// alone. The CONTROL, run first under each seed, is the same peer dialling a node that keeps
/// peers south, which holds it. Turned red by a router role that holds every face whose link comes
/// up, unasked (`RouterInbound::refuses_face` in `Session::hold_in_router`).
#[cfg(feature = "south-bound")]
#[test]
fn a_client_node_refuses_a_second_north_bound_remote() {
    use wz_codecs::whatami::WhatAmIMatcher;
    each_seed(|seed| {
        for (modes, south) in [
            (clients_and_peers(), true),
            (WhatAmIMatcher::empty().client(), false),
        ] {
            let sim = Sim::new(seed);
            let (r, r_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
            let (g, g_at) = client_gateway(&sim, (3, 0xb3), &r_at, modes);
            sim.turns_until("R to hold the gateway", || r.faces_up() == 1);
            let config = peer_dialling(0xc5, &g_at);
            let policy = crate::engine::resolve_policy(&config);
            let p = sim
                .open_ip_keyed(host(5), config, policy, crate::OpenKeyIds::none())
                .ok()
                .map(|engine| sim.hand(engine));
            sim.turns_to_rest();
            let peer_up = p.as_ref().map_or(0, |p| p.faces_up());
            if south {
                assert_eq!(
                    (g.faces_up(), peer_up),
                    (2, 1),
                    "CONTROL: (the node's faces, the peer's) with the peer placed south"
                );
            } else {
                assert_eq!(
                    (g.faces_up(), peer_up),
                    (1, 0),
                    "(the node's faces, the peer's) with the peer placed north past R"
                );
            }
        }
    });
}

/// A peer two gateways hold, whose links reach the two at different times.
#[cfg(all(feature = "gossip", feature = "query", feature = "queryable"))]
mod two_gateways {
    use super::*;
    use wz_router_core::gossip::GossipPolicy;
    use wz_session_core::sample::{SourceInfo, TimestampHint};

    /// The port each gateway listens on.
    const PORT: u16 = 7447;

    /// The hosts of the first gateway, the second and the peer.
    const HOSTS: [u8; 3] = [3, 4, 5];

    fn at(last: u8) -> SocketAddr {
        SocketAddr::new(host(last), PORT)
    }

    /// Turn the world to rest past the time the routers compute their trees after.
    fn settle(sim: &Sim) {
        for _ in 0..3 {
            sim.turns_to_rest();
            sim.advance_ms(TREES_MS);
        }
        sim.turns_to_rest();
    }

    /// A router node on the first port of its host, the node `id`, dialling `north`.
    fn gateway(sim: &Sim, last: u8, id: u8, north: &str) -> HandedSession {
        sim.open_handed(
            host(last),
            node_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(id),
                    ..asks
                })
                .dial(vec![north.to_owned()])
                .listen(vec![format!("tcp/{}", at(last))]),
        )
    }

    /// The port the peer listens on.
    const PEER_PORT: u16 = 7448;

    /// What routes for the peer.
    #[derive(Clone, Copy, PartialEq)]
    enum Peer {
        /// Nothing: it is no node.
        Plain,
        /// Its node, made as it opened.
        Node,
        /// The node it becomes at its first client.
        NodeAtSouth,
    }

    /// A peer that dials both gateways, each a peer of its own, and hears what it puts itself.
    fn peer(sim: &Sim, kind: Peer) -> HandedSession {
        let [one, two, last] = HOSTS;
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                gossip: Some(crate::GossipAsk::of(GossipPolicy::shipped(WhatAmI::Peer))),
                node: (kind == Peer::Node).then(node_ask),
                node_at_south: (kind == Peer::NodeAtSouth).then(node_ask),
                persistence: crate::OpenPersistence {
                    connect: crate::OpenRetry::For { ms: 10_000 },
                    ..crate::OpenPersistence::default()
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc5),
                dial_set: crate::DialSet::Every,
                ..asks
            })
            .dial([one, two].map(|to| format!("tcp/{}", at(to))).to_vec())
            .listen(vec![format!("tcp/{}:{PEER_PORT}", host(last))]);
        #[cfg(feature = "local-subscriber")]
        let policy = crate::tests::delivering_locally(&config);
        #[cfg(not(feature = "local-subscriber"))]
        let policy = crate::engine::resolve_policy(&config);
        sim.open_handed_under(host(last), config, policy)
    }

    /// A peer up on both gateways, with a subscriber on [`KEY`] the first holds, and nothing of what
    /// it told the first since it dialled the second read there yet, which has read what the peer
    /// declared.
    struct Late {
        sim: Sim,
        north: HandedSession,
        one: Option<HandedSession>,
        _two: HandedSession,
        peer: HandedSession,
        hears: Heard,
    }

    impl Late {
        /// The CONTROL is that the peer heard a put before the second gateway was there once.
        fn new(seed: u64, kind: Peer) -> Self {
            Self::with(seed, kind, false)
        }

        /// The same, the second gateway having read nothing the peer declared to it either.
        fn unread(seed: u64, kind: Peer) -> Self {
            Self::with(seed, kind, true)
        }

        fn with(seed: u64, kind: Peer, unread: bool) -> Self {
            let sim = Sim::new(seed);
            let [first, second, last] = HOSTS;
            let (north, north_at) = handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
            let one = gateway(&sim, first, 0xb3, &north_at);
            let two = gateway(&sim, second, 0xb4, &north_at);
            sim.end_dials_unanswered(host(last), at(second));
            let peer = peer(&sim, kind);
            let hears = hearing(&peer, KEY);
            sim.turns_until("the first gateway to hold the peer", || one.faces_up() == 2);
            settle(&sim);
            put(&north, KEY, b"one gateway");
            sim.turns_to_rest();
            assert_eq!(heard(&hears), [b"one gateway".to_vec()], "CONTROL");

            sim.hold_input_at(at(first));
            sim.answer_dials(host(last), at(second));
            sim.turns_with_time(10, "the second gateway to hold the peer", || {
                two.faces_up() == 2
            });
            if unread {
                sim.hold_input_at(at(second));
            }
            sim.turns_to_rest();
            Self {
                sim,
                north,
                one: Some(one),
                _two: two,
                peer,
                hears,
            }
        }

        /// How often the peer hears a put made in the north now.
        fn times(&self) -> usize {
            let before = heard(&self.hears).len();
            put(&self.north, KEY, b"now");
            self.sim.turns_to_rest();
            heard(&self.hears).len() - before
        }

        /// The first gateway goes, and the peer hears by the second alone.
        fn lose_the_first(&mut self) {
            drop(self.one.take());
            settle(&self.sim);
        }

        /// How often the peer hears a put made while the first gateway reads late, one made once it
        /// has read, and one made once it is gone, which only a second gateway the peer declared to
        /// carries.
        fn heard(mut self) -> [usize; 3] {
            let between = self.times();
            self.sim.carry_input_at(at(HOSTS[0]));
            settle(&self.sim);
            let after = self.times();
            self.lose_the_first();
            [between, after, self.times()]
        }
    }

    /// A put from the north reaches a peer of two gateways once, though the first has not read yet
    /// that the peer holds the second: for that time the first reads itself the peer's one gateway,
    /// and the second, which read the peer's list as their link came up, reads both, so each may carry
    /// it and the peer knows the one that comes second. Which of them
    /// carries a message down is what each knows of the peer's links
    /// (`zenoh/src/net/routing/dispatcher/tables.rs` @ `// NOTE(regions): in this case, we cannot have a link with`).
    /// Turned red by a peer that hears the copy of each gateway.
    #[test]
    fn a_put_reaches_a_peer_once_while_its_older_gateway_has_not_read_of_the_newer() {
        each_seed(|seed| {
            assert_eq!(Late::new(seed, Peer::Plain).heard(), [1; 3]);
        });
    }

    /// The test above of a peer that is a node, whose router declares for it.
    #[test]
    fn a_put_reaches_a_peer_node_once_while_its_older_gateway_has_not_read_of_the_newer() {
        each_seed(|seed| {
            assert_eq!(Late::new(seed, Peer::Node).heard(), [1; 3]);
        });
    }

    /// The same of a peer that becomes a node, at its first client, while the first gateway reads
    /// late: the router goes on where its session stood in handing over. Turned red by a router told
    /// nothing of that (`HeldByPeer::handover`).
    #[test]
    fn a_put_reaches_a_peer_once_that_becomes_a_node_while_its_older_gateway_reads_late() {
        each_seed(|seed| {
            let late = Late::new(seed, Peer::NodeAtSouth);
            assert!(!late.peer.router_made(), "CONTROL");
            let last = HOSTS[2];
            let client = late.sim.tcp_stand_in_dialling(
                host(6),
                SocketAddr::new(host(last), PEER_PORT),
                0xd6,
                WhatAmI::Client,
            );
            late.sim.turns_until("the peer to become a node", || {
                client.established() && late.peer.router_made()
            });
            late.sim.turns_to_rest();
            assert_eq!(late.heard(), [1; 3]);
        });
    }

    /// The older gateway goes before it has read of the new one: a put reaches the peer by the new one
    /// at once, for a session and for a node's router. Turned red by a new gateway that is told what
    /// the peer declares only once the older has read of it.
    #[test]
    fn a_new_gateway_is_told_at_once_where_the_older_goes() {
        for kind in [Peer::Plain, Peer::Node] {
            each_seed(|seed| {
                let mut late = Late::new(seed, kind);
                late.lose_the_first();
                assert_eq!(late.times(), 1);
            });
        }
    }

    /// The older gateway reads the list that names the new one, and leaves the peer to it, before the
    /// new one reads anything after the declarations: a put in that time reaches the peer once, by the
    /// new gateway, which holds them. Turned red by a list that goes to the older gateway before the
    /// new one said it holds what the peer declared.
    #[test]
    fn a_put_between_the_older_gateways_reading_and_the_newer_ones_is_not_lost() {
        for kind in [Peer::Plain, Peer::Node] {
            each_seed(|seed| {
                let late = Late::new(seed, kind);
                late.sim.hold_input_at(at(HOSTS[1]));
                late.sim.carry_input_at(at(HOSTS[0]));
                late.sim.turns_to_rest();
                let between = late.times();
                late.sim.carry_input_at(at(HOSTS[1]));
                settle(&late.sim);
                assert_eq!([between, late.times()], [1, 1], "seed {seed}");
            });
        }
    }

    /// The new gateway is up and reads nothing yet of what the peer declared: the older one is not
    /// told of it and carries on, however long that is, and each put reaches the peer once in that
    /// time and after it. Turned red by an older gateway told of a new one as its link comes up, or
    /// after a time.
    #[test]
    fn a_put_is_not_lost_while_the_newer_gateway_reads_late() {
        for kind in [Peer::Plain, Peer::Node] {
            each_seed(|seed| {
                let late = Late::unread(seed, kind);
                late.sim.carry_input_at(at(HOSTS[0]));
                settle(&late.sim);
                let unread = late.times();
                late.sim.advance_ms(5_000);
                settle(&late.sim);
                let still = late.times();
                late.sim.carry_input_at(at(HOSTS[1]));
                settle(&late.sim);
                assert_eq!([unread, still, late.times()], [1; 3], "seed {seed}");
            });
        }
    }

    /// What the peer itself sends crosses to the north once at each step: while the new gateway has
    /// read nothing, once it holds the declarations and the older one has not read of it, and once
    /// both have read. Turned red by a put that goes to both gateways while the older reads itself the
    /// peer's one, and by one left out of the new gateway once the older leaves the peer to it.
    #[test]
    fn what_a_peer_sends_crosses_once_while_it_hands_over() {
        const UP: &str = "demo/up";
        for kind in [Peer::Plain, Peer::Node] {
            each_seed(|seed| {
                let late = Late::unread(seed, kind);
                let [first, second, _] = HOSTS;
                let hears = hearing(&late.north, UP);
                late.sim.carry_input_at(at(first));
                settle(&late.sim);
                let times = || {
                    let before = heard(&hears).len();
                    put(&late.peer, UP, b"up");
                    settle(&late.sim);
                    heard(&hears).len() - before
                };
                let unread = times();
                late.sim.hold_input_at(at(first));
                late.sim.carry_input_at(at(second));
                settle(&late.sim);
                let before = heard(&hears).len();
                let _ = times();
                late.sim.carry_input_at(at(first));
                settle(&late.sim);
                let between = heard(&hears).len() - before;
                assert_eq!([unread, between, times()], [1; 3], "seed {seed}");
            });
        }
    }

    /// How a put says what tells it from every other of its key.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Named {
        /// By a timestamp.
        Stamp,
        /// By its source and number.
        Source,
        /// By nothing, as a put of a peer whose clock does not stamp.
        Nothing,
    }

    impl Named {
        /// The options of the put `number` of the node whose zid is `id` four times over, to what
        /// `to` admits.
        fn said(self, id: u8, number: u32, to: Locality) -> PublishOptions<'static> {
            let (said, id) = (PublishOptions::put().with_locality(to), [id; 4]);
            match self {
                Self::Stamp => said.with_timestamp(
                    TimestampHint::new(u64::from(number), &id).expect("a short id"),
                ),
                Self::Source => said.with_source_info(SourceInfo::new(&id, 1, number)),
                Self::Nothing => said,
            }
        }
    }

    /// What a peer sends north by its new gateway, while the older one has not read that the peer
    /// holds that, comes back to it by the older, which reads itself the peer's one gateway. The
    /// peer's own subscriber hears a put that says its time or its source once all along, whether the
    /// peer made it or a client of its node did. One that says neither is heard twice for that time:
    /// a router stamps the copy it carries. Turned red by a peer that keeps no name of what it sends
    /// (`Session::keep_own_put`, `OnTables::keep_own_push`), and by a node that keeps none of what its
    /// clients send.
    #[cfg(feature = "local-subscriber")]
    #[test]
    fn what_a_peer_sends_does_not_come_back_to_it() {
        for (named, comes) in [(Named::Stamp, 1), (Named::Source, 1), (Named::Nothing, 2)] {
            for (kind, by_client) in [
                (Peer::Plain, false),
                (Peer::Node, false),
                (Peer::Node, true),
            ] {
                each_seed(|seed| {
                    let late = Late::unread(seed, kind);
                    let [first, second, last] = HOSTS;
                    let at_peer = format!("tcp/{}:{PEER_PORT}", host(last));
                    let south = by_client.then(|| client(&late.sim, 6, 0xd6, &at_peer));
                    late.sim.carry_input_at(at(first));
                    settle(&late.sim);
                    let mut number = 0;
                    let mut times = || {
                        number += 1;
                        let (from, id) = match &south {
                            Some(client) => (client, 0xd6),
                            None => (&late.peer, 0xc5),
                        };
                        let before = heard(&late.hears).len();
                        from.publish_on_wire_all(
                            KEY,
                            &WireKey::literal(),
                            b"up",
                            &named.said(id, number, Locality::Any),
                        )
                        .expect("a put the links carry");
                        settle(&late.sim);
                        heard(&late.hears).len() - before
                    };
                    let unread = times();
                    late.sim.hold_input_at(at(first));
                    late.sim.carry_input_at(at(second));
                    settle(&late.sim);
                    let between = times();
                    late.sim.carry_input_at(at(first));
                    settle(&late.sim);
                    assert_eq!(
                        [unread, between, times()],
                        [1, comes, 1],
                        "{named:?}, by a client: {by_client}, a node: {}, seed {seed}",
                        kind == Peer::Node
                    );
                });
            }
        }
    }

    /// A peer of the region with two gateways puts, and its neighbour, linked to it and to the first
    /// gateway, hears the put over their own link and the copy that crosses the north by the second
    /// gateway, the greater, and comes back by the first. That lasts until both gateways hold the
    /// neighbour. A put that says its time or its source is heard once all along. One that says
    /// neither is heard twice for that time, as upstream's is: a router stamps the copy it carries,
    /// the direct one has nothing to compare it by, and nothing on the wire says that the two are one.
    /// Turned red by a copy known by its bytes, which would drop what a publisher sent twice, and by
    /// one with a name that is not known.
    #[test]
    fn a_put_of_a_neighbour_is_known_by_what_it_says_of_itself() {
        for (named, one_gateway) in [(Named::Stamp, 1), (Named::Source, 1), (Named::Nothing, 2)] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let [first, second, last] = HOSTS;
                let (_north, north_at) =
                    handed_hub(&sim, sim.open_ip_on(hub_host(), node_config()));
                let one = gateway(&sim, first, 0xb3, &north_at);
                let two = gateway(&sim, second, 0xb4, &north_at);
                sim.end_dials_unanswered(host(last), at(second));
                let hearer = peer(&sim, Peer::Plain);
                let hears = hearing(&hearer, KEY);
                sim.turns_until("the first gateway to hold the hearer", || {
                    one.faces_up() == 2
                });
                let neighbour = sim.open_handed(
                    host(7),
                    client_config()
                        .with(|config| CoopConfig {
                            whatami: WhatAmI::Peer,
                            gossip: Some(crate::GossipAsk::of(GossipPolicy::shipped(
                                WhatAmI::Peer,
                            ))),
                            ..config
                        })
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xc7),
                            dial_set: crate::DialSet::Every,
                            ..asks
                        })
                        .dial(vec![
                            format!("tcp/{}", at(first)),
                            format!("tcp/{}", at(second)),
                            format!("tcp/{}:{PEER_PORT}", host(last)),
                        ])
                        .listen(vec![format!("tcp/{}:{PEER_PORT}", host(7))]),
                );
                sim.turns_with_time(10, "the neighbour to hold all three", || {
                    neighbour.faces_up() == 3
                });
                settle(&sim);
                let mut number = 0;
                let mut times = || {
                    number += 1;
                    let said = named.said(0xc7, number, Locality::Remote);
                    let before = heard(&hears).len();
                    neighbour
                        .publish_on_wire_all(KEY, &WireKey::literal(), b"near", &said)
                        .expect("a put the links carry");
                    sim.turns_to_rest();
                    heard(&hears).len() - before
                };
                let alone = times();
                sim.hold_input_at(at(first));
                sim.answer_dials(host(last), at(second));
                sim.turns_with_time(10, "the second gateway to hold the hearer", || {
                    two.faces_up() == 3
                });
                sim.turns_to_rest();
                let between = times();
                sim.carry_input_at(at(first));
                settle(&sim);
                assert_eq!(
                    [alone, between, times()],
                    [one_gateway, one_gateway, 1],
                    "{named:?}, seed {seed}"
                );
            });
        }
    }
}

/// The spans of upstream's routing that a session that is no node opens round what its link
/// declares, read by a subscriber of the test's as upstream's test of its regions reads them.
#[cfg(all(feature = "tracing-spans", feature = "queryable"))]
mod spans {
    use super::*;
    use std::cell::RefCell;
    use tracing::field::{Field, Visit};
    use tracing::span::{Attributes, Id, Record};
    use tracing::{Event, Metadata, Subscriber};

    /// The key the client's queryable is declared on.
    const ASKED: &str = "demo/asked/**";

    /// A span as the subscriber recorded it: its name and its fields as text.
    type Told = (String, Vec<(String, String)>);

    /// A subscriber that records every span it is asked to open and, for every event, the spans it
    /// was made in on its thread.
    #[derive(Clone, Default)]
    struct Recorded(Arc<Mutex<Recording>>);

    #[derive(Default)]
    struct Recording {
        spans: Vec<Told>,
        events: Vec<Vec<Told>>,
    }

    std::thread_local! {
        /// The spans entered on this thread, innermost last, by their place in `Recording::spans`.
        static ENTERED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    }

    #[derive(Default)]
    struct Fields(Vec<(String, String)>);

    impl Visit for Fields {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            self.0.push((field.name().to_owned(), format!("{value:?}")));
        }
    }

    impl Subscriber for Recorded {
        fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, span: &Attributes<'_>) -> Id {
            let mut fields = Fields::default();
            span.record(&mut fields);
            let mut record = self.0.lock();
            record
                .spans
                .push((span.metadata().name().to_owned(), fields.0));
            Id::from_u64(record.spans.len() as u64)
        }

        fn record(&self, _span: &Id, _values: &Record<'_>) {}

        fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

        fn event(&self, _event: &Event<'_>) {
            let mut record = self.0.lock();
            let within = ENTERED.with_borrow(|entered| {
                entered
                    .iter()
                    .map(|at| record.spans[at - 1].clone())
                    .collect()
            });
            record.events.push(within);
        }

        fn enter(&self, span: &Id) {
            let at = usize::try_from(span.into_u64()).expect("a span's place");
            ENTERED.with_borrow_mut(|entered| entered.push(at));
        }

        fn exit(&self, _span: &Id) {
            ENTERED.with_borrow_mut(|entered| entered.pop());
        }
    }

    impl Recorded {
        /// How many events were made inside `demux` of the node `zid` and inside the span `kind`
        /// of the north hat on `key`: the count upstream's test of its regions reads
        /// (`zenoh/tests/regions/main.rs` @ `pub mod predicates_ext {`).
        fn registered(&self, zid: &str, kind: &str, key: &str) -> usize {
            let has = |within: &[Told], name: &str, fields: &[(&str, &str)]| {
                within.iter().any(|(span, told)| {
                    span == name
                        && fields.iter().all(|(field, value)| {
                            told.iter().any(|(f, v)| f == field && v == value)
                        })
                })
            };
            self.0
                .lock()
                .events
                .iter()
                .filter(|within| {
                    has(within, "demux", &[("zid", zid)])
                        && has(within, kind, &[("self", "north"), ("res", key)])
                })
                .count()
        }
    }

    /// The environment variable that tells a re-executed test binary it is the child of
    /// [`a_session_that_is_no_node_registers_what_its_link_declares_in_its_north_hat`].
    const RECORDING_CHILD: &str = "WZ_COOP_ROUTING_SPANS_RECORDING_CHILD";

    /// A peer that is no node registers the subscriber and the queryable a client declares to it
    /// once each, inside `demux` of its own zid and the registration of the key in its north hat;
    /// the client, told nothing, registers nothing. Upstream's test of its regions counts these
    /// (`zenoh/tests/regions/main.rs` @ `pub mod predicates_ext {`). Turned red by a session that
    /// installs no observer of the spans at its open (`Session::open_routing_spans`), and by a
    /// Declare dispatched outside the session's `demux` (`routing_spans::demux` in
    /// `Dispatch::dispatch_declare`).
    ///
    /// The recording runs in a child process that runs this test alone: whether a subscriber wants
    /// a callsite is cached for the whole process, and another test's thread registering one of
    /// these callsites before the recorder is installed would leave it unwanted, as the router
    /// core's test of its spans says (`wz_router_core::routing_spans`).
    #[test]
    fn a_session_that_is_no_node_registers_what_its_link_declares_in_its_north_hat() {
        if std::env::var_os(RECORDING_CHILD).is_none() {
            let exe = std::env::current_exe().expect("this test binary's own path");
            let out = std::process::Command::new(exe)
                .args([
                    "--exact",
                    "--test-threads=1",
                    "--nocapture",
                    "tests::router_role::spans::a_session_that_is_no_node_registers_what_its_link_declares_in_its_north_hat",
                ])
                .env(RECORDING_CHILD, "1")
                .output()
                .expect("re-exec this test binary in child mode");
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && stdout.contains("1 passed"),
                "the child that records the spans failed or ran no test ({}):\n{stdout}\n{}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
            return;
        }
        let recorded = Recorded::default();
        tracing::subscriber::set_global_default(recorded.clone())
            .expect("the child's one subscriber");
        each_seed(|seed| {
            recorded.0.lock().events.clear();
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let client = client(&sim, 5, 0xc5, &hub_at);
            sim.turns_until("the hub to hold the client", || hub.faces_up() == 1);
            let _heard = hearing(&client, KEY);
            client
                .declare_entity_on_wire(
                    ASKED,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        crate::tests::answering(client.holder(), |_query, _out| {}),
                    ),
                )
                .expect("the engine has queryables in this build");
            sim.turns_to_rest();
            let (hub_zid, client_zid) = ("a1a1a1a1", "c5c5c5c5");
            assert_eq!(
                [
                    recorded.registered(hub_zid, "register_subscriber", KEY),
                    recorded.registered(hub_zid, "register_queryable", ASKED),
                    recorded.registered(client_zid, "register_subscriber", KEY),
                    recorded.registered(client_zid, "register_queryable", ASKED),
                ],
                [1, 1, 0, 0],
                "(the hub's subscriber and queryable registrations, the client's)"
            );
        });
    }
}

/// What the world's turns make of a session's step inside another session's call
/// (`sim::step_turned`): the marks of the locks the call holds are set aside for a step of another
/// session, and for no other.
#[cfg(debug_assertions)]
mod steps_inside_a_call {
    use std::rc::Rc;

    use wz_host_test_support::seeds::SEEDS;

    use super::super::sim::{each_seed, turn_beside, IpEngine, Sim};
    use super::{client, client_config, config_zid, host, hub, hub_config, hub_host};
    use crate::EngineHold;

    /// A hub's close waits for its links to drain with no lock held: the world steps the clients
    /// inside that wait, and none of the steps finds a lock around it, so a peer the close waits
    /// for is read by whatever thread needs the hub meanwhile. That steps are made inside the close
    /// is the control: C's link has no room, so the close waits. Turned red by a close that waits
    /// under the session's lock (`drain_closes`).
    #[test]
    fn a_hubs_close_waits_for_its_links_with_no_lock_held() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, hub_at) = hub(&sim);
            let _b = client(&sim, 3, 0xb2, &hub_at);
            let _c = client(&sim, 4, 0xc3, &hub_at);
            sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
            assert_eq!(hub.route_faces(), 2, "the router holds both faces");
            sim.turns_to_rest();
            let hub_addr = hub_at
                .trim_start_matches("tcp/")
                .parse()
                .expect("the hub's endpoint names its address");
            let to_c = sim
                .dialled_from(host(4), hub_addr)
                .expect("CONTROL: C dialled the hub");
            sim.withhold_room(to_c);
            sim.note_steps_inside();
            drop(hub);
            let steps = sim.steps_inside();
            assert!(
                !steps.is_empty(),
                "CONTROL: a client was stepped inside the hub's close"
            );
            for (named, locks) in steps {
                assert!(
                    named && locks.is_empty(),
                    "seed {seed:#x}: a lock held around a step: {locks:?}"
                );
            }
        });
    }

    /// The hub and a client it holds a face to, neither handed to the world.
    fn hub_and_client(sim: &Sim) -> [EngineHold<IpEngine>; 2] {
        let hub = sim.open_ip_on(hub_host(), hub_config());
        let at = crate::tests::listened(&hub)
            .pop()
            .expect("one port is bound");
        let _hub_turned = sim.beside(&hub);
        let client = sim.open_ip_on(
            host(3),
            client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xb2),
                    ..asks
                })
                .dial(vec![at]),
        );
        let _client_turned = sim.beside(&client);
        sim.turns_until("the hub to hold the client", || hub.faces_up() == 1);
        sim.turns_to_rest();
        [hub, client]
    }

    /// Wait for the send place of `session`'s face to the peer `zid`.
    fn wait_for_the_place(session: &IpEngine, zid: &[u8]) {
        assert!(
            session.with_place_of_peer(zid, || ()),
            "CONTROL: the session has a face to that peer"
        );
    }

    /// Turn the world once under the hub's lock, the one session it steps `stepped` of
    /// `sessions`, whose step is `step`, handed the session and its peer's zid.
    fn turn_under_the_hubs_lock(
        sim: &Sim,
        sessions: &[EngineHold<IpEngine>; 2],
        stepped: usize,
        step: fn(&IpEngine, &[u8]),
    ) {
        let session = sessions[stepped].clone();
        let peer = wz_capi_port::SessionApi::zid(&*sessions[1 - stepped]);
        let _turned = sim.beside_stepping(
            &sessions[stepped],
            Rc::new(move || step(&session, &peer[..])),
        );
        sessions[0].under_the_lock(turn_beside);
    }

    /// A client stepped inside a call of the hub's that holds the hub's lock waits for its own
    /// face's send place, as it does on a thread of its own. Turned red by a turn that leaves the
    /// hub's marks for the step.
    #[test]
    fn a_session_stepped_inside_anothers_call_waits_for_its_own_place() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let sessions = hub_and_client(&sim);
            turn_under_the_hubs_lock(&sim, &sessions, 1, wait_for_the_place);
        });
    }

    /// A client stepped inside a call of the hub's that waits for its face's send place under its
    /// own lock is failed, as on a thread of its own. Turned red by a turn whose step is not
    /// checked by its own marks.
    #[test]
    #[should_panic(expected = "a lock is waited on under a lock of a later rank: SendPlace")]
    fn a_session_stepped_inside_anothers_call_is_failed_for_its_own_order() {
        let sim = Sim::new(SEEDS[0]);
        let sessions = hub_and_client(&sim);
        turn_under_the_hubs_lock(&sim, &sessions, 1, |session, peer| {
            session.under_the_lock(|| wait_for_the_place(session, peer));
        });
    }

    /// The hub itself stepped inside its own call that holds its lock is failed as it waits for
    /// its face's send place: the marks of a session's own locks are never set aside for it.
    /// Turned red by a turn that sets every caller's marks aside.
    #[test]
    #[should_panic(expected = "a lock is waited on under a lock of a later rank: SendPlace")]
    fn a_session_stepped_inside_its_own_call_is_failed_for_that_calls_locks() {
        let sim = Sim::new(SEEDS[0]);
        let sessions = hub_and_client(&sim);
        turn_under_the_hubs_lock(&sim, &sessions, 0, wait_for_the_place);
    }
}

/// What the checker searches of the hub's close (`wz_host_sync::model`), every schedule of its
/// threads within the search's bound.
#[cfg(all(feature = "threads", feature = "model"))]
mod searches {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
    use wz_host_sync::spawn_fn;
    use wz_runtime_coop::ClockSource as _;
    use wz_session_core::locality::Locality;

    use super::super::sim::{drawn_schedules, every_schedule, Sim};
    use super::{client, hearing, host, hub, put_blocking, KEY};

    /// The key B puts on for C, which the hub routes on its own read.
    const KEY_TO_C: &str = "demo/to-c";

    /// How long, in microseconds of the world's clock, C's link has no room: twenty turns of the
    /// close's drain for the other threads to run beside. Each turn is walked in every schedule, so
    /// a link left without room to the drain's bound costs a search thousands that differ in none.
    /// A link without room to that bound is given up on in `wz_runtime_coop::faces`' test
    /// `a_drain_gives_up_on_a_full_stack_at_its_close_wait_counted_on_its_waits`.
    const ROOM_AFTER_US: u64 = 20_000;

    /// The hub's close beside a step of B and a read of the hub, each on a thread of its own.
    ///
    /// The search opens where the close first waits: its link to C has no room, and the close
    /// drains it with nothing of the hub held. All before that has one order, since the two other threads
    /// start inside that wait (`Sim::beside_withheld_room`), and the world is held still, so no
    /// session is stepped on the close's own thread. B's step hears a put whose callback sends on
    /// the hub's face to C, taking that face's send place, and counts in `sent` the sends made
    /// before the close returned; the hub's read has a put of B's to route to C.
    ///
    /// With `crossed`, a wait each way is planted: the close waits for C's send place under the
    /// hub's lock, held since before the threads start, its marks set aside so that no rank check
    /// ends the run first, and B's callback waits for the hub's lock under that place.
    fn close_beside_a_step_and_a_read(sim: &Sim, sent: &'static AtomicUsize, crossed: bool) {
        static CLOSING: AtomicUsize = AtomicUsize::new(0);
        CLOSING.store(0, Ordering::Relaxed);
        let (hub, hub_at) = hub(sim);
        let b = client(sim, 3, 0xb2, &hub_at);
        let c = client(sim, 4, 0xc3, &hub_at);
        sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
        assert_eq!(hub.route_faces(), 2, "the router holds both faces");
        let _at_c = hearing(&c, KEY_TO_C);
        let c_zid = wz_capi_port::SessionApi::zid(&*c);
        let into = hub.holder().clone();
        b.declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_| {
                    let tried = into.router_try_send_to_peer(&c_zid[..], KEY, b"leg", true);
                    if tried.is_some() {
                        sent.fetch_add(CLOSING.load(Ordering::Relaxed), Ordering::Relaxed);
                    }
                    #[cfg(debug_assertions)]
                    if crossed {
                        let _ = into.with_place_of_peer(&c_zid[..], || into.under_the_lock(|| ()));
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber");
        sim.turns_to_rest();
        let hub_addr = hub_at
            .trim_start_matches("tcp/")
            .parse()
            .expect("the hub's endpoint names its address");
        let to_c = sim
            .dialled_from(host(4), hub_addr)
            .expect("CONTROL: C dialled the hub");
        sim.withhold_room(to_c);
        put_blocking(&hub, KEY, b"to-b");
        put_blocking(&b, KEY_TO_C, b"to-c");
        let started = Rc::new(RefCell::new(Vec::new()));
        let threads = Rc::clone(&started);
        let (stepped, read) = (b.holder().clone(), hub.holder().clone());
        #[cfg(debug_assertions)]
        let closed = hub.holder().clone();
        sim.beside_withheld_room(move || {
            CLOSING.store(1, Ordering::Relaxed);
            let start = || {
                for session in [stepped, read] {
                    let step = spawn_fn(move || {
                        let _ = SessionDrive::step_once(&*session, 0);
                    });
                    threads
                        .borrow_mut()
                        .push(step.expect("the run starts a thread"));
                }
            };
            #[cfg(debug_assertions)]
            if crossed {
                return closed.under_the_lock(|| {
                    start();
                    wz_runtime_coop::sync::RankHeld::on_another_thread(|| {
                        let _ = closed.with_place_of_peer(&c_zid[..], || ());
                    });
                });
            }
            start();
        });
        sim.room_again_at(to_c, sim.clock().now_us().saturating_add(ROOM_AFTER_US));
        sim.held_still(|| SessionDrive::close(&*hub));
        CLOSING.store(0, Ordering::Relaxed);
        let started = started.take();
        assert_eq!(started.len(), 2, "CONTROL: the close waited for C's room");
        for thread in started {
            thread.join();
        }
        assert_eq!(hub.links_held(), 0, "the links went with the close");
    }

    /// The hub's close ends whatever a step of another session and a read of the hub do beside it,
    /// from its first wait on: no schedule `search` makes has the three wait on each other, and
    /// the close leaves no link held. That B's callback sent on the hub's face before the close
    /// returned, in some schedule, is the control.
    fn the_close_ends(
        sent: &'static AtomicUsize,
        search: impl FnOnce(Box<dyn Fn(&Sim) + Sync + Send>),
    ) {
        sent.store(0, Ordering::Relaxed);
        search(Box::new(move |sim| {
            close_beside_a_step_and_a_read(sim, sent, false);
        }));
        assert!(
            sent.load(Ordering::Relaxed) > 0,
            "CONTROL: B's step sent on the hub's face to C before the close returned"
        );
    }

    /// The close ends (`the_close_ends`) in a drawn sample of the schedules, whose reach
    /// `a_wait_each_way_between_the_close_and_a_step_is_found` shows. Turned red by a drain that
    /// waits for a send place another thread holds (`FaceLinks::drain_closes`) where that thread
    /// waits for the hub's lock, as that test plants it.
    #[test]
    fn a_hubs_close_ends_beside_its_own_read_and_a_step_that_sends_on_its_face() {
        static SENT: AtomicUsize = AtomicUsize::new(0);
        the_close_ends(&SENT, |test| drawn_schedules(test));
    }

    /// The close ends (`the_close_ends`) in every schedule of one preemption. A search of minutes,
    /// which Layer C1mc runs by name.
    #[ignore = "minutes long, run by name in Layer C1mc"]
    #[test]
    fn a_hubs_close_ends_in_every_schedule_of_one_preemption() {
        static SENT: AtomicUsize = AtomicUsize::new(0);
        the_close_ends(&SENT, |test| every_schedule(test));
    }

    /// The same three threads with a wait planted each way between the close and B's step are found
    /// to deadlock by the drawn sample, so the searches above reach the schedules a cycle would
    /// show in.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "deadlock: every thread of the run sleeps")]
    fn a_wait_each_way_between_the_close_and_a_step_is_found() {
        static SENT: AtomicUsize = AtomicUsize::new(0);
        drawn_schedules(|sim| close_beside_a_step_and_a_read(sim, &SENT, true));
    }
}
