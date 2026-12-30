// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `ze_serializer` / `ze_deserializer` codec.
//!
//! ## A serializer IS a writer, and that is an ABI fact
//!
//! Upstream's serializer wraps a bytes writer at offset 0 and its header's
//! `static inline` helpers take the address of that inner field and hand it to
//! the exported writer functions. So a C program COMPILES code that passes a
//! serializer-shaped pointer to `z_bytes_writer_write_all`. This module
//! therefore shares ONE `WriterState` behind one
//! handle representation with [`crate::bytes`] — if the two had different handle
//! shapes, that inline helper would corrupt memory silently.
//!
//! ## The deserializer is a BORROW, so it is POD and never freed
//!
//! `ze_deserializer_from_bytes` returns BY VALUE into a C stack slot and
//! upstream exports no drop for it, so it must own nothing. It borrows the
//! payload it was built from and the C program's own `z_owned_bytes_t` is what
//! keeps that alive. Only the SIZE is ABI; C never inspects the fields.
//!
//! ## The format is upstream's, and it is not self-describing
//!
//! Two shapes, and mixing them up produces bytes that decode as garbage on a
//! real peer rather than failing here:
//!
//! - ARITHMETIC types are FIXED-WIDTH LITTLE-ENDIAN. `int32` is four bytes,
//!   `uint64` is eight, `float` is its IEEE-754 bit pattern in four.
//! - LENGTHS — a sequence length, and the length prefixing a string — are the
//!   serialization format's LEB128 `VarInt`, as zenoh-c's serializer, zenoh-ext's,
//!   writes them, by the session core's rules of the format. It is not the
//!   zenoh-pico ABI's protocol VLE: the two differ for a length of 2^63 or more.
//!
//! A serializer is held to the process's quota of serialized bytes, and a write
//! past it is refused with the writer's code (`crate::bytes::refusal_code`).

use std::ffi::{c_char, CStr};

use wz_session_core::serde_format::{put_fixed, put_varint, read_varint, Measure, Quota, Sink};

use crate::abi::{
    z_loaned_bytes_t, z_loaned_string_t, z_owned_bytes_t, z_owned_string_t, ze_loaned_serializer_t,
    ze_moved_serializer_t, ze_owned_serializer_t,
};
use crate::bytes::{
    bytes_slice, install_state, refusal_code, writer_handle, writer_state, HeldWriter,
    WriteRefused, WriterState,
};
use crate::ffi::{guard_val, guarded};
use crate::result::{ZResult, Z_EDESERIALIZE, Z_EINVAL, Z_EIO, Z_ENULL, Z_EPARSE, Z_OK};

/// A cursor over a serialized payload (zenoh-c `ze_deserializer_t`, 24 bytes).
///
/// The same shape as [`crate::bytes::z_bytes_reader_t`] and for the same reason
/// — upstream's deserializer wraps a reader at offset 0.
#[repr(C)]
pub struct ze_deserializer_t {
    pub(crate) ptr: *const u8,
    pub(crate) len: usize,
    pub(crate) pos: usize,
}

const _: () = {
    assert!(std::mem::size_of::<ze_deserializer_t>() == 24);
    assert!(std::mem::align_of::<ze_deserializer_t>() == 8);
};

impl ze_deserializer_t {
    /// The bytes still unread.
    fn rest(&self) -> &[u8] {
        if self.ptr.is_null() || self.pos >= self.len {
            return &[];
        }
        // SAFETY: `ptr`/`len` describe the payload this deserializer borrows,
        // whose lifetime is the C caller's obligation, and `pos <= len`.
        unsafe { std::slice::from_raw_parts(self.ptr.add(self.pos), self.len - self.pos) }
    }

    /// Consume exactly `n` bytes, or `None` when fewer remain.
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let rest = self.rest();
        if rest.len() < n {
            return None;
        }
        // Re-derive the borrow from the raw pointer so the returned slice is
        // not tied to `&mut self`.
        // SAFETY: as `rest`, bounded by the check above.
        let out = unsafe { std::slice::from_raw_parts(self.ptr.add(self.pos), n) };
        self.pos += n;
        Some(out)
    }

    /// Consume a LEB128 length.
    fn take_varint(&mut self) -> Option<u64> {
        let (v, used) = read_varint(self.rest())?;
        self.pos += used;
        Some(v)
    }
}

/// What a write into a serializer answers: nothing, or why it was not made.
type Written = Result<(), WriteRefused>;

/// Write `run` with its LEB128 length before it, as one value: held to the quota whole, and to
/// the heap's room, so a refusal leaves neither the length nor the run behind.
fn put_prefixed(state: &mut HeldWriter, run: &[u8]) -> Written {
    let mut head = Measure::new();
    let Ok(()) = put_varint(&mut head, run.len() as u64);
    let whole = head.bytes().saturating_add(run.len());
    state.take_with(whole, |state| {
        state.make_room(whole)?;
        put_varint(state, run.len() as u64)?;
        state.put(run)
    })
}

/// Resolve the [`HeldWriter`] behind a loaned serializer.
///
/// # Safety
/// `this_` must be null or a valid loaned serializer.
unsafe fn serializer_state<'a>(this_: *mut ze_loaned_serializer_t) -> Option<&'a mut HeldWriter> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract, delegated.
    unsafe { writer_state((*this_).handle) }
}

/// Run `body` against a loaned serializer's state, mapping absence onto
/// `Z_ENULL` and a write past its quota onto the writer's code — the shape every
/// `ze_serializer_serialize_*` below shares.
///
/// # Safety
/// `this_` must be null or a valid loaned serializer.
unsafe fn with_serializer(
    this_: *mut ze_loaned_serializer_t,
    body: impl FnOnce(&mut HeldWriter) -> Written,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        let Some(state) = (unsafe { serializer_state(this_) }) else {
            return Z_ENULL;
        };
        match body(state) {
            Ok(()) => Z_OK,
            Err(past) => refusal_code(past),
        }
    })
}

/// A fresh payload of the one value `write` writes into `this_`, as a serializer of its own
/// writes it: held to the process's quota, and refused with the writer's code past it, the
/// payload left null.
///
/// # Safety
/// `this_` must be null or valid and writable.
unsafe fn one_value(
    this_: *mut z_owned_bytes_t,
    write: impl FnOnce(&mut HeldWriter) -> Written,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        let mut state = Quota::of_process(WriterState::new_empty());
        if let Err(past) = write(&mut state) {
            return refusal_code(past);
        }
        // SAFETY: the caller's contract.
        unsafe { install_state(this_, state.into_inner().finish()) }
    })
}

/// Construct an empty serializer (zenoh-c `ze_serializer_empty`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_empty(this_: *mut ze_owned_serializer_t) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = ze_owned_serializer_t::null_value() };
        let Some(handle) = writer_handle(Quota::of_process(WriterState::new_empty())) else {
            return Z_EIO;
        };
        // SAFETY: the caller's contract.
        unsafe { *this_ = ze_owned_serializer_t::from_handle(handle) };
        Z_OK
    })
}

/// Borrow a serializer mutably (zenoh-c `ze_serializer_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned serializer.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_loan_mut(
    this_: *mut ze_owned_serializer_t,
) -> *mut ze_loaned_serializer_t {
    this_ as *mut ze_loaned_serializer_t
}

/// Borrow a serializer (zenoh-c `ze_serializer_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned serializer.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_loan(
    this_: *const ze_owned_serializer_t,
) -> *const ze_loaned_serializer_t {
    this_ as *const ze_loaned_serializer_t
}

/// Finish a serializer into a payload (zenoh-c `ze_serializer_finish`),
/// consuming it.
///
/// # Safety
/// `this_` must be null or a valid moved serializer; `bytes` must be null or
/// valid and writable.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_finish(
    this_: *mut ze_moved_serializer_t,
    bytes: *mut z_owned_bytes_t,
) {
    // The serializer and the writer share one state type and one handle
    // representation (see the module doc), so this is the writer's finish with
    // the pointer retyped — not a parallel implementation that could drift.
    // SAFETY: the caller's contract; the two moved types have identical layout
    // and both carry a `Box<WriterState>` handle in slot 0.
    unsafe {
        crate::bytes::z_bytes_writer_finish(this_ as *mut crate::abi::z_moved_bytes_writer_t, bytes)
    }
}

/// Free a serializer (zenoh-c `ze_serializer_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved serializer.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_drop(this_: *mut ze_moved_serializer_t) {
    crate::abi::owned_row!(
        drop ze_owned_serializer_t,
        ze_moved_serializer_t,
        ze_internal_serializer_null,
        ze_internal_serializer_check,
        ze_serializer_drop,
    );
    // SAFETY: as `ze_serializer_finish` — one state type, one handle shape.
    unsafe { crate::bytes::z_bytes_writer_drop(this_ as *mut crate::abi::z_moved_bytes_writer_t) }
}

/// `true` iff the owned serializer holds a live state (zenoh-c
/// `ze_internal_serializer_check`).
///
/// # Safety
/// `this_` must be null or a valid owned serializer.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_serializer_check(this_: *const ze_owned_serializer_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned serializer (zenoh-c `ze_internal_serializer_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned serializer.
#[no_mangle]
pub unsafe extern "C" fn ze_internal_serializer_null(this_: *mut ze_owned_serializer_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = ze_owned_serializer_t::null_value() };
    }
}

/// Serialize a sequence LENGTH (zenoh-c
/// `ze_serializer_serialize_sequence_length`) — a bare VLE, no element type.
///
/// # Safety
/// `this_` must be null or a valid loaned serializer.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_sequence_length(
    this_: *mut ze_loaned_serializer_t,
    len: usize,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe { with_serializer(this_, |state| put_varint(state, len as u64)) }
}

/// Serialize a byte run with its VLE length — the shared body of the two string
/// exports.
///
/// # Safety
/// `this_` must be null or a valid loaned serializer.
unsafe fn serialize_bytes(this_: *mut ze_loaned_serializer_t, bytes: &[u8]) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe { with_serializer(this_, |state| put_prefixed(state, bytes)) }
}

/// Serialize a NUL-terminated string (zenoh-c `ze_serializer_serialize_str`).
///
/// # Safety
/// `this_` must be null or a valid loaned serializer; `str_` must be null or
/// NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_str(
    this_: *mut ze_loaned_serializer_t,
    str_: *const c_char,
) -> ZResult {
    if str_.is_null() {
        return Z_ENULL;
    }
    // SAFETY: the caller's contract.
    let bytes = unsafe { CStr::from_ptr(str_) }.to_bytes();
    // SAFETY: delegated.
    unsafe { serialize_bytes(this_, bytes) }
}

/// Serialize a loaned string (zenoh-c `ze_serializer_serialize_string`).
///
/// # Safety
/// `this_` must be null or a valid loaned serializer; `str_` must be null or a
/// valid loaned string.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_string(
    this_: *mut ze_loaned_serializer_t,
    str_: *const z_loaned_string_t,
) -> ZResult {
    if str_.is_null() {
        return Z_ENULL;
    }
    // SAFETY: the caller's contract — a live loaned string.
    let (ptr, len) = unsafe { ((*str_).ptr, (*str_).len) };
    let bytes = if ptr.is_null() {
        &[][..]
    } else {
        // SAFETY: `ptr`/`len` describe the string's buffer.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    };
    // SAFETY: delegated.
    unsafe { serialize_bytes(this_, bytes) }
}

/// Build a deserializer over a payload (zenoh-c `ze_deserializer_from_bytes`).
///
/// # Safety
/// `this_` must be null or a valid loaned bytes that outlives the deserializer.
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_from_bytes(
    this_: *const z_loaned_bytes_t,
) -> ze_deserializer_t {
    // SAFETY: the caller's contract, delegated.
    let bytes = unsafe { bytes_slice(this_) }.unwrap_or(&[]);
    ze_deserializer_t {
        ptr: bytes.as_ptr(),
        len: bytes.len(),
        pos: 0,
    }
}

/// Read a fixed-width little-endian value — the shared body of the arithmetic
/// deserializers.
///
/// # Safety
/// `this_` must be null or a valid deserializer; `dst` must be null or writable.
unsafe fn deserialize_le<const N: usize, T>(
    this_: *mut ze_deserializer_t,
    dst: *mut T,
    from: impl FnOnce([u8; N]) -> T,
) -> ZResult {
    guarded(|| {
        if this_.is_null() || dst.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let de = unsafe { &mut *this_ };
        let Some(bytes) = de.take(N) else {
            return Z_EDESERIALIZE;
        };
        let mut raw = [0u8; N];
        raw.copy_from_slice(bytes);
        // SAFETY: the caller's contract — `dst` is writable.
        unsafe { *dst = from(raw) };
        Z_OK
    })
}

/// Deserialize a sequence LENGTH (zenoh-c
/// `ze_deserializer_deserialize_sequence_length`).
///
/// # Safety
/// `this_` must be null or a valid deserializer; `len` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_deserialize_sequence_length(
    this_: *mut ze_deserializer_t,
    len: *mut usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() || len.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let de = unsafe { &mut *this_ };
        let Some(v) = de.take_varint() else {
            return Z_EDESERIALIZE;
        };
        // A length that does not fit the host's `size_t` is a malformed payload,
        // not a value to truncate into a plausible-looking small number.
        let Ok(v) = usize::try_from(v) else {
            return Z_EDESERIALIZE;
        };
        // SAFETY: the caller's contract.
        unsafe { *len = v };
        Z_OK
    })
}

/// Deserialize a string into an owned one (zenoh-c
/// `ze_deserializer_deserialize_string`). A heap with no room for the string is `Z_EINVAL`, with the
/// null string and the cursor where the string begins.
///
/// # Safety
/// `this_` must be null or a valid deserializer; `str_` must be null or valid
/// and writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_deserialize_string(
    this_: *mut ze_deserializer_t,
    str_: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() || str_.is_null() {
            return Z_ENULL;
        }
        // Written before any fallible work, so a caller that ignores the code
        // sees an empty string rather than a stale stack value.
        // SAFETY: the caller's contract.
        unsafe { *str_ = z_owned_string_t::null_value() };
        // SAFETY: the caller's contract.
        let de = unsafe { &mut *this_ };
        // A failed LENGTH read must not advance the cursor, so the length is
        // decoded against a copy and committed only once the body is there too.
        let mut probe = ze_deserializer_t {
            ptr: de.ptr,
            len: de.len,
            pos: de.pos,
        };
        let Some(n) = probe.take_varint() else {
            return Z_EDESERIALIZE;
        };
        let Ok(n) = usize::try_from(n) else {
            return Z_EDESERIALIZE;
        };
        let Some(bytes) = probe.take(n) else {
            return Z_EDESERIALIZE;
        };
        // SAFETY: the caller's contract. The cursor stands where a string the heap has no room for
        // begins, so the call can be made again.
        let code = unsafe { crate::string::copy_into(str_, bytes, Z_EINVAL) };
        if code == Z_OK {
            de.pos = probe.pos;
        }
        code
    })
}

// --- R311y565: the rest of upstream's serialization surface -----------------
//
// Everything here is one of four shapes over a fixed-width little-endian value,
// and all four already existed for `int32` / `uint32` / `uint64` / `float`. The
// widths are the only thing that varies, so they are generated: writing them out
// forty-six times is forty-six chances to transpose a width, and the wire format
// is what a transposition would corrupt.

/// Emit the four entry points a fixed-width value needs.
///
/// `$ty` is the Rust type, `$n` its byte width. The value-level and
/// serializer-level halves must produce the SAME bytes — that is the property a
/// caller relies on when it serializes with one and deserializes with the other
/// — so both are generated from one width rather than written twice.
macro_rules! fixed_width_codec {
    ($( $ty:ty, $n:expr, $ser:ident, $ser_into:ident, $de:ident, $de_from:ident );+ $(;)?) => {
        $(
            #[doc = concat!("Serialize a `", stringify!($ty), "` into a fresh payload (zenoh-c `", stringify!($ser), "`).")]
            ///
            /// # Safety
            /// `this_` must be null or valid and writable.
            #[no_mangle]
            pub unsafe extern "C" fn $ser(this_: *mut z_owned_bytes_t, val: $ty) -> ZResult {
                // SAFETY: the caller's contract — the same little-endian bytes
                // the serializer-level sibling writes.
                unsafe { one_value(this_, |state| put_fixed(val, state)) }
            }

            #[doc = concat!("Serialize a `", stringify!($ty), "` (zenoh-c `", stringify!($ser_into), "`).")]
            ///
            /// # Safety
            /// `this_` must be null or a valid loaned serializer.
            #[no_mangle]
            pub unsafe extern "C" fn $ser_into(
                this_: *mut ze_loaned_serializer_t,
                val: $ty,
            ) -> ZResult {
                // SAFETY: the caller's contract, delegated.
                unsafe { with_serializer(this_, |state| put_fixed(val, state)) }
            }

            #[doc = concat!("Deserialize a whole payload as a `", stringify!($ty), "` (zenoh-c `", stringify!($de), "`).")]
            ///
            /// # Safety
            /// `this_` must be null or a valid loaned payload; `dst` must be
            /// null or writable.
            #[no_mangle]
            pub unsafe extern "C" fn $de(this_: *const z_loaned_bytes_t, dst: *mut $ty) -> ZResult {
                guarded(|| {
                    if dst.is_null() {
                        return Z_ENULL;
                    }
                    // SAFETY: the caller's contract.
                    let Some(bytes) = (unsafe { bytes_slice(this_) }) else {
                        return Z_ENULL;
                    };
                    // Upstream rejects a payload that is not EXACTLY the value:
                    // a longer one is a different type, not a value with a tail.
                    if bytes.len() != $n {
                        return Z_EPARSE;
                    }
                    let mut raw = [0u8; $n];
                    raw.copy_from_slice(bytes);
                    // SAFETY: the caller's contract.
                    unsafe { *dst = <$ty>::from_le_bytes(raw) };
                    Z_OK
                })
            }

            #[doc = concat!("Deserialize a `", stringify!($ty), "` (zenoh-c `", stringify!($de_from), "`).")]
            ///
            /// # Safety
            /// `this_` must be null or a valid deserializer; `dst` must be null
            /// or writable.
            #[no_mangle]
            pub unsafe extern "C" fn $de_from(
                this_: *mut ze_deserializer_t,
                dst: *mut $ty,
            ) -> ZResult {
                // SAFETY: delegated.
                unsafe { deserialize_le::<$n, $ty>(this_, dst, <$ty>::from_le_bytes) }
            }
        )+
    };
}

fixed_width_codec! {
    u8, 1, ze_serialize_uint8, ze_serializer_serialize_uint8,
        ze_deserialize_uint8, ze_deserializer_deserialize_uint8;
    i8, 1, ze_serialize_int8, ze_serializer_serialize_int8,
        ze_deserialize_int8, ze_deserializer_deserialize_int8;
    u16, 2, ze_serialize_uint16, ze_serializer_serialize_uint16,
        ze_deserialize_uint16, ze_deserializer_deserialize_uint16;
    i16, 2, ze_serialize_int16, ze_serializer_serialize_int16,
        ze_deserialize_int16, ze_deserializer_deserialize_int16;
    i32, 4, ze_serialize_int32, ze_serializer_serialize_int32,
        ze_deserialize_int32, ze_deserializer_deserialize_int32;
    u32, 4, ze_serialize_uint32, ze_serializer_serialize_uint32,
        ze_deserialize_uint32, ze_deserializer_deserialize_uint32;
    i64, 8, ze_serialize_int64, ze_serializer_serialize_int64,
        ze_deserialize_int64, ze_deserializer_deserialize_int64;
    u64, 8, ze_serialize_uint64, ze_serializer_serialize_uint64,
        ze_deserialize_uint64, ze_deserializer_deserialize_uint64;
    f64, 8, ze_serialize_double, ze_serializer_serialize_double,
        ze_deserialize_double, ze_deserializer_deserialize_double;
    f32, 4, ze_serialize_float, ze_serializer_serialize_float,
        ze_deserialize_float, ze_deserializer_deserialize_float;
}

/// Serialize a `bool` into a fresh payload (zenoh-c `ze_serialize_bool`).
///
/// One byte, 0 or 1 — NOT a `u8` alias in the macro above, because a bool's
/// wire form is a two-valued byte and a `u8` round trip would happily carry 2.
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_bool(this_: *mut z_owned_bytes_t, val: bool) -> ZResult {
    // SAFETY: the caller's contract.
    unsafe { one_value(this_, |state| state.put(&[u8::from(val)])) }
}

/// Serialize a `bool` (zenoh-c `ze_serializer_serialize_bool`).
///
/// # Safety
/// `this_` must be null or a valid loaned serializer.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_bool(
    this_: *mut ze_loaned_serializer_t,
    val: bool,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe { with_serializer(this_, |state| state.put(&[u8::from(val)])) }
}

/// Deserialize a whole payload as a `bool` (zenoh-c `ze_deserialize_bool`).
///
/// A byte outside `{0, 1}` is `Z_EPARSE`, not a truthy read: upstream's writer
/// only ever emits those two, so anything else came from a different type.
///
/// # Safety
/// `this_` must be null or a valid loaned payload; `dst` must be null or
/// writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserialize_bool(
    this_: *const z_loaned_bytes_t,
    dst: *mut bool,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let Some(bytes) = (unsafe { bytes_slice(this_) }) else {
            return Z_ENULL;
        };
        match bytes {
            [0] | [1] => {
                // SAFETY: the caller's contract.
                unsafe { *dst = bytes[0] == 1 };
                Z_OK
            }
            _ => Z_EPARSE,
        }
    })
}

/// Deserialize a `bool` (zenoh-c `ze_deserializer_deserialize_bool`).
///
/// # Safety
/// `this_` must be null or a valid deserializer; `dst` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_deserialize_bool(
    this_: *mut ze_deserializer_t,
    dst: *mut bool,
) -> ZResult {
    guarded(|| {
        if this_.is_null() || dst.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let de = unsafe { &mut *this_ };
        // Probed before committing, so a non-boolean byte leaves the cursor
        // where it was and a caller may try a different type.
        let Some(bytes) = de.rest().first().copied() else {
            return Z_EDESERIALIZE;
        };
        if bytes > 1 {
            return Z_EDESERIALIZE;
        }
        de.pos += 1;
        // SAFETY: the caller's contract.
        unsafe { *dst = bytes == 1 };
        Z_OK
    })
}

/// `true` once the deserializer has consumed its whole payload (zenoh-c
/// `ze_deserializer_is_done`).
///
/// A null deserializer reads as DONE: there is nothing left in it to read, which
/// is the answer that stops a caller's loop rather than spinning it.
///
/// # Safety
/// `this_` must be null or a valid deserializer.
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_is_done(this_: *const ze_deserializer_t) -> bool {
    guard_val(true, || {
        if this_.is_null() {
            return true;
        }
        // SAFETY: the caller's contract.
        let de = unsafe { &*this_ };
        de.pos >= de.len
    })
}

/// Serialize a raw buffer into a fresh payload (zenoh-c `ze_serialize_buf`).
///
/// LENGTH-PREFIXED, unlike `z_bytes_copy_from_buf`: this is the serialization
/// format, so the reader has to know where the value ends even when it is not
/// the whole payload.
///
/// # Safety
/// `this_` must be valid and writable; `data` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_buf(
    this_: *mut z_owned_bytes_t,
    data: *const u8,
    len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        if data.is_null() {
            return Z_ENULL;
        }
        // SAFETY: as above — `len` readable bytes.
        let body = unsafe { std::slice::from_raw_parts(data, len) };
        // SAFETY: the caller's contract.
        unsafe { one_value(this_, |state| put_prefixed(state, body)) }
    })
}

/// Serialize a counted string into a fresh payload (zenoh-c
/// `ze_serialize_substr`).
///
/// # Safety
/// `this_` must be valid and writable; `start` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_substr(
    this_: *mut z_owned_bytes_t,
    start: *const c_char,
    len: usize,
) -> ZResult {
    // SAFETY: the caller's contract, delegated — a string serializes exactly as
    // a buffer does, which is why upstream's reader can take either.
    unsafe { ze_serialize_buf(this_, start.cast::<u8>(), len) }
}

/// Serialize a NUL-terminated string into a fresh payload (zenoh-c
/// `ze_serialize_str`).
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_str(
    this_: *mut z_owned_bytes_t,
    str_: *const c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        if str_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: as above.
        let bytes = unsafe { CStr::from_ptr(str_) }.to_bytes();
        // SAFETY: `bytes` borrows the caller's live string.
        unsafe { ze_serialize_buf(this_, bytes.as_ptr(), bytes.len()) }
    })
}

/// Serialize a loaned string into a fresh payload (zenoh-c
/// `ze_serialize_string`).
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be null or a valid loaned
/// string.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_string(
    this_: *mut z_owned_bytes_t,
    str_: *const z_loaned_string_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        if str_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: as above.
        let (ptr, len) = unsafe {
            (
                crate::string::z_string_data(str_),
                crate::string::z_string_len(str_),
            )
        };
        // SAFETY: the loaned string's buffer is live for the call.
        unsafe { ze_serialize_buf(this_, ptr.cast::<u8>(), len) }
    })
}

/// Serialize a loaned slice into a fresh payload (zenoh-c `ze_serialize_slice`).
///
/// # Safety
/// `this_` must be valid and writable; `slice` must be null or a valid loaned
/// slice.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_slice(
    this_: *mut z_owned_bytes_t,
    slice: *const crate::abi::z_loaned_slice_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        if slice.is_null() {
            return Z_ENULL;
        }
        // SAFETY: as above.
        let (ptr, len) = unsafe {
            (
                crate::slice::z_slice_data(slice),
                crate::slice::z_slice_len(slice),
            )
        };
        // SAFETY: the loaned slice's buffer is live for the call.
        unsafe { ze_serialize_buf(this_, ptr, len) }
    })
}

/// Serialize a raw buffer (zenoh-c `ze_serializer_serialize_buf`).
///
/// # Safety
/// `this_` must be null or a valid loaned serializer; `data` must be null or
/// point at `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_buf(
    this_: *mut ze_loaned_serializer_t,
    data: *const u8,
    len: usize,
) -> ZResult {
    if data.is_null() {
        return Z_ENULL;
    }
    // SAFETY: the caller's contract.
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    // SAFETY: delegated — the same length-prefixed shape `serialize_str` uses.
    unsafe { serialize_bytes(this_, bytes) }
}

/// Serialize a counted string (zenoh-c `ze_serializer_serialize_substr`).
///
/// # Safety
/// `this_` must be null or a valid loaned serializer; `start` must be null or
/// point at `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_substr(
    this_: *mut ze_loaned_serializer_t,
    start: *const c_char,
    len: usize,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe { ze_serializer_serialize_buf(this_, start.cast::<u8>(), len) }
}

/// Serialize a loaned slice (zenoh-c `ze_serializer_serialize_slice`).
///
/// # Safety
/// `this_` must be null or a valid loaned serializer; `slice` must be null or a
/// valid loaned slice.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_slice(
    this_: *mut ze_loaned_serializer_t,
    slice: *const crate::abi::z_loaned_slice_t,
) -> ZResult {
    if slice.is_null() {
        return Z_ENULL;
    }
    // SAFETY: the caller's contract.
    let (ptr, len) = unsafe {
        (
            crate::slice::z_slice_data(slice),
            crate::slice::z_slice_len(slice),
        )
    };
    // SAFETY: delegated.
    unsafe { ze_serializer_serialize_buf(this_, ptr, len) }
}

/// Deserialize a length-prefixed slice (zenoh-c
/// `ze_deserializer_deserialize_slice`). A heap with no room for the slice is `Z_EINVAL`, with the
/// null slice and the cursor where the slice begins.
///
/// # Safety
/// `this_` must be null or a valid deserializer; `slice` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_deserialize_slice(
    this_: *mut ze_deserializer_t,
    slice: *mut crate::abi::z_owned_slice_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() || slice.is_null() {
            return Z_ENULL;
        }
        // Written before any fallible work, so a caller that ignores the code
        // sees a gravestone rather than a stale stack value.
        // SAFETY: the caller's contract.
        unsafe { *slice = crate::slice::null_slice() };
        // SAFETY: as above.
        let de = unsafe { &mut *this_ };
        // The same probe-then-commit discipline `deserialize_string` uses: a
        // failed BODY read must not have consumed the length.
        let mut probe = ze_deserializer_t {
            ptr: de.ptr,
            len: de.len,
            pos: de.pos,
        };
        let Some(n) = probe.take_varint() else {
            return Z_EDESERIALIZE;
        };
        let Ok(n) = usize::try_from(n) else {
            return Z_EDESERIALIZE;
        };
        let Some(body) = probe.take(n) else {
            return Z_EDESERIALIZE;
        };
        let Some(copy) = crate::slice::owned_slice_from(body) else {
            return Z_EINVAL;
        };
        // SAFETY: the caller's contract.
        unsafe { *slice = copy };
        de.pos = probe.pos;
        Z_OK
    })
}

/// Deserialize a whole payload as a length-prefixed slice (zenoh-c
/// `ze_deserialize_slice`).
///
/// # Safety
/// `this_` must be null or a valid loaned payload; `slice` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserialize_slice(
    this_: *const z_loaned_bytes_t,
    slice: *mut crate::abi::z_owned_slice_t,
) -> ZResult {
    guarded(|| {
        if slice.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *slice = crate::slice::null_slice() };
        // SAFETY: as above.
        let Some(bytes) = (unsafe { bytes_slice(this_) }) else {
            return Z_ENULL;
        };
        let mut de = ze_deserializer_t {
            ptr: bytes.as_ptr(),
            len: bytes.len(),
            pos: 0,
        };
        // SAFETY: `de` is a live local over a live payload.
        let rc = unsafe { ze_deserializer_deserialize_slice(&mut de, slice) };
        if rc != Z_OK {
            return rc;
        }
        // Upstream rejects a payload with a TAIL: the value is the payload, not
        // a prefix of it.
        if de.pos != de.len {
            // SAFETY: the slice written just above, freed and gravestoned by its own drop.
            unsafe { crate::slice::z_slice_drop(slice.cast()) };
            return Z_EPARSE;
        }
        Z_OK
    })
}

/// Deserialize a whole payload as a length-prefixed string (zenoh-c
/// `ze_deserialize_string`).
///
/// # Safety
/// `this_` must be null or a valid loaned payload; `str_` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserialize_string(
    this_: *const z_loaned_bytes_t,
    str_: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if str_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *str_ = crate::string::null_string() };
        // SAFETY: as above.
        let Some(bytes) = (unsafe { bytes_slice(this_) }) else {
            return Z_ENULL;
        };
        let mut de = ze_deserializer_t {
            ptr: bytes.as_ptr(),
            len: bytes.len(),
            pos: 0,
        };
        // SAFETY: `de` is a live local over a live payload.
        let rc = unsafe { ze_deserializer_deserialize_string(&mut de, str_) };
        if rc != Z_OK {
            return rc;
        }
        if de.pos != de.len {
            // SAFETY: the string written just above, freed and gravestoned by its own drop.
            unsafe { crate::string::z_string_drop(str_.cast()) };
            return Z_EPARSE;
        }
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::{z_moved_bytes_t, ze_moved_serializer_t};

    /// The bytes of a finished serializer `ser`, and the payload, to be dropped.
    unsafe fn finished(ser: ze_owned_serializer_t) -> (Vec<u8>, z_owned_bytes_t) {
        let mut payload = z_owned_bytes_t::null_value();
        let mut moved = ze_moved_serializer_t { _this: ser };
        // SAFETY: a live serializer this test made, moved once.
        unsafe { ze_serializer_finish(&mut moved, &mut payload) };
        // SAFETY: the payload just finished.
        let loaned = unsafe { crate::bytes::z_bytes_loan(&payload) };
        // SAFETY: as above.
        let bytes = unsafe { crate::bytes::bytes_slice(loaned) }
            .expect("a finished payload")
            .to_vec();
        (bytes, payload)
    }

    /// A serializer under a quota refuses a write past it whole with zenoh-c's code for a write its
    /// writer could not make, a length and the run it prefixes as one value, the writer's door
    /// held to it as well; a writer is under none, a serializer made with nothing stated under
    /// none. Turned red by a door that writes into the buffer without its quota.
    #[cfg(feature = "serialize-quota")]
    #[test]
    fn a_serializer_refuses_a_write_past_its_quota_whole() {
        // SAFETY: every pointer below is a live local this test owns.
        unsafe {
            let handle = writer_handle(Quota::new(WriterState::new_empty(), 6))
                .expect("room for a serializer");
            let mut ser = ze_owned_serializer_t::from_handle(handle);
            let s = ze_serializer_loan_mut(&mut ser);
            assert_eq!(ze_serializer_serialize_uint16(s, 0x0201), Z_OK);
            assert_eq!(
                ze_serializer_serialize_buf(s, [7u8; 4].as_ptr(), 4),
                crate::result::Z_EIO,
                "a length and four bytes in the four left"
            );
            assert_eq!(ze_serializer_serialize_buf(s, [7u8; 3].as_ptr(), 3), Z_OK);
            assert_eq!(ze_serializer_serialize_bool(s, true), crate::result::Z_EIO);
            let as_writer = s as *mut crate::abi::z_loaned_bytes_writer_t;
            assert_eq!(
                crate::bytes::z_bytes_writer_write_all(as_writer, [9u8].as_ptr(), 1),
                crate::result::Z_EIO
            );
            let (bytes, mut payload) = finished(ser);
            assert_eq!(bytes, [1, 2, 3, 7, 7, 7]);
            crate::bytes::z_bytes_drop(&mut payload as *mut _ as *mut z_moved_bytes_t);

            let mut made = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut made), Z_OK);
            let state = writer_state(made.handle).expect("a serializer");
            assert_eq!(state.quota(), None, "every preset states no quota");
            ze_serializer_drop(&mut made as *mut _ as *mut ze_moved_serializer_t);
            let mut writer = crate::abi::z_owned_bytes_writer_t::null_value();
            assert_eq!(crate::bytes::z_bytes_writer_empty(&mut writer), Z_OK);
            let state = writer_state(writer.handle).expect("a writer");
            assert_eq!(state.quota(), None, "a writer is under no quota");
            crate::bytes::z_bytes_writer_drop(
                &mut writer as *mut _ as *mut crate::abi::z_moved_bytes_writer_t,
            );
        }
    }

    /// A build whose serializers keep no quota holds a writer's buffer alone, in its bytes, and a
    /// serializer writes a length-prefixed run as its LEB128 length and the run. Turned red by a
    /// quota, or a count of it, kept in a build without the capability.
    #[cfg(not(feature = "serialize-quota"))]
    #[test]
    fn a_serializer_without_a_quota_is_its_buffer_alone() {
        assert_eq!(
            core::mem::size_of::<HeldWriter>(),
            core::mem::size_of::<WriterState>()
        );
        // SAFETY: every pointer below is a live local this test owns.
        unsafe {
            let mut ser = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut ser), Z_OK);
            let s = ze_serializer_loan_mut(&mut ser);
            assert_eq!(ze_serializer_serialize_buf(s, [7u8; 3].as_ptr(), 3), Z_OK);
            let (bytes, mut payload) = finished(ser);
            assert_eq!(bytes, [3, 7, 7, 7]);
            crate::bytes::z_bytes_drop(&mut payload as *mut _ as *mut z_moved_bytes_t);
        }
    }

    /// A sequence's length is the serialization format's LEB128, zenoh-c's serializer's
    /// (`zenoh-ext/src/serialization.rs` @
    /// `leb128::write::unsigned(&mut serializer.0, self.0 as u64).unwrap();`): 2^63 is ten bytes,
    /// nine of `0x80` and a `0x01`, where the zenoh-pico ABI's protocol VLE writes nine, and it
    /// reads back.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_length_of_two_to_the_sixty_third_is_leb128s_ten_bytes() {
        // SAFETY: every pointer below is a live local this test owns.
        unsafe {
            let mut ser = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut ser), Z_OK);
            let s = ze_serializer_loan_mut(&mut ser);
            assert_eq!(ze_serializer_serialize_sequence_length(s, 1 << 63), Z_OK);
            let (bytes, mut payload) = finished(ser);
            assert_eq!(
                bytes,
                [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01]
            );
            let mut de = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&payload));
            let mut n = 0usize;
            assert_eq!(
                ze_deserializer_deserialize_sequence_length(&mut de, &mut n),
                Z_OK
            );
            assert_eq!(n, 1 << 63);
            crate::bytes::z_bytes_drop(&mut payload as *mut _ as *mut z_moved_bytes_t);
        }
    }

    /// The sequence of writes `z_bytes.c`'s custom-struct section makes,
    /// deserialized back — and, crucially, the BYTES it produces asserted
    /// against the format rule rather than only against this file's own reader.
    ///
    /// A round trip is permutation-invariant over a self-consistent codec: an
    /// implementation that wrote every integer as VLE would round-trip
    /// perfectly here and be unreadable by a real peer. So the byte layout is
    /// spelled out: fixed-width LE for arithmetic, VLE for lengths.
    #[test]
    fn the_serializer_writes_fixed_width_arithmetic_and_vle_lengths() {
        // SAFETY: every pointer below is a live local this test owns.
        unsafe {
            let mut ser = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut ser), Z_OK);
            let s = ze_serializer_loan_mut(&mut ser);
            assert_eq!(ze_serializer_serialize_float(s, 1.0f32), Z_OK);
            assert_eq!(ze_serializer_serialize_sequence_length(s, 2), Z_OK);
            assert_eq!(ze_serializer_serialize_uint64(s, 1), Z_OK);
            assert_eq!(ze_serializer_serialize_int32(s, -2), Z_OK);
            assert_eq!(ze_serializer_serialize_str(s, c"test".as_ptr()), Z_OK);

            let mut payload = z_owned_bytes_t::null_value();
            let mut moved = ze_moved_serializer_t { _this: ser };
            ze_serializer_finish(&mut moved, &mut payload);

            let loaned = crate::bytes::z_bytes_loan(&payload);
            let bytes = crate::bytes::bytes_slice(loaned).expect("a finished payload");
            let mut expect: Vec<u8> = Vec::new();
            expect.extend_from_slice(&1.0f32.to_le_bytes()); // float: 4 LE bytes
            expect.push(2); // sequence length: VLE, one byte here
            expect.extend_from_slice(&1u64.to_le_bytes()); // uint64: 8 LE bytes
            expect.extend_from_slice(&(-2i32).to_le_bytes()); // int32: 4 LE bytes
            expect.push(4); // string length: VLE
            expect.extend_from_slice(b"test");
            assert_eq!(
                bytes,
                &expect[..],
                "the serialized bytes are the format, not merely something this \
                 file's own reader accepts"
            );

            // And the deserializer reads them back in the same order.
            let mut de = ze_deserializer_from_bytes(loaned);
            let (mut f, mut n, mut u, mut i) = (0f32, 0usize, 0u64, 0i32);
            let mut text = z_owned_string_t::null_value();
            assert_eq!(ze_deserializer_deserialize_float(&mut de, &mut f), Z_OK);
            assert_eq!(
                ze_deserializer_deserialize_sequence_length(&mut de, &mut n),
                Z_OK
            );
            assert_eq!(ze_deserializer_deserialize_uint64(&mut de, &mut u), Z_OK);
            assert_eq!(ze_deserializer_deserialize_int32(&mut de, &mut i), Z_OK);
            assert_eq!(ze_deserializer_deserialize_string(&mut de, &mut text), Z_OK);
            assert_eq!((f, n, u, i), (1.0f32, 2, 1u64, -2i32));
            let ls = crate::string::z_string_loan(&text);
            assert_eq!(
                std::slice::from_raw_parts(
                    crate::string::z_string_data(ls) as *const u8,
                    crate::string::z_string_len(ls)
                ),
                b"test"
            );

            // Drained: the next read reports a deserialize failure rather than
            // inventing a value.
            assert_eq!(
                ze_deserializer_deserialize_int32(&mut de, &mut i),
                Z_EDESERIALIZE
            );

            let mut ms = crate::abi::z_moved_string_t { _this: text };
            crate::string::z_string_drop(&mut ms);
            let mut mp = z_moved_bytes_t { _this: payload };
            crate::bytes::z_bytes_drop(&mut mp);
        }
    }

    /// `ze_serialize_uint32` writes the same four bytes the serializer would,
    /// and `ze_deserialize_uint32` refuses a payload that is not exactly one
    /// value — the pair `z_bytes.c`'s arithmetic section drives.
    #[test]
    fn the_standalone_uint32_pair_round_trips_and_rejects_a_wrong_length() {
        // SAFETY: live locals.
        unsafe {
            let mut payload = z_owned_bytes_t::null_value();
            assert_eq!(ze_serialize_uint32(&mut payload, 1234), Z_OK);
            let loaned = crate::bytes::z_bytes_loan(&payload);
            assert_eq!(
                crate::bytes::bytes_slice(loaned).unwrap(),
                &1234u32.to_le_bytes()[..]
            );
            let mut out = 0u32;
            assert_eq!(ze_deserialize_uint32(loaned, &mut out), Z_OK);
            assert_eq!(out, 1234);
            let mut mp = z_moved_bytes_t { _this: payload };
            crate::bytes::z_bytes_drop(&mut mp);

            let mut short = z_owned_bytes_t::null_value();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_buf(&mut short, [1u8, 2].as_ptr(), 2),
                Z_OK
            );
            assert_eq!(
                ze_deserialize_uint32(crate::bytes::z_bytes_loan(&short), &mut out),
                Z_EPARSE
            );
            let mut ms = z_moved_bytes_t { _this: short };
            crate::bytes::z_bytes_drop(&mut ms);
        }
    }

    /// A truncated string does not half-consume the cursor: the length decodes
    /// but the body is short, and a caller that retries after appending must
    /// not find the length already eaten.
    #[test]
    fn a_truncated_string_leaves_the_cursor_where_it_was() {
        // SAFETY: live locals.
        unsafe {
            let mut payload = z_owned_bytes_t::null_value();
            // VLE length 4, then only two body bytes.
            assert_eq!(
                crate::bytes::z_bytes_copy_from_buf(&mut payload, [4u8, b'a', b'b'].as_ptr(), 3),
                Z_OK
            );
            let mut de = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&payload));
            let before = de.pos;
            let mut text = z_owned_string_t::null_value();
            assert_eq!(
                ze_deserializer_deserialize_string(&mut de, &mut text),
                Z_EDESERIALIZE
            );
            assert_eq!(de.pos, before, "a failed read must not consume the length");
            let mut mp = z_moved_bytes_t { _this: payload };
            crate::bytes::z_bytes_drop(&mut mp);
        }
    }
}
