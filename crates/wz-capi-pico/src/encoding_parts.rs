// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_encoding_get_parts`: an encoding read as its id, its text and its schema, apart and in
//! place.
//!
//! zenoh-pico renders an encoding only as an owned string `id;schema`
//! (`vendor/zenoh-pico/src/api/encoding.c` @
//! `z_result_t z_encoding_to_string(const z_loaned_encoding_t *encoding, z_owned_string_t *s) {`),
//! which a program without a heap cannot take. This door writes the parts where they already lie:
//! the text of the id in the table the library renders encodings from, which is static, and the
//! schema in the encoding itself, valid while the encoding is. Nothing is allocated or copied.
//! A door wz has and zenoh-pico does not, so it is `zext_*`, declared in `zext.h`, in a build with
//! the `encoding-parts` capability.
//!
//! Past the base the door also reads the encoding as the text it was made from: zenoh-pico keeps a
//! text whose MIME its table does not name whole, as the default id's schema
//! (`vendor/zenoh-pico/src/api/encoding.c` @ `// By default store the string as schema`), so the
//! default id's schema is split at its first `;` as zenoh-pico splits a text it does name.

use core::ffi::c_char;

use wz_codecs::encoding_ids::{ENCODING_ID_DEFAULT, ENCODING_NAMES};

use crate::encoding::{encoding_held, z_loaned_encoding_t};
use crate::result::{ZResult, Z_OK};
use crate::sized::{Out, SizedOut};

/// An encoding's parts, as the door writes them into the program's struct.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_encoding_parts_t {
    /// The size of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// The encoding's id.
    pub id: u16,
    /// Zero, written so; with `id` it fills the word before `mime` on every target.
    pub reserved: [u8; 6],
    /// The id's text in the library's table, static and not NUL-terminated; null for an id the
    /// table does not name.
    pub mime: *const c_char,
    /// The bytes of `mime`; 0 when it is null.
    pub mime_len: usize,
    /// Where the encoding's schema lies, valid while the encoding is; null for none.
    pub schema: *const u8,
    /// The bytes of `schema`; 0 when it is null.
    pub schema_len: usize,
    /// The MIME of the text the encoding was made from: the default id's schema up to its first
    /// `;`, `mime` for every other encoding; null when empty.
    pub text_mime: *const c_char,
    /// The bytes of `text_mime`; 0 when it is null.
    pub text_mime_len: usize,
    /// That text's schema: the default id's schema past its first `;`, `schema` for every other
    /// encoding; null when empty.
    pub text_schema: *const u8,
    /// The bytes of `text_schema`; 0 when it is null.
    pub text_schema_len: usize,
}

// No byte the C struct leaves to padding, on a target of either word.
const _: () = {
    use core::mem::{offset_of, size_of};
    // Stated whole for each word size: an offset added up is arithmetic the crate denies.
    let wide = size_of::<usize>() == 8;
    assert!(offset_of!(zext_encoding_parts_t, id) == if wide { 8 } else { 4 });
    assert!(offset_of!(zext_encoding_parts_t, reserved) == if wide { 10 } else { 6 });
    assert!(offset_of!(zext_encoding_parts_t, mime) == if wide { 16 } else { 12 });
    assert!(offset_of!(zext_encoding_parts_t, text_mime) == if wide { 48 } else { 28 });
    assert!(size_of::<zext_encoding_parts_t>() == if wide { 80 } else { 44 });
};

// SAFETY: `#[repr(C)]`, `struct_size` first; the struct took its size when it was made, and the text
// members were added past it.
unsafe impl SizedOut for zext_encoding_parts_t {
    const BASE: usize = core::mem::offset_of!(Self, text_mime);
}

/// A run of bytes as the door writes it: its start and length, null and 0 when empty.
fn run(bytes: &[u8]) -> (*const u8, usize) {
    if bytes.is_empty() {
        (core::ptr::null(), 0)
    } else {
        (bytes.as_ptr(), bytes.len())
    }
}

/// The parts of the encoding whose packed wire word is `packed_id` (`(id << 1) | has_schema`) and
/// whose schema is `schema`; an empty schema is none, as the encoding's text renders it.
pub(crate) fn parts_of(packed_id: u32, schema: Option<&[u8]>) -> zext_encoding_parts_t {
    // A packed word holds a 16-bit id above its flag; one past it names no id the table has.
    let id = u16::try_from(packed_id >> 1).unwrap_or(u16::MAX);
    let (mime, mime_len) = ENCODING_NAMES
        .get(usize::from(id))
        .map_or((core::ptr::null(), 0), |text| {
            (text.as_ptr().cast::<c_char>(), text.len())
        });
    let held = schema.unwrap_or_default();
    let (schema, schema_len) = run(held);
    // The default id with a schema holds a text whose MIME the table does not name, whole; any other
    // encoding is its own text's parts already.
    let ((text_mime, text_mime_len), (text_schema, text_schema_len)) =
        if id == ENCODING_ID_DEFAULT && !held.is_empty() {
            let mut halves = held.splitn(2, |byte| *byte == b';');
            let before = halves.next().unwrap_or_default();
            let after = halves.next().unwrap_or_default();
            let (at, len) = run(before);
            ((at.cast::<c_char>(), len), run(after))
        } else {
            ((mime, mime_len), (schema, schema_len))
        };
    zext_encoding_parts_t {
        struct_size: 0,
        id,
        reserved: [0; 6],
        mime,
        mime_len,
        schema,
        schema_len,
        text_mime,
        text_mime_len,
        text_schema,
        text_schema_len,
    }
}

/// Write the parts of `encoding` into `out`: its id, the id's text in the library's table (null
/// for an id it does not name) and its schema where the encoding holds it (null for none). A null
/// encoding reads as the default it is taken for, `zenoh/bytes` with no schema, as
/// `z_encoding_to_string` renders it. `Z_OK`; `Z_ERR_NULL` for a null `out`; `Z_EINVAL` for a
/// `struct_size` short of its base, and for a schema a held sample or a cached reply lends in
/// pieces, which lies in no one place this door could name (`z_encoding_to_string` copies it),
/// nothing written.
///
/// # Safety
/// `encoding` is null or a live loaned encoding; `out` is null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_encoding_get_parts(
    encoding: *const z_loaned_encoding_t,
    out: *mut zext_encoding_parts_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        // SAFETY: the caller's: a live loan or null.
        let parts = match unsafe { encoding_held(encoding) } {
            // A schema in pieces has no one place to name, as the contiguous view of a payload in
            // pieces is refused.
            Some(held) if held.schema_in_pieces() => {
                return crate::result::Z_EINVAL;
            }
            Some(held) => {
                let view = held.view();
                parts_of(view.packed_id, view.schema)
            }
            None => parts_of(u32::from(ENCODING_ID_DEFAULT) << 1, None),
        };
        out.put(&parts);
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::{
        encoding_view, store_encoding, z_encoding_drop, z_encoding_from_str, z_encoding_loan,
        z_encoding_move, z_owned_encoding_t,
    };
    use crate::result::{Z_EINVAL, Z_ERR_NULL};
    use wz_session_core::sample::EncodingRef;

    fn text(at: *const c_char, len: usize) -> &'static [u8] {
        assert!(!at.is_null());
        // SAFETY: a text the door pointed at, static or the test's live encoding's.
        unsafe { core::slice::from_raw_parts(at.cast::<u8>(), len) }
    }

    fn empty() -> zext_encoding_parts_t {
        zext_encoding_parts_t {
            struct_size: core::mem::size_of::<zext_encoding_parts_t>(),
            id: 0xA5A5,
            reserved: [0xA5; 6],
            mime: core::ptr::null(),
            mime_len: 0,
            schema: core::ptr::null(),
            schema_len: 0,
            text_mime: core::ptr::null(),
            text_mime_len: 0xA5,
            text_schema: core::ptr::null(),
            text_schema_len: 0xA5,
        }
    }

    /// An encoding with a schema reads as its id, the id's text and its schema, the schema where the
    /// encoding holds it. Turned red by a door that copies the schema or reads the text off the
    /// rendering.
    #[test]
    fn an_encoding_reads_as_its_id_its_text_and_its_schema_in_place() {
        let mut owned = z_owned_encoding_t::null_value();
        let mut out = empty();
        // SAFETY: live locals, the encoding dropped once below.
        unsafe {
            assert_eq!(
                z_encoding_from_str(&mut owned, c"text/plain;utf8".as_ptr()),
                Z_OK
            );
            assert_eq!(
                zext_encoding_get_parts(z_encoding_loan(&owned), &mut out),
                Z_OK
            );
            let held = encoding_view(z_encoding_loan(&owned)).expect("made");
            assert_eq!(
                out.struct_size,
                core::mem::size_of::<zext_encoding_parts_t>()
            );
            assert_eq!(u32::from(out.id), held.packed_id >> 1);
            assert_eq!(text(out.mime, out.mime_len), b"text/plain");
            assert_eq!(text(out.schema.cast(), out.schema_len), b"utf8");
            assert_eq!(
                out.schema,
                held.schema.expect("a schema").as_ptr(),
                "the schema is read where the encoding holds it"
            );
            z_encoding_drop(z_encoding_move(&mut owned));
        }
    }

    /// A well-known constant, whose handle is a mark and no state, reads as its id and its text with
    /// no schema. Turned red by a door that reads a mark as the address of a state, or a constant
    /// read as the null encoding's default.
    #[test]
    fn a_constant_reads_as_its_id_with_no_schema() {
        let mut out = empty();
        // SAFETY: a `'static` constant and a live local.
        unsafe {
            assert_eq!(
                zext_encoding_get_parts(crate::encoding::z_encoding_text_plain(), &mut out),
                Z_OK
            );
        }
        assert_eq!(out.id, 4);
        assert_eq!(text(out.mime, out.mime_len), b"text/plain");
        assert!(out.schema.is_null());
        assert_eq!(out.schema_len, 0);
    }

    /// A null encoding reads as the default, with no schema; a null `out` is refused. Turned red
    /// by a null encoding read as anything but `zenoh/bytes`.
    #[test]
    fn a_null_encoding_reads_as_the_default() {
        let mut out = empty();
        // SAFETY: a null encoding and a live local.
        unsafe {
            assert_eq!(zext_encoding_get_parts(core::ptr::null(), &mut out), Z_OK);
            assert_eq!(out.id, ENCODING_ID_DEFAULT);
            assert_eq!(text(out.mime, out.mime_len), b"zenoh/bytes");
            assert!(out.schema.is_null());
            assert_eq!(out.schema_len, 0);
            assert_eq!(
                zext_encoding_get_parts(core::ptr::null(), core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
    }

    /// An id the table does not name keeps its number and has no text; an empty schema is none.
    /// Turned red by an id read off the table, or by a text pointer past the table's end.
    #[test]
    fn an_id_past_the_table_reads_with_no_text() {
        let unlisted = u16::try_from(ENCODING_NAMES.len()).expect("the ids fit") + 7;
        let mut owned = z_owned_encoding_t::null_value();
        let mut out = empty();
        // SAFETY: live locals, the encoding dropped once below.
        unsafe {
            assert_eq!(
                store_encoding(
                    &mut owned,
                    EncodingRef {
                        packed_id: u32::from(unlisted) << 1,
                        schema: None,
                    }
                ),
                Z_OK
            );
            assert_eq!(
                zext_encoding_get_parts(z_encoding_loan(&owned), &mut out),
                Z_OK
            );
            assert_eq!(out.id, unlisted);
            assert!(out.mime.is_null());
            assert_eq!(out.mime_len, 0);
            z_encoding_drop(z_encoding_move(&mut owned));
        }
        let parts = parts_of((3 << 1) | 1, Some(&[]));
        assert!(parts.schema.is_null(), "an empty schema is none");
        assert_eq!(parts.schema_len, 0);
    }

    /// A text whose MIME the table does not name is kept whole as the default id's schema, and
    /// reads back as its MIME and its schema split at the first `;`, in place; a text with no `;`
    /// is all MIME. Turned red by a split at the last `;`, or by text members copied off the
    /// schema rather than pointing into it.
    #[test]
    fn a_text_the_table_does_not_name_reads_back_as_its_mime_and_schema() {
        for (made, mime, schema) in [
            (
                c"custom/x;v1;extra",
                &b"custom/x"[..],
                Some(&b"v1;extra"[..]),
            ),
            (c"custom/x", &b"custom/x"[..], None),
            (c"custom/x;", &b"custom/x"[..], None),
        ] {
            let mut owned = z_owned_encoding_t::null_value();
            let mut out = empty();
            // SAFETY: live locals, the encoding dropped once below.
            unsafe {
                assert_eq!(z_encoding_from_str(&mut owned, made.as_ptr()), Z_OK);
                assert_eq!(
                    zext_encoding_get_parts(z_encoding_loan(&owned), &mut out),
                    Z_OK
                );
                assert_eq!(
                    out.id, ENCODING_ID_DEFAULT,
                    "{made:?} is kept as the default id"
                );
                assert_eq!(text(out.mime, out.mime_len), b"zenoh/bytes");
                assert_eq!(text(out.text_mime, out.text_mime_len), mime, "{made:?}");
                assert_eq!(out.text_mime.cast::<u8>(), out.schema, "{made:?} in place");
                match schema {
                    Some(schema) => {
                        assert_eq!(text(out.text_schema.cast(), out.text_schema_len), schema)
                    }
                    None => {
                        assert!(out.text_schema.is_null(), "{made:?}");
                        assert_eq!(out.text_schema_len, 0);
                    }
                }
                z_encoding_drop(z_encoding_move(&mut owned));
            }
        }
    }

    /// An encoding whose id the table names reads its text members as its parts. Turned red by a
    /// split applied to every schema.
    #[test]
    fn a_named_encoding_reads_its_text_members_as_its_parts() {
        let mut owned = z_owned_encoding_t::null_value();
        let mut out = empty();
        // SAFETY: live locals, the encoding dropped once below.
        unsafe {
            assert_eq!(
                z_encoding_from_str(&mut owned, c"text/plain;a;b".as_ptr()),
                Z_OK
            );
            assert_eq!(
                zext_encoding_get_parts(z_encoding_loan(&owned), &mut out),
                Z_OK
            );
            assert_eq!(text(out.text_mime, out.text_mime_len), b"text/plain");
            assert_eq!(
                (out.text_schema, out.text_schema_len),
                (out.schema, out.schema_len)
            );
            assert_eq!(text(out.text_schema.cast(), out.text_schema_len), b"a;b");
            z_encoding_drop(z_encoding_move(&mut owned));
        }
        // SAFETY: a null encoding and a live local.
        unsafe {
            assert_eq!(zext_encoding_get_parts(core::ptr::null(), &mut out), Z_OK);
        }
        assert_eq!(text(out.text_mime, out.text_mime_len), b"zenoh/bytes");
        assert!(out.text_schema.is_null());
    }

    /// A program built before the text members hands a struct that ends at `schema_len`, and is
    /// written no further. Turned red by a base that counts the text members.
    #[test]
    fn a_struct_that_ends_at_the_schema_is_written_no_further() {
        let mut out = empty();
        out.struct_size = core::mem::offset_of!(zext_encoding_parts_t, text_mime);
        // SAFETY: a null encoding and a live local of more bytes than its size.
        unsafe {
            assert_eq!(zext_encoding_get_parts(core::ptr::null(), &mut out), Z_OK);
        }
        assert_eq!(
            out.struct_size,
            core::mem::offset_of!(zext_encoding_parts_t, text_mime)
        );
        assert_eq!(text(out.mime, out.mime_len), b"zenoh/bytes");
        assert!(out.text_mime.is_null());
        assert_eq!((out.text_mime_len, out.text_schema_len), (0xA5, 0xA5));
    }

    /// A struct a byte short of its base is refused untouched. Turned red by a door that writes
    /// before it reads the size.
    #[test]
    fn a_short_struct_is_refused() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_encoding_parts_t, _>(
            |at| {
                // SAFETY: `at` is a live struct of this build's size.
                unsafe { zext_encoding_get_parts(core::ptr::null(), at) }
            },
            Z_EINVAL,
        );
    }
}
