// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session under each value of `declaration-sync-timeout` (the `declaration-sync-lose-link`
//! capability) whose peer never ends its initial declarations, read off the simulated world
//! (`tests::sim`) on its moving clock: under `lose-link` a link the session accepted is closed
//! with a Close whose reason is generic, and a link it dialled is lost and dialled again, once
//! DECLARATION_SYNC_FINAL_TIMEOUT_MS passed with no declaration of the peer's, well within the
//! lease; under `give-up-interest`, the value of every upstream, both links stand past several of
//! those times
//! (`zenoh/src/net/routing/dispatcher/interests.rs` @
//! `_ = tokio::time::sleep(cleanup.interests_timeout) => { cleanup.run().await }`). The time is
//! one with no progress: a declaration of the peer's restarts it. Every test runs under each seed
//! of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_runtime_coop::ClockSource;
use wz_session_core::policy::{DeclarationSyncTimeout, SessionPolicy};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, Sim, StandIn, SESSION_HOST};
use super::{client_config, config_zid, rejoined_after, CatchAll, Command};
use crate::CoopConfig;

/// Where the session listens, and where the peer the session dials listens.
const AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the peer dials the listening session from, and the dialling session's host.
const OTHER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The peer's address where the session dials it.
const PEER_AT: SocketAddr = SocketAddr::new(OTHER_HOST, 7447);

/// The session's DECLARATION_SYNC_FINAL_TIMEOUT_MS here, a twentieth of its lease.
const SYNC_MS: u64 = 500;

/// The step of the moving clock a turn takes.
const STEP_MS: u64 = 50;

/// The defaults, with `timeout` as the session's declaration-sync-timeout.
fn policy_of(timeout: DeclarationSyncTimeout) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_declaration_sync_timeout(timeout)
        .expect("a build with declaration-sync-lose-link allows both values");
    policy
}

/// A config of `whatami` whose wait for its peer's declarations is [`SYNC_MS`].
fn synced_within(whatami: WhatAmI, zid: u8) -> crate::tests::Stated {
    let mut limits = rejoined_after(u32::MAX as usize);
    limits
        .select_declaration_sync_final_timeout_ms(SYNC_MS as usize)
        .expect("a test build's domain holds every wait");
    client_config()
        .with(|config| CoopConfig { whatami, ..config })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(zid),
            ..asks
        })
        .under(limits)
}

/// The clock of `sim` in milliseconds.
fn now_ms(sim: &Sim) -> u64 {
    sim.clock().now_us() / 1_000
}

/// The reason of the Close the stream `stream` ends with, behind its little-endian length, or
/// `None` where its last batch is no Close. A Close is written in a batch of its own.
fn closing_reason(stream: &[u8]) -> Option<u8> {
    let mut at = 0;
    let mut last = None;
    while let Some(head) = stream.get(at..at + 2) {
        let len = usize::from(u16::from_le_bytes([head[0], head[1]]));
        let batch = stream.get(at + 2..at + 2 + len).unwrap_or_default();
        last = batch
            .first()
            .filter(|&&id| id & 0x1f == wz_codecs::wire_const::T_MID_CLOSE)
            .and(batch.get(1).copied());
        at += 2 + len;
    }
    last
}

/// A peer listening at [`AT`] under `timeout`, and a peer stand-in that dialled it and never
/// ends its initial declarations, the link up and the world at rest.
fn accepted(sim: &Sim, timeout: DeclarationSyncTimeout) -> (HandedSession, StandIn) {
    sim.record_writes_from(SESSION_HOST);
    let listener = sim.open_handed_under(
        SESSION_HOST,
        synced_within(WhatAmI::Peer, 0xa1).listen(vec![format!("tcp/{AT}")]),
        policy_of(timeout),
    );
    let peer = sim.tcp_stand_in_dialling(OTHER_HOST, AT, 0xc1, WhatAmI::Peer);
    sim.turns_until("the accepted link to come up", || listener.faces_up() == 1);
    (listener, peer)
}

/// A client under `timeout` that dials a peer stand-in at [`PEER_AT`], which never ends its
/// initial declarations, and dials a lost link again 50 ms after a round no one answered.
fn dialled(sim: &Sim, timeout: DeclarationSyncTimeout) -> (HandedSession, StandIn) {
    let peer = sim.tcp_stand_in_announcing(PEER_AT, 0xc3, WhatAmI::Peer, CatchAll::None);
    let client = sim.open_handed_under(
        SESSION_HOST,
        synced_within(WhatAmI::Client, 0xb1)
            .with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                ..config
            })
            .dial(vec![format!("tcp/{PEER_AT}")]),
        policy_of(timeout),
    );
    sim.turns_until("the dialled link to come up", || client.faces_up() == 1);
    (client, peer)
}

/// Under `lose-link` a link the session accepted, whose peer never ended its initial
/// declarations, is closed with a generic Close once DECLARATION_SYNC_FINAL_TIMEOUT_MS passed
/// since it came up, and not before. Turned red by a lease's judgement that reads no
/// declaration-sync-timeout (`drive::judge_lease`).
#[test]
fn lose_link_closes_an_accepted_link_whose_peer_never_ended_its_sync() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _peer) = accepted(&sim, DeclarationSyncTimeout::LoseLink);
        let up_ms = now_ms(&sim);
        sim.turns_with_time(STEP_MS, "the accepted link to end", || {
            listener.faces_up() == 0
        });
        // The Close is written at the deadline, and the face goes once the session's close
        // ends, which its peer's end of the stream or the closing timeout brings.
        let ended_after = now_ms(&sim) - up_ms;
        assert!(
            (SYNC_MS..2 * SYNC_MS).contains(&ended_after),
            "seed {seed:#x}: ended {ended_after} ms after it came up"
        );
        let streams = sim.recorded_writes();
        assert_eq!(
            streams.last().and_then(|stream| closing_reason(stream)),
            Some(wz_session_core::close_reason::CloseReason::Generic as u8),
            "seed {seed:#x}: the accepted link ends with a generic Close"
        );
    });
}

/// Under `lose-link` a link the session dialled to a peer that never ended its initial
/// declarations is lost once DECLARATION_SYNC_FINAL_TIMEOUT_MS passed since it came up, and is
/// dialled again as the session's reconnect says. Turned red as the accepted case is.
#[test]
fn lose_link_loses_a_dialled_link_whose_peer_never_ended_its_sync_and_dials_again() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (client, _peer) = dialled(&sim, DeclarationSyncTimeout::LoseLink);
        let up_ms = now_ms(&sim);
        sim.turns_with_time(STEP_MS, "the dialled link to be lost", || {
            client.faces_up() == 0
        });
        let lost_after = now_ms(&sim) - up_ms;
        assert!(
            (SYNC_MS..SYNC_MS + 4 * STEP_MS).contains(&lost_after),
            "seed {seed:#x}: lost {lost_after} ms after it came up"
        );
        sim.turns_with_time(STEP_MS, "the link to be dialled again", || {
            sim.dialled(SESSION_HOST, PEER_AT).begun >= 2
        });
        assert!(
            !wz_capi_port::SessionDrive::is_closed(&*client),
            "seed {seed:#x}: the session outlives the link it lost"
        );
    });
}

/// The keys the peer of [`lose_link_keeps_a_link_whose_peer_goes_on_declaring_past_the_time`]
/// declares, one at each half of the time.
const GOING_ON: [&str; 6] = [
    "demo/sync/0",
    "demo/sync/1",
    "demo/sync/2",
    "demo/sync/3",
    "demo/sync/4",
    "demo/sync/5",
];

/// Under `lose-link` the time is one with no progress: a link whose peer goes on declaring, each
/// declaration within the time of the one before, stands for as long as it does, though it never
/// ends its initial declarations, and is lost once the time passed since its last. Turned red by
/// a time counted from the link coming up, which loses a link its peer is still filling
/// (`declaration_sync::episode_deadline`), or by a declaration that moves the time not
/// (`SessionLinkActions::note_peer_final_in`).
#[test]
fn lose_link_keeps_a_link_whose_peer_goes_on_declaring_past_the_time() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (client, peer) = dialled(&sim, DeclarationSyncTimeout::LoseLink);
        let mut last_ms = now_ms(&sim);
        for (id, key) in (1..).zip(GOING_ON) {
            let next_ms = last_ms + SYNC_MS / 2;
            sim.turns_with_time(STEP_MS, "half the time to pass", || now_ms(&sim) >= next_ms);
            assert_eq!(
                client.faces_up(),
                1,
                "seed {seed:#x}: the link stands while its peer declares, {id} so far"
            );
            peer.send(Command::DeclareSubscriber(id, key));
            last_ms = now_ms(&sim);
        }
        assert_eq!(
            sim.dialled(SESSION_HOST, PEER_AT).begun,
            1,
            "seed {seed:#x}: nothing was dialled again while the peer declared"
        );
        sim.turns_with_time(STEP_MS, "the dialled link to be lost", || {
            client.faces_up() == 0
        });
        let lost_after = now_ms(&sim) - last_ms;
        assert!(
            (SYNC_MS..SYNC_MS + 4 * STEP_MS).contains(&lost_after),
            "seed {seed:#x}: lost {lost_after} ms after the peer's last declaration"
        );
    });
}

/// A peer that sends its declarations and their final as the link comes up and answers no
/// Interest of the session's, as zenoh-pico does on a unicast link
/// (`vendor/zenoh-pico/src/session/interest.c` @ `return _Z_RES_OK;  // Nothing to do on unicast`,
/// `vendor/zenoh-pico/src/transport/unicast/accept.c` @
/// `(void)_z_interest_push_declarations_to_peer(`), ended its sync: under `lose-link` neither the
/// link the session dialled to it nor the one it accepted from it is lost, past several times, and
/// nothing is dialled again. Turned red by a sync settled by the answer to the session's own
/// Interest alone, which such a peer never sends, so its links are lost one after another.
#[test]
fn lose_link_keeps_the_links_of_a_peer_that_ends_its_sync_as_they_come_up() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (client, peer) = dialled(&sim, DeclarationSyncTimeout::LoseLink);
        peer.send(Command::DeclareSubscriber(1, "demo/sync/pico"));
        peer.send(Command::FinishInitial);
        let until = now_ms(&sim) + 4 * SYNC_MS;
        sim.turns_with_time(STEP_MS, "four times to pass", || now_ms(&sim) >= until);
        assert_eq!(
            client.faces_up(),
            1,
            "seed {seed:#x}: the dialled link stands"
        );
        assert_eq!(
            sim.dialled(SESSION_HOST, PEER_AT).begun,
            1,
            "seed {seed:#x}: nothing was dialled again"
        );
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, peer) = accepted(&sim, DeclarationSyncTimeout::LoseLink);
        // The stand-in that dialled is up once it read the listener's answer, which the session
        // counts its link up before: a send it is told to make before then is never made.
        sim.turns_to_rest();
        peer.send(Command::DeclareSubscriber(1, "demo/sync/pico"));
        peer.send(Command::FinishInitial);
        let until = now_ms(&sim) + 4 * SYNC_MS;
        sim.turns_with_time(STEP_MS, "four times to pass", || now_ms(&sim) >= until);
        assert_eq!(
            listener.faces_up(),
            1,
            "seed {seed:#x}: the accepted link stands"
        );
        assert_eq!(
            sim.recorded_writes()
                .last()
                .and_then(|stream| closing_reason(stream)),
            None,
            "seed {seed:#x}: no Close was written"
        );
    });
}

/// CONTROL: under `give-up-interest` both links stand past four times
/// DECLARATION_SYNC_FINAL_TIMEOUT_MS, nothing is dialled again and the accepted link writes no
/// Close.
#[test]
fn give_up_interest_keeps_both_links_whose_peers_never_ended_their_sync() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, _peer) = accepted(&sim, DeclarationSyncTimeout::GiveUpInterest);
        let until = now_ms(&sim) + 4 * SYNC_MS;
        sim.turns_with_time(STEP_MS, "four waits to pass", || now_ms(&sim) >= until);
        assert_eq!(
            listener.faces_up(),
            1,
            "seed {seed:#x}: the accepted link stands"
        );
        assert_eq!(
            sim.recorded_writes()
                .last()
                .and_then(|stream| closing_reason(stream)),
            None,
            "seed {seed:#x}: no Close was written"
        );
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (client, _peer) = dialled(&sim, DeclarationSyncTimeout::GiveUpInterest);
        let until = now_ms(&sim) + 4 * SYNC_MS;
        sim.turns_with_time(STEP_MS, "four waits to pass", || now_ms(&sim) >= until);
        assert_eq!(
            client.faces_up(),
            1,
            "seed {seed:#x}: the dialled link stands"
        );
        assert_eq!(
            sim.dialled(SESSION_HOST, PEER_AT).begun,
            1,
            "seed {seed:#x}: nothing was dialled again"
        );
    });
}
