// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The time of a program's sessions (`zext_time_base_*`): theirs in place of the host's clock, it
//! stands until the test moves it. So no deadline of a session passes because its host stood still.
#![allow(dead_code)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};

use wz_capi_pico::time_base::{
    zext_config_set_time_base, zext_loaned_time_base_t, zext_owned_time_base_t,
    zext_time_base_advanced, zext_time_base_drop, zext_time_base_loan, zext_time_base_move,
    zext_time_base_new_in, zext_time_base_storage_size, zext_time_base_t,
};
use wz_capi_pico::{z_config_loan_mut, z_owned_config_t, Z_OK};
use wz_host_test_support::program_storage::ProgramStorage;

/// The program's time in nanoseconds, which the time base reads.
unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
    // SAFETY: the time, leaked so it outlives every session that read it.
    unsafe { &*context.cast_const().cast::<AtomicU64>() }.load(Ordering::SeqCst)
}

/// A program's time, and the time base its sessions read it through.
pub(crate) struct ProgramTime {
    now: &'static AtomicU64,
    base: zext_owned_time_base_t,
}

// SAFETY: a time base is told that its time moved from any thread, and the rest is an atomic.
unsafe impl Sync for ProgramTime {}

impl ProgramTime {
    /// A time that starts at one second and stands.
    pub(crate) fn new() -> Self {
        let now: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(1_000_000_000)));
        // SAFETY: a zeroed owned time base is the gravestone, which the door overwrites.
        let mut base: zext_owned_time_base_t = unsafe { core::mem::zeroed() };
        let calls = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: core::ptr::from_ref(now).cast_mut().cast(),
            now_ns: Some(now_ns),
            drop: None,
        };
        let place = ProgramStorage::leaked(zext_time_base_storage_size);
        // SAFETY: a place of this frame, and the calls, which the time base copies.
        let made = unsafe { zext_time_base_new_in(&mut base, place.at(), place.bytes(), &calls) };
        assert_eq!(made, Z_OK);
        Self { now, base }
    }

    /// The session opened from `config` runs on this time.
    pub(crate) fn rule(&self, config: &mut z_owned_config_t) {
        // SAFETY: an owned config of the caller's, and this time's own base, live.
        let ruled = unsafe {
            zext_config_set_time_base(z_config_loan_mut(config), zext_time_base_loan(&self.base))
        };
        assert_eq!(ruled, Z_OK);
    }

    /// The loan of the time base, for a door that is handed one beside its config.
    pub(crate) fn loan(&self) -> *const zext_loaned_time_base_t {
        // SAFETY: this time's own base, live.
        unsafe { zext_time_base_loan(&self.base) }
    }

    /// Move the time on by `ms` and tell every wait on it.
    pub(crate) fn advance_ms(&self, ms: u64) {
        self.now.fetch_add(ms * 1_000_000, Ordering::SeqCst);
        // SAFETY: this time's own base, live.
        let told = unsafe { zext_time_base_advanced(zext_time_base_loan(&self.base)) };
        assert_eq!(told, Z_OK);
    }

    /// The time, in milliseconds.
    pub(crate) fn now_ms(&self) -> u64 {
        self.now.load(Ordering::SeqCst) / 1_000_000
    }
}

impl Drop for ProgramTime {
    fn drop(&mut self) {
        // SAFETY: this time's reference to its base, let go of once; a session still open holds its
        // own.
        unsafe { zext_time_base_drop(zext_time_base_move(&mut self.base)) };
    }
}
