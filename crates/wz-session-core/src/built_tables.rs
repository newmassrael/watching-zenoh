// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tables a test makes, of the policy its build has. A build that refuses the growable policy's
//! tables (`heap-tables-refused`, which the C library's final build names) makes them of the
//! region policy, as that library's are: their rows and their keys lie apart, laid out where they
//! stay, and what a test holds and moves is their handles, however many rows the build bounds them
//! to. Every other build makes them of its [`Profile`](crate::bounded::Profile).
//! A test that reads the growable policy's own behaviour names that policy and is built only
//! where the build keeps it.
//!
//! A test holds its tables by a pointer whatever the policy ([`of_build`]): the fixed policy keeps
//! every row inline, and a test thread's stack holds few such sets in the debug profile, whose every
//! move of one is a copy of its own.

use std::boxed::Box;

use crate::session_tables::{RowCallbacks, SessionTables, TableRows};

/// The policy the build's own tables are of.
#[cfg(not(all(feature = "alloc", feature = "heap-tables-refused")))]
pub(crate) type Built = crate::bounded::Profile;
/// The policy the build's own tables are of: the growable one is refused, so the region one.
#[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
pub(crate) type Built = crate::bounded::Region;

/// Every table at the build's bound, for a test to lower one of.
pub(crate) fn rows() -> TableRows {
    TableRows::BUILD
}

/// Tables of no rows of the build's policy, as the build's open makes them: on a policy that
/// enforces a bound, held to every table's build bound, as such an open holds its tables to the
/// rows its limits resolved; on the growable one, bound by the allocator alone.
#[cfg(not(all(feature = "alloc", feature = "heap-tables-refused")))]
pub(crate) fn of_build<F: RowCallbacks>() -> Box<SessionTables<F, Built>> {
    #[cfg(feature = "alloc")]
    let mut tables = Box::new(SessionTables::new());
    #[cfg(not(feature = "alloc"))]
    let mut tables: Box<SessionTables<F, Built>> = zeroed();
    if <Built as crate::bounded::Storage>::ENFORCES_CAPACITY {
        tables.limit_to(&rows());
    }
    tables
}

/// Tables of no rows of the build's policy, held to every table's build bound and keeping at most
/// the build's near bytes of keys, their rows and keys in memory the test process leaks.
#[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
pub(crate) fn of_build<F: RowCallbacks>() -> Box<SessionTables<F, Built>> {
    use crate::session_tables::tests::{placed, PLACED_KEY_BYTES};
    Box::new(placed(&rows(), PLACED_KEY_BYTES).0)
}

/// Tables that hold no row, made where they stay: on no stack.
#[cfg(not(feature = "alloc"))]
fn zeroed<T: crate::bounded::ZeroEmpty>() -> Box<T> {
    let layout = std::alloc::Layout::new::<T>();
    assert_ne!(layout.size(), 0, "tables of some bytes");
    // SAFETY: the layout is of some bytes; a value of the type of all zero bytes is valid
    // (`ZeroEmpty`), and the block is the global allocator's at that type's layout, as a box's is.
    unsafe {
        let place = std::alloc::alloc_zeroed(layout).cast::<T>();
        assert!(!place.is_null(), "the test allocator answers");
        Box::from_raw(place)
    }
}

/// Tables a holder that names them by their type alone is made with ([`of_build`]).
pub(crate) trait OfBuild {
    fn of_build() -> Self;
}

impl<F: RowCallbacks> OfBuild for SessionTables<F, Built> {
    fn of_build() -> Self {
        *of_build()
    }
}

#[cfg(all(test, feature = "alloc", feature = "heap-tables-refused"))]
mod tests {
    use super::*;
    use crate::bounded::Static;
    use crate::session_tables::tests::Calls;

    /// What a test of the C library's build holds of its tables is their handles: a small part of
    /// tables that keep every row in themselves, which two or three frames of a test in the debug
    /// profile fill a test thread's stack with. Turned red by a policy of the build's test tables
    /// that keeps its rows inline.
    #[test]
    fn the_tables_a_test_holds_keep_no_row_in_themselves() {
        let held = core::mem::size_of::<SessionTables<Calls, Built>>();
        let inline = core::mem::size_of::<SessionTables<Calls, Static>>();
        assert!(held < inline / 16, "{held} of {inline} bytes");
    }
}
