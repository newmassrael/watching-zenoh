// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Each callback the program hands a declaration is let go of exactly once: when the declaration is
//! undeclared, when the session closes, or, for a declaration refused, with the refusal itself. An
//! undeclaration after the close lets go of nothing more.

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
use super::{open, open_under, CatchAll, Router};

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
    engine: &super::Engine,
    key: &str,
    sink: SubscriberSink,
) -> Result<wz_capi_port::EntityRow, Refusal> {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink,
            },
        )
        .map(|declared| declared.id)
}

/// Undeclared, a subscriber's callback is let go of once; a second undeclaration lets go of
/// nothing.
#[test]
fn a_subscribers_callback_is_dropped_once_on_undeclare() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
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
}

/// The close lets go of every callback the session held, once; an undeclaration after it lets go
/// of nothing more.
#[test]
fn a_subscribers_callback_is_dropped_once_on_close() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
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
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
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
    assert_eq!(
        engine.subscriber_rows(),
        0,
        "the close emptied the one table of entities"
    );
    assert_eq!(counts.callbacks_dropped(), 1);
    #[cfg(feature = "key-matching-listener")]
    assert!(
        alive.upgrade().is_none(),
        "the listener's sink is let go of"
    );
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
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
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
                wz_capi_port::EntityOrder::Queryable {
                    history: false,
                    complete: false,
                    allowed_origin: Locality::Any,
                    sink
                }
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
                wz_capi_port::EntityOrder::LivelinessSubscriber {
                    history: false,
                    sink
                }
            )
            .is_ok());
    }
    assert_eq!(counts.callbacks_dropped(), 0, "the callbacks are held");
    SessionDrive::close(&*engine);
    let kinds =
        usize::from(cfg!(feature = "queryable")) + usize::from(cfg!(feature = "liveliness"));
    assert_eq!(counts.callbacks_dropped(), kinds, "each kind's");
}

/// A declaration refused for want of a row lets go of its callback with the refusal, once.
#[test]
fn a_refused_subscribers_callback_is_dropped_once_with_the_refusal() {
    let limits = lowered(|l| l.select_max_subscriptions(Quota::at_most(1)));
    let router = Router::start(CatchAll::None);
    let engine = open_under(&router, limits);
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
}

/// A matching listener's sink is let go of on its undeclaration, at the close, and with a
/// refusal, whether its table is full or its session closed: none of them outlives its end.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_matching_listeners_sink_is_let_go_of_on_each_end() {
    let limits = lowered(|l| l.select_max_matching_listeners(Quota::at_most(1)));
    let router = Router::start(CatchAll::None);
    let engine = open_under(&router, limits);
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
}

/// A liveliness subscriber's callback is let go of once on its undeclaration and once at the
/// close, and a refused one with the refusal.
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscribers_callback_is_dropped_once_on_each_end() {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    let limits = lowered(|l| l.select_max_liveliness_subscriptions(Quota::at_most(1)));
    let router = Router::start(CatchAll::None);
    let engine = open_under(&router, limits);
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
                wz_capi_port::EntityOrder::LivelinessSubscriber {
                    history: false,
                    sink: sink(counts),
                },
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
}

/// A queryable's callback is let go of once on its undeclaration, once at the close, and a
/// refused one's at once.
#[cfg(feature = "queryable")]
#[test]
fn a_queryables_callback_is_dropped_once_on_each_end() {
    use wz_capi_port::{QueryRow, QueryableSink};
    use wz_session_core::query_sink::QueryRef;

    let limits = lowered(|l| l.select_max_queryables(Quota::at_most(1)));
    let router = Router::start(CatchAll::None);
    let engine = open_under(&router, limits);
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
                wz_capi_port::EntityOrder::Queryable {
                    history: false,
                    complete: false,
                    allowed_origin: Locality::Remote,
                    sink: sink(counts),
                },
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
}

/// A queryable undeclared while a query owes it a call is handed nothing more, and its callback is
/// let go of once, after that call ended: two queryables on one key are reached by one query, and
/// whichever's callback runs first undeclares the other, whose call the query still owes. The
/// query's Final follows once both were done with it. The CONTROL is the first callback's reply,
/// which reaches the router before the Final.
#[cfg(feature = "queryable")]
#[test]
fn a_queryable_undeclared_while_a_query_owes_it_a_call_is_let_go_of_after_it() {
    use std::sync::Mutex;
    use wz_capi_port::SessionApi;
    use wz_capi_port::{EntityRow, QueryRow, QueryableSink};
    use wz_session_core::query_sink::{AnswerParts, QueryRef};

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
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
                    .reply_query(row, key, &AnswerParts::keyed(key, b"one").into())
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
                wz_capi_port::EntityOrder::Queryable {
                    history: false,
                    complete: false,
                    allowed_origin: Locality::Remote,
                    sink: sink(me),
                },
            )
            .expect("a row is free")
            .id
    };
    let both = [declare(0), declare(1)];
    *ids.lock().unwrap() = Some(both);
    super::until(&engine, "the router to see both queryables", || {
        router.seen(|s| s.declares) >= 2
    });

    router.send(super::Command::Query(5, "demo/drop/owed"));
    super::until(&engine, "the reply and the final", || {
        router.seen(|s| s.answers.len()) >= 2
    });
    assert_eq!(
        router.seen(|s| s.answers.clone()),
        vec!["reply", "final"],
        "CONTROL: the first callback's reply, then the Final"
    );
    super::until(&engine, "the undeclared queryable's callback to go", || {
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
}

/// A liveliness subscriber undeclared while a token's delivery owes it a call is handed nothing
/// more, and its callback is let go of once, after that call ended: two subscribers on one key are
/// owed one token's appearance, and whichever's callback runs first undeclares the other. The
/// CONTROL is the first callback, which is handed the token.
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscriber_undeclared_while_a_token_owes_it_a_call_is_let_go_of_after_it() {
    use std::sync::Mutex;
    use wz_capi_port::{EntityRow, LivelinessSink};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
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
                wz_capi_port::EntityOrder::LivelinessSubscriber {
                    history: false,
                    sink: sink(me),
                },
            )
            .expect("a row is free")
            .id
    };
    let both = [declare(0), declare(1)];
    *ids.lock().unwrap() = Some(both);
    super::until(&engine, "the router to see both Interests", || {
        router.seen(|s| s.interests) >= 2
    });

    router.send(super::Command::DeclareToken(1, "demo/drop/t"));
    super::until(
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
}

/// A matching listener undeclared from inside its own callback is called that once and let go of
/// as the call returns, by the thread that made it: the row it was taken out of for the call is
/// gone, so it is not put back.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listener_undeclared_from_its_own_callback_is_let_go_of_after_the_call() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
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
    super::until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(super::Command::DeclareSubscriber(1, "demo/**"));
    super::until(&engine, "the listener to be told and let go of", || {
        alive.upgrade().is_none()
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1, "told once, then gone");
}

/// A matching listener undeclared on another thread while its callback runs: the undeclaration
/// returns only once the call has returned and the callback is let go of, as an entity's does,
/// while the thread that called it goes on. The undeclaration from inside a callback, which
/// returns at once, is the test above. Turned red by an undeclaration that returns with the call
/// still running or the callback still held.
#[cfg(all(feature = "key-matching-listener", feature = "threads"))]
#[test]
fn a_listeners_undeclaration_on_another_thread_waits_for_its_running_call() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::time::Duration;

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let token = Arc::new(());
    let alive = Arc::downgrade(&token);
    let called = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (release, release_rx) = mpsc::channel::<()>();
    let sink = {
        let called = Arc::clone(&called);
        let entered_tx = Mutex::new(entered_tx);
        let release_rx = Mutex::new(release_rx);
        MatchingSink::shared(move |_matching: bool| {
            let _ = &token;
            let _ = entered_tx.lock().unwrap().send(());
            let _ = release_rx.lock().unwrap().recv();
            called.store(true, Ordering::SeqCst);
        })
    };
    let id = engine
        .declare_matching_listener(FilterPlane::Subscribers, "demo/wait/m", sink, false)
        .expect("a row is free");
    super::until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(super::Command::DeclareSubscriber(1, "demo/**"));
    let reader = {
        let engine = engine.clone();
        let called = Arc::clone(&called);
        std::thread::spawn(move || {
            while !called.load(Ordering::SeqCst) {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("the callback is called");
    let returned = Arc::new(AtomicBool::new(false));
    let undeclarer = {
        let engine = engine.clone();
        let returned = Arc::clone(&returned);
        std::thread::spawn(move || {
            engine.undeclare_matching_listener(id);
            returned.store(true, Ordering::SeqCst);
        })
    };
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        !returned.load(Ordering::SeqCst),
        "the undeclaration waits while the call runs"
    );
    assert!(alive.upgrade().is_some(), "CONTROL: the callback is held");
    release.send(()).expect("the callback waits");
    undeclarer.join().expect("the undeclaration returns");
    assert!(
        alive.upgrade().is_none(),
        "it returned with the callback let go of"
    );
    reader.join().expect("the reader returns");
}

/// An undeclaration waits for its own listener's running call alone: while one listener's callback
/// runs on another thread, a second listener, in no call, is undeclared at once and its callback
/// let go of. Turned red by a wait on any listener's call rather than the undeclared one's.
#[cfg(all(feature = "key-matching-listener", feature = "threads"))]
#[test]
fn a_listeners_undeclaration_waits_for_no_other_listeners_call() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let called = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (release, release_rx) = mpsc::channel::<()>();
    let running = {
        let called = Arc::clone(&called);
        let entered_tx = Mutex::new(entered_tx);
        let release_rx = Mutex::new(release_rx);
        MatchingSink::shared(move |_matching: bool| {
            let _ = entered_tx.lock().unwrap().send(());
            let _ = release_rx.lock().unwrap().recv();
            called.store(true, Ordering::SeqCst);
        })
    };
    let running_id = engine
        .declare_matching_listener(FilterPlane::Subscribers, "demo/own/m", running, false)
        .expect("a row is free");
    let idle_token = Arc::new(());
    let idle_alive = Arc::downgrade(&idle_token);
    let idle = engine
        .declare_matching_listener(
            FilterPlane::Subscribers,
            "demo/other/m",
            MatchingSink::shared(move |_matching: bool| {
                let _ = &idle_token;
            }),
            false,
        )
        .expect("a row is free");
    super::until(&engine, "the router to see the Interests", || {
        router.seen(|s| s.interests) >= 2
    });
    router.send(super::Command::DeclareSubscriber(1, "demo/own/**"));
    let reader = {
        let engine = engine.clone();
        let called = Arc::clone(&called);
        std::thread::spawn(move || {
            while !called.load(Ordering::SeqCst) {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("the first listener is called");
    let returned = Arc::new(AtomicBool::new(false));
    let undeclarer = {
        let engine = engine.clone();
        let returned = Arc::clone(&returned);
        std::thread::spawn(move || {
            engine.undeclare_matching_listener(idle);
            returned.store(true, Ordering::SeqCst);
        })
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while !returned.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        returned.load(Ordering::SeqCst),
        "the idle listener's undeclaration waits for no other call"
    );
    assert!(idle_alive.upgrade().is_none(), "its callback was let go of");
    release.send(()).expect("the first listener's call waits");
    undeclarer.join().expect("the undeclaration returns");
    reader.join().expect("the reader returns");
    engine.undeclare_matching_listener(running_id);
}

/// A write filter undeclared on another thread while one of its two listeners' callbacks runs:
/// the undeclaration returns only once that call has returned, with both listeners' callbacks
/// let go of and the filter gone. Turned red by an undeclaration that returns with the call still
/// running, or that stops after the first listener it takes and leaves the other one or the
/// filter standing.
#[cfg(feature = "threads")]
#[test]
fn a_filters_undeclaration_waits_for_its_listeners_running_call_and_takes_both() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::time::Duration;
    use wz_session_core::declare_form::InterestAsk;

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let key = "demo/filter/wait";
    let filter = engine
        .declare_write_filter(
            wz_capi_port::FilterPlane::Subscribers,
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
    let (running_token, idle_token) = (Arc::new(()), Arc::new(()));
    let running_alive = Arc::downgrade(&running_token);
    let idle_alive = Arc::downgrade(&idle_token);
    let called = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (release, release_rx) = mpsc::channel::<()>();
    let running = {
        let called = Arc::clone(&called);
        let entered_tx = Mutex::new(entered_tx);
        let release_rx = Mutex::new(release_rx);
        wz_capi_port::MatchingSink::shared(move |_matching: bool| {
            let _ = &running_token;
            if called.swap(true, Ordering::SeqCst) {
                return;
            }
            let _ = entered_tx.lock().unwrap().send(());
            let _ = release_rx.lock().unwrap().recv();
        })
    };
    engine
        .declare_filter_matching_listener(filter, running)
        .expect("a row is free");
    engine
        .declare_filter_matching_listener(
            filter,
            wz_capi_port::MatchingSink::shared(move |_matching: bool| {
                let _ = &idle_token;
            }),
        )
        .expect("a row is free");
    super::until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(super::Command::DeclareSubscriber(1, "demo/**"));
    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let engine = engine.clone();
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("the first listener is called");
    let returned = Arc::new(AtomicBool::new(false));
    let undeclarer = {
        let engine = engine.clone();
        let returned = Arc::clone(&returned);
        std::thread::spawn(move || {
            engine.undeclare_write_filter(filter);
            returned.store(true, Ordering::SeqCst);
        })
    };
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        !returned.load(Ordering::SeqCst),
        "the undeclaration waits while the listener's call runs"
    );
    assert!(
        running_alive.upgrade().is_some(),
        "CONTROL: the running callback is held"
    );
    release.send(()).expect("the callback waits");
    undeclarer.join().expect("the undeclaration returns");
    stop.store(true, Ordering::SeqCst);
    reader.join().expect("the reader returns");
    assert!(
        running_alive.upgrade().is_none(),
        "the listener whose call ran was let go of"
    );
    assert!(
        idle_alive.upgrade().is_none(),
        "the filter's other listener went with it"
    );
    assert!(
        engine.filter_facts(filter).is_none(),
        "the filter itself went"
    );
}

/// Two listeners owed their verdict in one delivery, the first undeclaring itself from inside its
/// call: the hand-out that finds the first's row gone lets its callback go and goes on to the
/// second, which is told once. Turned red by a hand-out that stops at a listener whose row went
/// during its call, or that tells a listener a verdict twice.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listener_gone_during_its_call_leaves_the_next_one_told_once() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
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
    super::until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(super::Command::DeclareSubscriber(1, "demo/**"));
    super::until(&engine, "the second listener to be told", || {
        !told.lock().unwrap().is_empty()
    });
    assert_eq!(first_calls.load(Ordering::SeqCst), 1, "the first told once");
    assert_eq!(*told.lock().unwrap(), [true], "the second told once");
}

/// A declaration made once the close has begun is refused as on a closed session, its callback let
/// go of with the refusal, though the close still waits for the read task to stop: a subscriber's
/// callback on the read task waits until the close has begun on another thread, then declares. The
/// CONTROL is the declaration made before the close, which stands. Turned red by a close that
/// takes declarations until it marks the session closed.
#[cfg(feature = "threads")]
#[test]
fn a_declaration_made_once_the_close_has_begun_is_refused_closed() {
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let late = Counts::default();
    let late_answer: Arc<Mutex<Option<Result<(), Refusal>>>> = Arc::new(Mutex::new(None));
    let (entered_tx, entered) = mpsc::channel::<()>();
    let sink = {
        // Taken by the one call that declares, and let go of as that call returns.
        let held = Mutex::new(Some(engine.clone()));
        let late_sink = Mutex::new(Some(late.subscriber_sink()));
        let late_answer = Arc::clone(&late_answer);
        let entered_tx = Mutex::new(entered_tx);
        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
            let Some(engine) = held.lock().unwrap().take() else {
                return;
            };
            let _ = entered_tx.lock().unwrap().send(());
            let deadline = Instant::now() + Duration::from_secs(5);
            while !engine.is_closing() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            let sink = late_sink.lock().unwrap().take().expect("one late sink");
            let answer = declare(&engine, "demo/closing/late", sink).map(|_| ());
            *late_answer.lock().unwrap() = Some(answer);
        })
    };
    declare(&engine, "demo/closing/**", sink).expect("CONTROL: declared before the close");
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    router.send(super::Command::Push("demo/closing/a", b"p"));
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("the callback is called on the read task");
    SessionDrive::close(&*engine);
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
}

/// An undeclaration of a row the close took while a call of it still runs waits, as one before the
/// close does, until that call has returned and its callback was let go of, and answers that a
/// close ended it: the subscriber's callback closes the session from the read task, which returns
/// with the call still running, and another thread then undeclares the subscriber. CONTROL: the
/// callback is held while its call runs. Turned red by an undeclaration after the close that
/// returns at once, or that answers the row as one it ended.
#[cfg(feature = "threads")]
#[test]
fn an_undeclaration_after_the_close_waits_for_the_rows_call_and_answers_closed() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::time::Duration;

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let counts = Counts::default();
    let (closed_tx, closed) = mpsc::channel::<()>();
    let (release, release_rx) = mpsc::channel::<()>();
    let sink = {
        // Taken by the one call that closes, and let go of as that call returns.
        let held = Mutex::new(Some(engine.clone()));
        let guard = Dropped(counts.callbacks_dropped.clone());
        let closed_tx = Mutex::new(closed_tx);
        let release_rx = Mutex::new(release_rx);
        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
            let _held = &guard;
            let Some(engine) = held.lock().unwrap().take() else {
                return;
            };
            SessionDrive::close(&*engine);
            let _ = closed_tx.lock().unwrap().send(());
            let _ = release_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5));
        })
    };
    let id = declare(&engine, "demo/closed/**", sink).expect("declared");
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    router.send(super::Command::Push("demo/closed/a", b"p"));
    closed
        .recv_timeout(Duration::from_secs(5))
        .expect("the callback closed the session");
    let returned = Arc::new(AtomicBool::new(false));
    let undeclarer = {
        let engine = engine.clone();
        let returned = Arc::clone(&returned);
        std::thread::spawn(move || {
            let answer = engine.undeclare_entity(id);
            returned.store(true, Ordering::SeqCst);
            answer
        })
    };
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        !returned.load(Ordering::SeqCst),
        "the undeclaration waits while the row's call runs"
    );
    assert_eq!(
        counts.callbacks_dropped(),
        0,
        "CONTROL: the callback is held"
    );
    release.send(()).expect("the call waits");
    let answer = undeclarer.join().expect("the undeclaration returns");
    assert_eq!(answer, wz_capi_port::Retraction::Closed, "a close ended it");
    assert_eq!(
        counts.callbacks_dropped(),
        1,
        "it returned with the callback let go of, once"
    );
}

/// An undeclaration that does not wait returns while a call of its row runs on another thread,
/// the callback still held, and that call lets the callback go as it returns, once: a subscriber's
/// callback holds the read task until it is released, and this thread undeclares the subscriber
/// meanwhile. CONTROL: the callback is held while its call runs. Turned red by a detached
/// undeclaration that joins the row's calls (`undeclare_entity_as` not `DETACHED`),
/// which returns only once the call timed out of its wait, or by a callback never let go of.
#[cfg(feature = "threads")]
#[test]
fn a_detached_undeclaration_returns_while_the_rows_call_runs_and_the_call_lets_go() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let counts = Counts::default();
    let returned = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (release, release_rx) = mpsc::channel::<()>();
    let sink = {
        let guard = Dropped(counts.callbacks_dropped.clone());
        let returned = Arc::clone(&returned);
        let entered_tx = Mutex::new(entered_tx);
        let release_rx = Mutex::new(release_rx);
        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
            let _held = &guard;
            let _ = entered_tx.lock().unwrap().send(());
            let _ = release_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5));
            returned.store(true, Ordering::SeqCst);
        })
    };
    let id = declare(&engine, "demo/detached/**", sink).expect("declared");
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    router.send(super::Command::Push("demo/detached/a", b"p"));
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("the callback is called on the read task");
    engine.undeclare_entity_detached(id);
    assert!(
        !returned.load(Ordering::SeqCst),
        "the undeclaration returned while the row's call still runs"
    );
    assert_eq!(
        counts.callbacks_dropped(),
        0,
        "CONTROL: the callback is held while its call runs"
    );
    release.send(()).expect("the call waits");
    let deadline = Instant::now() + Duration::from_secs(5);
    while counts.callbacks_dropped() == 0 {
        assert!(
            Instant::now() < deadline,
            "the call that ended last let the callback go"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    engine.undeclare_entity_detached(id);
    assert_eq!(
        counts.callbacks_dropped(),
        1,
        "let go of once, and a second undeclaration lets go of nothing"
    );
}

/// From inside a callback an end does not wait, whichever row it ends: a subscriber's callback
/// running on this thread undeclares another subscriber whose callback runs on another thread, and
/// the undeclaration returns at once, the other's callback still held; that callback is let go of
/// only after its running call has returned, by that call's own release. A wait there would hold
/// two such callbacks on two threads, each ending the other's row, on each other. Turned red by an
/// undeclaration from inside a callback that waits for another row's call
/// (`if self.deliveries.delivers_here()` in `wait_for_let_go`), or by a callback let go of while
/// its call still runs.
#[cfg(all(feature = "threads", feature = "local-subscriber"))]
#[test]
fn an_undeclaration_inside_a_callback_returns_at_once_and_the_running_call_lets_go() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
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

    let router = Router::start(CatchAll::None);
    let engine = super::open_delivering(&router);
    let returned = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(Mutex::new(None));
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (release, release_rx) = mpsc::channel::<()>();
    let running = {
        let probe = Probe {
            returned: Arc::clone(&returned),
            seen: Arc::clone(&seen),
        };
        let returned = Arc::clone(&returned);
        let entered_tx = Mutex::new(entered_tx);
        let release_rx = Mutex::new(release_rx);
        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
            let _held = &probe;
            let _ = entered_tx.lock().unwrap().send(());
            let _ = release_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5));
            returned.store(true, Ordering::SeqCst);
        })
    };
    let running_id = declare(&engine, "demo/inner/b", running).expect("declared");
    // What the undeclaration inside the session's own delivery answered, and whether the running
    // call had returned by then.
    let inner: Arc<Mutex<Option<(wz_capi_port::Retraction, bool)>>> = Arc::default();
    let inner_sink = {
        // Taken by the one call, and let go of as it returns.
        let held = Mutex::new(Some(engine.clone()));
        let inner = Arc::clone(&inner);
        let returned = Arc::clone(&returned);
        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
            let Some(engine) = held.lock().unwrap().take() else {
                return;
            };
            let answer = engine.undeclare_entity(running_id);
            *inner.lock().unwrap() = Some((answer, returned.load(Ordering::SeqCst)));
        })
    };
    let inner_id = engine
        .declare_entity_on_wire(
            "demo/inner/a",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::SessionLocal,
                sink: inner_sink,
            },
        )
        .expect("declared")
        .id;
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    router.send(super::Command::Push("demo/inner/b", b"p"));
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("the running callback is called");
    engine
        .publish_on_wire_all(
            "demo/inner/a",
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(Locality::SessionLocal),
        )
        .expect("the publish is accepted");
    let (answer, had_returned) = inner
        .lock()
        .unwrap()
        .take()
        .expect("the session's own subscriber was called inside the put");
    assert_eq!(
        answer,
        wz_capi_port::Retraction::Retracted,
        "the undeclaration ended the row"
    );
    assert!(
        !had_returned,
        "the undeclaration returned while the other row's call still ran"
    );
    assert_eq!(
        *seen.lock().unwrap(),
        None,
        "CONTROL: the running call's callback is held"
    );
    release.send(()).expect("the running call waits");
    let deadline = Instant::now() + Duration::from_secs(5);
    while seen.lock().unwrap().is_none() {
        assert!(
            Instant::now() < deadline,
            "the callback is let go of once its call returned"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        *seen.lock().unwrap(),
        Some(true),
        "let go of only after its running call returned"
    );
    let _ = engine.undeclare_entity(inner_id);
    SessionDrive::close(&*engine);
}
