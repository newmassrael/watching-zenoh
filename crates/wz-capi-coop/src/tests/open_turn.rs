// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's handshake in the simulated world (`tests::sim`), a turn of its own
//! (`CoopEngine::open_turn`): each turn steps the dial role's pump and looks at the link's life
//! only where the step moved the link or the life's time came, and the open returns at the look
//! that brings the link up, turning no face as a read does (`CoopEngine::face_turn`) and waiting
//! for nothing after the step that established the link.

use std::sync::atomic::Ordering;

use wz_runtime_coop::ClockSource;

use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::CoopConfig;

/// An open over a stand-in that answers its handshake returns with its link up, having turned no
/// face as a read does and looked at its link's life once, after the step that read the OpenAck;
/// with every wait at rest spending its bound of the world's clock, the clock stands through the
/// open. Turned red by an open that turns its face through the read's turn (`face_turns`), by a
/// look made after a step that moved nothing (`open_looks` past one), and by an open that waits
/// after the step that established its link before it looks at the life: the stand-in, which
/// declares nothing, sends nothing past its OpenAck, so that wait finds the world at rest and
/// spends its 10 s.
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
        assert_eq!(
            engine.takes.face_turns.load(Ordering::SeqCst),
            0,
            "the open turned its face as a read does"
        );
        assert_eq!(
            engine.takes.open_looks.load(Ordering::SeqCst),
            1,
            "the open looked at its link's life where no step moved it"
        );
        assert_eq!(
            sim.clock().now_us() - start,
            0,
            "a wait of the open spent its bound of the world's clock"
        );
    });
}
