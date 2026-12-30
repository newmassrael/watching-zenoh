// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory a session's advanced publishers keep their samples in and its advanced subscribers
//! hold theirs back in, sized once: an arena over one span ([`CacheTable`]), in which a kept sample
//! is one block, a cache's queue one, and a subscriber's share one, an arena of its own.

use core::num::NonZeroU32;
use core::ops::{Deref, DerefMut};
use core::ptr::NonNull;
#[cfg(feature = "history-counts")]
use core::sync::atomic::Ordering::Relaxed;

#[cfg(wz_rows_late)]
use wz_heap::late_commit::LateRows;
use wz_heap::tlsf::{Tlsf, GRANULE, LEAST_BLOCK};

#[cfg(feature = "history-counts")]
use crate::atomic64::AtomicU64;
use crate::diag::Doublings;
use crate::held_place::SpareAt;

/// The allocator an arena of kept samples cuts its blocks with. The far keys', the payloads' and the
/// TLS library's arenas are of the same form, so an image carries one body of it.
pub type Blocks = Tlsf<2, 1>;

/// How far the memory of an arena of kept samples is committed: all of it, or what its first block
/// writes, the rest committed as its samples reach it where the session's block is committed in parts
/// (`build.rs`, `wz_rows_late`).
#[derive(Clone, Copy, Debug)]
pub struct CacheLate {
    #[cfg(wz_rows_late)]
    pub(crate) rows: LateRows,
}

impl CacheLate {
    /// Memory committed whole.
    pub const WHOLE: Self = Self {
        #[cfg(wz_rows_late)]
        rows: LateRows::WHOLE,
    };

    /// Memory committed as far as `rows` says, its column.
    #[cfg(wz_rows_late)]
    pub const fn of(rows: LateRows) -> Self {
        Self { rows }
    }
}

/// `history-counts` — what the caches of a session lost since it opened, over every arena told of it
/// ([`CacheTable::count_in`]), those let go of among them. Each is raised under the lock of the arena
/// that lost the sample, and read under none.
#[cfg(feature = "history-counts")]
#[derive(Debug, Default)]
pub struct HistoryCounts {
    dropped: AtomicU64,
    not_kept: AtomicU64,
}

#[cfg(feature = "history-counts")]
impl HistoryCounts {
    /// Nothing lost yet.
    pub const fn new() -> Self {
        Self {
            dropped: AtomicU64::new(0),
            not_kept: AtomicU64::new(0),
        }
    }

    /// The samples a cache kept and let go of for want of room, below its depth.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Relaxed)
    }

    /// The samples no room was found for, so none was kept.
    pub fn not_kept(&self) -> u64 {
        self.not_kept.load(Relaxed)
    }

    /// One more in `count`, which stays at the most it can say.
    // Raised by arenas under locks of their own, so in one step.
    fn raise(count: &AtomicU64) {
        let _ = count.try_update(Relaxed, Relaxed, |counted| counted.checked_add(1));
    }
}

/// The counts an arena raises, by their address.
#[cfg(feature = "history-counts")]
#[derive(Clone, Copy, Debug)]
struct CountsAt(NonNull<HistoryCounts>);

// SAFETY: the counts are atomic words, reached through a shared reference alone.
#[cfg(feature = "history-counts")]
unsafe impl Send for CountsAt {}
// SAFETY: as `Send`.
#[cfg(feature = "history-counts")]
unsafe impl Sync for CountsAt {}

/// An arena of kept samples: a session's caches', a subscriber's own, or one over bytes a program
/// lent a cache or a subscriber.
#[derive(Debug)]
pub struct CacheTable {
    pub(crate) blocks: Blocks,
    /// The places of its session's subscribers its samples may lie in too (`crate::held_place`).
    pub(crate) spare: Option<SpareAt>,
    /// The block its holder starts from ([`Self::holders`]).
    holders: Option<NonZeroU32>,
    /// The samples its caches lost for want of room.
    lost: Doublings,
    /// The samples no cache had room to keep at all.
    unkept: Doublings,
    /// The counts of the session its caches are of ([`Self::count_in`]).
    #[cfg(feature = "history-counts")]
    counts: Option<CountsAt>,
    /// How far the column the arena ends is committed.
    #[cfg(wz_rows_late)]
    late: LateRows,
    /// The bytes of the column before the arena's control, and all of its bytes.
    #[cfg(wz_rows_late)]
    column: (usize, usize),
}

impl CacheTable {
    /// Whether the build's log is told of the samples an arena has no room for
    /// ([`Self::count_lost`]).
    pub const TELLS: bool = Doublings::TELLS;

    /// The arena over the span of `bytes` bytes at `span` ([`table_over`]).
    ///
    /// # Safety
    /// As [`table_over`]'s.
    pub unsafe fn over(span: NonNull<u8>, bytes: usize) -> Option<Self> {
        // SAFETY: the caller's, the span committed whole.
        unsafe { Self::over_late(span, bytes, 0, CacheLate::WHOLE, 0) }
    }

    /// [`Self::over`] of a span that ends a column committed as far as `late` says and starts
    /// `before` bytes into it: a block past that is committed as it is taken. An arena that is to borrow
    /// places ([`Self::borrow_from`]) says how many `lent` bytes they have, for its control to have the
    /// classes of a block of them all; a span too short for those has its own.
    ///
    /// # Safety
    /// As [`table_over`]'s, but that the bytes past what `late` says are committed are valid once
    /// they are; `late` is the column's, its block standing while the arena does, and nothing else
    /// grows the column.
    pub unsafe fn over_late(
        span: NonNull<u8>,
        bytes: usize,
        before: usize,
        late: CacheLate,
        lent: usize,
    ) -> Option<Self> {
        // SAFETY: the caller's; nothing of the span is written.
        let blocks = unsafe { table_reaching(span, bytes, lent) }?;
        #[cfg(not(wz_rows_late))]
        let _ = (before, late);
        #[cfg(wz_rows_late)]
        let column = {
            let at = blocks.base().as_ptr() as usize;
            let before = before.saturating_add(at.wrapping_sub(span.as_ptr() as usize));
            let area = (blocks.area().as_ptr() as usize).wrapping_sub(at);
            let to_area = before.saturating_add(area);
            (before, to_area.saturating_add(blocks.area_bytes()))
        };
        let table = Self {
            blocks,
            spare: None,
            holders: None,
            lost: Doublings::new(),
            unkept: Doublings::new(),
            #[cfg(feature = "history-counts")]
            counts: None,
            #[cfg(wz_rows_late)]
            late: late.rows,
            #[cfg(wz_rows_late)]
            column,
        };
        #[cfg(wz_rows_late)]
        let table = {
            let mut table = table;
            table.end_at_committed();
            table
        };
        Some(table)
    }

    /// How far the arena's column is committed now.
    pub const fn late(&self) -> CacheLate {
        CacheLate {
            #[cfg(wz_rows_late)]
            rows: self.late,
        }
    }

    /// The bytes the control of an arena over `bytes` bytes takes.
    pub const fn control_bytes(bytes: usize) -> usize {
        Blocks::control_bytes(bytes)
    }

    /// The first byte of the column the arena ends.
    #[cfg(wz_rows_late)]
    fn column_start(&self) -> NonNull<u8> {
        // SAFETY: the arena's control lies so many bytes into the column (`Self::over_late`).
        unsafe { self.blocks.base().sub(self.column.0) }
    }

    /// End the blocks where the column's committed bytes do.
    #[cfg(wz_rows_late)]
    fn end_at_committed(&mut self) {
        let column = (self.column_start(), self.column.1);
        // SAFETY: the arena was made to the column's end, and what is committed only grows, so no
        // block has passed it.
        unsafe { self.blocks.end_at_committed(column, &self.late) };
    }

    /// A block of at least `bytes` bytes and the bytes it has, the pages it lies in committed first
    /// where they wait; `None` where the arena has none so long free or the system no page to give. An
    /// arena that has none borrows the places of its session's subscribers nobody holds until it does.
    pub fn take(&mut self, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        if self.spans_places(bytes) && self.is_borrowing() {
            let taken = self.blocks.take_from_end(bytes);
            if taken.is_some() {
                return taken;
            }
        }
        let taken = self.take_unborrowed(bytes);
        if taken.is_some() || self.spare.is_none() {
            return taken;
        }
        self.take_borrowing(bytes)
    }

    /// [`Self::take`] of an arena that has no block of `bytes` as it is.
    #[inline(never)]
    fn take_borrowing(&mut self, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        while self.borrow(bytes) {
            let taken = if self.spans_places(bytes) {
                self.blocks.take_from_end(bytes)
            } else {
                self.blocks.take(bytes)
            };
            if taken.is_some() {
                return taken;
            }
        }
        None
    }

    /// [`Self::take`] of what the arena has already.
    pub(crate) fn take_unborrowed(&mut self, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        #[cfg(wz_rows_late)]
        if self.late.waiting() != 0 {
            return self.take_reaching(bytes);
        }
        self.blocks.take(bytes)
    }

    /// [`Self::take`] of an arena with bytes that wait. Where they are too few for the block they are
    /// committed all the same, so a walk of the blocks counts every free byte there is
    /// (`each_block`), which a block let go of beside them may make long enough.
    #[cfg(wz_rows_late)]
    #[inline(never)]
    fn take_reaching(&mut self, bytes: usize) -> Option<(NonNull<u8>, usize)> {
        let (rows, room) = (self.column_start(), self.column.1);
        // SAFETY: the blocks end where `late` says the column is committed (`Self::over_late`), and
        // no other column of its account grows beside this call.
        let taken = unsafe {
            self.blocks
                .take_reaching(bytes, 0, (rows, room), &mut self.late)
        };
        if taken.is_some() || bytes > self.whole_bytes() || bytes <= self.tail_bytes() {
            return taken;
        }
        // SAFETY: as above; the column holds so many bytes.
        if unsafe { self.late.reach(rows, room) } {
            self.end_at_committed();
        }
        None
    }

    /// The bytes of the arena's own blocks, those not committed yet among them.
    #[cfg(wz_rows_late)]
    fn whole_bytes(&self) -> usize {
        let start = self.column_start().as_ptr() as usize;
        let own = (self.blocks.area().as_ptr() as usize).wrapping_add(self.below_own());
        self.column.1.saturating_sub(own.wrapping_sub(start))
    }

    /// The bytes of the arena no block has reached, those not committed yet among them.
    #[cfg(wz_rows_late)]
    fn tail_bytes(&self) -> usize {
        self.whole_bytes()
            .saturating_add(self.below_own())
            .saturating_sub(self.blocks.reached_bytes())
    }

    /// How many bytes of the arena's blocks are free, those not committed yet among them and, of the
    /// places it may borrow, those it has.
    pub fn free_bytes(&self) -> usize {
        let free = self.blocks.free_bytes();
        #[cfg(wz_rows_late)]
        let free = free
            .saturating_add(self.whole_bytes())
            .saturating_add(self.below_own())
            .saturating_sub(self.blocks.area_bytes());
        free
    }

    /// The bytes of the blocks held, those between the places it borrowed not among them.
    pub fn held_bytes(&self) -> usize {
        self.blocks
            .area_bytes()
            .saturating_sub(self.below_own())
            .saturating_add(self.borrowed_bytes())
            .saturating_sub(self.blocks.free_bytes())
    }

    /// The most blocks that can lie between those of `bytes` held bytes and the free ones.
    pub fn most_apart(&self, bytes: usize) -> usize {
        (self.held_bytes().saturating_sub(bytes) / LEAST_BLOCK).saturating_add(self.gaps())
    }

    /// The block the arena's holder finds its others from, by the holder's own name for it, and none
    /// until it says one.
    pub fn holders(&self) -> Option<NonZeroU32> {
        self.holders
    }

    /// Say it is `first`.
    pub fn set_holders(&mut self, first: Option<NonZeroU32>) {
        self.holders = first;
    }

    /// `history-counts` — Raise `counts` too for each sample its caches lose from here on.
    ///
    /// # Safety
    /// The counts stand where they are while the arena does.
    #[cfg(feature = "history-counts")]
    pub unsafe fn count_in(&mut self, counts: NonNull<HistoryCounts>) {
        self.counts = Some(CountsAt(counts));
    }

    /// Count a sample a cache of the arena's lost for want of room, and answer how many were where
    /// the log is to be told ([`Doublings::count`]).
    pub fn count_lost(&mut self) -> Option<u32> {
        #[cfg(feature = "history-counts")]
        if let Some(CountsAt(counts)) = self.counts {
            // SAFETY: `Self::count_in`'s: the counts stand while the arena does.
            HistoryCounts::raise(unsafe { &counts.as_ref().dropped });
        }
        self.lost.count()
    }

    /// [`Self::count_lost`] of a sample its cache had no room for, which was never kept: apart, so
    /// the many a full cache lets go of in turn hide none.
    pub fn count_unkept(&mut self) -> Option<u32> {
        #[cfg(feature = "history-counts")]
        if let Some(CountsAt(counts)) = self.counts {
            // SAFETY: as in [`Self::count_lost`].
            HistoryCounts::raise(unsafe { &counts.as_ref().not_kept });
        }
        self.unkept.count()
    }
}

impl Deref for CacheTable {
    type Target = Blocks;

    fn deref(&self) -> &Blocks {
        &self.blocks
    }
}

impl DerefMut for CacheTable {
    fn deref_mut(&mut self) -> &mut Blocks {
        &mut self.blocks
    }
}

/// The arena over the span of `bytes` bytes at `span`, its control on the span's first granule and
/// its blocks after it, none of them written: the form an arena of kept samples takes over a span
/// of its own. `None` where the span holds no control and least block.
///
/// # Safety
/// The span is valid for reads and writes, reached by nothing else while the arena lives, and
/// outlives it and every block taken from it.
pub unsafe fn table_over(span: NonNull<u8>, bytes: usize) -> Option<Blocks> {
    // SAFETY: the caller's.
    unsafe { table_reaching(span, bytes, 0) }
}

/// [`table_over`] of an arena that is to borrow `lent` bytes more: its control has the classes of a block
/// of them all, but where that is more than an eighth of the span.
///
/// # Safety
/// As [`table_over`]'s.
unsafe fn table_reaching(span: NonNull<u8>, bytes: usize, lent: usize) -> Option<Blocks> {
    let skip = span.as_ptr().align_offset(GRANULE);
    let bytes = bytes.checked_sub(skip)?;
    let reaching = Blocks::control_bytes(bytes.saturating_add(lent));
    let control = if reaching <= bytes / 8 {
        reaching
    } else {
        Blocks::control_bytes(bytes)
    };
    let area = bytes.checked_sub(control)?;
    // SAFETY: the caller's: the control and the blocks after it lie in the span, apart.
    unsafe {
        let at = span.add(skip);
        Blocks::new(at, at.add(control), area)
    }
}

/// What the span of an arena a program lends is laid on. A block of it lies on a [`GRANULE`],
/// which the arena skips to.
pub const ALIGN: usize = 8;

/// The bytes of a span of `bytes` an arena is laid over: its whole granules, none where they hold
/// no block beside the arena's control.
pub const fn table_bytes(bytes: usize) -> usize {
    let whole = bytes & !(GRANULE - 1);
    if whole < CacheTable::control_bytes(whole).saturating_add(LEAST_BLOCK) {
        return 0;
    }
    whole
}

/// The bytes an advanced subscriber holds samples back in, an arena of its own in its place
/// (`crate::held_place`): `ADVANCED_SUBSCRIBER_PENDING_BYTES` in whole granules, none where they
/// hold no block beside the arena's control.
pub const HOLD_BACK_BYTES: usize = table_bytes(crate::caps::ADVANCED_SUBSCRIBER_PENDING_BYTES);

/// The bytes at the start of an arena over `bytes` bytes its first block reaches: what an open that
/// commits its block in parts commits of it.
pub const fn first_bytes(bytes: usize) -> usize {
    CacheTable::control_bytes(bytes).saturating_add(LEAST_BLOCK)
}

/// [`first_bytes`] of an arena that is to borrow places, however many bytes they have.
pub const fn first_bytes_borrowing() -> usize {
    first_bytes(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each loss of an arena raises the one count it is of, in the counts the arena was told of, and a
    /// count at the most it can say stays there; an arena told of none counts in none. Turned red by a
    /// loss counted as the other, or a count that starts again at none.
    #[cfg(feature = "history-counts")]
    #[test]
    fn an_arenas_losses_raise_the_counts_it_was_told_of() {
        let mut memory = [0u128; 64];
        let start = NonNull::new(memory.as_mut_ptr().cast::<u8>()).expect("an array");
        // SAFETY: the span is the array, used by nothing else while the arena lives.
        let mut table = unsafe { CacheTable::over(start, 1024) }.expect("an arena");
        let counts = HistoryCounts::new();
        table.count_lost();
        table.count_unkept();
        assert_eq!((counts.dropped(), counts.not_kept()), (0, 0));
        // SAFETY: the counts stand to the end of the test, as the arena does.
        unsafe { table.count_in(NonNull::from(&counts)) };
        table.count_lost();
        table.count_lost();
        table.count_unkept();
        assert_eq!((counts.dropped(), counts.not_kept()), (2, 1));
        counts.dropped.store(u64::MAX, Relaxed);
        table.count_lost();
        assert_eq!((counts.dropped(), counts.not_kept()), (u64::MAX, 1));
    }

    /// A span is laid in whole granules and holds the control and a least block, or nothing. Turned
    /// red by a partial granule counted, or an arena of no block given bytes.
    #[test]
    fn a_span_is_whole_granules_that_hold_a_block_or_nothing() {
        assert_eq!(table_bytes(1639), 1632);
        let least = CacheTable::control_bytes(GRANULE) + LEAST_BLOCK;
        assert_eq!((table_bytes(least), table_bytes(least - 1)), (least, 0));
        assert_eq!(table_bytes(0), 0);
    }

    /// An arena over a span lays its control on the span's first granule and its blocks right
    /// after it, all of them free, and refuses a span with no room for a least block past the
    /// control. Turned red by a control laid off the granule, blocks laid apart from it, or a span
    /// of too few bytes taken.
    #[test]
    fn an_arena_over_a_span_lays_its_control_first_and_its_blocks_after() {
        let mut memory = [0u128; 64];
        let start = NonNull::new(memory.as_mut_ptr().cast::<u8>()).expect("an array");
        // SAFETY: a word into the array, which holds the span past it.
        let span = unsafe { start.add(ALIGN) };
        // SAFETY: the span lies in the array, used by nothing else while the arena lives.
        let table = unsafe { table_over(span, 1024 - ALIGN) }.expect("an arena");
        let control = CacheTable::control_bytes(1024 - GRANULE);
        // SAFETY: as above.
        assert_eq!(
            table.base(),
            unsafe { start.add(GRANULE) },
            "the first granule"
        );
        // SAFETY: as above.
        assert_eq!(table.area(), unsafe { start.add(GRANULE + control) });
        assert_eq!(table.area_bytes(), 1024 - GRANULE - control);
        assert_eq!(table.free_bytes(), table.area_bytes());
        // SAFETY: as above, and the arena before it is read no more.
        let whole = unsafe { CacheTable::over(span, 1024 - ALIGN) }.expect("an arena");
        assert_eq!((whole.base(), whole.area()), (table.base(), table.area()));
        assert_eq!(whole.free_bytes(), table.free_bytes());
        let least = CacheTable::control_bytes(GRANULE) + LEAST_BLOCK;
        assert_eq!(
            CacheTable::control_bytes(least),
            CacheTable::control_bytes(GRANULE)
        );
        // SAFETY: as above.
        assert!(unsafe { table_over(start, least - 1) }.is_none());
        // SAFETY: as above.
        assert!(unsafe { table_over(start, least) }.is_some());
    }

    /// Blocks of every length taken and given back in any order lie in an arena committed in parts where
    /// they lie in a whole one, and it refuses none the whole one has room for. Turned red by a take
    /// that is refused at the end of what is committed, or cut elsewhere for it.
    #[cfg(wz_rows_late)]
    #[test]
    fn an_arena_committed_in_parts_refuses_no_block_a_whole_one_has_room_for() {
        use wz_heap::late_commit::{recorded, LateBlock, LateRef, OpenCommit, PAGE};
        const PAGES: usize = 200;
        for before in [16, 48, 4_080] {
            let bytes = PAGES * PAGE - before;
            let whole_block = recorded::Block::of(PAGES);
            // SAFETY: the block outlives the arena, which alone uses it.
            let mut whole =
                unsafe { CacheTable::over(whole_block.0.add(before), bytes) }.expect("an arena");
            let block = recorded::Block::of(PAGES);
            let account = LateBlock::new(recorded::door);
            // SAFETY: the account and the block outlive the walk, its column and the arena, which
            // alone uses them.
            let mut late = unsafe {
                let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(&account)));
                let rows = walk
                    .column(0, 1, PAGES * PAGE, before + first_bytes(bytes))
                    .expect("the door answers");
                assert!(walk.finish(PAGES * PAGE));
                CacheTable::over_late(block.0.add(before), bytes, before, CacheLate::of(rows), 0)
                    .expect("an arena")
            };
            let mut held = alloc::vec::Vec::new();
            let (mut seed, mut refused) = (0x9E37_79B9_7F4A_7C15u64, 0);
            for _ in 0..20_000 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let pick = (seed >> 8) as usize;
                if seed % 5 < 3 {
                    let asked = 1 + pick % [64, 700, 9_000, 90_000][(seed >> 3) as usize % 4];
                    let (a, b) = (late.take(asked), whole.take(asked));
                    let at = |table: &CacheTable, taken: Option<(NonNull<u8>, usize)>| {
                        taken.map(|(at, len)| {
                            (at.as_ptr() as usize - table.area().as_ptr() as usize, len)
                        })
                    };
                    assert_eq!(at(&late, a), at(&whole, b), "{asked} bytes");
                    match (a, b) {
                        (Some((a, _)), Some((b, _))) => held.push((a, b)),
                        _ => refused += 1,
                    }
                } else if !held.is_empty() {
                    let (a, b) = held.swap_remove(pick % held.len());
                    // SAFETY: both were taken above and are given back once.
                    unsafe { assert_eq!(late.give(a), whole.give(b)) };
                }
                assert_eq!(late.free_bytes(), whole.free_bytes());
            }
            assert!(refused > 0, "CONTROL: the arenas were full");
        }
    }

    /// An arena that ends a column committed in parts hands out what one committed whole does, to its
    /// last byte, commits each chunk as a block first reaches it, and says all of its free bytes from
    /// the start; a block whose page the system refuses is refused, and taken once it gives one; and a
    /// block too long for what no block reached leaves none of it waiting. Turned red by blocks cut
    /// past what is committed, by an arena that ends where its first pages do, by one that commits
    /// ahead of its blocks, or by a walk of the blocks that misses bytes that wait.
    #[cfg(wz_rows_late)]
    #[test]
    fn an_arena_committed_in_parts_hands_out_what_a_whole_one_does() {
        use wz_heap::late_commit::{recorded, LateBlock, LateRef, OpenCommit, CHUNK, PAGE};
        const PAGES: usize = 40;
        const BEFORE: usize = 48;
        const SAMPLE: usize = 2_000;
        let bytes = PAGES * PAGE - BEFORE;
        let late_over = |block: &recorded::Block, account: &LateBlock| {
            // SAFETY: the account and the block outlive the walk, its column and the arena, which alone
            // uses them; the first bytes of the column are committed by the walk.
            unsafe {
                let account = LateRef::new(NonNull::from(account));
                let mut walk = OpenCommit::new(block.0, 0, account);
                let late = walk
                    .column(0, 1, PAGES * PAGE, BEFORE + first_bytes(bytes))
                    .expect("the door answers");
                assert!(walk.finish(PAGES * PAGE));
                CacheTable::over_late(block.0.add(BEFORE), bytes, BEFORE, CacheLate::of(late), 0)
                    .expect("an arena")
            }
        };
        let whole_block = recorded::Block::of(PAGES);
        // SAFETY: the block outlives the arena, which alone uses it.
        let mut whole =
            unsafe { CacheTable::over(whole_block.0.add(BEFORE), bytes) }.expect("an arena");

        let block = recorded::Block::of(PAGES);
        let account = LateBlock::new(recorded::door);
        let mut table = late_over(&block, &account);
        let waited = account.waiting();
        assert_eq!(
            waited,
            (PAGES - 1) * PAGE,
            "the first page alone is committed"
        );
        assert_eq!(table.free_bytes(), whole.free_bytes());
        while table.reached_bytes() + SAMPLE + LEAST_BLOCK <= table.area_bytes() {
            assert!(table.take(SAMPLE).is_some() && whole.take(SAMPLE).is_some());
        }
        assert_eq!(account.waiting(), waited, "nothing committed ahead");
        recorded::refuse_after(Some(0));
        let free = table.free_bytes();
        assert!(table.take(PAGE).is_none(), "the system gives no page");
        assert_eq!((table.free_bytes(), account.waiting()), (free, waited));
        recorded::refuse_after(None);
        assert!(table.take(PAGE).is_some() && whole.take(PAGE).is_some());
        assert_eq!(account.waiting(), waited - CHUNK, "one chunk");
        loop {
            let (late, all) = (table.take(SAMPLE), whole.take(SAMPLE));
            assert_eq!(late.map(|(_, len)| len), all.map(|(_, len)| len));
            assert_eq!(table.free_bytes(), whole.free_bytes());
            if all.is_none() {
                break;
            }
        }
        assert_eq!(account.waiting(), 0);

        let block = recorded::Block::of(PAGES);
        let account = LateBlock::new(recorded::door);
        let mut table = late_over(&block, &account);
        let half = table.free_bytes() / 2;
        assert!(table.take(half - PAGE).is_some());
        assert!(account.waiting() != 0);
        assert!(
            table.take(half + 2 * PAGE).is_none(),
            "past what no block reached"
        );
        assert_eq!(
            account.waiting(),
            0,
            "all of it is in the walk of the blocks"
        );
        assert_eq!(table.free_bytes(), table.blocks.free_bytes());
    }
}
