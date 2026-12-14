// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two closes that wait for their session's threads (`Session::hold_close`), asked at once on two
//! threads: the session is closed by one of them, the other is refused while that one is under way
//! or finds the session closed, and the session is marked closing once both return.
//!
//! Each round runs in the simulated world (`tests::sim`) under each seed of its list, the two
//! calls let go together off one barrier.

use std::sync::Barrier;

use wz_capi_port::SessionDrive;

use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::{CloseRefusing, CloseWithin, HoldCloseRefused};

/// Rounds of the two calls under each seed: the order the threads meet in is the host's, so one
/// round sees one of them.
const ROUNDS: usize = 32;

/// What one call of the close did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Did {
    /// Held the session open and closed it.
    Closed,
    /// Held the session once the other call had closed it.
    FoundClosed,
    /// Refused while the other call was under way.
    UnderWay,
}

/// Two closes asked at once close the session once: one call closes it, the other is refused
/// `UnderWay` or holds a session already closed, and after both the session is closed and marked
/// closing. Turned red by two calls held at once (`Session::close_call` not taken), each of which
/// finds the session open and closes it, or by a mark the close takes back once it is done.
#[test]
fn two_closes_at_once_close_the_session_once() {
    each_seed(|seed| {
        for round in 0..ROUNDS {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            assert!(
                !SessionDrive::is_closed(&*engine) && !engine.is_closing(),
                "CONTROL: seed {seed:#x} round {round}: the session is open"
            );
            let barrier = Barrier::new(2);
            let close = || {
                barrier.wait();
                match engine.hold_close(CloseRefusing::Nothing, CloseWithin::Forever) {
                    Ok(held) => {
                        assert!(held.quiet(), "a sim session has no thread to wait for");
                        if SessionDrive::is_closed(&*engine) {
                            Did::FoundClosed
                        } else {
                            SessionDrive::close(&*engine);
                            Did::Closed
                        }
                    }
                    Err(HoldCloseRefused::UnderWay) => Did::UnderWay,
                    Err(other) => panic!("seed {seed:#x} round {round}: refused {other:?}"),
                }
            };
            let did = std::thread::scope(|scope| {
                let first = scope.spawn(close);
                let second = scope.spawn(close);
                [first, second].map(|call| call.join().expect("a call of the close"))
            });
            assert_eq!(
                did.iter().filter(|did| **did == Did::Closed).count(),
                1,
                "seed {seed:#x} round {round}: one call closes the session: {did:?}"
            );
            assert!(
                did.iter()
                    .any(|did| matches!(did, Did::UnderWay | Did::FoundClosed)),
                "seed {seed:#x} round {round}: the other is refused or finds it closed: {did:?}"
            );
            assert!(
                SessionDrive::is_closed(&*engine),
                "seed {seed:#x} round {round}: closed"
            );
            assert!(
                engine.is_closing(),
                "seed {seed:#x} round {round}: marked closing"
            );
        }
    });
}
