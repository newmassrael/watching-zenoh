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

/// Overwrite `room` with zeros, whatever of it was ever written.
pub fn wipe_room(room: &mut [MaybeUninit<u8>]) {
    for byte in room {
        // SAFETY: a live, writable byte; volatile, so the store is kept.
        unsafe { core::ptr::write_volatile(byte, MaybeUninit::new(0)) };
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
}
