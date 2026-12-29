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

use core::borrow::{Borrow, BorrowMut};
use core::marker::PhantomData;

#[cfg(feature = "shared-key-ids")]
use crate::shared_key_ids::KeyIds;
#[cfg(feature = "static-key-ids")]
use crate::static_key_ids::{KeySlot, BUILT};
use crate::wire_id::ExprId;

/// How many names are kept, each id in one place, by its low bits.
const NAMES: usize = 16;

/// The bytes of their places, two each, and those of all that is kept of them, a byte more each.
const PLACES: usize = 2 * NAMES;
pub const PLACED_NAMES_BYTES: usize = PLACES + NAMES;

/// No name: no entry of a list lies there, its ids being 65,535, and a declared id that is this one is
/// kept no name of. A place is kept as what it is short of this, so none is zeros.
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

/// What is kept of one key named by an id alone.
#[derive(Clone, Copy)]
pub struct PlacedName {
    id: ExprId,
    /// The place in its list of the name, or the id itself of one its peer declared.
    at: u16,
    /// The place of its row in the table of the rows, and which of the two its place is ([`DECLARED`]).
    row: u8,
}

impl PlacedName {
    /// Of `id`, one its peer declared, whose key the row alone at `row` hears. `None` of a place past
    /// those a name tells.
    #[inline(always)]
    pub fn declared(id: ExprId, row: usize) -> Option<Self> {
        Self::of(id, id, row, DECLARED)
    }

    /// Of `id`, which names `key`, heard by the row alone at `row`: as an entry of `lists`, or, where
    /// none of them names `key` so and the id is the peer's own (`senders`), as one its peer declared.
    /// `None` of any other id, and of a place past those a name tells.
    pub fn listed(
        lists: KeyLists<'_>,
        (id, senders): (ExprId, bool),
        key: &str,
        row: usize,
    ) -> Option<Self> {
        match lists.place_of(id, key) {
            Some(at) => Self::of(id, at, row, 0),
            None if senders => Self::declared(id, row),
            None => None,
        }
    }

    #[inline(always)]
    fn of(id: ExprId, at: u16, row: usize, declared: u8) -> Option<Self> {
        let row = u8::try_from(row).ok().filter(|row| row & DECLARED == 0)?;
        Some(Self {
            id,
            at,
            row: row | declared,
        })
    }
}

/// The names a link's read keeps, in the bytes `R` lends: none in zeros. The places lie first, each beside
/// that of the next id, and the rows behind them.
pub struct PlacedNames<R>(pub R);

impl<R: Borrow<[u8; PLACED_NAMES_BYTES]>> PlacedNames<R> {
    /// What is kept in the place of `id`: the name's own place, or [`NONE`], and the byte of its row.
    #[inline(always)]
    fn at(&self, id: ExprId) -> Option<(u16, u8)> {
        let kept: &[u8; PLACED_NAMES_BYTES] = self.0.borrow();
        let (places, rows) = kept.split_first_chunk::<PLACES>()?;
        let place = usize::from(id) % NAMES;
        let at = places.get(place.wrapping_mul(2)..)?.first_chunk()?;
        Some((!u16::from_ne_bytes(*at), *rows.get(place)?))
    }

    /// Whether any name is kept, told in one pass with no branch: a link whose peer spells its keys out
    /// keeps none.
    #[inline(always)]
    pub fn any(&self) -> bool {
        let kept: &[u8; PLACED_NAMES_BYTES] = self.0.borrow();
        let places = kept.first_chunk::<PLACES>();
        places.is_some_and(|places| places.iter().fold(0, |any, byte| any | byte) != 0)
    }

    /// Whether a name is kept where one of `id` would be: a place of a list may be another's, which
    /// [`Self::of`] tells with the lists at hand.
    #[inline(always)]
    pub fn may_hold(&self, id: ExprId) -> bool {
        self.at(id)
            .is_some_and(|(at, row)| at != NONE && (row & DECLARED == 0 || at == id))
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
        let (at, row) = self.at(id)?;
        let key = if row & DECLARED == 0 {
            lists.key_at(at, id)?
        } else if at == id && at != NONE {
            declared()?
        } else {
            return None;
        };
        Some((key, usize::from(row & !DECLARED)))
    }
}

impl<R: BorrowMut<[u8; PLACED_NAMES_BYTES]>> PlacedNames<R> {
    /// Forget every name.
    #[inline]
    pub fn forget(&mut self) {
        let kept: &mut [u8; PLACED_NAMES_BYTES] = self.0.borrow_mut();
        kept.fill(0);
    }

    /// Keep `name`, in the place of the one whose id has the same low bits.
    #[inline(always)]
    pub fn keep(&mut self, name: PlacedName) {
        let kept: &mut [u8; PLACED_NAMES_BYTES] = self.0.borrow_mut();
        let Some((places, rows)) = kept.split_first_chunk_mut::<PLACES>() else {
            return;
        };
        let place = usize::from(name.id) % NAMES;
        let at = places
            .get_mut(place.wrapping_mul(2)..)
            .and_then(<[u8]>::first_chunk_mut);
        if let (Some(at), Some(row)) = (at, rows.get_mut(place)) {
            (*at, *row) = ((!name.at).to_ne_bytes(), name.row);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// Names in bytes of their own.
    type Names = PlacedNames<[u8; PLACED_NAMES_BYTES]>;

    /// None kept.
    const NO_NAMES: Names = PlacedNames([0; PLACED_NAMES_BYTES]);

    impl Names {
        /// Keep `id`, one its peer declared.
        fn keep_declared(&mut self, id: ExprId, row: usize) {
            if let Some(name) = PlacedName::declared(id, row) {
                self.keep(name);
            }
        }

        /// Keep `id`, whether or not its peer's, which names `key`.
        fn keep_listed(&mut self, lists: KeyLists<'_>, id: (ExprId, bool), key: &str, row: usize) {
            if let Some(name) = PlacedName::listed(lists, id, key, row) {
                self.keep(name);
            }
        }
    }

    /// The name of `id`, of a list alone.
    fn of<'a>(names: &Names, lists: KeyLists<'a>, id: ExprId) -> Option<(&'a str, usize)> {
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
        let mut names = NO_NAMES;
        let read = |names: &Names, id| names.of(none(), id, || Some("demo/a"));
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
    /// id of a key, which the peer's rows do not hold, is not kept. Red on a declared id kept by a list alone,
    /// and on one kept whoever's it is.
    #[test]
    fn a_declared_id_on_no_list_is_kept_by_its_id() {
        let mut names = NO_NAMES;
        names.keep_listed(none(), (3, false), "demo/a", 4);
        assert!(!names.any());
        names.keep_listed(none(), (3, true), "demo/a", 5);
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
        let mut names = NO_NAMES;
        assert_eq!(ids.len(), NAMES, "CONTROL: a name for each place");
        assert_eq!(of(&names, lists, 0), None);
        assert!(!names.any());
        for (row, (id, key)) in ids.iter().enumerate() {
            assert_eq!(of(&names, lists, *id), None);
            assert!(!names.may_hold(*id));
            names.keep_listed(lists, (*id, false), key, row);
            assert!(names.may_hold(*id));
            assert!(names.any());
        }
        for (row, (id, key)) in ids.iter().enumerate() {
            assert_eq!(of(&names, lists, *id), Some((*key, row)));
        }
        let (first, second) = (ids[0], ids[1]);
        assert_eq!(usize::from(other) % NAMES, usize::from(first.0) % NAMES);
        assert_eq!(of(&names, lists, other), None);
        names.keep_listed(lists, (other, false), other_key, 100);
        assert_eq!(of(&names, lists, other), Some((other_key, 100)));
        assert_eq!(of(&names, lists, first.0), None, "its place was taken");
        assert_eq!(of(&names, lists, second.0), Some((second.1, 1)));
        names.forget();
        assert!(ids.iter().all(|(id, _)| of(&names, lists, *id).is_none()));
        assert_eq!(of(&names, lists, other), None);
        assert!(!names.any());
        // Whichever place it lies in, the first or the last.
        for (id, key) in ids {
            names.keep_listed(lists, (*id, false), key, 1);
            assert!(names.any());
            names.forget();
        }
    }

    /// An id of ours on no list is not kept, nor one of ours that names another key than the list's, nor
    /// a row past the places a name tells. The name kept stands. Red on a key kept by its id alone, and on a place cut to those.
    fn what_no_list_names_is_not_kept(
        lists: KeyLists<'_>,
        (id, key): (ExprId, &str),
        unlisted: ExprId,
    ) {
        let mut names = NO_NAMES;
        names.keep_listed(lists, (id, false), key, 127);
        names.keep_listed(lists, (unlisted, false), "demo/a", 1);
        names.keep_listed(lists, (id, false), "demo/a", 1);
        names.keep_listed(lists, (id, false), key, 128);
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
        let mut names = NO_NAMES;
        names.keep_listed(lists, (ids[0].0, false), ids[0].1, 2);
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
            let mut names = NO_NAMES;
            for (row, (id, key)) in built.iter().enumerate() {
                names.keep_listed(lists, (*id, false), key, row);
                assert_eq!(of(&names, lists, *id), Some((*key, row)));
            }
        }
    }
}
