// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The handle word of a wz door's owned value and the readers of its arguments: a value boxed
//! behind its lock, found behind the word a program holds, and let go once. The pico ABI's doors
//! take these through `crate::e2e`; the zenoh-c ABI's transfer endpoint, whose body is the pico
//! ABI's, takes this file in by `#[path]` (`wz-capi-c`'s `handle_word`), so both libraries box,
//! find and let go of an endpoint the same way.

use alloc::boxed::Box;
use core::ffi::{c_char, c_void, CStr};
#[cfg(feature = "transfer-endpoint")]
use core::mem::MaybeUninit;

use wz_host_sync::{ThreadsMutex, ThreadsMutexGuard};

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

/// The lock, one of threads in every build: a handle is called from any of the program's threads, in
/// a build of one thread too. It is taken as a panic left it: a panic inside a call was caught at
/// the door, and the state behind the lock moves only once a call has succeeded.
pub(crate) fn locked<T>(value: &ThreadsMutex<T>) -> ThreadsMutexGuard<'_, T> {
    value.lock()
}

/// The value behind a loaned handle; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `handle` is null or points at a handle word these modules wrote, whose value is null or a live
/// `ThreadsMutex<T>` they boxed.
pub(crate) unsafe fn behind<'a, T>(handle: *const *mut c_void) -> Option<&'a ThreadsMutex<T>> {
    if handle.is_null() {
        return None;
    }
    let value = *handle;
    if value.is_null() {
        return None;
    }
    Some(&*value.cast::<ThreadsMutex<T>>())
}

/// Box a value behind a handle word, made where it stays: `make` writes it in the place it is
/// handed, part by part, so a value of many parts is never whole in a frame on its way into the
/// box. The handle is the one [`free_held`] frees; `None`, `make` not run, where the heap has no
/// room for the box.
///
/// # Safety
/// `make` writes a whole `T` at the place it is handed before it returns.
#[cfg(feature = "transfer-endpoint")]
pub(crate) unsafe fn adopt_in<T>(make: impl FnOnce(*mut T)) -> Option<*mut c_void> {
    let place = wz_session_core::bounded::heap_box(MaybeUninit::<ThreadsMutex<T>>::uninit).ok()?;
    let at = core::ptr::NonNull::from(Box::leak(place)).cast::<ThreadsMutex<T>>();
    // SAFETY: `at` is a box of its own, valid for writes of a `ThreadsMutex<T>` and aligned for it,
    // and nothing else reaches it; its value is written by `make` (the caller's contract) before the
    // handle is handed out.
    unsafe { make(ThreadsMutex::init_lock_at(at).as_ptr()) };
    Some(at.as_ptr().cast::<c_void>())
}

/// Let go of the `ThreadsMutex<T>` a live handle of these modules holds: the release their owned
/// types' facts name, which the rule's one drop body runs.
///
/// # Safety
/// `handle` is a live `ThreadsMutex<T>` these modules boxed, let go of once.
pub(crate) unsafe fn free_held<T>(handle: *mut c_void) {
    drop(Box::from_raw(handle.cast::<ThreadsMutex<T>>()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// A value that counts its drops.
    struct Counted<'a> {
        value: u32,
        drops: &'a AtomicUsize,
    }

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A value boxed behind a handle word is found through the word, keeps what is written behind
    /// its lock, and is dropped once when it is let go of. Turned red by a `behind` that reads the
    /// word for the value, or a `free_held` that leaves the value undropped.
    #[test]
    fn a_boxed_value_is_found_behind_its_word_until_it_is_let_go() {
        let drops = AtomicUsize::new(0);
        let word: *mut c_void = Box::into_raw(Box::new(ThreadsMutex::for_threads(Counted {
            value: 7,
            drops: &drops,
        })))
        .cast();
        // SAFETY: `word` holds the live `ThreadsMutex<Counted>` boxed above, let go of once, last.
        unsafe {
            locked(behind::<Counted<'_>>(&word).expect("a live value")).value += 1;
            let found = behind::<Counted<'_>>(&word).expect("a live value");
            assert_eq!(locked(found).value, 8);
            assert_eq!(drops.load(Ordering::SeqCst), 0);
            free_held::<Counted<'_>>(word);
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    /// A value made where it stays is the one its handle finds, whole, and `free_held` drops it as
    /// it does any other. Turned red by a `make` handed another place than the lock's own.
    #[cfg(feature = "transfer-endpoint")]
    #[test]
    fn a_value_made_in_its_box_is_the_one_its_handle_finds() {
        let drops = AtomicUsize::new(0);
        // SAFETY: `make` writes the whole value at the place it is handed, and the handle is let
        // go of once, last.
        unsafe {
            let word = adopt_in(|at: *mut Counted<'_>| {
                at.write(Counted {
                    value: 40,
                    drops: &drops,
                });
            })
            .expect("room for the box");
            assert_eq!(
                locked(behind::<Counted<'_>>(&word).expect("a live value")).value,
                40
            );
            free_held::<Counted<'_>>(word);
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    /// Neither a null pointer to a word nor the gravestone names a value. Turned red by a
    /// `behind` that reads through either.
    #[test]
    fn nothing_is_behind_a_null_pointer_or_the_gravestone() {
        let gravestone: *mut c_void = core::ptr::null_mut();
        // SAFETY: null, and a word whose value is null.
        unsafe {
            assert!(behind::<u32>(core::ptr::null()).is_none());
            assert!(behind::<u32>(&gravestone).is_none());
        }
    }

    /// A byte argument of no length is empty whatever its pointer, a null one among them, and a
    /// text argument that is not UTF-8 is none. Turned red by a slice made of a null pointer.
    #[test]
    fn the_arguments_are_read_as_far_as_they_go() {
        let bytes = [1u8, 2, 3];
        // SAFETY: `bytes` is readable for the length given, and each text ends with its NUL.
        unsafe {
            assert_eq!(bytes_arg(core::ptr::null(), 0), &[0u8; 0]);
            assert_eq!(bytes_arg(bytes.as_ptr(), 2), &[1, 2]);
            assert_eq!(utf8_arg(c"key".as_ptr()), Some("key"));
            assert_eq!(utf8_arg(c"\xff".as_ptr()), None);
        }
    }
}
