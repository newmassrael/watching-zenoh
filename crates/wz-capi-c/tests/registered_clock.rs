// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A clock a C program registers is the clock of a node that holds one, which `z_timestamp_new`
//! stamps with (the clock of the observation plane, the `clock-source` capability).
//!
//! One test, in a process of its own, because the registry is the process's: the arms run in order
//! against it, and a second test in this binary would see what the first registered.
//!
//! * ARM 0, no first object yet: the registry is the process's instruments', which the first config
//!   opens, so every door is refused as not open, no handle is written, and the clock is let go of.
//! * ARM 1, a clock registered before either session is opened: the peer whose role stamps gives the
//!   registered clock's seconds. The CONTROL is a peer whose role holds no clock, which is given the
//!   system's time (`zenoh/src/api/session.rs` @
//!   `Called when the runtime is not initialized with an HLC.`).
//! * ARM 2, the reports a program may make of its clock are taken.
//! * ARM 3, the clock removed by its handle, once, and its drop run.
//!
//! Neither session names a locator nor scouts, and the program drives both: the registry is the
//! subject, and nothing of the host's is opened.

#![cfg(all(
    feature = "clock-source",
    feature = "config-drive",
    feature = "peer",
    feature = "timestamping"
))]

use wz_test_panics as _;

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicU32, Ordering};

use wz_capi_c::abi::{z_moved_config_t, z_moved_session_t, z_owned_config_t, z_owned_session_t};
use wz_capi_c::clock_source::{
    wz_capi_c_clock_report, wz_capi_c_clock_source_register, wz_capi_c_clock_source_unregister,
    WZ_CAPI_C_CLOCK_HOLDOVER_EXPIRED, WZ_CAPI_C_CLOCK_SYNC_ACQUIRED, WZ_CAPI_C_CLOCK_SYNC_LOST,
};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::drive_mode::{wz_capi_c_config_set_drive, WZ_CAPI_C_DRIVE_APPLICATION};
use wz_capi_c::result::{ZResult, WZ_CAPI_C_E_NOT_OPEN, Z_EINVAL, Z_OK};
use wz_capi_c::session::{z_open, z_session_drop, z_session_loan};
use wz_capi_c::timestamp::{z_timestamp_new, z_timestamp_ntp64_time, z_timestamp_t};

/// What the registered clock reads: behind the system clock, so the two are told apart.
const REGISTERED_SECS: u64 = 1_700_000_000;

unsafe extern "C" fn read_clock(secs: *mut u64, nanos: *mut u32, _context: *mut c_void) -> i8 {
    // SAFETY: the registry hands two writable outputs.
    unsafe {
        *secs = REGISTERED_SECS;
        *nanos = 0;
    }
    0
}

/// How many of the clocks [`register`] was given have been let go of.
static DROPS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_a_drop(_context: *mut c_void) {
    DROPS.fetch_add(1, Ordering::SeqCst);
}

/// Register [`read_clock`]: the code, and the handle, `u32::MAX` where none was written.
fn register() -> (ZResult, u32) {
    let mut handle = u32::MAX;
    // SAFETY: a read and a drop safe to call from any thread, no context, a writable handle.
    let code = unsafe {
        wz_capi_c_clock_source_register(
            &mut handle,
            Some(read_clock),
            Some(count_a_drop),
            std::ptr::null_mut(),
        )
    };
    (code, handle)
}

/// A peer with no locator that scouts nothing, whose role stamps where `stamps`, driven by this
/// test.
fn peer(stamps: bool) -> z_owned_session_t {
    let stamping = format!("{{ enabled: {{ peer: {stamps} }} }}");
    // SAFETY: the config and the session are locals, and the open consumes the config.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        for (key, value) in [
            ("mode", "\"peer\""),
            ("listen/endpoints", "[]"),
            ("scouting/multicast/enabled", "false"),
            ("timestamping", stamping.as_str()),
        ] {
            let (key, value) = (CString::new(key).unwrap(), CString::new(value).unwrap());
            assert_eq!(
                zc_config_insert_json5(
                    z_config_loan_mut(&mut config),
                    key.as_ptr(),
                    value.as_ptr()
                ),
                Z_OK,
                "{key:?}"
            );
        }
        assert_eq!(
            wz_capi_c_config_set_drive(z_config_loan_mut(&mut config), WZ_CAPI_C_DRIVE_APPLICATION),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(
                &mut session,
                (&mut config as *mut z_owned_config_t).cast::<z_moved_config_t>(),
                std::ptr::null(),
            ),
            Z_OK
        );
        session
    }
}

/// The seconds of a timestamp `session` makes.
fn stamped_secs(session: &z_owned_session_t) -> u64 {
    // SAFETY: a live session of the test's and a local timestamp.
    unsafe {
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        assert_eq!(z_timestamp_new(&mut stamp, z_session_loan(session)), Z_OK);
        z_timestamp_ntp64_time(&stamp) >> 32
    }
}

/// Turned red by an engine whose node clock does not read the registry, by a session of no clock
/// that is given the registered one's time, by a handle that is not spent once it is removed, or by
/// a clock let go of with no drop or before it leaves.
#[test]
fn a_registered_clock_is_the_stamping_nodes_clock() {
    // ARM 0
    assert_eq!(register(), (WZ_CAPI_C_E_NOT_OPEN, u32::MAX));
    assert_eq!(DROPS.swap(0, Ordering::SeqCst), 1, "refused and let go of");
    assert_eq!(wz_capi_c_clock_source_unregister(0), WZ_CAPI_C_E_NOT_OPEN);
    assert_eq!(
        wz_capi_c_clock_report(WZ_CAPI_C_CLOCK_SYNC_ACQUIRED),
        WZ_CAPI_C_E_NOT_OPEN
    );
    // SAFETY: the config is a local, made and dropped once.
    unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        wz_capi_c::config::z_config_drop(
            (&mut config as *mut z_owned_config_t).cast::<z_moved_config_t>(),
        );
    }

    // ARM 1
    let (registered, handle) = register();
    assert_eq!(registered, Z_OK);
    assert_ne!(handle, u32::MAX, "the handle was written");
    let (stamping, plain) = (peer(true), peer(false));
    assert_eq!(stamped_secs(&stamping), REGISTERED_SECS);
    assert!(
        stamped_secs(&plain) > REGISTERED_SECS,
        "CONTROL: a node with no clock is given the system's time"
    );
    for mut session in [stamping, plain] {
        // SAFETY: a session the open wrote, let go of once.
        unsafe {
            z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
    }

    // ARM 2
    for event in [
        WZ_CAPI_C_CLOCK_SYNC_ACQUIRED,
        WZ_CAPI_C_CLOCK_SYNC_LOST,
        WZ_CAPI_C_CLOCK_HOLDOVER_EXPIRED,
    ] {
        assert_eq!(wz_capi_c_clock_report(event), Z_OK);
    }

    // ARM 3
    assert_eq!(DROPS.load(Ordering::SeqCst), 0, "held while registered");
    assert_eq!(wz_capi_c_clock_source_unregister(handle), Z_OK);
    assert_eq!(DROPS.load(Ordering::SeqCst), 1, "let go of as it leaves");
    assert_eq!(
        wz_capi_c_clock_source_unregister(handle),
        Z_EINVAL,
        "a handle is spent once it is removed"
    );
}
