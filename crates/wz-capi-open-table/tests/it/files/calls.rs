// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The two calls: the one rule of lengths, what each refuses and what it says.

use std::ffi::{c_char, CStr};

use zext_tablegen::*;

const DOCUMENT: &str = r#"{ mode: "client", connect: { endpoints: ["tcp/192.0.2.1:7447"] } }"#;

/// `zext_tablegen_from_document` of `document` into `table`, with room for `why`.
fn made(document: &str, flags: u32, table: Option<&mut [u8]>) -> (i32, usize, String) {
    let (at, capacity) = match table {
        Some(table) => (table.as_mut_ptr(), table.len()),
        None => (std::ptr::null_mut(), 0),
    };
    let mut len = usize::MAX;
    let mut why = [1 as c_char; 512];
    // SAFETY: each buffer with its own length.
    let code = unsafe {
        zext_tablegen_from_document(
            document.as_ptr().cast(),
            document.len(),
            flags,
            at.cast(),
            capacity,
            &mut len,
            why.as_mut_ptr(),
            why.len(),
        )
    };
    // SAFETY: a NUL-terminated text, which every answer but E_NULL writes.
    let why = unsafe { CStr::from_ptr(why.as_ptr()) };
    (code, len, why.to_string_lossy().into_owned())
}

fn table() -> Vec<u8> {
    let (code, len, _) = made(DOCUMENT, 0, None);
    assert_eq!(code, ZEXT_TABLEGEN_OK);
    let mut table = vec![0; len];
    assert_eq!(made(DOCUMENT, 0, Some(&mut table)).0, ZEXT_TABLEGEN_OK);
    table
}

/// Turned red by a short output written in part, and by a length left unwritten.
#[test]
fn a_table_is_asked_for_by_its_length_and_written_whole_or_not_at_all() {
    let table = table();
    assert!(!table.is_empty() && table.len().is_multiple_of(4));
    let mut short = vec![0xA5; table.len() - 1];
    let (code, len, why) = made(DOCUMENT, 0, Some(&mut short));
    assert_eq!((code, len), (ZEXT_TABLEGEN_E_SHORT, table.len()));
    assert!(short.iter().all(|byte| *byte == 0xA5) && why.is_empty());
    // The flag is the head's, so the bytes differ in it alone.
    let mut bound = vec![0; table.len()];
    assert_eq!(
        made(DOCUMENT, ZEXT_TABLEGEN_BOUND, Some(&mut bound)).0,
        ZEXT_TABLEGEN_OK
    );
    assert_ne!(bound, table);
}

/// Turned red by a refusal that tells nothing, or that leaves a length behind.
#[test]
fn a_refused_document_says_why_and_takes_no_length() {
    let secret =
        r#"{ connect: { endpoints: ["tcp/192.0.2.1:7447#connect_private_key_base64=QUJD"] } }"#;
    let (code, len, why) = made(secret, 0, None);
    assert_eq!((code, len), (ZEXT_TABLEGEN_E_CONFIG, 0));
    assert!(why.contains("secret") && !why.contains("QUJD"), "{why}");
    for refused in ["{ mode:", "[1]", "{ mode: \"client\" }\0"] {
        let (code, len, _) = made(refused, 0, None);
        assert_eq!((code, len), (ZEXT_TABLEGEN_E_CONFIG, 0), "{refused:?}");
    }
    assert_eq!(made(DOCUMENT, 2, None).0, ZEXT_TABLEGEN_E_INVALID);
    assert_eq!(made(DOCUMENT, 1 << 31, None).0, ZEXT_TABLEGEN_E_UNSUPPORTED);
    // A `why` of one byte holds the NUL alone.
    let mut why = [1 as c_char; 2];
    let mut len = 0;
    // SAFETY: each buffer with its own length.
    let code = unsafe {
        zext_tablegen_from_document(
            secret.as_ptr().cast(),
            secret.len(),
            0,
            std::ptr::null_mut(),
            0,
            &mut len,
            why.as_mut_ptr(),
            1,
        )
    };
    assert_eq!((code, why), (ZEXT_TABLEGEN_E_CONFIG, [0, 1]));
}

/// Turned red by a text whose length leaves its NUL out, or by bytes read at a multiple of 4 alone.
#[test]
fn the_text_of_a_table_counts_its_nul_and_reads_any_address() {
    let table = table();
    let shifted = [&[0], table.as_slice()].concat();
    let told = |at: *const u8, len: usize, text: &mut [u8]| {
        let mut need = usize::MAX;
        let out = if text.is_empty() {
            std::ptr::null_mut()
        } else {
            text.as_mut_ptr()
        };
        // SAFETY: each buffer with its own length.
        let code =
            unsafe { zext_tablegen_to_text(at.cast(), len, out.cast(), text.len(), &mut need) };
        (code, need)
    };
    let (code, need) = told(shifted[1..].as_ptr(), table.len(), &mut []);
    assert_eq!(code, ZEXT_TABLEGEN_OK);
    let mut text = vec![0xA5; need];
    assert_eq!(
        told(table.as_ptr(), table.len(), &mut text),
        (ZEXT_TABLEGEN_OK, need)
    );
    let read = CStr::from_bytes_with_nul(&text).expect("one NUL, the last byte");
    assert!(read.to_string_lossy().contains("192.0.2.1"));
    let mut short = vec![0xA5; need - 1];
    assert_eq!(
        told(table.as_ptr(), table.len(), &mut short),
        (ZEXT_TABLEGEN_E_SHORT, need)
    );
    assert!(short.iter().all(|byte| *byte == 0xA5));
    assert_eq!(
        told(table.as_ptr(), table.len() - 4, &mut []),
        (ZEXT_TABLEGEN_E_INVALID, 0)
    );
    assert_eq!(
        told(std::ptr::null(), 0, &mut []),
        (ZEXT_TABLEGEN_E_NULL, 0)
    );
}
