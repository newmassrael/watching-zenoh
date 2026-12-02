// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The places of a kind's column ([`KindColumn`](super::KindColumn)) read apart from their row's
//! type: the one module of the table of several kinds that reads a place through a pointer.
//!
//! A column is read through its descriptor, a [`Column`]: where its places lie, how many it has
//! made, and its [`Shape`], the bytes of one place and the one step that knows the row's type,
//! which hands the head of the row a place holds and nothing for a free place. That step is the
//! column's empty-place predicate. A read of a row's head by its place is then one body for every
//! row type and every kind, so a caller that picks a kind's column by the kind as data picks a
//! descriptor, not a copy of the read.
//!
//! A descriptor is made only from a column of the row type its shape was made for, borrowed for as
//! long as the descriptor lives ([`Column::heads`]): what a read hands back has the type the
//! descriptor was made with, and lies where a shared borrow of the column reaches it.
//!
//! What moves a row, the write of one at a free place and its take, is the column's own typed
//! code: a move is of the row's type, so it shares no body across row types.
use core::marker::PhantomData;
use core::ptr::NonNull;

use super::super::{RowColumn, RowsAt};

/// A row of a table of several kinds that keeps, apart from its own kind's fields, what the rows
/// of every kind of the table keep: its head, which a read by place reaches for any kind
/// ([`Column::heads`]).
pub trait Headed {
    /// What the rows of every kind keep.
    type Head;

    /// The row's head.
    fn head(&self) -> &Self::Head;
}

/// What a read of a column's place needs of the column's row type `T`: the bytes of one place, an
/// `Option<T>`, and the step that reads one, handing the place of the part a read reaches, or
/// `None` for a free place.
struct Shape {
    /// The bytes of one place.
    stride: usize,
    /// The part of the row the place holds that this shape's reads reach, `None` for a free place.
    ///
    /// # Safety
    /// The place handed is an `Option<T>` of the shape's row type, aligned and initialized, which
    /// nothing changes while the part handed back is read.
    part: unsafe fn(NonNull<u8>) -> Option<NonNull<u8>>,
}

/// The shape of a row type `T`, as the constant a descriptor names.
struct Shapes<T>(PhantomData<fn() -> T>);

impl<T: Headed> Shapes<T> {
    /// Reads that reach the row's head.
    const HEAD: &'static Shape = &Shape {
        stride: core::mem::size_of::<Option<T>>(),
        part: head_of::<T>,
    };
}

/// The head of the row the place of an `Option<T>` holds, `None` for a free place.
///
/// # Safety
/// As [`Shape::part`]'s.
unsafe fn head_of<T: Headed>(place: NonNull<u8>) -> Option<NonNull<u8>> {
    // SAFETY: the caller's: the place is an initialized `Option<T>`, aligned, unchanged while read.
    let place = unsafe { place.cast::<Option<T>>().as_ref() };
    place.as_ref().map(|row| NonNull::from(row.head()).cast())
}

/// The descriptor of a column whose reads hand an `R`: where its places lie, how many it has made,
/// and the shape of its row type, the column borrowed for `'a`. See the module.
///
/// The invariant every read leans on: `rows` and `len` are those of a column of `Option<T>` places
/// borrowed for `'a` and not changed while it is, `shape` was made for that `T` (`stride` is the
/// size of an `Option<T>`), and the part `shape` reaches is an `R`.
pub(crate) struct Column<'a, R> {
    rows: RowsAt,
    len: usize,
    shape: &'static Shape,
    read: PhantomData<&'a R>,
}

impl<R> Clone for Column<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for Column<'_, R> {}

impl<'a, R> Column<'a, R> {
    /// The descriptor of `places`, whose reads hand the head of each place's row.
    pub(crate) fn heads<T: Headed<Head = R>, C: RowColumn<Option<T>>>(places: &'a C) -> Self {
        Self {
            rows: places.rows_at(),
            len: places.placed(),
            shape: Shapes::<T>::HEAD,
            read: PhantomData,
        }
    }

    /// What a read of the place `at` reaches, when the place holds a row; `None` for a free place
    /// and for a place past the column's.
    pub(crate) fn get(self, at: u16) -> Option<&'a R> {
        let part = self.part_at(usize::from(at))?;
        // SAFETY: the invariant: the part the shape reaches is an `R`, inside a row of the column
        // borrowed for `'a`, which nothing changes while it is borrowed.
        Some(unsafe { part.cast::<R>().as_ref() })
    }

    /// The part of the row at `at` the shape reaches.
    // Out of line: of no row type, the one read by place of every column and every kind.
    #[inline(never)]
    fn part_at(self, at: usize) -> Option<NonNull<u8>> {
        if at >= self.len {
            return None;
        }
        // SAFETY: the invariant: `at` is below the places the column has made, each `stride`
        // bytes, so `row` hands a place of the column, an initialized `Option<T>` of the shape's
        // row type, which the column's borrow keeps unchanged while it is read.
        unsafe { (self.shape.part)(self.rows.row(at, self.shape.stride)) }
    }
}

#[cfg(test)]
mod tests;
