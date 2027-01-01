// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that read an end-to-end protection header a person describes:
//! `wz_dissect_e2e_wrap`, and `wz_dissect_e2e_open` with a body description, with
//! an expectation, with both and with neither.
//!
//! Input: the profile (JSON, to a NUL), a second text (to a NUL) that is the
//! values of `wrap` and the body and the expectation of `open`, then the bytes:
//! the payload of `wrap` and the frame of `open`.
//!
//! Beyond each door's contract, one property: a frame `wrap` built opens under
//! the same profile with its CRC checking (`"crc_ok"` is never `false`).

#![no_main]

use core::ffi::{c_char, c_int, CStr};

use libfuzzer_sys::fuzz_target;
use wz_capi_dissect::*;
use wz_fuzz::{frame_of, is_dissect_code, string_answer, string_door, Reader};

fuzz_target!(|data: &[u8]| {
    let mut r = Reader::new(data);
    let profile = r.c_field();
    let second = r.c_field();
    let bytes = r.rest();
    let (p, s, b, n) = (
        profile.as_ptr(),
        second.as_ptr(),
        bytes.as_ptr(),
        bytes.len(),
    );

    // SAFETY (every call): both strings are NUL-terminated and outlive the
    // call, `b` points at `n` readable bytes, and `o` is writable.
    let wrapped = wrap(p, s, b, n);
    let none = core::ptr::null();
    for (what, body, expected) in [
        ("e2e_open", none, none),
        ("e2e_open, a body", s, none),
        ("e2e_open, an expectation", none, s),
        ("e2e_open, both", s, s),
    ] {
        string_door(what, |o| unsafe {
            wz_dissect_e2e_open(p, body, expected, b, n, o)
        });
    }

    if let Some(frame) = wrapped {
        let mut out: *mut c_char = core::ptr::null_mut();
        let rc =
            unsafe { wz_dissect_e2e_open(p, none, none, frame.as_ptr(), frame.len(), &mut out) };
        assert_eq!(
            rc, WZ_DISSECT_OK,
            "e2e_open: answered {rc} for a frame e2e_wrap built"
        );
        let doc = unsafe { CStr::from_ptr(out) }
            .to_string_lossy()
            .into_owned();
        unsafe { string_answer("e2e_open", rc, out) };
        assert!(
            !doc.contains("\"crc_ok\":false"),
            "e2e_open: the CRC of a frame e2e_wrap built does not check: {doc}"
        );
    }
});

/// Wrap, hold the answer to the contract, and answer the frame it built, if it
/// built one.
fn wrap(p: *const c_char, s: *const c_char, b: *const u8, n: usize) -> Option<Vec<u8>> {
    let mut out: *mut c_char = core::ptr::null_mut();
    // SAFETY: as for every call of this target.
    let rc: c_int = unsafe { wz_dissect_e2e_wrap(p, s, b, n, &mut out) };
    assert!(is_dissect_code(rc), "e2e_wrap: answered {rc}");
    let frame = (!out.is_null())
        .then(|| {
            unsafe { CStr::from_ptr(out) }
                .to_str()
                .ok()
                .and_then(frame_of)
        })
        .flatten();
    // SAFETY: `out` started null and only the door wrote it.
    unsafe { string_answer("e2e_wrap", rc, out) };
    frame
}
