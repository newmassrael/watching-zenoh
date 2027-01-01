// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_dissect_proto_schema_open`, `wz_dissect_proto_plan_make` and
//! `wz_dissect_proto_plan_write` across the boundary.
//!
//! Which bytes a message is, and what is refused where, is held in `wz-capture`
//! (`proto_encode_tests`). Here is what the boundary adds: the handles, which of a
//! handle and a refusal comes back, the caller's bug as a code that writes nothing,
//! the lent pointers, and the buffer rule.

use super::*;

const SCHEMA: &str = r#"syntax = "proto3";
message M { int32 n = 1; bytes b = 2; map<string, bytes> m = 3; }
"#;

/// What an out pointer holds before a call, so that one left alone shows.
fn untouched<T>() -> *mut T {
    core::ptr::NonNull::dangling().as_ptr()
}

fn taken(text: *mut c_char) -> String {
    let owned = unsafe { std::ffi::CStr::from_ptr(text) }
        .to_str()
        .expect("UTF-8")
        .to_owned();
    unsafe { wz_dissect_string_free(text) };
    owned
}

fn file(text: &str) -> WzDissectProtoFile {
    WzDissectProtoFile {
        struct_size: core::mem::size_of::<WzDissectProtoFile>(),
        name: c"m.proto".as_ptr(),
        text: text.as_ptr(),
        text_len: text.len(),
    }
}

fn lend(bytes: &[u8]) -> WzDissectBytes {
    WzDissectBytes {
        struct_size: core::mem::size_of::<WzDissectBytes>(),
        bytes: bytes.as_ptr(),
        len: bytes.len(),
    }
}

/// The schema's handle, or the refusal; exactly one of the two.
fn open(text: &str) -> Result<*mut WzDissectProtoSchema, String> {
    let (mut schema, mut refusal) = (untouched(), untouched());
    let rc = unsafe { wz_dissect_proto_schema_open(&file(text), 1, 0, &mut schema, &mut refusal) };
    assert_eq!(rc, WZ_DISSECT_OK);
    assert_ne!(schema.is_null(), refusal.is_null());
    if refusal.is_null() {
        Ok(schema)
    } else {
        Err(taken(refusal))
    }
}

/// The plan's handle and its length, or the refusal; exactly one of the two.
fn make(
    schema: *const WzDissectProtoSchema,
    values: &str,
    lent: &[WzDissectBytes],
) -> Result<(*mut WzDissectProtoPlan, usize), String> {
    let values = CString::new(values).expect("no NUL");
    let (mut plan, mut refusal, mut length) = (untouched(), untouched(), usize::MAX);
    let rc = unsafe {
        wz_dissect_proto_plan_make(
            schema,
            c"M".as_ptr(),
            values.as_ptr(),
            if lent.is_empty() {
                core::ptr::null()
            } else {
                lent.as_ptr()
            },
            lent.len(),
            &mut plan,
            &mut length,
            &mut refusal,
        )
    };
    assert_eq!(rc, WZ_DISSECT_OK);
    assert_ne!(plan.is_null(), refusal.is_null());
    if refusal.is_null() {
        Ok((plan, length))
    } else {
        assert_eq!(length, 0, "a refusal has no length");
        Err(taken(refusal))
    }
}

fn written(plan: *const WzDissectProtoPlan) -> Vec<u8> {
    let mut needed = 0;
    let rc = unsafe { wz_dissect_proto_plan_write(plan, core::ptr::null_mut(), 0, &mut needed) };
    assert_eq!(rc, WZ_DISSECT_OK);
    let mut out = vec![0xEE; needed + 1];
    let rc = unsafe { wz_dissect_proto_plan_write(plan, out.as_mut_ptr(), needed, &mut needed) };
    assert_eq!(rc, WZ_DISSECT_OK);
    assert_eq!(out.pop(), Some(0xEE), "a byte past the length was written");
    out
}

/// What the one-call door answers for the same schema and values.
fn encoded(text: &str, values: &str) -> String {
    let values = CString::new(values).expect("no NUL");
    let mut out = core::ptr::null_mut();
    let rc = unsafe {
        wz_dissect_proto_encode(c"M".as_ptr(), &file(text), 1, 0, values.as_ptr(), &mut out)
    };
    assert_eq!(rc, WZ_DISSECT_OK);
    taken(out)
}

#[test]
fn a_plan_outlives_its_schema_and_writes_the_lent_bytes_as_they_are_then() {
    let schema = open(SCHEMA).expect("it reads");
    let mut lent = *b"abc";
    let entries = [WzDissectBytes {
        struct_size: core::mem::size_of::<WzDissectBytes>(),
        bytes: lent.as_mut_ptr(),
        len: lent.len(),
    }];
    let (plan, length) = make(schema, r#"{"n":1,"b":{"@lent":0}}"#, &entries).expect("planned");
    unsafe { wz_dissect_proto_schema_close(schema) };
    assert_eq!(length, 7);
    assert_eq!(written(plan), b"\x08\x01\x12\x03abc");
    // Through the pointer the plan holds: a new borrow of the array would end it.
    unsafe { entries[0].bytes.cast_mut().write(b'z') };
    assert_eq!(written(plan), b"\x08\x01\x12\x03zbc");
    unsafe { wz_dissect_proto_plan_close(plan) };
}

#[test]
fn a_short_buffer_is_told_the_length_and_left_alone() {
    let schema = open(SCHEMA).expect("it reads");
    let (plan, length) = make(schema, r#"{"b":{"@lent":0}}"#, &[lend(b"abc")]).expect("planned");
    let (mut out, mut needed) = ([0xEE; 5], 0);
    assert_eq!(length, out.len());
    let rc =
        unsafe { wz_dissect_proto_plan_write(plan, out.as_mut_ptr(), out.len() - 1, &mut needed) };
    assert_eq!((rc, needed, out), (WZ_DISSECT_OK, 5, [0xEE; 5]));
    unsafe {
        wz_dissect_proto_plan_close(plan);
        wz_dissect_proto_schema_close(schema);
    }
}

#[test]
fn a_refusal_is_the_document_of_the_one_call_door() {
    let broken = "syntax = \"proto3\"; message M { int32 n = 0; }";
    assert_eq!(open(broken).err(), Some(encoded(broken, "{}")));
    let schema = open(SCHEMA).expect("it reads");
    for values in [r#"{"n":"x"}"#, r#"{"n":"#, r#"{"b":"?"}"#] {
        let refusal = make(schema, values, &[]).expect_err(values);
        assert_eq!(refusal, encoded(SCHEMA, values), "{values}");
    }
    let unnamed = make(schema, "{}", &[lend(b"x")]).expect_err("nothing names it");
    assert!(unnamed.starts_with(&opening("proto_encode")), "{unnamed}");
    assert!(
        unnamed.contains(r#""ok":false,"values_path":"""#),
        "{unnamed}"
    );
    unsafe { wz_dissect_proto_schema_close(schema) };
}

#[test]
fn an_empty_loan_may_be_null() {
    let schema = open(SCHEMA).expect("it reads");
    let none = WzDissectBytes {
        struct_size: core::mem::size_of::<WzDissectBytes>(),
        bytes: core::ptr::null(),
        len: 0,
    };
    let (plan, _) = make(schema, r#"{"m":{"@lent":{"@lent":0}}}"#, &[none]).expect("planned");
    assert_eq!(written(plan), b"\x1a\x09\x0a\x05@lent\x12\x00");
    let (empty, length) = make(schema, "{}", &[]).expect("planned");
    assert_eq!((length, written(empty)), (0, Vec::new()));
    unsafe {
        wz_dissect_proto_plan_close(plan);
        wz_dissect_proto_plan_close(empty);
        wz_dissect_proto_schema_close(schema);
    }
}

#[test]
fn a_callers_bug_is_a_code_and_writes_nothing() {
    let schema = open(SCHEMA).expect("it reads");
    let given = file(SCHEMA);
    let twice = [given, given];
    let null_text = WzDissectProtoFile {
        struct_size: core::mem::size_of::<WzDissectProtoFile>(),
        text: core::ptr::null(),
        ..given
    };
    let (mut made, mut refusal) = (untouched(), untouched());
    for (files, count, root) in [
        (core::ptr::null(), 1, 0),
        (&given as *const _, 0, 0),
        (&given, 1, 1),
        (twice.as_ptr(), 2, 0),
        (&null_text, 1, 0),
    ] {
        let rc =
            unsafe { wz_dissect_proto_schema_open(files, count, root, &mut made, &mut refusal) };
        assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG);
    }
    unsafe {
        let null = core::ptr::null_mut();
        let rc = wz_dissect_proto_schema_open(&given, 1, 0, null, &mut refusal);
        assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG);
        let null = core::ptr::null_mut();
        let rc = wz_dissect_proto_schema_open(&given, 1, 0, &mut made, null);
        assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG);
    }
    assert_eq!((made, refusal), (untouched(), untouched()));

    let (mut plan, mut length) = (untouched(), usize::MAX);
    let null_entry = WzDissectBytes {
        struct_size: core::mem::size_of::<WzDissectBytes>(),
        bytes: core::ptr::null(),
        len: 1,
    };
    let none = core::ptr::null();
    let (root, values, bad) = (c"M".as_ptr(), c"{}".as_ptr(), c"\xff".as_ptr());
    for (schema, root, values, lent, count) in [
        (core::ptr::null(), root, values, none, 0),
        (schema.cast_const(), core::ptr::null(), values, none, 0),
        (schema, root, core::ptr::null(), none, 0),
        (schema, bad, values, none, 0),
        (schema, root, bad, none, 0),
        (schema, root, values, none, 1),
        (schema, root, values, &null_entry, 1),
    ] {
        let rc = unsafe {
            wz_dissect_proto_plan_make(
                schema,
                root,
                values,
                lent,
                count,
                &mut plan,
                &mut length,
                &mut refusal,
            )
        };
        assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG);
    }
    for missing in 0..3 {
        let rc = unsafe {
            wz_dissect_proto_plan_make(
                schema,
                root,
                values,
                none,
                0,
                if missing == 0 {
                    core::ptr::null_mut()
                } else {
                    &mut plan
                },
                if missing == 1 {
                    core::ptr::null_mut()
                } else {
                    &mut length
                },
                if missing == 2 {
                    core::ptr::null_mut()
                } else {
                    &mut refusal
                },
            )
        };
        assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG);
    }
    assert_eq!(
        (plan, length, refusal),
        (untouched(), usize::MAX, untouched())
    );

    let (plan, _) = make(schema, r#"{"n":1}"#, &[]).expect("planned");
    let (mut out, mut needed) = ([0xEE; 2], usize::MAX);
    unsafe {
        let rc = wz_dissect_proto_plan_write(core::ptr::null(), out.as_mut_ptr(), 2, &mut needed);
        assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG);
        let rc = wz_dissect_proto_plan_write(plan, core::ptr::null_mut(), 2, &mut needed);
        assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG);
        let rc = wz_dissect_proto_plan_write(plan, out.as_mut_ptr(), 2, core::ptr::null_mut());
        assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG);
        wz_dissect_proto_plan_close(plan);
        wz_dissect_proto_schema_close(schema);
        // Null is a no-op.
        wz_dissect_proto_plan_close(core::ptr::null_mut());
        wz_dissect_proto_schema_close(core::ptr::null_mut());
    }
    assert_eq!((out, needed), ([0xEE; 2], usize::MAX));
}

#[test]
fn one_schema_and_one_plan_serve_any_number_of_users() {
    // What lets threads share either: nothing in them changes, and the types say so.
    fn shared<T: Send + Sync>(_: &T) {}
    let schema = open(SCHEMA).expect("it reads");
    let image = vec![0x5A; 70_000];
    let (plan, _) = make(schema, r#"{"b":{"@lent":0}}"#, &[lend(&image)]).expect("planned");
    // SAFETY: both are open until the end of the test.
    unsafe {
        shared(&*schema);
        shared(&*plan);
    }
    let once = written(plan);
    for n in 0..4 {
        let (own, _) = make(schema, &format!(r#"{{"n":{n}}}"#), &[]).expect("own");
        assert_eq!(written(plan), once, "another plan of the schema is open");
        let want: &[u8] = if n == 0 { &[] } else { &[8, n] };
        assert_eq!(written(own), want);
        unsafe { wz_dissect_proto_plan_close(own) };
    }
    unsafe {
        wz_dissect_proto_plan_close(plan);
        wz_dissect_proto_schema_close(schema);
    }
}
