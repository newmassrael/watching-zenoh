// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Mbed TLS's allocator over the arena the library is started on ([`crate::channel::start`]): a
//! head at the arena's start, the C side's `struct wz_tls_arena` (`csrc/wz_tls.c`), then the
//! allocator the process pools' payload arena runs, over the rest. The C side reaches the head
//! through one word and calls its two functions for every allocation (`wz_tls_calloc`,
//! `wz_tls_free`), one call at a time (`crate::lock`); they keep the counts the arena's peak is
//! read from (`wz_tls_arena_peak`).

use core::ffi::c_void;
use core::mem::{align_of, size_of};
use core::ptr::{self, NonNull};

use wz_heap::tlsf::GRANULE;
use wz_session_core::cache_arena::{table_over, Blocks};

/// What the C side reads of the head, its `struct wz_tls_arena`: the two functions and the
/// counts. The bytes counted are those Mbed TLS asked for; a block's head and rounding are the
/// arena's own.
#[repr(C)]
struct Shared {
    take: unsafe extern "C" fn(*mut Shared, usize, usize) -> *mut c_void,
    give: unsafe extern "C" fn(*mut Shared, *mut c_void),
    used: usize,
    blocks: usize,
    peak_used: usize,
    peak_blocks: usize,
}

/// The head: what the C side reads, then the allocator, which only the two functions reach.
#[repr(C)]
pub(crate) struct Head {
    shared: Shared,
    blocks: Blocks,
    /// How many bytes from the blocks' start may hold what an earlier block left: as far as the
    /// blocks ever reached, which a block given back into the untouched tail does not take back,
    /// or every byte of an arena not said to be zero.
    written: usize,
}

/// Lay the head at the start of `arena` and the allocator over the bytes after it, its control on
/// their first granule as the cache's table lays it (`table_over`): `None` where they hold no
/// control and block. `zeroed` says the arena's bytes are all zero as they are handed here.
pub(crate) fn lay(arena: &'static mut [u8], zeroed: bool) -> Option<NonNull<Head>> {
    let start = arena.as_mut_ptr();
    let skip = start.align_offset(align_of::<Head>());
    let after = skip.checked_add(size_of::<Head>())?;
    let rest = arena.len().checked_sub(after)?;
    // SAFETY: `after` bytes lie in the arena, so the span after them does.
    let span = NonNull::new(unsafe { start.add(after) })?;
    // SAFETY: the span is the arena's, which lives for the program and which nothing else reaches
    // once it is handed here (the slice is consumed).
    let blocks = unsafe { table_over(span, rest) }?;
    // SAFETY: `skip` bytes lie in the arena, before the span.
    let head = unsafe { start.add(skip) }.cast::<Head>();
    // SAFETY: the head's bytes lie in the arena before the span, aligned for it, and no one's.
    unsafe {
        head.write(Head {
            shared: Shared {
                take,
                give,
                used: 0,
                blocks: 0,
                peak_used: 0,
                peak_blocks: 0,
            },
            blocks,
            written: if zeroed { 0 } else { usize::MAX },
        })
    };
    NonNull::new(head)
}

/// Mbed TLS's `calloc`: `count` items of `size` bytes, zero, after the head of a block of the
/// arena, counted. The bytes a block may have written before are written zero, and no other, so a
/// page of a buffer the library does not fill is not resident on a host with paging. Null for no
/// bytes, for more than the address space holds, or where no free block holds them, as the
/// allocator Mbed TLS ships answers.
///
/// # Safety
/// `shared` is the head [`lay`] laid, reached by no other call while this one runs.
unsafe extern "C" fn take(shared: *mut Shared, count: usize, size: usize) -> *mut c_void {
    // SAFETY: the caller's; the shared part is the head's first field.
    let head = unsafe { &mut *shared.cast::<Head>() };
    let Some(bytes) = count.checked_mul(size).filter(|&bytes| bytes != 0) else {
        return ptr::null_mut();
    };
    let Some((block, _)) = bytes
        .checked_add(GRANULE)
        .and_then(|asked| head.blocks.take(asked))
    else {
        return ptr::null_mut();
    };
    // SAFETY: a block of at least `bytes` past its head: its first word is the holder's, and keeps
    // the bytes asked for `give` to count back; the bytes after the head are the caller's.
    let place = unsafe {
        block.cast::<usize>().write(bytes);
        block.add(GRANULE)
    };
    let past = (place.as_ptr() as usize).wrapping_sub(head.blocks.area().as_ptr() as usize);
    let dirty = head.written.saturating_sub(past).min(bytes);
    // SAFETY: at most the `bytes` bytes above.
    unsafe { place.write_bytes(0, dirty) };
    head.written = head.written.max(head.blocks.reached_bytes());
    let counts = &mut head.shared;
    counts.used = counts.used.saturating_add(bytes);
    counts.blocks = counts.blocks.saturating_add(1);
    counts.peak_used = counts.peak_used.max(counts.used);
    counts.peak_blocks = counts.peak_blocks.max(counts.blocks);
    place.as_ptr().cast()
}

/// Mbed TLS's `free`: the block [`take`] handed out at `place` given back and counted back; a
/// place no block of the arena was handed out at, or one given back already, changes nothing.
///
/// # Safety
/// As [`take`], and `place` is null or a place [`take`] handed out, read by nothing after.
unsafe extern "C" fn give(shared: *mut Shared, place: *mut c_void) {
    // SAFETY: the caller's; the shared part is the head's first field.
    let head = unsafe { &mut *shared.cast::<Head>() };
    let Some(block) = NonNull::new(place.cast::<u8>().wrapping_sub(GRANULE)) else {
        return;
    };
    if !head.blocks.holds(block) {
        return;
    }
    // SAFETY: a place in the arena's blocks, whose word is read as it lies; it is the bytes `take`
    // wrote where the place is a block's, and the give below refuses any other.
    let bytes = unsafe { block.cast::<usize>().read_unaligned() };
    // SAFETY: the caller's: a block `take` handed out, or one given back already, which the
    // allocator refuses.
    if unsafe { head.blocks.give(block) }.is_some() {
        let counts = &mut head.shared;
        counts.used = counts.used.saturating_sub(bytes);
        counts.blocks = counts.blocks.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An arena of `bytes` bytes, each `fill`, for the program.
    fn arena(bytes: usize, fill: u8) -> &'static mut [u8] {
        std::vec![fill; bytes].leak()
    }

    fn counts(head: NonNull<Head>) -> (usize, usize, usize, usize) {
        // SAFETY: a head laid by the test, reached by nothing else.
        let shared = unsafe { &head.as_ref().shared };
        (
            shared.used,
            shared.blocks,
            shared.peak_used,
            shared.peak_blocks,
        )
    }

    /// The C side's call of the head's `take`.
    fn calloc(head: NonNull<Head>, count: usize, size: usize) -> *mut u8 {
        let shared = head.as_ptr().cast::<Shared>();
        // SAFETY: a head laid by the test, reached by this call alone.
        unsafe { ((*shared).take)(shared, count, size) }.cast()
    }

    /// The C side's call of the head's `give`.
    fn free(head: NonNull<Head>, place: *mut u8) {
        let shared = head.as_ptr().cast::<Shared>();
        // SAFETY: as `calloc`, and `place` is one it handed out or none of the arena's.
        unsafe { ((*shared).give)(shared, place.cast()) }
    }

    /// An arena with no room for its head and a block after it is refused. Turned red by a lay
    /// that writes a head where no allocator fits.
    #[test]
    fn an_arena_with_no_room_for_a_block_is_refused() {
        assert!(lay(arena(size_of::<Head>(), 0), true).is_none());
        assert!(lay(arena(0, 0), true).is_none());
        assert!(lay(arena(4096, 0), true).is_some());
    }

    /// A take is zeroed, aligned to a granule and counted, a give counts it back, and the peak
    /// keeps the most held at once. Turned red by a take that leaves the arena's bytes, or counts
    /// that a give does not take back (`give`'s `counts.used` line).
    #[test]
    fn a_take_is_zeroed_and_counted_and_a_give_counts_it_back() {
        let head = lay(arena(8192, 0xa5), false).expect("room");
        let first = calloc(head, 3, 8);
        assert!(!first.is_null());
        assert!((first as usize).is_multiple_of(GRANULE));
        // SAFETY: 24 bytes the take handed out.
        assert!(unsafe { core::slice::from_raw_parts(first, 24) }
            .iter()
            .all(|&byte| byte == 0));
        let second = calloc(head, 1, 100);
        assert!(!second.is_null());
        assert_eq!(counts(head), (124, 2, 124, 2));
        free(head, first);
        assert_eq!(counts(head), (100, 1, 124, 2));
        free(head, second);
        assert_eq!(counts(head), (0, 0, 124, 2));
    }

    /// The bytes of a take, as the test reads them.
    fn read(place: *mut u8, bytes: usize) -> std::vec::Vec<u8> {
        assert!(!place.is_null());
        // SAFETY: `bytes` bytes a take handed out, all of the arena's memory, which is written.
        unsafe { core::slice::from_raw_parts(place, bytes) }.to_vec()
    }

    /// A take of an arena said to be zero writes no byte no take had before. The arena here holds
    /// another byte, which a take that wrote its bytes would have cleared: what is read is what the
    /// arena was handed with. Turned red by a take that writes every byte it hands out.
    #[test]
    fn a_take_of_zero_memory_writes_no_byte_no_block_had() {
        let head = lay(arena(8192, 0xa5), true).expect("room");
        let first = calloc(head, 1, 1000);
        assert_eq!(read(first, 1000), std::vec![0xa5; 1000]);
        let second = calloc(head, 1, 1000);
        assert_eq!(read(second, 1000), std::vec![0xa5; 1000]);
    }

    /// Every take is zero whatever the blocks before it held, of a zero arena and of one of which
    /// nothing is said: blocks of many sizes are taken, filled and given back in an order that puts
    /// them back into the untouched tail, joins them and splits them. Turned red by a take that
    /// trusts a byte an earlier block had, as one that reads how far the blocks reach now, which a
    /// give takes back, in place of how far they ever did.
    #[test]
    fn a_take_is_zero_after_what_blocks_before_it_held() {
        const BYTES: usize = 1 << 16;
        for (zeroed, fill) in [(true, 0), (false, 0x5a)] {
            let head = lay(arena(BYTES, fill), zeroed).expect("room");
            let mut held = std::vec::Vec::new();
            let mut draw = 0x2545_f491_u32;
            let mut next = |under: usize| {
                draw ^= draw << 13;
                draw ^= draw >> 17;
                draw ^= draw << 5;
                draw as usize % under
            };
            let (mut taken, mut emptied) = (0, 0);
            for step in 0..4000 {
                let bytes = 1 + next(3000);
                // Every so often a run of gives alone, which leaves the arena one untouched tail.
                let place = if step % 500 < 400 && next(5) < 3 {
                    calloc(head, 1, bytes)
                } else {
                    ptr::null_mut()
                };
                if !place.is_null() {
                    assert!(
                        read(place, bytes).iter().all(|&byte| byte == 0),
                        "take {taken} of {bytes} bytes, the arena said zero: {zeroed}"
                    );
                    // SAFETY: the bytes the take handed out.
                    unsafe { place.write_bytes(0xff, bytes) };
                    held.push(place);
                    taken += 1;
                } else if !held.is_empty() {
                    free(head, held.swap_remove(next(held.len())));
                    emptied += usize::from(held.is_empty());
                }
            }
            assert!(
                taken > 1000 && emptied > 0,
                "{taken} takes, {emptied} emptied"
            );
        }
    }

    /// No bytes, bytes past the address space, and bytes no free block holds are null and
    /// counted as nothing. Turned red by a take of no bytes that hands out a block.
    #[test]
    fn a_take_of_no_bytes_or_past_the_arena_is_null() {
        let head = lay(arena(4096, 0), true).expect("room");
        assert!(calloc(head, 0, 8).is_null());
        assert!(calloc(head, 8, 0).is_null());
        assert!(calloc(head, usize::MAX, 2).is_null());
        assert!(calloc(head, 1, 1 << 20).is_null());
        assert_eq!(counts(head), (0, 0, 0, 0));
    }

    /// A give of null, of memory no take handed out, or of a block given back already changes
    /// nothing. Turned red by a give that counts back what the allocator refused.
    #[test]
    fn a_give_of_what_no_take_holds_changes_nothing() {
        let head = lay(arena(4096, 0), true).expect("room");
        let held = calloc(head, 1, 40);
        assert!(!held.is_null());
        free(head, ptr::null_mut());
        let mut outside = [0u8; 64];
        free(head, outside.as_mut_ptr().wrapping_add(GRANULE));
        assert_eq!(counts(head), (40, 1, 40, 1));
        free(head, held);
        free(head, held);
        assert_eq!(counts(head), (0, 0, 40, 1));
    }
}
