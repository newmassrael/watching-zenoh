// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get whose value is a chunk of shared memory, asked through the engine's get of one: the
//! session's own queryable is handed the chunk's bytes as the query's value, and its reply reaches
//! the get, which ends.
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use wz_capi_c::abi::{
    z_loaned_query_t, z_loaned_reply_t, z_moved_bytes_t, z_moved_closure_query_t,
    z_moved_closure_reply_t, z_moved_config_t, z_moved_queryable_t, z_moved_session_t,
    z_moved_slice_t, z_owned_bytes_t, z_owned_closure_query_t, z_owned_closure_reply_t,
    z_owned_config_t, z_owned_queryable_t, z_owned_session_t, z_owned_slice_t, z_view_keyexpr_t,
};
use wz_capi_c::bytes::{z_bytes_copy_from_str, z_bytes_to_slice};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::get::{z_closure_reply, z_get, z_get_options_default, z_get_options_t};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::query::{
    z_closure_query, z_declare_queryable, z_query_payload, z_query_reply, z_undeclare_queryable,
};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::{z_close, z_open, z_session_drop, z_session_loan, z_session_loan_mut};
use wz_capi_c::shm::*;
use wz_capi_c::slice::{z_slice_data, z_slice_drop, z_slice_len, z_slice_loan};

const KEYEXPR: &str = "wz/registry-get/shm-value";

/// The value each query the queryable was handed carried.
static VALUES: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
static REPLIES: AtomicUsize = AtomicUsize::new(0);
static OVER: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_query(query: *mut z_loaned_query_t, _ctx: *mut c_void) {
    let payload = z_query_payload(query);
    let mut value = Vec::new();
    if !payload.is_null() {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        if z_bytes_to_slice(payload, &mut slice) == Z_OK {
            let loaned = z_slice_loan(&slice);
            value = std::slice::from_raw_parts(z_slice_data(loaned), z_slice_len(loaned)).to_vec();
            z_slice_drop((&mut slice as *mut z_owned_slice_t).cast::<z_moved_slice_t>());
        }
    }
    VALUES.lock().unwrap().push(value);
    let key = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    if z_view_keyexpr_from_str(&mut view, key.as_ptr()) != Z_OK {
        return;
    }
    let body = CString::new("answer").unwrap();
    let mut answer: z_owned_bytes_t = std::mem::zeroed();
    if z_bytes_copy_from_str(&mut answer, body.as_ptr()) != Z_OK {
        return;
    }
    let _ = z_query_reply(
        query,
        z_view_keyexpr_loan(&view),
        (&mut answer as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
        std::ptr::null_mut(),
    );
}

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {
    REPLIES.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_over(_ctx: *mut c_void) {
    OVER.fetch_add(1, Ordering::SeqCst);
}

/// A peer that dials nothing and scouts nothing, opened alone.
unsafe fn open_alone() -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in [
        ("scouting/multicast/enabled", "false"),
        ("mode", "\"peer\""),
    ] {
        let key = CString::new(key).unwrap();
        let value = CString::new(value).unwrap();
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(
        &mut session,
        (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
        std::ptr::null(),
    );
    assert_eq!(rc, Z_OK, "a peer with no endpoint opens");
    session
}

/// The session's own queryable is handed the chunk's bytes as the get's value, and its one reply
/// reaches the get, which then ends. Turned red by a shared-memory get that drops its value
/// (`get::issue_shm_get` asking without the chunk), or one whose replies or end never reach its
/// closure.
#[test]
fn a_get_whose_value_is_shared_memory_hands_its_bytes_to_the_sessions_own_queryable() {
    // SAFETY: every owned value is a live local, dropped or moved once.
    unsafe {
        let mut session = open_alone();
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut qclosure: z_owned_closure_query_t = std::mem::zeroed();
        z_closure_query(&mut qclosure, Some(on_query), None, std::ptr::null_mut());
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&session),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                (&mut qclosure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );

        let mut provider: z_owned_shm_provider_t = std::mem::zeroed();
        assert_eq!(z_shm_provider_default_new(&mut provider, 4096), Z_OK);
        let mut alloc: z_buf_layout_alloc_result_t = std::mem::zeroed();
        z_shm_provider_alloc(&mut alloc, z_shm_provider_loan(&provider), 5);
        assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
        std::ptr::copy_nonoverlapping(
            b"chunk".as_ptr(),
            z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
            5,
        );
        let mut value: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_from_shm_mut(
                &mut value,
                (&mut alloc.buf as *mut z_owned_shm_mut_t).cast::<z_moved_shm_mut_t>(),
            ),
            Z_OK
        );
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.payload = (&mut value as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>();

        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_over),
            std::ptr::null_mut(),
        );
        assert_eq!(
            z_get(
                z_session_loan(&session),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                &mut options,
            ),
            Z_OK
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while OVER.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(OVER.load(Ordering::SeqCst), 1, "the get ends");
        assert_eq!(
            REPLIES.load(Ordering::SeqCst),
            1,
            "the queryable's reply reached the get"
        );
        assert_eq!(
            *VALUES.lock().unwrap(),
            vec![b"chunk".to_vec()],
            "the queryable was handed the chunk's bytes"
        );

        assert_eq!(
            z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );
        z_shm_provider_drop(
            (&mut provider as *mut z_owned_shm_provider_t).cast::<z_moved_shm_provider_t>(),
        );
        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
            Z_OK
        );
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}
