// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a new link's peer reads off the wire of the session's declarations, for each value of
//! the `declaration-sync-pacing` policy and, where it is on, of `declaration-sync-final-in-burst`:
//! off, every declaration the session holds and then the `DeclareFinal` of the initial interest,
//! in the instant the link comes up; on, at a burst of one and a turn every 10 ms, one declaration
//! a turn, and the Final in the turn that tells the last declaration where it counts toward no
//! burst, or alone in the next turn, 10 ms later, where it counts toward the burst of one.
//!
//! Neither upstream paces: zenoh's peer hat propagates what it holds to a new face and sends the
//! Final right after, in the same call (`zenoh/src/net/routing/hat/peer/mod.rs` @
//! `let do_initial_interest =`), and so does zenoh-pico's push to a new peer
//! (`vendor/zenoh-pico/src/session/interest.c` @
//! `z_result_t _z_interest_push_declarations_to_peer(_z_session_t *zn, void *peer) {`). A paced
//! replay keeps that adjacency by default, the Final once and right behind the last declaration,
//! so a peer that waits for the Final is held no interval past the last declaration; counting the
//! Final in a burst is a pace's own choice, which no upstream makes.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the clock
//! moves only as the test moves it, so each turn is read at the instant it falls due.

use core::num::NonZeroU64;

use wz_capi_port::{PeerLists, SubscriberSink, WireKey};
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing, SessionPolicy};
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim, SimEngine, StandIn, STAND_IN_AT};
use super::{CatchAll, Command, CoopConfig, ROUTER_ZID};
use crate::{EngineHold, InitialFinal};

/// The subscribers the session holds when its link is lost.
const KEYS: [&str; 3] = ["pace/1", "pace/2", "pace/3"];

/// The interval between two turns of the paced replay, as `DECLARATION_SYNC_INTERVAL_MS`.
const INTERVAL_MS: u64 = 10;

/// The two snapshots that state `declaration-sync-pacing` at `value` and
/// `declaration-sync-final-in-burst` at `final_in_burst`, with a burst of one and [`INTERVAL_MS`]
/// where pacing is on: `None` where the build's domains hold no such values.
fn snapshots(
    value: DeclarationSyncPacing,
    final_in_burst: DeclarationSyncFinalInBurst,
) -> Option<(SessionPolicy, SessionLimits)> {
    let mut policy = SessionPolicy::defaults();
    policy.select_declaration_sync_pacing(value).ok()?;
    policy
        .select_declaration_sync_final_in_burst(final_in_burst)
        .ok()?;
    let mut limits = SessionLimits::defaults();
    if value == DeclarationSyncPacing::On {
        limits.select_declaration_sync_burst_messages(1).ok()?;
        limits
            .select_declaration_sync_interval_ms(INTERVAL_MS as usize)
            .ok()?;
    }
    Some((policy, limits))
}

/// What `peer` read of the session's declarations: the ids of the subscribers in the order they
/// arrived, and the place among the declarations of each Final of the initial interest.
fn read(peer: &StandIn) -> (Vec<u64>, Vec<usize>) {
    peer.seen(|seen| (seen.subscribers.clone(), seen.initial_finals.clone()))
}

/// The Finals of the initial interest a peer read when the Final is the `at`th declaration it
/// was told: that one in a build that sends the Final, none in one that sends it to no face.
fn final_at(at: usize) -> Vec<usize> {
    if cfg!(wz_initial_final) {
        vec![at]
    } else {
        Vec::new()
    }
}

/// A peer session opened under `policy` and `limits` that holds [`KEYS`] as subscribers, whose
/// link to a peer is lost and dialled again: the new peer, the session as soon as the new link is
/// up, the clock at most a millisecond past its coming up, and the subscribers' ids in the order
/// the first peer was told them. The CONTROL is that the first peer was told every subscriber
/// once, and one Final where the build sends it.
fn relinked(
    sim: &Sim,
    policy: SessionPolicy,
    limits: SessionLimits,
) -> (StandIn, EngineHold<SimEngine>, Vec<u64>) {
    let first = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
    let engine = sim.open_under(
        sim.config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                initial_final: InitialFinal::EVERY_PEER_LINK,
                redial_ms: NonZeroU64::new(50),
                open_timeout_ms: 300,
                ..config
            })
            .under(limits),
        policy,
    );
    for key in KEYS {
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
            .expect("a session with ids left declares");
    }
    sim.steps_with_time(
        &engine,
        INTERVAL_MS as u32,
        "the first peer to be told every subscriber",
        || read(&first).0.len() == KEYS.len(),
    );
    sim.rest(&engine);
    let (live, finals) = read(&first);
    assert_eq!(
        live.len(),
        KEYS.len(),
        "CONTROL: the first peer was told every subscriber once"
    );
    assert_eq!(
        finals.len(),
        usize::from(cfg!(wz_initial_final)),
        "CONTROL: the first peer was told one Final where the build sends it"
    );
    first.send(Command::Close);
    drop(first);
    sim.reads_until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    let second = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
    sim.steps_with_time(&engine, 1, "the link to be dialled again", || {
        !engine.peer_identities().is_empty()
    });
    (second, engine, live)
}

/// Off, the new link's peer reads every declaration and then the Final in the instant the link
/// comes up, the clock standing still. Turned red by a replay that paces with the policy off, or a
/// Final sent before the last declaration or not at all.
#[test]
fn an_unpaced_link_is_told_every_declaration_then_the_final_at_once() {
    let Some((policy, limits)) =
        snapshots(DeclarationSyncPacing::Off, DeclarationSyncFinalInBurst::Off)
    else {
        return;
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, live) = relinked(&sim, policy, limits);
        sim.rest(&engine);
        assert_eq!(
            read(&peer),
            (live, final_at(KEYS.len() + 1)),
            "seed {seed:#x}: every declaration, then the Final, with no time passed"
        );
    });
}

/// On, at a burst of one and a turn every 10 ms, the new link's peer reads one declaration a turn
/// and nothing between two turns; the Final once, after the last declaration: in that
/// declaration's turn where `final_in_burst` is off, and alone in the turn after it where it is on.
/// What the peer has read is asserted just before and at each turn's due time.
fn paced(final_in_burst: DeclarationSyncFinalInBurst) {
    let Some((policy, limits)) = snapshots(DeclarationSyncPacing::On, final_in_burst) else {
        return;
    };
    // The turn that sends the Final: the last declaration's, or the one after it.
    let final_turn = match final_in_burst {
        DeclarationSyncFinalInBurst::Off => KEYS.len(),
        DeclarationSyncFinalInBurst::On => KEYS.len() + 1,
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, live) = relinked(&sim, policy, limits);
        sim.rest(&engine);
        assert_eq!(
            read(&peer),
            (live[..1].to_vec(), Vec::new()),
            "seed {seed:#x}: the first turn tells one declaration and no Final"
        );
        for turn in 2..=final_turn + 1 {
            let before = read(&peer);
            sim.advance_ms(INTERVAL_MS - 2);
            sim.rest(&engine);
            assert_eq!(
                read(&peer),
                before,
                "seed {seed:#x}: nothing before turn {turn} is due"
            );
            sim.advance_ms(2);
            sim.rest(&engine);
            let declared = turn.min(KEYS.len());
            let finals = if turn >= final_turn {
                final_at(KEYS.len() + 1)
            } else {
                Vec::new()
            };
            assert_eq!(
                read(&peer),
                (live[..declared].to_vec(), finals),
                "seed {seed:#x}: what the peer read by turn {turn}, the Final due in turn \
                 {final_turn}"
            );
        }
    });
}

/// Off, the Final counts toward no burst: it goes in the turn of the last declaration, right
/// after it, as both upstreams send it in the call that tells the last declaration. Turned red by
/// a burst read past its one (`Replay::budget`), a turn before its interval (`Replay::goes_on`),
/// a Final in an early turn, or a Final held to a turn of its own (`Replay::end_waits_a_turn`
/// true where the policy is off).
#[test]
fn a_paced_link_is_told_the_final_with_its_last_declaration() {
    paced(DeclarationSyncFinalInBurst::Off);
}

/// On, the Final is one message of a turn's burst: the last declaration's turn, its burst of one
/// spent, leaves it to the next turn, which sends it alone, once. Turned red by a Final sent in the
/// last declaration's turn whatever the policy (`Replay::end_waits_a_turn` not read by the turn
/// that ends the replay), or a next turn that never comes or sends it twice.
#[test]
fn a_paced_link_counting_the_final_in_a_burst_is_told_it_alone_a_turn_later() {
    paced(DeclarationSyncFinalInBurst::On);
}
