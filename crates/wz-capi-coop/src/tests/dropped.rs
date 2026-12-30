// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the log says of a message of the link's peer the session drops with the link kept: a
//! network message whose id names no kind, as an error, and a reply or the end of the replies to a
//! request no get waits for, as a warning; and a declaration its face's rows have no place for, or a
//! query past those the session keeps, as a warning too, and so is a message in fragments longer than
//! the longest the session rejoins. Each is told once with the link it came by, a repeat at each doubling, and the link goes on: the CONTROL of each test is a get the peer answers after it, whose own
//! reply and Final are told of nowhere.
//!
//! No build sends a kind it does not know, so the world rewrites one on its way
//! (`Sim::rewrite_next`): the peer's ResponseFinal becomes a message of the same length whose id
//! names no kind.

use super::get::{ask, remote_get, settle};
use super::sim::{each_seed, Sim, SimEngine, StandIn};
use super::{warnings, CatchAll, Command, Stated};
use crate::EngineHold;

/// A request no get of the session carries.
const UNASKED: wz_session_core::wire_id::RequestId = 999;

/// The ResponseFinal of [`UNASKED`] on the wire, its id in the header's low five bits.
const FINAL: [u8; 3] = [0x1A, 0xE7, 0x07];

/// A session of the world and the stand-in it dials, which answers a get on `demo/dropped/**`.
fn opened(sim: &Sim) -> (StandIn, EngineHold<SimEngine>) {
    opened_with(sim, |_| {})
}

/// [`opened`], what the session states of its own made by `states`.
fn opened_with(sim: &Sim, states: impl FnOnce(&mut Stated)) -> (StandIn, EngineHold<SimEngine>) {
    let mut config = sim.config();
    states(&mut config);
    let policy = crate::engine::resolve_policy(&config);
    opened_under(sim, config, policy)
}

/// [`opened`] of `config` under `policy`, the snapshot of the session's policies.
fn opened_under(
    sim: &Sim,
    config: Stated,
    policy: wz_session_core::policy::SessionPolicy,
) -> (StandIn, EngineHold<SimEngine>) {
    warnings::keep();
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open_under(config, policy);
    settle(
        sim,
        &router,
        &engine,
        Command::Answer("demo/dropped/**", b"r"),
    );
    assert_eq!(warnings::take(), [""; 0], "CONTROL: nothing dropped yet");
    assert_eq!(
        warnings::take_errors(),
        [""; 0],
        "CONTROL: nothing dropped yet"
    );
    counted(&engine, 0);
    (router, engine)
}

/// A get the peer answers is answered and ends, with the log told nothing of it and nothing counted.
fn answers_on(sim: &Sim, engine: &EngineHold<SimEngine>) {
    let before = received_dropped(&**engine);
    let (issued, leg) = ask(engine, "demo/dropped/a", &remote_get(), None);
    assert_eq!(issued, Ok(1), "one leg: the link's peer");
    sim.reads_until(engine, "CONTROL: the get to end", || {
        leg.lock().unwrap().ended
    });
    assert_eq!(leg.lock().unwrap().replies.len(), 1, "CONTROL: its reply");
    assert_eq!(
        received_dropped(&**engine),
        before,
        "CONTROL: nothing let go of"
    );
    assert_eq!(warnings::take(), [""; 0], "CONTROL: an answer waited for");
    assert_eq!(
        warnings::take_errors(),
        [""; 0],
        "CONTROL: an answer waited for"
    );
}

/// The one line written since the last look, an error where `error` and a warning elsewhere, and
/// none at the other level: it names a link, and `what` it dropped.
fn told(error: bool, what: &str) {
    let (warned, other) = if error {
        (warnings::take_errors(), warnings::take())
    } else {
        (warnings::take(), warnings::take_errors())
    };
    assert_eq!(other, [""; 0], "{what}: not at the other level");
    assert_eq!(warned.len(), 1, "{what}: {warned:?}");
    assert!(
        warned[0].starts_with("link to ") && warned[0].contains(what),
        "{what}: {warned:?}"
    );
}

/// A message of each of two ids that name no kind is told as an error with its id and its bytes,
/// and counted, and the link reads on. Turned red by a walk that passes over the message and tells nothing
/// (`EachRecord::leave_undecoded`), by an engine that hands the event to its planes
/// (`DirectSink::event`), or by one that tells it as a warning (`dropped::tell`).
#[test]
fn an_id_that_names_no_kind_is_told_as_an_error_with_the_link_it_came_by() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        for (so_far, kind) in (1..).zip([0x17, 0x18]) {
            sim.rewrite_next(&FINAL, &[kind, FINAL[1], FINAL[2]]);
            settle(&sim, &router, &engine, Command::EndReplies(UNASKED));
            told(
                true,
                &format!("a network message of id {kind:#04x}, which names no kind"),
            );
            counted(&engine, so_far);
        }
        answers_on(&sim, &engine);
    });
}

/// A reply and the end of the replies to a request no get carries are each told with the request,
/// as a warning, the reply alone counted, and the link reads on. Turned red by a session that drops
/// them with no word (`dropped::tell_unasked`), or tells them as errors, or by one that counts an
/// end, with which nothing is lost.
#[test]
fn an_answer_nobody_waits_for_is_told_with_its_request() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        settle(&sim, &router, &engine, Command::TellTimeout(UNASKED));
        told(false, "a reply to request 999,");
        counted(&engine, 1);
        settle(&sim, &router, &engine, Command::EndReplies(UNASKED));
        told(false, "the end of the replies to request 999,");
        counted(&engine, 1);
        answers_on(&sim, &engine);
    });
}

/// A declaration past the rows of its kind is told as a warning that names the kind, and the one
/// they hold is told of nowhere; a peer that declares on is told of at each doubling, each past them
/// is counted, and the link reads on. Turned red by an engine that hands on no refusal of the rows
/// (`ControlParts::dispatch_declare_record`), or tells one of a declaration that was kept
/// (`dropped::tell_refused`).
#[test]
fn a_declaration_past_the_rows_is_told_with_its_kind() {
    use wz_session_core::limit_binding::Quota;
    type Declares = fn(wz_session_core::wire_id::EntityId, &'static str) -> Command;
    let kinds: &[(&str, Declares)] = &[
        ("subscriber", Command::DeclareSubscriber),
        #[cfg(feature = "liveliness")]
        ("liveliness token", Command::DeclareToken),
    ];
    // A build whose domain is one value states no lower quota.
    if wz_session_core::limits::SessionLimits::defaults()
        .select_max_remote_decls(Quota::at_most(1))
        .is_err()
    {
        return;
    }
    each_seed(|seed| {
        for (named, declares) in kinds {
            let sim = Sim::new(seed);
            let (router, engine) = opened_with(&sim, |config| {
                config
                    .limits
                    .select_max_remote_decls(Quota::at_most(1))
                    .expect("the quota the test began by asking for");
            });
            settle(&sim, &router, &engine, declares(1, "demo/held"));
            assert_eq!(warnings::take(), [""; 0], "CONTROL: {named}, held");
            counted(&engine, 0);
            settle(&sim, &router, &engine, declares(2, "demo/past"));
            told(false, &format!("kept no row of a peer's {named} ("));
            counted(&engine, 1);
            settle(&sim, &router, &engine, declares(3, "demo/past/more"));
            told(false, "; 2 so far");
            settle(&sim, &router, &engine, declares(4, "demo/past/again"));
            assert_eq!(warnings::take(), [""; 0], "{named}: between two doublings");
            counted(&engine, 3);
            answers_on(&sim, &engine);
        }
    });
}

/// A query past those a session keeps unanswered is told as a warning that names its request and
/// the limit, the one it keeps told of nowhere, and the link reads on. Turned red by a query refused
/// with no word (`DirectSink::request_in`).
#[cfg(feature = "queryable")]
#[test]
fn a_query_past_those_kept_is_told_with_its_request_and_the_limit() {
    use super::queryable::declare;
    use std::sync::{Arc, Mutex};
    use wz_session_core::limit_binding::Quota;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_with(&sim, |config| {
            config.limits =
                super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(1)));
        });
        let kept = Arc::new(Mutex::new(None));
        let slot = kept.clone();
        declare(&engine, "demo/kept", move |engine, _query, row| {
            *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        settle(&sim, &router, &engine, Command::Query(1, "demo/kept"));
        assert!(kept.lock().unwrap().is_some(), "CONTROL: kept");
        assert_eq!(warnings::take(), [""; 0], "CONTROL: told of nowhere");
        counted(&engine, 0);
        settle(&sim, &router, &engine, Command::Query(2, "demo/kept"));
        told(false, "refused the query of request 2,");
        counted(&engine, 1);
        settle(&sim, &router, &engine, Command::Query(3, "demo/kept"));
        told(false, "(MAX_PENDING_FINALS)");
        counted(&engine, 2);
        let row = kept.lock().unwrap().take().expect("the kept query");
        engine.release_query(row);
        sim.rest(&engine);
        answers_on(&sim, &engine);
    });
}

/// A reply a session has no room to hold back for the latest of its key is handed on, told as a
/// warning that names the limit; the one it holds is told of nowhere. Turned red by a hold that
/// counts it with no word (`HeldView::refuse`).
#[test]
fn a_reply_past_those_held_is_told_with_the_limit() {
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::query_mode::ConsolidationMode;
    // A build whose domain is one value states no lower quota.
    if wz_session_core::limits::SessionLimits::defaults()
        .select_max_pending_replies(Quota::at_most(1))
        .is_err()
    {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_with(&sim, |config| {
            config.limits =
                super::entity_tables::lowered(|l| l.select_max_pending_replies(Quota::at_most(1)));
        });
        let keys = &["demo/many/a", "demo/many/b"];
        let answer = Command::AnswerOnKeys("demo/many/**", keys, b"r");
        settle(&sim, &router, &engine, answer);
        let opts = remote_get().with_consolidation(ConsolidationMode::Latest);
        let (issued, leg) = ask(&engine, "demo/many/**", &opts, None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "the get to end", || leg.lock().unwrap().ended);
        assert_eq!(leg.lock().unwrap().replies.len(), 2, "none is lost");
        let warned = warnings::take();
        assert!(
            warned.len() == 1 && warned[0].contains("(MAX_PENDING_REPLIES); 1 so far"),
            "{warned:?}"
        );
        counted(&engine, 0);
        answers_on(&sim, &engine);
    });
}

/// A key declared by an id past the rows of the pool the session's peers share is told as a warning
/// that names the limits, and those the pool holds are told of nowhere: the peer is refused no
/// sooner than past the rows kept for it. A repeat is told at each doubling, and the link reads on.
/// Turned red by a refusal of the aliases counted and handed on to nobody
/// (`SlotObserverOf::dispatch_declare_record`), or by one told of a key that was kept.
#[cfg(feature = "push")]
#[test]
fn a_key_past_the_shared_rows_is_told_with_its_limits() {
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::row_pool::OWN_ROWS;
    const KEYS: [&str; 4] = ["demo/id/a", "demo/id/b", "demo/id/c", "demo/id/d"];
    // Two rows past those kept for one peer.
    const MOST: usize = OWN_ROWS + 2;
    let state = |limits: &mut SessionLimits| {
        limits.select_session_max_peer_keyexpr_aliases(Quota::at_most(MOST))
    };
    if wz_session_core::caps::MAX_PEER_KEYEXPR_ALIASES <= MOST
        || state(&mut SessionLimits::defaults()).is_err()
    {
        // The peer's own bound refuses first, or a build whose domain is one value states no lower
        // quota.
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_with(&sim, |config| {
            state(&mut config.limits).expect("the quota the test began by asking for");
        });
        let declares = |id: usize| {
            let key = KEYS[id % KEYS.len()];
            let id = id.try_into().expect("an id of the wire");
            settle(&sim, &router, &engine, Command::DeclareKeyexpr(id, key));
            warnings::take()
        };
        let (past, warned) = (1..=MOST + 1)
            .map(|id| (id, declares(id)))
            .find(|(_, warned)| !warned.is_empty())
            .expect("a key past every row is told");
        assert!(past > OWN_ROWS, "key {past} is refused a row kept for it");
        counted(&engine, 1);
        assert_eq!(warned.len(), 1, "{warned:?}");
        for named in [
            "kept no row of a peer's key id (",
            " SESSION_MAX_PEER_KEYEXPR_ALIASES, ",
        ] {
            assert!(warned[0].contains(named), "{warned:?}");
        }
        let again = declares(past + 1);
        assert!(
            again.len() == 1 && again[0].ends_with("; 2 so far"),
            "{again:?}"
        );
        assert_eq!(declares(past + 2), [""; 0], "between two doublings");
        counted(&engine, 3);
        assert_eq!(warnings::take_errors(), [""; 0]);
        answers_on(&sim, &engine);
    });
}

/// A key of `len` bytes under `demo/long/`, and what follows it in the whole key where a message
/// names the first by an id and carries the rest.
#[cfg(feature = "push")]
fn long_key(len: usize) -> (&'static str, &'static str) {
    const UNDER: &str = "demo/long/";
    let whole = format!("{UNDER}{}/x", "k".repeat(len - UNDER.len() - "/x".len()));
    let whole: &'static str = Box::leak(whole.into_boxed_str());
    whole.split_at(len - "/x".len())
}

/// The lengths of a peer's key about each bound a session reads one by, or none in a build whose two
/// bounds are one: those a session with one row for them reads, then those past it, then the first
/// it reads none of.
#[cfg(feature = "push")]
fn long_lengths() -> Vec<usize> {
    use wz_session_core::caps::{MAX_KEYEXPR_BYTES, PEER_KEYEXPR_BYTES};
    if PEER_KEYEXPR_BYTES == MAX_KEYEXPR_BYTES {
        return Vec::new();
    }
    vec![
        MAX_KEYEXPR_BYTES,
        MAX_KEYEXPR_BYTES + 1,
        PEER_KEYEXPR_BYTES - 1,
        PEER_KEYEXPR_BYTES,
        PEER_KEYEXPR_BYTES + 1,
    ]
}

/// What the log says of a message on a key past the longest a session composes.
#[cfg(feature = "push")]
const PAST_THE_KEY: &str = "dropped a put or a query on a key of ";

/// A put a peer names by the id of a key it declared, alone or with the rest of the key after it, is
/// heard under its whole key up to the longest a session reads of a peer; one byte past that it is
/// told as a warning, in a build that composes the key in a row, and is heard in one that projects
/// it. The peer's key itself past that bound is told as a key kept no row of. Turned red by a push's
/// hand that drops a key past its first row (`Session::hand_long_push_held`), by an alias kept to
/// that row's length (`alias_text`), or by a put dropped with no word.
#[cfg(feature = "push")]
#[test]
fn a_put_on_a_long_key_named_by_an_id_is_heard_or_told() {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{SubscriberSink, WireKey};
    use wz_session_core::caps::PEER_KEYEXPR_BYTES;
    use wz_session_core::driver_loop::OwedToProjection;
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;
    each_seed(|seed| {
        for len in long_lengths() {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            let heard: Arc<Mutex<Vec<String>>> = Arc::default();
            let into = heard.clone();
            engine
                .declare_entity_on_wire(
                    "demo/long/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push(sample.keyexpr.to_owned());
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            sim.rest(&engine);
            let (base, rest) = long_key(len);
            settle(&sim, &router, &engine, Command::DeclareKeyexpr(7, base));
            assert_eq!(warnings::take(), [""; 0], "{len}: the key declared is kept");
            let mut dropped = 0;
            let push = Command::PushById(7, Some(rest), b"v");
            settle(&sim, &router, &engine, push);
            let whole = format!("{base}{rest}");
            if len <= PEER_KEYEXPR_BYTES || OwedToProjection::BUILT {
                assert_eq!(*heard.lock().unwrap(), [whole.as_str()], "{len}");
                assert_eq!(warnings::take(), [""; 0], "{len}: told of nowhere");
            } else {
                assert_eq!(*heard.lock().unwrap(), [""; 0], "{len}");
                told(false, &format!("{PAST_THE_KEY}{len} bytes"));
                dropped += 1;
            }
            counted(&engine, dropped);

            heard.lock().unwrap().clear();
            let whole: &'static str = Box::leak(whole.into_boxed_str());
            settle(&sim, &router, &engine, Command::DeclareKeyexpr(8, whole));
            if len > PEER_KEYEXPR_BYTES {
                told(false, "kept no row of a peer's key id");
                // The declaration, and the put that names what it said.
                dropped += 2;
            }
            settle(&sim, &router, &engine, Command::PushById(8, None, b"v"));
            counted(&engine, dropped);
            let expected = if len <= PEER_KEYEXPR_BYTES {
                vec![whole]
            } else {
                vec![]
            };
            assert_eq!(*heard.lock().unwrap(), expected, "{len}: by its id alone");
            answers_on(&sim, &engine);
        }
    });
}

/// A query a peer names by the id of a key it declared, alone or with the rest of the key after it,
/// is asked of the queryable under its whole key up to the longest a session reads of a peer; one byte
/// past that it is told as a warning and answered an Err that says why before its Final, in a build
/// that composes the key in a row, and is asked in one that projects it. Turned red by a query ended
/// by its Final alone (`DirectSink::request_long`), which reads as an answer of nothing, or by one
/// whose key is composed in the first row alone.
#[cfg(all(feature = "push", feature = "queryable"))]
#[test]
fn a_query_on_a_long_key_named_by_an_id_is_asked_or_refused_with_an_err() {
    use super::queryable::declare;
    use std::sync::{Arc, Mutex};
    use wz_session_core::caps::PEER_KEYEXPR_BYTES;
    use wz_session_core::driver_loop::OwedToProjection;
    use wz_session_core::wireexpr_resolve::KEYEXPR_BUF_IS_FIXED;
    each_seed(|seed| {
        for len in long_lengths() {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            let asked: Arc<Mutex<Vec<String>>> = Arc::default();
            let into = asked.clone();
            declare(&engine, "demo/long/**", move |_engine, query, _row| {
                into.lock().unwrap().push(query.keyexpr.to_owned());
            });
            sim.rest(&engine);
            let (base, rest) = long_key(len);
            settle(&sim, &router, &engine, Command::DeclareKeyexpr(7, base));
            assert_eq!(warnings::take(), [""; 0], "{len}: the key declared is kept");
            let query = Command::QueryById(1, 7, Some(rest));
            settle(&sim, &router, &engine, query);
            let whole = format!("{base}{rest}");
            let answers = router.seen(|s| s.answers.clone());
            let past = len > PEER_KEYEXPR_BYTES;
            if past && KEYEXPR_BUF_IS_FIXED && !OwedToProjection::BUILT {
                assert_eq!(*asked.lock().unwrap(), [""; 0], "{len}");
                assert_eq!(answers, ["reply", "final"], "{len}");
                assert_eq!(
                    router.seen(|s| s.responses.clone()),
                    [Some(b"query past the limits".to_vec())],
                    "{len}: the Err says why"
                );
                told(false, &format!("{PAST_THE_KEY}{len} bytes"));
                counted(&engine, 1);
            } else {
                counted(&engine, 0);
                assert_eq!(*asked.lock().unwrap(), [whole.as_str()], "{len}");
                assert_eq!(answers, ["final"], "{len}");
                assert_eq!(warnings::take(), [""; 0], "{len}: told of nowhere");
            }

            if !past {
                asked.lock().unwrap().clear();
                let whole: &'static str = Box::leak(whole.into_boxed_str());
                settle(&sim, &router, &engine, Command::DeclareKeyexpr(8, whole));
                settle(&sim, &router, &engine, Command::QueryById(2, 8, None));
                assert_eq!(*asked.lock().unwrap(), [whole], "{len}: by its id alone");
                assert_eq!(
                    router.seen(|s| s.answers.clone()),
                    ["final"; 2],
                    "{len}: by its id alone"
                );
            }
            answers_on(&sim, &engine);
        }
    });
}

/// A peer that repeats one is told of at the first and at each doubling of their count. Turned red
/// by a count read anew for each message (`DroppedLog::count`, the face's row).
#[test]
fn a_repeated_drop_is_told_at_each_doubling() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        for _ in 0..7 {
            settle(&sim, &router, &engine, Command::EndReplies(UNASKED));
        }
        let warned = warnings::take();
        assert_eq!(warned.len(), 3, "{warned:?}");
        for (line, so_far) in warned.iter().zip([1, 2, 4]) {
            assert!(line.ends_with(&format!("; {so_far} so far")), "{warned:?}");
        }
        answers_on(&sim, &engine);
    });
}

/// A message whose key the session knows and whose body it does not read is counted once and told as a
/// warning, and the link reads on: a put and a reply whose values lie in shared memory the build does
/// not map, and a query whose parameters are past the session's bound, each of them counted beside one
/// the session reads, the CONTROL. The get the reply answers is told that one was lost. Turned red by a
/// message let go of with no word (`Session::hand_long_push_held`, `Session::hand_reply`,
/// `DirectSink::request_in`).
#[cfg(all(
    wz_owes_answers,
    not(wz_one_lock),
    feature = "shared-key-ids",
    feature = "push",
    feature = "listen",
    feature = "declare",
    feature = "query",
    feature = "queryable",
    feature = "liveliness-get"
))]
#[test]
fn a_message_the_build_does_not_read_is_told_and_counted_once() {
    use super::queryable::declare;
    use std::sync::{Arc, Mutex};
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::reply_sink::ReplyKind;
    use wz_session_core::wire::parts::ReplyOwnedVariant;
    use wz_session_core::wire::{ResponseOwnedVariant, WireStorage};
    use wz_session_core::wire_key::WireKey;
    const UNREAD: &str = "dropped a put, a query or a reply it cannot read";
    const DESCRIPTOR: [u8; 6] = [0x35, 0xCA, 0xC3, 0x01, 0x00, 0x00];
    // A build that projects a message the lent form does not represent hands it, or counts it where
    // it projects it.
    if wz_session_core::driver_loop::OwedToProjection::BUILT {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_with(&sim, |config| {
            config.limits = super::entity_tables::lowered(|l| {
                l.select_query_parameters_max_bytes(Quota::at_most(4))
            });
        });
        let heard = lengths_heard(&engine);
        let asked = Arc::new(Mutex::new(0));
        let into = asked.clone();
        declare(&engine, "demo/asked", move |_, _query, _row| {
            *into.lock().unwrap() += 1;
        });
        sim.rest(&engine);
        let sliced = || {
            wz_session_core::put_payload::shm::<WireStorage>(&DESCRIPTOR).expect("one slice fits")
        };

        settle(&sim, &router, &engine, Command::Push("demo/in", b"v"));
        assert_eq!(*heard.lock().unwrap(), [1], "CONTROL: read");
        let mut push = wz_session_core::push_build::build_push_literal("demo/in", b"")
            .expect("a put of a few bytes");
        push.body = wz_session_core::wire::PushOwnedVariant::CodecZenohMsgPut(sliced());
        let push = NetworkMessage::Push(Box::new(push));
        settle(&sim, &router, &engine, Command::Say(Box::new(push)));
        assert_eq!(*heard.lock().unwrap(), [1], "not read");
        told(false, UNREAD);
        counted(&engine, 1);

        settle(
            &sim,
            &router,
            &engine,
            Command::QueryLong(1, "demo/asked", 4),
        );
        assert_eq!(*asked.lock().unwrap(), 1, "CONTROL: at the bound");
        counted(&engine, 1);
        settle(
            &sim,
            &router,
            &engine,
            Command::QueryLong(2, "demo/asked", 5),
        );
        assert_eq!(*asked.lock().unwrap(), 1, "past the bound");
        told(false, "; 2 so far");
        counted(&engine, 2);

        settle(&sim, &router, &engine, Command::Silence);
        let (issued, leg) = ask(&engine, "demo/unread/**", &remote_get(), None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.rest(&engine);
        let rid = router
            .seen(|seen| seen.request_ids.last().copied())
            .expect("the peer was asked");
        settle(
            &sim,
            &router,
            &engine,
            Command::ReplyBatch(rid, "demo/unread/a", 1),
        );
        let key = WireKey::literal("demo/unread/b").expect("a literal key");
        let mut reply = wz_session_core::response_build::build_response_reply(rid, key, b"")
            .expect("a reply of a few bytes");
        let ResponseOwnedVariant::CodecZenohReply(said) = &mut reply.body else {
            panic!("a Reply");
        };
        said.body = ReplyOwnedVariant::CodecZenohMsgPut(sliced());
        let reply = NetworkMessage::Response(Box::new(reply));
        settle(&sim, &router, &engine, Command::Say(Box::new(reply)));
        assert_eq!(warnings::take(), [""; 0], "between two doublings");
        counted(&engine, 3);
        settle(&sim, &router, &engine, Command::EndReplies(rid));
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "the end came");
        assert_eq!(
            leg.replies,
            [
                (ReplyKind::Put, "demo/unread/a".to_owned(), b"v".to_vec()),
                (ReplyKind::Err, String::new(), b"Reply lost".to_vec())
            ]
        );
        counted(&engine, 3);
    });
}

/// The longest message the sessions below rejoin: past a stand-in's batch, so each message of the
/// tests crosses in fragments, and within the build's own bound.
const LONGEST: usize = 3_000;

/// A payload whose message, its key and headers with it, is within [`LONGEST`].
static WITHIN: [u8; LONGEST - 100] = [0x11; LONGEST - 100];

/// A payload as long as [`LONGEST`], so its key and headers take its message past it.
static PAST: [u8; LONGEST] = [0x22; LONGEST];

/// Have the session rejoin no message past [`LONGEST`].
fn bounded(config: &mut Stated) {
    config.link_rx.max_message_size = LONGEST;
}

/// The line of a message past the bound names the limit that states it, and `dropped` messages
/// received were dropped in all.
fn told_overlong(engine: &EngineHold<SimEngine>, dropped: u64) {
    told(false, "(PICO_FRAG_MAX_BYTES, ");
    counted(engine, dropped);
}

/// The session counts `dropped` messages received and let go of, in a build that counts them.
fn counted(engine: &EngineHold<SimEngine>, dropped: u64) {
    if let Some(so_far) = received_dropped(&**engine) {
        assert_eq!(so_far, dropped, "messages received and let go of");
    }
}

/// How many messages `engine` received and let go of, in a build that counts them, the same at each
/// place that is asked.
fn received_dropped(engine: &SimEngine) -> Option<u64> {
    #[cfg(feature = "transport-stats")]
    let reported = Some(engine.transport_stats().rx.n_dropped as u64);
    #[cfg(not(feature = "transport-stats"))]
    let reported = None;
    #[cfg(feature = "session-counts")]
    let reported = {
        let counts = engine.session_counts().expect("the session is open");
        assert_eq!(reported.unwrap_or(counts.rx_n_dropped), counts.rx_n_dropped);
        Some(counts.rx_n_dropped)
    };
    #[cfg(not(any(feature = "session-counts", feature = "transport-stats")))]
    let _ = engine;
    reported
}

/// What a subscriber of `engine` on `demo/in` hears: the length of each payload.
#[cfg(feature = "push")]
fn lengths_heard(engine: &EngineHold<SimEngine>) -> std::sync::Arc<std::sync::Mutex<Vec<usize>>> {
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            "demo/in",
            wz_capi_port::WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                wz_session_core::locality::Locality::Any,
                wz_capi_port::SubscriberSink::shared(
                    move |sample: &wz_session_core::sink::SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload.len());
                    },
                ),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// A put whose message is longer than the longest the session rejoins is dropped with a warning that
/// names the limit, at the first and at each doubling, and counted each time; one just within it is
/// heard, told of nowhere and not counted, before and after. Turned red by a drop said nowhere
/// (`DirectSink::event` asking for the chains refused a buffer alone), not counted
/// (`dropped::tell`), or by a bound that counts the payload alone.
#[cfg(feature = "push")]
#[test]
fn a_put_past_the_longest_rejoined_is_told_and_counted_and_one_within_is_heard() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_with(&sim, bounded);
        let heard = lengths_heard(&engine);
        sim.rest(&engine);
        settle(&sim, &router, &engine, Command::Push("demo/in", &WITHIN));
        assert_eq!(*heard.lock().unwrap(), [WITHIN.len()], "CONTROL: rejoined");
        assert_eq!(warnings::take(), [""; 0], "CONTROL: told of nowhere");
        counted(&engine, 0);
        settle(&sim, &router, &engine, Command::Push("demo/in", &PAST));
        told_overlong(&engine, 1);
        settle(&sim, &router, &engine, Command::Push("demo/in", &PAST));
        told(false, "; 2 so far");
        settle(&sim, &router, &engine, Command::Push("demo/in", &PAST));
        assert_eq!(warnings::take(), [""; 0], "between two doublings");
        counted(&engine, 3);
        settle(&sim, &router, &engine, Command::Push("demo/in", &WITHIN));
        assert_eq!(*heard.lock().unwrap(), [WITHIN.len(); 2]);
        answers_on(&sim, &engine);
    });
}

/// What the get of a session `opened` is told of a reply just within [`LONGEST`] and of one past it,
/// which `said` checks was said and counted: the first alone answers its get, and the get of the
/// second is told that a reply is missing, once, before its end.
fn told_of_a_long_reply(
    opened: impl Fn(&Sim) -> (StandIn, EngineHold<SimEngine>),
    said: impl Fn(&EngineHold<SimEngine>),
) {
    use wz_session_core::reply_sink::ReplyKind;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        for (key, value) in [("demo/within", &WITHIN[..]), ("demo/past", &PAST[..])] {
            settle(&sim, &router, &engine, Command::Answer(key, value));
        }
        let answers = |key| {
            let (issued, leg) = ask(&engine, key, &remote_get(), None);
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
            sim.reads_until(&engine, "the get to end", || leg.lock().unwrap().ended);
            let replies = core::mem::take(&mut leg.lock().unwrap().replies);
            replies
        };
        let whole = answers("demo/within");
        assert!(
            matches!(&whole[..], [(ReplyKind::Put, _, value)] if value[..] == WITHIN),
            "CONTROL: rejoined"
        );
        assert_eq!(warnings::take(), [""; 0], "CONTROL: told of nowhere");
        counted(&engine, 0);
        assert_eq!(
            answers("demo/past"),
            [(ReplyKind::Err, String::new(), b"Reply lost".to_vec())]
        );
        said(&engine);
        answers_on(&sim, &engine);
    });
}

/// A reply on a key named by an id the session holds no key of is told to its get as a reply lost,
/// before its end and after the reply beside it, which is handed, and the log says the number. Turned red by a reply let go of as
/// it is read with its get told nothing (`Session::hand_reply`), which takes what is left for the
/// whole answer.
#[test]
fn a_reply_on_a_key_the_session_cannot_read_is_told_to_its_get() {
    use wz_session_core::reply_sink::ReplyKind;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        let keys = &["demo/unheld/a", "demo/unheld/b"];
        let answer = Command::AnswerOnKeys("demo/unheld/**", keys, b"r");
        settle(&sim, &router, &engine, answer);
        let answers = || {
            let (issued, leg) = ask(&engine, "demo/unheld/**", &remote_get(), None);
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
            sim.reads_until(&engine, "the get to end", || leg.lock().unwrap().ended);
            let replies = core::mem::take(&mut leg.lock().unwrap().replies);
            replies
        };
        let put = |key: &str| (ReplyKind::Put, key.to_owned(), b"r".to_vec());
        assert_eq!(answers(), keys.map(put), "CONTROL: both are read");
        sim.unname_next(keys[0]);
        let lost = (ReplyKind::Err, String::new(), b"Reply lost".to_vec());
        assert_eq!(answers(), [put(keys[1]), lost]);
        let told = warnings::take();
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("whose key it does not know"), "{told:?}");
        counted(&engine, 1);
        answers_on(&sim, &engine);
    });
}

/// A get a reply of which a datagram link lost is told that its answer was cut short, before its end
/// and after the replies that came, whether it was the first or the last of them: the frame behind it
/// shows the loss. A get asked once the loss was seen, all of whose answer came, is told nothing, and so is one
/// over a stream, which loses none. Turned red by a jump of the peer's numbers told in the log alone
/// (`drive::refuse_frame`), which leaves the get to take what came for the whole answer.
#[cfg(feature = "push")]
#[test]
fn a_reply_a_datagram_link_lost_is_told_to_its_get() {
    use wz_session_core::reply_sink::ReplyKind;
    each_seed(|seed| {
        for (stream, lost) in [(false, 0), (false, 1), (true, 0)] {
            let sim = Sim::new(seed);
            warnings::keep();
            let router = if stream {
                sim.stream_stand_in()
            } else {
                sim.stand_in(CatchAll::None)
            };
            let engine = sim.open_ip(if stream {
                sim.stream_config()
            } else {
                sim.config()
            });
            settle(&sim, &router, &engine, Command::Silence);
            // What a get of two replies hears, a frame of the peer's skipped in the place of the reply
            // `skips`.
            let answers = |skips: Option<usize>| {
                let (issued, leg) = ask(&engine, "demo/lossy/**", &remote_get(), None);
                assert_eq!(issued, Ok(1), "one leg: the link's peer");
                sim.rest(&engine);
                let rid = router
                    .seen(|seen| seen.request_ids.last().copied())
                    .expect("the peer was asked");
                for (at, key) in ["demo/lossy/a", "demo/lossy/b"].into_iter().enumerate() {
                    let says = if skips == Some(at) {
                        Command::SkipReliable
                    } else {
                        Command::ReplyBatch(rid, key, 1)
                    };
                    settle(&sim, &router, &engine, says);
                }
                assert!(!leg.lock().unwrap().ended, "CONTROL: its end is to come");
                settle(&sim, &router, &engine, Command::EndReplies(rid));
                let mut heard = leg.lock().unwrap();
                assert!(heard.ended, "the end came");
                core::mem::take(&mut heard.replies)
            };
            let put = |key: &str| (ReplyKind::Put, key.to_owned(), b"v".to_vec());
            let both = [put("demo/lossy/a"), put("demo/lossy/b")];
            assert_eq!(answers(None), both, "CONTROL: both came");
            let mut told = vec![both[1 - lost].clone()];
            if !stream {
                let cut = b"the answer was cut short".to_vec();
                told.push((ReplyKind::Err, String::new(), cut));
            }
            assert_eq!(answers(Some(lost)), told, "stream {stream}, {lost} lost");
            assert_eq!(answers(None), both, "stream {stream}: asked after the loss");
            #[cfg(feature = "session-counts")]
            assert_eq!(
                engine.session_counts().map(|counts| counts.rx_n_dropped),
                Some(0),
                "what the network lost was not received"
            );
            warnings::take();
        }
    });
}

/// A get all of whose answer came over a datagram link is told nothing, whatever else the link did:
/// the first get after the open and the first after the peer came back, whose numbers begin where its
/// Open says, one asked past a reliable message that was lost and shown before it, and one with a
/// message of the best-effort channel lost between its replies. Turned red by a loss of either
/// channel told (`drive::refuse_frame`), by a peer's first number read against the one before it, or
/// by a loss kept for the gets asked after it.
#[cfg(all(feature = "push", feature = "listen"))]
#[test]
fn a_get_whose_whole_answer_came_over_datagrams_is_told_nothing() {
    use wz_session_core::reply_sink::ReplyKind;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        warnings::keep();
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().with(|config| crate::CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        settle(&sim, &router, &engine, Command::Silence);
        let answers = |router: &StandIn, amid: Vec<Command>, what: &str| {
            let (issued, leg) = ask(&engine, "demo/whole/**", &remote_get(), None);
            assert_eq!(issued, Ok(1), "{what}: one leg");
            sim.rest(&engine);
            let rid = router
                .seen(|seen| seen.request_ids.last().copied())
                .expect("the peer was asked");
            settle(
                &sim,
                router,
                &engine,
                Command::ReplyBatch(rid, "demo/whole/a", 1),
            );
            for command in amid {
                settle(&sim, router, &engine, command);
            }
            settle(
                &sim,
                router,
                &engine,
                Command::ReplyBatch(rid, "demo/whole/b", 1),
            );
            settle(&sim, router, &engine, Command::EndReplies(rid));
            let heard = leg.lock().unwrap();
            assert!(heard.ended, "{what}: the end came");
            let put = |key: &str| (ReplyKind::Put, key.to_owned(), b"v".to_vec());
            let whole = ["demo/whole/a", "demo/whole/b"].map(put);
            assert_eq!(heard.replies, whole, "{what}");
        };
        let beside = || Command::PushBestEffort("demo/beside", b"v");
        answers(&router, Vec::new(), "the first get of the link");
        let lost = vec![beside(), Command::SkipBestEffort, beside()];
        answers(&router, lost, "a best-effort message lost");
        settle(&sim, &router, &engine, Command::SkipReliable);
        let shows = Command::Push("demo/beside", b"v");
        settle(&sim, &router, &engine, shows);
        answers(&router, Vec::new(), "asked past the loss");
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
        let router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 10, "the link to be dialled again", || {
            engine.faces_up() == 1
        });
        settle(&sim, &router, &engine, Command::Silence);
        answers(&router, Vec::new(), "the first get of the peer come back");
        warnings::take();
    });
}

/// A reply longer than the longest the session rejoins is told in the log and counted as a put is,
/// and its get is told that a reply was lost before it ends; one just within it answers its get.
/// Turned red by a reply dropped in silence (`PeerRejoin::fragment` reading nothing of what it
/// drops), or a get told of nothing (`DirectSink::answer_lost`).
#[test]
fn a_reply_past_the_longest_rejoined_is_told_to_its_get_and_in_the_log() {
    told_of_a_long_reply(
        |sim| opened_with(sim, bounded),
        |engine| told_overlong(engine, 1),
    );
}

/// [`told_of_a_long_reply`] where the session's faces rejoin in Routers, which end the message at the
/// fragment that takes it past the bound. Turned red by a Router that hands nothing of what it ends
/// (`ReassemblyDispatcher::overrun`).
#[cfg(feature = "reassembly-router")]
#[test]
fn a_reply_past_the_longest_a_router_rejoins_is_told_to_its_get() {
    told_of_a_long_reply(
        |sim| {
            let mut config = sim.config();
            bounded(&mut config);
            let policy = super::in_routers(crate::engine::resolve_policy(&config));
            opened_under(sim, config, policy)
        },
        |engine| {
            assert_eq!(warnings::take().len(), 1, "the Router's own line");
            counted(engine, 1);
        },
    );
}

/// A get of a peer whose request is longer than the longest the session rejoins asks no queryable and
/// is told and counted as a put is; one just within it is asked. Turned red by a query dropped in
/// silence.
#[cfg(all(wz_owes_answers, not(wz_one_lock)))]
#[test]
fn a_query_past_the_longest_rejoined_is_told_and_asks_no_queryable() {
    use super::queryable::declare;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_with(&sim, bounded);
        let asked = Arc::new(AtomicUsize::new(0));
        let seen = asked.clone();
        declare(&engine, "demo/asked", move |_, _query, _row| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        let query = |rid, bytes| {
            settle(
                &sim,
                &router,
                &engine,
                Command::QueryLong(rid, "demo/asked", bytes),
            );
        };
        query(1, WITHIN.len());
        assert_eq!(asked.load(Ordering::SeqCst), 1, "CONTROL: rejoined");
        assert_eq!(warnings::take(), [""; 0], "CONTROL: told of nowhere");
        counted(&engine, 0);
        query(2, PAST.len());
        assert_eq!(asked.load(Ordering::SeqCst), 1, "the query dropped");
        told_overlong(&engine, 1);
        answers_on(&sim, &engine);
    });
}

/// Where the session's faces rejoin in Routers (`reassembly-router` on), the Router says the first
/// message past the bound in the one line there is of it, the session adding none, and each is
/// counted. Turned red by a session that says it beside the Router (`dropped::tell` without its look at
/// the policy), or that counts what its links' own buffers dropped alone.
#[cfg(all(feature = "push", feature = "reassembly-router"))]
#[test]
fn a_put_past_the_longest_a_router_rejoins_is_told_in_one_line_and_counted() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut config = sim.config();
        bounded(&mut config);
        let policy = super::in_routers(crate::engine::resolve_policy(&config));
        let (router, engine) = opened_under(&sim, config, policy);
        settle(&sim, &router, &engine, Command::Push("demo/in", &WITHIN));
        assert_eq!(warnings::take(), [""; 0], "CONTROL: rejoined");
        counted(&engine, 0);
        settle(&sim, &router, &engine, Command::Push("demo/in", &PAST));
        let said = warnings::take();
        assert_eq!(said.len(), 1, "one line: {said:?}");
        assert!(
            said[0].starts_with("reassembly: ") && said[0].contains("(PICO_FRAG_MAX_BYTES "),
            "{said:?}"
        );
        counted(&engine, 1);
        settle(&sim, &router, &engine, Command::Push("demo/in", &PAST));
        assert_eq!(warnings::take(), [""; 0], "said once");
        counted(&engine, 2);
        answers_on(&sim, &engine);
    });
}
