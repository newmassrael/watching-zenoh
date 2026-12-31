// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Delivery of the session's own get to the session's own queryables, which a session's
//! `local-queryable` policy turns on: the get reaches them inside the call, after it has gone out
//! on the link, by the destination it is made with and the origin each queryable admits, and ends
//! once the link's peer and every queryable of the session have answered; and a querier's write
//! filter or matching listener that counts the session's own entities counts them. With the policy
//! off, as upstream's, the session asks none of them and counts none of them. The tests that listen
//! on a key are a build's with `key-matching-listener`: one without it refuses such a listener
//! (`tests::entity_tables::a_build_without_key_listeners_refuses_one_as_not_built`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use wz_session_core::query_sink::AnswerParts;

use wz_capi_port::cancellation::{CancellationToken, TokenRef};
use wz_capi_port::lodge::Strong;
use wz_capi_port::{EntityRow, QueryRow, QueryableSink, Refusal, ReplyCallback, WireKey};
#[cfg(feature = "key-matching-listener")]
use wz_capi_port::{FilterPlane, MatchingSink};
#[cfg(feature = "key-matching-listener")]
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::query_mode::ConsolidationMode;
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::{QueryRef, ReplyError};
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::sample::EncodingHint;

use super::get::{ask, ask_stepping, errors_after, settle, Leg};
use super::sim::{each_seed, IpEngine, Sim, SESSION_HOST};
use super::{CatchAll, Command};
use crate::{CoopConfig, EngineHold};

/// What the queryable of `a_get_made_inside_a_queryables_own_callback_reaches_it_there_at_once`
/// saw of the get it made from inside its callback: whether it was issued, whether the callback had
/// been called on the get's query by the time the get returned, and its leg.
type InnerGet = Arc<Mutex<Option<(Result<usize, Refusal>, bool, Arc<Mutex<Leg>>)>>>;

/// What a queryable was shown of each get: its parameters, payload and attachment, and whether it
/// had an encoding.
type Shown = Arc<Mutex<Vec<(Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>, bool)>>>;

/// Declare a queryable on `keyexpr` that admits `origin` and whose callback is `answer`, handed
/// the session, which the queryable reaches without holding it, the query and its row.
pub(super) fn declare(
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
            wz_capi_port::ListenerAsk::queryable(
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
    engine.reply_query(
        row,
        key,
        &(&AnswerParts::keyed(key, payload)).into(),
        wz_session_core::query_sink::ReplyFrom::default(),
    )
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

/// What the program runs after the answer to the session's own get runs inside that get, once the
/// Final ended it and not while its queryable's callback runs. The CONTROL is the get, which ended
/// with the callback's reply. Turned red by an answer to the session's own get that runs nothing
/// (`Session::answer`), which no walk of the links' rows comes by.
#[cfg(feature = "replay-cache")]
#[test]
fn what_runs_after_an_answer_runs_inside_the_sessions_own_get() {
    use super::queryable::{after, RanAfter};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let ran = RanAfter::default();
        let (told, session) = (ran.clone(), EngineHold::downgrade(&engine));
        declare(
            &engine,
            "demo/lq/**",
            Locality::SessionLocal,
            move |engine, query, row| {
                let held = session.upgrade().expect("the session answering its query");
                assert!(after(&held, row, &told), "the query is being answered");
                assert!(told.lock().unwrap().is_empty());
                reply_own(engine, query, row, b"own").expect("a reply on the query's own key");
                assert!(told.lock().unwrap().is_empty(), "its callback runs");
            },
        );
        let (issued, leg) = ask(&engine, "demo/lq/a", &get_for(Locality::SessionLocal), None);
        assert_eq!(issued, Ok(1));
        assert!(leg.lock().unwrap().ended, "CONTROL: the get ended");
        assert_eq!(*ran.lock().unwrap(), [true], "once its Final ended it");
    });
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

/// Whether a session of this build tells a get nobody answered that its links were still to be
/// opened, its policy left at the default.
fn tells_not_linked() -> bool {
    wz_session_core::session_tables::MAY_TELL_CUT
        && wz_session_core::policy::SessionPolicy::defaults().get_tells_cut_short()
}

/// A get whose session dials a node that never answered, its first dial just begun, refused and tried
/// again, or taken with no answer to it, is told so where nobody answered it, once and at its end; one
/// its session's own queryable answered, with a sample or with an error, is told nothing beside it,
/// whether the callback answers as it runs or a query it kept is answered later, and whether the get
/// holds its replies back or not. The CONTROL is the queryable that answers nothing. Turned red by an end that reads the dial and not the answers (`GetRow::answered`), or by
/// one that counts them as the get is asked, before a kept query is answered.
#[test]
fn a_get_its_own_queryable_answered_is_not_told_that_no_node_is_linked() {
    use super::sim::STAND_IN_AT;
    use crate::{OpenPersistence, OpenRetry};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::query_sink::{ErrParts, QueryAnswer, ReplyFrom};

    /// The dials of a session past its first: refused each time, nobody listening there, and sent to a
    /// host that takes them and says nothing. None for the dial as the open left it.
    const DIALS: [Option<&str>; 3] = [None, Some("tcp"), Some("udp")];

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Says {
        Sample,
        Error,
        Nothing,
    }
    fn say(engine: &IpEngine, row: QueryRow, says: Says) {
        let sample = AnswerParts::keyed("demo/lq/a", b"own");
        let error = ErrParts::new(None, None, b"own");
        let answer = match says {
            Says::Sample => QueryAnswer::Sample(&sample),
            Says::Error => QueryAnswer::Err(&error),
            Says::Nothing => return,
        };
        engine
            .reply_query(row, "demo/lq/a", &answer, ReplyFrom::default())
            .expect("an answer to the query");
    }

    let answered = |seed: u64, dial: Option<&str>, says: Says, keeps: bool, opts: &QueryOptions| {
        let at = format!("seed {seed:#x}, {dial:?}, {says:?}, keeps {keeps}, {opts:?}");
        let sim = Sim::new(seed);
        let config = sim.config();
        let config = match dial {
            None => config,
            Some(over) => config
                .with(|config| CoopConfig {
                    open_timeout_ms: 100,
                    redial_ms: core::num::NonZeroU64::new(50),
                    persistence: OpenPersistence {
                        connect: OpenRetry::For { ms: 60_000 },
                        ..config.persistence
                    },
                    ..config
                })
                .dial(vec![format!("{over}/{STAND_IN_AT}")]),
        };
        let engine = sim.open_delivering_begun(config);
        if dial.is_some() {
            sim.steps_with_time(&engine, 10, "the dial to be made again", || {
                sim.addressed_to(STAND_IN_AT) > 2 && sim.clock().now_us() > 500_000
            });
        }
        assert_eq!(engine.faces_up(), 0, "CONTROL: {at}");
        let kept: Arc<wz_host_sync::Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(
            &engine,
            "demo/lq/**",
            Locality::Any,
            move |engine, _query, row| {
                if keeps {
                    let row = engine.keep_query(row).expect("room to keep the query");
                    *slot.lock() = row;
                } else {
                    say(engine, row, says);
                }
            },
        );
        let (issued, leg) = ask(&engine, "demo/lq/a", opts, None);
        assert_eq!(issued, Ok(1), "{at}");
        let held = kept.lock().take();
        assert_eq!(held.is_some(), keeps, "{at}");
        if let Some(held) = held {
            {
                let leg = leg.lock().unwrap();
                assert!(!leg.ended && leg.replies.is_empty(), "{at}: kept");
            }
            say(&engine, held, says);
            engine.release_query(held);
        }
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "{at}");
        let told: Vec<_> = leg.replies.iter().map(|r| (r.0, &r.2[..])).collect();
        let unlinked = tells_not_linked().then_some((ReplyKind::Err, &b"Not linked yet"[..]));
        let expected = match says {
            Says::Sample => Some((ReplyKind::Put, &b"own"[..])),
            Says::Error => Some((ReplyKind::Err, &b"own"[..])),
            Says::Nothing => unlinked,
        };
        assert_eq!(told, Vec::from_iter(expected), "{at}");
    };
    each_seed(|seed| {
        for dial in DIALS {
            for says in [Says::Sample, Says::Error, Says::Nothing] {
                for keeps in [false, true] {
                    for opts in [get_unconsolidated(), QueryOptions::get()] {
                        answered(seed, dial, says, keeps, &opts);
                    }
                }
            }
        }
    });
}

/// A get made while the session holds no transport asks the session's own queryables, whoever drives
/// the session, as zenoh's does (`zenoh/src/api/session.rs` @
/// `if destination != Locality::Remote {`) and zenoh-pico's
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `if (ret == _Z_RES_OK && allow_local) {`): one for any
/// destination and one for the session alone are answered by them and end inside the call, and one
/// for the peers alone ends there with no answer, told that no peer is linked yet where the program
/// drives the session and its dial is still to be answered. Of the three a session its program drives
/// counts the last alone among its writes not sent. The CONTROL is the session the library drives,
/// whose one link was lost: it was up once, so nothing is ahead. Turned red by a driven session's get
/// refused for want of a transport before what it asks is read (`Session::unlinked_under`), by one
/// that asked its own counted as not sent, and by an answered get told of the peers it could not ask
/// (`GetRow::answered`).
#[test]
fn a_get_with_no_transport_is_answered_by_the_sessions_own_queryables_whoever_drives_it() {
    for driven in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = if driven {
                sim.open_delivering_begun(sim.config())
            } else {
                let engine = sim.open_delivering_on(
                    SESSION_HOST,
                    sim.config().with(|config| CoopConfig {
                        redial_ms: core::num::NonZeroU64::new(50),
                        ..config
                    }),
                );
                router.send(Command::Close);
                drop(router);
                sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
                engine
            };
            let at = format!("seed {seed:#x}, driven by its program: {driven}");
            assert!(!engine.has_transport(), "CONTROL: {at}: no transport");
            answering(&engine, "demo/lq/**", Locality::Any, b"own");

            for (destination, asked) in [
                (Locality::Any, 1),
                (Locality::SessionLocal, 1),
                (Locality::Remote, 0),
            ] {
                let (issued, leg) = ask(&engine, "demo/lq/a", &get_for(destination), None);
                assert_eq!(issued, Ok(asked), "{at}, {destination:?}");
                let leg = leg.lock().unwrap();
                assert!(leg.ended, "{at}, {destination:?}: over inside the call");
                let (own, told) = errors_after(&leg.replies);
                let answers = leg.replies.iter().take(own).map(|r| &r.2[..]);
                assert!(
                    answers.eq(core::iter::repeat_n(&b"own"[..], asked)),
                    "{at}, {destination:?}: {:?}",
                    leg.replies
                );
                let ahead = driven && asked == 0 && tells_not_linked();
                let ahead: &[&[u8]] = if ahead { &[b"Not linked yet"] } else { &[] };
                assert_eq!(told, ahead, "{at}, {destination:?}");
            }
            assert_eq!(
                engine.take_writes_not_sent(),
                u32::from(driven),
                "{at}: the get for the peers alone"
            );
        });
    }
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
#[cfg(feature = "key-matching-listener")]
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
            let issued = engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/lq/a",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(
                        get_for(Locality::SessionLocal)
                            .with_consolidation(mode)
                            .ask(),
                    ),
                ),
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

/// The session's own get is handed an Err before it ends for a reply of its own queryable longer than
/// the session's bound on one, whatever the bound, as whoever asks over a link is told before the
/// Final; the queryable is told of the refusal and answers on. The CONTROL is the reply within the
/// bound, handed as it is. Turned red by a refusal its queryable alone is told of, which leaves the
/// get a part of the answer as the whole (`Session::cut_own_get`), or one whose Err the bound holds.
#[test]
fn an_own_get_is_told_of_a_reply_refused_for_its_size() {
    each_seed(|seed| {
        let limits =
            super::entity_tables::lowered(|l| l.select_max_reply_payload_bytes(Quota::at_most(2)));
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering_on(SESSION_HOST, sim.config().under(limits));
        settle(&sim, &router, &engine, Command::Silence);
        let told = Arc::new(wz_host_sync::Mutex::new(Vec::new()));
        let answers = told.clone();
        declare(
            &engine,
            "demo/lq/**",
            Locality::Any,
            move |engine, query, row| {
                for payload in [&b"abc"[..], b"ab"] {
                    let answer = reply_own(engine, query, row, payload);
                    answers.lock().push(answer);
                }
            },
        );
        let (issued, leg) = ask(&engine, "demo/lq/a", &get_for(Locality::SessionLocal), None);
        assert_eq!(issued, Ok(1));
        assert_eq!(*told.lock(), [Err(ReplyError::PayloadTooLarge), Ok(())]);
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "CONTROL: the get ended");
        let cut = wz_session_core::reply_stage::ReplyParts::CUT_PAYLOAD.to_vec();
        let mut replies = leg.replies.clone();
        // What the get's consolidation holds is handed as it ends, behind the Err.
        replies.sort_by_key(|(kind, ..)| *kind == ReplyKind::Err);
        assert_eq!(
            replies,
            [
                (ReplyKind::Put, "demo/lq/a".to_owned(), b"ab".to_vec()),
                (ReplyKind::Err, String::new(), cut)
            ]
        );
    });
}

/// The session's own get is told once that its answer was cut, as it ends, where the program that kept
/// its query gave the answer up, as it waits for the end or before it (`Session::give_up_answer`), and
/// what waits for that end is told so too. The CONTROL is the answer
/// the program ends whole, which is told nothing. Turned red by an Err told as the answer is given up
/// and once more as it ends, by a wait that reads such an answer as whole
/// (`Session::run_own_answered`), or by a reply taken after it was given up (`Session::send_reply`).
#[cfg(feature = "replay-cache")]
#[test]
fn an_own_get_is_told_once_of_an_answer_given_up() {
    use wz_capi_port::{AfterAnswer, Awaited};
    unsafe extern "C" fn nothing(_: *mut core::ffi::c_void) {}
    each_seed(|seed| {
        for (awaited, gives_up) in [
            (Awaited::OverShort, false),
            (Awaited::Over, true),
            (Awaited::Over, false),
        ] {
            let node = AfterAnswer::awaiting(nothing, core::ptr::null_mut(), awaited);
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            settle(&sim, &router, &engine, Command::Silence);
            let kept: Arc<wz_host_sync::Mutex<Option<QueryRow>>> = Arc::default();
            let slot = kept.clone();
            declare(
                &engine,
                "demo/lq/**",
                Locality::Any,
                move |engine, query, row| {
                    reply_own(engine, query, row, b"one").expect("a reply of the query's key");
                    *slot.lock() = engine.keep_query(row).expect("room to keep the query");
                },
            );
            let (asked, leg) = ask(&engine, "demo/lq/a", &get_for(Locality::SessionLocal), None);
            assert_eq!(asked, Ok(1));
            let held = kept.lock().take().expect("the kept query");
            // SAFETY: the node outlives the session, which runs it as the answer ends below.
            let waits = unsafe { engine.after_answer(held, core::ptr::NonNull::from(&node)) };
            assert_eq!(waits, Ok(()));
            if gives_up {
                engine.give_up_answer(held);
            }
            let cut = gives_up || awaited == Awaited::OverShort;
            if cut {
                let more = engine.reply_query(
                    held,
                    "demo/lq/a",
                    &(&AnswerParts::keyed("demo/lq/a", b"two")).into(),
                    wz_session_core::query_sink::ReplyFrom::default(),
                );
                assert_eq!(more, Err(ReplyError::NoRoom), "given up, it takes no other");
            }
            engine.release_query(held);
            sim.rest(&engine);
            assert_eq!(node.was_cut(), cut, "what the wait is told");
            let leg = leg.lock().unwrap();
            assert!(leg.ended, "the get ended");
            let kinds: Vec<_> = leg.replies.iter().map(|(kind, ..)| *kind).collect();
            let told = [ReplyKind::Put, ReplyKind::Err];
            assert_eq!(
                kinds,
                told[..1 + usize::from(cut)],
                "{awaited:?}, {gives_up}"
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

/// A get for any destination whose request the session's one link did not take is refused with why,
/// and asks none of the session's own queryables, as zenoh-pico's get asks them only once its send
/// succeeded (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (ret == _Z_RES_OK && allow_local) {`): its callback is told it was refused before its drop,
/// whatever the issue hands out between that hold and the call's return
/// (`Takes::hands_out_mid_issue`), and the one row of a Final goes back with the get, so the get
/// after it is refused as the link's and not as one past a full table. The link's writer is lost
/// (`Sim::lose_writes_to`) after the first get. The CONTROL is that first get, which goes out and
/// asks the queryable, and the last, made for the session alone, which it answers. Turned red by a
/// get that asks the session's own after a send that failed, or by an own leg left owed by one
/// refused (`Session::issue_order`).
#[test]
fn a_get_no_link_took_is_refused_and_asks_no_queryable_of_the_session() {
    use wz_capi_port::GetOutcome;
    for hands_out in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let limits =
                super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(1)));
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering_on(SESSION_HOST, sim.config().under(limits));
            settle(&sim, &router, &engine, Command::Silence);
            let asked = Arc::new(AtomicUsize::new(0));
            let count = asked.clone();
            declare(
                &engine,
                "demo/lq/**",
                Locality::Any,
                move |engine, query, row| {
                    count.fetch_add(1, Ordering::SeqCst);
                    reply_own(engine, query, row, b"own").expect("a reply on the query's own key");
                },
            );
            sim.rest(&engine);
            let (issued, _first) = ask(&engine, "demo/lq/a", &get_unconsolidated(), None);
            assert_eq!(
                issued,
                Ok(2),
                "CONTROL: the peer's leg and the session's own"
            );
            assert_eq!(asked.load(Ordering::SeqCst), 1, "CONTROL: its own is asked");
            sim.lose_writes_to(super::sim::STAND_IN_AT);

            engine
                .takes
                .hands_out_mid_issue
                .store(hands_out, Ordering::SeqCst);
            for key in ["demo/lq/b", "demo/lq/c"] {
                let (refused, told) =
                    super::get::ask_told(&engine, key, &get_unconsolidated(), None);
                assert_eq!(refused, Err(Refusal::Unavailable), "{key}: told why");
                assert!(told.dropped(), "{key}: over before the call returned");
                assert_eq!(told.end(), Some(GetOutcome::Refused), "{key}");
                assert_eq!(told.ends(), 1, "{key}: told its end once");
                assert_eq!(
                    asked.load(Ordering::SeqCst),
                    1,
                    "{key}: no queryable is asked of a get no link took"
                );
            }
            engine
                .takes
                .hands_out_mid_issue
                .store(false, Ordering::SeqCst);

            let (own, leg) = ask(&engine, "demo/lq/d", &get_for(Locality::SessionLocal), None);
            assert_eq!(
                own,
                Ok(1),
                "CONTROL: a get for the session alone is sent nowhere"
            );
            assert!(leg.lock().unwrap().ended);
            assert_eq!(asked.load(Ordering::SeqCst), 2);
        });
    }
}

/// A get on a session with a link to each of two peers, one of which takes nothing, goes out on
/// the other and asks the session's own queryables, as zenoh-pico writes each peer of its transport
/// and answers by none of their writes (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`). The CONTROL is the get
/// before the second link's writer is lost (`Sim::lose_writes_to`), which both peers are sent.
/// Turned red by one link's failure read as the get's, which refuses it and asks no queryable.
#[cfg(feature = "listen")]
#[test]
fn a_get_one_of_two_links_took_asks_the_sessions_own_queryables() {
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_session_core::WhatAmI;
    const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);
    const SECOND_ZID: u8 = 0xc5;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ZID, CatchAll::None);
        let engine = sim.open_delivering_on(
            SESSION_HOST,
            sim.config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    dial_set: crate::DialSet::Every,
                    ..asks
                })
                .dial(vec![
                    format!("udp/{}", super::sim::STAND_IN_AT),
                    format!("udp/{SECOND_AT}"),
                ]),
        );
        sim.rest(&engine);
        assert_eq!(engine.faces_up(), 2, "CONTROL: a link to each peer");
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        declare(
            &engine,
            "demo/lq/**",
            Locality::Any,
            move |engine, query, row| {
                count.fetch_add(1, Ordering::SeqCst);
                reply_own(engine, query, row, b"own").expect("a reply on the query's own key");
            },
        );
        sim.rest(&engine);
        let (issued, _leg) = ask(&engine, "demo/lq/a", &get_unconsolidated(), None);
        assert_eq!(issued, Ok(3), "CONTROL: both peers' legs and the session's");
        assert_eq!(asked.load(Ordering::SeqCst), 1, "CONTROL: its own is asked");
        sim.rest(&engine);
        assert_eq!(
            (first.seen(|s| s.queries), second.seen(|s| s.queries)),
            (1, 1),
            "CONTROL: both peers are sent it"
        );
        sim.lose_writes_to(SECOND_AT);
        for (at, key) in ["demo/lq/b", "demo/lq/c"].into_iter().enumerate() {
            let (issued, _leg) = ask(&engine, key, &get_unconsolidated(), None);
            assert!(issued.is_ok(), "{key}: {issued:?}");
            assert_eq!(
                asked.load(Ordering::SeqCst),
                2 + at,
                "{key}: the session's own is asked"
            );
            sim.rest(&engine);
            assert_eq!(
                (first.seen(|s| s.queries), second.seen(|s| s.queries)),
                (2 + at, 1),
                "{key}: the link that stands is sent it"
            );
        }
    });
}

/// A get for any destination on a session that delivers locally and declared no queryable is the
/// link's alone: it takes the session once, as one with the policy off, and ends with the peer's
/// Final. The CONTROL is the same get once a queryable stands, on a key it does not reach, which
/// issues a leg of the session's own and takes the session again for it. Turned red by a get
/// owed a leg of the session's own whether or not a queryable stands (`Session::issue_order`).
#[test]
fn a_get_on_a_session_with_no_queryable_owes_no_leg_of_its_own() {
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
        let get = |legs: usize| {
            let before = engine.takes.core.load(Ordering::SeqCst);
            let (issued, leg) = ask(&engine, "demo/lq/a", &get_unconsolidated(), None);
            let held = engine.takes.core.load(Ordering::SeqCst) - before;
            assert_eq!(issued, Ok(legs), "seed {seed:#x}");
            sim.reads_until(&engine, "the get to end", || leg.lock().unwrap().ended);
            assert_eq!(leg.lock().unwrap().replies.len(), 1, "seed {seed:#x}");
            held
        };
        assert_eq!(
            get(1),
            1,
            "seed {seed:#x}: one leg in one hold, the issue's"
        );
        answering(&engine, "demo/elsewhere", Locality::Any, b"own");
        assert!(
            get(2) > 1,
            "CONTROL: seed {seed:#x}: a queryable that stands is looked for"
        );
        wz_capi_port::SessionDrive::close(&*engine);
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
                &(&AnswerParts::keyed("demo/lq/a", b"later")).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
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

/// A get for the session alone whose program closes the session before its own queryables are asked
/// is refused as closed, its callback dropped once inside the call, and asks none of them: the close
/// tells the callback nothing, so a call answered `Ok` would say that nobody answers the key. In a
/// client and in a peer, which passes over a link that ended. The CONTROL is the same get with no
/// close, which the queryable answers. Turned red by an answer that reads what the session does of
/// an ended link and not whether its rows stand still (`Session::unreleased`).
#[test]
fn a_get_whose_program_closes_the_session_before_its_own_leg_is_refused_as_closed() {
    use wz_session_core::WhatAmI;
    each_seed(|seed| {
        for whatami in [WhatAmI::Client, WhatAmI::Peer] {
            for (closes, answer) in [(false, Ok(1)), (true, Err(Refusal::Closed))] {
                let case = format!("seed {seed:#x}, {whatami:?}, closes {closes}");
                let sim = Sim::new(seed);
                let router = sim.stand_in(CatchAll::None);
                let config = sim.config().with(|config| CoopConfig { whatami, ..config });
                let engine = sim.open_delivering_on(SESSION_HOST, config);
                settle(&sim, &router, &engine, Command::Silence);
                let asked = Arc::new(AtomicUsize::new(0));
                let count = asked.clone();
                declare(
                    &engine,
                    "demo/lq/**",
                    Locality::Any,
                    move |engine, query, row| {
                        count.fetch_add(1, Ordering::SeqCst);
                        reply_own(engine, query, row, b"own")
                            .expect("a reply on the query's own key");
                    },
                );
                sim.rest(&engine);
                if closes {
                    let session = EngineHold::downgrade(&engine);
                    engine.takes.mid_issue.set(Box::new(move || {
                        let engine = session.upgrade().expect("the test holds the session");
                        wz_capi_port::SessionDrive::close(&*engine);
                    }));
                }
                let own = get_for(Locality::SessionLocal);
                let (issued, told) = super::get::ask_told(&engine, "demo/lq/a", &own, None);
                assert_eq!(issued, answer, "{case}");
                assert!(told.dropped(), "{case}: dropped once inside the call");
                assert_eq!(
                    asked.load(Ordering::SeqCst),
                    usize::from(!closes),
                    "{case}: its queryable"
                );
            }
        }
    });
}

/// A close ends a get that a query kept by the session's own queryable holds open: its callback is
/// let go of by the time the close returns, a reply to the kept query after it reaches nobody, and
/// the program's letting go of the query ends nothing more. The CONTROL is the get, open as the
/// session closes. Turned red by a close that leaves the get to the kept query's last hold
/// (`Session::retire_gets_by`).
#[test]
fn a_close_ends_a_get_a_kept_query_holds_open() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let kept: Arc<wz_host_sync::Mutex<Option<QueryRow>>> = Arc::default();
        let slot = kept.clone();
        declare(
            &engine,
            "demo/lq/**",
            Locality::Any,
            move |engine, _query, row| {
                *slot.lock() = engine.keep_query(row).expect("room to keep the query");
            },
        );
        let (asked, leg) = ask(&engine, "demo/lq/a", &get_for(Locality::SessionLocal), None);
        assert!(asked.is_ok(), "{asked:?}");
        sim.rest(&engine);
        assert!(
            !leg.lock().unwrap().ended,
            "CONTROL: the kept query holds the get open"
        );
        let held = kept.lock().take().expect("the kept query");
        wz_capi_port::SessionDrive::close(&*engine);
        assert!(leg.lock().unwrap().ended, "the close ended the get");
        let _ = engine.reply_query(
            held,
            "demo/lq/a",
            &(&AnswerParts::keyed("demo/lq/a", b"late")).into(),
            wz_session_core::query_sink::ReplyFrom::default(),
        );
        engine.release_query(held);
        assert!(leg.lock().unwrap().replies.is_empty(), "nothing was handed");
    });
}

/// A matching listener and a write filter on the queryables' plane that count the session's own
/// queryables match once one is declared and no more once it is retracted, with no peer declaring
/// any; the ones that do not count them match nothing. A queryable that admits only a peer's query
/// opens no filter, which counts where the session's own get goes, and matches the listener, which
/// counts the session's own whatever their origin, as zenoh's matching status does
/// (`zenoh/src/api/session.rs` @ `fn matching_status_local(`).
#[cfg(feature = "key-matching-listener")]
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
/// row of a get refused for want of a Final's row told its cancel (`Session::issue_order`).
#[test]
fn a_get_of_its_own_with_no_row_for_its_final_is_refused_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_finals(Quota::at_most(1)));
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering_on(super::sim::SESSION_HOST, sim.config().under(limits));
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
        let refused = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/lq/b",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(get_unconsolidated().ask()),
            ),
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

/// A queryable undeclared by the one before it in the table, inside the walk of one own get that
/// reached both, is not called: its row stands until the walk has passed it, its callback is let
/// go of once, and the get ends once with the answer of the first. The CONTROL is the get before
/// it, which both answered in the table's order. Turned red by a walk that calls a row undeclared
/// since it was pinned, or by one that loses the get's Final with it.
#[test]
fn a_queryable_undeclared_inside_the_walk_of_an_own_get_is_not_called() {
    struct Dropped(Arc<AtomicUsize>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let later: Arc<Mutex<Option<EntityRow>>> = Arc::default();
        declare(&engine, "demo/lq/pair/**", Locality::Any, {
            let later = later.clone();
            move |engine, query, row| {
                let id = later.lock().unwrap().take();
                if let Some(id) = id {
                    engine.undeclare_entity(id);
                }
                reply_own(engine, query, row, b"first").expect("a reply on the query's own key");
            }
        });
        let dropped = Arc::new(AtomicUsize::new(0));
        let guard = Dropped(dropped.clone());
        let second = declare(&engine, "demo/lq/pair/**", Locality::Any, {
            move |engine, query, row| {
                let _held = &guard;
                reply_own(engine, query, row, b"second").expect("a reply on the query's own key");
            }
        });
        let opts = get_for(Locality::SessionLocal);
        let (issued, seen) = ask_seen(&engine, "demo/lq/pair/a", &opts, |_| {});
        assert_eq!(issued, Ok(1));
        assert_eq!(
            seen.replies(),
            [
                (ReplyKind::Put, b"first".to_vec()),
                (ReplyKind::Put, b"second".to_vec()),
            ],
            "CONTROL: both answer, in the table's order"
        );
        *later.lock().unwrap() = Some(second);
        let (issued, seen) = ask_seen(&engine, "demo/lq/pair/b", &opts, |_| {});
        assert_eq!(issued, Ok(1));
        assert_eq!(
            seen.replies(),
            [(ReplyKind::Put, b"first".to_vec())],
            "the one undeclared inside the walk is not called"
        );
        assert_eq!(seen.dropped(), 1, "the get ended, once");
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "let go of once");
    });
}

/// A get for the session alone whose body the codec refuses (an encoding whose schema is past the 255
/// bytes the codec carries) asks none of the session's queryables, and its Final comes inside the
/// call, as for a get no queryable matched. CONTROL: the same get with a schema the codec carries is
/// answered.
#[test]
fn a_get_whose_body_the_codec_refuses_asks_no_own_queryable_and_ends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        answering(&engine, "demo/lq/**", Locality::Any, b"any");

        let of_schema = |len: usize| {
            get_for(Locality::SessionLocal).with_encoding(EncodingHint {
                packed_id: 1,
                schema: Some(vec![b's'; len]),
            })
        };
        let refused = of_schema(256);
        let (issued, leg) = ask(&engine, "demo/lq/a", &refused, None);
        assert_eq!(issued, Ok(1));
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "the Final came inside the get");
        assert!(leg.replies.is_empty(), "no queryable was asked");
        drop(leg);

        let named = of_schema(255);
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
            .issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/shm/a",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(bytes.ask()),
                ),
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

/// A buffer the maker of an answer, a sample or an error, gives with it is the session's own get's alone while its callback
/// runs, in the last call that reads it, as upstream moves a reply's payload to the callback
/// (`zenoh/src/api/session.rs` @ `payload: mem::take(&mut put.payload).into(),`). The CONTROLs are a
/// buffer the maker gives and keeps another reference to, and one it lends, whose handle it holds
/// while the callback runs. Turned red by an own get handed a reply its engine still holds the handle
/// of (`Session::give_own_get`).
#[cfg(feature = "transport-shm")]
#[test]
fn a_buffer_given_in_an_answer_is_its_own_gets_one_holder() {
    each_seed(|seed| {
        use wz_session_core::extshm::ShmSendHandle;
        use wz_session_core::query_sink::{ErrParts, ReplyFrom, ReplyMeta};
        use wz_shm_host::shm_buffer::IssuedBuffer;

        const KEY: &str = "demo/shm/a";
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_delivering();
        declare(
            &engine,
            "demo/shm/**",
            Locality::SessionLocal,
            |engine, _query, row| {
                let buffer = || {
                    let mut issued = IssuedBuffer::alloc(3).expect("the host gives a buffer");
                    issued.write(b"own");
                    Arc::new(issued)
                };
                let gives = |given: ShmSendHandle| {
                    let answer = AnswerParts::keyed(KEY, b"");
                    let from = ReplyFrom {
                        buffer: Some(given),
                        ..ReplyFrom::default()
                    };
                    engine
                        .reply_query(row, KEY, &(&answer).into(), from)
                        .expect("a reply on the query's own key");
                };
                gives(IssuedBuffer::into_send_handle(buffer()));
                let kept = buffer();
                gives(kept.send_handle());
                drop(kept);
                let lent = IssuedBuffer::into_send_handle(buffer());
                let meta = ReplyMeta::new().with_shared(Some(&lent));
                let answer = AnswerParts::keyed_meta(KEY, b"", meta);
                engine
                    .reply_query(row, KEY, &(&answer).into(), ReplyFrom::default())
                    .expect("a reply on the query's own key");
                let error = ErrParts::new(None, None, b"");
                let from = ReplyFrom {
                    buffer: Some(IssuedBuffer::into_send_handle(buffer())),
                    ..ReplyFrom::default()
                };
                engine
                    .reply_query(row, KEY, &(&error).into(), from)
                    .expect("an error reply");
            },
        );
        type Handed = (Vec<u8>, bool, bool);
        let handed: Arc<Mutex<Vec<Handed>>> = Arc::default();
        let into = handed.clone();
        let asked = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                KEY,
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(get_for(Locality::SessionLocal).ask()),
            ),
            None,
            ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                let alone = reply
                    .payload_shared
                    .and_then(|bytes| bytes.shm_chunk().map(|view| view.is_unique()))
                    .unwrap_or(false);
                into.lock()
                    .unwrap()
                    .push((reply.payload.to_vec(), alone, reply.last_call));
            }),
        );
        assert_eq!(asked, Ok(1));
        assert_eq!(
            *handed.lock().unwrap(),
            [true, false, false, true].map(|alone| (b"own".to_vec(), alone, true)),
            "given; CONTROL: given and kept, and lent; given with an error"
        );
    });
}

/// What a get's callback saw, in order: each reply's kind and payload, and how often the callback
/// was dropped, which is the get's end.
#[derive(Default)]
struct Seen {
    replies: Mutex<Vec<(ReplyKind, Vec<u8>)>>,
    dropped: AtomicUsize,
}

impl Seen {
    fn replies(&self) -> Vec<(ReplyKind, Vec<u8>)> {
        self.replies.lock().unwrap().clone()
    }

    fn dropped(&self) -> usize {
        self.dropped.load(Ordering::SeqCst)
    }
}

/// Owned by a get's callback: counts the callback's drop in what it was seen by.
struct Owned(Arc<Seen>);

impl Drop for Owned {
    fn drop(&mut self) {
        self.0.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

/// Ask a get on `keyexpr` with `opts`, each reply recorded in what is returned and then handed
/// to `inside`, from inside the call.
fn ask_seen(
    engine: &IpEngine,
    keyexpr: &str,
    opts: &QueryOptions,
    inside: impl Fn(&ReplyRef<'_>) + Send + Sync + 'static,
) -> (Result<usize, Refusal>, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let issued = ask_seen_in(engine, keyexpr, opts, seen.clone(), inside);
    (issued, seen)
}

/// [`ask_seen`], recorded in `seen`, which the caller reads whether or not the ask returns.
fn ask_seen_in(
    engine: &IpEngine,
    keyexpr: &str,
    opts: &QueryOptions,
    seen: Arc<Seen>,
    inside: impl Fn(&ReplyRef<'_>) + Send + Sync + 'static,
) -> Result<usize, Refusal> {
    let owned = Owned(seen);
    engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            keyexpr,
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(opts.ask()),
        ),
        None,
        ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
            owned
                .0
                .replies
                .lock()
                .unwrap()
                .push((reply.kind, reply.payload.to_vec()));
            inside(reply);
        }),
    )
}

/// A queryable on `keyexpr` that keeps each query it is handed in `kept`, after answering it
/// with `payload` where there is one.
fn keeping(
    engine: &EngineHold<IpEngine>,
    keyexpr: &str,
    payload: Option<&'static [u8]>,
) -> Arc<Mutex<Option<QueryRow>>> {
    let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
    let slot = kept.clone();
    declare(engine, keyexpr, Locality::Any, move |engine, query, row| {
        if let Some(payload) = payload {
            reply_own(engine, query, row, payload).expect("a reply on the query's own key");
        }
        *slot.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
    });
    kept
}

/// A get its deadline ends while a subscriber and a queryable stand on its key is handed what it
/// held, then its timeout, by one walk of the one hand-out from its row taken out of the tables,
/// and no other row is read: no subscriber's or queryable's call is made by its end. The CONTROL
/// is the reply, held and not handed before the deadline. Turned red by the timeout handed
/// before what the get held, what it held let go of unread, either handed twice, a row of the one table pinned for the end, or
/// the end handed by a body of its own (the one hand-out's count short of one).
#[test]
fn a_gets_deadline_hands_what_it_held_then_its_timeout_and_reads_no_other_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let policy = super::delivering_locally(&config);
        let engine = sim
            .open_ip_keyed(
                super::sim::SESSION_HOST,
                config,
                policy,
                crate::OpenKeyIds::none(),
            )
            .expect("the session opens");
        settle(&sim, &router, &engine, Command::Silence);
        let kept = keeping(&engine, "demo/lq/**", Some(b"held"));
        let samples = Arc::new(AtomicUsize::new(0));
        let count = samples.clone();
        engine
            .declare_entity_on_wire(
                "demo/lq/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    wz_capi_port::SubscriberSink::shared(
                        move |_sample: &wz_session_core::sink::SampleRef<'_>| {
                            count.fetch_add(1, Ordering::SeqCst);
                        },
                    ),
                ),
            )
            .expect("the session declares the subscriber");
        let mut opts = QueryOptions::get()
            .with_consolidation(ConsolidationMode::Latest)
            .with_allowed_destination(Locality::SessionLocal);
        opts.timeout_ms = 300;
        let (issued, seen) = ask_seen(&engine, "demo/lq/a", &opts, |_| {});
        assert_eq!(issued, Ok(1));
        let held = kept
            .lock()
            .unwrap()
            .take()
            .expect("the queryable kept the query");
        assert!(
            seen.replies().is_empty() && seen.dropped() == 0,
            "CONTROL: the reply is held and the get stands"
        );
        let takes = &engine.takes;
        let (walks, calls, queries) = (
            takes.hand_outs.load(Ordering::SeqCst),
            takes.pinned_calls.load(Ordering::SeqCst),
            takes.pinned_queries.load(Ordering::SeqCst),
        );
        sim.steps_with_time(&engine, 10, "the deadline", || seen.dropped() > 0);
        assert_eq!(
            seen.replies(),
            [
                (ReplyKind::Put, b"held".to_vec()),
                (ReplyKind::Err, b"Timeout".to_vec())
            ],
            "what it held, then its timeout, each once"
        );
        assert_eq!(seen.dropped(), 1);
        assert_eq!(
            takes.hand_outs.load(Ordering::SeqCst) - walks,
            1,
            "one walk of the one hand-out for the get's end"
        );
        assert_eq!(
            (
                takes.pinned_calls.load(Ordering::SeqCst) - calls,
                takes.pinned_queries.load(Ordering::SeqCst) - queries,
                samples.load(Ordering::SeqCst),
            ),
            (0, 0, 0),
            "no subscriber's or queryable's call"
        );
        engine.release_query(held);
    });
}

/// A panic that unwinds out of a get's reply callback, where the get's caller catches it, ends the
/// call the reply's admission began on the get's row, and the call of the queryable that made the
/// reply, below it on the stack: no call of the session is left begun, and the close returns, the
/// get's callback let go of. The CONTROL is the get's unwind, one reply handed. Turned red by a
/// hand-out that ends a get's call only as its callback returns (`GetLeft`'s drop in
/// `engine/pinned.rs`), or a queryable's (`CallsLeft`'s), whose close waits for good; the counts of
/// the calls running fail first.
#[cfg(any(feature = "push", feature = "listen"))]
#[test]
fn a_panic_inside_a_gets_callback_ends_its_call_and_the_close_returns() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        answering(&engine, "demo/lq/**", Locality::Any, b"own");
        let session = sim.hand(engine);
        let slot: Mutex<Option<Arc<Seen>>> = Mutex::default();

        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let seen = Arc::new(Seen::default());
            *slot.lock().unwrap() = Some(seen.clone());
            ask_seen_in(
                &session,
                "demo/lq/a",
                &get_for(Locality::SessionLocal),
                seen,
                |_| panic!("the get's own panic"),
            )
        }));
        assert!(
            unwound.is_err(),
            "CONTROL: the callback's panic unwinds the get"
        );
        let seen = slot.lock().unwrap().take().expect("the get was asked");
        assert_eq!(seen.replies(), [(ReplyKind::Put, b"own".to_vec())]);
        let running = session.read_tables(|tables| {
            let entities = tables
                .entity_rows()
                .filter(|(_, row)| row.callback().running())
                .count();
            let gets = tables
                .pending_gets()
                .iter()
                .filter(|(_, row)| row.callback().running())
                .count();
            (entities, gets)
        });
        assert_eq!(running, (0, 0), "every call begun is ended");
        drop(session);
        assert_eq!(seen.dropped(), 1, "the close returned, the get let go");
    });
}

/// A reply admitted from inside the call of a subscriber whose sample's pin filled the room, as
/// many subscribers pinned as the room holds, reaches its get at once, by the one hand-out, its
/// walk keeping no room. The CONTROL is the sample, handed to every subscriber. Turned red by a
/// reply that waits for a room or is dropped, or a get's call made by a body of its own (the one
/// hand-out's count short of the sample's walk and the reply's).
#[cfg(feature = "local-subscriber")]
#[test]
fn a_reply_admitted_inside_a_full_rooms_call_reaches_its_get() {
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::session_tables::PINNED_ROWS;

    const {
        assert!(
            PINNED_ROWS <= wz_session_core::caps::MAX_SUBSCRIPTIONS,
            "the subscribers the build holds fill a pin's room"
        );
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let kept = keeping(&engine, "demo/lq/**", None);
        let (issued, seen) = ask_seen(
            &engine,
            "demo/lq/a",
            &get_for(Locality::SessionLocal),
            |_| {},
        );
        assert_eq!(issued, Ok(1));
        let held = kept
            .lock()
            .unwrap()
            .take()
            .expect("the queryable kept the query");
        let handed = Arc::new(AtomicUsize::new(0));
        let replied: Arc<Mutex<Option<Result<(), ReplyError>>>> = Arc::default();
        for index in 0..PINNED_ROWS {
            let count = handed.clone();
            let (session, slot) = (EngineHold::downgrade(&engine), replied.clone());
            engine
                .declare_entity_on_wire(
                    "demo/room/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        wz_capi_port::SubscriberSink::shared(
                            move |_sample: &wz_session_core::sink::SampleRef<'_>| {
                                count.fetch_add(1, Ordering::SeqCst);
                                if index + 1 < PINNED_ROWS {
                                    return;
                                }
                                if let Some(engine) = session.upgrade() {
                                    *slot.lock().unwrap() = Some(engine.reply_query(
                                        held,
                                        "demo/lq/a",
                                        &(&AnswerParts::keyed("demo/lq/a", b"inside")).into(),
                                        wz_session_core::query_sink::ReplyFrom::default(),
                                    ));
                                }
                            },
                        ),
                    ),
                )
                .expect("the build holds a pin's room of subscribers");
        }
        let walks = engine.takes.hand_outs.load(Ordering::SeqCst);
        engine
            .publish_on_wire_all(
                "demo/room/x",
                &WireKey::literal(),
                b"x",
                &PublishOptions::put().with_locality(Locality::SessionLocal),
            )
            .expect("the put is accepted");
        assert_eq!(
            handed.load(Ordering::SeqCst),
            PINNED_ROWS,
            "CONTROL: the sample reached every subscriber"
        );
        assert_eq!(*replied.lock().unwrap(), Some(Ok(())), "the reply is taken");
        assert_eq!(
            seen.replies(),
            [(ReplyKind::Put, b"inside".to_vec())],
            "the reply reached its get inside the subscriber's call"
        );
        assert_eq!(
            engine.takes.hand_outs.load(Ordering::SeqCst) - walks,
            2,
            "the sample's walk and the reply's, each by the one hand-out"
        );
        engine.release_query(held);
        assert_eq!(seen.dropped(), 1, "the kept query let go: the get's end");
    });
}

/// Answers that come while the callback of their get runs are kept whole, however long, and handed
/// once it returns, in their order and with no call inside another: the program answers a kept query
/// from inside the get's callback with 100,000 bytes and then with 8 MiB. The CONTROL is the first
/// answer, whose call is the one that runs. Turned red by a call made inside the running one
/// (`SessionTables::admit_reply`), and by a hold whose rows bound what a reply that waits brings.
#[cfg(feature = "threads")]
#[test]
fn long_answers_to_a_get_whose_callback_runs_follow_it_whole() {
    use std::sync::atomic::AtomicBool;
    const LENGTHS: [usize; 2] = [100_000, 8 << 20];
    // A build sized for a small target keeps shorter ones.
    if wz_session_core::caps::KEY_ARENA_BYTES < 16 << 20 {
        return;
    }
    let long: [&'static [u8]; 2] =
        LENGTHS.map(|len| &*Box::leak(vec![b'l'; len].into_boxed_slice()));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_delivering();
        settle(&sim, &router, &engine, Command::Silence);
        let kept = keeping(&engine, "demo/lq/**", None);
        let session = EngineHold::downgrade(&engine);
        let inside = AtomicBool::new(false);
        let (query, overlapped) = (kept.clone(), Arc::new(AtomicBool::new(false)));
        let (issued, seen) = {
            let overlapped = overlapped.clone();
            ask_seen(
                &engine,
                "demo/lq/a",
                &get_for(Locality::SessionLocal),
                move |reply| {
                    if inside.swap(true, Ordering::SeqCst) {
                        overlapped.store(true, Ordering::SeqCst);
                    }
                    if reply.payload.to_vec() == b"first" {
                        let engine = session.upgrade().expect("the session is open");
                        let held = query.lock().unwrap().expect("the query is kept");
                        for payload in long {
                            engine
                                .reply_query(
                                    held,
                                    "demo/lq/a",
                                    &(&AnswerParts::keyed("demo/lq/a", payload)).into(),
                                    wz_session_core::query_sink::ReplyFrom::default(),
                                )
                                .expect("the reply is taken");
                        }
                    }
                    inside.store(false, Ordering::SeqCst);
                },
            )
        };
        assert_eq!(issued, Ok(1));
        let held = kept.lock().unwrap().expect("the query is kept");
        engine
            .reply_query(
                held,
                "demo/lq/a",
                &(&AnswerParts::keyed("demo/lq/a", b"first")).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
            )
            .expect("CONTROL: the first reply is taken");
        assert!(!overlapped.load(Ordering::SeqCst), "no call inside another");
        let lengths: Vec<_> = seen
            .replies()
            .iter()
            .map(|(_, value)| value.len())
            .collect();
        assert_eq!(lengths, [5, LENGTHS[0], LENGTHS[1]]);
        engine.release_query(held);
        assert_eq!(seen.dropped(), 1, "the get ends, told nothing more");
        assert_eq!(seen.replies().len(), 3);
    });
}

/// What one thread ends while another thread's call of a callback runs, every schedule of the two
/// run by the model checker: a wait nothing ends is a deadlock, which the checker reports with the
/// schedule that led there.
#[cfg(all(feature = "threads", feature = "model"))]
mod searches {
    use super::super::sim::{drawn_schedules, every_schedule, StandIn};
    use super::*;
    use std::sync::atomic::AtomicBool;
    use wz_capi_port::SessionDrive;
    use wz_host_sync::model::{scope, switch_point};
    use wz_host_sync::Parker;
    use wz_runtime_coop::ClockSource;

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
                    wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink),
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
    /// Two threads answer the one query a queryable of the session keeps at once, every schedule of
    /// the two: the get's callback is called for one answer after the other, never for both at once,
    /// each once, whichever came first, and is let go of with the kept query. The CONTROL is the
    /// count of schedules in which each came first. Turned red by a call begun beside the running
    /// one (`SessionTables::admit_reply`), and by a reply that waited for one handed by nobody
    /// (`Session::hand_what_waited`).
    #[test]
    fn two_threads_answers_to_one_get_are_handed_one_after_the_other() {
        let firsts: [Arc<AtomicUsize>; 2] = Default::default();
        let came = firsts.clone();
        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            settle(sim, &router, &engine, Command::Silence);
            let kept = keeping(&engine, "demo/lq/**", None);
            let inside = Arc::new(AtomicBool::new(false));
            let overlapped = Arc::new(AtomicBool::new(false));
            let (issued, seen) = {
                let (inside, overlapped) = (inside.clone(), overlapped.clone());
                ask_seen(
                    &engine,
                    "demo/lq/a",
                    &get_for(Locality::SessionLocal),
                    move |_reply| {
                        if inside.swap(true, Ordering::SeqCst) {
                            overlapped.store(true, Ordering::SeqCst);
                        }
                        switch_point();
                        inside.store(false, Ordering::SeqCst);
                    },
                )
            };
            assert_eq!(issued, Ok(1));
            let held = kept.lock().unwrap().take().expect("the query is kept");
            let session: &IpEngine = &engine;
            let answer = move |payload: &'static [u8]| {
                session.reply_query(
                    held,
                    "demo/lq/a",
                    &(&AnswerParts::keyed("demo/lq/a", payload)).into(),
                    wz_session_core::query_sink::ReplyFrom::default(),
                )
            };
            scope(|threads| {
                let other = threads.spawn(move || answer(b"other"));
                answer(b"own").expect("the reply is taken");
                other.join().expect("the reply is taken");
            });
            assert!(!overlapped.load(Ordering::SeqCst), "one call at a time");
            let handed: Vec<_> = seen.replies().into_iter().map(|(_, value)| value).collect();
            let own_first = handed == [b"own".to_vec(), b"other".to_vec()];
            assert!(
                own_first || handed == [b"other".to_vec(), b"own".to_vec()],
                "each once: {handed:?}"
            );
            came[usize::from(own_first)].fetch_add(1, Ordering::SeqCst);
            assert_eq!(seen.dropped(), 0, "the kept query holds the get open");
            engine.release_query(held);
            assert_eq!(seen.dropped(), 1, "and lets it go");
        });
        assert!(
            firsts.iter().all(|came| came.load(Ordering::SeqCst) > 0),
            "CONTROL: each came first in some schedule"
        );
    }

    /// A session whose gets hold back one reply at most, dialling `router`, which holds the query of a
    /// get a queryable of the session's keeps too and has sent the get `replies` replies, not read
    /// yet: the first waits for a call that runs in that one place, a second finds none. `inside`
    /// runs in the get's call for the session's own reply.
    fn two_replies_unread(
        sim: &Sim,
        router: &StandIn,
        replies: u8,
        inside: impl Fn() + Send + Sync + 'static,
    ) -> (EngineHold<IpEngine>, QueryRow, Arc<Seen>) {
        let mut config = sim.config();
        config.limits = super::super::entity_tables::lowered(|l| {
            l.select_max_pending_replies(Quota::at_most(1))
        });
        let engine = sim.open_delivering_on(SESSION_HOST, config);
        settle(sim, router, &engine, Command::Silence);
        let kept = keeping(&engine, "demo/lq/**", None);
        let (issued, seen) = ask_seen(
            &engine,
            "demo/lq/a",
            &get_for(Locality::Any),
            move |reply| {
                if reply.payload.to_vec() == b"own" {
                    inside();
                }
            },
        );
        assert!(issued.is_ok(), "{issued:?}");
        sim.reads_until(&engine, "the router to hold the query", || {
            router.seen(|s| s.queries) == 1
        });
        let rid = router
            .seen(|s| s.request_ids.last().copied())
            .expect("the router holds the query");
        if replies > 0 {
            router.send(Command::ReplyBatch(rid, "demo/lq/a", replies));
        }
        let held = kept.lock().unwrap().take().expect("the query is kept");
        (engine, held, seen)
    }

    /// Read `engine` four times, whatever each read finds.
    fn a_few_reads(sim: &Sim, engine: &IpEngine) {
        let mut reads = 0;
        sim.reads_until(engine, "four reads", || {
            reads += 1;
            reads > 4
        });
    }

    /// Answer the kept query `held` with `own`.
    fn answer_own(session: &IpEngine, held: QueryRow) {
        session
            .reply_query(
                held,
                "demo/lq/a",
                &(&AnswerParts::keyed("demo/lq/a", b"own")).into(),
                wz_session_core::query_sink::ReplyFrom::default(),
            )
            .expect("the reply is taken");
    }

    /// A reply with no room to wait for the running call of its get is left in its link and read once
    /// that call is over, every schedule of the two: each reply is handed, one after the other, and the
    /// get is told of none lost. CONTROL: one was left in some schedule. Turned red by a reply read with no
    /// place (`DirectSink::leaves_behind`), by a call whose end reads no link on
    /// (`Session::hand_what_waited`), and by a step that says when its row is due over the wake that
    /// came beside it (`Session::left_meanwhile`).
    #[test]
    fn a_reply_left_behind_a_call_is_read_at_its_end() {
        let left = Arc::new(AtomicUsize::new(0));
        let ever = left.clone();
        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let (engine, held, seen) = two_replies_unread(sim, &router, 2, switch_point);
            let session: &IpEngine = &engine;
            scope(|threads| {
                let replier = threads.spawn(move || answer_own(session, held));
                a_few_reads(sim, &engine);
                replier.join();
            });
            sim.reads_until(&engine, "every reply", || seen.replies().len() == 3);
            let mut handed: Vec<_> = seen.replies().into_iter().map(|(_, value)| value).collect();
            handed.sort();
            assert_eq!(handed, [b"own".to_vec(), b"v".to_vec(), b"v".to_vec()]);
            assert_eq!(engine.links_behind(), 0);
            ever.fetch_add(
                engine.takes.answers_left.load(Ordering::SeqCst),
                Ordering::SeqCst,
            );
            engine.release_query(held);
        });
        assert!(left.load(Ordering::SeqCst) > 0, "CONTROL: one was left");
    }

    /// A link left behind a get's call is read on by the get's deadline, and lets the session's close
    /// go on, each made on a third thread while the call stands, every schedule of the three: the call
    /// returns only once the get's end is over. CONTROL: one was left in some schedule of each. Turned
    /// red by an end that reads no link on (`Session::hand_ended_gets`), and, as a deadlock, by a read
    /// that waits for the call.
    #[test]
    fn a_link_left_behind_a_call_is_read_on_at_the_gets_end_and_lets_the_close_go_on() {
        for closes in [false, true] {
            let left = Arc::new(AtomicUsize::new(0));
            let ever = left.clone();
            every_schedule(move |sim| {
                let (running, go) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
                let router = sim.stand_in(CatchAll::None);
                let (engine, held, seen) = {
                    let (running, go) = (running.clone(), go.clone());
                    two_replies_unread(sim, &router, 2, move || {
                        running.unpark();
                        go.park();
                    })
                };
                let session: &IpEngine = &engine;
                scope(|threads| {
                    let replier = threads.spawn(move || answer_own(session, held));
                    running.park();
                    let ending = threads.spawn(|| {
                        if closes {
                            SessionDrive::close(session);
                        } else {
                            session.time_out_every_get();
                        }
                    });
                    a_few_reads(sim, &engine);
                    if closes {
                        go.unpark();
                        ending.join();
                    } else {
                        ending.join();
                        assert_eq!(session.links_behind(), 0, "read on beside the call");
                        go.unpark();
                    }
                    replier.join();
                });
                ever.fetch_add(
                    engine.takes.answers_left.load(Ordering::SeqCst),
                    Ordering::SeqCst,
                );
                let handed = seen.replies();
                assert_eq!(handed[0], (ReplyKind::Put, b"own".to_vec()));
                assert!(
                    handed.iter().all(|(_, value)| value != b"Reply lost"),
                    "{handed:?}"
                );
            });
            assert!(
                left.load(Ordering::SeqCst) > 0,
                "CONTROL: one was left (closes: {closes})"
            );
        }
    }

    /// A link left behind a call that runs past the link's lease stays up, though its peer says nothing
    /// more: what the peer said waits here unread, and each look at the lease hears it. CONTROL: beside
    /// the same call, a link of a peer that fell as silent and left nothing unread is ended. Turned red
    /// by a stop for the program's own call taken for one that waits for the peer
    /// (`Session::step_front`).
    #[test]
    fn a_link_left_behind_a_call_longer_than_its_lease_stays_up() {
        const LEASE_MS: u64 = 600;
        for replies in [2, 0] {
            drawn_schedules(move |sim| {
                let (running, go) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
                let router = sim.stand_in_leasing(LEASE_MS, CatchAll::None);
                let (engine, held, seen) = {
                    let (running, go) = (running.clone(), go.clone());
                    two_replies_unread(sim, &router, replies, move || {
                        running.unpark();
                        go.park();
                    })
                };
                let session: &IpEngine = &engine;
                scope(|threads| {
                    let replier = threads.spawn(move || answer_own(session, held));
                    running.park();
                    if replies > 0 {
                        sim.reads_until(&engine, "the link to be left", || {
                            engine.links_behind() == 1
                        });
                    }
                    router.freeze();
                    for _ in 0..8 {
                        sim.advance_ms(LEASE_MS / 2);
                        a_few_reads(sim, &engine);
                    }
                    assert_eq!(engine.faces_up(), usize::from(replies > 0), "{replies}");
                    go.unpark();
                    replier.join();
                });
                if replies > 0 {
                    sim.reads_until(&engine, "every reply", || seen.replies().len() == 3);
                }
                engine.release_query(held);
            });
        }
    }

    /// The answers of six links to one get whose callback takes 200 ms a reply, the hold of replies with
    /// room for two: the link that waited longest is read on with the first room that comes free,
    /// though each of the others brings an answer of its own before every room does, and it waits
    /// between two of its answers for no more than one of each other link beside those that wait
    /// already, wherever its row lies among theirs. Every answer is handed, each link's in their order.
    /// CONTROLS: the link is left behind the get's call before any room comes free, and every link's
    /// peer answers. Turned red by room an answer that comes later may take, the link told of it left
    /// behind for a turn of all the others (`SessionTables::place_answer`).
    #[cfg(feature = "listen")]
    #[test]
    fn a_link_that_waits_for_room_is_read_on_before_those_that_came_after_it() {
        use super::super::listen::{arrived, world_client, world_listener_under};
        use super::super::sim::in_one_order;
        const LINKS: usize = 6;
        const PLACES: usize = 2;
        const ROUNDS: u8 = 3 * (LINKS as u8 + PLACES as u8);
        const CALL_MS: u64 = 200;
        const KEY: &str = "demo/lq/a";
        /// Reads that find everything the links brought.
        fn reads(sim: &Sim, engine: &IpEngine) {
            for _ in 0..4 * LINKS {
                sim.turn();
                let _ = SessionDrive::read(engine, false);
            }
        }
        for waiter in [0, LINKS - 1] {
            in_one_order(move |sim| {
                let (engine, endpoint) = world_listener_under(
                    sim,
                    SESSION_HOST,
                    |config| {
                        config.max_faces = LINKS;
                        config.lease_ms = 600_000;
                        config.limits = super::super::entity_tables::lowered(|l| {
                            l.select_max_pending_replies(Quota::at_most(PLACES))
                        });
                    },
                    super::super::delivering_locally,
                );
                let peers: Vec<_> = (0..LINKS)
                    .map(|at| {
                        let id = u8::try_from(at).expect("a few links");
                        arrived(sim, &engine, at + 1, || {
                            world_client(sim, &endpoint, 3 + id, 0xc0 + id)
                        })
                    })
                    .collect();
                let own = keeping(&engine, "demo/lq/**", None);
                let kept: Vec<_> = (peers.iter())
                    .map(|peer| keeping(peer.holder(), "demo/lq/**", None))
                    .collect();
                reads(sim, &engine);

                // Each call tells the test it runs, then waits to be let go on.
                let (running, go) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
                let free = Arc::new(AtomicBool::new(false));
                let mut opts = get_for(Locality::Any);
                opts.timeout_ms = 600_000;
                let (issued, seen) = {
                    let (running, go, free) = (running.clone(), go.clone(), free.clone());
                    let clock = sim.clock();
                    ask_seen(&engine, KEY, &opts, move |_| {
                        clock.advance_ms(CALL_MS);
                        if !free.load(Ordering::SeqCst) {
                            running.unpark();
                            go.park();
                        }
                    })
                };
                assert!(issued.is_ok(), "{issued:?}");
                reads(sim, &engine);
                let kept: Vec<QueryRow> = (kept.iter())
                    .map(|kept| (kept.lock().unwrap()).expect("CONTROL: every peer is asked"))
                    .collect();
                let answer = |link: usize, number: u8| {
                    (peers[link].reply_query(
                        kept[link],
                        KEY,
                        &(&AnswerParts::keyed(KEY, &[link as u8, number])).into(),
                        wz_session_core::query_sink::ReplyFrom::default(),
                    ))
                    .expect("the peer's answer is taken");
                };

                let session: &IpEngine = &engine;
                let held = own.lock().unwrap().take().expect("the query is kept");
                scope(|threads| {
                    let replier = threads.spawn(move || answer_own(session, held));
                    running.park();
                    let others: Vec<_> = (0..LINKS).filter(|&link| link != waiter).collect();
                    for &link in &others[..PLACES] {
                        answer(link, 0);
                    }
                    reads(sim, session);
                    for number in 0..ROUNDS {
                        answer(waiter, number);
                    }
                    reads(sim, session);
                    assert!(
                        seen.replies().len() == 1 && session.links_behind() == 1,
                        "CONTROL: its peer's link waits, and it alone"
                    );
                    for round in 1..=ROUNDS {
                        for &link in &others {
                            answer(link, round);
                        }
                        go.unpark();
                        running.park();
                        reads(sim, session);
                    }
                    free.store(true, Ordering::SeqCst);
                    go.unpark();
                    replier.join();
                });
                let every = 1 + PLACES + usize::from(ROUNDS) * LINKS;
                for _ in 0..every {
                    if seen.replies().len() == every {
                        break;
                    }
                    reads(sim, session);
                }

                let handed: Vec<_> = seen.replies().into_iter().map(|(_, value)| value).collect();
                assert_eq!(handed.len(), every, "every answer, and the session's own");
                let turns_of = |link: usize| {
                    (handed.iter().enumerate().skip(1))
                        .filter(move |(_, value)| usize::from(value[0]) == link)
                        .map(|(turn, value)| (turn, value[1]))
                };
                for link in 0..LINKS {
                    assert!(
                        turns_of(link).map(|(_, number)| number).is_sorted(),
                        "{link}: in the order its peer said them: {handed:?}"
                    );
                }
                let turns: Vec<_> = turns_of(waiter).map(|(turn, _)| turn).collect();
                assert_eq!(turns[0], 1 + PLACES, "the first room is its: {handed:?}");
                assert!(
                    (turns.windows(2)).all(|two| two[1] - two[0] <= LINKS + PLACES),
                    "no link's second answer before it: {handed:?}"
                );
                engine.release_query(held);
            });
        }
    }

    /// A reply's call runs on one thread while another's step passes its get's deadline, every
    /// schedule of the two: the end is left to that call, whose thread hands the get its timeout once
    /// it returned and lets the row go. Each call is made by the one hand-out of the session's rows.
    /// The CONTROL is the reply, handed and its call still running when the deadline passes. Turned
    /// red by a timeout handed beside the running call (`SessionTables::take_get`), by one lost, or by
    /// a get's call made by a body of its own (the one hand-out's count short of the two calls).
    #[test]
    fn a_gets_end_beside_its_running_reply_lets_the_row_go_with_the_last_call() {
        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_delivering();
            settle(sim, &router, &engine, Command::Silence);
            let kept = keeping(&engine, "demo/lq/**", None);
            let asked = sim.clock().now_us();
            // The reply's call tells the test it runs, then waits to be let go on.
            let (running, go) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
            let mut opts = get_for(Locality::SessionLocal);
            opts.timeout_ms = 300;
            let (issued, seen) = {
                let (running, go) = (running.clone(), go.clone());
                ask_seen(&engine, "demo/lq/a", &opts, move |reply| {
                    if reply.kind == ReplyKind::Put {
                        running.unpark();
                        go.park();
                    }
                })
            };
            assert_eq!(issued, Ok(1));
            let held = kept
                .lock()
                .unwrap()
                .take()
                .expect("the queryable kept the query");
            let walks = engine.takes.hand_outs.load(Ordering::SeqCst);
            let session: &IpEngine = &engine;
            scope(|threads| {
                let replier = threads.spawn(move || {
                    session.reply_query(
                        held,
                        "demo/lq/a",
                        &(&AnswerParts::keyed("demo/lq/a", b"racing")).into(),
                        wz_session_core::query_sink::ReplyFrom::default(),
                    )
                });
                running.park();
                sim.steps_with_time(&engine, 10, "the deadline", || {
                    sim.clock().now_us().saturating_sub(asked) >= 350_000
                });
                assert_eq!(
                    seen.replies(),
                    [(ReplyKind::Put, b"racing".to_vec())],
                    "nothing beside the reply's call"
                );
                assert_eq!(
                    seen.dropped(),
                    0,
                    "the row stands while the reply's call runs"
                );
                go.unpark();
                replier.join().expect("the reply is taken");
            });
            assert_eq!(
                seen.replies(),
                [
                    (ReplyKind::Put, b"racing".to_vec()),
                    (ReplyKind::Err, b"Timeout".to_vec())
                ],
                "the timeout after it"
            );
            assert_eq!(seen.dropped(), 1, "let go of after them, once");
            assert_eq!(
                engine.takes.hand_outs.load(Ordering::SeqCst) - walks,
                2,
                "the reply's call and the end's, each by the one hand-out"
            );
            engine.release_query(held);
            sim.rest(&engine);
            assert_eq!(seen.replies().len(), 2, "nothing after the end");
        });
    }
}
