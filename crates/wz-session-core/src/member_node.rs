// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The machine of one node of a multicast group as the group's table holds it ([`MemberNode`]), and
//! what it has the session do ([`Duty`]).
//!
//! `sources/session/proposed/group_member.scxml` decides everything there is to decide of a node.
//! Here an event is given to its machine, and what the machine answers is told in the order it
//! answered: a duty is done before the next is, and all of an event's before the next event.

use crate::group_member::{
    GroupMemberActions, GroupMemberMachine, GroupMemberPolicy, GroupMemberVerdictEnum,
};
use crate::member_life::MemberLife;
use core::cell::Cell;
use sce_rust_runtime::helpers::session_id::SessionId;

const MEMBER_NODE_SESSION_ID: SessionId = sce_rust_runtime::session_id!("group-member");

macro_rules! duties {
    ($($(#[$doc:meta])* $name:ident = $op:ident),* $(,)?) => {
        /// One thing the machine of a node has its session do, by the name its document gives it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Duty {
            $($(#[$doc])* $name),*
        }

        impl Duty {
            const ALL: &'static [Self] = &[$(Self::$name),*];
        }

        impl GroupMemberActions for Recorded {
            const REALIZATION: ::sce_rust_runtime::ActionRealization =
                ::sce_rust_runtime::ActionRealization::Performs;

            $(fn $op(&mut self) {
                self.record(Duty::$name);
            })*

            fn impossible(&mut self) {
                debug_assert!(false, "a node's machine was given what it is never given");
            }
        }
    };
}

duties! {
    /// The node is a member again.
    Came = came,
    /// It is a member no more.
    Went = went,
    /// No line of the node's is confirmed any more.
    LinesUnsure = lines_unsure,
    /// The lines, and the numbers held, may be of a life that is over.
    DoubtLife = doubt_life,
    /// The same, behind a JOIN no word went on from.
    DoubtLifeAgain = doubt_life_again,
    /// The lines the last doubt gave a lease are the life's that goes on.
    KeepFormer = keep_former,
    /// The lines of the life before are over.
    EndLife = end_life,
    /// The lines said since the last JOIN are the held life's.
    SettleLines = settle_lines,
    /// The ask goes out.
    SayAsk = say_ask,
    /// Each line told gone by the lease alone is told there again.
    TellHeld = tell_held,
    /// The line of the token said stands.
    StandLine = stand_line,
    /// The line of the token taken back is over.
    EndLine = end_line,
    /// Each line the ask covered and no word confirmed is over.
    SweepUnsure = sweep_unsure,
    /// Each line of the life before that no word confirmed since is over.
    SweepFormer = sweep_former,
    /// The lines are let go of.
    DropLines = drop_lines,
}

/// How many bits of [`Duties`] say one duty.
const DUTY_BITS: u32 = 4;

// None of them is said by the value that says there is none.
const _: () = assert!(Duty::ALL.len() < 1 << DUTY_BITS);

/// What a turn of the machine had done so far, empty between two turns.
#[derive(Default)]
pub struct Recorded(Cell<u64>);

impl Recorded {
    fn record(&mut self, duty: Duty) {
        let told = self.0.get_mut();
        let at = u64::BITS.saturating_sub(told.leading_zeros());
        let at = at.next_multiple_of(DUTY_BITS);
        debug_assert!(at < u64::BITS, "an event has a node's session do no more");
        *told |= (duty as u64).wrapping_add(1).checked_shl(at).unwrap_or(0);
    }
}

/// The duties of one event, in the order they are to be done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use = "the machine went on as if each was done"]
pub struct Duties(u64);

impl Iterator for Duties {
    type Item = Duty;

    fn next(&mut self) -> Option<Duty> {
        let said = self.0 & ((1 << DUTY_BITS) - 1);
        self.0 >>= DUTY_BITS;
        let at = usize::try_from(said).ok()?.checked_sub(1)?;
        Duty::ALL.get(at).copied()
    }
}

/// What the document reads a JOIN and a frame by, from the answer of the documents that judge one.
pub(crate) fn verdict(life: MemberLife) -> GroupMemberVerdictEnum {
    match life {
        MemberLife::Same => GroupMemberVerdictEnum::Same,
        MemberLife::SameMissed => GroupMemberVerdictEnum::SameMissed,
        MemberLife::Unknown => GroupMemberVerdictEnum::Unknown,
        MemberLife::SameSkipped => GroupMemberVerdictEnum::SameSkipped,
        MemberLife::Other => GroupMemberVerdictEnum::Other,
        MemberLife::Before => GroupMemberVerdictEnum::Before,
        MemberLife::UnknownAgain => GroupMemberVerdictEnum::UnknownAgain,
        MemberLife::UnknownNamed => GroupMemberVerdictEnum::UnknownNamed,
    }
}

/// One node of a group: its machine, at rest between two events.
pub struct MemberNode {
    machine: GroupMemberMachine<Recorded>,
}

impl MemberNode {
    /// A node that is not known of.
    pub fn new() -> Self {
        let mut machine = GroupMemberMachine::new(GroupMemberPolicy::new_with_checked_session_id(
            MEMBER_NODE_SESSION_ID,
            Recorded::default(),
        ));
        machine.initialize().unwrap_or_else(|never| match never {});
        Self { machine }
    }

    /// Give the machine one event, by `event`, which calls the door of the machine the event has.
    pub fn give(&mut self, event: impl FnOnce(&mut GroupMemberMachine<Recorded>)) -> Duties {
        event(&mut self.machine);
        Duties(self.machine.actions().0.take())
    }

    /// What the machine says of itself, by `read`.
    pub fn read<T>(&self, read: impl FnOnce(&GroupMemberPolicy<Recorded>) -> T) -> T {
        read(self.machine.policy())
    }
}

impl Default for MemberNode {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(duties: &[Duty]) -> std::vec::Vec<Duty> {
        let mut recorded = Recorded::default();
        for duty in duties {
            recorded.record(*duty);
        }
        Duties(recorded.0.take()).collect()
    }

    #[test]
    fn what_a_turn_recorded_is_told_in_its_order() {
        assert_eq!(told(&[]), []);
        for duty in Duty::ALL {
            assert_eq!(told(&[*duty]), [*duty]);
        }
        let both = [Duty::Went, Duty::Came, Duty::Came, Duty::DropLines];
        assert_eq!(told(&both), both);
        // The first and the last value of a duty, at both ends of the word.
        let full: std::vec::Vec<Duty> = (Duty::ALL.iter().copied().cycle()).take(16).collect();
        assert_eq!(told(&full), full);
    }

    #[test]
    fn a_verdict_keeps_its_name_in_the_nodes_document() {
        for raw in 0..=u8::MAX {
            let judged = MemberLife::from_underlying(raw);
            assert_eq!(
                judged.map(|life| verdict(life).sce_name()),
                judged.map(MemberLife::declared_name),
            );
            assert_eq!(
                judged.is_some(),
                GroupMemberVerdictEnum::from_underlying(raw).is_some()
            );
        }
    }

    #[test]
    fn a_turn_tells_its_own_duties_alone() {
        let mut node = MemberNode::new();
        assert_eq!(node.give(|_| {}).count(), 0, "a node not met yet has none");
        let met = node.give(|machine| {
            machine.process_node_join_with(crate::group_member::GroupMemberNodeJoinRef {
                life: verdict(MemberLife::Unknown),
                was: verdict(MemberLife::Unknown),
                far: false,
            });
        });
        assert_ne!(met.count(), 0, "a node met has some");
        assert_eq!(node.give(|_| {}).count(), 0, "none is told twice");
    }
}
