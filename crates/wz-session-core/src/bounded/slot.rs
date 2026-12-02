// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Places proven in bounds once per operation: a branded index over the columns of one table.
//!
//! A table whose length is known only at run time (a table lent at the open) is read by row
//! numbers the code minted itself: a row a scan found, the next row of a chain, a row a record
//! keeps across calls. Read through `get`, every read tests the number against the length again
//! and carries an arm for a row that is not there. Here the test is made once, where an operation
//! takes a row number in ([`Places::admit`]), and every read of a column by the place it hands
//! back is made with no test.
//!
//! The proof is a generative brand (Beingessner, "You can't spell trust without Rust", section
//! 6.3; the `indexing` crate; GhostCell, Yanovski et al., ICFP 2021). [`places`] opens a scope
//! over a length and hands its body a [`Places<'id>`] whose lifetime `'id` no other scope shares:
//! the closure is generic over `'id` and the lifetime is invariant, so a place of one scope does
//! not type-check in another. A [`Branded<'id>`] is a row number the scope admitted, below its
//! length; a [`Column<'_, 'id, T>`] is a slice the scope admitted, at least that long. So a
//! branded place reads every column of its scope in bounds, which is the one `unsafe` read of
//! this module.
//!
//! A row number kept across calls is a [`Place`], which proves nothing: the next operation
//! admits it again, so a place that went stale is refused there as `get` refused it, once per
//! operation rather than once per read. A vacant row is the row's own state (an `Option`), read
//! through its place like any other.

#![deny(clippy::undocumented_unsafe_blocks)]

use core::marker::PhantomData;

/// The brand of one scope of [`places`]. Invariant in `'id`, so the compiler neither shortens
/// nor lengthens it to make the brands of two scopes agree.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Brand<'id>(PhantomData<fn(&'id ()) -> &'id ()>);

impl Brand<'_> {
    const fn new() -> Self {
        Self(PhantomData)
    }
}

/// A row number kept across calls: what a record stores of a row of a table. It proves nothing
/// about the table; an operation admits it ([`Places::admit`]) before it reads a row by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Place(u32);

impl Place {
    /// The place of row `at`.
    pub const fn new(at: u32) -> Self {
        Self(at)
    }

    /// The row number.
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// A row number of the scope `'id`, below its length: it reads every column of the scope with
/// no test. Made only by the scope ([`Places::admit`], [`Places::iter`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Branded<'id> {
    at: u32,
    _brand: Brand<'id>,
}

impl Branded<'_> {
    /// The place to keep across calls.
    pub const fn place(self) -> Place {
        Place(self.at)
    }

    /// The row number.
    pub const fn get(self) -> u32 {
        self.at
    }
}

impl core::fmt::Debug for Branded<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Branded").field(&self.at).finish()
    }
}

/// The length of the columns of the scope `'id`, which admits places and columns to it.
#[derive(Clone, Copy)]
pub struct Places<'id> {
    len: u32,
    brand: Brand<'id>,
}

/// Run `scope` over a table of `len` rows: the places it admits are below `len` and the columns
/// it admits are at least `len` long. A length past `u32::MAX` is read as `u32::MAX`, so the rows
/// past it are admitted to no place.
///
/// A place reads the columns of its own scope:
///
/// ```
/// use wz_session_core::bounded::slot::{places, Place};
/// let rows = [10u8, 20, 30];
/// let read = places(rows.len(), |scope| {
///     let column = scope.column(&rows)?;
///     scope.admit(Place::new(1)).map(|at| *column.at(at))
/// });
/// assert_eq!(read, Some(20));
/// ```
///
/// and no other scope's, whose length may be another:
///
/// ```compile_fail
/// use wz_session_core::bounded::slot::{places, Place};
/// let rows = [10u8, 20, 30];
/// places(3, |outer| {
///     let at = outer.admit(Place::new(2)).unwrap();
///     places(1, |inner| {
///         let column = inner.column(&rows).unwrap();
///         let _ = column.at(at);
///     });
/// });
/// ```
///
/// nor outlive its scope:
///
/// ```compile_fail
/// use wz_session_core::bounded::slot::{places, Place};
/// let at = places(3, |scope| scope.admit(Place::new(0)));
/// ```
#[inline(always)]
pub fn places<R>(len: usize, scope: impl for<'id> FnOnce(Places<'id>) -> R) -> R {
    let len = u32::try_from(len).unwrap_or(u32::MAX);
    scope(Places {
        len,
        brand: Brand::new(),
    })
}

/// Run `scope` over the rows of `rows`, the scope's length theirs: its one column is `rows`.
#[inline(always)]
pub fn over<T, R>(
    rows: &[T],
    scope: impl for<'id> FnOnce(Places<'id>, Column<'_, 'id, T>) -> R,
) -> R {
    let brand = Brand::new();
    scope(
        Places {
            len: u32::try_from(rows.len()).unwrap_or(u32::MAX),
            brand,
        },
        Column {
            rows,
            _brand: brand,
        },
    )
}

/// [`over`], the rows to write.
#[inline(always)]
pub fn over_mut<T, R>(
    rows: &mut [T],
    scope: impl for<'id> FnOnce(Places<'id>, ColumnMut<'_, 'id, T>) -> R,
) -> R {
    let brand = Brand::new();
    scope(
        Places {
            len: u32::try_from(rows.len()).unwrap_or(u32::MAX),
            brand,
        },
        ColumnMut {
            rows,
            _brand: brand,
        },
    )
}

impl<'id> Places<'id> {
    /// The rows of the scope.
    pub const fn len(self) -> usize {
        self.len as usize
    }

    /// Whether the scope has no row, and so admits no place.
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }

    /// `place`, admitted to the scope: `None` at or past its length, which is where a stale
    /// place, a place of another table and a chain's end are refused.
    #[inline(always)]
    pub fn admit(self, place: Place) -> Option<Branded<'id>> {
        (place.0 < self.len).then_some(Branded {
            at: place.0,
            _brand: self.brand,
        })
    }

    /// Every place of the scope, in order.
    pub fn iter(self) -> impl DoubleEndedIterator<Item = Branded<'id>> + ExactSizeIterator {
        let brand = self.brand;
        (0..self.len).map(move |at| Branded { at, _brand: brand })
    }

    /// `rows` as a column of the scope: `None` when it is shorter than the scope.
    #[inline(always)]
    pub fn column<'a, T>(self, rows: &'a [T]) -> Option<Column<'a, 'id, T>> {
        (rows.len() >= self.len()).then_some(Column {
            rows,
            _brand: self.brand,
        })
    }

    /// `rows` as a column of the scope to write: `None` when it is shorter than the scope.
    #[inline(always)]
    pub fn column_mut<'a, T>(self, rows: &'a mut [T]) -> Option<ColumnMut<'a, 'id, T>> {
        (rows.len() >= self.len()).then_some(ColumnMut {
            rows,
            _brand: self.brand,
        })
    }
}

/// A slice at least as long as the scope `'id`: read by a place of the scope with no test.
pub struct Column<'a, 'id, T> {
    rows: &'a [T],
    _brand: Brand<'id>,
}

impl<T> Clone for Column<'_, '_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Column<'_, '_, T> {}

impl<'a, 'id, T> Column<'a, 'id, T> {
    /// The row at `at`.
    #[inline(always)]
    pub fn at(self, at: Branded<'id>) -> &'a T {
        // SAFETY: `at` was admitted below the length of the scope `'id` (`Places::admit`,
        // `Places::iter`), and this column was admitted at least that long (`Places::column`);
        // the brand `'id` is the one scope's alone, so both are of the same scope and the row is
        // in the slice.
        unsafe { self.rows.get_unchecked(at.at as usize) }
    }
}

/// A slice at least as long as the scope `'id`, to write: read and written by a place of the scope
/// with no test.
pub struct ColumnMut<'a, 'id, T> {
    rows: &'a mut [T],
    _brand: Brand<'id>,
}

impl<'id, T> ColumnMut<'_, 'id, T> {
    /// The column, to read.
    #[inline(always)]
    pub fn as_column(&self) -> Column<'_, 'id, T> {
        Column {
            rows: self.rows,
            _brand: self._brand,
        }
    }

    /// The row at `at`.
    #[inline(always)]
    pub fn at(&self, at: Branded<'id>) -> &T {
        // SAFETY: as `Column::at`: `at` is below the scope's length and this slice at least that
        // long, both of the one scope `'id`.
        unsafe { self.rows.get_unchecked(at.at as usize) }
    }

    /// The row at `at`, to write.
    #[inline(always)]
    pub fn at_mut(&mut self, at: Branded<'id>) -> &mut T {
        // SAFETY: as `Column::at`, borrowed mutably through `self`, which holds the slice alone.
        unsafe { self.rows.get_unchecked_mut(at.at as usize) }
    }
}

#[cfg(test)]
mod tests;
