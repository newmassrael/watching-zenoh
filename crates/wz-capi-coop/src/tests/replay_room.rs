// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a new link's peer is told of the session's declarations as its link has room for them: as
//! many as the link takes when it comes up, the rest as it makes room, with no time waited for and
//! the session served meanwhile, and the `DeclareFinal` of the initial interest behind the last.
//! A link that takes none of them for `DECLARATION_SYNC_TX_NO_PROGRESS_MS` ends, where the limit
//! states a time.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the link has
//! no room from the moment it comes up, and what the peer reads is what the test gives room for.

use core::num::NonZeroU64;

use wz_capi_port::{EntityRow, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{
    each_seed, room_for_one_write, withhold_room_beside, IpEngine, Sim, StandIn, STAND_IN_AT,
};
use super::{config_zid, CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold, InitialFinal};

/// The subscribers the session holds when its link is lost: more than its link keeps frames of.
const KEYS: [&str; 12] = [
    "room/00", "room/01", "room/02", "room/03", "room/04", "room/05", "room/06", "room/07",
    "room/08", "room/09", "room/10", "room/11",
];

/// The time with no declaration out a session here gives its replay up at, where it states one,
/// well inside its lease.
const GIVE_UP_MS: u64 = 400;

/// How many steps settle the session at one time ([`settle`]), past what any change here takes.
const SETTLE_STEPS: usize = 32;

/// The step of the moving clock.
const STEP_MS: u32 = 10;

/// A peer session's config that sends each message in a frame of its own, dials a lost link again
/// and gives a replay up after `give_up_ms` (`0` never).
fn config_of(sim: &Sim, give_up_ms: u64) -> CoopConfig {
    let mut limits = SessionLimits::defaults();
    if give_up_ms != 0 {
        limits
            .select_declaration_sync_tx_no_progress_ms(give_up_ms as usize)
            .expect("a host build's domain holds every time");
    }
    let config = sim.config();
    CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xd1),
        initial_final: InitialFinal::EVERY_PEER_LINK,
        tx_queue: TxQueueConf {
            no_progress_us: None,
            expiry_keeps_session: true,
            batching: false,
            ..config.tx_queue
        },
        endpoints: vec![format!("tcp/{STAND_IN_AT}")],
        redial_ms: NonZeroU64::new(50),
        open_timeout_ms: 300,
        limits,
        ..config
    }
}

/// A subscriber on `key` that hears nothing the test reads.
fn subscribe(engine: &IpEngine, key: &str) -> EntityRow {
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("a session with ids left declares")
        .id
}

/// The ids of the subscribers `peer` was told, in the order they arrived.
fn told(peer: &StandIn) -> Vec<u64> {
    peer.seen(|seen| seen.subscribers.clone())
}

/// The places among the declarations `peer` was told of each `DeclareFinal` of the initial
/// interest.
fn finals(peer: &StandIn) -> Vec<usize> {
    peer.seen(|seen| seen.initial_finals.clone())
}

/// The clock of `sim` in milliseconds.
fn now_ms(sim: &Sim) -> u64 {
    sim.clock().now_us() / 1_000
}

/// Step `engine` and turn the world, the clock standing still, until whatever they do at this time is
/// done: a link that owes its stack a write never rests (`Sim::rest`), so the steps are counted.
fn settle(sim: &Sim, engine: &EngineHold<IpEngine>) {
    for _ in 0..SETTLE_STEPS {
        SessionDrive::step_once(&**engine, 0).expect("a session without its read task steps");
        sim.turn();
    }
}

/// A stand-in peer listening where the session dials.
fn peer_of(sim: &Sim) -> StandIn {
    sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None)
}

/// A session that holds [`KEYS`] as subscribers, whose link was lost and dialled again, the new
/// link with no room from the moment it came up.
struct Relinked {
    peer: StandIn,
    engine: EngineHold<IpEngine>,
    /// The session's rows of [`KEYS`], in their order.
    rows: Vec<EntityRow>,
    /// The ids the first peer was told them under, in its order.
    live: Vec<u64>,
}

/// [`Relinked`] under a config of `give_up_ms`. CONTROL: the first peer was told every subscriber
/// once, and the new one, its world at rest, none, while the session owes it some.
fn relinked(sim: &Sim, give_up_ms: u64) -> Relinked {
    let first = peer_of(sim);
    let engine = sim.open_ip(config_of(sim, give_up_ms));
    let rows = KEYS.iter().map(|key| subscribe(&engine, key)).collect();
    sim.rest(&engine);
    let live = told(&first);
    assert_eq!(
        live.len(),
        KEYS.len(),
        "CONTROL: the first peer was told each"
    );
    drop(first);
    sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
    *engine
        .takes
        .after_bring_up
        .lock()
        .expect("no test hook panicked") = Some(Box::new(|| withhold_room_beside(STAND_IN_AT)));
    let peer = peer_of(sim);
    sim.steps_with_time(&engine, STEP_MS, "the link to be dialled again", || {
        engine.faces_up() == 1
    });
    settle(sim, &engine);
    assert_eq!(told(&peer), [], "CONTROL: the link took none");
    assert!(
        !engine.declarations_synced(),
        "CONTROL: the link kept not every one"
    );
    Relinked {
        peer,
        engine,
        rows,
        live,
    }
}

/// A link with no room is told the rest of the session's declarations as it makes room, each once
/// and in the order the session made them, and the Final behind the last, with no time passed.
/// Turned red by a replay whose next turn waits on a time, one that ends its link where it finds no
/// room, or a Final sent while a declaration is owed (`Replays::tell_owed`).
#[test]
fn a_new_link_is_told_the_rest_as_it_makes_room_and_the_final_last() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let Relinked {
            peer, engine, live, ..
        } = relinked(&sim, 0);
        let since_ms = now_ms(&sim);
        let sends = KEYS.len() + usize::from(cfg!(wz_initial_final));
        for given in 1..=sends {
            room_for_one_write(STAND_IN_AT);
            settle(&sim, &engine);
            assert_eq!(
                told(&peer),
                live[..given.min(KEYS.len())],
                "seed {seed:#x}: one declaration for each room given"
            );
        }
        let last = if cfg!(wz_initial_final) {
            vec![sends]
        } else {
            Vec::new()
        };
        assert_eq!(finals(&peer), last, "seed {seed:#x}: the Final once, last");
        assert!(engine.declarations_synced(), "seed {seed:#x}");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        assert_eq!(told(&peer), live, "seed {seed:#x}: each told once");
        assert_eq!(finals(&peer), last, "seed {seed:#x}: one Final");
        assert_eq!(now_ms(&sim), since_ms, "seed {seed:#x}: no time passed");
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}: the link stands");
    });
}

/// A declaration made while the link has room for none is told once, behind those owed before it.
/// A retraction made meanwhile goes to the peer where its link took the declaration, and not where
/// it was owed still. Turned red by a declaration told past what the face is owed
/// (`Replays::announce`), or by a retraction of one the peer was never told.
#[test]
fn what_is_made_while_a_new_link_has_no_room_is_told_as_the_tables_stand() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let Relinked {
            peer,
            engine,
            rows,
            live,
        } = relinked(&sim, 0);
        subscribe(&engine, "room/made");
        engine.undeclare_entity(rows[0]);
        engine.undeclare_entity(rows[KEYS.len() - 1]);
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        let ids = told(&peer);
        assert_eq!(
            ids[..KEYS.len() - 1],
            live[..KEYS.len() - 1],
            "seed {seed:#x}: those the session still owed, in order, the last of them gone"
        );
        assert_eq!(
            ids.len(),
            KEYS.len(),
            "seed {seed:#x}: the one made meanwhile, once"
        );
        assert!(!live.contains(&ids[KEYS.len() - 1]), "seed {seed:#x}");
        assert_eq!(
            peer.seen(|seen| seen.undeclared_subscribers.clone()),
            live[..1],
            "seed {seed:#x}: the one the link took is retracted, the one it was owed is not"
        );
    });
}

/// A replay is not resumed on another link: one whose link is lost while it owes begins again on
/// the next, whose peer is told every declaration once. Turned red by a replay begun where the one
/// before it left off (`Replays::start_replay`).
#[test]
fn a_replay_whose_link_is_lost_begins_again_on_the_next() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let Relinked {
            peer, engine, live, ..
        } = relinked(&sim, 0);
        drop(peer);
        sim.steps_with_time(&engine, STEP_MS, "the link to be lost", || {
            engine.faces_up() == 0
        });
        sim.give_room(STAND_IN_AT);
        let next = peer_of(&sim);
        sim.steps_with_time(&engine, STEP_MS, "the next peer to be told each", || {
            told(&next).len() == live.len()
        });
        sim.rest(&engine);
        assert_eq!(told(&next), live, "seed {seed:#x}: each once, in order");
    });
}

/// With the limit at 0, its default, a link that takes nothing stands past any time inside its
/// lease, its replay owed. CONTROL of the give-up tests.
#[test]
fn a_replay_with_no_time_stated_is_never_given_up() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let Relinked { peer, engine, .. } = relinked(&sim, 0);
        let until_ms = now_ms(&sim) + 4 * GIVE_UP_MS;
        sim.steps_with_time(&engine, STEP_MS, "four times to pass", || {
            now_ms(&sim) >= until_ms
        });
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}: the link stands");
        assert!(!engine.declarations_synced(), "seed {seed:#x}: owed still");
        assert_eq!(told(&peer), [], "seed {seed:#x}");
    });
}

/// With a time stated, a link whose replay goes that long with no declaration out ends, and not
/// before: the time counts from the replay's start, and from the last declaration the link took
/// where it took one since. The next link's peer is told everything from the start. Turned red by a
/// give-up the session never looks for (`Session::turn_replay`), by one that counts from the
/// start alone, or by one no declaration moves (`SyncProgress::note`).
#[test]
fn a_replay_that_moves_not_for_its_time_ends_its_link_and_the_next_is_told_all() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        for moves in [false, true] {
            let Relinked {
                peer, engine, live, ..
            } = relinked(&sim, GIVE_UP_MS);
            let mut last_ms = now_ms(&sim);
            if moves {
                let half_ms = last_ms + GIVE_UP_MS / 2;
                sim.steps_with_time(&engine, STEP_MS, "half the time to pass", || {
                    now_ms(&sim) >= half_ms
                });
                room_for_one_write(STAND_IN_AT);
                settle(&sim, &engine);
                last_ms = now_ms(&sim);
            }
            let before_ms = last_ms + GIVE_UP_MS - 3 * u64::from(STEP_MS);
            sim.steps_with_time(&engine, STEP_MS, "most of the time to pass", || {
                now_ms(&sim) >= before_ms
            });
            assert_eq!(
                engine.faces_up(),
                1,
                "seed {seed:#x}: the link stands inside the time, moved {moves}"
            );
            sim.steps_with_time(&engine, STEP_MS, "the link to end", || {
                engine.faces_up() == 0
            });
            let after_ms = now_ms(&sim) - last_ms;
            assert!(
                after_ms < GIVE_UP_MS + 3 * u64::from(STEP_MS),
                "seed {seed:#x}: ended {after_ms} ms after it moved last, moved {moves}"
            );
            assert_eq!(
                told(&peer).len(),
                usize::from(moves),
                "seed {seed:#x}: what the link was given room for"
            );
            drop(peer);
            sim.give_room(STAND_IN_AT);
            let next = peer_of(&sim);
            sim.steps_with_time(&engine, STEP_MS, "the next peer to be told each", || {
                told(&next).len() == live.len()
            });
            assert_eq!(told(&next), live, "seed {seed:#x}: from the start");
            sim.rest(&engine);
            assert_eq!(engine.faces_up(), 1, "seed {seed:#x}: the next link stands");
        }
    });
}
