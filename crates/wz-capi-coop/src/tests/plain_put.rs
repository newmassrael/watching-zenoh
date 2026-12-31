// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a plain put through a publisher's write filter costs the session: the takes of its lock and
//! the searches of what its peers declared, counted through the engine's test seams
//! (`Session::takes`, `Session::peer_looks`). Each test runs in the simulated world (`tests::sim`)
//! under each seed of its list; those of two threads (`searches`) under every schedule the model
//! checker runs of them.

use std::sync::atomic::Ordering;

#[cfg(wz_prepared_puts)]
use wz_capi_port::BatchStep;
#[cfg(wz_prepared_puts)]
use wz_capi_port::SubscriberSink;
use wz_capi_port::{
    FilterId, FilterPlane, FilteredPut, KeyHold, PeerLists, SessionApi, SessionDrive, WireKey,
};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::{PlainPutParams, PublishOptions};
use wz_session_core::reliability::Reliability;
#[cfg(wz_prepared_puts)]
use wz_session_core::sink::SampleRef;

#[cfg(wz_prepared_puts)]
use crate::ClockSource;

use super::sim::{each_seed, IpEngine, Sim, StandIn};
use super::DoorPut;
use super::{CatchAll, Command};
use crate::CoopConfig;

/// A write filter on `key` that asks the router who subscribes to it.
fn filter_on(engine: &IpEngine, key: &str) -> FilterId {
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id
}

/// A write filter on `key` as [`filter_on`]'s, whose entity's writes name the declaration `wire`
/// names: the filter is declared on that wire, so its row holds the declaration and names the key
/// by it, as a publisher's is declared on its own declaration (`Session::declare_row`).
pub(super) fn filter_named(engine: &impl SessionApi, key: &str, wire: &WireKey) -> FilterId {
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            wire,
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id
}

/// How many times the session's lock was taken since the open.
fn takes(engine: &IpEngine) -> usize {
    engine.takes.core.load(Ordering::SeqCst)
}

/// A plain put through a write filter takes the session's lock once to send, and not at all when
/// the filter holds it back: its filter's word answers it with nothing taken
/// (`Session::way_of`), as zenoh-pico's put reads its filter's state before it takes its
/// transmit lock. The filter's own question takes it once, on a build with groups as on one
/// without. Turned red by a held-back put asked again under a take.
#[test]
fn a_plain_put_through_a_write_filter_takes_the_session_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config());
        let filter = filter_on(&engine, "demo/x");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        // The router ended its answer: it holds no subscriber.
        sim.rest(&engine);
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");

        let before = takes(&engine);
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &params),
            FilteredPut::Suppressed,
            "no subscriber yet: the put is held back"
        );
        assert_eq!(
            takes(&engine) - before,
            0,
            "a held-back put takes it not at all"
        );

        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
        let before = takes(&engine);
        for _ in 0..10 {
            assert_eq!(
                engine.put_plain_filtered(filter, b"v", &params),
                FilteredPut::Sent(Ok(0))
            );
        }
        assert_eq!(takes(&engine) - before, 10, "one take a put that is sent");
        sim.reads_until(&engine, "the router to receive the puts", || {
            router.seen(|s| s.pushes) == 10
        });

        let before = takes(&engine);
        assert!(!engine.write_filter_holds_back(filter));
        assert_eq!(
            takes(&engine) - before,
            1,
            "the filter's question takes it once"
        );
    });
}

/// On a session that delivers to none of its own subscribers, a write filter and a matching listener
/// asked to count them count none, and a plain put one of them would want is held back: read by a
/// build without `local-subscriber` and by one whose policy is off (`tests::local`).
#[cfg(feature = "key-matching-listener")]
pub(super) fn counts_none_of_the_sessions_own(seed: u64) {
    let sim = Sim::new(seed);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    let told = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let into = told.clone();
    engine
        .declare_matching_listener(
            FilterPlane::Subscribers,
            "demo/l/x",
            wz_capi_port::MatchingSink::shared(move |_| {
                into.fetch_add(1, Ordering::SeqCst);
            }),
            true,
        )
        .expect("a session with rows left declares");
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/l/x",
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some("demo/l/x"),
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
    // The router ended its answer: it holds no subscriber.
    sim.rest(&engine);

    engine
        .declare_entity_on_wire(
            "demo/l/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                wz_capi_port::SubscriberSink::shared(|_: &wz_session_core::sink::SampleRef<'_>| {}),
            ),
        )
        .expect("a session with ids left declares");
    assert_eq!(
        told.load(Ordering::SeqCst),
        0,
        "a listener counting the session's own is told no match"
    );
    assert!(
        engine.write_filter_active(filter),
        "a filter counting the session's own is opened by none of them"
    );
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    assert_eq!(
        engine.put_plain_filtered(filter, b"v", &params),
        FilteredPut::Suppressed,
        "a plain put nothing the filter counts wants is held back"
    );
}

/// A build without `local-subscriber`, zenoh-pico's default, counts none of the session's own
/// subscribers where a filter or a listener asks to. Turned red by a count read off what was asked
/// alone (`delivers_own`).
#[cfg(all(feature = "key-matching-listener", not(feature = "local-subscriber")))]
#[test]
fn a_build_without_local_subscriber_counts_none_of_the_sessions_own() {
    each_seed(counts_none_of_the_sessions_own);
}

/// A put with options of a publisher reads its write filter's word before any take: held back, it
/// takes the session not at all and sends nothing; let through, each takes it once and is sent.
/// A session whose `local-subscriber` policy is off, as upstream's, takes it no more to find its
/// own subscribers, in a build that carries them as in one without
/// (`Session::publish_to_subscribers`). Turned red by a put with options that asks its filter
/// under a take, by one held back whose leg still sends, or by a take for the session's own
/// subscribers its policy does not deliver to.
#[test]
fn a_put_with_options_asks_its_filter_under_its_own_take() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config());
        let filter = filter_on(&engine, "demo/x");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        // The router ended its answer: it holds no subscriber.
        sim.rest(&engine);
        let options = PublishOptions::put().with_attachment(b"a");

        let before = takes(&engine);
        assert_eq!(
            engine.publish_filtered(filter, b"v", wz_capi_port::FilteredWrite::Options(&options)),
            FilteredPut::Suppressed,
            "no subscriber yet: the put is held back"
        );
        assert_eq!(
            takes(&engine) - before,
            0,
            "a held-back put with options takes it not at all"
        );

        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
        let before = takes(&engine);
        for _ in 0..3 {
            assert!(matches!(
                engine.publish_filtered(
                    filter,
                    b"v",
                    wz_capi_port::FilteredWrite::Options(&options)
                ),
                FilteredPut::Sent(Ok(_))
            ));
        }
        assert_eq!(
            takes(&engine) - before,
            3,
            "one take a put with options that is sent"
        );
        sim.reads_until(&engine, "the router to receive the puts", || {
            router.seen(|s| s.pushes) == 3
        });
        assert_eq!(
            router.seen(|s| s.pushes),
            3,
            "and the held-back one was not sent"
        );
    });
}

/// A put of a session whose one link is lost is refused by the take that finds no link, whatever its
/// filter's peer had told: a bare put of its publisher's way and one with options alike, of a
/// filter that held them back while the link was up, the CONTROL. The session dials its router
/// again, so it outlives the link: one that dials none ends with its one link, and a closed session
/// holds nothing back. Turned red by a put answered as held back by what a peer that is gone had
/// told (`Declarations::write_verdicts_at`), or by one that takes the session more than once.
#[test]
fn a_put_with_no_link_up_is_refused_whatever_its_filter_held_back() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let hold = engine
            .acquire_keyexpr("demo/x")
            .expect("a session with ids left declares");
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        let filter = filter_named(&*engine, "demo/x", &wire);
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        engine.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wire.declared(),
            )),
        );
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        // The router ended its answer: it holds no subscriber.
        sim.rest(&engine);
        assert_eq!(
            engine.put_as_door(filter, b"v", super::bare()),
            FilteredPut::Suppressed,
            "CONTROL: held back while the link is up"
        );
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        assert!(
            !SessionDrive::is_closed(&*engine),
            "the session outlives its link"
        );
        assert!(
            engine.write_filter_active(filter),
            "nothing opened the filter"
        );

        let options = PublishOptions::put().with_attachment(b"a");
        for write in [
            super::bare(),
            wz_capi_port::FilteredWrite::Options(&options),
        ] {
            let before = takes(&engine);
            assert_eq!(
                engine.put_as_door(filter, b"v", write),
                FilteredPut::Sent(Err(wz_capi_port::FanoutError::LinkLost)),
                "no link takes the put"
            );
            assert_eq!(takes(&engine) - before, 1, "refused by its one take");
        }
    });
}

/// Where one thread sends on the dial role's one face, the take of a put's one leg decides every
/// put: with that face's link lost, a put by options to any node is answered as its link lost, as
/// a client's write is under the build's `send-without-link` (`refuse`), and one to the session
/// alone as sent, each under one take of the session, and nothing is sent. Turned red by a leg
/// not made where the face's place holds no link (`Session::on_dial`), or not made for a put that
/// reaches no peer (`Session::put_on_dial`): no take then decides the put.
#[cfg(all(wz_one_link, not(feature = "local-subscriber")))]
#[test]
fn with_its_link_lost_a_put_is_decided_by_the_take_of_its_one_leg() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        assert!(
            !engine.peer_identities().is_empty(),
            "CONTROL: the session opened on its link"
        );
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        for (what, locality, answered) in [
            (
                "to any node",
                Locality::Any,
                Err(wz_capi_port::FanoutError::LinkLost),
            ),
            ("to the session alone", Locality::SessionLocal, Ok(0)),
        ] {
            let before = takes(&engine);
            assert_eq!(
                engine.publish_on_wire_all(
                    "demo/x",
                    &WireKey::literal(),
                    b"v",
                    &PublishOptions::put().with_locality(locality)
                ),
                answered,
                "{what}: answered as its link stands"
            );
            assert_eq!(
                takes(&engine) - before,
                1,
                "{what}: decided by the one take of its leg"
            );
        }
    });
}

/// What a put for the session alone is answered through a filter a peer's subscriber alone opened,
/// with no subscriber of the session's own, and how many takes of the session it costs: held back
/// by its filter's word, with nothing taken, where a build's filters count the session's entities
/// and the peers apart; where every filter counts the peers, let through under the one take that
/// answers it.
fn answer_to_the_session_alone() -> (FilteredPut, usize) {
    if wz_session_core::session_tables::WRITE_FILTERS_KEEP_PEERS {
        (FilteredPut::Suppressed, 0)
    } else {
        (FilteredPut::Sent(Ok(0)), 1)
    }
}

/// A plain put whose destination admits no peer is answered by the reach it states
/// ([`answer_to_the_session_alone`]), a filter a peer opened beside it, and reaches no link.
/// CONTROL: the same put to any destination reaches the router. Turned red by a plain put sent to
/// the links its destination does not admit, or by one that takes the session more than its answer
/// asks.
#[test]
fn a_plain_put_for_the_session_alone_reaches_no_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let filter = filter_on(&engine, "demo/x");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
        let local = PublishOptions::put()
            .with_locality(wz_session_core::locality::Locality::SessionLocal)
            .plain_put_params()
            .expect("a plain put");
        let before = takes(&engine);
        let (answer, taken) = answer_to_the_session_alone();
        assert_eq!(engine.put_plain_filtered(filter, b"v", &local), answer);
        assert_eq!(takes(&engine) - before, taken, "the takes its answer asks");

        let any = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &any),
            FilteredPut::Sent(Ok(0))
        );
        sim.reads_until(
            &engine,
            "the router to receive the put to any destination",
            || router.seen(|s| s.pushes) == 1,
        );
        assert_eq!(
            router.seen(|s| s.pushes),
            1,
            "CONTROL: only the put to any destination was sent"
        );
    });
}

/// How many times what the peers declared was searched since the open.
fn looks(engine: &IpEngine) -> usize {
    engine.peer_looks()
}

/// A filter's answer read off what its peers declared is kept for the puts after it until a face's
/// tables are written: a stream of puts searches the declarations no more, as zenoh-pico's filter
/// keeps its state between the declarations that move it. A declaration that arrives opens each
/// filter its key meets, and none reads the declarations for it, but in a build that may route. The retraction of one that met
/// several filters says of none of them whether another declaration holds it open, so the hold that
/// wrote it reads their answers again as it lets the session go (the CONTROL that the count sees a
/// search); the puts after it keep that answer and search nothing.
#[test]
fn a_write_filters_answer_is_kept_until_a_face_is_written() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let filter = filter_on(&engine, "demo/x");
        let other = filter_on(&engine, "other/x");
        sim.reads_until(&engine, "the router to see the Interests", || {
            router.seen(|s| s.interests) >= 2
        });
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });

        let before = looks(&engine);
        for _ in 0..10 {
            assert_eq!(
                engine.put_plain_filtered(filter, b"v", &params),
                FilteredPut::Sent(Ok(0))
            );
        }
        assert_eq!(looks(&engine), before, "no search while no face is written");

        let before = looks(&engine);
        router.send(Command::DeclareSubscriber(2, "**"));
        sim.reads_until(&engine, "the other filter to open", || {
            !engine.write_filter_active(other)
        });
        // A build that may route reads the router's tables for both filters at each declaration.
        let searched = if cfg!(feature = "router") { 2 } else { 0 };
        assert_eq!(
            looks(&engine) - before,
            searched,
            "a declaration opens what it meets with no search"
        );
        router.send(Command::PushThenUndeclareSubscriber(2, "demo/none", b"v"));
        sim.reads_until(&engine, "the other filter to shut", || {
            engine.write_filter_active(other)
        });
        let read_again = looks(&engine);
        assert!(
            read_again > before,
            "CONTROL: a declaration two filters met went, so they are read again"
        );
        for _ in 0..10 {
            assert_eq!(
                engine.put_plain_filtered(filter, b"v", &params),
                FilteredPut::Sent(Ok(0))
            );
        }
        assert_eq!(looks(&engine), read_again, "and that answer is kept");
    });
}

/// How many sends on a face were marked as the session holder's since the open.
fn face_marks(engine: &IpEngine) -> usize {
    engine.takes.face_marks.load(Ordering::SeqCst)
}

/// A plain put through a write filter is sent to each face marked as the session holder's send on
/// it, as a publish is: a droppable publish that finds the session held by it reads which face the
/// send holds, and not a step it waits behind. Where each face's leg is sent apart
/// (`wz_face_places`), no put sends with the session held, and neither marks a face: a droppable
/// publish meets the send in the face's own place. Where one thread runs the one link
/// (`wz_one_link`), no publish finds another's send, and neither marks one. CONTROL: the general publish marks as the
/// filtered put does. Turned red by a filtered put that sends to the links unmarked, or by a put
/// that sends under the session where each face's leg is sent apart.
#[test]
fn a_plain_put_through_a_write_filter_marks_its_send_on_each_face() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let filter = filter_on(&engine, "demo/x");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });

        let marked = usize::from(!cfg!(any(wz_face_places, wz_one_link)));
        let before = face_marks(&engine);
        let published =
            engine.publish_on_wire_all("demo/x", &WireKey::literal(), b"v", &PublishOptions::put());
        assert!(published.is_ok(), "the publish is sent");
        assert_eq!(
            face_marks(&engine) - before,
            marked,
            "CONTROL: the publish marks its one face where it sends under the session"
        );

        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let before = face_marks(&engine);
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &params),
            FilteredPut::Sent(Ok(0))
        );
        assert_eq!(
            face_marks(&engine) - before,
            marked,
            "the filtered put marks its one face where it sends under the session"
        );
    });
}

/// How many face sends of a put a take kept were written from the head its publisher's plain way
/// made: none in a build that keeps no put.
fn planned(engine: &IpEngine) -> usize {
    engine.takes.planned.load(Ordering::SeqCst)
}

/// A put on a declared key that brings nothing of its own is written from the head its plain way
/// made when the publisher stated it, once the first of them kept it: each reaches the router. A way
/// the caller gives (`put_plain_filtered`) on the same key is written from its key. CONTROL: a way
/// kept on the literal key has no head, and its put is still sent. Turned red by a plain way that
/// keeps no head, or by a plan kept for a way that has none.
#[test]
fn a_put_on_a_declared_key_is_written_from_its_plain_ways_head() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let hold = engine
            .acquire_keyexpr("demo/x")
            .expect("a session with ids left declares");
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        let filter = filter_named(&*engine, "demo/x", &wire);
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        engine.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wire.declared(),
            )),
        );

        let before = planned(&engine);
        for _ in 0..3 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            planned(&engine) - before,
            if cfg!(wz_prepared_puts) { 2 } else { 0 },
            "each put after the first, which keeps the plan, is written from its head"
        );
        sim.reads_until(&engine, "the router to receive the puts", || {
            router.seen(|s| s.pushes) == 3
        });

        let before = planned(&engine);
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &params),
            FilteredPut::Sent(Ok(0))
        );
        assert_eq!(
            planned(&engine) - before,
            0,
            "a way the caller gives on the plan's key is written from its key"
        );
        let before = planned(&engine);
        engine.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wz_session_core::session_tables::KeyexprRef::by_id(0),
            )),
        );
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            planned(&engine),
            before,
            "CONTROL: the literal key has no head"
        );
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| s.pushes) == 5
        });
    });
}

/// How many plain puts of a write filter's own way were written from its plan.
fn plans(engine: &IpEngine) -> usize {
    engine.takes.plans.load(Ordering::SeqCst)
}

/// How many keys the session's tables named for a plain put through a write filter.
fn namings(engine: &IpEngine) -> usize {
    engine.takes.namings.load(Ordering::SeqCst)
}

/// A publisher's way on the declared key `key` under `demo/`, its filter opened by the router's
/// subscriber: the declaration's hold, the filter and the key as the publisher names it.
fn way_on(sim: &Sim, engine: &IpEngine, router: &StandIn, key: &str) -> (KeyHold, FilterId) {
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    way_sent_by(sim, engine, router, key, params)
}

/// `way_on` whose bare put is sent from `params`. The router declares the subscriber that opens
/// the filter whether or not it holds a catch-all, which it tells a session only in answer to an
/// Interest, and its session answers one only with `interest-answer` (`CatchAll`). Where it does,
/// the filter opens at the first of the two declarations; the other moves what a plan stands on
/// only at the step that reads it, so the puts made between two steps share one plan.
pub(super) fn way_sent_by(
    sim: &Sim,
    engine: &IpEngine,
    router: &StandIn,
    key: &str,
    params: PlainPutParams,
) -> (KeyHold, FilterId) {
    way_with(engine, key, params, |filter| {
        sim.reads_until(engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
    })
}

/// A publisher's way on the declared key `key` under `demo/`, its bare put sent from `params`
/// once `opens` had its filter open.
pub(super) fn way_with(
    engine: &impl SessionApi,
    key: &str,
    params: PlainPutParams,
    opens: impl FnOnce(FilterId),
) -> (KeyHold, FilterId) {
    let hold = engine
        .acquire_keyexpr(key)
        .expect("a session with ids left declares");
    let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
    let filter = filter_named(engine, key, &wire);
    opens(filter);
    engine.keep_write_filter_plain(
        filter,
        Some((
            wz_session_core::publish_options::QosLevels::of_plain(&params),
            wire.declared(),
        )),
    );
    (hold, filter)
}

/// The levels a plain put under `congestion` rides with, the others a put's defaults.
fn levels_under(
    congestion: wz_session_core::qos::CongestionControl,
) -> wz_session_core::publish_options::QosLevels {
    let params = PublishOptions::put()
        .with_congestion_control(congestion)
        .plain_put_params()
        .expect("a plain put");
    wz_session_core::publish_options::QosLevels::of_plain(&params)
}

/// A publisher's way withdrawn for a change of its levels is stated again from the levels its row
/// keeps (`HeldWriteFilter::state_plain`): the bare put after it goes, plans the way again, and
/// the one after that is sent from the plan, where one is kept, with nothing taken. A row that
/// names its key whole keeps none. CONTROL: between the two, no bare put is plain. Turned red by a
/// way not stated, or one stated by a hold that publishes it to no put.
#[test]
fn a_way_withdrawn_is_stated_again_and_planned_by_the_next_bare_put() {
    use wz_capi_port::FilteredWrite;
    use wz_session_core::qos::CongestionControl;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        let levels = levels_under(CongestionControl::Block);
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        engine.keep_write_filter_plain(filter, Some((levels, wire.declared())));
        let put = || {
            let bare = FilteredWrite::Bare(
                crate::tests::facts_of(levels),
                wz_session_core::publish_options::WriteOwn::NONE,
            );
            engine.put_as_door(filter, b"v", bare)
        };
        assert!(engine
            .change_write_filter(filter, |held| (held.withdraw_plain(), None))
            .is_some());
        assert_eq!(put(), FilteredPut::NotPlain, "CONTROL: withdrawn");
        assert!(engine
            .change_write_filter(filter, |held| (held.state_plain(false), None))
            .is_some());
        assert_eq!(put(), FilteredPut::Sent(Ok(0)), "stated again");
        assert_eq!(
            engine.plan_state(filter),
            (true, true),
            "and planned by the put"
        );
        #[cfg(wz_prepared_puts)]
        {
            let (taken, ready) = (takes(&engine), prepared(&engine));
            assert_eq!(put(), FilteredPut::Sent(Ok(0)));
            assert_eq!(
                (takes(&engine) - taken, prepared(&engine) - ready),
                (0, 1),
                "the put after it is sent from the plan"
            );
        }
        let whole = filter_on(&engine, "demo/y");
        assert!(engine
            .change_write_filter(whole, |held| (held.state_plain(false), None))
            .is_some());
        assert!(!engine.plan_state(whole).0, "a key named whole keeps none");
    });
}

/// Where every face shares the send lock a bare put is judged before it takes that lock, and the
/// plan it finds may be kept by a put of other levels: it is not sent from that plan, and its door
/// makes it by a take, which reads the levels as they stand. CONTROL: a put of the levels the plan
/// was kept by is sent from it. Turned red by a kept put sent whatever it was judged by
/// (`Session::put_prepared`).
#[cfg(wz_send_lock)]
#[test]
fn a_put_judged_by_other_levels_than_its_plans_is_left_to_a_take() {
    use wz_session_core::qos::CongestionControl;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        for (kept, other) in [
            (CongestionControl::Drop, CongestionControl::Block),
            (CongestionControl::Block, CongestionControl::Drop),
        ] {
            engine.keep_write_filter_plain(filter, Some((levels_under(kept), wire.declared())));
            let put = |congestion| {
                let facts = crate::tests::facts_of(levels_under(congestion));
                engine.publish_kept(filter, b"v", facts)
            };
            assert_eq!(put(kept), None, "no plan is kept yet");
            assert_eq!(
                engine.publish_filtered(
                    filter,
                    b"v",
                    wz_capi_port::FilteredWrite::Bare(
                        crate::tests::facts_of(levels_under(kept)),
                        wz_session_core::publish_options::WriteOwn::NONE
                    )
                ),
                FilteredPut::Sent(Ok(0)),
            );
            assert!(engine.prepared_stands(filter), "the put before is kept");
            assert_eq!(put(other), None, "kept by {kept:?}, judged by {other:?}");
            assert_eq!(put(kept), Some(Ok(0)), "CONTROL: kept by {kept:?}");
        }
    });
}

/// A put that states levels of its own rides by them on the plan its publisher's levels made: sent
/// from it with nothing taken where one is kept, on the wire with its own QoS and on its own
/// channel, the plan left as it was, so the bare put after it rides by the publisher's. The first
/// put of a way plans it for the publisher too, whatever levels that put states. One that brings an
/// attachment beside its levels is sent from the plan the same. Turned red by a put that rides by
/// its plan's levels (`Session::own_way`), or a plan kept by the levels of the put that made it
/// (`Session::entity_way`).
#[test]
fn a_put_of_its_own_levels_is_sent_from_its_publishers_plan() {
    use wz_capi_port::FilteredWrite;
    use wz_session_core::publish_options::QosLevels;
    use wz_session_core::qos::Priority;
    use wz_session_core::sample::QosLevel;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());
        let of_way = levels_under(wz_session_core::qos::CongestionControl::Block);
        let params = of_way.plain_params().expect("a plain way");
        let own = QosLevels {
            priority: Priority::from_wire(2),
            is_express: true,
            reliability: Reliability::BestEffort,
            ..of_way
        };
        let own_qos = own.plain_params().expect("plain").qos.expect("a QoS byte");
        let way_qos = params.qos.unwrap_or(QosLevel::DEFAULT);
        assert_ne!(own_qos, way_qos, "the premise");
        let facts = crate::tests::facts_of(of_way);
        let attached = wz_session_core::publish_options::WriteBody {
            kind: wz_session_core::sample::SampleKind::Put,
            timestamp: None,
            encoding: None,
            source_info: None,
            attachment: Some(b"a"),
        };
        // The first put of the way states levels of its own, or none.
        for (key, first) in [("demo/x", Some(own)), ("demo/y", None)] {
            let (_hold, filter) = way_sent_by(&sim, &engine, &router, key, params);
            let sent = router.seen(|s| s.push_qos.len());
            #[cfg(wz_prepared_puts)]
            let (taken, ready) = (takes(&engine), prepared(&engine));
            for (states, body) in [
                (first, None),
                (None, None),
                (Some(own), None),
                (None, None),
                (Some(own), Some(&attached)),
            ] {
                assert_eq!(
                    engine.put_as_door(
                        filter,
                        b"v",
                        FilteredWrite::Bare(
                            facts,
                            wz_session_core::publish_options::WriteOwn {
                                levels: wz_session_core::qos::OwnLevels::of(states),
                                body,
                                asks: None,
                            }
                        )
                    ),
                    FilteredPut::Sent(Ok(0)),
                    "{key}: {states:?}"
                );
            }
            #[cfg(wz_prepared_puts)]
            assert_eq!(
                (takes(&engine) - taken, prepared(&engine) - ready),
                (1, 4),
                "{key}: the first alone takes the session"
            );
            sim.reads_until(&engine, "the router to receive the puts", || {
                router.seen(|s| s.samples.len()) == sent + 5
            });
            let first_qos = first.map_or(way_qos, |_| own_qos);
            assert_eq!(
                router.seen(|s| s.push_qos[sent..].to_vec()),
                [first_qos, way_qos, own_qos, way_qos, own_qos],
                "{key}"
            );
            let first_rides = first.map_or(Reliability::Reliable, |_| Reliability::BestEffort);
            assert_eq!(
                router.seen(|s| s.reliabilities[sent..].to_vec()),
                [
                    first_rides,
                    Reliability::Reliable,
                    Reliability::BestEffort,
                    Reliability::Reliable,
                    Reliability::BestEffort
                ],
                "{key}"
            );
        }
    });
}

/// A publisher's bare put moves no count its plan stands on (`PlanInputs`): the links, what the
/// peers declared and the session's subscribers are as they were, so the plan its first put made
/// stands for the next. Turned red by a put that counts a change of any of the three, or a hold
/// that forgets a plan when none moved (`Declarations::publish_verdicts`).
#[test]
fn a_bare_put_moves_nothing_its_plan_stands_on() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            engine.plan_state(filter),
            (true, true),
            "(the way is kept, the first put planned it)"
        );
        let before = engine.epoch_parts();
        for _ in 0..3 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            engine.epoch_parts(),
            before,
            "(links' changes, peers' declarations written, subscribers' epoch)"
        );
        assert_eq!(
            engine.plan_state(filter),
            (true, true),
            "the plan stands after the puts"
        );
    });
}

/// The session's own token, declared and undeclared, judges no write filter again and leaves the
/// put kept for one: the next bare put is sent as prepared, though the token stands on the
/// publisher's own key. The CONTROL is a queryable of the session, whose coming a verdict reads, so
/// the verdicts are judged again and the put kept is forgotten. Turned red by a token counted among
/// the rows a verdict reads (`ListenerKind::judges_writes`), or by its undeclaration moving the
/// subscribers' epoch.
#[cfg(all(wz_prepared_puts, feature = "liveliness", feature = "queryable"))]
#[test]
fn the_sessions_own_token_judges_no_write_again_and_keeps_the_put() {
    use wz_capi_port::ListenerAsk;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        for _ in 0..3 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert!(engine.prepared_stands(filter), "CONTROL: the put is kept");
        let judged = engine.verdict_writes();
        let token = engine
            .declare_entity_on_wire("demo/x", WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the engine has liveliness");
        assert!(engine.prepared_stands(filter), "a token declared");
        assert_eq!(engine.verdict_writes(), judged, "a token declared");
        engine.undeclare_entity(token.id);
        assert!(engine.prepared_stands(filter), "a token undeclared");
        assert_eq!(engine.verdict_writes(), judged, "a token undeclared");
        let ready = prepared(&engine);
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        assert_eq!(prepared(&engine) - ready, 1, "sent as prepared");
        engine
            .declare_entity_on_wire(
                "other/q",
                WireKey::literal(),
                None,
                ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    wz_capi_port::QueryableSink::shared(
                        |_query: &wz_session_core::query_sink::QueryRef<'_>,
                         _row: wz_capi_port::QueryRow,
                         _queryable: wz_capi_port::QblId| {},
                    ),
                ),
            )
            .expect("a session with rows left declares");
        assert!(
            !engine.prepared_stands(filter),
            "CONTROL: a queryable declared"
        );
        assert_eq!(engine.verdict_writes(), judged + 1, "CONTROL");
    });
}

/// A hold that moves what the write filters' words are read off but nothing a plan stands on
/// (another filter declared and undeclared, which moves the session's own declarations alone)
/// keeps every plan: the next bare put is written from it, its key named no more. A put the build
/// keeps itself (`HeldPuts`) stands on the words too, so that hold forgets it: the next bare put
/// names its key once and is kept again. CONTROL: a
/// peer's declaration, which a plan stands on (`PlanInputs`), forgets it, and the put after it
/// names its key and plans again. Turned red by a walk of the words that forgets the plans when
/// any of its inputs moved (`Declarations::write_verdicts_at`), not only those a plan stands on.
#[test]
fn a_hold_that_moves_nothing_a_plan_stands_on_keeps_the_plan() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            engine.plan_state(filter),
            (true, true),
            "CONTROL: the first put planned its way"
        );
        let before = engine.epoch_parts();
        let other = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/other",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        engine.undeclare_write_filter(other);
        assert_eq!(
            engine.epoch_parts(),
            before,
            "(links' changes, peers' declarations written, subscribers' epoch)"
        );
        assert_eq!(
            engine.plan_state(filter),
            (true, !cfg!(wz_prepared_puts)),
            "a plan stands past another filter's declaration and undeclaration, a put kept does not"
        );
        let named = namings(&engine);
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            namings(&engine) - named,
            usize::from(cfg!(wz_prepared_puts)),
            "written from the plan, its key named no more, or named once to be kept again"
        );
        assert_eq!(engine.plan_state(filter), (true, true));

        let written = before.1;
        router.send(Command::DeclareSubscriber(2, "demo/x"));
        sim.reads_until(&engine, "the peer's declaration to be written", || {
            engine.epoch_parts().1 != written
        });
        assert!(
            !engine.plan_state(filter).1,
            "CONTROL: a peer's declaration forgets the plan"
        );
        let named = namings(&engine);
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            namings(&engine) - named,
            1,
            "CONTROL: the put after it names its key, and plans again"
        );
        assert_eq!(engine.plan_state(filter), (true, true));
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| s.pushes) == 3
        });
    });
}

/// The bare puts of a publisher while nothing its plan stands on moves: the first is sent by its
/// filter's answer and its key's naming, and plans its way; each after it is written from the
/// plan, its key named no more, and every one from the head. CONTROL: a way the caller gives (`put_plain_filtered`) names
/// its key at each put. Turned red by a way never planned, by a planned put that names its key or
/// reads its filter again, or by a planned put not written from the head.
#[test]
fn the_puts_of_a_publisher_are_written_from_its_plan_while_it_stands() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");

        let (plans_before, named_before, heads_before) =
            (plans(&engine), namings(&engine), planned(&engine));
        for _ in 0..4 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            namings(&engine) - named_before,
            1,
            "the first put names its key, and plans"
        );
        assert_eq!(
            plans(&engine) - plans_before,
            3,
            "each put after it is written from the plan"
        );
        assert_eq!(
            planned(&engine) - heads_before,
            if cfg!(wz_prepared_puts) { 3 } else { 0 },
            "every put a take kept is written from the head"
        );

        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let (plans_before, named_before) = (plans(&engine), namings(&engine));
        for _ in 0..2 {
            assert_eq!(
                engine.put_plain_filtered(filter, b"v", &params),
                FilteredPut::Sent(Ok(0))
            );
        }
        assert_eq!(
            namings(&engine) - named_before,
            2,
            "CONTROL: a given way names its key at each put"
        );
        assert_eq!(plans(&engine), plans_before, "and takes no plan");
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| s.pushes) == 6
        });
    });
}

/// How many puts were sent as their plan prepared them, with nothing of the session taken.
#[cfg(wz_prepared_puts)]
pub(super) fn prepared<L, C>(engine: &crate::engine::Session<L, C>) -> usize
where
    L: crate::CoopLinks + 'static,
    C: crate::ClockSource + Clone + 'static,
{
    engine.takes.prepared.load(Ordering::SeqCst)
}

/// Where each face's leg is sent apart, and where every face is sent under the session's send lock,
/// the bare puts of a publisher after the first are sent as the take of the first kept them, with
/// nothing of the session taken but the place they are sent under: each takes nothing and still
/// reaches the router. A way stated again forgets what was kept as its hold lets go, so the next
/// bare put takes the session again. CONTROL: a put
/// that brings its own facts takes the session at each put and is never sent as prepared. Turned
/// red by a prepared put sent under a take (`Session::put_prepared`), by one kept past a hold that
/// moved its way (`HeldPuts::forget_all`), or by one the first take did not keep
/// (`Session::keep_plan`).
#[cfg(wz_prepared_puts)]
#[test]
fn a_bare_put_its_plan_prepared_is_sent_with_nothing_of_the_session_taken() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let bare_puts = |count: usize| {
            for _ in 0..count {
                assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
            }
        };

        let (taken, ready) = (takes(&engine), prepared(&engine));
        bare_puts(5);
        assert_eq!(
            takes(&engine) - taken,
            1,
            "the first put alone takes the session"
        );
        assert_eq!(
            prepared(&engine) - ready,
            4,
            "each put after it is sent as prepared"
        );
        sim.reads_until(&engine, "the router to receive the puts", || {
            router.seen(|s| s.pushes) == 5
        });

        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        engine.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wire.declared(),
            )),
        );
        let (taken, ready) = (takes(&engine), prepared(&engine));
        bare_puts(3);
        assert_eq!(
            takes(&engine) - taken,
            1,
            "a way stated again is kept again under one take"
        );
        assert_eq!(
            prepared(&engine) - ready,
            2,
            "and the puts after it are sent as prepared"
        );

        let (taken, ready) = (takes(&engine), prepared(&engine));
        for _ in 0..2 {
            assert_eq!(
                engine.put_plain_filtered(filter, b"v", &params),
                FilteredPut::Sent(Ok(0))
            );
        }
        assert_eq!(
            takes(&engine) - taken,
            2,
            "CONTROL: a put that brings its facts takes the session at each put"
        );
        assert_eq!(prepared(&engine), ready, "and is never sent as prepared");
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| s.pushes) == 10
        });
    });
}

/// A bare put its plan sends to the one face its take reached reads one row and takes that face's
/// place once, its walk of the set (`Session::walk_face_legs`) and its judgement on every face
/// (`Session::held_past_first`, the policy's default) one turn, and still reaches the router.
/// CONTROL: each put after the first is sent from the plan. Turned red by a walk or a judgement
/// that reads every row of the session's table rather than the set's bits, or by a put that takes
/// its face's place twice.
#[cfg(all(wz_prepared_puts, wz_face_places))]
#[test]
fn a_kept_put_to_one_face_reads_one_row_and_takes_its_place_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let tried = || engine.takes.place_tries.load(Ordering::SeqCst);
        let rows = || engine.takes.rows_walked.load(Ordering::SeqCst);
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));

        let (ready, tries, read) = (prepared(&engine), tried(), rows());
        for _ in 0..3 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            prepared(&engine) - ready,
            3,
            "CONTROL: each put is sent from the plan"
        );
        assert_eq!(tried() - tries, 3, "each takes its one face's place once");
        assert_eq!(rows() - read, 3, "and reads its one row once");
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| s.pushes) == 4
        });
    });
}

/// A plan is read at a bare put's door alone (`Session::publish_kept`): where none stands the
/// door's read sends nothing and takes nothing; a bare put handed to a take
/// (`SessionApi::publish_filtered`) takes the session and reads no plan, with one standing too;
/// and the door's read sends a put from the plan with nothing taken. Turned red by a plan read on
/// the take's path (`Session::put_on_links`), or by a door's read that takes the session.
#[cfg(wz_prepared_puts)]
#[test]
fn a_plan_is_read_at_the_puts_door_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let kept = || engine.publish_kept(filter, b"v", super::bare_facts());
        let taken_bare = || engine.publish_filtered(filter, b"v", super::bare());
        let moved =
            |taken: usize, ready: usize| (takes(&engine) - taken, prepared(&engine) - ready);

        let (taken, ready) = (takes(&engine), prepared(&engine));
        assert_eq!(kept(), None, "no plan stands before the first put");
        assert_eq!(
            moved(taken, ready),
            (0, 0),
            "and the door's read took nothing"
        );
        assert_eq!(taken_bare(), FilteredPut::Sent(Ok(0)));

        let (taken, ready) = (takes(&engine), prepared(&engine));
        assert_eq!(taken_bare(), FilteredPut::Sent(Ok(0)));
        assert_eq!(moved(taken, ready), (1, 0), "a take reads no plan");

        let (taken, ready) = (takes(&engine), prepared(&engine));
        assert_eq!(kept(), Some(Ok(0)));
        assert_eq!(
            moved(taken, ready),
            (0, 1),
            "the door's read sends the put from the plan"
        );
        sim.reads_until(&engine, "the router to receive the three puts", || {
            router.seen(|s| s.pushes) == 3
        });
    });
}

/// A write that brings its body alone is planned and sent from its plan as a bare put is: the first
/// of a publisher that sends nothing else, a stamped put, takes the session and keeps the plan, and
/// each after it, a stamped put, a put of two pieces, a delete and a bare put, is sent from that
/// plan with nothing taken, once. One its codec refuses is answered as refused from the plan too,
/// and reaches the router never. Turned red by a plan made for bare puts alone
/// (`Session::keep_plan`), by a body the plain way drops, or by a refusal answered as a send.
#[cfg(wz_prepared_puts)]
#[test]
fn a_write_that_brings_a_body_is_sent_from_its_plan() {
    use wz_session_core::byte_run::{Rest, RunRef, RunWalk, WalkBytes};
    use wz_session_core::publish_options::{WriteBody, WriteOwn};
    use wz_session_core::sample::{SampleKind, TimestampHint};
    struct Two;
    impl RunWalk for Two {
        fn len(&self) -> usize {
            4
        }
        fn each(&self, mut f: WalkBytes<'_>) {
            f.call(b"cd");
            f.call(b"ef");
        }
    }
    let of = |kind, zid: [u8; 16]| WriteBody {
        kind,
        timestamp: TimestampHint::new(7, &zid),
        encoding: None,
        source_info: None,
        attachment: None,
    };
    let (put, del) = (of(SampleKind::Put, [1; 16]), of(SampleKind::Del, [1; 16]));
    let unnamed = of(SampleKind::Put, [0; 16]);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let kept = |payload: RunRef<'_>, own: WriteOwn<'_>| {
            engine.publish_kept_own(filter, &payload, super::bare_facts(), &own.kept())
        };
        assert_eq!(
            kept(b"v".into(), super::brings(&put)),
            None,
            "no plan stands yet"
        );
        let taken = takes(&engine);
        assert_eq!(
            engine.publish_filtered(
                filter,
                b"v",
                wz_capi_port::FilteredWrite::Bare(super::bare_facts(), super::brings(&put)),
            ),
            FilteredPut::Sent(Ok(0))
        );
        assert_eq!(takes(&engine) - taken, 1, "the first takes the session");

        let (taken, ready) = (takes(&engine), prepared(&engine));
        let rest = Rest::walked(&Two);
        let two = RunRef::along(b"ab", &rest).expect("a put's run lends its rest");
        assert_eq!(
            kept(b"v".into(), super::brings(&put)),
            Some(Ok(0)),
            "a stamped put"
        );
        assert_eq!(kept(two, WriteOwn::NONE), Some(Ok(0)), "a put of pieces");
        assert_eq!(
            kept(RunRef::EMPTY, super::brings(&del)),
            Some(Ok(0)),
            "a delete"
        );
        assert_eq!(kept(b"v".into(), WriteOwn::NONE), Some(Ok(0)), "a bare put");
        assert_eq!(takes(&engine), taken, "none takes the session");
        assert_eq!(prepared(&engine) - ready, 4, "each is sent from the plan");
        let refused = kept(b"v".into(), super::brings(&unnamed));
        assert!(matches!(refused, Some(Err(_))), "{refused:?}");

        assert_eq!(
            kept(b"v".into(), WriteOwn::NONE),
            Some(Ok(0)),
            "a put after it"
        );
        assert!(engine
            .change_write_filter(filter, |held| (held.state_plain(true), None))
            .is_some());
        let taking = |own| {
            let bare = wz_capi_port::FilteredWrite::Bare(super::bare_facts(), own);
            engine.publish_filtered(filter, b"v", bare)
        };
        assert_eq!(
            taking(WriteOwn::NONE),
            FilteredPut::NotPlain,
            "a payload alone is not all such an entity sends"
        );
        assert_eq!(taking(super::brings(&put)), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            engine.publish_kept(filter, b"v", super::bare_facts()),
            None,
            "nor is it sent from the plan"
        );
        assert_eq!(
            kept(b"v".into(), super::brings(&put)),
            Some(Ok(0)),
            "CONTROL: which stands"
        );
        sim.reads_until(&engine, "the router to receive every write sent", || {
            router.seen(|s| s.pushes) == 8
        });
    });
}

/// A session under a namespace writes no Put from a head it judged once, as the link rewrites the
/// key of every message the session originates: no take keeps its publisher's bare puts, so each
/// takes the session, none is sent as prepared, and every one reaches the router. Turned red by a
/// head kept where the session rewrites its keys, or by a plan kept with no head
/// (`Session::keep_plan`).
#[cfg(all(wz_prepared_puts, feature = "routing-namespace"))]
#[test]
fn a_namespaced_sessions_bare_puts_are_never_sent_as_prepared() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().asking(|asks| {
            crate::OpenAsks {
                namespace: Some(
                    wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr::new("myns")
                        .expect("a namespace"),
                ),
                ..asks
            }
        }));
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let (_hold, filter) = way_with(&*engine, "demo/x", params, |filter| {
            sim.reads_until(&engine, "the router to see the Interest", || {
                router.seen(|s| s.interests) > 0
            });
            router.send(Command::DeclareSubscriber(1, "myns/demo/**"));
            sim.reads_until(&engine, "the filter to open", || {
                !engine.write_filter_active(filter)
            });
        });

        let (taken, ready) = (takes(&engine), prepared(&engine));
        for _ in 0..3 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(takes(&engine) - taken, 3, "each put takes the session");
        assert_eq!(prepared(&engine), ready, "and none is sent as prepared");
        sim.reads_until(&engine, "the router to receive the puts", || {
            router.seen(|s| s.pushes) == 3
        });
    });
}

/// Every write of a table a prepared put reads makes the put kept before it stale: the hold that
/// wrote forgets it as it lets go, and the next bare put is not sent as prepared but takes the
/// session. One row a kind of write, each made through the engine as a program makes it. Turned
/// red by a kind whose write moves none of the counts a plan stands on (`PlanInputs`: the faces'
/// links, their peers' declarations, the session's own subscribers), or by a let-go of such a hold
/// that leaves the prepared puts kept (`Declarations::write_verdicts_at`).
#[cfg(wz_prepared_puts)]
#[test]
fn every_write_of_a_table_a_prepared_put_reads_makes_it_stale() {
    // Where a second router accepts, a node of its own.
    #[cfg(feature = "listen")]
    const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
        7447,
    );
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let bare_put = || {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        };
        let subscriber = std::cell::Cell::new(None);
        #[cfg(feature = "listen")]
        let second = std::cell::RefCell::new(None);
        let writes: &[(&str, &dyn Fn())] = &[
            ("a subscriber of the session declared", &|| {
                let row = engine
                    .declare_entity_on_wire(
                        "other/s",
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                        ),
                    )
                    .expect("a session with rows left declares");
                subscriber.set(Some(row.id));
            }),
            ("a subscriber of the session undeclared", &|| {
                let row = subscriber.take().expect("declared by the row before");
                engine.undeclare_entity(row);
            }),
            ("a peer declared a subscriber", &|| {
                let (_, written, _) = engine.epoch_parts();
                router.send(Command::DeclareSubscriber(7, "demo/**"));
                sim.reads_until(&engine, "the peer's declaration to be read", || {
                    engine.epoch_parts().1 != written
                });
            }),
            #[cfg(feature = "listen")]
            ("a face came up", &|| {
                let stand_in = sim.stand_in_as(SECOND_AT, 0xc4, CatchAll::None);
                engine
                    .attach_face(&format!("udp/{SECOND_AT}"))
                    .expect("the second router is dialled");
                sim.reads_until(&engine, "both faces to be up", || engine.faces_up() == 2);
                *second.borrow_mut() = Some(stand_in);
            }),
            #[cfg(feature = "listen")]
            ("a face went", &|| {
                let stand_in = second.borrow_mut().take().expect("up by the row before");
                stand_in.send(Command::Close);
                drop(stand_in);
                sim.reads_until(&engine, "the second face to be lost", || {
                    engine.faces_up() == 1
                });
            }),
        ];
        for &(what, write) in writes {
            for _ in 0..3 {
                bare_put();
            }
            assert!(
                engine.prepared_stands(filter),
                "CONTROL: {what}: nothing written yet"
            );
            let ready = prepared(&engine);
            bare_put();
            assert_eq!(
                prepared(&engine) - ready,
                1,
                "CONTROL: {what}: a put before the write is sent as prepared"
            );
            write();
            assert!(!engine.prepared_stands(filter), "{what}: the put forgotten");
            let ready = prepared(&engine);
            bare_put();
            assert_eq!(
                prepared(&engine),
                ready,
                "{what}: the put after the write takes the session"
            );
        }
    });
}

/// A hold that writes what a plan stands on leaves no plan for the put after it: the plan is
/// forgotten with the put prepared from it as that hold lets go, so the next bare put is neither
/// sent as prepared nor from the plan. A put decided under the same hold after the write does not
/// compile: a decision reads only a take that has read and written nothing (`Fresh`). Turned red
/// by a let-go of a hold that wrote that leaves the plan (`Declarations::write_verdicts_at`'s
/// `forget`) or the prepared put (`HeldPuts::forget_all`).
#[cfg(wz_prepared_puts)]
#[test]
fn a_write_in_a_hold_leaves_no_plan_for_the_put_after_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let bare_put = || {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        };
        for _ in 0..3 {
            bare_put();
        }
        let ready = prepared(&engine);
        bare_put();
        assert_eq!(
            prepared(&engine) - ready,
            1,
            "CONTROL: a put before the hold is sent as prepared"
        );
        assert!(
            engine.write_a_plan_stands_on(filter),
            "CONTROL: the plan stands before the write"
        );
        assert!(
            !engine.plan_state(filter).1,
            "the hold that wrote forgot the plan as it let go"
        );
        assert!(
            !engine.prepared_stands(filter),
            "the hold forgot the prepared put as it let go"
        );
        let ready = prepared(&engine);
        bare_put();
        assert_eq!(
            prepared(&engine),
            ready,
            "the put after the hold takes the session"
        );
    });
}

/// The bare puts of a filter that counts queryables are sent and none is kept: what a kept put
/// stands on counts none of them (`PlanInputs`). CONTROL: the same puts of a filter that counts
/// subscribers are kept. Turned red by a decision that plans a put whatever its filter counts
/// (`Session::decide_put`).
#[cfg(all(wz_prepared_puts, feature = "query"))]
#[test]
fn a_put_through_a_filter_of_queryables_is_never_kept() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let hold = engine
            .acquire_keyexpr("demo/x")
            .expect("a session with ids left declares");
        let wire = WireKey::aliased_whole(crate::tests::held_mapping(&hold)).at_row(hold.row());
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let queryables = FilterPlane::Queryables {
            complete_required: false,
        };
        for (plane, kept) in [(queryables, 0), (FilterPlane::Subscribers, 2)] {
            let filter = engine
                .declare_write_filter(plane, "demo/x", &wire, None, Locality::Remote, None)
                .expect("a session with ids left declares")
                .id;
            engine.keep_write_filter_plain(
                filter,
                Some((
                    wz_session_core::publish_options::QosLevels::of_plain(&params),
                    wire.declared(),
                )),
            );
            assert!(engine.lift_write_filter(filter));
            let ready = prepared(&engine);
            for _ in 0..3 {
                assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
            }
            assert_eq!(prepared(&engine) - ready, kept, "{plane:?}");
            assert_eq!(engine.prepared_stands(filter), kept != 0, "{plane:?}");
        }
    });
}

/// The bare puts of a filter its entity lifted are planned and prepared as an opened filter's are,
/// with no subscriber declared: zenoh-c's publisher puts so. Turned red by a lifted filter whose
/// puts no plan stands for.
#[cfg(wz_prepared_puts)]
#[test]
fn a_lifted_filters_bare_puts_are_prepared_with_no_subscriber_declared() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let hold = engine
            .acquire_keyexpr("demo/x")
            .expect("a session with ids left declares");
        let wire = WireKey::aliased_whole(crate::tests::held_mapping(&hold)).at_row(hold.row());
        let filter = filter_named(&*engine, "demo/x", &wire);
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        engine.keep_write_filter_plain(
            filter,
            Some((
                wz_session_core::publish_options::QosLevels::of_plain(&params),
                wire.declared(),
            )),
        );
        assert!(engine.lift_write_filter(filter));

        let ready = prepared(&engine);
        for _ in 0..5 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            prepared(&engine) - ready,
            4,
            "each put after the one that keeps them"
        );
        sim.reads_until(&engine, "the router to receive the puts", || {
            router.seen(|s| s.pushes) == 5
        });
    });
}

/// A bare put taken with no link up, where the session's `send-without-link` policy accepts it,
/// keeps its plan for the faces it reached, none, where every face has a send place of its own,
/// so the put after it is written from that plan to no link, as the take wrote it; under the
/// session's one send lock a put that reached no face keeps none (`Session::put_on_faces`). Where
/// the policy refuses it, the put is refused before any plan (`Answer::Unlinked`). A link that
/// comes up moves what the plan stands on, so the put after it takes the session and reaches the
/// new router. Turned red by a plan kept with no link that outlives a link coming up, by one kept
/// for a refused put, or by one that stops keeping where no link is up.
#[cfg(wz_prepared_puts)]
#[test]
fn a_plan_kept_with_no_link_up_is_stale_once_a_link_comes_up() {
    use wz_session_core::policy::SendWithoutLink;
    for (without_link, answered, kept_with_none) in [
        (
            SendWithoutLink::Refuse,
            FilteredPut::Sent(Err(wz_capi_port::FanoutError::LinkLost)),
            false,
        ),
        (
            SendWithoutLink::Accept,
            FilteredPut::Sent(Ok(0)),
            cfg!(wz_face_places),
        ),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let config = sim.config().with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                open_timeout_ms: 300,
                ..config
            });
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_send_without_link(without_link)
                .expect("the test build's domain holds every value");
            let engine = sim
                .open_ip_keyed(
                    super::sim::SESSION_HOST,
                    config,
                    policy,
                    crate::OpenKeyIds::none(),
                )
                .expect("the session opens");
            let hold = engine
                .acquire_keyexpr("demo/x")
                .expect("a session with ids left declares");
            let wire = WireKey::aliased_whole(crate::tests::held_mapping(&hold)).at_row(hold.row());
            let filter = filter_named(&*engine, "demo/x", &wire);
            let params = PublishOptions::put()
                .plain_put_params()
                .expect("a plain put");
            engine.keep_write_filter_plain(
                filter,
                Some((
                    wz_session_core::publish_options::QosLevels::of_plain(&params),
                    wire.declared(),
                )),
            );
            assert!(engine.lift_write_filter(filter));
            sim.reads_until(&engine, "the router to see the Interest", || {
                router.seen(|s| s.interests) > 0
            });
            router.send(Command::Close);
            drop(router);
            sim.reads_until(&engine, "the link to be lost", || {
                engine.peer_identities().is_empty()
            });

            let (taken, ready) = (takes(&engine), prepared(&engine));
            for _ in 0..2 {
                assert_eq!(
                    engine.put_bare(filter, b"v"),
                    answered,
                    "{without_link:?}: answered as its policy says"
                );
            }
            assert_eq!(
                prepared(&engine) - ready,
                usize::from(kept_with_none),
                "{without_link:?}: the second put is written from a plan kept with no link"
            );
            assert_eq!(
                takes(&engine) - taken,
                2 - usize::from(kept_with_none),
                "{without_link:?}: CONTROL: the first put takes the session"
            );

            let router = sim.stand_in(CatchAll::None);
            sim.steps_with_time(&engine, 10, "the session to ask again", || {
                router.seen(|s| s.interests) >= 1
            });
            let (taken, ready) = (takes(&engine), prepared(&engine));
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
            assert_eq!(
                prepared(&engine),
                ready,
                "{without_link:?}: a link that came up stales the plan"
            );
            assert_eq!(
                takes(&engine) - taken,
                1,
                "{without_link:?}: and the put takes the session"
            );
            sim.steps_with_time(&engine, 10, "the new router to receive the put", || {
                router.seen(|s| s.pushes) == 1
            });
        });
    }
}

/// How many puts read their write filter's word for their way (`Session::way_of`).
#[cfg(wz_prepared_puts)]
fn ways(engine: &IpEngine) -> usize {
    engine.takes.ways.load(Ordering::SeqCst)
}

/// A plan stands for the session's life: once a close begins (`Session::mark_closing`, the mark a
/// close sets as its first act) a bare put of a publisher whose plan stands reads no plan, and
/// once the session is closed none does and none reaches the router. CONTROL: before, the plan
/// stands and its put reaches the router. Turned red by a plan read on a session whose close
/// began or that is closed (`Session::put_prepared`).
#[cfg(wz_prepared_puts)]
#[test]
fn a_plan_stands_only_until_the_sessions_close_begins() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let bare = || engine.put_bare(filter, b"v");
        assert_eq!(bare(), FilteredPut::Sent(Ok(0)));
        let ready = prepared(&engine);
        assert_eq!(bare(), FilteredPut::Sent(Ok(0)));
        assert_eq!(prepared(&engine) - ready, 1, "CONTROL: the plan stands");
        sim.reads_until(&engine, "the router to receive both puts", || {
            router.seen(|s| s.pushes) == 2
        });

        engine.mark_closing();
        let ready = prepared(&engine);
        let _ = bare();
        assert_eq!(
            prepared(&engine),
            ready,
            "a put once the close began reads no plan"
        );

        SessionDrive::close(&*engine);
        sim.turns_to_rest();
        let (ready, pushes) = (prepared(&engine), router.seen(|s| s.pushes));
        let _ = bare();
        sim.turns_to_rest();
        assert_eq!(prepared(&engine), ready, "nor once the session closed");
        assert_eq!(
            router.seen(|s| s.pushes),
            pushes,
            "and the put reaches no link"
        );
    });
}

/// A plan stands for the session's life where a move of its links ends it, as where its close
/// does: once the client's one link ends and ends the session, a bare put of a publisher whose
/// plan stood reads no plan. CONTROL: before, the plan stands. Turned red by a plan read on a
/// session its links ended (`Session::put_prepared`'s reading of `closed`, which
/// `Session::end_with_links` sets).
#[cfg(wz_prepared_puts)]
#[test]
fn a_plan_stands_only_until_its_links_end_the_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let bare = || engine.put_bare(filter, b"v");
        assert_eq!(bare(), FilteredPut::Sent(Ok(0)));
        let ready = prepared(&engine);
        assert_eq!(bare(), FilteredPut::Sent(Ok(0)));
        assert_eq!(prepared(&engine) - ready, 1, "CONTROL: the plan stands");

        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link's end to end the session", || {
            SessionDrive::is_closed(&*engine)
        });
        let ready = prepared(&engine);
        let _ = bare();
        assert_eq!(
            prepared(&engine),
            ready,
            "a put on the session its links ended reads no plan"
        );
        SessionDrive::close(&*engine);
    });
}

/// No plan stands before a prepared session's start: a bare put of a publisher whose way was kept
/// before the start reaches no link, and once the start brings the link up and the way opens, the
/// first put takes the session and keeps the plan the next is sent from. Turned red by a plan kept
/// or read before the start, which the first put after it would be sent from.
#[cfg(wz_prepared_puts)]
#[test]
fn a_prepared_session_keeps_no_plan_before_its_start() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.assembled(sim.config());
        engine.hold_links_to_start(crate::AfterStart::Open(crate::OpenUntil::DialBegun));
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let (_hold, filter) = way_with(&*engine, "demo/x", params, |_| {});
        let prepared = || engine.takes.prepared.load(Ordering::SeqCst);
        let taken = || engine.takes.core.load(Ordering::SeqCst);
        let bare = || engine.put_bare(filter, b"v");

        let ready = prepared();
        let _ = bare();
        let _ = bare();
        assert_eq!(prepared(), ready, "no put before the start reads a plan");
        assert_eq!(router.seen(|s| s.pushes), 0, "nor reaches a link");

        assert_eq!(engine.start_held_links(), Ok(()));
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
        let (ready, before) = (prepared(), taken());
        assert_eq!(bare(), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            (prepared() - ready, taken() - before),
            (0, 1),
            "the first put after the start takes the session"
        );
        assert_eq!(bare(), FilteredPut::Sent(Ok(0)));
        assert_eq!(prepared() - ready, 1, "and the next is sent from its plan");
        sim.reads_until(&engine, "the router to receive both puts", || {
            router.seen(|s| s.pushes) == 2
        });
        SessionDrive::close(&*engine);
    });
}

/// A publisher's bare put is asked for as prepared before its way is read: the put a take kept
/// says what its filter's word would, so a prepared put reads no word. Where every face
/// shares the send lock a put of a row no put is kept for takes no lock to learn so, as a put held
/// back takes none (`HeldPuts::marked`).
/// CONTROL: the put that keeps those after it reads it once, and every put reaches the router. Turned red by a build that reads a put's way before it asks for the prepared put
/// (`Session::put_on_links`), or that never asks for it (`Session::put_prepared`).
#[cfg(wz_prepared_puts)]
#[test]
fn a_prepared_put_reads_no_way_where_it_is_asked_for_first() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let (ready, read) = (prepared(&engine), ways(&engine));
        for _ in 0..5 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            prepared(&engine) - ready,
            4,
            "each put after the one that keeps them"
        );
        assert_eq!(
            ways(&engine) - read,
            1,
            "CONTROL: the put that kept the others read the word, the prepared ones none"
        );
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| s.pushes) == 5
        });
    });
}

/// A publisher's bare puts sent as prepared, each written from its publisher's head, reach the
/// router in the order they were made, those before the program's batch window, in it and after
/// it alike, and each is counted once by a build that counts the network's messages, the puts the
/// window's frame took among them. CONTROL: every put is sent as prepared and from the head.
/// Turned red by a put of the window, or one at rest, whose number is not the next of its channel,
/// which the router's order of numbers then drops, by one the window's frame holds past its stop,
/// or by one the counters miss. A put of the window asks the session's links for no wait and
/// spends none of the clock, a frame held open being no reason to wait: turned red by a put of
/// the window that waits, asked of the links or spent on the clock.
#[cfg(wz_prepared_puts)]
#[test]
fn prepared_puts_reach_the_router_at_rest_and_in_a_window_each_counted_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        // The first keeps those after it.
        for _ in 0..2 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        sim.reads_until(&engine, "the router to receive the first puts", || {
            router.seen(|s| s.pushes) == 2
        });
        let ready = prepared(&engine);
        let heads = planned(&engine);
        #[cfg(feature = "transport-stats")]
        let counted = engine.transport_stats().tx.n_msgs_total();
        let mut sent = 0;
        let mut puts = |count: usize| {
            for _ in 0..count {
                assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
            }
            sent += count;
            assert_eq!(prepared(&engine) - ready, sent, "CONTROL: as prepared");
            assert_eq!(planned(&engine) - heads, sent, "CONTROL: from the head");
            sent + 2
        };
        let made = puts(5);
        sim.reads_until(&engine, "the router to receive the puts at rest", || {
            router.seen(|s| s.pushes) == made
        });
        let _settled = sim.take_asked_waits();
        let since = sim.clock().now_us();
        assert_eq!(engine.batch_all(BatchStep::Start), 1, "the link's window");
        puts(6);
        let asked = sim.take_asked_waits();
        assert!(
            asked.is_empty(),
            "a put of the window asks no wait: {asked:?} (seed {seed:#x})"
        );
        assert_eq!(
            sim.clock().now_us(),
            since,
            "a put of the window spends no time (seed {seed:#x})"
        );
        assert_eq!(engine.batch_all(BatchStep::Stop), 1);
        let made = puts(2);
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| s.pushes) == made
        });
        #[cfg(feature = "transport-stats")]
        assert_eq!(
            engine.transport_stats().tx.n_msgs_total() - counted,
            made - 2,
            "each put is counted once"
        );
    });
}

/// The puts of a batch window that state a report each settle it as sent: the first, which opens
/// the frame, and the one after it, which is joined to the open frame, each by its send. Turned
/// red by a put of the window that settles nothing (`Session::legs_unheld`), whose entry stays as
/// its take noted it, dropped.
#[cfg(all(wz_write_reports, wz_face_places, feature = "link-sets"))]
#[test]
fn a_put_joined_to_a_windows_frame_settles_its_report_as_sent() {
    use std::sync::Mutex;
    use wz_session_core::link_report::{LinkOutcome, LinkReport};

    /// The outcomes of a put's sends, in the order the engine noted them.
    #[derive(Debug, Default)]
    struct Outcomes(Mutex<Vec<LinkOutcome>>);

    impl LinkReport for Outcomes {
        fn note(
            &self,
            _slot: Option<wz_session_core::link_restriction::LinkSlot>,
            _node: Option<&wz_session_core::session_zid::SessionZid>,
            outcome: LinkOutcome,
        ) -> Option<usize> {
            let mut noted = self.0.lock().unwrap();
            noted.push(outcome);
            Some(noted.len() - 1)
        }

        fn settle(&self, entry: usize, outcome: LinkOutcome) {
            self.0.lock().unwrap()[entry] = outcome;
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        assert_eq!(engine.batch_all(BatchStep::Start), 1, "the link's window");
        for put in ["the first", "the second"] {
            let report = Outcomes::default();
            assert_eq!(
                engine.publish_filtered(
                    filter,
                    b"v",
                    wz_capi_port::FilteredWrite::Options(
                        &PublishOptions::put().with_link_report(&report),
                    ),
                ),
                FilteredPut::Sent(Ok(0))
            );
            assert_eq!(
                report.0.lock().unwrap().as_slice(),
                [LinkOutcome::Sent],
                "{put} put's report"
            );
        }
        assert_eq!(engine.batch_all(BatchStep::Stop), 1);
        sim.reads_until(&engine, "the router to receive both puts", || {
            router.seen(|s| s.pushes) == 2
        });
    });
}

/// A put's send that its link's end cut off is settled in its report as cut off, told no reason,
/// while a put whose link ended within its call answers the program the failed send where the
/// session answers a failed write (a client under `send-without-link = refuse`), as zenoh-pico's
/// client put answers the write its link failed, and as with the link up where it does not. Three
/// puts: the first with the link whole (the CONTROL: sent, no reason); the second once the link's
/// writer is lost (`Sim::lose_writes_to`), whose leg's own write in its call is dropped and
/// closes the face's gate; the third, whose leg finds the link's sends closed. Turned red by a leg
/// settled as sent although its link ended within the call that sent it (`ReportedLegs::settle_on`
/// reading the link's sends only for a send it took nothing of), by a leg that settles a send its
/// link took nothing of with its sends closed as any other, or by a put whose link ended within
/// it answered other than the session's policy says (`leg_failure` on a writer gone).
#[cfg(wz_write_reports)]
#[test]
fn a_puts_send_its_links_end_cut_off_is_reported_aborted() {
    use std::sync::Mutex;
    use wz_session_core::link_report::{LinkOutcome, LinkReason, LinkReport};

    /// The outcomes of a put's sends, in the order the engine noted them, and each reason told.
    #[derive(Debug, Default)]
    struct Told(Mutex<Vec<(LinkOutcome, Option<LinkReason>)>>);

    impl LinkReport for Told {
        fn note(
            &self,
            _slot: Option<wz_session_core::link_restriction::LinkSlot>,
            _node: Option<&wz_session_core::session_zid::SessionZid>,
            outcome: LinkOutcome,
        ) -> Option<usize> {
            let mut noted = self.0.lock().unwrap();
            noted.push((outcome, None));
            Some(noted.len() - 1)
        }

        fn settle(&self, entry: usize, outcome: LinkOutcome) {
            self.0.lock().unwrap()[entry].0 = outcome;
        }

        fn tell_reason(&self, entry: usize, reason: LinkReason) {
            self.0.lock().unwrap()[entry].1 = Some(reason);
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.rest(&engine);
        let put = |report: &Told| {
            engine.publish_on_wire_all(
                "demo/c/x",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_link_report(report),
            )
        };
        let whole = Told::default();
        let answered = put(&whole);
        assert_eq!(
            whole.0.lock().unwrap().as_slice(),
            [(LinkOutcome::Sent, None)],
            "CONTROL: seed {seed:#x}: the put on the whole link"
        );
        sim.rest(&engine);
        sim.lose_writes_to(super::sim::STAND_IN_AT);
        let within = Told::default();
        let fails = crate::engine::resolve_policy(&sim.config())
            .send_without_link()
            .refuses_unlinked();
        assert_eq!(
            put(&within),
            if fails {
                Err(wz_capi_port::FanoutError::LinkLost)
            } else {
                answered
            },
            "seed {seed:#x}: the put its link ended within, the policy failing it {fails}"
        );
        assert_eq!(
            within.0.lock().unwrap().as_slice(),
            [(LinkOutcome::Aborted, None)],
            "seed {seed:#x}: the put's send, its link ended within its call"
        );
        let after = Told::default();
        let _ = put(&after);
        assert_eq!(
            after.0.lock().unwrap().as_slice(),
            [(LinkOutcome::Aborted, None)],
            "seed {seed:#x}: the put's send, its link's sends closed before it"
        );
    });
}

/// How often a put looked its write filter's row up since the open.
fn filter_rows(engine: &IpEngine) -> usize {
    engine.filter_rows()
}

/// A put through a publisher's write filter looks the filter's row up once, for its plan, its
/// filter's answer and the head its plain way wrote, which the leg's send writes it from: a planned
/// bare put and a put with options once each, and the first bare put with no plan once more, to
/// plan its way. Where the build keeps the put itself (`HeldPuts`) the first bare put keeps it from
/// what its decision read, and the one after is sent as kept and looks up no row. The put with options is still written from that head where its
/// build names the key by the head's declaration. CONTROL: a publish no publisher made has no row
/// to look up. Turned red by a leg that looks the row up again to find the head, by a first put its
/// take does not keep, or by a put with options handed no head by its decision.
#[test]
fn a_put_looks_its_write_filters_row_up_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (hold, filter) = way_on(&sim, &engine, &router, "demo/x");

        let before = filter_rows(&engine);
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            filter_rows(&engine) - before,
            1 + usize::from(cfg!(not(wz_prepared_puts))),
            "the first bare put looks it up to send, and again where its row keeps the plan"
        );

        let before = filter_rows(&engine);
        assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        assert_eq!(
            filter_rows(&engine) - before,
            usize::from(cfg!(not(wz_prepared_puts))),
            "a planned put looks it up once, and a kept one not at all"
        );

        let options = PublishOptions::put();
        let before = filter_rows(&engine);
        assert!(matches!(
            engine.publish_filtered(filter, b"v", wz_capi_port::FilteredWrite::Options(&options)),
            FilteredPut::Sent(Ok(_))
        ));
        assert_eq!(
            filter_rows(&engine) - before,
            1,
            "a put with options looks it up once"
        );

        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        let before = filter_rows(&engine);
        assert!(engine
            .publish_on_wire_all("demo/x", &wire, b"v", &options)
            .is_ok());
        assert_eq!(
            filter_rows(&engine),
            before,
            "CONTROL: a publish no publisher made looks up no row"
        );
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| s.pushes) == 4
        });
    });
}

/// A write of a filter's entity goes on the key its filter's row keeps, named as the row names
/// it: its publisher hands the engine no key of its own, with options or without. CONTROL: a
/// publish no publisher made goes on the key its caller gives. Turned red by a filtered put named
/// by anything but its filter's row.
#[test]
fn a_filtered_put_goes_on_the_key_its_filters_row_keeps() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let options = PublishOptions::put();
        assert!(matches!(
            engine.publish_filtered(filter, b"o", wz_capi_port::FilteredWrite::Options(&options)),
            FilteredPut::Sent(Ok(_))
        ));
        assert_eq!(engine.put_bare(filter, b"p"), FilteredPut::Sent(Ok(0)));
        assert!(engine
            .publish_on_wire_all("demo/w", &WireKey::literal(), b"c", &options)
            .is_ok());
        sim.reads_until(&engine, "the router to receive every put", || {
            router.seen(|s| s.samples.len()) == 3
        });
        let on = |key: &str| router.seen(|s| s.samples.iter().filter(|(k, _)| k == key).count());
        assert_eq!(
            (on("demo/x"), on("demo/w")),
            (2, 1),
            "each filtered put on its filter's key, the other on its caller's"
        );
    });
}

/// A bare put of a publisher whose filter's row keeps no plain way is not plain on this session,
/// and its filter's word says so with nothing taken and nothing sent, for its door to send it with
/// options; a plain put that brings its own facts on the same row is sent under one take. CONTROL: held back first, by a filter nothing opened, it is
/// answered so before its way is read. Turned red by a bare put that takes the session to learn
/// its row keeps no way (`Session::decide_put`), or a word that answers a put that brings its
/// facts by the row's way (`FilterVerdicts::way`).
#[test]
fn a_bare_put_of_a_row_with_no_way_is_answered_with_nothing_taken() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config());
        let filter = filter_on(&engine, "demo/x");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        // The router ended its answer: it holds no subscriber.
        sim.rest(&engine);
        assert_eq!(
            engine.put_bare(filter, b"v"),
            FilteredPut::Suppressed,
            "CONTROL: held back before its way is read"
        );
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
        let before = takes(&engine);
        assert_eq!(
            engine.put_bare(filter, b"v"),
            FilteredPut::NotPlain,
            "its row keeps no way"
        );
        assert_eq!(
            takes(&engine) - before,
            0,
            "its filter's word answers that it is not plain, with nothing taken"
        );
        let options = PublishOptions::put();
        assert!(
            matches!(
                engine.publish_filtered(
                    filter,
                    b"v",
                    wz_capi_port::FilteredWrite::Options(&options)
                ),
                FilteredPut::Sent(Ok(_))
            ),
            "CONTROL: a put by options"
        );
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let before = takes(&engine);
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &params),
            FilteredPut::Sent(Ok(0))
        );
        assert_eq!(
            takes(&engine) - before,
            1,
            "CONTROL: a put that brings its facts is sent under one take"
        );
        sim.reads_until(&engine, "the router to receive the puts", || {
            router.seen(|s| s.pushes) == 2
        });
    });
}

/// How many links a put's plan asked how they name its key since the open.
fn plan_links(engine: &IpEngine) -> usize {
    engine.plan_links()
}

/// The first bare put with no plan plans its publisher's way asking the links how they name its
/// key only where a link may name a key its own way (`key-wire-forms`): there each link up is
/// asked once; without them every link names every key as the session does, and none is asked.
/// CONTROL: the put after it is written from the plan either way. Turned red by a plan that walks
/// the links in a build whose links all name a key the session's way, or by one that asks none
/// where a link may name it its own way.
#[test]
fn a_plan_asks_the_links_only_where_they_name_keys_their_own_way() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");

        let (asked, plans_before) = (plan_links(&engine), plans(&engine));
        for _ in 0..2 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            plan_links(&engine) - asked,
            usize::from(cfg!(feature = "key-wire-forms")),
            "the one link is asked only where it may name the key its own way"
        );
        assert_eq!(
            plans(&engine) - plans_before,
            1,
            "CONTROL: the second put is written from the plan"
        );
        sim.reads_until(&engine, "the router to receive both puts", || {
            router.seen(|s| s.pushes) == 2
        });
    });
}

/// A bare put of a publisher's best-effort way rides as the way says whether its key is named or
/// its plan writes it: the first, with no plan, and the planned one after it both reach the
/// router on the best-effort channel, as the router's catch-all records the frame each came in.
/// CONTROL: the second was written from the plan. Turned red by a plain put sent by facts other
/// than its way's in either arm.
#[test]
fn a_bare_put_rides_as_its_way_says_named_or_planned() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_ip(sim.config());
        let params = PublishOptions::put()
            .with_reliability(Reliability::BestEffort)
            .plain_put_params()
            .expect("a plain put");
        assert!(!params.send.reliable, "the premise: a best-effort way");
        let (_hold, filter) = way_sent_by(&sim, &engine, &router, "demo/x", params);

        let before = plans(&engine);
        for _ in 0..2 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            plans(&engine) - before,
            1,
            "CONTROL: the second put is written from the plan"
        );
        sim.reads_until(&engine, "the router to receive both puts", || {
            router.seen(|s| s.samples.len()) == 2
        });
        assert_eq!(
            router.seen(|s| s.reliabilities.clone()),
            [Reliability::BestEffort; 2],
            "the named put and the planned one ride as the way says"
        );
    });
}

/// A plan stands while what it stands on does: once the router retracts the subscriber that
/// opened the filter, the hold that read it forgot the plan and the publisher's bare put is held
/// back, not written from the plan. CONTROL: the put before the retraction is written from it.
/// Turned red by a plan that does not stand on what the peers declared (`PlanInputs`), which
/// would send the put the filter holds back.
#[test]
fn a_plan_is_not_taken_once_a_peer_retracts_what_opened_its_filter() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config());
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let before = plans(&engine);
        for _ in 0..2 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            plans(&engine) - before,
            1,
            "CONTROL: the second put is written from the plan"
        );

        router.send(Command::PushThenUndeclareSubscriber(1, "demo/x", b"v"));
        sim.reads_until(&engine, "the filter to shut", || {
            engine.write_filter_active(filter)
        });
        let before = plans(&engine);
        assert_eq!(
            engine.put_bare(filter, b"v"),
            FilteredPut::Suppressed,
            "no subscriber is left: the put is held back"
        );
        assert_eq!(
            plans(&engine),
            before,
            "the plan made before the retraction is not taken"
        );
    });
}

/// A plan stands while the link it was made over does: once that link is lost and the router
/// dialled again, the first bare put is sent by the filter's answer and its key's naming over the
/// new link and plans anew, and the puts after it are written from the new plan and reach the new
/// router. Turned red by a plan that outlives the link it was made over, or by one never made
/// again.
#[test]
fn a_plan_is_made_again_over_a_link_dialled_again() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let (_hold, filter) = way_on(&sim, &engine, &router, "demo/x");
        let before = plans(&engine);
        for _ in 0..2 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            plans(&engine) - before,
            1,
            "CONTROL: the second put is written from the plan"
        );

        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        let router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 10, "the session to ask again", || {
            router.seen(|s| s.interests) >= 1
        });
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.steps_with_time(&engine, 10, "the filter to open again", || {
            !engine.write_filter_active(filter)
        });
        let (plans_before, named_before) = (plans(&engine), namings(&engine));
        for _ in 0..3 {
            assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
        }
        assert_eq!(
            namings(&engine) - named_before,
            1,
            "the first put over the new link names its key, and plans anew"
        );
        assert_eq!(
            plans(&engine) - plans_before,
            2,
            "the puts after it are written from the new plan"
        );
        sim.steps_with_time(&engine, 10, "the new router to receive the puts", || {
            router.seen(|s| s.pushes) == 3
        });
    });
}

/// A put with options for the session alone, whose destination admits no peer, is answered by its
/// write filter's word with nothing taken: held back, it answers `Suppressed` and reaches no link.
/// CONTROL: once a peer's subscriber opens the filter, the same put is answered as the reach it
/// states ([`answer_to_the_session_alone`]), and one to any destination as sent. Turned
/// red by a put no face's take decided that is answered as sent without its filter's word
/// (`Session::put_on_links`, `Session::way_of`), or that asks it under a take.
#[test]
fn a_put_no_face_decides_is_answered_by_its_filters_word() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config());
        let filter = filter_on(&engine, "demo/x");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        // The router ended its answer: it holds no subscriber.
        sim.rest(&engine);
        let local =
            PublishOptions::put().with_locality(wz_session_core::locality::Locality::SessionLocal);
        let before = takes(&engine);
        assert_eq!(
            engine.publish_filtered(filter, b"v", wz_capi_port::FilteredWrite::Options(&local)),
            FilteredPut::Suppressed,
            "no subscriber yet: the put is held back"
        );
        assert_eq!(takes(&engine) - before, 0, "its filter's word answers it");
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
        assert_eq!(
            engine.publish_filtered(filter, b"v", wz_capi_port::FilteredWrite::Options(&local)),
            answer_to_the_session_alone().0,
            "by the reach it states"
        );
        assert_eq!(router.seen(|s| s.pushes), 0, "no link was sent either put");
        let any = PublishOptions::put();
        assert!(
            matches!(
                engine.publish_filtered(filter, b"v", wz_capi_port::FilteredWrite::Options(&any)),
                FilteredPut::Sent(Ok(_))
            ),
            "CONTROL: the open filter lets one to any destination through"
        );
    });
}

/// A router stand-in and a session of `sim` open to it under `aggregate-filter-match` at `rule`.
#[cfg(feature = "declare")]
fn open_matching_aggregates_by(
    sim: &Sim,
    rule: wz_session_core::policy::AggregateFilterMatch,
) -> (StandIn, crate::EngineHold<IpEngine>) {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_aggregate_filter_match(rule)
        .expect("the test build keeps every value of aggregate-filter-match in its domain");
    let router = sim.stream_stand_in();
    let engine = sim.open_ip_under(sim.stream_config(), policy);
    (router, engine)
}

/// A write filter on `key` whose Interest asks its peers for an aggregated answer, as a zenoh-pico
/// client's publisher asks, or that asks nothing for `aggregate` `None`.
#[cfg(feature = "declare")]
fn filter_asking(engine: &IpEngine, key: &'static str, aggregate: Option<bool>) -> FilterId {
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            &WireKey::literal(),
            aggregate.map(|aggregate| InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id
}

/// A write filter that asked its peers for an aggregated answer, as a zenoh-pico client's publisher
/// asks, is opened under `aggregate-filter-match`'s `equals` only by a declaration on its own
/// key of a peer that answers the session's Interests, and under `intersects` by one whose key
/// meets its own. The router answers the filter's Interest with a subscriber on a wider key, as a
/// router answers one aggregated for another filter, then declares one on the filter's key. The
/// CONTROL is the filter on the same key that asks nothing, which the wider key opens under either
/// value, so the closed filter is read after the declaration arrived. Turned red by a verdict that
/// reads every filter by intersection (`Peers::declares_asked`), a session whose filters do not
/// read its policy (`Declarations::peers`), or a peer's tables that do not take a stamped answer for
/// one (`RemoteDeclPeer::interest_named`).
#[cfg(feature = "declare")]
#[test]
fn an_aggregated_filter_is_opened_by_a_declaration_on_its_own_key_alone_under_equals() {
    each_seed(|seed| {
        use wz_session_core::policy::AggregateFilterMatch;

        const KEY: &str = "demo/agg/a";
        for rule in [
            AggregateFilterMatch::Intersects,
            AggregateFilterMatch::Equals,
        ] {
            let sim = Sim::new(seed);
            let (router, engine) = open_matching_aggregates_by(&sim, rule);
            let aggregated = filter_asking(&engine, KEY, Some(true));
            let control = filter_asking(&engine, KEY, None);
            // The filter's Interest, which the initial one of a peer's session is not.
            let asked = || {
                router.seen(|s| {
                    s.interest_ids
                        .iter()
                        .rev()
                        .copied()
                        .find(|&id| id != wz_session_core::extbound::INITIAL_INTEREST_ID)
                })
            };
            sim.reads_until(&engine, "the router to see the filter's Interest", || {
                asked().is_some()
            });
            let interest = asked().expect("the filter's Interest arrived");
            router.send(Command::AnswerSubscriber(interest, 7, "demo/agg/**"));
            sim.reads_until(&engine, "the wider subscriber to open the control", || {
                !engine.write_filter_active(control)
            });
            assert_eq!(
                engine.write_filter_active(aggregated),
                rule == AggregateFilterMatch::Equals,
                "{rule:?}: the wider key opens the aggregated filter under intersects alone"
            );
            router.send(Command::DeclareSubscriber(8, KEY));
            sim.reads_until(
                &engine,
                "a subscriber on the key to open the filter",
                || !engine.write_filter_active(aggregated),
            );
        }
    });
}

/// The answers a peer sends under the subscriber id `0`, one for each filter's Interest, open every
/// filter: a listener that keeps no row of an Interest answers it so, and a session with more
/// publishers than that listener keeps Interests of must reach it with each of them. The CONTROL
/// is a filter whose Interest is not answered, which stays shut. Turned red by a peer's rows that
/// hold one subscriber of the id `0` (`RemoteDeclTable::apply_declared`), whose next answer shuts
/// the filter the one before it opened.
#[cfg(feature = "declare")]
#[test]
fn answers_under_the_subscriber_id_zero_open_each_filter_they_answer() {
    use wz_session_core::policy::AggregateFilterMatch;

    /// More than the Interests one peer's side of a listener keeps by default.
    const FILTERS: usize = 40;
    let keys: Vec<&'static str> = (0..FILTERS)
        .map(|at| &*Box::leak(format!("demo/many/{at}").into_boxed_str()))
        .collect();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = open_matching_aggregates_by(&sim, AggregateFilterMatch::Equals);
        let shut = filter_asking(&engine, "demo/many/unanswered", Some(true));
        sim.rest(&engine);
        let filters: Vec<FilterId> = keys
            .iter()
            .map(|key| {
                let before = router.seen(|s| s.interest_ids.len());
                let filter = filter_asking(&engine, key, Some(true));
                sim.reads_until(&engine, "the router to see the filter's Interest", || {
                    router.seen(|s| s.interest_ids.len()) > before
                });
                let interest = router
                    .seen(|s| s.interest_ids.last().copied())
                    .expect("the filter's Interest arrived");
                router.send(Command::AnswerSubscriber(interest, 0, key));
                sim.reads_until(&engine, "the answer to open its filter", || {
                    !engine.write_filter_active(filter)
                });
                filter
            })
            .collect();
        sim.rest(&engine);
        let open = filters
            .iter()
            .filter(|&&filter| !engine.write_filter_active(filter))
            .count();
        assert_eq!(open, FILTERS, "seed {seed:#x}: the filters left open");
        assert!(engine.write_filter_active(shut), "CONTROL: seed {seed:#x}");
    });
}

/// A write filter that asked for an aggregated answer is opened under `equals` by a subscriber on
/// a wider key that a peer answering no Interest pushed, as a zenoh-pico peer a client dials pushes
/// what it holds: nobody aggregated it, so it is a subscriber of the filter's key, and a put is
/// sent to it, where zenoh-pico's client keeps the filter shut and answers each put `Z_OK` and
/// sends it nowhere. The CONTROL is the filter before the declaration, which matches nobody.
/// Compiled where the stand-in's session core answers no Interest itself, and the stand-in ends none
/// (`Command::MuteInterests`), so it is such a peer. Turned red by a filter that reads every peer's
/// rows by equality under `equals` (`Peers::declares_asked`).
#[cfg(all(feature = "declare", not(wz_interest_answer)))]
#[test]
fn a_peer_that_answers_no_interest_opens_an_aggregated_filter_by_a_wider_key_under_equals() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_session_core::policy::AggregateFilterMatch;

        let (router, engine) = open_matching_aggregates_by(&sim, AggregateFilterMatch::Equals);
        router.send(Command::MuteInterests);
        sim.rest(&engine);
        let aggregated = filter_asking(&engine, "demo/agg/a", Some(true));
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        assert!(
            engine.write_filter_active(aggregated),
            "CONTROL: no subscriber yet"
        );
        router.send(Command::DeclareSubscriber(7, "demo/agg/**"));
        sim.reads_until(
            &engine,
            "the pushed wider subscriber to open the filter",
            || !engine.write_filter_active(aggregated),
        );
        assert_eq!(
            engine.put_plain_filtered(aggregated, b"v", &params),
            FilteredPut::Sent(Ok(0))
        );
        sim.reads_until(&engine, "the router to receive the put", || {
            router.seen(|s| s.pushes) == 1
        });
    });
}

/// A peer's answer to one filter's Interest changes nothing of another's: a filter that asked for an
/// aggregated answer, which a wider key the peer pushed opened, stays open while the peer answers the
/// filter beside it and ends that answer, before or after its own Interest was answered, and its puts
/// are sent. The end of its own answer, which told of nobody on its key, shuts it under `equals`. The
/// CONTROL is the filter beside it, open by the answer on its own key past the end of that answer.
/// Compiled as the test above is, so the stand-in ends the answers it is told to. Turned red by
/// a rule read off the peer and not off the filter's own answer (`Peers::declares_asked`), or by an
/// end that leaves its filter the answer it had (`SessionTables::filter_answered`).
#[cfg(all(feature = "declare", not(wz_interest_answer)))]
#[test]
fn the_end_of_one_filters_answer_leaves_the_others_open() {
    each_seed(|seed| {
        use wz_session_core::policy::AggregateFilterMatch;

        const OWN: &str = "demo/agg/a";
        const BESIDE: &str = "demo/agg/b";
        for initial_end in [false, true] {
            let sim = Sim::new(seed);
            let (router, engine) = open_matching_aggregates_by(&sim, AggregateFilterMatch::Equals);
            router.send(Command::MuteInterests);
            sim.rest(&engine);
            let filters = [OWN, BESIDE].map(|key| filter_asking(&engine, key, Some(true)));
            sim.rest(&engine);
            let asked: Vec<u64> = router.seen(|s| {
                s.interest_ids
                    .iter()
                    .copied()
                    .filter(|&id| id != wz_session_core::extbound::INITIAL_INTEREST_ID)
                    .collect()
            });
            let [own, beside] = asked[..] else {
                panic!("each filter asks its own: {asked:?}");
            };
            let shut = || filters.map(|filter| engine.write_filter_active(filter));
            let held = || filters.map(|filter| engine.holds_back(filter));
            router.send(Command::DeclareSubscriber(7, "demo/agg/**"));
            if initial_end {
                router.send(Command::FinishInitial);
            }
            sim.rest(&engine);
            assert_eq!((shut(), held()), ([false; 2], [false; 2]), "pushed to it");
            router.send(Command::AnswerSubscriber(beside, 8, BESIDE));
            sim.rest(&engine);
            assert_eq!((shut(), held()), ([false; 2], [false; 2]), "one answered");
            router.send(Command::EndAnswer(beside));
            sim.rest(&engine);
            assert_eq!((shut(), held()), ([false; 2], [false; 2]), "and ended");
            router.send(Command::EndAnswer(own));
            sim.rest(&engine);
            assert_eq!((shut(), held()), ([true, false], [true, false]), "its own");
        }
    });
}

/// Each put a write filter holds back is counted, a plain one and one with options alike, and a
/// put the filter lets through is not. Turned red by a held-back put that is answered without
/// `Session::count_held_back`, or by a count of a put that is sent.
#[test]
fn a_put_its_write_filter_holds_back_is_counted() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config());
        let filter = filter_on(&engine, "demo/x");
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        // The router ended its answer: it holds no subscriber.
        sim.rest(&engine);
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        assert_eq!(engine.held_back_puts(), 0);
        for _ in 0..3 {
            assert_eq!(
                engine.put_plain_filtered(filter, b"v", &params),
                FilteredPut::Suppressed
            );
        }
        let options = PublishOptions::put().with_attachment(b"a");
        assert_eq!(
            engine.publish_filtered(filter, b"v", wz_capi_port::FilteredWrite::Options(&options)),
            FilteredPut::Suppressed
        );
        assert_eq!(engine.held_back_puts(), 4, "each held-back put is counted");
        assert!(engine.holds_back(filter), "asked before it is made");
        assert_eq!(engine.held_back_puts(), 5, "and counted by the answer");
        assert!(
            !engine.may_be_kept(filter),
            "no plan of a filter that holds"
        );
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
        assert_eq!(
            engine.put_plain_filtered(filter, b"v", &params),
            FilteredPut::Sent(Ok(0))
        );
        assert!(!engine.holds_back(filter), "a filter that is open");
        assert_eq!(engine.held_back_puts(), 5, "a put that is sent is not");
    });
}

/// A put through a write filter the session undeclared sends nothing: its row is gone, so no
/// entity names its key (`Session::decide_put`), and it is refused as one of an entity gone and
/// counted as no put a filter held back, whether it states its plain way, brings nothing of its own or carries options. CONTROL: the puts made while
/// the filter stood are sent, and a put of another filter the same subscriber opened, made after
/// the held ones, is the next the router receives. Turned red by a put of an undeclared filter
/// that reaches a link or is answered as sent.
#[test]
fn a_put_of_an_undeclared_write_filter_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let gone = filter_on(&engine, "demo/x");
        let stays = filter_on(&engine, "demo/y");
        sim.reads_until(&engine, "the router to see the Interests", || {
            router.seen(|s| s.interests) > 0
        });
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        sim.reads_until(&engine, "the filters to open", || {
            !engine.write_filter_active(gone) && !engine.write_filter_active(stays)
        });
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        let options = PublishOptions::put().with_attachment(b"a");
        assert!(
            matches!(
                engine.put_plain_filtered(gone, b"v", &params),
                FilteredPut::Sent(Ok(_))
            ),
            "CONTROL: a plain put is sent while the filter stands"
        );
        assert!(
            matches!(
                engine.publish_filtered(gone, b"v", wz_capi_port::FilteredWrite::Options(&options)),
                FilteredPut::Sent(Ok(_))
            ),
            "CONTROL: so is one with options"
        );
        sim.reads_until(&engine, "the router to receive both puts", || {
            router.seen(|s| s.pushes) == 2
        });

        engine.undeclare_write_filter(gone);
        let held = engine.held_back_puts();
        let refused = FilteredPut::Sent(Err(wz_capi_port::FanoutError::EntityGone));
        assert_eq!(engine.put_plain_filtered(gone, b"v", &params), refused);
        assert_eq!(engine.put_bare(gone, b"v"), refused);
        assert_eq!(
            engine.publish_filtered(gone, b"v", wz_capi_port::FilteredWrite::Options(&options)),
            refused
        );
        assert_eq!(
            engine.held_back_puts(),
            held,
            "no filter held any of them back"
        );
        assert!(matches!(
            engine.put_plain_filtered(stays, b"v", &params),
            FilteredPut::Sent(Ok(_))
        ));
        sim.reads_until(
            &engine,
            "the router to receive the other filter's put",
            || router.seen(|s| s.pushes) > 2,
        );
        assert_eq!(
            router.seen(|s| s.pushes),
            3,
            "nothing of the undeclared filter reached the router"
        );
    });
}

/// A subscriber the face's rows have no room for does not leave its put unsent: past the quota of
/// the peer's declarations the write filter on the refused subscriber's key opens and the put
/// reaches the router, as zenoh-pico, whose rows grow on its heap, holds every declaration and
/// sends it. The CONTROL is that filter holding its put back while the rows held what the peer
/// declared, of a key the held subscriber does not meet. Turned red by a refusal that leaves the
/// rows read as whole (`RemoteDeclPeer::reaches`), or that moves nothing the filters read
/// (`RemoteDeclTable::missed`).
#[test]
fn a_subscriber_past_the_peers_quota_opens_the_filter_rather_than_lose_the_put() {
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::limits::SessionLimits;
    let mut limits = SessionLimits::defaults();
    if limits.select_max_remote_decls(Quota::at_most(1)).is_err() {
        // A build whose domain is one value states no lower quota.
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config().under(limits));
        let held = filter_on(&engine, "demo/held");
        let past = filter_on(&engine, "demo/past");
        sim.reads_until(&engine, "the router to see both Interests", || {
            router.seen(|s| s.interests) >= 2
        });
        // The router ended its answer: it holds no subscriber.
        sim.rest(&engine);
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        router.send(Command::DeclareSubscriber(1, "demo/held"));
        sim.reads_until(&engine, "the held subscriber to open its filter", || {
            !engine.write_filter_active(held)
        });
        assert_eq!(
            engine.put_plain_filtered(past, b"v", &params),
            FilteredPut::Suppressed,
            "CONTROL: no subscriber the rows hold meets its key"
        );
        router.send(Command::DeclareSubscriber(2, "demo/past"));
        sim.reads_until(&engine, "the refused subscriber to open the filter", || {
            !engine.write_filter_active(past)
        });
        assert_eq!(
            engine.put_plain_filtered(past, b"v", &params),
            FilteredPut::Sent(Ok(0))
        );
        sim.reads_until(&engine, "the router to receive the put", || {
            router.seen(|s| s.pushes) == 1
        });
    });
}

/// A session's calls on two threads, every schedule of them run by the model checker in the
/// simulated world of its first seed.
#[cfg(all(feature = "threads", feature = "model"))]
mod searches {
    use super::super::sim::every_schedule;
    use super::*;
    use wz_host_sync::model::scope;
    use wz_session_core::qos::CongestionControl;

    /// Puts of one publisher on two threads while one of them has its prepared put forgotten and
    /// kept again: a read beside the keep finds the slot being written and its put takes the
    /// session, so no put is sent from a slot half written, and every put reaches the router once.
    /// The CONTROL is that among the schedules a put beside the other thread's was sent as
    /// prepared and one took the session. Turned red by a read that finds no put and sends none
    /// (`Session::put_prepared`), or by a keep that leaves the slots as if one were being written
    /// (`HeldPuts::keep`); that a read is of one put whole is the slots' own search
    /// (`filter_verdicts::held`).
    #[cfg(wz_prepared_puts)]
    #[test]
    fn a_put_beside_one_that_keeps_its_slot_again_reads_no_slot_half_written() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;

        /// The puts of the two threads, which no more than each send as prepared.
        const BESIDE: usize = 4;
        let seen: Arc<[AtomicUsize; BESIDE + 1]> =
            Arc::new(core::array::from_fn(|_| AtomicUsize::new(0)));
        let counted = Arc::clone(&seen);
        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            // Blocking, so that a put that meets the other's send waits for it and is not dropped.
            let params = PublishOptions::put()
                .with_congestion_control(CongestionControl::Block)
                .plain_put_params()
                .expect("a plain put");
            let (_hold, filter) = way_sent_by(sim, &engine, &router, "demo/x", params);
            // Riding as its publisher was declared, as a door's bare put rides by its row's facts.
            let levels = wz_session_core::publish_options::QosLevels::of_plain(&params);
            let bare_put = || {
                let facts = crate::tests::facts_of(levels);
                assert_eq!(
                    engine.put_as_door(
                        filter,
                        b"v",
                        wz_capi_port::FilteredWrite::Bare(
                            facts,
                            wz_session_core::publish_options::WriteOwn::NONE
                        )
                    ),
                    FilteredPut::Sent(Ok(0))
                );
            };
            for _ in 0..3 {
                bare_put();
            }
            assert!(
                engine.prepared_stands(filter),
                "CONTROL: a put is kept before the threads start"
            );
            let ready = prepared(&engine);
            scope(|threads| {
                let keeper = threads.spawn(|| {
                    engine
                        .declare_entity_on_wire(
                            "other/s",
                            WireKey::literal(),
                            None,
                            wz_capi_port::ListenerAsk::subscriber(
                                Locality::Any,
                                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                            ),
                        )
                        .map(|_| ())
                        .expect("a session with rows left declares");
                    bare_put();
                    bare_put();
                });
                // A thread of its own, so that the keeper, which the join lets run first, is one
                // preemption away from a put read beside its keep.
                let beside = threads.spawn(|| {
                    bare_put();
                    bare_put();
                });
                keeper.join();
                beside.join();
            });
            let sent = prepared(&engine) - ready;
            counted[sent].fetch_add(1, Ordering::Relaxed);
            sim.reads_until(&engine, "the router to receive every put", || {
                router.seen(|s| s.pushes) == 3 + BESIDE
            });
        });
        let met = |sent: usize| seen[sent].load(Ordering::Relaxed) > 0;
        assert!(
            (1..=BESIDE).any(met),
            "CONTROL: a put of the two threads was sent as prepared"
        );
        assert!(
            (0..BESIDE).any(met),
            "CONTROL: one of them took the session"
        );
    }

    /// A bare put judged by the levels its entity wrote with, which another thread changes before the
    /// put has taken the session, is not sent by the old judgement beside the new way: it is answered
    /// not plain, and its door makes it again. CONTROL: the same put whose levels stand is sent.
    /// Turned red by a decision that does not judge the put again (`Session::rides_anew`).
    #[test]
    fn a_bare_put_whose_levels_change_before_its_take_is_not_plain() {
        use wz_capi_port::FilteredWrite;
        use wz_session_core::session_tables::FilterFacts;
        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let (_hold, filter) = way_on(sim, &engine, &router, "demo/x");
            let session: &IpEngine = &engine;
            for changed in [false, true] {
                let facts = FilterFacts::zero();
                let send_with = |congestion| {
                    facts
                        .word()
                        .store(levels_under(congestion).to_bits(), Ordering::SeqCst);
                };
                send_with(CongestionControl::Block);
                // A put judges its levels before the first lock it waits for, and where its legs take
                // the session themselves each judges them for itself.
                let judgements = if cfg!(any(wz_face_places, wz_send_lock)) {
                    1
                } else {
                    2
                };
                let put = scope(|threads| {
                    let judged = session.takes.rides.load(Ordering::SeqCst) + judgements;
                    session
                        .change_write_filter(filter, |_| {
                            let putting = threads.spawn(|| {
                                session.publish_filtered(
                                    filter,
                                    b"v",
                                    FilteredWrite::Bare(
                                        &facts,
                                        wz_session_core::publish_options::WriteOwn::NONE,
                                    ),
                                )
                            });
                            while session.takes.rides.load(Ordering::SeqCst) < judged {
                                wz_host_sync::yield_now();
                            }
                            if changed {
                                send_with(CongestionControl::Drop);
                            }
                            (putting, None)
                        })
                        .expect("the session holds the filter")
                        .join()
                });
                let answer = if changed {
                    FilteredPut::NotPlain
                } else {
                    FilteredPut::Sent(Ok(0))
                };
                assert_eq!(put, answer, "changed: {changed}");
            }
        });
    }

    /// A put after another thread's hold that wrote: that hold forgot the prepared put as it let
    /// go, before it let the lock go, so the put, which reads the slot after, finds none and takes
    /// the session rather than send what was prepared before the write. Turned red by a prepared
    /// put forgotten after the lock is let go of, or not at all, by a hold of another thread
    /// (`Declarations::write_verdicts_at`).
    #[cfg(wz_prepared_puts)]
    #[test]
    fn a_put_after_another_threads_hold_that_wrote_takes_the_session() {
        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let (_hold, filter) = way_on(sim, &engine, &router, "demo/x");
            let bare_put = || {
                assert_eq!(engine.put_bare(filter, b"v"), FilteredPut::Sent(Ok(0)));
            };
            for _ in 0..3 {
                bare_put();
            }
            let ready = prepared(&engine);
            bare_put();
            assert_eq!(
                prepared(&engine) - ready,
                1,
                "CONTROL: a put before the other thread's hold is sent as prepared"
            );
            scope(|threads| {
                threads
                    .spawn(|| {
                        engine
                            .declare_entity_on_wire(
                                "other/s",
                                WireKey::literal(),
                                None,
                                wz_capi_port::ListenerAsk::subscriber(
                                    Locality::Any,
                                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                                ),
                            )
                            .map(|_| ())
                            .expect("a session with rows left declares");
                    })
                    .join();
            });
            assert!(
                !engine.prepared_stands(filter),
                "the other thread's hold forgot the prepared put"
            );
            let ready = prepared(&engine);
            bare_put();
            assert_eq!(
                prepared(&engine),
                ready,
                "the put after the other thread's hold takes the session"
            );
            for _ in 0..2 {
                bare_put();
            }
            let ready = prepared(&engine);
            bare_put();
            assert_eq!(
                prepared(&engine) - ready,
                1,
                "CONTROL: the takes after it prepared the put again"
            );
        });
    }
}
