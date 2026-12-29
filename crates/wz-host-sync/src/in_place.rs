// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lock, the condition variable and the reader-writer lock in their own bytes: a word or two
//! of their owner's, each waited on where it lies, so making, taking, waiting on and notifying
//! one takes no memory, and a value that is one may move while no thread holds it. Every build
//! holds these, with `std` or without (the crate root's names).
//!
//! A target with no host (an image's) has [`Mutex`] and its guards alone, over a raw lock of its
//! build's ([`crate::RawMutex`]); the condition variable and the reader-writer lock wait on the
//! host's words.
//!
//! A holder that panics lets the lock go when its guard drops, and the lock is handed out again as
//! the holder left it: no lock is poisoned (the crate root says why). A build that aborts on a
//! panic never lets a lock go that way.

use core::cell::UnsafeCell;
use core::fmt;
use core::marker::PhantomData;
use core::mem::{ManuallyDrop, MaybeUninit};
use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};
#[cfg(any(unix, windows))]
use core::sync::atomic::Ordering;
#[cfg(any(unix, windows))]
use core::time::Duration;

#[cfg(any(unix, windows))]
use crate::{monotonic_ns, sys, word::AtomicU32, RawCondvar};
use crate::{ConstRawMutex, HostLock, NotedRawMutex, RawMutex};

/// A value behind a raw lock (`R`, the build's [`HostLock`] unless named), reached through a
/// guard: the shape of `std::sync::Mutex`, without its poisoning.
// The raw lock lies first, at the mutex's own address whatever the value is, so a take and a guard's
// release hand the raw lock the mutex's address as it is. The compiler's own layout puts it after a
// value of a larger alignment, at an offset of each value type's own that every release would add.
#[repr(C)]
pub struct Mutex<T, R: RawMutex = HostLock> {
    raw: R,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only through a guard, and the raw lock lets one thread hold a guard
// at a time (`RawMutex`'s contract).
unsafe impl<T: Send, R: RawMutex + Sync> Sync for Mutex<T, R> {}

impl<T> Mutex<T> {
    /// `value`, behind a lock of the build's ([`HostLock`]) no thread holds. Made only over that
    /// lock, as `HashMap::new` is only over its default hasher, so a caller that names no raw lock
    /// gets the build's.
    pub const fn new(value: T) -> Self {
        Self::const_new(<HostLock as ConstRawMutex>::INIT, value)
    }
}

/// A [`Mutex`] that keeps threads out in every build, one of one thread too, whose own lock is a flag
/// ([`HostLock`]): what a value several of the program's threads may call at once is held behind.
#[cfg(any(unix, windows))]
pub type ThreadsMutex<T> = Mutex<T, crate::RawLock>;

/// The guard of a [`ThreadsMutex`].
#[cfg(any(unix, windows))]
pub type ThreadsMutexGuard<'a, T> = MutexGuard<'a, T, crate::RawLock>;

#[cfg(any(unix, windows))]
impl<T> Mutex<T, crate::RawLock> {
    /// `value`, behind a lock of threads no thread holds. Named apart from [`Mutex::new`], which in
    /// a build of one thread makes the flag, so the caller that needs threads kept out says so.
    pub const fn for_threads(value: T) -> Self {
        Self::const_new(crate::RawLock::new(), value)
    }
}

impl<T, R: RawMutex> Mutex<T, R> {
    /// `value`, behind `raw`, which no thread holds: the lock over a raw lock the caller names. A
    /// raw lock that is not a [`ConstRawMutex`] is handed in only by the module that makes it, to
    /// make it where the mutex then stays before the mutex is reached ([`Self::raw`]).
    pub const fn const_new(raw: R, value: T) -> Self {
        Self {
            raw,
            value: UnsafeCell::new(value),
        }
    }

    /// A mutex made in `place` around the value `make` writes in the place it is handed and
    /// lends back: neither the value nor the mutex is a value of its own on a stack. A maker that
    /// lends back anything but the place it was handed has not written it there, and is refused
    /// with a panic.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it, and what it held is
    /// overwritten without being dropped. A maker that panics leaves `place` as unwritten. A mutex
    /// over a raw lock that is not a [`ConstRawMutex`] is not moved from `place` until it is
    /// dropped there ([`RawMutex::init_at`]).
    pub unsafe fn init_at(place: NonNull<Self>, make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T) {
        // SAFETY: the caller's contract is `init_lock_at`'s, and the value's place it hands back is
        // written by `make` before anything reads it.
        unsafe {
            let field = Self::init_lock_at(place);
            let made: *const T = make(&mut *field.as_ptr().cast::<MaybeUninit<T>>());
            assert!(
                core::ptr::eq(made, field.as_ptr()),
                "the value is written in the place it was handed"
            );
        }
    }

    /// A mutex made in `place` in two steps: the lock, which no thread holds, now, and the place of
    /// its value handed back for the caller to write there, so a value of many parts is written
    /// part by part where it stays and never whole in a frame on its way.
    ///
    /// # Safety
    /// As for [`Self::init_at`]; and the caller writes a whole `T` at the place handed back before
    /// the mutex is taken, dropped, or reached by another thread.
    pub unsafe fn init_lock_at(place: NonNull<Self>) -> NonNull<T> {
        let at = place.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` (the caller's contract): the raw lock is made
        // in its place, which stays where the mutex does, the other fields are written once each,
        // and every place lies inside `at` (`UnsafeCell<T>` has the layout of `T`), so none is null.
        unsafe {
            R::init_at(NonNull::new_unchecked(addr_of_mut!((*at).raw)));
            NonNull::new_unchecked(addr_of_mut!((*at).value).cast::<T>())
        }
    }

    /// Wait until the lock is the calling thread's: the raw lock's take, in line, which is a call of
    /// the raw lock's one body ([`RawMutex::lock`]), so no body of this is made for each value type.
    #[inline]
    pub fn lock(&self) -> MutexGuard<'_, T, R> {
        self.raw.lock();
        MutexGuard::taken(self)
    }

    /// The lock, when no thread holds it: `None` without waiting when one does (this one
    /// included: the lock is not reentrant).
    #[inline]
    pub fn try_lock(&self) -> Option<MutexGuard<'_, T, R>> {
        if self.raw.try_lock() {
            Some(MutexGuard::taken(self))
        } else {
            None
        }
    }

    /// The lock within `wait_ns` of waiting for it ([`RawMutex::try_lock_for`]): `None` once that
    /// time ran out with another thread holding it.
    #[inline]
    pub fn try_lock_for(&self, wait_ns: u64) -> Option<MutexGuard<'_, T, R>> {
        if self.raw.try_lock_for(wait_ns) {
            Some(MutexGuard::taken(self))
        } else {
            None
        }
    }

    /// [`Self::lock`], as the host's and a kernel's locks answer it: every take of `RawLock` is a
    /// call of its one body already, so a caller with many sites has no other take to choose.
    pub fn lock_called(&self) -> CalledGuard<'_, T, R> {
        self.lock()
    }

    /// `f` on the value with the lock held. What `f` returns is let go of after the lock is.
    pub fn with_called<V>(&self, f: impl FnOnce(&mut T) -> V) -> V {
        f(&mut self.lock())
    }

    /// The lock as `take` takes it: a take of this lock made out of line, by a call that waits for
    /// something of its own before it takes the lock. The guard the call hands back is let go of
    /// without a release and made again here, where the lock lies, so a caller this is in line at
    /// reaches the value at a place it knows already and not through the pointer the call handed
    /// back, which would hold a register at every use of the guard.
    ///
    /// # Safety
    /// `take` hands back a guard of this lock.
    #[inline]
    pub unsafe fn lock_by<'a>(
        &'a self,
        take: impl FnOnce() -> MutexGuard<'a, T, R>,
    ) -> MutexGuard<'a, T, R> {
        let held = ManuallyDrop::new(take());
        debug_assert!(
            core::ptr::eq(held.mutex, self),
            "the guard handed back is of this lock"
        );
        MutexGuard {
            mutex: self,
            _value: PhantomData,
        }
    }

    /// The guard of a hold whose own guard was forgotten, made again where the lock lies: for a
    /// caller that reaches the lock by a reference it keeps already, and keeps no second one in a
    /// guard beside it.
    ///
    /// # Safety
    /// The lock is held, by a guard of it that was forgotten and that no other call of this made
    /// again.
    #[inline]
    pub unsafe fn held_again(&self) -> MutexGuard<'_, T, R> {
        MutexGuard::taken(self)
    }

    /// The value, through the only reference there is.
    pub fn get_mut(&mut self) -> &mut T {
        self.value.get_mut()
    }

    /// Where the value lies, with the lock not taken: for a caller that another guard of its own
    /// keeps every other holder of the value out. The place is the caller's to read and write as the
    /// value's one holder would; a guard made meanwhile reaches the same place.
    #[inline]
    pub fn data_ptr(&self) -> *mut T {
        self.value.get()
    }

    /// The raw lock, which a condition variable of its kind waits on with the lock held
    /// ([`MutexGuard::mutex`]), or which the module that handed it in unmade makes in place.
    ///
    /// # Safety
    /// The raw lock is let go only by the guard that took it: a caller that lets it go itself, or
    /// takes it outside a guard, keeps the hold it reaches it under as a guard does.
    pub unsafe fn raw(&self) -> &R {
        &self.raw
    }
}

impl<T, R: NotedRawMutex> Mutex<T, R> {
    /// [`Self::lock`], with the notes left to the hold the take was handed, which the holder makes
    /// before it lets go ([`NotedRawMutex::lock_noted`]): none for a take of a free lock.
    #[inline]
    pub fn lock_noted(&self) -> (MutexGuard<'_, T, R>, u8) {
        let notes = self.raw.lock_noted();
        (MutexGuard::taken(self), notes)
    }

    /// [`Self::lock_noted`] within `wait_ns` of waiting for it
    /// ([`NotedRawMutex::try_lock_noted_for`]): `None` once that time ran out with another thread
    /// holding it.
    #[inline]
    pub fn try_lock_noted_for(&self, wait_ns: u64) -> Option<(MutexGuard<'_, T, R>, u8)> {
        let notes = self.raw.try_lock_noted_for(wait_ns)?;
        Some((MutexGuard::taken(self), notes))
    }

    /// Leave `notes` to the lock's holder ([`NotedRawMutex::leave`]): `None` while one holds it,
    /// whose let go is handed them ([`MutexGuard::unlock_noted`]); the lock, taken by this leave,
    /// where none did, the notes kept by nobody and the caller's to make.
    #[inline]
    pub fn leave(&self, notes: u8) -> Option<MutexGuard<'_, T, R>> {
        if self.raw.leave(notes) {
            Some(MutexGuard::taken(self))
        } else {
            None
        }
    }

    /// Leave `notes` to the lock's holder where one has it, the lock never taken
    /// ([`NotedRawMutex::leave_held`]): whether one had it.
    #[inline]
    pub fn leave_held(&self, notes: u8) -> bool {
        self.raw.leave_held(notes)
    }

    /// The notes left to the lock now ([`NotedRawMutex::noted`]).
    pub fn noted(&self) -> u8 {
        self.raw.noted()
    }
}

impl<T, R: ConstRawMutex> Mutex<T, R> {
    /// The value, the lock gone: a raw lock that may move, as this one is moved here.
    pub fn into_inner(self) -> T {
        self.value.into_inner()
    }
}

impl<T: Default, R: ConstRawMutex> Default for Mutex<T, R> {
    fn default() -> Self {
        Self::const_new(R::INIT, T::default())
    }
}

impl<T, R: RawMutex> fmt::Debug for Mutex<T, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mutex").finish_non_exhaustive()
    }
}

/// What [`Mutex::lock`] hands back; the lock is let go when it is dropped. Shared between threads
/// only when the value is (`&mut T` is `Sync` exactly when `T` is), as `std`'s guard is.
pub struct MutexGuard<'a, T, R: RawMutex = HostLock> {
    mutex: &'a Mutex<T, R>,
    _value: PhantomData<&'a mut T>,
}

impl<'a, T, R: RawMutex> MutexGuard<'a, T, R> {
    /// The guard of `mutex`, which the calling thread has just taken.
    #[inline]
    fn taken(mutex: &'a Mutex<T, R>) -> Self {
        Self {
            mutex,
            _value: PhantomData,
        }
    }

    /// The mutex this guard holds, as `lock_api`'s guard names it: an associated function, so a
    /// method of the value's of the same name is not shadowed.
    pub fn mutex(guard: &Self) -> &'a Mutex<T, R> {
        guard.mutex
    }

    /// Whether a thread may be waiting for this hold ([`RawMutex::is_awaited`]).
    #[inline]
    pub fn is_awaited(guard: &Self) -> bool {
        guard.mutex.raw.is_awaited()
    }
}

impl<'a, T, R: NotedRawMutex> MutexGuard<'a, T, R> {
    /// Let the lock go where no note was left to the hold ([`NotedRawMutex::unlock_noted`]): `Err`
    /// is the guard, still holding the lock, with the notes taken out of it, which the holder makes
    /// before it lets go again. An associated function, as [`Self::mutex`] is.
    #[inline]
    pub fn unlock_noted(guard: Self) -> Result<(), (Self, u8)> {
        let guard = ManuallyDrop::new(guard);
        // SAFETY: this guard holds the lock; it is let go of here or handed back holding it, and
        // its drop, which would let it go again, is not run.
        match unsafe { guard.mutex.raw.unlock_noted() } {
            0 => Ok(()),
            notes => Err((ManuallyDrop::into_inner(guard), notes)),
        }
    }

    /// The notes left to the hold so far, taken out of the lock ([`NotedRawMutex::take_notes`]).
    #[inline]
    pub fn take_notes(guard: &Self) -> u8 {
        // SAFETY: this guard holds the lock.
        unsafe { guard.mutex.raw.take_notes() }
    }
}

impl<T, R: RawMutex> Deref for MutexGuard<'_, T, R> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard holds the lock, so no other reference to the value is live.
        unsafe { &*self.mutex.value.get() }
    }
}

impl<T, R: RawMutex> DerefMut for MutexGuard<'_, T, R> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as for `deref`, and `&mut self` makes this the only one.
        unsafe { &mut *self.mutex.value.get() }
    }
}

impl<T, R: RawMutex> Drop for MutexGuard<'_, T, R> {
    /// Let the lock go: the raw lock's release (`RawLock`'s is a call of its one body).
    #[inline]
    fn drop(&mut self) {
        // SAFETY: this guard holds the lock it lets go.
        unsafe { self.mutex.raw.unlock() }
    }
}

/// What [`Mutex::lock_called`] hands back: the guard of every take, as the host's and a kernel's
/// locks answer it.
pub type CalledGuard<'a, T, R = HostLock> = MutexGuard<'a, T, R>;

#[cfg(any(unix, windows))]
/// A condition variable waited on with the guard of a [`Mutex`] over `R` (the build's [`HostLock`]
/// unless named): the shape of `std::sync::Condvar`.
pub struct Condvar<R: RawMutex = HostLock> {
    raw: RawCondvar<R>,
}

#[cfg(any(unix, windows))]
impl Condvar {
    /// A condition variable no thread waits on, over the build's lock, as [`Mutex::new`] is.
    pub const fn new() -> Self {
        Self::over()
    }
}

#[cfg(any(unix, windows))]
impl<R: RawMutex> Condvar<R> {
    /// A condition variable no thread waits on, over the raw lock the caller names.
    pub const fn over() -> Self {
        Self {
            raw: RawCondvar::over(),
        }
    }

    /// Let the guard's lock go, wait until notified, and take it again. A wake may come without
    /// a notification, so the caller waits in a loop on its own condition.
    pub fn wait<'a, T>(&self, guard: MutexGuard<'a, T, R>) -> MutexGuard<'a, T, R> {
        // SAFETY: the guard holds its lock, which the wait lets go and takes again before it
        // returns, so the guard still holds it after.
        unsafe { self.raw.wait(&guard.mutex.raw) };
        guard
    }

    /// [`Self::wait`] for at most `ms` milliseconds of the host's monotonic clock: the guard, and
    /// whether the time ran out with no notification. A wake may come early, so the caller waits
    /// in a loop on its own condition and its own deadline. The clock is not read for it where the
    /// system counts the time ([`RawCondvar::wait_for`]).
    pub fn wait_timeout_ms<'a, T>(
        &self,
        guard: MutexGuard<'a, T, R>,
        ms: u64,
    ) -> (MutexGuard<'a, T, R>, bool) {
        // SAFETY: as in `wait`.
        let ran_out = unsafe {
            self.raw
                .wait_for(&guard.mutex.raw, ms.saturating_mul(1_000_000))
        };
        (guard, ran_out)
    }

    /// Wait while `condition` holds of the value, for at most `timeout`: the guard, and whether
    /// the time ran out with the condition still holding.
    pub fn wait_timeout_while<'a, T>(
        &self,
        mut guard: MutexGuard<'a, T, R>,
        timeout: Duration,
        mut condition: impl FnMut(&mut T) -> bool,
    ) -> (MutexGuard<'a, T, R>, bool) {
        let timeout_ns = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        let deadline = monotonic_ns().saturating_add(timeout_ns);
        while condition(&mut guard) {
            if monotonic_ns() >= deadline {
                return (guard, true);
            }
            // SAFETY: as in `wait`.
            unsafe { self.raw.wait_until(&guard.mutex.raw, deadline) };
        }
        (guard, false)
    }

    /// Wake a waiting thread (every waiter, which their loops allow).
    #[inline]
    pub fn notify_one(&self) {
        self.raw.notify_one();
    }

    /// Wake every waiting thread. A notification no thread waits for reads the word and ends, in
    /// line at the caller; one that finds a waiter wakes it in [`RawCondvar`]'s one out-of-line
    /// body.
    #[inline]
    pub fn notify_all(&self) {
        self.raw.notify_all();
    }
}

#[cfg(any(unix, windows))]
impl<R: RawMutex> Default for Condvar<R> {
    fn default() -> Self {
        Self::over()
    }
}

#[cfg(any(unix, windows))]
impl<R: RawMutex> fmt::Debug for Condvar<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Condvar").finish_non_exhaustive()
    }
}

#[cfg(any(unix, windows))]
/// [`RwLock`]'s word: a writer holds it.
const WRITER: u32 = 1 << 31;
#[cfg(any(unix, windows))]
/// [`RwLock`]'s word: a writer waits for it, so a reader that comes now waits behind the writer.
const WRITER_WAITING: u32 = 1 << 30;
#[cfg(any(unix, windows))]
/// [`RwLock`]'s word: a reader waits for it, behind a writer that holds it or waits for it.
const READERS_WAITING: u32 = 1 << 29;
#[cfg(any(unix, windows))]
/// [`RwLock`]'s word: how many readers hold it.
const READERS: u32 = READERS_WAITING - 1;
#[cfg(any(unix, windows))]
/// [`RwLock`]'s word: a thread may sleep on it, so the release that ends the wait wakes them.
const WAITING: u32 = WRITER_WAITING | READERS_WAITING;

#[cfg(any(unix, windows))]
/// A value many threads read at once or one writes, behind one word: the shape of
/// `std::sync::RwLock`. A writer that waits holds off the readers that come after it, so a stream
/// of readers does not keep it waiting for good.
///
/// A thread that waits marks the word and sleeps on it; the marks stay until a release leaves the
/// word with no holder, which wakes every thread asleep on it, and each marks the word again if it
/// waits again. A writer takes the word with the marks it finds, since a thread that set one may
/// still be asleep, and its release is the one that wakes it.
pub struct RwLock<T> {
    raw: RawRwLock,
    value: UnsafeCell<T>,
}

// SAFETY: readers share `&T` across threads (`T: Sync`) and a writer has the value alone, which
// may be another thread than the one that made it (`T: Send`); the word lets in readers or one
// writer, never both.
#[cfg(any(unix, windows))]
unsafe impl<T: Send + Sync> Sync for RwLock<T> {}

#[cfg(any(unix, windows))]
impl<T> RwLock<T> {
    /// `value`, behind a lock no thread holds.
    pub const fn new(value: T) -> Self {
        Self {
            raw: RawRwLock::new(),
            value: UnsafeCell::new(value),
        }
    }

    /// Wait until no writer holds the lock or waits for it, and read.
    pub fn read(&self) -> RwLockReadGuard<'_, T> {
        self.raw.read(WRITER | WRITER_WAITING);
        RwLockReadGuard { lock: self }
    }

    /// Wait until no writer holds the lock, and read: a writer that waits is gone past, so a thread
    /// that reads may read again, which [`Self::read`] would leave waiting for the writer that waits
    /// for it. A stream of these readers may keep a writer waiting for good.
    pub fn read_recursive(&self) -> RwLockReadGuard<'_, T> {
        self.raw.read(WRITER);
        RwLockReadGuard { lock: self }
    }

    /// Wait until no thread holds the lock, and write.
    pub fn write(&self) -> RwLockWriteGuard<'_, T> {
        self.raw.write();
        RwLockWriteGuard { lock: self }
    }

    /// The value, through the only reference there is.
    pub fn get_mut(&mut self) -> &mut T {
        self.value.get_mut()
    }

    /// The value, the lock gone.
    pub fn into_inner(self) -> T {
        self.value.into_inner()
    }
}

#[cfg(any(unix, windows))]
/// [`RwLock`]'s word and what is done to it, whatever value the lock holds: the typed lock keeps
/// the casts to its value and nothing of the word, so a build of locks of many types links one
/// body of each wait. A take that finds the word free is one compare and swap, in line; one that
/// has to wait is out of line.
struct RawRwLock {
    state: AtomicU32,
}

#[cfg(any(unix, windows))]
impl RawRwLock {
    /// A word no thread holds or waits on.
    const fn new() -> Self {
        Self {
            state: AtomicU32::new(0),
        }
    }

    /// Wait until the word carries none of the marks `behind` (a writer that holds it, and one that
    /// waits for it where this reader is to wait behind it), and count a reader.
    #[inline]
    fn read(&self, behind: u32) {
        crate::preempt();
        let state = self.state.load(Ordering::Relaxed);
        if !Self::reader_may_enter(state, behind)
            || self
                .state
                .compare_exchange_weak(state, state + 1, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
        {
            self.read_contended(behind);
        }
    }

    /// Whether a reader may be counted on the word as it reads: it carries no mark of `behind`,
    /// and the count is below its top, which waits as behind a writer so it never runs into the
    /// marks.
    #[inline]
    fn reader_may_enter(state: u32, behind: u32) -> bool {
        state & behind == 0 && state & READERS != READERS
    }

    /// [`Self::read`] once the first try did not count the reader.
    #[cold]
    fn read_contended(&self, behind: u32) {
        let mut state = self.state.load(Ordering::Relaxed);
        loop {
            if Self::reader_may_enter(state, behind) {
                match self.state.compare_exchange_weak(
                    state,
                    state + 1,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return,
                    Err(now) => state = now,
                }
            } else {
                state = self.wait_marked(state, READERS_WAITING);
            }
        }
    }

    /// Wait until no thread holds the word, and hold it as its writer.
    #[inline]
    fn write(&self) {
        crate::preempt();
        let state = self.state.load(Ordering::Relaxed);
        if state & (WRITER | READERS) != 0
            || self
                .state
                .compare_exchange_weak(state, state | WRITER, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
        {
            self.write_contended();
        }
    }

    /// [`Self::write`] once the first try did not take the word.
    #[cold]
    fn write_contended(&self) {
        let mut state = self.state.load(Ordering::Relaxed);
        loop {
            if state & (WRITER | READERS) == 0 {
                match self.state.compare_exchange_weak(
                    state,
                    state | WRITER,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return,
                    Err(now) => state = now,
                }
            } else {
                state = self.wait_marked(state, WRITER_WAITING);
            }
        }
    }

    /// Mark the word, read as `state`, with `mark` and sleep while it reads so: the word as it
    /// reads after, for the caller to try again. A word that moved before the mark was set is
    /// answered at once.
    fn wait_marked(&self, state: u32, mark: u32) -> u32 {
        let marked = state | mark;
        if marked != state {
            if let Err(now) = self.state.compare_exchange_weak(
                state,
                marked,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                return now;
            }
        }
        sys::wait(&self.state, marked, None);
        self.state.load(Ordering::Relaxed)
    }

    /// Uncount a reader. The last reader out wakes the threads that wait for none to be left. The
    /// marks stay, so a waiting writer still comes before a reader that comes now.
    #[inline]
    fn read_unlock(&self) {
        crate::preempt();
        let state = self.state.fetch_sub(1, Ordering::Release);
        if state & READERS == 1 && state & WAITING != 0 {
            sys::wake_all(&self.state);
        }
    }

    /// Let the writer's hold go. Every mark goes with it, and every thread asleep on the word is
    /// woken: each that still has to wait marks the word again.
    #[inline]
    fn write_unlock(&self) {
        crate::preempt();
        if self.state.swap(0, Ordering::Release) & WAITING != 0 {
            sys::wake_all(&self.state);
        }
    }
}

#[cfg(any(unix, windows))]
impl<T: Default> Default for RwLock<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

#[cfg(any(unix, windows))]
impl<T> fmt::Debug for RwLock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RwLock").finish_non_exhaustive()
    }
}

#[cfg(any(unix, windows))]
/// What [`RwLock::read`] hands back; the read ends when it is dropped.
pub struct RwLockReadGuard<'a, T> {
    lock: &'a RwLock<T>,
}

#[cfg(any(unix, windows))]
impl<T> Deref for RwLockReadGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard is one of the readers the word counts, so no writer has the value.
        unsafe { &*self.lock.value.get() }
    }
}

#[cfg(any(unix, windows))]
impl<T> Drop for RwLockReadGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.raw.read_unlock();
    }
}

#[cfg(any(unix, windows))]
/// What [`RwLock::write`] hands back; the write ends when it is dropped.
pub struct RwLockWriteGuard<'a, T> {
    lock: &'a RwLock<T>,
}

#[cfg(any(unix, windows))]
impl<T> Deref for RwLockWriteGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard is the writer the word names, so no other reference to the value is live.
        unsafe { &*self.lock.value.get() }
    }
}

#[cfg(any(unix, windows))]
impl<T> DerefMut for RwLockWriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as for `deref`, and `&mut self` makes this the only one.
        unsafe { &mut *self.lock.value.get() }
    }
}

#[cfg(any(unix, windows))]
impl<T> Drop for RwLockWriteGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.raw.write_unlock();
    }
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    use core::panic::AssertUnwindSafe;
    use std::panic::catch_unwind;

    /// The raw lock lies at the mutex's own address over a value of every alignment and size, over
    /// the host's lock and over the flag, so a take and a release hand it the mutex's address with
    /// nothing added. Turned red by a mutex laid out by the compiler, which puts a value of a larger
    /// alignment than its raw lock's before it.
    #[test]
    fn the_raw_lock_lies_at_the_mutex_s_own_address() {
        assert_eq!(core::mem::offset_of!(Mutex<u8>, raw), 0);
        assert_eq!(core::mem::offset_of!(Mutex<u64>, raw), 0);
        assert_eq!(core::mem::offset_of!(Mutex<[u64; 4]>, raw), 0);
        assert_eq!(core::mem::offset_of!(Mutex<u128>, raw), 0);
        assert_eq!(core::mem::offset_of!(Mutex<u64, crate::Flag>, raw), 0);
        assert_eq!(core::mem::offset_of!(Mutex<u128, crate::Flag>, raw), 0);
        let mutex = Mutex::new(5_u64);
        // SAFETY: the raw lock is only compared by address, never taken or let go here.
        let raw: *const HostLock = unsafe { mutex.raw() };
        assert!(
            core::ptr::eq(raw.cast::<u8>(), (&mutex as *const Mutex<u64>).cast::<u8>()),
            "the raw lock's address is the mutex's"
        );
        assert_eq!(*mutex.lock(), 5, "the value lies beside it");
    }

    /// A take through `with_called` holds the lock for the closure alone: inside it the lock is
    /// held (a try is refused), after it the lock is free, and the closure's value is handed back.
    #[test]
    fn a_called_take_holds_the_lock_for_its_closure_and_lets_it_go() {
        let mutex = Mutex::new(1_u32);
        let held_inside = mutex.with_called(|value| {
            *value += 1;
            mutex.try_lock().is_none()
        });
        assert!(held_inside, "the lock is held while the closure runs");
        assert!(mutex.try_lock().is_some(), "the lock is free after it");
        assert_eq!(*mutex.lock(), 2, "the closure wrote the value");
        assert_eq!(mutex.with_called(|value| *value * 10), 20);
    }

    /// A guard made again by `lock_by` holds the lock the take it was handed took, until it drops:
    /// a try is refused while it lives, what was written through it is read after, and the lock is
    /// free once it drops. The CONTROL is the take inside, which holds the lock as `lock` does.
    /// Turned red by a `lock_by` that drops the guard it was handed (the lock is let go at once,
    /// so the try while the guard lives is given) or that releases nothing (the last try is
    /// refused).
    #[test]
    fn a_guard_made_again_by_lock_by_holds_the_lock_until_it_drops() {
        let mutex = Mutex::new(1_u32);
        // SAFETY: the take hands back a guard of `mutex`.
        let mut held = unsafe {
            mutex.lock_by(|| {
                let took = mutex.lock();
                assert!(
                    mutex.try_lock().is_none(),
                    "CONTROL: the take holds the lock"
                );
                took
            })
        };
        assert!(
            mutex.try_lock().is_none(),
            "the guard made again holds the lock"
        );
        *held = 2;
        drop(held);
        assert_eq!(
            mutex.try_lock().map(|value| *value),
            Some(2),
            "the lock is free once the guard drops, with what was written through it"
        );
    }

    /// A closure that panics under `with_called` lets the lock go, as a guard does, and the lock is
    /// taken again with what the closure wrote. Turned red by a called take that keeps the lock on
    /// an unwind.
    #[test]
    fn a_called_take_whose_closure_panics_lets_the_lock_go() {
        let mutex = Mutex::new(1_u32);
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            mutex.with_called(|value| {
                *value = 3;
                if *value == 3 {
                    panic!("the closure panics with the lock held");
                }
            })
        }));
        assert!(unwound.is_err(), "the closure panicked");
        assert_eq!(*mutex.try_lock().expect("the lock is free"), 3);
    }

    /// A mutex made in its place holds the value its maker wrote there, inside the mutex's own
    /// bytes, and its lock is the lock a mutex made by value has.
    #[test]
    fn a_mutex_made_in_its_place_holds_what_its_maker_wrote() {
        let mut place = MaybeUninit::<Mutex<u32>>::uninit();
        let start = place.as_ptr() as usize;
        let mut written = 0_usize;
        // SAFETY: the place is this frame's, unmoved until it is dropped below.
        unsafe {
            Mutex::<u32>::init_at(NonNull::from(&mut place).cast(), |value| {
                written = value.as_ptr() as usize;
                value.write(7)
            });
        }
        assert!(
            written >= start
                && written + core::mem::size_of::<u32>()
                    <= start + core::mem::size_of::<Mutex<u32>>(),
            "the value is written in the mutex's place"
        );
        // SAFETY: made above.
        let mutex = unsafe { place.assume_init_ref() };
        let guard = mutex.lock();
        assert!(mutex.try_lock().is_none(), "a held mutex is not given");
        drop(guard);
        assert_eq!(mutex.try_lock().map(|value| *value), Some(7));
        // SAFETY: `init_at` wrote the whole mutex into `place`, and it is dropped once.
        unsafe { place.assume_init_drop() };
    }

    /// A maker that lends back a place other than the one it was handed is refused.
    #[test]
    #[should_panic(expected = "the value is written in the place it was handed")]
    fn a_maker_that_writes_elsewhere_is_refused() {
        let elsewhere: &'static mut u32 = std::boxed::Box::leak(std::boxed::Box::new(0));
        let mut place = MaybeUninit::<Mutex<u32>>::uninit();
        // SAFETY: the place is this frame's; the panic leaves it unwritten and undropped.
        unsafe { Mutex::<u32>::init_at(NonNull::from(&mut place).cast(), |_| elsewhere) };
    }

    /// A mutex made in two steps, its lock first and its value written after at the place the lock
    /// handed back, holds and lets go as one made with a maker: the place lies inside the mutex's
    /// bytes, the lock is made free, and it hands out what was written there. Turned red by a
    /// place handed back outside the mutex, or by a lock made held.
    #[test]
    fn a_mutex_made_in_two_steps_holds_what_was_written_at_its_place() {
        let mut place = MaybeUninit::<Mutex<u32>>::uninit();
        let start = place.as_ptr() as usize;
        // SAFETY: the place is this frame's, unmoved until it is dropped below; the value is
        // written before the mutex is reached.
        let value = unsafe { Mutex::<u32>::init_lock_at(NonNull::from(&mut place).cast()) };
        let at = value.as_ptr() as usize;
        assert!(
            at >= start
                && at + core::mem::size_of::<u32>() <= start + core::mem::size_of::<Mutex<u32>>(),
            "the value's place lies in the mutex's place"
        );
        // SAFETY: the place handed back, written once before the mutex is reached.
        unsafe { value.as_ptr().write(9) };
        // SAFETY: the lock was made and its value written above.
        let mutex = unsafe { place.assume_init_ref() };
        let guard = mutex.lock();
        assert!(mutex.try_lock().is_none(), "a held mutex is not given");
        drop(guard);
        assert_eq!(mutex.try_lock().map(|value| *value), Some(9));
        // SAFETY: the whole mutex lies in `place`, and it is dropped once.
        unsafe { place.assume_init_drop() };
    }

    /// Locks of two value types each count on their own word, though one body takes both: a
    /// writer of one is let in while the other is read, and each word is clear once its guards
    /// go. Turned red by a word the typed locks share (the write waits for good) or by a release
    /// that leaves a count on its word.
    #[test]
    fn locks_of_two_types_each_count_on_their_own_word() {
        let small = RwLock::new(1_u8);
        let large = RwLock::new([7_u64; 4]);
        let read = small.read();
        *large.write() = [9; 4];
        assert_eq!(
            small.raw.state.load(Ordering::SeqCst),
            1,
            "the reader is counted on its own lock's word"
        );
        assert_eq!(*read, 1);
        drop(read);
        assert_eq!(small.raw.state.load(Ordering::SeqCst), 0);
        assert_eq!(large.raw.state.load(Ordering::SeqCst), 0);
        assert_eq!(large.read()[0], 9, "the write is read after it");
    }

    /// A lock whose holder panicked is let go by the unwind and handed out again as the holder left
    /// it, with no poison, and a lock taken and let go during an unwind is free after it. Turned red
    /// by a guard whose drop keeps the lock on an unwind (the try is refused).
    #[test]
    fn a_holder_that_panics_lets_the_in_place_lock_go() {
        let mutex = Mutex::new(1_u32);
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            let mut value = mutex.lock();
            *value = 2;
            panic!("the holder panics with the lock held");
        }));
        assert!(unwound.is_err(), "the holder panicked");
        assert_eq!(
            mutex.try_lock().map(|value| *value),
            Some(2),
            "the value as the holder left it"
        );

        /// Takes and lets go of the lock while the thread unwinds.
        struct TakesOnUnwind<'a>(&'a Mutex<u32>);
        impl Drop for TakesOnUnwind<'_> {
            fn drop(&mut self) {
                *self.0.lock() += 1;
            }
        }
        let calm = Mutex::new(0_u32);
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            let _takes = TakesOnUnwind(&calm);
            panic!("the thread unwinds before it takes the lock");
        }));
        assert!(unwound.is_err(), "the thread panicked");
        assert_eq!(
            calm.try_lock().map(|value| *value),
            Some(1),
            "the lock was taken during the unwind and let go"
        );
    }
}

/// The typed locks and the condition variable between threads, under every schedule of them the
/// model checker searches.
#[cfg(all(
    test,
    any(unix, windows),
    feature = "model",
    not(feature = "one-thread")
))]
mod models {
    use super::*;

    use core::sync::atomic::AtomicBool;

    use crate::model::{check, scope, switch_point};
    use crate::until_the_others_sleep;

    /// A thread that waits for a typed lock counts itself on the word, and the drop of the guard
    /// hands it the lock with what was written through it: by a guard of `lock` and by one of
    /// `lock_called`. Turned red by a release that does not let the word go or wakes no waiter (the
    /// run is a deadlock).
    #[test]
    fn a_waiter_on_a_typed_lock_is_counted_and_the_guard_wakes_it() {
        macro_rules! handed_over_by {
            ($take:ident) => {
                check(|| {
                    let mutex = Mutex::new(1_u32);
                    let mut held = mutex.$take();
                    assert!(mutex.try_lock().is_none(), "a held lock is not given");
                    *held = 2;
                    assert_eq!(
                        mutex.raw.state.load(Ordering::SeqCst),
                        crate::LOCKED,
                        "CONTROL: taken with no waiter"
                    );
                    scope(|threads| {
                        threads.spawn(|| *mutex.$take() += 1);
                        until_the_others_sleep();
                        assert_eq!(
                            mutex.raw.state.load(Ordering::SeqCst),
                            crate::LOCKED + crate::SLEEPER,
                            "the waiter counted itself"
                        );
                        drop(held);
                    });
                    assert_eq!(mutex.try_lock().map(|value| *value), Some(3));
                    assert_eq!(
                        mutex.raw.state.load(Ordering::SeqCst),
                        crate::UNLOCKED,
                        "nothing holds it"
                    );
                });
            };
        }
        handed_over_by!(lock);
        handed_over_by!(lock_called);
    }

    /// A waiter on the condition variable sees what its notifier wrote under the mutex, by
    /// `notify_one` and by `notify_all`, and a wait with a deadline ends on the notification at
    /// once: the clock, which moves only while every thread sleeps, has not moved. A wait nothing
    /// notifies ends at its deadline and says so. Turned red by a wait that misses a notification
    /// (the untimed one is a deadlock, the timed one runs out) or a timed wait that reads the time
    /// running out as a notification.
    #[test]
    fn a_waiter_sees_what_its_notifier_wrote_and_a_timed_wait_runs_out() {
        const WAIT: Duration = Duration::from_secs(5);
        for (all, timed) in [(false, false), (false, true), (true, false), (true, true)] {
            check(move || {
                let ready = Mutex::new(false);
                let changed = Condvar::new();
                let from = monotonic_ns();
                scope(|threads| {
                    threads.spawn(|| {
                        *ready.lock() = true;
                        if all {
                            changed.notify_all();
                        } else {
                            changed.notify_one();
                        }
                    });
                    let mut seen = ready.lock();
                    if timed {
                        let (held, ran_out) =
                            changed.wait_timeout_while(seen, WAIT, |ready| !*ready);
                        assert!(!ran_out, "the notification ended the wait");
                        seen = held;
                    } else {
                        while !*seen {
                            seen = changed.wait(seen);
                        }
                    }
                    assert!(*seen, "the wait ends once the flag is set");
                });
                assert_eq!(monotonic_ns(), from, "no wait ran to a deadline");
                let (still, ran_out) =
                    changed.wait_timeout_while(ready.lock(), WAIT, |ready| *ready);
                assert!(ran_out && *still, "nothing notified");
                assert_eq!(monotonic_ns() - from, 5_000_000_000);
            });
        }
    }

    /// Two readers hold the lock at once; a writer waits for both to leave, and a reader that
    /// comes while it waits waits behind it, so it reads what the writer wrote; once every guard
    /// is gone the word is clear. Turned red by a lock that lets a writer in beside a reader (the
    /// first read changes), a waiting writer that sets no mark (the late reader reads 1), or a
    /// release that loses a wake (a deadlock).
    #[test]
    fn readers_share_and_a_waiting_writer_comes_before_a_later_reader() {
        check(|| {
            let lock = RwLock::new(1_u32);
            let first = lock.read();
            let second = lock.read();
            assert_eq!(*first + *second, 2, "two readers at once");
            let read_late = AtomicBool::new(false);
            scope(|threads| {
                threads.spawn(|| *lock.write() = 2);
                until_the_others_sleep();
                assert_ne!(
                    lock.raw.state.load(Ordering::SeqCst) & WRITER_WAITING,
                    0,
                    "the writer marked its wait"
                );
                let late = threads.spawn(|| {
                    let read = *lock.read();
                    read_late.store(true, Ordering::SeqCst);
                    read
                });
                until_the_others_sleep();
                assert!(
                    !read_late.load(Ordering::SeqCst),
                    "a reader behind a waiting writer waits"
                );
                assert_eq!(*first, 1, "no write while readers hold the lock");
                drop(first);
                drop(second);
                assert_eq!(late.join(), 2, "read after the write");
            });
            assert_eq!(*lock.read(), 2);
            assert_eq!(
                lock.raw.state.load(Ordering::SeqCst),
                0,
                "nothing holds or waits"
            );
        });
    }

    /// A thread that reads takes the lock to read again while a writer waits for it, and the writer
    /// writes once both reads are let go. The CONTROL is the writer's mark, which a read that is not
    /// recursive waits behind. Turned red by a recursive read that waits behind a writer that waits
    /// (a deadlock: each waits for the other), or by a writer let in beside the reads.
    #[test]
    fn a_thread_that_reads_may_read_again_while_a_writer_waits() {
        check(|| {
            let lock = RwLock::new(1_u32);
            let first = lock.read_recursive();
            scope(|threads| {
                threads.spawn(|| *lock.write() = 2);
                until_the_others_sleep();
                assert_ne!(
                    lock.raw.state.load(Ordering::SeqCst) & WRITER_WAITING,
                    0,
                    "CONTROL: the writer marked its wait"
                );
                let again = lock.read_recursive();
                assert_eq!((*first, *again), (1, 1), "no write while it is read");
                drop(first);
                drop(again);
            });
            assert_eq!(
                *lock.read_recursive(),
                2,
                "the writer wrote after the reads"
            );
            assert_eq!(
                lock.raw.state.load(Ordering::SeqCst),
                0,
                "nothing holds or waits"
            );
        });
    }

    /// A writer excludes another writer and a reader, a recursive one as any: with a point between
    /// the read and the write of each addition, none is lost, and a reader reads one value however
    /// long it holds the lock. Turned red by a write let in beside a writer (an addition lost) or
    /// beside a reader (its two reads differ).
    #[test]
    fn a_writer_excludes_every_other_holder() {
        fn add(lock: &RwLock<u32>) {
            let mut value = lock.write();
            let seen = *value;
            switch_point();
            *value = seen + 1;
        }
        for read in [RwLock::read, RwLock::read_recursive] {
            check(move || {
                let lock = RwLock::new(0_u32);
                scope(|threads| {
                    threads.spawn(|| add(&lock));
                    threads.spawn(|| {
                        let value = read(&lock);
                        let seen = *value;
                        switch_point();
                        assert_eq!(seen, *value, "no write beside a reader");
                    });
                    add(&lock);
                });
                assert_eq!(*lock.read(), 2);
            });
        }
    }
}
