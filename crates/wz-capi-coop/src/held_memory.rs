// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's open took of memory, part by part ([`rows`]): the rows a C ABI reports
//! (`memory-rows`, `Session::memory_rows`). A session keeps nothing for it but where its plan is
//! read again from (`arena::PlanAgain`), so the open writes no row for a report that may never be
//! asked.
//!
//! The open takes one block (`crate::image`): the state and the engine, the rows of the
//! application's tables, whose number is the build's, and the arena its plan laid out. Each part is
//! read from what laid it out: the block's bytes from the layout it goes back with, the tables'
//! rows from their description (`app_table`), the arena's from the plan's own rows. What is left
//! of the block is the row of the session's state, so the rows of the block add up to it whatever
//! the build lays out, and a table counted by anything but its own layout shows as a state of
//! another size. Where the block's memory gives each link over a program's transport its queues as
//! the link takes its row, those are the one row outside the block.
//!
//! Where that block's memory commits its pages in parts (`commit-rows`), the rows are what is reserved,
//! and the bytes of them not committed yet are told apart (`Session::waiting_bytes`).

use core::ffi::CStr;

use wz_capi_port::EngineCallbacks;
use wz_session_core::bounded::RowCount;
use wz_session_core::session_memory::MemoryRow;

use crate::arena::{ArenaPart, ArenaRow, OpenRows, ROWS_BESIDE};
use crate::engine::{app_table, AfterArena};
use wz_session_core::byte_cells::LentByteCells;

/// The tables of the application's half of a session, each by the count its rows are lent under.
const TABLES: [RowCount; 7] = [
    RowCount::Keyexprs,
    RowCount::Subscribers,
    RowCount::EntityRows,
    RowCount::WriteFilters,
    RowCount::PendingGets,
    RowCount::HeldReplies,
    RowCount::DeclWatchers,
];

/// What the rows `count` counts hold, and the limits that size them.
const fn table_names(count: RowCount) -> (&'static CStr, &'static CStr) {
    match count {
        RowCount::Keyexprs => (c"declared key expressions", c"MAX_DECLARED_KEYEXPRS"),
        RowCount::Subscribers => (c"subscribers", c"MAX_SUBSCRIPTIONS"),
        RowCount::EntityRows => (
            c"subscribers, queryables, tokens and listeners",
            c"MAX_SUBSCRIPTIONS + MAX_LIVELINESS_SUBSCRIPTIONS + MAX_LOCAL_TOKENS + MAX_QUERYABLES + MAX_HISTORY_QUERYABLES + MAX_MATCHING_LISTENERS",
        ),
        RowCount::WriteFilters => (
            c"write filters",
            c"MAX_PUBLISHERS + MAX_QUERIERS + MAX_MATCHING_LISTENERS",
        ),
        RowCount::PendingGets => (
            c"pending queries",
            c"MAX_PENDING_QUERIES + MAX_PENDING_LIVELINESS_GETS",
        ),
        RowCount::HeldReplies => (c"held replies", c"MAX_PENDING_REPLIES"),
        RowCount::DeclWatchers => (c"declaration watchers", c"MAX_DECL_OBSERVERS"),
        _ => (c"other rows", c""),
    }
}

/// A row of `count` items of `entry_bytes`: every count is one the engine refuses past.
const fn row_of(
    (part, basis): (&'static CStr, &'static CStr),
    count: usize,
    entry_bytes: usize,
) -> MemoryRow {
    MemoryRow {
        part,
        basis,
        count,
        entry_bytes,
        enforced: true,
    }
}

/// [`row_of`] a row of the session's plan.
const fn laid_row(row: &ArenaRow) -> MemoryRow {
    row_of(row.name.names(), row.count, row.entry_bytes)
}

/// The row of the block's bytes no other row states: the state, the engine and what aligning the
/// parts leaves between them.
const fn state_row(bytes: usize) -> MemoryRow {
    row_of((c"session state", c""), 1, bytes)
}

/// The row of the session's keys, `bytes` of them, which no plan of an arena counts.
const fn key_row(bytes: usize) -> MemoryRow {
    row_of((c"session keys", c"KEY_ARENA_BYTES"), bytes, 1)
}

/// The rows of the block the build lays out whatever the open's config says: the tables of the
/// application's half of callback set `Abi`, none of a count or a size of zero where the build
/// keeps that table. A constant, so a report walks no description. The session's keys are
/// the open's limit's ([`key_row`]).
const fn build_rows<Abi: EngineCallbacks>() -> [MemoryRow; TABLES.len()] {
    let mut rows = [row_of((c"", c""), 0, 0); TABLES.len()];
    let mut at = 0;
    while let (Some((_, [table, ..])), Some((_, [row, ..]))) =
        (TABLES.split_at_checked(at), rows.split_at_mut_checked(at))
    {
        let (count, entry_bytes) = app_table::<Abi>(*table);
        *row = row_of(table_names(*table), count, entry_bytes);
        at = at.saturating_add(1);
    }
    rows
}

/// What a report reads of its session beside the plan.
pub(crate) struct BlockTaken {
    /// The bytes of the session's block.
    pub(crate) bytes: usize,
    /// The bytes of the keys' blocks among them.
    pub(crate) keys: usize,
    /// Whether the memory the block came from gives each link over a program's transport past the
    /// first its queue apart from it.
    #[cfg(wz_queues_parted)]
    pub(crate) queues_apart: bool,
}

/// Hand `each` every row of the session whose open took `taken` by `plan`: the rows of its block, the
/// state's first, and then the queues that lie apart from it.
pub(crate) fn rows<Abi: EngineCallbacks>(
    plan: &OpenRows,
    taken: &BlockTaken,
    each: &mut dyn FnMut(MemoryRow),
) {
    #[cfg(wz_queues_parted)]
    let (queue_links, queue_bytes) = if taken.queues_apart {
        plan.places().program_links().further()
    } else {
        (0, 0)
    };
    // The row of the plan that lies outside the block.
    #[cfg(wz_queues_parted)]
    let outside = (queue_links != 0).then_some(ArenaPart::FurtherLinkQueues);
    #[cfg(not(wz_queues_parted))]
    let outside = None;
    let mut left = taken.bytes;
    parts::<Abi>(plan, taken.keys, outside, &mut |row| {
        left = left.saturating_sub(row.total().unwrap_or(usize::MAX));
    });
    each(state_row(left));
    parts::<Abi>(plan, taken.keys, outside, each);
    #[cfg(wz_queues_parted)]
    if queue_links != 0 {
        each(row_of(
            ArenaPart::FurtherLinkQueues.names(),
            queue_links,
            queue_bytes,
        ));
    }
}

/// Hand `each` the parts of the block beside the state, in the order they lie in it: the rows of
/// `plan` but the one that lies `outside`, then the application's rows, those of tables that lie
/// beside one another each as if apart and the places they leave unused before them, and then the
/// `keys` bytes of the keys.
fn parts<Abi: EngineCallbacks>(
    plan: &OpenRows,
    keys: usize,
    outside: Option<ArenaPart>,
    each: &mut dyn FnMut(MemoryRow),
) {
    // A table's links lie in its body beside its cells, which its row counts alone.
    let mut links = 0usize;
    for row in plan.rows().filter(|row| Some(row.name) != outside) {
        if row.name.is_table() {
            links = links.saturating_add(LentByteCells::links_bytes(row.count));
        }
        each(laid_row(&row));
    }
    if links != 0 {
        each(row_of((c"table links", c""), links, 1));
    }
    if ROWS_BESIDE {
        each(row_of(
            (c"places between tables", c""),
            AfterArena::<Abi>::UNUSED,
            1,
        ));
    }
    let built: &'static [MemoryRow] = const { &build_rows::<Abi>() };
    for row in built {
        if row.count != 0 && row.entry_bytes != 0 {
            each(*row);
        }
    }
    each(key_row(keys));
}
