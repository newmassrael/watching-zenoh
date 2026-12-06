// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keep-alives of a session sent beside its read (`CoopEngine::lease_turn`): a turn with no
//! read at all sends the KeepAlive of each tick the line was silent in, once, and a session whose
//! config leaves its keep-alives to the read, or that is closed, refuses the turn.

use wz_capi_port::SessionDrive;

#[cfg(feature = "query")]
use super::get::{ask, remote_get, settle};
use super::sim::{each_seed, Sim, STAND_IN_AT};
use super::CatchAll;
#[cfg(feature = "query")]
use super::Command;
use crate::{CoopConfig, LeaseBesideRead, LeaseTurnRefused};

/// The lease the session advertises, short so the ticks pass in a few moves of the clock.
const LEASE_MS: u64 = 600;

/// Turns of the keep-alives, each where the last said the next is owed, with no read between them:
/// a KeepAlive leaves for each silent tick, each turn reaches the face, and a second turn at the
/// same instant ends no tick again. The first tick may have spoken in the bring-up; the three after
/// it are silent. Turned red by a turn that leaves the keep-alive to the read, one that owes its
/// next turn past the tick, or one that answers a tick it did not end.
#[test]
fn a_lease_turn_sends_the_keep_alive_of_each_silent_tick_with_no_read() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..sim.config()
        });
        let mut turn = engine
            .lease_turn()
            .expect("a session that sends them beside its read");
        let (mut sent, mut left) = (0, 0);
        for _ in 0..4 {
            assert!(
                (1..=LEASE_MS).contains(&turn.next_in_ms),
                "the next turn is owed within the tick: {}",
                turn.next_in_ms
            );
            sim.advance_ms(turn.next_in_ms);
            let before = sim.addressed_to(STAND_IN_AT);
            turn = engine.lease_turn().expect("the session is open");
            left += sim.addressed_to(STAND_IN_AT) - before;
            sent += turn.sent;
            let again = engine.lease_turn().expect("the session is open");
            assert_eq!(again.sent, 0, "a tick is ended once");
        }
        assert!(sent >= 3, "{sent} KeepAlives for four ticks with no read");
        assert!(
            left >= sent,
            "{sent} KeepAlives sent, {left} datagrams left"
        );
        SessionDrive::close(&*engine);
        assert_eq!(engine.lease_turn(), Err(LeaseTurnRefused::Closed));
    });
}

/// A get nobody answers ends at its deadline with zenoh's timeout reply by the turns of the
/// keep-alives alone, with no read at all: what ends it while every read is inside a callback that
/// waits, as upstream times a query out apart from its receive. The turn after the get owes the
/// next by the deadline, within the keep-alives' tick, and the get is open until a turn at it. The
/// CONTROL is the same get of a session whose keep-alives are the read's: with no read it is still
/// open past its deadline, so nothing but the turn ends it. Turned red by a turn that leaves the
/// gets to the read, or one that owes its next turn by the tick alone.
#[cfg(feature = "query")]
#[test]
fn a_lease_turn_ends_a_get_at_its_deadline_with_no_read() {
    use wz_session_core::reply_sink::ReplyKind;

    const DEADLINE_MS: u64 = 40;
    each_seed(|seed| {
        for beside in [true, false] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(CoopConfig {
                lease_ms: LEASE_MS,
                lease_beside_read: beside.then_some(LeaseBesideRead),
                ..sim.config()
            });
            settle(&sim, &router, &engine, Command::Silence);
            let mut opts = remote_get();
            opts.timeout_ms = 40;
            let (issued, leg) = ask(&engine, "demo/lease/get", &opts, None);
            assert_eq!(issued, Ok(1));
            if !beside {
                sim.advance_ms(2 * DEADLINE_MS);
                assert_eq!(engine.lease_turn(), Err(LeaseTurnRefused::InRead));
                assert!(
                    !leg.lock().unwrap().ended,
                    "CONTROL: with no read and no turn, the get is open past its deadline"
                );
                continue;
            }
            let mut turn = engine
                .lease_turn()
                .expect("a session that sends them beside its read");
            let mut waited = 0;
            while !leg.lock().unwrap().ended {
                assert!(
                    (1..=DEADLINE_MS).contains(&turn.next_in_ms),
                    "the next turn is owed by the deadline: {}",
                    turn.next_in_ms
                );
                assert!(waited <= DEADLINE_MS, "open {waited} ms past the ask");
                sim.advance_ms(turn.next_in_ms);
                waited += turn.next_in_ms;
                turn = engine.lease_turn().expect("the session is open");
            }
            assert!(waited >= DEADLINE_MS, "ended {waited} ms after the ask");
            let replies = leg.lock().unwrap().replies.clone();
            assert_eq!(replies.len(), 1, "{replies:?}");
            assert_eq!(replies[0].0, ReplyKind::Err);
            assert_eq!(replies[0].2, b"Timeout");
        }
    });
}

/// A session whose config leaves its keep-alives to its read refuses a turn beside it, and sends
/// nothing. Turned red by a turn that sends what the session's contract does not.
#[test]
fn a_session_whose_read_sends_its_keep_alives_refuses_a_lease_turn() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            lease_ms: LEASE_MS,
            ..sim.config()
        });
        sim.advance_ms(LEASE_MS);
        let before = sim.addressed_to(STAND_IN_AT);
        assert_eq!(engine.lease_turn(), Err(LeaseTurnRefused::InRead));
        assert_eq!(sim.addressed_to(STAND_IN_AT), before, "nothing was sent");
    });
}
