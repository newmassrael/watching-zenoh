// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the heap holds for a caller that answers its refusal: the sequences, texts and boxes of
//! `alloc`, made and grown with no path that ends the program. Each asks the heap first and answers
//! a full one as a value ([`CapacityFull`], or `None`), where `Vec::push`, `Box::new` and `vec!`
//! would end the process.

use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::NonNull;

use crate::{take_block, CapacityFull};

/// Append `s` to `bytes` on the heap with one copy, all or nothing: refused, `bytes` is left as
/// it was. The room is asked of the heap with `try_reserve`, so a full heap is a refusal the caller
/// answers, where `Vec::extend_from_slice` would end the program; every heap text and byte buffer
/// a door appends to appends through this.
// Out of line: each heap text and buffer a door appends to inlined the reserve and the copy.
#[inline(never)]
pub fn push_heap_bytes(bytes: &mut Vec<u8>, s: &[u8]) -> Result<(), CapacityFull<()>> {
    bytes.try_reserve(s.len()).map_err(|_| CapacityFull(()))?;
    let len = bytes.len();
    // SAFETY: room for `s.len()` bytes past the length was reserved above; the bytes are written
    // there and the length set after them, and `u8` needs no drop.
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr(), bytes.as_mut_ptr().add(len), s.len());
        bytes.set_len(len.saturating_add(s.len()));
    }
    Ok(())
}

/// [`push_heap_bytes`] for a heap text: `s` appended whole, or refused with `text` as it was.
pub fn push_heap_text(text: &mut String, s: &str) -> Result<(), CapacityFull<()>> {
    // SAFETY: what is appended is a whole `str`, so the text stays UTF-8, and `push_heap_bytes`
    // writes all of it or none.
    push_heap_bytes(unsafe { text.as_mut_vec() }, s.as_bytes())
}

/// A copy of `s` on the heap of its own, or `None` when the heap has no room for it.
// Out of line: every text and buffer a door copies inlined an empty one and its refusal.
#[inline(never)]
pub fn heap_copy(s: &[u8]) -> Option<Vec<u8>> {
    let mut copy = Vec::new();
    push_heap_bytes(&mut copy, s).ok()?;
    Some(copy)
}

/// [`heap_copy`] of a text: a heap text of its own holding `s`, or `None` when the heap has no
/// room for it.
pub fn heap_text_copy(s: &str) -> Option<String> {
    // SAFETY: the bytes of a whole `str`, all of them.
    heap_copy(s.as_bytes()).map(|copy| unsafe { String::from_utf8_unchecked(copy) })
}

/// Append `value` to `rows` on the heap, or drop it when the heap has no room for one more row.
/// The room is asked with `try_reserve` and the row written into it, so the append has no path that
/// ends the program, where `Vec::push` growing would; every heap sequence a door grows by a row
/// grows through this, or through [`push_heap_row_or_back`].
// A refused row is dropped here, where it stands: handed back, each type's body kept a second way
// out for the whole row, and each caller a place for it and a drop of it.
pub fn push_heap_row<T>(rows: &mut Vec<T>, value: T) -> Result<(), CapacityFull<()>> {
    rows.try_reserve(1).map_err(|_| CapacityFull(()))?;
    // SAFETY: room for one more row was reserved above.
    unsafe { write_next_row(rows, value) };
    Ok(())
}

/// [`push_heap_row`] for a caller that has an act to make on a row the heap has no room for, such
/// as the wipe of a secret: the row is handed back.
pub fn push_heap_row_or_back<T>(rows: &mut Vec<T>, value: T) -> Result<(), CapacityFull<T>> {
    if rows.try_reserve(1).is_err() {
        return Err(CapacityFull(value));
    }
    // SAFETY: room for one more row was reserved above.
    unsafe { write_next_row(rows, value) };
    Ok(())
}

/// Write `value` past the last of `rows`, in the room reserved for it.
///
/// # Safety
/// `rows` has room for one more row than it holds.
#[inline(always)]
unsafe fn write_next_row<T>(rows: &mut Vec<T>, value: T) {
    let len = rows.len();
    // SAFETY: the caller's contract: the cell at the length is within the allocation and holds no
    // row, and the length covers it once it is written.
    unsafe {
        rows.as_mut_ptr().add(len).write(value);
        rows.set_len(len.saturating_add(1));
    }
}

/// `text` as a C string on the heap, its NUL laid in the one block it takes: `None` where the heap
/// has no room for it, or where `text` holds a NUL, which ends a C string.
pub fn heap_c_string(text: &[u8]) -> Option<alloc::ffi::CString> {
    let mut held = heap_rows(text.len().saturating_add(1)).ok()?;
    push_heap_bytes(&mut held, text).ok()?;
    push_heap_bytes(&mut held, &[0]).ok()?;
    alloc::ffi::CString::from_vec_with_nul(held).ok()
}

/// Place `value` at `at` in `rows` on the heap, the rows from `at` moved one down, or hand it
/// back when the heap has no room for one more row or `at` is past the last row. A sorted heap
/// sequence takes a row in its place through this, where `Vec::insert` would end the program on
/// a refusal and assert the index.
pub fn insert_heap_row<T>(rows: &mut Vec<T>, at: usize, value: T) -> Result<(), CapacityFull<T>> {
    let len = rows.len();
    if at > len || rows.try_reserve(1).is_err() {
        return Err(CapacityFull(value));
    }
    // SAFETY: `at <= len` and room for one more row was reserved above, so the rows from `at` are
    // moved within the allocation to free the cell at `at`, which `value` is written into, and
    // the length then covers the one row more.
    unsafe {
        let cell = rows.as_mut_ptr().add(at);
        core::ptr::copy(cell, cell.add(1), len.wrapping_sub(at));
        core::ptr::write(cell, value);
        rows.set_len(len.saturating_add(1));
    }
    Ok(())
}

/// No rows yet and room for `rows` of them, so as many pushes ask the heap for nothing:
/// `Vec::with_capacity` with no path that ends the program.
pub fn heap_rows<T>(rows: usize) -> Result<Vec<T>, CapacityFull<()>> {
    let block = rows_block(core::alloc::Layout::new::<T>(), rows).ok_or(CapacityFull(()))?;
    // SAFETY: the block is the global heap's, of `rows` rows of `T`'s own layout, or an aligned
    // address of none where those rows are of no bytes; none of them is written, as the length says.
    Ok(unsafe { Vec::from_raw_parts(block.cast::<T>().as_ptr(), 0, rows) })
}

/// A block of the heap for `rows` rows, each laid out as `row`, the layout of a type: `None` where
/// the heap refuses it or the rows are more than an address space holds, and an address that is
/// aligned and of no block where they are of no bytes.
// The layout is a value and this stands out of line, so every type's rows are asked for by one body.
#[inline(never)]
fn rows_block(row: core::alloc::Layout, rows: usize) -> Option<NonNull<u8>> {
    // A type's size is a multiple of its alignment, so its rows lie side by side with no gap.
    let bytes = row.size().checked_mul(rows)?;
    let layout = core::alloc::Layout::from_size_align(bytes, row.align()).ok()?;
    if bytes == 0 {
        return Some(row.dangling_ptr());
    }
    take_block(layout, false)
}

/// What `make` answers in a box of its own: `Box::new` with no path that ends the program. The
/// box's place is taken first, so a refusal runs no `make` and what it answers is written where it
/// stays.
#[inline]
pub fn heap_box<T>(make: impl FnOnce() -> T) -> Result<alloc::boxed::Box<T>, CapacityFull<()>> {
    let layout = core::alloc::Layout::new::<T>();
    let place = if layout.size() == 0 {
        NonNull::dangling()
    } else {
        take_block(layout, false)
            .ok_or(CapacityFull(()))?
            .cast::<T>()
    };
    // SAFETY: the place is a `T`'s, aligned and held by nothing else, written here before the box
    // reads it; a block is the global allocator's at that layout, as a box's is, and a value of no
    // bytes has none.
    unsafe {
        place.as_ptr().write(make());
        Ok(alloc::boxed::Box::from_raw(place.as_ptr()))
    }
}

/// `len` zero bytes on the heap, or `None` when the heap has no room for them: `vec![0; len]`
/// with no path that ends the program. The one body a link's records, a group's datagram and a raw
/// link's frame are each taken by.
pub fn zeroed_bytes(len: usize) -> Option<alloc::vec::Vec<u8>> {
    let mut bytes = alloc::vec::Vec::new();
    bytes.try_reserve_exact(len).ok()?;
    // SAFETY: room for `len` bytes was reserved above, and each is written before the length
    // covers it.
    unsafe {
        core::ptr::write_bytes(bytes.as_mut_ptr(), 0, len);
        bytes.set_len(len);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Room for rows is taken once and holds every row asked for, and more rows than the address
    /// space holds are refused with no end to the program.
    #[test]
    fn room_for_rows_is_taken_whole_or_refused() {
        let mut rows = heap_rows::<u16>(3).expect("room for three");
        let taken = rows.capacity();
        rows.extend([1, 2, 3]);
        assert_eq!((rows.as_slice(), rows.capacity()), (&[1, 2, 3][..], taken));
        assert!(heap_rows::<u16>(usize::MAX).is_err());
        assert!(heap_rows::<u16>(usize::MAX / 2).is_err());
        #[repr(align(64))]
        struct Wide([u8; 64]);
        let mut wide = heap_rows::<Wide>(2).expect("room for two");
        assert_eq!((wide.as_ptr().align_offset(64), wide.capacity()), (0, 2));
        wide.push(Wide([9; 64]));
        assert!(wide.iter().all(|row| row.0 == [9; 64]));
    }

    /// A box made in its place holds what was made, drops it once, and one of no bytes takes no
    /// block.
    #[test]
    fn a_box_made_in_its_place_is_a_box() {
        let held = alloc::rc::Rc::new(7u32);
        let boxed = heap_box(|| held.clone()).expect("room for a word");
        assert_eq!((**boxed, alloc::rc::Rc::strong_count(&held)), (7, 2));
        drop(boxed);
        assert_eq!(alloc::rc::Rc::strong_count(&held), 1);
        heap_box(|| ()).expect("nothing to have room for");
    }

    /// The bytes asked for, each zero, and `None` where the heap has no room: red if the length
    /// is short of the room reserved, a byte is left unwritten, or a refusal ends the program.
    #[test]
    fn zeroed_bytes_are_the_length_asked_each_zero_or_none_past_the_heap() {
        let bytes = zeroed_bytes(17).expect("the heap has room for 17 bytes");
        assert_eq!(bytes.len(), 17);
        assert!(bytes.iter().all(|byte| *byte == 0));
        assert_eq!(zeroed_bytes(0).map(|bytes| bytes.len()), Some(0));
        assert!(zeroed_bytes(usize::MAX).is_none());
    }

    /// Rows pushed and placed lie in the order asked for, one past the last is handed back, and a
    /// text grown by another is both. Turned red by a row written past the length or not counted.
    #[test]
    fn rows_and_text_grow_by_what_is_given() {
        let mut rows = Vec::new();
        push_heap_row(&mut rows, 1u32).expect("room");
        push_heap_row_or_back(&mut rows, 3).expect("room");
        insert_heap_row(&mut rows, 1, 2).expect("room");
        assert_eq!(
            insert_heap_row(&mut rows, 4, 9).map_err(|full| full.0),
            Err(9)
        );
        assert_eq!(rows, [1, 2, 3]);
        let mut text = heap_text_copy("ab").expect("room");
        push_heap_text(&mut text, "cd").expect("room");
        assert_eq!(text, "abcd");
        assert_eq!(heap_copy(b"ab").as_deref(), Some(&b"ab"[..]));
    }

    /// A C string is its text and one NUL, and a text that holds a NUL is none. Turned red by a
    /// string cut at the NUL it holds.
    #[test]
    fn a_c_string_is_its_text_or_none() {
        let held = heap_c_string(b"one").expect("room");
        assert_eq!(held.as_c_str(), c"one");
        assert!(heap_c_string(b"o\0e").is_none());
    }
}
