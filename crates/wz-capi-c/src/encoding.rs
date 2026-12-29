// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Encodings — the MIME-ish label a publisher attaches to its payload.
//!
//! ## The constants are generated FROM the wire table, not transcribed beside it
//!
//! Upstream exports 53 constants (`z_encoding_text_plain`, `z_encoding_zenoh_bytes`,
//! …) as functions returning a `const z_loaned_encoding_t*`. Each names one entry
//! of the zenoh encoding table, and that table already lives once in
//! [`wz_codecs::encoding_ids::ENCODING_ID_TO_STR`], pinned entry-for-entry
//! against the real `libzenohpico.so` by `wz-capi-pico`'s oracle.
//!
//! So `encoding_constants!` takes a function name and a table INDEX, and the
//! label is read out of the shared table. A constant whose label were written
//! here would be a second transcription of a wire value — the exact shape this
//! workspace has watched drift — and the index is the wire id, so getting it
//! wrong is a wire defect rather than a cosmetic one. The index is checked by
//! `upstream_encoding_constants_on_wz_capi_c_match_real_libzenohc`, which asks
//! BOTH libraries what each constant renders as and diffs the two lists.
//!
//! R311y564 — this family used to export THREE of the 53. The scope rule for
//! this crate is a PROGRAM rather than a symbol list, and under that rule the
//! other fifty looked like a hand-picked list. They are not: they are the rest
//! of one table, they are what `libzenohc.so` DEFINES, and a C program naming
//! any of them did not link. That is the census question, and it is not the
//! corpus question.
//!
//! ## An encoding is its hint, and only a constant is not a box
//!
//! A handle points at the [`EncodingHint`] it is: a constant's `'static`, a
//! marshal's own field, or a `Box` an owned encoding holds. An owned encoding
//! holds nothing but its box, as [`z_encoding_clone`] copies every encoding by
//! value, as upstream clones it, so the free path frees whatever an owned one
//! holds: a constant or a marshal's encoding is never freed and a caller's is
//! never leaked.

use std::ffi::{c_char, c_void};

use wz_session_core::encoding_hint::EncodingDialect;
use wz_session_core::sample::EncodingHint;

use crate::abi::{z_loaned_encoding_t, z_moved_encoding_t, z_owned_encoding_t, Handle};
use crate::ffi::{guard_val, guarded};
use crate::result::{Z_EINVAL, Z_ENULL, Z_OK};

/// The DEFAULT encoding, which is what an absent wire E-flag means: `zenoh/bytes`, table index
/// [`ENCODING_ID_DEFAULT`](wz_codecs::encoding_ids::ENCODING_ID_DEFAULT).
pub(crate) fn default_encoding() -> EncodingHint {
    EncodingHint {
        packed_id: u32::from(wz_codecs::encoding_ids::ENCODING_ID_DEFAULT) << 1,
        schema: None,
    }
}

/// The encoding a label names, in the dialect zenoh-c parses it in.
fn parsed(label: &str) -> EncodingHint {
    wz_session_core::encoding_hint::hint_from_str_in(label, EncodingDialect::ZenohC)
}

/// A loaned encoding view that lives for the whole program.
///
/// `z_loaned_encoding_t` holds a raw pointer, so it is not `Sync` and cannot be a
/// `static` on its own. This newtype carries the argument that makes it safe:
/// the value is written ONCE at compile time, never mutated, and its handle
/// points at a `'static` [`EncodingHint`] — so every thread reads the same
/// immutable bytes pointing at the same immutable state.
///
/// The alternative — minting a view per call — would hand the C side a pointer
/// whose lifetime nothing owns, and upstream's constants are documented as valid
/// indefinitely.
#[repr(transparent)]
struct StaticLoanedEncoding(z_loaned_encoding_t);

// SAFETY: see the type's docs — immutable after compile time, pointing at a
// `'static`.
unsafe impl Sync for StaticLoanedEncoding {}

/// Build the `'static` loaned view for a `'static` state.
const fn static_view(state: &'static EncodingHint) -> StaticLoanedEncoding {
    StaticLoanedEncoding(z_loaned_encoding_t {
        handle: state as *const EncodingHint as *mut c_void,
        // Sized from the SAME constant `define_opaque!` uses, not a repeated
        // literal: `z_owned_encoding_t` moves with `Z_FEATURE_SHARED_MEMORY`
        // (40 -> 48), and a second copy of the number here compiled fine on the
        // default arm while breaking the SHM one.
        _pad: [0u8; crate::abi::ENCODING_SIZE - std::mem::size_of::<Handle>()],
    })
}

/// Emit one upstream encoding constant per `(name, table index)` pair.
///
/// The index is the WIRE id, so it is the whole content of each entry; the label
/// is read out of [`wz_codecs::encoding_ids::ENCODING_ID_TO_STR`] rather than
/// repeated here. Both the state and its view are function-local `static`s, so
/// the pointer a caller receives is stable for the life of the process — which is
/// what upstream documents and what a C program comparing two calls relies on.
macro_rules! encoding_constants {
    ($($name:ident => $id:expr),+ $(,)?) => {
        $(
            #[doc = concat!(
                "zenoh-c `", stringify!($name), "` — the shared encoding table's \
                 entry at wire id ", stringify!($id), "."
            )]
            #[no_mangle]
            pub extern "C" fn $name() -> *const z_loaned_encoding_t {
                static STATE: EncodingHint = EncodingHint {
                    packed_id: $id << 1,
                    schema: None,
                };
                static VIEW: StaticLoanedEncoding = static_view(&STATE);
                &VIEW.0 as *const z_loaned_encoding_t
            }
        )+

        /// Every constant this crate exports, paired with the table index it
        /// claims — the list the oracle differential walks.
        #[cfg(test)]
        const CONSTANTS: &[(&str, usize, extern "C" fn() -> *const z_loaned_encoding_t)] = &[
            $((stringify!($name), $id, $name)),+
        ];
    };
}

encoding_constants! {
    z_encoding_zenoh_bytes => 0,
    z_encoding_zenoh_string => 1,
    z_encoding_zenoh_serialized => 2,
    z_encoding_application_octet_stream => 3,
    z_encoding_text_plain => 4,
    z_encoding_application_json => 5,
    z_encoding_text_json => 6,
    z_encoding_application_cdr => 7,
    z_encoding_application_cbor => 8,
    z_encoding_application_yaml => 9,
    z_encoding_text_yaml => 10,
    z_encoding_text_json5 => 11,
    z_encoding_application_python_serialized_object => 12,
    z_encoding_application_protobuf => 13,
    z_encoding_application_java_serialized_object => 14,
    z_encoding_application_openmetrics_text => 15,
    z_encoding_image_png => 16,
    z_encoding_image_jpeg => 17,
    z_encoding_image_gif => 18,
    z_encoding_image_bmp => 19,
    z_encoding_image_webp => 20,
    z_encoding_application_xml => 21,
    z_encoding_application_x_www_form_urlencoded => 22,
    z_encoding_text_html => 23,
    z_encoding_text_xml => 24,
    z_encoding_text_css => 25,
    z_encoding_text_javascript => 26,
    z_encoding_text_markdown => 27,
    z_encoding_text_csv => 28,
    z_encoding_application_sql => 29,
    z_encoding_application_coap_payload => 30,
    z_encoding_application_json_patch_json => 31,
    z_encoding_application_json_seq => 32,
    z_encoding_application_jsonpath => 33,
    z_encoding_application_jwt => 34,
    z_encoding_application_mp4 => 35,
    z_encoding_application_soap_xml => 36,
    z_encoding_application_yang => 37,
    z_encoding_audio_aac => 38,
    z_encoding_audio_flac => 39,
    z_encoding_audio_mp4 => 40,
    z_encoding_audio_ogg => 41,
    z_encoding_audio_vorbis => 42,
    z_encoding_video_h261 => 43,
    z_encoding_video_h263 => 44,
    z_encoding_video_h264 => 45,
    z_encoding_video_h265 => 46,
    z_encoding_video_h266 => 47,
    z_encoding_video_mp4 => 48,
    z_encoding_video_ogg => 49,
    z_encoding_video_raw => 50,
    z_encoding_video_vp8 => 51,
    z_encoding_video_vp9 => 52,
}

/// The encoding behind a loaned one, or `None` when the loan is null or a gravestone.
///
/// # Safety
/// `this_` must be null, or a valid loaned encoding whose handle slot holds a
/// live `EncodingHint` pointer.
pub(crate) unsafe fn loaned_hint<'a>(
    this_: *const z_loaned_encoding_t,
) -> Option<&'a EncodingHint> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    // SAFETY: as above: a non-null handle points at a live hint.
    unsafe { handle.cast::<EncodingHint>().cast_const().as_ref() }
}

/// The label of a loaned encoding as zenoh-c renders it, for a test that reads one.
///
/// # Safety
/// As [`loaned_hint`].
#[cfg(test)]
pub(crate) unsafe fn encoding_label(this_: *const z_loaned_encoding_t) -> Option<String> {
    // SAFETY: the caller's.
    unsafe { loaned_hint(this_) }.map(|hint| {
        wz_session_core::encoding_hint::hint_to_string_in(hint, EncodingDialect::ZenohC)
    })
}

/// CONSUME a moved encoding: read its wire projection, gravestone the caller's
/// slot, and free the state when it was heap-owned.
///
/// Every options struct carries the encoding as `z_moved_encoding_t*`, which
/// upstream documents as consumed on every path including the error ones. Before
/// R311y564 this was a READ, justified by every label being `'static`; that
/// justification expired with [`z_encoding_from_str`], and a read would now leak
/// the caller's string and leave their owned value non-null.
///
/// # Safety
/// `moved` must be null, or a valid, writable moved encoding.
pub(crate) unsafe fn take_moved_encoding(moved: *mut z_moved_encoding_t) -> Option<EncodingHint> {
    // SAFETY: the caller's contract; a live handle of an owned encoding is a `Box::into_raw` of
    // its own hint.
    unsafe { crate::abi::retire(moved, |v| *Box::from_raw(v.handle.cast::<EncodingHint>())) }
}

/// Install a fresh heap state into an owned encoding slot, freeing whatever was
/// there.
///
/// # Safety
/// `slot` must be valid and writable, and its current handle must be null or the
/// box of its own an owned encoding holds.
unsafe fn replace_state(slot: *mut z_owned_encoding_t, hint: EncodingHint) {
    // SAFETY: the caller's contract.
    let old = unsafe { (*slot).handle }.cast::<EncodingHint>();
    if !old.is_null() {
        // SAFETY: as in `take_moved_encoding`.
        drop(unsafe { Box::from_raw(old) });
    }
    let boxed = Box::into_raw(Box::new(hint)) as Handle;
    // SAFETY: the caller's contract.
    unsafe { *slot = z_owned_encoding_t::from_handle(boxed) };
}

/// A label or schema argument as text: `None` when `s` is null, `Some(Err)`
/// when its bytes are not UTF-8.
///
/// zenoh-c refuses a label or a schema that is not UTF-8 with `Z_EINVAL`
/// (`src/encoding.rs`, `z_encoding_from_substr` and
/// `z_encoding_set_schema_from_substr`, each `match from_utf8(..)`), so the
/// setters that read this answer the same.
///
/// # Safety
/// `s` must be null, or point at `len` readable bytes.
unsafe fn substr_to_text(s: *const c_char, len: usize) -> Option<Result<String, ()>> {
    if s.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let bytes = unsafe { std::slice::from_raw_parts(s.cast::<u8>(), len) };
    Some(
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| ()),
    )
}

/// [`substr_to_text`] over a NUL-terminated string.
///
/// # Safety
/// `s` must be null, or a valid NUL-terminated C string.
unsafe fn cstr_to_text(s: *const c_char) -> Option<Result<String, ()>> {
    if s.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let len = unsafe { std::ffi::CStr::from_ptr(s) }.to_bytes().len();
    // SAFETY: `len` readable bytes precede the terminator.
    unsafe { substr_to_text(s, len) }
}

/// The label of the default encoding, table entry 0, which a gravestone encoding stands for.
const DEFAULT_ENCODING_LABEL: &str = "zenoh/bytes";

/// The DEFAULT encoding, borrowed (zenoh-c `z_encoding_loan_default`).
///
/// `zenoh/bytes`, table entry 0 — the same constant [`z_encoding_zenoh_bytes`]
/// returns, deliberately by calling it rather than by minting a second static:
/// upstream's two entry points hand out one value, and a C program may compare
/// the pointers.
#[no_mangle]
pub extern "C" fn z_encoding_loan_default() -> *const z_loaned_encoding_t {
    z_encoding_zenoh_bytes()
}

/// Parse an encoding from a NUL-terminated label (zenoh-c `z_encoding_from_str`).
///
/// Cannot fail on a non-null input: an unrecognised prefix becomes the SCHEMA
/// under the default id, which is upstream's documented fallback and what
/// [`hint_from_str`](wz_session_core::encoding_hint::hint_from_str) reproduces.
///
/// # Safety
/// `this_` must be valid and writable; `s` must be null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_from_str(
    this_: *mut z_owned_encoding_t,
    s: *const c_char,
) -> crate::result::ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_encoding_t::null_value() };
        // SAFETY: as above.
        let label = match unsafe { cstr_to_text(s) } {
            None => return Z_ENULL,
            // The slot stays the default encoding, as zenoh-c leaves it.
            Some(Err(())) => return Z_EINVAL,
            Some(Ok(label)) => label,
        };
        // SAFETY: the slot was just gravestoned, so there is nothing to free.
        unsafe { replace_state(this_, parsed(&label)) };
        Z_OK
    })
}

/// Parse an encoding from a counted label (zenoh-c `z_encoding_from_substr`).
///
/// # Safety
/// `this_` must be valid and writable; `s` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_from_substr(
    this_: *mut z_owned_encoding_t,
    s: *const c_char,
    len: usize,
) -> crate::result::ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_encoding_t::null_value() };
        // SAFETY: as above.
        let label = match unsafe { substr_to_text(s, len) } {
            None => return Z_ENULL,
            // The slot stays the default encoding, as zenoh-c leaves it.
            Some(Err(())) => return Z_EINVAL,
            Some(Ok(label)) => label,
        };
        // SAFETY: the slot was just gravestoned.
        unsafe { replace_state(this_, parsed(&label)) };
        Z_OK
    })
}

/// Whether two encodings mean the same thing (zenoh-c `z_encoding_equals`).
///
/// Compares the WIRE projections rather than the labels: `text/plain` and
/// `text/pla` resolve to the same id through upstream's prefix lookup, so a
/// label comparison would call two encodings different that put the identical
/// bytes on the wire.
///
/// # Safety
/// Both arguments must be null or valid loaned encodings.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_equals(
    this_: *const z_loaned_encoding_t,
    other: *const z_loaned_encoding_t,
) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        unsafe { loaned_hint(this_) == loaned_hint(other) }
    })
}

/// Replace an encoding's schema suffix from a NUL-terminated string (zenoh-c
/// `z_encoding_set_schema_from_str`).
///
/// # Safety
/// `this_` must be null or a valid, writable loaned encoding obtained from
/// [`z_encoding_loan_mut`]; `s` must be null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_set_schema_from_str(
    this_: *mut z_loaned_encoding_t,
    s: *const c_char,
) -> crate::result::ZResult {
    // SAFETY: the caller's contract.
    let schema = match unsafe { cstr_to_text(s) } {
        None => return Z_ENULL,
        Some(Err(())) => return Z_EINVAL,
        Some(Ok(schema)) => schema,
    };
    // SAFETY: as above.
    unsafe { set_schema(this_, schema) }
}

/// Replace an encoding's schema suffix from a counted string (zenoh-c
/// `z_encoding_set_schema_from_substr`).
///
/// # Safety
/// `this_` must be null or a valid, writable loaned encoding obtained from
/// [`z_encoding_loan_mut`]; `s` must be null or point at `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_set_schema_from_substr(
    this_: *mut z_loaned_encoding_t,
    s: *const c_char,
    len: usize,
) -> crate::result::ZResult {
    // SAFETY: the caller's contract.
    let schema = match unsafe { substr_to_text(s, len) } {
        None => return Z_ENULL,
        Some(Err(())) => return Z_EINVAL,
        Some(Ok(schema)) => schema,
    };
    // SAFETY: as above.
    unsafe { set_schema(this_, schema) }
}

/// The shared body of the two `set_schema` entry points.
///
/// Writes a NEW heap state into the caller's slot rather than mutating the one
/// behind the handle. That is not an optimisation dodge — the handle may point
/// at one of the 53 `'static` constants, and mutating through it would rewrite a
/// process-global that every other caller shares. Because `z_loaned_encoding_t`
/// and `z_owned_encoding_t` are the same footprint and a mutable loan is only
/// ever obtained from [`z_encoding_loan_mut`] on a caller-owned value, writing
/// the new handle back through the loan updates exactly that owned value, whose
/// eventual [`z_encoding_drop`] then frees the heap state.
///
/// # Safety
/// `this_` must be null, or a valid, writable loaned encoding aliasing an owned
/// one.
unsafe fn set_schema(this_: *mut z_loaned_encoding_t, schema: String) -> crate::result::ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract. A gravestone encoding IS the default one in zenoh-c
        // (`Encoding::default()`, `zenoh/bytes`), so a schema set on it extends that label:
        // `zenoh/bytes;my_schema`, not a bare `;my_schema`.
        let rendered = unsafe { loaned_hint(this_) }.map_or_else(
            || DEFAULT_ENCODING_LABEL.to_owned(),
            |hint| wz_session_core::encoding_hint::hint_to_string_in(hint, EncodingDialect::ZenohC),
        );
        let prefix = rendered
            .split(wz_codecs::encoding_ids::SCHEMA_SEPARATOR)
            .next()
            .unwrap_or("")
            .to_owned();
        let label = if schema.is_empty() {
            prefix
        } else {
            format!(
                "{prefix}{}{schema}",
                wz_codecs::encoding_ids::SCHEMA_SEPARATOR
            )
        };
        // SAFETY: the two types share a footprint, so the loan aliases the owned
        // value's slot; `replace_state` frees whatever heap state was there.
        unsafe { replace_state(this_ as *mut z_owned_encoding_t, parsed(&label)) };
        Z_OK
    })
}

/// The `(id, schema)` pair behind an encoding (zenoh-c
/// `zc_internal_encoding_get_data`).
///
/// Upstream's own internal accessor, exported because its `zc_` sibling below is
/// how a program round-trips an encoding without a string. The schema pointer
/// borrows the state behind `this_`, so it is valid exactly as long as that
/// encoding is.
#[repr(C)]
pub struct zc_internal_encoding_data_t {
    /// The wire id — the encoding table index, NOT the packed word.
    pub id: u16,
    /// The schema bytes, or null when the encoding carries none.
    pub schema_ptr: *const u8,
    /// The schema length in bytes.
    pub schema_len: usize,
}

/// Read an encoding's `(id, schema)` pair (zenoh-c
/// `zc_internal_encoding_get_data`).
///
/// The returned schema pointer borrows the schema the encoding behind `this_`
/// holds, as upstream's does, so no allocation is made and nothing has to be
/// freed. A null or gravestoned input reads as the default id with no schema,
/// which is what an unset encoding means.
///
/// # Safety
/// `this_` must be null or a valid loaned encoding.
#[no_mangle]
pub unsafe extern "C" fn zc_internal_encoding_get_data(
    this_: *const z_loaned_encoding_t,
) -> zc_internal_encoding_data_t {
    let empty = zc_internal_encoding_data_t {
        id: wz_codecs::encoding_ids::ENCODING_ID_DEFAULT,
        schema_ptr: std::ptr::null(),
        schema_len: 0,
    };
    guard_val(empty, || {
        // SAFETY: the caller's contract.
        let Some(hint) = (unsafe { loaned_hint(this_) }) else {
            return zc_internal_encoding_data_t {
                id: wz_codecs::encoding_ids::ENCODING_ID_DEFAULT,
                schema_ptr: std::ptr::null(),
                schema_len: 0,
            };
        };
        let (schema_ptr, schema_len) = match hint.schema.as_deref() {
            Some(schema) if !schema.is_empty() => (schema.as_ptr(), schema.len()),
            _ => (std::ptr::null(), 0),
        };
        zc_internal_encoding_data_t {
            id: (hint.packed_id >> 1) as u16,
            schema_ptr,
            schema_len,
        }
    })
}

/// Build an encoding from an `(id, schema)` pair (zenoh-c
/// `zc_internal_encoding_from_data`).
///
/// # Safety
/// `this_` must be valid and writable; `data.schema_ptr` must be null or point
/// at `data.schema_len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zc_internal_encoding_from_data(
    this_: *mut z_owned_encoding_t,
    data: zc_internal_encoding_data_t,
) {
    guard_val((), || {
        if this_.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_encoding_t::null_value() };
        // The id and the schema's bytes as they are, the schema only when there is one, as
        // upstream builds it (`src/encoding.rs` @ `.write(Encoding::new(data.id, schema));`).
        let schema: &[u8] = if data.schema_ptr.is_null() {
            &[]
        } else {
            // SAFETY: the caller's contract.
            unsafe { std::slice::from_raw_parts(data.schema_ptr, data.schema_len) }
        };
        let hint = wz_session_core::encoding_hint::hint_from_schema_bytes(data.id, schema);
        // SAFETY: the slot was just gravestoned.
        unsafe { replace_state(this_, hint) };
    });
}

/// Construct an owned copy of an encoding (zenoh-c `z_encoding_clone`).
///
/// Every encoding is copied by VALUE, as upstream clones it: an owned one's, a
/// sample's, a reply's or a query's may go first, and a constant's is one
/// without a schema, so its copy is the box of a word.
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a valid loaned
/// encoding.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_clone(
    dst: *mut z_owned_encoding_t,
    this_: *const z_loaned_encoding_t,
) {
    let _ = guarded(|| {
        if dst.is_null() {
            return Z_ENULL;
        }
        unsafe { *dst = z_owned_encoding_t::null_value() };
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*this_).handle } as Handle;
        if handle.is_null() {
            return Z_ENULL;
        }
        // SAFETY: a non-null handle points at a live hint; `dst` was just gravestoned.
        unsafe { replace_state(dst, (*handle.cast::<EncodingHint>()).clone()) };
        Z_OK
    });
}

/// Render an encoding's label into an owned string (zenoh-c
/// `z_encoding_to_string`).
///
/// This is what makes the label a VALUE rather than an internal tag: without it
/// the constants would be distinguishable only by pointer identity, which a
/// C program cannot rely on across a `z_encoding_clone`.
///
/// The rendering goes through the WIRE projection rather than printing the label
/// verbatim, so `z_encoding_from_str("text/pla")` reads back as upstream renders
/// it — the canonical `text/plain` its id names — instead of echoing the input.
///
/// # Safety
/// `this_` must be null or a valid loaned encoding; `out_str` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_to_string(
    this_: *const z_loaned_encoding_t,
    out_str: *mut crate::abi::z_owned_string_t,
) {
    guard_val((), || {
        if out_str.is_null() {
            return;
        }
        // SAFETY: the caller's contract.
        // A gravestone renders as the default encoding it stands for, as zenoh-c's does.
        let rendered = unsafe { loaned_hint(this_) }.map_or_else(
            || DEFAULT_ENCODING_LABEL.to_owned(),
            |hint| wz_session_core::encoding_hint::hint_to_string_in(hint, EncodingDialect::ZenohC),
        );
        unsafe { *out_str = crate::string::owned_string_from(rendered.as_bytes()) };
    });
}

/// Borrow an encoding (zenoh-c `z_encoding_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned encoding.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_loan(
    this_: *const z_owned_encoding_t,
) -> *const z_loaned_encoding_t {
    this_ as *const z_loaned_encoding_t
}

/// Borrow an encoding mutably (zenoh-c `z_encoding_loan_mut`).
///
/// The mutable loan is what [`z_encoding_set_schema_from_str`] needs, and it
/// aliases the owned value's slot — see that function for why the write lands
/// there rather than behind the handle.
///
/// # Safety
/// `this_` must be null or a valid, writable owned encoding.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_loan_mut(
    this_: *mut z_owned_encoding_t,
) -> *mut z_loaned_encoding_t {
    this_ as *mut z_loaned_encoding_t
}

/// Reset an encoding to its default (zenoh-c `z_encoding_drop`).
///
/// Frees the state only when it was heap-owned; the 53 constants are `'static`
/// and a caller who cloned one and dropped the clone must not free them.
///
/// # Safety
/// `this_` must be null or a valid moved encoding.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_drop(this_: *mut z_moved_encoding_t) {
    crate::abi::owned_row!(
        drop z_owned_encoding_t,
        z_moved_encoding_t,
        z_internal_encoding_null,
        z_internal_encoding_check,
        z_encoding_drop,
    );
    // SAFETY: the caller's contract; the hint is discarded, the free is the point.
    let _ = unsafe { take_moved_encoding(this_) };
}

/// `true` iff the owned encoding carries a label (zenoh-c
/// `z_internal_encoding_check`).
///
/// # Safety
/// `this_` must be null or a valid owned encoding.
#[no_mangle]
pub unsafe extern "C" fn z_internal_encoding_check(this_: *const z_owned_encoding_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned encoding (zenoh-c `z_internal_encoding_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned encoding.
#[no_mangle]
pub unsafe extern "C" fn z_internal_encoding_null(this_: *mut z_owned_encoding_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_encoding_t::null_value() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each constant is a STABLE pointer — a program may hold one indefinitely,
    /// and two calls must agree or a C-side comparison would be meaningless.
    #[test]
    fn a_constant_encoding_is_the_same_pointer_every_time() {
        assert_eq!(z_encoding_text_plain(), z_encoding_text_plain());
        assert_ne!(z_encoding_text_plain(), z_encoding_zenoh_bytes());
    }

    /// Every exported constant renders as the table entry at the index it
    /// claims, and the 53 are DISTINCT — a duplicated index would otherwise
    /// pass the per-constant check while silently aliasing two labels.
    #[test]
    fn every_constant_renders_as_its_own_table_entry() {
        let mut seen = std::collections::BTreeSet::new();
        for (name, id, ctor) in CONSTANTS {
            // SAFETY: the constants are live `'static` values.
            let label = unsafe { encoding_label(ctor()) };
            assert_eq!(
                label.as_deref(),
                Some(wz_codecs::encoding_ids::ENCODING_ID_TO_STR[*id]),
                "{name} claims table index {id}"
            );
            assert!(seen.insert(*id), "{name} reuses table index {id}");
        }
        assert_eq!(
            seen.len(),
            wz_codecs::encoding_ids::ENCODING_ID_TO_STR.len(),
            "the constants must cover the whole wire table"
        );
    }

    /// A clone reads back the same label, and a null source leaves a gravestone
    /// rather than a stale stack value.
    #[test]
    fn a_cloned_encoding_reads_back_and_a_null_source_gravestones() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: local values, valid for the calls.
        unsafe {
            z_encoding_clone(&mut owned, z_encoding_text_plain());
            assert!(z_internal_encoding_check(&owned));
            assert_eq!(
                encoding_label(z_encoding_loan(&owned)).as_deref(),
                Some("text/plain")
            );

            z_encoding_clone(&mut owned, std::ptr::null());
            assert!(!z_internal_encoding_check(&owned));
        }
    }

    /// The default encoding is one value however it was made, as zenoh-c's is: the check door says
    /// each holds nothing, each equals the constant and a gravestone, and each renders its label. A
    /// null label names it and is no refusal. Turned red by a maker that boxes it, by a gravestone
    /// read as no encoding, or by a null label refused.
    #[test]
    fn the_default_encoding_is_a_gravestone_however_it_was_made() {
        type Make = unsafe fn(*mut z_owned_encoding_t) -> crate::result::ZResult;
        let makers: [(&str, Make); 7] = [
            ("its label", |at| unsafe {
                z_encoding_from_str(at, c"zenoh/bytes".as_ptr())
            }),
            ("an empty label", |at| unsafe {
                z_encoding_from_str(at, c"".as_ptr())
            }),
            ("a null label", |at| unsafe {
                z_encoding_from_str(at, std::ptr::null())
            }),
            ("a null counted label", |at| unsafe {
                z_encoding_from_substr(at, std::ptr::null(), 3)
            }),
            ("a copy of the constant", |at| unsafe {
                z_encoding_clone(at, z_encoding_loan_default());
                Z_OK
            }),
            ("a copy of a gravestone", |at| unsafe {
                let grave = z_owned_encoding_t::null_value();
                z_encoding_clone(at, z_encoding_loan(&grave));
                Z_OK
            }),
            ("its data", |at| unsafe {
                zc_internal_encoding_from_data(
                    at,
                    zc_internal_encoding_get_data(z_encoding_loan_default()),
                );
                Z_OK
            }),
        ];
        let grave = z_owned_encoding_t::null_value();
        for (how, make) in makers {
            let mut owned = z_owned_encoding_t::null_value();
            // SAFETY: local values, valid for the calls.
            unsafe {
                assert_eq!(make(&mut owned), Z_OK, "{how}");
                assert!(!z_internal_encoding_check(&owned), "{how}");
                let lent = z_encoding_loan(&owned);
                assert!(z_encoding_equals(lent, z_encoding_loan_default()), "{how}");
                assert!(z_encoding_equals(z_encoding_loan(&grave), lent), "{how}");
                assert!(!z_encoding_equals(lent, z_encoding_text_plain()), "{how}");
                assert_eq!(
                    encoding_label(lent).as_deref(),
                    Some("zenoh/bytes"),
                    "{how}"
                );
                z_encoding_drop(&mut *(&mut owned as *mut _ as *mut z_moved_encoding_t));
            }
        }
    }

    /// A schema of no bytes takes the schema away, a null one among them; a null one said to have
    /// bytes is refused and leaves the encoding as it was. The default encoding with a schema is
    /// another than the default, and is the default again without it. Turned red by a null schema
    /// refused, or by one read for the bytes it is said to have.
    #[test]
    fn a_schema_of_no_bytes_takes_the_schema_away() {
        fn label(owned: &z_owned_encoding_t) -> Option<String> {
            // SAFETY: a live local of the test's.
            unsafe { encoding_label(z_encoding_loan(owned)) }
        }
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: local values, valid for the calls.
        unsafe {
            let stated =
                z_encoding_set_schema_from_str(z_encoding_loan_mut(&mut owned), c"s".as_ptr());
            assert_eq!(stated, Z_OK);
            assert_eq!(label(&owned).as_deref(), Some("zenoh/bytes;s"));
            assert!(z_internal_encoding_check(&owned));

            let refused = z_encoding_set_schema_from_substr(
                z_encoding_loan_mut(&mut owned),
                std::ptr::null(),
                1,
            );
            assert_eq!(refused, Z_EINVAL);
            assert_eq!(label(&owned).as_deref(), Some("zenoh/bytes;s"));

            let taken =
                z_encoding_set_schema_from_str(z_encoding_loan_mut(&mut owned), std::ptr::null());
            assert_eq!(taken, Z_OK);
            assert_eq!(label(&owned).as_deref(), Some("zenoh/bytes"));
            assert!(!z_internal_encoding_check(&owned));
        }
    }

    /// A parsed encoding round-trips through the wire projection, and dropping
    /// it gravestones the caller's value.
    #[test]
    fn a_parsed_encoding_round_trips_and_drops() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: local values, valid for the calls.
        unsafe {
            let label = std::ffi::CString::new("text/plain;utf8").unwrap();
            assert_eq!(z_encoding_from_str(&mut owned, label.as_ptr()), Z_OK);
            assert!(z_internal_encoding_check(&owned));

            let mut rendered = crate::abi::z_owned_string_t::null_value();
            z_encoding_to_string(z_encoding_loan(&owned), &mut rendered);
            let loaned = crate::string::z_string_loan(&rendered);
            let text = std::slice::from_raw_parts(
                crate::string::z_string_data(loaned).cast::<u8>(),
                crate::string::z_string_len(loaned),
            );
            assert_eq!(std::str::from_utf8(text).unwrap(), "text/plain;utf8");
            crate::string::z_string_drop(&mut *(&mut rendered as *mut _ as *mut _));

            z_encoding_drop(&mut *(&mut owned as *mut _ as *mut z_moved_encoding_t));
            assert!(!z_internal_encoding_check(&owned));
        }
    }

    /// A cloned HEAP encoding survives the source being dropped — the clone owns
    /// its own label, so this is a use-after-free if the copy were by handle.
    #[test]
    fn a_clone_of_a_parsed_encoding_outlives_its_source() {
        // SAFETY: local values, valid for the calls.
        unsafe {
            let mut src = z_owned_encoding_t::null_value();
            let label = std::ffi::CString::new("application/json;v1").unwrap();
            assert_eq!(z_encoding_from_str(&mut src, label.as_ptr()), Z_OK);

            let mut copy = z_owned_encoding_t::null_value();
            z_encoding_clone(&mut copy, z_encoding_loan(&src));
            z_encoding_drop(&mut *(&mut src as *mut _ as *mut z_moved_encoding_t));

            assert_eq!(
                encoding_label(z_encoding_loan(&copy)).as_deref(),
                Some("application/json;v1")
            );
            z_encoding_drop(&mut *(&mut copy as *mut _ as *mut z_moved_encoding_t));
        }
    }

    /// Setting a schema on a CONSTANT must not rewrite the process-global the
    /// constant points at — the whole reason `set_schema` writes a new state.
    #[test]
    fn setting_a_schema_on_a_clone_of_a_constant_leaves_the_constant_alone() {
        // SAFETY: local values, valid for the calls.
        unsafe {
            let mut owned = z_owned_encoding_t::null_value();
            z_encoding_clone(&mut owned, z_encoding_text_plain());
            let schema = std::ffi::CString::new("utf8").unwrap();
            assert_eq!(
                z_encoding_set_schema_from_str(z_encoding_loan_mut(&mut owned), schema.as_ptr()),
                Z_OK
            );
            assert_eq!(
                encoding_label(z_encoding_loan(&owned)).as_deref(),
                Some("text/plain;utf8")
            );
            // The constant itself is untouched.
            assert_eq!(
                encoding_label(z_encoding_text_plain()).as_deref(),
                Some("text/plain")
            );
            z_encoding_drop(&mut *(&mut owned as *mut _ as *mut z_moved_encoding_t));
        }
    }

    /// zenoh-c's contract for a schema or a label that is not UTF-8: the
    /// setters refuse it with `Z_EINVAL` and leave the encoding as it was, and
    /// an encoding that arrived with such a schema renders it as zenoh does
    /// (`zenoh/src/api/encoding.rs` @ `std::str::from_utf8(schema).unwrap_or("unknown(non-utf8)")`).
    #[test]
    fn a_schema_that_is_not_utf8_is_refused_by_the_setters_and_rendered_as_zenoh_renders_it() {
        let raw: &[u8] = &[0xFF, 0xFE, b'x'];
        // SAFETY: local values, valid for the calls.
        unsafe {
            let mut owned = z_owned_encoding_t::null_value();
            z_encoding_clone(&mut owned, z_encoding_text_plain());
            assert_eq!(
                z_encoding_set_schema_from_substr(
                    z_encoding_loan_mut(&mut owned),
                    raw.as_ptr().cast(),
                    raw.len()
                ),
                Z_EINVAL
            );
            assert_eq!(
                encoding_label(z_encoding_loan(&owned)).as_deref(),
                Some("text/plain")
            );
            z_encoding_drop(&mut *(&mut owned as *mut _ as *mut z_moved_encoding_t));

            let mut parsed = z_owned_encoding_t::null_value();
            assert_eq!(
                z_encoding_from_substr(&mut parsed, raw.as_ptr().cast(), raw.len()),
                Z_EINVAL
            );
            z_encoding_drop(&mut *(&mut parsed as *mut _ as *mut z_moved_encoding_t));
        }
        // What arrives is read by the session's receive, and a marshal lends it as it holds it.
        {
            let arrived = wz_session_core::encoding_hint::hint_from_schema_bytes(4, raw);
            let loaned =
                z_loaned_encoding_t::from_handle(&arrived as *const EncodingHint as *mut c_void);
            // SAFETY: `loaned` points at `arrived`, live for the call.
            assert_eq!(
                unsafe { encoding_label(&loaned) }.as_deref(),
                Some("text/plain;unknown(non-utf8)")
            );
        }
    }

    /// Equality is over the WIRE projection, in the ZENOH-C dialect: the
    /// prefix lookup is EXACT, so `text/pla` is its own unknown encoding
    /// rather than an alias for `text/plain`. The sibling pico ABI answers
    /// the other way and is right to — see
    /// [`wz_session_core::encoding_hint::EncodingDialect`].
    #[test]
    fn equality_compares_the_wire_projection_under_the_zenoh_c_dialect() {
        // SAFETY: local values, valid for the calls.
        unsafe {
            let mut prefix = z_owned_encoding_t::null_value();
            let text = std::ffi::CString::new("text/pla").unwrap();
            assert_eq!(z_encoding_from_str(&mut prefix, text.as_ptr()), Z_OK);
            assert!(!z_encoding_equals(
                z_encoding_loan(&prefix),
                z_encoding_text_plain()
            ));

            let mut exact = z_owned_encoding_t::null_value();
            let full = std::ffi::CString::new("text/plain").unwrap();
            assert_eq!(z_encoding_from_str(&mut exact, full.as_ptr()), Z_OK);
            assert!(z_encoding_equals(
                z_encoding_loan(&exact),
                z_encoding_text_plain()
            ));
            assert!(!z_encoding_equals(
                z_encoding_loan(&exact),
                z_encoding_application_json()
            ));
            z_encoding_drop(&mut *(&mut exact as *mut _ as *mut z_moved_encoding_t));
            z_encoding_drop(&mut *(&mut prefix as *mut _ as *mut z_moved_encoding_t));
        }
    }

    /// An encoding of an id the table does not name holds the whole label as its schema, and the
    /// internal accessor hands that schema out as upstream's does (`src/encoding.rs` @
    /// `schema_ptr: s.as_ptr(),`), so the round trip through `from_data` reproduces it. Turned
    /// red by an accessor that reads the schema off a rendering of the label.
    #[test]
    fn the_internal_data_pair_of_an_unknown_label_is_its_whole_label() {
        // SAFETY: local values, valid for the calls.
        unsafe {
            let mut owned = z_owned_encoding_t::null_value();
            let label = std::ffi::CString::new("my/own;x").unwrap();
            assert_eq!(z_encoding_from_str(&mut owned, label.as_ptr()), Z_OK);

            let data = zc_internal_encoding_get_data(z_encoding_loan(&owned));
            assert_eq!(data.id, wz_codecs::encoding_ids::ENCODING_ID_UNKNOWN);
            assert_eq!(
                std::slice::from_raw_parts(data.schema_ptr, data.schema_len),
                b"my/own;x"
            );

            let mut rebuilt = z_owned_encoding_t::null_value();
            zc_internal_encoding_from_data(&mut rebuilt, data);
            assert_eq!(
                encoding_label(z_encoding_loan(&rebuilt)).as_deref(),
                Some("my/own;x")
            );
            z_encoding_drop(&mut *(&mut rebuilt as *mut _ as *mut z_moved_encoding_t));
            z_encoding_drop(&mut *(&mut owned as *mut _ as *mut z_moved_encoding_t));
        }
    }

    /// The internal `(id, schema)` accessor agrees with the label, and the
    /// round trip through `from_data` reproduces it.
    #[test]
    fn the_internal_data_pair_round_trips() {
        // SAFETY: local values, valid for the calls.
        unsafe {
            let mut owned = z_owned_encoding_t::null_value();
            let label = std::ffi::CString::new("application/cbor;v2").unwrap();
            assert_eq!(z_encoding_from_str(&mut owned, label.as_ptr()), Z_OK);

            let data = zc_internal_encoding_get_data(z_encoding_loan(&owned));
            assert_eq!(data.id, 8);
            assert_eq!(
                std::str::from_utf8(std::slice::from_raw_parts(data.schema_ptr, data.schema_len))
                    .unwrap(),
                "v2"
            );

            let mut rebuilt = z_owned_encoding_t::null_value();
            zc_internal_encoding_from_data(&mut rebuilt, data);
            assert_eq!(
                encoding_label(z_encoding_loan(&rebuilt)).as_deref(),
                Some("application/cbor;v2")
            );
            z_encoding_drop(&mut *(&mut rebuilt as *mut _ as *mut z_moved_encoding_t));
            z_encoding_drop(&mut *(&mut owned as *mut _ as *mut z_moved_encoding_t));
        }
    }
}
