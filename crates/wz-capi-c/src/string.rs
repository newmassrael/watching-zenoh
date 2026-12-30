// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The string family — owned, view, and the loaned shape both of them cast to.
//!
//! ## One repr, because upstream's loans are pointer casts
//!
//! `z_string_loan` takes a `z_owned_string_t*` and `z_view_string_loan` takes a
//! `z_view_string_t*`, and both return the SAME `const z_loaned_string_t*`. In
//! zenoh-c those are casts, so an owned string and a view string are already
//! required to be readable as one loaned shape. [`StringRepr`](crate::abi::StringRepr)
//! makes that a single definition here rather than three layouts that agree by
//! coincidence — the accessors then have exactly one thing to read.
//!
//! The only difference between the two is the `owned` slot: a leaked
//! `Box<Vec<u8>>` for the owned string, null for the view. `z_string_drop` frees
//! whatever is there and a view therefore drops to a no-op, which is upstream's
//! behaviour and not a shortcut.
//!
//! ## The buffer is NUL-terminated even though the contract does not ask
//!
//! zenoh-c documents these as *non-null-terminated* and pairs `z_string_data`
//! with `z_string_len` — `z_sub.c` prints with `%.*s`. wz appends a NUL anyway
//! and keeps it OUT of `len`. That is a strict superset: a caller honouring the
//! documented contract cannot observe it, and a caller who reaches for `printf
//! ("%s")` gets a terminated buffer instead of a read past the end.

use std::ffi::c_char;

use crate::abi::{z_loaned_string_t, z_moved_string_t, z_owned_string_t, z_view_string_t, Handle};
use crate::ffi::{guard_val, guarded};
use crate::result::{ZResult, Z_EINVAL, Z_OK};
use wz_session_core::bounded::{heap_box, heap_copy, heap_rows, push_heap_bytes, CapacityFull};

/// Build an OWNED string from bytes, taking a copy the caller then owns, or the refusal of the heap
/// when it has no room for the copy.
///
/// The trailing NUL is appended here and excluded from `len` (see the module
/// note), so every owned string this crate mints is terminated. The empty string's is the image's
/// own, so that string takes no memory and its drop gives none back.
pub(crate) fn owned_string_from(bytes: &[u8]) -> Result<z_owned_string_t, CapacityFull<()>> {
    if bytes.is_empty() {
        return Ok(z_owned_string_t {
            ptr: c"".as_ptr().cast(),
            ..null_string()
        });
    }
    // The text and its NUL in one block, taken once.
    let mut buf = heap_rows(bytes.len().saturating_add(1))?;
    push_heap_bytes(&mut buf, bytes)?;
    owned_string_in(buf)
}

/// Write a copy of `bytes` as the owned string `out`: `Z_OK`, or `full`, the code of the door for a
/// heap with no room for it, `out` then the null string.
///
/// # Safety
/// `out` is writable for a `z_owned_string_t`, and what it holds is not owed a drop.
pub(crate) unsafe fn copy_into(out: *mut z_owned_string_t, bytes: &[u8], full: ZResult) -> ZResult {
    let (copy, code) = match owned_string_from(bytes) {
        Ok(copy) => (copy, Z_OK),
        Err(CapacityFull(())) => (null_string(), full),
    };
    // SAFETY: the caller's contract.
    unsafe { *out = copy };
    code
}

/// An OWNED string that takes `text` as its buffer, or the refusal of the heap when it has no
/// room for the trailing NUL [`owned_string_from`] appends too.
pub(crate) fn owned_string_of(text: String) -> Result<z_owned_string_t, CapacityFull<()>> {
    owned_string_in(text.into_bytes())
}

/// An OWNED string that takes `buf` as its buffer, as [`owned_string_of`] does.
fn owned_string_in(mut buf: Vec<u8>) -> Result<z_owned_string_t, CapacityFull<()>> {
    if buf.is_empty() {
        return owned_string_from(&[]);
    }
    let len = buf.len();
    push_heap_bytes(&mut buf, &[0])?;
    let boxed = heap_box(|| buf)?;
    let ptr = boxed.as_ptr();
    Ok(z_owned_string_t {
        ptr,
        len,
        owned: Box::into_raw(boxed) as Handle,
        _pad: 0,
    })
}

/// Build a VIEW string borrowing `text`, which must outlive every use of it.
pub(crate) fn view_string_over(text: &str) -> z_view_string_t {
    z_view_string_t {
        ptr: text.as_ptr(),
        len: text.len(),
        owned: std::ptr::null_mut(),
        _pad: 0,
    }
}

/// The bytes behind a loaned string, or `None` for a gravestone.
///
/// # Safety
/// `this_` must be null or a valid loaned string.
unsafe fn string_bytes<'a>(this_: *const z_loaned_string_t) -> Option<&'a [u8]> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let (ptr, len) = unsafe { ((*this_).ptr, (*this_).len) };
    if ptr.is_null() {
        return None;
    }
    // SAFETY: `ptr`/`len` describe a buffer this crate minted (owned) or a
    // caller-provided borrow whose lifetime is the caller's obligation.
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// The string's bytes as a `const char*` (zenoh-c `z_string_data`).
///
/// # Safety
/// `this_` must be null or a valid loaned string.
#[no_mangle]
pub unsafe extern "C" fn z_string_data(this_: *const z_loaned_string_t) -> *const c_char {
    guard_val(std::ptr::null(), || {
        if this_.is_null() {
            return std::ptr::null();
        }
        // SAFETY: the caller's contract.
        unsafe { (*this_).ptr as *const c_char }
    })
}

/// The string's length in bytes, excluding wz's trailing NUL (zenoh-c
/// `z_string_len`).
///
/// # Safety
/// `this_` must be null or a valid loaned string.
#[no_mangle]
pub unsafe extern "C" fn z_string_len(this_: *const z_loaned_string_t) -> usize {
    guard_val(0, || {
        // SAFETY: the caller's contract, delegated.
        unsafe { string_bytes(this_) }.map_or(0, <[u8]>::len)
    })
}

/// Borrow an owned string (zenoh-c `z_string_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned string.
#[no_mangle]
pub unsafe extern "C" fn z_string_loan(this_: *const z_owned_string_t) -> *const z_loaned_string_t {
    this_
}

/// Borrow a view string (zenoh-c `z_view_string_loan`).
///
/// # Safety
/// `this_` must be null or a valid view string.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_loan(
    this_: *const z_view_string_t,
) -> *const z_loaned_string_t {
    this_
}

/// Free an owned string and reset it to its gravestone (zenoh-c
/// `z_string_drop`).
///
/// A VIEW string reaching here has a null `owned` slot and drops to a no-op,
/// which is upstream's behaviour: a view never owned the bytes.
///
/// # Safety
/// `this_` must be null or a valid moved string.
#[no_mangle]
pub unsafe extern "C" fn z_string_drop(this_: *mut z_moved_string_t) {
    crate::abi::owned_row!(
        drop z_owned_string_t,
        z_moved_string_t,
        z_internal_string_null,
        z_internal_string_check,
        z_string_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live `owned` is a leaked `Box<Vec<u8>>`.
        unsafe { crate::abi::retire(this_, |v| drop(Box::from_raw(v.owned as *mut Vec<u8>))) };
        Z_OK
    });
}

/// Build an owned string by TAKING OWNERSHIP of a caller buffer (zenoh-c
/// `z_string_from_str`).
///
/// wz copies the bytes and then invokes the caller's `drop` IMMEDIATELY, on
/// every path including the failure ones — the same unconditional-transfer rule
/// [`crate::bytes::z_bytes_from_buf`] records. A path that skipped it would leak
/// the caller's buffer, a divergence visible only in their code.
///
/// A heap with no room for the copy is `Z_EINVAL`, with the null string.
///
/// `z_bytes.c` passes `NULL, NULL` for the pair, which is upstream's "the string
/// is static, there is nothing to free".
///
/// # Safety
/// `this_` must be null or valid and writable; `str_` must be null or
/// NUL-terminated; `drop` must be null or a valid C function pointer, and owns
/// `str_` after this call.
#[no_mangle]
pub unsafe extern "C" fn z_string_from_str(
    this_: *mut z_owned_string_t,
    str_: *mut c_char,
    drop: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void)>,
    context: *mut std::ffi::c_void,
) -> ZResult {
    let rc = guarded(|| {
        if this_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_string_t::null_value() };
        if str_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: the caller's contract — NUL-terminated.
        let bytes = unsafe { std::ffi::CStr::from_ptr(str_) }.to_bytes();
        // SAFETY: as above.
        unsafe { copy_into(this_, bytes, Z_EINVAL) }
    });
    // UNCONDITIONAL, and outside the `guarded` body so it runs on the error
    // returns above too.
    if let Some(free) = drop {
        // SAFETY: upstream's contract — the deleter owns `str_` from here, and
        // an unwind across the C boundary is UB, so it is caught.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            free(str_ as *mut std::ffi::c_void, context);
        }));
    }
    rc
}

// --- R311y568: the two cross-module readers `crate::bytes` needs -------------

/// The bytes behind a loaned string, for a consumer outside this module.
///
/// EXCLUDES wz's trailing NUL (it is not in `len`), so a payload built from one
/// carries the text and not the terminator.
///
/// # Safety
/// As [`string_bytes`].
pub(crate) unsafe fn loaned_string_bytes<'a>(this_: *const z_loaned_string_t) -> Option<&'a [u8]> {
    // SAFETY: the caller's contract, delegated.
    unsafe { string_bytes(this_) }
}

/// CONSUME a moved string: take its bytes, gravestone the caller's slot, and
/// free the buffer when it was owned. The bytes of a string this crate minted are the ones it lay
/// in; those of one that only lends them are copied, and a heap with no room for the copy is the
/// refusal, the string taken all the same.
///
/// The string twin of [`crate::slice::take_moved_slice`]; see there for why a
/// `z_moved_*` parameter must be taken rather than read.
///
/// # Safety
/// `moved` must be null, or a valid, writable moved string.
pub(crate) unsafe fn take_moved_string(
    moved: *mut z_moved_string_t,
) -> Result<Option<Vec<u8>>, CapacityFull<()>> {
    // SAFETY: the caller's contract.
    let Some(z_owned_string_t {
        ptr, len, owned, ..
    }) = (unsafe { crate::abi::take(moved) })
    else {
        return Ok(None);
    };
    if ptr.is_null() {
        return Ok(None);
    }
    if owned.is_null() {
        // SAFETY: `ptr`/`len` describe a live buffer per the caller's contract.
        let lent = unsafe { std::slice::from_raw_parts(ptr, len) };
        return heap_copy(lent).map(Some).ok_or(CapacityFull(()));
    }
    // SAFETY: a live `Box<Vec<u8>>` this crate leaked in `owned_string_in`, which holds the text
    // and its NUL.
    let mut bytes = *unsafe { Box::from_raw(owned as *mut Vec<u8>) };
    bytes.truncate(len);
    Ok(Some(bytes))
}

// --- R311y564: the rest of upstream's string surface ------------------------

/// The GRAVESTONE owned string — a null buffer, which is what
/// `z_internal_string_check` reads as absent.
///
/// Distinct from an EMPTY string, which upstream's `z_string_empty` produces
/// and which checks as PRESENT. Two different states, and a C program that
/// tests one for the other gets the wrong answer, so both are constructed
/// explicitly rather than by zeroing.
pub(crate) fn null_string() -> z_owned_string_t {
    z_owned_string_t {
        ptr: std::ptr::null(),
        len: 0,
        owned: std::ptr::null_mut(),
        _pad: 0,
    }
}

/// Write the gravestone into the caller's refusal slot, when it gave one: what a wz-own door that
/// tells why it refuses leaves there before it acts.
///
/// # Safety
/// `out` is null or writable for a `z_owned_string_t`.
#[cfg(any(feature = "segment-sender", feature = "transfer-endpoint"))]
pub(crate) unsafe fn clear_refusal(out: *mut z_owned_string_t) {
    if !out.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *out = null_string() };
    }
}

/// Tell the caller's refusal by `rule`, a sentence of the image, when it gave a slot for one: an
/// owned string of this ABI has bytes of its own, so it holds a copy.
///
/// # Safety
/// `out` is null or writable for a `z_owned_string_t`.
#[cfg(feature = "transfer-endpoint")]
pub(crate) unsafe fn tell_refusal(out: *mut z_owned_string_t, rule: &'static std::ffi::CStr) {
    // SAFETY: the caller's contract.
    unsafe { put_refusal(out, rule.to_bytes()) };
}

/// Write `text` as the caller's refusal, when it gave a slot for one: an owned string the program
/// drops with `z_string_drop`.
///
/// # Safety
/// `out` is null or writable for a `z_owned_string_t`.
#[cfg(feature = "transfer-endpoint")]
pub(crate) unsafe fn write_refusal(out: *mut z_owned_string_t, text: &str) {
    // SAFETY: the caller's contract.
    unsafe { put_refusal(out, text.as_bytes()) };
}

/// Write `text`, the reason the door made, as the caller's refusal when it gave a slot for one. A
/// reason the heap has no room for leaves the slot null, and the door answers its code all the
/// same.
///
/// # Safety
/// `out` is null or writable for a `z_owned_string_t`.
#[cfg(feature = "segment-sender")]
pub(crate) unsafe fn give_refusal(
    out: *mut z_owned_string_t,
    text: Result<String, CapacityFull<()>>,
) {
    if out.is_null() {
        return;
    }
    // SAFETY: the caller's contract.
    unsafe {
        *out = text
            .and_then(owned_string_of)
            .unwrap_or_else(|_| null_string())
    };
}

/// Copy a refusal's reason into the caller's slot, when it gave one. A slot no copy could be made
/// for is left null, and the door answers its code all the same.
///
/// # Safety
/// `out` is null or writable for a `z_owned_string_t`.
#[cfg(feature = "transfer-endpoint")]
unsafe fn put_refusal(out: *mut z_owned_string_t, reason: &[u8]) {
    if out.is_null() {
        return;
    }
    // SAFETY: the caller's contract; the door's code is its refusal's own, whatever is told.
    let _ = unsafe { copy_into(out, reason, Z_OK) };
}

/// Construct an EMPTY owned string (zenoh-c `z_string_empty`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_string_empty(this_: *mut z_owned_string_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract. Empty rather than gravestoned: an
        // empty string CHECKS, and `owned_string_from` gives it the NUL that makes
        // `z_string_data` a valid `const char*`; it takes no memory, so none is refused.
        let _ = unsafe { copy_into(this_, b"", Z_EINVAL) };
    }
}

/// `true` iff the loaned string has zero length (zenoh-c `z_string_is_empty`).
///
/// A gravestone reads as empty, which is upstream's behaviour and the reason
/// this is not the negation of `z_internal_string_check`.
///
/// # Safety
/// `this_` must be null or a valid loaned string.
#[no_mangle]
pub unsafe extern "C" fn z_string_is_empty(this_: *const z_loaned_string_t) -> bool {
    guard_val(true, || {
        // SAFETY: the caller's contract.
        unsafe { string_bytes(this_) }.is_none_or(<[u8]>::is_empty)
    })
}

/// Copy a NUL-terminated string into an owned one (zenoh-c
/// `z_string_copy_from_str`). A heap with no room for the copy is `Z_EINVAL`, with the null string.
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_string_copy_from_str(
    this_: *mut z_owned_string_t,
    str_: *const c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = null_string() };
        if str_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: as above.
        let bytes = unsafe { std::ffi::CStr::from_ptr(str_) }.to_bytes();
        // SAFETY: the caller's contract.
        unsafe { copy_into(this_, bytes, Z_EINVAL) }
    })
}

/// Copy `len` bytes into an owned string (zenoh-c `z_string_copy_from_substr`). A heap with no
/// room for the copy is `Z_EINVAL`, with the null string.
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_string_copy_from_substr(
    this_: *mut z_owned_string_t,
    str_: *const c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = null_string() };
        if str_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: as above — `len` readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(str_.cast::<u8>(), len) };
        // SAFETY: the caller's contract.
        unsafe { copy_into(this_, bytes, Z_EINVAL) }
    })
}

/// Deep-copy a string (zenoh-c `z_string_clone`). A heap with no room for the copy leaves the null
/// string.
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a valid loaned
/// string.
#[no_mangle]
pub unsafe extern "C" fn z_string_clone(
    dst: *mut z_owned_string_t,
    this_: *const z_loaned_string_t,
) {
    guard_val((), || {
        if dst.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *dst = null_string() };
        // SAFETY: as above.
        let Some(bytes) = (unsafe { string_bytes(this_) }) else {
            return;
        };
        // SAFETY: the caller's contract. The door answers nothing: a heap with no room for the copy
        // leaves the null string written above.
        let _ = unsafe { copy_into(dst, bytes, Z_EINVAL) };
    });
}

/// View a string's bytes as a slice (zenoh-c `z_string_as_slice`).
///
/// A POINTER CAST, not a copy. The two types have the same `(ptr, len, owned)`
/// prefix here, which is what makes the borrow free — and it is also why the
/// returned slice must never be dropped: it does not own the buffer, the string
/// does.
///
/// # Safety
/// `this_` must be null or a valid loaned string.
#[no_mangle]
pub unsafe extern "C" fn z_string_as_slice(
    this_: *const z_loaned_string_t,
) -> *const crate::abi::z_loaned_slice_t {
    this_ as *const crate::abi::z_loaned_slice_t
}

/// `true` iff the owned string holds a buffer (zenoh-c
/// `z_internal_string_check`).
///
/// # Safety
/// `this_` must be null or a valid owned string.
#[no_mangle]
pub unsafe extern "C" fn z_internal_string_check(this_: *const z_owned_string_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).ptr }.is_null()
    })
}

/// Gravestone an owned string (zenoh-c `z_internal_string_null`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_string_null(this_: *mut z_owned_string_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = null_string() };
    }
}

/// Gravestone a view string (zenoh-c `z_view_string_empty`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_empty(this_: *mut z_view_string_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = view_string_over("") };
    }
}

/// `true` iff the view string is empty (zenoh-c `z_view_string_is_empty`).
///
/// # Safety
/// `this_` must be null or a valid view string.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_is_empty(this_: *const z_view_string_t) -> bool {
    guard_val(true, || {
        // SAFETY: the caller's contract — the two types share a footprint.
        unsafe { z_string_is_empty(this_ as *const z_loaned_string_t) }
    })
}

/// Build a view string ALIASING a NUL-terminated buffer (zenoh-c
/// `z_view_string_from_str`).
///
/// The caller keeps the buffer alive; nothing is copied, which is the whole
/// point of the view family.
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be null or NUL-terminated
/// and must outlive every use of the view.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_from_str(
    this_: *mut z_view_string_t,
    str_: *const c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = view_string_over("") };
        if str_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: as above.
        let bytes = unsafe { std::ffi::CStr::from_ptr(str_) }.to_bytes();
        unsafe {
            *this_ = z_view_string_t {
                ptr: bytes.as_ptr(),
                len: bytes.len(),
                owned: std::ptr::null_mut(),
                _pad: 0,
            }
        };
        Z_OK
    })
}

/// The counted form of [`z_view_string_from_str`] (zenoh-c
/// `z_view_string_from_substr`).
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be null or point at `len`
/// readable bytes that outlive every use of the view.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_from_substr(
    this_: *mut z_view_string_t,
    str_: *const c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = view_string_over("") };
        if str_.is_null() {
            return crate::result::Z_ENULL;
        }
        // SAFETY: as above.
        unsafe {
            *this_ = z_view_string_t {
                ptr: str_.cast::<u8>(),
                len,
                owned: std::ptr::null_mut(),
                _pad: 0,
            }
        };
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_ENULL;
    use wz_host_test_support::heap_count::refused_at;

    /// How many allocations `door` asks for, each refused alone in a call of its own that answers
    /// `code` and leaves the null string, and the call no refusal reaches answering `Z_OK` with
    /// `text`.
    fn each_refused(
        code: ZResult,
        text: &[u8],
        door: impl Fn(*mut z_owned_string_t) -> ZResult,
    ) -> usize {
        for given in 0.. {
            let mut made = null_string();
            let (answer, reached) = refused_at(given, || door(&mut made));
            // SAFETY: a local slot, null or holding a string the door made, let go of once.
            unsafe {
                let told = string_bytes(z_string_loan(&made)).map(<[u8]>::to_vec);
                z_string_drop(core::ptr::from_mut(&mut made).cast());
                if !reached {
                    assert_eq!((answer, told.as_deref()), (Z_OK, Some(text)));
                    return given;
                }
                assert_eq!((answer, told), (code, None), "allocation {given}");
            }
        }
        unreachable!("a call asks for a bounded number of blocks")
    }

    /// The doors that copy a text answer a full heap and leave the null string, and one that
    /// answers nothing leaves it alone. Turned red by a copy that ends the program.
    #[test]
    fn a_full_heap_is_answered_by_the_doors_that_copy_a_text() {
        let text = c"tcp/192.0.2.1:7447";
        let bytes = text.to_bytes();
        // SAFETY: the texts stand for the test, and each slot is the helper's own.
        unsafe {
            assert!(
                each_refused(Z_EINVAL, bytes, |made| {
                    z_string_copy_from_str(made, text.as_ptr())
                }) > 0
            );
            assert!(
                each_refused(Z_EINVAL, &bytes[..3], |made| {
                    z_string_copy_from_substr(made, text.as_ptr(), 3)
                }) > 0
            );
            assert!(
                each_refused(Z_EINVAL, bytes, |made| {
                    z_string_from_str(made, text.as_ptr().cast_mut(), None, core::ptr::null_mut())
                }) > 0
            );
            let mut view = view_string_over("");
            assert_eq!(z_view_string_from_str(&mut view, text.as_ptr()), Z_OK);
            // The door that answers nothing says it by the string it leaves.
            assert!(
                each_refused(Z_ENULL, bytes, |made| {
                    z_string_clone(made, z_view_string_loan(&view));
                    match z_internal_string_check(made) {
                        true => Z_OK,
                        false => Z_ENULL,
                    }
                }) > 0
            );
        }
    }

    /// The empty string asks the heap for nothing, so it is made whatever the heap holds, and it
    /// checks as a string, ends in a NUL and is let go of. Turned red by an empty string of a block
    /// of its own.
    #[test]
    fn the_empty_string_takes_no_memory() {
        let taken = each_refused(Z_EINVAL, b"", |made| {
            // SAFETY: the helper's slot.
            unsafe {
                z_string_empty(made);
                assert!(z_internal_string_check(made));
                assert_eq!(*z_string_data(z_string_loan(made)), 0);
            }
            Z_OK
        });
        assert_eq!(taken, 0);
    }
}
