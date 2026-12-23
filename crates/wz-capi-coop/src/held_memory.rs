// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's open took of memory, part by part ([`HeldMemory`]): the rows a C ABI reports
//! (`memory-rows`, `Session::memory_rows`).
//!
//! # A session whose tables are placed at the open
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
//! and the bytes of them not committed yet are told apart ([`HeldMemory::waiting_bytes`]).
//!
//! # A session whose tables take their memory on use
//!
//! The open takes the block of the state and the engine alone, and the rest is taken as it is
//! used: the report states the most each table, each link's buffers and each of the ABI's places
//! take under the counts the open resolved. What a peer's declarations take is not among them, as
//! it is the peer's doing and not of the session's own rows.

use core::ffi::CStr;

use wz_capi_port::EngineCallbacks;
use wz_session_core::bounded::RowCount;
use wz_session_core::session_memory::MemoryRow;

use crate::arena::ArenaRow;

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

/// The row of the session's keys, `bytes` of them, where they take their blocks of their own.
#[cfg(wz_on_use)]
const fn key_row(bytes: usize) -> MemoryRow {
    row_of((c"session keys", c"KEY_ARENA_BYTES"), bytes, 1)
}

#[cfg(not(wz_on_use))]
pub(crate) use placed::HeldMemory;
#[cfg(wz_on_use)]
pub(crate) use taken_on_use::HeldMemory;

/// What a session whose tables are placed at its open keeps of its block's layout.
#[cfg(not(wz_on_use))]
mod placed {
    use super::*;
    use crate::arena::{ArenaPart, ListedRows, RegionPlan, ARENA_ROWS, ROWS_BESIDE};
    use crate::engine::{app_table, AfterArena};
    use core::ptr::addr_of_mut;
    use wz_session_core::byte_cells::LentByteCells;

    /// The rows of the block the build lays out whatever the open's config says: the tables of the
    /// application's half of callback set `Abi`, none of a count or a size of zero where the build
    /// keeps that table. A constant, so a report walks no description. The session's keys are a
    /// row of the arena's plan (`ArenaPart::SessionKeys`).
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

    /// The bytes of the session's block, and the rows of the plan its arena was laid out by, the
    /// first `laid` of the list.
    pub(crate) struct HeldMemory {
        block: usize,
        rows: ListedRows<ARENA_ROWS>,
        laid: usize,
        /// The rows that hold a link's queues and the bytes of one row's, where the memory the
        /// block came from gives each link its own.
        #[cfg(feature = "app-transport")]
        queues_apart: Option<(usize, usize)>,
        /// The account of the block's pages, where its memory commits them in parts.
        #[cfg(wz_rows_late)]
        late: Option<wz_heap::late_commit::LateRef>,
    }

    impl HeldMemory {
        /// Write at `at` what the open of a block of `block` bytes laid out by `plan` took, the queues
        /// of the links over a program's transport taken apart from it where `per_link`: the plan's
        /// list copied where it lies, so the open's frame holds no table of the rows.
        ///
        /// # Safety
        /// `at` is valid for writes of a `Self` and aligned for it; `late` is of the block the
        /// session holds for as long as it holds this.
        pub(crate) unsafe fn write_at(
            at: *mut Self,
            block: usize,
            plan: &RegionPlan,
            #[cfg(feature = "app-transport")] per_link: bool,
            #[cfg(wz_rows_late)] late: Option<wz_heap::late_commit::LateRef>,
        ) {
            #[cfg(feature = "app-transport")]
            let apart = per_link.then(|| plan.transport().queues_apart()).flatten();
            let (rows, laid) = plan.listed();
            // SAFETY: the caller's: each field is written once through a pointer to it, inside the
            // value `at` is valid for, the list before it is read there.
            unsafe {
                addr_of_mut!((*at).block).write(block);
                addr_of_mut!((*at).laid).write(laid);
                #[cfg(wz_rows_late)]
                addr_of_mut!((*at).late).write(late);
                let held = addr_of_mut!((*at).rows);
                held.copy_from_nonoverlapping(rows, 1);
                #[cfg(feature = "app-transport")]
                {
                    // The block holds the table of the links' rows and no queue of them.
                    if let Some((table, _, _)) = apart {
                        (&mut *held).resize(ArenaPart::ProgramLinkQueues, table);
                    }
                    addr_of_mut!((*at).queues_apart)
                        .write(apart.map(|(_, links, queues)| (links, queues)));
                }
            }
        }

        /// The bytes of the block reserved and not committed yet: the rows past each table's
        /// guaranteed count no slot has reached. None where the block was committed whole.
        pub(crate) fn waiting_bytes(&self) -> usize {
            #[cfg(wz_rows_late)]
            if let Some(late) = &self.late {
                return late.block().waiting();
            }
            0
        }

        /// Hand `each` the parts of the block beside the state, in the order they lie in it: the
        /// arena's, then the application's rows, those of tables that lie beside one another each
        /// as if apart and the places they leave unused before them, and then the keys.
        fn parts<Abi: EngineCallbacks>(&self, each: &mut dyn FnMut(MemoryRow)) {
            // A table's links lie in its body beside its cells, which its row counts alone.
            let mut links = 0usize;
            let mut keys = None;
            for row in self.rows.in_place(self.laid) {
                if matches!(row.name, ArenaPart::SessionKeys) {
                    keys = Some(laid_row(&row));
                    continue;
                }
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
            if let Some(keys) = keys {
                each(keys);
            }
        }

        /// Hand `each` every row of the session's, the rows of its block first.
        pub(crate) fn rows<Abi: EngineCallbacks>(&self, each: &mut dyn FnMut(MemoryRow)) {
            let mut left = self.block;
            self.parts::<Abi>(&mut |row| {
                left = left.saturating_sub(row.total().unwrap_or(usize::MAX));
            });
            each(state_row(left));
            self.parts::<Abi>(each);
            #[cfg(feature = "app-transport")]
            if let Some((links, queues)) = self.queues_apart {
                let names = (
                    c"program link queues",
                    ArenaPart::ProgramLinkQueues.names().1,
                );
                each(row_of(names, links, queues));
            }
        }
    }
}

/// What a session whose tables take their memory on use keeps of the counts they take it under.
#[cfg(wz_on_use)]
mod taken_on_use {
    use super::*;
    use crate::arena::{ArenaPart, ArenaRefused, RegionPlan, TransportRows};
    use crate::engine::{watcher_row_bytes, CoopTables};
    use wz_capi_port::{AbiPlaces, KindRows};
    use wz_session_core::bounded::RowCounts;
    use wz_session_core::limits::SessionLimits;

    /// The bytes of the session's block, and the counts its plan resolved.
    pub(crate) struct HeldMemory {
        block: usize,
        tables: RowCounts,
        kinds: KindRows,
        key_bytes: usize,
        transport: TransportRows,
        faces: (usize, usize),
    }

    impl HeldMemory {
        /// What the open of a block of `block` bytes counted by `plan` and, under its `limits`,
        /// the ABI's places by `kinds`: its lists of watchers
        /// held to `watchers` rows each, and each face it holds kept in `face_bytes`.
        pub(crate) fn of<Abi: EngineCallbacks>(
            block: usize,
            plan: &RegionPlan,
            kinds: KindRows,
            limits: &SessionLimits,
            watchers: usize,
            face_bytes: usize,
        ) -> Result<Self, ArenaRefused> {
            Ok(Self {
                block,
                tables: CoopTables::<Abi>::row_counts(&crate::arena::of_limits!(
                    crate::arena::table_rows,
                    limits
                )?)
                .with(RowCount::DeclWatchers, watchers),
                kinds,
                key_bytes: crate::arena::of_limits!(crate::arena::key_bytes, limits)?,
                transport: *plan.transport(),
                faces: (plan.face_sets(), face_bytes),
            })
        }

        /// No byte of the session's one block waits for a commit: it holds no table.
        pub(crate) fn waiting_bytes(&self) -> usize {
            0
        }

        /// Hand `each` every row of the session's, its block first.
        pub(crate) fn rows<Abi: EngineCallbacks>(&self, each: &mut dyn FnMut(MemoryRow)) {
            each(state_row(self.block));
            let mut counted = |row: MemoryRow| {
                if row.count != 0 && row.entry_bytes != 0 {
                    each(row);
                }
            };
            for table in TABLES {
                // The one table of entities holds the subscribers' rows with the rest.
                let bytes = match table {
                    RowCount::Subscribers => 0,
                    RowCount::DeclWatchers => watcher_row_bytes::<Abi>(),
                    table => CoopTables::<Abi>::row_bytes(table),
                };
                counted(row_of(table_names(table), self.tables.rows(table), bytes));
            }
            counted(key_row(self.key_bytes));
            self.transport
                .taken_on_use(&mut |row| counted(laid_row(&row)));
            let (faces, face_bytes) = self.faces;
            counted(row_of(ArenaPart::FaceRows.names(), faces, face_bytes));
            for places in <Abi::Places as AbiPlaces>::ROWS {
                counted(row_of(
                    ArenaPart::AbiPlaces(places.per).names(),
                    places.count(&self.kinds),
                    places.bytes(&self.kinds),
                ));
            }
        }
    }
}
