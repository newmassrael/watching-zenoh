// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the machine of a group's node has its session do to the lines of what the node declared
//! ([`Duty`]): how sure they are and of which life, and which of them are told gone, or there again.
//! Nothing is decided here.

use super::*;
use wz_session_core::member_duty::Duty;
use wz_session_core::multicast_member_scope::MemberRows;
use wz_session_core::wire_id::EntityId;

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
            Duty::LinesUnsure => self.mark_lines(|row, _, given| {
                row.peer.remote_mut().lines_unsure(member, given);
            }),
            Duty::DoubtLife => self.mark_lines(|row, _, given| {
                row.peer.remote_mut().doubt_life(member, given);
            }),
            Duty::DoubtLifeAgain => self.mark_lines(|row, _, given| {
                row.peer.remote_mut().doubt_life_again(member, given);
            }),
            Duty::KeepFormer => self.mark_lines(|row, _, _| {
                row.peer.remote_mut().keep_former(member);
            }),
            Duty::SettleLines => self.mark_lines(|row, _, _| {
                row.peer.remote_mut().settle_lines(member);
            }),
            Duty::EndLife => {
                self.mark_lines(|row, asks, given| {
                    row.peer.remote_mut().end_life(member, given, asks);
                });
                self.retract_rows(MemberRows::ended_of(member));
            }
            Duty::Went => self.turn_member(member, false),
            Duty::TellHeld => self.turn_member(member, true),
            Duty::SweepAsked => self.retract_rows(MemberRows::asked_of(member, every)),
            Duty::SweepRest => self.retract_rows(MemberRows::rest_of(member)),
            Duty::SweepFormer => self.retract_rows(MemberRows::former_of(member)),
            Duty::DropLines => self.retract_rows(MemberRows::of(member)),
            Duty::Came
            | Duty::SayAsk
            | Duty::AwaitEnd
            | Duty::StandLine
            | Duty::StandOld
            | Duty::EndLine => {}
        }
    }

    /// Have `mark` mark lines of the row of the group's face, lent whether an ask of the group is for the
    /// tokens on a key, and the last entity id the session handed out.
    fn mark_lines(
        &mut self,
        mark: impl FnOnce(&mut super::registry::FaceRow, &dyn Fn(&str) -> bool, EntityId),
    ) {
        #[cfg(feature = "threads")]
        self.let_go();
        let at = self.records.face.at();
        let Some(mut held) = self.engine.live() else {
            return;
        };
        let core = &mut held.0;
        let tables = tables(&core.app);
        #[cfg(feature = "liveliness")]
        let nth = group_at(&core.faces, at).map(|group| group.nth());
        #[cfg(feature = "liveliness")]
        let asks = |key: &str| super::asks_tokens_on(tables, nth, key);
        #[cfg(not(feature = "liveliness"))]
        let asks = |_: &str| false;
        if let Some(place) = core.faces.get_mut(at) {
            mark(&mut place.row, &asks, tables.last_entity_id());
        }
    }

    /// Tell each line of the node tagged `member` gone, or there again (`there`), each kept: its
    /// subscribers and its queryables to the matching listeners, its tokens to the liveliness
    /// subscribers.
    fn turn_member(&mut self, member: u64, there: bool) {
        #[cfg(feature = "threads")]
        self.let_go();
        let face = self.records.face;
        let Some(mut held) = self.engine.live() else {
            return;
        };
        // The puts kept for the group's face stand on what its members declared.
        let mut its = MemberRows::of(member);
        if held.0.hand().next_member_row(face, &mut its).is_none() {
            return;
        }
        held.0.hand().control().turn_member(face, (member, there));
        self.engine.end_held(held);
        #[cfg(feature = "liveliness")]
        self.engine.hand_turned_tokens(face.at(), (member, there));
    }
}
