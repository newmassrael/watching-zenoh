// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the log says of a message of the link's peer the session drops with the link kept: a reply or
//! the end of the replies to a request no get waits for, as a warning; and a declaration its face's rows have no place for, or a
//! query past those the session keeps, as a warning too, and so is a message in fragments longer than
//! the longest the session rejoins. Each is told once with the link it came by, a repeat at each doubling, and the link goes on: the CONTROL of each test is a get the peer answers after it, whose own
//! reply and Final are told of nowhere.
//!
//! A network message whose id names no kind ends the link instead. No build sends one, so the world
//! rewrites the peer's ResponseFinal on its way (`Sim::rewrite_next`) as one of the same length.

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
    let before = received_dropped(engine);
    let (issued, leg) = ask(engine, "demo/dropped/a", &remote_get(), None);
    assert_eq!(issued, Ok(1), "one leg: the link's peer");
    sim.reads_until(engine, "CONTROL: the get to end", || {
        leg.lock().unwrap().ended
    });
    assert_eq!(leg.lock().unwrap().replies.len(), 1, "CONTROL: its reply");
    assert_eq!(
        received_dropped(engine),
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

/// The one line written since the last look, a warning, and no error: it names a link, and `what` it
/// dropped.
fn told(what: &str) {
    let warned = warnings::take();
    assert_eq!(warnings::take_errors(), [""; 0], "{what}: not an error");
    assert_eq!(warned.len(), 1, "{what}: {warned:?}");
    assert!(
        warned[0].starts_with("link to ") && warned[0].contains(what),
        "{what}: {warned:?}"
    );
}

/// A message of an id that names no kind ends the datagram link it came by, as it does in both
/// originals (`tests::link_faults` cites them), and is told as an error that names the id and the link,
/// once, as no peer that keeps the protocol sends one: not as a message dropped from a link that was kept,
/// nor by the warning of the link's end alone. CONTROL: the same message under its own id keeps the link,
/// with no error. Turned red by a walk that passes over the message (`network_message::pull::lend_next`),
/// or by one that says nothing of it as its link ends (`LentRecords::leave_undecoded`).
#[test]
fn an_id_that_names_no_kind_ends_the_link_it_came_by() {
    each_seed(|seed| {
        for kind in [0x08, 0x17, 0x18] {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            settle(&sim, &router, &engine, Command::EndReplies(UNASKED));
            assert_eq!(engine.faces_up(), 1, "CONTROL: the link reads on");
            warnings::take();
            warnings::take_of_links();
            assert_eq!(warnings::take_errors(), [""; 0], "CONTROL: an id it knows");
            sim.rewrite_next(&FINAL, &[kind, FINAL[1], FINAL[2]]);
            router.send(Command::EndReplies(UNASKED));
            sim.reads_until(&engine, "the link to end", || engine.faces_up() == 0);
            let (warned, errors) = (warnings::take(), warnings::take_errors());
            assert!(
                !warned
                    .iter()
                    .chain(&errors)
                    .any(|line| line.contains("dropped")),
                "id {kind:#04x}: {warned:?}, {errors:?}"
            );
            let named = format!("id {kind:#04x}, which names no kind");
            assert!(
                errors.len() == 1
                    && errors[0].starts_with("link to ")
                    && errors[0].contains(&named),
                "id {kind:#04x}: errors {errors:?}, warnings {warned:?}"
            );
            let ends = warnings::take_of_links();
            assert!(
                ends.len() == 1 && ends[0].contains("ended: "),
                "id {kind:#04x}: the link's end is told as any other, {ends:?}"
            );
        }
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
        told("a reply to request 999,");
        counted(&engine, 1);
        settle(&sim, &router, &engine, Command::EndReplies(UNASKED));
        told("the end of the replies to request 999,");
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
            told(&format!("kept no row of a peer's {named} ("));
            counted(&engine, 1);
            settle(&sim, &router, &engine, declares(3, "demo/past/more"));
            told("; 2 so far");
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
        told("refused the query of request 2,");
        counted(&engine, 1);
        settle(&sim, &router, &engine, Command::Query(3, "demo/kept"));
        told("(MAX_PENDING_FINALS)");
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

/// A peer names three hundred keys by ids of its own to a session whose block is the host's pages,
/// one of the dial role's face alone too, and each is kept: the log is told of none. Turned red by
/// tables that hold a peer's rows in themselves, whose rows are fewer than the bound of a peer
/// (`INLINE_KEY_ALIASES`), so what the peer then sends by the ids past them reaches nobody.
#[cfg(all(feature = "host-pages", feature = "push"))]
#[test]
fn a_peer_names_as_many_keys_as_its_session_was_opened_for() {
    const KEYS: [&str; 4] = ["demo/id/a", "demo/id/b", "demo/id/c", "demo/id/d"];
    const IDS: usize = 300;
    if wz_session_core::caps::MAX_PEER_KEYEXPR_ALIASES < IDS
        || wz_session_core::caps::SESSION_MAX_PEER_KEYEXPR_ALIASES < IDS
    {
        // A build whose bound is fewer.
        return;
    }
    let sim = Sim::new(0x5eed_a11a);
    let (router, engine) = opened(&sim);
    for id in 1..=IDS {
        let key = KEYS[id % KEYS.len()];
        let id = id.try_into().expect("an id of the wire");
        settle(&sim, &router, &engine, Command::DeclareKeyexpr(id, key));
    }
    assert_eq!(warnings::take(), [""; 0], "each id is kept");
    counted(&engine, 0);
    answers_on(&sim, &engine);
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

/// A message the session cannot read, though it knows its key, is counted once and told as a warning,
/// and the link reads on: a query whose parameters are past the session's bound, and a reply whose key
/// the session's key arena has no room for, each beside one the session reads, the CONTROL. The get
/// the reply answers is told that one was lost. Turned red by a message let go of with no word
/// (`Session::hand_reply`, `DirectSink::request_in`).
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
fn a_message_the_session_cannot_read_is_told_and_counted_once() {
    use super::queryable::declare;
    use std::sync::{Arc, Mutex};
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core::reply_sink::ReplyKind;
    use wz_session_core::wire_key::WireKey;
    const UNREAD: &str = "dropped a put, a query or a reply it cannot read";
    const BASE: &str = "demo/unread";
    // A build that projects a message the lent form does not represent hands it.
    if wz_session_core::driver_loop::OwedToProjection::BUILT {
        return;
    }
    /// The session's key arena, which the reply's key is longer than.
    const ARENA: usize = 1_024;
    let long: &'static str = Box::leak(format!("/{}", "k".repeat(ARENA)).into_boxed_str());
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened_with(&sim, |config| {
            config.limits = super::entity_tables::lowered(|l| {
                l.select_query_parameters_max_bytes(Quota::at_most(4))?;
                l.select_key_arena_bytes(ARENA)
            });
        });
        let asked = Arc::new(Mutex::new(0));
        let into = asked.clone();
        declare(&engine, "demo/asked", move |_, _query, _row| {
            *into.lock().unwrap() += 1;
        });
        sim.rest(&engine);
        let query = |rid, bytes| {
            let query = Command::QueryLong(rid, "demo/asked", bytes);
            settle(&sim, &router, &engine, query);
        };
        query(1, 4);
        assert_eq!(*asked.lock().unwrap(), 1, "CONTROL: at the bound");
        counted(&engine, 0);
        query(2, 5);
        assert_eq!(*asked.lock().unwrap(), 1, "past the bound");
        told(UNREAD);
        counted(&engine, 1);

        settle(&sim, &router, &engine, Command::Silence);
        settle(&sim, &router, &engine, Command::DeclareKeyexpr(7, BASE));
        let (issued, leg) = ask(&engine, "demo/**", &remote_get(), None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.rest(&engine);
        let rid = router
            .seen(|seen| seen.request_ids.last().copied())
            .expect("the peer was asked");
        let replies = |rest: &str| {
            let key = WireKey::from_parts(7, Some(rest)).expect("a key by its id");
            let reply = wz_session_core::response_build::build_response_reply(rid, key, b"v")
                .expect("a reply of a few bytes");
            let reply = NetworkMessage::Response(Box::new(reply));
            settle(&sim, &router, &engine, Command::Say(Box::new(reply)));
        };
        replies("/a");
        assert_eq!(warnings::take(), [""; 0], "CONTROL: read");
        counted(&engine, 1);
        replies(long);
        told("for which the session's keys have no room left");
        counted(&engine, 2);
        settle(&sim, &router, &engine, Command::EndReplies(rid));
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "the end came");
        assert_eq!(
            leg.replies,
            [
                (ReplyKind::Put, format!("{BASE}/a"), b"v".to_vec()),
                (ReplyKind::Err, String::new(), b"Reply lost".to_vec())
            ]
        );
        counted(&engine, 2);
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
    told("(PICO_FRAG_MAX_BYTES, ");
    counted(engine, dropped);
}

/// The session counts `dropped` messages received and let go of, in a build that counts them.
fn counted(engine: &EngineHold<SimEngine>, dropped: u64) {
    if let Some(so_far) = received_dropped(engine) {
        assert_eq!(so_far, dropped, "messages received and let go of");
    }
}

/// How many messages `engine` received and let go of, in a build that counts them, the same at each
/// place that is asked: the counts that tell them apart, added up, as no message is in two.
fn received_dropped(engine: &SimEngine) -> Option<u64> {
    #[cfg(feature = "transport-stats")]
    let reported = Some(engine.transport_stats().rx.n_dropped as u64);
    #[cfg(not(any(feature = "session-counts", feature = "transport-stats")))]
    let reported = None;
    #[cfg(feature = "session-counts")]
    let reported = {
        let counts = engine.session_counts().expect("the session is open");
        let dropped = counts.messages_dropped + counts.dispatch_dropped + counts.unread_key_dropped;
        #[cfg(feature = "transport-stats")]
        assert_eq!(reported, Some(dropped));
        Some(dropped)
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
        told("; 2 so far");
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

/// A reply on a key its get does not ask, or on a text that is no key expression, is handed to no
/// callback: it is told once with its request, as a warning, and counted once, and the get is handed
/// its other reply and ends as it would. The CONTROL is the same answer with both replies on keys it
/// asks. Turned red by a reply let go of with no word (`Session::hand_reply`).
#[test]
fn a_reply_on_a_key_its_get_does_not_ask_is_told_and_counted_once() {
    use wz_session_core::reply_sink::ReplyKind;
    each_seed(|seed| {
        for refused in [None, Some("demo/refused/b"), Some("demo/unasked//")] {
            let case = format!("{refused:?} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            let keys = &["demo/unasked/a", "demo/unasked/b"];
            let answer = Command::AnswerOnKeys("demo/unasked/**", keys, b"r");
            settle(&sim, &router, &engine, answer);
            if let Some(refused) = refused {
                sim.rewrite_next(keys[1].as_bytes(), refused.as_bytes());
            }
            let (issued, leg) = ask(&engine, "demo/unasked/**", &remote_get(), None);
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
            sim.reads_until(&engine, "the get to end", || leg.lock().unwrap().ended);
            let replies = core::mem::take(&mut leg.lock().unwrap().replies);
            let put = |key: &&str| (ReplyKind::Put, (*key).to_owned(), b"r".to_vec());
            let handed: Vec<_> = keys[..2 - usize::from(refused.is_some())]
                .iter()
                .map(put)
                .collect();
            assert_eq!(replies, handed, "{case}");
            if refused.is_some() {
                told("on a key its query does not ask");
                counted(&engine, 1);
            }
            answers_on(&sim, &engine);
        }
    });
}

/// A put on a text that is no key expression, which no subscriber hears, the one of every key among
/// them, is counted once as one received and let go of, whether its key came whole or behind a number,
/// each time it comes. The CONTROLs are the put a subscriber hears and those on keys nobody asks for, one
/// not in canon form among them: each is nothing lost. Turned red by a put handed to nobody with no look
/// at its key (`Session::met_none`).
#[cfg(feature = "push")]
#[test]
fn a_put_on_a_text_that_is_no_key_is_counted_where_nobody_hears_it() {
    each_seed(|seed| {
        for pattern in ["**", "demo/heard/**"] {
            let case = format!("{pattern} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim);
            let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let into = heard.clone();
            engine
                .declare_entity_on_wire(
                    pattern,
                    wz_capi_port::WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        wz_session_core::locality::Locality::Any,
                        wz_capi_port::SubscriberSink::shared(
                            move |sample: &wz_session_core::sink::SampleRef<'_>| {
                                into.lock().unwrap().push(sample.keyexpr.to_owned());
                            },
                        ),
                    ),
                )
                .expect("the session declares the subscriber");
            sim.rest(&engine);
            let settle = |command| settle(&sim, &router, &engine, command);
            settle(Command::Push("demo/heard/a", b"v"));
            settle(Command::DeclareKeyexpr(8, "demo/heard"));
            settle(Command::PushById(8, Some("/by/id"), b"v"));
            let both = ["demo/heard/a", "demo/heard/by/id"];
            assert_eq!(*heard.lock().unwrap(), both, "CONTROL: {case}");
            counted(&engine, 0);

            for so_far in 1..=2 {
                sim.rewrite_next(b"demo/heard/a", b"demo//eard/a");
                settle(Command::Push("demo/heard/a", b"v"));
                counted(&engine, so_far);
            }
            sim.rewrite_next(b"/by/id", b"//y/id");
            settle(Command::PushById(8, Some("/by/id"), b"v"));
            counted(&engine, 3);
            assert_eq!(*heard.lock().unwrap(), both, "{case}: heard by nobody");

            sim.rewrite_next(b"demo/apart/aa/bb/c", b"demo/apart/**/**/c");
            for key in ["demo/apart/aa/bb/c", "demo/apart/d"] {
                settle(Command::Push(key, b"v"));
            }
            counted(&engine, 3);
            assert_eq!(
                heard.lock().unwrap().len(),
                2 + 2 * usize::from(pattern == "**"),
                "{case}"
            );
            answers_on(&sim, &engine);
        }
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
                engine
                    .session_counts()
                    .map(|counts| (counts.messages_dropped, counts.frames_missed)),
                Some((0, 1)),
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
        #[cfg(feature = "session-counts")]
        assert_eq!(
            engine.session_counts().map(|counts| counts.frames_missed),
            Some(2),
            "one of each channel, and none by where the peer's numbers begin"
        );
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
