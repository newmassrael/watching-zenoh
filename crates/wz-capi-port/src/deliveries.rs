// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an engine lets go of once its deliveries are done: whether a thread delivers for an
//! engine now is the session core's question (`wz_session_core::callbacks::EngineDeliveries`),
//! which an undeclaration asks before it waits
//! ([`crate::SessionEngine::undeclare_entity`]).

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
