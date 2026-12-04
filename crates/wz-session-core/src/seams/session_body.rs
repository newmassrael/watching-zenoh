// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The body of the seam `session_seam`: what the session keeps of a transport row.
//!
//! [`SessionRowBody`] keeps the seam's abstract state, four flags of the row, and changes each only
//! where the seam's contract does. Every effect on the session (the established gate, the face,
//! the group, the member's admission, the regions and the pool) is one call of its world, made
//! whatever the flags hold: a body decides on nothing but its world's answers, and these calls
//! answer nothing, so each is a request the session's own machinery takes as it stands.

use super::session_generated::init_outcome::InitOutcome;
use super::session_generated::session_seam::{
    SessionSeam, SessionSeamAbstraction, SessionSeamState, SessionSeamWorld,
};

/// What the session keeps of a transport row, as the seam `session_seam` states it.
#[derive(Debug)]
pub struct SessionRowBody {
    established: bool,
    up: bool,
    running: bool,
    member: bool,
}

impl<W: SessionSeamWorld> SessionSeam<W> for SessionRowBody {
    fn init(_world: &mut W) -> Result<Self, InitOutcome> {
        Ok(Self {
            established: false,
            up: false,
            running: false,
            member: false,
        })
    }

    fn enable_rx_tx_regions(&mut self, world: &mut W) {
        world.open_regions();
    }

    fn record_established_at(&mut self, world: &mut W) {
        world.open_established_gate();
        self.established = true;
    }

    fn bring_up(&mut self, world: &mut W) {
        world.bring_face_up();
        self.up = true;
    }

    // The face goes down before the gate closes, the reverse of the order they came up in, so no
    // declaration is replayed through a gate whose face is already gone.
    fn leave_established(&mut self, world: &mut W) {
        world.take_face_down();
        world.close_established_gate();
        self.up = false;
        self.established = false;
    }

    fn free_pool_slots(&mut self, world: &mut W) {
        world.return_pool_slots();
    }

    fn enter_running(&mut self, world: &mut W) {
        world.run_group();
        self.running = true;
    }

    fn init_rx_seq(&mut self, world: &mut W) {
        world.seed_member();
        self.member = true;
    }

    fn emit_peer_lost(&mut self, world: &mut W) {
        world.tell_member_lost();
        self.member = false;
    }
}

impl SessionSeamAbstraction for SessionRowBody {
    fn abstract_state(&self) -> SessionSeamState {
        SessionSeamState {
            established: self.established,
            up: self.up,
            running: self.running,
            member: self.member,
        }
    }

    /// A face is up only while the row is established: `bring_up` requires the gate open and
    /// `leave_established` takes both down.
    fn invariant(&self) -> bool {
        !self.up || self.established
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    /// The session's machinery below the seam, recording each call in order.
    #[derive(Default)]
    struct Session {
        calls: Vec<&'static str>,
    }

    impl SessionSeamWorld for Session {
        fn open_regions(&mut self) {
            self.calls.push("open_regions");
        }

        fn open_established_gate(&mut self) {
            self.calls.push("open_established_gate");
        }

        fn close_established_gate(&mut self) {
            self.calls.push("close_established_gate");
        }

        fn bring_face_up(&mut self) {
            self.calls.push("bring_face_up");
        }

        fn take_face_down(&mut self) {
            self.calls.push("take_face_down");
        }

        fn run_group(&mut self) {
            self.calls.push("run_group");
        }

        fn seed_member(&mut self) {
            self.calls.push("seed_member");
        }

        fn tell_member_lost(&mut self) {
            self.calls.push("tell_member_lost");
        }

        fn return_pool_slots(&mut self) {
            self.calls.push("return_pool_slots");
        }
    }

    fn fresh(session: &mut Session) -> SessionRowBody {
        <SessionRowBody as SessionSeam<Session>>::init(session).expect("init never refuses")
    }

    #[test]
    fn row_session_init_keeps_nothing() {
        let mut session = Session::default();
        let row = fresh(&mut session);
        assert_eq!(row.abstract_state(), SessionSeamState::initial());
        assert!(row.invariant());
        assert!(session.calls.is_empty());
    }

    #[test]
    fn row_session_establishment_opens_the_gate_then_brings_the_face_up() {
        let mut session = Session::default();
        let mut row = fresh(&mut session);
        row.record_established_at(&mut session);
        assert!(row.abstract_state().established);
        assert!(!row.abstract_state().up);
        row.bring_up(&mut session);
        let state = row.abstract_state();
        assert!(state.established && state.up);
        assert!(row.invariant());
        assert_eq!(session.calls, ["open_established_gate", "bring_face_up"]);
    }

    #[test]
    fn row_session_leaving_established_takes_the_face_down_then_closes_the_gate() {
        let mut session = Session::default();
        let mut row = fresh(&mut session);
        row.record_established_at(&mut session);
        row.bring_up(&mut session);
        session.calls.clear();
        row.leave_established(&mut session);
        let state = row.abstract_state();
        assert!(!state.established && !state.up);
        assert!(row.invariant());
        assert_eq!(session.calls, ["take_face_down", "close_established_gate"]);
    }

    #[test]
    fn row_session_leaving_established_before_the_face_came_up_still_closes_both() {
        let mut session = Session::default();
        let mut row = fresh(&mut session);
        row.record_established_at(&mut session);
        session.calls.clear();
        row.leave_established(&mut session);
        assert_eq!(row.abstract_state(), SessionSeamState::initial());
        assert_eq!(session.calls, ["take_face_down", "close_established_gate"]);
    }

    #[test]
    fn row_session_notices_tell_the_session_and_change_nothing() {
        let mut session = Session::default();
        let mut row = fresh(&mut session);
        row.record_established_at(&mut session);
        let before = row.abstract_state();
        session.calls.clear();
        row.enable_rx_tx_regions(&mut session);
        row.free_pool_slots(&mut session);
        assert_eq!(row.abstract_state(), before);
        assert_eq!(session.calls, ["open_regions", "return_pool_slots"]);
    }

    #[test]
    fn row_session_group_and_member_rows_move_only_their_own_flag() {
        let mut session = Session::default();
        let mut row = fresh(&mut session);
        row.enter_running(&mut session);
        assert_eq!(
            row.abstract_state(),
            SessionSeamState {
                running: true,
                ..SessionSeamState::initial()
            }
        );
        row.init_rx_seq(&mut session);
        assert!(row.abstract_state().member);
        row.emit_peer_lost(&mut session);
        assert_eq!(
            row.abstract_state(),
            SessionSeamState {
                running: true,
                ..SessionSeamState::initial()
            }
        );
        assert_eq!(
            session.calls,
            ["run_group", "seed_member", "tell_member_lost"]
        );
    }

    #[test]
    fn row_session_invariant_refuses_a_face_up_without_the_gate() {
        let row = SessionRowBody {
            established: false,
            up: true,
            running: false,
            member: false,
        };
        assert!(!row.invariant());
    }
}
