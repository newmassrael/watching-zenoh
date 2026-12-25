// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The MUTEX and CONDVAR family `z_ping.c` and `z_storage.c` synchronise with.
//!
//! ## Why these are hand-rolled rather than `std::sync::Mutex`
//!
//! zenoh-c's mutex is a C-shaped one: `z_mutex_lock` and `z_mutex_unlock` are
//! separate calls on a bare handle, and the program may hold the lock across an
//! arbitrary stretch of its own code — `z_ping.c` locks, publishes, waits on a
//! condvar and unlocks in three different functions. Rust's `Mutex` hands back a
//! guard whose lifetime IS the lock, which cannot model that: there is no frame
//! to keep the guard in.
//!
//! So the lock state is explicit — a flag, the host's lock that guards it and the
//! host's condition variable its waiters sleep on — and `lock` / `unlock` move
//! that flag. The host's lock is held only across the flag update, never across
//! the C program's critical section, so a C thread that locks and never unlocks
//! blocks other C threads exactly as `pthread_mutex` would.
//!
//! The lock and the condition variable are `wz-host-sync`'s raw ones, the words
//! the host's waiters sleep on, not `std::sync`'s: `std`'s read whether the
//! thread is panicking to poison the lock, a read that can itself panic, so a door
//! over them could panic though the program did nothing wrong.
//!
//! ## The condvar cannot hold a pointer, which decides its whole design
//!
//! `z_loaned_condvar_t` is FOUR bytes (measured; see
//! [`crate::abi::z_loaned_condvar_t`]). A handle does not fit, so a condvar is a
//! `u32` key into a process-wide registry and `z_condvar_loan` stays a plain
//! cast because the key sits at offset 0 of the owned form too. The registry is a
//! list of the live condvars under the host's lock, so it grows no table: an
//! insertion is a link, not a reservation that could overflow. A dropped
//! condvar's state is kept for the next one made ([`Registry`]), so the blocks
//! are as many as the condvars a program held at once.
//!
//! ## `wait` is a real condvar, and TWO mechanisms cover TWO different gaps
//!
//! `z_condvar_wait(cv, m)` must release `m` and block without losing a
//! concurrent `z_condvar_signal`. There are two ways to lose one, and each needs
//! its own mechanism:
//!
//! 1. The signal lands AFTER `m` is released but BEFORE the thread parks. Closed
//!    by the ORDER: take the condvar's own mutex FIRST, then unlock `m`, then
//!    wait. A signaller must take that same mutex, so it cannot fire in the gap.
//! 2. The signal lands BEFORE `z_condvar_wait` is called at all. Closed by the
//!    PENDING FLAG: the signaller sets it, the waiter consumes it and returns
//!    immediately instead of parking.
//!
//! The second one is a divergence from pthreads, taken deliberately and only
//! after measuring. `pthread_cond_signal` with no waiter is lost, and so was
//! this module until R311y540 — where upstream's own `z_ping.c` walked into it:
//! it publishes and THEN waits while the subscriber callback signals from the
//! drive thread, so a pong that returns before the main thread parks hangs the
//! program forever. Measured over 20 runs against a real zenoh-pico `z_pong`,
//! **wz completed 18 and the real `libzenohc.so` completed 20**; after the flag,
//! **both complete 20**. "The reference is racy too" was the available excuse
//! and the measurement refused it.
//!
//! Diverging here is safe in the direction that matters: it changes behaviour
//! ONLY where pthreads would lose the wakeup, and no caller can be relying on
//! that case, because the outcome there is a hang. It is a FLAG rather than a
//! count so a signal cannot be banked — "a signal arrived with nobody
//! listening" is one fact however many times it happened.
//!
//! The flag also carries the SPURIOUS-wakeup protection the generation counter
//! it replaced was providing: `wait_while` re-parks whenever the flag is clear.
//! `z_ping.c` needs that, because it calls `z_condvar_wait` with no predicate
//! loop of its own (zenoh-c's `examples/z_ping.c`, at both of its waits), so a
//! spurious return there records a bogus round-trip time.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use wz_host_sync::{HostLock, RawCondvar};

use crate::abi::{
    z_loaned_condvar_t, z_loaned_mutex_t, z_moved_condvar_t, z_moved_mutex_t, z_owned_condvar_t,
    z_owned_mutex_t, Handle,
};
use crate::ffi::{guard_val, guarded};
use crate::result::{ZResult, Z_EINVAL_MUTEX, Z_ENULL, Z_OK};

/// Behind a `z_owned_mutex_t` handle: an explicitly-held lock flag.
pub(crate) struct MutexState {
    /// Held only while `locked` is read or written, and released by a wait on
    /// `released`.
    guard: HostLock,
    /// Whether the C program holds the mutex. Read and written under `guard`, so
    /// relaxed: the lock orders it.
    locked: AtomicBool,
    released: RawCondvar,
}

impl MutexState {
    fn new() -> Self {
        Self {
            guard: HostLock::new(),
            locked: AtomicBool::new(false),
            released: RawCondvar::new(),
        }
    }

    /// Run `f` with `guard` held.
    fn under_guard<R>(&self, f: impl FnOnce() -> R) -> R {
        self.guard.lock();
        let out = f();
        // SAFETY: taken above, on this thread.
        unsafe { self.guard.unlock() };
        out
    }

    /// Block until the flag is clear, then set it.
    fn lock(&self) {
        self.under_guard(|| {
            while self.locked.load(Ordering::Relaxed) {
                // SAFETY: this thread holds `guard` (`Self::under_guard`).
                unsafe { self.released.wait(&self.guard) };
            }
            self.locked.store(true, Ordering::Relaxed);
        });
    }

    /// Set the flag if it is clear, reporting whether it did.
    ///
    /// Never blocks — that is the whole distinction from [`Self::lock`], and it
    /// is what `z_mutex_try_lock` needs.
    fn try_lock(&self) -> bool {
        self.under_guard(|| !self.locked.swap(true, Ordering::Relaxed))
    }

    /// Clear the flag and wake one waiter.
    fn unlock(&self) {
        self.under_guard(|| {
            self.locked.store(false, Ordering::Relaxed);
            self.released.notify_one();
        });
    }
}

/// Behind a condvar key: a PENDING-SIGNAL flag and the notification it rides.
///
/// A flag rather than the generation counter this carried until R311y540, and
/// the difference is a measured defect rather than a refactor. With a
/// generation, a waiter reads the counter when it ENTERS `wait` and blocks
/// until it changes — so a signal delivered before that read is already
/// accounted for and the waiter parks anyway. That is `pthread_cond_signal`'s
/// behaviour, and upstream's own `z_ping.c` walks straight into it: it
/// publishes and THEN waits, while the subscriber callback signals from the
/// drive thread, so a pong that comes back before the main thread parks is lost
/// and the program hangs forever.
///
/// It is not theoretical. Measured over 20 runs against a real zenoh-pico
/// `z_pong`: wz completed 18, the real `libzenohc.so` completed 20. "The
/// reference is racy too" was the available excuse and the measurement refused
/// it.
///
/// A pending FLAG makes the signal survive the gap: the waiter consumes it and
/// returns immediately. That is a strict superset of pthread semantics — it
/// diverges only where pthread would LOSE the wakeup, which is the case no
/// caller can be relying on because the outcome there is a hang. It is a FLAG
/// and not a count on purpose: "a signal arrived with nobody listening" is one
/// fact however many times it happened, and letting permits accumulate would
/// let a later `wait` return for a signal that belonged to an earlier one.
///
/// The same flag keeps the spurious-wakeup protection the generation gave:
/// `wait_while` re-parks whenever the flag is clear, which `z_ping.c` needs
/// because it calls `z_condvar_wait` with no predicate loop of its own.
struct CondvarState {
    /// The key a `z_owned_condvar_t` names this state by, 0 while no condvar holds it. Written
    /// under `guard`, so whoever holds `guard` and reads the key it came with acts on the condvar
    /// it means, and not on a later one in the same block.
    key: AtomicU32,
    /// Held while `key` and `pending` are written, and released by a wait on `changed`.
    guard: HostLock,
    /// Whether a signal came that no wait has taken. Under `guard`, so relaxed.
    pending: AtomicBool,
    changed: RawCondvar,
    /// The next state of the list of [`REGISTRY`] this one is in, read and written under its lock.
    next: Cell<Option<&'static CondvarState>>,
}

impl CondvarState {
    /// A state no condvar holds, in a block of its own.
    fn made() -> &'static Self {
        Box::leak(Box::new(Self {
            key: AtomicU32::new(0),
            guard: HostLock::new(),
            pending: AtomicBool::new(false),
            changed: RawCondvar::new(),
            next: Cell::new(None),
        }))
    }

    /// Run `f` with `guard` held.
    fn under_guard<R>(&self, f: impl FnOnce() -> R) -> R {
        self.guard.lock();
        let out = f();
        // SAFETY: taken above, on this thread.
        unsafe { self.guard.unlock() };
        out
    }

    /// Give the state to the condvar `key` names, or to none (0). Whoever still waits here waits
    /// for the condvar that held it: each is woken, and reads that the key is no longer its own.
    fn hand_to(&self, key: u32) {
        self.under_guard(|| {
            self.key.store(key, Ordering::Relaxed);
            self.pending.store(false, Ordering::Relaxed);
            self.changed.notify_all();
        });
    }

    /// Whether the condvar `key` names holds this state. Read with `guard` held.
    fn is_of(&self, key: u32) -> bool {
        self.key.load(Ordering::Relaxed) == key
    }
}

// SAFETY: `next`, the one field that is not `Sync` by itself, is read and written only
// under the registry's lock (`Registry::with`).
unsafe impl Sync for CondvarState {}

/// The live condvars, keyed by the `u32` a `z_owned_condvar_t` carries: a list
/// under the host's lock, made in a `const` context, so neither its first use nor
/// an insertion takes a step that could fail.
///
/// Beside it the states of the dropped ones, which the next condvars take. A state is not freed:
/// a signal that reached it before the drop may still be at its lock, and the `&'static` it
/// holds has to stay good.
///
/// A registry rather than a boxed handle because the LOANED form is four bytes
/// wide and a pointer does not fit in it — see the module doc.
struct Registry {
    lock: HostLock,
    live: Cell<Option<&'static CondvarState>>,
    spare: Cell<Option<&'static CondvarState>>,
}

// SAFETY: `live` and `spare` are read and written only under `lock` (`Registry::with`).
unsafe impl Sync for Registry {}

static REGISTRY: Registry = Registry {
    lock: HostLock::new(),
    live: Cell::new(None),
    spare: Cell::new(None),
};

impl Registry {
    /// Run `f` with the lock held.
    fn with<R>(&self, f: impl FnOnce() -> R) -> R {
        self.lock.lock();
        let out = f();
        // SAFETY: taken above, on this thread.
        unsafe { self.lock.unlock() };
        out
    }

    /// Link `state` in at the head of `list`, one of this registry's own.
    fn insert(&self, list: &Cell<Option<&'static CondvarState>>, state: &'static CondvarState) {
        self.with(|| {
            state.next.set(list.get());
            list.set(Some(state));
        });
    }

    /// The live state of `key`.
    fn find(&self, key: u32) -> Option<&'static CondvarState> {
        self.with(|| {
            let mut at = self.live.get();
            while let Some(state) = at {
                if state.is_of(key) {
                    return Some(state);
                }
                at = state.next.get();
            }
            None
        })
    }

    /// Hold a condvar of `key`: in a dropped one's state, or in a new one where none is spare.
    fn hold(&self, key: u32) {
        let spare = self.with(|| {
            let state = self.spare.get()?;
            self.spare.set(state.next.get());
            Some(state)
        });
        let state = spare.unwrap_or_else(CondvarState::made);
        state.hand_to(key);
        self.insert(&self.live, state);
    }

    /// Let the condvar of `key` go, whose state is spare from here on.
    fn retire(&self, key: u32) {
        let unlinked = self.with(|| {
            let mut link = &self.live;
            while let Some(state) = link.get() {
                if state.is_of(key) {
                    link.set(state.next.get());
                    return Some(state);
                }
                link = &state.next;
            }
            None
        });
        if let Some(state) = unlinked {
            state.hand_to(0);
            self.insert(&self.spare, state);
        }
    }
}

/// Next condvar key. Starts at 1 so 0 stays the gravestone.
fn next_condvar_key() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    loop {
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        if key != 0 {
            return key;
        }
    }
}

/// Resolve a condvar key.
fn condvar_state(key: u32) -> Option<&'static CondvarState> {
    if key == 0 {
        return None;
    }
    REGISTRY.find(key)
}

/// Read the [`MutexState`] behind a loaned mutex.
///
/// # Safety
/// `this_` must be null or a valid loaned mutex whose handle is live.
unsafe fn mutex_state<'a>(this_: *const z_loaned_mutex_t) -> Option<&'a MutexState> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live `Box<MutexState>` this crate leaked.
    Some(unsafe { &*(handle as *const MutexState) })
}

/// Construct a mutex (zenoh-c `z_mutex_init`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_init(this_: *mut z_owned_mutex_t) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        let handle = Box::into_raw(Box::new(MutexState::new())) as Handle;
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_mutex_t::from_handle(handle) };
        Z_OK
    })
}

/// Borrow a mutex mutably (zenoh-c `z_mutex_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned mutex.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_loan_mut(this_: *mut z_owned_mutex_t) -> *mut z_loaned_mutex_t {
    this_ as *mut z_loaned_mutex_t
}

/// Take the lock, blocking until it is free (zenoh-c `z_mutex_lock`).
///
/// # Safety
/// `this_` must be null or a valid loaned mutex.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_lock(this_: *mut z_loaned_mutex_t) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        match unsafe { mutex_state(this_) } {
            Some(state) => {
                state.lock();
                Z_OK
            }
            // zenoh-c's vocabulary for "that is not a usable mutex" — the value
            // `pthread_mutex_lock` returns for a bad handle, which is what
            // upstream forwards.
            None => Z_EINVAL_MUTEX,
        }
    })
}

/// Release the lock (zenoh-c `z_mutex_unlock`).
///
/// # Safety
/// `this_` must be null or a valid loaned mutex.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_unlock(this_: *mut z_loaned_mutex_t) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        match unsafe { mutex_state(this_) } {
            Some(state) => {
                state.unlock();
                Z_OK
            }
            None => Z_EINVAL_MUTEX,
        }
    })
}

/// `true` iff the owned mutex holds a live state (zenoh-c
/// `z_internal_mutex_check`).
///
/// # Safety
/// `this_` must be null or a valid owned mutex.
#[no_mangle]
pub unsafe extern "C" fn z_internal_mutex_check(this_: *const z_owned_mutex_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned mutex (zenoh-c `z_internal_mutex_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned mutex.
#[no_mangle]
pub unsafe extern "C" fn z_internal_mutex_null(this_: *mut z_owned_mutex_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_mutex_t::null_value() };
    }
}

/// Free a mutex (zenoh-c `z_mutex_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved mutex.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_drop(this_: *mut z_moved_mutex_t) {
    crate::abi::owned_row!(
        drop z_owned_mutex_t,
        z_moved_mutex_t,
        z_internal_mutex_null,
        z_internal_mutex_check,
        z_mutex_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<MutexState>`.
        unsafe { crate::abi::retire(this_, |v| drop(Box::from_raw(v.handle as *mut MutexState))) };
        Z_OK
    });
}

/// Construct a condvar (zenoh-c `z_condvar_init`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_condvar_init(this_: *mut z_owned_condvar_t) {
    let _ = guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        let key = next_condvar_key();
        REGISTRY.hold(key);
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_condvar_t { key, _pad: 0 } };
        Z_OK
    });
}

/// Borrow a condvar (zenoh-c `z_condvar_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned condvar.
#[no_mangle]
pub unsafe extern "C" fn z_condvar_loan(
    this_: *const z_owned_condvar_t,
) -> *const z_loaned_condvar_t {
    // A plain cast: the key is at offset 0 of both forms, which is what makes
    // the four-byte loaned type expressible at all.
    this_ as *const z_loaned_condvar_t
}

/// Try to take the lock without blocking (zenoh-c `z_mutex_try_lock`).
///
/// `Z_OK` on success. A CONTENDED mutex answers `Z_EBUSY` (upstream forwards
/// `pthread_mutex_trylock`'s `EBUSY`, 16), which is a different verdict from
/// `Z_EINVAL_MUTEX` — the latter means the handle itself is unusable. A caller
/// that could not tell the two apart would retry a dead mutex forever.
///
/// # Safety
/// `this_` must be null or a valid loaned mutex.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_try_lock(this_: *mut z_loaned_mutex_t) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract, delegated.
        match unsafe { mutex_state(this_) } {
            Some(state) => {
                if state.try_lock() {
                    Z_OK
                } else {
                    crate::result::Z_EBUSY_MUTEX
                }
            }
            None => Z_EINVAL_MUTEX,
        }
    })
}

/// Borrow a condvar mutably (zenoh-c `z_condvar_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned condvar.
#[no_mangle]
pub unsafe extern "C" fn z_condvar_loan_mut(
    this_: *mut z_owned_condvar_t,
) -> *mut z_loaned_condvar_t {
    // A plain cast, as in `z_condvar_loan` — the key is at offset 0 of both.
    this_ as *mut z_loaned_condvar_t
}

/// Wake one waiter (zenoh-c `z_condvar_signal`).
///
/// # Safety
/// `this_` must be null or a valid loaned condvar.
#[no_mangle]
pub unsafe extern "C" fn z_condvar_signal(this_: *const z_loaned_condvar_t) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let key = unsafe { (*this_).key };
        let Some(state) = condvar_state(key) else {
            return Z_EINVAL_MUTEX;
        };
        state.under_guard(|| {
            if !state.is_of(key) {
                return Z_EINVAL_MUTEX;
            }
            state.pending.store(true, Ordering::Relaxed);
            state.changed.notify_one();
            Z_OK
        })
    })
}

/// Release `m`, block until signalled, then re-take `m` (zenoh-c
/// `z_condvar_wait`).
///
/// # Safety
/// `this_` must be null or a valid loaned condvar; `m` must be null or a valid
/// loaned mutex the CALLING thread currently holds.
#[no_mangle]
pub unsafe extern "C" fn z_condvar_wait(
    this_: *const z_loaned_condvar_t,
    m: *mut z_loaned_mutex_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let key = unsafe { (*this_).key };
        let Some(state) = condvar_state(key) else {
            return Z_EINVAL_MUTEX;
        };
        // SAFETY: the caller's contract.
        let Some(mutex) = (unsafe { mutex_state(m) }) else {
            return Z_EINVAL_MUTEX;
        };
        // Take the condvar's own lock BEFORE releasing the caller's mutex, so a
        // signaller — which must take this same lock — cannot slip between the
        // unlock and the park. The PENDING FLAG covers the other half: a signal
        // that arrived BEFORE this call is consumed here instead of being lost.
        // Together they mean no ordering of the two threads drops the wakeup,
        // which is what the generation counter this replaces could not do.
        let woken = state.under_guard(|| {
            mutex.unlock();
            loop {
                // Before the flag: the flag of a state handed on is the next condvar's.
                if !state.is_of(key) {
                    return Z_EINVAL_MUTEX;
                }
                if state.pending.swap(false, Ordering::Relaxed) {
                    return Z_OK;
                }
                // SAFETY: this thread holds `state.guard` (`CondvarState::under_guard`).
                unsafe { state.changed.wait(&state.guard) };
            }
        });
        // Upstream's contract: the mutex is held again on return.
        mutex.lock();
        woken
    })
}

/// `true` iff the owned condvar holds a live key (zenoh-c
/// `z_internal_condvar_check`).
///
/// # Safety
/// `this_` must be null or a valid owned condvar.
#[no_mangle]
pub unsafe extern "C" fn z_internal_condvar_check(this_: *const z_owned_condvar_t) -> bool {
    guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && unsafe { (*this_).key } != 0
    })
}

/// Zero an owned condvar (zenoh-c `z_internal_condvar_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned condvar.
#[no_mangle]
pub unsafe extern "C" fn z_internal_condvar_null(this_: *mut z_owned_condvar_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_condvar_t::null_value() };
    }
}

/// Retire a condvar (zenoh-c `z_condvar_drop`).
///
/// Removes the registry entry and zeroes the key; the next condvar made takes the state. A
/// thread that waits on the condvar as it is dropped, which is the program's error, is woken and
/// told `Z_EINVAL_MUTEX`.
///
/// # Safety
/// `this_` must be null or a valid moved condvar.
#[no_mangle]
pub unsafe extern "C" fn z_condvar_drop(this_: *mut z_moved_condvar_t) {
    crate::abi::owned_row!(
        drop z_owned_condvar_t,
        z_moved_condvar_t,
        z_internal_condvar_null,
        z_internal_condvar_check,
        z_condvar_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live key is one the registry issued.
        unsafe {
            crate::abi::retire(this_, |v| {
                REGISTRY.retire(v.key);
            })
        };
        Z_OK
    });
}

/// Sleep for `time` milliseconds (zenoh-c `z_sleep_ms`).
///
/// # Safety
/// Takes no pointers; `unsafe` only because every export in this crate shares
/// one signature discipline.
#[no_mangle]
pub unsafe extern "C" fn z_sleep_ms(time: usize) -> ZResult {
    // The host's sleep, as `z_sleep_s` and `z_sleep_us` (`crate::platform`): one
    // that cannot panic, where `std`'s asserts the result of its system call.
    wz_host_sync::sleep_us((time as u64).saturating_mul(1_000));
    Z_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_host_sync::model;

    /// Take the mutex at `m`, be inside it for a step another thread may run at, and let it go.
    ///
    /// # Safety
    /// `m` is the address of a live loaned mutex.
    unsafe fn alone_inside(m: usize, inside: &AtomicBool) {
        let m = m as *mut z_loaned_mutex_t;
        // SAFETY: the caller's contract.
        unsafe {
            assert_eq!(z_mutex_lock(m), Z_OK);
            assert!(
                !inside.swap(true, Ordering::SeqCst),
                "a held mutex let a second thread in"
            );
            model::switch_point();
            inside.store(false, Ordering::SeqCst);
            assert_eq!(z_mutex_unlock(m), Z_OK);
        }
    }

    /// The lock EXCLUDES: no thread is inside it beside another, and one that waits for it gets in
    /// once it is free, in every order of two threads. This is the property `z_ping.c` rests on.
    /// Turned red by a lock that lets both in, or an unlock that wakes nobody.
    #[test]
    fn the_mutex_excludes_a_second_thread_until_unlock() {
        // SAFETY: live locals driven exactly as a C caller would.
        model::check(|| unsafe {
            let mut owned = z_owned_mutex_t::null_value();
            assert_eq!(z_mutex_init(&mut owned), Z_OK);
            assert!(z_internal_mutex_check(&owned));
            let m = z_mutex_loan_mut(&mut owned) as usize;
            let inside = AtomicBool::new(false);
            model::scope(|scope| {
                scope.spawn(|| alone_inside(m, &inside));
                alone_inside(m, &inside);
            });
            let mut moved = z_moved_mutex_t { _this: owned };
            z_mutex_drop(&mut moved);
            assert!(!z_internal_mutex_check(&moved._this));
        });
    }

    /// A signal delivered BEFORE the wait is not lost, which is upstream `z_ping.c`'s ordering
    /// (publish, the pong arrives and signals, only then wait); the wait that took it leaves none
    /// to the next, which its own signaller has to wake; and the mutex is HELD again when a wait
    /// returns: in every order of the waiter and a signaller that holds the mutex as it signals.
    /// Turned red by a signal with nobody waiting that is forgotten, a flag no wait takes back, a
    /// wait that keeps the mutex while it sleeps, or one that returns without it.
    #[test]
    fn a_signal_delivered_before_the_wait_is_not_lost_and_the_mutex_is_retaken() {
        // SAFETY: live locals driven exactly as a C caller would.
        model::check(|| unsafe {
            let mut m_owned = z_owned_mutex_t::null_value();
            assert_eq!(z_mutex_init(&mut m_owned), Z_OK);
            let mut cv_owned = z_owned_condvar_t::null_value();
            z_condvar_init(&mut cv_owned);
            assert!(z_internal_condvar_check(&cv_owned));
            let m = z_mutex_loan_mut(&mut m_owned) as usize;
            let cv = z_condvar_loan(&cv_owned) as usize;
            let wait =
                || z_condvar_wait(cv as *const z_loaned_condvar_t, m as *mut z_loaned_mutex_t);

            assert_eq!(z_mutex_lock(m as *mut z_loaned_mutex_t), Z_OK);
            assert_eq!(z_condvar_signal(cv as *const z_loaned_condvar_t), Z_OK);
            assert_eq!(wait(), Z_OK, "a signal delivered before the wait was LOST");

            let (inside, signalled) = (AtomicBool::new(false), AtomicBool::new(false));
            model::scope(|scope| {
                scope.spawn(|| {
                    assert_eq!(z_mutex_lock(m as *mut z_loaned_mutex_t), Z_OK);
                    assert!(
                        !inside.swap(true, Ordering::SeqCst),
                        "z_condvar_wait returned WITHOUT re-taking the mutex"
                    );
                    signalled.store(true, Ordering::SeqCst);
                    assert_eq!(z_condvar_signal(cv as *const z_loaned_condvar_t), Z_OK);
                    model::switch_point();
                    inside.store(false, Ordering::SeqCst);
                    assert_eq!(z_mutex_unlock(m as *mut z_loaned_mutex_t), Z_OK);
                });
                assert_eq!(wait(), Z_OK);
                assert!(
                    !inside.swap(true, Ordering::SeqCst),
                    "z_condvar_wait returned WITHOUT re-taking the mutex"
                );
                assert!(
                    signalled.load(Ordering::SeqCst),
                    "a wait returned on the signal an earlier wait had taken"
                );
                model::switch_point();
                inside.store(false, Ordering::SeqCst);
                assert_eq!(z_mutex_unlock(m as *mut z_loaned_mutex_t), Z_OK);
            });

            let mut moved_cv = z_moved_condvar_t { _this: cv_owned };
            z_condvar_drop(&mut moved_cv);
            let mut moved_m = z_moved_mutex_t { _this: m_owned };
            z_mutex_drop(&mut moved_m);
        });
    }

    /// A dropped condvar leaves the registry and the others stay: dropping the one
    /// linked between two others must keep the one behind it reachable. A removal
    /// that unlinked the rest of the list with it turns the last signal red.
    #[test]
    fn dropping_a_condvar_leaves_the_others_signalable() {
        // SAFETY: live locals driven exactly as a C caller would.
        unsafe {
            let mut owned: [z_owned_condvar_t; 3] =
                std::array::from_fn(|_| z_owned_condvar_t::null_value());
            for cv in &mut owned {
                z_condvar_init(cv);
                assert!(z_internal_condvar_check(cv));
            }
            let [first, middle, last] = owned;
            let dropped = z_loaned_condvar_t { key: middle.key };
            let mut moved = z_moved_condvar_t { _this: middle };
            z_condvar_drop(&mut moved);
            assert!(!z_internal_condvar_check(&moved._this));
            assert_eq!(z_condvar_signal(&dropped), Z_EINVAL_MUTEX, "a dropped key");
            assert_eq!(z_condvar_signal(z_condvar_loan(&first)), Z_OK);
            assert_eq!(
                z_condvar_signal(z_condvar_loan(&last)),
                Z_OK,
                "the one behind the dropped one"
            );
            let last_left = z_loaned_condvar_t { key: last.key };
            z_condvar_drop(&mut z_moved_condvar_t { _this: first });
            z_condvar_drop(&mut z_moved_condvar_t { _this: last });
            assert_eq!(
                z_condvar_signal(&last_left),
                Z_EINVAL_MUTEX,
                "dropped in turn"
            );
        }
    }

    /// A drop wakes the thread that waits on the condvar, which is told the condvar is gone and
    /// holds the mutex again, and a signal meant for the dropped one does not reach the next, which
    /// may lie in the same state: in every order of the two threads. Turned red by a drop that wakes
    /// nobody, or a signal that does not ask whose state it is at.
    #[test]
    fn a_dropped_condvar_wakes_its_waiter_and_its_signal_reaches_no_later_one() {
        // SAFETY: live locals driven exactly as a C caller would, but for the one dropped while a
        // thread uses it, which the doors answer.
        model::check(|| unsafe {
            let mut m_owned = z_owned_mutex_t::null_value();
            assert_eq!(z_mutex_init(&mut m_owned), Z_OK);
            let mut first = z_owned_condvar_t::null_value();
            z_condvar_init(&mut first);
            let m = z_mutex_loan_mut(&mut m_owned) as usize;
            let gone = first.key;

            model::scope(|scope| {
                scope.spawn(|| {
                    let of_the_first = z_loaned_condvar_t { key: gone };
                    let m = m as *mut z_loaned_mutex_t;
                    assert_eq!(z_mutex_lock(m), Z_OK);
                    assert_eq!(z_condvar_wait(&of_the_first, m), Z_EINVAL_MUTEX);
                    assert_eq!(z_mutex_try_lock(m), crate::result::Z_EBUSY_MUTEX);
                    assert_eq!(z_mutex_unlock(m), Z_OK);
                });
                z_condvar_drop(&mut z_moved_condvar_t { _this: first });
            });

            let mut last = z_owned_condvar_t::null_value();
            z_condvar_init(&mut last);
            let key = last.key;
            let mut next = z_owned_condvar_t::null_value();
            model::scope(|scope| {
                scope.spawn(|| {
                    // Taken while the condvar is live or not found once it is dropped.
                    let _ = z_condvar_signal(&z_loaned_condvar_t { key });
                });
                z_condvar_drop(&mut z_moved_condvar_t { _this: last });
                z_condvar_init(&mut next);
            });
            // Read once the signalling thread has ended, however late its signal came.
            let state = condvar_state(next.key).expect("the condvar just made is live");
            assert!(!state.under_guard(|| state.pending.load(Ordering::Relaxed)));
            z_condvar_drop(&mut z_moved_condvar_t { _this: next });
            z_mutex_drop(&mut z_moved_mutex_t { _this: m_owned });
        });
    }

    /// Every export answers a NULL rather than dereferencing it.
    #[test]
    fn the_sync_exports_answer_null_without_dereferencing_it() {
        // SAFETY: passing NULL is exactly what these guards exist for.
        unsafe {
            assert_eq!(z_mutex_lock(std::ptr::null_mut()), Z_EINVAL_MUTEX);
            assert_eq!(z_mutex_unlock(std::ptr::null_mut()), Z_EINVAL_MUTEX);
            assert_eq!(z_condvar_signal(std::ptr::null()), Z_ENULL);
            assert_eq!(
                z_condvar_wait(std::ptr::null(), std::ptr::null_mut()),
                Z_ENULL
            );
            assert!(!z_internal_mutex_check(std::ptr::null()));
            assert!(!z_internal_condvar_check(std::ptr::null()));
            z_mutex_drop(std::ptr::null_mut());
            z_condvar_drop(std::ptr::null_mut());
        }
    }
}
