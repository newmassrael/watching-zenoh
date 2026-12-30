// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of the engine's own tables that no open writes: the gated publishers, the queries held
//! (where the rows lie apart alone, `StatePlaces` holding them elsewhere), the periodic jobs, the
//! queries waited for, the lists published, the operations' plans, the marks of the faces' owners and
//! what the write filters keep (`FilterRowsApart`). Each table's head lies in the engine, among the
//! fields every open writes; its rows are written as they are first used.
//!
//! Where the session's block is the system's pages (`wz_rows_apart`) the rows are one row of the
//! session's arena (`ArenaPlan::lay_engine_rows`), in the part the open leaves as it was taken, so
//! the fields the open writes stand together and hold no page for a table nobody uses. Everywhere
//! else a table holds its rows itself: an image with no pages saves nothing by a row apart, and
//! would keep a pointer for each table.

#[cfg(all(wz_row_tables, not(wz_rows_apart)))]
use core::marker::PhantomData;

#[cfg(wz_row_tables)]
use wz_session_core::bounded::BoundedVec;
#[cfg(all(wz_row_tables, wz_rows_apart))]
use wz_session_core::bounded::UnmadeTable;
#[cfg(wz_rows_apart)]
use wz_session_core::bounded::{At, Laid};

/// How the engine's own tables hold their rows: lent.
#[cfg(all(wz_row_tables, wz_rows_apart))]
pub(super) type RowsHeld = wz_session_core::bounded::Lent;
/// How the engine's own tables hold their rows: in the table.
#[cfg(all(wz_row_tables, not(wz_rows_apart)))]
pub(super) type RowsHeld = wz_session_core::bounded::Static;

/// A table of the engine's own of at most `N` rows of `T`.
#[cfg(wz_row_tables)]
pub(super) type EngineTable<T, const N: usize> = BoundedVec<T, N, RowsHeld>;

/// The bytes `N` rows of `T` take in the arena, a constant of the build.
#[cfg(all(wz_rows_apart, any(wz_row_tables, feature = "queryable")))]
const fn span_of<T, const N: usize>() -> usize {
    let bytes = wz_session_core::bounded::Arena::table_bytes::<T>(N);
    assert!(
        bytes.is_some(),
        "the rows of a table of the engine pass the address space"
    );
    match bytes {
        Some(bytes) => bytes,
        None => 0,
    }
}

/// The rows of one table, with no table made over them yet: the maker of the table's head takes
/// them and writes none.
#[cfg(wz_row_tables)]
pub(super) struct UnmadeRows<T, const N: usize> {
    #[cfg(wz_rows_apart)]
    rows: UnmadeTable<T, N>,
    /// The table will hold its rows itself.
    #[cfg(not(wz_rows_apart))]
    inline: PhantomData<fn() -> T>,
}

#[cfg(wz_row_tables)]
impl<T, const N: usize> UnmadeRows<T, N> {
    /// The bytes the rows take in the arena, a constant of the build.
    #[cfg(wz_rows_apart)]
    const SPAN: usize = span_of::<T, N>();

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
    #[cfg(all(
        test,
        feature = "std",
        any(feature = "replay-cache", wz_plans, wz_pushes_apart, wz_rows_apart)
    ))]
    pub(super) fn for_a_test(fill: u8) -> Self {
        #[cfg(wz_rows_apart)]
        {
            let bytes = Self::SPAN;
            let words = std::vec![u128::from_ne_bytes([fill; 16]); bytes / 16];
            let base = core::ptr::NonNull::from(std::boxed::Box::leak(words.into_boxed_slice()));
            // SAFETY: the words are the test's, on an arena's alignment, and never given back.
            let mut arena =
                unsafe { wz_session_core::bounded::Arena::over(base.cast::<u8>(), bytes) };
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

/// The rows of every table of the engine's own, each handed to its table's maker once.
pub(super) struct EngineTableRows<Abi: super::EngineCallbacks> {
    /// The publishers' gated by their history.
    #[cfg(feature = "link-history-gate")]
    pub(super) gates: super::history_gates::GateRows,
    /// The periodic jobs'.
    #[cfg(feature = "ticker")]
    pub(super) jobs: super::TickerRows,
    /// The queries' whose answers a node waits for.
    #[cfg(feature = "replay-cache")]
    pub(super) waited: super::answered::WaitedRows,
    /// The lists' of the subscribers' rows published.
    #[cfg(wz_pushes_apart)]
    pub(super) published: super::push::published::ListRows<super::CoopSubscriber<Abi>>,
    /// The operations' plans.
    #[cfg(wz_plans)]
    pub(super) plans: super::plan::PlanRows,
    /// The marks of the owners of the faces past the first.
    #[cfg(wz_owners)]
    pub(super) marks: super::owners::MarkRows,
    /// The write filters', which a build whose rows are its tables' holds in the engine.
    #[cfg(wz_rows_apart)]
    pub(super) filters: FilterRowsApart,
    /// The ABI whose subscribers the lists name, which a build that publishes none names nowhere.
    #[cfg(not(wz_pushes_apart))]
    pub(super) of: core::marker::PhantomData<fn() -> Abi>,
}

/// The rows of the next table of a row of the arena laid out for several, where `next` says, which
/// is moved past them.
#[cfg(all(wz_row_tables, wz_rows_apart))]
fn next_rows<T, const N: usize>(laid: &Laid, next: &mut At) -> UnmadeRows<T, N> {
    let at = *next;
    *next = at.past(UnmadeRows::<T, N>::SPAN);
    UnmadeRows {
        rows: laid.unmade(at, N),
    }
}

/// What the engine keeps of its write filters apart from its own fields: the words of the filters
/// past the first ones, and the slots of the puts their plans prepared, in one value
/// (`wz_session_core::filter_verdicts::FilterRows`) where the build prepares puts.
#[cfg(wz_rows_apart)]
pub(super) struct FilterRowsApart {
    /// The verdicts'.
    pub(super) verdicts: super::FarVerdictWords,
    /// The plain ways'.
    #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
    pub(super) ways: super::FarWayWords,
    /// The prepared puts'.
    #[cfg(wz_prepared_puts)]
    pub(super) prepared: super::PreparedSlots,
}

/// The bytes a value every open leaves as it was taken takes in the row.
#[cfg(wz_rows_apart)]
const fn value_span<T: wz_session_core::bounded::ZeroEmpty>() -> usize {
    let bytes = wz_session_core::bounded::Arena::span(core::mem::size_of::<T>());
    assert!(
        bytes.is_some(),
        "what the write filters keep passes the address space"
    );
    match bytes {
        Some(bytes) => bytes,
        None => 0,
    }
}

/// The bytes the write filters' take in the row ([`FilterRowsApart`]).
#[cfg(all(wz_rows_apart, wz_prepared_puts))]
const FILTERS_SPAN: usize = value_span::<super::FilterRows>();
/// See the one of a build that prepares puts.
#[cfg(all(wz_rows_apart, not(wz_prepared_puts)))]
const FILTERS_SPAN: usize = {
    use wz_session_core::filter_verdicts::FarWords;
    if cfg!(all(wz_one_lock, any(feature = "listen", feature = "group"))) {
        2 * value_span::<FarWords>()
    } else {
        value_span::<FarWords>()
    }
};

#[cfg(wz_rows_apart)]
impl FilterRowsApart {
    /// Where `next` says of `laid`, which is moved past them.
    #[cfg(wz_prepared_puts)]
    fn laid(laid: &Laid, next: &mut At) -> Self {
        use wz_session_core::filter_verdicts::FarVerdicts;
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        use wz_session_core::filter_verdicts::FarWays;
        let prepared: super::PreparedSlots = next_value(laid, next);
        Self {
            verdicts: FarVerdicts(prepared),
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            ways: FarWays(prepared),
            prepared,
        }
    }

    /// See the one of a build that prepares puts.
    #[cfg(not(wz_prepared_puts))]
    fn laid(laid: &Laid, next: &mut At) -> Self {
        Self {
            verdicts: next_value(laid, next),
            #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
            ways: next_value(laid, next),
        }
    }
}

/// The value of the same row where `next` says, which is moved past it.
#[cfg(wz_rows_apart)]
fn next_value<T: wz_session_core::bounded::ZeroEmpty>(
    laid: &Laid,
    next: &mut At,
) -> wz_session_core::placed::PlacedRef<T> {
    let (at, span) = (*next, value_span::<T>());
    *next = at.past(span);
    let value = laid.zeroed_span(at, span).cast();
    // SAFETY: the span was laid out for the value alone, on an arena's alignment and zero, a value
    // of its type (`ZeroEmpty`); its memory is the session's block, which outlives the engine, the
    // one holder of the handle.
    unsafe { wz_session_core::placed::PlacedRef::of_place(value) }
}

/// The bytes the rows of the queries the session holds unanswered take, a constant of the build:
/// their table is made over them at once, so they are no [`UnmadeRows`].
#[cfg(all(feature = "queryable", wz_rows_apart))]
const HELD_ROWS_SPAN: usize =
    span_of::<super::FinalHold, { wz_session_core::caps::MAX_PENDING_FINALS }>();

/// The bytes of those rows and, after them, of the rows of the replies refused of the queries, which a
/// session none is refused in leaves unwritten.
#[cfg(all(feature = "queryable", wz_rows_apart))]
const HELD_SPAN: usize = HELD_ROWS_SPAN
    + span_of::<super::RefusedReplies, { wz_session_core::caps::MAX_PENDING_FINALS }>();

/// The bytes of rows of `spans`, one after another.
#[cfg(wz_rows_apart)]
const fn sum(spans: &[usize]) -> usize {
    let (mut bytes, mut left) = (0_usize, spans);
    while let Some((span, rest)) = left.split_first() {
        bytes = bytes.saturating_add(*span);
        left = rest;
    }
    bytes
}

/// The bytes of the first program link's queue its page holds at the least: the front written as the
/// link is placed.
#[cfg(wz_rows_apart)]
pub(crate) const QUEUE_FRONT_BYTES: usize = 256;

/// The bytes at the end of the rows the first put kept prepared is written in: the write filters' last
/// slot (`FilterRows`), and what fills the span past it. None where no put is kept.
#[cfg(wz_rows_apart)]
pub(crate) const FIRST_PREPARED: usize = {
    #[cfg(wz_prepared_puts)]
    let bytes = {
        const SPANNED: &str = "the rows that hold these slots were spanned";
        let slots = core::mem::size_of::<super::FilterRows>();
        let span = wz_session_core::bounded::Arena::span(slots).expect(SPANNED);
        let last = super::FilterRows::FIRST_BYTES + (span - slots);
        wz_session_core::bounded::Arena::span(last).expect(SPANNED)
    };
    #[cfg(not(wz_prepared_puts))]
    let bytes = 0;
    bytes
};

/// How far into a page of the session's block the end of the rows lies, past which the first
/// program link's queue starts (`crate::arena::ArenaPlan::place_on_pages`): the least where the slot
/// the first put takes before it and the queue's front after it share the page, so the queue has the
/// rest of that, and the first rows of the two lists a first subscriber writes, which lie further ahead,
/// share one of their own, where lists of the build's bound of subscribers can.
#[cfg(wz_rows_apart)]
pub(super) const PAGE_END: usize = {
    use crate::arena::BLOCK_PAGE;
    use wz_session_core::bounded::ARENA_ALIGN;

    #[cfg(not(wz_pushes_apart))]
    let end = FIRST_PREPARED;
    #[cfg(wz_pushes_apart)]
    let end = {
        let list = super::push::published::NamedRows::<()>::SPAN;
        let past = sum(&[
            2 * list,
            #[cfg(feature = "replay-cache")]
            super::answered::WaitedRows::SPAN,
            #[cfg(feature = "queryable")]
            HELD_SPAN,
            #[cfg(wz_plans)]
            super::plan::PlanRows::SPAN,
            #[cfg(wz_owners)]
            super::owners::LaterMarks::SPAN,
            FILTERS_SPAN,
        ]);
        let mut at = FIRST_PREPARED;
        loop {
            if at + QUEUE_FRONT_BYTES > BLOCK_PAGE {
                break FIRST_PREPARED;
            }
            let lists = at.wrapping_sub(past) & (BLOCK_PAGE - 1);
            if lists + list + ARENA_ALIGN <= BLOCK_PAGE {
                break at;
            }
            at += ARENA_ALIGN;
        }
    };
    assert!(
        end + QUEUE_FRONT_BYTES <= BLOCK_PAGE && end.is_multiple_of(ARENA_ALIGN),
        "one page holds the rows' end and the queue's front"
    );
    end
};

impl<Abi: super::EngineCallbacks> EngineTableRows<Abi> {
    /// The bytes of the rows of every table ([`Self::laid`]), which the open's plan lays out as one
    /// row: a constant of the build.
    #[cfg(wz_rows_apart)]
    pub(super) const BYTES: usize = sum(&[
        Self::HELD_AT,
        #[cfg(feature = "queryable")]
        HELD_SPAN,
        #[cfg(wz_plans)]
        super::plan::PlanRows::SPAN,
        #[cfg(wz_owners)]
        super::owners::LaterMarks::SPAN,
        FILTERS_SPAN,
    ]);

    /// Where in the row the queries' held lie ([`Self::held_finals`]): past the tables
    /// [`Self::laid`] lays ahead of them.
    #[cfg(wz_rows_apart)]
    const HELD_AT: usize = sum(&[
        #[cfg(feature = "link-history-gate")]
        super::history_gates::GateRows::SPAN,
        #[cfg(feature = "ticker")]
        super::TickerRows::SPAN,
        #[cfg(wz_pushes_apart)]
        (2 * super::push::published::NamedRows::<super::CoopSubscriber<Abi>>::SPAN),
        #[cfg(feature = "replay-cache")]
        super::answered::WaitedRows::SPAN,
    ]);

    /// The rows of every table, none written, at `at` of `laid`, where the session's plan laid
    /// [`Self::BYTES`] out for them: a table after another, the one a session seldom uses first.
    /// The lists a subscriber's declaration writes and the queries' held, handed to their own maker
    /// ([`Self::held_finals`]), follow each other with the short table of the queries waited for
    /// between, so a session that declares both kinds writes one page of the two. That table keeps
    /// the first query held, which the thread that answers writes, off the cache line of the lists,
    /// which a reader's thread reads for each message. The plans lie past them: their slots are
    /// written by a change told to a group alone; the owners' marks past them, as a session of a few
    /// faces writes none. The write filters' lie last and are taken from their end
    /// (`wz_session_core::filter_verdicts::FilterRows`), so the first puts kept write beside the first
    /// link's queue, which the open writes.
    #[cfg(all(wz_rows_handed, wz_rows_apart))]
    pub(super) fn laid(laid: &Laid, at: At) -> Self {
        let mut next = at;
        #[cfg(feature = "link-history-gate")]
        let gates = next_rows(laid, &mut next);
        #[cfg(feature = "ticker")]
        let jobs = next_rows(laid, &mut next);
        #[cfg(wz_pushes_apart)]
        let published = [next_rows(laid, &mut next), next_rows(laid, &mut next)];
        #[cfg(feature = "replay-cache")]
        let waited = next_rows(laid, &mut next);
        #[cfg(feature = "queryable")]
        {
            next = next.past(HELD_SPAN);
        }
        Self {
            #[cfg(feature = "link-history-gate")]
            gates,
            #[cfg(feature = "ticker")]
            jobs,
            #[cfg(feature = "replay-cache")]
            waited,
            #[cfg(wz_pushes_apart)]
            published,
            #[cfg(wz_plans)]
            plans: next_rows(laid, &mut next),
            #[cfg(wz_owners)]
            marks: super::owners::LaterMarks::laid(laid, &mut next),
            filters: FilterRowsApart::laid(laid, &mut next),
            #[cfg(not(wz_pushes_apart))]
            of: core::marker::PhantomData,
        }
    }

    /// The tables of the queries the session holds unanswered and of the replies refused of them, each
    /// of `rows` rows of the build's, over the rows laid out for them among the others' that
    /// [`Self::laid`] lays out at `at` of `laid`.
    #[cfg(all(feature = "queryable", wz_rows_apart))]
    pub(super) fn held_finals(
        laid: &Laid,
        at: At,
        rows: usize,
    ) -> super::state_places::PlacedTables {
        let at = at.past(Self::HELD_AT);
        super::state_places::PlacedTables {
            held_finals: laid.table(at, rows),
            refused_replies: laid.table(at.past(HELD_ROWS_SPAN), rows),
        }
    }

    /// The rows of tables that each hold their own.
    #[cfg(not(wz_rows_apart))]
    pub(super) const fn inline() -> Self {
        Self {
            #[cfg(feature = "link-history-gate")]
            gates: UnmadeRows::INLINE,
            #[cfg(feature = "ticker")]
            jobs: UnmadeRows::INLINE,
            #[cfg(feature = "replay-cache")]
            waited: UnmadeRows::INLINE,
            #[cfg(wz_pushes_apart)]
            published: [UnmadeRows::INLINE, UnmadeRows::INLINE],
            #[cfg(wz_plans)]
            plans: UnmadeRows::INLINE,
            #[cfg(wz_owners)]
            marks: super::owners::MarkRows,
            #[cfg(not(wz_pushes_apart))]
            of: core::marker::PhantomData,
        }
    }
}

#[cfg(all(test, feature = "std", wz_rows_handed, wz_rows_apart))]
mod tests {
    use wz_session_core::bounded::Arena;

    use super::*;

    /// Every row a table of the engine's own is made over is left as it was, and a value put in the
    /// table is written in the first of them alone: over rows of other bytes the table reads as
    /// empty. Turned red by a making that writes a row, by a table that counts one it was not
    /// given, or by a push that writes past its row.
    #[cfg(wz_row_tables)]
    #[test]
    fn a_table_made_over_other_bytes_is_empty_and_writes_one_row_a_value() {
        const OTHER: u8 = 0xa5;
        let rows = UnmadeRows::<u64, 4>::for_a_test(OTHER);
        let mut table = rows.table();
        assert!(table.is_empty(), "no row holds a value");
        let first = table.as_ptr();
        // SAFETY: the four rows were each written whole with the other bytes, and the table is
        // borrowed by nothing while they are read.
        let read = || [0, 1, 2, 3].map(|at| unsafe { first.add(at).read() });
        let other = u64::from_ne_bytes([OTHER; 8]);
        assert_eq!(read(), [other; 4], "the making wrote one");
        assert!(table.push(7).is_ok());
        assert_eq!(read(), [7, other, other, other]);
        assert_eq!(table.capacity(), 4);
    }

    /// The tables' rows lie one after another in the one row the plan lays out for them, each on
    /// the arena's alignment, none over another and all inside its bytes. Turned red by a table
    /// left out of the sum, whose rows lie past it, or by one handed the rows of the one before.
    #[test]
    fn the_tables_rows_fill_the_row_laid_out_for_them() {
        type Rows = EngineTableRows<wz_capi_port::PortCallbacks>;
        let mut places = std::vec![0u128; Rows::BYTES / 16];
        let base = core::ptr::NonNull::from(places.as_mut_slice()).cast::<u8>();
        // SAFETY: the words are the test's, zero, and outlive every table made over them.
        let arena = unsafe { Arena::over_zeroed(base, Rows::BYTES) };
        // SAFETY: the whole arena is its body, and nothing else is lent of it.
        let laid = unsafe { Laid::over(&arena, 0) };
        let rows = Rows::laid(&laid, At::BODY);
        #[cfg(feature = "queryable")]
        let held = Rows::held_finals(&laid, At::BODY, wz_session_core::caps::MAX_PENDING_FINALS);
        #[cfg(wz_pushes_apart)]
        let [first, second] = rows.published;
        let spans: &[(usize, usize)] = &[
            #[cfg(feature = "link-history-gate")]
            span(rows.gates),
            #[cfg(feature = "ticker")]
            span(rows.jobs),
            #[cfg(wz_pushes_apart)]
            span(first),
            #[cfg(wz_pushes_apart)]
            span(second),
            #[cfg(feature = "replay-cache")]
            span(rows.waited),
            #[cfg(feature = "queryable")]
            (
                held.held_finals.as_ptr() as usize,
                held.held_finals.capacity() * core::mem::size_of::<super::super::FinalHold>(),
            ),
            #[cfg(feature = "queryable")]
            (
                held.refused_replies.as_ptr() as usize,
                held.refused_replies.capacity()
                    * core::mem::size_of::<super::super::RefusedReplies>(),
            ),
            #[cfg(wz_plans)]
            span(rows.plans),
            #[cfg(all(wz_owners, wz_rows_apart))]
            {
                let marks = rows.marks.rows();
                (marks.as_ptr() as usize, core::mem::size_of_val(marks))
            },
            #[cfg(not(wz_prepared_puts))]
            value(&rows.filters.verdicts),
            #[cfg(all(
                not(wz_prepared_puts),
                wz_one_lock,
                any(feature = "listen", feature = "group")
            ))]
            value(&rows.filters.ways),
            #[cfg(wz_prepared_puts)]
            value(&rows.filters.prepared),
        ];
        let mut end = base.as_ptr() as usize;
        for &(at, bytes) in spans {
            assert_eq!(at, end, "right after the table before it");
            end = at + bytes.next_multiple_of(wz_session_core::bounded::ARENA_ALIGN);
        }
        assert_eq!(end - base.as_ptr() as usize, Rows::BYTES);
    }

    /// Where a value of the row starts, and its bytes.
    fn value<T>(held: &wz_session_core::placed::PlacedRef<T>) -> (usize, usize) {
        let held: &T = held;
        (
            core::ptr::from_ref(held) as usize,
            core::mem::size_of::<T>(),
        )
    }

    /// Where the rows of a table start, and their bytes.
    #[cfg(wz_row_tables)]
    fn span<T, const N: usize>(rows: UnmadeRows<T, N>) -> (usize, usize) {
        let table = rows.table();
        let bytes = table.capacity() * core::mem::size_of::<T>();
        (table.as_ptr() as usize, bytes)
    }
}
