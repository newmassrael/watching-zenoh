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
    #[cfg(not(feature = "single-context"))]
    {
        critical_section::with(f)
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

    /// A section takes no lock of the process on a host: a section is entered and left on one
    /// thread while another thread is inside one. Turned red by a `single-context` build whose
    /// sections take the program's `critical-section` implementation, where the second would wait
    /// for the first, which waits for it.
    #[test]
    fn a_section_is_entered_while_another_thread_is_inside_one() {
        extern crate std;

        let (inside_tx, inside_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            with(|_| {
                inside_tx.send(()).expect("the test is listening");
                // Bounded, so a section that waited reads as a wrong answer and not as a test
                // that never ends.
                let _ = release_rx.recv_timeout(std::time::Duration::from_secs(3));
            });
        });
        inside_rx.recv().expect("the holder is inside its section");
        let (done_tx, done_rx) = std::sync::mpsc::channel::<u32>();
        let entering = std::thread::spawn(move || {
            let _ = done_tx.send(with(|_| 7));
        });
        let entered = done_rx.recv_timeout(std::time::Duration::from_secs(2));
        let _ = release_tx.send(());
        holder.join().expect("the holder ran");
        entering.join().expect("the second section ran");
        assert_eq!(
            entered.ok(),
            Some(7),
            "a section waited for another thread's"
        );
    }
}
