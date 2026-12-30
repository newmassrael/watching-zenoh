// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keys a peer names that are longer than a session's own: a put, a query, a reply and a token on
//! one are handed under the whole key at any length the session's key arena has room for, the room
//! theirs while the callback runs and given back after it. Each test runs in the simulated world
//! (`tests::sim`) under each seed of its list, the peer the world's stand-in.

use std::sync::{Arc, Mutex};

use wz_capi_port::{HeldKey, KeyAsk, ListenerAsk, LivelinessSink, SubscriberSink, WireKey};
use wz_session_core::caps::MAX_KEYEXPR_BYTES;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::key_arena::block_bytes;
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::sink::SampleRef;
use wz_session_core_test_support as fx;

use super::entity_tables::{declare_subscriber, lowered};
use super::get::{ask, remote_get, settle};
use super::queryable::declare;
use super::sim::{each_seed, Sim, SimEngine, StandIn};
use super::{CatchAll, Command};
use crate::EngineHold;

/// What a peer's message says after the id of the key it declared.
const REST: &str = "/x";

/// The lengths of a key about the session's own bound, and well past it: the last is near the longest
/// message the build rejoins, whose declaration holds the key (`caps::PICO_FRAG_MAX_BYTES`).
const LENGTHS: [usize; 5] = [
    MAX_KEYEXPR_BYTES,
    MAX_KEYEXPR_BYTES + 1,
    1_025,
    3_000,
    3_900,
];

/// Whether the build keeps a peer's key longer than its own.
fn keeps_long() -> bool {
    wz_session_core::caps::PEER_KEYS_RUN_LONGER
}

/// A key of `len` bytes under `demo/long/` ending in `last`.
fn key_of(len: usize, last: char) -> &'static str {
    const UNDER: &str = "demo/long/";
    let filled = String::from_iter(std::iter::repeat_n(last, len - UNDER.len() - REST.len()));
    Box::leak(format!("{UNDER}{filled}{REST}").into_boxed_str())
}

/// The peer declares `key` but for [`REST`] under id 7.
fn declared(sim: &Sim, router: &StandIn, engine: &SimEngine, key: &'static str) {
    let base = key.strip_suffix(REST).expect("a key of these tests");
    settle(sim, router, engine, Command::DeclareKeyexpr(7, base));
}

/// Have the peer say `message`.
fn says(sim: &Sim, router: &StandIn, engine: &SimEngine, message: NetworkMessage) {
    settle(sim, router, engine, Command::Say(Box::new(message)));
}

/// Fill what the session's key arena has given back with keys of another text, as another thread's
/// declarations do while a callback runs, and return what holds them.
fn fill(engine: &SimEngine) -> Vec<HeldKey> {
    let keys = engine.key_arena().expect("the engine keeps a key arena");
    let one = |at: usize| {
        let key = format!("{at:03}{}", "z".repeat(MAX_KEYEXPR_BYTES - 3));
        keys.key(KeyAsk::Hold(&key)).ok().flatten()
    };
    (0..64).map_while(one).collect()
}

/// Let go of `held`.
fn empty(engine: &SimEngine, held: Vec<HeldKey>) {
    let keys = engine.key_arena().expect("the engine keeps a key arena");
    for key in held {
        let _ = keys.key(KeyAsk::Release(key));
    }
}

/// What a callback was handed: the key as it was called, and as it read once the arena was filled
/// beside it.
type Read = Arc<Mutex<Vec<(String, String)>>>;

/// A session of `sim` and its peer.
fn opened(sim: &Sim) -> (StandIn, EngineHold<SimEngine>) {
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    (router, engine)
}

/// Subscribe to `demo/long/**`, each call filling the arena beside its key.
fn subscribed(engine: &EngineHold<SimEngine>) -> Read {
    let read = Read::default();
    let (into, within) = (read.clone(), engine.clone());
    engine
        .declare_entity_on_wire(
            "demo/long/**",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let first = sample.keyexpr.to_owned();
                    let held = fill(&within);
                    let again = sample.keyexpr.to_owned();
                    empty(&within, held);
                    into.lock().unwrap().push((first, again));
                }),
            ),
        )
        .expect("the session declares the subscriber");
    read
}

/// What a callback handed `key` whole read.
fn whole(key: &str) -> (String, String) {
    (key.to_owned(), key.to_owned())
}

/// A put a peer names by the id of a key it declared, with the rest after it or alone, or whole, is heard
/// under its whole key whatever its length, which stands unchanged while the callback runs and other keys
/// take what the arena gave back; and its room goes back with the call. Turned red by a key composed in a
/// row of a fixed length (`Session::hand_long_push_held`), by one whose room is given back before the
/// callbacks return, or by a room that is not given back.
#[test]
fn a_put_is_heard_under_a_key_of_any_length() {
    each_seed(|seed| {
        for len in LENGTHS.into_iter().filter(|_| keeps_long()) {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            let read = subscribed(&engine);
            sim.rest(&engine);
            let key = key_of(len, 'k');
            declared(&sim, &router, &engine, key);
            let used = engine.key_counts().used;
            for push in [
                Command::PushById(7, Some(REST), b"v"),
                Command::Push(key, b"v"),
            ] {
                settle(&sim, &router, &engine, push);
                assert_eq!(*read.lock().unwrap(), [whole(key)], "{len}");
                assert_eq!(engine.key_counts().used, used, "{len}: its room went back");
                read.lock().unwrap().clear();
            }
            settle(&sim, &router, &engine, Command::DeclareKeyexpr(8, key));
            let used = engine.key_counts().used;
            settle(&sim, &router, &engine, Command::PushById(8, None, b"v"));
            assert_eq!(*read.lock().unwrap(), [whole(key)], "{len}: by its id");
            assert_eq!(engine.key_counts().used, used, "{len}: its room went back");
        }
    });
}

/// A query on such a key is asked of the queryable under the whole of it, and ended by its Final alone.
/// Turned red as [`a_put_is_heard_under_a_key_of_any_length`] is, by `DirectSink::request_long`.
#[test]
fn a_query_is_asked_on_a_key_of_any_length() {
    each_seed(|seed| {
        for len in LENGTHS.into_iter().filter(|_| keeps_long()) {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            let read = Read::default();
            let into = read.clone();
            declare(&engine, "demo/long/**", move |engine, query, _row| {
                let first = query.keyexpr.to_owned();
                let held = fill(engine);
                let again = query.keyexpr.to_owned();
                empty(engine, held);
                into.lock().unwrap().push((first, again));
            });
            sim.rest(&engine);
            let key = key_of(len, 'k');
            declared(&sim, &router, &engine, key);
            let used = engine.key_counts().used;
            let query = Command::QueryById(1, 7, Some(REST));
            settle(&sim, &router, &engine, query);
            assert_eq!(*read.lock().unwrap(), [whole(key)], "{len}");
            assert_eq!(router.seen(|s| s.answers.clone()), ["final"], "{len}");
            assert_eq!(engine.key_counts().used, used, "{len}: its room went back");
            read.lock().unwrap().clear();
            settle(&sim, &router, &engine, Command::DeclareKeyexpr(8, key));
            let used = engine.key_counts().used;
            settle(&sim, &router, &engine, Command::QueryById(2, 8, None));
            assert_eq!(*read.lock().unwrap(), [whole(key)], "{len}: by its id");
            assert_eq!(router.seen(|s| s.answers.clone()), ["final"; 2], "{len}");
            assert_eq!(engine.key_counts().used, used, "{len}: its room went back");
        }
    });
}

/// A reply on such a key is handed to its get under the whole of it. Turned red by a reply whose key is
/// past the room of `Session::hand_reply` told to its get as one lost.
#[test]
fn a_reply_is_handed_on_a_key_of_any_length() {
    each_seed(|seed| {
        for len in LENGTHS.into_iter().filter(|_| keeps_long()) {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            settle(&sim, &router, &engine, Command::Silence);
            let key = key_of(len, 'k');
            declared(&sim, &router, &engine, key);
            // A reply held to its get's end leaves its row the room it took for the next one, so what a
            // reply leaves behind is read of the second.
            let used = [(); 2].map(|()| {
                let (issued, leg) = ask(&engine, "demo/long/**", &remote_get(), None);
                assert_eq!(issued, Ok(1), "one leg: the link's peer");
                sim.rest(&engine);
                let rid = router
                    .seen(|seen| seen.request_ids.last().copied())
                    .expect("the peer was asked");
                let named = wz_session_core::wire_key::WireKey::from_parts(7, Some(REST))
                    .expect("a key by its id");
                let reply = wz_session_core::response_build::build_response_reply(rid, named, b"v")
                    .expect("a reply of a few bytes");
                let reply = NetworkMessage::Response(Box::new(reply));
                says(&sim, &router, &engine, reply);
                settle(&sim, &router, &engine, Command::EndReplies(rid));
                let leg = leg.lock().unwrap();
                assert!(leg.ended, "the end came");
                assert_eq!(
                    leg.replies,
                    [(ReplyKind::Put, key.to_owned(), b"v".to_vec())],
                    "{len}"
                );
                engine.key_counts().used
            });
            assert_eq!(used[0], used[1], "{len}: its room went back");
        }
    });
}

/// What a liveliness subscriber was handed: whether each token came, and its key as [`Read`] says.
type Told = Arc<Mutex<Vec<(bool, String, String)>>>;

/// Subscribe to the tokens on `demo/long/**`, `beside` run in each call with the arena filled after it.
fn told_tokens(
    engine: &EngineHold<SimEngine>,
    history: bool,
    beside: impl Fn(&SimEngine) + Send + Sync + 'static,
) -> Told {
    let told = Told::default();
    let (into, within) = (told.clone(), engine.clone());
    engine
        .declare_entity_on_wire(
            "demo/long/**",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(
                history,
                LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                    let first = sample.keyexpr.to_owned();
                    beside(&within);
                    let held = fill(&within);
                    let again = sample.keyexpr.to_owned();
                    empty(&within, held);
                    let came = sample.kind == LivelinessSampleKind::Put;
                    into.lock().unwrap().push((came, first, again));
                }),
            ),
        )
        .expect("the session declares the subscriber");
    told
}

/// What a subscriber told of `key` was handed.
fn told_of(came: bool, key: &str) -> (bool, String, String) {
    (came, key.to_owned(), key.to_owned())
}

/// Token `id` of the peer's on `key` but for [`REST`], named by id 7, or whole.
fn token(id: u64, key: &'static str, by_id: bool) -> NetworkMessage {
    token_said(id, key, by_id, None)
}

/// [`token`], said in answer to Interest `asked`, or to none.
fn token_said(id: u64, key: &'static str, by_id: bool, asked: Option<u64>) -> NetworkMessage {
    let token = if by_id {
        fx::decl_token(id, 7, Some(REST))
    } else {
        fx::decl_token(id, 0, Some(key))
    };
    let declare = match asked {
        Some(asked) => fx::declare_envelope_decl_token_with_interest(token, asked),
        None => fx::declare_envelope_decl_token(token),
    };
    NetworkMessage::Declare(Box::new(fx::stamped(declare)))
}

/// A token on such a key, named by an id and the rest or whole, is heard as it comes, by a subscriber that
/// asks for what is alive, by a liveliness get, and as it goes, retracted or with its link, each under the
/// whole key; and all it took goes back. Turned red by a row that keeps no key longer than the session's own
/// (`RemoteDeclPeer::bind`), by news or a walk with no place for one (`TokenNews`, `KnownWalk`), or by a
/// place that is not given back.
#[test]
fn a_token_is_heard_on_a_key_of_any_length() {
    each_seed(|seed| {
        for len in LENGTHS.into_iter().filter(|_| keeps_long()) {
            for by_id in [true, false] {
                let case = format!("{len}, by its id: {by_id}");
                let sim = Sim::new(seed);
                let (router, engine) = opened(&sim);
                let live = told_tokens(&engine, false, |_| ());
                sim.rest(&engine);
                let key = key_of(len, 'k');
                declared(&sim, &router, &engine, key);
                let used = engine.key_counts().used;
                says(&sim, &router, &engine, token(5, key, by_id));
                assert_eq!(*live.lock().unwrap(), [told_of(true, key)], "{case}");
                let kept = engine.key_counts().used;
                assert!(kept > used, "{case}: its row keeps the key");
                let known = told_tokens(&engine, true, |_| ());
                sim.rest(&engine);
                assert_eq!(known.lock().unwrap().first(), Some(&told_of(true, key)));
                assert_eq!(
                    engine.key_counts().used,
                    kept,
                    "{case}: the walk's went back"
                );
                live.lock().unwrap().clear();
                known.lock().unwrap().clear();
                let undeclared = fx::declare_envelope_undecl_token(fx::undecl_token(5));
                let undeclared = NetworkMessage::Declare(Box::new(fx::stamped(undeclared)));
                says(&sim, &router, &engine, undeclared);
                for told in [&live, &known] {
                    assert_eq!(*told.lock().unwrap(), [told_of(false, key)], "{case}");
                }
                assert_eq!(engine.key_counts().used, used, "{case}: all it took");
                says(&sim, &router, &engine, token(6, key, by_id));
                live.lock().unwrap().clear();
                router.send(Command::Close);
                // The link stands closing until its timeout before its peer's tokens go.
                sim.steps_with_time(&engine, 10, "the token to go with its link", || {
                    *live.lock().unwrap() == [told_of(false, key)]
                });
            }
        }
    });
}

/// A liveliness get is answered by a token on such a key, under the whole of it. Turned red by an answer
/// whose key has no place in the news (`TokenNews::key_room`) told to its get as one lost.
#[test]
fn a_liveliness_get_is_answered_on_a_key_of_any_length() {
    each_seed(|seed| {
        for len in LENGTHS.into_iter().filter(|_| keeps_long()) {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            // The stand-in's own session answers with no key longer than its bound.
            settle(&sim, &router, &engine, Command::MuteInterests);
            let key = key_of(len, 'k');
            declared(&sim, &router, &engine, key);
            let used = engine.key_counts().used;
            for by_id in [true, false] {
                let read = Read::default();
                let (into, within) = (read.clone(), engine.clone());
                let issued = engine.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        "demo/long/**",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::tokens(0),
                    ),
                    None,
                    wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                        let first = reply.keyexpr.to_owned();
                        let held = fill(&within);
                        let again = reply.keyexpr.to_owned();
                        empty(&within, held);
                        into.lock().unwrap().push((first, again));
                    }),
                );
                assert_eq!(issued, Ok(1), "one leg: the link's peer");
                sim.rest(&engine);
                let asked = router
                    .seen(|seen| seen.interest_ids.last().copied())
                    .expect("the peer was asked");
                let answer = token_said(6, key, by_id, Some(asked));
                says(&sim, &router, &engine, answer);
                let end = fx::stamped(fx::declare_envelope_decl_final_with_interest(asked));
                let end = NetworkMessage::Declare(Box::new(end));
                says(&sim, &router, &engine, end);
                assert_eq!(*read.lock().unwrap(), [whole(key)], "{len}, {by_id}");
                let now = engine.key_counts().used;
                assert_eq!(now, used, "{len}, {by_id}: its room went back");
            }
        }
    });
}

/// The key a subscriber is told a token by stands while the session reads, within the callback, that the
/// peer took the token back and declares another key as long: the walk of the history holds the key past its
/// row. The CONTROL is the count of what is told after. Turned red by a walk that names the row's own text.
#[test]
fn a_tokens_key_stands_while_its_retraction_is_read_beside_the_callback() {
    if !keeps_long() {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let live = told_tokens(&engine, false, |_| ());
        sim.rest(&engine);
        let (key, other) = (key_of(3_000, 'k'), key_of(3_000, 'z'));
        says(&sim, &router, &engine, token(5, key, false));
        assert_eq!(*live.lock().unwrap(), [told_of(true, key)]);
        let undeclared = fx::declare_envelope_undecl_token(fx::undecl_token(5));
        let undeclared = NetworkMessage::Declare(Box::new(fx::stamped(undeclared)));
        router.send(Command::Say(Box::new(undeclared)));
        router.send(Command::DeclareKeyexpr(9, other));
        sim.turn();
        let known = told_tokens(&engine, true, |engine| {
            for _ in 0..8 {
                let _ = engine.step_once(0);
            }
        });
        assert_eq!(known.lock().unwrap().first(), Some(&told_of(true, key)));
        sim.rest(&engine);
        assert_eq!(live.lock().unwrap().last(), Some(&told_of(false, key)));
    });
}

/// A put and a query on a key the arena has no room for are let go of, told and counted, the query answered
/// an Err before its Final, and the next on a shorter key is handed. Turned red by a message let go of with
/// no word, or by a room kept for one that was not handed.
#[test]
fn a_key_the_arena_has_no_room_for_is_told_and_counted() {
    use wz_session_core::driver_loop::OwedToProjection;
    use wz_session_core::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED;
    // A build that projects a message, or whose buffer of a key grows, asks the arena for nothing.
    if !keeps_long() || OwedToProjection::BUILT || !KEYEXPR_BUF_IS_FIXED {
        return;
    }
    const LEN: usize = 1_100;
    let room = block_bytes(LEN).expect("a key's block");
    super::warnings::keep();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        // Room for what the peer declares and the session's own keys, and not for the whole key beside.
        let limits = lowered(|l| l.select_key_arena_bytes(room + room / 2));
        let engine = sim.open(sim.config().under(limits));
        let read = subscribed(&engine);
        let asked = Arc::new(Mutex::new(0));
        let into = asked.clone();
        declare(&engine, "demo/long/**", move |_, _query, _row| {
            *into.lock().unwrap() += 1;
        });
        sim.rest(&engine);
        let key = key_of(LEN, 'k');
        declared(&sim, &router, &engine, key);
        assert_eq!(super::warnings::take(), [""; 0], "the key declared is kept");
        let used = engine.key_counts().used;
        settle(
            &sim,
            &router,
            &engine,
            Command::PushById(7, Some(REST), b"v"),
        );
        settle(&sim, &router, &engine, Command::QueryById(1, 7, Some(REST)));
        let told = super::warnings::take();
        assert_eq!(told.len(), 2, "{told:?}");
        for line in &told {
            let says = format!("dropped a put, a query or a reply on a key of {LEN} bytes");
            assert!(line.contains(&says), "{told:?}");
        }
        assert_eq!(*read.lock().unwrap(), [], "no put is heard");
        assert_eq!(*asked.lock().unwrap(), 0, "no query is asked");
        assert_eq!(router.seen(|s| s.answers.clone()), ["reply", "final"]);
        #[cfg(feature = "session-counts")]
        {
            let counts = engine.session_counts().expect("the session is open");
            assert_eq!(counts.messages_dropped, 2);
        }
        assert_eq!(engine.key_counts().used, used, "nothing is kept of them");
        settle(&sim, &router, &engine, Command::Push("demo/long/a", b"v"));
        assert_eq!(*read.lock().unwrap(), [whole("demo/long/a")], "CONTROL");
    });
}

/// A peer whose declared keys fill the session's key arena leaves the program room for its own: what it
/// declares past its part is refused, and the program's next declaration on a key of its own is taken.
/// Turned red by a peer's keys that take the arena to its end, after which the declaration is answered as
/// one that finds its table full.
#[test]
fn a_peer_that_fills_the_key_arena_refuses_no_declaration_of_the_program() {
    use std::sync::atomic::AtomicUsize;
    use wz_session_core::wire_id::ExprId;
    const ARENA: usize = 4_096;
    // Sixteen blocks of it are the arena whole.
    const LEN: usize = 248;
    let whole = ARENA / block_bytes(LEN).expect("a key's block");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let limits = lowered(|l| l.select_key_arena_bytes(ARENA));
        let engine = sim.open(sim.config().under(limits));
        for n in 1..=whole {
            let key: &'static str = Box::leak(format!("{n:p>LEN$}").into_boxed_str());
            let id = ExprId::try_from(n).expect("a few ids");
            settle(&sim, &router, &engine, Command::DeclareKeyexpr(id, key));
        }
        let counts = engine.key_counts();
        assert!(counts.used > ARENA / 8 * 7, "CONTROL: {counts:?}");
        let dropped = Arc::new(AtomicUsize::new(0));
        let own = declare_subscriber(&engine, "demo/own/after", &dropped);
        assert!(own.is_ok(), "{own:?} beside {counts:?}");
    });
}

/// A query on the id of a key the arena had no room to keep, alone or with the rest of its key after it,
/// is answered an Err before its Final and counted, both of them alike: its asker is told that nobody was
/// asked. The CONTROL is one on a key whole, ended by its Final. Turned red by a query on an id that names
/// nothing ended by its Final alone (`Arriving::unread`), which reads as an answer of nothing.
#[test]
fn a_query_on_a_key_the_arena_could_not_keep_is_answered_an_err() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let limits = lowered(|l| l.select_key_arena_bytes(1_024));
        let engine = sim.open(sim.config().under(limits));
        let asked = Arc::new(Mutex::new(0));
        let into = asked.clone();
        declare(&engine, "demo/long/**", move |_, _query, _row| {
            *into.lock().unwrap() += 1;
        });
        sim.rest(&engine);
        settle(
            &sim,
            &router,
            &engine,
            Command::DeclareKeyexpr(7, key_of(3_000, 'k')),
        );
        #[cfg(feature = "session-counts")]
        let unread = || {
            let counts = engine.session_counts().expect("the session is open");
            counts.unread_key_dropped
        };
        #[cfg(feature = "session-counts")]
        let before = unread();
        for (at, rest) in [None, Some(REST)].into_iter().enumerate() {
            let rid = u32::try_from(at + 1).expect("a small number");
            settle(&sim, &router, &engine, Command::QueryById(rid, 7, rest));
            assert_eq!(
                router.seen(|s| s.answers.clone()),
                ["reply", "final"].repeat(at + 1),
                "{rest:?}"
            );
            #[cfg(feature = "session-counts")]
            assert_eq!(unread() - before, u64::from(rid), "{rest:?}: counted");
        }
        assert_eq!(*asked.lock().unwrap(), 0, "no query is asked");
        settle(&sim, &router, &engine, Command::Query(3, "demo/long/a"));
        assert_eq!(*asked.lock().unwrap(), 1, "CONTROL");
        assert_eq!(
            router.seen(|s| s.answers.last().copied()),
            Some("final"),
            "CONTROL"
        );
    });
}

/// What the checker searches of a long key beside its callback (`wz_host_sync::model`), every schedule of
/// the thread that hands it and of the one that reads the session.
#[cfg(all(feature = "threads", feature = "model"))]
mod searches {
    use super::super::sim::every_schedule;
    use super::*;
    use wz_host_sync::model::scope;
    use wz_host_sync::Parker;

    /// The key a history's callback reads stands while another thread reads that the peer took the token
    /// back and declares a key as long, whatever their order. Turned red by a walk that names the row's own
    /// text, whose room the second key then takes (`KnownWalk::hold_long`).
    #[test]
    fn a_tokens_key_stands_while_another_thread_reads_its_retraction() {
        if !keeps_long() {
            return;
        }
        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            let live = told_tokens(&engine, false, |_| ());
            let (key, other) = (key_of(3_000, 'k'), key_of(3_000, 'z'));
            router.send(Command::Say(Box::new(token(5, key, false))));
            sim.reads_until(&engine, "the token known", || {
                live.lock().unwrap().len() == 1
            });
            let (reached, goes_on) = (Arc::<Parker>::default(), Arc::<Parker>::default());
            let (reaches, waits) = (reached.clone(), goes_on.clone());
            // The history's call alone stands: the retraction is told to the same subscriber.
            let history = Mutex::new(true);
            let read = scope(|threads| {
                let declaring = threads.spawn(|| {
                    told_tokens(&engine, true, move |_| {
                        if core::mem::take(&mut *history.lock().unwrap()) {
                            reaches.unpark();
                            waits.park();
                        }
                    })
                });
                reached.park();
                let undeclared = fx::declare_envelope_undecl_token(fx::undecl_token(5));
                let undeclared = NetworkMessage::Declare(Box::new(fx::stamped(undeclared)));
                router.send(Command::Say(Box::new(undeclared)));
                router.send(Command::DeclareKeyexpr(9, other));
                sim.reads_until(&engine, "the retraction read", || {
                    live.lock().unwrap().len() == 2
                });
                goes_on.unpark();
                declaring.join()
            });
            // The retraction's call returns first where it is made beside the one that stands.
            let read = read.lock().unwrap();
            assert!(
                read.contains(&told_of(true, key)),
                "the key it was called with"
            );
        });
    }
}
