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

use wz_capi_port::{EntityRow, PeerLists, SubscriberSink, WireKey};
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing, SessionPolicy};
use wz_session_core::policy_binding::OutsideDomain;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Sim, SimEngine, StandIn, STAND_IN_AT};
use super::{CatchAll, Command, CoopConfig, ROUTER_ZID};
use crate::{EngineHold, InitialFinal};

/// The subscribers the session holds when its link is lost.
const KEYS: [&str; 3] = ["pace/1", "pace/2", "pace/3"];

/// The interval between two turns of the paced replay, as `DECLARATION_SYNC_INTERVAL_MS`.
pub(super) const INTERVAL_MS: u64 = 10;

/// The two snapshots that state `declaration-sync-pacing` at `value` and
/// `declaration-sync-final-in-burst` at `final_in_burst`, with a burst of one and [`INTERVAL_MS`]
/// where pacing is on.
///
/// The crate's test build keeps every value of a policy and of a limit a session may be opened
/// under (`policy-selection`, `limit-selection`). A build whose environment narrows a domain to
/// leave out what is asked fails here by name rather than pass a test it did not run: a test that
/// such a build runs too asks [`ReplayPacing::REACHABLE`] first and judges the refusal.
pub(super) fn snapshots(
    value: DeclarationSyncPacing,
    final_in_burst: DeclarationSyncFinalInBurst,
) -> (SessionPolicy, SessionLimits) {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_declaration_sync_pacing(value)
        .expect("a test build keeps each value of the pacing");
    policy
        .select_declaration_sync_final_in_burst(final_in_burst)
        .expect("a test build keeps each value of the Final's place");
    let mut limits = SessionLimits::defaults();
    if value == DeclarationSyncPacing::On {
        limits
            .select_declaration_sync_burst_messages(1)
            .expect("a test build takes a burst of one");
        limits
            .select_declaration_sync_interval_ms(INTERVAL_MS as usize)
            .expect("a test build takes the interval");
    }
    (policy, limits)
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
/// up, the clock at most a millisecond past its coming up, the subscribers' ids in the order the
/// first peer was told them, and their rows in the order of [`KEYS`]. The CONTROL is that the
/// first peer was told every subscriber once, and one Final where the build sends it.
fn relinked(
    sim: &Sim,
    policy: SessionPolicy,
    limits: SessionLimits,
) -> (StandIn, EngineHold<SimEngine>, Vec<u64>, Vec<EntityRow>) {
    relinked_by(sim, policy, limits, Sim::open_under)
}

/// [`relinked`], the session opened by `open`.
fn relinked_by(
    sim: &Sim,
    policy: SessionPolicy,
    limits: SessionLimits,
    open: impl FnOnce(&Sim, super::Stated, SessionPolicy) -> EngineHold<SimEngine>,
) -> (StandIn, EngineHold<SimEngine>, Vec<u64>, Vec<EntityRow>) {
    let first = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
    let engine = open(
        sim,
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
    let mut rows = Vec::new();
    for key in KEYS {
        let declared = engine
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
        rows.push(declared.id);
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
    (second, engine, live, rows)
}

/// Off, the new link's peer reads every declaration and then the Final in the instant the link
/// comes up, the clock standing still. Turned red by a replay that paces with the policy off, or a
/// Final sent before the last declaration or not at all.
#[test]
fn an_unpaced_link_is_told_every_declaration_then_the_final_at_once() {
    let (policy, limits) = snapshots(DeclarationSyncPacing::Off, DeclarationSyncFinalInBurst::Off);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, live, _) = relinked(&sim, policy, limits);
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
///
/// A build whose domain of the pacing leaves `on` out, as the C library's does, opens no such
/// session: there the policy refuses `on` and stays as it was, and every link is told in one lap
/// ([`an_unpaced_link_is_told_every_declaration_then_the_final_at_once`]).
fn paced(final_in_burst: DeclarationSyncFinalInBurst) {
    if !ReplayPacing::REACHABLE {
        let mut policy = SessionPolicy::defaults();
        assert_eq!(
            policy.select_declaration_sync_pacing(DeclarationSyncPacing::On),
            Err(OutsideDomain {
                value: DeclarationSyncPacing::On
            }),
            "a build that reaches no pace states one"
        );
        assert_eq!(policy, SessionPolicy::defaults());
        return;
    }
    let (policy, limits) = snapshots(DeclarationSyncPacing::On, final_in_burst);
    // The turn that sends the Final: the last declaration's, or the one after it.
    let final_turn = match final_in_burst {
        DeclarationSyncFinalInBurst::Off => KEYS.len(),
        DeclarationSyncFinalInBurst::On => KEYS.len() + 1,
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, live, _) = relinked(&sim, policy, limits);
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

/// On, an entity declared again before the new link's telling reached it is told by that telling
/// and counts no link, as `zext_subscriber_redeclare` states of its count; one the telling passed
/// is told again and counts it, as each does once the telling ended. CONTROL: the first turn told
/// the first declaration alone. Turned red by a count of the faces that are up with no look at
/// where the telling of each stands (`Replays::tell_faces_again`), or one that leaves out every
/// link whose telling still goes.
#[test]
fn an_entity_redeclared_ahead_of_the_telling_counts_no_link() {
    if !ReplayPacing::REACHABLE {
        return;
    }
    let (policy, limits) = snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, live, rows) = relinked(&sim, policy, limits);
        sim.rest(&engine);
        assert_eq!(read(&peer).0, live[..1], "CONTROL: one a turn");
        assert_eq!(
            engine.redeclare_entity(rows[2]),
            Ok(0),
            "seed {seed:#x}: the link's own telling has not reached it"
        );
        sim.rest(&engine);
        assert_eq!(
            read(&peer).0,
            live[..1],
            "seed {seed:#x}: it waits for that telling"
        );
        assert_eq!(
            engine.redeclare_entity(rows[0]),
            Ok(1),
            "seed {seed:#x}: the telling passed it"
        );
        for _ in 0..KEYS.len() + 1 {
            sim.advance_ms(INTERVAL_MS);
            sim.rest(&engine);
        }
        let told = read(&peer).0;
        let times = |id: u64| told.iter().filter(|&&seen| seen == id).count();
        assert_eq!(
            [times(live[0]), times(live[1]), times(live[2])],
            [2, 1, 1],
            "seed {seed:#x}: {told:?}"
        );
        assert_eq!(
            engine.redeclare_entity(rows[2]),
            Ok(1),
            "seed {seed:#x}: the telling ended"
        );
        sim.rest(&engine);
        assert_eq!(
            read(&peer).0.len(),
            told.len() + 1,
            "seed {seed:#x}: told again"
        );
    });
}

/// On, a declaration the program asks ahead of its turn is told the new link at once, no time
/// passed, with none of those before it, and asked again it is told once; the rest are told in
/// their turns, and not it again where the session keeps what its peer was told. The CONTROL is
/// that the first turn told the first declaration alone. Turned red by a
/// `Replays::tell_ahead` that leaves the row to the replay's turn, one that takes the turns'
/// pace off the rest, or a walk that tells it twice.
#[cfg(feature = "replay-cache")]
#[test]
fn an_entity_told_ahead_of_its_turn_is_told_at_once_and_the_rest_in_theirs() {
    let (policy, limits) = snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, live, rows) = relinked(&sim, policy, limits);
        sim.rest(&engine);
        assert_eq!(read(&peer).0, live[..1], "CONTROL: one a turn");
        assert_eq!(engine.tell_entity_ahead(rows[2]), Ok(()));
        sim.rest(&engine);
        assert_eq!(
            read(&peer),
            (vec![live[0], live[2]], Vec::new()),
            "seed {seed:#x}: told ahead with no time passed, and it alone"
        );
        if !cfg!(wz_told_at_once) {
            assert_eq!(engine.tell_entity_ahead(rows[2]), Ok(()));
            assert_eq!(engine.tell_entity_ahead(rows[0]), Ok(()));
            sim.rest(&engine);
            assert_eq!(read(&peer).0.len(), 2, "seed {seed:#x}: each told once");
        }
        for _ in 0..KEYS.len() {
            sim.advance_ms(INTERVAL_MS);
            sim.rest(&engine);
        }
        // A build that keeps nothing of what its peer was told tells the row in its turn too.
        let again = usize::from(cfg!(wz_told_at_once));
        let told = [live[0], live[2], live[1], live[2]];
        assert_eq!(
            read(&peer),
            (
                told[..KEYS.len() + again].to_vec(),
                final_at(KEYS.len() + again + 1)
            ),
            "seed {seed:#x}: the rest in their turns"
        );
    });
}

/// The order the peer reads a declaration told ahead as the replay's next turn is due, `live` the
/// replay's own: ahead of the turn's, whose write it takes, in a build that writes plans, and right
/// behind it in one that writes each face what it is owed before an operation decides
/// (`Session::planned_told`).
#[cfg(all(feature = "replay-cache", not(wz_told_at_once)))]
fn ahead_with_its_turn(live: &[u64]) -> Vec<u64> {
    if cfg!(wz_plans) {
        vec![live[0], live[2], live[1]]
    } else {
        live[..3].to_vec()
    }
}

/// On, a declaration told ahead as the replay's next turn is due is told with that turn
/// ([`ahead_with_its_turn`]), and the turn after it still comes: the peer is told the subscriber
/// left for it. The CONTROL is that the two were told and that one left. Turned red by a look at the face that arms its life
/// without the replay's next turn (`Session::look`), which ends the replay there.
#[cfg(feature = "replay-cache")]
#[test]
fn the_turn_after_one_taken_by_a_declaration_told_ahead_still_comes() {
    let (policy, limits) = snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, live, rows) = relinked(&sim, policy, limits);
        sim.rest(&engine);
        assert_eq!(read(&peer).0, live[..1], "CONTROL: one a turn");
        let _last = engine
            .declare_entity_on_wire(
                "pace/4",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares");
        sim.advance_ms(INTERVAL_MS);
        assert_eq!(engine.tell_entity_ahead(rows[2]), Ok(()));
        sim.rest(&engine);
        #[cfg(not(wz_told_at_once))]
        assert_eq!(
            read(&peer).0,
            ahead_with_its_turn(&live),
            "CONTROL: seed {seed:#x}"
        );
        for _ in 0..KEYS.len() + 1 {
            sim.advance_ms(INTERVAL_MS);
            sim.rest(&engine);
        }
        let told = read(&peer).0;
        assert!(
            told.iter().any(|id| !live.contains(id)),
            "seed {seed:#x}: the last of {told:?}"
        );
    });
}

/// On, with the Final counted in a burst, a declaration told ahead with the last turn, whose burst
/// is spent, leaves the Final to the turn after it. Turned red by a Final sent with the two, or by
/// one whose turn never comes.
#[cfg(all(feature = "replay-cache", not(wz_told_at_once)))]
#[test]
fn the_final_waits_a_turn_after_a_declaration_told_ahead_took_the_last_burst() {
    let (policy, limits) = snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::On);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, live, rows) = relinked(&sim, policy, limits);
        sim.rest(&engine);
        sim.advance_ms(INTERVAL_MS);
        assert_eq!(engine.tell_entity_ahead(rows[2]), Ok(()));
        sim.rest(&engine);
        let told = ahead_with_its_turn(&live);
        assert_eq!(read(&peer), (told.clone(), Vec::new()), "seed {seed:#x}");
        sim.advance_ms(INTERVAL_MS);
        sim.rest(&engine);
        assert_eq!(
            read(&peer),
            (told, final_at(KEYS.len() + 1)),
            "seed {seed:#x}: the Final a turn later"
        );
    });
}

/// Assert that `peer` was told each subscriber of `live` once, where the session keeps what its
/// peer was told, or at least once, and the one Final behind them all.
#[cfg(feature = "replay-cache")]
fn told_whole(peer: &StandIn, live: &[u64], when: &str) {
    let (told, finals) = read(peer);
    let mut heard = told.clone();
    heard.sort_unstable();
    if cfg!(wz_told_at_once) {
        heard.dedup();
    }
    let mut all = live.to_vec();
    all.sort_unstable();
    assert_eq!(heard, all, "{when}: each of {live:?} in {told:?}");
    assert_eq!(finals, final_at(told.len() + 1), "{when}: the Final last");
}

/// How far into an interval of the pace the instants lie that a write of
/// [`an_entity_told_ahead_at_any_instant_leaves_every_subscriber_told_and_the_final_last`] is made at:
/// as a turn falls due, a millisecond past it and a millisecond before the next. A turn reads the
/// clock against its due time alone (`Replay::budget`) and a write ahead of it leaves that time as it
/// was, so every millisecond between the last two finds the replay as they do.
#[cfg(feature = "replay-cache")]
const OFFSETS_MS: [u64; 3] = [0, 1, INTERVAL_MS - 1];

/// Assert that the replay moves at the instants of [`OFFSETS_MS`] alone: a session stepped at every
/// millisecond up to `last` tells its new peer something at no other, and tells it every subscriber.
#[cfg(feature = "replay-cache")]
fn moves_at_the_offsets_alone(seed: u64, policy: SessionPolicy, limits: SessionLimits, last: u64) {
    let sim = Sim::new(seed);
    let (peer, engine, live, _) = relinked_by(&sim, policy, limits, Sim::open_on_fresh_pages);
    sim.rest(&engine);
    let mut told = read(&peer);
    for at in 1..=last {
        sim.advance_ms(1);
        sim.rest(&engine);
        let now = read(&peer);
        assert!(
            now == told || OFFSETS_MS.contains(&(at % INTERVAL_MS)),
            "CONTROL: seed {seed:#x}: {at} ms, which no write is made at, moved the replay from \
             {told:?} to {now:?}"
        );
        told = now;
    }
    told_whole(&peer, &live, "CONTROL: stepped at every millisecond");
}

/// On, a declaration told ahead at any instant of the replay ([`OFFSETS_MS`]), whichever it is, once
/// or twice, with the session's step at that instant before it or after it, and the Final counted in
/// a burst or not, leaves the peer told every subscriber and then the Final, once each. The CONTROLs
/// are that the writes at the first instant and at the last find the replay under way and over, and
/// that nothing moves the replay at an instant left out ([`moves_at_the_offsets_alone`]). Turned
/// red by a write that takes a turn and arms none after it (`Session::look`), one told again in its
/// turn, or a Final that goes ahead of a declaration left.
#[cfg(feature = "replay-cache")]
#[test]
fn an_entity_told_ahead_at_any_instant_leaves_every_subscriber_told_and_the_final_last() {
    let last = INTERVAL_MS * (KEYS.len() as u64 + 1);
    let instants = (0..=last).filter(|at| OFFSETS_MS.contains(&(at % INTERVAL_MS)));
    for final_in_burst in [
        DeclarationSyncFinalInBurst::Off,
        DeclarationSyncFinalInBurst::On,
    ] {
        let (policy, limits) = snapshots(DeclarationSyncPacing::On, final_in_burst);
        each_seed(|seed| {
            moves_at_the_offsets_alone(seed, policy, limits, last);
            for (at, case) in instants
                .clone()
                .flat_map(|at| (0..KEYS.len() * 4).map(move |case| (at, case)))
            {
                let (target, stepped, twice) = (case / 4, case & 1 != 0, case & 2 != 0);
                let sim = Sim::new(seed);
                let (peer, engine, live, rows) =
                    relinked_by(&sim, policy, limits, Sim::open_on_fresh_pages);
                // Each turn due before the instant is taken when it falls due.
                let mut now = 0;
                while now < at {
                    sim.rest(&engine);
                    let on = INTERVAL_MS.min(at - now);
                    sim.advance_ms(on);
                    now += on;
                }
                if stepped {
                    sim.rest(&engine);
                }
                let told_before = read(&peer).0.len();
                if at == 0 {
                    assert!(told_before < KEYS.len(), "CONTROL: under way");
                } else if at == last && stepped {
                    assert_eq!(told_before, KEYS.len(), "CONTROL: over");
                }
                for _ in 0..=usize::from(twice) {
                    assert_eq!(engine.tell_entity_ahead(rows[target]), Ok(()));
                }
                sim.rest(&engine);
                for _ in 0..KEYS.len() + 2 {
                    sim.advance_ms(INTERVAL_MS);
                    sim.rest(&engine);
                }
                told_whole(
                    &peer,
                    &live,
                    &std::format!("{at} ms, key {target}, stepped {stepped}, twice {twice}"),
                );
            }
        });
    }
}

/// The declaration told ahead beside the turn another thread takes, every schedule of the two run
/// by the model checker.
#[cfg(all(feature = "replay-cache", feature = "threads", feature = "model"))]
mod searches {
    use super::super::sim::every_schedule;
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};
    use wz_capi_port::SessionDrive;
    use wz_host_sync::model::scope;

    /// A declaration told ahead on one thread as another steps the session at a due turn leaves the
    /// peer told every subscriber once and then the Final, in every schedule of the two. The
    /// CONTROL is that the search ran both ways: the turn's declaration told before the one ahead of
    /// it, and after. Turned red by a turn or a write that reads what the peer was told outside the
    /// session's lock, or one of the two that leaves the replay with no turn armed.
    #[test]
    fn a_declaration_told_ahead_beside_a_due_turn_leaves_every_subscriber_told() {
        let (policy, limits) =
            snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::On);
        let orders: Arc<Mutex<BTreeSet<bool>>> = Arc::default();
        let into = orders.clone();
        every_schedule(move |sim| {
            let (peer, engine, live, rows) = relinked(sim, policy, limits);
            sim.rest(&engine);
            assert_eq!(read(&peer).0, live[..1], "CONTROL: one a turn");
            sim.advance_ms(INTERVAL_MS);
            scope(|threads| {
                let ahead = threads.spawn(|| engine.tell_entity_ahead(rows[2]));
                SessionDrive::step_once(&*engine, 0)
                    .expect("a session without its read task steps");
                assert_eq!(ahead.join(), Ok(()));
            });
            sim.rest(&engine);
            let told = read(&peer).0;
            into.lock().unwrap().insert(told.get(1) == Some(&live[2]));
            for _ in 0..KEYS.len() + 2 {
                sim.advance_ms(INTERVAL_MS);
                sim.rest(&engine);
            }
            told_whole(&peer, &live, "beside a due turn");
        });
        assert_eq!(
            orders.lock().unwrap().len(),
            2,
            "CONTROL: the write came first in some schedules and the turn in others"
        );
    }
}

/// A declaration is told ahead while its entity stands and its session is open: undeclared, and
/// closed, the session refuses it by name and its peer is told nothing for it. The CONTROL is the
/// entity told while it stood. Turned red by a `Session::tell_entity_ahead` that answers a row of
/// no entity, or a closed session, as told.
#[cfg(feature = "replay-cache")]
#[test]
fn an_entity_that_went_is_not_told_ahead() {
    let (policy, limits) = snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off);
    use wz_capi_port::RedeclareRefusal;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, live, rows) = relinked(&sim, policy, limits);
        sim.rest(&engine);
        assert_eq!(engine.tell_entity_ahead(rows[1]), Ok(()), "CONTROL");
        sim.rest(&engine);
        assert_eq!(read(&peer).0, live[..2], "CONTROL: told while it stood");
        let _ = engine.undeclare_entity(rows[2]);
        assert_eq!(
            engine.tell_entity_ahead(rows[2]),
            Err(RedeclareRefusal::Undeclared)
        );
        sim.rest(&engine);
        assert_eq!(read(&peer).0, live[..2], "seed {seed:#x}: nothing of it");
        engine.close();
        assert_eq!(
            engine.tell_entity_ahead(rows[0]),
            Err(RedeclareRefusal::Closed)
        );
    });
}

/// A token asked for again and again is read anew once its link moves: told on the first link and
/// asked twice, it stands nowhere the moment that link is lost, it is owed on the link dialled again
/// until its own turn of the paced replay, however often it is asked meanwhile, and stands told there
/// after it. The CONTROL is that its row kept the answer the first link gave. Turned red by an answer
/// a token's row keeps past the going or the coming of a link (`StandsNote::kept`), or one kept
/// while a link owes the token.
#[cfg(all(feature = "link-sets", feature = "liveliness"))]
#[test]
fn a_token_asked_again_is_read_anew_once_its_link_moves() {
    use wz_capi_port::TokenState;

    let (policy, limits) = snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip_under(
            sim.config()
                .with(|config| CoopConfig {
                    redial_ms: NonZeroU64::new(50),
                    open_timeout_ms: 300,
                    ..config
                })
                .under(limits),
            policy,
        );
        let rows = KEYS.map(|key| {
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
        // The last of the replay's turns is this token's.
        let last = rows[KEYS.len() - 1];
        let state = || engine.token_state(last).expect("the token stands");
        let stands = |state: TokenState| state.told != 0 && !state.owed;
        sim.steps_with_time(
            &engine,
            INTERVAL_MS as u32,
            "the first link to be told",
            || stands(state()),
        );
        let told = state();
        assert_eq!(state(), told, "seed {seed:#x}: asked again");
        // Kept where the faces' set is one word, which is all the room of a row holds.
        #[cfg(all(not(wz_told_at_once), target_pointer_width = "64"))]
        assert_eq!(
            engine.token_note(last),
            (crate::arena::FACE_SLOT_WORDS == 1).then_some(told.told),
            "seed {seed:#x}: CONTROL: the row keeps the answer"
        );

        first.send(Command::Close);
        drop(first);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        for _ in 0..2 {
            assert_eq!(state(), TokenState::default(), "seed {seed:#x}: no link");
        }

        let _second = sim.stand_in(CatchAll::None);
        sim.steps_with_time(&engine, 1, "the link to be dialled again", || {
            !engine.peer_identities().is_empty()
        });
        sim.rest(&engine);
        for _ in 0..2 {
            let owed = state();
            assert_eq!(
                (owed.told, owed.owed),
                (0, true),
                "seed {seed:#x}: the new link was told one token, and not this one"
            );
        }
        sim.steps_with_time(&engine, INTERVAL_MS as u32, "the token's own turn", || {
            stands(state())
        });
        assert_eq!(state(), told, "seed {seed:#x}: the same slot, told again");
    });
}
