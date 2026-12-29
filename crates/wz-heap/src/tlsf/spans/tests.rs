// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use std::vec::Vec;

use super::super::tests::span;
use super::*;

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
