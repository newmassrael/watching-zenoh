// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The global heap as an [`Allocator`] ([`GlobalHeap`]), and the one body every block of it is
//! taken through ([`take_block`]) and given back through ([`give_block`]).
//!
//! The crates that take blocks of the heap for themselves (the session core's on-use tables and
//! keys, the cooperative runtime's task table, timer slots and kept values, the engine's places)
//! call this pair rather than the allocator's entry. Each of their sites is a call of one body that
//! is never inlined and generic over nothing, so the argument setup of the allocator's call is
//! compiled once, and a refusal of the heap is answered as `None` at every site rather than ending
//! the process. The pattern is `alloc::raw_vec`'s non-generic `finish_grow`, applied to every
//! block and not to growth alone.
//!
//! A block is the global allocator's, so a caller may hand a block taken for a type's layout to a
//! `Box` of that type, whose drop gives it back to the same heap. In a build of `block-pool` it is
//! not: the pair answers from the pool of fixed blocks the program laid out (`pool::POOL`) and
//! never from a heap, so a block goes back through [`give_block`] alone. A build of neither
//! (`heap` off, `block-pool` off) holds no heap and answers no block.
//!
//! Beside the pair lies the one form every pool of fixed blocks takes ([`chunks`]), the pool's
//! among them, and the account of a block whose pages are committed as its tables first reach
//! them ([`late_commit`], `commit-rows`), which a table of chunks commits by. And the one good-fit
//! allocator over a span ([`tlsf`]), whose blocks are of any size the span holds.

#![no_std]

#[cfg(all(feature = "heap", not(feature = "block-pool")))]
extern crate alloc;
#[cfg(any(test, feature = "test-doors"))]
extern crate std;

mod atomic;
mod block;
pub mod chunks;
#[cfg(feature = "commit-rows")]
pub mod late_commit;
pub mod pool;
pub mod tlsf;

pub use block::Block;

use core::alloc::Layout;
use core::ptr::NonNull;

use wz_runtime_core::Allocator;

/// The global heap (`#[global_allocator]`, or the system's where the program names none), as the
/// runtime services' [`Allocator`]; in a build of `block-pool`, the pool every block is taken from.
#[derive(Clone, Copy, Debug, Default)]
pub struct GlobalHeap;

impl Allocator for GlobalHeap {
    fn alloc(&self, layout: Layout) -> Option<NonNull<u8>> {
        take_block(layout, false)
    }

    unsafe fn dealloc(&self, ptr: NonNull<u8>, layout: Layout) {
        // SAFETY: the trait's contract: `ptr` is what `alloc` (`take_block`) answered for
        // `layout`, given back once.
        unsafe { give_block(ptr, layout) }
    }
}

/// A block of `layout` from the global heap, its bytes zero where `zeroed` says; `None` where the
/// heap refuses it, or where the layout is of no bytes, which takes nothing. In a build of
/// `block-pool` the block is the pool's, and the pool refuses as the heap would: a layout no class
/// of it answers, or one whose class has no block left.
#[inline(never)]
pub fn take_block(layout: Layout, zeroed: bool) -> Option<NonNull<u8>> {
    if layout.size() == 0 {
        return None;
    }
    // SAFETY: the layout's size is not zero.
    unsafe { take_from_source(layout, zeroed) }
}

/// Give back a block [`take_block`] answered for `layout`.
///
/// # Safety
/// `at` is a block `take_block` answered for `layout`, given back once and read by nothing after.
#[inline(never)]
pub unsafe fn give_block(at: NonNull<u8>, layout: Layout) {
    // SAFETY: the caller's contract: `take_block` answered `at` for this layout, which has bytes,
    // since it answers no block for a layout of none.
    unsafe { give_to_source(at, layout) }
}

/// A block of the pool, whose layout has bytes.
///
/// # Safety
/// `layout` has bytes.
#[cfg(feature = "block-pool")]
#[inline(always)]
unsafe fn take_from_source(layout: Layout, zeroed: bool) -> Option<NonNull<u8>> {
    pool::POOL.take(layout, zeroed)
}

/// A block of the global heap, whose layout has bytes.
///
/// # Safety
/// `layout` has bytes.
#[cfg(all(feature = "heap", not(feature = "block-pool")))]
#[inline(always)]
unsafe fn take_from_source(layout: Layout, zeroed: bool) -> Option<NonNull<u8>> {
    // SAFETY: the caller's contract: the layout has bytes.
    NonNull::new(unsafe {
        if zeroed {
            alloc::alloc::alloc_zeroed(layout)
        } else {
            alloc::alloc::alloc(layout)
        }
    })
}

/// # Safety
/// `at` is a block `take_from_source` answered for `layout`, given back once.
#[cfg(feature = "block-pool")]
#[inline(always)]
unsafe fn give_to_source(at: NonNull<u8>, layout: Layout) {
    // SAFETY: the caller's contract: the pool gave `at` for this layout.
    unsafe { pool::POOL.give(at, layout) }
}

/// # Safety
/// `at` is a block `take_from_source` answered for `layout`, given back once.
#[cfg(all(feature = "heap", not(feature = "block-pool")))]
#[inline(always)]
unsafe fn give_to_source(at: NonNull<u8>, layout: Layout) {
    // SAFETY: the caller's contract: the heap gave `at` for this layout, which has bytes.
    unsafe { alloc::alloc::dealloc(at.as_ptr(), layout) }
}

/// No block: a build of neither the heap nor the pool holds none to give.
///
/// # Safety
/// None: nothing is read or written.
#[cfg(not(any(feature = "heap", feature = "block-pool")))]
#[inline(always)]
unsafe fn take_from_source(_layout: Layout, _zeroed: bool) -> Option<NonNull<u8>> {
    None
}

/// # Safety
/// None: `take_from_source` answers no block, so no block comes back.
#[cfg(not(any(feature = "heap", feature = "block-pool")))]
#[inline(always)]
unsafe fn give_to_source(_at: NonNull<u8>, _layout: Layout) {}

#[cfg(all(test, feature = "block-pool"))]
mod pool_tests {
    use super::*;
    use pool::{pool_bytes, ClassSpec};
    use std::boxed::Box;
    use std::vec;

    /// A build of `block-pool` takes no block before the program lays its pool out, then every
    /// block from the pool, of the classes it states alone, and gives each back to it. Turned red by
    /// a `take_block` that answers from a heap in this build.
    #[test]
    fn a_pool_build_takes_from_the_pool_alone() {
        const CLASSES: [ClassSpec; 1] = [ClassSpec::new(64, 16, 2)];
        let layout = Layout::from_size_align(64, 16).expect("a layout");
        assert!(take_block(layout, false).is_none(), "no pool laid out");
        let span: &'static mut [u8] = Box::leak(vec![0u8; pool_bytes(&CLASSES)].into_boxed_slice());
        let bytes = span.len();
        let at = NonNull::new(span.as_mut_ptr()).expect("a span");
        // SAFETY: the span is leaked, the pool's for the rest of the process.
        assert!(
            unsafe { pool::POOL.lay(&CLASSES, at, bytes) },
            "CONTROL: laid out"
        );
        let first = take_block(layout, true).expect("a block of the class");
        let second = take_block(layout, false).expect("the class's other block");
        let start = at.as_ptr() as usize;
        for block in [first, second] {
            let place = block.as_ptr() as usize;
            assert!(
                (start..start + bytes).contains(&place),
                "a block of the pool's span"
            );
        }
        assert!(
            take_block(layout, false).is_none(),
            "the class has no third"
        );
        assert!(
            take_block(Layout::from_size_align(65, 8).expect("a layout"), false).is_none(),
            "no class holds 65 bytes"
        );
        // SAFETY: each taken for `layout` above and given back once.
        unsafe {
            give_block(first, layout);
            give_block(second, layout);
        }
        assert_eq!(pool::POOL.out(layout), 0, "both back in the pool");
        let again = GlobalHeap
            .alloc(layout)
            .expect("the allocator's entry is the same body");
        assert_eq!(again, second, "the block given back last is lent first");
        let Ok(owned) = Block::try_new([7u8; 64]) else {
            panic!("the class has its other block");
        };
        assert_eq!(
            pool::POOL.out(layout),
            2,
            "a value's block is the pool's too"
        );
        drop(owned);
        assert_eq!(
            pool::POOL.out(layout),
            1,
            "and goes back to it with the value"
        );
        // SAFETY: taken above for `layout`, given back once.
        unsafe { GlobalHeap.dealloc(again, layout) };
    }
}

/// A build of neither the heap nor the pool answers no block, whatever the layout, and a value
/// asked of it is handed back. Turned red by a source that answers from a heap in this build.
#[cfg(all(test, not(any(feature = "heap", feature = "block-pool"))))]
mod no_source_tests {
    use super::*;

    #[test]
    fn a_build_of_no_heap_and_no_pool_takes_no_block() {
        let layout = Layout::from_size_align(64, 16).expect("a layout");
        assert!(take_block(layout, false).is_none());
        assert!(take_block(layout, true).is_none());
        assert!(GlobalHeap.alloc(layout).is_none());
        assert!(
            Block::try_new([7u8; 4]).is_err(),
            "the value is handed back"
        );
    }
}

#[cfg(all(test, feature = "heap", not(feature = "block-pool")))]
mod tests {
    use super::*;
    use core::cell::Cell;
    use std::alloc::{GlobalAlloc, System};

    /// The system's allocator, refusing every allocation of a thread inside [`refused`], as a full
    /// heap would.
    struct Refusing;

    std::thread_local! {
        static REFUSING: Cell<bool> = const { Cell::new(false) };
    }

    fn refused<R>(run: impl FnOnce() -> R) -> R {
        REFUSING.with(|refusing| refusing.set(true));
        let answer = run();
        REFUSING.with(|refusing| refusing.set(false));
        answer
    }

    fn refusing() -> bool {
        REFUSING.try_with(Cell::get).unwrap_or(false)
    }

    // SAFETY: every call is the system allocator's with the arguments it was given, or a refusal
    // (null), which hands out no memory.
    unsafe impl GlobalAlloc for Refusing {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if refusing() {
                return core::ptr::null_mut();
            }
            // SAFETY: the caller's contract, passed on.
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            if refusing() {
                return core::ptr::null_mut();
            }
            // SAFETY: as above.
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: as above.
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Refusing = Refusing;

    fn layout() -> Layout {
        Layout::from_size_align(64, 16).expect("a layout")
    }

    /// A block is taken at its layout, written whole and given back; a zeroed one reads zero.
    /// Turned red by a block of another alignment, or by a zeroed take that hands out what the heap
    /// left there (`alloc` in place of `alloc_zeroed`).
    #[test]
    fn a_block_is_taken_at_its_layout_and_zeroed_where_asked() {
        let at = take_block(layout(), false).expect("CONTROL: the heap has room");
        assert_eq!(at.as_ptr() as usize % 16, 0, "aligned for the layout");
        // SAFETY: a block of 64 bytes, this test's alone, given back once.
        unsafe {
            at.as_ptr().write_bytes(0xa5, 64);
            assert_eq!(*at.as_ptr().add(63), 0xa5);
            give_block(at, layout());
        }
        let zeroed = take_block(layout(), true).expect("the heap has room");
        // SAFETY: as above.
        unsafe {
            let bytes = core::slice::from_raw_parts(zeroed.as_ptr(), 64);
            assert!(
                bytes.iter().all(|byte| *byte == 0),
                "a zeroed block reads zero"
            );
            give_block(zeroed, layout());
        }
    }

    /// A layout of no bytes takes nothing though the heap has room, and a refusal of the heap is
    /// answered as no block, zeroed or not. Turned red by the size check removed (a block handed
    /// out for no bytes) or by a null block answered as one.
    #[test]
    fn no_bytes_and_a_refusal_are_answered_as_no_block() {
        let none = Layout::from_size_align(0, 8).expect("a layout");
        assert!(take_block(none, false).is_none(), "no block for no bytes");
        assert!(take_block(none, true).is_none(), "nor a zeroed one");
        let refusals = refused(|| (take_block(layout(), false), take_block(layout(), true)));
        assert!(refusals.0.is_none(), "a refusal is no block");
        assert!(refusals.1.is_none(), "a refused zeroed take is no block");
    }

    /// The runtime services' allocator is the same body: a block it takes is the heap's, given back
    /// through it, and a refusal is `None`. Turned red by `GlobalHeap::alloc` answering a block the
    /// heap refused.
    #[test]
    fn the_global_heap_as_an_allocator_takes_through_the_one_body() {
        let heap: &dyn Allocator = &GlobalHeap;
        let at = heap.alloc(layout()).expect("CONTROL: the heap has room");
        assert_eq!(at.as_ptr() as usize % 16, 0, "aligned for the layout");
        // SAFETY: a block of 64 bytes `alloc` answered, given back once.
        unsafe {
            at.as_ptr().write_bytes(0x5a, 64);
            heap.dealloc(at, layout());
        }
        assert!(
            refused(|| heap.alloc(layout())).is_none(),
            "a refusal is no block"
        );
        assert!(
            heap.alloc(Layout::new::<()>()).is_none(),
            "no block for no bytes"
        );
    }
}
