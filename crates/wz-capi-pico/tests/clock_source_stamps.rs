// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A clock a C program registers is the clock `z_timestamp_new` stamps with
//! (the clock of the observation plane, the `clock-source` capability).
//!
//! One test, in a process of its own, because the registry is the process's: the arms run in
//! order against it, and a second test in this binary would see what the first registered.
//!
//! * ARM 0, no first object yet: the registry is the process's instruments', which the first
//!   object opens, so every door is refused as not open and no handle is written.
//! * ARM 1, nothing registered: the stamp is the system clock's, and the next one is later.
//! * ARM 2, a clock registered: the stamp carries that clock's seconds, and two stamps made while
//!   the clock stands still still strictly increase.
//! * ARM 3, the registered clock cannot say what time it is: there is no stamp to give, and the
//!   system clock is not the fallback of a clock the program chose.
//! * ARM 4, the clock removed: the system clock is read again, and as it is behind the last stamp
//!   the session gave, the stamp goes on from that one rather than back to the system clock.
//! * ARM 5, the registry full: it holds the build's `CLOCK_SOURCES` clocks and refuses one more,
//!   writing no handle; an unregister frees a place, and a register need not ask for a handle.
//! * ARM 6 (`object-pool`): giving the process's block back lets the registry go with it, its
//!   clocks too: every door is refused as released. ARM 7: the next first object opens a new
//!   registry, empty, which a handle of the earlier one names nothing in.

#![cfg(feature = "clock-source")]

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicU64, Ordering};

use wz_capi_pico::clock_source::{
    zext_clock_read_fn, zext_clock_report, zext_clock_source_register,
    zext_clock_source_unregister, ZEXT_CLOCK_SYNC_ACQUIRED,
};
use wz_capi_pico::pubsub::{z_timestamp_new, z_timestamp_ntp64_time, z_timestamp_t};
use wz_capi_pico::result::{
    ZEXT_ERR_PROCESS_NOT_OPEN, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_OVERFLOW, Z_OK,
};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY,
};
use wz_host_test_support::free_port;
use wz_session_core::caps::CLOCK_SOURCES;

/// The seconds the registered clock reads, or 0 for a clock that is not set. Set ahead of the
/// system clock because a session's stamps never go back: a clock behind the last stamp is
/// stamped over, not followed.
static CLOCK_SECS: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn read_clock(secs: *mut u64, nanos: *mut u32, _context: *mut c_void) -> i8 {
    let at = CLOCK_SECS.load(Ordering::SeqCst);
    if at == 0 {
        return -1;
    }
    *secs = at;
    *nanos = 0;
    0
}

#[cfg(feature = "link-tcp")]
unsafe fn open_alone() -> z_owned_session_t {
    let endpoint = CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_LISTEN_KEY,
            endpoint.as_ptr()
        ),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    session
}

/// A timestamp from the session, or the code `z_timestamp_new` refused with.
unsafe fn stamp(session: &z_owned_session_t) -> Result<u64, i8> {
    let mut ts: z_timestamp_t = std::mem::zeroed();
    match z_timestamp_new(&mut ts, z_session_loan(session)) {
        Z_OK => Ok(z_timestamp_ntp64_time(&ts)),
        code => Err(code),
    }
}

/// Every door of the registry answers `code`, and a register writes no handle.
unsafe fn every_door_answers(code: i8) {
    let read: zext_clock_read_fn = read_clock;
    let mut handle = u32::MAX;
    assert_eq!(
        zext_clock_source_register(&mut handle, Some(read), std::ptr::null_mut()),
        code
    );
    assert_eq!(handle, u32::MAX, "a refused register writes no handle");
    assert_eq!(zext_clock_source_unregister(0), code);
    assert_eq!(zext_clock_report(ZEXT_CLOCK_SYNC_ACQUIRED), code);
}

#[test]
#[cfg(feature = "link-tcp")]
fn a_registered_clock_is_the_clock_z_timestamp_new_stamps_with() {
    const AHEAD: u64 = 4_000_000_000;
    unsafe {
        // ARM 0
        every_door_answers(ZEXT_ERR_PROCESS_NOT_OPEN);

        let mut session = open_alone();

        // ARM 1
        let system = stamp(&session).expect("the system clock stamps");
        assert!(
            system >> 32 > 1_700_000_000 && system >> 32 < AHEAD,
            "the system clock's seconds, not any registered one's: {}",
            system >> 32
        );
        let later = stamp(&session).expect("the system clock stamps again");
        assert!(later > system, "one session's stamps strictly increase");

        // ARM 2
        CLOCK_SECS.store(AHEAD, Ordering::SeqCst);
        let read: zext_clock_read_fn = read_clock;
        let mut handle = 0u32;
        assert_eq!(
            zext_clock_source_register(&mut handle, Some(read), std::ptr::null_mut()),
            Z_OK
        );
        let first = stamp(&session).expect("the registered clock stamps");
        let second = stamp(&session).expect("and again");
        assert_eq!(first >> 32, AHEAD, "the registered clock's seconds");
        assert!(second > first, "a clock that stands still still counts up");
        assert_eq!(zext_clock_report(ZEXT_CLOCK_SYNC_ACQUIRED), Z_OK);

        // ARM 3
        CLOCK_SECS.store(0, Ordering::SeqCst);
        assert_eq!(
            stamp(&session),
            Err(Z_ERR_GENERIC),
            "a registered clock that cannot say the time leaves no stamp, and no fallback"
        );

        // ARM 4
        assert_eq!(zext_clock_source_unregister(handle), Z_OK);
        assert_eq!(zext_clock_source_unregister(handle), Z_EINVAL);
        let back = stamp(&session).expect("the system clock again");
        assert_eq!(
            back,
            second + 1,
            "the system clock is behind the last stamp, so the stamp goes on from it"
        );

        // ARM 5
        let mut handles = Vec::with_capacity(CLOCK_SOURCES);
        for _ in 0..CLOCK_SOURCES {
            let mut handle = u32::MAX;
            assert_eq!(
                zext_clock_source_register(&mut handle, Some(read), std::ptr::null_mut()),
                Z_OK
            );
            handles.push(handle);
        }
        let mut refused = u32::MAX;
        assert_eq!(
            zext_clock_source_register(&mut refused, Some(read), std::ptr::null_mut()),
            Z_ERR_OVERFLOW,
            "every place is taken"
        );
        assert_eq!(refused, u32::MAX, "a refused register writes no handle");
        let freed = handles
            .pop()
            .expect("CONTROL: the build keeps a clock place");
        assert_eq!(zext_clock_source_unregister(freed), Z_OK);
        assert_eq!(
            zext_clock_source_register(std::ptr::null_mut(), Some(read), std::ptr::null_mut()),
            Z_OK,
            "the place freed, taken with no handle asked for"
        );

        z_session_drop(z_session_move(&mut session));
        #[cfg(feature = "object-pool")]
        released_and_opened_again(&handles);
    }
}

/// ARM 6 and ARM 7, over the handles the earlier registry gave.
#[cfg(feature = "object-pool")]
unsafe fn released_and_opened_again(earlier: &[u32]) {
    use wz_capi_pico::object_pool::zext_object_pool_release;
    use wz_capi_pico::result::ZEXT_ERR_PROCESS_RELEASED;
    use wz_capi_pico::z_config_drop;

    // ARM 6
    assert_eq!(zext_object_pool_release(), Z_OK, "no object is held");
    every_door_answers(ZEXT_ERR_PROCESS_RELEASED);

    // ARM 7
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK, "a first object again");
    z_config_drop(z_config_move(&mut cfg));
    for handle in earlier {
        assert_eq!(
            zext_clock_source_unregister(*handle),
            Z_EINVAL,
            "the earlier registry's clocks went with it"
        );
    }
    let read: zext_clock_read_fn = read_clock;
    let mut handles = Vec::with_capacity(CLOCK_SOURCES);
    for _ in 0..CLOCK_SOURCES {
        let mut handle = u32::MAX;
        assert_eq!(
            zext_clock_source_register(&mut handle, Some(read), std::ptr::null_mut()),
            Z_OK,
            "the new registry holds every place empty"
        );
        handles.push(handle);
    }
    for handle in handles {
        assert_eq!(zext_clock_source_unregister(handle), Z_OK);
    }
}
