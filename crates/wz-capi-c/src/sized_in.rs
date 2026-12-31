// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The structs of this library's own doors a door reads from the program's memory, each sized by
//! the program: the rule the pico ABI's `zext_*` structs hold too, in this ABI's codes, and the
//! reading side of `crate::sized`'s.
//!
//! Such a struct starts with `struct_size`, a `size_t` the program sets to the size of the struct
//! it was compiled with. A field is added at the end of its struct; a program compiled before it
//! hands a shorter struct, whose bytes past its size are not the library's to read. So a door reads
//! no further than `struct_size` ([`read_in`]), a field past it read as zero, which each such
//! struct makes its field's absent value; it refuses a struct shorter than the fields every program
//! of it has ([`SizedIn::BASE`]) with `Z_EINVAL`, and one longer than this build's whose bytes past
//! it are not all zero with `WZ_CAPI_C_E_UNSUPPORTED`: a program that sets a field expects it to
//! act, and this library does not have it. A reserved byte the program set is refused the same way
//! ([`none_set`]), since a later revision may name a field there.

use core::mem::size_of;
use core::ptr;

use crate::result::{ZResult, WZ_CAPI_C_E_UNSUPPORTED, Z_EINVAL, Z_ENULL, Z_OK};

/// A struct a door reads from memory the program sized.
///
/// # Safety
/// The implementor is `#[repr(C)]`, its first field is `struct_size: usize`, and a value of all
/// zero bytes is a valid one, each field's absent value.
pub(crate) unsafe trait SizedIn: Sized {
    /// The bytes of the fields every program of this struct has; a field added later lies past
    /// them. At least `struct_size` itself: `sized_in!` reads it from the table.
    const BASE: usize;
    /// The members a program leaves zero, as `sized_in!` names them.
    #[cfg(test)]
    const RESERVED: &'static [Reserved];
}

/// A member of a struct that a program leaves zero, since a later revision may name a field there.
#[cfg(test)]
pub(crate) struct Reserved {
    pub(crate) name: &'static str,
    pub(crate) at: usize,
    pub(crate) len: usize,
}

/// The bytes of the member `_member` reads: none on a target where a word fills its place.
#[cfg(test)]
pub(crate) const fn len_of<T, F>(_member: fn(&T) -> &F) -> usize {
    size_of::<F>()
}

/// State that a door reads the struct named from memory the program sized, by the base its row of
/// `crate::struct_bases` holds, with the check that a program of that base is read. The check has
/// the struct's name, or the one after `as` where the module writes the struct too. `reserved` names
/// each member of the struct a program leaves zero, those of a struct it holds included, each with
/// the condition the struct has it under: the doors'
/// own check ([`the_size_rule_holds`]) sets each byte of them in turn, and
/// `scripts/lib/abi_register.py` holds the list to the struct's.
#[allow(unused_macros)]
macro_rules! sized_in {
    (unsafe $name:ident $(, reserved: [$($listed:tt)*])?) => {
        $crate::sized_in::sized_in!(unsafe $name as $name $(, reserved: [$($listed)*])?);
    };
    (unsafe $name:ident as $check:ident $(, reserved: [
        $($(#[$when:meta])* $($part:ident).+),+ $(,)?
    ])?) => {
        // SAFETY: the invocation's, which spells `unsafe`.
        unsafe impl $crate::sized_in::SizedIn for $name {
            const BASE: usize = $crate::struct_bases::$name;
            #[cfg(test)]
            const RESERVED: &'static [$crate::sized_in::Reserved] = &[$($(
                $(#[$when])*
                $crate::sized_in::Reserved {
                    name: stringify!($($part).+),
                    at: core::mem::offset_of!($name, $($part).+),
                    len: $crate::sized_in::len_of(|this: &$name| &this.$($part).+),
                }
            ),+)?];
        }
        const _: () = assert!(
            core::mem::offset_of!($name, struct_size) == 0
                && $crate::struct_bases::$name >= core::mem::size_of::<usize>()
                && $crate::struct_bases::$name <= core::mem::size_of::<$name>()
        );
        #[cfg(test)]
        #[test]
        fn $check() {
            $crate::sized_in::a_struct_of_the_base_is_read::<$name>();
        }
    };
}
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
// A group's doors let go of what a refused struct holds, so they call `read_held` alone.
#[cfg(any(
    test,
    feature = "app-transport",
    feature = "transfer-endpoint",
    feature = "segment-sender",
    feature = "lifecycle-doors",
    feature = "switch-doors",
    feature = "rx-callback-offload",
    feature = "time-base",
    all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api"))
))]
pub(crate) unsafe fn read_in<T: SizedIn>(at: *const T) -> Result<T, ZResult> {
    // SAFETY: the caller's.
    match unsafe { read_held(at) }? {
        (value, Z_OK) => Ok(value),
        (_, refused) => Err(refused),
    }
}

/// [`read_in`], with what the struct holds of this build's beside the code a struct past it is
/// refused by (`Z_OK` for one taken): for a door that lets go of what the struct hands over
/// whether or not it takes the struct. A null or short struct holds nothing to let go of.
///
/// # Safety
/// As [`read_in`].
pub(crate) unsafe fn read_held<T: SizedIn>(at: *const T) -> Result<(T, ZResult), ZResult> {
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
    let past = declared.saturating_sub(own);
    let taken = if past == 0 {
        Z_OK
    } else {
        // SAFETY: the caller promised `declared` readable bytes, and `own + past` is `declared`.
        none_set(unsafe { core::slice::from_raw_parts(at.cast::<u8>().add(own), past) })
            .err()
            .unwrap_or(Z_OK)
    };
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
        Ok((value.assume_init(), taken))
    }
}

/// `WZ_CAPI_C_E_UNSUPPORTED` where a program set one of `bytes`, which name no field of this
/// build's.
pub(crate) fn none_set(bytes: &[u8]) -> Result<(), ZResult> {
    if bytes.iter().any(|byte| *byte != 0) {
        return Err(WZ_CAPI_C_E_UNSUPPORTED);
    }
    Ok(())
}

/// The checks every door that reads a sized struct is held to: `full`, this build's struct whole,
/// is answered `taken`, and so are its first [`SizedIn::BASE`] bytes in a buffer exactly that
/// long and a longer struct whose bytes past it are zero; a `struct_size` a byte under the base,
/// and 0, answer `Z_EINVAL`; a longer struct with a byte past it set answers
/// `WZ_CAPI_C_E_UNSUPPORTED`, and so does `full` with any one byte of [`SizedIn::RESERVED`] set.
/// `full`'s fields past the base are at zero, and `door` lets go of what it made.
#[cfg(test)]
pub(crate) fn the_size_rule_holds<T: SizedIn>(
    full: &T,
    taken: ZResult,
    mut door: impl FnMut(*const T) -> ZResult,
) {
    the_size_is_judged(full, taken, &mut door);
    let mut bytes = bytes_of(full);
    bytes[..size_of::<usize>()].copy_from_slice(&size_of::<T>().to_ne_bytes());
    for Reserved { name, at, len } in T::RESERVED {
        for byte in *at..at + len {
            let mut set = bytes.clone();
            set[byte] = 1;
            let set = set.into_boxed_slice();
            assert_eq!(
                door(set.as_ptr().cast()),
                WZ_CAPI_C_E_UNSUPPORTED,
                "{name} set at byte {byte} of {}",
                core::any::type_name::<T>()
            );
        }
    }
}

/// The bytes of `full`, in memory of their own.
#[cfg(test)]
fn bytes_of<T>(full: &T) -> Vec<u8> {
    let own = size_of::<T>();
    let mut bytes = vec![0u8; own];
    // SAFETY: `full` is `own` readable bytes; those of its padding are read as a copy of memory
    // reads them, into bytes that were zero.
    unsafe { ptr::copy_nonoverlapping(ptr::from_ref(full).cast::<u8>(), bytes.as_mut_ptr(), own) };
    bytes
}

/// [`the_size_rule_holds`] of the sizes alone, which the reading itself is held to: a reserved
/// member is read as any other, and refused by the door.
#[cfg(test)]
fn the_size_is_judged<T: SizedIn>(
    full: &T,
    taken: ZResult,
    door: &mut impl FnMut(*const T) -> ZResult,
) {
    let own = size_of::<T>();
    let word = size_of::<usize>();
    let bytes = bytes_of(full);
    let mut answered = |declared: usize, len: usize, last: u8| {
        let mut held = bytes.clone();
        held.resize(len, 0);
        held[..word].copy_from_slice(&declared.to_ne_bytes());
        if last != 0 {
            held[len - 1] = last;
        }
        let held = held.into_boxed_slice();
        door(held.as_ptr().cast())
    };
    assert_eq!(answered(own, own, 0), taken, "this build's struct");
    assert_eq!(answered(T::BASE, T::BASE, 0), taken, "a struct of the base");
    assert_eq!(answered(own + 8, own + 8, 0), taken, "a longer one");
    assert_eq!(
        answered(own + 8, own + 8, 1),
        WZ_CAPI_C_E_UNSUPPORTED,
        "a field this build does not have"
    );
    for short in [T::BASE - 1, 0] {
        assert_eq!(answered(short, own, 0), Z_EINVAL, "{short} bytes");
    }
}

/// What `sized_in!` checks of each struct: the rule over the reading itself, a struct of all zero
/// bytes at the base, at this build's size and past it.
#[cfg(test)]
pub(crate) fn a_struct_of_the_base_is_read<T: SizedIn>() {
    // SAFETY: all-zero bytes are a `T` (`SizedIn`).
    let full: T = unsafe { core::mem::zeroed() };
    the_size_is_judged(&full, Z_OK, &mut |at| {
        // SAFETY: the rule's buffers hold their `struct_size` bytes.
        unsafe { read_in(at) }.err().unwrap_or(Z_OK)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A struct as it is after a field was added past its base.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Grown {
        struct_size: usize,
        reserved_size: [u8; 8 - size_of::<usize>()],
        first: u64,
        added: u64,
    }

    // SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a `Grown`.
    unsafe impl SizedIn for Grown {
        const BASE: usize = 16;
        const RESERVED: &'static [Reserved] = &[Reserved {
            name: "reserved_size",
            at: size_of::<usize>(),
            len: len_of(|this: &Grown| &this.reserved_size),
        }];
    }

    fn grown(struct_size: usize, added: u64) -> Grown {
        Grown {
            struct_size,
            reserved_size: [0; 8 - size_of::<usize>()],
            first: 7,
            added,
        }
    }

    /// A struct of the base, in a buffer exactly that long, is read with the field past it zero;
    /// this build's struct is read whole. Turned red by a read of this build's struct whatever the
    /// program's size, which reads past the shorter buffer.
    #[test]
    fn a_struct_is_read_no_further_than_its_size() {
        let whole = grown(size_of::<Grown>(), 9);
        // SAFETY: a live struct of its `struct_size` bytes.
        assert_eq!(unsafe { read_in(&whole) }, Ok(whole));
        let mut base = [0u8; 16];
        base[..size_of::<usize>()].copy_from_slice(&16usize.to_ne_bytes());
        base[8..].copy_from_slice(&7u64.to_ne_bytes());
        // SAFETY: the buffer holds its `struct_size` bytes.
        assert_eq!(
            unsafe { read_in(base.as_ptr().cast::<Grown>()) },
            Ok(grown(16, 0))
        );
        // SAFETY: a null pointer is the case under test.
        assert_eq!(unsafe { read_in::<Grown>(ptr::null()) }, Err(Z_ENULL));
    }

    /// The rule itself, on a struct with a field past its base: a short struct and a set byte past
    /// this build's are refused, a zero one taken. Turned red by a tail left unchecked, or a base
    /// compared with this build's size.
    #[test]
    fn a_short_struct_and_a_field_this_build_lacks_are_refused() {
        the_size_rule_holds(&grown(0, 0), Z_OK, |at| {
            // SAFETY: the rule hands a buffer of its `struct_size` bytes, or a whole struct's.
            unsafe { read_in(at) }
                .and_then(|read| none_set(&read.reserved_size))
                .err()
                .unwrap_or(Z_OK)
        });
    }

    /// A struct refused for a byte past this build's is still handed over as far as this build
    /// knows it; one short of its base is not. Turned red by a refusal that loses what a door has
    /// to let go of.
    #[test]
    fn a_struct_refused_for_its_tail_still_says_what_it_holds() {
        let mut long = [0u8; size_of::<Grown>() + 1];
        long[..size_of::<usize>()].copy_from_slice(&(size_of::<Grown>() + 1).to_ne_bytes());
        long[8..16].copy_from_slice(&7u64.to_ne_bytes());
        long[size_of::<Grown>()] = 1;
        // SAFETY: the buffer holds its `struct_size` bytes.
        let held = unsafe { read_held(long.as_ptr().cast::<Grown>()) };
        assert_eq!(
            held,
            Ok((grown(size_of::<Grown>() + 1, 0), WZ_CAPI_C_E_UNSUPPORTED))
        );
        // SAFETY: a live struct, which declares less than its base.
        assert_eq!(unsafe { read_held(&grown(15, 0)) }, Err(Z_EINVAL));
    }
}
