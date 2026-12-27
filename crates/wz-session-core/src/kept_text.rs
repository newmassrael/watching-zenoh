// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a reader keeps of a text it read, in bytes another holds for it: a value of the reader's
//! own type and the numbers after it ([`keep`], [`kept`]), alone or past the whole text they were
//! read of ([`keep_text`], [`text_kept`]), so a reader handed the same text again answers what it
//! did with the text compared and nothing read.
//!
//! Whether the bytes still hold what was kept is their holder's to know: nothing in them says it.

use core::any::TypeId;
use core::mem::{size_of, MaybeUninit};

/// Values put one after another in a room, each at whatever place the one before it ends.
struct Putting<'r> {
    room: &'r mut [MaybeUninit<u8>],
    bytes: usize,
}

impl Putting<'_> {
    /// Put `value` after what was put before it; `None` where the room is short for it.
    fn put<T: Copy + Send + Sync + 'static>(&mut self, value: &T) -> Option<()> {
        // SAFETY: a value's own bytes, which may be uninitialised between its fields.
        self.put_bytes(unsafe {
            core::slice::from_raw_parts(core::ptr::from_ref(value).cast(), size_of::<T>())
        })
    }

    /// Put `bytes` after what was put before them; `None` where the room is short for them.
    fn put_bytes(&mut self, bytes: &[MaybeUninit<u8>]) -> Option<()> {
        let end = self.bytes.checked_add(bytes.len())?;
        self.room.get_mut(self.bytes..end)?.copy_from_slice(bytes);
        self.bytes = end;
        Some(())
    }
}

/// The values [`Putting`] put, read in the order they were put.
struct ReadBack<'r>(&'r [MaybeUninit<u8>]);

impl ReadBack<'_> {
    /// The value put after the ones read; `None` past the last.
    ///
    /// # Safety
    /// That value was put as a `T`.
    unsafe fn next<T: Copy + Send + Sync + 'static>(&mut self) -> Option<T> {
        let (value, rest) = self.0.split_at_checked(size_of::<T>())?;
        self.0 = rest;
        // SAFETY: the caller's contract: the bytes of a `T`, at whatever place they lie.
        Some(unsafe { value.as_ptr().cast::<T>().read_unaligned() })
    }
}

/// Keep `value` and `numbers` at the start of `room`: how many bytes they take, or `None` where the
/// room is short for them, which leaves nothing in it to be read.
pub(crate) fn keep<T: Copy + Send + Sync + 'static>(
    room: &mut [MaybeUninit<u8>],
    value: &T,
    mut numbers: impl Iterator<Item = usize>,
) -> Option<usize> {
    let mut putting = Putting { room, bytes: 0 };
    putting.put(&TypeId::of::<T>())?;
    putting.put(value)?;
    numbers.try_for_each(|number| putting.put(&number))?;
    Some(putting.bytes)
}

/// What [`keep`] kept in `bytes`, the value and the numbers after it: `None` for no bytes, and for
/// another type than the value's.
///
/// # Safety
/// `bytes` are empty, or as many of a room as `keep` answered of it, which nothing wrote since.
pub(crate) unsafe fn kept<T: Copy + Send + Sync + 'static>(
    bytes: &[MaybeUninit<u8>],
) -> Option<(T, impl Iterator<Item = usize> + '_)> {
    let mut back = ReadBack(bytes);
    // SAFETY: the caller's contract: the type of the value is put first.
    if unsafe { back.next::<TypeId>() }? != TypeId::of::<T>() {
        return None;
    }
    // SAFETY: the value of that type follows it.
    let value = unsafe { back.next::<T>() }?;
    // SAFETY: numbers alone follow the value.
    let numbers = core::iter::from_fn(move || unsafe { back.next::<usize>() });
    Some((value, numbers))
}

/// How many bytes [`keep_text`] takes of a room for a text of `text` bytes, a `T` and `numbers`
/// numbers; `None` for more than are counted.
pub const fn text_bytes<T: 'static>(text: usize, numbers: usize) -> Option<usize> {
    let head = size_of::<[usize; 2]>().saturating_add(size_of::<TypeId>());
    let beside = head.saturating_add(size_of::<T>());
    match numbers.checked_mul(size_of::<usize>()) {
        Some(numbers) => match numbers.checked_add(beside) {
            Some(past) => text.checked_add(past),
            None => None,
        },
        None => None,
    }
}

/// Keep `text` whole in `room`, with `value` and `numbers` past it, for [`text_kept`] to know it by:
/// `None` where the room is short for them, which leaves nothing in it to be read.
pub fn keep_text<T: Copy + Send + Sync + 'static>(
    room: &mut [MaybeUninit<u8>],
    text: &[u8],
    value: &T,
    numbers: impl Iterator<Item = usize>,
) -> Option<()> {
    let (head, rest) = room.split_at_mut_checked(size_of::<[usize; 2]>())?;
    let (place, past) = rest.split_at_mut_checked(text.len())?;
    let bytes = keep(past, value, numbers)?;
    // SAFETY: a `MaybeUninit<u8>` is laid out as a `u8`.
    let written = unsafe { core::slice::from_raw_parts(text.as_ptr().cast(), text.len()) };
    place.copy_from_slice(written);
    let mut lengths = Putting {
        room: head,
        bytes: 0,
    };
    lengths.put(&[text.len(), bytes])
}

/// What was kept past `text` in `room`: `None` where the text kept there is another, and for another
/// type than the value's.
///
/// # Safety
/// The last [`keep_text`] of the room answered `Some`, and nothing wrote what it kept since.
pub unsafe fn text_kept<'r, T: Copy + Send + Sync + 'static>(
    room: &'r [MaybeUninit<u8>],
    text: &[u8],
) -> Option<(T, impl Iterator<Item = usize> + 'r)> {
    let mut back = ReadBack(room);
    // SAFETY: the caller's contract: the room starts with the two lengths.
    let [len, bytes] = unsafe { back.next::<[usize; 2]>() }?;
    if len != text.len() {
        return None;
    }
    let (place, past) = back.0.split_at_checked(len)?;
    // SAFETY: the text's bytes were written whole there, and a `MaybeUninit<u8>` is laid out as a
    // `u8`.
    if unsafe { core::slice::from_raw_parts(place.as_ptr().cast::<u8>(), len) } != text {
        return None;
    }
    // SAFETY: `keep` answered that many bytes of what follows the text.
    unsafe { kept(past.get(..bytes)?) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// A value with bytes between its fields that hold nothing.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Value {
        small: u8,
        wide: u64,
    }

    const VALUE: Value = Value { small: 3, wide: 70 };

    fn room<const BYTES: usize>() -> [MaybeUninit<u8>; BYTES] {
        [const { MaybeUninit::uninit() }; BYTES]
    }

    /// Turned red by a number read as the value, or the numbers in another order.
    #[test]
    fn a_text_is_known_with_what_was_kept_of_it() {
        let mut room = room::<256>();
        keep_text(&mut room, b"a text", &VALUE, [5, 6, 7].into_iter()).expect("room");
        // SAFETY: the room is as the line above left it.
        let (value, numbers) = unsafe { text_kept::<Value>(&room, b"a text") }.expect("kept");
        assert_eq!(value, VALUE);
        assert_eq!(numbers.collect::<Vec<_>>(), [5, 6, 7]);
    }

    /// Turned red by a text known by its length or its start alone, or by a value read as another
    /// type.
    #[test]
    fn another_text_and_another_type_are_not_known() {
        let mut room = room::<256>();
        keep_text(&mut room, b"a text", &VALUE, core::iter::empty()).expect("room");
        for other in [&b"a tex7"[..], b"a tex", b"a text ", b""] {
            // SAFETY: the room is as `keep_text` left it.
            assert!(unsafe { text_kept::<Value>(&room, other) }.is_none());
        }
        // SAFETY: as above.
        assert!(unsafe { text_kept::<[u64; 2]>(&room, b"a text") }.is_none());
    }

    /// Every room short of what is kept refuses it, and the room of its own size takes it. Turned
    /// red by a write that is not checked against the room's end.
    #[test]
    fn a_short_room_keeps_nothing() {
        let needs = text_bytes::<Value>(6, 2).expect("counted");
        let mut whole = room::<256>();
        for bytes in 0..needs {
            let short = whole.get_mut(..bytes).expect("within the room");
            assert!(keep_text(short, b"a text", &VALUE, [1, 2].into_iter()).is_none());
        }
        let fits = whole.get_mut(..needs).expect("within the room");
        assert!(keep_text(fits, b"a text", &VALUE, [1, 2].into_iter()).is_some());
        // SAFETY: the room is as the line above left it.
        let (value, numbers) = unsafe { text_kept::<Value>(fits, b"a text") }.expect("kept");
        assert_eq!((value, numbers.count()), (VALUE, 2));
    }

    /// Turned red by no bytes read as something kept.
    #[test]
    fn no_bytes_hold_nothing() {
        // SAFETY: no bytes.
        assert!(unsafe { kept::<Value>(&[]) }.is_none());
    }
}
