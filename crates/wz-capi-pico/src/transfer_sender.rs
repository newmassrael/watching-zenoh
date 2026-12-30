// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_transfer_sender_*`: the SENDING side of a message larger than one frame, from C. The message
//! is cut into the segments a segment profile describes, each segment is protected on one stream of
//! the end-to-end sender the program hands over, and each frame is put on a publisher or handed to
//! the program's visitor, in order (`docs/design/zext-transfer.md`).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `transfer-sender` capability implies `e2e-sender`. The cutting and
//! the protection are [`wz_app_frame::transfer_sender`]'s, which refuses a message either part
//! would refuse before any segment; this file is the pico ABI's names, result codes and ownership
//! around it.
//!
//! Nothing is allocated per message: the area a segment and its frame are written into is
//! allocated once, when the sender is made, and kept with it under its lock.

use alloc::vec::Vec;
use core::ffi::{c_char, c_void};

use wz_app_frame::segment_sender::{Rollover, SegmentSender, Split};
use wz_app_frame::transfer_sender::{Handout, TransferError, TransferSender};
use wz_session_core::byte_cells::zeroed_bytes;

use crate::abi::{z_owned_bytes_t, z_owned_string_t};
use crate::bytes::{z_bytes_copy_from_buf, z_bytes_move};
use crate::e2e::{adopt, behind, bytes_arg, clear_refusal, free_held, locked, utf8_arg};
use crate::e2e_sender::{take_sender, zext_moved_e2e_sender_t};
use crate::ffi::{guard_val, guarded};
use crate::option_defaults::{defaults, preset, write_defaults, Defaults};
use crate::piece_put::PiecePuts;
use crate::pubsub::z_loaned_publisher_t;
use crate::refusal_slot::{refuse_document, tell_refusal};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};
use crate::sized::{Out, SizedOut};

/// What a sender does after the message that carried the largest transfer number its field holds.
pub type zext_transfer_rollover_t = u8;

/// Refuse the next message. The value a caller passes unless its deployment states otherwise.
pub const ZEXT_TRANSFER_ROLLOVER_REFUSE: zext_transfer_rollover_t = 0;
/// Go back to the number the sender was made with.
pub const ZEXT_TRANSFER_ROLLOVER_RESTART: zext_transfer_rollover_t = 1;

/// An owned sender: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_transfer_sender_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned sender: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_transfer_sender_t {
    pub(crate) handle: *mut c_void,
}

/// A moved sender (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_transfer_sender_t {
    pub(crate) _this: zext_owned_transfer_sender_t,
}

/// How a sender is made.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_sender_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The number the first message carries.
    pub first_transfer: u64,
    /// The protection's stream the frames count on.
    pub stream: usize,
    /// A `ZEXT_TRANSFER_ROLLOVER_*` value.
    pub rollover: zext_transfer_rollover_t,
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 1],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_sender_options_t, first_transfer) == 8);
    assert!(offset_of!(zext_transfer_sender_options_t, stream) == 16);
    assert!(offset_of!(zext_transfer_sender_options_t, rollover) == 16 + W);
    assert!(offset_of!(zext_transfer_sender_options_t, reserved) == 17 + W);
    assert!(size_of::<zext_transfer_sender_options_t>() == 16 + 2 * W);
};

impl Default for zext_transfer_sender_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            first_transfer: 0,
            stream: 0,
            rollover: ZEXT_TRANSFER_ROLLOVER_REFUSE,
            reserved: [0; core::mem::size_of::<usize>() - 1],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct (the first
// number 0 on stream 0, refusing), which the door reads as it reads a program's.
unsafe impl crate::sized_in::SizedIn for zext_transfer_sender_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// How far one put or split went.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_result_t {
    /// The bytes of the struct the library filled.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The number the segments carried; 0 when refused.
    pub transfer: u64,
    /// How many segments the message was cut into; 0 when refused.
    pub segments: usize,
    /// How many frames went out.
    pub sent: usize,
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_result_t, transfer) == 8);
    assert!(offset_of!(zext_transfer_result_t, segments) == 16);
    assert!(offset_of!(zext_transfer_result_t, sent) == 16 + W);
    assert!(size_of::<zext_transfer_result_t>() == 16 + 2 * W);
};

impl Default for zext_transfer_result_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            transfer: 0,
            segments: 0,
            sent: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_transfer_result_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What [`zext_transfer_sender_split`] hands each protected frame to, with the context last: anything
/// but `Z_OK` stops the transfer, and the split returns it.
pub type zext_transfer_frame_fn =
    unsafe extern "C" fn(frame: *const u8, len: usize, context: *mut c_void) -> ZResult;

/// A sender and the area its segments and frames are written into.
struct State {
    sender: TransferSender,
    area: Vec<u8>,
}

/// The handle word of a loaned sender.
fn word(this_: *const zext_loaned_transfer_sender_t) -> *const *mut c_void {
    this_.cast::<*mut c_void>()
}

/// The program's result struct, or none for a null pointer; `Z_EINVAL` for one short of its struct.
///
/// # Safety
/// `result` is null or a struct of `struct_size` writable bytes.
unsafe fn result_out(
    result: *mut zext_transfer_result_t,
) -> Result<Option<Out<zext_transfer_result_t>>, ZResult> {
    if result.is_null() {
        return Ok(None);
    }
    Out::of(result).map(Some)
}

/// Send `message` through `emit` and report how far it went, the one body of the put and the split.
///
/// # Safety
/// `this_` is null or a loaned sender; `message` is readable for `len` bytes; `refusal` is null or
/// writable.
unsafe fn send_reporting(
    this_: *const zext_loaned_transfer_sender_t,
    message: *const u8,
    len: usize,
    result: Option<&Out<zext_transfer_result_t>>,
    refusal: *mut z_owned_string_t,
    emit: impl FnMut(&[u8]) -> Result<(), ZResult>,
) -> ZResult {
    clear_refusal(refusal);
    if let Some(result) = result {
        result.put(&zext_transfer_result_t::default());
    }
    let Some(state) = behind::<State>(word(this_)) else {
        return Z_ERR_NULL;
    };
    if message.is_null() && len != 0 {
        return Z_ERR_NULL;
    }
    let message = bytes_arg(message, len);
    let mut held = locked(state);
    let State { sender, area } = &mut *held;
    let (code, report) = match sender.send(message, area, emit) {
        Ok(Split { transfer, pieces }) => (
            Z_OK,
            zext_transfer_result_t {
                transfer,
                segments: pieces,
                sent: pieces,
                ..zext_transfer_result_t::default()
            },
        ),
        Err(TransferError::Refused(why)) => {
            tell_refusal(refusal, why.sentence());
            return Z_EINVAL;
        }
        Err(TransferError::Stopped {
            error,
            transfer,
            sent,
            pieces,
        }) => {
            let (code, why) = match error {
                Handout::Emit(code) => (
                    code,
                    c"a frame was not sent: the code returned says why, and the result how many \
                      went before it; the transfer number is used",
                ),
                // The counter was asked for every frame before the first went out, so a
                // protection that refuses part way is one whose values no longer build a frame.
                Handout::Protect(why) => (Z_EINVAL, why.sentence()),
            };
            tell_refusal(refusal, why);
            (
                code,
                zext_transfer_result_t {
                    transfer,
                    segments: pieces,
                    sent,
                    ..zext_transfer_result_t::default()
                },
            )
        }
    };
    if let Some(result) = result {
        result.put(&report);
    }
    code
}

/// The defaults [`zext_transfer_sender_options_default`] writes.
const SENDER_DEFAULTS: Defaults = defaults!(sized zext_transfer_sender_options_t, &[
    preset!(zext_transfer_sender_options_t, rollover: zext_transfer_rollover_t = ZEXT_TRANSFER_ROLLOVER_REFUSE),
]);

/// Fill in the default options: the first number 0, on stream 0, refusing after the largest.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_options_default(
    this_: *mut zext_transfer_sender_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), SENDER_DEFAULTS) };
}

/// The options `options` states (null: the defaults); `ZEXT_ERR_UNSUPPORTED` for a reserved byte
/// set, so a later field can take those bytes without a program's stray byte meaning it.
///
/// # Safety
/// `options` is null or a struct of its `struct_size`.
unsafe fn sender_options(
    options: *const zext_transfer_sender_options_t,
) -> Result<zext_transfer_sender_options_t, ZResult> {
    let options = if options.is_null() {
        zext_transfer_sender_options_t::default()
    } else {
        crate::sized_in::read_in(options)?
    };
    if options
        .reserved_size
        .iter()
        .chain(&options.reserved)
        .any(|byte| *byte != 0)
    {
        return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    Ok(options)
}

/// Make a sender that cuts each message into segments of `segment_bytes` as `segment_profile_json`
/// describes, with the program's fields in `values_json`, and protects each on the options' stream of
/// `protection`, which it takes on every path. `this_` holds the gravestone on every error.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `this_` or text, or a null or dropped protection;
/// `Z_EINVAL` for text that is not UTF-8, options short of their struct or a rollover this library
/// does not know; `ZEXT_ERR_UNSUPPORTED` for a reserved byte of the options set;
/// `Z_ERR_CONFIG_INVALID_VALUE` for a segment profile or values refused, or a sender
/// its parts cannot carry (a segment of 0 bytes or of another size than the profile's, a stream
/// the protection does not keep, a frame its length field cannot state), `refusal` saying why;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the sender.
///
/// # Safety
/// `this_` is null or writable; `protection` is null or a moved sender of the program's; the texts
/// are null or NUL-terminated C strings; `options` is null or a struct of its `struct_size`; `refusal` is
/// null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_new(
    this_: *mut zext_owned_transfer_sender_t,
    protection: *mut zext_moved_e2e_sender_t,
    segment_profile_json: *const c_char,
    values_json: *const c_char,
    segment_bytes: usize,
    options: *const zext_transfer_sender_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        let protection = take_sender(protection);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        let Some(protection) = protection else {
            return Z_ERR_NULL;
        };
        if segment_profile_json.is_null() || values_json.is_null() {
            return Z_ERR_NULL;
        }
        let (Some(profile), Some(values)) = (utf8_arg(segment_profile_json), utf8_arg(values_json))
        else {
            return Z_EINVAL;
        };
        let options = match sender_options(options) {
            Ok(options) => options,
            Err(code) => return code,
        };
        let rollover = match options.rollover {
            ZEXT_TRANSFER_ROLLOVER_REFUSE => Rollover::Refuse,
            ZEXT_TRANSFER_ROLLOVER_RESTART => Rollover::Restart,
            _ => return Z_EINVAL,
        };
        let segments = match SegmentSender::new(profile, values, options.first_transfer, rollover) {
            Ok(segments) => segments,
            Err(why) => return refuse_document(refusal, "segment ", &why, why.is_no_room()),
        };
        let sender = match TransferSender::new(segments, protection, options.stream, segment_bytes)
        {
            Ok(sender) => sender,
            Err(why) => return refuse_document(refusal, "transfer: ", &why, false),
        };
        match zeroed_bytes(sender.area_bytes()) {
            Some(area) => adopt(&mut (*this_).handle, State { sender, area }),
            None => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        }
    })
}

/// Cut `message` into segments and put each protected frame on `publisher`, in order.
///
/// `result` and `refusal` may be null. Returns `Z_OK` when every frame was put; `Z_EINVAL` when the
/// message was refused before any segment (no number used) or a frame could not be protected once
/// the transfer started; the code of the put that failed, after `result.sent` frames; the code of the
/// first frame a peer missed that another took, every frame sent (`crate::piece_put`); `Z_ERR_NULL`
/// for a null sender or publisher, the gravestone, or a null message with a length. A `result` short
/// of its struct is refused with `Z_EINVAL` before anything is sent, nothing written to it.
///
/// # Safety
/// `this_` is null or a loaned sender; `publisher` is null or a loaned publisher; `message` is
/// readable for `len` bytes; `result` is null or a struct of `struct_size` writable bytes; `refusal` is
/// null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_put(
    this_: *const zext_loaned_transfer_sender_t,
    publisher: *const z_loaned_publisher_t,
    message: *const u8,
    len: usize,
    result: *mut zext_transfer_result_t,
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
                result.put(&zext_transfer_result_t::default());
            }
            return Z_ERR_NULL;
        }
        let pieces = PiecePuts::new();
        let put = |frame: &[u8]| -> Result<(), ZResult> {
            // All zero is the gravestone, which the copy fills.
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            let copied = crate::ffi::step(|| {
                z_bytes_copy_from_buf(&mut payload, frame.as_ptr(), frame.len())
            });
            if copied != Z_OK {
                return Err(copied);
            }
            pieces.put(publisher, z_bytes_move(&mut payload), core::ptr::null())
        };
        pieces.answer(send_reporting(
            this_,
            message,
            len,
            result.as_ref(),
            refusal,
            put,
        ))
    })
}

/// As [`zext_transfer_sender_put`], each protected frame handed to `emit` with `context` in place of a
/// put; what `emit` returned when it returned anything but `Z_OK`, and `Z_ERR_NULL` for no `emit`.
/// The frame is valid only during the call; `emit` must not call this sender.
///
/// # Safety
/// As the put's; `emit` is safe to call with `context`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_transfer_sender_split(
    this_: *const zext_loaned_transfer_sender_t,
    message: *const u8,
    len: usize,
    emit: Option<zext_transfer_frame_fn>,
    context: *mut c_void,
    result: *mut zext_transfer_result_t,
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
                result.put(&zext_transfer_result_t::default());
            }
            return Z_ERR_NULL;
        };
        let hand = |frame: &[u8]| match emit(frame.as_ptr(), frame.len(), context) {
            Z_OK => Ok(()),
            code => Err(code),
        };
        send_reporting(this_, message, len, result.as_ref(), refusal, hand)
    })
}

/// The bytes of the largest frame, written to `out`: the protection's header, the segment header
/// and a whole segment. `Z_ERR_NULL` for a null argument or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned sender; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_get_frame_size(
    this_: *const zext_loaned_transfer_sender_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(state) = behind::<State>(word(this_)) else {
            return Z_ERR_NULL;
        };
        if out.is_null() {
            return Z_ERR_NULL;
        }
        *out = locked(state).sender.frame_bytes();
        Z_OK
    })
}

/// The number the next message carries, written to `out`; `false`, `out` untouched, for a null
/// argument, the gravestone, or a number spent.
///
/// # Safety
/// `this_` is null or a loaned sender; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_get_next(
    this_: *const zext_loaned_transfer_sender_t,
    out: *mut u64,
) -> bool {
    guard_val(|| {
        if out.is_null() {
            return false;
        }
        let Some(state) = behind::<State>(word(this_)) else {
            return false;
        };
        let Some(next) = locked(state).sender.next() else {
            return false;
        };
        *out = next;
        true
    })
}

/// Make `value` the number the next message carries; a value past the transfer field is refused by
/// the next message. `Z_ERR_NULL` for a null sender or the gravestone, `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a mutably loaned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_set_next(
    this_: *mut zext_loaned_transfer_sender_t,
    value: u64,
) -> ZResult {
    guarded(|| {
        let Some(state) = behind::<State>(word(this_)) else {
            return Z_ERR_NULL;
        };
        locked(state).sender.set_next(value);
        Z_OK
    })
}

/// Borrow a sender. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_loan(
    this_: *const zext_owned_transfer_sender_t,
) -> *const zext_loaned_transfer_sender_t {
    this_.cast::<zext_loaned_transfer_sender_t>()
}

/// Borrow a sender mutably, for the door that changes the number the next message carries. A
/// pointer cast, as the loan is.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_loan_mut(
    this_: *mut zext_owned_transfer_sender_t,
) -> *mut zext_loaned_transfer_sender_t {
    this_.cast::<zext_loaned_transfer_sender_t>()
}

/// The moved form of a sender, for `zext_transfer_sender_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_move(
    this_: *mut zext_owned_transfer_sender_t,
) -> *mut zext_moved_transfer_sender_t {
    this_.cast::<zext_moved_transfer_sender_t>()
}

/// Release a sender, its protection and its area, and leave the gravestone. A second drop, and a
/// drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved sender.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_sender_drop(this_: *mut zext_moved_transfer_sender_t) {
    crate::abi::owned_row!(drop zext_owned_transfer_sender_t, zext_transfer_sender_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_transfer_sender_t>::facts());
}

/// Let go of the sender a live handle holds.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_sender(handle: *mut c_void) {
    free_held::<State>(handle);
}

crate::abi::impl_type_facts!(
    zext_owned_transfer_sender_t,
    Some(free_sender as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_transfer_sender_null(
    this_: *mut zext_owned_transfer_sender_t,
) {
    crate::abi::owned_row!(null zext_owned_transfer_sender_t, zext_internal_transfer_sender_null);
    if !this_.is_null() {
        (*this_).handle = core::ptr::null_mut();
    }
}

/// Whether the slot holds a sender.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_transfer_sender_check(
    this_: *const zext_owned_transfer_sender_t,
) -> bool {
    crate::abi::owned_row!(check zext_owned_transfer_sender_t, zext_internal_transfer_sender_check);
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

// The puts of each door that cuts a message, its own beside the replay publisher's and the segment
// sender's. Named, as both libraries compile this file from a path.
#[cfg(all(
    test,
    not(wz_additional_apart),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base",
    feature = "segment-sender",
    feature = "replay-cache",
    feature = "link-facts",
    feature = "config-policy",
    feature = "config-limits"
))]
#[path = "transfer_sender/piece_put_world.rs"]
mod piece_put_world;

#[cfg(test)]
mod tests {
    use alloc::ffi::CString;
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use crate::result::Z_ERR_CONFIG_INVALID_VALUE;

    use wz_app_frame::e2e_frame::Values;
    use wz_app_frame::e2e_profile::Profile;
    use wz_app_frame::e2e_stream_sender::{SenderOptions, StreamSender};
    use wz_app_frame::segment_sender::Refusal;

    use super::*;
    use crate::bytes::{
        z_internal_string_check, z_string_data, z_string_drop, z_string_len, z_string_loan,
        z_string_move,
    };
    use crate::e2e_sender::{zext_e2e_sender_move, zext_e2e_sender_new, zext_owned_e2e_sender_t};

    /// The default is written by its own row through the one writer, no further than the
    /// program's `struct_size`: the first transfer 0, stream 0, refusing past the largest number.
    /// Turned red by a default door that writes its struct itself or by another door's row, or a
    /// default that writes the whole struct whatever its size.
    #[test]
    fn the_options_are_defaulted_by_their_row_no_further_than_their_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            SENDER_DEFAULTS,
            &zext_transfer_sender_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_transfer_sender_options_default(at) },
        );
    }

    /// A CRC-16 over a one-byte counter, a two-byte length and the payload.
    const PROTECTION: &str = r#"{
      "name": "syn-transfer",
      "fields": [
        {"name": "crc", "bytes": 2},
        {"name": "counter", "bytes": 1},
        {"name": "length", "bytes": 2}
      ],
      "crc": {"field": "crc", "width": 16, "poly": "0x8005", "init": "0x0000",
              "refin": true, "refout": true, "xorout": "0x0000",
              "cover": ["counter", "length", "@payload"]},
      "length": {"field": "length", "counts": "frame"},
      "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 0}
    }"#;

    /// A mark, a one-byte number, a two-byte size and an offset in segments of 4 bytes, and a
    /// last flag.
    const SEGMENTS: &str = concat!(
        r#"{"name":"t","segments":{"fields":["#,
        r#"{"name":"mark","bytes":1,"equals":"0x5A"},"#,
        r#"{"name":"number","bytes":1},"#,
        r#"{"name":"size","bytes":2},"#,
        r#"{"name":"at","bytes":2},"#,
        r#"{"name":"end","bytes":1}],"#,
        r#""transfer":"number","total":"size","offset":"at","last":"end","#,
        r#""offset_unit":"segments","segment_bytes":4,"total_max":64}}"#
    );

    const MESSAGE: &[u8; 10] = b"0123456789";

    /// The frames the core's transfer sender of the same two profiles hands out for `message`,
    /// numbered from `first`.
    fn oracle(first: u64, message: &[u8]) -> (Vec<Vec<u8>>, usize) {
        let segments =
            SegmentSender::new(SEGMENTS, "{}", first, Rollover::Refuse).expect("a segment sender");
        let protection = StreamSender::new(
            Profile::parse(PROTECTION).expect("a protection profile"),
            Values::parse("{}").expect("no values"),
            SenderOptions::default(),
        )
        .expect("a protection");
        let mut sender = TransferSender::new(segments, protection, 0, 4).expect("a sender");
        let mut area = vec![0u8; sender.area_bytes()];
        let mut out = Vec::new();
        sender
            .send(message, &mut area, |frame| {
                out.push(frame.to_vec());
                Ok::<(), ()>(())
            })
            .expect("sent");
        (out, sender.frame_bytes())
    }

    /// A protection made through the end-to-end door.
    fn protection() -> zext_owned_e2e_sender_t {
        let profile = CString::new(PROTECTION).expect("no NUL");
        let values = CString::new("{}").expect("no NUL");
        let mut owned = zext_owned_e2e_sender_t {
            handle: core::ptr::null_mut(),
        };
        // SAFETY: a local handle and C strings that outlive the call.
        let code = unsafe {
            zext_e2e_sender_new(
                &mut owned,
                profile.as_ptr(),
                values.as_ptr(),
                core::ptr::null(),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
        owned
    }

    /// The text a refusal slot holds, the slot dropped; empty for the gravestone.
    unsafe fn take_text(slot: &mut z_owned_string_t) -> String {
        if !z_internal_string_check(slot) {
            return String::new();
        }
        let text = z_string_loan(slot);
        let bytes = bytes_arg(z_string_data(text).cast::<u8>(), z_string_len(text));
        let out = String::from_utf8_lossy(bytes).into_owned();
        z_string_drop(z_string_move(slot));
        out
    }

    /// A sender made through the door, or the code and the refusal it answered; the protection
    /// handed over is asserted taken either way.
    unsafe fn made(
        segments: &str,
        segment_bytes: usize,
        options: Option<&zext_transfer_sender_options_t>,
    ) -> Result<zext_owned_transfer_sender_t, (ZResult, String)> {
        let mut guard = protection();
        let text = CString::new(segments).expect("no NUL");
        let values = CString::new("{}").expect("no NUL");
        let mut owned = zext_owned_transfer_sender_t {
            handle: core::ptr::without_provenance_mut::<c_void>(0x10),
        };
        let mut refusal: z_owned_string_t = core::mem::zeroed();
        let code = zext_transfer_sender_new(
            &mut owned,
            zext_e2e_sender_move(&mut guard),
            text.as_ptr(),
            values.as_ptr(),
            segment_bytes,
            options.map_or(core::ptr::null(), core::ptr::from_ref),
            &mut refusal,
        );
        assert!(
            guard.handle.is_null(),
            "the protection is taken on every path"
        );
        let why = take_text(&mut refusal);
        if code == Z_OK {
            assert!(!owned.handle.is_null());
            Ok(owned)
        } else {
            assert!(owned.handle.is_null(), "the gravestone on an error");
            Err((code, why))
        }
    }

    /// What the visitor was handed, and the frame it fails on (`usize::MAX` for none).
    struct Heard {
        frames: Vec<Vec<u8>>,
        fail_at: usize,
    }

    unsafe extern "C" fn hear(frame: *const u8, len: usize, context: *mut c_void) -> ZResult {
        let heard = &mut *context.cast::<Heard>();
        if heard.frames.len() == heard.fail_at {
            return -7;
        }
        heard
            .frames
            .push(core::slice::from_raw_parts(frame, len).to_vec());
        Z_OK
    }

    /// Split `message` through the door: the code, the frames, the result and the refusal.
    unsafe fn split(
        sender: &zext_owned_transfer_sender_t,
        message: &[u8],
        fail_at: usize,
    ) -> (ZResult, Vec<Vec<u8>>, zext_transfer_result_t, String) {
        let mut heard = Heard {
            frames: Vec::new(),
            fail_at,
        };
        let mut result = zext_transfer_result_t {
            transfer: 99,
            ..zext_transfer_result_t::default()
        };
        let mut refusal: z_owned_string_t = core::mem::zeroed();
        let code = zext_transfer_sender_split(
            zext_transfer_sender_loan(sender),
            message.as_ptr(),
            message.len(),
            Some(hear),
            core::ptr::from_mut(&mut heard).cast::<c_void>(),
            &mut result,
            &mut refusal,
        );
        (code, heard.frames, result, take_text(&mut refusal))
    }

    unsafe fn next_of(sender: &zext_owned_transfer_sender_t) -> Option<u64> {
        let mut next = u64::MAX;
        zext_transfer_sender_get_next(zext_transfer_sender_loan(sender), &mut next).then_some(next)
    }

    unsafe fn dropped(mut sender: zext_owned_transfer_sender_t) {
        zext_transfer_sender_drop(zext_transfer_sender_move(&mut sender));
        assert!(!zext_internal_transfer_sender_check(&sender));
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn the_options_default_and_a_short_options_struct_is_refused() {
        let mut options = zext_transfer_sender_options_t {
            first_transfer: 7,
            stream: 3,
            rollover: ZEXT_TRANSFER_ROLLOVER_RESTART,
            ..zext_transfer_sender_options_t::default()
        };
        // SAFETY: a local struct of this build's size.
        unsafe { zext_transfer_sender_options_default(&mut options) };
        assert_eq!(options, zext_transfer_sender_options_t::default());
        let short = zext_transfer_sender_options_t {
            struct_size: 4,
            ..zext_transfer_sender_options_t::default()
        };
        // SAFETY: local values that outlive the call.
        let refused = unsafe { made(SEGMENTS, 4, Some(&short)) };
        assert_eq!(refused.err().expect("refused").0, Z_EINVAL);
        let unknown = zext_transfer_sender_options_t {
            rollover: 2,
            ..zext_transfer_sender_options_t::default()
        };
        // SAFETY: as above.
        let refused = unsafe { made(SEGMENTS, 4, Some(&unknown)) };
        assert_eq!(refused.err().expect("refused").0, Z_EINVAL);
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn the_split_hands_out_the_frames_of_the_core_sender_and_numbers_the_next() {
        // SAFETY: a sender made and dropped here; the message outlives the call.
        unsafe {
            let sender = made(SEGMENTS, 4, None).expect("made");
            let (code, frames, result, why) = split(&sender, MESSAGE, usize::MAX);
            assert_eq!(code, Z_OK, "{why}");
            assert!(why.is_empty());
            let (expected, frame_bytes) = oracle(0, MESSAGE);
            assert_eq!(frames, expected);
            assert_eq!(
                (result.transfer, result.segments, result.sent),
                (0, 3, 3),
                "the struct written whole"
            );
            assert_eq!(
                result.struct_size,
                core::mem::size_of::<zext_transfer_result_t>()
            );
            assert_eq!(next_of(&sender), Some(1));
            let mut size = 0usize;
            assert_eq!(
                zext_transfer_sender_get_frame_size(zext_transfer_sender_loan(&sender), &mut size),
                Z_OK
            );
            assert_eq!(size, frame_bytes);
            dropped(sender);
        }
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_message_refused_before_any_segment_uses_no_number() {
        // SAFETY: as above.
        unsafe {
            let sender = made(SEGMENTS, 4, None).expect("made");
            let (code, frames, result, why) = split(&sender, &[0u8; 65], usize::MAX);
            assert_eq!(code, Z_EINVAL);
            assert!(frames.is_empty());
            assert_eq!(
                result,
                zext_transfer_result_t::default(),
                "zeroed when refused"
            );
            let rule = Refusal::PastTotalMax { len: 65, max: 64 };
            assert_eq!(why.as_bytes(), rule.sentence().to_bytes());
            assert_eq!(next_of(&sender), Some(0));
            let mut result = zext_transfer_result_t::default();
            let code = zext_transfer_sender_split(
                zext_transfer_sender_loan(&sender),
                core::ptr::null(),
                3,
                Some(hear),
                core::ptr::null_mut(),
                &mut result,
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_ERR_NULL, "a null message with a length");
            assert_eq!(next_of(&sender), Some(0));
            dropped(sender);
        }
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_visitor_that_fails_part_way_stops_the_transfer_and_its_number_is_used() {
        // SAFETY: as above.
        unsafe {
            let sender = made(SEGMENTS, 4, None).expect("made");
            let (code, frames, result, why) = split(&sender, MESSAGE, 1);
            assert_eq!(code, -7, "the visitor's code");
            assert_eq!(frames.len(), 1);
            assert_eq!((result.transfer, result.segments, result.sent), (0, 3, 1));
            assert!(!why.is_empty(), "a stopped transfer leaves a reason");
            assert_eq!(next_of(&sender), Some(1));
            dropped(sender);
        }
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn the_next_number_is_set_and_the_rollover_is_the_options() {
        // SAFETY: as above.
        unsafe {
            let mut sender = made(SEGMENTS, 4, None).expect("made");
            assert_eq!(
                zext_transfer_sender_set_next(zext_transfer_sender_loan_mut(&mut sender), 255),
                Z_OK
            );
            assert_eq!(next_of(&sender), Some(255));
            let (code, _, result, _) = split(&sender, MESSAGE, usize::MAX);
            assert_eq!((code, result.transfer), (Z_OK, 255));
            assert_eq!(next_of(&sender), None, "spent under the refusing rollover");
            let (code, frames, _, _) = split(&sender, MESSAGE, usize::MAX);
            assert_eq!(code, Z_EINVAL);
            assert!(frames.is_empty());
            dropped(sender);

            let options = zext_transfer_sender_options_t {
                first_transfer: 3,
                rollover: ZEXT_TRANSFER_ROLLOVER_RESTART,
                ..zext_transfer_sender_options_t::default()
            };
            let mut sender = made(SEGMENTS, 4, Some(&options)).expect("made");
            assert_eq!(next_of(&sender), Some(3));
            zext_transfer_sender_set_next(zext_transfer_sender_loan_mut(&mut sender), 255);
            let (code, _, _, _) = split(&sender, MESSAGE, usize::MAX);
            assert_eq!(code, Z_OK);
            assert_eq!(next_of(&sender), Some(3), "back to the first number");
            dropped(sender);
        }
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_sender_its_parts_cannot_carry_is_refused_and_the_protection_taken() {
        // SAFETY: local values that outlive each call.
        unsafe {
            let (code, why) = made("{}", 4, None).err().expect("refused");
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            let profile =
                wz_app_frame::segment_profile::SegmentProfile::parse("{}").expect_err("refused");
            assert_eq!(why, alloc::format!("segment profile {profile}"));
            let (code, why) = made(SEGMENTS, 0, None).err().expect("refused");
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            assert_eq!(why, "transfer: a segment of 0 bytes carries nothing");
            let (code, why) = made(SEGMENTS, 8, None).err().expect("refused");
            assert_eq!(
                code, Z_ERR_CONFIG_INVALID_VALUE,
                "a segment of another size"
            );
            assert_eq!(
                why,
                "transfer: segments of 8 bytes, and the segment profile's offsets count segments \
                 of 4"
            );
            let other_stream = zext_transfer_sender_options_t {
                stream: 1,
                ..zext_transfer_sender_options_t::default()
            };
            let (code, why) = made(SEGMENTS, 4, Some(&other_stream))
                .err()
                .expect("refused");
            assert_eq!(
                code, Z_ERR_CONFIG_INVALID_VALUE,
                "a stream the protection lacks"
            );
            assert_eq!(
                why,
                "transfer: the protection keeps 1 stream(s), and stream 1 is not one"
            );
        }
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_null_or_dropped_argument_to_new_is_refused_and_the_protection_taken() {
        let text = CString::new(SEGMENTS).expect("no NUL");
        let values = CString::new("{}").expect("no NUL");
        let bad = [0xffu8, 0];
        // SAFETY: local values that outlive each call.
        unsafe {
            let mut guard = protection();
            let code = zext_transfer_sender_new(
                core::ptr::null_mut(),
                zext_e2e_sender_move(&mut guard),
                text.as_ptr(),
                values.as_ptr(),
                4,
                core::ptr::null(),
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_ERR_NULL);
            assert!(guard.handle.is_null(), "taken with a null slot");

            let mut owned = zext_owned_transfer_sender_t {
                handle: core::ptr::without_provenance_mut::<c_void>(0x10),
            };
            let code = zext_transfer_sender_new(
                &mut owned,
                zext_e2e_sender_move(&mut guard),
                text.as_ptr(),
                values.as_ptr(),
                4,
                core::ptr::null(),
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_ERR_NULL, "a dropped protection");
            assert!(owned.handle.is_null());

            for (segments, values, expected) in [
                (core::ptr::null(), values.as_ptr(), Z_ERR_NULL),
                (text.as_ptr(), core::ptr::null(), Z_ERR_NULL),
                (bad.as_ptr().cast::<c_char>(), values.as_ptr(), Z_EINVAL),
            ] {
                let mut guard = protection();
                let code = zext_transfer_sender_new(
                    &mut owned,
                    zext_e2e_sender_move(&mut guard),
                    segments,
                    values,
                    4,
                    core::ptr::null(),
                    core::ptr::null_mut(),
                );
                assert_eq!(code, expected);
                assert!(guard.handle.is_null());
                assert!(owned.handle.is_null());
            }
        }
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_short_result_is_refused_before_anything_is_sent() {
        // SAFETY: as above.
        unsafe {
            let sender = made(SEGMENTS, 4, None).expect("made");
            let mut result = zext_transfer_result_t {
                struct_size: 4,
                transfer: 42,
                ..zext_transfer_result_t::default()
            };
            let mut heard = Heard {
                frames: Vec::new(),
                fail_at: usize::MAX,
            };
            let code = zext_transfer_sender_split(
                zext_transfer_sender_loan(&sender),
                MESSAGE.as_ptr(),
                MESSAGE.len(),
                Some(hear),
                core::ptr::from_mut(&mut heard).cast::<c_void>(),
                &mut result,
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_EINVAL);
            assert!(heard.frames.is_empty());
            assert_eq!(
                (result.struct_size, result.transfer),
                (4, 42),
                "nothing written"
            );
            assert_eq!(next_of(&sender), Some(0));
            dropped(sender);
        }
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_null_publisher_visitor_or_sender_is_refused_with_the_result_zeroed() {
        // SAFETY: as above.
        unsafe {
            let sender = made(SEGMENTS, 4, None).expect("made");
            let mut result = zext_transfer_result_t {
                transfer: 42,
                ..zext_transfer_result_t::default()
            };
            let code = zext_transfer_sender_put(
                zext_transfer_sender_loan(&sender),
                core::ptr::null(),
                MESSAGE.as_ptr(),
                MESSAGE.len(),
                &mut result,
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_ERR_NULL);
            assert_eq!(result, zext_transfer_result_t::default());
            result.transfer = 42;
            let code = zext_transfer_sender_split(
                zext_transfer_sender_loan(&sender),
                MESSAGE.as_ptr(),
                MESSAGE.len(),
                None,
                core::ptr::null_mut(),
                &mut result,
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_ERR_NULL);
            assert_eq!(result, zext_transfer_result_t::default());
            assert_eq!(next_of(&sender), Some(0));
            let code = zext_transfer_sender_split(
                core::ptr::null(),
                MESSAGE.as_ptr(),
                MESSAGE.len(),
                Some(hear),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_ERR_NULL);
            dropped(sender);
        }
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn the_gravestone_answers_null_and_a_second_drop_does_nothing() {
        // SAFETY: local handles.
        unsafe {
            let mut sender = made(SEGMENTS, 4, None).expect("made");
            assert!(zext_internal_transfer_sender_check(&sender));
            zext_transfer_sender_drop(zext_transfer_sender_move(&mut sender));
            zext_transfer_sender_drop(zext_transfer_sender_move(&mut sender));
            zext_transfer_sender_drop(core::ptr::null_mut());
            assert!(!zext_internal_transfer_sender_check(&sender));
            assert!(!zext_internal_transfer_sender_check(core::ptr::null()));
            let mut size = 0usize;
            assert_eq!(
                zext_transfer_sender_get_frame_size(zext_transfer_sender_loan(&sender), &mut size),
                Z_ERR_NULL
            );
            assert_eq!(next_of(&sender), None);
            assert_eq!(
                zext_transfer_sender_set_next(zext_transfer_sender_loan_mut(&mut sender), 1),
                Z_ERR_NULL
            );
            let mut owned = zext_owned_transfer_sender_t {
                handle: core::ptr::without_provenance_mut::<c_void>(0x10),
            };
            zext_internal_transfer_sender_null(&mut owned);
            assert!(owned.handle.is_null());
        }
    }

    /// Every reserved byte this target has is refused set, and the defaults are taken. Turned red
    /// by a reading that leaves `reserved` or `reserved_size` unread.
    #[test]
    fn a_reserved_byte_set_is_refused() {
        let read = |options: &zext_transfer_sender_options_t| {
            // SAFETY: a live struct of this build's size.
            unsafe { sender_options(options) }.map_or_else(|code| code, |_| Z_OK)
        };
        let defaults = zext_transfer_sender_options_t::default();
        assert_eq!(read(&defaults), Z_OK);
        for at in 0..defaults.reserved_size.len() + defaults.reserved.len() {
            let mut set = defaults;
            if let Some(byte) = set.reserved_size.get_mut(at) {
                *byte = 1;
            } else {
                set.reserved[at - defaults.reserved_size.len()] = 1;
            }
            assert_eq!(read(&set), crate::result::ZEXT_ERR_UNSUPPORTED, "byte {at}");
        }
    }
}
