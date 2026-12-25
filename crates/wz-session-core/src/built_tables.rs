// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tables a test makes, of the policy its build has. A build that refuses the growable policy's
//! tables (`heap-tables-refused`, which the C library's final build names) makes them of the
//! static policy, bounded as that library's lent tables are; every other build makes them of its
//! [`Profile`](crate::bounded::Profile).
//! A test that reads the growable policy's own behaviour names that policy and is built only
//! where the build keeps it.

use crate::session_tables::{RowCallbacks, SessionTables, TableRows};

/// The policy the build's own tables are of.
#[cfg(not(all(feature = "alloc", feature = "heap-tables-refused")))]
pub(crate) type Built = crate::bounded::Profile;
/// The policy the build's own tables are of: the growable one is refused, so the static one.
#[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
pub(crate) type Built = crate::bounded::Static;

/// Every table at the build's bound, for a test to lower one of.
pub(crate) fn rows() -> TableRows {
    TableRows::BUILD
}

/// Tables of no rows of the build's policy, as the build's open makes them: on a policy that
/// enforces a bound, held to every table's build bound, as such an open holds its tables to the
/// rows its limits resolved; on the growable one, bound by the allocator alone.
pub(crate) fn of_build<F: RowCallbacks>() -> SessionTables<F, Built> {
    let mut tables = SessionTables::new();
    if <Built as crate::bounded::Storage>::ENFORCES_CAPACITY {
        tables.limit_to(&rows());
    }
    tables
}
