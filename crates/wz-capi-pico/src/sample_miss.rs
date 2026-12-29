// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The miss an advanced subscriber tells a program of, and the miss closure a program owns: their
//! types, and the doors that make, null, check, loan, move, take, call and drop the closure.
//!
//! Every build has them. zenoh-pico defines the miss closure outside its
//! `Z_FEATURE_ADVANCED_SUBSCRIPTION` (`vendor/zenoh-pico/src/api/api.c` @
//! `_Z_OWNED_FUNCTIONS_CLOSURE_IMPL_PREFIX(ze, closure_miss, ze_closure_miss_callback_t, z_closure_drop_callback_t)`),
//! so a program that names one links against a library without advanced subscribers. What
//! calls one is the advanced subscriber's
#![cfg_attr(feature = "advanced", doc = "([`crate::advanced`]).")]
#![cfg_attr(
    not(feature = "advanced"),
    doc = "(`crate::advanced`, a module of the builds with `advanced`)."
)]

use core::ffi::c_void;

use crate::entity::z_entity_global_id_t;
use crate::ffi::guarded;
use crate::pubsub::z_closure_drop_callback_t;
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};

/// pico `ze_miss_t` (`api/types.h:568-570`), 24 B / align 4 measured.
#[repr(C)]
pub struct ze_miss_t {
    pub source: z_entity_global_id_t,
    pub nb: u32,
}

/// pico `ze_closure_miss_callback_t`: `void call(const ze_miss_t*, void*)`.
pub type ze_closure_miss_callback_t = Option<unsafe extern "C" fn(*const ze_miss_t, *mut c_void)>;

/// Owned miss closure (pico `ze_owned_closure_miss_t`, 24 B — the same
/// `{ context, call, drop }` shape every closure family in this crate uses).
#[repr(C)]
pub struct ze_owned_closure_miss_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: ze_closure_miss_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned miss closure, same layout.
#[repr(C)]
pub struct ze_loaned_closure_miss_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: ze_closure_miss_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved miss closure (pico `ze_moved_closure_miss_t`).
#[repr(C)]
pub struct ze_moved_closure_miss_t {
    pub(crate) _this: ze_owned_closure_miss_t,
}

// Read by an advanced subscriber, which takes the program's closure from where it moved it.
#[cfg(any(test, feature = "advanced"))]
impl ze_owned_closure_miss_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

/// Zero an owned miss closure (pico `ze_internal_closure_miss_null`).
#[no_mangle]
pub unsafe extern "C" fn ze_internal_closure_miss_null(closure: *mut ze_owned_closure_miss_t) {
    crate::abi::owned_row!(
        null ze_owned_closure_miss_t,
        ze_internal_closure_miss_null,
        facts || crate::abi::CLOSURE,
    );
    crate::abi::obj_null(closure.cast(), crate::abi::CLOSURE);
}

/// `true` iff the owned miss closure carries a callback (pico
/// `ze_internal_closure_miss_check`).
#[no_mangle]
pub unsafe extern "C" fn ze_internal_closure_miss_check(
    closure: *const ze_owned_closure_miss_t,
) -> bool {
    crate::abi::owned_row!(
        check ze_owned_closure_miss_t,
        ze_internal_closure_miss_check,
        facts || crate::abi::CLOSURE,
    );
    crate::abi::closure_check(closure.cast())
}

/// Build an owned miss closure (pico `ze_closure_miss`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss(
    closure: *mut ze_owned_closure_miss_t,
    call: ze_closure_miss_callback_t,
    drop: z_closure_drop_callback_t,
    context: *mut c_void,
) -> ZResult {
    guarded(|| {
        if closure.is_null() {
            return Z_ERR_NULL;
        }
        *closure = ze_owned_closure_miss_t {
            context,
            call,
            drop,
        };
        Z_OK
    })
}

/// Borrow a miss closure (pico `ze_closure_miss_loan`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_loan(
    closure: *const ze_owned_closure_miss_t,
) -> *const ze_loaned_closure_miss_t {
    closure as *const ze_loaned_closure_miss_t
}

/// Move-cast a miss closure (pico `ze_closure_miss_move`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_move(
    closure: *mut ze_owned_closure_miss_t,
) -> *mut ze_moved_closure_miss_t {
    closure as *mut ze_moved_closure_miss_t
}

/// Take a moved miss closure (pico `ze_closure_miss_take`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_take(
    dst: *mut ze_owned_closure_miss_t,
    src: *mut ze_moved_closure_miss_t,
) {
    crate::abi::owned_row!(
        take ze_owned_closure_miss_t, ze_closure_miss_take, facts || crate::abi::CLOSURE
    );
    crate::abi::obj_move(dst.cast(), src.cast(), crate::abi::CLOSURE);
}

/// Drop a moved miss closure (pico `ze_closure_miss_drop`), running its C
/// `drop(context)` exactly once.
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_drop(closure: *mut ze_moved_closure_miss_t) {
    crate::abi::owned_row!(
        drop ze_owned_closure_miss_t, ze_closure_miss_drop, facts || crate::abi::CLOSURE
    );
    let _ = crate::abi::closure_drop(closure.cast());
}

/// Invoke a miss closure directly (pico `ze_closure_miss_call`).
#[no_mangle]
pub unsafe extern "C" fn ze_closure_miss_call(
    closure: *const ze_loaned_closure_miss_t,
    miss: *const ze_miss_t,
) {
    let _ = crate::ffi::catch(|| {
        if closure.is_null() {
            return Z_OK;
        }
        if let Some(call) = (*closure).call {
            call(miss, (*closure).context);
        }
        Z_OK
    });
}

// The miss closure's null, check, take and drop are every closure's bodies, which read its words
// where the block lays them.
crate::abi::closure_shares_the_block!(ze_owned_closure_miss_t);

#[cfg(test)]
mod tests {
    use super::*;

    /// A miss closure is made, moved, called and dropped in a build without advanced subscribers as in one with them, its context let
    /// go of once. Turned red by a door of the family such a build leaves out, or by a take that
    /// leaves the source holding the context.
    #[test]
    fn a_miss_closure_has_its_family_in_every_build() {
        #[derive(Default)]
        struct Seen {
            calls: usize,
            drops: usize,
        }
        unsafe extern "C" fn call(event: *const ze_miss_t, context: *mut c_void) {
            assert!(event.is_null());
            // SAFETY: the context is the test's `Seen`, live for every call.
            unsafe { (*context.cast::<Seen>()).calls += 1 };
        }
        unsafe extern "C" fn drop(context: *mut c_void) {
            // SAFETY: as `call`'s.
            unsafe { (*context.cast::<Seen>()).drops += 1 };
        }
        let mut seen = Seen::default();
        let mut closure = ze_owned_closure_miss_t::null_value();
        let mut taken = ze_owned_closure_miss_t::null_value();
        // SAFETY: the closures are this frame's, and `seen` outlives their last call.
        unsafe {
            ze_internal_closure_miss_null(&mut closure);
            assert!(!ze_internal_closure_miss_check(&closure));
            let context = core::ptr::addr_of_mut!(seen).cast::<c_void>();
            assert_eq!(
                ze_closure_miss(&mut closure, Some(call), Some(drop), context),
                Z_OK
            );
            assert!(ze_internal_closure_miss_check(&closure));
            ze_closure_miss_take(&mut taken, ze_closure_miss_move(&mut closure));
            assert!(!ze_internal_closure_miss_check(&closure));
            ze_closure_miss_call(ze_closure_miss_loan(&taken), core::ptr::null());
            ze_closure_miss_drop(ze_closure_miss_move(&mut closure));
            ze_closure_miss_drop(ze_closure_miss_move(&mut taken));
        }
        assert_eq!((seen.calls, seen.drops), (1, 1));
    }

    /// The miss closure's family runs on every closure's bodies: take moves all three words and
    /// leaves the source null, drop runs the program's `drop(context)` once and a second drop
    /// nothing, and null forgets a closure without running it. Turned red by a take or a null over
    /// facts short of the three words, which would leave the `drop` word behind.
    #[test]
    fn the_miss_closures_family_runs_on_the_closure_bodies() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn no_call(_miss: *const ze_miss_t, _context: *mut c_void) {}
        unsafe extern "C" fn count_drop(context: *mut c_void) {
            // SAFETY: the context is the counter below, which outlives every closure over it.
            let count = unsafe { &*context.cast::<AtomicUsize>() };
            count.fetch_add(1, Ordering::SeqCst);
        }

        let drops = AtomicUsize::new(0);
        let context = core::ptr::from_ref(&drops).cast_mut().cast::<c_void>();
        let closure = || ze_owned_closure_miss_t {
            context,
            call: Some(no_call),
            drop: Some(count_drop),
        };
        let mut src = closure();
        let mut dst = ze_owned_closure_miss_t::null_value();
        // SAFETY: owned closures of this crate's layout over a counter that outlives them.
        unsafe {
            assert!(ze_internal_closure_miss_check(&src));
            ze_closure_miss_take(&mut dst, ze_closure_miss_move(&mut src));
            assert!(!ze_internal_closure_miss_check(&src));
            assert!(src.context.is_null() && src.drop.is_none());
            assert!(dst.drop.is_some() && dst.context == context);
            ze_closure_miss_drop(ze_closure_miss_move(&mut dst));
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            assert!(!ze_internal_closure_miss_check(&dst));
            ze_closure_miss_drop(ze_closure_miss_move(&mut dst));
            assert_eq!(
                drops.load(Ordering::SeqCst),
                1,
                "a second drop runs nothing"
            );

            let mut forgotten = closure();
            ze_internal_closure_miss_null(&mut forgotten);
            assert!(forgotten.context.is_null() && forgotten.drop.is_none());
            assert_eq!(drops.load(Ordering::SeqCst), 1, "null runs nothing");
        }
    }
}
