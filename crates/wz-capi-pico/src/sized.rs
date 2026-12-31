// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The structs a door writes into the program's memory, each sized by the program.
//!
//! Such a struct starts with `struct_size`, a `size_t` the program sets to the size of the struct
//! it was compiled with. A field is added at the end of its struct; a program compiled before it
//! hands a shorter struct, whose bytes past its size are not the library's to write. So a door
//! writes no further than `struct_size`, sets it to the bytes it wrote, and refuses a struct
//! shorter than the fields every program of it has ([`SizedOut::BASE`]) with `Z_EINVAL`, writing
//! nothing.

use core::mem::{size_of, MaybeUninit};
use core::ptr;

use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL};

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
    /// The program's struct at `at`: `Z_ERR_NULL` for a null `at`, `Z_EINVAL` for a
    /// `struct_size` under [`SizedOut::BASE`]; nothing is written either way.
    ///
    /// # Safety
    /// `at` is null or points at a struct whose first field is `struct_size`, with that many bytes
    /// writable for as long as the [`Out`] is used. No alignment is assumed.
    pub(crate) unsafe fn of(at: *mut T) -> Result<Self, ZResult> {
        if at.is_null() {
            return Err(Z_ERR_NULL);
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

    /// The program's struct where it is this build's whole, writable as one: for a door asked so often
    /// that the short struct's way is worth leaving to another body. `None` for a null one or one of any
    /// other size, which [`Self::of`] reads.
    ///
    /// # Safety
    /// As [`Self::of`]'s.
    // Its caller reads an encoding's parts; not gated by that feature, as `Self::room` is not.
    #[allow(dead_code)]
    #[inline(always)]
    pub(crate) unsafe fn whole(at: *mut T) -> Option<*mut T> {
        // SAFETY: the caller's: `struct_size` is the first word of a struct that is not null.
        (!at.is_null() && unsafe { at.cast::<usize>().read_unaligned() } == size_of::<T>())
            .then_some(at)
    }

    /// The bytes the door writes, at most this build's struct: what a door that says which fields
    /// it wrote says it by.
    // Its one caller is the publisher's settings. The doors' library compiles this file too and
    // has no feature of that name, so the method is not gated by it.
    #[allow(dead_code)]
    pub(crate) fn room(&self) -> usize {
        self.room
    }

    /// [`Self::put`] of what `make` makes, written field by field where the program's struct is this
    /// build's: for a door asked so often that the copy of the struct is worth taking out.
    // Its callers count a session's links and read a token's state; not gated by their features,
    // as `Self::room` is not.
    #[allow(dead_code)]
    #[inline(always)]
    pub(crate) fn put_in_line(&self, make: impl Fn() -> T) {
        if self.room == size_of::<T>() {
            // SAFETY: as in `Self::put`: `room`, a whole `T` here, is writable at `at`, which is
            // written as unaligned as it may be.
            unsafe {
                self.at.write_unaligned(make());
                self.at.cast::<usize>().write_unaligned(size_of::<T>());
            }
        } else {
            // Made here and not before: a value the copy's call is handed lies in memory whole.
            self.put(&make());
        }
    }

    /// Write `value` as far as the program's struct holds, `struct_size` set to the bytes written.
    pub(crate) fn put(&self, value: &T) {
        // A program compiled with this build's struct has it written where it lies, field by field; one
        // that hands a shorter struct is copied the part it has, from a whole one.
        let mut whole = MaybeUninit::<T>::uninit();
        let is_short = self.room < size_of::<T>();
        let to = if is_short {
            whole.as_mut_ptr()
        } else {
            self.at
        };
        // SAFETY: `Self::of`'s caller promised `struct_size` writable bytes at `at`, and `room` is
        // at most that and at most `T`'s size: `at` is written whole where `room` is the whole struct,
        // and else for `room` bytes alone. The program's struct may lie at any address.
        unsafe {
            to.write_unaligned(*value);
            if is_short {
                ptr::copy_nonoverlapping(to.cast::<u8>(), self.at.cast::<u8>(), self.room);
            }
            self.at.cast::<usize>().write_unaligned(self.room);
        }
    }
}

/// What `sized_out!` checks of each struct: one a program built at the base hands, in memory exactly
/// that long, is written as far as it goes, and one a byte shorter is refused untouched.
#[cfg(test)]
pub(crate) fn a_struct_of_the_base_is_taken<T: SizedOut>() {
    let mut held = vec![0u8; T::BASE].into_boxed_slice();
    held[..size_of::<usize>()].copy_from_slice(&T::BASE.to_ne_bytes());
    // SAFETY: `held` is `struct_size` bytes, its first word that size.
    let out = unsafe { Out::of(held.as_mut_ptr().cast::<T>()) };
    assert_eq!(out.map(|out| out.room), Ok(T::BASE));
    a_short_struct_is_refused_untouched::<T, _>(
        |at| {
            // SAFETY: `at` is a live struct of this build's size.
            unsafe { Out::of(at) }.map_or_else(|code| code, |_| 0)
        },
        Z_EINVAL,
    );
}

/// The check every door of a sized struct has: one handed a `struct_size` a byte short of the
/// base answers `refused` (`Z_EINVAL` from a door that answers a code) and changes no byte of the
/// struct, `struct_size` among them.
#[cfg(test)]
pub(crate) fn a_short_struct_is_refused_untouched<T: SizedOut, R: PartialEq + core::fmt::Debug>(
    door: impl FnOnce(*mut T) -> R,
    refused: R,
) {
    let mut held = core::mem::MaybeUninit::<T>::uninit();
    let at = held.as_mut_ptr();
    // SAFETY: `held` is this function's, `size_of::<T>()` bytes; its first word is `struct_size`.
    unsafe {
        ptr::write_bytes(at.cast::<u8>(), 0xA5, size_of::<T>());
        at.cast::<usize>().write_unaligned(T::BASE - 1);
    }
    assert_eq!(door(at), refused);
    // SAFETY: as above; every byte was written before the door ran.
    let (size, rest) = unsafe {
        (
            at.cast::<usize>().read_unaligned(),
            core::slice::from_raw_parts(
                at.cast::<u8>().add(size_of::<usize>()),
                size_of::<T>() - size_of::<usize>(),
            ),
        )
    };
    assert_eq!(size, T::BASE - 1, "a refused struct keeps its size");
    assert!(
        rest.iter().all(|byte| *byte == 0xA5),
        "a refused struct is left as it was"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A struct as it is after a field was added past its base.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Grown {
        struct_size: usize,
        first: u64,
        added: u64,
    }

    // SAFETY: `#[repr(C)]`, `struct_size` first.
    unsafe impl SizedOut for Grown {
        const BASE: usize = core::mem::offset_of!(Grown, added);
    }

    const VALUE: Grown = Grown {
        struct_size: 0,
        first: 7,
        added: 9,
    };

    /// The two writes of a struct, which differ in how they copy alone.
    const WRITES: [fn(&Out<Grown>, &Grown); 2] =
        [Out::put, |out, value| out.put_in_line(|| *value)];

    /// A program compiled before `added` has its `first` written and not a byte past its size,
    /// and is told the bytes written. Turned red by a write of the whole of this build's struct.
    #[test]
    fn an_older_struct_has_only_its_own_fields_written() {
        for write in WRITES {
            let mut held = Grown {
                struct_size: Grown::BASE,
                first: 0,
                added: 0xA5A5,
            };
            // SAFETY: `held` is a live struct of more bytes than its `struct_size`.
            let out = unsafe { Out::of(&mut held) }.expect("a struct of the base is written");
            write(&out, &VALUE);
            assert_eq!(
                held,
                Grown {
                    struct_size: Grown::BASE,
                    first: 7,
                    added: 0xA5A5,
                }
            );
        }
    }

    /// A struct of this build's size, or a later build's larger one, has every field this build
    /// has written, and `struct_size` says how many bytes that was.
    #[test]
    fn a_struct_of_this_size_or_larger_has_every_field_written() {
        #[repr(C)]
        struct Later {
            grown: Grown,
            later: u64,
        }
        for write in WRITES {
            let mut held = Later {
                grown: Grown {
                    struct_size: size_of::<Later>(),
                    first: 0,
                    added: 0,
                },
                later: 0xA5A5,
            };
            // SAFETY: `held` holds `struct_size` bytes from its first field on.
            let out = unsafe { Out::of(ptr::addr_of_mut!(held).cast::<Grown>()) }.expect("written");
            write(&out, &VALUE);
            assert_eq!(held.grown.struct_size, size_of::<Grown>());
            assert_eq!(
                held.grown,
                Grown {
                    struct_size: size_of::<Grown>(),
                    ..VALUE
                }
            );
            assert_eq!(
                held.later, 0xA5A5,
                "past this build's struct is the program's"
            );
        }
    }

    /// A struct is handed to be written whole only where it is this build's size to the byte. Turned red
    /// by a longer or a shorter one taken for it, or a null one read.
    #[test]
    fn a_whole_struct_is_one_of_this_builds_size() {
        let mut held = VALUE;
        for (size, is_whole) in [
            (size_of::<Grown>(), true),
            (size_of::<Grown>() + 1, false),
            (Grown::BASE, false),
            (0, false),
        ] {
            held.struct_size = size;
            let at: *mut Grown = &mut held;
            // SAFETY: a live struct, read for its size alone.
            assert_eq!(unsafe { Out::whole(at) }, is_whole.then_some(at), "{size}");
        }
        // SAFETY: a null one is asked nothing.
        assert_eq!(unsafe { Out::<Grown>::whole(ptr::null_mut()) }, None);
    }

    /// A struct short of the base, by a byte or entirely, is refused untouched; a null one is
    /// refused as null. Turned red by a door that writes before it reads the size.
    #[test]
    fn a_struct_short_of_the_base_is_refused() {
        a_struct_of_the_base_is_taken::<Grown>();
        let mut empty = Grown {
            struct_size: 0,
            first: 1,
            added: 2,
        };
        // SAFETY: as above.
        assert_eq!(unsafe { Out::of(&mut empty) }.err(), Some(Z_EINVAL));
        assert_eq!((empty.first, empty.added), (1, 2));
        // SAFETY: a null pointer is the case under test.
        assert_eq!(
            unsafe { Out::<Grown>::of(ptr::null_mut()) }.err(),
            Some(Z_ERR_NULL)
        );
    }
}
