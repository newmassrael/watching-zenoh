// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The structs a door reads from the program's memory, each sized by the program: the reading side
//! of `crate::sized`'s rule.
//!
//! Such a struct starts with `struct_size`, a `size_t` the program sets to the size of the struct
//! it was compiled with. A field is added at the end of its struct; a program compiled before it
//! hands a shorter struct, whose bytes past its size are not the library's to read. So a door reads
//! no further than `struct_size` ([`read_in`]), a field past it read as zero, which each such
//! struct makes its field's absent value (a call as NULL); it refuses a struct shorter than its base
//! ([`SizedIn::BASE`]) with `Z_EINVAL`, and one longer than this build's whose bytes past it are
//! not all zero with `ZEXT_ERR_UNSUPPORTED`: a program that sets a field expects it to act, and
//! this library does not have it. It is the reading of the Linux kernel's `copy_struct_from_user`.

use core::ptr;

use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK};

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
/// build's layout whose fields past it are zero: `Z_ERR_NULL` for a null `at`, `Z_EINVAL` for a
/// `struct_size` under [`SizedIn::BASE`], `ZEXT_ERR_UNSUPPORTED` for one past this build's struct
/// whose bytes past it are not all zero.
///
/// # Safety
/// `at` is null or points at a struct whose first field is `struct_size`, with that many bytes
/// readable. No alignment is assumed.
// The write doors read their options by the two halves below in one body, so a build of their
// retry alone has no caller of this one but the rule's tests.
#[cfg(any(
    test,
    wz_reads_sized,
    all(not(wz_additional_apart), wz_additional_reads_sized)
))]
pub(crate) unsafe fn read_in<T: SizedIn>(at: *const T) -> Result<T, ZResult> {
    const { assert!(T::BASE >= size_of::<usize>() && T::BASE <= size_of::<T>()) };
    // SAFETY: `at` is the caller's.
    let code = unsafe { judge_size(at.cast::<u8>(), size_of::<T>(), T::BASE) };
    if code != Z_OK {
        return Err(code);
    }
    let mut value = core::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: a struct of the caller's judged at least `T::BASE` bytes long, read into
    // `size_of::<T>()` writable bytes; all-zero bytes are a valid `T` and the bytes read over them
    // are those of a `T` the program laid out, its first word the size it declared.
    unsafe {
        read_judged(
            at.cast::<u8>(),
            value.as_mut_ptr().cast::<u8>(),
            size_of::<T>(),
            T::BASE,
        );
        Ok(value.assume_init())
    }
}

/// [`read_in`]'s rule for a struct of `own` bytes whose base is `base`: `Z_OK` or the code a
/// door refuses the struct at `at` with. One body, which every struct a door reads is judged by.
///
/// # Safety
/// `at` is as [`read_in`] requires, `own` no less than `base` and `base` no less than a `usize`.
#[inline(never)]
pub(crate) unsafe fn judge_size(at: *const u8, own: usize, base: usize) -> ZResult {
    if at.is_null() {
        return Z_ERR_NULL;
    }
    // SAFETY: the caller's: `struct_size` is the first word, read alone since the struct may be
    // shorter than this build's.
    let declared = unsafe { at.cast::<usize>().read_unaligned() };
    if declared < base {
        return Z_EINVAL;
    }
    if let Some(past) = declared.checked_sub(own).filter(|past| *past > 0) {
        // SAFETY: the caller promised `declared` readable bytes, and `own + past` is `declared`.
        let tail = unsafe { core::slice::from_raw_parts(at.add(own), past) };
        if tail.iter().any(|byte| *byte != 0) {
            return ZEXT_ERR_UNSUPPORTED;
        }
    }
    Z_OK
}

/// Read into `into` the bytes of a struct of `own` bytes and base `base` that the program's struct
/// at `at` holds, no further than its `struct_size`: one [`judge_size`] found neither null nor
/// short, whose bytes of this build's struct are readable even where it refused one past them.
///
/// # Safety
/// `at` is as [`read_in`] requires and was so judged, and `into` is `own` writable bytes.
#[inline(always)]
pub(crate) unsafe fn read_judged(at: *const u8, into: *mut u8, own: usize, base: usize) {
    // A struct whose base is the whole of it has every byte of it, whatever it declares.
    let held = if base == own {
        own
    } else {
        // SAFETY: the caller's: `struct_size` is the first word.
        unsafe { at.cast::<usize>().read_unaligned() }.min(own)
    };
    // SAFETY: `held` bytes are readable at `at` and writable at `into` (the caller's).
    unsafe { ptr::copy_nonoverlapping(at, into, held) };
}

/// The checks every door that reads a sized struct is held to: `full`, this build's struct whole,
/// is taken; its first [`SizedIn::BASE`] bytes, `struct_size` the base, are taken; a `struct_size` a
/// byte and a word under the base, of itself alone, and 0, answer `Z_EINVAL`; a struct longer than this
/// build's is taken when its bytes past it are zero and answers `ZEXT_ERR_UNSUPPORTED` when one is not.
/// Each has the bytes its `struct_size` says, and that word itself whatever it says, and ends where its
/// page does, so a door that reads past them ends the test (`wz_host_test_support::page_end`). `door`
/// is called with each and answers its code, letting go of what it made. And `full` with any one
/// byte of [`SizedIn::RESERVED`] set answers `ZEXT_ERR_UNSUPPORTED`, whatever else it states.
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
                ZEXT_ERR_UNSUPPORTED,
                "{name} set at byte {byte} of {}",
                core::any::type_name::<T>()
            );
        }
    }
}

/// The program's struct at `at`, one of [`the_size_rule_holds`]'s, in memory as aligned as the
/// struct and writable: for a door that reads it as a program places it, or writes into it.
#[cfg(test)]
// This file is a module of another crate too, whose doors are among the ones that ask it or not.
#[allow(dead_code)]
pub(crate) fn in_its_place<T: SizedIn>(at: *const T) -> Vec<u64> {
    const { assert!(align_of::<T>() <= align_of::<u64>()) };
    let word = size_of::<usize>();
    // SAFETY: the rule's buffers hold a `struct_size` and the bytes it declares.
    unsafe {
        let declared = at.cast::<usize>().read_unaligned().max(word);
        let mut held = vec![0u64; declared.div_ceil(size_of::<u64>())];
        ptr::copy_nonoverlapping(at.cast::<u8>(), held.as_mut_ptr().cast::<u8>(), declared);
        held
    }
}

/// The bytes of `full`, in memory of their own.
#[cfg(test)]
fn bytes_of<T>(full: &T) -> Vec<u8> {
    let own = size_of::<T>();
    let mut bytes = vec![0u8; own];
    // SAFETY: `bytes` holds `own` bytes, a copy of `full`'s.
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
    const WORD: usize = size_of::<usize>();
    let own = size_of::<T>();
    let bytes = bytes_of(full);
    let sized = |size: usize, of: &[u8]| {
        let mut bytes = of[..size.max(WORD)].to_vec();
        bytes[..WORD].copy_from_slice(&size.to_ne_bytes());
        wz_host_test_support::page_end::PageEnd::of(&bytes, align_of::<T>())
    };
    let whole = sized(own, &bytes);
    assert_eq!(door(whole.at().cast()), taken, "this build's struct");
    let base = sized(T::BASE, &bytes);
    assert_eq!(door(base.at().cast()), taken, "a struct of the base alone");
    for short in [T::BASE - 1, T::BASE - WORD, WORD, 0] {
        // A base of the size word alone has no shorter struct that holds it.
        if short < T::BASE {
            let held = sized(short, &bytes);
            assert_eq!(door(held.at().cast()), Z_EINVAL, "a struct_size of {short}");
        }
    }
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[0; 16]);
    let zero_tail = sized(own + 16, &longer);
    assert_eq!(
        door(zero_tail.at().cast()),
        taken,
        "a longer struct, its tail zero"
    );
    if let Some(last) = longer.last_mut() {
        *last = 1;
    }
    let set_tail = sized(own + 16, &longer);
    assert_eq!(
        door(set_tail.at().cast()),
        ZEXT_ERR_UNSUPPORTED,
        "a longer struct with a field this build does not have"
    );
}

/// What `sized_in!` checks of each struct: the rule over the reading itself, a struct of all zero
/// bytes at the base, at this build's size and past it.
#[cfg(test)]
pub(crate) fn a_struct_of_the_base_is_read<T: SizedIn>() {
    // SAFETY: all-zero bytes are a `T` (`SizedIn`).
    let full: T = unsafe { core::mem::zeroed() };
    the_size_is_judged(&full, Z_OK, &mut |at| {
        // SAFETY: the rule's buffers hold their `struct_size` bytes.
        unsafe { read_in(at) }.map_or_else(|code| code, |_| Z_OK)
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
        first: u64,
        added: u64,
    }

    // SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a `Grown`.
    unsafe impl SizedIn for Grown {
        const BASE: usize = core::mem::offset_of!(Grown, added);
        const RESERVED: &'static [Reserved] = &[];
    }

    /// A struct with a reserved member of its own and one of a struct it holds.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Held {
        struct_size: usize,
        reserved: u32,
        held: Inner,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Inner {
        first: u8,
        reserved: [u8; 3],
    }

    // SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a `Held`.
    unsafe impl SizedIn for Held {
        const BASE: usize = size_of::<Held>();
        const RESERVED: &'static [Reserved] = &[
            Reserved {
                name: "reserved",
                at: core::mem::offset_of!(Held, reserved),
                len: len_of(|this: &Held| &this.reserved),
            },
            Reserved {
                name: "held.reserved",
                at: core::mem::offset_of!(Held, held.reserved),
                len: len_of(|this: &Held| &this.held.reserved),
            },
        ];
    }

    /// The check sets each reserved byte once, of the struct and of the one it holds, and nothing
    /// else. Turned red by a walk that skips a member, or stops at its first byte.
    #[test]
    fn each_reserved_byte_is_set_in_turn() {
        let mut set = Vec::new();
        the_size_rule_holds(&Held::default(), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            let read = match unsafe { read_in(at) } {
                Ok(read) => read,
                Err(code) => return code,
            };
            assert_eq!(read.held.first, 0);
            let mut bytes = read.reserved.to_ne_bytes().to_vec();
            bytes.extend(read.held.reserved);
            let Some(at) = bytes.iter().position(|byte| *byte != 0) else {
                return Z_OK;
            };
            set.push(at);
            ZEXT_ERR_UNSUPPORTED
        });
        assert_eq!(set, (0..7).collect::<Vec<_>>());
    }

    /// A door that takes a reserved byte is told. Turned red by a check that leaves the bytes
    /// unread, as a door that forgets them does.
    #[test]
    #[should_panic(expected = "reserved set at byte")]
    fn a_door_that_takes_a_reserved_byte_is_told() {
        the_size_rule_holds(&Held::default(), Z_OK, |at| {
            // SAFETY: as above.
            unsafe { read_in(at) }.map_or_else(|code| code, |_| Z_OK)
        });
    }

    /// A struct of the base, in a buffer exactly that long, is read with the field past it zero;
    /// this build's struct is read whole. Turned red by a read of this build's struct whatever the
    /// program's size, which reads past the shorter buffer.
    #[test]
    fn a_struct_is_read_no_further_than_its_size() {
        let full = Grown {
            struct_size: size_of::<Grown>(),
            first: 7,
            added: 9,
        };
        // SAFETY: `full` is a live struct of its `struct_size`.
        assert_eq!(unsafe { read_in(&full) }, Ok(full));
        let mut bytes = vec![0xA5u8; Grown::BASE].into_boxed_slice();
        bytes[..size_of::<usize>()].copy_from_slice(&Grown::BASE.to_ne_bytes());
        bytes[size_of::<usize>()..].copy_from_slice(&7u64.to_ne_bytes());
        // SAFETY: `bytes` holds exactly `struct_size` bytes.
        let read = unsafe { read_in(bytes.as_ptr().cast::<Grown>()) };
        assert_eq!(
            read,
            Ok(Grown {
                struct_size: Grown::BASE,
                first: 7,
                added: 0,
            })
        );
    }

    /// The rule's whole check over the reading itself: short, zero, longer with and without a
    /// field this build does not have. Turned red by a reading that skips the tail's check.
    #[test]
    fn the_reading_holds_the_size_rule() {
        let full = Grown {
            struct_size: size_of::<Grown>(),
            first: 7,
            added: 9,
        };
        the_size_rule_holds(&full, 0, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { read_in(at) }.map_or_else(|code| code, |_| 0)
        });
        a_struct_of_the_base_is_read::<Grown>();
        // SAFETY: a null pointer is the case under test.
        assert_eq!(
            unsafe { read_in::<Grown>(ptr::null()) }.err(),
            Some(Z_ERR_NULL)
        );
    }
}
