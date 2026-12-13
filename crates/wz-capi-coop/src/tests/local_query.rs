// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Delivery of the session's own get to the session's own queryables, which a session's
//! `local-queryable` policy turns on: the get reaches them inside the call, after it has gone out
//! on the link, by the destination it is made with and the origin each queryable admits, and ends
//! once the link's peer and every queryable of the session have answered; and a querier's write
//! filter or matching listener that counts the session's own entities counts them. With the policy
//! off, as upstream's, the session asks none of them and counts none of them.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use wz_session_core::query_sink::AnswerParts;

use wz_capi_port::cancellation::{CancellationToken, TokenRef};
use wz_capi_port::lodge::Strong;
use wz_capi_port::{
    EntityRow, FilterPlane, MatchingSink, QueryRow, QueryableSink, Refusal, ReplyCallback,
    SessionApi, WireKey,
};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::query_mode::ConsolidationMode;
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::{QueryRef, ReplyError};
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::sample::SourceInfo;

use super::get::{ask, ask_stepping, settle, Leg};
use super::sim::{each_seed, IpEngine, Sim};
use super::{CatchAll, Command};
use crate::EngineHold;

/// What the queryable of `a_get_made_inside_a_queryables_own_callback_reaches_it_there_at_once`
/// saw of the get it made from inside its callback: whether it was issued, whether the callback had
/// been called on the get's query by the time the get returned, and its leg.
type InnerGet = Arc<Mutex<Option<(Result<usize, Refusal>, bool, Arc<Mutex<Leg>>)>>>;

/// What a queryable was shown of each get: its parameters, payload and attachment, and whether it
/// had an encoding.
type Shown = Arc<Mutex<Vec<(Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>, bool)>>>;

/// Declare a queryable on `keyexpr` that admits `origin` and whose callback is `answer`, handed
/// the session, which the queryable reaches without holding it, the query and its row.
fn declare(
    engine: &EngineHold<IpEngine>,
    keyexpr: &str,
    origin: Locality,
    answer: impl Fn(&IpEngine, &QueryRef<'_>, QueryRow) + Send + Sync + 'static,
) -> EntityRow {
    let session = EngineHold::downgrade(engine);
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::queryable(
                origin,
                false,
                false,
                QueryableSink::shared(move |query, row, _queryable| {
                    if let Some(engine) = session.upgrade() {
                        answer(&engine, query, row);
                    }
                }),
            ),
        )
        .expect("the engine has queryables in this build")
        .id
}

/// Answer the query `row` names, `query`, with `payload` under its own key.
fn reply_own(
    engine: &IpEngine,
    query: &QueryRef<'_>,
    row: QueryRow,
    payload: &[u8],
) -> Result<(), ReplyError> {
    let key = query.keyexpr;
    engine.reply_query(row, key, &AnswerParts::keyed(key, payload).into())
}

/// A queryable that answers each query with `payload`, on the query's own key.
fn answering(
    engine: &EngineHold<IpEngine>,
    keyexpr: &str,
    origin: Locality,
    payload: &'static [u8],
) -> EntityRow {
    declare(engine, keyexpr, origin, move |engine, query, row| {
        reply_own(engine, query, row, payload).expect("a reply on the query's own key");
    })
}

/// A get that hands each reply over as it comes: the default consolidation keeps the latest
/// reply of a key until the get is over, which would hide the order the tests look at.
fn get_unconsolidated() -> QueryOptions {
    QueryOptions::get().with_consolidation(ConsolidationMode::None)
}

fn get_for(destination: Locality) -> QueryOptions {
    get_unconsolidated().with_allowed_destination(destination)
}

/// A get made for the session alone reaches its own queryables inside the call and ends there,
/// with nothing stepped and no router asked: the one that admits any origin and the one that
/// admits only the session's own answer, and not the one that admits only a peer's.
#[test]
fn a_get_for_the_session_alone_is_answered_by_its_own_queryables_inside_the_call() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        answering(&engine, "demo/lq/**", Locality::Any, b"any");
        answering(&engine, "demo/lq/**", Locality::SessionLocal, b"own");
        answering(&engine, "demo/lq/**", Locality::Remote, b"peer");

        let (issued, leg) = ask(&engine, "demo/lq/a", &get_for(Locality::SessionLocal), None);
        assert_eq!(issued, Ok(1));
        let leg = leg.lock().unwrap();
        assert!(
            leg.ended,
            "the callbacks ran and the Final came inside the get"
        );
        let mut payloads: Vec<_> = leg.replies.iter().map(|r| r.2.clone()).collect();
        payloads.sort();
        assert_eq!(
            payloads,
            [b"any".to_vec(), b"own".to_vec()],
            "not the queryable that admits only a peer's query"
        );
        assert!(leg.replies.iter().all(|r| r.0 == ReplyKind::Put));
        drop(leg);
        settle(&sim, &router, &engine, Command::Silence);
        assert_eq!(
            router.seen(|s| s.queries),
            0,
            "CONTROL: a get for the session alone goes out on no link"
        );
    });
}

/// With the session's `local-queryable` policy off, as zenoh-pico's default build, a get asks
/// none of the session's own queryables whatever its destination: one for the session alone ends
/// at once with no reply, and one for any destination is answered by the router alone. CONTROL:
/// the same build under the policy on answers both
/// (`a_get_for_the_session_alone_is_answered_by_its_own_queryables_inside_the_call`). Turned red
/// by an own leg taken off the build rather than the session's policy.
#[test]
fn with_the_policy_off_a_get_asks_no_queryable_of_the_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        settle(&sim, &router, &engine, Command::Silence);
        let asked = Arc::new(AtomicUsize::new(0));
        let into = asked.clone();
        declare(&engine, "demo/lq/**", Locality::Any, move |_, _, _| {
            into.fetch_add(1, Ordering::SeqCst);
        });

        let (issued, leg) = ask(&engine, "demo/lq/a", &get_for(Locality::SessionLocal), None);
        assert_eq!(issued, Ok(0), "a get for the session alone reaches nobody");
        {
            let leg = leg.lock().unwrap();
            assert!(leg.ended && leg.replies.is_empty(), "{:?}", leg.replies);
        }
        let (_, leg) = ask(&engine, "demo/lq/b", &get_for(Locality::Any), None);
        sim.reads_until(&engine, "the query to reach the router", || {
            router.seen(|s| s.queries) == 1
        });
        drop(leg);
        assert_eq!(
            asked.load(Ordering::SeqCst),
            0,
            "no queryable of the session was asked"
        );
    });
}

/// With the session's `local-queryable` policy off, a querier's write filter and a matching
/// listener that ask to count the session's own queryables count none of them. CONTROL: the same
/// build under the policy on counts them
/// (`a_filter_and_a_listener_count_the_sessions_own_queryables_when_asked`). Turned red by a
/// count read off the build rather than the session's policy.
#[test]
fn with_the_policy_off_a_filter_and_a_listener_count_none_of_the_sessions_own_queryables() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let plane = FilterPlane::Queryables {
            complete_required: false,
        };
        let matched = Arc::new(Mutex::new(Vec::new()));
        let into = matched.clone();
        engine
            .declare_matching_listener(
                plane,
                "demo/lq/x",
                MatchingSink::shared(move |matching| into.lock().unwrap().push(matching)),
                true,
            )
            .expect("a session with rows left declares");
        let filter = engine
            .declare_write_filter(
                plane,
                "demo/lq/x",
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some("demo/lq/x"),
                    aggregate: false,
                }),
                Locality::Any,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });

        answering(&engine, "demo/lq/**", Locality::Any, b"v");
        assert!(
            matched.lock().unwrap().is_empty(),
            "a listener counting the session's own is told no match"
        );
        assert!(
            engine.write_filter_active(filter),
            "a filter counting the session's own is opened by none of them"
        );
    });
}

/// An answer of the session's own queryable is handed to the get's callback by the thread that
/// makes it, inside its reply: the queryable reads it handed when its reply returns. A get whose
/// consolidation keeps the latest reply of a key until its end is handed that reply at the end,
/// from what its entry held, once, before its callback is let go.
#[test]
fn an_own_answer_is_handed_inside_its_reply_and_a_held_one_at_the_end() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        struct Dropped(Arc<AtomicUsize>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let handed = Arc::new(AtomicUsize::new(0));
        let inside = Arc::new(Mutex::new(Vec::new()));
        let (count, seen) = (handed.clone(), inside.clone());
        declare(
            &engine,
            "demo/lq/**",
            Locality::Any,
            move |engine, query, row| {
                reply_own(engine, query, row, b"own").expect("a reply on the query's own key");
                seen.lock().unwrap().push(count.load(Ordering::SeqCst));
            },
        );
        for (mode, handed_inside) in [(ConsolidationMode::None, 1), (ConsolidationMode::Latest, 0)]
        {
            handed.store(0, Ordering::SeqCst);
            inside.lock().unwrap().clear();
            let ended = Arc::new(AtomicUsize::new(0));
            let count = handed.clone();
            let gone = Dropped(ended.clone());
            let issued = engine.get(
                wz_capi_port::GetAsk {
                    keyexpr: "demo/lq/a",
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Query(
                        &get_for(Locality::SessionLocal)
                            .with_consolidation(mode)
                            .ask(),
                    ),
                },
                None,
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    let _ = &gone;
                    if reply.kind == ReplyKind::Put {
                        count.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            );
            assert_eq!(issued, Ok(1), "{mode:?}");
            assert_eq!(
                *inside.lock().unwrap(),
                [handed_inside],
                "{mode:?}: what the queryable read when its reply returned"
            );
            assert_eq!(
                handed.load(Ordering::SeqCst),
                1,
                "{mode:?}: the answer is handed once"
            );
            assert_eq!(
                ended.load(Ordering::SeqCst),
                1,
                "{mode:?}: the leg's callback is let go once, inside the get"
            );
        }
    });
}

/// A get made for any destination goes out and reaches the session's own queryables, and ends
/// when both have answered: the own reply is there when the call returns, the leg is still open
/// for the router's Final, and the router's reply and Final come with the steps. Both legs hand
/// their replies to the one callback the get minted. Turned red by a leg that mints a callback of
/// its own (`AskedGet::leg` opening a row for each leg).
#[test]
fn a_get_for_any_destination_waits_for_the_peer_and_the_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(
            &sim,
            &router,
            &engine,
            Command::Answer("demo/lq/**", b"peer"),
        );
        answering(&engine, "demo/lq/**", Locality::Any, b"own");

        let (issued, leg) = ask(&engine, "demo/lq/a", &get_unconsolidated(), None);
        assert_eq!(
            issued,
            Ok(2),
            "a leg to the peer and one to the session's own"
        );
        {
            let leg = leg.lock().unwrap();
            assert_eq!(leg.minted, 1, "one callback for the get's two legs");
            assert!(!leg.ended, "CONTROL: the router's Final is still owed");
            assert_eq!(
                leg.replies,
                [(ReplyKind::Put, "demo/lq/a".to_owned(), b"own".to_vec())],
                "the own reply came inside the call"
            );
        }
        sim.reads_until(&engine, "the leg to end", || leg.lock().unwrap().ended);
        let mut payloads: Vec<_> = leg
            .lock()
            .unwrap()
            .replies
            .iter()
            .map(|r| r.2.clone())
            .collect();
        payloads.sort();
        assert_eq!(payloads, [b"own".to_vec(), b"peer".to_vec()]);
        assert_eq!(router.seen(|s| s.queries), 1);
    });
}

/// A get for any destination that consolidates `Latest` hands its callback one reply of a key over
/// its two legs, the peer's and the session's own, at its end, as zenoh consolidates a query over
/// every Final; each leg consolidating apart handed one reply of the key from each. The CONTROL is
/// the call's return, where the own leg's Final is in and its reply is still held for the get's
/// end. Turned red by a leg's hold of its own (`LegHold` tagged with the leg), or by a leg's Final
/// that flushes before the get's last.
#[test]
fn a_latest_get_of_two_legs_hands_one_reply_of_a_key_over_both() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(
            &sim,
            &router,
            &engine,
            Command::Answer("demo/lq/**", b"peer"),
        );
        answering(&engine, "demo/lq/**", Locality::Any, b"own");
        let latest = QueryOptions::get()
            .with_consolidation(ConsolidationMode::Latest)
            .with_allowed_destination(Locality::Any);
        let (issued, leg) = ask(&engine, "demo/lq/a", &latest, None);
        assert_eq!(
            issued,
            Ok(2),
            "a leg to the peer and one to the session's own"
        );
        assert!(
            leg.lock().unwrap().replies.is_empty(),
            "CONTROL: the own reply is held back for the get's end"
        );
        sim.reads_until(&engine, "the get to end", || leg.lock().unwrap().ended);
        let leg = leg.lock().unwrap();
        assert_eq!(leg.replies.len(), 1, "one reply of the key over both legs");
        assert_eq!(leg.replies[0].1, "demo/lq/a");
        assert_eq!(leg.minted, 1);
        assert_eq!(router.seen(|s| s.queries), 1);
    });
}

/// A get made for peers alone asks no queryable of the session, which is the control of the
/// destination, and a get for the session alone with no queryable that matches ends at once with
/// no reply.
#[test]
fn a_get_for_peers_alone_asks_no_queryable_of_the_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let asked = Arc::new(Mutex::new(0usize));
        let into = asked.clone();
        declare(&engine, "demo/lq/**", Locality::Any, move |_, _, _| {
            *into.lock().unwrap() += 1;
        });

        let (_, leg) = ask(&engine, "demo/lq/a", &get_for(Locality::Remote), None);
        sim.reads_until(&engine, "the query to reach the router", || {
            router.seen(|s| s.queries) == 1
        });
        assert_eq!(*asked.lock().unwrap(), 0, "the queryable was not asked");
        drop(leg);

        let (issued, leg) = ask(
            &engine,
            "demo/other/a",
            &get_for(Locality::SessionLocal),
            None,
        );
        assert_eq!(issued, Ok(1));
        let leg = leg.lock().unwrap();
        assert!(leg.ended && leg.replies.is_empty(), "{:?}", leg.replies);
    });
}

/// A query a queryable of the session keeps holds the get's Final until the C program lets go of
/// it, and a reply made in between reaches the get at once. The CONTROL is the wait: with the
/// query kept, the get stays open however long the session is stepped.
#[test]
fn a_kept_local_query_holds_its_get_open_until_it_is_dropped() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::new(Mutex::new(None));
        let slot = kept.clone();
        declare(
            &engine,
            "demo/lq/**",
            Locality::Any,
            move |engine, _query, row| {
                *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
            },
        );

        let (_, leg) = ask_stepping(
            &engine,
            "demo/lq/a",
            &get_for(Locality::SessionLocal),
            engine.clone(),
        );
        assert!(
            kept.lock().unwrap().is_some(),
            "the callback kept the query"
        );
        sim.rest(&engine);
        assert!(
            !leg.lock().unwrap().ended,
            "CONTROL: a kept query's Final waits for it"
        );

        let held = kept.lock().unwrap().take().expect("the kept query");
        engine
            .reply_query(
                held,
                "demo/lq/a",
                &AnswerParts::keyed("demo/lq/a", b"later").into(),
            )
            .expect("a reply on the query's own key");
        {
            let leg = leg.lock().unwrap();
            assert!(!leg.ended);
            assert_eq!(
                leg.replies,
                [(ReplyKind::Put, "demo/lq/a".to_owned(), b"later".to_vec())]
            );
        }
        engine.release_query(held);
        assert!(leg.lock().unwrap().ended, "the last hold let go: the Final");
    });
}

/// A matching listener and a write filter on the queryables' plane that count the session's own
/// queryables match once one is declared and no more once it is retracted, with no peer declaring
/// any; the ones that do not count them match nothing. A queryable that admits only a peer's query
/// opens no filter, which counts where the session's own get goes, and matches the listener, which
/// counts the session's own whatever their origin, as zenoh's matching status does
/// (`zenoh/src/api/session.rs` @ `fn matching_status_local(`).
#[test]
fn a_filter_and_a_listener_count_the_sessions_own_queryables_when_asked() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        let plane = FilterPlane::Queryables {
            complete_required: false,
        };
        let listen = |count_local: bool| {
            let log = Arc::new(Mutex::new(Vec::new()));
            let into = log.clone();
            engine
                .declare_matching_listener(
                    plane,
                    "demo/lq/x",
                    MatchingSink::shared(move |matching| into.lock().unwrap().push(matching)),
                    count_local,
                )
                .expect("a session with rows left declares");
            log
        };
        let counting = listen(true);
        let blind = listen(false);
        let filter = |count_local: bool| {
            engine
                .declare_write_filter(
                    plane,
                    "demo/lq/x",
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some("demo/lq/x"),
                        aggregate: false,
                    }),
                    if count_local {
                        Locality::Any
                    } else {
                        Locality::Remote
                    },
                    None,
                )
                .expect("a session with ids left declares")
                .id
        };
        let counting_filter = filter(true);
        let blind_filter = filter(false);
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) >= 1
        });
        assert!(
            engine.write_filter_active(counting_filter),
            "nothing matches yet"
        );

        let id = answering(&engine, "demo/lq/**", Locality::Any, b"v");
        assert_eq!(
            *counting.lock().unwrap(),
            [true],
            "the session's own queryable matches"
        );
        assert!(
            blind.lock().unwrap().is_empty(),
            "one that does not count it hears nothing"
        );
        assert!(!engine.write_filter_active(counting_filter));
        assert!(
            engine.write_filter_active(blind_filter),
            "CONTROL: a filter that does not count it still suppresses"
        );

        engine.undeclare_entity(id);
        assert_eq!(*counting.lock().unwrap(), [true, false]);
        assert!(engine.write_filter_active(counting_filter));
        assert!(blind.lock().unwrap().is_empty());

        let remote_only = answering(&engine, "demo/lq/**", Locality::Remote, b"v");
        assert!(
            engine.write_filter_active(counting_filter),
            "a queryable of the peers' queries alone answers none of the session's own"
        );
        assert_eq!(
            *counting.lock().unwrap(),
            [true, false, true],
            "the listener counts the session's own queryable whatever its origin"
        );
        assert!(blind.lock().unwrap().is_empty());
        engine.undeclare_entity(remote_only);
        assert_eq!(*counting.lock().unwrap(), [true, false, true, false]);
    });
}

/// A get a queryable of the session makes from inside its own callback, on a key that queryable
/// answers, reaches that callback there and then, inside the running call, as zenoh-pico calls a
/// queryable's callback where the get stands (`vendor/zenoh-pico/src/session/queryable.c` @
/// `qle_info->_callback(&query, qle_info->_arg);`): the callback is entered on the inner query
/// and returns before the outer call does, and both gets end answered inside the outer get. Turned
/// red by a session that keeps the inner query until the callback returns.
#[test]
fn a_get_made_inside_a_queryables_own_callback_reaches_it_there_at_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let session = EngineHold::downgrade(&engine);
        let inner: InnerGet = Arc::default();
        let into = inner.clone();
        // Each entry and return of the callback, by the key of the query it was called on.
        let calls: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = calls.clone();
        declare(
            &engine,
            "demo/lq/**",
            Locality::Any,
            move |engine, query, row| {
                log.lock().unwrap().push(format!("enter {}", query.keyexpr));
                reply_own(engine, query, row, b"own").expect("a reply on the query's own key");
                if query.keyexpr == "demo/lq/outer" {
                    if let Some(engine) = session.upgrade() {
                        let (issued, leg) = ask(
                            &engine,
                            "demo/lq/inner",
                            &get_for(Locality::SessionLocal),
                            None,
                        );
                        let reached = log
                            .lock()
                            .unwrap()
                            .iter()
                            .any(|call| call == "exit demo/lq/inner");
                        *into.lock().unwrap() = Some((issued, reached, leg));
                    }
                }
                log.lock().unwrap().push(format!("exit {}", query.keyexpr));
            },
        );

        let (issued, outer) = ask(
            &engine,
            "demo/lq/outer",
            &get_for(Locality::SessionLocal),
            None,
        );
        assert_eq!(issued, Ok(1));
        {
            let outer = outer.lock().unwrap();
            assert!(outer.ended, "the outer get ended inside its call");
            assert_eq!(
                outer.replies,
                [(ReplyKind::Put, "demo/lq/outer".to_owned(), b"own".to_vec())]
            );
        }
        let (inner_issued, reached_inside, leg) = inner
            .lock()
            .unwrap()
            .take()
            .expect("the callback made its get");
        assert_eq!(inner_issued, Ok(1));
        assert!(
            reached_inside,
            "the inner query reached the callback before the inner get returned"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "enter demo/lq/outer",
                "enter demo/lq/inner",
                "exit demo/lq/inner",
                "exit demo/lq/outer",
            ],
            "the callback was entered on the inner query inside the outer call"
        );
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "the inner get ended inside the outer get");
        assert_eq!(
            leg.replies,
            [(ReplyKind::Put, "demo/lq/inner".to_owned(), b"own".to_vec())]
        );
    });
}

/// A session with no row left to hold a Final refuses a get of its own whole: no queryable is
/// asked, nothing is sent to the peer and its callback is dropped in the call, and the row given
/// back holds the next. A get so refused is told it was refused, not cancelled.
/// The CONTROL is the first get, whose query a queryable keeps in the one row. Turned red by the
/// row of a get refused for want of a Final's row told its cancel (`Session::ask_legs`).
#[test]
fn a_get_of_its_own_with_no_row_for_its_final_is_refused_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(1)));
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering_on(
            super::sim::SESSION_HOST,
            crate::CoopConfig {
                limits,
                ..sim.config()
            },
        );
        settle(&sim, &router, &engine, Command::Silence);
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::new(Mutex::new(None));
        let asked = Arc::new(AtomicUsize::new(0));
        let (slot, count) = (kept.clone(), asked.clone());
        declare(
            &engine,
            "demo/lq/**",
            Locality::Any,
            move |engine, _query, row| {
                count.fetch_add(1, Ordering::SeqCst);
                *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
            },
        );
        let (issued, first) = ask(&engine, "demo/lq/a", &get_for(Locality::SessionLocal), None);
        assert_eq!(issued, Ok(1));
        assert!(
            kept.lock().unwrap().is_some() && !first.lock().unwrap().ended,
            "CONTROL: the kept query holds the one row"
        );

        /// Counts the callback's drop.
        struct Dropped(Arc<AtomicUsize>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicUsize::new(0));
        let gone = Dropped(dropped.clone());
        let refused = engine.get(
            wz_capi_port::GetAsk {
                keyexpr: "demo/lq/b",
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Query(&get_unconsolidated().ask()),
            },
            None,
            ReplyCallback::shared(move |_view: &ReplyRef<'_>| {
                let _ = &gone;
            }),
        );
        assert_eq!(refused, Err(Refusal::TableFull));
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "its callback was dropped in the call"
        );
        assert_eq!(asked.load(Ordering::SeqCst), 1, "no queryable was asked");
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.queries), 0, "nothing was sent");
        let (again, told) =
            super::get::ask_told(&engine, "demo/lq/d", &get_for(Locality::SessionLocal), None);
        assert_eq!(again, Err(Refusal::TableFull), "still no row for its Final");
        assert!(told.dropped(), "its callback was let go of in the call");
        assert_eq!(
            told.end(),
            Some(wz_capi_port::GetOutcome::Refused),
            "told it was refused, not cancelled"
        );

        let held = kept.lock().unwrap().take().expect("the kept query");
        engine.release_query(held);
        assert!(
            first.lock().unwrap().ended,
            "the kept query let go: its Final"
        );
        let (issued, _next) = ask(&engine, "demo/lq/c", &get_for(Locality::SessionLocal), None);
        assert_eq!(issued, Ok(1), "the row given back holds the next");
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    });
}

/// A queryable of the session is shown its own get's parameters, value and attachment as a peer's
/// queryable reads them off the wire, and none of them for a get that carries none: an empty
/// value with no encoding of its own is no value, as the wire elides it.
#[test]
fn a_queryable_of_the_session_reads_what_its_own_get_carries() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let shown: Shown = Arc::default();
        let into = shown.clone();
        declare(&engine, "demo/lq/**", Locality::Any, move |_, query, _| {
            into.lock().unwrap().push((
                query.parameters.map(<[u8]>::to_vec),
                query.payload.map(<[u8]>::to_vec),
                query.attachment.map(<[u8]>::to_vec),
                query.encoding.is_some(),
            ));
        });
        let carrying = get_for(Locality::SessionLocal)
            .with_parameters(b"x=1".to_vec())
            .with_payload(b"v".to_vec())
            .with_attachment(b"a".to_vec());
        let (issued, _) = ask(&engine, "demo/lq/a", &carrying, None);
        assert_eq!(issued, Ok(1));
        let empty = get_for(Locality::SessionLocal).with_payload(Vec::new());
        let (issued, _) = ask(&engine, "demo/lq/b", &empty, None);
        assert_eq!(issued, Ok(1));
        assert_eq!(
            *shown.lock().unwrap(),
            [
                (
                    Some(b"x=1".to_vec()),
                    Some(b"v".to_vec()),
                    Some(b"a".to_vec()),
                    true
                ),
                (None, None, None, false),
            ]
        );
    });
}

/// A queryable that undeclares itself from inside its call on the session's own get does not wait
/// for itself: the undeclaration returns inside the call, and the row is let go of once the call
/// has returned, before the get does. A get after it is answered by none; the CONTROL is the first
/// get, which the queryable answered.
#[test]
fn a_queryable_that_undeclares_itself_inside_an_own_get_is_let_go_of_before_the_get_returns() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        struct Dropped(Arc<AtomicUsize>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let dropped = Arc::new(AtomicUsize::new(0));
        let own: Arc<Mutex<Option<EntityRow>>> = Arc::default();
        let guard = Dropped(dropped.clone());
        let session = EngineHold::downgrade(&engine);
        let id = declare(&engine, "demo/lq/self/**", Locality::Any, {
            let own = own.clone();
            move |engine, query, row| {
                let _held = &guard;
                reply_own(engine, query, row, b"v").expect("a reply on the query's own key");
                let id = own.lock().unwrap().take();
                if let (Some(id), Some(engine)) = (id, session.upgrade()) {
                    engine.undeclare_entity(id);
                }
            }
        });
        *own.lock().unwrap() = Some(id);
        let (issued, leg) = ask(
            &engine,
            "demo/lq/self/a",
            &get_for(Locality::SessionLocal),
            None,
        );
        assert_eq!(issued, Ok(1));
        assert_eq!(
            leg.lock().unwrap().replies.len(),
            1,
            "CONTROL: the queryable answered"
        );
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "let go of once its own call returned, before the get did"
        );
        let (_, leg) = ask(
            &engine,
            "demo/lq/self/b",
            &get_for(Locality::SessionLocal),
            None,
        );
        assert!(
            leg.lock().unwrap().replies.is_empty(),
            "nothing is left to answer"
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "let go of once");
    });
}

/// A get for the session alone whose body the codec refuses (a source info that names no zid) asks
/// none of the session's queryables, and its Final comes inside the call, as for a get no queryable
/// matched. CONTROL: the same get with a source info that names a zid is answered.
#[test]
fn a_get_whose_body_the_codec_refuses_asks_no_own_queryable_and_ends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        answering(&engine, "demo/lq/**", Locality::Any, b"any");

        let refused = get_for(Locality::SessionLocal).with_source_info(SourceInfo::default());
        let (issued, leg) = ask(&engine, "demo/lq/a", &refused, None);
        assert_eq!(issued, Ok(1));
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "the Final came inside the get");
        assert!(leg.replies.is_empty(), "no queryable was asked");
        drop(leg);

        let named =
            get_for(Locality::SessionLocal).with_source_info(SourceInfo::new(&[0x5a], 1, 2));
        let (issued, leg) = ask(&engine, "demo/lq/a", &named, None);
        assert_eq!(issued, Ok(1));
        assert_eq!(
            leg.lock().unwrap().replies.len(),
            1,
            "CONTROL: the queryable answered"
        );
    });
}

/// A token cancelled while its get is issued (here by the session's own queryable, as the get's
/// query is handed to it inside the call, with no wait, as a cancel from inside a call of the get
/// must) ends the get at once, through the engine its link names from the get's first hold: the
/// get's callback is let go of before the call returns, the router's Final is not waited for, and
/// the reply the queryable makes after its cancel reaches nothing.
/// Turned red by a cancel that ends nothing while the get is being issued (`Session::cancel_get`
/// not reached through the link in the get's row), which leaves the get to its deadline, or by a
/// get that takes a reply after its cancel.
#[test]
fn a_token_cancelled_inside_its_issue_is_ended_at_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let token: Strong<CancellationToken> =
            CancellationToken::new().expect("a token place is free");
        let cancels = token.clone();
        let _ = declare(
            &engine,
            "demo/lq/**",
            Locality::Any,
            move |engine, query, row| {
                cancels.cancel_without_waiting();
                let _ = reply_own(engine, query, row, b"after");
            },
        );

        let (issued, leg) = ask(
            &engine,
            "demo/lq/a",
            &get_unconsolidated(),
            Some(TokenRef::shared(token.clone())),
        );
        assert_eq!(
            issued,
            Ok(2),
            "a leg to the peer and one to the session's own"
        );
        assert!(
            token.is_cancelled(),
            "CONTROL: the queryable cancelled the token"
        );
        let leg = leg.lock().unwrap();
        assert!(
            leg.ended,
            "the cancel ended the get, the peer's Final not waited for"
        );
        assert!(
            leg.replies.is_empty(),
            "nothing after the cancel: {:?}",
            leg.replies
        );
    });
}

/// A get whose value is a buffer of shared memory hands the session's own queryable the buffer as
/// its value: a queryable that keeps the value holds a share of it, which goes back with the
/// queryable's drop, as the session's own subscriber is handed a put's buffer. The CONTROL is the
/// buffer's bytes asked with as bytes, which the queryable keeps a copy of, the owner then holding
/// the buffer alone. Turned red by a local leg that hands the buffer's bytes (the owner holds it
/// alone while the queryable keeps them), or one whose share outlives the queryable's drop.
#[cfg(feature = "transport-shm")]
#[test]
fn a_get_whose_value_is_a_buffer_hands_the_sessions_own_queryable_the_buffer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_session_core::link::RxBytes;
        use wz_shm_host::shm_buffer::IssuedBuffer;

        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        type Kept = Vec<(Option<Vec<u8>>, Option<RxBytes>)>;
        let kept: Arc<Mutex<Kept>> = Arc::default();
        let into = kept.clone();
        declare(
            &engine,
            "demo/shm/**",
            Locality::SessionLocal,
            move |_, query, _| {
                into.lock().unwrap().push((
                    query.payload.map(<[u8]>::to_vec),
                    query.payload_shared.cloned(),
                ));
            },
        );
        let mut issued = IssuedBuffer::alloc(3).expect("the host gives a buffer");
        issued.write(b"own");
        let issued = Arc::new(issued);
        let mut opts = QueryOptions::get();
        opts.allowed_destination = Locality::SessionLocal;
        opts.timeout_ms = 60_000;
        let heard = |kept: &Mutex<Kept>| -> Vec<Option<Vec<u8>>> {
            kept.lock()
                .unwrap()
                .iter()
                .map(|(value, _)| value.clone())
                .collect()
        };
        let quiet = || ReplyCallback::shared(|_: &ReplyRef<'_>| {});

        engine
            .get_shm_on_wire(
                "demo/shm/a",
                &WireKey::literal(),
                &opts.ask(),
                issued.send_handle(),
                None,
                quiet(),
            )
            .expect("the get is issued");
        assert_eq!(heard(&kept), [Some(b"own".to_vec())]);
        assert!(
            !issued.is_unique(),
            "the queryable that keeps the value holds a share of the buffer"
        );
        kept.lock().unwrap().clear();
        assert!(issued.is_unique(), "the share goes back with its drop");

        let mut bytes: wz_session_core::query_options::QueryOptionsOf<'_> = opts.clone();
        bytes.set_payload_lent(issued.bytes());
        engine
            .get(
                wz_capi_port::GetAsk {
                    keyexpr: "demo/shm/a",
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Query(&bytes.ask()),
                },
                None,
                quiet(),
            )
            .expect("the get is issued");
        assert_eq!(heard(&kept), [Some(b"own".to_vec())]);
        assert!(
            issued.is_unique(),
            "CONTROL: the bytes asked with as bytes are kept as a copy"
        );
    });
}

/// What one thread ends while another thread's call of a callback runs, every schedule of the two
/// run by the model checker: a wait nothing ends is a deadlock, which the checker reports with the
/// schedule that led there.
#[cfg(all(feature = "threads", feature = "model"))]
mod searches {
    use super::super::sim::every_schedule;
    use super::*;
    use std::sync::atomic::AtomicBool;
    use wz_capi_port::SessionDrive;
    use wz_host_sync::model::{scope, switch_point};
    use wz_host_sync::Parker;

    /// Sets its flag when dropped: what a callback holds.
    struct Dropped(Arc<AtomicBool>);

    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// An undeclare made inside a queryable callback of the session, the session's own get handing
    /// it the query, returns at once while the subscriber's call runs on another thread, the callback
    /// still held: the thread delivers for the session, as inside any of its callbacks. The call goes
    /// on once the undeclare has returned and not before. Turned red, as a deadlock, by an own get
    /// that does not hand its queries out as a delivery of the session, which makes the undeclare
    /// wait for the held call.
    #[cfg(all(feature = "push", feature = "local-subscriber"))]
    #[test]
    fn an_undeclare_inside_a_queryable_callback_of_the_session_returns_at_once() {
        use wz_capi_port::SubscriberSink;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::sink::SampleRef;

        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            settle(sim, &router, &engine, Command::Silence);
            let dropped = Arc::new(AtomicBool::new(false));
            let (entered, undeclared) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
            let sink = {
                let guard = Dropped(dropped.clone());
                let (entered, undeclared) = (entered.clone(), undeclared.clone());
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    let _held = &guard;
                    entered.unpark();
                    undeclared.park();
                })
            };
            let id = engine
                .declare_entity_on_wire(
                    "demo/inside/sub",
                    WireKey::literal(),
                    None,
                    wz_capi_port::EntityOrder::subscriber(Locality::Any, sink),
                )
                .expect("declared")
                .id;
            let held_at_return: Arc<Mutex<Option<bool>>> = Arc::default();
            let (into, seen_dropped) = (held_at_return.clone(), dropped.clone());
            declare(
                &engine,
                "demo/inside/qbl",
                Locality::Any,
                move |engine, _, _| {
                    engine.undeclare_entity(id);
                    *into.lock().unwrap() = Some(!seen_dropped.load(Ordering::SeqCst));
                    undeclared.unpark();
                },
            );
            scope(|threads| {
                let asking = threads.spawn(|| {
                    entered.park();
                    let (issued, _leg) = ask(
                        &engine,
                        "demo/inside/qbl",
                        &get_for(Locality::SessionLocal),
                        None,
                    );
                    issued
                });
                let opts = PublishOptions::put().with_locality(Locality::SessionLocal);
                assert_eq!(
                    engine.publish_on_wire_all("demo/inside/sub", &WireKey::literal(), b"v", &opts),
                    Ok(1),
                    "the put reached the subscriber once"
                );
                assert_eq!(
                    asking.join(),
                    Ok(1),
                    "CONTROL: the get asked the session's queryable"
                );
            });
            assert_eq!(
                held_at_return.lock().unwrap().take(),
                Some(true),
                "the callback was still held by its call when the undeclare returned"
            );
            assert!(
                dropped.load(Ordering::SeqCst),
                "the callback let go of once its call ended"
            );
        });
    }

    /// A session closed while its own get, made on another thread, runs a call of its queryable
    /// returns only once that call returned and the queryable's callback was let go of, as an
    /// undeclaration of the queryable waits for it: the close waits for every kind's calls, not a
    /// subscriber's alone. CONTROL: the call is under way when the close begins. Turned red by a
    /// close that names each row it lets go of by the subscribers' table, whose lookup of a
    /// queryable's row finds none and so joins none of its calls.
    #[test]
    fn a_close_waits_for_a_queryables_call_its_own_get_makes_on_another_thread() {
        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            settle(sim, &router, &engine, Command::Silence);
            let (started, ended) = (Arc::new(Parker::new()), Arc::new(AtomicBool::new(false)));
            let dropped = Arc::new(AtomicBool::new(false));
            {
                let guard = Dropped(dropped.clone());
                let (started, ended) = (started.clone(), ended.clone());
                declare(
                    &engine,
                    "demo/closing/qbl",
                    Locality::Any,
                    move |_, _, _| {
                        let _held = &guard;
                        started.unpark();
                        switch_point();
                        ended.store(true, Ordering::SeqCst);
                    },
                );
            }
            scope(|threads| {
                let _asking = threads.spawn(|| {
                    let (_issued, _leg) = ask(
                        &engine,
                        "demo/closing/qbl",
                        &get_for(Locality::SessionLocal),
                        None,
                    );
                });
                started.park();
                SessionDrive::close(&*engine);
                assert!(
                    ended.load(Ordering::SeqCst),
                    "the close waits for the queryable's call"
                );
                assert!(
                    dropped.load(Ordering::SeqCst),
                    "the close returned with the queryable's callback let go of"
                );
            });
        });
    }

    /// A token's cancel racing the get it cancels, each on a thread, returns in every schedule, and
    /// the get ends with it: refused as cancelled where the cancel came first, or ended at its row
    /// where the get was registered first. The get takes the token's lock under the session's as
    /// its link is registered, and the cancel ends the get through the session with no lock of the
    /// token held, so the two take the locks in one order. CONTROL: the search ran both ways.
    /// Turned red, as a deadlock, by a cancel that reaches the session under the token's lock, and
    /// by one that misses a get being issued.
    #[test]
    fn a_cancel_racing_its_get_on_another_thread_returns() {
        let issued_in: Arc<AtomicUsize> = Arc::default();
        let refused_in: Arc<AtomicUsize> = Arc::default();
        let (issues, refuses) = (issued_in.clone(), refused_in.clone());
        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            settle(sim, &router, &engine, Command::Silence);
            let token: Strong<CancellationToken> =
                CancellationToken::new().expect("a token place is free");
            let (issued, leg) = scope(|threads| {
                let cancelling = threads.spawn(|| token.cancel());
                let asked = ask(
                    &engine,
                    "demo/lq/race",
                    &get_for(Locality::Remote),
                    Some(TokenRef::shared(token.clone())),
                );
                cancelling.join();
                asked
            });
            match issued {
                Ok(_) => issues.fetch_add(1, Ordering::SeqCst),
                Err(Refusal::Cancelled) => refuses.fetch_add(1, Ordering::SeqCst),
                Err(other) => panic!("{other:?}"),
            };
            assert!(
                leg.lock().unwrap().ended,
                "the get ended with the cancel ({issued:?})"
            );
        });
        assert!(
            issued_in.load(Ordering::SeqCst) > 0 && refused_in.load(Ordering::SeqCst) > 0,
            "CONTROL: the get came first in some schedules and the cancel in others"
        );
    }
}
