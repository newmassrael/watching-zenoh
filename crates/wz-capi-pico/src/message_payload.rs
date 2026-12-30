// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_payload_schema_*` and `zext_message_payload_*`: the payload of a catalog message set
//! and read field by field from C, under `.proto` files the program hands over when it runs.
//!
//! A host program that reads its deployment's message catalog and schema at run time has no code
//! generated for its messages. It makes a SCHEMA once, from the `FileDescriptorSet` `protoc`
//! compiled its `.proto` files into when it was built, or, in a build with `proto-text`, from the
//! files' text itself, then a PAYLOAD for a
//! message of the catalog, naming the message type of the schema the payload is; it sets values at
//! field paths (`origin.x`, `path[2].y`), encodes the protobuf bytes to put on the message's key,
//! decodes the bytes a sample carries and reads values back at paths. The paths, the values each
//! field takes, what reads as absent and how the bytes are written are
//! [`wz_app_frame::message_payload`]'s; the schema is read by `wz-app-frame`'s descriptor reader,
//! or its `.proto` text reader, into the same tables.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `message-payload` capability implies `unstable-api` and
//! `message-catalog`.
//!
//! # Refusals
//!
//! A call on a payload that is refused returns a named code (`ZEXT_ERR_PAYLOAD_PATH`, `_TYPE`,
//! `_RANGE`, `_ABSENT`, `_WIRE`, or `Z_ERR_OVERFLOW` for a buffer too small or a storage with no
//! room left) and changes nothing, except a decode whose values do not fit the storage, which
//! leaves the payload empty. Each door that can be refused takes a `refusal` last, which may be
//! null: it holds the sentence of the call's own refusal, and the null state otherwise, so no
//! call reads what another thread's call left.
//!
//! # Storage
//!
//! A payload keeps its values in storage the program gives when it makes the payload
//! (`zext_message_payload_options_t`), as many values and bytes as the program states and
//! `zext_message_payload_storage_size` sizes, so setting, encoding, decoding and reading take
//! nothing from the heap.
//!
//! # Ownership and threads
//!
//! A schema does not change once read: any number of threads read one at once, and each payload
//! made from it holds it, so a schema may be dropped while its payloads live. A payload is one
//! message's values: every door holds its lock for the call, so it may be called from several
//! threads, one call at a time. `_new` makes an owned handle, every door that uses one takes the
//! loan, and `_drop` releases it and leaves the gravestone.

use alloc::ffi::CString;
use alloc::string::String;
use core::ffi::{c_char, c_void, CStr};
use core::mem::{align_of, size_of};
use core::ptr::NonNull;

use crate::lent::Lent;
use wz_app_frame::message_payload::{Entry, Given, Got, Payload, Refusal, Storage, Wanted};
use wz_app_frame::proto_decode::SchemaSet;
use wz_app_frame::proto_types::ProtoDiagnostic;
use wz_app_frame::proto_write::Narrowing;
use wz_session_core::bounded::heap_c_string;
use wz_session_core::kept::Shared;

use crate::abi::z_owned_string_t;
use crate::e2e::{adopt, behind, bytes_arg, clear_refusal, free_held, locked, utf8_arg};
use crate::ffi::{guard_val, guarded};
use crate::message_catalog::{
    zext_loaned_message_catalog_t, zext_message_catalog_get_entry, zext_message_entry_t,
};
use crate::option_defaults::{defaults, write_defaults, Defaults};
#[cfg(feature = "proto-text")]
use crate::proto_file::{proto_files, zext_proto_file_t};
use crate::refusal_slot::{refuse_document, tell_refusal};
use crate::result::{
    ZResult, ZEXT_ERR_PAYLOAD_ABSENT, ZEXT_ERR_PAYLOAD_PATH, ZEXT_ERR_PAYLOAD_RANGE,
    ZEXT_ERR_PAYLOAD_TYPE, ZEXT_ERR_PAYLOAD_WIRE, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL,
    Z_ERR_OVERFLOW, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};

/// An owned schema: the handle in its one word, null for the gravestone.
#[repr(C)]
#[derive(Debug)]
pub struct zext_owned_payload_schema_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned schema: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_payload_schema_t {
    pub(crate) handle: *mut c_void,
}

/// A moved schema (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_payload_schema_t {
    pub(crate) _this: zext_owned_payload_schema_t,
}

/// An owned payload: the handle in its one word, null for the gravestone.
#[repr(C)]
#[derive(Debug)]
pub struct zext_owned_message_payload_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned payload: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_message_payload_t {
    pub(crate) handle: *mut c_void,
}

/// A moved payload (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_message_payload_t {
    pub(crate) _this: zext_owned_message_payload_t,
}

/// How a payload is made: the storage it keeps its values in, the program's.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_message_payload_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    /// `storage_len` bytes the payload keeps its values in, at least what
    /// `zext_message_payload_storage_size` gives for `fields` and `bytes`. The PROGRAM's, and it
    /// must stay valid and untouched until the payload is dropped. May be null when that size is 0.
    pub storage: *mut u8,
    /// How many bytes `storage` has.
    pub storage_len: usize,
    /// How many values the payload holds at once: each value, each element of a repeated field,
    /// each message field that holds others, and each field kept as the wire wrote it (one the
    /// schema does not know, a map's entry) takes one.
    pub fields: usize,
    /// How many bytes of strings, bytes and kept fields the payload holds at once.
    pub bytes: usize,
}

impl Default for zext_message_payload_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            storage: core::ptr::null_mut(),
            storage_len: 0,
            fields: 0,
            bytes: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are the defaults.
unsafe impl crate::sized_in::SizedIn for zext_message_payload_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The storage a payload of `fields` values and `bytes` bytes takes wherever the program's
/// storage begins: its slots, with the room to align the first, then its bytes. `None` past the
/// address space.
fn storage_size(fields: usize, bytes: usize) -> Option<usize> {
    if fields == 0 {
        return Some(bytes);
    }
    fields
        .checked_mul(size_of::<Entry>())?
        .checked_add(align_of::<Entry>().saturating_sub(1))?
        .checked_add(bytes)
}

/// The program's storage of a payload, which its contract leaves to the payload while it lives: its
/// slots, then its bytes.
struct ProgramStore {
    entries: &'static mut [Entry],
    bytes: &'static mut [u8],
}

/// Why the program's storage makes no payload.
enum StoreRefused {
    /// Null storage for a store that takes some.
    Null,
    /// The text of a refusal of the shape or the storage.
    Invalid(&'static CStr),
}

impl ProgramStore {
    /// The store of `fields` slots and `bytes` bytes laid in the program's `storage`, every slot
    /// free and every byte zero.
    fn lay(
        storage: Option<Lent<'static>>,
        fields: usize,
        bytes: usize,
    ) -> Result<Self, StoreRefused> {
        let need = storage_size(fields, bytes).ok_or(StoreRefused::Invalid(
            c"fields and bytes: their storage does not fit the address space",
        ))?;
        if need == 0 {
            return Ok(Self {
                entries: &mut [],
                bytes: &mut [],
            });
        }
        let mut storage = storage.ok_or(StoreRefused::Null)?;
        if storage.fits(1, need).is_err() {
            return Err(StoreRefused::Invalid(
                c"storage: shorter than zext_message_payload_storage_size gives",
            ));
        }
        // The padding, the slots and the bytes lie within `need` bytes, which the storage holds:
        // the size counts the most padding an alignment takes.
        let slots = storage.carve(fields, Entry::default);
        let (Some(entries), Some(bytes)) = (slots, storage.carve(bytes, || 0)) else {
            return Err(StoreRefused::Invalid(
                c"storage: no slot can be aligned in it",
            ));
        };
        Ok(Self { entries, bytes })
    }
}

impl Storage for ProgramStore {
    fn entries(&self) -> &[Entry] {
        self.entries
    }

    fn entries_mut(&mut self) -> &mut [Entry] {
        self.entries
    }

    fn bytes(&self) -> &[u8] {
        self.bytes
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        self.bytes
    }
}

/// What a payload handle holds: the payload over its schema in the program's storage, the key its
/// catalog message is put on, and the sentence of the last refused call.
struct Held {
    payload: Payload<Shared<SchemaSet>, ProgramStore>,
    key_expr: CString,
}

/// A share of the schema behind a loaned handle; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned schema of this library.
unsafe fn schema_of(this_: *const zext_loaned_payload_schema_t) -> Option<Shared<SchemaSet>> {
    let handle = NonNull::new((*NonNull::new(this_.cast_mut())?.as_ptr()).handle)?;
    // The handle's own share is held for the call, as the program drops no schema it lends.
    Some(Shared::another_of(handle.cast()))
}

/// The handle word of a loaned payload.
fn word(this_: *const zext_loaned_message_payload_t) -> *const *mut c_void {
    this_.cast::<*mut c_void>()
}

/// The code a refusal of the payload answers with.
fn code_of(why: &Refusal) -> ZResult {
    match why {
        Refusal::Path { .. } => ZEXT_ERR_PAYLOAD_PATH,
        Refusal::Type { .. } => ZEXT_ERR_PAYLOAD_TYPE,
        Refusal::Range { .. } => ZEXT_ERR_PAYLOAD_RANGE,
        Refusal::Absent { .. } => ZEXT_ERR_PAYLOAD_ABSENT,
        Refusal::Schema { .. } => Z_ERR_CONFIG_INVALID_VALUE,
        Refusal::Wire(_) => ZEXT_ERR_PAYLOAD_WIRE,
        Refusal::Full { .. } => Z_ERR_OVERFLOW,
    }
}

/// The code a call on the payload answers with, and on a refusal its sentence in `refusal`.
///
/// # Safety
/// `refusal` is null or writable for a `z_owned_string_t`.
unsafe fn answer(refusal: *mut z_owned_string_t, outcome: Result<(), Refusal>) -> ZResult {
    match outcome {
        Ok(()) => Z_OK,
        Err(why) => {
            tell_refusal(refusal, why.sentence());
            code_of(&why)
        }
    }
}

/// The code a payload that cannot be encoded answers with, and its sentence in `refusal`. The one
/// path an encoding refuses is one the program did not name, so the sentence says how it is found.
///
/// # Safety
/// `refusal` is null or writable for a `z_owned_string_t`.
unsafe fn not_encoded(refusal: *mut z_owned_string_t, why: Refusal) -> ZResult {
    if let Refusal::Absent { .. } = why {
        tell_refusal(
            refusal,
            c"a required field is not set: a get of that field answers ZEXT_ERR_PAYLOAD_ABSENT",
        );
        return ZEXT_ERR_PAYLOAD_ABSENT;
    }
    answer(refusal, Err(why))
}

/// A refusal for a value read as one kind and found another, which the reader never gives. A door
/// tells the rule's sentence, so its texts are empty.
fn other_kind() -> Refusal {
    Refusal::Type {
        path: String::new(),
        reason: String::new(),
    }
}

/// Run `act` on the payload behind `this_` at the path `path`, under its lock.
///
/// # Safety
/// `this_` is null or a loaned payload; `path` is null or a C string.
unsafe fn at_path(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    act: impl FnOnce(&mut Held, &str) -> ZResult,
) -> ZResult {
    let Some(held) = behind::<Held>(word(this_)) else {
        return Z_ERR_NULL;
    };
    if path.is_null() {
        return Z_ERR_NULL;
    }
    let Some(path) = utf8_arg(path) else {
        return Z_EINVAL;
    };
    let mut guard = locked(held);
    let held: &mut Held = &mut guard;
    act(held, path)
}

/// Set the value at `path` to `value`.
///
/// # Safety
/// As [`at_path`].
unsafe fn set_at(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    value: Given<'_>,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    at_path(this_, path, |held, path| {
        let outcome = held.payload.set(path, value);
        answer(refusal, outcome)
    })
}

/// Read the value at `path` as `wanted`, and hand it to `take`, which writes it where the caller
/// asked; `out` is the caller's slot, refused when null.
///
/// # Safety
/// As [`at_path`].
unsafe fn get_at<T: Copy>(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    wanted: Wanted,
    out: *mut T,
    take: impl Fn(Got<'_>) -> Option<T>,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    at_path(this_, path, |held, path| {
        let read = held
            .payload
            .get(path, wanted)
            .and_then(|got| take(got).ok_or_else(|| other_kind()));
        // `out` is not null, and the caller's contract makes it writable.
        let outcome = read.map(|value| *out = value);
        answer(refusal, outcome)
    })
}

/// Write a schema the reader read to `this_`, or its diagnostic to `refusal`: the code of a heap
/// with no room for either, and no diagnostic, when that is why.
///
/// # Safety
/// `this_` is writable and holds the gravestone; `refusal` is null or writable.
unsafe fn adopt_schema(
    this_: *mut zext_owned_payload_schema_t,
    read: Result<SchemaSet, ProtoDiagnostic>,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    match read {
        Ok(schema) => {
            let Ok(shared) = Shared::try_boxed(schema) else {
                return Z_ERR_SYSTEM_OUT_OF_MEMORY;
            };
            (*this_).handle = Shared::into_raw(shared).as_ptr().cast();
            Z_OK
        }
        Err(why) => refuse_document(refusal, "", &why, why.is_no_room()),
    }
}

/// Read the `len` bytes at `bytes`, a `FileDescriptorSet` (what `protoc --include_imports -o`
/// writes for the program's `.proto` files when it is built), into a schema, written to `this_`.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// gravestone on success and, on `_Z_ERR_CONFIG_INVALID_VALUE`, why the bytes are refused, naming
/// the file when the problem is in one.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `this_`, or a null `bytes` with a length;
/// `_Z_ERR_CONFIG_INVALID_VALUE` for bytes the descriptor reader refuses;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the schema or for the reason.
///
/// # Safety
/// `this_` is null or writable; `bytes` is null or readable for `len` bytes; `refusal` is null or
/// writable.
#[no_mangle]
pub unsafe extern "C" fn zext_payload_schema_from_descriptor_set(
    this_: *mut zext_owned_payload_schema_t,
    bytes: *const u8,
    len: usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        if bytes.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        adopt_schema(
            this_,
            SchemaSet::from_descriptor_set(bytes_arg(bytes, len)),
            refusal,
        )
    })
}

/// Read every `.proto` file of `files` (each with what it imports) into a schema, written to
/// `this_`. In a build with `proto-text`, which links the text reader.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// gravestone on success and, on `_Z_ERR_CONFIG_INVALID_VALUE`, the schema reader's diagnostic: the
/// file, the line and why.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `this_`, a null `files` with a count, or a file with a
/// null name or text; `Z_EINVAL` for a name or a text that is not UTF-8;
/// `_Z_ERR_CONFIG_INVALID_VALUE` for files the schema reader refuses;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the schema or for the reason.
///
/// # Safety
/// `this_` is null or writable; `files` is null or readable for `file_count` entries, each holding
/// NUL-terminated C strings; `refusal` is null or writable.
#[cfg(feature = "proto-text")]
#[no_mangle]
pub unsafe extern "C" fn zext_payload_schema_new(
    this_: *mut zext_owned_payload_schema_t,
    files: *const zext_proto_file_t,
    file_count: usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        let proto = match proto_files(files, file_count) {
            Ok(proto) => proto,
            Err(code) => return code,
        };
        adopt_schema(this_, SchemaSet::read(&proto), refusal)
    })
}

/// Borrow a schema. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned schema.
#[no_mangle]
pub unsafe extern "C" fn zext_payload_schema_loan(
    this_: *const zext_owned_payload_schema_t,
) -> *const zext_loaned_payload_schema_t {
    this_.cast::<zext_loaned_payload_schema_t>()
}

/// The moved form of a schema, for `zext_payload_schema_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned schema.
#[no_mangle]
pub unsafe extern "C" fn zext_payload_schema_move(
    this_: *mut zext_owned_payload_schema_t,
) -> *mut zext_moved_payload_schema_t {
    this_.cast::<zext_moved_payload_schema_t>()
}

/// Release a schema and leave the gravestone. The payloads made from it keep it until they are
/// dropped. A second drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved schema, which no other thread reads through this handle.
#[no_mangle]
pub unsafe extern "C" fn zext_payload_schema_drop(this_: *mut zext_moved_payload_schema_t) {
    crate::abi::owned_row!(drop zext_owned_payload_schema_t, zext_payload_schema_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_payload_schema_t>::facts());
}

/// Let go of the schema set a live handle holds, its share of it.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_schema(handle: *mut c_void) {
    if let Some(schema) = NonNull::new(handle) {
        drop(Shared::<SchemaSet>::from_raw(schema.cast()));
    }
}

crate::abi::impl_type_facts!(
    zext_owned_payload_schema_t,
    Some(free_schema as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_payload_schema_null(
    this_: *mut zext_owned_payload_schema_t,
) {
    crate::abi::owned_row!(null zext_owned_payload_schema_t, zext_internal_payload_schema_null);
    if !this_.is_null() {
        (*this_).handle = core::ptr::null_mut();
    }
}

/// Whether the slot holds a schema.
///
/// # Safety
/// `this_` is null or an owned schema.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_payload_schema_check(
    this_: *const zext_owned_payload_schema_t,
) -> bool {
    crate::abi::owned_row!(check zext_owned_payload_schema_t, zext_internal_payload_schema_check);
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

/// The defaults [`zext_message_payload_options_default`] writes.
const PAYLOAD_DEFAULTS: Defaults = defaults!(sized zext_message_payload_options_t);

/// Fill in the default payload options: a storage of no value and no byte.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_options_default(
    this_: *mut zext_message_payload_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), PAYLOAD_DEFAULTS) };
}

/// How many bytes of storage a payload of `fields` values and `bytes` bytes takes, wherever the
/// storage begins, written to `out`: 0 for a payload of no value and no byte, and on every error.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`; `ZEXT_ERR_SYSTEM_OUT_OF_MEMORY` for a size past
/// what an object may take.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_storage_size(
    fields: usize,
    bytes: usize,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ERR_NULL;
        }
        match storage_size(fields, bytes) {
            Some(size) => {
                *out = size;
                Z_OK
            }
            None => {
                *out = 0;
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            }
        }
    })
}

/// An empty payload of message `index` of `catalog`, of the message type `message` of `schema`
/// (its full name, package included), keeping its values in the storage `options` gives, written
/// to `this_`. The payload keeps the message's key expression and holds the schema.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// gravestone on success and, on `_Z_ERR_CONFIG_INVALID_VALUE`, why: `message` names no message of
/// the schema, or the storage is shorter than its size.
///
/// Returns `Z_OK`; `Z_EINVAL` for a message the catalog does not have; `Z_EINVAL` for a name
/// that is not UTF-8; `_Z_ERR_CONFIG_INVALID_VALUE` for a name the schema has no message of, a
/// storage shorter than `zext_message_payload_storage_size` gives, or a size that overflows;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the payload; `Z_ERR_NULL` for a
/// null `this_`, `catalog`, `schema`, `message` or `options`, a null storage of a size, or a
/// gravestone.
///
/// # Safety
/// `this_` is null or writable; `catalog` is null or a loaned catalog; `schema` is null or a loaned
/// schema; `message` is null or a C string; `options` is null or readable, its `storage` null or
/// writable for `storage_len` bytes until the payload is dropped and touched by nothing else
/// meanwhile; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_new(
    this_: *mut zext_owned_message_payload_t,
    catalog: *const zext_loaned_message_catalog_t,
    index: usize,
    schema: *const zext_loaned_payload_schema_t,
    message: *const c_char,
    options: *const zext_message_payload_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        let mut entry = zext_message_entry_t::default();
        let found = crate::ffi::step(|| zext_message_catalog_get_entry(catalog, index, &mut entry));
        if found != Z_OK {
            return found;
        }
        let Some(key_expr) = heap_c_string(CStr::from_ptr(entry.key_expr).to_bytes()) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        let Some(schema) = schema_of(schema) else {
            return Z_ERR_NULL;
        };
        if message.is_null() {
            return Z_ERR_NULL;
        }
        let Some(message) = utf8_arg(message) else {
            return Z_EINVAL;
        };
        let message = match schema.message(message) {
            Ok(message) => message,
            Err(_) => {
                tell_refusal(refusal, c"the schema has no message of that name");
                return Z_ERR_CONFIG_INVALID_VALUE;
            }
        };
        let options = match crate::sized_in::read_in(options) {
            Ok(options) => options,
            Err(code) => return code,
        };
        let store = match ProgramStore::lay(
            Lent::new(options.storage.cast(), options.storage_len),
            options.fields,
            options.bytes,
        ) {
            Ok(store) => store,
            Err(StoreRefused::Null) => return Z_ERR_NULL,
            Err(StoreRefused::Invalid(why)) => {
                tell_refusal(refusal, why);
                return Z_ERR_CONFIG_INVALID_VALUE;
            }
        };
        let held = Held {
            payload: Payload::over(schema, message, Narrowing::Type, store),
            key_expr,
        };
        adopt(&mut (*this_).handle, held)
    })
}

/// The key expression the payload's catalog message is put on, NUL-terminated, valid while the
/// payload lives; null for a null payload or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned payload.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_get_key_expr(
    this_: *const zext_loaned_message_payload_t,
) -> *const c_char {
    guard_val(|| {
        behind::<Held>(word(this_)).map_or(core::ptr::null(), |held| {
            // The key lives in the payload, past the lock.
            let held = locked(held);
            held.key_expr.as_ptr()
        })
    })
}

/// Set the integer or enum field `path` names to `value`.
///
/// Returns `Z_OK`; `ZEXT_ERR_PAYLOAD_PATH` for a path that names no field; `_TYPE` for a field
/// that holds no integer; `_RANGE` for a value the field cannot hold, a number a closed enum has
/// not, or an index past the end of its list; `Z_ERR_OVERFLOW` when the payload's storage has no
/// room for the value; `Z_EINVAL` for a path that is not UTF-8; `Z_ERR_NULL` for a null argument or
/// the gravestone. A refused call changes nothing. `refusal` may be null; when it is not, it holds
/// the sentence of a refusal the payload explains (a `ZEXT_ERR_PAYLOAD_*` code or
/// `Z_ERR_OVERFLOW`), and the null state otherwise.
///
/// # Safety
/// `this_` is null or a mutably loaned payload; `path` is null or a C string; `refusal` is null or
/// writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_set_int(
    this_: *mut zext_loaned_message_payload_t,
    path: *const c_char,
    value: i64,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        set_at(this_, path, Given::Signed(value), refusal)
    })
}

/// Set the integer or enum field `path` names to `value`; as `zext_message_payload_set_int`.
///
/// # Safety
/// As `zext_message_payload_set_int`.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_set_uint(
    this_: *mut zext_loaned_message_payload_t,
    path: *const c_char,
    value: u64,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        set_at(this_, path, Given::Unsigned(value), refusal)
    })
}

/// Set the `float` or `double` field `path` names to `value`; `_RANGE` for a finite value a `float`
/// cannot hold. Otherwise as `zext_message_payload_set_int`.
///
/// # Safety
/// As `zext_message_payload_set_int`.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_set_double(
    this_: *mut zext_loaned_message_payload_t,
    path: *const c_char,
    value: f64,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        set_at(this_, path, Given::Real(value), refusal)
    })
}

/// Set the `bool` field `path` names to `value`; as `zext_message_payload_set_int`.
///
/// # Safety
/// As `zext_message_payload_set_int`.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_set_bool(
    this_: *mut zext_loaned_message_payload_t,
    path: *const c_char,
    value: bool,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        set_at(this_, path, Given::Bool(value), refusal)
    })
}

/// Set the `string` field `path` names to `value`, NUL-terminated UTF-8, or the enum field to its
/// value of that name (`_RANGE` for a name the enum has not); `Z_EINVAL` for a value that is not
/// UTF-8. Otherwise as `zext_message_payload_set_int`.
///
/// # Safety
/// As `zext_message_payload_set_int`; `value` is null or a C string.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_set_string(
    this_: *mut zext_loaned_message_payload_t,
    path: *const c_char,
    value: *const c_char,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if value.is_null() {
            return Z_ERR_NULL;
        }
        let Some(value) = utf8_arg(value) else {
            return Z_EINVAL;
        };
        set_at(this_, path, Given::Text(value), refusal)
    })
}

/// Set the `bytes` field `path` names to the `len` bytes at `data`; `Z_ERR_NULL` for a null `data`
/// with a length. Otherwise as `zext_message_payload_set_int`.
///
/// # Safety
/// As `zext_message_payload_set_int`; `data` is readable for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_set_bytes(
    this_: *mut zext_loaned_message_payload_t,
    path: *const c_char,
    data: *const u8,
    len: usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if data.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        set_at(this_, path, Given::Bytes(bytes_arg(data, len)), refusal)
    })
}

/// The value of the integer or enum field `path` names, written to `out`.
///
/// Returns `Z_OK`; `ZEXT_ERR_PAYLOAD_PATH` for a path that names no field; `_TYPE` for a field
/// that holds no integer; `_RANGE` for a value `out` cannot hold or an index past the end of its
/// list; `_ABSENT` for a field with presence that is not set, or a field of a message that is not
/// there (a field without presence reads as its default); `Z_EINVAL` for a path that is not UTF-8;
/// `Z_ERR_NULL` for a null argument or the gravestone. `out` is written only on `Z_OK`.
/// `refusal` as for `zext_message_payload_set_int`.
///
/// # Safety
/// `this_` is null or a loaned payload; `path` is null or a C string; `out` is null or writable;
/// `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_get_int(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    out: *mut i64,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        get_at(
            this_,
            path,
            Wanted::Signed,
            out,
            |got| match got {
                Got::Signed(v) => Some(v),
                _ => None,
            },
            refusal,
        )
    })
}

/// The value of the integer or enum field `path` names, written to `out`; as
/// `zext_message_payload_get_int`, `_RANGE` for a negative value.
///
/// # Safety
/// As `zext_message_payload_get_int`.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_get_uint(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    out: *mut u64,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        get_at(
            this_,
            path,
            Wanted::Unsigned,
            out,
            |got| match got {
                Got::Unsigned(v) => Some(v),
                _ => None,
            },
            refusal,
        )
    })
}

/// The value of the `float` or `double` field `path` names, written to `out`; as
/// `zext_message_payload_get_int`.
///
/// # Safety
/// As `zext_message_payload_get_int`.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_get_double(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    out: *mut f64,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        get_at(
            this_,
            path,
            Wanted::Real,
            out,
            |got| match got {
                Got::Real(v) => Some(v),
                _ => None,
            },
            refusal,
        )
    })
}

/// The value of the `bool` field `path` names, written to `out`; as
/// `zext_message_payload_get_int`.
///
/// # Safety
/// As `zext_message_payload_get_int`.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_get_bool(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    out: *mut bool,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        get_at(
            this_,
            path,
            Wanted::Bool,
            out,
            |got| match got {
                Got::Bool(v) => Some(v),
                _ => None,
            },
            refusal,
        )
    })
}

/// Copy text or bytes read at a path into the caller's `out`, `capacity` bytes long, with a NUL
/// after it when `nul`, and its length (without the NUL) into `len`.
///
/// # Safety
/// `out` is null or writable for `capacity` bytes; `len` is writable.
unsafe fn copy_out(
    refusal: *mut z_owned_string_t,
    read: Result<&[u8], Refusal>,
    nul: bool,
    out: *mut u8,
    capacity: usize,
    len: *mut usize,
) -> ZResult {
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(why) => return answer(refusal, Err(why)),
    };
    *len = bytes.len();
    // A length at the top of the address space is past every capacity, so it is refused.
    if bytes.len().saturating_add(usize::from(nul)) > capacity {
        tell_refusal(
            refusal,
            c"the buffer does not hold the value and the NUL a text ends in: the length written is \
              the value's, the NUL left out",
        );
        return Z_ERR_OVERFLOW;
    }
    if !bytes.is_empty() {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
    }
    if nul {
        *out.add(bytes.len()) = 0;
    }
    Z_OK
}

/// The text of the `string` field `path` names, or the name of the enum field's value, written to
/// `out` with a NUL after it, and its length (without the NUL) to `len`.
///
/// Returns `Z_OK`; `Z_ERR_OVERFLOW` when `capacity` is less than the length and the NUL, `len` then
/// holding the length and `out` untouched (a `capacity` of 0 asks for the length alone); `_RANGE`
/// for an enum value with no name; otherwise as `zext_message_payload_get_int`, `Z_ERR_NULL`
/// also for a null `len`, and a null `out` with a capacity.
/// `refusal` as for `zext_message_payload_set_int`.
///
/// # Safety
/// `this_` is null or a loaned payload; `path` is null or a C string; `out` is null or writable for
/// `capacity` bytes; `len` is null or writable; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_get_string(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    out: *mut c_char,
    capacity: usize,
    len: *mut usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if len.is_null() || (out.is_null() && capacity != 0) {
            return Z_ERR_NULL;
        }
        at_path(this_, path, |held, path| {
            let read = match held.payload.get(path, Wanted::Text) {
                Ok(Got::Text(text)) => Ok(text.as_bytes()),
                Ok(_) => Err(other_kind()),
                Err(why) => Err(why),
            };
            copy_out(refusal, read, true, out.cast::<u8>(), capacity, len)
        })
    })
}

/// The bytes of the `bytes` field `path` names, written to `out`, and how many to `len`.
///
/// Returns `Z_OK`; `Z_ERR_OVERFLOW` when `capacity` is less than the bytes, `len` then holding how
/// many and `out` untouched (a `capacity` of 0 asks for the length alone); otherwise as
/// `zext_message_payload_get_int`, `Z_ERR_NULL` also for a null `len`, and a null `out` with a
/// capacity.
///
/// # Safety
/// As `zext_message_payload_get_string`.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_get_bytes(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    out: *mut u8,
    capacity: usize,
    len: *mut usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if len.is_null() || (out.is_null() && capacity != 0) {
            return Z_ERR_NULL;
        }
        at_path(this_, path, |held, path| {
            let read = match held.payload.get(path, Wanted::Bytes) {
                Ok(Got::Bytes(bytes)) => Ok(bytes),
                Ok(_) => Err(other_kind()),
                Err(why) => Err(why),
            };
            copy_out(refusal, read, false, out, capacity, len)
        })
    })
}

/// How many elements the repeated field `path` names holds, written to `out`; 0 when a message
/// along the path is not there.
///
/// Returns `Z_OK`; `ZEXT_ERR_PAYLOAD_PATH` for a path that names no repeated field, or names one
/// element; `_RANGE` for an index along the path past the end of its list; `Z_EINVAL` for a path
/// that is not UTF-8; `Z_ERR_NULL` for a null argument or the gravestone.
/// `refusal` as for `zext_message_payload_set_int`.
///
/// # Safety
/// `this_` is null or a loaned payload; `path` is null or a C string; `out` is null or writable;
/// `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_get_count(
    this_: *const zext_loaned_message_payload_t,
    path: *const c_char,
    out: *mut usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if out.is_null() {
            return Z_ERR_NULL;
        }
        at_path(this_, path, |held, path| {
            let outcome = held.payload.count(path).map(|n| {
                *out = n;
            });
            answer(refusal, outcome)
        })
    })
}

/// Clear the field `path` names (every element of a repeated one), or the one element it names,
/// the elements after it moving down; nothing to clear inside a message that is not there is not
/// refused.
///
/// Returns `Z_OK`; `ZEXT_ERR_PAYLOAD_PATH` for a path that names no field; `_RANGE` for an index
/// past the end of its list; `Z_EINVAL` for a path that is not UTF-8; `Z_ERR_NULL` for a null
/// argument or the gravestone.
/// `refusal` as for `zext_message_payload_set_int`.
///
/// # Safety
/// `this_` is null or a mutably loaned payload; `path` is null or a C string; `refusal` is null or
/// writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_clear(
    this_: *mut zext_loaned_message_payload_t,
    path: *const c_char,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        at_path(this_, path, |held, path| {
            let outcome = held.payload.clear(path);
            answer(refusal, outcome)
        })
    })
}

/// Clear every field of the payload. `Z_ERR_NULL` for a null payload or the gravestone.
///
/// # Safety
/// `this_` is null or a mutably loaned payload.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_reset(
    this_: *mut zext_loaned_message_payload_t,
) -> ZResult {
    guarded(|| {
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        locked(held).payload.reset();
        Z_OK
    })
}

/// The protobuf bytes of the payload, written to `out`, and how many to `written`.
///
/// Returns `Z_OK`; `Z_ERR_OVERFLOW` when `capacity` is less than the bytes, `written` then holding
/// how many and `out` untouched (a `capacity` of 0 asks for the size alone);
/// `ZEXT_ERR_PAYLOAD_ABSENT` for a required field that is not set; `_Z_ERR_CONFIG_INVALID_VALUE`
/// for a `packed` option of the schema the writer cannot act on; `Z_ERR_NULL` for a null payload or
/// `written`, a null `out` with a capacity, or the gravestone.
/// `refusal` as for `zext_message_payload_set_int`.
///
/// # Safety
/// `this_` is null or a loaned payload; `out` is null or writable for `capacity` bytes; `written`
/// is null or writable; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_encode(
    this_: *const zext_loaned_message_payload_t,
    out: *mut u8,
    capacity: usize,
    written: *mut usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if written.is_null() || (out.is_null() && capacity != 0) {
            return Z_ERR_NULL;
        }
        *written = 0;
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        let held = locked(held);
        // Measured first and written where the program asked: nothing is built apart.
        let need = match held.payload.encoded_len() {
            Ok(need) => need,
            Err(why) => return not_encoded(refusal, why),
        };
        *written = need;
        if need > capacity {
            tell_refusal(
                refusal,
                c"the buffer is shorter than the encoding: the length written is the encoding's",
            );
            return Z_ERR_OVERFLOW;
        }
        if need == 0 {
            return Z_OK;
        }
        // `out` is not null with a capacity, and the caller's contract makes it writable for it.
        let room = core::slice::from_raw_parts_mut(out, capacity);
        match held.payload.encode_into(room) {
            Ok(_) => Z_OK,
            Err(why) => {
                *written = 0;
                not_encoded(refusal, why)
            }
        }
    })
}

/// Replace the payload's values with those the `len` bytes at `bytes` carry. Fields the schema
/// does not know and the entries of map fields are kept as written and encoded again.
///
/// Returns `Z_OK`; `ZEXT_ERR_PAYLOAD_WIRE` for bytes that are not a message of the schema, the
/// payload then as it was; `Z_ERR_OVERFLOW` for values the payload's storage has no room for, the
/// payload then empty; `Z_ERR_NULL` for a null payload, a null `bytes` with a length, or the
/// gravestone.
/// `refusal` as for `zext_message_payload_set_int`.
///
/// # Safety
/// `this_` is null or a mutably loaned payload; `bytes` is readable for `len` bytes; `refusal` is
/// null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_decode(
    this_: *mut zext_loaned_message_payload_t,
    bytes: *const u8,
    len: usize,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if bytes.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        let outcome = locked(held).payload.decode(bytes_arg(bytes, len));
        answer(refusal, outcome)
    })
}

/// Borrow a payload. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned payload.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_loan(
    this_: *const zext_owned_message_payload_t,
) -> *const zext_loaned_message_payload_t {
    this_.cast::<zext_loaned_message_payload_t>()
}

/// Borrow a payload mutably, for a door that changes what the program set. A pointer cast, as the
/// loan is.
///
/// # Safety
/// `this_` is null or an owned payload.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_loan_mut(
    this_: *mut zext_owned_message_payload_t,
) -> *mut zext_loaned_message_payload_t {
    this_.cast::<zext_loaned_message_payload_t>()
}

/// The moved form of a payload, for `zext_message_payload_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned payload.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_move(
    this_: *mut zext_owned_message_payload_t,
) -> *mut zext_moved_message_payload_t {
    this_.cast::<zext_moved_message_payload_t>()
}

/// Release a payload and leave the gravestone: the key expression it gave goes with it, and its
/// hold on the schema. A second drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved payload.
#[no_mangle]
pub unsafe extern "C" fn zext_message_payload_drop(this_: *mut zext_moved_message_payload_t) {
    crate::abi::owned_row!(drop zext_owned_message_payload_t, zext_message_payload_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_message_payload_t>::facts());
}

/// Let go of the payload a live handle holds.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_payload(handle: *mut c_void) {
    free_held::<Held>(handle);
}

crate::abi::impl_type_facts!(
    zext_owned_message_payload_t,
    Some(free_payload as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_message_payload_null(
    this_: *mut zext_owned_message_payload_t,
) {
    crate::abi::owned_row!(null zext_owned_message_payload_t, zext_internal_message_payload_null);
    if !this_.is_null() {
        (*this_).handle = core::ptr::null_mut();
    }
}

/// Whether the slot holds a payload.
///
/// # Safety
/// `this_` is null or an owned payload.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_message_payload_check(
    this_: *const zext_owned_message_payload_t,
) -> bool {
    crate::abi::owned_row!(check zext_owned_message_payload_t, zext_internal_message_payload_check);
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
            PAYLOAD_DEFAULTS,
            &zext_message_payload_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_message_payload_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(
            &zext_message_payload_options_t::default(),
            Z_OK,
            |at| {
                // SAFETY: the rule's buffers hold their `struct_size` bytes.
                unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK)
            },
        );
    }
}

#[cfg(test)]
mod refusal_tests {
    use alloc::string::String;

    use super::*;
    use crate::bytes::{z_string_data, z_string_drop, z_string_loan, z_string_move};

    /// A payload that cannot be encoded for a required field left out keeps the code of an absent
    /// field, and its sentence names the call that finds which; one refused for any other rule is
    /// told as every call is. Turned red by an encoding refused in the words of a get.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn an_encoding_refused_for_an_absent_field_says_how_it_is_found() {
        let (path, at, reason) = (String::new, String::new, String::new);
        let absent = Refusal::Absent {
            path: path(),
            at: at(),
        };
        let schema = Refusal::Schema {
            path: path(),
            reason: reason(),
        };
        let told = [(absent, true), (schema, false)].map(|(why, own)| {
            let rule = why.sentence();
            let code = code_of(&why);
            // SAFETY: a local slot the helper writes, read and dropped here.
            unsafe {
                let mut slot: z_owned_string_t = core::mem::zeroed();
                assert_eq!(not_encoded(&mut slot, why), code);
                let text = CStr::from_ptr(z_string_data(z_string_loan(&slot)));
                assert_eq!(text != rule, own, "{text:?}");
                let names = text
                    .to_str()
                    .is_ok_and(|text| text.contains("ZEXT_ERR_PAYLOAD_ABSENT"));
                z_string_drop(z_string_move(&mut slot));
                names
            }
        });
        assert_eq!(told, [true, false]);
    }
}
