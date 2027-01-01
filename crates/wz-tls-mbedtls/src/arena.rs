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

#[cfg(feature = "host-lock")]
use wz_heap::late_commit::{commit_span, CommitDoor, LateBlock, LateRef, LateRows, OpenCommit};
use wz_heap::tlsf::GRANULE;
#[cfg(feature = "host-lock")]
use wz_heap::tlsf::LEAST_BLOCK;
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
    /// How far the blocks' bytes are committed, all of them where the arena is not a reserved block
    /// ([`lay_reserved`]), and how many they are, committed or not. Of a host alone, whose memory
    /// has addresses apart from pages.
    #[cfg(feature = "host-lock")]
    late: LateRows,
    #[cfg(feature = "host-lock")]
    room: usize,
}

/// Lay the head at the start of `arena` and the allocator over the bytes after it, its control on
/// their first granule as the cache's table lays it (`table_over`): `None` where they hold no
/// control and block. `zeroed` says the arena's bytes are all zero as they are handed here.
pub(crate) fn lay(arena: &'static mut [u8], zeroed: bool) -> Option<NonNull<Head>> {
    let bytes = arena.len();
    // SAFETY: the arena's own bytes, which live for the program and which nothing else reaches once
    // they are handed here (the slice is consumed).
    unsafe { lay_over(NonNull::from(arena).cast(), bytes, 0, zeroed) }
}

/// [`lay`] over the `bytes` bytes at `start`, with `beside` bytes left after the head for the
/// caller.
///
/// # Safety
/// The head, the bytes beside it, the allocator's control and its first block are valid for reads and
/// writes, and the rest of the bytes once a take reaches them; nothing else reaches any of them, and
/// they live for the program.
unsafe fn lay_over(
    start: NonNull<u8>,
    bytes: usize,
    beside: usize,
    zeroed: bool,
) -> Option<NonNull<Head>> {
    let skip = start.as_ptr().align_offset(align_of::<Head>());
    let after = skip.checked_add(size_of::<Head>())?.checked_add(beside)?;
    let rest = bytes.checked_sub(after)?;
    // SAFETY: `after` bytes lie in the arena, so the span after them does.
    let span = unsafe { start.add(after) };
    // SAFETY: the caller's.
    let blocks = unsafe { table_over(span, rest) }?;
    // SAFETY: `skip` bytes lie in the arena, before the span.
    let head = unsafe { start.add(skip) }.cast::<Head>();
    #[cfg(feature = "host-lock")]
    let room = blocks.area_bytes();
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
            #[cfg(feature = "host-lock")]
            late: LateRows::WHOLE,
            #[cfg(feature = "host-lock")]
            room,
        })
    };
    Some(head)
}

/// [`lay`] over a block of `bytes` bytes of addresses at `base`, whose pages `door` commits: the
/// pages of the head, the control and the first block are committed here, the rest as a take first
/// reaches them. `None` too where the system has no page for those.
///
/// # Safety
/// `base` lies on a page and starts a block the memory of `door` reserved, which reads zero once it
/// is committed, lives for the program and is reached by nothing else.
#[cfg(feature = "host-lock")]
pub(crate) unsafe fn lay_reserved(
    base: NonNull<u8>,
    bytes: usize,
    door: CommitDoor,
) -> Option<NonNull<Head>> {
    // The account the pages are committed by lies beside the head and not in it: a take holds the
    // whole head while the allocator reads the account.
    const BESIDE: usize = size_of::<LateBlock>();
    const { assert!(size_of::<Head>().is_multiple_of(align_of::<LateBlock>())) };
    // The span's own rounding to a granule is counted, so the control lies in what is committed.
    let first = (size_of::<Head>() + BESIDE + GRANULE + LEAST_BLOCK)
        .checked_add(Blocks::control_bytes(bytes))
        .filter(|first| *first <= bytes)?;
    // SAFETY: the caller's block, of `first` bytes at least.
    if !unsafe { commit_span(door, base, 0, first) } {
        return None;
    }
    // SAFETY: the caller's; what is written of it here is committed above.
    let head = unsafe { lay_over(base, bytes, BESIDE, true) }?;
    // SAFETY: the bytes left beside the head, which starts the block, aligned as asserted above.
    let account = unsafe { base.add(size_of::<Head>()) }.cast::<LateBlock>();
    // SAFETY: as above, committed and no one's.
    unsafe { account.write(LateBlock::new(door)) };
    // SAFETY: the head laid above, which nothing else reaches yet.
    let laid = unsafe { &mut *head.as_ptr() };
    let column = (laid.blocks.area(), laid.room);
    let at = (column.0.as_ptr() as usize).wrapping_sub(base.as_ptr() as usize);
    // SAFETY: the account and its block stand for the program, and the blocks are the one column
    // of the block, none of them reached.
    unsafe {
        let mut walk = OpenCommit::new(base, first, LateRef::new(account));
        laid.late = walk.column(at, 1, laid.room, LEAST_BLOCK)?;
        if !walk.finish(bytes) {
            return None;
        }
        laid.blocks.end_at_committed(column, &laid.late);
    }
    Some(head)
}

impl Head {
    /// A block of `bytes` bytes, the pages it lies in committed first where they wait.
    fn block(&mut self, bytes: usize) -> Option<NonNull<u8>> {
        #[cfg(feature = "host-lock")]
        if self.late.waiting() != 0 {
            let column = (self.blocks.area(), self.room);
            // SAFETY: the column [`lay_reserved`] walked, whose blocks end where `late` says it is
            // committed, and the one column of its block, reached by one call at a time.
            let taken = unsafe { self.blocks.take_reaching(bytes, 0, column, &mut self.late) };
            return taken.map(|(block, _)| block);
        }
        self.blocks.take(bytes).map(|(block, _)| block)
    }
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
    let Some(block) = bytes
        .checked_add(GRANULE)
        .and_then(|asked| head.block(asked))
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

    /// A block of `PAGES` pages on a page, every byte of it one no commit leaves, for the program.
    #[cfg(feature = "host-lock")]
    fn addresses(pages: usize) -> NonNull<u8> {
        let layout = std::alloc::Layout::from_size_align(pages * PAGE, PAGE).expect("a layout");
        // SAFETY: a layout of some bytes, written whole below and never given back.
        let base = NonNull::new(unsafe { std::alloc::alloc(layout) }).expect("memory");
        // SAFETY: the block just taken.
        unsafe { base.write_bytes(UNGIVEN, layout.size()) };
        base
    }

    #[cfg(feature = "host-lock")]
    const PAGE: usize = wz_heap::late_commit::PAGE;
    #[cfg(feature = "host-lock")]
    const UNGIVEN: u8 = 0xa5;

    #[cfg(feature = "host-lock")]
    std::thread_local! {
        /// Whether the test's door has a page to give.
        static GIVES: core::cell::Cell<bool> = const { core::cell::Cell::new(true) };
    }

    /// A door that makes the pages it commits zero, as a host's are, where it has any to give.
    #[cfg(feature = "host-lock")]
    unsafe fn door(at: NonNull<u8>, bytes: usize) -> bool {
        assert!((at.as_ptr() as usize).is_multiple_of(PAGE));
        let gives = GIVES.get();
        if gives {
            let first = at.as_ptr() as usize;
            for page in (first..first + bytes).step_by(PAGE) {
                let page = at.as_ptr().wrapping_add(page - first);
                // SAFETY: a page of the block under test. One committed before stays as it is, and
                // is told by its last byte, which no block of these tests writes the mark to.
                unsafe {
                    if page.add(PAGE - 1).read() == UNGIVEN {
                        page.write_bytes(0, PAGE);
                    }
                }
            }
        }
        gives
    }

    /// How many of the `pages` pages at `base` the door has not committed.
    #[cfg(feature = "host-lock")]
    fn waiting(base: NonNull<u8>, pages: usize) -> usize {
        (0..pages)
            .filter(|page| {
                // SAFETY: a byte of the block, which is written.
                let last = unsafe { base.add(page * PAGE + PAGE - 1).read() };
                last == UNGIVEN
            })
            .count()
    }

    /// An arena over addresses commits what its takes reach and no more than a chunk past it, hands
    /// out zero bytes, and reaches the whole block. Turned red by a lay that commits the block, by a
    /// take that reads a page before it is committed, or by one refused with addresses left.
    #[cfg(feature = "host-lock")]
    #[test]
    fn an_arena_over_addresses_commits_the_pages_its_takes_reach() {
        const PAGES: usize = 256;
        const TAKE: usize = 9000;
        let base = addresses(PAGES);
        // SAFETY: the block just made, on a page, which the door makes zero.
        let head = unsafe { lay_reserved(base, PAGES * PAGE, door) }.expect("room");
        assert!(waiting(base, PAGES) >= PAGES - 4, "the open's pages alone");
        let mut taken = 0;
        loop {
            let place = calloc(head, 1, TAKE);
            if place.is_null() {
                break;
            }
            taken += 1;
            assert_eq!(read(place, TAKE), std::vec![0; TAKE], "take {taken}");
            // SAFETY: the bytes the take handed out.
            unsafe { place.write_bytes(0xff, TAKE) };
            let chunk = wz_heap::late_commit::CHUNK / PAGE;
            let reached = taken * (TAKE + GRANULE) / PAGE;
            assert!(PAGES - waiting(base, PAGES) <= reached + chunk + 4);
        }
        assert!((taken + 1) * (TAKE + 2 * GRANULE) > (PAGES - 2) * PAGE);
        assert_eq!(waiting(base, PAGES), 0, "the whole block is reached");
    }

    /// The pages an arena over addresses holds go by what is taken of it and not by how many addresses
    /// it lies in: a host's block reserved longer for the same sessions commits not one page more, at
    /// its lay, as sessions take their buffers and as one takes those another gave back. Among the
    /// lengths is one whose allocator keeps a class more (180 sessions). Turned red by a lay or a take
    /// that commits by the block's length.
    #[cfg(feature = "host-lock")]
    #[test]
    fn a_longer_block_of_addresses_holds_no_more_pages() {
        use std::collections::BTreeSet;

        /// What a session takes: a buffer for each way, and what it keeps beside them.
        const SESSION: [usize; 4] = [16_717, 16_717, 3_000, 400];
        /// What a handshake takes beside its session and gives back.
        const HANDSHAKE: usize = 9_000;
        const HELD: usize = 64;

        std::thread_local! {
            /// The pages the door below was asked, by address.
            static ASKED: core::cell::RefCell<BTreeSet<usize>> =
                const { core::cell::RefCell::new(BTreeSet::new()) };
        }
        /// A door over memory that is zero already, which counts each page once.
        unsafe fn counting(at: NonNull<u8>, bytes: usize) -> bool {
            let first = at.as_ptr() as usize;
            ASKED.with_borrow_mut(|asked| asked.extend((first..first + bytes).step_by(PAGE)));
            true
        }

        /// The pages held of a block of `bytes` bytes: at its lay, and as each session is made.
        fn held_of(bytes: usize) -> std::vec::Vec<usize> {
            ASKED.with_borrow_mut(BTreeSet::clear);
            let layout = std::alloc::Layout::from_size_align(bytes + PAGE, 16).expect("a layout");
            // SAFETY: a layout of some bytes, for the program.
            let block = NonNull::new(unsafe { std::alloc::alloc_zeroed(layout) }).expect("memory");
            // SAFETY: the first page's start lies in the page asked beside the block.
            let base = unsafe { block.add(block.as_ptr().align_offset(PAGE)) };
            // SAFETY: `bytes` zero bytes from a page, which nothing else reaches.
            let head = unsafe { lay_reserved(base, bytes, counting) }.expect("room");
            let count = || ASKED.with_borrow(BTreeSet::len);
            let mut pages = std::vec![count()];
            let mut sessions = std::vec::Vec::new();
            // Half the sessions end as many more begin, each in what one before it gave back.
            for made in 0..HELD + HELD / 2 {
                if made >= HELD {
                    let ended: [*mut u8; 4] = sessions.remove(made - HELD);
                    for place in ended {
                        free(head, place);
                    }
                }
                let session = SESSION.map(|size| calloc(head, 1, size));
                let handshake = calloc(head, 1, HANDSHAKE);
                assert!(!handshake.is_null() && session.iter().all(|place| !place.is_null()));
                free(head, handshake);
                sessions.push(session);
                pages.push(count());
            }
            pages
        }

        for sessions in [105, 180, 201, 2001] {
            let shorter = held_of(sessions * (40 << 10));
            let longer = held_of(sessions * (48 << 10) + (64 << 10));
            assert_eq!(longer, shorter, "a block for {sessions} sessions");
            let took = HELD * SESSION.iter().sum::<usize>() / PAGE;
            let most = shorter.last().copied().expect("a count");
            assert!(most < took + took / 4, "{most} pages of {took} taken");
        }
    }

    /// A take whose pages the system has not to give is null and counted as nothing, and the next
    /// is answered once it has; a lay with no page for its head lays nothing. Turned red by a take
    /// that hands out bytes not committed, or by a refusal that lasts.
    #[cfg(feature = "host-lock")]
    #[test]
    fn a_take_the_system_has_no_page_for_is_asked_again() {
        const PAGES: usize = 64;
        let base = addresses(PAGES);
        GIVES.set(false);
        // SAFETY: as above.
        assert!(unsafe { lay_reserved(base, PAGES * PAGE, door) }.is_none());
        GIVES.set(true);
        // SAFETY: as above; the lay refused wrote nothing.
        let head = unsafe { lay_reserved(base, PAGES * PAGE, door) }.expect("room");
        GIVES.set(false);
        assert!(calloc(head, 1, 20_000).is_null());
        assert_eq!(counts(head), (0, 0, 0, 0));
        GIVES.set(true);
        assert_eq!(read(calloc(head, 1, 20_000), 20_000), std::vec![0; 20_000]);
        // SAFETY: a block of no page for the head.
        assert!(unsafe { lay_reserved(base, 64, door) }.is_none());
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
