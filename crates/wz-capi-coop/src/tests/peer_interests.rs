// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's Interests in what a session holds, asked over the link the session dialled to it: a
//! frame of more CURRENT Interests than the rows of the session's side keep owed, each answered
//! once, with its subscriber and its Final; a FUTURE Interest answered by a later declaration
//! itself; and none answered by a link that answers no Interest.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list: the peer is
//! the router stand-in announcing itself a client, which runs only when the session waits or the
//! test turns the world, so what the peer was answered is the script's and not the host's
//! scheduling.

#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
use std::sync::Arc;

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
use wz_session_core::policy::RepeatedCurrentInterest;
use wz_session_core::sink::SampleRef;
#[cfg(any(feature = "interest-answer", wz_initial_final))]
use wz_session_core::WhatAmI;

#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
use super::current_only;
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
use super::sim::StandIn;
#[cfg(any(feature = "interest-answer", wz_initial_final))]
use super::sim::STAND_IN_AT;
use super::sim::{each_seed, Sim};
#[cfg(any(feature = "interest-answer", wz_initial_final))]
use super::ROUTER_ZID;
use super::{CatchAll, Command};
#[cfg(feature = "interest-answer")]
use crate::CoopConfig;
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
use crate::EngineHold;

/// The config of a peer session dialled to the stand-in, and its policies with its links answering
/// their peers' Interests (the `interest-answer` policy on, which upstream leaves off).
#[cfg(feature = "interest-answer")]
pub(super) fn answering(
    sim: &Sim,
) -> (crate::tests::Stated, wz_session_core::policy::SessionPolicy) {
    let config = sim.config().with(|config| CoopConfig {
        whatami: WhatAmI::Peer,
        ..config
    });
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    (config, policy)
}

/// A subscriber of `engine` on `key` that hands nothing on.
fn quiet_subscriber<L: crate::engine::CoopLinks + 'static>(
    engine: &crate::engine::Session<L, super::sim::SetClock>,
    key: &str,
) {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the session declares the subscriber");
}

/// A peer session whose links answer their peers' Interests under `value` of the
/// `repeated-current-interest` policy, dialled to the stand-in.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
fn open_answering_as(
    sim: &Sim,
    value: RepeatedCurrentInterest,
    tune: impl FnOnce(&mut super::Stated),
) -> EngineHold<super::sim::SimEngine> {
    let (mut config, mut policy) = answering(sim);
    tune(&mut config);
    // Both values are in the domain of a build whose policies a document selects, as a test's.
    policy
        .select_repeated_current_interest(value)
        .expect("a test build admits either value");
    sim.open_under(config, policy)
}

/// A subscriber of `engine` on `key` that counts what it is handed.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
pub(super) fn counted_subscriber<L: crate::CoopLinks + 'static>(
    engine: &crate::Session<L, super::sim::SetClock>,
    key: &'static str,
) -> Arc<AtomicUsize> {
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
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
pub(super) fn answers_to(peer: &StandIn, id: u64) -> (usize, usize) {
    peer.seen(|s| {
        let count = |of: &[u64]| of.iter().filter(|asked| **asked == id).count();
        (count(&s.subscriber_answers), count(&s.interest_finals))
    })
}

/// Read `engine` until the Final of an Interest the peer asks after all it asked before.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
pub(super) fn fenced(sim: &Sim, engine: &super::sim::SimEngine, peer: &StandIn) {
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
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
#[test]
fn a_frame_of_more_current_interests_than_the_rows_keep_has_each_answered_once() {
    const FROM: u64 = 300;
    let quota = wz_session_core::caps::MAX_INBOUND_SUB_INTERESTS.min(16);
    let asked = u64::try_from(quota).expect("a quota of rows a u64 counts") + 2;
    each_seed(|seed| {
        for value in [
            RepeatedCurrentInterest::AnswerEach,
            RepeatedCurrentInterest::AnswerOnce,
        ] {
            let sim = Sim::new(seed);
            let peer =
                sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Client, CatchAll::None);
            let engine = open_answering_as(&sim, value, |config| {
                config
                    .limits
                    .select_max_inbound_sub_interests(
                        wz_session_core::limit_binding::Quota::at_most(quota),
                    )
                    .expect("a session may state a quota under its build's");
            });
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

/// A subscriber a peer's session declares after a client asked it for its subscribers, current and
/// future, is told to that client by the declaration itself, with no Interest's id, as a FUTURE
/// Interest is answered, under the `interest-answer` policy on: the client's face is told only
/// what the Interest it keeps asks for, and the session is not stepped after the declaration (the
/// world turns its stand-in alone), so nothing but the declaration's own fan-out tells it. The
/// CONTROL is the Interest's `DeclareFinal` with no subscriber before it, the session holding
/// none. Turned red by a link that drops the Interest under the policy on, by a client's face that
/// keeps nothing of what it is asked (then told nothing of the subscriber), or by a FUTURE
/// declaration stamped with the Interest's id. Run under each seed of `SEEDS`.
#[cfg(feature = "interest-answer")]
#[test]
fn a_subscriber_declared_after_a_peers_interest_is_answered_by_the_declaration() {
    const INTEREST: u64 = 41;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer =
            sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Client, CatchAll::None);
        let (config, policy) = answering(&sim);
        let engine = sim.open_under(config, policy);
        peer.send(Command::AskSubscribers(INTEREST, "demo/**"));
        sim.reads_until(&engine, "the session to answer the Interest", || {
            peer.seen(|s| s.interest_finals.contains(&INTEREST))
        });
        assert!(
            !peer.seen(|s| s.subscriber_answers.contains(&INTEREST)),
            "CONTROL: seed {seed:#x}: no subscriber answered the Interest before one is declared"
        );
        let declared_before = peer.seen(|s| s.subscribers.len());
        quiet_subscriber(&engine, "demo/a");
        sim.turns_until(
            "the declaration the Interest asks for, the session unstepped",
            || peer.seen(|s| s.subscribers.len() > declared_before),
        );
        assert!(
            !peer.seen(|s| s.subscriber_answers.contains(&INTEREST)),
            "seed {seed:#x}: a FUTURE declaration is told with no Interest's id"
        );
    });
}

/// A session whose links answer no Interest answers none a peer asks on a link, as zenoh-pico's
/// unicast session answers none: one built without this crate's `interest-answer` (as the
/// zenoh-pico preset builds a peer), or with it under the session's policy of that name off, the
/// default. No `DeclareFinal` names the Interest, and a subscriber declared after it reaches the
/// peer as a declaration and not as an answer. The CONTROLs are that declaration, and that the
/// session read the Interest and passed it, which a stand-in that announces itself a router asks no
/// client. It runs where the
/// session listens, joins groups or its core answers, which another crate of the graph turns on:
/// there the link's read passes the Interest where the core answers (`lent_interest`) and has no
/// answer where it does not. Over datagrams the read of a build that asks for what a link lost
/// (`lost-declarations-asked`) hands it, as one may ask for a key whose declaration was lost, and it
/// is answered no more than over a stream. The absence is read once the world rests with the session,
/// the Interest sent before the declaration. Turned red by an answer reaching a link that answers none
/// (the policy not read, `DirectSink::passes_interests`).
/// Run under each seed of `SEEDS`.
#[cfg(wz_initial_final)]
#[test]
fn a_link_that_answers_no_interest_leaves_a_peers_unanswered() {
    use core::sync::atomic::Ordering;
    use wz_session_core::driver_loop::RecordKind;

    const INTEREST: u64 = 41;
    each_seed(|seed| {
        for (stream, counts) in [
            (true, super::PASSED_AND_HANDED),
            (false, super::PASSED_AND_HANDED_LOSSY),
        ] {
            let sim = Sim::new(seed);
            let (at, role) = (STAND_IN_AT, WhatAmI::Client);
            let (peer, config) = if stream {
                (
                    sim.tcp_stand_in_announcing(at, ROUTER_ZID, role, CatchAll::None),
                    sim.stream_config(),
                )
            } else {
                (
                    sim.stand_in_announcing(at, ROUTER_ZID, role, CatchAll::None),
                    sim.config(),
                )
            };
            let engine = sim.open_ip(config);
            peer.send(Command::AskSubscribers(INTEREST, "demo/**"));
            let declared_before = peer.seen(|s| s.subscribers.len());
            quiet_subscriber(&engine, "demo/a");
            sim.reads_until(&engine, "CONTROL: the declaration", || {
                peer.seen(|s| s.subscribers.len() > declared_before)
            });
            sim.rest(&engine);
            assert_eq!(
                (
                    engine.takes.interests_passed.load(Ordering::SeqCst),
                    engine.takes.record_hands[RecordKind::Interest as usize].load(Ordering::SeqCst),
                ),
                counts,
                "CONTROL: seed {seed:#x}, stream {stream}: the session read the Interest"
            );
            assert!(
                !peer.seen(|s| s.interest_finals.contains(&INTEREST)),
                "seed {seed:#x}, stream {stream}: no DeclareFinal answers the Interest"
            );
            assert!(
                !peer.seen(|s| s.subscriber_answers.contains(&INTEREST)),
                "seed {seed:#x}, stream {stream}: no subscriber answers it"
            );
        }
    });
}
