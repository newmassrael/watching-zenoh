// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one entry through which a door takes the memory of an object it makes for the program on
//! the heap, and gives it back: a non-generic body over a layout, never inlined, which every typed
//! maker of the doors calls (`crate::bytes::try_box_in`, a string array's entry, a channel's
//! places, a link's texts), so an allocation site of a door is a call of this body and not a copy
//! of the allocator's entry, and a full heap is answered as a value (`None`) at every one of
//! them, as zenoh-pico answers its failed `malloc`, where an infallible maker would end the
//! program. The pattern is `alloc::raw_vec`'s non-generic `finish_grow`, applied to the take
//! of every object rather than to growth alone.
//!
//! The block is the global allocator's, so a maker may hand it to a `Box` laid out as the block
//! is, whose drop gives it back to the same allocator.

use core::alloc::Layout;
use core::ptr::NonNull;

/// A block of `layout`, or `None` when the heap refuses it. A layout of no bytes takes nothing
/// and answers the dangling address of its alignment, which [`give`] takes back as nothing.
#[inline(never)]
pub(crate) fn take(layout: Layout) -> Option<NonNull<u8>> {
    if layout.size() == 0 {
        return Some(dangling(layout));
    }
    // SAFETY: the layout has bytes.
    NonNull::new(unsafe { alloc::alloc::alloc(layout) })
}

/// [`take`], the block's bytes zero: for an object whose zero bytes are a value of it.
#[inline(never)]
pub(crate) fn take_zeroed(layout: Layout) -> Option<NonNull<u8>> {
    if layout.size() == 0 {
        return Some(dangling(layout));
    }
    // SAFETY: the layout has bytes.
    NonNull::new(unsafe { alloc::alloc::alloc_zeroed(layout) })
}

/// Give back the block at `at`, of `layout`.
///
/// # Safety
/// `at` is a block [`take`] or [`take_zeroed`] handed out for `layout`, not given back
/// before and not read after.
#[inline(never)]
pub(crate) unsafe fn give(at: NonNull<u8>, layout: Layout) {
    if layout.size() != 0 {
        // SAFETY: the caller's: a block of the global allocator, of this layout.
        unsafe { alloc::alloc::dealloc(at.as_ptr(), layout) };
    }
}

/// The address of a block of no bytes at `layout`'s alignment.
fn dangling(layout: Layout) -> NonNull<u8> {
    // An alignment is never zero, so the address is never null.
    NonNull::new(core::ptr::null_mut::<u8>().wrapping_add(layout.align()))
        .unwrap_or(NonNull::dangling())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_heap::refused;

    /// A block taken is the layout's, aligned for it and written and read whole, and given back;
    /// a zeroed one reads zero. Turned red by a take that answers a block of fewer bytes or of
    /// another alignment, or a zeroed take that hands out what the heap left there.
    #[test]
    fn a_block_is_taken_at_its_layout_and_given_back() {
        let layout = Layout::from_size_align(48, 16).expect("a layout");
        let at = take(layout).expect("the test's heap");
        assert_eq!(at.as_ptr() as usize % 16, 0);
        // SAFETY: a block of 48 bytes, this test's alone.
        unsafe {
            core::ptr::write_bytes(at.as_ptr(), 0xa5, 48);
            assert_eq!(*at.as_ptr().add(47), 0xa5);
            give(at, layout);
        }
        let zeroed = take_zeroed(layout).expect("the test's heap");
        // SAFETY: a block of 48 bytes, this test's alone, zeroed when taken.
        unsafe {
            assert!(core::slice::from_raw_parts(zeroed.as_ptr(), 48)
                .iter()
                .all(|&byte| byte == 0));
            give(zeroed, layout);
        }
    }

    /// A full heap is answered as `None` by both takes, and a block of no bytes is taken from
    /// no heap at all: it answers its alignment's address even while every allocation is
    /// refused, and its give-back frees nothing. Turned red by a take that ends the program on a
    /// refusal, or one that asks the heap for a block of no bytes.
    #[test]
    fn a_full_heap_refuses_a_block_and_none_is_asked_for_no_bytes() {
        let layout = Layout::from_size_align(24, 8).expect("a layout");
        assert!(refused(|| take(layout)).is_none());
        assert!(refused(|| take_zeroed(layout)).is_none());
        let empty = Layout::from_size_align(0, 32).expect("a layout");
        let at = refused(|| take(empty)).expect("no bytes asked of the heap");
        assert_eq!(at.as_ptr() as usize, 32);
        assert_eq!(
            refused(|| take_zeroed(empty)).map(|at| at.as_ptr() as usize),
            Some(32)
        );
        // SAFETY: the block of no bytes `take` handed out for `empty`.
        unsafe { give(at, empty) };
    }
}
