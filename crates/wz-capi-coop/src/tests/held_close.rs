// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two closes that wait for their session's threads (`Session::hold_close`), asked at once on two
//! threads: the session is closed by one of them, the other is refused while that one is under way
//! or finds the session closed, and the session is marked closing once both return.
//!
//! The two calls are threads of the model checker's run in the simulated world (`tests::sim`),
//! whose schedules it searches (`every_schedule`), so each order the two meet in is reached, not
//! the one the host's scheduler happens to give.

use wz_capi_port::SessionDrive;
use wz_host_sync::model::scope;

use super::sim::every_schedule;
use super::CatchAll;
use crate::{CloseRefusing, CloseWithin, HoldCloseRefused};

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
    every_schedule(|sim| {
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        assert!(
            !SessionDrive::is_closed(&*engine) && !engine.is_closing(),
            "CONTROL: the session is open"
        );
        let close = || match engine.hold_close(CloseRefusing::Nothing, CloseWithin::Forever) {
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
            Err(other) => panic!("refused {other:?}"),
        };
        let did = scope(|threads| {
            let first = threads.spawn(close);
            let second = threads.spawn(close);
            [first.join(), second.join()]
        });
        assert_eq!(
            did.iter().filter(|did| **did == Did::Closed).count(),
            1,
            "one call closes the session: {did:?}"
        );
        assert!(
            did.iter()
                .any(|did| matches!(did, Did::UnderWay | Did::FoundClosed)),
            "the other is refused or finds it closed: {did:?}"
        );
        assert!(SessionDrive::is_closed(&*engine), "closed");
        assert!(engine.is_closing(), "marked closing");
    });
}
