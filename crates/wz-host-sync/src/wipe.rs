// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Bytes overwritten before their memory is given back: a plain store to memory nothing reads
//! again is one the compiler may drop.

use core::mem::MaybeUninit;

/// Overwrite `bytes` with zeros.
pub fn wipe(bytes: &mut [u8]) {
    let (at, len) = (bytes.as_mut_ptr().cast::<MaybeUninit<u8>>(), bytes.len());
    // SAFETY: the same bytes, borrowed whole for the call; only zeros are written through the
    // slice, so each is still a `u8` after it.
    wipe_room(unsafe { core::slice::from_raw_parts_mut(at, len) });
}

/// Overwrite `room` with zeros, whatever of it was ever written: a word at a time but for the bytes
/// before the first whole one and past the last.
// One body for every secret's last holder: a wipe is no step of a message's.
#[inline(never)]
pub fn wipe_room(room: &mut [MaybeUninit<u8>]) {
    // SAFETY: bytes that promise no value, seen as words that promise none.
    let (before, words, after) = unsafe { room.align_to_mut::<MaybeUninit<usize>>() };
    zero_each(before, 0);
    zero_each(words, 0);
    zero_each(after, 0);
}

/// Overwrite each of `cells` with `zero`.
fn zero_each<T: Copy>(cells: &mut [MaybeUninit<T>], zero: T) {
    for cell in cells {
        // SAFETY: a live, writable cell; volatile, so the store is kept.
        unsafe { core::ptr::write_volatile(cell, MaybeUninit::new(zero)) };
    }
}

#[cfg(test)]
mod tests {
    use super::{wipe, wipe_room};
    use core::mem::MaybeUninit;

    /// Every byte is a zero after either, a slice of none among them. Turned red by a wipe that
    /// leaves the first or the last byte.
    #[test]
    fn every_byte_is_overwritten() {
        let mut bytes = [0xa5u8; 9];
        wipe(&mut bytes);
        assert_eq!(bytes, [0; 9]);
        wipe(&mut []);
        let mut room = [MaybeUninit::new(0xa5u8); 9];
        wipe_room(&mut room);
        // SAFETY: every byte was written above.
        assert!(room.iter().all(|byte| unsafe { byte.assume_init() } == 0));
    }

    /// Wherever the bytes start and however many they are, each of them is a zero and none beside
    /// them is touched. Turned red by a wipe that rounds either end to a word.
    #[test]
    fn a_wipe_ends_at_its_bytes_wherever_they_lie_in_a_word() {
        const ROOM: usize = 3 * size_of::<usize>();
        for start in 0..size_of::<usize>() {
            for end in start..=ROOM {
                let mut bytes = [0xa5u8; ROOM];
                wipe(&mut bytes[start..end]);
                for (at, byte) in bytes.iter().enumerate() {
                    let wiped = (start..end).contains(&at);
                    assert_eq!(
                        *byte,
                        if wiped { 0 } else { 0xa5 },
                        "{start}..{end} at {at}"
                    );
                }
            }
        }
    }
}
