// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one writer of an options struct's defaults ([`write_defaults`]), and the row each
//! `*_default` door of an options struct hands it ([`Defaults`]), of each C ABI: `wz-capi-c` and
//! `wz-capi-pico-ext` take this file in by `#[path]`, so every options default of wz writes its
//! whole struct, the bytes between its fields too, the same way.
//!
//! A row states the struct's size in this build, the least `struct_size` a program may declare
//! for a struct it sizes (`crate::sized_in`), and the struct's bytes at their defaults as far as
//! the last field whose default is a value of its own ([`defaults!`]). The compiler composes those
//! bytes from the fields each struct sets, each where it lies ([`preset!`]), so a `false`, a `0`
//! and a null are zero bytes and every other default, a named level or a count of one, is the
//! preset's. The writer copies the image once and zeroes the rest of the struct: what a default
//! holds is known when the crate is compiled, and a call pays one copy for it whatever the row
//! sets. A default is then data, and data of no address: the row's three lengths and its bytes lie
//! in one constant, so a shared library reads it where it is mapped and the loader writes nothing
//! for it. No door holds a writer of its own, and in the pico ABI
//! `scripts/lib/pico_option_field_reader_gate.py` refuses an `*_options_default` door whose body
//! writes a field itself or hands its struct to anything but this writer.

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

/// One past the last byte `set` lays when it is laid at `offset` of its struct.
const fn reach(offset: usize, set: &[Preset]) -> usize {
    let mut end = 0;
    let mut rest = set;
    while let Some((preset, tail)) = rest.split_first() {
        let past = offset
            .saturating_add(preset.at as usize)
            .saturating_add(preset.width as usize);
        if past > end {
            end = past;
        }
        rest = tail;
    }
    end
}

/// The length of the image [`defaults!`] composes of `within` and `set`: one past the last byte any
/// of them lays.
pub(crate) const fn extent(within: &[(usize, &[Preset])], set: &[Preset]) -> usize {
    let mut end = reach(0, set);
    let mut rest = within;
    while let Some((&(offset, inner), tail)) = rest.split_first() {
        let past = reach(offset, inner);
        if past > end {
            end = past;
        }
        rest = tail;
    }
    end
}

/// Lay `set` at `offset` of `image`.
const fn lay_set<const N: usize>(image: &mut [u8; N], offset: usize, set: &[Preset]) {
    let mut rest = set;
    while let Some((preset, tail)) = rest.split_first() {
        let start = offset.saturating_add(preset.at as usize);
        let width = preset.width as usize;
        assert!(
            start.saturating_add(width) <= N,
            "a default lies within its image"
        );
        // SAFETY: the assertion: the field's bytes lie within `image`, and a preset holds `width`
        // of them.
        unsafe {
            ptr::copy_nonoverlapping(preset.bytes.as_ptr(), image.as_mut_ptr().add(start), width);
        }
        rest = tail;
    }
}

/// The `N` bytes [`defaults!`] composes: zero, each set of `within` laid at its offset, then `set`
/// laid over them.
pub(crate) const fn lay<const N: usize>(within: &[(usize, &[Preset])], set: &[Preset]) -> [u8; N] {
    let mut image = [0; N];
    let mut rest = within;
    while let Some((&(offset, inner), tail)) = rest.split_first() {
        lay_set(&mut image, offset, inner);
        rest = tail;
    }
    lay_set(&mut image, 0, set);
    image
}

/// The row of the options struct `$options` ([`Defaults`]), its bytes composed when the crate is
/// compiled: zero, the set of each struct it embeds laid at that struct's offset
/// (`within [(offset, SET), ..]`), then its own set over them, as far as the last byte any of them
/// lays. An embedded struct is so defaulted as its own door writes it, and the outer struct states
/// what it holds otherwise over that. `sized` before the struct's name says the program sizes it.
macro_rules! defaults {
    (@lay $of:ident $options:ty, within [$($within:expr),* $(,)?], $set:expr) => {{
        const WITHIN: &[(usize, &[$crate::option_defaults::Preset])] = &[$($within),*];
        const SET: &[$crate::option_defaults::Preset] = $set;
        static LAID: $crate::option_defaults::Laid<
            { $crate::option_defaults::extent(WITHIN, SET) },
        > = $crate::option_defaults::Laid::$of::<$options>($crate::option_defaults::lay(
            WITHIN, SET,
        ));
        $crate::option_defaults::Defaults::laid(&LAID)
    }};
    (@lay $of:ident $options:ty, $set:expr) => {
        $crate::option_defaults::defaults!(@lay $of $options, within [], $set)
    };
    (@lay $of:ident $options:ty) => {
        $crate::option_defaults::defaults!(@lay $of $options, within [], &[])
    };
    (sized $options:ty $(, $($image:tt)+)?) => {
        $crate::option_defaults::defaults!(@lay sized $options $(, $($image)+)?)
    };
    ($options:ty $(, $($image:tt)+)?) => {
        $crate::option_defaults::defaults!(@lay of $options $(, $($image)+)?)
    };
}

pub(crate) use defaults;

/// A row as it lies in the image: its lengths, then its bytes, and no address.
#[repr(C)]
pub(crate) struct Laid<const N: usize> {
    /// The struct's size in this build.
    pub(crate) size: u16,
    /// For a struct the program sizes, the least `struct_size` it may declare: the defaults then go
    /// no further than the size it declares and keep that size, and a struct declared shorter is
    /// written nothing. Zero for pico's structs, which this build's header sizes.
    pub(crate) base: u16,
    /// The length of `image`, which a reader of the row by its head alone does not know.
    pub(crate) len: u16,
    /// The struct's bytes at their defaults as far as the last byte a default lays; every byte past
    /// them is zero.
    pub(crate) image: [u8; N],
}

impl<const N: usize> Laid<N> {
    /// The defaults of a struct of type `T`: `image`, and zero past it.
    pub(crate) const fn of<T>(image: [u8; N]) -> Self {
        assert!(N <= size_of::<T>(), "a default lies within its struct");
        Self {
            size: length(size_of::<T>()),
            base: 0,
            len: length(N),
            image,
        }
    }
}

/// `bytes` as a row holds a length.
pub(crate) const fn length(bytes: usize) -> u16 {
    assert!(
        bytes <= u16::MAX as usize,
        "an options struct is shorter than 64 KiB"
    );
    bytes as u16
}

/// What the `*_default` door of one options struct writes ([`write_defaults`]): the place of its
/// row, made by [`defaults!`], whatever the length of its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Defaults(*const Laid<0>);

impl Defaults {
    /// The row at `laid`. The pointer is made of the whole row, so it reaches the row's bytes.
    pub(crate) const fn laid<const N: usize>(laid: &'static Laid<N>) -> Self {
        Self(ptr::from_ref(laid).cast())
    }

    /// The row's lengths.
    const fn lengths(self) -> &'static Laid<0> {
        // SAFETY: `laid` alone makes the pointer, of a static row, whose lengths lie first
        // (`repr(C)`) whatever its `N`.
        unsafe { &*self.0 }
    }

    /// The struct's size in this build.
    pub(crate) const fn size(self) -> usize {
        self.lengths().size as usize
    }

    /// The least `struct_size` of a struct the program sizes, none for one this build sizes.
    pub(crate) const fn base(self) -> Option<usize> {
        match self.lengths().base {
            0 => None,
            base => Some(base as usize),
        }
    }

    /// The struct's bytes as far as its last default.
    pub(crate) const fn image(self) -> &'static [u8] {
        // SAFETY: `laid` made the pointer of a static `Laid<N>` whole, whose `len` is `N`; its
        // image lies at the same offset for every `N`, being bytes.
        unsafe {
            core::slice::from_raw_parts(
                ptr::addr_of!((*self.0).image).cast(),
                self.lengths().len as usize,
            )
        }
    }
}

/// Fill the options at `options` by `row`: copy the row's image and zero the bytes past it, as far
/// as the row's size and, for a struct the program sizes, its `struct_size`, which the struct
/// keeps. Nothing for NULL options or
/// for a struct declared shorter than the row's base. The one body of every options default, out
/// of line so that no door holds a copy of it.
///
/// # Safety
/// `options` is null or points at a struct of the type `row` was written for, writable for the
/// row's size or, for a struct the program sizes, for its `struct_size`. No alignment is assumed.
#[inline(never)]
pub(crate) unsafe fn write_defaults(options: *mut c_void, row: Defaults) {
    #[cfg(test)]
    rows::wrote(row);
    if options.is_null() {
        return;
    }
    let at = options.cast::<u8>();
    let (span, declared) = match row.base() {
        None => (row.size(), None),
        Some(base) => {
            // SAFETY: the caller's: `struct_size` is the first word, read alone since the struct
            // may be shorter than this build's.
            let declared = unsafe { at.cast::<usize>().read_unaligned() };
            if declared < base {
                return;
            }
            (declared.min(row.size()), Some(declared))
        }
    };
    // A struct grows only at its end, so a program's ends where a field of this build's does, and
    // the image cut at its size lays no field in part.
    let image = row.image();
    let laid = image.len().min(span);
    // SAFETY: `span` bytes are writable at `at` (the caller's), and the image is read no further
    // than its length.
    unsafe {
        ptr::copy_nonoverlapping(image.as_ptr(), at, laid);
        ptr::write_bytes(at.add(laid), 0, span.saturating_sub(laid));
        if let Some(declared) = declared {
            at.cast::<usize>().write_unaligned(declared);
        }
    }
}

/// The bytes `door` leaves in a struct of `row`'s size that held `0xAA` in every byte (a struct
/// the program sizes declaring that size), once the test has seen the door hand the one writer
/// `row` and write nothing past the struct. In test builds alone.
#[cfg(test)]
pub(crate) fn defaulted(row: Defaults, door: impl FnOnce(*mut c_void)) -> std::vec::Vec<u8> {
    let past = 16;
    let mut bytes = std::vec![0xAAu8; row.size() + past];
    if row.base().is_some() {
        bytes[..size_of::<usize>()].copy_from_slice(&row.size().to_ne_bytes());
    }
    door(bytes.as_mut_ptr().cast());
    assert_eq!(rows::last(), Some(row), "the door writes by its own row");
    assert!(
        bytes[row.size()..].iter().all(|byte| *byte == 0xAA),
        "the door writes no further than its struct"
    );
    bytes.truncate(row.size());
    bytes
}

/// The row [`write_defaults`] last wrote by on this thread, so a test can tell which row a door
/// handed it. In test builds alone.
#[cfg(test)]
pub(crate) mod rows {
    use super::Defaults;
    use core::cell::Cell;

    std::thread_local! {
        static LAST: Cell<Option<Defaults>> = const { Cell::new(None) };
    }

    pub(super) fn wrote(row: Defaults) {
        LAST.with(|last| last.set(Some(row)));
    }

    /// The row a default was last written by, none before any.
    pub(crate) fn last() -> Option<Defaults> {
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

    const PLAIN: Defaults = defaults!(Plain, PLAIN_SET);

    const ON_ALONE: Defaults = defaults!(Plain, &[preset!(Plain, on: bool = true)]);

    const ZEROES: Defaults = defaults!(Plain);

    const GROWN: Defaults = {
        const SET: &[Preset] = &[
            preset!(Grown, level: u8 = 7),
            preset!(Grown, depth: u32 = 1),
        ];
        static LAID: Laid<{ extent(&[], SET) }> = Laid {
            base: length(size_of::<usize>()),
            ..Laid::of::<Grown>(lay(&[], SET))
        };
        Defaults::laid(&LAID)
    };

    const OUTER: Defaults = defaults!(
        Outer,
        within[(core::mem::offset_of!(Outer, inner), PLAIN_SET)],
        &[
            preset!(Outer, inner.on: bool = false),
            preset!(Outer, flag: bool = true),
        ]
    );

    fn plain_of(bytes: &[u8]) -> Plain {
        // SAFETY: `bytes` holds a `Plain`'s bytes, each field written.
        unsafe { bytes.as_ptr().cast::<Plain>().read_unaligned() }
    }

    /// A pico struct is zeroed and given its row's fields; the bytes past it are left. Turned red
    /// by a writer that skips the zeroing or a field, or writes a field at another offset.
    #[test]
    fn a_row_zeroes_the_struct_and_lays_its_fields() {
        // SAFETY: the door hands the writer a buffer of the row's size and more.
        let bytes = defaulted(PLAIN, |at| unsafe { write_defaults(at, PLAIN) });
        let plain = plain_of(&bytes);
        assert!(plain.on);
        assert_eq!(plain.count, 0, "a field the row does not set is zero");
        assert_eq!(plain.period, 0x0102_0304_0506_0708);
        // SAFETY: NULL is let be.
        unsafe { write_defaults(core::ptr::null_mut(), PLAIN) };
        assert_eq!(rows::last(), Some(PLAIN), "NULL options are the row's too");
    }

    /// A row's image runs to its last default, and every byte of the struct past it, padding too,
    /// is zeroed. Turned red by an image cut short of a default or run past the last, or by a writer
    /// that copies the image and leaves the bytes past it.
    #[test]
    fn an_image_runs_to_its_last_default_and_the_bytes_past_it_are_zeroed() {
        assert_eq!(
            PLAIN.image().len(),
            core::mem::offset_of!(Plain, period) + size_of::<u64>()
        );
        assert_eq!(ON_ALONE.image(), [1]);
        assert!(ZEROES.image().is_empty());
        for row in [ON_ALONE, ZEROES] {
            // SAFETY: the door hands the writer a buffer of the row's size and more.
            let bytes = defaulted(row, |at| unsafe { write_defaults(at, row) });
            assert!(
                bytes[row.image().len()..].iter().all(|byte| *byte == 0),
                "every byte past the image is zero"
            );
            assert_eq!(plain_of(&bytes).on, row == ON_ALONE);
        }
    }

    /// A row holds its lengths and its bytes side by side and nothing else. Turned red by a row that
    /// holds an address, or by a reader that takes a length from another row's place.
    #[test]
    fn a_row_is_its_three_lengths_and_its_bytes() {
        assert_eq!(size_of::<Laid<0>>(), 6);
        assert_eq!(size_of::<Laid<10>>(), 16);
        assert_eq!((PLAIN.size(), PLAIN.base()), (size_of::<Plain>(), None));
        assert_eq!(GROWN.size(), size_of::<Grown>());
        assert_eq!(GROWN.base(), Some(size_of::<usize>()));
        assert_ne!(ON_ALONE, ZEROES, "each row has a place of its own");
    }

    /// An embedded struct is defaulted by its own set, and the outer row states over it. Turned
    /// red by a writer that lays the outer set first or an embedded set at offset zero.
    #[test]
    fn an_embedded_struct_takes_its_own_set_under_the_outer_one() {
        // SAFETY: the door hands the writer a buffer of the row's size and more.
        let bytes = defaulted(OUTER, |at| unsafe { write_defaults(at, OUTER) });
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
        let whole = defaulted(GROWN, |at| unsafe { write_defaults(at, GROWN) });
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
            unsafe { write_defaults(bytes.as_mut_ptr().cast(), GROWN) };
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
