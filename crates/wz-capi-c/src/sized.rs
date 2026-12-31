// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The structs of this library's own doors a door writes into the program's memory, each sized by
//! the program: the rule the pico ABI's `zext_*` structs hold too, in this ABI's codes, and the
//! writing side of `crate::sized_in`'s.
//!
//! Such a struct starts with `struct_size`, a `size_t` the program sets to the size of the struct
//! it was compiled with. A field is added at the end of its struct; a program compiled before it
//! hands a shorter struct, whose bytes past its size are not the library's to write. So a door
//! writes no further than `struct_size`, sets it to the bytes it wrote, and refuses a struct
//! shorter than the fields every program of it has ([`SizedOut::BASE`]) with `Z_EINVAL`, writing
//! nothing.

use core::mem::size_of;
use core::ptr;

use crate::result::{ZResult, Z_EINVAL, Z_ENULL};

/// A struct a door writes into memory the program sized.
///
/// # Safety
/// The implementor is `#[repr(C)]` and its first field is `struct_size: usize`.
pub(crate) unsafe trait SizedOut: Copy {
    /// The bytes of the fields every program of this struct has: its size when it took
    /// `struct_size`, or as far as its row says. A field added later lies past them, and leaves
    /// this as it is: `sized_out!` reads it from the table.
    const BASE: usize;
}

/// State that a door writes the struct named into memory the program sized, by the base its row of
/// `crate::struct_bases` holds, with the check that a program of that base is written. The check
/// has the struct's name, or the one after `as` where the module reads the struct too.
#[allow(unused_macros)]
macro_rules! sized_out {
    (unsafe $name:ident) => {
        $crate::sized::sized_out!(unsafe $name as $name);
    };
    (unsafe $name:ident as $check:ident) => {
        // SAFETY: the invocation's, which spells `unsafe`.
        unsafe impl $crate::sized::SizedOut for $name {
            const BASE: usize = $crate::struct_bases::$name;
        }
        const _: () = assert!(
            core::mem::offset_of!($name, struct_size) == 0
                && $crate::struct_bases::$name >= core::mem::size_of::<usize>()
                && $crate::struct_bases::$name <= core::mem::size_of::<$name>()
        );
        #[cfg(test)]
        #[test]
        fn $check() {
            $crate::sized::a_struct_of_the_base_is_taken::<$name>();
        }
    };
}
#[allow(unused_imports)]
pub(crate) use sized_out;

/// The program's struct a door writes, its `struct_size` read and found long enough.
pub(crate) struct Out<T> {
    at: *mut T,
    /// The bytes the door writes: the program's `struct_size`, at most this build's struct.
    room: usize,
}

impl<T: SizedOut> Out<T> {
    /// The program's struct at `at`: `Z_ENULL` for a null `at`, `Z_EINVAL` for a `struct_size`
    /// under [`SizedOut::BASE`]; nothing is written either way.
    ///
    /// # Safety
    /// `at` is null or points at a struct whose first field is `struct_size`, with that many bytes
    /// writable for as long as the [`Out`] is used. No alignment is assumed.
    pub(crate) unsafe fn of(at: *mut T) -> Result<Self, ZResult> {
        if at.is_null() {
            return Err(Z_ENULL);
        }
        // SAFETY: the caller's: `struct_size` is the first word, read alone since the struct may
        // be shorter than this build's.
        let declared = unsafe { at.cast::<usize>().read_unaligned() };
        if declared < T::BASE {
            return Err(Z_EINVAL);
        }
        Ok(Self {
            at,
            room: declared.min(size_of::<T>()),
        })
    }

    /// Write `value` as far as the program's struct holds, `struct_size` set to the bytes written.
    pub(crate) fn put(&self, value: &T) {
        // SAFETY: `Self::of`'s caller promised `struct_size` writable bytes at `at`, and `room` is
        // at most that and at most `T`'s size; the copy is of bytes, which need no alignment.
        unsafe {
            ptr::copy_nonoverlapping(
                ptr::from_ref(value).cast::<u8>(),
                self.at.cast::<u8>(),
                self.room,
            );
            self.at.cast::<usize>().write_unaligned(self.room);
        }
    }
}

/// What `sized_out!` checks of each struct: one a program built at the base hands, in memory exactly
/// that long, is written as far as it goes, and one a byte shorter is refused.
#[cfg(test)]
pub(crate) fn a_struct_of_the_base_is_taken<T: SizedOut>() {
    let mut held = vec![0u8; T::BASE].into_boxed_slice();
    for (size, taken) in [(T::BASE, Ok(T::BASE)), (T::BASE - 1, Err(Z_EINVAL))] {
        held[..size_of::<usize>()].copy_from_slice(&size.to_ne_bytes());
        // SAFETY: `held` is no shorter than `struct_size`, its first word.
        let out = unsafe { Out::of(held.as_mut_ptr().cast::<T>()) };
        assert_eq!(out.map(|out| out.room), taken, "a struct_size of {size}");
    }
}

/// The checks every door that writes a sized struct is held to: this build's struct is answered
/// `taken` and said written whole; one longer has its bytes past this build's left as they were,
/// and is told the bytes written; one a byte under the base, and one of no size, answer
/// `Z_EINVAL` with nothing written.
#[cfg(test)]
pub(crate) fn the_size_rule_holds<T: SizedOut>(
    taken: ZResult,
    mut door: impl FnMut(*mut T) -> ZResult,
) {
    let own = size_of::<T>();
    let word = size_of::<usize>();
    let mut answered = |declared: usize| {
        let mut held = vec![0xA5u8; own + 16];
        held[..word].copy_from_slice(&declared.to_ne_bytes());
        let code = door(held.as_mut_ptr().cast());
        let mut size = [0u8; size_of::<usize>()];
        size.copy_from_slice(&held[..word]);
        (code, usize::from_ne_bytes(size), held)
    };
    for declared in [own, own + 16] {
        let (code, written, held) = answered(declared);
        assert_eq!((code, written), (taken, own), "{declared} bytes");
        assert!(
            held[own..].iter().all(|byte| *byte == 0xA5),
            "the bytes past this build's struct are the program's"
        );
    }
    for short in [T::BASE - 1, 0] {
        let (code, declared, held) = answered(short);
        assert_eq!((code, declared), (Z_EINVAL, short), "{short} bytes");
        assert!(
            held[word..].iter().all(|byte| *byte == 0xA5),
            "{short} bytes: nothing is written"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_OK;

    /// A struct as it is after a field was added past its base.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Grown {
        struct_size: usize,
        reserved_size: [u8; 8 - size_of::<usize>()],
        first: u64,
        added: u64,
    }

    // SAFETY: `#[repr(C)]`, `struct_size` first.
    unsafe impl SizedOut for Grown {
        const BASE: usize = 16;
    }

    fn grown(struct_size: usize, first: u64, added: u64) -> Grown {
        Grown {
            struct_size,
            reserved_size: [0; 8 - size_of::<usize>()],
            first,
            added,
        }
    }

    /// A program compiled before `added` has its `first` written and not a byte past its size,
    /// and is told the bytes written. Turned red by a write of the whole of this build's struct.
    #[test]
    fn an_older_struct_has_only_its_own_fields_written() {
        let mut held = grown(16, 0, 0xA5A5);
        // SAFETY: `held` is a live struct of more bytes than its `struct_size`.
        let out = unsafe { Out::of(&mut held) }.expect("a struct of the base is written");
        out.put(&grown(0, 7, 9));
        assert_eq!(held, grown(16, 7, 0xA5A5));
        // SAFETY: a null pointer is the case under test.
        assert_eq!(
            unsafe { Out::<Grown>::of(ptr::null_mut()) }.err(),
            Some(Z_ENULL)
        );
    }

    /// The rule itself, on a struct with a field past its base. Turned red by a write before the
    /// size is read, or one past this build's struct.
    #[test]
    fn a_short_struct_is_refused_and_a_long_one_keeps_its_tail() {
        the_size_rule_holds(Z_OK, |at| {
            // SAFETY: the rule hands a buffer longer than every size it declares.
            match unsafe { Out::of(at) } {
                Ok(out) => {
                    out.put(&grown(0, 7, 9));
                    Z_OK
                }
                Err(code) => code,
            }
        });
    }
}
