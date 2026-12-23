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
//! [`RawCondvar`] has no other thread to notify it, so a notification does nothing and a timed wait
//! sleeps out its deadline; and [`spawn_fn`] refuses every thread.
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
// A thread's record without deadlines, and the tests that start threads.
#[cfg(all(
    any(unix, windows),
    any(
        not(feature = "thread-deadlines"),
        all(test, not(feature = "one-thread"))
    )
))]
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
/// [`RawLock`]'s word, its third bit, set only beside [`HANDED`]: a thread that came while the
/// lock was handed sleeps on the lock's `taken` count, so the sleeper's take wakes it there.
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
const SLEEPER: u32 = 64;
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
/// A thread that finds the lock handed neither takes it nor counts itself in: it marks the word
/// awaited and sleeps on `taken`, which the sleeper's take of a marked word moves and wakes. A
/// thread counted in a handed word would sleep on a value that comes back once the hand-over is
/// taken and the lock handed again, after a release whose one wake found it not yet asleep, and
/// then no release is left to wake it; one asleep on `state` uncounted could take the wake a
/// release meant for a counted sleeper.
///
/// A thread that finds the lock held or handed may leave its holder a note in the same word
/// ([`NotedRawMutex::leave`]): the release's exchange from held to free fails on it, and the
/// holder takes the note out instead and makes it; a sleeper that takes a handed word takes the
/// notes left to it with it.
#[cfg(any(unix, windows))]
pub struct RawLock {
    state: AtomicU32,
    /// How many handed words a sleeper took while a thread awaited the take, wrapping: the value
    /// a thread that finds the lock handed sleeps on, so the take it waits for always changes it.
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
            debug_assert!(
                notes == Some(0),
                "a lock a note was left to is taken by `NotedRawMutex::lock_noted`"
            );
        }
    }

    /// [`Self::lock`] for no longer than `wait_ns`: whether the lock was taken. A thread that waits
    /// is in the lock's line as one that takes it does, so a release that comes within the wait
    /// hands it the lock however soon the holder takes it again; one whose time runs out counts
    /// itself out and is handed nothing. As POSIX's `pthread_mutex_timedlock`.
    #[inline(never)]
    pub fn try_lock_for(&self, wait_ns: u64) -> bool {
        preempt();
        if self.take_free() {
            return true;
        }
        let notes = self.lock_contended(Some(monotonic_ns().saturating_add(wait_ns)));
        debug_assert!(
            notes.is_none_or(|notes| notes == 0),
            "a lock a note was left to is taken by `NotedRawMutex::lock_noted`"
        );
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

    /// The lock was held when it was tried: spin a little while its holder has it and nobody
    /// sleeps on it, then take it if it came free, or count this thread in the word and sleep until
    /// a release hands it the lock; while it is handed to a sleeper, wait for that sleeper's take
    /// first. Out of line, so a take inlines its exchange alone. The notes left to a handed word
    /// are answered, taken out with it. A take with a deadline (on [`monotonic_ns`]) that comes
    /// before the lock does counts itself out of the word and answers `None`; one with none
    /// always takes the lock.
    #[cold]
    #[inline(never)]
    fn lock_contended(&self, deadline_ns: Option<u64>) -> Option<u8> {
        let passed = || deadline_ns.is_some_and(|at| monotonic_ns() >= at);
        let mut state = self.spin();
        // Take a free word, or count this thread in one that is held. A thread is counted only in
        // a held word, so a count above zero always finds the lock taken by someone, whom its
        // release makes hand it over, and every value a counted thread sleeps on is a held one.
        loop {
            if state & HANDED != 0 {
                if passed() {
                    return None;
                }
                state = self.await_take(state, deadline_ns);
                continue;
            }
            let next = if state == UNLOCKED {
                LOCKED
            } else {
                state + SLEEPER
            };
            match self.mark(state, next, Ordering::Acquire) {
                Ok(_) if state == UNLOCKED => return Some(0),
                Ok(_) => {
                    state = next;
                    break;
                }
                Err(now) => state = now,
            }
        }
        // Asleep until a release hands the lock over. Only a thread that comes back from its
        // sleep takes a handed word, and it counts itself out as it takes it. One whose deadline
        // came counts itself out of a word that is not handed: a release that handed it the lock
        // first fails that exchange, and the lock is taken after all.
        loop {
            sys::wait(&self.state, state, deadline_ns);
            match self.take_handed(self.state.load(Ordering::Relaxed)) {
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
                    Err(now) => state = now,
                }
            }
        }
    }

    /// The word, as `state` read it, is handed to a sleeper: mark it awaited and sleep on
    /// `taken` until that sleeper's take moves it, or until `deadline_ns`, then answer the word
    /// as read again. A word no longer handed is answered as it is.
    fn await_take(&self, mut state: u32, deadline_ns: Option<u64>) -> u32 {
        let taken = self.taken.load(Ordering::Relaxed);
        while state & HANDED != 0 {
            // Written even on a word another thread has marked: this exchange, read by the take's
            // acquire, is what puts the read of `taken` above before the take moves it, so the
            // wait below either sees the move or is woken by it.
            match self.mark(state, state | AWAITED, Ordering::Release) {
                Ok(_) => {
                    sys::wait(&self.taken, taken, deadline_ns);
                    return self.state.load(Ordering::Relaxed);
                }
                Err(now) => state = now,
            }
        }
        state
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
// held (`RawLock::leave`), so a free word keeps none and a take of one is handed none; it leaves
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
    fn leave(&self, notes: u8) -> bool {
        RawLock::leave(self, notes)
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

/// A condition variable of one word, waited on with a [`HostLock`] held.
///
/// The word counts the notifications that found a thread waiting, and its low bit says whether
/// one waits. A waiter sets the bit with the lock held and sleeps while the word reads what it
/// left; a notification with the bit clear touches nothing, and one with the bit set moves the
/// count, clears the bit and wakes every waiter, each of which sets the bit again if it waits
/// again. A notifier changes the condition with the lock held before it notifies, so it reads a
/// bit a waiter set before that waiter let the lock go.
#[cfg(any(unix, windows))]
pub struct RawCondvar {
    epoch: AtomicU32,
}

#[cfg(any(unix, windows))]
impl RawCondvar {
    /// A condition variable no thread waits on.
    pub const fn new() -> Self {
        Self {
            epoch: AtomicU32::new(0),
        }
    }

    /// Mark a waiter: the word as the wait leaves it, which a notification moves.
    fn waiting(&self) -> u32 {
        self.epoch.fetch_or(WAITERS, Ordering::Relaxed) | WAITERS
    }

    /// Release `lock`, wait until a notification comes after this call began, and take `lock`
    /// again. A wake may come without a notification, so the caller waits in a loop on its own
    /// condition.
    ///
    /// Out of line: the wait sleeps, and a caller that inlined it would carry its release, its
    /// sleep and its take again.
    ///
    /// In a build of one thread no other thread is left to notify it, so the wait sleeps for good,
    /// as the host's wait would.
    ///
    /// # Safety
    /// The calling thread holds `lock`.
    #[inline(never)]
    pub unsafe fn wait(&self, lock: &HostLock) {
        if cfg!(feature = "one-thread") {
            self.wait_until(lock, u64::MAX);
            return;
        }
        let seen = self.waiting();
        lock.unlock();
        sys::wait(&self.epoch, seen, None);
        lock.lock();
    }

    /// [`Self::wait`], and no later than when the monotonic clock ([`monotonic_ns`]) reads
    /// `deadline_ns`: whether a notification came (false: the deadline came first). Out of line,
    /// as [`Self::wait`] is.
    ///
    /// In a build of one thread no notification can come while the one thread waits: the lock is
    /// let go, the thread sleeps until the deadline, and the answer is false.
    ///
    /// # Safety
    /// The calling thread holds `lock`.
    #[inline(never)]
    pub unsafe fn wait_until(&self, lock: &HostLock, deadline_ns: u64) -> bool {
        if cfg!(feature = "one-thread") {
            lock.unlock();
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
        lock.unlock();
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

    /// Wake a waiting thread. Every waiter is woken, which the waiters' loops allow: the word
    /// keeps no count of its waiters, only whether there are any.
    #[inline]
    pub fn notify_one(&self) {
        self.notify_all();
    }

    /// Wake every waiting thread. Nothing is called when none waits: a notification reads the
    /// word in line, and only one that finds the mark goes to the body that wakes. In a build of
    /// one thread no thread can wait while another notifies, and it does nothing.
    #[inline]
    pub fn notify_all(&self) {
        if cfg!(feature = "one-thread") {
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
impl Default for RawCondvar {
    fn default() -> Self {
        Self::new()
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
#[cfg(target_has_atomic = "ptr")]
pub mod turn;
mod wipe;
pub use wipe::{wipe, wipe_room};

// The typed forms are the in-place ones on every host, with `std` or without: one lock, one
// meaning, and no reading of a panic at a take or a release.
#[cfg(any(unix, windows))]
pub use in_place::{
    CalledGuard, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard,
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
#[cfg(all(any(unix, windows), feature = "thread-attributes"))]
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
#[cfg(all(any(unix, windows), feature = "thread-attributes"))]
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

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    use core::sync::atomic::AtomicUsize;
    use std::boxed::Box;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    #[cfg(not(feature = "one-thread"))]
    use std::vec::Vec;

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

    /// The text the environment holds for a name is handed over whole, and a name it does not hold
    /// reads as none. Turned red by an `env_var` that answers none, or the text of another name.
    #[test]
    fn the_environment_s_text_is_read_by_its_name() {
        std::env::set_var("WZ_HOST_SYNC_ENV_READ_BACK", "512");
        assert_eq!(
            env_var(c"WZ_HOST_SYNC_ENV_READ_BACK", |value| value
                .map(<[u8]>::to_vec)),
            Some(b"512".to_vec())
        );
        assert!(!env_var(c"WZ_HOST_SYNC_ENV_NEVER_SET", |value| value.is_some()));
    }

    #[cfg(not(feature = "one-thread"))]
    /// A counter behind a lock, shared by threads.
    struct Counted {
        lock: RawLock,
        count: UnsafeCell<u32>,
    }

    #[cfg(not(feature = "one-thread"))]
    // SAFETY: `count` is read and written only with `lock` held.
    unsafe impl Sync for Counted {}

    #[cfg(not(feature = "one-thread"))]
    /// A flag a thread sets and another waits for.
    struct Flag {
        lock: RawLock,
        changed: RawCondvar,
        set: UnsafeCell<bool>,
    }

    #[cfg(not(feature = "one-thread"))]
    // SAFETY: `set` is read and written only with `lock` held.
    unsafe impl Sync for Flag {}

    /// Eight threads add a thousand each to one counter read and written apart under the lock,
    /// with a yield between the read and the write: no addition is lost, so the lock excluded.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_lock_excludes_across_threads() {
        let shared = Arc::new(Counted {
            lock: RawLock::new(),
            count: UnsafeCell::new(0),
        });
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let shared = shared.clone();
                std::thread::spawn(move || {
                    for _ in 0..1000 {
                        shared.lock.lock();
                        // SAFETY: this thread holds the lock.
                        unsafe {
                            let now = *shared.count.get();
                            std::thread::yield_now();
                            *shared.count.get() = now + 1;
                            shared.lock.unlock();
                        }
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().expect("the thread ran");
        }
        shared.lock.lock();
        // SAFETY: this thread holds the lock.
        let total = unsafe { *shared.count.get() };
        // SAFETY: as above.
        unsafe { shared.lock.unlock() };
        assert_eq!(total, 8000);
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

    /// A thread that waits on the condition variable wakes when the other thread has set the flag
    /// under the lock and notified, and sees the flag set.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_waiter_wakes_on_the_notification_and_sees_the_write() {
        let flag = Arc::new(Flag {
            lock: RawLock::new(),
            changed: RawCondvar::new(),
            set: UnsafeCell::new(false),
        });
        let setter = {
            let flag = flag.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                flag.lock.lock();
                // SAFETY: this thread holds the lock.
                unsafe {
                    *flag.set.get() = true;
                    flag.lock.unlock();
                }
                flag.changed.notify_one();
            })
        };
        flag.lock.lock();
        // SAFETY: this thread holds the lock around every read and the wait.
        unsafe {
            while !*flag.set.get() {
                flag.changed.wait(&flag.lock);
            }
            flag.lock.unlock();
        }
        setter.join().expect("the setter ran");
    }

    /// Wait until `lock` counts a sleeper: a thread spawned to take it has found it held and
    /// sleeps on its word.
    #[cfg(not(feature = "one-thread"))]
    fn until_a_sleeper_is_counted(lock: &RawLock) {
        let started = Instant::now();
        while lock.state.load(Ordering::SeqCst) < SLEEPER {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the waiter never counted itself on the lock"
            );
            std::thread::yield_now();
        }
    }

    /// A lock taken and let go with no other thread about leaves its word free; a thread that
    /// waits for a held lock counts itself on the word, and the release that finds it counted
    /// wakes it, and it takes the lock and lets it go, leaving the word free. Turned red by a
    /// waiter that sleeps uncounted (the word never counts it) or a release that does not wake it
    /// (the waiter never ends).
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_sleeper_counts_itself_on_the_lock_and_its_release_wakes_it() {
        let lock = Arc::new(RawLock::new());
        lock.lock();
        assert_eq!(
            lock.state.load(Ordering::SeqCst),
            LOCKED,
            "CONTROL: taken with no waiter"
        );
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);

        lock.lock();
        let waiter = {
            let lock = lock.clone();
            std::thread::spawn(move || {
                lock.lock();
                // SAFETY: this thread holds it.
                unsafe { lock.unlock() };
            })
        };
        until_a_sleeper_is_counted(&lock);
        assert_eq!(lock.state.load(Ordering::SeqCst), LOCKED + SLEEPER);
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        let started = Instant::now();
        while !waiter.is_finished() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the release never woke the waiter"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        waiter.join().expect("the waiter ran");
        assert_eq!(
            lock.state.load(Ordering::SeqCst),
            UNLOCKED,
            "nothing holds it and nobody sleeps on it"
        );
    }

    /// A hold is awaited once a thread sleeps on it, as a typed lock's guard reads it, and not
    /// before; a lock of one thread never is. Turned red by a read that answers the trait's own
    /// (`true` with nobody there) or one that never sees the sleeper.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_hold_is_awaited_once_a_thread_sleeps_on_it() {
        let lock = Arc::new(in_place::Mutex::new(0_u32));
        let held = lock.lock();
        assert!(
            !in_place::MutexGuard::is_awaited(&held),
            "CONTROL: taken with no waiter"
        );
        let waiter = {
            let lock = lock.clone();
            std::thread::spawn(move || *lock.lock() += 1)
        };
        // SAFETY: read only, under the hold above.
        until_a_sleeper_is_counted(unsafe { lock.raw() });
        assert!(in_place::MutexGuard::is_awaited(&held));
        drop(held);
        waiter.join().expect("the waiter ran");
        let held = lock.lock();
        assert_eq!(*held, 1);
        assert!(!in_place::MutexGuard::is_awaited(&held));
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

    /// A timed take of a lock held past its wait is refused, and counts itself out of the word as
    /// it gives up: the word is held with no sleeper, and the release frees it. Turned red by a
    /// timed take that never ends (no deadline given to its sleep), or one that leaves its count
    /// in the word, so the release hands the lock to nobody and a try after it is refused.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_timed_take_of_a_lock_held_past_its_wait_is_refused_and_counts_itself_out() {
        let lock = Arc::new(RawLock::new());
        lock.lock();
        let taker = {
            let lock = lock.clone();
            std::thread::spawn(move || lock.try_lock_for(20_000_000))
        };
        assert!(!taker.join().expect("the taker ran"), "the take is refused");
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
    }

    /// A timed take that sleeps on a held lock is in its line: the release within its wait hands
    /// it the lock, so the releaser's try just after is refused and the timed take answers taken.
    /// CONTROL: the take had counted itself on the word. Turned red by a timed take that only
    /// tries, which a holder that takes the lock again at once keeps out for good.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_timed_take_is_handed_a_lock_let_go_within_its_wait() {
        let lock = Arc::new(RawLock::new());
        lock.lock();
        let taker = {
            let lock = lock.clone();
            std::thread::spawn(move || {
                let taken = lock.try_lock_for(5_000_000_000);
                if taken {
                    // SAFETY: this thread holds it.
                    unsafe { lock.unlock() };
                }
                taken
            })
        };
        until_a_sleeper_is_counted(&lock);
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        let again = lock.try_lock();
        assert!(!again, "the release handed the lock to the timed take");
        assert!(
            taker.join().expect("the taker ran"),
            "the timed take has it"
        );
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
    }

    /// A release that finds a sleeper counted hands the lock to it: the word stays taken, so the
    /// releaser's try just after its release is refused, the sleeper holds the lock, and the
    /// word is free once the sleeper lets it go. Turned red by a release that frees a word with
    /// a sleeper counted (the releaser's try takes the lock ahead of the sleeper).
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_contended_release_hands_the_lock_to_its_sleeper() {
        let lock = Arc::new(RawLock::new());
        let taken = Arc::new(AtomicBool::new(false));
        let go = Arc::new(AtomicBool::new(false));
        lock.lock();
        let sleeper = {
            let (lock, taken, go) = (lock.clone(), taken.clone(), go.clone());
            std::thread::spawn(move || {
                lock.lock();
                taken.store(true, Ordering::SeqCst);
                while !go.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
                // SAFETY: this thread holds it.
                unsafe { lock.unlock() };
            })
        };
        until_a_sleeper_is_counted(&lock);
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        assert!(
            !lock.try_lock(),
            "the released lock went to its sleeper, not back to its releaser"
        );
        let started = Instant::now();
        while !taken.load(Ordering::SeqCst) {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the sleeper never took the lock handed to it"
            );
            std::thread::yield_now();
        }
        assert!(!lock.try_lock(), "the sleeper holds it");
        go.store(true, Ordering::SeqCst);
        sleeper.join().expect("the sleeper ran");
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
    }

    /// A holder that lets the lock go and takes it again at once, with a thread asleep on it,
    /// takes it only after that thread has held it: the order the session's calls are served in
    /// beside a read task that takes the session's lock in a loop. Turned red by a release that
    /// frees a word with a sleeper counted (the holder takes it again first).
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_holder_that_takes_again_at_once_waits_behind_its_sleeper() {
        use std::sync::Mutex as Log;
        let lock = Arc::new(RawLock::new());
        let order = Arc::new(Log::new(Vec::new()));
        lock.lock();
        let sleeper = {
            let (lock, order) = (lock.clone(), order.clone());
            std::thread::spawn(move || {
                lock.lock();
                order.lock().expect("the log").push("sleeper");
                // SAFETY: this thread holds it.
                unsafe { lock.unlock() };
            })
        };
        until_a_sleeper_is_counted(&lock);
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        lock.lock();
        order.lock().expect("the log").push("holder");
        // SAFETY: this thread holds it.
        unsafe { lock.unlock() };
        sleeper.join().expect("the sleeper ran");
        assert_eq!(*order.lock().expect("the log"), ["sleeper", "holder"]);
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
    }

    /// A thread that finds the lock handed to a sleeper neither takes it nor counts itself in the
    /// handed word: it marks the word awaited and sleeps apart, the sleeper's take wakes it, and
    /// it counts itself on the held word and takes the lock at its release. Turned red by a
    /// thread that counts itself into a handed word (the word never reads awaited), which let
    /// every thread sleep on a handed value that had come back after a wake no thread received.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_thread_that_finds_the_lock_handed_awaits_its_take_uncounted() {
        let lock = Arc::new(RawLock::new());
        // A release has handed the lock to a sleeper counted on it; this thread is that sleeper.
        lock.state.store(HANDED + SLEEPER, Ordering::SeqCst);
        let comer = {
            let lock = lock.clone();
            std::thread::spawn(move || {
                lock.lock();
                // SAFETY: this thread holds it.
                unsafe { lock.unlock() };
            })
        };
        let started = Instant::now();
        while lock.state.load(Ordering::SeqCst) & AWAITED == 0 {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the thread that came never marked the handed word awaited"
            );
            std::thread::yield_now();
        }
        assert_eq!(
            lock.state.load(Ordering::SeqCst),
            HANDED + AWAITED + SLEEPER,
            "it did not count itself into the handed word"
        );
        assert_eq!(
            lock.take_handed(HANDED + AWAITED + SLEEPER),
            Ok(0),
            "the counted sleeper takes the handed word"
        );
        assert_eq!(lock.taken.load(Ordering::SeqCst), 1, "the take was counted");
        until_a_sleeper_is_counted(&lock);
        assert_eq!(
            lock.state.load(Ordering::SeqCst),
            LOCKED + SLEEPER,
            "woken by the take, it counted itself on the held word"
        );
        // SAFETY: this thread took the handed word.
        unsafe { lock.unlock() };
        comer.join().expect("the thread that came ran");
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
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
        let noted = HANDED + SLEEPER + (0b101 << NOTE_SHIFT);
        lock.state.store(noted, Ordering::SeqCst);
        assert_eq!(lock.noted(), 0b101, "the note kept in the handed word");
        assert_eq!(lock.take_handed(noted), Ok(0b101), "and handed to the take");
        assert_eq!(lock.state.load(Ordering::SeqCst), LOCKED, "taken out of it");
        // SAFETY: this thread took the handed word.
        assert_eq!(unsafe { lock.unlock_noted() }, 0);
        assert_eq!(lock.state.load(Ordering::SeqCst), UNLOCKED);
    }

    /// A note left to a held lock is kept in its word, past a spin and a look for waiters, and a
    /// release of the hold is handed it with the lock still held; a note left to a free lock takes
    /// it. Turned red by a leave that takes a held lock or notes a free one (`RawLock::leave`), a
    /// release that frees a word with a note in it (`RawLock::unlock_noted`), or a note read as a
    /// thread waiting (`RawLock::is_awaited`).
    #[test]
    fn a_note_left_to_a_held_lock_is_handed_to_its_release() {
        let lock = RawLock::new();
        assert!(lock.leave(0b001), "a free lock is taken by the leave");
        assert!(!lock.leave(0b100), "a held one keeps the note");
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

    /// A notification with no thread waiting leaves the word as it was, and so calls nothing; a
    /// waiter marks the word, and the notification that finds the mark moves the count, clears
    /// the mark and ends the wait. Turned red by a notification that skips a marked word or a
    /// waiter that sleeps unmarked (the wait runs to its five seconds and reads as not notified).
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_notification_moves_the_word_only_when_a_thread_waits() {
        let flag = Arc::new(Flag {
            lock: RawLock::new(),
            changed: RawCondvar::new(),
            set: UnsafeCell::new(false),
        });
        flag.changed.notify_one();
        flag.changed.notify_all();
        assert_eq!(
            flag.changed.epoch.load(Ordering::SeqCst),
            0,
            "no waiter, nothing moved"
        );
        let setter = {
            let flag = flag.clone();
            std::thread::spawn(move || {
                let started = Instant::now();
                while flag.changed.epoch.load(Ordering::SeqCst) & WAITERS == 0 {
                    assert!(
                        started.elapsed() < Duration::from_secs(5),
                        "the waiter never marked the word"
                    );
                    std::thread::yield_now();
                }
                flag.lock.lock();
                // SAFETY: this thread holds the lock.
                unsafe {
                    *flag.set.get() = true;
                    flag.lock.unlock();
                }
                flag.changed.notify_one();
            })
        };
        let deadline = monotonic_ns() + 5_000_000_000;
        flag.lock.lock();
        let mut notified = true;
        // SAFETY: this thread holds the lock around every read and the wait.
        unsafe {
            while notified && !*flag.set.get() {
                notified = flag.changed.wait_until(&flag.lock, deadline);
            }
            flag.lock.unlock();
        }
        setter.join().expect("the setter ran");
        assert!(notified, "the notification ended the wait");
        assert_eq!(
            flag.changed.epoch.load(Ordering::SeqCst),
            2,
            "moved once, the mark cleared"
        );
    }

    /// A thread whose body waits a little, so a join that did not wait is seen, and writes down
    /// which thread it runs on.
    #[cfg(not(feature = "one-thread"))]
    fn start_recording(seen: &Arc<AtomicUsize>) -> Thread {
        let seen = seen.clone();
        spawn_fn(move || {
            std::thread::sleep(Duration::from_millis(20));
            seen.store(current_thread(), Ordering::SeqCst);
        })
        .expect("a host gives a thread")
    }

    /// A body that runs until `go` is set.
    #[cfg(not(feature = "one-thread"))]
    fn held_until(go: &Arc<AtomicBool>) -> impl FnOnce() + Send + 'static {
        let go = go.clone();
        move || {
            while !go.load(Ordering::SeqCst) {
                sleep_ms(1);
            }
        }
    }

    /// A spawned thread runs its body, names itself by the number its spawn gave, which is not
    /// the caller's and not 0, and a join returns after it has run.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_spawned_thread_runs_under_its_own_number_and_join_waits() {
        let seen = Arc::new(AtomicUsize::new(0));
        let thread = start_recording(&seen);
        let id = thread.id();
        thread.join();
        assert_eq!(
            seen.load(Ordering::SeqCst),
            id,
            "the thread is the one its spawn named"
        );
        assert_ne!(id, current_thread(), "the thread is not the caller");
        assert_ne!(id, 0);
        assert_ne!(current_thread(), 0);
    }

    /// A thread dropped unjoined runs on to its end.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_thread_dropped_unjoined_runs_on() {
        let seen = Arc::new(AtomicUsize::new(0));
        drop(start_recording(&seen));
        let started = Instant::now();
        while seen.load(Ordering::SeqCst) == 0 {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the detached thread never ran"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A timed wait waits at least its timeout when nothing wakes it, and its clock is the one
    /// `monotonic_ns` reads: a condition variable timed on another clock (the wall clock a
    /// statically made pthread one has) would read the deadline against the wrong epoch and end
    /// at once or wait for the skew.
    #[test]
    fn a_timed_park_waits_at_least_its_timeout() {
        let parker = Parker::new();
        let started = Instant::now();
        let from = monotonic_ns();
        assert!(!parker.park_timeout_ns(30_000_000), "nothing woke it");
        assert!(
            started.elapsed() >= Duration::from_millis(30),
            "{:?}",
            started.elapsed()
        );
        assert!(monotonic_ns() - from >= 30_000_000);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the wait ended near its deadline"
        );
    }

    /// A wake from another thread ends a timed wait long before its deadline. Turned red by a timed
    /// wait that sleeps where a wake of its word does not reach (Windows' waiter whose timer the
    /// wake does not set due).
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_wake_ends_a_timed_wait_long_before_its_deadline() {
        let parker = Arc::new(Parker::new());
        let waker = {
            let parker = parker.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                parker.unpark();
            })
        };
        let started = Instant::now();
        assert!(parker.park_timeout_ns(5_000_000_000), "the wake came");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{:?}",
            started.elapsed()
        );
        waker.join().expect("the waker ran");
    }

    /// One notification ends every timed wait on a condition variable, each thread's waiter set by
    /// it, and the waits after it are timed again. Turned red by a notification that sets the event
    /// of one timed waiter alone, or a waiter given back still marked on the word.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn one_notification_ends_every_timed_wait_on_a_condvar() {
        let shared = Arc::new((Mutex::new(0u32), Condvar::new()));
        for round in 1..=3u32 {
            let waiters: std::vec::Vec<_> = (0..8)
                .map(|_| {
                    let shared = shared.clone();
                    std::thread::spawn(move || {
                        let started = Instant::now();
                        let (guard, timed_out) = shared.1.wait_timeout_while(
                            shared.0.lock(),
                            Duration::from_secs(5),
                            |set| *set < round,
                        );
                        assert!(!timed_out && *guard >= round, "the notification ended it");
                        started.elapsed()
                    })
                })
                .collect();
            std::thread::sleep(Duration::from_millis(30));
            *shared.0.lock() = round;
            shared.1.notify_all();
            for waiter in waiters {
                let took = waiter.join().expect("the waiter ran");
                assert!(took < Duration::from_secs(2), "round {round}: {took:?}");
            }
        }
    }

    /// A wake ends a wait, a wake that comes first is kept for the next wait, and it is taken by
    /// it: the wait after that waits again.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_wake_ends_a_wait_and_one_that_comes_first_is_kept() {
        let parker = Arc::new(Parker::new());
        let waker = {
            let parker = parker.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                parker.unpark();
            })
        };
        parker.park();
        waker.join().expect("the waker ran");
        parker.unpark();
        assert!(
            parker.park_timeout_ns(5_000_000_000),
            "the earlier wake was kept"
        );
        assert!(!parker.park_timeout_ns(10_000_000), "and taken");
    }

    #[test]
    fn the_monotonic_clock_moves_and_does_not_step_back() {
        let first = monotonic_ns();
        let mut last = first;
        for _ in 0..1000 {
            let now = monotonic_ns();
            assert!(now >= last);
            last = now;
        }
        sleep_ms(5);
        assert!(monotonic_ns() >= first + 4_000_000);
    }

    /// A wait that nothing ends waits its timeout and says so; a notification after the value
    /// changed ends one early, and the condition is read under the lock.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_timed_condvar_wait_waits_its_timeout_and_a_notification_ends_it() {
        let shared = Arc::new((Mutex::new(false), Condvar::new()));
        let started = Instant::now();
        let (guard, timed_out) =
            shared
                .1
                .wait_timeout_while(shared.0.lock(), Duration::from_millis(30), |set| !*set);
        assert!(timed_out && !*guard);
        drop(guard);
        assert!(started.elapsed() >= Duration::from_millis(30));
        let setter = {
            let shared = shared.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                *shared.0.lock() = true;
                shared.1.notify_all();
            })
        };
        let (guard, timed_out) =
            shared
                .1
                .wait_timeout_while(shared.0.lock(), Duration::from_secs(5), |set| !*set);
        assert!(!timed_out && *guard, "the notification ended the wait");
        drop(guard);
        setter.join().expect("the setter ran");
    }

    /// The typed lock excludes and hands its value out, and the monotonic reading moves.
    #[test]
    fn the_typed_mutex_and_instant_answer_as_std_s_do() {
        let mut mutex = Mutex::new(3);
        *mutex.lock() += 1;
        assert!(mutex.try_lock().is_some());
        let held = mutex.lock();
        assert!(mutex.try_lock().is_none(), "held");
        drop(held);
        *mutex.get_mut() += 1;
        assert_eq!(mutex.into_inner(), 5);
        let from = super::Instant::now();
        sleep_ms(5);
        assert!(from.elapsed() >= Duration::from_millis(4));
        assert_eq!(from.duration_since(super::Instant::now()), Duration::ZERO);
    }

    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_closure_runs_on_a_thread_of_its_own() {
        let seen = Arc::new(AtomicUsize::new(0));
        let thread = {
            let seen = seen.clone();
            spawn_fn(move || seen.store(current_thread(), Ordering::SeqCst))
                .expect("a host gives a thread")
        };
        let id = thread.id();
        thread.join();
        assert_eq!(seen.load(Ordering::SeqCst), id);
        assert_ne!(id, current_thread());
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

    /// A sleep in microseconds lasts at least what it asks, below a millisecond and past one. Turned
    /// red by a sleep that reads its count in a coarser unit or drops the part below a second.
    #[cfg(unix)]
    #[test]
    fn a_sleep_in_microseconds_lasts_at_least_what_it_asks() {
        for us in [700u64, 1_300_000] {
            let started = Instant::now();
            sleep_us(us);
            assert!(
                started.elapsed() >= Duration::from_micros(us),
                "slept {us} us"
            );
        }
    }

    /// A pause is about as long as it asks, under a millisecond and past one on every host, and
    /// one of zero sleeps not at all; a pause of a millisecond is about as long as one a
    /// microsecond shorter. What each was is printed, which `--nocapture` shows. The bounds are on
    /// the shortest of the pauses, as any one may be held off the processor, and the step between
    /// two on their medians. Turned red by a pause rounded up to the host's millisecond or its
    /// timer's tick, one that ends at once, or a sleep for zero.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test bounds the host's pauses by the time they take, which the \
                  interpreter's clock, moved by the instructions it runs, does not keep"
    )]
    fn a_pause_is_as_long_as_it_asks() {
        let mut medians = [Duration::ZERO; 6];
        for (at, us) in [0u32, 1, 100, 999, 1_000, 2_000].into_iter().enumerate() {
            let mut slept = [Duration::ZERO; 101];
            for one in &mut slept {
                let started = Instant::now();
                pause_us(us);
                *one = started.elapsed();
            }
            slept.sort_unstable();
            let [shortest, .., longest] = slept;
            medians[at] = slept[slept.len() / 2];
            std::println!(
                "pause of {us} us: shortest {shortest:?}, median {:?}, longest {longest:?}",
                medians[at]
            );
            let asked = Duration::from_micros(u64::from(us));
            assert!(
                shortest >= asked * 9 / 10,
                "{us} us ended after {shortest:?}"
            );
            // A thread's wake beside what was asked; a sleep of the host's shortest for zero would
            // be past it on POSIX.
            let beside = if us == 0 {
                Duration::from_micros(20)
            } else {
                Duration::from_micros(900)
            };
            assert!(
                shortest <= asked + beside,
                "{us} us ended after {shortest:?}"
            );
        }
        let [.., under, whole, _] = medians;
        assert!(
            whole.saturating_sub(under) < Duration::from_millis(1),
            "a pause of 1,000 us took {whole:?} where one of 999 us took {under:?}"
        );
    }

    /// A timed wait that nothing ends, on a parker and on a condition variable, ends about when it
    /// asked, under a millisecond and over one, not at a tick of the host's timer. What each took is
    /// printed. Turned red by a timed wait that rounds its time up to a millisecond the host's
    /// timer counts in ticks (Windows' wait on an address).
    #[test]
    fn a_timed_wait_under_a_tick_ends_at_its_time() {
        let parker = Parker::new();
        let shared = (Mutex::new(()), Condvar::new());
        for us in [300u64, 2_000] {
            let asked = Duration::from_micros(us);
            let mut parked = [Duration::ZERO; 9];
            let mut waited = [Duration::ZERO; 9];
            for (park, wait) in parked.iter_mut().zip(&mut waited) {
                let started = Instant::now();
                assert!(!parker.park_timeout_ns(us * 1_000), "nothing woke it");
                *park = started.elapsed();
                let started = Instant::now();
                let (guard, timed_out) =
                    shared
                        .1
                        .wait_timeout_while(shared.0.lock(), asked, |_| true);
                drop(guard);
                assert!(timed_out, "nothing notified it");
                *wait = started.elapsed();
            }
            for (what, took) in [("park", &mut parked), ("condvar wait", &mut waited)] {
                took.sort_unstable();
                let median = took[took.len() / 2];
                std::println!(
                    "{what} of {us} us: shortest {:?}, median {median:?}",
                    took[0]
                );
                assert!(
                    took[0] >= asked,
                    "a {what} of {us} us ended after {:?}",
                    took[0]
                );
                assert!(
                    median < asked + Duration::from_millis(3),
                    "a {what} of {us} us took {median:?} at its median"
                );
            }
        }
    }

    /// A thread reads as running while its body runs and as finished once it has returned, before
    /// it is joined. Turned red by a word never set, or set before the body ran.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_thread_reads_as_finished_only_once_its_body_has_returned() {
        let go = Arc::new(AtomicBool::new(false));
        let thread = spawn_fn(held_until(&go)).expect("a host gives a thread");
        sleep_ms(20);
        assert!(!thread.is_finished(), "the body still runs");
        go.store(true, Ordering::SeqCst);
        let started = Instant::now();
        while !thread.is_finished() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the thread never read as finished"
            );
            sleep_ms(1);
        }
        thread.join();
    }

    /// An owner's storage of a record and what its give-back saw: how many times it ran, and on
    /// which thread. The record is the first field, so the give-back reaches its owner from it.
    #[repr(C)]
    struct Owned {
        record: ThreadRecord,
        given: AtomicUsize,
        on: AtomicUsize,
    }

    impl Owned {
        fn new() -> Box<Self> {
            Box::new(Self {
                record: ThreadRecord::new(),
                given: AtomicUsize::new(0),
                on: AtomicUsize::new(0),
            })
        }

        /// The record, named by a pointer to the whole owner: the give-back reaches the owner
        /// back from it, which a pointer made from the field alone does not reach.
        fn record(&self) -> NonNull<ThreadRecord> {
            NonNull::from(self).cast::<ThreadRecord>()
        }

        /// How many times the give-back ran, and the thread it ran on last.
        fn given(&self) -> (usize, usize) {
            (
                self.given.load(Ordering::SeqCst),
                self.on.load(Ordering::SeqCst),
            )
        }
    }

    /// The give-back of an [`Owned`]'s record: counted, with the thread it ran on.
    unsafe fn owned_given_back(record: NonNull<ThreadRecord>) {
        // SAFETY: the record is the first field of an `Owned` its test keeps past the give-back.
        let owned = unsafe { record.cast::<Owned>().as_ref() };
        owned.on.store(current_thread(), Ordering::SeqCst);
        owned.given.fetch_add(1, Ordering::SeqCst);
    }

    /// Wait, five seconds at most, until `done` holds.
    #[cfg(not(feature = "one-thread"))]
    fn within_five_seconds(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(5), "{what}");
            sleep_ms(1);
        }
    }

    /// A joined thread's record is given back once, by the join, before it returns, and is taken
    /// again; with no give-back it reads as free after the join. CONTROL: both ends hold it while
    /// the thread runs. Turned red by a give-back the thread's end runs while the handle holds the
    /// record, or one that runs twice.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_joined_thread_gives_its_record_back_before_the_join_returns() {
        let owned = Owned::new();
        let go = Arc::new(AtomicBool::new(false));
        // SAFETY: the record is free and the box outlives the thread, which is joined below.
        let thread = unsafe { spawn_on(owned.record(), Some(owned_given_back), held_until(&go)) }
            .expect("a host gives a thread");
        assert!(!owned.record.is_free(), "CONTROL: both ends hold it");
        go.store(true, Ordering::SeqCst);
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
    }

    /// A thread dropped while its body runs keeps its record until the body returns, and its end
    /// gives the record back, once. Turned red by a drop that gives the record back while the
    /// thread runs, or an end that never gives it back.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_thread_dropped_while_it_runs_gives_its_record_back_when_it_ends() {
        let owned = Owned::new();
        let go = Arc::new(AtomicBool::new(false));
        // SAFETY: the record is free and the box outlives the give-back, waited for below.
        let thread = unsafe { spawn_on(owned.record(), Some(owned_given_back), held_until(&go)) }
            .expect("a host gives a thread");
        let id = thread.id();
        drop(thread);
        assert_eq!(owned.given().0, 0, "the thread still holds it");
        go.store(true, Ordering::SeqCst);
        within_five_seconds("the thread never gave its record back", || {
            owned.given().0 == 1
        });
        assert_eq!(owned.given(), (1, id), "given back by the thread's end");
    }

    /// A thread that ended before its handle was dropped gives its record back at the drop, at
    /// once, on the dropping thread. Turned red by an end that gives the record back while the
    /// handle holds it, or a drop that does not.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_thread_ended_before_its_drop_gives_its_record_back_at_the_drop() {
        let owned = Owned::new();
        // SAFETY: the record is free and the box outlives the thread's handle, dropped below.
        let thread = unsafe { spawn_on(owned.record(), Some(owned_given_back), || ()) }
            .expect("a host gives a thread");
        within_five_seconds("the thread never let go of its record", || {
            owned.record.holders.load(Ordering::SeqCst) == HELD_BY_HANDLE
        });
        assert_eq!(owned.given().0, 0, "the handle still holds it");
        drop(thread);
        assert_eq!(
            owned.given(),
            (1, current_thread()),
            "given back by the drop, at once"
        );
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
        REFUSING.with(|refusing| refusing.set(true));
        let refused = spawn_fn(move || drop(held));
        REFUSING.with(|refusing| refusing.set(false));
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

    /// The wall clock reads the date the standard library reads, within a second.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's date (CLOCK_REALTIME), which the interpreter \
                  keeps from its run"
    )]
    fn the_wall_clock_is_the_date() {
        let (secs, nanos) = wall_clock().expect("the host's date is after 1970");
        let std_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after 1970")
            .as_secs();
        assert!(secs.abs_diff(std_secs) <= 1, "{secs} against {std_secs}");
        assert!(nanos < 1_000_000_000);
    }

    #[test]
    fn a_sleep_lasts_at_least_its_milliseconds() {
        let started = Instant::now();
        sleep_ms(30);
        assert!(started.elapsed() >= Duration::from_millis(30));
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
        static REFUSING: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    }

    /// The test binary's allocator: the system's, counting on a thread that asked
    /// ([`allocations`]) and refusing one that asked (`REFUSING`).
    struct Counting;

    // SAFETY: every call is the system allocator's; the count is a thread's own cell.
    unsafe impl std::alloc::GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
            let _ = COUNTING.try_with(|count| {
                if let Some(seen) = count.get() {
                    count.set(Some(seen.saturating_add(1)));
                }
            });
            if REFUSING.try_with(core::cell::Cell::get) == Ok(true) {
                return core::ptr::null_mut();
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

    /// A lock whose holder panicked is let go by the unwind and taken again, at once, with the
    /// value as the holder left it: no lock is poisoned. Turned red by a guard whose drop keeps
    /// the lock on an unwind (the try is refused) or a take that refuses a lock a panic let go.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_lock_its_holder_panicked_in_is_taken_again_as_the_holder_left_it() {
        let mutex = Arc::new(Mutex::new(1_u32));
        let holder = {
            let mutex = mutex.clone();
            std::thread::spawn(move || {
                let mut value = mutex.lock();
                *value = 2;
                panic!("the holder panics with the lock held");
            })
        };
        assert!(holder.join().is_err(), "the holder panicked");
        assert_eq!(
            mutex.try_lock().map(|value| *value),
            Some(2),
            "the lock is free, with the value as the holder left it"
        );
        *mutex.lock() = 3;
        assert_eq!(*mutex.lock(), 3, "and is taken and let go as before");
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
            let started = Instant::now();
            let deadline = monotonic_ns().saturating_add(20_000_000);
            // SAFETY: this thread holds the lock.
            let notified = unsafe { condvar.wait_until(&lock, deadline) };
            assert!(!notified, "no notification comes in a build of one thread");
            assert!(monotonic_ns() >= deadline, "the wait ran to its deadline");
            assert!(started.elapsed() >= Duration::from_millis(20));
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
