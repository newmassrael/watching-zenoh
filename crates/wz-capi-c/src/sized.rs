// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The structs of this library's own doors that the program sizes: read from its memory
//! ([`read_in`]) and written into it ([`Out`]), the rule the pico ABI's `zext_*` structs hold
//! too, in this ABI's codes.
//!
//! Such a struct starts with `struct_size`, a `size_t` the program sets to the size of the struct
//! it was compiled with. A field is added at the end of its struct; a program compiled before it
//! hands a shorter struct, whose bytes past its size are not the library's to read or write. So a
//! door reads no further than `struct_size`, a field past it read as zero, which each such struct
//! makes its field's absent value; and writes no further than it, setting it to the bytes it
//! wrote. A struct shorter than the fields every program of it has (its base) is refused with
//! `Z_EINVAL`, and one read longer than this build's whose bytes past it are not all zero with
//! `WZ_CAPI_C_E_UNSUPPORTED`: a program that sets a field expects it to act, and this library does
//! not have it.

use core::mem::size_of;
use core::ptr;

#[cfg(any(
    feature = "app-transport",
    feature = "transfer-endpoint",
    all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
))]
use crate::result::WZ_CAPI_C_E_UNSUPPORTED;
use crate::result::{ZResult, Z_EINVAL, Z_ENULL};

/// A struct a door reads from memory the program sized.
///
/// # Safety
/// The implementor is `#[repr(C)]`, its first field is `struct_size: usize`, and a value of all
/// zero bytes is a valid one, each field's absent value.
#[cfg(any(
    feature = "app-transport",
    feature = "transfer-endpoint",
    all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
))]
pub(crate) unsafe trait SizedIn: Sized {
    /// The bytes of the fields every program of this struct has; a field added later lies past
    /// them. At least `struct_size` itself: `sized_in!` reads it from the table.
    const BASE: usize;
}

/// State that a door reads the struct named from memory the program sized, by the base its row of
/// `crate::struct_bases` holds, with the check that a program of that base is read. The check has
/// the struct's name, or the one after `as` where the module writes the struct too.
#[cfg(any(
    feature = "app-transport",
    feature = "transfer-endpoint",
    all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
))]
#[allow(unused_macros)]
macro_rules! sized_in {
    (unsafe $name:ident) => {
        $crate::sized::sized_in!(unsafe $name as $name);
    };
    (unsafe $name:ident as $check:ident) => {
        // SAFETY: the invocation's, which spells `unsafe`.
        unsafe impl $crate::sized::SizedIn for $name {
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
            $crate::sized::a_struct_of_the_base_is_read::<$name>();
        }
    };
}
#[cfg(any(
    feature = "app-transport",
    feature = "transfer-endpoint",
    all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
))]
#[allow(unused_imports)]
pub(crate) use sized_in;

/// The program's struct at `at`, read no further than its `struct_size` into a struct of this
/// build's layout whose fields past it are zero: `Z_ENULL` for a null `at`, `Z_EINVAL` for a
/// `struct_size` under [`SizedIn::BASE`], `WZ_CAPI_C_E_UNSUPPORTED` for one past this build's
/// struct whose bytes past it are not all zero.
///
/// # Safety
/// `at` is null or points at a struct whose first field is `struct_size`, with that many bytes
/// readable. No alignment is assumed.
#[cfg(any(
    feature = "app-transport",
    feature = "transfer-endpoint",
    all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
))]
pub(crate) unsafe fn read_in<T: SizedIn>(at: *const T) -> Result<T, ZResult> {
    const { assert!(T::BASE >= size_of::<usize>() && T::BASE <= size_of::<T>()) };
    if at.is_null() {
        return Err(Z_ENULL);
    }
    // SAFETY: the caller's: `struct_size` is the first word, read alone since the struct may be
    // shorter than this build's.
    let declared = unsafe { at.cast::<usize>().read_unaligned() };
    if declared < T::BASE {
        return Err(Z_EINVAL);
    }
    let own = size_of::<T>();
    if let Some(past) = declared.checked_sub(own).filter(|past| *past > 0) {
        // SAFETY: the caller promised `declared` readable bytes, and `own + past` is `declared`.
        let tail = unsafe { core::slice::from_raw_parts(at.cast::<u8>().add(own), past) };
        if tail.iter().any(|byte| *byte != 0) {
            return Err(WZ_CAPI_C_E_UNSUPPORTED);
        }
    }
    let mut value = core::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: `declared.min(own)` bytes are readable at `at` (the caller's) and writable in
    // `value`; all-zero bytes are a valid `T` and the bytes copied over them are those of a `T`
    // the program laid out, its first word the size it declared.
    unsafe {
        ptr::copy_nonoverlapping(
            at.cast::<u8>(),
            value.as_mut_ptr().cast::<u8>(),
            declared.min(own),
        );
        Ok(value.assume_init())
    }
}

/// A struct a door writes into memory the program sized.
///
/// # Safety
/// The implementor is `#[repr(C)]` and its first field is `struct_size: usize`.
#[cfg(any(feature = "session-step", feature = "transfer-endpoint"))]
pub(crate) unsafe trait SizedOut: Copy {
    /// The bytes of the fields every program of this struct has: its size when it took
    /// `struct_size`, or as far as its row says. A field added later lies past them, and leaves
    /// this as it is: `sized_out!` reads it from the table.
    const BASE: usize;
}

/// State that a door writes the struct named into memory the program sized, by the base its row of
/// `crate::struct_bases` holds, with the check that a program of that base is written. The check
/// has the struct's name, or the one after `as` where the module reads the struct too.
#[cfg(any(feature = "session-step", feature = "transfer-endpoint"))]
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
#[cfg(any(feature = "session-step", feature = "transfer-endpoint"))]
#[allow(unused_imports)]
pub(crate) use sized_out;

/// The program's struct a door writes, its `struct_size` read and found long enough.
#[cfg(any(feature = "session-step", feature = "transfer-endpoint"))]
pub(crate) struct Out<T> {
    at: *mut T,
    /// The bytes the door writes: the program's `struct_size`, at most this build's struct.
    room: usize,
}

#[cfg(any(feature = "session-step", feature = "transfer-endpoint"))]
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

/// What `sized_in!` checks of each struct: all-zero bytes of the base, in memory exactly that long,
/// are read, and a struct a byte shorter is refused.
#[cfg(test)]
#[cfg(any(
    feature = "app-transport",
    feature = "transfer-endpoint",
    all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
))]
pub(crate) fn a_struct_of_the_base_is_read<T: SizedIn>() {
    let mut held = vec![0u8; T::BASE].into_boxed_slice();
    for (size, taken) in [(T::BASE, Ok(())), (T::BASE - 1, Err(Z_EINVAL))] {
        held[..size_of::<usize>()].copy_from_slice(&size.to_ne_bytes());
        // SAFETY: `held` is no shorter than `struct_size`, its first word.
        let read = unsafe { read_in(held.as_ptr().cast::<T>()) };
        assert_eq!(read.map(|_| ()), taken, "a struct_size of {size}");
    }
}

/// What `sized_out!` checks of each struct: one a program built at the base hands, in memory exactly
/// that long, is written as far as it goes, and one a byte shorter is refused.
#[cfg(test)]
#[cfg(any(feature = "session-step", feature = "transfer-endpoint"))]
pub(crate) fn a_struct_of_the_base_is_taken<T: SizedOut>() {
    let mut held = vec![0u8; T::BASE].into_boxed_slice();
    for (size, taken) in [(T::BASE, Ok(T::BASE)), (T::BASE - 1, Err(Z_EINVAL))] {
        held[..size_of::<usize>()].copy_from_slice(&size.to_ne_bytes());
        // SAFETY: `held` is no shorter than `struct_size`, its first word.
        let out = unsafe { Out::of(held.as_mut_ptr().cast::<T>()) };
        assert_eq!(out.map(|out| out.room), taken, "a struct_size of {size}");
    }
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

    /// Its base: the struct before `added`.
    const BASE: usize = core::mem::offset_of!(Grown, added);

    // SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a `Grown`.
    #[cfg(any(
        feature = "app-transport",
        feature = "transfer-endpoint",
        all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
    ))]
    unsafe impl SizedIn for Grown {
        const BASE: usize = BASE;
    }

    // SAFETY: `#[repr(C)]`, `struct_size` first.
    #[cfg(any(feature = "session-step", feature = "transfer-endpoint"))]
    unsafe impl SizedOut for Grown {
        const BASE: usize = BASE;
    }

    /// The bytes of a `Grown` with `struct_size` `size`, padded or cut to `len` bytes, its tail
    /// past this build's struct `tail`.
    #[cfg(any(
        feature = "app-transport",
        feature = "transfer-endpoint",
        all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
    ))]
    fn bytes_of(size: usize, len: usize, tail: u8) -> Vec<u8> {
        let mut bytes = vec![tail; len.max(size_of::<Grown>())];
        bytes[..size_of::<usize>()].copy_from_slice(&size.to_ne_bytes());
        bytes[size_of::<usize>()..16].copy_from_slice(&7u64.to_ne_bytes());
        bytes[16..24].copy_from_slice(&9u64.to_ne_bytes());
        bytes.truncate(len);
        bytes
    }

    /// A struct of the base, in a buffer exactly that long, is read with the field past it zero;
    /// this build's struct is read whole, and a longer one with a zero tail too. Turned red by a
    /// read of this build's struct whatever the program's size, which reads past the shorter
    /// buffer, or by a tail left unchecked.
    #[cfg(any(
        feature = "app-transport",
        feature = "transfer-endpoint",
        all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
    ))]
    #[test]
    fn a_struct_is_read_no_further_than_its_size() {
        let read = |bytes: &[u8]| {
            // SAFETY: each buffer holds its `struct_size` bytes.
            unsafe { read_in(bytes.as_ptr().cast::<Grown>()) }
        };
        let whole = size_of::<Grown>();
        assert_eq!(
            read(&bytes_of(whole, whole, 0)),
            Ok(Grown {
                struct_size: whole,
                first: 7,
                added: 9
            })
        );
        assert_eq!(
            read(&bytes_of(BASE, BASE, 0)),
            Ok(Grown {
                struct_size: BASE,
                first: 7,
                added: 0
            })
        );
        assert!(
            read(&bytes_of(whole + 8, whole + 8, 0)).is_ok(),
            "a zero tail is taken"
        );
        assert_eq!(
            read(&bytes_of(whole + 8, whole + 8, 1)),
            Err(WZ_CAPI_C_E_UNSUPPORTED)
        );
        a_struct_of_the_base_is_read::<Grown>();
        assert_eq!(read(&bytes_of(BASE - 1, whole, 0)), Err(Z_EINVAL));
        assert_eq!(read(&bytes_of(0, whole, 0)), Err(Z_EINVAL));
        // SAFETY: a null pointer is the case under test.
        assert_eq!(unsafe { read_in::<Grown>(ptr::null()) }, Err(Z_ENULL));
    }

    /// A program compiled before `added` has its `first` written and not a byte past its size,
    /// and is told the bytes written; one short of the base is refused untouched. Turned red by a
    /// write of the whole of this build's struct, or a write before the size is read.
    #[cfg(any(feature = "session-step", feature = "transfer-endpoint"))]
    #[test]
    fn an_older_struct_has_only_its_own_fields_written() {
        let value = Grown {
            struct_size: 0,
            first: 7,
            added: 9,
        };
        let mut held = Grown {
            struct_size: BASE,
            first: 0,
            added: 0xA5A5,
        };
        // SAFETY: `held` is a live struct of more bytes than its `struct_size`.
        let out = unsafe { Out::of(&mut held) }.expect("a struct of the base is written");
        out.put(&value);
        assert_eq!(
            held,
            Grown {
                struct_size: BASE,
                first: 7,
                added: 0xA5A5
            }
        );
        a_struct_of_the_base_is_taken::<Grown>();
        let mut short = Grown {
            struct_size: BASE - 1,
            first: 1,
            added: 2,
        };
        // SAFETY: as above.
        assert_eq!(unsafe { Out::of(&mut short) }.err(), Some(Z_EINVAL));
        assert_eq!(
            short,
            Grown {
                struct_size: BASE - 1,
                first: 1,
                added: 2
            }
        );
        // SAFETY: a null pointer is the case under test.
        assert_eq!(
            unsafe { Out::<Grown>::of(ptr::null_mut()) }.err(),
            Some(Z_ENULL)
        );
    }
}
