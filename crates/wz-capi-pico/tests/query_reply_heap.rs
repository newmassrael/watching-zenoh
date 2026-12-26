// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a queryable's session leaves on the heap once it is let go of: a client whose queryable
//! is asked by a peer, answers in its callback, and closes, with the peer that
//! asked closed after it. Every block the two sessions took from the heap while they lived is given
//! back by then, as zenoh-pico's own run of its queryable under valgrind finds every block freed.
//!
//! The allocator is installed as this executable's own (`#[global_allocator]`), which is why the
//! file is an executable of its own: it keeps each block taken while the sessions live, with the
//! stack that took it, until the block is given back, so a block still held names where it came
//! from.
//!
//! The two are sessions of the simulated world, the program's transport between them; the world
//! and its streams are made before the blocks are kept and let go of before they are read, so
//! what is still held is the sessions' own.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_test_panics as _;

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::alloc::{GlobalAlloc, Layout, System};
use std::backtrace::Backtrace;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use wz_capi_pico::{
    z_bytes_from_static_str, z_bytes_move, z_closure_query, z_closure_query_move, z_closure_reply,
    z_closure_reply_move, z_config_default, z_config_loan_mut, z_declare_queryable, z_get,
    z_get_options_default, z_get_options_t, z_loaned_query_t, z_loaned_reply_t, z_owned_bytes_t,
    z_owned_closure_query_t, z_owned_closure_reply_t, z_owned_config_t, z_owned_queryable_t,
    z_query_keyexpr, z_query_reply, z_queryable_move, z_queryable_options_default,
    z_queryable_options_t, z_reply_is_ok, z_session_loan, z_undeclare_queryable,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};

use streams::Streams;
use world::World;

/// World time past a declaration by which the other session holds it: a few turns.
const DECLARED_MS: u64 = 100;

/// Whether the blocks taken now are kept.
static KEEPING: AtomicBool = AtomicBool::new(false);
/// Each block taken while `KEEPING` and not given back yet, by its address: its size and the
/// stack that took it.
static HELD: Mutex<BTreeMap<usize, (usize, Backtrace)>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// Whether this thread is writing `HELD`, whose own blocks are not kept. A `const`
    /// initialisation of a type with no destructor, so reading it inside the allocator does not
    /// itself allocate.
    static WRITING: Cell<bool> = const { Cell::new(false) };
}

/// Run `write` on `HELD` unless this thread is writing it already, or is past its thread-locals.
fn held(write: impl FnOnce(&mut BTreeMap<usize, (usize, Backtrace)>)) {
    let entered = WRITING
        .try_with(|writing| !writing.replace(true))
        .unwrap_or(false);
    if !entered {
        return;
    }
    write(&mut HELD.lock().unwrap_or_else(PoisonError::into_inner));
    let _ = WRITING.try_with(|writing| writing.set(false));
}

/// Keep `at`, a block of `size` bytes just taken, when blocks are kept.
fn taken(at: *mut u8, size: usize) {
    if at.is_null() || !KEEPING.load(Ordering::SeqCst) {
        return;
    }
    held(|blocks| {
        blocks.insert(at as usize, (size, Backtrace::force_capture()));
    });
}

/// Forget `at`, a block given back.
fn given_back(at: *mut u8) {
    held(|blocks| {
        blocks.remove(&(at as usize));
    });
}

/// The system's allocator, each block it hands out while `KEEPING` kept until it is given back.
struct Keeping;

// SAFETY: every call is forwarded to the system allocator unchanged; the record only writes this
// file's own table, whose own blocks it does not record.
unsafe impl GlobalAlloc for Keeping {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let at = unsafe { System.alloc(layout) };
        taken(at, layout.size());
        at
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let at = unsafe { System.alloc_zeroed(layout) };
        taken(at, layout.size());
        at
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        given_back(at);
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let moved = unsafe { System.realloc(at, layout, new_size) };
        if !moved.is_null() {
            given_back(at);
            taken(moved, new_size);
        }
        moved
    }
}

#[global_allocator]
static ALLOCATOR: Keeping = Keeping;

/// The key the queryable answers and the get asks. Synthetic.
const KEY: &CStr = c"heap/held/q";
/// What the queryable answers, a payload of static text, as zenoh-pico's example answers.
const ANSWER: &CStr = c"answer";

/// The queries the queryable was handed and the replies the get heard.
static QUERIES: AtomicUsize = AtomicUsize::new(0);
static REPLIES: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn answer(query: *const z_loaned_query_t, _context: *mut c_void) {
    QUERIES.fetch_add(1, Ordering::SeqCst);
    let mut payload: z_owned_bytes_t = unsafe { std::mem::zeroed() };
    // SAFETY: the payload is a place of this frame and the text is static.
    if unsafe { z_bytes_from_static_str(&mut payload, ANSWER.as_ptr()) } == Z_OK {
        // SAFETY: the query is the callback's own, for the length of the call.
        let _ = unsafe {
            z_query_reply(
                query,
                z_query_keyexpr(query),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            )
        };
    }
}

unsafe extern "C" fn heard(reply: *mut z_loaned_reply_t, _context: *mut c_void) {
    // SAFETY: the reply is the callback's own.
    if unsafe { z_reply_is_ok(reply) } {
        REPLIES.fetch_add(1, Ordering::SeqCst);
    }
}

/// A config of `mode`.
unsafe fn config(mode: &CStr) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
    unsafe {
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                mode.as_ptr()
            ),
            Z_OK
        );
    }
    cfg
}

/// A block each line, its size and the stack that took it.
fn held_lines(blocks: &BTreeMap<usize, (usize, Backtrace)>) -> String {
    blocks
        .values()
        .map(|(size, stack)| format!("{size} bytes, taken at:\n{stack}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One run of the scene in a world of its own: a client's queryable asked by a peer, answered in
/// its callback, and both sessions closed, the world and its streams let go of after them. The
/// blocks taken while it runs are kept when `keep`.
fn answered_and_closed(keep: bool) {
    let world = World::new();
    let streams = Streams::new();
    // SAFETY (every unsafe call below): the handles are this test's, made and used on this
    // thread, and the callbacks read only this file's statics.
    let (mut peer_cfg, mut client_cfg) = unsafe { (config(c"peer"), config(c"client")) };
    let mut key: z_view_keyexpr_t = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe { z_view_keyexpr_from_str(&mut key, KEY.as_ptr()) },
        Z_OK
    );
    QUERIES.store(0, Ordering::SeqCst);
    REPLIES.store(0, Ordering::SeqCst);

    KEEPING.store(keep, Ordering::SeqCst);
    unsafe {
        let peer = streams
            .open_with(
                &world,
                &mut peer_cfg,
                &[(Z_CONFIG_LISTEN_KEY, Streams::LOCATOR)],
            )
            .expect("the peer opens");
        let client = streams
            .open_with(
                &world,
                &mut client_cfg,
                &[(Z_CONFIG_CONNECT_KEY, Streams::LOCATOR)],
            )
            .expect("the client opens");
        world.until("the client's link to come up", || {
            world.faces_up(&client) > 0
        });

        let mut closure: z_owned_closure_query_t = std::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut closure, Some(answer), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut options: z_queryable_options_t = std::mem::zeroed();
        z_queryable_options_default(&mut options);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*client),
                &mut queryable,
                z_view_keyexpr_loan(&key),
                z_closure_query_move(&mut closure),
                &options,
            ),
            Z_OK
        );

        // The peer asks once the queryable's declaration has reached it.
        world.for_ms(DECLARED_MS);
        let mut reply: z_owned_closure_reply_t = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(&mut reply, Some(heard), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut get: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut get);
        get.timeout_ms = 1_000;
        assert_eq!(
            z_get(
                z_session_loan(&*peer),
                z_view_keyexpr_loan(&key),
                c"".as_ptr(),
                z_closure_reply_move(&mut reply),
                &mut get,
            ),
            Z_OK
        );
        world.until("CONTROL: a reply to reach the peer", || {
            REPLIES.load(Ordering::SeqCst) > 0
        });
        assert!(
            QUERIES.load(Ordering::SeqCst) >= 1,
            "CONTROL: the queryable was asked"
        );

        assert_eq!(
            z_undeclare_queryable(z_queryable_move(&mut queryable)),
            Z_OK
        );
        for mut session in [client, peer] {
            assert_eq!(world.close_keeping(&mut session), Z_OK);
            World::release(session);
        }
    }
    drop(streams);
    drop(world);
    KEEPING.store(false, Ordering::SeqCst);
}

/// A client's queryable asked by a peer, answered in its callback, and both sessions closed: the
/// heap holds nothing the two took. The CONTROL is the reply the peer heard, so the run went
/// through the queryable's receipt of a query and its answer. Turned red by a block of the query's
/// receipt or answer that its owner does not give back when the session closes.
///
/// The scene runs once before its blocks are kept: what the process makes once and keeps for
/// every session after (the public authorities a TLS dial trusts, a pooled time base's tables,
/// grown to the rooms its sessions set aside) is made then, and a block the second run still holds
/// is one each run leaves behind.
#[test]
fn a_queryable_that_answered_and_closed_leaves_nothing_on_the_heap() {
    answered_and_closed(false);
    answered_and_closed(true);

    let blocks = std::mem::take(&mut *HELD.lock().unwrap_or_else(PoisonError::into_inner));
    let bytes: usize = blocks.values().map(|(size, _)| size).sum();
    assert!(
        blocks.is_empty(),
        "{} blocks, {bytes} bytes, still held:\n{}",
        blocks.len(),
        held_lines(&blocks)
    );
}
