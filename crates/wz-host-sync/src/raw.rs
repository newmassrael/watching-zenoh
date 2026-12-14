// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The raw locks a typed lock is made over ([`crate::in_place::Mutex`]): one trait, in the shape of
//! `lock_api`'s `RawMutex`, and its body for a build of one thread ([`Flag`]), which needs no
//! host and is the one part of this crate a build with no host (an image's) compiles. The host's
//! body, the word its waiters sleep on, is `RawLock`, a host's alone; an image's kernel mutex is
//! `wz_platform`'s `KernelLock`, which is made only where it stays.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, Ordering};

/// A lock with no value of its own, which keeps one holder at a time: what [`crate::in_place::Mutex`]
/// takes and lets go around its value.
///
/// # Safety
/// Between a take ([`Self::lock`], or a [`Self::try_lock`] that answered true) and the release that
/// follows it, no other take succeeds; a release orders the holder's writes before the reads of the
/// next holder.
pub unsafe trait RawMutex: Sized {
    /// Make a lock no thread holds at `place`, where it stays.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. A lock that is not a [`ConstRawMutex`] may point at itself: it is not
    /// moved from `place` until it is dropped there.
    unsafe fn init_at(place: NonNull<Self>);

    /// Whether a take can wait for a hold another thread has: true for a lock of threads, false for
    /// one whose every take comes from one thread at a time, which a caller that orders its waits
    /// (a lock taken under another) has no wait of to order.
    const WAITS: bool = true;

    /// Wait until the lock is the calling thread's. A typed lock's take is this, in line at each of
    /// its sites, so a body longer than a call is kept out of line (`#[inline(never)]`), as the
    /// flag's, the host's and a kernel's are.
    fn lock(&self);

    /// Take the lock if no thread holds it, without waiting: whether it was taken.
    fn try_lock(&self) -> bool;

    /// Whether a thread may be waiting for the hold the calling thread has, which a holder with
    /// more to do under the lock reads to let that thread in first. A lock of threads that does not
    /// count its waiters says one may be, so such a holder keeps nothing a thread might wait for.
    fn is_awaited(&self) -> bool {
        Self::WAITS
    }

    /// Let the lock go: in line at each drop of a typed lock's guard, as [`Self::lock`] is at each
    /// take.
    ///
    /// # Safety
    /// The calling thread holds the lock.
    unsafe fn unlock(&self);
}

/// A raw lock made in a `const` context, which may move while no thread holds it: a word of its
/// owner's, which a value made by value (a `static`, a field of a value that moves) can be.
///
/// # Safety
/// [`Self::INIT`] is a lock no thread holds, as one [`RawMutex::init_at`] makes, and a lock no
/// thread holds stays one when its bytes are moved.
pub unsafe trait ConstRawMutex: RawMutex {
    /// A lock no thread holds, made in a `const` context.
    const INIT: Self;
}

/// The lock of a build of one thread: a flag read and written with loads and stores, as zenoh-pico's
/// lock is nothing in a build without its threads
/// (`vendor/zenoh-pico/include/zenoh-pico/session/utils.h` @
/// `static inline void _z_session_mutex_unlock(_z_session_t *zn) { _ZP_UNUSED(zn); }`).
///
/// Every call of such a build comes from one thread at a time, so the flag keeps no other thread
/// out and calls nothing of a host. It says whether the lock is held, which a try reads. A take
/// while it is held waits as a held lock does, which on the one thread is for good, as the take of
/// a host's lock on the thread that holds it is. A debug build fails that take at once, and takes
/// the flag with an exchange, so a second thread that enters beside the first against the build's
/// contract fails there too.
pub struct Flag {
    held: AtomicBool,
}

impl Flag {
    /// A flag no thread holds.
    pub const fn new() -> Self {
        Self {
            held: AtomicBool::new(false),
        }
    }

    /// Hold the flag: one body, a call at each take, as a take of the host's lock is; one that
    /// finds it held is out of line beyond it.
    #[inline(never)]
    pub fn lock(&self) {
        if !self.try_lock() {
            self.lock_held();
        }
    }

    /// A take on the one thread that holds the flag: it waits for good, and a debug build fails.
    #[cold]
    #[inline(never)]
    fn lock_held(&self) {
        debug_assert!(
            !self.held.load(Ordering::Relaxed),
            "a lock of a build of one thread is taken while it is held"
        );
        while !self.try_lock() {
            core::hint::spin_loop();
        }
    }

    /// Hold the flag if it is clear: whether it was taken.
    #[inline]
    pub fn try_lock(&self) -> bool {
        if self.held.load(Ordering::Acquire) {
            return false;
        }
        // A target with no exchange (`thumbv6m`) is checked by the load above alone.
        #[cfg(all(debug_assertions, target_has_atomic = "8"))]
        {
            let raced = self.held.swap(true, Ordering::Acquire);
            debug_assert!(
                !raced,
                "a lock of a build of one thread is taken on two threads at once"
            );
        }
        #[cfg(not(all(debug_assertions, target_has_atomic = "8")))]
        self.held.store(true, Ordering::Relaxed);
        true
    }

    /// Clear the flag.
    ///
    /// # Safety
    /// The calling thread holds the flag.
    #[inline]
    pub unsafe fn unlock(&self) {
        self.held.store(false, Ordering::Release);
    }
}

// SAFETY: `new` is a clear flag, and a flag is its one word wherever it lies.
unsafe impl ConstRawMutex for Flag {
    const INIT: Self = Self::new();
}

impl Default for Flag {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: a take finds the flag clear and sets it, and only its holder clears it (the release's
// contract), with a release store a take's acquire load reads; a build of one thread makes no two
// takes at once, and a debug build fails two that do.
unsafe impl RawMutex for Flag {
    #[inline]
    unsafe fn init_at(place: NonNull<Self>) {
        // SAFETY: `place` is valid for writes of a `Self` (the trait's contract).
        unsafe { place.as_ptr().write(Self::new()) }
    }

    // A take that finds the flag held is the one thread taking it again, never a wait on another.
    const WAITS: bool = false;

    #[inline]
    fn lock(&self) {
        Flag::lock(self);
    }

    #[inline]
    fn try_lock(&self) -> bool {
        Flag::try_lock(self)
    }

    #[inline]
    unsafe fn unlock(&self) {
        // SAFETY: the caller holds the flag (the trait's contract).
        unsafe { Flag::unlock(self) }
    }
}

#[cfg(test)]
mod tests {
    use super::{ConstRawMutex, Flag, RawMutex};
    use crate::in_place::Mutex;

    /// A flag taken is held: a try meanwhile is refused, a release clears it, and a try then takes
    /// it. Turned red by a take that does not set the flag or a release that does not clear it.
    #[test]
    fn a_flag_is_taken_held_and_let_go() {
        let flag = Flag::new();
        flag.lock();
        assert!(!flag.try_lock(), "a held flag refuses a try");
        // SAFETY: this thread holds it.
        unsafe { flag.unlock() };
        assert!(flag.try_lock(), "a clear flag is taken by a try");
        // SAFETY: this thread holds it.
        unsafe { flag.unlock() };
    }

    /// A typed lock over the flag, made in place, is clear and holds the value written at the place
    /// it handed back, inside its own; a take holds the value until its guard drops, and a take
    /// after reads what the first wrote. Turned red by a place handed back outside the lock, a make
    /// that leaves the flag set, or a guard whose drop leaves it set.
    #[test]
    fn a_lock_over_the_flag_made_in_place_holds_its_value_until_the_guard_drops() {
        let mut place = core::mem::MaybeUninit::<Mutex<[u8; 32], Flag>>::uninit();
        let start = place.as_ptr() as usize;
        let lock_bytes = start..start + core::mem::size_of::<Mutex<[u8; 32], Flag>>();
        // SAFETY: the place is valid for writes of the lock, which stays there; the value is
        // written at the place handed back before the lock is taken.
        let handed = unsafe {
            let value = Mutex::init_lock_at(
                core::ptr::NonNull::from(&mut place).cast::<Mutex<[u8; 32], Flag>>(),
            );
            value.as_ptr().write([3; 32]);
            value.as_ptr() as usize
        };
        assert!(
            lock_bytes.contains(&handed),
            "the value is written inside the lock's place"
        );
        // SAFETY: made above.
        let lock = unsafe { place.assume_init_ref() };
        let mut held = lock.lock();
        assert_eq!(held[31], 3, "made clear, with the value written");
        held[0] = 7;
        assert!(lock.try_lock().is_none(), "held, a try takes nothing");
        drop(held);
        assert_eq!(
            lock.try_lock().map(|value| value[0]),
            Some(7),
            "let go, a try takes what the hold wrote"
        );
    }

    /// A flag made in its place is clear, as the flag made in a `const` context is. Turned red by a
    /// make in place that leaves the flag set.
    #[test]
    fn a_flag_made_in_place_is_clear_as_the_const_one_is() {
        let mut place = core::mem::MaybeUninit::<Flag>::uninit();
        // SAFETY: the place is this frame's, written whole by the make before it is read.
        let made = unsafe {
            <Flag as RawMutex>::init_at(core::ptr::NonNull::from(&mut place).cast());
            place.assume_init_ref()
        };
        assert!(made.try_lock(), "made clear in place");
        let by_value = <Flag as ConstRawMutex>::INIT;
        assert!(by_value.try_lock(), "made clear in a const context");
    }

    /// The flag says it never waits for another thread, and the trait's default, a lock of threads,
    /// says it can. Turned red, at build, by a flag that reads as a lock a caller must order its
    /// waits on.
    #[test]
    fn the_flag_never_waits_for_another_thread() {
        struct Threads;
        // SAFETY: never taken; it stands for a lock that keeps the trait's default.
        unsafe impl RawMutex for Threads {
            unsafe fn init_at(_place: core::ptr::NonNull<Self>) {}
            fn lock(&self) {}
            fn try_lock(&self) -> bool {
                true
            }
            unsafe fn unlock(&self) {}
        }
        const _: () = assert!(!<Flag as RawMutex>::WAITS && <Threads as RawMutex>::WAITS);
    }

    /// A take on the thread that holds the flag fails a debug build at once, where a release build
    /// would wait on itself. Turned red by a take that does not look at the flag first.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "taken while it is held")]
    fn a_take_while_held_fails_a_debug_build() {
        let flag = Flag::new();
        flag.lock();
        flag.lock();
    }

    /// A second thread that takes the flag while the first holds it fails a debug build, the first
    /// thread's hold left as it was. Turned red by a take that waits instead.
    #[cfg(debug_assertions)]
    #[test]
    fn a_take_on_a_second_thread_while_held_fails_a_debug_build() {
        let lock = std::sync::Arc::new(Mutex::const_new(Flag::new(), 0_u8));
        let held = lock.lock();
        let other = std::sync::Arc::clone(&lock);
        let taken = std::thread::spawn(move || {
            let _taken = other.lock();
        })
        .join();
        assert!(taken.is_err(), "the second thread's take failed");
        assert!(lock.try_lock().is_none(), "the first hold still stands");
        drop(held);
    }
}
