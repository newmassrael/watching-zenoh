// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one writer of an options struct's defaults ([`write_defaults`]), and the row each
//! `*_default` door of an options struct hands it ([`Defaults`]).
//!
//! A row states the struct's size in this build, the least `struct_size` a program may declare
//! for a struct it sizes (`crate::sized_in`), and the fields whose default is a value of its own,
//! each where it lies ([`preset!`]). The writer zeroes the struct and lays those fields over the
//! zeroes, so a `false`, a `0` and a null are the zeroed struct's, and every other default, a
//! named level or a count of one, is the row's. A default is then data: no door holds a writer of
//! its own, and `scripts/lib/pico_option_field_reader_gate.py` refuses an `*_options_default`
//! door whose body writes a field itself or hands its struct to anything but this writer.

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr;

/// The widest field a default sets: a `u64` (a timeout, a period).
const WIDEST: usize = 8;

/// A field of an options struct and its default, made by [`preset!`]: where the field lies, its
/// width and its bytes as this target lays them.
#[derive(Clone, Copy)]
pub(crate) struct Preset {
    at: u16,
    width: u8,
    bytes: [u8; WIDEST],
}

/// A value of `T` over bytes that were zero before it was written, so a constant holds them all.
union Bytes<T: Copy> {
    value: T,
    bytes: [u8; WIDEST],
}

impl Preset {
    /// `value` for the field at `at`, which [`preset!`] has held to the type `T`.
    pub(crate) const fn of<T: Copy>(at: usize, value: T) -> Self {
        assert!(
            size_of::<T>() <= WIDEST && at <= u16::MAX as usize,
            "a default is a field of at most eight bytes within the first 64 KiB of its struct"
        );
        let mut held = Bytes { bytes: [0; WIDEST] };
        held.value = value;
        Self {
            at: at as u16,
            width: size_of::<T>() as u8,
            // SAFETY: every byte was written as a `u8` before `value` was written over the first
            // of them, and a field's type has no padding.
            bytes: unsafe { held.bytes },
        }
    }
}

/// A field of the options struct `$options` and its default `$value`, the field held to the type
/// `$t` when it is compiled, as `crate::option_fields::field_at` holds a reader's.
macro_rules! preset {
    ($options:ty, $($field:ident).+ : $t:ty = $value:expr) => {
        $crate::option_defaults::Preset::of::<$t>(
            {
                const _: fn(&$options) -> $t = |options| options.$($field).+;
                core::mem::offset_of!($options, $($field).+)
            },
            $value,
        )
    };
}

pub(crate) use preset;

/// What the `*_default` door of one options struct writes ([`write_defaults`]).
pub(crate) struct Defaults {
    /// The struct's size in this build.
    pub(crate) size: usize,
    /// For a struct the program sizes, the least `struct_size` it may declare: the defaults then go
    /// no further than the size it declares and keep that size, and a struct declared shorter is
    /// written nothing. None for pico's structs, which this build's header sizes.
    pub(crate) base: Option<usize>,
    /// The defaults of the structs it embeds, each set laid at the offset of its struct, before
    /// [`Self::set`]: an embedded struct defaults as its own door writes it, and the outer struct
    /// states what it holds otherwise over that.
    pub(crate) within: &'static [(usize, &'static [Preset])],
    /// The fields whose default is a value of its own, each where it lies in the struct.
    pub(crate) set: &'static [Preset],
}

impl Defaults {
    /// The defaults of a struct of type `T`: zero, and `set` laid over the zeroes.
    pub(crate) const fn of<T>(set: &'static [Preset]) -> Self {
        Self {
            size: size_of::<T>(),
            base: None,
            within: &[],
            set,
        }
    }
}

/// Fill the options at `options` by `row`: zero the struct, as far as the row's size and, for a
/// struct the program sizes, its `struct_size`, then lay the row's fields, each that fits whole in
/// what was zeroed, and give `struct_size` back the program's value. Nothing for NULL options or
/// for a struct declared shorter than the row's base. The one body of every options default, out
/// of line so that no door holds a copy of it.
///
/// # Safety
/// `options` is null or points at a struct of the type `row` was written for, writable for the
/// row's size or, for a struct the program sizes, for its `struct_size`. No alignment is assumed.
#[inline(never)]
pub(crate) unsafe fn write_defaults(options: *mut c_void, row: &'static Defaults) {
    #[cfg(test)]
    rows::wrote(row);
    if options.is_null() {
        return;
    }
    let at = options.cast::<u8>();
    let (span, declared) = match row.base {
        None => (row.size, None),
        Some(base) => {
            // SAFETY: the caller's: `struct_size` is the first word, read alone since the struct
            // may be shorter than this build's.
            let declared = unsafe { at.cast::<usize>().read_unaligned() };
            if declared < base {
                return;
            }
            (declared.min(row.size), Some(declared))
        }
    };
    // SAFETY: `span` bytes are writable at `at` (the caller's), and each field is laid only where
    // it ends within them.
    unsafe {
        ptr::write_bytes(at, 0, span);
        let sets = row
            .within
            .iter()
            .copied()
            .chain(core::iter::once((0, row.set)));
        for (offset, set) in sets {
            for preset in set {
                let width = usize::from(preset.width);
                let Some(start) = offset.checked_add(usize::from(preset.at)) else {
                    continue;
                };
                if start.checked_add(width).is_some_and(|end| end <= span) {
                    ptr::copy_nonoverlapping(preset.bytes.as_ptr(), at.add(start), width);
                }
            }
        }
        if let Some(declared) = declared {
            at.cast::<usize>().write_unaligned(declared);
        }
    }
}

/// The bytes `door` leaves in a struct of `row`'s size that held `0xAA` in every byte (a struct
/// the program sizes declaring that size), once the test has seen the door hand the one writer
/// `row` and write nothing past the struct. In test builds alone.
#[cfg(test)]
pub(crate) fn defaulted(
    row: &'static Defaults,
    door: impl FnOnce(*mut c_void),
) -> std::vec::Vec<u8> {
    let past = 16;
    let mut bytes = std::vec![0xAAu8; row.size + past];
    if row.base.is_some() {
        bytes[..size_of::<usize>()].copy_from_slice(&row.size.to_ne_bytes());
    }
    door(bytes.as_mut_ptr().cast());
    assert_eq!(
        rows::last(),
        ptr::from_ref(row),
        "the door writes by its own row"
    );
    assert!(
        bytes[row.size..].iter().all(|byte| *byte == 0xAA),
        "the door writes no further than its struct"
    );
    bytes.truncate(row.size);
    bytes
}

/// The row [`write_defaults`] last wrote by on this thread, so a test can tell which row a door
/// handed it. In test builds alone.
#[cfg(test)]
pub(crate) mod rows {
    use super::Defaults;
    use core::cell::Cell;

    std::thread_local! {
        static LAST: Cell<*const Defaults> = const { Cell::new(core::ptr::null()) };
    }

    pub(super) fn wrote(row: &'static Defaults) {
        LAST.with(|last| last.set(row));
    }

    /// The row a default was last written by, null before any.
    pub(crate) fn last() -> *const Defaults {
        LAST.with(Cell::get)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(C)]
    struct Plain {
        on: bool,
        count: u32,
        period: u64,
    }

    #[repr(C)]
    struct Grown {
        struct_size: usize,
        level: u8,
        depth: u32,
    }

    #[repr(C)]
    struct Outer {
        inner: Plain,
        flag: bool,
    }

    const PLAIN_SET: &[Preset] = &[
        preset!(Plain, on: bool = true),
        preset!(Plain, period: u64 = 0x0102_0304_0506_0708),
    ];

    static PLAIN: Defaults = Defaults::of::<Plain>(PLAIN_SET);

    static GROWN: Defaults = Defaults {
        base: Some(size_of::<usize>()),
        ..Defaults::of::<Grown>(&[
            preset!(Grown, level: u8 = 7),
            preset!(Grown, depth: u32 = 1),
        ])
    };

    static OUTER: Defaults = Defaults {
        within: &[(core::mem::offset_of!(Outer, inner), PLAIN_SET)],
        ..Defaults::of::<Outer>(&[
            preset!(Outer, inner.on: bool = false),
            preset!(Outer, flag: bool = true),
        ])
    };

    fn plain_of(bytes: &[u8]) -> Plain {
        // SAFETY: `bytes` holds a `Plain`'s bytes, each field written.
        unsafe { bytes.as_ptr().cast::<Plain>().read_unaligned() }
    }

    /// A pico struct is zeroed and given its row's fields; the bytes past it are left. Turned red
    /// by a writer that skips the zeroing or a field, or writes a field at another offset.
    #[test]
    fn a_row_zeroes_the_struct_and_lays_its_fields() {
        // SAFETY: the door hands the writer a buffer of the row's size and more.
        let bytes = defaulted(&PLAIN, |at| unsafe { write_defaults(at, &PLAIN) });
        let plain = plain_of(&bytes);
        assert!(plain.on);
        assert_eq!(plain.count, 0, "a field the row does not set is zero");
        assert_eq!(plain.period, 0x0102_0304_0506_0708);
        // SAFETY: NULL is let be.
        unsafe { write_defaults(core::ptr::null_mut(), &PLAIN) };
        assert_eq!(
            rows::last(),
            ptr::from_ref(&PLAIN),
            "NULL options are the row's too"
        );
    }

    /// An embedded struct is defaulted by its own set, and the outer row states over it. Turned
    /// red by a writer that lays the outer set first or an embedded set at offset zero.
    #[test]
    fn an_embedded_struct_takes_its_own_set_under_the_outer_one() {
        // SAFETY: the door hands the writer a buffer of the row's size and more.
        let bytes = defaulted(&OUTER, |at| unsafe { write_defaults(at, &OUTER) });
        let inner = plain_of(&bytes);
        assert!(!inner.on, "the outer struct's statement wins");
        assert_eq!(
            inner.period, 0x0102_0304_0506_0708,
            "the embedded default stands"
        );
        assert_eq!(bytes[core::mem::offset_of!(Outer, flag)], 1);
    }

    /// A struct the program sizes keeps its size, takes no field past it and nothing under its
    /// base. Turned red by a writer that writes past `struct_size`, loses it, or writes a short one.
    #[test]
    fn a_sized_struct_is_written_no_further_than_it_declares() {
        let word = size_of::<usize>();
        let depth_at = core::mem::offset_of!(Grown, depth);
        // SAFETY: the door hands the writer a buffer of the row's size and more.
        let whole = defaulted(&GROWN, |at| unsafe { write_defaults(at, &GROWN) });
        assert_eq!(
            whole[..word],
            size_of::<Grown>().to_ne_bytes(),
            "the size is kept"
        );
        assert_eq!(whole[word], 7);
        assert_eq!(whole[depth_at..depth_at + 4], 1u32.to_ne_bytes());
        for (declared, level, depth_written) in [(depth_at, true, false), (word - 1, false, false)]
        {
            let mut bytes = std::vec![0xAAu8; size_of::<Grown>()];
            bytes[..word].copy_from_slice(&declared.to_ne_bytes());
            // SAFETY: the buffer holds the whole struct, more than it declares.
            unsafe { write_defaults(bytes.as_mut_ptr().cast(), &GROWN) };
            assert_eq!(
                bytes[..word],
                declared.to_ne_bytes(),
                "{declared}: the size is kept"
            );
            assert_eq!(
                bytes[word] == 7,
                level,
                "{declared}: the level is written where it fits"
            );
            assert_eq!(
                bytes[depth_at..].iter().all(|byte| *byte == 0xAA),
                !depth_written,
                "{declared}: nothing past the declared size"
            );
        }
    }
}
