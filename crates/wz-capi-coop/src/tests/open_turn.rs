// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's handshake in the simulated world (`tests::sim`), a line of its own on the opening
//! thread (`CoopEngine::open_turns`) that turns the dial role's row as a read turns a face
//! (`CoopEngine::row_turn`): each turn looks at the link's life where it is due, steps the dial
//! role's pump, and looks again only where the step moved the link or the life's time came, and
//! the open returns at the turn that brings the link up, waiting for nothing after the step that
//! established it.

use std::sync::atomic::Ordering;

use wz_runtime_coop::ClockSource;

use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::CoopConfig;

/// An open over a stand-in that answers its handshake returns with its link up, having turned its
/// face as a read does and looked at its link's life after a step once, after the step that read
/// the OpenAck; with every wait at rest spending its bound of the world's clock, the clock stands
/// through the open. Turned red by an open that turns its face through a turn of its own
/// (`face_turns` at none), by a look after a step that moved nothing (`walk_looks` past one),
/// and by a turn that leaves the look its step owes to the next turn: the open then waits after
/// the step that established its link, and the stand-in, which declares nothing, sends nothing
/// past its OpenAck, so that wait finds the world at rest and spends its 10 s.
#[test]
fn an_open_brings_its_link_up_at_the_step_that_establishes_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        sim.spend_idle_waits();
        let start = sim.clock().now_us();
        let engine = sim.open(CoopConfig {
            idle_wait_ms: 10_000,
            ..sim.config()
        });
        assert_eq!(engine.faces_up(), 1, "the open returns with its link up");
        assert!(
            engine.takes.face_turns.load(Ordering::SeqCst) > 0,
            "the open turns its face as a read does"
        );
        assert_eq!(
            engine.takes.walk_looks.load(Ordering::SeqCst),
            1,
            "the open looked at its link's life after a step that did not move it"
        );
        assert_eq!(
            sim.clock().now_us() - start,
            0,
            "a wait of the open spent its bound of the world's clock"
        );
    });
}

/// An open turns the dial role's row with the read slot it holds from its first look on, and
/// tries no row's slot: no row but the dial role's is the open's to turn before its link is up.
/// CONTROL: the open turned its face. Turned red by an open that pumps as a read does
/// (`CoopEngine::pump`, which tries the slot of each row it reaches before its wait), or by an
/// open that turns a row past the dial role's.
#[test]
fn an_open_turns_the_dial_row_with_the_slot_it_holds() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        sim.spend_idle_waits();
        let engine = sim.open(sim.config());
        assert_eq!(engine.faces_up(), 1, "the open returns with its link up");
        assert!(
            engine.takes.face_turns.load(Ordering::SeqCst) > 0,
            "the open turns its face"
        );
        assert_eq!(
            engine.takes.read_slot_takes.load(Ordering::SeqCst),
            0,
            "the open tries no row's read slot"
        );
    });
}

/// An open returns with its link established having made no read's pass: its waits are its own
/// (`CoopEngine::open_turns`), none a pass of the pump gathers (`Takes::pass_gathers`), and its
/// turns are of the dial role's row alone. CONTROL: the open turned its face across a wait, the
/// handshake's answers read by a turn after the one that sent its first message. Turned red by an
/// open that waits for the handshake through a read's wait (`CoopEngine::pump_wait`).
#[test]
fn the_open_returns_established_with_no_read_turn() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        sim.spend_idle_waits();
        let engine = sim.open(sim.config());
        assert_eq!(engine.faces_up(), 1, "the open returns with its link up");
        assert!(
            engine.takes.face_turns.load(Ordering::SeqCst) >= 2,
            "CONTROL: the open turned its face across a wait"
        );
        assert_eq!(
            engine.takes.pass_gathers.load(Ordering::SeqCst),
            0,
            "the open gathers no read's wait"
        );
    });
}
