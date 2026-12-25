// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keys a link's peer named by an id of a list every node holds, in the Pushes read last, each with
//! the one subscriber's row it reached: what `KeptNames` is to an engine whose reads take the session's
//! hold for a key. There a key its peer declared is read, with its delivery plan, off the peer's own row
//! of it, and an id of a list has no such row and so no plan: its key would be matched against every
//! subscription at each message.
//!
//! The lists are the one a session was handed at its open (`crate::shared_key_ids`) and the build's own
//! (`crate::static_key_ids`). An entry of either holds its id and its key and keeps its place for as long
//! as the list is held, so a name is that place beside the row's, and no text is kept.
//!
//! What a name stands on is its holder's to ask, as it is of `KeptNames`.

use core::marker::PhantomData;

#[cfg(feature = "shared-key-ids")]
use crate::shared_key_ids::KeyIds;
#[cfg(feature = "static-key-ids")]
use crate::static_key_ids::{KeySlot, BUILT};
use crate::wire_id::ExprId;

/// How many names are kept, each id in one place, by its low bits.
const NAMES: usize = 16;

/// No name: no entry of a list lies there, its ids being 65,535.
const NONE: u16 = u16::MAX;

/// The lists of key ids a session and its peers hold, read as one: the session's, then the build's. The
/// two agree on an id both name.
#[derive(Clone, Copy)]
pub struct KeyLists<'a> {
    #[cfg(feature = "shared-key-ids")]
    given: Option<&'a KeyIds>,
    of: PhantomData<&'a ()>,
}

impl<'a> KeyLists<'a> {
    /// The list the session was handed at its open, where it was handed one, and the build's.
    #[inline(always)]
    pub fn new(#[cfg(feature = "shared-key-ids")] given: Option<&'a KeyIds>) -> Self {
        Self {
            #[cfg(feature = "shared-key-ids")]
            given,
            of: PhantomData,
        }
    }

    /// The key of the entry at `at` of the list whose entry there is that of `id`.
    #[inline(always)]
    fn key_at(self, at: u16, id: ExprId) -> Option<&'a str> {
        #[cfg(feature = "shared-key-ids")]
        if let Some((held, key)) = self.given.and_then(|ids| ids.entry_at(at)) {
            if held == id {
                return Some(key);
            }
        }
        #[cfg(feature = "static-key-ids")]
        if let Some((held, key)) = BUILT.entry(KeySlot::at(at)) {
            if held == id {
                return Some(key);
            }
        }
        None
    }

    /// The place of the entry that names `key` by `id`, in the list that has it.
    fn place_of(self, id: ExprId, key: &str) -> Option<u16> {
        #[cfg(feature = "shared-key-ids")]
        if let Some(at) = self.given.and_then(|ids| ids.place_of(id)) {
            if self.key_at(at, id) == Some(key) {
                return Some(at);
            }
        }
        #[cfg(feature = "static-key-ids")]
        if let Some(at) = BUILT
            .slot_of_id(id)
            .and_then(|slot| u16::try_from(slot.index()).ok())
        {
            if self.key_at(at, id) == Some(key) {
                return Some(at);
            }
        }
        None
    }
}

/// The names a link's read keeps, of the ids of the lists.
pub struct ListedNames {
    /// The place in its list of each name.
    places: [u16; NAMES],
    /// The place of its row in the table of the rows.
    rows: [u8; NAMES],
}

impl Default for ListedNames {
    fn default() -> Self {
        Self::new()
    }
}

impl ListedNames {
    /// None kept.
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            places: [NONE; NAMES],
            rows: [0; NAMES],
        }
    }

    /// Forget every name.
    #[inline]
    pub fn forget(&mut self) {
        self.places = [NONE; NAMES];
    }

    /// Whether any name is kept, told in one pass with no branch: a session and a build of no list keep
    /// none ever.
    #[inline(always)]
    pub fn any(&self) -> bool {
        self.places.iter().fold(NONE, |all, at| all & at) != NONE
    }

    /// Whether a name is kept where one of `id` would be: it may be another's, which [`Self::of`] tells
    /// with the lists at hand.
    #[inline(always)]
    pub fn may_hold(&self, id: ExprId) -> bool {
        self.places
            .get(usize::from(id) % NAMES)
            .is_some_and(|at| *at != NONE)
    }

    /// The key `id` names in `lists` and the place of its row, where that is kept.
    #[inline(always)]
    pub fn of<'a>(&self, lists: KeyLists<'a>, id: ExprId) -> Option<(&'a str, usize)> {
        let place = usize::from(id) % NAMES;
        let key = lists.key_at(*self.places.get(place)?, id)?;
        Some((key, usize::from(*self.rows.get(place)?)))
    }

    /// Keep that `id` names `key`, heard by the row alone whose place `row` answers, in the place of the
    /// name whose id has the same low bits. Nothing is kept, and `row` is not asked, of an id that is on
    /// none of `lists` or that its peer gave another key; nor is a place more than a byte tells.
    pub fn keep(
        &mut self,
        lists: KeyLists<'_>,
        id: ExprId,
        key: &str,
        row: impl FnOnce() -> Option<usize>,
    ) {
        let Some(at) = lists.place_of(id, key) else {
            return;
        };
        let Some(row) = row().and_then(|row| u8::try_from(row).ok()) else {
            return;
        };
        let place = usize::from(id) % NAMES;
        if let (Some(kept), Some(of)) = (self.places.get_mut(place), self.rows.get_mut(place)) {
            (*kept, *of) = (at, row);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// Each id of a list kept is read back as the list's key with its own row, as many as there are
    /// places; one that shares a place puts out the one there alone, and none is left once they are
    /// forgotten. Red on an id read as the one that shares its place, and on a row of another.
    fn a_name_is_its_entry_until_one_takes_its_place(
        lists: KeyLists<'_>,
        ids: &[(ExprId, &str)],
        (other, other_key): (ExprId, &str),
    ) {
        let mut names = ListedNames::new();
        assert_eq!(ids.len(), NAMES, "CONTROL: a name for each place");
        assert_eq!(names.of(lists, 0), None);
        assert!(!names.any());
        for (row, (id, key)) in ids.iter().enumerate() {
            assert_eq!(names.of(lists, *id), None);
            assert!(!names.may_hold(*id));
            names.keep(lists, *id, key, || Some(row));
            assert!(names.may_hold(*id));
            assert!(names.any());
        }
        for (row, (id, key)) in ids.iter().enumerate() {
            assert_eq!(names.of(lists, *id), Some((*key, row)));
        }
        let (first, second) = (ids[0], ids[1]);
        assert_eq!(usize::from(other) % NAMES, usize::from(first.0) % NAMES);
        assert_eq!(names.of(lists, other), None);
        names.keep(lists, other, other_key, || Some(200));
        assert_eq!(names.of(lists, other), Some((other_key, 200)));
        assert_eq!(names.of(lists, first.0), None, "its place was taken");
        assert_eq!(names.of(lists, second.0), Some((second.1, 1)));
        names.forget();
        assert!(ids.iter().all(|(id, _)| names.of(lists, *id).is_none()));
        assert_eq!(names.of(lists, other), None);
        assert!(!names.any());
        // Whichever place it lies in, the first or the last.
        for (id, key) in ids {
            names.keep(lists, *id, key, || Some(1));
            assert!(names.any());
            names.forget();
        }
    }

    /// An id on no list is not kept, nor one its peer gave another key, and the row of neither is asked
    /// for; nor is a row past what a byte tells, or none. The name kept stands. Red on a key kept by its
    /// id alone, and on a place cut to a byte.
    fn what_no_list_names_is_not_kept(
        lists: KeyLists<'_>,
        (id, key): (ExprId, &str),
        unlisted: ExprId,
    ) {
        let mut names = ListedNames::new();
        names.keep(lists, id, key, || Some(255));
        names.keep(lists, unlisted, "demo/a", || {
            unreachable!("no row is asked")
        });
        names.keep(lists, id, "demo/a", || unreachable!("no row is asked"));
        names.keep(lists, id, key, || Some(256));
        names.keep(lists, id, key, || None);
        assert_eq!(names.of(lists, unlisted), None);
        assert_eq!(names.of(lists, id), Some((key, 255)));
    }

    /// The entries of the build's table, one for each place a name takes, one more of the first's place,
    /// and an id it does not hold.
    #[cfg(feature = "static-key-ids")]
    fn built() -> (Vec<(ExprId, &'static str)>, (ExprId, &'static str), ExprId) {
        let mut places = [false; NAMES];
        let mut ids: Vec<_> = BUILT.iter().collect();
        ids.sort_unstable();
        ids.retain(|(id, _)| !core::mem::replace(&mut places[usize::from(*id) % NAMES], true));
        let first = ids[0].0;
        let other = BUILT
            .iter()
            .find(|(id, _)| *id != first && usize::from(*id) % NAMES == usize::from(first) % NAMES)
            .expect("two ids of one place");
        let unlisted = (1..).find(|id| BUILT.key_of(*id).is_none());
        (ids, other, unlisted.expect("an id of no key"))
    }

    #[cfg(feature = "static-key-ids")]
    #[test]
    fn the_builds_list_is_read_by_place() {
        let lists = KeyLists::new(
            #[cfg(feature = "shared-key-ids")]
            None,
        );
        let (ids, other, unlisted) = built();
        a_name_is_its_entry_until_one_takes_its_place(lists, &ids, other);
        what_no_list_names_is_not_kept(lists, ids[0], unlisted);
    }

    /// The list a session was handed, its places apart from its ids; with the build's beside it, a place
    /// that lies in both is read in the list whose entry there is the id's. Red on a list read by the
    /// place alone.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn a_list_given_at_the_open_is_read_by_place() {
        let keys: Vec<_> = (0..17).map(|at| std::format!("lab/rig{at}")).collect();
        let ids: Vec<(ExprId, &str)> = (40..)
            .step_by(3)
            .zip(keys.iter().map(|key| &**key))
            .collect();
        let given = KeyIds::new(ids.iter().copied()).expect("a valid list");
        let lists = KeyLists::new(Some(&given));
        a_name_is_its_entry_until_one_takes_its_place(lists, &ids[..NAMES], ids[NAMES]);
        what_no_list_names_is_not_kept(lists, ids[0], 41);
        #[cfg(feature = "static-key-ids")]
        {
            let (built, _, _) = built();
            let mut names = ListedNames::new();
            for (row, (id, key)) in built.iter().enumerate() {
                names.keep(lists, *id, key, || Some(row));
                assert_eq!(names.of(lists, *id), Some((*key, row)));
            }
        }
    }

    /// A name is its place in the list and its row's: 3 B. Red on a text or an id kept beside them.
    #[test]
    fn a_name_takes_three_bytes() {
        assert_eq!(core::mem::size_of::<ListedNames>(), 3 * NAMES);
    }
}
