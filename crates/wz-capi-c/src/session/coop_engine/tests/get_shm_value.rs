// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get whose value is a chunk of shared memory, asked through the engine's get of one: the
//! session's own queryable is handed the chunk's bytes as the query's value, and its reply reaches
//! the get, which ends. The session is alone in the simulated world (`crate::sim_world`).

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::pair::alone;
use crate::abi::{
    z_loaned_query_t, z_loaned_reply_t, z_moved_bytes_t, z_moved_closure_query_t,
    z_moved_closure_reply_t, z_moved_queryable_t, z_moved_slice_t, z_owned_bytes_t,
    z_owned_closure_query_t, z_owned_closure_reply_t, z_owned_queryable_t, z_owned_slice_t,
    z_view_keyexpr_t,
};
use crate::bytes::{z_bytes_copy_from_str, z_bytes_to_slice};
use crate::get::{z_closure_reply, z_get, z_get_options_default, z_get_options_t};
use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use crate::query::{
    z_closure_query, z_declare_queryable, z_query_payload, z_query_reply, z_undeclare_queryable,
};
use crate::result::Z_OK;
use crate::session::z_session_loan;
use crate::shm::*;
use crate::slice::{z_slice_data, z_slice_drop, z_slice_len, z_slice_loan};

const KEYEXPR: &str = "wz/registry-get/shm-value";
const CHUNK: &[u8] = b"chunk";

/// How many queries the queryable was handed, and how many of them carried the chunk's bytes.
static QUERIES: AtomicUsize = AtomicUsize::new(0);
static WHOLE: AtomicUsize = AtomicUsize::new(0);
static REPLIES: AtomicUsize = AtomicUsize::new(0);
static OVER: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_query(query: *mut z_loaned_query_t, _ctx: *mut c_void) {
    let payload = z_query_payload(query);
    if !payload.is_null() {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        if z_bytes_to_slice(payload, &mut slice) == Z_OK {
            let loaned = z_slice_loan(&slice);
            let value = std::slice::from_raw_parts(z_slice_data(loaned), z_slice_len(loaned));
            WHOLE.fetch_add(usize::from(value == CHUNK), Ordering::SeqCst);
            z_slice_drop((&mut slice as *mut z_owned_slice_t).cast::<z_moved_slice_t>());
        }
    }
    QUERIES.fetch_add(1, Ordering::SeqCst);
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

/// The session's own queryable is handed the chunk's bytes as the get's value, and its one reply
/// reaches the get, which then ends. Turned red by a shared-memory get that drops its value
/// (`get::issue_shm_get` asking without the chunk), or one whose replies or end never reach its
/// closure.
#[test]
fn a_get_whose_value_is_shared_memory_hands_its_bytes_to_the_sessions_own_queryable() {
    let (world, session) = alone();
    // SAFETY: every owned value is a live local, dropped or moved once.
    unsafe {
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut qclosure: z_owned_closure_query_t = std::mem::zeroed();
        z_closure_query(&mut qclosure, Some(on_query), None, std::ptr::null_mut());
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*session),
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
        z_shm_provider_alloc(&mut alloc, z_shm_provider_loan(&provider), CHUNK.len());
        assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
        std::ptr::copy_nonoverlapping(
            CHUNK.as_ptr(),
            z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
            CHUNK.len(),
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
                z_session_loan(&*session),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                &mut options,
            ),
            Z_OK
        );
        world.turns_until("the get ends", || OVER.load(Ordering::SeqCst) > 0);
        assert_eq!(OVER.load(Ordering::SeqCst), 1, "the get ends once");
        assert_eq!(
            REPLIES.load(Ordering::SeqCst),
            1,
            "the queryable's reply reached the get"
        );
        assert_eq!(
            (QUERIES.load(Ordering::SeqCst), WHOLE.load(Ordering::SeqCst)),
            (1, 1),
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
    }
    world.end([session]);
}
