// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The BYTES WRITER / READER plane and the `ze_serializer` / `ze_deserializer`
//! codec built on it.
//!
//! ## A serializer IS a writer, and that is an ABI fact, not a shortcut
//!
//! pico defines `_ze_serializer_t { _z_bytes_writer_t _writer; }` and its header
//! carries `static inline` helpers — `ze_serializer_serialize_uint32`,
//! `_float`, `_int32`, … — whose bodies read
//! `z_bytes_writer_write_all(&serializer->_writer, …)`. So a C program COMPILES
//! code that takes the address of a field inside this type and hands it to an
//! exported writer function. Measured: `offsetof(_ze_serializer_t, _writer)` is
//! **0**, so `&s->_writer` is bit-identical to `s`.
//!
//! That is what makes the design here sound rather than convenient: one
//! `WriterState` behind one handle representation, shared by
//! `z_owned_bytes_writer_t` and `ze_owned_serializer_t` alike. If the two had
//! different handle shapes, every inline helper in pico's header would hand the
//! writer functions a serializer-shaped pointer and corrupt memory silently. The
//! offsets are pinned in this module's tests for exactly that reason.
//!
//! The same holds one level down: `ze_deserializer_t { z_bytes_reader_t _reader; }`
//! with `_reader` at offset 0, and the inline deserialize helpers pass
//! `&deserializer->_reader` to `z_bytes_reader_read`.
//!
//! ## The reader is a BORROW, so it is POD and never freed
//!
//! `z_bytes_get_reader` and `ze_deserializer_from_bytes` return BY VALUE into a
//! C stack slot, and pico exports no `drop` for either — so neither may own
//! anything. Both are plain 32-byte PODs borrowing the payload they were built
//! from, and the C program's own `z_owned_bytes_t` is what keeps that alive.
//! Their internal layout is wz's own (C never inspects the fields, only takes
//! the address); only the SIZE is ABI.
//!
//! ## The format is upstream's, and it is not self-describing
//!
//! `ze_serializer_serialize_buf` writes a VLE length then the raw bytes
//! (`src/api/serialization.c:72-76`); strings are that same shape over their
//! UTF-8; a sequence length is the bare VLE. Arithmetic types are written as
//! FIXED-WIDTH LITTLE-ENDIAN, not VLE — `ze_serializer_serialize_uint32` is a
//! `_z_host_le_store32` and a 4-byte `write_all`. Mixing those two up produces
//! bytes that decode as garbage on a real peer, so the wire shape is pinned
//! against `libzenohpico.so` rather than against this crate's own reader.

use core::ffi::{c_char, c_void};

use crate::abi::{
    impl_handle_ownership7, z_loaned_bytes_t, z_moved_bytes_t, z_owned_bytes_t, z_owned_slice_t,
    z_owned_string_t,
};
use crate::bytes::{
    bytes_read, bytes_ref, store_owned_bytes, store_owned_slice, store_owned_string, ByteBuf,
    ChainWriter, NoRoom,
};
use crate::codec::{decode_zint, encode_zint_into, VLE_LEN};
use crate::ffi::{guard_val, guarded};
use crate::result::{
    ZResult, Z_EDESERIALIZE, Z_ERR_DID_NOT_READ, Z_ERR_GENERIC,
    Z_ERR_MESSAGE_DESERIALIZATION_FAILED, Z_ERR_NULL, Z_OK,
};
#[cfg(feature = "serialize-quota")]
use wz_session_core::serde_format::Quota;

/// Behind a `z_owned_bytes_writer_t` / `ze_owned_serializer_t`, in the five words of the
/// program's own struct, as zenoh-pico's writer lies in it: one type for both, because pico's
/// serializer is literally a writer. The chain first, so the struct's first word is the chain's
/// start, which is never null for a writer: the family's check and drop read it there, and the
/// null value, all zero bits, is no writer.
///
/// A [`ChainWriter`], so the pieces a `z_bytes_writer_append` moves in and the pieces its writes
/// are cut into survive `z_bytes_writer_finish` into the payload as zenoh-pico's slices do, which
/// upstream's own `z_bytes.c` then walks with `z_bytes_get_slice_iterator`.
///
/// A serializer is made under the process's quota of serialized bytes (`SERIALIZE_QUOTA_BYTES`),
/// which every write through it is held to, the numbers its header's inline helpers write through
/// the writer's door among them, and a plain writer under none. It keeps what the quota still
/// takes and not the quota itself, which a refusal does not name (a write past it answers as one
/// the pools have no room for), so the state fits the five words. A build without
/// `serialize-quota` keeps no quota: the state is the chain writer alone.
#[repr(C)]
pub(crate) struct WriterState {
    writer: ChainWriter,
    /// The bytes the quota still takes; `usize::MAX`, more than any memory holds, under none.
    #[cfg(feature = "serialize-quota")]
    left: usize,
}

const _: () = assert!(
    core::mem::size_of::<WriterState>() <= core::mem::size_of::<z_owned_bytes_writer_t>()
        && core::mem::align_of::<WriterState>() <= core::mem::align_of::<z_owned_bytes_writer_t>()
        && core::mem::size_of::<z_owned_bytes_writer_t>()
            == core::mem::size_of::<ze_owned_serializer_t>(),
    "a writer's state lies in the words of a writer's and a serializer's struct"
);

impl WriterState {
    /// An empty writer under no quota (pico `_z_bytes_writer_empty`).
    fn unbounded() -> Self {
        Self {
            writer: ChainWriter::new(),
            #[cfg(feature = "serialize-quota")]
            left: usize::MAX,
        }
    }

    /// An empty serializer, under the process's quota as its runtime limits hold it now.
    fn of_process() -> Self {
        #[cfg(feature = "serialize-quota")]
        {
            Self {
                writer: ChainWriter::new(),
                left: quota_left(),
            }
        }
        #[cfg(not(feature = "serialize-quota"))]
        {
            Self::unbounded()
        }
    }

    /// Take `n` bytes under the quota through `write`: refused whole, `write` not called, where
    /// they pass what the quota leaves, and as `write` refuses, which then writes nothing. Pico's
    /// writer answers a write it cannot hold with `Z_ERR_SYSTEM_OUT_OF_MEMORY`
    /// (`vendor/zenoh-pico/src/collections/bytes.c` @
    /// `if (s.start == NULL) _Z_ERROR_RETURN(_Z_ERR_SYSTEM_OUT_OF_MEMORY);`), and a write past the
    /// quota is one it cannot hold.
    fn take_with(
        &mut self,
        n: usize,
        write: impl FnOnce(&mut ChainWriter) -> Result<(), NoRoom>,
    ) -> Result<(), NoRoom> {
        #[cfg(feature = "serialize-quota")]
        if self.past(n) {
            return Err(NoRoom);
        }
        write(&mut self.writer)?;
        #[cfg(feature = "serialize-quota")]
        {
            self.left = self.left.saturating_sub(n);
        }
        #[cfg(not(feature = "serialize-quota"))]
        let _ = n;
        Ok(())
    }

    /// Whether a value of `n` bytes passes what the quota leaves, before a byte of it is written:
    /// a value is held to the quota whole, though its parts are written one after the other.
    #[cfg(feature = "serialize-quota")]
    fn past(&self, n: usize) -> bool {
        n > self.left
    }

    /// The payload the writer wrote, the writer let go.
    fn finish(self) -> ByteBuf {
        self.writer.finish()
    }
}

/// What the process's quota of serialized bytes takes of a value, as a serializer made now holds
/// it: `usize::MAX` where the runtime limits state none, as every preset's build does.
#[cfg(feature = "serialize-quota")]
fn quota_left() -> usize {
    Quota::of_process(()).room().unwrap_or(usize::MAX)
}

/// Put `state` in the words of the writer or serializer struct at `at`, the words past it null.
///
/// # Safety
/// `at` is a valid, writable writer or serializer struct that holds no live state.
unsafe fn store_state(at: *mut c_void, state: WriterState) {
    let at = at.cast::<z_owned_bytes_writer_t>();
    // SAFETY: the caller's; the state fits the struct's words (the assertion above).
    unsafe {
        at.write(z_owned_bytes_writer_t::null_value());
        at.cast::<WriterState>().write(state);
    }
}

/// Owned bytes writer (pico `z_owned_bytes_writer_t`, 40 B measured): its words are the writer's
/// state (`WriterState`), its first the chain's start, null for no writer.
#[repr(C)]
pub struct z_owned_bytes_writer_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 4],
}

/// Loaned bytes writer (pico `z_loaned_bytes_writer_t`), same footprint.
#[repr(C)]
pub struct z_loaned_bytes_writer_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 4],
}

/// Moved bytes writer (pico `z_moved_bytes_writer_t`).
#[repr(C)]
pub struct z_moved_bytes_writer_t {
    pub(crate) _this: z_owned_bytes_writer_t,
}

impl z_owned_bytes_writer_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 4],
        }
    }
}

/// Let go of the writer or serializer whose struct is `block`, its family's release: the pieces
/// its chain holds go back to their blocks.
///
/// # Safety
/// `block` is a live writer's or serializer's struct (its first word not null), let go of once.
unsafe fn release_writer(block: *mut u8) -> ZResult {
    // SAFETY: the caller's: the struct's words are a live state, dropped once, here.
    unsafe { core::ptr::drop_in_place(block.cast::<WriterState>()) };
    Z_OK
}

// A writer's first word is its chain's start, never null while the writer stands: the family's
// check reads it, and its drop lets the whole struct go.
impl_handle_ownership7!(
    z_owned_bytes_writer_t,
    z_loaned_bytes_writer_t,
    z_moved_bytes_writer_t,
    block release_writer,
    z_internal_bytes_writer_null,
    z_internal_bytes_writer_check,
    z_bytes_writer_loan,
    z_bytes_writer_loan_mut,
    z_bytes_writer_move,
    z_bytes_writer_take,
    z_bytes_writer_drop
);

/// Owned serializer (pico `ze_owned_serializer_t`, 40 B measured).
///
/// The SAME handle representation as [`z_owned_bytes_writer_t`] — see the module
/// doc for why that is load-bearing rather than tidy.
#[repr(C)]
pub struct ze_owned_serializer_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 4],
}

/// Loaned serializer (pico `ze_loaned_serializer_t`).
#[repr(C)]
pub struct ze_loaned_serializer_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 4],
}

/// Moved serializer (pico `ze_moved_serializer_t`).
#[repr(C)]
pub struct ze_moved_serializer_t {
    pub(crate) _this: ze_owned_serializer_t,
}

#[cfg(test)]
impl ze_owned_serializer_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 4],
        }
    }
}

impl_handle_ownership7!(
    ze_owned_serializer_t,
    ze_loaned_serializer_t,
    ze_moved_serializer_t,
    block release_writer,
    ze_internal_serializer_null,
    ze_internal_serializer_check,
    ze_serializer_loan,
    ze_serializer_loan_mut,
    ze_serializer_move,
    ze_serializer_take,
    ze_serializer_drop
);

/// The state in the words of a loaned writer or serializer; none for a null pointer or a null
/// struct.
///
/// # Safety
/// `ptr` must be null or point at a writer's or a serializer's struct.
unsafe fn writer_mut<'a>(ptr: *mut c_void) -> Option<&'a mut WriterState> {
    if ptr.is_null() || ptr.cast::<*mut c_void>().read().is_null() {
        return None;
    }
    Some(&mut *ptr.cast::<WriterState>())
}

/// The state a door writes into: a null struct is an empty writer, as zenoh-pico's null writer is
/// its empty one (`vendor/zenoh-pico/src/api/api.c` @
/// `_Z_OWNED_FUNCTIONS_VALUE_NO_COPY_IMPL(_z_bytes_writer_t, bytes_writer, _z_bytes_writer_check, _z_bytes_writer_empty,`),
/// made one here under the process's quota, for its words do not say whether a program holds it as a
/// writer or as a serializer. None for a null pointer alone.
///
/// # Safety
/// As [`writer_mut`].
unsafe fn writer_in<'a>(ptr: *mut c_void) -> Option<&'a mut WriterState> {
    if !ptr.is_null() && ptr.cast::<*mut c_void>().read().is_null() {
        store_state(ptr, WriterState::of_process());
    }
    writer_mut(ptr)
}

// --- writer ----------------------------------------------------------------

/// Start an empty writer (pico `z_bytes_writer_empty`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_empty(writer: *mut z_owned_bytes_writer_t) -> ZResult {
    guarded(|| {
        if writer.is_null() {
            return Z_ERR_NULL;
        }
        store_state(writer.cast(), WriterState::unbounded());
        Z_OK
    })
}

/// Append raw bytes (pico `z_bytes_writer_write_all`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_write_all(
    writer: *mut z_loaned_bytes_writer_t,
    src: *const u8,
    len: usize,
) -> ZResult {
    guarded(|| {
        let Some(bytes) = c_run(src, len) else {
            return Z_ERR_NULL;
        };
        write_into(writer as *mut c_void, bytes)
    })
}

/// The `len` bytes at `src`: empty for no bytes, whatever `src` is, and `None` for a null
/// `src` of some.
///
/// # Safety
/// `src` must be null or point at `len` readable bytes.
unsafe fn c_run<'a>(src: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    crate::abi::view_bytes(src, len)
}

/// `bytes` written after what a loaned writer or serializer holds: `Z_ERR_NULL` for a null
/// pointer, whatever the bytes, and the code of the room it has none of. The one body every
/// door that writes into a writer calls, out of line, so the write and its error code are one copy.
///
/// # Safety
/// `writer` must be null or a live loaned writer/serializer handle.
#[inline(never)]
unsafe fn write_into(writer: *mut c_void, bytes: &[u8]) -> ZResult {
    let Some(buf) = writer_in(writer) else {
        return Z_ERR_NULL;
    };
    match buf.take_with(bytes.len(), |buf| buf.write_all(bytes)) {
        Ok(()) => Z_OK,
        Err(no_room) => crate::bytes::no_room_code(no_room),
    }
}

/// Append a moved payload (pico `z_bytes_writer_append`), consuming it: its pieces are moved in
/// after the writer's and no byte is copied (`ChainWriter::append`), so three payloads appended are three slices a program walks with
/// `z_bytes_get_slice_iterator`, as pico's list of slices is.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_append(
    writer: *mut z_loaned_bytes_writer_t,
    bytes: *mut z_moved_bytes_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved payload FIRST, so an invalid writer still frees it
        // (pico's move is unconditional once the call is made).
        let payload = crate::bytes::take_moved_whole(bytes);
        if bytes.is_null() {
            return Z_ERR_NULL;
        }
        let Some(buf) = writer_in(writer as *mut c_void) else {
            return Z_ERR_NULL;
        };
        // A null payload is one of no bytes, and appends none.
        let payload = payload.unwrap_or_else(|| Ok(ByteBuf::new()));
        // APPEND, not write: pico moves the source payload in as its own slice(s), and
        // `z_bytes.c` walks the result expecting to see them back.
        let appended =
            payload.and_then(|payload| buf.take_with(payload.len(), |buf| buf.append(payload)));
        match appended {
            Ok(()) => Z_OK,
            Err(no_room) => crate::bytes::no_room_code(no_room),
        }
    })
}

/// Finish a writer into an owned payload (pico `z_bytes_writer_finish`),
/// consuming the writer.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_finish(
    writer: *mut z_moved_bytes_writer_t,
    bytes: *mut z_owned_bytes_t,
) {
    finish_into(writer.cast(), bytes);
}

/// The one body of both finishes: what the moved writer or serializer wrote, taken out of it, in
/// `bytes`; nothing for a null struct, and `bytes` left null for a null pointer, which is no
/// writer to finish.
///
/// # Safety
/// `moved` is null or a valid moved writer or serializer; `bytes` is null or valid and writable.
#[inline(never)]
unsafe fn finish_into(moved: *mut c_void, bytes: *mut z_owned_bytes_t) {
    let _ = guarded(|| {
        let collected = take_state(moved).map(WriterState::finish);
        if bytes.is_null() {
            return Z_ERR_NULL;
        }
        if moved.is_null() {
            return crate::bytes::refuse_owned(bytes);
        }
        store_owned_bytes(bytes, Ok(collected.unwrap_or_default()))
    });
}

/// Take the state out of a moved writer or serializer, its struct left null so it is let go of
/// exactly once; none for a null pointer or a null struct.
///
/// # Safety
/// `moved` must be null or a valid moved writer or serializer.
unsafe fn take_state(moved: *mut c_void) -> Option<WriterState> {
    writer_mut(moved)?;
    // SAFETY: a live state, which the null written after it leaves no other holder of.
    let state = unsafe { moved.cast::<WriterState>().read() };
    moved
        .cast::<z_owned_bytes_writer_t>()
        .write(z_owned_bytes_writer_t::null_value());
    Some(state)
}

// --- serializer ------------------------------------------------------------

/// Start an empty serializer (pico `ze_serializer_empty`).
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_empty(serializer: *mut ze_owned_serializer_t) -> ZResult {
    guarded(|| {
        if serializer.is_null() {
            return Z_ERR_NULL;
        }
        store_state(serializer.cast(), WriterState::of_process());
        Z_OK
    })
}

/// Finish a serializer into an owned payload (pico `ze_serializer_finish`).
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_finish(
    serializer: *mut ze_moved_serializer_t,
    bytes: *mut z_owned_bytes_t,
) {
    finish_into(serializer.cast(), bytes);
}

/// Write a bare VLE length (pico `ze_serializer_serialize_sequence_length`).
///
/// This is the element COUNT of a following sequence, written with no payload of
/// its own — which is why a program pairs it with its own loop rather than with
/// a single serialize call.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_sequence_length(
    serializer: *mut ze_loaned_serializer_t,
    len: usize,
) -> ZResult {
    guarded(|| {
        let mut vle = [0u8; VLE_LEN];
        let n = encode_zint_into(&mut vle, len as u64);
        let Some(encoded) = vle.get(..n) else {
            return Z_ERR_GENERIC;
        };
        write_into(serializer as *mut c_void, encoded)
    })
}

/// Write a length-prefixed byte run (pico `ze_serializer_serialize_buf`).
///
/// Out of line: the slice, substring, string and NUL-terminated doors end in this one, and each
/// held a copy of its own.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn ze_serializer_serialize_buf(
    serializer: *mut ze_loaned_serializer_t,
    val: *const u8,
    len: usize,
) -> ZResult {
    guarded(|| {
        let Some(bytes) = c_run(val, len) else {
            return Z_ERR_NULL;
        };
        #[cfg(feature = "serialize-quota")]
        if let Some(buf) = writer_in(serializer as *mut c_void) {
            let mut vle = [0u8; VLE_LEN];
            let n = encode_zint_into(&mut vle, len as u64);
            if buf.past(n.saturating_add(len)) {
                return crate::bytes::no_room_code(NoRoom);
            }
        }
        let rc = ze_serializer_serialize_sequence_length(serializer, len);
        if rc != Z_OK {
            return rc;
        }
        write_into(serializer as *mut c_void, bytes)
    })
}

/// Write a length-prefixed slice (pico `ze_serializer_serialize_slice`).
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_slice(
    serializer: *mut ze_loaned_serializer_t,
    val: *const crate::abi::z_loaned_slice_t,
) -> ZResult {
    let (data, len) = view_run(val);
    ze_serializer_serialize_buf(serializer, data, len)
}

/// Write a length-prefixed substring (pico `ze_serializer_serialize_substr`).
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_substr(
    serializer: *mut ze_loaned_serializer_t,
    start: *const c_char,
    len: usize,
) -> ZResult {
    ze_serializer_serialize_buf(serializer, start.cast::<u8>(), len)
}

/// Write a length-prefixed NUL-terminated string (pico
/// `ze_serializer_serialize_str`).
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_str(
    serializer: *mut ze_loaned_serializer_t,
    val: *const c_char,
) -> ZResult {
    let (data, len) = str_run(val);
    ze_serializer_serialize_buf(serializer, data, len)
}

/// What a null value is written as: a run counted at no start, which [`c_run`] refuses, so a null
/// value is refused where every other run is and is not written as an empty one.
const NO_RUN: (*const u8, usize) = (core::ptr::null(), 1);

/// The run a NUL-terminated string is written as: its bytes without the terminator, and
/// [`NO_RUN`] for a null one. Read the same way by the serializer's form and the one-shot form.
///
/// # Safety
/// `val` must be null or a valid NUL-terminated string.
unsafe fn str_run(val: *const c_char) -> (*const u8, usize) {
    if val.is_null() {
        return NO_RUN;
    }
    (val.cast::<u8>(), crate::abi::c_str_len(val))
}

/// The run a loaned slice is written as, and a loaned string, which lies as one: its view, and
/// [`NO_RUN`] for a null pointer.
///
/// # Safety
/// `val` must be null or a live loaned slice or string.
unsafe fn view_run(val: *const crate::abi::z_loaned_slice_t) -> (*const u8, usize) {
    val.as_ref().map_or(NO_RUN, |view| (view._start, view._len))
}

/// Write a length-prefixed owned string (pico `ze_serializer_serialize_string`).
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_serialize_string(
    serializer: *mut ze_loaned_serializer_t,
    val: *const crate::abi::z_loaned_string_t,
) -> ZResult {
    ze_serializer_serialize_slice(serializer, val.cast())
}

// --- reader ----------------------------------------------------------------

/// pico `z_bytes_reader_t`, 32 B measured — a BORROW of a payload, returned by
/// value and never dropped.
///
/// The fields are wz's own: C only ever takes this value's ADDRESS and hands it
/// to an exported function, so nothing outside this crate reads them. Only the
/// size is ABI, and it is pinned below. It borrows the payload itself, as
/// zenoh-pico's borrows its `_z_bytes_t`, and reads across its pieces
/// (`ByteBuf::copy_to`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct z_bytes_reader_t {
    /// The payload read, null for none.
    pub(crate) bytes: *const ByteBuf,
    pub(crate) len: usize,
    pub(crate) pos: usize,
    pub(crate) _reserved: usize,
}

impl z_bytes_reader_t {
    fn empty() -> Self {
        Self {
            bytes: core::ptr::null(),
            len: 0,
            pos: 0,
            _reserved: 0,
        }
    }

    /// How many bytes are not yet consumed.
    fn left(&self) -> usize {
        self.len.saturating_sub(self.pos)
    }

    /// Copy what lies at the reader's position to `out`, at most `max` bytes, the reader not
    /// moved, and answer how many.
    ///
    /// # Safety
    /// `bytes` is null or a live payload; `out` is valid for writes of `max` bytes.
    unsafe fn peek(&self, out: *mut u8, max: usize) -> usize {
        match self.bytes.as_ref() {
            Some(buf) => buf.copy_to(self.pos, out, max),
            None => 0,
        }
    }

    /// Move past `n` bytes of what [`Self::remaining`] showed; never past the end.
    fn advance(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n).min(self.len);
    }
}

/// Build a reader over a payload (pico `z_bytes_get_reader`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_get_reader(bytes: *const z_loaned_bytes_t) -> z_bytes_reader_t {
    guard_val(|| match bytes_ref(bytes) {
        Some(buf) => z_bytes_reader_t {
            bytes: buf,
            len: buf.len(),
            pos: 0,
            _reserved: 0,
        },
        None => z_bytes_reader_t::empty(),
    })
}

/// Read up to `len` bytes, advancing the reader (pico `z_bytes_reader_read`).
/// Returns the count actually read.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_reader_read(
    reader: *mut z_bytes_reader_t,
    dst: *mut u8,
    len: usize,
) -> usize {
    guard_val(|| {
        if reader.is_null() || (len != 0 && dst.is_null()) {
            return 0;
        }
        let n = (*reader).peek(dst, len);
        (*reader).advance(n);
        n
    })
}

/// Bytes not yet consumed (pico `z_bytes_reader_remaining`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_reader_remaining(reader: *const z_bytes_reader_t) -> usize {
    guard_val(|| {
        if reader.is_null() {
            return 0;
        }
        (*reader).left()
    })
}

/// Reposition the reader (pico `z_bytes_reader_seek`). `origin` follows C's
/// `SEEK_SET` / `SEEK_CUR` / `SEEK_END`.
///
/// As pico's: a seek walks from the origin toward its target and stops at the first or the last
/// byte it reaches, so a target outside the bytes leaves the reader at the start or at the end and
/// answers `Z_ERR_DID_NOT_READ`; an origin that is none of the three answers `Z_ERR_GENERIC` and
/// leaves the reader where it was.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_reader_seek(
    reader: *mut z_bytes_reader_t,
    offset: i64,
    origin: core::ffi::c_int,
) -> ZResult {
    guarded(|| {
        if reader.is_null() {
            return Z_ERR_NULL;
        }
        let len = (*reader).len;
        let base = match origin {
            0 => 0,                      // SEEK_SET
            1 => (*reader).pos.min(len), // SEEK_CUR
            2 => len,                    // SEEK_END
            _ => return Z_ERR_GENERIC,
        };
        let step = usize::try_from(offset.unsigned_abs()).unwrap_or(usize::MAX);
        let (pos, whole) = if offset >= 0 {
            let room = len.saturating_sub(base);
            (base.saturating_add(step.min(room)), step <= room)
        } else {
            (base.saturating_sub(step), step <= base)
        };
        (*reader).pos = pos;
        if whole {
            Z_OK
        } else {
            Z_ERR_DID_NOT_READ
        }
    })
}

/// Current read offset (pico `z_bytes_reader_tell`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_reader_tell(reader: *const z_bytes_reader_t) -> i64 {
    guard_val(|| {
        if reader.is_null() {
            return -1;
        }
        (*reader).pos as i64
    })
}

// --- deserializer ----------------------------------------------------------

/// pico `ze_deserializer_t`, 32 B measured — `{ z_bytes_reader_t _reader }` with
/// the reader at offset 0, so pico's inline deserialize helpers can pass
/// `&deserializer->_reader` straight to [`z_bytes_reader_read`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ze_deserializer_t {
    pub(crate) _reader: z_bytes_reader_t,
}

/// Build a deserializer over a payload (pico `ze_deserializer_from_bytes`).
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_from_bytes(
    bytes: *const z_loaned_bytes_t,
) -> ze_deserializer_t {
    ze_deserializer_t {
        _reader: z_bytes_get_reader(bytes),
    }
}

/// Whether everything has been consumed (pico `ze_deserializer_is_done`).
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_is_done(deserializer: *const ze_deserializer_t) -> bool {
    guard_val(|| {
        if deserializer.is_null() {
            return true;
        }
        (*deserializer)._reader.left() == 0
    })
}

/// Read a bare VLE length (pico `ze_deserializer_deserialize_sequence_length`).
// Out of line: a record is read by its length first, through this one body.
#[inline(never)]
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_deserialize_sequence_length(
    deserializer: *mut ze_deserializer_t,
    len: *mut usize,
) -> ZResult {
    guarded(|| {
        if deserializer.is_null() || len.is_null() {
            return Z_ERR_NULL;
        }
        let reader = &mut (*deserializer)._reader;
        let mut head = [0u8; VLE_LEN];
        let there = reader.peek(head.as_mut_ptr(), VLE_LEN);
        // pico reads the length a byte at a time, so a cut one leaves its reader at the end.
        let Some((value, used)) = head.get(..there).and_then(decode_zint) else {
            let left = reader.left();
            reader.advance(left);
            return Z_ERR_MESSAGE_DESERIALIZATION_FAILED;
        };
        reader.advance(used);
        // A count past this host's `size_t` is refused, as pico's zsize decode refuses it
        // (`> SIZE_MAX`): on a 32-bit host a cast would hand back its low bits, a plausible small
        // count the payload does not hold.
        let Ok(value) = usize::try_from(value) else {
            return Z_ERR_MESSAGE_DESERIALIZATION_FAILED;
        };
        *len = value;
        Z_OK
    })
}

/// Read a length-prefixed byte run into an owned slice (pico
/// `ze_deserializer_deserialize_slice`).
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_deserialize_slice(
    deserializer: *mut ze_deserializer_t,
    val: *mut z_owned_slice_t,
) -> ZResult {
    deserialize_record(deserializer, val, RecordAs::Slice)
}

/// Read a length-prefixed byte run into an owned string (pico
/// `ze_deserializer_deserialize_string`).
#[no_mangle]
pub unsafe extern "C" fn ze_deserializer_deserialize_string(
    deserializer: *mut ze_deserializer_t,
    val: *mut z_owned_string_t,
) -> ZResult {
    deserialize_record(deserializer, val.cast(), RecordAs::String)
}

/// What a deserialized length-prefixed record is kept as: a slice or a string of its own.
enum RecordAs {
    Slice,
    String,
}

/// The body both record deserializers share, out of line so neither export holds a copy of it:
/// the `<vle len><len bytes>` record at the reader's position kept in `out`, read as pico's
/// `ze_deserializer_deserialize_slice` reads it. A length that does not decode answers as
/// [`ze_deserializer_deserialize_sequence_length`]; a body shorter than its length is
/// `Z_ERR_DID_NOT_READ`, the reader moved past what was there, as pico's read of it moves; a body
/// there was no room to keep answers the store's code, the reader past the length alone, as pico
/// makes the slice before it reads the body. The destination is null before anything is read, so a
/// refusal leaves it so, where zenoh-pico leaves it as it was (cell
/// `ze_deserialize_string 0 scene-refused`).
///
/// # Safety
/// `deserializer` must be null or valid; `out` is null or a writable slice, or string, as `kept`
/// says.
#[inline(never)]
unsafe fn deserialize_record(
    deserializer: *mut ze_deserializer_t,
    out: *mut z_owned_slice_t,
    kept: RecordAs,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ERR_NULL;
        }
        // A string's handle is laid out as a slice's, so either is nulled, and refused, as one.
        *out = z_owned_slice_t::null_value();
        let mut len = 0usize;
        let rc = ze_deserializer_deserialize_sequence_length(deserializer, &mut len);
        if rc != Z_OK {
            return rc;
        }
        let reader = &mut (*deserializer)._reader;
        let left = reader.left();
        let body = match reader.bytes.as_ref() {
            Some(buf) if len <= left => buf.joined(reader.pos, len),
            _ => {
                reader.advance(left);
                return Z_ERR_DID_NOT_READ;
            }
        };
        // A body across two pieces is joined into a block of its own, which a slice keeps.
        let rc = match (kept, body) {
            (RecordAs::String, Ok(body)) => store_owned_string(out.cast(), &body),
            (_, body) => store_owned_slice(out, body.and_then(crate::bytes::Joined::into_owned)),
        };
        if rc == Z_OK {
            reader.advance(len);
        }
        rc
    })
}

// --- arithmetic ------------------------------------------------------------

/// The `ze_serialize_<t>` / `ze_deserialize_<t>` pair for one fixed-width type.
///
/// pico writes these LITTLE-ENDIAN and FIXED WIDTH — not VLE — via
/// `_z_host_le_store*` and a raw `write_all` (`api/serialization.h:125`). The
/// deserialize half additionally requires the payload to be FULLY consumed
/// (`Z_EDESERIALIZE` otherwise, `api/serialization.c:159-166`), which is what
/// makes `ze_deserialize_uint32` on a longer payload an error rather than a
/// silent prefix read.
macro_rules! impl_arithmetic {
    ($ser:ident, $de:ident, $ty:ty) => {
        #[doc = concat!("Serialize one `", stringify!($ty), "` into a fresh payload (pico `", stringify!($ser), "`).")]
        #[no_mangle]
        pub unsafe extern "C" fn $ser(bytes: *mut z_owned_bytes_t, data: $ty) -> ZResult {
            serialize_fixed(bytes, &data.to_le_bytes())
        }

        #[doc = concat!("Deserialize one `", stringify!($ty), "` from a whole payload (pico `", stringify!($de), "`).")]
        #[no_mangle]
        pub unsafe extern "C" fn $de(bytes: *const z_loaned_bytes_t, data: *mut $ty) -> ZResult {
            deserialize_fixed(bytes, data.cast::<u8>(), core::mem::size_of::<$ty>())
        }
    };
}

/// The body every `ze_serialize_<t>` of a fixed-width type shares: `le`, the value's
/// little-endian bytes, as a whole payload. Out of line so that each export is the conversion of
/// its own type and a call, and the payload is built by one copy of the code for all ten.
///
/// # Safety
/// `bytes` must be null or valid and writable.
#[inline(never)]
unsafe fn serialize_fixed(bytes: *mut z_owned_bytes_t, le: &[u8]) -> ZResult {
    guarded(|| {
        if bytes.is_null() {
            return Z_ERR_NULL;
        }
        #[cfg(feature = "serialize-quota")]
        if let Some(code) = one_value_past_the_quota(bytes, le.len()) {
            return code;
        }
        store_owned_bytes(bytes, ByteBuf::copy_of(le))
    })
}

/// The code a payload of one value of `n` bytes is refused with, `bytes` left empty, where the
/// value passes the process's quota, as a serializer of its own would refuse it; none where it
/// fits.
///
/// # Safety
/// `bytes` must be valid and writable.
#[cfg(feature = "serialize-quota")]
unsafe fn one_value_past_the_quota(bytes: *mut z_owned_bytes_t, n: usize) -> Option<ZResult> {
    if n <= quota_left() {
        return None;
    }
    *bytes = z_owned_bytes_t::null_value();
    Some(crate::bytes::no_room_code(NoRoom))
}

/// The body every `ze_deserialize_<t>` of a fixed-width type shares: the payload's
/// little-endian bytes written straight into the value at `out`, `width` bytes, in the host's
/// order, answered as pico's read and is-done check answer: a shorter payload is
/// `Z_ERR_DID_NOT_READ`, the value left as it was; a longer one is `Z_EDESERIALIZE`, the value
/// read from its first `width` bytes, as pico reads it before it finds bytes left. A null `out` is refused before
/// the payload is read. The export is the type's width and a jump: its value is not read through
/// a temporary of its own.
///
/// # Safety
/// `bytes` must be null or a live loaned payload; `out` null or valid for writes of `width`
/// bytes, the bytes of a type every pattern of which is a value.
#[inline(never)]
unsafe fn deserialize_fixed(bytes: *const z_loaned_bytes_t, out: *mut u8, width: usize) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    guarded(|| {
        let Some(buf) = bytes_read(bytes) else {
            return Z_ERR_NULL;
        };
        if buf.len() < width {
            return Z_ERR_DID_NOT_READ;
        }
        buf.copy_to(0, out, width);
        #[cfg(target_endian = "big")]
        core::slice::from_raw_parts_mut(out, width).reverse();
        if buf.len() == width {
            Z_OK
        } else {
            Z_EDESERIALIZE
        }
    })
}

impl_arithmetic!(ze_serialize_uint8, ze_deserialize_uint8, u8);
impl_arithmetic!(ze_serialize_uint16, ze_deserialize_uint16, u16);
impl_arithmetic!(ze_serialize_uint32, ze_deserialize_uint32, u32);
impl_arithmetic!(ze_serialize_uint64, ze_deserialize_uint64, u64);
impl_arithmetic!(ze_serialize_int8, ze_deserialize_int8, i8);
impl_arithmetic!(ze_serialize_int16, ze_deserialize_int16, i16);
impl_arithmetic!(ze_serialize_int32, ze_deserialize_int32, i32);
impl_arithmetic!(ze_serialize_int64, ze_deserialize_int64, i64);
impl_arithmetic!(ze_serialize_float, ze_deserialize_float, f32);
impl_arithmetic!(ze_serialize_double, ze_deserialize_double, f64);

/// Adopt a loaned writer into an owned one, emptying the source (pico
/// `z_bytes_writer_take_from_loaned`).
///
/// R311y559 — a symbol the census found missing. Hand-written rather than
/// emitted by `impl_value_ownership`
/// because that macro clears a THREE-slot pad and the writer carries four; an
/// under-wide clear would leave a stale pointer word in the source the caller
/// is entitled to reuse. Same reason, same shape as
/// [`z_encoding_take_from_loaned`](crate::encoding::z_encoding_take_from_loaned).
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a live loaned writer
/// this crate produced.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_take_from_loaned(
    dst: *mut z_owned_bytes_writer_t,
    src: *mut z_loaned_bytes_writer_t,
) -> ZResult {
    crate::abi::take_loaned(
        dst.cast(),
        src.cast(),
        core::mem::size_of::<z_owned_bytes_writer_t>(),
    )
}

// --- R311y559: the one-shot serialize / deserialize helpers ----------------
//
// Upstream's `ze_serialize_*` / `ze_deserialize_*` are the SINGLE-VALUE forms
// of the serializer family already above: each builds (or consumes) a whole
// payload holding exactly one value. They are written as compositions of the
// serializer rather than as parallel encoders, so the wire format has ONE
// definition — a second encoder here would be a copy that drifts, and the
// R311y532 slice-arrangement finding is what that drift looks like when only a
// foreign oracle can see it.

/// Serialize a length-prefixed byte buffer as a whole payload (pico
/// `ze_serialize_buf`).
///
/// # Safety
/// `bytes` must be valid and writable; `data` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_buf(
    bytes: *mut z_owned_bytes_t,
    data: *const u8,
    len: usize,
) -> ZResult {
    one_shot(bytes, data, len)
}

/// Serialize a loaned slice as a whole payload (pico `ze_serialize_slice`).
///
/// # Safety
/// `bytes` must be valid and writable; `slice` must be null or a live loaned
/// slice.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_slice(
    bytes: *mut z_owned_bytes_t,
    slice: *const crate::abi::z_loaned_slice_t,
) -> ZResult {
    let (data, len) = view_run(slice);
    one_shot(bytes, data, len)
}

/// Serialize a NUL-terminated string as a whole payload (pico
/// `ze_serialize_str`).
///
/// # Safety
/// `bytes` must be valid and writable; `value` must be null or a valid
/// NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_str(
    bytes: *mut z_owned_bytes_t,
    value: *const core::ffi::c_char,
) -> ZResult {
    let (data, len) = str_run(value);
    one_shot(bytes, data, len)
}

/// Serialize an explicitly-sized substring as a whole payload (pico
/// `ze_serialize_substr`).
///
/// # Safety
/// `bytes` must be valid and writable; `start` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_substr(
    bytes: *mut z_owned_bytes_t,
    start: *const core::ffi::c_char,
    len: usize,
) -> ZResult {
    one_shot(bytes, start.cast::<u8>(), len)
}

/// Serialize a loaned string as a whole payload (pico `ze_serialize_string`).
///
/// # Safety
/// `bytes` must be valid and writable; `s` must be null or a live loaned
/// string.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_string(
    bytes: *mut z_owned_bytes_t,
    s: *const crate::abi::z_loaned_string_t,
) -> ZResult {
    ze_serialize_slice(bytes, s.cast())
}

/// Serialize a boolean as a whole payload (pico `ze_serialize_bool`).
///
/// ONE byte, 0 or 1 — zenoh's serializer encodes a bool as a plain octet with
/// no length prefix, unlike every other value in this family. Written out
/// rather than routed through the length-prefixed buffer form for exactly that
/// reason.
///
/// # Safety
/// `bytes` must be valid and writable.
#[no_mangle]
pub unsafe extern "C" fn ze_serialize_bool(bytes: *mut z_owned_bytes_t, val: bool) -> ZResult {
    guarded(|| {
        if bytes.is_null() {
            return Z_ERR_NULL;
        }
        #[cfg(feature = "serialize-quota")]
        if let Some(code) = one_value_past_the_quota(bytes, 1) {
            return code;
        }
        let octet: [u8; 1] = [u8::from(val)];
        crate::bytes::z_bytes_copy_from_buf(bytes, octet.as_ptr(), 1)
    })
}

/// Build a payload holding the one length-prefixed run of `len` bytes at `data`, its length as
/// [`ze_serializer_serialize_sequence_length`] writes it and the run after it, both in one piece
/// of its own: the bytes zenoh-pico's one-shot form writes through a serializer of its own
/// (`vendor/zenoh-pico/src/api/serialization.c` @ `_Z_BUILD_BYTES_FROM_SERIALIZER(ze_serializer_serialize_buf(&serializer, data, len));`),
/// with no writer to make and finish. `bytes` is left null where it is refused: a null `data`
/// of some bytes, a run past the process's quota, or no room for the piece.
///
/// Shared by every length-prefixed `ze_serialize_*` above, each naming its value as the run the
/// serializer's own form of it writes, so this body is not generic and is never inlined: the five
/// doors call one copy of it.
///
/// # Safety
/// `bytes` must be null or valid and writable; `data` null with `len` zero, or `len` readable
/// bytes.
#[inline(never)]
unsafe fn one_shot(bytes: *mut z_owned_bytes_t, data: *const u8, len: usize) -> ZResult {
    guarded(|| {
        if bytes.is_null() {
            return Z_ERR_NULL;
        }
        *bytes = z_owned_bytes_t::null_value();
        let Some(run) = c_run(data, len) else {
            return Z_ERR_NULL;
        };
        let mut vle = [0u8; VLE_LEN];
        let n = encode_zint_into(&mut vle, len as u64);
        let Some(length) = vle.get(..n) else {
            return Z_ERR_GENERIC;
        };
        #[cfg(feature = "serialize-quota")]
        if let Some(code) = one_value_past_the_quota(bytes, n.saturating_add(len)) {
            return code;
        }
        store_owned_bytes(bytes, ByteBuf::copy_of_parts(&[length, run]))
    })
}

/// Read one length-prefixed slice out of a whole payload (pico
/// `ze_deserialize_slice`).
///
/// # Safety
/// `bytes` must be null or a live loaned payload; `dst` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserialize_slice(
    bytes: *const z_loaned_bytes_t,
    dst: *mut crate::abi::z_owned_slice_t,
) -> ZResult {
    deserialize_whole(bytes, dst, RecordAs::Slice)
}

/// The body both one-shot record forms share: the record at the start of `bytes` kept in `out` by
/// [`deserialize_record`]. A null payload is refused as one here, for a reader of it answers as a
/// reader of an empty one does.
///
/// # Safety
/// `bytes` must be null or a live loaned payload; `out` is null or a writable slice, or string, as
/// `kept` says.
#[inline(never)]
unsafe fn deserialize_whole(
    bytes: *const z_loaned_bytes_t,
    out: *mut z_owned_slice_t,
    kept: RecordAs,
) -> ZResult {
    if bytes.is_null() && !out.is_null() {
        // A slice's handle and a string's are laid out as a payload's.
        return crate::bytes::refuse_owned(out.cast());
    }
    let mut deserializer = ze_deserializer_from_bytes(bytes);
    deserialize_record(&mut deserializer, out, kept)
}

/// Read one length-prefixed string out of a whole payload (pico
/// `ze_deserialize_string`).
///
/// # Safety
/// `bytes` must be null or a live loaned payload; `str_out` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserialize_string(
    bytes: *const z_loaned_bytes_t,
    str_out: *mut crate::abi::z_owned_string_t,
) -> ZResult {
    deserialize_whole(bytes, str_out.cast(), RecordAs::String)
}

/// Read a boolean out of a whole payload (pico `ze_deserialize_bool`).
///
/// The mirror of [`ze_serialize_bool`]: one octet, 0 or 1, answered as pico's is: an empty
/// payload is `Z_ERR_DID_NOT_READ` and an octet above 1 `Z_EDESERIALIZE`, `dst` left as it was, and
/// a payload longer than one octet `Z_EDESERIALIZE` with `dst` read from its first.
///
/// # Safety
/// `bytes` must be null or a live loaned payload; `dst` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn ze_deserialize_bool(
    bytes: *const z_loaned_bytes_t,
    dst: *mut bool,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        let Some(buf) = bytes_read(bytes) else {
            return Z_ERR_NULL;
        };
        let mut octet = 0u8;
        if buf.copy_to(0, &mut octet, 1) == 0 {
            return Z_ERR_DID_NOT_READ;
        }
        if octet > 1 {
            return Z_EDESERIALIZE;
        }
        *dst = octet == 1;
        if buf.len() == 1 {
            Z_OK
        } else {
            Z_EDESERIALIZE
        }
    })
}

/// Adopt a loaned serializer into an owned one, emptying the source (pico
/// `ze_serializer_take_from_loaned`).
///
/// Hand-written for the same reason
/// [`z_bytes_writer_take_from_loaned`] is: the shared macro clears a
/// THREE-slot pad and this type carries four.
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a live loaned
/// serializer this crate produced.
#[no_mangle]
pub unsafe extern "C" fn ze_serializer_take_from_loaned(
    dst: *mut ze_owned_serializer_t,
    src: *mut ze_loaned_serializer_t,
) -> ZResult {
    crate::abi::take_loaned(
        dst.cast(),
        src.cast(),
        core::mem::size_of::<ze_owned_serializer_t>(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ABI a C program stack-allocates, and — the part that is easy to miss
    /// — the OFFSETS pico's `static inline` helpers depend on. Those helpers
    /// pass `&serializer->_writer` and `&deserializer->_reader` to exported
    /// functions, so a non-zero offset here is silent memory corruption rather
    /// than a link error.
    ///
    /// The sizes are words: pico's writer is a pointer and a vector of four (`size_t`
    /// capacity and length, the values pointer, the aliased flag padded to a word), its
    /// reader three `size_t` and a pointer, so 40 and 32 B on a 64-bit host and half that
    /// on a 32-bit one.
    #[test]
    fn serde_abi_matches_pico() {
        let word = core::mem::size_of::<*mut c_void>();
        assert_eq!(core::mem::size_of::<z_owned_bytes_writer_t>(), 5 * word);
        assert_eq!(core::mem::size_of::<z_moved_bytes_writer_t>(), 5 * word);
        assert_eq!(core::mem::size_of::<ze_owned_serializer_t>(), 5 * word);
        assert_eq!(core::mem::size_of::<ze_moved_serializer_t>(), 5 * word);
        assert_eq!(core::mem::size_of::<z_bytes_reader_t>(), 4 * word);
        assert_eq!(core::mem::size_of::<ze_deserializer_t>(), 4 * word);

        let d = ze_deserializer_t {
            _reader: z_bytes_reader_t::empty(),
        };
        assert_eq!(
            &d._reader as *const _ as usize - &d as *const _ as usize,
            0,
            "pico's inline deserialize helpers pass &deserializer->_reader"
        );
    }

    /// A reader shows the bytes after its position, none at or past the end, and moving past more
    /// than it shows leaves it at the end.
    #[test]
    fn a_reader_moves_no_further_than_its_end() {
        let held = ByteBuf::copy_of(b"abc").expect("room");
        let mut reader = z_bytes_reader_t {
            bytes: &held,
            len: held.len(),
            pos: 1,
            _reserved: 0,
        };
        let mut out = [0u8; 4];
        // SAFETY: `bytes` is a payload that outlives the reader; `out` holds four bytes.
        let peek = |reader: &z_bytes_reader_t, out: &mut [u8; 4]| unsafe {
            reader.peek(out.as_mut_ptr(), out.len())
        };
        assert_eq!((reader.left(), peek(&reader, &mut out)), (2, 2));
        assert_eq!(&out[..2], b"bc");
        reader.advance(usize::MAX);
        assert_eq!(
            (reader.pos, reader.left(), peek(&reader, &mut out)),
            (3, 0, 0)
        );
        reader.pos = 5;
        assert_eq!(
            (reader.left(), peek(&reader, &mut out)),
            (0, 0),
            "past the end, nothing"
        );
    }

    /// A payload a writer's appends made of pieces is read across them: the reader reads and
    /// seeks over all its bytes, a record whose length and body lie across two pieces is read
    /// whole, and a number or a bool of a payload of two pieces is read from both. Turned red by a
    /// reader that reads the first piece alone, or restarts a piece at its start.
    #[test]
    fn a_reader_and_the_deserializers_read_across_pieces() {
        let chain = |parts: &[&[u8]]| {
            let mut writer = ChainWriter::new();
            for part in parts {
                writer
                    .append(ByteBuf::copy_of(part).expect("room"))
                    .expect("room");
            }
            let buf = writer.finish();
            assert_eq!(buf.pieces(), parts.len());
            let mut owned = z_owned_bytes_t::null_value();
            // SAFETY: a value this test owns, dropped by the caller.
            assert_eq!(unsafe { store_owned_bytes(&mut owned, Ok(buf)) }, Z_OK);
            owned
        };
        // SAFETY: each pointer handed over points at a live value of its type, which outlives the
        // call, and each owned value is dropped once.
        unsafe {
            let mut whole = chain(&[b"ab", b"cde", b"f"]);
            let mut reader = z_bytes_get_reader(crate::bytes::z_bytes_loan(&whole));
            let mut out = [0u8; 8];
            assert_eq!(z_bytes_reader_read(&mut reader, out.as_mut_ptr(), 4), 4);
            assert_eq!(&out[..4], b"abcd");
            assert_eq!(z_bytes_reader_remaining(&reader), 2);
            assert_eq!(z_bytes_reader_seek(&mut reader, -3, 1), Z_OK);
            assert_eq!(z_bytes_reader_read(&mut reader, out.as_mut_ptr(), 8), 5);
            assert_eq!(&out[..5], b"bcdef");
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut whole));

            // A length of 3 and "xyz", cut after the length and inside the body.
            let mut record = chain(&[&[3, b'x'], b"y", b"z"]);
            let mut de = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&record));
            let mut slice = z_owned_slice_t::null_value();
            assert_eq!(ze_deserializer_deserialize_slice(&mut de, &mut slice), Z_OK);
            let data = crate::bytes::z_slice_data(crate::bytes::z_slice_loan(&slice));
            assert_eq!(core::slice::from_raw_parts(data, 3), b"xyz");
            assert!(ze_deserializer_is_done(&de));
            crate::bytes::z_slice_drop(crate::bytes::z_slice_move(&mut slice));
            let mut de = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&record));
            let mut text = z_owned_string_t::null_value();
            assert_eq!(ze_deserializer_deserialize_string(&mut de, &mut text), Z_OK);
            assert_eq!(
                crate::bytes::z_string_len(crate::bytes::z_string_loan(&text)),
                3
            );
            crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut text));
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut record));

            let mut number = chain(&[&[0x01, 0x02], &[0x03, 0x04]]);
            let mut value = 0u32;
            assert_eq!(
                ze_deserialize_uint32(crate::bytes::z_bytes_loan(&number), &mut value),
                Z_OK
            );
            assert_eq!(value, 0x0403_0201);
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut number));

            let mut flag = chain(&[&[1], &[0]]);
            let mut read = false;
            assert_eq!(
                ze_deserialize_bool(crate::bytes::z_bytes_loan(&flag), &mut read),
                Z_EDESERIALIZE,
                "longer than one octet"
            );
            assert!(read, "read from its first octet");
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut flag));
        }
    }

    /// An appended payload a delivered sample lent is read where its marshal holds it: its bytes
    /// land in the writer as a piece of their own, copied, and the moved slot is spent. A payload moved
    /// to a writer that is not there is spent all the same.
    #[test]
    fn an_appended_lent_payload_is_read_where_it_lies() {
        let lent_bytes = *b"lent";
        // SAFETY: `lent_bytes` outlives `held`, and every pointer handed over is null or points
        // at a live value of its type that outlives the call.
        unsafe {
            let held = ByteBuf::lent(&lent_bytes);
            let mut writer = z_owned_bytes_writer_t::null_value();
            assert_eq!(z_bytes_writer_empty(&mut writer), Z_OK);
            let loaned = &mut writer as *mut _ as *mut z_loaned_bytes_writer_t;
            let mut lent = z_moved_bytes_t {
                _this: z_owned_bytes_t::borrowed(&held),
            };
            assert_eq!(z_bytes_writer_append(loaned, &mut lent), Z_OK);
            assert!(lent._this.handle.is_null(), "the borrow is spent");
            let mut bytes = core::mem::zeroed();
            z_bytes_writer_finish(
                &mut writer as *mut _ as *mut z_moved_bytes_writer_t,
                &mut bytes,
            );
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
            assert_eq!(buf.as_slice(), b"lent");
            assert_eq!(buf.piece(0), Some(&b"lent"[..]));
            assert_eq!(buf.piece(1), None);
            assert_ne!(
                buf.piece(0).map(<[u8]>::as_ptr),
                Some(lent_bytes.as_ptr()),
                "copied"
            );
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));

            let mut owned = z_owned_bytes_t::null_value();
            let copied = crate::bytes::z_bytes_copy_from_buf(&mut owned, b"own".as_ptr(), 3);
            assert_eq!(copied, Z_OK);
            let mut moved = z_moved_bytes_t { _this: owned };
            assert_eq!(
                z_bytes_writer_append(core::ptr::null_mut(), &mut moved),
                Z_ERR_NULL
            );
            assert!(moved._this.handle.is_null(), "the payload is spent");
        }
    }

    /// A serializer handle and a writer handle must be interchangeable at the
    /// ABI, because pico's header hands one to the other's functions.
    #[test]
    fn a_serializer_is_a_writer() {
        unsafe {
            let mut serializer = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut serializer), Z_OK);
            // Exactly what `ze_serializer_serialize_float` does in pico's
            // header: take the address of the serializer's first field and call
            // the WRITER function with it.
            let as_writer = &mut serializer as *mut _ as *mut z_loaned_bytes_writer_t;
            let payload = [1u8, 2, 3];
            assert_eq!(
                z_bytes_writer_write_all(as_writer, payload.as_ptr(), payload.len()),
                Z_OK
            );
            let mut bytes = core::mem::zeroed();
            ze_serializer_finish(
                &mut serializer as *mut _ as *mut ze_moved_serializer_t,
                &mut bytes,
            );
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
            assert_eq!(buf.as_slice(), &[1, 2, 3]);
        }
    }

    /// A serializer whose quota leaves `quota` bytes, in a serializer's struct.
    #[cfg(feature = "serialize-quota")]
    fn serializer_under(quota: usize) -> ze_owned_serializer_t {
        let mut serializer = ze_owned_serializer_t::null_value();
        let state = WriterState {
            writer: ChainWriter::new(),
            left: quota,
        };
        // SAFETY: a struct of the test's own, which holds no state.
        unsafe {
            store_state(
                (&mut serializer as *mut ze_owned_serializer_t).cast(),
                state,
            )
        };
        serializer
    }

    /// A serializer under a quota refuses a write past it whole with pico's code for a write its
    /// writer cannot hold, a length and the run it prefixes as one value, the writer's door its
    /// header's helpers write numbers through held to it as well; a writer is under none, and a
    /// serializer made with nothing stated under none. Turned red by a door that writes into the
    /// buffer without its quota.
    #[cfg(feature = "serialize-quota")]
    #[test]
    fn a_serializer_refuses_a_write_past_its_quota_whole() {
        use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        unsafe {
            let mut serializer = serializer_under(6);
            // One pointer for both loans: a second borrow of the serializer would end the first.
            let at = core::ptr::from_mut(&mut serializer);
            let as_writer = at.cast::<z_loaned_bytes_writer_t>();
            let loaned = at.cast::<ze_loaned_serializer_t>();
            assert_eq!(
                z_bytes_writer_write_all(as_writer, [1u8, 2].as_ptr(), 2),
                Z_OK
            );
            assert_eq!(
                ze_serializer_serialize_buf(loaned, [7u8; 4].as_ptr(), 4),
                Z_ERR_SYSTEM_OUT_OF_MEMORY,
                "a length and four bytes in the four left"
            );
            assert_eq!(
                ze_serializer_serialize_buf(loaned, [7u8; 3].as_ptr(), 3),
                Z_OK
            );
            assert_eq!(
                z_bytes_writer_write_all(as_writer, [9u8].as_ptr(), 1),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            let mut bytes = core::mem::zeroed();
            ze_serializer_finish(
                &mut serializer as *mut _ as *mut ze_moved_serializer_t,
                &mut bytes,
            );
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
            assert_eq!(buf.copied().expect("room").as_slice(), &[1, 2, 3, 7, 7, 7]);
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));

            let mut writer = core::mem::zeroed();
            assert_eq!(z_bytes_writer_empty(&mut writer), Z_OK);
            let state = writer_mut(&mut writer as *mut _ as *mut c_void).expect("a writer");
            assert_eq!(state.left, usize::MAX, "a writer is under no quota");
            z_bytes_writer_drop(z_bytes_writer_move(&mut writer));
            let mut made = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut made), Z_OK);
            let state = writer_mut(&mut made as *mut _ as *mut c_void).expect("a serializer");
            assert_eq!(state.left, usize::MAX, "every preset states no quota");
            ze_serializer_drop(ze_serializer_move(&mut made));
        }
    }

    /// A sequence's length is pico's `zsize`, the protocol's VLE, whose ninth byte of a length of
    /// 2^63 or more is the last: 2^63 is nine bytes of `0x80`, as pico's encoder writes it
    /// (`vendor/zenoh-pico/src/protocol/codec.c` @ `if (len != VLE_LEN) {`), where the
    /// serialization format's LEB128, zenoh-c's, writes ten.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn a_length_of_two_to_the_sixty_third_is_picos_nine_bytes() {
        unsafe {
            let mut serializer = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut serializer), Z_OK);
            let loaned = &mut serializer as *mut _ as *mut ze_loaned_serializer_t;
            assert_eq!(
                ze_serializer_serialize_sequence_length(loaned, 1 << 63),
                Z_OK
            );
            let mut bytes = core::mem::zeroed();
            ze_serializer_finish(
                &mut serializer as *mut _ as *mut ze_moved_serializer_t,
                &mut bytes,
            );
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
            assert_eq!(buf.as_slice(), &[0x80; 9]);
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
        }
    }

    /// A build whose serializers keep no quota holds a serializer's buffer alone, in its bytes,
    /// and writes a length-prefixed run and a number as pico's serializer does. Turned red by a
    /// quota, or a count of it, kept in a build without the capability.
    #[cfg(not(feature = "serialize-quota"))]
    #[test]
    fn a_serializer_without_a_quota_is_its_buffer_alone() {
        assert_eq!(
            core::mem::size_of::<WriterState>(),
            core::mem::size_of::<ChainWriter>()
        );
        unsafe {
            let mut serializer = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut serializer), Z_OK);
            let loaned = &mut serializer as *mut _ as *mut ze_loaned_serializer_t;
            assert_eq!(
                ze_serializer_serialize_buf(loaned, [7u8; 3].as_ptr(), 3),
                Z_OK
            );
            let mut bytes = core::mem::zeroed();
            ze_serializer_finish(
                &mut serializer as *mut _ as *mut ze_moved_serializer_t,
                &mut bytes,
            );
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
            assert_eq!(buf.copied().expect("room").as_slice(), &[3, 7, 7, 7]);
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
            let mut one = core::mem::zeroed();
            assert_eq!(ze_serialize_bool(&mut one, true), Z_OK);
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&one)).expect("payload");
            assert_eq!(buf.as_slice(), &[1]);
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut one));
        }
    }

    /// A write of no bytes needs no source and writes nothing, one of some refuses a null source,
    /// and a null writer refuses either; a length-prefixed run of no bytes is its length alone.
    /// Turned red by a null source read for an empty write, or by a null writer taken for one.
    #[test]
    fn a_write_of_no_bytes_needs_no_source_but_a_writer() {
        unsafe {
            let mut serializer = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut serializer), Z_OK);
            // One pointer for both loans: a second borrow of the serializer would end the first.
            let at = core::ptr::from_mut(&mut serializer);
            let as_writer = at.cast::<z_loaned_bytes_writer_t>();
            let loaned = at.cast::<ze_loaned_serializer_t>();
            assert_eq!(
                z_bytes_writer_write_all(as_writer, core::ptr::null(), 0),
                Z_OK
            );
            assert_eq!(
                z_bytes_writer_write_all(as_writer, core::ptr::null(), 3),
                Z_ERR_NULL
            );
            assert_eq!(
                z_bytes_writer_write_all(core::ptr::null_mut(), [1u8].as_ptr(), 0),
                Z_ERR_NULL
            );
            assert_eq!(
                ze_serializer_serialize_buf(loaned, core::ptr::null(), 0),
                Z_OK
            );
            assert_eq!(
                ze_serializer_serialize_buf(loaned, core::ptr::null(), 2),
                Z_ERR_NULL
            );
            assert_eq!(
                ze_serializer_serialize_buf(core::ptr::null_mut(), [1u8].as_ptr(), 1),
                Z_ERR_NULL
            );
            let mut bytes = core::mem::zeroed();
            ze_serializer_finish(
                &mut serializer as *mut _ as *mut ze_moved_serializer_t,
                &mut bytes,
            );
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
            assert_eq!(
                buf.as_slice(),
                &[0u8],
                "the empty run's length and nothing else"
            );
        }
    }

    /// The `<vle len><bytes>` shape, and that the reader consumes exactly what
    /// the writer produced.
    #[test]
    fn a_string_round_trips_through_the_length_prefix() {
        unsafe {
            let mut serializer = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut serializer), Z_OK);
            let loaned = &mut serializer as *mut _ as *mut ze_loaned_serializer_t;
            assert_eq!(ze_serializer_serialize_sequence_length(loaned, 2), Z_OK);
            assert_eq!(ze_serializer_serialize_str(loaned, c"alpha".as_ptr()), Z_OK);
            assert_eq!(ze_serializer_serialize_str(loaned, c"beta".as_ptr()), Z_OK);

            let mut bytes = core::mem::zeroed();
            ze_serializer_finish(
                &mut serializer as *mut _ as *mut ze_moved_serializer_t,
                &mut bytes,
            );

            // 1 (count) + 1+5 + 1+4 = 12 bytes, all length-prefixed.
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
            assert_eq!(buf.len(), 12, "unexpected wire length: {buf:?}");

            let mut d = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&bytes));
            let mut count = 0usize;
            assert_eq!(
                ze_deserializer_deserialize_sequence_length(&mut d, &mut count),
                Z_OK
            );
            assert_eq!(count, 2);
            for expected in ["alpha", "beta"] {
                let mut s = core::mem::zeroed();
                assert_eq!(ze_deserializer_deserialize_string(&mut d, &mut s), Z_OK);
                let ls = crate::bytes::z_string_loan(&s);
                let data = crate::bytes::z_string_data(ls);
                let len = crate::bytes::z_string_len(ls);
                let got = core::str::from_utf8(core::slice::from_raw_parts(data as *const u8, len))
                    .unwrap();
                assert_eq!(got, expected);
            }
            assert!(
                ze_deserializer_is_done(&d),
                "the reader must land exactly at the end"
            );
        }
    }

    /// A record whose body is shorter than its length is `Z_ERR_DID_NOT_READ` with the reader
    /// past what was there, as pico's read of the body moves it; a length cut short is
    /// `Z_ERR_MESSAGE_DESERIALIZATION_FAILED` with the reader at the end, as pico reads it a byte at
    /// a time. The value a refusal leaves is null, whatever the program's variable held. Turned red
    /// by a short body answered with another code, by a reader left before the bytes pico's read
    /// consumed, or by a value written only once its record is read (`deserialize_record`).
    #[test]
    fn a_truncated_record_is_answered_as_picos_read_answers_it() {
        unsafe {
            // `<len=9>` followed by only 2 bytes.
            let mut bytes = core::mem::zeroed();
            store_owned_bytes(&mut bytes, ByteBuf::copy_of(&[9u8, 0xAA, 0xBB]));
            let mut d = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&bytes));
            // What a C program's uninitialized variable may hold.
            let mut s: z_owned_string_t = core::mem::zeroed();
            core::ptr::from_mut(&mut s).write_bytes(0xAA, 1);
            assert_eq!(
                ze_deserializer_deserialize_string(&mut d, &mut s),
                Z_ERR_DID_NOT_READ
            );
            assert!(!crate::bytes::z_internal_string_check(&s));
            assert_eq!(
                d._reader.pos, 3,
                "the reader is past the bytes that were there"
            );

            // A length whose continuation bit promises a byte the payload does not hold.
            let mut bytes = core::mem::zeroed();
            store_owned_bytes(&mut bytes, ByteBuf::copy_of(&[0x80u8, 0x80]));
            let mut d = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&bytes));
            let mut slice: z_owned_slice_t = core::mem::zeroed();
            core::ptr::from_mut(&mut slice).write_bytes(0xAA, 1);
            assert_eq!(
                ze_deserializer_deserialize_slice(&mut d, &mut slice),
                Z_ERR_MESSAGE_DESERIALIZATION_FAILED
            );
            assert!(!crate::bytes::z_internal_slice_check(&slice));
            assert_eq!(d._reader.pos, 2, "a cut length is read to the end");
            let mut d = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&bytes));
            let mut count = 7usize;
            assert_eq!(
                ze_deserializer_deserialize_sequence_length(&mut d, &mut count),
                Z_ERR_MESSAGE_DESERIALIZATION_FAILED
            );
            assert_eq!(count, 7, "a refused count is not written");
        }
    }

    /// The record deserializers read one record through one body: a slice and a string read the
    /// same bytes and move the reader past them alike, a null destination is `Z_ERR_NULL` with the
    /// reader left, and so is a null deserializer. Turned red by a reader moved
    /// before the record is kept, or by a destination the record is not kept in.
    #[test]
    fn a_slice_and_a_string_read_a_record_alike() {
        unsafe {
            let mut bytes = core::mem::zeroed();
            store_owned_bytes(&mut bytes, ByteBuf::copy_of(&[2u8, b'h', b'i', 1, b'!']));
            let mut d = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&bytes));
            assert_eq!(
                ze_deserializer_deserialize_slice(&mut d, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                ze_deserializer_deserialize_string(&mut d, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(d._reader.pos, 0, "a refused destination leaves the reader");
            let mut slice = core::mem::zeroed();
            assert_eq!(ze_deserializer_deserialize_slice(&mut d, &mut slice), Z_OK);
            assert_eq!(d._reader.pos, 3);
            let ls = crate::bytes::z_slice_loan(&slice);
            assert_eq!(
                core::slice::from_raw_parts(
                    crate::bytes::z_slice_data(ls),
                    crate::bytes::z_slice_len(ls)
                ),
                b"hi"
            );
            let mut s = core::mem::zeroed();
            assert_eq!(ze_deserializer_deserialize_string(&mut d, &mut s), Z_OK);
            assert_eq!(d._reader.pos, 5);
            let ls = crate::bytes::z_string_loan(&s);
            assert_eq!(
                core::slice::from_raw_parts(
                    crate::bytes::z_string_data(ls) as *const u8,
                    crate::bytes::z_string_len(ls)
                ),
                b"!"
            );
            assert!(ze_deserializer_is_done(&d));
            assert_eq!(
                ze_deserializer_deserialize_slice(core::ptr::null_mut(), &mut slice),
                Z_ERR_NULL
            );
        }
    }

    /// A length prefix past what this host's `size_t` holds is never read as its low bits.
    /// 2^32 + 1 is the count a 32-bit host would read as 1, and it is followed here by exactly
    /// one byte: a short record the writer never wrote. A host whose `size_t` holds the count
    /// reads it and finds the body short (`Z_ERR_DID_NOT_READ`, the reader at the end); one whose
    /// `size_t` does not refuses the count (`Z_ERR_MESSAGE_DESERIALIZATION_FAILED`, the reader
    /// past the length), as pico's zsize decode refuses it.
    #[test]
    fn a_length_past_the_hosts_size_t_is_not_read_as_its_low_bits() {
        let big: u64 = (1 << 32) + 1;
        let mut prefix = [0u8; VLE_LEN];
        let used = encode_zint_into(&mut prefix, big);
        let mut payload = prefix[..used].to_vec();
        payload.push(0xAB);
        unsafe {
            let mut bytes = core::mem::zeroed();
            store_owned_bytes(&mut bytes, ByteBuf::copy_of(&payload));
            let mut d = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&bytes));
            let mut s = core::mem::zeroed();
            let rc = ze_deserializer_deserialize_slice(&mut d, &mut s);
            match usize::try_from(big) {
                Ok(_) => {
                    assert_eq!(rc, Z_ERR_DID_NOT_READ, "a record longer than the payload");
                    assert_eq!(d._reader.pos, payload.len());
                }
                Err(_) => {
                    assert_eq!(rc, Z_ERR_MESSAGE_DESERIALIZATION_FAILED);
                    assert_eq!(d._reader.pos, used);
                }
            }

            let mut d = ze_deserializer_from_bytes(crate::bytes::z_bytes_loan(&bytes));
            let mut count = 0usize;
            let rc = ze_deserializer_deserialize_sequence_length(&mut d, &mut count);
            match usize::try_from(big) {
                Ok(fits) => {
                    assert_eq!(rc, Z_OK);
                    assert_eq!(count, fits);
                }
                Err(_) => {
                    assert_eq!(rc, Z_ERR_MESSAGE_DESERIALIZATION_FAILED);
                    assert_eq!(count, 0, "a count this size_t cannot hold is not written");
                }
            }
            assert_eq!(d._reader.pos, used, "the length is read either way");
        }
    }

    /// The arithmetic pair is FIXED-WIDTH LITTLE-ENDIAN, and the deserialize
    /// half rejects a payload that is not exactly the type's width.
    #[test]
    fn arithmetic_is_fixed_width_little_endian() {
        unsafe {
            let mut bytes = core::mem::zeroed();
            assert_eq!(ze_serialize_uint32(&mut bytes, 0x0403_0201), Z_OK);
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
            assert_eq!(
                buf.as_slice(),
                &[0x01, 0x02, 0x03, 0x04],
                "uint32 must be 4 raw LE bytes, not a VLE"
            );

            let mut out = 0u32;
            assert_eq!(
                ze_deserialize_uint32(crate::bytes::z_bytes_loan(&bytes), &mut out),
                Z_OK
            );
            assert_eq!(out, 0x0403_0201);

            let mut longer = core::mem::zeroed();
            store_owned_bytes(&mut longer, ByteBuf::copy_of(&[1u8, 2, 3, 4, 5]));
            assert_eq!(
                ze_deserialize_uint32(crate::bytes::z_bytes_loan(&longer), &mut out),
                Z_EDESERIALIZE,
                "a payload longer than the type must be rejected, not truncated"
            );
        }
    }

    /// Every fixed-width type goes through the one serialize body and the one deserialize body:
    /// each width round-trips as its little-endian bytes; a payload one byte short is
    /// `Z_ERR_DID_NOT_READ` with the value left, one byte long `Z_EDESERIALIZE` with the value read
    /// from its first bytes, as pico's is-done check answers after its read; a null payload and a
    /// null destination are refused with the value left as it was.
    #[test]
    fn every_width_shares_one_body_and_its_refusals() {
        unsafe fn payload(raw: &[u8]) -> z_owned_bytes_t {
            let mut bytes = core::mem::zeroed();
            store_owned_bytes(&mut bytes, ByteBuf::copy_of(raw));
            bytes
        }
        unsafe fn written(bytes: &z_owned_bytes_t) -> &[u8] {
            bytes_ref(crate::bytes::z_bytes_loan(bytes))
                .expect("payload")
                .as_slice()
        }
        unsafe fn release(mut bytes: z_owned_bytes_t) {
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
        }
        unsafe {
            let mut bytes = core::mem::zeroed();
            assert_eq!(ze_serialize_int16(&mut bytes, -2), Z_OK);
            assert_eq!(written(&bytes), &[0xFE, 0xFF]);
            let mut i16_out = 0i16;
            assert_eq!(
                ze_deserialize_int16(crate::bytes::z_bytes_loan(&bytes), &mut i16_out),
                Z_OK
            );
            assert_eq!(i16_out, -2);
            release(bytes);

            let mut bytes = core::mem::zeroed();
            assert_eq!(ze_serialize_uint64(&mut bytes, 0x0807_0605_0403_0201), Z_OK);
            assert_eq!(written(&bytes), &[1, 2, 3, 4, 5, 6, 7, 8]);
            let mut u64_out = 0u64;
            assert_eq!(
                ze_deserialize_uint64(crate::bytes::z_bytes_loan(&bytes), &mut u64_out),
                Z_OK
            );
            assert_eq!(u64_out, 0x0807_0605_0403_0201);
            release(bytes);

            let mut bytes = core::mem::zeroed();
            assert_eq!(ze_serialize_double(&mut bytes, 1.5), Z_OK);
            assert_eq!(written(&bytes), &1.5f64.to_le_bytes());
            let mut f64_out = 0f64;
            assert_eq!(
                ze_deserialize_double(crate::bytes::z_bytes_loan(&bytes), &mut f64_out),
                Z_OK
            );
            assert_eq!(f64_out, 1.5);
            release(bytes);

            let mut bytes = core::mem::zeroed();
            assert_eq!(ze_serialize_uint8(&mut bytes, 0xA5), Z_OK);
            assert_eq!(written(&bytes), &[0xA5]);
            let mut u8_out = 0u8;
            assert_eq!(
                ze_deserialize_uint8(crate::bytes::z_bytes_loan(&bytes), &mut u8_out),
                Z_OK
            );
            assert_eq!(u8_out, 0xA5);
            release(bytes);

            let short = payload(&[1, 2, 3]);
            let mut kept = 7u32;
            assert_eq!(
                ze_deserialize_uint32(crate::bytes::z_bytes_loan(&short), &mut kept),
                Z_ERR_DID_NOT_READ,
                "a payload shorter than the type is refused"
            );
            assert_eq!(kept, 7, "a refused read leaves the value");
            release(short);
            let long = payload(&[1, 2, 3, 4, 5]);
            assert_eq!(
                ze_deserialize_uint32(crate::bytes::z_bytes_loan(&long), &mut kept),
                Z_EDESERIALIZE
            );
            assert_eq!(
                kept, 0x0403_0201,
                "the value is read before the bytes left are found"
            );
            kept = 7;
            assert_eq!(
                ze_deserialize_uint32(core::ptr::null(), &mut kept),
                Z_ERR_NULL,
                "no payload is refused"
            );
            assert_eq!(kept, 7);
            assert_eq!(
                ze_deserialize_uint32(crate::bytes::z_bytes_loan(&long), core::ptr::null_mut()),
                Z_ERR_NULL,
                "no destination is refused"
            );
            release(long);
            assert_eq!(
                ze_serialize_uint32(core::ptr::null_mut(), 1),
                Z_ERR_NULL,
                "no payload to write is refused"
            );
        }
    }

    /// A bool is one octet, 0 or 1, answered as pico's is: an empty payload is
    /// `Z_ERR_DID_NOT_READ` and an octet above 1 `Z_EDESERIALIZE`, `dst` left as it was, a longer
    /// payload `Z_EDESERIALIZE` with `dst` read from its first octet. Turned red by an octet above 1
    /// read as a value, by a `dst` a refusal wrote, or by a length refused with another code.
    #[test]
    fn a_bool_is_read_as_picos_is() {
        unsafe fn read(raw: &[u8]) -> (ZResult, bool) {
            let mut bytes = core::mem::zeroed();
            store_owned_bytes(&mut bytes, ByteBuf::copy_of(raw));
            let mut dst = true;
            let rc = ze_deserialize_bool(crate::bytes::z_bytes_loan(&bytes), &mut dst);
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
            (rc, dst)
        }
        unsafe {
            assert_eq!(read(&[1]), (Z_OK, true));
            assert_eq!(read(&[0]), (Z_OK, false));
            assert_eq!(read(&[]), (Z_ERR_DID_NOT_READ, true));
            assert_eq!(read(&[2]), (Z_EDESERIALIZE, true));
            assert_eq!(read(&[1, 0]), (Z_EDESERIALIZE, true));
            assert_eq!(read(&[0, 0]), (Z_EDESERIALIZE, false));
            assert_eq!(read(&[3, 0]), (Z_EDESERIALIZE, true));
            let mut dst = true;
            assert_eq!(ze_deserialize_bool(core::ptr::null(), &mut dst), Z_ERR_NULL);
            assert!(dst, "a refused read leaves the value");
        }
    }

    /// A seek walks from its origin toward its target and stops at the first or the last byte, as
    /// pico's does: a target outside the bytes answers `Z_ERR_DID_NOT_READ` with the reader at the
    /// start or the end, and an origin none of `SEEK_SET`, `SEEK_CUR` and `SEEK_END` answers
    /// `Z_ERR_GENERIC` with the reader where it was. Turned red by a seek out of range that leaves
    /// the reader where it was, or by another code for either refusal.
    #[test]
    fn a_seek_stops_where_picos_walk_stops() {
        let held = ByteBuf::copy_of(b"abcd").expect("room");
        let mut reader = z_bytes_reader_t {
            bytes: &held,
            len: held.len(),
            pos: 0,
            _reserved: 0,
        };
        let mut seek = |offset: i64, origin: core::ffi::c_int| {
            // SAFETY: `reader` is valid and its bytes live in `held`.
            let rc = unsafe { z_bytes_reader_seek(&mut reader, offset, origin) };
            (rc, reader.pos)
        };
        assert_eq!(seek(2, 0), (Z_OK, 2));
        assert_eq!(seek(1, 1), (Z_OK, 3));
        assert_eq!(seek(-3, 1), (Z_OK, 0));
        assert_eq!(seek(-1, 2), (Z_OK, 3));
        assert_eq!(seek(0, 2), (Z_OK, 4));
        assert_eq!(
            seek(5, 0),
            (Z_ERR_DID_NOT_READ, 4),
            "past the end stops at the end"
        );
        assert_eq!(
            seek(-5, 1),
            (Z_ERR_DID_NOT_READ, 0),
            "before the start stops at it"
        );
        assert_eq!(seek(2, 1), (Z_OK, 2));
        assert_eq!(
            seek(-1, 0),
            (Z_ERR_DID_NOT_READ, 0),
            "a negative SEEK_SET is at 0"
        );
        assert_eq!(seek(3, 1), (Z_OK, 3));
        assert_eq!(
            seek(1, 2),
            (Z_ERR_DID_NOT_READ, 4),
            "past SEEK_END is at the end"
        );
        assert_eq!(seek(-9, 2), (Z_ERR_DID_NOT_READ, 0));
        assert_eq!(seek(i64::MIN, 1), (Z_ERR_DID_NOT_READ, 0));
        assert_eq!(seek(i64::MAX, 1), (Z_ERR_DID_NOT_READ, 4));
        assert_eq!(
            seek(1, 7),
            (Z_ERR_GENERIC, 4),
            "an unknown origin moves nothing"
        );
        // SAFETY: a null reader is refused before it is read.
        assert_eq!(
            unsafe { z_bytes_reader_seek(core::ptr::null_mut(), 0, 0) },
            Z_ERR_NULL
        );
    }

    /// Every length-prefixed one-shot form writes the run its serializer form writes, through the
    /// one body, in one piece: the length, then the bytes; a null value is refused; a run
    /// with no bytes behind it is refused with the destination left null, and so is no
    /// destination. Turned red by a one-shot form that writes through a writer's cuts.
    #[test]
    fn every_length_prefixed_one_shot_form_writes_one_run() {
        unsafe fn written(bytes: &z_owned_bytes_t) -> alloc::vec::Vec<u8> {
            let buf = bytes_ref(crate::bytes::z_bytes_loan(bytes)).expect("payload");
            assert!(buf.pieces() <= 1, "one piece, its length and its run");
            buf.as_slice().to_vec()
        }
        unsafe fn release(mut bytes: z_owned_bytes_t) {
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
        }
        let abc = [3u8, b'a', b'b', b'c'];
        unsafe {
            let mut bytes = core::mem::zeroed();
            assert_eq!(ze_serialize_buf(&mut bytes, b"abc".as_ptr(), 3), Z_OK);
            assert_eq!(written(&bytes), abc, "a buffer");
            release(bytes);

            let mut bytes = core::mem::zeroed();
            assert_eq!(ze_serialize_substr(&mut bytes, c"abcdef".as_ptr(), 3), Z_OK);
            assert_eq!(written(&bytes), abc, "the first three bytes of a string");
            release(bytes);

            let mut bytes = core::mem::zeroed();
            assert_eq!(ze_serialize_str(&mut bytes, c"abc".as_ptr()), Z_OK);
            assert_eq!(written(&bytes), abc, "a C string without its terminator");
            release(bytes);

            let mut bytes = core::mem::zeroed();
            assert_eq!(ze_serialize_str(&mut bytes, c"".as_ptr()), Z_OK);
            assert_eq!(written(&bytes), [0u8], "an empty string is a run of none");
            release(bytes);
            let mut bytes = z_owned_bytes_t::null_value();
            for refused in [
                ze_serialize_str(&mut bytes, core::ptr::null()),
                ze_serialize_slice(&mut bytes, core::ptr::null()),
                ze_serialize_string(&mut bytes, core::ptr::null()),
            ] {
                assert_eq!(refused, Z_ERR_NULL, "a null value is no run");
            }
            assert!(!crate::bytes::z_internal_bytes_check(&bytes));

            let mut slice = core::mem::zeroed();
            assert_eq!(
                crate::bytes::z_slice_copy_from_buf(&mut slice, b"abc".as_ptr(), 3),
                Z_OK
            );
            let mut bytes = core::mem::zeroed();
            assert_eq!(
                ze_serialize_slice(&mut bytes, crate::bytes::z_slice_loan(&slice)),
                Z_OK
            );
            assert_eq!(written(&bytes), abc, "a slice");
            release(bytes);
            crate::bytes::z_slice_drop(crate::bytes::z_slice_move(&mut slice));

            let mut string = core::mem::zeroed();
            assert_eq!(store_owned_string(&mut string, b"abc"), Z_OK);
            let mut bytes = core::mem::zeroed();
            assert_eq!(
                ze_serialize_string(&mut bytes, crate::bytes::z_string_loan(&string)),
                Z_OK
            );
            assert_eq!(written(&bytes), abc, "an owned string");
            release(bytes);
            crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut string));

            let mut bytes = z_owned_bytes_t {
                handle: core::ptr::NonNull::<u8>::dangling().as_ptr().cast(),
                _pad: [core::ptr::null_mut(); 3],
            };
            assert_eq!(
                ze_serialize_buf(&mut bytes, core::ptr::null(), 2),
                Z_ERR_NULL,
                "two bytes with nothing behind them are refused"
            );
            assert!(
                !crate::bytes::z_internal_bytes_check(&bytes),
                "the destination is left null"
            );
            assert_eq!(
                ze_serialize_buf(core::ptr::null_mut(), b"abc".as_ptr(), 3),
                Z_ERR_NULL,
                "no destination is refused"
            );
        }
    }

    /// A writer's state is the words of its struct: the null value is no writer, and a write makes it
    /// an empty one that takes the bytes; an empty writer is one; a written writer moved with `z_bytes_writer_take` takes its
    /// bytes along, the source left null, and finishes into all it was written, left null; a
    /// dropped one is left null. Turned red by a take, a finish or a drop that leaves the words of
    /// a state behind, which the check then reads as a writer.
    #[test]
    fn a_writers_state_moves_with_its_words() {
        unsafe {
            let mut first = z_owned_bytes_writer_t::null_value();
            assert!(
                !z_internal_bytes_writer_check(&first),
                "the null value is no writer"
            );
            assert_eq!(z_bytes_writer_empty(&mut first), Z_OK);
            assert!(
                z_internal_bytes_writer_check(&first),
                "an empty writer is one"
            );
            assert_eq!(
                z_bytes_writer_write_all(z_bytes_writer_loan_mut(&mut first), b"ab".as_ptr(), 2),
                Z_OK
            );
            let mut second = z_owned_bytes_writer_t::null_value();
            z_bytes_writer_take(&mut second, z_bytes_writer_move(&mut first));
            assert!(
                !z_internal_bytes_writer_check(&first),
                "the source is left null"
            );
            assert_eq!(
                z_bytes_writer_write_all(z_bytes_writer_loan_mut(&mut second), b"cd".as_ptr(), 2),
                Z_OK
            );
            let mut bytes = core::mem::zeroed();
            z_bytes_writer_finish(z_bytes_writer_move(&mut second), &mut bytes);
            assert!(
                !z_internal_bytes_writer_check(&second),
                "a finished writer is left null"
            );
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
            assert_eq!(buf.copied().expect("room").as_slice(), b"abcd");
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
            let mut dropped = z_owned_bytes_writer_t::null_value();
            assert_eq!(z_bytes_writer_empty(&mut dropped), Z_OK);
            assert_eq!(
                z_bytes_writer_write_all(z_bytes_writer_loan_mut(&mut dropped), b"ef".as_ptr(), 2),
                Z_OK
            );
            z_bytes_writer_drop(z_bytes_writer_move(&mut dropped));
            assert!(
                !z_internal_bytes_writer_check(&dropped),
                "a dropped writer is left null"
            );
        }
    }

    /// A serializer's state and a writer's lie in the words of the program's own struct, so a round
    /// of either, from its empty to its finish into a payload, asks the heap for nothing once the
    /// payload arena is reserved: with every allocation refused it answers as it does
    /// with a heap. Turned red by a state boxed on the heap, which the refused heap answers with
    /// `Z_ERR_SYSTEM_OUT_OF_MEMORY` and a null struct.
    #[test]
    fn a_writer_round_asks_the_heap_for_nothing() {
        unsafe {
            // A round with the heap first: its first payload block reserves the pools.
            let mut warm = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut warm), Z_OK);
            let loaned = &mut warm as *mut _ as *mut ze_loaned_serializer_t;
            assert_eq!(ze_serializer_serialize_buf(loaned, [7u8].as_ptr(), 1), Z_OK);
            ze_serializer_drop(ze_serializer_move(&mut warm));
            crate::test_heap::refused(|| {
                let mut serializer = ze_owned_serializer_t::null_value();
                assert_eq!(ze_serializer_empty(&mut serializer), Z_OK);
                let loaned = &mut serializer as *mut _ as *mut ze_loaned_serializer_t;
                assert_eq!(
                    ze_serializer_serialize_buf(loaned, [7u8; 16].as_ptr(), 16),
                    Z_OK
                );
                let mut bytes = core::mem::zeroed();
                ze_serializer_finish(
                    &mut serializer as *mut _ as *mut ze_moved_serializer_t,
                    &mut bytes,
                );
                let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("payload");
                assert_eq!(buf.len(), 17, "the length and the sixteen bytes");
                crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
                let mut writer = z_owned_bytes_writer_t::null_value();
                assert_eq!(z_bytes_writer_empty(&mut writer), Z_OK);
                assert!(z_internal_bytes_writer_check(&writer), "a writer is made");
                z_bytes_writer_drop(z_bytes_writer_move(&mut writer));
            });
        }
    }

    /// The null value of a writer and of a serializer is an empty one to every door that writes into
    /// it, as zenoh-pico's is: it takes the bytes and finishes into them. Turned red by a door that
    /// refuses it (`writer_in`).
    #[test]
    fn a_null_writer_takes_what_an_empty_one_takes() {
        unsafe fn wrote(write: impl FnOnce(*mut z_loaned_bytes_writer_t) -> ZResult) -> Vec<u8> {
            let mut writer = z_owned_bytes_writer_t::null_value();
            assert_eq!(write(z_bytes_writer_loan_mut(&mut writer)), Z_OK);
            let mut bytes = z_owned_bytes_t::null_value();
            z_bytes_writer_finish(z_bytes_writer_move(&mut writer), &mut bytes);
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("a payload");
            let wrote = buf.copied().expect("room").as_slice().to_vec();
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
            wrote
        }
        // SAFETY: each struct is this frame's own, made, written and finished once.
        unsafe {
            assert_eq!(
                wrote(|writer| z_bytes_writer_write_all(writer, b"ab".as_ptr(), 2)),
                b"ab"
            );
            assert_eq!(
                wrote(|writer| ze_serializer_serialize_buf(writer.cast(), b"ab".as_ptr(), 2)),
                b"\x02ab"
            );
            assert_eq!(
                wrote(|writer| ze_serializer_serialize_sequence_length(writer.cast(), 3)),
                [3]
            );
            let mut payload = z_owned_bytes_t::null_value();
            assert_eq!(
                store_owned_bytes(&mut payload, ByteBuf::copy_of(b"cd")),
                Z_OK
            );
            let moved = crate::bytes::z_bytes_move(&mut payload);
            assert_eq!(wrote(|writer| z_bytes_writer_append(writer, moved)), b"cd");
        }
    }

    /// An append of a null payload adds nothing and is no failure, as zenoh-pico's null payload is
    /// one of no bytes; a null pointer is refused and makes no writer of a null one. Turned red by
    /// the null value taken for the null pointer.
    #[test]
    fn an_append_of_a_null_payload_adds_nothing() {
        // SAFETY: each struct is this frame's own, let go of once.
        unsafe {
            let mut writer = z_owned_bytes_writer_t::null_value();
            let loaned = z_bytes_writer_loan_mut(&mut writer);
            assert_eq!(
                z_bytes_writer_append(loaned, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert!(!z_internal_bytes_writer_check(&writer), "no writer is made");
            let loaned = z_bytes_writer_loan_mut(&mut writer);
            assert_eq!(z_bytes_writer_write_all(loaned, b"ab".as_ptr(), 2), Z_OK);
            let mut payload = z_owned_bytes_t::null_value();
            assert_eq!(
                z_bytes_writer_append(loaned, crate::bytes::z_bytes_move(&mut payload)),
                Z_OK
            );
            let mut bytes = z_owned_bytes_t::null_value();
            z_bytes_writer_finish(z_bytes_writer_move(&mut writer), &mut bytes);
            let buf = bytes_ref(crate::bytes::z_bytes_loan(&bytes)).expect("a payload");
            assert_eq!((buf.as_slice(), buf.pieces()), (&b"ab"[..], 1));
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
        }
    }

    /// A finish of no writer at all leaves its output null, and one of a null writer or serializer
    /// an empty payload. Turned red by a null pointer finished as an empty writer.
    #[test]
    fn a_finish_of_no_writer_leaves_no_payload() {
        // SAFETY: each struct is this frame's own.
        unsafe {
            let mut bytes = z_owned_bytes_t {
                handle: core::ptr::NonNull::<u8>::dangling().as_ptr().cast(),
                _pad: [core::ptr::null_mut(); 3],
            };
            z_bytes_writer_finish(core::ptr::null_mut(), &mut bytes);
            assert!(!crate::bytes::z_internal_bytes_check(&bytes), "no writer");
            ze_serializer_finish(core::ptr::null_mut(), &mut bytes);
            assert!(
                !crate::bytes::z_internal_bytes_check(&bytes),
                "no serializer"
            );
            let mut writer = z_owned_bytes_writer_t::null_value();
            z_bytes_writer_finish(z_bytes_writer_move(&mut writer), &mut bytes);
            assert!(crate::bytes::z_internal_bytes_check(&bytes));
            assert_eq!(
                crate::bytes::z_bytes_len(crate::bytes::z_bytes_loan(&bytes)),
                0
            );
        }
    }

    /// A serializer handed a null value refuses it and is left as it was. Turned red by a null value
    /// written as an empty run (`NO_RUN`).
    #[test]
    fn a_serializer_refuses_a_null_value_and_writes_nothing() {
        // SAFETY: the serializer is this frame's own, finished once.
        unsafe {
            let mut serializer = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut serializer), Z_OK);
            let loaned = ze_serializer_loan_mut(&mut serializer);
            for refused in [
                ze_serializer_serialize_str(loaned, core::ptr::null()),
                ze_serializer_serialize_slice(loaned, core::ptr::null()),
                ze_serializer_serialize_string(loaned, core::ptr::null()),
            ] {
                assert_eq!(refused, Z_ERR_NULL);
            }
            let mut bytes = z_owned_bytes_t::null_value();
            ze_serializer_finish(ze_serializer_move(&mut serializer), &mut bytes);
            assert_eq!(
                crate::bytes::z_bytes_len(crate::bytes::z_bytes_loan(&bytes)),
                0
            );
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut bytes));
        }
    }

    /// The null value of a payload reads as an empty one to the one-shot readers, and a null pointer
    /// is refused by each with its target left as it was or null. Turned red by either taken for the
    /// other.
    #[test]
    fn a_null_payload_deserializes_as_an_empty_one_and_a_null_pointer_is_refused() {
        // SAFETY: each target is this frame's own.
        unsafe {
            let null = z_owned_bytes_t::null_value();
            let none = crate::bytes::z_bytes_loan(&null);
            let (mut octet, mut flag) = (7u8, true);
            assert_eq!(ze_deserialize_uint8(none, &mut octet), Z_ERR_DID_NOT_READ);
            assert_eq!(ze_deserialize_bool(none, &mut flag), Z_ERR_DID_NOT_READ);
            assert_eq!((octet, flag), (7, true));
            let mut slice = z_owned_slice_t::null_value();
            let mut string = z_owned_string_t::null_value();
            assert_eq!(
                ze_deserialize_slice(core::ptr::null(), &mut slice),
                Z_ERR_NULL
            );
            assert_eq!(
                ze_deserialize_string(core::ptr::null(), &mut string),
                Z_ERR_NULL
            );
            assert!(slice.handle.is_null() && string.handle.is_null());
            assert_eq!(
                ze_deserialize_slice(core::ptr::null(), core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
    }

    /// A finish with nowhere to write its payload lets go of the writer and the serializer moved to
    /// it. Turned red by a null output answered before the moved value is taken.
    #[test]
    fn a_finish_with_no_output_consumes_what_is_moved_to_it() {
        // SAFETY: each struct is this frame's own, made, written and finished once.
        unsafe {
            let mut writer = z_owned_bytes_writer_t::null_value();
            assert_eq!(z_bytes_writer_empty(&mut writer), Z_OK);
            z_bytes_writer_finish(z_bytes_writer_move(&mut writer), core::ptr::null_mut());
            assert!(!z_internal_bytes_writer_check(&writer), "the writer");
            let mut serializer = ze_owned_serializer_t::null_value();
            assert_eq!(ze_serializer_empty(&mut serializer), Z_OK);
            ze_serializer_finish(ze_serializer_move(&mut serializer), core::ptr::null_mut());
            assert!(writer_mut((&mut serializer as *mut ze_owned_serializer_t).cast()).is_none());
        }
    }
}
