// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What the zenoh-c ABI allocates after a session opens, counted per operation family, as
//! `crates/wz-capi-pico/tests/no_heap_after_open.rs` counts the pico ABI's. The families that
//! allocate nothing, sending among them, are held there; the others are only read.
//!
//! A hub listens and a client dials it over a link of the host. Once a put has crossed, each
//! family is counted in `WINDOWS` windows of `ROUNDS` rounds, after `WARM_UP` rounds of its own:
//!
//! ```text
//! no-heap: <family> allocs=<n> calling=<c> bytes=<b> rounds=<r> windows=<k> max_allocs=<m> grown=<g>
//! ```
//!
//! `allocs` and `bytes` are those of every thread in the window that allocated least, `calling`
//! the allocations of the thread that calls the doors in that window, `max_allocs` the window that
//! allocated most, and `grown` the blocks the family's whole run took and still held at its end.
//! The hub and the client are one process, so a family that crosses the link counts both ends. The
//! payloads a program makes are families of their own (`bytes-`), counted in no other.
//!
//! With `WZ_NO_HEAP_SITES` set, one more window of `SITE_ROUNDS` rounds says where each allocation
//! is made (`no-heap-site:`), and each block still held at a family's end where it was taken.

#![cfg(all(
    unix,
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "liveliness",
    feature = "liveliness-get"
))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::backtrace::Backtrace;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::{c_void, CStr, CString};
use std::io::Write as _;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, PoisonError};

use wz_capi_c::abi::*;
use wz_capi_c::bytes::*;
use wz_capi_c::cancellation::*;
use wz_capi_c::config::*;
use wz_capi_c::encoding::*;
use wz_capi_c::events::*;
use wz_capi_c::get::*;
use wz_capi_c::handlers::*;
use wz_capi_c::keyexpr::*;
use wz_capi_c::liveliness::*;
use wz_capi_c::matching::*;
use wz_capi_c::publisher::*;
use wz_capi_c::put::*;
use wz_capi_c::querier::*;
use wz_capi_c::query::*;
use wz_capi_c::result::Z_OK;
use wz_capi_c::sample::*;
use wz_capi_c::serde::*;
use wz_capi_c::session::*;
use wz_capi_c::slice::*;
use wz_capi_c::string::*;
use wz_capi_c::string_array::*;
use wz_capi_c::sub::*;
use wz_capi_c::sync::*;
use wz_capi_c::task::*;
use wz_capi_c::timestamp::*;
use wz_capi_c::zid::*;
use wz_host_test_support::stall::until;
use wz_host_test_support::{free_port, localhost_cert_key_pem};

const WARM_UP: usize = 20;
const ROUNDS: usize = 100;
const WINDOWS: usize = 5;
/// The rounds of the window that records where the allocations are made.
const SITE_ROUNDS: usize = 20;
/// Whether every family is read, or the ones held at 0 alone.
static WIDE: AtomicBool = AtomicBool::new(false);
/// The families held at 0 that allocated.
static ROSE: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Held by the test that counts: both count the whole process.
static ALONE: Mutex<()> = Mutex::new(());
/// The looks a settling waits: what a round started on another thread ends within them.
const SETTLED_LOOKS: usize = 50;

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicU64 = AtomicU64::new(0);
static CALLING: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicI64 = AtomicI64::new(0);
static SITING: AtomicBool = AtomicBool::new(false);
static SITES: Mutex<Vec<Backtrace>> = Mutex::new(Vec::new());
static HOLDING: AtomicBool = AtomicBool::new(false);
static HELD: Mutex<BTreeMap<usize, Backtrace>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// The thread that calls the doors.
    static CALLER: Cell<bool> = const { Cell::new(false) };
    /// Whether this thread is recording, whose own allocations are neither counted nor recorded.
    static RECORDING: Cell<bool> = const { Cell::new(false) };
    /// Whether this thread makes what a family is given, which the family does not count.
    static APART: Cell<bool> = const { Cell::new(false) };
}

struct Counted;

#[global_allocator]
static ALLOCATOR: Counted = Counted;

fn took(ptr: *mut u8, bytes: usize) {
    if ptr.is_null() || RECORDING.with(Cell::get) {
        return;
    }
    LIVE.fetch_add(1, SeqCst);
    let apart = APART.with(Cell::get);
    if !apart && COUNTING.load(SeqCst) {
        ALLOCS.fetch_add(1, SeqCst);
        BYTES.fetch_add(bytes as u64, SeqCst);
        if CALLER.with(Cell::get) {
            CALLING.fetch_add(1, SeqCst);
        }
    }
    if !apart && SITING.load(SeqCst) {
        recording(|| lock(&SITES).push(Backtrace::force_capture()));
    }
    if HOLDING.load(SeqCst) {
        recording(|| drop(lock(&HELD).insert(ptr as usize, Backtrace::force_capture())));
    }
}

fn gave(ptr: *mut u8) {
    if RECORDING.with(Cell::get) {
        return;
    }
    LIVE.fetch_sub(1, SeqCst);
    if HOLDING.load(SeqCst) {
        recording(|| drop(lock(&HELD).remove(&(ptr as usize))));
    }
}

fn recording(record: impl FnOnce()) {
    RECORDING.with(|on| on.set(true));
    record();
    RECORDING.with(|on| on.set(false));
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

// SAFETY: every call is forwarded to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        took(ptr, layout.size());
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        took(ptr, layout.size());
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // Before the block goes back: past that its address may be another thread's new block.
        gave(ptr);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        gave(ptr);
        let moved = unsafe { System.realloc(ptr, layout, size) };
        took(if moved.is_null() { ptr } else { moved }, size);
        moved
    }
}

/// The innermost frame of a wz crate and the outermost door of the library, or the innermost
/// frames past the allocator's where no wz frame is on the stack.
fn site_of(stack: &Backtrace) -> String {
    let text = stack.to_string();
    let frames: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim().split_once(": "))
        .filter(|(index, _)| !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()))
        .map(|(_, symbol)| symbol.trim_start_matches('<'))
        .collect();
    let inner = frames.iter().find(|frame| frame.starts_with("wz_"));
    let door = frames
        .iter()
        .rfind(|frame| frame.starts_with("wz_capi_c::"));
    match (inner, door) {
        (Some(inner), Some(door)) => format!("{inner} <- {door}"),
        (Some(inner), None) => (*inner).to_owned(),
        _ => frames
            .iter()
            .skip_while(|frame| !frame.contains("GlobalAlloc"))
            .filter(|frame| !frame.contains("GlobalAlloc") && !frame.starts_with("alloc::"))
            .take(4)
            .copied()
            .collect::<Vec<_>>()
            .join(" <- "),
    }
}

fn print_sites(family: &str, what: &str, stacks: impl IntoIterator<Item = Backtrace>) {
    let mut sites: BTreeMap<String, usize> = BTreeMap::new();
    for stack in stacks {
        *sites.entry(site_of(&stack)).or_insert(0) += 1;
    }
    let mut rows: Vec<_> = sites.into_iter().collect();
    rows.sort_by_key(|(_, blocks)| std::cmp::Reverse(*blocks));
    for (site, blocks) in rows {
        println!("no-heap-site: {family} {what}={blocks} {site}");
    }
}

/// Let what a round started on another thread end.
fn settle() {
    let mut looks = 0;
    until("the sessions to settle", || {
        looks += 1;
        looks > SETTLED_LOOKS
    });
}

/// Read `round` as the family `name`, which allocates.
fn count(name: &str, round: impl FnMut()) {
    if WIDE.load(SeqCst) {
        read(name, round);
    }
}

/// Read `round` as the family `name`, whose rounds allocate nothing. Judged by the window that
/// allocated least: a round that allocates does so in each, and what a session grows once does not.
fn held(name: &str, round: impl FnMut()) {
    let allocs = read(name, round);
    if allocs > 0 {
        lock(&ROSE).push(format!("{name}: {allocs} in {ROUNDS} rounds"));
    }
}

/// The allocations of the window of `round` that made least.
fn read(name: &str, mut round: impl FnMut()) -> u64 {
    let sited = std::env::var_os("WZ_NO_HEAP_SITES").is_some();
    eprintln!("family {name}");
    settle();
    let live = LIVE.load(SeqCst);
    HOLDING.store(sited, SeqCst);
    (0..WARM_UP).for_each(|_| round());
    settle();
    let mut windows = Vec::with_capacity(WINDOWS);
    for _ in 0..WINDOWS {
        for counter in [&ALLOCS, &CALLING, &BYTES] {
            counter.store(0, SeqCst);
        }
        COUNTING.store(true, SeqCst);
        (0..ROUNDS).for_each(|_| round());
        settle();
        COUNTING.store(false, SeqCst);
        windows.push([&ALLOCS, &CALLING, &BYTES].map(|counter| counter.load(SeqCst)));
    }
    let least = windows.iter().min().copied().unwrap_or_default();
    let most = windows.iter().map(|window| window[0]).max().unwrap_or(0);
    // The one block the reading itself holds is its list of windows.
    let grown = LIVE.load(SeqCst) - live - 1;
    HOLDING.store(false, SeqCst);
    let kept = std::mem::take(&mut *lock(&HELD));
    let [allocs, calling, bytes] = least;
    println!(
        "no-heap: {name} allocs={allocs} calling={calling} bytes={bytes} rounds={ROUNDS} \
         windows={WINDOWS} max_allocs={most} grown={grown}"
    );
    if sited {
        SITING.store(true, SeqCst);
        (0..SITE_ROUNDS).for_each(|_| round());
        settle();
        SITING.store(false, SeqCst);
        let stacks = std::mem::take(&mut *lock(&SITES));
        print_sites(name, "taken", stacks);
        print_sites(name, "held", kept.into_values());
    }
    allocs
}

// ---------------------------------------------------------------------------------------------
// The sessions and what their callbacks saw.

const DATA: &CStr = c"noheap/data";
const OWN: &CStr = c"noheap/own";
const ASK: &CStr = c"noheap/ask";
const ASK_ERR: &CStr = c"noheap/err";
const ASK_KEPT: &CStr = c"noheap/kept";
const ALIVE: &CStr = c"noheap/alive/node";
const LATE: &CStr = c"noheap/late";
const SMALL: &[u8] = b"12345678";
const GET_TIMEOUT_MS: u64 = 600_000;

static HEARD: AtomicUsize = AtomicUsize::new(0);
static REPLIES: AtomicUsize = AtomicUsize::new(0);
static ENDED: AtomicUsize = AtomicUsize::new(0);
static TOLD: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn hear(_: *const z_loaned_sample_t, _: *mut c_void) {
    HEARD.fetch_add(1, SeqCst);
}

unsafe extern "C" fn keep_sample(sample: *const z_loaned_sample_t, _: *mut c_void) {
    let mut kept: z_owned_sample_t = std::mem::zeroed();
    z_sample_clone(&mut kept, sample);
    z_sample_drop(mv(&mut kept));
    HEARD.fetch_add(1, SeqCst);
}

unsafe extern "C" fn reply_heard(reply: *mut z_loaned_reply_t, _: *mut c_void) {
    if z_reply_is_ok(reply) {
        REPLIES.fetch_add(1, SeqCst);
    }
}

unsafe extern "C" fn get_ended(_: *mut c_void) {
    ENDED.fetch_add(1, SeqCst);
}

unsafe extern "C" fn answer(query: *mut z_loaned_query_t, _: *mut c_void) {
    let mut bytes = payload(SMALL);
    ok(z_query_reply(
        query,
        z_query_keyexpr(query),
        mv(&mut bytes),
        null_mut(),
    ));
}

unsafe extern "C" fn answer_err(query: *mut z_loaned_query_t, _: *mut c_void) {
    let mut bytes = payload(SMALL);
    ok(z_query_reply_err(query, mv(&mut bytes), null_mut()));
}

unsafe extern "C" fn told_zid(_: *const z_id_t, _: *mut c_void) {
    TOLD.fetch_add(1, SeqCst);
}

unsafe extern "C" fn told_link(_: *mut z_loaned_link_t, _: *mut c_void) {
    TOLD.fetch_add(1, SeqCst);
}

unsafe extern "C" fn told_link_event(_: *mut z_loaned_link_event_t, _: *mut c_void) {}

unsafe extern "C" fn told_transport(_: *mut z_loaned_transport_t, _: *mut c_void) {
    TOLD.fetch_add(1, SeqCst);
}

unsafe extern "C" fn told_transport_event(_: *mut z_loaned_transport_event_t, _: *mut c_void) {}

unsafe extern "C" fn end_at_once(_: *mut c_void) -> *mut c_void {
    null_mut()
}

#[cfg(feature = "scout")]
unsafe extern "C" fn told_hello(_: *mut z_loaned_hello_t, _: *mut c_void) {}

unsafe extern "C" fn told_matching(_: *const z_matching_status_t, _: *mut c_void) {}

/// The moved form of an owned value: the same address.
fn mv<Owned, Moved>(owned: &mut Owned) -> *mut Moved {
    (owned as *mut Owned).cast()
}

#[track_caller]
fn ok(rc: i8) {
    assert_eq!(rc, Z_OK, "the door takes its call");
}

unsafe fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    ok(z_view_keyexpr_from_str(&mut view, key.as_ptr()));
    view
}

/// A payload the family that sends it does not count.
unsafe fn payload(bytes: &[u8]) -> z_owned_bytes_t {
    APART.with(|on| on.set(true));
    let payload = made(bytes);
    APART.with(|on| on.set(false));
    payload
}

unsafe fn made(bytes: &[u8]) -> z_owned_bytes_t {
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    ok(z_bytes_copy_from_buf(
        &mut payload,
        bytes.as_ptr(),
        bytes.len(),
    ));
    payload
}

unsafe fn sample_closure(call: z_closure_sample_callback_t) -> z_owned_closure_sample_t {
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, call, None, null_mut());
    closure
}

unsafe fn reply_closure() -> z_owned_closure_reply_t {
    let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
    z_closure_reply(&mut closure, Some(reply_heard), Some(get_ended), null_mut());
    closure
}

unsafe fn open(entries: &[(&str, String)]) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    ok(z_config_default(&mut cfg));
    let quiet = ("scouting/multicast/enabled", "false".to_owned());
    for (key, value) in std::iter::once(&quiet).chain(entries) {
        let (key, value) = (
            CString::new(*key).unwrap(),
            CString::new(value.as_str()).unwrap(),
        );
        ok(zc_config_insert_json5(
            z_config_loan_mut(&mut cfg),
            key.as_ptr(),
            value.as_ptr(),
        ));
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    ok(z_open(&mut session, mv(&mut cfg), null()));
    session
}

unsafe fn close(mut session: z_owned_session_t) {
    ok(z_close(z_session_loan_mut(&mut session), null_mut()));
    z_session_drop(mv(&mut session));
}

unsafe fn subscribe(
    session: &z_owned_session_t,
    key: &CStr,
    call: z_closure_sample_callback_t,
) -> z_owned_subscriber_t {
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    let mut closure = sample_closure(call);
    ok(z_declare_subscriber(
        z_session_loan(session),
        &mut subscriber,
        z_view_keyexpr_loan(&view(key)),
        mv(&mut closure),
        null_mut(),
    ));
    subscriber
}

unsafe fn serve(
    session: &z_owned_session_t,
    key: &CStr,
    call: z_closure_query_callback_t,
) -> z_owned_queryable_t {
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    z_closure_query(&mut closure, call, None, null_mut());
    ok(z_declare_queryable(
        z_session_loan(session),
        &mut queryable,
        z_view_keyexpr_loan(&view(key)),
        mv(&mut closure),
        null_mut(),
    ));
    queryable
}

/// Put `bytes` on `key` from `session`, delivered whatever the link holds, with what `given`
/// states, and wait for the sample to be heard.
unsafe fn put_heard(
    session: &z_owned_session_t,
    key: *const z_loaned_keyexpr_t,
    bytes: &[u8],
    given: impl FnOnce(&mut z_put_options_t),
) {
    let heard = HEARD.load(SeqCst);
    let mut bytes = payload(bytes);
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    given(&mut options);
    ok(z_put(
        z_session_loan(session),
        key,
        mv(&mut bytes),
        &mut options,
    ));
    until("a put to be heard", || HEARD.load(SeqCst) > heard);
}

/// Ask by `ask`, given the closure of the replies, and wait for the get's end.
unsafe fn asked(ask: impl FnOnce(*mut z_moved_closure_reply_t)) {
    let ended = ENDED.load(SeqCst);
    let mut closure = reply_closure();
    ask(mv(&mut closure));
    until("a get to end", || ENDED.load(SeqCst) > ended);
}

unsafe fn get(
    session: &z_owned_session_t,
    key: &CStr,
    parameters: *const std::ffi::c_char,
    given: impl FnOnce(&mut z_get_options_t),
) {
    let mut options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut options);
    options.timeout_ms = GET_TIMEOUT_MS;
    given(&mut options);
    asked(|closure| {
        ok(z_get(
            z_session_loan(session),
            z_view_keyexpr_loan(&view(key)),
            parameters,
            closure,
            &mut options,
        ))
    });
}

/// Put from `from` on `DATA` until its subscriber hears one: the link's routes are made.
unsafe fn converge(from: &z_owned_session_t, over: &str) {
    let heard = HEARD.load(SeqCst);
    let mut looks = 0usize;
    until(format!("a put to cross {over}"), || {
        if HEARD.load(SeqCst) > heard {
            return true;
        }
        if looks.is_multiple_of(50) {
            let mut bytes = payload(SMALL);
            ok(z_put(
                z_session_loan(from),
                z_view_keyexpr_loan(&view(DATA)),
                mv(&mut bytes),
                null_mut(),
            ));
        }
        looks += 1;
        false
    });
    settle();
}

fn entries(mode: &str, listen: Option<&str>, connect: Option<&str>) -> Vec<(&'static str, String)> {
    let mut entries = vec![("mode", format!("{mode:?}"))];
    entries.extend(listen.map(|at| ("listen/endpoints", format!("[{at:?}]"))));
    entries.extend(connect.map(|at| ("connect/endpoints", format!("[{at:?}]"))));
    entries
}

/// A hub in `mode` listening at `at` and a client that dials it, each with the entries given.
unsafe fn pair(
    mode: &str,
    at: &str,
    hub: &[(&'static str, String)],
    client: &[(&'static str, String)],
) -> (z_owned_session_t, z_owned_session_t) {
    let with = |mut of: Vec<(&'static str, String)>, more: &[(&'static str, String)]| {
        of.extend_from_slice(more);
        of
    };
    let hub = open(&with(entries(mode, Some(at), None), hub));
    let client = open(&with(entries("client", None, Some(at)), client));
    (hub, client)
}

// ---------------------------------------------------------------------------------------------
// The families.

/// The values a program makes with no session.
unsafe fn count_values() {
    count("bytes-copy", || {
        let mut bytes = made(SMALL);
        z_bytes_drop(mv(&mut bytes));
    });
    let long = vec![7u8; 1_024];
    count("bytes-copy-1k", || {
        let mut bytes = made(&long);
        z_bytes_drop(mv(&mut bytes));
    });
    count("bytes-clone", || {
        let (mut bytes, mut copy) = (made(SMALL), std::mem::zeroed::<z_owned_bytes_t>());
        z_bytes_clone(&mut copy, z_bytes_loan(&bytes));
        z_bytes_drop(mv(&mut copy));
        z_bytes_drop(mv(&mut bytes));
    });
    let mut read = made(SMALL);
    count("bytes-read", || {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        ok(z_bytes_to_slice(z_bytes_loan(&read), &mut slice));
        z_slice_drop(mv(&mut slice));
        let mut text: z_owned_string_t = std::mem::zeroed();
        ok(z_bytes_to_string(z_bytes_loan(&read), &mut text));
        z_string_drop(mv(&mut text));
    });
    held("bytes-reader", || {
        let mut reader = z_bytes_get_reader(z_bytes_loan(&read));
        let mut out = [0u8; 8];
        assert_eq!(z_bytes_reader_read(&mut reader, out.as_mut_ptr(), 8), 8);
    });
    z_bytes_drop(mv(&mut read));
    count("bytes-writer", || {
        let mut writer: z_owned_bytes_writer_t = std::mem::zeroed();
        ok(z_bytes_writer_empty(&mut writer));
        for _ in 0..2 {
            ok(z_bytes_writer_write_all(
                z_bytes_writer_loan_mut(&mut writer),
                SMALL.as_ptr(),
                SMALL.len(),
            ));
        }
        let mut bytes: z_owned_bytes_t = std::mem::zeroed();
        z_bytes_writer_finish(mv(&mut writer), &mut bytes);
        z_bytes_drop(mv(&mut bytes));
    });
    count("serialize", || {
        let mut bytes: z_owned_bytes_t = std::mem::zeroed();
        ok(ze_serialize_str(&mut bytes, c"text".as_ptr()));
        let mut text: z_owned_string_t = std::mem::zeroed();
        ok(ze_deserialize_string(z_bytes_loan(&bytes), &mut text));
        z_string_drop(mv(&mut text));
        z_bytes_drop(mv(&mut bytes));
    });
    held("keyexpr-view", || {
        let _ = view(DATA);
    });
    count("keyexpr-owned", || {
        let mut key: z_owned_keyexpr_t = std::mem::zeroed();
        ok(z_keyexpr_from_str(&mut key, DATA.as_ptr()));
        z_keyexpr_drop(mv(&mut key));
    });
    count("keyexpr-join", || {
        let mut key: z_owned_keyexpr_t = std::mem::zeroed();
        let (left, right) = (view(DATA), view(OWN));
        ok(z_keyexpr_join(
            &mut key,
            z_view_keyexpr_loan(&left),
            z_view_keyexpr_loan(&right),
        ));
        z_keyexpr_drop(mv(&mut key));
    });
    count("string", || {
        let mut text: z_owned_string_t = std::mem::zeroed();
        ok(z_string_copy_from_str(&mut text, DATA.as_ptr()));
        z_string_drop(mv(&mut text));
    });
    count("string-array", || {
        let mut array: z_owned_string_array_t = std::mem::zeroed();
        z_string_array_new(&mut array);
        let mut text: z_owned_string_t = std::mem::zeroed();
        ok(z_string_copy_from_str(&mut text, DATA.as_ptr()));
        z_string_array_push_by_copy(z_string_array_loan_mut(&mut array), z_string_loan(&text));
        z_string_drop(mv(&mut text));
        z_string_array_drop(mv(&mut array));
    });
    count("encoding", || {
        let mut encoding: z_owned_encoding_t = std::mem::zeroed();
        ok(z_encoding_from_str(
            &mut encoding,
            c"text/plain;utf8".as_ptr(),
        ));
        let mut text: z_owned_string_t = std::mem::zeroed();
        z_encoding_to_string(z_encoding_loan(&encoding), &mut text);
        z_string_drop(mv(&mut text));
        z_encoding_drop(mv(&mut encoding));
    });
    count("cancellation-token", || {
        let mut token: z_owned_cancellation_token_t = std::mem::zeroed();
        ok(z_cancellation_token_new(&mut token));
        z_cancellation_token_drop(mv(&mut token));
    });
    count("mutex-condvar", || {
        let mut mutex: z_owned_mutex_t = std::mem::zeroed();
        ok(z_mutex_init(&mut mutex));
        z_mutex_drop(mv(&mut mutex));
        let mut condvar: z_owned_condvar_t = std::mem::zeroed();
        z_condvar_init(&mut condvar);
        z_condvar_drop(mv(&mut condvar));
    });
    count("task", || {
        let mut task: z_owned_task_t = std::mem::zeroed();
        ok(z_task_init(
            &mut task,
            null(),
            Some(end_at_once),
            null_mut(),
        ));
        ok(z_task_join(mv(&mut task)));
    });
    count("config", || {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        ok(z_config_default(&mut cfg));
        z_config_drop(mv(&mut cfg));
    });
}

/// Puts and deletes from the client to the hub.
unsafe fn count_puts(client: &z_owned_session_t) {
    let put = |bytes: &[u8], given: &mut dyn FnMut(&mut z_put_options_t)| {
        put_heard(client, z_view_keyexpr_loan(&view(DATA)), bytes, given)
    };
    held("put-small", || put(SMALL, &mut |_| ()));
    let long = vec![7u8; 1_024];
    held("put-1k", || put(&long, &mut |_| ()));
    let fragmented = vec![7u8; 200_000];
    count("put-fragmented", || put(&fragmented, &mut |_| ()));
    count("put-encoded", || {
        let mut encoding: z_owned_encoding_t = std::mem::zeroed();
        ok(z_encoding_from_str(
            &mut encoding,
            c"text/plain;utf8".as_ptr(),
        ));
        put(SMALL, &mut |options| options.encoding = mv(&mut encoding));
    });
    count("put-attached", || {
        let mut attachment = payload(SMALL);
        put(SMALL, &mut |options| {
            options.attachment = mv(&mut attachment)
        });
    });
    held("put-timestamped", || {
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        ok(z_timestamp_new(&mut stamp, z_session_loan(client)));
        put(SMALL, &mut |options| {
            options.timestamp = (&raw const stamp).cast()
        });
    });
    let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
    ok(z_declare_keyexpr(
        z_session_loan(client),
        &mut declared,
        z_view_keyexpr_loan(&view(DATA)),
    ));
    held("put-declared-key", || {
        put_heard(client, z_keyexpr_loan(&declared), SMALL, |_| ())
    });
    ok(z_undeclare_keyexpr(
        z_session_loan(client),
        mv(&mut declared),
    ));
    held("delete", || {
        let heard = HEARD.load(SeqCst);
        let mut options: z_delete_options_t = std::mem::zeroed();
        z_delete_options_default(&mut options);
        options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        ok(z_delete(
            z_session_loan(client),
            z_view_keyexpr_loan(&view(DATA)),
            &mut options,
        ));
        until("a delete to be heard", || HEARD.load(SeqCst) > heard);
    });

    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    let mut options: z_publisher_options_t = std::mem::zeroed();
    z_publisher_options_default(&mut options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    ok(z_declare_publisher(
        z_session_loan(client),
        &mut publisher,
        z_view_keyexpr_loan(&view(DATA)),
        &mut options,
    ));
    let send = |given: &mut dyn FnMut(&mut z_publisher_put_options_t)| {
        let heard = HEARD.load(SeqCst);
        let mut bytes = payload(SMALL);
        let mut options: z_publisher_put_options_t = std::mem::zeroed();
        z_publisher_put_options_default(&mut options);
        given(&mut options);
        ok(z_publisher_put(
            z_publisher_loan(&publisher),
            mv(&mut bytes),
            &mut options,
        ));
        until("a publisher's put to be heard", || {
            HEARD.load(SeqCst) > heard
        });
    };
    held("publisher-put", || send(&mut |_| ()));
    count("publisher-put-attached", || {
        let mut attachment = payload(SMALL);
        send(&mut |options| options.attachment = mv(&mut attachment));
    });
    held("publisher-matching-status", || {
        let mut status: z_matching_status_t = std::mem::zeroed();
        ok(z_publisher_get_matching_status(
            z_publisher_loan(&publisher),
            &mut status,
        ));
    });
    count("matching-listener", || {
        let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
        z_closure_matching_status(&mut closure, Some(told_matching), None, null_mut());
        let mut listener: z_owned_matching_listener_t = std::mem::zeroed();
        ok(z_publisher_declare_matching_listener(
            z_publisher_loan(&publisher),
            &mut listener,
            mv(&mut closure),
        ));
        ok(z_undeclare_matching_listener(mv(&mut listener)));
    });
    ok(z_undeclare_publisher(mv(&mut publisher)));
}

/// What a subscriber does with a sample, and the session's own subscriber.
unsafe fn count_receives(client: &z_owned_session_t) {
    let mut kept = subscribe(client, OWN, Some(keep_sample));
    count("local-put-kept", || {
        put_heard(client, z_view_keyexpr_loan(&view(OWN)), SMALL, |_| ())
    });
    ok(z_undeclare_subscriber(mv(&mut kept)));
    let mut own = subscribe(client, OWN, Some(hear));
    held("local-put", || {
        put_heard(client, z_view_keyexpr_loan(&view(OWN)), SMALL, |_| ())
    });
    ok(z_undeclare_subscriber(mv(&mut own)));

    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    let mut handler: z_owned_ring_handler_sample_t = std::mem::zeroed();
    z_ring_channel_sample_new(&mut closure, &mut handler, 4);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    ok(z_declare_subscriber(
        z_session_loan(client),
        &mut subscriber,
        z_view_keyexpr_loan(&view(OWN)),
        mv(&mut closure),
        null_mut(),
    ));
    count("sample-ring", || {
        let mut bytes = payload(SMALL);
        ok(z_put(
            z_session_loan(client),
            z_view_keyexpr_loan(&view(OWN)),
            mv(&mut bytes),
            null_mut(),
        ));
        let mut sample: z_owned_sample_t = std::mem::zeroed();
        until("the ring's sample", || {
            z_ring_handler_sample_try_recv(z_ring_handler_sample_loan(&handler), &mut sample)
                == Z_OK
        });
        z_sample_drop(mv(&mut sample));
    });
    ok(z_undeclare_subscriber(mv(&mut subscriber)));
    z_ring_handler_sample_drop(mv(&mut handler));
}

/// Gets from the client that the hub answers.
unsafe fn count_gets(hub: &z_owned_session_t, client: &z_owned_session_t) {
    let mut answering = serve(hub, ASK, Some(answer));
    let mut refusing = serve(hub, ASK_ERR, Some(answer_err));
    settle();
    let replies = REPLIES.load(SeqCst);
    get(client, ASK, null(), |_| ());
    assert!(REPLIES.load(SeqCst) > replies, "a get is answered");
    count("get", || get(client, ASK, null(), |_| ()));
    count("get-with-payload", || {
        let (mut bytes, mut attachment) = (payload(SMALL), payload(SMALL));
        get(client, ASK, c"a=1;b=2".as_ptr(), |options| {
            options.payload = mv(&mut bytes);
            options.attachment = mv(&mut attachment);
        });
    });
    count("get-err", || get(client, ASK_ERR, null(), |_| ()));
    let mut querier: z_owned_querier_t = std::mem::zeroed();
    ok(z_declare_querier(
        z_session_loan(client),
        &mut querier,
        z_view_keyexpr_loan(&view(ASK)),
        null_mut(),
    ));
    count("querier-get", || {
        asked(|closure| {
            ok(z_querier_get(
                z_querier_loan(&querier),
                null(),
                closure,
                null_mut(),
            ))
        })
    });
    ok(z_undeclare_querier(mv(&mut querier)));
    count("get-channel", || {
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        let mut handler: z_owned_fifo_handler_reply_t = std::mem::zeroed();
        z_fifo_channel_reply_new(&mut closure, &mut handler, 4);
        ok(z_get(
            z_session_loan(client),
            z_view_keyexpr_loan(&view(ASK)),
            null(),
            mv(&mut closure),
            null_mut(),
        ));
        let mut reply: z_owned_reply_t = std::mem::zeroed();
        while z_fifo_handler_reply_recv(z_fifo_handler_reply_loan(&handler), &mut reply) == Z_OK {
            z_reply_drop(mv(&mut reply));
        }
        z_fifo_handler_reply_drop(mv(&mut handler));
    });
    ok(z_undeclare_queryable(mv(&mut refusing)));
    ok(z_undeclare_queryable(mv(&mut answering)));

    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    let mut handler: z_owned_fifo_handler_query_t = std::mem::zeroed();
    z_fifo_channel_query_new(&mut closure, &mut handler, 4);
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    ok(z_declare_queryable(
        z_session_loan(hub),
        &mut queryable,
        z_view_keyexpr_loan(&view(ASK_KEPT)),
        mv(&mut closure),
        null_mut(),
    ));
    settle();
    count("query-kept", || {
        asked(|closure| {
            ok(z_get(
                z_session_loan(client),
                z_view_keyexpr_loan(&view(ASK_KEPT)),
                null(),
                closure,
                null_mut(),
            ));
            let mut query: z_owned_query_t = std::mem::zeroed();
            ok(z_fifo_handler_query_recv(
                z_fifo_handler_query_loan(&handler),
                &mut query,
            ));
            let mut bytes = payload(SMALL);
            let query_loan = z_query_loan(&query);
            ok(z_query_reply(
                query_loan,
                z_query_keyexpr(query_loan),
                mv(&mut bytes),
                null_mut(),
            ));
            z_query_drop(mv(&mut query));
        })
    });
    ok(z_undeclare_queryable(mv(&mut queryable)));
    z_fifo_handler_query_drop(mv(&mut handler));

    let mut own = serve(client, OWN, Some(answer));
    count("local-get", || get(client, OWN, null(), |_| ()));
    ok(z_undeclare_queryable(mv(&mut own)));
}

/// Each entity declared and undeclared.
unsafe fn count_declarations(client: &z_owned_session_t) {
    let session = z_session_loan(client);
    count("keyexpr-declare", || {
        let mut key: z_owned_keyexpr_t = std::mem::zeroed();
        ok(z_declare_keyexpr(
            session,
            &mut key,
            z_view_keyexpr_loan(&view(LATE)),
        ));
        ok(z_undeclare_keyexpr(session, mv(&mut key)));
    });
    count("publisher-declare", || {
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        ok(z_declare_publisher(
            session,
            &mut publisher,
            z_view_keyexpr_loan(&view(LATE)),
            null_mut(),
        ));
        ok(z_undeclare_publisher(mv(&mut publisher)));
    });
    count("querier-declare", || {
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        ok(z_declare_querier(
            session,
            &mut querier,
            z_view_keyexpr_loan(&view(LATE)),
            null_mut(),
        ));
        ok(z_undeclare_querier(mv(&mut querier)));
    });
    count("subscriber-declare", || {
        let mut subscriber = subscribe(client, LATE, Some(hear));
        ok(z_undeclare_subscriber(mv(&mut subscriber)));
    });
    count("queryable-declare", || {
        let mut queryable = serve(client, LATE, Some(answer));
        ok(z_undeclare_queryable(mv(&mut queryable)));
    });
    let token = || {
        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        ok(z_liveliness_declare_token(
            session,
            &mut token,
            z_view_keyexpr_loan(&view(ALIVE)),
            null(),
        ));
        token
    };
    count("liveliness-token", || {
        ok(z_liveliness_undeclare_token(mv(&mut token())))
    });
    count("liveliness-subscriber", || {
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure = sample_closure(Some(hear));
        ok(z_liveliness_declare_subscriber(
            session,
            &mut subscriber,
            z_view_keyexpr_loan(&view(ALIVE)),
            mv(&mut closure),
            null_mut(),
        ));
        ok(z_undeclare_subscriber(mv(&mut subscriber)));
    });
}

/// The client's get of the tokens the hub holds.
unsafe fn count_liveliness_get(hub: &z_owned_session_t, client: &z_owned_session_t) {
    let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
    ok(z_liveliness_declare_token(
        z_session_loan(hub),
        &mut token,
        z_view_keyexpr_loan(&view(ALIVE)),
        null(),
    ));
    settle();
    count("liveliness-get", || {
        asked(|closure| {
            ok(z_liveliness_get(
                z_session_loan(client),
                z_view_keyexpr_loan(&view(ALIVE)),
                closure,
                null_mut(),
            ))
        })
    });
    ok(z_liveliness_undeclare_token(mv(&mut token)));
}

/// What a session answers of itself.
unsafe fn count_session_reads(client: &z_owned_session_t) {
    let session = z_session_loan(client);
    held("timestamp", || {
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        ok(z_timestamp_new(&mut stamp, session));
    });
    count("session-ids", || {
        let _ = z_info_zid(session);
        let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
        z_closure_zid(&mut closure, Some(told_zid), None, null_mut());
        ok(z_info_peers_zid(session, mv(&mut closure)));
    });
    count("links-list", || {
        let told = TOLD.load(SeqCst);
        let mut closure: z_owned_closure_link_t = std::mem::zeroed();
        z_closure_link(&mut closure, Some(told_link), None, null_mut());
        ok(z_info_links(session, mv(&mut closure), null_mut()));
        assert!(TOLD.load(SeqCst) > told, "the client has a link");
    });
    count("transports-list", || {
        let told = TOLD.load(SeqCst);
        let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
        z_closure_transport(&mut closure, Some(told_transport), None, null_mut());
        ok(z_info_transports(session, mv(&mut closure)));
        assert!(TOLD.load(SeqCst) > told, "the client has a transport");
    });
    count("link-events-listener", || {
        let mut closure: z_owned_closure_link_event_t = std::mem::zeroed();
        z_closure_link_event(&mut closure, Some(told_link_event), None, null_mut());
        let mut listener: z_owned_link_events_listener_t = std::mem::zeroed();
        ok(z_declare_link_events_listener(
            session,
            &mut listener,
            mv(&mut closure),
            null_mut(),
        ));
        ok(z_undeclare_link_events_listener(mv(&mut listener)));
    });
    count("transport-events-listener", || {
        let mut closure: z_owned_closure_transport_event_t = std::mem::zeroed();
        z_closure_transport_event(&mut closure, Some(told_transport_event), None, null_mut());
        let mut listener: z_owned_transport_events_listener_t = std::mem::zeroed();
        ok(z_declare_transport_events_listener(
            session,
            &mut listener,
            mv(&mut closure),
            null(),
        ));
        ok(z_undeclare_transport_events_listener(mv(&mut listener)));
    });
}

/// The advanced publisher with its cache and its numbers, and the subscriber that recovers.
#[cfg(feature = "advanced")]
unsafe fn count_advanced(hub: &z_owned_session_t, client: &z_owned_session_t) {
    use wz_capi_c::advanced::*;
    const ADVANCED: &CStr = c"noheap/advanced";
    let publisher = || {
        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.publisher_options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        options.sample_miss_detection.is_enabled = true;
        let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
        ok(ze_declare_advanced_publisher(
            z_session_loan(client),
            &mut publisher,
            z_view_keyexpr_loan(&view(ADVANCED)),
            &mut options,
        ));
        publisher
    };
    let subscriber = || {
        let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.history.is_enabled = true;
        options.recovery.is_enabled = true;
        let mut closure = sample_closure(Some(hear));
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        ok(ze_declare_advanced_subscriber(
            z_session_loan(hub),
            &mut subscriber,
            z_view_keyexpr_loan(&view(ADVANCED)),
            mv(&mut closure),
            &mut options,
        ));
        subscriber
    };
    let mut hearing = subscriber();
    let mut sending = publisher();
    settle();
    count("advanced-put", || {
        let heard = HEARD.load(SeqCst);
        let mut bytes = payload(SMALL);
        ok(ze_advanced_publisher_put(
            ze_advanced_publisher_loan(&sending),
            mv(&mut bytes),
            null_mut(),
        ));
        until("an advanced put to be heard", || HEARD.load(SeqCst) > heard);
    });
    ok(ze_undeclare_advanced_publisher(mv(&mut sending)));
    ok(ze_undeclare_advanced_subscriber(mv(&mut hearing)));
    count("advanced-publisher-declare", || {
        ok(ze_undeclare_advanced_publisher(mv(&mut publisher())))
    });
    count("advanced-subscriber-declare", || {
        ok(ze_undeclare_advanced_subscriber(mv(&mut subscriber())))
    });
}

/// One put heard over a link of its own kind, read by `count` or held at 0 by `held`.
unsafe fn count_link(
    hold: bool,
    name: &str,
    mode: &str,
    at: &str,
    hub: &[(&'static str, String)],
    client: &[(&'static str, String)],
) {
    if !hold && !WIDE.load(SeqCst) {
        return;
    }
    let (hub, client) = pair(mode, at, hub, client);
    let mut subscriber = subscribe(&hub, DATA, Some(hear));
    converge(&client, at);
    let round = || put_heard(&client, z_view_keyexpr_loan(&view(DATA)), SMALL, |_| ());
    if hold {
        held(name, round);
    } else {
        count(name, round);
    }
    ok(z_undeclare_subscriber(mv(&mut subscriber)));
    close(client);
    close(hub);
}

/// One put heard by a second member of a group. The members are each other's peers.
#[cfg(feature = "multicast-transport")]
unsafe fn count_group() {
    let at = "udp/224.0.0.224:7471#iface=lo";
    let hearing = open(&entries("peer", Some(at), None));
    let sending = open(&entries("peer", Some(at), None));
    let mut subscriber = subscribe(&hearing, DATA, Some(hear));
    converge(&sending, at);
    count("link-group", || {
        put_heard(&sending, z_view_keyexpr_loan(&view(DATA)), SMALL, |_| ())
    });
    ok(z_undeclare_subscriber(mv(&mut subscriber)));
    close(sending);
    close(hearing);
}

/// A scout of its shortest time, which no node answers.
#[cfg(feature = "scout")]
unsafe fn count_scout() {
    use wz_capi_c::scout::*;
    count("scout", || {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        ok(z_config_default(&mut cfg));
        let mut closure: z_owned_closure_hello_t = std::mem::zeroed();
        z_closure_hello(&mut closure, Some(told_hello), None, null_mut());
        let mut options: z_scout_options_t = std::mem::zeroed();
        z_scout_options_default(&mut options);
        options.timeout_ms = 1;
        ok(z_scout(mv(&mut cfg), mv(&mut closure), &options));
    });
}

/// A put a router passes from one client to another.
#[cfg(feature = "router-node")]
unsafe fn count_transit() {
    let at = format!("tcp/127.0.0.1:{}", free_port());
    let (router, sender) = pair("router", &at, &[], &[]);
    let receiver = open(&entries("client", None, Some(&at)));
    let mut subscriber = subscribe(&receiver, DATA, Some(hear));
    converge(&sender, "a router");
    count("router-transit", || {
        put_heard(&sender, z_view_keyexpr_loan(&view(DATA)), SMALL, |_| ())
    });
    ok(z_undeclare_subscriber(mv(&mut subscriber)));
    close(receiver);
    close(sender);
    close(router);
}

fn file_of(text: &str) -> (tempfile::NamedTempFile, String) {
    let mut file = tempfile::NamedTempFile::new().expect("a temp file");
    file.write_all(text.as_bytes())
        .expect("the file is written");
    let path = format!("{:?}", file.path().to_str().expect("a utf-8 path"));
    (file, path)
}

/// Sending allocates nothing after open, nor do the readers of what is there. Turned red by a round
/// of a family `held` reads that takes a block.
#[test]
fn sending_allocates_nothing_after_open() {
    let _alone = lock(&ALONE);
    WIDE.store(false, SeqCst);
    families();
}

/// The reading of every family, one line each.
#[test]
#[ignore = "reads every family, which takes a minute; run with --nocapture"]
fn allocations_after_open_are_counted_per_operation_family() {
    let _alone = lock(&ALONE);
    WIDE.store(true, SeqCst);
    families();
}

/// Read the families, and require those held at 0 to be there.
fn families() {
    CALLER.with(|caller| caller.set(true));
    // SAFETY: every value is made by its door and dropped or closed once.
    unsafe {
        count_values();

        let at = format!("tcp/127.0.0.1:{}", free_port());
        let (hub, client) = pair("peer", &at, &[], &[]);
        let mut subscriber = subscribe(&hub, DATA, Some(hear));
        converge(&client, "tcp");
        count("idle", || {
            let mut looks = 0;
            until("an idle slice", || {
                looks += 1;
                looks > 5
            });
        });
        count_puts(&client);
        count_receives(&client);
        count_gets(&hub, &client);
        count_declarations(&client);
        count_liveliness_get(&hub, &client);
        count_session_reads(&client);
        #[cfg(feature = "advanced")]
        count_advanced(&hub, &client);
        ok(z_undeclare_subscriber(mv(&mut subscriber)));
        close(client);
        close(hub);

        if WIDE.load(SeqCst) {
            #[cfg(feature = "router-node")]
            count_transit();
            #[cfg(feature = "scout")]
            count_scout();
            #[cfg(feature = "multicast-transport")]
            count_group();
        }
        let local = |scheme: &str| format!("{scheme}/127.0.0.1:{}", free_port());
        count_link(true, "link-udp", "peer", &local("udp"), &[], &[]);
        #[cfg(feature = "transport_compression")]
        {
            let on = [("transport/unicast/compression/enabled", "true".to_owned())];
            count_link(false, "link-compressed", "peer", &local("tcp"), &on, &on);
        }
        #[cfg(feature = "transport_ws")]
        count_link(true, "link-ws", "peer", &local("ws"), &[], &[]);
        #[cfg(feature = "transport_unixsock-stream")]
        {
            let dir = tempfile::tempdir().expect("a temp dir");
            let path = dir.path().join("hub.sock");
            let at = format!("unixsock-stream/{}", path.to_str().expect("a utf-8 path"));
            count_link(true, "link-unixsock", "peer", &at, &[], &[]);
        }
        let (cert, key) = localhost_cert_key_pem();
        let ((_cert, cert), (_key, key)) = (file_of(&cert), file_of(&key));
        let hub = [
            ("transport/link/tls/listen_certificate", cert.clone()),
            ("transport/link/tls/listen_private_key", key),
        ];
        let client = [("transport/link/tls/root_ca_certificate", cert)];
        for (name, scheme) in [
            #[cfg(feature = "transport_tls")]
            ("link-tls", "tls"),
            #[cfg(feature = "transport_quic")]
            ("link-quic", "quic"),
        ] {
            let at = format!("{scheme}/localhost:{}", free_port());
            count_link(false, name, "peer", &at, &hub, &client);
        }
    }
    let rose = std::mem::take(&mut *lock(&ROSE));
    assert!(rose.is_empty(), "allocated after open: {rose:?}");
}
