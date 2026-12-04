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

use wz_capi_port::{HeldQueryId, QueryHolder, QueryableSink, SessionDrive, SessionEngine, WireKey};
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::query_sink::{QueryRef, ReplyOut};

use super::entity_tables::open_under;
use super::sim::{each_seed, Sim, SimEngine};
use super::{CatchAll, Command};
use crate::EngineHold;

/// Declare a queryable on `keyexpr` whose callback is `answer`, given what the session holds
/// queries through.
fn declare(
    engine: &SimEngine,
    keyexpr: &str,
    answer: impl Fn(&dyn QueryHolder, &QueryRef<'_>, &mut dyn ReplyOut) + Send + Sync + 'static,
) {
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Queryable {
                history: false,
                complete: false,
                allowed_origin: Locality::Remote,
                sink: QueryableSink::shared(move |query, out, holder| answer(holder, query, out)),
            },
        )
        .expect("the engine has queryables in this build");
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
        let reentered = engine.clone();
        declare(&engine, "demo/q/**", move |_, query, out| {
            // A step from inside the callback: the session's lock is free.
            let _ = SessionDrive::read(&*reentered, false);
            out.send(AnswerParts::keyed(query.keyexpr, b"one"))
                .expect("a reply on the query's own key");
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

/// [`Sim::config`] with pico's queue under `policy`, as the pico ABI builds its session's queue
/// from the policies it opened under.
#[cfg(all(
    feature = "std",
    feature = "query-replies-with-final",
    any(feature = "threads", feature = "listen", feature = "group")
))]
fn under(sim: &Sim, policy: &wz_session_core::policy::SessionPolicy) -> crate::CoopConfig {
    let config = sim.config();
    crate::CoopConfig {
        tx_queue: wz_session_core::session_init_params::TxQueueConf::pico_of_snapshot(
            policy,
            &config.limits,
        ),
        ..config
    }
}

/// The router asks a query of a queryable that replies twice, on a session `config` opens: what
/// the router heard of the answer, in its order, and how many turns of an answer held their
/// link's replies meanwhile.
#[cfg(all(
    feature = "std",
    feature = "query-replies-with-final",
    any(feature = "threads", feature = "listen", feature = "group")
))]
fn two_replies_and_the_holds(sim: &Sim, config: crate::CoopConfig) -> (Vec<&'static str>, usize) {
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(config);
    declare(&engine, "demo/h/**", move |_, query, out| {
        out.send(AnswerParts::keyed(query.keyexpr, b"one"))
            .expect("a reply on the query's own key");
        out.send(AnswerParts::keyed(query.keyexpr, b"two"))
            .expect("a reply on the query's own key");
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
/// holds its link's replies once and lets them go after its Final, so the replies and the Final
/// leave in one send, in the order they were made: from its first reply where the query is
/// handed out of the round, and across its callbacks where the read hands the query out itself
/// (`queries`), whose replies then raise none of their own. The CONTROL is the order: two
/// replies, then the Final. Turned red by a turn that raises no hold (the count stays where it
/// was), a reply that raises another beside the read's, an answer that never lets it go (the
/// Final then never reaches the router), or a queue that reads anything but the policy.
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
            "one hold for the turn, raised by its first reply and let go after its Final"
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
#[cfg(feature = "std")]
#[test]
fn a_query_between_pushes_is_answered_then_finalled_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        declare(&engine, "demo/between/**", move |_, query, out| {
            out.send(AnswerParts::keyed(query.keyexpr, b"one"))
                .expect("a reply on the query's own key");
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

/// A query the callback keeps holds its Final until the C program lets go of it, and a reply made
/// in between goes out before the Final. The CONTROL is the wait: with the query kept, no Final
/// reaches the router however long the session is stepped.
#[test]
fn a_kept_query_holds_its_final_until_it_is_dropped() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<HeldQueryId>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/k/**", move |holder, query, _out| {
            *slot.lock().unwrap() = holder.keep_query(query).expect("room to keep the query");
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
        engine.reply_held(held, "demo/k/a", &mut |out| {
            out.send(AnswerParts::keyed("demo/k/a", b"later"))
                .expect("a reply on the query's own key");
        });
        sim.steps_until(&engine, 0, "the late reply", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        engine.release_held(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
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
        let kept: Arc<Mutex<Option<HeldQueryId>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/t/**", move |holder, query, _out| {
            *slot.lock().unwrap() = holder.keep_query(query).expect("room to keep the query");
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
            engine.reply_held(held, "demo/t/a", &mut |out| {
                out.send(AnswerParts::keyed("demo/t/a", payload))
                    .expect("a reply on the query's own key");
            });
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
        engine.release_held(held);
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
/// Final leaves once, after both replies, in either form of the session: where the round hands the
/// calls out after the dispatch let go of the query, and where the read hands them out itself.
/// Turned red by a Final sent as the dispatch lets go while a call still holds the query, or a
/// second Final as the second call ends.
#[test]
fn a_query_two_queryables_answer_hears_both_replies_before_its_one_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        for keyexpr in ["demo/two/**", "demo/two/*"] {
            declare(&engine, keyexpr, move |_, query, out| {
                out.send(AnswerParts::keyed(query.keyexpr, b"one"))
                    .expect("a reply on the query's own key");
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
        let kept: Arc<Mutex<Option<HeldQueryId>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/keep2/**", move |holder, query, _out| {
            *slot.lock().unwrap() = holder.keep_query(query).expect("room to keep the query");
        });
        declare(&engine, "demo/keep2/*", move |_, query, out| {
            out.send(AnswerParts::keyed(query.keyexpr, b"now"))
                .expect("a reply on the query's own key");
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
        engine.release_held(held);
        sim.steps_until(&engine, 0, "the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.answers.clone()), vec!["reply", "final"]);
    });
}

/// Held to two Finals, a session that keeps two queries refuses the third: its callback never
/// runs, it is counted, and no Final answers it, as zenoh-pico refuses a query it cannot build
/// (it returns before any callback and sends no Final). A kept query let go frees its row, and the
/// next query is held again. The CONTROL is the two kept queries, whose Finals both reach the
/// router.
#[test]
fn a_query_past_the_finals_held_is_refused_without_a_final() {
    each_seed(|seed| {
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(2)));
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let kept: Arc<Mutex<Vec<HeldQueryId>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/f/**", move |holder, query, _out| {
            let held = holder.keep_query(query).expect("room to keep the query");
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
        router.send(Command::Query(3, "demo/f/c"));
        sim.steps_until(&engine, 0, "the third query to be refused", || {
            engine.queries_refused() >= 1
        });
        sim.rest(&engine);
        assert_eq!(held(), 2, "the third query's callback never runs");
        assert_eq!(
            engine.queries_refused(),
            1,
            "the third query is counted once"
        );
        assert!(
            router.seen(|s| s.answers.is_empty()),
            "nothing answers a refused query, and the kept ones wait"
        );

        let first = kept.lock().unwrap().remove(0);
        engine.release_held(first);
        sim.steps_until(&engine, 0, "the first kept query's final", || {
            router.seen(|s| s.answers.len()) >= 1
        });
        router.send(Command::Query(4, "demo/f/d"));
        sim.steps_until(&engine, 0, "the freed row to hold the next query", || {
            held() == 2
        });

        let rest: Vec<HeldQueryId> = kept.lock().unwrap().drain(..).collect();
        for held in rest {
            engine.release_held(held);
        }
        sim.steps_until(&engine, 0, "the kept queries' finals", || {
            router.seen(|s| s.answers.len()) >= 3
        });
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            vec!["final", "final", "final"],
            "three Finals for the three queries held, none for the refused one"
        );
    });
}

/// A query's replies go out as its callback makes them, more of them than the build's
/// `MAX_PENDING_REPLIES`, as nothing stages them; one whose payload is past the session's
/// `MAX_REPLY_PAYLOAD_BYTES` is refused to the callback and not sent, and the Final follows the
/// last reply sent. A kept query's late reply goes out the same way. The CONTROL is the replies
/// under the bound, each reaching the router.
#[test]
fn replies_go_out_as_they_are_made_with_no_count_and_the_payload_bound() {
    each_seed(|seed| {
        use wz_session_core::query_sink::ReplyError;

        let limits =
            super::entity_tables::lowered(|l| l.select_max_reply_payload_bytes(Quota::at_most(16)));
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = open_under(&sim, limits);
        let many = wz_session_core::caps::MAX_PENDING_REPLIES + 2;
        let refused: Arc<Mutex<Option<Result<(), ReplyError>>>> = Arc::default();
        let kept: Arc<Mutex<Option<HeldQueryId>>> = Arc::default();
        let (refusal, slot) = (refused.clone(), kept.clone());
        declare(&engine, "demo/r/**", move |holder, query, out| {
            for _ in 0..many {
                out.send(AnswerParts::keyed(query.keyexpr, b"small"))
                    .expect("a reply under the bound");
            }
            *refusal.lock().unwrap() =
                Some(out.send(AnswerParts::keyed(query.keyexpr, &[0u8; 17])));
            *slot.lock().unwrap() = holder.keep_query(query).expect("room to keep the query");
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
        engine.reply_held(held, "demo/r/a", &mut |out| {
            out.send(AnswerParts::keyed("demo/r/a", b"later"))
                .expect("a reply on the query's own key");
        });
        engine.release_held(held);
        sim.steps_until(&engine, 0, "the late reply and the final", || {
            router.seen(|s| s.answers.len()) >= many + 2
        });
        let mut expected = vec!["reply"; many + 1];
        expected.push("final");
        assert_eq!(
            router.seen(|s| s.answers.clone()),
            expected,
            "every reply under the bound, none past it, then the final"
        );
    });
}

/// A kept query holds nothing of its session but its id: the session's last handle lets the
/// engine go with a query still kept, the rows of its held Finals before its arena, a reply to it
/// once the session is closed answers nothing, and the close leaves the session reached by
/// nothing. The CONTROL is the session standing while its handle is held. Turned red by a closed
/// session that still answers a kept query or is still reached, or by a keep that holds the
/// engine, and so its arena, alive.
#[test]
fn a_query_kept_past_its_session_holds_none_of_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<HeldQueryId>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/p/**", move |holder, query, _out| {
            *slot.lock().unwrap() = holder.keep_query(query).expect("room to keep the query");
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
            !SessionEngine::is_closed(&*engine),
            "CONTROL: the session stands while its handle is held"
        );

        let gone = EngineHold::downgrade(&engine);
        SessionDrive::close(&*engine);
        assert!(
            gone.upgrade().is_none(),
            "closed, the session is reached by nothing"
        );
        let mut answered = false;
        engine.reply_held(held, "demo/p/a", &mut |_out| answered = true);
        assert!(!answered, "a query of a closed session answers nothing");
        assert_eq!(
            EngineHold::holders(&engine),
            1,
            "the kept query keeps nothing of the engine alive"
        );
        engine.release_held(held);
        drop(engine);
    });
}

/// Keeping a query, answering it later and letting it go take no memory of the heap: the hold is a
/// row of the session's, which keeps what the replies are built from in its table of kept answers,
/// the caller hands the key to the reply, and the program holds plain values. Where the tables take
/// their memory on use, that table takes all its rows at the session's first keep, once and never
/// again, so a first query is kept and let go before the one counted. The allocations counted are
/// the calling thread's, which keeps the query from inside its callback and answers and lets it go
/// after. The CONTROL is each reply and Final reaching the router: the counted calls did their
/// work. Turned red by a keep that copies the query's key or parameters onto the heap, boxes what
/// it holds, or takes a table's rows again after its first keep.
#[test]
fn keeping_answering_and_letting_go_of_a_query_allocate_nothing() {
    each_seed(|seed| {
        use super::redial_heap::counted;

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let kept: Arc<Mutex<Option<(HeldQueryId, u64)>>> = Arc::default();
        let slot = kept.clone();
        declare(&engine, "demo/z/**", move |holder, query, _out| {
            let mut held = None;
            let allocations = counted(|| {
                held = holder.keep_query(query).expect("room to keep the query");
            });
            *slot.lock().unwrap() = held.map(|held| (held, allocations));
        });
        sim.steps_until(&engine, 0, "the router to see the queryable", || {
            router.seen(|s| s.declares) >= 1
        });
        let rids: &[u32] = if cfg!(wz_on_use) { &[10, 11] } else { &[11] };
        let mut counts = (0, 0, 0);
        for (n, &rid) in rids.iter().enumerate() {
            router.send(Command::Query(rid, "demo/z/a"));
            sim.steps_until(&engine, 0, "the callback to keep the query", || {
                kept.lock().unwrap().is_some()
            });
            let (held, keeping) = kept.lock().unwrap().take().expect("the kept query");
            let answering = counted(|| {
                engine.reply_held(held, "demo/z/a", &mut |out| {
                    out.send(AnswerParts::keyed("demo/z/a", b"late"))
                        .expect("a reply on the query's own key");
                });
            });
            let letting_go = counted(|| engine.release_held(held));
            let answers = 2 * (n + 1);
            sim.steps_until(&engine, 0, "the reply and the final", || {
                router.seen(|s| s.answers.len()) >= answers
            });
            assert_eq!(
                router.seen(|s| s.answers[answers - 2..].to_vec()),
                vec!["reply", "final"],
                "CONTROL: the kept query was answered and let go"
            );
            counts = (keeping, answering, letting_go);
        }
        assert_eq!(
            counts,
            (0, 0, 0),
            "a kept query takes no memory of the heap"
        );
    });
}
