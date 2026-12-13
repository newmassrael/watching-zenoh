// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a report of a session's memory is made of: its rows and their sum.
//!
//! A row states a part of what a session holds, the limit that sizes it (its `basis`), how many
//! items it counts and the bytes of one. The engine that opened the session hands its rows out, as
//! it alone knows the layout its open reserved by; a C ABI adds the rows of what it and the process
//! hold beside the session, and reports each row and [`MemoryTotal`], the sum of them all.

use core::ffi::CStr;

/// One part of what a session holds: `count` items of `entry_bytes` each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryRow {
    /// What holds the bytes, NUL-terminated so a C door hands it over as it is.
    pub part: &'static CStr,
    /// The limit, or the build's value, whose number sizes the row; empty for a part every session
    /// has once.
    pub basis: &'static CStr,
    /// How many items the row counts.
    pub count: usize,
    /// The bytes of one item.
    pub entry_bytes: usize,
    /// Whether the build refuses past `count` and past `entry_bytes`, so that the row is a bound
    /// the session cannot pass.
    pub enforced: bool,
}

impl MemoryRow {
    /// The row's bytes: its count times the bytes of one item. `None` past the address space.
    pub const fn total(&self) -> Option<usize> {
        self.count.checked_mul(self.entry_bytes)
    }
}

/// The sum of a report's rows, each added as it is handed out ([`Self::add`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryTotal {
    /// How many rows were added.
    pub rows: usize,
    /// The bytes of the rows together; `None` once a row or the sum is past the address space.
    pub bytes: Option<usize>,
    /// Whether the build refuses past every row added.
    pub enforced: bool,
}

impl MemoryTotal {
    /// The sum of no row.
    pub const NONE: Self = Self {
        rows: 0,
        bytes: Some(0),
        enforced: true,
    };

    /// Add `row`.
    pub fn add(&mut self, row: &MemoryRow) {
        self.rows = self.rows.saturating_add(1);
        self.bytes = self
            .bytes
            .zip(row.total())
            .and_then(|(sum, bytes)| sum.checked_add(bytes));
        self.enforced &= row.enforced;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of `count` items of `entry_bytes`, enforced or not.
    fn row(count: usize, entry_bytes: usize, enforced: bool) -> MemoryRow {
        MemoryRow {
            part: c"a part",
            basis: c"A_LIMIT",
            count,
            entry_bytes,
            enforced,
        }
    }

    /// The sum of `rows`.
    fn sum(rows: &[MemoryRow]) -> MemoryTotal {
        let mut total = MemoryTotal::NONE;
        for row in rows {
            total.add(row);
        }
        total
    }

    /// The total is the sum of each row's count times its entry, and is enforced only where every
    /// row is. Turned red by a row counted once whatever its count, or by one unenforced row passed
    /// over.
    #[test]
    fn the_total_is_the_sum_of_the_rows() {
        assert_eq!(
            sum(&[row(3, 16, true), row(0, 8, true), row(1, 5, true)]),
            MemoryTotal {
                rows: 3,
                bytes: Some(53),
                enforced: true,
            }
        );
        assert!(!sum(&[row(3, 16, false), row(1, 5, true)]).enforced);
        assert_eq!(sum(&[]), MemoryTotal::NONE);
    }

    /// A row past the address space, and a sum past it, leave the report no total, whatever comes
    /// after. Turned red by a sum that saturates or that starts again.
    #[test]
    fn a_sum_past_the_address_space_is_no_total() {
        assert_eq!(row(usize::MAX, 2, true).total(), None);
        assert_eq!(
            sum(&[row(usize::MAX, 2, true), row(1, 1, true)]).bytes,
            None
        );
        assert_eq!(
            sum(&[row(usize::MAX, 1, true), row(1, 1, true)]).bytes,
            None
        );
    }
}
