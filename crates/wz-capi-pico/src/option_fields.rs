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
//! (`field_at!`), read where they lie ([`field`]), so the family's one body reads every struct the
//! same way and no door holds a reader of its own. What a default writes into one is its row's
//! (`crate::option_defaults`).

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

/// The bytes of a `T` zeroed where it lies and given its fields by `fill`. Its padding stays
/// zero only if the struct is never moved: a struct of two scalars is moved as the pair, which
/// leaves the bytes between them as they were, so the struct is built on the heap. In test
/// builds alone.
///
/// # Safety
/// A `T` of zero bytes is a valid one.
#[cfg(test)]
pub(crate) unsafe fn zeroed_with<T>(fill: impl FnOnce(&mut T)) -> std::vec::Vec<u8> {
    let mut held = std::boxed::Box::<T>::new_zeroed();
    // SAFETY: the caller's: the zeroed `T` is a valid one.
    fill(unsafe { held.assume_init_mut() });
    // SAFETY: every byte of `held` was zeroed, then written by `fill` alone.
    unsafe { core::slice::from_raw_parts(held.as_ptr().cast::<u8>(), core::mem::size_of::<T>()) }
        .to_vec()
}
