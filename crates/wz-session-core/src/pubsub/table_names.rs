// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keys a link's peer named by an id of the build's key table (`crate::static_key_ids`) in the
//! Pushes read last, each with the one subscriber's row it reached: what `KeptNames` is to an
//! engine whose reads take the session's hold for a key. There a key its peer declared is read, with
//! its delivery plan, off the peer's own row of it, and an id of the table has no such row and so no
//! plan: its key would be matched against every subscription at each message.
//!
//! The table's entry holds the id and the key, so a name is a place in it beside the row's, and no
//! text is kept.
//!
//! What a name stands on is its holder's to ask, as it is of `KeptNames`.

use crate::static_key_ids::{KeySlot, BUILT};
use crate::wire_id::ExprId;

/// How many names are kept, each id in one place, by its low bits.
const NAMES: usize = 16;

/// The names a link's read keeps, of the ids of the build's key table.
pub struct TableNames {
    /// The place in the table of each name, and [`KeySlot::PAST`] where none is kept.
    slots: [KeySlot; NAMES],
    /// The place of its row in the list the rows are told to.
    rows: [u8; NAMES],
}

impl Default for TableNames {
    fn default() -> Self {
        Self::new()
    }
}

impl TableNames {
    /// None kept.
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            slots: [KeySlot::PAST; NAMES],
            rows: [0; NAMES],
        }
    }

    /// Forget every name.
    #[inline]
    pub fn forget(&mut self) {
        self.slots = [KeySlot::PAST; NAMES];
    }

    /// The key `id` names and the place of its row, where that is kept.
    #[inline(always)]
    pub fn of(&self, id: ExprId) -> Option<(&'static str, usize)> {
        let at = usize::from(id) % NAMES;
        let (held, key) = BUILT.entry(*self.slots.get(at)?)?;
        if held != id {
            return None;
        }
        Some((key, usize::from(*self.rows.get(at)?)))
    }

    /// Keep that `id` names `key`, heard by the row alone whose place `row` answers, in the place of the
    /// name whose id has the same low bits. Nothing is kept, and `row` is not asked, of an id that is not
    /// the table's or that its peer gave another key; nor is a place more than a byte tells.
    pub fn keep(&mut self, id: ExprId, key: &str, row: impl FnOnce() -> Option<usize>) {
        let Some(slot) = BUILT.slot_of_id(id) else {
            return;
        };
        if BUILT.entry(slot).is_none_or(|(_, held)| held != key) {
            return;
        }
        let Some(row) = row().and_then(|row| u8::try_from(row).ok()) else {
            return;
        };
        let at = usize::from(id) % NAMES;
        if let (Some(kept), Some(place)) = (self.slots.get_mut(at), self.rows.get_mut(at)) {
            (*kept, *place) = (slot, row);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// The entries of the build's table, one for each place a name takes.
    fn listed() -> Vec<(ExprId, &'static str)> {
        let mut places = [false; NAMES];
        let mut ids: Vec<_> = BUILT.iter().collect();
        ids.sort_unstable();
        ids.retain(|(id, _)| !core::mem::replace(&mut places[usize::from(*id) % NAMES], true));
        assert_eq!(ids.len(), NAMES, "CONTROL: the table names one for each");
        ids
    }

    /// Each id of the table kept is read back as the table's key with its own row, as many as there are
    /// places; one of an id that shares a place puts out the one there alone, and none is left once
    /// they are forgotten. Red on an id read as the one that shares its place, and on a row of another.
    #[test]
    fn a_name_is_the_tables_entry_until_one_takes_its_place() {
        let mut names = TableNames::new();
        assert_eq!(names.of(0), None);
        let ids = listed();
        for (row, (id, key)) in ids.iter().enumerate() {
            assert_eq!(names.of(*id), None);
            names.keep(*id, key, || Some(row));
        }
        for (row, (id, key)) in ids.iter().enumerate() {
            assert_eq!(names.of(*id), Some((*key, row)));
        }
        let first = ids[0].0;
        let (other, key) = BUILT
            .iter()
            .find(|(id, _)| *id != first && usize::from(*id) % NAMES == usize::from(first) % NAMES)
            .expect("two ids of one place");
        assert_eq!(names.of(other), None);
        names.keep(other, key, || Some(200));
        assert_eq!(names.of(other), Some((key, 200)));
        assert_eq!(names.of(first), None, "its place was taken");
        assert_eq!(names.of(ids[1].0), Some((ids[1].1, 1)));
        names.forget();
        assert!(ids.iter().all(|(id, _)| names.of(*id).is_none()));
        assert_eq!(names.of(other), None);
    }

    /// An id the table does not list is not kept, nor one its peer gave another key, and the row of
    /// neither is asked for; nor is a row past what a byte tells, or none. The name kept stands. Red on
    /// a key kept by its id alone, and on a place cut to a byte.
    #[test]
    fn what_the_table_does_not_name_is_not_kept() {
        let mut names = TableNames::new();
        let (id, key) = listed()[0];
        names.keep(id, key, || Some(255));
        let unlisted = (1..).find(|id| BUILT.key_of(*id).is_none());
        let unlisted = unlisted.expect("an id of no key");
        names.keep(unlisted, "demo/a", || unreachable!("no row is asked for"));
        names.keep(id, "demo/a", || unreachable!("no row is asked for"));
        names.keep(id, key, || Some(256));
        names.keep(id, key, || None);
        assert_eq!(names.of(unlisted), None);
        assert_eq!(names.of(id), Some((key, 255)));
    }

    /// A name is its place in the table and its row's: 3 B. Red on a text or an id kept beside them.
    #[test]
    fn a_name_takes_three_bytes() {
        assert!(core::mem::size_of::<TableNames>() <= 3 * NAMES);
    }
}
