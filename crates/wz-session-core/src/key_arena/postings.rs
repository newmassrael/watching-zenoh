// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows that say a key, found from the key: an inverted file (Knuth, volume 3, section 6.5).
//!
//! The arena keeps one block for each text, so it is the file's dictionary. The list of a text's rows
//! is threaded through the rows: a block's header names the first ([`KeyStore::head`]) and each row's
//! key names the next ([`ArenaBytes`]), so a row that joins a list takes no memory. A row is named by
//! its place in its table ([`RowName`]), which it keeps while it stands, and which the address of its
//! key says. So a key leaves its list where it lies, as it is dropped there: no row that goes stays
//! named, whichever body lets go of it.
//!
//! A row leaves its list by a walk of it from the first, as a list of one direction asks: as many steps
//! as rows say the key. A peer that says one key under many ids makes as long a list, which a list for
//! each key and peer would spare at the price of a word in every row; one hold of the lock reads at
//! most the rows of one key, which the bound of a peer's declarations holds.

use core::cell::Cell;
use core::ptr::NonNull;

use super::{ArenaBytes, KeySpace, KeyStore, NIL};

/// The bits that name a row: its place and one, and whether it is the session's own.
pub(super) const NAME_BITS: u32 = 17;

/// The bits that say what a row declares ([`Posting::kind`]).
const KIND_BITS: u32 = 2;

/// The bits that name the face whose peer declared a row.
const FACE_BITS: u32 = u32::BITS - NAME_BITS - KIND_BITS;

/// The most faces a row names.
pub const MOST_FACES: usize = 1 << FACE_BITS;

const _: () = assert!(
    crate::slot_map::MAX_SLOTS < 1 << (NAME_BITS - 1),
    "a row's place and one is named beside whose it is"
);

/// A row that keeps a key, named by its place in its table: one of the pool the peers' declarations
/// lie in, or of the session's own entities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowName(u32);

impl RowName {
    /// No row: the end of a list.
    pub(crate) const NONE: Self = Self(0);

    const OWN: u32 = 1 << (NAME_BITS - 1);

    /// The row at `at` of the pool of the peers' declarations.
    pub(crate) const fn peer(at: u16) -> Self {
        Self((at as u32).wrapping_add(1))
    }

    /// The row at `at` of the session's own entities.
    pub(crate) const fn own(at: u16) -> Self {
        Self(Self::OWN | (at as u32).wrapping_add(1))
    }

    /// Whether the row is the session's own, and its place; none for no row.
    pub(crate) fn place(self) -> Option<(bool, u16)> {
        let at = (self.0 & !Self::OWN).checked_sub(1)?;
        Some((self.0 & Self::OWN != 0, at as u16))
    }

    pub(super) const fn bits(self) -> u32 {
        self.0
    }

    pub(super) const fn of_bits(bits: u32) -> Self {
        Self(bits & ((1 << NAME_BITS) - 1))
    }
}

/// What a row of a list declares, and the place of the face whose peer declared it: zero for one of
/// the session's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Posting {
    pub(crate) kind: PostingKind,
    pub(crate) face: u16,
}

/// What a row of a list declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum PostingKind {
    /// A liveliness token.
    Token = 1,
}

/// The word a key gives the list its row is in: the next row, what this one declares and its face. All
/// zero is a key whose row is in none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Link(u32);

impl Link {
    fn new(next: RowName, posting: Posting) -> Self {
        // A face is below `MOST_FACES` (`ArenaBytes::join`).
        let face = u32::from(posting.face) << (NAME_BITS + KIND_BITS);
        Self(next.bits() | ((posting.kind as u32) << NAME_BITS) | face)
    }

    fn next(self) -> RowName {
        RowName::of_bits(self.0)
    }

    fn with_next(self, next: RowName) -> Self {
        Self((self.0 & !((1 << NAME_BITS) - 1)) | next.bits())
    }

    fn posting(self) -> Option<Posting> {
        let kind = match (self.0 >> NAME_BITS) & ((1 << KIND_BITS) - 1) {
            1 => PostingKind::Token,
            _ => return None,
        };
        Some(Posting {
            kind,
            face: (self.0 >> (NAME_BITS + KIND_BITS)) as u16,
        })
    }

    /// Whether the key's row is in no list.
    pub(super) fn is_none(self) -> bool {
        self.0 == 0
    }
}

/// Where the keys of a table's rows lie: that of its first row, the bytes from one to the next, below
/// zero where they lie down from the first, and how many places a key's address is read as one of.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeysAt {
    first: NonNull<u8>,
    step: i32,
    rows: u16,
}

impl KeysAt {
    /// The keys of a table of `rows` rows that lie `step` bytes apart, the first row's at `first`.
    ///
    /// # Safety
    /// For as long as a list names a row of the table, a [`KeyRef`](super::KeyRef) of that row lies at
    /// `first` and its place's `step` bytes, in the memory `first` reaches.
    pub(crate) unsafe fn over(first: NonNull<u8>, step: i32, rows: u16) -> Self {
        Self { first, step, rows }
    }

    /// Where the key of the row at `at` lies.
    ///
    /// # Safety
    /// The row at `at` stands.
    unsafe fn key(self, at: u16) -> NonNull<ArenaBytes> {
        // SAFETY: the caller's, and `Self::over`'s: a `KeyRef` is its `ArenaBytes`.
        unsafe {
            self.first
                .offset((at as isize).wrapping_mul(self.step as isize))
                .cast()
        }
    }

    /// The place of the row whose key lies at `key`, which is only compared with where the rows lie:
    /// none for a key that is no row's.
    fn place_of(self, key: *const ArenaBytes) -> Option<u16> {
        let past = (key as usize).wrapping_sub(self.first.as_ptr() as usize) as isize;
        let step = self.step as isize;
        let at = past.checked_div(step)?;
        let at = u16::try_from(at).ok().filter(|at| *at < self.rows)?;
        (isize::try_from(at).ok()?.wrapping_mul(step) == past).then_some(at)
    }
}

impl KeyStore {
    /// Where the keys of the session's own entities lie, once one was listed. How many there are is not
    /// kept: it is asked of keys and rows in a list alone, which stand in the table.
    fn own_keys(&self) -> Option<KeysAt> {
        Some(KeysAt {
            first: self.own_first.get()?,
            step: self.own_step.get(),
            rows: crate::slot_map::MAX_SLOTS as u16,
        })
    }

    /// The name of the row of a peer's declaration whose key lies at `key`; none for a key no row of
    /// the pool keeps there.
    fn declared_at(&self, key: *const ArenaBytes) -> Option<RowName> {
        Some(RowName::peer(self.declared_keys()?.place_of(key)?))
    }

    /// The name of the listed row whose key lies at `key`.
    fn name_of(&self, key: *const ArenaBytes) -> Option<RowName> {
        self.declared_at(key)
            .or_else(|| Some(RowName::own(self.own_keys()?.place_of(key)?)))
    }

    /// Where the key of the row `name` lies; none for no row, and where the arena was told of no such
    /// table, whose rows are in no list then.
    fn key_at(&self, name: RowName) -> Option<NonNull<ArenaBytes>> {
        let (own, at) = name.place()?;
        let keys = if own {
            self.own_keys()
        } else {
            self.declared_keys()
        }?;
        // SAFETY: a list names rows that stand: each leaves it before it goes.
        Some(unsafe { keys.key(at) })
    }

    /// The link of the key of the row `name`.
    fn link_of(&self, name: RowName) -> Option<&Cell<Link>> {
        let key = self.key_at(name)?;
        // SAFETY: as `key_at`'s; the word is a cell, which the one holder of the owner's lock reads and
        // writes, and no row is borrowed to write while a list is.
        Some(unsafe { &(*key.as_ptr()).link })
    }
}

impl KeySpace {
    /// The rows that say `key` in the lists, of every kind.
    ///
    /// # Safety
    /// No row of the session's tables is written, or let go of, while the rows are read.
    pub(crate) unsafe fn rows_on(&self, key: &str) -> KeyRows {
        let kept = self.find(key).kept();
        KeyRows {
            keys: *self,
            next: kept.map_or(RowName::NONE, |key| key.block().first_row()),
        }
    }

    /// The rows that say `key`, one of this arena's: [`Self::rows_on`] for who holds a row of it
    /// already, which looks for no text.
    ///
    /// # Safety
    /// As [`Self::rows_on`]'s.
    pub(crate) unsafe fn rows_of(&self, key: &super::KeyRef) -> KeyRows {
        KeyRows {
            keys: *self,
            next: key.block().first_row(),
        }
    }
}

impl ArenaBytes {
    /// Put the row at `at` of `cells`, the session's own entities', first in the list of the key it
    /// keeps here. The first such row names where the keys of its table lie, and the rows of a second
    /// table are in no list.
    ///
    /// # Safety
    /// As `KeyRef::join_own`'s.
    pub(super) unsafe fn join_own(&self, at: usize, cells: (NonNull<u8>, i32, u16)) {
        let store = self.store();
        let (first, step, _) = cells;
        let row = (first.as_ptr() as isize).wrapping_add((at as isize).wrapping_mul(step as isize));
        let into = (core::ptr::from_ref(self) as isize).wrapping_sub(row);
        // SAFETY: the caller's: the first row's key lies as far into it as this one does into its own.
        let first = unsafe { first.offset(into) };
        if store.own_first.get().is_none() {
            store.own_first.set(Some(first));
            store.own_step.set(step);
        }
        if store.own_first.get() == Some(first) {
            self.join_as(
                RowName::own(at as u16),
                Posting {
                    kind: PostingKind::Token,
                    face: 0,
                },
            );
        }
    }

    /// The first of the rows that say the key; none for the empty key, which no row is found by.
    fn first_row(&self) -> RowName {
        if self.at == NIL {
            return RowName::NONE;
        }
        let store = self.store();
        store.assert_owner_lock();
        store.head(self.at)
    }

    /// Whether no row says the key.
    pub(super) fn said_by_none(&self) -> bool {
        self.at != NIL && self.first_row() == RowName::NONE
    }

    /// Whether one row says the key.
    pub(super) fn said_by_one(&self) -> bool {
        let first = (self.at != NIL).then(|| self.store().link_of(self.first_row()));
        first
            .flatten()
            .is_some_and(|first| first.get().next() == RowName::NONE)
    }

    /// Put the row of a peer's declaration that keeps the key here first in the key's list. Nothing
    /// where the key is in no row of the pool.
    #[cfg(feature = "codec-declare")]
    pub(super) fn join(&self, posting: Posting) {
        if let Some(name) = self.store().declared_at(self) {
            self.join_as(name, posting);
        }
    }

    /// Put the row `name`, which keeps the key here, first in the key's list; nothing for the empty
    /// key, which no row is found by.
    fn join_as(&self, name: RowName, posting: Posting) {
        if self.at == NIL {
            return;
        }
        debug_assert!(
            usize::from(posting.face) < MOST_FACES,
            "a face past those a row names"
        );
        debug_assert!(self.link.get().is_none(), "a row joins a list it is in");
        let store = self.store();
        store.assert_owner_lock();
        self.link.set(Link::new(store.head(self.at), posting));
        store.set_head(self.at, name);
    }

    /// Take the row that keeps the key here out of the key's list, if it is in it: before the key is
    /// moved out of the row, as the drop of a key where it lies does.
    pub(super) fn leave(&self) {
        let link = self.link.get();
        if link.is_none() {
            return;
        }
        let store = self.store();
        store.assert_owner_lock();
        let name = store.name_of(self);
        debug_assert!(name.is_some(), "a key left its row before its list");
        let Some(name) = name else {
            return;
        };
        self.link.set(Link::default());
        let first = store.head(self.at);
        if first == name {
            store.set_head(self.at, link.next());
            return;
        }
        let mut before = first;
        while let Some(at) = store.link_of(before) {
            let here = at.get();
            if here.next() == name {
                at.set(here.with_next(link.next()));
                return;
            }
            before = here.next();
        }
        debug_assert!(false, "a row's list does not hold it");
    }
}

/// The rows of one key's list ([`KeySpace::rows_on`]).
pub(crate) struct KeyRows {
    keys: KeySpace,
    next: RowName,
}

impl Iterator for KeyRows {
    type Item = (RowName, Posting);

    fn next(&mut self) -> Option<Self::Item> {
        let name = self.next;
        let link = self.keys.store().link_of(name)?.get();
        self.next = link.next();
        Some((name, link.posting()?))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::keys_of;
    use super::super::KeyRef;
    use super::*;

    /// The rows of a table that keep one key are listed from the last that joined, each leaves the list
    /// wherever it stands in it as its key is dropped where it lies, and one that left before its key was
    /// moved out is in it no more. Of a second table no row is listed. The same for rows that lie down
    /// from the first. Turned red by a row left named as its key goes, or by a row that takes the rest
    /// of the list with it.
    #[test]
    fn a_row_leaves_its_keys_list_as_its_key_is_dropped_in_it() {
        const ROWS: usize = 4;
        type Row = (u64, Option<KeyRef>);
        let step = core::mem::size_of::<Row>() as i32;
        for (down, gone) in [false, true]
            .into_iter()
            .flat_map(|down| (0..ROWS).map(move |gone| (down, gone)))
        {
            let keys = keys_of(256);
            let mut rows: [Row; ROWS] = Default::default();
            for row in &mut rows {
                row.1 = keys.key("shared/key").ok();
            }
            let base = NonNull::from(&mut rows).cast::<Row>();
            // The place `at` of a table lies here among the rows.
            let lies = |at: usize| if down { ROWS - 1 - at } else { at };
            // SAFETY: a row of the array each, which outlives every use of it here.
            let row = |at: usize| unsafe { &mut (*base.as_ptr().add(lies(at))).1 };
            let cells = (
                // SAFETY: as above.
                unsafe { base.add(lies(0)) }.cast::<u8>(),
                if down { -step } else { step },
                ROWS as u16,
            );
            for at in 0..ROWS {
                let key = row(at).as_ref().expect("made above");
                // SAFETY: the rows stand till the end of the turn, a listed one leaving its list first.
                unsafe { key.join_own(at, cells) };
            }
            // SAFETY: no row changes while the list is read.
            let listed = || -> std::vec::Vec<usize> {
                unsafe { keys.rows_on("shared/key") }
                    .map(|(name, _)| usize::from(name.place().expect("a row").1))
                    .collect()
            };
            assert_eq!(listed(), [3, 2, 1, 0]);
            *row(gone) = None;
            let left: std::vec::Vec<usize> = (0..ROWS).rev().filter(|at| *at != gone).collect();
            assert_eq!(listed(), left, "down {down}, gone {gone}");
            let moved = left[1];
            row(moved).as_ref().expect("a row").leave();
            let key = row(moved).take();
            assert_eq!(listed(), [left[0], left[2]]);
            let elsewhere = (0_u64, key.clone());
            let apart = elsewhere.1.as_ref().expect("cloned");
            // SAFETY: the row stands till the end of the turn, and is listed in no list.
            unsafe { apart.join_own(0, (NonNull::from(&elsewhere).cast(), step, 1)) };
            assert_eq!(listed(), [left[0], left[2]], "of a second table");
            for at in 0..ROWS {
                *row(at) = None;
            }
            assert!(key.as_ref().is_some_and(KeyRef::said_by_none));
            drop((key, elsewhere));
            assert_eq!(keys.counts().used, 0);
        }
    }
}
