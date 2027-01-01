// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The boundary helpers every library of the pico C ABI compiles for itself: the panic guard of an
//! export and the pointer a program asserts may move across threads.
//!
//! They hold no state of the core, so the additional library (`wz-capi-pico-ext`, the doors of the
//! additional features built apart from the core) compiles this file in its own `ffi` module, and
//! a door names `crate::ffi::guarded` in either library. What else `ffi` holds (the in-callback
//! mark, the closures' release latches) is the core's state, which the additional library reaches
//! through the extension interface instead.

use crate::result::ZResult;

/// Run `body`: a plain call in every build. A panic aborts at the C boundary (the owner's panic
/// policy for the C libraries, as zenoh-pico is C and upstream zenoh's release profile aborts):
/// without `std` the panic handler stops the program, and with it a panic that reaches an
/// `extern "C"` frame aborts there, as a Rust function of the C ABI cannot unwind. So no export
/// carries a landing pad, and a panic is a defect the no-panic gate finds, never an error code.
/// The answer is always `Some`; the `Option` is the shape its callers read.
#[inline(always)]
pub(crate) fn catch<R>(body: impl FnOnce() -> R) -> Option<R> {
    Some(body())
}

/// Run an export body that returns a status code. It has no fallback answer, as no body stops
/// short of its end: [`catch`] is a plain call and a panic aborts.
#[inline(always)]
pub(crate) fn guarded<F>(body: F) -> ZResult
where
    F: FnOnce() -> ZResult,
{
    body()
}

/// Call an export as a step of another call: what it is refused for is told of that one, where that
/// one answers the same code, and is no failure of its own.
#[inline(always)]
pub(crate) fn step(call: impl FnOnce() -> ZResult) -> ZResult {
    call()
}

/// Call an export whose answer is not the program's, whatever it is: its refusal is no call's.
#[inline(always)]
pub(crate) fn aside(call: impl FnOnce() -> ZResult) -> ZResult {
    call()
}

/// Run an export body returning a value (e.g. a `usize` length), as [`guarded`] does.
#[inline(always)]
pub(crate) fn guard_val<F, T>(body: F) -> T
where
    F: FnOnce() -> T,
{
    body()
}

/// Write the one value a door reads to `out` (rule E4), zero on every error: `Z_OK`; `Z_ERR_NULL` for a
/// null `out`; the code that says why there is none.
///
/// # Safety
/// `out` is null or writable.
// Which library names it is its doors' choice.
#[allow(dead_code)]
pub(crate) unsafe fn value_into<T: Default>(out: *mut T, value: Result<T, ZResult>) -> ZResult {
    if out.is_null() {
        return crate::result::Z_ERR_NULL;
    }
    let (value, code) = match value {
        Ok(value) => (value, crate::result::Z_OK),
        Err(code) => (T::default(), code),
    };
    // SAFETY: the caller's.
    unsafe { out.write(value) };
    code
}

/// Write a storage's `size` to `out` as [`value_into`] does: the code of a storage that has none;
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY` for no size, a size past the address space.
///
/// # Safety
/// `out` is null or writable.
// Which library names it is its doors' choice.
#[allow(dead_code)]
pub(crate) unsafe fn size_into(out: *mut usize, size: Result<Option<usize>, ZResult>) -> ZResult {
    let size = size.and_then(|size| size.ok_or(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY));
    // SAFETY: the caller's.
    unsafe { value_into(out, size) }
}

/// `Z_EINVAL`, the answer of an export over `len` bytes of the program's of which it takes `need`. The
/// core's library tells the two to the thread's record of why a call failed, where it keeps one.
// Which library names it is its doors' choice.
#[allow(dead_code)]
#[inline(always)]
pub(crate) fn short_storage(need: usize, len: usize) -> ZResult {
    let _ = (need, len);
    crate::result::Z_EINVAL
}

/// A raw C pointer the caller has asserted is safe to move across threads.
///
/// Used for a subscriber callback's `context`: pico's contract is that the
/// callback and its `drop` never run concurrently, and the C side owns the
/// pointee. Wrapping it lets the wz drive loop (a worker thread) invoke the
/// callback. This is an FFI trust boundary — the safety obligation lives
/// with the C caller, exactly as it does in zenoh-pico.
#[derive(Clone, Copy)]
pub(crate) struct SendPtr(pub(crate) *mut core::ffi::c_void);

// SAFETY: the pico closure ABI contract makes the C `context` single-owner
// and non-aliased across the call/drop lifecycle; moving the opaque pointer
// to the drive thread is what a native pico read task already does.
unsafe impl Send for SendPtr {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boundary is a plain call in every build: a body runs once and its value is answered,
    /// through the guards too. Turned red by a catch or a guard that drops the value or runs the
    /// body twice.
    #[test]
    fn a_body_runs_once_and_is_answered_with_its_value() {
        let mut runs = 0u8;
        assert_eq!(
            catch(|| {
                runs += 1;
                7u8
            }),
            Some(7)
        );
        assert_eq!(runs, 1);
        assert_eq!(
            guard_val(|| {
                runs += 1;
                5u8
            }),
            5
        );
        assert_eq!(runs, 2);
        assert_eq!(guarded(|| crate::result::Z_OK), crate::result::Z_OK);
        assert_eq!(guarded(|| 3), 3);
    }

    /// A size call answers the size, or 0 with the code of why there is none, and names a null
    /// `out` before either. Turned red by a refusal that leaves what `out` held, or a null written.
    #[test]
    fn a_size_is_written_and_none_is_zero_with_its_code() {
        use crate::result::{Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};
        for (size, code, written) in [
            (Ok(Some(7)), Z_OK, 7),
            (Ok(None), Z_ERR_SYSTEM_OUT_OF_MEMORY, 0),
            (Err(Z_EINVAL), Z_EINVAL, 0),
        ] {
            let mut out = usize::MAX;
            // SAFETY: a writable count, or null.
            unsafe {
                assert_eq!(size_into(&mut out, size), code);
                assert_eq!(size_into(core::ptr::null_mut(), size), Z_ERR_NULL);
            }
            assert_eq!(out, written);
        }
    }
}
