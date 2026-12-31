// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The time of a test, as the program's time base the library reads it by (`zext_time_base_*`):
//! a clock that stands still until the test or the reads it states move it (`StillClock`), which
//! the sessions and the scouts whose configs name the time base run on in place of the host's.

use core::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Arc;

use crate::result::Z_OK;
use crate::time_base::{
    zext_loaned_time_base_t, zext_owned_time_base_t, zext_time_base_advanced, zext_time_base_drop,
    zext_time_base_loan, zext_time_base_move, zext_time_base_new_in, zext_time_base_storage_size,
    zext_time_base_t,
};
use wz_host_test_support::program_storage::ProgramStorage;
use wz_host_test_support::still_clock::StillClock;

/// The time base's read of its time.
unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
    // SAFETY: the context is a reference to the clock the time base holds until its drop.
    unsafe { &*context.cast::<StillClock>() }.read_ns()
}

/// The time base's drop: its reference to the clock let go of.
unsafe extern "C" fn dropped(context: *mut c_void) {
    // SAFETY: the reference `WorldTime::of` made for the time base, let go of once, here.
    drop(unsafe { Arc::from_raw(context.cast::<StillClock>().cast_const()) });
}

/// A test's time, and the program's reference to the time base that reads it.
pub(crate) struct WorldTime {
    clock: Arc<StillClock>,
    /// The program's reference, at a place of its own; null once the time has ended.
    base: AtomicPtr<zext_owned_time_base_t>,
}

impl WorldTime {
    /// The time `clock` tells, whose word is said to the time base that reads it.
    pub(crate) fn of(clock: StillClock) -> Self {
        let clock = Arc::new(clock);
        let calls = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: Arc::into_raw(Arc::clone(&clock)).cast_mut().cast(),
            now_ns: Some(now_ns),
            drop: Some(dropped),
        };
        let base = Box::into_raw(Box::new(zext_owned_time_base_t {
            handle: core::ptr::null_mut(),
        }));
        let storage = ProgramStorage::leaked(zext_time_base_storage_size);
        // SAFETY: a place of this value's own, a storage nothing else is given, and the calls, which
        // the time base copies.
        assert_eq!(
            unsafe { zext_time_base_new_in(base, storage.at(), storage.bytes(), &calls) },
            Z_OK
        );
        let to = AtomicPtr::new(base);
        clock.say_by(move || {
            // SAFETY: the program's reference, which stands until the word is silenced. A time
            // base takes the program's word from inside its read: the read holds it shared, and
            // the word takes no more.
            let told =
                unsafe { zext_time_base_advanced(zext_time_base_loan(to.load(Ordering::SeqCst))) };
            assert_eq!(told, Z_OK, "the word to the time base");
        });
        Self {
            clock,
            base: AtomicPtr::new(base),
        }
    }

    /// The time base, lent until the time ends.
    pub(crate) fn loan(&self) -> *const zext_loaned_time_base_t {
        let base = self.base.load(Ordering::SeqCst);
        assert!(!base.is_null(), "the time has not ended");
        // SAFETY: the program's reference, which stands until the end.
        unsafe { zext_time_base_loan(base) }
    }

    /// Move the time on by `ms` and tell all that read it.
    pub(crate) fn advance_ms(&self, ms: u64) {
        self.clock.advance_ms(ms);
    }

    /// The time in milliseconds: no look of a wait's.
    pub(crate) fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    /// A wait may find what it waits for from here on (`StillClock::turned`).
    #[cfg(all(
        feature = "app-transport",
        feature = "peer",
        feature = "session-step",
        feature = "config-drive",
        feature = "connectivity"
    ))]
    pub(crate) fn turned(&self) {
        self.clock.turned();
    }

    /// Let go of the program's reference; the time base goes with the last that holds it.
    pub(crate) fn end(&self) {
        self.clock.silence();
        let base = self.base.swap(core::ptr::null_mut(), Ordering::SeqCst);
        if !base.is_null() {
            // SAFETY: the program's reference `of` made, let go of once, then its place.
            unsafe {
                zext_time_base_drop(zext_time_base_move(base));
                drop(Box::from_raw(base));
            }
        }
    }
}

impl Drop for WorldTime {
    fn drop(&mut self) {
        self.end();
    }
}
