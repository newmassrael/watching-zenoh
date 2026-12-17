// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A pool of fixed blocks, one class for each block layout a build takes, laid out in one span of
//! memory as a table of chunks ([`ChunkTable`]): what [`crate::take_block`] answers from in a
//! build of `block-pool`, in place of the global heap (`POOL`).
//!
//! A class holds blocks of one size and alignment, as many as its [`ClassSpec`] counts. A take is
//! answered by the smallest class whose blocks hold the layout, from its free list; a class with
//! none left refuses it, as does a layout no class holds, and no take passes on to a larger class,
//! so a table that lowers its count below the build's takes the block of the build's count and no
//! other table's. A block given back goes to the class whose chunks it lies in, so a class never
//! lends another's. Nothing is split or joined, so nothing fragments: the classes and their counts
//! are what the build states, and the pool's bytes are [`pool_bytes`] of them (Bonwick, "The Slab
//! Allocator", USENIX 1994, a cache of one object size each).
//!
//! The free lists, the take and the give-back are the table's, the one body every pool of fixed
//! blocks takes; the pool adds what a block of the heap asks beside them. Its classes are laid from
//! the largest alignment, each block's size a multiple of its own, so every block of a span aligned
//! for the first class is aligned for its own. And one lock guards the table where the target has
//! the atomics to make one, as a pool may be taken from by several threads; a target with none
//! runs one thread, which needs no lock. The lock is a shell around the table and nothing of the
//! table's is kept beside it.

use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::ptr::NonNull;

use crate::chunks::{ChunkClass, ChunkPlan, ChunkTable, LINK_BYTES};

/// The most classes a pool lays: the classes a build's plan states fit under it, and the classes
/// it does not state are of no chunk.
pub const POOL_CLASSES: usize = 64;

/// One class of a pool: `blocks` blocks of `size` bytes, each aligned to `align`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassSpec {
    /// The bytes of a block, as the layout a take asks names them.
    pub size: usize,
    /// The alignment every block of the class has, a power of two.
    pub align: usize,
    /// How many blocks the class holds.
    pub blocks: usize,
}

impl ClassSpec {
    /// A class of `blocks` blocks of `size` bytes aligned to `align`.
    pub const fn new(size: usize, align: usize, blocks: usize) -> Self {
        Self {
            size,
            align,
            blocks,
        }
    }

    /// The alignment a block has: the class's, at least a link's, since a chunk's size is a whole
    /// number of links.
    const fn block_align(&self) -> usize {
        if self.align < LINK_BYTES {
            LINK_BYTES
        } else {
            self.align
        }
    }

    /// The bytes of a block as its chunk holds them: the size, at least a link, rounded up to the
    /// block's alignment.
    const fn stride(&self) -> usize {
        let size = if self.size < LINK_BYTES {
            LINK_BYTES
        } else {
            self.size
        };
        size.next_multiple_of(self.block_align())
    }

    /// The class as the table lays it.
    const fn chunks(&self) -> ChunkClass {
        ChunkClass {
            size: self.stride(),
            count: self.blocks,
        }
    }
}

/// The class of no block, which a pool lays for each class its plan does not state.
const NO_CLASS: ClassSpec = ClassSpec::new(0, 1, 0);

/// The bytes a pool of `classes` lays out of a span that starts at any address: the bytes its
/// largest alignment may skip, then each class's blocks.
pub const fn pool_bytes(classes: &[ClassSpec]) -> usize {
    let mut align = 1;
    let mut bytes = 0;
    let mut at = 0;
    while at < classes.len() {
        let class = classes[at];
        if class.block_align() > align {
            align = class.block_align();
        }
        bytes += class.stride() * class.blocks;
        at += 1;
    }
    align - 1 + bytes
}

/// The lock of a pool: a flag taken by an exchange, on a target with the atomics for one.
struct Lock {
    #[cfg(target_has_atomic = "8")]
    held: core::sync::atomic::AtomicBool,
}

impl Lock {
    const fn new() -> Self {
        Self {
            #[cfg(target_has_atomic = "8")]
            held: core::sync::atomic::AtomicBool::new(false),
        }
    }

    fn with<R>(&self, run: impl FnOnce() -> R) -> R {
        #[cfg(target_has_atomic = "8")]
        while self
            .held
            .compare_exchange_weak(
                false,
                true,
                core::sync::atomic::Ordering::Acquire,
                core::sync::atomic::Ordering::Relaxed,
            )
            .is_err()
        {
            core::hint::spin_loop();
        }
        let answer = run();
        #[cfg(target_has_atomic = "8")]
        self.held
            .store(false, core::sync::atomic::Ordering::Release);
        answer
    }
}

/// A pool of fixed blocks of at most `N` classes: none until [`Self::lay`] lays its classes out
/// in a span.
pub struct BlockPool<const N: usize> {
    table: UnsafeCell<ChunkTable<N>>,
    lock: Lock,
}

// SAFETY: every reach of the table is under the pool's lock (`Lock::with`), or on the one thread
// of a target with no atomics; the table hands each block out once.
unsafe impl<const N: usize> Sync for BlockPool<N> {}

impl<const N: usize> Default for BlockPool<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> BlockPool<N> {
    /// A pool not laid out, which refuses every take.
    pub const fn new() -> Self {
        Self {
            table: UnsafeCell::new(ChunkTable::none()),
            lock: Lock::new(),
        }
    }

    /// Lay `classes` out in the span of `bytes` at `memory`, and say whether they were: more
    /// classes than the pool lays, classes no table is laid by, or a span shorter than
    /// [`pool_bytes`] of them lay out nothing, and a pool laid out once keeps its span.
    ///
    /// # Safety
    /// The span is the pool's alone for as long as the pool is taken from, readable and writable.
    pub unsafe fn lay(&self, classes: &[ClassSpec], memory: NonNull<u8>, bytes: usize) -> bool {
        if classes.len() > N || bytes < pool_bytes(classes) {
            return false;
        }
        let mut laid = [NO_CLASS; N];
        let Some(stated) = laid.get_mut(..classes.len()) else {
            return false;
        };
        stated.copy_from_slice(classes);
        stated.sort_unstable_by_key(|class| core::cmp::Reverse(class.block_align()));
        let first = stated.first().map_or(1, ClassSpec::block_align);
        let Some(plan) = ChunkPlan::of(&laid.map(|class| class.chunks())) else {
            return false;
        };
        let start = memory.as_ptr().align_offset(first);
        if start
            .checked_add(plan.bytes())
            .is_none_or(|end| end > bytes)
        {
            return false;
        }
        self.lock.with(|| {
            // SAFETY: under the pool's lock.
            let table = unsafe { &mut *self.table.get() };
            if table.bytes() != 0 {
                return false;
            }
            // SAFETY: the caller's: the span is the pool's, and the plan's bytes from `start` lie
            // in it (checked above); `lay_dirty` writes each chunk's link, whatever the span held.
            unsafe { table.lay_dirty(memory.add(start), &plan) }
        })
    }

    /// The table under the pool's lock, for `run`.
    fn with_table<R>(&self, run: impl FnOnce(&mut ChunkTable<N>) -> R) -> R {
        self.lock.with(|| {
            // SAFETY: under the pool's lock.
            run(unsafe { &mut *self.table.get() })
        })
    }

    /// A block of `layout`, zero where `zeroed` says, of the smallest class that holds it; `None`
    /// where no class holds the layout or that class has no block left, which takes nothing.
    pub fn take(&self, layout: Layout, zeroed: bool) -> Option<NonNull<u8>> {
        let block = self.with_table(|table| {
            let class = table.class_for_aligned(layout.size(), layout.align())?;
            table.take_place(class)
        })?;
        if zeroed {
            // SAFETY: the block is the caller's now, `layout.size()` bytes long.
            unsafe { block.as_ptr().write_bytes(0, layout.size()) };
        }
        Some(block)
    }

    /// Give back a block [`Self::take`] answered for `layout`, to the class whose chunks it lies
    /// in.
    ///
    /// # Safety
    /// `at` is a block this pool's `take` answered for `layout`, given back once and read by
    /// nothing after.
    pub unsafe fn give(&self, at: NonNull<u8>, layout: Layout) {
        self.with_table(|table| {
            let lent_by = table.id_of(at).and_then(|id| table.class_of(id));
            debug_assert!(
                lent_by.is_some(),
                "a block given back to a pool that did not lend it, or at no block's start"
            );
            debug_assert_eq!(
                lent_by,
                table.class_for_aligned(layout.size(), layout.align()),
                "a block given back by a layout of another class"
            );
            table.give_place(at);
        });
    }

    /// How many blocks of the class that answers `layout` are out: taken and not given back.
    pub fn out(&self, layout: Layout) -> usize {
        self.with_table(|table| {
            table
                .class_for_aligned(layout.size(), layout.align())
                .map_or(0, |class| {
                    table.capacity(class).wrapping_sub(table.free_in(class))
                })
        })
    }
}

/// The pool every block of a `block-pool` build is taken from and given back to; it refuses every
/// take until the program lays it out.
#[cfg(feature = "block-pool")]
pub static POOL: BlockPool<POOL_CLASSES> = BlockPool::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// The classes of a plan of three sessions, each of one place of 4 bytes, two of 40 and a
    /// column of eight rows of 24 bytes, from the smallest.
    const SESSIONS: usize = 3;
    const CLASSES: [ClassSpec; 3] = [
        ClassSpec::new(4, 4, SESSIONS),
        ClassSpec::new(40, 8, 2 * SESSIONS),
        ClassSpec::new(8 * 24, 8, SESSIONS),
    ];

    /// A pool of the classes stated, over a span of exactly their bytes, which the test holds as
    /// long as the pool.
    fn laid_of(classes: &[ClassSpec]) -> (BlockPool<4>, Vec<u8>) {
        let pool = BlockPool::new();
        let mut memory = vec![0xa5u8; pool_bytes(classes)];
        let at = NonNull::new(memory.as_mut_ptr()).expect("a span");
        // SAFETY: the span is the pool's for as long as the test holds both.
        assert!(
            unsafe { pool.lay(classes, at, memory.len()) },
            "CONTROL: the span fits"
        );
        (pool, memory)
    }

    fn laid() -> (BlockPool<4>, Vec<u8>) {
        laid_of(&CLASSES)
    }

    fn layout(size: usize, align: usize) -> Layout {
        Layout::from_size_align(size, align).expect("a layout")
    }

    /// Every session filled to its plan's counts is answered every block, each aligned, each its
    /// own, from a span of exactly the pool's bytes that held any bytes; the take past a class's
    /// count is refused and leaves the class as it was. Turned red by a pool laid out short of a
    /// class's blocks, or by a block lent twice.
    #[test]
    fn every_session_filled_to_its_plan_is_refused_no_take() {
        let (pool, _memory) = laid();
        let mut taken = Vec::new();
        for class in &CLASSES {
            let asked = layout(class.size, class.align);
            for _ in 0..class.blocks {
                let at = pool.take(asked, false).expect("a block within the plan");
                assert_eq!(at.as_ptr() as usize % class.align, 0, "aligned");
                taken.push(at.as_ptr() as usize);
            }
            assert_eq!(
                pool.out(asked),
                class.blocks,
                "every block of the class out"
            );
            assert!(pool.take(asked, false).is_none(), "past the class's count");
            assert_eq!(pool.out(asked), class.blocks, "the refusal took nothing");
        }
        let all = taken.len();
        taken.sort_unstable();
        taken.dedup();
        assert_eq!(taken.len(), all, "no block lent twice");
    }

    /// A block given back is lent again by its own class, and a zeroed take reads zero though the
    /// block was written. A layout no class answers is refused. Turned red by a give-back that
    /// loses the block, or by a zeroed take that hands it out as it was left.
    #[test]
    fn a_block_given_back_is_lent_again_by_its_class() {
        let (pool, _memory) = laid();
        let key = layout(40, 8);
        let first = pool.take(key, false).expect("a key's block");
        // SAFETY: the block is the test's, 40 bytes.
        unsafe { first.as_ptr().write_bytes(0xa5, 40) };
        // SAFETY: taken for this layout and given back once.
        unsafe { pool.give(first, key) };
        assert_eq!(pool.out(key), 0, "given back");
        let again = pool.take(key, true).expect("the block again");
        assert_eq!(again, first, "the class lends the block it was given back");
        // SAFETY: as above.
        let bytes = unsafe { core::slice::from_raw_parts(again.as_ptr(), 40) };
        assert!(bytes.iter().all(|byte| *byte == 0), "zeroed where asked");
        assert!(
            pool.take(layout(8 * 24 + 1, 8), false).is_none(),
            "no class holds a byte past the largest"
        );
        assert!(
            pool.take(layout(40, 64), false).is_none(),
            "nor that alignment"
        );
    }

    /// A layout below a class's size takes a block of the smallest class that holds it, as a
    /// column of a count lowered below the build's takes its build's block; a take past that
    /// class's blocks is refused and takes none of a larger class's. Turned red by a take answered
    /// only at its exact size, or by one that passes on to a larger class.
    #[test]
    fn a_smaller_layout_takes_its_smallest_class_and_no_larger() {
        let (pool, _memory) = laid();
        let lowered = layout(5 * 24, 8);
        let column = layout(8 * 24, 8);
        for _ in 0..SESSIONS {
            let at = pool.take(lowered, false).expect("a column's block");
            // SAFETY: the block is a whole block of the column class, 192 bytes, the test's.
            unsafe { at.as_ptr().write_bytes(0x5a, 8 * 24) };
        }
        assert_eq!(
            pool.out(column),
            SESSIONS,
            "every block of the column class out"
        );
        let small = layout(24, 8);
        for _ in 0..2 * SESSIONS {
            pool.take(small, false)
                .expect("a block of the 40-byte class");
        }
        assert_eq!(
            pool.out(layout(40, 8)),
            2 * SESSIONS,
            "the 40-byte class answered them"
        );
        assert!(
            pool.take(small, false).is_none(),
            "its class has no block left"
        );
        assert_eq!(pool.out(column), SESSIONS, "and no larger class lent one");
        assert!(
            pool.take(lowered, false).is_none(),
            "the column class has none either"
        );
    }

    /// Classes stated in any order, of alignments that differ, lay out every block aligned for its
    /// class, and a take is answered by the smallest class that holds it whatever the order. Turned
    /// red by classes laid in the order stated, which leaves a block of the class of 16 after an
    /// odd count of blocks of 8 unaligned, or by a take answered by the first class that holds it.
    #[test]
    fn classes_in_any_order_are_laid_aligned_and_the_smallest_answers() {
        let classes = [
            ClassSpec::new(24, 8, 3),
            ClassSpec::new(48, 16, 2),
            ClassSpec::new(4, 1, 1),
            ClassSpec::new(32, 16, 2),
        ];
        let (pool, _memory) = laid_of(&classes);
        for class in &classes {
            let asked = layout(class.size, class.align);
            for _ in 0..class.blocks {
                let at = pool.take(asked, false).expect("a block within the plan");
                assert_eq!(at.as_ptr() as usize % class.block_align(), 0, "aligned");
            }
        }
        let (pool, _memory) = laid_of(&classes);
        pool.take(layout(30, 8), false).expect("a block of 32");
        assert_eq!(
            pool.out(layout(32, 16)),
            1,
            "the class of 32 is the smallest of 30"
        );
        assert_eq!(pool.out(layout(48, 16)), 0, "not the class of 48");
        assert!(
            pool.take(layout(24, 16), false).is_some(),
            "an alignment of 16 passes over the class of 24"
        );
        assert_eq!(pool.out(layout(32, 16)), 2);
        assert_eq!(pool.out(layout(24, 8)), 0);
    }

    /// A block given back by a layout of another class fails at once in a build with debug
    /// assertions, rather than entering the list of blocks of another size. Turned red by a
    /// give-back that files a block by the layout it is handed and not by where it lies.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "a block given back by a layout of another class")]
    fn a_block_given_back_by_another_classs_layout_fails() {
        let (pool, _memory) = laid();
        let at = pool.take(layout(4, 4), false).expect("a place");
        // SAFETY: deliberately the wrong layout, which the assertion stops before it is filed.
        unsafe { pool.give(at, layout(40, 8)) };
    }

    /// A span short of the classes, or more classes than the pool lays, lays out nothing and lends
    /// nothing, and a pool is laid out once. Turned red by a pool that lays its classes past the
    /// span it was handed, or past its count of classes.
    #[test]
    fn a_span_short_of_the_classes_lays_out_nothing() {
        let pool = BlockPool::<4>::new();
        let mut memory = vec![0u8; pool_bytes(&CLASSES) - 1];
        let at = NonNull::new(memory.as_mut_ptr()).expect("a span");
        // SAFETY: the span is the pool's for the test.
        assert!(!unsafe { pool.lay(&CLASSES, at, memory.len()) }, "short");
        assert!(pool.take(layout(4, 4), false).is_none(), "nothing lent");
        let five = [CLASSES[0]; 5];
        let mut memory = vec![0u8; pool_bytes(&five)];
        let at = NonNull::new(memory.as_mut_ptr()).expect("a span");
        // SAFETY: as above.
        assert!(
            !unsafe { pool.lay(&five, at, memory.len()) },
            "past four classes"
        );
        assert!(pool.take(layout(4, 4), false).is_none(), "nothing lent");
        let (laid, mut memory) = laid();
        let again = NonNull::new(memory.as_mut_ptr()).expect("a span");
        // SAFETY: as above.
        assert!(
            !unsafe { laid.lay(&CLASSES, again, memory.len()) },
            "laid out once"
        );
    }
}
