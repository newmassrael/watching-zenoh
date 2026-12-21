// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The holds of [`RawLock`](crate::RawLock) told to a test as each is let go of (`count-takes`):
//! what a test of how many holds an operation costs reads, on the thread that let it go, the one
//! place every take of the lock ends. A take that is never let go of is a lock held for ever, so
//! counting releases counts every take that returned.

use core::sync::atomic::{AtomicPtr, Ordering};

/// The call made at each release, as a pointer; null for none.
static TOLD: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Call `tell` at each release of a hold of a [`RawLock`](crate::RawLock) from now on, on the
/// thread that let it go; `None` calls nothing. One call for the process: a test that counts
/// keeps its count in a place of the calling thread's own.
pub fn tell(tell: Option<fn()>) {
    let told = tell.map_or(core::ptr::null_mut(), |tell| tell as *mut ());
    TOLD.store(told, Ordering::Release);
}

/// A hold was let go of: call what [`tell`] named, if anything.
#[inline(always)]
pub(crate) fn released() {
    let told = TOLD.load(Ordering::Acquire);
    if !told.is_null() {
        // SAFETY: a pointer `tell` stored, made of a `fn()`.
        let told = unsafe { core::mem::transmute::<*mut (), fn()>(told) };
        told();
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use crate::RawLock;

    std::thread_local! {
        static COUNTED: Cell<usize> = const { Cell::new(0) };
    }

    /// The test's call: count on the thread that let the hold go.
    fn count() {
        COUNTED.with(|counted| counted.set(counted.get() + 1));
    }

    /// Each hold of the lock is told once as it is let go of, by either release, and a take
    /// refused is told nothing. CONTROL: once the test names no call, a release tells nothing.
    /// Turned red by a release that does not call `released`, or one that calls it twice.
    #[test]
    fn each_hold_let_go_of_is_told_once() {
        super::tell(Some(count));
        let lock = RawLock::new();
        lock.lock();
        assert!(!lock.try_lock(), "a held lock refuses a try");
        // SAFETY: this thread holds the lock.
        unsafe { lock.unlock() };
        assert!(lock.try_lock(), "a lock let go of is taken");
        // SAFETY: this thread holds the lock, and no note was left to it.
        assert_eq!(unsafe { lock.unlock_noted() }, 0, "no note was left");
        let told = COUNTED.with(Cell::get);
        super::tell(None);
        lock.lock();
        // SAFETY: this thread holds the lock.
        unsafe { lock.unlock() };
        assert_eq!(told, 2, "each of the two holds is told once");
        assert_eq!(
            COUNTED.with(Cell::get),
            2,
            "CONTROL: a release with no call named tells nothing"
        );
    }
}
