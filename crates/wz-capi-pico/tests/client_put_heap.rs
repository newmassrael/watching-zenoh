// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a client's put to the peer it dials allocates once its session opened: nothing. A session
//! listens on the loopback and declares a subscriber, a client dials it and puts on the
//! subscriber's key, each session on its read task, as zenoh-pico's multi-threaded programs run
//! them; once the subscriber has heard the client and the warm-up puts are made, every allocation
//! of every thread in the counted puts is recorded with the stack that made it. The shape is the
//! client role of `tests/c/pico_no_heap_after_open.c`, which Layer C1nh runs against the library
//! without `std`, over TCP and from a client, which the pair of
//! `tests/no_heap_after_open.rs` (two peers over the program's own transport) does not reach.
//!
//! The C library's allocator is stood in front of by this executable's own `malloc` and its kin,
//! which is why the file is an executable of its own, and why it is one of a host whose C library is
//! glibc, whose allocator names the entries it stands in front of (`__libc_malloc`). A build of a
//! sanitizer (`wz_sanitized`, `build.rs`) has none: its runtime stands in front of the same
//! entries, and the loader enters this `malloc` while that runtime starts, before the shadow
//! memory the instrumented count reads is mapped.

#![cfg(feature = "link-tcp")]
#![cfg(all(target_os = "linux", target_env = "gnu", not(wz_sanitized)))]

use std::backtrace::Backtrace;
use std::cell::Cell;
use std::ffi::{c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber, z_loaned_sample_t,
    z_open, z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t,
    z_owned_subscriber_t, z_put, z_session_drop, z_session_loan, z_session_loan_mut,
    z_session_move, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, zp_start_read_task,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// Whether the allocations made now are counted.
static COUNTING: AtomicBool = AtomicBool::new(false);
/// The allocations counted.
static COUNTED: AtomicUsize = AtomicUsize::new(0);
/// The stacks of the first `STACKS` allocations counted, with their sizes.
static TAKEN: Mutex<Vec<(usize, Backtrace)>> = Mutex::new(Vec::new());
/// How many stacks are kept: the first few name each site a put takes on every round.
const STACKS: usize = 8;

thread_local! {
    /// Whether this thread is recording a stack, whose own allocations are not counted. A
    /// `const` initialisation of a type with no destructor, so reading it inside the allocator
    /// does not itself allocate.
    static RECORDING: Cell<bool> = const { Cell::new(false) };
}

/// Count an allocation of `size` bytes made now, and keep its stack while fewer than `STACKS`
/// are kept.
fn counted(size: usize) {
    if !COUNTING.load(Ordering::SeqCst) {
        return;
    }
    let entered = RECORDING
        .try_with(|recording| !recording.replace(true))
        .unwrap_or(false);
    if !entered {
        return;
    }
    if COUNTED.fetch_add(1, Ordering::SeqCst) < STACKS {
        let stack = Backtrace::force_capture();
        TAKEN
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((size, stack));
    }
    let _ = RECORDING.try_with(|recording| recording.set(false));
}

// The C library's own allocator, which the definitions below stand in front of, as the C program
// of Layer C1nh stands in front of it: every block of the process is counted, the library's Rust
// ones (the standard library's allocator calls `malloc`) and those of the C code it calls alike.
extern "C" {
    fn __libc_malloc(size: usize) -> *mut c_void;
    fn __libc_calloc(count: usize, size: usize) -> *mut c_void;
    fn __libc_realloc(at: *mut c_void, size: usize) -> *mut c_void;
    fn __libc_memalign(alignment: usize, size: usize) -> *mut c_void;
}

/// `malloc`, counted.
///
/// # Safety
/// As the C library's.
#[no_mangle]
pub unsafe extern "C" fn malloc(size: usize) -> *mut c_void {
    counted(size);
    unsafe { __libc_malloc(size) }
}

/// `calloc`, counted.
///
/// # Safety
/// As the C library's.
#[no_mangle]
pub unsafe extern "C" fn calloc(count: usize, size: usize) -> *mut c_void {
    counted(count.saturating_mul(size));
    unsafe { __libc_calloc(count, size) }
}

/// `realloc`, counted where it grows or moves a block: a block grown is an allocation after the
/// open as much as a new one.
///
/// # Safety
/// As the C library's.
#[no_mangle]
pub unsafe extern "C" fn realloc(at: *mut c_void, size: usize) -> *mut c_void {
    if size > 0 {
        counted(size);
    }
    unsafe { __libc_realloc(at, size) }
}

/// `memalign`, counted.
///
/// # Safety
/// As the C library's.
#[no_mangle]
pub unsafe extern "C" fn memalign(alignment: usize, size: usize) -> *mut c_void {
    counted(size);
    unsafe { __libc_memalign(alignment, size) }
}

/// `aligned_alloc`, counted.
///
/// # Safety
/// As the C library's.
#[no_mangle]
pub unsafe extern "C" fn aligned_alloc(alignment: usize, size: usize) -> *mut c_void {
    counted(size);
    unsafe { __libc_memalign(alignment, size) }
}

/// `posix_memalign`, counted: an alignment that is not a power of two and a multiple of a word
/// is refused as the C library refuses it.
///
/// # Safety
/// As the C library's.
#[no_mangle]
pub unsafe extern "C" fn posix_memalign(
    out: *mut *mut c_void,
    alignment: usize,
    size: usize,
) -> c_int {
    if !alignment.is_power_of_two() || !alignment.is_multiple_of(std::mem::size_of::<usize>()) {
        return libc::EINVAL;
    }
    counted(size);
    let block = unsafe { __libc_memalign(alignment, size) };
    if block.is_null() {
        return libc::ENOMEM;
    }
    unsafe { out.write(block) };
    0
}

/// The key the client puts on and the subscriber is declared on. Synthetic.
const KEY: &CStr = c"wz/no-heap/client-put";
/// What the client puts.
const PAYLOAD: &CStr = c"no-heap-after-open";
/// The puts made once the subscriber heard the client and before the count, and the puts counted.
const WARM_UP: usize = 20;
const ROUNDS: usize = 100;
/// The pause after each put, in which the sessions' read tasks run.
const GAP: Duration = Duration::from_millis(10);

/// The puts the subscriber was handed.
static HEARD: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, _context: *mut c_void) {
    HEARD.fetch_add(1, Ordering::SeqCst);
}

/// A config of `mode`, where one is given, with `endpoint` under `key`.
unsafe fn config(mode: Option<&CStr>, key: u8, endpoint: &CStr) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
    unsafe {
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let cfg_mut = z_config_loan_mut(&mut cfg);
        if let Some(mode) = mode {
            assert_eq!(
                zp_config_insert(cfg_mut, Z_CONFIG_MODE_KEY, mode.as_ptr()),
                Z_OK
            );
        }
        assert_eq!(zp_config_insert(cfg_mut, key, endpoint.as_ptr()), Z_OK);
    }
    cfg
}

/// Open a session of `cfg` and start its read task.
unsafe fn open(mut cfg: z_owned_config_t) -> z_owned_session_t {
    let mut session: z_owned_session_t = unsafe { std::mem::zeroed() };
    unsafe {
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );
        assert_eq!(
            zp_start_read_task(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
    }
    session
}

/// Close `session` and let it go.
unsafe fn close(mut session: z_owned_session_t) {
    unsafe {
        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
        z_session_drop(z_session_move(&mut session));
    }
}

/// One put of `PAYLOAD` on `key` by `session`, as the C program makes it: a copy of the text into
/// a payload, and the session's own put.
unsafe fn put(session: &z_owned_session_t, key: &z_view_keyexpr_t) {
    let mut bytes: z_owned_bytes_t = unsafe { std::mem::zeroed() };
    unsafe {
        assert_eq!(z_bytes_copy_from_str(&mut bytes, PAYLOAD.as_ptr()), Z_OK);
        assert_eq!(
            z_put(
                z_session_loan(session),
                z_view_keyexpr_loan(key),
                z_bytes_move(&mut bytes),
                std::ptr::null(),
            ),
            Z_OK,
            "the put is answered Z_OK"
        );
    }
}

/// A client dials a listening session whose subscriber is on its key, and puts there: once the
/// subscriber heard it and the warm-up is made, its puts allocate nothing, on the calling thread
/// or on either session's read task. The count starts after the warm-up and not at the open, as a
/// build whose tables take their memory on use (no `WZ_LIMIT_*` stated) takes it at their first
/// use after the open, which is that build's contract. The CONTROLS are a block the test takes
/// itself in a counted window, which is counted, and the subscriber's count, which every counted
/// put reached, so the rounds went through the client's send and the listener's delivery.
/// Turned red by a block a client's put takes from the heap on each round.
#[test]
fn a_clients_put_to_the_peer_it_dials_allocates_nothing() {
    let endpoint = CString::new(format!("tcp/127.0.0.1:{}", free_port())).expect("no NUL");
    let mut key: z_view_keyexpr_t = unsafe { std::mem::zeroed() };
    // SAFETY (every unsafe call below): the handles are this test's, made and used on this thread,
    // and the callback reads only this file's statics.
    assert_eq!(
        unsafe { z_view_keyexpr_from_str(&mut key, KEY.as_ptr()) },
        Z_OK
    );
    unsafe {
        let listener = open(config(None, Z_CONFIG_LISTEN_KEY, &endpoint));
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&listener),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        let client = open(config(Some(c"client"), Z_CONFIG_CONNECT_KEY, &endpoint));

        // The first puts may leave before the subscriber's declaration reached the client.
        let deadline = Instant::now() + Duration::from_secs(10);
        while HEARD.load(Ordering::SeqCst) == 0 {
            assert!(
                Instant::now() < deadline,
                "CONTROL: no put reached the subscriber"
            );
            put(&client, &key);
            std::thread::sleep(GAP);
        }
        for _ in 0..WARM_UP {
            put(&client, &key);
            std::thread::sleep(GAP);
        }
        // CONTROL: a block the test takes itself in a counted window is counted, so a count of 0
        // below is the allocator's reading and not a window no allocation reaches.
        COUNTING.store(true, Ordering::SeqCst);
        let block = std::hint::black_box(Vec::<u8>::with_capacity(16));
        COUNTING.store(false, Ordering::SeqCst);
        drop(block);
        assert_eq!(
            COUNTED.swap(0, Ordering::SeqCst),
            1,
            "CONTROL: the test's own block counted"
        );
        TAKEN.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let before = HEARD.load(Ordering::SeqCst);
        COUNTING.store(true, Ordering::SeqCst);
        for _ in 0..ROUNDS {
            put(&client, &key);
            std::thread::sleep(GAP);
        }
        COUNTING.store(false, Ordering::SeqCst);
        // The last puts may still be on their way: their delivery is the listener's read task's.
        let deadline = Instant::now() + Duration::from_secs(10);
        while HEARD.load(Ordering::SeqCst) < before + ROUNDS && Instant::now() < deadline {
            std::thread::sleep(GAP);
        }
        assert_eq!(
            HEARD.load(Ordering::SeqCst) - before,
            ROUNDS,
            "CONTROL: every counted put reached the subscriber"
        );

        assert_eq!(
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
            Z_OK
        );
        close(client);
        close(listener);
    }

    let allocs = COUNTED.load(Ordering::SeqCst);
    let stacks = std::mem::take(&mut *TAKEN.lock().unwrap_or_else(PoisonError::into_inner));
    let shown: Vec<String> = stacks
        .iter()
        .map(|(size, stack)| format!("{size} bytes, taken at:\n{stack}"))
        .collect();
    assert_eq!(
        allocs,
        0,
        "{allocs} allocation(s) in {ROUNDS} put(s); the first:\n{}",
        shown.join("\n")
    );
}
