// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What "inside a callback" means to an engine: the thread asking delivers for that engine now.
//!
//! An undeclaration that waits for the callback it retracts to be let go of
//! ([`crate::SessionEngine::undeclare_entity`]) must not wait where the call it waits for may
//! be below it on its own stack, or may itself be waiting for this thread: that is a thread inside
//! a delivery of the same engine, and only there can the wait close a cycle. A callback of another
//! engine is no delivery of this one, so an undeclaration made from inside it waits; skipping the
//! wait there would hand the program back a callback still running. Every engine answers the one
//! question the same way, whatever it keeps to answer it.

/// The deliveries of one engine, as the thread that asks sees them.
pub trait EngineDeliveries {
    /// Whether this thread delivers for this engine now: a callback the engine hands out (a
    /// sample, a liveliness change, a query, a reply, a matching status) runs below on its stack,
    /// or the engine hands one out from there. An undeclaration of the engine made where this holds
    /// does not wait for a call of its callback to end.
    fn delivers_here(&self) -> bool;
}

/// A let-go an engine runs once no delivery of it in flight can still reach what it lets go of
/// ([`crate::SessionEngine::defer_let_go`]): a function and the one pointer it is called with, as
/// [`crate::LetGo`] is, and the link that keeps it in the engine's list until then. It lies in the
/// memory it lets go of, so the list takes nothing of its own.
pub struct DeferredLetGo {
    run: unsafe fn(at: *mut core::ffi::c_void),
    at: *mut core::ffi::c_void,
    /// The next let-go of the engine's list, null for none; written only by the list's owner.
    next: core::sync::atomic::AtomicPtr<DeferredLetGo>,
}

// SAFETY: made only by `DeferredLetGo::new`, whose caller promises `run` may be called with `at`
// once on any thread; the link is an atomic.
unsafe impl Send for DeferredLetGo {}
// SAFETY: as `Send`.
unsafe impl Sync for DeferredLetGo {}

impl DeferredLetGo {
    /// `run(at)`, run once.
    ///
    /// # Safety
    /// `run` may be called with `at` once, on any thread, after the deliveries the engine had in
    /// flight when it was deferred have ended.
    pub const unsafe fn new(
        run: unsafe fn(at: *mut core::ffi::c_void),
        at: *mut core::ffi::c_void,
    ) -> Self {
        Self {
            run,
            at,
            next: core::sync::atomic::AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// The let-go after `this` in its list.
    pub fn next(&self) -> *mut DeferredLetGo {
        self.next.load(core::sync::atomic::Ordering::Acquire)
    }

    /// Link `next` after `this`.
    pub fn link(&self, next: *mut DeferredLetGo) {
        self.next.store(next, core::sync::atomic::Ordering::Release);
    }

    /// Run the let-go at `this`, which may free the memory it lies in: its parts are read first.
    ///
    /// # Safety
    /// `this` stands and was deferred once; it is run once, as [`Self::new`]'s contract allows.
    pub unsafe fn run(this: core::ptr::NonNull<DeferredLetGo>) {
        // SAFETY: the caller's: `this` stands until its function runs.
        let (run, at) = unsafe { ((*this.as_ptr()).run, (*this.as_ptr()).at) };
        // SAFETY: `new`'s contract: once, now.
        unsafe { run(at) };
    }
}
