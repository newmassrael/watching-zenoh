// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The legs of a pending get: a column of the get's row, either the count of the Finals it is still
//! owed ([`FinalCount`], zenoh-pico's), or the faces that owe them, by their place in the engine's
//! face table ([`OwedLegs`], the wider column, where a face's loss ends its own legs).
//!
//! What a get is (the key its replies must intersect, its consolidation, its deadline, its
//! callback, how many of its legs still owe a Final) is its row's, and so are its legs: no leg is
//! held anywhere but in its get's row, so nothing outlives the row and a get's end, its cancel and
//! its sweep have no leg to forget. A face's answer finds the get by the id it carries and ends a
//! leg while that face's bit is set. How a face reads its peer's Responses (the receive side of
//! shared memory) is the face's, not a leg's ([`crate::reply::ReplyReceive`]); which keys a reply may
//! be on is the tables', once for the session ([`crate::session_tables::SessionTables::set_key_gate`]).

use crate::bounded::{rows_of, rows_of_mut};

/// The faces a pending get's legs are owed a Final by, a column of the get's row
/// (`crate::session_tables::GetRow`): a bit for each place of the session's face table,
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
    /// The first place from `from` on whose face owes the get a Final, `None` past the last: a
    /// walk of the places that owe, which reads the column's words and none of its width.
    pub fn next_owed(&self, from: usize) -> Option<usize> {
        first_bit_from(rows_of(&self.owed), from)
    }

    /// How many places' faces owe the get a Final.
    pub fn places_owing(&self) -> usize {
        rows_of(&self.owed)
            .iter()
            .map(|word| word.count_ones() as usize)
            .fold(0, usize::saturating_add)
    }

    /// The links' legs of the column whose places `other` does not owe at: what a get's issue
    /// takes back of the legs it planned once `other` names those their links took.
    pub fn less(&self, other: &Self) -> Self {
        let mut left = *self;
        for (word, taken) in rows_of_mut(&mut left.owed)
            .iter_mut()
            .zip(rows_of(&other.owed))
        {
            *word &= !taken;
        }
        left
    }

    /// The Finals the members of the group at place `at` still owe the get, `0` for a place that
    /// is no group's the get was asked of.
    pub fn group_finals(&self, at: usize) -> u16 {
        u16::try_from(at).map_or(0, |place| {
            rows_of(&self.groups)
                .iter()
                .find(|group| group.finals > 0 && group.place == place)
                .map_or(0, |group| group.finals)
        })
    }

    /// The words of the column's places, a bit for each place owing.
    pub fn words(&self) -> &[u64] {
        rows_of(&self.owed)
    }

    /// Whether the column names more than one place ([`several`]).
    #[inline(always)]
    pub fn names_several(&self) -> bool {
        several(rows_of(&self.owed))
    }

    /// Narrow the links' legs of the column to those `asks` keeps ([`narrowed`]).
    pub fn narrow(&mut self, first: bool, asks: impl FnMut(usize) -> bool) -> bool {
        narrowed(rows_of_mut(&mut self.owed), first, asks)
    }
}

/// What one face's send of a get's request noted in an issue's [`LegNotes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegNote {
    /// Its link has not taken the request: it had no room for it so far, refused it, or was not
    /// asked.
    Lost,
    /// Beside [`Self::Lost`], its link ended under the send, which the session passes over, or
    /// carries no such request; without it, its link took the request and its egress gate refused
    /// it, the leg answered at once. Neither is a refusal of the get's.
    Gone,
    /// Its link took nothing as a stream whose end its write found: the leg alone ends, and the
    /// link is left to its receive, which reads what the peer sent before its end.
    Left,
}

/// What became of a get's request at each face one issue sent it to: a plane of bits for each
/// [`LegNote`], a bit for each place of the engine's face table, `WORDS` words of them. A leg whose
/// link took the request and answered nothing of it is noted nowhere, so an issue every link took
/// writes none of this and folds none of it ([`Self::any`]). A fact of
/// the issue alone, apart from what the get owes ([`OwedLegs`], its row's column), into which it
/// is folded once, in the hold after the write ([`Self::given_back`]). zenoh-pico keeps nothing of
/// the kind: its query goes out in one send to its one transport, refused whole on its error
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(ret, _z_unregister_pending_query(zn, qid));`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegNotes<const WORDS: usize> {
    /// Whether a face was noted, one whose link took the request since among them.
    any: bool,
    lost: [u64; WORDS],
    gone: [u64; WORDS],
    left: [u64; WORDS],
}

impl<const WORDS: usize> LegNotes<WORDS> {
    /// No face noted.
    pub const NONE: Self = Self {
        any: false,
        lost: [0; WORDS],
        gone: [0; WORDS],
        left: [0; WORDS],
    };

    /// The plane of `note`.
    fn plane(&self, note: LegNote) -> &[u64; WORDS] {
        match note {
            LegNote::Lost => &self.lost,
            LegNote::Gone => &self.gone,
            LegNote::Left => &self.left,
        }
    }

    /// Note `note` of the face at place `at`; a place past the table's is noted nowhere.
    pub fn note(&mut self, note: LegNote, at: usize) {
        self.any = true;
        let plane = match note {
            LegNote::Lost => &mut self.lost,
            LegNote::Gone => &mut self.gone,
            LegNote::Left => &mut self.left,
        };
        let _ = set_bit(rows_of_mut(plane), at);
    }

    /// Whether any face was noted: where none was, every link the issue sent to took its leg.
    pub const fn any(&self) -> bool {
        self.any
    }

    /// The notes of an issue about to ask the faces whose bits `links` sets one by one:
    /// [`LegNote::Lost`] of each, until its link takes the request ([`Self::took`]).
    pub fn lost(links: &[u64]) -> Self {
        let mut notes = Self::NONE;
        for (lost, links) in rows_of_mut(&mut notes.lost).iter_mut().zip(links) {
            notes.any |= *links != 0;
            *lost = *links;
        }
        notes
    }

    /// The link of the face at place `at` took the request, whatever an earlier try of it noted.
    pub fn took(&mut self, at: usize) {
        let _ = clear_bit(rows_of_mut(&mut self.lost), at);
    }

    /// Whether the face at place `at` was noted `note`.
    pub fn has(&self, note: LegNote, at: usize) -> bool {
        owed_bit(at).is_some_and(|(word, bit)| {
            rows_of(self.plane(note))
                .get(word)
                .is_some_and(|plane| plane & bit != 0)
        })
    }

    /// The places noted `note`, as the links' legs of a get.
    fn legs(&self, note: LegNote) -> OwedLegs<WORDS, 0> {
        let mut legs = OwedLegs::NONE;
        legs.owed = *self.plane(note);
        legs
    }

    /// Of `planned`, the legs whose link took the request: those the issue went out on.
    pub fn taken(&self, planned: &OwedLegs<WORDS, 0>) -> OwedLegs<WORDS, 0> {
        planned.less(&self.legs(LegNote::Lost))
    }

    /// The places of the faces no refusal is the get's of: passed over, or answered at once.
    pub fn passed(&self) -> OwedLegs<WORDS, 0> {
        self.legs(LegNote::Gone)
    }

    /// Whether the face at place `at` was passed over: its link took nothing and ended under the
    /// send, or carries no such request.
    pub fn ended(&self, at: usize) -> bool {
        self.has(LegNote::Gone, at) && self.has(LegNote::Lost, at)
    }

    /// The fold of the issue's notes into what the get owes: of `planned`, the legs its row gives
    /// back once the write is over, each whose link did not take the request and each whose link's
    /// gate answered it at once. The rest it owes a Final of.
    pub fn given_back(&self, planned: &OwedLegs<WORDS, 0>) -> OwedLegs<WORDS, 0> {
        planned.less(&self.taken(planned).less(&self.passed()))
    }
}

/// Whether `words` name more than one place: read off the one word most tables have, as every
/// query of a session with one link reads it.
#[inline(always)]
pub(crate) fn several(words: &[u64]) -> bool {
    match words {
        [word] => word & word.wrapping_sub(1) != 0,
        _ => first_bit_from(words, 0)
            .is_some_and(|at| first_bit_from(words, at.wrapping_add(1)).is_some()),
    }
}

/// Narrow the places `words` names, in place and in their order, by `asks`: to every place it
/// answers `true` of, or, where `first`, to the first such place alone and to none fewer where it
/// answers so of none. Whether one place was chosen so.
pub(crate) fn narrowed(
    words: &mut [u64],
    first: bool,
    mut asks: impl FnMut(usize) -> bool,
) -> bool {
    let mut from = 0;
    while let Some(at) = first_bit_from(words, from) {
        from = at.wrapping_add(1);
        if asks(at) == first {
            if first {
                words.fill(0);
                return set_bit(words, at);
            }
            let _ = clear_bit(words, at);
        }
    }
    false
}

/// Set the bit of place `at` in `owed`: whether it was clear and has a word there.
// Out of line, as are the step and the clear below: each is a body of tens of bytes, and every
// table of faces and of told rows sets, steps and clears through it, so a site keeps a call.
#[inline(never)]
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
#[inline(never)]
pub(crate) fn first_bit_from(owed: &[u64], from: usize) -> Option<usize> {
    // Every walk of the told rows and of the faces owed steps by this, so it reads no checked
    // arithmetic: a word's index times 64 is a place of a slice no larger than memory, and the
    // shift of the first word takes `from`'s low six bits alone, as `wrapping_shl` masks it.
    let mut word = from.wrapping_shr(u64::BITS.trailing_zeros());
    let mut left = owed.get(word)? & u64::MAX.wrapping_shl(from as u32);
    while left == 0 {
        word = word.wrapping_add(1);
        left = *owed.get(word)?;
    }
    Some(word.wrapping_shl(u64::BITS.trailing_zeros()) | left.trailing_zeros() as usize)
}

/// Clear the bit of place `at` in `owed`: whether it was set.
#[inline(never)]
pub(crate) fn clear_bit(owed: &mut [u64], at: usize) -> bool {
    match owed_bit(at).and_then(|(word, bit)| Some((owed.get_mut(word)?, bit))) {
        Some((word, bit)) if *word & bit != 0 => {
            *word &= !bit;
            true
        }
        _ => false,
    }
}

/// The column of a pending get's row that keeps what its legs still owe it: what the session's
/// tables ask of it, the count of its Finals ([`FinalCount`]) or the faces that owe them, whatever
/// the width of the engine's face table ([`OwedLegs`]).
pub trait LegColumn: Copy + Default + core::fmt::Debug {
    /// Whether a reply or a Final that came from the face at place `at` is one the get is owed:
    /// a count's while it owes any, the faces' while that face owes one.
    fn owes(&self, at: usize) -> bool;

    /// Whether no face owes the get anything.
    fn is_empty(&self) -> bool;

    /// The Finals a leg asked of the face at place `at` owes the get, `leg` saying what it
    /// owes: `None` for a face asked already, a place past the column, a group of no member, or a
    /// group past the column's count of groups. Nothing is changed on `None`.
    fn owe(&mut self, at: usize, leg: LegOwes) -> Option<u16>;

    /// A Final owed by each place whose bit `links` sets, as [`Self::owe`] owes a link's: what a
    /// get's issue owes in one write once it knows the faces it asks. A bit past the column owes
    /// nothing.
    fn owe_links(&mut self, links: &[u64]);

    /// The legs of the places whose bit `links` sets taken back, a link's one Final each, and by
    /// the faces' column what each place still owes, a group's whole count among it: the legs a
    /// get's issue sent to nobody, in one write. A count, which names no place, takes besides
    /// the `members` a group's leg among them owed past its first.
    fn take_links(&mut self, links: &[u64], members: u16);

    /// A Final came from the face at place `at`: whether it ends one of the get's legs. A link's
    /// clears its bit; a group member's takes one from its group's count, the bit clearing at the
    /// last. A face that owes nothing ends none. A count takes one, whichever face sent it.
    fn answer(&mut self, at: usize) -> bool;

    /// The face at place `at` owes the get nothing from now on: its leg was not sent, or the face
    /// was lost or left. The legs it still owed: a link's one, a group's remaining count, none for
    /// a face that owed nothing. A count names no face, so it takes nothing.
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

    fn owe_links(&mut self, links: &[u64]) {
        for (word, owed) in rows_of_mut(&mut self.owed).iter_mut().zip(links) {
            *word |= owed;
        }
    }

    // The face's own bit names what it owed, a group's whole count with it.
    fn take_links(&mut self, links: &[u64], _: u16) {
        let mut from = 0;
        while let Some(at) = first_bit_from(links, from) {
            from = at.saturating_add(1);
            let _ = self.take(at);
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

/// The Finals a pending get is still owed, a column of the get's row
/// (`crate::session_tables::GetRow`) that names no face, as zenoh-pico's pending query
/// counts them (`vendor/zenoh-pico/src/net/primitives.c` @
/// `pq->_remaining_finals = (uint32_t)remaining_finals;`): a link's leg and the session's own owe
/// one each, a group's one of each member counted when it is asked, and a Final of the get from any
/// face takes one (`vendor/zenoh-pico/src/session/query.c` @ `pen_qry->_remaining_finals--;`),
/// the last ending the get. A count names no face, so a face's loss or its leaving takes nothing
/// from it: a get whose face went before its Final stands until its deadline, as zenoh-pico's does.
/// The wider column, a face's loss ending its own legs and a reply taken only of a face that owes
/// one, is [`OwedLegs`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FinalCount(u32);

impl FinalCount {
    /// The Finals the leg `leg` owes, `None` for a group of no member.
    fn of(leg: LegOwes) -> Option<u32> {
        match leg {
            LegOwes::Final => Some(1),
            LegOwes::Members(0) => None,
            LegOwes::Members(members) => Some(u32::from(members)),
        }
    }

    /// The count of the places whose bit `links` sets.
    fn places(links: &[u64]) -> u32 {
        links
            .iter()
            .map(|word| word.count_ones())
            .fold(0, u32::saturating_add)
    }
}

impl LegColumn for FinalCount {
    // Any face's reply or Final is the get's while it is owed one: the count names none.
    fn owes(&self, _: usize) -> bool {
        self.0 > 0
    }

    fn is_empty(&self) -> bool {
        self.0 == 0
    }

    fn owe(&mut self, _: usize, leg: LegOwes) -> Option<u16> {
        let finals = Self::of(leg)?;
        self.0 = self.0.checked_add(finals)?;
        u16::try_from(finals).ok()
    }

    fn owe_links(&mut self, links: &[u64]) {
        self.0 = self.0.saturating_add(Self::places(links));
    }

    fn take_links(&mut self, links: &[u64], members: u16) {
        let finals = Self::places(links).saturating_add(u32::from(members));
        self.0 = self.0.saturating_sub(finals);
    }

    fn answer(&mut self, _: usize) -> bool {
        let Some(left) = self.0.checked_sub(1) else {
            return false;
        };
        self.0 = left;
        true
    }

    fn take(&mut self, _: usize) -> u16 {
        0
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
