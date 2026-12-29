// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The program's own references to its two transports, for the test files that play a program
//! over `zext_transport_*`.
//!
//! A call of the program's names its transport by a loan of the slot it owns, and the library
//! reads the slot and the transport behind it for the length of the call. Calls come from the
//! program's own threads and from the session's threads through the program's callbacks (a
//! `close` that tells the other end), at any moment up to the drop. So every call is counted
//! under the lock the drop takes: the drop takes the slot out of the table, waits until no call
//! is inside it, and only then releases the program's reference and frees the slot, while a call
//! that starts after the slot left finds no transport and is refused by name.
//!
//! The lock is not held across a call: a call can lead the library to call the program back, and
//! the program to call again, so a nested call is counted and never waits. The thread that drops
//! a transport must not be inside a call of the same transport. Nothing on the call path
//! allocates, so a window that counts allocations counts the library's alone. The lock and the
//! drop's wait are the host's through `wz-host-sync`, so a run of the model checker sees a thread
//! that waits on them as waiting, as it sees the library's own.
#![allow(dead_code)]

use wz_host_sync::{Condvar, Mutex, MutexGuard};

use wz_capi_pico::app_transport::{
    zext_internal_transport_check, zext_loaned_transport_t, zext_owned_transport_t,
    zext_transport_drop, zext_transport_loan, zext_transport_move, zext_transport_new,
    zext_transport_storage_t, zext_transport_t,
};
use wz_capi_pico::Z_OK;

/// Where a transport of the program's lies: storage the library has from the door that makes the
/// transport until the transport's `drop(context)` runs, when it is the program's again. So the
/// context of the transport's calls holds it, and lets it go with itself in that call.
pub(crate) struct TransportPlace(*mut zext_transport_storage_t);

// SAFETY: a storage of the heap's, owned by this alone and reached through it by nobody but the
// library, whose holds say when it is over.
unsafe impl Send for TransportPlace {}

impl TransportPlace {
    pub(crate) fn new() -> Self {
        Self(Box::into_raw(Box::new(zext_transport_storage_t::new())))
    }

    /// The storage, for the door that makes the transport ([`ProgramTransports::make`]).
    pub(crate) fn storage(&self) -> *mut zext_transport_storage_t {
        self.0
    }
}

impl Drop for TransportPlace {
    fn drop(&mut self) {
        // SAFETY: made with `Box::into_raw` and let go of once, by the context in the transport's
        // `drop`, which gives the storage back.
        drop(unsafe { Box::from_raw(self.0) });
    }
}

/// One transport of the program's: the address of its owned slot (0 when there is none) and how
/// many calls are inside it now.
#[derive(Clone, Copy)]
struct Slot {
    owned: usize,
    calls: usize,
}

const EMPTY: Slot = Slot { owned: 0, calls: 0 };

/// The program's two transports, named by index (0 and 1).
pub(crate) struct ProgramTransports {
    slots: Mutex<[Slot; 2]>,
    /// Told whenever the calls inside a transport fall to none.
    idle: Condvar,
}

impl Default for ProgramTransports {
    fn default() -> Self {
        Self {
            slots: Mutex::new([EMPTY; 2]),
            idle: Condvar::new(),
        }
    }
}

/// A call inside a transport, uncounted when it ends, an unwinding one included.
struct Inside<'a> {
    transports: &'a ProgramTransports,
    index: usize,
}

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        let mut slots = self.transports.lock();
        slots[self.index].calls -= 1;
        if slots[self.index].calls == 0 {
            self.transports.idle.notify_all();
        }
    }
}

impl ProgramTransports {
    /// The table: an unwinding call is uncounted through it, and the counts it holds are whole
    /// whenever its lock is free.
    fn lock(&self) -> MutexGuard<'_, [Slot; 2]> {
        self.slots.lock()
    }

    /// Make transport `index` over `calls` in `storage`, a [`TransportPlace`]'s the context of the
    /// calls holds: owned at a stable address, which the program's own thread names when it gives
    /// the transport to a config.
    pub(crate) fn make(
        &self,
        index: usize,
        calls: &zext_transport_t,
        storage: *mut zext_transport_storage_t,
    ) -> *mut zext_owned_transport_t {
        let owned: *mut zext_owned_transport_t =
            Box::into_raw(Box::new(unsafe { std::mem::zeroed() }));
        assert_eq!(unsafe { zext_transport_new(owned, storage, calls) }, Z_OK);
        let mut slots = self.lock();
        assert_eq!(slots[index].owned, 0, "transport {index} is made once");
        slots[index].owned = owned as usize;
        owned
    }

    /// The owned slot of transport `index`, for the program's own thread while it holds it.
    pub(crate) fn owned(&self, index: usize) -> *mut zext_owned_transport_t {
        let raw = self.lock()[index].owned;
        assert_ne!(raw, 0, "transport {index} is made and not dropped");
        raw as *mut zext_owned_transport_t
    }

    /// Whether transport `index` is made and not dropped.
    pub(crate) fn holds(&self, index: usize) -> bool {
        self.lock()[index].owned != 0
    }

    /// Run `f` with a loan of transport `index`, counted inside it until `f` returns; a null
    /// loan, which every call refuses by name, once it was dropped. `f` must not keep the loan.
    pub(crate) fn call<R>(
        &self,
        index: usize,
        f: impl FnOnce(*const zext_loaned_transport_t) -> R,
    ) -> R {
        let raw = {
            let mut slots = self.lock();
            let slot = &mut slots[index];
            if slot.owned != 0 {
                slot.calls += 1;
            }
            slot.owned
        };
        if raw == 0 {
            return f(std::ptr::null());
        }
        let _inside = Inside {
            transports: self,
            index,
        };
        f(unsafe { zext_transport_loan(raw as *const zext_owned_transport_t) })
    }

    /// Release the program's reference to transport `index` and free its slot, once no call is
    /// inside it; false when there was none to drop.
    pub(crate) fn drop_transport(&self, index: usize) -> bool {
        let raw = {
            let mut slots = self.lock();
            let raw = std::mem::take(&mut slots[index].owned);
            while slots[index].calls > 0 {
                slots = self.idle.wait(slots);
            }
            raw
        };
        if raw == 0 {
            return false;
        }
        let owned = raw as *mut zext_owned_transport_t;
        unsafe {
            zext_transport_drop(zext_transport_move(owned));
            assert!(!zext_internal_transport_check(owned));
            drop(Box::from_raw(owned));
        }
        true
    }
}
