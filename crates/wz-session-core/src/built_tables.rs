// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tables a test makes as its build makes its own: of the policy the build gives a session's
//! tables, by the constructor the build's open calls. A build that refuses the growable policy's
//! tables (`heap-tables-refused`, which the C library's final build names) makes them of the
//! on-use policy, counted at the build's bound against a key budget of the default limits, as
//! that library's open does; every other build makes them of its [`Profile`](crate::bounded::Profile).
//! A test that reads the growable policy's own behaviour names that policy and is built only
//! where the build keeps it.

use crate::caps;
use crate::session_tables::{RowCallbacks, SessionTables, TableRows, PENDING_GET_ROWS};

/// The policy the build's own tables are of.
#[cfg(not(all(feature = "alloc", feature = "heap-tables-refused")))]
pub(crate) type Built = crate::bounded::Profile;
/// The policy the build's own tables are of: the growable one is refused, so the on-use one.
#[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
pub(crate) type Built = crate::bounded::OnUse;

/// Every table at the build's bound, for a test to lower one of.
pub(crate) fn rows() -> TableRows {
    TableRows {
        keyexprs: caps::MAX_DECLARED_KEYEXPRS,
        subscribers: caps::MAX_SUBSCRIPTIONS,
        queryables: caps::MAX_QUERYABLES,
        history_queryables: caps::MAX_HISTORY_QUERYABLES,
        tokens: caps::MAX_LOCAL_TOKENS,
        liveliness_subscribers: caps::MAX_LIVELINESS_SUBSCRIPTIONS,
        publishers: caps::MAX_PUBLISHERS,
        queriers: caps::MAX_QUERIERS,
        matching_listeners: caps::MAX_MATCHING_LISTENERS,
        key_listeners: caps::MAX_MATCHING_LISTENERS,
        pending_queries: caps::MAX_PENDING_QUERIES,
        pending_snapshots: PENDING_GET_ROWS - caps::MAX_PENDING_QUERIES,
        held_replies: caps::MAX_PENDING_REPLIES,
    }
}

/// The keys of tables counted against a budget of the default limits, which the test leaks so
/// that it outlives the tables and every key of them.
#[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
pub(crate) fn budget_keys() -> crate::on_use::BudgetKeys {
    let limits = crate::limits::SessionLimits::defaults();
    let budget: &'static crate::on_use::KeyBudget = std::boxed::Box::leak(std::boxed::Box::new(
        crate::on_use::KeyBudget::new(limits.key_arena_bytes(), limits.max_keyexpr_bytes_held()),
    ));
    // SAFETY: the budget is leaked, so it neither moves nor goes while the tables and their keys
    // live.
    unsafe { budget.keys() }
}

/// Tables of no rows of the build's policy, as the build's open makes them: on a policy that
/// enforces a bound, held to every table's build bound, as such an open holds its tables to the
/// rows its limits resolved; on the growable one, bound by the allocator alone.
pub(crate) fn of_build<F: RowCallbacks>() -> SessionTables<F, Built> {
    #[cfg(not(all(feature = "alloc", feature = "heap-tables-refused")))]
    {
        let mut tables = SessionTables::new();
        if <Built as crate::bounded::Storage>::ENFORCES_CAPACITY {
            tables.limit_to(&rows());
        }
        tables
    }
    #[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
    {
        SessionTables::counted(budget_keys(), &rows())
    }
}
