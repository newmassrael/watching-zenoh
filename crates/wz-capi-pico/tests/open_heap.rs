// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What the pico C ABI on the cooperative engine allocates to open a session, phase by phase: the
//! process pools a program's first config reserves, a peer's open on a listening port, its read
//! task, one entity of each kind the build has declared on it, and a client's open that dials it, its
//! read task and one entity of each kind on it. One line per phase and one per size the phase
//! allocated, largest first:
//!
//! ```text
//! open-heap: <phase> allocs=<n> bytes=<b> peak_rise=<p> live_rise=<l>
//! open-heap:   size=<s> count=<c>
//! ```
//!
//! `bytes` is every allocation of the phase, `peak_rise` the most the live heap rose over
//! what it was when the phase began, and `live_rise` what it rose by at its end: what the phase
//! left reserved. The sizes name the reservations (the process pools are one allocation of theirs),
//! which is what a measurement of the library's memory against zenoh-pico's is read from. A
//! session's arena is not among them: on a host it is the system's fresh pages, not the heap's.
//!
//! The allocator is installed as this executable's own (`#[global_allocator]`), which is why the
//! file is an executable of its own, and its one test is `#[ignore]`d: a MEASUREMENT, it asserts
//! that each step answers `Z_OK`, and that a build whose tables take their memory at the open
//! allocates nothing for the entities declared after it.

#![cfg(feature = "link-tcp")]
use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::time::Duration;

use wz_capi_pico::abi::z_owned_keyexpr_t;
use wz_capi_pico::{
    z_close, z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_config_move, z_declare_keyexpr, z_declare_publisher, z_declare_subscriber, z_keyexpr_move,
    z_loaned_sample_t, z_open, z_owned_closure_sample_t, z_owned_config_t, z_owned_publisher_t,
    z_owned_session_t, z_owned_subscriber_t, z_publisher_move, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_subscriber_move, z_undeclare_keyexpr,
    z_undeclare_publisher, z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, zp_start_read_task, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// How many allocations the record keeps; one past them is counted and not recorded.
const RECORDS: usize = 16_384;

/// The phase each recorded allocation was made in, 0 for none, and its size.
static PHASES: [AtomicU8; RECORDS] = [const { AtomicU8::new(0) }; RECORDS];
static SIZES: [AtomicUsize; RECORDS] = [const { AtomicUsize::new(0) }; RECORDS];
static NEXT: AtomicUsize = AtomicUsize::new(0);
/// The phase now, 0 while none is measured.
static PHASE: AtomicU8 = AtomicU8::new(0);
/// The bytes allocated and not freed, by every thread, and the most they reached since the phase
/// began.
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

/// Record an allocation of `size` bytes in the phase now; touches no heap.
fn record(size: usize) {
    let live = LIVE.fetch_add(size, Ordering::SeqCst) + size;
    PEAK.fetch_max(live, Ordering::SeqCst);
    let phase = PHASE.load(Ordering::SeqCst);
    if phase == 0 {
        return;
    }
    let at = NEXT.fetch_add(1, Ordering::SeqCst);
    if let (Some(phase_cell), Some(size_cell)) = (PHASES.get(at), SIZES.get(at)) {
        size_cell.store(size, Ordering::SeqCst);
        phase_cell.store(phase, Ordering::SeqCst);
    }
}

/// The allocator this executable runs on: the system's, every call recorded.
struct Recording;

// SAFETY: every call is forwarded to the system allocator unchanged.
unsafe impl GlobalAlloc for Recording {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            record(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::SeqCst);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let moved = unsafe { System.realloc(ptr, layout, new_size) };
        if !moved.is_null() {
            LIVE.fetch_sub(layout.size(), Ordering::SeqCst);
            record(new_size);
        }
        moved
    }
}

#[global_allocator]
static ALLOCATOR: Recording = Recording;

/// The phases, in the order they run.
const PHASE_NAMES: [&str; 7] = [
    "first-config",
    "peer-open",
    "peer-read-task",
    "peer-entities",
    "client-open",
    "client-read-task",
    "client-entities",
];

/// Run `step` as phase `phase` (from 1), print what it allocated and answer how many allocations
/// it made.
fn measured(phase: u8, step: impl FnOnce()) -> usize {
    let first = NEXT.load(Ordering::SeqCst);
    let live = LIVE.load(Ordering::SeqCst);
    PEAK.store(live, Ordering::SeqCst);
    PHASE.store(phase, Ordering::SeqCst);
    step();
    PHASE.store(0, Ordering::SeqCst);
    let last = NEXT.load(Ordering::SeqCst).min(RECORDS);
    let peak = PEAK.load(Ordering::SeqCst);
    let end = LIVE.load(Ordering::SeqCst);
    let mut sizes: Vec<usize> = (first..last)
        .filter(|&at| PHASES[at].load(Ordering::SeqCst) == phase)
        .map(|at| SIZES[at].load(Ordering::SeqCst))
        .collect();
    let bytes: usize = sizes.iter().sum();
    let name = PHASE_NAMES[usize::from(phase) - 1];
    println!(
        "open-heap: {name} allocs={} bytes={bytes} peak_rise={} live_rise={}",
        sizes.len(),
        peak.saturating_sub(live),
        end as isize - live as isize,
    );
    let allocations = sizes.len();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    let mut at = 0;
    let mut shown = 0;
    while at < sizes.len() && shown < 24 {
        let size = sizes[at];
        let count = sizes[at..].iter().take_while(|&&s| s == size).count();
        println!("open-heap:   size={size} count={count}");
        at += count;
        shown += 1;
    }
    allocations
}

/// A config of `mode` with `endpoint` under `key`.
unsafe fn config(mode: &std::ffi::CStr, key: u8, endpoint: &str) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { z_config_default(&mut cfg) }, Z_OK);
    assert_eq!(
        unsafe {
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                mode.as_ptr(),
            )
        },
        Z_OK
    );
    let endpoint = CString::new(endpoint).expect("an endpoint has no NUL");
    assert_eq!(
        unsafe { zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()) },
        Z_OK
    );
    cfg
}

/// Open a session of `cfg`.
unsafe fn open(mut cfg: z_owned_config_t) -> z_owned_session_t {
    let mut session: z_owned_session_t = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe { z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) },
        Z_OK
    );
    session
}

/// Start the read task of `session` and let it run.
unsafe fn read_task(session: &mut z_owned_session_t) {
    assert_eq!(
        unsafe { zp_start_read_task(z_session_loan_mut(session), std::ptr::null()) },
        Z_OK
    );
    std::thread::sleep(Duration::from_millis(200));
}

/// The view of `key`.
unsafe fn view(key: &std::ffi::CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe { z_view_keyexpr_from_str(&mut view, key.as_ptr()) },
        Z_OK
    );
    view
}

/// The C sample callback of the measured subscribers: nothing is published, so it is never called.
unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, _ctx: *mut c_void) {}

/// The C query callback of the measured queryable: nothing is asked, so it is never called.
#[cfg(feature = "queryable")]
unsafe extern "C" fn on_query(_query: *const wz_capi_pico::z_loaned_query_t, _ctx: *mut c_void) {}

/// A closure over [`on_sample`].
unsafe fn sample_closure() -> z_owned_closure_sample_t {
    let mut closure: z_owned_closure_sample_t = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe { z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut()) },
        Z_OK
    );
    closure
}

/// One entity of each kind the build has, held by the program until it is let go of.
struct Entities {
    keyexpr: z_owned_keyexpr_t,
    subscriber: z_owned_subscriber_t,
    publisher: z_owned_publisher_t,
    #[cfg(feature = "queryable")]
    queryable: wz_capi_pico::z_owned_queryable_t,
    #[cfg(feature = "query")]
    querier: wz_capi_pico::z_owned_querier_t,
    #[cfg(feature = "liveliness")]
    token: wz_capi_pico::liveliness::z_owned_liveliness_token_t,
    #[cfg(feature = "liveliness")]
    watcher: z_owned_subscriber_t,
}

impl Entities {
    /// Declare one of each kind on `session`, each of a key of its own.
    unsafe fn declare(session: &z_owned_session_t) -> Self {
        unsafe {
            let session = z_session_loan(session);
            // Each handle starts as the empty one its declare writes over.
            let mut held: Self = std::mem::zeroed();
            assert_eq!(
                z_declare_keyexpr(
                    session,
                    &mut held.keyexpr,
                    z_view_keyexpr_loan(&view(c"demo/one/key")),
                ),
                Z_OK
            );
            assert_eq!(
                z_declare_subscriber(
                    session,
                    &mut held.subscriber,
                    z_view_keyexpr_loan(&view(c"demo/one/subscriber")),
                    z_closure_sample_move(&mut sample_closure()),
                    std::ptr::null(),
                ),
                Z_OK
            );
            assert_eq!(
                z_declare_publisher(
                    session,
                    &mut held.publisher,
                    z_view_keyexpr_loan(&view(c"demo/one/publisher")),
                    std::ptr::null(),
                ),
                Z_OK
            );
            #[cfg(feature = "queryable")]
            {
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    wz_capi_pico::z_closure_query(
                        &mut closure,
                        Some(on_query),
                        None,
                        std::ptr::null_mut(),
                    ),
                    Z_OK
                );
                assert_eq!(
                    wz_capi_pico::z_declare_queryable(
                        session,
                        &mut held.queryable,
                        z_view_keyexpr_loan(&view(c"demo/one/queryable")),
                        wz_capi_pico::z_closure_query_move(&mut closure),
                        std::ptr::null(),
                    ),
                    Z_OK
                );
            }
            #[cfg(feature = "query")]
            assert_eq!(
                wz_capi_pico::z_declare_querier(
                    session,
                    &mut held.querier,
                    z_view_keyexpr_loan(&view(c"demo/one/querier")),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            #[cfg(feature = "liveliness")]
            {
                use wz_capi_pico::liveliness::{
                    z_liveliness_declare_subscriber, z_liveliness_declare_token,
                };
                assert_eq!(
                    z_liveliness_declare_token(
                        session,
                        &mut held.token,
                        z_view_keyexpr_loan(&view(c"demo/one/token")),
                        std::ptr::null(),
                    ),
                    Z_OK
                );
                assert_eq!(
                    z_liveliness_declare_subscriber(
                        session,
                        &mut held.watcher,
                        z_view_keyexpr_loan(&view(c"demo/one/watcher")),
                        z_closure_sample_move(&mut sample_closure()),
                        std::ptr::null_mut(),
                    ),
                    Z_OK
                );
            }
            held
        }
    }

    /// Undeclare each of them from `session`.
    unsafe fn undeclare(mut self, session: &z_owned_session_t) {
        unsafe {
            #[cfg(feature = "liveliness")]
            {
                use wz_capi_pico::liveliness::{z_liveliness_token_drop, z_liveliness_token_move};
                z_liveliness_token_drop(z_liveliness_token_move(&mut self.token));
                assert_eq!(
                    z_undeclare_subscriber(z_subscriber_move(&mut self.watcher)),
                    Z_OK
                );
            }
            #[cfg(feature = "query")]
            assert_eq!(
                wz_capi_pico::z_undeclare_querier(wz_capi_pico::z_querier_move(&mut self.querier)),
                Z_OK
            );
            #[cfg(feature = "queryable")]
            assert_eq!(
                wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(
                    &mut self.queryable
                )),
                Z_OK
            );
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut self.publisher)),
                Z_OK
            );
            assert_eq!(
                z_undeclare_subscriber(z_subscriber_move(&mut self.subscriber)),
                Z_OK
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(session), z_keyexpr_move(&mut self.keyexpr)),
                Z_OK
            );
        }
    }
}

/// Declare one entity of each kind on `session` as phase `phase`. Turned red, in a build whose
/// tables take their memory at the open, by a declare that takes a row, a key or a handle of the
/// allocator.
unsafe fn measured_entities(phase: u8, session: &z_owned_session_t) -> Entities {
    let mut entities = None;
    let allocations = measured(phase, || {
        entities = Some(unsafe { Entities::declare(session) });
    });
    if cfg!(not(feature = "tables-on-use")) {
        assert_eq!(
            allocations, 0,
            "the session took its entities' memory at the open"
        );
    }
    entities.expect("declared above")
}

#[test]
#[ignore = "a measurement of the heap a session's open takes; run with --ignored --nocapture"]
fn the_heap_a_session_takes_to_open_measured() {
    let endpoint = format!("tcp/127.0.0.1:{}", free_port());
    // SAFETY (every unsafe call below): the handles are this test's, made and used on this thread.
    let mut peer_cfg = None;
    measured(1, || {
        peer_cfg = Some(unsafe { config(c"peer", Z_CONFIG_LISTEN_KEY, &endpoint) });
    });
    let mut peer = None;
    measured(2, || {
        peer = Some(unsafe { open(peer_cfg.take().expect("made above")) });
    });
    let mut peer = peer.expect("opened above");
    measured(3, || unsafe { read_task(&mut peer) });
    let on_peer = unsafe { measured_entities(4, &peer) };
    let client_cfg = unsafe { config(c"client", Z_CONFIG_CONNECT_KEY, &endpoint) };
    let mut client = None;
    measured(5, || {
        client = Some(unsafe { open(client_cfg) });
    });
    let mut client = client.expect("opened above");
    measured(6, || unsafe { read_task(&mut client) });
    let on_client = unsafe { measured_entities(7, &client) };
    unsafe {
        on_client.undeclare(&client);
        on_peer.undeclare(&peer);
    }
    for session in [&mut client, &mut peer] {
        unsafe {
            z_close(z_session_loan_mut(session), std::ptr::null());
            z_session_drop(z_session_move(session));
        }
    }
}
