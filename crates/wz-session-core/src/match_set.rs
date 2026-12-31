// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A set of places in a table, one bit each ([`PlaceSet`]): the rows a key's delivery plan reaches
//! ([`crate::session_tables::PlannedRows`]), or those the tables told a reader apart from them
//! ([`crate::session_tables::RowsPublished`]), read in ascending order, the order the table is
//! walked in, so a message handed to the places a set names is handed out as a walk hands it.
//!
//! Every field is a plain integer and all zero bytes are the empty set, so a set placed in zeroed
//! memory holds no place.

/// A set of places in a table, one bit each, read in ascending order: the order the table is
/// walked in, so the rows a plan is handed to are handed it in the order a walk
/// hands them. `W` words, `W` times 64 places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceSet<const W: usize> {
    words: [u64; W],
}

impl<const W: usize> Default for PlaceSet<W> {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl<const W: usize> PlaceSet<W> {
    /// The set of no place.
    pub const EMPTY: Self = Self { words: [0; W] };

    /// One more than the last place the set holds.
    pub const WIDTH: usize = W.wrapping_mul(64);

    /// Add `place`: `false`, and nothing added, for a place at or past [`Self::WIDTH`].
    pub fn insert(&mut self, place: usize) -> bool {
        match self.words.get_mut(place.wrapping_shr(6)) {
            Some(word) => {
                *word |= bit_of(place);
                true
            }
            None => false,
        }
    }

    /// Take `place` out: nothing for a place the set does not hold.
    pub fn remove(&mut self, place: usize) {
        if let Some(word) = self.words.get_mut(place.wrapping_shr(6)) {
            *word &= !bit_of(place);
        }
    }

    /// Whether the set holds `place`.
    pub fn contains(&self, place: usize) -> bool {
        self.words
            .get(place.wrapping_shr(6))
            .is_some_and(|word| word & bit_of(place) != 0)
    }

    /// Move `cursor` on to the first place the set holds at or after it, or to [`Self::WIDTH`],
    /// past every place, where it holds none there.
    pub fn go_on(&self, cursor: &mut usize) {
        *cursor = self.next_from(*cursor).unwrap_or(Self::WIDTH);
    }

    /// The first place the set holds at or after `place`, `None` past the last.
    fn next_from(&self, place: usize) -> Option<usize> {
        let mut at = place.wrapping_shr(6);
        let mut word = self.words.get(at)? & u64::MAX.wrapping_shl((place & 63) as u32);
        while word == 0 {
            at = at.wrapping_add(1);
            word = *self.words.get(at)?;
        }
        Some(
            at.wrapping_mul(64)
                .wrapping_add(word.trailing_zeros() as usize),
        )
    }

    /// The one place the set holds, `None` where it holds none or several.
    pub fn only(&self) -> Option<usize> {
        let mut places = self.places();
        let one = places.next()?;
        places.next().is_none().then_some(one)
    }

    /// How many places the set holds.
    pub fn len(&self) -> usize {
        self.words
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    /// Whether the set holds no place.
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|word| *word == 0)
    }

    /// Every place the set holds, ascending.
    pub fn places(&self) -> Places<'_> {
        Places {
            rest: self.words.iter(),
            word: 0,
            base: 0,
            next_base: 0,
        }
    }
}

/// The bit of `place` in its word.
fn bit_of(place: usize) -> u64 {
    1u64.wrapping_shl((place & 63) as u32)
}

/// The places of a [`PlaceSet`], ascending ([`PlaceSet::places`]).
#[derive(Clone, Debug)]
pub struct Places<'a> {
    rest: core::slice::Iter<'a, u64>,
    /// What is left of the word read last.
    word: u64,
    /// The place of that word's first bit.
    base: usize,
    /// The place of the next word's first bit.
    next_base: usize,
}

impl Iterator for Places<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        loop {
            if self.word != 0 {
                let bit = self.word.trailing_zeros() as usize;
                // The lowest bit set, cleared.
                self.word &= self.word.wrapping_sub(1);
                return Some(self.base.wrapping_add(bit));
            }
            self.word = *self.rest.next()?;
            self.base = self.next_base;
            self.next_base = self.next_base.wrapping_add(64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    type TwoWords = PlaceSet<2>;

    #[test]
    fn a_set_reads_its_places_back_ascending_and_refuses_one_past_its_width() {
        let mut set = TwoWords::EMPTY;
        assert!(set.is_empty());
        assert_eq!(TwoWords::WIDTH, 128);
        let last = TwoWords::WIDTH - 1;
        for place in [last, 0, 3, 64] {
            assert!(set.insert(place), "place {place}");
        }
        assert!(!set.insert(TwoWords::WIDTH));
        assert_eq!(set.places().collect::<Vec<_>>(), std::vec![0, 3, 64, last]);
        assert_eq!(set.len(), 4);
        assert!(set.contains(3));
        assert!(!set.contains(1));
        assert!(!set.contains(TwoWords::WIDTH));
    }

    /// The one place of a set is told in whichever word it lies, and none of an empty set or of one of
    /// two places, in one word or across them. Turned red by a set asked of its first word alone.
    #[test]
    fn a_set_tells_its_place_where_it_holds_no_other() {
        assert_eq!(TwoWords::EMPTY.only(), None);
        for one in [0, 63, 64, TwoWords::WIDTH - 1] {
            let mut set = TwoWords::EMPTY;
            assert!(set.insert(one));
            assert_eq!(set.only(), Some(one));
            for other in [1, 65] {
                let mut two = set;
                assert!(two.insert(other));
                assert_eq!(two.only(), None, "{one} and {other}");
            }
        }
    }

    /// From any place on, the set's next is the first it holds at or after it, across its words, and
    /// none past its last or its width: what reading every place in order finds. Turned red by a
    /// step that loses the word's own low places, reads past the words, or begins a later word
    /// from the first word's bit.
    #[test]
    fn the_next_place_from_any_place_is_the_first_the_set_holds_there() {
        let mut set = TwoWords::EMPTY;
        assert_eq!(set.next_from(0), None, "CONTROL: the empty set");
        for place in [0, 3, 63, 64, 100] {
            assert!(set.insert(place));
        }
        for from in 0..=TwoWords::WIDTH + 64 {
            let want = set.places().find(|place| *place >= from);
            assert_eq!(set.next_from(from), want, "from {from}");
            let mut cursor = from;
            set.go_on(&mut cursor);
            assert_eq!(cursor, want.unwrap_or(TwoWords::WIDTH), "from {from}");
        }
    }

    /// A place taken out is read no more, the others stay, and one the set does not hold, or past
    /// its width, changes nothing. Turned red by a removal that clears a neighbour's bit or reads
    /// past the words.
    #[test]
    fn a_place_taken_out_leaves_the_others() {
        let mut set = TwoWords::EMPTY;
        for place in [1, 2, 65] {
            assert!(set.insert(place));
        }
        set.remove(2);
        set.remove(7);
        set.remove(TwoWords::WIDTH);
        assert_eq!(set.places().collect::<Vec<_>>(), std::vec![1, 65]);
        set.remove(65);
        set.remove(1);
        assert!(set.is_empty());
        assert_eq!(set, TwoWords::default(), "all zero is the empty set");
    }
}
