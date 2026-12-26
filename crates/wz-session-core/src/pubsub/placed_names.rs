// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keys a link's peer named by an id alone in the Pushes read last, each with the one subscriber's row
//! it reached: what `KeptNames` is to an engine whose reads take the session's hold for a key. There the
//! text is read where it lies anyway, so a name holds none: it is a place, of 3 B with its row's.
//!
//! An id is one its peer declared, or one of a list every node holds: the one a session was handed at its
//! open (`crate::shared_key_ids`) or the build's own (`crate::static_key_ids`). A declared id finds its text
//! in the peer's own row of it, and the name says that it is one. An entry of a list holds its id and its
//! key and keeps its place for as long as the list is held, so the name is that place. It has no row of the
//! peer's and so no delivery plan: its key would be matched against every subscription at each message.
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

/// No name: no entry of a list lies there, its ids being 65,535, and a declared id that is this one is
/// kept no name of.
const NONE: u16 = u16::MAX;

/// Of the byte a name's row is told by: that the name is of an id its peer declared.
const DECLARED: u8 = 0x80;

/// The lists of key ids a session and its peers hold, read as one: the session's, then the build's. The
/// two agree on an id both name. The default is the build's alone.
#[derive(Clone, Copy, Default)]
pub struct KeyLists<'a> {
    #[cfg(feature = "shared-key-ids")]
    given: Option<&'a KeyIds>,
    of: PhantomData<&'a ()>,
}

impl<'a> KeyLists<'a> {
    /// The list the session was handed at its open, where it was handed one, and the build's.
    #[cfg(feature = "shared-key-ids")]
    #[inline(always)]
    pub fn new(given: Option<&'a KeyIds>) -> Self {
        Self {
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

/// The names a link's read keeps.
pub struct PlacedNames {
    /// The place in its list of each name, or the id itself of one its peer declared.
    places: [u16; NAMES],
    /// The place of its row in the table of the rows, and which of the two its place is ([`DECLARED`]).
    rows: [u8; NAMES],
}

impl Default for PlacedNames {
    fn default() -> Self {
        Self::new()
    }
}

impl PlacedNames {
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

    /// Whether any name is kept, told in one pass with no branch: a link whose peer spells its keys out
    /// keeps none.
    #[inline(always)]
    pub fn any(&self) -> bool {
        self.places.iter().fold(NONE, |all, at| all & at) != NONE
    }

    /// Whether a name is kept where one of `id` would be: a place of a list may be another's, which
    /// [`Self::of`] tells with the lists at hand.
    #[inline(always)]
    pub fn may_hold(&self, id: ExprId) -> bool {
        let place = usize::from(id) % NAMES;
        match (self.places.get(place), self.rows.get(place)) {
            (Some(at), Some(row)) => *at != NONE && (row & DECLARED == 0 || *at == id),
            _ => false,
        }
    }

    /// The key `id` names and the place of its row, where that is kept: the key as `lists` have it or, for a
    /// name of an id its peer declared, as `declared` answers, which is asked for no other.
    #[inline(always)]
    pub fn of<'a>(
        &self,
        lists: KeyLists<'a>,
        id: ExprId,
        declared: impl FnOnce() -> Option<&'a str>,
    ) -> Option<(&'a str, usize)> {
        let place = usize::from(id) % NAMES;
        let (at, row) = (*self.places.get(place)?, *self.rows.get(place)?);
        let key = if row & DECLARED == 0 {
            lists.key_at(at, id)?
        } else if at == id && at != NONE {
            declared()?
        } else {
            return None;
        };
        Some((key, usize::from(row & !DECLARED)))
    }

    /// Keep the row at `row`, where a byte's lower bits tell the place, for the name `at`, in the place of
    /// the name whose id has the low bits of `id`.
    #[inline(always)]
    fn put(&mut self, id: ExprId, at: u16, row: usize, declared: u8) {
        let Some(row) = u8::try_from(row).ok().filter(|row| row & DECLARED == 0) else {
            return;
        };
        let place = usize::from(id) % NAMES;
        if let (Some(kept), Some(of)) = (self.places.get_mut(place), self.rows.get_mut(place)) {
            (*kept, *of) = (at, row | declared);
        }
    }

    /// Keep that the key its peer declared as `id` is heard by the row alone at `row`. Nothing is kept of a
    /// place past those a name tells.
    #[inline(always)]
    pub fn keep_declared(&mut self, id: ExprId, row: usize) {
        self.put(id, id, row, DECLARED);
    }

    /// Keep that `id` names `key`, heard by the row alone whose place `row` answers, in the place of the
    /// name whose id has the same low bits: as an entry of `lists`, or, where none of them names `key` so
    /// and the id is the peer's own (`senders`), as one its peer declared. Nothing is kept, and `row` is
    /// not asked, of any other id; nor is a place past those a name tells.
    pub fn keep(
        &mut self,
        lists: KeyLists<'_>,
        (id, senders): (ExprId, bool),
        key: &str,
        row: impl FnOnce() -> Option<usize>,
    ) {
        let (at, declared) = match lists.place_of(id, key) {
            Some(at) => (at, 0),
            None if senders => (id, DECLARED),
            None => return,
        };
        if let Some(row) = row() {
            self.put(id, at, row, declared);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// The name of `id`, of a list alone.
    fn of<'a>(names: &PlacedNames, lists: KeyLists<'a>, id: ExprId) -> Option<(&'a str, usize)> {
        names.of(lists, id, || unreachable!("no declared id is kept"))
    }

    /// No list, or one of the build's alone.
    fn none<'a>() -> KeyLists<'a> {
        KeyLists::default()
    }

    /// A name of an id its peer declared is read by that id alone, on the key its row has by then, and put
    /// out by one that shares its place, declared or of a list; one of no row a name tells is not kept, nor
    /// one of the id that says none. Red on one read for the id that shares its place, on a place of a list
    /// read as an id, and on an id told once the names are forgotten.
    #[test]
    fn a_declared_ids_name_is_its_own_until_one_takes_its_place() {
        let mut names = PlacedNames::new();
        let read = |names: &PlacedNames, id| names.of(none(), id, || Some("demo/a"));
        names.keep_declared(3, 5);
        assert!(names.any());
        assert_eq!(read(&names, 3), Some(("demo/a", 5)));
        assert_eq!(names.of(none(), 3, || None), None, "its row has no key");
        for other in [3 + NAMES as u16, 4] {
            assert!(!names.may_hold(other));
            let asked = names.of(none(), other, || unreachable!("no name of it"));
            assert_eq!(asked, None);
        }
        names.keep_declared(3 + NAMES as u16, 127);
        assert_eq!(read(&names, 3), None);
        assert_eq!(read(&names, 3 + NAMES as u16), Some(("demo/a", 127)));
        names.keep_declared(3, 128);
        assert_eq!(read(&names, 3), None, "a place no name tells");
        names.keep_declared(NONE, 1);
        names.forget();
        assert!(!names.any() && !names.may_hold(NONE));
        assert_eq!(read(&names, NONE), None);
        assert_eq!(read(&names, 3 + NAMES as u16), None);
    }

    /// An id its peer declared is kept though no list names it, and read off the peer's row of it; our own
    /// id of a key, which the peer's rows do not hold, is not kept, and its row is not asked for. Red on a
    /// declared id kept by a list alone, and on one kept whoever's it is.
    #[test]
    fn a_declared_id_on_no_list_is_kept_by_its_id() {
        let mut names = PlacedNames::new();
        names.keep(none(), (3, false), "demo/a", || {
            unreachable!("no row is asked")
        });
        assert!(!names.any());
        names.keep(none(), (3, true), "demo/a", || Some(5));
        let read = |key| names.of(none(), 3, || key);
        assert_eq!(read(Some("demo/a")), Some(("demo/a", 5)));
        assert_eq!(read(None), None, "its row has no key");
    }

    /// Each id of a list kept is read back as the list's key with its own row, as many as there are
    /// places; one that shares a place puts out the one there alone, and none is left once they are
    /// forgotten. Red on an id read as the one that shares its place, and on a row of another.
    fn a_name_is_its_entry_until_one_takes_its_place(
        lists: KeyLists<'_>,
        ids: &[(ExprId, &str)],
        (other, other_key): (ExprId, &str),
    ) {
        let mut names = PlacedNames::new();
        assert_eq!(ids.len(), NAMES, "CONTROL: a name for each place");
        assert_eq!(of(&names, lists, 0), None);
        assert!(!names.any());
        for (row, (id, key)) in ids.iter().enumerate() {
            assert_eq!(of(&names, lists, *id), None);
            assert!(!names.may_hold(*id));
            names.keep(lists, (*id, false), key, || Some(row));
            assert!(names.may_hold(*id));
            assert!(names.any());
        }
        for (row, (id, key)) in ids.iter().enumerate() {
            assert_eq!(of(&names, lists, *id), Some((*key, row)));
        }
        let (first, second) = (ids[0], ids[1]);
        assert_eq!(usize::from(other) % NAMES, usize::from(first.0) % NAMES);
        assert_eq!(of(&names, lists, other), None);
        names.keep(lists, (other, false), other_key, || Some(100));
        assert_eq!(of(&names, lists, other), Some((other_key, 100)));
        assert_eq!(of(&names, lists, first.0), None, "its place was taken");
        assert_eq!(of(&names, lists, second.0), Some((second.1, 1)));
        names.forget();
        assert!(ids.iter().all(|(id, _)| of(&names, lists, *id).is_none()));
        assert_eq!(of(&names, lists, other), None);
        assert!(!names.any());
        // Whichever place it lies in, the first or the last.
        for (id, key) in ids {
            names.keep(lists, (*id, false), key, || Some(1));
            assert!(names.any());
            names.forget();
        }
    }

    /// An id of ours on no list is not kept, nor one of ours that names another key than the list's, and
    /// the row of neither is asked for; nor is a row past the places a name tells, or none. The name kept
    /// stands. Red on a key kept by its id alone, and on a place cut to those.
    fn what_no_list_names_is_not_kept(
        lists: KeyLists<'_>,
        (id, key): (ExprId, &str),
        unlisted: ExprId,
    ) {
        let mut names = PlacedNames::new();
        names.keep(lists, (id, false), key, || Some(127));
        names.keep(lists, (unlisted, false), "demo/a", || {
            unreachable!("no row is asked")
        });
        names.keep(lists, (id, false), "demo/a", || {
            unreachable!("no row is asked")
        });
        names.keep(lists, (id, false), key, || Some(128));
        names.keep(lists, (id, false), key, || None);
        assert_eq!(of(&names, lists, unlisted), None);
        assert_eq!(of(&names, lists, id), Some((key, 127)));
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
        let lists = none();
        let (ids, other, unlisted) = built();
        // A place of the list may be an id its peer declared: the name says which it is.
        let mut names = PlacedNames::new();
        names.keep(lists, (ids[0].0, false), ids[0].1, || Some(2));
        assert_eq!(of(&names, lists, ids[0].0), Some((ids[0].1, 2)));
        names.keep_declared(ids[0].0, 3);
        let declared = names.of(lists, ids[0].0, || Some("demo/a"));
        assert_eq!(declared, Some(("demo/a", 3)));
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
            let mut names = PlacedNames::new();
            for (row, (id, key)) in built.iter().enumerate() {
                names.keep(lists, (*id, false), key, || Some(row));
                assert_eq!(of(&names, lists, *id), Some((*key, row)));
            }
        }
    }

    /// A name is its place in the list and its row's: 3 B. Red on a text or an id kept beside them.
    #[test]
    fn a_name_takes_three_bytes() {
        assert_eq!(core::mem::size_of::<PlacedNames>(), 3 * NAMES);
    }
}
