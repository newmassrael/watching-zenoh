// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The legs of a pending get: a column of the get's row ([`OwedLegs`]) naming the faces that owe it
//! a Final, by their place in the engine's face table.
//!
//! What a get is (the key its replies must intersect, its consolidation, its deadline, its
//! callback, how many of its legs still owe a Final) is its row's, and so are its legs: no leg is
//! held anywhere but in its get's row, so nothing outlives the row and a get's end, its cancel and
//! its sweep have no leg to forget. A face's answer finds the get by the id it carries and ends a
//! leg while that face's bit is set. How a face reads its peer's Responses (its key gate and shared
//! memory) is the face's, not a leg's ([`crate::reply::ReplyReceive`]).

use crate::bounded::{rows_of, rows_of_mut};

/// The faces a pending get's legs are owed a Final by, a column of the get's row
/// (`crate::session_tables::PendingGetRow`): a bit for each place of the session's face table,
/// `WORDS` words of them, its caller naming the session's own queryables by one place more; and,
/// for each group the get was asked of, at most `GROUPS` of them, the Finals its members still owe,
/// counted when it was asked. A face's answer is found by the get's row, which its id names, and
/// ends a leg while that face's bit is set: no leg is held anywhere but in its get's row, so
/// nothing outlives the row.
///
/// A group is a face with a place of its own, so its count is kept by that place: a member's Final
/// takes one from its group's count, the bit clearing at the last, and a group's loss ends its
/// count alone. A place past the words, or a group past `GROUPS`, is never owed, and a leg asked
/// there is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// Every walk of the words and the groups reads their count as data (`bounded::rows_of`), so a get's legs
// are one body whatever the width of the engine's face table: a capacity is data, not code.
pub struct OwedLegs<const WORDS: usize, const GROUPS: usize> {
    owed: [u64; WORDS],
    groups: [GroupFinals; GROUPS],
}

/// The Finals the members of the group at `place` still owe a get: none for an entry no group
/// holds, so zero bytes are a column that owes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct GroupFinals {
    place: u16,
    finals: u16,
}

impl<const WORDS: usize, const GROUPS: usize> Default for OwedLegs<WORDS, GROUPS> {
    fn default() -> Self {
        Self::NONE
    }
}

/// The word of place `at` and its bit there.
pub(crate) fn owed_bit(at: usize) -> Option<(usize, u64)> {
    let word = at.checked_shr(u64::BITS.trailing_zeros())?;
    let shift = u32::try_from(at & (u64::BITS as usize).wrapping_sub(1)).ok()?;
    Some((word, 1u64.checked_shl(shift)?))
}

impl<const WORDS: usize, const GROUPS: usize> OwedLegs<WORDS, GROUPS> {
    /// No leg owed.
    pub const NONE: Self = Self {
        owed: [0; WORDS],
        groups: [GroupFinals {
            place: 0,
            finals: 0,
        }; GROUPS],
    };

    /// Set the bit of place `at`: whether it was clear and could be set.
    fn set(&mut self, at: usize) -> bool {
        set_bit(rows_of_mut(&mut self.owed), at)
    }

    /// Clear the bit of place `at`: whether it was set.
    fn clear(&mut self, at: usize) -> bool {
        clear_bit(rows_of_mut(&mut self.owed), at)
    }

    /// The count of the group at place `at`, while it owes Finals.
    fn group_at(&mut self, at: usize) -> Option<&mut GroupFinals> {
        let place = u16::try_from(at).ok()?;
        rows_of_mut(&mut self.groups)
            .iter_mut()
            .find(|group| group.finals > 0 && group.place == place)
    }
}

/// Set the bit of place `at` in `owed`: whether it was clear and has a word there.
pub(crate) fn set_bit(owed: &mut [u64], at: usize) -> bool {
    match owed_bit(at).and_then(|(word, bit)| Some((owed.get_mut(word)?, bit))) {
        Some((word, bit)) if *word & bit == 0 => {
            *word |= bit;
            true
        }
        _ => false,
    }
}

/// The first place from `from` on whose bit `owed` sets, `None` past its words.
pub(crate) fn first_bit_from(owed: &[u64], from: usize) -> Option<usize> {
    let (mut word, bit) = owed_bit(from)?;
    // The bits of the first word from `from`'s on, every bit of each word after it.
    let mut from_bit = !bit.wrapping_sub(1);
    while let Some(held) = owed.get(word) {
        let left = held & from_bit;
        if left != 0 {
            return word
                .checked_mul(u64::BITS as usize)?
                .checked_add(left.trailing_zeros() as usize);
        }
        word = word.checked_add(1)?;
        from_bit = u64::MAX;
    }
    None
}

/// Clear the bit of place `at` in `owed`: whether it was set.
pub(crate) fn clear_bit(owed: &mut [u64], at: usize) -> bool {
    match owed_bit(at).and_then(|(word, bit)| Some((owed.get_mut(word)?, bit))) {
        Some((word, bit)) if *word & bit != 0 => {
            *word &= !bit;
            true
        }
        _ => false,
    }
}

/// The column of a pending get's row that names the faces its legs are owed a Final by: what the
/// session's tables ask of it, whatever the width of the engine's face table ([`OwedLegs`]).
pub trait LegColumn: Copy + Default + core::fmt::Debug {
    /// Whether the face at place `at` owes the get a Final.
    fn owes(&self, at: usize) -> bool;

    /// Whether no face owes the get anything.
    fn is_empty(&self) -> bool;

    /// The first place from `from` on whose face owes the get a Final, `None` past the last: a
    /// walk of the places that owe, which reads the column's words and none of its width.
    fn next_owed(&self, from: usize) -> Option<usize>;

    /// The Finals the members of the group at place `at` still owe the get, `0` for a place that
    /// is no group's the get was asked of.
    fn group_finals(&self, at: usize) -> u16;

    /// The Finals a leg asked of the face at place `at` owes the get, `leg` saying what it
    /// owes: `None` for a face asked already, a place past the column, a group of no member, or a
    /// group past the column's count of groups. Nothing is changed on `None`.
    fn owe(&mut self, at: usize, leg: LegOwes) -> Option<u16>;

    /// A Final came from the face at place `at`: whether it ends one of the get's legs. A link's
    /// clears its bit; a group member's takes one from its group's count, the bit clearing at the
    /// last. A face that owes nothing ends none.
    fn answer(&mut self, at: usize) -> bool;

    /// The face at place `at` owes the get nothing from now on: its leg was not sent, or the face
    /// was lost or left. The legs it still owed: a link's one, a group's remaining count, none for
    /// a face that owed nothing.
    fn take(&mut self, at: usize) -> u16;
}

impl<const WORDS: usize, const GROUPS: usize> LegColumn for OwedLegs<WORDS, GROUPS> {
    fn owes(&self, at: usize) -> bool {
        let owed = rows_of(&self.owed);
        owed_bit(at).is_some_and(|(word, bit)| owed.get(word).is_some_and(|held| held & bit != 0))
    }

    fn is_empty(&self) -> bool {
        rows_of(&self.owed).iter().all(|word| *word == 0)
    }

    fn next_owed(&self, from: usize) -> Option<usize> {
        first_bit_from(rows_of(&self.owed), from)
    }

    fn group_finals(&self, at: usize) -> u16 {
        u16::try_from(at).map_or(0, |place| {
            rows_of(&self.groups)
                .iter()
                .find(|group| group.finals > 0 && group.place == place)
                .map_or(0, |group| group.finals)
        })
    }

    fn owe(&mut self, at: usize, leg: LegOwes) -> Option<u16> {
        match leg {
            LegOwes::Final => self.set(at).then_some(1),
            LegOwes::Members(0) => None,
            LegOwes::Members(members) => {
                let place = u16::try_from(at).ok()?;
                if self.owes(at) {
                    return None;
                }
                let free = rows_of(&self.groups)
                    .iter()
                    .position(|group| group.finals == 0)?;
                if !self.set(at) {
                    return None;
                }
                let group = rows_of_mut(&mut self.groups).get_mut(free)?;
                *group = GroupFinals {
                    place,
                    finals: members,
                };
                Some(members)
            }
        }
    }

    fn answer(&mut self, at: usize) -> bool {
        if !self.owes(at) {
            return false;
        }
        let last = match self.group_at(at) {
            Some(group) => {
                group.finals = group.finals.saturating_sub(1);
                group.finals == 0
            }
            None => true,
        };
        if last {
            self.clear(at);
        }
        true
    }

    fn take(&mut self, at: usize) -> u16 {
        if !self.clear(at) {
            return 0;
        }
        match self.group_at(at) {
            Some(group) => core::mem::take(&mut group.finals),
            None => 1,
        }
    }
}

/// What came of each leg one issue of a get decided: for each outcome ([`LegOutcome`]) a mark at
/// each place of the engine's face table, `WORDS` words of them. The issue reads it after its writes
/// to take back each leg no link took. One record, so the walks of its marks are one body whatever
/// outcome they read; the marks owe nothing and count no group, which the get's row
/// ([`OwedLegs`]) does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegOutcomes<const WORDS: usize> {
    marks: [[u64; WORDS]; LEG_OUTCOMES],
}

/// What came of one leg an issue of a get decided ([`LegOutcomes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegOutcome {
    /// A link's leg, owed in the get's row in the issue's first hold and planned or sent there.
    Planned,
    /// Its link took the request: sent it, or its egress gate refused it and it is answered.
    Took,
    /// Its link ended under the send, where the session passes such a link over: no refusal of
    /// its is the get's.
    Ended,
    /// Its link's egress gate refused the request: answered at once, as a Final that came.
    Answered,
    /// A group's leg, owed in the issue's first hold and written in a hold of its own.
    Group,
    /// A leg owed in the issue's first hold that no write delivered: taken back after the writes.
    Untaken,
}

/// The count of [`LegOutcome`]'s variants: the rows of a [`LegOutcomes`].
const LEG_OUTCOMES: usize = 6;

impl<const WORDS: usize> LegOutcomes<WORDS> {
    /// No outcome marked.
    pub const NONE: Self = Self {
        marks: [[0; WORDS]; LEG_OUTCOMES],
    };

    /// Mark `outcome` at place `at`: whether it was not marked and has a word there.
    #[inline]
    pub fn note(&mut self, outcome: LegOutcome, at: usize) -> bool {
        self.marks
            .get_mut(outcome as usize)
            .is_some_and(|words| set_bit(rows_of_mut(words), at))
    }

    /// Clear `outcome` at place `at`: whether it was marked.
    #[inline]
    pub fn take(&mut self, outcome: LegOutcome, at: usize) -> bool {
        self.marks
            .get_mut(outcome as usize)
            .is_some_and(|words| clear_bit(rows_of_mut(words), at))
    }

    /// Whether `outcome` is marked at place `at`.
    #[inline]
    pub fn has(&self, outcome: LegOutcome, at: usize) -> bool {
        self.marks.get(outcome as usize).is_some_and(|words| {
            owed_bit(at).is_some_and(|(word, bit)| {
                rows_of(words).get(word).is_some_and(|held| held & bit != 0)
            })
        })
    }

    /// Whether `outcome` is marked at no place.
    #[inline]
    pub fn is_empty(&self, outcome: LegOutcome) -> bool {
        self.marks
            .get(outcome as usize)
            .is_none_or(|words| rows_of(words).iter().all(|word| *word == 0))
    }

    /// Clear `outcome` at every place.
    #[inline]
    pub fn clear(&mut self, outcome: LegOutcome) {
        if let Some(words) = self.marks.get_mut(outcome as usize) {
            *words = [0; WORDS];
        }
    }

    /// The first place from `from` on where `outcome` is marked, `None` past the last.
    // Out of line: the issue walks four of its outcomes, and a walk inlined at each read is the
    // copy of the loop this record is there to keep once.
    #[inline(never)]
    pub fn next(&self, outcome: LegOutcome, from: usize) -> Option<usize> {
        first_bit_from(rows_of(self.marks.get(outcome as usize)?), from)
    }
}

/// What one leg of a get owes it: a link's or the session's own queryables' one Final, or one of
/// each of a group's members counted when the get is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegOwes {
    /// One Final.
    Final,
    /// A Final from each of this many members.
    Members(u16),
}

#[cfg(test)]
mod tests;
