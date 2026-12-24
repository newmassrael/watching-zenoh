// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The options structs of the doors, each sized by the program (`crate::sized_in`): the row of the
//! defaults a `*_default` door writes into one ([`Laid::sized`]). A door reads one with
//! `crate::sized_in::read_in`.
//!
//! A `*_default` door writes the library's defaults no further than the program's `struct_size`
//! and this build's struct (`crate::option_defaults::write_defaults`); it leaves `struct_size` as
//! the program set it, and the program's bytes past this build's struct as they were: a program
//! zeroes its struct before it asks for the defaults, so a door handed the struct reads a field
//! this library does not have as unset, and refuses it when the program has set it. A struct
//! shorter than its base is written nothing, and the door it is then handed to refuses it.

#[cfg(test)]
use core::mem::size_of;
#[cfg(test)]
use core::ptr;

#[cfg(test)]
use crate::option_defaults::Defaults;
use crate::option_defaults::{length, Laid};
use crate::sized_in::SizedIn;

impl<const N: usize> Laid<N> {
    /// The defaults of `T`, a struct the program sizes: `image`, and zero past it, no further than
    /// the `struct_size` the program declares and nothing below `T::BASE`.
    pub(crate) const fn sized<T: SizedIn>(image: [u8; N]) -> Self {
        assert!(T::BASE > 0, "a struct the program sizes holds its size");
        Self {
            base: length(T::BASE),
            ..Self::of::<T>(image)
        }
    }
}

/// The checks every `*_default` door is held to: it writes by its own `row`; a struct of this
/// build's size has every field written to `defaults` (`same` compares the fields, padding being
/// no field); a longer one has those fields written, its `struct_size` kept and its bytes past
/// this build's struct left as the program set them; one a byte under the base, and 0, are written
/// nothing; a null one is let be.
#[cfg(test)]
pub(crate) fn the_default_writes_no_further_than_its_size<T: SizedIn>(
    row: Defaults,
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
    assert_eq!(
        crate::option_defaults::rows::last(),
        Some(row),
        "the door writes by its own row"
    );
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
