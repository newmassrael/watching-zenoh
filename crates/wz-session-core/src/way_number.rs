// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The number a put or a delete carries where its session sends it both on a link and to a group
//! (policy `group-link-duplicates = drop`), and what a session that hears a node both ways keeps of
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
//! of those still to come are told once more: a program that keeps the last value of a key is left
//! with the newest, as it is where both copies of every number are told.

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
}

#[cfg(test)]
mod tests {
    use super::*;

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
