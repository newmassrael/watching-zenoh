// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that read a `.proto` schema a person supplies:
//! `wz_dissect_proto_messages`, `_describe`, `_encode`,
//! `wz_dissect_declarations_from_proto`, and the doors that build a
//! message in steps, `wz_dissect_proto_schema_open`, `_plan_make` and
//! `_plan_write`, all over the same files.
//!
//! Input: the root file's index (one byte; one past the last file is asked
//! too), then texts each to a NUL: the root message, the values (JSON), the
//! key pattern, and then up to eight files as a name and a text each.

#![no_main]

use std::ffi::CString;

use libfuzzer_sys::fuzz_target;
use wz_capi_dissect::*;
use wz_fuzz::{string_door, Reader};

const MAX_FILES: usize = 8;

fuzz_target!(|data: &[u8]| {
    let mut r = Reader::new(data);
    let root_pick = usize::from(r.u8());
    let root_message = r.c_field();
    let values = r.c_field();
    let key_pattern = r.c_field();
    let mut names: Vec<CString> = Vec::new();
    let mut texts: Vec<&[u8]> = Vec::new();
    while !r.is_empty() && names.len() < MAX_FILES {
        names.push(r.c_field());
        texts.push(r.field());
    }
    let files: Vec<WzDissectProtoFile> = names
        .iter()
        .zip(&texts)
        .map(|(name, text)| WzDissectProtoFile {
            struct_size: core::mem::size_of::<WzDissectProtoFile>(),
            name: name.as_ptr(),
            text: text.as_ptr(),
            text_len: text.len(),
        })
        .collect();
    let (f, count) = (files.as_ptr(), files.len());
    let root_file = root_pick % (count + 1);
    let (root, vals, key) = (root_message.as_ptr(), values.as_ptr(), key_pattern.as_ptr());

    // SAFETY (every call): `f` points at `count` files whose names are
    // NUL-terminated and whose texts are readable for their lengths, all alive
    // for the call; every other string is NUL-terminated; `o` is writable.
    string_door("proto_messages", |o| unsafe {
        wz_dissect_proto_messages(f, count, o)
    });
    string_door("proto_describe", |o| unsafe {
        wz_dissect_proto_describe(root, f, count, root_file, o)
    });
    string_door("proto_encode", |o| unsafe {
        wz_dissect_proto_encode(root, f, count, root_file, vals, o)
    });
    // The same message in steps, two runs of the input lent to it: with a schema or a
    // plan there is no refusal, and what is planned is what is written.
    let lent = [
        WzDissectBytes {
            struct_size: core::mem::size_of::<WzDissectBytes>(),
            bytes: data.as_ptr(),
            len: data.len(),
        },
        WzDissectBytes {
            struct_size: core::mem::size_of::<WzDissectBytes>(),
            bytes: core::ptr::null(),
            len: 0,
        },
    ];
    let mut schema = core::ptr::null_mut();
    let mut refusal = core::ptr::null_mut();
    // SAFETY: as for the calls above, and the out pointers are locals.
    let rc =
        unsafe { wz_dissect_proto_schema_open(f, count, root_file, &mut schema, &mut refusal) };
    assert_eq!(rc == WZ_DISSECT_OK, schema.is_null() != refusal.is_null());
    // SAFETY: a refusal is this library's string; null is a no-op.
    unsafe { wz_dissect_string_free(refusal) };
    for lent_count in [0, 1, 2] {
        if schema.is_null() {
            break;
        }
        let mut plan = core::ptr::null_mut();
        let mut refusal = core::ptr::null_mut();
        let (mut length, mut needed) = (0, 0);
        // SAFETY: `schema` is open and `lent` outlives the plan, which is written
        // into a buffer of its length and closed here.
        unsafe {
            let rc = wz_dissect_proto_plan_make(
                schema,
                root,
                vals,
                lent.as_ptr(),
                lent_count,
                &mut plan,
                &mut length,
                &mut refusal,
            );
            assert_eq!(rc == WZ_DISSECT_OK, plan.is_null() != refusal.is_null());
            if !plan.is_null() {
                let mut out = vec![0; length];
                let rc = wz_dissect_proto_plan_write(plan, out.as_mut_ptr(), length, &mut needed);
                assert_eq!((rc, needed), (WZ_DISSECT_OK, length));
            }
            wz_dissect_proto_plan_close(plan);
            wz_dissect_string_free(refusal);
        }
    }
    // SAFETY: the plans made from it are closed, and it is not used again.
    unsafe { wz_dissect_proto_schema_close(schema) };
    // The pair as asked, the pair again, and one whose two texts are the other's:
    // a key declared twice and a name that is no message take paths of their own.
    let pairs = [
        WzDissectProtoBinding {
            struct_size: core::mem::size_of::<WzDissectProtoBinding>(),
            key_pattern: key,
            root_message: root,
        },
        WzDissectProtoBinding {
            struct_size: core::mem::size_of::<WzDissectProtoBinding>(),
            key_pattern: key,
            root_message: root,
        },
        WzDissectProtoBinding {
            struct_size: core::mem::size_of::<WzDissectProtoBinding>(),
            key_pattern: root,
            root_message: key,
        },
    ];
    for asked in [0, 1, pairs.len()] {
        string_door("declarations_from_proto", |o| unsafe {
            wz_dissect_declarations_from_proto(pairs.as_ptr(), asked, f, count, root_file, o)
        });
    }
});
