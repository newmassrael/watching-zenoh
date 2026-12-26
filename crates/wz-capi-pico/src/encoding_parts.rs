// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_encoding_get_parts`: an encoding read as its id, its text and its schema, apart and in
//! place; and `zext_encoding_name`: the text of its id alone, a C string.
//!
//! zenoh-pico renders an encoding only as an owned string `id;schema`
//! (`vendor/zenoh-pico/src/api/encoding.c` @
//! `z_result_t z_encoding_to_string(const z_loaned_encoding_t *encoding, z_owned_string_t *s) {`),
//! which a program without a heap cannot take. This door writes the parts where they already lie:
//! the text of the id in the table the library renders encodings from, which is static, and the
//! schema in the encoding itself, valid while the encoding is. Nothing is allocated or copied.
//! Doors wz has and zenoh-pico does not, so they are `zext_*`, declared in `zext.h`, in a build with
//! the `encoding-parts` capability.
//!
//! Past the base the door also reads the encoding as the text it was made from: zenoh-pico keeps a
//! text whose MIME its table does not name whole, as the default id's schema
//! (`vendor/zenoh-pico/src/api/encoding.c` @ `// By default store the string as schema`), so the
//! default id's schema is split at its first `;` as zenoh-pico splits a text it does name. Where that
//! is, the encoding keeps from its making (`crate::encoding::split_of`), so the door walks no text.

use core::ffi::c_char;

use wz_codecs::encoding_ids::{ENCODING_ID_DEFAULT, ENCODING_NAMES};

use crate::encoding::{id_and_schema, split_of, z_loaned_encoding_t, Split};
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
    /// The id's text in the library's table, static; null for an id the table does not name.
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

/// The parts of the encoding of id `id` whose schema is `schema`, which splits at `split`, asked for a
/// schema that is split alone; an empty schema is none, as the encoding's text renders it. Its
/// `struct_size` is the whole struct's.
#[inline(always)]
pub(crate) fn parts_of(
    id: u32,
    schema: &[u8],
    split: impl FnOnce() -> Split,
) -> zext_encoding_parts_t {
    // A packed word holds a 16-bit id above its flag; one past it names no id the table has.
    let id = u16::try_from(id).unwrap_or(u16::MAX);
    let (mime, mime_len) = ENCODING_NAMES
        .bytes(usize::from(id))
        .map_or((core::ptr::null(), 0), |text| {
            (text.as_ptr().cast::<c_char>(), text.len())
        });
    let held = schema;
    let (schema, schema_len) = run(held);
    // The default id with a schema holds a text whose MIME the table does not name, whole; any other
    // encoding is its own text's parts already.
    let ((text_mime, text_mime_len), (text_schema, text_schema_len)) =
        if id == ENCODING_ID_DEFAULT && !held.is_empty() {
            let (before, from, after) = split().halves(held.len());
            // A half of no bytes has no place, which is not made: past the schema's end where the
            // separator is its last byte.
            let place = |len: usize, at: usize| match len {
                0 => core::ptr::null(),
                _ => held.as_ptr().wrapping_add(at),
            };
            (
                (place(before, 0).cast::<c_char>(), before),
                (place(after, from), after),
            )
        } else {
            ((mime, mime_len), (schema, schema_len))
        };
    zext_encoding_parts_t {
        struct_size: core::mem::size_of::<zext_encoding_parts_t>(),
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
        if let Some(whole) = unsafe { Out::whole(out) } {
            // SAFETY: the caller's: a live loan or null, which reads as the default id with no schema.
            let read = unsafe { id_and_schema(encoding) };
            let is_text = read.id == u32::from(ENCODING_ID_DEFAULT) && read.len != 0;
            if !is_text || read.split != Split::UNKNOWN {
                // SAFETY: the caller's loan, which outlives this.
                let parts = parts_of(read.id, unsafe { read.schema() }, || read.split);
                // SAFETY: the caller's: a struct of this build's size, at any address.
                unsafe { whole.write_unaligned(parts) };
                return Z_OK;
            }
        }
        // SAFETY: the caller's.
        unsafe { parts_past_the_whole(encoding, out) }
    })
}

/// [`zext_encoding_get_parts`] into a struct that is not this build's size, and of a text kept whole
/// whose split nobody looked for. Out of line, and the last thing the door does: a door that writes a
/// struct of its own size saves no register and makes no struct on the stack for it.
///
/// # Safety
/// As [`zext_encoding_get_parts`]'s.
#[cold]
#[inline(never)]
unsafe fn parts_past_the_whole(
    encoding: *const z_loaned_encoding_t,
    out: *mut zext_encoding_parts_t,
) -> ZResult {
    // SAFETY: the caller's.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => return code,
    };
    // SAFETY: the caller's; the schema is read while the loan lives.
    let (read, schema) = unsafe {
        let read = id_and_schema(encoding);
        let schema = read.schema();
        (read, schema)
    };
    out.put(&parts_of(read.id, schema, || match read.split {
        // SAFETY: an encoding with a schema is a live loan, and this is its schema.
        Split::UNKNOWN => unsafe { split_of(encoding, schema) },
        split => split,
    }));
    Z_OK
}

/// The text of the id of `encoding` in the library's table, a static C string: what
/// `zext_encoding_get_parts` writes as `mime`, for a program that reads the text alone. Null for an
/// id the table does not name. An encoding a program made none of reads `zenoh/bytes`, the default it
/// is taken for, and so does one of a text whose MIME the table does not name, whose own MIME is
/// `zext_encoding_parts_t::text_mime`. Nothing is asked of `encoding`: it is not null.
///
/// # Safety
/// `encoding` is a live loaned encoding, and not null.
#[no_mangle]
pub unsafe extern "C" fn zext_encoding_name(encoding: *const z_loaned_encoding_t) -> *const c_char {
    // SAFETY: the caller's: a live loan. Taken as a reference, it is not asked whether it is null.
    let read = unsafe { id_and_schema(&*encoding) };
    usize::try_from(read.id)
        .ok()
        .and_then(|id| ENCODING_NAMES.text_from(id))
        .map_or(core::ptr::null(), |text| text.as_ptr().cast())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::{
        encoding_view, store_encoding, z_encoding_drop, z_encoding_from_str,
        z_encoding_from_substr, z_encoding_loan, z_encoding_loan_mut, z_encoding_move,
        z_encoding_set_schema_from_substr, z_owned_encoding_t, EncodingState,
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
        let parts = parts_of(3, &[], || unreachable!("a schema of none is not split"));
        assert!(parts.schema.is_null(), "an empty schema is none");
        assert_eq!(parts.schema_len, 0);
    }

    /// The name of an encoding is its id's text, a C string, whatever holds the encoding: a constant,
    /// one with a schema in its own words, one past them, and the null one, which is the default. An id
    /// the table does not name has none. Turned red by a name read off the text of the id before or
    /// after it, or by a text that does not end where the name does.
    #[test]
    fn an_encodings_name_is_the_text_of_its_id() {
        // SAFETY: a name the door gave.
        let name = |encoding: *const z_loaned_encoding_t| unsafe {
            core::ffi::CStr::from_ptr(zext_encoding_name(encoding)).to_bytes()
        };
        assert_eq!(
            name(crate::encoding::z_encoding_text_plain()),
            b"text/plain"
        );
        assert_eq!(name(crate::encoding::z_encoding_video_vp9()), b"video/vp9");
        assert_eq!(name(&z_loaned_encoding_t::unbound()), b"zenoh/bytes");
        for (made, read) in [
            (c"text/json;utf8", &b"text/json"[..]),
            (
                c"text/json;a schema longer than the words of an encoding hold",
                b"text/json",
            ),
            (c"custom/x;v1", b"zenoh/bytes"),
        ] {
            let mut owned = z_owned_encoding_t::null_value();
            // SAFETY: a live local, dropped once.
            unsafe {
                assert_eq!(z_encoding_from_str(&mut owned, made.as_ptr()), Z_OK);
                assert_eq!(name(z_encoding_loan(&owned)), read, "{made:?}");
                z_encoding_drop(z_encoding_move(&mut owned));
            }
        }
        let unlisted = u32::try_from(ENCODING_NAMES.len()).expect("the ids fit");
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local, whose encoding holds no slot.
        unsafe {
            let bare = EncodingRef {
                packed_id: unlisted << 1,
                schema: None,
            };
            assert_eq!(store_encoding(&mut owned, bare), Z_OK);
            assert!(zext_encoding_name(z_encoding_loan(&owned)).is_null());
        }
    }

    /// A text the table does not name splits at its first `;` whoever keeps where that is: the words
    /// of the encoding, its slot, and a message's state, which looked at no byte until the first ask
    /// and keeps what that found; and a schema set apart from the text splits by its own. Turned red
    /// by a split kept past a set of another schema, or one kept a byte off.
    #[test]
    fn a_split_is_read_the_same_from_every_holder() {
        const SHORT: &[u8] = b"custom/x;v1;y";
        const LONG: &[u8] = b"custom/a-name-longer-than-the-words-of-an-encoding;v1;y";
        let halves = |encoding: *const z_loaned_encoding_t| {
            let mut out = empty();
            // SAFETY: a live loan and a live local; the halves are the encoding's own bytes.
            unsafe {
                assert_eq!(zext_encoding_get_parts(encoding, &mut out), Z_OK);
                let rest = core::slice::from_raw_parts(out.text_schema, out.text_schema_len);
                (
                    text(out.text_mime, out.text_mime_len).to_vec(),
                    rest.to_vec(),
                )
            }
        };
        let read = |whole: &[u8]| {
            let at = whole.iter().position(|byte| *byte == b';').expect("split");
            (whole[..at].to_vec(), whole[at + 1..].to_vec())
        };
        for whole in [SHORT, LONG] {
            // SAFETY: live locals, each dropped once; the state is dropped before the text it reads.
            unsafe {
                let mut owned = z_owned_encoding_t::null_value();
                let made = z_encoding_from_substr(&mut owned, whole.as_ptr().cast(), whole.len());
                assert_eq!(made, Z_OK);
                assert_eq!(halves(z_encoding_loan(&owned)), read(whole));

                let state = EncodingState::lent(1, Some(whole));
                let mut lent = z_loaned_encoding_t::unbound();
                lent.handle = core::ptr::from_ref(&state).cast_mut().cast();
                assert_eq!(halves(&lent), read(whole), "looked for");
                assert_eq!(halves(&lent), read(whole), "kept");

                for other in [&b"b;c"[..], LONG, b";", SHORT] {
                    let set = z_encoding_set_schema_from_substr(
                        z_encoding_loan_mut(&mut owned),
                        other.as_ptr().cast(),
                        other.len(),
                    );
                    assert_eq!(set, Z_OK);
                    let mut out = empty();
                    assert_eq!(
                        zext_encoding_get_parts(z_encoding_loan(&owned), &mut out),
                        Z_OK
                    );
                    let (mime, schema) = read(other);
                    assert_eq!(out.text_mime_len, mime.len());
                    assert_eq!(out.text_schema_len, schema.len());
                    assert_eq!(out.text_mime.is_null(), mime.is_empty());
                    if !mime.is_empty() {
                        assert_eq!(halves(z_encoding_loan(&owned)), (mime, schema));
                    }
                }
                z_encoding_drop(z_encoding_move(&mut owned));
            }
        }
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
