// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_message_catalog_*`: a deployment's MESSAGE CATALOG, from C. The program hands over the
//! catalog's JSON5 text once; the library reads and judges it and answers, per message, its entry
//! (key expression, id, period, replay depth, supervision) and the pieces the other doors are made
//! from: an e2e sender for a node that publishes it, an e2e receiver for one that subscribes, and
//! the rows of a reception supervisor. One library serves every deployment whose catalog it is
//! given; the catalog, not the build, says which messages exist.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `message-catalog` capability implies `unstable-api`. The doors that
//! make a sender, a receiver or supervision rows are in a build that also has `e2e-sender`,
//! `e2e-receiver` or `e2e-supervision`, and hand back the same handles those capabilities' own
//! doors make. The reader is [`wz_app_frame::message_catalog`].
//!
//! # Ownership and threads
//!
//! `_new` makes an owned catalog, every door that reads it takes the loan, and `_drop` releases
//! it and leaves the gravestone. A catalog does not change once it is read, so any number of
//! threads may read one at once. A message and a node are named by their index: the place of the
//! message in the catalog's `messages` and of the node in its `nodes`.

use alloc::boxed::Box;
use alloc::ffi::CString;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void, CStr};

use wz_app_frame::message_catalog::{limits_lent, Catalog, LentRows};
use wz_session_core::bounded::{heap_box, heap_c_string, heap_rows, push_heap_row};
use wz_session_core::try_sentence;

use crate::abi::z_owned_string_t;
use crate::ffi::{guard_val, guarded, value_into};
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision"
))]
use crate::refusal_slot::tell_refusal;
use crate::refusal_slot::{clear_refusal, refuse_document, refuse_told};
use crate::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::sized::Out;

#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision"
))]
use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision"
))]
use wz_app_frame::message_catalog::HandleError;

/// Whether a node publishes or subscribes to a message: bits, 0 for neither.
pub type zext_message_direction_t = u8;
/// The node publishes the message.
pub const ZEXT_MESSAGE_PUBLISHES: zext_message_direction_t = 1;
/// The node subscribes to the message.
pub const ZEXT_MESSAGE_SUBSCRIBES: zext_message_direction_t = 2;

/// The bits of `has`: what a message's entry states.
pub type zext_message_has_t = u16;
pub const ZEXT_MESSAGE_HAS_PERIOD: zext_message_has_t = 1;
pub const ZEXT_MESSAGE_HAS_PROTECTION: zext_message_has_t = 2;
pub const ZEXT_MESSAGE_HAS_SENDERS: zext_message_has_t = 4;
pub const ZEXT_MESSAGE_HAS_INSTANCE_KEY: zext_message_has_t = 8;
pub const ZEXT_MESSAGE_HAS_REPLAY: zext_message_has_t = 16;
pub const ZEXT_MESSAGE_HAS_SUPERVISION: zext_message_has_t = 32;
pub const ZEXT_MESSAGE_HAS_SEGMENT_PROFILE: zext_message_has_t = 64;

/// An owned catalog: the handle in its one word, null for the gravestone. `Debug` shows the word,
/// so a test can unwrap the refusal of a door that answers one or the other.
#[repr(C)]
#[derive(Debug)]
pub struct zext_owned_message_catalog_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned catalog: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_message_catalog_t {
    pub(crate) handle: *mut c_void,
}

/// A moved catalog (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_message_catalog_t {
    pub(crate) _this: zext_owned_message_catalog_t,
}

/// One message's entry, as C reads it, written into a struct the program sized (`crate::sized`).
/// A number whose `has` bit is clear is 0.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_message_entry_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The literal key the message is put on, NUL-terminated, valid while the catalog lives.
    pub key_expr: *const c_char,
    /// Its id.
    pub id: u32,
    /// Its period in milliseconds; 0 for a message sent on an event.
    pub period_ms: u32,
    /// How many of its last frames a publisher keeps; 0 for no replay.
    pub replay_depth: u32,
    /// How many senders a receiver binds its slots to; 0 for one stream.
    pub senders: u32,
    /// How many periods a stream may miss; 0 when its reception is not supervised.
    pub supervision_factor: u16,
    /// The `ZEXT_MESSAGE_HAS_*` bits.
    pub has: zext_message_has_t,
    /// Whether a supervised stream can be lost before its first reception.
    pub supervision_awaited: bool,
    /// Zero.
    pub reserved: [u8; 3],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(zext_message_entry_t, key_expr) == WORD);
    assert!(offset_of!(zext_message_entry_t, id) == 2 * WORD);
    assert!(offset_of!(zext_message_entry_t, period_ms) == 4 + 2 * WORD);
    assert!(offset_of!(zext_message_entry_t, replay_depth) == 8 + 2 * WORD);
    assert!(offset_of!(zext_message_entry_t, senders) == 12 + 2 * WORD);
    assert!(offset_of!(zext_message_entry_t, supervision_factor) == 16 + 2 * WORD);
    assert!(offset_of!(zext_message_entry_t, has) == 18 + 2 * WORD);
    assert!(offset_of!(zext_message_entry_t, supervision_awaited) == 20 + 2 * WORD);
    assert!(offset_of!(zext_message_entry_t, reserved) == 21 + 2 * WORD);
    assert!(size_of::<zext_message_entry_t>() == 24 + 2 * WORD);
};

impl Default for zext_message_entry_t {
    /// No entry, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            key_expr: core::ptr::null(),
            id: 0,
            period_ms: 0,
            replay_depth: 0,
            supervision_factor: 0,
            has: 0,
            senders: 0,
            supervision_awaited: false,
            reserved: [0; 3],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_message_entry_t);

/// What a catalog handle holds: the catalog, and each message's key as a C string.
struct Held {
    catalog: Catalog,
    keys: Vec<CString>,
}

/// The catalog behind a loaned handle; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned catalog of this library.
unsafe fn held<'a>(this_: *const zext_loaned_message_catalog_t) -> Option<&'a Held> {
    if this_.is_null() {
        return None;
    }
    let handle = (*this_).handle;
    if handle.is_null() {
        return None;
    }
    Some(&*handle.cast::<Held>())
}

/// A NUL-terminated UTF-8 argument; `None` when it is not UTF-8.
///
/// # Safety
/// `text` is a valid C string.
unsafe fn utf8_arg<'a>(text: *const c_char) -> Option<&'a str> {
    CStr::from_ptr(text).to_str().ok()
}

/// Read and judge the catalog `text` (JSON5), against what the process's runtime lends a catalog:
/// its messages (`MESSAGE_CATALOG_ENTRIES`), their replay depth (`CATALOG_REPLAY_DEPTH_MAX`), and
/// the sender slots, key fields and instances of their judges and keyers (`E2E_SENDER_SLOTS`,
/// `INSTANCE_KEY_FIELDS`, `INSTANCES_PER_MESSAGE`).
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// gravestone on success and, on `_Z_ERR_CONFIG_INVALID_VALUE`, why: the refusal's word (the
/// schema's, such as `duplicate_id` or `replay_depth_out_of_range`), the JSON pointer to the place,
/// and a sentence.
///
/// Returns `Z_ERR_NULL` for a null `this_` or `text`; `Z_EINVAL` for text that is not UTF-8;
/// `_Z_ERR_CONFIG_INVALID_VALUE` for a catalog that is refused; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` where
/// the heap has no room for the catalog, or for why it is refused; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is writable; `text` is null or a NUL-terminated C string; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_new(
    this_: *mut zext_owned_message_catalog_t,
    text: *const c_char,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        if text.is_null() {
            return Z_ERR_NULL;
        }
        let Some(text) = utf8_arg(text) else {
            return Z_EINVAL;
        };
        let lent = match crate::door_reads::runtime_facts() {
            Ok(facts) => LentRows {
                messages: facts.message_catalog_entries,
                sender_slots: facts.e2e_sender_slots,
                key_fields: facts.instance_key_fields,
                instances: facts.instances_per_message,
                replay_depth: facts.catalog_replay_depth_max,
            },
            Err(code) => return code,
        };
        let catalog = match Catalog::parse(text, limits_lent(lent)) {
            Ok(catalog) => catalog,
            Err(why) => return refuse_document(refusal, "", &why, why.is_no_room()),
        };
        let nul = |key: &str| key.contains('\0');
        if let Some(i) = catalog.messages().iter().position(|m| nul(&m.key_expr)) {
            let why = "/key_expr: a NUL byte, which a C string cannot carry";
            return refuse_told(refusal, try_sentence!["key_expr at /messages/", i, why]);
        }
        let Some(keys) = c_keys(&catalog) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        match heap_box(|| Held { catalog, keys }) {
            Ok(held) => {
                (*this_).handle = Box::into_raw(held).cast::<c_void>();
                Z_OK
            }
            Err(_) => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        }
    })
}

/// The key of each message of `catalog`, none of which holds a NUL, as a C string: `None` where
/// the heap has no room for them.
fn c_keys(catalog: &Catalog) -> Option<Vec<CString>> {
    let mut keys = heap_rows(catalog.messages().len()).ok()?;
    for message in catalog.messages() {
        push_heap_row(&mut keys, heap_c_string(message.key_expr.as_bytes())?).ok()?;
    }
    Some(keys)
}

/// Write to `out` how many messages the catalog declares. `Z_ERR_NULL` for a null catalog, the
/// gravestone or a null `out`; zeroed on every error.
///
/// # Safety
/// `this_` is null or a loaned catalog; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_get_len(
    this_: *const zext_loaned_message_catalog_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let held = held(this_).ok_or(Z_ERR_NULL);
        value_into(out, held.map(|h| h.catalog.messages().len()))
    })
}

/// Write to `out` the index of a match `found` gives, for the doors that look one up.
///
/// # Safety
/// `out` is null or writable.
unsafe fn answer_index(found: Option<usize>, out: *mut usize) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    match found {
        Some(index) => {
            *out = index;
            Z_OK
        }
        None => ZEXT_ERR_NOT_FOUND,
    }
}

/// The index of the message put on `key_expr`, written to `out_index`.
///
/// Returns `Z_OK`; `ZEXT_ERR_NOT_FOUND` when no message is put on it; `Z_EINVAL` for a key that
/// is not UTF-8; `Z_ERR_NULL` for a null argument or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned catalog; `key_expr` is null or a C string; `out_index` is null or
/// writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_find(
    this_: *const zext_loaned_message_catalog_t,
    key_expr: *const c_char,
    out_index: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(held) = held(this_) else {
            return Z_ERR_NULL;
        };
        if key_expr.is_null() {
            return Z_ERR_NULL;
        }
        let Some(key_expr) = utf8_arg(key_expr) else {
            return Z_EINVAL;
        };
        answer_index(held.catalog.find_key_expr(key_expr), out_index)
    })
}

/// The index of the message of `id`, written to `out_index`.
///
/// Returns `Z_OK`; `ZEXT_ERR_NOT_FOUND` when no message has the id; `Z_ERR_NULL` for a null
/// argument or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned catalog; `out_index` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_find_id(
    this_: *const zext_loaned_message_catalog_t,
    id: u32,
    out_index: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(held) = held(this_) else {
            return Z_ERR_NULL;
        };
        answer_index(held.catalog.find_id(id), out_index)
    })
}

/// The index of the node called `name`, written to `out_node`.
///
/// Returns `Z_OK`; `ZEXT_ERR_NOT_FOUND` when no node has the name; `Z_EINVAL` for a name that
/// is not UTF-8; `Z_ERR_NULL` for a null argument or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned catalog; `name` is null or a C string; `out_node` is null or
/// writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_find_node(
    this_: *const zext_loaned_message_catalog_t,
    name: *const c_char,
    out_node: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(held) = held(this_) else {
            return Z_ERR_NULL;
        };
        if name.is_null() {
            return Z_ERR_NULL;
        }
        let Some(name) = utf8_arg(name) else {
            return Z_EINVAL;
        };
        answer_index(held.catalog.node_index(name), out_node)
    })
}

/// The entry of message `index`, written to `out`, which is zeroed on every error but a short one.
///
/// Returns `Z_OK`; `Z_EINVAL` for a message the catalog does not have; `Z_ERR_NULL` for a
/// null argument or the gravestone; `Z_EINVAL` for a `struct_size` short of the base, nothing
/// written then.
///
/// # Safety
/// `this_` is null or a loaned catalog; `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_get_entry(
    this_: *const zext_loaned_message_catalog_t,
    index: usize,
    out: *mut zext_message_entry_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(&zext_message_entry_t::default());
        let Some(held) = held(this_) else {
            return Z_ERR_NULL;
        };
        let (Some(message), Some(key)) = (held.catalog.messages().get(index), held.keys.get(index))
        else {
            return Z_EINVAL;
        };
        let mut has: zext_message_has_t = 0;
        let mut entry = zext_message_entry_t {
            key_expr: key.as_ptr(),
            id: message.id,
            // Each list is bounded by a build limit far below 2^32.
            senders: message.senders.len() as u32,
            ..zext_message_entry_t::default()
        };
        if let Some(period) = message.period_ms {
            has |= ZEXT_MESSAGE_HAS_PERIOD;
            entry.period_ms = period;
        }
        if message.protection.is_some() {
            has |= ZEXT_MESSAGE_HAS_PROTECTION;
        }
        if !message.senders.is_empty() {
            has |= ZEXT_MESSAGE_HAS_SENDERS;
        }
        if !message.instance_key.is_empty() {
            has |= ZEXT_MESSAGE_HAS_INSTANCE_KEY;
        }
        if let Some(depth) = message.replay_depth {
            has |= ZEXT_MESSAGE_HAS_REPLAY;
            entry.replay_depth = depth;
        }
        if let Some(supervision) = message.supervision {
            has |= ZEXT_MESSAGE_HAS_SUPERVISION;
            entry.supervision_factor = supervision.factor;
            entry.supervision_awaited = supervision.awaited;
        }
        if message.segment_profile.is_some() {
            has |= ZEXT_MESSAGE_HAS_SEGMENT_PROFILE;
        }
        entry.has = has;
        out.put(&entry);
        Z_OK
    })
}

/// Write to `out` whether `node` publishes or subscribes to message `index`: the
/// `ZEXT_MESSAGE_PUBLISHES` and `ZEXT_MESSAGE_SUBSCRIBES` bits, 0 for neither. `Z_EINVAL` for a
/// message or a node the catalog does not have, `Z_ERR_NULL` for a null catalog, the gravestone or a
/// null `out`; zeroed on every error.
///
/// # Safety
/// `this_` is null or a loaned catalog; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_get_direction(
    this_: *const zext_loaned_message_catalog_t,
    index: usize,
    node: usize,
    out: *mut zext_message_direction_t,
) -> ZResult {
    guarded(|| {
        value_into(
            out,
            held(this_).ok_or(Z_ERR_NULL).and_then(|h| {
                let message = h.catalog.messages().get(index).ok_or(Z_EINVAL)?;
                if node >= h.catalog.nodes().len() {
                    return Err(Z_EINVAL);
                }
                let mut bits = 0;
                if message.publishers.contains(&node) {
                    bits |= ZEXT_MESSAGE_PUBLISHES;
                }
                if message.subscribers.contains(&node) {
                    bits |= ZEXT_MESSAGE_SUBSCRIBES;
                }
                Ok(bits)
            }),
        )
    })
}

/// Write to `out` the start delay every reception supervisor of the deployment is made with, in
/// milliseconds, 0 when the catalog states none. `Z_ERR_NULL` for a null catalog, the gravestone or a
/// null `out`; zeroed on every error.
///
/// # Safety
/// `this_` is null or a loaned catalog; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_get_supervision_start_delay(
    this_: *const zext_loaned_message_catalog_t,
    out: *mut u32,
) -> ZResult {
    guarded(|| {
        let held = held(this_).ok_or(Z_ERR_NULL);
        value_into(out, held.map(|h| h.catalog.supervision_start_delay_ms()))
    })
}

/// The code and the reason of a piece the catalog entry does not give.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision"
))]
unsafe fn handle_refused(why: &HandleError, refusal: *mut z_owned_string_t) -> ZResult {
    match why {
        HandleError::NoSuchMessage | HandleError::NoSuchNode => Z_EINVAL,
        full if full.is_no_room() => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        other => {
            tell_refusal(refusal, other.sentence());
            Z_ERR_CONFIG_INVALID_VALUE
        }
    }
}

/// The e2e sender `node` protects message `index` of `catalog` with: the message's profile and
/// header values, the node's address for the fields the profile derives from it, made as
/// `options` says (null: the defaults of `zext_e2e_sender_options_default`). The handle is the
/// one `zext_e2e_sender_new` makes, and the `zext_e2e_sender_*` doors take it.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds
/// the gravestone on success and the reason on `_Z_ERR_CONFIG_INVALID_VALUE`.
///
/// Returns `Z_OK`; `Z_EINVAL` for a message or a node the catalog does not have; `Z_EINVAL`
/// for a rollover this library does not know; `ZEXT_ERR_UNSUPPORTED` for a reserved byte of
/// `options` set; `_Z_ERR_CONFIG_INVALID_VALUE` when the node does not
/// publish the message, the message is not protected, or the options are refused;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the sender or for the reason;
/// `Z_ERR_NULL` for a null `this_` or catalog, or the gravestone.
///
/// # Safety
/// `this_` is null or writable; `catalog` is null or a loaned catalog; `options` is null or
/// valid; `refusal` is null or writable.
#[cfg(feature = "e2e-sender")]
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_sender_from_catalog(
    this_: *mut crate::e2e_sender::zext_owned_e2e_sender_t,
    catalog: *const zext_loaned_message_catalog_t,
    index: usize,
    node: usize,
    options: *const crate::e2e_sender::zext_e2e_sender_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        let Some(held) = held(catalog) else {
            return Z_ERR_NULL;
        };
        let options = match crate::e2e_sender::sender_options(options) {
            Ok(options) => options,
            Err(code) => return code,
        };
        match held.catalog.sender(index, node, options) {
            Ok(sender) => crate::e2e_sender::adopt_sender(&mut *this_, sender),
            Err(why) => handle_refused(&why, refusal),
        }
    })
}

/// Whether a receiver of message `index` needs sender slots this build does not have: the entry
/// lists senders, and the build has no `e2e-sender-demux`.
#[cfg(all(feature = "e2e-receiver", not(feature = "e2e-sender-demux")))]
fn wants_sender_slots(catalog: &Catalog, index: usize) -> bool {
    catalog
        .messages()
        .get(index)
        .is_some_and(|m| !m.senders.is_empty())
}

#[cfg(feature = "e2e-sender-demux")]
fn wants_sender_slots(_catalog: &Catalog, _index: usize) -> bool {
    false
}

/// The e2e receiver `node` judges message `index` of `catalog` with: the message's profile, the
/// header values for the identifier it expects, and one slot per sender the entry lists, bound to
/// its identity, or one stream when it lists none. The handle is the one `zext_e2e_receiver_new` makes, and
/// the `zext_e2e_receiver_*` doors take it.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds
/// the gravestone on success and the reason on `_Z_ERR_CONFIG_INVALID_VALUE`.
///
/// Returns `Z_OK`; `Z_EINVAL` for a message or a node the catalog does not have;
/// `ZEXT_ERR_UNSUPPORTED` for a message that lists senders in a build without
/// `e2e-sender-demux`; `_Z_ERR_CONFIG_INVALID_VALUE` when the node does not subscribe to the
/// message or the message is not protected; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no
/// room for the receiver or for the reason; `Z_ERR_NULL` for a null `this_` or catalog, or the
/// gravestone.
///
/// # Safety
/// `this_` is null or writable; `catalog` is null or a loaned catalog; `refusal` is null or
/// writable.
#[cfg(feature = "e2e-receiver")]
#[no_mangle]
pub unsafe extern "C" fn zext_e2e_receiver_from_catalog(
    this_: *mut crate::e2e_receiver::zext_owned_e2e_receiver_t,
    catalog: *const zext_loaned_message_catalog_t,
    index: usize,
    node: usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        let Some(held) = held(catalog) else {
            return Z_ERR_NULL;
        };
        if wants_sender_slots(&held.catalog, index) {
            return crate::result::ZEXT_ERR_UNSUPPORTED;
        }
        let slots = match crate::e2e_receiver::slot_limit() {
            Ok(slots) => slots,
            Err(code) => return code,
        };
        match held.catalog.receiver(index, node, slots) {
            Ok(receiver) => crate::e2e_receiver::adopt_receiver(&mut *this_, receiver),
            Err(why) => handle_refused(&why, refusal),
        }
    })
}

/// How many rows a reception supervisor of `node` takes for message `index`, written to
/// `out_rows`: one per sender the entry lists, else one.
///
/// Returns `Z_OK`; `Z_EINVAL` for a message or a node the catalog does not have;
/// `_Z_ERR_CONFIG_INVALID_VALUE` when the node does not subscribe to the message or its reception
/// is not supervised (`refusal` saying which, when it is not null); `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
/// when the heap has no room to list the rows; `Z_ERR_NULL` for a null catalog or `out_rows`, or
/// the gravestone.
///
/// # Safety
/// `this_` is null or a loaned catalog; `out_rows` is null or writable; `refusal` is null or
/// writable.
#[cfg(feature = "e2e-supervision")]
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_get_supervision_rows(
    this_: *const zext_loaned_message_catalog_t,
    index: usize,
    node: usize,
    out_rows: *mut usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if out_rows.is_null() {
            return Z_ERR_NULL;
        }
        *out_rows = 0;
        let Some(held) = held(this_) else {
            return Z_ERR_NULL;
        };
        match held.catalog.supervision_rows(index, node) {
            Ok(rows) => {
                *out_rows = rows.len();
                Z_OK
            }
            Err(why) => handle_refused(&why, refusal),
        }
    })
}

/// Add to `supervisor` the rows of message `index` as `node` receives it: the message's period and
/// factor, and as each row's sender the index of the node that sends the stream (the number
/// `zext_stream_supervisor_set_sender_present` takes). The stream numbers the supervisor gives
/// are written to `out_streams` in the order of the receiver's slots (the order of the senders the
/// entry lists, else one), and how many to `written`.
///
/// Returns `Z_OK`; `Z_ERR_OVERFLOW` when `capacity` is less than the rows
/// (`zext_message_catalog_get_supervision_rows`), before any is added; `Z_EINVAL` for a message
/// or a node the catalog does not have; `_Z_ERR_CONFIG_INVALID_VALUE` when the node does not
/// subscribe to the message or its reception is not supervised; `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
/// when the heap has no room to list the rows, before any is added; a code of
/// `zext_stream_supervisor_add` when the supervisor refuses a row, the rows before it added and
/// counted in `written`; `Z_ERR_NULL` for a null argument or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned catalog; `supervisor` is null or a mutably loaned supervisor;
/// `out_streams`
/// is writable for `capacity` numbers; `written` and `refusal` are null or writable.
#[cfg(feature = "e2e-supervision")]
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_message_catalog_supervise(
    this_: *const zext_loaned_message_catalog_t,
    index: usize,
    node: usize,
    supervisor: *mut crate::stream_supervision::zext_loaned_stream_supervisor_t,
    out_streams: *mut u32,
    capacity: usize,
    written: *mut usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if written.is_null() {
            return Z_ERR_NULL;
        }
        *written = 0;
        let Some(held) = held(this_) else {
            return Z_ERR_NULL;
        };
        if supervisor.is_null() || out_streams.is_null() {
            return Z_ERR_NULL;
        }
        let rows = match held.catalog.supervision_rows(index, node) {
            Ok(rows) => rows,
            Err(why) => return handle_refused(&why, refusal),
        };
        if capacity < rows.len() {
            return crate::result::Z_ERR_OVERFLOW;
        }
        for (n, row) in rows.iter().enumerate() {
            let mut stream = 0u32;
            let code = crate::ffi::step(|| {
                crate::stream_supervision::zext_stream_supervisor_add(
                    supervisor,
                    row.period_ms,
                    row.factor,
                    row.sender,
                    row.awaited,
                    &mut stream,
                )
            });
            if code != Z_OK {
                return code;
            }
            *out_streams.add(n) = stream;
            // `n` is a place among the rows, so the count after it does not wrap.
            *written = n.wrapping_add(1);
        }
        Z_OK
    })
}

/// Borrow a catalog. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned catalog.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_loan(
    this_: *const zext_owned_message_catalog_t,
) -> *const zext_loaned_message_catalog_t {
    this_.cast::<zext_loaned_message_catalog_t>()
}

/// The moved form of a catalog, for `zext_message_catalog_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned catalog.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_move(
    this_: *mut zext_owned_message_catalog_t,
) -> *mut zext_moved_message_catalog_t {
    this_.cast::<zext_moved_message_catalog_t>()
}

/// Release a catalog and leave the gravestone: every key expression an entry pointed at goes with
/// it. A second drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved catalog, which no other thread reads.
#[no_mangle]
pub unsafe extern "C" fn zext_message_catalog_drop(this_: *mut zext_moved_message_catalog_t) {
    crate::abi::owned_row!(drop zext_owned_message_catalog_t, zext_message_catalog_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_message_catalog_t>::facts());
}

/// Let go of the catalog a live handle holds.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_catalog(handle: *mut c_void) {
    drop(Box::from_raw(handle.cast::<Held>()));
}

crate::abi::impl_type_facts!(
    zext_owned_message_catalog_t,
    Some(free_catalog as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_message_catalog_null(
    this_: *mut zext_owned_message_catalog_t,
) {
    crate::abi::owned_row!(null zext_owned_message_catalog_t, zext_internal_message_catalog_null);
    if !this_.is_null() {
        (*this_).handle = core::ptr::null_mut();
    }
}

/// Whether the slot holds a catalog.
///
/// # Safety
/// `this_` is null or an owned catalog.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_message_catalog_check(
    this_: *const zext_owned_message_catalog_t,
) -> bool {
    crate::abi::owned_row!(check zext_owned_message_catalog_t, zext_internal_message_catalog_check);
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry is refused, untouched, to a struct a byte short of its own, before the catalog is
    /// read. Turned red by a write before the size is read.
    #[test]
    fn an_entry_short_of_its_struct_is_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_message_entry_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no catalog is named.
                unsafe { zext_message_catalog_get_entry(core::ptr::null(), 0, out) }
            },
            Z_EINVAL,
        );
    }

    /// A refused catalog leaves a reason whatever the program wrote: a profile's name longer than
    /// any block of the pools is in the reason's JSON pointer. Turned red by writing the whole
    /// reason alone, which no block holds.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_catalog_refused_at_a_name_longer_than_a_block_leaves_a_reason() {
        use crate::bytes::{
            z_internal_string_check, z_string_data, z_string_drop, z_string_len, z_string_loan,
            z_string_move,
        };

        let text = [
            "{nodes: [{name: 'north', address: '0x1'}], e2e_profiles: {'",
            &"n".repeat(6000),
            "': {}}, messages: []}",
        ]
        .concat();
        let text = CString::new(text).unwrap();
        // SAFETY: the catalog and the slot are locals, written by the door; a refused catalog
        // holds nothing, and the refusal is dropped.
        unsafe {
            let mut catalog: zext_owned_message_catalog_t = core::mem::zeroed();
            let mut refusal: z_owned_string_t = core::mem::zeroed();
            assert_eq!(
                zext_message_catalog_new(&mut catalog, text.as_ptr(), &mut refusal),
                crate::result::Z_ERR_CONFIG_INVALID_VALUE
            );
            assert!(catalog.handle.is_null());
            assert!(z_internal_string_check(&refusal), "refused with no reason");
            let why = z_string_loan(&refusal);
            let why =
                core::slice::from_raw_parts(z_string_data(why).cast::<u8>(), z_string_len(why));
            let why = core::str::from_utf8(why).unwrap();
            assert!(why.contains("/e2e_profiles/nnn"), "{why}");
            z_string_drop(z_string_move(&mut refusal));
        }
    }
}
