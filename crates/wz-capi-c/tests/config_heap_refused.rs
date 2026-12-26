// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The config doors met by a full heap: each answers `Z_EINVAL` and leaves the config, and what
//! it was to write, as they were, where a store that grows the infallible way would end the
//! program. The heap is made full for the calling thread by this executable's own allocator,
//! which refuses every allocation of a thread that asks, which is why the file is an executable
//! of its own.

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::CStr;

use wz_capi_c::abi::{z_moved_config_t, z_moved_string_t, z_owned_config_t, z_owned_string_t};
use wz_capi_c::config::{
    z_config_clone, z_config_default, z_config_drop, z_config_loan, z_config_loan_mut,
    z_internal_config_check, zc_config_from_file, zc_config_from_file_substr, zc_config_from_str,
    zc_config_get_from_str, zc_config_insert_json5, zc_config_to_string,
};
use wz_capi_c::result::{ZResult, Z_EINVAL, Z_EPARSE, Z_EUNAVAILABLE, Z_OK};
use wz_capi_c::string::{
    z_internal_string_check, z_string_data, z_string_drop, z_string_len, z_string_loan,
};

thread_local! {
    /// Whether every allocation this thread asks for is refused.
    static REFUSING: Cell<bool> = const { Cell::new(false) };
}

/// The system's allocator, refusing every allocation of a thread inside [`refused`].
struct RefusingAllocator;

// SAFETY: every call is the system allocator's, with the arguments it was given, or a refusal
// (null), which hands out no memory.
unsafe impl GlobalAlloc for RefusingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if REFUSING.try_with(Cell::get).unwrap_or(false) {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: the caller's.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static GLOBAL: RefusingAllocator = RefusingAllocator;

/// `run`'s answer, every allocation of the calling thread refused while it runs.
fn refused<R>(run: impl FnOnce() -> R) -> R {
    REFUSING.with(|refusing| refusing.set(true));
    let answer = run();
    REFUSING.with(|refusing| refusing.set(false));
    answer
}

/// A default config, which the caller drops.
fn default_config() -> z_owned_config_t {
    // SAFETY: a zeroed config is the gravestone the default overwrites.
    let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
    // SAFETY: a writable owned config.
    assert_eq!(unsafe { z_config_default(&mut cfg) }, Z_OK);
    cfg
}

/// Store `value` at `key` through the insert door.
fn insert(cfg: &mut z_owned_config_t, key: &CStr, value: &CStr) -> ZResult {
    // SAFETY: a live config and NUL-terminated strings.
    unsafe { zc_config_insert_json5(z_config_loan_mut(cfg), key.as_ptr(), value.as_ptr()) }
}

/// The code and the text an owned string out-param of `write` holds, the string dropped; no text
/// where it holds none.
fn written(write: impl FnOnce(&mut z_owned_string_t) -> ZResult) -> (ZResult, Option<String>) {
    // SAFETY: a zeroed owned string is this ABI's gravestone.
    let mut out: z_owned_string_t = unsafe { std::mem::zeroed() };
    let rc = write(&mut out);
    // SAFETY: the out-param the door wrote, read and then freed once.
    unsafe {
        let text = z_internal_string_check(&out).then(|| {
            let loaned = z_string_loan(&out);
            let bytes = std::slice::from_raw_parts(
                z_string_data(loaned).cast::<u8>(),
                z_string_len(loaned),
            );
            String::from_utf8_lossy(bytes).into_owned()
        });
        z_string_drop((&mut out as *mut z_owned_string_t).cast::<z_moved_string_t>());
        (rc, text)
    }
}

/// The value at `key` as the get door answers it.
fn get(cfg: &z_owned_config_t, key: &CStr) -> (ZResult, Option<String>) {
    // SAFETY: a live config, a NUL-terminated key and a writable out-param.
    written(|out| unsafe { zc_config_get_from_str(z_config_loan(cfg), key.as_ptr(), out) })
}

/// Drop `cfg`.
fn drop_config(cfg: &mut z_owned_config_t) {
    // SAFETY: a live or gravestone config, dropped once.
    unsafe { z_config_drop((cfg as *mut z_owned_config_t).cast::<z_moved_config_t>()) };
}

/// An insert the heap has no room for is `Z_EINVAL` and stores nothing, of zenoh's keys and of
/// the extension member alike; the same insert with room is stored. Turned red by the store
/// growing a key, a row or a member the infallible way, which ends the process on the refusal,
/// or by a refusal answered as `Z_EPARSE` or `Z_OK`.
#[test]
fn an_insert_the_heap_has_no_room_for_is_refused_as_invalid_and_stores_nothing() {
    let mut cfg = default_config();
    let unset = (Z_OK, Some(String::from("null")));
    for (key, unstored) in [
        (c"scouting/multicast/enabled", unset),
        (c"zext/wz-fixture", (Z_EUNAVAILABLE, None)),
    ] {
        assert_eq!(
            refused(|| insert(&mut cfg, key, c"false")),
            Z_EINVAL,
            "{key:?}"
        );
        assert_eq!(get(&cfg, key), unstored, "{key:?} must not be stored");
        assert_eq!(insert(&mut cfg, key, c"false"), Z_OK, "{key:?}");
        assert_eq!(
            get(&cfg, key),
            (Z_OK, Some(String::from("false"))),
            "{key:?}"
        );
    }
    drop_config(&mut cfg);
}

/// A document the heap has no room for is `Z_EINVAL`, and the config stays the gravestone it was;
/// with room the same document is read. Turned red by a refusal of room answered as the text's
/// fault (`Z_EPARSE`), or by a config installed from part of the document.
#[test]
fn a_document_the_heap_has_no_room_for_is_refused_as_invalid_and_installs_nothing() {
    let document = c"{\"mode\": \"client\", \"scouting\": {\"delay\": 99}}";
    // SAFETY: a zeroed config is the gravestone the door overwrites.
    let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
    // SAFETY: a writable gravestone and a NUL-terminated document.
    let rc = refused(|| unsafe { zc_config_from_str(&mut cfg, document.as_ptr()) });
    assert_eq!(rc, Z_EINVAL);
    // SAFETY: a config the door left as it was.
    assert!(!unsafe { z_internal_config_check(&cfg) });
    // SAFETY: as above.
    assert_eq!(
        unsafe { zc_config_from_str(&mut cfg, document.as_ptr()) },
        Z_OK
    );
    assert_eq!(
        get(&cfg, c"scouting/delay"),
        (Z_OK, Some(String::from("99")))
    );
    drop_config(&mut cfg);
}

/// A copy, a document or a value the heap has no room for is refused: the copy leaves its
/// destination the gravestone, and the document and the value doors answer `Z_EINVAL` with no
/// string written; with room each is made. Turned red by any of them made the infallible way,
/// which ends the process on the refusal, or by a refusal of room answered as an absent key
/// (`Z_EPARSE`) or a conflict of keys (`Z_EGENERIC`).
#[test]
fn a_copy_document_or_value_the_heap_has_no_room_for_is_refused() {
    let mut cfg = default_config();
    assert_eq!(insert(&mut cfg, c"mode", c"\"client\""), Z_OK);

    // SAFETY: a zeroed config is the gravestone the copy overwrites.
    let mut copy: z_owned_config_t = unsafe { std::mem::zeroed() };
    // SAFETY: a writable destination and a live config.
    refused(|| unsafe { z_config_clone(&mut copy, z_config_loan(&cfg)) });
    // SAFETY: the destination the door wrote.
    assert!(!unsafe { z_internal_config_check(&copy) });

    let document = |cfg: &z_owned_config_t| {
        // SAFETY: a live config and a writable out-param.
        written(|out| unsafe { zc_config_to_string(z_config_loan(cfg), out) })
    };
    assert_eq!(refused(|| document(&cfg)), (Z_EINVAL, None));
    assert_eq!(refused(|| get(&cfg, c"mode")), (Z_EINVAL, None));

    let (rc, text) = document(&cfg);
    assert_eq!(rc, Z_OK);
    assert!(text.is_some_and(|text| text.contains("\"mode\": \"client\"")));
    assert_eq!(get(&cfg, c"mode"), (Z_OK, Some(String::from("\"client\""))));
    // SAFETY: as above.
    unsafe { z_config_clone(&mut copy, z_config_loan(&cfg)) };
    assert_eq!(
        get(&copy, c"mode"),
        (Z_OK, Some(String::from("\"client\"")))
    );
    drop_config(&mut copy);
    drop_config(&mut cfg);
}

/// A config file read on a full heap is refused with `Z_EINVAL` and leaves the gravestone, where
/// reading it to a string would end the program; with room it is read, and a path span with a NUL
/// inside is refused as not a path. A long path is refused as a short one is: `std::fs` copies it
/// to the heap on every host, and on Windows a short one too. Turned red by `read_file_text`
/// taking the path's copy or its text the infallible way, by a refusal answered with another code,
/// or by the span's NUL check going.
#[test]
fn a_config_file_the_heap_has_no_room_for_is_refused() {
    let directory = std::env::temp_dir().join(format!("wz-config-heap-{}", std::process::id()));
    let far = directory.join("d".repeat(200)).join("d".repeat(200));
    std::fs::create_dir_all(&far).expect("the temporary directories");
    // SAFETY: a zeroed config is the gravestone the door overwrites.
    let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
    for path in [directory.join("near.json5"), far.join("far.json5")] {
        std::fs::write(&path, "{ mode: \"client\" }").expect("a temporary config file");
        let text = path.to_str().expect("a UTF-8 temporary path");
        let named = std::ffi::CString::new(text).expect("a path without a NUL");

        // SAFETY: a writable owned config and a NUL-terminated path.
        let rc = refused(|| unsafe { zc_config_from_file(&mut cfg, named.as_ptr()) });
        assert_eq!(rc, Z_EINVAL, "{text}");
        // SAFETY: a live owned config.
        assert!(
            !unsafe { z_internal_config_check(&cfg) },
            "no config was read: {text}"
        );

        // SAFETY: as above; the span is the path's bytes.
        let rc = unsafe { zc_config_from_file_substr(&mut cfg, named.as_ptr(), text.len()) };
        assert_eq!(rc, Z_OK, "{text}");
        let (rc, mode) = get(&cfg, c"mode");
        assert_eq!((rc, mode.as_deref()), (Z_OK, Some("\"client\"")), "{text}");
        drop_config(&mut cfg);
    }

    let nul_inside = b"a\0b";
    // SAFETY: a writable owned config and three readable bytes.
    let rc = unsafe { zc_config_from_file_substr(&mut cfg, nul_inside.as_ptr().cast(), 3) };
    assert_eq!(rc, Z_EPARSE);
    let _ = std::fs::remove_dir_all(&directory);
}
