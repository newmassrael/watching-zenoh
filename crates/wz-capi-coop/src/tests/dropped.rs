// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the log says of a message of the link's peer the session drops with the link kept: a
//! network message whose id names no kind, as an error, and a reply or the end of the replies to a
//! request no get waits for, as a warning; and a declaration its face's rows have no place for, or a
//! query past those the session keeps, as a warning too. Each is told once with the link it came by, a repeat at each doubling, and the link goes on: the CONTROL of each test is a get the peer answers after it, whose own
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
    warnings::keep();
    let router = sim.stand_in(CatchAll::None);
    let mut config = sim.config();
    states(&mut config);
    let engine = sim.open(config);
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
    (router, engine)
}

/// A get the peer answers is answered and ends, and the log is told nothing of it.
fn answers_on(sim: &Sim, engine: &EngineHold<SimEngine>) {
    let (issued, leg) = ask(engine, "demo/dropped/a", &remote_get(), None);
    assert_eq!(issued, Ok(1), "one leg: the link's peer");
    sim.reads_until(engine, "CONTROL: the get to end", || {
        leg.lock().unwrap().ended
    });
    assert_eq!(leg.lock().unwrap().replies.len(), 1, "CONTROL: its reply");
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
/// and the link reads on. Turned red by a walk that passes over the message and tells nothing
/// (`EachRecord::leave_undecoded`), by an engine that hands the event to its planes
/// (`DirectSink::event`), or by one that tells it as a warning (`dropped::tell`).
#[test]
fn an_id_that_names_no_kind_is_told_as_an_error_with_the_link_it_came_by() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        for kind in [0x17, 0x18] {
            sim.rewrite_next(&FINAL, &[kind, FINAL[1], FINAL[2]]);
            settle(&sim, &router, &engine, Command::EndReplies(UNASKED));
            told(
                true,
                &format!("a network message of id {kind:#04x}, which names no kind"),
            );
        }
        answers_on(&sim, &engine);
    });
}

/// A reply and the end of the replies to a request no get carries are each told with the request,
/// as a warning, and the link reads on. Turned red by a session that drops them with no word
/// (`dropped::tell_unasked`), or tells them as errors.
#[test]
fn an_answer_nobody_waits_for_is_told_with_its_request() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim);
        settle(&sim, &router, &engine, Command::TellTimeout(UNASKED));
        told(false, "a reply to request 999,");
        settle(&sim, &router, &engine, Command::EndReplies(UNASKED));
        told(false, "the end of the replies to request 999,");
        answers_on(&sim, &engine);
    });
}

/// A declaration past the rows of its kind is told as a warning that names the kind, and the one
/// they hold is told of nowhere; a peer that declares on is told of at each doubling, and the link
/// reads on. Turned red by an engine that hands on no refusal of the rows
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
            settle(&sim, &router, &engine, declares(2, "demo/past"));
            told(
                false,
                &format!("kept no row of a {named} the peer declared"),
            );
            settle(&sim, &router, &engine, declares(3, "demo/past/more"));
            told(false, "; 2 so far");
            settle(&sim, &router, &engine, declares(4, "demo/past/again"));
            assert_eq!(warnings::take(), [""; 0], "{named}: between two doublings");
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
        settle(&sim, &router, &engine, Command::Query(2, "demo/kept"));
        told(false, "refused the query of request 2,");
        settle(&sim, &router, &engine, Command::Query(3, "demo/kept"));
        told(false, "(MAX_PENDING_FINALS)");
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
        assert_eq!(warned.len(), 1, "{warned:?}");
        for named in [
            "kept no row of a key the peer declared by an id",
            "(SESSION_MAX_PEER_KEYEXPR_ALIASES)",
        ] {
            assert!(warned[0].contains(named), "{warned:?}");
        }
        let again = declares(past + 1);
        assert!(
            again.len() == 1 && again[0].ends_with("; 2 so far"),
            "{again:?}"
        );
        assert_eq!(declares(past + 2), [""; 0], "between two doublings");
        assert_eq!(warnings::take_errors(), [""; 0]);
        answers_on(&sim, &engine);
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
