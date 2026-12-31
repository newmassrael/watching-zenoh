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
use core::cell::{Cell, RefCell};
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
impl From<MemberLife> for GroupMemberVerdictEnum {
    fn from(life: MemberLife) -> Self {
        match life {
            MemberLife::Same => Self::Same,
            MemberLife::SameMissed => Self::SameMissed,
            MemberLife::Unknown => Self::Unknown,
            MemberLife::SameSkipped => Self::SameSkipped,
            MemberLife::Other => Self::Other,
            MemberLife::Before => Self::Before,
            MemberLife::UnknownAgain => Self::UnknownAgain,
            MemberLife::UnknownNamed => Self::UnknownNamed,
        }
    }
}

/// Which event of a node's time comes next, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Awaits {
    /// None: it is asked nothing, or not until it is heard again.
    Nothing,
    /// `ask.due`: the next ask of the beat.
    Ask,
    /// `window.over`: the time the ask that is out has to be answered in.
    Window,
    /// `beat.over`: the lease the beat began in, its last ask waited for.
    Beat,
}

/// The parts of a node's lease its asks are counted in.
const PARTS: u64 = 8;

/// How many parts after the first ask of a beat each of its asks goes, as the node's document says.
const ASKS_AT: [u64; 4] = [0, 1, 3, 9];

/// An instant of the session's clock cut to a word, read as the one nearest the instant it is read at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Instant(u32);

impl Instant {
    fn of(at_ms: u64) -> Self {
        Self(at_ms as u32)
    }

    fn at_ms(self, near_ms: u64) -> u64 {
        let away = self.0.wrapping_sub(near_ms as u32) as i32;
        near_ms.saturating_add_signed(away.into())
    }
}

/// When the events of a node's time come. Its machine says which it waits for and counts its asks.
struct Hours {
    /// When it was asked last. Of no meaning in a beat that has made no ask.
    asked: Cell<Instant>,
    /// When the lines of a life that may be over end.
    former: Cell<Option<Instant>>,
}

impl Hours {
    const fn new() -> Self {
        Self {
            asked: Cell::new(Instant(0)),
            former: Cell::new(None),
        }
    }

    /// When what the node `awaits` comes, `asks` of the beat's asks made and its lease `lease_ms`: 0
    /// at once, `None` for never.
    fn due_ms(&self, awaits: Awaits, asks: u8, lease_ms: u64, now_ms: u64) -> Option<u64> {
        if awaits == Awaits::Nothing {
            return None;
        }
        let made = usize::from(asks).min(ASKS_AT.len());
        let Some(last) = made.checked_sub(1).and_then(|nth| ASKS_AT.get(nth)) else {
            return Some(0);
        };
        let parts = match awaits {
            Awaits::Nothing => return None,
            Awaits::Ask => ASKS_AT.get(made)?.saturating_sub(*last),
            Awaits::Window => 1,
            // Counted back to the ask the beat began with, and past the time the last one has.
            Awaits::Beat => PARTS.saturating_sub(*last).max(1),
        };
        let after_ms = lease_ms.saturating_mul(parts).div_ceil(PARTS);
        Some(self.asked.get().at_ms(now_ms).saturating_add(after_ms))
    }
}

/// One node of a group: its machine, at rest between two events, and its hours.
///
/// It is given its events through a shared reference: the group's table is held shared while the records
/// of a frame are handed out, and what they say of the node is given to it there. No event of it is
/// given within another, as nothing is handed out while the machine turns.
pub struct MemberNode {
    machine: RefCell<GroupMemberMachine<Recorded>>,
    hours: Hours,
}

impl MemberNode {
    /// A node that is not known of.
    pub fn new() -> Self {
        let mut machine = GroupMemberMachine::new(GroupMemberPolicy::new_with_checked_session_id(
            MEMBER_NODE_SESSION_ID,
            Recorded::default(),
        ));
        machine.initialize().unwrap_or_else(|never| match never {});
        Self {
            machine: RefCell::new(machine),
            hours: Hours::new(),
        }
    }

    /// Give the machine one event, by `event`, which calls the door of the machine the event has.
    pub fn give(&self, event: impl FnOnce(&mut GroupMemberMachine<Recorded>)) -> Duties {
        let mut machine = self.machine.borrow_mut();
        event(&mut machine);
        Duties(machine.actions().0.take())
    }

    /// What the machine says of itself, by `read`.
    pub fn read<T>(&self, read: impl FnOnce(&GroupMemberPolicy<Recorded>) -> T) -> T {
        read(self.machine.borrow().policy())
    }

    /// An ask that covers the node left at `now_ms` ([`Duty::SayAsk`]).
    pub fn asked(&self, now_ms: u64) {
        self.hours.asked.set(Instant::of(now_ms));
    }

    /// When what the node `awaits` comes, as it was asked last ([`Self::asked`]) and its lease is
    /// `lease_ms`: 0 at once, `None` for never.
    pub fn due_ms(&self, awaits: Awaits, lease_ms: u64, now_ms: u64) -> Option<u64> {
        let asks = self.read(|policy| policy.asks());
        self.hours.due_ms(awaits, asks, lease_ms, now_ms)
    }

    /// The lines held may be of a life that is over ([`Duty::DoubtLife`]): they end at `ends_ms`, a
    /// lease of that life from now, where no word confirms them. One that was to end them before is of a
    /// life ahead of that one, and ends none of them sooner.
    pub fn former_ends(&self, ends_ms: u64) {
        self.hours.former.set(Some(Instant::of(ends_ms)));
    }

    /// No line is left that ends so ([`Duty::SweepFormer`], [`Duty::DropLines`]).
    pub fn former_ended(&self) {
        self.hours.former.set(None);
    }

    /// When those lines end (`former.over`).
    pub fn former_ms(&self, now_ms: u64) -> Option<u64> {
        self.hours.former.get().map(|ends| ends.at_ms(now_ms))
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
                judged.map(|life| GroupMemberVerdictEnum::from(life).sce_name()),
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
        let node = MemberNode::new();
        assert_eq!(node.give(|_| {}).count(), 0, "a node not met yet has none");
        let met = node.give(|machine| {
            machine.process_node_join_with(crate::group_member::GroupMemberNodeJoinRef {
                life: MemberLife::Unknown.into(),
                was: MemberLife::Unknown.into(),
                far: false,
            });
        });
        assert_ne!(met.count(), 0, "a node met has some");
        assert_eq!(node.give(|_| {}).count(), 0, "none is told twice");
    }

    #[test]
    fn a_beats_asks_go_at_the_parts_of_the_lease_its_document_says() {
        const LEASE_MS: u64 = 8_000;
        let hours = Hours::new();
        let due = |awaits, asks, now_ms| hours.due_ms(awaits, asks, LEASE_MS, now_ms);
        let mut now_ms = 50_000;
        let mut at = std::vec::Vec::new();
        for asks in 0..4 {
            now_ms = due(Awaits::Ask, asks, now_ms).unwrap().max(now_ms);
            at.push(now_ms);
            hours.asked.set(Instant::of(now_ms));
            let window = due(Awaits::Window, asks + 1, now_ms);
            assert_eq!(
                window,
                Some(now_ms + 1_000),
                "the time each has to be answered"
            );
        }
        assert_eq!(at, [50_000, 51_000, 53_000, 59_000]);
        assert_eq!(due(Awaits::Ask, 4, now_ms), None, "a beat has four");
    }

    #[test]
    fn a_beat_is_over_a_lease_after_its_first_ask_and_past_its_last_ones_time() {
        const LEASE_MS: u64 = 8_000;
        let hours = Hours::new();
        // When the ask of that count left, in a beat that began at 50,000, and when the beat is over.
        for (asks, asked_ms, over_ms) in [
            (1, 50_000, 58_000),
            (2, 51_000, 58_000),
            (3, 53_000, 58_000),
            (4, 59_000, 60_000),
        ] {
            hours.asked.set(Instant::of(asked_ms));
            let over = hours.due_ms(Awaits::Beat, asks, LEASE_MS, asked_ms);
            assert_eq!(over, Some(over_ms), "of {asks} asks");
        }
    }

    #[test]
    fn a_node_awaits_nothing_at_no_hour_and_its_first_ask_at_once() {
        let hours = Hours::new();
        for asks in 0..=4 {
            assert_eq!(hours.due_ms(Awaits::Nothing, asks, 8_000, 50_000), None);
        }
        for awaits in [Awaits::Ask, Awaits::Beat] {
            assert_eq!(
                hours.due_ms(awaits, 0, 8_000, 50_000),
                Some(0),
                "{awaits:?}"
            );
        }
    }

    #[test]
    fn an_hour_is_read_over_the_seam_of_its_word() {
        const SEAM: u64 = 1 << 32;
        for (at_ms, near_ms) in [
            (SEAM - 5, SEAM + 5),
            (SEAM + 5, SEAM - 5),
            (3 * SEAM + 7, 3 * SEAM - 90_000),
            (12, 12),
        ] {
            assert_eq!(Instant::of(at_ms).at_ms(near_ms), at_ms, "near {near_ms}");
        }
    }

    #[test]
    fn the_lines_of_the_last_life_doubted_end_by_its_own_lease() {
        let node = MemberNode::new();
        assert_eq!(node.former_ms(1_000), None);
        node.former_ends(9_000);
        assert_eq!(node.former_ms(1_000), Some(9_000));
        node.former_ends(12_000);
        assert_eq!(
            node.former_ms(4_000),
            Some(12_000),
            "put off by the life after it"
        );
        node.former_ended();
        assert_eq!(node.former_ms(4_000), None);
    }
}
