// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two pico sessions over the program's own transport, and an allocator that counts what they
//! allocate, written once for the executables that measure the memory of the pico C ABI.
//!
//! The transport is an in-memory pipe (no socket), so every allocation a window counts is the
//! library's or the test's own. The allocator counts every allocation made while a window is
//! open, keeps the part the calling thread made apart, follows the blocks the window made until
//! they are let go of, and can fail one of them on request. It leaves out the process's main
//! thread, the test harness's own (`on_the_harness_thread`). A
//! test file includes this module and installs the allocator as its executable's own:
//!
//! ```text
//! #[path = "support/pipe_pair.rs"]
//! mod pipe_pair;
//! #[global_allocator]
//! static ALLOCATOR: pipe_pair::Injecting = pipe_pair::Injecting;
//! ```
//!
//! Each file uses the part of it its measurement needs.
#![allow(dead_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Once};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wz_host_test_support::program_storage::ProgramStorage;
use wz_host_test_support::stall::until;

#[path = "program_transports.rs"]
mod program_transports;
use program_transports::ProgramTransports;

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_datagram_meta_t, zext_link_kind_t, zext_link_result_t,
    zext_link_t, zext_loaned_transport_t, zext_owned_transport_t, zext_transport_accepted,
    zext_transport_closed, zext_transport_event, zext_transport_loan, zext_transport_received,
    zext_transport_storage_size, zext_transport_t, ZEXT_LINK_CLOSED, ZEXT_LINK_EVENT_CONNECTED,
    ZEXT_LINK_EVENT_WRITABLE, ZEXT_LINK_GROUP, ZEXT_LINK_OK, ZEXT_LINK_STREAM_DIAL,
    ZEXT_LINK_STREAM_LISTEN, ZEXT_LINK_WOULD_BLOCK,
};
use wz_capi_pico::result::ZEXT_ERR_LINK_FULL;
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_query,
    z_closure_query_move, z_closure_reply, z_closure_reply_move, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
    z_congestion_control_t, z_declare_queryable, z_declare_subscriber, z_get,
    z_get_options_default, z_get_options_t, z_loaned_query_t, z_loaned_reply_t, z_loaned_sample_t,
    z_open, z_owned_bytes_t, z_owned_closure_query_t, z_owned_closure_reply_t,
    z_owned_closure_sample_t, z_owned_config_t, z_owned_queryable_t, z_owned_session_t,
    z_owned_subscriber_t, z_put, z_put_options_default, z_put_options_t, z_query_keyexpr,
    z_query_reply, z_queryable_move, z_queryable_options_default, z_queryable_options_t,
    z_reply_is_ok, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    z_subscriber_move, z_undeclare_queryable, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, ZResult, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_EINVAL, Z_OK,
};

// ---------------------------------------------------------------------------------------------
// The allocator: every call counted, and one of them failed on request.

/// Allocations made and not yet freed, by every thread of the process.
pub(crate) static LIVE_ALLOCATIONS: AtomicIsize = AtomicIsize::new(0);
/// Whether a window is open: the allocations made while it is are counted, and one may fail.
static WINDOW_OPEN: AtomicBool = AtomicBool::new(false);
/// Allocations made while the window was open, and the bytes they asked for.
static WINDOW_SEEN: AtomicU64 = AtomicU64::new(0);
static WINDOW_BYTES: AtomicU64 = AtomicU64::new(0);
/// The part of those the calling thread made (`mark_calling_thread`), and its bytes.
static WINDOW_CALLING_SEEN: AtomicU64 = AtomicU64::new(0);
static WINDOW_CALLING_BYTES: AtomicU64 = AtomicU64::new(0);
/// The allocation of the window that fails: the name of the thread that makes it, as
/// `name_words` holds one, and its count among that thread's allocations, from 1; 0 for none.
static FAIL_NAME: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static FAIL_NTH: AtomicU64 = AtomicU64::new(0);
/// How many threads a window tells apart by name: a thread that first allocates past them stands
/// at no place (`NO_PLACE`), which no point names.
const PLACES: usize = 128;
/// No place of the window's table of names.
const NO_PLACE: u32 = u32::MAX;

/// One thread of a window, by the name it held as it first allocated there.
struct NamePlace {
    /// The name, as `name_words` holds one.
    name: [AtomicU64; 2],
    /// Set once `name` and `thread` are written.
    written: AtomicBool,
    /// Set where another thread of the window took a place under the same name.
    shared: AtomicBool,
    /// The allocations the thread made in the window.
    seen: AtomicU64,
}

impl NamePlace {
    const fn new() -> Self {
        Self {
            name: [const { AtomicU64::new(0) }; 2],
            written: AtomicBool::new(false),
            shared: AtomicBool::new(false),
            seen: AtomicU64::new(0),
        }
    }

    fn holds(&self, name: [u64; 2]) -> bool {
        self.name[0].load(Ordering::SeqCst) == name[0]
            && self.name[1].load(Ordering::SeqCst) == name[1]
    }

    fn name(&self) -> String {
        name_text([
            self.name[0].load(Ordering::SeqCst),
            self.name[1].load(Ordering::SeqCst),
        ])
    }
}

/// The window's threads, a place for each in the order they first allocated in it.
static NAMES: [NamePlace; PLACES] = [const { NamePlace::new() }; PLACES];
/// How many places of `NAMES` the window gave out, past its length too.
static NAMES_TAKEN: AtomicUsize = AtomicUsize::new(0);
/// The window's number, so a thread tells its first allocation of a window from the rest.
static WINDOW_NUMBER: AtomicU64 = AtomicU64::new(0);
/// Whether the window's failing allocation was reached.
static FIRED: AtomicBool = AtomicBool::new(false);
/// Whether the failing allocation writes the stack that asked for it (`name_failed_allocation`).
static NAME_FAILED: AtomicBool = AtomicBool::new(false);
/// How many of a window's allocations its trace keeps (`trace_window`).
const TRACE_SLOTS: usize = 256;
/// Whether the window keeps a trace of the allocations it counts.
static TRACING: AtomicBool = AtomicBool::new(false);
/// Each allocation a traced window counted, in the order it counted them, as
/// `TracedAllocation::word` writes it; 0 past the last. Atomics only, so the trace allocates
/// nothing inside the allocator.
static TRACE: [AtomicU64; TRACE_SLOTS] = [const { AtomicU64::new(0) }; TRACE_SLOTS];

thread_local! {
    /// Whether this thread is the calling thread, whose allocations a window counts apart. A
    /// `const` initialisation of a type with no destructor, so reading it inside the allocator
    /// does not itself allocate.
    static CALLING: Cell<bool> = const { Cell::new(false) };
    /// Whether this thread is the process's main thread: 0 not read yet, 1 it is, 2 it is not.
    /// A `const` initialisation with no destructor, as `CALLING`.
    static PROCESS_MAIN: Cell<u8> = const { Cell::new(0) };
    /// The window this thread last allocated in (`WINDOW_NUMBER`), its place in the window's table
    /// of names and how many allocations it made there. A `const` initialisation with no
    /// destructor, as `CALLING`.
    static PLACED: Cell<(u64, u32, u64)> = const { Cell::new((0, 0, 0)) };
}

/// Whether the allocating thread is the process's main thread, which in a test executable is the
/// test harness's: it starts each test on a thread of its own and, once one has run for a minute,
/// prints that it has, an allocation on the harness's clock that lands in whatever window is open
/// then and is no allocation of the library's. Read once a thread from the operating system, so
/// no allocation is made to read it; where the main thread cannot be told so, none is left out.
pub(crate) fn on_the_harness_thread() -> bool {
    #[cfg(target_os = "linux")]
    {
        PROCESS_MAIN.with(|main| {
            if main.get() == 0 {
                // SAFETY: two system calls that read the thread's and the process's ids.
                let is_main = unsafe {
                    libc::syscall(libc::SYS_gettid) == libc::c_long::from(libc::getpid())
                };
                main.set(if is_main { 1 } else { 2 });
            }
            main.get() == 1
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// What the window makes of one allocation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Counted {
    /// No window is open.
    Outside,
    /// Counted by the open window.
    Inside,
    /// Counted, and the one the window fails.
    Fails,
}

/// Count one allocation of `size` bytes.
fn count_one(size: usize) -> Counted {
    if !WINDOW_OPEN.load(Ordering::SeqCst) || on_the_harness_thread() {
        return Counted::Outside;
    }
    let n = WINDOW_SEEN.fetch_add(1, Ordering::SeqCst) + 1;
    WINDOW_BYTES.fetch_add(size as u64, Ordering::SeqCst);
    // A point is named by the thread's name and its own count, never by the window's count:
    // threads allocate side by side, and the window's n-th allocation is whichever came n-th.
    let (place, nth) = PLACED.with(|placed| {
        let window = WINDOW_NUMBER.load(Ordering::SeqCst);
        let (last, place, nth) = placed.get();
        let (place, nth) = if last == window {
            (place, nth + 1)
        } else {
            (take_name_place(), 1)
        };
        placed.set((window, place, nth));
        (place, nth)
    });
    let named = usize::try_from(place).ok().and_then(|at| NAMES.get(at));
    if let Some(named) = named {
        named.seen.fetch_add(1, Ordering::SeqCst);
    }
    let calling = CALLING.with(Cell::get);
    if calling {
        WINDOW_CALLING_SEEN.fetch_add(1, Ordering::SeqCst);
        WINDOW_CALLING_BYTES.fetch_add(size as u64, Ordering::SeqCst);
    }
    if TRACING.load(Ordering::SeqCst) {
        if let Some(slot) = usize::try_from(n - 1).ok().and_then(|at| TRACE.get(at)) {
            let traced = TracedAllocation {
                thread: allocating_thread(),
                place,
                calling,
                bytes: u32::try_from(size).unwrap_or(u32::MAX >> 1),
            };
            slot.store(traced.word(), Ordering::SeqCst);
        }
    }
    let failing = [
        FAIL_NAME[0].load(Ordering::SeqCst),
        FAIL_NAME[1].load(Ordering::SeqCst),
    ];
    if nth == FAIL_NTH.load(Ordering::SeqCst) && named.is_some_and(|named| named.holds(failing)) {
        FIRED.store(true, Ordering::SeqCst);
        if NAME_FAILED.load(Ordering::SeqCst) {
            write_failed_site(size);
        }
        return Counted::Fails;
    }
    Counted::Inside
}

/// Write the failing allocation's stack to stderr from now on, or not: what tells which part of a
/// call a point's failure fell in, read one run at a time.
pub(crate) fn name_failed_allocation(on: bool) {
    NAME_FAILED.store(on, Ordering::SeqCst);
}

/// One allocation of a window: the name of the thread that makes it, which a thread of the
/// library takes from its role (`wz_host_sync::ThreadRole`), and its count among that thread's
/// allocations in the window, from 1.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Point {
    pub(crate) thread: String,
    pub(crate) nth: u64,
}

impl std::fmt::Display for Point {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.thread, self.nth)
    }
}

/// One allocation a traced window counted: the thread that made it (its id with the operating
/// system, 0 where none is read), its place in the window's table of names (`place_name`),
/// whether it is the calling thread, and the bytes it asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TracedAllocation {
    pub(crate) thread: u32,
    pub(crate) place: u32,
    pub(crate) calling: bool,
    pub(crate) bytes: u32,
}

impl TracedAllocation {
    /// The allocation in one word, never 0 as no allocation asks for no bytes: the thread's id in
    /// the top 22 bits (the most a thread id on Linux takes), its place in the 10 below, the
    /// calling mark at bit 31 and the bytes under it.
    fn word(self) -> u64 {
        (u64::from(self.thread & 0x3f_ffff) << 42)
            | (u64::from(self.place & 0x3ff) << 32)
            | (u64::from(self.calling) << 31)
            | u64::from(self.bytes & (u32::MAX >> 1))
    }

    fn of_word(word: u64) -> Self {
        Self {
            thread: u32::try_from(word >> 42).unwrap_or(u32::MAX),
            place: u32::try_from((word >> 32) & 0x3ff).unwrap_or(u32::MAX),
            calling: word & (1 << 31) != 0,
            bytes: u32::try_from(word & u64::from(u32::MAX >> 1)).unwrap_or(0),
        }
    }
}

/// Take the allocating thread's place in the window's table of names, read with no allocation:
/// its name written before the place is marked written, then every other written place
/// read for the same name. Of two threads of one name that take their places at once, the one
/// whose mark comes last in the order of every thread's reads the other's, so each such name is
/// marked shared, and `Seen::shared` names it.
fn take_name_place() -> u32 {
    let name = own_name();
    let at = NAMES_TAKEN.fetch_add(1, Ordering::SeqCst);
    let Some(place) = NAMES.get(at) else {
        return NO_PLACE;
    };
    place.name[0].store(name[0], Ordering::SeqCst);
    place.name[1].store(name[1], Ordering::SeqCst);
    place.written.store(true, Ordering::SeqCst);
    let taken = NAMES_TAKEN.load(Ordering::SeqCst).min(PLACES);
    for (other_at, other) in NAMES[..taken].iter().enumerate() {
        if other_at != at && other.written.load(Ordering::SeqCst) && other.holds(name) {
            other.shared.store(true, Ordering::SeqCst);
            place.shared.store(true, Ordering::SeqCst);
        }
    }
    u32::try_from(at).unwrap_or(NO_PLACE)
}

/// The allocating thread's name as the operating system holds it, read with no allocation. None
/// where it cannot be read, so every thread there holds one name, which the window marks shared.
fn own_name() -> [u64; 2] {
    #[cfg(target_os = "linux")]
    let name = {
        let mut name = [0u8; 16];
        // SAFETY: the call writes at most 16 bytes, NUL-ended, into the buffer.
        unsafe { libc::prctl(libc::PR_GET_NAME, name.as_mut_ptr()) };
        name
    };
    #[cfg(not(target_os = "linux"))]
    let name = [0u8; 16];
    let len = name
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(name.len());
    name_words(&name[..len])
}

/// `name`, its first 15 bytes as a thread's name holds at most, in two words, the bytes past it
/// zero.
fn name_words(name: &[u8]) -> [u64; 2] {
    let mut bytes = [0u8; 16];
    let len = name.len().min(15);
    bytes[..len].copy_from_slice(&name[..len]);
    let (low, high) = bytes.split_at(8);
    [
        u64::from_ne_bytes(low.try_into().expect("eight bytes")),
        u64::from_ne_bytes(high.try_into().expect("eight bytes")),
    ]
}

/// The name `name_words` wrote `words` from.
fn name_text(words: [u64; 2]) -> String {
    let mut bytes = Vec::with_capacity(16);
    bytes.extend_from_slice(&words[0].to_ne_bytes());
    bytes.extend_from_slice(&words[1].to_ne_bytes());
    let len = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..len]).into_owned()
}

/// Give the calling thread `name` with the operating system, at most 15 bytes of it: what a test
/// names the thread it calls the library on by, so the points of that thread are named apart from
/// every thread of the library's.
pub(crate) fn name_this_thread(name: &str) {
    let mut ended = [0u8; 16];
    let len = name.len().min(15);
    ended[..len].copy_from_slice(&name.as_bytes()[..len]);
    #[cfg(target_os = "linux")]
    {
        // SAFETY: a NUL-ended text of at most 16 bytes, which the call copies.
        unsafe { libc::prctl(libc::PR_SET_NAME, ended.as_ptr()) };
    }
}

/// The name the thread at `place` of the window that is open or last was held, read outside any
/// window: the read allocates.
pub(crate) fn place_name(place: u32) -> String {
    usize::try_from(place)
        .ok()
        .and_then(|at| NAMES.get(at))
        .filter(|named| named.written.load(Ordering::SeqCst))
        .map_or_else(|| "(no place)".to_owned(), NamePlace::name)
}

/// The allocating thread's id with the operating system, read with no allocation.
fn allocating_thread() -> u32 {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: a system call that reads the calling thread's id.
        u32::try_from(unsafe { libc::syscall(libc::SYS_gettid) }).unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

/// Keep a trace of the allocations each window counts from now on, or not
/// (`window_trace`): what tells which thread's allocation a point fell on, run by run.
pub(crate) fn trace_window(on: bool) {
    TRACING.store(on, Ordering::SeqCst);
}

/// The allocations the last traced window counted, in the order it counted them, up to
/// `TRACE_SLOTS`.
pub(crate) fn window_trace() -> Vec<TracedAllocation> {
    TRACE
        .iter()
        .map(|slot| slot.load(Ordering::SeqCst))
        .take_while(|&word| word != 0)
        .map(TracedAllocation::of_word)
        .collect()
}

/// Write the stack of the failing allocation of `size` bytes, with the window shut while it is
/// written: the capture and the write allocate, and those are no part of the call. Another
/// thread's allocation in that time is not counted either, so a run that names its site is read
/// for the site and not for its counts.
fn write_failed_site(size: usize) {
    let was_open = pause_window();
    eprintln!(
        "allocation-fault-site: {size} bytes\n{}",
        std::backtrace::Backtrace::force_capture()
    );
    resume_window(was_open);
}

// ---------------------------------------------------------------------------------------------
// The blocks the window made that are still live, followed by address, so what a call leaves
// behind is told from what the process makes once for its life outside the call (a runtime's
// threads, a lock table grown to their number), which a count of every live block takes in too.

/// Open addressing over the block's address: a slot is `EMPTY`, `GONE` (a block let go, kept so
/// the probe of an address placed past it goes on) or a live block's address. Atomics only, so the
/// allocator allocates nothing to follow a block.
const BORN_BITS: u32 = 13;
const BORN_SLOTS: usize = 1 << BORN_BITS;
const EMPTY: usize = 0;
const GONE: usize = 1;
static BORN: [AtomicUsize; BORN_SLOTS] = [const { AtomicUsize::new(EMPTY) }; BORN_SLOTS];
/// Blocks the window made that no slot was left for.
static BORN_UNFOLLOWED: AtomicU64 = AtomicU64::new(0);

/// The slot an address's probe starts at: the address without its alignment bits, spread over
/// the slots (Fibonacci hashing).
fn born_home(address: usize) -> usize {
    ((address as u64 >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BORN_BITS)) as usize
}

/// Follow `ptr`, a block the window made.
fn born_keep(ptr: *mut u8) {
    let address = ptr as usize;
    let home = born_home(address);
    for step in 0..BORN_SLOTS {
        let slot = &BORN[(home + step) % BORN_SLOTS];
        let mut seen = slot.load(Ordering::SeqCst);
        while seen == EMPTY || seen == GONE {
            match slot.compare_exchange(seen, address, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return,
                Err(now) => seen = now,
            }
        }
    }
    BORN_UNFOLLOWED.fetch_add(1, Ordering::SeqCst);
}

/// Stop following `ptr`: whether it was a block the window made.
fn born_let_go(ptr: *mut u8) -> bool {
    let address = ptr as usize;
    let home = born_home(address);
    for step in 0..BORN_SLOTS {
        let slot = &BORN[(home + step) % BORN_SLOTS];
        match slot.load(Ordering::SeqCst) {
            EMPTY => return false,
            seen if seen == address => {
                return slot
                    .compare_exchange(address, GONE, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
            }
            _ => {}
        }
    }
    false
}

/// The blocks the last window made that are still live, wherever they were let go of since.
pub(crate) fn window_blocks_live() -> u64 {
    BORN.iter()
        .filter(|slot| !matches!(slot.load(Ordering::SeqCst), EMPTY | GONE))
        .count() as u64
}

/// The blocks the last window made that `window_blocks_live` could not follow: more than it has
/// slots for.
pub(crate) fn window_blocks_unfollowed() -> u64 {
    BORN_UNFOLLOWED.load(Ordering::SeqCst)
}

/// The allocator a test file installs as its executable's own (`#[global_allocator]`).
pub(crate) struct Injecting;

// SAFETY: every call is forwarded to the system allocator unchanged, except the one the window
// fails, which returns null as an allocator out of memory does, and touches nothing.
unsafe impl GlobalAlloc for Injecting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let counted = count_one(layout.size());
        if counted == Counted::Fails {
            return std::ptr::null_mut();
        }
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            LIVE_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            if counted == Counted::Inside {
                born_keep(ptr);
            }
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let counted = count_one(layout.size());
        if counted == Counted::Fails {
            return std::ptr::null_mut();
        }
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            LIVE_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            if counted == Counted::Inside {
                born_keep(ptr);
            }
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // Before the system takes the block back: past that its address may be another
        // thread's new block.
        born_let_go(ptr);
        unsafe { System.dealloc(ptr, layout) };
        LIVE_ALLOCATIONS.fetch_sub(1, Ordering::Relaxed);
    }

    // A failed reallocation leaves the block where it was, as the system's does. A block the
    // window made stays one where it moves; one made before is not made by the move.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if count_one(new_size) == Counted::Fails {
            return std::ptr::null_mut();
        }
        let born = born_let_go(ptr);
        let moved = unsafe { System.realloc(ptr, layout, new_size) };
        if born {
            born_keep(if moved.is_null() { ptr } else { moved });
        }
        moved
    }
}

/// Count the allocations the thread that calls this makes while a window is open apart from every
/// other thread's (`Seen::calling_allocations`).
pub(crate) fn mark_calling_thread() {
    CALLING.with(|calling| calling.set(true));
}

/// Open a window: count from now on every allocation but the harness thread's, each thread's by
/// its name, with no block followed yet, and fail the one at `fail`, if any.
pub(crate) fn open_window(fail: Option<&Point>) {
    for place in &NAMES {
        place.written.store(false, Ordering::SeqCst);
        place.shared.store(false, Ordering::SeqCst);
        place.seen.store(0, Ordering::SeqCst);
    }
    NAMES_TAKEN.store(0, Ordering::SeqCst);
    WINDOW_NUMBER.fetch_add(1, Ordering::SeqCst);
    FIRED.store(false, Ordering::SeqCst);
    WINDOW_SEEN.store(0, Ordering::SeqCst);
    WINDOW_BYTES.store(0, Ordering::SeqCst);
    WINDOW_CALLING_SEEN.store(0, Ordering::SeqCst);
    WINDOW_CALLING_BYTES.store(0, Ordering::SeqCst);
    for slot in &TRACE {
        slot.store(0, Ordering::SeqCst);
    }
    let failing = fail.map_or([0; 2], |point| name_words(point.thread.as_bytes()));
    FAIL_NAME[0].store(failing[0], Ordering::SeqCst);
    FAIL_NAME[1].store(failing[1], Ordering::SeqCst);
    FAIL_NTH.store(fail.map_or(0, |point| point.nth), Ordering::SeqCst);
    for slot in &BORN {
        slot.store(EMPTY, Ordering::SeqCst);
    }
    BORN_UNFOLLOWED.store(0, Ordering::SeqCst);
    WINDOW_OPEN.store(true, Ordering::SeqCst);
}

/// What the window saw.
pub(crate) struct Seen {
    /// Allocations by every thread, and the bytes they asked for.
    pub(crate) allocations: u64,
    pub(crate) bytes: u64,
    /// The part of those the calling thread made.
    pub(crate) calling_allocations: u64,
    pub(crate) calling_bytes: u64,
    /// Whether the allocation the window was to fail was reached.
    pub(crate) fired: bool,
    /// The allocations of each thread that made any, by its name, in the order of the names.
    pub(crate) places: Vec<(String, u64)>,
    /// The names two threads or more that allocated held, in their order: a point of such a name
    /// fails whichever of them reaches its count first.
    pub(crate) shared: Vec<String>,
}

/// Stop counting, the window's counts kept, until `resume_window` is handed what this returns:
/// whether a window was open. What a round does that is no part of the operation it measures.
pub(crate) fn pause_window() -> bool {
    WINDOW_OPEN.swap(false, Ordering::SeqCst)
}

/// Count again after `pause_window`, when the window was open as it paused.
pub(crate) fn resume_window(was_open: bool) {
    if was_open {
        WINDOW_OPEN.store(true, Ordering::SeqCst);
    }
}

pub(crate) fn close_window() -> Seen {
    WINDOW_OPEN.store(false, Ordering::SeqCst);
    FAIL_NTH.store(0, Ordering::SeqCst);
    let taken = &NAMES[..NAMES_TAKEN.load(Ordering::SeqCst).min(PLACES)];
    let written = || {
        taken
            .iter()
            .filter(|place| place.written.load(Ordering::SeqCst))
    };
    let mut places: Vec<(String, u64)> = written()
        .map(|place| (place.name(), place.seen.load(Ordering::SeqCst)))
        .collect();
    places.sort();
    let mut shared: Vec<String> = written()
        .filter(|place| place.shared.load(Ordering::SeqCst))
        .map(NamePlace::name)
        .collect();
    shared.sort();
    shared.dedup();
    Seen {
        allocations: WINDOW_SEEN.load(Ordering::SeqCst),
        bytes: WINDOW_BYTES.load(Ordering::SeqCst),
        calling_allocations: WINDOW_CALLING_SEEN.load(Ordering::SeqCst),
        calling_bytes: WINDOW_CALLING_BYTES.load(Ordering::SeqCst),
        fired: FIRED.load(Ordering::SeqCst),
        places,
        shared,
    }
}

// ---------------------------------------------------------------------------------------------
// Every panic of the process, a library thread's included.

pub(crate) static PANICS: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn count_panics() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICS.fetch_add(1, Ordering::SeqCst);
            previous(info);
        }));
    });
}

// ---------------------------------------------------------------------------------------------
// The program's transport: one stream pair between two transports, in memory. Nothing on the
// path a message takes allocates, so every allocation a window counts is the library's.

/// The locator the listening session listens on and the dialling session dials. Synthetic.
#[cfg(feature = "link-tcp")]
pub(crate) const LISTEN: &CStr = c"tcp/192.0.2.100:7447";
/// The address the listening program accepts the dial under. Synthetic.
#[cfg(feature = "link-tcp")]
pub(crate) const ACCEPTED_REMOTE: &CStr = c"tcp/192.0.2.200:41000";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Listening,
    Dialling,
}

impl Side {
    fn index(self) -> usize {
        match self {
            Side::Listening => 0,
            Side::Dialling => 1,
        }
    }

    fn other(self) -> Self {
        match self {
            Side::Listening => Side::Dialling,
            Side::Dialling => Side::Listening,
        }
    }
}

#[derive(Default)]
pub(crate) struct Pipe {
    /// Each side's owned transport, by `Side::index`.
    transports: ProgramTransports,
    /// The listening side's listener link, 0 while it has none.
    listener: AtomicU64,
    /// Each side's end of the pair, 0 while there is no pair.
    ends: [AtomicU64; 2],
    /// A side's link whose send waits for the other side's end to be read down, 0 for none.
    waiting: [AtomicU64; 2],
    /// The most bytes a side's send hands the other side's end in one call, 0 while no call was
    /// refused for its length: the receiving link's bound, which no call tells the program, read
    /// from the refusals (zext/transport.h, THE RECEIVE BOUND).
    parts: [AtomicUsize; 2],
    /// A dialled link to report connected, from the pipe's own thread, 0 for none.
    connecting: Mutex<u64>,
    connect_wake: Condvar,
    stopping: AtomicBool,
    /// Whether a dial is refused, as an endpoint nothing listens on refuses it: what keeps a
    /// session whose link a test let end from dialling it again at once.
    refusing: AtomicBool,
    /// Whether every send is taken and carried nowhere, as a link whose peer went silent: what
    /// lets a test have each side's lease of the other expire, which a side that still heard the
    /// other's keepalive would not.
    muted: AtomicBool,
    /// The sends taken while muted, by each side.
    swallowed: [AtomicUsize; 2],
    /// Whether the listening side's listen is refused, as a port another program holds refuses
    /// it: what keeps a session's listen locator for it to listen on again behind its open.
    refusing_listens: AtomicBool,
    /// The listens refused while `refusing_listens`.
    listens_refused: AtomicUsize,
    /// The links the listening session let go that were accepted beside the pair
    /// (`Pipe::accept_beside`): neither the listener nor its end of the pair.
    beside_closed: AtomicUsize,
    /// The transports whose drop has run.
    drops: AtomicUsize,
    /// What the listening side did with the link it accepted, and where its stream stands.
    listening: Mutex<(ListeningAnswer, StreamReading)>,
    /// The listening links the listening side let go that were neither its listener nor its end
    /// of the pair, read under one lock with the pairing a dial makes (`on_open`).
    pairing: Mutex<Pairing>,
    /// A dialled link whose connection is reported lost right after it is reported made: the
    /// listening side let its end go before the two were paired (`on_open`).
    lost_at_connect: AtomicU64,
}

/// What the listening side let go outside the pair, kept until it is known whose it was. Both
/// lists have their room from the start, so a side's close takes no memory a window would count as
/// the library's.
struct Pairing {
    /// Whether a dial is between handing the listening side its link and pairing the two ends.
    dialling: bool,
    /// The links let go while a dial was: its own accepted link, let go before it was paired, or
    /// one accepted beside the pair.
    let_go_while_dialling: Vec<zext_link_t>,
    /// The listening ends the dialling side let go of last (`Pairing::release`), whose close by the
    /// listening side, if it comes, is of no link beside the pair: a session closes a link the
    /// program reported closed only where its own close of it was under way already.
    released: Vec<zext_link_t>,
}

impl Pairing {
    /// More links than a pair's two sessions let go of at once, and more than are let go of
    /// between an end's release and the close the listening side was making of it.
    const ROOM: usize = 16;

    /// The dialling side let go of the pair whose listening end is `end`: the oldest released end
    /// makes room for it.
    fn release(&mut self, end: zext_link_t) {
        if self.released.len() == Self::ROOM {
            self.released.remove(0);
        }
        self.released.push(end);
    }
}

impl Default for Pairing {
    fn default() -> Self {
        Self {
            dialling: false,
            let_go_while_dialling: Vec::with_capacity(Self::ROOM),
            released: Vec::with_capacity(Self::ROOM),
        }
    }
}

/// What the listening side did with the link it accepted, read as the dialling end reads it: what
/// a dial that failed is laid to the listening side by, when the failure is that side's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListeningAnswer {
    /// The dialling side handed the listening one bytes.
    pub(crate) asked: bool,
    /// The listening side handed the dialling one bytes.
    pub(crate) answered: bool,
    /// One of the batches it handed over opened with a Close.
    pub(crate) closed: bool,
    /// It let its end of the link go while the dialling end was still open.
    pub(crate) let_go: bool,
}

/// Where the listening side's stream stands, read as the dialling end reads it: each batch behind
/// its two-byte length (zext/transport.h), its first byte the header of its first message.
#[derive(Default)]
struct StreamReading {
    prefix: [u8; 2],
    prefix_read: usize,
    batch_left: usize,
    at_header: bool,
}

impl StreamReading {
    /// Read `bytes` on; whether a batch among them opened with a Close.
    fn read(&mut self, bytes: &[u8]) -> bool {
        let mut closed = false;
        for &byte in bytes {
            if self.batch_left == 0 {
                self.prefix[self.prefix_read] = byte;
                self.prefix_read += 1;
                if self.prefix_read == self.prefix.len() {
                    self.batch_left = usize::from(u16::from_le_bytes(self.prefix));
                    self.prefix_read = 0;
                    self.at_header = self.batch_left != 0;
                }
                continue;
            }
            if self.at_header {
                closed |= byte & 0x1f == wz_codecs::wire_const::T_MID_CLOSE;
                self.at_header = false;
            }
            self.batch_left -= 1;
        }
        closed
    }
}

impl Pipe {
    /// A pipe, and the thread that reports a dial connected after `open` has answered, as a
    /// stack reports a connection it made.
    pub(crate) fn start() -> (Arc<Self>, JoinHandle<()>) {
        let pipe = Arc::new(Self::default());
        let teller = Arc::clone(&pipe);
        let thread = std::thread::Builder::new()
            .name("pipe-pair".to_owned())
            .spawn(move || teller.tell_connected())
            .expect("the pipe's thread starts");
        (pipe, thread)
    }

    fn tell_connected(&self) {
        let mut connecting = self.connecting.lock().unwrap();
        loop {
            if self.stopping.load(Ordering::SeqCst) {
                return;
            }
            if *connecting == 0 {
                connecting = self.connect_wake.wait(connecting).unwrap();
                continue;
            }
            // The link stays named while the report waits, so a loss of the pair that comes first
            // (`Pipe::unpair`) finds it unreported and reports it made before it reports it lost.
            drop(connecting);
            std::thread::sleep(Duration::from_millis(1));
            connecting = self.connecting.lock().unwrap();
            self.report_connected(&mut connecting);
        }
    }

    /// Report connected the dialled link that waits for its report, under the lock that names it,
    /// so the report and the link's loss reach the dialling session in the order a stack reports
    /// them: the connection made, then lost. A link closed since is refused by name; the report is
    /// then moot.
    fn report_connected(&self, connecting: &mut u64) {
        let link = std::mem::take(connecting);
        if link != 0 {
            let _ = self.through(Side::Dialling, |transport| unsafe {
                zext_transport_event(transport, link, ZEXT_LINK_EVENT_CONNECTED)
            });
            if self
                .lost_at_connect
                .compare_exchange(link, 0, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                let _ = self.through(Side::Dialling, |transport| unsafe {
                    zext_transport_closed(transport, link, core::ptr::null())
                });
            }
        }
    }

    pub(crate) fn stop(&self, thread: JoinHandle<()>) {
        self.stopping.store(true, Ordering::SeqCst);
        // Under the lock, so the thread is either waiting (and woken) or sees the flag next.
        let guard = self.connecting.lock().unwrap();
        self.connect_wake.notify_all();
        drop(guard);
        thread.join().expect("the pipe's thread ends");
    }

    /// What the listening side has done with the link it accepted so far.
    pub(crate) fn listening_answer(&self) -> ListeningAnswer {
        self.listening.lock().unwrap().0
    }

    /// `side` handed the other side `bytes`.
    fn handed(&self, side: Side, bytes: &[u8]) {
        let mut listening = self.listening.lock().unwrap();
        let (answer, reading) = &mut *listening;
        match side {
            Side::Dialling => answer.asked = true,
            Side::Listening => {
                answer.answered = true;
                answer.closed |= reading.read(bytes);
            }
        }
    }

    /// Run `f` with a loan of `side`'s transport, counted inside it until `f` returns: a null
    /// loan, which every call refuses by name, once it was dropped.
    fn through<R>(&self, side: Side, f: impl FnOnce(*const zext_loaned_transport_t) -> R) -> R {
        self.transports.call(side.index(), f)
    }

    /// Refuse every dial from now on when `refuse`, or answer them again.
    pub(crate) fn refuse_dials(&self, refuse: bool) {
        self.refusing.store(refuse, Ordering::SeqCst);
    }

    /// Carry no send from now on when `mute`, each taken whole, or carry them again.
    pub(crate) fn mute(&self, mute: bool) {
        self.muted.store(mute, Ordering::SeqCst);
    }

    /// The sends taken while muted, the listening side's and the dialling side's.
    pub(crate) fn swallowed(&self) -> [usize; 2] {
        [
            self.swallowed[0].load(Ordering::SeqCst),
            self.swallowed[1].load(Ordering::SeqCst),
        ]
    }

    /// Refuse the listening side's listen from now on when `refuse`, or take it again.
    pub(crate) fn refuse_listens(&self, refuse: bool) {
        self.refusing_listens.store(refuse, Ordering::SeqCst);
    }

    /// The listens refused so far.
    pub(crate) fn listens_refused(&self) -> usize {
        self.listens_refused.load(Ordering::SeqCst)
    }

    /// Hand the listening session a link accepted on its listener beside the pair, as a stack
    /// hands it a connection whose peer never speaks; whether the session took it.
    #[cfg(feature = "link-tcp")]
    pub(crate) fn accept_beside(&self) -> bool {
        let mut accepted: zext_link_t = 0;
        self.through(Side::Listening, |transport| unsafe {
            zext_transport_accepted(
                transport,
                self.listener.load(Ordering::SeqCst),
                ACCEPTED_REMOTE.as_ptr(),
                &mut accepted,
            )
        }) == Z_OK
    }

    /// The links accepted beside the pair that the listening session let go so far.
    pub(crate) fn beside_closed(&self) -> usize {
        self.beside_closed.load(Ordering::SeqCst)
    }

    /// Whether the two ends are paired: no side has closed its end since the last dial.
    pub(crate) fn paired(&self) -> bool {
        self.ends.iter().all(|end| end.load(Ordering::SeqCst) != 0)
    }

    /// Forget the pair `link` is an end of: the other end, 0 for none, or `None` when `link` is
    /// no end of the pair. Under the pairing's lock, so a close of the other end at the same moment
    /// finds the pair whole or this end's letting go recorded, never neither.
    fn unpair(&self, _: &mut Pairing, side: Side, link: u64) -> Option<u64> {
        self.ends[side.index()]
            .compare_exchange(link, 0, Ordering::SeqCst, Ordering::SeqCst)
            .ok()?;
        self.waiting[side.index()].store(0, Ordering::SeqCst);
        let peer = self.ends[side.other().index()].swap(0, Ordering::SeqCst);
        self.waiting[side.other().index()].store(0, Ordering::SeqCst);
        Some(peer)
    }

    /// Tell the end `side` let go of, `peer`, that the pair closed.
    fn tell_lost(&self, side: Side, peer: u64) {
        if peer != 0 {
            // The dial's connection was made when the listening program accepted it (`on_open`):
            // a loss that comes before the pipe's thread reported it is told after that report,
            // as a stack tells a connection the other end let go of at once, and not as a dial
            // that was refused.
            let mut connecting = self.connecting.lock().unwrap();
            if side.other() == Side::Dialling && *connecting == peer {
                self.report_connected(&mut connecting);
            }
            let _ = self.through(side.other(), |transport| unsafe {
                zext_transport_closed(transport, peer, core::ptr::null())
            });
        }
    }
}

pub(crate) struct SideCtx {
    pipe: Arc<Pipe>,
    side: Side,
    /// Where the side's transport lies, given back with this in the transport's `drop`.
    _place: ProgramStorage,
}

unsafe fn ctx<'a>(context: *mut c_void) -> &'a SideCtx {
    &*(context as *const SideCtx)
}

#[cfg(feature = "link-tcp")]
unsafe extern "C" fn on_open(
    context: *mut c_void,
    link: zext_link_t,
    kind: zext_link_kind_t,
    locator: *const c_char,
) -> zext_link_result_t {
    let ctx = ctx(context);
    let pipe = &ctx.pipe;
    if CStr::from_ptr(locator) != LISTEN {
        return ZEXT_LINK_CLOSED;
    }
    match (ctx.side, kind) {
        (Side::Listening, ZEXT_LINK_STREAM_LISTEN)
            if pipe.refusing_listens.load(Ordering::SeqCst) =>
        {
            pipe.listens_refused.fetch_add(1, Ordering::SeqCst);
            ZEXT_LINK_CLOSED
        }
        (Side::Listening, ZEXT_LINK_STREAM_LISTEN) => {
            pipe.listener.store(link, Ordering::SeqCst);
            ZEXT_LINK_OK
        }
        (Side::Dialling, ZEXT_LINK_STREAM_DIAL) if pipe.refusing.load(Ordering::SeqCst) => {
            ZEXT_LINK_CLOSED
        }
        (Side::Dialling, ZEXT_LINK_STREAM_DIAL) => {
            // The listening program accepts the dial, and the two ends are paired before the
            // dial is answered, so neither side sends into nothing.
            {
                let mut pairing = pipe.pairing.lock().unwrap();
                pairing.dialling = true;
                pairing.let_go_while_dialling.clear();
            }
            let mut accepted: zext_link_t = 0;
            let rc = pipe.through(Side::Listening, |transport| {
                zext_transport_accepted(
                    transport,
                    pipe.listener.load(Ordering::SeqCst),
                    ACCEPTED_REMOTE.as_ptr(),
                    &mut accepted,
                )
            });
            // The listening side may act on its link as soon as it is handed it, so whether it
            // let it go first is read under the lock its close is recorded under.
            let mut pairing = pipe.pairing.lock().unwrap();
            pairing.dialling = false;
            let mut let_go_first = false;
            for closed in pairing.let_go_while_dialling.drain(..) {
                if rc == Z_OK && closed == accepted {
                    let_go_first = true;
                } else {
                    pipe.beside_closed.fetch_add(1, Ordering::SeqCst);
                }
            }
            if rc != Z_OK || let_go_first {
                drop(pairing);
                // The listening side refused the connection or let it go at once: the fact its
                // end of a pair records when it lets that go, read the same.
                pipe.listening.lock().unwrap().0.let_go = true;
                if rc != Z_OK {
                    return ZEXT_LINK_CLOSED;
                }
                // Made, then lost, as a stack reports a connection reset as soon as it was made.
                let mut connecting = pipe.connecting.lock().unwrap();
                pipe.lost_at_connect.store(link, Ordering::SeqCst);
                *connecting = link;
                pipe.connect_wake.notify_all();
                return ZEXT_LINK_WOULD_BLOCK;
            }
            pipe.ends[Side::Listening.index()].store(accepted, Ordering::SeqCst);
            pipe.ends[Side::Dialling.index()].store(link, Ordering::SeqCst);
            drop(pairing);
            *pipe.connecting.lock().unwrap() = link;
            pipe.connect_wake.notify_all();
            ZEXT_LINK_WOULD_BLOCK
        }
        _ => ZEXT_LINK_CLOSED,
    }
}

unsafe extern "C" fn on_send(
    context: *mut c_void,
    link: zext_link_t,
    data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    let ctx = ctx(context);
    let pipe = &ctx.pipe;
    let side = ctx.side;
    if pipe.ends[side.index()].load(Ordering::SeqCst) != link {
        return ZEXT_LINK_CLOSED;
    }
    let peer = pipe.ends[side.other().index()].load(Ordering::SeqCst);
    if peer == 0 {
        return ZEXT_LINK_CLOSED;
    }
    if pipe.muted.load(Ordering::SeqCst) {
        pipe.swallowed[side.index()].fetch_add(1, Ordering::SeqCst);
        *written = len;
        return ZEXT_LINK_OK;
    }
    // Registered before the bytes are handed over, so a drain that follows a full refusal at
    // once finds the sender waiting.
    pipe.waiting[side.index()].store(link, Ordering::SeqCst);
    // The bytes go over as a stream's do: in calls no longer than the other end's link takes at
    // once, and as far as its queue takes them now, the rest left to the session's next send.
    let mut taken = 0usize;
    loop {
        let rest = len - taken;
        let part = match pipe.parts[side.index()].load(Ordering::SeqCst) {
            0 => rest,
            most => rest.min(most),
        };
        let rc = pipe.through(side.other(), |transport| {
            zext_transport_received(
                transport,
                peer,
                data.wrapping_add(taken),
                part,
                std::ptr::null(),
            )
        });
        if rc == Z_OK {
            pipe.handed(
                side,
                std::slice::from_raw_parts(data.wrapping_add(taken), part),
            );
            taken += part;
            if taken == len {
                break;
            }
        } else if rc == Z_EINVAL && part > 1 {
            // Longer than the other end's link ever takes at once.
            pipe.parts[side.index()].store(part / 2, Ordering::SeqCst);
        } else if rc == ZEXT_ERR_LINK_FULL {
            if taken == 0 {
                // Nothing was taken; the send waits for the other end to be read down.
                return ZEXT_LINK_WOULD_BLOCK;
            }
            break;
        } else {
            // The other end is closing or gone.
            return ZEXT_LINK_CLOSED;
        }
    }
    pipe.waiting[side.index()].store(0, Ordering::SeqCst);
    *written = taken;
    ZEXT_LINK_OK
}

unsafe extern "C" fn on_close(context: *mut c_void, link: zext_link_t) {
    let ctx = ctx(context);
    let pipe = &ctx.pipe;
    let mut pairing = pipe.pairing.lock().unwrap();
    let peer = pipe.unpair(&mut pairing, ctx.side, link);
    if ctx.side == Side::Dialling {
        if let Some(peer) = peer.filter(|&peer| peer != 0) {
            pairing.release(peer);
        }
    } else {
        let was_listener = pipe
            .listener
            .compare_exchange(link, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
        if !was_listener {
            if peer.is_some() {
                // Still paired, so the dialling end had not let it go first.
                pipe.listening.lock().unwrap().0.let_go = true;
            } else if let Some(at) = pairing.released.iter().position(|&end| end == link) {
                pairing.released.remove(at);
            } else if pairing.dialling {
                // Whose it was is known once the dial has its accepted link (`on_open`).
                pairing.let_go_while_dialling.push(link);
            } else {
                pipe.beside_closed.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    drop(pairing);
    if let Some(peer) = peer {
        pipe.tell_lost(ctx.side, peer);
    }
}

unsafe extern "C" fn on_drained(context: *mut c_void, _link: zext_link_t) {
    let ctx = ctx(context);
    let pipe = &ctx.pipe;
    let sender = ctx.side.other();
    let waiting = pipe.waiting[sender.index()].swap(0, Ordering::SeqCst);
    if waiting != 0 {
        let _ = pipe.through(sender, |transport| {
            zext_transport_event(transport, waiting, ZEXT_LINK_EVENT_WRITABLE)
        });
    }
}

unsafe extern "C" fn on_drop(context: *mut c_void) {
    let ctx = Box::from_raw(context as *mut SideCtx);
    ctx.pipe.drops.fetch_add(1, Ordering::SeqCst);
}

/// A transport of `side` over the pipe, owned at a stable address.
#[cfg(feature = "link-tcp")]
pub(crate) fn make_transport(pipe: &Arc<Pipe>, side: Side) -> *mut zext_owned_transport_t {
    let place = ProgramStorage::of(zext_transport_storage_size);
    let storage = (place.at(), place.bytes());
    let context = Box::into_raw(Box::new(SideCtx {
        pipe: Arc::clone(pipe),
        side,
        _place: place,
    })) as *mut c_void;
    let calls = zext_transport_t {
        struct_size: core::mem::size_of::<zext_transport_t>(),
        context,
        open: Some(on_open),
        send: Some(on_send),
        close: Some(on_close),
        drained: Some(on_drained),
        drop: Some(on_drop),
        datagram_facts: 0,
        reserved: [0; core::mem::size_of::<usize>() - 4],
    };
    pipe.transports.make(side.index(), &calls, storage)
}

/// Release the program's reference to `side`'s transport and free its slot, once no call is
/// inside it (`ProgramTransports::drop_transport`).
pub(crate) fn drop_transport(pipe: &Pipe, side: Side) {
    assert!(
        pipe.transports.drop_transport(side.index()),
        "the {side:?} transport was made and is dropped once"
    );
}

// ---------------------------------------------------------------------------------------------
// Closures, counted when made and when dropped, and what they were handed. None allocates.

#[derive(Default)]
pub(crate) struct Counts {
    /// Closures handed to the library, and the drops it ran of them.
    pub(crate) made: AtomicUsize,
    pub(crate) dropped: AtomicUsize,
    /// Samples the listening session's subscriber was handed.
    pub(crate) heard: AtomicUsize,
    /// Replies the gets were handed, and the gets the library declared over (their closure's
    /// drop, which comes once whatever the get's end).
    pub(crate) replies: AtomicUsize,
    pub(crate) gets_over: AtomicUsize,
}

impl Counts {
    fn balanced(&self) -> bool {
        self.made.load(Ordering::SeqCst) == self.dropped.load(Ordering::SeqCst)
    }
}

/// A closure context for `counts`, counted as made: the library owns it until it runs the drop.
pub(crate) fn context(counts: &Arc<Counts>) -> *mut c_void {
    counts.made.fetch_add(1, Ordering::SeqCst);
    Arc::into_raw(Arc::clone(counts)) as *mut c_void
}

unsafe extern "C" fn counted_drop(context: *mut c_void) {
    let counts = Arc::from_raw(context as *const Counts);
    counts.dropped.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn get_over(context: *mut c_void) {
    let counts = Arc::from_raw(context as *const Counts);
    counts.gets_over.fetch_add(1, Ordering::SeqCst);
    counts.dropped.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, context: *mut c_void) {
    (*(context as *const Counts))
        .heard
        .fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    if z_reply_is_ok(reply) {
        (*(context as *const Counts))
            .replies
            .fetch_add(1, Ordering::SeqCst);
    }
}

/// Every queryable answers with this.
pub(crate) const ANSWER: &CStr = c"answer";

pub(crate) unsafe extern "C" fn on_query(query: *const z_loaned_query_t, _context: *mut c_void) {
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    if z_bytes_copy_from_str(&mut payload, ANSWER.as_ptr()) == Z_OK {
        // A reply into a session that is closing is refused; the asker's deadline answers it.
        let _ = z_query_reply(
            query,
            z_query_keyexpr(query),
            z_bytes_move(&mut payload),
            std::ptr::null(),
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Sessions and the calls under test.

/// The key the listening session hears and answers on, and the one a declaration under test
/// names. Synthetic.
pub(crate) const DATA_KEY: &CStr = c"faults/data";
pub(crate) const ASK_KEY: &CStr = c"faults/ask";
pub(crate) const DECLARED_KEY: &CStr = c"faults/declared/**";

/// How long a run waits for what it waits for: a crossing, a get's end, a drop.
pub(crate) const WAIT_BOUND: Duration = Duration::from_secs(10);
/// A get's own timeout, under [`WAIT_BOUND`], where a get may go unanswered.
pub(crate) const GET_TIMEOUT_MS: u64 = 2_000;
/// The timeout of a get whose answer a test judges, past the test's own wait for the get's end:
/// a host that stalls then ends no get before its answer is read, and a get that ends with none
/// lost it. One whose end is lost too ends no wait for it, and whoever runs the test ends that.
pub(crate) const ANSWERED_GET_TIMEOUT_MS: u64 = 2 * WAIT_BOUND.as_millis() as u64;

pub(crate) unsafe fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(
        z_view_keyexpr_from_str(&mut ke, key.as_ptr()),
        Z_OK,
        "{key:?}"
    );
    ke
}

/// A config with `key` set to the pipe's locator, carrying `transport`.
#[cfg(feature = "link-tcp")]
pub(crate) unsafe fn config_over(
    key: u8,
    transport: *mut zext_owned_transport_t,
) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, LISTEN.as_ptr()),
        Z_OK
    );
    assert_eq!(
        zext_config_set_transport(z_config_loan_mut(&mut cfg), zext_transport_loan(transport)),
        Z_OK
    );
    cfg
}

/// What a pair's sessions' configs are given besides the pipe, before they open.
pub(crate) type Shape = unsafe fn(&mut z_owned_config_t);

/// A config given nothing besides the pipe.
pub(crate) unsafe fn unshaped(_config: &mut z_owned_config_t) {}

#[cfg(feature = "link-tcp")]
pub(crate) unsafe fn open_over(
    key: u8,
    transport: *mut zext_owned_transport_t,
) -> z_owned_session_t {
    open_over_shaped(key, transport, unshaped)
}

/// A session over the pipe whose config `shape` was handed first.
#[cfg(feature = "link-tcp")]
pub(crate) unsafe fn open_over_shaped(
    key: u8,
    transport: *mut zext_owned_transport_t,
    shape: Shape,
) -> z_owned_session_t {
    let mut cfg = config_over(key, transport);
    shape(&mut cfg);
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK,
        "a session opens over the pipe"
    );
    session
}

/// What `z_open` answers a session of `side` over a pipe of its own whose config was handed
/// `shape` first, the session closed where it opened and the pipe let go: an open a test reads the
/// answer of and does not use.
#[cfg(feature = "link-tcp")]
pub(crate) unsafe fn open_answer(side: Side, shape: Shape) -> ZResult {
    let (pipe, teller) = Pipe::start();
    let transport = make_transport(&pipe, side);
    let key = match side {
        Side::Listening => Z_CONFIG_LISTEN_KEY,
        Side::Dialling => Z_CONFIG_CONNECT_KEY,
    };
    let mut cfg = config_over(key, transport);
    shape(&mut cfg);
    let mut session: z_owned_session_t = std::mem::zeroed();
    let answer = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    if answer == Z_OK {
        close(session);
    }
    pipe.stop(teller);
    drop_transport(&pipe, side);
    answer
}

pub(crate) unsafe fn close(mut session: z_owned_session_t) {
    let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null());
    z_session_drop(z_session_move(&mut session));
}

/// The closure of a subscriber that counts what it hears.
pub(crate) unsafe fn sample_closure(counts: &Arc<Counts>) -> z_owned_closure_sample_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(on_sample),
            Some(counted_drop),
            context(counts)
        ),
        Z_OK
    );
    closure
}

/// The closure of a queryable that answers `ANSWER`.
pub(crate) unsafe fn query_closure(counts: &Arc<Counts>) -> z_owned_closure_query_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(on_query),
            Some(counted_drop),
            context(counts)
        ),
        Z_OK
    );
    closure
}

/// The closure of a get that counts its replies and its end.
pub(crate) unsafe fn reply_closure(counts: &Arc<Counts>) -> z_owned_closure_reply_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(get_over),
            context(counts)
        ),
        Z_OK
    );
    closure
}

pub(crate) unsafe fn declare_subscriber(
    session: &z_owned_session_t,
    key: &CStr,
    closure: &mut z_owned_closure_sample_t,
    subscriber: &mut z_owned_subscriber_t,
) -> ZResult {
    let ke = view(key);
    z_declare_subscriber(
        z_session_loan(session),
        subscriber,
        z_view_keyexpr_loan(&ke),
        z_closure_sample_move(closure),
        std::ptr::null(),
    )
}

pub(crate) unsafe fn declare_queryable(
    session: &z_owned_session_t,
    key: &CStr,
    closure: &mut z_owned_closure_query_t,
    queryable: &mut z_owned_queryable_t,
) -> ZResult {
    let ke = view(key);
    let mut opts: z_queryable_options_t = std::mem::zeroed();
    z_queryable_options_default(&mut opts);
    z_declare_queryable(
        z_session_loan(session),
        queryable,
        z_view_keyexpr_loan(&ke),
        z_closure_query_move(closure),
        &opts,
    )
}

pub(crate) unsafe fn put(session: &z_owned_session_t, payload: &mut z_owned_bytes_t) -> ZResult {
    let ke = view(DATA_KEY);
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(payload),
        std::ptr::null(),
    )
}

/// pico's `Z_CONGESTION_CONTROL_BLOCK`: a publication that waits for room on its link rather
/// than being dropped. Pico's default, DROP, makes no promise that the sample reaches anyone: the
/// session drops it when it finds its transmit lock held by another send (answering
/// `Z_ERR_TRANSPORT_TX_FAILED`) or when its link has no room within `wait_before_drop`
/// (answering `Z_OK`), which a loaded host makes likelier and a quiet one rare.
pub(crate) const CONGESTION_BLOCK: z_congestion_control_t = 1;

/// Put `payload` on `DATA_KEY` from `session` as a publication the session is bound to deliver
/// (`CONGESTION_BLOCK`): the put a caller that waits to see it heard makes, since a dropped one
/// would read the host's load as a lost sample.
pub(crate) unsafe fn put_delivered(
    session: &z_owned_session_t,
    payload: &mut z_owned_bytes_t,
) -> ZResult {
    let ke = view(DATA_KEY);
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = CONGESTION_BLOCK;
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(payload),
        &options,
    )
}

/// The bytes a put carries. Synthetic.
pub(crate) const PAYLOAD: [u8; 64] = [0x5A; 64];

pub(crate) unsafe fn payload() -> z_owned_bytes_t {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut bytes, PAYLOAD.as_ptr(), PAYLOAD.len()),
        Z_OK
    );
    bytes
}

pub(crate) unsafe fn get(
    session: &z_owned_session_t,
    closure: &mut z_owned_closure_reply_t,
    timeout_ms: u64,
) -> ZResult {
    let ke = view(ASK_KEY);
    let mut opts: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut opts);
    opts.timeout_ms = timeout_ms;
    z_get(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        std::ptr::null(),
        z_closure_reply_move(closure),
        &mut opts,
    )
}

/// Wait until `done`, at most `within`; whether it came.
pub(crate) fn wait_for(within: Duration, done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + within;
    while !done() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

/// Have `put` put until `counts` heard one more, which is `what`: a put every `apart` looks of the
/// wait, which pauses between two, so a put in flight is not followed at once by another a round
/// would hear later.
pub(crate) fn put_until_heard(
    what: impl std::fmt::Display,
    counts: &Counts,
    apart: usize,
    mut put: impl FnMut(),
) {
    let heard = counts.heard.load(Ordering::SeqCst);
    let mut looks = 0usize;
    until(what, || {
        if counts.heard.load(Ordering::SeqCst) > heard {
            return true;
        }
        if looks.is_multiple_of(apart) {
            put();
        }
        looks += 1;
        false
    });
}

/// The listening session, which hears `DATA_KEY` and answers `ASK_KEY`, and the dialling one,
/// over one pipe, both open; or the listening one alone, for the run that opens the dialler.
pub(crate) struct Pair {
    pub(crate) pipe: Arc<Pipe>,
    pub(crate) teller: JoinHandle<()>,
    pub(crate) dialling_transport: *mut zext_owned_transport_t,
    pub(crate) counts: Arc<Counts>,
    pub(crate) listener: z_owned_session_t,
    pub(crate) subscriber: z_owned_subscriber_t,
    pub(crate) queryable: z_owned_queryable_t,
    pub(crate) dialler: Option<z_owned_session_t>,
}

impl Pair {
    /// The listening session and its entities, and the dialling session when `dial`: its
    /// route to the listener made (a put heard) and a get answered, so what a later call does is
    /// the call's own work and not the first exchange of a route.
    #[cfg(feature = "link-tcp")]
    pub(crate) unsafe fn open(dial: bool) -> Self {
        Self::open_shaped(dial, unshaped)
    }

    /// As `open`, each session's config handed `shape` before it opens.
    #[cfg(feature = "link-tcp")]
    pub(crate) unsafe fn open_shaped(dial: bool, shape: Shape) -> Self {
        Self::open_prepared(dial, shape, |_| {})
    }

    /// The listening session alone, its config handed `shape`, over a pipe that refuses its
    /// listen (`Pipe::refuse_listens`) from before it opens.
    #[cfg(feature = "link-tcp")]
    pub(crate) unsafe fn open_refusing_listens(shape: Shape) -> Self {
        Self::open_prepared(false, shape, |pipe| pipe.refuse_listens(true))
    }

    /// As `open_shaped`, the pipe handed `prepare` before either session opens.
    #[cfg(feature = "link-tcp")]
    unsafe fn open_prepared(dial: bool, shape: Shape, prepare: impl FnOnce(&Pipe)) -> Self {
        let (pipe, teller) = Pipe::start();
        prepare(&pipe);
        let counts = Arc::new(Counts::default());
        let listening_transport = make_transport(&pipe, Side::Listening);
        let dialling_transport = make_transport(&pipe, Side::Dialling);
        // A line before and after each call that may wait, so a run that stops names it.
        eprintln!("pair: listener opening");
        let listener = open_over_shaped(Z_CONFIG_LISTEN_KEY, listening_transport, shape);
        eprintln!("pair: listener opened");
        let mut closure = sample_closure(&counts);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            declare_subscriber(&listener, DATA_KEY, &mut closure, &mut subscriber),
            Z_OK
        );
        let mut closure = query_closure(&counts);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            declare_queryable(&listener, ASK_KEY, &mut closure, &mut queryable),
            Z_OK
        );
        let mut pair = Self {
            pipe,
            teller,
            dialling_transport,
            counts,
            listener,
            subscriber,
            queryable,
            dialler: None,
        };
        if dial {
            eprintln!("pair: dialler opening");
            let dialler = open_over_shaped(Z_CONFIG_CONNECT_KEY, dialling_transport, shape);
            eprintln!("pair: dialler opened");
            pair.dialler = Some(dialler);
            pair.converge();
            eprintln!("pair: converged");
        }
        pair
    }

    pub(crate) fn dialler(&self) -> &z_owned_session_t {
        self.dialler.as_ref().expect("the dialling session is open")
    }

    /// The listening session, which holds the subscriber and the queryable the dialler reaches.
    pub(crate) fn listener(&self) -> &z_owned_session_t {
        &self.listener
    }

    /// Put from the dialler until the listener hears one, then ask until a get is answered.
    pub(crate) unsafe fn converge(&self) {
        put_until_heard("a put to cross the pipe", &self.counts, 10, || {
            let mut bytes = payload();
            let _ = put(self.dialler(), &mut bytes);
        });
        eprintln!("pair: a put heard");
        loop {
            let replies = self.counts.replies.load(Ordering::SeqCst);
            let over = self.counts.gets_over.load(Ordering::SeqCst);
            let mut closure = reply_closure(&self.counts);
            assert_eq!(
                get(self.dialler(), &mut closure, GET_TIMEOUT_MS),
                Z_OK,
                "a get is taken"
            );
            until("a get to end", || {
                self.counts.gets_over.load(Ordering::SeqCst) > over
            });
            if self.counts.replies.load(Ordering::SeqCst) > replies {
                return;
            }
        }
    }

    /// Close both sessions, let both transports go and wait for the library to drop every closure
    /// and both transports. Whether each came within the bound.
    pub(crate) unsafe fn close(self) -> (bool, bool) {
        let Self {
            pipe,
            teller,
            dialling_transport: _,
            counts,
            listener,
            mut subscriber,
            mut queryable,
            dialler,
        } = self;
        if let Some(dialler) = dialler {
            close(dialler);
        }
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        z_undeclare_queryable(z_queryable_move(&mut queryable));
        close(listener);
        pipe.stop(teller);
        drop_transport(&pipe, Side::Dialling);
        drop_transport(&pipe, Side::Listening);
        let dropped = wait_for(WAIT_BOUND, || pipe.drops.load(Ordering::SeqCst) == 2);
        let balanced = wait_for(WAIT_BOUND, || counts.balanced());
        (balanced, dropped)
    }
}

// ---------------------------------------------------------------------------------------------
// Two sessions joined to one group over the program's transport.

/// The group both members join, a UDP group on an interface, which the program carries.
pub(crate) const GROUP: &CStr = c"udp/239.7.7.7:7447#iface=lan7";

/// A second group, which a member joins by a group row of its config (`session-groups`) rather
/// than by its listen key. Synthetic.
pub(crate) const ROW_GROUP: &CStr = c"udp/239.7.7.8:7448#iface=lan7";

/// The groups the program carries, by their place in it.
const GROUPS: [&CStr; 2] = [GROUP, ROW_GROUP];

/// The member that puts; the other one hears.
const SENDER: usize = 0;

/// Where each member's datagrams come from, as the other member hears them. Synthetic.
const MEMBER_SOURCES: [&CStr; 2] = [c"udp/192.0.2.10:7447", c"udp/192.0.2.11:7447"];

/// The group as the program carries it: each member's transport and its link to each group.
#[derive(Default)]
pub(crate) struct Group {
    /// Each member's owned transport, by member.
    transports: ProgramTransports,
    /// Each member's link to each group of `GROUPS`, 0 while it has none.
    links: [[AtomicU64; 2]; 2],
    /// The datagrams carried on each group of `GROUPS`.
    carried: [AtomicUsize; 2],
    /// Whether the sending member's socket has no room, so that each datagram it is offered is
    /// refused as one that would block.
    full: AtomicBool,
    /// The datagrams the full socket refused.
    refused: AtomicUsize,
    /// Those of them that carried a put's payload (`PAYLOAD`).
    refused_puts: AtomicUsize,
}

struct MemberCtx {
    group: Arc<Group>,
    member: usize,
    /// Where the member's transport lies, given back with this in the transport's `drop`.
    _place: ProgramStorage,
}

unsafe fn member_ctx<'a>(context: *mut c_void) -> &'a MemberCtx {
    &*(context as *const MemberCtx)
}

unsafe extern "C" fn group_open(
    context: *mut c_void,
    link: zext_link_t,
    kind: zext_link_kind_t,
    locator: *const c_char,
) -> zext_link_result_t {
    let ctx = member_ctx(context);
    let locator = CStr::from_ptr(locator);
    let Some(place) = GROUPS.iter().position(|group| *group == locator) else {
        return ZEXT_LINK_CLOSED;
    };
    if kind != ZEXT_LINK_GROUP {
        return ZEXT_LINK_CLOSED;
    }
    ctx.group.links[ctx.member][place].store(link, Ordering::SeqCst);
    ZEXT_LINK_OK
}

/// Whether a datagram carries a put's payload: a run of its bytes no frame of the session's own
/// holds.
fn carries_payload(datagram: &[u8]) -> bool {
    const RUN: usize = 16;
    datagram
        .windows(RUN)
        .any(|run| run.iter().all(|byte| *byte == PAYLOAD[0]))
}

/// A member's datagram is handed to the other member's link to the same group as one from the
/// sender's address, unless the sender's socket is full, which refuses it as would-block. Best
/// effort, as a datagram on a group is: one the other member cannot take now is lost.
unsafe extern "C" fn group_send(
    context: *mut c_void,
    link: zext_link_t,
    data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    let ctx = member_ctx(context);
    let Some(place) = ctx.group.links[ctx.member]
        .iter()
        .position(|held| link != 0 && held.load(Ordering::SeqCst) == link)
    else {
        return ZEXT_LINK_CLOSED;
    };
    if ctx.member == SENDER && ctx.group.full.load(Ordering::SeqCst) {
        ctx.group.refused.fetch_add(1, Ordering::SeqCst);
        if carries_payload(std::slice::from_raw_parts(data, len)) {
            ctx.group.refused_puts.fetch_add(1, Ordering::SeqCst);
        }
        *written = 0;
        return ZEXT_LINK_WOULD_BLOCK;
    }
    let other = 1 - ctx.member;
    let peer = ctx.group.links[other][place].load(Ordering::SeqCst);
    if peer != 0 {
        let meta = zext_datagram_meta_t {
            struct_size: core::mem::size_of::<zext_datagram_meta_t>(),
            source: MEMBER_SOURCES[ctx.member].as_ptr(),
            destination: core::ptr::null(),
            iface: core::ptr::null(),
        };
        let _ = ctx.group.transports.call(other, |transport| {
            zext_transport_received(transport, peer, data, len, &meta)
        });
    }
    ctx.group.carried[place].fetch_add(1, Ordering::SeqCst);
    *written = len;
    ZEXT_LINK_OK
}

unsafe extern "C" fn group_close(context: *mut c_void, link: zext_link_t) {
    let ctx = member_ctx(context);
    for held in &ctx.group.links[ctx.member] {
        let _ = held.compare_exchange(link, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}

unsafe extern "C" fn group_drained(_context: *mut c_void, _link: zext_link_t) {}

unsafe extern "C" fn group_drop(context: *mut c_void) {
    drop(Box::from_raw(context as *mut MemberCtx));
}

/// A member's transport over the group, owned at a stable address.
fn make_member_transport(group: &Arc<Group>, member: usize) -> *mut zext_owned_transport_t {
    let place = ProgramStorage::of(zext_transport_storage_size);
    let storage = (place.at(), place.bytes());
    let context = Box::into_raw(Box::new(MemberCtx {
        group: Arc::clone(group),
        member,
        _place: place,
    })) as *mut c_void;
    let calls = zext_transport_t {
        struct_size: core::mem::size_of::<zext_transport_t>(),
        context,
        open: Some(group_open),
        send: Some(group_send),
        close: Some(group_close),
        drained: Some(group_drained),
        drop: Some(group_drop),
        datagram_facts: 0,
        reserved: [0; core::mem::size_of::<usize>() - 4],
    };
    group.transports.make(member, &calls, storage)
}

/// How a member joins: the group its listen key names, if any, and what its config is given
/// besides.
pub(crate) struct Joining {
    pub(crate) listen: Option<&'static CStr>,
    pub(crate) shape: Shape,
}

/// A member that joins `GROUP` by its listen key and is given nothing else.
pub(crate) const BY_LISTEN_KEY: Joining = Joining {
    listen: Some(GROUP),
    shape: unshaped,
};

/// A peer session over `transport`, joined as `joining` says.
unsafe fn open_member(
    transport: *mut zext_owned_transport_t,
    joining: &Joining,
) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_MODE_KEY,
            c"peer".as_ptr()
        ),
        Z_OK
    );
    if let Some(listen) = joining.listen {
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                listen.as_ptr()
            ),
            Z_OK
        );
    }
    assert_eq!(
        zext_config_set_transport(z_config_loan_mut(&mut cfg), zext_transport_loan(transport)),
        Z_OK
    );
    (joining.shape)(&mut cfg);
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK,
        "a member joins the group over the program's transport"
    );
    session
}

/// Two members of one group: the sender puts, and the receiver's subscriber counts what it hears.
pub(crate) struct GroupPair {
    group: Arc<Group>,
    pub(crate) counts: Arc<Counts>,
    sender: Option<z_owned_session_t>,
    receiver: Option<z_owned_session_t>,
    subscriber: z_owned_subscriber_t,
}

impl GroupPair {
    /// Both members joined to `GROUP` by their listen keys and the receiver's subscriber
    /// declared, opened until a put of the sender's is heard: the receiver has admitted the sender
    /// by its JOIN.
    pub(crate) unsafe fn open() -> Self {
        Self::open_joining(&BY_LISTEN_KEY, &BY_LISTEN_KEY)
    }

    /// As `open`, the receiver joined as `receiving` says and the sender as `sending` says.
    pub(crate) unsafe fn open_joining(receiving: &Joining, sending: &Joining) -> Self {
        let group = Arc::new(Group::default());
        let counts = Arc::new(Counts::default());
        let receiver = open_member(make_member_transport(&group, 1 - SENDER), receiving);
        let mut closure = sample_closure(&counts);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            declare_subscriber(&receiver, DATA_KEY, &mut closure, &mut subscriber),
            Z_OK
        );
        let sender = open_member(make_member_transport(&group, SENDER), sending);
        let pair = Self {
            group,
            counts,
            sender: Some(sender),
            receiver: Some(receiver),
            subscriber,
        };
        put_until_heard("a put to cross the group", &pair.counts, 10, || {
            let mut bytes = payload();
            let _ = put(pair.sender(), &mut bytes);
        });
        pair
    }

    pub(crate) fn sender(&self) -> &z_owned_session_t {
        self.sender.as_ref().expect("the sending member is joined")
    }

    pub(crate) fn receiver(&self) -> &z_owned_session_t {
        self.receiver
            .as_ref()
            .expect("the receiving member is joined")
    }

    /// The datagrams carried on `ROW_GROUP`.
    pub(crate) fn carried_on_row(&self) -> usize {
        self.group.carried[1].load(Ordering::SeqCst)
    }

    /// Fill the sender's socket: every datagram it is offered is refused as would-block.
    pub(crate) fn fill_senders_socket(&self) {
        self.group.full.store(true, Ordering::SeqCst);
    }

    /// The datagrams the sender's full socket refused, and those of them that carried a put's
    /// payload.
    pub(crate) fn refused(&self) -> (usize, usize) {
        (
            self.group.refused.load(Ordering::SeqCst),
            self.group.refused_puts.load(Ordering::SeqCst),
        )
    }

    /// Give the sender's socket room again and say so on each of its group links, as a program's
    /// stack says a socket is writable.
    pub(crate) unsafe fn free_senders_socket(&self) {
        self.group.full.store(false, Ordering::SeqCst);
        for held in &self.group.links[SENDER] {
            let link = held.load(Ordering::SeqCst);
            if link != 0 {
                let _ = self.group.transports.call(SENDER, |transport| {
                    zext_transport_event(transport, link, ZEXT_LINK_EVENT_WRITABLE)
                });
            }
        }
    }
}

impl Drop for GroupPair {
    fn drop(&mut self) {
        unsafe {
            let _ = z_undeclare_subscriber(z_subscriber_move(&mut self.subscriber));
            for session in [self.sender.take(), self.receiver.take()]
                .into_iter()
                .flatten()
            {
                close(session);
            }
            for member in 0..2 {
                self.group.transports.drop_transport(member);
            }
        }
    }
}
