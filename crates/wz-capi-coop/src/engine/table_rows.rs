// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of the engine's own tables that no open writes: the answers owed, the periodic jobs, the
//! queries waited for, the lists published, the operations' plans, the marks of the faces' owners
//! and the slots of the prepared puts. Each table's head lies in the engine, among the fields every
//! open writes; its rows are written as they are first used.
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
use wz_session_core::bounded::{Arena, UnmadeTable};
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
    const SPAN: usize = {
        let bytes = Arena::table_bytes::<T>(N);
        assert!(
            bytes.is_some(),
            "the rows of a table of the engine pass the address space"
        );
        match bytes {
            Some(bytes) => bytes,
            None => 0,
        }
    };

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
        any(
            feature = "replay-cache",
            wz_owes_answers,
            wz_plans,
            wz_pushes_apart,
            wz_rows_apart
        )
    ))]
    pub(super) fn for_a_test(fill: u8) -> Self {
        #[cfg(wz_rows_apart)]
        {
            let bytes = Self::SPAN;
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

/// The rows of every table of the engine's own, each handed to its table's maker once.
pub(super) struct EngineTableRows<Abi: super::EngineCallbacks> {
    /// The answers' owed whose links had no room.
    #[cfg(wz_owes_answers)]
    pub(super) owed: super::owed::OwedRows,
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
    /// The write filters' prepared puts, which a build whose rows are its tables' holds in the puts.
    #[cfg(all(wz_prepared_puts, wz_rows_apart))]
    pub(super) prepared: super::PreparedSlots,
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

/// The slots of the prepared puts of the same row, where `next` says, which is moved past them.
#[cfg(all(wz_prepared_puts, wz_rows_apart))]
fn next_slots(laid: &Laid, next: &mut At) -> super::PreparedSlots {
    let at = *next;
    *next = at.past(super::PREPARED_SPAN);
    let slots = laid.zeroed_span(at, super::PREPARED_SPAN).cast();
    // SAFETY: the span was laid out for the slots alone, on an arena's alignment and zero, a value
    // of theirs (`ZeroEmpty`); its memory is the session's block, which outlives the engine, the
    // one holder of the handle.
    unsafe { wz_session_core::placed::PlacedRef::of_place(slots) }
}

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

/// The bytes the first program link's queue is written in as the link is placed.
#[cfg(wz_rows_apart)]
pub(crate) const QUEUE_FRONT_BYTES: usize = 256;

/// The bytes at the rows' end the first prepared puts a session keeps are written in.
#[cfg(wz_rows_apart)]
pub(crate) const ROWS_END_BYTES: usize = 1024;

/// How far into a page of the session's block the end of the rows lies, past which the first
/// program link's queue starts (`crate::arena::ArenaPlan::place_on_pages`): where the slots the first
/// puts take before it and the queue's front after it share the page, and the first rows of the two
/// lists a first subscriber writes, which lie further ahead, share one of their own, where lists of
/// the build's bound of subscribers can.
#[cfg(wz_rows_apart)]
pub(super) const PAGE_END: usize = {
    use crate::arena::BLOCK_PAGE;
    use wz_session_core::bounded::ARENA_ALIGN;

    #[cfg(not(wz_pushes_apart))]
    let end = ROWS_END_BYTES;
    #[cfg(wz_pushes_apart)]
    let end = {
        let list = super::push::published::NamedRows::<()>::SPAN;
        let past = sum(&[
            2 * list,
            #[cfg(wz_plans)]
            super::plan::PlanRows::SPAN,
            #[cfg(wz_owners)]
            super::owners::LaterMarks::SPAN,
            #[cfg(wz_prepared_puts)]
            super::PREPARED_SPAN,
        ]);
        let mut at = ROWS_END_BYTES;
        loop {
            if at + QUEUE_FRONT_BYTES > BLOCK_PAGE {
                break ROWS_END_BYTES;
            }
            let lists = at.wrapping_sub(past) & (BLOCK_PAGE - 1);
            if lists + list + ARENA_ALIGN <= BLOCK_PAGE {
                break at;
            }
            at += ARENA_ALIGN;
        }
    };
    assert!(
        end >= ROWS_END_BYTES
            && end + QUEUE_FRONT_BYTES <= BLOCK_PAGE
            && end.is_multiple_of(ARENA_ALIGN),
        "one page holds the rows' end and the queue's front"
    );
    end
};

impl<Abi: super::EngineCallbacks> EngineTableRows<Abi> {
    /// The bytes of the rows of every table ([`Self::laid`]), which the open's plan lays out as one
    /// row: a constant of the build.
    #[cfg(wz_rows_apart)]
    pub(super) const BYTES: usize = sum(&[
        #[cfg(wz_owes_answers)]
        (super::owed::ReplyRows::SPAN + super::owed::ByteRows::SPAN),
        #[cfg(feature = "ticker")]
        super::TickerRows::SPAN,
        #[cfg(feature = "replay-cache")]
        super::answered::WaitedRows::SPAN,
        #[cfg(wz_pushes_apart)]
        (2 * super::push::published::NamedRows::<super::CoopSubscriber<Abi>>::SPAN),
        #[cfg(wz_plans)]
        super::plan::PlanRows::SPAN,
        #[cfg(wz_owners)]
        super::owners::LaterMarks::SPAN,
        #[cfg(wz_prepared_puts)]
        super::PREPARED_SPAN,
    ]);

    /// The rows of every table, none written, at `at` of `laid`, where the session's plan laid
    /// [`Self::BYTES`] out for them: a table after another, the one a session seldom uses first.
    /// The plans lie past the lists a subscriber's declaration writes: their slots are written by a
    /// change told to a group alone; the owners' marks past them, as a session of a few faces writes
    /// none. The prepared puts' slots lie last and are taken from their end
    /// (`wz_session_core::filter_verdicts::PutPlaces`), so the first puts kept write beside the first
    /// link's queue, which the open writes.
    #[cfg(wz_rows_apart)]
    pub(super) fn laid(laid: &Laid, at: At) -> Self {
        let mut next = at;
        Self {
            #[cfg(wz_owes_answers)]
            owed: super::owed::OwedRows {
                rows: next_rows(laid, &mut next),
                bytes: next_rows(laid, &mut next),
            },
            #[cfg(feature = "ticker")]
            jobs: next_rows(laid, &mut next),
            #[cfg(feature = "replay-cache")]
            waited: next_rows(laid, &mut next),
            #[cfg(wz_pushes_apart)]
            published: [next_rows(laid, &mut next), next_rows(laid, &mut next)],
            #[cfg(wz_plans)]
            plans: next_rows(laid, &mut next),
            #[cfg(wz_owners)]
            marks: super::owners::LaterMarks::laid(laid, &mut next),
            #[cfg(wz_prepared_puts)]
            prepared: next_slots(laid, &mut next),
            #[cfg(not(wz_pushes_apart))]
            of: core::marker::PhantomData,
        }
    }

    /// The rows of tables that each hold their own.
    #[cfg(not(wz_rows_apart))]
    pub(super) const fn inline() -> Self {
        Self {
            #[cfg(wz_owes_answers)]
            owed: super::owed::OwedRows {
                rows: UnmadeRows::INLINE,
                bytes: UnmadeRows::INLINE,
            },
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

#[cfg(all(test, feature = "std", wz_rows_apart))]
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
        #[cfg(wz_pushes_apart)]
        let [first, second] = rows.published;
        let spans: &[(usize, usize)] = &[
            #[cfg(wz_owes_answers)]
            span(rows.owed.rows),
            #[cfg(wz_owes_answers)]
            span(rows.owed.bytes),
            #[cfg(feature = "ticker")]
            span(rows.jobs),
            #[cfg(feature = "replay-cache")]
            span(rows.waited),
            #[cfg(wz_pushes_apart)]
            span(first),
            #[cfg(wz_pushes_apart)]
            span(second),
            #[cfg(wz_plans)]
            span(rows.plans),
            #[cfg(all(wz_owners, wz_rows_apart))]
            {
                let marks = rows.marks.rows();
                (marks.as_ptr() as usize, core::mem::size_of_val(marks))
            },
            #[cfg(wz_prepared_puts)]
            (
                core::ptr::from_ref(&*rows.prepared) as usize,
                core::mem::size_of_val(&*rows.prepared),
            ),
        ];
        let mut end = base.as_ptr() as usize;
        for &(at, bytes) in spans {
            assert_eq!(at, end, "right after the table before it");
            end = at + bytes.next_multiple_of(wz_session_core::bounded::ARENA_ALIGN);
        }
        assert_eq!(end - base.as_ptr() as usize, Rows::BYTES);
    }

    /// Where the rows of a table start, and their bytes.
    #[cfg(wz_row_tables)]
    fn span<T, const N: usize>(rows: UnmadeRows<T, N>) -> (usize, usize) {
        let table = rows.table();
        let bytes = table.capacity() * core::mem::size_of::<T>();
        (table.as_ptr() as usize, bytes)
    }
}
