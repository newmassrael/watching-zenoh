// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The runtime's critical sections: the one door every lock of this crate goes through.
//!
//! The runtime's shared cells are `critical_section::Mutex<RefCell<T>>` (see [`crate::sync`]),
//! and a critical section is what grants their borrows. What a critical section IS belongs to
//! the platform:
//!
//! - where one context at a time reaches the runtime's cells (`single-context`), nothing: an
//!   image whose one loop is the only context that calls in, or a host library whose engine
//!   reaches each runtime it owns only under its own lock (`wz-capi-coop`'s `std` and
//!   `host-sys`). Such a library takes no lock of the process and links no section at all, so a
//!   C library built over this runtime exports no `_critical_section_1_0_*` symbol beside its C
//!   ABI, where another library's implementation could interpose it
//!   (`docs/capi-pico-on-coop-engine.md`, section 5);
//! - otherwise the `critical-section` implementation the program links: interrupts masked on an
//!   MCU (the default here: [`with`] is `critical_section::with`), and on a host the one a
//!   program or a test binary links (`critical-section`'s `std` one).
//!
//! The token a critical section hands out ([`CriticalSection`]) is `critical-section`'s in both,
//! so the cells are the same type on every platform. Every borrow of this crate's cells goes
//! through [`with`], and nothing outside the crate reaches them.
//!
//! The one exception is what the runtime lends the session (`Runtime::Mutex`, `Runtime::RwLock`).
//! The session runs I/O inside those, and a process-wide lock held through a blocking write stops
//! every session of the program, so on a host each such value has a lock of its own, the host's
//! ([`crate::sync::Mutex`]); the crate's own cells (the timers, the tasks, the joins) do no I/O
//! and stay on the section, which a `single-context` build takes for none of them.

pub use critical_section::{CriticalSection, Mutex};

/// Run `f` inside a critical section; see the module doc.
#[inline]
pub fn with<R>(f: impl FnOnce(CriticalSection<'_>) -> R) -> R {
    #[cfg(feature = "single-context")]
    {
        // SAFETY: the build that selects `single-context` states that each runtime's cells are
        // reached by one context at a time (the feature's doc in Cargo.toml): an image's one loop
        // with no interrupt handler or other thread calling in, or the thread that holds the lock
        // of the engine that owns the runtime. So no other context borrows a cell this one
        // borrows, and a critical section against another has nothing to keep out. The token is
        // a zero-sized proof, so it is made here and carries no state to restore.
        f(unsafe { CriticalSection::new() })
    }
    #[cfg(all(not(feature = "single-context"), not(feature = "model")))]
    {
        critical_section::with(f)
    }
    #[cfg(all(not(feature = "single-context"), feature = "model"))]
    {
        modelled::with(f)
    }
}

/// The section of a build with the model checker: the one a program links on a host is a lock the
/// checker does not see, so a thread of a run that waited for it would hang the run. This is that
/// lock, one for the process and taken again by the thread inside it, over the host's lock the
/// checker searches.
#[cfg(all(feature = "model", not(feature = "single-context")))]
mod modelled {
    extern crate std;

    use core::cell::Cell;

    use super::CriticalSection;

    static SECTION: wz_host_sync::RawLock = wz_host_sync::RawLock::new();

    std::thread_local! {
        /// How many sections the calling thread is inside.
        static INSIDE: Cell<u32> = const { Cell::new(0) };
    }

    /// Leaves the section as it drops, by an unwind too.
    struct Leave;

    impl Drop for Leave {
        fn drop(&mut self) {
            let left = INSIDE.get().saturating_sub(1);
            INSIDE.set(left);
            if left == 0 {
                // SAFETY: the section is taken by this thread, which is leaving the outermost.
                unsafe { SECTION.unlock() };
            }
        }
    }

    pub(super) fn with<R>(f: impl FnOnce(CriticalSection<'_>) -> R) -> R {
        if INSIDE.get() == 0 {
            SECTION.lock();
        }
        INSIDE.set(INSIDE.get().saturating_add(1));
        let _leave = Leave;
        // SAFETY: the one lock of the process is held until `_leave` drops, and a thread inside it
        // takes it again by count alone.
        f(unsafe { CriticalSection::new() })
    }
}

#[cfg(all(test, feature = "single-context"))]
mod single_context_tests {
    use core::cell::RefCell;

    use super::*;

    /// With no lock a section still runs its closure once, returns its value, nests, and hands out
    /// the cells' borrows: the guard the borrow rules give is the `RefCell`'s, and it stays.
    #[test]
    fn a_section_runs_nests_and_leaves_the_cells_borrow_rules() {
        let cell = Mutex::new(RefCell::new(1u32));
        let mut runs = 0;
        let value = with(|outer| {
            runs += 1;
            *cell.borrow(outer).borrow_mut() += 1;
            with(|inner| {
                runs += 1;
                *cell.borrow(inner).borrow()
            })
        });
        assert_eq!((value, runs), (2, 2));
        // A borrow held across a second section is a re-entrant borrow, refused as it is with a lock.
        with(|cs| {
            let held = cell.borrow(cs).borrow_mut();
            let second = cell.borrow(cs).try_borrow_mut();
            assert!(second.is_err());
            drop(held);
            assert!(cell.borrow(cs).try_borrow_mut().is_ok());
        });
    }

    /// The sections of two threads at once, every schedule of them run by the model checker.
    #[cfg(feature = "model")]
    mod searches {
        use super::*;
        use wz_host_sync::model::{check, scope};
        use wz_host_sync::Parker;

        /// A section takes no lock of the process on a host: a section is entered and left on one
        /// thread while another thread is inside one. Turned red by a `single-context` build
        /// whose sections take a lock of the process, where the second would wait for the first,
        /// which waits for it.
        #[test]
        fn a_section_is_entered_while_another_thread_is_inside_one() {
            check(|| {
                let (inside, release) = (Parker::new(), Parker::new());
                scope(|threads| {
                    threads.spawn(|| {
                        with(|_| {
                            inside.unpark();
                            release.park();
                        });
                    });
                    inside.park();
                    let entered = threads.spawn(|| with(|_| 7)).join();
                    release.unpark();
                    assert_eq!(entered, 7);
                });
            });
        }
    }
}
