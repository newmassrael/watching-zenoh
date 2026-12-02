// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The options structs of the doors, each sized by the program (`crate::sized_in`): the defaults a
//! `*_default` door writes into one. A door reads one with `crate::sized_in::read_in`.
//!
//! A `*_default` door writes the library's defaults no further than the program's `struct_size`,
//! the bytes it writes being those of this build's struct; it leaves `struct_size` as the program
//! set it, and the program's bytes past this build's struct as they were: a program zeroes its
//! struct before it asks for the defaults, so a door handed the struct reads a field this library
//! does not have as unset, and refuses it when the program has set it. A struct shorter than its
//! base is written nothing, and the door it is then handed to refuses it.

use core::mem::size_of;
use core::ptr;

use crate::sized_in::SizedIn;

/// Write `defaults` into the program's options at `at`, no further than its `struct_size` and this
/// build's struct, `struct_size` kept as the program set it; nothing for a null `at` or a
/// `struct_size` under the base.
///
/// # Safety
/// `at` is null or points at a struct whose first field is `struct_size`, with that many bytes
/// writable. No alignment is assumed.
pub(crate) unsafe fn write_default<T: SizedIn>(at: *mut T, defaults: &T) {
    if at.is_null() {
        return;
    }
    // SAFETY: the caller's: `struct_size` is the first word, read alone since the struct may be
    // shorter than this build's.
    let declared = unsafe { at.cast::<usize>().read_unaligned() };
    if declared < T::BASE {
        return;
    }
    // SAFETY: `declared.min(size_of::<T>())` bytes are writable at `at` (the caller's) and readable
    // in `defaults`; the first word is written back to what the program declared.
    unsafe {
        ptr::copy_nonoverlapping(
            ptr::from_ref(defaults).cast::<u8>(),
            at.cast::<u8>(),
            declared.min(size_of::<T>()),
        );
        at.cast::<usize>().write_unaligned(declared);
    }
}

/// The checks every `*_default` door is held to: a struct of this build's size has every field
/// written to `defaults` (`same` compares the fields, padding being no field); a longer one has
/// those fields written, its `struct_size` kept and its bytes past this build's struct left as the
/// program set them; one a byte under the base, and 0, are written nothing; a null one is let be.
#[cfg(test)]
pub(crate) fn the_default_writes_no_further_than_its_size<T: SizedIn>(
    defaults: &T,
    same: impl Fn(&T, &T) -> bool,
    door: impl Fn(*mut T),
) {
    let own = size_of::<T>();
    let word = size_of::<usize>();
    let program = |size: usize, len: usize| {
        let mut bytes = vec![0xA5u8; len];
        bytes[..word].copy_from_slice(&size.to_ne_bytes());
        bytes.into_boxed_slice()
    };
    // SAFETY: `bytes` holds at least a `T`'s bytes, which the door wrote.
    let read = |bytes: &[u8]| unsafe { bytes.as_ptr().cast::<T>().read_unaligned() };
    let size_of_written = |bytes: &[u8]| {
        let mut held = [0u8; size_of::<usize>()];
        held.copy_from_slice(&bytes[..word]);
        usize::from_ne_bytes(held)
    };
    let mut whole = program(own, own);
    door(whole.as_mut_ptr().cast());
    assert_eq!(size_of_written(&whole), own, "the size is kept");
    let mut expected = read(&whole);
    assert!(
        same(&expected, defaults),
        "this build's struct has every field written"
    );
    let mut longer = program(own + 16, own + 16);
    door(longer.as_mut_ptr().cast());
    assert_eq!(size_of_written(&longer), own + 16, "the size is kept");
    // SAFETY: `expected` is a live `T`; its first field is `struct_size`.
    unsafe {
        ptr::addr_of_mut!(expected)
            .cast::<usize>()
            .write_unaligned(own + 16)
    };
    assert!(same(&read(&longer), &expected), "the fields are written");
    assert!(
        longer[own..].iter().all(|byte| *byte == 0xA5),
        "the program's bytes are its own"
    );
    for short in [T::BASE - 1, 0] {
        let mut held = program(short, own);
        door(held.as_mut_ptr().cast());
        assert!(
            held[word..].iter().all(|byte| *byte == 0xA5),
            "{short}: nothing written"
        );
        assert_eq!(size_of_written(&held), short);
    }
    door(ptr::null_mut());
}
