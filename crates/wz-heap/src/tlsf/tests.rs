// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use std::vec::Vec;

/// A span of `bytes` bytes aligned to a granule, kept alive by the vector it lies in.
pub(super) fn span(bytes: usize) -> (Vec<u128>, NonNull<u8>) {
    let mut memory = std::vec![0u128; bytes.div_ceil(GRANULE)];
    let at = NonNull::new(memory.as_mut_ptr().cast::<u8>()).expect("a vector's buffer");
    (memory, at)
}

/// The allocator over the span of `bytes` bytes at `at`, its control at the span's front and its
/// area the rest, as a holder of one span lays it.
///
/// # Safety
/// As [`Tlsf::new`]'s, for the span.
pub(super) unsafe fn laid<const SLI: u32, const SHIFT: u32>(
    at: NonNull<u8>,
    bytes: usize,
) -> Option<Tlsf<SLI, SHIFT>> {
    let control = Tlsf::<SLI, SHIFT>::control_bytes(bytes);
    let area = bytes.checked_sub(control)?;
    // SAFETY: the caller's: the area is the span past its control, apart from it.
    unsafe { Tlsf::new(at, at.add(control), area) }
}

fn free_blocks<const SLI: u32, const SHIFT: u32>(tlsf: &Tlsf<SLI, SHIFT>) -> Vec<(usize, usize)> {
    let mut blocks = Vec::new();
    tlsf.each_free(|at, bytes| blocks.push((at, bytes)));
    blocks.sort_unstable();
    blocks
}

fn offset<const SLI: u32, const SHIFT: u32>(tlsf: &Tlsf<SLI, SHIFT>, place: NonNull<u8>) -> usize {
    place.as_ptr() as usize - tlsf.area_start()
}

/// Turned red by a take that does not round to granules or a give that does not restore the
/// one free block.
#[test]
fn a_take_and_its_give_leave_one_free_block() {
    let (_memory, at) = span(4096);
    // SAFETY: the span is the test's, alive to its end.
    let mut tlsf = unsafe { laid::<3, 0>(at, 4096) }.expect("an allocator");
    let area = tlsf.area_bytes();
    assert_eq!(tlsf.free_bytes(), area);
    let (place, bytes) = tlsf.take(100).expect("a block");
    assert_eq!(bytes, 112);
    assert_eq!(tlsf.free_bytes(), area - 112);
    // SAFETY: a block this allocator handed out.
    assert_eq!(unsafe { tlsf.give(place) }, Some(112), "the bytes it had");
    assert_eq!(tlsf.free_bytes(), area);
    assert_eq!(free_blocks(&tlsf), [(0, area)]);
}

/// Turned red by a give that joins the block after it, before it, or both, wrongly.
#[test]
fn a_give_joins_the_free_block_after_before_and_both() {
    let (_memory, at) = span(4096);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<3, 0>(at, 4096) }.expect("an allocator");
    let area = tlsf.area_bytes();
    let [a, b, c] = [64, 64, 64].map(|bytes| tlsf.take(bytes).expect("a block").0);
    // SAFETY: blocks this allocator handed out, each given once.
    unsafe {
        assert!(tlsf.give(b).is_some());
        assert_eq!(free_blocks(&tlsf), [(64, 64), (192, area - 192)]);
        assert!(tlsf.give(a).is_some());
        assert_eq!(
            free_blocks(&tlsf),
            [(0, 128), (192, area - 192)],
            "joined with the one after"
        );
        assert!(tlsf.give(c).is_some());
    }
    assert_eq!(
        free_blocks(&tlsf),
        [(0, area)],
        "joined with the one before and the one after"
    );
}

/// A block gives back what it has past the bytes its holder keeps, joined with what is free beside it, and
/// keeps its holder's bits and bytes; all of it stays where what is past them is no block. Turned red by a
/// part left out of the lists, or a word whose bits go with the length.
#[test]
fn a_block_trimmed_keeps_its_front_and_gives_the_rest() {
    let (_memory, at) = span(4096);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<3, 0>(at, 4096) }.expect("an allocator");
    let area = tlsf.area_bytes();
    let holder = 1 << (usize::BITS - HOLDER_BITS);
    let (a, _) = tlsf.take_holding(128, holder).expect("a block");
    let (b, _) = tlsf.take(64).expect("a block");
    // SAFETY: blocks this allocator handed out; the words and bytes are their holder's to read.
    unsafe {
        let word = |block: NonNull<u8>| block.add(SIZE_WORD_AT).cast::<usize>().read();
        a.add(48).write_bytes(7, 16);
        assert!(!tlsf.trim(a, 112), "a granule is no block");
        assert_eq!((tlsf.bytes_of(a), tlsf.free_bytes()), (128, area - 192));
        assert!(tlsf.trim(a, 60));
        assert_eq!((tlsf.bytes_of(a), bytes_in(word(a))), (64, 64));
        assert_eq!(word(a), word_of(64) | holder);
        assert_eq!(a.add(48).cast::<[u8; 16]>().read(), [7; 16]);
        assert_eq!(free_blocks(&tlsf), [(64, 64), (192, area - 192)]);
        assert!(tlsf.trim(b, 32));
        assert_eq!(free_blocks(&tlsf), [(64, 64), (160, area - 160)]);
        assert!(tlsf.give(a).is_some() && tlsf.give(b).is_some());
    }
    assert_eq!(free_blocks(&tlsf), [(0, area)]);
}

/// Turned red by a walk that skips a block, or says a held one is free.
#[test]
fn every_block_is_walked_in_the_order_they_lie() {
    let (_memory, at) = span(1024);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<2, 1>(at, 1024) }.expect("an allocator");
    let area = tlsf.area_bytes();
    let [a, b, c] = [64, 48, 96].map(|bytes| tlsf.take(bytes).expect("a block").0);
    // SAFETY: a block this allocator handed out.
    unsafe { tlsf.give(b) };
    let mut blocks = Vec::new();
    tlsf.each_block(&mut |block, bytes, free| blocks.push((block, bytes, free)));
    // SAFETY: the byte past the last block taken, inside the area.
    let rest = unsafe { c.add(96) };
    assert_eq!(
        blocks,
        [
            (a, 64, false),
            (b, 48, true),
            (c, 96, false),
            (rest, area - 64 - 48 - 96, true)
        ]
    );
    // SAFETY: each a block's start, as the walk answered it.
    let of_each = [a, b, c].map(|block| unsafe { tlsf.bytes_of(block) });
    assert_eq!(of_each, [64, 48, 96]);
}

/// Each block slid down over the free one before it lies there with its bytes and its holder's bits,
/// the arena whole after each, so those that slide lie one after another, the ones that stay where they
/// lay, and the free bytes between two that stay are one block, which a take and the gives of every
/// block after it find whole. Turned red by a block moved without its bytes, a free block left on the
/// list of where it lay, a size word that says the block before is free, or a walk that misses one.
#[test]
fn blocks_slid_down_leave_one_free_block_between_those_that_stay() {
    let (_memory, at) = span(1024);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<2, 1>(at, 1024) }.expect("an allocator");
    let area = tlsf.area_bytes();
    let holder = 1 << (usize::BITS - 1);
    let sizes = [64usize, 48, 96, 32, 80, 48, 64];
    let blocks = sizes.map(|bytes| tlsf.take_holding(bytes, holder).expect("a block").0);
    let body = |block: NonNull<u8>, bytes: usize| {
        // SAFETY: a held block past its head, which the test alone reads and writes.
        unsafe { core::slice::from_raw_parts_mut(block.as_ptr().add(GRANULE), bytes - GRANULE) }
    };
    for (n, (&block, &bytes)) in blocks.iter().zip(&sizes).enumerate() {
        body(block, bytes).fill(n as u8);
    }
    let stays = blocks[3];
    // SAFETY: blocks this allocator handed out, each given once.
    unsafe {
        for n in [0, 2, 5] {
            tlsf.give(blocks[n]);
        }
    }
    let mut places = blocks;
    let free = tlsf.free_bytes();
    // SAFETY: the blocks are the test's alone, reached after it where they were told to lie.
    let mut slide = |tlsf: &mut Tlsf<2, 1>| unsafe {
        let (mut at, mut slid) = (tlsf.area(), 0);
        while let Some((bytes, free)) = tlsf.block_at(at) {
            let past = at.add(bytes);
            let held = tlsf.block_at(past);
            if free && past != stays && held.is_some() {
                assert_eq!(tlsf.free_before(past), at);
                let moved = places.iter().position(|&place| place == past);
                places[moved.expect("a held block")] = at;
                at = at.add(tlsf.slide(at));
                let mut walked = 0;
                tlsf.each_block(&mut |_, bytes, _| walked += bytes);
                assert_eq!(walked, area, "the arena is whole");
                slid += 1;
            } else {
                at = past;
            }
        }
        slid
    };
    assert_eq!(
        slide(&mut tlsf),
        2,
        "one after each hole but where a block stays"
    );
    assert_eq!(
        slide(&mut tlsf),
        0,
        "nothing is free before a block that slides now"
    );
    let start = tlsf.area_start();
    let offsets = [1, 3, 4, 6].map(|n| places[n].as_ptr() as usize - start);
    assert_eq!(offsets, [0, 208, 240, 320]);
    for n in [1, 3, 4, 6] {
        assert!(body(places[n], sizes[n])
            .iter()
            .all(|&byte| byte == n as u8));
        // SAFETY: a held block's size word.
        let word = unsafe { places[n].add(SIZE_WORD_AT).cast::<usize>().read() };
        assert_eq!(word & holder, holder, "its holder's bits");
    }
    assert_eq!(tlsf.free_bytes(), free, "no byte is lost");
    assert_eq!(free_blocks(&tlsf), [(48, 160), (384, area - 384)]);
    let long = tlsf.long_free().expect("the bytes between");
    assert_eq!(long.as_ptr() as usize - start, 48, "not the untouched tail");
    let (found, _) = tlsf.take(160).expect("the bytes between lie together");
    // SAFETY: as above.
    unsafe {
        tlsf.give(found);
        for n in [1, 3, 4, 6] {
            assert_eq!(tlsf.give(places[n]), Some(sizes[n]));
        }
    }
    assert_eq!(free_blocks(&tlsf), [(0, area)]);
}

/// The spans of the tests of them: how far apart, how many bytes of one the area writes, and the bytes
/// of its one block where it is a run of its own.
const STRIDE: usize = 40 * GRANULE;
const ROOM: usize = 34 * GRANULE;
const ALONE: usize = ROOM - LEAST_BLOCK;

/// An allocator of `area` bytes past `count` spans, its control before the area and long enough for the
/// classes of all of them.
fn below(count: usize, area: usize) -> (Vec<u128>, NonNull<u8>, Tlsf<2, 1>, Spans) {
    let control = Tlsf::<2, 1>::control_bytes(count * STRIDE + area);
    let (memory, at) = span(count * STRIDE + control + area);
    // SAFETY: the spans, the control and the area are the vector's, which its holder keeps.
    unsafe {
        let base = at.add(count * STRIDE);
        let mut tlsf = Tlsf::new(base, base.add(control), area).expect("an allocator");
        let spans = tlsf.spans_from(at, (STRIDE, ROOM), control);
        (memory, at, tlsf, spans.expect("spans below"))
    }
}

/// Spans joined to an area, in any order, are blocks of it until they leave, in any order: a walk
/// crosses each and the gap after it, a take cuts its block there once the area's own are spent, a give
/// joins nothing across a gap, a block that is to stay is cut from the area's own, and a span left is
/// written no more. Turned red by a gap that ends at the wrong span, a free block that reaches past its
/// span, or one of a span that left found by a take.
#[test]
fn spans_joined_are_blocks_of_the_area_until_they_leave() {
    for order in [[0u32, 1, 2], [2, 1, 0], [1, 2, 0], [1, 0, 2]] {
        let (_memory, at, mut tlsf, mut spans) = below(3, 1024);
        let own = spans.own();
        assert_eq!(tlsf.free_bytes(), 1024, "nothing below is the area's yet");
        let (spent, _) = tlsf.take(1024).expect("all of its own");
        assert_eq!(tlsf.take(1), None);
        for (joined, &n) in order.iter().enumerate() {
            // SAFETY: the span is the area's from here until it leaves, below.
            unsafe { tlsf.join(&mut spans, n) };
            assert_eq!(tlsf.free_bytes(), (joined + 1) * ALONE);
            assert_eq!(
                (spans.runs(), spans.bytes()),
                (joined + 1, (joined + 1) * ALONE)
            );
            let (mut walked, mut free) = (0, 0);
            tlsf.each_block_from(spans.low(), &mut |_, bytes, is_free| {
                walked += bytes;
                free += usize::from(is_free);
            });
            assert_eq!(free, joined + 1);
            assert_eq!(walked, (own - spans.low()) as usize * GRANULE + 1024);
        }
        let blocks: Vec<_> = core::iter::from_fn(|| tlsf.take(ALONE / 3 - GRANULE)).collect();
        assert_eq!(blocks.len(), 9);
        for &(block, _) in blocks.iter().rev() {
            // SAFETY: blocks this allocator handed out, each given once; as `spent`.
            unsafe { tlsf.give(block) };
        }
        assert_eq!(tlsf.take(ALONE + 1), None, "no block reaches past its span");
        // SAFETY: `own` is where its own blocks start.
        assert_eq!(unsafe { tlsf.take_past(own, 1) }, None);
        // SAFETY: as above.
        unsafe { tlsf.give(spent) };
        // SAFETY: as above.
        let (stays, _) = unsafe { tlsf.take_past(own, 1) }.expect("its own are free");
        assert_eq!(stays, spent);
        for (left, &n) in order.iter().enumerate() {
            let mut held = 0;
            assert!(tlsf.is_joined(&spans, n));
            // SAFETY: the span's blocks, all free, which nothing reaches once it left.
            unsafe {
                let blocks = tlsf.hold_span(&mut spans, n, &mut |_| held += 1);
                tlsf.leave(&mut spans, n, blocks.expect("a span joined"));
                at.add(n as usize * STRIDE).write_bytes(0xEE, STRIDE);
            }
            assert!(!tlsf.is_joined(&spans, n));
            // SAFETY: a span that is not joined is not read.
            assert_eq!(unsafe { tlsf.hold_span(&mut spans, n, &mut |_| ()) }, None);
            assert_eq!(held, 1);
            let mut walked = 0;
            tlsf.each_block_from(spans.low(), &mut |_, bytes, _| walked += bytes);
            assert_eq!(walked, (own - spans.low()) as usize * GRANULE + 1024);
            assert_eq!(tlsf.free_bytes(), 1024 - LEAST_BLOCK + (2 - left) * ALONE);
        }
        assert_eq!((spans.low(), spans.runs(), spans.bytes()), (own, 0, 0));
        // SAFETY: as above.
        unsafe { tlsf.give(stays) };
        assert_eq!(tlsf.free_bytes(), 1024);
    }
}

/// Spans that touch hold one block across them once they are closed up, whichever joined first, and one
/// that leaves the middle parts the run in two, each as long as it was up to there. Turned red by a gap
/// left between two spans that touch, one given up beside a span that is not joined or is being cleared,
/// or a block past the classes of the area's own.
#[test]
fn a_block_lies_across_spans_that_touch() {
    let (_memory, _at, mut tlsf, mut spans) = below(6, 256);
    let _own = tlsf.take(256).expect("all of its own");
    let all = 4 * STRIDE + ALONE;
    // SAFETY: as in the test above, here and below.
    unsafe {
        for n in [3, 1, 5, 2, 4] {
            tlsf.join(&mut spans, n);
        }
        assert_eq!(tlsf.take(ALONE + 1), None);
        assert!(tlsf.close_up(&mut spans) && !tlsf.close_up(&mut spans));
        assert_eq!((spans.runs(), spans.bytes()), (1, all));
        let (long, bytes) = tlsf.take(all).expect("one block of the five");
        assert_eq!((bytes, tlsf.free_bytes()), (all, 0));
        tlsf.give(long);

        let blocks = tlsf.hold_span(&mut spans, 3, &mut |_| ()).expect("joined");
        let (from, to) = blocks;
        assert_eq!(
            to.as_ptr() as usize - from.as_ptr() as usize,
            STRIDE + STRIDE - ALONE
        );
        tlsf.join(&mut spans, 0);
        assert!(
            tlsf.close_up(&mut spans),
            "what touches no span being cleared"
        );
        tlsf.leave(&mut spans, 3, blocks);
        assert_eq!((spans.runs(), spans.bytes()), (2, 3 * STRIDE + 2 * ALONE));
        assert_eq!(tlsf.free_bytes(), spans.bytes());
        assert!(!tlsf.close_up(&mut spans), "a span lies between them");
        assert!(tlsf.take(2 * STRIDE + ALONE).is_some());
        assert!(tlsf.take(STRIDE + ALONE).is_some());
        assert_eq!(tlsf.free_bytes(), 0);

        tlsf.join(&mut spans, 3);
        let held = tlsf.hold_span(&mut spans, 3, &mut |_| ());
        assert!(
            held.is_some() && !tlsf.close_up(&mut spans),
            "it is being cleared"
        );
        tlsf.stays(&mut spans);
        assert!(tlsf.close_up(&mut spans));
        assert_eq!(spans.runs(), 1);
    }
}

/// Whatever is taken, given, joined, closed up and left, in whatever order, a block of any length keeps
/// the bytes its holder wrote, a span that left is written by nobody, and every byte is a block's of the
/// area or nobody's. Turned red by a run parted at the wrong granule, a part of a block lost as a span
/// leaves, or a gap that ends short of the next run.
#[test]
fn spans_join_and_leave_a_run_of_any_blocks() {
    const COUNT: usize = 5;
    const STEPS: usize = if cfg!(miri) { 400 } else { 60_000 };
    let (_memory, at, mut tlsf, mut spans) = below(COUNT, 2_048);
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as usize % below
    };
    // SAFETY: a span's bytes, or a held block's past its head, each its holder's here.
    let bytes =
        |at: NonNull<u8>, len: usize| unsafe { core::slice::from_raw_parts_mut(at.as_ptr(), len) };
    // SAFETY: a span of the memory's.
    let start = |n: usize| unsafe { at.add(n * STRIDE) };
    let mut held: Vec<(NonNull<u8>, usize, u8)> = Vec::new();
    let mut joined = [false; COUNT];
    let (mut across, mut odd) = (0, 0);
    for n in 0..COUNT {
        bytes(start(n), STRIDE).fill(0xEE);
    }
    for step in 0..STEPS {
        match next(16) {
            0 | 1 => {
                let n = next(COUNT);
                if !joined[n] {
                    assert!(
                        bytes(start(n), STRIDE).iter().all(|&byte| byte == 0xEE),
                        "{n}"
                    );
                    // SAFETY: nobody holds the span.
                    unsafe { tlsf.join(&mut spans, n as u32) };
                    joined[n] = true;
                    continue;
                }
                // SAFETY: what lies in the span is let go of here, and reached no more.
                unsafe {
                    let (from, to) = tlsf
                        .hold_span(&mut spans, n as u32, &mut |_| ())
                        .expect("joined");
                    assert!(from < start(n).add(STRIDE) && start(n) < to);
                    held.retain(|&(block, _, _)| block < from || to <= block);
                    tlsf.leave(&mut spans, n as u32, (from, to));
                }
                joined[n] = false;
                bytes(start(n), STRIDE).fill(0xEE);
            }
            // SAFETY: every span joined is the area's.
            2 => _ = unsafe { tlsf.close_up(&mut spans) },
            3..=9 => {
                let most = [40, 300, STRIDE, 3 * STRIDE][next(4)];
                let asked = 1 + next(most);
                let taken = if step % 2 == 0 {
                    tlsf.take_from_end(asked)
                } else {
                    tlsf.take(asked)
                };
                if let Some((block, len)) = taken {
                    let mark = step as u8;
                    // SAFETY: past the block's head.
                    bytes(unsafe { block.add(GRANULE) }, len - GRANULE).fill(mark);
                    across += usize::from(len > ALONE && block < start(COUNT));
                    held.push((block, len, mark));
                }
            }
            _ if !held.is_empty() => {
                let (block, len, mark) = held.swap_remove(next(held.len()));
                // SAFETY: as above; the block is given once.
                let kept = bytes(unsafe { block.add(GRANULE) }, len - GRANULE);
                assert!(kept.iter().all(|&byte| byte == mark));
                // SAFETY: as above.
                assert_eq!(unsafe { tlsf.give(block) }, Some(len));
            }
            _ => {}
        }
        let taken: usize = held.iter().map(|(_, len, _)| len).sum();
        assert_eq!(tlsf.free_bytes() + taken, 2_048 + spans.bytes());
        let (mut walked, mut gaps) = (0, 0);
        tlsf.each_block_from(spans.low(), &mut |block, bytes, free| {
            walked += bytes;
            let is_gap = !free && !held.iter().any(|&(at, _, _)| at == block);
            gaps += usize::from(is_gap);
            odd += usize::from(is_gap && bytes % STRIDE != STRIDE - ALONE);
        });
        assert_eq!(gaps, spans.runs());
        assert_eq!(
            walked,
            (spans.own() - spans.low()) as usize * GRANULE + 2_048
        );
    }
    let least = if cfg!(miri) { 0 } else { STEPS / 200 };
    assert!(across > least && odd > least, "CONTROL: {across} {odd}");
}

/// The area starts on its first granule and the base is where the control was laid; a control not
/// aligned to its words is refused. Turned red by an area that is not where the blocks start, or a
/// base that is not the control's.
#[test]
fn the_area_starts_on_a_granule_and_the_base_is_the_control() {
    let (_memory, at) = span(1024);
    // SAFETY: a word and a byte past the span's start are inside it.
    let (control, unaligned) = unsafe { (at.add(4), at.add(1)) };
    let bytes = Tlsf::<2, 1>::control_bytes(1024);
    // SAFETY: the control's bytes and the area after them lie in the test's span, apart.
    let mut tlsf = unsafe { Tlsf::<2, 1>::new(control, control.add(bytes), 1024 - bytes - 4) }
        .expect("an allocator");
    assert_eq!(tlsf.base(), control);
    // SAFETY: as above.
    assert_eq!(
        tlsf.area(),
        unsafe { at.add(bytes + GRANULE) },
        "the next granule"
    );
    assert_eq!(tlsf.take(1).map(|(at, _)| at), Some(tlsf.area()));
    // SAFETY: as above.
    let refused = unsafe { Tlsf::<2, 1>::new(unaligned, at.add(512), 512) };
    assert!(refused.is_none(), "a control not aligned to its words");
}

/// Turned red by a least block other than 32 bytes or a take of no bytes that takes one.
#[test]
fn the_least_block_is_32_bytes_and_no_bytes_take_nothing() {
    let (_memory, at) = span(1024);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<2, 0>(at, 1024) }.expect("an allocator");
    let free = tlsf.free_bytes();
    assert_eq!(tlsf.take(0), None);
    assert_eq!(tlsf.free_bytes(), free);
    assert_eq!(tlsf.take(1).map(|(_, bytes)| bytes), Some(LEAST_BLOCK));
}

/// A block of the request's own class that holds it is found though the constant-time search
/// skips that class, and a request no free block holds is refused with nothing changed. Turned
/// red by a take that refuses without walking its own class's list.
#[test]
fn a_request_the_search_skips_is_taken_from_its_own_list() {
    let (_memory, at) = span(8192);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<3, 0>(at, 8192) }.expect("an allocator");
    // 17 granules: class [16, 18), which a search for 17 skips for the class from 18.
    let (lone, _) = tlsf.take(17 * GRANULE).expect("a block");
    let (_guard, _) = tlsf.take(LEAST_BLOCK).expect("a block");
    let rest = tlsf.free_bytes();
    let (_rest, _) = tlsf.take(rest).expect("the rest, whole");
    // SAFETY: a block this allocator handed out.
    assert!(unsafe { tlsf.give(lone) }.is_some());
    assert_eq!(free_blocks(&tlsf), [(offset(&tlsf, lone), 17 * GRANULE)]);
    assert_eq!(
        tlsf.take(18 * GRANULE),
        None,
        "no free block holds 18 granules"
    );
    assert_eq!(tlsf.free_bytes(), 17 * GRANULE);
    assert_eq!(tlsf.take(17 * GRANULE).map(|(place, _)| place), Some(lone));
    assert_eq!(tlsf.free_bytes(), 0);
}

/// Turned red by a give that accepts a place that is no block's start, or a block given twice.
#[test]
fn a_give_of_no_block_or_of_a_free_one_changes_nothing() {
    let (_memory, at) = span(2048);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<3, 0>(at, 2048) }.expect("an allocator");
    let (place, _) = tlsf.take(64).expect("a block");
    let (_other, _) = tlsf.take(64).expect("a block");
    let free = tlsf.free_bytes();
    // SAFETY: places of the area, refused before they are read as blocks they are not.
    unsafe {
        let inside = NonNull::new_unchecked(place.as_ptr().add(8));
        assert_eq!(tlsf.give(inside), None, "no granule's start");
        assert!(tlsf.give(place).is_some());
        assert_eq!(tlsf.give(place), None, "a block free already");
    }
    assert_eq!(tlsf.free_bytes(), free + 64);
}

/// The size word is the block's room, its bytes less the head; the holder's bits of it are not
/// read as size and are cleared on the way back. Turned red by a size word of the whole block, or a
/// size mask that keeps the holder's bits.
#[test]
fn the_holders_bits_are_not_the_size() {
    let (_memory, at) = span(2048);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<3, 0>(at, 2048) }.expect("an allocator");
    let area = tlsf.area_bytes();
    let (place, bytes) = tlsf.take(48).expect("a block");
    let holder = 0b1011usize << (usize::BITS - HOLDER_BITS);
    // SAFETY: the size word of a block this test holds.
    unsafe {
        let word = place.as_ptr().add(SIZE_WORD_AT).cast::<usize>();
        assert_eq!(word.read(), bytes - GRANULE, "the room after the head");
        word.write(word.read() | holder);
        assert!(tlsf.give(place).is_some());
    }
    assert_eq!(free_blocks(&tlsf), [(0, area)]);
}

/// A block taken holding the holder's bits carries them beside its room, and only them: bits
/// below the top [`HOLDER_BITS`] that the holder names are not written, so neither the allocator's
/// flags nor the size are the holder's to set. Turned red by a take that drops the holder's bits,
/// or one that writes every bit the holder names.
#[test]
fn a_block_taken_holding_bits_carries_only_the_holders_bits() {
    let (_memory, at) = span(2048);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<2, 1>(at, 2048) }.expect("an allocator");
    let area = tlsf.area_bytes();
    let holder = 0b1001usize << (usize::BITS - HOLDER_BITS);
    let (place, bytes) = tlsf
        .take_holding(48, holder | FREE | PREV_FREE | 0x100)
        .expect("a block");
    // SAFETY: the size word of a block this test holds, given back once.
    unsafe {
        let word = place.as_ptr().add(SIZE_WORD_AT).cast::<usize>();
        assert_eq!(word.read(), holder | (bytes - GRANULE));
        assert!(tlsf.give(place).is_some());
    }
    assert_eq!(free_blocks(&tlsf), [(0, area)]);
}

/// A held block's size word is marked when the block before it is given back, its holder's bits
/// and its room left as they are, and the mark joins the two when it comes back too. Turned red by
/// a mark that writes the whole word, or a give that does not read the mark.
#[test]
fn a_held_blocks_word_keeps_its_holders_bits_when_its_neighbour_frees() {
    let (_memory, at) = span(2048);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<2, 1>(at, 2048) }.expect("an allocator");
    let area = tlsf.area_bytes();
    let [a, b] = [64, 64].map(|bytes| tlsf.take(bytes).expect("a block").0);
    let holder = 0b0110usize << (usize::BITS - HOLDER_BITS);
    // SAFETY: the size word of a block this test holds, and blocks it gives back once.
    unsafe {
        let word = b.as_ptr().add(SIZE_WORD_AT).cast::<usize>();
        word.write(word.read() | holder);
        assert!(tlsf.give(a).is_some());
        assert_eq!(
            word.read(),
            holder | 48 | PREV_FREE,
            "marked, the rest kept"
        );
        assert!(tlsf.give(b).is_some());
    }
    assert_eq!(free_blocks(&tlsf), [(0, area)]);
}

/// The control is sized by the area, in whole granules: what the design states for the default
/// payload memory (`docs/size/steps/payload-arena.md` 3.3), and an area laid apart from it is
/// every byte it was handed. Turned red by a control sized otherwise, or an area cut by it.
#[test]
fn the_control_is_sized_by_the_area_and_lies_apart_from_it() {
    assert_eq!(Tlsf::<3, 0>::control_bytes(137_024), 432);
    assert_eq!(Tlsf::<2, 0>::control_bytes(137_024), 272);
    assert_eq!(Tlsf::<3, 2>::control_bytes(137_024), 368);
    assert_eq!(Tlsf::<3, 0>::control_bytes(1_040), 192);
    let (_control, control) = span(432);
    let (_memory, at) = span(137_024);
    // SAFETY: two spans of the test's, apart.
    let tlsf = unsafe { Tlsf::<3, 0>::new(control, at, 137_024) }.expect("an allocator");
    assert_eq!(tlsf.area_bytes(), 137_024);
    assert_eq!(tlsf.free_bytes(), 137_024);
}

/// Laying the allocator writes its control and nothing of its area, and a take writes the head of
/// the block it cuts and nothing past it. Turned red by a free block laid over the area when the
/// allocator is made, or a cut that writes the tail it leaves.
#[test]
fn laying_the_allocator_writes_nothing_in_its_area() {
    const MARK: u8 = 0x5A;
    let (_memory, at) = span(4096);
    // SAFETY: the span is the test's, 4,096 bytes of it.
    unsafe { at.as_ptr().write_bytes(MARK, 4096) };
    // SAFETY: as above, alive to the test's end.
    let mut tlsf = unsafe { laid::<2, 1>(at, 4096) }.expect("an allocator");
    let area = |tlsf: &Tlsf<2, 1>| {
        // SAFETY: the area lies in the span, which the test reads alone.
        unsafe { core::slice::from_raw_parts(tlsf.area().as_ptr(), tlsf.area_bytes()) }.to_vec()
    };
    assert!(
        area(&tlsf).iter().all(|&byte| byte == MARK),
        "no byte of the area"
    );
    let (block, bytes) = tlsf.take(100).expect("a block");
    assert_eq!(offset(&tlsf, block), 0);
    let written = area(&tlsf);
    assert!(
        written[bytes..].iter().all(|&byte| byte == MARK),
        "nothing past the block"
    );
}

/// A block cut from the tail and given back after the free block before it is joined with that
/// block and both go back to the tail: no free block is left on a list and the tail starts where
/// they did. Turned red by a give that lays the joined block on a list beside the tail, or that
/// leaves the block before it out.
#[test]
fn a_block_cut_from_the_tail_goes_back_to_it_with_the_free_block_before() {
    let (_memory, at) = span(4096);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<3, 0>(at, 4096) }.expect("an allocator");
    let area = tlsf.area_bytes();
    let [a, b, c] = [64, 96, 64].map(|bytes| tlsf.take(bytes).expect("a block").0);
    // SAFETY: blocks this allocator handed out, each given once.
    unsafe {
        assert!(tlsf.give(b).is_some());
        assert_eq!(
            free_blocks(&tlsf),
            [(64, 96), (224, area - 224)],
            "b on a list"
        );
        assert!(tlsf.give(c).is_some());
    }
    assert_eq!(
        free_blocks(&tlsf),
        [(64, area - 64)],
        "b and c back in the tail"
    );
    assert_eq!(tlsf.largest_free(), area - 64);
    // SAFETY: as above.
    unsafe { assert!(tlsf.give(a).is_some()) };
    assert_eq!(free_blocks(&tlsf), [(0, area)]);
    assert_eq!(tlsf.free_bytes(), area);
}

/// With the tail spent a take is answered from the free lists alone, and refused when no free block
/// holds it. Turned red by a take that reads past the tail's end, or a refusal while a free block
/// holds the request.
#[test]
fn a_take_past_a_spent_tail_is_answered_by_the_lists() {
    let (_memory, at) = span(2048);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<3, 0>(at, 2048) }.expect("an allocator");
    let (first, _) = tlsf.take(128).expect("a block");
    let (_guard, _) = tlsf.take(LEAST_BLOCK).expect("a block");
    let rest = tlsf.free_bytes();
    let (_rest, bytes) = tlsf.take(rest).expect("the tail, whole");
    assert_eq!(bytes, rest);
    assert_eq!(tlsf.free_bytes(), 0);
    assert_eq!(tlsf.take(1), None, "nothing free");
    // SAFETY: a block this allocator handed out, given once.
    assert!(unsafe { tlsf.give(first) }.is_some());
    assert_eq!(tlsf.take(256), None, "no free block holds it");
    assert_eq!(tlsf.take(128).map(|(place, _)| place), Some(first));
}

/// An area whose pages wait hands out blocks to its last byte, each committed before it is handed out:
/// a take past what is committed asks for a chunk, or for all of a block wider than one, a take the
/// committed part holds asks nothing, a refused page is a take refused with the area as it was, and
/// one the column has no room for asks for none. Turned red by a tail that runs past what is
/// committed, by a commit before the allocator's own refusal, or by an end short of the column's.
#[test]
fn an_area_committed_in_parts_is_handed_out_whole() {
    use crate::late_commit::recorded::{door, refuse_after, taken, Block};
    use crate::late_commit::{LateBlock, LateRef, OpenCommit, CHUNK, PAGE};
    const PAGES: usize = 100;
    /// Where the column starts in the block, and the area past the column's own head.
    const COLUMN: usize = PAGE + 48;
    const HEAD: usize = 96;
    let block = Block::of(PAGES);
    let account = LateBlock::new(door);
    let room = PAGES * PAGE - COLUMN;
    let (_control, control) = span(Tlsf::<2, 1>::control_bytes(room));
    // SAFETY: the column lies in the block, which with its account and the control outlives the
    // allocator; the control is apart from it.
    let (column, mut late, mut tlsf) = unsafe {
        let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(&account)));
        let late = walk.column(COLUMN, 1, room, 0).expect("the door answers");
        assert!(walk.finish(PAGES * PAGE));
        let rows = block.0.add(COLUMN);
        let tlsf = Tlsf::<2, 1>::new(control, rows.add(HEAD), room - HEAD).expect("an allocator");
        ((rows, room), late, tlsf)
    };
    assert_eq!(taken(), [(0, 2 * PAGE)], "the pages the column shares");
    // SAFETY: made over the column past its head, no block taken.
    unsafe { tlsf.end_at_committed(column, &late) };
    let whole = room - HEAD;
    let mut take = |tlsf: &mut Tlsf<2, 1>, bytes| {
        // SAFETY: the column the area was ended by, its rows kept by this call alone.
        let taken = unsafe { tlsf.take_reaching(bytes, 0, column, &mut late) };
        if let Some((place, bytes)) = taken {
            let ends = place.as_ptr() as usize - block.0.as_ptr() as usize + bytes;
            assert!(ends <= PAGES * PAGE - late.waiting(), "ends at {ends}");
        }
        taken
    };
    assert!(take(&mut tlsf, 1000).is_some() && take(&mut tlsf, 0).is_none());
    assert_eq!(
        taken(),
        [],
        "what is committed holds the first, and no bytes ask nothing"
    );
    // A page the memory has not.
    refuse_after(Some(0));
    let before = (tlsf.free_bytes(), tlsf.reached_bytes());
    assert!(take(&mut tlsf, PAGE).is_none());
    assert_eq!((tlsf.free_bytes(), tlsf.reached_bytes()), before);
    assert!(take(&mut tlsf, PAGE).is_some(), "asked again");
    assert_eq!(taken(), [(2 * PAGE, CHUNK)]);
    // A block given back is taken again before a page is asked for.
    let (place, bytes) = take(&mut tlsf, CHUNK / 2).expect("a block");
    // SAFETY: a block this allocator handed out, given once.
    assert!(unsafe { tlsf.give(place) }.is_some());
    assert_eq!(take(&mut tlsf, CHUNK / 2), Some((place, bytes)));
    assert_eq!(taken(), []);
    let (_, wide) = take(&mut tlsf, 2 * CHUNK).expect("a block wider than a chunk");
    assert!(wide >= 2 * CHUNK && taken().len() == 1, "by one commit");
    assert!(take(&mut tlsf, whole).is_none());
    assert_eq!(taken(), [], "no room for it in the column");
    while take(&mut tlsf, 1000).is_some() {}
    assert_eq!(account.waiting(), 0);
    assert!(tlsf.free_bytes() < 1000 + 2 * GRANULE, "the area is spent");
    assert!(whole - tlsf.reached_bytes() == tlsf.free_bytes());
}

/// A cut from the tail and a give back to it take as many steps whatever the area's size and the
/// blocks before the tail: no walk of the tail or of the blocks. Turned red by a take or a give
/// whose steps grow with the area or with the blocks held.
#[test]
fn a_cut_from_the_tail_and_its_give_take_constant_steps() {
    let steps = |bytes: usize, held: usize| {
        let (_memory, at) = span(bytes);
        // SAFETY: as above.
        let mut tlsf = unsafe { laid::<2, 1>(at, bytes) }.expect("an allocator");
        for _ in 0..held {
            tlsf.take(LEAST_BLOCK).expect("a block");
        }
        let before = tlsf.steps;
        let (block, _) = tlsf.take(64).expect("a block");
        let take = tlsf.steps - before;
        // SAFETY: a block this allocator handed out, given once.
        assert!(unsafe { tlsf.give(block) }.is_some());
        (take, tlsf.steps - before - take)
    };
    let small = steps(4096, 0);
    assert!(small.0 <= 2 && small.1 <= 2, "{small:?}");
    assert_eq!(steps(4 << 20, 0), small);
    assert_eq!(steps(4 << 20, 1000), small);
}

/// Turned red by a tag written for the block that ends the area, which no block after it reads,
/// or by a free block before a held one left without the tag the held one joins it by.
#[test]
fn the_block_that_ends_the_area_is_written_no_tag() {
    const MARK: u8 = 0xA5;
    let (_memory, at) = span(4096);
    // SAFETY: the span is the test's, 4,096 bytes of it.
    unsafe { at.as_ptr().write_bytes(MARK, 4096) };
    // SAFETY: as above, alive to the test's end.
    let mut tlsf = unsafe { laid::<3, 0>(at, 4096) }.expect("an allocator");
    let marked = usize::from_ne_bytes([MARK; WORD]);
    let last_word = |tlsf: &Tlsf<3, 0>| {
        // SAFETY: the area's last word, inside the span and aligned, as the area is in granules.
        unsafe {
            tlsf.area()
                .as_ptr()
                .add(tlsf.area_bytes() - WORD)
                .cast::<usize>()
                .read()
        }
    };
    assert_eq!(last_word(&tlsf), marked);
    let (first, _) = tlsf.take(100).expect("a block");
    let (second, _) = tlsf.take(100).expect("a block");
    assert_eq!(last_word(&tlsf), marked);
    // SAFETY: blocks this allocator handed out, read by nothing after.
    unsafe {
        tlsf.give(first).expect("a held block");
        tlsf.give(second).expect("a held block");
    }
    assert_eq!(free_blocks(&tlsf), [(0, tlsf.area_bytes())]);
    assert_eq!(last_word(&tlsf), marked);
}

/// Laying an allocator writes nothing, and neither does a take from the untouched tail past the
/// block's own head; the first free block of a class writes that class's bitmap and that list's
/// head alone. Turned red by a control cleared as it is laid, or by a list's first block that
/// writes another list's word.
#[test]
fn a_control_is_written_with_the_first_block_of_a_class() {
    const LEFT: u32 = 0xA5A5_A5A5;
    let (_memory, at) = span(4096);
    // SAFETY: the span is the test's, 4,096 bytes of it.
    unsafe { at.as_ptr().write_bytes(0xA5, 4096) };
    // SAFETY: as above, alive to the test's end.
    let mut tlsf = unsafe { laid::<3, 0>(at, 4096) }.expect("an allocator");
    let bitmaps = tlsf.first_levels as usize;
    let control = tlsf.control.as_ptr();
    let written = || {
        (0..bitmaps + (bitmaps << 3))
            // SAFETY: the words of the control.
            .filter(|&n| unsafe { control.add(n).read() } != LEFT)
            .collect::<Vec<_>>()
    };
    assert!(written().is_empty(), "laid");
    // SAFETY: the area's first byte, inside the span.
    assert_eq!(unsafe { tlsf.area().as_ptr().read() }, 0xA5);
    let [first, _second] = [64, 64].map(|bytes| tlsf.take(bytes).expect("a block").0);
    assert!(written().is_empty(), "two takes from the tail");
    // SAFETY: a block this allocator handed out, given once.
    unsafe { tlsf.give(first) }.expect("a held block");
    // Four granules: the fourth linear class of the first level.
    assert_eq!(written(), [0, bitmaps + 4]);
}

/// Over a control of any bytes an allocator answers a sequence of takes and gives as one over
/// zeroes does, its free blocks the same after each. Turned red by a bitmap or a head read before
/// a block of its class was laid (`Tlsf::lists_of`, `Tlsf::first_of`), or by a list that kept its
/// bit past its last block.
#[test]
fn an_allocator_over_any_bytes_answers_as_one_over_zeroes() {
    fn runs<const SLI: u32, const SHIFT: u32>(seed: u64) {
        const BYTES: usize = 16 * 1024;
        let mut filled = [0x00u8, 0xFF, 0xA5].map(|fill| {
            let (memory, at) = span(BYTES);
            // SAFETY: the span is the test's, `BYTES` of it.
            unsafe { at.as_ptr().write_bytes(fill, BYTES) };
            // SAFETY: as above, the memory kept beside it to the run's end.
            let tlsf = unsafe { laid::<SLI, SHIFT>(at, BYTES) }.expect("an allocator");
            (memory, tlsf, Vec::new())
        });
        let mut draw = Draw(seed);
        for step in 0..600 {
            let (gives, at, bytes) = (draw.below(5) < 2, draw.next(), 1 + draw.below(1500));
            let mut answers = filled.iter_mut().map(|(_, tlsf, held)| {
                let answer = if gives && !held.is_empty() {
                    let place = held.swap_remove(at as usize % held.len());
                    // SAFETY: a block this allocator handed out, given once.
                    (None, unsafe { tlsf.give(place) })
                } else {
                    let taken = tlsf.take(bytes as usize);
                    held.extend(taken.map(|(place, _)| place));
                    (taken.map(|(place, _)| offset(tlsf, place)), None)
                };
                (answer, tlsf.largest_free(), free_blocks(tlsf))
            });
            let zeroes = answers.next().expect("the one over zeroes");
            for other in answers {
                assert_eq!(other, zeroes, "seed {seed}, step {step}");
            }
        }
    }
    for seed in 0..8 {
        runs::<3, 0>(seed);
        runs::<2, 1>(seed);
    }
}

/// A small generator of the tests' sequences: SplitMix64, the same numbers on every machine.
pub(super) struct Draw(pub(super) u64);

impl Draw {
    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

/// Random takes and gives against a list of the blocks held: after each, the free bytes are the
/// area less what is held, no free block overlaps a held one, no two free blocks touch, and a
/// refusal means no free block holds the request.
fn model_check<const SLI: u32, const SHIFT: u32>(seed: u64) {
    const SPAN: usize = 64 * 1024;
    let (_memory, at) = span(SPAN);
    // SAFETY: as above.
    let mut tlsf = unsafe { laid::<SLI, SHIFT>(at, SPAN) }.expect("an allocator");
    let area = tlsf.area_bytes();
    let mut held: Vec<(usize, usize, NonNull<u8>)> = Vec::new();
    let mut draw = Draw(seed);
    // Each turn walks every free block: the interpreter reads the bodies in a hundred turns of
    // each shape, and the long walk is the native run's.
    let turns = if cfg!(miri) { 100 } else { 3000 };
    for _ in 0..turns {
        if held.is_empty() || draw.below(3) != 0 {
            let most = if draw.below(8) == 0 { 6000 } else { 300 };
            let asked = 1 + draw.below(most) as usize;
            match tlsf.take(asked) {
                Some((place, bytes)) => {
                    assert!(bytes >= asked && bytes.is_multiple_of(GRANULE));
                    held.push((offset(&tlsf, place), bytes, place));
                }
                None => {
                    let need = asked.div_ceil(GRANULE).max(LEAST as usize) * GRANULE;
                    assert!(
                        free_blocks(&tlsf).iter().all(|&(_, bytes)| bytes < need),
                        "refused {asked} with a free block that holds it"
                    );
                }
            }
        } else {
            let (_, _, place) = held.swap_remove(draw.below(held.len() as u64) as usize);
            // SAFETY: a block this allocator handed out, given once.
            assert!(unsafe { tlsf.give(place) }.is_some());
        }
        let free = free_blocks(&tlsf);
        let held_bytes: usize = held.iter().map(|&(_, bytes, _)| bytes).sum();
        assert_eq!(tlsf.free_bytes(), area - held_bytes);
        assert_eq!(
            free.iter().map(|&(_, bytes)| bytes).sum::<usize>(),
            tlsf.free_bytes()
        );
        let mut all: Vec<(usize, usize, bool)> =
            free.iter().map(|&(at, bytes)| (at, bytes, true)).collect();
        all.extend(held.iter().map(|&(at, bytes, _)| (at, bytes, false)));
        all.sort_unstable();
        for pair in all.windows(2) {
            assert_eq!(pair[0].0 + pair[0].1, pair[1].0, "blocks tile the area");
            assert!(!(pair[0].2 && pair[1].2), "two free blocks touch");
        }
        assert_eq!(all.last().map(|&(at, bytes, _)| at + bytes), Some(area));
    }
}

/// Turned red by any step of a take or a give that breaks the tiling, the count of free bytes,
/// the joining of free blocks or the exactness of a refusal, for each shape the replay weighs.
#[test]
fn takes_and_gives_keep_the_blocks_tiled_and_joined() {
    model_check::<2, 0>(1);
    model_check::<2, 1>(2);
    model_check::<2, 2>(3);
    model_check::<3, 0>(4);
    model_check::<3, 1>(5);
    model_check::<3, 2>(6);
}
