// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A host's lock, condition variable and threads over its own system calls, for a build without
//! `std`.
//!
//! [`RawCondvar`] is one 32-bit word and [`RawLock`] two (its state, and the count a thread that
//! finds it handed over waits on), made in a `const` context and movable while no thread holds or
//! waits on them: what a `static` and a value that moves both need, and what a pthread object,
//! which must not move once it has been used, is not. A thread that has to wait sleeps on a word
//! of the lock's own, through the host's wait on an address (the futex of Linux and
//! Android, the address wait of Apple's systems and of Windows), so a release wakes a thread that
//! waits on that word and no other. Each word also says whether a thread waits on it, so a lock
//! nobody waits for costs one atomic operation to take and one to give back, and no call of the
//! system. A POSIX host with no wait on an address waits on one of a few pthread pairs that the
//! word's address picks.
//!
//! [`spawn_on`] starts a thread of the system, its body moved into a record its owner keeps
//! ([`ThreadRecord`]) and given back by the last of the thread and its handle to let go of it;
//! [`spawn_fn`] lays the record in a block of the heap for a thread whose owner cannot keep it
//! (`alloc`). [`current_thread`] names the calling thread by the number [`Thread::id`] gives the
//! thread a spawn started. [`Parker`] is what one thread waits on
//! until another wakes it, with or without a timeout on [`monotonic_ns`], the host's monotonic
//! clock; a timed wait is on that clock, so a date set on the host moves no deadline.
//!
//! [`Mutex`], [`Condvar`] and [`RwLock`] are the typed forms, in the shape of `std`'s, that every
//! crate of a C ABI's graph holds for a lock it makes while a session is open: making, taking,
//! waiting on and notifying one takes no memory on any host. They are the in-place ones
//! ([`in_place`]) in every build. A lock whose holder panicked is let go by the unwind and handed
//! out again as the holder left it: no lock is poisoned. Poisoning serves a program that runs on
//! past a panic; a wz library is proved to reach none from its doors and aborts on one where it is
//! built to, so reading the panic state at every take and release would only cost the call and
//! link a path into the panic machinery.
//!
//! [`OnceLock`] is a process-wide value made by its first caller at run time, in the shape of
//! `std`'s, filled and read without memory of the heap.
//!
//! [`env_var`] reads the text the process's environment holds for a name, from the host's own copy
//! of it, so a setting stated there means the same to a library without `std` as to one with it.
//!
//! [`pages`] maps a block of the system's fresh pages, zero as handed and resident only once
//! written, for memory whose untouched bytes must read zero without being written.
//!
//! `file` reads a file of the host whole into the heap (`alloc`), and answers a heap with no room
//! for it.
//!
//! A build of one thread (the `one-thread` feature) is a library every call of which comes from
//! one thread at a time and which starts no thread of its own, as zenoh-pico's single-threaded
//! build is. There the host's lock ([`HostLock`], which the typed forms take) is the [`Flag`]: read
//! and written with loads and stores, a take of it while it is held waits on its own thread for
//! good, as a host lock's take on its holder does, and a debug build fails there at once;
//! [`RawCondvar`] over that lock has no other thread to notify it, so a notification does nothing and
//! a timed wait sleeps out its deadline; and [`spawn_fn`] refuses every thread. A place the
//! program's own threads reach beside the library's calls names the lock of threads
//! ([`RawLock`]), which it stays there, as a condition variable over it does.
//!
//! A build for a target with no host (an image's, neither POSIX nor Windows) holds the raw lock's
//! trait ([`RawMutex`]), the flag and the typed lock over a raw lock ([`in_place::Mutex`]) alone,
//! made of `core`: the lock a build of one thread there takes is the same flag a host's build of
//! one thread takes.
//!
//! `std_thread` starts a thread of `std`'s (the `std-thread` feature), of a role and as many as
//! the host gives, for a library with `std` whose thread is not one of the host's own.
//!
//! A build with the model checker (the `model` feature, which a crate's tests turn on) answers
//! every wait on a word, wake, thread, sleep and clock reading of a thread of a model's run from
//! the model, and those of every other thread from the host, and its typed forms are the in-place
//! ones: a test of threads runs under each schedule of its threads up to a bound, on a clock that
//! moves only when every thread sleeps, and a deadlock fails it instead of hanging it.

#![no_std]

#[cfg(test)]
use wz_test_panics as _;

// Nothing here allocates but a record `spawn_fn` lays in a block of the heap and the bytes of a
// file read whole (`alloc`): a lock and a condition variable are a word of their owner's, and a
// thread's body lies in a record of its owner's.

#[cfg(any(test, feature = "model", feature = "std-thread"))]
extern crate std;

#[cfg(all(
    any(unix, windows),
    any(feature = "alloc", feature = "std-thread", test)
))]
extern crate alloc;

// The raw lock's trait and the body of a build of one thread need no host: they are what a build
// with no host compiles, beside the typed lock over them (`in_place::Mutex`).
mod raw;
pub use raw::{ConstRawMutex, Flag, NotedRawMutex, RawMutex, NOTE_BITS};

// The atomics of a protocol the model checker searches: `core`'s, or with the model the same in a
// wrapper whose accesses it judges.
pub mod atomic;

/// The lock the typed forms take by default ([`in_place::Mutex`]) and a condition variable's
/// waits: on a POSIX or Windows host the word the host's waiters sleep on
/// (`RawLock`); in a build of one thread, or a build with no host, which starts no thread and so
/// has no other thread to keep out, the flag ([`Flag`]).
pub type HostLock = host_lock::Body;

/// Whether this is a build of one thread (the `one-thread` feature): every call of the library
/// comes from one thread at a time, so a word of it that only its own calls touch is read and
/// written apart, with no read-modify-write and no fence between threads. A place the program's own
/// threads reach beside those calls keeps both.
pub const ONE_THREAD: bool = cfg!(feature = "one-thread");

// The build picks the host lock's body here, so that its public name is one item in every build and
// `one-thread` swaps what it is rather than whether a caller can name it.
mod host_lock {
    #[cfg(all(any(unix, windows), not(feature = "one-thread")))]
    pub(super) type Body = super::RawLock;
    // With no host (an image) the flag, not the kernel's mutex (`wz_platform`'s `KernelLock`):
    // the default lock is made by value (a face's place, `Mutex::new`), which a kernel's mutex is
    // not, and an image reaches a face's place under one holder at a time, the runtime's one task
    // or, in the threads form, the session's lock (`Confined<UnderCoreLock>`), so the flag marks
    // the borrow and keeps no thread out.
    #[cfg(any(feature = "one-thread", not(any(unix, windows))))]
    pub(super) type Body = super::Flag;
}

#[cfg(any(unix, windows))]
use core::cell::UnsafeCell;
#[cfg(any(unix, windows))]
use core::ffi::c_void;
#[cfg(any(unix, windows))]
use core::marker::PhantomData;
#[cfg(any(unix, windows))]
use core::mem::MaybeUninit;
#[cfg(any(unix, windows))]
use core::ptr::NonNull;
#[cfg(any(unix, windows))]
use core::sync::atomic::Ordering;
#[cfg(any(unix, windows))]
use core::time::Duration;

// Each host's wait and wake on a word are out of line (`#[inline(never)]` in its module): each is a
// call of the system, beside which a call of a function costs nothing, and a lock, a condition
// variable or a parker that inlined it would carry a copy of it at every take, release and wait.
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as host;
#[cfg(any(windows, all(test, unix)))]
mod counter;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as host;
#[cfg(windows)]
pub use windows::image;
#[cfg(windows)]
pub use windows::Alarm;
// The host's calls; in a build with the model checker (`model`), the model's on a thread of a
// model's run and the host's on every other thread.
#[cfg(all(any(unix, windows), not(feature = "model")))]
use host as sys;
#[cfg(all(any(unix, windows), feature = "model"))]
pub mod model;
#[cfg(all(any(unix, windows), feature = "model"))]
use model::hooked as sys;

#[cfg(all(any(unix, windows), feature = "std-thread"))]
pub mod std_thread;

#[cfg(all(any(unix, windows), feature = "count-takes"))]
pub mod takes;

#[cfg(feature = "thread-attributes")]
pub mod attributes;
#[cfg(all(any(unix, windows), feature = "thread-attributes"))]
pub use attributes::spawn_attributed;
#[cfg(all(any(unix, windows), feature = "thread-deadlines"))]
pub use attributes::spawn_attributed_by;

#[cfg(any(unix, windows))]
mod word;
// A thread's record without deadlines.
#[cfg(all(any(unix, windows), not(feature = "thread-deadlines")))]
use word::AtomicBool;
#[cfg(any(unix, windows))]
use word::AtomicU32;

/// A point where the model checker may run another thread of a model's run, before a step another
/// thread can see: each take and release of a lock, a park, an unpark and a notification. Nothing in a build without it.
#[cfg(any(unix, windows))]
#[inline(always)]
fn preempt() {
    #[cfg(feature = "model")]
    model::point();
}

/// The host's wall clock: the seconds and nanoseconds since the Unix epoch, `None` for a clock set
/// before it. `CLOCK_REALTIME` on a POSIX host, the precise system time on Windows. Set by the
/// host's administrator, so it may step; a deadline is on [`monotonic_ns`] instead.
// The two clocks are out of line on every host, the host's read inlined into them: a reader of a
// clock carries a call, not the read with its checks and its scaling (the performance counter's
// two divisions on Windows, which a 32-bit build makes calls of their own).
#[cfg(any(unix, windows))]
#[inline(never)]
pub fn wall_clock() -> Option<(u64, u32)> {
    sys::wall_clock()
}

/// The host's monotonic clock in nanoseconds: `CLOCK_MONOTONIC` on a POSIX host, the performance
/// counter on Windows. It never steps back, and a date set on the host moves it not at all.
#[cfg(any(unix, windows))]
#[inline(never)]
pub fn monotonic_ns() -> u64 {
    sys::monotonic_ns()
}

/// [`Parker`]'s word: no wake is kept and no thread waits.
#[cfg(any(unix, windows))]
const EMPTY: u32 = 0;
/// [`Parker`]'s word: a wake came and no wait has taken it yet.
#[cfg(any(unix, windows))]
const NOTIFIED: u32 = 1;
/// [`Parker`]'s word: its thread waits, so a wake must wake it.
#[cfg(any(unix, windows))]
const PARKED: u32 = u32::MAX;

/// What a thread waits on until another wakes it: one word, made in a `const` context. A wake
/// that comes before the wait is kept, so the wait that follows returns at once, as
/// `std::thread::park` keeps an `unpark`. One thread waits on a parker, the one it is for, as on
/// `std`'s; any thread wakes it.
#[cfg(any(unix, windows))]
pub struct Parker {
    state: AtomicU32,
}

#[cfg(any(unix, windows))]
impl Parker {
    /// A parker no wake has reached.
    pub const fn new() -> Self {
        Self {
            state: AtomicU32::new(EMPTY),
        }
    }

    /// Wait until woken, and take the wake.
    pub fn park(&self) {
        self.park_until(None);
    }

    /// [`Self::park`] for at most `timeout_ns`: whether a wake came (false: the time ran out).
    pub fn park_timeout_ns(&self, timeout_ns: u64) -> bool {
        self.park_until(Some(monotonic_ns().saturating_add(timeout_ns)))
    }

    /// Take a kept wake, or wait for one until the monotonic clock reads `deadline_ns`, if one is
    /// given: whether a wake was taken. The word goes from `NOTIFIED` to `EMPTY` (a kept wake) or
    /// from `EMPTY` to `PARKED` in one step, so a wake either finds the thread marked as waiting
    /// and wakes it, or is kept for it.
    fn park_until(&self, deadline_ns: Option<u64>) -> bool {
        preempt();
        if self.state.fetch_sub(1, Ordering::Acquire) == NOTIFIED {
            return true;
        }
        while self.state.load(Ordering::Relaxed) == PARKED
            && deadline_ns.is_none_or(|deadline| monotonic_ns() < deadline)
        {
            sys::wait(&self.state, PARKED, deadline_ns);
        }
        self.state.swap(EMPTY, Ordering::Acquire) == NOTIFIED
    }

    /// Wake the thread that waits, or the next wait.
    pub fn unpark(&self) {
        preempt();
        if self.state.swap(NOTIFIED, Ordering::Release) == PARKED {
            sys::wake_one(&self.state);
        }
    }
}

#[cfg(any(unix, windows))]
impl Default for Parker {
    fn default() -> Self {
        Self::new()
    }
}

/// [`RawLock`]'s word: no thread holds it and none sleeps on it.
#[cfg(any(unix, windows))]
const UNLOCKED: u32 = 0;
/// [`RawLock`]'s word, its low bit: a thread holds the lock.
#[cfg(any(unix, windows))]
const LOCKED: u32 = 1;
/// [`RawLock`]'s word, its second bit: a release gave the lock to one of the threads asleep on
/// it, and the first of them to wake holds it from then on.
#[cfg(any(unix, windows))]
const HANDED: u32 = 2;
/// [`RawLock`]'s word, its third bit, set only beside [`HANDED`]: a thread counted in the word while
/// the lock was handed sleeps on the lock's `taken` count, so the sleeper's take wakes it there.
#[cfg(any(unix, windows))]
const AWAITED: u32 = 4;
/// Where [`RawLock`]'s word keeps the notes left to its holder ([`NotedRawMutex`]): the bits above
/// [`AWAITED`], set only while the lock is held or handed.
#[cfg(any(unix, windows))]
const NOTE_SHIFT: u32 = 3;
/// [`RawLock`]'s word, the bits of the notes left to its holder.
#[cfg(any(unix, windows))]
const NOTED: u32 = (NOTE_BITS as u32) << NOTE_SHIFT;
/// [`RawLock`]'s word: one thread asleep on it, counted in the bits above [`NOTED`]. A word that
/// counts one is held or handed, never free.
#[cfg(any(unix, windows))]
const SLEEPER: u32 = 1 << (NOTE_SHIFT + NOTE_BITS.count_ones());
/// How many times a lock held with nobody waiting is read again before the thread sleeps: a step
/// under a lock ends sooner than a sleep and a wake, which are two calls of the system and a
/// switch of threads.
#[cfg(any(unix, windows))]
const SPINS: u32 = 100;

/// A lock of one word, not reentrant: a thread that holds it and takes it again waits for itself.
///
/// A thread that finds it held spins a bounded while, as `std`'s futex lock does, then counts
/// itself in the word and sleeps on it. A release that finds no thread counted frees the word; one
/// that finds one hands the lock over instead (`parking_lot`'s fair release): the word stays taken
/// and only a thread that wakes from its sleep may take it. So the releaser, or a thread that comes
/// after the sleepers, cannot take the lock again ahead of them, and no layer over the lock has to
/// keep turns. A take or a release that finds nobody else is one exchange, as in Drepper's
/// "Futexes Are Tricky".
///
/// A thread that finds the lock handed does not take it: it counts itself in as any other, marks the
/// word awaited and sleeps on `taken`, which the sleeper's take of a marked word moves and wakes, and
/// is a sleeper as the others from then on. So the holder's release hands the lock on, and a thread
/// that lets go and takes again, however often, does not pass one that came while the lock was handed.
/// Asleep on `state` instead, it would sleep on a handed value, which comes back once the hand-over is
/// taken and the lock handed again, after a release whose one wake found it not yet asleep, and then no
/// release is left to wake it. Which of the threads counted is given the lock is the system's to say:
/// the one it wakes, or one not asleep yet; and one that came while it was handed, once its deadline
/// comes before that take: no thread holds a lock handed, so none waits past its deadline for a thread
/// the host does not run.
///
/// A thread that finds the lock held or handed may leave its holder a note in the same word
/// ([`NotedRawMutex::leave`]): the release's exchange from held to free fails on it, and the
/// holder takes the note out instead and makes it; a sleeper that takes a handed word takes the
/// notes left to it with it.
#[cfg(any(unix, windows))]
pub struct RawLock {
    state: AtomicU32,
    /// How many handed words a sleeper took while a thread awaited the take, wrapping: the value a
    /// thread that finds the lock handed sleeps on, so the take it waits for always changes it.
    taken: AtomicU32,
}

#[cfg(any(unix, windows))]
impl RawLock {
    /// A lock no thread holds.
    pub const fn new() -> Self {
        Self {
            state: AtomicU32::new(UNLOCKED),
            taken: AtomicU32::new(0),
        }
    }

    /// Wait until the lock is the calling thread's: one body, a call at each take, as a take of the
    /// host's mutex is a call; the wait of a held one is out of line beyond it.
    #[inline(never)]
    pub fn lock(&self) {
        preempt();
        if !self.take_free() {
            let notes = self.lock_contended(None);
            self.keep_notes(notes.unwrap_or(0));
        }
    }

    /// Put `notes`, taken out of a handed word by a take that answers none, back in the word the
    /// calling thread holds now: the hold is handed them as it lets go
    /// ([`NotedRawMutex::unlock_noted`]).
    #[inline]
    fn keep_notes(&self, notes: u8) {
        if notes != 0 {
            let _held = self.leave_held(notes);
        }
    }

    /// [`Self::lock`] for no longer than `wait_ns`: whether the lock was taken. A thread that waits
    /// is in the lock's line as one that takes it does, so a release that comes within the wait
    /// hands it the lock however soon the holder takes it again; one whose time runs out counts
    /// itself out and is handed nothing. As POSIX's `pthread_mutex_timedlock`.
    ///
    /// A lock handed to a thread the host has not run yet is held by nobody: one that came while it was
    /// handed takes it once its own time runs out, and the thread it was handed to keeps its place in
    /// the line.
    #[inline(never)]
    pub fn try_lock_for(&self, wait_ns: u64) -> bool {
        let notes = self.try_lock_noted_for(wait_ns);
        self.keep_notes(notes.unwrap_or(0));
        notes.is_some()
    }

    /// [`Self::lock`], answering the notes left to the hold the take was handed
    /// ([`NotedRawMutex::lock_noted`]): none for a take of a free word. Inline where `lock` is a
    /// call: its takers are the few bodies that hold a face's place, each a call of its own, so
    /// the take is that body's exchange, and the wait is out of line beyond it.
    #[inline(always)]
    pub fn lock_noted(&self) -> u8 {
        preempt();
        if self.take_free() {
            0
        } else {
            self.lock_contended(None).unwrap_or(0)
        }
    }

    /// [`Self::try_lock_for`], answering the notes left to the hold the take was handed
    /// ([`NotedRawMutex::try_lock_noted_for`]): `None` once the time ran out.
    #[inline(always)]
    pub fn try_lock_noted_for(&self, wait_ns: u64) -> Option<u8> {
        preempt();
        if self.take_free() {
            Some(0)
        } else {
            self.lock_contended(Some(monotonic_ns().saturating_add(wait_ns)))
        }
    }

    /// The lock was held when it was tried: spin a little while its holder has it and nobody
    /// sleeps on it, then take it if it came free, or count this thread in the word and sleep until
    /// a release hands it the lock; one counted in a word handed already is not whom that release
    /// gave the lock, and sleeps on `taken` first, until that one took it or its own deadline came, when
    /// it takes the word handed still. Out of line, so a take inlines its exchange alone. The notes left
    /// to a handed word are answered, taken out with it. A take with a deadline (on [`monotonic_ns`])
    /// that comes while a thread holds the lock counts itself out of the word and answers `None`; one
    /// with none always takes the lock.
    #[cold]
    #[inline(never)]
    fn lock_contended(&self, deadline_ns: Option<u64>) -> Option<u8> {
        let passed = || deadline_ns.is_some_and(|at| monotonic_ns() >= at);
        let mut state = self.spin();
        // Take a free word, or count this thread in a taken one: a count above zero always finds the
        // lock had by someone, whose release hands it over.
        loop {
            let handed = state & HANDED != 0;
            if handed && passed() {
                return None;
            }
            let next = match state {
                UNLOCKED => LOCKED,
                _ if handed => (state | AWAITED) + SLEEPER,
                _ => state + SLEEPER,
            };
            let taken = self.taken.load(Ordering::Relaxed);
            // Release: read by the take's acquire, it puts the read of `taken` above before the take
            // moves it, so the wait below either sees the move or is woken by it.
            match self.mark(state, next, Ordering::AcqRel) {
                Ok(_) if state == UNLOCKED => return Some(0),
                Ok(_) if handed => {
                    // Until that take, or this one's deadline: a word handed still is taken below
                    // then, by this thread, which it counts as it does the one it was handed to.
                    loop {
                        sys::wait(&self.taken, taken, deadline_ns);
                        if self.taken.load(Ordering::Relaxed) != taken || passed() {
                            break;
                        }
                    }
                    state = self.state.load(Ordering::Relaxed);
                    break;
                }
                Ok(_) => {
                    state = next;
                    break;
                }
                Err(now) => state = now,
            }
        }
        // Asleep on a held word until a release hands the lock over. Only a thread counted in a handed
        // word takes it, and it counts itself out as it takes it. One whose deadline came counts itself out
        // of a word that is not handed: a release that handed it the lock first fails that exchange, and
        // the lock is taken after all.
        loop {
            match self.take_handed(state) {
                Ok(notes) => return Some(notes),
                Err(now) => state = now,
            }
            if passed() {
                match self.state.compare_exchange(
                    state,
                    state - SLEEPER,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return None,
                    Err(now) => {
                        state = now;
                        continue;
                    }
                }
            }
            sys::wait(&self.state, state, deadline_ns);
            state = self.state.load(Ordering::Relaxed);
        }
    }

    /// The exchange by which a thread that waits for the lock marks the word so, or takes it where
    /// it came free. With the model checker a word a run has is marked by no thread outside the
    /// run, whose wait it could not see.
    #[inline(always)]
    fn mark(&self, state: u32, next: u32, order: Ordering) -> Result<u32, u32> {
        #[cfg(feature = "model")]
        {
            self.state.mark_lock(state, next, order)
        }
        #[cfg(not(feature = "model"))]
        {
            self.state
                .compare_exchange(state, next, order, Ordering::Relaxed)
        }
    }

    /// Take a handed word as a sleeper counted in it: clear the hand-over and its mark, count
    /// this thread out and hold the lock, and wake the threads that await the take if the word
    /// was marked. `Ok` is the notes left to the handed word, taken out of it for this holder;
    /// `Err` is the word as last read once it is not handed, which the sleeper sleeps on again.
    fn take_handed(&self, mut state: u32) -> Result<u8, u32> {
        while state & HANDED != 0 {
            match self.state.compare_exchange(
                state,
                (state & !(AWAITED | NOTED)) - HANDED - SLEEPER + LOCKED,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    if state & AWAITED != 0 {
                        self.taken.fetch_add(1, Ordering::Relaxed);
                        sys::wake_all(&self.taken);
                    }
                    return Ok(notes_of(state));
                }
                Err(now) => state = now,
            }
        }
        Err(state)
    }

    /// Read the word while a holder that nobody sleeps on has it, at most [`SPINS`] times: the
    /// word as last read. A word with a sleeper counted is not spun on: its release goes to that
    /// sleeper. A note left to the holder is spun past: the holder makes it and lets go.
    fn spin(&self) -> u32 {
        let mut left = SPINS;
        loop {
            let state = self.state.load(Ordering::Relaxed);
            if state & !NOTED != LOCKED || left == 0 {
                return state;
            }
            core::hint::spin_loop();
            left -= 1;
        }
    }

    /// Take the lock if no thread holds it, without waiting: whether it was taken.
    #[inline]
    pub fn try_lock(&self) -> bool {
        preempt();
        // The exchange of a try that fails is a `Relaxed` load, which may read a hold already let
        // go of.
        #[cfg(feature = "model")]
        if self.state.reads_stale(|state| state != UNLOCKED) {
            return false;
        }
        let taken = self.take_free();
        #[cfg(feature = "model")]
        if !taken {
            self.state.leave_lock();
        }
        taken
    }

    /// Take the lock if its word is free: whether it was.
    #[inline(always)]
    fn take_free(&self) -> bool {
        #[cfg(feature = "model")]
        {
            self.state.take_lock(UNLOCKED, LOCKED)
        }
        #[cfg(not(feature = "model"))]
        {
            self.state
                .compare_exchange(UNLOCKED, LOCKED, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        }
    }

    /// Whether a thread sleeps on the hold the calling thread has. One that still spins is not
    /// counted yet, for no longer than its spin; a note left to the hold is no thread waiting.
    #[inline]
    fn is_awaited(&self) -> bool {
        self.state.load(Ordering::Relaxed) & !NOTED != LOCKED
    }

    /// Let the lock go, and hand it to a thread asleep on it if one is counted. Out of line: the
    /// exchange, its test and the hand-over's call were a copy at each of the image's releases,
    /// where a site keeps a call, as a release of the host's mutex is a call.
    ///
    /// # Safety
    /// The calling thread holds the lock, and no note is left to it ([`Self::unlock_noted`] lets
    /// go of one that may have been).
    #[inline(never)]
    pub unsafe fn unlock(&self) {
        preempt();
        if self
            .state
            .compare_exchange(LOCKED, UNLOCKED, Ordering::Release, Ordering::Relaxed)
            .is_err()
        {
            let left = self.release_noted();
            debug_assert!(
                left == 0,
                "a lock with a note left is let go of by `unlock_noted`"
            );
        }
        #[cfg(feature = "model")]
        self.state.leave_lock();
        #[cfg(feature = "count-takes")]
        takes::released();
    }

    /// [`Self::unlock`] where a note may have been left to the hold ([`NotedRawMutex::unlock_noted`]):
    /// zero once the lock is let go, else the notes, taken out with the lock still held. The free
    /// word's exchange fails on a note as it does on a sleeper, so a release that finds neither is
    /// the one exchange it is without notes.
    ///
    /// Inline as [`Self::lock_noted`] is, the release beyond the exchange out of line.
    ///
    /// # Safety
    /// The calling thread holds the lock.
    #[inline(always)]
    pub unsafe fn unlock_noted(&self) -> u8 {
        preempt();
        if self
            .state
            .compare_exchange(LOCKED, UNLOCKED, Ordering::Release, Ordering::Relaxed)
            .is_ok()
        {
            #[cfg(feature = "model")]
            self.state.leave_lock();
            #[cfg(feature = "count-takes")]
            takes::released();
            return 0;
        }
        let left = self.release_noted();
        #[cfg(feature = "model")]
        if left == 0 {
            self.state.leave_lock();
        }
        #[cfg(feature = "count-takes")]
        if left == 0 {
            takes::released();
        }
        left
    }

    /// A release that found the word other than held alone: take out the notes left to the hold
    /// and keep it, or, with none, free the word or, with a sleeper counted, give the lock to the
    /// sleepers, not to whoever takes it next, and wake one. A word handed on stays taken, so
    /// neither the releaser nor a thread that comes later takes it before a sleeper does. Out of
    /// line and the one such body, for a release with notes and one without.
    #[cold]
    #[inline(never)]
    fn release_noted(&self) -> u8 {
        let mut state = self.state.load(Ordering::Relaxed);
        loop {
            debug_assert!(
                state & LOCKED != 0 && state & (HANDED | AWAITED) == 0,
                "a lock is let go of only by its holder"
            );
            if state & NOTED != 0 {
                // Acquire: the leaver's writes before its note are the holder's to read as it
                // makes it.
                match self.state.compare_exchange(
                    state,
                    state & !NOTED,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return notes_of(state),
                    Err(now) => state = now,
                }
                continue;
            }
            if state == LOCKED {
                match self.state.compare_exchange(
                    LOCKED,
                    UNLOCKED,
                    Ordering::Release,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return 0,
                    Err(now) => state = now,
                }
                continue;
            }
            match self.state.compare_exchange(
                state,
                state - LOCKED + HANDED,
                Ordering::Release,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    sys::wake_one(&self.state);
                    return 0;
                }
                Err(now) => state = now,
            }
        }
    }

    /// Leave the note `notes` to the lock's holder, or take the lock where none holds it
    /// ([`NotedRawMutex::leave`]): whether this call took it. A word handed to a sleeper is held:
    /// the sleeper's take is handed the note.
    pub fn leave(&self, notes: u8) -> bool {
        preempt();
        #[cfg(feature = "model")]
        self.state.enter_lock();
        let note = u32::from(notes & NOTE_BITS) << NOTE_SHIFT;
        let mut state = self.state.load(Ordering::Relaxed);
        loop {
            // A word that is neither held nor handed counts no sleeper and keeps no note: free.
            let free = state & (LOCKED | HANDED) == 0;
            let (next, order) = if free {
                (LOCKED, Ordering::Acquire)
            } else {
                // Release: what the leaver wrote before is the holder's to read as it makes it.
                (state | note, Ordering::Release)
            };
            match self
                .state
                .compare_exchange(state, next, order, Ordering::Relaxed)
            {
                Ok(_) => {
                    #[cfg(feature = "model")]
                    if !free {
                        self.state.leave_lock();
                    }
                    return free;
                }
                Err(now) => state = now,
            }
        }
    }

    /// Leave the note `notes` to the lock's holder where one has it, the lock never taken
    /// ([`NotedRawMutex::leave_held`]): whether one had it.
    pub fn leave_held(&self, notes: u8) -> bool {
        preempt();
        let note = u32::from(notes & NOTE_BITS) << NOTE_SHIFT;
        // Acquire: a word found free tells the caller what its last holder wrote.
        let mut state = self.state.load(Ordering::Acquire);
        while state & (LOCKED | HANDED) != 0 {
            match self.state.compare_exchange(
                state,
                state | note,
                Ordering::Release,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(now) => state = now,
            }
        }
        false
    }

    /// The notes left to the hold so far, taken out of the word, the lock still held
    /// ([`NotedRawMutex::take_notes`]).
    ///
    /// # Safety
    /// The calling thread holds the lock.
    pub unsafe fn take_notes(&self) -> u8 {
        preempt();
        let mut state = self.state.load(Ordering::Relaxed);
        while state & NOTED != 0 {
            match self.state.compare_exchange(
                state,
                state & !NOTED,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return notes_of(state),
                Err(now) => state = now,
            }
        }
        0
    }

    /// The notes left to the lock now ([`NotedRawMutex::noted`]).
    pub fn noted(&self) -> u8 {
        notes_of(self.state.load(Ordering::Acquire))
    }
}

#[cfg(any(unix, windows))]
impl Default for RawLock {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: a take moves the word from free to held, or takes a word handed to it, and only the
// holder's release frees or hands it on, with a release ordering a take's acquire reads.
#[cfg(any(unix, windows))]
unsafe impl RawMutex for RawLock {
    #[inline]
    unsafe fn init_at(place: core::ptr::NonNull<Self>) {
        // SAFETY: `place` is valid for writes of a `Self` (the trait's contract).
        unsafe { place.as_ptr().write(Self::new()) }
    }

    #[inline]
    fn lock(&self) {
        RawLock::lock(self);
    }

    #[inline]
    fn try_lock(&self) -> bool {
        RawLock::try_lock(self)
    }

    #[inline]
    fn try_lock_for(&self, wait_ns: u64) -> bool {
        RawLock::try_lock_for(self, wait_ns)
    }

    #[inline]
    fn is_awaited(&self) -> bool {
        RawLock::is_awaited(self)
    }

    #[inline]
    unsafe fn unlock(&self) {
        // SAFETY: the caller holds the lock (the trait's contract).
        unsafe { RawLock::unlock(self) }
    }

    #[inline]
    unsafe fn unlock_to_wait(&self) -> bool {
        // SAFETY: the caller holds the lock (the trait's contract).
        let notes = unsafe { RawLock::unlock_noted(self) };
        self.keep_notes(notes);
        notes == 0
    }
}

// SAFETY: `new` is a free lock, and a lock no thread holds or waits on is free wherever it lies.
#[cfg(any(unix, windows))]
unsafe impl ConstRawMutex for RawLock {
    const INIT: Self = Self::new();
}

/// The notes [`RawLock`]'s word `state` keeps.
#[cfg(any(unix, windows))]
#[inline(always)]
const fn notes_of(state: u32) -> u8 {
    // The note's bits alone, shifted to the low end: they fit a byte.
    ((state & NOTED) >> NOTE_SHIFT) as u8
}

// SAFETY: a note is written only into a held or handed word, by an exchange that reads the word
// held (`RawLock::leave`, `RawLock::leave_held`), so a free word keeps none and a take of one is handed none; it leaves
// the word only by the holder's exchange that takes it out (`RawLock::release_noted`,
// `RawLock::take_notes`) or by the sleeper's take of a handed word (`RawLock::take_handed`),
// each an acquire of the leaver's release; and the release that frees the word is an exchange from
// held alone, which fails on a note.
#[cfg(any(unix, windows))]
unsafe impl NotedRawMutex for RawLock {
    #[inline]
    fn lock_noted(&self) -> u8 {
        RawLock::lock_noted(self)
    }

    #[inline]
    fn try_lock_noted_for(&self, wait_ns: u64) -> Option<u8> {
        RawLock::try_lock_noted_for(self, wait_ns)
    }

    #[inline]
    fn leave(&self, notes: u8) -> bool {
        RawLock::leave(self, notes)
    }

    #[inline]
    fn leave_held(&self, notes: u8) -> bool {
        RawLock::leave_held(self, notes)
    }

    #[inline]
    unsafe fn unlock_noted(&self) -> u8 {
        // SAFETY: the caller holds the lock (the trait's contract).
        unsafe { RawLock::unlock_noted(self) }
    }

    #[inline]
    unsafe fn take_notes(&self) -> u8 {
        // SAFETY: the caller holds the lock (the trait's contract).
        unsafe { RawLock::take_notes(self) }
    }

    #[inline]
    fn noted(&self) -> u8 {
        RawLock::noted(self)
    }
}

/// [`RawCondvar`]'s word: the low bit says a thread waits; the rest counts notifications.
#[cfg(any(unix, windows))]
const WAITERS: u32 = 1;

/// A condition variable of one word, waited on with a lock of the kind `L` held (the build's
/// [`HostLock`] unless named).
///
/// The word counts the notifications that found a thread waiting, and its low bit says whether
/// one waits. A waiter sets the bit with the lock held and sleeps while the word reads what it
/// left; a notification with the bit clear touches nothing, and one with the bit set moves the
/// count, clears the bit and wakes every waiter, each of which sets the bit again if it waits
/// again. A notifier changes the condition with the lock held before it notifies, so it reads a
/// bit a waiter set before that waiter let the lock go.
///
/// Where every take of the lock comes from one thread at a time ([`RawMutex::WAITS`] false), no
/// other thread is left to notify a waiter: a notification does nothing, a wait sleeps for good, as
/// the host's wait would, and a timed one lets the lock go, sleeps out its deadline and answers
/// that none came.
#[cfg(any(unix, windows))]
pub struct RawCondvar<L: RawMutex = HostLock> {
    epoch: AtomicU32,
    lock: PhantomData<fn() -> L>,
}

#[cfg(any(unix, windows))]
impl RawCondvar {
    /// A condition variable no thread waits on, over the build's lock, as [`Mutex::new`] is.
    pub const fn new() -> Self {
        Self::over()
    }
}

#[cfg(any(unix, windows))]
impl<L: RawMutex> RawCondvar<L> {
    /// A condition variable no thread waits on, over the lock the caller names.
    pub const fn over() -> Self {
        Self {
            epoch: AtomicU32::new(0),
            lock: PhantomData,
        }
    }

    /// Mark a waiter: the word as the wait leaves it, which a notification moves.
    fn waiting(&self) -> u32 {
        self.epoch.fetch_or(WAITERS, Ordering::Relaxed) | WAITERS
    }

    /// Release `lock`, wait until a notification comes after this call began, and take `lock`
    /// again. A wake may come without a notification, so the caller waits in a loop on its own
    /// condition. A lock with a note left to the hold is not released and nothing is waited for
    /// ([`RawMutex::unlock_to_wait`]), here and in each of the waits below: the caller of a lock that
    /// is left notes makes them before it waits again.
    ///
    /// Out of line: the wait sleeps, and a caller that inlined it would carry its release, its
    /// sleep and its take again.
    ///
    /// # Safety
    /// The calling thread holds `lock`.
    #[inline(never)]
    pub unsafe fn wait(&self, lock: &L) {
        if !L::WAITS {
            // SAFETY: the caller's.
            unsafe { self.wait_until(lock, u64::MAX) };
            return;
        }
        let seen = self.waiting();
        // SAFETY: the calling thread holds it, by the caller's contract.
        if !unsafe { lock.unlock_to_wait() } {
            return;
        }
        sys::wait(&self.epoch, seen, None);
        lock.lock();
    }

    /// [`Self::wait`], and no later than when the monotonic clock ([`monotonic_ns`]) reads
    /// `deadline_ns`: whether a notification came (false: the deadline came first). Out of line,
    /// as [`Self::wait`] is.
    ///
    /// # Safety
    /// The calling thread holds `lock`.
    #[inline(never)]
    pub unsafe fn wait_until(&self, lock: &L, deadline_ns: u64) -> bool {
        if !L::WAITS {
            // SAFETY: the calling thread holds it, by the caller's contract.
            unsafe { lock.unlock() };
            loop {
                let now = monotonic_ns();
                if now >= deadline_ns {
                    break;
                }
                sleep_us(deadline_ns.saturating_sub(now).div_ceil(1_000));
            }
            lock.lock();
            return false;
        }
        let seen = self.waiting();
        // SAFETY: the calling thread holds it, by the caller's contract.
        if !unsafe { lock.unlock_to_wait() } {
            return true;
        }
        let notified = loop {
            if self.epoch.load(Ordering::Relaxed) != seen {
                break true;
            }
            if monotonic_ns() >= deadline_ns {
                break false;
            }
            sys::wait(&self.epoch, seen, Some(deadline_ns));
        };
        lock.lock();
        notified
    }

    /// [`Self::wait`], and for no longer than `within_ns` from now: whether that time ran out with no
    /// notification. The system counts the time where its wait takes an interval (Linux, Apple's),
    /// so the wait reads no clock there. It may end sooner with neither, so the caller waits in a loop
    /// on its own condition. Out of line, as [`Self::wait`] is.
    ///
    /// # Safety
    /// The calling thread holds `lock`.
    #[inline(never)]
    pub unsafe fn wait_for(&self, lock: &L, within_ns: u64) -> bool {
        if !L::WAITS {
            // SAFETY: the calling thread holds it, by the caller's contract.
            unsafe { lock.unlock() };
            sleep_us(within_ns.div_ceil(1_000));
            lock.lock();
            return true;
        }
        let seen = self.waiting();
        // SAFETY: the calling thread holds it, by the caller's contract.
        if !unsafe { lock.unlock_to_wait() } {
            return false;
        }
        let ran_out = sys::wait_for(&self.epoch, seen, within_ns);
        let notified = self.epoch.load(Ordering::Relaxed) != seen;
        lock.lock();
        ran_out && !notified
    }

    /// Wake a waiting thread. Every waiter is woken, which the waiters' loops allow: the word
    /// keeps no count of its waiters, only whether there are any.
    #[inline]
    pub fn notify_one(&self) {
        self.notify_all();
    }

    /// Wake every waiting thread. Nothing is called when none waits: a notification reads the
    /// word in line, and only one that finds the mark goes to the body that wakes.
    #[inline]
    pub fn notify_all(&self) {
        if !L::WAITS {
            return;
        }
        preempt();
        let seen = self.epoch.load(Ordering::Relaxed);
        if seen & WAITERS != 0 {
            self.notify_marked(seen);
        }
    }

    /// Move the count of a word read as `seen`, marked by a waiter, and wake every waiter. Out of
    /// line, as the wait of a held lock is, so a notification carries no copy of the exchange.
    #[cold]
    #[inline(never)]
    fn notify_marked(&self, seen: u32) {
        // A word that moved under the exchange was moved by another notification, which woke
        // every waiter marked in it.
        if self
            .epoch
            .compare_exchange(
                seen,
                seen.wrapping_add(1),
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .is_ok()
        {
            sys::wake_all(&self.epoch);
        }
    }
}

#[cfg(any(unix, windows))]
impl<L: RawMutex> Default for RawCondvar<L> {
    fn default() -> Self {
        Self::over()
    }
}

pub mod in_place;
#[cfg(any(unix, windows))]
mod once;
// A turn's list of posted records is a pointer exchanged with compare-and-swap, which a target
// with no such exchange (`thumbv6m`) does not have.
#[cfg(all(any(unix, windows), any(feature = "alloc", test)))]
pub mod file;
#[cfg(any(unix, windows))]
pub mod pages;
// The words a thread has of its own: the host's places, or in a build of one thread, with a host
// or none, the words themselves.
#[cfg(all(target_has_atomic = "ptr", any(unix, windows, feature = "one-thread")))]
mod thread_words;
#[cfg(all(target_has_atomic = "ptr", any(unix, windows, feature = "one-thread")))]
pub use thread_words::ThreadWords;
#[cfg(target_has_atomic = "ptr")]
pub mod turn;
mod wipe;
pub use wipe::{wipe, wipe_room};

// The typed forms are the in-place ones on every host, with `std` or without: one lock, one
// meaning, and no reading of a panic at a take or a release.
#[cfg(any(unix, windows))]
pub use in_place::{
    CalledGuard, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard,
    ThreadsMutex, ThreadsMutexGuard,
};
#[cfg(any(unix, windows))]
pub use once::OnceLock;

/// A reading of the monotonic clock ([`monotonic_ns`]): the shape of `std::time::Instant`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg(any(unix, windows))]
pub struct Instant(u64);

#[cfg(any(unix, windows))]
impl Instant {
    /// The clock now.
    pub fn now() -> Self {
        Self(monotonic_ns())
    }

    /// The time since this reading; zero for a reading not yet passed.
    pub fn elapsed(&self) -> Duration {
        Self::now().duration_since(*self)
    }

    /// The time from `earlier` to this reading; zero when `earlier` is later.
    pub fn duration_since(&self, earlier: Self) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(earlier.0))
    }

    /// The reading `duration` after this one, `None` past the clock's reach.
    pub fn checked_add(&self, duration: Duration) -> Option<Self> {
        let nanos = u64::try_from(duration.as_nanos()).ok()?;
        self.0.checked_add(nanos).map(Self)
    }
}

/// The bytes a thread's body may take: a body is moved into its record whole, so one that does
/// not fit is refused when it is compiled ([`spawn_on`]). A multiple of eight.
#[cfg(any(unix, windows))]
pub const BODY_BYTES: usize = 64;

/// [`ThreadRecord::holders`]: the [`Thread`] that names the thread has not been joined or dropped.
#[cfg(any(unix, windows))]
const HELD_BY_HANDLE: u8 = 1;
/// [`ThreadRecord::holders`]: the thread's body has not returned.
#[cfg(any(unix, windows))]
const HELD_BY_THREAD: u8 = 2;

/// The room of a thread's body: [`BODY_BYTES`] aligned as a `u64` is, which is at least a
/// pointer's alignment on every host.
#[cfg(any(unix, windows))]
type BodyRoom = MaybeUninit<[u64; BODY_BYTES / 8]>;

/// What the last end of a thread runs with its record once neither the thread nor its handle
/// reaches it ([`spawn_on`]): where the record's owner lets the memory it lies in go.
#[cfg(any(unix, windows))]
pub type GiveBack = unsafe fn(NonNull<ThreadRecord>);

/// One thread's record, in storage its owner keeps, as Zephyr's `struct k_thread` and FreeRTOS's
/// `StaticTask_t` are a thread's: its body until the thread moves it out and runs it, the word
/// that says the body has returned, and which of the thread's two ends (the thread, and the
/// [`Thread`] that names it) still reach it. The thread reaches it through the one pointer its
/// system's call hands it, so a thread takes no memory but its record and the stack the system
/// gives it, and the library keeps no record of its own.
#[cfg(any(unix, windows))]
pub struct ThreadRecord {
    /// Which ends still hold the record ([`HELD_BY_HANDLE`], [`HELD_BY_THREAD`]). Each end lets
    /// go once, in either order, and the last runs the give-back, so a thread dropped unjoined
    /// hands its record back when it ends and a joined one when it is joined.
    holders: atomic::AtomicU8,
    /// Set once the body has returned.
    #[cfg(not(feature = "thread-deadlines"))]
    finished: AtomicBool,
    /// 1 once the body has returned, woken then for a join that gives up at a deadline
    /// (`Thread::join_by`).
    #[cfg(feature = "thread-deadlines")]
    finished: AtomicU32,
    /// Run by the last end; written by the spawn, before either end has the record.
    give_back: UnsafeCell<Option<GiveBack>>,
    /// Moves the body out of [`Self::room`] and runs it; written with it, before the thread
    /// starts.
    run: UnsafeCell<Option<unsafe fn(*mut u8)>>,
    room: UnsafeCell<BodyRoom>,
}

// SAFETY: `give_back`, `run` and `room` are written by the spawn while the record is free, so no
// end reaches it, before the thread it starts reads them, the system's start of a thread ordering
// the two, and before the handle that names the thread exists; the rest are atomics.
#[cfg(any(unix, windows))]
unsafe impl Sync for ThreadRecord {}

#[cfg(any(unix, windows))]
impl ThreadRecord {
    /// A record no end holds.
    pub const fn new() -> Self {
        Self {
            holders: atomic::AtomicU8::new(0),
            #[cfg(not(feature = "thread-deadlines"))]
            finished: AtomicBool::new(false),
            #[cfg(feature = "thread-deadlines")]
            finished: AtomicU32::new(0),
            give_back: UnsafeCell::new(None),
            run: UnsafeCell::new(None),
            room: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// Whether no end holds the record: a spawn may take it, and its owner may let it go.
    pub fn is_free(&self) -> bool {
        self.holders.load(Ordering::Acquire) == 0
    }
}

#[cfg(any(unix, windows))]
impl Default for ThreadRecord {
    fn default() -> Self {
        Self::new()
    }
}

/// Let go of `record` for `ends`; the last end runs its give-back, after which nothing here
/// reaches the record.
///
/// # Safety
/// `ends` hold `record` and let go of it once.
#[cfg(any(unix, windows))]
unsafe fn let_go(record: NonNull<ThreadRecord>, ends: u8) {
    // SAFETY: an end holds the record, so it is laid; the give-back was written before either end
    // had it, and is read before this end lets go, as the other may give the record back at once.
    let give_back = unsafe { *record.as_ref().give_back.get() };
    // SAFETY: as above.
    let before = unsafe { record.as_ref() }
        .holders
        .fetch_and(!ends, Ordering::AcqRel);
    if before & !ends != 0 {
        return;
    }
    if let Some(give_back) = give_back {
        // SAFETY: no end holds the record any longer, so it is the owner's again.
        unsafe { give_back(record) };
    }
}

/// What every system's thread entry calls with the pointer it was handed: run the body of the
/// record, say it has ended, and let go of the record for the thread.
///
/// # Safety
/// `arg` is the record [`start`] started this thread with.
#[cfg(any(unix, windows))]
unsafe fn enter(arg: *mut c_void) {
    let Some(record) = NonNull::new(arg.cast::<ThreadRecord>()) else {
        return;
    };
    // SAFETY: the thread holds its record until it lets go below.
    let laid = unsafe { record.as_ref() };
    // SAFETY: written by the spawn before this thread started (`ThreadRecord`'s `Sync`).
    if let Some(run) = unsafe { *laid.run.get() } {
        // SAFETY: the room holds the body `run` moves out, once.
        unsafe { run(laid.room.get().cast::<u8>()) };
    }
    #[cfg(not(feature = "thread-deadlines"))]
    laid.finished.store(true, Ordering::Release);
    #[cfg(feature = "thread-deadlines")]
    {
        laid.finished.swap(1, Ordering::Release);
        sys::wake_all(&laid.finished);
    }
    // SAFETY: the thread's end, once.
    unsafe { let_go(record, HELD_BY_THREAD) };
}

/// Moves the body of type `F` out of the room at `room` and runs it.
///
/// # Safety
/// `room` holds an `F` that nothing else reads or drops.
#[cfg(any(unix, windows))]
unsafe fn run_body<F: FnOnce()>(room: *mut u8) {
    let body = room.cast::<F>().read();
    body();
}

/// Start the thread of `record`, which holds its body and `run`: the thread, or `None` when the
/// system gave none, the body then still in the record.
///
/// # Safety
/// `record` is held by both ends and its body, `run` and give-back written.
#[cfg(any(unix, windows))]
unsafe fn start(record: NonNull<ThreadRecord>) -> Option<Thread> {
    sys::spawn(record.as_ptr().cast::<c_void>()).map(|(handle, id)| Thread { handle, id, record })
}

/// [`start`] on a stack of `stack_bytes`, the host's default for 0.
///
/// # Safety
/// As [`start`].
#[cfg(all(any(unix, windows), feature = "thread-stacks"))]
unsafe fn start_sized(record: NonNull<ThreadRecord>, stack_bytes: usize) -> Option<Thread> {
    sys::spawn_sized(record.as_ptr().cast::<c_void>(), stack_bytes).map(|(handle, id)| Thread {
        handle,
        id,
        record,
    })
}

/// A thread [`spawn_on`] started, until it is joined. Dropped unjoined it is detached: it runs on,
/// and the system lets it go when it ends, its record's give-back run then.
#[cfg(any(unix, windows))]
pub struct Thread {
    handle: sys::Thread,
    id: usize,
    record: NonNull<ThreadRecord>,
}

// SAFETY: a thread of the system may be joined or detached from any other thread, and its record
// is reached through atomics alone.
#[cfg(any(unix, windows))]
unsafe impl Send for Thread {}
// SAFETY: as for `Send`; a shared reference reads the id and the record's word.
#[cfg(any(unix, windows))]
unsafe impl Sync for Thread {}

#[cfg(any(unix, windows))]
impl Thread {
    /// The thread's number, which [`current_thread`] answers on it.
    pub fn id(&self) -> usize {
        self.id
    }

    /// Whether the thread's body has returned, without waiting for it.
    pub fn is_finished(&self) -> bool {
        // SAFETY: the handle holds the record until it is joined or dropped.
        let finished = unsafe { self.record.as_ref() }
            .finished
            .load(Ordering::Acquire);
        #[cfg(not(feature = "thread-deadlines"))]
        {
            finished
        }
        #[cfg(feature = "thread-deadlines")]
        {
            finished != 0
        }
    }

    /// [`Self::join`] where the thread ends before the monotonic clock reads `deadline_ns`
    /// ([`monotonic_ns`]); past it the handle back, the thread still running.
    #[cfg(feature = "thread-deadlines")]
    pub fn join_by(self, deadline_ns: u64) -> Result<(), Self> {
        loop {
            if self.is_finished() {
                self.join();
                return Ok(());
            }
            if monotonic_ns() >= deadline_ns {
                return Err(self);
            }
            // SAFETY: the handle holds the record until it is joined or dropped.
            let finished = unsafe { &self.record.as_ref().finished };
            sys::wait(finished, 0, Some(deadline_ns));
        }
    }

    /// Wait until the thread has ended.
    pub fn join(self) {
        let this = core::mem::ManuallyDrop::new(self);
        // SAFETY: the handle is a started thread's, joined once: `this` is never dropped.
        unsafe { sys::join(this.handle) };
        // SAFETY: the handle's end, once.
        unsafe { let_go(this.record, HELD_BY_HANDLE) };
    }
}

#[cfg(any(unix, windows))]
impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: the handle is a started thread's that nothing has joined (`join` consumes it).
        unsafe { sys::detach(self.handle) };
        // SAFETY: the handle's end, once.
        unsafe { let_go(self.record, HELD_BY_HANDLE) };
    }
}

/// Run `body` on a thread of the system whose record is `record`, in its owner's storage: the
/// thread, or `None` when the system gave no thread, `body` then dropped here and `record` free
/// as it was handed, `give_back` not run, as no end held it. Nothing is allocated: the body is
/// moved into the record. A body larger than [`BODY_BYTES`] or aligned past a `u64` is refused
/// when it is compiled.
///
/// The record is held by the thread until its body returns and by the [`Thread`] until it is
/// joined or dropped; the last of the two to let go runs `give_back` with it, which may let the
/// memory it lies in go, and with none the record reads as free again ([`ThreadRecord::is_free`]).
/// A joined thread's handle is that last end, so a thread its owner joins hands its record back
/// before the join returns.
///
/// A build of one thread refuses every thread: its locks are flags that keep no other thread out.
///
/// # Safety
/// `record` is free, and lies where it is, written by nothing but the thread and its handle,
/// until its last end let go of it: until `give_back` ran with it, or, with none, until it reads
/// as free.
#[cfg(any(unix, windows))]
pub unsafe fn spawn_on<F: FnOnce() + Send + 'static>(
    record: NonNull<ThreadRecord>,
    give_back: Option<GiveBack>,
    body: F,
) -> Option<Thread> {
    let starts = |record| {
        // SAFETY: `spawn_in` hands it a record held by both ends and written whole.
        unsafe { start(record) }
    };
    // SAFETY: the caller's.
    unsafe { spawn_started_by(record, give_back, body, starts) }
}

/// [`spawn_on`] through `start`, which starts the thread of a record that holds its body.
///
/// # Safety
/// As [`spawn_on`].
#[cfg(any(unix, windows))]
unsafe fn spawn_started_by<F, S>(
    record: NonNull<ThreadRecord>,
    give_back: Option<GiveBack>,
    body: F,
    start: S,
) -> Option<Thread>
where
    F: FnOnce() + Send + 'static,
    S: FnOnce(NonNull<ThreadRecord>) -> Option<Thread>,
{
    if cfg!(feature = "one-thread") {
        drop(body);
        return None;
    }
    // SAFETY: the caller's.
    unsafe { spawn_in(record, give_back, body, start) }
}

/// [`spawn_fn`] on a thread of `role`, which names itself by the role and how many of the role's
/// threads were spawned before it (`ThreadRole`) before `body` runs, so the system's tools and a
/// reader of the process's threads tell it by what it is for. The number is taken here, in the
/// order the role's threads are spawned, and the name is written on the thread: nothing is
/// allocated, and the body's record holds no more than the role and the number.
#[cfg(all(any(unix, windows), feature = "thread-names"))]
pub fn spawn_as<F: FnOnce() + Send + 'static>(
    role: &'static ThreadRole,
    body: F,
) -> Result<Thread, ThreadRefused> {
    let number = role.next_number();
    spawn_fn(move || {
        role.name_this_thread(number);
        body();
    })
}

/// [`spawn_fn`]: a build without `thread-names` names no thread, as zenoh-pico's tasks are started
/// with no name, so a thread of a role keeps its maker's name.
#[cfg(all(
    any(unix, windows),
    any(feature = "alloc", feature = "std-thread", test),
    not(feature = "thread-names")
))]
pub fn spawn_as<F: FnOnce() + Send + 'static>(
    _role: &'static ThreadRole,
    body: F,
) -> Result<Thread, ThreadRefused> {
    spawn_fn(body)
}

/// The bytes a thread's name holds, its ending NUL among them: what Linux keeps of a name.
#[cfg(all(
    any(unix, windows),
    any(feature = "thread-names", feature = "std-thread")
))]
const NAME_BYTES: usize = 16;
/// The digits of a thread's number in its name, two hexadecimal ones, the number's byte: a role's
/// threads are told apart up to 256 of them in one process, and a digit is one look-up, where a
/// decimal one is a division.
#[cfg(all(
    any(unix, windows),
    any(feature = "thread-names", feature = "std-thread")
))]
const NUMBER_DIGITS: usize = 2;
/// The most of a role's name a thread's name keeps: what is left of 15 bytes past a dash and the
/// digits.
#[cfg(all(
    any(unix, windows),
    any(feature = "thread-names", feature = "std-thread")
))]
const ROLE_BYTES: usize = NAME_BYTES - 2 - NUMBER_DIGITS;

/// What a kind of thread the library starts is for, which names each of its threads by the role
/// (a public name: a debugger shows it, and the packaged library holds it, so it is in the
/// extension's namespace, `zext-<what it does>`; `scripts/lib/abi_register.py` holds it to that)
/// and how many of the role's threads were spawned before it (`spawn_as`, `std_thread`): the same
/// names in every run that spawns the role's threads in the same order. The count is the host's own
/// atomic, not the model's: naming a thread orders nothing another thread reads.
#[cfg(all(
    any(unix, windows),
    any(feature = "thread-names", feature = "std-thread")
))]
pub struct ThreadRole {
    /// The role's first `ROLE_BYTES` bytes and a dash, the digits' room past them and a NUL.
    name: [u8; NAME_BYTES],
    /// Where the digits go in `name`.
    digits_at: u8,
    /// How many of the role's threads were spawned, past 255 from 0 again.
    spawned: core::sync::atomic::AtomicU8,
}

/// What a kind of thread the library starts is for: nothing a thread is told in a build with neither
/// `thread-names` nor a thread of `std`'s, so a role holds no name and a library links none.
#[cfg(all(
    any(unix, windows),
    not(any(feature = "thread-names", feature = "std-thread"))
))]
pub struct ThreadRole(());

#[cfg(all(
    any(unix, windows),
    not(any(feature = "thread-names", feature = "std-thread"))
))]
impl ThreadRole {
    /// The role `_role`, whose name no thread is given.
    pub const fn new(_role: &'static str) -> Self {
        Self(())
    }
}

#[cfg(all(
    any(unix, windows),
    any(feature = "thread-names", feature = "std-thread")
))]
impl ThreadRole {
    /// The role `role`, none of its threads spawned yet.
    pub const fn new(role: &'static str) -> Self {
        let role = role.as_bytes();
        let kept = if role.len() < ROLE_BYTES {
            role.len()
        } else {
            ROLE_BYTES
        };
        let mut name = [0u8; NAME_BYTES];
        let mut at = 0;
        while at < kept {
            name[at] = role[at];
            at += 1;
        }
        name[kept] = b'-';
        Self {
            name,
            digits_at: (kept + 1) as u8,
            spawned: core::sync::atomic::AtomicU8::new(0),
        }
    }

    /// The name of the role's thread `number`, NUL-ended: the number in two hexadecimal digits.
    fn name_of(&self, number: u8) -> [u8; NAME_BYTES] {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut name = self.name;
        let at = usize::from(self.digits_at);
        if let Some([high, low]) = name.get_mut(at..at + NUMBER_DIGITS) {
            *high = DIGITS[usize::from(number >> 4)];
            *low = DIGITS[usize::from(number & 0xf)];
        }
        name
    }

    /// The number of the role's next thread.
    fn next_number(&self) -> u8 {
        self.spawned.fetch_add(1, Ordering::Relaxed)
    }

    /// Name the calling thread the role's thread `number`. Out of line: every role's threads name
    /// themselves by this one body.
    #[cfg(feature = "thread-names")]
    #[inline(never)]
    fn name_this_thread(&self, number: u8) {
        host::name_this_thread(&self.name_of(number));
    }
}

/// [`spawn_on`] through `start`, which starts the thread of a record that holds its body: the
/// host's, or a test's that starts none. The part that depends on the body's type is the move into
/// the room and the pointer to its run; starting the thread is one function for every body.
///
/// # Safety
/// As [`spawn_on`].
#[cfg(any(unix, windows))]
unsafe fn spawn_in<F, S>(
    record: NonNull<ThreadRecord>,
    give_back: Option<GiveBack>,
    body: F,
    start: S,
) -> Option<Thread>
where
    F: FnOnce() + Send + 'static,
    S: FnOnce(NonNull<ThreadRecord>) -> Option<Thread>,
{
    const {
        assert!(
            core::mem::size_of::<F>() <= BODY_BYTES
                && core::mem::align_of::<F>() <= core::mem::align_of::<BodyRoom>(),
            "a thread's body fits the room of its record"
        );
    }
    // SAFETY: the record is free (the caller's), so nothing else reads or writes it until an end
    // has it.
    let laid = unsafe { record.as_ref() };
    // SAFETY: as above; the room holds an `F` (asserted above), which the thread moves out once,
    // or which is moved out here when no thread was started.
    unsafe {
        laid.room.get().cast::<F>().write(body);
        laid.run.get().write(Some(run_body::<F>));
        laid.give_back.get().write(give_back);
    }
    #[cfg(not(feature = "thread-deadlines"))]
    laid.finished.store(false, Ordering::Relaxed);
    #[cfg(feature = "thread-deadlines")]
    laid.finished.swap(0, Ordering::Relaxed);
    laid.holders
        .store(HELD_BY_HANDLE | HELD_BY_THREAD, Ordering::Relaxed);
    let thread = start(record);
    if thread.is_none() {
        // No thread runs the body and no handle names it: the body comes back out, and the record
        // is free again, its give-back not run.
        // SAFETY: the room holds the body, which no thread moved out.
        let body = unsafe { laid.room.get().cast::<F>().read() };
        laid.holders.store(0, Ordering::Release);
        drop(body);
    }
    thread
}

/// Why no thread was started, its body then dropped: a program short of memory and a system that
/// gives no thread are two answers of a C ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadRefused {
    /// The heap has no room for the thread's record.
    NoRoom,
    /// The system gave no thread, or the build is of one thread.
    NoThread,
}

/// Run `body` on a thread of the system whose record lies in a block of the heap the record's
/// last end gives back: FreeRTOS's `xTaskCreate` beside [`spawn_on`]'s `xTaskCreateStatic`, for a
/// thread whose owner cannot keep its record until it ends (one that may drop the last hold of
/// what it runs, or one dropped unjoined). The thread, or why there is none, `body` then dropped
/// here. A build of one thread refuses every thread.
#[cfg(all(
    any(unix, windows),
    any(feature = "alloc", feature = "std-thread", test)
))]
pub fn spawn_fn<F: FnOnce() + Send + 'static>(body: F) -> Result<Thread, ThreadRefused> {
    spawn_in_heap(body, |record| {
        // SAFETY: `spawn_in` hands it a record held by both ends and written whole.
        unsafe { start(record) }
    })
}

/// [`spawn_fn`] on a stack of `stack_bytes`, the host's default for 0, named by `role` where one
/// is given and `thread-names` is on: what a thread with attributes is made by
/// ([`attributes::spawn_attributed`]).
#[cfg(all(any(unix, windows), feature = "thread-stacks"))]
fn spawn_sized<F: FnOnce() + Send + 'static>(
    role: Option<&'static ThreadRole>,
    stack_bytes: usize,
    body: F,
) -> Result<Thread, ThreadRefused> {
    let start = move |record| {
        // SAFETY: `spawn_in` hands it a record held by both ends and written whole.
        unsafe { start_sized(record, stack_bytes) }
    };
    #[cfg(feature = "thread-names")]
    if let Some(role) = role {
        let number = role.next_number();
        return spawn_in_heap(
            move || {
                role.name_this_thread(number);
                body();
            },
            start,
        );
    }
    #[cfg(not(feature = "thread-names"))]
    let _ = role;
    spawn_in_heap(body, start)
}

/// [`spawn_as`] on a stack of `stack_bytes`, the host's default for 0. The host reserves them, and
/// beside them what its C library takes of a stack for the program's thread-locals, and takes a page
/// as the thread first touches it; none is given where the host refuses the size.
#[cfg(all(any(unix, windows), feature = "thread-stacks"))]
pub fn spawn_sized_as<F: FnOnce() + Send + 'static>(
    role: &'static ThreadRole,
    stack_bytes: usize,
    body: F,
) -> Result<Thread, ThreadRefused> {
    spawn_sized(Some(role), stack_bytes, body)
}

/// [`spawn_fn`] through `start`, the record laid in a block of the heap.
#[cfg(all(
    any(unix, windows),
    any(feature = "alloc", feature = "std-thread", test)
))]
fn spawn_in_heap<F, S>(body: F, start: S) -> Result<Thread, ThreadRefused>
where
    F: FnOnce() + Send + 'static,
    S: FnOnce(NonNull<ThreadRecord>) -> Option<Thread>,
{
    // SAFETY: a record's layout has a size.
    let block = unsafe { alloc::alloc::alloc(core::alloc::Layout::new::<ThreadRecord>()) };
    let record = NonNull::new(block.cast::<ThreadRecord>()).ok_or(ThreadRefused::NoRoom)?;
    // SAFETY: the block is the record's, aligned and sized for it, and no one else's.
    unsafe { record.as_ptr().write(ThreadRecord::new()) };
    // SAFETY: the record is free and lies in its own block, which only its give-back lets go.
    let thread = unsafe { spawn_started_by(record, Some(given_back_to_the_heap), body, start) };
    if thread.is_none() {
        // SAFETY: no end held the record, so the block is this spawn's to give back.
        unsafe { given_back_to_the_heap(record) };
    }
    thread.ok_or(ThreadRefused::NoThread)
}

/// The give-back of a record [`spawn_fn`] laid in a block of the heap: the block goes back.
///
/// # Safety
/// `record` lies in a block [`spawn_fn`] reserved, and nothing reaches it after.
#[cfg(all(
    any(unix, windows),
    any(feature = "alloc", feature = "std-thread", test)
))]
unsafe fn given_back_to_the_heap(record: NonNull<ThreadRecord>) {
    // SAFETY: the caller's: the block was reserved with this layout, and is given back once.
    unsafe {
        alloc::alloc::dealloc(
            record.as_ptr().cast::<u8>(),
            core::alloc::Layout::new::<ThreadRecord>(),
        );
    }
}

/// The calling thread's number, by which [`Thread::id`] names a thread a spawn started; never 0.
#[cfg(any(unix, windows))]
pub fn current_thread() -> usize {
    sys::current_thread()
}

/// The text the process's environment holds for `name`, handed to `read` while it reads it, or
/// `None` for a name the environment does not hold: the C library's `getenv` on a POSIX host, and
/// the system's copy of the environment block on Windows, whose names are matched without regard
/// to ASCII case as the system matches them. A program that changes its environment while another
/// thread reads it races here as it does in C, since no lock of the C library's is reachable.
#[cfg(any(unix, windows))]
pub fn env_var<R>(name: &core::ffi::CStr, read: impl FnOnce(Option<&[u8]>) -> R) -> R {
    sys::env_var(name, read)
}

/// Keep what a timed wait of any thread sleeps on, so that the wait itself never fails: on Windows
/// the first run of waiters, each with its timer of high resolution, and the place a thread this
/// crate starts finds its own in; nothing once kept. The system's code where it gives none, which a
/// session's open, or a thread's start, answers with its refusal. Nothing to keep on another host, whose
/// timed waits are its own calls.
#[cfg(windows)]
pub fn keep_timed_waits() -> Result<(), u32> {
    host::keep_timed_waits()
}

/// Sleep the calling thread for at least `ms` milliseconds.
#[cfg(any(unix, windows))]
pub fn sleep_ms(ms: u64) {
    sys::sleep_ms(ms);
}

/// Sleep the calling thread for at least `duration`, a part of a microsecond rounded up: the shape
/// of `std::thread::sleep`, through the host's sleep ([`sleep_us`]).
#[cfg(any(unix, windows))]
pub fn sleep(duration: Duration) {
    sleep_us(u64::try_from(duration.as_nanos().div_ceil(1_000)).unwrap_or(u64::MAX));
}

/// Let another thread run before the calling one goes on: `sched_yield` on a POSIX host,
/// `SwitchToThread` on Windows, the shape of `std::thread::yield_now`. In a model checker's run
/// the calling thread gives way to the others (`model`), as a thread that waits on them must.
#[cfg(any(unix, windows))]
pub fn yield_now() {
    sys::yield_now();
}

/// A turn of a loop that waits by spinning on what another thread does: the processor's hint
/// (`core::hint::spin_loop`), and in a model checker's run a point where the spinning thread
/// gives way to the others, so a spin on a thread the schedule holds back ends. A loop that
/// retries a write another thread raced needs no other thread and spins with the plain hint.
#[inline(always)]
pub fn spin_loop() {
    #[cfg(all(any(unix, windows), feature = "model"))]
    model::yield_point();
    core::hint::spin_loop();
}

/// How many CPUs the calling thread may run on, which the threads it starts inherit: its affinity
/// mask on Linux and Android (`sched_getaffinity`), the process's on Windows
/// (`GetProcessAffinityMask`), and the CPUs online on another POSIX host that tells them; `None`
/// for a host that tells neither. As many threads as this run at once, so a team made as wide
/// runs no two of its threads on one CPU by its own choice.
#[cfg(any(unix, windows))]
pub fn cpus_allowed() -> Option<usize> {
    sys::cpus_allowed()
}

/// Fill `buf` with the host's cryptographic randomness: whether it did, the bytes unspecified
/// when it did not. `getrandom(2)` on Linux and Android, `getentropy(2)` on Apple's systems and
/// another POSIX host, a read of `/dev/urandom` on Neutrino, and `ProcessPrng` on Windows. A
/// generator that gives nothing fails the fill rather than being waited on.
#[cfg(any(unix, windows))]
pub fn random_fill(buf: &mut [u8]) -> bool {
    sys::random_fill(buf)
}

/// Sleep the calling thread for at least `us` microseconds, the finest a C program's sleep asks
/// for, so a library's sleeps of every unit are this one body. Windows sleeps on a timer of high
/// resolution, not to the tick of its system's timer.
#[cfg(any(unix, windows))]
pub fn sleep_us(us: u64) {
    sys::sleep_us(us);
}

/// Pause the calling thread `us` microseconds before it tries again what another may make room
/// for: zero lets another thread run ([`yield_now`]) and sleeps not at all, and a part of a
/// millisecond is slept as one on every host. It ends as
/// late as the host's timer does: on Linux by the thread's timer slack, 50 us by default, which is
/// left as its program set it.
#[cfg(any(unix, windows))]
pub fn pause_us(us: u32) {
    if us == 0 {
        sys::yield_now();
    } else {
        sys::sleep_fine_us(us);
    }
}

/// Wait until every other thread of the calling thread's run waits or has ended: the model's clock,
/// which this thread sleeps on, moves only then.
#[cfg(all(
    test,
    any(unix, windows),
    feature = "model",
    not(feature = "one-thread")
))]
pub(crate) fn until_the_others_sleep() {
    sleep_ms(1);
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    use core::sync::atomic::AtomicUsize;
    use std::boxed::Box;
    use std::sync::Arc;

    /// A fill longer than one call of the generator is filled whole, two fills differ, and an
    /// empty one is filled. Turned red by a fill that stops at the first call's bytes (the tail
    /// left zero) or answers false for a generator that gave.
    #[test]
    fn the_host_s_randomness_fills_the_whole_buffer() {
        let mut first = [0u8; 1000];
        let mut second = [0u8; 1000];
        assert!(random_fill(&mut first) && random_fill(&mut second));
        assert_ne!(first, second, "two fills of a thousand bytes differ");
        assert!(
            first[900..].iter().any(|&b| b != 0),
            "the tail past the first calls is filled"
        );
        assert!(random_fill(&mut []), "nothing asked is a fill");
    }

    /// The time from a later reading of the clock to an earlier one is zero, and a reading past the
    /// clock's reach is none. Turned red by a difference that wraps.
    #[test]
    fn a_reading_before_another_is_no_time_after_it() {
        let (early, late) = (Instant(1), Instant(3));
        assert_eq!(early.duration_since(late), Duration::ZERO);
        assert_eq!(late.duration_since(early), Duration::from_nanos(2));
        assert_eq!(early.checked_add(Duration::from_nanos(2)), Some(late));
        assert_eq!(late.checked_add(Duration::from_nanos(u64::MAX)), None);
    }

    /// The text the environment holds for a name is handed over whole, and a name it does not hold
    /// reads as none. Read of a variable the test was started with, as a write of one is read by
    /// every test of the process. Turned red by an `env_var` that answers none, or the text of
    /// another name.
    #[test]
    fn the_environment_s_text_is_read_by_its_name() {
        let (name, value) = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .find(|(name, value)| {
                let plain = |text: &str| !text.is_empty() && text.is_ascii();
                plain(name) && plain(value) && !name.starts_with('=')
            })
            .expect("CONTROL: a test is started with a variable");
        let name = std::ffi::CString::new(name).expect("a name holds no NUL");
        assert_eq!(
            env_var(&name, |read| read.map(<[u8]>::to_vec)),
            Some(value.into_bytes())
        );
        assert!(!env_var(c"WZ_HOST_SYNC_ENV_NEVER_SET", |value| value.is_some()));
    }

    /// A held lock is not taken by a try; once let go it is, and a lock moved after use still
    /// locks, which a pthread mutex would not promise.
    #[test]
    fn a_held_lock_refuses_a_try_and_a_moved_lock_still_locks() {
        let lock = RawLock::new();
        assert!(lock.try_lock(), "CONTROL: a free lock is taken");
        assert!(!lock.try_lock(), "a held lock is not");
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        let moved = Box::new(lock);
        assert!(moved.try_lock(), "taken again after it moved");
        // SAFETY: this thread holds it.
        unsafe { moved.unlock() };
    }

    /// A release with no sleeper counted frees the word, and a try takes it at once. Turned red by
    /// a release that hands a lock over with nobody to take it (the try is refused for good).
    #[test]
    fn an_uncontended_release_frees_the_word() {
        let lock = RawLock::new();
        lock.lock();
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
        assert!(lock.try_lock(), "a free lock is taken by a try");
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
    }

    /// A take of a handed word nobody awaits holds the lock and leaves the count of takes as it
    /// was, and a word not handed is not taken. Turned red by a take that moves the count, and so
    /// calls the system, with no thread waiting on it, or one that takes a held word.
    #[test]
    fn a_take_of_a_handed_word_nobody_awaits_wakes_nobody() {
        let lock = RawLock::new();
        lock.state.store(HANDED + SLEEPER, Ordering::SeqCst);
        assert_eq!(lock.take_handed(HANDED + SLEEPER), Ok(0));
        assert_eq!(lock.state.load(Ordering::SeqCst), LOCKED);
        assert_eq!(
            lock.taken.load(Ordering::SeqCst),
            0,
            "nobody awaited the take"
        );
        assert_eq!(
            lock.take_handed(LOCKED),
            Err(LOCKED),
            "a held word is not taken"
        );
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
    }

    /// A take of a handed word a note was left to is handed the note, taken out of the word it
    /// holds; the release then finds the word held alone and frees it. Turned red by a take that
    /// drops the note or leaves it in the word (`RawLock::take_handed`).
    #[test]
    fn a_take_of_a_handed_word_is_handed_its_notes() {
        let lock = RawLock::new();
        let noted = HANDED + SLEEPER + (0b1101 << NOTE_SHIFT);
        lock.state.store(noted, Ordering::SeqCst);
        assert_eq!(lock.noted(), 0b1101, "the note kept in the handed word");
        assert_eq!(
            lock.take_handed(noted),
            Ok(0b1101),
            "and handed to the take"
        );
        assert_eq!(lock.state.load(Ordering::SeqCst), LOCKED, "taken out of it");
        // SAFETY: this thread took the handed word.
        assert_eq!(unsafe { lock.unlock_noted() }, 0);
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
    }

    /// A note left to a held lock is kept in its word, past a spin and a look for waiters, and a
    /// release of the hold is handed it with the lock still held; a note left to a free lock takes
    /// it, unless it is left to a holder alone. Turned red by a leave that takes a held lock or notes a
    /// free one (`RawLock::leave`), one that takes or notes a free lock (`RawLock::leave_held`), a
    /// release that frees a word with a note in it (`RawLock::unlock_noted`), or a note read as a
    /// thread waiting (`RawLock::is_awaited`).
    #[test]
    fn a_note_left_to_a_held_lock_is_handed_to_its_release() {
        let lock = RawLock::new();
        assert!(!lock.leave_held(0b001), "a free lock has no holder");
        assert_eq!(
            lock.state.load(Ordering::SeqCst),
            UNLOCKED,
            "and stays free"
        );
        assert!(lock.leave(0b001), "a free lock is taken by the leave");
        assert!(lock.leave_held(0b100), "a held one keeps the note");
        assert_eq!(lock.noted(), 0b100);
        assert!(!lock.is_awaited(), "a note is no thread waiting");
        assert_eq!(lock.spin(), LOCKED + (0b100 << NOTE_SHIFT), "spun past");
        // SAFETY: this thread holds the lock, here and below.
        assert_eq!(
            unsafe { lock.unlock_noted() },
            0b100,
            "handed to the release"
        );
        assert!(!lock.try_lock(), "which keeps the lock held");
        assert!(!lock.leave(0b010));
        assert_eq!(
            unsafe { lock.take_notes() },
            0b010,
            "taken out under the hold"
        );
        assert_eq!(
            unsafe { lock.unlock_noted() },
            0,
            "a release with none left"
        );
        assert_eq!(
            lock.state.load(Ordering::SeqCst),
            UNLOCKED,
            "frees the word"
        );
    }

    /// A spin ends at once on a lock that is free or has a sleeper counted, and on one held with
    /// nobody asleep after its bound, answering the word as it read it. Turned red by a spin
    /// with no bound (the held read never ends).
    #[test]
    fn a_spin_reads_a_plain_hold_a_bounded_while_and_nothing_else() {
        let lock = RawLock::new();
        assert_eq!(lock.spin(), UNLOCKED);
        assert!(lock.try_lock(), "CONTROL: a free lock is taken");
        assert_eq!(
            lock.spin(),
            LOCKED,
            "a hold nobody lets go ends at the bound"
        );
        lock.state.store(LOCKED + SLEEPER, Ordering::SeqCst);
        assert_eq!(lock.spin(), LOCKED + SLEEPER);
        lock.state.store(LOCKED, Ordering::SeqCst);
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
    }

    /// The typed lock excludes and hands its value out.
    #[test]
    fn the_typed_mutex_answers_as_std_s_does() {
        let mut mutex = Mutex::new(3);
        *mutex.lock() += 1;
        assert!(mutex.try_lock().is_some());
        let held = mutex.lock();
        assert!(mutex.try_lock().is_none(), "held");
        drop(held);
        *mutex.get_mut() += 1;
        assert_eq!(mutex.into_inner(), 5);
    }

    /// A spawned thread runs its body, names itself by the number its spawn gave, which is not the
    /// caller's and not 0, and a join returns after it has run.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_spawned_thread_runs_under_its_own_number_and_join_waits() {
        let seen = Arc::new(AtomicUsize::new(0));
        let thread = {
            let seen = seen.clone();
            spawn_fn(move || seen.store(current_thread(), Ordering::SeqCst))
                .expect("a host gives a thread")
        };
        let id = thread.id();
        thread.join();
        assert_eq!(seen.load(Ordering::SeqCst), id);
        assert_ne!(id, current_thread(), "the thread is not the caller");
        assert_ne!(id, 0);
        assert_ne!(current_thread(), 0);
    }

    /// A name is the role, a dash and the number in two hexadecimal digits, NUL-ended, the role
    /// cut to fit 15 bytes. Turned red by a name that drops a digit, swaps the two, keeps a role
    /// past what fits, or writes no NUL after it.
    #[cfg(any(feature = "thread-names", feature = "std-thread"))]
    #[test]
    fn a_name_is_the_role_and_two_hexadecimal_digits_of_its_number() {
        fn ended(text: &[u8]) -> [u8; NAME_BYTES] {
            let mut name = [0u8; NAME_BYTES];
            name[..text.len()].copy_from_slice(text);
            name
        }
        let read = ThreadRole::new("zext-read");
        assert_eq!(read.name_of(0), ended(b"zext-read-00"));
        assert_eq!(read.name_of(0x2a), ended(b"zext-read-2a"));
        assert_eq!(read.name_of(0xff), ended(b"zext-read-ff"));
        let whole = ThreadRole::new("zext-stream");
        assert_eq!(whole.name_of(1), ended(b"zext-stream-01"), "cut nowhere");
        let long = ThreadRole::new("a-role-longer-than-fits");
        assert_eq!(long.name_of(7), ended(b"a-role-longe-07"));
    }

    /// The calling thread's name, read with the call Linux reads a name by.
    #[cfg(all(target_os = "linux", not(feature = "one-thread")))]
    fn own_name() -> [u8; 16] {
        let mut name = [0u8; 16];
        // SAFETY: the call writes at most 16 bytes, NUL-ended, into the buffer.
        unsafe { libc::prctl(libc::PR_GET_NAME, name.as_mut_ptr()) };
        name
    }

    /// The name the thread `spawn` starts reads for itself, joined before it is answered.
    #[cfg(all(target_os = "linux", not(feature = "one-thread")))]
    fn seen_on(
        spawn: impl FnOnce(Arc<Mutex<[u8; 16]>>) -> Result<Thread, ThreadRefused>,
    ) -> [u8; 16] {
        let seen = Arc::new(Mutex::new([0u8; 16]));
        spawn(seen.clone()).expect("a host gives a thread").join();
        let mut name = [0u8; 16];
        name.copy_from_slice(&*seen.lock());
        name
    }

    /// A thread of a role names itself by the role and its number before its body runs, and the
    /// role's next thread takes the next number; a thread spawned with no role keeps the name it
    /// was given. Read from the thread itself with the call Linux reads a name by. Turned red by a
    /// spawn that names no thread, names it after the body ran, a role that hands one number
    /// twice, or a thread with no role named.
    #[cfg(all(
        target_os = "linux",
        not(feature = "one-thread"),
        feature = "thread-names"
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the interpreter names a new thread none, where Linux has it keep its maker's"
    )]
    fn a_thread_of_a_role_is_named_by_the_role_and_its_number_before_its_body_runs() {
        static ROLE: ThreadRole = ThreadRole::new("zext-test");
        let of_role = || seen_on(|seen| spawn_as(&ROLE, move || *seen.lock() = own_name()));
        let first = of_role();
        let second = of_role();
        assert_eq!(&first[..13], b"zext-test-00\0");
        assert_eq!(&second[..13], b"zext-test-01\0");
        assert_eq!(
            seen_on(|seen| spawn_fn(move || *seen.lock() = own_name())),
            own_name(),
            "a thread of no role keeps its maker's name"
        );
    }

    /// Without `thread-names` a thread of a role keeps its maker's name, as a task zenoh-pico
    /// starts does, and a role holds nothing a library would link where no thread of `std`'s takes
    /// its name. Turned red by a spawn that names its thread in that build, or a role that keeps its
    /// name there.
    #[cfg(all(
        target_os = "linux",
        not(feature = "one-thread"),
        not(feature = "thread-names")
    ))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the interpreter names a new thread none, where Linux has it keep its maker's"
    )]
    fn a_thread_of_a_role_keeps_its_makers_name_without_thread_names() {
        static ROLE: ThreadRole = ThreadRole::new("zext-test");
        #[cfg(not(feature = "std-thread"))]
        assert_eq!(core::mem::size_of::<ThreadRole>(), 0);
        assert_eq!(
            seen_on(|seen| spawn_as(&ROLE, move || *seen.lock() = own_name())),
            own_name()
        );
    }

    /// An owner's storage of a record and what its give-back saw: how many times it ran, and on
    /// which thread. The record is the first field, so the give-back reaches its owner from it.
    #[repr(C)]
    pub(super) struct Owned {
        pub(super) record: ThreadRecord,
        given: AtomicUsize,
        on: AtomicUsize,
    }

    impl Owned {
        pub(super) fn new() -> Box<Self> {
            Box::new(Self {
                record: ThreadRecord::new(),
                given: AtomicUsize::new(0),
                on: AtomicUsize::new(0),
            })
        }

        /// The record, named by a pointer to the whole owner: the give-back reaches the owner
        /// back from it, which a pointer made from the field alone does not reach.
        pub(super) fn record(&self) -> NonNull<ThreadRecord> {
            NonNull::from(self).cast::<ThreadRecord>()
        }

        /// How many times the give-back ran, and the thread it ran on last.
        pub(super) fn given(&self) -> (usize, usize) {
            (
                self.given.load(Ordering::SeqCst),
                self.on.load(Ordering::SeqCst),
            )
        }
    }

    /// The give-back of an [`Owned`]'s record: counted, with the thread it ran on.
    pub(super) unsafe fn owned_given_back(record: NonNull<ThreadRecord>) {
        // SAFETY: the record is the first field of an `Owned` its test keeps past the give-back.
        let owned = unsafe { record.cast::<Owned>().as_ref() };
        owned.on.store(current_thread(), Ordering::SeqCst);
        owned.given.fetch_add(1, Ordering::SeqCst);
    }

    /// A spawn the system gives no thread drops its body, and leaves its record free as it was
    /// handed, with nothing given back, as no end held it. Turned red by a refused spawn that keeps
    /// the body, leaves the record held, or runs the give-back.
    #[test]
    fn a_spawn_the_system_refuses_leaves_its_record_free_and_gives_nothing_back() {
        fn refused(_record: NonNull<ThreadRecord>) -> Option<Thread> {
            None
        }
        let owned = Owned::new();
        let witness = Arc::new(());
        let body = {
            let witness = witness.clone();
            move || drop(witness)
        };
        // SAFETY: the record is free and the box outlives the call.
        let thread = unsafe { spawn_in(owned.record(), Some(owned_given_back), body, refused) };
        assert!(thread.is_none());
        assert_eq!(Arc::strong_count(&witness), 1, "the body was dropped");
        assert!(
            owned.record.is_free(),
            "the record is free as it was handed"
        );
        assert_eq!(owned.given().0, 0, "nothing was given back");
    }

    /// A thread whose record lies in the heap takes one block for it, which its join gives back.
    /// Turned red by a record that takes no block (laid elsewhere) or one never given back.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_heap_record_is_one_block_its_last_end_gives_back() {
        let counted = allocations_and_releases(|| {
            spawn_fn(|| ()).expect("a host gives a thread").join();
        });
        assert_eq!(counted, (1, 1), "one block taken and given back");
    }

    /// A heap with no room for a thread's record starts no thread and says it was the heap, the
    /// body dropped. Turned red by the two refusals answered as one, or the body kept.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_heap_with_no_room_for_a_record_is_told_from_a_system_with_no_thread() {
        let witness = Arc::new(());
        let held = witness.clone();
        let refused = refused_past(0, || spawn_fn(move || drop(held)));
        assert_eq!(refused.err(), Some(ThreadRefused::NoRoom));
        assert_eq!(Arc::strong_count(&witness), 1, "the body was dropped");
    }

    /// A body as large as the room reaches its thread whole: every byte it was made with. Turned
    /// red by a room that keeps less than `BODY_BYTES` or a move that copies less.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_body_as_large_as_the_room_reaches_its_thread_whole() {
        const FILL: usize = BODY_BYTES - core::mem::size_of::<usize>();
        let mut bytes = [0u8; FILL];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = i as u8 + 1;
        }
        let seen = Arc::new(AtomicUsize::new(0));
        let thread = {
            let seen = seen.clone();
            spawn_fn(move || {
                let sum = bytes.iter().map(|byte| usize::from(*byte)).sum();
                seen.store(sum, Ordering::SeqCst);
            })
        }
        .expect("a host gives a thread");
        thread.join();
        assert_eq!(seen.load(Ordering::SeqCst), FILL * (FILL + 1) / 2);
    }

    /// A lock, a condition variable and a reader-writer lock made, each taken for the first time,
    /// tried, waited on with a timeout and notified: what a value made after a session opened does
    /// with its own.
    macro_rules! first_use {
        ($mutex:ident, $condvar:ident, $rwlock:ident) => {
            || {
                let mutex = $mutex::new(0_u32);
                let condvar = $condvar::new();
                *mutex.lock() += 1;
                drop(mutex.try_lock());
                let (guard, _) = condvar.wait_timeout_ms(mutex.lock(), 1);
                drop(guard);
                condvar.notify_one();
                condvar.notify_all();
                let rwlock = $rwlock::new(0_u32);
                *rwlock.write() += 1;
                let (first, second) = (rwlock.read(), rwlock.read());
                assert_eq!(*first + *second, 2);
            }
        };
    }

    /// Every allocation of the calling thread while `run` runs, counted.
    fn allocations(run: impl FnOnce()) -> usize {
        allocations_and_releases(run).0
    }

    /// Every allocation and every release of the calling thread while `run` runs, counted.
    fn allocations_and_releases(run: impl FnOnce()) -> (usize, usize) {
        COUNTING.with(|count| count.set(Some(0)));
        RELEASING.with(|count| count.set(Some(0)));
        run();
        (
            COUNTING.with(|count| count.take()).unwrap_or(0),
            RELEASING.with(|count| count.take()).unwrap_or(0),
        )
    }

    std::thread_local! {
        static COUNTING: core::cell::Cell<Option<usize>> = const { core::cell::Cell::new(None) };
        static RELEASING: core::cell::Cell<Option<usize>> = const { core::cell::Cell::new(None) };
        static GIVEN: core::cell::Cell<Option<usize>> = const { core::cell::Cell::new(None) };
    }

    /// `run`'s answer, the first `given` allocations the calling thread asks for while it runs
    /// given and every later one refused, as a heap that fills up does.
    #[cfg(any(not(feature = "one-thread"), feature = "thread-attributes"))]
    pub(crate) fn refused_past<R>(given: usize, run: impl FnOnce() -> R) -> R {
        GIVEN.with(|left| left.set(Some(given)));
        let answer = run();
        GIVEN.with(|left| left.set(None));
        answer
    }

    /// The test binary's allocator: the system's, counting on a thread that asked
    /// ([`allocations`]) and refusing one that asked ([`refused_past`]).
    struct Counting;

    // SAFETY: every call is the system allocator's; the count is a thread's own cell.
    unsafe impl std::alloc::GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
            let _ = COUNTING.try_with(|count| {
                if let Some(seen) = count.get() {
                    count.set(Some(seen.saturating_add(1)));
                }
            });
            match GIVEN.try_with(core::cell::Cell::get) {
                Ok(Some(0)) => return core::ptr::null_mut(),
                Ok(Some(given)) => {
                    let _ = GIVEN.try_with(|left| left.set(Some(given - 1)));
                }
                _ => {}
            }
            // SAFETY: the caller's.
            unsafe { std::alloc::System.alloc(layout) }
        }

        unsafe fn dealloc(&self, at: *mut u8, layout: std::alloc::Layout) {
            let _ = RELEASING.try_with(|count| {
                if let Some(seen) = count.get() {
                    count.set(Some(seen.saturating_add(1)));
                }
            });
            // SAFETY: the caller's.
            unsafe { std::alloc::System.dealloc(at, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    /// The crate's lock, condition variable and reader-writer lock take no memory when first
    /// taken, waited on or notified, on every host.
    ///
    /// # Control
    ///
    /// A lock that boxed a system object on its first take (`std`'s on macOS) counts an
    /// allocation; the box the control makes is counted.
    #[test]
    fn the_locks_take_no_memory_when_first_taken() {
        assert_eq!(
            allocations(first_use!(Mutex, Condvar, RwLock)),
            0,
            "the locks live in their own bytes"
        );
        let control = allocations(|| drop(core::hint::black_box(Box::new(1_u64))));
        assert_eq!(control, 1, "the allocator counts");
    }

    /// The host's locks in their form of one thread (`one-thread`), one module so a run names
    /// them by its path (`tests::one_thread::`).
    #[cfg(feature = "one-thread")]
    mod one_thread {
        use super::*;

        /// In a build of one thread the host's lock, which the typed forms take, is the flag. Turned red, at build, by a build of one thread whose host's lock is the
        /// word its waiters sleep on.
        #[test]
        fn the_hosts_lock_of_a_build_of_one_thread_is_the_flag() {
            let lock: Flag = HostLock::new();
            lock.lock();
            assert!(!lock.try_lock(), "a held lock refuses a try");
            // SAFETY: this thread holds it.
            unsafe { lock.unlock() };
        }

        /// In a build of one thread no notification can reach a waiter: a notification leaves the
        /// word as it was, and a timed wait lets the lock go, sleeps out its deadline, answers that no
        /// notification came and holds the lock again. Turned red by a timed wait that returns before
        /// its deadline, answers notified, or returns with the lock let go.
        #[test]
        fn a_one_thread_condvar_wait_sleeps_out_its_deadline_unnotified() {
            let lock = HostLock::new();
            let condvar = RawCondvar::new();
            condvar.notify_all();
            condvar.notify_one();
            assert_eq!(
                condvar.epoch.load(Ordering::SeqCst),
                0,
                "a notification moves nothing"
            );
            lock.lock();
            let deadline = monotonic_ns().saturating_add(20_000_000);
            // SAFETY: this thread holds the lock.
            let notified = unsafe { condvar.wait_until(&lock, deadline) };
            assert!(!notified, "no notification comes in a build of one thread");
            assert!(monotonic_ns() >= deadline, "the wait ran to its deadline");
            assert!(!lock.try_lock(), "the wait holds the lock again");
            // SAFETY: this thread holds it.
            unsafe { lock.unlock() };
            // A deadline already past answers at once, with the lock held again.
            lock.lock();
            // SAFETY: this thread holds the lock.
            assert!(!unsafe { condvar.wait_until(&lock, 0) });
            assert!(!lock.try_lock(), "held again after a past deadline");
            // SAFETY: this thread holds it.
            unsafe { lock.unlock() };
        }

        /// In a build of one thread no thread is started: a spawn is refused and its body dropped
        /// unrun. Turned red by a spawn that starts the thread its locks cannot keep out.
        #[test]
        fn a_one_thread_build_refuses_a_thread_and_drops_its_body() {
            let witness = std::sync::Arc::new(());
            let held = witness.clone();
            assert_eq!(
                spawn_fn(move || drop(held)).err(),
                Some(ThreadRefused::NoThread),
                "a build of one thread starts no thread"
            );
            assert_eq!(
                std::sync::Arc::strong_count(&witness),
                1,
                "the refused body was dropped here"
            );
        }
    }
}

/// The locks a build of one thread keeps for the threads of the program that uses the library, under
/// every schedule of two of them the model checker searches.
#[cfg(all(test, any(unix, windows), feature = "model", feature = "one-thread"))]
mod one_thread_models {
    use super::{in_place, RawLock};
    use crate::model::{check, scope};

    /// A flag two threads take, which keeps neither out, is a fault the search finds: the lock a
    /// place the program's threads reach must not be. Turned red by a take of the flag that lets no
    /// other thread run while it is held, on which every search of such a place passes.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a lock of a build of one thread is taken while it is held")]
    fn a_flag_two_threads_take_is_refused() {
        check(|| {
            let count = in_place::Mutex::new(0_u32);
            scope(|threads| {
                threads.spawn(|| *count.lock() += 1);
                *count.lock() += 1;
            });
        });
    }

    /// A condition variable over the lock of threads is notified in a build of one thread: a wait
    /// answers what another thread told it. Turned red by a wait that keys on the build in place of
    /// the lock it is over, which sleeps the model's clock on in place of being told.
    #[test]
    fn a_condvar_over_the_threads_lock_is_notified() {
        check(|| {
            let told: in_place::Mutex<bool, RawLock> =
                in_place::Mutex::const_new(RawLock::new(), false);
            let changed: in_place::Condvar<RawLock> = in_place::Condvar::over();
            scope(|threads| {
                threads.spawn(|| {
                    *told.lock() = true;
                    changed.notify_all();
                });
                let asked_ns = crate::model::now_ns();
                let mut heard = told.lock();
                while !*heard {
                    heard = changed.wait(heard);
                }
                assert_eq!(
                    crate::model::now_ns(),
                    asked_ns,
                    "a notification ends the wait, no time does"
                );
            });
        });
    }
}

/// The host's lock, condition variable, parker and threads between threads, under every schedule of
/// them the model checker searches.
#[cfg(all(
    test,
    any(unix, windows),
    feature = "model",
    not(feature = "one-thread")
))]
mod models {
    use super::tests::{owned_given_back, Owned};
    use super::*;

    use core::sync::atomic::AtomicBool;
    use std::vec::Vec;

    use crate::model::{check, scope};

    /// A hold is awaited once a thread sleeps on it, as a typed lock's guard reads it, and not
    /// before; a lock of one thread never is. Turned red by a read that answers the trait's own
    /// (`true` with nobody there) or one that never sees the sleeper.
    #[test]
    fn a_hold_is_awaited_once_a_thread_sleeps_on_it() {
        check(|| {
            let lock = Mutex::new(0_u32);
            let held = lock.lock();
            assert!(
                !in_place::MutexGuard::is_awaited(&held),
                "CONTROL: taken with no waiter"
            );
            scope(|threads| {
                threads.spawn(|| *lock.lock() += 1);
                until_the_others_sleep();
                assert!(in_place::MutexGuard::is_awaited(&held));
                drop(held);
            });
            let held = lock.lock();
            assert_eq!(*held, 1);
            assert!(!in_place::MutexGuard::is_awaited(&held));
        });
    }

    /// A timed take of a lock held past its wait is refused at its deadline, and counts itself out
    /// of the word as it gives up: the word is held with no sleeper, and the release frees it.
    /// Turned red by a timed take that never ends (no deadline given to its sleep: a deadlock), or
    /// one that leaves its count in the word, so the release hands the lock to nobody and a try
    /// after it is refused.
    #[test]
    fn a_timed_take_of_a_lock_held_past_its_wait_is_refused_and_counts_itself_out() {
        check(|| {
            let lock = RawLock::new();
            lock.lock();
            let from = monotonic_ns();
            let taken = scope(|threads| threads.spawn(|| lock.try_lock_for(20_000_000)).join());
            assert!(!taken, "the take is refused");
            assert_eq!(monotonic_ns() - from, 20_000_000, "at its deadline");
            assert_eq!(
                lock.state.load(Ordering::SeqCst),
                LOCKED,
                "held, with nobody counted"
            );
            // SAFETY: this thread holds it.
            unsafe { lock.unlock() };
            assert!(lock.try_lock(), "the release freed the word");
            // SAFETY: this thread holds it.
            unsafe { lock.unlock() };
        });
    }

    /// A release that finds a sleeper counted hands the lock to it: the word stays taken, so the
    /// releaser's try just after its release is refused, and the word is free once the sleeper lets
    /// it go. A timed take that sleeps is in the same line. Turned red by a release that frees a
    /// word with a sleeper counted (the releaser's try takes the lock ahead of the sleeper), or a
    /// timed take that only tries.
    #[test]
    fn a_contended_release_hands_the_lock_to_its_sleeper() {
        for timed in [false, true] {
            check(move || {
                let lock = RawLock::new();
                lock.lock();
                scope(|threads| {
                    threads.spawn(|| {
                        if timed {
                            assert!(lock.try_lock_for(5_000_000_000), "handed within its wait");
                        } else {
                            lock.lock();
                        }
                        // Held until every other thread waits, so the try below is of a held lock.
                        until_the_others_sleep();
                        // SAFETY: this thread holds it.
                        unsafe { lock.unlock() };
                    });
                    until_the_others_sleep();
                    assert_eq!(
                        lock.state.load(Ordering::SeqCst),
                        LOCKED + SLEEPER,
                        "the sleeper counted itself"
                    );
                    // SAFETY: this thread holds it.
                    unsafe { lock.unlock() };
                    assert!(
                        !lock.try_lock(),
                        "the released lock went to its sleeper, not back to its releaser"
                    );
                });
                assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
            });
        }
    }

    /// A holder that lets the lock go and takes it again at once, with a thread asleep on it, takes
    /// it only after that thread has held it: the order the session's calls are served in beside a
    /// read task that takes the session's lock in a loop. Where it finds the lock handed and not yet
    /// taken, it marks the word awaited and is woken by the sleeper's take. Turned red by a release
    /// that frees a word with a sleeper counted (the holder takes it again first), or a thread that
    /// takes a word handed to another.
    #[test]
    fn a_holder_that_takes_again_at_once_waits_behind_its_sleeper() {
        static AWAITED_A_TAKE: AtomicBool = AtomicBool::new(false);
        check(|| {
            let lock = RawLock::new();
            let order = Mutex::new(Vec::new());
            let hold_as = |who: &'static str| {
                lock.lock();
                order.lock().push(who);
                // SAFETY: this thread holds it.
                unsafe { lock.unlock() };
            };
            lock.lock();
            scope(|threads| {
                threads.spawn(|| hold_as("sleeper"));
                until_the_others_sleep();
                // SAFETY: this thread holds it.
                unsafe { lock.unlock() };
                hold_as("holder");
            });
            assert_eq!(*order.lock(), ["sleeper", "holder"]);
            assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
            if lock.taken.load(Ordering::SeqCst) != 0 {
                AWAITED_A_TAKE.store(true, Ordering::SeqCst);
            }
        });
        assert!(
            AWAITED_A_TAKE.load(Ordering::SeqCst),
            "a schedule found the lock handed and awaited its take"
        );
    }

    /// A thread that came while the lock was handed takes it before the one it was handed to takes it
    /// again, though that one lets go and takes it at once, and a timed take that came so does or
    /// counts itself out: in every schedule. Turned red by a thread that awaits the take uncounted,
    /// whom the taker, finding nobody counted, takes the lock again before, or by one that gives up
    /// counted in the word, which is then handed to nobody.
    #[test]
    fn a_thread_that_came_while_the_lock_was_handed_is_not_passed_by_its_taker() {
        static CAME_SO: AtomicBool = AtomicBool::new(false);
        for wait_ns in [None, Some(5_000_000_000), Some(0), Some(1)] {
            check(move || {
                let lock = RawLock::new();
                let order = Mutex::new(Vec::new());
                let let_go_as = |who: &'static str| {
                    order.lock().push(who);
                    // SAFETY: the calling thread took it before the call.
                    unsafe { lock.unlock() };
                };
                lock.lock();
                let (came, took) = scope(|threads| {
                    let taker = threads.spawn(|| {
                        lock.lock();
                        let came = lock.taken.load(Ordering::SeqCst) != 0;
                        let_go_as("given");
                        lock.lock();
                        let_go_as("again");
                        came
                    });
                    until_the_others_sleep();
                    // SAFETY: this thread holds it.
                    unsafe { lock.unlock() };
                    let took = match wait_ns {
                        None => {
                            lock.lock();
                            true
                        }
                        Some(wait_ns) => lock.try_lock_for(wait_ns),
                    };
                    if took {
                        let_go_as("came");
                    }
                    (taker.join(), took)
                });
                assert!(took || wait_ns.is_some_and(|wait_ns| wait_ns < 2));
                if came && took {
                    CAME_SO.store(true, Ordering::SeqCst);
                    assert_eq!(*order.lock(), ["given", "came", "again"]);
                }
                assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
            });
            if wait_ns != Some(0) {
                assert!(
                    CAME_SO.swap(false, Ordering::SeqCst),
                    "CONTROL: a schedule has it come so"
                );
            }
        }
    }

    /// A timed take is answered at its deadline though the lock was handed to a thread the host keeps
    /// off its processors: it takes the lock nobody has, and the thread given it and one that came while it
    /// was handed take it after. The thread given it stands still past the deadline after each number of
    /// the points it passes. CONTROL: some order has it stand still between the hand-over and its take.
    /// Turned red by a timed take that waits for the take of the thread given the lock
    /// (`RawLock::lock_contended`), or one that takes the handed word and leaves the others asleep.
    #[test]
    fn a_timed_take_ends_at_its_deadline_though_the_thread_given_the_lock_stands_still() {
        use crate::model::{in_one_order, simulate, stand_back_after, stood_back};
        const WAIT_NS: u64 = 10_000_000;
        static STOOD: AtomicBool = AtomicBool::new(false);
        static TOOK_LATE: AtomicBool = AtomicBool::new(false);
        for points in 0.. {
            simulate(move || {
                in_one_order();
                let lock = RawLock::new();
                let takes = Mutex::new(0);
                let let_go = || {
                    *takes.lock() += 1;
                    // SAFETY: the calling thread took it before the call.
                    unsafe { lock.unlock() };
                };
                lock.lock();
                let (stood, waited_ns, took) = scope(|threads| {
                    let given = threads.spawn(|| {
                        stand_back_after(points, 100 * WAIT_NS);
                        lock.lock();
                        let_go();
                        stood_back()
                    });
                    until_the_others_sleep();
                    // SAFETY: this thread holds it.
                    unsafe { lock.unlock() };
                    threads.spawn(|| {
                        lock.lock();
                        let_go();
                    });
                    let handed = || lock.state.load(Ordering::SeqCst) & HANDED != 0;
                    let from = monotonic_ns();
                    let took = lock.try_lock_for(WAIT_NS);
                    let waited_ns = monotonic_ns() - from;
                    assert!(took || !handed(), "{points}: nobody has a lock handed");
                    if took {
                        let_go();
                    }
                    (given.join(), waited_ns, took)
                });
                assert!(waited_ns <= WAIT_NS, "{points}: {waited_ns} ns");
                assert_eq!(*takes.lock(), 2 + u32::from(took), "{points}: each once");
                assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED, "{points}");
                STOOD.store(stood, Ordering::SeqCst);
                TOOK_LATE.fetch_or(took && waited_ns == WAIT_NS, Ordering::SeqCst);
            });
            if !STOOD.load(Ordering::SeqCst) {
                break;
            }
        }
        assert!(
            TOOK_LATE.load(Ordering::SeqCst),
            "CONTROL: the thread given the lock stood still with it"
        );
    }

    /// Threads that take the lock beside one another, some for a while alone, all get through, one at a
    /// time, and leave it free. Turned red by a release that hands the lock to threads that all sleep on
    /// a take made before it, or to none (a deadlock).
    #[test]
    fn takers_beside_one_another_all_get_through() {
        check(|| {
            let lock = Mutex::new(0_u32);
            let made = scope(|threads| {
                let twice = || {
                    *lock.lock() += 1;
                    *lock.lock() += 1;
                    2
                };
                let timed = || {
                    let add = |mut held: MutexGuard<'_, u32>| *held += 1;
                    let taken = [0, 1].map(|wait_ns| lock.try_lock_for(wait_ns).map(add));
                    taken.iter().flatten().count() as u32
                };
                let others = [threads.spawn(twice), threads.spawn(timed)];
                twice() + others.map(|thread| thread.join()).iter().sum::<u32>()
            });
            assert_eq!(lock.try_lock().map(|held| *held), Some(made));
        });
    }

    /// A notification with no thread waiting leaves the word as it was, and so calls nothing; a
    /// waiter marks the word, and the notification that finds the mark moves the count, clears the
    /// mark and ends the wait. Turned red by a notification that skips a marked word or a waiter
    /// that sleeps unmarked (the wait runs to its deadline and reads as not notified).
    #[test]
    fn a_notification_moves_the_word_only_when_a_thread_waits() {
        check(|| {
            let lock = RawLock::new();
            let changed = RawCondvar::new();
            changed.notify_one();
            changed.notify_all();
            assert_eq!(
                changed.epoch.load(Ordering::SeqCst),
                0,
                "no waiter, nothing moved"
            );
            scope(|threads| {
                threads.spawn(|| {
                    until_the_others_sleep();
                    assert_ne!(
                        changed.epoch.load(Ordering::SeqCst) & WAITERS,
                        0,
                        "the waiter marked the word"
                    );
                    changed.notify_one();
                });
                lock.lock();
                let deadline = monotonic_ns() + 5_000_000_000;
                // SAFETY: this thread holds the lock around the wait and after it.
                let notified = unsafe { changed.wait_until(&lock, deadline) };
                assert!(notified, "the notification ended the wait");
                // SAFETY: as above.
                unsafe { lock.unlock() };
            });
            assert_eq!(
                changed.epoch.load(Ordering::SeqCst),
                2,
                "moved once, the mark cleared"
            );
        });
    }

    /// A wake ends a timed wait as it comes, one that comes first is kept for the next wait, and it
    /// is taken by it: the wait after that runs to its deadline. Turned red by a park that misses a
    /// wake given while it sleeps, or a wake not taken by the park it ends.
    #[test]
    fn a_wake_ends_a_timed_wait_and_is_taken_by_it() {
        check(|| {
            let parker = Parker::new();
            let from = monotonic_ns();
            scope(|threads| {
                threads.spawn(|| parker.unpark());
                assert!(parker.park_timeout_ns(5_000_000_000), "the wake came");
            });
            assert_eq!(monotonic_ns(), from, "before any time passed");
            assert!(!parker.park_timeout_ns(10_000_000), "and was taken");
            assert_eq!(monotonic_ns() - from, 10_000_000);
        });
    }

    /// A thread reads as running while its body runs and as finished once it has returned, before
    /// it is joined. Turned red by a word never set, or set before the body ran.
    #[test]
    fn a_thread_reads_as_finished_only_once_its_body_has_returned() {
        check(|| {
            let thread = spawn_fn(|| sleep_ms(2)).expect("a thread of the model");
            until_the_others_sleep();
            assert!(!thread.is_finished(), "the body still runs");
            sleep_ms(2);
            assert!(thread.is_finished(), "the body has returned");
            thread.join();
        });
    }

    /// A joined thread's record is given back once, by the join, before it returns, and is taken
    /// again; with no give-back it reads as free after the join. CONTROL: both ends hold it while
    /// the thread runs. Turned red by a give-back the thread's end runs while the handle holds the
    /// record, or one that runs twice.
    #[test]
    fn a_joined_thread_gives_its_record_back_before_the_join_returns() {
        check(|| {
            let owned = Owned::new();
            // SAFETY: the record is free and the box outlives the thread, which is joined below.
            let thread =
                unsafe { spawn_on(owned.record(), Some(owned_given_back), || sleep_ms(1)) }
                    .expect("a thread of the model");
            assert!(!owned.record.is_free(), "CONTROL: both ends hold it");
            thread.join();
            assert_eq!(
                owned.given(),
                (1, current_thread()),
                "given back once, by the join"
            );
            assert!(owned.record.is_free());
            // SAFETY: as above.
            let again = unsafe { spawn_on(owned.record(), None, || ()) }
                .expect("a record given back is taken again");
            again.join();
            assert!(
                owned.record.is_free(),
                "free after the join, with no give-back"
            );
            assert_eq!(owned.given().0, 1, "no give-back ran for the second");
        });
    }

    /// A dropped thread's record is given back once, by the last of its two ends: a thread dropped
    /// while its body runs keeps it until the body returns, one that ended before gives it back at
    /// the drop, on the dropping thread, and one whose end and drop race has it given back by one of
    /// them. Turned red by an end that gives the record back while the other holds it, or two ends
    /// that each leave it to the other.
    #[test]
    fn a_dropped_threads_record_is_given_back_by_the_last_of_its_ends() {
        let start = |body: fn()| {
            let owned = Owned::new();
            // SAFETY: the record is free and the box outlives the give-back, which has run by the
            // time every thread of the run has ended.
            let thread = unsafe { spawn_on(owned.record(), Some(owned_given_back), body) }
                .expect("a thread of the model");
            (owned, thread)
        };
        check(move || {
            let (owned, thread) = start(|| sleep_ms(1));
            let id = thread.id();
            drop(thread);
            assert_eq!(owned.given().0, 0, "the thread still holds it");
            sleep_ms(2);
            assert_eq!(owned.given(), (1, id), "given back by the thread's end");
        });
        check(move || {
            let (owned, thread) = start(|| ());
            until_the_others_sleep();
            assert_eq!(
                // The latest store: a load may read an older one, as a sleep orders nothing.
                owned.record.holders.fetch_or(0, Ordering::SeqCst),
                HELD_BY_HANDLE,
                "the thread let go of its record"
            );
            assert_eq!(owned.given().0, 0, "the handle still holds it");
            drop(thread);
            assert_eq!(
                owned.given(),
                (1, current_thread()),
                "given back by the drop, at once"
            );
        });
        check(move || {
            let (owned, thread) = start(|| ());
            drop(thread);
            until_the_others_sleep();
            assert_eq!(owned.given().0, 1, "given back once");
        });
    }
}

/// The lock handed over between threads, read by the interpreter alone (the `miri` lane), which
/// runs its threads one at a time by a seeded order and tells an access two of them make with nothing
/// between them: a fact of the memory the model checker, whose word orders a lock's holders by
/// the orderings it is told, does not see. Clippy compiles it too, so it is kept.
#[cfg(all(test, any(unix, windows), not(feature = "one-thread")))]
#[cfg(any(miri, clippy))]
mod interpreted {
    use super::*;

    /// A value written by a holder, by the sleeper its release hands the lock to and by the holder
    /// again: each write is ordered after the one before. Turned red by a release or a take of a
    /// handed word that orders nothing (two writes that race).
    #[test]
    fn a_lock_handed_to_its_sleeper_and_taken_again_orders_every_write() {
        let value = Mutex::new(0_u32);
        std::thread::scope(|threads| {
            let mut held = value.lock();
            *held += 1;
            threads.spawn(|| *value.lock() += 1);
            while !in_place::MutexGuard::is_awaited(&held) {
                std::thread::yield_now();
            }
            drop(held);
            *value.lock() += 1;
        });
        assert_eq!(*value.lock(), 3);
    }
}
