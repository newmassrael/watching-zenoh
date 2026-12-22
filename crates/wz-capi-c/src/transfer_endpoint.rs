// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_capi_c_transfer_endpoint_*`: the endpoint of a transfer protocol, the node that sends and
//! receives messages larger than a sample as a protocol the program describes says. A wz-own door
//! zenoh-c has no counterpart of, behind `transfer-endpoint`, off by default.
//!
//! The doors are the pico ABI's `zext_transfer_endpoint_*` under this library's names and result
//! codes: the body of every door, the structs it reads and writes and the numbers it takes are the
//! pico ABI's file (`body`), which this module takes in by `#[path]`, so the two libraries cannot
//! differ in what an endpoint does. What is this module's own is the names, the codes (`codes`),
//! and the ownership of the handle by this library's rule (`crate::abi`). An endpoint of this
//! library is bound to no session: the program carries its samples and keeps its time.

use std::ffi::{c_char, c_void};

use crate::abi::{check_owned, retire, z_owned_string_t, Handle};
use crate::ffi::guarded;
use crate::handle_word::{adopt_in, behind, bytes_arg, free_held, locked, utf8_arg};
use crate::option_defaults::write_defaults;
use crate::result::ZResult;
use crate::sized::{read_in, Out, SizedIn, SizedOut};
use crate::string::{clear_refusal, write_refusal};
use crate::zid::z_id_t;

#[path = "../../wz-capi-pico/src/transfer_endpoint/body.rs"]
mod body;

use body::*;

/// The codes of this ABI the body answers with.
mod codes {
    use crate::result::{
        WZ_CAPI_C_E_FULL, WZ_CAPI_C_E_NOT_FOUND, WZ_CAPI_C_E_UNSUPPORTED, Z_EDESERIALIZE, Z_EINVAL,
        Z_ENULL, Z_EPARSE, Z_OK,
    };

    pub(super) use crate::result::ZResult;

    pub(super) const OK: ZResult = Z_OK;
    /// A null argument, or the gravestone.
    pub(super) const NULL: ZResult = Z_ENULL;
    /// An argument the door does not take.
    pub(super) const INVALID: ZResult = Z_EINVAL;
    /// Nothing of what the door names is there.
    pub(super) const NOT_FOUND: ZResult = WZ_CAPI_C_E_NOT_FOUND;
    /// A protocol, or options, no endpoint is made of; the refusal says why. A protocol is a
    /// document the program hands over, refused as a segment sender's profile is.
    pub(super) const REFUSED: ZResult = Z_EPARSE;
    /// A reserved byte set.
    pub(super) const UNSUPPORTED: ZResult = WZ_CAPI_C_E_UNSUPPORTED;
    /// No room for another message or receiver.
    pub(super) const FULL: ZResult = WZ_CAPI_C_E_FULL;
    /// A payload that is no message of its channel.
    pub(super) const WIRE: ZResult = Z_EDESERIALIZE;
}

/// An endpoint of this library is bound to no session.
type Bound = ();

/// `zext_transfer_class_t` under this library's name.
pub type wz_capi_c_transfer_class_t = zext_transfer_class_t;
/// `zext_transfer_to_t` under this library's name.
pub type wz_capi_c_transfer_to_t = zext_transfer_to_t;
/// `zext_transfer_put_outcome_t` under this library's name.
pub type wz_capi_c_transfer_put_outcome_t = zext_transfer_put_outcome_t;
/// `zext_transfer_event_kind_t` under this library's name.
pub type wz_capi_c_transfer_event_kind_t = zext_transfer_event_kind_t;
/// `zext_transfer_end_t` under this library's name.
pub type wz_capi_c_transfer_end_t = zext_transfer_end_t;
/// `zext_transfer_answer_t` under this library's name.
pub type wz_capi_c_transfer_answer_t = zext_transfer_answer_t;
/// `zext_transfer_failure_t` under this library's name.
pub type wz_capi_c_transfer_failure_t = zext_transfer_failure_t;
/// `zext_transfer_abort_reason_t` under this library's name.
pub type wz_capi_c_transfer_abort_reason_t = zext_transfer_abort_reason_t;
/// `zext_transfer_has_t` under this library's name.
pub type wz_capi_c_transfer_has_t = zext_transfer_has_t;
/// `zext_transfer_endpoint_shape_t` under this library's name.
pub type wz_capi_c_transfer_endpoint_shape_t = zext_transfer_endpoint_shape_t;
/// `zext_transfer_endpoint_options_t` under this library's name.
pub type wz_capi_c_transfer_endpoint_options_t = zext_transfer_endpoint_options_t;
/// `zext_transfer_recipient_t` under this library's name.
pub type wz_capi_c_transfer_recipient_t = zext_transfer_recipient_t;
/// `zext_transfer_put_t` under this library's name.
pub type wz_capi_c_transfer_put_t = zext_transfer_put_t;
/// `zext_transfer_endpoint_event_t` under this library's name.
pub type wz_capi_c_transfer_endpoint_event_t = zext_transfer_endpoint_event_t;

/// An owned endpoint: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct wz_capi_c_owned_transfer_endpoint_t {
    pub(crate) handle: Handle,
}

/// A loaned endpoint: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct wz_capi_c_loaned_transfer_endpoint_t {
    pub(crate) handle: Handle,
}

/// A moved endpoint.
#[repr(C)]
pub struct wz_capi_c_moved_transfer_endpoint_t {
    pub(crate) _this: wz_capi_c_owned_transfer_endpoint_t,
}

crate::abi::owned_type!(handle wz_capi_c_owned_transfer_endpoint_t, wz_capi_c_moved_transfer_endpoint_t);

impl wz_capi_c_owned_transfer_endpoint_t {
    fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
        }
    }
}

/// The handle word of a loaned endpoint.
fn word(this_: *const wz_capi_c_loaned_transfer_endpoint_t) -> *const *mut c_void {
    this_.cast::<*mut c_void>()
}

/// The bytes of storage an endpoint of `shape` takes, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_storage_size`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `shape` is null or a struct of `struct_size` readable bytes; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_storage_size(
    shape: *const wz_capi_c_transfer_endpoint_shape_t,
    out: *mut usize,
) -> ZResult {
    body::storage_size(shape, out)
}

/// Fill in the default endpoint options, the pico ABI's `zext_transfer_endpoint_options_default`.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_options_default(
    this_: *mut wz_capi_c_transfer_endpoint_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), &ENDPOINT_DEFAULTS) };
}

/// An endpoint of the transfer protocol `protocol_json` describes, holding as much at once as
/// `shape` says, the messages it receives in the `len` bytes at `storage`, made as `options` says
/// (null: the defaults); `refusal` (may be null) holds the reason of a `Z_EPARSE`.
///
/// The pico ABI's `zext_transfer_endpoint_new_in`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or writable; `storage` is null or writable for `len` bytes, left to the
/// endpoint until it is dropped; `shape` and `options` are null or structs of their `struct_size`;
/// `protocol_json` is null or a NUL-terminated C string; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_new_in(
    this_: *mut wz_capi_c_owned_transfer_endpoint_t,
    storage: *mut u8,
    len: usize,
    shape: *const wz_capi_c_transfer_endpoint_shape_t,
    protocol_json: *const c_char,
    options: *const wz_capi_c_transfer_endpoint_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    body::new_in(
        this_.cast(),
        storage,
        len,
        shape,
        protocol_json,
        options,
        refusal,
    )
}

/// The place of the channel called `name` in the protocol's list, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_find_channel`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `name` is null or a NUL-terminated C string; `out` is
/// null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_find_channel(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    name: *const c_char,
    out: *mut usize,
) -> ZResult {
    body::find_channel(word(this_), name, out)
}

/// Hand the endpoint, at `now_ms`, the sample received on the key of the channel at `channel`.
///
/// The pico ABI's `zext_transfer_endpoint_receive`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `payload` is readable for `len` bytes; `from` is null or
/// a node id.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_receive(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    channel: usize,
    payload: *const u8,
    len: usize,
    from: *const z_id_t,
    now_ms: u64,
) -> ZResult {
    body::receive(word(this_), channel, payload, len, from, now_ms)
}

/// Send the `len` bytes at `message`, the message the protocol knows by `target`, to the `count`
/// receivers at `recipients`.
///
/// The pico ABI's `zext_transfer_endpoint_send`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `message` is readable for `len` bytes and left as it is
/// until the message is over; `recipients` is readable for `count` of them; `out_message` and
/// `refusal` are null or writable.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_send(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    message: *const u8,
    len: usize,
    target: u64,
    recipients: *const wz_capi_c_transfer_recipient_t,
    count: usize,
    out_message: *mut u32,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    let to = (recipients, count);
    body::send_message(
        word(this_),
        (message, len),
        target,
        None,
        to,
        out_message,
        refusal,
    )
}

/// Send a message as `wz_capi_c_transfer_endpoint_send` does, with the key the protocol's
/// messages state.
///
/// The pico ABI's `zext_transfer_endpoint_send_keyed`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// As `wz_capi_c_transfer_endpoint_send`'s.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_send_keyed(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    message: *const u8,
    len: usize,
    target: u64,
    key: u64,
    recipients: *const wz_capi_c_transfer_recipient_t,
    count: usize,
    out_message: *mut u32,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    let to = (recipients, count);
    body::send_message(
        word(this_),
        (message, len),
        target,
        Some(key),
        to,
        out_message,
        refusal,
    )
}

/// No link reaches the node `node` names any more, at `now_ms`.
///
/// The pico ABI's `zext_transfer_endpoint_node_gone`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `node` is null or a node id.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_node_gone(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    node: *const z_id_t,
    now_ms: u64,
) -> ZResult {
    body::node_gone(word(this_), node, now_ms)
}

/// Give up the message sent that `message` names.
///
/// The pico ABI's `zext_transfer_endpoint_cancel`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_cancel(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    message: u32,
    reason: u64,
) -> ZResult {
    body::cancel(word(this_), message, reason)
}

/// Give up, at `now_ms`, the message being received in the transfer `id` of the sender
/// `sender` names.
///
/// The pico ABI's `zext_transfer_endpoint_cancel_received`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `sender` is null or readable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_cancel_received(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    id: u64,
    sender: *const u64,
    reason: u64,
    now_ms: u64,
) -> ZResult {
    body::cancel_received(word(this_), id, sender, reason, now_ms)
}

/// Let what waited for `now_ms` happen.
///
/// The pico ABI's `zext_transfer_endpoint_poll`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_poll(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    now_ms: u64,
) -> ZResult {
    body::poll(word(this_), now_ms)
}

/// When the endpoint next has something to do, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_get_next_due`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_get_next_due(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    out: *mut u64,
) -> ZResult {
    body::get_next_due(word(this_), out)
}

/// The sample the endpoint owes next, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_next_put`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_next_put(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    out: *mut wz_capi_c_transfer_put_t,
) -> ZResult {
    body::next_put(word(this_), out)
}

/// Say, at `now_ms`, what came of the sample `wz_capi_c_transfer_endpoint_next_put` last wrote.
///
/// The pico ABI's `zext_transfer_endpoint_settle`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_settle(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    outcome: wz_capi_c_transfer_put_outcome_t,
    now_ms: u64,
) -> ZResult {
    body::settle(word(this_), outcome, now_ms)
}

/// What came of a message since the last event, written to `out`.
///
/// The pico ABI's `zext_transfer_endpoint_next_event`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_next_event(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    out: *mut wz_capi_c_transfer_endpoint_event_t,
) -> ZResult {
    body::next_event(word(this_), out)
}

/// The program's word, at `now_ms`, on the transfer offered that holds `place`.
///
/// The pico ABI's `zext_transfer_endpoint_admit`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_admit(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    place: u32,
    answer: wz_capi_c_transfer_answer_t,
    room: u64,
    now_ms: u64,
) -> ZResult {
    body::admit(word(this_), place, answer, room, now_ms)
}

/// The program's word, at `now_ms`, on the message received whole in `place`.
///
/// The pico ABI's `zext_transfer_endpoint_judge`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_judge(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    place: u32,
    reason: wz_capi_c_transfer_abort_reason_t,
    now_ms: u64,
) -> ZResult {
    body::judge(word(this_), place, reason, now_ms)
}

/// Give back, at `now_ms`, the message received whole in `place`.
///
/// The pico ABI's `zext_transfer_endpoint_give_back`; its cases and codes are in `wz_capi_c.h`.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_give_back(
    this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    place: u32,
    now_ms: u64,
) -> ZResult {
    body::give_back(word(this_), place, now_ms)
}

/// Borrow an endpoint. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_loan(
    this_: *const wz_capi_c_owned_transfer_endpoint_t,
) -> *const wz_capi_c_loaned_transfer_endpoint_t {
    this_.cast::<wz_capi_c_loaned_transfer_endpoint_t>()
}

/// The moved form of an endpoint, for `wz_capi_c_transfer_endpoint_drop`: a cast, which nulls
/// nothing.
///
/// # Safety
/// `this_` is null or an owned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_move(
    this_: *mut wz_capi_c_owned_transfer_endpoint_t,
) -> *mut wz_capi_c_moved_transfer_endpoint_t {
    this_.cast::<wz_capi_c_moved_transfer_endpoint_t>()
}

/// Release an endpoint and leave the gravestone: the storage and every message sent are the
/// program's again once this returns. A second drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_transfer_endpoint_drop(
    this_: *mut wz_capi_c_moved_transfer_endpoint_t,
) {
    crate::abi::owned_row!(
        drop wz_capi_c_owned_transfer_endpoint_t,
        wz_capi_c_moved_transfer_endpoint_t,
        wz_capi_c_internal_transfer_endpoint_null,
        wz_capi_c_internal_transfer_endpoint_check,
        wz_capi_c_transfer_endpoint_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is the state `adopt_in` boxed, let go of
        // once, here.
        unsafe { retire(this_, |endpoint| free_held::<State>(endpoint.handle)) };
        codes::OK
    });
}

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_transfer_endpoint_null(
    this_: *mut wz_capi_c_owned_transfer_endpoint_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = wz_capi_c_owned_transfer_endpoint_t::null_value() };
    }
}

/// Whether the slot holds an endpoint.
///
/// # Safety
/// `this_` is null or an owned endpoint.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_transfer_endpoint_check(
    this_: *const wz_capi_c_owned_transfer_endpoint_t,
) -> bool {
    // SAFETY: the caller's contract.
    unsafe { check_owned(this_) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::{
        WZ_CAPI_C_E_NOT_FOUND, WZ_CAPI_C_E_UNSUPPORTED, Z_EINVAL, Z_ENULL, Z_EPARSE, Z_OK,
    };
    use crate::string::{
        z_internal_string_check, z_string_data, z_string_drop, z_string_len, z_string_loan,
    };

    /// Control messages on one key and pieces on another, each piece put to its receiver: the
    /// protocol the pico ABI's tests of the same body move their messages by.
    const PROTOCOL: &str = concat!(
        r#"{"name":"asked","transfer":{"layouts":{"#,
        r#""control":{"record":[{"name":"op","bytes":1},{"name":"id","bytes":2},"#,
        r#"{"name":"by","bytes":2},{"name":"for","bytes":2},{"name":"about","bytes":2},"#,
        r#"{"name":"bytes","bytes":4},{"name":"word","bytes":1},{"name":"ms","bytes":2}]},"#,
        r#""chunk":{"record":[{"name":"id","bytes":2},{"name":"at","bytes":2},"#,
        r#"{"name":"end","bytes":1}]}},"#,
        r#""channels":{"control":{"layout":"control","classes":{"#,
        r#""offer":{"when":{"op":1},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""target":"about","total":"bytes","lease_ms":"ms"}},"#,
        r#""answer":{"when":{"op":2},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""result":"word","retry_ms":"ms"}},"#,
        r#""end":{"when":{"op":3},"roles":{"id":"id","sender":"by","receiver":"for","moved":"bytes"}},"#,
        r#""end_answer":{"when":{"op":4},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""result":"word","moved":"bytes"}},"#,
        r#""abort":{"when":{"op":5},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""reason":"word"}},"#,
        r#""abort_answer":{"when":{"op":6},"roles":{"id":"id","sender":"by","receiver":"for"}}}},"#,
        r#""pieces":{"layout":"chunk","to":"node","classes":{"#,
        r#""piece":{"roles":{"id":"id","index":"at","last":"end"}}}}},"#,
        r#""pieces":{"size":"first","order":"strict"},"id":{"lsb":0,"width":4},"#,
        r#""results":{"accepted":1,"busy":2,"no_room":3,"invalid_size":5},"#,
        r#""reasons":{"broken":7,"lease":8},"#,
        r#""target":{"keys":"targets"},"total_max":1024}}"#,
        "\0"
    );

    /// The number the message is announced by.
    const TARGET: u64 = 5;

    /// The longest message the receiving end takes.
    const PLACE_BYTES: usize = 200;

    /// The node known by `number`.
    fn zid(number: u64) -> z_id_t {
        let mut id = [0; 16];
        id[..8].copy_from_slice(&number.to_le_bytes());
        id[15] = 0x5A;
        z_id_t { id }
    }

    /// The text of a refusal, the slot dropped; empty for the gravestone.
    unsafe fn take_text(slot: &mut z_owned_string_t) -> String {
        if !z_internal_string_check(slot) {
            return String::new();
        }
        let text = z_string_loan(slot);
        let bytes = bytes_arg(z_string_data(text).cast::<u8>(), z_string_len(text));
        let out = String::from_utf8_lossy(bytes).into_owned();
        z_string_drop(core::ptr::from_mut(slot).cast());
        out
    }

    fn shape(messages: usize, places: usize) -> wz_capi_c_transfer_endpoint_shape_t {
        wz_capi_c_transfer_endpoint_shape_t {
            messages,
            receivers: messages,
            places,
            place_bytes: PLACE_BYTES,
            ..wz_capi_c_transfer_endpoint_shape_t::default()
        }
    }

    fn options(me: u64) -> wz_capi_c_transfer_endpoint_options_t {
        wz_capi_c_transfer_endpoint_options_t {
            me,
            piece_bytes: 10,
            continues: 1,
            ..wz_capi_c_transfer_endpoint_options_t::default()
        }
    }

    /// An endpoint made through the door over `storage` of `protocol`, or the code and the
    /// refusal it answered, the slot then the gravestone.
    unsafe fn made(
        storage: &mut [u8],
        shape: &wz_capi_c_transfer_endpoint_shape_t,
        protocol: &str,
        options: &wz_capi_c_transfer_endpoint_options_t,
    ) -> Result<wz_capi_c_owned_transfer_endpoint_t, (ZResult, String)> {
        let mut owned = wz_capi_c_owned_transfer_endpoint_t {
            handle: core::ptr::NonNull::<c_void>::dangling().as_ptr(),
        };
        let mut refusal = crate::string::null_string();
        let code = wz_capi_c_transfer_endpoint_new_in(
            &mut owned,
            storage.as_mut_ptr(),
            storage.len(),
            shape,
            protocol.as_ptr().cast(),
            options,
            &mut refusal,
        );
        let said = take_text(&mut refusal);
        if code == Z_OK {
            assert!(said.is_empty(), "{said}");
            Ok(owned)
        } else {
            assert!(!wz_capi_c_internal_transfer_endpoint_check(&owned));
            Err((code, said))
        }
    }

    /// Hand every sample `from` owes to `to`, each settled as sent; how many there were.
    unsafe fn carry(
        from: *const wz_capi_c_loaned_transfer_endpoint_t,
        from_node: u64,
        to: *const wz_capi_c_loaned_transfer_endpoint_t,
        now: u64,
    ) -> usize {
        let mut carried = 0;
        loop {
            let mut put = wz_capi_c_transfer_put_t::default();
            let code = wz_capi_c_transfer_endpoint_next_put(from, &mut put);
            if code == WZ_CAPI_C_E_NOT_FOUND {
                assert!(put.bytes.is_null() && put.len == 0);
                return carried;
            }
            assert_eq!(code, Z_OK);
            let bytes = core::slice::from_raw_parts(put.bytes, put.len).to_vec();
            let settled = wz_capi_c_transfer_endpoint_settle(from, ZEXT_TRANSFER_PUT_SENT, now);
            assert_eq!(settled, Z_OK);
            let sender = zid(from_node);
            let read = wz_capi_c_transfer_endpoint_receive(
                to,
                put.channel,
                bytes.as_ptr(),
                bytes.len(),
                &sender,
                now,
            );
            assert_eq!(read, Z_OK);
            carried += 1;
        }
    }

    /// Every event `this_` holds, in order.
    unsafe fn events(
        this_: *const wz_capi_c_loaned_transfer_endpoint_t,
    ) -> Vec<wz_capi_c_transfer_endpoint_event_t> {
        let mut told = Vec::new();
        loop {
            let mut event = wz_capi_c_transfer_endpoint_event_t::default();
            let code = wz_capi_c_transfer_endpoint_next_event(this_, &mut event);
            if code == WZ_CAPI_C_E_NOT_FOUND {
                assert_eq!(event.kind, ZEXT_TRANSFER_EVENT_NONE);
                return told;
            }
            assert_eq!(code, Z_OK);
            told.push(event);
        }
    }

    /// A message sent by one endpoint through this library's doors is received whole by another,
    /// given back, and its sender told the receiver has it before the message is over: the
    /// send, receive and settle of the pico ABI's endpoint, under this library's names and codes.
    /// Turned red by a door that reaches another body than the pico ABI's, or a code of the pico
    /// ABI's answered here (`WZ_CAPI_C_E_NOT_FOUND` read as the end of the puts and events).
    #[test]
    fn two_endpoints_move_a_message_through_the_doors() {
        // SAFETY: every pointer is a live local; each endpoint is dropped once, at the end.
        unsafe {
            let mut needed = 0usize;
            let receiving = shape(0, 1);
            assert_eq!(
                wz_capi_c_transfer_endpoint_storage_size(&receiving, &mut needed),
                Z_OK
            );
            assert_eq!(needed, PLACE_BYTES);
            let mut room = vec![0u8; needed];
            let mut low =
                made(&mut [], &shape(1, 0), PROTOCOL, &options(1)).expect("the sender is made");
            let mut high =
                made(&mut room, &receiving, PROTOCOL, &options(2)).expect("the receiver is made");
            let (sender, receiver) = (
                wz_capi_c_transfer_endpoint_loan(&low),
                wz_capi_c_transfer_endpoint_loan(&high),
            );

            let mut channel = usize::MAX;
            let name = c"pieces";
            assert_eq!(
                wz_capi_c_transfer_endpoint_find_channel(sender, name.as_ptr(), &mut channel),
                Z_OK
            );
            assert_eq!(channel, 1);

            let whole: Vec<u8> = (0..45u8).collect();
            let to = [wz_capi_c_transfer_recipient_t {
                number: 2,
                node: zid(2),
            }];
            let mut number = u32::MAX;
            let sent = wz_capi_c_transfer_endpoint_send(
                sender,
                whole.as_ptr(),
                whole.len(),
                TARGET,
                to.as_ptr(),
                to.len(),
                &mut number,
                core::ptr::null_mut(),
            );
            assert_eq!(sent, Z_OK);
            assert_ne!(number, u32::MAX, "the number its events name it by");

            let mut received = Vec::new();
            let mut told = Vec::new();
            for _ in 0..64 {
                let puts = carry(sender, 1, receiver, 0) + carry(receiver, 2, sender, 0);
                for event in events(receiver) {
                    if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                        received.push(
                            core::slice::from_raw_parts(event.whole, event.whole_len).to_vec(),
                        );
                        assert_eq!(
                            wz_capi_c_transfer_endpoint_give_back(receiver, event.place, 0),
                            Z_OK
                        );
                    }
                }
                told.extend(events(sender));
                if puts == 0 {
                    break;
                }
            }
            assert_eq!(received, [whole], "the message is received whole, once");
            let ends: Vec<_> = told
                .iter()
                .filter(|event| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
                .map(|event| (event.message, event.receiver, event.end))
                .collect();
            assert_eq!(ends, [(number, 2, ZEXT_TRANSFER_END_RELEASED)]);
            let last = told.last().expect("the sender is told");
            assert_eq!(
                (last.kind, last.message),
                (ZEXT_TRANSFER_EVENT_OVER, number)
            );

            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut low));
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut high));
            assert!(!wz_capi_c_internal_transfer_endpoint_check(&low));
            assert!(!wz_capi_c_internal_transfer_endpoint_check(&high));
            // A second drop of the gravestone does nothing.
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut low));
        }
    }

    /// Each door refuses in this library's codes: null arguments and the gravestone with
    /// `Z_ENULL`, a protocol no endpoint is made of with `Z_EPARSE` and its reason, a reserved
    /// byte set with `WZ_CAPI_C_E_UNSUPPORTED`, a name or an event not there with
    /// `WZ_CAPI_C_E_NOT_FOUND`, and a shape larger than storage with `Z_EINVAL`. Turned red by a
    /// code of the pico ABI's (`Z_ERR_CONFIG_INVALID_VALUE`, `ZEXT_ERR_NOT_FOUND`) answered here.
    #[test]
    fn the_doors_refuse_in_this_library_s_codes() {
        // SAFETY: every pointer is a live local or null, as each door takes.
        unsafe {
            let mut needed = 0usize;
            assert_eq!(
                wz_capi_c_transfer_endpoint_storage_size(core::ptr::null(), &mut needed),
                Z_ENULL
            );
            let mut room = vec![0u8; PLACE_BYTES];
            let short = made(
                &mut room[..PLACE_BYTES - 1],
                &shape(0, 1),
                PROTOCOL,
                &options(2),
            );
            assert_eq!(short.err().map(|(code, _)| code), Some(Z_EINVAL));

            let refused = made(
                &mut room,
                &shape(0, 1),
                "{\"name\":\"none\"}\0",
                &options(2),
            );
            let (code, said) = refused
                .err()
                .expect("a document that is no protocol is refused");
            assert_eq!(code, Z_EPARSE);
            assert!(said.starts_with("transfer protocol: "), "{said}");

            let mut reserved = options(2);
            reserved.reserved = 1;
            let unsupported = made(&mut room, &shape(0, 1), PROTOCOL, &reserved);
            assert_eq!(
                unsupported.err().map(|(code, _)| code),
                Some(WZ_CAPI_C_E_UNSUPPORTED)
            );

            assert_eq!(
                wz_capi_c_transfer_endpoint_new_in(
                    core::ptr::null_mut(),
                    room.as_mut_ptr(),
                    room.len(),
                    &shape(0, 1),
                    PROTOCOL.as_ptr().cast(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                ),
                Z_ENULL
            );

            let mut owned = made(&mut room, &shape(0, 1), PROTOCOL, &options(2)).expect("made");
            let this_ = wz_capi_c_transfer_endpoint_loan(&owned);
            let mut at = 0usize;
            let name = c"nowhere";
            assert_eq!(
                wz_capi_c_transfer_endpoint_find_channel(this_, name.as_ptr(), &mut at),
                WZ_CAPI_C_E_NOT_FOUND
            );
            assert!(events(this_).is_empty());
            assert_eq!(
                wz_capi_c_transfer_endpoint_give_back(this_, 0, 0),
                WZ_CAPI_C_E_NOT_FOUND
            );
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut owned));

            let gone = wz_capi_c_transfer_endpoint_loan(&owned);
            assert_eq!(wz_capi_c_transfer_endpoint_poll(gone, 0), Z_ENULL);
            assert_eq!(
                wz_capi_c_transfer_endpoint_poll(core::ptr::null(), 0),
                Z_ENULL
            );
            let mut put = wz_capi_c_transfer_put_t::default();
            assert_eq!(
                wz_capi_c_transfer_endpoint_next_put(gone, &mut put),
                Z_ENULL
            );
            assert!(!wz_capi_c_internal_transfer_endpoint_check(
                core::ptr::null()
            ));
        }
    }

    /// The default is written by its own row through the one writer, no further than the
    /// program's `struct_size`, and states what the endpoint's own defaults state. Turned red by a
    /// door that writes another row than the pico ABI's.
    #[test]
    fn the_options_default_to_the_endpoint_s() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            &ENDPOINT_DEFAULTS,
            &wz_capi_c_transfer_endpoint_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { wz_capi_c_transfer_endpoint_options_default(at) },
        );
    }

    /// The numbers the body takes and writes, by the suffix their header names share.
    fn values() -> Vec<(&'static str, u64)> {
        vec![
            ("CLASS_OFFER", u64::from(ZEXT_TRANSFER_CLASS_OFFER)),
            ("CLASS_ANSWER", u64::from(ZEXT_TRANSFER_CLASS_ANSWER)),
            ("CLASS_PIECE", u64::from(ZEXT_TRANSFER_CLASS_PIECE)),
            ("CLASS_END", u64::from(ZEXT_TRANSFER_CLASS_END)),
            (
                "CLASS_END_ANSWER",
                u64::from(ZEXT_TRANSFER_CLASS_END_ANSWER),
            ),
            ("CLASS_ABORT", u64::from(ZEXT_TRANSFER_CLASS_ABORT)),
            (
                "CLASS_ABORT_ANSWER",
                u64::from(ZEXT_TRANSFER_CLASS_ABORT_ANSWER),
            ),
            ("TO_KEY", u64::from(ZEXT_TRANSFER_TO_KEY)),
            ("TO_NODE", u64::from(ZEXT_TRANSFER_TO_NODE)),
            ("PUT_SENT", u64::from(ZEXT_TRANSFER_PUT_SENT)),
            ("PUT_UNREACHABLE", u64::from(ZEXT_TRANSFER_PUT_UNREACHABLE)),
            ("PUT_LATER", u64::from(ZEXT_TRANSFER_PUT_LATER)),
            ("EVENT_NONE", u64::from(ZEXT_TRANSFER_EVENT_NONE)),
            ("EVENT_RECEIVED", u64::from(ZEXT_TRANSFER_EVENT_RECEIVED)),
            ("EVENT_FAILED", u64::from(ZEXT_TRANSFER_EVENT_FAILED)),
            (
                "EVENT_RECEIVER_ENDED",
                u64::from(ZEXT_TRANSFER_EVENT_RECEIVER_ENDED),
            ),
            ("EVENT_OVER", u64::from(ZEXT_TRANSFER_EVENT_OVER)),
            ("EVENT_OFFERED", u64::from(ZEXT_TRANSFER_EVENT_OFFERED)),
            ("END_RELEASED", u64::from(ZEXT_TRANSFER_END_RELEASED)),
            ("END_SENT", u64::from(ZEXT_TRANSFER_END_SENT)),
            ("END_UNCONFIRMED", u64::from(ZEXT_TRANSFER_END_UNCONFIRMED)),
            ("END_REFUSED", u64::from(ZEXT_TRANSFER_END_REFUSED)),
            ("END_UNANSWERED", u64::from(ZEXT_TRANSFER_END_UNANSWERED)),
            ("END_ABORTED", u64::from(ZEXT_TRANSFER_END_ABORTED)),
            ("END_GONE", u64::from(ZEXT_TRANSFER_END_GONE)),
            ("END_CANCELLED", u64::from(ZEXT_TRANSFER_END_CANCELLED)),
            ("END_STALLED", u64::from(ZEXT_TRANSFER_END_STALLED)),
            ("ANSWER_NONE", u64::from(ZEXT_TRANSFER_ANSWER_NONE)),
            ("ANSWER_ACCEPTED", u64::from(ZEXT_TRANSFER_ANSWER_ACCEPTED)),
            ("ANSWER_NO_ROOM", u64::from(ZEXT_TRANSFER_ANSWER_NO_ROOM)),
            ("ANSWER_BUSY", u64::from(ZEXT_TRANSFER_ANSWER_BUSY)),
            (
                "ANSWER_UNSUPPORTED",
                u64::from(ZEXT_TRANSFER_ANSWER_UNSUPPORTED),
            ),
            (
                "ANSWER_INVALID_SIZE",
                u64::from(ZEXT_TRANSFER_ANSWER_INVALID_SIZE),
            ),
            (
                "ANSWER_INVALID_PARAMETER",
                u64::from(ZEXT_TRANSFER_ANSWER_INVALID_PARAMETER),
            ),
            ("ANSWER_NOT_HELD", u64::from(ZEXT_TRANSFER_ANSWER_NOT_HELD)),
            ("FAILURE_BROKEN", u64::from(ZEXT_TRANSFER_FAILURE_BROKEN)),
            (
                "FAILURE_INCOMPLETE",
                u64::from(ZEXT_TRANSFER_FAILURE_INCOMPLETE),
            ),
            ("FAILURE_ABORTED", u64::from(ZEXT_TRANSFER_FAILURE_ABORTED)),
            ("FAILURE_LEASE", u64::from(ZEXT_TRANSFER_FAILURE_LEASE)),
            (
                "FAILURE_CANCELLED",
                u64::from(ZEXT_TRANSFER_FAILURE_CANCELLED),
            ),
            ("FAILURE_VERSION", u64::from(ZEXT_TRANSFER_FAILURE_VERSION)),
            ("FAILURE_GONE", u64::from(ZEXT_TRANSFER_FAILURE_GONE)),
            (
                "FAILURE_REJECTED",
                u64::from(ZEXT_TRANSFER_FAILURE_REJECTED),
            ),
            (
                "ABORT_REASON_NONE",
                u64::from(ZEXT_TRANSFER_ABORT_REASON_NONE),
            ),
            (
                "ABORT_REASON_BROKEN",
                u64::from(ZEXT_TRANSFER_ABORT_REASON_BROKEN),
            ),
            (
                "ABORT_REASON_LEASE",
                u64::from(ZEXT_TRANSFER_ABORT_REASON_LEASE),
            ),
            (
                "ABORT_REASON_GONE",
                u64::from(ZEXT_TRANSFER_ABORT_REASON_GONE),
            ),
            ("HAS_SENDER", u64::from(ZEXT_TRANSFER_HAS_SENDER)),
            ("HAS_TARGET", u64::from(ZEXT_TRANSFER_HAS_TARGET)),
            ("HAS_TOTAL", u64::from(ZEXT_TRANSFER_HAS_TOTAL)),
            ("HAS_REASON", u64::from(ZEXT_TRANSFER_HAS_REASON)),
            ("HAS_RESULT", u64::from(ZEXT_TRANSFER_HAS_RESULT)),
            ("HAS_KEY", u64::from(ZEXT_TRANSFER_HAS_KEY)),
        ]
    }

    /// Every `WZ_CAPI_C_TRANSFER_*` the header defines has the value of the body's number of the
    /// same name, and every number of the body is defined: the header states this library's names
    /// of the pico ABI's numbers, which no Rust test reads otherwise. The code of a thing not
    /// there is the header's too. Turned red by a number added to the body and not the header,
    /// or a header value that differs.
    #[test]
    fn the_header_states_the_body_s_numbers() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/include/wz_capi_c.h");
        let header = std::fs::read_to_string(path).expect("the header");
        let mut defined: Vec<(String, u64)> = header
            .lines()
            .filter_map(|line| line.strip_prefix("#define WZ_CAPI_C_TRANSFER_"))
            .map(|rest| {
                let (name, value) = rest.split_once(' ').expect("a name and a value");
                let digits = value
                    .trim_end_matches(')')
                    .rsplit(')')
                    .next()
                    .expect("a cast value");
                (name.to_string(), digits.parse().expect("a number"))
            })
            .collect();
        defined.sort();
        let mut values: Vec<(String, u64)> = values()
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect();
        values.sort();
        assert_eq!(defined, values);
        let not_found = format!("#define WZ_CAPI_C_E_NOT_FOUND ({WZ_CAPI_C_E_NOT_FOUND})");
        assert!(header.lines().any(|line| line == not_found), "{not_found}");
    }
}
