// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The SENDING side of a segment profile, reachable from the library a participant
//! links: one message of the application's own, cut into pieces whose header the
//! profile declares, put on a publisher or handed to the caller piece by piece.
//!
//! # What this is
//!
//! The dissect library joins the pieces a deployment splits its large messages
//! into, by a profile the caller declares (`wz_app_frame::segment_profile`). A
//! participant that SENDS such a message to that deployment must write the same
//! header, and this module is the writer: an owned sender made from the same
//! profile text, which writes each piece by the reader's own field layout and CRC
//! rule (`wz_app_frame::segment_sender`). The two cannot disagree about a header.
//!
//! # Two doors for the pieces
//!
//! * [`wz_capi_c_segment_sender_put`] puts each piece on a publisher, in order,
//!   all with the one timestamp the options give.
//! * [`wz_capi_c_segment_sender_split`] hands each piece to a callback instead,
//!   for a caller that sends the pieces some other way: as the replies of a
//!   query, say, which a deployment that splits its history replies expects.
//!
//! # The transfer number
//!
//! The sender numbers the messages of its stream, starting at the value it is made
//! with. A message refused before any piece (empty, longer than the profile
//! admits, a chunk size of zero, a value that does not fit its field) consumes no
//! number. A message whose first piece was handed on has consumed its number,
//! whether or not every piece then went out. The number does not wrap by default:
//! after the largest value the field holds the next message is refused;
//! [`WZ_CAPI_C_SEGMENT_ROLLOVER_RESTART`] goes back to the first value instead,
//! which is how "never 0, wrap to 1" is stated (first value 1, restarting).
//!
//! # Threads
//!
//! One handle may be called from several threads: a message's pieces are written
//! and handed on under one lock, so the pieces of two messages never interleave on
//! one stream. A callback must therefore not call its own sender.
//!
//! The doors carry wz's own prefix and no `zenoh-c-no-unstable-api` gate: upstream
//! zenoh-c has nothing of the kind to be a drop-in for. They are behind the
//! `segment-sender` capability, off by default as the other wz-own doors are.

#![allow(non_camel_case_types)]

use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr};
use wz_host_sync::{Mutex, MutexGuard};

use wz_app_frame::segment_sender::{Refusal, Rollover, SegmentSender, Split, SplitError};
use wz_session_core::bounded::{heap_box, CapacityFull};
use wz_session_core::text_out::Pieces;
use wz_session_core::try_sentence;

use crate::abi::{
    z_loaned_publisher_t, z_moved_bytes_t, z_owned_bytes_t, z_owned_string_t, Handle,
};
use crate::ffi::guarded;
use crate::option_defaults::{defaults, write_defaults, Defaults};
use crate::publisher::{put_answering, z_publisher_put_options_default, z_publisher_put_options_t};
use crate::result::{
    publish_refusal, ZResult, WZ_CAPI_C_E_FULL, Z_EINVAL, Z_ENULL, Z_EPARSE, Z_OK,
};
use crate::sized::{Out, SizedOut};
use crate::sized_in::{read_in, SizedIn};
use crate::string::{clear_refusal, give_refusal};
use crate::timestamp::z_timestamp_t;

/// What a sender does after the message that carried the largest transfer number.
pub type wz_capi_c_segment_rollover_t = i32;

/// Refuse the next message. The default a caller should pass unless its
/// deployment has a rule that says otherwise.
pub const WZ_CAPI_C_SEGMENT_ROLLOVER_REFUSE: wz_capi_c_segment_rollover_t = 0;
/// Go back to the number the sender was made with.
pub const WZ_CAPI_C_SEGMENT_ROLLOVER_RESTART: wz_capi_c_segment_rollover_t = 1;

/// An owned sender. One handle; wz-own, so there is no upstream size to pad to.
#[repr(C)]
pub struct wz_capi_c_owned_segment_sender_t {
    pub(crate) handle: Handle,
}

/// A loaned sender: the same layout, so `loan` is a pointer cast.
#[repr(C)]
pub struct wz_capi_c_loaned_segment_sender_t {
    pub(crate) handle: Handle,
}

/// A moved sender.
#[repr(C)]
pub struct wz_capi_c_moved_segment_sender_t {
    pub(crate) _this: wz_capi_c_owned_segment_sender_t,
}

crate::abi::owned_type!(handle wz_capi_c_owned_segment_sender_t, wz_capi_c_moved_segment_sender_t);

/// What one put or split did, as far as it went, sized by the program (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct wz_capi_c_segment_result_t {
    /// The bytes of the struct the program was compiled with; what a door wrote of it after.
    pub struct_size: usize,
    /// Zero, and no bytes on a 64-bit target: the rest of the struct lies where it does on every
    /// target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The transfer number the pieces carried; 0 when the message was refused
    /// before any piece.
    pub transfer: u64,
    /// How many pieces the message was cut into; 0 when it was refused.
    pub pieces: usize,
    /// How many pieces went out.
    pub sent: usize,
}

impl Default for wz_capi_c_segment_result_t {
    /// Nothing sent, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            transfer: 0,
            pieces: 0,
            sent: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for wz_capi_c_segment_result_t {
    const BASE: usize = wz_capi_port::struct_bases::wz_capi_c_segment_result_t;
}

/// The options of [`wz_capi_c_segment_sender_put`], sized by the program (`crate::sized_in`).
#[repr(C)]
pub struct wz_capi_c_segment_put_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The timestamp every piece carries, BORROWED; NULL for none.
    pub timestamp: *const z_timestamp_t,
}

impl Default for wz_capi_c_segment_put_options_t {
    /// No timestamp, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            timestamp: core::ptr::null(),
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and a null timestamp is the absent one.
unsafe impl SizedIn for wz_capi_c_segment_put_options_t {
    const BASE: usize = wz_capi_port::struct_bases::wz_capi_c_segment_put_options_t;
}

// The members lie where `wz_capi_c.h` lays them, no byte of either struct is padding, and each base
// ends with a member.
const _: () = {
    use core::mem::{offset_of, size_of};
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(wz_capi_c_segment_result_t, transfer) == 8);
    assert!(offset_of!(wz_capi_c_segment_result_t, pieces) == 16);
    assert!(
        offset_of!(wz_capi_c_segment_result_t, sent) + WORD
            == <wz_capi_c_segment_result_t as SizedOut>::BASE
    );
    assert!(
        offset_of!(wz_capi_c_segment_put_options_t, timestamp) + WORD
            == <wz_capi_c_segment_put_options_t as SizedIn>::BASE
    );
};

/// The callback [`wz_capi_c_segment_sender_split`] hands each piece to. A return
/// other than `Z_OK` stops the split, which returns it.
pub type wz_capi_c_segment_piece_fn =
    Option<unsafe extern "C" fn(context: *mut c_void, piece: *const u8, len: usize) -> ZResult>;

impl wz_capi_c_owned_segment_sender_t {
    fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
        }
    }

    /// The owned handle of `sender`, or the refusal of a heap with no room to keep it.
    fn adopt(sender: SegmentSender) -> Result<Self, CapacityFull<()>> {
        let held = heap_box(|| Mutex::new(sender))?;
        Ok(Self {
            handle: Box::into_raw(held) as Handle,
        })
    }
}

/// Tell why a call was refused, in the refusal's words, and answer its code: `code`, or
/// `WZ_CAPI_C_E_FULL` where it was the heap's refusal, which says nothing of what the caller wrote.
///
/// # Safety
/// `refusal` is null or writable, and holds nothing that is owed a drop.
unsafe fn refuse(refusal: *mut z_owned_string_t, why: &Refusal, code: ZResult) -> ZResult {
    if why.is_no_room() {
        return WZ_CAPI_C_E_FULL;
    }
    let words: &dyn Pieces = why;
    // SAFETY: the caller's contract.
    unsafe { give_refusal(refusal, try_sentence![words]) };
    code
}

/// The sender behind a loaned handle.
///
/// # Safety
/// `this_` must be null or a valid loaned sender.
unsafe fn sender_of<'a>(
    this_: *const wz_capi_c_loaned_segment_sender_t,
) -> Option<&'a Mutex<SegmentSender>> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    // SAFETY: a live `Mutex<SegmentSender>` this crate boxed in `adopt`.
    (!handle.is_null()).then(|| unsafe { &*(handle as *const Mutex<SegmentSender>) })
}

/// The sender's lock. A panic inside a call, caught at the door, lets it go as it
/// was left, and the sender's number moves only after a message is admitted.
fn locked(sender: &Mutex<SegmentSender>) -> MutexGuard<'_, SegmentSender> {
    sender.lock()
}

/// Read a NUL-terminated UTF-8 argument.
///
/// # Safety
/// `text` must be a valid C string.
unsafe fn utf8_arg<'a>(text: *const c_char) -> Option<&'a str> {
    // SAFETY: the caller's contract.
    unsafe { CStr::from_ptr(text) }.to_str().ok()
}

/// The message argument as a slice.
///
/// # Safety
/// `message` readable for `len` bytes when `len` is not 0.
unsafe fn message_arg<'a>(message: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        // SAFETY: the caller's contract; the caller checked non-null.
        unsafe { std::slice::from_raw_parts(message, len) }
    }
}

/// A sender for the profile `profile_json` describes, with the fields the caller
/// owns stated in `values_json` (a JSON object keyed by field name: every field
/// that is not fixed by `equals`, not the transfer, total, offset or CRC field),
/// whose first message carries `first_transfer`.
///
/// `this_` holds a gravestone on every error. `refusal` may be NULL; when it is
/// not, it is set to an empty string on success, and on `Z_EPARSE` it holds the
/// reason, beginning `profile` or `values` and naming the place.
///
/// Returns `Z_ENULL` for a null `this_`, `profile_json` or `values_json`,
/// `Z_EINVAL` for text that is not UTF-8 or a `rollover` this library does not
/// know, `Z_EPARSE` for a profile or values text that is refused,
/// `WZ_CAPI_C_E_FULL` when the heap has no room for the sender, and `Z_OK`
/// otherwise. A reason the heap has no room for is not told.
///
/// # Safety
/// `this_` writable; `profile_json` and `values_json` NUL-terminated C strings;
/// `refusal` null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_segment_sender_new(
    this_: *mut wz_capi_c_owned_segment_sender_t,
    profile_json: *const c_char,
    values_json: *const c_char,
    first_transfer: u64,
    rollover: wz_capi_c_segment_rollover_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        unsafe { clear_refusal(refusal) };
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = wz_capi_c_owned_segment_sender_t::null_value() };
        if profile_json.is_null() || values_json.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let (Some(profile), Some(values)) = (unsafe { utf8_arg(profile_json) }, unsafe {
            utf8_arg(values_json)
        }) else {
            return Z_EINVAL;
        };
        let rollover = match rollover {
            WZ_CAPI_C_SEGMENT_ROLLOVER_REFUSE => Rollover::Refuse,
            WZ_CAPI_C_SEGMENT_ROLLOVER_RESTART => Rollover::Restart,
            _ => return Z_EINVAL,
        };
        let sender = match SegmentSender::new(profile, values, first_transfer, rollover) {
            Ok(sender) => sender,
            // SAFETY: the caller's contract.
            Err(why) => return unsafe { refuse(refusal, &why, Z_EPARSE) },
        };
        let Ok(owned) = wz_capi_c_owned_segment_sender_t::adopt(sender) else {
            return WZ_CAPI_C_E_FULL;
        };
        // SAFETY: checked non-null above.
        unsafe { *this_ = owned };
        Z_OK
    })
}

/// Fill in the default put options, no timestamp, no further than the `struct_size` the program
/// set, which is kept; nothing where that is short of the base.
///
/// # Safety
/// `this_` null or writable for its `struct_size` bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_segment_put_options_default(
    this_: *mut wz_capi_c_segment_put_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { write_defaults(this_.cast(), SEGMENT_PUT_DEFAULTS) };
}

/// The defaults [`wz_capi_c_segment_put_options_default`] writes: a null timestamp.
const SEGMENT_PUT_DEFAULTS: Defaults = defaults!(sized wz_capi_c_segment_put_options_t);

/// Split one message with the sender behind `this_`, handing each piece to `emit`,
/// and report it through `result` and `refusal`: the one body both doors share.
///
/// # Safety
/// The arguments are those of the two doors.
unsafe fn split_reporting(
    this_: *const wz_capi_c_loaned_segment_sender_t,
    message: *const u8,
    len: usize,
    chunk_bytes: usize,
    result: *mut wz_capi_c_segment_result_t,
    refusal: *mut z_owned_string_t,
    emit: impl FnMut(&[u8]) -> Result<(), ZResult>,
) -> ZResult {
    // SAFETY: the caller's contract.
    unsafe { clear_refusal(refusal) };
    let result = if result.is_null() {
        None
    } else {
        // SAFETY: the caller's contract.
        match unsafe { Out::of(result) } {
            Ok(result) => Some(result),
            Err(code) => return code,
        }
    };
    let report_to_program = |report: &wz_capi_c_segment_result_t| {
        if let Some(result) = &result {
            result.put(report);
        }
    };
    report_to_program(&wz_capi_c_segment_result_t::default());
    // SAFETY: the caller's contract.
    let Some(sender) = (unsafe { sender_of(this_) }) else {
        return Z_ENULL;
    };
    if message.is_null() && len != 0 {
        return Z_ENULL;
    }
    // SAFETY: the caller's contract; non-null was checked above.
    let message = unsafe { message_arg(message, len) };
    let (code, report) = match locked(sender).split(message, chunk_bytes, emit) {
        Ok(Split { transfer, pieces }) => (
            Z_OK,
            wz_capi_c_segment_result_t {
                transfer,
                pieces,
                sent: pieces,
                ..Default::default()
            },
        ),
        Err(SplitError::Refused(why)) => {
            // SAFETY: the caller's contract.
            return unsafe { refuse(refusal, &why, Z_EINVAL) };
        }
        Err(SplitError::Emit {
            error,
            transfer,
            sent,
            pieces,
        }) => {
            let told = try_sentence![
                "piece ",
                sent.saturating_add(1),
                " of ",
                pieces,
                " of transfer ",
                transfer,
                " was not sent (code ",
                error,
                "); the transfer number is used"
            ];
            // SAFETY: the caller's contract.
            unsafe { give_refusal(refusal, told) };
            (
                error,
                wz_capi_c_segment_result_t {
                    transfer,
                    pieces,
                    sent,
                    ..Default::default()
                },
            )
        }
    };
    report_to_program(&report);
    code
}

/// Cut `message` into chunks of `chunk_bytes` and put each piece on `publisher`,
/// in order, every piece with the timestamp `options` gives (`options` may be
/// NULL: no timestamp).
///
/// `result` and `refusal` may be NULL. `result` says how far the message went;
/// `refusal` is empty when every piece went out and says why otherwise.
///
/// Returns `Z_OK` when every piece was put; `Z_EINVAL` when the message was
/// refused before any piece (`refusal` says why, and no transfer number was
/// used), and `WZ_CAPI_C_E_FULL` when it was the heap that had no room for its
/// pieces; the code of the put that failed, after `result.sent` pieces, when one
/// did (the transfer number is used); the code of the first piece a peer missed
/// that another took, every piece having been put; `Z_ENULL` for a null sender, publisher, or
/// message with a length.
/// Options or a result whose `struct_size` is short of the base are `Z_EINVAL`, and options with a
/// field set that this build does not have are `WZ_CAPI_C_E_UNSUPPORTED`: nothing is put then, no
/// number is used and `refusal` is empty.
///
/// # Safety
/// `this_` null or a valid loaned sender; `publisher` null or a valid loaned
/// publisher; `message` readable for `len` bytes; `options` null or valid, its
/// timestamp null or valid for the call; `result` and `refusal` null or writable.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn wz_capi_c_segment_sender_put(
    this_: *const wz_capi_c_loaned_segment_sender_t,
    publisher: *const z_loaned_publisher_t,
    message: *const u8,
    len: usize,
    chunk_bytes: usize,
    options: *const wz_capi_c_segment_put_options_t,
    result: *mut wz_capi_c_segment_result_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if publisher.is_null() {
            // SAFETY: the caller's contract.
            unsafe { clear_refusal(refusal) };
            return Z_ENULL;
        }
        let timestamp: *const z_timestamp_t = if options.is_null() {
            std::ptr::null()
        } else {
            // SAFETY: the caller's contract.
            match unsafe { read_in(options) } {
                Ok(options) => options.timestamp,
                Err(code) => {
                    // SAFETY: the caller's contract.
                    unsafe { clear_refusal(refusal) };
                    return code;
                }
            }
        };
        // A piece that a peer took and another missed is no reason to stop, as the peer that took it
        // joins the message only from every piece: the first such piece's code is the answer once
        // every one was put.
        let missed = Cell::new(Z_OK);
        let put = |piece: &[u8]| -> Result<(), ZResult> {
            let mut payload = z_owned_bytes_t::null_value();
            // SAFETY: `piece` is a live slice; `payload` is a local owned slot.
            let copied = unsafe {
                crate::bytes::z_bytes_copy_from_buf(&mut payload, piece.as_ptr(), piece.len())
            };
            if copied != Z_OK {
                return Err(copied);
            }
            let mut moved = z_moved_bytes_t { _this: payload };
            let mut opts = std::mem::MaybeUninit::<z_publisher_put_options_t>::uninit();
            // SAFETY: the default assigns the whole struct.
            let mut opts = unsafe {
                z_publisher_put_options_default(opts.as_mut_ptr());
                opts.assume_init()
            };
            opts.timestamp = timestamp.cast::<c_void>();
            // SAFETY: the caller's contract for `publisher` and the timestamp; the
            // payload is moved into the put on every path.
            let put = unsafe {
                put_answering(publisher, &mut moved, &mut opts, |why, unsent| {
                    let code = publish_refusal(why, unsent);
                    if !why.is_in_part() {
                        return code;
                    }
                    if missed.get() == Z_OK {
                        missed.set(code);
                    }
                    Z_OK
                })
            };
            match put {
                Z_OK => Ok(()),
                code => Err(code),
            }
        };
        // SAFETY: the caller's contract.
        let code =
            unsafe { split_reporting(this_, message, len, chunk_bytes, result, refusal, put) };
        if code == Z_OK {
            missed.get()
        } else {
            code
        }
    })
}

/// Cut `message` into chunks of `chunk_bytes` and hand each piece, header and
/// chunk, to `emit` with `context`, in order. The piece is valid only during the
/// call; `emit` must not call this sender.
///
/// Returns `Z_OK` when `emit` accepted every piece; `Z_EINVAL` when the message
/// was refused before any piece (`refusal` says why, and no transfer number was
/// used), and `WZ_CAPI_C_E_FULL` when it was the heap that had no room for its
/// pieces; what `emit` returned, after `result.sent` pieces, when it returned
/// anything but `Z_OK` (the transfer number is used); `Z_ENULL` for a null sender
/// or `emit`, or a null message with a length. A result whose `struct_size` is short of
/// the base is `Z_EINVAL`: `emit` is not called, no number is used and `refusal` is empty.
///
/// # Safety
/// `this_` null or a valid loaned sender; `message` readable for `len` bytes;
/// `emit` safe to call with `context`; `result` and `refusal` null or writable.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn wz_capi_c_segment_sender_split(
    this_: *const wz_capi_c_loaned_segment_sender_t,
    message: *const u8,
    len: usize,
    chunk_bytes: usize,
    emit: wz_capi_c_segment_piece_fn,
    context: *mut c_void,
    result: *mut wz_capi_c_segment_result_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        let Some(emit) = emit else {
            // SAFETY: the caller's contract.
            unsafe { clear_refusal(refusal) };
            return Z_ENULL;
        };
        let hand = |piece: &[u8]| -> Result<(), ZResult> {
            // SAFETY: the caller's contract for `emit` and `context`.
            match unsafe { emit(context, piece.as_ptr(), piece.len()) } {
                Z_OK => Ok(()),
                code => Err(code),
            }
        };
        // SAFETY: the caller's contract.
        unsafe { split_reporting(this_, message, len, chunk_bytes, result, refusal, hand) }
    })
}

/// The number the next message carries. Returns `false`, and writes nothing, when
/// the largest was sent and the sender does not restart, or when an argument is
/// null.
///
/// # Safety
/// `this_` null or a valid loaned sender; `out` null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_segment_sender_next(
    this_: *const wz_capi_c_loaned_segment_sender_t,
    out: *mut u64,
) -> bool {
    if out.is_null() {
        return false;
    }
    // SAFETY: the caller's contract.
    let Some(sender) = (unsafe { sender_of(this_) }) else {
        return false;
    };
    let Some(next) = locked(sender).next() else {
        return false;
    };
    // SAFETY: checked non-null above.
    unsafe { *out = next };
    true
}

/// Make `value` the number the next message carries. A value past the transfer
/// field's width is accepted here and refused by the next message, as a first
/// number is.
///
/// Returns `Z_ENULL` for a null or empty handle and `Z_OK` otherwise.
///
/// # Safety
/// `this_` null or a valid loaned sender.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_segment_sender_set(
    this_: *const wz_capi_c_loaned_segment_sender_t,
    value: u64,
) -> ZResult {
    // SAFETY: the caller's contract.
    let Some(sender) = (unsafe { sender_of(this_) }) else {
        return Z_ENULL;
    };
    locked(sender).set(value);
    Z_OK
}

/// Borrow a sender.
///
/// # Safety
/// `this_` null or a valid owned sender.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_segment_sender_loan(
    this_: *const wz_capi_c_owned_segment_sender_t,
) -> *const wz_capi_c_loaned_segment_sender_t {
    this_ as *const wz_capi_c_loaned_segment_sender_t
}

/// Release a sender. A second drop is a no-op.
///
/// # Safety
/// `this_` null or a valid moved sender.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_segment_sender_drop(
    this_: *mut wz_capi_c_moved_segment_sender_t,
) {
    crate::abi::owned_row!(
        drop wz_capi_c_owned_segment_sender_t,
        wz_capi_c_moved_segment_sender_t,
        wz_capi_c_internal_segment_sender_null,
        wz_capi_c_internal_segment_sender_check,
        wz_capi_c_segment_sender_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<Mutex<SegmentSender>>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut Mutex<SegmentSender>))
            })
        };
        Z_OK
    });
}

/// Write the gravestone.
///
/// # Safety
/// `this_` null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_segment_sender_null(
    this_: *mut wz_capi_c_owned_segment_sender_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = wz_capi_c_owned_segment_sender_t::null_value() };
    }
}

/// Whether the slot holds a sender.
///
/// # Safety
/// `this_` null or a valid owned sender.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_segment_sender_check(
    this_: *const wz_capi_c_owned_segment_sender_t,
) -> bool {
    // SAFETY: the caller's contract.
    !this_.is_null() && !unsafe { (*this_).handle }.is_null()
}

#[cfg(test)]
mod tests {
    use std::ptr::null_mut;

    use wz_host_test_support::heap_count::refused_at;

    use super::*;
    use crate::string::{null_string, z_string_drop, z_string_loan};

    /// A made-up profile, unlike any deployed header.
    const PROFILE: &CStr = cr#"{"name":"made-up","segments":{"fields":[
        {"name":"mark","bytes":1,"equals":"0x5A"}, {"name":"origin","bytes":2}, {"name":"number","bytes":1},
        {"name":"size","bytes":3,"order":"little"}, {"name":"at","bytes":3,"order":"little"}],
        "stream":["origin"],"transfer":"number","total":"size","offset":"at","total_max":1024}}"#;

    /// The sender the door makes of `profile` and its code, handed `refusal`.
    fn made(
        profile: &CStr,
        refusal: *mut z_owned_string_t,
    ) -> (wz_capi_c_owned_segment_sender_t, ZResult) {
        let mut this = wz_capi_c_owned_segment_sender_t::null_value();
        // SAFETY: a local and texts that outlive the call.
        let code = unsafe {
            wz_capi_c_segment_sender_new(
                &mut this,
                profile.as_ptr(),
                cr#"{"origin":513}"#.as_ptr(),
                1,
                WZ_CAPI_C_SEGMENT_ROLLOVER_REFUSE,
                refusal,
            )
        };
        (this, code)
    }

    fn let_go(mut this: wz_capi_c_owned_segment_sender_t) {
        // SAFETY: a sender of the test's or the null one, let go of once.
        unsafe { wz_capi_c_segment_sender_drop(core::ptr::from_mut(&mut this).cast()) };
    }

    /// `door`, handed a refusal's slot, answers `code` and tells why where it is not `Z_OK`; with
    /// each allocation it asks for refused alone it tells no reason, and answers that code or that
    /// there is no memory. How many it asks for.
    fn each_refused(code: ZResult, door: impl Fn(*mut z_owned_string_t) -> ZResult) -> usize {
        for given in 0.. {
            let mut refusal = null_string();
            let (answer, reached) = refused_at(given, || door(&mut refusal));
            // SAFETY: a local slot, null or holding a string the door made, let go of once.
            let told = unsafe {
                let told = crate::string::loaned_string_bytes(z_string_loan(&refusal)).is_some();
                z_string_drop(core::ptr::from_mut(&mut refusal).cast());
                told
            };
            if !reached {
                assert_eq!((answer, told), (code, code != Z_OK));
                return given;
            }
            assert!(
                answer == WZ_CAPI_C_E_FULL || (code != Z_OK && answer == code),
                "allocation {given}: {answer}"
            );
            assert!(!told, "allocation {given}");
        }
        unreachable!("a call asks for a bounded number of blocks")
    }

    /// The maker answers a full heap with nothing made, whether it is the sender, what is read of
    /// the texts or the reason of a refused one that finds no room. Turned red by a sender or a
    /// reason whose place ends the program, and by a full heap answered as a text refused.
    #[test]
    fn a_full_heap_is_answered_by_the_maker() {
        let taken = each_refused(Z_OK, |refusal| {
            let (this, code) = made(PROFILE, refusal);
            assert_eq!(this.handle.is_null(), code != Z_OK);
            let_go(this);
            code
        });
        assert!(taken > 1, "the sender and what it reads: {taken}");
        let taken = each_refused(Z_EPARSE, |refusal| {
            let (this, code) = made(c"{}", refusal);
            assert!(this.handle.is_null());
            code
        });
        assert!(taken > 0, "the reason is told");
    }

    /// The default options are written, and what a split did is answered, no further than the
    /// program's struct; a result refused has no piece emitted. Turned red by a door that writes
    /// this build's struct whatever the program's size, or that splits before it reads the size.
    #[test]
    fn the_options_and_the_result_are_the_programs_size() {
        unsafe extern "C" fn count(context: *mut c_void, _: *const u8, _: usize) -> ZResult {
            // SAFETY: the test's own counter, live for the call.
            unsafe { *context.cast::<usize>() += 1 };
            Z_OK
        }
        crate::sized_options::the_default_writes_no_further_than_its_size(
            SEGMENT_PUT_DEFAULTS,
            &wz_capi_c_segment_put_options_t::default(),
            |got, stated| {
                (got.struct_size, got.timestamp) == (stated.struct_size, stated.timestamp)
            },
            // SAFETY: the rule hands the door null or a struct of its `struct_size` bytes.
            |this| unsafe { wz_capi_c_segment_put_options_default(this) },
        );
        let (this, code) = made(PROFILE, null_mut());
        assert_eq!(code, Z_OK);
        let mut emitted = 0usize;
        crate::sized::the_size_rule_holds::<wz_capi_c_segment_result_t>(Z_OK, |result| {
            let before = emitted;
            // SAFETY: the sender and the counter stand for the test, the message for the call, and
            // the result holds its `struct_size` bytes.
            let code = unsafe {
                wz_capi_c_segment_sender_split(
                    core::ptr::from_ref(&this).cast(),
                    b"abcd".as_ptr(),
                    4,
                    2,
                    Some(count),
                    (&raw mut emitted).cast(),
                    result,
                    null_mut(),
                )
            };
            assert_eq!(emitted - before, if code == Z_OK { 2 } else { 0 });
            code
        });
        let_go(this);
    }

    unsafe extern "C" fn refuse_piece(_: *mut c_void, _: *const u8, _: usize) -> ZResult {
        Z_ENULL
    }

    /// A message refused, and one whose piece is not taken, keep their code where the heap has no
    /// room for the reason, which is then not told. Turned red by a reason whose text ends the
    /// program.
    #[test]
    fn a_split_the_heap_has_no_room_to_explain_answers_its_code() {
        let (this, code) = made(PROFILE, null_mut());
        assert_eq!(code, Z_OK);
        let sender = core::ptr::from_ref(&this).cast::<wz_capi_c_loaned_segment_sender_t>();
        for (chunk_bytes, code) in [(0, Z_EINVAL), (2, Z_ENULL)] {
            let taken = each_refused(code, |refusal| {
                // SAFETY: the sender stands for the test, and the message for the call.
                unsafe {
                    assert_eq!(wz_capi_c_segment_sender_set(sender, 1), Z_OK);
                    wz_capi_c_segment_sender_split(
                        sender,
                        b"abcd".as_ptr(),
                        4,
                        chunk_bytes,
                        Some(refuse_piece),
                        null_mut(),
                        null_mut(),
                        refusal,
                    )
                }
            });
            assert!(taken > 0, "the reason is told");
        }
        let_go(this);
    }
}
