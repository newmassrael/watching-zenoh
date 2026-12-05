// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's table lent together with what the set that holds it lends every table: its one key
//! handle and the link of its face ([`SetLent`]).
//!
//! The rows a peer's table keeps lie where its set's key handle says ([`Storage::Keys`]), so every
//! operation that reaches them is lent that handle. A table lent another set's handle would read
//! and give back rows in a space that is not theirs. Outside this crate the pair is therefore
//! made only by what holds both: the set (`PeerTables`) and the registries that keep one
//! peer's table with its handle. A policy whose handle names no space ([`InlineKeys`]) pairs any
//! table, as there is nothing to mistake.
//!
//! The set lends the pair and keeps its tables and its handle to itself, so no caller lends a
//! table another set's handle, nor moves a table that holds rows out from under its handle
//! (`PeerTables::subscribers` shows both refused).
//!
//! [`Storage::Keys`]: crate::bounded::Storage::Keys

use core::ops::Deref;

use crate::bounded::InlineKeys;
use crate::link_restriction::FaceLink;

/// A table whose rows are lent its owner's key handle on every operation that reaches them.
pub trait KeyedTable {
    /// The handle its owner lends it: the policy's [`Storage::Keys`](crate::bounded::Storage::Keys).
    type Keys;
}

/// The handle of the policies whose rows keep their own keys: one for every table.
const INLINE: &InlineKeys = &InlineKeys;

/// What a set lends each of its tables on every operation: its one key handle (`K`, the policy's
/// [`Storage::Keys`](crate::bounded::Storage::Keys)) and the link of the face whose tables they
/// are, which what a peer's entity is told through reads. The set holds both once and lends them
/// together, so no table keeps a copy of either.
pub struct SetLent<'a, K> {
    keys: &'a K,
    face: FaceLink,
}

impl<K> Clone for SetLent<'_, K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for SetLent<'_, K> {}

impl<'a, K> SetLent<'a, K> {
    /// The set's key handle `keys` and the link of its face `face`.
    pub(crate) const fn new(keys: &'a K, face: FaceLink) -> Self {
        Self { keys, face }
    }

    /// What an owner that is no face's set lends (a registry that keeps one peer's table with its
    /// handle): its handle, and a face that names no link.
    const fn unlinked(keys: &'a K) -> Self {
        Self::new(keys, FaceLink::UNNAMED)
    }

    /// The set's key handle, for an operation that reaches rows and reads no face.
    pub(crate) const fn keys(self) -> &'a K {
        self.keys
    }

    /// The set's key handle and the link of its face, for an operation that reads both.
    pub(crate) const fn parts(self) -> (&'a K, FaceLink) {
        (self.keys(), self.face)
    }
}

/// A peer's table to read, lent with what its owner lends ([`SetLent`]).
pub struct TableView<'a, T: KeyedTable + ?Sized> {
    table: &'a T,
    lent: SetLent<'a, T::Keys>,
}

impl<T: KeyedTable + ?Sized> Clone for TableView<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: KeyedTable + ?Sized> Copy for TableView<'_, T> {}

impl<T: KeyedTable + ?Sized> Deref for TableView<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.table
    }
}

impl<'a, T: KeyedTable + ?Sized> TableView<'a, T> {
    /// `table` lent `keys`, the handle of the owner that holds it, by an owner that is no face's
    /// set.
    pub(crate) fn new(table: &'a T, keys: &'a T::Keys) -> Self {
        Self::from_set(table, SetLent::unlinked(keys))
    }

    /// `table` lent what its set lends.
    pub(crate) fn from_set(table: &'a T, lent: SetLent<'a, T::Keys>) -> Self {
        Self { table, lent }
    }

    /// The table and its owner's handle, for the operation the view lends.
    pub(crate) fn parts(self) -> (&'a T, &'a T::Keys) {
        (self.table, self.lent.keys)
    }

    /// What the view's owner lends, to lend another of its tables.
    pub(crate) fn lent(self) -> SetLent<'a, T::Keys> {
        self.lent
    }

    /// The table itself, for as long as the view: what of it reaches no row.
    pub fn table(self) -> &'a T {
        self.table
    }
}

impl<'a, T: KeyedTable<Keys = InlineKeys> + ?Sized> TableView<'a, T> {
    /// `table` of a policy whose rows keep their own keys, which any owner lends alike.
    pub fn inline(table: &'a T) -> Self {
        Self::new(table, INLINE)
    }
}

/// A peer's table to write, lent with what its owner lends ([`SetLent`]). It lends the table to
/// read only: written in place, it could be swapped for another owner's.
pub struct TableViewMut<'a, T: KeyedTable + ?Sized> {
    table: &'a mut T,
    lent: SetLent<'a, T::Keys>,
}

impl<T: KeyedTable + ?Sized> Deref for TableViewMut<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.table
    }
}

impl<'a, T: KeyedTable + ?Sized> TableViewMut<'a, T> {
    /// `table` lent `keys`, the handle of the owner that holds it, by an owner that is no face's
    /// set.
    pub(crate) fn new(table: &'a mut T, keys: &'a T::Keys) -> Self {
        Self::from_set(table, SetLent::unlinked(keys))
    }

    /// `table` lent what its set lends.
    pub(crate) fn from_set(table: &'a mut T, lent: SetLent<'a, T::Keys>) -> Self {
        Self { table, lent }
    }

    /// The table and its owner's handle, for the operation the view lends.
    pub(crate) fn parts(&mut self) -> (&mut T, &'a T::Keys) {
        (&mut *self.table, self.lent.keys)
    }

    /// The table and all its owner lends, for the whole of the view's lend.
    pub(crate) fn into_lent(self) -> (&'a mut T, SetLent<'a, T::Keys>) {
        (self.table, self.lent)
    }

    /// [`Self::parts`] with all its owner lends.
    pub(crate) fn lent_parts(&mut self) -> (&mut T, SetLent<'a, T::Keys>) {
        (&mut *self.table, self.lent)
    }

    /// The table to read, lent the same.
    pub fn shared(&self) -> TableView<'_, T> {
        TableView::from_set(self.table, self.lent)
    }

    /// [`Self::shared`] for the whole of the view's lend.
    pub fn into_shared(self) -> TableView<'a, T> {
        TableView::from_set(self.table, self.lent)
    }

    /// The view again, for a shorter lend: what a call that takes the view by value is handed.
    pub fn reborrow(&mut self) -> TableViewMut<'_, T> {
        TableViewMut::from_set(self.table, self.lent)
    }
}

impl<'a, T: KeyedTable<Keys = InlineKeys> + ?Sized> TableViewMut<'a, T> {
    /// `table` of a policy whose rows keep their own keys, which any owner lends alike.
    pub fn inline(table: &'a mut T) -> Self {
        Self::new(table, INLINE)
    }
}
