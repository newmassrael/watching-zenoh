// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An open is refused when the host's pool of threads has none left for its read task, and opens
//! again once threads come back.
//!
//! The pool is the process's (`wz_host_sync::THREADS`, the limit `HOST_THREADS`), so the test
//! holds every record of it, which no other test may share: it runs in a process of its own.

#![cfg(all(feature = "os-host", feature = "peer", any(unix, windows)))]

use std::ffi::CString;
use std::sync::{Arc, RwLock};

use wz_capi_c::abi::{z_moved_config_t, z_moved_session_t, z_owned_config_t, z_owned_session_t};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::result::{Z_ENETWORK, Z_OK};
use wz_capi_c::session::{z_close, z_open, z_session_drop, z_session_loan_mut};
use wz_host_sync::{spawn_fn, Thread};

/// Open a peer that listens on the loopback at a port the system chooses, with scouting off, and
/// close it again; the open's code.
fn open_and_close() -> i8 {
    // SAFETY: a zeroed config and session are the gravestones the default and the open overwrite;
    // the config is consumed by the open, and the session is closed and dropped here.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in [
            ("mode", r#""peer""#),
            ("scouting/multicast/enabled", "false"),
            ("listen/endpoints", r#"["tcp/127.0.0.1:0"]"#),
        ] {
            let (key, value) = (CString::new(key).unwrap(), CString::new(value).unwrap());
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
        if rc == Z_OK {
            let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
        }
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
        rc
    }
}

/// Threads of the pool, each held until `gate`'s writer lets go, made until the pool gives no
/// more.
fn hold_every_thread(gate: &Arc<RwLock<()>>) -> Vec<Thread> {
    let mut held = Vec::new();
    loop {
        let gate = gate.clone();
        match spawn_fn(move || {
            let _held = gate.read();
        }) {
            Some(thread) => held.push(thread),
            None => return held,
        }
    }
}

/// CONTROL: a peer opens with the pool free. With every thread of the pool held the open is
/// refused with `Z_ENETWORK`, as zenoh-pico's open answers a task it cannot start, and leaves
/// no thread held: the pool still gives none and, once the held threads are joined, every one.
/// The same open then succeeds. Turned red by a pool not of the size the declaration states for
/// the build (the session core's `HOST_THREADS`), by an open that runs without its read task,
/// or by a refused open that keeps a thread of the pool.
#[test]
fn an_open_past_the_hosts_threads_is_refused_and_opens_once_they_are_back() {
    assert_eq!(
        wz_host_sync::THREADS,
        wz_session_core::caps::HOST_THREADS,
        "the pool holds the threads the build's declaration states"
    );
    assert_eq!(
        open_and_close(),
        Z_OK,
        "CONTROL: a peer opens with the pool free"
    );

    let gate = Arc::new(RwLock::new(()));
    let shut = gate.write().unwrap();
    let held = hold_every_thread(&gate);
    assert_eq!(
        held.len(),
        wz_host_sync::THREADS,
        "a closed session gave every thread of its read task back"
    );
    assert_eq!(
        open_and_close(),
        Z_ENETWORK,
        "an open whose read task the pool has no thread for is refused"
    );
    assert!(
        spawn_fn(|| ()).is_none(),
        "the refused open took no thread of the pool"
    );

    drop(shut);
    for thread in held {
        thread.join();
    }
    let again = hold_every_thread(&Arc::new(RwLock::new(())));
    let free = again.len();
    for thread in again {
        thread.join();
    }
    assert_eq!(free, wz_host_sync::THREADS, "every held thread came back");
    assert_eq!(
        open_and_close(),
        Z_OK,
        "the open succeeds once the pool has threads again"
    );
}
