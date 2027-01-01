// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The answering end of a query: the router asks, the session's queryable answers outside the
//! session's lock, and the Final follows the replies.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the router is
//! the world's stand-in, and what a test finds absent it finds once the session rests
//! (`Sim::rest`), where nothing more is coming.

use std::sync::{Arc, Mutex};
use wz_session_core::query_sink::AnswerParts;

use wz_capi_port::{QueryRow, QueryableSink, SessionDrive, WireKey};
#[cfg(any(feature = "replay-cache", wz_owes_answers))]
use wz_runtime_coop::ClockSource;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{SessionPolicy, UnwritableReply};
use wz_session_core::query_sink::{QueryRef, ReplyError};
use wz_session_core::reply_stage::ReplyParts;

#[cfg(wz_owes_answers)]
use super::entity_tables::lowered;
use super::entity_tables::open_under;
use super::sim::{each_seed, SetClock, Sim, STAND_IN_AT};
use super::{config_zid, CatchAll, Command, ROUTER_ZID};
use crate::{CloseUnsettled, CoopConfig, CoopLinks, EngineHold, Session};

// The one wait a peer that takes nothing costs the answers it is owed and the puts made to it.
#[cfg(all(
    feature = "push",
    feature = "listen",
    wz_owes_answers,
    wz_peer_progress
))]
mod stopped_peer;
// The order in which what a peer sent behind a query that waits is handed on.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    wz_owes_answers
))]
mod line_in_order;

/// Declare a queryable on `keyexpr` whose callback is `answer`, handed the session, which the
/// queryable reaches without holding it, the query and its row.
pub(super) fn declare<L: CoopLinks + 'static>(
    engine: &EngineHold<Session<L, SetClock>>,
    keyexpr: &str,
    answer: impl Fn(&EngineHold<Session<L, SetClock>>, &QueryRef<'_>, QueryRow) + Send + Sync + 'static,
) {
    let session = EngineHold::downgrade(engine);
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Remote,
                false,
                false,
                QueryableSink::shared(move |query, row, _queryable| {
                    let engine = session.upgrade().expect("the session answering its query");
                    answer(&engine, query, row);
                }),
            ),
        )
        .expect("the engine has queryables in this build");
}

/// What answers a query refused for want of a row that a queryable would have been asked, as the
/// stand-in records it: an Err that says why, then its Final.
const REFUSED_ANSWERS: [&str; 2] = ["reply", "final"];

/// Answer the query `row` names, `query`, with `payload` under its own key.
pub(super) fn reply_own<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    query: &QueryRef<'_>,
    row: QueryRow,
    payload: &[u8],
) -> Result<(), ReplyError> {
    let key = query.keyexpr;
    engine.reply_query(
        row,
        key,
        &(&AnswerParts::keyed(key, payload)).into(),
        wz_session_core::query_sink::ReplyFrom::default(),
    )
}

/// Answer the kept query `row` names, whose key is `key`, with `payload` under it.
pub(super) fn reply_kept<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    row: QueryRow,
    key: &str,
    payload: &[u8],
) -> Result<(), ReplyError> {
    engine.reply_query(
        row,
        key,
        &(&AnswerParts::keyed(key, payload)).into(),
        wz_session_core::query_sink::ReplyFrom::default(),
    )
}

/// The router's query is answered by the session's queryable, and the Final follows the reply.
/// The callback runs where the deliveries are handed out, with nothing of the session held: it
/// steps the session again from inside itself, which would wait on the session's own lock if
/// the callback ran under it.
#[test]
fn a_query_is_answered_and_its_final_follows_the_reply() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        declare(&engine, "demo/q/**", move |engine, query, row| {
            // A step from inside the callback: the session's lock is free.
            let _ = SessionDrive::read(&**engine, false);
            reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(7, "demo/q/a"));
        sim.steps_until(&engine, 0, "the reply and the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
    });
}

/// A queryable declared while the session has no link is told to each peer that joins it, once and
/// under its one id, with nothing asked: a peer that joins declares nothing and sends no Interest,
/// and the world's clock stands still from the declaration to the answer, so no wait stands in for
/// the telling. The second peer joins once the first is gone, and is told again what the first was;
/// what it was told of answers it. Turned red by a link that comes up and is told only what is
/// declared after it, or only what its peer asks for (`tell_owed` in `crate::engine::replay`).
#[cfg(feature = "listen")]
#[test]
fn a_queryable_declared_before_its_peers_join_is_told_to_each_as_it_joins() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::WhatAmI;

    use super::client_config;
    use super::sim::SESSION_HOST;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let at = SocketAddr::new(SESSION_HOST, 7447);
        let listener = sim.open_ip(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{at}")]),
        );
        declare(&listener, "demo/q/**", |engine, query, row| {
            reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
        });
        let listener = sim.hand(listener);
        sim.turns_to_rest();
        let declared_at = sim.clock().now_us();
        let join = |host: u8, zid: u8| {
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, host));
            let peer = sim.tcp_stand_in_dialling(host, at, zid, WhatAmI::Peer);
            sim.turns_until("the peer to join", || listener.faces_up() == 1);
            sim.turns_to_rest();
            let told = peer.seen(|seen| seen.queryables.clone());
            assert_eq!(told.len(), 1, "told once as it joins (seed {seed:#x})");
            (peer, told)
        };
        let (first, told_first) = join(3, 0xc1);
        first.send(Command::Close);
        sim.turns_until("the first peer to go", || listener.faces_up() == 0);
        let (second, told_second) = join(4, 0xc2);
        assert_eq!(told_second, told_first, "one id for both (seed {seed:#x})");
        second.send(Command::Query(7, "demo/q/a"));
        sim.turns_until("the reply and the final", || {
            second.seen(|seen| seen.answers.len()) >= 2
        });
        assert_eq!(second.seen(|seen| seen.answers.clone()), ["reply", "final"]);
        assert_eq!(sim.clock().now_us(), declared_at, "no time was waited for");
    });
}

/// A queryable answers every query of a peer that asks one after another, each its reply and then
/// its Final, past as many as a row of the session's tables names apart. Turned red by a query
/// ended unanswered, or answered twice, for one an earlier query's row served.
#[test]
fn a_queryable_answers_past_the_last_name_of_a_row() {
    let sim = Sim::new(1);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    declare(&engine, "demo/q/**", move |engine, query, row| {
        reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
    });
    sim.steps_until(&engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    for at in 0..(u16::MAX as usize) + 4 {
        router.send(Command::Query(7, "demo/q/a"));
        sim.reads_until(&engine, "the reply and the final", || {
            router.seen(|s| s.answers.len()) >= 2 * (at + 1)
        });
        assert_eq!(
            router.seen(|s| s.answers[2 * at..].to_vec()),
            vec!["reply", "final"],
            "query {at}"
        );
    }
}

/// A queryable's callback that closes its session ends its query there: the close answers with no
/// lock of the query's in its way, neither the next queryable the query reached nor its Final
/// follows, and the reply made before the close is not doubled. The CONTROL is the same two
/// queryables with no close, whose replies and Final all reach the router. Turned red by a
/// dispatch that owes its Final without asking whether the session is closed
/// (`Session::hand_query`), or that holds the session's lock across its calls.
#[test]
fn a_queryables_callback_that_closes_its_session_ends_its_query_unanswered() {
    for closes in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            let asked = Arc::new(core::sync::atomic::AtomicUsize::new(0));
            for keyexpr in ["demo/shut/**", "demo/shut/*"] {
                let asked = Arc::clone(&asked);
                declare(&engine, keyexpr, move |engine, query, row| {
                    asked.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                    reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
                    if closes {
                        SessionDrive::close(&**engine);
                    }
                });
            }
            sim.steps_until(&engine, 0, "the router to see the queryables", || {
                router.seen(|s| s.declares) >= 2
            });
            router.send(Command::Query(61, "demo/shut/a"));
            let calls = || asked.load(core::sync::atomic::Ordering::Relaxed);
            sim.reads_until(&engine, "the query to reach its queryable", || calls() >= 1);
            assert_eq!(SessionDrive::is_closed(&*engine), closes);
            if closes {
                let _ = SessionDrive::read(&*engine, false);
                sim.turn();
                assert_eq!(calls(), 1, "no callback after the close");
                assert_eq!(
                    router.seen(|s| s.answers.clone()),
                    vec!["reply"],
                    "a Final, or a second reply, after the close"
                );
            } else {
                sim.reads_until(&engine, "CONTROL: the replies and the final", || {
                    router.seen(|s| s.answers.len()) >= 3
                });
                assert_eq!(
                    router.seen(|s| s.answers.clone()),
                    vec!["reply", "reply", "final"],
                    "CONTROL: the session left open"
                );
            }
        });
    }
}

/// A query no queryable of the session matches is answered by its Final alone, which its own
/// dispatch lets go of: nothing read after it ends what it owes. The CONTROL is a query the
/// queryable matches, answered by its reply and then its Final. Turned red by a Request's dispatch
/// that leaves what it owes for a later record or event to end (`DirectSink::request`), whose
/// Final then never leaves a link the router sends nothing more on.
#[test]
fn a_query_no_queryable_matches_is_ended_by_its_own_dispatch() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let asked = Arc::new(Mutex::new(0_usize));
        let count = asked.clone();
        declare(&engine, "demo/q/**", move |engine, query, row| {
            *count.lock().unwrap() += 1;
            reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(7, "demo/q/a"));
        sim.steps_until(&engine, 0, "the matched query's reply and final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "final"],
            "CONTROL: the matched query is answered, then finalled"
        );
        router.send(Command::Query(8, "demo/n/a"));
        sim.steps_until(&engine, 0, "the unmatched query's final", || {
            router.seen(|s| s.answers.len()) >= 3
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "final", "final"],
            "the unmatched query is answered by its Final alone, once"
        );
        assert_eq!(
            *asked.lock().unwrap(),
            1,
            "the unmatched query reached no callback"
        );
    });
}

/// A query names the queryable it is handed to by the one id the session declared it under: the
/// id the router was told, the id the program names it by and the id its callback is handed are
/// one, as upstream's dispatch hands each queryable its own (`zenoh/src/api/session.rs` @
/// `query.eid = eid;`). The queryable asked is the second, so an id counted from the first or
/// from zero is not it. Turned red by a row its tables do not tell its id before it is written
/// (`write_row` in `wz_session_core::session_tables`), or a call that hands its callback
/// another id than its row's (`ask` in `engine/query.rs`).
#[test]
fn a_query_hands_its_callback_the_id_its_queryable_was_declared_under() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let handed: Arc<Mutex<Vec<(&'static str, u32)>>> = Arc::default();
        let mut declared = Vec::new();
        for (name, keyexpr) in [("first", "demo/qid/a/**"), ("second", "demo/qid/b/**")] {
            let calls = Arc::clone(&handed);
            let row = engine
                .declare_entity_on_wire(
                    keyexpr,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::queryable(
                        Locality::Remote,
                        false,
                        false,
                        QueryableSink::shared(move |_query, _row, queryable| {
                            calls.lock().unwrap().push((name, queryable));
                        }),
                    ),
                )
                .expect("the engine has queryables in this build")
                .id;
            declared.push(engine.entity_id_of(row).expect("the queryable stands"));
        }
        sim.steps_until(&engine, 0, "the router to see both queryables", || {
            router.seen(|s| s.queryables.len()) >= 2
        });
        assert_eq!(
            router.seen(|s| s.queryables.clone()),
            declared.iter().copied().map(u64::from).collect::<Vec<_>>(),
            "the router is told each queryable under the id the program names it by"
        );
        router.send(Command::Query(7, "demo/qid/b/x"));
        sim.steps_until(&engine, 0, "the query's final", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        assert_eq!(
            *handed.lock().unwrap(),
            vec![("second", declared[1])],
            "the callback is handed the id of the queryable it answers for"
        );
    });
}

/// The Final of a query of a QoS of its own carries that QoS in zenoh's dialect and none in
/// zenoh-pico's, whose queryable writes a Final of its header and request id alone. The CONTROL is
/// zenoh's, whose Final carries the extension. Turned red by an open that leaves the plane's
/// Finals in zenoh's dialect whatever the config states (`write_finals_in` in `engine.rs`), or a
/// plane that writes the query's QoS past its dialect.
#[test]
fn a_finals_qos_extension_follows_the_sessions_wire_dialect() {
    use wz_session_core::wire_dialect::WireDialect;
    // A request of the default priority that blocks: the QoS whose Final zenoh writes as 0x0d.
    let qos = wz_session_core::sample::QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        wz_session_core::qos::CongestionControl::Block,
        false,
    );
    each_seed(|seed| {
        for (dialect, carries) in [(WireDialect::Zenoh, true), (WireDialect::Pico, false)] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config().spoken_in(dialect));
            declare(&engine, "demo/fq/**", move |engine, query, row| {
                reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            router.send(Command::QueryOf(11, "demo/fq/a", qos));
            sim.steps_until(&engine, 0, "the reply and the final", || {
                router.seen(|s| s.answers.len()) >= 2
            });
            assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
            let headers = router.seen(|s| s.final_headers.clone());
            assert_eq!(
                headers
                    .iter()
                    .map(|header| header & 0x80 != 0)
                    .collect::<Vec<_>>(),
                vec![carries],
                "{dialect:?}: whether the Final carries an extension"
            );
        }
    });
}

/// [`Sim::config`] with pico's queue under `policy`, as the pico ABI builds its session's queue
/// from the policies it opened under.
#[cfg(all(
    feature = "std",
    feature = "query-replies-with-final",
    any(feature = "threads", feature = "listen", feature = "group")
))]
fn under(sim: &Sim, policy: &wz_session_core::policy::SessionPolicy) -> crate::tests::Stated {
    let config = sim.config();
    let limits = config.limits;
    config.with(|base| crate::CoopConfig {
        tx_queue: wz_session_core::session_init_params::TxQueueConf::pico_of_snapshot(
            policy, &limits,
        ),
        ..base
    })
}

/// The router asks a query of a queryable that replies twice, on a session `config` opens: what
/// the router heard of the answer, in its order, and how many turns of an answer held their
/// link's replies meanwhile.
#[cfg(all(
    feature = "std",
    feature = "query-replies-with-final",
    any(feature = "threads", feature = "listen", feature = "group")
))]
fn two_replies_and_the_holds(
    sim: &Sim,
    config: crate::tests::Stated,
) -> (Vec<&'static str>, usize) {
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(config);
    declare(&engine, "demo/h/**", move |engine, query, row| {
        reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
        reply_own(engine, query, row, b"two").expect("a reply on the query's own key");
    });
    sim.steps_until(&engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    let held = engine.answers_held();
    router.send(Command::Query(5, "demo/h/a"));
    sim.steps_until(&engine, 0, "the replies and the final", || {
        router.seen(|s| s.answers.len()) >= 3
    });
    (
        router.seen(|s| s.answers.clone()),
        engine.answers_held() - held,
    )
}

/// Under the `query-replies-with-final` policy on, which upstream leaves off, a turn of an answer
/// holds its link's replies once and lets them go as it ends, so they leave in one send, in the
/// order they were made, and the Final after them: across its callbacks, as the read hands the
/// query out itself (`queries`), whose replies then raise none of their own. The CONTROL is the
/// order: two replies, then the Final. Turned red by a turn that raises no hold (the count stays
/// where it was), a reply that raises another beside the read's, an answer that never lets it go
/// (the Final then never reaches the router), or a queue that reads anything but the policy.
#[cfg(all(
    feature = "std",
    feature = "query-replies-with-final",
    any(feature = "threads", feature = "listen", feature = "group")
))]
#[test]
fn an_answers_replies_are_held_to_leave_with_its_final_under_the_policy() {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_query_replies_with_final(wz_session_core::policy::QueryRepliesWithFinal::On)
        .expect("a build carrying query-replies-with-final admits it on");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (answers, held) = two_replies_and_the_holds(&sim, under(&sim, &policy));
        assert_eq!(
            answers,
            vec!["reply", "reply", "final"],
            "CONTROL: the replies, then the Final"
        );
        assert_eq!(
            held, 1,
            "one hold for the turn, raised before its first reply and let go as it ends"
        );
    });
}

/// What the read held of a query's replies it writes on the link under the face's send place, as
/// every send on the face is written, where another thread answers the query: its reply joins the
/// frame the read holds open, and the read sends that frame once the callback returned. Two
/// queries, so the second frame is opened by a thread the first was sent beside. The CONTROL is the
/// one hold for each query and the order of its answer. Turned red by a read that sends the frame
/// holding no send place (`Session::hand_query`): the lockset check of a debug build fails the
/// read's take of the conduit.
#[cfg(all(
    feature = "std",
    feature = "threads",
    feature = "query-replies-with-final"
))]
#[test]
fn the_read_sends_the_replies_it_held_of_another_threads_under_the_faces_place() {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_query_replies_with_final(wz_session_core::policy::QueryRepliesWithFinal::On)
        .expect("a build carrying query-replies-with-final admits it on");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(under(&sim, &policy));
        declare(&engine, "demo/by/**", move |engine, query, row| {
            reply_beside(engine, row, query.keyexpr, b"one")
                .expect("a reply on the query's own key from a thread of the program's");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        let held = engine.answers_held();
        for (rid, answers) in [(71, 2), (72, 4)] {
            router.send(Command::Query(rid, "demo/by/a"));
            sim.steps_until(&engine, 0, "the reply and the final", || {
                router.seen(|s| s.answers.len()) >= answers
            });
        }
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "final", "reply", "final"],
            "CONTROL: each query's reply, then its Final"
        );
        assert_eq!(
            engine.answers_held() - held,
            2,
            "CONTROL: the read held each query's reply"
        );
    });
}

/// Under the `query-replies-with-final` policy off, the default, no turn of an answer holds its
/// link's replies, as zenoh-pico sends each reply as its callback makes it and the Final after
/// them: the router hears the same answer in the same order. The CONTROL is the order. Turned red
/// by a hold raised whatever the policy.
#[cfg(all(
    feature = "std",
    feature = "query-replies-with-final",
    any(feature = "threads", feature = "listen", feature = "group")
))]
#[test]
fn an_answers_replies_are_not_held_under_the_policy_off() {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_query_replies_with_final(wz_session_core::policy::QueryRepliesWithFinal::Off)
        .expect("every build admits query-replies-with-final off");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (answers, held) = two_replies_and_the_holds(&sim, under(&sim, &policy));
        assert_eq!(
            answers,
            vec!["reply", "reply", "final"],
            "CONTROL: the replies, then the Final"
        );
        assert_eq!(held, 0, "no turn held its replies");
    });
}

/// A query asked in one frame between two Pushes is answered as one asked alone is: its reply,
/// then its Final, each once. Its Final is owed by its own record's dispatch and taken there, so the
/// drain after the Push that follows it in the frame finds none owed, which a debug build asserts
/// (`Dispatch::settle`). Turned red by a Final left owed past its Request's record, or by
/// a drain after a run of Pushes that sends one again.
#[cfg(all(feature = "push", feature = "std"))]
#[test]
fn a_query_between_pushes_is_answered_then_finalled_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        declare(&engine, "demo/between/**", move |engine, query, row| {
            reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        let (alone, ..) = engine.push_dispatches();
        let within = engine.runs_ended_within_frames();
        router.send(Command::QueryBetweenPushes(
            "demo/pushed",
            11,
            "demo/between/a",
        ));
        sim.steps_until(&engine, 0, "both Pushes, the reply and the final", || {
            engine.push_dispatches().0 >= alone + 2 && router.seen(|s| s.answers.len()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
        assert!(
            engine.runs_ended_within_frames() > within,
            "the Request came in the frame of the Push before it"
        );
    });
}

/// A frame of a query, a Push and a query is handed in its order, each query lent apart from the
/// walk of the frame once that walk has returned (`wz_session_core::drive`): the first query's
/// callback, then the subscriber's, then the second query's; each query's reply and then its
/// Final reach the router, the first query's before the second's. Turned red by a lend that hands
/// a query after the Push behind it, or loses the Push or the second query, or by a Final that
/// overtakes its reply.
#[cfg(all(feature = "push", feature = "std"))]
#[test]
fn a_push_between_two_queries_of_one_frame_keeps_the_frames_order() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let order: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let seen = order.clone();
        declare(&engine, "demo/around/**", move |engine, query, row| {
            seen.lock().unwrap().push("query");
            reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
        });
        let seen = order.clone();
        engine
            .declare_entity_on_wire(
                "demo/pushed",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    wz_capi_port::SubscriberSink::shared(
                        move |_: &wz_session_core::sink::SampleRef<'_>| {
                            seen.lock().unwrap().push("sample");
                        },
                    ),
                ),
            )
            .expect("the session declares the subscriber");
        sim.steps_until(&engine, 0, "the router to see both declarations", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::PushBetweenQueries(
            21,
            "demo/around/a",
            "demo/pushed",
        ));
        sim.steps_until(&engine, 0, "both queries answered and the sample", || {
            order.lock().unwrap().len() >= 3 && router.seen(|s| s.answers.len()) >= 4
        });
        sim.rest(&engine);
        assert_eq!(
            *order.lock().unwrap(),
            ["query", "sample", "query"],
            "the frame's records in its order"
        );
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["reply", "final"].repeat(2),
            "each query's Final follows its reply"
        );
        assert_eq!(
            router.seen(|s| s.answer_ids.clone()),
            [21, 21, 22, 22],
            "the first query's answers before the second's"
        );
    });
}

/// A query the callback keeps holds its Final until the C program lets go of it, and a reply made
/// in between goes out before the Final. The CONTROL is the wait: with the query kept, no Final
/// reaches the router however long the session is stepped.
#[test]
fn a_kept_query_holds_its_final_until_it_is_dropped() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/k/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(9, "demo/k/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "CONTROL: a kept query's Final waits for it"
        );

        let held = kept.lock().unwrap().take().expect("the kept query");
        reply_kept(&engine, held, "demo/k/a", b"later").expect("a reply on the query's own key");
        sim.steps_until(&engine, 0, "the late reply", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
    });
}

/// What [`after`] was told as it ran: whether the session held no query's row then, each run once.
#[cfg(feature = "replay-cache")]
pub(super) type RanAfter = Arc<Mutex<Vec<bool>>>;

/// Ask `engine` to tell `ran` once the answer to the query `row` names is over: whether it will.
#[cfg(feature = "replay-cache")]
pub(super) fn after<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &EngineHold<Session<L, C>>,
    row: QueryRow,
    ran: &RanAfter,
) -> bool {
    struct After<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
        engine: crate::EngineHandle<Session<L, C>>,
        ran: RanAfter,
    }
    unsafe extern "C" fn run<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
        at: *mut core::ffi::c_void,
    ) {
        // SAFETY: the box leaked below, run once.
        let (_node, after) = *unsafe { Box::from_raw(at.cast::<Waiting<L, C>>()) };
        let settled = after
            .engine
            .upgrade()
            .is_some_and(|engine| engine.is_settled());
        after.ran.lock().unwrap().push(settled);
    }
    type Waiting<L, C> = (Option<wz_capi_port::AfterAnswer>, After<L, C>);
    let at: *mut Waiting<L, C> = Box::into_raw(Box::new((
        None,
        After {
            engine: EngineHold::downgrade(engine),
            ran: ran.clone(),
        },
    )));
    // SAFETY: the box stands until `run` takes it, or is taken back here where none will.
    unsafe {
        let node = wz_capi_port::AfterAnswer::new(run::<L, C>, at.cast());
        let node = core::ptr::NonNull::from((*at).0.insert(node));
        let kept = engine.after_answer(row, node).is_ok();
        if !kept {
            drop(Box::from_raw(at));
        }
        kept
    }
}

/// One node a program lends waits for the answers of two queries at once and runs once for each,
/// refused where it waits already, and neither the wait nor the run allocates. The CONTROLS are the
/// release of a query nothing waits for, which allocates as much, and the count, which sees an
/// allocation. Turned red by an engine that makes a node of its own for each answer, or lets one
/// go with the first answer it ran after.
#[cfg(feature = "replay-cache")]
#[test]
fn one_lent_node_waits_for_two_answers_and_nothing_is_allocated() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
        // SAFETY: the counter of the test, which outlives its session.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }
    each_seed(|seed| {
        let ran = AtomicUsize::new(0);
        let node =
            wz_capi_port::AfterAnswer::new(count, core::ptr::from_ref(&ran).cast_mut().cast());
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/lent/**", move |engine, _query, row| {
            let held = engine.keep_query(row).expect("room to keep the query");
            slot.lock()
                .unwrap()
                .push(held.expect("a query being answered"));
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        for (rid, key) in [(7, "demo/lent/a"), (8, "demo/lent/b"), (9, "demo/lent/c")] {
            router.send(Command::Query(rid, key));
        }
        sim.steps_until(&engine, 0, "the callback to keep the queries", || {
            kept.lock().unwrap().len() == 3
        });
        sim.rest(&engine);
        let rows = core::mem::take(&mut *kept.lock().unwrap());
        let wait = |row| {
            let mut kept = None;
            let allocated = super::redial_heap::counted(|| {
                // SAFETY: the node outlives the session, which runs it for each answer below.
                kept = Some(unsafe { engine.after_answer(row, core::ptr::NonNull::from(&node)) });
            });
            (kept.expect("answered"), allocated)
        };
        let release = |row| super::redial_heap::counted(|| engine.release_query(row));
        assert_eq!(wait(rows[0]), (Ok(()), 0));
        assert_eq!(wait(rows[1]), (Ok(()), 0));
        assert_eq!(
            wait(rows[1]),
            (Err(wz_capi_port::AfterRefused::Waits), 0),
            "waits already"
        );
        let plain = release(rows[2]);
        assert_eq!(
            ran.load(Ordering::SeqCst),
            0,
            "CONTROL: no answer of its own"
        );
        assert_eq!(release(rows[1]), plain, "as many as with nothing waiting");
        assert_eq!(ran.load(Ordering::SeqCst), 1);
        assert_eq!(release(rows[0]), plain);
        assert_eq!(ran.load(Ordering::SeqCst), 2, "once for each");
        assert_eq!(
            super::redial_heap::counted(|| drop(std::hint::black_box(Box::new(0_u64)))),
            1,
            "CONTROL: the count sees an allocation"
        );
        sim.rest(&engine);
        assert_eq!(ran.load(Ordering::SeqCst), 2);
        SessionDrive::close(&*engine);
    });
}

/// What the program runs after an answer runs once its Final left, and not while the query is kept
/// or its callback runs; asked of the query once answered, it is refused and runs nothing. The
/// CONTROL is the wait while the program keeps the query. Turned red by a run as the callback
/// returns or the keep is let go of before the Final is written (`Session::run_answered`).
#[cfg(feature = "replay-cache")]
#[test]
fn what_runs_after_an_answer_runs_once_its_final_left() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let (kept, ran): (Arc<Mutex<Option<QueryRow>>>, RanAfter) = Default::default();
        let (slot, told) = (kept.clone(), ran.clone());
        declare(&engine, "demo/after/**", move |engine, query, row| {
            reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
            let before = told.lock().unwrap().len();
            assert!(after(engine, row, &told), "the query is being answered");
            assert_eq!(told.lock().unwrap().len(), before, "and its callback runs");
            if query.keyexpr.ends_with("/kept") {
                *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(7, "demo/after/a"));
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(*ran.lock().unwrap(), [true], "once, with no Final owed");

        router.send(Command::Query(9, "demo/after/kept"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        assert_eq!(ran.lock().unwrap().len(), 1, "CONTROL: kept, so not over");
        let held = kept.lock().unwrap().take().expect("the kept query");
        engine.release_query(held);
        sim.rest(&engine);
        assert_eq!(*ran.lock().unwrap(), [true, true]);
        assert!(!after(&engine, held, &ran), "answered already");
        sim.rest(&engine);
        assert_eq!(ran.lock().unwrap().len(), 2, "so nothing runs");
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["reply", "final", "reply", "final"]
        );
    });
}

/// A Final its link has no room for leaves later, and what runs after the answer waits for it. The
/// CONTROL is the callback, which returned. Turned red by a run as the answer ends whatever its
/// Final's send, or by a walk of what the links are owed that runs nothing after it sent one.
#[cfg(all(feature = "replay-cache", wz_owes_answers))]
#[test]
fn what_runs_after_an_answer_waits_for_a_final_its_link_has_no_room_for() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf6),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let (kept, ran): (Arc<Mutex<Option<QueryRow>>>, RanAfter) = Default::default();
        let (slot, told) = (kept.clone(), ran.clone());
        declare(&engine, "demo/room/**", move |engine, query, row| {
            if query.keyexpr.ends_with("/kept") {
                assert!(after(engine, row, &told), "the query is being answered");
                *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
            } else {
                let _ = reply_own(engine, query, row, b"one");
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(1, "demo/room/kept"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        // The link's buffers are filled by the answers of the queries sent meanwhile.
        let mut sent = 1;
        while !engine.reads_stopped_for_room() {
            assert!(sent < 8192, "the read stops past a batch");
            sent += 1;
            router.send(Command::Query(sent, "demo/room/a"));
            sim.turn();
            sim.steps_until(&engine, 0, "the query to be read", || {
                sim.waiting_for_the_session() == 0 || engine.reads_stopped_for_room()
            });
        }
        engine.release_query(kept.lock().unwrap().take().expect("the kept query"));
        let mut steps = 0;
        sim.steps_until(&engine, 0, "steps with no room", || {
            steps += 1;
            steps > 20
        });
        assert!(ran.lock().unwrap().is_empty(), "its Final has not left");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(ran.lock().unwrap().len(), 1, "it left, and so it ran once");
    });
}

/// A session closed with a query kept runs what waited for its answer, which no Final ends now,
/// and one asked after is refused. The CONTROL is the wait before the close. Turned red by a close
/// that leaves the list, whose nodes nothing would run, or by one kept on a closed session.
#[cfg(feature = "replay-cache")]
#[test]
fn a_close_runs_what_waits_for_an_answer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let (kept, ran): (Arc<Mutex<Option<QueryRow>>>, RanAfter) = Default::default();
        let (slot, told) = (kept.clone(), ran.clone());
        declare(&engine, "demo/closed/**", move |engine, _query, row| {
            assert!(after(engine, row, &told), "the query is being answered");
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(9, "demo/closed/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        assert!(ran.lock().unwrap().is_empty(), "CONTROL: kept");
        let held = kept.lock().unwrap().take().expect("the kept query");
        SessionDrive::close(&*engine);
        assert_eq!(ran.lock().unwrap().len(), 1, "the close ran it");
        assert!(!after(&engine, held, &ran), "closed");
        engine.release_query(held);
        assert_eq!(ran.lock().unwrap().len(), 1, "once");
    });
}

/// A query the program keeps is owed its Final, so a close that waits for what the session owes
/// closes nothing while the query is kept, and closes once the release sent the Final. The
/// CONTROL is the session before the query came, which owes nothing. Turned red by a reading of
/// what the session owes that passes over the queries' rows (`Session::owes_the_program`).
#[test]
fn a_close_that_waits_closes_nothing_while_a_query_is_kept() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/settled/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        assert!(
            engine.is_settled(),
            "CONTROL: seed {seed:#x}: nothing owed before the query"
        );
        router.send(Command::Query(9, "demo/settled/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let held = kept.lock().unwrap().take().expect("the kept query");
        assert!(!engine.is_settled(), "the kept query is owed its Final");
        assert_eq!(engine.close_if_settled(), Err(CloseUnsettled));
        assert!(!SessionDrive::is_closed(&*engine), "nothing closed");
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the final to leave", || engine.is_settled());
        assert_eq!(engine.close_if_settled(), Ok(()));
        assert!(SessionDrive::is_closed(&*engine), "closed once settled");
    });
}

/// Each reply to a kept query is made under the keep its caller holds and takes none of its own:
/// two replies leave, no Final follows them however long the session is stepped, and the release
/// of the one keep sends the Final once. The CONTROL is the second reply, which a first reply that
/// let go of the keep would have left with nothing to answer. Turned red by a reply that releases
/// a keep as its turn ends, or one that takes a keep it never gives back.
#[test]
fn replies_to_a_kept_query_take_no_keep_and_its_release_sends_the_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/t/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(12, "demo/t/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let held = kept.lock().unwrap().take().expect("the kept query");
        for payload in [&b"one"[..], &b"two"[..]] {
            reply_kept(&engine, held, "demo/t/a", payload).expect("a reply on the query's own key");
        }
        sim.steps_until(&engine, 0, "both replies", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply"],
            "CONTROL: both replies left, and no Final while the keep is held"
        );
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 3
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply", "final"],
            "the release sent the one Final"
        );
    });
}

/// A query that reaches two queryables holds its row for each call and for its dispatch, so its
/// Final leaves once, after both replies, which the read hands out itself.
/// Turned red by a Final sent as the dispatch lets go while a call still holds the query, or a
/// second Final as the second call ends.
#[test]
fn a_query_two_queryables_answer_hears_both_replies_before_its_one_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        for keyexpr in ["demo/two/**", "demo/two/*"] {
            declare(&engine, keyexpr, move |engine, query, row| {
                reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
            });
        }
        sim.steps_until(&engine, 0, "the router to see the queryables", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::Query(21, "demo/two/a"));
        sim.steps_until(&engine, 0, "the replies and the final", || {
            router.seen(|s| s.answers.len()) >= 3
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply", "final"]
        );
    });
}

/// The end of one queryable's call for a peer's query, and the start of the next one's, take the
/// session's lock not once: what the call's end lets go of, its hold on the query's Final and the
/// hold its replies raised, lies in the queries' plane and on the query's own link. The CONTROL is
/// the two calls, each of whose replies reaches the router before the Final. Turned red by a call
/// that ends its turn through the session, as a kept query's reply does (`Session::answer`).
#[cfg(feature = "std")]
#[test]
fn a_querys_calls_follow_each_other_with_the_sessions_lock_untaken() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        // The takes of the session's lock counted as each call starts and as it returns.
        let takes: Arc<Mutex<Vec<usize>>> = Arc::default();
        for keyexpr in ["demo/turns/**", "demo/turns/*"] {
            let takes = Arc::clone(&takes);
            declare(&engine, keyexpr, move |engine, query, row| {
                let counted = || {
                    engine
                        .takes
                        .core
                        .load(core::sync::atomic::Ordering::Relaxed)
                };
                let started = counted();
                reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
                takes.lock().unwrap().extend([started, counted()]);
            });
        }
        sim.steps_until(&engine, 0, "the router to see the queryables", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::Query(51, "demo/turns/a"));
        sim.steps_until(&engine, 0, "the replies and the final", || {
            router.seen(|s| s.answers.len()) >= 3
        });
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply", "final"],
            "CONTROL: both calls answered"
        );
        let takes = takes.lock().unwrap().clone();
        assert_eq!(takes.len(), 4, "CONTROL: two calls");
        assert_eq!(takes[1], takes[2], "between one call's end and the next");
    });
}

/// A query that arrives while a turn of another thread's answer holds its link's replies holds none
/// for its own callbacks, and the first reply made once that turn let go raises the hold anew: it
/// ends with the callback that made it and not with the last one, so what the callback replied
/// leaves before the next callback starts, and an answer to another query of the link leaves while
/// that one runs. The CONTROL is the first callback's reply, held while the callback runs, and the
/// order: each query's replies, then its Final. Turned red by a call of a peer's query that leaves
/// the hold its replies raised to the query's last call (`Session::run_peer_queryable`).
#[cfg(all(
    feature = "std",
    feature = "query-replies-with-final",
    any(feature = "threads", feature = "listen", feature = "group")
))]
#[test]
fn a_hold_a_callbacks_reply_raised_ends_with_the_callback_and_holds_no_other_query() {
    use super::sim::addressed_beside;
    /// What the router's address had been sent, as the calls of the query ran.
    #[derive(Default)]
    struct Sent {
        before_the_first_reply: usize,
        after_the_first_reply: usize,
        at_the_second_call: usize,
        after_the_other_querys_reply: usize,
    }
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_query_replies_with_final(wz_session_core::policy::QueryRepliesWithFinal::On)
        .expect("a build carrying query-replies-with-final admits it on");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(under(&sim, &policy));
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = Arc::clone(&kept);
        declare(&engine, "demo/other/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        let calls = Arc::new(core::sync::atomic::AtomicUsize::new(0));
        let sent: Arc<Mutex<Sent>> = Arc::default();
        for keyexpr in ["demo/beside/**", "demo/beside/*"] {
            let (calls, sent, kept) = (Arc::clone(&calls), Arc::clone(&sent), Arc::clone(&kept));
            declare(&engine, keyexpr, move |engine, query, row| {
                let other = kept.lock().unwrap().expect("the kept query");
                let mut sent = sent.lock().unwrap();
                if calls.fetch_add(1, core::sync::atomic::Ordering::Relaxed) == 0 {
                    // The other thread's turn ends here, after this query raised no hold.
                    engine.hold_replies_beside(other, false);
                    sent.before_the_first_reply = addressed_beside(STAND_IN_AT);
                    reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
                    sent.after_the_first_reply = addressed_beside(STAND_IN_AT);
                } else {
                    sent.at_the_second_call = addressed_beside(STAND_IN_AT);
                    reply_kept(engine, other, "demo/other/a", b"other")
                        .expect("a reply to the kept query");
                    sent.after_the_other_querys_reply = addressed_beside(STAND_IN_AT);
                    reply_own(engine, query, row, b"two").expect("a reply on the query's own key");
                }
            });
        }
        sim.steps_until(&engine, 0, "the router to see the queryables", || {
            router.seen(|s| s.declares) >= 3
        });
        router.send(Command::Query(60, "demo/other/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let other = kept.lock().unwrap().expect("the kept query");
        assert!(
            engine.hold_replies_beside(other, true),
            "CONTROL: another thread's turn holds the link's replies"
        );
        router.send(Command::Query(61, "demo/beside/a"));
        sim.steps_until(&engine, 0, "the query's replies and its final", || {
            router.seen(|s| s.answers.len()) >= 4
        });
        engine.release_query(other);
        sim.steps_until(&engine, 0, "the kept query's final", || {
            router.seen(|s| s.answers.len()) >= 5
        });
        let sent = sent.lock().unwrap();
        assert_eq!(
            sent.before_the_first_reply, sent.after_the_first_reply,
            "CONTROL: the reply waits while its callback runs"
        );
        assert!(
            sent.at_the_second_call > sent.after_the_first_reply,
            "the first callback's reply left before the second callback started"
        );
        assert!(
            sent.after_the_other_querys_reply > sent.at_the_second_call,
            "another query's reply leaves while the second callback runs"
        );
        let of = |rid: u32| -> Vec<&'static str> {
            router.seen(|s| {
                s.answers
                    .iter()
                    .zip(&s.answer_ids)
                    .filter(|(_, id)| **id == rid)
                    .map(|(answer, _)| *answer)
                    .collect()
            })
        };
        assert_eq!(of(61), vec!["reply", "reply", "final"]);
        assert_eq!(of(60), vec!["reply", "final"]);
    });
}

/// A reply made by another thread by the row of a callback that returned, while a later callback
/// of the same query runs, raises the hold on its link's replies within that callback's turn: the
/// hold is let go of as that callback returns, the reply leaves before the query's Final, and no
/// hold is left on the link's replies past the query. The CONTROL is another thread's turn on the
/// link, which holds its replies as the query arrives. Turned red by a reply whose raised hold is
/// marked for a call that already ended, which no end lets go of.
#[cfg(all(
    feature = "std",
    feature = "query-replies-with-final",
    feature = "threads"
))]
#[test]
fn a_reply_by_a_returned_callbacks_row_leaves_no_hold_on_the_links_replies() {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_query_replies_with_final(wz_session_core::policy::QueryRepliesWithFinal::On)
        .expect("a build carrying query-replies-with-final admits it on");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(under(&sim, &policy));
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = Arc::clone(&kept);
        declare(&engine, "demo/other/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        let first: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let replied: Arc<Mutex<Option<Result<(), ReplyError>>>> = Arc::default();
        for keyexpr in ["demo/after/**", "demo/after/*"] {
            let (first, replied, kept) =
                (Arc::clone(&first), Arc::clone(&replied), Arc::clone(&kept));
            declare(&engine, keyexpr, move |engine, query, row| {
                let mut first = first.lock().unwrap();
                match *first {
                    None => {
                        // The other thread's turn ends here, after this query raised no hold.
                        let other = kept.lock().unwrap().expect("the kept query");
                        engine.hold_replies_beside(other, false);
                        *first = Some(row);
                    }
                    Some(returned) => {
                        let answered = reply_beside(engine, returned, query.keyexpr, b"after");
                        *replied.lock().unwrap() = Some(answered);
                    }
                }
            });
        }
        sim.steps_until(&engine, 0, "the router to see the queryables", || {
            router.seen(|s| s.declares) >= 3
        });
        router.send(Command::Query(62, "demo/other/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let other = kept.lock().unwrap().expect("the kept query");
        assert!(
            engine.hold_replies_beside(other, true),
            "CONTROL: another thread's turn holds the link's replies"
        );
        router.send(Command::Query(63, "demo/after/a"));
        sim.steps_until(&engine, 0, "the query's reply and its final", || {
            router.seen(|s| s.answer_ids.iter().filter(|id| **id == 63).count()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(
            *replied.lock().unwrap(),
            Some(Ok(())),
            "seed {seed:#x}: the reply by the returned callback's row is taken"
        );
        let of = |rid: u32| -> Vec<&'static str> {
            router.seen(|s| {
                s.answers
                    .iter()
                    .zip(&s.answer_ids)
                    .filter(|(_, id)| **id == rid)
                    .map(|(answer, _)| *answer)
                    .collect()
            })
        };
        assert_eq!(of(63), vec!["reply", "final"]);
        assert!(
            engine.hold_replies_beside(other, true),
            "seed {seed:#x}: no hold is left on the link's replies past the query"
        );
        engine.hold_replies_beside(other, false);
        engine.release_query(other);
        sim.steps_until(&engine, 0, "the kept query's final", || {
            of(62) == vec!["final"]
        });
    });
}

/// A query that reaches two queryables, one of which keeps it, sends its Final once, after the
/// kept query is let go of: the other call's end, and the dispatch's, leave the kept one holding
/// it. The CONTROL is the wait: with the query kept, only the other queryable's reply reaches the
/// router. Turned red by a Final sent as the first call or the dispatch lets go.
#[test]
fn a_query_one_of_two_queryables_keeps_sends_its_final_after_the_keep() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/keep2/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        declare(&engine, "demo/keep2/*", move |engine, query, row| {
            reply_own(engine, query, row, b"now").expect("a reply on the query's own key");
        });
        sim.steps_until(&engine, 0, "the router to see the queryables", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::Query(22, "demo/keep2/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some() && router.seen(|s| s.answers.len()) >= 1
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply"],
            "CONTROL: the kept query's Final waits for it"
        );
        let held = kept.lock().unwrap().take().expect("the kept query");
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
    });
}

/// Held to two Finals, a session that keeps two queries refuses the third: its callback never
/// runs, it is counted, and its Final alone answers it, so its requester is told the query is over
/// rather than left to its own timeout. zenoh-pico sends nothing for a query it cannot build (it
/// returns before any callback), a difference wz decides (docs/upstream-parity.md). A kept query
/// let go frees its row, and the next query is held again. The CONTROL is the two kept queries,
/// whose Finals wait while they are kept. Turned red by a refused Request answered with nothing,
/// or by one whose callback runs.
#[test]
fn a_query_past_the_rows_ends_with_a_final_without_a_callback() {
    each_seed(|seed| {
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(2)));
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/f/**", move |engine, _query, row| {
            let held = engine.keep_query(row).expect("room to keep the query");
            slot.lock()
                .unwrap()
                .push(held.expect("the query this callback answers"));
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        let held = || kept.lock().unwrap().len();
        router.send(Command::Query(1, "demo/f/a"));
        router.send(Command::Query(2, "demo/f/b"));
        sim.steps_until(&engine, 0, "the callbacks to keep two queries", || {
            held() == 2
        });
        sim.rest(&engine);
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "CONTROL: the kept queries' Finals wait"
        );
        router.send(Command::Query(3, "demo/f/c"));
        sim.steps_until(&engine, 0, "the third query to be refused", || {
            engine.queries_refused() >= 1 && router.seen(|s| s.answers.len()) >= 1
        });
        sim.rest(&engine);
        assert_eq!(held(), 2, "the third query's callback never runs");
        assert_eq!(
            engine.queries_refused(),
            1,
            "the third query is counted once"
        );
        assert_eq!(
            router.seen(|s| (s.answers.clone(), s.answer_ids.clone())),
            (REFUSED_ANSWERS.to_vec(), vec![3; 2]),
            "an Err that says why, then the refused query's Final, and the kept ones wait"
        );
        assert_eq!(
            router.seen(|s| s.responses.clone()),
            [Some(b"query past the limits".to_vec())],
            "the Err says why"
        );
        let finals = || {
            router.seen(|s| {
                let finals = s.answers.iter().filter(|answer| **answer == "final");
                finals.count()
            })
        };

        let first = kept.lock().unwrap().remove(0);
        engine.release_query(first);
        sim.steps_until(&engine, 0, "the first kept query's final", || finals() >= 2);
        router.send(Command::Query(4, "demo/f/d"));
        sim.steps_until(&engine, 0, "the freed row to hold the next query", || {
            held() == 2
        });

        let rest: Vec<QueryRow> = kept.lock().unwrap().drain(..).collect();
        for held in rest {
            engine.release_query(held);
        }
        sim.steps_until(&engine, 0, "the kept queries' finals", || finals() >= 4);
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["reply", "final", "final", "final", "final"],
            "a Final for each query: the refused one's and the three held"
        );
    });
}

/// A session of the build's own limits keeps twelve queries its callback answers none of, and
/// answers each once the callbacks returned, as the program comes to it: twelve replies, each with
/// its Final after it, and none refused. Turned red by a limit a dozen queries kept at once are
/// past, whose askers hear nothing of theirs.
#[test]
fn twelve_queries_kept_past_their_callbacks_are_each_answered() {
    const QUERIES: u32 = 12;
    if wz_session_core::caps::MAX_PENDING_FINALS < QUERIES as usize {
        // A build that states fewer rows keeps fewer.
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/twelve/**", move |engine, _query, row| {
            let held = engine.keep_query(row).expect("room to keep the query");
            slot.lock()
                .unwrap()
                .push(held.expect("the query this callback answers"));
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        for rid in 1..=QUERIES {
            router.send(Command::Query(rid, "demo/twelve/a"));
        }
        sim.steps_until(&engine, 0, "every query kept", || {
            kept.lock().unwrap().len() == QUERIES as usize
        });
        sim.rest(&engine);
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "CONTROL: nothing is answered while they are kept"
        );
        for row in core::mem::take(&mut *kept.lock().unwrap()) {
            reply_kept(&engine, row, "demo/twelve/a", b"late").expect("a reply past the callback");
            engine.release_query(row);
        }
        sim.rest(&engine);
        assert_eq!(engine.queries_refused(), 0);
        let whole = (1..=QUERIES).flat_map(|rid| [("reply", rid), ("final", rid)]);
        assert_eq!(
            router.seen(|s| {
                let ids = s.answer_ids.iter().copied();
                s.answers.iter().copied().zip(ids).collect::<Vec<_>>()
            }),
            whole.collect::<Vec<_>>(),
            "each query is answered and ended"
        );
        assert!(router.seen(|s| s.responses.iter().all(Option::is_none)));
    });
}

/// A member's query past those another member of its group keeps unanswered is answered with an Err
/// and its Final: the get hears why nothing answers it and ends, and does not wait out its time.
/// The CONTROL is the query kept, whose get hears nothing while it is. Turned red by a Final sent
/// alone (`GroupTx::refusal_taken`), which the get reads as an answer of nothing, or by an Err the
/// asker drops for the key it does not name.
#[cfg(all(
    feature = "group",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "threads",
    feature = "push"
))]
#[test]
fn a_query_past_those_a_member_of_the_group_keeps_is_answered_with_an_err() {
    use super::get::{ask, remote_get};
    use super::listen::host;
    use super::sim::SESSION_HOST;
    use super::world_group::open_member;
    use wz_capi_port::PeerLists;
    use wz_session_core::reply_sink::ReplyKind;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let asker = open_member(&sim, SESSION_HOST, 0xa1, |_| {});
        let keeper = open_member(&sim, host(4), 0xb2, |config| {
            config.limits =
                super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(1)));
        });
        let _handed = (sim.beside(&asker), sim.beside(&keeper));
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&keeper, "demo/member/**", move |engine, _query, row| {
            let held = engine.keep_query(row).expect("room to keep the query");
            slot.lock().unwrap().extend(held);
        });
        sim.turns_with_time(10, "the members to list each other", || {
            asker.group_member_zids() == [vec![0xb2; 4]]
                && keeper.group_member_zids() == [vec![0xa1; 4]]
        });
        sim.turns_to_rest();
        let (issued, held) = ask(&asker, "demo/member/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "one leg: the group");
        sim.turns_until("the member to keep the query", || {
            kept.lock().unwrap().len() == 1
        });
        let (issued, refused) = ask(&asker, "demo/member/b", &remote_get(), None);
        assert_eq!(issued, Ok(1), "one leg: the group");
        sim.turns_with_time(10, "the refused get to end", || {
            refused.lock().unwrap().ended
        });
        assert_eq!(keeper.queries_refused(), 1);
        assert_eq!(
            refused.lock().unwrap().replies,
            [(
                ReplyKind::Err,
                String::new(),
                b"query past the limits".to_vec()
            )],
            "why nothing answers it"
        );
        assert!(
            !held.lock().unwrap().ended && held.lock().unwrap().replies.is_empty(),
            "CONTROL: the kept query's get waits"
        );
        for row in core::mem::take(&mut *kept.lock().unwrap()) {
            keeper.release_query(row);
        }
        sim.turns_with_time(10, "the kept query's get to end", || {
            held.lock().unwrap().ended
        });
    });
}

/// A query refused for want of a row that no queryable of the session's would have been asked is
/// answered with its Final alone, as it is where a row is free: the session has no answer it kept
/// back. The CONTROL is the refused query a queryable would have been asked. Turned red by an Err
/// sent whatever the refused query's key reaches.
#[test]
fn a_refused_query_no_queryable_takes_ends_with_its_final_alone() {
    each_seed(|seed| {
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(1)));
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/taken/**", move |engine, _query, row| {
            let held = engine.keep_query(row).expect("room to keep the query");
            slot.lock()
                .unwrap()
                .push(held.expect("the query this callback answers"));
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(1, "demo/taken/a"));
        sim.steps_until(&engine, 0, "the callback to keep the one query", || {
            kept.lock().unwrap().len() == 1
        });
        router.send(Command::Query(2, "demo/elsewhere"));
        sim.steps_until(&engine, 0, "the unmatched query's end", || {
            router.seen(|s| !s.answers.is_empty())
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| (s.answers.clone(), s.answer_ids.clone())),
            (vec!["final"], vec![2]),
            "nothing the session holds was asked"
        );
        router.send(Command::Query(3, "demo/taken/b"));
        sim.steps_until(&engine, 0, "the refused query's end", || {
            router.seen(|s| s.answer_ids.contains(&3))
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["final", "reply", "final"],
            "CONTROL: a queryable would have been asked this one"
        );
        assert_eq!(engine.queries_refused(), 2, "each counted");
        for row in core::mem::take(&mut *kept.lock().unwrap()) {
            engine.release_query(row);
        }
        sim.rest(&engine);
        assert_eq!(engine.faces_up(), 1, "the link stays up");
    });
}

/// The Final of a query refused for want of a row carries the query's QoS in
/// zenoh's dialect and none in zenoh-pico's, as the Final of a query that held its row does
/// ([`a_finals_qos_extension_follows_the_sessions_wire_dialect`]): the one Final no row holds, so
/// the session and not its table of Finals gives it its QoS. The CONTROL is zenoh's, whose Final
/// carries the extension. Turned red by a refused query's Final written past the session's
/// dialect.
#[test]
fn a_refused_querys_final_follows_the_sessions_wire_dialect() {
    use wz_session_core::wire_dialect::WireDialect;
    let qos = wz_session_core::sample::QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        wz_session_core::qos::CongestionControl::Block,
        false,
    );
    each_seed(|seed| {
        for (dialect, carries) in [(WireDialect::Zenoh, true), (WireDialect::Pico, false)] {
            let limits =
                super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(1)));
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config().under(limits).spoken_in(dialect));
            let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
            let slot = kept.clone();
            declare(&engine, "demo/fr/**", move |engine, _query, row| {
                let held = engine.keep_query(row).expect("room to keep the query");
                slot.lock()
                    .unwrap()
                    .push(held.expect("the query this callback answers"));
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            router.send(Command::Query(1, "demo/fr/a"));
            sim.steps_until(&engine, 0, "the callback to keep the one query", || {
                kept.lock().unwrap().len() == 1
            });
            router.send(Command::QueryOf(2, "demo/fr/b", qos));
            sim.steps_until(&engine, 0, "the refused query's final", || {
                !router.seen(|s| s.final_headers.is_empty())
            });
            assert_eq!(engine.queries_refused(), 1, "the second query is refused");
            assert_eq!(
                router.seen(|s| {
                    s.final_headers
                        .iter()
                        .map(|header| header & 0x80 != 0)
                        .collect::<Vec<_>>()
                }),
                vec![carries],
                "{dialect:?}: whether the refused query's Final carries an extension"
            );
            let rest: Vec<QueryRow> = kept.lock().unwrap().drain(..).collect();
            for held in rest {
                engine.release_query(held);
            }
            sim.rest(&engine);
        }
    });
}

/// Held to two Finals, a session answers a frame of six queries whole: each query's Final leaves
/// before the next query of the frame is read, so none finds the rows taken by the Finals of the
/// queries before it. Every query reaches the callback, none is refused, and the router hears
/// each reply with its Final after it. Turned red by a Final a query's walk owes that waits in
/// its row for the end of the link's step, where the queries of one step past the rows are
/// refused with no callback and no Final.
#[test]
fn a_frame_of_more_queries_than_the_finals_held_is_answered_whole() {
    /// Three times the Finals the session holds.
    const QUERIES: u8 = 6;
    each_seed(|seed| {
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(2)));
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let asked: Arc<Mutex<u8>> = Arc::default();
        let count = asked.clone();
        declare(&engine, "demo/frame/**", move |engine, query, row| {
            *count.lock().unwrap() += 1;
            reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::QueryBatch(31, QUERIES, "demo/frame/a"));
        sim.steps_until(&engine, 0, "the frame's queries to be answered", || {
            router.seen(|s| s.answers.len()) >= 2 * usize::from(QUERIES)
                || engine.queries_refused() >= 1
        });
        sim.rest(&engine);
        assert_eq!(
            engine.queries_refused(),
            0,
            "no query of the frame is refused"
        );
        assert_eq!(
            *asked.lock().unwrap(),
            QUERIES,
            "every query of the frame reaches the callback"
        );
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["reply", "final"].repeat(usize::from(QUERIES)),
            "each query's Final follows its reply, before the next query's"
        );
    });
}

/// Held to two Finals, a session reads a frame of six queries while its link to the router takes
/// no bytes, as a router that reads slowly leaves it: no query of the frame is refused, each reaches
/// the callback, and once the link takes bytes again the router hears each reply with its Final
/// after it. The CONTROL is `a_frame_of_more_queries_than_the_finals_held_is_answered_whole`, the
/// same frame read while the link has room. Turned red by a Request refused for want of a row its
/// Final held while
/// the link had no room for it (`FinalHolds::arrive`), by a reply the reader dropped for room, or
/// by a Final left unsent.
#[cfg(wz_owes_answers)]
#[test]
fn a_frame_of_queries_read_while_the_link_has_no_room_is_answered_whole() {
    /// Three times the Finals the session holds.
    const QUERIES: u8 = 6;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf1),
                    ..asks
                })
                .under(lowered(|l| l.select_max_pending_finals(Quota::at_most(2))))
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let asked: Arc<Mutex<u8>> = Arc::default();
        let count = asked.clone();
        declare(&engine, "demo/full/**", move |engine, query, row| {
            *count.lock().unwrap() += 1;
            // A reply the link has no room for yet is the session's to send once it has.
            let _ = reply_own(engine, query, row, b"one");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::QueryBatch(41, QUERIES, "demo/full/a"));
        sim.steps_until(
            &engine,
            0,
            "the first query of the frame to be read",
            || *asked.lock().unwrap() >= 1 || engine.queries_refused() >= 1,
        );
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(
            engine.queries_refused(),
            0,
            "no query of the frame is refused"
        );
        assert_eq!(
            *asked.lock().unwrap(),
            QUERIES,
            "every query of the frame reaches the callback"
        );
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["reply", "final"].repeat(usize::from(QUERIES)),
            "each query's reply and Final reach the router, the Final after the reply"
        );
    });
}

/// Held to one Final, a session of a datagram link reads a frame of queries, then a datagram a
/// query, while its link has no room: it takes the first query alone and keeps none, the rest of
/// the frame in the datagram its link keeps and the other datagrams where they wait. Once the link
/// has room every query reaches the callback and is answered, in the order sent, none refused.
/// CONTROL: with no room the first query reaches the callback and the datagrams behind it wait.
/// Turned red by a read that goes on past the query that left the link owing
/// (`KeptRecords::takes_another` of a session that keeps none), which refuses the next one for
/// want of a row, and by a run of reads that goes on over the datagram kept
/// (`DirectSink::reads_on`), which never ends.
#[cfg(wz_owes_answers)]
#[test]
fn queries_read_with_no_room_are_left_in_their_datagrams_and_answered_in_order() {
    /// The queries of the frame, and those that come after it in a datagram each.
    const QUERIES: u8 = 4;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(
            &sim,
            lowered(|l| l.select_max_pending_finals(Quota::at_most(1))),
        );
        let asked: Arc<Mutex<u8>> = Arc::default();
        let count = asked.clone();
        declare(&engine, "demo/left/**", move |engine, query, row| {
            *count.lock().unwrap() += 1;
            let _ = reply_own(engine, query, row, b"one");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_datagram_room(STAND_IN_AT);
        router.send(Command::QueryBatch(1, QUERIES, "demo/left/a"));
        for rid in 1 + QUERIES..=2 * QUERIES {
            router.send(Command::Query(rid.into(), "demo/left/a"));
        }
        let mut steps = 0;
        sim.steps_until(&engine, 0, "steps with no room", || {
            steps += 1;
            steps > 20
        });
        assert_eq!(*asked.lock().unwrap(), 1, "CONTROL: the first query alone");
        assert!(
            sim.waiting_for_the_session() > 0,
            "the datagrams behind the frame wait where they came"
        );
        sim.give_datagram_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(engine.queries_refused(), 0, "no query is refused");
        assert_eq!(engine.replies_unheld(), 0, "nor a reply dropped");
        assert_eq!(*asked.lock().unwrap(), 2 * QUERIES, "every query is handed");
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["reply", "final"].repeat(usize::from(2 * QUERIES)),
            "each query's Final follows its reply, before the next query's"
        );
        assert_eq!(
            router.seen(|s| s.answer_ids.clone()),
            (1..=u32::from(2 * QUERIES))
                .flat_map(|rid| [rid, rid])
                .collect::<Vec<_>>(),
            "in the order sent"
        );
    });
}

/// A session of a datagram link whose one row is held by a query a callback keeps: `asks` sends the
/// stand-in's next query, and the kept one is let go of with the link out of room inside the read
/// of that query's last datagram, as another thread lets go of it between the read's questions
/// and the record. The query is left in its datagram, none handed and none refused, until the link
/// has room; then the kept query's Final leaves and the query is answered. `datagrams` is the
/// least the query takes, the CONTROL of one that crosses in fragments.
#[cfg(all(wz_owes_answers, not(wz_one_lock)))]
fn left_while_the_link_owes(seed: u64, datagrams: usize, asks: Command) {
    let sim = Sim::new(seed);
    let router = sim.stand_in(CatchAll::None);
    let engine = open_under(
        &sim,
        lowered(|l| l.select_max_pending_finals(Quota::at_most(1))),
    );
    let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
    let asked: Arc<Mutex<u8>> = Arc::default();
    let (slot, count) = (kept.clone(), asked.clone());
    declare(&engine, "demo/gap/**", move |engine, query, row| {
        *count.lock().unwrap() += 1;
        if query.keyexpr.ends_with("/kept") {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        } else {
            let _ = reply_own(engine, query, row, b"one");
        }
    });
    sim.steps_until(&engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    router.send(Command::Query(1, "demo/gap/kept"));
    sim.steps_until(&engine, 0, "the callback to keep the query", || {
        kept.lock().unwrap().is_some()
    });
    sim.rest(&engine);
    sim.withhold_datagram_room(STAND_IN_AT);
    router.send(asks);
    sim.turn();
    assert!(
        sim.waiting_for_the_session() >= datagrams,
        "CONTROL: the query takes {datagrams} datagrams at least"
    );
    let session = EngineHold::downgrade(&engine);
    let held = kept.clone();
    sim.beside_the_last_receive(move || {
        let row = held.lock().unwrap().take().expect("the kept query");
        session
            .upgrade()
            .expect("the session reading")
            .release_query(row);
    });
    let mut steps = 0;
    sim.steps_until(&engine, 0, "steps with no room", || {
        steps += 1;
        steps > 20
    });
    assert!(
        kept.lock().unwrap().is_none(),
        "CONTROL: the kept query is let go of inside the read"
    );
    assert_eq!(*asked.lock().unwrap(), 1, "the query is left unread");
    assert_eq!(engine.queries_refused(), 0, "and not refused");
    sim.give_datagram_room(STAND_IN_AT);
    sim.rest(&engine);
    assert_eq!(*asked.lock().unwrap(), 2, "the query is handed");
    assert_eq!(engine.queries_refused(), 0);
    assert_eq!(
        router.seen(|s| s.answers.clone()),
        ["final", "reply", "final"],
        "the kept query's Final, then the query's reply and Final"
    );
}

/// A query a read finds after another writer left its link owing, the read asked before whether it
/// goes on, is left in its datagram and answered once the link has room
/// (`left_while_the_link_owes`). Turned red by a Request handed whatever its link owes
/// (`DirectSink::leaves_request`), which is refused for want of the row the owed Final holds.
#[cfg(not(wz_one_lock))]
#[cfg(wz_owes_answers)]
#[test]
fn a_query_read_after_another_writer_left_the_link_owing_is_left_in_its_datagram() {
    each_seed(|seed| left_while_the_link_owes(seed, 1, Command::Query(2, "demo/gap/a")));
}

/// [`left_while_the_link_owes`] of a query that crosses in fragments: its last fragment is left in
/// its datagram, the fragments before it kept where the message is rejoined, and the query is
/// answered whole once the link has room. Turned red by a last fragment taken whatever its link
/// owes (`drive::leaves_request`).
#[cfg(not(wz_one_lock))]
#[cfg(wz_owes_answers)]
#[test]
fn a_fragmented_query_is_left_at_its_last_fragment_while_the_link_owes() {
    each_seed(|seed| left_while_the_link_owes(seed, 2, Command::QueryLong(2, "demo/gap/a", 2_500)));
}

/// While its link to the router takes no bytes, the session reads on past the query whose answers
/// its link owes, keeping the queries that follow, until they take more than a batch: then its
/// read stops, and the queries sent after it stay in the stream. None is refused. Once the link
/// takes bytes again every query reaches the callback and has its Final, in the order sent, and
/// the link stays up. CONTROL: the read keeps more than one query before it stops. Turned red by a
/// query past those kept refused, by a read that does not stop past
/// a batch (`DirectSink::takes_another`), or by a query left in the stream lost.
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
#[test]
fn queries_past_a_batch_kept_while_the_link_has_no_room_wait_in_the_stream_and_are_answered() {
    /// More queries than any batch of the build holds.
    const MOST: u32 = 8192;
    /// The queries sent once the read stopped, which stay in the stream.
    const PAST: u32 = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf6),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let asked: Arc<Mutex<u32>> = Arc::default();
        let count = asked.clone();
        declare(&engine, "demo/past/**", move |engine, query, row| {
            *count.lock().unwrap() += 1;
            let _ = reply_own(engine, query, row, b"one");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        let mut sent = 0;
        while !engine.reads_stopped_for_room() {
            assert!(sent < MOST, "the read stops past a batch");
            sent += 1;
            router.send(Command::Query(sent, "demo/past/a"));
            sim.turn();
            sim.steps_until(&engine, 0, "the query to be read", || {
                sim.waiting_for_the_session() == 0 || engine.reads_stopped_for_room()
            });
            assert_eq!(engine.queries_refused(), 0, "no query is refused");
        }
        assert!(
            sent > 2,
            "CONTROL: the read keeps more than one query before it stops"
        );
        for _ in 0..PAST {
            sent += 1;
            router.send(Command::Query(sent, "demo/past/a"));
        }
        let mut steps = 0;
        sim.steps_until(&engine, 0, "steps with the read stopped", || {
            steps += 1;
            steps > 20
        });
        assert!(
            sim.waiting_for_the_session() > 0,
            "the queries sent after the read stopped wait in the stream"
        );
        assert!(*asked.lock().unwrap() < sent, "and are not handed");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(engine.queries_refused(), 0, "no query refused");
        assert_eq!(
            *asked.lock().unwrap(),
            sent,
            "every query reaches the callback"
        );
        let finals = router.seen(|s| {
            s.answers
                .iter()
                .zip(s.answer_ids.iter())
                .filter(|(answer, _)| **answer == "final")
                .map(|(_, rid)| *rid)
                .collect::<Vec<_>>()
        });
        assert_eq!(
            finals,
            (1..=sent).collect::<Vec<_>>(),
            "every query has its Final, in the order sent"
        );
        assert_eq!(engine.faces_up(), 1, "the link stays up");
    });
}

/// Queries on a key past the longest the session names of its own (`caps::MAX_KEYEXPR_BYTES`), read
/// while a query before them is kept for what the link owes, stand behind it: none is handed while
/// it is kept, and once the link has room each is handed in the order sent. CONTROL: a short query
/// is kept when they come. Turned red by a query handed at once because the store cannot keep it
/// under its key (`DirectSink::keep_request`), which goes before the one kept.
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
#[test]
fn queries_behind_one_kept_are_handed_in_their_order_whatever_their_keys_length() {
    for key in long_order_keys() {
        each_seed(|seed| behind_one_kept(seed, None, |rid| Command::Query(rid, key)));
    }
}

/// [`queries_behind_one_kept_are_handed_in_their_order_whatever_their_keys_length`] of queries that
/// name such a key by the id of one the peer declared and the rest of it, which is composed to be
/// kept. Turned red as that is, by a room taken for a key of the session's own length alone, and by one
/// that is not made longer for a key past it (`parked::Room::keep`).
#[cfg(all(feature = "queryable", feature = "push"))]
#[cfg(wz_owes_answers)]
#[test]
fn queries_behind_one_kept_are_handed_in_their_order_though_their_key_is_composed() {
    for key in long_order_keys() {
        each_seed(|seed| {
            behind_one_kept(seed, Some(Command::DeclareKeyexpr(7, key)), |rid| {
                Command::QueryById(rid, 7, Some("/x"))
            });
        });
    }
}

/// Two keys under `demo/order/` longer than the session names of its own, the second past what a kept
/// query's room is taken for; in a build that reads none so long, one of its bound with the rest.
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
fn long_order_keys() -> Vec<&'static str> {
    use wz_session_core::caps::{MAX_KEYEXPR_BYTES, PEER_KEYS_RUN_LONGER};
    let lengths = if PEER_KEYS_RUN_LONGER {
        vec![MAX_KEYEXPR_BYTES + 150, 3_000]
    } else {
        vec![MAX_KEYEXPR_BYTES - "/x".len()]
    };
    let key = |len: usize| {
        let filled = "k".repeat(len - "demo/order/".len());
        &*Box::leak(format!("demo/order/{filled}").into_boxed_str())
    };
    lengths.into_iter().map(key).collect()
}

/// The body of the tests of queries behind one kept: short queries until the link's debt has one
/// kept, then `ask`'s, more than one read's run of them, then room.
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
fn behind_one_kept(seed: u64, before: Option<Command>, ask: impl Fn(u32) -> Command) {
    /// More queries than any batch of the build holds.
    const MOST: u32 = 8192;
    /// The queries sent behind the one kept, more than one read takes of a link.
    const BEHIND: u32 = 40;
    let sim = Sim::new(seed);
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let engine = sim.open_ip(
        sim.config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf6),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    let handed: Arc<Mutex<Vec<u32>>> = Arc::default();
    let into = handed.clone();
    declare(&engine, "demo/order/**", move |engine, query, row| {
        into.lock().unwrap().push(row.rid);
        let _ = reply_own(engine, query, row, b"one");
    });
    sim.steps_until(&engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    if let Some(before) = before {
        router.send(before);
    }
    sim.rest(&engine);
    sim.withhold_room(STAND_IN_AT);
    let all_handed = || handed.lock().unwrap().len();
    let mut sent = 0;
    while all_handed() == sent as usize {
        assert!(sent < MOST, "a link of no room has a query kept");
        sent += 1;
        router.send(Command::Query(sent, "demo/order/a"));
        sim.turn();
        sim.steps_until(&engine, 0, "the query to be read", || {
            sim.waiting_for_the_session() == 0
        });
    }
    let answered = all_handed();
    assert_eq!(
        answered + 1,
        sent as usize,
        "CONTROL: the last sent is kept"
    );
    for _ in 0..BEHIND {
        sent += 1;
        router.send(ask(sent));
        sim.turn();
        sim.steps_until(&engine, 0, "the query to be read or left", || {
            sim.waiting_for_the_session() == 0 || engine.reads_stopped_for_room()
        });
    }
    assert_eq!(
        *handed.lock().unwrap(),
        (1..=answered as u32).collect::<Vec<_>>(),
        "none is handed while the one before it is kept (seed {seed:#x})"
    );
    sim.give_room(STAND_IN_AT);
    sim.rest(&engine);
    assert_eq!(engine.queries_refused(), 0, "none refused");
    assert_eq!(
        *handed.lock().unwrap(),
        (1..=sent).collect::<Vec<_>>(),
        "each is handed, in the order sent (seed {seed:#x})"
    );
    assert_eq!(engine.faces_up(), 1, "the link stays up");
}

/// A query a link that owes answers brings while other reads hold the room for those they were let
/// on to is left where the link holds it, the read stopped at it, though the queries kept take less than a
/// batch; once the link takes bytes again it reaches the callback and has its Final after those
/// before it. CONTROL: the query before it, read with that room free, is kept. Turned red by a query
/// read with no room taken for it (`DirectSink::leaves_request`), which is kept past the store or
/// refused.
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
#[test]
fn a_query_with_no_room_beside_other_reads_waits_in_the_stream_and_is_answered() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf6),
                    ..asks
                })
                .with(|config| CoopConfig {
                    tx_queue: super::one_batch_a_lane(config.tx_queue),
                    ..config
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let asked: Arc<Mutex<u32>> = Arc::default();
        let count = asked.clone();
        declare(&engine, "demo/beside/**", move |engine, query, row| {
            *count.lock().unwrap() += 1;
            let _ = reply_own(engine, query, row, b"one");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        for rid in [1, 2] {
            router.send(Command::Query(rid, "demo/beside/a"));
            sim.turn();
            sim.steps_until(&engine, 0, "the query to be read", || {
                sim.waiting_for_the_session() == 0
            });
        }
        assert_eq!(
            *asked.lock().unwrap(),
            1,
            "CONTROL: the first is answered, and the second kept behind its answer"
        );
        assert!(!engine.reads_stopped_for_room(), "CONTROL: read on");
        let beside = engine.rooms_of_other_reads();
        assert!(!beside.is_empty(), "CONTROL: room beside the kept");
        router.send(Command::Query(3, "demo/beside/a"));
        sim.turn();
        sim.steps_until(&engine, 0, "the read to stop", || {
            engine.reads_stopped_for_room()
        });
        router.send(Command::Query(4, "demo/beside/a"));
        let mut steps = 0;
        sim.steps_until(&engine, 0, "steps with the read stopped", || {
            steps += 1;
            steps > 20
        });
        assert!(
            sim.waiting_for_the_session() > 0,
            "the query after the one left waits in the stream"
        );
        assert_eq!(*asked.lock().unwrap(), 1, "and none is handed");
        drop(beside);
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(*asked.lock().unwrap(), 4, "every query is handed");
        assert_eq!(engine.queries_refused(), 0, "none refused");
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            [["reply", "final"]; 4].concat(),
            "each with its reply and its Final"
        );
        assert_eq!(
            router.seen(|s| s.answer_ids.clone()),
            [1, 1, 2, 2, 3, 3, 4, 4],
            "in the order sent"
        );
        assert_eq!(engine.faces_up(), 1, "the link stays up");
    });
}

/// A session whose queryable answered the router's query `rid` with replies of several fragments each,
/// as many as it was told went, on a link whose stack was full and is read a byte a microsecond from here
/// on: with room for one frame at a step of a millisecond, and never for a whole reply.
#[cfg(all(wz_owes_answers, wz_runtime_link_owes))]
fn holding_long_replies(
    sim: &Sim,
    rid: u32,
) -> (super::sim::StandIn, EngineHold<super::sim::IpEngine>, usize) {
    use wz_session_core::session_init_params::TxQueueConf;
    /// Past the bytes the stack is read of in a step, and past a frame.
    const LEN: usize = 1_500;
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let engine = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                tx_queue: TxQueueConf {
                    wait_before_close_us: 5_000_000,
                    expiry_keeps_session: true,
                    ..config.tx_queue
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf5),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    let told: Arc<Mutex<Option<usize>>> = Arc::default();
    let into = told.clone();
    declare(&engine, "demo/long/**", move |engine, query, row| {
        let made = (0..u16::MAX).take_while(|_| reply_own(engine, query, row, &[7; LEN]).is_ok());
        *into.lock().unwrap() = Some(made.count());
    });
    sim.steps_until(&engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    sim.rest(&engine);
    sim.fill_stack_of(STAND_IN_AT, None);
    router.send(Command::Query(rid, "demo/long/a"));
    sim.steps_until(&engine, 0, "the callback to return", || {
        told.lock().unwrap().is_some()
    });
    let went = told.lock().unwrap().expect("what it was told");
    assert!(went > 0, "CONTROL: a reply is held");
    assert_eq!(heard_of(&router, rid), (0, 0, 0), "CONTROL: none left");
    sim.read_full_stack_at(Some(1));
    (router, engine, went)
}

/// Step `engine` and the clock a millisecond at a time until `done`, for less than the wait of a send:
/// whether it came to that.
#[cfg(all(wz_owes_answers, wz_runtime_link_owes))]
fn steps_of_a_ms(sim: &Sim, engine: &super::sim::IpEngine, done: impl Fn() -> bool) -> bool {
    (0..2_000).any(|_| {
        SessionDrive::step_once(engine, 1).expect("the session steps");
        sim.clock().advance_ms(1);
        sim.turn();
        done()
    })
}

/// A reply the session holds for its link, longer than the room the link has at any one time, goes on
/// from the fragment that found none, so each reply its program was told went reaches the peer that
/// asked, and its Final behind them. The CONTROL is a chain that stopped. Turned red by a held reply begun again at each room, which sends its
/// first fragment for as long as the link stands and the reply never (`Session::write_owed`, the name
/// of its sends).
#[cfg(all(wz_owes_answers, wz_runtime_link_owes))]
#[test]
fn a_held_reply_longer_than_its_links_room_goes_on_where_it_stopped() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine, went) = holding_long_replies(&sim, 7);
        let stopped = std::cell::Cell::new(false);
        let ends = steps_of_a_ms(&sim, &engine, || {
            stopped.set(stopped.get() || engine.keeps_an_answer());
            heard_of(&router, 7).2 == 1
        });
        assert!(ends, "the answer ends (seed {seed:#x})");
        assert!(stopped.get(), "CONTROL: a chain stopped (seed {seed:#x})");
        // One reply was refused to its maker, which the Err says.
        assert_eq!(heard_of(&router, 7), (went, 1, 1), "seed {seed:#x}");
    });
}

/// A put that waits for its link's room under the link's place, where nothing makes a held reply go on
/// meanwhile, is sent though the link keeps a chain of one, and the reply is sent whole after it. The
/// CONTROL is the chain kept as the put is made. Turned red by a chain that holds the put back until its
/// wait is spent (`Session::on_dial`).
#[cfg(all(wz_owes_answers, wz_runtime_link_owes, wz_one_link, feature = "push"))]
#[test]
fn a_put_that_waits_at_its_link_is_not_held_back_by_a_held_replys_chain() {
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    let blocking = PublishOptions::put().with_congestion_control(CongestionControl::Block);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine, went) = holding_long_replies(&sim, 7);
        assert!(
            steps_of_a_ms(&sim, &engine, || engine.keeps_an_answer()),
            "CONTROL: a chain is kept (seed {seed:#x})"
        );
        engine
            .publish_on_wire_all("demo/beside", &WireKey::literal(), b"beside", &blocking)
            .expect("a put on a link that is read is sent");
        assert!(
            steps_of_a_ms(&sim, &engine, || heard_of(&router, 7).2 == 1),
            "the answer ends (seed {seed:#x})"
        );
        assert_eq!(heard_of(&router, 7), (went, 1, 1), "seed {seed:#x}");
        assert_eq!(router.seen(|s| s.samples.len()), 1, "seed {seed:#x}");
    });
}

/// A link whose read stopped for room stands for as long as its peer lives, many leases with nothing
/// of it read, by either of what tells of it: the peer still sends, or what it was sent before
/// goes down as it reads. CONTROL: the read stays stopped meanwhile. Once the peer does neither the
/// link ends within two of its leases, though what it sent waits unread still. Turned red by a
/// lease judged by what was read alone, by one that hears a peer whose input waits unread
/// (`Session::step_front`), or by a count that leaves out either
/// (`wz_runtime_coop`'s `LinkSession::hear_counted`).
#[cfg(all(feature = "queryable", wz_owes_answers, wz_runtime_link_owes))]
#[test]
fn a_link_whose_read_stopped_stands_while_its_peer_lives() {
    use super::ROUTER_LEASE_MS;
    use wz_session_core::session_init_params::TxQueueConf;
    /// More queries than any batch of the build holds.
    const MOST: u32 = 8192;
    /// Past every span of the test: neither this session's lease nor its wait for room ends in it.
    const LONG_MS: u64 = 100 * ROUTER_LEASE_MS;
    const STEP_MS: u32 = 500;
    /// More bytes than the peer reads in the test, at one in a millisecond.
    const PAST_THE_LEASES: usize = 100_000;
    for sends in [true, false] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let engine = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        lease_ms: LONG_MS,
                        tx_queue: TxQueueConf {
                            wait_before_close_us: LONG_MS * 1_000,
                            ..config.tx_queue
                        },
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xf9),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            declare(&engine, "demo/lives/**", move |engine, query, row| {
                let _ = reply_own(engine, query, row, b"one");
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            if sends {
                sim.withhold_room(STAND_IN_AT);
            } else {
                // Whatever its peer reads below, the stack takes nothing, so the read stays stopped.
                sim.fill_stack_of(STAND_IN_AT, None);
                sim.overfill_stack(PAST_THE_LEASES);
            }
            let mut sent = 0;
            while !engine.reads_stopped_for_room() {
                assert!(sent < MOST, "the read stops past a batch");
                sent += 1;
                router.send(Command::Query(sent, "demo/lives/a"));
                sim.turn();
                sim.steps_until(&engine, 0, "the query to be read", || {
                    sim.waiting_for_the_session() == 0 || engine.reads_stopped_for_room()
                });
            }
            if !sends {
                router.freeze();
                sim.read_full_stack_at(Some(1_000));
            }
            let from_us = sim.clock().now_us();
            let leases = || (sim.clock().now_us() - from_us) / (ROUTER_LEASE_MS * 1_000);
            sim.steps_with_time(&engine, STEP_MS, "five leases of the peer", || {
                leases() >= 5
            });
            assert_eq!(engine.faces_up(), 1, "sends={sends} (seed {seed:#x})");
            assert!(engine.reads_stopped_for_room(), "CONTROL: nothing was read");
            router.freeze();
            if !sends {
                sim.read_full_stack_at(None);
            }
            let from_us = sim.clock().now_us();
            sim.steps_with_time(&engine, STEP_MS, "the link of a peer that stopped", || {
                engine.faces_up() == 0
            });
            let took_ms = (sim.clock().now_us() - from_us) / 1_000;
            assert!(
                took_ms <= 2 * ROUTER_LEASE_MS + 2 * u64::from(STEP_MS),
                "ended {took_ms} ms after it stopped, sends={sends} (seed {seed:#x})"
            );
        });
    }
}

/// A query longer than any the session keeps, read while its link has no room, is not answered with
/// its Final alone, which would tell its requester that nothing answers: its last fragment stays in
/// the stream, and it reaches the callback once the link has room, after the queries read before it
/// and before the one behind it, each with its reply and its Final. CONTROL: with no room the
/// queries answered are those sent until the link owed, and the one after them is kept. Turned red
/// by a query refused for its length (`DirectSink::leaves_request`), by a read that goes on past
/// one left (`owed::Debts::leaves_one`), or by one handed before the queries kept.
#[cfg(all(feature = "grow-with-peers", wz_owes_answers, not(wz_one_lock)))]
#[test]
fn a_query_too_long_to_keep_waits_in_the_stream_and_is_answered_in_its_turn() {
    a_long_query_waits_its_turn(|policy| policy);
}

/// [`a_long_query_waits_its_turn`] of a session whose links' fragments are rejoined in Routers.
#[cfg(all(
    feature = "grow-with-peers",
    feature = "reassembly-router",
    wz_owes_answers,
    not(wz_one_lock)
))]
#[test]
fn a_query_too_long_to_keep_waits_its_turn_where_routers_rejoin_it() {
    a_long_query_waits_its_turn(super::in_routers);
}

/// The body of [`a_query_too_long_to_keep_waits_in_the_stream_and_is_answered_in_its_turn`], its
/// session opened under what `under` makes of its policy.
#[cfg(all(feature = "grow-with-peers", wz_owes_answers, not(wz_one_lock)))]
fn a_long_query_waits_its_turn(under: fn(SessionPolicy) -> SessionPolicy) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let config = sim
            .config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf7),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let policy = under(crate::engine::resolve_policy(&config));
        let none = crate::OpenKeyIds::none();
        let engine = sim
            .open_ip_keyed(super::sim::SESSION_HOST, config, policy, none)
            .expect("the session opens");
        let asked: Arc<Mutex<Vec<usize>>> = Arc::default();
        let lengths = asked.clone();
        declare(&engine, "demo/long/**", move |engine, query, row| {
            lengths
                .lock()
                .unwrap()
                .push(query.parameters.map_or(0, <[u8]>::len));
            let _ = reply_own(engine, query, row, b"one");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        // The answers the link's own buffers take leave it owing none, so the queries are sent one by
        // one until it owes.
        let mut answered = 0;
        while !engine.owes_answers_room() {
            assert!(answered < 8192, "a link of no room owes its answers");
            answered += 1;
            router.send(Command::Query(answered, "demo/long/a"));
            sim.turn();
            sim.steps_until(&engine, 0, "the query to be read", || {
                sim.waiting_for_the_session() == 0 || engine.owes_answers_room()
            });
        }
        let handed = vec![0; answered as usize];
        let long = crate::engine::KEPT_RECORD_BYTES + 1;
        router.send(Command::Query(answered + 1, "demo/long/a"));
        router.send(Command::QueryLong(answered + 2, "demo/long/a", long));
        router.send(Command::Query(answered + 3, "demo/long/a"));
        sim.steps_until(&engine, 0, "the read to stop at the long query", || {
            engine.reads_stopped_for_room()
        });
        let mut steps = 0;
        sim.steps_until(&engine, 0, "steps with the read stopped", || {
            steps += 1;
            steps > 20
        });
        assert_eq!(
            *asked.lock().unwrap(),
            handed,
            "CONTROL: the queries answered before the link owed alone"
        );
        assert_eq!(engine.queries_refused(), 0, "none is refused");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(
            *asked.lock().unwrap(),
            [&handed[..], &[0, long, 0]].concat(),
            "every query reaches the callback, the long one whole"
        );
        assert_eq!(engine.queries_refused(), 0);
        let answers = router.seen(|s| {
            let ids = s.answer_ids.iter().copied();
            s.answers.iter().copied().zip(ids).collect::<Vec<_>>()
        });
        let whole = (1..=answered + 3).flat_map(|rid| [("reply", rid), ("final", rid)]);
        assert_eq!(answers, whole.collect::<Vec<_>>(), "in the order asked");
        assert_eq!(engine.faces_up(), 1, "the link stays up");
    });
}

/// While every query row is held by a query the callback keeps and the link to the router takes
/// no bytes, a query that finds no row is refused, its Err and its Final waiting in its face's place, and the
/// read stops until that Final is sent: the queries after it stay in the stream, none refused, no
/// Final dropped. Once the link takes bytes again each query past the rows is refused in its turn,
/// its Err once and its Final after it leaving before the next is read, in the order sent; once the kept queries are let go
/// of their Finals leave too. CONTROL: with room, the query past the rows is refused and its Final
/// sent at once. Turned red by a read that goes on past a refused Final it cannot send (Finals
/// past the one a link's place keeps, dropped), or by a Final lost.
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
#[test]
fn with_every_row_held_and_no_room_each_refused_final_leaves_in_order_once_the_link_frees() {
    /// More queries than the session has rows.
    const MOST: u32 = 1024;
    /// The queries sent past the rows while the link takes no bytes.
    const PAST: u32 = 12;
    /// The rows the session holds for queries.
    const ROWS: usize = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf7),
                    ..asks
                })
                .under(lowered(|l| {
                    l.select_max_pending_finals(Quota::at_most(ROWS))
                }))
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/over/**", move |engine, _query, row| {
            if let Some(row) = engine.keep_query(row).expect("room to keep the query") {
                slot.lock().unwrap().push(row);
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        let finals = || {
            router.seen(|s| {
                s.answers
                    .iter()
                    .zip(s.answer_ids.iter())
                    .filter(|(answer, _)| **answer == "final")
                    .map(|(_, rid)| *rid)
                    .collect::<Vec<_>>()
            })
        };
        let mut sent = 0;
        while engine.queries_refused() == 0 {
            assert!(sent < MOST, "a query past the rows is refused");
            sent += 1;
            router.send(Command::Query(sent, "demo/over/a"));
            sim.turn();
            sim.rest(&engine);
        }
        let rows = sent - 1;
        assert_eq!(
            finals(),
            [sent],
            "CONTROL: the refused query's Final is sent at once"
        );
        sim.withhold_room(STAND_IN_AT);
        for _ in 0..PAST {
            sent += 1;
            router.send(Command::Query(sent, "demo/over/a"));
        }
        let mut steps = 0;
        sim.steps_until(&engine, 0, "steps with the link taking no bytes", || {
            steps += 1;
            steps > 20
        });
        assert!(
            engine.reads_stopped_for_room(),
            "the read stops at a refused query whose Final waits"
        );
        assert!(
            engine.queries_refused() < u64::from(PAST) + 1,
            "the queries after it are not read"
        );
        assert_eq!(engine.replies_unheld(), 0, "no Final is dropped");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(
            engine.queries_refused(),
            u64::from(PAST) + 1,
            "each query past the rows is refused"
        );
        assert_eq!(
            finals(),
            (rows + 1..=sent).collect::<Vec<_>>(),
            "each refused query's Final, in the order sent"
        );
        assert_eq!(
            router.seen(|s| {
                let ids = s.answer_ids.iter().copied();
                s.answers.iter().copied().zip(ids).collect::<Vec<_>>()
            }),
            (rows + 1..=sent)
                .flat_map(|rid| REFUSED_ANSWERS.into_iter().map(move |answer| (answer, rid)))
                .collect::<Vec<_>>(),
            "each one's Err, once, before its Final"
        );
        let held = core::mem::take(&mut *kept.lock().unwrap());
        assert_eq!(
            held.len(),
            rows as usize,
            "the callback keeps each row's query"
        );
        for row in held {
            engine.release_query(row);
        }
        sim.rest(&engine);
        let mut every = finals();
        every.sort_unstable();
        assert_eq!(
            every,
            (1..=sent).collect::<Vec<_>>(),
            "every query has its Final once"
        );
        assert_eq!(engine.replies_unheld(), 0, "none dropped");
        assert_eq!(engine.faces_up(), 1, "the link stays up");
    });
}

/// The thread that holds the send place of the face at row `face` of `engine`, the hold taken and
/// told over `held`, and let go of once `go` says so or ten seconds passed: whether `go` said
/// so, `None` where the place held no link. Built where the engine's hold of a send place is
/// (`Session::holding_the_send_place_of`): a debug build on `std`'s locks and threads.
#[cfg(all(
    feature = "std",
    feature = "threads",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    wz_owes_answers,
    wz_face_places,
    debug_assertions
))]
fn hold_until_told<'s>(
    scope: &'s std::thread::Scope<'s, '_>,
    engine: &'s super::sim::IpEngine,
    face: usize,
    held: std::sync::mpsc::Sender<()>,
    go: std::sync::mpsc::Receiver<()>,
) -> std::thread::ScopedJoinHandle<'s, Option<bool>> {
    scope.spawn(move || {
        engine.holding_the_send_place_of(face, || {
            let _ = held.send(());
            go.recv_timeout(std::time::Duration::from_secs(10)).is_ok()
        })
    })
}

/// While every query row is held and another send holds the face's send place, a query that
/// finds no row is refused and the read does not wait for the place: its Final is kept in the
/// face's mark, the read returns and stops, and nothing leaves while the place is held. Once the
/// place is let go of, the Final leaves once, after the Final refused before it and before the
/// Finals of the queries the rows hold, which leave as the program lets them go. CONTROL: with
/// the place free, the query past the rows is refused and its Final sent at once. Turned red by a
/// read that waits for the held place (the step never returns while it is held, and the holder is
/// let go of by its own timeout), a Final sent past the holder or never, or one sent twice.
#[cfg(all(
    feature = "std",
    feature = "threads",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    wz_owes_answers,
    wz_face_places,
    debug_assertions
))]
#[test]
fn a_refused_querys_final_waits_in_its_faces_mark_while_another_send_holds_the_place() {
    /// More queries than the session has rows.
    const MOST: u32 = 1024;
    /// The rows the session holds for queries.
    const ROWS: usize = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf6),
                    ..asks
                })
                .under(lowered(|l| {
                    l.select_max_pending_finals(Quota::at_most(ROWS))
                }))
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/held/**", move |engine, _query, row| {
            if let Some(row) = engine.keep_query(row).expect("room to keep the query") {
                slot.lock().unwrap().push(row);
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        let finals = || {
            router.seen(|s| {
                s.answers
                    .iter()
                    .zip(s.answer_ids.iter())
                    .filter(|(answer, _)| **answer == "final")
                    .map(|(_, rid)| *rid)
                    .collect::<Vec<_>>()
            })
        };
        let mut sent = 0;
        while engine.queries_refused() == 0 {
            assert!(sent < MOST, "a query past the rows is refused");
            sent += 1;
            router.send(Command::Query(sent, "demo/held/a"));
            sim.turn();
            sim.rest(&engine);
        }
        let rows = sent - 1;
        assert_eq!(
            finals(),
            [sent],
            "CONTROL: the refused query's Final is sent at once"
        );
        let session = &*engine;
        std::thread::scope(|scope| {
            let (held, holding) = std::sync::mpsc::channel();
            let (go, told) = std::sync::mpsc::channel();
            let holder = hold_until_told(scope, session, 0, held, told);
            holding
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the holder holds the face's place");
            sent += 1;
            router.send(Command::Query(sent, "demo/held/a"));
            sim.turn();
            sim.steps_until(&engine, 0, "the query past the rows to be refused", || {
                engine.queries_refused() == 2
            });
            let mut steps = 0;
            sim.steps_until(&engine, 0, "steps with the place held", || {
                steps += 1;
                steps > 20
            });
            assert!(
                engine.reads_stopped_for_room(),
                "the read stops at the refused query whose Final the face keeps"
            );
            assert_eq!(
                finals(),
                [sent - 1],
                "nothing leaves while the place is held"
            );
            go.send(()).expect("the holder waits to be told");
            assert_eq!(
                holder.join().expect("the holder"),
                Some(true),
                "the place was held until the test let it go"
            );
        });
        sim.rest(&engine);
        assert_eq!(
            finals(),
            [sent - 1, sent],
            "the kept Final leaves once the place is let go of, once, after the one before it"
        );
        assert_eq!(engine.replies_unheld(), 0, "no Final is dropped");
        let held = core::mem::take(&mut *kept.lock().unwrap());
        assert_eq!(
            held.len(),
            rows as usize,
            "the callback keeps each row's query"
        );
        for row in held {
            engine.release_query(row);
        }
        sim.rest(&engine);
        let every = finals();
        assert_eq!(
            every.get(..2),
            Some(&[sent - 1, sent][..]),
            "the refused queries' Finals leave before those the rows held"
        );
        let mut every = every;
        every.sort_unstable();
        assert_eq!(
            every,
            (1..=sent).collect::<Vec<_>>(),
            "every query has its Final once"
        );
        assert_eq!(engine.faces_up(), 1, "the link stays up");
    });
}

/// A Final left owed goes on the link its query came in on alone, by the generation that link's
/// placing wrote in the face's row: one of another generation goes on no link of the row, and once
/// the link is lost the row holds no generation, so the lost link's own Final goes on none either,
/// nor does one of the session's own get, whose generation is no link's. CONTROL: the link's own
/// Final goes on it while it is up. Turned red by a loss that leaves the generation in the row
/// (`DirectIo::lose`), or a row of no link read as one whose generation is zero
/// (`DirectFace::answers_unsent`).
#[cfg(wz_owes_answers)]
#[test]
fn an_owed_final_goes_on_the_link_its_query_came_on_until_that_link_is_lost() {
    use wz_session_core::query_plane::LOCAL_QUERY;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf4),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        sim.rest(&engine);
        assert_eq!(engine.faces_up(), 1, "CONTROL: the link is up");
        let (link, _) = engine.answers_on_link(0, [LOCAL_QUERY; 2]);
        assert_ne!(link, LOCAL_QUERY, "a link has a generation of its own");
        assert_eq!(
            engine.answers_on_link(0, [link, link + 1]),
            (link, [true, false]),
            "the link's own Final goes on it, another link's does not"
        );
        router.send(Command::Close);
        sim.steps_until_closed(&engine, "the link's end to end the session");
        assert_eq!(
            engine.faces_up(),
            0,
            "CONTROL: the session ended with its link"
        );
        assert_eq!(
            engine.answers_on_link(0, [link, LOCAL_QUERY]),
            (LOCAL_QUERY, [false, false]),
            "nothing goes on the link the row lost"
        );
    });
}

/// The Finals the session owes its links are bounded by its rows for queries, whichever link stops
/// taking bytes: a Final left unsent keeps its query's place in the quota, so a second link's
/// queries take no row the first link's unsent Finals hold and are refused instead, each answered
/// by its Err and its Final. The first link's kept queries are let go of in a callback the second link's
/// query makes, on the thread that reads the session, where a Final waits for no room. Once the
/// first link takes bytes again every query has its Final once and none is dropped. CONTROL: the
/// first link's Finals have not reached its peer while it takes no bytes, no wait for room moved
/// the clock, and the second link's queries take every row once those Finals have left. Turned red
/// by a Final left unsent that lets its row's place in the quota go: the second link's queries
/// then take the rows the first link's Finals held, and each link that stops in turn adds as many
/// unsent Finals again.
#[cfg(all(feature = "queryable", feature = "listen"))]
#[cfg(wz_owes_answers)]
#[test]
fn a_link_takes_no_row_that_another_links_unsent_finals_hold() {
    /// The rows the session holds for queries.
    const ROWS: u32 = 6;
    /// Where the second face's peer accepts, beside the first stand-in's address.
    const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let second = sim.tcp_stand_in(SECOND_AT, 0xc8, CatchAll::None);
        let base = sim.config();
        let engine = sim.open_ip(
            base.with(|config| CoopConfig {
                // A lane of one batch, as a link of the arena holds whatever its queue says: the first
                // link's Finals find no room behind it where a link has lanes of its own too.
                tx_queue: wz_session_core::session_init_params::TxQueueConf {
                    sizes: [1; wz_session_core::qos::Priority::NUM],
                    ..config.tx_queue
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf9),
                ..asks
            })
            .under(lowered(|l| {
                l.select_max_pending_finals(Quota::at_most(ROWS as usize))
            }))
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        engine
            .attach_face(&format!("tcp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.steps_until(&engine, 0, "both faces to be up", || engine.faces_up() == 2);
        let kept: Arc<Mutex<Vec<(bool, QueryRow)>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/turn/**", move |engine, query, row| {
            let of_second = query.keyexpr.ends_with("/b");
            let let_go = if of_second {
                let mut kept = slot.lock().unwrap();
                let (of_this, of_first) = kept.drain(..).partition(|(of_second, _)| *of_second);
                *kept = of_this;
                of_first
            } else {
                Vec::new()
            };
            for (_, row) in let_go {
                engine.release_query(row);
            }
            if let Some(row) = engine.keep_query(row).expect("room to keep the query") {
                slot.lock().unwrap().push((of_second, row));
            }
        });
        sim.steps_until(
            &engine,
            0,
            "the first stand-in to see the queryable",
            || first.seen(|s| s.declares) >= 1,
        );
        sim.rest(&engine);
        let finals = |stand_in: &super::sim::StandIn| {
            let mut rids = stand_in.seen(|s| {
                s.answers
                    .iter()
                    .zip(s.answer_ids.iter())
                    .filter(|(answer, _)| **answer == "final")
                    .map(|(_, rid)| *rid)
                    .collect::<Vec<_>>()
            });
            rids.sort_unstable();
            rids
        };
        let kept_of = |of_second: bool| {
            kept.lock()
                .unwrap()
                .iter()
                .filter(|(of, _)| *of == of_second)
                .count()
        };
        for rid in 1..ROWS {
            first.send(Command::Query(rid, "demo/turn/a"));
        }
        sim.steps_until(
            &engine,
            0,
            "every row but one kept by the first link's queries",
            || kept_of(false) == ROWS as usize - 1,
        );
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        let withheld_ms = engine.now_ms();
        second.send(Command::Query(1, "demo/turn/b"));
        sim.steps_until(
            &engine,
            0,
            "the second link's query to let go of the first link's",
            || kept_of(true) == 1 && kept_of(false) == 0,
        );
        let mut steps = 0;
        sim.steps_until(
            &engine,
            0,
            "steps with the first link taking no bytes",
            || {
                steps += 1;
                steps > 20
            },
        );
        assert!(
            finals(&first).is_empty(),
            "CONTROL: the first link's Finals wait for its room"
        );
        assert_eq!(
            engine.now_ms(),
            withheld_ms,
            "CONTROL: no Final waited for room"
        );
        for rid in 2..=ROWS {
            second.send(Command::Query(rid, "demo/turn/b"));
        }
        sim.steps_until(
            &engine,
            0,
            "each query of the second link kept or refused",
            || kept_of(true) + finals(&second).len() == ROWS as usize,
        );
        let taken = kept_of(true);
        assert!(
            taken < ROWS as usize,
            "the second link's queries took {taken} rows, as many as the first link's unsent \
             Finals hold"
        );
        assert_eq!(
            engine.queries_refused(),
            u64::from(ROWS) - taken as u64,
            "each query of the second link past the free rows is refused"
        );
        assert_eq!(engine.replies_unheld(), 0, "no Final is dropped");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(
            finals(&first),
            (1..ROWS).collect::<Vec<_>>(),
            "the first link's Finals, each once"
        );
        let more = ROWS - taken as u32;
        for rid in ROWS + 1..=ROWS + more {
            second.send(Command::Query(rid, "demo/turn/b"));
        }
        sim.steps_until(
            &engine,
            0,
            "CONTROL: the rows the first link's Finals left take the second link's queries",
            || kept_of(true) == ROWS as usize,
        );
        let held = core::mem::take(&mut *kept.lock().unwrap());
        for (_, row) in held {
            engine.release_query(row);
        }
        sim.rest(&engine);
        assert_eq!(
            finals(&second),
            (1..=ROWS + more).collect::<Vec<_>>(),
            "every query of the second link has its Final once"
        );
        assert_eq!(engine.replies_unheld(), 0, "none dropped");
        assert_eq!(engine.faces_up(), 2, "both links stay up");
    });
}

/// Give `engine`, the host `last` of the world's net, a link beside the others it has, to a peer that
/// says nothing on it: while the peer is held.
#[cfg(all(feature = "queryable", feature = "listen", feature = "query"))]
#[cfg(wz_owes_answers)]
fn give_another_link(sim: &Sim, engine: &super::sim::IpEngine, last: u8) -> super::sim::StandIn {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    let at = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 1, last)), 7447);
    let peer = wz_session_core::WhatAmI::Peer;
    let other = sim.tcp_stand_in_announcing(at, last, peer, CatchAll::None);
    engine
        .attach_face(&format!("tcp/{at}"))
        .expect("the other peer is dialled");
    other
}

/// Two sessions that each ask the other gets whose replies fill the stream between them, each
/// stream end holding a few kilobytes unread as a host's socket buffers do, both finish: each get
/// ends with its Final, each reply a callback made reaches the get it answers, and both links stay
/// up. A session whose link is owed answers it had no room for reads on while the Requests it
/// keeps take a batch or less, so what its peer wrote to it leaves the stream and the peer finds
/// room for what it owes in turn. Each holds another link too, which nothing reads while a callback
/// waits, so a reply past what its session holds is refused at once. CONTROL: each callback answers.
/// Turned red by a read that stops while its link is owed answers and keeps less than a batch (`DirectSink::takes_another`), or a
/// wait for that link's room alone (`row_wait`): each session then waits for
/// room only the other's read makes, and neither reads.
#[cfg(all(feature = "queryable", feature = "listen", feature = "query"))]
#[cfg(wz_owes_answers)]
#[test]
fn two_sessions_that_fill_each_others_stream_with_answers_both_finish() {
    use super::get::{ask, remote_get, Leg};
    use super::sim::IpEngine;
    use std::net::{IpAddr, Ipv4Addr};
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::WhatAmI;
    /// The most a stream end holds unread: a few of the sessions' batches.
    const WINDOW: usize = 4096;
    /// The gets each session asks of the other at once.
    const GETS: usize = 6;
    /// The replies each query is answered with, and the payload of each: together past the window.
    const REPLIES: usize = 4;
    const PAYLOAD: usize = 768;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.bound_streams(WINDOW);
        let made: [Arc<Mutex<usize>>; 2] = Default::default();
        // Each session is handed to the world once its queryable is declared, so the second's open,
        // which dials the first, turns the first through the handshake.
        let open = |last: u8, id: u8, dial: Option<String>, key: &str, made: &Arc<Mutex<usize>>| {
            let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
            let engine = sim.open_ip_on(
                at,
                super::client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(id),
                        ..asks
                    })
                    .dial(dial)
                    .listen(vec![format!("tcp/{at}:0")]),
            );
            let made = made.clone();
            declare(&engine, key, move |engine, query, row| {
                let went = (0..REPLIES)
                    .filter(|_| reply_own(engine, query, row, &[0x5a; PAYLOAD]).is_ok())
                    .count();
                // An answer a reply of which was refused ends with an Err of its own.
                *made.lock().unwrap() += went + usize::from(went < REPLIES);
            });
            let other = give_another_link(&sim, &engine, last);
            (sim.hand(engine), other)
        };
        let (a, _beside_a) = open(2, 0xa1, None, "demo/mutual/a/**", &made[0]);
        let a_at = crate::tests::listened(&a).pop().expect("one port is bound");
        let (b, _beside_b) = open(3, 0xb2, Some(a_at), "demo/mutual/b/**", &made[1]);
        sim.turns_until("each session to hold its faces", || {
            a.faces_up() == 2 && b.faces_up() == 2
        });
        sim.turns_to_rest();
        let (of_a, of_b): (&IpEngine, &IpEngine) = (&a, &b);
        // Every reply is handed as it comes: each query's replies share its key.
        let opts = remote_get().with_consolidation(ConsolidationMode::None);
        let mut legs: [Vec<Arc<Mutex<Leg>>>; 2] = Default::default();
        for _ in 0..GETS {
            legs[0].push(ask(of_a, "demo/mutual/b/x", &opts, None).1);
            legs[1].push(ask(of_b, "demo/mutual/a/x", &opts, None).1);
        }
        sim.turns_until("every get to end", || {
            legs.iter().flatten().all(|leg| leg.lock().unwrap().ended)
        });
        sim.turns_to_rest();
        assert_eq!((a.faces_up(), b.faces_up()), (2, 2), "both links stay up");
        let heard = |legs: &[Arc<Mutex<Leg>>]| -> usize {
            legs.iter()
                .map(|leg| leg.lock().unwrap().replies.len())
                .sum()
        };
        let made = made.map(|made| *made.lock().unwrap());
        assert!(
            made.iter().all(|&made| made >= GETS),
            "CONTROL: each callback answers"
        );
        assert_eq!(
            heard(&legs[0]),
            made[1],
            "A hears every reply B made, and each cut"
        );
        assert_eq!(
            heard(&legs[1]),
            made[0],
            "B hears every reply A made, and each cut"
        );
    });
}

/// Two sessions that each ask the other more gets at once than one batch of Requests holds, each
/// answered past the stream's window, stop each other's read: each owes answers the other does
/// not read, and keeps Requests past a batch, so neither reads the other's answers. The cycle ends
/// with the wait for room spent, not before it and not long after, by the expiry policy that closes
/// the link, the answers it owed sent past their wait and counted (`RoomAsk::Spent`); no step
/// hangs. Each holds another link too, so no callback waits for room. CONTROL: with the clock standing still both reads stop and neither session closes.
/// Turned red by a read that never stops (each session then reads the other's answers), by a cycle
/// that expires before its wait is spent, or by one the expiry does not end.
#[cfg(all(feature = "queryable", feature = "listen", feature = "query"))]
#[cfg(wz_owes_answers)]
#[test]
fn two_sessions_that_stop_each_others_read_are_ended_by_their_spent_wait_for_room() {
    use super::get::{ask, remote_get};
    use std::net::{IpAddr, Ipv4Addr};
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::session_init_params::TxQueueConf;
    use wz_session_core::WhatAmI;
    /// The bytes of Requests a session keeps before its read stops, which the build's limits
    /// state: what this test sends is sized by it.
    const BATCH: usize = wz_session_core::caps::PICO_UNICAST_BATCH_BYTES;
    /// The most a stream end holds unread.
    const WINDOW: usize = 2 * BATCH;
    /// The gets each session asks of the other at once, their payloads long enough that the
    /// Requests past the first take more than a batch kept, and all of them fit the window.
    const GETS: usize = 12;
    const ASKED: usize = BATCH / 8;
    /// The replies each query is answered with: together past the window.
    const REPLIES: usize = 8;
    const PAYLOAD: usize = WINDOW / 16 * 3;
    /// The sessions' wait for room, well inside their lease.
    const WAIT_MS: u64 = 20;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.bound_streams(WINDOW);
        let open = |last: u8, id: u8, dial: Option<String>, key: &str| {
            let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
            let base = super::client_config();
            let engine = sim.open_ip_on(
                at,
                base.with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    // The batch what the test sends is sized by, so each of its messages leaves
                    // in one frame: a chain of fragments waits for room in its send, and no read
                    // stops for what is not owed.
                    batch_size: BATCH as u16,
                    tx_queue: TxQueueConf {
                        wait_before_close_us: WAIT_MS * 1000,
                        expiry_keeps_session: false,
                        ..config.tx_queue
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(id),
                    ..asks
                })
                .dial(dial)
                .listen(vec![format!("tcp/{at}:0")]),
            );
            declare(&engine, key, move |engine, query, row| {
                for _ in 0..REPLIES {
                    let _ = reply_own(engine, query, row, &[0x5a; PAYLOAD]);
                }
            });
            let other = give_another_link(&sim, &engine, last);
            (sim.hand(engine), other)
        };
        let (a, _beside_a) = open(2, 0xa3, None, "demo/stopped/a/**");
        let a_at = crate::tests::listened(&a).pop().expect("one port is bound");
        let (b, _beside_b) = open(3, 0xb4, Some(a_at), "demo/stopped/b/**");
        sim.turns_until("each session to hold its faces", || {
            a.faces_up() == 2 && b.faces_up() == 2
        });
        sim.turns_to_rest();
        let opts = remote_get()
            .with_consolidation(ConsolidationMode::None)
            .with_payload(vec![0x71; ASKED]);
        for _ in 0..GETS {
            let (asked, _) = ask(&*a, "demo/stopped/b/x", &opts, None);
            asked.expect("A's get is sent");
            let (asked, _) = ask(&*b, "demo/stopped/a/x", &opts, None);
            asked.expect("B's get is sent");
        }
        sim.turns_until("both reads to stop", || {
            a.reads_stopped_for_room() && b.reads_stopped_for_room()
        });
        sim.turns_until("turns with the clock standing still", {
            let mut turns = 0;
            move || {
                turns += 1;
                turns > 20
            }
        });
        // Peers that listen keep their session past one link: the expiry closes the link.
        let closed = || a.faces_up() < 2 || b.faces_up() < 2;
        assert!(
            !closed(),
            "CONTROL: nothing is settled while the clock stands still"
        );
        let mut waited_ms = 0u64;
        sim.turns_with_time(1, "the wait for room to be spent", || {
            let done = closed();
            if !done {
                waited_ms += 1;
            }
            done
        });
        assert!(
            (WAIT_MS..=2 * WAIT_MS).contains(&waited_ms),
            "the cycle ends with the wait spent, after {waited_ms} ms of a {WAIT_MS} ms wait"
        );
        assert!(
            a.answers_expired() + b.answers_expired() >= 1,
            "the answers owed are sent past their wait, as the expiry policy settles them"
        );
    });
}

/// A peer whose link takes no bytes keeps no reply to another peer from being held, where each link has
/// a store of its own: of two peers that take nothing, asked one after the other, the callback of each
/// makes as many replies before one is refused, and each hears all of its own once its link takes bytes
/// again, an Err and the Final after them. Where the links share the session's one store the second
/// makes fewer. CONTROL: the first makes more than its link stages. Turned red by links that share a
/// store where each has its own (`owed::LinkStores::of`).
#[cfg(all(feature = "push", feature = "listen", wz_owes_answers))]
#[test]
fn a_peer_that_takes_nothing_has_no_reply_to_another_refused() {
    use super::client_config;
    use super::sim::SESSION_HOST;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_session_core::WhatAmI;

    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let at = SocketAddr::new(SESSION_HOST, 7447);
        let listener = sim.open_ip(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{at}")]),
        );
        let sent: Arc<Mutex<Vec<usize>>> = Arc::default();
        let into = sent.clone();
        declare(&listener, "demo/many/**", move |engine, query, row| {
            let taken = (0..REPLIES_AT_MOST)
                .take_while(|_| reply_own(engine, query, row, &[0x5a; 512]).is_ok());
            into.lock().unwrap().push(taken.count());
        });
        let clients = [(3, 0xc1), (4, 0xc2)].map(|(host, zid)| {
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, host));
            let client = sim.tcp_stand_in_dialling(host, at, zid, WhatAmI::Client);
            (host, client)
        });
        sim.steps_until(&listener, 0, "both clients to join", || {
            listener.faces_up() == clients.len()
        });
        sim.rest(&listener);
        let ends = [&clients[0], &clients[1]].map(|(host, _)| {
            sim.dialled_from(*host, at)
                .expect("CONTROL: the client dialled the listener")
        });
        for end in ends {
            sim.withhold_room(end);
        }
        for (asked, (_, client)) in clients.iter().enumerate() {
            client.send(Command::Query(5, "demo/many/a"));
            sim.steps_until(&listener, 0, "the callback to run", || {
                sent.lock().unwrap().len() > asked
            });
        }
        let made = sent.lock().unwrap().clone();
        assert!(made[0] > 0, "CONTROL: {made:?}");
        assert_eq!(made[1] == made[0], cfg!(wz_replies_by_link), "{made:?}");
        assert_eq!(listener.replies_unheld(), 2, "one refused a client");
        for end in ends {
            sim.give_room(end);
        }
        sim.rest(&listener);
        for ((_, client), made) in clients.iter().zip(made) {
            assert_eq!(heard_of(client, 5), (made, 1, 1), "seed {seed:#x}");
        }
    });
}

/// While the session's link to the router takes no bytes, a callback's replies past the ones the
/// session holds for that link are refused to it, the first of them counted, and the replies held
/// reach the router once the link takes bytes again, an Err that says the answer was cut and the
/// query's Final after them. The CONTROL is every reply before the first refused, each answered `Ok`.
/// Turned red by a reply past the
/// replies held answered `Ok` and dropped, by a refusal not counted, by a held reply lost, or, where
/// a send waits behind what a link is owed, by the last of it leaving with no ring
/// (`Session::write_owed`), or by a Final read as the end of the whole answer
/// (`Session::reply_refused`).
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
#[test]
fn a_reply_past_the_replies_held_for_a_link_with_no_room_is_refused_and_counted() {
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf2),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
        let into = made.clone();
        declare(&engine, "demo/many/**", move |engine, query, row| {
            let mut made = into.lock().unwrap();
            for _ in 0..REPLIES_AT_MOST {
                let answer = reply_own(engine, query, row, &[0x5a; 512]);
                let refused = answer.is_err();
                made.push(answer);
                if refused {
                    break;
                }
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(5, "demo/many/a"));
        sim.steps_until(&engine, 0, "the callback to run", || {
            !made.lock().unwrap().is_empty()
        });
        let made = made.lock().unwrap().clone();
        let (last, sent) = made.split_last().expect("the callback replied");
        assert_eq!(*last, Err(ReplyError::NoRoom), "a reply past those held");
        assert!(
            sent.iter().all(Result::is_ok),
            "CONTROL: each reply before it is taken or held"
        );
        assert_eq!(engine.replies_unheld(), 1, "the refused reply is counted");
        #[cfg(wz_behind_waiters)]
        let rung = engine.rings_of_answers_owed();
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        #[cfg(wz_behind_waiters)]
        assert!(
            engine.rings_of_answers_owed() > rung,
            "the last of what the link was owed rings the sends it held back"
        );
        let mut heard = vec!["reply"; sent.len()];
        heard.extend(["reply", "final"]);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            heard,
            "every reply answered `Ok` reaches the router, an Err and the Final after them"
        );
        assert_eq!(heard_of(&router, 5), (sent.len(), 1, 1), "the Err last");
    });
}

/// What waits for the room to go on with an answer runs once the replies held for the link left, a
/// reply is taken then, and it runs when the session closes though no room came. The CONTROLS are
/// the turns the link takes nothing in, where it does not run. Turned red by a node that waits for
/// the end of its answer (`Awaited::Room` read as `Awaited::Over`), by room said while replies are
/// held, or by an ask no look at the link meets (`Session::ask_room`).
#[cfg(all(wz_owes_answers, feature = "replay-cache"))]
#[test]
fn what_waits_for_room_runs_once_the_replies_held_left() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_capi_port::{AfterAnswer, Awaited};
    unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
        // SAFETY: the counter of the test, which outlives its session.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    each_seed(|seed| {
        let ran = AtomicUsize::new(0);
        let context = core::ptr::from_ref(&ran).cast_mut().cast();
        let node = AfterAnswer::awaiting(count, context, Awaited::Room);
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf2),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let taken = Arc::new(AtomicUsize::new(0));
        let (slot, count_taken) = (kept.clone(), taken.clone());
        declare(&engine, "demo/room/**", move |engine, query, row| {
            for _ in 0..REPLIES_AT_MOST {
                if reply_own(engine, query, row, &[0x5a; 512]).is_err() {
                    break;
                }
                count_taken.fetch_add(1, Ordering::SeqCst);
            }
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(5, "demo/room/a"));
        sim.steps_until(&engine, 0, "the callback to run", || {
            kept.lock().unwrap().is_some()
        });
        let row = kept.lock().unwrap().take().expect("the kept query");
        // SAFETY: the node outlives the session, which runs it for each wait below.
        let wait = || unsafe { engine.after_answer(row, core::ptr::NonNull::from(&node)) };
        assert_eq!(wait(), Ok(()));
        // A link that owes what it has no room for does not rest.
        for _ in 0..8 {
            SessionDrive::step_once(&*engine, 0).expect("a session without its read task steps");
            sim.turn();
        }
        assert_eq!(ran.load(Ordering::SeqCst), 0, "CONTROL: replies are held");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(ran.load(Ordering::SeqCst), 1, "they left");
        reply_kept(&engine, row, "demo/room/a", b"rest").expect("room for a reply");
        sim.withhold_room(STAND_IN_AT);
        while reply_kept(&engine, row, "demo/room/a", &[0x5a; 512]).is_ok() {
            taken.fetch_add(1, Ordering::SeqCst);
        }
        assert_eq!(wait(), Ok(()));
        assert_eq!(ran.load(Ordering::SeqCst), 1, "CONTROL: replies are held");
        SessionDrive::close(&*engine);
        assert_eq!(ran.load(Ordering::SeqCst), 2, "no room comes any more");
    });
}

/// What an answer's end runs waits for no link's room, whatever thread ended it: a reply it makes
/// past those held for a link that takes nothing is refused at once, as in a callback. The CONTROL
/// is the same reply made by the thread that ends the answer, outside the run, which waits. Turned
/// red by a run that is no delivery of its session's (`Session::run_answered`), where one link that
/// takes nothing holds up what the run does for the others. On one link of one thread no reply waits
/// ([`a_reply_made_outside_the_read_while_its_link_has_no_room_is_kept_on_one_link_of_one_thread`]).
#[cfg(all(
    wz_owes_answers,
    any(wz_plans, wz_replies_wait),
    feature = "replay-cache"
))]
#[test]
fn what_an_answers_end_runs_waits_for_no_room() {
    use wz_capi_port::AfterAnswer;
    /// The session, the query the run replies to, and the waits of its replies.
    struct Runs<'a> {
        sim: &'a Sim,
        engine: &'a super::sim::IpEngine,
        row: QueryRow,
        waited: core::cell::Cell<Option<bool>>,
    }
    impl Runs<'_> {
        /// Whether the first reply past those held for the link waited before it was refused. The one
        /// after it says nothing: in a wait outside the run the replies held may spend their own,
        /// and a query that lost one refuses the rest at once.
        fn waits_when_full(&self) -> bool {
            loop {
                let _ = self.sim.take_waits();
                if let Err(refused) = reply_kept(self.engine, self.row, "demo/run/b", &[0x5a; 512])
                {
                    assert_eq!(refused, ReplyError::NoRoom);
                    return self.sim.take_waits().iter().any(|&wait| wait > 0);
                }
            }
        }
    }
    unsafe extern "C" fn run(context: *mut core::ffi::c_void) {
        // SAFETY: the test's, which outlives its session, run on the test's thread.
        let runs = unsafe { &*context.cast::<Runs<'_>>() };
        runs.sim.withhold_room(STAND_IN_AT);
        runs.waited.set(Some(runs.waits_when_full()));
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf2),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/run/**", move |engine, _query, row| {
            let kept = engine.keep_query(row).expect("room to keep the query");
            into.lock().unwrap().extend(kept);
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(5, "demo/run/a"));
        router.send(Command::Query(6, "demo/run/b"));
        sim.steps_until(&engine, 0, "both queries", || {
            kept.lock().unwrap().len() == 2
        });
        let [ends, row] = kept.lock().unwrap()[..] else {
            unreachable!("two were kept");
        };
        let runs = Runs {
            sim: &sim,
            engine: &engine,
            row,
            waited: core::cell::Cell::new(None),
        };
        let node = AfterAnswer::new(run, core::ptr::from_ref(&runs).cast_mut().cast());
        // SAFETY: the node outlives the session, which runs it as the release below ends the answer.
        let kept = unsafe { engine.after_answer(ends, core::ptr::NonNull::from(&node)) };
        assert_eq!(kept, Ok(()));
        engine.release_query(ends);
        assert_eq!(runs.waited.get(), Some(false), "the run waited for no room");
        assert!(runs.waits_when_full(), "CONTROL: its thread does, outside");
        engine.release_query(row);
    });
}

/// A query two replies of which were refused in its callback ends with an Err before its Final though
/// its program, which kept it, makes one of them again once the link has room: the other is missing.
/// The CONTROL is the query after it, answered whole, whose Final alone is sent. Turned red by a reply
/// refused after the first refusal (`FinalHolds::is_short` read of one refused for want of room), by a
/// Final with nothing said before it, or by an Err said of the next query.
#[cfg(wz_owes_answers)]
#[test]
fn a_query_whose_refused_reply_its_program_makes_again_still_ends_with_an_error() {
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf4),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let kept: Arc<Mutex<Option<(QueryRow, usize)>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/again/**", move |engine, query, row| {
            if query.keyexpr.ends_with("whole") {
                reply_own(engine, query, row, b"whole").expect("a link with room");
                return;
            }
            let went = (0..REPLIES_AT_MOST)
                .take_while(|_| reply_own(engine, query, row, &[0x5a; 512]).is_ok())
                .count();
            assert!(reply_own(engine, query, row, &[0xa5; 512]).is_err());
            let row = engine.keep_query(row).expect("room to keep the query");
            *slot.lock().unwrap() = row.map(|row| (row, went));
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(5, "demo/again/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        let (row, went) = kept.lock().unwrap().take().expect("the kept query");
        assert!(went < REPLIES_AT_MOST, "CONTROL: a reply was refused");
        reply_kept(&engine, row, "demo/again/a", &[0x5a; 512]).expect("a link with room");
        engine.release_query(row);
        sim.rest(&engine);
        assert_eq!(heard_of(&router, 5), (went + 1, 1, 1), "an Err last");
        router.send(Command::Query(6, "demo/again/whole"));
        sim.rest(&engine);
        assert_eq!(heard_of(&router, 6), (1, 0, 1), "CONTROL: a whole answer");
    });
}

/// A program that makes the reply it was refused again, the same to the byte, until it goes ends its
/// answer by the Final alone, however often it was refused, whether it asks for the room or not: the
/// reply is made late, and none is missing. The CONTROLS are the answers one reply of which never
/// goes, an Err before their Final: one whose program makes another reply in its place, one that lets
/// the query go, and one that waited for the room and then did either. Turned red by an Err behind a
/// whole answer (a refusal nothing takes back), by a refusal taken back by a reply that is another
/// (`FinalHolds::reply_went`), or by one the ask for the room takes back.
#[cfg(wz_owes_answers)]
#[test]
fn a_query_ends_with_an_error_unless_the_reply_refused_it_goes_after_all() {
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    const REFUSED: [u8; 512] = [0xa5; 512];
    // What an answer whose program does `then` once its link has room ends with: the replies past
    // those that went in the callback, the Errs and the Finals its router hears.
    let ends = |seed: u64, asks: bool, then: Option<&[u8]>| {
        #[cfg(feature = "replay-cache")]
        let node = {
            use wz_capi_port::{AfterAnswer, Awaited};
            unsafe extern "C" fn nothing(_: *mut core::ffi::c_void) {}
            AfterAnswer::awaiting(nothing, core::ptr::null_mut(), Awaited::Room)
        };
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf6),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let kept: Arc<Mutex<Option<(QueryRow, usize)>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/goes/**", move |engine, query, row| {
            let went = (0..REPLIES_AT_MOST)
                .take_while(|_| reply_own(engine, query, row, &REFUSED).is_ok())
                .count();
            assert!(went < REPLIES_AT_MOST, "CONTROL: a reply was refused");
            assert!(reply_own(engine, query, row, &REFUSED).is_err(), "again");
            let row = engine.keep_query(row).expect("room to keep the query");
            *slot.lock().unwrap() = row.map(|row| (row, went));
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(5, "demo/goes/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let (row, went) = kept.lock().unwrap().take().expect("the kept query");
        #[cfg(feature = "replay-cache")]
        if asks {
            // SAFETY: the node outlives the session, which runs it for the wait below.
            let waits = unsafe { engine.after_answer(row, core::ptr::NonNull::from(&node)) };
            assert_eq!(waits, Ok(()));
        }
        #[cfg(not(feature = "replay-cache"))]
        assert!(!asks, "no program waits in this build");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        if let Some(payload) = then {
            reply_kept(&engine, row, "demo/goes/a", payload).expect("a link with room");
        }
        engine.release_query(row);
        sim.rest(&engine);
        let (replies, errs, finals) = heard_of(&router, 5);
        (replies - went, errs, finals)
    };
    let mut shorter = REFUSED;
    shorter[511] = 0;
    each_seed(|seed| {
        for asks in [false, cfg!(feature = "replay-cache")] {
            let ends = |then| ends(seed, asks, then);
            assert_eq!(ends(Some(&REFUSED)), (1, 0, 1), "{asks}: it went");
            assert_eq!(ends(Some(&shorter)), (1, 1, 1), "{asks}: CONTROL: another");
            assert_eq!(ends(None), (0, 1, 1), "{asks}: CONTROL: let go of");
        }
    });
}

/// What the router hears of each of the queries `rids` of one link, each answered by as many
/// queryables as `makers`, every one of which is refused a reply for want of room in one callback and
/// makes it again once there is room: the Errs and the Finals of each query, in order. With `leaves`
/// the last refused is not made again.
#[cfg(wz_owes_answers)]
fn ends_of_refused_beside(
    seed: u64,
    rids: &[u32],
    makers: u8,
    leaves: bool,
) -> Vec<(usize, usize)> {
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    /// Each query kept, with the reply it was refused.
    type Kept = Arc<Mutex<Vec<(QueryRow, [u8; 512])>>>;
    let sim = Sim::new(seed);
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let engine = sim.open_ip(
        sim.config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf7),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
    );
    let kept: Kept = Arc::default();
    let all = rids.len() * usize::from(makers);
    for maker in 0..makers {
        let slots = kept.clone();
        declare(&engine, "demo/beside/**", move |engine, query, row| {
            let held = engine.keep_query(row).expect("room to keep the query");
            let rows = {
                let mut slots = slots.lock().unwrap();
                let mut payload = [0x5a; 512];
                payload[0] = slots.len() as u8;
                payload[1] = maker;
                slots.push((held.expect("a query to keep"), payload));
                slots.clone()
            };
            if rows.len() < all {
                return;
            }
            // The last call fills the link, and is refused a reply to each query from each of its makers.
            let filled = (0..REPLIES_AT_MOST)
                .take_while(|_| reply_own(engine, query, row, &rows[all - 1].1).is_ok())
                .count();
            assert!(filled < REPLIES_AT_MOST, "CONTROL: the link fills");
            for (row, payload) in rows {
                let told = reply_kept(engine, row, "demo/beside/a", &payload);
                assert_eq!(told, Err(ReplyError::NoRoom), "CONTROL: each is refused");
            }
        });
    }
    sim.steps_until(&engine, 0, "the router to see the queryables", || {
        router.seen(|s| s.declares) >= 1
    });
    sim.rest(&engine);
    for (at, &rid) in rids.iter().enumerate() {
        if at + 1 == rids.len() {
            sim.withhold_room(STAND_IN_AT);
        }
        router.send(Command::Query(rid, "demo/beside/a"));
        let so_far = (at + 1) * usize::from(makers);
        sim.steps_until(&engine, 0, "the callbacks to keep the query", || {
            kept.lock().unwrap().len() >= so_far
        });
    }
    sim.give_room(STAND_IN_AT);
    sim.rest(&engine);
    let rows = core::mem::take(&mut *kept.lock().unwrap());
    let again = all - usize::from(leaves);
    for (row, payload) in &rows[..again] {
        reply_kept(&engine, *row, "demo/beside/a", payload).expect("a link with room");
    }
    for (row, _) in rows {
        engine.release_query(row);
    }
    sim.rest(&engine);
    rids.iter()
        .map(|&rid| {
            let (_, errs, finals) = heard_of(&router, rid);
            (errs, finals)
        })
        .collect()
}

/// Each query whose refused reply goes after all ends by its Final alone, whatever was refused of the
/// others of its link meanwhile. The CONTROL is the one whose reply is not made again, an Err before its
/// Final, beside the others that end whole. Turned red by a refusal remembered in a place another query's
/// takes (`FinalHolds::refuse_reply`).
#[cfg(wz_owes_answers)]
#[test]
fn queries_refused_beside_one_another_each_end_whole_once_their_replies_go() {
    each_seed(|seed| {
        let rids = [5, 6, 7, 8, 9, 13];
        let mut ends = [(0, 1); 6];
        assert_eq!(ends_of_refused_beside(seed, &rids, 1, false), ends);
        ends[5] = (1, 1);
        assert_eq!(
            ends_of_refused_beside(seed, &rids, 1, true),
            ends,
            "CONTROL"
        );
    });
}

/// A query that two queryables answer, each refused a reply for want of room, ends by its Final alone
/// once both made theirs again. The CONTROL is the answer one of the two leaves out, an Err before its
/// Final. Turned red by a second refusal that no reply takes back (`FinalHolds::reply_went`).
#[cfg(wz_owes_answers)]
#[test]
fn a_query_of_two_queryables_ends_whole_once_both_their_refused_replies_go() {
    each_seed(|seed| {
        assert_eq!(ends_of_refused_beside(seed, &[5], 2, false), [(0, 1)]);
        assert_eq!(
            ends_of_refused_beside(seed, &[5], 2, true),
            [(1, 1)],
            "CONTROL"
        );
    });
}

/// A program that waits for the room to make a reply again, once it was refused it, ends its answer by
/// the Final alone: the reply is made late, and none is missing. The CONTROL is the same answer whose
/// other reply was refused before it, which nobody made again: an Err leaves before its Final. Turned
/// red by an Err behind a whole answer, or by one reply made again that takes back the refusal of two
/// (`FinalHolds::reply_went`).
#[cfg(all(wz_owes_answers, feature = "replay-cache"))]
#[test]
fn a_refused_reply_made_again_once_there_is_room_leaves_the_answer_whole() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_capi_port::{AfterAnswer, Awaited};
    unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
        // SAFETY: the counter of the test, which outlives its session.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    for refusals in [1_usize, 2] {
        each_seed(|seed| {
            let ran = AtomicUsize::new(0);
            let context = core::ptr::from_ref(&ran).cast_mut().cast();
            let node = AfterAnswer::awaiting(count, context, Awaited::Room);
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let engine = sim.open_ip(
                sim.config()
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xf5),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            let kept: Arc<Mutex<Option<(QueryRow, usize)>>> = Arc::default();
            let slot = kept.clone();
            declare(&engine, "demo/resumed/**", move |engine, query, row| {
                let went = (0..REPLIES_AT_MOST)
                    .take_while(|_| reply_own(engine, query, row, &[0x5a; 512]).is_ok())
                    .count();
                for _ in 1..refusals {
                    assert!(reply_own(engine, query, row, &[0xa5; 512]).is_err());
                }
                let row = engine.keep_query(row).expect("room to keep the query");
                *slot.lock().unwrap() = row.map(|row| (row, went));
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            router.send(Command::Query(5, "demo/resumed/a"));
            sim.steps_until(&engine, 0, "the callback to keep the query", || {
                kept.lock().unwrap().is_some()
            });
            let (row, went) = kept.lock().unwrap().take().expect("the kept query");
            assert!(went < REPLIES_AT_MOST, "CONTROL: a reply was refused");
            // SAFETY: the node outlives the session, which runs it for the wait below.
            let waits = unsafe { engine.after_answer(row, core::ptr::NonNull::from(&node)) };
            assert_eq!(waits, Ok(()));
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            assert_eq!(ran.load(Ordering::SeqCst), 1, "the room came");
            reply_kept(&engine, row, "demo/resumed/a", &[0x5a; 512]).expect("a link with room");
            engine.release_query(row);
            sim.rest(&engine);
            assert_eq!(
                heard_of(&router, 5),
                (went + 1, refusals - 1, 1),
                "{refusals} refused, one made again (seed {seed:#x})"
            );
            #[cfg(feature = "link-facts")]
            assert_eq!(
                lost_on_links(&engine),
                refusals as u64 - 1,
                "the one not made again (seed {seed:#x})"
            );
        });
    }
}

/// A query read while an answer over its link is yet to be gone on with is answered behind that answer:
/// from the refusal of a reply for want of room, past the send of another thread that found the room and
/// has not run what goes on with the answer, until that run returned. So it is of an answer the table of
/// those that wait had no place for (`past`), as many others waiting in it. The CONTROL is the end of
/// the other query, which nothing holds once the answer went on. Turned red by a Request handed as soon
/// as nobody waits for the room any more, whose Final leaves before the rest of the answer, or by one
/// held behind the answers of the table alone.
#[cfg(all(wz_owes_answers, feature = "replay-cache"))]
#[test]
fn a_query_behind_an_answer_that_is_to_go_on_is_answered_behind_it() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_capi_port::{AfterAnswer, Awaited};
    const MOST: usize = wz_session_core::after_answer::MOST_QUERIES;
    unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
        // SAFETY: the counter of the test, which outlives its session.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }
    let holds = |past: bool, seed| {
        let (ends, ran) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let node = |ran: &AtomicUsize, awaited| {
            AfterAnswer::awaiting(count, core::ptr::from_ref(ran).cast_mut().cast(), awaited)
        };
        let fills = node(&ends, Awaited::Over);
        let waits = node(&ran, Awaited::Room);
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf5),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/behind/**", move |engine, _, row| {
            let row = engine.keep_query(row).expect("room to keep the query");
            *slot.lock().unwrap() = row;
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        let ask = |rid| {
            router.send(Command::Query(rid, "demo/behind/a"));
            sim.steps_until(&engine, 0, "the callback to keep the query", || {
                kept.lock().unwrap().is_some()
            });
            sim.rest(&engine);
            kept.lock().unwrap().take().expect("the kept query")
        };
        let mut others = Vec::new();
        for rid in (100_u32..).take(if past { MOST } else { 0 }) {
            let row = ask(rid);
            // SAFETY: the node outlives the session, which runs it for each wait.
            let kept = unsafe { engine.after_answer(row, core::ptr::NonNull::from(&fills)) };
            assert_eq!(kept, Ok(()));
            others.push(row);
        }
        let row = ask(5);
        // SAFETY: the node outlives the session, which runs it for the wait below.
        let kept = unsafe { engine.after_answer(row, core::ptr::NonNull::from(&waits)) };
        assert_eq!(kept, Ok(()));
        assert!(engine.take_room_asked(row), "CONTROL: asked");
        router.send(Command::Query(6, "demo/nobody"));
        sim.rest(&engine);
        let of = format!("past {past}, seed {seed:#x}");
        // Read before the control: the end of a query handed too soon runs what waits.
        assert_eq!(heard_of(&router, 6), (0, 0, 0), "answered first, {of}");
        assert_eq!(ran.load(Ordering::SeqCst), 0, "CONTROL: not run yet, {of}");
        engine.run_answered(None);
        assert_eq!(ran.load(Ordering::SeqCst), 1, "{of}");
        reply_kept(&engine, row, "demo/behind/a", b"one").expect("a link with room");
        engine.release_query(row);
        sim.rest(&engine);
        assert_eq!(heard_of(&router, 5), (1, 0, 1), "{of}");
        assert_eq!(heard_of(&router, 6), (0, 0, 1), "{of}");
        let ids = router.seen(|s| s.answer_ids.clone());
        assert_eq!(ids, [5, 5, 6], "{of}");
        let count = others.len();
        for row in others {
            engine.release_query(row);
        }
        sim.rest(&engine);
        assert_eq!(ends.load(Ordering::SeqCst), count, "{of}");
    };
    each_seed(|seed| {
        holds(false, seed);
        holds(true, seed);
    });
}

/// A query read while the room of another link is looked for, for an answer that waits past the table of
/// those that wait, is handed as that look ends, though it found none: the link it came by waits for
/// nothing. The CONTROLS are that it is held while the look is under way, as the answer may be one of
/// its own link's, and that the other answer waits still. Turned red by a look that ends without a word
/// where it found no room.
#[cfg(all(wz_owes_answers, feature = "replay-cache", feature = "listen"))]
#[test]
fn a_query_held_while_another_links_room_is_looked_for_is_handed_as_the_look_ends() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_capi_port::{AfterAnswer, Awaited};
    const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    const MOST: usize = wz_session_core::after_answer::MOST_QUERIES;
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
        // SAFETY: the counter of the test, which outlives its session.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }
    each_seed(|seed| {
        let (ends, ran) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let node = |ran: &AtomicUsize, awaited| {
            AfterAnswer::awaiting(count, core::ptr::from_ref(ran).cast_mut().cast(), awaited)
        };
        let fills = node(&ends, Awaited::Over);
        let waits = node(&ran, Awaited::Room);
        let sim = Sim::new(seed);
        let full = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let beside = sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf5),
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .dial([STAND_IN_AT, BESIDE_AT].map(|at| format!("tcp/{at}"))),
        );
        sim.steps_until(&engine, 0, "both links to be up", || engine.faces_up() == 2);
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let rows = kept.clone();
        declare(&engine, "demo/look/**", move |engine, query, row| {
            if query.keyexpr.ends_with("/full") {
                let replies = 0..REPLIES_AT_MOST;
                let refused = replies.map(|_| reply_own(engine, query, row, &[0x5a; 512]));
                assert!({ refused }.any(|went| went.is_err()), "CONTROL: refused");
            }
            let row = engine.keep_query(row).expect("room to keep the query");
            rows.lock().unwrap().extend(row);
        });
        sim.rest(&engine);
        for rid in 0..MOST {
            let rid = u32::try_from(rid).expect("a few queries");
            full.send(Command::Query(rid, "demo/look/kept"));
            sim.rest(&engine);
        }
        let rows = core::mem::take(&mut *kept.lock().unwrap());
        assert_eq!(rows.len(), MOST, "CONTROL");
        for row in &rows {
            // SAFETY: the node outlives the session, which runs it for each wait.
            let kept = unsafe { engine.after_answer(*row, core::ptr::NonNull::from(&fills)) };
            assert_eq!(kept, Ok(()));
        }
        sim.withhold_room(STAND_IN_AT);
        full.send(Command::Query(99, "demo/look/full"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().len() == 1
        });
        let past = kept.lock().unwrap().remove(0);
        // SAFETY: as above.
        let kept = unsafe { engine.after_answer(past, core::ptr::NonNull::from(&waits)) };
        assert_eq!(kept, Ok(()));
        let steps = |what| {
            let mut left = 20;
            sim.steps_until(&engine, 0, what, || {
                left -= 1;
                left == 0
            });
        };
        steps("the wait to stand");
        assert_eq!(ran.load(Ordering::SeqCst), 0, "CONTROL: no room");
        let wake = || engine.wake_kept();
        let look = engine.looks_for_room(&wake);
        beside.send(Command::Query(9, "demo/nobody"));
        steps("the query to be read");
        assert_eq!(heard_of(&beside, 9), (0, 0, 0), "CONTROL: seed {seed:#x}");
        drop(look);
        steps("the query to be handed");
        assert_eq!(heard_of(&beside, 9), (0, 0, 1), "seed {seed:#x}");
        assert_eq!(ran.load(Ordering::SeqCst), 0, "CONTROL: it waits still");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(ran.load(Ordering::SeqCst), 1, "the room came");
        for row in rows.into_iter().chain([past]) {
            engine.release_query(row);
        }
        sim.rest(&engine);
        assert_eq!(ends.load(Ordering::SeqCst), MOST, "seed {seed:#x}");
    });
}

/// How many replies and Errs and Finals of the query `rid` the router heard.
#[cfg(any(
    wz_owes_answers,
    feature = "replay-cache",
    all(feature = "push", feature = "query-replies-with-final")
))]
pub(super) fn heard_of(router: &super::sim::StandIn, rid: u32) -> (usize, usize, usize) {
    router.seen(|s| {
        let of = |kind: &'static str| {
            let ids = s.answer_ids.iter().copied();
            let ids = s.answers.iter().zip(ids);
            ids.filter(move |(answer, _)| **answer == kind)
                .map(|(_, id)| id)
        };
        let errs = of("reply").zip(&s.responses);
        let errs = errs.filter(|(id, err)| *id == rid && err.is_some()).count();
        let mine = |kind| of(kind).filter(|id| *id == rid).count();
        (mine("reply") - errs, errs, mine("final"))
    })
}

/// An answer its program leaves short takes no reply more and ends with an Err before its Final, and
/// what waits for its end runs as it is let go of, told that the answer was cut. The CONTROL is a
/// query answered beside it, whose Final alone is sent. Turned red by a Final sent behind a part of an
/// answer with nothing said (`FinalHolds::give_up`), or by a query with no Final though its link lives.
#[cfg(feature = "replay-cache")]
#[test]
fn an_answer_left_short_ends_with_an_error() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_capi_port::{AfterAnswer, Awaited};
    unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
        // SAFETY: the counter of the test, which outlives its session.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }
    each_seed(|seed| {
        let ran = AtomicUsize::new(0);
        let context = core::ptr::from_ref(&ran).cast_mut().cast();
        let node = AfterAnswer::awaiting(count, context, Awaited::OverShort);
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/short/**", move |engine, query, row| {
            reply_own(engine, query, row, b"one").expect("a reply on the query's own key");
            let held = engine.keep_query(row).expect("room to keep the query");
            slot.lock()
                .unwrap()
                .push(held.expect("a query being answered"));
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(21, "demo/short/a"));
        router.send(Command::Query(22, "demo/short/b"));
        sim.steps_until(&engine, 0, "the callback to keep the queries", || {
            kept.lock().unwrap().len() == 2
        });
        sim.rest(&engine);
        let rows = core::mem::take(&mut *kept.lock().unwrap());
        // SAFETY: the node outlives the session, which runs it for the answer below.
        let waits = unsafe { engine.after_answer(rows[0], core::ptr::NonNull::from(&node)) };
        assert_eq!(waits, Ok(()));
        assert!(
            reply_kept(&engine, rows[0], "demo/short/a", b"two").is_err(),
            "given up"
        );
        assert_eq!(ran.load(Ordering::SeqCst), 0, "the query is kept yet");
        engine.release_query(rows[0]);
        assert_eq!(ran.load(Ordering::SeqCst), 1, "its answer is over");
        assert!(node.was_cut());
        engine.release_query(rows[1]);
        sim.steps_until(&engine, 0, "the other's Final", || {
            heard_of(&router, 22).2 == 1
        });
        sim.rest(&engine);
        let told: Vec<_> = router.seen(|s| {
            let ids = s.answer_ids.iter().copied();
            ids.zip(s.answers.iter().copied()).collect()
        });
        let ends = [(21, "reply"), (21, "final"), (22, "final")];
        assert_eq!(
            told,
            [[(21, "reply"), (22, "reply")].as_slice(), &ends].concat()
        );
        assert_eq!(heard_of(&router, 21), (1, 1, 1), "an Err last");
    });
}

/// The replies a callback makes on the thread that reads its session's links, while the link to the
/// router takes no bytes and is owed a declaration it had no room for, are held for the link as any
/// reply it has no room for is, and one past those held is refused to the callback: once the link
/// takes bytes again the router hears the declaration, then every reply answered `Ok`, then the
/// query's Final. The CONTROLs are the declaration owed as the callback runs, and the reply past
/// those held. Turned red by a write that lets a reply go, answered `Ok`, because the declaration
/// goes first (`Session::write_leg_on`), or by a held reply or a Final sent ahead of the
/// declaration (`Session::send_owed_at`).
#[cfg(all(wz_owes_answers, not(wz_told_at_once)))]
#[test]
fn a_reply_made_while_its_link_is_owed_a_declaration_is_held_behind_it() {
    use wz_session_core::session_init_params::TxQueueConf;
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    /// More declarations than a link of one frame takes while its stream takes nothing.
    const DECLARATIONS_AT_MOST: usize = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    tx_queue: TxQueueConf {
                        sizes: [1; wz_session_core::qos::Priority::NUM],
                        ..config.tx_queue
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xe3),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
        let owed: Arc<Mutex<Option<bool>>> = Arc::default();
        let (into, owing) = (made.clone(), owed.clone());
        declare(&engine, "demo/behind/**", move |engine, query, row| {
            *owing.lock().unwrap() = Some(engine.told_owes(0));
            let mut made = into.lock().unwrap();
            for _ in 0..REPLIES_AT_MOST {
                let answer = reply_own(engine, query, row, &[0x5a; 512]);
                let refused = answer.is_err();
                made.push(answer);
                if refused {
                    break;
                }
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        let before = router.seen(|s| s.declares);
        sim.withhold_room(STAND_IN_AT);
        let mut declared = 0;
        while !engine.told_owes(0) {
            assert!(
                declared < DECLARATIONS_AT_MOST,
                "CONTROL: a declaration the link has no room for (seed {seed:#x})"
            );
            declare(&engine, &format!("demo/owed/{declared}"), |_, _, _| {});
            declared += 1;
        }
        router.send(Command::Query(5, "demo/behind/a"));
        sim.steps_until(&engine, 0, "the callback to run", || {
            !made.lock().unwrap().is_empty()
        });
        assert_eq!(
            *owed.lock().unwrap(),
            Some(true),
            "CONTROL: the link is owed the declaration as the callback runs (seed {seed:#x})"
        );
        let made = made.lock().unwrap().clone();
        let (last, sent) = made.split_last().expect("the callback replied");
        assert_eq!(
            *last,
            Err(ReplyError::NoRoom),
            "a reply past those held (seed {seed:#x})"
        );
        assert!(
            !sent.is_empty() && sent.iter().all(Result::is_ok),
            "each reply before it is held (seed {seed:#x})"
        );
        assert_eq!(engine.replies_unheld(), 1, "the refused reply is counted");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        // The Err of an answer cut short behind the replies that went.
        let mut heard = vec!["reply"; sent.len()];
        heard.extend(["reply", "final"]);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            heard,
            "every reply answered `Ok` reaches the router, the Final after them (seed {seed:#x})"
        );
        assert_eq!(
            router.seen(|s| s.declares_before.clone()),
            vec![before + declared; heard.len()],
            "every answer after the declarations made before it (seed {seed:#x})"
        );
    });
}

/// A reply whose link's place lends it no link, though the take it was decided in found the link up,
/// is refused to its caller: nothing of it was sent or held. The CONTROL is the reply before it,
/// which the link takes. Turned red by a reply answered `Ok` whatever became of its write
/// (`AnswerReply::told` of a reply no write reached).
#[cfg(feature = "queryable")]
#[cfg(not(all(wz_send_lock, wz_in_place)))]
#[test]
fn a_reply_no_link_was_lent_to_is_refused_to_its_caller() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
        let into = made.clone();
        declare(&engine, "demo/unlent/**", move |engine, query, row| {
            let sent = reply_own(engine, query, row, b"lent");
            engine.let_go_of_the_parts_at(0);
            let unlent = reply_own(engine, query, row, b"unlent");
            into.lock().unwrap().extend([sent, unlent]);
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        router.send(Command::Query(5, "demo/unlent/a"));
        sim.steps_until(&engine, 0, "the callback to run", || {
            !made.lock().unwrap().is_empty()
        });
        assert_eq!(
            *made.lock().unwrap(),
            [Ok(()), Err(ReplyError::NoRoom)],
            "CONTROL: the reply the link was lent to, and the one none was"
        );
    });
}

/// A reply its face's debt of declarations stands ahead of is written after that debt, by the walk
/// that writes it (`Replays::tell_owed_faces`), and refused to its caller where that walk was lent no
/// link. The CONTROL is the reply before it, kept for the link, and the debt that stands as both are
/// made. Turned red as [`a_reply_no_link_was_lent_to_is_refused_to_its_caller`] is.
#[cfg(all(feature = "push", wz_send_lock, wz_owes_answers))]
#[test]
fn a_reply_behind_what_its_face_is_owed_is_refused_where_no_link_was_lent_to_it() {
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::TxQueueConf;
    /// Puts past what a link whose lanes hold one batch each takes of them.
    const PUTS: usize = 16;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    tx_queue: TxQueueConf {
                        expiry_keeps_session: true,
                        batching: false,
                        sizes: [1; wz_session_core::qos::Priority::NUM],
                        ..config.tx_queue
                    },
                    ..config
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
        let into = made.clone();
        // Filled and owed inside the callback, so no step of the session falls between the debt and
        // the replies.
        declare(&engine, "demo/behind/**", move |engine, query, row| {
            let droppable = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop);
            for _ in 0..PUTS {
                let _ = engine.publish_on_wire_all(
                    "demo/fill",
                    &WireKey::literal(),
                    &[0x6b; 1024],
                    &droppable,
                );
            }
            engine
                .declare_entity_on_wire(
                    "demo/owed",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        wz_capi_port::SubscriberSink::shared(
                            |_: &wz_session_core::sink::SampleRef<'_>| {},
                        ),
                    ),
                )
                .expect("a session with ids left declares");
            let kept = reply_own(engine, query, row, b"kept");
            assert!(engine.told_owes(0), "CONTROL: the face is owed");
            engine.let_go_of_the_parts_at(0);
            let unlent = reply_own(engine, query, row, b"unlent");
            into.lock().unwrap().extend([kept, unlent]);
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(5, "demo/behind/a"));
        sim.steps_until(&engine, 0, "the callback to run", || {
            !made.lock().unwrap().is_empty()
        });
        assert_eq!(
            *made.lock().unwrap(),
            [Ok(()), Err(ReplyError::NoRoom)],
            "CONTROL: the reply kept for the link, and the one no link was lent to"
        );
    });
}

/// The policies of a session of `config`, with `unwritable-reply` at `value`.
fn answering_unwritable(config: &CoopConfig, value: UnwritableReply) -> SessionPolicy {
    let mut policy = crate::engine::resolve_policy(config);
    policy
        .select_unwritable_reply(value)
        .expect("policy-selection keeps every value in the test build's domain");
    policy
}

/// While the session's link to the router takes no bytes, a callback's replies whose own bytes the
/// codec refuses (an encoding schema past the protocol's `u8` length), made between replies it
/// writes, are held as the Err in their place under `unwritable-reply` = `answer-err`: once the link takes bytes again the router hears
/// every reply answered `Ok` in the order made, each unwritable one as its Err, and the query's
/// Final after them. The CONTROL is the reply past those held, refused for room, which shows the
/// replies before it were held. Turned red by a held reply whose Err is not written in its place
/// (`SessionLinkActions::write_reply_parts`), which refuses the reply to its callback as if the
/// held replies had no room for it, or by a reply the link had no room for that holds the reply
/// rather than what went to the link (`reply_behind_owed`).
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
#[test]
fn an_unwritable_reply_held_for_a_link_with_no_room_reaches_the_router_as_its_err() {
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 2000;
    /// Whether a reply was the unwritable one, and how the session answered it.
    type Made = (bool, Result<(), ReplyError>);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip_under(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf7),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            answering_unwritable(&sim.config(), UnwritableReply::AnswerErr),
        );
        let made: Arc<Mutex<Vec<Made>>> = Arc::default();
        let into = made.clone();
        let schema = "s".repeat(300);
        declare(&engine, "demo/unwritable/**", move |engine, query, row| {
            let mut made = into.lock().unwrap();
            let key = query.keyexpr;
            for n in 0..REPLIES_AT_MOST {
                let unwritable = n % 2 == 1;
                let answer = if unwritable {
                    AnswerParts::keyed_encoded_parts(key, b"answer", (5 << 1) | 1, Some(&schema))
                } else {
                    AnswerParts::keyed(key, &[0x5a; 512])
                };
                let answer = engine.reply_query(
                    row,
                    key,
                    &(&answer).into(),
                    wz_session_core::query_sink::ReplyFrom::default(),
                );
                let refused = answer.is_err();
                made.push((unwritable, answer));
                if refused {
                    break;
                }
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(5, "demo/unwritable/a"));
        sim.steps_until(&engine, 0, "the callback to run", || {
            !made.lock().unwrap().is_empty()
        });
        let made = made.lock().unwrap().clone();
        let (last, sent) = made.split_last().expect("the callback replied");
        assert_eq!(
            last.1,
            Err(ReplyError::NoRoom),
            "CONTROL: a reply past those held"
        );
        assert!(
            sent.iter().all(|(_, answer)| answer.is_ok()),
            "CONTROL: each reply before it is taken or held"
        );
        assert!(
            sent.iter().filter(|(unwritable, _)| *unwritable).count() >= 2,
            "the unwritable replies are held as their Errs, not refused for room"
        );
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        let heard: Vec<Option<Vec<u8>>> = sent
            .iter()
            .map(|(unwritable, _)| unwritable.then(|| ReplyParts::UNWRITABLE_PAYLOAD.to_vec()))
            .chain([Some(ReplyParts::CUT_PAYLOAD.to_vec())])
            .collect();
        assert_eq!(
            router.seen(|s| s.responses.clone()),
            heard,
            "each reply answered `Ok` reaches the router in its order, an unwritable one as its Err, \
             and last the Err of the one refused"
        );
        let mut answers = vec!["reply"; heard.len()];
        answers.push("final");
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            answers,
            "the Final after them"
        );
    });
}

/// Under `unwritable-reply` = `refuse` a reply whose own bytes the codec cannot write, made while
/// replies before it are held for a link that takes no bytes, is refused to its callback and not
/// held: once the link takes bytes again the router hears the replies made before it and the Final,
/// and nothing in its place. The CONTROL is as many written replies, the last where the unwritable
/// one is, which all go, so the refusal is not the room's. Turned red by a held reply whose Err is written in its
/// place whatever the policy (`SessionLinkActions::write_reply_parts`), or by an answer short of it
/// that ends as a whole one (`Session::judge_reply`).
#[cfg(wz_owes_answers)]
#[test]
fn an_unwritable_reply_made_behind_held_replies_is_refused_under_refuse() {
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 2000;
    each_seed(|seed| {
        // What a callback that makes up to `written` replies, and then one it cannot write where
        // `then_unwritable`, was answered, and what the router heard once the link had room.
        let run = |written: usize, then_unwritable: bool| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let engine = sim.open_ip_under(
                sim.config()
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xf6),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
                answering_unwritable(&sim.config(), UnwritableReply::Refuse),
            );
            let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
            let into = made.clone();
            let schema = "s".repeat(300);
            declare(&engine, "demo/unwritable/**", move |engine, query, row| {
                let key = query.keyexpr;
                let mut made = into.lock().unwrap();
                let mut reply = |answer: AnswerParts<'_>| {
                    let answer = engine.reply_query(
                        row,
                        key,
                        &(&answer).into(),
                        wz_session_core::query_sink::ReplyFrom::default(),
                    );
                    made.push(answer);
                    answer.is_ok()
                };
                if (0..written).all(|_| reply(AnswerParts::keyed(key, &[0x5a; 512])))
                    && then_unwritable
                {
                    let encoding = (5 << 1) | 1;
                    reply(AnswerParts::keyed_encoded_parts(
                        key,
                        b"answer",
                        encoding,
                        Some(&schema),
                    ));
                }
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            router.send(Command::Query(5, "demo/unwritable/a"));
            sim.steps_until(&engine, 0, "the callback to run", || {
                !made.lock().unwrap().is_empty()
            });
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            let made = made.lock().unwrap().clone();
            (
                made,
                router.seen(|s| (s.answers.clone(), s.responses.clone())),
            )
        };
        let (made, _) = run(REPLIES_AT_MOST, false);
        assert_eq!(
            made.last(),
            Some(&Err(ReplyError::NoRoom)),
            "CONTROL: the link took no more, so the reply before it was held"
        );
        let whole = made.len() - 1;
        let (made, heard) = run(whole, false);
        assert_eq!(made, vec![Ok(()); whole], "CONTROL: each written reply");
        assert_eq!(heard.1.len(), whole, "CONTROL: and heard");
        let (made, heard) = run(whole - 1, true);
        assert_eq!(made.len(), whole);
        assert!(
            made[..whole - 1].iter().all(Result::is_ok),
            "CONTROL: each reply before it"
        );
        assert_eq!(
            made[whole - 1],
            Err(ReplyError::Unwritable),
            "seed {seed:#x}: the unwritable reply is refused to its callback"
        );
        let mut answers = vec!["reply"; whole];
        answers.push("final");
        let mut said = vec![None; whole - 1];
        said.push(Some(ReplyParts::CUT_PAYLOAD.to_vec()));
        assert_eq!(heard, (answers, said), "the answer is told short of it");
    });
}

/// A query its callback keeps while the session's link to the router takes no bytes is answered
/// from outside the read once the link takes bytes again: every reply goes out, more of them than
/// the session holds for a link with no room, and the Final after them. The CONTROL is the kept
/// query's Final, which waits for its release. Turned red by a reply made outside the read refused
/// for a link that has room, or by one lost.
#[test]
fn a_kept_query_answered_once_its_link_has_room_sends_every_reply() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf4),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let many = wz_session_core::unsent_replies::UNSENT_ROWS + 2;
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/k/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(6, "demo/k/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "CONTROL: the kept query's Final waits for its release"
        );
        let held = kept.lock().unwrap().take().expect("the kept query");
        for _ in 0..many {
            engine
                .reply_query(
                    held,
                    "demo/k/a",
                    &(&AnswerParts::keyed("demo/k/a", b"later")).into(),
                    wz_session_core::query_sink::ReplyFrom::default(),
                )
                .expect("a reply on a link with room");
        }
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the replies and the final", || {
            router.seen(|s| s.answers.len()) > many
        });
        sim.rest(&engine);
        let mut heard = vec!["reply"; many];
        heard.push("final");
        assert_eq!(router.seen(|s| s.answers.clone()), heard);
    });
}

/// In a form of one thread and one link, a query its callback keeps, answered from outside the read while
/// the session's link to the router takes no bytes, has its replies kept as the reader's are: each
/// kept reply answered `Ok`, the one past them refused to the program and counted, and the link
/// stays up; once the link takes bytes again every reply answered `Ok` reaches the router, the
/// Final after them. CONTROL: each reply before the refused one is answered `Ok`. Turned red by a
/// writer of that form that sends its reply as one that may wait (`Session::send_reply`), whose
/// refusal for want of room nobody reads: the reply is answered `Ok` and never sent. Every other form
/// waits for room with nothing held instead
/// ([`a_reply_made_outside_the_read_waits_for_its_links_room_with_nothing_held`]).
#[cfg(not(any(wz_plans, wz_replies_wait)))]
#[cfg(wz_owes_answers)]
#[test]
fn a_reply_made_outside_the_read_while_its_link_has_no_room_is_kept_on_one_link_of_one_thread() {
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf8),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/out/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        router.send(Command::Query(8, "demo/out/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        let held = kept.lock().unwrap().take().expect("the kept query");
        let mut made = Vec::new();
        for _ in 0..REPLIES_AT_MOST {
            let answer = engine.reply_query(
                held,
                "demo/out/a",
                &(&AnswerParts::keyed("demo/out/a", &[0x5a_u8; 512][..])).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
            );
            let refused = answer.is_err();
            made.push(answer);
            if refused {
                break;
            }
        }
        let (last, sent) = made.split_last().expect("a reply was made");
        assert_eq!(
            *last,
            Err(ReplyError::NoRoom),
            "a reply past those kept is refused to the program"
        );
        assert!(
            sent.iter().all(Result::is_ok),
            "CONTROL: each reply before it is taken or kept"
        );
        assert_eq!(engine.replies_unheld(), 1, "the refused reply is counted");
        assert_eq!(engine.faces_up(), 1, "the link stays up");
        engine.release_query(held);
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        let mut heard = vec!["reply"; sent.len()];
        heard.extend(["reply", "final"]);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            heard,
            "every reply answered `Ok` reaches the router, an Err and the Final after them"
        );
        assert_eq!(heard_of(&router, 8), (sent.len(), 1, 1), "the Err last");
    });
}

/// Where the build writes plans, an answer is decided under the session's lock with no slot of the
/// session's plans taken and written at once to its face: a callback's reply and its Final, and a
/// kept query's reply and the release that sends its Final, each reach the router in order, while
/// the count of plans begun does not move. CONTROL: the queryable's declaration takes a slot.
/// Turned red by an answer written through a plan (`Session::planned_with` in
/// `Session::write_at_query_place`).
#[cfg(wz_plans)]
#[test]
fn an_answer_takes_no_slot_of_the_plans() {
    use std::sync::atomic::Ordering::SeqCst;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf9),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let begun = || engine.takes.plans_begun.load(SeqCst);
        let before = begun();
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/slot/**", move |engine, query, row| {
            if query.keyexpr.ends_with("/kept") {
                *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
            } else {
                reply_own(engine, query, row, b"now").expect("a reply on a link with room");
            }
        });
        assert!(
            begun() > before,
            "CONTROL: the queryable's declaration takes a slot (seed {seed:#x})"
        );
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        let before = begun();
        router.send(Command::Query(12, "demo/slot/now"));
        sim.steps_until(&engine, 0, "the reply and its final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        router.send(Command::Query(13, "demo/slot/kept"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let held = kept.lock().unwrap().take().expect("the kept query");
        engine
            .reply_query(
                held,
                "demo/slot/kept",
                &(&AnswerParts::keyed("demo/slot/kept", b"later")).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
            )
            .expect("a reply on a link with room");
        engine.release_query(held);
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| (s.answers.clone(), s.answer_ids.clone())),
            (
                vec!["reply", "final", "reply", "final"],
                vec![12, 12, 13, 13]
            ),
            "each answer reaches the router, its Final after its reply (seed {seed:#x})"
        );
        assert_eq!(begun(), before, "an answer takes a slot (seed {seed:#x})");
    });
}

/// Where a reply may wait, a query its callback keeps, answered from outside the read while
/// the session's link to the router takes no bytes, waits for the link's room with nothing of the
/// session held: every reply is answered `Ok`, none refused to the program, the one that found no
/// room is written once the link reads again, and every reply reaches the router, the Final after
/// them. CONTROL: a reply waited for room (what was set beside the wait ran), the session free in
/// that wait. Turned red by an answer that gives up a reply its link had no room for where its
/// writer waits for room (`Session::answer_on`), by one that holds the session across its wait, or by
/// one its link took counted lost all the same (`SendWait::says_no_leg`).
#[cfg(all(
    feature = "std",
    feature = "push",
    any(wz_plans, wz_replies_wait),
    wz_owes_answers
))]
#[test]
fn a_reply_made_outside_the_read_waits_for_its_links_room_with_nothing_held() {
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xfa),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/wait/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        router.send(Command::Query(14, "demo/wait/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        let waited = std::rc::Rc::new(std::cell::Cell::new(None));
        {
            let waited = std::rc::Rc::clone(&waited);
            let session = EngineHold::downgrade(&engine);
            sim.beside_withheld_room(move || {
                let free = session
                    .upgrade()
                    .is_some_and(|engine| engine.session_is_free());
                waited.set(Some(free));
                super::sim::room_again(STAND_IN_AT);
            });
        }
        let held = kept.lock().unwrap().take().expect("the kept query");
        let mut made = 0;
        while waited.get().is_none() && made < REPLIES_AT_MOST {
            let answer = engine.reply_query(
                held,
                "demo/wait/a",
                &(&AnswerParts::keyed("demo/wait/a", &[0x5a_u8; 512][..])).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
            );
            assert_eq!(
                answer,
                Ok(()),
                "reply {made} waits for room, not refused (seed {seed:#x})"
            );
            made += 1;
        }
        assert_eq!(
            waited.get(),
            Some(true),
            "CONTROL: a reply waited for room, the session free in its wait (seed {seed:#x})"
        );
        engine.release_query(held);
        sim.rest(&engine);
        let mut heard = vec!["reply"; made];
        heard.push("final");
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            heard,
            "every reply reaches the router, the Final after them (seed {seed:#x})"
        );
        assert_eq!(engine.replies_unheld(), 0, "no reply was refused");
        #[cfg(feature = "session-counts")]
        assert_eq!(
            wz_capi_port::SessionApi::session_counts(&*engine).map(|counts| counts.messages_lost),
            Some(0),
            "nor lost (seed {seed:#x})"
        );
    });
}

/// The lease of a session that sleeps behind a put: its keep-alive tick is where a read that waits for
/// nothing else ends its wait, well inside what the put and what stands behind it wait for their link.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "listen",
    wz_place_waits,
    wz_owes_answers
))]
pub(super) const LEASE_MS: u64 = 600;

/// More reads than a session with one message to take needs to come to rest.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "listen",
    wz_place_waits,
    wz_owes_answers
))]
pub(super) const READS: usize = 64;

/// A put of more fragments than a link takes at once.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "listen",
    wz_place_waits,
    wz_owes_answers
))]
pub(super) const LONG: [u8; 3_500] = [0x5a; 3_500];

/// How long, on `clock`, the first of [`READS`] reads of `engine` that sleeps does: 0 where each
/// ends at once.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "listen",
    wz_place_waits,
    wz_owes_answers
))]
pub(super) fn reads_sleep_for(engine: &impl SessionDrive, clock: &SetClock) -> u64 {
    let from_us = clock.now_us();
    for _ in 0..READS {
        if clock.now_us() > from_us {
            break;
        }
        let _ = SessionDrive::read(engine, false);
    }
    clock.now_us() - from_us
}

/// A declaration a callback makes while the link keeps the rest of a long put for its sender is owed
/// the link and waited for as a reply there is: the read sleeps, and the put's end has the router told
/// at once. It is a callback's as the session's reader stands behind no send, and any other thread's
/// declaration may stand behind the put, which goes on meanwhile and here does not.
/// CONTROL: the link is owed the declaration, and the router told of none, while the put waits.
/// Turned red by a declaration waited for as one refused for the link's room, at which every read
/// ends at once and none sleeps (`Session::write_told_of`, and `Session::write_told` where the faces
/// share the send lock). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "listen",
    wz_place_waits,
    wz_owes_answers,
    not(wz_told_at_once)
))]
#[test]
fn a_declaration_behind_a_put_its_link_keeps_is_waited_for_asleep_and_told_as_the_put_ends() {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sink::SampleRef;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router =
            Rc::new(sim.tcp_stand_in_leasing(STAND_IN_AT, ROUTER_ZID, LEASE_MS, CatchAll::Held));
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    lease_ms: LEASE_MS,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf8),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let made = Arc::new(AtomicBool::new(false));
        {
            let (made, session) = (Arc::clone(&made), EngineHold::downgrade(&engine));
            engine
                .declare_entity_on_wire(
                    "demo/go",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Remote,
                        wz_capi_port::SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            let engine = session.upgrade().expect("the session, in its callback");
                            declare(&engine, "demo/late/**", |_, _, _| {});
                            made.store(true, Ordering::SeqCst);
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
        }
        sim.steps_until(&engine, 0, "the router to see the subscriber", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.spend_idle_waits();
        let before = router.seen(|s| s.declares);
        sim.withhold_room(STAND_IN_AT);
        let slept_us = Rc::new(Cell::new(None));
        {
            let (slept_us, router) = (Rc::clone(&slept_us), Rc::clone(&router));
            let (session, clock) = (EngineHold::downgrade(&engine), sim.clock());
            sim.beside_withheld_room(move || {
                let engine = session.upgrade().expect("the session, in its put's wait");
                super::sim::room_again(STAND_IN_AT);
                router.push("demo/go", b"go");
                for _ in 0..READS {
                    if made.load(Ordering::SeqCst) {
                        break;
                    }
                    let _ = SessionDrive::read(&*engine, false);
                }
                assert!(
                    made.load(Ordering::SeqCst),
                    "CONTROL: the callback ran beside the put"
                );
                assert!(engine.told_owes(0), "CONTROL: the link is owed it");
                let slept = reads_sleep_for(&*engine, &clock);
                assert!(engine.told_owes(0), "CONTROL: it stands behind the put");
                assert_eq!(router.seen(|s| s.declares), before);
                slept_us.set(Some(slept));
            });
        }
        let put = engine.publish_on_wire_all(
            "demo/long",
            &WireKey::literal(),
            &LONG,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        assert!(put.is_ok(), "CONTROL: {put:?} (seed {seed:#x})");
        let slept_us = slept_us.get().expect("CONTROL: the put waited for room");
        assert!(
            slept_us > 0,
            "{READS} reads turned without sleeping while the put stood ahead of the declaration \
             (seed {seed:#x})"
        );
        let ended_us = sim.clock().now_us();
        sim.reads_until(&engine, "the router to be told", || {
            router.seen(|s| s.declares) > before
        });
        assert_eq!(
            sim.clock().now_us(),
            ended_us,
            "the put's end had the declaration told (seed {seed:#x})"
        );
    });
}

/// A reply a callback makes while the link keeps the rest of a long put for its sender waits for that
/// put and not for the link's room, of which there is some: the read sleeps meanwhile, and the
/// sender wakes it as its put ends, so the reply reaches the router with no wait's bound spent after
/// it. CONTROL: the reply was made and heard by nobody while the put waited, and the put arrives.
/// Turned red by a reply waited for as one refused for the link's room (`Session::debts_left`), at
/// which every read ends at once and none sleeps, or by a put whose end wakes no read
/// (`FaceSite::chain_over`), after which the reads spend their waits first.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "listen",
    wz_place_waits,
    wz_owes_answers
))]
#[test]
fn a_reply_behind_a_put_its_link_keeps_is_waited_for_asleep_and_leaves_as_the_put_ends() {
    use std::cell::Cell;
    use std::rc::Rc;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router =
            Rc::new(sim.tcp_stand_in_leasing(STAND_IN_AT, ROUTER_ZID, LEASE_MS, CatchAll::Held));
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    lease_ms: LEASE_MS,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf7),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let made = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&made);
        declare(&engine, "demo/q/**", move |engine, query, row| {
            reply_own(engine, query, row, b"one").expect("a reply sent, or held for its link");
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.spend_idle_waits();
        sim.withhold_room(STAND_IN_AT);
        let slept_us = Rc::new(Cell::new(None));
        {
            let (slept_us, router) = (Rc::clone(&slept_us), Rc::clone(&router));
            let (session, clock) = (EngineHold::downgrade(&engine), sim.clock());
            sim.beside_withheld_room(move || {
                let engine = session.upgrade().expect("the session, in its put's wait");
                super::sim::room_again(STAND_IN_AT);
                router.send(Command::Query(7, "demo/q/a"));
                for _ in 0..READS {
                    if made.load(std::sync::atomic::Ordering::SeqCst) == 1 {
                        break;
                    }
                    let _ = SessionDrive::read(&*engine, false);
                }
                assert_eq!(
                    made.load(std::sync::atomic::Ordering::SeqCst),
                    1,
                    "CONTROL: the query's callback ran beside the put"
                );
                let slept = reads_sleep_for(&*engine, &clock);
                assert!(
                    router.seen(|s| s.answers.is_empty()),
                    "CONTROL: the reply stands behind the put"
                );
                slept_us.set(Some(slept));
            });
        }
        let put = engine.publish_on_wire_all(
            "demo/long",
            &WireKey::literal(),
            &LONG,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        assert!(put.is_ok(), "CONTROL: {put:?} (seed {seed:#x})");
        let slept_us = slept_us.get().expect("CONTROL: the put waited for room");
        assert!(
            slept_us > 0,
            "{READS} reads turned without sleeping while the put stood ahead of the reply \
             (seed {seed:#x})"
        );
        let ended_us = sim.clock().now_us();
        sim.reads_until(&engine, "the reply and its Final", || {
            router.seen(|s| s.answers.len()) == 2
        });
        assert_eq!(
            sim.clock().now_us(),
            ended_us,
            "the put's end woke the read that owed the reply (seed {seed:#x})"
        );
        assert_eq!(router.seen(|s| s.answers.clone()), ["reply", "final"]);
        assert!(
            router.seen(|s| s.samples.iter().any(|(_, payload)| payload == &LONG)),
            "CONTROL: the put arrives whole (seed {seed:#x})"
        );
    });
}

/// The three answers a queryable makes to its query.
#[cfg(all(feature = "std", feature = "push", wz_plans, wz_owes_answers))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnswerKind {
    Put,
    Del,
    Err,
}

/// Every answer a queryable makes.
#[cfg(all(feature = "std", feature = "push", wz_plans, wz_owes_answers))]
const ANSWER_KINDS: [AnswerKind; 3] = [AnswerKind::Put, AnswerKind::Del, AnswerKind::Err];

/// Answer the kept query `row` names, whose key is `key`, with a `kind` that carries `bytes`.
#[cfg(all(feature = "std", feature = "push", wz_plans, wz_owes_answers))]
fn answer_kept(
    engine: &super::sim::IpEngine,
    row: QueryRow,
    key: &str,
    kind: AnswerKind,
    bytes: &[u8],
) -> Result<(), ReplyError> {
    use wz_session_core::query_sink::{ErrParts, ReplyFrom, ReplyMeta};
    let from = ReplyFrom::default();
    match kind {
        AnswerKind::Put => {
            let put = AnswerParts::keyed(key, bytes);
            engine.reply_query(row, key, &(&put).into(), from)
        }
        AnswerKind::Del => {
            let meta = ReplyMeta::new().with_attachment(Some(bytes));
            let del = AnswerParts::keyed_del_meta(key, meta);
            engine.reply_query(row, key, &(&del).into(), from)
        }
        AnswerKind::Err => {
            let err = ErrParts::new(None, None, bytes);
            engine.reply_query(row, key, &(&err).into(), from)
        }
    }
}

/// A session of `sim` whose link to its router waits for room 50 ms, which answers a write its
/// link lost as `unsent` says, and the query its queryable keeps, `demo/spent/a`.
#[cfg(all(feature = "std", feature = "push", wz_plans, wz_owes_answers))]
fn keeping_a_query(
    sim: &Sim,
    unsent: wz_session_core::policy::SendWithoutLink,
) -> (
    super::sim::StandIn,
    EngineHold<super::sim::IpEngine>,
    QueryRow,
) {
    use wz_session_core::session_init_params::TxQueueConf;
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let config = sim
        .config()
        .with(|config| CoopConfig {
            tx_queue: TxQueueConf {
                wait_before_close_us: 50_000,
                expiry_keeps_session: true,
                ..config.tx_queue
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xfb),
            ..asks
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_send_without_link(unsent)
        .expect("the test build's domain holds every value");
    let engine = sim.open_ip_under(config, policy);
    let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
    let slot = kept.clone();
    declare(&engine, "demo/spent/**", move |engine, _query, row| {
        *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
    });
    sim.steps_until(&engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    sim.rest(&engine);
    router.send(Command::Query(15, "demo/spent/a"));
    sim.steps_until(&engine, 0, "the callback to keep the query", || {
        kept.lock().unwrap().is_some()
    });
    sim.rest(&engine);
    let row = kept.lock().unwrap().take().expect("the kept query");
    (router, engine, row)
}

/// A Put, a Del and an Err made outside the read on a link that takes no byte for the whole of its
/// wait for room is each refused to the queryable that made it, as the put whose wait is spent is:
/// it is on no wire and no one keeps it. The session stands, each reply answered `Ok` before the
/// first refused is heard once the link takes bytes again, no refused one among them, and an Err
/// that says the answer was cut and the Final after them. CONTROL: the link held a reply before it was full. Turned red by a reply whose
/// wait was spent answered `Ok` (`SessionLinkActions::reply_went`), or by one that found the
/// link's room behind a reply its query waits for and was written by no pass
/// (`AnswerReply::told`).
#[cfg(all(feature = "std", feature = "push", wz_plans, wz_owes_answers))]
#[test]
fn a_reply_whose_wait_for_room_is_spent_is_refused_whatever_its_kind() {
    use wz_session_core::policy::SendWithoutLink;
    /// More replies than a link's batch and the replies held take together.
    const REPLIES_AT_MOST: usize = 1000;
    for kind in ANSWER_KINDS {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (router, engine, row) = keeping_a_query(&sim, SendWithoutLink::Accept);
            sim.withhold_room(STAND_IN_AT);
            let answer = |kind| answer_kept(&engine, row, "demo/spent/a", kind, &[0x5a; 512]);
            let taken = (0..REPLIES_AT_MOST)
                .take_while(|_| answer(kind).is_ok())
                .count();
            assert!(taken > 0, "CONTROL: the link holds a {kind:?}");
            for next in ANSWER_KINDS {
                assert_eq!(
                    answer(next),
                    Err(ReplyError::NoRoom),
                    "a {next:?} after {taken} of {kind:?} (seed {seed:#x})"
                );
            }
            assert!(!SessionDrive::is_closed(&*engine), "the session is kept");
            sim.give_room(STAND_IN_AT);
            engine.release_query(row);
            sim.rest(&engine);
            let mut heard = vec!["reply"; taken];
            heard.extend(["reply", "final"]);
            assert_eq!(
                router.seen(|s| s.answers.clone()),
                heard,
                "the {kind:?} answered as sent, an Err and the Final after them (seed {seed:#x})"
            );
            assert_eq!(
                router.seen(|s| s.responses.last().cloned().flatten()),
                Some(wz_session_core::reply_stage::ReplyParts::CUT_PAYLOAD.to_vec()),
                "the Err says the answer was cut (seed {seed:#x})"
            );
        });
    }
}

/// A reply whose link is lost while it waits for its room is on no wire, and is refused to the
/// queryable that made it, as zenoh-pico's is (`vendor/zenoh-pico/src/net/primitives.c` @
/// `ret = _Z_ERR_TRANSPORT_TX_FAILED;`), whatever `send-without-link` has its session answer of
/// a put: an ABI whose reply tells its program nothing of its send drops the refusal itself.
/// CONTROL: the reply waited for room, and the link was lost in that wait. Turned red by a reply
/// whose link went answered `Ok` (`Session::send_reply`).
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "threads",
    feature = "publish-targets",
    feature = "listen",
    feature = "query",
    wz_plans,
    wz_owes_answers
))]
#[test]
fn a_reply_whose_link_is_lost_in_its_wait_is_refused_whatever_its_session_says_of_a_put() {
    use wz_session_core::policy::SendWithoutLink;
    const REPLIES_AT_MOST: usize = 1000;
    for unsent in [SendWithoutLink::Refuse, SendWithoutLink::Accept] {
        for kind in ANSWER_KINDS {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let (_router, engine, row) = keeping_a_query(&sim, unsent);
                sim.withhold_room(STAND_IN_AT);
                let lost = std::rc::Rc::new(std::cell::Cell::new(false));
                let beside = std::rc::Rc::clone(&lost);
                sim.beside_withheld_room(move || {
                    super::sim::end_stream_beside(STAND_IN_AT);
                    beside.set(true);
                });
                let last = (0..REPLIES_AT_MOST)
                    .map(|_| answer_kept(&engine, row, "demo/spent/a", kind, &[0x5a; 512]))
                    .find(|_| lost.get());
                assert_eq!(
                    last,
                    Some(Err(ReplyError::NoRoom)),
                    "a {kind:?} under {unsent:?}, its link lost in its wait (seed {seed:#x})"
                );
                engine.release_query(row);
            });
        }
    }
}

/// A program with no read task steps its session and puts from one thread: a blocking put made
/// while its link is owed a query's answers writes them itself and follows them, where the link has
/// room at once and where it has it only later in the put's wait. In a build of one thread, where no
/// send stands behind a wait, the put leaves as its link has room and the program's next read writes
/// them, waiting for nothing. CONTROL: the link owed its answers when the put was made. Turned red by a put that sleeps until the session's reader has
/// written them (`Session::unread_debts`), which is this thread: it leaves once its whole wait is
/// spent, and ahead of them.
#[cfg(all(wz_owes_answers, feature = "push"))]
#[test]
fn a_put_of_the_thread_that_reads_writes_the_answers_it_waits_behind() {
    a_put_behind_owed_answers(|_, put| put());
}

/// [`a_put_of_the_thread_that_reads_writes_the_answers_it_waits_behind`] of a session a driver of the
/// program's turns, on the driver's own thread between two turns. Turned red by a driven read taken
/// for one another thread makes (`Session::is_read_elsewhere`).
#[cfg(all(
    wz_owes_answers,
    wz_behind_waiters,
    feature = "push",
    feature = "driven-reader"
))]
#[test]
fn a_put_between_the_turns_of_a_driven_read_writes_the_answers_it_waits_behind() {
    a_put_behind_owed_answers(|engine, put| {
        let run = engine.arm_driven_reader().expect("armed");
        put();
        engine.end_driven_reader(run);
    });
}

/// The body of [`a_put_of_the_thread_that_reads_writes_the_answers_it_waits_behind`], its put made
/// inside `around`.
#[cfg(all(wz_owes_answers, feature = "push"))]
fn a_put_behind_owed_answers(around: fn(&EngineHold<super::sim::IpEngine>, &mut dyn FnMut())) {
    use wz_session_core::session_init_params::TxQueueConf;
    /// The put's whole wait for room, well inside the session's lease.
    const WAIT_US: u64 = 1_000_000;
    /// What the put may take past the room: a few looks.
    const LOOKS_US: u64 = 10_000;
    for later_us in [0, 200_000] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            let engine = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        tx_queue: TxQueueConf {
                            // The one frame a link of the arena keeps, kept by a lane of its own too.
                            sizes: [1; wz_session_core::qos::Priority::NUM],
                            wait_before_close_us: WAIT_US,
                            ..config.tx_queue
                        },
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xfa),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            declare(&engine, "demo/alone/**", move |engine, query, row| {
                let _ = reply_own(engine, query, row, b"one");
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            let mut asked = 0;
            while !engine.owes_answers_room() {
                assert!(asked < 8192, "a link of no room owes its answers");
                asked += 1;
                router.send(Command::Query(asked, "demo/alone/a"));
                sim.turn();
                sim.steps_until(&engine, 0, "the query to be read", || {
                    sim.waiting_for_the_session() == 0 || engine.owes_answers_room()
                });
            }
            let clock = sim.clock();
            let from_us = clock.now_us();
            if later_us == 0 {
                sim.give_room(STAND_IN_AT);
            } else {
                sim.room_again_at(STAND_IN_AT, from_us + later_us);
            }
            assert!(engine.owes_answers_room(), "CONTROL: the answers are owed");
            let options = wz_session_core::publish_options::PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(wz_session_core::qos::CongestionControl::Block);
            let mut sent = None;
            around(&engine, &mut || {
                sent = Some(engine.publish_on_wire_all(
                    "demo/alone/put",
                    &WireKey::literal(),
                    b"put",
                    &options,
                ));
            });
            let took_us = clock.now_us() - from_us;
            assert!(
                matches!(sent, Some(Ok(_))),
                "the put is sent: {sent:?} (seed {seed:#x})"
            );
            assert!(
                took_us <= later_us + LOOKS_US,
                "the put took {took_us} us, its link's room back at {later_us} (seed {seed:#x})"
            );
            // With one thread no send stands behind another's wait: the program's next read writes them.
            #[cfg(not(wz_behind_waiters))]
            {
                let put_us = clock.now_us();
                SessionDrive::step_once(&*engine, 0).expect("the session steps");
                assert_eq!(clock.now_us(), put_us, "the read waits for nothing");
            }
            assert!(
                !engine.owes_answers_room(),
                "the answers left before the put, or with the next read (seed {seed:#x})"
            );
            sim.rest(&engine);
            assert_eq!(
                router.seen(|s| s.answers.clone()),
                ["reply", "final"].repeat(asked as usize),
                "each query is answered whole"
            );
            assert_eq!(
                router.seen(|s| s.samples.iter().filter(|(_, p)| p == b"put").count()),
                1,
                "the put reaches the router once"
            );
        });
    }
}

/// A link that takes no bytes for longer than the session's wait for room has what the reader
/// owes it settled by the session's expiry policy: the first query's reply is the one frame the
/// stream link keeps of what its stream did not take, its Final finds no room and is left in its
/// row, and the next query the read takes is kept, not handed, while the link owes it. With the
/// policy that keeps the session, the Final's wait is counted, the kept query waits on, and once the
/// link takes bytes again the reply the link kept and the late Final reach the router, and then the kept
/// query is handed and answered; with the policy that
/// closes it, the session is closed. The CONTROL is the session before the wait is spent, the
/// first query alone handed. Turned red by a wait the expiry does not end, by an owed answer let go
/// of before its wait, by one past its wait uncounted or never sent though the link lives, by an answer of the next query
/// lost, or by a query handed before the late Final left, whose reply goes before that Final.
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
#[test]
fn what_a_link_owes_past_its_wait_for_room_is_settled_by_the_expiry_policy() {
    use wz_session_core::session_init_params::TxQueueConf;
    /// The session's wait for room, well inside its lease.
    const WAIT_US: u64 = 50_000;
    // A query whose answers block, as zenoh-pico's replies always do.
    let blocking = wz_session_core::sample::QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        wz_session_core::qos::CongestionControl::Block,
        false,
    );
    for keeps in [true, false] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let base = sim.config();
            let engine = sim.open_ip(
                base.with(|config| CoopConfig {
                    tx_queue: TxQueueConf {
                        // The one frame a link of the arena keeps, kept by a lane of its own too.
                        sizes: [1; wz_session_core::qos::Priority::NUM],
                        wait_before_close_us: WAIT_US,
                        expiry_keeps_session: keeps,
                        ..config.tx_queue
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf3),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            let asked: Arc<Mutex<u8>> = Arc::default();
            let count = asked.clone();
            declare(&engine, "demo/late/**", move |engine, query, row| {
                let mut nth = count.lock().unwrap();
                *nth += 1;
                // The policy that closes the session hands it the next query as it closes, where no
                // link takes a reply.
                let closing = !keeps && *nth > 1;
                let answer = reply_own(engine, query, row, b"one");
                assert!(
                    answer.is_ok() || closing,
                    "query {nth} under keeps={keeps}: a reply held or sent, {answer:?}"
                );
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            router.send(Command::QueryOf(43, "demo/late/a", blocking));
            router.send(Command::QueryOf(44, "demo/late/b", blocking));
            sim.steps_until(&engine, 0, "the first query to be read", || {
                *asked.lock().unwrap() >= 1
            });
            let mut steps = 0;
            sim.steps_until(&engine, 0, "steps with the clock standing still", || {
                steps += 1;
                steps > 20
            });
            assert_eq!(
                *asked.lock().unwrap(),
                1,
                "CONTROL: the next query is kept while the first's answers wait for room"
            );
            assert_eq!(
                engine.answers_expired(),
                0,
                "nothing is let go of in its wait"
            );
            sim.steps_with_time(&engine, 5, "the wait for room to be spent", || {
                engine.answers_expired() >= 1 || SessionDrive::is_closed(&*engine)
            });
            if !keeps {
                sim.steps_until_closed(&engine, "the policy that closes the session to close it");
                return;
            }
            assert!(!SessionDrive::is_closed(&*engine), "the session is kept");
            assert!(
                router.seen(|s| s.answers.is_empty()),
                "nothing reached the router while the link took no bytes"
            );
            let from_us = sim.clock().now_us();
            sim.steps_with_time(&engine, 5, "two waits more", || {
                sim.clock().now_us() - from_us >= 2 * WAIT_US
            });
            assert_eq!(
                *asked.lock().unwrap(),
                1,
                "the next query waits while the link has no room for its answer"
            );
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            assert_eq!(
                *asked.lock().unwrap(),
                2,
                "the kept query reaches the callback"
            );
            assert_eq!(
                engine.answers_expired(),
                1,
                "the first query's Final alone waited past the bound"
            );
            assert_eq!(
                router.seen(|s| (s.answers.clone(), s.answer_ids.clone())),
                (
                    vec!["reply", "final", "reply", "final"],
                    vec![43, 43, 44, 44]
                ),
                "the reply the link kept and the late Final, then the next query's answer"
            );
        });
    }
}

/// A link that takes what it is owed slowly, a write at a time and each well inside the wait for room,
/// is not one that takes nothing: the replies held for it are all sent, and the Final behind them,
/// however long they take together. The CONTROL is that they take longer than one wait. Turned red by a
/// wait counted from the first reply held whatever the link took since (`Session::owed_until`).
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
#[test]
fn a_link_read_slowly_is_sent_every_reply_held_for_it() {
    use wz_session_core::session_init_params::TxQueueConf;
    const WAIT_US: u64 = 50_000;
    /// Between two frames the link takes.
    const EACH_MS: u64 = 30;
    const REPLIES: usize = 6;
    let blocking = wz_session_core::sample::QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        wz_session_core::qos::CongestionControl::Block,
        false,
    );
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let base = sim.config();
        let engine = sim.open_ip(
            base.with(|config| CoopConfig {
                tx_queue: TxQueueConf {
                    sizes: [1; wz_session_core::qos::Priority::NUM],
                    wait_before_close_us: WAIT_US,
                    expiry_keeps_session: true,
                    ..config.tx_queue
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf6),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let told: Arc<Mutex<Vec<bool>>> = Arc::default();
        let into = told.clone();
        declare(&engine, "demo/slow/**", move |engine, query, row| {
            for _ in 0..REPLIES {
                let answer = reply_own(engine, query, row, &[0x5a; 64]);
                into.lock().unwrap().push(answer.is_ok());
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::QueryOf(47, "demo/slow/a", blocking));
        sim.steps_until(&engine, 0, "the query's replies to be made", || {
            told.lock().unwrap().len() == REPLIES
        });
        assert_eq!(*told.lock().unwrap(), [true; REPLIES], "CONTROL: each held");
        let mut waited_ms = 0;
        while heard_of(&router, 47).2 == 0 && waited_ms < 60 * EACH_MS {
            let mut passed = 0;
            sim.steps_with_time(&engine, 5, "the link to take nothing for a while", || {
                passed += 5;
                passed > EACH_MS
            });
            waited_ms += EACH_MS;
            super::sim::room_for_one_write(STAND_IN_AT);
        }
        assert!(waited_ms * 1000 > WAIT_US, "CONTROL: {waited_ms} ms");
        assert_eq!(engine.answers_expired(), 0, "no wait is spent");
        assert_eq!(heard_of(&router, 47), (REPLIES, 0, 1), "seed {seed:#x}");
    });
}

/// A session whose lease and its peer's are a second, asked a query by a peer whose stack is full
/// ([`Sim::fill_stack_of`]) and read at `us_a_byte`, whose [`HELD_FOR_A_FULL_STACK`] replies its
/// link holds for the peer's room: the world, the peer and the session.
#[cfg(wz_owes_answers)]
fn owing_a_full_stack(
    seed: u64,
    us_a_byte: Option<u64>,
) -> (Sim, super::sim::StandIn, EngineHold<super::sim::IpEngine>) {
    let (sim, router, _, engine) = owing_a_full_stack_beside(seed, us_a_byte, None, None);
    (sim, router, engine)
}

/// How long a message waits for a peer that takes nothing in the tests of one spent behind an answer
/// (`TxQueueConf::no_progress_us`): well inside the wait of what the link is owed, which stays owed.
#[cfg(all(
    wz_owes_answers,
    any(feature = "push", all(feature = "query", feature = "listen"))
))]
const BEFORE_THE_ANSWER_US: u64 = 500_000;

/// [`owing_a_full_stack`] of a session also linked to a peer at `beside`, where one is named, whose
/// stack has room: that peer after the first. A message waits for a peer that takes nothing for
/// `window_us` alone, where it is stated.
#[cfg(wz_owes_answers)]
fn owing_a_full_stack_beside(
    seed: u64,
    us_a_byte: Option<u64>,
    beside: Option<std::net::SocketAddr>,
    window_us: Option<u64>,
) -> (
    Sim,
    super::sim::StandIn,
    Option<super::sim::StandIn>,
    EngineHold<super::sim::IpEngine>,
) {
    use wz_session_core::session_init_params::TxQueueConf;
    let blocking = wz_session_core::sample::QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        wz_session_core::qos::CongestionControl::Block,
        false,
    );
    let sim = Sim::new(seed);
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let second = beside.map(|at| sim.tcp_stand_in(at, 0xc8, CatchAll::Held));
    let several = beside.is_some();
    let engine = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                whatami: if several {
                    wz_session_core::WhatAmI::Peer
                } else {
                    config.whatami
                },
                lease_ms: 1_000,
                tx_queue: TxQueueConf {
                    sizes: [1; wz_session_core::qos::Priority::NUM],
                    no_progress_us: window_us,
                    expiry_keeps_session: true,
                    ..config.tx_queue
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf7),
                #[cfg(feature = "listen")]
                dial_set: if several {
                    crate::DialSet::Every
                } else {
                    asks.dial_set
                },
                ..asks
            })
            .dial(
                [Some(STAND_IN_AT), beside]
                    .into_iter()
                    .flatten()
                    .map(|at| format!("tcp/{at}")),
            ),
    );
    sim.steps_until(&engine, 0, "each link to be up", || {
        engine.faces_up() == 1 + usize::from(several)
    });
    let made: Arc<Mutex<Vec<bool>>> = Arc::default();
    let into = made.clone();
    declare(&engine, "demo/full/**", move |engine, query, row| {
        for _ in 0..HELD_FOR_A_FULL_STACK {
            let answer = reply_own(engine, query, row, &[0x5a; 64]);
            into.lock().unwrap().push(answer.is_ok());
        }
    });
    sim.steps_until(&engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    sim.rest(&engine);
    sim.fill_stack_of(STAND_IN_AT, us_a_byte);
    router.send(Command::QueryOf(48, "demo/full/a", blocking));
    sim.steps_until(&engine, 0, "the query's replies to be made", || {
        made.lock().unwrap().len() == HELD_FOR_A_FULL_STACK
    });
    assert_eq!(
        *made.lock().unwrap(),
        [true; HELD_FOR_A_FULL_STACK],
        "CONTROL: each held"
    );
    (sim, router, second, engine)
}

/// A message of the program's, sent while its link owes an answer ([`owing_a_full_stack`]).
#[cfg(all(wz_owes_answers, feature = "push"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BesideAnAnswer {
    Put(wz_session_core::qos::CongestionControl),
    Delete,
    /// A put in several fragments.
    Fragments,
}

#[cfg(all(wz_owes_answers, feature = "push"))]
impl BesideAnAnswer {
    const BLOCKING: [Self; 3] = [
        Self::Put(wz_session_core::qos::CongestionControl::Block),
        Self::Delete,
        Self::Fragments,
    ];

    /// The message made over the links of `engine` alone: what it is answered.
    fn send(self, engine: &super::sim::IpEngine) -> Result<usize, wz_capi_port::FanoutError> {
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::qos::CongestionControl;
        let (options, payload, congestion): (_, &[u8], _) = match self {
            Self::Put(congestion) => (PublishOptions::put(), &[0x5a; 600], congestion),
            Self::Delete => (PublishOptions::del(), &[], CongestionControl::Block),
            Self::Fragments => (
                PublishOptions::put(),
                &[0x5a; 100_000],
                CongestionControl::Block,
            ),
        };
        engine.publish_on_wire_all(
            "demo/beside",
            &WireKey::literal(),
            payload,
            &options
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion),
        )
    }
}

/// How many messages the links of `engine` lost.
#[cfg(all(
    wz_owes_answers,
    any(feature = "push", feature = "replay-cache"),
    feature = "link-facts"
))]
fn lost_on_links(engine: &super::sim::IpEngine) -> u64 {
    wz_capi_port::SessionApi::session_link_counts(engine).messages_lost_this_life
}

/// Each message that may not be dropped, its wait for room spent on a link whose reader owes an
/// answer still, is refused as one the link had no room for, one after another, and lost on no link:
/// it is its caller's still. The CONTROLS are the answer, owed throughout, and the wait, each message's own, or the
/// first's alone where a peer that takes nothing is waited for once (`Session::progress_left_us`). Turned red
/// by a last pass that passes over the link for what it owes (`Session::passes_over`), which leaves
/// the message unsent and answers it sent, or by a refusal counted lost.
#[cfg(all(wz_owes_answers, feature = "push"))]
#[test]
fn each_message_spent_behind_an_answer_owed_is_refused_its_caller() {
    for message in BesideAnAnswer::BLOCKING {
        each_seed(|seed| {
            let (sim, router, _, engine) =
                owing_a_full_stack_beside(seed, None, None, Some(BEFORE_THE_ANSWER_US));
            router.freeze();
            for made in 1..=3 {
                let from_us = sim.clock().now_us();
                let answer = message.send(&engine);
                let took_us = sim.clock().now_us() - from_us;
                let at = format!("{message:?} {made}, seed {seed:#x}, {took_us} us");
                let waits = made == 1 || !cfg!(wz_peer_progress);
                assert_eq!(took_us > 100_000, waits, "CONTROL: {at}");
                assert_eq!(answer, Err(wz_capi_port::FanoutError::Expired), "{at}");
                #[cfg(feature = "link-facts")]
                assert_eq!(lost_on_links(&engine), 0, "{at}");
            }
            assert_eq!(engine.answers_expired(), 0, "CONTROL: owed, seed {seed:#x}");
        });
    }
}

/// Puts made while another put waits behind an answer their link owes, as those of several threads
/// are, are each refused, and lost on no link, once the wait is spent. The CONTROL is that they
/// stood in the wait of the first, which ends last. Turned red as
/// [`each_message_spent_behind_an_answer_owed_is_refused_its_caller`] is.
#[cfg(all(
    wz_owes_answers,
    wz_behind_waiters,
    feature = "push",
    not(any(wz_one_lock, wz_send_lock))
))]
#[test]
fn puts_that_wait_at_once_behind_an_answer_owed_are_each_refused() {
    each_seed(|seed| {
        let (sim, router, _, engine) =
            owing_a_full_stack_beside(seed, None, None, Some(BEFORE_THE_ANSWER_US));
        router.freeze();
        let told = std::rc::Rc::<std::cell::RefCell<Vec<_>>>::default();
        let (session, into) = (EngineHold::clone(&engine), std::rc::Rc::clone(&told));
        sim.beside_withheld_room(move || {
            for put in ["second", "third"] {
                let answer = BesideAnAnswer::BLOCKING[0].send(&session);
                into.borrow_mut().push((put, answer));
            }
        });
        let answer = BesideAnAnswer::BLOCKING[0].send(&engine);
        told.borrow_mut().push(("first", answer));
        let refused = |put| (put, Err(wz_capi_port::FanoutError::Expired));
        let each = ["second", "third", "first"].map(refused);
        assert_eq!(*told.borrow(), each, "seed {seed:#x}");
        #[cfg(feature = "link-facts")]
        assert_eq!(lost_on_links(&engine), 0, "seed {seed:#x}");
        assert_eq!(engine.answers_expired(), 0, "CONTROL: owed, seed {seed:#x}");
    });
}

/// A put that may be dropped, its wait spent on a link that owes an answer and on which no send
/// waits, is dropped there and counted lost. Turned red as
/// [`each_message_spent_behind_an_answer_owed_is_refused_its_caller`] is.
#[cfg(all(wz_owes_answers, feature = "push", feature = "link-facts"))]
#[test]
fn a_droppable_put_spent_behind_an_answer_owed_is_counted_lost() {
    let droppable = BesideAnAnswer::Put(wz_session_core::qos::CongestionControl::Drop);
    each_seed(|seed| {
        let (_sim, router, engine) = owing_a_full_stack(seed, None);
        router.freeze();
        for made in 1..=3 {
            let answer = droppable.send(&engine);
            assert_eq!(lost_on_links(&engine), made, "seed {seed:#x}: {answer:?}");
        }
        assert_eq!(engine.answers_expired(), 0, "CONTROL: owed, seed {seed:#x}");
    });
}

/// A message that may not be dropped, which one link took and another, that owes an answer, had no
/// room for within its wait, is answered as taken in part, and counted lost on that link alone.
/// Turned red as [`each_message_spent_behind_an_answer_owed_is_refused_its_caller`] is.
#[cfg(all(wz_owes_answers, feature = "push", feature = "listen"))]
#[test]
fn a_message_one_link_took_and_one_that_owes_an_answer_did_not_is_taken_in_part() {
    let beside_at = std::net::SocketAddr::from(([10, 0, 0, 3], 7447));
    for message in BesideAnAnswer::BLOCKING {
        each_seed(|seed| {
            let (_sim, router, _beside, engine) =
                owing_a_full_stack_beside(seed, None, Some(beside_at), Some(BEFORE_THE_ANSWER_US));
            router.freeze();
            for made in 1..=3 {
                let at = format!("{message:?} {made}, seed {seed:#x}");
                let answer = message.send(&engine);
                assert_eq!(answer, Err(wz_capi_port::FanoutError::TookInPart), "{at}");
                #[cfg(feature = "link-facts")]
                assert_eq!(lost_on_links(&engine), made, "{at}");
            }
            assert_eq!(engine.answers_expired(), 0, "CONTROL: owed, seed {seed:#x}");
            assert_eq!(engine.faces_up(), 2, "CONTROL: both links stand");
        });
    }
}

/// The report of a put that one link took, and that had its wait spent on another that owes an answer,
/// says of the first that it was sent and of the second that it was dropped. Turned red by a last
/// pass that tells the report of a link it passes over as sent.
#[cfg(all(
    wz_owes_answers,
    wz_write_reports,
    feature = "push",
    feature = "listen",
    feature = "link-report"
))]
#[test]
fn a_put_spent_behind_an_answer_owed_is_reported_dropped_there() {
    use wz_session_core::link_report::LinkOutcome;
    use wz_session_core::publish_options::PublishOptions;
    let beside_at = std::net::SocketAddr::from(([10, 0, 0, 3], 7447));
    each_seed(|seed| {
        let (_sim, router, _beside, engine) =
            owing_a_full_stack_beside(seed, None, Some(beside_at), Some(BEFORE_THE_ANSWER_US));
        router.freeze();
        let report = super::get::Reported::with_room(2);
        let _ = engine.publish_on_wire_all(
            "demo/beside",
            &WireKey::literal(),
            &[0x5a; 600],
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(wz_session_core::qos::CongestionControl::Block)
                .with_link_report(&report),
        );
        let of = |zid| {
            let entries = report.entries().into_iter();
            entries
                .filter(|entry| entry.1 == config_zid(zid))
                .map(|entry| entry.2)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            (of(ROUTER_ZID), of(0xc8)),
            (vec![LinkOutcome::Dropped], vec![LinkOutcome::Sent]),
            "seed {seed:#x}"
        );
    });
}

/// A get whose request had its wait spent on a link that owes an answer is told so once, by what its
/// caller has of it: where no link took it, its call refuses it, its callback told nothing, and it is
/// lost on no link; where another did, its call answers how many took it, and the peer left out is
/// counted on its link and told to the callback by one error as the get ends, the other peer having
/// answered. The links that took it and those that count it lost are all it was sent to. Turned red as
/// [`each_message_spent_behind_an_answer_owed_is_refused_its_caller`] is: the get ends with nothing
/// said of the peer left out; or by a refused get counted lost beside its call's word
/// (`Session::count_full_legs`).
#[cfg(all(wz_owes_answers, feature = "query", feature = "listen"))]
#[test]
fn a_get_spent_behind_an_answer_owed_says_that_a_peer_was_not_asked() {
    let beside_at = std::net::SocketAddr::from(([10, 0, 0, 3], 7447));
    for beside_at in [None, Some(beside_at)] {
        each_seed(|seed| {
            let (sim, router, _beside, engine) =
                owing_a_full_stack_beside(seed, None, beside_at, Some(BEFORE_THE_ANSWER_US));
            router.freeze();
            let mut options = wz_session_core::query_options::QueryOptions::get();
            options.timeout_ms = 60_000;
            let (issued, leg) = super::get::ask(&engine, "demo/ask", &options, None);
            let at = format!("beside {beside_at:?}, seed {seed:#x}");
            // Read before a step, which ends the link of the peer that hangs, its count with it.
            #[cfg(all(feature = "push", feature = "link-facts"))]
            assert_eq!(
                lost_on_links(&engine),
                u64::from(beside_at.is_some()),
                "{at}"
            );
            let answered = match beside_at {
                Some(_) => Ok(1),
                None => Err(wz_capi_port::Refusal::Unavailable),
            };
            assert_eq!(issued, answered, "{at}");
            sim.steps_until(&engine, 0, "the get to end", || leg.lock().unwrap().ended);
            let leg = leg.lock().unwrap();
            let full: &[&[u8]] = if beside_at.is_some() {
                &[b"Link full"]
            } else {
                &[]
            };
            assert_eq!(
                super::get::errors_after(&leg.replies),
                (0, full.to_vec()),
                "{at}"
            );
        });
    }
}

/// A declaration made while its link owes an answer waits for nothing: it is owed to the peer, and
/// told once the peer read what its stack holds.
#[cfg(all(wz_owes_answers, feature = "push"))]
#[test]
fn a_declaration_made_behind_an_answer_owed_is_told_once_there_is_room() {
    each_seed(|seed| {
        let (sim, router, engine) = owing_a_full_stack(seed, Some(10));
        let told = router.seen(|seen| seen.declares);
        declare(&engine, "demo/later", |_, _, _| {});
        assert_eq!(router.seen(|seen| seen.declares), told, "CONTROL");
        sim.steps_with_time(&engine, 10, "the declaration to be told", || {
            router.seen(|seen| seen.declares) > told
        });
        assert_eq!(engine.answers_expired(), 0, "CONTROL, seed {seed:#x}");
    });
}

/// What a session owes a peer that reads nothing holds back nothing but that peer's later queries: a peer beside
/// it is asked and answered, and hears of the session within its lease however long the wait, and a
/// put that may not be dropped waits its own bound in its call: within that lease, or, where it
/// waits for as long as its peer reads (`Session::progress_left_us`), its wait whole. A later query of
/// the peer that is owed is kept, past the wait too, as its answer has no room either. The CONTROL is the wait, longer
/// than the session's lease and under way at each step. Turned red by a wait spent holding the
/// session, by a debt's wait taken for a put's (`SessionLinkActions::blocking_wait_us`), or by a query
/// handed with no room for its answer (`owed::Debts::requests_wait`).
#[cfg(all(wz_owes_answers, feature = "listen", feature = "push"))]
#[test]
fn an_answer_that_waits_for_a_full_stack_holds_back_nothing_else() {
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::TxQueueConf;
    const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    const LEASE_US: u64 = 1_000_000;
    const STEP_MS: u32 = 10;
    let blocking = wz_session_core::sample::QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        CongestionControl::Block,
        false,
    );
    let wait_us = super::client_config().tx_queue.wait_before_close_us;
    assert!(wait_us > 2 * LEASE_US, "CONTROL");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(super::sim::SESSION_HOST);
        let owed = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let beside = sim.tcp_stand_in(BESIDE_AT, 0xc8, CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    lease_ms: LEASE_US / 1_000,
                    tx_queue: TxQueueConf {
                        expiry_keeps_session: true,
                        ..config.tx_queue
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xf8),
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .dial([STAND_IN_AT, BESIDE_AT].map(|at| format!("tcp/{at}"))),
        );
        sim.steps_until(&engine, 0, "both links to be up", || engine.faces_up() == 2);
        let asked: Arc<Mutex<usize>> = Arc::default();
        let count = asked.clone();
        declare(&engine, "demo/full/**", move |engine, query, row| {
            *count.lock().unwrap() += 1;
            // Past what the link's own batches take in any build, so the session owes the rest.
            let full = query.keyexpr.ends_with("/a");
            for _ in 0..if full { 1000 } else { HELD_FOR_A_FULL_STACK } {
                if reply_own(engine, query, row, &[0x5a; 512]).is_err() {
                    break;
                }
            }
        });
        sim.rest(&engine);
        sim.fill_stack_of(STAND_IN_AT, None);
        owed.send(Command::QueryOf(48, "demo/full/a", blocking));
        sim.steps_until(&engine, 0, "the query to be handed", || {
            *asked.lock().unwrap() == 1
        });
        let from_us = sim.clock().now_us();
        owed.send(Command::QueryOf(49, "demo/full/a", blocking));
        beside.send(Command::QueryOf(50, "demo/full/b", blocking));
        // The peer owed asked its second query and is stopped, so it ends no link over a session it
        // hears nothing of.
        sim.turn();
        owed.freeze();
        let (mut written, mut spoke_us, mut silent_us) = (0, from_us, 0);
        sim.steps_with_time(&engine, STEP_MS, "a part of the wait", || {
            let (now_us, now) = (sim.clock().now_us(), sim.recorded_writes()[1].len());
            silent_us = silent_us.max(now_us - spoke_us);
            if now > written {
                (written, spoke_us) = (now, now_us);
            }
            now_us - from_us > 2 * LEASE_US
        });
        assert!(
            silent_us < LEASE_US,
            "the peer beside heard nothing for {silent_us} us (seed {seed:#x})"
        );
        assert_eq!(heard_of(&beside, 50), (HELD_FOR_A_FULL_STACK, 0, 1));
        assert_eq!(engine.answers_expired(), 0, "CONTROL: the debt waits still");
        assert_eq!(
            *asked.lock().unwrap(),
            2,
            "CONTROL: the later query is kept"
        );
        let before_us = sim.clock().now_us();
        let _ = engine.publish_on_wire_all(
            "demo/put",
            &wz_capi_port::WireKey::literal(),
            b"blocking",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        let put_us = sim.clock().now_us() - before_us;
        let put_most_us = if cfg!(wz_peer_progress) {
            wait_us + 10_000
        } else {
            LEASE_US
        };
        assert!(
            put_us < put_most_us,
            "a put waited {put_us} us (seed {seed:#x})"
        );
        sim.steps_with_time(&engine, STEP_MS, "the wait to be spent", || {
            engine.answers_expired() > 0
        });
        let kept_us = sim.clock().now_us() - from_us;
        // The put holds this thread, which settles the wait, for as long as it waits.
        let from_most_us = wait_us.max(before_us - from_us + put_us);
        assert!(
            (wait_us..from_most_us + LEASE_US).contains(&kept_us),
            "the wait was spent in {kept_us} us (seed {seed:#x})"
        );
        let spent_us = sim.clock().now_us();
        sim.steps_with_time(&engine, STEP_MS, "a wait more", || {
            sim.clock().now_us() - spent_us > wait_us
        });
        assert_eq!(
            *asked.lock().unwrap(),
            2,
            "the later query waits past it (seed {seed:#x})"
        );
        assert_eq!(engine.faces_up(), 2, "each link stands");
    });
}

/// How many replies [`owing_a_full_stack`] leaves the link owing.
#[cfg(wz_owes_answers)]
const HELD_FOR_A_FULL_STACK: usize = 6;

/// A stack that filled has room again only once its peer read a part of it, however evenly the peer
/// reads: a link owed an answer meanwhile takes no byte, and is not one whose peer reads nothing. Its
/// answer waits for as long as what the stack holds goes down, and is sent whole. The CONTROLS are the
/// gaps, one past what a KeepAlive leaves of the session's lease and one past the whole wait. Turned
/// red by an answer's wait bounded by the lease, as a send that waits in its call is
/// (`Session::owed_wait_on`), and by one counted from the last byte the stack took alone
/// (`Session::owed_until`).
#[cfg(wz_owes_answers)]
#[test]
fn an_answer_waits_for_as_long_as_its_peer_reads_a_full_stack() {
    let wait_us = super::client_config().tx_queue.wait_before_close_us;
    // 100,000 and 10,000 bytes a second.
    for (us_a_byte, gap_us) in [(10, 873_810), (100, 8_738_100)] {
        assert!(
            gap_us > if us_a_byte == 10 { 500_000 } else { wait_us },
            "CONTROL"
        );
        each_seed(|seed| {
            let (sim, router, engine) = owing_a_full_stack(seed, Some(us_a_byte));
            let from_us = sim.clock().now_us();
            sim.steps_with_time(&engine, 10, "the answer's end", || {
                heard_of(&router, 48).2 > 0
            });
            let took_us = sim.clock().now_us() - from_us;
            assert!(took_us > gap_us, "CONTROL: behind the stack, {took_us} us");
            assert_eq!(engine.answers_expired(), 0, "no wait is spent");
            assert_eq!(
                heard_of(&router, 48),
                (HELD_FOR_A_FULL_STACK, 0, 1),
                "seed {seed:#x}"
            );
        });
    }
}

/// An answer owed to a peer that reads nothing has one wait, the session's `wait_before_close`, and is
/// then settled: nothing of what the stack holds went, so nothing begins the wait again. The CONTROL
/// is what the stack holds, which grows by the session's KeepAlives meanwhile. Turned red by a wait
/// begun again though the peer took nothing (`Session::owed_until`), or by one the session's lease
/// ends.
#[cfg(wz_owes_answers)]
#[test]
fn an_answer_owed_to_a_peer_that_reads_nothing_has_one_wait() {
    const STEP_MS: u32 = 10;
    let wait_us = super::client_config().tx_queue.wait_before_close_us;
    each_seed(|seed| {
        let (sim, router, engine) = owing_a_full_stack(seed, None);
        // Nor does it end the link over a session it hears nothing of: it is stopped.
        router.freeze();
        let from_us = sim.clock().now_us();
        sim.steps_with_time(&engine, STEP_MS, "the wait to be spent", || {
            engine.answers_expired() > 0
        });
        let waited_us = sim.clock().now_us() - from_us;
        assert!(
            sim.full_stack_took() > 0,
            "CONTROL: the stack takes short frames of the session's still"
        );
        assert!(
            (wait_us..=wait_us + 4 * u64::from(STEP_MS) * 1_000).contains(&waited_us),
            "{waited_us} us of {wait_us} (seed {seed:#x})"
        );
    });
}

/// The key of the queries [`keeping_queries`] keeps, and how long is a reply its tests make to them.
#[cfg(all(
    feature = "push",
    feature = "listen",
    wz_plans,
    wz_owes_answers,
    wz_runtime_link_owes
))]
const KEPT: (&str, usize) = ("demo/late/a", 1000);

/// A session whose own lease leaves a blocking message half a second, linked to a peer at each of
/// `peers`, whose program keeps the query each asks, in their order, to answer it outside of the
/// callback: the world, the peers, the session and the queries kept.
#[cfg(all(
    feature = "push",
    feature = "listen",
    wz_plans,
    wz_owes_answers,
    wz_runtime_link_owes
))]
fn keeping_queries(
    seed: u64,
    peers: &[std::net::SocketAddr],
) -> (
    Sim,
    Vec<super::sim::StandIn>,
    EngineHold<super::sim::IpEngine>,
    Vec<QueryRow>,
) {
    use wz_session_core::policy::KeepAlivePace;
    use wz_session_core::policy_binding::PolicyValue;

    let blocking = wz_session_core::sample::QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        wz_session_core::qos::CongestionControl::Block,
        false,
    );
    let sim = Sim::new(seed);
    let routers: Vec<_> = peers
        .iter()
        .zip(ROUTER_ZID..)
        .map(|(&at, zid)| sim.tcp_stand_in(at, zid, CatchAll::None))
        .collect();
    let engine = sim.open_ip(
        sim.config()
            .with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                lease_ms: 1_000,
                keep_alive: wz_session_core::session_init_params::KeepAliveConf::new(
                    // Each pace leaves the half second by a count of its own.
                    match <KeepAlivePace as PolicyValue>::DEFAULT {
                        KeepAlivePace::Tick => 4,
                        KeepAlivePace::AfterLastSend => 2,
                    },
                ),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf9),
                dial_set: crate::DialSet::Every,
                ..asks
            })
            .dial(peers.iter().map(|at| format!("tcp/{at}"))),
    );
    sim.steps_until(&engine, 0, "each link to be up", || {
        engine.faces_up() == peers.len()
    });
    let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
    let into = kept.clone();
    declare(&engine, "demo/late/**", move |engine, _query, row| {
        let row = engine.keep_query(row).expect("room to keep the query");
        into.lock().unwrap().extend(row);
    });
    sim.rest(&engine);
    for (at, router) in routers.iter().enumerate() {
        router.send(Command::QueryOf(60, KEPT.0, blocking));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            kept.lock().unwrap().len() > at
        });
    }
    sim.rest(&engine);
    let rows = kept.lock().unwrap().split_off(0);
    (sim, routers, engine, rows)
}

/// Reply to the kept query `row` from outside of its callback: what the call answered, and the
/// clock it took.
#[cfg(all(
    feature = "push",
    feature = "listen",
    wz_plans,
    wz_owes_answers,
    wz_runtime_link_owes
))]
fn late_reply(
    sim: &Sim,
    engine: &EngineHold<super::sim::IpEngine>,
    row: QueryRow,
) -> (Result<(), ReplyError>, u64) {
    let from_us = sim.clock().now_us();
    let answer = reply_kept(engine, row, KEPT.0, &[0x5a; KEPT.1]);
    (answer, sim.clock().now_us() - from_us)
}

/// The replies a program makes outside of the callback wait for as long as their peer reads what its
/// stack holds, however far apart the stack has room: two thousand of them reach a peer whose stack
/// has room again at 1.3 s, none refused. The CONTROL is the longest call, twice what the session's
/// lease leaves a message. Turned red by a reply's wait bounded by the lease, as a put's is, and
/// not by the rest of its peer (`Session::progress_left_us`).
#[cfg(all(
    feature = "push",
    feature = "listen",
    wz_plans,
    wz_owes_answers,
    wz_runtime_link_owes
))]
#[test]
fn late_replies_wait_for_as_long_as_their_peer_reads_a_full_stack() {
    const REPLIES: usize = 2000;
    each_seed(|seed| {
        let (sim, routers, engine, rows) = keeping_queries(seed, &[STAND_IN_AT]);
        sim.fill_stack_in_lumps_of(STAND_IN_AT, Some(15));
        let mut longest_us = 0;
        for made in 0..REPLIES {
            let (answer, took_us) = late_reply(&sim, &engine, rows[0]);
            assert_eq!(answer, Ok(()), "reply {made} after {took_us} us, {seed:#x}");
            longest_us = longest_us.max(took_us);
            // The thread that reads the links goes on beside the one that answers.
            if made % 50 == 0 {
                SessionDrive::step_once(&*engine, 0).expect("the session steps");
            }
        }
        assert_eq!(engine.faces_up(), 1, "CONTROL: the link stands");
        assert!(longest_us > 1_000_000, "CONTROL: {longest_us} us");
        engine.release_query(rows[0]);
        sim.steps_with_time(&engine, 10, "the answer's end", || {
            heard_of(&routers[0], 60).2 > 0
        });
        assert_eq!(heard_of(&routers[0], 60), (REPLIES, 0, 1), "{seed:#x}");
    });
}

/// A peer that reads nothing is waited for once: the first reply made outside of the callback that its
/// link has no room for stands `wait_before_close` and is refused, and each one after it is refused
/// at once, whether or not the peer says still that it lives. Once the peer reads again each reply
/// waits for it as before, from its first acknowledgement on. The CONTROLs are the KeepAlives that
/// came meanwhile, and the peer's stack, whose room comes later than a put waits. Turned red by a
/// wait that counts what comes of the peer as its progress, by one that forgets the peer rested
/// (`Session::progress_left_us`), or by one that remembers it past what the peer reads.
#[cfg(all(
    feature = "push",
    feature = "listen",
    wz_plans,
    wz_owes_answers,
    wz_runtime_link_owes
))]
#[test]
fn a_peer_that_reads_nothing_is_waited_for_once_by_late_replies() {
    let wait_us = super::client_config().tx_queue.wait_before_close_us;
    for signals in [false, true] {
        each_seed(|seed| {
            let (sim, routers, engine, rows) = keeping_queries(seed, &[STAND_IN_AT]);
            sim.fill_stack_in_lumps_of(STAND_IN_AT, None);
            routers[0].freeze();
            if signals {
                sim.signal_beside_the_stack();
            }
            let mut sent = 0;
            let first_us = loop {
                let (answer, took_us) = late_reply(&sim, &engine, rows[0]);
                if answer.is_err() {
                    assert_eq!(answer, Err(ReplyError::NoRoom));
                    break took_us;
                }
                sent += 1;
                assert!(sent < 1000, "CONTROL: the link fills");
            };
            assert!(
                (wait_us..wait_us + 100_000).contains(&first_us),
                "{first_us} us, {signals}, {seed:#x}"
            );
            for _ in 0..3 {
                let (answer, took_us) = late_reply(&sim, &engine, rows[0]);
                assert_eq!(
                    (answer, took_us),
                    (Err(ReplyError::NoRoom), 0),
                    "{signals}, {seed:#x}"
                );
            }
            assert_eq!(sim.signals_beside_the_stack() > 0, signals, "CONTROL");
            sim.read_full_stack_at(Some(10));
            routers[0].thaw();
            // Nothing says that it reads until its stack is told of the first lump.
            assert_eq!(
                late_reply(&sim, &engine, rows[0]).0,
                Err(ReplyError::NoRoom)
            );
            // The program goes on asking; no step is made, which would find the frozen peer's lease over.
            let mut asked = 0;
            while late_reply(&sim, &engine, rows[0]).0.is_err() {
                asked += 1;
                assert!(asked < 400, "the peer read again, {seed:#x}");
                sim.advance_ms(10);
                sim.turn();
            }
            sent += 1;
            let mut longest_us = 0;
            for made in 0..400 {
                let (answer, took_us) = late_reply(&sim, &engine, rows[0]);
                assert_eq!(answer, Ok(()), "reply {made} read again, {seed:#x}");
                longest_us = longest_us.max(took_us);
                sent += 1;
            }
            assert_eq!(engine.faces_up(), 1, "CONTROL: the link stands");
            assert!(longest_us > 600_000, "CONTROL: {longest_us} us");
            engine.release_query(rows[0]);
            sim.steps_with_time(&engine, 10, "the answer's end", || {
                heard_of(&routers[0], 60).2 > 0
            });
            // The reply refused went once its peer read again, the same to the byte: none is missing.
            assert_eq!(heard_of(&routers[0], 60), (sent, 0, 1), "{seed:#x}");
        });
    }
}

/// A reply that waits for a stopped peer holds back no other peer's: one made to another query while
/// it waits is taken at once and reaches its peer. The CONTROL is the wait it is made in, which ends
/// refused. Turned red by a wait that holds the session, or by the other link's place asked for the
/// stopped one's count (`Session::progress_left_us`).
#[cfg(all(
    feature = "push",
    feature = "listen",
    wz_plans,
    wz_owes_answers,
    wz_runtime_link_owes
))]
#[test]
fn a_late_reply_that_waits_for_a_stopped_peer_holds_back_no_other() {
    const BESIDE_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    each_seed(|seed| {
        let (sim, routers, engine, rows) = keeping_queries(seed, &[STAND_IN_AT, BESIDE_AT]);
        sim.fill_stack_in_lumps_of(STAND_IN_AT, None);
        routers[0].freeze();
        let beside = std::rc::Rc::new(std::cell::Cell::new(None));
        {
            let (beside, clock) = (std::rc::Rc::clone(&beside), sim.clock());
            let (session, row) = (EngineHold::downgrade(&engine), rows[1]);
            sim.beside_withheld_room(move || {
                let engine = session.upgrade().expect("the session, in a wait of it");
                let from_us = clock.now_us();
                let answer = reply_kept(&engine, row, KEPT.0, &[0x5a; KEPT.1]);
                beside.set(Some((answer, clock.now_us() - from_us)));
            });
        }
        let mut sent = 0;
        while late_reply(&sim, &engine, rows[0]).0.is_ok() {
            sent += 1;
            assert!(sent < 1000, "CONTROL: the link fills");
        }
        assert_eq!(beside.get(), Some((Ok(()), 0)), "{seed:#x}");
        engine.release_query(rows[1]);
        sim.steps_until(&engine, 0, "the other answer's end", || {
            heard_of(&routers[1], 60).2 > 0
        });
        assert_eq!(heard_of(&routers[1], 60), (1, 0, 1), "{seed:#x}");
    });
}

/// A reply held above a link that takes no bytes, answered `Ok` as it was held, waits on past its wait
/// for room under the policy that keeps the session: once the link takes bytes again every reply its
/// program was told went reaches the router, with no Err and the Final behind them, for a query its
/// program kept and lets go of later too, whose reply made after that wait goes with them. The query
/// after it is answered whole. The CONTROLS are the wait, spent, and more than the one frame the link
/// keeps told as sent. Turned red by a reply let go of as its wait is spent, by its Final before it,
/// or by a later reply refused for it.
#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
#[test]
fn a_held_reply_outlives_its_wait_for_room_and_leaves_before_its_final() {
    for keeps_query in [false, true] {
        each_seed(|seed| answered_past_the_wait_of_a_held_reply(seed, keeps_query));
    }
}

#[cfg(feature = "queryable")]
#[cfg(wz_owes_answers)]
fn answered_past_the_wait_of_a_held_reply(seed: u64, keeps_query: bool) {
    use wz_session_core::session_init_params::TxQueueConf;
    const WAIT_US: u64 = 50_000;
    let blocking = wz_session_core::sample::QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        wz_session_core::qos::CongestionControl::Block,
        false,
    );
    {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let base = sim.config();
        let engine = sim.open_ip(
            base.with(|config| CoopConfig {
                tx_queue: TxQueueConf {
                    sizes: [1; wz_session_core::qos::Priority::NUM],
                    wait_before_close_us: WAIT_US,
                    expiry_keeps_session: true,
                    ..config.tx_queue
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xf4),
                ..asks
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        let told: Arc<Mutex<Vec<bool>>> = Arc::default();
        let into = told.clone();
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/short/**", move |engine, query, row| {
            if keeps_query && query.keyexpr.ends_with('a') {
                *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
            }
            for payload in [&b"one"[..], b"two", b"three"] {
                let answer = reply_own(engine, query, row, payload);
                into.lock().unwrap().push(answer.is_ok());
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::QueryOf(45, "demo/short/a", blocking));
        sim.steps_until(&engine, 0, "the query's replies to be made", || {
            told.lock().unwrap().len() == 3
        });
        sim.steps_with_time(&engine, 5, "the wait for room to be spent", || {
            engine.answers_expired() >= 1 || SessionDrive::is_closed(&*engine)
        });
        assert!(!SessionDrive::is_closed(&*engine), "the session is kept");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        if let Some(row) = kept.lock().unwrap().take() {
            let late = engine.reply_query(
                row,
                "demo/short/a",
                &(&AnswerParts::keyed("demo/short/a", b"late")).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
            );
            assert_eq!(late, Ok(()), "a reply after that wait");
            engine.release_query(row);
            sim.rest(&engine);
        }
        router.send(Command::QueryOf(46, "demo/short/b", blocking));
        sim.rest(&engine);
        let told = told.lock().unwrap()[..3].iter().filter(|ok| **ok).count();
        assert!(told > 1, "CONTROL: one held (seed {seed:#x})");
        assert_eq!(
            heard_of(&router, 45),
            (told + usize::from(keeps_query), 0, 1),
            "every reply told as sent, no Err, the Final (seed {seed:#x})"
        );
        let after = heard_of(&router, 46);
        assert_eq!(after, (3, 0, 1), "the query after it (seed {seed:#x})");
    }
}

/// A query's replies go out as its callback makes them, more of them than a session has rows for
/// those a link had no room for (`UNSENT_ROWS`), as nothing stages them; one whose payload is past the session's
/// `MAX_REPLY_PAYLOAD_BYTES` is refused to the callback and not sent, and the Final follows the
/// last reply sent, behind an Err that says the answer was cut. A kept query's late reply goes out
/// the same way. The CONTROLS are the replies under the bound, each reaching the router, and the
/// query after it, answered whole, whose Final alone is sent. Turned red by a reply refused for its
/// size with nothing said to whoever asked (`Session::send_reply`).
#[test]
fn replies_go_out_as_they_are_made_with_no_count_and_the_payload_bound() {
    each_seed(|seed| {
        let limits =
            super::entity_tables::lowered(|l| l.select_max_reply_payload_bytes(Quota::at_most(16)));
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let many = wz_session_core::unsent_replies::UNSENT_ROWS + 2;
        let refused: Arc<Mutex<Option<Result<(), ReplyError>>>> = Arc::default();
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let (refusal, slot) = (refused.clone(), kept.clone());
        declare(&engine, "demo/r/**", move |engine, query, row| {
            if query.keyexpr.ends_with("whole") {
                reply_own(engine, query, row, b"small").expect("a reply under the bound");
                return;
            }
            for _ in 0..many {
                reply_own(engine, query, row, b"small").expect("a reply under the bound");
            }
            *refusal.lock().unwrap() = Some(reply_own(engine, query, row, &[0u8; 17]));
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(1, "demo/r/a"));
        sim.steps_until(&engine, 0, "every reply under the bound", || {
            router.seen(|s| s.answers.len()) >= many
        });
        assert_eq!(
            *refused.lock().unwrap(),
            Some(Err(ReplyError::PayloadTooLarge)),
            "a payload past the bound is refused to the callback"
        );
        let held = kept.lock().unwrap().take().expect("the kept query");
        reply_kept(&engine, held, "demo/r/a", b"later").expect("a reply on the query's own key");
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the late reply, the Err and the final", || {
            router.seen(|s| s.answers.len()) >= many + 3
        });
        let mut expected = vec!["reply"; many + 2];
        expected.push("final");
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            expected,
            "every reply under the bound, none past it, an Err, then the final"
        );
        let last = router.seen(|s| s.responses.last().cloned().flatten());
        let cut = wz_session_core::reply_stage::ReplyParts::CUT_PAYLOAD;
        assert_eq!(last.as_deref(), Some(cut), "the Err last");
        router.send(Command::Query(2, "demo/r/whole"));
        sim.steps_until(&engine, 0, "the whole answer's final", || {
            router.seen(|s| s.answers.len()) >= many + 5
        });
        expected.extend(["reply", "final"]);
        assert_eq!(router.seen(|s| s.answers.clone()), expected, "CONTROL");
    });
}

/// A kept query holds nothing of its session but its id: the session's last handle lets the
/// engine go with a query still kept, the rows of its held Finals before its arena, a reply to it
/// once the session is closed is refused, and the close leaves the session reached by nothing. The
/// CONTROL is the session standing while its handle is held. Turned red by a closed session that
/// answers a kept query, tells its reply as sent or is still reached, or by a keep that holds the
/// engine, and so its arena, alive.
#[test]
fn a_query_kept_past_its_session_holds_none_of_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/p/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(5, "demo/p/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let held = kept.lock().unwrap().take().expect("the kept query");
        assert!(
            !wz_capi_port::SessionApi::is_closed(&*engine),
            "CONTROL: the session stands while its handle is held"
        );

        let gone = EngineHold::downgrade(&engine);
        SessionDrive::close(&*engine);
        assert!(
            gone.upgrade().is_none(),
            "closed, the session is reached by nothing"
        );
        let refused = engine.reply_query(
            held,
            "demo/p/a",
            &(&wz_session_core::query_sink::AnswerParts::keyed("demo/p/a", b"late")).into(),
            wz_session_core::query_sink::ReplyFrom::default(),
        );
        assert_eq!(
            refused,
            Err(ReplyError::SessionClosed),
            "a closed session tells of the reply it does not send"
        );
        assert_eq!(
            EngineHold::holders(&engine),
            1,
            "the kept query keeps nothing of the engine alive"
        );
        engine.release_query(held);
        drop(engine);
    });
}

/// Keeping a query, answering it later and letting it go take no memory of the heap: the hold is a
/// row of the session's, which keeps what the replies are built from in its table of kept answers,
/// the caller hands the key to the reply, and the program holds plain values. The allocations counted are
/// the calling thread's, which keeps the query from inside its callback and answers and lets it go
/// after. The CONTROL is each reply and Final reaching the router: the counted calls did their
/// work. Turned red by a keep that copies the query's key or parameters onto the heap or boxes what
/// it holds.
#[test]
fn keeping_answering_and_letting_go_of_a_query_allocate_nothing() {
    each_seed(|seed| {
        use super::redial_heap::counted;

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<(QueryRow, u64)>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/z/**", move |engine, _query, row| {
            let mut held = None;
            let allocations = counted(|| {
                held = engine.keep_query(row).expect("room to keep the query");
            });
            *slot.lock().unwrap() = held.map(|held| (held, allocations));
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(11, "demo/z/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let (held, keeping) = kept.lock().unwrap().take().expect("the kept query");
        let answering = counted(|| {
            reply_kept(&engine, held, "demo/z/a", b"late").expect("a reply on the query's own key");
        });
        let letting_go = counted(|| engine.release_query(held));
        sim.steps_until(&engine, 0, "the reply and the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "final"],
            "CONTROL: the kept query was answered and let go"
        );
        assert_eq!(
            (keeping, answering, letting_go),
            (0, 0, 0),
            "a kept query takes no memory of the heap"
        );
    });
}

/// A reply by the query's row made inside its callback and one made after the callback returned,
/// the query kept, are the one call `reply_query`: both leave, and the release of the keep sends
/// the Final after them. The CONTROL is the wait: with the query kept, no Final follows the two
/// replies however long the session is stepped. Turned red by a `reply_row` that reads a kept
/// row's answer apart from a called one's (one of the two replies is then refused or lost).
#[test]
fn a_reply_in_the_callback_and_one_after_a_keep_are_one_call() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/one/**", move |engine, query, row| {
            let held = engine
                .keep_query(row)
                .expect("room to keep the query")
                .expect("the query this callback answers");
            reply_own(engine, query, row, b"now").expect("a reply inside the callback, by its row");
            *slot.lock().unwrap() = Some(held);
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(31, "demo/one/a"));
        sim.steps_until(&engine, 0, "the callback's reply", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        let held = kept.lock().unwrap().take().expect("the kept query");
        reply_kept(&engine, held, "demo/one/a", b"later")
            .expect("a reply after the callback, by the kept row");
        sim.steps_until(&engine, 0, "the later reply", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply"],
            "CONTROL: both replies left, and no Final while the keep is held"
        );
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 3
        });
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply", "final"]
        );
    });
}

/// A reply goes by the place its query's row came by while the row lives, read off the row once
/// for the answer: one made inside the callback and one made by the kept row both reach the router
/// that asked, none dropped as stale. Once the keep is released the row is retired, and a reply by
/// it is written nowhere. The CONTROL is the two replies of the live row, which leave. Turned red
/// by a reply whose record does not carry the row's place (`RowAnswer::at`): its replies are
/// dropped and counted as stale.
#[cfg(feature = "std")]
#[test]
fn a_reply_goes_by_its_rows_place_while_the_row_lives_and_not_after() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/route/**", move |engine, query, row| {
            let held = engine
                .keep_query(row)
                .expect("room to keep the query")
                .expect("the query this callback answers");
            reply_own(engine, query, row, b"now").expect("a reply inside the callback");
            *slot.lock().unwrap() = Some(held);
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(34, "demo/route/a"));
        sim.steps_until(&engine, 0, "the callback's reply", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        let held = kept.lock().unwrap().take().expect("the kept query");
        reply_kept(&engine, held, "demo/route/a", b"later").expect("a reply by the kept row");
        sim.steps_until(&engine, 0, "the kept row's reply", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply"],
            "CONTROL: both replies of the live row left"
        );
        assert_eq!(engine.queries_stale(), 0, "no reply was dropped as stale");
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 3
        });
        assert_eq!(
            reply_kept(&engine, held, "demo/route/a", b"after"),
            Err(ReplyError::NoQuery),
            "a retired row's reply is refused"
        );
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply", "final"],
            "nothing was written after the row was retired"
        );
    });
}

/// A reply by a row whose callback returned and whose keep was released has no route: it is
/// refused with `ReplyError::NoQuery` and nothing reaches the router after the Final, and so is a
/// reply by the row a callback was handed, once it returned, of a query nobody kept. The CONTROL
/// is the same reply made while the keep is held, which leaves. Turned red by a `reply_row` that
/// answers a row it finds neither in the thread's record nor among the kept ones.
#[test]
fn a_reply_on_a_row_no_callback_answers_and_none_keeps_is_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/gone/**", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        let handed: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let other = handed.clone();
        declare(&engine, "demo/left/**", move |_engine, _query, row| {
            *other.lock().unwrap() = Some(row);
        });
        sim.steps_until(&engine, 0, "the router to see the queryables", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::Query(32, "demo/gone/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let row = kept.lock().unwrap().take().expect("the kept query");
        reply_kept(&engine, row, "demo/gone/a", b"v")
            .expect("CONTROL: a reply while the keep is held");
        engine.release_query(row);
        sim.steps_until(&engine, 0, "the reply and the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(
            reply_kept(&engine, row, "demo/gone/a", b"v"),
            Err(ReplyError::NoQuery),
            "a released row is answered by nothing"
        );
        router.send(Command::Query(33, "demo/left/a"));
        sim.steps_until(&engine, 0, "the unkept query's final", || {
            router.seen(|s| s.answers.len()) >= 3
        });
        let row = handed
            .lock()
            .unwrap()
            .take()
            .expect("the row the callback was handed");
        assert_eq!(
            reply_kept(&engine, row, "demo/left/a", b"v"),
            Err(ReplyError::NoQuery),
            "a callback's row, once it returned, is answered by nothing"
        );
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "final", "final"]
        );
    });
}

/// A keep by the query's row is taken inside its callback alone: the same row kept again from
/// inside the callback is one keep more, whose Final waits for both releases, and kept from
/// outside, after the callback returned, keeps nothing. The CONTROL is the first release, after
/// which the Final still waits. Turned red by a `keep_row` that takes a hold for a row that is
/// not the thread's innermost answer (the outside keep then holds the Final past both releases).
#[test]
fn a_keep_outside_its_callback_is_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        /// The row the callback kept, and what keeping it again from inside the callback gave.
        struct KeptTwice {
            row: QueryRow,
            again: Option<QueryRow>,
        }
        let kept: Arc<Mutex<Option<KeptTwice>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/twice/**", move |engine, _query, row| {
            let held = engine
                .keep_query(row)
                .expect("room to keep the query")
                .expect("the query this callback answers");
            let again = engine.keep_query(held).expect("room to keep it again");
            *slot.lock().unwrap() = Some(KeptTwice { row: held, again });
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(34, "demo/twice/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query twice", || {
            kept.lock().unwrap().is_some()
        });
        let KeptTwice { row, again } = kept.lock().unwrap().take().expect("the kept query");
        assert_eq!(again, Some(row), "kept again from inside its callback");
        assert_eq!(
            engine.keep_query(row),
            Ok(None),
            "kept from outside its callback: nothing"
        );
        engine.release_query(row);
        sim.rest(&engine);
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "CONTROL: one keep is still held"
        );
        engine.release_query(row);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["final"]);
    });
}

/// Answer the query `row` names, whose key is `key`, with `payload` under it, from a thread of its
/// own that this call waits for: what a program does that hands its query to a worker. Built where
/// the session takes calls from threads beside its own (`threads`): without it one thread makes
/// every call (`row_callback::OneThread`), and the values a reply reaches have no lock to keep a
/// second one out.
#[cfg(feature = "threads")]
fn reply_beside<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    row: QueryRow,
    key: &str,
    payload: &[u8],
) -> Result<(), ReplyError> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                engine.reply_query(
                    row,
                    key,
                    &(&AnswerParts::keyed(key, payload)).into(),
                    wz_session_core::query_sink::ReplyFrom::default(),
                )
            })
            .join()
            .expect("the replying thread returns")
    })
}

/// A reply made by another thread while the callback runs, by the row the callback was handed,
/// leaves before the query's Final: zenoh's query answers wherever it is held
/// (`zenoh/src/api/queryable.rs` @ `pub(crate) inner: Arc<QueryInner>,`), and so does
/// zenoh-pico's, counted by reference (`vendor/zenoh-pico/src/api/api.c` @
/// `_Z_OWNED_FUNCTIONS_RC_IMPL(query)`). Turned red by a reply that finds its query by the
/// calling thread alone, which refuses the other thread's with `ReplyError::NoQuery`.
#[cfg(feature = "threads")]
#[test]
fn a_reply_from_another_thread_inside_the_callback_leaves_before_the_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let replied: Arc<Mutex<Option<Result<(), ReplyError>>>> = Arc::default();
        let slot = replied.clone();
        declare(&engine, "demo/beside/**", move |engine, query, row| {
            let answered = reply_beside(engine, row, query.keyexpr, b"beside");
            *slot.lock().unwrap() = Some(answered);
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(40, "demo/beside/a"));
        sim.steps_until(&engine, 0, "the query's final", || {
            router.seen(|s| s.answers.contains(&"final"))
        });
        sim.rest(&engine);
        assert_eq!(
            *replied.lock().unwrap(),
            Some(Ok(())),
            "seed {seed:#x}: the other thread's reply is taken"
        );
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
    });
}

/// A keep taken by another thread while the callback runs holds the query's Final past the
/// callback, and a reply by the kept row, made after the callback returned, leaves before it; the
/// Final follows the release. The CONTROL is the wait with the keep held, which sends nothing.
/// Turned red by a keep that finds its query by the calling thread alone (`Ok(None)`).
#[test]
fn a_keep_from_another_thread_inside_the_callback_holds_the_final_for_a_later_reply() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/aside/**", move |engine, _query, row| {
            let session: &Session<_, SetClock> = engine;
            let held = std::thread::scope(|scope| {
                scope
                    .spawn(|| session.keep_query(row))
                    .join()
                    .expect("the keeping thread returns")
            });
            *slot.lock().unwrap() = Some(
                held.expect("room to keep the query")
                    .expect("the query its callback answers"),
            );
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(41, "demo/aside/a"));
        sim.steps_until(&engine, 0, "the other thread to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "CONTROL: seed {seed:#x}: the kept query's Final waits"
        );
        let held = kept.lock().unwrap().take().expect("the kept query");
        reply_kept(&engine, held, "demo/aside/a", b"later").expect("a reply by the kept row");
        sim.steps_until(&engine, 0, "the late reply", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
    });
}

/// A query kept in its callback is answered after the callback returned from a thread that is not
/// the session's, and its Final leaves only after the last keep is let go of: two keeps, the first
/// released after the reply, and the Final after the second. The CONTROL is the wait after the
/// first release, which sends nothing. Turned red by a reply outside the callback that ends a hold
/// of its own, or one refused for the thread it is made on.
#[cfg(feature = "threads")]
#[test]
fn a_query_kept_past_its_callback_answers_any_thread_and_ends_with_its_last_keep() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<(QueryRow, QueryRow)>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/after/**", move |engine, _query, row| {
            let first = engine.keep_query(row).expect("room to keep the query");
            let second = engine.keep_query(row).expect("room to keep it again");
            *slot.lock().unwrap() = first.zip(second);
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(42, "demo/after/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query twice", || {
            kept.lock().unwrap().is_some()
        });
        let (first, second) = kept.lock().unwrap().take().expect("both keeps");
        reply_beside(&engine, first, "demo/after/a", b"late").expect("a reply from another thread");
        sim.steps_until(&engine, 0, "the reply", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        engine.release_query(first);
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply"],
            "CONTROL: seed {seed:#x}: one keep is still held"
        );
        engine.release_query(second);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
    });
}

/// A row that names the query's request id on another generation of its link names no query the
/// session answers, inside the callback or after it: its keep keeps nothing and its reply is
/// refused, so a row made up or left from an earlier session of the link reaches no query of this
/// one. The CONTROL is the reply by the row the callback was handed, which leaves.
#[test]
fn a_row_of_another_generation_keeps_and_answers_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        type Tried = (
            Result<Option<QueryRow>, wz_capi_port::Refusal>,
            Result<(), ReplyError>,
        );
        let tried: Arc<Mutex<Vec<Tried>>> = Arc::default();
        let slot = tried.clone();
        declare(&engine, "demo/stale/**", move |engine, query, row| {
            for generation in [
                row.generation.wrapping_add(1),
                row.generation.wrapping_sub(1),
            ] {
                let stale = QueryRow { generation, ..row };
                let keep = engine.keep_query(stale);
                let reply = reply_own(engine, query, stale, b"stale");
                slot.lock().unwrap().push((keep, reply));
            }
            reply_own(engine, query, row, b"own").expect("CONTROL: the handed row answers");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(43, "demo/stale/a"));
        sim.steps_until(&engine, 0, "the query's final", || {
            router.seen(|s| s.answers.contains(&"final"))
        });
        sim.rest(&engine);
        assert_eq!(
            *tried.lock().unwrap(),
            vec![(Ok(None), Err(ReplyError::NoQuery)); 2],
            "seed {seed:#x}: neither generation keeps or answers"
        );
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
    });
}

/// Answer the query `row` names, whose key is `query_key`, with `payload` under `key`.
fn reply_under<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    row: QueryRow,
    query_key: &str,
    key: &str,
    payload: &[u8],
) -> Result<(), ReplyError> {
    engine.reply_query(
        row,
        query_key,
        &(&AnswerParts::keyed(key, payload)).into(),
        wz_session_core::query_sink::ReplyFrom::default(),
    )
}

/// The replies of one query among several, in the order the router heard them: the request id of
/// each `reply` of `answers`.
fn replies_heard(router: &super::sim::StandIn) -> Vec<u32> {
    router.seen(|s| {
        s.answers
            .iter()
            .zip(&s.answer_ids)
            .filter(|(answer, _)| **answer == "reply")
            .map(|(_, rid)| *rid)
            .collect()
    })
}

/// A reply keyed outside its query's key is refused with `ReplyError::KeyExprNotMatch`, nothing of
/// it written, whether the query's callback makes it or a program that kept the query does; one
/// keyed under a key that intersects the query's leaves. The CONTROL is the reply under the query's
/// own key. Turned red by a reply staged with its key not judged against its query's, in its
/// callback or by its keep (`stage_answer`).
#[test]
fn a_reply_keyed_outside_its_query_is_refused_in_its_callback_and_by_its_keep() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let (into, slot) = (made.clone(), kept.clone());
        declare(&engine, "demo/adm/**", move |engine, query, row| {
            let key = query.keyexpr;
            let mut made = into.lock().unwrap();
            made.push(reply_under(engine, row, key, key, b"own"));
            made.push(reply_under(engine, row, key, "demo/adm/x", b"inside"));
            made.push(reply_under(engine, row, key, "demo/other/x", b"outside"));
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(40, "demo/adm/*"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let held = kept.lock().unwrap().take().expect("the kept query");
        let later = [
            reply_under(&engine, held, "demo/adm/*", "demo/adm/y", b"inside"),
            reply_under(&engine, held, "demo/adm/*", "demo/other/y", b"outside"),
        ];
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 4
        });
        sim.rest(&engine);
        let made = made.lock().unwrap().clone();
        assert_eq!(
            made.first(),
            Some(&Ok(())),
            "CONTROL: seed {seed:#x}: a reply under the query's own key"
        );
        assert_eq!(
            made,
            vec![Ok(()), Ok(()), Err(ReplyError::KeyExprNotMatch)],
            "in the callback"
        );
        assert_eq!(
            later,
            [Ok(()), Err(ReplyError::KeyExprNotMatch)],
            "by the keep"
        );
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply", "reply", "final"],
            "a refused reply writes nothing"
        );
    });
}

/// A reply stamped by an id of no set byte, which names no clock, is refused and nothing of it is
/// written: zenoh-pico cannot write such a timestamp
/// (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `_Z_DEBUG("Attempted to encode invalid ID 0");`)
/// and a zenoh peer refuses to read one
/// (`commons/zenoh-codec/src/core/timestamp.rs` @ `let id = uhlc::ID::try_from(&id[..size]).map_err(|_| DidntRead)?;`).
/// The CONTROL is the same reply under an id with one byte set, which leaves. Turned red by a
/// session that writes a reply onto its link whatever its timestamp names (`Session::send_reply`).
#[test]
fn a_reply_stamped_by_an_id_that_names_no_clock_is_refused_and_writes_nothing() {
    use wz_session_core::query_sink::ReplyMeta;
    use wz_session_core::sample::TimestampHint;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
        let into = made.clone();
        declare(&engine, "demo/stamp/**", move |engine, query, row| {
            let key = query.keyexpr;
            let mut named = [0_u8; 16];
            named[0] = 1;
            let mut made = into.lock().unwrap();
            for zid in [named, [0_u8; 16]] {
                let stamp = TimestampHint::new(7, &zid).expect("a sixteen-byte id");
                let meta = ReplyMeta::new().with_timestamp(Some(&stamp));
                let parts = AnswerParts::keyed_meta(key, b"stamped", meta);
                made.push(engine.reply_query(
                    row,
                    key,
                    &(&parts).into(),
                    wz_session_core::query_sink::ReplyFrom::default(),
                ));
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(43, "demo/stamp/a"));
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.contains(&"final"))
        });
        sim.rest(&engine);
        let made = made.lock().unwrap().clone();
        assert_eq!(
            made.first(),
            Some(&Ok(())),
            "CONTROL: seed {seed:#x}: a reply stamped by a named clock"
        );
        assert_eq!(made.len(), 2, "both replies were made");
        assert_eq!(made[1], Err(ReplyError::Unwritable), "seed {seed:#x}");
        assert_eq!(
            router.seen(|s| (s.answers.clone(), s.responses.clone())),
            (
                vec!["reply", "reply", "final"],
                vec![None, Some(ReplyParts::CUT_PAYLOAD.to_vec())]
            ),
            "the answer is told short of the reply refused"
        );
    });
}

/// A reply whose own bytes the codec cannot write (an encoding schema past the protocol's `u8`
/// length) is answered as the session's `unwritable-reply` says: under `refuse` it is refused to
/// its callback and the answer ends with an Err that says it was cut, as zenoh-pico's send fails it
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`);
/// under `answer-err` it is answered `Ok` and the router hears the Err in its place. A session
/// opened with no policy stated is zenoh-pico's. The CONTROL is a reply the codec writes, made
/// before it. Turned red by a session that writes the Err in a reply's place whatever its policy
/// (`SessionLinkActions::send_reply_or_err`), tells a callback a reply it refused was sent
/// (`Session::send_reply`), or tells the callback alone (`Session::judge_reply`).
#[test]
fn an_unwritable_reply_is_answered_as_the_sessions_policy_says() {
    each_seed(|seed| {
        for stated in [
            None,
            Some(UnwritableReply::Refuse),
            Some(UnwritableReply::AnswerErr),
        ] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let config = sim.config();
            let engine = match stated {
                Some(value) => {
                    let policy = answering_unwritable(&config, value);
                    sim.open_under(config, policy)
                }
                None => sim.open(config),
            };
            let made: Arc<Mutex<Vec<Result<(), ReplyError>>>> = Arc::default();
            let into = made.clone();
            let schema = "s".repeat(300);
            declare(&engine, "demo/unwritable/**", move |engine, query, row| {
                let key = query.keyexpr;
                let mut made = into.lock().unwrap();
                for parts in [
                    AnswerParts::keyed(key, b"written"),
                    AnswerParts::keyed_encoded_parts(key, b"answer", (5 << 1) | 1, Some(&schema)),
                ] {
                    made.push(engine.reply_query(
                        row,
                        key,
                        &(&parts).into(),
                        wz_session_core::query_sink::ReplyFrom::default(),
                    ));
                }
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            router.send(Command::Query(44, "demo/unwritable/a"));
            sim.steps_until(&engine, 0, "the final", || {
                router.seen(|s| s.answers.contains(&"final"))
            });
            sim.rest(&engine);
            let made = made.lock().unwrap().clone();
            assert_eq!(made.len(), 2, "both replies were made");
            assert_eq!(
                made[0],
                Ok(()),
                "CONTROL: seed {seed:#x}: a reply the codec writes"
            );
            let heard = router.seen(|s| (s.answers.clone(), s.responses.clone()));
            if stated == Some(UnwritableReply::AnswerErr) {
                assert_eq!(made[1], Ok(()), "seed {seed:#x}: answered as sent");
                assert_eq!(
                    heard,
                    (
                        vec!["reply", "reply", "final"],
                        vec![None, Some(ReplyParts::UNWRITABLE_PAYLOAD.to_vec())]
                    ),
                    "the router hears the Err in its place"
                );
            } else {
                assert_eq!(
                    made[1],
                    Err(ReplyError::Unwritable),
                    "seed {seed:#x}, {stated:?}: refused to its callback"
                );
                assert_eq!(
                    heard,
                    (
                        vec!["reply", "reply", "final"],
                        vec![None, Some(ReplyParts::CUT_PAYLOAD.to_vec())]
                    ),
                    "{stated:?}: the answer is told short of it"
                );
            }
        }
    });
}

/// A query that accepts replies under any key (`_anyke`) admits one keyed outside its own, made in
/// its callback and by its keep alike: what a query accepts is read off its parameters as it
/// arrives and kept with its keep. The CONTROL is the same two replies to a query that states
/// nothing, both refused. Turned red by a keep that keeps another acceptance than its query's
/// (`FinalHolds::keep`), or a record of the answer that reads it off no parameters
/// (`Session::answer_of`).
#[test]
fn an_anyke_query_admits_a_reply_outside_its_key_in_its_callback_and_by_its_keep() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        /// A reply's query, by its request id, and how the session answered it.
        type Made = (u32, Result<(), ReplyError>);
        let made: Arc<Mutex<Vec<Made>>> = Arc::default();
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let (into, slot) = (made.clone(), kept.clone());
        declare(&engine, "demo/any/**", move |engine, query, row| {
            let answer = reply_under(engine, row, query.keyexpr, "demo/elsewhere/a", b"in");
            into.lock().unwrap().push((row.rid, answer));
            if let Some(held) = engine.keep_query(row).expect("room to keep the query") {
                slot.lock().unwrap().push(held);
            }
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(41, "demo/any/a"));
        router.send(Command::QueryAnyke(42, "demo/any/a"));
        sim.steps_until(&engine, 0, "both callbacks to keep their queries", || {
            kept.lock().unwrap().len() >= 2
        });
        let held = kept.lock().unwrap().clone();
        let mut later: Vec<Made> = held
            .iter()
            .map(|row| {
                let answer = reply_under(&engine, *row, "demo/any/a", "demo/elsewhere/b", b"later");
                (row.rid, answer)
            })
            .collect();
        for row in held {
            engine.release_query(row);
        }
        sim.steps_until(&engine, 0, "both finals", || {
            router.seen(|s| s.answers.iter().filter(|a| **a == "final").count()) >= 2
        });
        sim.rest(&engine);
        let mut made = made.lock().unwrap().clone();
        made.sort_by_key(|(rid, _)| *rid);
        later.sort_by_key(|(rid, _)| *rid);
        let expected = vec![(41, Err(ReplyError::KeyExprNotMatch)), (42, Ok(()))];
        assert_eq!(
            made.first(),
            expected.first(),
            "CONTROL: seed {seed:#x}: the query that states nothing refuses the reply"
        );
        assert_eq!(made, expected, "in the callback");
        assert_eq!(later, expected, "by the keep");
        assert_eq!(
            replies_heard(&router),
            vec![42, 42],
            "only the query that accepts any key hears the replies"
        );
    });
}

/// An Err answer leaves as its query's Err, with its payload, made in the query's callback and by
/// its keep alike, and the one Final after them. The CONTROL is the Put the callback makes first,
/// which the router hears as a reply with no Err payload. Turned red by an Err answer the engine
/// writes as nothing, or as a Put.
#[test]
fn an_err_answer_leaves_as_its_querys_err_in_its_callback_and_by_its_keep() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/err/**", move |engine, query, row| {
            reply_own(engine, query, row, b"put").expect("a reply on the query's own key");
            let err = wz_session_core::query_sink::ErrParts::new(None, None, b"in-turn");
            engine
                .reply_query(
                    row,
                    query.keyexpr,
                    &(&err).into(),
                    wz_session_core::query_sink::ReplyFrom::default(),
                )
                .expect("an Err answer in the callback");
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(43, "demo/err/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        let held = kept.lock().unwrap().take().expect("the kept query");
        let err = wz_session_core::query_sink::ErrParts::new(None, None, b"kept");
        engine
            .reply_query(
                held,
                "demo/err/a",
                &(&err).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
            )
            .expect("an Err answer by the keep");
        engine.release_query(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 4
        });
        sim.rest(&engine);
        let responses = router.seen(|s| s.responses.clone());
        assert_eq!(
            responses.first(),
            Some(&None),
            "CONTROL: seed {seed:#x}: the Put is heard as a reply"
        );
        assert_eq!(
            responses,
            vec![None, Some(b"in-turn".to_vec()), Some(b"kept".to_vec())],
            "each Err answer is heard as its Err, with its payload"
        );
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["reply", "reply", "reply", "final"]
        );
    });
}

/// A release of a query its callback did not keep lets go of nothing, so the callback's own hold
/// and a keep taken after it stand: the Final waits for the keep's release and leaves once. The
/// CONTROL is the release of the keep, after which the Final leaves. Turned red by a release that
/// lets go of a hold of the query whether or not a keep of it is held
/// (`FinalHolds::release_kept`): the stray release takes the callback's hold, and the Final leaves
/// while the query is kept.
#[test]
fn a_release_of_a_query_not_kept_takes_no_hold_of_its_callbacks() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/stray/**", move |engine, _query, row| {
            engine.release_query(row);
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        router.send(Command::Query(44, "demo/stray/a"));
        sim.steps_until(&engine, 0, "the callback to keep the query", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "seed {seed:#x}: the Final waits for the keep taken after the stray release"
        );
        let held = kept.lock().unwrap().take().expect("the kept query");
        engine.release_query(held);
        sim.steps_until(
            &engine,
            0,
            "CONTROL: the final after the keep's release",
            || router.seen(|s| s.answers.len()) >= 1,
        );
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["final"]);
    });
}

/// A peer's Request whose body is a Put or a Del is a publication whose sender asks to be answered,
/// as zenoh-pico's receive takes one: the subscribers its key reaches are handed the sample, of the
/// body's kind, and the request id is answered with a Final, whether a subscriber was reached or
/// not, no queryable handed anything. Turned red by a publication's Request dropped unread (no
/// sample, no Final, the sender left waiting), by one handed to the subscribers with no Final after
/// it, and by one handed to the queryables as a query.
#[cfg(all(feature = "push", feature = "request-put-del"))]
#[test]
fn a_requests_put_and_del_reach_the_subscriber_and_are_answered_with_a_final() {
    use wz_capi_port::SubscriberSink;
    use wz_session_core::sample_kind::SampleKind;
    use wz_session_core::sink::SampleRef;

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
        let asked: Arc<Mutex<u8>> = Arc::default();
        let count = asked.clone();
        declare(&engine, "demo/r/**", move |_, _, _| {
            *count.lock().unwrap() += 1;
        });
        sim.steps_until(&engine, 0, "the router to see both declarations", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::RequestPublication(21, "demo/r/a", Some(b"p")));
        router.send(Command::RequestPublication(22, "demo/r/a", None));
        // A key no subscriber reaches is answered all the same.
        router.send(Command::RequestPublication(23, "other/a", Some(b"o")));
        sim.steps_until(&engine, 0, "the three Finals", || {
            router.seen(|s| s.answers.len()) >= 3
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
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            ["final"; 3],
            "each publication is answered with a Final alone"
        );
        assert_eq!(
            router.seen(|s| s.answer_ids.clone()),
            [21, 22, 23],
            "under its own request id, in the order sent"
        );
        assert_eq!(
            *asked.lock().unwrap(),
            0,
            "no queryable is handed a publication"
        );
    });
}
