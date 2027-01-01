// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the machine of a group's node has its session do to the lines of what the node declared
//! ([`Duty`]): how sure they are and of which life, and which of them are told gone, or there again.
//! Nothing is decided here.

use super::*;
use wz_session_core::member_duty::Duty;
use wz_session_core::multicast_member_scope::MemberRows;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    DirectSink<'_, L, C, Abi>
{
    /// Do `duty` for the lines held of the node tagged `member`: `every` where its answer said each of
    /// its tokens again, and not those on the keys it was asked for on alone.
    ///
    /// A line said or taken back is by the record that says so, and an ask's marks are made as it leaves,
    /// by which keys it is for (`Groups::mark_asked`).
    // Out of line: no record of a node that goes on has it do anything here.
    #[cold]
    #[inline(never)]
    pub(super) fn member_lines(&mut self, member: u64, duty: Duty, every: bool) {
        match duty {
            Duty::LinesUnsure
            | Duty::DoubtLife
            | Duty::DoubtLifeAgain
            | Duty::KeepFormer
            | Duty::SettleLines => self.mark_lines(member, duty),
            Duty::EndLife => {
                self.mark_lines(member, duty);
                self.retract_rows(MemberRows::ended_of(member));
            }
            Duty::Went | Duty::TellHeld => {
                #[cfg(feature = "threads")]
                self.let_go();
                let turned = (member, duty == Duty::TellHeld);
                self.engine.turn_member(self.records.face, turned);
            }
            Duty::SweepAsked => self.retract_rows(MemberRows::asked_of(member, every)),
            Duty::SweepRest => self.retract_rows(MemberRows::rest_of(member)),
            Duty::SweepFormer => self.retract_rows(MemberRows::former_of(member)),
            Duty::CountLines => self.count_lines(member),
            Duty::DropLines => self.retract_rows(MemberRows::of(member)),
            Duty::Came
            | Duty::LeaseLines
            | Duty::SayAsk
            | Duty::AwaitEnd
            | Duty::StandLine
            | Duty::StandOld
            | Duty::StandFormer
            | Duty::EndLine => {}
        }
    }

    /// Count each token held of the node tagged `member` as a declaration let go of, and say so in the
    /// log: another node took its row, whose name went with it.
    fn count_lines(&mut self, member: u64) {
        if !crate::engine::dropped::HEARD {
            return;
        }
        #[cfg(feature = "threads")]
        self.let_go();
        let face = self.records.face;
        let Some(mut held) = self.engine.live() else {
            return;
        };
        let core = &mut held.0;
        let lost = (core.faces.get(face.at()))
            .map_or(0, |place| MemberRows::tokens_of(member, &place.row.peer));
        for _ in 0..lost {
            crate::engine::dropped::tell(
                core,
                face,
                #[cfg(wz_group_senders)]
                None,
                wz_session_core::dropped::Dropped::Declaration(DeclKind::Token),
            );
        }
    }

    /// Mark the lines of the node tagged `member` in the row of the group's face as `duty` has it
    /// (`TableViewMut::mark_member`), by which tokens an ask of the group is for.
    fn mark_lines(&mut self, member: u64, duty: Duty) {
        #[cfg(feature = "threads")]
        self.let_go();
        let at = self.records.face.at();
        let Some(mut held) = self.engine.live() else {
            return;
        };
        let core = &mut held.0;
        let tables = tables(&core.app);
        #[cfg(feature = "liveliness")]
        let nth = super::group_at(&core.faces, at).map(|group| group.nth());
        #[cfg(feature = "liveliness")]
        let asks = |key: &str| super::asks_tokens_on(tables, nth, key);
        #[cfg(not(feature = "liveliness"))]
        let asks = |_: &str| false;
        if let Some(place) = core.faces.get_mut(at) {
            let mut remote = place.row.peer.remote_mut();
            remote.mark_member(
                member,
                duty,
                tables.last_entity_id(),
                wz_session_core::thin_call::Consult::new(&asks),
            );
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Tell each line of the node tagged by the first of `turned`, of the face `face`, gone, or there
    /// again (the second), each kept: its subscribers and its queryables to the matching listeners, its
    /// tokens to the liveliness subscribers.
    #[cold]
    #[inline(never)]
    fn turn_member(&self, face: HeldFace, turned: (u64, bool)) {
        let Some(mut held) = self.live() else {
            return;
        };
        held.0.hand().control().turn_member(face, turned);
        self.end_held(held);
        #[cfg(feature = "liveliness")]
        self.hand_untold_tokens(face.at(), Some(turned));
    }

    /// Tell what each node of the group of the row `face` declared gone whose lease was over by
    /// `now_us`, and have the row turned at the next one: the group holds no session, whose step would.
    #[cold]
    #[inline(never)]
    pub(super) fn group_goes_unheard(&self, face: &DirectFace<L, C, Abi>, now_us: u64) {
        let at = face.at();
        let mut walk = wz_session_core::multicast_dispatch::LapseWalk::new();
        loop {
            let Some(mut held) = self.live() else {
                return;
            };
            let core = &mut held.0;
            let now_ms = core.engine.session_time.ms_at(now_us);
            let Some(id) = core.faces.get(at).map(|place| place.id) else {
                return;
            };
            let silent = super::group_at(&core.faces, at)
                .and_then(|group| group.silent_by(now_ms, &mut walk));
            let Some(silent) = silent else {
                self.arm_unheard(face, core);
                return;
            };
            drop(held);
            let member = wz_session_core::wire_id::sender_tag(silent.sender);
            for duty in silent.duties {
                debug_assert_eq!(duty, Duty::Went, "nothing else comes of a silence");
                self.turn_member(HeldFace::new(at, id), (member, false));
            }
        }
    }

    /// Have the row `face` of a group that holds no session turned as the first lease of its nodes is over.
    pub(super) fn arm_unheard(&self, face: &DirectFace<L, C, Abi>, state: &EngineState<L, C, Abi>) {
        let first_ms = super::group_at(&state.faces, face.at())
            .map_or(u64::MAX, |group| group.first_lapse_ms());
        let due_us = match first_ms {
            u64::MAX => u64::MAX,
            ms => state.engine.session_time.us_at_ms(ms),
        };
        self.arm_pump(face, due_us);
    }
}
