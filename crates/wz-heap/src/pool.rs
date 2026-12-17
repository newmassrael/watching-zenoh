// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A pool of fixed blocks, one class for each block layout a build takes, laid out in one span of
//! memory: what [`crate::take_block`] answers from in a build of `block-pool`, in place of the
//! global heap (`POOL`).
//!
//! A class holds blocks of one size and alignment, as many as its [`ClassSpec`] counts, and the
//! classes are laid out from the smallest. A take is answered by the smallest class whose blocks
//! hold the layout, from its list of given-back blocks or else from its next block never taken; a
//! class with none left refuses it, as does a layout no class holds, and no take passes on to a
//! larger class, so a table that lowers its count below the build's takes the block of the build's
//! count and no other table's. A block given back goes to the list of the class whose blocks hold
//! it, so a class never lends another's. Nothing is split or joined, so
//! nothing fragments: the classes and their counts are what the build states, and the pool's bytes
//! are [`pool_bytes`] of them (Bonwick, "The Slab Allocator", USENIX 1994, a cache of one object
//! size each).
//!
//! The record of each class lies at the head of the span, so a pool of any number of classes is
//! one type and its place outside the span is a few words. One lock guards the records where the
//! target has the atomics to make one, as a pool may be taken from by several threads; a target
//! with none runs one thread, which needs no lock.

use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::ptr::NonNull;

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

    /// The alignment a block has: the class's, at least a pointer's, since a block given back
    /// holds the place of the next free one.
    const fn block_align(&self) -> usize {
        let word = core::mem::align_of::<*mut u8>();
        if self.align < word {
            word
        } else {
            self.align
        }
    }

    /// The distance from one block to the next: the size, at least a pointer's, rounded up to the
    /// block's alignment.
    const fn stride(&self) -> usize {
        let word = core::mem::size_of::<*mut u8>();
        let size = if self.size < word { word } else { self.size };
        let align = self.block_align();
        size.div_ceil(align) * align
    }

    /// Whether a block of this class holds a take of `layout`.
    fn answers(&self, layout: Layout) -> bool {
        self.size >= layout.size() && self.block_align() >= layout.align()
    }
}

/// The bytes a pool of `classes` lays out of a span that starts at any address: the records of
/// the classes, then each class's blocks, each after the bytes its alignment may skip.
pub const fn pool_bytes(classes: &[ClassSpec]) -> usize {
    let mut bytes =
        core::mem::align_of::<Class>() - 1 + core::mem::size_of::<Class>() * classes.len();
    let mut at = 0;
    while at < classes.len() {
        let class = classes[at];
        bytes += class.block_align() - 1 + class.stride() * class.blocks;
        at += 1;
    }
    bytes
}

/// The record a pool keeps of one class, at the head of its span.
struct Class {
    spec: ClassSpec,
    /// The first block.
    start: *mut u8,
    /// How many blocks were ever taken: the next never taken is at this index.
    fresh: usize,
    /// The first given-back block, each holding the next one's place, or null.
    free: *mut u8,
}

impl Class {
    /// Whether the class's blocks hold `at`.
    fn holds(&self, at: *mut u8) -> bool {
        let start = self.start as usize;
        (start..start + self.spec.stride() * self.spec.blocks).contains(&(at as usize))
    }

    fn take(&mut self) -> Option<NonNull<u8>> {
        if let Some(free) = NonNull::new(self.free) {
            // SAFETY: a free block holds the place of the next free one, written when it was
            // given back, and is the class's, aligned for a pointer.
            self.free = unsafe { free.as_ptr().cast::<*mut u8>().read() };
            return Some(free);
        }
        if self.fresh == self.spec.blocks {
            return None;
        }
        // SAFETY: the block lies inside the class's blocks, laid out for `blocks` of them.
        let at = unsafe { self.start.add(self.fresh * self.spec.stride()) };
        self.fresh += 1;
        NonNull::new(at)
    }

    /// # Safety
    /// `at` is a block of this class taken and not given back since.
    unsafe fn give(&mut self, at: NonNull<u8>) {
        // SAFETY: the caller's contract: the block is the class's, aligned for a pointer and at
        // least a pointer long, and nothing reads it once given back.
        unsafe { at.as_ptr().cast::<*mut u8>().write(self.free) };
        self.free = at.as_ptr();
    }

    /// How many of the class's blocks are out: taken and not given back.
    fn out(&self) -> usize {
        let mut free = 0;
        let mut at = self.free;
        while !at.is_null() {
            free += 1;
            // SAFETY: as in `Self::take`.
            at = unsafe { at.cast::<*mut u8>().read() };
        }
        self.fresh - free
    }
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

/// Where a pool's records lie once laid out.
#[derive(Clone, Copy)]
struct Records {
    head: *mut Class,
    count: usize,
}

/// A pool of fixed blocks: none until [`Self::lay`] lays its classes out in a span.
pub struct BlockPool {
    records: UnsafeCell<Records>,
    lock: Lock,
}

// SAFETY: every reach of the records and of the blocks' links is under the pool's lock
// (`Lock::with`), or on the one thread of a target with no atomics; each block is handed out once.
unsafe impl Sync for BlockPool {}
// SAFETY: as `Sync`: the pool's pointers are into the span it was laid out in, which it owns.
unsafe impl Send for BlockPool {}

impl Default for BlockPool {
    fn default() -> Self {
        Self::new()
    }
}

impl BlockPool {
    /// A pool not laid out, which refuses every take.
    pub const fn new() -> Self {
        Self {
            records: UnsafeCell::new(Records {
                head: core::ptr::null_mut(),
                count: 0,
            }),
            lock: Lock::new(),
        }
    }

    /// Lay `classes` out in the span of `bytes` at `memory`, and say whether they were: classes not
    /// ordered from the smallest, or a span shorter than [`pool_bytes`] of them, lay out nothing,
    /// and a pool laid out once keeps its span.
    ///
    /// # Safety
    /// The span is the pool's alone for as long as the pool is taken from, readable and writable.
    pub unsafe fn lay(&self, classes: &[ClassSpec], memory: NonNull<u8>, bytes: usize) -> bool {
        let ordered = classes.windows(2).all(|pair| pair[0].size <= pair[1].size);
        if !ordered || bytes < pool_bytes(classes) {
            return false;
        }
        self.lock.with(|| {
            // SAFETY: under the pool's lock.
            let records = unsafe { &mut *self.records.get() };
            if !records.head.is_null() {
                return false;
            }
            let at = memory.as_ptr();
            // SAFETY: the span holds the records after the bytes their alignment skips, and each
            // class's blocks after theirs (`pool_bytes`, checked above).
            unsafe {
                let head = at
                    .add(at.align_offset(core::mem::align_of::<Class>()))
                    .cast::<Class>();
                let mut next = head.add(classes.len()).cast::<u8>();
                for (index, spec) in classes.iter().enumerate() {
                    let start = next.add(next.align_offset(spec.block_align()));
                    head.add(index).write(Class {
                        spec: *spec,
                        start,
                        fresh: 0,
                        free: core::ptr::null_mut(),
                    });
                    next = start.add(spec.stride() * spec.blocks);
                }
                *records = Records {
                    head,
                    count: classes.len(),
                };
            }
            true
        })
    }

    /// The records under the pool's lock, for `run`.
    fn with_classes<R>(&self, run: impl FnOnce(&mut [Class]) -> R) -> R {
        self.lock.with(|| {
            // SAFETY: under the pool's lock; the records lie in the span `lay` wrote them in, or
            // there are none.
            let classes = unsafe {
                let records = *self.records.get();
                match NonNull::new(records.head) {
                    Some(head) => core::slice::from_raw_parts_mut(head.as_ptr(), records.count),
                    None => &mut [],
                }
            };
            run(classes)
        })
    }

    /// A block of `layout`, zero where `zeroed` says, of the smallest class that holds it; `None`
    /// where no class holds the layout or that class has no block left, which takes nothing.
    pub fn take(&self, layout: Layout, zeroed: bool) -> Option<NonNull<u8>> {
        let block = self.with_classes(|classes| {
            classes
                .iter_mut()
                .find(|class| class.spec.answers(layout))?
                .take()
        })?;
        if zeroed {
            // SAFETY: the block is the caller's now, `layout.size()` bytes long.
            unsafe { block.as_ptr().write_bytes(0, layout.size()) };
        }
        Some(block)
    }

    /// Give back a block [`Self::take`] answered for `layout`, to the class whose blocks hold it.
    ///
    /// # Safety
    /// `at` is a block this pool's `take` answered for `layout`, given back once and read by
    /// nothing after.
    pub unsafe fn give(&self, at: NonNull<u8>, layout: Layout) {
        self.with_classes(|classes| {
            let lent_by = classes.iter().position(|class| class.holds(at.as_ptr()));
            debug_assert!(
                lent_by.is_some(),
                "a block given back to a pool that did not lend it"
            );
            debug_assert_eq!(
                lent_by,
                classes.iter().position(|class| class.spec.answers(layout)),
                "a block given back by a layout of another class"
            );
            let Some(class) = lent_by.and_then(|index| classes.get_mut(index)) else {
                return;
            };
            debug_assert_eq!(
                (at.as_ptr() as usize - class.start as usize) % class.spec.stride(),
                0,
                "a block given back at no block's start"
            );
            // SAFETY: the caller's contract: a block of this class, out.
            unsafe { class.give(at) };
        });
    }

    /// How many blocks of the class at `index` are out: taken and not given back.
    pub fn out(&self, index: usize) -> usize {
        self.with_classes(|classes| classes.get(index).map_or(0, Class::out))
    }
}

/// The pool every block of a `block-pool` build is taken from and given back to; it refuses every
/// take until the program lays it out.
#[cfg(feature = "block-pool")]
pub static POOL: BlockPool = BlockPool::new();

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

    fn laid() -> (BlockPool, Vec<u8>) {
        let pool = BlockPool::new();
        let mut memory = vec![0u8; pool_bytes(&CLASSES)];
        let at = NonNull::new(memory.as_mut_ptr()).expect("a span");
        // SAFETY: the span is the pool's for as long as the test holds both.
        assert!(
            unsafe { pool.lay(&CLASSES, at, memory.len()) },
            "CONTROL: the span fits"
        );
        (pool, memory)
    }

    fn layout(size: usize, align: usize) -> Layout {
        Layout::from_size_align(size, align).expect("a layout")
    }

    /// Every session filled to its plan's counts is answered every block, each aligned, each its
    /// own, from a span of exactly the pool's bytes; the take past a class's count is refused and
    /// leaves the class as it was. Turned red by a pool laid out short of a class's blocks, or by a
    /// block lent twice.
    #[test]
    fn every_session_filled_to_its_plan_is_refused_no_take() {
        let (pool, _memory) = laid();
        let mut taken = Vec::new();
        for (index, class) in CLASSES.iter().enumerate() {
            for _ in 0..class.blocks {
                let at = pool
                    .take(layout(class.size, class.align), false)
                    .expect("a block within the plan");
                assert_eq!(at.as_ptr() as usize % class.align, 0, "aligned");
                taken.push(at.as_ptr() as usize);
            }
            assert_eq!(
                pool.out(index),
                class.blocks,
                "every block of the class out"
            );
            assert!(
                pool.take(layout(class.size, class.align), false).is_none(),
                "past the class's count"
            );
            assert_eq!(pool.out(index), class.blocks, "the refusal took nothing");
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
        assert_eq!(pool.out(1), 0, "given back");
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
        for _ in 0..SESSIONS {
            let at = pool.take(lowered, false).expect("a column's block");
            // SAFETY: the block is a whole block of the column class, 192 bytes, the test's.
            unsafe { at.as_ptr().write_bytes(0x5a, 8 * 24) };
        }
        assert_eq!(pool.out(2), SESSIONS, "every block of the column class out");
        let small = layout(24, 8);
        for _ in 0..2 * SESSIONS {
            pool.take(small, false)
                .expect("a block of the 40-byte class");
        }
        assert_eq!(pool.out(1), 2 * SESSIONS, "the 40-byte class answered them");
        assert!(
            pool.take(small, false).is_none(),
            "its class has no block left"
        );
        assert_eq!(pool.out(2), SESSIONS, "and no larger class lent one");
        assert!(
            pool.take(lowered, false).is_none(),
            "the column class has none either"
        );
    }

    /// Classes not ordered from the smallest lay out nothing: a take would meet a larger class
    /// before the one that holds it. Turned red by `lay` accepting them.
    #[test]
    fn classes_not_ordered_from_the_smallest_lay_out_nothing() {
        let pool = BlockPool::new();
        let unordered = [CLASSES[1], CLASSES[0]];
        let mut memory = vec![0u8; pool_bytes(&unordered)];
        let at = NonNull::new(memory.as_mut_ptr()).expect("a span");
        // SAFETY: the span is the pool's for the test.
        assert!(
            !unsafe { pool.lay(&unordered, at, memory.len()) },
            "unordered"
        );
        assert!(pool.take(layout(4, 4), false).is_none(), "nothing lent");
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

    /// A span short of the classes lays out nothing and lends nothing, and a pool is laid out
    /// once. Turned red by a pool that lays its classes past the span it was handed.
    #[test]
    fn a_span_short_of_the_classes_lays_out_nothing() {
        let pool = BlockPool::new();
        let mut memory = vec![0u8; pool_bytes(&CLASSES) - 1];
        let at = NonNull::new(memory.as_mut_ptr()).expect("a span");
        // SAFETY: the span is the pool's for the test.
        assert!(!unsafe { pool.lay(&CLASSES, at, memory.len()) }, "short");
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
