// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_segment_*`: the SENDING side of a declared segment profile, from C. One message of the
//! application's own is cut into the pieces whose header the profile declares, and the pieces are
//! put on a publisher or handed to a callback, in order.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers), and part of the unstable surface: the
//! `segment-sender` capability implies `unstable-api`.
//!
//! The writer is [`wz_app_frame::segment_sender`], the one the zenoh-c ABI's
//! `wz_capi_c_segment_sender_*` doors write with, and it writes each piece by the field layout and
//! the CRC rule of the reader that joins them ([`wz_app_frame::segment_profile`]). This file is the
//! pico ABI's names, result codes and ownership around it.
//!
//! # Ownership
//!
//! `zext_segment_sender_new` makes a `zext_owned_segment_sender_t`, and every door that uses it
//! takes the loan (`zext_segment_sender_loan`), but for `zext_segment_sender_set_next`, which
//! changes the number the next message carries and so takes the mutable loan
//! (`zext_segment_sender_loan_mut`). `zext_segment_sender_drop` releases it through
//! the moved form (`zext_segment_sender_move`) and leaves the gravestone, so a second drop does
//! nothing; `zext_internal_segment_sender_null` writes the gravestone and
//! `zext_internal_segment_sender_check` tells it from a sender, as pico's own owned types do.
//!
//! # The transfer number
//!
//! A message refused before any piece (empty, longer than the profile admits, a chunk size of zero,
//! a value that does not fit its field, a number past the largest under
//! [`ZEXT_SEGMENT_ROLLOVER_REFUSE`]) emits nothing and consumes no number. A message whose first
//! piece was handed on has consumed its number, whether or not every piece then went out.
//!
//! # Threads
//!
//! One handle may be called from several threads: a message's pieces are written and handed on
//! under one lock, so the pieces of two messages never interleave on one stream. A callback must
//! therefore not call its own sender.

use core::ffi::{c_char, c_void, CStr};

use wz_app_frame::segment_sender::{Rollover, SegmentSender, Split, SplitError};
use wz_host_sync::{ThreadsMutex, ThreadsMutexGuard, ONE_THREAD};
use wz_platform::sync::ThreadsLock;
use wz_session_core::bounded::heap_box;

use crate::abi::{z_moved_bytes_t, z_owned_bytes_t, z_owned_string_t};
use crate::bytes::{bytes_copy_from_parts, ByteBuf};
use crate::ffi::{guard_val, guarded, value_into};
use crate::piece_put::PiecePuts;
use crate::prelude::Box;
use crate::pubsub::{
    z_loaned_publisher_t, z_publisher_put_options_default, z_publisher_put_options_t, z_timestamp_t,
};
use crate::refusal_slot::{clear_refusal, refuse_document, tell_refusal};
use crate::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::sized::Out;

/// What a sender does after the message that carried the largest transfer number its field holds.
pub type zext_segment_rollover_t = u8;

/// Refuse the next message. The value a caller passes unless its deployment states otherwise.
pub const ZEXT_SEGMENT_ROLLOVER_REFUSE: zext_segment_rollover_t = 0;
/// Go back to the number the sender was made with: "never 0, wrap to 1" is a sender made with 1
/// that restarts.
pub const ZEXT_SEGMENT_ROLLOVER_RESTART: zext_segment_rollover_t = 1;

/// An owned sender: the handle in its one word, null for the gravestone. wz's own, so there is no
/// upstream size to pad to.
#[repr(C)]
pub struct zext_owned_segment_sender_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned sender: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_segment_sender_t {
    pub(crate) handle: *mut c_void,
}

/// A moved sender (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_segment_sender_t {
    pub(crate) _this: zext_owned_segment_sender_t,
}

/// How far one put or split went, written into a struct the program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_segment_result_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero; `struct_size` takes 8 bytes on every target (none where a word is 8 bytes).
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The transfer number every piece carried; 0 when the message was refused before any piece.
    pub transfer: u64,
    /// How many pieces the message was cut into; 0 when it was refused.
    pub pieces: usize,
    /// How many pieces went out.
    pub sent: usize,
}

impl Default for zext_segment_result_t {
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

// `transfer` at one offset on every target, and no byte the C struct leaves to padding.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_segment_result_t, reserved_size) == size_of::<usize>());
    assert!(offset_of!(zext_segment_result_t, transfer) == 8);
    assert!(offset_of!(zext_segment_result_t, pieces) == 16);
    assert!(size_of::<zext_segment_result_t>() == if size_of::<usize>() == 8 { 32 } else { 24 });
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_segment_result_t);

/// The program's result struct, or none when it passed null: `Z_EINVAL` for one whose
/// `struct_size` is short of the base.
///
/// # Safety
/// `result` is null or a struct of `struct_size` writable bytes.
unsafe fn result_out(
    result: *mut zext_segment_result_t,
) -> Result<Option<Out<zext_segment_result_t>>, ZResult> {
    if result.is_null() {
        return Ok(None);
    }
    Out::of(result).map(Some)
}

/// The options of [`zext_segment_sender_put`], sized by the program (`crate::sized_options`).
#[repr(C)]
pub struct zext_segment_put_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The timestamp every piece carries, BORROWED for the call; null for none.
    pub timestamp: *const z_timestamp_t,
}

impl Default for zext_segment_put_options_t {
    /// No timestamp, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            timestamp: core::ptr::null(),
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and a null timestamp is the absent one.
crate::sized_in::sized_in!(unsafe zext_segment_put_options_t);

/// What [`zext_segment_sender_split`] hands each piece to, with the caller's context last, as a
/// visitor takes it. A return other than `Z_OK` stops the split, which returns it. The piece is
/// valid only during the call.
pub type zext_segment_piece_fn =
    unsafe extern "C" fn(piece: *const u8, len: usize, context: *mut c_void) -> ZResult;

impl zext_owned_segment_sender_t {
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
        }
    }

    /// The handle of `sender`, or none where the heap has no room for it.
    fn adopt(sender: SegmentSender) -> Option<Self> {
        let held = heap_box(|| ThreadsMutex::for_threads(sender)).ok()?;
        Some(Self {
            handle: Box::into_raw(held).cast::<c_void>(),
        })
    }
}

/// The sender behind a loaned handle; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned sender of this library.
unsafe fn sender_of<'a>(
    this_: *const zext_loaned_segment_sender_t,
) -> Option<&'a ThreadsMutex<SegmentSender>> {
    if this_.is_null() {
        return None;
    }
    let handle = (*this_).handle;
    if handle.is_null() {
        return None;
    }
    Some(&*handle.cast::<ThreadsMutex<SegmentSender>>())
}

/// The host's lock, taken as a panic left it: a panic inside a call was caught at the door, and
/// the sender's number moves only after a message is admitted.
fn locked(sender: &ThreadsMutex<SegmentSender>) -> ThreadsMutexGuard<'_, SegmentSender> {
    sender.lock()
}

/// `reach` run on the process's pools, where a split joins its pieces. In a build of one thread the
/// pools' lock is that build's own and keeps none out, and two senders' splits may stand on two
/// threads at once, each under its own sender's lock alone: they are kept apart by this one, which
/// no other call takes. Every other call that reaches the pools is under the arm's rule of one call
/// at a time (`session.h`), and pays nothing for the splits. In any other build the pools' own lock
/// does it.
fn beside_other_splits<R>(reach: impl FnOnce() -> R) -> R {
    static JOINS: ThreadsLock<()> = ThreadsLock::new(());
    if ONE_THREAD {
        JOINS.with(|()| reach())
    } else {
        reach()
    }
}

/// A NUL-terminated UTF-8 argument; `None` when it is not UTF-8.
///
/// # Safety
/// `text` is a valid C string.
unsafe fn utf8_arg<'a>(text: *const c_char) -> Option<&'a str> {
    CStr::from_ptr(text).to_str().ok()
}

/// The message argument as a slice.
///
/// # Safety
/// `message` is readable for `len` bytes when `len` is not 0, and non-null then.
unsafe fn message_arg<'a>(message: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(message, len)
    }
}

/// The rollover a C value names; `None` for a value this library does not know.
fn rollover_of(value: zext_segment_rollover_t) -> Option<Rollover> {
    match value {
        ZEXT_SEGMENT_ROLLOVER_REFUSE => Some(Rollover::Refuse),
        ZEXT_SEGMENT_ROLLOVER_RESTART => Some(Rollover::Restart),
        _ => None,
    }
}

/// A sender for the profile `profile_json` describes, with the fields the caller owns stated in
/// `values_json` (a JSON object keyed by field name: every field that is not fixed by `equals` and
/// is not the transfer, total, offset or CRC field), whose first message carries `first_transfer`.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// gravestone on success and, on `_Z_ERR_CONFIG_INVALID_VALUE`, the reason, beginning `profile` or
/// `values` and naming the place.
///
/// Returns `Z_ERR_NULL` for a null `this_`, `profile_json` or `values_json`; `Z_EINVAL` for text
/// that is not UTF-8 or a `rollover` this library does not know; `_Z_ERR_CONFIG_INVALID_VALUE` for
/// a profile or values text that is refused; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room
/// for the sender; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is writable; `profile_json` and `values_json` are null or NUL-terminated C strings;
/// `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_segment_sender_new(
    this_: *mut zext_owned_segment_sender_t,
    profile_json: *const c_char,
    values_json: *const c_char,
    first_transfer: u64,
    rollover: zext_segment_rollover_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        *this_ = zext_owned_segment_sender_t::null_value();
        if profile_json.is_null() || values_json.is_null() {
            return Z_ERR_NULL;
        }
        let (Some(profile), Some(values)) = (utf8_arg(profile_json), utf8_arg(values_json)) else {
            return Z_EINVAL;
        };
        let Some(rollover) = rollover_of(rollover) else {
            return Z_EINVAL;
        };
        match SegmentSender::new(profile, values, first_transfer, rollover) {
            Ok(sender) => match zext_owned_segment_sender_t::adopt(sender) {
                Some(made) => {
                    *this_ = made;
                    Z_OK
                }
                None => Z_ERR_SYSTEM_OUT_OF_MEMORY,
            },
            Err(why) => refuse_document(refusal, "", &why, why.is_no_room()),
        }
    })
}

/// The defaults [`zext_segment_put_options_default`] writes.
const SEGMENT_PUT_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_segment_put_options_t);

/// Fill in the default put options, no timestamp, no further than the program's `struct_size`
/// (`crate::option_defaults::write_defaults`).
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_segment_put_options_default(this_: *mut zext_segment_put_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(this_.cast(), SEGMENT_PUT_DEFAULTS) };
}

/// Split one message with the sender behind `this_`, handing each piece to `emit`, and report it
/// through `result` and `refusal`: the one body both doors share.
///
/// # Safety
/// The arguments are those of the two doors.
unsafe fn split_reporting(
    this_: *const zext_loaned_segment_sender_t,
    message: *const u8,
    len: usize,
    chunk_bytes: usize,
    result: Option<&Out<zext_segment_result_t>>,
    refusal: *mut z_owned_string_t,
    emit: impl FnMut(&[u8], &[u8]) -> Result<(), ZResult>,
) -> ZResult {
    clear_refusal(refusal);
    if let Some(result) = result {
        result.put(&zext_segment_result_t::default());
    }
    let Some(sender) = sender_of(this_) else {
        return Z_ERR_NULL;
    };
    if message.is_null() && len != 0 {
        return Z_ERR_NULL;
    }
    let message = message_arg(message, len);
    let (code, report) = match locked(sender).split_parts(message, chunk_bytes, emit) {
        Ok(Split { transfer, pieces }) => (
            Z_OK,
            zext_segment_result_t {
                struct_size: 0,
                transfer,
                pieces,
                sent: pieces,
                ..zext_segment_result_t::default()
            },
        ),
        Err(SplitError::Refused(why)) => {
            tell_refusal(refusal, why.sentence());
            return Z_EINVAL;
        }
        Err(SplitError::Emit {
            error,
            transfer,
            sent,
            pieces,
        }) => {
            tell_refusal(
                refusal,
                c"a piece was not sent: the code returned says why, and the result how many went \
                  before it; the transfer number is used",
            );
            (
                error,
                zext_segment_result_t {
                    struct_size: 0,
                    transfer,
                    pieces,
                    sent,
                    ..zext_segment_result_t::default()
                },
            )
        }
    };
    if let Some(result) = result {
        result.put(&report);
    }
    code
}

/// Cut `message` into chunks of `chunk_bytes` and put each piece on `publisher`, in order, every
/// piece with the timestamp `options` gives (`options` may be null: no timestamp).
///
/// `result` and `refusal` may be null. `result` says how far the message went; `refusal` holds the
/// gravestone when every piece went out and says why otherwise.
///
/// Returns `Z_OK` when every piece was put; `Z_EINVAL` when the message was refused before any
/// piece (`refusal` says why, and no transfer number was used); the code of the put that failed,
/// after `result.sent` pieces, when one did (the transfer number is used); the code of the first
/// piece a peer missed that another took, `result.sent` being every piece
/// (`crate::piece_put`); `Z_ERR_NULL` for a null
/// sender or publisher, the gravestone, or a null message with a length. A `result` whose
/// `struct_size` is short of the base is refused with `Z_EINVAL` before anything is sent, with
/// nothing written to it and `refusal` left the gravestone.
///
/// # Safety
/// `this_` is null or a loaned sender; `publisher` is null or a loaned publisher; `message` is
/// readable for `len` bytes; `options` is null or valid, its timestamp null or valid for the call;
/// `refusal` is null or writable; `result` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_segment_sender_put(
    this_: *const zext_loaned_segment_sender_t,
    publisher: *const z_loaned_publisher_t,
    message: *const u8,
    len: usize,
    chunk_bytes: usize,
    options: *const zext_segment_put_options_t,
    result: *mut zext_segment_result_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        let result = match result_out(result) {
            Ok(result) => result,
            Err(code) => {
                clear_refusal(refusal);
                return code;
            }
        };
        if publisher.is_null() {
            clear_refusal(refusal);
            if let Some(result) = &result {
                result.put(&zext_segment_result_t::default());
            }
            return Z_ERR_NULL;
        }
        #[cfg(feature = "open-named")]
        if let Some(code) =
            crate::behaviours::publisher_refused(publisher, crate::behaviours::TRANSFERS)
        {
            clear_refusal(refusal);
            if let Some(result) = &result {
                result.put(&zext_segment_result_t::default());
            }
            return code;
        }
        let read = if options.is_null() {
            Ok(Default::default())
        } else {
            crate::sized_in::read_in(options)
        };
        let timestamp = match read {
            Ok(options) => options.timestamp,
            Err(code) => {
                clear_refusal(refusal);
                if let Some(result) = &result {
                    result.put(&zext_segment_result_t::default());
                }
                return code;
            }
        };
        let pieces = PiecePuts::new();
        let put = |header: &[u8], chunk: &[u8]| -> Result<(), ZResult> {
            let mut payload = z_owned_bytes_t::null_value();
            let copied = bytes_copy_from_parts(&mut payload, &[header, chunk]);
            if copied != Z_OK {
                return Err(copied);
            }
            let mut moved = z_moved_bytes_t { _this: payload };
            let mut defaults = core::mem::MaybeUninit::<z_publisher_put_options_t>::uninit();
            z_publisher_put_options_default(defaults.as_mut_ptr());
            let mut put_options = defaults.assume_init();
            put_options.timestamp = timestamp.cast_mut();
            pieces.put(publisher, &mut moved, &put_options)
        };
        pieces.answer(split_reporting(
            this_,
            message,
            len,
            chunk_bytes,
            result.as_ref(),
            refusal,
            put,
        ))
    })
}

/// Cut `message` into chunks of `chunk_bytes` and hand each piece, header and chunk, to `emit` with
/// `context`, in order: for a caller that sends the pieces some other way, as the replies of a
/// query for instance. The piece is valid only during the call; `emit` must not call this sender.
///
/// Returns `Z_OK` when `emit` accepted every piece; `Z_EINVAL` when the message was refused before
/// any piece (`refusal` says why, and no transfer number was used); what `emit` returned, after
/// `result.sent` pieces, when it returned anything but `Z_OK` (the transfer number is used);
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, after `result.sent` pieces, when there was no room to join the
/// next piece where payloads are kept (the transfer number is used);
/// `Z_ERR_NULL` for a null sender or `emit`, the gravestone, or a null message with a length. A
/// `result` whose `struct_size` is short of the base is refused with `Z_EINVAL` before any piece,
/// with nothing written to it and `refusal` left the gravestone.
///
/// # Safety
/// `this_` is null or a loaned sender; `message` is readable for `len` bytes; `emit` is safe to call
/// with `context`; `refusal` is null or writable; `result` is null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_segment_sender_split(
    this_: *const zext_loaned_segment_sender_t,
    message: *const u8,
    len: usize,
    chunk_bytes: usize,
    emit: Option<zext_segment_piece_fn>,
    context: *mut c_void,
    result: *mut zext_segment_result_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        let result = match result_out(result) {
            Ok(result) => result,
            Err(code) => {
                clear_refusal(refusal);
                return code;
            }
        };
        let Some(emit) = emit else {
            clear_refusal(refusal);
            if let Some(result) = &result {
                result.put(&zext_segment_result_t::default());
            }
            return Z_ERR_NULL;
        };
        let hand = |header: &[u8], chunk: &[u8]| -> Result<(), ZResult> {
            // The piece is joined where a payload's bytes are kept, so the door takes no area of
            // its own for the largest piece a caller's chunk could make.
            let joined = beside_other_splits(|| ByteBuf::copy_of_parts(&[header, chunk]))
                .map_err(crate::bytes::no_room_code)?;
            let piece = joined.flat().unwrap_or_default();
            // With no lock of the splits held, as the callback may split on another sender.
            let answer = emit(piece.as_ptr(), piece.len(), context);
            beside_other_splits(|| drop(joined));
            match answer {
                Z_OK => Ok(()),
                code => Err(code),
            }
        };
        split_reporting(
            this_,
            message,
            len,
            chunk_bytes,
            result.as_ref(),
            refusal,
            hand,
        )
    })
}

/// The number the next message carries, written to `out`. `ZEXT_ERR_NOT_FOUND` when the largest was
/// sent and the sender does not restart, `Z_ERR_NULL` for a null argument or the gravestone; zeroed on
/// every error.
///
/// # Safety
/// `this_` is null or a loaned sender; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_segment_sender_get_next_number(
    this_: *const zext_loaned_segment_sender_t,
    out: *mut u64,
) -> ZResult {
    guarded(|| {
        value_into(
            out,
            sender_of(this_)
                .ok_or(Z_ERR_NULL)
                .and_then(|sender| locked(sender).next().ok_or(ZEXT_ERR_NOT_FOUND)),
        )
    })
}

/// Make `value` the number the next message carries. A value past the transfer field's width is
/// accepted here and refused by the next message, as a first number is.
///
/// Returns `Z_ERR_NULL` for a null sender or the gravestone and `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a mutably loaned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_segment_sender_set_next(
    this_: *mut zext_loaned_segment_sender_t,
    value: u64,
) -> ZResult {
    guarded(|| {
        let Some(sender) = sender_of(this_) else {
            return Z_ERR_NULL;
        };
        locked(sender).set(value);
        Z_OK
    })
}

/// Borrow a sender. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_segment_sender_loan(
    this_: *const zext_owned_segment_sender_t,
) -> *const zext_loaned_segment_sender_t {
    this_.cast::<zext_loaned_segment_sender_t>()
}

/// Borrow a sender mutably, for the door that changes the number the next message carries. A
/// pointer cast, as the loan is.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_segment_sender_loan_mut(
    this_: *mut zext_owned_segment_sender_t,
) -> *mut zext_loaned_segment_sender_t {
    this_.cast::<zext_loaned_segment_sender_t>()
}

/// The moved form of a sender, for `zext_segment_sender_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_segment_sender_move(
    this_: *mut zext_owned_segment_sender_t,
) -> *mut zext_moved_segment_sender_t {
    this_.cast::<zext_moved_segment_sender_t>()
}

/// Release a sender and leave the gravestone. A second drop, and a drop of the gravestone, do
/// nothing.
///
/// # Safety
/// `this_` is null or a moved sender.
#[no_mangle]
pub unsafe extern "C" fn zext_segment_sender_drop(this_: *mut zext_moved_segment_sender_t) {
    crate::abi::owned_row!(drop zext_owned_segment_sender_t, zext_segment_sender_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_segment_sender_t>::facts());
}

/// Let go of the sender a live handle holds.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_segment_sender(handle: *mut c_void) {
    drop(Box::from_raw(handle.cast::<ThreadsMutex<SegmentSender>>()));
}

crate::abi::impl_type_facts!(
    zext_owned_segment_sender_t,
    Some(free_segment_sender as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_segment_sender_null(
    this_: *mut zext_owned_segment_sender_t,
) {
    crate::abi::owned_row!(null zext_owned_segment_sender_t, zext_internal_segment_sender_null);
    if !this_.is_null() {
        *this_ = zext_owned_segment_sender_t::null_value();
    }
}

/// Whether the slot holds a sender.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_segment_sender_check(
    this_: *const zext_owned_segment_sender_t,
) -> bool {
    crate::abi::owned_row!(check zext_owned_segment_sender_t, zext_internal_segment_sender_check);
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

#[cfg(test)]
mod tests {

    /// The options are sized by the program: the default door writes no further than the program's
    /// `struct_size` and keeps it, and the doors' reading takes this build's struct, a struct of the
    /// base in a buffer exactly that long and a longer one with its tail zero, and refuses one
    /// short of the base, and a longer one with a byte set past this build's. Turned red by a
    /// default that writes the whole struct whatever its size, or a door that reads it whole.
    #[test]
    fn the_options_are_read_and_defaulted_no_further_than_their_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            SEGMENT_PUT_DEFAULTS,
            &zext_segment_put_options_t::default(),
            |a, b| a.struct_size == b.struct_size && a.timestamp == b.timestamp,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_segment_put_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(&zext_segment_put_options_t::default(), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK)
        });
    }
    use super::*;

    /// Both doors refuse, untouched, a result a byte short of its base, before the sender is
    /// read. Turned red by a write before the size is read.
    #[test]
    fn a_result_short_of_its_struct_is_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_segment_result_t, _>(
            |result| {
                // SAFETY: `result` is a live struct of this build's size; nothing else is named.
                unsafe {
                    zext_segment_sender_put(
                        core::ptr::null(),
                        core::ptr::null(),
                        core::ptr::null(),
                        0,
                        1,
                        core::ptr::null(),
                        result,
                        core::ptr::null_mut(),
                    )
                }
            },
            Z_EINVAL,
        );
        crate::sized::a_short_struct_is_refused_untouched::<zext_segment_result_t, _>(
            |result| {
                // SAFETY: as above.
                unsafe {
                    zext_segment_sender_split(
                        core::ptr::null(),
                        core::ptr::null(),
                        0,
                        1,
                        None,
                        core::ptr::null_mut(),
                        result,
                        core::ptr::null_mut(),
                    )
                }
            },
            Z_EINVAL,
        );
    }
}
