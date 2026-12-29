// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The MATCHING plane — pico `Z_FEATURE_MATCHING`: is anybody subscribed to
//! what this publisher publishes.
//!
//! Binds wz's already-active `session-matching` atom
//! (`Publisher::get_matching_status` / `Publisher::declare_matching_listener`)
//! through the engine's `declare_matching_listener`,
//! which is where the cross-face aggregation lives. No new protocol: the
//! verdict is read off the remote-subscriber declarations wz already tracks.
//!
//! ## Why this closes a program rather than a symbol
//!
//! `z_pub.c` is upstream's canonical publisher, and measured against wz's
//! cdylib it was missing exactly two exports — `z_closure_matching_status_move`
//! and `z_publisher_declare_background_matching_listener`. Both are in the
//! `-a` (add-matching-listener) arm, which the program links unconditionally
//! and calls only when the flag is passed. So the ENTIRE canonical publisher
//! was un-droppable-in over an optional feature's two symbols.
//!
//! The family goes out whole (poll, one-shot listener, background listener,
//! the closure constructors, the listener ownership family) rather than just
//! the two `z_pub.c` needs. Exporting only what a witness exercises is what
//! produced this crate's `z_put_options_default`-absent-while-`z_get_options_default`-present
//! asymmetry, and an asymmetric family fails to link for the NEXT program
//! instead of this one.
//!
//! ## A listener is its entity's write filter's
//!
//! pico registers a matching listener on the entity's write filter, so it counts
//! what the filter counts and goes when the filter goes. Every form here declares
//! it on the entity's `WriteFilter` (`write_filter.rs`), which
//! retracts it with the entity. pico's `*_declare_background_*` forms return no
//! handle: their listener lives as long as its entity. The one-shot form hands
//! its row back inside a `z_owned_matching_listener_t`, an entity's handle
//! (`crate::entity_handle`), and `z_undeclare_matching_listener` retracts it
//! sooner, through the one release of every entity.

use core::ffi::c_void;

use crate::ffi::{guarded, InCallback};
use crate::pubsub::{z_closure_drop_callback_t, z_loaned_publisher_t};
use crate::refusal::{refusal_code, Door};
use crate::result::{ZResult, Z_ERR_GENERIC, Z_ERR_NULL, Z_OK};
use crate::write_filter::{with_filter, FilterOn};

/// pico `z_matching_status_t` — `{ bool matching }`, 1 B measured, field at
/// offset 0. Passed to the callback BY POINTER, so its layout is read by C.
#[repr(C)]
pub struct z_matching_status_t {
    /// Whether at least one remote declaration currently intersects the
    /// publisher's keyexpr.
    pub matching: bool,
}

/// pico `z_closure_matching_status_callback_t`:
/// `void call(const z_matching_status_t*, void*)`.
pub type z_closure_matching_status_callback_t =
    Option<unsafe extern "C" fn(*const z_matching_status_t, *mut c_void)>;

/// Owned matching-status closure (pico `z_owned_closure_matching_status_t`,
/// 24 B: `{ context, call, drop }`, the same shape as every other pico
/// closure).
#[repr(C)]
pub struct z_owned_closure_matching_status_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_matching_status_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned matching-status closure, same layout.
#[repr(C)]
pub struct z_loaned_closure_matching_status_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_matching_status_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved matching-status closure (pico `z_moved_closure_matching_status_t`).
#[repr(C)]
pub struct z_moved_closure_matching_status_t {
    pub(crate) _this: z_owned_closure_matching_status_t,
}

impl z_owned_closure_matching_status_t {
    #[inline]
    fn null_value() -> Self {
        Self {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

/// A C matching status callback as the port holds it ([`wz_capi_port::CCall`]).
fn erase_matching_call(
    call: unsafe extern "C" fn(*const z_matching_status_t, *mut c_void),
) -> wz_capi_port::CCall {
    // SAFETY: the two differ in the pointee of the first argument alone, and pointers to sized
    // types are passed alike, so the function is called as it was written to be.
    unsafe {
        core::mem::transmute::<
            unsafe extern "C" fn(*const z_matching_status_t, *mut c_void),
            wz_capi_port::CCall,
        >(call)
    }
}

/// How the engine calls a C matching closure: `matching` handed to it by pointer, marked as one
/// of the program's callbacks, so an undeclare it makes of its own listener, or a drop of the
/// entity that holds it, returns at once rather than waiting on itself. An unwind out of the C
/// callback is caught here rather than crossing into the thread that delivers.
///
/// # Safety
/// `call` is a C matching callback [`erase_matching_call`] erased, and `context` its context,
/// alive until its drop runs, which comes after the last call.
pub(crate) unsafe fn marshal_matching(
    call: wz_capi_port::CCall,
    context: *mut c_void,
    matching: bool,
) {
    let status = z_matching_status_t { matching };
    // SAFETY: the caller's; the status outlives the call.
    unsafe { InCallback::call(call, core::ptr::from_ref(&status).cast::<c_void>(), context) };
}

/// The engine's callback of the C closure `closure`, taken from the program: the row holds it, calls
/// it through [`marshal_matching`] and runs its `drop(context)` once, after its last call.
fn matching_sink(closure: z_owned_closure_matching_status_t) -> crate::session::Matching {
    // SAFETY: a C matching closure may be called from any thread, and the engine never calls one
    // listener's from two at once; its drop runs once, after the last call, as the engine's row
    // lets it go.
    unsafe {
        held_matching(
            closure.call.map(erase_matching_call),
            closure.context,
            closure.drop,
        )
    }
}

/// A C matching closure's parts as the cooperative engine's row holds them: this ABI's own
/// matching callback.
///
/// # Safety
/// [`crate::callbacks::PicoMatching::c`]'s.
#[inline(always)]
unsafe fn held_matching(
    call: Option<wz_capi_port::CCall>,
    context: *mut c_void,
    drop: Option<wz_capi_port::CDrop>,
) -> crate::session::Matching {
    // SAFETY: the caller's.
    unsafe { crate::callbacks::PicoMatching::c(call, context, drop, None) }
}

/// Owned matching listener (pico `z_owned_matching_listener_t`, 24 B measured).
#[repr(C)]
pub struct z_owned_matching_listener_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 2],
}

/// Loaned matching listener (pico `z_loaned_matching_listener_t`).
#[repr(C)]
pub struct z_loaned_matching_listener_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 2],
}

/// Moved matching listener (pico `z_moved_matching_listener_t`).
#[repr(C)]
pub struct z_moved_matching_listener_t {
    pub(crate) _this: z_owned_matching_listener_t,
}

impl z_owned_matching_listener_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 2],
        }
    }
}

// --- closure exports -------------------------------------------------------

crate::abi::impl_closure_doors!(
    z_owned_closure_matching_status_t,
    z_loaned_closure_matching_status_t,
    z_moved_closure_matching_status_t,
    z_closure_matching_status_callback_t,
    *const z_matching_status_t,
    z_closure_matching_status,
    z_closure_matching_status_call,
    z_internal_closure_matching_status_null,
    z_internal_closure_matching_status_check,
    z_closure_matching_status_loan,
    z_closure_matching_status_move
);

/// Take a moved matching-status closure (pico
/// `z_closure_matching_status_take`), nulling the source — pico's
/// consume-on-take contract, so the `drop` runs exactly once.
#[no_mangle]
pub unsafe extern "C" fn z_closure_matching_status_take(
    closure: *mut z_owned_closure_matching_status_t,
    src: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    crate::abi::owned_row!(
        take z_owned_closure_matching_status_t, z_closure_matching_status_take,
        facts || crate::abi::CLOSURE
    );
    guarded(|| {
        if closure.is_null() || src.is_null() {
            return Z_ERR_NULL;
        }
        crate::abi::obj_move(closure.cast(), src.cast(), crate::abi::CLOSURE);
        Z_OK
    })
}

/// Release a matching-status closure (pico `z_closure_matching_status_drop`),
/// invoking the caller's `drop(context)` once.
#[no_mangle]
pub unsafe extern "C" fn z_closure_matching_status_drop(
    closure: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    crate::abi::owned_row!(
        drop z_owned_closure_matching_status_t, z_closure_matching_status_drop,
        facts || crate::abi::CLOSURE
    );
    guarded(|| crate::abi::closure_drop(closure.cast()))
}

// --- matching-listener ownership family ------------------------------------

// A listener's block holds an entity's handle, its session's engine and its row, let go of by the
// one release of every entity, whose answer is pico's for a listener, as its row's tag tells it
// (`crate::entity_handle::undeclare_code`): `Z_OK` on every path, a closed session's and a
// listener its filter retired already too. The engine's row of the listener holds the C closure
// and lets it go, and the entity's write filter retires the row with itself, so the door keeps
// nothing of the listener beside its block.
crate::abi::impl_type_facts!(z_owned_matching_listener_t, entity);

/// Null an owned matching listener (pico `z_internal_matching_listener_null`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_matching_listener_null(
    listener: *mut z_owned_matching_listener_t,
) {
    crate::abi::owned_row!(null z_owned_matching_listener_t, z_internal_matching_listener_null);
    crate::abi::obj_null(listener.cast(), <z_owned_matching_listener_t>::facts());
}

/// Whether an owned matching listener is live (pico
/// `z_internal_matching_listener_check`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_matching_listener_check(
    listener: *const z_owned_matching_listener_t,
) -> bool {
    crate::abi::owned_row!(check z_owned_matching_listener_t, z_internal_matching_listener_check);
    crate::abi::obj_check(listener.cast())
}

/// Borrow an owned matching listener (pico `z_matching_listener_loan`).
#[no_mangle]
pub unsafe extern "C" fn z_matching_listener_loan(
    listener: *const z_owned_matching_listener_t,
) -> *const z_loaned_matching_listener_t {
    listener as *const z_loaned_matching_listener_t
}

/// Borrow an owned matching listener mutably (pico
/// `z_matching_listener_loan_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_matching_listener_loan_mut(
    listener: *mut z_owned_matching_listener_t,
) -> *mut z_loaned_matching_listener_t {
    listener as *mut z_loaned_matching_listener_t
}

/// Move an owned matching listener (pico `z_matching_listener_move`).
#[no_mangle]
pub unsafe extern "C" fn z_matching_listener_move(
    listener: *mut z_owned_matching_listener_t,
) -> *mut z_moved_matching_listener_t {
    listener as *mut z_moved_matching_listener_t
}

/// Take a moved matching listener (pico `z_matching_listener_take`).
#[no_mangle]
pub unsafe extern "C" fn z_matching_listener_take(
    listener: *mut z_owned_matching_listener_t,
    src: *mut z_moved_matching_listener_t,
) -> ZResult {
    crate::abi::owned_row!(take z_owned_matching_listener_t, z_matching_listener_take);
    guarded(|| {
        if listener.is_null() || src.is_null() {
            return Z_ERR_NULL;
        }
        crate::abi::obj_move(
            listener.cast(),
            src.cast(),
            <z_owned_matching_listener_t>::facts(),
        );
        Z_OK
    })
}

crate::abi::retire_doors! {
    /// Drop a matching listener (pico `z_matching_listener_drop` is
    /// `z_undeclare_matching_listener`): the same path as its undeclaration.
    z_matching_listener_drop(z_moved_matching_listener_t => z_owned_matching_listener_t)
        -> ZResult, vacant Z_OK;
}

// --- publisher-side exports ------------------------------------------------

/// Poll the current matching status (pico `z_publisher_get_matching_status`).
///
/// pico answers it from the publisher's write filter
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `matching_status->matching = !_z_write_filter_active(&publisher->_filter);`), and so
/// does this: `true` when what the filter counts has a match — a connected peer's
/// subscriber, and with `local-subscriber` the session's own for a publisher whose
/// destination admits it. The listener counts the same, so the poll and the callback
/// cannot disagree.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_get_matching_status(
    publisher: *const z_loaned_publisher_t,
    matching_status: *mut z_matching_status_t,
) -> ZResult {
    guarded(|| {
        with_filter(publisher.cast(), |filter| {
            status_on_filter(filter, matching_status)
        })
    })
}

/// Declare a matching listener, handing back a handle (pico
/// `z_publisher_declare_matching_listener`).
///
/// The moved closure is consumed on EVERY path including the failure ones —
/// pico's ownership transfer is unconditional once the call is made, so an
/// early return that skipped the release would leak the caller's context.
///
/// A publisher whose settings say it takes none (`crate::publisher_settings`,
/// `ZEXT_QOS_MATCHING`) refuses it with `ZEXT_ERR_POLICY_OFF`, the closure let go as any refusal
/// lets it, and the background door refuses it alike.
#[no_mangle]
pub unsafe extern "C" fn z_publisher_declare_matching_listener(
    publisher: *const z_loaned_publisher_t,
    listener: *mut z_owned_matching_listener_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    listen_on_publisher(publisher, listener, callback)
}

/// [`z_publisher_declare_matching_listener`], which the background door asks for too, with a null
/// slot.
///
/// # Safety
/// As [`z_publisher_declare_matching_listener`]'s.
// Out of line: the one body both doors enter. Not the exported name itself: a call of one goes
// through the image's address table.
#[inline(never)]
unsafe fn listen_on_publisher(
    publisher: *const z_loaned_publisher_t,
    listener: *mut z_owned_matching_listener_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    guarded(|| {
        #[cfg(feature = "publisher-settings")]
        if crate::write_filter::filtered_at(publisher.cast()).is_some_and(|at| !at.takes_matching())
        {
            // Declared on no filter: the slot and the closure are left as every refusal leaves
            // them, and a call with no closure keeps its own code.
            return match declare_on_filter(None, publisher.cast(), listener, callback) {
                Z_ERR_NULL => Z_ERR_NULL,
                _ => crate::result::ZEXT_ERR_POLICY_OFF,
            };
        }
        with_filter(publisher.cast(), |filter| {
            declare_on_filter(filter.ok(), publisher.cast(), listener, callback)
        })
    })
}

/// Declare a session-lifetime matching listener with no handle (pico
/// `z_publisher_declare_background_matching_listener`).
#[no_mangle]
pub unsafe extern "C" fn z_publisher_declare_background_matching_listener(
    publisher: *const z_loaned_publisher_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    // pico's background door is its handle door with a null slot, one body for both.
    listen_on_publisher(publisher, core::ptr::null_mut(), callback)
}

crate::abi::retire_doors! {
    /// Retract a matching listener (pico `z_undeclare_matching_listener`): taken off its entity's
    /// write filter, retracted from its session, and waited for until its closure's
    /// `drop(context)` has run, as pico's undeclare does, unless it is made from inside a callback.
    /// A gravestone is answered `Z_OK`, as pico's undeclare answers every listener.
    z_undeclare_matching_listener(z_moved_matching_listener_t => z_owned_matching_listener_t)
        -> ZResult, vacant Z_OK;
}

/// The one body of every matching status door, a publisher's, an advanced publisher's and a
/// querier's: whether what the entity's write filter counts has a match ([`FilterOn::matches`]),
/// written into `matching_status`.
///
/// `filter` is the entity's, with the engine its owner reaches, or the code its door refused
/// the entity with: `Z_ERR_NULL` for a handle that was not a live one, `Z_ERR_SESSION_CLOSED` for
/// one whose session is gone. Refused, nothing written: `Z_ERR_NULL` for a null
/// `matching_status`, and the entity's code.
///
/// # Safety
/// `matching_status` must be null or valid and writable.
// Inlined: the refusals and the read are no more code than the call and its arguments, and the
// door's own check of its entity is then the body's.
#[inline(always)]
pub(crate) unsafe fn status_on_filter(
    filter: Result<FilterOn<'_>, ZResult>,
    matching_status: *mut z_matching_status_t,
) -> ZResult {
    if matching_status.is_null() {
        return Z_ERR_NULL;
    }
    let filter = match filter {
        Ok(filter) => filter,
        Err(code) => return code,
    };
    // SAFETY: the caller's: a valid, writable status.
    unsafe { (*matching_status).matching = filter.matches() };
    Z_OK
}

/// The one body of every matching listener declare — a publisher's, an advanced
/// publisher's and a querier's, each with a handle and in the background: consume the
/// moved closure into the engine's callback ([`matching_sink`]) and declare the listener on the
/// entity's write filter ([`crate::write_filter::WriteFilter::declare_matching_listener`]), which
/// is where pico registers it and which retires it with itself.
///
/// `filter` is the entity's, with the engine its owner reaches, `None` when the entity's handle
/// was not a live one, and `entity` the block it was read from, which says why there is none.
/// `listener` is the handle slot, null for the BACKGROUND form, whose listener has no handle and
/// lives as long as its entity: pico's background door is its handle door with a null slot (`vendor/zenoh-pico/src/api/api.c` @
/// `return z_publisher_declare_matching_listener(publisher, NULL, callback);`).
///
/// Refused with nothing declared: a null closure or `entity` with `Z_ERR_NULL`, an entity undeclared
/// or dropped with `Z_ERR_GENERIC`, which pico answers where it finds no open session by the entity
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&publisher->_zn);`), and a listener
/// the engine refuses (a session with no listener row left among them) with the code pico's door
/// answers for the refusal ([`refusal_code`]): a listener that would never be called must not
/// read as `Z_OK`. The handle slot is left null and the closure's `drop(context)` has run on each
/// of them.
///
/// # Safety
/// `listener`'s slot must be null or valid and writable; `callback` must be null or a
/// valid moved closure, which is consumed on every path.
// Out of line: each door that declares a matching listener inlined the closure's checks.
#[inline(never)]
pub(crate) unsafe fn declare_on_filter(
    filter: Option<FilterOn<'_>>,
    entity: *const c_void,
    listener: *mut z_owned_matching_listener_t,
    callback: *mut z_moved_closure_matching_status_t,
) -> ZResult {
    let slot = (!listener.is_null()).then_some(listener);
    if let Some(slot) = slot {
        // SAFETY: the caller's.
        unsafe { *slot = z_owned_matching_listener_t::null_value() };
    }
    if callback.is_null() {
        return Z_ERR_NULL;
    }
    // Taken first, so every refusal below drops it, running the caller's `drop(context)`.
    // SAFETY: the caller's: a valid moved closure.
    let taken = unsafe {
        core::mem::replace(
            &mut (*callback)._this,
            z_owned_closure_matching_status_t::null_value(),
        )
    };
    let sink = matching_sink(taken);
    let Some(FilterOn { filter, engine }) = filter else {
        return crate::abi::vacant_code(entity, Z_ERR_GENERIC);
    };
    let row = match filter.declare_matching_listener(engine, sink) {
        Ok(row) => row,
        // The refusal let go of the callback, and so of the closure.
        Err(refused) => return refusal_code(refused, Door::MatchingListener),
    };
    if let Some(slot) = slot {
        // SAFETY: the caller's: a writable block, which holds an entity's handle (its facts hold
        // its size to it).
        unsafe {
            slot.cast::<crate::entity_handle::EntityHandle>()
                .write(crate::entity_handle::EntityHandle::declared(engine, row));
        }
    }
    // No handle will undeclare a background listener: its filter retires it with the entity.
    Z_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A status asked of no entity, or into no status, is refused with `Z_ERR_NULL` and nothing is
    /// written, through the one body and through the publisher's and the querier's doors that
    /// call it. Turned red by a body that writes a status for no entity or through a null
    /// pointer, or a door that answers a null loan with another code or writes for it.
    #[test]
    fn a_status_asked_of_no_filter_or_into_nothing_is_refused() {
        let mut status = z_matching_status_t { matching: true };
        // SAFETY: a live status of this frame, and none.
        unsafe {
            assert_eq!(status_on_filter(Err(Z_ERR_NULL), &mut status), Z_ERR_NULL);
            assert_eq!(
                status_on_filter(Err(Z_ERR_NULL), core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
        assert!(status.matching, "no entity writes no status");
        // SAFETY: null loans, which name no entity, and a live status.
        unsafe {
            assert_eq!(
                z_publisher_get_matching_status(core::ptr::null(), &mut status),
                Z_ERR_NULL
            );
        }
        #[cfg(feature = "query")]
        {
            // SAFETY: as above.
            let code = unsafe {
                crate::querier::z_querier_get_matching_status(core::ptr::null(), &mut status)
            };
            assert_eq!(code, Z_ERR_NULL);
        }
        assert!(status.matching, "a null loan writes no status");
    }

    /// The ABI sizes a C program stack-allocates through pico's own header,
    /// measured against the vendored headers and pinned here so padding drift
    /// fails the build rather than corrupting the caller's frame.
    ///
    /// The closure and the listener are three words each, 24 B on a 64-bit host.
    #[test]
    fn matching_abi_sizes_match_pico() {
        let three_words = 3 * core::mem::size_of::<*mut c_void>();
        assert_eq!(
            core::mem::size_of::<z_owned_closure_matching_status_t>(),
            three_words
        );
        assert_eq!(
            core::mem::size_of::<z_moved_closure_matching_status_t>(),
            three_words
        );
        assert_eq!(
            core::mem::size_of::<z_owned_matching_listener_t>(),
            three_words
        );
        assert_eq!(
            core::mem::size_of::<z_moved_matching_listener_t>(),
            three_words
        );
        // `z_matching_status_t` is `{ bool }` — 1 B, field at offset 0, and it
        // crosses the boundary BY POINTER so C reads this layout directly.
        assert_eq!(core::mem::size_of::<z_matching_status_t>(), 1);
    }

    /// `z_closure_matching_status_call` reaches the C callback with the status
    /// it was handed, and a null closure is a silent no-op rather than a crash
    /// (pico tolerates an unset closure).
    #[test]
    fn closure_call_reaches_the_callback_and_tolerates_null() {
        use core::sync::atomic::{AtomicI32, Ordering};
        static SEEN: AtomicI32 = AtomicI32::new(-1);
        unsafe extern "C" fn cb(status: *const z_matching_status_t, _ctx: *mut c_void) {
            SEEN.store(i32::from((*status).matching), Ordering::SeqCst);
        }

        let mut closure = z_owned_closure_matching_status_t::null_value();
        unsafe {
            assert_eq!(
                z_closure_matching_status(&mut closure, Some(cb), None, core::ptr::null_mut()),
                Z_OK
            );
            assert!(z_internal_closure_matching_status_check(&closure));

            let status = z_matching_status_t { matching: true };
            z_closure_matching_status_call(z_closure_matching_status_loan(&closure), &status);
            assert_eq!(SEEN.load(Ordering::SeqCst), 1);

            let status = z_matching_status_t { matching: false };
            z_closure_matching_status_call(z_closure_matching_status_loan(&closure), &status);
            assert_eq!(SEEN.load(Ordering::SeqCst), 0);

            // Null closure: no call, no crash.
            z_closure_matching_status_call(core::ptr::null(), &status);
            assert_eq!(SEEN.load(Ordering::SeqCst), 0);
        }
    }

    /// `move` / `loan` are pointer identity and `take` NULLS the source — the
    /// consume-once contract that keeps the C `drop(context)` from running
    /// twice.
    #[test]
    fn closure_move_is_identity_and_take_nulls_the_source() {
        let mut closure = z_owned_closure_matching_status_t::null_value();
        unsafe extern "C" fn cb(_s: *const z_matching_status_t, _c: *mut c_void) {}
        unsafe {
            z_closure_matching_status(
                &mut closure,
                Some(cb),
                None,
                core::ptr::without_provenance_mut::<c_void>(0x1234),
            );
            let p = &mut closure as *mut z_owned_closure_matching_status_t;
            assert_eq!(z_closure_matching_status_move(p) as *mut _, p);
            assert_eq!(z_closure_matching_status_loan(p) as *const _, p as *const _);

            let mut dest = z_owned_closure_matching_status_t::null_value();
            assert_eq!(
                z_closure_matching_status_take(&mut dest, z_closure_matching_status_move(p)),
                Z_OK
            );
            assert!(dest.call.is_some(), "take moves the callback across");
            assert_eq!(
                dest.context,
                core::ptr::without_provenance_mut::<c_void>(0x1234)
            );
            assert!(
                !z_internal_closure_matching_status_check(p),
                "take must NULL the source so drop cannot run twice"
            );
        }
    }

    /// The caller's `drop(context)` runs exactly once on
    /// `z_closure_matching_status_drop`, and a second drop of the same (now
    /// nulled) moved closure does not run it again.
    #[test]
    fn closure_drop_runs_the_caller_deleter_exactly_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn dropper(_ctx: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        unsafe extern "C" fn cb(_s: *const z_matching_status_t, _c: *mut c_void) {}

        let mut closure = z_owned_closure_matching_status_t::null_value();
        unsafe {
            z_closure_matching_status(&mut closure, Some(cb), Some(dropper), core::ptr::null_mut());
            let moved = z_closure_matching_status_move(&mut closure);
            assert_eq!(z_closure_matching_status_drop(moved), Z_OK);
            assert_eq!(DROPS.load(Ordering::SeqCst), 1);
            assert_eq!(z_closure_matching_status_drop(moved), Z_OK);
            assert_eq!(
                DROPS.load(Ordering::SeqCst),
                1,
                "a re-drop of a nulled closure must not re-run the deleter"
            );
        }
    }

    /// A listener's callback calls the C closure with the status, as often as it is called, and
    /// runs its `drop(context)` once, when the engine lets it go. Turned red by a marshal that
    /// calls past the closure's function, or a callback that drops the closure with each call or
    /// never.
    #[test]
    fn a_listeners_callback_calls_the_c_closure_and_drops_it_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static SEEN: AtomicUsize = AtomicUsize::new(0);
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn cb(status: *const z_matching_status_t, ctx: *mut c_void) {
            if (*status).matching && ctx as usize == 0x5a {
                SEEN.fetch_add(1, Ordering::SeqCst);
            }
        }
        unsafe extern "C" fn dropper(ctx: *mut c_void) {
            if ctx as usize == 0x5a {
                DROPS.fetch_add(1, Ordering::SeqCst);
            }
        }

        let sink = matching_sink(z_owned_closure_matching_status_t {
            context: core::ptr::without_provenance_mut::<c_void>(0x5a),
            call: Some(cb),
            drop: Some(dropper),
        });
        wz_session_core::callbacks::MatchingCallback::tell(&sink, true);
        wz_session_core::callbacks::MatchingCallback::tell(&sink, true);
        assert_eq!(SEEN.load(Ordering::SeqCst), 2);
        assert_eq!(DROPS.load(Ordering::SeqCst), 0);
        drop(sink);
        assert_eq!(DROPS.load(Ordering::SeqCst), 1, "the C drop ran once");
    }

    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    static LISTENER_DROPS: core::sync::atomic::AtomicUsize =
        core::sync::atomic::AtomicUsize::new(0);

    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    unsafe extern "C" fn count_listener_drop(_context: *mut c_void) {
        LISTENER_DROPS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// A matching closure that calls nothing and counts its drop.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    fn counted_closure() -> z_owned_closure_matching_status_t {
        z_owned_closure_matching_status_t {
            context: core::ptr::null_mut(),
            call: None,
            drop: Some(count_listener_drop),
        }
    }

    /// A listener's block holds an entity's handle: its session's engine, held weakly, and its row;
    /// its undeclaration lets the closure go once, leaving the block null.
    /// A background listener holds no block, and goes with its publisher, as does a listener whose
    /// block is kept: that block's undeclaration after answers `Z_OK`, pico's answer for a
    /// listener, where the engine found nothing. The CONTROL is the session's count of its engine
    /// before the declarations. Turned red by a handle that counts the engine, an
    /// undeclaration that leaves the closure held, a publisher whose undeclaration leaves a
    /// listener standing, or a listener's row that answers what the engine found
    /// (`crate::entity_handle::undeclare_code` reading no listener's tag).
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_listeners_handle_holds_its_engine_and_its_filter_retires_the_rest() {
        use crate::abi::z_loaned_keyexpr_t;
        use crate::pubsub::{
            z_declare_publisher, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
            z_undeclare_publisher,
        };
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move, EngineHold,
        };
        use core::sync::atomic::Ordering;

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let loaned = unsafe { z_session_loan(&session) };
        // SAFETY: as above.
        let handle = unsafe { session_handle(loaned) }.expect("an open session has its handle");
        let engine = engine_held(handle).clone();
        let before = EngineHold::holders(&engine);
        let key = "demo/matching/handle";
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        let drops = LISTENER_DROPS.load(Ordering::SeqCst);
        // SAFETY: every pointer is to a live value of this frame; null options are pico's
        // defaults; each entity is let go of once, through its moved owned value.
        unsafe {
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(loaned, &mut publisher, &caller, core::ptr::null()),
                Z_OK
            );
            let with_publisher = EngineHold::holders(&engine);
            let mut closure = counted_closure();
            let mut listener = z_owned_matching_listener_t::null_value();
            assert_eq!(
                z_publisher_declare_matching_listener(
                    z_publisher_loan(&publisher),
                    &mut listener,
                    z_closure_matching_status_move(&mut closure),
                ),
                Z_OK
            );
            assert!(
                !listener.handle.is_null(),
                "the block leads with its engine"
            );
            assert_eq!(
                EngineHold::holders(&engine),
                with_publisher,
                "the block holds no count of the engine"
            );
            assert_eq!(
                z_undeclare_matching_listener(z_matching_listener_move(&mut listener)),
                Z_OK
            );
            assert_eq!(
                LISTENER_DROPS.load(Ordering::SeqCst),
                drops + 1,
                "its closure was let go of once by the time it returned"
            );
            assert_eq!(EngineHold::holders(&engine), with_publisher);
            assert!(listener.handle.is_null(), "the block is null");

            let mut closure = counted_closure();
            assert_eq!(
                z_publisher_declare_background_matching_listener(
                    z_publisher_loan(&publisher),
                    z_closure_matching_status_move(&mut closure),
                ),
                Z_OK
            );
            assert_eq!(
                EngineHold::holders(&engine),
                with_publisher,
                "a background listener holds no count"
            );
            assert_eq!(LISTENER_DROPS.load(Ordering::SeqCst), drops + 1);
            let mut closure = counted_closure();
            let mut kept = z_owned_matching_listener_t::null_value();
            assert_eq!(
                z_publisher_declare_matching_listener(
                    z_publisher_loan(&publisher),
                    &mut kept,
                    z_closure_matching_status_move(&mut closure),
                ),
                Z_OK
            );
            assert_eq!(
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
                Z_OK
            );
            assert_eq!(
                LISTENER_DROPS.load(Ordering::SeqCst),
                drops + 3,
                "the publisher's filter retired its listeners, the background one and the kept one"
            );
            assert_eq!(
                EngineHold::holders(&engine),
                before,
                "the kept listener's block holds no count"
            );
            assert_eq!(
                z_undeclare_matching_listener(z_matching_listener_move(&mut kept)),
                Z_OK,
                "a listener its filter retired is undeclared with pico's answer, not the engine's"
            );
            assert_eq!(LISTENER_DROPS.load(Ordering::SeqCst), drops + 3);
            assert!(kept.handle.is_null(), "the block is null");
        }
        assert_eq!(EngineHold::holders(&engine), before);
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}
