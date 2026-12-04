// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's table lent together with the one key handle of the set that holds it.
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

/// A table whose rows are lent its owner's key handle on every operation that reaches them.
pub trait KeyedTable {
    /// The handle its owner lends it: the policy's [`Storage::Keys`](crate::bounded::Storage::Keys).
    type Keys;
}

/// The handle of the policies whose rows keep their own keys: one for every table.
const INLINE: &InlineKeys = &InlineKeys;

/// A peer's table to read, lent with its owner's key handle.
pub struct TableView<'a, T: KeyedTable + ?Sized> {
    table: &'a T,
    keys: &'a T::Keys,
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
    /// `table` lent `keys`, the handle of the owner that holds it.
    pub(crate) fn new(table: &'a T, keys: &'a T::Keys) -> Self {
        Self { table, keys }
    }

    /// The table and its owner's handle, for the operation the view lends.
    pub(crate) fn parts(self) -> (&'a T, &'a T::Keys) {
        (self.table, self.keys)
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

/// A peer's table to write, lent with its owner's key handle. It lends the table to read only:
/// written in place, it could be swapped for another owner's.
pub struct TableViewMut<'a, T: KeyedTable + ?Sized> {
    table: &'a mut T,
    keys: &'a T::Keys,
}

impl<T: KeyedTable + ?Sized> Deref for TableViewMut<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.table
    }
}

impl<'a, T: KeyedTable + ?Sized> TableViewMut<'a, T> {
    /// `table` lent `keys`, the handle of the owner that holds it.
    pub(crate) fn new(table: &'a mut T, keys: &'a T::Keys) -> Self {
        Self { table, keys }
    }

    /// The table and its owner's handle, for the operation the view lends.
    pub(crate) fn parts(&mut self) -> (&mut T, &'a T::Keys) {
        (&mut *self.table, self.keys)
    }

    /// [`Self::parts`] for the whole of the view's lend.
    pub(crate) fn into_parts(self) -> (&'a mut T, &'a T::Keys) {
        (self.table, self.keys)
    }

    /// The table to read, lent the same handle.
    pub fn shared(&self) -> TableView<'_, T> {
        TableView::new(self.table, self.keys)
    }

    /// [`Self::shared`] for the whole of the view's lend.
    pub fn into_shared(self) -> TableView<'a, T> {
        TableView::new(self.table, self.keys)
    }

    /// The view again, for a shorter lend: what a call that takes the view by value is handed.
    pub fn reborrow(&mut self) -> TableViewMut<'_, T> {
        TableViewMut::new(self.table, self.keys)
    }
}

impl<'a, T: KeyedTable<Keys = InlineKeys> + ?Sized> TableViewMut<'a, T> {
    /// `table` of a policy whose rows keep their own keys, which any owner lends alike.
    pub fn inline(table: &'a mut T) -> Self {
        Self::new(table, INLINE)
    }
}
