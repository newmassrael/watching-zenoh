// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The handle word of a wz door's owned value and the readers of its arguments: a value boxed
//! behind its lock, found behind the word a program holds, and let go once. The pico ABI's doors
//! take these through `crate::e2e`; the zenoh-c ABI's transfer endpoint, whose body is the pico
//! ABI's, takes this file in by `#[path]` (`wz-capi-c`'s `handle_word`), so both libraries box,
//! find and let go of an endpoint the same way.

use alloc::boxed::Box;
use core::ffi::{c_char, c_void, CStr};

use wz_host_sync::{Mutex, MutexGuard};

/// A NUL-terminated UTF-8 argument; `None` when it is not UTF-8.
///
/// # Safety
/// `text` is a valid C string.
pub(crate) unsafe fn utf8_arg<'a>(text: *const c_char) -> Option<&'a str> {
    CStr::from_ptr(text).to_str().ok()
}

/// A byte argument as a slice.
///
/// # Safety
/// `bytes` is readable for `len` bytes when `len` is not 0, and non-null then.
pub(crate) unsafe fn bytes_arg<'a>(bytes: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(bytes, len)
    }
}

/// The lock, taken as a panic left it: a panic inside a call was caught at the door, and the state
/// behind the lock moves only once a call has succeeded.
pub(crate) fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock()
}

/// The value behind a loaned handle; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `handle` is null or points at a handle word these modules wrote, whose value is null or a live
/// `Mutex<T>` they boxed.
pub(crate) unsafe fn behind<'a, T>(handle: *const *mut c_void) -> Option<&'a Mutex<T>> {
    if handle.is_null() {
        return None;
    }
    let value = *handle;
    if value.is_null() {
        return None;
    }
    Some(&*value.cast::<Mutex<T>>())
}

/// Box a value behind a handle word, made where it stays: `make` writes it in the place it is
/// handed, part by part, so a value of many parts is never whole in a frame on its way into the
/// box. The handle is the one [`free_held`] frees.
///
/// # Safety
/// `make` writes a whole `T` at the place it is handed before it returns.
#[cfg(feature = "transfer-endpoint")]
pub(crate) unsafe fn adopt_in<T>(make: impl FnOnce(*mut T)) -> *mut c_void {
    let at = core::ptr::NonNull::from(Box::leak(Box::<Mutex<T>>::new_uninit())).cast::<Mutex<T>>();
    // SAFETY: `at` is a box of its own, valid for writes of a `Mutex<T>` and aligned for it, and
    // nothing else reaches it; its value is written by `make` (the caller's contract) before the
    // handle is handed out.
    unsafe { make(Mutex::init_lock_at(at).as_ptr()) };
    at.as_ptr().cast::<c_void>()
}

/// Let go of the `Mutex<T>` a live handle of these modules holds: the release their owned types'
/// facts name, which the rule's one drop body runs.
///
/// # Safety
/// `handle` is a live `Mutex<T>` these modules boxed, let go of once.
pub(crate) unsafe fn free_held<T>(handle: *mut c_void) {
    drop(Box::from_raw(handle.cast::<Mutex<T>>()));
}
