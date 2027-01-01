// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_dissect_declarations_from_proto` across the boundary.
//!
//! What the text holds, and that the files are read once, is held in
//! `wz-capture` (`proto_schema_many_tests`). Here is what the boundary adds: the
//! list of pairs as raw memory, a caller's bug as a code, and the text going
//! unchanged to the doors that take declarations, where a capture must read as
//! it reads under the text of its one pair.

use super::*;

const SCHEMA: &str = r#"syntax = "proto3";
package app;
message Pose { sint32 x = 1; Stamp at = 2; }
message Speed { double value = 1; }
message Stamp { int64 secs = 1; string zone = 2; }
message Loop { Loop next = 1; }
"#;

/// Drive the door the way C does. An empty list of pairs crosses as a null
/// pointer, which the header permits.
fn call(pairs: &[(&str, &str)], text: &str) -> Result<String, c_int> {
    let texts: Vec<(CString, CString)> = pairs
        .iter()
        .map(|(key, root)| {
            (
                CString::new(*key).expect("no NUL"),
                CString::new(*root).expect("no NUL"),
            )
        })
        .collect();
    let entries: Vec<WzDissectProtoBinding> = texts
        .iter()
        .map(|(key, root)| WzDissectProtoBinding {
            struct_size: core::mem::size_of::<WzDissectProtoBinding>(),
            key_pattern: key.as_ptr(),
            root_message: root.as_ptr(),
        })
        .collect();
    let file = WzDissectProtoFile {
        struct_size: core::mem::size_of::<WzDissectProtoFile>(),
        name: c"app.proto".as_ptr(),
        text: text.as_ptr(),
        text_len: text.len(),
    };
    let mut out: *mut c_char = core::ptr::null_mut();
    let rc = unsafe {
        wz_dissect_declarations_from_proto(
            if entries.is_empty() {
                core::ptr::null()
            } else {
                entries.as_ptr()
            },
            entries.len(),
            &file,
            1,
            0,
            &mut out,
        )
    };
    if rc != WZ_DISSECT_OK {
        assert!(out.is_null(), "an error must not hand back a string");
        return Err(rc);
    }
    assert!(!out.is_null(), "OK must come with a string");
    let doc = unsafe { std::ffi::CStr::from_ptr(out) }
        .to_str()
        .expect("utf8")
        .to_string();
    unsafe { wz_dissect_string_free(out) };
    Ok(doc)
}

/// One document of each shape the door writes, the success first: pairs
/// declared beside one refused at a place, one refused as a whole file and one
/// refused as an argument; an empty list; and the schema refused.
pub(super) fn documents() -> Vec<String> {
    let mixed = [
        ("demo/pose", "app.Pose"),
        ("demo/loop", "app.Loop"),
        ("demo/none", "app.None"),
        ("", "app.Pose"),
    ];
    [
        (&mixed[..], SCHEMA),
        (&[][..], SCHEMA),
        (
            &mixed[..1],
            "syntax = \"proto3\"; message Pose { int32 x = 1 }",
        ),
    ]
    .into_iter()
    .map(|(pairs, text)| call(pairs, text).expect("a document"))
    .collect()
}

#[test]
fn the_proto_binding_layout_is_pinned() {
    let word = core::mem::size_of::<usize>();
    assert_eq!(core::mem::size_of::<WzDissectProtoBinding>(), 3 * word);
    assert_eq!(core::mem::align_of::<WzDissectProtoBinding>(), word);
    assert_eq!(core::mem::offset_of!(WzDissectProtoBinding, struct_size), 0);
    assert_eq!(
        core::mem::offset_of!(WzDissectProtoBinding, key_pattern),
        word
    );
    assert_eq!(
        core::mem::offset_of!(WzDissectProtoBinding, root_message),
        2 * word
    );
}

#[test]
fn a_capture_reads_under_the_one_text_as_under_the_text_of_its_own_pair() {
    let cases = [
        (
            "demo/pose",
            "app.Pose",
            r#"{"x": -3, "at": {"secs": "7", "zone": "UTC"}}"#,
        ),
        ("demo/speed", "app.Speed", r#"{"value": 0.5}"#),
        ("demo/stamp", "app.Stamp", r#"{"secs": -1}"#),
    ];
    let pairs: Vec<(&str, &str)> = cases.iter().map(|&(key, root, _)| (key, root)).collect();
    let doc = call(&pairs, SCHEMA).expect("a document");
    assert!(
        doc.starts_with(&format!(
            "{},\"ok\":true,\"declarations\":",
            opening(wz_capture::doc_revision::DECLARATIONS_FROM_PROTO)
        )),
        "{doc}"
    );
    assert!(doc.ends_with(",\"refused\":[]}"), "{doc}");
    let text = json_string(&doc, "declarations");
    assert_eq!(text.matches("#@").count(), 1, "the file once: {text}");

    // The diagnostic door takes it and counts what this door counted.
    let verdict = call_declarations_diagnose(&text);
    assert!(verdict.contains("\"ok\":true"), "{verdict}");
    assert_eq!(
        json_count(&verdict, "installed"),
        json_count(&doc, "installed")
    );

    let files = [wz_capture::proto_schema::ProtoFile {
        name: "app.proto",
        text: SCHEMA.as_bytes(),
    }];
    for (at, (key, root, values)) in cases.into_iter().enumerate() {
        let payload = wz_capture::proto_encode::encode_message(root, &files, 0, values)
            .expect("the writer builds it");
        let capture = wz_capture::fixtures::push_run_capture_of(
            key,
            1,
            wz_capture::fixtures::RunTransport::Stream,
            &|_| payload.clone(),
        );
        let alone = call_from_proto(key, root, &[("app.proto", SCHEMA.as_bytes())], 0)
            .expect("a list of one pair is answered");
        let alone = json_string(&alone, "declarations");
        let own = call_fields_with_payloads(&capture, 0, &alone).expect("the capture reads");
        assert!(
            own.contains(&format!("\"typed\":true,\"schema\":\"{root}\"")),
            "{own}"
        );
        // The rule's place in its text is the one thing that differs.
        let rule = |index: usize| format!("{{\"index\":{index},\"pattern\":\"{key}\"}}");
        assert!(own.contains(&rule(0)), "{own}");
        assert_eq!(
            call_fields_with_payloads(&capture, 0, &text).expect("the capture reads"),
            own.replace(&rule(0), &rule(at)),
            "{key}"
        );
    }
}

#[test]
fn a_refused_pair_is_a_row_and_a_refused_schema_is_the_verdict() {
    let docs = documents();
    let [mixed, empty, broken] = docs.as_slice() else {
        panic!("three documents: {docs:?}");
    };
    assert!(
        mixed.contains(
            ",\"refused\":[{\"pair\":1,\"file\":\"app.proto\",\"line\":6,\"column\":16,\"reason\":"
        ),
        "{mixed}"
    );
    assert!(
        mixed.contains("},{\"pair\":2,\"file\":\"app.proto\",\"reason\":"),
        "{mixed}"
    );
    assert!(mixed.contains("},{\"pair\":3,\"reason\":"), "{mixed}");
    assert!(
        json_string(mixed, "declarations").contains("\ndemo/pose=protobuf@app.Pose\n"),
        "{mixed}"
    );
    assert!(
        empty.ends_with("\"declarations\":\"\",\"installed\":0,\"refused\":[]}"),
        "{empty}"
    );
    assert!(
        broken.contains("\"ok\":false,\"file\":\"app.proto\",\"line\":1,\"column\":47,"),
        "{broken}"
    );
    for doc in &docs {
        assert!(!doc.contains("null"), "no key is ever null: {doc}");
    }
}

#[test]
fn a_callers_bug_is_invalid_arg_and_hands_back_no_string() {
    let pair = WzDissectProtoBinding {
        struct_size: core::mem::size_of::<WzDissectProtoBinding>(),
        key_pattern: c"k".as_ptr(),
        root_message: c"M".as_ptr(),
    };
    let text = b"message M {}";
    let file = WzDissectProtoFile {
        struct_size: core::mem::size_of::<WzDissectProtoFile>(),
        name: c"a.proto".as_ptr(),
        text: text.as_ptr(),
        text_len: text.len(),
    };
    let null_pairs = core::ptr::null::<WzDissectProtoBinding>();
    let null_files = core::ptr::null::<WzDissectProtoFile>();
    let call = |pairs: *const WzDissectProtoBinding,
                count: usize,
                files: *const WzDissectProtoFile,
                file_count: usize,
                root_file: usize| {
        let mut out: *mut c_char = core::ptr::null_mut();
        let rc = unsafe {
            wz_dissect_declarations_from_proto(pairs, count, files, file_count, root_file, &mut out)
        };
        assert_eq!(out.is_null(), rc != WZ_DISSECT_OK);
        unsafe { wz_dissect_string_free(out) };
        rc
    };
    // The controls: the same arguments, well formed, are accepted.
    assert_eq!(call(&pair, 1, &file, 1, 0), WZ_DISSECT_OK);
    assert_eq!(call(null_pairs, 0, &file, 1, 0), WZ_DISSECT_OK);

    assert_eq!(
        call(null_pairs, 1, &file, 1, 0),
        WZ_DISSECT_ERR_INVALID_ARG,
        "a null list with a count"
    );
    assert_eq!(call(&pair, 1, null_files, 1, 0), WZ_DISSECT_ERR_INVALID_ARG);
    assert_eq!(call(&pair, 1, &file, 0, 0), WZ_DISSECT_ERR_INVALID_ARG);
    assert_eq!(call(&pair, 1, &file, 1, 1), WZ_DISSECT_ERR_INVALID_ARG);
    for bad in [
        WzDissectProtoBinding {
            struct_size: core::mem::size_of::<WzDissectProtoBinding>(),
            key_pattern: core::ptr::null(),
            ..pair
        },
        WzDissectProtoBinding {
            struct_size: core::mem::size_of::<WzDissectProtoBinding>(),
            root_message: core::ptr::null(),
            ..pair
        },
        WzDissectProtoBinding {
            struct_size: core::mem::size_of::<WzDissectProtoBinding>(),
            key_pattern: c"\xff".as_ptr(),
            ..pair
        },
        WzDissectProtoBinding {
            struct_size: core::mem::size_of::<WzDissectProtoBinding>(),
            root_message: c"\xff".as_ptr(),
            ..pair
        },
    ] {
        // Behind a well formed pair, so a check of the first alone misses it.
        assert_eq!(
            call([pair, bad].as_ptr(), 2, &file, 1, 0),
            WZ_DISSECT_ERR_INVALID_ARG
        );
    }
    let rc =
        unsafe { wz_dissect_declarations_from_proto(&pair, 1, &file, 1, 0, core::ptr::null_mut()) };
    assert_eq!(rc, WZ_DISSECT_ERR_INVALID_ARG, "a null out");
}
