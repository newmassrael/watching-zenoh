// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a write filter lets through before the peers of the session have told all they hold: a peer
//! that has not said so may hold a match it is still to tell of, so a put is sent and a get asked,
//! where zenoh-pico's filter holds the first ones back and answers them as sent (the cell
//! `z_publisher_put 0 scene-untold-peer` and the cell `z_querier_get 0 scene-untold-peer`). A peer says so
//! by the Final of the filter's own Interest or by that of its initial declarations;
//! from then on the filter holds back what nobody declared a match for. What a matching status
//! says is of the declarations heard alone.
//!
//! The stand-in answers no Interest on its own here (`Command::MuteInterests`), so each test says
//! when it ends an answer (`Command::EndAnswer`), and is met over a stream: over a link that may lose
//! a declaration no end tells all (`FaceRow::loses_unseen`).

use wz_capi_port::{FanoutError, FilterId, FilterPlane, FilteredPut, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SendWithoutLink;

use super::sim::{IpEngine, Sim, StandIn};
use super::Command;
use crate::CoopConfig;

/// The seed every test here runs on: the session's and the stand-in's entropy.
const SEED: u64 = 0x5eed_0701;

/// The key a peer declares its match on.
const KEY: &str = "demo/untold/key";
/// A key no peer declares anything on.
const OTHER: &str = "demo/untold/other";

/// Each plane the build has a filter count: the subscribers a put is for and, where it asks or
/// answers, the queryables a get is for.
const PLANES: &[FilterPlane] = &[
    FilterPlane::Subscribers,
    #[cfg(any(feature = "query", feature = "queryable"))]
    FilterPlane::Queryables {
        complete_required: false,
    },
];

/// The filter of an entity on `key` whose writes go to the peers alone, which asks them its
/// Interest where `asks`.
fn filter_on(engine: &IpEngine, plane: FilterPlane, key: &'static str, asks: bool) -> FilterId {
    engine
        .declare_write_filter(
            plane,
            key,
            &WireKey::literal(),
            asks.then_some(InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a row is free")
        .id
}

/// A stand-in that ends no answer of its own, once `engine` has a link to it.
fn quiet(sim: &Sim, router: &StandIn, engine: &IpEngine) {
    router.send(Command::MuteInterests);
    sim.rest(engine);
}

/// The id of the last Interest the stand-in read, once the session has nothing left to tell it.
fn asked(sim: &Sim, router: &StandIn, engine: &IpEngine) -> u64 {
    sim.rest(engine);
    router
        .seen(|seen| seen.interest_ids.last().copied())
        .expect("the filter's Interest arrived")
}

/// What one put through `filter` answers, and how many Pushes it brought the stand-in.
fn put(sim: &Sim, router: &StandIn, engine: &IpEngine, filter: FilterId) -> (FilteredPut, usize) {
    let params = wz_session_core::publish_options::PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    let before = router.seen(|seen| seen.pushes);
    let answer = engine.put_plain_filtered(filter, b"v", &params);
    sim.rest(engine);
    (answer, router.seen(|seen| seen.pushes) - before)
}

/// A publisher's put goes to a peer that has not ended its answer to the publisher's Interest,
/// however long the peer leaves it so, and is held back from the end on while nobody subscribed; a
/// subscriber declared after it lets the put through again. No matching status is told by a
/// put let through: the filter matches once the subscriber is declared and not before. Turned red by a
/// filter that holds back until a match is declared (`SessionTables::write_filter_row_answer`), by
/// an end that is not kept of the face it came from (`SessionTables::filter_answered`) or moves no
/// verdict, or by a status that counts a peer that has not told (`SessionTables::write_filter_open`).
#[test]
fn a_put_goes_to_a_peer_until_it_ended_its_answer() {
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    quiet(&sim, &router, &engine);
    let filter = filter_on(&engine, FilterPlane::Subscribers, KEY, true);
    let sent = (FilteredPut::Sent(Ok(0)), 1);
    let put = || put(&sim, &router, &engine, filter);
    assert_eq!(put(), sent, "right after its declaration");
    let interest = asked(&sim, &router, &engine);
    sim.advance_ms(60);
    sim.rest(&engine);
    assert_eq!(put(), sent, "the peer read the Interest and ends no answer");
    assert!(engine.write_filter_active(filter), "nobody matches");

    router.send(Command::EndAnswer(interest));
    sim.rest(&engine);
    assert_eq!(put(), (FilteredPut::Suppressed, 0), "it told of nobody");
    assert!(engine.write_filter_active(filter));

    router.send(Command::DeclareSubscriber(1, KEY));
    sim.rest(&engine);
    assert_eq!(put(), sent, "it subscribed");
    assert!(!engine.write_filter_active(filter));
}

/// The filters of either plane let through what a peer that has not ended its answer may match, and
/// hold back once it ended with nothing declared. The CONTROL is another filter's Interest, whose end
/// tells nothing of this one. Turned red by a plane that is judged by its declarations alone, or by an
/// end taken for that of every filter (`SessionTables::filter_answered`).
#[test]
fn only_the_end_of_a_filters_own_answer_has_it_hold_back() {
    for &plane in PLANES {
        let sim = Sim::new(SEED);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config());
        quiet(&sim, &router, &engine);
        let control = filter_on(&engine, plane, OTHER, true);
        let others = asked(&sim, &router, &engine);
        let filter = filter_on(&engine, plane, KEY, true);
        let own = asked(&sim, &router, &engine);
        assert_ne!(own, others, "CONTROL: each asks its own");
        let held = || [filter, control].map(|filter| engine.holds_back(filter));
        assert_eq!(held(), [false, false], "{plane:?}");
        router.send(Command::EndAnswer(others));
        sim.rest(&engine);
        assert_eq!(held(), [false, true], "{plane:?}: the other's end");
        router.send(Command::EndAnswer(own));
        sim.rest(&engine);
        assert_eq!(held(), [true, true], "{plane:?}: its own");
    }
}

/// A put through a filter that asked an Interest is held back once the peer ended its initial
/// declarations, though it never ends an answer: zenoh-pico's unicast peer answers no Interest and
/// ends those alone. A subscriber it declares later lets the put through. Turned red by a filter that
/// waits for the end of its own answer alone (`registry::face_told_all`), which sends such a peer
/// every put for good.
#[test]
fn a_put_is_held_back_from_a_peer_that_ends_its_first_declarations_alone() {
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    quiet(&sim, &router, &engine);
    let filter = filter_on(&engine, FilterPlane::Subscribers, KEY, true);
    let sent = (FilteredPut::Sent(Ok(0)), 1);
    let put = || put(&sim, &router, &engine, filter);
    assert_eq!(put(), sent, "it told nothing yet");
    router.send(Command::FinishInitial);
    sim.rest(&engine);
    assert_eq!(put(), (FilteredPut::Suppressed, 0), "it told of nobody");
    router.send(Command::DeclareSubscriber(1, KEY));
    sim.rest(&engine);
    assert_eq!(put(), sent, "it subscribed");
}

/// A filter that asks the peers no Interest, as a peer's of peers alone, is told all by the end of
/// their initial declarations: it holds nothing back before and what nobody declared after. Turned red
/// by a filter that waits for the end of an Interest it never asked (`SessionTables::told_all`).
#[test]
fn a_filter_that_asks_nothing_holds_back_once_the_first_declarations_ended() {
    for &plane in PLANES {
        let sim = Sim::new(SEED);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config());
        quiet(&sim, &router, &engine);
        let filter = filter_on(&engine, plane, KEY, false);
        sim.rest(&engine);
        assert!(!engine.holds_back(filter), "{plane:?}: before");
        router.send(Command::FinishInitial);
        sim.rest(&engine);
        assert!(engine.holds_back(filter), "{plane:?}: after");
    }
}

/// The puts after a first one that found the session held go to a peer that has not told, as that one
/// did: it is judged by none, its filter having no word yet, and the word the next has written holds
/// nothing back until the peer ended its answer. None is counted as held back before. The CONTROL is
/// the put after the end, held back and counted. Turned red by a word that holds back what the first
/// put, unjudged, was let through with (`Session::way_judged_first`,
/// `SessionTables::write_filter_row_answer`).
#[cfg(feature = "threads")]
#[test]
fn the_puts_after_one_that_found_the_session_held_go_as_it_did() {
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    quiet(&sim, &router, &engine);
    let filter = filter_on(&engine, FilterPlane::Subscribers, KEY, true);
    let params = wz_session_core::publish_options::PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    engine.count_a_hold(|| {
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &params),
            FilteredPut::NotPlain,
            "judged by none, for its door to make again"
        );
        assert!(!engine.holds_back(filter), "its door is told to send it");
    });
    let sent = (FilteredPut::Sent(Ok(0)), 1);
    for at in 1..=3 {
        assert_eq!(put(&sim, &router, &engine, filter), sent, "put {at}");
    }
    assert_eq!(engine.held_back_puts(), 0);
    let interest = asked(&sim, &router, &engine);
    router.send(Command::EndAnswer(interest));
    sim.rest(&engine);
    assert_eq!(
        put(&sim, &router, &engine, filter),
        (FilteredPut::Suppressed, 0),
        "CONTROL: told"
    );
    assert_eq!(engine.held_back_puts(), 1);
}

/// A link that comes up again is of a peer that has told nothing: a put its peer's end had held back
/// is refused while the session has no link, sent on the new one, and held back again once the new
/// peer ended its own answer. Turned red by an answer kept past the link it came over
/// (`SessionTables::forget_answers`), or by a session with no link that judges a write by what its
/// last link left (`Declarations::write_verdicts_at`).
#[test]
fn a_peer_met_again_has_told_nothing() {
    let sim = Sim::new(SEED);
    let router = sim.stream_stand_in();
    let config = sim.stream_config().with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    });
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_send_without_link(SendWithoutLink::Refuse)
        .expect("the test build's domain holds every value");
    let engine = sim.open_ip_under(config, policy);
    quiet(&sim, &router, &engine);
    let filter = filter_on(&engine, FilterPlane::Subscribers, KEY, true);
    let interest = asked(&sim, &router, &engine);
    router.send(Command::EndAnswer(interest));
    sim.rest(&engine);
    assert_eq!(
        put(&sim, &router, &engine, filter),
        (FilteredPut::Suppressed, 0),
        "CONTROL: told"
    );

    router.send(Command::Close);
    sim.steps_until(&engine, 0, "the link to be lost", || engine.faces_up() == 0);
    drop(router);
    let params = wz_session_core::publish_options::PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    assert_eq!(
        engine.put_plain_filtered(filter, b"v", &params),
        FilteredPut::Sent(Err(FanoutError::LinkLost)),
        "no link"
    );

    let router = sim.stream_stand_in();
    // Told before the session reads that the link is up, and so before it asks anything.
    sim.steps_with_time(&engine, 10, "the router's session to stand", || {
        router.established()
    });
    router.send(Command::MuteInterests);
    sim.steps_with_time(&engine, 10, "the link to come up again", || {
        engine.faces_up() == 1
    });
    let sent = (FilteredPut::Sent(Ok(0)), 1);
    assert_eq!(put(&sim, &router, &engine, filter), sent, "met again");
    let interest = asked(&sim, &router, &engine);
    router.send(Command::EndAnswer(interest));
    sim.rest(&engine);
    assert_eq!(
        put(&sim, &router, &engine, filter),
        (FilteredPut::Suppressed, 0),
        "told again"
    );
}

/// A querier declared, listened to and asked for on one thread as another reads what the peer
/// declares, every schedule of the two run by the model checker.
#[cfg(all(
    feature = "threads",
    feature = "model",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "local-queryable"
))]
mod searches {
    use super::super::sim::every_schedule;
    use super::super::CatchAll;
    use super::*;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;
    use wz_capi_port::{MatchingSink, SessionDrive};
    use wz_host_sync::model::scope;
    use wz_host_sync::Mutex;

    /// The filters of queriers on keys of their own, each with a matching listener on it, declared
    /// while another thread reads the peer's subscribers, its queryable on a key that meets them all
    /// and the end of its first declarations: in every schedule each filter lets a get through at the
    /// end and each listener was told so, once. The CONTROL is that the queryable was read before a
    /// filter was declared in some schedules and after it in others. Turned red by a filter whose
    /// kept answer stands past the count the peers' declarations moved to
    /// (`WriteFilterRow::kept_answer`), or by one judged by neither the hold that declared it nor the
    /// one that read the queryable.
    #[test]
    fn a_querier_declared_beside_the_peers_queryable_matches_it() {
        const KEYS: [&str; 3] = ["demo/door/0", "demo/door/1", "demo/door/2"];
        let plane = FilterPlane::Queryables {
            complete_required: false,
        };
        // The counts of unmatched filters met, a bit for each: a word of no run's, over all of them.
        let met = Arc::new(AtomicU8::new(0));
        let into = met.clone();
        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            router.send(Command::MuteInterests);
            sim.rest(&engine);
            router.send(Command::DeclareSubscriber(1, "demo/other/0"));
            router.send(Command::DeclareQueryable(2, "demo/door/*", false));
            router.send(Command::FinishInitial);
            router.turn_alone();
            let told: Arc<Mutex<Vec<(usize, bool)>>> = Arc::default();
            let declare = |at: usize| {
                let filter = engine
                    .declare_write_filter(
                        plane,
                        KEYS[at],
                        &WireKey::literal(),
                        None,
                        Locality::Remote,
                        None,
                    )
                    .expect("a row is free")
                    .id;
                let told = told.clone();
                engine
                    .declare_filter_matching_listener(
                        filter,
                        MatchingSink::shared(move |matches| told.lock().push((at, matches))),
                    )
                    .expect("a row is free");
                (filter, engine.write_filter_active(filter))
            };
            let filters = scope(|threads| {
                let reader = threads.spawn(|| {
                    for _ in 0..4 {
                        SessionDrive::step_once(&*engine, 0)
                            .expect("a session without its read task steps");
                    }
                });
                let filters = [0, 1, 2].map(declare);
                reader.join();
                filters
            });
            sim.rest(&engine);
            let unmatched = filters.iter().filter(|(_, unmatched)| *unmatched).count();
            into.fetch_or(1 << unmatched, Ordering::Relaxed);
            for (at, (filter, _)) in filters.into_iter().enumerate() {
                assert!(!engine.write_filter_active(filter), "filter {at} matches");
                assert!(!engine.write_filter_holds_back(filter), "filter {at} sends");
            }
            let mut told = told.lock().clone();
            told.sort_unstable();
            assert_eq!(told, [(0, true), (1, true), (2, true)]);
        });
        let met = met.load(Ordering::Relaxed);
        assert!(
            met.count_ones() > 1,
            "CONTROL: the counts of filters unmatched as they were declared, by bit: {met:#b}"
        );
    }
}
