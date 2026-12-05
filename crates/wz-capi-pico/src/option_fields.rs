// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The option fields pico declares only with its unstable API, read the same way in
//! both header arms.
//!
//! `reliability`, `source_info` and `cancellation_token` sit inside
//! `#ifdef Z_FEATURE_UNSTABLE_API` in pico's option structs
//! (`vendor/zenoh-pico/include/zenoh-pico/api/types.h`), so a build without
//! `unstable-api` must not have them: the struct a program allocates is the smaller one
//! its header declares. What pico's `api.c` uses in their place is fixed per field (the
//! default reliability, no source info, no token), so each struct gets one method per
//! field, named as the field, that answers the field where it exists and that value
//! where it does not. A caller then reads `options.source_info()` in either arm.
//!
//! A family of doors whose options structs differ in layout but not in what one body reads of them
//! reads them through a facts table instead: a `static` of the field offsets each struct holds
//! (`field_at!`), read where they lie ([`field`]) and written there by a default ([`set_field`]),
//! so the family's one body reads every struct the same way and no door holds a reader of its own.

/// Give `$ty` a method per unstable-API field: the field itself with `unstable-api`,
/// `$absent` without it.
macro_rules! unstable_option_fields {
    ($ty:ty { $($field:ident : $t:ty = $absent:expr),+ $(,)? }) => {
        impl $ty {
            $(
                #[cfg(feature = "unstable-api")]
                #[inline]
                pub(crate) fn $field(&self) -> $t {
                    self.$field
                }

                #[cfg(not(feature = "unstable-api"))]
                #[inline]
                pub(crate) fn $field(&self) -> $t {
                    $absent
                }
            )+
        }
    };
}

pub(crate) use unstable_option_fields;

/// The offset of a field of an options struct, held to the field's type when it is compiled: a
/// facts table names a field by it, and [`field`] reads the field as that type.
macro_rules! field_at {
    ($options:ty, $($field:ident).+ : $t:ty) => {{
        const _: fn(&$options) -> $t = |options| options.$($field).+;
        core::mem::offset_of!($options, $($field).+)
    }};
}

pub(crate) use field_at;

/// The field at `offset` of the options `options` points at.
///
/// # Safety
/// `options` points at a live options struct whose field at `offset` is a `T`, as a facts
/// table's [`field_at`] states it.
#[inline]
pub(crate) unsafe fn field<T: Copy>(options: *const core::ffi::c_void, offset: usize) -> T {
    // SAFETY: the caller's: the offset is a field of type `T` in the struct `options` points at.
    unsafe { options.cast::<u8>().add(offset).cast::<T>().read() }
}

/// The bytes a default door leaves in a struct of its type that held `0xAA` in every byte, so a
/// test sees a byte the door did not write. In test builds alone.
///
/// # Safety
/// `door` fills the `T` it is handed, as pico's `*_options_default` doors do.
#[cfg(test)]
pub(crate) unsafe fn filled<T>(door: impl FnOnce(*mut T)) -> std::vec::Vec<u8> {
    let mut options = core::mem::MaybeUninit::<T>::uninit();
    let size = core::mem::size_of::<T>();
    // SAFETY: every byte of the struct is written before the door runs and read as bytes after it,
    // and the door is the caller's.
    unsafe {
        options.as_mut_ptr().cast::<u8>().write_bytes(0xAA, size);
        door(options.as_mut_ptr());
        core::slice::from_raw_parts(options.as_ptr().cast::<u8>(), size).to_vec()
    }
}

/// The bytes of `value`, which a test builds from a zeroed struct so its padding is zero. In test
/// builds alone.
#[cfg(test)]
pub(crate) fn bytes_of<T>(value: &T) -> std::vec::Vec<u8> {
    // SAFETY: `value` is a live `T`, read as its bytes for its size.
    unsafe {
        core::slice::from_raw_parts(
            core::ptr::from_ref(value).cast::<u8>(),
            core::mem::size_of::<T>(),
        )
    }
    .to_vec()
}

/// Write `value` into the field at `offset` of the options `options` points at.
///
/// # Safety
/// `options` points at a live, writable options struct whose field at `offset` is a `T`, as a
/// facts table's [`field_at`] states it.
#[inline]
pub(crate) unsafe fn set_field<T: Copy>(options: *mut core::ffi::c_void, offset: usize, value: T) {
    // SAFETY: the caller's: the offset is a writable field of type `T` in the struct at `options`.
    unsafe { options.cast::<u8>().add(offset).cast::<T>().write(value) }
}
