// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_e2e_sender_*`: the SENDING side of end-to-end protection, from C. A payload is protected
//! under a profile and the program's header values, with the counter the sender keeps for each
//! stream it sends on.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `e2e-sender` capability implies `unstable-api`. The sender is
//! [`wz_app_frame::e2e_stream_sender`]; ownership and threads are as `crate::e2e` describes.

use core::ffi::{c_char, c_void};

use wz_app_frame::e2e_frame::Values;
use wz_app_frame::e2e_profile::Profile;
use wz_app_frame::e2e_stream_sender::{
    describe, CellValues, Rollover, SenderOptions, StreamSender,
};
use wz_session_core::sentence;

use crate::abi::z_owned_string_t;
use crate::e2e::{
    adopt, behind, bytes_arg, clear_refusal, locked, release, utf8_arg, write_refusal,
};
use crate::ffi::{guard_val, guarded};
use crate::option_defaults::{preset, write_defaults, Defaults};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK,
};

/// What a stream does after the frame that carried its counter's largest value.
pub type zext_e2e_rollover_t = u8;

/// Refuse the stream's next frame. The value a caller passes unless its deployment states
/// otherwise.
pub const ZEXT_E2E_ROLLOVER_REFUSE: zext_e2e_rollover_t = 0;
/// Count on from zero.
pub const ZEXT_E2E_ROLLOVER_WRAP: zext_e2e_rollover_t = 1;

/// An owned sender: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_e2e_sender_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned sender: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_e2e_sender_t {
    pub(crate) handle: *mut c_void,
}

/// A moved sender (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_e2e_sender_t {
    pub(crate) _this: zext_owned_e2e_sender_t,
}

/// How a sender is made.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_e2e_sender_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The counter the first frame of every stream carries.
    pub first_counter: u64,
    /// How many streams the sender keeps a counter for, at least 1.
    pub streams: usize,
    /// A `ZEXT_E2E_ROLLOVER_*` value.
    pub rollover: zext_e2e_rollover_t,
    /// Whether a stream keeps its last frame, to protect an unchanged payload again without the
    /// full CRC computation. The frame is the same either way.
    pub crc_cache: bool,
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 2],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_e2e_sender_options_t, first_counter) == 8);
    assert!(offset_of!(zext_e2e_sender_options_t, streams) == 16);
    assert!(offset_of!(zext_e2e_sender_options_t, rollover) == 16 + W);
    assert!(offset_of!(zext_e2e_sender_options_t, crc_cache) == 17 + W);
    assert!(offset_of!(zext_e2e_sender_options_t, reserved) == 18 + W);
    assert!(size_of::<zext_e2e_sender_options_t>() == 16 + 2 * W);
};

impl Default for zext_e2e_sender_options_t {
    fn default() -> Self {
        Self {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            reserved: [0; core::mem::size_of::<usize>() - 2],
            struct_size: core::mem::size_of::<Self>(),
            first_counter: 0,
            streams: 1,
            rollover: ZEXT_E2E_ROLLOVER_REFUSE,
            crc_cache: false,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct (no stream, the
// refusing rollover, no cache), which the door refuses or reads as it reads a program's.
unsafe impl crate::sized_in::SizedIn for zext_e2e_sender_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The parts of the profile's message cell one frame states for itself, read from a struct the
/// program sized (`crate::sized_in`): each value is taken when its `states_*` flag is set, and the
/// value the sender was made with is kept when it is not.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_e2e_cell_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_in`).
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The value of the cell's kind part.
    pub kind: u64,
    /// The value of the cell's result part.
    pub result: u64,
    /// The value of the cell's sender identity part.
    pub sender: u64,
    /// Whether the frame states `kind`.
    pub states_kind: bool,
    /// Whether the frame states `result`.
    pub states_result: bool,
    /// Whether the frame states `sender`.
    pub states_sender: bool,
    /// Zero.
    pub reserved: [u8; 5],
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_e2e_cell_t, kind) == 8);
    assert!(offset_of!(zext_e2e_cell_t, result) == 16);
    assert!(offset_of!(zext_e2e_cell_t, sender) == 24);
    assert!(offset_of!(zext_e2e_cell_t, states_kind) == 32);
    assert!(offset_of!(zext_e2e_cell_t, states_result) == 33);
    assert!(offset_of!(zext_e2e_cell_t, states_sender) == 34);
    assert!(offset_of!(zext_e2e_cell_t, reserved) == 35);
    assert!(size_of::<zext_e2e_cell_t>() == 40);
};

impl Default for zext_e2e_cell_t {
    /// A cell that states no part, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            kind: 0,
            result: 0,
            sender: 0,
            states_kind: false,
            states_result: false,
            states_sender: false,
            reserved: [0; 5],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct: a cell that
// states no part.
unsafe impl crate::sized_in::SizedIn for zext_e2e_cell_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The cell values a program's struct states; `ZEXT_ERR_UNSUPPORTED` for a reserved byte set.
fn cell_values(cell: &zext_e2e_cell_t) -> Result<CellValues, ZResult> {
    if cell
        .reserved_size
        .iter()
        .chain(&cell.reserved)
        .any(|byte| *byte != 0)
    {
        return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    Ok(CellValues {
        kind: cell.states_kind.then_some(cell.kind),
        result: cell.states_result.then_some(cell.result),
        sender: cell.states_sender.then_some(cell.sender),
    })
}

/// The handle word of a loaned sender.
fn word(this_: *const zext_loaned_e2e_sender_t) -> *const *mut c_void {
    this_.cast::<*mut c_void>()
}

/// The sender options `options` states (null: the defaults); `ZEXT_ERR_UNSUPPORTED` for a reserved
/// byte set, `Z_EINVAL` for a rollover this library does not know. Every door that makes a sender
/// reads them here.
///
/// # Safety
/// `options` is null or valid.
pub(crate) unsafe fn sender_options(
    options: *const zext_e2e_sender_options_t,
) -> Result<SenderOptions, ZResult> {
    let options = if options.is_null() {
        zext_e2e_sender_options_t::default()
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
    let rollover = match options.rollover {
        ZEXT_E2E_ROLLOVER_REFUSE => Rollover::Refuse,
        ZEXT_E2E_ROLLOVER_WRAP => Rollover::Wrap,
        _ => return Err(Z_EINVAL),
    };
    Ok(SenderOptions {
        streams: options.streams,
        first_counter: options.first_counter,
        rollover,
        crc_cache: options.crc_cache,
    })
}

/// Box a made sender behind the caller's handle word.
pub(crate) fn adopt_sender(this_: &mut zext_owned_e2e_sender_t, sender: StreamSender) {
    this_.handle = adopt(sender);
}

/// Take the sender a moved handle holds and leave its gravestone, for a door that keeps the sender
/// it is handed; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `sender` is null or a moved sender of this library.
#[cfg(feature = "transfer-sender")]
pub(crate) unsafe fn take_sender(sender: *mut zext_moved_e2e_sender_t) -> Option<StreamSender> {
    if sender.is_null() {
        return None;
    }
    let raw = core::mem::replace(&mut (*sender)._this.handle, core::ptr::null_mut());
    if raw.is_null() {
        return None;
    }
    let held: crate::e2e::Mutex<StreamSender> =
        *alloc::boxed::Box::from_raw(raw.cast::<crate::e2e::Mutex<StreamSender>>());
    Some(crate::e2e::unlocked(held))
}

/// The defaults [`zext_e2e_sender_options_default`] writes.
static SENDER_DEFAULTS: Defaults = Defaults::sized::<zext_e2e_sender_options_t>(
    crate::option_defaults::image!(&[
        preset!(zext_e2e_sender_options_t, streams: usize = 1),
        preset!(zext_e2e_sender_options_t, rollover: zext_e2e_rollover_t = ZEXT_E2E_ROLLOVER_REFUSE),
    ]),
);

/// Fill in the default sender options: one stream, a first counter of 0, refuse after the largest
/// value, no CRC cache.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_options_default(this_: *mut zext_e2e_sender_options_t) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), &SENDER_DEFAULTS) };
}

/// A sender for the profile `profile_json` describes, whose fixed header values are `values_json`
/// (every field but the CRC, the length and the counter; `"@address"` for the fields the profile
/// derives from the node's address), made as `options` says (null: the defaults).
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// gravestone on success and, on `_Z_ERR_CONFIG_INVALID_VALUE`, the reason, beginning `profile` or
/// `values` and naming the place, or naming the option refused.
///
/// Returns `Z_ERR_NULL` for a null `this_`, `profile_json` or `values_json`; `Z_EINVAL` for text
/// that is not UTF-8 or a rollover this library does not know; `ZEXT_ERR_UNSUPPORTED` for a reserved
/// byte of `options` set; `_Z_ERR_CONFIG_INVALID_VALUE` for a
/// profile, values or option that is refused; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is writable; `profile_json` and `values_json` are null or NUL-terminated C strings;
/// `options` is null or valid; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_new(
    this_: *mut zext_owned_e2e_sender_t,
    profile_json: *const c_char,
    values_json: *const c_char,
    options: *const zext_e2e_sender_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        if profile_json.is_null() || values_json.is_null() {
            return Z_ERR_NULL;
        }
        let (Some(profile), Some(values)) = (utf8_arg(profile_json), utf8_arg(values_json)) else {
            return Z_EINVAL;
        };
        let options = match sender_options(options) {
            Ok(options) => options,
            Err(code) => return code,
        };
        let profile = match Profile::parse(profile) {
            Ok(p) => p,
            Err(e) => {
                write_refusal(refusal, &sentence!["profile: ", e]);
                return Z_ERR_CONFIG_INVALID_VALUE;
            }
        };
        let values = match Values::parse(values) {
            Ok(v) => v,
            Err(e) => {
                write_refusal(refusal, &sentence!["values: ", e]);
                return Z_ERR_CONFIG_INVALID_VALUE;
            }
        };
        match StreamSender::new(profile, values, options) {
            Ok(sender) => {
                adopt_sender(&mut *this_, sender);
                Z_OK
            }
            Err(why) => {
                write_refusal(refusal, &describe(&why));
                Z_ERR_CONFIG_INVALID_VALUE
            }
        }
    })
}

/// The size of the frame that protects a payload of `payload_len` bytes: the profile's header and
/// the payload. `Z_ERR_NULL` for a null argument or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned sender; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_get_frame_size(
    this_: *const zext_loaned_e2e_sender_t,
    payload_len: usize,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(sender) = behind::<StreamSender>(word(this_)) else {
            return Z_ERR_NULL;
        };
        if out.is_null() {
            return Z_ERR_NULL;
        }
        *out = locked(sender).frame_bytes(payload_len);
        Z_OK
    })
}

/// Protect `payload` on `stream`: the frame, header and payload, written to `out`, which has room
/// for `capacity` bytes, with its length in `written` and the counter it carries in `counter`
/// (which may be null). The stream's counter then moves on.
///
/// Returns `Z_OK`; `Z_ERR_OVERFLOW` when `capacity` is less than the frame
/// (`zext_e2e_sender_get_frame_size`); `Z_EINVAL` when the frame is refused (a stream the sender does
/// not have, a stream that sent its largest value and does not wrap, a payload longer than the
/// length field describes, a payload shorter than the bytes the profile places before the header,
/// a frame outside the profile's `frame` size bounds), `refusal` saying why; `Z_ERR_NULL` for a null sender, `out` or
/// `written`, the gravestone, or a null payload with a length. A call that does not return `Z_OK`
/// writes nothing to `out` and consumes no counter value.
///
/// # Safety
/// `this_` is null or a loaned sender; `payload` is readable for `len` bytes; `out` is writable for
/// `capacity` bytes and does not overlap `payload`; `written`, `counter` and `refusal` are null
/// or writable.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_e2e_sender_protect(
    this_: *const zext_loaned_e2e_sender_t,
    stream: usize,
    payload: *const u8,
    len: usize,
    out: *mut u8,
    capacity: usize,
    written: *mut usize,
    counter: *mut u64,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        protect_door(
            this_, stream, None, payload, len, out, capacity, written, counter, refusal,
        )
    })
}

/// [`zext_e2e_sender_protect`] of a frame that states the parts of the profile's message cell
/// `cell` gives, in place of the values the sender was made with, on the stream's one counter:
/// the frame takes the stream's next value whichever cell it carries.
///
/// Returns what `zext_e2e_sender_protect` returns, and also `Z_ERR_NULL` for a null `cell`;
/// `Z_EINVAL` for a `struct_size` of `cell` short of its struct, and for a cell part the frame
/// cannot state (a part the profile's cell does not name, a part derived from the node's address, a
/// value that does not fit its part), `refusal` saying why; `ZEXT_ERR_UNSUPPORTED` for a reserved
/// byte of `cell` set. A call that does not return `Z_OK` writes nothing to `out` and consumes no
/// counter value.
///
/// # Safety
/// As [`zext_e2e_sender_protect`]; `cell` is null or a struct of `struct_size` readable bytes.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_e2e_sender_protect_cell(
    this_: *const zext_loaned_e2e_sender_t,
    stream: usize,
    cell: *const zext_e2e_cell_t,
    payload: *const u8,
    len: usize,
    out: *mut u8,
    capacity: usize,
    written: *mut usize,
    counter: *mut u64,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        protect_door(
            this_,
            stream,
            Some(cell),
            payload,
            len,
            out,
            capacity,
            written,
            counter,
            refusal,
        )
    })
}

/// The one body of the two protecting doors: `cell` is `None` for the door that states no cell,
/// and the program's pointer for the one that does.
///
/// # Safety
/// As [`zext_e2e_sender_protect_cell`].
#[allow(clippy::too_many_arguments)]
unsafe fn protect_door(
    this_: *const zext_loaned_e2e_sender_t,
    stream: usize,
    cell: Option<*const zext_e2e_cell_t>,
    payload: *const u8,
    len: usize,
    out: *mut u8,
    capacity: usize,
    written: *mut usize,
    counter: *mut u64,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    clear_refusal(refusal);
    if !written.is_null() {
        *written = 0;
    }
    let Some(sender) = behind::<StreamSender>(word(this_)) else {
        return Z_ERR_NULL;
    };
    if out.is_null() || written.is_null() || (payload.is_null() && len != 0) {
        return Z_ERR_NULL;
    }
    let cell = match cell {
        None => CellValues::default(),
        Some(at) => match crate::sized_in::read_in(at).and_then(|c| cell_values(&c)) {
            Ok(values) => values,
            Err(code) => return code,
        },
    };
    let mut sender = locked(sender);
    if capacity < sender.frame_bytes(len) {
        return Z_ERR_OVERFLOW;
    }
    // The frame is written into the caller's buffer where it lies, and nothing is allocated.
    let frame = core::slice::from_raw_parts_mut(out, capacity);
    match sender.protect_cell_into(stream, &cell, bytes_arg(payload, len), frame) {
        Ok(frame) => {
            *written = frame.len;
            if !counter.is_null() {
                *counter = frame.counter;
            }
            Z_OK
        }
        Err(why) => {
            write_refusal(refusal, &sentence![why]);
            Z_EINVAL
        }
    }
}

/// The counter the stream's next frame carries. Returns `false`, and writes nothing, when the
/// stream sent its largest value and does not wrap, for a stream the sender does not have, or for a
/// null argument or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned sender; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_get_next(
    this_: *const zext_loaned_e2e_sender_t,
    stream: usize,
    out: *mut u64,
) -> bool {
    guard_val(|| {
        if out.is_null() {
            return false;
        }
        let Some(sender) = behind::<StreamSender>(word(this_)) else {
            return false;
        };
        let Ok(Some(next)) = locked(sender).next(stream) else {
            return false;
        };
        *out = next;
        true
    })
}

/// Make `value` the counter the stream's next frame carries.
///
/// Returns `Z_OK`; `Z_EINVAL` for a value the counter field cannot hold or a stream the sender does
/// not have; `Z_ERR_NULL` for a null sender or the gravestone.
///
/// # Safety
/// `this_` is null or a mutably loaned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_set_next(
    this_: *mut zext_loaned_e2e_sender_t,
    stream: usize,
    value: u64,
) -> ZResult {
    guarded(|| {
        let Some(sender) = behind::<StreamSender>(word(this_)) else {
            return Z_ERR_NULL;
        };
        match locked(sender).set(stream, value) {
            Ok(()) => Z_OK,
            Err(_) => Z_EINVAL,
        }
    })
}

/// Borrow a sender. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_loan(
    this_: *const zext_owned_e2e_sender_t,
) -> *const zext_loaned_e2e_sender_t {
    this_.cast::<zext_loaned_e2e_sender_t>()
}

/// Borrow a sender mutably, for a door that changes what the program set. A pointer cast, as the
/// loan is.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_loan_mut(
    this_: *mut zext_owned_e2e_sender_t,
) -> *mut zext_loaned_e2e_sender_t {
    this_.cast::<zext_loaned_e2e_sender_t>()
}

/// The moved form of a sender, for `zext_e2e_sender_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_move(
    this_: *mut zext_owned_e2e_sender_t,
) -> *mut zext_moved_e2e_sender_t {
    this_.cast::<zext_moved_e2e_sender_t>()
}

/// Release a sender and leave the gravestone. A second drop, and a drop of the gravestone, do
/// nothing.
///
/// # Safety
/// `this_` is null or a moved sender.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_drop(this_: *mut zext_moved_e2e_sender_t) {
    let _ = guarded(|| {
        if !this_.is_null() {
            release::<StreamSender>(core::ptr::addr_of_mut!((*this_)._this.handle));
        }
        Z_OK
    });
}

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_e2e_sender_null(this_: *mut zext_owned_e2e_sender_t) {
    if !this_.is_null() {
        (*this_).handle = core::ptr::null_mut();
    }
}

/// Whether the slot holds a sender.
///
/// # Safety
/// `this_` is null or an owned sender.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_e2e_sender_check(
    this_: *const zext_owned_e2e_sender_t,
) -> bool {
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

#[cfg(test)]
mod sized_tests {
    use super::*;
    use crate::result::Z_OK;

    /// The options are sized by the program: the default door writes no further than the program's
    /// `struct_size` and keeps it, and the doors' reading takes this build's struct, a struct of the
    /// base in a buffer exactly that long and a longer one with its tail zero, and refuses one
    /// short of the base, and a longer one with a byte set past this build's. Turned red by a
    /// default that writes the whole struct whatever its size, or a door that reads it whole.
    #[test]
    fn the_options_are_read_and_defaulted_no_further_than_their_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            &SENDER_DEFAULTS,
            &zext_e2e_sender_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_e2e_sender_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(&zext_e2e_sender_options_t::default(), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK)
        });
        crate::sized_in::the_size_rule_holds(&zext_e2e_sender_options_t::default(), Z_OK, |at| {
            // SAFETY: as above; the door every sender's options are read by.
            unsafe { sender_options(at) }.map_or_else(|code| code, |_| Z_OK)
        });
    }

    /// A frame's cell is read as the options are: no further than its size, a reserved byte set
    /// refused, a flag that is clear stating nothing. Turned red by a door that reads the cell
    /// whole, leaves a reserved byte unread, or takes a value whose flag is clear.
    #[test]
    fn a_cell_is_read_no_further_than_its_size_and_only_where_it_states_a_part() {
        crate::sized_in::the_size_rule_holds(&zext_e2e_cell_t::default(), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { crate::sized_in::read_in(at) }
                .and_then(|cell| cell_values(&cell))
                .map_or_else(|code| code, |_| Z_OK)
        });
        let defaults = zext_e2e_cell_t::default();
        for at in 0..defaults.reserved_size.len() + defaults.reserved.len() {
            let mut set = defaults;
            if let Some(byte) = set.reserved_size.get_mut(at) {
                *byte = 1;
            } else {
                set.reserved[at - defaults.reserved_size.len()] = 1;
            }
            assert_eq!(
                cell_values(&set),
                Err(crate::result::ZEXT_ERR_UNSUPPORTED),
                "byte {at}"
            );
        }
        let cell = zext_e2e_cell_t {
            kind: 3,
            result: 9,
            sender: 0x77,
            states_kind: true,
            states_sender: true,
            ..defaults
        };
        assert_eq!(
            cell_values(&cell),
            Ok(CellValues {
                kind: Some(3),
                result: None,
                sender: Some(0x77),
            })
        );
    }

    /// Every reserved byte this target has is refused set, and the defaults are taken. Turned red
    /// by a reading that leaves `reserved` or `reserved_size` unread.
    #[test]
    fn a_reserved_byte_set_is_refused() {
        let read = |options: &zext_e2e_sender_options_t| {
            // SAFETY: a live struct of this build's size.
            unsafe { sender_options(options) }.map_or_else(|code| code, |_| Z_OK)
        };
        let defaults = zext_e2e_sender_options_t::default();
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
