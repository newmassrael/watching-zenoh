// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_instance_keyer_*`: which instance of a message a sample is, read from fields of its
//! payload through the message's schema, from C.
//!
//! A keyer is made over the program's schema, the `FileDescriptorSet` `protoc` compiled its
//! `.proto` files into when it was built or, in a build with `proto-text`, the files' text, and a
//! description of the key fields and the values each may take; the position of a sample's values
//! in the product of those lists is its instance. With `e2e-receiver` the judging door judges a
//! frame in the receiver's stream of the instance its payload is, and with `e2e-sender` the
//! protecting door protects a payload on the sender's counter stream of its instance. A sample of
//! no instance is dropped, counted by reason, and reported at the rate the description states;
//! with `event-ring` each report is also an event of the node's log
//! (`ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED`). The last value of each instance is kept in storage
//! the program gives when it makes the keyer.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `instance-key` capability implies `unstable-api`. The keyer is
//! [`wz_app_frame::instance_key`]; ownership and threads are as `crate::e2e` describes. The
//! judging and protecting doors hold the keyer's lock and then the receiver's or the sender's, and
//! no door takes them the other way round.

use core::alloc::Layout;
use core::ffi::{c_char, c_void};

use wz_app_frame::instance_key::{
    last_values_bytes, Dropped, Keyer, LastValues, Limits, NewError, Refusal, Report,
    StorageRefusal,
};
use wz_app_frame::proto_decode::SchemaSet;

use crate::abi::z_owned_string_t;
use crate::e2e::{adopt, behind, bytes_arg, clear_refusal, free_held, locked, utf8_arg};
use crate::ffi::{guard_val, guarded, size_into};
use crate::lent::Lent;
use crate::option_defaults::{defaults, write_defaults, Defaults};
#[cfg(feature = "proto-text")]
use crate::proto_file::{proto_files, zext_proto_file_t};
use crate::refusal_slot::refuse_document;
#[cfg(any(feature = "e2e-receiver", feature = "e2e-sender"))]
use crate::result::Z_ERR_CONFIG_INVALID_VALUE;
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
    Z_RES_CHANNEL_NODATA,
};
use crate::sized::{Out, SizedOut};

/// What became of one sample (`zext_instance_key_t::status`).
pub type zext_instance_key_status_t = u8;
/// The sample is an instance: `instance` is its index.
pub const ZEXT_INSTANCE_KEY_INDEXED: zext_instance_key_status_t = 0;
/// The payload is not a message of the schema, or the frame is shorter than its header.
pub const ZEXT_INSTANCE_KEY_UNDECODABLE: zext_instance_key_status_t = 1;
/// A key field that has presence is not in the payload: `field` says which.
pub const ZEXT_INSTANCE_KEY_ABSENT: zext_instance_key_status_t = 2;
/// A key value is in no list: `field` says which.
pub const ZEXT_INSTANCE_KEY_NOT_LISTED: zext_instance_key_status_t = 3;

/// What became of the instance's last value (`zext_instance_key_t::last`).
pub type zext_instance_key_last_t = u8;
/// No last values are kept, or the sample was dropped.
pub const ZEXT_INSTANCE_KEY_LAST_NOT_KEPT: zext_instance_key_last_t = 0;
/// The payload is now the instance's last value.
pub const ZEXT_INSTANCE_KEY_LAST_RECORDED: zext_instance_key_last_t = 1;
/// The frame is not intact, so the instance's last value is the one before.
pub const ZEXT_INSTANCE_KEY_LAST_NOT_INTACT: zext_instance_key_last_t = 2;
/// The payload is longer than an instance's room, so its last value is the one before.
pub const ZEXT_INSTANCE_KEY_LAST_TOO_LONG: zext_instance_key_last_t = 3;

/// An owned keyer: the handle in its one word, null for the gravestone. `Debug` shows the word,
/// so a test can unwrap the refusal of a door that answers one or the other.
#[repr(C)]
#[derive(Debug)]
pub struct zext_owned_instance_keyer_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned keyer: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_instance_keyer_t {
    pub(crate) handle: *mut c_void,
}

/// A moved keyer (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_instance_keyer_t {
    pub(crate) _this: zext_owned_instance_keyer_t,
}

/// How a keyer is made.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_instance_keyer_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    /// The room each instance's last value has; 0 keeps no last values.
    pub value_capacity: usize,
}

impl Default for zext_instance_keyer_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            value_capacity: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are the defaults.
unsafe impl crate::sized_in::SizedIn for zext_instance_keyer_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What became of one sample, as C reads it, written into a struct the program sized
/// (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_instance_key_t {
    /// The bytes of the struct the program was compiled with; a door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// A `ZEXT_INSTANCE_KEY_*` status.
    pub status: zext_instance_key_status_t,
    /// True when this drop carries the report of the drops since the last one (`dropped`).
    pub reported: bool,
    /// A `ZEXT_INSTANCE_KEY_LAST_*` value: what became of the instance's last value.
    pub last: zext_instance_key_last_t,
    pub reserved: u8,
    /// For `_ABSENT` and `_NOT_LISTED`, the key field, in the order the description lists them.
    pub field: u32,
    /// When `reported` is true, how many samples were dropped since the last report, this one
    /// included.
    pub dropped: u64,
    /// For `_INDEXED`, the instance.
    pub instance: usize,
    /// Zero: the size a whole number of 8 bytes on a 32-bit target, where it has 4 bytes; none
    /// on a 64-bit one.
    pub reserved_tail: [u8; 8 - core::mem::size_of::<usize>()],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_instance_key_t, status) == 8);
    assert!(offset_of!(zext_instance_key_t, reported) == 9);
    assert!(offset_of!(zext_instance_key_t, last) == 10);
    assert!(offset_of!(zext_instance_key_t, reserved) == 11);
    assert!(offset_of!(zext_instance_key_t, field) == 12);
    assert!(offset_of!(zext_instance_key_t, dropped) == 16);
    assert!(offset_of!(zext_instance_key_t, instance) == 24);
    assert!(offset_of!(zext_instance_key_t, reserved_tail) == 24 + W);
    assert!(size_of::<zext_instance_key_t>() == 32);
};

impl Default for zext_instance_key_t {
    /// Nothing said, in a struct of this build's size.
    fn default() -> Self {
        Self {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            reserved_tail: [0; 8 - core::mem::size_of::<usize>()],
            reserved: 0,
            struct_size: core::mem::size_of::<Self>(),
            status: 0,
            reported: false,
            last: 0,
            field: 0,
            dropped: 0,
            instance: 0,
        }
    }
}

/// How many samples a keyer dropped, by reason, written into a struct the program sized
/// (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_instance_keyer_counts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// Payloads that are not a message of the schema, or frames shorter than their header.
    pub undecodable: u64,
    /// Payloads without a key field that has presence.
    pub absent: u64,
    /// Payloads with a key value in no list.
    pub not_listed: u64,
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_instance_keyer_counts_t, undecodable) == 8);
    assert!(offset_of!(zext_instance_keyer_counts_t, absent) == 16);
    assert!(offset_of!(zext_instance_keyer_counts_t, not_listed) == 24);
    assert!(size_of::<zext_instance_keyer_counts_t>() == 32);
};

impl Default for zext_instance_keyer_counts_t {
    /// Nothing counted, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            undecodable: 0,
            absent: 0,
            not_listed: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_instance_keyer_counts_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_instance_key_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What a keyer handle holds.
struct Held {
    keyer: Keyer,
    /// The last values, in the program's storage.
    last: Option<LastValues<&'static mut [u8]>>,
}

/// The handle word of a loaned keyer.
fn word(this_: *const zext_loaned_instance_keyer_t) -> *const *mut c_void {
    this_.cast::<*mut c_void>()
}

/// Write `refusal`'s status and field into `out`.
fn refused(out: &mut zext_instance_key_t, refusal: Refusal) {
    let (status, field) = match refusal {
        Refusal::Undecodable => (ZEXT_INSTANCE_KEY_UNDECODABLE, 0),
        Refusal::Absent { field } => (ZEXT_INSTANCE_KEY_ABSENT, field),
        Refusal::NotListed { field } => (ZEXT_INSTANCE_KEY_NOT_LISTED, field),
    };
    out.status = status;
    out.field = u32::try_from(field).unwrap_or(u32::MAX);
}

/// Write a report into `out`, and into the node's event log in a build that has one.
fn write_report(out: &mut zext_instance_key_t, due: Report) {
    out.reported = true;
    out.dropped = due.dropped;
    #[cfg(feature = "event-ring")]
    {
        use crate::event_log::{
            zext_event_emit, ZEXT_EVENT_INSTANCE_KEY_ABSENT, ZEXT_EVENT_INSTANCE_KEY_NOT_LISTED,
            ZEXT_EVENT_INSTANCE_KEY_UNDECODABLE, ZEXT_EVENT_LEVEL_LIBRARY,
            ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED,
        };
        let (why, field) = match due.latest {
            Refusal::Undecodable => (ZEXT_EVENT_INSTANCE_KEY_UNDECODABLE, 0),
            Refusal::Absent { field } => (ZEXT_EVENT_INSTANCE_KEY_ABSENT, field),
            Refusal::NotListed { field } => (ZEXT_EVENT_INSTANCE_KEY_NOT_LISTED, field),
        };
        let args = [why, u64::try_from(field).unwrap_or(u64::MAX), due.dropped];
        // A full log under `drop-newest` refuses the report and counts it, as it does any event;
        // the keyer's own count in `out` stands either way.
        // SAFETY: `args` is readable for its length for the call.
        let _ = unsafe {
            crate::ffi::aside(|| {
                zext_event_emit(
                    ZEXT_EVENT_LEVEL_LIBRARY,
                    ZEXT_EVENT_SOURCE_INSTANCE_KEY_DROPPED,
                    args.as_ptr(),
                    args.len(),
                )
            })
        };
    }
}

/// The C form of a drop.
fn dropped(sample: Dropped) -> zext_instance_key_t {
    let mut out = zext_instance_key_t::default();
    refused(&mut out, sample.refusal);
    if let Some(due) = sample.report {
        write_report(&mut out, due);
    }
    out
}

/// The C form of a sample indexed as `instance`.
fn indexed(instance: usize, last: u8) -> zext_instance_key_t {
    zext_instance_key_t {
        reserved_tail: [0; 8 - core::mem::size_of::<usize>()],
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        status: ZEXT_INSTANCE_KEY_INDEXED,
        last,
        instance,
        ..zext_instance_key_t::default()
    }
}

/// The defaults [`zext_instance_keyer_options_default`] writes.
const KEYER_DEFAULTS: Defaults = defaults!(sized zext_instance_keyer_options_t);

/// Fill in the default keyer options: no last values.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_options_default(
    this_: *mut zext_instance_keyer_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), KEYER_DEFAULTS) };
}

/// What the process's runtime lends one keyer under the build's `INSTANCE_KEY_FIELDS` and
/// `INSTANCES_PER_MESSAGE`, read as the keyer is made, after which the process's limits are taken.
fn limits() -> Result<Limits, ZResult> {
    crate::door_reads::runtime_facts().map(|facts| Limits {
        fields: facts.instance_key_fields,
        instances: facts.instances_per_message,
    })
}

/// The options at `options`, the defaults for none.
///
/// # Safety
/// `options` is null or valid.
unsafe fn options_at(
    options: *const zext_instance_keyer_options_t,
) -> Result<zext_instance_keyer_options_t, ZResult> {
    if options.is_null() {
        return Ok(Default::default());
    }
    // SAFETY: the caller's.
    unsafe { crate::sized_in::read_in(options) }
}

/// What a keyer of `instances` lays in the program's storage under `options`: the room of each one's
/// last value. `None` for a size past what an object may take.
fn table_of(instances: usize, options: &zext_instance_keyer_options_t) -> Option<Layout> {
    let bytes = last_values_bytes(instances, options.value_capacity)?;
    Layout::array::<u8>(bytes).ok()
}

/// How many bytes of storage a keyer of `instances` made as `options` says (null: no last values)
/// takes, wherever they start, written to `out`, which is 0 on every error. A keyer that keeps no last
/// values takes none. The instances are the product of the lists its description states, which
/// `zext_instance_keyer_get_instances` answers of a keyer made with no last values.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`; `Z_EINVAL` for no instance or a `struct_size` short
/// of the options; `ZEXT_ERR_UNSUPPORTED` for longer options with a member this build does not have;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a size past what an object may take.
///
/// # Safety
/// `options` is null or valid; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_storage_size(
    instances: usize,
    options: *const zext_instance_keyer_options_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let size = options_at(options).and_then(|options| {
            if instances == 0 {
                return Err(Z_EINVAL);
            }
            Ok(table_of(instances, &options).map(Lent::told))
        });
        size_into(out, size)
    })
}

/// Write the keyer made, with the last values `options` asks for in `storage`, to `this_`, or the
/// reason it is refused to `refusal`.
///
/// # Safety
/// `this_` is writable and holds the gravestone; `options` is null or valid; `refusal` is null or
/// writable.
unsafe fn adopt_keyer(
    this_: *mut zext_owned_instance_keyer_t,
    storage: Option<Lent<'static>>,
    made: Result<Keyer, NewError>,
    options: *const zext_instance_keyer_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    let options = match options_at(options) {
        Ok(options) => options,
        Err(code) => return code,
    };
    let keyer = match made {
        Ok(keyer) => keyer,
        Err(why) => {
            return refuse_document(refusal, "", &why, why.is_no_room());
        }
    };
    let last = if options.value_capacity == 0 {
        None
    } else {
        let Some(mut storage) = storage else {
            return Z_ERR_NULL;
        };
        let len = storage.span().len();
        // A size past what an object may take is more than any storage has.
        let need = table_of(keyer.instances(), &options).map_or(usize::MAX, |table| table.size());
        let Some(values) = storage.carve(need, || 0u8) else {
            return crate::ffi::short_storage(need, len);
        };
        match LastValues::new(values, keyer.instances(), options.value_capacity) {
            Ok(last) => Some(last),
            Err(StorageRefusal::TooSmall { .. }) => return Z_EINVAL,
            Err(StorageRefusal::NoRoom) => return Z_ERR_SYSTEM_OUT_OF_MEMORY,
        }
    };
    adopt(&mut (*this_).handle, Held { keyer, last })
}

/// A keyer of the message `description` names, over the schema in the `len` bytes at `bytes`, a
/// `FileDescriptorSet` (what `protoc --include_imports -o` writes for the program's `.proto`
/// files when it is built), made in the `storage_len` bytes at `storage`, where it keeps the last
/// values `options` asks for (null: none, and no storage is read).
///
/// `description` is JSON: `{"message": "<full name>", "fields": [{"path": "<field>", "values":
/// [...]}, ...], "report_interval_ms": <n>}`. A path names a field, and a field inside a message
/// field as `holder.field`; an integer or enumeration field's values are integers or `{"range":
/// [low, high]}`, a string field's are strings. At most the build's `INSTANCE_KEY_FIELDS` fields,
/// and at most `INSTANCES_PER_MESSAGE` instances in the product of the lists.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// gravestone on success and, on `_Z_ERR_CONFIG_INVALID_VALUE`, the reason, beginning `schema`
/// (why the bytes are refused) or `description`, or naming the limit exceeded.
///
/// Returns `Z_ERR_NULL` for a null `this_` or `description`, a null `bytes` with a length, or a
/// null `storage` with a `value_capacity`; `Z_EINVAL` for a description that is not UTF-8,
/// or a `storage_len` short of what `zext_instance_keyer_storage_size` answers for the keyer's
/// instances; `_Z_ERR_CONFIG_INVALID_VALUE` for a schema or a description that is refused;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the keyer or for the reason; `Z_OK`
/// otherwise.
///
/// # Safety
/// `this_` is writable; `storage` is null or writable for `storage_len` bytes until the keyer is
/// dropped and touched by nothing else meanwhile; `bytes` is null or readable for `len` bytes;
/// `description` is null or a NUL-terminated C string; `options` is null or valid; `refusal` is null
/// or writable.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_instance_keyer_from_descriptor_set(
    this_: *mut zext_owned_instance_keyer_t,
    storage: *mut c_void,
    storage_len: usize,
    bytes: *const u8,
    len: usize,
    description: *const c_char,
    options: *const zext_instance_keyer_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        if description.is_null() || (bytes.is_null() && len != 0) {
            return Z_ERR_NULL;
        }
        let Some(description) = utf8_arg(description) else {
            return Z_EINVAL;
        };
        let limits = match limits() {
            Ok(limits) => limits,
            Err(code) => return code,
        };
        let made = SchemaSet::from_descriptor_set(bytes_arg(bytes, len))
            .map_err(NewError::Schema)
            .and_then(|schema| Keyer::with_schema(schema, description, limits));
        let storage = Lent::new(storage, storage_len);
        adopt_keyer(this_, storage, made, options, refusal)
    })
}

/// A keyer of the message `description` names, over the `file_count` schema files `files` (every
/// one is read, with what it imports), made in the `len` bytes at `storage`, where it keeps the last
/// values `options` asks for (null: none, and no storage is read). In a build with `proto-text`, which links the text reader.
///
/// `description`, `this_` and `refusal` are as for [`zext_instance_keyer_from_descriptor_set`],
/// a schema refusal being the text reader's diagnostic: the file, the line and why.
///
/// Returns `Z_ERR_NULL` for a null `this_` or `description`, a null `files` with a count, a file
/// with a null name or text, or a null `storage` with a `value_capacity`; `Z_EINVAL` for text that
/// is not UTF-8, or a `len` short of what `zext_instance_keyer_storage_size` answers for the keyer's
/// instances; `_Z_ERR_CONFIG_INVALID_VALUE` for schema files or a description that is refused; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap
/// has no room for the keyer or for the reason; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is writable; `storage` is null or writable for `len` bytes until the keyer is dropped and
/// touched by nothing else meanwhile; `files` is null or readable for `file_count` entries, each
/// holding NUL-terminated C strings; `description` is null or a NUL-terminated C string; `options` is
/// null or valid; `refusal` is null or writable.
#[cfg(feature = "proto-text")]
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_instance_keyer_new_in(
    this_: *mut zext_owned_instance_keyer_t,
    storage: *mut c_void,
    len: usize,
    files: *const zext_proto_file_t,
    file_count: usize,
    description: *const c_char,
    options: *const zext_instance_keyer_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        if description.is_null() {
            return Z_ERR_NULL;
        }
        let proto = match proto_files(files, file_count) {
            Ok(proto) => proto,
            Err(code) => return code,
        };
        let Some(description) = utf8_arg(description) else {
            return Z_EINVAL;
        };
        let limits = match limits() {
            Ok(limits) => limits,
            Err(code) => return code,
        };
        let made = Keyer::new(&proto, description, limits);
        adopt_keyer(this_, Lent::new(storage, len), made, options, refusal)
    })
}

/// How many instances the keyer's lists make, written to `out`: the streams a receiver or a sender
/// it is used with needs. `Z_ERR_NULL` for a null argument or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned keyer; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_get_instances(
    this_: *const zext_loaned_instance_keyer_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        if out.is_null() {
            return Z_ERR_NULL;
        }
        *out = locked(held).keyer.instances();
        Z_OK
    })
}

/// The instance `payload`, received or about to be sent at `now_ms`, is, written to `out`. An
/// indexed payload becomes the instance's last value when the keyer keeps them; a payload of no
/// instance is counted, and `out` says why and whether it carries a report.
///
/// Returns `Z_OK` whatever `out` says; `Z_ERR_NULL` for a null keyer or `out`, the gravestone, or a
/// null payload with a length; `Z_EINVAL` for a `struct_size` short of the struct, nothing
/// written or counted then.
///
/// # Safety
/// `this_` is null or a loaned keyer; `payload` is readable for `len` bytes; `out` is null or a
/// struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_index(
    this_: *const zext_loaned_instance_keyer_t,
    payload: *const u8,
    len: usize,
    now_ms: u64,
    out: *mut zext_instance_key_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(&zext_instance_key_t::default());
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        if payload.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        let payload = bytes_arg(payload, len);
        let mut held = locked(held);
        let held = &mut *held;
        out.put(&match held.keyer.index(payload, now_ms) {
            Ok(instance) => {
                let last = match held.last.as_mut() {
                    None => ZEXT_INSTANCE_KEY_LAST_NOT_KEPT,
                    Some(store) => match store.record(instance, payload) {
                        Ok(()) => ZEXT_INSTANCE_KEY_LAST_RECORDED,
                        Err(_) => ZEXT_INSTANCE_KEY_LAST_TOO_LONG,
                    },
                };
                indexed(instance, last)
            }
            Err(drop) => dropped(drop),
        });
        Z_OK
    })
}

/// The report of the drops held since the last one, when the description's interval has passed at
/// `now_ms`: `true`, with `out` saying why the latest of them was dropped and how many there were.
/// `false`, with `out` zeroed, when none is due, and for a null argument or the gravestone; `false`
/// with nothing written or taken for a `struct_size` short of the struct.
///
/// # Safety
/// `this_` is null or a loaned keyer; `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_flush(
    this_: *const zext_loaned_instance_keyer_t,
    now_ms: u64,
    out: *mut zext_instance_key_t,
) -> bool {
    guard_val(|| {
        let Ok(out) = Out::of(out) else {
            return false;
        };
        out.put(&zext_instance_key_t::default());
        let Some(held) = behind::<Held>(word(this_)) else {
            return false;
        };
        let Some(due) = locked(held).keyer.flush(now_ms) else {
            return false;
        };
        let mut key = zext_instance_key_t::default();
        refused(&mut key, due.latest);
        write_report(&mut key, due);
        out.put(&key);
        true
    })
}

/// How many samples were dropped, by reason, written to `out`. `Z_ERR_NULL` for a null keyer, the
/// gravestone or a null `out`; `Z_EINVAL` for a `struct_size` short of the struct, nothing
/// written then.
///
/// # Safety
/// `this_` is null or a loaned keyer; `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_get_counts(
    this_: *const zext_loaned_instance_keyer_t,
    out: *mut zext_instance_keyer_counts_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        let counts = locked(held).keyer.counts();
        out.put(&zext_instance_keyer_counts_t {
            undecodable: counts.undecodable,
            absent: counts.absent,
            not_listed: counts.not_listed,
            ..zext_instance_keyer_counts_t::default()
        });
        Z_OK
    })
}

/// Copy the last value of `instance` into `out`, which has room for `capacity` bytes, and its
/// length into `len`.
///
/// Returns `Z_OK`; `Z_RES_CHANNEL_NODATA` when the instance has no value yet (`len` is 0);
/// `Z_ERR_OVERFLOW` when `capacity` is less than the value (`len` is its length, nothing is
/// copied); `Z_EINVAL` for an instance the keyer has not, or a keyer that keeps no last values;
/// `Z_ERR_NULL` for a null keyer or `len`, the gravestone, or a null `out` with a capacity.
///
/// # Safety
/// `this_` is null or a loaned keyer; `out` is writable for `capacity` bytes; `len` is null or
/// writable.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_get_last(
    this_: *const zext_loaned_instance_keyer_t,
    instance: usize,
    out: *mut u8,
    capacity: usize,
    len: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        if len.is_null() || (out.is_null() && capacity != 0) {
            return Z_ERR_NULL;
        }
        *len = 0;
        let held = locked(held);
        let Some(store) = held.last.as_ref() else {
            return Z_EINVAL;
        };
        if instance >= store.instances() {
            return Z_EINVAL;
        }
        let Some(value) = store.last(instance) else {
            return Z_RES_CHANNEL_NODATA;
        };
        *len = value.len();
        if value.len() > capacity {
            return Z_ERR_OVERFLOW;
        }
        if !value.is_empty() {
            core::ptr::copy_nonoverlapping(value.as_ptr(), out, value.len());
        }
        Z_OK
    })
}

/// Make `value` the last value of `instance`: the value a publisher sends before its first, or
/// one the program restores.
///
/// Returns `Z_OK`; `Z_ERR_OVERFLOW` for a value longer than an instance's room (the value before
/// is kept); `Z_EINVAL` for an instance the keyer has not, or a keyer that keeps no last values;
/// `Z_ERR_NULL` for a null keyer, the gravestone, or a null value with a length.
///
/// # Safety
/// `this_` is null or a mutably loaned keyer; `value` is readable for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_set_last(
    this_: *mut zext_loaned_instance_keyer_t,
    instance: usize,
    value: *const u8,
    len: usize,
) -> ZResult {
    guarded(|| {
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        if value.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        let mut held = locked(held);
        let Some(store) = held.last.as_mut() else {
            return Z_EINVAL;
        };
        match store.record(instance, bytes_arg(value, len)) {
            Ok(()) => Z_OK,
            Err(wz_app_frame::instance_key::RecordError::TooLong { .. }) => Z_ERR_OVERFLOW,
            Err(wz_app_frame::instance_key::RecordError::NoSuchInstance { .. }) => Z_EINVAL,
        }
    })
}

/// Judge `frame`, received at `now_ms`, in `receiver`'s stream of the instance its payload is: the
/// payload is what follows the receiver's header. `key` says which instance, or why none; `verdict`
/// is the receiver's, and zeroed when the frame was dropped, which moves no state of the receiver.
/// The payload of an intact frame becomes its instance's last value when the keyer keeps them.
///
/// Returns `Z_OK` whatever `key` and `verdict` say; `_Z_ERR_CONFIG_INVALID_VALUE` for a receiver
/// that keeps its streams per sender (instance keys and sender slots are exclusive on one message)
/// or keeps fewer streams than the keyer has instances; `Z_EINVAL` for a frame the receiver cannot
/// judge (a counter of another profile's width), and for a `struct_size` of `key` or `verdict`
/// short of its struct, neither written then; `Z_ERR_NULL` for a null keyer, receiver, `key` or
/// `verdict`, the gravestone, or a null frame with a length. A call that does not return `Z_OK`
/// counts nothing.
///
/// # Safety
/// `this_` is null or a loaned keyer; `receiver` is null or a loaned receiver; `frame` is readable
/// for `len` bytes; `key` and `verdict` are null or structs of their `struct_size` writable
/// bytes.
#[cfg(feature = "e2e-receiver")]
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_judge(
    this_: *const zext_loaned_instance_keyer_t,
    receiver: *const crate::e2e_receiver::zext_loaned_e2e_receiver_t,
    frame: *const u8,
    len: usize,
    now_ms: u64,
    key: *mut zext_instance_key_t,
    verdict: *mut crate::e2e_verdict::zext_e2e_verdict_t,
) -> ZResult {
    use crate::e2e_verdict::zext_e2e_verdict_t;
    use wz_app_frame::e2e_receiver::Receiver;
    use wz_app_frame::instance_key::{judge, JudgeError, Judged, LastOutcome};

    guarded(|| {
        let (key, verdict) = match (Out::of(key), Out::of(verdict)) {
            (Ok(key), Ok(verdict)) => (key, verdict),
            (Err(code), _) | (_, Err(code)) => return code,
        };
        key.put(&zext_instance_key_t::default());
        verdict.put(&zext_e2e_verdict_t::default());
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        let Some(rx) = behind::<Receiver>(receiver.cast::<*mut c_void>()) else {
            return Z_ERR_NULL;
        };
        if frame.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        let mut held = locked(held);
        let held = &mut *held;
        let mut rx = locked(rx);
        match judge(
            &mut held.keyer,
            &mut rx,
            held.last.as_mut(),
            bytes_arg(frame, len),
            now_ms,
        ) {
            Ok(Judged::Instance {
                instance,
                verdict: judged,
                last,
            }) => {
                let last = match last {
                    LastOutcome::Recorded => ZEXT_INSTANCE_KEY_LAST_RECORDED,
                    LastOutcome::NotIntact => ZEXT_INSTANCE_KEY_LAST_NOT_INTACT,
                    LastOutcome::TooLong { .. } => ZEXT_INSTANCE_KEY_LAST_TOO_LONG,
                    LastOutcome::NotKept => ZEXT_INSTANCE_KEY_LAST_NOT_KEPT,
                };
                key.put(&indexed(instance, last));
                verdict.put(&crate::e2e_verdict::to_c(&judged));
                Z_OK
            }
            Ok(Judged::Dropped(drop)) => {
                key.put(&dropped(drop));
                Z_OK
            }
            Err(
                JudgeError::SenderKeyed
                | JudgeError::TooFewStreams { .. }
                | JudgeError::TooFewLastValues { .. },
            ) => Z_ERR_CONFIG_INVALID_VALUE,
            Err(JudgeError::Receive(_)) => Z_EINVAL,
        }
    })
}

/// Protect `payload`, about to be sent at `now_ms`, on `sender`'s counter stream of the instance it
/// is: the frame, written to `out`, which has room for `capacity` bytes, with its length in
/// `written` and the counter it carries in `counter` (which may be null). `key` says which
/// instance, or why none. An indexed payload becomes the instance's last value when the keyer keeps
/// them.
///
/// Returns `Z_OK`; `Z_EINVAL` when the payload is no instance of the keyer (`key` says why; it was
/// counted, no frame was built and no counter value consumed) or the sender refuses the frame, and
/// for a `struct_size` of `key` short of its struct, nothing written then; `Z_ERR_OVERFLOW` when `capacity` is less than the frame (`zext_e2e_sender_get_frame_size`);
/// `_Z_ERR_CONFIG_INVALID_VALUE` for a sender that keeps fewer streams than the keyer has
/// instances; `Z_ERR_NULL` for a null keyer, sender, `out`, `written` or `key`, the gravestone, or
/// a null payload with a length. A call that does not return `Z_OK` writes nothing to `out`.
///
/// # Safety
/// `this_` is null or a loaned keyer; `sender` is null or a loaned sender; `payload` is readable
/// for `len` bytes; `out` is writable for `capacity` bytes; `written` and `counter` are null or
/// writable; `key` is null or a struct of `struct_size` writable bytes.
#[cfg(feature = "e2e-sender")]
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_instance_keyer_protect(
    this_: *const zext_loaned_instance_keyer_t,
    sender: *const crate::e2e_sender::zext_loaned_e2e_sender_t,
    payload: *const u8,
    len: usize,
    now_ms: u64,
    out: *mut u8,
    capacity: usize,
    written: *mut usize,
    counter: *mut u64,
    key: *mut zext_instance_key_t,
) -> ZResult {
    use wz_app_frame::e2e_stream_sender::StreamSender;
    use wz_app_frame::instance_key::{protect_into, KeyedWritten, ProtectError};

    guarded(|| {
        if written.is_null() {
            return Z_ERR_NULL;
        }
        let key = match Out::of(key) {
            Ok(key) => key,
            Err(code) => return code,
        };
        key.put(&zext_instance_key_t::default());
        *written = 0;
        let Some(held) = behind::<Held>(word(this_)) else {
            return Z_ERR_NULL;
        };
        let Some(tx) = behind::<StreamSender>(sender.cast::<*mut c_void>()) else {
            return Z_ERR_NULL;
        };
        if out.is_null() || (payload.is_null() && len != 0) {
            return Z_ERR_NULL;
        }
        let payload = bytes_arg(payload, len);
        let mut held = locked(held);
        let held = &mut *held;
        let mut tx = locked(tx);
        if capacity < tx.frame_bytes(len) {
            return Z_ERR_OVERFLOW;
        }
        // The frame is written where the program asked for it, by the sender itself: nothing is
        // built apart and copied.
        let out = core::slice::from_raw_parts_mut(out, capacity);
        match protect_into(&mut held.keyer, &mut tx, payload, now_ms, out) {
            Ok(KeyedWritten::Built {
                instance,
                written: frame,
            }) => {
                *written = frame.len;
                if !counter.is_null() {
                    *counter = frame.counter;
                }
                let last = match held.last.as_mut() {
                    None => ZEXT_INSTANCE_KEY_LAST_NOT_KEPT,
                    Some(store) => match store.record(instance, payload) {
                        Ok(()) => ZEXT_INSTANCE_KEY_LAST_RECORDED,
                        Err(_) => ZEXT_INSTANCE_KEY_LAST_TOO_LONG,
                    },
                };
                key.put(&indexed(instance, last));
                Z_OK
            }
            Ok(KeyedWritten::Dropped(drop)) => {
                key.put(&dropped(drop));
                Z_EINVAL
            }
            Err(ProtectError::TooFewStreams { .. }) => Z_ERR_CONFIG_INVALID_VALUE,
            Err(ProtectError::Send(_)) => Z_EINVAL,
        }
    })
}

/// Borrow a keyer. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned keyer.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_loan(
    this_: *const zext_owned_instance_keyer_t,
) -> *const zext_loaned_instance_keyer_t {
    this_.cast::<zext_loaned_instance_keyer_t>()
}

/// Borrow a keyer mutably, for a door that changes what the program set. A pointer cast, as the
/// loan is.
///
/// # Safety
/// `this_` is null or an owned keyer.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_loan_mut(
    this_: *mut zext_owned_instance_keyer_t,
) -> *mut zext_loaned_instance_keyer_t {
    this_.cast::<zext_loaned_instance_keyer_t>()
}

/// The moved form of a keyer, for `zext_instance_keyer_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned keyer.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_move(
    this_: *mut zext_owned_instance_keyer_t,
) -> *mut zext_moved_instance_keyer_t {
    this_.cast::<zext_moved_instance_keyer_t>()
}

/// Release a keyer and leave the gravestone; the storage of its last values is the program's
/// again once this returns. A second drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved keyer.
#[no_mangle]
pub unsafe extern "C" fn zext_instance_keyer_drop(this_: *mut zext_moved_instance_keyer_t) {
    crate::abi::owned_row!(drop zext_owned_instance_keyer_t, zext_instance_keyer_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_instance_keyer_t>::facts());
}

/// Let go of the keyer a live handle holds.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_keyer(handle: *mut c_void) {
    free_held::<Held>(handle);
}

crate::abi::impl_type_facts!(
    zext_owned_instance_keyer_t,
    Some(free_keyer as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_instance_keyer_null(
    this_: *mut zext_owned_instance_keyer_t,
) {
    crate::abi::owned_row!(null zext_owned_instance_keyer_t, zext_internal_instance_keyer_null);
    if !this_.is_null() {
        (*this_).handle = core::ptr::null_mut();
    }
}

/// Whether the slot holds a keyer.
///
/// # Safety
/// `this_` is null or an owned keyer.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_instance_keyer_check(
    this_: *const zext_owned_instance_keyer_t,
) -> bool {
    crate::abi::owned_row!(check zext_owned_instance_keyer_t, zext_internal_instance_keyer_check);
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
            KEYER_DEFAULTS,
            &zext_instance_keyer_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_instance_keyer_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(
            &zext_instance_keyer_options_t::default(),
            Z_OK,
            |at| {
                // SAFETY: the rule's buffers hold their `struct_size` bytes.
                unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK)
            },
        );
    }
    use super::*;
    use crate::sized::a_short_struct_is_refused_untouched;

    /// Every door that writes what became of a sample refuses, untouched, a struct a byte short of
    /// its own, before the keyer is read. Turned red by a write before the size is read.
    #[test]
    fn a_key_short_of_its_struct_is_refused_untouched() {
        a_short_struct_is_refused_untouched::<zext_instance_key_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no keyer is named.
                unsafe {
                    zext_instance_keyer_index(core::ptr::null(), core::ptr::null(), 0, 0, out)
                }
            },
            Z_EINVAL,
        );
        a_short_struct_is_refused_untouched::<zext_instance_key_t, _>(
            |out| {
                // SAFETY: as above.
                unsafe { zext_instance_keyer_flush(core::ptr::null(), 0, out) }
            },
            false,
        );
    }

    /// The counts are refused, untouched, to a struct a byte short of their own, before the keyer
    /// is read. Turned red by a write before the size is read.
    #[test]
    fn counts_short_of_their_struct_are_refused_untouched() {
        a_short_struct_is_refused_untouched::<zext_instance_keyer_counts_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no keyer is named.
                unsafe { zext_instance_keyer_get_counts(core::ptr::null(), out) }
            },
            Z_EINVAL,
        );
    }

    /// The judging door writes neither struct when either is short, the other left as it was.
    #[cfg(feature = "e2e-receiver")]
    #[test]
    fn a_judgement_with_a_short_struct_writes_neither() {
        use crate::e2e_verdict::zext_e2e_verdict_t;
        let mut verdict = zext_e2e_verdict_t {
            reserved_tail: [0; 8 - core::mem::size_of::<usize>()],
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            counter: 7,
            ..zext_e2e_verdict_t::default()
        };
        a_short_struct_is_refused_untouched::<zext_instance_key_t, _>(
            |key| {
                // SAFETY: both structs are live; no keyer, receiver or frame is named.
                unsafe {
                    zext_instance_keyer_judge(
                        core::ptr::null(),
                        core::ptr::null(),
                        core::ptr::null(),
                        0,
                        0,
                        key,
                        &mut verdict,
                    )
                }
            },
            Z_EINVAL,
        );
        assert_eq!(
            verdict.counter, 7,
            "the full verdict was not written either"
        );
        let mut key = zext_instance_key_t {
            reserved_tail: [0; 8 - core::mem::size_of::<usize>()],
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            field: 7,
            ..zext_instance_key_t::default()
        };
        a_short_struct_is_refused_untouched::<zext_e2e_verdict_t, _>(
            |verdict| {
                // SAFETY: as above.
                unsafe {
                    zext_instance_keyer_judge(
                        core::ptr::null(),
                        core::ptr::null(),
                        core::ptr::null(),
                        0,
                        0,
                        &mut key,
                        verdict,
                    )
                }
            },
            Z_EINVAL,
        );
        assert_eq!(key.field, 7, "the full key was not written either");
    }

    /// The protecting door refuses a short key before it writes the length or the key.
    #[cfg(feature = "e2e-sender")]
    #[test]
    fn a_protection_with_a_short_key_writes_nothing() {
        let mut written = 7usize;
        let mut frame = [0u8; 4];
        a_short_struct_is_refused_untouched::<zext_instance_key_t, _>(
            |key| {
                // SAFETY: every pointer is a live local or null; no keyer or sender is named.
                unsafe {
                    zext_instance_keyer_protect(
                        core::ptr::null(),
                        core::ptr::null(),
                        core::ptr::null(),
                        0,
                        0,
                        frame.as_mut_ptr(),
                        frame.len(),
                        &mut written,
                        core::ptr::null_mut(),
                        key,
                    )
                }
            },
            Z_EINVAL,
        );
        assert_eq!(written, 7, "the length was not written");
    }
}
