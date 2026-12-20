// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Per-runtime synchronization primitive aliases.
//!
//! R311w decision lock: `Mutex<T>` and `RwLock<T>` are surfaced as
//! per-runtime **type aliases**, not as a `MutexFamily` GAT trait
//! (option (b), rejected on HKT ergonomics) and not as parallel
//! AP/MCU direct call sites (option (c), rejected on single-source-
//! tree violation). The tokio profile aliases land here; the eventual
//! `wz-runtime-embassy` crate will define the matching
//! `pub type Mutex<T> = embassy_sync::Mutex<RawMutex, T>` shape from
//! its own `sync` module.
//!
//! This round (R311y) introduces the aliases without changing any
//! call site. R311z+ rounds will migrate
//! `Session::observer: Arc<std::sync::Mutex<...>>` and the ap-demo
//! 16 sites to `wz_runtime_tokio::sync::Mutex` so the eventual
//! Session-last reparam (`Session<R: Runtime, T: TimeSource>`) sees
//! a uniform import surface.
//!
//! ## Why a separate module (not an inline re-export at crate root)
//!
//! Two reasons:
//!
//! 1. **Cross-runtime symmetry**: future `wz-runtime-embassy::sync`
//!    will expose the same `Mutex<T>` / `RwLock<T>` names. Keeping
//!    the alias in a dedicated `sync` submodule means migration code
//!    can switch `use wz_runtime_tokio::sync::Mutex` ↔ `use
//!    wz_runtime_embassy::sync::Mutex` cleanly via a cfg gate without
//!    fighting crate-root namespace collisions.
//! 2. **Discoverability**: a consumer reading the wz-runtime-tokio
//!    surface sees the §5.P-driven sync primitives grouped together
//!    rather than scattered as crate-root re-exports.

use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_session_core::plane_lock::{made_value, LockFamily, RwLockFamily};

/// Per-runtime mutual-exclusion lock alias (R311w option (a)).
///
/// Tokio profile binds to `std::sync::Mutex<T>` — synchronous, poison-
/// on-panic, fair queueing not guaranteed. The MCU profile will
/// re-bind this name to `embassy_sync::Mutex<RawMutex, T>` in the
/// future `wz-runtime-embassy::sync` module.
///
/// Use this alias for new code in wz-runtime-tokio + downstream
/// crates that want their `Mutex<T>` use to migrate cleanly across
/// runtime profiles. Direct `std::sync::Mutex<T>` references inside
/// wz-runtime-tokio are progressively replaced by this alias in
/// R311z+ rounds; the §5.P "Session struct last" gate covers the
/// `Session::observer` field migration as the terminal step.
pub type Mutex<T> = std::sync::Mutex<T>;

/// The lock the session's own state sits behind (`Runtime::Mutex` of the tokio profile): a mutex
/// that is NOT poisoned by a panic in a holder.
///
/// Every access to that state goes through `Runtime::with_mutex_mut`, which already RECOVERED
/// from poison and carried on (a panicking holder must not stop a `Drop` from unregistering its
/// id), so the poison state was never read for anything: what it cost was a check of the
/// process's panic count when the guard was taken and again when it was released, about a dozen
/// instructions a lock, on a path that locks four or five times for one put. This lock keeps the
/// protected value as the panic left it, which is what recovering from the poison did.
///
/// `parking_lot`'s, which tokio already links: a guard is one compare-and-swap to take and one to
/// release, and nothing else on the uncontended path.
pub struct PlainMutex<T> {
    lock: parking_lot::Mutex<T>,
    made: Made,
}

impl<T> PlainMutex<T> {
    /// A lock over `value`.
    #[cfg_attr(debug_assertions, track_caller)]
    pub const fn new(value: T) -> Self {
        Self {
            lock: parking_lot::const_mutex(value),
            made: Made::here(false),
        }
    }

    /// A lock over `value` that its holder keeps across a wait for an event, as a sender keeps its
    /// conduit while it waits for room on its link (`Runtime::new_mutex_held_across_waits`).
    /// The lock-order checker of a debug build lets a condition variable be waited on under it.
    /// The other half of the rule (a thread that holds another lock takes it only with a `try_*`,
    /// since waiting for it would hold that one for as long as the event takes) is not checked
    /// yet: the router and the session still wait for a conduit under their own locks, and making
    /// them not is the next step of the node's locks.
    #[cfg_attr(debug_assertions, track_caller)]
    pub const fn held_across_waits(value: T) -> Self {
        Self {
            lock: parking_lot::const_mutex(value),
            made: Made::here(true),
        }
    }

    /// Run `f` over the value, waiting for the lock.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn with<U>(&self, f: impl FnOnce(&mut T) -> U) -> U {
        f(&mut *self.guard())
    }

    /// The guard, waiting for the lock, for a caller that holds the value across several
    /// statements and has no use for the error arm of [`Self::lock`].
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn guard(&self) -> PlainGuard<'_, T> {
        self.made.wait(Wait::Exclusive);
        let guard = self.lock.lock();
        PlainGuard {
            guard,
            holds: self.made.taken(Held::Exclusive),
        }
    }

    /// Run `f` over the value if the lock is free; `None` when it is held.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn try_with<U>(&self, f: impl FnOnce(&mut T) -> U) -> Option<U> {
        self.try_lock_guard().map(|mut guard| f(&mut *guard))
    }

    /// The guard, waiting for the lock, in the shape `std::sync::Mutex::lock` answers so that a
    /// caller that holds the state of a session across several statements (and wrote
    /// `.lock().unwrap()`, or matched the poisoned arm to recover) reads the same. The error arm
    /// is never taken: it is a type with no value, so `Result` is the guard and costs nothing.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn lock(&self) -> Result<PlainGuard<'_, T>, NeverPoisoned<PlainGuard<'_, T>>> {
        Ok(self.guard())
    }

    /// [`Self::lock`] without waiting: `None` when the lock is held. Not waiting, it orders
    /// nothing before it (`lock_order`); what is waited for while it is held is ordered after
    /// it.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn try_lock_guard(&self) -> Option<PlainGuard<'_, T>> {
        let guard = self.lock.try_lock()?;
        Some(PlainGuard {
            guard,
            holds: self.made.taken(Held::Exclusive),
        })
    }

    /// Whether some thread holds the lock now. A reading for a report, never for a decision: the
    /// answer can be stale by the time it is read.
    pub fn is_held(&self) -> bool {
        self.lock.is_locked()
    }
}

/// What [`PlainMutex::lock`] holds the lock with.
pub struct PlainGuard<'a, T> {
    guard: parking_lot::MutexGuard<'a, T>,
    holds: Holds,
}

/// A condition variable over a [`PlainMutex`], in the shape of `std::sync::Condvar` (a wait
/// takes the guard and answers it), so that a caller of `std`'s reads the same: `parking_lot`'s,
/// which pairs with the mutex, and whose wait makes no system call when nobody is to be woken.
///
/// In a debug build a wait is checked like a lock (`lock_order`): the guard's lock leaves the
/// thread's held locks for as long as the wait lasts, and a thread that waits while it holds
/// any OTHER lock is reported. A condition variable waits for an event another thread makes,
/// and that thread may need the lock the waiter holds; no order of locks shows it, which is why
/// it is checked here.
pub struct PlainCondvar(parking_lot::Condvar);

/// Whether [`PlainCondvar::wait_timeout`] ended because its time ran out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitTimeoutResult(bool);

impl WaitTimeoutResult {
    /// The time ran out before a notice came.
    pub fn timed_out(&self) -> bool {
        self.0
    }
}

impl PlainCondvar {
    /// A condition variable nobody waits on.
    pub const fn new() -> Self {
        Self(parking_lot::Condvar::new())
    }

    /// Give up `guard`'s lock and wait for a notice, then take the lock again and answer the
    /// guard. The error arm is never taken, as [`PlainMutex::lock`]'s is not.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn wait<'a, T>(
        &self,
        mut guard: PlainGuard<'a, T>,
    ) -> Result<PlainGuard<'a, T>, NeverPoisoned<PlainGuard<'a, T>>> {
        let suspended = guard.holds.suspend();
        self.0.wait(&mut guard.guard);
        guard.holds.resume(suspended);
        Ok(guard)
    }

    /// [`Self::wait`] for at most `limit`.
    #[cfg_attr(debug_assertions, track_caller)]
    #[allow(clippy::type_complexity)]
    pub fn wait_timeout<'a, T>(
        &self,
        mut guard: PlainGuard<'a, T>,
        limit: std::time::Duration,
    ) -> Result<
        (PlainGuard<'a, T>, WaitTimeoutResult),
        NeverPoisoned<(PlainGuard<'a, T>, WaitTimeoutResult)>,
    > {
        let suspended = guard.holds.suspend();
        let result = self.0.wait_for(&mut guard.guard, limit);
        guard.holds.resume(suspended);
        Ok((guard, WaitTimeoutResult(result.timed_out())))
    }

    /// Wake one waiter, if there is one.
    pub fn notify_one(&self) {
        self.0.notify_one();
    }

    /// Wake every waiter.
    pub fn notify_all(&self) {
        self.0.notify_all();
    }
}

impl Default for PlainCondvar {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for PlainCondvar {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("PlainCondvar")
    }
}

impl<T> core::ops::Deref for PlainGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> core::ops::DerefMut for PlainGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

/// What a lock is held as while its guard lives ([`lock_order`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Held {
    /// A mutex, a cell, or a reader-writer lock taken to write.
    Exclusive,
    /// A reader-writer lock taken to read.
    Shared,
}

/// How a thread waits for a lock ([`lock_order`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Wait {
    /// For every holder: a mutex, a cell, a write.
    Exclusive,
    /// A read that queues behind a writer that waits
    /// ([`PlainRwLock::read_behind_a_writer_waiting`]).
    Shared,
    /// A read that waits only for a writer that holds the lock ([`PlainRwLock::read`]).
    Recursive,
}

/// Where a lock was made, its class for the lock-order checker of a debug build, and which lock
/// it is: a number the checker gives it the first time it is taken, which moves with the lock
/// (an address would not) and is never given to another. Nothing in a release build.
struct Made {
    #[cfg(debug_assertions)]
    at: &'static core::panic::Location<'static>,
    #[cfg(debug_assertions)]
    id: core::sync::atomic::AtomicU64,
    /// Whether its holder may keep it across a wait for an event
    /// ([`PlainMutex::held_across_waits`]).
    #[cfg(debug_assertions)]
    across_waits: bool,
}

/// A held lock's entry in its thread's list of held locks, carried by the guard: the checker's
/// token in a debug build, nothing in a release build.
struct Holds {
    /// Dropped with the guard, it takes the lock off the thread's list; a condition variable's
    /// wait takes it off and puts it back around the wait.
    #[cfg(debug_assertions)]
    token: lock_order::Token,
}

/// What a condition variable's wait took off the thread's list, to put back after it.
#[cfg(debug_assertions)]
struct Suspended(Option<lock_order::Holding>);
#[cfg(not(debug_assertions))]
struct Suspended;

#[cfg(debug_assertions)]
impl Holds {
    #[track_caller]
    fn suspend(&self) -> Suspended {
        Suspended(self.token.suspend(core::panic::Location::caller()))
    }

    fn resume(&self, suspended: Suspended) {
        self.token.resume(suspended.0);
    }
}

#[cfg(not(debug_assertions))]
impl Holds {
    #[inline(always)]
    fn suspend(&self) -> Suspended {
        Suspended
    }

    #[inline(always)]
    fn resume(&self, _suspended: Suspended) {}
}

#[cfg(debug_assertions)]
impl Made {
    #[track_caller]
    const fn here(across_waits: bool) -> Self {
        Self {
            at: core::panic::Location::caller(),
            id: core::sync::atomic::AtomicU64::new(0),
            across_waits,
        }
    }

    /// This lock's number, given on first use.
    fn id(&self) -> u64 {
        use core::sync::atomic::Ordering::Relaxed;
        match self.id.load(Relaxed) {
            0 => {
                let new = lock_order::next_id();
                match self.id.compare_exchange(0, new, Relaxed, Relaxed) {
                    Ok(_) => new,
                    Err(given) => given,
                }
            }
            given => given,
        }
    }

    #[track_caller]
    fn wait(&self, wait: Wait) {
        lock_order::before_wait(self.at, self.id(), wait, core::panic::Location::caller());
    }

    #[track_caller]
    fn taken(&self, held: Held) -> Holds {
        Holds {
            token: lock_order::acquired(
                self.at,
                self.id(),
                held,
                self.across_waits,
                core::panic::Location::caller(),
            ),
        }
    }
}

#[cfg(debug_assertions)]
impl Drop for Made {
    /// The lock is gone: what the checker keeps about this one lock goes with it.
    fn drop(&mut self) {
        let id = *self.id.get_mut();
        if id != 0 {
            lock_order::forget(id);
        }
    }
}

#[cfg(not(debug_assertions))]
impl Made {
    const fn here(_across_waits: bool) -> Self {
        Self {}
    }

    #[inline(always)]
    fn wait(&self, _wait: Wait) {}

    #[inline(always)]
    fn taken(&self, _held: Held) -> Holds {
        Holds {}
    }
}

#[cfg(debug_assertions)]
mod lock_order;

/// The error of a lock that is never poisoned: it cannot be made, so a `match` on it has the one
/// arm that is ever taken. It carries the guard type only so that `into_inner`, which a caller
/// that recovered from `std`'s poison calls, answers the guard as `std`'s does.
pub struct NeverPoisoned<G>(core::convert::Infallible, core::marker::PhantomData<G>);

impl<G> NeverPoisoned<G> {
    /// What `std::sync::PoisonError::into_inner` answers: the guard.
    pub fn into_inner(self) -> G {
        match self.0 {}
    }
}

impl<G> core::fmt::Debug for NeverPoisoned<G> {
    fn fmt(&self, _: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {}
    }
}

impl<G> core::fmt::Display for NeverPoisoned<G> {
    fn fmt(&self, _: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {}
    }
}

impl<T: Default> Default for PlainMutex<T> {
    #[cfg_attr(debug_assertions, track_caller)]
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> core::fmt::Debug for PlainMutex<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("PlainMutex")
    }
}

/// Per-runtime reader-writer lock alias (R311w option (a)).
///
/// Tokio profile binds to `std::sync::RwLock<T>` — synchronous,
/// poison-on-panic. The MCU profile will re-bind this to
/// `embassy_sync::RwLock<RawMutex, T>` (or an equivalent if Embassy
/// surfaces a different RwLock shape) when `wz-runtime-embassy`
/// lands.
///
/// Same migration discipline as [`Mutex`]: introduced this round for
/// future call sites; existing `std::sync::RwLock<T>` references are
/// progressively replaced in R311z+ rounds.
pub type RwLock<T> = std::sync::RwLock<T>;

/// A small `Copy` value that is read and replaced as a whole from any thread: what a `Cell<T>` was
/// for single-threaded state, behind a [`PlainMutex`]'s lock.
///
/// For a setting a builder or an operator sets and the data path reads (the policy of autoconnect,
/// the query timeout, whether multicast is governed), not for a count: a count is a `Counter` or
/// a `Gauge` (`counter.rs`), whose updates are one atomic instruction and do not lose a
/// concurrent addition.
pub struct PlainCell<T: Copy>(PlainMutex<T>);

impl<T: Copy> PlainCell<T> {
    /// A cell holding `value`.
    #[cfg_attr(debug_assertions, track_caller)]
    pub const fn new(value: T) -> Self {
        Self(PlainMutex::new(value))
    }

    /// The value now.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn get(&self) -> T {
        *self.0.guard()
    }

    /// Replace the value.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn set(&self, value: T) {
        *self.0.guard() = value;
    }

    /// Replace the value, answering the one it had: a flag that is read and cleared in one step.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn replace(&self, value: T) -> T {
        core::mem::replace(&mut *self.0.guard(), value)
    }

    /// Replace the value with what `f` makes of it, under the one lock, and answer the new value:
    /// a read and a write that no other thread's write can come between, for a value that is a
    /// successor of the last (a version, a generation).
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn update(&self, f: impl FnOnce(T) -> T) -> T {
        let mut value = self.0.guard();
        *value = f(*value);
        *value
    }
}

impl<T: Copy + Default> Default for PlainCell<T> {
    #[cfg_attr(debug_assertions, track_caller)]
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Copy> core::fmt::Debug for PlainCell<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("PlainCell")
    }
}

/// The reader-writer lock a table that many threads read and few write sits behind: [`PlainMutex`]'s
/// counterpart, `parking_lot`'s, not poisoned by a panic in a holder.
///
/// Its first user is the router's route memo (`docs/router-task-per-face.md`, phase 2), which is read
/// on every message and written on a miss: a read guard is one atomic add to take and one to release,
/// where `std`'s also reads the process's panic count on both. A holder that panics leaves the value
/// as it was, which is what every caller of the `std` lock here recovered to.
///
/// A writer that cannot take the lock at once records when it began to wait, so that a reader can
/// let a writer that has waited too long in ahead of it ([`Self::read_behind_a_writer_waiting`]);
/// a writer that takes the lock at once pays one try and records nothing.
pub struct PlainRwLock<T> {
    lock: parking_lot::RwLock<T>,
    /// When the writer that has waited longest began to wait, in nanoseconds of [`wait_clock`],
    /// or 0 when no writer waits. Read by readers without a lock; written under `waiting`.
    oldest_writer_since: core::sync::atomic::AtomicU64,
    /// When each writer that waits now began to wait (the slow path of [`Self::write`] only).
    waiting: parking_lot::Mutex<Vec<u64>>,
    made: Made,
}

/// Nanoseconds since the first time a writer of any [`PlainRwLock`] had to wait, never 0: the
/// clock the waits are stamped and compared on.
fn wait_clock() -> u64 {
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let epoch = *EPOCH.get_or_init(std::time::Instant::now);
    u64::try_from(epoch.elapsed().as_nanos())
        .unwrap_or(u64::MAX)
        .max(1)
}

impl<T> PlainRwLock<T> {
    /// A lock over `value`.
    #[cfg_attr(debug_assertions, track_caller)]
    pub const fn new(value: T) -> Self {
        Self {
            lock: parking_lot::const_rwlock(value),
            oldest_writer_since: core::sync::atomic::AtomicU64::new(0),
            waiting: parking_lot::const_mutex(Vec::new()),
            made: Made::here(false),
        }
    }

    /// The value for reading, waiting for a writer to finish. Any number of readers hold it at once.
    ///
    /// A thread that already holds a read guard may take another, which is what the `RefCell`s
    /// this replaces allowed and what the router's code relies on (a method that reads calls one
    /// that reads the same table): the recursive form, which does not queue behind a writer that is
    /// waiting for the first guard, so the pair cannot deadlock. The price is that a steady stream
    /// of readers can keep a writer waiting for as long as the stream lasts, which is what
    /// [`Self::read_behind_a_writer_waiting`] is for.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn read(&self) -> PlainReadGuard<'_, T> {
        self.made.wait(Wait::Recursive);
        let guard = self.lock.read_recursive();
        PlainReadGuard {
            guard,
            _holds: self.made.taken(Held::Shared),
        }
    }

    /// The value for reading, as [`Self::read`] takes it, unless a writer has waited `longer_than`
    /// already: then this reader queues behind it, and the writer is let in before the readers
    /// that came after it.
    ///
    /// For a thread that takes the lock over and over and holds no guard of it when it does, such
    /// as each of a router's faces taking its tables once per message. Several such threads, each
    /// with a guard taken before the last one let go, never leave the lock without a reader, and
    /// with [`Self::read`] alone a writer (a face coming up, a declaration, a face leaving) waits
    /// for as long as they read, which under load is for ever (measured: eight faces' threads
    /// routing without pause kept a face from leaving for a minute). Queueing behind every waiting
    /// writer at once is the other extreme: on a core the threads share with others, the readers
    /// that queue all sleep until the writer is given the core, and the router forwarded 3 846 to
    /// 7 959 messages a second where the recursive read forwarded 7 916 to 8 951 (Layer E7s, the
    /// starved router, ten runs). Waiting `longer_than` first keeps the readers running while a
    /// writer is about to get in anyway, and bounds what a writer waits for to that and the reads
    /// already under way.
    ///
    /// It must not be taken by a thread that already holds a guard of this lock: a writer waiting
    /// for that guard would be ahead of this one, and the two would wait on each other. The
    /// lock-order checker holds it to that, and orders it as the read that queues, whichever form
    /// one call happens to take: what can deadlock is what it may do.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn read_behind_a_writer_waiting(
        &self,
        longer_than: std::time::Duration,
    ) -> PlainReadGuard<'_, T> {
        self.made.wait(Wait::Shared);
        let since = self
            .oldest_writer_since
            .load(core::sync::atomic::Ordering::Relaxed);
        let bound = u64::try_from(longer_than.as_nanos()).unwrap_or(u64::MAX);
        let guard = if since != 0 && wait_clock().saturating_sub(since) >= bound {
            self.lock.read()
        } else {
            self.lock.read_recursive()
        };
        PlainReadGuard {
            guard,
            _holds: self.made.taken(Held::Shared),
        }
    }

    /// The value for writing, waiting for every reader and writer to finish. Ordered as a wait
    /// even when the lock happens to be free: what can deadlock is what it may do.
    #[cfg_attr(debug_assertions, track_caller)]
    pub fn write(&self) -> PlainWriteGuard<'_, T> {
        self.made.wait(Wait::Exclusive);
        let guard = match self.lock.try_write() {
            Some(guard) => guard,
            None => {
                let stamp = wait_clock();
                self.note_waiting(|waiting| waiting.push(stamp));
                let guard = self.lock.write();
                self.note_waiting(|waiting| {
                    if let Some(at) = waiting.iter().position(|&s| s == stamp) {
                        waiting.swap_remove(at);
                    }
                });
                guard
            }
        };
        PlainWriteGuard {
            guard,
            _holds: self.made.taken(Held::Exclusive),
        }
    }

    /// Change the writers that wait, and publish when the one that has waited longest began to.
    fn note_waiting(&self, change: impl FnOnce(&mut Vec<u64>)) {
        let mut waiting = self.waiting.lock();
        change(&mut waiting);
        let oldest = waiting.iter().copied().min().unwrap_or(0);
        self.oldest_writer_since
            .store(oldest, core::sync::atomic::Ordering::Relaxed);
    }

    /// How the lock is held and how long its oldest writer has waited, as of now: what a report
    /// of a thread that stopped says about the lock it may be stopped on
    /// ([`crate::liveness`]). Read without taking the lock, so it is never a decision: each
    /// half can be stale by the time the other is read.
    pub fn contention(&self) -> LockContention {
        let since = self
            .oldest_writer_since
            .load(core::sync::atomic::Ordering::Relaxed);
        let oldest_writer_waiting = (since != 0)
            .then(|| std::time::Duration::from_nanos(wait_clock().saturating_sub(since)));
        // A writer that waits for readers to leave has already claimed the lock's writer bit, to
        // keep new readers out (`parking_lot`'s `lock_exclusive_slow`), so while one waits the bit
        // no longer says who holds the lock: readers that have not left, or a writer before it.
        let held = if !self.lock.is_locked() {
            LockHeld::Free
        } else if oldest_writer_waiting.is_some() {
            LockHeld::HeldWithAWriterWaiting
        } else if self.lock.is_locked_exclusive() {
            LockHeld::Exclusive
        } else {
            LockHeld::Shared
        };
        LockContention {
            held,
            oldest_writer_waiting,
        }
    }
}

/// How a [`PlainRwLock`] is held at one moment ([`PlainRwLock::contention`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockHeld {
    /// Nobody holds it.
    Free,
    /// One or more readers hold it, and no writer waits.
    Shared,
    /// A writer holds it, and no other writer waits.
    Exclusive,
    /// It is held and a writer waits for it. The waiting writer has claimed the lock's writer
    /// bit, so whether readers or another writer hold it cannot be read without taking it.
    HeldWithAWriterWaiting,
}

/// What [`PlainRwLock::contention`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockContention {
    /// How the lock is held.
    pub held: LockHeld,
    /// How long the writer that has waited longest has waited, or `None` when no writer waits.
    /// Only a writer that found the lock taken waits, so a writer that got in at once is never
    /// counted.
    pub oldest_writer_waiting: Option<std::time::Duration>,
}

impl core::fmt::Display for LockContention {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let held = match self.held {
            LockHeld::Free => "free",
            LockHeld::Shared => "held for reading",
            LockHeld::Exclusive => "held for writing",
            LockHeld::HeldWithAWriterWaiting => "held",
        };
        match self.oldest_writer_waiting {
            Some(waited) => write!(
                f,
                "{held}, a writer has waited {}",
                crate::liveness::Seconds(waited)
            ),
            None => write!(f, "{held}, no writer waits"),
        }
    }
}

/// What [`PlainRwLock::read`] holds the lock with.
pub struct PlainReadGuard<'a, T> {
    guard: parking_lot::RwLockReadGuard<'a, T>,
    _holds: Holds,
}

impl<T> core::ops::Deref for PlainReadGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

/// What [`PlainRwLock::write`] holds the lock with.
pub struct PlainWriteGuard<'a, T> {
    guard: parking_lot::RwLockWriteGuard<'a, T>,
    _holds: Holds,
}

impl<T> core::ops::Deref for PlainWriteGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> core::ops::DerefMut for PlainWriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

impl<T: Default> Default for PlainRwLock<T> {
    #[cfg_attr(debug_assertions, track_caller)]
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> core::fmt::Debug for PlainRwLock<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("PlainRwLock")
    }
}

/// This engine's locks as a family of the session core's ([`LockFamily`], [`RwLockFamily`]), for
/// the state a core crate keeps under the engine's locks: [`PlainMutex`] and [`PlainRwLock`], so
/// what the router core keeps is locked as this engine locks its own, readers sharing a
/// [`PlainRwLock`] as they do here. A lock made through it is classed by where its maker was
/// called, as one made directly is.
#[derive(Clone, Copy, Debug)]
pub enum PlainLocks {}

impl LockFamily for PlainLocks {
    type Lock<T> = PlainMutex<T>;

    #[cfg_attr(debug_assertions, track_caller)]
    unsafe fn init_at<T>(
        place: NonNull<PlainMutex<T>>,
        make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: `place` is valid for writes of the lock (the caller's contract), and the lock may
        // be made beside its place and moved into it, since it does not point at itself.
        unsafe { place.as_ptr().write(PlainMutex::new(made_value(make))) }
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn with<T, R>(lock: &PlainMutex<T>, f: impl FnOnce(&mut T) -> R) -> R {
        lock.with(f)
    }
}

impl RwLockFamily for PlainLocks {
    type RwLock<T> = PlainRwLock<T>;

    #[cfg_attr(debug_assertions, track_caller)]
    unsafe fn init_rw_at<T>(
        place: NonNull<PlainRwLock<T>>,
        make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: as for `init_at`.
        unsafe { place.as_ptr().write(PlainRwLock::new(made_value(make))) }
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn read<T, R>(lock: &PlainRwLock<T>, f: impl FnOnce(&T) -> R) -> R {
        f(&lock.read())
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn write<T, R>(lock: &PlainRwLock<T>, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut lock.write())
    }
}

#[cfg(feature = "routing-peer")]
impl wz_router_core::router_locks::RouterLocks for PlainLocks {
    type Guard<'a, T: 'a> = PlainGuard<'a, T>;
    type ReadGuard<'a, T: 'a> = PlainReadGuard<'a, T>;
    type WriteGuard<'a, T: 'a> = PlainWriteGuard<'a, T>;
    type Contention = LockContention;

    #[cfg_attr(debug_assertions, track_caller)]
    fn mutex<T>(value: T) -> PlainMutex<T> {
        PlainMutex::new(value)
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn rw_lock<T>(value: T) -> PlainRwLock<T> {
        PlainRwLock::new(value)
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn guard<'a, T: 'a>(lock: &'a PlainMutex<T>) -> PlainGuard<'a, T> {
        lock.guard()
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn try_with<T, R>(lock: &PlainMutex<T>, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        lock.try_with(f)
    }

    fn is_held<T>(lock: &PlainMutex<T>) -> bool {
        lock.is_held()
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn read_guard<'a, T: 'a>(lock: &'a PlainRwLock<T>) -> PlainReadGuard<'a, T> {
        lock.read()
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn write_guard<'a, T: 'a>(lock: &'a PlainRwLock<T>) -> PlainWriteGuard<'a, T> {
        lock.write()
    }

    #[cfg_attr(debug_assertions, track_caller)]
    fn read_behind_a_writer_waiting<'a, T: 'a>(
        lock: &'a PlainRwLock<T>,
        longer_than: std::time::Duration,
    ) -> PlainReadGuard<'a, T> {
        lock.read_behind_a_writer_waiting(longer_than)
    }

    fn contention<T>(lock: &PlainRwLock<T>) -> LockContention {
        lock.contention()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// A reader-writer lock of the family, made in place as a core crate makes one.
    fn family_rw_lock(value: u64) -> PlainRwLock<u64> {
        let mut place = MaybeUninit::<PlainRwLock<u64>>::uninit();
        // SAFETY: the place is valid for writes of the lock, and nothing was in it.
        unsafe {
            PlainLocks::init_rw_at(
                NonNull::from(&mut place).cast::<PlainRwLock<u64>>(),
                |slot| slot.write(value),
            );
            place.assume_init()
        }
    }

    /// A read through the family shares the lock: while one thread holds it to read, another
    /// thread reads it too. Turned red by a family whose read takes the lock alone, which this
    /// waits ten seconds for and then fails rather than hangs.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the threads contend on parking_lot's lock, whose word lock keeps a queue pointer in an integer, which strict provenance refuses"
    )]
    fn a_read_through_the_family_shares_the_lock_with_another_thread_s_read() {
        let lock = family_rw_lock(5);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            PlainLocks::read(&lock, |held| {
                assert_eq!(*held, 5);
                let lock = &lock;
                scope.spawn(move || PlainLocks::read(lock, |value| tx.send(*value).unwrap()));
                assert_eq!(
                    rx.recv_timeout(Duration::from_secs(10)),
                    Ok(5),
                    "a second reader got in while the first held the lock"
                );
            });
        });
    }

    /// The router's family over this engine's locks: a held mutex is not taken again by a take
    /// that does not wait and reads as held, two read guards hold the lock at once, a write guard's
    /// change is what the reads after it see, and a report of the lock is the lock's own. Turned
    /// red by a method of the family that answers for another lock or another kind of hold.
    #[cfg(feature = "routing-peer")]
    #[test]
    fn the_router_family_holds_guards_and_answers_for_the_engine_s_own_locks() {
        use wz_router_core::router_locks::RouterLocks;
        let mutex = <PlainLocks as RouterLocks>::mutex(1u64);
        {
            let mut held = PlainLocks::guard(&mutex);
            *held += 1;
            assert!(PlainLocks::is_held(&mutex));
            assert_eq!(PlainLocks::try_with(&mutex, |value| *value), None);
        }
        assert!(!PlainLocks::is_held(&mutex));
        assert_eq!(PlainLocks::try_with(&mutex, |value| *value), Some(2));
        let lock = <PlainLocks as RouterLocks>::rw_lock(5u64);
        {
            let first = PlainLocks::read_guard(&lock);
            let second = PlainLocks::read_guard(&lock);
            assert_eq!((*first, *second), (5, 5), "two reads hold the lock at once");
            assert_eq!(PlainLocks::contention(&lock).held, LockHeld::Shared);
        }
        *PlainLocks::write_guard(&lock) += 1;
        let read = PlainLocks::read_behind_a_writer_waiting(&lock, Duration::from_secs(1));
        assert_eq!(*read, 6);
        drop(read);
        assert_eq!(PlainLocks::contention(&lock), lock.contention());
    }

    /// A write through the family is what every read after it sees, and the family's mutex hands
    /// its value to one holder at a time with what the last one left.
    #[test]
    fn the_family_s_writes_are_read_after_them() {
        let lock = family_rw_lock(1);
        PlainLocks::write(&lock, |value| *value += 6);
        assert_eq!(PlainLocks::read(&lock, |value| *value), 7);
        let mut place = MaybeUninit::<PlainMutex<u64>>::uninit();
        // SAFETY: as in `family_rw_lock`.
        let mutex = unsafe {
            PlainLocks::init_at(
                NonNull::from(&mut place).cast::<PlainMutex<u64>>(),
                |slot| slot.write(2),
            );
            place.assume_init()
        };
        PlainLocks::with(&mutex, |value| *value *= 3);
        assert_eq!(PlainLocks::with(&mutex, |value| *value), 6);
    }

    /// Readers on eight threads, each holding the lock for a millisecond and taking it again at
    /// once, never leave it unread together, so with the recursive read alone a writer waits for as
    /// long as they read. With [`PlainRwLock::read_behind_a_writer_waiting`] a writer gets in about
    /// when it has waited the bound and the reads under way have ended: twenty writes, each far under
    /// a second. A writer that does not get in fails the test at ten seconds and does not hang it.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the threads contend on parking_lot's lock, whose word lock keeps a queue pointer in an integer, which strict provenance refuses"
    )]
    fn a_writer_gets_in_past_readers_that_never_leave_the_lock_unread() {
        const BOUND: Duration = Duration::from_millis(10);
        let lock = Arc::new(PlainRwLock::new(0u64));
        let reading = Arc::new(AtomicBool::new(true));
        let readers: Vec<_> = (0..8)
            .map(|_| {
                let (lock, reading) = (Arc::clone(&lock), Arc::clone(&reading));
                std::thread::spawn(move || {
                    while reading.load(Ordering::Acquire) {
                        let guard = lock.read_behind_a_writer_waiting(BOUND);
                        std::thread::sleep(Duration::from_millis(1));
                        std::hint::black_box(*guard);
                    }
                })
            })
            .collect();
        std::thread::sleep(Duration::from_millis(20));
        let (done, finished) = std::sync::mpsc::channel();
        let writer = {
            let lock = Arc::clone(&lock);
            std::thread::spawn(move || {
                let mut longest = Duration::ZERO;
                for round in 0..20u64 {
                    let began = Instant::now();
                    *lock.write() = round;
                    longest = longest.max(began.elapsed());
                }
                let _ = done.send(longest);
            })
        };
        let longest = finished.recv_timeout(Duration::from_secs(10));
        reading.store(false, Ordering::Release);
        let longest = longest.expect("the writer got in twenty times within ten seconds");
        writer.join().expect("the writer finishes");
        for reader in readers {
            reader.join().expect("a reader finishes");
        }
        assert!(
            longest < Duration::from_secs(1),
            "a writer waited {longest:?} for readers that never left the lock unread"
        );
        assert_eq!(*lock.read(), 19, "every write got in");
    }

    /// A writer that waited leaves no record behind it, so that once no writer waits a reader takes
    /// the recursive read again and does not queue behind a writer that has gone.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the threads contend on parking_lot's lock, whose word lock keeps a queue pointer in an integer, which strict provenance refuses"
    )]
    fn a_writer_that_waited_is_forgotten_once_it_got_in() {
        let lock = Arc::new(PlainRwLock::new(0u64));
        let held = lock.read();
        let writer = {
            let lock = Arc::clone(&lock);
            std::thread::spawn(move || *lock.write() = 1)
        };
        while lock.oldest_writer_since.load(Ordering::Relaxed) == 0 {
            std::thread::yield_now();
        }
        drop(held);
        writer.join().expect("the writer finishes");
        assert_eq!(lock.oldest_writer_since.load(Ordering::Relaxed), 0);
        assert!(lock.waiting.lock().is_empty());
        assert_eq!(*lock.read_behind_a_writer_waiting(Duration::ZERO), 1);
    }

    /// What a report says of a lock is what the lock is doing: free; held for reading; held with
    /// a writer queued behind the reader, whose wait grows while the reader holds on (the holder's
    /// kind is not claimed then, as the waiting writer has taken the writer bit); and free again
    /// with no writer once both have gone.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the threads contend on parking_lot's lock, whose word lock keeps a queue pointer in an integer, which strict provenance refuses"
    )]
    fn contention_reads_the_holder_and_the_writer_that_waits() {
        let lock = Arc::new(PlainRwLock::new(0u64));
        assert_eq!(
            lock.contention(),
            LockContention {
                held: LockHeld::Free,
                oldest_writer_waiting: None,
            }
        );
        let held = lock.read();
        assert_eq!(lock.contention().held, LockHeld::Shared);
        let writer = {
            let lock = Arc::clone(&lock);
            std::thread::spawn(move || *lock.write() = 1)
        };
        while lock.oldest_writer_since.load(Ordering::Relaxed) == 0 {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(20));
        let seen = lock.contention();
        assert_eq!(seen.held, LockHeld::HeldWithAWriterWaiting);
        let waited = seen
            .oldest_writer_waiting
            .expect("the writer queued behind the reader is counted");
        assert!(waited >= Duration::from_millis(20), "waited {waited:?}");
        assert!(
            seen.to_string().starts_with("held, a writer has waited "),
            "{seen}"
        );
        drop(held);
        writer.join().expect("the writer finishes");
        assert_eq!(
            lock.contention(),
            LockContention {
                held: LockHeld::Free,
                oldest_writer_waiting: None,
            }
        );
        assert_eq!(lock.contention().to_string(), "free, no writer waits");
    }
}
