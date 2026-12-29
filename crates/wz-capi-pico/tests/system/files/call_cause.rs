// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The record each of the host's threads has of its last call that failed (`call-cause`).

use core::ptr::null;

use wz_capi_pico::call_cause::{zext_call_cause_t, zext_call_get_cause};
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_NULL, Z_OK};
use wz_capi_pico::session_endpoint::{zext_endpoint_facts_t, zext_session_get_endpoint};

/// The calling thread's last failure: how many of its calls failed, and what the last answered.
fn last() -> (u32, i8) {
    // SAFETY: every field is an integer, for which zero is a value.
    let mut out: zext_call_cause_t = unsafe { core::mem::zeroed() };
    out.struct_size = size_of::<zext_call_cause_t>();
    // SAFETY: `out` is this function's and of the size it states.
    assert_eq!(unsafe { zext_call_get_cause(&mut out) }, Z_OK);
    (out.serial, out.result)
}

/// A call that fails before it reads a session: for its NULL session, or for a struct that states
/// `size` bytes, too few.
fn fail(size: usize) -> i8 {
    // SAFETY: as in `last`, and `false` is zero.
    let mut out: zext_endpoint_facts_t = unsafe { core::mem::zeroed() };
    out.struct_size = size;
    // SAFETY: a NULL session is refused, and `out` is this function's.
    unsafe { zext_session_get_endpoint(null(), 0, &mut out) }
}

/// A thread reads the failure of its own last call and none of another thread's, which reads none
/// until a call of its own fails. Turned red by a record two threads share.
#[test]
fn a_thread_reads_its_own_failure_alone() {
    let _program = crate::programs::admit();
    let before = last().0;
    assert_eq!(fail(size_of::<zext_endpoint_facts_t>()), Z_ERR_NULL);
    let own = (before + 1, Z_ERR_NULL);
    assert_eq!(last(), own);
    std::thread::scope(|threads| {
        threads.spawn(|| {
            assert_eq!(last(), (0, 0), "a new thread failed nothing");
            assert_eq!(fail(0), Z_EINVAL);
            assert_eq!(last(), (1, Z_EINVAL));
        });
    });
    assert_eq!(last(), own);
}
