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
    let mut tlsf = unsafe { Tlsf::<3, 0>::new(at, 4096) }.expect("an allocator");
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
    let mut tlsf = unsafe { Tlsf::<3, 0>::new(at, 4096) }.expect("an allocator");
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

/// Turned red by a walk that skips a block, or says a held one is free.
#[test]
fn every_block_is_walked_in_the_order_they_lie() {
    let (_memory, at) = span(1024);
    // SAFETY: as above.
    let mut tlsf = unsafe { Tlsf::<2, 1>::new(at, 1024) }.expect("an allocator");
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
}

/// The blocks that move lie one after another with their bytes and their holder's bits, the ones
/// that stay where they lay, and the free bytes between two that stay are one block, which a take
/// and the gives of every block after it find whole. Turned red by a block moved without its
/// bytes, a free block left on the list of where it lay, a size word that says the block before is
/// free, or a move told before the arena is whole.
#[test]
fn gathering_leaves_one_free_block_between_the_blocks_that_stay() {
    let (_memory, at) = span(1024);
    // SAFETY: as above.
    let mut tlsf = unsafe { Tlsf::<2, 1>::new(at, 1024) }.expect("an allocator");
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
    let any = unsafe {
        tlsf.gather(
            |block| block != stays,
            |tlsf, from, to| {
                let mut walked = 0;
                tlsf.each_block(&mut |_, bytes, _| walked += bytes);
                assert_eq!(walked, area, "the arena is whole");
                let moved = places.iter().position(|&place| place == from);
                places[moved.expect("a held block")] = to;
            },
        )
    };
    assert!(any);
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
    // SAFETY: nothing is free before a block that moves now.
    assert!(!unsafe { tlsf.gather(|block| block != stays, |_, _, _| unreachable!()) });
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

/// Turned red by an area or a base that is not where the span's blocks and the span itself start.
#[test]
fn the_area_is_where_the_blocks_start_and_the_base_where_the_span_does() {
    let (_memory, at) = span(1024);
    // SAFETY: the span past a word is inside the memory.
    let skewed = unsafe { at.add(8) };
    // SAFETY: as above.
    let mut tlsf = unsafe { Tlsf::<2, 1>::new(skewed, 1016) }.expect("an allocator");
    // SAFETY: as above.
    assert_eq!(tlsf.base(), unsafe { at.add(GRANULE) }, "the next granule");
    assert_eq!(tlsf.take(1).map(|(at, _)| at), Some(tlsf.area()));
}

/// Turned red by a least block other than 32 bytes or a take of no bytes that takes one.
#[test]
fn the_least_block_is_32_bytes_and_no_bytes_take_nothing() {
    let (_memory, at) = span(1024);
    // SAFETY: as above.
    let mut tlsf = unsafe { Tlsf::<2, 0>::new(at, 1024) }.expect("an allocator");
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
    let mut tlsf = unsafe { Tlsf::<3, 0>::new(at, 8192) }.expect("an allocator");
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
    let mut tlsf = unsafe { Tlsf::<3, 0>::new(at, 2048) }.expect("an allocator");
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
    let mut tlsf = unsafe { Tlsf::<3, 0>::new(at, 2048) }.expect("an allocator");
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
    let mut tlsf = unsafe { Tlsf::<2, 1>::new(at, 2048) }.expect("an allocator");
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
    let mut tlsf = unsafe { Tlsf::<2, 1>::new(at, 2048) }.expect("an allocator");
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

/// The control is carved from the span, in whole granules: what the design states for the
/// default payload memory (`docs/size/steps/payload-arena.md` 3.3). Turned red by a control laid
/// beside the span or sized otherwise.
#[test]
fn the_control_is_carved_from_the_span() {
    assert_eq!(Tlsf::<3, 0>::control_bytes(137_024), 432);
    assert_eq!(Tlsf::<2, 0>::control_bytes(137_024), 272);
    assert_eq!(Tlsf::<3, 2>::control_bytes(137_024), 368);
    assert_eq!(Tlsf::<3, 0>::control_bytes(1_040), 192);
    let (_memory, at) = span(137_024);
    // SAFETY: as above.
    let tlsf = unsafe { Tlsf::<3, 0>::new(at, 137_024) }.expect("an allocator");
    assert_eq!(tlsf.area_bytes(), 137_024 - 432);
}

/// The words of the control: the second-level bitmaps, then the lists' heads.
fn control_words<const SLI: u32, const SHIFT: u32>(tlsf: &Tlsf<SLI, SHIFT>) -> Vec<u32> {
    let words = tlsf.first_levels as usize + ((tlsf.first_levels as usize) << SLI);
    // SAFETY: the control's words lie at its start, aligned, as many as its classes count.
    unsafe { core::slice::from_raw_parts(tlsf.control.as_ptr(), words) }.to_vec()
}

/// Turned red by `new_zeroed` leaving a head of the control as the span read (a head is not
/// zero), or by its allocator answering a take otherwise than one laid over any memory.
#[test]
fn an_allocator_over_zeroed_memory_is_the_one_over_any() {
    let (_zeroed, at_zeroed) = span(8192);
    let (_dirty, at_dirty) = span(8192);
    // SAFETY: the span is the test's, 8,192 bytes of it.
    unsafe { at_dirty.as_ptr().write_bytes(0x5A, 8192) };
    // SAFETY: the spans are the test's, alive to its end; the first reads zero as `span` made it.
    let mut zeroed = unsafe { Tlsf::<3, 0>::new_zeroed(at_zeroed, 8192) }.expect("an allocator");
    // SAFETY: as above.
    let mut dirty = unsafe { Tlsf::<3, 0>::new(at_dirty, 8192) }.expect("an allocator");
    assert_eq!(control_words(&zeroed), control_words(&dirty));
    for bytes in [100, 300, 40, 1000] {
        let over_zero = zeroed
            .take(bytes)
            .map(|(place, had)| (offset(&zeroed, place), had));
        let over_any = dirty
            .take(bytes)
            .map(|(place, had)| (offset(&dirty, place), had));
        assert_eq!(over_zero, over_any);
    }
    assert_eq!(free_blocks(&zeroed), free_blocks(&dirty));
    assert_eq!(control_words(&zeroed), control_words(&dirty));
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
    let mut tlsf = unsafe { Tlsf::<3, 0>::new(at, 4096) }.expect("an allocator");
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
    let mut tlsf = unsafe { Tlsf::<SLI, SHIFT>::new(at, SPAN) }.expect("an allocator");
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
