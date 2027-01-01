// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The size each public struct of `wz_dissect.h` states first: `struct_size`, a `size_t` the
//! program sets to its `sizeof` of the struct.
//!
//! A struct the library reads is read no further than this build's, refused under its base and
//! past its struct with a byte set there, since a program that sets a field expects it to act. A
//! struct the library writes alone is written no further than the program's size, which comes back
//! as the bytes written.
//!
//! An array is strided by the first element's size, since only the program knows it. One the
//! library reads states it in every element. One the library writes is strided by what `out[0]`
//! states and each row written states that stride again, so a buffer used twice keeps it; what a
//! row holds past this build's struct is zero, which is the value of a field that is absent.

use core::mem::{align_of, size_of, MaybeUninit};
use core::ptr;

/// A public struct that states its size.
///
/// # Safety
/// The implementor is `#[repr(C)]`, its first field is `struct_size: usize`, it has no padding,
/// and a value of all zero bytes is a valid one.
pub(crate) unsafe trait Stated: Copy {
    /// The bytes of the fields every program of this struct has: its size as it took
    /// `struct_size`. A field added later lies past them and leaves this as it is.
    const BASE: usize;

    /// Whether the members a program leaves zero are zero.
    fn reserved_clear(&self) -> bool {
        true
    }
}

/// `BASE` words of a struct of pointer-sized members, `struct_size` among them.
pub(crate) const fn words(count: usize) -> usize {
    count * size_of::<usize>()
}

/// The struct at `at`, which states `declared` bytes, as far as this build's goes; `None` where
/// it is short of the base, or sets what this build has not.
///
/// # Safety
/// `at` is readable for `declared` bytes.
unsafe fn judged<T: Stated>(at: *const u8, declared: usize) -> Option<T> {
    const { assert!(T::BASE >= size_of::<usize>() && T::BASE <= size_of::<T>()) };
    if declared < T::BASE {
        return None;
    }
    let own = size_of::<T>();
    if declared > own {
        // SAFETY: the caller's: `declared` bytes are readable.
        let tail = unsafe { core::slice::from_raw_parts(at.add(own), declared - own) };
        if tail.iter().any(|&byte| byte != 0) {
            return None;
        }
    }
    let mut value = MaybeUninit::<T>::zeroed();
    // SAFETY: `declared.min(own)` bytes are readable at `at` and writable in `value`, and
    // all-zero bytes are a valid `T`.
    let value = unsafe {
        ptr::copy_nonoverlapping(at, value.as_mut_ptr().cast::<u8>(), declared.min(own));
        value.assume_init()
    };
    value.reserved_clear().then_some(value)
}

/// The size the struct at `at` states.
///
/// # Safety
/// `at` is readable for a `size_t`.
unsafe fn declared_at(at: *const u8) -> usize {
    // SAFETY: the caller's.
    unsafe { at.cast::<usize>().read_unaligned() }
}

/// One struct the program hands in, or `None` for one that is refused.
///
/// # Safety
/// `at` is non-null and readable for the bytes its first word states.
pub(crate) unsafe fn read_one<T: Stated>(at: *const T) -> Option<T> {
    let at = at.cast::<u8>();
    // SAFETY: the caller's.
    unsafe { judged(at, declared_at(at)) }
}

/// The stride an array of `count` rows has when its first states `declared`: no less than the
/// base, a multiple of the struct's alignment, and an array that fits the address space.
fn stride_of<T: Stated>(declared: usize, count: usize) -> Option<usize> {
    let fits = declared
        .checked_mul(count)
        .is_some_and(|bytes| isize::try_from(bytes).is_ok());
    (declared >= T::BASE && declared.is_multiple_of(align_of::<T>()) && fits).then_some(declared)
}

/// The `count` structs of the program's array at `at`, each judged, or `None` where one is
/// refused or two state different sizes.
///
/// # Safety
/// `at` is non-null where `count` is not zero, and an array of `count` elements of the size its
/// first states.
pub(crate) unsafe fn read_rows<T: Stated>(at: *const T, count: usize) -> Option<Vec<T>> {
    if count == 0 {
        return Some(Vec::new());
    }
    let base = at.cast::<u8>();
    // SAFETY: the caller's: there is a first element.
    let stride = stride_of::<T>(unsafe { declared_at(base) }, count)?;
    (0..count)
        .map(|index| {
            // SAFETY: the element is `stride` bytes of the caller's array; `struct_size` is its
            // first word, and `judged` reads no further than it states, which is the stride.
            unsafe {
                let element = base.add(index * stride);
                (declared_at(element) == stride)
                    .then(|| judged::<T>(element, stride))
                    .flatten()
            }
        })
        .collect()
}

/// The program's array a door writes rows into.
pub(crate) struct OutRows<T> {
    base: *mut u8,
    stride: usize,
    cap: usize,
    row: core::marker::PhantomData<T>,
}

impl<T: Stated> OutRows<T> {
    /// The array of `cap` rows at `out`, strided by what `out[0]` states; `None` for a size no
    /// row can have. Nothing is read where `cap` is zero.
    ///
    /// # Safety
    /// `out` is non-null where `cap` is not zero, and writable for `cap` rows of the size its
    /// first states, for as long as the value is used.
    pub(crate) unsafe fn of(out: *mut T, cap: usize) -> Option<Self> {
        let base = out.cast::<u8>();
        let stride = if cap == 0 {
            0
        } else {
            // SAFETY: the caller's: there is a first row.
            stride_of::<T>(unsafe { declared_at(base) }, cap)?
        };
        Some(Self {
            base,
            stride,
            cap,
            row: core::marker::PhantomData,
        })
    }

    /// Write the row at `index`, which is under `cap`.
    pub(crate) fn put(&mut self, index: usize, value: &T) {
        assert!(index < self.cap, "a row past the array");
        let own = size_of::<T>().min(self.stride);
        // SAFETY: the row is `stride` writable bytes inside the array `Self::of`'s caller
        // promised, and `value` has no padding.
        unsafe {
            let row = self.base.add(index * self.stride);
            ptr::copy_nonoverlapping(ptr::from_ref(value).cast::<u8>(), row, own);
            ptr::write_bytes(row.add(own), 0, self.stride - own);
            row.cast::<usize>().write_unaligned(self.stride);
        }
    }
}

/// One struct of the program's a door writes.
pub(crate) struct Out<T> {
    at: *mut u8,
    room: usize,
    value: core::marker::PhantomData<T>,
}

impl<T: Stated> Out<T> {
    /// The struct at `at`, or `None` where it states less than the base; nothing is written.
    ///
    /// # Safety
    /// `at` is non-null and writable for the bytes its first word states.
    pub(crate) unsafe fn of(at: *mut T) -> Option<Self> {
        let at = at.cast::<u8>();
        // SAFETY: the caller's.
        let declared = unsafe { declared_at(at) };
        (declared >= T::BASE).then_some(Self {
            at,
            room: declared.min(size_of::<T>()),
            value: core::marker::PhantomData,
        })
    }

    /// Write `value` as far as the program's struct goes, `struct_size` set to the bytes written.
    pub(crate) fn put(&self, value: &T) {
        // SAFETY: `Self::of`'s caller promised the bytes its size stated, `room` is no more, and
        // `value` has no padding.
        unsafe {
            ptr::copy_nonoverlapping(ptr::from_ref(value).cast::<u8>(), self.at, self.room);
            self.at.cast::<usize>().write_unaligned(self.room);
        }
    }
}
