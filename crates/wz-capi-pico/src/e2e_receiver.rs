// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_e2e_receiver_*`: the RECEIVING judge of end-to-end protected frames, from C. Every frame
//! the program hands over is judged in the state the receiver keeps for each stream, or for each
//! sender, and the verdict is written beside the payload, which is reported whatever it says.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `e2e-receiver` capability implies `unstable-api`. Its sender slots
//! are `e2e-sender-demux`; a build without them refuses sender keying by name
//! (`ZEXT_ERR_UNSUPPORTED`). The judge is [`wz_app_frame::e2e_receiver`]; ownership and threads
//! are as `crate::e2e` describes.

use core::ffi::{c_char, c_void};

use wz_app_frame::e2e_frame::Values;
use wz_app_frame::e2e_profile::Profile;
use wz_app_frame::e2e_receiver::{Keying, Receiver};

use crate::abi::z_owned_string_t;
#[cfg(feature = "e2e-cell-expect")]
use crate::e2e::read_cell;
pub use crate::e2e::zext_e2e_cell_t;
use crate::e2e::{adopt, behind, bytes_arg, clear_refusal, free_held, locked, utf8_arg};
use crate::e2e_verdict::{to_c, zext_e2e_verdict_t};
use crate::ffi::{guard_val, guarded};
use crate::option_defaults::{defaults, preset, write_defaults, Defaults};
use crate::refusal_slot::refuse_document;
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::sized::{Out, SizedOut};

/// How a receiver's streams are chosen.
pub type zext_e2e_keying_t = u8;
/// The caller names the stream of every frame: one per message, or per instance of it.
pub const ZEXT_E2E_KEYING_INDEXED: zext_e2e_keying_t = 0;
/// One stream per sender, slots taken in arrival order by intact frames (`e2e-sender-demux`).
pub const ZEXT_E2E_KEYING_SENDERS_ARRIVAL: zext_e2e_keying_t = 1;
/// One stream per sender, slots bound to the listed senders (`e2e-sender-demux`).
pub const ZEXT_E2E_KEYING_SENDERS_BOUND: zext_e2e_keying_t = 2;

/// An owned receiver: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_e2e_receiver_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned receiver: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_e2e_receiver_t {
    pub(crate) handle: *mut c_void,
}

/// A moved receiver (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_e2e_receiver_t {
    pub(crate) _this: zext_owned_e2e_receiver_t,
}

/// How a receiver is made.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_e2e_receiver_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The largest gap, in place of the profile's own and at most its ceiling; 0 for the
    /// profile's.
    pub max_gap: u64,
    /// The senders the slots are bound to, for `ZEXT_E2E_KEYING_SENDERS_BOUND`; BORROWED for the
    /// call.
    pub senders: *const u64,
    /// How many `senders` there are.
    pub senders_len: usize,
    /// How many streams (indexed keying) or sender slots (sender keying), at least 1. The storage
    /// is allocated once, here.
    pub streams: usize,
    /// A `ZEXT_E2E_KEYING_*` value.
    pub keying: zext_e2e_keying_t,
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 1],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_e2e_receiver_options_t, max_gap) == 8);
    assert!(offset_of!(zext_e2e_receiver_options_t, senders) == 16);
    assert!(offset_of!(zext_e2e_receiver_options_t, senders_len) == 16 + W);
    assert!(offset_of!(zext_e2e_receiver_options_t, streams) == 16 + 2 * W);
    assert!(offset_of!(zext_e2e_receiver_options_t, keying) == 16 + 3 * W);
    assert!(offset_of!(zext_e2e_receiver_options_t, reserved) == 17 + 3 * W);
    assert!(size_of::<zext_e2e_receiver_options_t>() == 16 + 4 * W);
};

impl Default for zext_e2e_receiver_options_t {
    fn default() -> Self {
        Self {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            reserved: [0; core::mem::size_of::<usize>() - 1],
            struct_size: core::mem::size_of::<Self>(),
            max_gap: 0,
            senders: core::ptr::null(),
            senders_len: 0,
            streams: 1,
            keying: ZEXT_E2E_KEYING_INDEXED,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct, which the door
// refuses or reads as it reads a program's.
unsafe impl crate::sized_in::SizedIn for zext_e2e_receiver_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What a receiver judged in no slot, by reason, written into a struct the program sized
/// (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_e2e_receiver_counts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// Frames of a sender a bound list does not name.
    pub not_listed: u64,
    /// Frames of a sender for whom every slot was taken.
    pub full: u64,
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_e2e_receiver_counts_t, not_listed) == 8);
    assert!(offset_of!(zext_e2e_receiver_counts_t, full) == 16);
    assert!(size_of::<zext_e2e_receiver_counts_t>() == 24);
};

impl Default for zext_e2e_receiver_counts_t {
    /// Nothing counted, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            not_listed: 0,
            full: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_e2e_receiver_counts_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The most sender slots a receiver keeps: what the process's runtime lends one under the build's
/// `E2E_SENDER_SLOTS`, read as the receiver is made, after which the process's limits are taken.
#[cfg(feature = "e2e-sender-demux")]
pub(crate) fn slot_limit() -> Result<usize, ZResult> {
    crate::door_reads::runtime_facts().map(|facts| facts.e2e_sender_slots)
}

/// The most sender slots a receiver keeps: none, in a build without `e2e-sender-demux`, whose
/// receiver judges one stream and reads nothing of the runtime.
#[cfg(not(feature = "e2e-sender-demux"))]
pub(crate) fn slot_limit() -> Result<usize, ZResult> {
    Ok(0)
}

/// The handle word of a loaned receiver.
fn word(this_: *const zext_loaned_e2e_receiver_t) -> *const *mut c_void {
    this_.cast::<*mut c_void>()
}

/// Box a made receiver behind the caller's handle word ([`adopt`]).
pub(crate) fn adopt_receiver(this_: &mut zext_owned_e2e_receiver_t, receiver: Receiver) -> ZResult {
    adopt(&mut this_.handle, receiver)
}

/// Take the receiver a moved handle holds and leave its gravestone, for a door that keeps the
/// receiver it is handed; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `receiver` is null or a moved receiver of this library.
#[cfg(any(feature = "replay-cache", feature = "transfer-receiver"))]
pub(crate) unsafe fn take_boxed_receiver(
    receiver: *mut zext_moved_e2e_receiver_t,
) -> Option<alloc::boxed::Box<crate::e2e::ThreadsMutex<Receiver>>> {
    if receiver.is_null() {
        return None;
    }
    let raw = core::mem::replace(&mut (*receiver)._this.handle, core::ptr::null_mut());
    if raw.is_null() {
        return None;
    }
    Some(alloc::boxed::Box::from_raw(raw.cast()))
}

/// [`take_boxed_receiver`]'s, as a value.
///
/// # Safety
/// As [`take_boxed_receiver`]'s.
#[cfg(feature = "transfer-receiver")]
pub(crate) unsafe fn take_receiver(receiver: *mut zext_moved_e2e_receiver_t) -> Option<Receiver> {
    take_boxed_receiver(receiver).map(|held| crate::e2e::unlocked(*held))
}

/// The sender keying the options state; `ZEXT_ERR_UNSUPPORTED` in a build without the
/// receiver's sender slots, `_Z_ERR_SYSTEM_OUT_OF_MEMORY` where the heap has no room for the list.
///
/// # Safety
/// `options.senders` is null or readable for `options.senders_len` values.
#[cfg(feature = "e2e-sender-demux")]
unsafe fn sender_keying(options: &zext_e2e_receiver_options_t) -> Result<Keying, ZResult> {
    let bound = if options.keying == ZEXT_E2E_KEYING_SENDERS_BOUND {
        if options.senders.is_null() && options.senders_len != 0 {
            return Err(Z_EINVAL);
        }
        let list: &[u64] = if options.senders_len == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(options.senders, options.senders_len)
        };
        let mut bound = wz_session_core::bounded::heap_rows(list.len())
            .map_err(|_| crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        bound.extend_from_slice(list);
        Some(bound)
    } else {
        None
    };
    Ok(Keying::Senders {
        slots: options.streams,
        bound,
    })
}

#[cfg(not(feature = "e2e-sender-demux"))]
unsafe fn sender_keying(_options: &zext_e2e_receiver_options_t) -> Result<Keying, ZResult> {
    Err(crate::result::ZEXT_ERR_UNSUPPORTED)
}

/// The defaults [`zext_e2e_receiver_options_default`] writes.
const RECEIVER_DEFAULTS: Defaults = defaults!(sized zext_e2e_receiver_options_t, &[
    preset!(zext_e2e_receiver_options_t, streams: usize = 1),
    preset!(zext_e2e_receiver_options_t, keying: zext_e2e_keying_t = ZEXT_E2E_KEYING_INDEXED),
]);

/// Fill in the default receiver options: one stream named by the caller, the profile's gap.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_options_default(
    this_: *mut zext_e2e_receiver_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), RECEIVER_DEFAULTS) };
}

/// A receiver of the frames the profile `profile_json` describes, made as `options` says (null:
/// the defaults). `expected_json` gives the identifier field the profile's `judge.ident` names, in
/// the values shape a sender's values text has (other fields it states are not read, so both ends
/// may be handed one text); it may be null when the profile judges no identifier.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// gravestone on success and, on `_Z_ERR_CONFIG_INVALID_VALUE`, the reason, beginning `profile`,
/// `expected` or naming the option refused.
///
/// Returns `Z_ERR_NULL` for a null `this_` or `profile_json`; `Z_EINVAL` for text that is not
/// UTF-8, a keying this library does not know, or a null `senders` with a length;
/// `ZEXT_ERR_UNSUPPORTED` for a reserved byte of `options` set, and for sender keying in a build
/// without `e2e-sender-demux`;
/// `_Z_ERR_CONFIG_INVALID_VALUE` for a profile, expected values or option that is refused (no
/// stream, a gap above the profile's ceiling, sender keying under a profile whose cell names no
/// sender, more slots than `E2E_SENDER_SLOTS`, a bound list that does not fit);
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, no reason told, when the heap has no room for the receiver; `Z_OK`
/// otherwise.
///
/// # Safety
/// `this_` is writable; `profile_json` and `expected_json` are null or NUL-terminated C strings;
/// `options` is null or valid, its `senders` readable for `senders_len` values; `refusal` is null
/// or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_new(
    this_: *mut zext_owned_e2e_receiver_t,
    profile_json: *const c_char,
    expected_json: *const c_char,
    options: *const zext_e2e_receiver_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        if profile_json.is_null() {
            return Z_ERR_NULL;
        }
        let Some(profile) = utf8_arg(profile_json) else {
            return Z_EINVAL;
        };
        let expected = if expected_json.is_null() {
            None
        } else {
            let Some(text) = utf8_arg(expected_json) else {
                return Z_EINVAL;
            };
            Some(text)
        };
        let read = if options.is_null() {
            Ok(Default::default())
        } else {
            crate::sized_in::read_in(options)
        };
        let options = match read {
            Ok(options) => options,
            Err(code) => return code,
        };
        if options
            .reserved_size
            .iter()
            .chain(&options.reserved)
            .any(|byte| *byte != 0)
        {
            return crate::result::ZEXT_ERR_UNSUPPORTED;
        }
        let keying = match options.keying {
            ZEXT_E2E_KEYING_INDEXED => Keying::Indexed {
                streams: options.streams,
            },
            ZEXT_E2E_KEYING_SENDERS_ARRIVAL | ZEXT_E2E_KEYING_SENDERS_BOUND => {
                match sender_keying(&options) {
                    Ok(keying) => keying,
                    Err(code) => return code,
                }
            }
            _ => return Z_EINVAL,
        };
        let profile = match Profile::parse(profile) {
            Ok(p) => p,
            Err(e) => return refuse_document(refusal, "profile: ", &e, e.is_no_room()),
        };
        let expected = match expected.map(Values::parse).transpose() {
            Ok(v) => v.unwrap_or_default(),
            Err(e) => return refuse_document(refusal, "expected: ", &e, e.is_no_room()),
        };
        let max_gap = (options.max_gap != 0).then_some(options.max_gap);
        let slots = match slot_limit() {
            Ok(slots) => slots,
            Err(code) => return code,
        };
        match Receiver::new(profile, &expected, keying, max_gap, slots) {
            Ok(receiver) => adopt_receiver(&mut *this_, receiver),
            Err(why) => refuse_document(refusal, "", &why, why.is_no_room()),
        }
    })
}

/// Judge `frame`, received at `now_ms` on `stream`, and write the verdict to `out`. Under sender
/// keying the receiver chooses the stream, and `stream` must be 0.
///
/// Returns `Z_OK` with the verdict, whatever it says; `Z_EINVAL` for a stream the receiver does
/// not have (the verdict is zeroed and nothing moved), and for a `struct_size` short of the struct,
/// nothing written then; `Z_ERR_NULL` for a null receiver or `out`, the gravestone, or a null
/// frame with a length.
///
/// # Safety
/// `this_` is null or a loaned receiver; `frame` is readable for `len` bytes; `out` is null or
/// a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_judge(
    this_: *const zext_loaned_e2e_receiver_t,
    stream: usize,
    frame: *const u8,
    len: usize,
    now_ms: u64,
    out: *mut zext_e2e_verdict_t,
) -> ZResult {
    guarded(|| judge_door(this_, stream, None, frame, len, now_ms, out))
}

/// [`zext_e2e_receiver_judge`] of a frame of which `cell` states the parts of the profile's
/// message cell expected, each in place of the receiver's expected value for this frame alone: a
/// program whose check of each frame is told the kind, the result or the peer it waits for, on
/// one stream for every answer. A stated part replaces its bits in the field of the profile's
/// `judge.expect` that judges it; the identifier, the length and every other listed field or part
/// are judged as the receiver was made, and nothing of the receiver's expected values changes.
///
/// Returns what `zext_e2e_receiver_judge` returns, and also `Z_ERR_NULL` for a null `cell`;
/// `Z_EINVAL` for a `struct_size` of `cell` short of its struct, and for a stated part the
/// receiver cannot expect (one the profile's cell does not name, one derived from the node's
/// address, one no field of `judge.expect` judges, a value that does not fit its part), the
/// verdict zeroed and nothing moved; `ZEXT_ERR_UNSUPPORTED` for a reserved byte of `cell` set.
///
/// The door is `e2e-cell-expect`'s, wz's own.
///
/// # Safety
/// As [`zext_e2e_receiver_judge`]; `cell` is null or a struct of `struct_size` readable bytes.
#[cfg(feature = "e2e-cell-expect")]
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_judge_cell(
    this_: *const zext_loaned_e2e_receiver_t,
    stream: usize,
    cell: *const zext_e2e_cell_t,
    frame: *const u8,
    len: usize,
    now_ms: u64,
    out: *mut zext_e2e_verdict_t,
) -> ZResult {
    guarded(|| judge_door(this_, stream, Some(cell), frame, len, now_ms, out))
}

/// The one body of the judging doors: `cell` is `None` for the door that states no expected
/// part, and the program's pointer for the one that does (`e2e-cell-expect`).
///
/// # Safety
/// As `zext_e2e_receiver_judge_cell`.
// Out of line where two doors share it, so each holds no copy of it.
#[cfg_attr(feature = "e2e-cell-expect", inline(never))]
unsafe fn judge_door(
    this_: *const zext_loaned_e2e_receiver_t,
    stream: usize,
    cell: Option<*const zext_e2e_cell_t>,
    frame: *const u8,
    len: usize,
    now_ms: u64,
    out: *mut zext_e2e_verdict_t,
) -> ZResult {
    let out = match Out::of(out) {
        Ok(out) => out,
        Err(code) => return code,
    };
    out.put(&zext_e2e_verdict_t::default());
    let Some(receiver) = behind::<Receiver>(word(this_)) else {
        return Z_ERR_NULL;
    };
    if frame.is_null() && len != 0 {
        return Z_ERR_NULL;
    }
    let frame = bytes_arg(frame, len);
    #[cfg(feature = "e2e-cell-expect")]
    let judged = match read_cell(cell) {
        Ok(expected) => locked(receiver).receive_expecting(stream, &expected, frame, now_ms),
        Err(code) => return code,
    };
    #[cfg(not(feature = "e2e-cell-expect"))]
    let judged = match cell {
        None => locked(receiver).receive(stream, frame, now_ms),
        // No door of a build without the feature states a part.
        Some(_) => return Z_EINVAL,
    };
    match judged {
        Ok(verdict) => {
            out.put(&to_c(&verdict));
            Z_OK
        }
        Err(_) => Z_EINVAL,
    }
}

/// The verdict on a cycle in which `stream` received no frame, at `now_ms`, written to `out`:
/// `ZEXT_E2E_NO_NEW_DATA`, with the stream's timeout and silence at that instant. It moves nothing.
/// Under sender keying `stream` is a slot.
///
/// Returns `Z_OK` with the verdict; `Z_EINVAL` for a stream the receiver does not have (the
/// verdict is zeroed), and for a `struct_size` short of the struct, nothing written then;
/// `Z_ERR_NULL` for a null receiver or `out`, or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned receiver; `out` is null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_judge_no_data(
    this_: *const zext_loaned_e2e_receiver_t,
    stream: usize,
    now_ms: u64,
    out: *mut zext_e2e_verdict_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(&zext_e2e_verdict_t::default());
        let Some(receiver) = behind::<Receiver>(word(this_)) else {
            return Z_ERR_NULL;
        };
        match locked(receiver).no_data(stream, now_ms) {
            Ok(verdict) => {
                out.put(&to_c(&verdict));
                Z_OK
            }
            Err(_) => Z_EINVAL,
        }
    })
}

/// Hold `counter` as the last counter `stream` accepted, so its next intact frame is judged as a
/// step from it rather than becoming the baseline unjudged: a stream that starts from a known
/// counter. It replaces what the stream held and moves no instant. Under sender keying `stream` is
/// a slot, whichever sender holds it or takes it later.
///
/// Returns `Z_OK`; `Z_EINVAL` for a stream the receiver does not have or a counter the profile's
/// counter field cannot hold, nothing changed then; `Z_ERR_NULL` for a null receiver or the
/// gravestone.
///
/// # Safety
/// `this_` is null or a loaned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_preset_counter(
    this_: *const zext_loaned_e2e_receiver_t,
    stream: usize,
    counter: u64,
) -> ZResult {
    guarded(|| {
        let Some(receiver) = behind::<Receiver>(word(this_)) else {
            return Z_ERR_NULL;
        };
        match locked(receiver).preset_counter(stream, counter) {
            Ok(()) => Z_OK,
            Err(_) => Z_EINVAL,
        }
    })
}

/// How many frames were judged in no slot, written to `out`: of a sender a bound list does not
/// name, and of a sender for whom every slot was taken. `Z_ERR_NULL` for a null receiver, the
/// gravestone or a null `out`; `Z_EINVAL` for a `struct_size` short of the struct, nothing
/// written then.
///
/// # Safety
/// `this_` is null or a loaned receiver; `out` is null or a struct of `struct_size` writable
/// bytes.
#[cfg(feature = "e2e-sender-demux")]
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_get_counts(
    this_: *const zext_loaned_e2e_receiver_t,
    out: *mut zext_e2e_receiver_counts_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(receiver) = behind::<Receiver>(word(this_)) else {
            return Z_ERR_NULL;
        };
        let counts = locked(receiver).counts();
        out.put(&zext_e2e_receiver_counts_t {
            not_listed: counts.not_listed,
            full: counts.full,
            ..zext_e2e_receiver_counts_t::default()
        });
        Z_OK
    })
}

/// The sender identity a slot holds. Returns `false`, and writes nothing, for a free slot, a slot
/// the receiver does not have, a receiver keyed by index, or a null argument.
///
/// # Safety
/// `this_` is null or a loaned receiver; `out` is null or writable.
#[cfg(feature = "e2e-sender-demux")]
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_get_slot_sender(
    this_: *const zext_loaned_e2e_receiver_t,
    slot: usize,
    out: *mut u64,
) -> bool {
    guard_val(|| {
        if out.is_null() {
            return false;
        }
        let Some(receiver) = behind::<Receiver>(word(this_)) else {
            return false;
        };
        let Some(sender) = locked(receiver).slot_sender(slot) else {
            return false;
        };
        *out = sender;
        true
    })
}

/// Borrow a receiver. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_loan(
    this_: *const zext_owned_e2e_receiver_t,
) -> *const zext_loaned_e2e_receiver_t {
    this_.cast::<zext_loaned_e2e_receiver_t>()
}

/// The moved form of a receiver, for `zext_e2e_receiver_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_move(
    this_: *mut zext_owned_e2e_receiver_t,
) -> *mut zext_moved_e2e_receiver_t {
    this_.cast::<zext_moved_e2e_receiver_t>()
}

/// Release a receiver and leave the gravestone. A second drop, and a drop of the gravestone, do
/// nothing.
///
/// # Safety
/// `this_` is null or a moved receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_drop(this_: *mut zext_moved_e2e_receiver_t) {
    crate::abi::owned_row!(drop zext_owned_e2e_receiver_t, zext_e2e_receiver_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_e2e_receiver_t>::facts());
}

/// Let go of the receiver a live handle holds.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_receiver(handle: *mut c_void) {
    free_held::<Receiver>(handle);
}

crate::abi::impl_type_facts!(
    zext_owned_e2e_receiver_t,
    Some(free_receiver as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_e2e_receiver_null(this_: *mut zext_owned_e2e_receiver_t) {
    crate::abi::owned_row!(null zext_owned_e2e_receiver_t, zext_internal_e2e_receiver_null);
    if !this_.is_null() {
        (*this_).handle = core::ptr::null_mut();
    }
}

/// Whether the slot holds a receiver.
///
/// # Safety
/// `this_` is null or an owned receiver.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_e2e_receiver_check(
    this_: *const zext_owned_e2e_receiver_t,
) -> bool {
    crate::abi::owned_row!(check zext_owned_e2e_receiver_t, zext_internal_e2e_receiver_check);
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

#[cfg(test)]
mod tests {
    use crate::result::Z_ERR_CONFIG_INVALID_VALUE;

    /// The options are sized by the program: the default door writes no further than the program's
    /// `struct_size` and keeps it, and the doors' reading takes this build's struct, a struct of the
    /// base in a buffer exactly that long and a longer one with its tail zero, and refuses one
    /// short of the base, and a longer one with a byte set past this build's. Turned red by a
    /// default that writes the whole struct whatever its size, or a door that reads it whole.
    #[test]
    fn the_options_are_read_and_defaulted_no_further_than_their_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            RECEIVER_DEFAULTS,
            &zext_e2e_receiver_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_e2e_receiver_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(&zext_e2e_receiver_options_t::default(), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK)
        });
    }
    use super::*;

    /// Every reserved byte this target has is refused set, before the profile is read: a profile
    /// that is no profile answers its own refusal with the reserved bytes zero. Turned red by a
    /// door that leaves `reserved` or `reserved_size` unread.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_reserved_byte_set_is_refused() {
        let make = |options: &zext_e2e_receiver_options_t| {
            let mut receiver = zext_owned_e2e_receiver_t {
                handle: core::ptr::null_mut(),
            };
            // SAFETY: each pointer is a live local or a NUL-terminated literal; no refusal text.
            unsafe {
                zext_e2e_receiver_new(
                    &mut receiver,
                    c"not a profile".as_ptr(),
                    core::ptr::null(),
                    options,
                    core::ptr::null_mut(),
                )
            }
        };
        let defaults = zext_e2e_receiver_options_t::default();
        assert_eq!(make(&defaults), Z_ERR_CONFIG_INVALID_VALUE);
        for at in 0..defaults.reserved_size.len() + defaults.reserved.len() {
            let mut set = defaults;
            if let Some(byte) = set.reserved_size.get_mut(at) {
                *byte = 1;
            } else {
                set.reserved[at - defaults.reserved_size.len()] = 1;
            }
            assert_eq!(make(&set), crate::result::ZEXT_ERR_UNSUPPORTED, "byte {at}");
        }
    }

    /// A verdict is refused, untouched, to a struct a byte short of its own, before the receiver
    /// is read. Turned red by a write before the size is read.
    #[test]
    fn a_verdict_short_of_its_struct_is_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_e2e_verdict_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no receiver or frame is named.
                unsafe {
                    zext_e2e_receiver_judge(core::ptr::null(), 0, core::ptr::null(), 0, 0, out)
                }
            },
            Z_EINVAL,
        );
    }

    /// The counts are refused, untouched, to a struct a byte short of their own, before the
    /// receiver is read. Turned red by a write before the size is read.
    #[cfg(feature = "e2e-sender-demux")]
    #[test]
    fn counts_short_of_their_struct_are_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_e2e_receiver_counts_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no receiver is named.
                unsafe { zext_e2e_receiver_get_counts(core::ptr::null(), out) }
            },
            Z_EINVAL,
        );
    }
}
