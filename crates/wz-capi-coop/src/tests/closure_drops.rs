// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Each callback the program hands a declaration is let go of exactly once: when the declaration is
//! undeclared, when the session closes, or, for a declaration refused, with the refusal itself. An
//! undeclaration after the close lets go of nothing more. Each test runs in the simulated world
//! (`tests::sim`) under each seed of its list.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
#[cfg(feature = "key-matching-listener")]
use std::sync::Weak;

#[cfg(feature = "liveliness")]
use wz_capi_port::LivelinessSink;
#[cfg(feature = "queryable")]
use wz_capi_port::QueryableSink;
#[cfg(feature = "key-matching-listener")]
use wz_capi_port::{FilterPlane, MatchingSink};
use wz_capi_port::{Refusal, SessionDrive, SubscriberSink, WireKey};
#[cfg(feature = "liveliness")]
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::entity_tables::lowered;
use super::sim::{each_seed, IpEngine, Sim};
use super::CatchAll;

/// Counts its own drop.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// What became of the callbacks one test handed out: how many were let go of.
#[derive(Default)]
struct Counts {
    callbacks_dropped: Arc<AtomicUsize>,
}

impl Counts {
    fn callbacks_dropped(&self) -> usize {
        self.callbacks_dropped.load(Ordering::SeqCst)
    }

    /// A subscriber's callback, which counts its drop.
    fn subscriber_sink(&self) -> SubscriberSink {
        let guard = Dropped(self.callbacks_dropped.clone());
        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
            let _held = &guard;
        })
    }
}

fn declare(
    engine: &IpEngine,
    key: &str,
    sink: SubscriberSink,
) -> Result<wz_capi_port::EntityRow, Refusal> {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
        )
        .map(|declared| declared.id)
}

/// Undeclared, a subscriber's callback is let go of once; a second undeclaration lets go of
/// nothing.
#[test]
fn a_subscribers_callback_is_dropped_once_on_undeclare() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let counts = Counts::default();
        let id = declare(&engine, "demo/drop/a", counts.subscriber_sink()).expect("declared");
        assert_eq!(counts.callbacks_dropped(), 0, "a declared callback is held");
        assert_eq!(engine.subscriber_rows(), 1, "the subscriber is one row");
        engine.undeclare_entity(id);
        assert_eq!(engine.subscriber_rows(), 0, "its row is taken out");
        assert_eq!(counts.callbacks_dropped(), 1);
        engine.undeclare_entity(id);
        assert_eq!(
            counts.callbacks_dropped(),
            1,
            "a second undeclaration drops nothing"
        );
    });
}

/// An entity's word names its row at the whole generation it was taken at: a word whose generation
/// differs from the row's above the 16 bits a handle names is answered unknown and lets the row
/// and its callback be, and the row's own word retracts it (the CONTROL). Turned red by
/// `Session::undeclare_row_as` taking the row its word's low half names alone.
#[test]
fn an_undeclaration_names_the_row_by_its_whole_generation() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let counts = Counts::default();
        let id = declare(&engine, "demo/drop/w", counts.subscriber_sink()).expect("declared");
        let other = wz_capi_port::EntityRow::from_bits(id.bits() + (1 << 32));
        assert_eq!(
            engine.undeclare_entity(other),
            wz_capi_port::Retraction::Unknown
        );
        assert_eq!(counts.callbacks_dropped(), 0, "the row stands");
        assert_eq!(engine.subscriber_rows(), 1);
        assert_eq!(
            engine.undeclare_entity(id),
            wz_capi_port::Retraction::Retracted,
            "CONTROL"
        );
        assert_eq!(counts.callbacks_dropped(), 1);
    });
}

/// The undeclaration of an entity is one for every kind: a publisher's, named by the word its
/// declaration answered, takes its write filter's row, and that word is answered unknown after it.
/// The CONTROL is the filter standing before. Turned red by `Session::undeclare_entity_as`
/// answering a filter's word as no entity's, or leaving the row.
#[test]
fn an_entitys_undeclaration_takes_a_write_filters_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (row, _) = engine
            .declare_row(
                "demo/be/filter",
                super::filter_key(None),
                wz_session_core::link_restriction::EntityLinks::ANY,
                wz_session_core::session_tables::own_key::RowAsk::WriteFilter(
                    &mut super::publisher_ask(super::levels_to(Locality::Any), false),
                ),
            )
            .expect("a row is free");
        let filter = row.row_id();
        assert!(
            engine.filter_key_loan(filter).is_some(),
            "CONTROL: the filter stands"
        );
        assert_eq!(
            engine.undeclare_entity(row),
            wz_capi_port::Retraction::Retracted
        );
        assert!(
            engine.filter_key_loan(filter).is_none(),
            "the undeclaration takes it"
        );
        assert_eq!(
            engine.undeclare_entity(row),
            wz_capi_port::Retraction::Unknown,
            "which names no row once it went"
        );
    });
}

/// The close lets go of every callback the session held, once; an undeclaration after it lets go
/// of nothing more.
#[test]
fn a_subscribers_callback_is_dropped_once_on_close() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let counts = Counts::default();
        let first = declare(&engine, "demo/drop/a", counts.subscriber_sink()).expect("declared");
        let second = declare(&engine, "demo/drop/b", counts.subscriber_sink()).expect("declared");
        assert_eq!(counts.callbacks_dropped(), 0, "both callbacks are held");
        SessionDrive::close(&*engine);
        assert_eq!(counts.callbacks_dropped(), 2);
        engine.undeclare_entity(first);
        engine.undeclare_entity(second);
        assert_eq!(
            counts.callbacks_dropped(),
            2,
            "nothing more after the close"
        );
    });
}

/// Where the close keeps a row for its key (`closed-entity-key` `keep`, zenoh-c's), the close lets
/// go of a subscriber's callback and keeps its key, which its handle reads past the close until its
/// undeclaration lets the row go; that undeclaration lets go of no callback more.
///
/// # Control
///
/// An undeclaration past the close that let the kept row be (the engine's `undeclare_entity_as`)
/// reds `the undeclaration lets the key go`.
#[cfg(feature = "zenoh-session-rules")]
#[test]
fn a_subscribers_key_past_the_close_is_kept_until_its_undeclaration() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_closed_entity_key(wz_session_core::policy::ClosedEntityKey::Keep)
            .expect("a build carrying zenoh's session rules admits keep");
        let engine = sim
            .open_ip_keyed(
                super::sim::SESSION_HOST,
                config,
                policy,
                crate::OpenKeyIds::none(),
            )
            .expect("the session opens");
        let counts = Counts::default();
        let row = declare(&engine, "demo/drop/kept", counts.subscriber_sink()).expect("declared");
        let lent = engine
            .entity_key_loan(row)
            .expect("a standing row lends its key");
        SessionDrive::close(&*engine);
        assert_eq!(
            counts.callbacks_dropped(),
            1,
            "the close lets the callback go"
        );
        assert_eq!(
            engine.entity_key_loan(row),
            Some(lent),
            "the key stays where it lay"
        );
        assert_eq!(
            engine.undeclare_entity(row),
            wz_capi_port::Retraction::Closed
        );
        assert!(
            engine.entity_key_loan(row).is_none(),
            "the undeclaration lets the key go"
        );
        assert_eq!(
            counts.callbacks_dropped(),
            1,
            "nothing more after the close"
        );
    });
}

/// The close leaves a write filter's row where it lies, its key's text with it, until its entity's
/// own undeclaration: a put made through the filter reads the text past the take that decided it,
/// so a close on another thread must not let it go under the put. Turned red by a close whose walk
/// (`Session::let_go_of_rows`) took the filters' rows too.
#[cfg(feature = "zenoh-session-rules")]
#[test]
fn a_write_filters_row_stands_past_the_close() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let mut policy = crate::engine::resolve_policy(&config);
        // The value under which a filter's row is read past the close at all.
        policy
            .select_closed_entity_key(wz_session_core::policy::ClosedEntityKey::Keep)
            .expect("a build carrying zenoh's session rules admits keep");
        let engine = sim.open_ip_under(config, policy);
        let (row, _) = engine
            .declare_row(
                "demo/drop/filter",
                super::filter_key(None),
                wz_session_core::link_restriction::EntityLinks::ANY,
                wz_session_core::session_tables::own_key::RowAsk::WriteFilter(
                    &mut super::publisher_ask(super::levels_to(Locality::Any), false),
                ),
            )
            .expect("a row is free");
        let filter = row.row_id();
        let lent = engine
            .filter_key_loan(filter)
            .expect("a standing filter lends its key");
        SessionDrive::close(&*engine);
        assert_eq!(
            engine.filter_key_loan(filter),
            Some(lent),
            "the row stays where it lay"
        );
    });
}

/// A matching listener's sink, and what tells whether it is still held: the sink holds the one
/// strong count of the value the weak one reads.
#[cfg(feature = "key-matching-listener")]
fn watched_sink() -> (MatchingSink, Weak<()>) {
    let token = Arc::new(());
    let alive = Arc::downgrade(&token);
    (
        MatchingSink::shared(move |_matching: bool| {
            let _ = &token;
        }),
        alive,
    )
}

/// The close lets go of every callback, whatever kind of declaration each was minted for: each is
/// held by its own row, and the close empties the rows. A matching listener on a key is one of
/// them in a build that keeps such listeners (`key-matching-listener`).
#[test]
fn the_close_lets_go_of_every_rows_callback() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let counts = Counts::default();
        declare(&engine, "demo/drop/a", counts.subscriber_sink()).expect("declared");
        #[cfg(feature = "key-matching-listener")]
        let alive = {
            let (sink, alive) = watched_sink();
            assert!(engine
                .declare_matching_listener(FilterPlane::Subscribers, "demo/drop/m", sink, false)
                .is_ok());
            assert!(
                alive.upgrade().is_some(),
                "the listener's row holds its sink"
            );
            alive
        };
        // A listener is a row of the one table of entities beside the subscriber's.
        assert_eq!(
            engine.subscriber_rows(),
            1 + usize::from(cfg!(feature = "key-matching-listener"))
        );
        SessionDrive::close(&*engine);
        // Not the slots held: a row the router was told keeps its slot until its retraction is
        // told, and a closed session tells no one.
        assert!(
            engine.read_tables(|tables| tables.first_entity().is_none()),
            "the close emptied the one table of entities"
        );
        assert_eq!(counts.callbacks_dropped(), 1);
        #[cfg(feature = "key-matching-listener")]
        assert!(
            alive.upgrade().is_none(),
            "the listener's sink is let go of"
        );
    });
}

/// The close lets go of the callback of each kind of row the build keeps, walked by its one loop: a
/// queryable's in a build with queryables, a liveliness subscriber's in a build with liveliness.
///
/// # Control
///
/// A close whose walk left out a kind the build keeps (the engine's `let_go_of_rows`) reds
/// `each kind's`.
#[cfg(any(feature = "queryable", feature = "liveliness"))]
#[test]
fn the_close_lets_go_of_each_kind_the_build_keeps() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let counts = Counts::default();
        #[cfg(feature = "queryable")]
        {
            let guard = Dropped(counts.callbacks_dropped.clone());
            let sink = QueryableSink::shared(move |_query, _row, _queryable| {
                let _held = &guard;
            });
            assert!(engine
                .declare_entity_on_wire(
                    "demo/drop/q",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(Locality::Any, false, false, sink,)
                )
                .is_ok());
        }
        #[cfg(feature = "liveliness")]
        {
            let guard = Dropped(counts.callbacks_dropped.clone());
            let sink = LivelinessSink::shared(move |_sample: LivelinessSample<'_>| {
                let _held = &guard;
            });
            assert!(engine
                .declare_entity_on_wire(
                    "demo/drop/l",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink,)
                )
                .is_ok());
        }
        assert_eq!(counts.callbacks_dropped(), 0, "the callbacks are held");
        SessionDrive::close(&*engine);
        let kinds =
            usize::from(cfg!(feature = "queryable")) + usize::from(cfg!(feature = "liveliness"));
        assert_eq!(counts.callbacks_dropped(), kinds, "each kind's");
    });
}

/// A declaration refused for want of a row lets go of its callback with the refusal, once.
#[test]
fn a_refused_subscribers_callback_is_dropped_once_with_the_refusal() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_subscriptions(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().under(limits));
        let held = Counts::default();
        declare(&engine, "demo/drop/a", held.subscriber_sink()).expect("a row is free");
        let refused = Counts::default();
        assert_eq!(
            declare(&engine, "demo/drop/b", refused.subscriber_sink()),
            Err(Refusal::TableFull)
        );
        assert_eq!(refused.callbacks_dropped(), 1, "let go of with the refusal");
        assert_eq!(
            held.callbacks_dropped(),
            0,
            "the declaration held is untouched"
        );
    });
}

/// A matching listener's sink is let go of on its undeclaration, at the close, and with a
/// refusal, whether its table is full or its session closed: none of them outlives its end.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_matching_listeners_sink_is_let_go_of_on_each_end() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = lowered(|l| l.select_max_matching_listeners(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().under(limits));
        let listen = |sink: MatchingSink| {
            engine.declare_matching_listener(FilterPlane::Subscribers, "demo/drop/m", sink, false)
        };

        let (undeclared, undeclared_alive) = watched_sink();
        let id = listen(undeclared).expect("a row is free");
        assert!(
            undeclared_alive.upgrade().is_some(),
            "a declared sink is held"
        );
        engine.undeclare_matching_listener(id);
        assert!(
            undeclared_alive.upgrade().is_none(),
            "undeclared, it is let go of"
        );

        let (held, held_alive) = watched_sink();
        assert!(listen(held).is_ok());
        let (refused, refused_alive) = watched_sink();
        assert_eq!(listen(refused), Err(Refusal::TableFull));
        assert!(
            refused_alive.upgrade().is_none(),
            "refused, it is let go of"
        );

        SessionDrive::close(&*engine);
        assert!(held_alive.upgrade().is_none(), "closed, it is let go of");

        let (late, late_alive) = watched_sink();
        assert_eq!(listen(late), Err(Refusal::Closed));
        assert!(
            late_alive.upgrade().is_none(),
            "refused by the closed session, it is let go of"
        );
    });
}

/// A liveliness subscriber's callback is let go of once on its undeclaration and once at the
/// close, and a refused one with the refusal.
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscribers_callback_is_dropped_once_on_each_end() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_capi_port::LivelinessSink;
        use wz_session_core::declare::liveliness_sample::LivelinessSample;

        let limits = lowered(|l| l.select_max_liveliness_subscriptions(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().under(limits));
        let sink = |counts: &Counts| {
            let guard = Dropped(counts.callbacks_dropped.clone());
            LivelinessSink::shared(move |_sample: LivelinessSample<'_>| {
                let _held = &guard;
            })
        };
        let declare = |key: &str, counts: &Counts| {
            engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink(counts)),
                )
                .map(|declared| declared.id)
        };

        let undeclared = Counts::default();
        let id = declare("demo/drop/l1", &undeclared).expect("a row is free");
        assert_eq!(undeclared.callbacks_dropped(), 0);
        engine.undeclare_entity(id);
        assert_eq!(undeclared.callbacks_dropped(), 1);

        let held = Counts::default();
        declare("demo/drop/l2", &held).expect("the row given back");
        let refused = Counts::default();
        assert_eq!(declare("demo/drop/l3", &refused), Err(Refusal::TableFull));
        assert_eq!(refused.callbacks_dropped(), 1, "let go of with the refusal");

        SessionDrive::close(&*engine);
        assert_eq!(held.callbacks_dropped(), 1);
        assert_eq!(
            undeclared.callbacks_dropped(),
            1,
            "nothing more after the close"
        );
    });
}

/// A queryable's callback is let go of once on its undeclaration, once at the close, and a
/// refused one's at once.
#[cfg(feature = "queryable")]
#[test]
fn a_queryables_callback_is_dropped_once_on_each_end() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_capi_port::{QueryRow, QueryableSink};
        use wz_session_core::query_sink::QueryRef;

        let limits = lowered(|l| l.select_max_queryables(Quota::at_most(1)));
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().under(limits));
        let sink = |counts: &Counts| -> QueryableSink {
            let guard = Dropped(counts.callbacks_dropped.clone());
            QueryableSink::shared(
                move |_query: &QueryRef<'_>, _row: QueryRow, _queryable: wz_capi_port::QblId| {
                    let _held = &guard;
                },
            )
        };
        let declare = |key: &str, counts: &Counts| {
            engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        sink(counts),
                    ),
                )
                .map(|declared| declared.id)
        };

        let undeclared = Counts::default();
        let id = declare("demo/drop/q1", &undeclared).expect("a row is free");
        engine.undeclare_entity(id);
        assert_eq!(undeclared.callbacks_dropped(), 1);

        let held = Counts::default();
        declare("demo/drop/q2", &held).expect("the row given back");
        let refused = Counts::default();
        assert_eq!(declare("demo/drop/q3", &refused), Err(Refusal::TableFull));
        assert_eq!(
            refused.callbacks_dropped(),
            1,
            "a refusal lets its callback go at once"
        );

        SessionDrive::close(&*engine);
        assert_eq!(held.callbacks_dropped(), 1);
        assert_eq!(
            undeclared.callbacks_dropped(),
            1,
            "nothing more after the close"
        );
    });
}

/// A queryable undeclared while a query owes it a call is handed nothing more, and its callback is
/// let go of once, after that call ended: two queryables on one key are reached by one query, and
/// whichever's callback runs first undeclares the other, whose call the query still owes. The
/// query's Final follows once both were done with it. The CONTROL is the first callback's reply,
/// which reaches the router before the Final.
#[cfg(feature = "queryable")]
#[test]
fn a_queryable_undeclared_while_a_query_owes_it_a_call_is_let_go_of_after_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use std::sync::Mutex;
        use wz_capi_port::{EntityRow, QueryRow, QueryableSink};
        use wz_session_core::query_sink::{AnswerParts, QueryRef};

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let ids: Arc<Mutex<Option<[EntityRow; 2]>>> = Arc::default();
        let called = Arc::new(AtomicUsize::new(0));
        let counts = Counts::default();
        let sink = |me: usize| -> QueryableSink {
            let (ids, called, dropped) = (
                ids.clone(),
                called.clone(),
                counts.callbacks_dropped.clone(),
            );
            let undeclaring = engine.clone();
            let guard = Dropped(dropped);
            QueryableSink::shared(
                move |query: &QueryRef<'_>, row: QueryRow, _queryable: wz_capi_port::QblId| {
                    let _held = &guard;
                    called.fetch_add(1, Ordering::SeqCst);
                    let both = ids.lock().unwrap().take();
                    if let Some(both) = both {
                        undeclaring.undeclare_entity(both[1 - me]);
                    }
                    let key = query.keyexpr;
                    undeclaring
                        .reply_query(
                            row,
                            key,
                            &(&AnswerParts::keyed(key, b"one")).into(),
                            wz_session_core::query_sink::ReplyFrom::default(),
                        )
                        .expect("a reply on the query's own key");
                },
            )
        };
        let declare = |me: usize| {
            engine
                .declare_entity_on_wire(
                    "demo/drop/owed",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(Locality::Remote, false, false, sink(me)),
                )
                .expect("a row is free")
                .id
        };
        let both = [declare(0), declare(1)];
        *ids.lock().unwrap() = Some(both);
        sim.reads_until(&engine, "the router to see both queryables", || {
            router.seen(|s| s.declares) >= 2
        });

        router.send(super::Command::Query(5, "demo/drop/owed"));
        sim.reads_until(&engine, "the reply and the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "final"],
            "CONTROL: the first callback's reply, then the Final"
        );
        sim.reads_until(&engine, "the undeclared queryable's callback to go", || {
            counts.callbacks_dropped() >= 1
        });
        assert_eq!(
            called.load(Ordering::SeqCst),
            1,
            "the undeclared queryable is handed nothing of the query it was owed"
        );
        assert_eq!(
            counts.callbacks_dropped(),
            1,
            "the undeclared queryable's callback is let go of once, the other's is held"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            counts.callbacks_dropped(),
            2,
            "the queryable still declared is let go of with the close"
        );
    });
}

/// A liveliness subscriber undeclared while a token's delivery owes it a call is handed nothing
/// more, and its callback is let go of once, after that call ended: two subscribers on one key are
/// owed one token's appearance, and whichever's callback runs first undeclares the other. The
/// CONTROL is the first callback, which is handed the token.
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscriber_undeclared_while_a_token_owes_it_a_call_is_let_go_of_after_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use std::sync::Mutex;
        use wz_capi_port::{EntityRow, LivelinessSink};
        use wz_session_core::declare::liveliness_sample::LivelinessSample;

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let ids: Arc<Mutex<Option<[EntityRow; 2]>>> = Arc::default();
        let called = Arc::new(AtomicUsize::new(0));
        let counts = Counts::default();
        let sink = |me: usize| -> LivelinessSink {
            let (ids, called) = (ids.clone(), called.clone());
            let guard = Dropped(counts.callbacks_dropped.clone());
            let undeclaring = engine.clone();
            LivelinessSink::shared(move |_sample: LivelinessSample<'_>| {
                let _held = &guard;
                called.fetch_add(1, Ordering::SeqCst);
                let both = ids.lock().unwrap().take();
                if let Some(both) = both {
                    undeclaring.undeclare_entity(both[1 - me]);
                }
            })
        };
        let declare = |me: usize| {
            engine
                .declare_entity_on_wire(
                    "demo/drop/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink(me)),
                )
                .expect("a row is free")
                .id
        };
        let both = [declare(0), declare(1)];
        *ids.lock().unwrap() = Some(both);
        sim.reads_until(&engine, "the router to see both Interests", || {
            router.seen(|s| s.interests) >= 2
        });

        router.send(super::Command::DeclareToken(1, "demo/drop/t"));
        sim.reads_until(
            &engine,
            "the undeclared subscriber's callback to go",
            || counts.callbacks_dropped() >= 1,
        );
        assert_eq!(
            called.load(Ordering::SeqCst),
            1,
            "CONTROL: the first callback is handed the token, the undeclared one nothing"
        );
        assert_eq!(
            counts.callbacks_dropped(),
            1,
            "the undeclared subscriber's callback is let go of once, the other's is held"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            counts.callbacks_dropped(),
            2,
            "the subscriber still declared is let go of with the close"
        );
    });
}

/// A matching listener undeclared from inside its own callback is called that once and let go of
/// as the call returns, by the thread that made it: the row it was taken out of for the call is
/// gone, so it is not put back.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listener_undeclared_from_its_own_callback_is_let_go_of_after_the_call() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let token = Arc::new(());
        let alive = Arc::downgrade(&token);
        let calls = Arc::new(AtomicUsize::new(0));
        let id_at = Arc::new(std::sync::OnceLock::new());
        let sink = {
            let engine = engine.clone();
            let calls = Arc::clone(&calls);
            let id_at = Arc::clone(&id_at);
            MatchingSink::shared(move |_matching: bool| {
                let _ = &token;
                calls.fetch_add(1, Ordering::SeqCst);
                if let Some(&id) = id_at.get() {
                    engine.undeclare_matching_listener(id);
                }
            })
        };
        let id = engine
            .declare_matching_listener(FilterPlane::Subscribers, "demo/drop/m", sink, false)
            .expect("a row is free");
        assert!(id_at.set(id).is_ok());
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        router.send(super::Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the listener to be told and let go of", || {
            alive.upgrade().is_none()
        });
        assert_eq!(calls.load(Ordering::SeqCst), 1, "told once, then gone");
    });
}

/// Two listeners owed their verdict in one delivery, the first undeclaring itself from inside its
/// call: the hand-out that finds the first's row gone lets its callback go and goes on to the
/// second, which is told once. Turned red by a hand-out that stops at a listener whose row went
/// during its call, or that tells a listener a verdict twice.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listener_gone_during_its_call_leaves_the_next_one_told_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let first_calls = Arc::new(AtomicUsize::new(0));
        let id_at = Arc::new(std::sync::OnceLock::new());
        let first = {
            let engine = engine.clone();
            let calls = Arc::clone(&first_calls);
            let id_at = Arc::clone(&id_at);
            MatchingSink::shared(move |_matching: bool| {
                calls.fetch_add(1, Ordering::SeqCst);
                if let Some(&id) = id_at.get() {
                    engine.undeclare_matching_listener(id);
                }
            })
        };
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let second = {
            let told = Arc::clone(&told);
            MatchingSink::shared(move |matching: bool| told.lock().unwrap().push(matching))
        };
        let id = engine
            .declare_matching_listener(FilterPlane::Subscribers, "demo/drop/m", first, false)
            .expect("a row is free");
        assert!(id_at.set(id).is_ok());
        engine
            .declare_matching_listener(FilterPlane::Subscribers, "demo/drop/m", second, false)
            .expect("a row is free");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        router.send(super::Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the second listener to be told", || {
            !told.lock().unwrap().is_empty()
        });
        assert_eq!(first_calls.load(Ordering::SeqCst), 1, "the first told once");
        assert_eq!(*told.lock().unwrap(), [true], "the second told once");
    });
}

/// What an end made on one thread does while another thread's read runs a call of the callback it
/// ends, every schedule of the two run by the model checker: a wait nothing ends is a deadlock,
/// which the checker reports with the schedule that led there.
#[cfg(all(feature = "threads", feature = "model"))]
pub(super) mod searches {
    use super::super::sim::{every_schedule, StandIn};
    use super::super::Command;
    use super::*;
    use crate::EngineHold;
    use std::sync::atomic::AtomicBool;
    #[cfg(feature = "push")]
    use std::sync::Mutex;
    use std::sync::OnceLock;
    use wz_host_sync::model::{scope, switch_point};
    use wz_host_sync::Parker;

    /// The router of `sim` and a session open to it.
    fn opened(sim: &Sim) -> (StandIn, EngineHold<IpEngine>) {
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        (router, engine)
    }

    /// A session a search opens gives its faces to a pool of owners of the search's run, not to
    /// the process's, whose places the sessions of the tests beside it fill and empty while the
    /// search replays what it read of them. Turned red by a world that leaves its sessions the
    /// process's pool (`sim::owned_in_the_search`).
    #[test]
    #[cfg(wz_owners)]
    fn a_searched_session_gives_its_faces_to_a_pool_of_the_searchs_own() {
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            assert!(
                !core::ptr::eq(engine.pool(), &crate::engine::owners::PROCESS),
                "the session gives its faces to the process's pool"
            );
        });
    }

    /// A call of a callback one thread makes, which another waits to begin.
    #[derive(Default)]
    struct Call {
        begun: Parker,
        ended: AtomicBool,
    }

    impl Call {
        /// The call itself: another thread may run between its begin and its end.
        fn run(&self) {
            self.begun.unpark();
            switch_point();
            self.ended.store(true, Ordering::SeqCst);
        }

        /// Wait for the call to begin.
        fn begins(&self) {
            self.begun.park();
        }

        fn ended(&self) -> bool {
            self.ended.load(Ordering::SeqCst)
        }
    }

    /// A matching listener's callback that makes `call` and holds what the answer's weak names.
    #[cfg(feature = "key-matching-listener")]
    fn calling(call: &Arc<Call>) -> (MatchingSink, Weak<()>) {
        let token = Arc::new(());
        let alive = Arc::downgrade(&token);
        let call = Arc::clone(call);
        let sink = MatchingSink::shared(move |_matching: bool| {
            let _ = &token;
            call.run();
        });
        (sink, alive)
    }

    /// A matching listener's callback that does nothing and holds what the answer's weak names.
    #[cfg(feature = "key-matching-listener")]
    fn idle() -> (MatchingSink, Weak<()>) {
        let token = Arc::new(());
        let alive = Arc::downgrade(&token);
        let sink = MatchingSink::shared(move |_matching: bool| {
            let _ = &token;
        });
        (sink, alive)
    }

    /// A matching listener undeclared on another thread while its callback runs: the undeclaration
    /// returns only once the call has returned and the callback is let go of, as an entity's does,
    /// while the thread that called it goes on. The undeclaration from inside a callback, which
    /// returns at once, is the test of a listener undeclared from its own callback. Turned
    /// red by an undeclaration that returns with the call still running or the callback still held.
    #[cfg(feature = "key-matching-listener")]
    #[test]
    fn a_listeners_undeclaration_on_another_thread_waits_for_its_running_call() {
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let call = Arc::<Call>::default();
            let (sink, alive) = calling(&call);
            let id = engine
                .declare_matching_listener(FilterPlane::Subscribers, "demo/wait/m", sink, false)
                .expect("a row is free");
            sim.reads_until(&engine, "the router to see the Interest", || {
                router.seen(|s| s.interests) >= 1
            });
            router.send(Command::DeclareSubscriber(1, "demo/**"));
            scope(|threads| {
                let undeclaring = threads.spawn(|| {
                    call.begins();
                    engine.undeclare_matching_listener(id);
                    (call.ended(), alive.upgrade().is_none())
                });
                sim.reads_until(&engine, "the listener's call", || call.ended());
                assert_eq!(
                    undeclaring.join(),
                    (true, true),
                    "it returned after the call, with the callback let go of"
                );
            });
        });
    }

    /// An undeclaration waits for its own listener's running call alone: while one listener's
    /// callback runs on another thread, a second listener, in no call, is undeclared and its
    /// callback let go of, and the call goes on after that and not before. Turned red, as a
    /// deadlock, by a wait on any listener's call rather than the undeclared one's.
    #[cfg(feature = "key-matching-listener")]
    #[test]
    fn a_listeners_undeclaration_waits_for_no_other_listeners_call() {
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let (begun, undeclared) = (Arc::<Parker>::default(), Arc::<Parker>::default());
            let called = Arc::<AtomicBool>::default();
            let running = {
                let (begun, undeclared) = (begun.clone(), undeclared.clone());
                let called = called.clone();
                MatchingSink::shared(move |_matching: bool| {
                    begun.unpark();
                    undeclared.park();
                    called.store(true, Ordering::SeqCst);
                })
            };
            let running_id = engine
                .declare_matching_listener(FilterPlane::Subscribers, "demo/own/m", running, false)
                .expect("a row is free");
            let (idle, idle_alive) = idle();
            let idle = engine
                .declare_matching_listener(FilterPlane::Subscribers, "demo/other/m", idle, false)
                .expect("a row is free");
            sim.reads_until(&engine, "the router to see the Interests", || {
                router.seen(|s| s.interests) >= 2
            });
            router.send(Command::DeclareSubscriber(1, "demo/own/**"));
            scope(|threads| {
                let undeclaring = threads.spawn(|| {
                    begun.park();
                    engine.undeclare_matching_listener(idle);
                    let let_go = idle_alive.upgrade().is_none();
                    undeclared.unpark();
                    let_go
                });
                sim.reads_until(&engine, "the first listener's call", || {
                    called.load(Ordering::SeqCst)
                });
                assert!(undeclaring.join(), "the idle callback was let go of");
            });
            engine.undeclare_matching_listener(running_id);
        });
    }

    /// A write filter undeclared on another thread while one of its two listeners' callbacks runs:
    /// the undeclaration returns only once that call has returned, with both listeners' callbacks
    /// let go of and the filter gone. Turned red by an undeclaration that returns with the call
    /// still running, or that stops after the first listener it takes and leaves the other one or
    /// the filter standing.
    #[cfg(feature = "key-matching-listener")]
    #[test]
    fn a_filters_undeclaration_waits_for_its_listeners_running_call_and_takes_both() {
        use wz_session_core::declare_form::InterestAsk;

        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let key = "demo/filter/wait";
            let filter = engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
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
                .expect("a row is free")
                .id;
            let call = Arc::<Call>::default();
            let ((running, running_alive), (idle, idle_alive)) = (calling(&call), idle());
            for sink in [running, idle] {
                engine
                    .declare_filter_matching_listener(filter, sink)
                    .expect("a row is free");
            }
            sim.reads_until(&engine, "the router to see the Interest", || {
                router.seen(|s| s.interests) >= 1
            });
            router.send(Command::DeclareSubscriber(1, "demo/**"));
            scope(|threads| {
                let undeclaring = threads.spawn(|| {
                    call.begins();
                    engine.undeclare_write_filter(filter);
                    (
                        call.ended(),
                        running_alive.upgrade().is_none(),
                        idle_alive.upgrade().is_none(),
                    )
                });
                sim.reads_until(&engine, "the first listener's call", || call.ended());
                assert_eq!(
                    undeclaring.join(),
                    (true, true, true),
                    "it returned after the call, with both listeners let go of"
                );
            });
            assert!(
                engine.filter_key_loan(filter).is_none(),
                "the filter itself went"
            );
        });
    }

    /// A get whose deadline passes on another thread while its callback runs for a reply, which then
    /// closes the session: the get is told of its deadline once that call returned, by whichever
    /// thread ends it, and its callback let go of last, before the close returns. The calls of one
    /// get never overlap. Turned red by an end handed beside the call
    /// (`SessionTables::take_get`), by one left to a call that tells nothing
    /// (`Session::get_call_ended`), or by a close that lets go of an ended get told nothing.
    #[test]
    #[cfg(feature = "query")]
    fn a_get_timed_out_beside_its_call_is_told_after_it_and_before_the_close_returns() {
        use super::super::get::remote_get;
        use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
        use wz_session_core::query_mode::ConsolidationMode;
        use wz_session_core::reply_sink::ReplyRef;

        /// What the callback was handed, and its let-go, in order.
        type Told = Arc<wz_host_sync::Mutex<Vec<String>>>;

        /// Tells its callback let go of.
        struct LetGo(Told);
        impl Drop for LetGo {
            fn drop(&mut self) {
                self.0.lock().push("let go".to_owned());
            }
        }

        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            router.send(Command::Silence);
            sim.reads_until(&engine, "the router to settle", || {
                router.seen(|s| s.settled)
            });
            let told = Told::default();
            let begun = Arc::<Parker>::default();
            let callback = {
                let (told, begun, last) = (told.clone(), begun.clone(), LetGo(told.clone()));
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    let _ = &last;
                    let what = String::from_utf8_lossy(&reply.payload.to_vec()).into_owned();
                    told.lock().push(format!("{what} begins"));
                    begun.unpark();
                    switch_point();
                    told.lock().push(format!("{what} returns"));
                })
            };
            let opts = remote_get().with_consolidation(ConsolidationMode::None);
            let issued = engine.issue_get(
                &GetOrder::plain("demo/g/a", &WireKey::literal(), GetOf::Query(opts.ask())),
                None,
                callback,
            );
            assert_eq!(issued, Ok(1));
            sim.reads_until(&engine, "the router to hold the query", || {
                router.seen(|s| s.queries) == 1
            });
            let rid = router
                .seen(|s| s.request_ids.last().copied())
                .expect("the router holds the query");
            router.send(Command::ReplyBatch(rid, "demo/g/a", 1));
            let at_the_close = scope(|threads| {
                let closing = threads.spawn(|| {
                    begun.park();
                    engine.time_out_every_get();
                    SessionDrive::close(&*engine);
                    told.lock().clone()
                });
                // The closing thread runs beside the call, or once this one waits for it.
                sim.reads_until(&engine, "the reply's call", || told.lock().len() >= 2);
                closing.join()
            });
            assert_eq!(
                at_the_close,
                [
                    "v begins",
                    "v returns",
                    "Timeout begins",
                    "Timeout returns",
                    "let go"
                ]
            );
        });
    }

    /// A declaration made once the close has begun is refused as on a closed session, its callback
    /// let go of with the refusal, though the close still waits for the subscriber's call to end: a
    /// subscriber's callback waits until the close has begun on another thread, then declares. The
    /// CONTROL is the declaration made before the close, which stands. Turned red by a close that
    /// takes declarations until it marks the session closed.
    #[test]
    #[cfg(feature = "push")]
    fn a_declaration_made_once_the_close_has_begun_is_refused_closed() {
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let late = Counts::default();
            let late_answer: Arc<Mutex<Option<Result<(), Refusal>>>> = Arc::default();
            let begun = Arc::<Parker>::default();
            let sink = {
                let session = EngineHold::downgrade(&engine);
                let late_sink = Mutex::new(Some(late.subscriber_sink()));
                let (late_answer, begun) = (late_answer.clone(), begun.clone());
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let engine = session.upgrade().expect("the session is open");
                    begun.unpark();
                    while !engine.is_closing() {
                        wz_host_sync::spin_loop();
                    }
                    let sink = late_sink.lock().unwrap().take().expect("one late sink");
                    let answer = declare(&engine, "demo/closing/late", sink).map(|_| ());
                    *late_answer.lock().unwrap() = Some(answer);
                })
            };
            declare(&engine, "demo/closing/**", sink).expect("CONTROL: declared before the close");
            router.send(Command::Push("demo/closing/a", b"p"));
            scope(|threads| {
                let closing = threads.spawn(|| {
                    begun.park();
                    SessionDrive::close(&*engine);
                });
                sim.reads_until(&engine, "the late declaration", || {
                    late_answer.lock().unwrap().is_some()
                });
                closing.join();
            });
            assert_eq!(
                *late_answer.lock().unwrap(),
                Some(Err(Refusal::Closed)),
                "a declaration made once the close began is refused closed"
            );
            assert_eq!(
                late.callbacks_dropped(),
                1,
                "its callback was let go of with the refusal"
            );
        });
    }

    /// An undeclaration of a row the close took while a call of it still runs waits, as one before
    /// the close does, until that call has returned and its callback was let go of, and answers
    /// that a close ended it: the subscriber's callback closes the session, which returns with the
    /// call still running, and another thread then undeclares the subscriber. Turned red by an
    /// undeclaration that answers a closed session at once, or one that answers it retracted the
    /// row.
    #[test]
    #[cfg(feature = "push")]
    fn an_undeclaration_after_the_close_waits_for_the_rows_call_and_answers_closed() {
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let counts = Counts::default();
            let call = Arc::<Call>::default();
            let sink = {
                let guard = Dropped(counts.callbacks_dropped.clone());
                let session = EngineHold::downgrade(&engine);
                let call = call.clone();
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &guard;
                    SessionDrive::close(&*session.upgrade().expect("the session is open"));
                    call.run();
                })
            };
            let id = declare(&engine, "demo/closed/**", sink).expect("declared");
            router.send(Command::Push("demo/closed/a", b"p"));
            scope(|threads| {
                let undeclaring = threads.spawn(|| {
                    call.begins();
                    let answer = engine.undeclare_entity(id);
                    (answer, call.ended(), counts.callbacks_dropped())
                });
                sim.reads_until(&engine, "the call that closes", || call.ended());
                assert_eq!(
                    undeclaring.join(),
                    (wz_capi_port::Retraction::Closed, true, 1),
                    "it answers the close, after the call, with the callback let go of"
                );
            });
            assert_eq!(counts.callbacks_dropped(), 1, "let go of once");
        });
    }

    /// Counts its own drop once it ended: another thread may run between its begin and its end.
    struct SlowDrop(Arc<AtomicUsize>);

    impl Drop for SlowDrop {
        fn drop(&mut self) {
            switch_point();
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Two closes of one session, each on a thread of its own, both return once the callback's
    /// drop ended, whichever of the two runs it. Turned red by a second close that waits for the
    /// session to be released alone (`Session::close_again`), which returns ahead of the drop the
    /// first still runs.
    #[test]
    fn two_closes_both_return_after_the_callbacks_drop_ended() {
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            let dropped = Arc::<AtomicUsize>::default();
            let guard = SlowDrop(dropped.clone());
            let sink = SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                let _held = &guard;
            });
            declare(&engine, "demo/twice/**", sink).expect("declared");
            let closes = || {
                SessionDrive::close(&*engine);
                dropped.load(Ordering::SeqCst)
            };
            let seen = scope(|threads| {
                let beside = threads.spawn(closes);
                let here = closes();
                (here, beside.join())
            });
            assert_eq!(seen, (1, 1), "the drops that ended as each close returned");
        });
    }

    /// A close beside one made inside a callback returns once that callback returned and its drop
    /// ended, though the first close, which its own callback cannot wait for, returned long before.
    /// Turned red by a second close that waits for the first alone (`Session::close_again`).
    #[test]
    #[cfg(feature = "push")]
    fn a_close_beside_one_made_in_a_callback_waits_for_the_callback() {
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let dropped = Arc::<AtomicUsize>::default();
            let call = Arc::<Call>::default();
            let sink = {
                let guard = SlowDrop(dropped.clone());
                let session = EngineHold::downgrade(&engine);
                let call = call.clone();
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &guard;
                    SessionDrive::close(&*session.upgrade().expect("the session is open"));
                    call.run();
                })
            };
            declare(&engine, "demo/inside/**", sink).expect("declared");
            router.send(Command::Push("demo/inside/a", b"p"));
            scope(|threads| {
                let closing = threads.spawn(|| {
                    call.begins();
                    SessionDrive::close(&*engine);
                    (call.ended(), dropped.load(Ordering::SeqCst))
                });
                sim.reads_until(&engine, "the call that closes", || call.ended());
                assert_eq!(
                    closing.join(),
                    (true, 1),
                    "the call and the drop, as the close beside returned"
                );
            });
        });
    }

    /// Closes the session as it drops, then undeclares another row of it.
    struct Asks {
        session: EngineHold<IpEngine>,
        other: Arc<OnceLock<wz_capi_port::EntityRow>>,
        answered: Arc<OnceLock<wz_capi_port::Retraction>>,
    }

    impl Asks {
        /// What the drop asks, of the session's thread that runs it.
        fn ask(&self) {
            SessionDrive::close(&*self.session);
            let other = *self.other.get().expect("declared before the drop");
            let first = self.answered.set(self.session.undeclare_entity(other));
            first.expect("dropped once");
        }
    }

    impl Drop for Asks {
        fn drop(&mut self) {
            self.ask();
        }
    }

    /// The other row a callback's drop asks for ([`Asks`]), and what it was answered.
    #[derive(Default)]
    struct Asked {
        other: Arc<OnceLock<wz_capi_port::EntityRow>>,
        answered: Arc<OnceLock<wz_capi_port::Retraction>>,
        counts: Counts,
    }

    impl Asked {
        fn of(&self, engine: &EngineHold<IpEngine>) -> Asks {
            Asks {
                session: engine.clone(),
                other: Arc::clone(&self.other),
                answered: Arc::clone(&self.answered),
            }
        }

        /// Declare the other row, after the one whose callback's drop asks for it, so the close
        /// reaches that one first.
        fn declare_other(&self, engine: &IpEngine) {
            let row = declare(engine, "demo/asks/other", self.counts.subscriber_sink());
            self.other
                .set(row.expect("declared"))
                .expect("declared once");
        }

        /// The drop's undeclaration was answered as one after the close, and the other row's
        /// callback was let go of once.
        fn ended(&self) {
            assert_eq!(
                self.answered.get(),
                Some(&wz_capi_port::Retraction::Closed),
                "the undeclaration the drop made"
            );
            assert_eq!(
                self.counts.callbacks_dropped(),
                1,
                "the other row's callback"
            );
        }
    }

    /// What a callback's drop, run by the session's close, asks of the session is answered at
    /// once, as inside a callback: a close again, and the undeclaration of a row whose own
    /// callback the close did not reach yet, which it lets go of after, once. Turned red, as a
    /// deadlock of the close with itself, by a drop the close does not run as a delivery
    /// (`Session::drop_by`).
    #[test]
    fn a_callbacks_drop_in_the_close_closes_and_undeclares_without_a_wait() {
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            let asked = Asked::default();
            let asks = asked.of(&engine);
            let sink = SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                let _held = &asks;
            });
            declare(&engine, "demo/asks/a", sink).expect("declared");
            asked.declare_other(&engine);
            SessionDrive::close(&*engine);
            asked.ended();
        });
    }

    /// As [`a_callbacks_drop_in_the_close_closes_and_undeclares_without_a_wait`] for what a
    /// callback's drop left to run once no delivery is in flight, as an advanced subscriber's column
    /// leaves the callback it holds. Turned red, as a deadlock of the close with itself, by a
    /// deferred let-go run once the delivery it was deferred in ended and in none of its own
    /// (`Deliveries::pay_owed`).
    #[test]
    fn a_let_go_a_drop_in_the_close_defers_closes_and_undeclares_without_a_wait() {
        /// Has the session let go of what it holds, as a column has it let go of a callback.
        struct Defers {
            session: EngineHold<IpEngine>,
            node: Arc<wz_capi_port::DeferredLetGo>,
        }

        impl Drop for Defers {
            fn drop(&mut self) {
                // SAFETY: the node stands in the test's frame until its function ran, and is
                // deferred once, here.
                unsafe {
                    self.session
                        .defer_let_go(core::ptr::NonNull::from(&*self.node))
                };
            }
        }

        unsafe fn lets_go(at: *mut core::ffi::c_void) {
            // SAFETY: the box the test leaked for this one call.
            drop(unsafe { Box::from_raw(at.cast::<Asks>()) });
        }

        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            let asked = Asked::default();
            let asks = Box::into_raw(Box::new(asked.of(&engine)));
            // SAFETY: `lets_go` is called with the box once, on whichever thread.
            let node = Arc::new(unsafe { wz_capi_port::DeferredLetGo::new(lets_go, asks.cast()) });
            let defers = Defers {
                session: engine.clone(),
                node: Arc::clone(&node),
            };
            let sink = SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                let _held = &defers;
            });
            declare(&engine, "demo/asks/a", sink).expect("declared");
            asked.declare_other(&engine);
            SessionDrive::close(&*engine);
            asked.ended();
        });
    }

    /// As [`a_callbacks_drop_in_the_close_closes_and_undeclares_without_a_wait`] for the drop at the
    /// end of a run of Pushes, one of whose calls closed the session, which that close left it to: a
    /// run's call ends after its deliveries. Turned red in a build with `push-runs`, as a deadlock
    /// of the read with itself, by a row let go of at its last call's end in no delivery
    /// (`Session::let_go_over`).
    #[test]
    #[cfg(feature = "push")]
    fn a_callbacks_drop_at_the_end_of_its_closing_call_undeclares_without_a_wait() {
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let asked = Asked::default();
            let asks = asked.of(&engine);
            let handed = AtomicUsize::new(0);
            let sink = SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                // The first of the frame is handed alone, the next in a run.
                if handed.fetch_add(1, Ordering::SeqCst) == 1 {
                    SessionDrive::close(&*asks.session);
                }
            });
            declare(&engine, "demo/asks/a", sink).expect("declared");
            asked.declare_other(&engine);
            router.send(Command::PushBatch("demo/asks/a", 3));
            sim.reads_until(&engine, "the drop after the call", || {
                asked.answered.get().is_some()
            });
            asked.ended();
        });
    }

    /// As [`a_callbacks_drop_in_the_close_closes_and_undeclares_without_a_wait`] for the drop an
    /// undeclaration runs, which waited for its row's running call: the close it makes ends, and the
    /// undeclaration after it. Turned red, as a deadlock of the undeclaration with itself, by a
    /// close (`Session::join_rest`) or an undeclaration after one (`Session::undeclare_row`) that
    /// waits for the drop it is made in.
    #[test]
    #[cfg(feature = "push")]
    fn a_callbacks_drop_in_its_undeclaration_closes_and_undeclares_without_a_wait() {
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let asked = Asked::default();
            let call = Arc::<Call>::default();
            let sink = {
                let (asks, call) = (asked.of(&engine), call.clone());
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &asks;
                    call.run();
                })
            };
            let id = declare(&engine, "demo/asks/a", sink).expect("declared");
            asked.declare_other(&engine);
            router.send(Command::Push("demo/asks/a", b"p"));
            scope(|threads| {
                let undeclaring = threads.spawn(|| {
                    call.begins();
                    engine.undeclare_entity(id)
                });
                sim.reads_until(&engine, "the call", || call.ended());
                assert_eq!(undeclaring.join(), wz_capi_port::Retraction::Retracted);
            });
            asked.ended();
        });
    }

    /// Makes its call as it drops, as a callback's drop that takes its time.
    struct DropCalls(Arc<Call>);

    impl Drop for DropCalls {
        fn drop(&mut self) {
            self.0.run();
        }
    }

    /// A close made while `lets_go` runs the drop that makes `call`, on another thread, returns
    /// after that drop: what the callback held is its program's again once the close returned.
    fn a_close_waits_for_the_drop_of(
        engine: &EngineHold<IpEngine>,
        call: &Call,
        lets_go: impl FnOnce() + Send,
    ) {
        scope(|threads| {
            let letting_go = threads.spawn(lets_go);
            call.begins();
            SessionDrive::close(&**engine);
            let over = call.ended();
            letting_go.join();
            assert!(over, "the close returned while the drop ran");
        });
    }

    /// A close waits for the drop of a subscriber's callback its undeclaration runs on another
    /// thread, as zenoh-pico's waits on its session's sync group. Turned red by an undeclaration
    /// that does not count the row it took (`Session::undeclare_row`), or a close that does not
    /// wait for the count (`Session::join_rest`).
    #[test]
    fn a_close_waits_for_the_drop_an_undeclaration_beside_it_runs() {
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            let call = Arc::<Call>::default();
            let guard = DropCalls(call.clone());
            let sink = SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                let _held = &guard;
            });
            let id = declare(&engine, "demo/beside/a", sink).expect("declared");
            a_close_waits_for_the_drop_of(&engine, &call, || {
                let _ = engine.undeclare_entity(id);
            });
        });
    }

    /// As [`a_close_waits_for_the_drop_an_undeclaration_beside_it_runs`] for a get another thread
    /// cancels: whichever of the two takes it out, its end is over as the close returned. The close
    /// waits for no beginning of that end, which is a delivery once it began. Turned red by a
    /// canceller that does not count the get it took (`Session::retire_gets_by`).
    #[test]
    #[cfg(feature = "query")]
    fn a_close_waits_for_the_end_a_cancellation_beside_it_runs() {
        unsafe fn ends(
            owner: *mut core::ffi::c_void,
            _tag: u64,
            _end: wz_capi_port::GetOutcome,
            _: wz_capi_port::LegsLeft<'_>,
        ) {
            // SAFETY: the owner is a `Call` that stands for the test (below).
            unsafe { &*owner.cast::<Call>() }.run();
        }
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            router.send(Command::Silence);
            sim.reads_until(&engine, "the router to settle", || {
                router.seen(|seen| seen.settled)
            });
            let call = Arc::<Call>::default();
            let owner = Arc::as_ptr(&call).cast_mut().cast::<core::ffi::c_void>();
            // SAFETY: the call stands until the test ends, after the get did, and neither function
            // holds a lock the engine does.
            let callback = unsafe {
                wz_capi_port::ReplyCallback::of_owner(
                    super::super::get::owner_reply,
                    owner,
                    1,
                    ends,
                )
            };
            let name = wz_capi_port::GetsOwner::of_place(owner);
            let options = super::super::get::remote_get();
            let issued = engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/beside/get",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(wz_session_core::query_parts::QueryAsk {
                        owner: Some(name),
                        ..options.ask()
                    }),
                ),
                None,
                callback,
            );
            assert_eq!(issued, Ok(1), "asked");
            scope(|threads| {
                let cancelling = threads.spawn(|| {
                    wz_capi_port::SessionApi::cancel_gets_of(&*engine, name, true);
                });
                SessionDrive::close(&*engine);
                let over = call.ended();
                cancelling.join();
                assert!(over, "the close returned before the get's end was over");
            });
        });
    }

    /// As [`a_close_waits_for_the_drop_an_undeclaration_beside_it_runs`] for a listener of the faces
    /// that the program's listeners stop. Turned red by a stop that is not counted
    /// (`Session::stop_face_listener`).
    #[test]
    #[cfg(feature = "connectivity")]
    fn a_close_waits_for_the_drop_a_stopped_face_listener_beside_it_runs() {
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            let call = Arc::<Call>::default();
            let guard = DropCalls(call.clone());
            a_close_waits_for_the_drop_of(&engine, &call, || {
                engine.stop_face_listener(|()| drop(guard));
            });
        });
    }

    /// As [`a_close_waits_for_the_drop_an_undeclaration_beside_it_runs`] for a declaration watch.
    /// Turned red by an undeclaration that does not count the watch it took
    /// (`Session::undeclare_decl_watch`).
    #[test]
    #[cfg(feature = "remote-declaration-watch")]
    fn a_close_waits_for_the_drop_of_a_watch_undeclared_beside_it() {
        use wz_capi_port::DeclWatchSink;
        use wz_session_core::decl_watch::{DeclPlane, DeclWatchEvent, DeclWatchKey};
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            let call = Arc::<Call>::default();
            let guard = DropCalls(call.clone());
            let sink = DeclWatchSink::Shared(Arc::new(move |_: DeclWatchEvent<'_>| {
                let _held = &guard;
            }));
            let watch = engine
                .declare_decl_watch(DeclPlane::Subscribers, DeclWatchKey::default(), sink)
                .expect("watched");
            a_close_waits_for_the_drop_of(&engine, &call, || {
                let _ = engine.undeclare_entity(watch);
            });
        });
    }

    /// As [`a_close_waits_for_the_drop_an_undeclaration_beside_it_runs`] for a periodic job. Turned
    /// red by a stop that does not count the job it took (`Session::stop_ticker`).
    #[test]
    #[cfg(feature = "ticker")]
    fn a_close_waits_for_the_drop_of_a_job_stopped_beside_it() {
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            let call = Arc::<Call>::default();
            let guard = DropCalls(call.clone());
            let tick = wz_capi_port::Tick::shared(move || {
                let _held = &guard;
                true
            });
            let job = engine.start_ticker(1_000, tick).expect("started");
            a_close_waits_for_the_drop_of(&engine, &call, || engine.stop_ticker(job));
        });
    }

    /// A close finds no row whose undeclaration, on another thread, waits for a call of it still,
    /// and returns after that call and the callback's drop all the same. Turned red by an
    /// undeclaration counted from its drop on, and not from the hold that retired the row
    /// (`Session::undeclare_row`).
    #[test]
    #[cfg(feature = "push")]
    fn a_close_waits_for_the_call_an_undeclaration_beside_it_waits_for() {
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let call = Arc::<Call>::default();
            let dropped = Arc::<AtomicUsize>::default();
            let sink = {
                let (guard, call) = (SlowDrop(dropped.clone()), call.clone());
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &guard;
                    call.run();
                })
            };
            let id = declare(&engine, "demo/beside/a", sink).expect("declared");
            router.send(Command::Push("demo/beside/a", b"p"));
            scope(|threads| {
                let ending = threads.spawn(|| {
                    call.begins();
                    scope(|threads| {
                        let undeclaring = threads.spawn(|| {
                            let _ = engine.undeclare_entity(id);
                        });
                        SessionDrive::close(&*engine);
                        let seen = (call.ended(), dropped.load(Ordering::SeqCst));
                        undeclaring.join();
                        seen
                    })
                });
                sim.reads_until(&engine, "the call", || call.ended());
                assert_eq!(
                    ending.join(),
                    (true, 1),
                    "the call and the drop, as the close returned"
                );
            });
        });
    }

    /// Two undeclarations beside each other, the drop of each closing the session and undeclaring
    /// one row more, both return. Turned red, as a deadlock, by a close made in one of the drops that
    /// waits for the other drop, or for the close made in it (`Session::close`, `Session::join_rest`).
    #[test]
    fn two_undeclarations_whose_drops_close_the_session_both_return() {
        every_schedule(|sim| {
            let (_router, engine) = opened(sim);
            let asked = [Asked::default(), Asked::default()];
            let ids = asked.each_ref().map(|asked| {
                let asks = asked.of(&engine);
                let sink = SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &asks;
                });
                let id = declare(&engine, "demo/asks/a", sink).expect("declared");
                asked.declare_other(&engine);
                id
            });
            let [one, other] = ids;
            scope(|threads| {
                let beside = threads.spawn(|| {
                    let _ = engine.undeclare_entity(one);
                });
                let _ = engine.undeclare_entity(other);
                beside.join();
            });
            SessionDrive::close(&*engine);
            for asked in &asked {
                asked.ended();
            }
        });
    }

    /// An undeclaration that does not wait returns while a call of its row runs on another thread,
    /// the callback still held, and that call, which goes on once the undeclaration has returned
    /// and not before, lets the callback go as it returns, once. Turned red by a detached
    /// undeclaration that joins the row's calls (`undeclare_entity_as` not `DETACHED`), as a
    /// deadlock, or by a callback never let go of.
    #[test]
    #[cfg(feature = "push")]
    fn a_detached_undeclaration_returns_while_the_rows_call_runs_and_the_call_lets_go() {
        every_schedule(|sim| {
            let (router, engine) = opened(sim);
            let counts = Counts::default();
            let (begun, undeclared) = (Arc::<Parker>::default(), Arc::<Parker>::default());
            let returned = Arc::<AtomicBool>::default();
            let sink = {
                let guard = Dropped(counts.callbacks_dropped.clone());
                let (begun, undeclared) = (begun.clone(), undeclared.clone());
                let returned = returned.clone();
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &guard;
                    begun.unpark();
                    undeclared.park();
                    returned.store(true, Ordering::SeqCst);
                })
            };
            let id = declare(&engine, "demo/detached/**", sink).expect("declared");
            router.send(Command::Push("demo/detached/a", b"p"));
            scope(|threads| {
                let undeclaring = threads.spawn(|| {
                    begun.park();
                    engine.undeclare_entity_detached(id);
                    let dropped = counts.callbacks_dropped();
                    undeclared.unpark();
                    dropped
                });
                sim.reads_until(&engine, "the row's call", || {
                    returned.load(Ordering::SeqCst)
                });
                assert_eq!(
                    undeclaring.join(),
                    0,
                    "CONTROL: the callback is held while its call runs"
                );
            });
            assert_eq!(
                counts.callbacks_dropped(),
                1,
                "the call that ended last let the callback go"
            );
            engine.undeclare_entity_detached(id);
            assert_eq!(
                counts.callbacks_dropped(),
                1,
                "let go of once, and a second undeclaration lets go of nothing"
            );
        });
    }

    /// From inside a callback an end does not wait, whichever row it ends: a subscriber's callback
    /// on one thread undeclares another subscriber whose callback runs on another thread, and the
    /// undeclaration returns, the other's callback still held; that callback is let go of only after
    /// its running call has returned, by that call's own release. A wait there would hold two such
    /// callbacks on two threads, each ending the other's row, on each other. Turned red by an
    /// undeclaration from inside a callback that waits for another row's call
    /// (`if self.deliveries.delivers_here()` in `wait_for_let_go`), as a deadlock, or by a callback
    /// let go of while its call still runs.
    #[cfg(all(feature = "push", feature = "local-subscriber"))]
    #[test]
    fn an_undeclaration_inside_a_callback_returns_at_once_and_the_running_call_lets_go() {
        use wz_session_core::publish_options::PublishOptions;

        /// Notes, as it drops, whether the call it was held for had returned.
        struct Probe {
            returned: Arc<AtomicBool>,
            seen: Arc<Mutex<Option<bool>>>,
        }

        impl Drop for Probe {
            fn drop(&mut self) {
                *self.seen.lock().unwrap() = Some(self.returned.load(Ordering::SeqCst));
            }
        }

        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            let returned = Arc::<AtomicBool>::default();
            let seen: Arc<Mutex<Option<bool>>> = Arc::default();
            let (begun, undeclared) = (Arc::<Parker>::default(), Arc::<Parker>::default());
            let running = {
                let probe = Probe {
                    returned: returned.clone(),
                    seen: seen.clone(),
                };
                let (begun, undeclared) = (begun.clone(), undeclared.clone());
                let returned = returned.clone();
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &probe;
                    begun.unpark();
                    undeclared.park();
                    returned.store(true, Ordering::SeqCst);
                })
            };
            let running_id = declare(&engine, "demo/inner/b", running).expect("declared");
            // What the undeclaration inside the session's own delivery answered, and whether the
            // running call's callback was still held then.
            let inner: Arc<OnceLock<(wz_capi_port::Retraction, bool)>> = Arc::default();
            let inner_sink = {
                let session = EngineHold::downgrade(&engine);
                let (inner, seen) = (inner.clone(), seen.clone());
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let engine = session.upgrade().expect("the session is open");
                    let answer = engine.undeclare_entity(running_id);
                    let held = seen.lock().unwrap().is_none();
                    inner.set((answer, held)).expect("called once");
                    undeclared.unpark();
                })
            };
            let inner_id = engine
                .declare_entity_on_wire(
                    "demo/inner/a",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::SessionLocal, inner_sink),
                )
                .expect("declared")
                .id;
            router.send(Command::Push("demo/inner/b", b"p"));
            scope(|threads| {
                let publishing = threads.spawn(|| {
                    begun.park();
                    engine
                        .publish_on_wire_all(
                            "demo/inner/a",
                            &WireKey::literal(),
                            b"v",
                            &PublishOptions::put().with_locality(Locality::SessionLocal),
                        )
                        .expect("the publish is accepted");
                });
                sim.reads_until(&engine, "the other row's call", || {
                    returned.load(Ordering::SeqCst)
                });
                publishing.join();
            });
            assert_eq!(
                inner.get(),
                Some(&(wz_capi_port::Retraction::Retracted, true)),
                "the undeclaration ended the row, its running call's callback held"
            );
            assert_eq!(
                *seen.lock().unwrap(),
                Some(true),
                "let go of only after its running call returned"
            );
            let _ = engine.undeclare_entity(inner_id);
            SessionDrive::close(&*engine);
        });
    }

    /// What a callback of the session's does beside one its read task runs: the task, the program's
    /// on the test's thread, runs the subscriber's callback, which waits for `inside`, made in a
    /// callback the session's own put runs on another thread; that thread does `outside` once the
    /// put returned. The task's run then returns, the subscriber was called at most `most` times
    /// of the two put to it, and no link of the session's is held. CONTROL: the task's callback ran
    /// still as `inside` returned.
    #[cfg(all(feature = "push", feature = "local-subscriber"))]
    fn beside_the_read_tasks_callback(inside: fn(&IpEngine), outside: fn(&IpEngine), most: usize) {
        use wz_session_core::publish_options::PublishOptions;

        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            // The task waits as a host's does, the other thread going on meanwhile.
            sim.waits_block();
            let (begun, made) = (Arc::<Parker>::default(), Arc::<Parker>::default());
            let (calls, returned) = (Arc::<AtomicUsize>::default(), Arc::<AtomicBool>::default());
            let on_task = {
                let (begun, made) = (begun.clone(), made.clone());
                let (calls, returned) = (calls.clone(), returned.clone());
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                        begun.unpark();
                        made.park();
                        returned.store(true, Ordering::SeqCst);
                    }
                })
            };
            declare(&engine, "demo/task/a", on_task).expect("declared");
            let ran_still = Arc::<AtomicBool>::default();
            let on_put = {
                let session = EngineHold::downgrade(&engine);
                let ran_still = ran_still.clone();
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    begun.park();
                    let engine = session.upgrade().expect("the test holds the session");
                    inside(&engine);
                    ran_still.store(!returned.load(Ordering::SeqCst), Ordering::SeqCst);
                    made.unpark();
                })
            };
            engine
                .declare_entity_on_wire(
                    "demo/task/b",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::SessionLocal, on_put),
                )
                .expect("declared");
            engine.arm_program_reader().expect("no read task runs");
            router.send(Command::PushBatch("demo/task/a", 2));
            scope(|threads| {
                let putting = threads.spawn(|| {
                    engine
                        .publish_on_wire_all(
                            "demo/task/b",
                            &WireKey::literal(),
                            b"v",
                            &PublishOptions::put().with_locality(Locality::SessionLocal),
                        )
                        .expect("the publish is accepted");
                    outside(&engine);
                });
                engine.run_program_reader().expect("the task was armed");
                putting.join();
            });
            assert!(
                ran_still.load(Ordering::SeqCst),
                "CONTROL: the task's callback ran still"
            );
            let called = calls.load(Ordering::SeqCst);
            assert!(called <= most, "the subscriber was called {called} times");
            assert_eq!(engine.links_held(), 0, "the links went with the task");
            SessionDrive::close(&*engine);
            assert_eq!(engine.links_let_go(), 1, "let go of once");
        });
    }

    /// A close made in one callback returns while the callback the session's read task runs waits
    /// for it: the task is not waited for, calls no other callback once its own returned, ends, and
    /// lets go of the links the close found it holding. Turned red, as a deadlock of the two, by a
    /// close that stops the read task from inside a callback (`if joins` in `Session::close`), and
    /// by a task that stands up from the seat with the links left to it (the end of
    /// `ReaderBody::run`).
    #[cfg(all(feature = "push", feature = "local-subscriber"))]
    #[test]
    fn a_close_inside_a_callback_waits_for_no_callback_of_the_read_task() {
        beside_the_read_tasks_callback(SessionDrive::close, |_| {}, 1);
    }

    /// A stop of the read task made in a callback is refused, whichever thread runs the callback, as
    /// the task may be in one that waits for it; the task goes on, and the close made after it from
    /// outside waits for the task. Turned red, as a deadlock of the two, by a stop refused on the
    /// task's own thread alone (`Session::stop_read_task`).
    #[cfg(all(feature = "push", feature = "local-subscriber"))]
    #[test]
    fn a_stop_inside_a_callback_waits_for_no_callback_of_the_read_task() {
        beside_the_read_tasks_callback(
            |engine| {
                assert_eq!(
                    SessionDrive::stop_read_task(engine),
                    Err(wz_capi_port::ReadTaskStopRefused::CalledFromReadTask)
                );
            },
            SessionDrive::close,
            2,
        );
    }

    /// A start of a team of read threads made inside a callback, which the system gives one thread
    /// fewer than it asks, returns the refusal though the session holds a message for a subscriber
    /// whose callback waits for that very callback: the thread made already runs no call of the
    /// program's, so the start that joins it waits for none. The thread's body runs on the test's
    /// thread, and the thread the start joins ends with it. CONTROL: the session runs on, and its
    /// next read hands the message over. Turned red, as a deadlock of the two, by a thread that
    /// steps the session before its start stands (`Session::start_stands` in `ReaderBody::run`).
    #[cfg(all(
        feature = "push",
        feature = "local-subscriber",
        feature = "read-team",
        wz_leaders,
        not(wz_owners)
    ))]
    #[test]
    fn a_start_inside_a_callback_refused_a_thread_waits_for_no_callback_of_those_it_made() {
        use wz_capi_port::ReadTaskStartRefused;
        use wz_platform::os;
        use wz_session_core::policy::ConcurrentReads;
        use wz_session_core::publish_options::PublishOptions;

        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let config = sim.config();
            let mut policy = super::super::delivering_locally(&config);
            policy
                .select_concurrent_reads(ConcurrentReads::On)
                .expect("a build with a team admits it on");
            let engine = sim.open_ip_under(config, policy);
            sim.waits_block();
            let started = Arc::<Parker>::default();
            let calls = Arc::<AtomicUsize>::default();
            let on_task = {
                let (started, calls) = (started.clone(), calls.clone());
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    started.park();
                })
            };
            declare(&engine, "demo/task/a", on_task).expect("declared");
            let body = Arc::new(wz_host_sync::Mutex::new(None));
            let (given, ended) = (Arc::<Parker>::default(), Arc::<Parker>::default());
            let asked = Arc::<AtomicUsize>::default();
            let on_put = {
                let session = EngineHold::downgrade(&engine);
                let (body, asked) = (body.clone(), asked.clone());
                let (given, ended) = (given.clone(), ended.clone());
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let engine = session.upgrade().expect("the test holds the session");
                    let refused = engine.start_reader(false, |made| {
                        if asked.fetch_add(1, Ordering::SeqCst) > 0 {
                            return Err(ReadTaskStartRefused::NoThread);
                        }
                        *body.lock() = Some(made);
                        given.unpark();
                        let ended = ended.clone();
                        os::spawn(move || ended.park()).map_err(|_| ReadTaskStartRefused::NoThread)
                    });
                    assert_eq!(refused, Err(ReadTaskStartRefused::NoThread));
                    started.unpark();
                })
            };
            engine
                .declare_entity_on_wire(
                    "demo/task/b",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::SessionLocal, on_put),
                )
                .expect("declared");
            router.send(Command::PushBatch("demo/task/a", 1));
            scope(|threads| {
                let putting = threads.spawn(|| {
                    engine
                        .publish_on_wire_all(
                            "demo/task/b",
                            &WireKey::literal(),
                            b"v",
                            &PublishOptions::put().with_locality(Locality::SessionLocal),
                        )
                        .expect("the publish is accepted");
                });
                given.park();
                let made = body.lock().take().expect("the start gave its body");
                made.run();
                ended.unpark();
                putting.join();
            });
            assert_eq!(asked.load(Ordering::SeqCst), 2, "CONTROL: a second thread");
            assert_eq!(
                calls.load(Ordering::SeqCst),
                0,
                "the thread ran no callback"
            );
            assert!(!SessionDrive::read_task_is_running(&*engine));
            sim.reads_until(&engine, "the message", || calls.load(Ordering::SeqCst) == 1);
            SessionDrive::close(&*engine);
        });
    }

    #[cfg(feature = "push")]
    std::thread_local! {
        /// Whether the thread runs a body as one of the program's callbacks ([`BodyCallbacks`]).
        static RUNS_A_BODY: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    }

    /// The port's callbacks, of an ABI that runs bodies as callbacks of the program's
    /// ([`runs_as_callback`]).
    #[cfg(feature = "push")]
    pub(in crate::tests) enum BodyCallbacks {}

    #[cfg(feature = "push")]
    type OfPort = wz_capi_port::PortCallbacks;

    #[cfg(feature = "push")]
    impl wz_session_core::callbacks::AbiCallbacks for BodyCallbacks {
        type Sample = <OfPort as wz_session_core::callbacks::AbiCallbacks>::Sample;
        type Liveliness = <OfPort as wz_session_core::callbacks::AbiCallbacks>::Liveliness;
        type Matching = <OfPort as wz_session_core::callbacks::AbiCallbacks>::Matching;
        type Queryable = <OfPort as wz_session_core::callbacks::AbiCallbacks>::Queryable;
        type Reply = <OfPort as wz_session_core::callbacks::AbiCallbacks>::Reply;
        type DeclWatch = <OfPort as wz_session_core::callbacks::AbiCallbacks>::DeclWatch;
    }

    #[cfg(feature = "push")]
    impl wz_capi_port::EngineCallbacks for BodyCallbacks {
        type Places = ();
        type FaceListeners = ();

        fn runs_callback_here() -> bool {
            RUNS_A_BODY.get()
        }
    }

    /// Run `body` as one of the program's callbacks on the calling thread.
    #[cfg(feature = "push")]
    pub(in crate::tests) fn runs_as_callback(body: impl FnOnce()) {
        RUNS_A_BODY.set(true);
        body();
        RUNS_A_BODY.set(false);
    }

    /// `end`, made on one thread inside a body its ABI runs as a callback while the subscriber's
    /// callback runs on another and waits for the body, returns with that callback running, which
    /// then returns and is let go of once.
    #[cfg(feature = "push")]
    fn an_end_inside_a_body_waits_for_no_callback(
        end: fn(
            &crate::engine::Session<
                super::super::sim::SimIpLinks,
                super::super::sim::SetClock,
                BodyCallbacks,
            >,
            wz_capi_port::EntityRow,
        ),
    ) {
        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip_as::<BodyCallbacks>();
            let counts = Counts::default();
            let returned = Arc::<AtomicBool>::default();
            let (begun, ended) = (Arc::<Parker>::default(), Arc::<Parker>::default());
            let sink = {
                let guard = Dropped(counts.callbacks_dropped.clone());
                let (begun, ended) = (begun.clone(), ended.clone());
                let returned = returned.clone();
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _held = &guard;
                    begun.unpark();
                    ended.park();
                    returned.store(true, Ordering::SeqCst);
                })
            };
            let row = engine
                .declare_entity_on_wire(
                    "demo/body/a",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("declared")
                .id;
            router.send(Command::Push("demo/body/a", b"p"));
            scope(|threads| {
                let ending = threads.spawn(|| {
                    begun.park();
                    runs_as_callback(|| end(&engine, row));
                    let held = !returned.load(Ordering::SeqCst);
                    ended.unpark();
                    held
                });
                sim.reads_until(&engine, "the row's call", || {
                    returned.load(Ordering::SeqCst)
                });
                assert!(
                    ending.join(),
                    "CONTROL: the callback ran as the end returned"
                );
            });
            SessionDrive::close(&*engine);
            assert_eq!(counts.callbacks_dropped(), 1, "let go of once");
        });
    }

    /// An undeclaration inside a body run as one of the program's callbacks returns without waiting
    /// for the row's running callback, which waits for the body. Turned red, as a deadlock of the
    /// two, by an engine that asks its own deliveries alone whether to wait
    /// (`Session::delivers_here`).
    #[cfg(feature = "push")]
    #[test]
    fn an_undeclaration_inside_a_body_run_as_a_callback_waits_for_no_callback() {
        an_end_inside_a_body_waits_for_no_callback(|engine, row| {
            assert_eq!(
                engine.undeclare_entity(row),
                wz_capi_port::Retraction::Retracted
            );
        });
    }

    /// A close inside a body run as one of the program's callbacks returns without waiting for the
    /// session's running callback, which waits for the body. Turned red as the undeclaration is.
    #[cfg(feature = "push")]
    #[test]
    fn a_close_inside_a_body_run_as_a_callback_waits_for_no_callback() {
        an_end_inside_a_body_waits_for_no_callback(|engine, _row| SessionDrive::close(engine));
    }
}
