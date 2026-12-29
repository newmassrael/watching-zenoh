// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publisher gated on each link by its history (`link-history-gate`,
//! `wz_capi_port::SessionApi::gate_write_filter_links`): a link that comes up after the gate takes
//! none of the publisher's puts until the history queryable's callback returns for a query that
//! came over it, or the publisher's wait passes; a link that stood before the gate is not gated.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the session
//! dials one router stand-in, is gated, and then dials two more, whose links come up gated. The
//! clock stands still unless a test moves it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use wz_capi_port::{
    EngineHolder, EntityRow, FilterId, FilterPlane, FilteredPut, QueryableSink, Refusal,
    StatementNotHonoured, SubscriberSink, WireKey,
};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

use super::sim::{each_seed, IpEngine, Sim, StandIn};
use super::{CatchAll, Command};
use crate::EngineHold;

/// The key the gated publisher writes on.
pub(super) const KEY: &str = "demo/gate/live";

/// The key the history queryable answers on.
pub(super) const HISTORY: &str = "demo/gate/history/**";

/// A key of the history, which a router's query asks.
pub(super) const ASKED: &str = "demo/gate/history/a";

/// The publisher's wait: longer than the world's turns between two readings of a test. A gate is
/// closed for the whole of it, so it is closed at the instant the wait ends and open a
/// millisecond later, and a test of a gate the wait opens reads both.
pub(super) const WAIT_MS: u32 = 2_000;

/// The second and the third router: other nodes, as a session holds one face for each zid.
const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);
const SECOND_ZID: u8 = 0xc4;
const THIRD_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)), 7447);
const THIRD_ZID: u8 = 0xc5;

/// Where a node of several links is dialled beside [`SECOND_AT`] and [`THIRD_AT`].
const FOURTH_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), 7447);
const FIFTH_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 6)), 7447);

pub(super) fn wait() -> NonZeroU32 {
    NonZeroU32::new(WAIT_MS).expect("a wait")
}

/// A queryable of the session on `key` whose callback runs `answer` and replies nothing.
pub(super) fn history(
    engine: &IpEngine,
    key: &str,
    answer: impl Fn() + Send + Sync + 'static,
) -> EntityRow {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Remote,
                false,
                false,
                QueryableSink::shared(move |_, _, _| answer()),
            ),
        )
        .expect("the engine has queryables in this build")
        .id
}

/// A publisher's write filter on [`KEY`] that asks its peers.
pub(super) fn publisher(engine: &IpEngine) -> FilterId {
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

/// A put of the publisher `filter`, sent as far as its gates let it: what it was answered.
fn put(engine: &IpEngine, filter: FilterId) -> FilteredPut {
    engine.publish_filtered(
        filter,
        b"live",
        wz_capi_port::FilteredWrite::Options(&PublishOptions::put()),
    )
}

/// [`put`], answered as sent.
pub(super) fn put_sent(engine: &IpEngine, filter: FilterId) {
    let put = put(engine, filter);
    assert!(
        matches!(put, FilteredPut::Sent(Ok(_))),
        "a gated put is answered as sent: {put:?}"
    );
}

/// The puts each of `routers` was sent so far.
fn pushes_of<const N: usize>(routers: [&StandIn; N]) -> [usize; N] {
    routers.map(|router| router.seen(|s| s.pushes))
}

/// What each of `routers` was sent from now on, read once every one of them received a barrier
/// sent after it, on a key no filter names, and the session rests, the barrier left out.
fn pushes_after_a_barrier<const N: usize>(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    routers: [&StandIn; N],
) -> [usize; N] {
    pushes_since_after_a_barrier(sim, engine, routers, pushes_of(routers))
}

/// What each of `routers` was sent since it had been sent `before`, read as
/// [`pushes_after_a_barrier`] reads it: for a put the session makes while the world turns.
fn pushes_since_after_a_barrier<const N: usize>(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    routers: [&StandIn; N],
    before: [usize; N],
) -> [usize; N] {
    let at_barrier = pushes_of(routers);
    engine
        .publish_on_wire_all(
            "demo/gate/barrier",
            &WireKey::literal(),
            b"barrier",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the links carry");
    sim.reads_until(engine, "every router to receive the barrier", || {
        routers
            .iter()
            .zip(at_barrier)
            .all(|(router, at)| router.seen(|s| s.pushes) > at)
    });
    sim.rest(engine);
    let mut sent = [0; N];
    for ((sent, router), before) in sent.iter_mut().zip(routers).zip(before) {
        *sent = router.seen(|s| s.pushes) - before - 1;
    }
    sent
}

/// The session's three routers: the first dialled at the open, before the gate; the other two
/// dialled once `gate` gated the publisher, their links come up after it. Each router declares a
/// subscriber on [`KEY`], so the filter holds back no put but by its gate.
struct Three {
    first: StandIn,
    second: StandIn,
    third: StandIn,
    engine: EngineHold<IpEngine>,
}

fn on_three_links(sim: &Sim, gate: impl FnOnce(&EngineHold<IpEngine>)) -> Three {
    let first = sim.stand_in(CatchAll::None);
    let second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
    let third = sim.stand_in_as(THIRD_AT, THIRD_ZID, CatchAll::None);
    let config = sim.config();
    let policy = crate::engine::resolve_policy(&config);
    let engine = sim.open_ip_under(config, policy);
    sim.reads_until(&engine, "the first face to be up", || {
        engine.faces_up() == 1
    });
    gate(&engine);
    for at in [SECOND_AT, THIRD_AT] {
        engine
            .attach_face(&format!("udp/{at}"))
            .expect("a router is dialled");
    }
    sim.reads_until(&engine, "three faces to be up", || engine.faces_up() == 3);
    for router in [&first, &second, &third] {
        router.send(Command::DeclareSubscriber(1, KEY));
    }
    sim.rest(&engine);
    Three {
        first,
        second,
        third,
        engine,
    }
}

/// The links that come up after the gate take none of the publisher's puts, the one that stood
/// before it does; a query of the history over the second link opens that link's gate alone as
/// its callback returns, and the wait opens the third's. The CONTROL is the first router, which
/// receives every put. Turned red by a reach that reads no gate (`history_gates::passes` in
/// `up_wires_on`), a link that comes up closing no gate (`link_up` in `bring_up_with`), a
/// callback whose return opens no gate or every gate (`Session::history_returned`), or a
/// deadline never read.
#[test]
fn only_the_link_the_history_answered_opens_and_the_wait_opens_the_rest() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut filter = None;
        let three = on_three_links(&sim, |engine| {
            let queryable = history(engine, HISTORY, || {});
            let gated = publisher(engine);
            assert_eq!(
                engine.gate_write_filter_links(gated, queryable, wait()),
                Ok(())
            );
            filter = Some(gated);
        });
        let Three {
            first,
            second,
            third,
            engine,
        } = &three;
        let filter = filter.expect("gated");
        pushes_after_a_barrier(&sim, engine, [first, second, third]);
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [1, 0, 0],
            "seed {seed:#x}: the links that came up after the gate are closed"
        );
        second.send(Command::Query(7, ASKED));
        sim.reads_until(engine, "the history's final", || {
            second.seen(|s| s.answers.contains(&"final"))
        });
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [1, 1, 0],
            "seed {seed:#x}: the second link's gate alone opened"
        );
        sim.advance_ms(u64::from(WAIT_MS));
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [1, 1, 0],
            "seed {seed:#x}: the third is closed as its wait ends"
        );
        sim.advance_ms(1);
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [1, 1, 1],
            "seed {seed:#x}: the wait opened the third"
        );
    });
}

/// A put that lends its own key and names the gated publisher in its options goes by that
/// publisher's gates, as one its filter names does: to the first router alone while the later
/// links' gates are closed, and to every router once the wait opened them. Once the publisher is
/// undeclared, as a session's close on another thread may do between the program's put and its
/// take, a put that still names it is refused as one of an entity gone and sent nowhere. The CONTROL
/// is a put on the same key that names no publisher, which every router receives. Turned red by a take that reads no gate for a key
/// its caller lends (`Session::key_of`), or that sends for a publisher it holds no more
/// (`Session::gates_of_publisher`).
#[test]
fn a_put_that_lends_its_key_goes_by_the_gates_of_the_publisher_it_names() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut filter = None;
        let three = on_three_links(&sim, |engine| {
            let queryable = history(engine, HISTORY, || {});
            let gated = publisher(engine);
            assert_eq!(
                engine.gate_write_filter_links(gated, queryable, wait()),
                Ok(())
            );
            filter = Some(gated);
        });
        let Three {
            first,
            second,
            third,
            engine,
        } = &three;
        let filter = filter.expect("gated");
        let named = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_publisher(filter);
        let unnamed = PublishOptions::put().with_locality(Locality::Remote);
        let answered = |opts: &PublishOptions<'_>| {
            sim.rest(engine);
            let before = pushes_of([first, second, third]);
            let put = engine.publish_on_wire_all(KEY, &WireKey::literal(), b"live", opts);
            let to = pushes_since_after_a_barrier(&sim, engine, [first, second, third], before);
            (put, to)
        };
        let sent = |opts: &PublishOptions<'_>| {
            let (put, to) = answered(opts);
            assert!(put.is_ok(), "seed {seed:#x}: {put:?}");
            to
        };
        assert_eq!(
            sent(&unnamed),
            [1, 1, 1],
            "CONTROL, seed {seed:#x}: a put that names no publisher goes on every link"
        );
        assert_eq!(
            sent(&named),
            [1, 0, 0],
            "seed {seed:#x}: the links that came up after the gate are closed"
        );
        sim.advance_ms(u64::from(WAIT_MS) + 1);
        assert_eq!(
            sent(&named),
            [1, 1, 1],
            "seed {seed:#x}: the wait opened the gates"
        );
        engine.undeclare_write_filter(filter);
        assert_eq!(
            answered(&named),
            (Err(wz_capi_port::FanoutError::EntityGone), [0, 0, 0]),
            "seed {seed:#x}: the publisher the put names is gone"
        );
    });
}

/// While the history's callback runs for a query of the second link, that link's gate stays
/// closed past the deadline the link came up with: a put the callback makes reaches the first
/// router and the third, whose deadline passed, and NOT the second, over whose link the query
/// came; once the callback returned the next put reaches all three. Turned red by
/// `history_began` that does not close the gate anew (the deadline would open it in the
/// callback), or a put inside the callback read against no gate.
#[test]
fn a_put_the_history_makes_while_it_answers_does_not_leak_onto_the_asking_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let clock = sim.clock();
        // What the callback's put was answered, read once the callback ran.
        let in_callback: Arc<Mutex<Option<FilteredPut>>> = Arc::default();
        let mut filter = None;
        let three = on_three_links(&sim, |engine| {
            let gated = publisher(engine);
            let reach = EngineHold::downgrade(engine);
            let answered = Arc::clone(&in_callback);
            let queryable = history(engine, HISTORY, move || {
                // Past the deadline the links came up with, short of one a callback's own
                // closing sets.
                clock.0.fetch_add(
                    u64::from(WAIT_MS) * 750,
                    std::sync::atomic::Ordering::SeqCst,
                );
                if let Some(engine) = EngineHold::upgrade(&reach) {
                    *answered.lock().unwrap() = Some(put(&engine, gated));
                }
            });
            assert_eq!(
                engine.gate_write_filter_links(gated, queryable, wait()),
                Ok(())
            );
            filter = Some(gated);
        });
        let Three {
            first,
            second,
            third,
            engine,
        } = &three;
        let filter = filter.expect("gated");
        // Half the wait passes before the query: the callback begins short of the deadline.
        sim.advance_ms(u64::from(WAIT_MS) / 2);
        pushes_after_a_barrier(&sim, engine, [first, second, third]);
        // The callback's put reaches the routers while the world turns for the query's answer.
        let before = pushes_of([first, second, third]);
        second.send(Command::Query(7, ASKED));
        sim.reads_until(engine, "the history's final", || {
            second.seen(|s| s.answers.contains(&"final"))
        });
        let answered = in_callback.lock().unwrap().take();
        assert!(
            matches!(answered, Some(FilteredPut::Sent(Ok(_)))),
            "seed {seed:#x}: the callback put: {answered:?}"
        );
        assert_eq!(
            pushes_since_after_a_barrier(&sim, engine, [first, second, third], before),
            [1, 0, 1],
            "seed {seed:#x}: the callback's put kept off the link it answers alone"
        );
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [1, 1, 1],
            "seed {seed:#x}: opened as the callback returned"
        );
    });
}

/// A link of the gated session to `router`, at `at`, up as its `faces`th and the router a
/// subscriber of [`KEY`].
fn attach(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    (router, at): (&StandIn, SocketAddr),
    faces: usize,
) {
    engine
        .attach_face(&format!("udp/{at}"))
        .expect("a router is dialled");
    sim.reads_until(engine, "the face to be up", || engine.faces_up() == faces);
    router.send(Command::DeclareSubscriber(1, KEY));
    sim.rest(engine);
}

/// The link to `router` gone, `faces` left.
fn leave(sim: &Sim, engine: &EngineHold<IpEngine>, router: &StandIn, faces: usize) {
    router.send(Command::Close);
    sim.reads_until(engine, "the face to be lost", || engine.faces_up() == faces);
    sim.rest(engine);
}

/// The history asked over the link of `router`, and answered.
fn ask_history(sim: &Sim, engine: &EngineHold<IpEngine>, router: &StandIn) {
    let finals = || router.seen(|s| s.answers.iter().filter(|a| **a == "final").count());
    let before = finals();
    router.send(Command::Query(7, ASKED));
    sim.reads_until(engine, "the history's final", || finals() > before);
    sim.rest(engine);
}

/// Each link has its own gate, so a second link to a node whose history was answered takes none
/// of the puts until the history is answered over it, and the first link, which stood already,
/// takes each of them all the while; a link that goes takes its own gate with it and no other; and
/// the node's next link is closed anew. The link whose history is being answered as another comes
/// up is `link_gate::publishers`' own test, as nothing steps the session in a callback. The
/// CONTROL is the first router, sent every put. Turned red by a gate kept for each node, closed
/// for every link of it by the one that comes up (`PublisherGates::link_up`) or opened for every
/// one by an answer over another (`PublisherGates::history_began`).
#[test]
fn a_second_link_to_a_node_is_closed_alone_until_its_history_is_answered_over_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let one = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let two = sim.stand_in_as(THIRD_AT, SECOND_ZID, CatchAll::None);
        let three = sim.stand_in_as(FOURTH_AT, SECOND_ZID, CatchAll::None);
        let config = sim.config();
        let policy = crate::engine::resolve_policy(&config);
        let engine = &sim.open_ip_under(config, policy);
        sim.reads_until(engine, "the first face to be up", || engine.faces_up() == 1);
        first.send(Command::DeclareSubscriber(1, KEY));
        let queryable = history(engine, HISTORY, || {});
        let filter = publisher(engine);
        assert_eq!(
            engine.gate_write_filter_links(filter, queryable, wait()),
            Ok(())
        );

        attach(&sim, engine, (&one, SECOND_AT), 2);
        put_sent(engine, filter);
        assert_eq!(pushes_after_a_barrier(&sim, engine, [&first, &one]), [1, 0]);
        ask_history(&sim, engine, &one);
        put_sent(engine, filter);
        assert_eq!(pushes_after_a_barrier(&sim, engine, [&first, &one]), [1, 1]);

        attach(&sim, engine, (&two, THIRD_AT), 3);
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [&first, &one, &two]),
            [1, 1, 0],
            "seed {seed:#x}: the second link is closed, the link that stood is not"
        );
        ask_history(&sim, engine, &one);
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [&first, &one, &two]),
            [1, 1, 0],
            "seed {seed:#x}: an answer over the first link opens the first alone"
        );
        ask_history(&sim, engine, &two);
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [&first, &one, &two]),
            [1, 1, 1],
            "seed {seed:#x}: answered over the second, it opens"
        );
        leave(&sim, engine, &one, 2);
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [&first, &two]),
            [1, 1],
            "seed {seed:#x}: the first went and left the second open"
        );

        attach(&sim, engine, (&three, FOURTH_AT), 3);
        leave(&sim, engine, &two, 2);
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [&first, &three]),
            [1, 0],
            "seed {seed:#x}: the one before it went and left the new one closed"
        );
        sim.advance_ms(u64::from(WAIT_MS));
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [&first, &three]),
            [1, 0],
            "seed {seed:#x}: closed as its wait ends"
        );
        sim.advance_ms(1);
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [&first, &three]),
            [1, 1],
            "seed {seed:#x}: the wait opened it"
        );
        leave(&sim, engine, &three, 1);
        let next = sim.stand_in_as(FIFTH_AT, SECOND_ZID, CatchAll::None);
        attach(&sim, engine, (&next, FIFTH_AT), 2);
        put_sent(engine, filter);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [&first, &next]),
            [1, 0],
            "seed {seed:#x}: the node's next link is closed anew"
        );
    });
}

/// A put of the gated publisher `filter` made with `opts`.
#[cfg(feature = "publish-target")]
fn put_with(engine: &IpEngine, filter: FilterId, opts: &PublishOptions<'_>) -> FilteredPut {
    engine.publish_filtered(filter, b"live", wz_capi_port::FilteredWrite::Options(opts))
}

/// A gate and a node the put names are asked together: a put to the second node alone while its
/// link's gate is closed reaches none, not even the first, whose link is open, and once the wait
/// opened the gate the same put reaches the second alone. The CONTROL is a put to the first node,
/// which its open link carries. Turned red by `FaceWires::reaches_node` that asks the gate and not
/// the node, the node and not the gate, or a reach that asks neither (`Reach::asks_peer`).
#[cfg(feature = "publish-target")]
#[test]
fn a_put_to_a_node_behind_a_closed_gate_reaches_none_until_it_opens() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut filter = None;
        let three = on_three_links(&sim, |engine| {
            let queryable = history(engine, HISTORY, || {});
            let gated = publisher(engine);
            assert_eq!(
                engine.gate_write_filter_links(gated, queryable, wait()),
                Ok(())
            );
            filter = Some(gated);
        });
        let Three {
            first,
            second,
            third,
            engine,
        } = &three;
        let filter = filter.expect("gated");
        let to = |zid| {
            PublishOptions::put()
                .with_target_peer(super::config_zid(zid).expect("the stand-in's id"))
        };
        for (what, node, sent) in [
            ("CONTROL: an open link", super::ROUTER_ZID, [1, 0, 0]),
            ("a closed gate", SECOND_ZID, [0, 0, 0]),
        ] {
            pushes_after_a_barrier(&sim, engine, [first, second, third]);
            assert!(matches!(
                put_with(engine, filter, &to(node)),
                FilteredPut::Sent(Ok(_))
            ));
            assert_eq!(
                pushes_after_a_barrier(&sim, engine, [first, second, third]),
                sent,
                "seed {seed:#x}: {what}"
            );
        }
        sim.advance_ms(u64::from(WAIT_MS));
        put_with(engine, filter, &to(SECOND_ZID));
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [0, 0, 0],
            "seed {seed:#x}: closed as its wait ends"
        );
        sim.advance_ms(1);
        put_with(engine, filter, &to(SECOND_ZID));
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [0, 1, 0],
            "seed {seed:#x}: the gate opened, the named node alone"
        );
    });
}

/// A set one node of which lies behind a closed gate is unreached and sent to none, the first
/// node, whose link is open, among them; once the wait opened the gate the same set is sent to
/// both its nodes and not to the third. The CONTROL is a set of the first node alone, sent while
/// the gates are closed. Turned red by a set judged without its gates (`Session::decide_put`), or
/// by one judged by the first of its nodes.
#[cfg(feature = "publish-targets")]
#[test]
fn a_set_with_a_node_behind_a_closed_gate_is_sent_to_none_until_it_opens() {
    use wz_session_core::peer_target::TargetNodes;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut filter = None;
        let three = on_three_links(&sim, |engine| {
            let queryable = history(engine, HISTORY, || {});
            let gated = publisher(engine);
            assert_eq!(
                engine.gate_write_filter_links(gated, queryable, wait()),
                Ok(())
            );
            filter = Some(gated);
        });
        let Three {
            first,
            second,
            third,
            engine,
        } = &three;
        let filter = filter.expect("gated");
        let set = [super::ROUTER_ZID, SECOND_ZID].map(|zid| {
            super::config_zid(zid)
                .expect("the stand-in's id")
                .to_padded()
        });
        let to = |nodes| {
            put_with(
                engine,
                filter,
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_target_nodes(TargetNodes::new(nodes).expect("a set of nodes")),
            )
        };
        pushes_after_a_barrier(&sim, engine, [first, second, third]);
        let control = to(&set[..1]);
        assert!(
            matches!(control, FilteredPut::Sent(Ok(_))),
            "CONTROL, seed {seed:#x}: {control:?}"
        );
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [1, 0, 0],
            "CONTROL, seed {seed:#x}"
        );
        let short = to(&set);
        assert!(
            matches!(
                short,
                FilteredPut::Sent(Err(wz_capi_port::FanoutError::NotHonoured(
                    StatementNotHonoured::NodesUnreached
                )))
            ),
            "seed {seed:#x}: {short:?}"
        );
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [0, 0, 0],
            "seed {seed:#x}: sent to none"
        );
        sim.advance_ms(u64::from(WAIT_MS));
        let ending = to(&set);
        assert!(
            matches!(
                ending,
                FilteredPut::Sent(Err(wz_capi_port::FanoutError::NotHonoured(
                    StatementNotHonoured::NodesUnreached
                )))
            ),
            "seed {seed:#x}: closed as its wait ends: {ending:?}"
        );
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [0, 0, 0],
            "seed {seed:#x}: sent to none as its wait ends"
        );
        sim.advance_ms(1);
        to(&set);
        assert_eq!(
            pushes_after_a_barrier(&sim, engine, [first, second, third]),
            [1, 1, 0],
            "seed {seed:#x}: the gate opened"
        );
    });
}

/// What a gate is refused for, with nothing gated: a cache that is no queryable, as the session's
/// close; a publisher gated already, by name. The CONTROL is the first gate, which stands. Turned
/// red by a gate that reads no table of its cache, or a second row for one publisher.
#[test]
fn a_gate_is_refused_where_the_session_cannot_keep_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let policy = crate::engine::resolve_policy(&config);
        let engine = sim.open_ip_under(config, policy);
        sim.reads_until(&engine, "the face to be up", || engine.faces_up() == 1);
        let subscriber = engine
            .declare_entity_on_wire(
                "demo/gate/heard",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &wz_session_core::sink::SampleRef<'_>| {}),
                ),
            )
            .expect("the session declares a subscriber")
            .id;
        let filter = publisher(&engine);
        assert_eq!(
            engine.gate_write_filter_links(filter, subscriber, wait()),
            Err(Refusal::Closed),
            "seed {seed:#x}: a subscriber is no history"
        );
        let cache = history(&engine, HISTORY, || {});
        assert_eq!(
            engine.gate_write_filter_links(filter, cache, wait()),
            Ok(()),
            "CONTROL, seed {seed:#x}"
        );
        let other = history(&engine, "demo/gate/other/**", || {});
        assert_eq!(
            engine.gate_write_filter_links(filter, other, wait()),
            Err(Refusal::NotHonoured(StatementNotHonoured::LinkHistory)),
            "seed {seed:#x}: gated already"
        );
    });
}

/// A gated publisher's undeclaration takes its gate with it: its history may then gate another
/// publisher, which it could not while the first stood. Turned red by an undeclaration that leaves
/// the publisher's row among the gates (`PublisherGates::filter_gone` in the engine's undeclaration
/// of a write filter).
#[test]
fn an_undeclared_publisher_leaves_its_history_free_to_gate_another() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let policy = crate::engine::resolve_policy(&config);
        let engine = sim.open_ip_under(config, policy);
        sim.reads_until(&engine, "the face to be up", || engine.faces_up() == 1);
        let first = publisher(&engine);
        let second = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/gate/second",
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some("demo/gate/second"),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        let cache = history(&engine, HISTORY, || {});
        assert_eq!(
            engine.gate_write_filter_links(first, cache, wait()),
            Ok(()),
            "seed {seed:#x}: the first publisher gated"
        );
        assert_eq!(
            engine.gate_write_filter_links(second, cache, wait()),
            Err(Refusal::NotHonoured(StatementNotHonoured::LinkHistory)),
            "CONTROL, seed {seed:#x}: the history gates the first while it stands"
        );
        engine.undeclare_write_filter(first);
        assert_eq!(
            engine.gate_write_filter_links(second, cache, wait()),
            Ok(()),
            "seed {seed:#x}: the first's gate went with it"
        );
    });
}
