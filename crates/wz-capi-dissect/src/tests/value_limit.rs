// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_dissect_live_field_values_asked` and `wz_dissect_live_row_facts_limited`
//! across the boundary.
//!
//! What a limit keeps of a value, and which message a question is of, is held in
//! `wz-capture` (`value_limit_tests`). Here is what the boundary adds: the
//! questions as raw memory, a caller's bug as a code, and the older doors as
//! these ones with no limit.

use super::*;

const JSON: u32 = 5;
const DECLARATIONS: &str = "demo/sensor=json";

fn capture() -> Vec<u8> {
    capture_declaring_many(&[
        (JSON, br#"{"temp":1,"name":"abcdef"}"#.as_slice()),
        (JSON, br#"{"temp":2,"name":"gh"}"#.as_slice()),
    ])
}

/// Drive the values door the way C does: each question its path and its key,
/// `None` crossing as a null pointer.
fn asked(
    handle: *mut live::LiveDissection,
    questions: &[(&str, Option<&str>)],
    max_value_bytes: u64,
) -> Result<String, c_int> {
    let texts: Vec<(CString, Option<CString>)> = questions
        .iter()
        .map(|(path, key)| {
            (
                CString::new(*path).expect("no NUL"),
                key.map(|key| CString::new(key).expect("no NUL")),
            )
        })
        .collect();
    let entries: Vec<WzDissectValueQuestion> = texts
        .iter()
        .map(|(path, key)| WzDissectValueQuestion {
            path: path.as_ptr(),
            keyexpr: key.as_ref().map_or(core::ptr::null(), |key| key.as_ptr()),
        })
        .collect();
    let declarations = CString::new(DECLARATIONS).expect("no NUL");
    let mut out: *mut c_char = core::ptr::null_mut();
    let rc = unsafe {
        wz_dissect_live_field_values_asked(
            handle,
            declarations.as_ptr(),
            c"".as_ptr(),
            entries.as_ptr(),
            entries.len(),
            max_value_bytes,
            0,
            0,
            &mut out,
        )
    };
    if rc != WZ_DISSECT_OK {
        assert!(out.is_null(), "a refusal hands back no string");
        return Err(rc);
    }
    let doc = unsafe { std::ffi::CStr::from_ptr(out) }
        .to_str()
        .expect("utf-8")
        .to_string();
    unsafe { wz_dissect_string_free(out) };
    Ok(doc)
}

/// The row-facts document under a limit, as JSON.
fn limited(
    handle: *mut live::LiveDissection,
    capture: &[u8],
    max_value_bytes: u64,
) -> Result<String, c_int> {
    let declarations = CString::new(DECLARATIONS).expect("no NUL");
    let mut doc = vec![0u8; 1 << 20];
    let mut needed = 0usize;
    let rc = unsafe {
        wz_dissect_live_row_facts_limited(
            handle,
            capture.as_ptr(),
            capture.len(),
            declarations.as_ptr(),
            0,
            0,
            0,
            max_value_bytes,
            doc.as_mut_ptr(),
            doc.len(),
            &mut needed,
        )
    };
    if rc != WZ_DISSECT_OK {
        assert_eq!(needed, 0, "a refusal states no length");
        return Err(rc);
    }
    doc.truncate(needed);
    Ok(wz_capture::cbor_of_json::json_of_cbor(&doc).expect("one item"))
}

/// The documents of both doors under a limit, for the gates that hold every key a
/// document can write.
pub(super) fn values_document() -> String {
    let handle = replayed(&capture());
    let doc = asked(handle, &[("$.name", None)], 3).expect("a document");
    unsafe { wz_dissect_live_close(handle) };
    assert!(doc.contains("\"whole_bytes\":6,\"cut\":true"), "{doc}");
    doc
}

pub(super) fn row_facts_document() -> String {
    let pcap = capture();
    let handle = replayed(&pcap);
    let doc = limited(handle, &pcap, 3).expect("a document");
    unsafe { wz_dissect_live_close(handle) };
    assert!(doc.contains("\"whole_bytes\":6,\"cut\":true"), "{doc}");
    doc
}

#[test]
fn the_value_question_layout_is_pinned() {
    let word = core::mem::size_of::<*const c_char>();
    assert_eq!(core::mem::size_of::<WzDissectValueQuestion>(), 2 * word);
    assert_eq!(core::mem::align_of::<WzDissectValueQuestion>(), word);
    assert_eq!(core::mem::offset_of!(WzDissectValueQuestion, path), 0);
    assert_eq!(core::mem::offset_of!(WzDissectValueQuestion, keyexpr), word);
}

#[test]
fn questions_with_no_key_and_no_limit_are_the_path_door() {
    let handle = replayed(&capture());
    // A handle of its own: asked second on one, the same question goes on from the
    // first and its window says so.
    let other = replayed(&capture());
    assert_eq!(
        asked(handle, &[("$.temp", None), ("$.name", None)], 0),
        Ok(call_field_values(
            other,
            DECLARATIONS,
            "",
            "$.temp\n$.name",
            0
        ))
    );
    unsafe { wz_dissect_live_close(other) };
    let cut = asked(
        handle,
        &[("$.temp", Some("demo/other")), ("$.name", Some("demo/*"))],
        3,
    )
    .expect("a document");
    assert!(
        cut.contains(r#""typed_value":"abc","enum_number":null,"whole_bytes":6,"cut":true}"#),
        "{cut}"
    );
    assert!(
        cut.contains(r#""typed_value":"gh","enum_number":null,"whole_bytes":2,"cut":false}"#),
        "{cut}"
    );
    assert!(
        !cut.contains("\"type\":\"number\""),
        "the path asked of another key: {cut}"
    );
    unsafe { wz_dissect_live_close(handle) };
}

#[test]
fn a_question_list_that_is_the_callers_bug_is_refused() {
    let handle = replayed(&capture());
    let bad = Err(WZ_DISSECT_ERR_INVALID_ARG);
    assert_eq!(asked(handle, &[], 0), bad);
    assert_eq!(asked(handle, &[("", None)], 0), bad);
    assert_eq!(asked(handle, &[("1", Some("demo//a"))], 0), bad);
    let many = vec![("1", None); wz_capture::field_values::MAX_PATHS + 1];
    assert_eq!(asked(handle, &many, 0), bad);
    assert_eq!(asked(core::ptr::null_mut(), &[("1", None)], 0), bad);

    let call = |questions: *const WzDissectValueQuestion, count: usize| {
        let mut out: *mut c_char = core::ptr::null_mut();
        let rc = unsafe {
            wz_dissect_live_field_values_asked(
                handle,
                c"".as_ptr(),
                c"".as_ptr(),
                questions,
                count,
                0,
                0,
                0,
                &mut out,
            )
        };
        assert!(out.is_null());
        rc
    };
    assert_eq!(call(core::ptr::null(), 1), WZ_DISSECT_ERR_INVALID_ARG);
    // The count is judged before the list is read: one entry stands behind it.
    let no_path = WzDissectValueQuestion {
        path: core::ptr::null(),
        keyexpr: core::ptr::null(),
    };
    assert_eq!(call(&no_path, usize::MAX), WZ_DISSECT_ERR_INVALID_ARG);
    assert_eq!(call(&no_path, 1), WZ_DISSECT_ERR_INVALID_ARG);
    for (path, keyexpr) in [
        (c"\xff".as_ptr(), core::ptr::null()),
        (c"1".as_ptr(), c"\xff".as_ptr()),
    ] {
        let not_utf8 = WzDissectValueQuestion { path, keyexpr };
        assert_eq!(call(&not_utf8, 1), WZ_DISSECT_ERR_INVALID_ARG);
    }
    unsafe { wz_dissect_live_close(handle) };
}

#[test]
fn row_facts_with_no_limit_are_the_flagged_door_and_one_cuts_the_values() {
    let pcap = capture();
    let (flagged, handle) = (replayed(&pcap), replayed(&pcap));
    let declarations = CString::new(DECLARATIONS).expect("no NUL");
    let mut doc = vec![0u8; 1 << 20];
    let mut needed = 0usize;
    let rc = unsafe {
        wz_dissect_live_row_facts_since_flagged(
            flagged,
            pcap.as_ptr(),
            pcap.len(),
            declarations.as_ptr(),
            0,
            0,
            0,
            doc.as_mut_ptr(),
            doc.len(),
            &mut needed,
        )
    };
    assert_eq!(rc, WZ_DISSECT_OK);
    doc.truncate(needed);
    let whole = wz_capture::cbor_of_json::json_of_cbor(&doc).expect("one item");
    assert_eq!(limited(handle, &pcap, 0), Ok(whole.clone()));
    assert!(whole.contains("abcdef"), "{whole}");
    assert!(!whole.contains("\"cut\""), "{whole}");

    let cut = limited(handle, &pcap, 3).expect("a document");
    assert!(!cut.contains("abcdef"), "{cut}");
    assert!(cut.contains("\"whole_bytes\":6,\"cut\":true"), "{cut}");
    assert_eq!(
        limited(core::ptr::null_mut(), &pcap, 3),
        Err(WZ_DISSECT_ERR_INVALID_ARG)
    );
    unsafe {
        wz_dissect_live_close(flagged);
        wz_dissect_live_close(handle);
    }
}
