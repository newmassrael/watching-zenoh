// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The number a put or a delete carries where its session sends it both on a link and to a group
//! (the policy `group-link-once`), and what a session that hears a node both ways keeps of
//! the numbers it heard: the copy that comes first is told, whichever way it came, and the other is
//! known by its number.
//!
//! # The extension
//!
//! A Push extension of the wire, id `0x0b` with a `Z64` body: the id is one no network message of
//! zenoh states, and next to the hop limit wz puts on the same chain
//! ([`crate::push_routing_context::HOPLIMIT_EXT_ID`]). It is not mandatory, so a node that does not
//! know it passes it over and tells its program both copies, as it does of a Push with no number.
//!
//! # What a repeat is
//!
//! The numbers are kept for one link and live as long as it does: a node that comes again comes on
//! another link, whose numbers are its own. A number is a repeat only where it is among the
//! [`KEPT`] up to the newest one told, and marked there. Whatever else is told: a copy lost on one
//! way is told by the other, and a way more than [`KEPT`] numbers behind the other has its copies
//! told again rather than passed over. A session's first number is drawn, so the numbers of a node
//! that opened anew, heard beside a link its last life left standing, are none of those marked.
//!
//! A number told behind a newer one forgets the newer ones ([`ToldNumbers::tell`]), so the copies
//! of those still to come are told once more. So is the copy of a number told while a callback of
//! the other way's ran on another thread ([`WayNumbers::begun`]): that callback, of an older
//! number, may return after it, and the copy comes behind it on its own way. A program that keeps
//! the last value of a key is thus left with the newest, as it is where both copies of every number
//! are told.

use core::cell::Cell;
use core::num::NonZeroU16;

use wz_heap::Block;

use crate::ext_nodeid::EXT_ENC_Z64;

/// The extension's header, with no other extension after it on its chain.
pub const WAY_NUMBER_EXT_HEADER: u8 = 0x0b | EXT_ENC_Z64;

/// The bytes the extension adds to a Push at most: its header and the longest a number is written.
pub const WAY_NUMBER_MOST_BYTES: usize = 6;

/// How many numbers, up to the newest told, a repeat is known among.
pub const KEPT: u32 = u64::BITS;

/// The numbers of a node's Pushes told to the session's program, whichever way each came: which of
/// the [`KEPT`] up to the newest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToldNumbers {
    /// One bit a number back from `newest`, whose own is the lowest: none before the first is told.
    told: u64,
    newest: u32,
}

impl ToldNumbers {
    /// Nothing told.
    pub const NONE: Self = Self { told: 0, newest: 0 };

    /// The marks as they stand with `number` for the newest: the older ones moved on by as many
    /// numbers as it is ahead, or the newer ones forgotten where it is behind. The numbers go
    /// round, so one is ahead of another where it is less than half the way round from it.
    fn up_to(self, number: u32) -> u64 {
        let ahead = number.wrapping_sub(self.newest);
        if ahead.cast_signed() > 0 {
            self.told.checked_shl(ahead)
        } else {
            self.told.checked_shr(self.newest.wrapping_sub(number))
        }
        .unwrap_or(0)
    }

    /// Whether `number` is among those told.
    pub fn holds(self, number: u32) -> bool {
        self.up_to(number) & 1 != 0
    }

    /// `number` was told: it is the newest from here on where it was not told before, and the
    /// numbers past it told no more.
    pub fn tell(&mut self, number: u32) {
        let told = self.up_to(number);
        if told & 1 == 0 {
            *self = Self {
                told: told | 1,
                newest: number,
            };
        }
    }

    /// The newest is told no more: its other copy is told as it comes.
    fn forget_newest(&mut self) {
        self.told &= !1;
    }
}

/// The numbers of one link's peer the program was handed.
#[derive(Clone, Copy)]
struct LinkWays {
    told: ToldNumbers,
    /// What the subscribers' rows were written under when the first of them was handed
    /// (`SessionTables::rows_written`).
    rows: u32,
    /// The place of the group that is the link's other way, one added, once one is.
    group: Option<NonZeroU16>,
    /// How many calls of what came on the link run ([`WayNumbers::begun`]).
    calls: u8,
}

impl LinkWays {
    const NEW: Self = Self {
        told: ToldNumbers::NONE,
        rows: 0,
        group: None,
        calls: 0,
    };

    /// Whether `number` was handed to the rows as they stand (`rows`), and handed from here on; one
    /// that was not, told `beside` a call of the link's other way, only by the way it came.
    fn tell(&mut self, number: u32, rows: u32, beside: bool) -> bool {
        if self.rows != rows {
            self.told = ToldNumbers::NONE;
            self.rows = rows;
        }
        let told = self.told.holds(number);
        self.told.tell(number);
        if beside && !told {
            self.told.forget_newest();
        }
        told
    }
}

/// The bit of [`WayNumbers::groups`] of the group at place `group`: `None` for one past them.
fn group_bit(group: usize) -> Option<u32> {
    1u32.checked_shl(u32::try_from(group).ok()?)
}

/// What a session of links and of groups whose policy is on keeps: the next number it gives, and of
/// each link the numbers of its peer's the program was handed, by the place of the link's face.
///
/// A group is one of a link's two ways once a member that is the link's peer is heard with a number
/// there: the first such group while the link stands. Of a second group both nodes are in, each copy
/// is handed on, as with no number.
pub struct WayNumbers {
    next: Cell<u32>,
    /// The groups a call of what came through runs ([`Self::begun`]), a bit each by its place. A
    /// group whose place has none is taken for one that always runs a call.
    groups: u32,
    links: Block<[LinkWays]>,
}

/// The most it takes, beside as much again for each place, and the handle of a session that keeps
/// none. A place takes less where a `u64` is aligned on four bytes.
const _: () = {
    assert!(size_of::<LinkWays>() <= 24);
    assert!(size_of::<WayNumbers>() <= 24);
    assert!(size_of::<Option<Block<WayNumbers>>>() == size_of::<usize>());
};

impl WayNumbers {
    /// Those of a session of `places` places of faces, which gives `first` first: one drawn, so a
    /// node that comes again beside a link of its life before gives none of those the link's peer was
    /// handed. `None` where no block is given.
    pub fn of(places: usize, first: u32) -> Option<Block<Self>> {
        let links = Block::try_from_fn(places, |_| LinkWays::NEW)?;
        let next = Cell::new(first);
        let groups = 0;
        Block::try_new(Self {
            next,
            groups,
            links,
        })
        .ok()
    }

    /// How many places of faces it keeps numbers for.
    pub fn places(&self) -> usize {
        self.links.len()
    }

    /// The number of the next message sent both ways.
    pub fn number(&self) -> u32 {
        let number = self.next.get();
        self.next.set(number.wrapping_add(1));
        number
    }

    /// The link at place `at` came up: nothing its peer says was handed. A call of the link before
    /// it that runs still ends as one of this place's ([`Self::ended`]).
    pub fn link_up(&mut self, at: usize) {
        if let Some(link) = self.links.get_mut(at) {
            *link = LinkWays {
                calls: link.calls,
                ..LinkWays::NEW
            };
        }
    }

    /// The rows are called with what came on the face at place `at`, a group's where `in_group`,
    /// from here until [`Self::ended`]: what a session read by several threads says of each number
    /// [`Self::on_link`] or [`Self::in_group`] knew no other copy of, under the hold that asked it.
    pub fn begun(&mut self, at: usize, in_group: bool) {
        if in_group {
            // One thread at a time reads a group, so it runs one call.
            self.groups |= group_bit(at).unwrap_or(0);
        } else if let Some(link) = self.links.get_mut(at) {
            link.calls = link.calls.saturating_add(1);
        }
    }

    /// The call [`Self::begun`] said ran returned.
    pub fn ended(&mut self, at: usize, in_group: bool) {
        if in_group {
            self.groups &= !group_bit(at).unwrap_or(0);
        } else if let Some(link) = self.links.get_mut(at) {
            link.calls = link.calls.saturating_sub(1);
        }
    }

    /// The message numbered `number` came on the link at place `at` as the subscribers' rows stand at
    /// `rows`: the place of the group its copy was handed from, `None` where none was. Handed from
    /// here on.
    pub fn on_link(&mut self, at: usize, number: u32, rows: u32) -> Option<usize> {
        let link = self.links.get_mut(at)?;
        let beside = match link.group {
            Some(group) => {
                let bit = group_bit(group.get().saturating_sub(1).into());
                bit.is_none_or(|bit| self.groups & bit != 0)
            }
            // Which group is the other way is not known yet: any may be.
            None => self.groups != 0,
        };
        let told = link.tell(number, rows, beside);
        let group = link.group.filter(|_| told)?.get();
        Some(group.saturating_sub(1).into())
    }

    /// [`Self::on_link`] of a message a member of the group at place `group` said: the place of the
    /// link its copy was handed from. `is_member` says whether the peer of the link at a place is
    /// the member.
    pub fn in_group(
        &mut self,
        group: usize,
        number: u32,
        rows: u32,
        is_member: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let group = NonZeroU16::MIN.checked_add(u16::try_from(group).ok()?)?;
        let mut told = None;
        for (at, link) in self.links.iter_mut().enumerate() {
            if link.group.is_some_and(|other| other != group) || !is_member(at) {
                continue;
            }
            link.group = Some(group);
            let beside = link.calls != 0;
            if link.tell(number, rows, beside) {
                told = told.or(Some(at));
            }
        }
        told
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy is known by the way the other came on, either first, until the link comes up anew or
    /// a row is written. The CONTROL is each first copy. Turned red by a link's record kept past
    /// either.
    #[test]
    fn a_copy_is_known_until_the_link_or_the_rows_change() {
        let mut ways = WayNumbers::of(3, 0).expect("a block");
        let peer = |at| at == 1;
        assert_eq!(
            ways.in_group(2, 5, 9, peer),
            None,
            "CONTROL: the first copy"
        );
        assert_eq!(ways.on_link(1, 5, 9), Some(2));
        assert_eq!(ways.on_link(1, 6, 9), None, "CONTROL: the first copy");
        assert_eq!(ways.in_group(2, 6, 9, peer), Some(1));
        assert_eq!(ways.in_group(2, 6, 10, peer), None, "a row was written");
        assert_eq!(ways.on_link(1, 6, 10), Some(2));
        ways.link_up(1);
        assert_eq!(ways.on_link(1, 6, 10), None, "another link");
    }

    /// A number told while a call of the other way's runs is told again by its other copy, from
    /// either way, and known from then on; the number that call is of is known all along. A call
    /// told behind a newer one has the newer told again too. The CONTROL is the same number told
    /// once the call returned. Turned red by a number kept as told beside the other way's call, in
    /// either direction.
    #[test]
    fn a_number_told_beside_the_other_ways_call_is_told_again() {
        let peer = |at| at == 1;
        // What came on the link, and in the group at place 2, known by its other copy or not.
        type Hears = fn(&mut WayNumbers, u32) -> bool;
        let on_link: Hears = |ways, number| ways.on_link(1, number, 0).is_some();
        let in_group: Hears = |ways, number| ways.in_group(2, number, 0, |at| at == 1).is_some();
        for (first, (at, group), other) in [
            (on_link, (1, false), in_group),
            (in_group, (2, true), on_link),
        ] {
            let mut ways = WayNumbers::of(3, 0).expect("a block");
            // The link and the group are known for one another's other way.
            let _ = ways.in_group(2, 0, 0, peer);
            assert!(!first(&mut ways, 1), "the first copy");
            ways.begun(at, group);
            assert!(other(&mut ways, 1), "the number the call is of");
            assert!(!other(&mut ways, 2), "the next, told beside the call");
            ways.ended(at, group);
            assert!(!first(&mut ways, 2), "its copy, told behind the call");
            assert!(other(&mut ways, 2), "known from here on");
            assert!(!first(&mut ways, 3), "CONTROL: told with no call running");
            assert!(other(&mut ways, 3), "CONTROL: its copy known");
        }
    }

    /// Before a link's group is known a call of any group's is one of its other way's, and a link
    /// that comes up again keeps the calls that run of the one before it. Turned red by a link that
    /// comes up beside a call and takes its numbers for told.
    #[test]
    fn a_link_that_comes_up_beside_a_call_counts_it() {
        let mut ways = WayNumbers::of(3, 0).expect("a block");
        ways.begun(2, true);
        assert_eq!(ways.on_link(1, 1, 0), None);
        assert_eq!(ways.in_group(2, 1, 0, |at| at == 1), None, "told again");
        ways.ended(2, true);
        ways.begun(1, false);
        ways.link_up(1);
        assert_eq!(ways.in_group(2, 2, 0, |at| at == 1), None);
        assert_eq!(ways.on_link(1, 2, 0), None, "told again");
        ways.ended(1, false);
        assert_eq!(ways.on_link(1, 3, 0), None);
        assert_eq!(ways.in_group(2, 3, 0, |at| at == 1), Some(1), "CONTROL");
    }

    /// Of two groups a link's peer is in, the first it is heard in is the link's other way: what
    /// the second brings is told. A member with no link has nothing known of it, and a place past
    /// the session's none. Turned red by a second group paired beside the first.
    #[test]
    fn a_link_has_one_group_for_its_other_way() {
        let mut ways = WayNumbers::of(4, 0).expect("a block");
        let peer = |at| at == 0;
        assert_eq!(ways.on_link(0, 1, 0), None);
        assert_eq!(ways.in_group(2, 1, 0, peer), Some(0));
        assert_eq!(ways.in_group(3, 1, 0, peer), None, "the second group");
        assert_eq!(ways.on_link(0, 1, 0), Some(2), "still the first");
        for _ in 0..2 {
            assert_eq!(ways.in_group(2, 8, 0, |_| false), None, "no link");
            assert_eq!(ways.on_link(4, 8, 0), None, "no such place");
        }
    }

    /// The numbers given go on by one from the first, past the last to zero. Turned red by a number
    /// given twice, or one that stops.
    #[test]
    fn the_numbers_given_go_round() {
        let ways = WayNumbers::of(1, u32::MAX).expect("a block");
        assert_eq!([(); 3].map(|()| ways.number()), [u32::MAX, 0, 1]);
        assert_eq!(ways.places(), 1);
    }

    /// A copy numbered `number` heard, and told where it was not before: whether it was.
    fn hear(told: &mut ToldNumbers, number: u32) -> bool {
        let first = !told.holds(number);
        if first {
            told.tell(number);
        }
        first
    }

    /// Which of `numbers` are told, heard one after another from nothing.
    fn told(numbers: &[u32]) -> std::vec::Vec<bool> {
        let mut heard = ToldNumbers::NONE;
        numbers
            .iter()
            .map(|number| hear(&mut heard, *number))
            .collect()
    }

    /// A number told again changes nothing, as two copies in the program's hands at once are both
    /// told. Turned red by the newer numbers forgotten behind one that was told already.
    #[test]
    fn a_number_told_again_changes_nothing() {
        let mut told = ToldNumbers::NONE;
        (4..8).for_each(|number| told.tell(number));
        let before = told;
        told.tell(5);
        assert_eq!(told, before);
        assert!((4..8).all(|number| told.holds(number)) && !told.holds(3) && !told.holds(8));
    }

    /// Two ways that say the same numbers in turn, either first, have each told once, the number
    /// zero as any other. Turned red by a first number zero read as heard before.
    #[test]
    fn a_number_said_on_both_ways_is_told_once() {
        assert_eq!(
            told(&[0, 0, 1, 1, 2, 2]),
            [true, false, true, false, true, false]
        );
        assert_eq!(
            told(&[7, 8, 9, 7, 8, 9]),
            [true, true, true, false, false, false]
        );
    }

    /// A number one way lost is told by the other, and the newer ones told before it are told once
    /// more behind it, so the last number told is the newest. Turned red by a number passed over
    /// for being behind the newest, and by newer ones kept past it
    /// (`ToldNumbers::tell`).
    #[test]
    fn a_number_one_way_lost_is_told_by_the_other_and_the_newest_last() {
        // One way says 1 and 3, the other 1, 2 and 3 behind it.
        assert_eq!(told(&[1, 3, 1, 2, 3]), [true, true, false, true, true]);
    }

    /// The numbers go round: the one after the last is ahead of it, and the ways' copies on both
    /// sides of the turn are told once each. Turned red by a compare that does not go round.
    #[test]
    fn the_numbers_go_round() {
        assert_eq!(
            told(&[
                u32::MAX - 1,
                u32::MAX,
                0,
                1,
                u32::MAX - 1,
                u32::MAX,
                0,
                1,
                2
            ]),
            [true, true, true, true, false, false, false, false, true]
        );
    }

    /// A way as many numbers behind as are kept is known at the last of them and told at the one
    /// before it, and from there on every number it says is told: none is lost for being far
    /// behind. Turned red by a window one longer or shorter, and by a far number passed over.
    #[test]
    fn a_way_further_behind_than_the_kept_numbers_is_told_again() {
        let ahead: std::vec::Vec<u32> = (0..=KEPT).collect();
        let mut near = ToldNumbers::NONE;
        assert!(ahead.iter().all(|number| hear(&mut near, *number)));
        assert!(!hear(&mut near, 1), "the last number kept");
        let mut far = ToldNumbers::NONE;
        assert!(ahead.iter().all(|number| hear(&mut far, *number)));
        assert!(
            (0..=KEPT).all(|number| hear(&mut far, number)),
            "every one told again"
        );
    }

    /// Whatever two ways lose and however they interleave, each number either says is told, and no
    /// number older than the last copy said is told last, over every interleaving of four numbers of
    /// which each way says any. Turned red by either rule of `ToldNumbers::tell` left out.
    #[test]
    fn no_number_said_is_lost_and_none_older_than_the_last_said_is_told_last() {
        fn walk(heard: ToldNumbers, ways: [&[u32]; 2], told: &mut std::vec::Vec<u32>) {
            for at in 0..ways.len() {
                let Some((number, left)) = ways[at].split_first() else {
                    continue;
                };
                let mut heard = heard;
                let first = hear(&mut heard, *number);
                let before = told.len();
                if first {
                    told.push(*number);
                }
                assert!(told.contains(number), "{number} was said and is told");
                assert!(told.last() >= Some(number), "{told:?} behind {number}");
                let mut rest = ways;
                rest[at] = left;
                walk(heard, rest, told);
                told.truncate(before);
            }
        }
        let said = |mask: u32| -> std::vec::Vec<u32> {
            (0..4).filter(|bit| mask & (1 << bit) != 0).collect()
        };
        for link in 0..16 {
            for group in 0..16 {
                let (link, group) = (said(link), said(group));
                walk(
                    ToldNumbers::NONE,
                    [&link, &group],
                    &mut std::vec::Vec::new(),
                );
            }
        }
    }
}
