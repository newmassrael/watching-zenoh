// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A scout's window lies in storage lent for its call and in nothing of the library's: two scouts
//! at once, on two threads or one asked from inside another's callback, each run a window of their
//! own and find the node that answers, where one table the library kept made the second wait for
//! the first or refused it. The Hellos are the test's own, sent from a socket of the scouting
//! group (`super::scout_group`).
#![cfg(all(feature = "scout", target_os = "linux"))]

use std::ffi::{c_void, CString};
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use wz_capi_pico::scout::{
    z_closure_hello, z_closure_hello_move, z_hello_zid, z_loaned_hello_t, z_owned_closure_hello_t,
    z_scout, Z_CONFIG_MULTICAST_LOCATOR_KEY, Z_CONFIG_SCOUTING_TIMEOUT_KEY,
};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_owned_config_t, zp_config_insert, Z_OK,
};
use wz_host_test_support::free_port;

use super::scout_group::{group_at, hello, Answering};

/// The scouting group of these tests, one no other test of the crate scouts on.
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 227);

/// The zid the test's Hello names, in its wire form, and as a scout hands it over.
const NODE: [u8; 4] = [0x5a, 0x11, 0x0d, 0x0e];
const NODE_ID: [u8; 16] = [0x5a, 0x11, 0x0d, 0x0e, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// The locator the test's Hello names; nothing is dialled.
const LOCATOR: &str = "tcp/127.0.0.1:7447";

/// A config that scouts `group` for `budget_ms`.
unsafe fn scouting(group: &str, budget_ms: u32) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in [
        (Z_CONFIG_MULTICAST_LOCATOR_KEY, group.to_owned()),
        (Z_CONFIG_SCOUTING_TIMEOUT_KEY, budget_ms.to_string()),
    ] {
        let value = CString::new(value).unwrap();
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), key, value.as_ptr()),
            Z_OK
        );
    }
    cfg
}

/// Scout with `config` through `z_scout`, each Hello handed to `call` with `context`: what
/// `z_scout` answered.
unsafe fn scout_with(
    mut config: z_owned_config_t,
    call: unsafe extern "C" fn(*mut z_loaned_hello_t, *mut c_void),
    context: *mut c_void,
) -> i8 {
    let mut closure: z_owned_closure_hello_t = std::mem::zeroed();
    assert_eq!(
        z_closure_hello(&mut closure, Some(call), None, context),
        Z_OK
    );
    z_scout(
        z_config_move(&mut config),
        z_closure_hello_move(&mut closure),
        std::ptr::null(),
    )
}

/// Keep the zid of each Hello in the `Mutex<Vec<[u8; 16]>>` at `context`.
unsafe extern "C" fn keep_zid(hello: *mut z_loaned_hello_t, context: *mut c_void) {
    let seen = &*(context as *const Mutex<Vec<[u8; 16]>>);
    seen.lock().expect("the zids").push(z_hello_zid(hello).id);
}

/// What a scout whose callback scouts again saw: the outer scout's zids, and the inner scout's
/// answer and zids, asked on the first Hello.
struct Nested {
    group: String,
    outer: Mutex<Vec<[u8; 16]>>,
    inner: Mutex<Option<(i8, Vec<[u8; 16]>)>>,
}

/// Keep the Hello's zid, and on the first scout `Nested::group` again from inside the callback.
unsafe extern "C" fn scout_again(hello: *mut z_loaned_hello_t, context: *mut c_void) {
    let nested = &*(context as *const Nested);
    nested
        .outer
        .lock()
        .expect("the zids")
        .push(z_hello_zid(hello).id);
    let mut inner = nested.inner.lock().expect("the inner scout");
    if inner.is_none() {
        let seen = Mutex::new(Vec::new());
        let answered = scout_with(
            scouting(&nested.group, 500),
            keep_zid,
            &seen as *const Mutex<Vec<[u8; 16]>> as *mut c_void,
        );
        *inner = Some((answered, seen.into_inner().expect("the zids")));
    }
}

/// A scout asked from inside a scout's callback runs a window of its own and finds the node that
/// answers it, as the scout around it did (the CONTROL). Turned red by a window that takes memory
/// one scout at a time holds, which refuses the scout inside it.
#[test]
fn a_scout_asked_from_a_scouts_callback_runs_a_window_of_its_own() {
    let _program = crate::programs::admit();
    let port = free_port();
    let answering = Answering::on(GROUP, port);
    answering.answer_with(hello(&NODE, LOCATOR));
    let nested = Nested {
        group: group_at(GROUP, port),
        outer: Mutex::new(Vec::new()),
        inner: Mutex::new(None),
    };
    // SAFETY: the context outlives the scout, which consumes the config and the closure.
    let answered = unsafe {
        scout_with(
            scouting(&nested.group, 500),
            scout_again,
            &nested as *const Nested as *mut c_void,
        )
    };
    assert_eq!(answered, Z_OK);
    assert_eq!(
        nested.outer.into_inner().expect("the zids"),
        [NODE_ID],
        "CONTROL: the outer scout found the node"
    );
    assert_eq!(
        nested.inner.into_inner().expect("the inner scout"),
        Some((Z_OK, vec![NODE_ID])),
        "the scout asked from its callback ran and found the node"
    );
    assert!(
        answering.scouts() >= 2,
        "each scout sent a Scout of its own"
    );
}

/// A scout on one thread runs its window while another thread's scout runs a longer one, and
/// finds the node that answers it, well before the longer one ends. Turned red by a window that
/// waits for memory another thread's window holds, which spends its budget waiting.
#[test]
fn a_scout_on_another_thread_does_not_wait_for_one_that_runs() {
    let _program = crate::programs::admit();
    let quiet = group_at(GROUP, free_port());
    let port = free_port();
    let answering = Answering::on(GROUP, port);
    answering.answer_with(hello(&NODE, LOCATOR));
    // SAFETY: the thread's own zids outlive the scout, which consumes the config and the closure.
    let long = std::thread::spawn(move || unsafe {
        let seen = Mutex::new(Vec::<[u8; 16]>::new());
        scout_with(
            scouting(&quiet, 3_000),
            keep_zid,
            &seen as *const Mutex<Vec<[u8; 16]>> as *mut c_void,
        )
    });
    std::thread::sleep(Duration::from_millis(200));
    let started = Instant::now();
    let seen = Mutex::new(Vec::new());
    // SAFETY: as the thread's.
    let answered = unsafe {
        scout_with(
            scouting(&group_at(GROUP, port), 500),
            keep_zid,
            &seen as *const Mutex<Vec<[u8; 16]>> as *mut c_void,
        )
    };
    let took = started.elapsed();
    assert_eq!(answered, Z_OK);
    assert_eq!(
        seen.into_inner().expect("the zids"),
        [NODE_ID],
        "the scout ran its window while the other ran"
    );
    assert!(took < Duration::from_millis(2_500), "{took:?}");
    assert_eq!(long.join().expect("the long scout"), Z_OK);
    assert!(answering.scouts() >= 1);
}
