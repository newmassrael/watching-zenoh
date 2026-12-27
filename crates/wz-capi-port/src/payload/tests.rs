// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of the payload's body, over a memory of this crate's own (`TestMemory`).

use alloc::vec;
use alloc::vec::Vec;

use super::test_arena::{arena_largest_free, blocks_of_an_arena, blocks_refused, TestMemory};
use super::*;

type Block = super::Block<TestMemory>;
type ByteBuf = super::ByteBuf<TestMemory>;
type ChainWriter = super::ChainWriter<TestMemory>;

/// The bytes of the payload arena the pico ABI's default limits make.
const ARENA_BYTES: usize = 137_024;

/// The `len` bytes at `start`.
///
/// # Safety
/// The `len` bytes there are written and live while they are read.
unsafe fn lent_bytes<'a>(start: *const u8, len: usize) -> &'a [u8] {
    // SAFETY: the caller's.
    unsafe { core::slice::from_raw_parts(start, len) }
}

/// The pieces of `buf`, in order.
fn walk(buf: ByteBuf) -> Vec<Vec<u8>> {
    (0..buf.pieces())
        .filter_map(|at| buf.piece(at).map(<[u8]>::to_vec))
        .collect()
}

/// A writer whose table holds one piece, as a write cut back to its first piece leaves it, and one
/// handed a payload whole, with no table, each hand on that piece and no table, not copied. Turned red by a
/// writer that hands on its table (`ChainWriter::finish`), which a reader of one slice reads as a
/// chain, or by a copy.
#[test]
fn a_table_of_one_piece_is_handed_on_as_its_piece() {
    let mut appended = ChainWriter::new();
    appended
        .append(ByteBuf::copy_of(b"piece").expect("room"))
        .expect("room");
    let mut cut_back = ChainWriter::new();
    cut_back.write_all(b"piece").expect("room");
    cut_back.write_all(b"more").expect("room");
    assert_eq!(cut_back.pieces(), 2, "CONTROL: a piece past the first");
    cut_back.cut_back(5, 0);
    for (writer, tabled) in [(appended, false), (cut_back, true)] {
        assert_eq!(writer.chain.table().is_some(), tabled, "CONTROL: a table");
        assert_eq!(writer.pieces(), 1, "CONTROL: of one piece");
        let at = writer.piece(0).expect("one piece").as_ptr();
        let made = writer.finish();
        assert!(made.table().is_none(), "the piece and no table");
        assert_eq!(made.holders(), 1, "the table's share let go");
        assert_eq!(made.as_slice(), b"piece");
        assert_eq!(made.as_slice().as_ptr(), at, "not copied");
    }
}

/// A payload that is a part of a block holding more is never written after: a writer made of it
/// opens a piece of its own for what it writes, and the bytes of the block after the part stay
/// as they were; it is kept as the block of a slice copied, as its bytes do not start the block,
/// the bytes before it never read as its own. Turned red by a write into the room of a piece the
/// writer did not open (`ChainWriter::write_all`), or by a copy that reads the block from its start
/// (`ByteBuf::copy_range`).
#[test]
fn a_part_of_a_block_is_copied_before_it_is_written_or_kept() {
    let like = ByteBuf::copy_of(b"cd").expect("room");
    let (ab, cd) = (
        ByteBuf::copy_of(b"ab").expect("room"),
        like.try_clone().expect("room"),
    );
    let parts = [&ab, &cd];
    let mut starts = [core::ptr::null::<u8>(); 2];
    let block = Block::laid(&parts, &mut starts, InArena).expect("room");
    // SAFETY: `laid` wrote "cd" at `starts[1]` of `block`.
    let part = unsafe { ByteBuf::part_of(Some(&block), starts[1], &like) }.expect("a share");
    assert_eq!(part.holders(), 2);
    drop(block);
    assert_eq!(part.as_slice(), b"cd");
    let mut writer = ChainWriter::of(part);
    writer.write_all(b"ef").expect("room");
    assert_eq!(walk(writer.finish()), [b"cd".to_vec(), b"ef".to_vec()]);

    let block = Block::laid(&parts, &mut starts, InArena).expect("room");
    // SAFETY: as above.
    let kept = unsafe { ByteBuf::part_of(Some(&block), starts[1], &like) }.expect("a share");
    drop(block);
    let slice = kept.copied().expect("room");
    assert_eq!((slice.as_slice(), slice.holders()), (&b"cd"[..], 1));
}

/// Counts the releases of a caller's buffer.
unsafe extern "C" fn count_release(_value: *mut c_void, context: *mut c_void) {
    (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
}

/// Where a payload's bytes start, as the payload reaches them: past its payload too, to the
/// terminator a string's block holds.
fn start_of(buf: &ByteBuf) -> *const u8 {
    buf.start.as_ptr().cast_const()
}

/// An empty payload holds no block, and neither does its clone.
#[test]
fn an_empty_payload_holds_no_block() {
    let empty = ByteBuf::copy_of(&[]).expect("no room is asked for");
    assert!(empty.block.is_none());
    let clone = empty.try_clone().expect("no room is asked for");
    assert!(clone.block.is_none());
    assert!(clone.as_slice().is_empty());
}

/// A clone shares the block of the payload it was made from, which holds its bytes once, and
/// a copy has a block of its own.
#[test]
fn a_clone_shares_the_block_and_a_copy_has_its_own() {
    let first = ByteBuf::copy_of(b"shared bytes").expect("room for a payload");
    let clone = first.try_clone().expect("a share takes no room");
    assert_eq!(start_of(&clone), start_of(&first), "the same block");
    let copy = first.copied().expect("room for a copy");
    assert_ne!(start_of(&copy), start_of(&first), "a block of its own");
    assert_eq!(copy.as_slice(), b"shared bytes");
    drop(first);
    assert_eq!(
        clone.as_slice(),
        b"shared bytes",
        "the block lives with its last holder"
    );
}

/// A lent payload's clone is a copy, which outlives the lender's bytes.
#[test]
fn a_lent_payloads_clone_is_a_copy() {
    let lender = b"lent".to_vec();
    // SAFETY: `lender` outlives the lent payload, dropped first.
    let lent = unsafe { ByteBuf::lent(&lender) };
    let clone = lent.try_clone().expect("room for a copy");
    assert_ne!(start_of(&clone), lender.as_ptr());
    drop(lent);
    drop(lender);
    assert_eq!(clone.as_slice(), b"lent");
}

/// A lent payload read where a link lent it from a session's receive buffer clones as a share
/// of that buffer: the clone reads the bytes where they lie, copying none, the buffer stays out
/// of its pool after its link lets it go, and the clone's drop gives it back. CONTROL: the same
/// payload lent with no buffer named clones as a copy. While the pool has no other buffer for its
/// links to read into, a clone copies, and one of no bytes takes no share. Turned red by a clone
/// that copies a payload whose buffer is named (`ByteBuf::lent_in` keeping no block), by one that
/// shares the pool's last buffer (`ByteBuf::try_clone` not copying where none is to be shared),
/// by one that keeps a buffer for no byte, or by a drop that gives a receive buffer to the
/// process pool instead (`Block`'s drop not reading `RECEIVE`).
#[cfg(target_has_atomic = "8")]
#[test]
fn a_clone_of_a_lent_payload_shares_its_receive_buffer_and_copies_no_byte() {
    use core::sync::atomic::AtomicBool;
    use wz_session_core::bounded::{Arena, ARENA_ALIGN};

    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Region([u8; ARENA_ALIGN]);

    let bytes = Arena::counted_cells_bytes(64, 2).expect("a small pool");
    let region: &'static mut [Region] =
        std::vec![Region([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
    // leaked, so nothing else uses it and it outlives the pool and every holder.
    let mut arena = unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) };
    let pool = arena
        .lend_counted_cells_of::<AtomicBool>(64, 2)
        .expect("the pool");

    let mut link = pool.claim().expect("the link's buffer");
    link.as_mut_slice()[10..17].copy_from_slice(b"payload");
    let payload = &link.as_slice()[10..17];
    let at = payload.as_ptr();
    let cell = pool.payload_cell();
    assert!(cell.is_some(), "the pool's count is atomic");

    // SAFETY: `link` holds the buffer the bytes lie in while the lent payloads live.
    let control = unsafe { ByteBuf::lent_in(payload, None) };
    let copied = control.try_clone().expect("room for a copy");
    assert_ne!(start_of(&copied), at, "CONTROL: no buffer named, a copy");

    // SAFETY: as above.
    let lent = unsafe { ByteBuf::lent_in(payload, cell) };
    let other = pool.claim().expect("the pool's other buffer");
    let last = lent.try_clone().expect("room for a copy");
    assert_ne!(start_of(&last), at, "the links have no buffer beside it");
    assert_eq!(last.as_slice(), b"payload");
    drop(other);
    let clone = lent.try_clone().expect("a share takes no room");
    assert_eq!(start_of(&clone), at, "read where the link lent it");
    assert_eq!(clone.as_slice(), b"payload");

    // SAFETY: as above.
    let none = unsafe { ByteBuf::lent_in(&payload[..0], cell) };
    let empty = none.try_clone().expect("no byte takes no room");
    assert!(empty.block.is_none() && empty.as_slice().is_empty());

    drop(link);
    assert_eq!(
        pool.in_use(),
        1,
        "the clone keeps the buffer its link let go"
    );
    assert_eq!(clone.as_slice(), b"payload", "as it lies");
    drop(clone);
    assert_eq!(
        pool.in_use(),
        0,
        "the last holder gives it back to its pool"
    );
    drop(copied);
}

/// The caller's release runs once, when the last holder of its alias goes, and an alias reads
/// the caller's bytes where they lie.
#[test]
fn an_alias_is_released_once_by_its_last_holder() {
    let released = AtomicUsize::new(0);
    let bytes = *b"caller's";
    let release = Release::new(
        Some(count_release),
        bytes.as_ptr().cast_mut().cast::<c_void>(),
        (&released as *const AtomicUsize)
            .cast_mut()
            .cast::<c_void>(),
    );
    // SAFETY: `bytes` outlive the payload and its clone, both dropped below.
    let alias = unsafe { ByteBuf::aliased(bytes.as_ptr(), bytes.len(), release) }
        .expect("room for the record");
    assert_eq!(start_of(&alias), bytes.as_ptr(), "the caller's own bytes");
    let clone = alias.try_clone().expect("a share takes no room");
    drop(alias);
    assert_eq!(released.load(Ordering::SeqCst), 0, "a holder is left");
    drop(clone);
    assert_eq!(
        released.load(Ordering::SeqCst),
        1,
        "released once, by the last"
    );
}

/// A writer cuts its pieces where zenoh-pico's writer cuts its slices
/// (`vendor/zenoh-pico/src/collections/bytes.c` @ `_z_slice_t s = _z_slice_make(writer->cache->len * 2);`):
/// the first write is a piece of exactly its bytes, the next opens one of twice the last
/// piece's length and fills it before it opens another, an append closes the last piece, and
/// the write after it is a piece of exactly its bytes again. A payload of two writes is no one
/// slice, as zenoh-pico's contiguous view refuses one. A write within the last piece's room
/// fills it where it lies, and a refused write leaves the writer as it was. Turned red by a
/// cut that is not twice the last piece's length, a write that grows a piece it did not open,
/// or a refused write that keeps what it wrote.
#[test]
fn a_writer_cuts_its_pieces_where_zenoh_pico_cuts_them() {
    let mut writer = ChainWriter::new();
    writer.write_all(b"ab").expect("room");
    assert_eq!((writer.pieces(), writer.room), (1, 0), "exactly its bytes");
    writer.write_all(b"c").expect("room");
    assert_eq!(
        (writer.pieces(), writer.room),
        (2, 3),
        "twice the last piece's length"
    );
    assert!(writer.flat().is_none(), "two writes are no one slice");
    let second = writer.piece(1).map(<[u8]>::as_ptr);
    writer.write_all(b"def").expect("room");
    assert_eq!(
        (writer.pieces(), writer.piece(1).map(<[u8]>::as_ptr)),
        (2, second),
        "a write within the room fills it where it lies"
    );
    writer.write_all(b"gh").expect("room");
    assert_eq!(writer.room, 6, "the third piece is twice the second");
    writer
        .append(ByteBuf::copy_of(b"XY").expect("room"))
        .expect("room");
    writer.write_all(b"z").expect("room");
    writer.write_all(b"12").expect("room");
    let (extent, room, before) = (writer.extent, writer.room, bytes_of(&writer));
    assert_eq!(
        blocks_refused(|| writer.write_all(b"345")),
        Err(NoRoom),
        "no block for the next cut"
    );
    assert_eq!(
        (writer.extent, writer.room, bytes_of(&writer)),
        (extent, room, before)
    );
    assert_eq!(
        walk(writer.finish()),
        [
            b"ab".to_vec(),
            b"cdef".to_vec(),
            b"gh".to_vec(),
            b"XY".to_vec(),
            b"z".to_vec(),
            b"12".to_vec()
        ]
    );
}

/// A write refused for a block once it has filled the last piece's room leaves the writer as
/// it was: its length, its room, its pieces and its bytes, the bytes it wrote into that room
/// cut back; the same write is written whole once a block is free. Turned red by a refused
/// write that keeps the bytes it put into the last piece, or one that leaves the room it filled
/// promised to the next write.
#[test]
fn a_write_refused_for_a_block_leaves_the_writer_as_it_was() {
    let mut writer = ChainWriter::new();
    writer.write_all(b"ab").expect("room");
    writer.write_all(b"c").expect("room");
    let (extent, room, pieces, before) = (
        writer.extent,
        writer.room,
        writer.pieces(),
        bytes_of(&writer),
    );
    assert_eq!(
        (pieces, room),
        (2, 3),
        "CONTROL: room left in the last piece"
    );
    assert_eq!(
        blocks_refused(|| writer.write_all(b"defgh")),
        Err(NoRoom),
        "no block to open"
    );
    assert_eq!(
        (
            writer.extent,
            writer.room,
            writer.pieces(),
            bytes_of(&writer)
        ),
        (extent, room, pieces, before)
    );
    writer.write_all(b"defgh").expect("room");
    assert_eq!(bytes_of(&writer), b"abcdefgh");
    assert_eq!(
        walk(writer.finish()),
        [b"ab".to_vec(), b"cdef".to_vec(), b"gh".to_vec()]
    );
}

/// A writer is bounded by the payload arena alone, as zenoh-pico's by its heap: on an
/// arena, writes of a thousand bytes are pieces cut where
/// zenoh-pico cuts them, each twice the last, until the next cut is one no free block holds,
/// where the write is refused with pico's out of memory and the writer is as it was, though a
/// free block may hold a shorter cut. The arena of the default limits holds seven pieces, past
/// the 69,632 bytes sixteen pieces of the largest block held. Turned red by a cut clamped to a
/// block's room, a limit of pieces, or a refusal that falls back to a shorter cut, comes while
/// a free block holds the cut, or keeps what it wrote.
#[test]
fn a_writer_is_bounded_by_the_arena_alone() {
    blocks_of_an_arena(ARENA_BYTES, |room| {
        let mut writer = ChainWriter::new();
        let mut whole = Vec::new();
        let mut round = 0usize;
        let refused = loop {
            let chunk: Vec<u8> = (0..1000usize).map(|k| ((k + round) % 251) as u8).collect();
            let before = (writer.extent, writer.room, writer.pieces());
            match writer.write_all(&chunk) {
                Ok(()) => whole.extend_from_slice(&chunk),
                Err(no_room) => break (no_room, before),
            }
            assert!(whole.len() <= room, "no more than the arena's room");
            round += 1;
        };
        assert_eq!(refused.0, NoRoom);
        assert_eq!(
            (writer.extent, writer.room, writer.pieces()),
            refused.1,
            "refused as it was"
        );
        assert_eq!(bytes_of(&writer), whole);
        let pieces = writer.pieces();
        let cuts: Vec<usize> = (0..pieces).map(|k| 1000usize << k).collect();
        let mut lens: Vec<usize> = (0..pieces)
            .filter_map(|k| writer.piece(k).map(<[u8]>::len))
            .collect();
        if let Some(last) = lens.last_mut() {
            *last += writer.room;
        }
        assert_eq!(lens, cuts, "each cut twice the last");
        let cut = 1000usize << pieces;
        let block = (cut + HEAD).next_multiple_of(wz_heap::tlsf::GRANULE);
        let largest = arena_largest_free();
        assert!(
            largest < block,
            "refused only where no free block holds the cut: {largest} free, {block} asked"
        );
        assert_eq!(pieces, 7);
        assert!(whole.len() > 69_632);
        assert!(largest >= 1024, "a free block a shorter cut would fit");
    });
}

/// Payloads appended to a writer are pieces of their own, each the payload moved in, so clones
/// of one appended twice are two holders of its block. Turned red by an append that copies a
/// piece's bytes or merges it into the one before it.
#[test]
fn appended_payloads_are_pieces_of_their_own_and_share_their_blocks() {
    let mut writer = ChainWriter::of(ByteBuf::copy_of(b"head").expect("room"));
    let tail = ByteBuf::copy_of(b"tail").expect("room");
    for _ in 0..2 {
        let share = tail.try_clone().expect("a share takes no room");
        writer.append(share).expect("room");
    }
    assert_eq!(bytes_of(&writer), b"headtailtail");
    assert_eq!(writer.len(), 12);
    assert_eq!(writer.pieces(), 3);
    assert_eq!(writer.piece(0), Some(&b"head"[..]));
    assert_eq!(writer.piece(1), Some(&b"tail"[..]));
    assert_eq!(writer.piece(2), Some(&b"tail"[..]));
    assert_eq!(writer.piece(3), None);
    assert_eq!(writer.flat(), None, "a chain lies in no one slice");
    let shared = writer.piece(1).expect("a piece").as_ptr();
    assert_eq!(shared, start_of(&tail), "no byte copied");
    assert_eq!(tail.holders(), 3);
    assert_eq!(tail.as_slice(), b"tail");
    drop(writer);
    assert_eq!(
        tail.holders(),
        1,
        "the last holder of a table lets its pieces go"
    );
}

/// A payload appended to an empty writer is its first piece, with no empty one before it.
/// Turned red by an append that keeps a piece for the writer's bytes it never had.
#[test]
fn an_append_to_an_empty_writer_starts_at_its_first_piece() {
    let mut writer = ChainWriter::new();
    writer
        .append(ByteBuf::copy_of(b"ab").expect("room"))
        .expect("room");
    assert_eq!(writer.pieces(), 1);
    assert_eq!(writer.piece(0), Some(&b"ab"[..]));
    assert_eq!(writer.piece(1), None);
    assert_eq!(
        writer.finish().flat(),
        Some(&b"ab"[..]),
        "one piece lies in one slice"
    );
}

/// A chain appended to a writer brings each of its pieces, in order, and no index past the
/// last names one; a write after an append opens a piece of its own, as zenoh-pico's writer
/// opens a slice once an append dropped its cache.
#[test]
fn a_chain_appends_each_of_its_pieces() {
    let mut writer = ChainWriter::of(ByteBuf::copy_of(b"x").expect("room"));
    writer
        .append(ByteBuf::copy_of(b"ab").expect("room"))
        .expect("room");
    let mut parts = ChainWriter::of(ByteBuf::copy_of(b"p").expect("room"));
    parts
        .append(ByteBuf::copy_of(b"q").expect("room"))
        .expect("room");
    parts.write_all(b"rs").expect("room");
    let share = parts.try_clone().expect("a share takes no room");
    writer.append(share).expect("room");
    assert_eq!(bytes_of(&writer), b"xabpqrs");
    let all: Vec<_> = (0..writer.pieces())
        .filter_map(|k| writer.piece(k))
        .collect();
    assert_eq!(all, [&b"x"[..], b"ab", b"p", b"q", b"rs"]);
    assert_eq!(writer.piece(usize::MAX), None);
    assert_eq!(
        bytes_of(&parts),
        b"pqrs",
        "a chain another holder reads is left whole"
    );
}

/// An append moves the payload in and counts no holder: one appended to an empty writer is the
/// writer's as it is, a chain its table with it, with no block taken; one appended after it
/// takes the one table both lie in; and a chain of its own gives up its pieces. A refused table
/// leaves the writer as it was. Turned red by an append that shares a piece it was moved, or
/// that makes a table for one piece.
#[test]
fn an_append_moves_the_payload_and_takes_one_table_for_two() {
    let payload = |bytes: &[u8]| ByteBuf::copy_of(bytes).expect("room");
    let (first, second) = (payload(b"ab"), payload(b"cd"));
    let at = [start_of(&first), start_of(&second)];
    let mut writer = ChainWriter::new();
    assert_eq!(
        blocks_refused(|| writer.append(first)),
        Ok(()),
        "no table for one payload"
    );
    assert!(writer.table().is_none());
    assert_eq!(
        blocks_refused(|| writer.append(second.try_clone()?)),
        Err(NoRoom)
    );
    assert_eq!((bytes_of(&writer), writer.pieces()), (b"ab".to_vec(), 1));
    writer.append(second).expect("room for the table");
    let held: Vec<_> = (writer.piece_bufs().iter())
        .map(|piece| (start_of(piece), piece.holders()))
        .collect();
    assert_eq!(held, [(at[0], 1), (at[1], 1)], "each piece itself");
    let table = writer.table().map(Block::contents);

    let mut whole = ChainWriter::new();
    assert_eq!(blocks_refused(|| whole.append(writer.finish())), Ok(()));
    assert_eq!(whole.table().map(Block::contents), table, "its table too");

    let mut after = ChainWriter::of(payload(b"x"));
    after.append(whole.finish()).expect("room for the table");
    let held: Vec<_> = (after.piece_bufs().iter())
        .map(|piece| (start_of(piece), piece.holders()))
        .collect();
    assert_eq!(
        held[1..],
        [(at[0], 1), (at[1], 1)],
        "moved out of the chain"
    );
    assert_eq!(walk(after.finish()), [&b"x"[..], b"ab", b"cd"]);
}

/// An empty payload appended brings no piece, not an empty one, and the writer's own bytes
/// stay its one piece, with no table. Turned red by an append that keeps a piece for a payload
/// of no byte.
#[test]
fn an_empty_payload_appended_brings_no_piece() {
    let mut writer = ChainWriter::of(ByteBuf::copy_of(b"x").expect("room"));
    writer.append(ByteBuf::new()).expect("room");
    assert!(writer.table().is_none());
    assert_eq!(writer.pieces(), 1);
    assert_eq!(writer.piece(0), Some(&b"x"[..]));
    assert_eq!(writer.piece(1), None);
}

/// Three payloads appended to an empty writer are read back as three slices through the slice
/// iterator; the first write after them opens a fourth of exactly its bytes and the next opens
/// a fifth, as zenoh-pico's writer does; a writer made of a payload writes after its bytes in a
/// piece of its own. Turned red by a write after an append that grows the appended piece.
#[test]
fn a_write_after_an_append_opens_a_piece_of_its_bytes() {
    let mut writer = ChainWriter::new();
    for part in [&b"ab"[..], b"c", b"def"] {
        writer
            .append(ByteBuf::copy_of(part).expect("room"))
            .expect("room");
    }
    writer.write_all(b"gh").expect("room");
    writer.write_all(b"ij").expect("room");
    assert_eq!(
        walk(writer.finish()),
        [
            b"ab".to_vec(),
            b"c".to_vec(),
            b"def".to_vec(),
            b"gh".to_vec(),
            b"ij".to_vec()
        ]
    );
    let mut held = ChainWriter::of(ByteBuf::copy_of(b"x").expect("room"));
    held.write_all(b"y").expect("room");
    held.append(ByteBuf::copy_of(b"z").expect("room"))
        .expect("room");
    assert_eq!(
        walk(held.finish()),
        [b"x".to_vec(), b"y".to_vec(), b"z".to_vec()]
    );
}

/// An append or a write to a chain whose table a clone shares makes the writer a table of its
/// own, sharing the pieces: the other holder reads the pieces it held. Turned red by a write
/// into a table another holder reads.
#[test]
fn a_chain_shared_by_a_clone_is_left_to_it() {
    let mut writer = ChainWriter::of(ByteBuf::copy_of(b"ab").expect("room"));
    writer
        .append(ByteBuf::copy_of(b"cd").expect("room"))
        .expect("room");
    let held = writer.try_clone().expect("a share takes no room");
    assert_eq!(held.holders(), 2, "the table is shared");
    writer
        .append(ByteBuf::copy_of(b"ef").expect("room"))
        .expect("room");
    writer.write_all(b"gh").expect("room");
    assert_eq!((held.holders(), writer.holders()), (1, 1));
    assert_eq!(walk(held), [b"ab".to_vec(), b"cd".to_vec()]);
    assert_eq!(
        walk(writer.finish()),
        [
            b"ab".to_vec(),
            b"cd".to_vec(),
            b"ef".to_vec(),
            b"gh".to_vec()
        ]
    );
}

/// A writer appended forty payloads, past the sixteen pieces it was once held to, keeps each as
/// a piece of its own, a share of its block, its table doubled as it grows rather than grown a
/// piece at a time; a write after them opens a piece of its own and copies none of theirs. An
/// append whose table needs a block where there is none is refused with pico's out of memory,
/// the writer as it was. Turned red by a limit of pieces, a table grown short of twice its
/// pieces, or a refused append that keeps a piece.
#[test]
fn forty_appends_are_forty_pieces_and_a_write_after_them_opens_its_own() {
    let parts: Vec<ByteBuf> = (0..40usize)
        .map(|k| ByteBuf::copy_of(&[u8::try_from(k).expect("a byte")]).expect("room"))
        .collect();
    let mut writer = ChainWriter::new();
    let (mut tables, mut table) = (0usize, None);
    for part in &parts {
        let share = part.try_clone().expect("a share takes no room");
        writer.append(share).expect("room");
        let now = writer.table().map(|t| t.contents());
        if now != table {
            tables += 1;
            table = now;
        }
    }
    assert_eq!(writer.pieces(), 40);
    assert!(
        tables <= 7,
        "a table doubled each time it grew: {tables} tables"
    );
    for (k, part) in parts.iter().enumerate() {
        assert_eq!(
            writer.piece(k).map(<[u8]>::as_ptr),
            Some(start_of(part)),
            "piece {k} shared"
        );
    }
    let (extent, room, before) = (writer.extent, writer.room, bytes_of(&writer));
    let mut many = ChainWriter::new();
    for part in &parts {
        let share = part.try_clone().expect("a share takes no room");
        many.append(share).expect("room");
    }
    let many = many.finish();
    assert_eq!(
        blocks_refused(|| writer.append(many)),
        Err(NoRoom),
        "no block for a table of eighty pieces"
    );
    assert_eq!(
        (
            writer.extent,
            writer.room,
            writer.pieces(),
            bytes_of(&writer)
        ),
        (extent, room, 40, before)
    );
    assert_eq!(parts[0].holders(), 2, "the refused payload let go");
    writer.write_all(b"w").expect("room");
    assert_eq!(writer.pieces(), 41);
    assert_eq!(writer.piece(40), Some(&b"w"[..]));
    for (k, part) in parts.iter().enumerate() {
        assert_eq!(
            writer.piece(k).map(<[u8]>::as_ptr),
            Some(start_of(part)),
            "piece {k} not copied"
        );
    }
}

/// An append of a chain another holder reads, refused for a piece it cannot copy after it has
/// shared the pieces before it, lets those shares go and leaves the writer as it was: its length, its room, its pieces and
/// its bytes, and the shared piece's block held by its payload alone again. Turned red by a
/// refusal that keeps a share it wrote, or one that lets a piece of the writer's own go.
#[test]
fn an_append_refused_halfway_lets_its_shares_go() {
    let mut writer = ChainWriter::new();
    writer.write_all(b"ab").expect("room");
    writer.write_all(b"c").expect("room");
    writer.chain.own_table(2, 4).expect("room");
    let (extent, room, pieces, before) = (
        writer.extent,
        writer.room,
        writer.pieces(),
        bytes_of(&writer),
    );
    let mut chain = ByteBuf::copy_of(b"de").expect("room");
    let table = chain.own_table(1, 2).expect("room");
    // SAFETY: the chain's table, of this one holder, has room for a second piece; the lent
    // bytes are static.
    unsafe {
        table.pieces_at().add(1).write(ByteBuf::lent(b"fg"));
        table.count_word().write(2);
    }
    chain.extent = 4 | MARKED;
    let first = |chain: &ByteBuf| chain.piece_bufs().first().map_or(0, ByteBuf::holders);
    assert_eq!(
        first(&chain),
        1,
        "CONTROL: the first piece held by the chain alone"
    );
    let held = chain.try_clone().expect("a share takes no room");
    assert_eq!(
        blocks_refused(|| writer.append(chain)),
        Err(NoRoom),
        "no block for the lent piece's copy"
    );
    assert_eq!(
        (
            writer.extent,
            writer.room,
            writer.pieces(),
            bytes_of(&writer)
        ),
        (extent, room, pieces, before)
    );
    assert_eq!(first(&held), 1, "the share let go");
    drop(held);
    writer.write_all(b"d").expect("room");
    assert_eq!(walk(writer.finish()), [b"ab".to_vec(), b"cd".to_vec()]);
}

/// Appends past the room of a table move its pieces into a larger one, every piece kept in
/// order. Turned red by a growth that loses or reorders a piece, or lets one go.
#[test]
fn appends_keep_every_piece_as_the_table_grows() {
    let mut writer = ChainWriter::new();
    let mut whole = Vec::new();
    let parts: Vec<Vec<u8>> = (0..40usize)
        .map(|k| vec![u8::try_from(k % 251).expect("a byte"); k % 5 + 1])
        .collect();
    for part in &parts {
        writer
            .append(ByteBuf::copy_of(part).expect("room"))
            .expect("room");
        whole.extend_from_slice(part);
    }
    assert_eq!(writer.pieces(), 40);
    assert_eq!(bytes_of(&writer), whole);
    for (k, part) in parts.iter().enumerate() {
        assert_eq!(writer.piece(k), Some(&part[..]), "piece {k}");
    }
    assert_eq!(writer.piece(40), None);
}

/// One reading reads a chain for each reader: a piece by its index and none past the last,
/// bytes copied from a start at a piece's end, and bytes found where they lie when one piece
/// holds them and joined when they cross pieces. Turned red by a reading that counts a start at
/// a piece's end in that piece, or finds bytes in a piece that holds only part of them.
#[test]
fn one_reading_reads_each_readers_bytes_at_the_pieces_edges() {
    let mut writer = ChainWriter::new();
    for part in [&b"ab"[..], b"cde", b"f"] {
        writer
            .append(ByteBuf::copy_of(part).expect("room"))
            .expect("room");
    }
    let chain = writer.finish();
    assert_eq!(
        (chain.piece(0), chain.piece(2), chain.piece(3)),
        (Some(&b"ab"[..]), Some(&b"f"[..]), None)
    );
    let mut out = [0u8; 4];
    // SAFETY: `out` has room for four bytes, apart from the chain's.
    let copied = unsafe { chain.copy_to(2, out.as_mut_ptr(), 4) };
    assert_eq!(
        (copied, &out[..]),
        (4, &b"cdef"[..]),
        "a start at a piece's end"
    );
    // SAFETY: a copy of no byte writes none.
    assert_eq!(unsafe { chain.copy_to(0, core::ptr::null_mut(), 0) }, 0);
    match chain.joined(2, 3).expect("room") {
        Joined::Lies(bytes) => assert_eq!(bytes, b"cde"),
        Joined::Copied(_) => panic!("cde lies in one piece"),
    }
    match chain.joined(3, 3).expect("room") {
        Joined::Copied(copy) => assert_eq!(copy.as_slice(), b"def"),
        Joined::Lies(_) => panic!("def crosses two pieces"),
    }
}

/// A copy out of a chain reads across its pieces from any offset, as many bytes as asked and
/// no more than there are; a run in one piece is joined where it lies, and one across two is
/// joined into a block of its own. Turned red by a copy that restarts a piece at its start, or
/// a join that copies what lies in one piece.
#[test]
fn a_chain_is_read_across_its_pieces() {
    let mut chain = ChainWriter::of(ByteBuf::copy_of(b"abc").expect("room"));
    chain
        .append(ByteBuf::copy_of(b"defg").expect("room"))
        .expect("room");
    let mut out = [0u8; 8];
    // SAFETY: `out` holds as many bytes as each copy is given.
    let copied = unsafe { chain.copy_to(2, out.as_mut_ptr(), 4) };
    assert_eq!((copied, &out[..4]), (4, &b"cdef"[..]));
    // SAFETY: as above.
    let tail = unsafe { chain.copy_to(5, out.as_mut_ptr(), 8) };
    assert_eq!((tail, &out[..2]), (2, &b"fg"[..]), "no more than there are");
    // SAFETY: as above.
    assert_eq!(unsafe { chain.copy_to(9, out.as_mut_ptr(), 8) }, 0);
    let within = chain.joined(4, 2).expect("room");
    assert!(matches!(within, Joined::Lies(_)), "it lies in one piece");
    assert_eq!(&*within, b"ef");
    let across = chain.joined(1, 4).expect("room");
    assert!(matches!(across, Joined::Copied(_)), "it lies across two");
    assert_eq!(&*across, b"bcde");
    assert_eq!(&*chain.joined(7, 0).expect("room"), b"");
    assert_eq!(chain.copied().expect("room").as_slice(), b"abcdefg");
}

/// The bytes of `buf`, over its pieces.
fn bytes_of(buf: &ByteBuf) -> Vec<u8> {
    let mut out = vec![0u8; buf.len()];
    // SAFETY: `out` holds the payload's length of bytes.
    let copied = unsafe { buf.copy_to(0, out.as_mut_ptr(), out.len()) };
    assert_eq!(copied, buf.len());
    out
}

/// The caller's buffer a writer was handed whole is released once, when the payload the writer
/// hands on is dropped, and not as its table is let go: a share of it is the payload's. Turned
/// red by a writer that moves the piece out and lets it go with its table as well, or that
/// keeps a share of it (`ChainWriter::finish`).
#[test]
fn a_table_of_one_piece_lets_its_piece_go_once() {
    let released = AtomicUsize::new(0);
    let bytes = *b"piece";
    let release = Release::new(
        Some(count_release),
        bytes.as_ptr().cast_mut().cast(),
        core::ptr::from_ref(&released).cast_mut().cast(),
    );
    // SAFETY: `bytes` and the count outlive every holder of the payload, dropped below.
    let given = unsafe { ByteBuf::aliased(bytes.as_ptr(), bytes.len(), release) };
    let given = given.expect("room");
    let mut writer = ChainWriter::of(given);
    writer.chain.own_table(1, 1).expect("room");
    let made = writer.finish();
    assert_eq!(made.as_slice().as_ptr(), bytes.as_ptr(), "not copied");
    assert_eq!(released.load(Ordering::SeqCst), 0, "held by the payload");
    drop(made);
    assert_eq!(released.load(Ordering::SeqCst), 1, "let go once");
}

/// A copy of a range holds the same bytes whether the payload is one piece or a chain the range
/// crosses: from the range's start, as many as there are, none past the end or for no length,
/// and a string's NUL after them, which its length leaves out, where a length is asked for: a copy
/// of none is the empty payload, which starts at no place, and a string's the empty text, which starts
/// at a terminator. Turned red by a copy of one
/// piece that starts at the piece and not at the range, or that takes the piece's length for
/// the range's (`copy_range`).
#[test]
fn a_range_of_one_piece_and_of_a_chain_is_copied_alike() {
    let one = ByteBuf::copy_of(b"abcdef").expect("room");
    let mut writer = ChainWriter::of(ByteBuf::copy_of(b"ab").expect("room"));
    writer
        .append(ByteBuf::copy_of(b"cdef").expect("room"))
        .expect("room");
    let chain = writer.finish();
    assert_eq!((one.pieces(), chain.pieces()), (1, 2), "CONTROL");
    for (at, len, want) in [
        (0, 6, &b"abcdef"[..]),
        (1, 3, b"bcd"),
        (2, 2, b"cd"),
        (4, 9, b"ef"),
        (6, 1, b""),
        (9, 1, b""),
        (3, 0, b""),
    ] {
        for (buf, terminated) in [(&one, false), (&one, true), (&chain, false), (&chain, true)] {
            let made = buf.copy_range(at, len, terminated).expect("room");
            let of = (at, len, buf.pieces(), terminated);
            assert_eq!(made.as_slice(), want, "{of:?}");
            if len == 0 {
                assert!(made.block.is_none(), "{of:?}");
                assert_eq!(made.start == ByteBuf::EMPTY_TEXT, terminated, "{of:?}");
            }
            if terminated {
                // SAFETY: the copy laid a terminator after its bytes, in its own room, or is the
                // empty text, a terminator that stands; and `made` lives past the read.
                let nul = unsafe { *made.start.as_ptr().add(want.len()) };
                assert_eq!(nul, 0, "{of:?}");
            }
        }
    }
    assert_eq!(
        one.as_slice(),
        b"abcdef",
        "the payload copied is left as it was"
    );
}

/// A slice made of a chain holds its bytes joined in a block of its own, and a payload made
/// over that slice reads them as one piece. Turned red by a slice that keeps the chain's table
/// as its bytes.
#[test]
fn a_slice_of_a_chain_holds_its_bytes_joined() {
    let mut writer = ChainWriter::of(ByteBuf::copy_of(b"x").expect("room"));
    writer
        .append(ByteBuf::copy_of(b"ab").expect("room"))
        .expect("room");
    let slice = writer.finish().copied().expect("room");
    assert_eq!(slice.as_slice(), b"xab");
    assert_eq!((slice.pieces(), slice.extent), (1, 3));
}

/// A block whose holders are past half the address space is not shared again: the share is
/// refused and the count left as it was, where `Arc` would abort the process.
#[test]
fn a_block_shared_past_any_count_is_refused() {
    let block = Block::copy_of_parts(&[b"held"], false).expect("room");
    let past = isize::MAX as usize + 1;
    block.head().refs.store(past, Ordering::Relaxed);
    assert!(block.share().is_none());
    assert_eq!(block.head().refs.load(Ordering::Relaxed), past);
    block.head().refs.store(1, Ordering::Relaxed);
    let shared = block.share().expect("a second holder");
    assert_eq!(block.head().refs.load(Ordering::Relaxed), 2);
    drop(shared);
    assert_eq!(block.head().refs.load(Ordering::Relaxed), 1);
}

/// A string's bytes are followed by a terminator its payload does not count, however many parts
/// it is made of; an empty string is the empty text, a terminator alone, which holds no block. Turned red by
/// `ByteBuf::text_of` or `Block::copy_of_parts` leaving the terminator out or counting it.
#[test]
fn a_strings_terminator_lies_past_its_payload() {
    let text = ByteBuf::text_of(&[b"te", b"", b"xt"]).expect("room");
    // SAFETY: the string's block holds its four bytes and the terminator after them.
    assert_eq!(unsafe { lent_bytes(start_of(&text), 5) }, b"text\0");
    assert_eq!((text.as_slice(), text.pieces()), (&b"text"[..], 1));
    let empty = ByteBuf::text_of(&[b"", b""]).expect("no room is asked for");
    assert!(empty.block.is_none());
    assert_eq!((empty.start, empty.extent), (ByteBuf::EMPTY_TEXT, 0));
    // SAFETY: a terminator that stands.
    assert_eq!(unsafe { *start_of(&empty) }, 0);
    let slice = ByteBuf::copy_of_parts(&[b"te", b"xt"]).expect("room");
    assert_eq!(slice.as_slice(), b"text");
}

/// A chain is refused past the bytes a payload counts, the writer left as it was, though none of
/// its pieces is: pieces that read one buffer sum past any object. The CONTROL is the append
/// that reaches the bound. Turned red by a sum whose high bit is kept as the payload's mark,
/// whose length is then another's.
#[test]
fn a_chain_past_what_a_payload_counts_is_refused() {
    let source = *b"abc";
    // SAFETY: the bytes past the array's are read by nobody: lengths alone are asked.
    let standing = |len| unsafe { ByteBuf::standing(NonNull::from(&source).cast(), len) };
    let mut writer = ChainWriter::new();
    writer.append(standing(LEN_MAX - 3)).expect("the one piece");
    writer
        .append(standing(3))
        .expect("CONTROL: the bound itself");
    assert_eq!((writer.size(), writer.pieces()), (LEN_MAX, 2));
    assert!(writer.append(standing(1)).is_err());
    assert!(writer.append(standing(LEN_MAX)).is_err());
    assert!(writer.write_all(b"a").is_err());
    assert_eq!((writer.size(), writer.pieces()), (LEN_MAX, 2));
    assert_eq!(writer.piece(1), Some(&b"abc"[..]));
}
