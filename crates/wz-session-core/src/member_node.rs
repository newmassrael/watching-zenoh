// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The machine of one node of a multicast group as the group's table holds it ([`MemberNode`]).
//!
//! `sources/session/proposed/group_member.scxml` decides everything there is to decide of a node.
//! Here an event is given to its machine, and what the machine answers is told in the order it
//! answered: a duty is done before the next is, and all of an event's before the next event.

use crate::group_member::{
    GroupMemberActions, GroupMemberAddressOverRef, GroupMemberAnswerEndRef, GroupMemberCompiled,
    GroupMemberDueEnum as Due, GroupMemberEvent, GroupMemberHeld, GroupMemberNodeFrameRef,
    GroupMemberNodeJoinRef, GroupMemberTokensHeardRef, GroupMemberVerdictEnum,
    GroupMemberWordEndRef, GroupMemberWordTokenRef,
};
use crate::member_duty::{Duties, Duty};
use crate::member_life::{HeldLife, MemberLife};
use core::cell::Cell;

/// What a turn of the machine had done so far, empty between two turns.
#[derive(Default)]
pub struct Recorded(Cell<Duties>);

macro_rules! performs {
    ($($op:ident => $name:ident),* $(,)?) => {
        impl GroupMemberActions for Recorded {
            const REALIZATION: ::sce_rust_runtime::ActionRealization =
                ::sce_rust_runtime::ActionRealization::Performs;

            $(fn $op(&mut self) {
                self.0.get_mut().record(Duty::$name);
            })*

            fn impossible(&mut self) {
                debug_assert!(false, "a node's machine was given what it is never given");
            }
        }
    };
}

performs! {
    came => Came,
    went => Went,
    lines_unsure => LinesUnsure,
    doubt_life => DoubtLife,
    doubt_life_again => DoubtLifeAgain,
    lease_lines => LeaseLines,
    keep_former => KeepFormer,
    end_life => EndLife,
    settle_lines => SettleLines,
    say_ask => SayAsk,
    tell_held => TellHeld,
    await_end => AwaitEnd,
    stand_line => StandLine,
    stand_old => StandOld,
    stand_former => StandFormer,
    end_line => EndLine,
    sweep_asked => SweepAsked,
    sweep_rest => SweepRest,
    sweep_former => SweepFormer,
    count_lines => CountLines,
    drop_lines => DropLines,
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
            MemberLife::UnknownNamed => Self::UnknownNamed,
        }
    }
}

/// An event of a node, with what its door takes: a value, so that every giver shares one turn of the
/// machine.
#[derive(Clone, Copy)]
pub enum NodeEvent {
    /// One that has no data.
    Bare(GroupMemberEvent),
    Join(GroupMemberNodeJoinRef),
    Frame(GroupMemberNodeFrameRef),
    AddressOver(GroupMemberAddressOverRef),
    TokensHeard(GroupMemberTokensHeardRef),
    WordToken(GroupMemberWordTokenRef),
    WordEnd(GroupMemberWordEndRef),
    AnswerEnd(GroupMemberAnswerEndRef),
}

impl NodeEvent {
    fn turns(self, machine: &mut GroupMemberCompiled<Recorded>) {
        match self {
            Self::Bare(event) => machine.process_event(event),
            Self::Join(said) => machine.process_node_join_with(said),
            Self::Frame(said) => machine.process_node_frame_with(said),
            Self::AddressOver(over) => machine.process_address_over_with(over),
            Self::TokensHeard(heard) => machine.process_tokens_heard_with(heard),
            Self::WordToken(said) => machine.process_word_token_with(said),
            Self::WordEnd(said) => machine.process_word_end_with(said),
            Self::AnswerEnd(end) => machine.process_answer_end_with(end),
        }
    }
}

/// The parts of a node's lease its asks are counted in.
const PARTS: u64 = 8;

/// How many parts after the first ask of a beat each of its asks goes, as the node's document says.
const ASKS_AT: [u64; 4] = [0, 1, 3, 9];

/// How often the wait for the next ask doubles past the last one of a beat that had no answer, from a whole
/// lease behind it, as the document says: the longest from there on.
const PAST_DOUBLED: u32 = 3;

/// The longest wait, half of how far from the present an [`Instant`] is read: a node may state any lease.
pub(crate) const WAIT_MOST_MS: u64 = 1 << 30;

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
    /// When it was asked last, or a subscriber of the session's asked it. Of no meaning in a beat that
    /// has made no ask.
    asked: Cell<Instant>,
    /// When the lines of a life that may be over end. Of no meaning where none are held.
    former: Cell<Instant>,
}

impl Hours {
    const fn new() -> Self {
        Self {
            asked: Cell::new(Instant(0)),
            former: Cell::new(Instant(0)),
        }
    }

    /// When the event that is `due` next comes, `asks` made since the beat began and the node's lease
    /// `lease_ms`: 0 at once, `None` for never.
    fn due_ms(&self, due: Due, asks: u8, lease_ms: u64, now_ms: u64) -> Option<u64> {
        if due == Due::None {
            return None;
        }
        let made = usize::from(asks).min(ASKS_AT.len());
        let Some(last) = made.checked_sub(1).and_then(|nth| ASKS_AT.get(nth)) else {
            return Some(0);
        };
        let parts = match due {
            Due::None => return None,
            Due::Ask => match ASKS_AT.get(made) {
                Some(next) => next.saturating_sub(*last),
                None => {
                    let past = u32::from(asks).saturating_sub(ASKS_AT.len() as u32);
                    PARTS.wrapping_shl(past.min(PAST_DOUBLED))
                }
            },
            Due::Window => 1,
            // Counted back to the ask the beat began with, and past the time the last one has.
            Due::Beat => PARTS.saturating_sub(*last).max(1),
        };
        let after_ms = lease_ms.saturating_mul(parts).div_ceil(PARTS);
        let after_ms = after_ms.min(WAIT_MOST_MS);
        Some(self.asked.get().at_ms(now_ms).saturating_add(after_ms))
    }
}

/// One node of a group: its machine, put down between two events, and its hours.
///
/// It is given its events through a shared reference: the group's table is held shared while the records
/// of a frame are handed out, and what they say of the node is given to it there. No event of it is
/// given within another, as nothing is handed out while the machine turns.
pub struct MemberNode {
    machine: Cell<GroupMemberHeld>,
    hours: Hours,
    /// The life held of it, of one whose JOINs say the number of theirs.
    pub(crate) life: Cell<HeldLife>,
    /// It is a member ([`Duty::Came`]).
    here: Cell<bool>,
    /// It stood at more than one address, and no address of its was told gone since.
    pub(crate) far: Cell<bool>,
    /// Lines are held that end at an hour of its (`Hours::former`).
    former: Cell<bool>,
}

impl MemberNode {
    /// A node that is not known of.
    pub fn new() -> Self {
        Self {
            machine: Cell::new(GroupMemberHeld::INITIAL),
            hours: Hours::new(),
            life: Cell::new(HeldLife::default()),
            here: Cell::new(false),
            far: Cell::new(false),
            former: Cell::new(false),
        }
    }

    /// Give the machine one event at `now_ms`. What of its duties is the node's own is done here. An event the machine did not come to rest
    /// behind is one that did not come: none of its duties is done, and the node is as it was.
    pub fn give(&self, now_ms: u64, event: NodeEvent) -> Duties {
        let mut machine = GroupMemberCompiled::from_held(self.machine.get(), Recorded::default());
        event.turns(&mut machine);
        match machine.held() {
            Ok(held) => self.machine.set(held),
            Err(why) => {
                debug_assert!(false, "a node's machine does not rest: {why:?}");
                crate::diag_warn!("group: a word of a node was not read to its end ({why:?})");
                return Duties::NONE;
            }
        }
        let duties = machine.actions().0.take();
        for duty in duties {
            match duty {
                Duty::Came => self.here.set(true),
                Duty::Went => self.here.set(false),
                Duty::SayAsk | Duty::AwaitEnd => self.hours.asked.set(Instant::of(now_ms)),
                Duty::SweepFormer | Duty::DropLines => self.former_ended(),
                _ => {}
            }
        }
        duties
    }

    /// Whether the node is a member: from [`Duty::Came`] to [`Duty::Went`].
    pub fn here(&self) -> bool {
        self.here.get()
    }

    /// Which event of its time it waits for, and how many asks of its beat were made.
    pub fn due(&self) -> (Due, u8) {
        let held = self.held();
        (held.due(), held.asks())
    }

    /// The machine at rest, which says of itself what its document publishes.
    pub(crate) fn held(&self) -> GroupMemberHeld {
        self.machine.get()
    }

    /// The states the machine is in.
    #[cfg(any(test, feature = "test-doors"))]
    pub fn states(&self) -> crate::group_member::GroupMemberConfiguration {
        GroupMemberCompiled::from_held(self.held(), Recorded::default()).get_active_states()
    }

    /// Whether lines are held that end with a life that may be over ([`Self::former_ends`]).
    #[cfg(any(test, feature = "test-doors"))]
    pub fn doubts_former(&self) -> bool {
        self.former.get()
    }

    /// When the event of its time that comes next does, as it was asked last ([`Duty::SayAsk`]) and its
    /// lease is `lease_ms`: 0 at once, `None` for never.
    pub fn due_ms(&self, lease_ms: u64, now_ms: u64) -> Option<u64> {
        let (due, asks) = self.due();
        self.hours.due_ms(due, asks, lease_ms, now_ms)
    }

    /// The lines held may be of a life that is over ([`Duty::DoubtLife`]): they end at `ends_ms`, a
    /// lease of that life from now, where no word confirms them. One that was to end them before is of a
    /// life ahead of that one, and ends none of them sooner.
    pub fn former_ends(&self, ends_ms: u64) {
        self.former.set(true);
        self.hours.former.set(Instant::of(ends_ms));
    }

    /// No line is left that ends so ([`Duty::SweepFormer`], [`Duty::DropLines`]).
    pub fn former_ended(&self) {
        self.former.set(false);
    }

    /// When those lines end (`former.over`).
    pub fn former_ms(&self, now_ms: u64) -> Option<u64> {
        (self.former.get()).then(|| self.hours.former.get().at_ms(now_ms))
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
        let none = NodeEvent::Bare(GroupMemberEvent::WindowOver);
        assert_eq!(
            node.give(1_000, none).count(),
            0,
            "a node not met yet has none"
        );
        let join = NodeEvent::Join(GroupMemberNodeJoinRef {
            begins: false,
            life: MemberLife::Unknown.into(),
            was: MemberLife::Unknown.into(),
            far: false,
            first: true,
            stood: false,
            awaited: false,
        });
        let met = node.give(1_000, join);
        assert!(met.has(Duty::Came) && node.here(), "a node met is a member");
        assert_eq!(node.give(1_000, none).count(), 0, "none is told twice");
    }

    #[test]
    fn a_beats_asks_go_at_the_parts_of_the_lease_its_document_says() {
        const LEASE_MS: u64 = 8_000;
        let hours = Hours::new();
        let due = |what, asks, now_ms| hours.due_ms(what, asks, LEASE_MS, now_ms);
        let mut now_ms = 50_000;
        let mut at = std::vec::Vec::new();
        for asks in 0..4 {
            now_ms = due(Due::Ask, asks, now_ms).unwrap().max(now_ms);
            at.push(now_ms);
            hours.asked.set(Instant::of(now_ms));
            let window = due(Due::Window, asks + 1, now_ms);
            assert_eq!(
                window,
                Some(now_ms + 1_000),
                "the time each has to be answered"
            );
        }
        assert_eq!(at, [50_000, 51_000, 53_000, 59_000]);
        assert_eq!(
            due(Due::Ask, 4, now_ms),
            Some(now_ms + LEASE_MS),
            "a beat has four, and the next ask is a lease behind it"
        );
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
            let over = hours.due_ms(Due::Beat, asks, LEASE_MS, asked_ms);
            assert_eq!(over, Some(over_ms), "of {asks} asks");
        }
    }

    /// The parts of the lease since `from_ms` at which `node` is asked by `until_ms`, each time of its
    /// given as it comes and no ask answered.
    fn asked_at(node: &MemberNode, from_ms: u64, until_ms: u64) -> std::vec::Vec<u64> {
        let mut at = std::vec::Vec::new();
        let mut now_ms = from_ms;
        while let Some(due_ms) = node.due_ms(LEASE_MS, now_ms) {
            now_ms = now_ms.max(due_ms);
            if now_ms > until_ms {
                break;
            }
            let event = match node.due().0 {
                Due::None => break,
                Due::Ask => GroupMemberEvent::AskDue,
                Due::Window => GroupMemberEvent::WindowOver,
                Due::Beat => GroupMemberEvent::BeatOver,
            };
            if node.give(now_ms, NodeEvent::Bare(event)).has(Duty::SayAsk) {
                at.push((now_ms - from_ms) * PARTS / LEASE_MS);
            }
        }
        at
    }

    const LEASE_MS: u64 = 8_000;

    /// A JOIN by which the node is in `life`, and said something in it that no one heard.
    fn join_past_a_word(life: MemberLife) -> NodeEvent {
        NodeEvent::Join(GroupMemberNodeJoinRef {
            begins: false,
            life: life.into(),
            was: MemberLife::Unknown.into(),
            far: false,
            first: false,
            stood: false,
            awaited: false,
        })
    }

    #[test]
    fn a_node_that_answers_none_of_a_beat_is_asked_twice_as_far_apart_each_time() {
        const EACH: [u64; 4] = [0, 1, 3, 9];
        // One, two, four and eight leases behind the last of them, and eight from there on.
        const PAST: [u64; 6] = [17, 33, 65, 129, 193, 257];
        let all = [&EACH[..], &PAST[..]].concat();
        let node = MemberNode::new();
        let _ = node.give(1_000, join_past_a_word(MemberLife::UnknownNamed));
        assert_eq!(asked_at(&node, 1_000, 1_000 + 260_000), all, "as it is met");

        // What is learned of it has it asked as often as at first.
        let hole_ms = 300_000;
        let _ = node.give(hole_ms, NodeEvent::Bare(GroupMemberEvent::NodeHole));
        assert_eq!(asked_at(&node, hole_ms, hole_ms + 260_000), all, "a hole");
        let life_ms = 600_000;
        let _ = node.give(life_ms, join_past_a_word(MemberLife::Other));
        let past = asked_at(&node, life_ms, life_ms + 70_000);
        assert_eq!(past, all[..7], "another life");
        let whole = NodeEvent::AnswerEnd(GroupMemberAnswerEndRef {
            ours: true,
            again: true,
            rest: false,
            alone: false,
            held: false,
        });
        assert!(node.give(671_000, whole).has(Duty::SweepAsked));
        let past = asked_at(&node, 671_000, 1_000_000);
        assert!(past.is_empty(), "an answer, late: {past:?}");

        let unsure = MemberNode::new();
        let _ = unsure.give(1_000, join_past_a_word(MemberLife::Unknown));
        let asked = asked_at(&unsure, 1_000, 300_000);
        assert_eq!(asked, EACH, "CONTROL: one not known to answer whole");
    }

    /// The ask a subscriber makes as it begins is the first of a beat of its own, however long the one
    /// of the session's that comes next is off.
    #[test]
    fn a_subscriber_that_begins_waits_for_no_ask_set_apart() {
        let node = MemberNode::new();
        let _ = node.give(1_000, join_past_a_word(MemberLife::UnknownNamed));
        let past = asked_at(&node, 1_000, 1_000 + 70_000);
        assert_eq!(
            past.last(),
            Some(&65),
            "CONTROL: the next is eight leases off"
        );
        let begun_ms = 80_000;
        let heard = GroupMemberTokensHeardRef { stand: true };
        let _ = node.give(begun_ms, NodeEvent::TokensHeard(heard));
        let asked = asked_at(&node, begun_ms, begun_ms + 20_000);
        assert_eq!(asked, [1, 3, 9, 17], "behind the subscriber's own");
    }

    #[test]
    fn a_node_awaits_nothing_at_no_hour_and_its_first_ask_at_once() {
        let hours = Hours::new();
        for asks in 0..=4 {
            assert_eq!(hours.due_ms(Due::None, asks, 8_000, 50_000), None);
        }
        for due in [Due::Ask, Due::Beat] {
            assert_eq!(hours.due_ms(due, 0, 8_000, 50_000), Some(0), "{due:?}");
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
