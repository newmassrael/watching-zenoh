// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a callback of a received sample may count on, whichever way the read reaches it: it runs
//! with the session free, it sees the session as the records before it left it, a put it makes
//! leaves while the rest of the frame waits, a read it makes reads nothing, and a close it makes
//! ends the read and lets the link go once. And what the read owes the session's peer while it
//! reads: a stream of input holds off neither the keep-alive nor the records that are not samples.
//! Every test runs in a build of one thread as in one of threads.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the router is
//! the world's stand-in, a lease and a deadline are the session's clock, which the test moves, and
//! what a test finds absent or counts it finds once the session rests (`Sim::rest`).

#[cfg(any(
    feature = "push",
    all(feature = "query", feature = "queryable", feature = "liveliness")
))]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
#[cfg(any(feature = "push", feature = "query", feature = "queryable"))]
use std::sync::{Arc, Mutex};

use wz_capi_port::SessionDrive;
#[cfg(feature = "push")]
use wz_capi_port::SubscriberSink;
#[cfg(any(feature = "push", feature = "query", feature = "queryable"))]
use wz_capi_port::WireKey;
#[cfg(any(feature = "push", feature = "queryable"))]
use wz_session_core::locality::Locality;
#[cfg(feature = "push")]
use wz_session_core::publish_options::PublishOptions;
#[cfg(feature = "push")]
use wz_session_core::sink::SampleRef;

#[cfg(all(feature = "queryable", any(feature = "push", feature = "query")))]
use super::sim::link_lends;
#[cfg(all(feature = "push", feature = "queryable"))]
use super::sim::links_lent;
use super::sim::{each_seed, Sim, STAND_IN_AT};
use super::{CatchAll, Command};
use crate::CoopConfig;
#[cfg(any(feature = "push", feature = "query", feature = "queryable"))]
use crate::EngineHold;
#[cfg(feature = "push")]
use crate::LeaseBesideRead;

/// The samples of a batch of `COUNT` the router sends on `demo/in`.
#[cfg(feature = "push")]
const COUNT: u8 = 3;

/// A peer's reply is handed to the get it answers by the read itself, with the session free. The
/// get consolidates nothing, so the reply is handed as it comes and not with what its leg held to
/// its end. Turned red by a reply the read does not hand itself (it counts none) or one handed out
/// while the read holds the session.
#[cfg(feature = "query")]
#[test]
fn a_reply_is_handed_to_its_get_by_the_read_with_the_session_free() {
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::ReplyRef;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        super::get::settle(&sim, &router, &engine, Command::Answer("demo/g/**", b"r"));
        // Whether each reply's callback found the session free, and the reply's payload.
        type Seen = Arc<Mutex<Vec<(bool, Vec<u8>)>>>;
        let seen: Seen = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let into = seen.clone();
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/g/a",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(
                    super::get::remote_get()
                        .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None)
                        .ask(),
                ),
            ),
            None,
            ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                let free = session
                    .upgrade()
                    .is_some_and(|engine| engine.session_is_free());
                into.lock().unwrap().push((free, view.payload.to_vec()));
            }),
        );
        assert!(matches!(issued, Ok(1)), "one leg: the link's peer");
        assert_eq!(
            engine.replies_handed_by_the_read(),
            0,
            "CONTROL: nothing is handed before a step"
        );
        sim.reads_until(&engine, "the reply", || !seen.lock().unwrap().is_empty());
        assert_eq!(
            *seen.lock().unwrap(),
            [(true, b"r".to_vec())],
            "the reply's callback found the session held"
        );
        assert_eq!(
            engine.replies_handed_by_the_read(),
            1,
            "the read handed the reply itself"
        );
    });
}

/// A get its Final ends is handed out by the read that read the Final: what it held back, then its
/// end, with no read after it. The get keeps the latest reply of each key, so its reply is held to
/// its end and reaches the callback only as the end is handed out. The CONTROL is each read before
/// the Final: the leg is open and handed nothing. Turned red by a Final whose arm does not hand out
/// the get its hold ended (`end_held` after `dispatch_reply` in `direct`'s `on_record`), which
/// leaves the end to a later read's sweep.
#[cfg(feature = "query")]
#[test]
fn a_get_its_final_ends_is_handed_out_by_the_read_that_read_the_final() {
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::reply_sink::ReplyKind;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        super::get::settle(&sim, &router, &engine, Command::Answer("demo/g/**", b"r"));
        let opts = super::get::remote_get().with_consolidation(ConsolidationMode::Latest);
        let (issued, leg) = super::get::ask(&engine, "demo/g/a", &opts, None);
        assert!(matches!(issued, Ok(1)), "one leg: the link's peer");
        let before = engine.reply_dispatches();
        // The Response and its Final, each counted as the read hands it to the gets.
        sim.reads_until(&engine, "the Final", || {
            let read = engine.reply_dispatches() - before >= 2;
            if !read {
                let leg = leg.lock().unwrap();
                assert!(
                    leg.replies.is_empty() && !leg.ended,
                    "CONTROL: nothing is handed before the Final"
                );
            }
            read
        });
        let leg = leg.lock().unwrap();
        assert_eq!(
            leg.replies,
            vec![(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())],
            "what the get held, handed out by the read that read its Final"
        );
        assert!(leg.ended, "the get's end, handed out by the same read");
    });
}

/// A get's callback runs while its session holds the datagram the reply came in, for a reply and for
/// the get's end alike, and a read it makes reads nothing: each reply is handed once, in order, and
/// each end after its reply. Turned red by a take that gives a unit back that left a record
/// (`LinkSession::take_input_now`), and by a read of a callback that takes input.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_get_is_called_for_while_its_datagram_is_held() {
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::ReplyRef;

    type Told = Arc<Mutex<Vec<(&'static str, bool)>>>;
    /// Told as the get lets its callback go: its end.
    struct End(Told);
    impl Drop for End {
        fn drop(&mut self) {
            self.0.lock().unwrap().push(("end", link_lends()));
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        super::get::settle(&sim, &router, &engine, Command::Answer("demo/g/**", b"r"));
        let told = Told::default();
        for _ in 0..2 {
            let session = EngineHold::downgrade(&engine);
            let end = End(told.clone());
            let issued = engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/g/a",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(
                        super::get::remote_get()
                            .with_consolidation(
                                wz_session_core::query_mode::ConsolidationMode::None,
                            )
                            .ask(),
                    ),
                ),
                None,
                ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                    end.0.lock().unwrap().push(("reply", link_lends()));
                    if let Some(engine) = session.upgrade() {
                        assert!(SessionDrive::read(&*engine, false).is_ok());
                    }
                }),
            );
            assert!(matches!(issued, Ok(1)), "one leg: the link's peer");
        }
        sim.reads_until(&engine, "both gets' ends", || {
            told.lock().unwrap().len() >= 4
        });
        assert_eq!(
            *told.lock().unwrap(),
            [
                ("reply", true),
                ("end", true),
                ("reply", true),
                ("end", true)
            ],
            "each once, its datagram held, a get's end after its reply"
        );
    });
}

/// A peer's query is handed to each queryable it reaches by the read itself, one call at a time in
/// the table's order with the session free, and its Final follows the replies. Turned red by a
/// query the read does not hand itself (it counts none), one handed while the read holds the
/// session, or a Final sent before a reply.
#[cfg(feature = "queryable")]
#[test]
fn a_query_is_handed_to_its_queryables_by_the_read_with_the_session_free() {
    use wz_capi_port::QueryableSink;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let seen: Arc<Mutex<Vec<(u8, bool)>>> = Arc::default();
        // Two keys, so neither declaration stands for the other.
        for (which, key) in [(1u8, "demo/h/**"), (2, "demo/h/a")] {
            let seen = seen.clone();
            let session = EngineHold::downgrade(&engine);
            engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        QueryableSink::shared(move |query, row, _queryable| {
                            let engine = session.upgrade();
                            let free = engine
                                .as_ref()
                                .is_some_and(|engine| engine.session_is_free());
                            seen.lock().unwrap().push((which, free));
                            if let Some(engine) = engine {
                                engine
                                    .reply_query(
                                        row,
                                        query.keyexpr,
                                        &(&wz_session_core::query_sink::AnswerParts::keyed(
                                            query.keyexpr,
                                            b"r",
                                        ))
                                            .into(),
                                        wz_session_core::query_sink::ReplyFrom::default(),
                                    )
                                    .expect("the query has a route and its own key");
                            }
                        }),
                    ),
                )
                .expect("the engine has queryables in this build");
        }
        sim.reads_until(&engine, "the router to see the queryables", || {
            router.seen(|s| s.declares) >= 2
        });
        assert_eq!(
            engine.queries_handed_by_the_read(),
            0,
            "CONTROL: nothing is handed before the query"
        );
        router.send(Command::Query(3, "demo/h/a"));
        sim.reads_until(&engine, "the replies and the final", || {
            router.seen(|s| s.answers.len()) >= 3
        });
        assert_eq!(
            *seen.lock().unwrap(),
            [(1, true), (2, true)],
            "each queryable in its order, the session free"
        );
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply", "final"]
        );
        assert_eq!(
            engine.queries_handed_by_the_read(),
            2,
            "the read handed the query itself"
        );
    });
}

/// A peer's query reaches its queryable under its whole key whether the key came as a literal, as
/// an id the peer declared, or as such an id with a suffix, the one form composed in a buffer of
/// this engine's, and each is answered and ended, none of them by an owned projection. Turned red by
/// a key composed for the callback in a room let go of before it runs, or by a composed form taken
/// for a whole one, which is projected or handed to no queryable (`DirectSink::request`).
#[cfg(all(feature = "push", feature = "queryable"))]
#[test]
fn a_query_shows_its_whole_key_however_the_peer_named_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = seen.clone();
        engine
            .declare_entity_on_wire(
                "demo/h/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&engine, move |query, out| {
                        into.lock().unwrap().push(query.keyexpr.to_owned());
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            query.keyexpr,
                            b"r",
                        ))
                        .expect("a reply on the query's own key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.reads_until(&engine, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::DeclareKeyexpr(7, "demo/h/base"));
        router.send(Command::Query(3, "demo/h/literal"));
        router.send(Command::QueryById(4, 7, None));
        router.send(Command::QueryById(5, 7, Some("/more")));
        sim.reads_until(&engine, "each query's reply and Final", || {
            router.seen(|s| s.answers.len()) >= 6
        });
        assert_eq!(
            *seen.lock().unwrap(),
            ["demo/h/literal", "demo/h/base", "demo/h/base/more"]
        );
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["reply", "final", "reply", "final", "reply", "final"]
        );
        assert_eq!(
            engine.takes.projected_queries.load(Ordering::SeqCst),
            0,
            "each was handed where its frame lies"
        );
    });
}

/// A query whose composed key is past the buffer a build of a fixed one composes keys in is handed
/// by its owned projection, once, under its whole key, and ended; composed and handed as any other
/// where the buffer grows, and by its key held in the arena in a build that keeps no projection; and ended with
/// no queryable asked in a build that has neither.
/// Turned red by `DirectSink::request` leaving a Request `request_in` owes to its projection, by
/// `request_projected` handing it with no hold of the session, or by a projection made of a Request
/// the lent form represents.
#[cfg(all(feature = "push", feature = "queryable"))]
#[test]
fn a_query_past_the_key_buffer_is_handed_by_its_projection() {
    use wz_session_core::driver_loop::OwedToProjection;
    use wz_session_core::wireexpr_resolve::{COMPOSES_LONG_KEYS, KEYEXPR_BUF_IS_FIXED};

    const PREFIX: &str = "demo/h/";
    const SUFFIX: &str = "/past/the/buffer";
    let filled = wz_session_core::caps::MAX_KEYEXPR_BYTES - PREFIX.len() - SUFFIX.len() / 2;
    let base: &'static str = Box::leak(format!("{PREFIX}{}", "b".repeat(filled)).into_boxed_str());
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = seen.clone();
        engine
            .declare_entity_on_wire(
                "demo/h/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&engine, move |query, _out| {
                        into.lock().unwrap().push(query.keyexpr.to_owned());
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.reads_until(&engine, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::DeclareKeyexpr(7, base));
        router.send(Command::QueryById(4, 7, Some(SUFFIX)));
        sim.reads_until(&engine, "the query's Final", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        let asked = !KEYEXPR_BUF_IS_FIXED || OwedToProjection::BUILT || COMPOSES_LONG_KEYS;
        let whole = format!("{base}{SUFFIX}");
        assert_eq!(
            *seen.lock().unwrap(),
            if asked { vec![whole] } else { vec![] },
            "the queryable is shown the whole key"
        );
        assert_eq!(router.seen(|s| s.answers.clone()), ["final"]);
        assert_eq!(
            engine.takes.projected_queries.load(Ordering::SeqCst),
            usize::from(KEYEXPR_BUF_IS_FIXED && OwedToProjection::BUILT),
            "the projection is made for a key past the buffer alone"
        );
    });
}

/// A query's callback runs while its session holds the datagram the query came in, as a sample's
/// does, and a read it makes reads nothing: every query of the peer is handed once, in order, by
/// the read that was under way, and answered. Turned red by a take that gives a unit back that left
/// a query (`LinkSession::take_input_now`), by a walk that goes on past a
/// query it left (what the walk of its frame answers), and by a read of a callback that takes
/// input.
#[cfg(all(feature = "push", feature = "queryable"))]
#[test]
fn a_query_is_called_for_while_its_datagram_is_held() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let lent: Arc<Mutex<Vec<(&'static str, bool)>>> = Arc::default();
        let inside = Arc::new(AtomicUsize::new(0));
        let deepest = Arc::new(AtomicUsize::new(0));
        let declares_before = router.seen(|s| s.declares);
        let sampled = lent.clone();
        engine
            .declare_entity_on_wire(
                "demo/s",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        sampled.lock().unwrap().push(("sample", link_lends()));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let session = EngineHold::downgrade(&engine);
        let asked = lent.clone();
        let (now, most) = (inside.clone(), deepest.clone());
        engine
            .declare_entity_on_wire(
                "demo/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&engine, move |query, out| {
                        most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        asked.lock().unwrap().push(("query", link_lends()));
                        if let Some(engine) = session.upgrade() {
                            assert!(SessionDrive::read(&*engine, false).is_ok());
                        }
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            query.keyexpr,
                            b"q",
                        ))
                        .expect("a reply on the query's own key");
                        now.fetch_sub(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.reads_until(&engine, "the router to see the declarations", || {
            router.seen(|s| s.declares) >= declares_before + 2
        });
        for id in 0..3 {
            router.send(Command::Query(id, "demo/a"));
        }
        router.send(Command::Push("demo/s", b"p"));
        sim.reads_until(&engine, "the answers and the sample", || {
            router.seen(|s| s.answers.len()) >= 6
                && lent.lock().unwrap().contains(&("sample", true))
        });
        assert_eq!(
            *lent.lock().unwrap(),
            [
                ("query", true),
                ("query", true),
                ("query", true),
                ("sample", true)
            ],
            "each query once, its datagram held, before the sample behind it"
        );
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["reply", "final", "reply", "final", "reply", "final"]
        );
        assert_eq!(
            deepest.load(Ordering::SeqCst),
            1,
            "a callback ran inside another"
        );
    });
}

/// A frame of many queries is one unit of the read's run, as a frame of one is, however often its walk
/// stops to have a query's callback called: a run ends at a count of units, so a frame counted once a
/// query would leave what its link holds behind it to a later step. CONTROL: a frame of one query.
/// Turned red by a walk that counts the unit it reads on in again (`StoppedAt::within_its_unit`).
#[cfg(all(feature = "push", feature = "queryable"))]
#[test]
fn a_frame_of_many_queries_is_one_unit_of_its_run() {
    const QUERIES: u8 = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&engine, |query, out| {
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            query.keyexpr,
                            b"q",
                        ))
                        .expect("a reply on the query's own key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.reads_until(&engine, "the router to see the queryable", || {
            router.seen(|s| s.declares) > declares_before
        });
        sim.rest(&engine);
        let units = |asked: Command, queries: usize| {
            let answers = router.seen(|s| s.answers.len()) + 2 * queries;
            let before = engine.takes.pump_reads.load(Ordering::SeqCst);
            router.send(asked);
            sim.reads_until(&engine, "the answers", || {
                router.seen(|s| s.answers.len()) == answers
            });
            sim.rest(&engine);
            engine.takes.pump_reads.load(Ordering::SeqCst) - before
        };
        assert_eq!(units(Command::Query(1, "demo/a"), 1), 1, "CONTROL");
        let batch = Command::QueryBatch(2, QUERIES, "demo/a");
        assert_eq!(units(batch, usize::from(QUERIES)), 1, "one frame");
    });
}

/// A link whose peer asks no query writes nothing of the room its row keeps for one, through its
/// handshake, a declaration and a sample, so an open touches no memory for it; and a query after
/// them is handed out of it whole. Turned red by a room written at the open or by each walk (a
/// `AskPlace` whose state lies in it).
#[cfg(all(feature = "push", feature = "queryable"))]
#[test]
fn a_links_room_for_a_query_is_written_by_its_first_query() {
    const LEFT: u8 = 0x5a;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let bytes = core::mem::size_of::<wz_session_core::driver_loop::AskRoom>();
        assert!(bytes > 0, "CONTROL: a room has bytes");
        let rooms = engine.ask_rooms();
        for room in &rooms {
            // SAFETY: the room is the row's, whole whatever its bytes are, and nothing reads the
            // session here: the world runs on this thread alone.
            unsafe { room.as_ptr().cast::<u8>().write_bytes(LEFT, bytes) };
        }
        let sampled = Arc::new(AtomicUsize::new(0));
        let asked: Arc<Mutex<Vec<Option<Vec<u8>>>>> = Arc::default();
        let declares_before = router.seen(|s| s.declares);
        let heard = sampled.clone();
        engine
            .declare_entity_on_wire(
                "demo/s",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        heard.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let parameters = asked.clone();
        engine
            .declare_entity_on_wire(
                "demo/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&engine, move |query, _out| {
                        assert_eq!(query.keyexpr, "demo/a");
                        parameters
                            .lock()
                            .unwrap()
                            .push(query.parameters.map(<[u8]>::to_vec));
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.reads_until(&engine, "the router to see the declarations", || {
            router.seen(|s| s.declares) >= declares_before + 2
        });
        router.send(Command::Push("demo/s", b"p"));
        sim.reads_until(&engine, "the sample", || {
            sampled.load(Ordering::SeqCst) == 1
        });
        for room in &rooms {
            // SAFETY: as above, and no query was left in the room, so its bytes are those written
            // there.
            let lies = unsafe { core::slice::from_raw_parts(room.as_ptr().cast::<u8>(), bytes) };
            assert!(lies.iter().all(|byte| *byte == LEFT), "a room is written");
        }
        router.send(Command::Query(7, "demo/a"));
        sim.reads_until(&engine, "the query's final", || {
            router.seen(|s| s.answers.len()) == 1
        });
        assert_eq!(asked.lock().unwrap().len(), 1, "the query is handed once");
    });
}

/// A query that ends its datagram has it taken once: the session holds the datagram until the query
/// is handed, and its link passes over it then. Three queries, each a datagram of its own, are
/// three units of the session's end; the router's own end is handed the six of the replies and
/// their finals. A sample after them is still delivered. Turned red by a take that keeps a datagram
/// it read to its end (`InputTurn::ends_datagram`), which hands each query's twice.
#[cfg(all(feature = "push", feature = "queryable"))]
#[test]
fn a_query_that_ends_its_datagram_has_it_taken_once() {
    each_seed(|seed| assert_eq!(taken_of_three_queries(seed), 3 + 6));
}

/// How many datagrams the links of the world handed for three queries and what they answer.
#[cfg(all(feature = "push", feature = "queryable"))]
fn taken_of_three_queries(seed: u64) -> usize {
    let sim = Sim::new(seed);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let samples = Arc::new(AtomicUsize::new(0));
    let sampled = samples.clone();
    let declares_before = router.seen(|s| s.declares);
    engine
        .declare_entity_on_wire(
            "demo/s",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    sampled.fetch_add(1, Ordering::Relaxed);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    engine
        .declare_entity_on_wire(
            "demo/a",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Remote,
                false,
                false,
                crate::tests::answering(&engine, move |query, out| {
                    out.send(wz_session_core::query_sink::AnswerParts::keyed(
                        query.keyexpr,
                        b"q",
                    ))
                    .expect("a reply on the query's own key");
                }),
            ),
        )
        .expect("the engine has queryables in this build");
    sim.reads_until(&engine, "the router to see the declarations", || {
        router.seen(|s| s.declares) >= declares_before + 2
    });
    let lent = sim.lends();
    for id in 0..3 {
        router.send(Command::Query(id, "demo/a"));
    }
    sim.reads_until(&engine, "the answers", || {
        router.seen(|s| s.answers.len()) >= 6
    });
    let taken = sim.lends() - lent;
    router.send(Command::Push("demo/s", b"p"));
    sim.reads_until(&engine, "the sample", || {
        samples.load(Ordering::Relaxed) == 1
    });
    taken
}

/// The queries of one frame are each handed as the walk stops at them and read on from in the
/// datagram the session holds, so the link hands that datagram once; the CONTROL is the same
/// queries in datagrams of their own, each handed in one of its own. Turned red by a take that
/// gives its unit back to the link at a query (`LinkSession::take_input_now`), whose link hands it
/// again for each. A walk is over with the frame's last query alone, and with none before it: turned
/// red by one said to be over in a unit read short of its end (`LinkSession::ends_with`), and by one
/// made again to find its link holds nothing (`Session::hand_left`).
#[cfg(all(feature = "push", feature = "queryable"))]
#[test]
fn the_queries_of_one_frame_are_read_from_the_datagram_the_session_holds() {
    const QUERIES: u8 = 3;
    let walks_over = AtomicUsize::new(0);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        // How many datagrams the links had handed as each query was called for.
        let handed: Arc<Mutex<Vec<usize>>> = Arc::default();
        let asked = handed.clone();
        engine
            .declare_entity_on_wire(
                "demo/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&engine, move |_, _| {
                        asked.lock().unwrap().push(links_lent());
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.reads_until(&engine, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        let queries = || handed.lock().unwrap().len();
        let over = || engine.takes.walks_over.load(Ordering::SeqCst);
        let before = over();
        router.send(Command::QueryBatch(1, QUERIES, "demo/a"));
        sim.reads_until(&engine, "the queries of one frame", || {
            queries() == usize::from(QUERIES)
        });
        let frame = over() - before;
        assert!(frame <= 1, "{frame} walks over with the queries of a frame");
        walks_over.fetch_add(frame, Ordering::SeqCst);
        for id in 0..QUERIES {
            router.send(Command::Query(11 + u32::from(id), "demo/a"));
            sim.turn();
        }
        sim.reads_until(&engine, "CONTROL: the queries sent apart", || {
            queries() == 2 * usize::from(QUERIES)
        });
        let handed = handed.lock().unwrap();
        let (framed, apart) = handed.split_at(usize::from(QUERIES));
        assert!(
            framed.windows(2).all(|pair| pair[0] == pair[1]),
            "one datagram for the frame's queries: {framed:?}"
        );
        assert!(
            apart.windows(2).all(|pair| pair[0] < pair[1]),
            "CONTROL: a datagram each: {apart:?}"
        );
    });
    assert!(
        walks_over.load(Ordering::SeqCst) != 0,
        "each walk was made again past the last query of its frame"
    );
}

/// One hand-out makes the calls of every kind one pin of the one table of entities began: a
/// peer's query pinned between two subscribers on its key is handed to the queryable alone, and a
/// Push on that key to the subscribers alone, each kind's record to its own kind's callback. The
/// CONTROL is every count before the records. Turned red by a query's calls that ask no queryable
/// (`Session::call_queryables`), a query's pin that begins a call on a subscriber's row, or a
/// Push's that begins one on a queryable's.
#[cfg(all(feature = "push", feature = "queryable"))]
#[test]
fn one_hand_out_hands_a_query_and_a_sample_each_to_its_own_kind() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let samples = Arc::new(AtomicUsize::new(0));
        let queries = Arc::new(AtomicUsize::new(0));
        let subscribe = |samples: Arc<AtomicUsize>| {
            engine
                .declare_entity_on_wire(
                    "demo/m/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            samples.fetch_add(1, Ordering::Relaxed);
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
        };
        subscribe(samples.clone());
        let asked = queries.clone();
        engine
            .declare_entity_on_wire(
                "demo/m/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&engine, move |query, out| {
                        asked.fetch_add(1, Ordering::Relaxed);
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            query.keyexpr,
                            b"q",
                        ))
                        .expect("a reply on the query's own key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        subscribe(samples.clone());
        // Two subscribers on one key may be told the router as one declaration.
        sim.reads_until(&engine, "the router to see the declarations", || {
            router.seen(|s| s.declares) >= 2
        });
        assert_eq!(
            (
                samples.load(Ordering::Relaxed),
                queries.load(Ordering::Relaxed),
                engine.queries_handed_by_the_read()
            ),
            (0, 0, 0),
            "CONTROL: nothing is handed before the records"
        );
        router.send(Command::Query(3, "demo/m/a"));
        sim.reads_until(&engine, "the reply and the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "final"],
            "the one queryable answered, then the Final"
        );
        assert_eq!(
            (
                samples.load(Ordering::Relaxed),
                queries.load(Ordering::Relaxed),
                engine.queries_handed_by_the_read()
            ),
            (0, 1, 1),
            "the query reached the queryable alone"
        );
        router.send(Command::Push("demo/m/a", b"p"));
        sim.reads_until(&engine, "the sample", || {
            samples.load(Ordering::Relaxed) >= 2
        });
        assert_eq!(
            (
                samples.load(Ordering::Relaxed),
                queries.load(Ordering::Relaxed)
            ),
            (2, 1),
            "the sample reached the two subscribers alone"
        );
    });
}

/// One session's read hands a peer's reply, a peer's query and a peer's token each to what it
/// reaches through the one hand-off of a lent record, by the record's kind: the reply to its get,
/// the query to the queryable, the token to the liveliness subscriber, none to another's plane.
/// The CONTROL is each count before the records. Turned red by an arm of the one dispatch
/// (`DirectSink::on_record`) that hands a kind to another kind's plane, or reads one as nothing.
#[cfg(all(feature = "query", feature = "queryable", feature = "liveliness"))]
#[test]
fn one_hand_off_hands_each_kind_of_record_to_its_own_plane() {
    use wz_capi_port::{LivelinessSink, ReplyCallback};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    use wz_session_core::reply_sink::ReplyRef;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        super::get::settle(&sim, &router, &engine, Command::Answer("demo/k/**", b"r"));
        let replies: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let queries = Arc::new(AtomicUsize::new(0));
        let tokens: Arc<Mutex<Vec<String>>> = Arc::default();
        let asked = queries.clone();
        engine
            .declare_entity_on_wire(
                "demo/q/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&engine, move |query, out| {
                        asked.fetch_add(1, Ordering::Relaxed);
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            query.keyexpr,
                            b"q",
                        ))
                        .expect("a reply on the query's own key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        let told = tokens.clone();
        engine
            .declare_entity_on_wire(
                "demo/t/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        told.lock().unwrap().push(sample.keyexpr.to_owned());
                    }),
                ),
            )
            .expect("the engine has liveliness in this build");
        sim.reads_until(&engine, "the router to see both declarations", || {
            router.seen(|s| s.declares >= 1 && s.interests >= 1)
        });
        let into = replies.clone();
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/k/a",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(
                    super::get::remote_get()
                        .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None)
                        .ask(),
                ),
            ),
            None,
            ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                into.lock().unwrap().push(view.payload.to_vec());
            }),
        );
        assert!(matches!(issued, Ok(1)), "one leg: the link's peer");
        assert_eq!(
            (
                engine.replies_handed_by_the_read(),
                engine.queries_handed_by_the_read()
            ),
            (0, 0),
            "CONTROL: nothing is handed before the records"
        );
        router.send(Command::Query(3, "demo/q/a"));
        router.send(Command::DeclareToken(4, "demo/t/a"));
        sim.reads_until(&engine, "each record to reach its plane", || {
            !replies.lock().unwrap().is_empty()
                && queries.load(Ordering::Relaxed) == 1
                && !tokens.lock().unwrap().is_empty()
        });
        assert_eq!(
            *replies.lock().unwrap(),
            [b"r".to_vec()],
            "the reply reached its get alone"
        );
        assert_eq!(
            *tokens.lock().unwrap(),
            ["demo/t/a"],
            "the token reached the subscriber alone"
        );
        assert_eq!(
            (
                engine.replies_handed_by_the_read(),
                engine.queries_handed_by_the_read()
            ),
            (1, 1),
            "the reply and the query were each handed by the read"
        );
    });
}

/// Every kind of record lent to the rows after the lock is read under one take of the session by
/// its kind's arm of the one dispatch (`DirectSink::on_record`) and handed: a Push to its subscriber and a peer's
/// reply to its get, each taking the session once (none of its own in the one-lock form, whose
/// step hands the record the take the step is made under), a peer's query to its queryable, and a
/// peer's token to the liveliness subscriber, which is pinned under the take that bound the token
/// (`Session::hand_peer_token`). The CONTROL is the count of the records of each kind handed.
/// Turned red by an arm that takes the session again for a kind (a lookup and a read, or a token's
/// read and its subscribers' pin, each under a take of its own), or that reads a kind as nothing.
#[cfg(all(
    feature = "push",
    all(feature = "query", feature = "queryable", feature = "liveliness")
))]
#[test]
fn every_lent_kind_is_read_under_one_take_of_the_session() {
    use wz_capi_port::{LivelinessSink, QueryableSink, ReplyCallback};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    use wz_session_core::driver_loop::RecordKind;
    use wz_session_core::reply_sink::ReplyRef;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        super::get::settle(&sim, &router, &engine, Command::Answer("demo/k/**", b"r"));
        let samples = Arc::new(AtomicUsize::new(0));
        let queries = Arc::new(AtomicUsize::new(0));
        let tokens = Arc::new(AtomicUsize::new(0));
        let replies = Arc::new(AtomicUsize::new(0));
        let heard = samples.clone();
        engine
            .declare_entity_on_wire(
                "demo/p/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        heard.fetch_add(1, Ordering::Relaxed);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let asked = queries.clone();
        engine
            .declare_entity_on_wire(
                "demo/q/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    QueryableSink::shared(move |_query, _row, _queryable| {
                        asked.fetch_add(1, Ordering::Relaxed);
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        let told = tokens.clone();
        engine
            .declare_entity_on_wire(
                "demo/t/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(move |_: LivelinessSample<'_>| {
                        told.fetch_add(1, Ordering::Relaxed);
                    }),
                ),
            )
            .expect("the engine has liveliness in this build");
        sim.reads_until(&engine, "the router to see the declarations", || {
            router.seen(|s| s.declares >= 2 && s.interests >= 1)
        });
        let hands =
            |kind: RecordKind| engine.takes.record_hands[kind as usize].load(Ordering::SeqCst);
        let holds =
            |kind: RecordKind| engine.takes.record_holds[kind as usize].load(Ordering::SeqCst);
        let before = [
            RecordKind::Push,
            RecordKind::Request,
            RecordKind::Response,
            RecordKind::Declare,
        ]
        .map(hands);
        let into = replies.clone();
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/k/a",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(
                    super::get::remote_get()
                        .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None)
                        .ask(),
                ),
            ),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                into.fetch_add(1, Ordering::Relaxed);
            }),
        );
        assert!(matches!(issued, Ok(1)), "one leg: the link's peer");
        router.send(Command::Push("demo/p/a", b"p"));
        router.send(Command::Query(3, "demo/q/a"));
        router.send(Command::DeclareToken(4, "demo/t/a"));
        sim.reads_until(&engine, "each record to reach its row", || {
            samples.load(Ordering::Relaxed) == 1
                && queries.load(Ordering::Relaxed) == 1
                && tokens.load(Ordering::Relaxed) == 1
                && replies.load(Ordering::Relaxed) == 1
        });
        for (at, kind) in [
            RecordKind::Push,
            RecordKind::Request,
            RecordKind::Response,
            RecordKind::Declare,
        ]
        .into_iter()
        .enumerate()
        {
            assert!(hands(kind) > before[at], "CONTROL: no {kind:?} was handed");
        }
        // The one-lock form's step holds the session as it hands a record, which the record's
        // dispatch takes over in place of a take of its own.
        let own_take = usize::from(!cfg!(wz_one_lock));
        assert_eq!(
            holds(RecordKind::Push),
            own_take,
            "a Push took the session other than once, or than under its step's take"
        );
        assert_eq!(
            holds(RecordKind::Response),
            own_take,
            "a Response took the session more than once, or than under its step's take"
        );
        assert_eq!(
            holds(RecordKind::Declare),
            own_take,
            "a token's Declare took the session other than once, or than under its step's take"
        );
    });
}

/// Each record a face hands looks the face up once, whatever its entry reads and writes of the
/// face under the session's lock: a peer's reply is read and admitted to its get over one lookup
/// (`Dispatch::reply_face`) and its Final over none, a peer's query is pinned over one, and a
/// peer's token is lent and its Declare handed to the planes over one
/// (`ControlParts::dispatch_declare_record`), as is a token that answers a pending liveliness
/// get, admitted to it with no lookup more (`Dispatch::admit_token`), and the snapshot's Final.
/// The CONTROL is that each record reached its callback. Turned red by an entry that looks the
/// face up again for a later step of its hand: the reply's admission, the Declare's planes, or a
/// token's admission.
#[cfg(all(feature = "std", feature = "queryable", feature = "liveliness-get"))]
#[test]
fn each_lent_record_looks_its_face_up_once() {
    use wz_capi_port::{LivelinessSink, QueryableSink, ReplyCallback};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    use wz_session_core::reply_sink::ReplyRef;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        super::get::settle(&sim, &router, &engine, Command::Answer("demo/k/**", b"r"));
        let queries = Arc::new(AtomicUsize::new(0));
        let tokens = Arc::new(AtomicUsize::new(0));
        let asked = queries.clone();
        engine
            .declare_entity_on_wire(
                "demo/q/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    QueryableSink::shared(move |_query, _row, _queryable| {
                        asked.fetch_add(1, Ordering::Relaxed);
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        let told = tokens.clone();
        engine
            .declare_entity_on_wire(
                "demo/t/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(move |_: LivelinessSample<'_>| {
                        told.fetch_add(1, Ordering::Relaxed);
                    }),
                ),
            )
            .expect("the engine has liveliness in this build");
        sim.reads_until(&engine, "the router to see the declarations", || {
            router.seen(|s| s.declares >= 1 && s.interests >= 1)
        });
        sim.rest(&engine);

        let replies = Arc::new(AtomicUsize::new(0));
        let into = replies.clone();
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/k/a",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(
                    super::get::remote_get()
                        .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None)
                        .ask(),
                ),
            ),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                into.fetch_add(1, Ordering::Relaxed);
            }),
        );
        assert!(matches!(issued, Ok(1)), "one leg: the link's peer");
        let looked = engine.face_lookups();
        sim.reads_until(&engine, "the reply", || {
            replies.load(Ordering::Relaxed) == 1
        });
        sim.rest(&engine);
        assert_eq!(
            engine.face_lookups() - looked,
            1,
            "a reply and its Final looked their face up other than once"
        );

        let looked = engine.face_lookups();
        router.send(Command::Query(3, "demo/q/a"));
        sim.reads_until(&engine, "the query", || {
            queries.load(Ordering::Relaxed) == 1
        });
        sim.rest(&engine);
        assert_eq!(
            engine.face_lookups() - looked,
            1,
            "a query looked its face up other than once"
        );

        let looked = engine.face_lookups();
        router.send(Command::DeclareToken(4, "demo/t/a"));
        sim.reads_until(&engine, "the token", || tokens.load(Ordering::Relaxed) == 1);
        sim.rest(&engine);
        assert_eq!(
            engine.face_lookups() - looked,
            1,
            "a token's Declare looked its face up other than once"
        );

        router.send(Command::HoldToken(10, "demo/snap/a"));
        sim.reads_until(&engine, "the router to hold its token", || {
            router.seen(|s| s.held == 1)
        });
        sim.rest(&engine);
        let alive = Arc::new(AtomicUsize::new(0));
        let into = alive.clone();
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/snap/**",
                &WireKey::literal(),
                wz_capi_port::GetOf::tokens(0),
            ),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                into.fetch_add(1, Ordering::Relaxed);
            }),
        );
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        let looked = engine.face_lookups();
        // The callback holds the count's other handle until the snapshot's Final ends it.
        sim.reads_until(&engine, "the snapshot's token and its end", || {
            Arc::strong_count(&alive) == 1
        });
        sim.rest(&engine);
        assert_eq!(
            alive.load(Ordering::Relaxed),
            1,
            "CONTROL: the snapshot was answered by the token the router holds"
        );
        assert_eq!(
            engine.face_lookups() - looked,
            2,
            "a token answering a snapshot and the snapshot's Final looked their face up other \
             than once each"
        );
    });
}

/// The records of one frame are handed in the frame's order whatever their kinds, each by its
/// kind's arm of the one dispatch (`DirectSink::on_record`): a Push, a Request and a Push carried by one frame reach
/// the subscriber, the queryable and the subscriber again in that order, each callback with the
/// session free. The CONTROL is that one frame carried the three (the Pushes' run is drained within
/// it before the Request). Turned red by an arm that hands a Push's sample after a later record
/// of its frame, or that holds the session across a callback.
#[cfg(all(feature = "push", feature = "queryable", feature = "std"))]
#[test]
fn a_frames_records_are_handed_in_its_order_whatever_their_kinds() {
    use wz_capi_port::QueryableSink;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        type Order = Arc<Mutex<Vec<(&'static str, bool)>>>;
        let order: Order = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let seen = order.clone();
        engine
            .declare_entity_on_wire(
                "demo/pushed",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let free = session
                            .upgrade()
                            .is_some_and(|engine| engine.session_is_free());
                        seen.lock().unwrap().push(("sample", free));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let session = EngineHold::downgrade(&engine);
        let seen = order.clone();
        engine
            .declare_entity_on_wire(
                "demo/between/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    QueryableSink::shared(move |_query, _row, _queryable| {
                        let free = session
                            .upgrade()
                            .is_some_and(|engine| engine.session_is_free());
                        seen.lock().unwrap().push(("query", free));
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.reads_until(&engine, "the router to see both declarations", || {
            router.seen(|s| s.declares) >= 2
        });
        let within = engine.runs_ended_within_frames();
        router.send(Command::QueryBetweenPushes(
            "demo/pushed",
            11,
            "demo/between/a",
        ));
        sim.reads_until(&engine, "both samples and the query", || {
            order.lock().unwrap().len() >= 3
        });
        assert!(
            engine.runs_ended_within_frames() > within,
            "CONTROL: one frame carried the three records"
        );
        assert_eq!(
            *order.lock().unwrap(),
            [("sample", true), ("query", true), ("sample", true)],
            "the frame's records in its order, each with the session free"
        );
    });
}

/// Each sample of one frame is handed to its callback with the session's state free: a callback
/// that takes the session (a put, a declaration) never waits on the read that called it. Turned
/// red by a read that hands a record out while it holds the session.
#[test]
#[cfg(feature = "push")]
fn a_callback_runs_with_the_session_free() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let free: Arc<Mutex<Vec<bool>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let free = free.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if let Some(engine) = session.upgrade() {
                            free.lock().unwrap().push(engine.session_is_free());
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "the batch", || {
            free.lock().unwrap().len() == usize::from(COUNT)
        });
        assert_eq!(
            *free.lock().unwrap(),
            [true; COUNT as usize],
            "a callback found the session held"
        );
    });
}

/// A callback that undeclares its own subscriber at the first sample of a frame of several is
/// handed none of the rest of that frame: the second record sees what the first one's callback
/// did. Turned red by a read that hands the records of a frame out on rows it looked up before
/// the first callback ran and reads no undeclaration after.
#[test]
#[cfg(feature = "push")]
fn the_second_record_of_a_frame_sees_what_the_first_callback_did() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let received = Arc::new(AtomicUsize::new(0));
        let own: Arc<Mutex<Option<wz_capi_port::EntityRow>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        let id = engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let received = received.clone();
                    let own = own.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        received.fetch_add(1, Ordering::SeqCst);
                        let id = own.lock().unwrap().take();
                        if let (Some(id), Some(engine)) = (id, session.upgrade()) {
                            engine.undeclare_entity(id);
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber")
            .id;
        *own.lock().unwrap() = Some(id);
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "the first sample", || {
            received.load(Ordering::SeqCst) >= 1
        });
        // Whatever was still coming has come once the session rests.
        sim.rest(&engine);
        assert_eq!(
            received.load(Ordering::SeqCst),
            1,
            "a record after the undeclaration reached the subscriber"
        );
    });
}

/// A callback of the first sample of a frame puts on another key: the put reaches the router, and
/// the rest of the frame is handed on after it, in order. The link sends while the frame it read
/// is still being handed out. Turned red by a put refused or held back while a frame is lent, or
/// by a frame whose records after the put are lost.
#[test]
#[cfg(feature = "push")]
fn a_put_from_a_callback_leaves_while_the_frame_is_lent() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open(sim.config());
        let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let put: Arc<Mutex<Vec<bool>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let got = got.clone();
                    let put = put.clone();
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        got.lock().unwrap().push(sample.payload.to_vec());
                        if sample.payload == [0] {
                            if let Some(engine) = session.upgrade() {
                                let sent = engine
                                    .publish_on_wire_all(
                                        "demo/out",
                                        &WireKey::literal(),
                                        b"v",
                                        &PublishOptions::put(),
                                    )
                                    .is_ok();
                                put.lock().unwrap().push(sent);
                            }
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "the batch and the put", || {
            got.lock().unwrap().len() == usize::from(COUNT)
                && router.seen(|s| s.samples.iter().any(|(key, _)| key == "demo/out"))
        });
        assert_eq!(
            *put.lock().unwrap(),
            [true],
            "the put from the callback was refused"
        );
        assert_eq!(
            *got.lock().unwrap(),
            (0..COUNT).map(|index| vec![index]).collect::<Vec<_>>(),
            "the records after the put were handed on, in order"
        );
    });
}

/// The answer a callback puts to the sample it is handed leaves within the read that handed it the
/// sample: once that read returns, turns of the world alone, with no read of the session after it,
/// bring the answer to the router, as zenoh-pico's callback writes its answer in its put's own call.
/// The CONTROL is the sample, handed once, and the put, which the session took. Turned red by a put
/// from a callback held for a later read or handed to another thread rather than written on the
/// link in its own call (`Session::face_leg` and the link's send), which turns of the world
/// alone never bring to the router.
#[test]
#[cfg(feature = "push")]
fn the_answer_to_a_sample_leaves_within_the_read_that_handed_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open(sim.config());
        let heard = Arc::new(AtomicUsize::new(0));
        let answered: Arc<Mutex<Vec<bool>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/ping",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let heard = heard.clone();
                    let answered = answered.clone();
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        heard.fetch_add(1, Ordering::SeqCst);
                        if let Some(engine) = session.upgrade() {
                            let sent = engine
                                .publish_on_wire_all(
                                    "demo/pong",
                                    &WireKey::literal(),
                                    sample.payload,
                                    &PublishOptions::put(),
                                )
                                .is_ok();
                            answered.lock().unwrap().push(sent);
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        sim.rest(&engine);
        router.send(Command::Push("demo/ping", b"p"));
        sim.reads_until(&engine, "the sample", || heard.load(Ordering::SeqCst) >= 1);
        sim.turns_until(
            "the answer at the router with no read after the sample's",
            || router.seen(|s| s.samples.iter().any(|(key, _)| key == "demo/pong")),
        );
        assert_eq!(
            heard.load(Ordering::SeqCst),
            1,
            "CONTROL: the sample was handed once"
        );
        assert_eq!(
            *answered.lock().unwrap(),
            [true],
            "CONTROL: the session took the put"
        );
    });
}

/// A read a callback makes reads no record of the link: no callback runs inside another, the read
/// answers that the session is open, and every record of the frame is handed out once, in order,
/// by the read that was under way. Turned red by a read from inside a callback that receives
/// again while the link lends the frame being handed out.
#[test]
#[cfg(feature = "push")]
fn a_read_from_a_callback_reads_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let answers: Arc<Mutex<Vec<bool>>> = Arc::default();
        let depth = Arc::new(AtomicUsize::new(0));
        let deepest = Arc::new(AtomicUsize::new(0));
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let got = got.clone();
                    let answers = answers.clone();
                    let depth = depth.clone();
                    let deepest = deepest.clone();
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let now = depth.fetch_add(1, Ordering::SeqCst) + 1;
                        deepest.fetch_max(now, Ordering::SeqCst);
                        got.lock().unwrap().push(sample.payload.to_vec());
                        if let Some(engine) = session.upgrade() {
                            let open = SessionDrive::read(&*engine, false).is_ok();
                            answers.lock().unwrap().push(open);
                        }
                        depth.fetch_sub(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "the batch", || {
            got.lock().unwrap().len() >= usize::from(COUNT)
        });
        // Whatever was still coming has come once the session rests.
        sim.rest(&engine);
        assert_eq!(
            deepest.load(Ordering::SeqCst),
            1,
            "a callback ran inside another's read"
        );
        assert_eq!(
            *answers.lock().unwrap(),
            [true; COUNT as usize],
            "a read from a callback answered the session closed"
        );
        assert_eq!(
            *got.lock().unwrap(),
            (0..COUNT).map(|index| vec![index]).collect::<Vec<_>>(),
            "each record of the frame was handed out once, in order"
        );
    });
}

/// A callback of the first sample of a frame closes the session: no callback runs after it, the
/// next read answers the session closed, and the session's links are let go of once, whoever lets
/// them go and when. The close of the callback waited for no call, so with threads the one after it
/// does its waits, and the third finds nothing left. Turned red by a callback called after the close,
/// by a close that lets the links go twice (or the link its read still lends at once, which a second
/// letting go is the sign of), or by a close inside a callback that says the session is over
/// (`Session::is_over`).
#[test]
#[cfg(feature = "push")]
fn a_close_from_a_callback_ends_the_read_and_lets_the_link_go_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let calls = Arc::new(AtomicUsize::new(0));
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let calls = calls.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        calls.fetch_add(1, Ordering::SeqCst);
                        if let Some(engine) = session.upgrade() {
                            SessionDrive::close(&*engine);
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        assert_eq!(
            engine.links_let_go(),
            0,
            "CONTROL: the open session holds its links"
        );
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "the batch", || calls.load(Ordering::SeqCst) > 0);
        assert!(
            SessionDrive::read(&*engine, false).is_err(),
            "a read after the close answered the session open"
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "a callback ran after the close"
        );
        assert_eq!(
            engine.links_let_go(),
            1,
            "the close let the links go other than once"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            engine.links_let_go(),
            1,
            "a second close let the links go again"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            engine.takes.closes_run.load(Ordering::SeqCst),
            1 + usize::from(cfg!(feature = "threads")),
            "the closes that found something left to do"
        );
    });
}

/// A callback that closes its session reads the key it was handed until it returns: the key, named
/// by an id the router declared, is the literal the session's table of the router's ids keeps,
/// which the close leaves where it lies until the read that stepped the link has returned. No
/// callback runs after the close. Turned red by a close that lets the router's ids go while the
/// callback that closed holds a key read off them.
#[test]
#[cfg(feature = "push")]
fn a_callback_that_closes_its_session_reads_its_key_until_it_returns() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let keys: Arc<Mutex<Vec<String>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/named",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let keys = keys.clone();
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        if let Some(engine) = session.upgrade() {
                            SessionDrive::close(&*engine);
                        }
                        keys.lock().unwrap().push(sample.keyexpr.to_string());
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        router.send(Command::DeclarePushKeepAlivePush(
            12,
            "demo/named",
            b"first",
            b"second",
        ));
        sim.reads_until(&engine, "the sample", || !keys.lock().unwrap().is_empty());
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(
            *keys.lock().unwrap(),
            ["demo/named"],
            "the key read after the close, or a callback after it"
        );
    });
}

/// A queryable's callback that closes its session reads its query until it returns: the key lies in
/// the datagram its Request came in, which its link keeps past the receive that lent it, and the
/// close lets no link go under a callback of its read. The CONTROL is the read's end, which holds
/// none. Turned red by a close that lets the link go, its buffer with it, once the receive has
/// returned and before the callback has.
#[test]
#[cfg(feature = "queryable")]
fn a_queryables_callback_that_closes_its_session_reads_its_query_until_it_returns() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let read: Arc<Mutex<Vec<(String, usize)>>> = Arc::default();
        let declares_before = router.seen(|s| s.declares);
        let keys = read.clone();
        super::queryable::declare(&engine, "demo/shut/**", move |engine, query, _| {
            SessionDrive::close(&**engine);
            keys.lock()
                .unwrap()
                .push((query.keyexpr.to_string(), engine.links_held()));
        });
        sim.reads_until(&engine, "the router to see the queryable", || {
            router.seen(|s| s.declares) > declares_before
        });
        router.send(Command::Query(5, "demo/shut/a"));
        sim.reads_until(&engine, "the query", || !read.lock().unwrap().is_empty());
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(
            *read.lock().unwrap(),
            [("demo/shut/a".to_string(), 1)],
            "the key read after the close, and the links held then"
        );
        assert_eq!(engine.links_held(), 0, "CONTROL: let go by the read");
    });
}

/// A read from a callback that the session's own put runs reads nothing and takes nothing of the
/// session: a record it read would be handed to a callback inside another. The CONTROL is the
/// put, which reaches the subscriber. Turned red by a read that steps the link from inside a
/// delivery other than a read's.
#[cfg(all(feature = "push", feature = "local-subscriber"))]
#[test]
fn a_read_from_a_callback_of_the_sessions_own_put_reads_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let policy = super::delivering_locally(&config);
        let engine = sim.open_under(config, policy);
        let reads: Arc<Mutex<Vec<(bool, usize)>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        engine
            .declare_entity_on_wire(
                "demo/own",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let reads = reads.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if let Some(engine) = session.upgrade() {
                            let before = engine.takes.core.load(Ordering::SeqCst);
                            let open = SessionDrive::read(&*engine, false).is_ok();
                            let took = engine.takes.core.load(Ordering::SeqCst) - before;
                            reads.lock().unwrap().push((open, took));
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber");
        let own = PublishOptions::put().with_locality(Locality::SessionLocal);
        assert_eq!(
            engine.publish_on_wire_all("demo/own", &WireKey::literal(), b"v", &own),
            Ok(1),
            "CONTROL: the put reached the subscriber"
        );
        assert_eq!(
            *reads.lock().unwrap(),
            [(true, 0)],
            "the read from the callback took the session, or answered it closed"
        );
    });
}

/// A put of the session's own hands every subscriber the one hold that read it found the sample,
/// each callback with the session free: a row the first callback undeclared before its turn came
/// is still handed it, as zenoh-pico calls each subscription of the list it took under its lock,
/// and the put counts both. The CONTROL is the first subscriber, handed the sample. Turned red by
/// a delivery that passes over a row it pinned once its subscriber was undeclared, or that holds
/// the session while it calls.
#[cfg(all(feature = "push", feature = "local-subscriber"))]
#[test]
fn a_put_of_the_sessions_own_hands_every_row_its_hold_found() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let policy = super::delivering_locally(&config);
        let engine = sim.open_under(config, policy);
        let seen: Arc<Mutex<Vec<(u8, bool)>>> = Arc::default();
        let later: Arc<Mutex<Option<wz_capi_port::EntityRow>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let second = EngineHold::downgrade(&engine);
        engine
            .declare_entity_on_wire(
                "demo/own",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let (seen, later) = (seen.clone(), later.clone());
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if let Some(engine) = session.upgrade() {
                            seen.lock().unwrap().push((1, engine.session_is_free()));
                            let id = later.lock().unwrap().take();
                            if let Some(id) = id {
                                engine.undeclare_entity(id);
                            }
                        }
                    })
                }),
            )
            .expect("the session declares the first subscriber");
        let id = engine
            .declare_entity_on_wire(
                "demo/own",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let seen = seen.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let free = second
                            .upgrade()
                            .is_some_and(|engine| engine.session_is_free());
                        seen.lock().unwrap().push((2, free));
                    })
                }),
            )
            .expect("the session declares the second subscriber")
            .id;
        *later.lock().unwrap() = Some(id);
        let own = PublishOptions::put().with_locality(Locality::SessionLocal);
        assert_eq!(
            engine.publish_on_wire_all("demo/own", &WireKey::literal(), b"v", &own),
            Ok(2),
            "the put passed over the row undeclared before its turn came"
        );
        assert_eq!(
            *seen.lock().unwrap(),
            [(1, true), (2, true)],
            "a callback ran with the session held, or the undeclared row was not handed the put"
        );
    });
}

/// A session whose lease is short, read without a pause while the router streams samples at it
/// for several of its leases: the read sends the keep-alive the router's lease of it needs on
/// time, so the session is still the router's peer at the end and its last sample arrives. Turned
/// red by a read that stays with its input and looks at its timers only once the link is quiet.
#[test]
#[cfg(feature = "push")]
fn a_stream_of_batches_still_sends_the_keep_alive_on_time() {
    const LEASE_MS: u64 = 500;
    const STEP_MS: u64 = 10;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            ..config
        }));
        let received = Arc::new(AtomicUsize::new(0));
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let received = received.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        received.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        // Four of its leases on the session's clock, a batch sent and four reads every 10 ms.
        for _ in 0..4 * LEASE_MS / STEP_MS {
            router.send(Command::PushBatch("demo/in", COUNT));
            for _ in 0..4 {
                let _ = SessionDrive::read(&*engine, false);
            }
            sim.advance_ms(STEP_MS);
        }
        assert!(
            !SessionDrive::is_closed(&*engine),
            "the router's lease of the session ran out while it streamed"
        );
        let before = received.load(Ordering::SeqCst);
        router.send(Command::Push("demo/in", b"last"));
        sim.reads_until(&engine, "the sample after the stream", || {
            received.load(Ordering::SeqCst) > before
        });
    });
}

/// A session whose every read finds its link holding input, so that no read waits or works out a
/// wait, read without a pause for several of its short leases with a get nobody answers pending:
/// the get still ends at its deadline while the reads go on, and the router's lease of the
/// session is still kept, since what fell due is served whether or not the read waited. Each such
/// read reads the clock once and none for a wait: for its look at the face where it looks at each
/// face it turns, and for its pass, with nothing of the session held, where it steps a face with
/// no look (`STEPS_WITH_NO_LOOK`). The
/// CONTROL is the leg halfway to its deadline: still open. Turned red by a read on held input
/// that leaves the look at the life or the pump's due work to the next read that waits
/// (`Session::row_turn`), or that still reads the clock for its wait (`Session::seat_wait`).
#[cfg(all(feature = "push", feature = "query"))]
#[test]
fn reads_on_held_input_still_serve_what_falls_due() {
    use wz_runtime_coop::ClockSource;
    use wz_session_core::reply_sink::ReplyKind;

    const LEASE_MS: u64 = 500;
    const STEP_MS: u64 = 10;
    const READS: usize = 10;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        // The router is silent here, so the session hears it by its keep-alives alone: a router of
        // the session's lease paces them for it.
        let router = sim.stand_in_leasing(LEASE_MS, CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            ..config
        }));
        let received = Arc::new(AtomicUsize::new(0));
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let received = received.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        received.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        super::get::settle(&sim, &router, &engine, Command::Silence);
        engine.takes.input_held.store(true, Ordering::SeqCst);
        let (clock_before, held_before) = (
            engine.clock_reads(),
            engine.takes.held_input_reads.load(Ordering::SeqCst),
        );
        for _ in 0..READS {
            let _ = SessionDrive::read(&*engine, false);
        }
        assert_eq!(
            engine.takes.held_input_reads.load(Ordering::SeqCst) - held_before,
            READS,
            "a read that found the link's input held worked out a wait"
        );
        assert_eq!(
            engine.clock_reads() - clock_before,
            READS,
            "one reading of the clock for each read, none for a wait"
        );
        let mut opts = super::get::remote_get();
        opts.timeout_ms = 300;
        let asked = sim.clock().now_us();
        let (issued, leg) = super::get::ask(&engine, "demo/g/a", &opts, None);
        assert_eq!(issued, Ok(1));
        let mut ended_at = None;
        let mut open_halfway = None;
        // Four of its leases on the session's clock, a read every 10 ms. A read that finds input
        // held waits for nothing, so its wait turns no world: the test turns it, and the stand-in
        // hears the session and keeps its lease as the router's thread did.
        for _ in 0..4 * LEASE_MS / STEP_MS {
            let _ = SessionDrive::read(&*engine, false);
            let elapsed_us = sim.clock().now_us() - asked;
            let ended = leg.lock().unwrap().ended;
            if open_halfway.is_none() && elapsed_us >= 150_000 {
                open_halfway = Some(!ended);
            }
            if ended && ended_at.is_none() {
                ended_at = Some(elapsed_us);
            }
            sim.turn();
            sim.advance_ms(STEP_MS);
        }
        engine.takes.input_held.store(false, Ordering::SeqCst);
        assert_eq!(
            open_halfway,
            Some(true),
            "CONTROL: open before its deadline"
        );
        let ended_at = ended_at.expect("the get outlived its deadline while every read held input");
        assert!(ended_at >= 300_000, "ended early: {ended_at} us");
        let replies = leg.lock().unwrap().replies.clone();
        assert_eq!(replies.len(), 1, "{replies:?}");
        assert_eq!(replies[0].0, ReplyKind::Err);
        assert_eq!(replies[0].2, b"Timeout");
        assert!(
            !SessionDrive::is_closed(&*engine),
            "the router's lease of the session ran out while every read held input"
        );
        let before = received.load(Ordering::SeqCst);
        router.send(Command::Push("demo/in", b"last"));
        sim.reads_until(&engine, "the sample after the reads", || {
            received.load(Ordering::SeqCst) > before
        });
    });
}

/// A declaration, a Push naming what it declared, a KeepAlive and a second Push naming it again,
/// sent in one batch window: both samples reach the subscriber, in order, each resolved through the
/// declaration that came before it. Turned red by a read that hands a Push out before the
/// declaration ahead of it is applied, or that loses what follows the KeepAlive.
#[test]
#[cfg(feature = "push")]
fn mixed_batch_is_dispatched_as_before() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/mixed",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let got = got.clone();
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        got.lock().unwrap().push(sample.payload.to_vec());
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        router.send(Command::DeclarePushKeepAlivePush(
            11,
            "demo/mixed",
            b"first",
            b"second",
        ));
        sim.reads_until(&engine, "both samples", || got.lock().unwrap().len() >= 2);
        assert_eq!(
            *got.lock().unwrap(),
            [b"first".to_vec(), b"second".to_vec()],
            "the samples around the KeepAlive, in order"
        );
    });
}

/// A session whose link is up and settled, read while the router streams batches at it: the
/// step's bookkeeping (the sweeps, the move of the links, the read of the matching listeners) runs
/// at none of them, since nothing it follows changed and nothing of it fell due. Turned red by a
/// step that runs its bookkeeping whatever its ledger says, at every batch.
#[test]
#[cfg(feature = "push")]
fn a_steady_stream_runs_no_bookkeeping_per_batch() {
    const BATCHES: usize = 100;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let received = Arc::new(AtomicUsize::new(0));
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let received = received.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        received.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        // One batch first: whatever the declaration left owed is serviced by its reads.
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "the first batch", || {
            received.load(Ordering::SeqCst) >= usize::from(COUNT)
        });
        sim.rest(&engine);
        let before = engine.services();
        for batch in 2..=BATCHES + 1 {
            router.send(Command::PushBatch("demo/in", COUNT));
            sim.reads_until(&engine, "the next batch", || {
                received.load(Ordering::SeqCst) >= usize::from(COUNT) * batch
            });
        }
        assert_eq!(
            engine.services() - before,
            0,
            "the bookkeeping ran during a stream that changed nothing it follows"
        );
    });
}

/// The payload of each message of `a_stream_of_fragmented_messages_runs_no_bookkeeping`: longer
/// than the router's batch, so the message crosses as a chain of fragments, and within the
/// session's bound on a rejoined message.
#[cfg(all(feature = "push", feature = "query"))]
static LONG: [u8; 2_500] = [0x5A; 2_500];

/// A stream of messages each longer than the router's batch, so each crosses as a chain of
/// fragments, runs the session's bookkeeping at none of them: a fragment staged where its datagram
/// lies is no record, and nothing the bookkeeping follows changes. CONTROL: every message reaches
/// the subscriber whole. Turned red by a fragment told to the face's tables (`DirectSink::fragment`
/// left to its default), which counts as a write of them and owes the bookkeeping at the next look.
#[cfg(all(feature = "push", feature = "query"))]
#[test]
fn a_stream_of_fragmented_messages_runs_no_bookkeeping() {
    const MESSAGES: usize = 20;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let whole = Arc::new(AtomicUsize::new(0));
        let torn = Arc::new(AtomicUsize::new(0));
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let whole = whole.clone();
                    let torn = torn.clone();
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        if sample.payload == LONG.as_slice() {
                            whole.fetch_add(1, Ordering::SeqCst);
                        } else {
                            torn.fetch_add(1, Ordering::SeqCst);
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        // One message first: whatever the declaration left owed is serviced by its reads.
        router.send(Command::Push("demo/in", &LONG));
        sim.reads_until(&engine, "the first long message", || {
            whole.load(Ordering::SeqCst) >= 1
        });
        sim.rest(&engine);
        let before = engine.services();
        for sent in 2..=MESSAGES + 1 {
            router.send(Command::Push("demo/in", &LONG));
            sim.reads_until(&engine, "the next long message", || {
                whole.load(Ordering::SeqCst) >= sent
            });
        }
        assert_eq!(
            torn.load(Ordering::SeqCst),
            0,
            "CONTROL: a message reached the subscriber torn"
        );
        assert_eq!(
            engine.services() - before,
            0,
            "the bookkeeping ran during a stream of fragmented messages"
        );
    });
}

/// A session whose lease is short, read while nothing but keep-alives crosses its link: it sends
/// the keep-alive the router's lease of it needs at each turn of that lease, and runs its
/// bookkeeping at none of them, since neither its keep-alive's verdict nor a lease it stamps
/// changes anything the bookkeeping follows. CONTROL: the session is still open after several of
/// its leases. Turned red by a timer's verdict dispatched to the face's tables (`DirectSink`),
/// which counts as a write of them and owes the bookkeeping at the next look.
#[test]
fn a_keep_alive_runs_no_bookkeeping() {
    const LEASE_MS: u64 = 600;
    const STEP_MS: u64 = 10;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        // The router is silent here, so the session hears it by its keep-alives alone: a router of
        // the session's lease paces them for it.
        let _router = sim.stand_in_leasing(LEASE_MS, CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            ..config
        }));
        // Whatever the open left owed is served by the reads right after it, half a lease of
        // the session's clock, a read every 10 ms.
        for _ in 0..LEASE_MS / 2 / STEP_MS {
            let _ = SessionDrive::read(&*engine, false);
            sim.advance_ms(STEP_MS);
        }
        let before = engine.services();
        for _ in 0..4 * LEASE_MS / STEP_MS {
            let _ = SessionDrive::read(&*engine, false);
            sim.advance_ms(STEP_MS);
        }
        assert!(
            !SessionDrive::is_closed(&*engine),
            "CONTROL: the router's lease of the session ran out"
        );
        assert_eq!(
            engine.services() - before,
            0,
            "the bookkeeping ran at a keep-alive"
        );
    });
}

/// A KeepAlive that falls due while another send holds its link's send place waits for that send:
/// the read sleeps as it does with nothing due, and sends the KeepAlive as the holder lets go, with
/// no wait spent between. CONTROL: the tick ended inside the hold and nothing was sent beside it.
/// Turned red by a KeepAlive kept out that is due again at once (`DirectSink::sends` answering that
/// it is to be asked again), where the reads spend no time past the tick, or by one the let go does
/// not make due (`Session::serve_debts`), which leaves a tick later.
#[cfg(all(
    wz_close_waits_place,
    wz_face_places,
    debug_assertions,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_keep_alive_kept_out_by_a_send_waits_for_the_send_and_leaves_as_it_lets_go() {
    use wz_runtime_coop::time::ClockSource;

    const LEASE_MS: u64 = 600;
    /// The tick of that lease (`KeepAliveConf::PICO`).
    const TICK_US: u64 = LEASE_MS / 3 * 1000;
    /// How long the send holds the place from the last KeepAlive on: past a tick, and well inside the
    /// lease the router hears nothing in.
    const HELD_US: u64 = TICK_US + TICK_US / 2;
    /// More reads than waits of a session with nothing to read take to pass the hold.
    const READS: usize = 64;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in_leasing(LEASE_MS, CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            ..config
        }));
        sim.rest(&engine);
        sim.spend_idle_waits();
        let clock = sim.clock();
        let sent = || engine.takes.keep_alives.load(Ordering::SeqCst);
        let read = || {
            let _ = SessionDrive::read(&*engine, false);
        };
        let first = sent();
        sim.reads_until(&engine, "a KeepAlive with the place free", || {
            sent() > first
        });
        let (before, held_us) = (sent(), clock.now_us());
        let passed = engine.holding_the_send_place_of(0, || {
            for _ in 0..READS {
                if clock.now_us() - held_us >= HELD_US {
                    break;
                }
                read();
            }
            (clock.now_us() - held_us, sent())
        });
        let (passed_us, sent_beside) = passed.expect("the dial role's face holds its link");
        assert!(
            passed_us >= HELD_US,
            "seed {seed:#x}: the reads slept {passed_us} us of the hold and turned without sleeping \
             from there"
        );
        assert_eq!(
            sent_beside, before,
            "CONTROL: seed {seed:#x}: beside the send"
        );
        let let_go_us = clock.now_us();
        read();
        assert_eq!(
            (sent(), clock.now_us()),
            (before + 1, let_go_us),
            "seed {seed:#x}: the KeepAlive owed, by the read the let go wakes"
        );
    });
}

/// A keep-alive the program asks for leaves on the session's link at once, with no tick of its
/// lease passed and no read, and a closed session refuses it. Turned red by a write of the control
/// plane's keep-alive (`OwnMsg::KEEP_ALIVE`) that sends nothing, or one a closed session takes.
#[test]
fn a_keep_alive_asked_for_leaves_on_the_link_at_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let before = sim.addressed_to(STAND_IN_AT);
        assert_eq!(SessionDrive::send_keep_alive(&*engine), Ok(()));
        assert!(
            sim.addressed_to(STAND_IN_AT) > before,
            "the keep-alive asked for did not leave"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            SessionDrive::send_keep_alive(&*engine),
            Err(wz_capi_port::SessionClosed)
        );
    });
}

/// A read that runs the bookkeeping it is owed whatever the time (`Ledger::owe`), the link up and
/// its replay told whole, owes the link no turn of the replay, and holds no face's send place for
/// one: a droppable publish on another thread would find that place held and be dropped. CONTROL:
/// the read ran the bookkeeping, which nothing owed before. Turned red by a look that holds every
/// face's send place for a replay turn that is not due (`replays` in `Session::look`).
#[test]
fn a_look_with_no_replay_turn_due_holds_no_send_place_for_one() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.reads_until(&engine, "the declarations to be told", || {
            engine.declarations_synced()
        });
        sim.rest(&engine);
        let holds = || engine.takes.replay_holds.load(Ordering::SeqCst);
        let (services, before) = (engine.services(), holds());
        sim.rest(&engine);
        assert_eq!(engine.services(), services, "CONTROL: nothing is owed yet");
        engine.owe_bookkeeping();
        sim.reads_until(&engine, "CONTROL: the bookkeeping owed", || {
            engine.services() > services
        });
        assert_eq!(
            holds() - before,
            0,
            "a look held the send places for a replay turn not due"
        );
    });
}

/// A program slow in each callback of a stream keeps its peer hearing the session. A keep-alive
/// that falls due in a callback waits for the end of the run of units it fell in, within which the
/// read reads no clock, and leaves once the next run has handed its first unit, however many the
/// link holds behind it. The CONTROL is that several fell due within the stream. Turned red by a
/// run with no bound, or one whose bookkeeping waits for every unit its first take brings.
#[test]
#[cfg(feature = "push")]
fn a_keep_alive_due_in_a_callback_leaves_after_the_run_and_one_unit() {
    const LEASE_MS: u64 = 4_000;
    // What each callback takes: a run of them lasts longer than the keep-alive's pace, and ends
    // within the lease.
    const CALLBACK_MS: u64 = 50;
    // The units of a run (`RUN_UNITS` of `wz_session_core::face_read::walk`), and the first of the
    // next.
    const HELD_OFF: usize = 32 + 1;
    const PUTS: usize = 4 * HELD_OFF;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    lease_ms: LEASE_MS,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xd5),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        // The keep-alives sent when each callback began.
        let sent: Arc<Mutex<Vec<usize>>> = Arc::default();
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let (session, sent, clock) =
                        (EngineHold::downgrade(&engine), sent.clone(), sim.clock());
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if let Some(engine) = session.upgrade() {
                            let sent_by_now = engine.takes.keep_alives.load(Ordering::SeqCst);
                            sent.lock().unwrap().push(sent_by_now);
                            clock.0.fetch_add(CALLBACK_MS * 1_000, Ordering::SeqCst);
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        // The pace is asked whether the session sent anything since its last: a KeepAlive just
        // sent begins one in which it sends nothing else.
        let keep_alives = || engine.takes.keep_alives.load(Ordering::SeqCst);
        let before = keep_alives();
        while keep_alives() == before {
            let _ = SessionDrive::read(&*engine, false);
            sim.advance_ms(10);
            sim.turn();
        }
        for _ in 0..PUTS {
            router.send(Command::Push("demo/in", b"v"));
            sim.turn();
        }
        sim.reads_until(&engine, "every sample", || {
            sent.lock().unwrap().len() == PUTS
        });
        let sent = sent.lock().unwrap();
        let between: Vec<usize> = sent.chunk_by(|a, b| a == b).map(<[usize]>::len).collect();
        assert!(
            between.len() > 3,
            "CONTROL: a stream of several keep-alives: {between:?}"
        );
        assert!(
            between.iter().all(|callbacks| *callbacks <= HELD_OFF),
            "a keep-alive waited past the run it fell due in: {between:?}"
        );
        assert!(
            !SessionDrive::is_closed(&*engine),
            "the session outlived the stream"
        );
    });
}

/// Every unit of the link is read on from, so the next one its link holds whole comes in the same
/// take: one that called nothing of the program (the peer's declarations, its keep-alives) and one
/// that handed something out (a sample, or the token a liveliness subscriber is told of) alike, with
/// no clock read between. The CONTROL is that every declaration was read. Turned red by a receive that
/// does not ask its link to read on from a unit (`LinkSession::take_input_now`).
#[test]
#[cfg(feature = "push")]
fn every_unit_is_read_on_from_whatever_it_called() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let heard = Arc::new(AtomicUsize::new(0));
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let heard = heard.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        heard.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("the session declares the subscriber");
        #[cfg(feature = "liveliness")]
        engine
            .declare_entity_on_wire(
                "demo/t",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(false, {
                    let heard = heard.clone();
                    wz_capi_port::LivelinessSink::shared(move |_| {
                        heard.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("the session declares the liveliness subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        sim.rest(&engine);
        // The units read, and those of them read on from.
        let read = || {
            (
                engine.takes.pump_reads.load(Ordering::SeqCst),
                sim.read_ons(),
            )
        };
        let (units, ons) = read();
        for id in 1..=3 {
            router.send(Command::DeclareSubscriber(id, "demo/out"));
        }
        sim.reads_until(&engine, "CONTROL: the three declarations", || {
            read().0 - units >= 3
        });
        sim.rest(&engine);
        let quiet = read();
        assert_eq!(
            quiet.1 - ons,
            quiet.0 - units,
            "each unit that called nothing was read on from"
        );
        router.send(Command::Push("demo/in", b"one"));
        router.send(Command::Push("demo/in", b"two"));
        #[cfg(feature = "liveliness")]
        router.send(Command::DeclareToken(4, "demo/t"));
        let told = if cfg!(feature = "liveliness") { 3 } else { 2 };
        sim.reads_until(&engine, "what the program is told", || {
            heard.load(Ordering::SeqCst) == told
        });
        sim.rest(&engine);
        let loud = read();
        assert_eq!(
            loud.1 - quiet.1,
            loud.0 - quiet.0,
            "each unit that called the program was read on from"
        );
    });
}

/// Hand `router`'s `count` declarations to `sim` each in a unit of its own, with the session not
/// stepped: its stream then holds them all whole, and the read's next take reads them one after
/// another.
#[cfg(all(feature = "push", feature = "threads", feature = "std"))]
pub(super) fn declares_backed_up(sim: &Sim, router: &super::sim::StandIn, first: u32, count: u32) {
    for id in first..first + count {
        router.send(Command::DeclareSubscriber(id, "demo/out"));
        sim.turn();
    }
}

/// A run of a peer's declarations is read under one take of the session's lock: each leaves its
/// hold to the one after it in the same take of the link's input (`DirectSink::end_declare`). The
/// CONTROL is that every declaration was read, each a unit of its own, in fewer turns of the face
/// than there are units. With the run over nothing is held: the test's own calls take the lock.
/// Turned red by a Declare
/// that lets go of its hold with no thread waiting, or a receive that does not tell its sink where
/// a run of takes begins (`FaceRx::runs` of `RowRx`).
#[test]
#[cfg(all(
    feature = "push",
    feature = "threads",
    feature = "std",
    not(wz_one_lock)
))]
fn a_run_of_declarations_is_read_under_one_hold() {
    use wz_session_core::driver_loop::RecordKind;

    const UNITS: u32 = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xd1),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        sim.rest(&engine);
        let read = || {
            let takes = &engine.takes;
            (
                takes.record_hands[RecordKind::Declare as usize].load(Ordering::SeqCst),
                takes.pump_reads.load(Ordering::SeqCst),
                takes.quiet_steps.load(Ordering::SeqCst),
                takes.core.load(Ordering::SeqCst),
            )
        };
        let before = read();
        declares_backed_up(&sim, &router, 1, UNITS);
        sim.reads_until(&engine, "CONTROL: every declaration", || {
            read().0 - before.0 == UNITS as usize
        });
        let after = read();
        let (units, turns, holds) = (after.1 - before.1, after.2 - before.2, after.3 - before.3);
        assert_eq!(
            units, UNITS as usize,
            "CONTROL: each declaration is a unit of its own"
        );
        assert!(
            turns < UNITS as usize / 2,
            "CONTROL: {turns} turns of the face read the {UNITS} units"
        );
        assert!(
            holds < UNITS as usize / 2,
            "the run's {UNITS} declarations took the session {holds} times in {turns} turns"
        );
        assert_eq!(engine.faces_up(), 1, "the session is free after the run");
    });
}

/// A run of declarations broken by each other thing a link's unit can be leaves the program's calls
/// and the session's own sends the session free: a sample whose callback takes the session, a
/// KeepAlive, and the peer's Close, each read in the take that kept a Declare's hold just before
/// it. Turned red by a hold kept past the Declares (`DirectSink::record`,
/// `EventSink::takes_units`): the callback's call would wait for the lock its own thread holds,
/// which a debug build's ranks refuse.
#[test]
#[cfg(all(feature = "push", feature = "threads", feature = "std"))]
fn a_run_of_declarations_holds_nothing_past_itself() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xd3),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let faces = Arc::new(Mutex::new(Vec::new()));
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let faces = faces.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let up = session.upgrade().map_or(0, |engine| engine.faces_up());
                        faces.lock().unwrap().push(up);
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        sim.rest(&engine);
        declares_backed_up(&sim, &router, 1, 3);
        router.send(Command::Push("demo/in", b"one"));
        sim.turn();
        declares_backed_up(&sim, &router, 4, 3);
        // A declaration, a push, a KeepAlive and a push on what was declared.
        router.send(Command::DeclarePushKeepAlivePush(
            9, "demo/in", b"two", b"three",
        ));
        sim.turn();
        declares_backed_up(&sim, &router, 7, 3);
        router.send(Command::Close);
        sim.turn();
        sim.reads_until(&engine, "the peer's close", || engine.faces_up() == 0);
        assert_eq!(
            *faces.lock().unwrap(),
            [1, 1, 1],
            "each sample's callback asked the session, which was free"
        );
    });
}

/// The records of one frame are read in one take of the link's input, each handed out as it is
/// read: the read steps the link itself. Turned red by a read that stops the walk of a frame at
/// each record and reads the rest of it again at a later take.
#[test]
#[cfg(feature = "push")]
fn a_frame_of_n_records_is_read_in_one_take() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let got = got.clone();
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        got.lock().unwrap().push(sample.payload.to_vec());
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        sim.rest(&engine);
        let reads = engine.takes.pump_reads.load(Ordering::SeqCst);
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "the batch", || {
            got.lock().unwrap().len() >= usize::from(COUNT)
        });
        assert_eq!(
            *got.lock().unwrap(),
            (0..COUNT).map(|index| vec![index]).collect::<Vec<_>>(),
            "CONTROL: each record of the frame was handed out once, in order"
        );
        assert_eq!(
            engine.takes.pump_reads.load(Ordering::SeqCst) - reads,
            1,
            "the frame was read in more than one take"
        );
    });
}

/// A callback that undeclares its own subscriber from inside the read's step tells the router the
/// retraction once: the session's record of the link holds the link's send place, which the step
/// does not hold. Turned red by a step that holds the send place (the retraction's hold finds it
/// held: a debug build fails, a release build owes it and sends no retraction), or by a retraction
/// told twice.
#[test]
#[cfg(feature = "push")]
fn an_undeclaration_inside_the_reads_step_is_told_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let own: Arc<Mutex<Option<wz_capi_port::EntityRow>>> = Arc::default();
        let session = EngineHold::downgrade(&engine);
        let declares_before = router.seen(|s| s.declares);
        let id = engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let own = own.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let id = own.lock().unwrap().take();
                        if let (Some(id), Some(engine)) = (id, session.upgrade()) {
                            engine.undeclare_entity(id);
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber")
            .id;
        *own.lock().unwrap() = Some(id);
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        let declared = router
            .seen(|s| s.subscribers.last().copied())
            .expect("the router was told the subscriber's id");
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "the retraction", || {
            router.seen(|s| !s.undeclared_subscribers.is_empty())
        });
        // Whatever was still coming has come once the session rests.
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.undeclared_subscribers.clone()),
            [declared],
            "the retraction made inside the read's step was told once"
        );
    });
}

/// A redeclare a callback asks for from inside the read's step tells the router the subscriber
/// again: the replay's lap holds the link's send place, which the step does not hold, and nothing
/// is left owed for a later read. Turned red by a lap handed no wire inside the step
/// (`Session::live_on_link`), which tells nothing, or by a redeclare that counts no face.
#[test]
#[cfg(feature = "push")]
fn a_redeclare_inside_the_reads_step_is_told() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let session = EngineHold::downgrade(&engine);
        let handed = Arc::new(AtomicUsize::new(0));
        let told: Arc<Mutex<Option<Result<usize, wz_capi_port::RedeclareRefusal>>>> =
            Arc::default();
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let (handed, told) = (handed.clone(), told.clone());
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        let first = handed.fetch_add(1, Ordering::SeqCst) == 0;
                        if let (true, Some(engine)) = (first, session.upgrade()) {
                            *told.lock().unwrap() =
                                Some(wz_capi_port::SessionApi::redeclare(&*engine));
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        let declared = router.seen(|s| s.subscribers.clone());
        assert_eq!(declared.len(), 1, "CONTROL: the subscriber was told once");
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "the subscriber told again", || {
            router.seen(|s| s.subscribers.len()) > declared.len()
        });
        assert_eq!(
            *told.lock().unwrap(),
            Some(Ok(1)),
            "the redeclare inside the step counted the one face"
        );
        assert_eq!(
            router.seen(|s| s.subscribers.last().copied()),
            declared.last().copied(),
            "the replay told the same subscriber again"
        );
    });
}

/// Where the dial role's face is the only face, an operation reaches it through the wire its hold
/// of that face's place holds, and not by a try. Turned red by a hold that hands the operation no
/// wire (`DialHeld::parts`). A build that takes more faces, or that keeps every value under the
/// session's lock (`wz_one_lock`), holds none (its twin is
/// `an_operation_holds_no_face_place_where_the_faces_share_the_sessions_lock`).
#[cfg(not(any(wz_one_send_place, wz_one_lock, wz_face_places)))]
#[test]
fn an_operation_reaches_each_face_through_the_wire_it_holds() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert_eq!(
            engine.faces_reached_by_an_operation(),
            (1, 0),
            "the one face that is up is the dial role's, reached through the held wire"
        );
    });
}

/// Where the dial role's face is the only face, its place is held inside an operation, so a send
/// to it under the session's lock is made through a held wire and never finds the place another
/// holder has. Turned red by a hold of the dial role's face that takes no place
/// (`Session::hold_dial`) or keeps it past the operation (`DialHeld`'s drop). A build that
/// takes more faces, or that keeps every value under the session's lock (`wz_one_lock`), holds
/// none (its twin is `an_operation_holds_no_face_place_where_the_faces_share_the_sessions_lock`).
#[cfg(not(any(wz_one_send_place, wz_one_lock, wz_face_places)))]
#[test]
fn an_operation_holds_the_place_of_every_face_with_a_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert_eq!(
            engine.places_held_by_an_operation(),
            (1, 0),
            "the dial role's place, which holds the link, is held by the operation"
        );
        assert!(
            engine.send_place_is_free(),
            "the operation let go of the place it held"
        );
    });
}

/// Where the build takes more faces than the dial role's, whether they share the session's lock
/// as their one send place (`wz_one_send_place`: a build of one thread without
/// `face-send-places`, as the zenoh-pico preset's peer) or each keeps its own (`wz_face_places`:
/// tried one at a time on one thread, or decided into a plan), or where the session's lock keeps
/// every value a link is lent (`wz_one_lock`), an operation holds no face's place: the dial
/// role's face, which holds the session's one link, is reached by a try of its place, which is
/// free inside the operation and after it. Twin of
/// `an_operation_reaches_each_face_through_the_wire_it_holds` and
/// `an_operation_holds_the_place_of_every_face_with_a_link`. Turned red by an operation of that
/// form that holds a face's place before the session's lock (`Session::live_on_link` or
/// `Session::begin_plan` taking the dial role's or every face's), which a send then reaches
/// through its held wire and a try finds held, or by a `FaceTx::held_wire` of that form that
/// answers a held wire.
#[cfg(any(wz_one_send_place, wz_one_lock, wz_face_places))]
#[test]
fn an_operation_holds_no_face_place_where_the_faces_share_the_sessions_lock() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert_eq!(
            engine.faces_reached_by_an_operation(),
            (0, 1),
            "the one face that is up is reached by a try of its place, through no held wire"
        );
        assert_eq!(
            engine.places_held_by_an_operation(),
            (0, 1),
            "the dial role's place, which holds the link, is free inside the operation"
        );
        assert!(
            engine.send_place_is_free(),
            "and free after it, as no operation took it"
        );
    });
}

/// An operation on a closed session runs nothing, and leaves the dial role's send place free:
/// the hold of the place taken before the session is found closed is let go of with it, and
/// where the faces share the session's lock as their one send place no place is taken. Turned
/// red by a hold that runs the operation on a closed session (`Session::hold_dial` without
/// `Session::live`), or that keeps the place it took.
#[test]
fn an_operation_on_a_closed_session_runs_nothing_and_holds_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert!(
            engine.an_operation_runs(),
            "CONTROL: an open session runs it"
        );
        SessionDrive::close(&*engine);
        assert!(!engine.an_operation_runs(), "the closed session ran it");
        assert!(
            engine.send_place_is_free(),
            "the place taken before the session was found closed is let go of"
        );
    });
}

/// A publish's walk of the faces hands one leg to each face whose place holds a link, each leg
/// reaching its own face alone: the session open on the dial role's face, and joined to no group,
/// is handed one leg, which reaches that face, in every build; where the faces share the
/// session's lock as their one send place, that one leg is every face's. Turned red by a walk that
/// skips the dial role's row (`PumpRows::iter`), or a leg that reaches no face (where each face's
/// leg is sent apart, a take that finds no face up, `Session::faces_reached`).
#[test]
#[cfg(feature = "push")]
fn a_publish_hands_each_face_a_leg_of_its_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        #[cfg(wz_face_places)]
        let tried = engine.takes.place_tries.load(Ordering::Relaxed);
        assert_eq!(
            engine.legs_of_a_publish(),
            (1, 1),
            "one leg, for the dial role's face, which reaches that face"
        );
        // The face that is up is not at rest, and its place is tried for its leg.
        #[cfg(wz_face_places)]
        assert_eq!(engine.takes.place_tries.load(Ordering::Relaxed), tried + 1);
    });
}

/// A publish whose take came before its face's link was lost is handed no leg on the link dialled
/// again, though a take after that link came up found the face up: the new link's replay tells its
/// peer what the session holds, and a publish decided before the link was placed is not one of
/// it, nor is its key named on that link. The new link's peer is another node, which subscribes to
/// nothing. Where each face's leg is sent apart, and where every face shares the session's send
/// lock and a put's passes after its take walk the faces it read. The CONTROL is the take after
/// the link came up, whose walk hands the face its leg. Turned red by a walk that reads a face as
/// up for any take at or before the last that found it up, a take made before its link was
/// placed among them (`DirectFace::up_from_take`), or by a pass that sends the faces of its take
/// by their places alone (`Session::legs_after_take`).
#[cfg(all(wz_reached_faces, any(wz_face_places, wz_send_lock)))]
#[test]
fn a_publish_taken_before_its_faces_link_was_dialled_again_is_handed_no_leg_on_it() {
    use wz_session_core::link_life::LinkPhase;
    use wz_session_core::link_restriction::LinkRestriction;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let before = engine.faces_reached_on(LinkRestriction::Any);
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the face's link to be lost", || {
            engine.dial_phase() != Some(LinkPhase::Up)
        });
        // Another node at the same address, which subscribes to nothing.
        let _router = sim.stand_in_as(STAND_IN_AT, 0xd1, CatchAll::None);
        sim.steps_with_time(&engine, 10, "the link to be dialled again", || {
            engine.dial_phase() == Some(LinkPhase::Up)
        });
        let after = engine.faces_reached_on(LinkRestriction::Any);
        assert_eq!(
            engine.legs_of_take(&after),
            1,
            "CONTROL: the take after the link came up reached the face"
        );
        assert_eq!(
            engine.legs_of_take(&before),
            0,
            "the take before the link was lost reached a link the face no longer holds"
        );
    });
}

/// A walk of a take's faces reads the faces its set names and no other row: a set of no place
/// hands no leg and tries no face's place, and a set that stands for every face, which names no
/// place by its bits, hands the face that is up its leg; a pass offered again to faces hands a leg
/// only to those the take's set names too. The CONTROL is the take on every link, whose set names
/// that face. Turned red by a walk of the set's bits that walks nothing for a set of every face,
/// by one that tries a place the set does not name, or by a pass again that does not ask the
/// take's set of the place it offers (`Session::walk_face_legs`).
#[cfg(all(wz_reached_faces, wz_face_places))]
#[test]
fn a_walk_of_a_takes_faces_reads_the_faces_its_set_names() {
    use wz_session_core::link_restriction::LinkRestriction;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let reached = engine.faces_reached_on(LinkRestriction::Any);
        assert_eq!(
            engine.legs_of_take(&reached),
            1,
            "CONTROL: seed {seed:#x}: the take on every link reached the dial role's face"
        );
        let tried = engine.takes.place_tries.load(Ordering::Relaxed);
        let none = crate::arena::DroppedOn::none(reached.as_of());
        assert_eq!(
            engine.legs_of_take(&none),
            0,
            "seed {seed:#x}: a set of no place hands no leg"
        );
        assert_eq!(
            engine.takes.place_tries.load(Ordering::Relaxed),
            tried,
            "seed {seed:#x}: a set of no place tries no face's place"
        );
        let mut every = crate::arena::DroppedOn::none(reached.as_of());
        every.insert(usize::MAX);
        assert!(
            every.is_every(),
            "seed {seed:#x}: a place past the words is every face"
        );
        assert_eq!(
            engine.legs_of_take(&every),
            1,
            "seed {seed:#x}: a set of every face hands the face that is up its leg"
        );
        assert_eq!(
            engine.legs_of_pass(&reached, Some(&every)),
            1,
            "CONTROL: seed {seed:#x}: a pass again over a face the take's set names hands its leg"
        );
        assert_eq!(
            engine.legs_of_pass(&none, Some(&reached)),
            0,
            "seed {seed:#x}: a pass again over a face the take's set does not name hands no leg"
        );
        assert_eq!(
            engine.legs_of_pass(&none, Some(&every)),
            0,
            "seed {seed:#x}: a pass again over every face hands none the take's set does not name"
        );
    });
}

/// A callback of a record the read's step hands out finds the link's send place free: the step
/// holds the link's receive part alone, so a send made there, or by another thread meanwhile,
/// waits for no step and no callback. Turned red by a step that holds the send place while it
/// hands records out (`Session::walk` lending the place): the try finds it held.
#[test]
#[cfg(feature = "push")]
fn a_callback_inside_the_reads_step_finds_the_send_place_free() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let session = EngineHold::downgrade(&engine);
        let found: Arc<Mutex<Vec<bool>>> = Arc::default();
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let found = found.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if let Some(engine) = session.upgrade() {
                            found.lock().unwrap().push(engine.send_place_is_free());
                        }
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        router.send(Command::PushBatch("demo/in", COUNT));
        sim.reads_until(&engine, "a sample handed out", || {
            !found.lock().unwrap().is_empty()
        });
        let found = found.lock().unwrap().clone();
        assert!(
            found.iter().all(|free| *free),
            "every callback found the send place free: {found:?}"
        );
    });
}

/// A read reaches every face of the session's table once, after one wait: the dial role's (unless
/// it rests beside another, `FaceMarks::rests` of its row), and each past it whose row holds a face, and no
/// row that holds none, where its wait is none for input a link holds; each turned whole, or stepped with no look where nothing of its life
/// came (`Session::row_turn`). A client that took no face turns its dial role's face alone, whatever rows
/// its table keeps for faces to come. Turned red by a read that turns a face twice, a row no face
/// holds, or no face at all, as a dial role's row whose mark is not held for the table's life
/// would (`DirectFace::init_at`, `Session::pump` over `Session::turned`).
#[test]
fn a_read_turns_every_face_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        let (rows, faces) = engine.direct_faces();
        assert_eq!(
            faces, 1,
            "the dial role's face is the one face of the table"
        );
        assert!(
            rows >= faces,
            "CONTROL: the table keeps a row for each face it turns"
        );
        // A face is reached by a whole turn or by a step with no look.
        let reached = || {
            engine.takes.face_turns.load(Ordering::SeqCst)
                + engine.takes.quiet_steps.load(Ordering::SeqCst)
        };
        let before = reached();
        // A read that found nothing ends at its wait, so this one finds input held.
        engine.takes.input_held.store(true, Ordering::SeqCst);
        let _ = SessionDrive::read(&*engine, false);
        engine.takes.input_held.store(false, Ordering::SeqCst);
        assert_eq!(reached() - before, faces, "one turn of each face");
    });
}

/// A program's step whose wait found nothing, with nothing owed and nothing due, ends there: it
/// walks no row, takes no read slot and serves no turn of the session's own. CONTROL: the same
/// step with input held walks the rows. Turned red by a pass that turns its rows whatever its wait
/// found (`Session::pump_wait` without its idle end).
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_step_that_found_nothing_ends_at_its_wait() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        let stepped = || {
            let reached = || {
                let takes = &engine.takes;
                [
                    &takes.face_passes,
                    &takes.read_slot_takes,
                    &takes.session_turns,
                ]
                .map(|count| count.load(Ordering::SeqCst))
            };
            let before = reached();
            SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
            let after = reached();
            [0, 1, 2].map(|at| after[at] - before[at])
        };
        assert_eq!(stepped(), [0; 3], "a step of nothing (seed {seed:#x})");
        engine.takes.input_held.store(true, Ordering::SeqCst);
        let [walked, taken, _] = stepped();
        engine.takes.input_held.store(false, Ordering::SeqCst);
        assert!(
            walked > 0 && taken > 0,
            "CONTROL: a step of input held walks the rows (seed {seed:#x})"
        );
    });
}

/// A read that found nothing answers by the flow of a link it did not step: one of datagrams apart
/// from one of a stream, whether its wait ended it or, told to wait for nothing, it ended before
/// one. A read that answers no flow takes no row's slot to learn it. Turned red by
/// `Session::read_took` answering what the read's steps alone came to, or by a flow asked in every
/// read (`Session::pump`).
#[cfg(all(not(feature = "threads"), any(feature = "listen", feature = "group")))]
#[test]
fn a_read_that_found_nothing_answers_by_its_links_flow() {
    use crate::ReadTook;
    each_seed(|seed| {
        for idle_wait_ms in [100, 0] {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config().with(|config| CoopConfig {
                idle_wait_ms,
                ..config
            }));
            sim.rest(&engine);
            assert_eq!(
                engine.read_took(false).ok(),
                Some(ReadTook::NoDatagram),
                "a link of datagrams, read for {idle_wait_ms} ms (seed {seed:#x})"
            );
            let taken = engine.takes.read_slot_takes.load(Ordering::SeqCst);
            SessionDrive::read(&*engine, false).expect("the session stands");
            assert_eq!(
                engine.takes.read_slot_takes.load(Ordering::SeqCst),
                taken,
                "a read that answers no flow, of {idle_wait_ms} ms (seed {seed:#x})"
            );
        }
        #[cfg(any(feature = "push", feature = "listen"))]
        {
            let sim = Sim::new(seed);
            let _router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
            let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
            sim.rest(&engine);
            assert_eq!(
                engine.read_took(false).ok(),
                Some(ReadTook::Nothing),
                "CONTROL: a link of a stream (seed {seed:#x})"
            );
        }
    });
}

/// A link that owes its stack a write has its row turned by each step, whatever the step's wait
/// finds: the room withheld, the wait finds nothing, and the write goes out once there is room.
/// CONTROL: before the put a step reached no row. Turned red by a pass that ends at its wait with a
/// write owed (`Session::face_entries` leaving `SiteFacts::owes_write` out).
#[cfg(all(
    feature = "threads",
    feature = "push",
    feature = "listen",
    wz_runtime_link_owes
))]
#[test]
fn a_step_turns_the_row_of_a_link_that_owes_a_write() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&engine);
        let walked = || {
            let before = engine.takes.face_passes.load(Ordering::SeqCst);
            SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
            engine.takes.face_passes.load(Ordering::SeqCst) - before
        };
        assert_eq!(walked(), 0, "CONTROL: a step of nothing (seed {seed:#x})");
        sim.withhold_room(STAND_IN_AT);
        engine
            .publish_on_wire_all(
                "demo/owed",
                &WireKey::literal(),
                b"w",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_express(true),
            )
            .expect("a put the link takes to owe");
        assert!(
            walked() > 0,
            "the first step after the put (seed {seed:#x})"
        );
        assert!(engine.owes_write(), "CONTROL: the write is owed");
        assert!(walked() > 0, "a step with the write owed (seed {seed:#x})");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert!(!engine.owes_write(), "the write went out (seed {seed:#x})");
        assert!(
            router.seen(|s| s.samples.iter().any(|(key, _)| key == "demo/owed")),
            "and the stand-in heard it (seed {seed:#x})"
        );
    });
}

/// A link that waits for another link's receive buffer, one that waits in a loop of its own, whose
/// input ends no wait of the read's ("no entry"), and one asked to end have their rows turned by
/// the next step though its wait finds nothing: no input of the link's own ends that wait, so a
/// step that ended there would leave the message, or the close, until other input came. CONTROL:
/// before any is owed a step reaches no row. Turned red by a pass
/// that ends at its wait with one of them owed (`Session::face_entries` owing nothing to a row whose
/// link waits for a buffer, `Session::seat_wait` quiet where a face's half of the wait is a look, or
/// `Session::look_unwaited` without `Debts::link_over`).
#[cfg(any(feature = "listen", feature = "group"))]
#[test]
fn a_step_turns_the_row_of_a_link_owed_what_no_entry_brings() {
    each_seed(|seed| {
        for owed in ["a buffer", "no entry", "the end"] {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            sim.rest(&engine);
            let walked = || {
                let before = engine.takes.face_passes.load(Ordering::SeqCst);
                // A step that ends the session's one link may answer that it did.
                let _ = SessionDrive::step_once(&*engine, 0);
                engine.takes.face_passes.load(Ordering::SeqCst) - before
            };
            assert_eq!(walked(), 0, "CONTROL: a step of nothing (seed {seed:#x})");
            match owed {
                "a buffer" => engine.dial_waits_for_buffer(),
                "no entry" => engine.dial_gives_no_entry(),
                _ => engine.end_dial_unwoken(),
            }
            assert!(
                walked() > 0,
                "the step turns the row owed {owed} (seed {seed:#x})"
            );
        }
    });
}

/// A link that stands and waits in a loop of its own has its row turned by each step, and what its
/// peer sends is handed out: such a link names no handle a wait could find ready, so a step that
/// ended at its wait would leave the message until other input came. CONTROL: before its link waits
/// so a step reaches no row. Turned red by a pass that ends at its wait with such a link standing
/// (`Session::seat_wait` quiet where a face's half of the wait is a look).
#[cfg(all(feature = "push", any(feature = "listen", feature = "group")))]
#[test]
fn a_step_reads_a_link_that_waits_in_a_loop_of_its_own() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let heard = Arc::new(AtomicUsize::new(0));
        let declares_before = router.seen(|s| s.declares);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let heard = heard.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        heard.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("the session declares the subscriber");
        sim.reads_until(&engine, "the router to see the subscriber", || {
            router.seen(|s| s.declares) > declares_before
        });
        sim.rest(&engine);
        let walked = || {
            let before = engine.takes.face_passes.load(Ordering::SeqCst);
            SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
            engine.takes.face_passes.load(Ordering::SeqCst) - before
        };
        assert_eq!(walked(), 0, "CONTROL: a step of nothing (seed {seed:#x})");
        engine.dial_gives_no_entry();
        for step in 0..3 {
            assert!(walked() > 0, "step {step} turns its row (seed {seed:#x})");
        }
        router.send(Command::Push("demo/in", b"p"));
        sim.reads_until(&engine, "the sample", || heard.load(Ordering::SeqCst) > 0);
    });
}

/// The walk reads what a face owes off the face it steps as a look by the face's place reads it,
/// with nothing owed and with the face's marks set as owing, and a place past the table's rows,
/// which holds no face, owes nothing. CONTROL: a face marked as owing is read so, so the reads that
/// agree are not two that answer nothing. Turned red by a read off the face that asks another mark
/// than the look by its place (`owed::OwesMark::owes`, `DirectFace::owes_told`), or one that misses
/// the Finals the queries' rows keep, or by a put's leg that reads another mark off the face its
/// walk holds than the look by the face's place (`FaceTx::owes_first`).
#[cfg(any(wz_owes_answers, not(wz_told_at_once)))]
#[test]
fn the_walk_reads_what_a_face_owes_as_a_look_by_its_place_does() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        let (asked, agreed, past_owes) = engine.face_reads_agree();
        assert!(asked >= 4, "CONTROL: each read was asked (seed {seed:#x})");
        assert_eq!(agreed, asked, "every read agreed (seed {seed:#x})");
        assert!(
            !past_owes,
            "a place past the rows owes nothing (seed {seed:#x})"
        );
    });
}

/// A debt of the declarations noted right after the face's word was taken, as its read takes
/// it, sets the face's bit again and wakes its read once, and the note after the tables owe the
/// face nothing clears the bit. CONTROL: the face the tables are made to owe is noted as owing.
/// Turned red by a note that wakes a read for a bit it finds set (`OwesMark::tell_told`
/// answering a set bit as new), by one that leaves a debt made past a take unset, or by a note
/// that never clears the bit of a face owed nothing (`Session::note_owing` setting alone).
#[cfg(not(wz_told_at_once))]
#[test]
fn a_debt_noted_past_the_reads_take_wakes_the_read_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        let (set, woke, cleared) = engine
            .told_noted_after_a_take()
            .expect("a face is turned on a live session");
        assert!(set, "CONTROL: the face is noted as owing (seed {seed:#x})");
        assert_eq!(woke, 1, "its read is woken once (seed {seed:#x})");
        assert!(cleared, "a face owed nothing is noted so (seed {seed:#x})");
    });
}

/// A client reads its one face through a table of one row: the read slots' table holds the dial
/// role's row alone, and each read turns that row once, through the one turn body every build
/// turns a face through, whole or as a step with no look. Turned red by a client read that turns
/// its face in a body of its own (a turn the body's counts do not see), by a read that turns the
/// row twice, or by a client table of more than one row.
#[cfg(not(any(feature = "listen", feature = "group")))]
#[test]
fn a_client_reads_its_one_face_through_a_table_of_one_row() {
    const {
        assert!(
            !crate::arena::TAKES_FACES,
            "CONTROL: the build takes no face beside its dial role's"
        )
    };

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        assert_eq!(
            engine.direct_faces(),
            (1, 1),
            "one row, the dial role's, turned by every read"
        );
        let reached = || {
            engine.takes.face_turns.load(Ordering::SeqCst)
                + engine.takes.quiet_steps.load(Ordering::SeqCst)
        };
        for read in 1..=3 {
            let before = reached();
            let _ = SessionDrive::read(&*engine, false);
            assert_eq!(reached() - before, 1, "read {read} turns row 0 once");
        }
    });
}

/// A client's read steps its one face with no look at the face's life while nothing of the life
/// came (no step moved the link, its entry not due, its end not asked, its open over), the clock
/// standing still, and looks at it once its entry is armed. CONTROL: the open is over, so the look
/// it owed is not what the quiet reads skip. Turned red by a client's turn that looks at its face
/// before every step (`Session::row_turn`'s `looks`), or one that does not look at a face whose
/// entry came.
#[cfg(not(any(feature = "listen", feature = "group")))]
#[test]
fn a_clients_read_looks_at_its_face_only_where_an_event_of_its_life_came() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        assert!(
            engine.opened_its_dial_role(),
            "CONTROL: the open is over (seed {seed:#x})"
        );
        // A read after the rest arms the life past the clock that stands still.
        let _ = SessionDrive::read(&*engine, false);
        let counts = || {
            (
                engine.takes.face_turns.load(Ordering::SeqCst)
                    + engine.takes.walk_looks.load(Ordering::SeqCst),
                engine.takes.quiet_steps.load(Ordering::SeqCst),
            )
        };
        for read in 1..=3 {
            let (looks, quiet) = counts();
            let _ = SessionDrive::read(&*engine, false);
            let (looked, stepped) = counts();
            assert_eq!(looked - looks, 0, "read {read} looked (seed {seed:#x})");
            assert_eq!(
                stepped - quiet,
                1,
                "read {read} stepped once (seed {seed:#x})"
            );
        }
        engine.arm_the_dial_roles_life();
        let (looks, _) = counts();
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(
            counts().0 - looks,
            1,
            "the read after the entry was armed looked once (seed {seed:#x})"
        );
    });
}

/// A client's bookkeeping, owed whatever the time (`Ledger::owe`), is served by its read's own
/// entry with no look at the face's life: the reads that come to it step the face, each with no
/// look. CONTROL: the bookkeeping ran, which nothing owed before. Turned red by a client whose
/// bookkeeping is a look's (`Session::look` asking the ledger), which looks at the face at every
/// read the ledger is owed.
#[cfg(not(any(feature = "listen", feature = "group")))]
#[test]
fn a_clients_bookkeeping_is_its_reads_own_entry_with_no_look() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.reads_until(&engine, "the declarations to be told", || {
            engine.declarations_synced()
        });
        sim.rest(&engine);
        let _ = SessionDrive::read(&*engine, false);
        let looks = || {
            engine.takes.face_turns.load(Ordering::SeqCst)
                + engine.takes.walk_looks.load(Ordering::SeqCst)
        };
        let (services, before) = (engine.services(), looks());
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(engine.services(), services, "CONTROL: nothing is owed yet");
        engine.owe_bookkeeping();
        sim.reads_until(&engine, "CONTROL: the bookkeeping owed", || {
            engine.services() > services
        });
        assert_eq!(
            looks() - before,
            0,
            "a read looked at the face to serve the bookkeeping (seed {seed:#x})"
        );
    });
}

/// Each of a client's reads waits on its one link in the reader's rows, cleared as each wait
/// begins, its link told nothing of it. Turned red by a client's read that makes no wait on the
/// link (`Session::one_face_wait`), or rows the next read finds full of the last wait's entries,
/// which leave the link's out.
#[cfg(not(any(feature = "listen", feature = "group")))]
#[test]
fn each_of_a_clients_reads_waits_on_its_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        for read in 1..=3 {
            let before = engine.takes.polls.load(Ordering::SeqCst);
            assert!(SessionDrive::read(&*engine, false).is_ok());
            assert_eq!(
                engine.takes.polls.load(Ordering::SeqCst) - before,
                1,
                "read {read} waits once on the link"
            );
        }
    });
}

/// The faces' table lies where the build's bound puts it: inline in the engine's place where the
/// session has no place past the dial role's (neither `listen` nor `group`), its one row the
/// dial role's, so a reach of that row is a constant offset of the engine; lent from the session's
/// arena elsewhere, the dial role's row the first of the table, so the engine holds no face of its
/// own. Turned red by a table of one row lent from the arena (`FaceSlots`), by a build of groups
/// without `listen` that keeps its one row inline, or by a build that keeps the dial role's row in
/// the engine beside the rows past it (`direct::with_dial_row` leaving the table's first row
/// unmade).
#[test]
fn the_dial_roles_row_lies_where_the_faces_table_does() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let (rows, turned) = engine.direct_faces();
        assert!(
            rows >= 1 && turned >= 1,
            "CONTROL: the table holds the dial role's row, which a read turns"
        );
        assert_eq!(
            engine.dial_row_lies_in_the_engine(),
            !crate::arena::TAKES_FACES,
            "the dial role's row lies inline exactly where the session has no place past it"
        );
    });
}

/// Whether a read steps a face with no look at its life, which it looks at only where its life's
/// entry comes (`direct::Session::row_turn`): a build that takes faces. Elsewhere each read looks
/// at the face it turns.
const STEPS_WITH_NO_LOOK: bool = cfg!(any(feature = "listen", feature = "group"));

/// A read takes the read slot of the face it turns once, in the reader's seat: across its wait
/// where its table is the dial role's one row and no group is joined, and for the face's turn
/// elsewhere, no read on another thread ever holding it. Turned red by a read that takes the slot
/// before its wait and again for its turn (two takes a read), as a read did while another could
/// read beside it.
#[test]
fn a_read_holds_its_slot_across_its_wait_exactly_where_one_row_is_read() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.rest(&engine);
        assert_eq!(
            engine.direct_faces().1,
            1,
            "CONTROL: the dial role's face is the one face a read turns"
        );
        // A read that found nothing ends at its wait, so these find input held.
        engine.takes.input_held.store(true, Ordering::SeqCst);
        for read in 1..=3 {
            let before = engine.takes.read_slot_takes.load(Ordering::SeqCst);
            let _ = SessionDrive::read(&*engine, false);
            assert_eq!(
                engine.takes.read_slot_takes.load(Ordering::SeqCst) - before,
                1,
                "read {read} takes the slot once"
            );
        }
        engine.takes.input_held.store(false, Ordering::SeqCst);
    });
}

/// A wait gathered while the session's link owes its stream a write asks the stream for room too,
/// and only while it does: once the rest is written, the reads wait for input alone, so a session
/// at rest after a full stream sleeps. The CONTROLs are the write owed across the reads that
/// gather such a wait, and the waits gathered after it. Turned red by a face's entry
/// that asks for room whatever its link owes (`look_of` answering `OwesWrite` past the write),
/// whose every wait the stream's room ends at once. A link that keeps no rest owes none: its put is
/// refused, and no wait after it asks for room.
#[cfg(all(feature = "push", any(feature = "listen", feature = "group")))]
#[test]
fn a_wait_for_room_is_not_asked_past_the_write_owed() {
    const READS: usize = 4;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        // Express, so the put goes to the link at once rather than waiting in a batch.
        let put = engine.publish_on_wire_all(
            "demo/owed",
            &WireKey::literal(),
            b"w",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_express(true),
        );
        assert_eq!(
            (put.is_ok(), engine.owes_write()),
            (cfg!(wz_runtime_link_owes), cfg!(wz_runtime_link_owes)),
            "CONTROL: the link takes the put to owe where it keeps a rest"
        );
        for _ in 0..READS {
            let _ = SessionDrive::read(&*engine, false);
        }
        assert_eq!(
            engine.owes_write(),
            cfg!(wz_runtime_link_owes),
            "CONTROL: the stream took no byte of the put"
        );
        sim.give_room(STAND_IN_AT);
        sim.reads_until(&engine, "the rest of the put written", || {
            !engine.owes_write()
        });
        let (gathers, room) = (
            engine.takes.pass_gathers.load(Ordering::SeqCst),
            engine.takes.room_asking_waits.load(Ordering::SeqCst),
        );
        for _ in 0..READS {
            let _ = SessionDrive::read(&*engine, false);
        }
        assert!(
            engine.takes.pass_gathers.load(Ordering::SeqCst) > gathers,
            "CONTROL: a read gathered a wait"
        );
        assert_eq!(
            engine.takes.room_asking_waits.load(Ordering::SeqCst),
            room,
            "a wait asked for room the link no longer owes"
        );
    });
}

/// A put made beside the session's waiting read that leaves its link owing bytes ends that wait, so
/// the read writes them as soon as the stream takes them: the wait was made for input alone, the
/// link owing nothing then, and the stream's room ends it at no time. The room is given inside the
/// wait, so the clock stands still from the put to the write. CONTROL: the put's bytes owed as it
/// returns. Turned red by a write left owed that wakes no reader (`FaceSite::tell_written`), whose
/// rest goes out once the wait spent its bound. A link that keeps no rest leaves a read none to
/// write.
#[cfg(all(
    feature = "push",
    wz_runtime_link_owes,
    all(feature = "threads", any(feature = "listen", feature = "group"))
))]
#[test]
fn a_put_that_leaves_bytes_owed_ends_the_wait_beside_it() {
    use std::rc::Rc;

    use wz_runtime_coop::time::ClockSource;

    const READS: usize = 64;

    each_seed(|seed| {
        let sim = Rc::new(Sim::new(seed));
        let _router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        sim.spend_idle_waits();
        let put_us = Arc::new(Mutex::new(None));
        let (putting, world, at) = (engine.clone(), Rc::clone(&sim), Arc::clone(&put_us));
        sim.beside_idle_wait(
            || true,
            move || {
                // Express, so the put goes to the link at once rather than waiting in a batch.
                putting
                    .publish_on_wire_all(
                        "demo/owed",
                        &WireKey::literal(),
                        b"w",
                        &PublishOptions::put()
                            .with_locality(Locality::Remote)
                            .with_express(true),
                    )
                    .expect("a put the link takes to owe");
                assert!(putting.owes_write(), "CONTROL: no byte of the put taken");
                world.give_room(STAND_IN_AT);
                *at.lock().unwrap() = Some(world.clock().now_us());
            },
        );
        let mut reads = 0;
        while put_us.lock().unwrap().is_none() || engine.owes_write() {
            assert!(reads < READS, "the put made in a wait and its rest written");
            let _ = SessionDrive::read(&*engine, false);
            reads += 1;
        }
        assert_eq!(
            Some(sim.clock().now_us()),
            *put_us.lock().unwrap(),
            "the rest of the put waited for the read's bound"
        );
    });
}

/// What a peer sends while a send of the program is inside its write of the peer's link is handed
/// on by the reads made meanwhile, at once each: the read leaves its own write to the send, which
/// holds the face's place, and waits on the link's input. The write is the one a put makes, and
/// the reads are made inside it, as another thread's are. CONTROL: a read found the send's hold,
/// and a read made there with nothing to take waits out its bound, though the link has room: it
/// does not turn on that room without end. Turned red by a wait that leaves out the input of a
/// link whose reader waits for its place (`ReadFacts::waits_for_place` read as a wait for a
/// buffer), which hands on the second message once a read's bound is spent. The dial role's face
/// alone has no such read: its put writes under the session's lock, which the read waits for.
#[cfg(all(
    wz_place_waits,
    not(wz_dial_alone),
    wz_runtime_link_owes,
    feature = "push"
))]
#[test]
fn what_a_peer_sends_while_a_send_writes_its_link_is_read_at_once() {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use wz_runtime_coop::time::ClockSource;

    /// More reads than the world needs to carry one message across.
    const READS: usize = 64;
    /// The reads made with nothing to take.
    const IDLE: usize = 4;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        let heard = Arc::new(AtomicUsize::new(0));
        let hears = Arc::clone(&heard);
        engine
            .declare_entity_on_wire(
                "demo/in",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Remote,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        hears.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.rest(&engine);
        sim.spend_idle_waits();
        let taken = Rc::new(RefCell::new(Vec::new()));
        let (held, idle_us) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
        {
            let (engine, clock) = (engine.clone(), sim.clock());
            let (taken, held, idle_us) = (taken.clone(), held.clone(), idle_us.clone());
            let mut router = Some(router);
            sim.beside_stream_writes(move || {
                let Some(router) = router.take() else {
                    return;
                };
                let read = || {
                    let _ = SessionDrive::read(&*engine, false);
                };
                for n in 1..=2 {
                    router.send(Command::Push("demo/in", b"v"));
                    super::sim::turn_beside();
                    let sent_us = clock.now_us();
                    let mut reads = 0;
                    while heard.load(Ordering::SeqCst) < n && reads < READS {
                        read();
                        reads += 1;
                    }
                    taken
                        .borrow_mut()
                        .push((heard.load(Ordering::SeqCst), clock.now_us() - sent_us));
                }
                held.set(engine.face_waits_for_place(0));
                let quiet_us = clock.now_us();
                for _ in 0..IDLE {
                    read();
                }
                idle_us.set(clock.now_us() - quiet_us);
            });
        }
        // Express, so the put is written by its own call.
        engine
            .publish_on_wire_all(
                "demo/out",
                &WireKey::literal(),
                b"w",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_express(true),
            )
            .expect("the link takes the put");
        sim.stop_beside_stream_writes();
        assert!(
            held.get(),
            "CONTROL: seed {seed:#x}: a read found the send's hold"
        );
        assert_eq!(
            *taken.borrow(),
            [(1, 0), (2, 0)],
            "seed {seed:#x}: what the session heard after each message, and how long after it \
             left, in microseconds"
        );
        assert!(
            idle_us.get() > 0,
            "CONTROL: seed {seed:#x}: a read with nothing to take waits"
        );
    });
}

/// What a read waits for is never past the earliest due of the faces as their rows hold it: each
/// due is an entry of the session's timers (`wz_session_core::session_timers::RowTimers`), written
/// in its row by the holder of the face's slot, which a read's wait reads off the rows it walks,
/// with no row held. The session's link is up, so its pump is due at its keep-alive, never at no
/// time. Turned red by an arm that leaves its entry unwritten (`Session::arm_pump`), a wait that
/// reads a due other than the rows' (`Session::wait_due`, `Session::rows_due_us`), or a step
/// that leaves its pump's due unwritten (`Session::walk`).
#[test]
fn a_read_waits_for_the_due_its_faces_hold() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        for _ in 0..3 {
            let _ = SessionDrive::read(&*engine, false);
            let (waited, held) = engine.faces_due_waited_and_held();
            assert!(
                waited <= held,
                "the due waited for ({waited}) is past a due the rows hold ({held})"
            );
            assert_ne!(held, u64::MAX, "a link that is up is due at its keep-alive");
        }
    });
}

/// A burst of records read on a steady face reads the session's clock only as the reads that hand
/// it out do, at most once for each read's wait, its quiet pass and its look at the one face's
/// life: no reading belongs to a record, whose step arms its face's pump through the timers' bound
/// and reads no clock. A session whose read sends its KeepAlives reads it once more between two
/// records it called the program with, as only the clock tells how long a callback ran; one whose
/// KeepAlives a thread sends beside its read reads none there. Turned red by a step that reads the
/// clock (`Session::walk`), a pass that reads it again for each due it serves, or a look at the
/// KeepAlives made where a thread sends them (`Session::keep_links`). The CONTROLs: every record of
/// the burst is handed out, and the burst holds more records than its reads may read the clock.
#[test]
#[cfg(feature = "push")]
fn a_message_reads_no_clock() {
    const BURST: u8 = 32;
    // A read's wait, its quiet pass and its look at the face's life.
    const READINGS_A_READ: usize = 3;
    // The read sends the KeepAlives, then a thread beside it where the build has one.
    const KEEPERS: &[Option<LeaseBesideRead>] = &[
        None,
        #[cfg(feature = "paced-window")]
        Some(LeaseBesideRead),
    ];
    each_seed(|seed| {
        for beside in KEEPERS {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config().with(|config| CoopConfig {
                lease_beside_read: *beside,
                ..config
            }));
            let got = Arc::new(AtomicUsize::new(0));
            let declares_before = router.seen(|s| s.declares);
            engine
                .declare_entity_on_wire(
                    "demo/in",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                        let got = got.clone();
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            got.fetch_add(1, Ordering::SeqCst);
                        })
                    }),
                )
                .expect("the session declares the subscriber");
            sim.reads_until(&engine, "the router to see the subscriber", || {
                router.seen(|s| s.declares) > declares_before
            });
            sim.rest(&engine);
            let clock_before = engine.clock_reads();
            router.send(Command::PushBatch("demo/in", BURST));
            let reads = sim.reads_until(&engine, "the burst", || {
                got.load(Ordering::SeqCst) >= usize::from(BURST)
            });
            assert_eq!(
                got.load(Ordering::SeqCst),
                usize::from(BURST),
                "CONTROL: every record of the burst was handed out once"
            );
            assert!(
                reads * READINGS_A_READ < usize::from(BURST),
                "CONTROL: {reads} reads for a burst of {BURST} records"
            );
            let clocks = engine.clock_reads() - clock_before;
            let between = if cfg!(wz_keeps_between) && beside.is_none() {
                usize::from(BURST) - 1
            } else {
                0
            };
            assert!(
                clocks <= reads * READINGS_A_READ + between,
                "{clocks} readings of the session's clock for {reads} reads of {BURST} records, \
                 KeepAlives beside the read: {}",
                beside.is_some()
            );
        }
    });
}

/// A read that finds a face's link holding input it already took from its stack waits for
/// nothing and takes nothing of the session for that wait. Where a read looks at each face it
/// turns, the session is taken once, for that look, where a read that waits takes it for the wait
/// too. Where it steps a face with no look (`STEPS_WITH_NO_LOOK`), the read on held input takes
/// nothing of the session at all, where a read that waits takes it once, to put the session's
/// entries among its wait's. A wait keeps them for the next (`SessionWaits::KEPT`), which then takes
/// nothing: so each counted read follows a pass that served the session's links as moved
/// (`Session::reach_links`), after which a wait puts them anew. The CONTROLs are the count of the
/// reads that found input held and the takes of the read that waits. The one-lock form
/// (`wz_one_lock`) takes none either: its links' due words and its own due are the target's
/// atomic word, read with nothing held. Turned red
/// by a wait that takes the session's lock before it reads the faces' facts
/// (`Session::seat_wait`).
#[test]
fn a_read_on_held_input_takes_nothing_of_the_session_for_its_wait() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.reads_until(&engine, "the declarations to be told", || {
            engine.declarations_synced()
        });
        sim.rest(&engine);
        let moved = || {
            engine.reach_links();
            let _ = SessionDrive::read(&*engine, false);
        };
        moved();
        let takes = || engine.takes.core.load(Ordering::SeqCst);
        let before = takes();
        let _ = SessionDrive::read(&*engine, false);
        let waiting = takes() - before;
        moved();
        engine.takes.input_held.store(true, Ordering::SeqCst);
        let (before, held_before) = (
            takes(),
            engine.takes.held_input_reads.load(Ordering::SeqCst),
        );
        let _ = SessionDrive::read(&*engine, false);
        let on_held = takes() - before;
        let held = engine.takes.held_input_reads.load(Ordering::SeqCst) - held_before;
        engine.takes.input_held.store(false, Ordering::SeqCst);
        assert_eq!(held, 1, "CONTROL: the read found the input held");
        if STEPS_WITH_NO_LOOK {
            assert_eq!(
                waiting, 1,
                "CONTROL: a read that waits takes the session for its entries alone"
            );
            assert_eq!(on_held, 0, "the read on held input took the session");
        } else {
            assert_eq!(
                on_held + 1,
                waiting,
                "the read on held input took the session for its wait"
            );
        }
    });
}

/// A peer's reply, its Final and a declaration are each handed by their kind's one entry with one
/// take of the session's lock (none of its own in the one-lock form, whose step hands the record
/// the take the step is made under), what the read hands out after each record apart, and each
/// declaration reaches the face's tables through the Declare's own entry, matched once. The
/// CONTROL is the count of the records of each kind handed. Turned red by an arm that takes the
/// session twice for one record (a read and a dispatch each under a take of its own), or by a
/// record handed through another kind's entry (`DirectSink::on_record`'s Declare arm calling the
/// Interest's, or a fan of every kind's planes).
#[cfg(feature = "query")]
#[test]
fn a_reply_its_final_and_a_declaration_each_take_the_session_once() {
    use wz_session_core::driver_loop::RecordKind;
    use wz_session_core::query_mode::ConsolidationMode;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        super::get::settle(&sim, &router, &engine, Command::Answer("demo/g/**", b"r"));
        let hands =
            |kind: RecordKind| engine.takes.record_hands[kind as usize].load(Ordering::SeqCst);
        let holds =
            |kind: RecordKind| engine.takes.record_holds[kind as usize].load(Ordering::SeqCst);
        let entries =
            |kind: RecordKind| engine.takes.record_entries[kind as usize].load(Ordering::SeqCst);
        // The one-lock form's step holds the session as it hands a record, which the record's
        // dispatch takes over in place of a take of its own.
        let own_take = usize::from(!cfg!(wz_one_lock));
        let declares = hands(RecordKind::Declare);
        let (declare_entries, interest_entries) =
            (entries(RecordKind::Declare), entries(RecordKind::Interest));
        router.send(Command::DeclareSubscriber(1, "demo/s"));
        let opts = super::get::remote_get().with_consolidation(ConsolidationMode::None);
        let (issued, leg) = super::get::ask(&engine, "demo/g/a", &opts, None);
        assert!(matches!(issued, Ok(1)), "one leg: the link's peer");
        sim.reads_until(&engine, "the reply, its Final and the declaration", || {
            leg.lock().unwrap().ended && hands(RecordKind::Declare) > declares
        });
        for kind in [
            RecordKind::Response,
            RecordKind::ResponseFinal,
            RecordKind::Declare,
        ] {
            assert!(hands(kind) >= 1, "CONTROL: no {kind:?} was handed");
            assert_eq!(
                holds(kind),
                own_take,
                "a {kind:?} took the session more than once, or than under its step's take"
            );
        }
        assert_eq!(
            (
                entries(RecordKind::Declare) - declare_entries,
                entries(RecordKind::Interest) - interest_entries,
            ),
            (hands(RecordKind::Declare) - declares, 0),
            "each declaration reached its kind's one entry once, and no other kind's"
        );
    });
}

/// A peer's token alone is handed to its entry with room to be lent in, declared or undeclared, and
/// reaches the liveliness subscriber; a subscriber's declaration and a key's are handed with none.
/// The CONTROL is the count of the Declares handed. Turned red by a Declare of another kind given
/// the room, or a token's record given none (`DirectSink::on_record`), which tells no subscriber.
#[cfg(all(feature = "liveliness", feature = "push"))]
#[test]
fn a_token_alone_is_handed_with_room_to_be_lent_in() {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    use wz_session_core::driver_loop::RecordKind;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let told = Arc::new(AtomicUsize::new(0));
        let heard = told.clone();
        engine
            .declare_entity_on_wire(
                "demo/t/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(move |_: LivelinessSample<'_>| {
                        heard.fetch_add(1, Ordering::Relaxed);
                    }),
                ),
            )
            .expect("the engine has liveliness in this build");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests >= 1)
        });
        sim.rest(&engine);
        let declares =
            || engine.takes.record_hands[RecordKind::Declare as usize].load(Ordering::SeqCst);
        let rooms = || engine.takes.token_rooms.load(Ordering::SeqCst);
        let (declares_before, rooms_before) = (declares(), rooms());
        router.send(Command::DeclareSubscriber(1, "demo/s"));
        router.send(Command::DeclareKeyexpr(8, "demo/k"));
        sim.reads_until(&engine, "the subscriber and the key to be handed", || {
            declares() - declares_before == 2
        });
        assert_eq!(rooms(), rooms_before, "neither names a token");
        router.send(Command::DeclareToken(4, "demo/t/a"));
        router.send(Command::UndeclareToken(4));
        sim.reads_until(&engine, "the token's coming and going to be told", || {
            told.load(Ordering::Relaxed) == 2
        });
        assert_eq!(
            (declares() - declares_before, rooms() - rooms_before),
            (4, 2),
            "each of the token's two records has the room"
        );
    });
}

/// An Interest a link answers none of (a build without `interest-answer`, or the session's policy
/// of that name off, the default) is read and handed to nobody, and the declaration behind it is
/// heard. The CONTROL is the count of the Interests passed, none in a build that counts its records.
/// Over datagrams, which may lose the declaration of a key, one may ask for that key, so a build that
/// asks for what a link lost (`lost-declarations-asked`) hands each. Turned red by a walk that hands
/// one its link answers nothing of or passes one that may ask for a key
/// (`DirectSink::passes_interests`), or by a link that answers under the policy off.
#[cfg(wz_initial_final)]
#[test]
fn an_interest_a_link_answers_none_of_is_handed_to_nobody() {
    use wz_session_core::driver_loop::RecordKind;

    const INTEREST: u64 = 41;
    let of = |seed, stream: bool| {
        let sim = Sim::new(seed);
        // A node asks no peer it stands north of (`extbound::LinkEnds::stands_north`), so the
        // Interest comes from a stand-in that announces itself as the client the session is.
        let client = wz_session_core::WhatAmI::Client;
        let (peer, config, counts) = if stream {
            (
                sim.tcp_stand_in_announcing(STAND_IN_AT, super::ROUTER_ZID, client, CatchAll::None),
                sim.stream_config(),
                super::PASSED_AND_HANDED,
            )
        } else {
            (
                sim.stand_in_announcing(STAND_IN_AT, super::ROUTER_ZID, client, CatchAll::None),
                sim.config(),
                super::PASSED_AND_HANDED_LOSSY,
            )
        };
        let engine = sim.open_ip(config);
        let hands = |kind| engine.takes.record_hands[kind as usize].load(Ordering::SeqCst);
        let read = || {
            (
                engine.takes.interests_passed.load(Ordering::SeqCst),
                hands(RecordKind::Interest),
            )
        };
        let declares = hands(RecordKind::Declare);
        peer.send(Command::AskSubscribers(INTEREST, "demo/**"));
        sim.reads_until(&engine, "the Interest to be read", || read() != (0, 0));
        peer.send(Command::DeclareSubscriber(9, "demo/behind"));
        sim.reads_until(&engine, "the declaration behind it", || {
            hands(RecordKind::Declare) > declares
        });
        assert_eq!(read(), counts, "stream {stream} (seed {seed:#x})");
    };
    each_seed(|seed| {
        of(seed, true);
        of(seed, false);
    });
}

/// A peer's query to a build without queryables is dropped by the one dispatch with the session
/// not taken: nothing of the session answers it, so no plane stages a reply or a Final for it,
/// and the engine drains none. The CONTROL is the count of the Requests handed. Turned red by a
/// dispatch that hands the Request to the planes (`DirectSink::on_record`), which takes the
/// session.
#[cfg(not(feature = "queryable"))]
#[test]
fn a_query_a_build_without_queryables_drops_is_handed_with_the_session_not_taken() {
    use wz_session_core::driver_loop::RecordKind;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let requests =
            || engine.takes.record_hands[RecordKind::Request as usize].load(Ordering::SeqCst);
        let before = requests();
        router.send(Command::Query(9, "demo/q/a"));
        sim.reads_until(&engine, "the Request to be handed", || requests() > before);
        assert_eq!(
            engine.takes.record_holds[RecordKind::Request as usize].load(Ordering::SeqCst),
            0,
            "a Request no queryable reads took the session"
        );
    });
}

/// A build that answers no query still reads a publication's Request, a Put or a Del body, and
/// hands it to the subscribers its key reaches, as zenoh-pico's read does; the Final its sender is
/// owed is sent where the build answers queries, so this one leaves the request id unanswered.
/// Turned red by a read that drops a publication's Request unread, its subscribers handed nothing,
/// and by one that answers it with a Final this build has no plane to send.
#[cfg(all(
    feature = "push",
    feature = "request-put-del",
    not(feature = "queryable")
))]
#[test]
fn a_requests_put_and_del_reach_the_subscriber_of_a_build_without_queryables() {
    use wz_session_core::sample_kind::SampleKind;

    type Heard = Arc<Mutex<Vec<(SampleKind, String, Vec<u8>)>>>;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let heard: Heard = Arc::default();
        let into = heard.clone();
        engine
            .declare_entity_on_wire(
                "demo/r/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push((
                            sample.kind,
                            sample.keyexpr.to_owned(),
                            sample.payload.to_vec(),
                        ));
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        sim.steps_until(&engine, 0, "the router to see the subscriber", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::RequestPublication(21, "demo/r/a", Some(b"p")));
        router.send(Command::RequestPublication(22, "demo/r/a", None));
        sim.steps_until(&engine, 0, "the two samples", || {
            heard.lock().unwrap().len() >= 2
        });
        sim.rest(&engine);
        assert_eq!(
            *heard.lock().unwrap(),
            [
                (SampleKind::Put, "demo/r/a".to_owned(), b"p".to_vec()),
                (SampleKind::Del, "demo/r/a".to_owned(), Vec::new()),
            ],
            "the subscriber is handed each publication, of its body's kind"
        );
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "no Final: a build that answers no query leaves the request id unanswered"
        );
    });
}

/// A put or a delete its link's codec cannot encode, stamped by an id that names no clock, is handed to none of
/// the session's own subscribers and answered as an encoding that failed: zenoh-pico's write fails
/// it in the encoding and delivers locally only after a send that succeeded
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (ret == _Z_RES_OK && _z_locality_allows_local(allowed_destination)) {`). The CONTROLs are a
/// put under a named clock, which the router receives, and the unnamed put for the session alone,
/// which no link encodes and its subscriber is handed. Turned red by a put handed to the session's
/// own subscribers before its links took it (`Session::put_on_links`).
#[cfg(all(feature = "push", feature = "local-subscriber"))]
#[test]
fn a_put_its_link_cannot_encode_reaches_no_subscriber_of_the_session() {
    use wz_capi_port::FanoutError;
    use wz_session_core::sample::TimestampHint;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let config = sim.config();
        let policy = super::delivering_locally(&config);
        let engine = sim.open_under(config, policy);
        let heard = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        engine
            .declare_entity_on_wire(
                "demo/own",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                    let heard = heard.clone();
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        heard.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
            .expect("the session declares the subscriber");
        let mut zid = [0_u8; 16];
        zid[0] = 1;
        let named = TimestampHint::new(7, &zid).expect("a sixteen-byte id");
        let unnamed = TimestampHint::new(7, &[0_u8; 16]).expect("a sixteen-byte id");
        let put = |stamp: &TimestampHint, to: Locality| {
            engine.publish_on_wire_all(
                "demo/own",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put()
                    .with_timestamp(stamp.clone())
                    .with_locality(to),
            )
        };
        assert!(
            put(&named, Locality::Remote).is_ok(),
            "CONTROL: seed {seed:#x}: a put under a named clock"
        );
        sim.steps_until(&engine, 0, "the router to receive the named put", || {
            router.seen(|s| s.samples.iter().any(|(key, _)| key == "demo/own"))
        });
        assert_eq!(
            put(&unnamed, Locality::SessionLocal),
            Ok(1),
            "CONTROL: seed {seed:#x}: the unnamed put for the session alone"
        );
        assert_eq!(heard.load(Ordering::SeqCst), 1, "CONTROL: handed to it");
        assert_eq!(
            put(&unnamed, Locality::Any),
            Err(FanoutError::ExceedsCapacity),
            "seed {seed:#x}: refused as an encoding that failed"
        );
        assert_eq!(
            engine.publish_on_wire_all(
                "demo/own",
                &WireKey::literal(),
                b"",
                &PublishOptions::del()
                    .with_timestamp(unnamed.clone())
                    .with_locality(Locality::Any),
            ),
            Err(FanoutError::ExceedsCapacity),
            "seed {seed:#x}: a delete as a put"
        );
        sim.rest(&engine);
        assert_eq!(
            heard.load(Ordering::SeqCst),
            1,
            "seed {seed:#x}: handed to no subscriber of the session"
        );
        assert_eq!(
            router.seen(|s| s
                .samples
                .iter()
                .filter(|(key, _)| key == "demo/own")
                .count()),
            1,
            "seed {seed:#x}: only the named put reached the router"
        );
    });
}
