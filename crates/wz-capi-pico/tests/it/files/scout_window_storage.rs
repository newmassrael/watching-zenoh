// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A scout's window lies in storage lent for its call and in nothing of the library's: two scouts
//! at once, on two threads or one asked from inside another's callback, each run a window of their
//! own and find the node that answers, where one table the library kept made the second wait for
//! the first or refused it. The Hellos are the test's own, sent from a socket of the scouting
//! group (`super::scout_group`). With `scout-storage` the window lies in storage the test lends
//! through `zext_scout_in`, and the same holds of it.
#![cfg(all(feature = "scout", target_os = "linux"))]

use std::ffi::{c_void, CString};
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use wz_capi_pico::scout::{
    z_closure_hello, z_closure_hello_move, z_hello_zid, z_loaned_hello_t, z_owned_closure_hello_t,
    z_scout, Z_CONFIG_MULTICAST_LOCATOR_KEY, Z_CONFIG_SCOUTING_TIMEOUT_KEY,
};
#[cfg(feature = "scout-storage")]
use wz_capi_pico::scout::{zext_scout_in, zext_scout_storage_size};
#[cfg(feature = "scout-storage")]
use wz_capi_pico::z_config_loan;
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
#[cfg(feature = "link-tcp")]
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
#[cfg(feature = "link-udp")]
#[cfg(feature = "link-tcp")]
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
#[cfg(feature = "link-udp")]
#[cfg(feature = "link-tcp")]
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

/// Storage a test lends a scout's window, aligned as the window asks.
#[cfg(feature = "scout-storage")]
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Aligned([u8; 16]);

/// The bytes of `storage`, in order.
#[cfg(feature = "scout-storage")]
fn bytes_of(storage: &mut [Aligned]) -> &mut [u8] {
    let len = std::mem::size_of_val(storage);
    // SAFETY: `Aligned` is sixteen bytes and nothing else, so the chunks are `len` bytes in order.
    unsafe { std::slice::from_raw_parts_mut(storage.as_mut_ptr().cast::<u8>(), len) }
}

/// The bytes `zext_scout_storage_size` answers for a scout of `config`.
#[cfg(feature = "scout-storage")]
unsafe fn storage_size(config: &z_owned_config_t) -> usize {
    let mut need = 0usize;
    assert_eq!(
        zext_scout_storage_size(z_config_loan(config), &mut need),
        Z_OK
    );
    need
}

/// Scout with `config` through `zext_scout_in` over the first `len` bytes of `storage`, each
/// Hello's zid kept: what the door answered, and the zids.
#[cfg(feature = "scout-storage")]
unsafe fn scout_in(
    mut config: z_owned_config_t,
    storage: &mut [Aligned],
    len: usize,
) -> (i8, Vec<[u8; 16]>) {
    assert!(len <= std::mem::size_of_val(storage));
    let seen = Mutex::new(Vec::new());
    let mut closure: z_owned_closure_hello_t = std::mem::zeroed();
    assert_eq!(
        z_closure_hello(
            &mut closure,
            Some(keep_zid),
            None,
            &seen as *const Mutex<Vec<[u8; 16]>> as *mut c_void,
        ),
        Z_OK
    );
    let answered = zext_scout_in(
        z_config_move(&mut config),
        z_closure_hello_move(&mut closure),
        std::ptr::null(),
        storage.as_mut_ptr().cast(),
        len,
    );
    (answered, seen.into_inner().expect("the zids"))
}

/// A scout through `zext_scout_in` finds the node `z_scout` finds (the CONTROL), writes nothing
/// past the bytes `zext_scout_storage_size` answered, and holds nothing once it returns: the same
/// storage zeroed and scouted again finds the same node. Turned red by a window laid past the size
/// the door answers, or one that keeps what it needs anywhere but the storage it is lent.
#[cfg(feature = "scout-storage")]
#[test]
#[cfg(feature = "link-udp")]
#[cfg(feature = "link-tcp")]
fn a_scout_in_lent_storage_finds_what_z_scout_finds_and_holds_nothing_after() {
    let _program = crate::programs::admit();
    let port = free_port();
    let answering = Answering::on(GROUP, port);
    answering.answer_with(hello(&NODE, LOCATOR));
    let group = group_at(GROUP, port);
    let seen = Mutex::new(Vec::new());
    // SAFETY: the zids outlive the scout, which consumes the config and the closure.
    let control = unsafe {
        scout_with(
            scouting(&group, 500),
            keep_zid,
            &seen as *const Mutex<Vec<[u8; 16]>> as *mut c_void,
        )
    };
    assert_eq!(
        (control, seen.into_inner().expect("the zids")),
        (Z_OK, vec![NODE_ID]),
        "CONTROL: z_scout found the node"
    );
    // SAFETY: the config is the test's, let go of by the scout below.
    let (config, need) = unsafe {
        let config = scouting(&group, 500);
        let need = storage_size(&config);
        (config, need)
    };
    assert!(need > 0);
    let mut storage = vec![Aligned([0xA5; 16]); need.div_ceil(16).saturating_add(1)];
    let mut config = Some(config);
    for round in 0..2 {
        // SAFETY: the config is handed over and consumed; the storage is the test's for the call.
        let scouted = unsafe {
            let config = config.take().unwrap_or_else(|| scouting(&group, 500));
            scout_in(config, &mut storage, need)
        };
        assert_eq!(scouted, (Z_OK, vec![NODE_ID]), "round {round}");
        assert!(
            bytes_of(&mut storage)
                .get(need..)
                .is_some_and(|past| past.iter().all(|byte| *byte == 0xA5)),
            "round {round}: nothing past the size answered is written"
        );
        if let Some(lent) = bytes_of(&mut storage).get_mut(..need) {
            lent.fill(0);
        }
    }
    assert!(
        answering.scouts() >= 3,
        "each scout sent a Scout of its own"
    );
}

/// A scout through `zext_scout_in` on one thread runs its window while another thread's runs a
/// longer one over storage of its own, and finds the node that answers it well before the longer
/// one ends. Turned red by a window that waits for memory another thread's window holds.
#[cfg(feature = "scout-storage")]
#[test]
#[cfg(feature = "link-udp")]
#[cfg(feature = "link-tcp")]
fn a_scout_in_its_own_storage_does_not_wait_for_another_threads() {
    let _program = crate::programs::admit();
    let quiet = group_at(GROUP, free_port());
    let port = free_port();
    let answering = Answering::on(GROUP, port);
    answering.answer_with(hello(&NODE, LOCATOR));
    // SAFETY: the config is consumed by the scout, over storage the thread holds for the call.
    let long = std::thread::spawn(move || unsafe {
        let config = scouting(&quiet, 3_000);
        let need = storage_size(&config);
        let mut storage = vec![Aligned([0; 16]); need.div_ceil(16)];
        scout_in(config, &mut storage, need).0
    });
    std::thread::sleep(Duration::from_millis(200));
    let started = Instant::now();
    // SAFETY: as the thread's.
    let scouted = unsafe {
        let config = scouting(&group_at(GROUP, port), 500);
        let need = storage_size(&config);
        let mut storage = vec![Aligned([0; 16]); need.div_ceil(16)];
        scout_in(config, &mut storage, need)
    };
    let took = started.elapsed();
    assert_eq!(
        scouted,
        (Z_OK, vec![NODE_ID]),
        "the scout ran its window while the other ran"
    );
    assert!(took < Duration::from_millis(2_500), "{took:?}");
    assert_eq!(long.join().expect("the long scout"), Z_OK);
}
