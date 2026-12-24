// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of the engine's own tables that no open writes: the periodic jobs, the queries waited
//! for, the lists published and the operations' plans. Each table's head lies in the engine, among
//! the fields every open writes; its rows are written as they are first used.
//!
//! Where the session's block is the system's pages (`wz_rows_apart`) the rows are one row of the
//! session's arena (`ArenaPlan::lay_engine_rows`), in the part the open leaves as it was taken, so
//! the fields the open writes stand together and hold no page for a table nobody uses. Everywhere
//! else a table holds its rows itself: an image with no pages saves nothing by a row apart, and
//! would keep a pointer for each table.

#[cfg(not(wz_rows_apart))]
use core::marker::PhantomData;

use wz_session_core::bounded::BoundedVec;
#[cfg(wz_rows_apart)]
use wz_session_core::bounded::{Arena, At, Laid, UnmadeTable};

/// How the engine's own tables hold their rows: lent.
#[cfg(wz_rows_apart)]
pub(super) type RowsHeld = wz_session_core::bounded::Lent;
/// How the engine's own tables hold their rows: in the table.
#[cfg(not(wz_rows_apart))]
pub(super) type RowsHeld = wz_session_core::bounded::Static;

/// A table of the engine's own of at most `N` rows of `T`.
pub(super) type EngineTable<T, const N: usize> = BoundedVec<T, N, RowsHeld>;

/// The rows of one table, with no table made over them yet: the maker of the table's head takes
/// them and writes none.
pub(super) struct TableRows<T, const N: usize> {
    #[cfg(wz_rows_apart)]
    rows: UnmadeTable<T, N>,
    /// The table will hold its rows itself.
    #[cfg(not(wz_rows_apart))]
    inline: PhantomData<fn() -> T>,
}

impl<T, const N: usize> TableRows<T, N> {
    /// None: the table will hold its own.
    #[cfg(not(wz_rows_apart))]
    const INLINE: Self = Self {
        inline: PhantomData,
    };

    /// The table over the rows, none of them holding a value.
    #[inline(always)]
    pub(super) fn table(self) -> EngineTable<T, N> {
        #[cfg(wz_rows_apart)]
        return self.rows.table();
        #[cfg(not(wz_rows_apart))]
        {
            let Self {
                inline: PhantomData,
            } = self;
            BoundedVec::new_static()
        }
    }

    /// Rows a test makes one table over, every byte of them `fill`, which stand for the rest of the
    /// test's process.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn for_a_test(fill: u8) -> Self {
        #[cfg(wz_rows_apart)]
        {
            let bytes = span_of::<T, N>();
            let words = std::vec![u128::from_ne_bytes([fill; 16]); bytes / 16];
            let base = core::ptr::NonNull::from(std::boxed::Box::leak(words.into_boxed_slice()));
            // SAFETY: the words are the test's, on an arena's alignment, and never given back.
            let mut arena = unsafe { Arena::over(base.cast::<u8>(), bytes) };
            let mut lend = wz_session_core::bounded::TableLender::new(&mut arena);
            let rows = lend.unmade(N);
            assert_eq!(lend.finish(), Ok(()), "CONTROL: the rows fit their span");
            Self { rows }
        }
        #[cfg(not(wz_rows_apart))]
        {
            let _ = fill;
            Self::INLINE
        }
    }
}

/// The bytes the rows of a table take in the arena, a constant of the build.
#[cfg(wz_rows_apart)]
const fn span_of<T, const N: usize>() -> usize {
    match Arena::table_bytes::<T>(N) {
        Some(bytes) => bytes,
        None => panic!("the rows of a table of the engine pass the address space"),
    }
}

/// The rows of every table of the engine's own, each handed to its table's maker once. `Row` is a
/// subscriber's row of the session's tables, which the lists published name.
pub(super) struct EngineRows<Row> {
    /// The periodic jobs'.
    #[cfg(feature = "ticker")]
    pub(super) jobs: TableRows<super::TickerRow, { wz_session_core::caps::MAX_TICKERS }>,
    /// The queries' whose answers a node waits for.
    #[cfg(feature = "replay-cache")]
    pub(super) waited: super::answered::WaitedRows,
    /// The lists' of the subscribers' rows published.
    #[cfg(wz_pushes_apart)]
    pub(super) published: super::push::published::ListRows<Row>,
    /// The operations' plans.
    #[cfg(wz_plans)]
    pub(super) plans: super::plan::PlanRows,
    /// The subscribers' row, which a build that publishes no list names nowhere else.
    #[cfg(not(wz_pushes_apart))]
    pub(super) of: core::marker::PhantomData<fn() -> Row>,
}

/// The rows of the next table of a row of the arena laid out for several, where `next` says, which
/// is moved past them.
#[cfg(wz_rows_apart)]
fn next_rows<T, const N: usize>(laid: &Laid, next: &mut At) -> TableRows<T, N> {
    let at = *next;
    *next = at.past(span_of::<T, N>());
    TableRows {
        rows: laid.unmade(at, N),
    }
}

impl<Row> EngineRows<Row> {
    /// The bytes of the rows of every table ([`Self::laid`]), which the open's plan lays out as one
    /// row: a constant of the build.
    #[cfg(wz_rows_apart)]
    pub(super) const BYTES: usize = {
        let spans = [
            #[cfg(feature = "ticker")]
            span_of::<super::TickerRow, { wz_session_core::caps::MAX_TICKERS }>(),
            #[cfg(feature = "replay-cache")]
            span_of::<super::answered::Waited, { super::answered::MOST_WAITED }>(),
            #[cfg(wz_pushes_apart)]
            (2 * span_of::<
                super::push::published::Named<Row>,
                { super::push::published::MOST_NAMED },
            >()),
            #[cfg(wz_plans)]
            span_of::<super::plan::PlanPlace, { wz_session_core::caps::PLAN_SLOTS }>(),
        ];
        let (mut bytes, mut at) = (0, 0);
        while at < spans.len() {
            bytes += spans[at];
            at += 1;
        }
        bytes
    };

    /// The rows of every table, none written, at `at` of `laid`, where the session's plan laid
    /// [`Self::BYTES`] out for them: a table after another in the order a session is first to use
    /// them, the last two beside each other, as a subscriber's declaration writes a plan and the
    /// lists.
    #[cfg(wz_rows_apart)]
    pub(super) fn laid(laid: &Laid, at: At) -> Self {
        let mut next = at;
        Self {
            #[cfg(feature = "ticker")]
            jobs: next_rows(laid, &mut next),
            #[cfg(feature = "replay-cache")]
            waited: next_rows(laid, &mut next),
            #[cfg(wz_pushes_apart)]
            published: [next_rows(laid, &mut next), next_rows(laid, &mut next)],
            #[cfg(wz_plans)]
            plans: next_rows(laid, &mut next),
            #[cfg(not(wz_pushes_apart))]
            of: core::marker::PhantomData,
        }
    }

    /// The rows of tables that each hold their own.
    #[cfg(not(wz_rows_apart))]
    pub(super) const fn inline() -> Self {
        Self {
            #[cfg(feature = "ticker")]
            jobs: TableRows::INLINE,
            #[cfg(feature = "replay-cache")]
            waited: TableRows::INLINE,
            #[cfg(wz_pushes_apart)]
            published: [TableRows::INLINE, TableRows::INLINE],
            #[cfg(wz_plans)]
            plans: TableRows::INLINE,
            #[cfg(not(wz_pushes_apart))]
            of: core::marker::PhantomData,
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    /// Every row a table of the engine's own is made over is left as it was, and a value put in the
    /// table is written in the first of them alone: over rows of other bytes the table reads as
    /// empty. Turned red by a making that writes a row, by a table that counts one it was not
    /// given, or by a push that writes past its row.
    #[cfg(wz_rows_apart)]
    #[test]
    fn a_table_made_over_other_bytes_is_empty_and_writes_one_row_a_value() {
        const OTHER: u8 = 0xa5;
        let rows = TableRows::<u64, 4>::for_a_test(OTHER);
        let mut table = rows.table();
        assert!(table.is_empty(), "no row holds a value");
        let first = table.as_ptr();
        // SAFETY: the four rows were each written whole with the other bytes, and the table is
        // borrowed by nothing while they are read.
        let read = || [0, 1, 2, 3].map(|at| unsafe { first.add(at).read() });
        let other = u64::from_ne_bytes([OTHER; 8]);
        assert_eq!(read(), [other; 4], "the making wrote one");
        assert_eq!(table.push(7), Ok(()));
        assert_eq!(read(), [7, other, other, other]);
        assert_eq!(table.capacity(), 4);
    }

    /// The tables' rows lie one after another in the one row the plan lays out for them, each on
    /// the arena's alignment, none over another and all inside its bytes. Turned red by a table
    /// left out of the sum, whose rows lie past it, or by one handed the rows of the one before.
    #[cfg(wz_rows_apart)]
    #[test]
    fn the_tables_rows_fill_the_row_laid_out_for_them() {
        type Rows = EngineRows<u32>;
        let mut places = std::vec![0u128; Rows::BYTES / 16];
        let base = core::ptr::NonNull::from(places.as_mut_slice()).cast::<u8>();
        // SAFETY: the words are the test's, zero, and outlive every table made over them.
        let arena = unsafe { Arena::over_zeroed(base, Rows::BYTES) };
        // SAFETY: the whole arena is its body, and nothing else is lent of it.
        let laid = unsafe { Laid::over(&arena, 0) };
        let rows = Rows::laid(&laid, At::BODY);
        let mut spans = std::vec::Vec::new();
        #[cfg(feature = "ticker")]
        spans.push(span(rows.jobs));
        #[cfg(feature = "replay-cache")]
        spans.push(span(rows.waited));
        #[cfg(wz_pushes_apart)]
        spans.extend(rows.published.map(span));
        #[cfg(wz_plans)]
        spans.push(span(rows.plans));
        let mut end = base.as_ptr() as usize;
        for (at, bytes) in spans {
            assert_eq!(at, end, "right after the table before it");
            end = at + bytes.next_multiple_of(wz_session_core::bounded::ARENA_ALIGN);
        }
        assert_eq!(end - base.as_ptr() as usize, Rows::BYTES);
    }

    /// Where the rows of a table start, and their bytes.
    #[cfg(wz_rows_apart)]
    fn span<T, const N: usize>(rows: TableRows<T, N>) -> (usize, usize) {
        let table = rows.table();
        let bytes = table.capacity() * core::mem::size_of::<T>();
        (table.as_ptr() as usize, bytes)
    }
}
