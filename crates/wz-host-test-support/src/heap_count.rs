// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the rounds of an operation allocate, read by a test over an allocator that counts.
//!
//! A test executable names [`CountedHeap`] its `#[global_allocator]`; each family of operations is
//! then read in windows of rounds after a warm-up, one line a family:
//!
//! ```text
//! no-heap: <family> allocs=<n> bytes=<b> rounds=<r> windows=<k> max_allocs=<m> grown=<g>
//! ```
//!
//! `allocs` and `bytes` are those of the window that allocated least, `max_allocs` the window that
//! allocated most, and `grown` the blocks the family's whole run took and did not give back. A round
//! that allocates does so in each window, and what a session grows once does not, so the least window
//! is the family's figure.
//!
//! With `WZ_NO_HEAP_SITES` set, one more window says where each allocation is made
//! (`no-heap-site:`).
//!
//! The same allocator refuses a thread one allocation it asks for ([`refused_at`]), so a test of an
//! operation met by a full heap needs no executable of its own.

use std::alloc::{GlobalAlloc, Layout, System};
use std::backtrace::Backtrace;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::LocalKey;

const WARM_UP: usize = 20;
const ROUNDS: usize = 100;
const WINDOWS: usize = 5;
/// The rounds of the window that records where the allocations are made.
const SITE_ROUNDS: usize = 20;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicI64 = AtomicI64::new(0);
static SITING: AtomicBool = AtomicBool::new(false);
static SITES: Mutex<Vec<Backtrace>> = Mutex::new(Vec::new());

thread_local! {
    static OWN_ALLOCS: Cell<u64> = const { Cell::new(0) };
    static OWN_BYTES: Cell<u64> = const { Cell::new(0) };
    static OWN_LIVE: Cell<i64> = const { Cell::new(0) };
    static OWN_SITING: Cell<bool> = const { Cell::new(false) };
    /// Whether what this thread takes is no family's ([`uncounted`]).
    static APART: Cell<bool> = const { Cell::new(false) };
    /// Whether this thread records a site, whose own blocks are none of the program's.
    static RECORDING: Cell<bool> = const { Cell::new(false) };
    /// The allocations this thread is still given before one is refused, while it asks for that.
    static GIVEN_BEFORE_ONE_REFUSED: Cell<Option<usize>> = const { Cell::new(None) };
}

/// The system's allocator, counting what the process and each of its threads take, and refusing the
/// one allocation a thread asks to be refused.
pub struct CountedHeap;

/// `run`'s answer, the one allocation the calling thread asks for after `given` others refused and
/// every other given, and whether `run` asked for that many: a caller that counts `given` up from 0
/// until it was not reached has met each allocation of `run` refused alone.
pub fn refused_at<T>(given: usize, run: impl FnOnce() -> T) -> (T, bool) {
    GIVEN_BEFORE_ONE_REFUSED.set(Some(given));
    let out = run();
    let reached = GIVEN_BEFORE_ONE_REFUSED.take().is_none();
    (out, reached)
}

/// Whether the allocation this thread asks for is the one refused.
fn refused() -> bool {
    let turn = |left: &Cell<Option<usize>>| {
        let given = left.get();
        left.set(given.and_then(|given| given.checked_sub(1)));
        given == Some(0)
    };
    GIVEN_BEFORE_ONE_REFUSED.try_with(turn).unwrap_or(false)
}

/// Whether `flag` is up on this thread; down once the thread's own state is gone.
fn up(flag: &'static LocalKey<Cell<bool>>) -> bool {
    flag.try_with(Cell::get).unwrap_or(false)
}

fn took(ptr: *mut u8, bytes: usize) {
    if ptr.is_null() || up(&RECORDING) {
        return;
    }
    LIVE.fetch_add(1, SeqCst);
    let _ = OWN_LIVE.try_with(|live| live.set(live.get() + 1));
    if up(&APART) {
        return;
    }
    ALLOCS.fetch_add(1, SeqCst);
    BYTES.fetch_add(bytes as u64, SeqCst);
    let _ = OWN_ALLOCS.try_with(|allocs| allocs.set(allocs.get() + 1));
    let _ = OWN_BYTES.try_with(|taken| taken.set(taken.get() + bytes as u64));
    if SITING.load(SeqCst) || up(&OWN_SITING) {
        RECORDING.with(|on| on.set(true));
        sites().push(Backtrace::force_capture());
        RECORDING.with(|on| on.set(false));
    }
}

fn gave() {
    if !up(&RECORDING) {
        LIVE.fetch_sub(1, SeqCst);
        let _ = OWN_LIVE.try_with(|live| live.set(live.get() - 1));
    }
}

fn sites() -> MutexGuard<'static, Vec<Backtrace>> {
    SITES.lock().unwrap_or_else(PoisonError::into_inner)
}

// SAFETY: every call is forwarded to the system's allocator unchanged, or refused (null), which
// hands out no memory and leaves a block that was to grow as it was; counting takes no block, and
// recording a site takes its own from under a flag that keeps it from counting them.
unsafe impl GlobalAlloc for CountedHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refused() {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's contract, handed on.
        let ptr = unsafe { System.alloc(layout) };
        took(ptr, layout.size());
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if refused() {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's contract, handed on.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        took(ptr, layout.size());
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        gave();
        // SAFETY: the caller's contract, handed on.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if refused() {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's contract, handed on.
        let moved = unsafe { System.realloc(ptr, layout, size) };
        if !moved.is_null() {
            gave();
            took(moved, size);
        }
        moved
    }
}

/// Run `run`, whose allocations are no family's: a world's own beside its sessions, or what a
/// program makes before it hands it to the family read.
pub fn uncounted<T>(run: impl FnOnce() -> T) -> T {
    let before = APART.with(|on| on.replace(true));
    let out = run();
    APART.with(|on| on.set(before));
    out
}

/// Whose allocations a reading counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The thread that reads: the whole of a run one thread steps, whatever the tests beside it take.
    ThisThread,
    /// Every thread's of the process: a run whose sessions have threads of their own, which has to be
    /// the one test that runs.
    Process,
}

impl Whose {
    /// The allocations made so far, their bytes, and the blocks held.
    fn now(self) -> (u64, u64, i64) {
        match self {
            Self::ThisThread => (OWN_ALLOCS.get(), OWN_BYTES.get(), OWN_LIVE.get()),
            Self::Process => (ALLOCS.load(SeqCst), BYTES.load(SeqCst), LIVE.load(SeqCst)),
        }
    }

    fn site(self, on: bool) {
        match self {
            Self::ThisThread => OWN_SITING.set(on),
            Self::Process => SITING.store(on, SeqCst),
        }
    }
}

/// The families of a run: those held to allocate nothing, and those only read.
pub struct Families {
    whose: Whose,
    wide: bool,
    rose: Vec<String>,
}

impl Families {
    /// Read every family where `wide`, else the ones held at none alone.
    pub fn new(whose: Whose, wide: bool) -> Self {
        Self {
            whose,
            wide,
            rose: Vec::new(),
        }
    }

    /// Whether the families that allocate are read too.
    pub fn wide(&self) -> bool {
        self.wide
    }

    /// Read `round` as the family `name`, which allocates.
    pub fn count(&mut self, name: &str, round: impl FnMut()) {
        if self.wide {
            self.read(name, round);
        }
    }

    /// Read `round` as the family `name`, whose rounds allocate nothing: one that does fails
    /// [`Self::end`].
    pub fn held(&mut self, name: &str, round: impl FnMut()) {
        let allocs = self.read(name, round);
        if allocs > 0 {
            self.rose
                .push(format!("{name}: {allocs} in {ROUNDS} rounds"));
        }
    }

    /// Fails the test for each family held at none that allocated.
    #[track_caller]
    pub fn end(self) {
        assert!(self.rose.is_empty(), "allocated: {:?}", self.rose);
    }

    /// The allocations of the window of `round` that made least.
    fn read(&self, name: &str, mut round: impl FnMut()) -> u64 {
        eprintln!("family {name}");
        let (_, _, live) = self.whose.now();
        (0..WARM_UP).for_each(|_| round());
        let mut windows = [(0, 0); WINDOWS];
        for window in &mut windows {
            let (allocs, bytes, _) = self.whose.now();
            (0..ROUNDS).for_each(|_| round());
            let (after, taken, _) = self.whose.now();
            *window = (after - allocs, taken - bytes);
        }
        let grown = self.whose.now().2 - live;
        let (allocs, bytes) = windows.iter().min().copied().unwrap_or_default();
        let most = windows.iter().map(|window| window.0).max().unwrap_or(0);
        println!(
            "no-heap: {name} allocs={allocs} bytes={bytes} rounds={ROUNDS} windows={WINDOWS} \
             max_allocs={most} grown={grown}"
        );
        if std::env::var_os("WZ_NO_HEAP_SITES").is_some() {
            self.whose.site(true);
            (0..SITE_ROUNDS).for_each(|_| round());
            self.whose.site(false);
            print_sites(name, std::mem::take(&mut *sites()));
        }
        allocs
    }
}

fn print_sites(family: &str, stacks: Vec<Backtrace>) {
    let mut by_site: BTreeMap<String, usize> = BTreeMap::new();
    for stack in stacks {
        *by_site.entry(site_of(&stack.to_string())).or_insert(0) += 1;
    }
    let mut rows: Vec<_> = by_site.into_iter().collect();
    rows.sort_by_key(|(_, blocks)| std::cmp::Reverse(*blocks));
    for (site, blocks) in rows {
        println!("no-heap-site: {family} taken={blocks} {site}");
    }
}

/// The innermost frame of a wz crate of the stack `text` and the outermost door of a C ABI, or the
/// innermost frames past the allocator's where no wz frame is on it.
fn site_of(text: &str) -> String {
    let frames: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim().split_once(": "))
        .filter(|(index, _)| !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()))
        .map(|(_, symbol)| symbol.trim_start_matches('<'))
        .filter(|symbol| !symbol.starts_with("wz_host_test_support::"))
        .collect();
    let inner = frames.iter().find(|frame| frame.starts_with("wz_"));
    let door = frames.iter().rfind(|frame| frame.starts_with("wz_capi_"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[global_allocator]
    static HEAP: CountedHeap = CountedHeap;

    /// A round's blocks are counted in each window, less what it takes apart, and the blocks it keeps
    /// are grown. Turned red by a count that takes in what is made apart, or a `grown` that leaves out
    /// a block kept.
    #[test]
    fn a_family_is_charged_its_own_blocks_alone() {
        let families = Families::new(Whose::ThisThread, true);
        let round = || {
            drop(std::hint::black_box(Box::new(1u8)));
            drop(uncounted(|| std::hint::black_box(Box::new(2u8))));
        };
        assert_eq!(families.read("one of two", round), ROUNDS as u64);
        let before = Whose::ThisThread.now();
        std::mem::forget(std::hint::black_box(Box::new(3u8)));
        let after = Whose::ThisThread.now();
        assert_eq!(
            (after.0 - before.0, after.1 - before.1, after.2 - before.2),
            (1, 1, 1)
        );
    }

    /// A family held at none fails the run where its rounds take a block, and not for one block taken
    /// once. Turned red by a figure read off any window but the least.
    #[test]
    fn a_family_held_at_none_is_judged_by_its_least_window() {
        let mut families = Families::new(Whose::ThisThread, false);
        let mut rounds = 0;
        families.held("grows once", || {
            rounds += 1;
            if rounds == WARM_UP + 1 {
                drop(std::hint::black_box(Box::new(1u8)));
            }
        });
        assert!(families.rose.is_empty(), "{:?}", families.rose);
        families.held("takes one", || drop(std::hint::black_box(Box::new(1u8))));
        assert_eq!(families.rose, ["takes one: 100 in 100 rounds"]);
        families.count("not read", || {
            panic!("a family that allocates, in a run that is not wide")
        });
    }

    /// The one allocation asked for is refused, growth and all, and the ones around it given.
    /// Turned red by a refusal that outlives its turn, or by a block grown past it.
    #[test]
    fn one_allocation_is_refused_and_no_other() {
        let grown = || {
            let mut bytes: Vec<u8> = Vec::new();
            let first = bytes.try_reserve_exact(1).is_ok();
            let more = bytes.try_reserve_exact(64).is_ok();
            (first, more)
        };
        assert_eq!(refused_at(0, grown), ((false, true), true));
        assert_eq!(refused_at(1, grown), ((true, false), true));
        assert_eq!(refused_at(2, grown), ((true, true), false));
        assert_eq!(grown(), (true, true));
    }

    /// A site is its innermost wz frame and its outermost door.
    #[test]
    fn a_site_names_the_frame_that_took_it_and_the_door_called() {
        let stack = "   0: wz_host_test_support::heap_count::took\n             at ./x.rs:1\n   \
                     1: wz_session_core::a::b\n   2: wz_capi_c::bytes::inner\n   \
                     3: wz_capi_c::bytes::z_bytes_clone\n   4: main";
        assert_eq!(
            site_of(stack),
            "wz_session_core::a::b <- wz_capi_c::bytes::z_bytes_clone"
        );
    }
}
