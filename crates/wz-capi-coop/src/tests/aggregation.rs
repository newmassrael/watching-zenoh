// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's declaration aggregation (`Session::set_declaration_aggregation`): the
//! subscribers an aggregate includes stand on one subscriber declared on the aggregate, and the
//! publishers one includes share one Interest on it, each declared with the first entity under
//! it and retracted with the last, as upstream's session declares them
//! (`zenoh/src/api/session.rs` @ `.aggregated_subscribers`, `.aggregated_publishers`). The
//! world's stand-in records the wire.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list, and what a
//! test finds absent it finds once the session rests (`Sim::rest`).

use std::sync::{Arc, Mutex};

use wz_capi_port::{EntityRow, FilterPlane, SubscriberSink, WireKey};
use wz_open_plan::declaration_aggregation::DeclarationAggregation;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Sim, SimEngine};
use super::CatchAll;
#[cfg(feature = "push")]
use super::Command;
use crate::EngineHold;

/// The aggregation of a session whose subscribers on `demo/**` stand on that one aggregate.
fn subscribers() -> DeclarationAggregation {
    DeclarationAggregation::new(vec!["demo/**".to_owned()], Vec::new())
        .expect("a key expression, in a build that matches inclusion")
}

/// The aggregation of a session whose publishers on `demo/**` share that one aggregate.
fn publishers() -> DeclarationAggregation {
    DeclarationAggregation::new(Vec::new(), vec!["demo/**".to_owned()])
        .expect("a key expression, in a build that matches inclusion")
}

/// A session of `sim` handed `aggregation` before it declares anything.
fn opened(sim: &Sim, aggregation: DeclarationAggregation) -> EngineHold<SimEngine> {
    let engine = sim.open(sim.config());
    assert!(
        engine.set_declaration_aggregation(aggregation),
        "an open session that holds no aggregate takes the plan"
    );
    engine
}

/// Declare a subscriber on `keyexpr` that records the key of each sample it is handed: its row,
/// and what it heard.
fn subscribe(
    engine: &EngineHold<SimEngine>,
    keyexpr: &str,
) -> (EntityRow, Arc<Mutex<Vec<String>>>) {
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let into = heard.clone();
    let row = engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.keyexpr.to_owned());
                }),
            ),
        )
        .expect("the session declares the subscriber")
        .id;
    (row, heard)
}

/// Declare a publisher's write filter on `keyexpr`, asking the peers about their subscribers on
/// its own key as a publisher of the ABI does (`wz-capi-c` `publisher.rs`).
fn publish(engine: &EngineHold<SimEngine>, keyexpr: &str) -> wz_capi_port::FilterId {
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            keyexpr,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(keyexpr),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a row is free")
        .id
}

/// Two subscribers under one aggregate are declared to the peer as one subscriber on the
/// aggregate, each hearing by its own key; the first to go retracts nothing and the last
/// retracts the aggregate's declaration. Turned red by a subscriber told for itself under its
/// aggregate (`EntityAsk::untold` not applied in `declare_row`), by a second aggregate declared
/// where one stands (`Aggregation::join`), or by a retraction told while another subscriber
/// stands on the aggregate (`Left::Shared` in `remove_row`).
#[test]
#[cfg(feature = "push")]
fn subscribers_under_an_aggregate_are_declared_once_on_it_and_retracted_with_the_last() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = opened(&sim, subscribers());
        let (first, heard_first) = subscribe(&engine, "demo/a");
        let (second, heard_second) = subscribe(&engine, "demo/b");
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.subscriber_keys.clone()),
            ["demo/**"],
            "one declaration, on the aggregate"
        );
        let aggregate = router.seen(|s| s.subscribers.clone());

        router.send(Command::Push("demo/b", b"b"));
        sim.reads_until(&engine, "the sample on the second key", || {
            !heard_second.lock().unwrap().is_empty()
        });
        sim.rest(&engine);
        assert_eq!(*heard_second.lock().unwrap(), ["demo/b"]);
        assert!(
            heard_first.lock().unwrap().is_empty(),
            "each hears by its own key"
        );

        engine.undeclare_entity(first);
        sim.rest(&engine);
        assert!(
            router.seen(|s| s.undeclared_subscribers.is_empty()),
            "the aggregate stands for the second"
        );
        engine.undeclare_entity(second);
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.undeclared_subscribers.clone()), aggregate);
    });
}

/// The close takes the subscribers under an aggregate and the aggregate's own row through the one
/// undeclaration, whichever of them its walk reaches first, and lets go of each callback once.
/// The CONTROL is the session before the close, which holds the subscribers' callbacks. Turned
/// red by a close that leaves the aggregate's row or a callback standing, or by one whose second
/// take of the aggregate's row, after the last subscriber under it left it, finds the row again
/// (`Left::Last` in `CoopTables::undo` on a closing session).
#[test]
fn the_close_takes_subscribers_under_an_aggregate_and_the_aggregate() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = opened(&sim, subscribers());
        let (_, first) = subscribe(&engine, "demo/a");
        let (_, second) = subscribe(&engine, "demo/b");
        let (_, apart) = subscribe(&engine, "other/c");
        sim.rest(&engine);
        assert_eq!(
            [&first, &second, &apart].map(Arc::strong_count),
            [2, 2, 2],
            "CONTROL: each row holds its callback"
        );
        wz_capi_port::SessionDrive::close(&*engine);
        assert!(
            engine.read_tables(|tables| tables.first_entity().is_none()),
            "the close emptied the one table of entities, the aggregate's row with it"
        );
        assert_eq!(
            [&first, &second, &apart].map(Arc::strong_count),
            [1, 1, 1],
            "each callback is let go of"
        );
    });
}

/// A subscriber whose aggregate cannot be declared is refused whole: the entity takes the last id,
/// its aggregate finds none, and its row is taken back with its callback let go of and nothing
/// told. With ids again the same subscriber is declared, the aggregate's one declaration the only
/// one the peer was ever told. Turned red by a refused aggregate that leaves the entity's row or
/// its callback standing (`take_back_row` in `Session::declare_row`), or one answered as declared.
#[test]
fn a_subscriber_whose_aggregate_finds_no_id_is_taken_back_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = opened(&sim, subscribers());
        let heard: Arc<Mutex<Vec<String>>> = Arc::default();
        let declare = || {
            let into = heard.clone();
            engine
                .declare_entity_on_wire(
                    "demo/a",
                    WireKey::literal(),
                    None,
                    wz_capi_port::EntityOrder::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push(sample.keyexpr.to_owned());
                        }),
                    ),
                )
                .map(|declared| declared.id)
        };
        engine.entity_ids_from(Some(wz_session_core::wire_id::EntityId::MAX));
        assert_eq!(declare().err(), Some(wz_capi_port::Refusal::NoEntityId));
        assert_eq!(Arc::strong_count(&heard), 1, "the callback was let go of");
        sim.rest(&engine);
        assert!(
            router.seen(|s| s.subscriber_keys.is_empty()),
            "none is told"
        );

        engine.entity_ids_from(Some(7));
        assert!(declare().is_ok(), "CONTROL: with ids again it is declared");
        assert_eq!(Arc::strong_count(&heard), 2, "its callback is held");
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.subscriber_keys.clone()), ["demo/**"]);
        assert!(router.seen(|s| s.undeclared_subscribers.is_empty()));
    });
}

/// The CONTROL of the subscriber aggregate: the same subscribers of a session handed no
/// aggregate are each declared on its own key and each retracted as it goes. Turned red by an
/// aggregate applied where the session holds none.
#[test]
fn subscribers_without_an_aggregate_are_each_declared_and_retracted() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = opened(&sim, DeclarationAggregation::none());
        let (first, _) = subscribe(&engine, "demo/a");
        let (second, _) = subscribe(&engine, "demo/b");
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.subscriber_keys.clone()),
            ["demo/a", "demo/b"]
        );
        let declared = router.seen(|s| s.subscribers.clone());

        engine.undeclare_entity(first);
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.undeclared_subscribers.clone()),
            declared[..1]
        );
        engine.undeclare_entity(second);
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.undeclared_subscribers.clone()), declared);
    });
}

/// A subscriber whose key no aggregate of the list includes is declared on its own key beside
/// the aggregate. Turned red by an aggregate chosen without inclusion
/// (`Aggregation::subscriber_aggregate`).
#[test]
fn a_subscriber_no_aggregate_includes_is_declared_on_its_own_key() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = opened(&sim, subscribers());
        subscribe(&engine, "demo/a");
        subscribe(&engine, "other/a");
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.subscriber_keys.clone()),
            ["demo/**", "other/a"]
        );
    });
}

/// Two publishers under one aggregate share one Interest on the aggregate; the first to go ends
/// nothing and the last ends the Interest. Turned red by a publisher's filter that asks for
/// itself under its aggregate (the open-plan arm of `declare_row`'s write filter), or by the
/// aggregate's filter left standing after the last (`Left::Last` in `unwatch_filter`).
#[test]
fn publishers_under_an_aggregate_share_one_interest_ended_with_the_last() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = opened(&sim, publishers());
        sim.rest(&engine);
        let before = router.seen(|s| s.interest_asks.len());
        let first = publish(&engine, "demo/a");
        let second = publish(&engine, "demo/b");
        sim.rest(&engine);
        let asks =
            |router: &super::sim::StandIn| router.seen(|s| s.interest_asks[before..].to_vec());
        assert_eq!(asks(&router), [Some("demo/**".to_owned())], "one Interest");

        engine.undeclare_write_filter(first);
        sim.rest(&engine);
        assert_eq!(asks(&router).len(), 1, "the Interest stands for the second");
        engine.undeclare_write_filter(second);
        sim.rest(&engine);
        assert_eq!(
            asks(&router),
            [Some("demo/**".to_owned()), None],
            "ended with the last"
        );
    });
}

/// The CONTROL of the publisher aggregate: the same publishers of a session handed no aggregate
/// each ask on their own key and each end their Interest as they go.
#[test]
fn publishers_without_an_aggregate_each_ask_on_their_own_key() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = opened(&sim, DeclarationAggregation::none());
        sim.rest(&engine);
        let before = router.seen(|s| s.interest_asks.len());
        let first = publish(&engine, "demo/a");
        let second = publish(&engine, "demo/b");
        sim.rest(&engine);
        engine.undeclare_write_filter(first);
        engine.undeclare_write_filter(second);
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.interest_asks[before..].to_vec()),
            [
                Some("demo/a".to_owned()),
                Some("demo/b".to_owned()),
                None,
                None
            ]
        );
    });
}

/// A plan is refused while an aggregate's declaration stands, and the one held is kept. Turned
/// red by `Aggregation::set` taking a plan over a standing aggregate.
#[test]
fn a_plan_handed_while_an_aggregate_stands_is_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = opened(&sim, subscribers());
        subscribe(&engine, "demo/a");
        assert!(!engine.set_declaration_aggregation(DeclarationAggregation::none()));
        subscribe(&engine, "demo/b");
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.subscriber_keys.clone()), ["demo/**"]);
    });
}

/// Where the second stand-in listens, which the session attaches a face to.
#[cfg(feature = "listen")]
const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 4)),
    7447,
);

/// A face attached after the first subscriber under an aggregate went is told the aggregate
/// once, and none of the subscribers under it; the CONTROL, with no aggregate, tells the face
/// the subscriber that stands. Turned red by a replay that tells an untold row
/// (`ListenerKind::Samples if row.untold()` in `declared_value`), or that skips the aggregate's
/// table (`DeclaredTable::Aggregates` in `lap_of`).
#[cfg(feature = "listen")]
#[test]
fn a_face_attached_later_is_told_the_aggregate_once() {
    for (aggregation, told) in [
        (subscribers(), "demo/**"),
        (DeclarationAggregation::none(), "demo/b"),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let second = sim.stand_in_as(SECOND_AT, 0xc6, CatchAll::None);
            let engine = sim.open(sim.config().with(|config| crate::CoopConfig {
                max_faces: 2,
                ..config
            }));
            assert!(engine.set_declaration_aggregation(aggregation.clone()));
            let (first, _) = subscribe(&engine, "demo/a");
            subscribe(&engine, "demo/b");
            sim.rest(&engine);
            engine.undeclare_entity(first);
            sim.rest(&engine);
            engine
                .attach_face(&format!("udp/{SECOND_AT}"))
                .expect("the stand-in is dialled");
            sim.steps_until(&engine, 0, "both faces to be up", || engine.faces_up() == 2);
            sim.rest(&engine);
            assert_eq!(second.seen(|s| s.subscriber_keys.clone()), [told]);
        });
    }
}
