// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publisher gated on each link by a history queryable of its session (`publisher-link-gate`,
//! `wz_capi_port::SessionApi::gate_write_filter`): each link comes up with the gate closed, and
//! the gate opens for good on that link as the history's callback returns for a query that came
//! over it, or once the session's wait passed after the link's first declarations; a put is not
//! sent on a link whose gate is closed, and each send kept off is counted
//! (`wz_capi_port::SessionApi::write_filter_gate_report`). A history that goes before its
//! publisher opens no gate by an answer from then on, and its publisher reports it gone.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the session
//! dials one router stand-in, and a second beside it where a test reads two links. The clock
//! stands still unless a test moves it.

use std::num::NonZeroU32;

use wz_capi_port::{
    EntityRow, FilterPlane, FilteredPut, GateReport, QueryableSink, Refusal, StatementNotHonoured,
    SubscriberSink, WireKey,
};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

use super::sim::{each_seed, IpEngine, Sim, StandIn};
use super::{CatchAll, Command};
use crate::{CoopConfig, EngineHold, LinkGateWait};

/// The key the gated publisher writes on.
const KEY: &str = "demo/gate/live";

/// The key the history queryable answers on.
const HISTORY: &str = "demo/gate/history/**";

/// A key of the history, which a router's query asks.
const ASKED: &str = "demo/gate/history/a";

/// The wait a test that reads the wait states.
const WAIT_MS: u32 = 50;

/// The session's config with the publishers' gates waiting `wait_ms`, `None` for no wait.
fn waiting(sim: &Sim, wait_ms: Option<u32>) -> CoopConfig {
    CoopConfig {
        link_gate_wait: wait_ms
            .and_then(NonZeroU32::new)
            .map(|ms| LinkGateWait { ms }),
        ..sim.config()
    }
}

/// A session waiting `wait_ms` dialled to one router.
fn on_one_face(sim: &Sim, wait_ms: Option<u32>) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.stand_in(CatchAll::None);
    let config = waiting(sim, wait_ms);
    let policy = crate::engine::resolve_policy(&config);
    let engine = sim.open_ip_under(config, policy);
    sim.reads_until(&engine, "the face to be up", || engine.faces_up() == 1);
    (router, engine)
}

/// A queryable of the session on `key` whose callback answers nothing: a history its publishers
/// are gated by.
fn history(engine: &IpEngine, key: &str) -> EntityRow {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::queryable(
                Locality::Remote,
                false,
                false,
                QueryableSink::shared(|_, _, _| {}),
            ),
        )
        .expect("the engine has queryables in this build")
        .id
}

/// A publisher's write filter on [`KEY`] that asks its peers.
fn publisher(engine: &IpEngine) -> wz_capi_port::FilterId {
    engine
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
        .expect("a session with ids left declares")
        .id
}

/// Each of `routers` declares a subscriber on [`KEY`], so the filter `filter` holds back no put
/// but by its gate.
fn subscribed(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    filter: wz_capi_port::FilterId,
    routers: &[&StandIn],
) {
    for router in routers {
        router.send(Command::DeclareSubscriber(1, KEY));
    }
    sim.reads_until(
        engine,
        "the routers' subscribers to open the filter",
        || !engine.write_filter_active(filter),
    );
    sim.rest(engine);
}

/// A put of the publisher `filter`, sent as far as its gates let it.
fn put(engine: &IpEngine, filter: wz_capi_port::FilterId) {
    let put = engine.publish_filtered(
        filter,
        b"live",
        wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
    );
    assert!(
        matches!(put, FilteredPut::Sent(Ok(_))),
        "a gated put is answered as sent: {put:?}"
    );
}

/// A put on a key no filter names, to every face: sent after a gated put, it reaches a router after
/// that put would have.
fn barrier(engine: &IpEngine) {
    engine
        .publish_on_wire_all(
            "demo/gate/barrier",
            &WireKey::literal(),
            b"barrier",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the links carry");
}

/// The pushes each of `routers` was sent, read once every one of them received a barrier sent
/// after what the test sent and the session rests: each barrier is left out.
fn pushes_after_a_barrier<const N: usize>(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    routers: [&StandIn; N],
) -> [usize; N] {
    let before = routers.map(|router| router.seen(|s| s.pushes));
    barrier(engine);
    sim.reads_until(engine, "every router to receive the barrier", || {
        routers
            .iter()
            .zip(before)
            .all(|(router, before)| router.seen(|s| s.pushes) > before)
    });
    sim.rest(engine);
    routers.map(|router| router.seen(|s| s.pushes) - 1)
}

/// What the publisher `filter`'s gates kept off its links, and whether its history went.
fn report(engine: &IpEngine, filter: wz_capi_port::FilterId) -> Option<GateReport> {
    engine.write_filter_gate_report(filter)
}

/// A link comes up with the gate closed, so the gated put is sent to no router and counted as one
/// send kept off; once the session's wait passed after the link's first declarations the gate is
/// open and the next put is sent. The CONTROL is the barrier, on a key no filter names, which the
/// router receives while the gate is closed. Turned red by a reach that reads no gate
/// (`FaceUp::passes` in `up_wires_on`), a count kept anywhere but the decision
/// (`link_gates::count_kept_off`), or a wait never settled as the session's replay ends
/// (`link_gates::settle`).
#[test]
fn a_link_comes_up_gated_and_opens_once_the_wait_passed() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = on_one_face(&sim, Some(WAIT_MS));
        let queryable = history(&engine, HISTORY);
        let filter = publisher(&engine);
        assert_eq!(engine.gate_write_filter(filter, queryable), Ok(()));
        subscribed(&sim, &engine, filter, &[&router]);
        let [sent] = pushes_after_a_barrier(&sim, &engine, [&router]);
        put(&engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, &engine, [&router]),
            [sent],
            "seed {seed:#x}: the gate is closed"
        );
        assert_eq!(
            report(&engine, filter),
            Some(GateReport {
                held_back: 1,
                history_gone: false
            }),
            "seed {seed:#x}"
        );
        sim.advance_ms(u64::from(WAIT_MS));
        put(&engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, &engine, [&router]),
            [sent + 1],
            "seed {seed:#x}: the wait passed"
        );
        assert_eq!(
            report(&engine, filter).map(|report| report.held_back),
            Some(1),
            "seed {seed:#x}: a put sent counts nothing"
        );
    });
}

/// A history undeclared before its publisher is reported gone, and opens no gate by an answer from
/// then on: a queryable declared after it on the same key answers the router's query and the gate
/// stays closed, until the wait passes. The CONTROL is the report before the history went, which
/// names it present. Turned red by a history whose going is not read (`link_gates::queryable_gone`
/// in `take_entity`), or by histories matched by key rather than by the queryable's id.
#[test]
fn a_history_gone_before_its_publisher_is_reported_and_its_gates_open_by_the_wait_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = on_one_face(&sim, Some(WAIT_MS));
        let queryable = history(&engine, HISTORY);
        let filter = publisher(&engine);
        assert_eq!(engine.gate_write_filter(filter, queryable), Ok(()));
        subscribed(&sim, &engine, filter, &[&router]);
        assert_eq!(
            report(&engine, filter).map(|report| report.history_gone),
            Some(false),
            "CONTROL, seed {seed:#x}"
        );
        let _ = engine.undeclare_entity(queryable);
        let _after = history(&engine, HISTORY);
        sim.rest(&engine);
        router.send(Command::Query(7, ASKED));
        sim.reads_until(&engine, "the new queryable's final", || {
            router.seen(|s| s.answers.contains(&"final"))
        });
        let [sent] = pushes_after_a_barrier(&sim, &engine, [&router]);
        put(&engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, &engine, [&router]),
            [sent],
            "seed {seed:#x}: no answer opens the gate of a history gone"
        );
        assert_eq!(
            report(&engine, filter),
            Some(GateReport {
                held_back: 1,
                history_gone: true
            }),
            "seed {seed:#x}"
        );
        sim.advance_ms(u64::from(WAIT_MS));
        put(&engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, &engine, [&router]),
            [sent + 1],
            "seed {seed:#x}: the wait opens it"
        );
    });
}

/// A session that states no wait refuses a gate by name, and its publisher reports nothing: a link
/// whose history never answers would hold the publisher off it for good. Turned red by a gate set
/// where the session could never open it by the wait (`Session::gate_write_filter`).
#[test]
fn a_session_that_states_no_wait_refuses_a_gate_by_name() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = on_one_face(&sim, None);
        let queryable = history(&engine, HISTORY);
        let filter = publisher(&engine);
        assert_eq!(
            engine.gate_write_filter(filter, queryable),
            Err(Refusal::NotHonoured(StatementNotHonoured::HistoryGate)),
            "seed {seed:#x}"
        );
        assert_eq!(report(&engine, filter), None, "seed {seed:#x}");
    });
}

/// What a gate is refused for by a session that waits, with nothing gated: a history that is no
/// queryable, as the session's close; a publisher gated already, by name; a fifth history while
/// four are named, as a full table, until the publisher of one goes. The CONTROL is the first
/// gate, which stands. Turned red by a gate that reads no table of its history, or a number of a
/// history kept past its last publisher (`link_gates::release` in `unwatch_filter`).
#[test]
fn a_gate_is_refused_where_the_session_cannot_keep_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = on_one_face(&sim, Some(WAIT_MS));
        let subscriber = engine
            .declare_entity_on_wire(
                "demo/gate/heard",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &wz_session_core::sink::SampleRef<'_>| {}),
                ),
            )
            .expect("the session declares a subscriber")
            .id;
        let first = publisher(&engine);
        assert_eq!(
            engine.gate_write_filter(first, subscriber),
            Err(Refusal::Closed),
            "seed {seed:#x}: a subscriber is no history"
        );
        let histories: Vec<EntityRow> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|name| history(&engine, &format!("demo/gate/{name}/**")))
            .collect();
        assert_eq!(
            engine.gate_write_filter(first, histories[0]),
            Ok(()),
            "CONTROL, seed {seed:#x}"
        );
        assert_eq!(
            engine.gate_write_filter(first, histories[1]),
            Err(Refusal::NotHonoured(StatementNotHonoured::HistoryGate)),
            "seed {seed:#x}: gated already"
        );
        let publishers: Vec<_> = histories[1..4]
            .iter()
            .map(|history| {
                let filter = publisher(&engine);
                assert_eq!(engine.gate_write_filter(filter, *history), Ok(()));
                filter
            })
            .collect();
        let fifth = publisher(&engine);
        assert_eq!(
            engine.gate_write_filter(fifth, histories[4]),
            Err(Refusal::TableFull),
            "seed {seed:#x}: four histories named"
        );
        engine.undeclare_write_filter(publishers[0]);
        assert_eq!(
            engine.gate_write_filter(fifth, histories[4]),
            Ok(()),
            "seed {seed:#x}: a history's number goes with its last publisher"
        );
    });
}

/// The tests of two links, the second dialled beside the dial role's (`attach_face`).
#[cfg(feature = "listen")]
mod two_links {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use super::*;

    /// A wait no test lets pass: what a test that reads an answer alone states.
    const NEVER_MS: u32 = 3_600_000;

    /// The second router is another node: a session holds one face for each zid.
    const SECOND_ROUTER_ZID: u8 = 0xc4;

    /// Where the second router accepts.
    const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

    /// A session waiting `wait_ms` dialled to the first router, which then dials the second as a face
    /// of its own, both links up.
    fn on_two_faces(sim: &Sim, wait_ms: u32) -> (StandIn, StandIn, EngineHold<IpEngine>) {
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::None);
        let config = waiting(sim, Some(wait_ms));
        let policy = crate::engine::resolve_policy(&config);
        let engine = sim.open_ip_under(config, policy);
        engine
            .attach_face(&format!("udp/{SECOND_AT}"))
            .expect("the second router is dialled");
        sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
        (first, second, engine)
    }

    /// A query the first router asks of the history opens the publisher's gate on the first link
    /// alone, as the history's callback returns: the gated put reaches the first router and not the
    /// second, whose one send is counted as kept off. The CONTROL is the put before the query, which
    /// reaches neither. Turned red by a callback whose return opens no gate
    /// (`Session::gate_query_returned`), by one that opens every face's, or by a query matched to a
    /// face by another link than the one it came over (`link_gates::tell_query`).
    #[test]
    fn an_answer_of_the_history_opens_the_gate_of_the_link_the_query_came_over() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (first, second, engine) = on_two_faces(&sim, NEVER_MS);
            let queryable = history(&engine, HISTORY);
            let filter = publisher(&engine);
            assert_eq!(engine.gate_write_filter(filter, queryable), Ok(()));
            subscribed(&sim, &engine, filter, &[&first, &second]);
            let [first_sent, second_sent] =
                pushes_after_a_barrier(&sim, &engine, [&first, &second]);
            put(&engine, filter);
            assert_eq!(
                pushes_after_a_barrier(&sim, &engine, [&first, &second]),
                [first_sent, second_sent],
                "CONTROL, seed {seed:#x}: both gates closed"
            );
            first.send(Command::Query(7, ASKED));
            sim.reads_until(&engine, "the history's final", || {
                first.seen(|s| s.answers.contains(&"final"))
            });
            put(&engine, filter);
            assert_eq!(
                pushes_after_a_barrier(&sim, &engine, [&first, &second]),
                [first_sent + 1, second_sent],
                "seed {seed:#x}: the first link's gate alone opened"
            );
            assert_eq!(
                report(&engine, filter).map(|report| report.held_back),
                Some(3),
                "seed {seed:#x}: two sends before the answer, one after"
            );
        });
    }
}
