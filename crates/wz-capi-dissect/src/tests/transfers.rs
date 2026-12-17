// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_dissect_pcap_transfers` and `wz_dissect_live_transfers_since` across
//! the boundary.
//!
//! What a row says is held in `wz-capture` (`transfers_tests`). Here is what
//! the boundary adds: raw pointers in and an owned string out, a caller's bug
//! and a text that does not install as codes, the ceiling saying what it cost,
//! and a handle's rows joining its other documents by their numbers.

use super::*;

/// A protocol of one channel: every message is ten numbers of a byte each, and
/// a piece's bytes after them.
const TEXT: &str = concat!(
    r##"#moved={"name":"moved","transfer":{"layouts":{"all":{"record":["##,
    r#"{"name":"kind","bytes":1},{"name":"id","bytes":1},{"name":"by","bytes":1},"#,
    r#"{"name":"to","bytes":1},{"name":"word","bytes":1},{"name":"bytes","bytes":1},"#,
    r#"{"name":"about","bytes":1},{"name":"ms","bytes":1},{"name":"at","bytes":1},"#,
    r#"{"name":"end","bytes":1}]}},"channels":{"all":{"layout":"all","classes":{"#,
    r#""offer":{"when":{"kind":1},"roles":{"id":"id","receiver":"to","total":"bytes","#,
    r#""target":"about","lease_ms":"ms"}},"#,
    r#""answer":{"when":{"kind":2},"roles":{"id":"id","receiver":"to","result":"word"}},"#,
    r#""piece":{"when":{"kind":3},"roles":{"id":"id","index":"at","last":"end"}},"#,
    r#""end":{"when":{"kind":4},"roles":{"id":"id"}},"#,
    r#""end_answer":{"when":{"kind":5},"roles":{"id":"id","receiver":"to","result":"word"}},"#,
    r#""abort":{"when":{"kind":6},"roles":{"id":"id","receiver":"to"}}}}},"#,
    r#""pieces":{"size":4},"results":{"accepted":1},"target":{"keys":"keys-m"},"#,
    r#""total_max":64}}"#,
    "\n",
    r##"#keys-m={"name":"keys-m","keys":{"5":"demo/pose"}}"##,
    "\ndemo/ctl=moved@all\ndemo/pose=json",
);

/// A capture of one transfer: offered, answered, moved in two pieces, ended and
/// answered, and another given up. Every message travels one way, so the answers are
/// another transfer's: the one their own direction's other side would send.
fn capture() -> Vec<u8> {
    let messages: [&[u8]; 8] = [
        &[1, 1, 7, 2, 0, 8, 5, 100, 0, 0],
        &[2, 1, 7, 2, 1, 0, 0, 0, 0, 0],
        &[3, 1, 7, 2, 0, 0, 0, 0, 0, 0, b'{', b'"', b't', b'"'],
        &[3, 1, 7, 2, 0, 0, 0, 0, 1, 1, b':', b'2', b'1', b'}'],
        &[4, 1, 7, 2, 0, 0, 0, 0, 0, 0],
        &[5, 1, 7, 2, 1, 0, 0, 0, 0, 0],
        &[1, 2, 7, 2, 0, 8, 5, 100, 0, 0],
        &[6, 2, 7, 2, 0, 0, 0, 0, 0, 0],
    ];
    wz_capture::fixtures::push_run_capture_of(
        "demo/ctl",
        messages.len(),
        wz_capture::fixtures::RunTransport::Stream,
        &|i| messages[i].to_vec(),
    )
}

/// Drive the file door the way C does.
fn call_pcap(bytes: &[u8], text: &str, limits: c_int) -> Result<String, c_int> {
    let text = CString::new(text).expect("no NUL");
    let mut out: *mut c_char = core::ptr::null_mut();
    let rc = unsafe {
        wz_dissect_pcap_transfers(
            bytes.as_ptr(),
            bytes.len(),
            text.as_ptr(),
            limits,
            core::ptr::null(),
            0,
            &mut out,
        )
    };
    taken(rc, out)
}

/// Drive the handle's door the way C does.
fn call_since(
    handle: *mut live::LiveDissection,
    text: &str,
    after_seq: u64,
) -> Result<String, c_int> {
    let text = CString::new(text).expect("no NUL");
    let mut out: *mut c_char = core::ptr::null_mut();
    let rc = unsafe { wz_dissect_live_transfers_since(handle, text.as_ptr(), after_seq, &mut out) };
    taken(rc, out)
}

/// A handle holding the whole of `bytes`.
fn replayed(bytes: &[u8]) -> *mut live::LiveDissection {
    let mut handle: *mut live::LiveDissection = core::ptr::null_mut();
    let rc = unsafe {
        wz_dissect_pcap_replay(
            bytes.as_ptr(),
            bytes.len(),
            WZ_DISSECT_LIMITS_NONE,
            &mut handle,
        )
    };
    assert_eq!(rc, WZ_DISSECT_OK);
    handle
}

/// One document of each shape the doors write.
pub(super) fn documents() -> Vec<String> {
    let file = capture();
    let handle = replayed(&file);
    let since = call_since(handle, TEXT, 0).expect("a document");
    unsafe { wz_dissect_live_close(handle) };
    let whole = call_pcap(&file, TEXT, WZ_DISSECT_LIMITS_NONE).expect("a document");
    vec![whole, since]
}

/// The values document of the same capture: the moved message's field on the
/// piece that completed it.
pub(super) fn field_values_document() -> String {
    let handle = replayed(&capture());
    let doc = call_field_values(handle, TEXT, "key == demo/ctl", "$.t", 0);
    unsafe { wz_dissect_live_close(handle) };
    doc
}

#[test]
fn the_values_door_reads_a_moved_message_under_its_own_key() {
    let doc = field_values_document();
    for said in [
        "\"joined\":{\"target\":5,\"target_keyexpr\":\"demo/pose\",\"target_cause\":null,\"whole_bytes\":8}},\
         \"state\":\"decoded\"",
        "\"path\":\"$.t\",\"type\":\"number\",\"typed_value\":21,",
        "\"joined\":null},\"state\":\"segment_piece\"",
    ] {
        assert!(doc.contains(said), "{said} in {doc}");
    }
}

#[test]
fn a_capture_says_what_became_of_its_transfers() {
    let doc = call_pcap(&capture(), TEXT, WZ_DISSECT_LIMITS_NONE).expect("a document");
    assert!(
        doc.starts_with(
            &(opening(wz_capture::doc_revision::TRANSFERS)
                + ",\"ok\":true,\
             \"transfers\":[{\"flow\":{\"low\":")
        ),
        "{doc}"
    );
    for said in [
        "\"sender_end\":\"a\",\"protocol\":\"moved\",\"id\":1,\"transfer_row\":1,\
         \"state\":\"ended\",\"begun\":{\"at\":{\"packet\":",
        "\"whole_bytes\":8,\"target\":5,\"target_keyexpr\":\"demo/pose\",\"target_cause\":null",
        "\"id\":2,\"transfer_row\":3,\"state\":\"aborted\"",
        "\"abort\":{\"given_up_by\":\"sender\"",
        "\"past_lease\":false",
    ] {
        assert!(doc.contains(said), "{said} in {doc}");
    }
    let none = call_pcap(&capture(), "", WZ_DISSECT_LIMITS_NONE).expect("a document");
    assert!(none.contains("\"transfers\":[],\"let_go\":0,"), "{none}");
}

#[test]
fn a_handle_says_which_transfers_moved() {
    let handle = replayed(&capture());
    let doc = call_since(handle, TEXT, 0).expect("a document");
    assert!(
        doc.contains(
            "\"window\":{\"after_seq\":0,\"through_seq\":3,\"whole\":true},\
             \"transfers\":[{\"row_id\":1,\"change_seq\":1,\"flow\":"
        ),
        "{doc}"
    );
    assert!(doc.contains("\"list_id\":"), "{doc}");
    assert!(!doc.contains("\"seq\":null"), "{doc}");
    let again = call_since(handle, TEXT, 3).expect("a document");
    assert!(
        again.contains("\"whole\":false},\"transfers\":[],\"gone\":[],"),
        "{again}"
    );
    let other = call_since(handle, "", 3).expect("a document");
    assert!(
        other.contains("\"whole\":true},\"transfers\":[],"),
        "{other}"
    );
    unsafe { wz_dissect_live_close(handle) };
}

#[test]
fn the_transfers_can_be_bounded_and_say_what_the_bound_cost() {
    let file = capture_one_flow_past_the_tap_cap();
    let doc = call_pcap(&file, TEXT, WZ_DISSECT_LIMITS_LIVE_TAP).expect("a document");
    assert!(
        doc.contains(
            "\"dropped_by_limits\":{\"frames\":0,\"stream_bytes\":0,\"skipped\":0,\"flows\":1,"
        ),
        "{doc}"
    );
}

#[test]
fn a_callers_bug_is_a_code_and_no_string() {
    let file = capture();
    let none = WZ_DISSECT_LIMITS_NONE;
    assert_eq!(
        call_pcap(&file, "no rule", none),
        Err(WZ_DISSECT_ERR_DECLARATION)
    );
    assert_eq!(
        call_pcap(b"this is not a capture, and not close to one", TEXT, none),
        Err(WZ_DISSECT_ERR_BAD_CAPTURE)
    );
    assert_eq!(call_pcap(&file, TEXT, 9), Err(WZ_DISSECT_ERR_INVALID_ARG));
    let handle = replayed(&file);
    assert_eq!(
        call_since(handle, "no rule", 0),
        Err(WZ_DISSECT_ERR_DECLARATION)
    );
    let mut out: *mut c_char = core::ptr::null_mut();
    let text = CString::new(TEXT).expect("no NUL");
    let (b, n, t) = (file.as_ptr(), file.len(), text.as_ptr());
    let (no_bytes, no_text) = (core::ptr::null(), core::ptr::null());
    let calls = unsafe {
        [
            wz_dissect_pcap_transfers(no_bytes, n, t, none, no_bytes, 0, &mut out),
            wz_dissect_pcap_transfers(b, n, no_text, none, no_bytes, 0, &mut out),
            wz_dissect_pcap_transfers(b, n, t, none, no_bytes, 1, &mut out),
            wz_dissect_pcap_transfers(b, n, t, none, no_bytes, 0, core::ptr::null_mut()),
            wz_dissect_live_transfers_since(core::ptr::null_mut(), t, 0, &mut out),
            wz_dissect_live_transfers_since(handle, no_text, 0, &mut out),
            wz_dissect_live_transfers_since(handle, t, 0, core::ptr::null_mut()),
        ]
    };
    assert_eq!(calls, [WZ_DISSECT_ERR_INVALID_ARG; 7]);
    assert!(out.is_null());
    unsafe { wz_dissect_live_close(handle) };
}
