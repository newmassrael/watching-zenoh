// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tables of the session's own declarations, lent from its arena at open: each holds as many
//! rows as the limit the open resolved, and the declaration past them is refused before an id is
//! taken, a callback minted or anything sent; a row given back takes the next declaration.
//!
//! Each test that opens a session runs in the simulated world (`tests::sim`) under each seed of
//! its list: the router is the world's stand-in, and what a test finds was not sent it finds once
//! the session rests (`Sim::rest`), where nothing more is coming.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{
    EntityRow, FilterId, FilterPlane, MatchingSink, Refusal, SessionApi, SessionDrive,
    SubscriberSink, WireKey,
};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::limit_binding::{OutsideLimitDomain, Quota};
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::session_tables::EntityKind;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::client_config;
use super::sim::{each_seed, SetClock, Sim, SimEngine};
use super::CatchAll;
use crate::{CoopConfig, CoopLinks, EngineHold, Session};

/// The build's limits with `select` applied. Every build these tests run in lets a test lower a
/// limit; one that keeps a limit to its own value (`WZ_LIMIT_DOMAINS=defaults`, a target with no
/// operating system) refuses the lowering, and the test fails naming the limit rather than passing
/// without having opened the session it is about.
pub(super) fn lowered(
    select: impl FnOnce(&mut SessionLimits) -> Result<(), OutsideLimitDomain>,
) -> SessionLimits {
    let mut limits = SessionLimits::defaults();
    if let Err(refused) = select(&mut limits) {
        panic!("this build refuses the limits the test lowers: {refused}");
    }
    limits
}

/// A session of `sim` open to its stand-in under `limits`.
pub(super) fn open_under(sim: &Sim, limits: SessionLimits) -> EngineHold<SimEngine> {
    sim.open(sim.config().under(limits))
}

/// Counts its own drop.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A subscriber's callback that counts its drop in `dropped`: held by a declaration it is taken
/// into, let go of with one refused.
fn subscriber_sink(dropped: &Arc<AtomicUsize>) -> SubscriberSink {
    let guard = Dropped(dropped.clone());
    SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
        let _held = &guard;
    })
}

pub(super) fn declare_subscriber<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    key: &str,
    dropped: &Arc<AtomicUsize>,
) -> Result<EntityRow, Refusal> {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, subscriber_sink(dropped)),
        )
        .map(|declared| declared.id)
}

/// A queryable's callback that counts its drop in `dropped`, declared on `key` for the peers'
/// queries alone.
#[cfg(feature = "queryable")]
fn declare_queryable(
    engine: &SimEngine,
    key: &str,
    dropped: &Arc<AtomicUsize>,
) -> Result<EntityRow, Refusal> {
    declare_queryable_as(engine, key, false, dropped)
}

/// [`declare_queryable`] of a history cache's queryable with `cache`.
#[cfg(feature = "queryable")]
fn declare_queryable_as(
    engine: &SimEngine,
    key: &str,
    cache: bool,
    dropped: &Arc<AtomicUsize>,
) -> Result<EntityRow, Refusal> {
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::QueryRef;

    let guard = Dropped(dropped.clone());
    let sink = QueryableSink::shared(
        move |_query: &QueryRef<'_>,
              _row: wz_capi_port::QueryRow,
              _queryable: wz_capi_port::QblId| {
            let _held = &guard;
        },
    );
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(Locality::Remote, false, cache, sink),
        )
        .map(|declared| declared.id)
}

/// A liveliness subscriber whose callback counts its drop in `dropped`, declared on `key` with no
/// history.
#[cfg(feature = "liveliness")]
fn declare_liveliness_subscriber(
    engine: &SimEngine,
    key: &str,
    dropped: &Arc<AtomicUsize>,
) -> Result<EntityRow, Refusal> {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    let guard = Dropped(dropped.clone());
    let sink = LivelinessSink::shared(move |_sample: LivelinessSample<'_>| {
        let _held = &guard;
    });
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink),
        )
        .map(|declared| declared.id)
}

/// A write filter that asks for `key`, on `plane`.
fn filter(engine: &SimEngine, plane: FilterPlane, key: &str) -> Result<FilterId, Refusal> {
    engine
        .declare_write_filter(
            plane,
            key,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .map(|declared| declared.id)
}

/// Each declaration asked of a closed session is refused as closed, with its callback let go of and
/// no id taken. The CONTROL is the same declarations while the session is open.
#[test]
fn a_declaration_on_a_closed_session_is_refused_as_closed() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let minted = Arc::new(AtomicUsize::new(0));
        assert!(
            declare_subscriber(&engine, "demo/c/s", &minted).is_ok(),
            "CONTROL"
        );
        assert!(engine.acquire_keyexpr("demo/c/k").is_ok(), "CONTROL");
        SessionDrive::close(&*engine);

        let sink = subscriber_sink(&minted);
        let dropped_before = minted.load(Ordering::SeqCst);
        assert_eq!(
            engine.declare_entity_on_wire(
                "demo/c/s2",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink,)
            ),
            Err(Refusal::Closed)
        );
        assert_eq!(
            minted.load(Ordering::SeqCst),
            dropped_before + 1,
            "the refused sink is let go of"
        );
        assert_eq!(engine.acquire_keyexpr("demo/c/k2"), Err(Refusal::Closed));
        #[cfg(feature = "liveliness")]
        assert_eq!(
            engine
                .declare_entity_on_wire(
                    "demo/c/t",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(())
                )
                .map(|declared| declared.id),
            Err(Refusal::Closed)
        );
    });
}

/// A write filter asked of a closed session is refused as closed: no id stands for it.
#[test]
fn a_write_filter_on_a_closed_session_is_refused_as_closed() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        assert!(
            filter(&engine, FilterPlane::Subscribers, "demo/c/1").is_ok(),
            "CONTROL: the open session declares"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            filter(&engine, FilterPlane::Subscribers, "demo/c/2"),
            Err(Refusal::Closed)
        );
    });
}

/// The plan lends each table of the session's own declarations the value of its limit the open
/// resolved: lowered, its row is the lowered count, and the write filters' row is a publisher's
/// and a querier's each.
#[test]
fn the_plan_lends_each_declaration_table_its_limit() {
    let limits = lowered(|l| {
        l.select_max_subscriptions(Quota::at_most(2))?;
        l.select_max_publishers(Quota::at_most(3))?;
        l.select_max_queriers(Quota::at_most(4))?;
        l.select_max_matching_listeners(Quota::at_most(5))?;
        l.select_max_queryables(Quota::at_most(7))?;
        l.select_max_liveliness_subscriptions(Quota::at_most(3))?;
        l.select_max_declared_keyexprs(Quota::at_most(6))
    });
    let plan = client_config().plan(&limits).expect("lays an arena out");
    let rows = crate::arena::entity_rows(&limits).expect("under the build's");
    let tables = crate::arena::table_rows(&limits).expect("under the build's");
    assert_eq!(rows.of_kind(EntityKind::Subscriber), 2);
    assert_eq!(rows.of_kind(EntityKind::Publisher), 3);
    assert_eq!(rows.of_kind(EntityKind::Querier), 4);
    assert_eq!(rows.of_kind(EntityKind::MatchingListener), 5);
    assert_eq!(
        rows.of_kind(EntityKind::Queryable),
        if cfg!(feature = "queryable") { 7 } else { 0 }
    );
    assert_eq!(
        rows.of_kind(EntityKind::LivelinessSubscriber),
        if cfg!(feature = "liveliness") { 3 } else { 0 }
    );
    assert_eq!(rows.keyexprs, 6);
    // Five matching listeners, each with a filter of its own where a listener may be declared on a
    // key.
    let key_listeners = if cfg!(feature = "key-matching-listener") {
        5
    } else {
        0
    };
    assert_eq!(rows.filters(), Some(7 + key_listeners));
    let count = |part: &str| {
        plan.rows()
            .find(|row| row.part() == part)
            .map(|row| row.count)
    };
    assert_eq!(tables.subscribers, 2);
    assert_eq!(
        count("subscribers"),
        None,
        "a subscriber is a row of the session's one table set"
    );
    assert_eq!(
        count("subscriber declarations"),
        None,
        "a subscriber is one row, the session core's"
    );
    assert_eq!(
        count("key expressions"),
        None,
        "a key expression is one row, the session's table set's"
    );
    assert_eq!(
        tables.queryables,
        if cfg!(feature = "queryable") { 7 } else { 0 },
        "a queryable is a row of the session's one table set, in a build that has them"
    );
    assert_eq!(
        count("queryables"),
        None,
        "the observer keeps no table of queryables beside the session's"
    );
    assert_eq!(
        count("queryable declarations"),
        None,
        "a queryable is one row, the session core's"
    );
    assert_eq!(
        tables.liveliness_subscribers,
        if cfg!(feature = "liveliness") { 3 } else { 0 },
        "a liveliness subscriber is a row of the session's one table set, in a build that has them"
    );
    assert_eq!(
        count("liveliness subscribers"),
        None,
        "the observer keeps no table of liveliness subscribers beside the session's"
    );
    assert_eq!(
        count("liveliness subscriber declarations"),
        None,
        "a liveliness subscriber is one row, the session core's"
    );
    // A build of the region's form holds the session's one table set in its region.
    assert_eq!(count("session tables"), None);
    assert_eq!(tables.keyexprs, 6);
    assert_eq!(tables.key_listeners, key_listeners);
    assert_eq!(
        tables.write_filters(),
        7 + key_listeners,
        "a write filter is a row of the session's one table set, a publisher's, a querier's or a \
         key listener's"
    );
    assert_eq!(tables.matching_listeners, 5);
    assert_eq!(
        count("write filters"),
        None,
        "the engine keeps no table of write filters beside the session's"
    );
    assert_eq!(count("matching listeners"), None);
    assert_eq!(count("interests"), None);
}

/// A matching listener is a row of the one table of entities that widens none of its rows: the
/// callback a row holds is as wide as it is with no listener among its kinds, so the listeners
/// cost the table their own rows and nothing on every other. Turned red by a listener's row (its
/// sink, its filter and its verdict) wider than the widest of the other kinds'.
#[test]
fn a_listener_widens_no_row_of_the_one_table() {
    use wz_session_core::row_callback::Listener;
    use wz_session_core::session_tables::told::NoteOf;
    use wz_session_core::session_tables::{ListenerCallback, Presence, RowCallbacks};
    type Rows = crate::engine::CoopRows<wz_capi_port::PortCallbacks>;
    type Without = Listener<
        <Rows as RowCallbacks>::Subscriber,
        <Rows as RowCallbacks>::LivelinessSubscriber,
        <<Rows as RowCallbacks>::LivelinessPresence as Presence>::Uncalled<NoteOf<Rows>>,
        <Rows as RowCallbacks>::Queryable,
        core::convert::Infallible,
        <<Rows as RowCallbacks>::Told as wz_session_core::session_tables::told::ToldState>::Outlived,
    >;
    assert_eq!(
        core::mem::size_of::<ListenerCallback<Rows>>(),
        core::mem::size_of::<Without>()
    );
}

/// What a token's row keeps of where it stands widens no row of the one table: it lies in the room of
/// a callback, which a token has none of. Turned red by a note wider than the widest callback, or by
/// one kept where a pointer is too narrow for its room.
#[cfg(feature = "liveliness")]
#[test]
fn what_a_token_keeps_of_where_it_stands_widens_no_row() {
    use wz_session_core::row_callback::Listener;
    use wz_session_core::session_tables::{ListenerCallback, RowCallbacks};
    type Rows = crate::engine::CoopRows<wz_capi_port::PortCallbacks>;
    type Bare = Listener<
        <Rows as RowCallbacks>::Subscriber,
        <Rows as RowCallbacks>::LivelinessSubscriber,
        (),
        <Rows as RowCallbacks>::Queryable,
    >;
    assert_eq!(
        core::mem::size_of::<ListenerCallback<Rows>>(),
        core::mem::size_of::<Bare>()
    );
}

/// The subscribers' table at its limit refuses one more: no id, its callback let go of with the
/// refusal, nothing sent. Undeclaring one gives its row back, and the next declaration takes it.
#[test]
fn a_subscriber_past_its_table_is_refused_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_subscriptions(Quota::at_most(2)));
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let dropped = Arc::new(AtomicUsize::new(0));
        let before = router.seen(|s| s.declares);
        let first = declare_subscriber(&engine, "demo/s/1", &dropped).expect("a row is free");
        declare_subscriber(&engine, "demo/s/2", &dropped).expect("the last row is free");
        sim.reads_until(&engine, "the router to see both subscribers", || {
            router.seen(|s| s.declares) >= before + 2
        });
        let seen = router.seen(|s| s.declares);
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "both callbacks are held");

        assert_eq!(
            declare_subscriber(&engine, "demo/s/3", &dropped),
            Err(Refusal::TableFull)
        );
        sim.rest(&engine);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the refused callback goes with the refusal"
        );
        assert_eq!(router.seen(|s| s.declares), seen, "nothing was sent");

        engine.undeclare_entity(first);
        assert!(
            declare_subscriber(&engine, "demo/s/3", &dropped).is_ok(),
            "the row the undeclaration gave back takes the next one"
        );
    });
}

/// A session whose subscribers' table has one row declares and undeclares as many as its program
/// does, past the last its row's handle names apart from the first. Turned red by a row that serves
/// no more once those names are spent.
#[test]
fn a_subscriber_is_declared_past_the_last_name_of_its_row() {
    let sim = Sim::new(1);
    let limits = lowered(|l| l.select_max_subscriptions(Quota::at_most(1)));
    let _router = sim.stand_in(CatchAll::None);
    let engine = open_under(&sim, limits);
    let dropped = Arc::new(AtomicUsize::new(0));
    for at in 0..(u16::MAX as usize) + 4 {
        let row = declare_subscriber(&engine, "demo/s/1", &dropped)
            .unwrap_or_else(|refused| panic!("subscriber {at} is refused: {refused:?}"));
        engine.undeclare_entity(row);
        sim.rest(&engine);
    }
}

/// A key expression takes a row only while no declaration holds it: a second hold on a held key
/// takes none, a new key past the table is refused with nothing sent, and the row comes back
/// when the last hold goes.
#[test]
fn a_key_expression_past_its_table_is_refused_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_declared_keyexprs(Quota::at_most(1)));
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let before = router.seen(|s| s.declares);
        let first = engine.acquire_keyexpr("demo/k/a").expect("a row is free");
        let again = engine
            .acquire_keyexpr("demo/k/a")
            .expect("a held key is held again");
        assert_eq!(
            (crate::tests::held_mapping(&again), again.row()),
            (crate::tests::held_mapping(&first), first.row()),
            "a held key is held again, in its row"
        );
        sim.reads_until(&engine, "the router to see the key", || {
            router.seen(|s| s.declares) > before
        });
        let seen = router.seen(|s| s.declares);

        assert_eq!(engine.acquire_keyexpr("demo/k/b"), Err(Refusal::TableFull));
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.declares), seen, "nothing was sent");
        assert_eq!(engine.keyexpr_declarations().len(), 1);

        first.release(&*engine);
        assert_eq!(
            engine.acquire_keyexpr("demo/k/b"),
            Err(Refusal::TableFull),
            "one hold is left on the first key"
        );
        again.release(&*engine);
        assert!(
            engine.acquire_keyexpr("demo/k/b").is_ok(),
            "the last hold gone, its row takes the next key"
        );
    });
}

/// A key held with its id is named by the id its hold reads at its row, the one the declarations
/// list, and held again by its text under the same id; a closed session refuses it as closed.
/// Turned red by an id read of another row than the hold's, or by a refusal answered with an id.
#[test]
fn a_key_held_with_its_id_is_named_by_the_id_its_hold_reads() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let (hold, id) = engine
            .acquire_keyexpr_id("demo/k/id")
            .expect("a row is free");
        assert_eq!(id, crate::tests::held_mapping(&hold));
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/k/id".to_owned())]
        );
        let (again, same) = engine.acquire_keyexpr_id("demo/k/id").expect("held again");
        assert_eq!(same, id, "the held key is held again under its id");
        drop((hold, again));
        SessionDrive::close(&*engine);
        assert_eq!(
            engine.acquire_keyexpr_id("demo/k/id2"),
            Err(Refusal::Closed)
        );
    });
}

/// The engine is handed a key as the caller's borrow and keeps its own copy in its row: a key read
/// out of a buffer the caller then writes over is declared, listed and held again as it was.
#[test]
fn a_key_handed_as_a_borrow_is_kept_in_the_sessions_own_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let mut buffer = *b"demo/k/borrowed";
        let key = core::str::from_utf8(&buffer).expect("the key is text");
        let id = crate::tests::held_mapping(&engine.acquire_keyexpr(key).expect("a row is free"));
        buffer.copy_from_slice(b"xxxx/x/xxxxxxxx");
        assert_eq!(
            engine.keyexpr_declarations(),
            vec![(id, "demo/k/borrowed".to_owned())],
            "the row holds its own copy of the key"
        );
        assert_eq!(
            engine
                .acquire_keyexpr("demo/k/borrowed")
                .map(|hold| crate::tests::held_mapping(&hold)),
            Ok(id),
            "the held key is held again by its text"
        );
    });
}

/// A publisher's write filter is held to MAX_PUBLISHERS and a querier's to MAX_QUERIERS: one past
/// a plane's count is refused before its Interest is asked, while the other plane still takes
/// its own.
#[test]
fn a_write_filter_past_its_planes_count_is_refused_and_asks_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| {
            l.select_max_publishers(Quota::at_most(1))?;
            l.select_max_queriers(Quota::at_most(1))
        });
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let publisher = filter(&engine, FilterPlane::Subscribers, "demo/p/1")
            .expect("a publisher's row is free");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        let asked = router.seen(|s| s.interests);

        assert_eq!(
            filter(&engine, FilterPlane::Subscribers, "demo/p/2"),
            Err(Refusal::TableFull)
        );
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.interests), asked, "nothing was asked");

        let querier = FilterPlane::Queryables {
            complete_required: false,
        };
        if cfg!(any(feature = "query", feature = "queryable")) {
            assert!(
                filter(&engine, querier, "demo/q/1").is_ok(),
                "a querier's row is its own"
            );
            assert_eq!(
                filter(&engine, querier, "demo/q/2"),
                Err(Refusal::TableFull)
            );
        } else {
            assert_eq!(
                filter(&engine, querier, "demo/q/1"),
                Err(Refusal::NotBuilt),
                "a build without the queryables plane holds no querier's filter"
            );
        }

        engine.undeclare_write_filter(publisher);
        assert!(
            filter(&engine, FilterPlane::Subscribers, "demo/p/2").is_ok(),
            "the row the undeclaration gave back takes the next publisher"
        );
    });
}

/// A session that states no limit takes every publisher the build holds, each on a key of its own the
/// session declared, and every other key the build holds beside them, and refuses the next of each as
/// a full table; a row given back takes it. The router is told each publisher's Interest. Turned red
/// by a table lent fewer rows than the build's bound, or by a place of a row past the words the
/// session keeps of its filters (`filter_verdicts`) or of its rows told (`RowPlaces`).
#[test]
fn a_session_that_states_no_limit_takes_every_publisher_and_key_of_the_build() {
    use wz_session_core::caps;
    let sim = Sim::new(0x5eed_a001);
    let router = sim.stand_in(CatchAll::None);
    let engine = open_under(&sim, SessionLimits::defaults());
    sim.rest(&engine);
    let asked = router.seen(|s| s.interests);
    let mut keys = Vec::new();
    let mut filters = Vec::new();
    for at in 0..caps::MAX_PUBLISHERS.min(caps::MAX_DECLARED_KEYEXPRS) {
        let key = format!("demo/many/{at}");
        keys.push(
            engine
                .acquire_keyexpr(&key)
                .unwrap_or_else(|refused| panic!("key {at}: {refused:?}")),
        );
        filters.push(
            filter(&engine, FilterPlane::Subscribers, &key)
                .unwrap_or_else(|refused| panic!("publisher {at}: {refused:?}")),
        );
        sim.rest(&engine);
    }
    assert_eq!(
        router.seen(|s| s.interests),
        asked + filters.len(),
        "the router is asked for each"
    );
    assert_eq!(
        filter(&engine, FilterPlane::Subscribers, "demo/many/past"),
        Err(Refusal::TableFull)
    );
    for at in keys.len()..caps::MAX_DECLARED_KEYEXPRS {
        keys.push(
            engine
                .acquire_keyexpr(&format!("demo/many/{at}"))
                .unwrap_or_else(|refused| panic!("key {at}: {refused:?}")),
        );
        sim.rest(&engine);
    }
    assert_eq!(
        engine.acquire_keyexpr("demo/many/past").map(drop),
        Err(Refusal::TableFull)
    );
    engine.undeclare_write_filter(filters.pop().expect("a publisher"));
    keys.pop().expect("a key").release(&*engine);
    sim.rest(&engine);
    assert!(engine.acquire_keyexpr("demo/many/past").is_ok());
    assert!(filter(&engine, FilterPlane::Subscribers, "demo/many/past").is_ok());
}

/// A write filter that asks the peers nothing spends an entity id of its own: one that finds none
/// left is refused for it and gives its row back, so with ids again the next filter takes that row
/// in a table of one. Turned red by a refusal that keeps the row, which refuses the next one as a
/// full table.
#[test]
fn a_filter_that_finds_no_id_left_gives_its_row_back() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_publishers(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        fn quiet(engine: &SimEngine) -> Result<FilterId, Refusal> {
            engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/quiet/1",
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .map(|declared| declared.id)
        }
        engine.entity_ids_from(None);
        assert_eq!(quiet(&engine), Err(Refusal::NoEntityId));
        engine.entity_ids_from(Some(7));
        assert!(
            quiet(&engine).is_ok(),
            "the refused filter gave its row back"
        );
        assert_eq!(
            quiet(&engine),
            Err(Refusal::TableFull),
            "CONTROL: the table holds one filter"
        );
    });
}

/// A node that opens again under the zid its config states numbers what it declares apart from what it
/// declared before, so a peer that names an entity by the two takes neither for the other; one whose
/// zid the opening drew, which no session had, numbers it from 1, as zenoh-pico does. Turned red by a
/// session that counts from 1 under a zid it was given (`entities_from`).
#[cfg(any(feature = "group", feature = "advanced"))]
#[test]
fn a_node_that_opens_again_under_its_own_zid_numbers_its_entities_apart() {
    /// More ids than an open and the first Interests of a session take.
    const EARLY: u32 = 16;
    each_seed(|seed| {
        let first_id = |drawn_of: u64, zid| {
            let sim = Sim::new(drawn_of);
            let _router = sim.stand_in(CatchAll::None);
            let mut config = sim.config();
            config.asks.zid = zid;
            let engine = sim.open(config);
            let row = declare_subscriber(&engine, "demo/n/1", &Arc::new(AtomicUsize::new(0)))
                .expect("a row for the subscriber");
            engine.entity_id_of(row).expect("the row stands")
        };
        let own = super::config_zid(0xa1);
        let (first, again) = (first_id(seed, own), first_id(!seed, own));
        assert!(first.abs_diff(again) > EARLY, "{first} and {again}");
        assert!(first > EARLY && again > EARLY, "{first} and {again}");
        let drawn = first_id(seed, None);
        assert!(
            (1..EARLY).contains(&drawn),
            "{drawn}: a zid the opening drew"
        );
    });
}

/// A subscriber that finds no entity id left is refused for it, its sink let go of with the
/// refusal and no row taken, so with ids again it is declared. Turned red by a refusal that keeps
/// the sink, or answers it as a closed session's.
#[test]
fn a_subscriber_that_finds_no_id_left_is_refused_and_lets_its_sink_go() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let dropped = Arc::new(AtomicUsize::new(0));
        engine.entity_ids_from(None);
        assert_eq!(
            declare_subscriber(&engine, "demo/n/1", &dropped),
            Err(Refusal::NoEntityId)
        );
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the refused sink is let go of"
        );
        engine.entity_ids_from(Some(7));
        assert!(
            declare_subscriber(&engine, "demo/n/1", &dropped).is_ok(),
            "CONTROL: with ids again the subscriber is declared"
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "its sink is held");
    });
}

/// The session numbers its declarations of every kind from the one space of upstream's entity id,
/// and hands out the last id there is; from then on each kind is refused for want of one, its
/// callback let go of, where a count that wrapped would hand out an id a standing entity holds. The
/// CONTROL is the subscriber that took the last id, which stands. Turned red by a space that ends
/// before its last id or starts again after it (`EntityIds::next`), or by a kind declared under no
/// id of the space.
#[test]
fn a_session_hands_out_its_last_id_and_then_refuses_every_kind() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let dropped = Arc::new(AtomicUsize::new(0));
        let let_go = || dropped.load(Ordering::SeqCst);
        engine.entity_ids_from(Some(u32::MAX));
        let last = declare_subscriber(&engine, "demo/last/s", &dropped).expect("the last id");
        assert_eq!(engine.entity_id_of(last), Some(u32::MAX));

        assert_eq!(
            declare_subscriber(&engine, "demo/last/s2", &dropped),
            Err(Refusal::NoEntityId)
        );
        assert_eq!(let_go(), 1);
        #[cfg(feature = "queryable")]
        {
            let before = let_go();
            assert_eq!(
                declare_queryable(&engine, "demo/last/q", &dropped),
                Err(Refusal::NoEntityId)
            );
            assert_eq!(let_go(), before + 1);
        }
        #[cfg(feature = "liveliness")]
        {
            let before = let_go();
            assert_eq!(
                declare_liveliness_subscriber(&engine, "demo/last/l", &dropped),
                Err(Refusal::NoEntityId)
            );
            assert_eq!(let_go(), before + 1);
            assert_eq!(
                engine
                    .declare_entity_on_wire(
                        "demo/last/t",
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .map(|declared| declared.id),
                Err(Refusal::NoEntityId)
            );
        }
        assert_eq!(
            filter(&engine, FilterPlane::Subscribers, "demo/last/p"),
            Err(Refusal::NoEntityId)
        );
        assert_eq!(engine.next_entity_id(), None, "a spent space stays spent");
        assert_eq!(
            engine.entity_id_of(last),
            Some(u32::MAX),
            "CONTROL: it stands"
        );
    });
}

/// One kind of the session's own declarations with a callback, as the tests of its id and of the
/// order of its refusals declare it: the limit of its table, its declaration with a sink that
/// counts its drop; every kind is undeclared by the one undeclaration, given the row the
/// declaration answered.
struct CalledKind {
    limit: fn(&mut SessionLimits, Quota) -> Result<(), OutsideLimitDomain>,
    declare: fn(&SimEngine, &str, &Arc<AtomicUsize>) -> Result<EntityRow, Refusal>,
}

/// The subscriber, as [`CalledKind`].
const SUBSCRIBER: CalledKind = CalledKind {
    limit: SessionLimits::select_max_subscriptions,
    declare: declare_subscriber,
};

/// The queryable, as [`CalledKind`].
#[cfg(feature = "queryable")]
const QUERYABLE: CalledKind = CalledKind {
    limit: SessionLimits::select_max_queryables,
    declare: declare_queryable,
};

/// The liveliness subscriber, as [`CalledKind`].
#[cfg(feature = "liveliness")]
const LIVELINESS_SUBSCRIBER: CalledKind = CalledKind {
    limit: SessionLimits::select_max_liveliness_subscriptions,
    declare: declare_liveliness_subscriber,
};

/// A declaration of `kind` answers its row, whose id is the one the tables numbered it by, and
/// that row names it: undeclared by it, the row and its sink are let go of and the row names no
/// id, and a table of one takes the next declaration in the row given back, under an id of its
/// own. The first declaration's row, of an earlier generation of that slot, then names nothing:
/// undeclared by it again, the second stands. `keys` are the two declarations' keys.
fn answers_the_id_its_row_was_numbered_by(kind: &CalledKind, keys: [&str; 2]) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| (kind.limit)(l, Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let dropped = Arc::new(AtomicUsize::new(0));
        engine.entity_ids_from(Some(7));
        let first = (kind.declare)(&engine, keys[0], &dropped).expect("a row is free");
        let first_id = engine.entity_id_of(first).expect("the row stands");
        assert!(first_id >= 7, "numbered by the ids handed out from 7 on");
        engine.undeclare_entity(first);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the undeclaration found the row the declaration answered"
        );
        assert_eq!(engine.entity_id_of(first), None, "the row went with it");
        let second =
            (kind.declare)(&engine, keys[1], &dropped).expect("the row given back is free");
        assert_ne!(
            second, first,
            "the slot given back is taken at a later generation"
        );
        let second_id = engine.entity_id_of(second).expect("the row stands");
        assert!(
            second_id > first_id,
            "the next declaration takes an id of its own"
        );
        engine.undeclare_entity(first);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "a row of an earlier generation names nothing: the second's sink is held"
        );
        assert_eq!(
            engine.entity_id_of(second),
            Some(second_id),
            "and it stands"
        );
    });
}

/// The tables answer a declaration of `kind` its refusals in one order, room first: one that
/// finds its table full is refused as a full table whether or not an id is left, and one that
/// finds a row free and no id left is refused for the id; each one's sink goes with its refusal.
/// `keys` are the declared one's key and the refused one's.
fn answers_a_full_table_before_an_id_is_asked_for(kind: &CalledKind, keys: [&str; 2]) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| (kind.limit)(l, Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let dropped = Arc::new(AtomicUsize::new(0));
        let first = (kind.declare)(&engine, keys[0], &dropped).expect("a row is free");
        engine.entity_ids_from(None);
        assert_eq!(
            (kind.declare)(&engine, keys[1], &dropped),
            Err(Refusal::TableFull)
        );
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the sink refused for the room is let go of"
        );
        engine.undeclare_entity(first);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            2,
            "CONTROL: the undeclaration gave the row back"
        );
        assert_eq!(
            (kind.declare)(&engine, keys[1], &dropped),
            Err(Refusal::NoEntityId)
        );
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            3,
            "the sink refused for the id is let go of"
        );
    });
}

/// A subscriber's declaration answers the id the tables numbered its row by
/// ([`answers_the_id_its_row_was_numbered_by`]). Turned red by an id read anywhere but off the
/// row the tables put the subscriber in.
#[test]
fn a_subscriber_is_answered_the_id_its_row_was_numbered_by() {
    answers_the_id_its_row_was_numbered_by(&SUBSCRIBER, ["demo/i/1", "demo/i/2"]);
}

/// A subscriber that finds its table full is refused as a full table whether or not an id is left
/// ([`answers_a_full_table_before_an_id_is_asked_for`]). Turned red by an id asked for ahead of
/// the tables, which answers a full table as one out of ids.
#[test]
fn a_full_subscribers_table_is_answered_before_an_id_is_asked_for() {
    answers_a_full_table_before_an_id_is_asked_for(&SUBSCRIBER, ["demo/o/1", "demo/o/2"]);
}

/// A queryable's declaration answers the id the tables numbered its row by
/// ([`answers_the_id_its_row_was_numbered_by`]). Turned red by an id read anywhere but off the
/// row the tables put the queryable in.
#[cfg(feature = "queryable")]
#[test]
fn a_queryable_is_answered_the_id_its_row_was_numbered_by() {
    answers_the_id_its_row_was_numbered_by(&QUERYABLE, ["demo/qi/1", "demo/qi/2"]);
}

/// A queryable that finds its table full is refused as a full table whether or not an id is left
/// ([`answers_a_full_table_before_an_id_is_asked_for`]). Turned red by an id asked for ahead of
/// the tables (the queryable's declaration reading `next_entity_id` first).
#[cfg(feature = "queryable")]
#[test]
fn a_full_queryables_table_is_answered_before_an_id_is_asked_for() {
    answers_a_full_table_before_an_id_is_asked_for(&QUERYABLE, ["demo/qo/1", "demo/qo/2"]);
}

/// A liveliness subscriber's declaration answers the id the tables numbered its row by, which its
/// Interest carries ([`answers_the_id_its_row_was_numbered_by`]). Turned red by an id read
/// anywhere but off the row the tables put the subscriber in.
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscriber_is_answered_the_id_its_row_was_numbered_by() {
    answers_the_id_its_row_was_numbered_by(&LIVELINESS_SUBSCRIBER, ["demo/li/1", "demo/li/2"]);
}

/// A liveliness subscriber that finds its table full is refused as a full table whether or not an
/// id is left ([`answers_a_full_table_before_an_id_is_asked_for`]). Turned red by an id asked for
/// ahead of the tables (the liveliness subscriber's declaration reading `next_entity_id` first).
#[cfg(feature = "liveliness")]
#[test]
fn a_full_liveliness_subscribers_table_is_answered_before_an_id_is_asked_for() {
    answers_a_full_table_before_an_id_is_asked_for(
        &LIVELINESS_SUBSCRIBER,
        ["demo/lo/1", "demo/lo/2"],
    );
}

/// The matching listeners' table at its limit refuses one more as a full table, before its Interest
/// is asked; its sink goes with the refusal.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_matching_listener_past_its_table_is_refused_and_asks_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_matching_listeners(Quota::at_most(1)));
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let first_sink: MatchingSink = MatchingSink::shared(|_matching: bool| {});
        let first = engine
            .declare_matching_listener(FilterPlane::Subscribers, "demo/m/1", first_sink, false)
            .expect("a row is free");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        let asked = router.seen(|s| s.interests);

        // The sink holds the one strong count of the token the weak one reads.
        let token = Arc::new(());
        let held = Arc::downgrade(&token);
        let refused_sink: MatchingSink = MatchingSink::shared(move |_matching: bool| {
            let _ = &token;
        });
        let refused = engine.declare_matching_listener(
            FilterPlane::Subscribers,
            "demo/m/2",
            refused_sink,
            false,
        );
        assert_eq!(refused, Err(Refusal::TableFull));
        assert!(
            held.upgrade().is_none(),
            "the refused listener's sink is let go"
        );
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.interests), asked, "nothing was asked");

        engine.undeclare_matching_listener(first);
        let again: MatchingSink = MatchingSink::shared(|_matching: bool| {});
        assert!(
            engine
                .declare_matching_listener(FilterPlane::Subscribers, "demo/m/2", again, false)
                .is_ok(),
            "the row the undeclaration gave back takes the next listener"
        );
    });
}

/// The queryables' table at its limit refuses one more: its callback let go at once, nothing sent.
#[cfg(feature = "queryable")]
#[test]
fn a_queryable_past_its_table_is_refused_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_queryables(Quota::at_most(1)));
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let let_go = Arc::new(AtomicUsize::new(0));
        let before = router.seen(|s| s.declares);
        let first = declare_queryable(&engine, "demo/qbl/1", &let_go).expect("a row is free");
        sim.reads_until(&engine, "the router to see the queryable", || {
            router.seen(|s| s.declares) > before
        });
        let seen = router.seen(|s| s.declares);

        assert_eq!(
            let_go.load(Ordering::SeqCst),
            0,
            "the declared one's callback is held"
        );
        assert_eq!(
            declare_queryable(&engine, "demo/qbl/2", &let_go),
            Err(Refusal::TableFull)
        );
        sim.rest(&engine);
        assert_eq!(
            let_go.load(Ordering::SeqCst),
            1,
            "a refusal lets its callback go at once"
        );
        assert_eq!(router.seen(|s| s.declares), seen, "nothing was sent");

        engine.undeclare_entity(first);
        assert!(
            declare_queryable(&engine, "demo/qbl/2", &let_go).is_ok(),
            "the row given back takes it"
        );
    });
}

/// A history cache's queryable takes a row the open kept for caches while the session's share has
/// one, and past them a row of `MAX_QUERYABLES`, as an application's does; the share is stated
/// within the kept rows and refused past them. Read against the build's `MAX_HISTORY_QUERYABLES`,
/// which keeps none unless the image states some, so a build that keeps none checks that a cache
/// takes the common row as before. Turned red by the arena lending no kept row
/// (`entity_rows` leaving `history_queryables` out of `ArenaPlan::tables`), by the engine
/// declaring a cache's queryable as an application's (`Session::declare_row` dropping the
/// order's `history`), or by a share taken past the kept rows.
#[cfg(feature = "queryable")]
#[test]
fn a_history_cache_takes_a_kept_row_and_then_the_common_one() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_queryables(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let kept = wz_session_core::caps::MAX_HISTORY_QUERYABLES;
        let let_go = Arc::new(AtomicUsize::new(0));
        let state = engine.history_queryables().expect("the session is open");
        assert_eq!(
            (state.reserved, state.share, state.declared),
            (kept, kept, 0),
            "the caches take every row the open kept for them"
        );
        assert_eq!(
            engine.share_history_queryables(kept.saturating_add(1)),
            Err(crate::HistoryShareRefused::PastKept { reserved: kept })
        );
        assert_eq!(
            engine.history_queryables().map(|state| state.share),
            Some(kept),
            "a refused share changes nothing"
        );
        for n in 0..kept {
            declare_queryable_as(&engine, &format!("demo/h/{n}"), true, &let_go)
                .expect("a kept row");
        }
        let past = declare_queryable_as(&engine, "demo/h/past", true, &let_go)
            .expect("past the kept rows, the common row");
        assert_eq!(
            declare_queryable(&engine, "demo/h/app", &let_go),
            Err(Refusal::TableFull),
            "the cache past the share holds the one common row"
        );
        engine.undeclare_entity(past);
        declare_queryable(&engine, "demo/h/app", &let_go).expect("the common row given back");
        assert_eq!(
            engine.history_queryables().map(|state| state.declared),
            Some(kept)
        );
        let none = match kept {
            0 => Err(crate::HistoryShareRefused::PastKept { reserved: 0 }),
            _ => Ok(()),
        };
        assert_eq!(
            engine.share_history_queryables(0),
            none,
            "no share is stated where no row is kept"
        );
        assert_eq!(
            engine.history_queryables().map(|state| state.share),
            Some(0)
        );
        engine.close();
        assert_eq!(
            engine.share_history_queryables(0),
            Err(crate::HistoryShareRefused::Closed),
            "a closed session says so, in a build that keeps no row too"
        );
    });
}

/// The tokens' table at its limit refuses one more, sending nothing.
#[cfg(feature = "liveliness")]
#[test]
fn a_token_past_its_table_is_refused_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_local_tokens(Quota::at_most(1)));
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let first = engine
            .declare_entity_on_wire(
                "demo/t/1",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .map(|declared| declared.id)
            .expect("a row is free");
        sim.reads_until(&engine, "the router to see the token", || {
            router.seen(|s| s.tokens.len()) == 1
        });
        let seen = router.seen(|s| s.declares);

        assert_eq!(
            engine
                .declare_entity_on_wire(
                    "demo/t/2",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(())
                )
                .map(|declared| declared.id),
            Err(Refusal::TableFull)
        );
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.declares), seen, "nothing was sent");
        assert_eq!(router.seen(|s| s.tokens.len()), 1);

        engine.undeclare_entity(first);
        assert!(
            engine
                .declare_entity_on_wire(
                    "demo/t/2",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(())
                )
                .map(|declared| declared.id)
                .is_ok(),
            "the row given back takes it"
        );
    });
}

/// A session whose config states no limit holds as many tokens, and as many liveliness
/// subscribers, as it holds subscribers, each on a key of its own and all at once: a program of
/// upstream's, whose session bounds neither, is refused none of them. The one past each table is
/// refused as before. Turned red by a default of either limit, or of the declared keys', under
/// what the entities need.
#[cfg(feature = "liveliness")]
#[test]
fn a_session_of_no_stated_limit_holds_as_many_tokens_as_subscribers() {
    let held = wz_session_core::caps::MAX_SUBSCRIPTIONS;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let token = |at: usize| {
            engine
                .declare_entity_on_wire(
                    &format!("demo/t/{at}"),
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .map(|declared| declared.id)
        };
        let dropped = Arc::new(AtomicUsize::new(0));
        let watch =
            |at: usize| declare_liveliness_subscriber(&engine, &format!("demo/ls/{at}"), &dropped);
        for at in 0..held {
            assert!(token(at).is_ok(), "token {at} of {held}");
            assert!(watch(at).is_ok(), "liveliness subscriber {at} of {held}");
        }
        sim.reads_until(&engine, "the router to see every token", || {
            router.seen(|s| s.tokens.len()) == held
        });
        assert_eq!(token(held), Err(Refusal::TableFull), "one token more");
        assert_eq!(watch(held), Err(Refusal::TableFull), "one watcher more");
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.tokens.len()), held, "nothing was sent");
    });
}

/// The liveliness subscribers' table at its limit refuses one more: its callback let go of with
/// the refusal, no Interest asked.
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscriber_past_its_table_is_refused_and_asks_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_liveliness_subscriptions(Quota::at_most(1)));
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let dropped = Arc::new(AtomicUsize::new(0));
        let first =
            declare_liveliness_subscriber(&engine, "demo/ls/1", &dropped).expect("a row is free");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        let asked = router.seen(|s| s.interests);

        assert_eq!(
            declare_liveliness_subscriber(&engine, "demo/ls/2", &dropped),
            Err(Refusal::TableFull)
        );
        sim.rest(&engine);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the refused callback goes with the refusal, the declared one is held"
        );
        assert_eq!(router.seen(|s| s.interests), asked, "nothing was asked");

        engine.undeclare_entity(first);
        assert!(
            declare_liveliness_subscriber(&engine, "demo/ls/2", &dropped).is_ok(),
            "the row given back takes it"
        );
    });
}

/// A subscriber and a liveliness subscriber are rows of the one table of entities, each in a slot
/// of its own, each one's row naming its own kind (the CONTROL). Turned red by two kinds kept
/// apart in tables of their own, or a row that leaves out its kind.
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscribers_row_is_a_slot_of_the_one_table() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let plain = Arc::new(AtomicUsize::new(0));
        let live = Arc::new(AtomicUsize::new(0));
        let subscriber = declare_subscriber(&engine, "demo/r/s", &plain).expect("a row is free");
        let liveliness =
            declare_liveliness_subscriber(&engine, "demo/r/l", &live).expect("a row is free");
        assert_ne!(
            subscriber.bits() as u32,
            liveliness.bits() as u32,
            "CONTROL: the two kinds are rows of one table, each in a slot of its own"
        );
        assert_ne!(subscriber, liveliness, "the rows name their kinds");
    });
}

/// One undeclaration retracts every kind (`wz_capi_port::SessionApi::undeclare_entity`), the kind read off
/// the row: a token's row takes the token alone, a liveliness subscriber's its own sink alone and
/// a subscriber's its own, each leaving the others standing; a row retracted already lets nothing
/// go. Turned red by an undeclaration that leaves a kind out (a token, here) or that reads one
/// kind's row as another's.
#[cfg(feature = "liveliness")]
#[test]
fn one_undeclaration_takes_the_entity_of_any_kind_its_row_names() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let plain = Arc::new(AtomicUsize::new(0));
        let live = Arc::new(AtomicUsize::new(0));
        let subscriber = declare_subscriber(&engine, "demo/k/s", &plain).expect("a row is free");
        let liveliness =
            declare_liveliness_subscriber(&engine, "demo/k/l", &live).expect("a row is free");
        let token = engine
            .declare_entity_on_wire(
                "demo/k/t",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .expect("a row is free")
            .id;
        sim.reads_until(&engine, "the router to see the token", || {
            router.seen(|s| s.tokens.len()) == 1
        });
        let dropped = || (plain.load(Ordering::SeqCst), live.load(Ordering::SeqCst));

        engine.undeclare_entity(token);
        assert!(
            engine.entity_id_of(token).is_none(),
            "the token's row takes the token"
        );
        assert_eq!(dropped(), (0, 0), "and no subscriber");
        engine.undeclare_entity(liveliness);
        assert_eq!(
            dropped(),
            (0, 1),
            "the liveliness subscriber's row takes its own sink alone"
        );
        assert!(
            engine.entity_id_of(subscriber).is_some(),
            "the subscriber stands"
        );
        engine.undeclare_entity(token);
        engine.undeclare_entity(liveliness);
        assert_eq!(dropped(), (0, 1), "a row retracted already lets nothing go");
        assert!(
            engine.entity_id_of(subscriber).is_some(),
            "nor does it take the subscriber"
        );
        engine.undeclare_entity(subscriber);
        assert_eq!(dropped(), (1, 1), "the subscriber's row takes it");
    });
}

/// A kind the build keeps no row of is refused with `Refusal::NotBuilt`, its callback let go of
/// with the refusal and nothing declared. Turned red by a declaration that takes the order of a
/// kind the build does not keep into a row of another.
#[cfg(not(feature = "queryable"))]
#[test]
fn a_queryable_in_a_build_without_queryables_is_refused_as_not_built() {
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::QueryRef;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let dropped = Arc::new(AtomicUsize::new(0));
        let guard = Dropped(dropped.clone());
        let sink = QueryableSink::shared(
            move |_query: &QueryRef<'_>,
                  _row: wz_capi_port::QueryRow,
                  _queryable: wz_capi_port::QblId| {
                let _held = &guard;
            },
        );
        let refused = engine
            .declare_entity_on_wire(
                "demo/nq",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(Locality::Remote, false, false, sink),
            )
            .map(|declared| declared.id);
        assert_eq!(refused, Err(Refusal::NotBuilt));
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the callback goes with the refusal"
        );
        let plain = Arc::new(AtomicUsize::new(0));
        assert!(
            declare_subscriber(&engine, "demo/nq/s", &plain).is_ok(),
            "CONTROL: a kind the build keeps is declared"
        );
    });
}

/// A key longer than a row holds (`MAX_KEYEXPR_BYTES`) is refused, before an id is taken, its
/// callback let go of with the refusal, nothing sent; the key of the bound itself is taken.
#[test]
fn a_key_past_its_row_is_refused_and_sends_nothing() {
    use wz_session_core::caps::MAX_KEYEXPR_BYTES;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let dropped = Arc::new(AtomicUsize::new(0));
        let past = "k".repeat(MAX_KEYEXPR_BYTES + 1);
        let before = router.seen(|s| s.declares);
        assert_eq!(
            declare_subscriber(&engine, &past, &dropped),
            Err(Refusal::KeyTooLong)
        );
        assert_eq!(engine.acquire_keyexpr(&past), Err(Refusal::KeyTooLong));
        assert_eq!(
            filter(&engine, FilterPlane::Subscribers, &past),
            Err(Refusal::KeyTooLong)
        );
        sim.rest(&engine);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the refused callback goes with the refusal"
        );
        assert_eq!(router.seen(|s| s.declares), before, "nothing was sent");

        let at = "k".repeat(MAX_KEYEXPR_BYTES);
        assert!(
            declare_subscriber(&engine, &at, &dropped).is_ok(),
            "a key of the bound itself is taken"
        );
    });
}

/// A key past the session's own `MAX_KEYEXPR_BYTES`, lowered under the build's, is refused as one
/// past the build's is, before an id is taken or anything sent, its callback let go of; a key of the
/// session's bound is taken.
#[test]
fn a_key_past_the_sessions_bound_is_refused_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_keyexpr_bytes(Quota::at_most(8)));
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let dropped = Arc::new(AtomicUsize::new(0));
        let past = "demo/k/10";
        let before = router.seen(|s| s.declares);
        assert_eq!(
            declare_subscriber(&engine, past, &dropped),
            Err(Refusal::KeyTooLong)
        );
        assert_eq!(engine.acquire_keyexpr(past), Err(Refusal::KeyTooLong));
        assert_eq!(
            filter(&engine, FilterPlane::Subscribers, past),
            Err(Refusal::KeyTooLong)
        );
        // A listener on the key, in a build that keeps such listeners.
        #[cfg(feature = "key-matching-listener")]
        assert_eq!(
            engine.declare_matching_listener(
                FilterPlane::Subscribers,
                past,
                MatchingSink::shared(|_matching: bool| {}),
                false
            ),
            Err(Refusal::KeyTooLong),
            "a listener on the key is refused for its length"
        );
        sim.rest(&engine);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the refused callback goes with the refusal"
        );
        assert_eq!(router.seen(|s| s.declares), before, "nothing was sent");

        assert!(
            declare_subscriber(&engine, "demo/k/9", &dropped).is_ok(),
            "a key of the session's bound is taken"
        );
    });
}

/// A matching listener's criterion holds its key in place, so a key longer than that is refused
/// for its length before anything is taken or sent, and its sink is let go of.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listener_on_a_key_past_the_criterion_is_refused_for_its_length() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let before = router.seen(|s| s.declares);
        let past = format!(
            "demo/{}",
            "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES)
        );
        let token = Arc::new(());
        let held = Arc::clone(&token);
        let listener = MatchingSink::shared(move |_matching: bool| {
            let _ = &held;
        });
        assert_eq!(
            engine.declare_matching_listener(FilterPlane::Subscribers, &past, listener, false),
            Err(Refusal::KeyTooLong)
        );
        sim.rest(&engine);
        assert_eq!(Arc::strong_count(&token), 1, "the refused sink is let go");
        assert_eq!(router.seen(|s| s.declares), before, "nothing was sent");
    });
}

/// The keyed rows of the session keep their keys in one key arena of `KEY_ARENA_BYTES`: a key
/// that finds no room there is refused as a full table refuses, before an id is taken or anything
/// sent, its callback let go of, and the keys an undeclaration gives back are taken by the next
/// declaration.
#[test]
fn a_key_past_the_key_arena_is_refused_and_a_key_given_back_is_taken_again() {
    use wz_session_core::key_arena::block_bytes;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        // Room for exactly two subscribers of eight-byte keys: each is one row of the session core's
        // table, which keeps its key in one block.
        let room = 2 * block_bytes("demo/k/1".len()).expect("a short key");
        let limits = lowered(|l| l.select_key_arena_bytes(room));
        client_config().plan(&limits).expect("lays an arena out");
        assert_eq!(crate::arena::key_bytes(&limits), Ok(room));
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let dropped = Arc::new(AtomicUsize::new(0));
        let before = router.seen(|s| s.declares);
        let first = declare_subscriber(&engine, "demo/k/1", &dropped).expect("room for a key");
        declare_subscriber(&engine, "demo/k/2", &dropped).expect("room for the second key");
        sim.reads_until(&engine, "the router to see both subscribers", || {
            router.seen(|s| s.declares) >= before + 2
        });
        let seen = router.seen(|s| s.declares);

        assert_eq!(
            declare_subscriber(&engine, "demo/k/3", &dropped),
            Err(Refusal::TableFull)
        );
        // A listener on the key, in a build that keeps such listeners.
        #[cfg(feature = "key-matching-listener")]
        assert_eq!(
            engine.declare_matching_listener(
                FilterPlane::Subscribers,
                "demo/k/3",
                MatchingSink::shared(|_matching: bool| {}),
                false
            ),
            Err(Refusal::TableFull),
            "a key of the bound with no room left in the arena is refused as a full table"
        );
        sim.rest(&engine);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the refused callback goes with the refusal, the two declared are held"
        );
        assert_eq!(router.seen(|s| s.declares), seen, "nothing was sent");

        engine.undeclare_entity(first);
        assert!(
            declare_subscriber(&engine, "demo/k/3", &dropped).is_ok(),
            "the key given back takes it"
        );
    });
}

/// A wild key reaches the router as any other: the tables lent at open canonize it in a working
/// buffer of their own, and a declaration the observer refused would answer `None`, not an id
/// that was never announced.
#[test]
fn a_wild_key_is_declared_and_reaches_the_router() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let dropped = Arc::new(AtomicUsize::new(0));
        let before = router.seen(|s| s.declares);
        declare_subscriber(&engine, "demo/wild/**", &dropped)
            .expect("a wild subscriber is declared");
        sim.reads_until(&engine, "the router to see the wild subscriber", || {
            router.seen(|s| s.declares) > before
        });
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            0,
            "the declared callback is held"
        );
    });
}

/// A key is declared and told as the session is handed it, in a client's session and in a peer's
/// alike: one in canon form that a zenoh-pico peer's own canonizer aborts on (a one-byte chunk
/// between `**` and `*`) and one not in canon form, which only an unchecked view holds, each reach
/// the link under their own text. A key's form is judged where the key is made and nowhere after.
/// Turned red by a session, or a link of it, that judges the key it is told of.
#[test]
fn a_key_is_declared_and_told_as_the_session_is_handed_it() {
    each_seed(|seed| {
        for whatami in [WhatAmI::Client, WhatAmI::Peer] {
            let sim = Sim::new(seed);
            let config = sim.config().with(|config| CoopConfig { whatami, ..config });
            let policy = crate::engine::resolve_policy(&config);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_under(config, policy);
            for text in ["**/a/*", "demo//a"] {
                let seen = router.seen(|s| s.declares);
                let _held = engine
                    .acquire_keyexpr(text)
                    .unwrap_or_else(|why| panic!("{whatami:?}: {text}: {why:?}"));
                sim.reads_until(&engine, "the router to see the declaration", || {
                    router.seen(|s| s.declares) > seen
                });
            }
        }
    });
}

/// A declaration a link refuses fails whole in a client's session, whose one link is every
/// destination it has, and stands in a peer's, nothing taken back from a destination that took
/// it. The link's writer is lost (`Sim::lose_writes_to`): the next declaration's write is
/// dropped, which closes the session's gate, and the ones after it are refused at the gate, at the
/// write of the plan each was decided into where the build writes plans. In the
/// client's session each refusal is the caller's (`Refusal::ExceedsCapacity`, the failed send
/// zenoh-pico's client answers), the callback is let go of, and the row goes back, so as many are
/// refused by the link as the table has rows and not one as past the table. In the peer's the
/// declarations are made and their callbacks held; where a refusal excludes
/// (`declaration-refusal-excludes`) the refusing link leaves the view and is ended, while the
/// client's, whose refused declarations went back whole, stays in it. The CONTROL is the
/// declaration before the loss, made in both. Turned red by a write the link dropped answered as
/// made (`OutboundMessage::told`), by a client's refused declaration kept and reported made
/// (its take-back not reached, under the lock or after a plan's write: `Session::planned_whole`),
/// by a row not given back (a later one refused as
/// `TableFull`), by a peer's declaration failed for one link's refusal (`fails_whole`), by an
/// excluding build that keeps the refusing link (`exclude_refusing`), or by a client's refusal
/// that excludes its one link, the next then made with no link told (`Replays::tell_owed`'s
/// `whole`, `LegRefused::whole_refused`; the face counted as left the view
/// where the refusal is found under the session's lock).
#[cfg(feature = "query")]
#[test]
fn a_declaration_a_link_refuses_fails_a_clients_session_and_stands_in_a_peers() {
    each_seed(|seed| {
        for whatami in [WhatAmI::Client, WhatAmI::Peer] {
            refused_by_the_link(seed, whatami);
        }
    });
}

/// [`a_declaration_a_link_refuses_fails_a_clients_session_and_stands_in_a_peers`] for a session
/// that is `whatami`.
#[cfg(feature = "query")]
fn refused_by_the_link(seed: u64, whatami: WhatAmI) {
    use super::sim::STAND_IN_AT;
    let sim = Sim::new(seed);
    let _router = sim.stand_in(CatchAll::None);
    let limits = lowered(|l| l.select_max_subscriptions(Quota::at_most(3)));
    let engine = sim.open(
        sim.config()
            .with(|config| CoopConfig { whatami, ..config })
            .under(limits),
    );
    let dropped = Arc::new(AtomicUsize::new(0));
    assert!(
        declare_subscriber(&engine, "demo/r/a", &dropped).is_ok(),
        "{whatami:?}: CONTROL: the declaration before the loss is made"
    );
    sim.lose_writes_to(STAND_IN_AT);
    if whatami == WhatAmI::Client {
        for (refused, key) in ["demo/r/b", "demo/r/c", "demo/r/d"].iter().enumerate() {
            assert_eq!(
                declare_subscriber(&engine, key, &dropped),
                Err(Refusal::ExceedsCapacity),
                "{key}: the client's one link refused it, and each row before it went back"
            );
            assert_eq!(
                dropped.load(Ordering::SeqCst),
                refused + 1,
                "{key}: its callback is let go of"
            );
            #[cfg(feature = "declaration-refusal-excludes")]
            assert_eq!(
                engine.excluded_faces(),
                0,
                "{key}: a refusal that fails the declaration whole leaves the link in the view"
            );
        }
        return;
    }
    for key in ["demo/r/b", "demo/r/c"] {
        assert!(
            declare_subscriber(&engine, key, &dropped).is_ok(),
            "{whatami:?}: {key}: the declaration stands"
        );
    }
    assert_eq!(
        dropped.load(Ordering::SeqCst),
        0,
        "their callbacks are held"
    );
    #[cfg(feature = "declaration-refusal-excludes")]
    {
        use wz_capi_port::PeerLists;
        sim.reads_until(&engine, "the refusing link to end", || {
            engine.peer_identities().is_empty()
        });
    }
}

/// A retraction a link refuses ends that link in a peer's session where a refusal excludes, as a
/// declaration it refuses does
/// ([`a_declaration_a_link_refuses_fails_a_clients_session_and_stands_in_a_peers`]): its peer
/// holds what the others no longer do, so it leaves the view, and its return is a join whose
/// transfer repairs what it missed. The link's writer is lost (`Sim::lose_writes_to`): the first
/// retraction's write is dropped, which closes the session's gate, and the second retraction is
/// refused at it. The CONTROL is the link standing after the first retraction. Turned red by a
/// refused retraction that leaves the link up: `at_once::tell`'s exclusion where each change
/// is told as it is made, `exclude_refusing` where the faces are owed what they were not told.
#[cfg(all(feature = "query", feature = "declaration-refusal-excludes"))]
#[test]
fn a_retraction_a_link_refuses_ends_a_peers_link() {
    use super::sim::STAND_IN_AT;
    use wz_capi_port::PeerLists;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        }));
        let dropped = Arc::new(AtomicUsize::new(0));
        let before = router.seen(|s| s.declares);
        let first = declare_subscriber(&engine, "demo/r/a", &dropped).expect("a row is free");
        let second = declare_subscriber(&engine, "demo/r/b", &dropped).expect("a row is free");
        sim.reads_until(&engine, "the router to see both subscribers", || {
            router.seen(|s| s.declares) >= before + 2
        });
        sim.lose_writes_to(STAND_IN_AT);
        engine.undeclare_entity(first);
        assert!(
            !engine.peer_identities().is_empty(),
            "CONTROL, seed {seed:#x}: the dropped retraction's link stands"
        );
        engine.undeclare_entity(second);
        sim.reads_until(&engine, "the refusing link to end", || {
            engine.peer_identities().is_empty()
        });
    });
}

/// When a session makes a declaration of [`a_declaration_with_no_link_to_tell_is_told_the_next`],
/// by what became of its link.
#[cfg(all(feature = "query", feature = "declaration-refusal-excludes"))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Declared {
    /// Never: the CONTROL of what the next link hears of the rest.
    Never,
    /// While the first link was up.
    BeforeTheLoss,
    /// Once the first link failed a retraction, before the session read its end.
    AfterARefusal,
    /// Once the session read the end of the first link.
    AfterTheLoss,
    /// Once the next link's peer opened it, before the session read that it did.
    AsTheNextOpens,
}

/// A declaration a session makes while it has no link to tell is told the next link its redial
/// brings up, as one made before the loss is: the next router hears the same of both, by the
/// counts of its declarations by kind and of its Interests, whether the session read its link's end
/// yet or the next link's handshake is under way. The CONTROL is a session that declares nothing of
/// it, whose next router hears less. Every case is judged before any is reported. Turned red by a
/// declaration such a session answers as made and tells nobody (`Replays::start_replay` passing a
/// row over).
#[cfg(all(feature = "query", feature = "declaration-refusal-excludes"))]
#[test]
fn a_declaration_with_no_link_to_tell_is_told_the_next() {
    use super::sim::STAND_IN_AT;
    /// What the next router hears of a session that declared `told` at `when`, and whether the
    /// session took the declaration.
    fn heard(seed: u64, whatami: WhatAmI, told: Told, when: Declared) -> ([usize; 5], bool) {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            whatami,
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        engine
            .set_replay_pacing(None)
            .expect("every build tells a replay in one turn");
        let dropped = Arc::new(AtomicUsize::new(0));
        let gone = declare_subscriber(&engine, "demo/gone", &dropped).expect("a link takes it");
        let _standing =
            declare_subscriber(&engine, "demo/standing", &dropped).expect("a link takes it");
        let mut made = None;
        if when == Declared::BeforeTheLoss {
            made = Some(told.declare(&engine));
        }
        sim.rest(&engine);
        if when == Declared::AfterARefusal {
            sim.lose_writes_to(STAND_IN_AT);
        }
        engine.undeclare_entity(gone);
        if when == Declared::AfterARefusal {
            // A peer is not told that its link lost a change, so its face leaves the view at the
            // next one, which the closed gate refuses.
            assert_eq!(
                engine.excluded_faces(),
                usize::from(whatami == WhatAmI::Client),
                "CONTROL: {whatami:?}: the link refused it"
            );
            assert_eq!(engine.faces_up(), 1, "CONTROL: its end is not read");
            made = Some(told.declare(&engine));
        } else {
            sim.rest(&engine);
            first.send(super::Command::Close);
        }
        drop(first);
        sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
        sim.take_writes_to(STAND_IN_AT);
        if when == Declared::AfterTheLoss {
            made = Some(told.declare(&engine));
        }
        let next = sim.stand_in(CatchAll::None);
        if when == Declared::AsTheNextOpens {
            sim.steps_with_time(&engine, 10, "the router to open the next link", || {
                next.establishes_unread()
            });
            assert_eq!(engine.faces_up(), 0, "CONTROL: the session has not read it");
            made = Some(told.declare(&engine));
            next.thaw();
        }
        sim.steps_with_time(&engine, 10, "the next link to come up", || {
            engine.faces_up() == 1
        });
        sim.rest(&engine);
        let heard = next.seen(|seen| {
            [
                seen.declares,
                seen.interests,
                seen.keyexprs.len(),
                seen.subscribers.len(),
                #[cfg(feature = "queryable")]
                seen.queryables.len(),
                #[cfg(not(feature = "queryable"))]
                0,
            ]
        });
        (heard, made.is_none_or(|made| made.is_ok()))
    }
    each_seed(|seed| {
        let mut untold = std::vec::Vec::new();
        for whatami in [WhatAmI::Client, WhatAmI::Peer] {
            for &told in Told::EVERY {
                let (without, _) = heard(seed, whatami, told, Declared::Never);
                let (want, taken) = heard(seed, whatami, told, Declared::BeforeTheLoss);
                assert!(taken, "CONTROL: {whatami:?} {told:?}: a link takes it");
                assert_ne!(
                    want, without,
                    "CONTROL: {whatami:?} {told:?}: the next link hears one made before the loss"
                );
                for when in [
                    Declared::AfterARefusal,
                    Declared::AfterTheLoss,
                    Declared::AsTheNextOpens,
                ] {
                    let (got, taken) = heard(seed, whatami, told, when);
                    if !taken || got != want {
                        untold.push((whatami, told, when, taken, got, want));
                    }
                }
            }
        }
        assert!(
            untold.is_empty(),
            "seed {seed:#x}: (who, what, when, taken, heard, want): {untold:#?}"
        );
    });
}

/// A client's one link that refused a retraction left the view, as one that refused a get's leg
/// did, so a declaration made before the link is gone is told to no link and stands for its next
/// one, in every form of the session. The link's writer is lost (`Sim::lose_writes_to`), which
/// drops the retraction's write. The CONTROL is the link in the view before it. Turned red by a refused
/// retraction that ends the link and leaves its face in the view (`at_once::tell` where each change
/// is told as it is made): the declaration is sent on the ended link, whose refusal fails it whole.
#[cfg(all(feature = "query", feature = "declaration-refusal-excludes"))]
#[test]
fn a_clients_declaration_after_a_refused_retraction_waits_for_the_next_link() {
    use super::sim::STAND_IN_AT;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            whatami: WhatAmI::Client,
            ..config
        }));
        let dropped = Arc::new(AtomicUsize::new(0));
        let before = router.seen(|s| s.declares);
        let first = declare_subscriber(&engine, "demo/r/a", &dropped).expect("a row is free");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > before
        });
        sim.lose_writes_to(STAND_IN_AT);
        assert_eq!(
            engine.excluded_faces(),
            0,
            "CONTROL: the link is in the view before the retraction"
        );
        engine.undeclare_entity(first);
        let third = declare_subscriber(&engine, "demo/r/c", &dropped);
        assert!(third.is_ok(), "the declaration stands: {third:?}");
        assert_eq!(
            engine.excluded_faces(),
            1,
            "the link that refused the retraction left the view"
        );
    });
}

/// A client's one link that refused a declaration of its replay left the view, as one that refused
/// a retraction did ([`a_clients_declaration_after_a_refused_retraction_waits_for_the_next_link`]),
/// so a declaration made before the link is gone is told to no link and stands for its next one.
/// The link's writer is lost (`Sim::lose_writes_to`) once the router opened it and before the
/// session read that it did, which drops the write of the replay's declarations. The CONTROL is the link not up when its writer is lost.
/// Turned red by a refused replay that ends the link and leaves its face in the view
/// (`at_once::transfer` where each change is told as it is made).
#[cfg(all(feature = "query", feature = "declaration-refusal-excludes"))]
#[test]
fn a_clients_declaration_after_a_refused_replay_waits_for_the_next_link() {
    use super::sim::STAND_IN_AT;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            whatami: WhatAmI::Client,
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let dropped = Arc::new(AtomicUsize::new(0));
        let before = router.seen(|s| s.declares);
        for key in ["demo/r/a", "demo/r/b"] {
            declare_subscriber(&engine, key, &dropped).expect("a row is free");
        }
        sim.reads_until(&engine, "the router to see both subscribers", || {
            router.seen(|s| s.declares) >= before + 2
        });
        engine
            .set_replay_pacing(None)
            .expect("every build tells a replay in one turn");
        router.send(super::Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
        let next = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 10, "the router to open the next link", || {
            next.establishes_unread()
        });
        assert_eq!(engine.faces_up(), 0, "CONTROL: the session has not read it");
        sim.lose_writes_to(STAND_IN_AT);
        sim.reads_until(&engine, "the link to come up", || engine.faces_up() == 1);
        let third = declare_subscriber(&engine, "demo/r/c", &dropped);
        assert!(third.is_ok(), "the declaration stands: {third:?}");
        assert_eq!(
            engine.excluded_faces(),
            1,
            "the link that refused the replay left the view"
        );
    });
}

/// A declaration a stream that ended refuses fails whole in a client's session and stands in a
/// peer's, as one a datagram link refuses does
/// ([`a_declaration_a_link_refuses_fails_a_clients_session_and_stands_in_a_peers`]). The stream is
/// left to its receive to end, so the face stays up; it is out of the view once a change found the end,
/// and the next declaration stands in both, for the next link to be told. The CONTROL is the
/// declaration made before the end. Turned red by a refusal of an ended stream the operation is not
/// told of, in a form that writes it under the session's lock (`Replays::tell_owed`), by a face
/// left in the view, whose closed gate refuses the next (`Replay::sends_ended`), and by a link
/// ended before its receive (`replay::ended_stream`).
#[cfg(all(feature = "query", feature = "declaration-refusal-excludes"))]
#[test]
fn a_declaration_an_ended_stream_refuses_fails_a_clients_session_and_stands_in_a_peers() {
    use super::sim::STAND_IN_AT;
    each_seed(|seed| {
        for whatami in [WhatAmI::Client, WhatAmI::Peer] {
            let sim = Sim::new(seed);
            let _router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
            let engine = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig { whatami, ..config })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            let dropped = Arc::new(AtomicUsize::new(0));
            assert!(
                declare_subscriber(&engine, "demo/r/a", &dropped).is_ok(),
                "{whatami:?}: CONTROL: the declaration before the end is made"
            );
            sim.end_stream_at(STAND_IN_AT);
            let before = dropped.load(Ordering::SeqCst);
            let refused = declare_subscriber(&engine, "demo/r/b", &dropped);
            if whatami == WhatAmI::Client {
                assert_eq!(
                    refused,
                    Err(Refusal::ExceedsCapacity),
                    "the client's one link refused it"
                );
            } else {
                assert!(refused.is_ok(), "{whatami:?}: the declaration stands");
            }
            assert_eq!(
                dropped.load(Ordering::SeqCst) - before,
                usize::from(whatami == WhatAmI::Client),
                "{whatami:?}: a callback is let go of where its declaration failed"
            );
            // A peer is told no loss of one link, so its face leaves the view at the next change.
            assert_eq!(
                (engine.excluded_faces(), engine.faces_up()),
                (usize::from(whatami == WhatAmI::Client), 1),
                "{whatami:?}: a client's is out of the view, and left to its receive"
            );
            let next = declare_subscriber(&engine, "demo/r/c", &dropped);
            assert!(next.is_ok(), "{whatami:?}: no link refuses it: {next:?}");
            assert_eq!(
                (engine.excluded_faces(), engine.faces_up()),
                (1, 1),
                "{whatami:?}: out of the view, and left to its receive"
            );
        }
    });
}

/// A key expression declaration a link refuses fails whole in a client's session and stands in a
/// peer's, as an entity's does
/// ([`a_declaration_a_link_refuses_fails_a_clients_session_and_stands_in_a_peers`]). The link's
/// writer is lost (`Sim::lose_writes_to`): the next key's write is dropped, which closes the
/// session's gate, and the one after it is refused at the gate: as each is sent, under the
/// session's lock, where the build writes no plans, or at the write of the plan it was decided
/// into, after the lock. In the client's session the hold is refused
/// (`Refusal::ExceedsCapacity`) and the key's block goes back; in the peer's the keys are held.
/// The session is paced, so a refusal keeps its replay. The CONTROL is the key before the loss,
/// held in both. Turned red by a write the link dropped answered as made (`OutboundMessage::told`),
/// by a refusal at a plan's write the hold is not told of
/// (`Session::planned_whole`, `Legs::fails_whole_at_write`), by a client's refused key kept, or
/// by a peer's key failed for one link's refusal.
#[test]
fn a_key_a_link_refuses_fails_a_clients_hold_and_stands_in_a_peers() {
    each_seed(|seed| {
        for whatami in [WhatAmI::Client, WhatAmI::Peer] {
            key_refused_by_the_link(seed, whatami);
        }
    });
}

/// [`a_key_a_link_refuses_fails_a_clients_hold_and_stands_in_a_peers`] for a session that is
/// `whatami`.
fn key_refused_by_the_link(seed: u64, whatami: WhatAmI) {
    use super::sim::STAND_IN_AT;
    use wz_session_core::replay_pacing::ReplayPacing;
    let sim = Sim::new(seed);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config().with(|config| CoopConfig { whatami, ..config }));
    // Paced, with a refused turn tried again and never given up, so a refusal keeps the replay
    // rather than giving it up with the link.
    if ReplayPacing::REACHABLE {
        engine
            .set_replay_pacing(
                ReplayPacing::new(1, 50).and_then(|pace| pace.with_refusal(10, 0).ok()),
            )
            .expect("CONTROL: a build that reaches a pace takes one");
    }
    let _first = engine
        .acquire_keyexpr("demo/kr/a")
        .unwrap_or_else(|why| panic!("{whatami:?}: CONTROL: the first key is held: {why:?}"));
    sim.lose_writes_to(STAND_IN_AT);
    for key in ["demo/kr/b", "demo/kr/c"] {
        let used = engine.key_counts().used;
        let refused = engine.acquire_keyexpr(key);
        if whatami == WhatAmI::Client {
            assert_eq!(
                refused.err(),
                Some(Refusal::ExceedsCapacity),
                "{key}: the client's one link refused it"
            );
            assert_eq!(
                engine.key_counts().used,
                used,
                "{key}: the refused key keeps no block"
            );
        } else {
            assert!(refused.is_ok(), "{whatami:?}: {key}: the key stands");
            assert!(
                engine.key_counts().used > used,
                "{whatami:?}: {key}: the key keeps its block"
            );
        }
    }
}

/// A client's key declared again as its link's writes fail: refused where the session tells it again
/// (`redeclared-key-announce`), that send being lost; and where it tells it once, made with nothing
/// sent if the link took the first declaration, whose peer holds the key, and refused if the first
/// was still owed for want of room, so no peer does. The CONTROL is the key made and declared again
/// with a link that takes both. A build that tells each change as it is made refuses the first for
/// want of room, and the second for the link. Turned red by a declaration told again whose link's
/// refusal is not its answer (`Replays::announce_again`), or by one of a key no link took answered
/// as made (`Replays::declared_again`).
#[test]
fn a_key_declared_again_answers_whether_its_peer_holds_it() {
    use super::sim::STAND_IN_AT;
    use wz_session_core::policy::RedeclaredKeyAnnounce;
    #[cfg(wz_owes_answers)]
    const ROOMS: &[bool] = &[true, false];
    #[cfg(not(wz_owes_answers))]
    const ROOMS: &[bool] = &[true];
    each_seed(|seed| {
        for announce in [RedeclaredKeyAnnounce::Once, RedeclaredKeyAnnounce::Again] {
            for &room in ROOMS {
                let sim = Sim::new(seed);
                let _router = sim.stand_in(CatchAll::None);
                let config = sim.config().with(|config| CoopConfig {
                    whatami: WhatAmI::Client,
                    ..config
                });
                let mut policy = crate::engine::resolve_policy(&config);
                policy
                    .select_redeclared_key_announce(announce)
                    .expect("a test build's domain holds every value");
                let engine = sim.open_under(config, policy);
                #[cfg(wz_owes_answers)]
                if !room {
                    // A session that waits for room between two asks of its own reaches the end of
                    // its wait on the world's clock, which nothing else here moves.
                    #[cfg(wz_told_at_once)]
                    sim.spend_idle_waits();
                    sim.withhold_datagram_room(STAND_IN_AT);
                }
                let first = engine.acquire_keyexpr("demo/again");
                if room {
                    assert!(
                        first.is_ok() && engine.acquire_keyexpr("demo/again").is_ok(),
                        "CONTROL: a link that takes both, {announce:?}"
                    );
                }
                #[cfg(wz_owes_answers)]
                if !room {
                    sim.give_datagram_room(STAND_IN_AT);
                }
                sim.lose_writes_to(STAND_IN_AT);
                let used = engine.key_counts().used;
                let refused = announce == RedeclaredKeyAnnounce::Again || !room;
                assert_eq!(
                    engine.acquire_keyexpr("demo/again").err(),
                    refused.then_some(Refusal::ExceedsCapacity),
                    "{announce:?}, room {room}: seed {seed:#x}"
                );
                assert_eq!(
                    engine.key_counts().used,
                    used,
                    "{announce:?}, room {room}: the key declared again takes no block of its own"
                );
            }
        }
    });
}

/// What a session declares, each told its link in one message of its own.
#[derive(Clone, Copy, Debug)]
enum Told {
    Key,
    Subscriber,
    #[cfg(feature = "queryable")]
    Queryable,
    #[cfg(feature = "liveliness")]
    Token,
    #[cfg(feature = "liveliness")]
    LivelinessSubscriber,
    Filter,
}

/// A declaration of [`Told`] that was made, by what undeclares it.
enum Made {
    Key(wz_session_core::session_tables::KeyHold),
    Entity(EntityRow),
    Filter,
}

impl Told {
    const EVERY: &[Self] = &[
        Self::Key,
        Self::Subscriber,
        #[cfg(feature = "queryable")]
        Self::Queryable,
        #[cfg(feature = "liveliness")]
        Self::Token,
        #[cfg(feature = "liveliness")]
        Self::LivelinessSubscriber,
        Self::Filter,
    ];

    /// Declare it on a key of its own.
    fn declare(self, engine: &SimEngine) -> Result<Made, Refusal> {
        let dropped = Arc::new(AtomicUsize::new(0));
        let key = "demo/unsent";
        match self {
            Self::Key => engine.acquire_keyexpr(key).map(Made::Key),
            Self::Subscriber => declare_subscriber(engine, key, &dropped).map(Made::Entity),
            #[cfg(feature = "queryable")]
            Self::Queryable => declare_queryable(engine, key, &dropped).map(Made::Entity),
            #[cfg(feature = "liveliness")]
            Self::Token => engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .map(|declared| Made::Entity(declared.id)),
            #[cfg(feature = "liveliness")]
            Self::LivelinessSubscriber => {
                declare_liveliness_subscriber(engine, key, &dropped).map(Made::Entity)
            }
            Self::Filter => filter(engine, FilterPlane::Subscribers, key).map(|_| Made::Filter),
        }
    }
}

/// Every declaration of a client's session, and every undeclaration that answers, whose one
/// message its link drops answers the failed send in the call itself, as zenoh-pico's client
/// answers it from the send: the declaration refused, the undeclaration
/// `Retraction::Unsent`. The link's writer is lost (`Sim::lose_writes_to`) before the one message,
/// in a world of its own, so no message before it closed the session's gate. A write filter's
/// undeclaration answers nothing, as zenoh-pico's reads no answer of its send. The CONTROL is each
/// declared and undeclared on a link that takes its messages. Turned red by a message whose sender
/// is not told its link failed it (`OutboundMessage::told`), by a refused ask of a liveliness
/// subscriber that fails nothing (`Declarations::ask_liveliness_subscriber`), by a refused
/// retraction the undeclaration is not told of (`Legs::retraction_unsent`, `MadeRows::whole`), or by
/// a link that ended told for what a stack said of another send
/// (`SessionLinkActions::note_send_failed`).
#[test]
fn a_clients_one_message_a_link_drops_is_the_calls_own_answer() {
    use super::sim::STAND_IN_AT;
    /// Which message the link drops.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Lost {
        Nothing,
        Declaration,
        Undeclaration,
    }
    each_seed(|seed| {
        for &told in Told::EVERY {
            for lost in [Lost::Nothing, Lost::Declaration, Lost::Undeclaration] {
                let sim = Sim::new(seed);
                let _router = sim.stand_in(CatchAll::None);
                let engine = sim.open(sim.config().with(|config| CoopConfig {
                    whatami: WhatAmI::Client,
                    ..config
                }));
                if lost == Lost::Declaration {
                    sim.lose_writes_to(STAND_IN_AT);
                }
                #[cfg(feature = "call-cause")]
                another_send_refused();
                let made = match told.declare(&engine) {
                    Ok(made) => made,
                    Err(why) => {
                        assert_eq!(
                            (lost, why),
                            (Lost::Declaration, Refusal::ExceedsCapacity),
                            "{told:?}: seed {seed:#x}"
                        );
                        // The link's writer is gone, and the call tells it.
                        #[cfg(feature = "call-cause")]
                        assert_eq!(noted(), Some(WRITER_GONE), "{told:?}: seed {seed:#x}");
                        continue;
                    }
                };
                assert_ne!(
                    lost,
                    Lost::Declaration,
                    "{told:?}: seed {seed:#x}: a declaration its link dropped was answered as made"
                );
                if lost == Lost::Undeclaration {
                    sim.lose_writes_to(STAND_IN_AT);
                }
                #[cfg(feature = "call-cause")]
                another_send_refused();
                let unsent = match made {
                    Made::Key(hold) => hold.release(&*engine),
                    Made::Entity(row) => engine.undeclare_entity(row),
                    Made::Filter => continue,
                } == wz_capi_port::Retraction::Unsent;
                assert_eq!(
                    unsent,
                    lost == Lost::Undeclaration,
                    "{told:?}: {lost:?}: seed {seed:#x}"
                );
                #[cfg(feature = "call-cause")]
                if unsent {
                    engine.note_refusing_links();
                    assert_eq!(noted(), Some(WRITER_GONE), "{told:?}: seed {seed:#x}");
                }
            }
        }
    });
}

/// The stack under some other link refused a send of the calling thread's that nothing answered, a
/// keep-alive's say: what it said is that send's alone.
#[cfg(feature = "call-cause")]
fn another_send_refused() {
    use wz_session_core::link::{LinkCause, LinkCauseKind};
    wz_session_core::write_failure::send_refused(LinkCause::new(LinkCauseKind::Unreachable, 101));
}

/// How many links are noted for the calling thread's refused call, and why the first took nothing.
#[cfg(feature = "call-cause")]
pub(super) fn noted() -> Option<(u16, wz_session_core::link::LinkCauseKind)> {
    wz_session_core::write_failure::take().map(|noted| (noted.links, noted.cause.kind))
}

/// The one link of a session whose writer the world took (`Sim::lose_writes_to`), which says
/// nothing of why, as [`noted`] tells it.
#[cfg(feature = "call-cause")]
pub(super) const WRITER_GONE: (u16, wz_session_core::link::LinkCauseKind) =
    (1, wz_session_core::link::LinkCauseKind::Other);

/// What a client's session declares, or undeclares, behind a key its link was still owed for want of
/// room, as the link's writer is lost: the owed key is written ahead of it and takes the failure,
/// and the call answers it all the same, as its own message goes to no peer either. A refused
/// declaration keeps no block of its key. Every case is judged before any is reported. Turned red by
/// a decision that reads its link's failure off its own writes alone, which a face put out of the
/// view by the owed key is not asked for (`Legs::left_view`, `Replays::settle_owed`).
#[cfg(wz_owes_answers)]
#[test]
fn a_call_behind_a_key_its_lost_link_was_owed_answers_the_failure() {
    use super::sim::STAND_IN_AT;
    each_seed(|seed| {
        let mut answered_as_sent = std::vec::Vec::new();
        for &told in Told::EVERY {
            for undeclares in [false, true] {
                let sim = Sim::new(seed);
                let _router = sim.stand_in(CatchAll::None);
                let engine = sim.open(sim.config().with(|config| CoopConfig {
                    whatami: WhatAmI::Client,
                    ..config
                }));
                let standing = undeclares.then(|| {
                    told.declare(&engine)
                        .expect("CONTROL: a link that takes it")
                });
                // A session that waits for room between two asks of its own reaches the end of its
                // wait on the world's clock, which nothing else here moves.
                #[cfg(wz_told_at_once)]
                sim.spend_idle_waits();
                sim.withhold_datagram_room(STAND_IN_AT);
                let _owed = engine.acquire_keyexpr("demo/owed");
                sim.give_datagram_room(STAND_IN_AT);
                sim.lose_writes_to(STAND_IN_AT);
                let used = engine.key_counts().used;
                let answered = match standing {
                    None => {
                        let refused = told.declare(&engine).err();
                        refused == Some(Refusal::ExceedsCapacity)
                            && engine.key_counts().used == used
                    }
                    Some(Made::Key(hold)) => {
                        hold.release(&*engine) == wz_capi_port::Retraction::Unsent
                    }
                    Some(Made::Entity(row)) => {
                        engine.undeclare_entity(row) == wz_capi_port::Retraction::Unsent
                    }
                    // As zenoh-pico's, it answers nothing of its send.
                    Some(Made::Filter) => true,
                };
                if !answered {
                    answered_as_sent.push((told, undeclares));
                }
            }
        }
        assert!(
            answered_as_sent.is_empty(),
            "seed {seed:#x}: answered as sent, (what, undeclared): {answered_as_sent:?}"
        );
    });
}

/// A write filter's id names its row and no row that takes the slot after it: once undeclared,
/// the id holds nothing back and undeclares nothing, while the filter declared after it holds its
/// writes back until a peer declares. Turned red by an id that names a slot without its generation.
#[test]
fn an_undeclared_write_filters_id_names_no_later_filter() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_publishers(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let first = filter(&engine, FilterPlane::Subscribers, "demo/g/1").expect("a row is free");
        assert!(
            engine.write_filter_active(first),
            "CONTROL: a filter no peer answers holds its writes back"
        );
        engine.undeclare_write_filter(first);
        let second =
            filter(&engine, FilterPlane::Subscribers, "demo/g/2").expect("the row was given back");
        assert_ne!(first, second, "the later filter is named apart");
        assert!(engine.write_filter_active(second));
        assert!(
            !engine.write_filter_active(first),
            "the undeclared filter's id holds nothing back"
        );
        engine.undeclare_write_filter(first);
        assert!(
            engine.write_filter_active(second),
            "the undeclared filter's id left the later filter standing"
        );
        assert_eq!(
            filter(&engine, FilterPlane::Subscribers, "demo/g/3"),
            Err(Refusal::TableFull),
            "the later filter still holds the publishers' one row"
        );
    });
}

/// Each write filter on one key of one plane asks an Interest of its own, as zenoh-pico's
/// `_z_write_filter_create` adds one for each filter, and so does a matching listener declared on
/// the key; a listener declared on a filter asks nothing. Each Interest's Final goes with its own
/// holder. Turned red by a second filter or a key's listener that takes the first one's Interest,
/// or a filter's listener that asks one of its own.
#[cfg(feature = "key-matching-listener")]
#[test]
fn each_filter_and_each_keys_listener_asks_an_interest_of_its_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let first =
            filter(&engine, FilterPlane::Subscribers, "demo/one/key").expect("a row is free");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        let asked = router.seen(|s| s.interests);
        let second =
            filter(&engine, FilterPlane::Subscribers, "demo/one/key").expect("a row is free");
        sim.reads_until(&engine, "the second filter's own Interest", || {
            router.seen(|s| s.interests) == asked + 1
        });
        let on_filter = engine
            .declare_filter_matching_listener(first, MatchingSink::shared(|_matching: bool| {}))
            .expect("a row is free");
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.interests),
            asked + 1,
            "the filter's listener asks nothing"
        );
        let on_key = engine
            .declare_matching_listener(
                FilterPlane::Subscribers,
                "demo/one/key",
                MatchingSink::shared(|_matching: bool| {}),
                false,
            )
            .expect("a row is free");
        sim.reads_until(&engine, "the key's listener's own Interest", || {
            router.seen(|s| s.interests) == asked + 2
        });
        engine.undeclare_entity(on_filter);
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.interests),
            asked + 2,
            "no Final for a listener that asked nothing"
        );
        engine.undeclare_write_filter(first);
        sim.reads_until(&engine, "the first filter's Final", || {
            router.seen(|s| s.interests) == asked + 3
        });
        engine.undeclare_matching_listener(on_key);
        sim.reads_until(&engine, "the key's listener's Final", || {
            router.seen(|s| s.interests) == asked + 4
        });
        engine.undeclare_write_filter(second);
        sim.reads_until(&engine, "the second filter's Final", || {
            router.seen(|s| s.interests) == asked + 5
        });
    });
}

/// A matching listener's row on a filter is named by its word as an entity's, its whole
/// generation in it: the word under a listener's tag with another generation above the 16 bits a
/// handle names is answered unknown and lets the listener be, and its own word retracts it (the
/// CONTROL). Turned red by a listener named by its handle's 32 bits (`Handle::to_word`), or an
/// undeclaration of a listener's row that reads its word's low half alone.
#[test]
fn a_filters_listener_is_named_by_its_whole_generation() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let on = filter(&engine, FilterPlane::Subscribers, "demo/gen/1").expect("a row is free");
        let token = Arc::new(());
        let alive = Arc::downgrade(&token);
        let listener = engine
            .declare_filter_matching_listener(
                on,
                MatchingSink::shared(move |_matching: bool| {
                    let _ = &token;
                }),
            )
            .expect("a row is free");
        let word = listener.as_matching().expect("a listener's tag");
        assert_eq!(
            word >> wz_session_core::session_tables::ENTITY_WORD_TABLE_SHIFT,
            u64::from(wz_session_core::session_tables::DeclaredTable::MatchingListeners as u8),
            "its word names its table as an entity's"
        );
        let other = wz_capi_port::EntityRow::of_matching(word + (1 << 32));
        assert_eq!(
            engine.undeclare_entity(other),
            wz_capi_port::Retraction::Unknown
        );
        assert!(alive.upgrade().is_some(), "the listener stands");
        assert_eq!(
            engine.undeclare_entity(listener),
            wz_capi_port::Retraction::Retracted,
            "CONTROL"
        );
        assert!(alive.upgrade().is_none(), "its own word took it");
        engine.undeclare_write_filter(on);
    });
}

/// A write filter's undeclaration retires the matching listeners declared on it, their callbacks let
/// go of by the time it returns, as zenoh-pico's filter takes its callbacks with it, and a
/// listener's own undeclaration after that lets go of nothing more. A listener is undeclared by
/// its row through the one undeclaration of every entity, which answers what it found. The
/// CONTROL is a listener of another filter, which stands. Turned red by a filter that leaves its
/// listeners standing, one that takes another filter's, an undeclaration of a listener's row
/// that retracts nothing or answers it found what it did not, or a listener's row named otherwise
/// than under a listener's tag, as a declaration's would be.
#[test]
fn a_write_filters_undeclaration_retires_its_listeners() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let first = filter(&engine, FilterPlane::Subscribers, "demo/ret/1").expect("a row is free");
        let other = filter(&engine, FilterPlane::Subscribers, "demo/ret/2").expect("a row is free");
        let (first_token, other_token) = (Arc::new(()), Arc::new(()));
        let first_alive = Arc::downgrade(&first_token);
        let other_alive = Arc::downgrade(&other_token);
        let on_first = engine
            .declare_filter_matching_listener(
                first,
                MatchingSink::shared(move |_matching: bool| {
                    let _ = &first_token;
                }),
            )
            .expect("a row is free");
        let on_other = engine
            .declare_filter_matching_listener(
                other,
                MatchingSink::shared(move |_matching: bool| {
                    let _ = &other_token;
                }),
            )
            .expect("a row is free");
        assert!(
            on_first.as_matching().is_some() && on_other.as_matching().is_some(),
            "a listener's row is named under a listener's tag"
        );
        assert_ne!(on_first, on_other, "each listener its own row");
        assert_eq!(
            engine.undeclare_entity(wz_capi_port::EntityRow::of_matching(0)),
            wz_capi_port::Retraction::Unknown,
            "a listener's tag over a word no handle writes names no row"
        );
        engine.undeclare_write_filter(first);
        assert!(
            first_alive.upgrade().is_none(),
            "the filter's listener went with it"
        );
        assert!(
            other_alive.upgrade().is_some(),
            "CONTROL: another filter's listener stands"
        );
        assert_eq!(
            engine.undeclare_entity(on_first),
            wz_capi_port::Retraction::Unknown,
            "a listener its filter retired is found no more"
        );
        assert!(other_alive.upgrade().is_some(), "and nothing more went");
        assert_eq!(
            engine.undeclare_entity(on_other),
            wz_capi_port::Retraction::Retracted,
            "a standing listener is retracted by its row, as an entity is"
        );
        assert!(other_alive.upgrade().is_none());
        assert_eq!(
            engine.undeclare_entity(on_other),
            wz_capi_port::Retraction::Unknown,
            "and once"
        );
        engine.undeclare_write_filter(other);
    });
}

/// A write filter that asks nothing holds its place among the Interests the replay tells and is
/// told nothing there: a redeclaration sends the Interest of the filter declared after it and none
/// of its own, and its undeclaration sends no Final while the other filter's still goes. Turned
/// red by a replay that tells a filter's row as an Interest it does not hold, or one whose places
/// lose count of the quiet filter, so the asking filter's Interest or its Final is not sent.
#[test]
fn a_filter_that_asks_nothing_holds_its_place_and_is_told_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let quiet = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/quiet",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a row is free")
            .id;
        let asking =
            filter(&engine, FilterPlane::Subscribers, "demo/asking").expect("a row is free");
        sim.reads_until(&engine, "the asking filter's Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        sim.rest(&engine);
        let asked = router.seen(|s| s.interests);
        assert_eq!(
            wz_capi_port::SessionApi::redeclare(&*engine),
            Ok(1),
            "the dial link"
        );
        sim.reads_until(&engine, "the asking filter's Interest told again", || {
            router.seen(|s| s.interests) == asked + 1
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.interests),
            asked + 1,
            "the quiet filter is told nothing"
        );
        engine.undeclare_write_filter(quiet);
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.interests),
            asked + 1,
            "no Final for a filter that asked nothing"
        );
        engine.undeclare_write_filter(asking);
        sim.reads_until(&engine, "the asking filter's Final", || {
            router.seen(|s| s.interests) == asked + 2
        });
    });
}

/// A write filter that asks nothing keeps no slot once it is undeclared: more of them than the
/// table has rows are declared and undeclared one after another over one link, each taking the row
/// the last gave back. The CONTROL is as many that ask. Turned red, in a build with groups, whose
/// quiet filter asks its groups by its row, by a face held as told a filter that told it nothing,
/// whose slot then waits for a retraction no one owes (`SessionTables::told_links`).
#[test]
fn a_filter_that_asks_nothing_leaves_its_slot_free_once_it_goes() {
    let cycles = wz_session_core::session_tables::FILTER_ROWS + 1;
    each_seed(|seed| {
        for asks in [true, false] {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let limits = lowered(|l| l.select_max_publishers(Quota::at_most(1)));
            let engine = open_under(&sim, limits);
            sim.rest(&engine);
            for cycle in 0..cycles {
                let filter = if asks {
                    filter(&engine, FilterPlane::Subscribers, "demo/again")
                } else {
                    engine
                        .declare_write_filter(
                            FilterPlane::Subscribers,
                            "demo/again",
                            &WireKey::literal(),
                            None,
                            Locality::Remote,
                            None,
                        )
                        .map(|declared| declared.id)
                };
                let filter = filter.unwrap_or_else(|refused| {
                    panic!("cycle {cycle} of {cycles}, asks {asks}: {refused:?} (seed {seed:#x})")
                });
                engine.undeclare_write_filter(filter);
                sim.rest(&engine);
            }
        }
    });
}

/// A write filter of an entity that sends to its own session alone is taken only by a build whose
/// filter rows keep that it counts no peer (`WRITE_FILTERS_KEEP_PEERS`); any other refuses it
/// with `Refusal::NotBuilt`, keeping no row, since there it would count the peers. The CONTROL is
/// the same filter for the peers, which every build takes. Turned red by a build that takes the
/// filter where its row would count the peers (`declare_filter_on`).
#[test]
fn a_filter_for_the_sessions_own_alone_is_refused_where_no_row_keeps_it() {
    use wz_session_core::session_tables::WRITE_FILTERS_KEEP_PEERS;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let rows = || engine.read_tables(|tables| tables.write_filters().iter().count());
        let declare = |destination: Locality| {
            engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    "demo/own/alone",
                    &WireKey::literal(),
                    None,
                    destination,
                    None,
                )
                .map(|declared| declared.id)
        };
        let for_peers = declare(Locality::Remote).expect("CONTROL: every build takes it");
        assert_eq!(rows(), 1);
        let own = declare(Locality::SessionLocal);
        if WRITE_FILTERS_KEEP_PEERS {
            let own = own.expect("a build whose rows keep the column takes it");
            assert_eq!(rows(), 2);
            engine.undeclare_write_filter(own);
        } else {
            assert_eq!(own, Err(Refusal::NotBuilt));
            assert_eq!(rows(), 1, "no row is kept");
        }
        engine.undeclare_write_filter(for_peers);
    });
}

/// A build that keeps no filter rows for a matching listener on a key refuses one with
/// `Refusal::NotBuilt`, its sink let go of. The CONTROL is a listener on an entity's filter, which every build takes.
#[cfg(not(feature = "key-matching-listener"))]
#[test]
fn a_build_without_key_listeners_refuses_one_as_not_built() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, SessionLimits::defaults());
        let held = Arc::new(AtomicUsize::new(0));
        let guard = Dropped(held.clone());
        let sink = MatchingSink::shared(move |_matching: bool| {
            let _held = &guard;
        });
        assert_eq!(
            engine.declare_matching_listener(FilterPlane::Subscribers, "demo/k/none", sink, false),
            Err(Refusal::NotBuilt)
        );
        assert_eq!(
            held.load(Ordering::SeqCst),
            1,
            "the refused sink is let go of"
        );
        let publisher =
            filter(&engine, FilterPlane::Subscribers, "demo/k/none").expect("a row is free");
        assert!(
            engine
                .declare_filter_matching_listener(
                    publisher,
                    MatchingSink::shared(|_matching: bool| {})
                )
                .is_ok(),
            "CONTROL: a listener on an entity's filter"
        );
    });
}

/// A holder of a session's engine is taken from the engine's own address while the session is
/// open, as a record that lies where no holder does reads it back (the key loan an entity's row
/// keeps), and refused once the session closed, the engine's place still standing. The CONTROL is
/// the holder taken while the session is open, of the same engine. Turned red by a count from the
/// address that does not look at the close, or that reads the engine at another place.
#[test]
fn a_count_of_the_engine_from_its_address_is_refused_once_its_session_closes() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let at = EngineHold::address(&engine);
        // SAFETY: `at` is the address of the engine `engine` holds, which this frame keeps.
        let held = unsafe { EngineHold::hold_at(at) }.expect("CONTROL: an open session's engine");
        assert!(EngineHold::ptr_eq(&held, &engine), "the same engine");
        drop(held);
        SessionDrive::close(&*engine);
        // SAFETY: as above.
        assert!(
            unsafe { EngineHold::hold_at(at) }.is_none(),
            "refused once the session closed"
        );
    });
}

/// A publisher's or a querier's write filter keeps what its ABI keeps of the entity in the
/// filter's row: the schema the entity was declared with, as given though it is not UTF-8, and
/// the ABI's words, its key loan, apart from another filter's and lending the filter's key from the
/// declaration on, and its facts, zero when declared; none of them is answered once the filter is
/// undeclared. The CONTROL is a
/// filter declared with no schema, which answers none. Turned red by a schema kept as other bytes
/// or not kept (`schema`), a loan shared with another row or lending no key (`loan`), or words
/// answered past the filter (`gone`).
#[test]
fn a_filters_row_keeps_its_entitys_schema_and_words() {
    let schema = [0xff_u8, 0x00, 0xc3, 0x28];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let declare = |key: &str, schema: Option<&[u8]>| {
            engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    key,
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    schema,
                )
                .expect("a session with ids left declares")
                .id
        };
        let filter = declare("demo/schema", Some(&schema));
        let plain = declare("demo/plain", None);
        // SAFETY: the filter stands while its schema is read.
        let kept = engine
            .filter_schema(filter)
            .map(|view| unsafe { view.bytes() }.to_vec());
        assert_eq!(kept.as_deref(), Some(&schema[..]), "schema");
        assert!(engine.filter_schema(plain).is_none(), "CONTROL");
        let loan = engine.filter_key_loan(filter).expect("the filter's words");
        // SAFETY: the words lie in the filter's row, which stands, and nothing else reads them.
        unsafe {
            let words = *loan.as_ptr();
            assert_eq!(
                core::slice::from_raw_parts(words[0] as *const u8, words[1]),
                b"demo/schema",
                "loan"
            );
            assert_eq!(words[3], 0, "no owner yet");
            assert_eq!(
                wz_session_core::session_tables::FilterFacts::beside_loan(loan).entity(),
                0,
                "zero when declared"
            );
        }
        let other = engine
            .filter_key_loan(plain)
            .expect("the other filter's words");
        assert_ne!(other, loan, "loan");
        #[cfg(feature = "filter-room")]
        {
            assert_eq!(engine.filter_room(filter), None, "none before it is asked");
            let room = engine
                .keep_filter_room(filter, 24)
                .expect("a session with room");
            assert_eq!(room.len(), 24);
            assert_eq!(engine.filter_room(filter), Some(room), "room");
            assert_eq!(engine.filter_room(plain), None, "another's");
        }
        #[cfg(feature = "filter-listeners")]
        {
            assert_eq!(engine.reserved_matching_listeners(filter), 0, "none yet");
            engine
                .reserve_matching_listeners(filter, 1)
                .expect("a session with a listener's place");
            assert_eq!(engine.reserved_matching_listeners(filter), 1, "reserved");
            assert_eq!(engine.reserved_matching_listeners(plain), 0, "another's");
        }
        engine.undeclare_write_filter(filter);
        #[cfg(feature = "filter-room")]
        {
            assert_eq!(engine.filter_room(filter), None, "gone");
            assert!(engine.keep_filter_room(filter, 24).is_err(), "gone");
        }
        #[cfg(feature = "filter-listeners")]
        {
            assert!(engine.reserve_matching_listeners(filter, 1).is_err());
            assert_eq!(engine.reserved_matching_listeners(filter), 0, "gone");
        }
        assert_eq!(engine.filter_key_loan(filter), None, "gone");
        assert!(engine.filter_schema(filter).is_none(), "gone");
    });
}

/// The words the ABI keeps beside an entity lie in the session's row of it
/// (`wz_capi_port::SessionApi::entity_key_loan`): lending the entity's key when it is declared, with no
/// owner, the owner written and read back at one address while it stands, and none once it is
/// undeclared or its session closed. The CONTROL is the entity's id, read off the same row. Turned red by an engine that answers words from a
/// place other than the row, or answers them past the entity.
#[test]
fn an_entitys_key_loan_lies_in_its_row_while_it_stands() {
    let declare = |engine: &SimEngine| {
        engine
            .declare_entity_on_wire(
                "demo/loan/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_sample: &SampleRef<'_>| {}),
                ),
            )
            .expect("the session declares the subscriber")
            .id
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let row = declare(&engine);
        assert!(
            engine.entity_id_of(row).is_some(),
            "CONTROL: the row stands"
        );
        let at = engine.entity_key_loan(row).expect("the row's words");
        // SAFETY: the words lie in the row, which stands, and nothing else reads them meanwhile.
        unsafe {
            let words = *at.as_ptr();
            assert_eq!(
                core::slice::from_raw_parts(words[0] as *const u8, words[1]),
                b"demo/loan/**",
                "the key lent when declared"
            );
            assert_eq!(words[3], 0, "no owner yet");
            (*at.as_ptr())[3] = 0x5A;
        }
        assert_eq!(engine.entity_key_loan(row), Some(at), "at one address");
        // SAFETY: as above.
        assert_eq!(
            unsafe { (*at.as_ptr())[3] },
            0x5A,
            "read back where written"
        );
        engine.undeclare_entity(row);
        assert_eq!(engine.entity_key_loan(row), None, "none once undeclared");
        let again = declare(&engine);
        assert!(
            engine.entity_key_loan(again).is_some(),
            "CONTROL: a new row's"
        );
        SessionDrive::close(&*engine);
        assert_eq!(engine.entity_key_loan(again), None, "none once closed");
    });
}
