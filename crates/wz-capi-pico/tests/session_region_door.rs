// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(
    feature = "object-pool-region",
    feature = "app-transport",
    feature = "link-tcp",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

//! A session's arena over a region of the program's memory (`zext_config_set_session_region`),
//! reached through the exported `z_*` and `zext_*` symbols as a C program would reach them.
//!
//! What is held: a region of exactly what `zext_config_get_session_region_size` answers of the config
//! holds the arena, whatever lay in it, and an open over a byte less is refused with `Z_EINVAL`, told
//! what it lacks; a second open over any part of a region a session holds is refused; the region is the program's again once the session is dropped, and opens again.
//! A queryable declared on a session in a region is a row of the region (`queryables`).
//!
//! RED reproduction: with the open reserving the build's memory whatever the config names, the
//! short region's open succeeds and nothing is held of the region.
//!
//! Each session listens in the simulated world (`world`) over streams of the program's transport
//! (`streams`), at a locator of its own: the arena is the subject, and no socket of the host is
//! opened.

use wz_test_panics as _;

#[cfg(feature = "call-cause")]
use wz_capi_pico::{call_cause, link_cause};

#[cfg(feature = "call-cause")]
#[path = "support/short_storage.rs"]
mod short_storage;
#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::ffi::CStr;
use std::sync::Arc;

use wz_capi_pico::result::Z_EINVAL;
use wz_capi_pico::session_region::{
    zext_config_get_session_region_size, zext_config_set_session_region,
    zext_session_region_get_state, zext_session_region_state_t,
};
use wz_capi_pico::{
    z_config_default, z_config_drop, z_config_loan, z_config_loan_mut, z_config_move,
    z_owned_config_t, zp_config_insert, ZResult, Z_CONFIG_LISTEN_KEY, Z_OK,
};

use streams::Streams;
use world::{Node, World};

/// A block of a region, aligned as a region's base is.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; 16]);

/// A region of at least `bytes`, what a program left in it still there, leaked so that it outlives
/// any arena laid in it.
fn region(bytes: usize) -> *mut u8 {
    let blocks = vec![Block([0xA5; 16]); bytes.div_ceil(16)].leak();
    blocks.as_mut_ptr().cast()
}

fn state(base: *const u8) -> zext_session_region_state_t {
    let mut out = zext_session_region_state_t {
        struct_size: std::mem::size_of::<zext_session_region_state_t>(),
        ..Default::default()
    };
    // SAFETY: `base` is a region a config was handed, `out` a live struct.
    assert_eq!(
        unsafe { zext_session_region_get_state(base.cast(), &mut out) },
        Z_OK
    );
    out
}

/// Open a session of `world` listening on `endpoint` of `streams` with its arena in the `len`
/// bytes at `base`: the session, or the code `z_open` answered.
unsafe fn open_over(
    world: &World,
    streams: &Arc<Streams>,
    endpoint: &CStr,
    base: *mut u8,
    len: usize,
) -> Result<Node, ZResult> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zext_config_set_session_region(z_config_loan_mut(&mut cfg), base.cast(), len),
        Z_OK
    );
    streams.carry(&mut cfg);
    streams.open_with(world, &mut cfg, &[(Z_CONFIG_LISTEN_KEY, endpoint)])
}

/// The bytes the library says a region takes for a session that listens on `endpoint` of `streams`.
unsafe fn told(streams: &Arc<Streams>, endpoint: &CStr) -> usize {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let loaned = z_config_loan_mut(&mut cfg);
    let listens = zp_config_insert(loaned, Z_CONFIG_LISTEN_KEY, endpoint.as_ptr());
    assert_eq!(listens, Z_OK);
    streams.carry(&mut cfg);
    let sizes = [0; 2].map(|mut bytes| {
        let code = zext_config_get_session_region_size(z_config_loan(&cfg), &mut bytes);
        assert_eq!(code, Z_OK);
        bytes
    });
    assert_eq!(sizes[0], sizes[1], "asked twice of one config");
    z_config_drop(z_config_move(&mut cfg));
    sizes[0]
}

/// Open a session of `world` with `endpoint` of `streams` under `key`, its arena in the build's
/// memory.
#[cfg(feature = "queryable")]
unsafe fn open_plain(world: &World, streams: &Arc<Streams>, key: u8, endpoint: &CStr) -> Node {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    streams
        .open_with(world, &mut cfg, &[(key, endpoint)])
        .expect("a session in the build's memory opens")
}

/// The code an open that was to be refused answered.
fn refusal(opened: Result<Node, ZResult>) -> ZResult {
    match opened {
        Ok(_) => panic!("the open was to be refused"),
        Err(code) => code,
    }
}

/// The thread is told of its last failure that the storage was `lacks` bytes short.
#[cfg(feature = "call-cause")]
#[track_caller]
fn told_short(lacks: usize) {
    let lacks = i32::try_from(lacks).expect("a region under 2 GiB");
    assert_eq!(
        short_storage::cause(),
        (link_cause::ZEXT_CAUSE_SHORT_STORAGE, lacks)
    );
}

#[test]
fn a_sessions_arena_lies_in_the_region_its_config_names() {
    // SAFETY: every region is leaked and handed to the library through its door; every owned
    // value is made and dropped through the library's own doors, once.
    let world = World::new();
    let streams = Streams::new();
    unsafe {
        let endpoint = Streams::at(7447);

        // Too short: refused before anything is bound, the region the program's again.
        let asked = told(&streams, &endpoint);
        let short_len = 1024;
        assert!(
            asked > short_len,
            "CONTROL: a session asks for more: {asked}"
        );
        let short = region(short_len);
        let code = refusal(open_over(&world, &streams, &endpoint, short, short_len));
        assert_eq!(code, Z_EINVAL);
        #[cfg(feature = "call-cause")]
        told_short(asked - short_len);
        assert_eq!(state(short).held_bytes, 0);

        // One byte short of what it asked: refused alike. The region has room for twice that, for
        // the open after the session below, whose endpoint differs.
        let exact = region(2 * asked);
        let code = refusal(open_over(&world, &streams, &endpoint, exact, asked - 1));
        assert_eq!(code, Z_EINVAL);
        #[cfg(feature = "call-cause")]
        told_short(1);
        assert_eq!(state(exact).held_bytes, 0);

        // Exactly what it asked: the arena lies there.
        let session = open_over(&world, &streams, &endpoint, exact, asked)
            .expect("an open over exactly what it asked");
        assert_eq!(state(exact).held_bytes, asked);

        // Held: a second open over it, or over a part of it, is refused, and the first keeps it.
        let other = Streams::at(7448);
        for from in [0, asked / 2] {
            let code = refusal(open_over(&world, &streams, &other, exact.add(from), asked));
            assert_eq!(code, Z_EINVAL, "from {from}");
            #[cfg(feature = "call-cause")]
            assert_eq!(
                short_storage::cause(),
                (link_cause::ZEXT_CAUSE_WRONG_STATE, 0)
            );
            assert_eq!(state(exact).held_bytes, asked);
        }

        // Dropped, the region is the program's again, and opens again.
        world.close(session);
        assert_eq!(state(exact).held_bytes, 0);
        let session =
            open_over(&world, &streams, &other, exact, 2 * asked).expect("the region opens again");
        assert_eq!(state(exact).held_bytes, told(&streams, &other));
        world.close(session);
        assert_eq!(state(exact).held_bytes, 0);
    }
}

/// The log tells nothing of memory the system did not give where a door says what an open takes, which asks
/// the system for none. The CONTROL is a line told beside it. Turned red by a measure whose block, not given,
/// is told as the system's refusal.
#[cfg(feature = "log-sink")]
#[test]
fn a_size_asked_of_an_open_tells_of_no_memory_refused() {
    use std::ffi::c_void;
    use std::sync::{Mutex, PoisonError};
    use wz_capi_pico::log_sink::{
        zext_log_record_t, zext_log_set_callback, zext_log_set_level, zext_log_sink_t,
        ZEXT_LOG_LEVEL_WARN,
    };

    const CONTROL: &str = "a line beside it";
    static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());
    unsafe extern "C" fn keep(_: *mut c_void, record: *const zext_log_record_t) {
        // SAFETY: the record is the library's for the call, its message NUL-terminated.
        let message = unsafe { CStr::from_ptr((*record).message) };
        TOLD.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message.to_string_lossy().into_owned());
    }
    let sink = zext_log_sink_t {
        struct_size: size_of::<zext_log_sink_t>(),
        context: std::ptr::null_mut(),
        write: Some(keep),
        drop: None,
    };
    // SAFETY: the sink's function reads its record alone, and is unset below.
    assert_eq!(unsafe { zext_log_set_callback(&sink) }, Z_OK);
    assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_WARN), Z_OK);
    let streams = Streams::new();
    let endpoint = Streams::at(7451);
    // SAFETY: the config is made and dropped there, through the library's own doors.
    assert_ne!(unsafe { told(&streams, &endpoint) }, 0);
    #[cfg(feature = "config-plan")]
    {
        use wz_capi_pico::config_plan::{zext_config_get_plan, zext_config_plan_t};
        // SAFETY: a config of this frame, a plan of its size, and zeroes, which a plan may be.
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            let mut plan: zext_config_plan_t = std::mem::zeroed();
            plan.struct_size = size_of::<zext_config_plan_t>();
            assert_eq!(zext_config_get_plan(z_config_loan(&cfg), &mut plan), Z_OK);
            z_config_drop(z_config_move(&mut cfg));
        }
    }
    wz_session_core::diag_warn!("{CONTROL}");
    wz_session_core::diag::flush();
    // SAFETY: no sink.
    assert_eq!(unsafe { zext_log_set_callback(std::ptr::null()) }, Z_OK);
    let heard = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(heard.iter().any(|line| line == CONTROL), "{heard:?}");
    let refused = heard.iter().any(|line| line.contains("the system gave no"));
    assert!(!refused, "{heard:?}");
}

/// A queryable declared on a session in a region, where a session takes the memory of its tables at
/// its open.
#[cfg(feature = "queryable")]
mod queryables {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::backtrace::Backtrace;
    use std::cell::{Cell, RefCell};
    use std::ffi::{c_void, CString};

    use wz_capi_pico::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_keyexpr_as_view_string,
        z_loaned_query_t, z_owned_closure_query_t, z_owned_queryable_t, z_queryable_keyexpr,
        z_queryable_loan, z_queryable_move, z_session_loan, z_string_data, z_undeclare_queryable,
        z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan,
        z_view_string_t, Z_CONFIG_CONNECT_KEY,
    };

    use super::streams::carrying;
    use super::*;

    thread_local! {
        /// How many blocks the thread took of the heap while it counts; none while it does not.
        static TAKEN: Cell<Option<usize>> = const { Cell::new(None) };
        /// Where the last block counted was taken: what an assertion on the count names.
        static TAKEN_AT: RefCell<Option<Backtrace>> = const { RefCell::new(None) };
    }

    /// Count a block the thread takes, but for those of the test's own streams as they carry what a
    /// session sent.
    fn taken() {
        let _ = TAKEN.try_with(|taken| {
            if let Some(blocks) = taken.get().filter(|_| !carrying()) {
                // The trace's own blocks are not the call's.
                taken.set(None);
                let at = Backtrace::force_capture();
                TAKEN_AT.with(|last| last.replace(Some(at)));
                taken.set(Some(blocks + 1));
            }
        });
    }

    /// How many blocks of the heap `call` took on this thread, and what it answered.
    fn counted<R>(call: impl FnOnce() -> R) -> (usize, R) {
        TAKEN.set(Some(0));
        let answer = call();
        (TAKEN.take().expect("the count stands"), answer)
    }

    /// The system's allocator, each block a counting thread takes counted.
    struct Counting;

    // SAFETY: every call is forwarded to the system allocator unchanged; the count is a cell of
    // the thread's, which allocates nothing.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            taken();
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            taken();
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
            unsafe { System.dealloc(at, layout) }
        }

        unsafe fn realloc(&self, at: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            taken();
            unsafe { System.realloc(at, layout, new_size) }
        }
    }

    #[global_allocator]
    static HEAP: Counting = Counting;

    /// The queryables a session declares, one after another.
    const QUERYABLES: usize = 8;

    /// The blocks of the heap each declaration and each undeclaration of a session's queryables
    /// took, and where the key of each lay.
    #[derive(Default)]
    struct Declared {
        declares: [usize; QUERYABLES],
        undeclares: [usize; QUERYABLES],
        keys: [usize; QUERYABLES],
        /// Where the last of those blocks was taken.
        taken_at: String,
    }

    unsafe extern "C" fn no_answer(_query: *const z_loaned_query_t, _context: *mut c_void) {}

    /// Declare [`QUERYABLES`] queryables on `node`'s session, each told to its peer in the call,
    /// then undeclare them in that order.
    unsafe fn declare_all(world: &World, streams: &Streams, node: &Node) -> Declared {
        let mut read = Declared::default();
        TAKEN_AT.take();
        let mut held = Vec::new();
        for at in 0..QUERYABLES {
            let text = CString::new(format!("region/queryable/{at}")).expect("a key");
            let mut key: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, text.as_ptr()), Z_OK);
            let mut closure: z_owned_closure_query_t = std::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(no_answer), None, std::ptr::null_mut()),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            let sent = streams.sends();
            let (blocks, declared) = counted(|| {
                z_declare_queryable(
                    z_session_loan(&**node),
                    &mut queryable,
                    z_view_keyexpr_loan(&key),
                    z_closure_query_move(&mut closure),
                    std::ptr::null(),
                )
            });
            assert_eq!(declared, Z_OK);
            assert!(streams.sends() > sent, "CONTROL: the peer is told it");
            read.declares[at] = blocks;

            let lent = z_queryable_keyexpr(z_queryable_loan(&queryable));
            let mut name: z_view_string_t = std::mem::zeroed();
            assert_eq!(z_keyexpr_as_view_string(lent, &mut name), Z_OK);
            read.keys[at] = z_string_data(z_view_string_loan(&name)) as usize;
            held.push(queryable);
            world.turn();
        }
        for (blocks, queryable) in read.undeclares.iter_mut().zip(&mut held) {
            let (took, undeclared) = counted(|| z_undeclare_queryable(z_queryable_move(queryable)));
            assert_eq!(undeclared, Z_OK);
            *blocks = took;
            world.turn();
        }
        if let Some(at) = TAKEN_AT.take() {
            read.taken_at = at.to_string();
        }
        read
    }

    /// A queryable of a session whose arena lies in a region of the program's is declared, told to
    /// the peer and undeclared with no block of the heap, as on a session in the build's memory; its
    /// key lies in the region, which grows by nothing. CONTROLS: a block taken is counted; no key
    /// of the other session lies in the region.
    ///
    /// Turned red by a declaration that takes a block of its own for a session in a region, or by
    /// a session whose keys are kept beside the region its config names.
    #[test]
    fn a_queryable_of_a_session_in_a_region_is_a_row_of_it_and_takes_no_heap() {
        let (blocks, kept) = counted(|| Box::new([0u8; 64]));
        assert_eq!(blocks, 1, "CONTROL: a block taken is counted");
        drop(kept);

        // SAFETY: as `a_sessions_arena_lies_in_the_region_its_config_names`.
        unsafe {
            let world = World::new();
            let streams = Streams::new();
            let endpoint = Streams::at(7447);

            let bytes = told(&streams, &endpoint);
            let base = region(bytes);
            let listener = open_over(&world, &streams, &endpoint, base, bytes)
                .expect("an open over exactly what it asked");
            let dialler = open_plain(&world, &streams, Z_CONFIG_CONNECT_KEY, &endpoint);
            world.until("the region's session is linked", || {
                world.faces_up(&listener) == 1
            });
            let in_region = declare_all(&world, &streams, &listener);
            assert_eq!(state(base).held_bytes, bytes, "the region grew by nothing");
            world.close(dialler);
            world.close(listener);

            let listener = open_plain(&world, &streams, Z_CONFIG_LISTEN_KEY, &endpoint);
            let dialler = open_plain(&world, &streams, Z_CONFIG_CONNECT_KEY, &endpoint);
            world.until("the other session is linked", || {
                world.faces_up(&listener) == 1
            });
            let elsewhere = declare_all(&world, &streams, &listener);
            world.close(dialler);
            world.close(listener);

            for (read, memory) in [
                (&in_region, "the region"),
                (&elsewhere, "the build's memory"),
            ] {
                for (blocks, done) in [
                    (&read.declares, "declared"),
                    (&read.undeclares, "undeclared"),
                ] {
                    assert_eq!(
                        *blocks, [0; QUERYABLES],
                        "{done} in {memory}, the last block taken at {}",
                        read.taken_at
                    );
                }
            }
            let arena = base as usize..base as usize + bytes;
            assert!(
                in_region.keys.iter().all(|key| arena.contains(key)),
                "each key lies in the region"
            );
            assert!(
                !elsewhere.keys.iter().any(|key| arena.contains(key)),
                "CONTROL: no key of the other session does"
            );
        }
    }
}
