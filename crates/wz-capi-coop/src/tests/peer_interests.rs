// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's CURRENT Interests in what a session holds, asked over the link the session dialled
//! to it, as a frame of more of them than the rows of the session's side keep owed: each is
//! answered once, with its subscriber and its Final.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list: the peer is
//! the router stand-in announcing itself a client, which runs only when the session waits or the
//! test turns the world, so what the peer was answered is the script's and not the host's
//! scheduling.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::RepeatedCurrentInterest;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim, SimEngine, StandIn, STAND_IN_AT};
use super::{current_only, CatchAll, Command, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// A peer session whose links answer their peers' Interests (the `interest-answer` policy on)
/// under `value` of the `repeated-current-interest` policy, dialled to the stand-in.
fn open_answering_under(sim: &Sim, value: RepeatedCurrentInterest) -> EngineHold<SimEngine> {
    let config = sim.config().with(|config| CoopConfig {
        whatami: WhatAmI::Peer,
        ..config
    });
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    // Both values are in the domain of a build whose policies a document selects, as a test's.
    policy
        .select_repeated_current_interest(value)
        .expect("a test build admits either value");
    sim.open_under(config, policy)
}

/// A subscriber of `engine` on `key` that counts what it is handed.
fn counted_subscriber(engine: &SimEngine, key: &'static str) -> Arc<AtomicUsize> {
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    received
}

/// How many subscriber answers and Finals the peer was sent for its Interest `id`.
fn answers_to(peer: &StandIn, id: u64) -> (usize, usize) {
    peer.seen(|s| {
        let count = |of: &[u64]| of.iter().filter(|asked| **asked == id).count();
        (count(&s.subscriber_answers), count(&s.interest_finals))
    })
}

/// Read `engine` until the Final of an Interest the peer asks after all it asked before.
fn fenced(sim: &Sim, engine: &SimEngine, peer: &StandIn) {
    const FENCE: u64 = 99;
    peer.send(current_only(FENCE, "demo/**"));
    sim.reads_until(engine, "the fence's Final", || {
        answers_to(peer, FENCE).1 == 1
    });
}

/// A frame of more CURRENT Interests of distinct ids than the rows of the peer's side keep has
/// each answered once with its subscriber and its Final under either value: under `answer-once`
/// an Interest that finds the rows that keep what is put off at their quota is answered as it is
/// read, as a read with nothing owed answers it, and those put off at the frame's end. Turned red
/// by an Interest no row could keep owed that is answered by nothing (`OnceRead::NoRoom` taken
/// as kept). Run under each seed of `SEEDS`.
#[test]
fn a_frame_of_more_current_interests_than_the_rows_keep_has_each_answered_once() {
    const FROM: u64 = 300;
    let asked = u64::try_from(wz_session_core::caps::MAX_INBOUND_SUB_INTERESTS)
        .expect("a quota of rows a u64 counts")
        + 2;
    each_seed(|seed| {
        for value in [
            RepeatedCurrentInterest::AnswerEach,
            RepeatedCurrentInterest::AnswerOnce,
        ] {
            let sim = Sim::new(seed);
            let peer =
                sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Client, CatchAll::None);
            let engine = open_answering_under(&sim, value);
            let _asked = counted_subscriber(&engine, "demo/a/x");
            peer.send(Command::AskInFrame(
                (FROM..FROM + asked).map(|id| (id, "demo/**")).collect(),
            ));
            fenced(&sim, &engine, &peer);
            // What a face put off is written in the order it was kept, which the fence's own may
            // pass.
            sim.reads_until(&engine, "each Interest's Final", || {
                (FROM..FROM + asked).all(|id| answers_to(&peer, id).1 != 0)
            });
            for id in FROM..FROM + asked {
                assert_eq!(
                    answers_to(&peer, id),
                    (1, 1),
                    "{value:?}: Interest {id} answered once"
                );
            }
        }
    });
}
