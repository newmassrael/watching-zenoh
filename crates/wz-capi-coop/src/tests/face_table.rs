// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session on two faces: it opens to one router and dials a second beside it
//! ([`Engine::attach_face`]), so what the session declares, publishes and asks reaches both, what
//! each router declares counts, and a query is answered to the router it came from. The session
//! has one face everywhere else in these tests; these are what the face table decides with two.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list, its two
//! routers the world's stand-ins.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::Ordering;
#[cfg(feature = "key-matching-listener")]
use std::sync::{Arc, Mutex};

#[cfg(feature = "key-matching-listener")]
use wz_capi_port::FilterPlane;
#[cfg(feature = "push")]
use wz_capi_port::SubscriberSink;
use wz_capi_port::{GetOutcome, Refusal, SessionDrive, WireKey};
#[cfg(feature = "key-matching-listener")]
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
#[cfg(feature = "push")]
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::query_mode::ConsolidationMode;
use wz_session_core::reply_sink::ReplyKind;
use wz_session_core::session_settings::{LIMITS_LENT, POLICY_LENT};
#[cfg(feature = "push")]
use wz_session_core::sink::SampleRef;

use super::get::{ask, ask_told, remote_get, settle};
use super::sim::{each_seed, IpEngine, Sim};
use super::{CatchAll, Command};
use crate::EngineHold;

/// The second router is another node: a session holds one face for each zid, and two routers of
/// one zid would be the one node dialled twice (`tests::one_face`).
const SECOND_ROUTER_ZID: u8 = 0xc4;

/// Where the world's second stand-in accepts, beside the first's address.
const SECOND_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);

/// A session of `sim` opened to its stand-in, which then dials the second, at [`SECOND_AT`], as a
/// face of its own and waits for both links to complete their handshakes.
fn on_two_faces(sim: &Sim) -> EngineHold<IpEngine> {
    let engine = sim.open_ip(sim.config());
    engine
        .attach_face(&format!("udp/{SECOND_AT}"))
        .expect("the second stand-in is dialled");
    sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
    engine
}

/// The session has one place of the policies and the limits it runs under, those its open was
/// handed: its engine reads them there, and so does the link of each of its faces, the one dialled
/// after the open too. Turned red by a link that keeps a copy, or by an open that keeps the
/// build's values.
#[test]
fn every_link_reads_the_sessions_one_place_of_its_settings() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::Held);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::Held);
        let mut config = sim.config();
        let policy = super::delivering_locally(&config);
        let limits = super::entity_tables::lowered(|limits| {
            limits.select_max_pending_finals(Quota::at_most(2))
        });
        config.limits = limits;
        let engine = sim.open_ip_under(config, policy);
        engine
            .attach_face(&format!("udp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);

        let (own, of_links) = engine.settings_read();
        // SAFETY: the session is open, and what it reads its settings by lives as long.
        let (own_policy, own_limits) = unsafe { (&*own.0, &*own.1) };
        assert_eq!(*own_policy, policy, "seed {seed:#x}");
        assert_eq!(*own_limits, limits, "seed {seed:#x}");
        assert_eq!(of_links.len(), 2, "seed {seed:#x}");
        for link in of_links {
            // SAFETY: as above; both faces are up.
            assert_eq!(unsafe { &*link.0 }, own_policy, "seed {seed:#x}");
            // SAFETY: as above.
            assert_eq!(unsafe { &*link.1 }, own_limits, "seed {seed:#x}");
            assert_eq!(link.0 == own.0, POLICY_LENT, "seed {seed:#x}");
            assert_eq!(link.1 == own.1, LIMITS_LENT, "seed {seed:#x}");
        }
    });
}

/// A subscriber declared before the second face came up is told to its router by the replay; one
/// declared after is told to both; and a put reaches both routers.
#[test]
#[cfg(feature = "push")]
fn a_declaration_and_a_put_reach_every_face() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::Held);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(sim.config());
        let subscribe = |keyexpr: &str| {
            engine.declare_entity_on_wire(
                keyexpr,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
        };
        subscribe("demo/early/**").expect("a session with ids left declares");
        sim.reads_until(&engine, "the first router to see it", || {
            first.seen(|s| s.declares) >= 1
        });
        assert_eq!(
            second.seen(|s| s.declares),
            0,
            "CONTROL: the second router is not yet a face"
        );

        engine
            .attach_face(&format!("udp/{SECOND_AT}"))
            .expect("the second router is dialled");
        sim.reads_until(&engine, "the replay to tell the second router", || {
            second.seen(|s| s.declares) >= 1
        });

        let (before_first, before_second) =
            (first.seen(|s| s.declares), second.seen(|s| s.declares));
        subscribe("demo/late/**").expect("a session with ids left declares");
        sim.reads_until(&engine, "both routers to see the later one", || {
            first.seen(|s| s.declares) > before_first && second.seen(|s| s.declares) > before_second
        });

        engine
            .publish_on_wire_all(
                "demo/p",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the links carry");
        sim.reads_until(&engine, "both routers to receive the put", || {
            [&first, &second]
                .iter()
                .all(|router| router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/p")))
        });
    });
}

/// A get is one leg for each face, each carrying the get's one request id, and both legs hand
/// their replies to the get's one callback: the get is over with the last face's Final and not
/// before it. The second stand-in is held while the first answers, so the first face's reply and
/// Final are read with the second's owed; that the get stands then is the CONTROL. Turned red by a
/// get that ends with the first Final it reads (a face's leg ending the get's row), by a leg that
/// mints a callback of its own, or by a leg asked under an id its face numbers itself.
#[test]
fn a_get_is_asked_of_every_face_and_ends_with_the_last_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::None);
        let engine = sim.open(sim.config());
        engine
            .attach_face(&format!("udp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.steps_until(&engine, 0, "both faces to be up", || engine.faces_up() == 2);
        settle(
            &sim,
            &first,
            &engine,
            Command::Answer("demo/g/**", b"from-first"),
        );
        settle(
            &sim,
            &second,
            &engine,
            Command::Answer("demo/g/**", b"from-second"),
        );

        second.freeze();
        // Both faces answer on the asked key: with no consolidation each answer is handed as it
        // comes, where the default (latest) holds them to the get's end and keeps one.
        let opts = remote_get().with_consolidation(ConsolidationMode::None);
        let (issued, leg) = ask(&engine, "demo/g/a", &opts, None);
        assert_eq!(issued, Ok(2), "one leg for each face");
        sim.reads_until(&engine, "the first face's reply", || {
            !leg.lock().unwrap().replies.is_empty()
        });
        sim.rest(&engine);
        {
            let leg = leg.lock().unwrap();
            assert_eq!(payloads(&leg.replies), [b"from-first".to_vec()]);
            assert!(
                !leg.ended,
                "CONTROL: the first face's Final is read and the second's is owed"
            );
        }

        second.thaw();
        sim.reads_until(&engine, "the get to end", || leg.lock().unwrap().ended);
        let leg = leg.lock().unwrap();
        assert_eq!(
            payloads(&leg.replies),
            [b"from-first".to_vec(), b"from-second".to_vec()],
            "each face's answer reached the get"
        );
        assert_eq!(leg.minted, 1, "one callback for the get's two legs");
        let asked = first.seen(|s| s.request_ids.clone());
        assert_eq!(asked.len(), 1, "the first stand-in was asked once");
        assert_eq!(
            second.seen(|s| s.request_ids.clone()),
            asked,
            "both legs carry the get's one request id"
        );
    });
}

/// A get past the session's table of pending gets is refused before its walk of the faces: no
/// face is asked, and its callback is told it was refused once and dropped once, in the call. The
/// CONTROL is the first get, which takes the table's one row and asks both faces. Turned red by a
/// leg written before the get's row is taken (`SessionTables::reserve_get` in
/// `Session::issue_order`): a stand-in sees a second request.
#[test]
fn a_get_refused_for_want_of_a_row_asks_no_face_and_ends_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::None);
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_queries(Quota::at_most(1)));
        let engine = sim.open(sim.config().under(limits));
        engine
            .attach_face(&format!("udp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.steps_until(&engine, 0, "both faces to be up", || engine.faces_up() == 2);
        settle(&sim, &first, &engine, Command::Silence);
        settle(&sim, &second, &engine, Command::Silence);

        let (issued, _held) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(
            issued,
            Ok(2),
            "CONTROL: the one row holds a get of both faces"
        );
        sim.reads_until(&engine, "both stand-ins to be asked", || {
            [&first, &second]
                .iter()
                .all(|router| router.seen(|s| s.request_ids.len()) == 1)
        });

        let (refused, told) = ask_told(&engine, "demo/g/b", &remote_get(), None);
        assert_eq!(
            refused,
            Err(Refusal::TableFull),
            "refused for want of a row"
        );
        assert!(told.dropped(), "its callback was dropped once, in the call");
        assert_eq!(told.end(), Some(GetOutcome::Refused));
        assert_eq!(told.ends(), 1, "told its end once");
        assert_eq!(
            told.after_drop.load(Ordering::SeqCst),
            0,
            "told before the drop"
        );
        sim.rest(&engine);
        for router in [&first, &second] {
            assert_eq!(
                router.seen(|s| s.request_ids.len()),
                1,
                "no face was asked the refused get"
            );
        }
    });
}

/// A get finds the faces it is asked of in one walk of them, however many they are, and asks each
/// once. The CONTROL is the get's end, each face having answered it. Turned red by a walk made
/// again for each face after the first (`Session::issue_order`).
#[test]
fn a_get_of_two_faces_finds_both_in_one_walk() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::None);
        let engine = sim.open(sim.config());
        engine
            .attach_face(&format!("udp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.steps_until(&engine, 0, "both faces to be up", || engine.faces_up() == 2);
        settle(
            &sim,
            &first,
            &engine,
            Command::Answer("demo/g/**", b"first"),
        );
        settle(
            &sim,
            &second,
            &engine,
            Command::Answer("demo/g/**", b"second"),
        );

        let walks = || engine.takes.get_face_walks.load(Ordering::Relaxed);
        let before = walks();
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(2), "a leg for each face");
        assert_eq!(walks() - before, 1, "both faces found in one walk");
        sim.reads_until(&engine, "CONTROL: the get to end", || {
            leg.lock().unwrap().ended
        });
        for router in [&first, &second] {
            assert_eq!(
                router.seen(|s| s.request_ids.len()),
                1,
                "each face was asked once"
            );
        }
    });
}

/// The payloads of `replies`, sorted: what reached a get from faces whose order the world draws.
fn payloads(replies: &[(ReplyKind, String, Vec<u8>)]) -> Vec<Vec<u8>> {
    let mut payloads: Vec<Vec<u8>> = replies.iter().map(|(_, _, p)| p.clone()).collect();
    payloads.sort();
    payloads
}

/// A write filter and a matching listener count what the peers of EVERY face declare: the filter
/// lets writes through and the listener says it matches while either router holds a queryable, and
/// goes back only when the last one lets go. A listener that read the face whose declaration just
/// changed alone would flip to "no match" when the first router retracted.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_filter_and_a_listener_count_the_peers_of_every_face() {
    use super::sim::STAND_IN_AT;
    use super::ROUTER_ZID;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // Each link brings what its router says once: what one did not declare it does not hold.
        let [first, second] = [(STAND_IN_AT, ROUTER_ZID), (SECOND_AT, SECOND_ROUTER_ZID)]
            .map(|(at, zid)| sim.tcp_stand_in(at, zid, CatchAll::None));
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        engine
            .attach_face(&format!("tcp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
        let plane = FilterPlane::Queryables {
            complete_required: false,
        };
        let told = Arc::new(Mutex::new(Vec::new()));
        let into = told.clone();
        engine
            .declare_matching_listener(
                plane,
                "demo/m/x",
                wz_capi_port::MatchingSink::shared(move |matching| {
                    into.lock().unwrap().push(matching)
                }),
                false,
            )
            .expect("a session with rows left declares");
        let filter = engine
            .declare_write_filter(
                plane,
                "demo/m/x",
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some("demo/m/x"),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        sim.reads_until(&engine, "both routers to see the Interest", || {
            first.seen(|s| s.interests) >= 1 && second.seen(|s| s.interests) >= 1
        });
        // Both ended their answers to it.
        sim.rest(&engine);
        assert!(
            engine.write_filter_holds_back(filter),
            "CONTROL: no peer holds a queryable yet"
        );

        first.send(Command::DeclareQueryable(1, "demo/m/**", false));
        sim.reads_until(&engine, "the listener to match", || {
            *told.lock().unwrap() == [true]
        });
        assert!(!engine.write_filter_holds_back(filter));

        second.send(Command::DeclareQueryable(1, "demo/m/**", false));
        sim.rest(&engine);
        assert_eq!(*told.lock().unwrap(), [true], "a second match is no flip");

        first.send(Command::UndeclareQueryable(1));
        sim.rest(&engine);
        assert_eq!(
            *told.lock().unwrap(),
            [true],
            "the first router let go and the second still holds its queryable"
        );
        assert!(!engine.write_filter_holds_back(filter));

        second.send(Command::UndeclareQueryable(1));
        sim.reads_until(&engine, "the listener to stop matching", || {
            *told.lock().unwrap() == [true, false]
        });
        assert!(engine.write_filter_holds_back(filter));
    });
}

/// A query is answered to the router it came in on: the second router asks, and only it hears the
/// reply and the Final. A face that is lost takes only its own declarations with it, and the
/// session goes on over the other.
#[test]
fn a_query_is_answered_to_its_face_and_a_lost_face_leaves_the_other() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::None);
        let engine = on_two_faces(&sim);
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
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            query.keyexpr,
                            b"mine",
                        ))
                        .expect("a reply on the query's own key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.reads_until(&engine, "both routers to see the queryable", || {
            first.seen(|s| s.declares) >= 1 && second.seen(|s| s.declares) >= 1
        });

        second.send(Command::Query(7, "demo/q/a"));
        sim.reads_until(&engine, "the reply and the final", || {
            second.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(second.seen(|s| s.answers.clone()), ["reply", "final"]);
        assert!(
            first.seen(|s| s.answers.is_empty()),
            "the router that asked nothing was answered nothing"
        );

        // The router that was dialled FIRST asks while both links stand: its query arrives on the
        // older link, not the one dialled last, and is answered to it.
        first.send(Command::Query(8, "demo/q/b"));
        sim.reads_until(&engine, "the first router to be answered", || {
            first.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(first.seen(|s| s.answers.clone()), ["reply", "final"]);
        assert_eq!(
            second.seen(|s| s.answers.len()),
            2,
            "and the second router was told nothing of it"
        );

        second.send(Command::Close);
        drop(second);
        sim.reads_until(&engine, "the second face to be lost", || {
            engine.faces_up() == 1
        });
        assert!(
            SessionDrive::read(&*engine, false).is_ok(),
            "the session goes on over the face that is left"
        );
        first.send(Command::Query(9, "demo/q/c"));
        sim.reads_until(&engine, "the first router to be answered again", || {
            first.seen(|s| s.answers.len()) >= 4
        });
        assert_eq!(
            first.seen(|s| s.answers.clone()),
            ["reply", "final", "reply", "final"]
        );
    });
}

/// A token that stands told on the one link, asked twice, is owed as a second link comes up beside it
/// and until that link's paced replay comes to it, then stands told on both. Turned red by an answer
/// a token's row keeps past the coming of a link beside the one it was read at
/// (`StandsNote::kept`).
#[cfg(all(feature = "link-sets", feature = "liveliness"))]
#[test]
fn a_token_told_on_one_link_is_owed_as_a_second_comes_up() {
    use super::declaration_pace::{snapshots, INTERVAL_MS};
    use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing};

    let (policy, limits) = snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _first = sim.stand_in(CatchAll::None);
        let _second = sim.stand_in_as(SECOND_AT, SECOND_ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip_under(sim.config().under(limits), policy);
        let rows = ["demo/t/1", "demo/t/2"].map(|key| {
            engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("a session with ids left declares")
                .id
        });
        let state = || engine.token_state(rows[1]).expect("the token stands");
        sim.steps_with_time(
            &engine,
            INTERVAL_MS as u32,
            "the one link to be told",
            || {
                let state = state();
                state.told != 0 && !state.owed
            },
        );
        let one = state();
        assert_eq!(state(), one, "seed {seed:#x}: asked again");
        // Kept where the faces' set is one word, which is all the room of a row holds.
        #[cfg(all(not(wz_told_at_once), target_pointer_width = "64"))]
        assert_eq!(
            engine.token_note(rows[1]),
            (crate::arena::FACE_SLOT_WORDS == 1).then_some(one.told),
            "seed {seed:#x}: CONTROL: the row keeps the answer"
        );

        engine
            .attach_face(&format!("udp/{SECOND_AT}"))
            .expect("the second stand-in is dialled");
        sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
        for _ in 0..2 {
            let owed = state();
            assert!(owed.owed, "seed {seed:#x}: the second link: {owed:?}");
            assert_eq!(owed.told, one.told, "seed {seed:#x}: the first link");
        }
        sim.steps_with_time(
            &engine,
            INTERVAL_MS as u32,
            "the second link to be told",
            || !state().owed,
        );
        let both = state();
        assert!(
            both.told_unnamed || both.told & !one.told != 0,
            "seed {seed:#x}: told on the second link too: {both:?}"
        );
    });
}
