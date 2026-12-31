// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `z_cancellation_token_*` — pico's cancellation token, which both of its header arms declare.
//!
//! It lived in `crate::sync` until that module became what it documents, the multi-threaded
//! arm's host surface (mutex, condvar, task), which a build without `multi-thread` does not
//! have. The token does not depend on the arm.

use core::ffi::c_void;
#[cfg(any(feature = "object-pool", feature = "replay-cache"))]
use core::ptr::NonNull;

use wz_capi_port::lodge::Strong;
#[cfg(feature = "object-pool")]
use wz_capi_port::lodge::{Lent, Lodging};

use crate::result::{ZResult, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};

/// The shared state behind a `z_owned_cancellation_token_t`.
///
/// Shared by counts ([`Strong`]), which is what makes upstream's semantics
/// reproducible: pico's token is a REFCOUNTED value (`_Z_OWNED_TYPE_RC`), so a
/// clone and its original name the SAME cancellation state and cancelling
/// either cancels both. A plain copy of a bool would give each holder its own
/// flag and `z_cancellation_token_clone` would silently stop working.
///
/// R311y575 — the token also carries the ON-CANCEL HANDLER storage, which is
/// what makes it a cancellation plane rather than a flag two API calls agree
/// about. Upstream's token is exactly this pair: a sync group plus an intmap of
/// `_z_cancellation_token_on_cancel_handler_t`
/// (`vendor/zenoh-pico/src/session/cancellation.c:49-66`), and a get registers
/// one so that cancelling the token unregisters the get's pending query
/// (`src/session/query.c:306-334`).
///
/// R2949 — the model now lives in the C ABI's engine port (`wz_capi_port::cancellation`),
/// shared with the zenoh-c ABI and with every engine that issues a get, and it gained what this crate's copy lacked: `cancel` WAITS for every registered get's
/// callbacks to be dropped, which pico's `_z_cancellation_token_cancel` does
/// (`_z_sync_group_wait` after running the handlers). A get's registration is its fan, which
/// lies in the get's place and is linked into the token's list there, and a registration is
/// still refused once a cancel has started. The token a program creates is shared by its handles,
/// in a place of the process's table of tokens in a kernel's build, so the plane asks no heap
/// there; a token with no place left is refused as pico refuses one its heap cannot hold.
pub(crate) use wz_capi_port::cancellation::CancellationToken;

/// Consume a MOVED cancellation token, yielding the state it named.
///
/// Upstream's option structs declare this field as `z_moved_cancellation_token_t
/// *`, and both `z_get` and `z_liveliness_get` drop it unconditionally once the
/// call is made (`src/api/api.c:1783`, `src/api/liveliness.c:146`). So the field
/// is an ownership transfer, not a borrow: a caller that hands over a token must
/// not be left holding a live handle, and a callee that merely READ the pointer
/// would leak one per get. This takes the handle and nulls the caller's owned
/// struct, exactly as [`z_cancellation_token_drop`] does, and returns the count
/// so the caller keeps the state alive for as long as the get needs it.
///
/// # Safety
/// `moved` must be null or a valid moved token this crate produced.
#[cfg(feature = "query")]
pub(crate) unsafe fn take_moved_cancellation_token(
    moved: *mut z_moved_cancellation_token_t,
) -> Option<Strong<CancellationToken>> {
    if moved.is_null() {
        return None;
    }
    let handle = (*moved)._this.handle;
    (*moved)._this = z_owned_cancellation_token_t::null_value();
    if handle.is_null() {
        return None;
    }
    // SAFETY: the caller's: a live handle is a count `Strong::into_raw` gave up, taken once here.
    Some(unsafe { Strong::from_raw(handle) })
}

/// pico `z_owned_cancellation_token_t` — `{ _z_cancellation_token_rc_t _rc }`,
/// 16 B MEASURED on a 64-bit host: the rc's value pointer and its count pointer, two
/// words on any host. Slot 0 carries a count of this crate's token; slot 1 is the
/// refcount word upstream keeps there and wz leaves zero.
#[repr(C)]
pub struct z_owned_cancellation_token_t {
    handle: *mut c_void,
    _cnt: *mut c_void,
}

/// Loaned cancellation token — same footprint.
#[repr(C)]
pub struct z_loaned_cancellation_token_t {
    handle: *mut c_void,
    _cnt: *mut c_void,
}

/// Moved cancellation token.
#[repr(C)]
pub struct z_moved_cancellation_token_t {
    _this: z_owned_cancellation_token_t,
}

const _: () = {
    assert!(
        core::mem::size_of::<z_owned_cancellation_token_t>()
            == 2 * core::mem::size_of::<*mut c_void>()
    );
};

impl z_owned_cancellation_token_t {
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _cnt: core::ptr::null_mut(),
        }
    }
}

/// The count a token handle holds, or `None` on a null / spent one.
///
/// # Safety
/// `ptr` must be null or a token this crate produced.
unsafe fn token_raw(ptr: *const z_loaned_cancellation_token_t) -> Option<*mut c_void> {
    if ptr.is_null() || (*ptr).handle.is_null() {
        return None;
    }
    Some((*ptr).handle)
}

/// The token behind a token handle, or `None` on a null / spent one.
///
/// # Safety
/// `ptr` must be null or a token this crate produced, held for `'a`.
unsafe fn token_ref<'a>(
    ptr: *const z_loaned_cancellation_token_t,
) -> Option<&'a CancellationToken> {
    let raw = token_raw(ptr)?;
    // SAFETY: the caller's: the handle holds a count of the token.
    Some(unsafe { Strong::<CancellationToken>::value_of(raw) })
}

/// A fresh, uncancelled token in a slot of the process pools' pool of tokens, which its last
/// count gives back there: the pool other owned objects of the program lie in, so a build without
/// a heap makes none for it, and the tokens a program may hold are what its pools state
/// (`crate::process_pool`). `None` when the pool has no free slot, counted as its refusal.
#[cfg(feature = "object-pool")]
fn new_token() -> Option<Strong<CancellationToken>> {
    #[cfg(test)]
    if !pool_hold::is_held_here() {
        std::eprintln!(
            "a token made without `pool_of_tokens_held` is refused in this crate's tests"
        );
        return None;
    }
    let place = crate::process_pool::take::<Lodging<CancellationToken>>(
        crate::object_slot::Kind::CancellationToken,
    )?;
    // SAFETY: a slot of the pool of tokens, laid for a token's lodging (its slot holds
    // `size_of` of it, on the slots' alignment, which the build checks is enough), holding none
    // and handed to nothing else; `give_back_token` gives it back once, with or without a token
    // in it.
    let lent = unsafe { Lent::new(place.cast(), give_back_token, place.as_ptr().cast()) };
    let make = |at: NonNull<CancellationToken>| {
        // SAFETY: the place is the lodging's, valid for one token, holding none, never moved.
        unsafe { CancellationToken::init_in(at) }
    };
    // SAFETY: `make` makes the whole token in the place it is handed.
    Some(unsafe { Strong::lodge_at(lent, make) })
}

/// Give a token's slot back to the process pools.
///
/// # Safety
/// `context` is a slot of the pool of tokens [`new_token`] took, given back once.
#[cfg(feature = "object-pool")]
unsafe fn give_back_token(context: *mut c_void) {
    if let Some(place) = NonNull::new(context.cast::<u8>()) {
        crate::process_pool::give_back(place);
    }
}

/// A fresh, uncancelled token where the port places one (`CancellationToken::new`): a box of its
/// own on a host, a place of the process's table of tokens in a kernel's build. `None` when there
/// is no room for it.
#[cfg(not(feature = "object-pool"))]
fn new_token() -> Option<Strong<CancellationToken>> {
    CancellationToken::new().ok()
}

/// The token of a library object that asks gets of its own, which it ends together: in a box of its own
/// whatever the build, so it takes none of the tokens a program states for itself.
#[cfg(feature = "replay-cache")]
pub(crate) struct OwnToken(Strong<CancellationToken>);

#[cfg(feature = "replay-cache")]
impl OwnToken {
    /// One no get is asked under yet, or `None` where the heap has no room for it.
    pub(crate) fn new() -> Option<Self> {
        let make = |at: NonNull<CancellationToken>| {
            // SAFETY: the place is the box's, valid for one token, holding none, never moved.
            unsafe { CancellationToken::init_in(at) }
        };
        // SAFETY: `make` makes the whole token in the place it is handed.
        unsafe { Strong::try_boxed_in(make) }.ok().map(Self)
    }

    /// `ask`, handed a moved token for the get it asks, which takes it.
    pub(crate) fn with<R>(&self, ask: impl FnOnce(*mut z_moved_cancellation_token_t) -> R) -> R {
        let mut handle = z_owned_cancellation_token_t {
            handle: Strong::into_raw(self.0.clone()),
            _cnt: core::ptr::null_mut(),
        };
        ask(core::ptr::from_mut(&mut handle).cast())
    }

    /// End every get asked under the token, and refuse each asked after. Waits for no callback of
    /// theirs: one that runs ends its get as it returns.
    pub(crate) fn cancel(&self) {
        self.0.cancel_without_waiting();
    }
}

/// Build a fresh, uncancelled token (pico `z_cancellation_token_new`): in the process pools in
/// a build with `object-pool` (zenoh-pico allocates each on its heap), `Z_ERR_SYSTEM_OUT_OF_MEMORY`
/// with the handle left null when the pool has no free slot.
///
/// # Safety
/// `token` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_new(
    token: *mut z_owned_cancellation_token_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        if token.is_null() {
            return Z_ERR_NULL;
        }
        match new_token() {
            Some(shared) => {
                *token = z_owned_cancellation_token_t {
                    handle: Strong::into_raw(shared),
                    _cnt: core::ptr::null_mut(),
                };
                Z_OK
            }
            None => {
                *token = z_owned_cancellation_token_t::null_value();
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            }
        }
    })
}

/// Cancel a token (pico `z_cancellation_token_cancel`).
///
/// Visible through every CLONE, which is the whole point of the type — see
/// [`CancellationToken`].
///
/// R311y575 — this also RUNS the registered on-cancel handlers, which is what
/// makes a cancelled token stop the gets it was handed to. The handlers are run
/// AFTER the lock is released (upstream does the same: `_z_cancellation_token_
/// call_handlers` swaps the storage out under the mutex and only then calls
/// them, `src/session/cancellation.c:128-144`) because a handler unregisters a
/// pending query, whose sink drop runs the C `drop(context)`, and a C callback
/// is explicitly allowed to re-enter the session.
///
/// R2949 — and it then WAITS until every get registered on the token has
/// dropped its callbacks, as pico's `_z_cancellation_token_cancel` does
/// (`_z_sync_group_wait` after the handler run). Before R2949 it returned as
/// soon as the handlers had run, so a reply callback already executing on a
/// drive task could still be running when `cancel` returned.
///
/// Called from inside a callback of the library, of this get, of another or of anything else, on
/// any session, it answers `Z_OK` without that wait: the gets are ended and hand out nothing more,
/// and a get whose callback runs lets go of its closure once, after that callback returns.
///
/// # Safety
/// `token` must be null or a live loaned token.
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_cancel(
    token: *mut z_loaned_cancellation_token_t,
) -> ZResult {
    crate::ffi::guarded(|| match token_ref(token as *const _) {
        Some(shared) => {
            // SAFETY: every session of this library is an `Engine`.
            shared.cancel_unless_inside(|| unsafe { crate::session::Engine::is_in_any_call() });
            Z_OK
        }
        None => crate::abi::vacant_code(token.cast_const(), crate::result::Z_EINVAL),
    })
}

/// Whether a token has been cancelled (pico
/// `z_cancellation_token_is_cancelled`).
///
/// # Safety
/// `token` must be null or a live loaned token.
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_is_cancelled(
    token: *const z_loaned_cancellation_token_t,
) -> bool {
    crate::ffi::guard_val(|| match token_ref(token) {
        Some(shared) => shared.is_cancelled(),
        None => false,
    })
}

/// Clone a token so both handles name the SAME cancellation state (pico
/// `z_cancellation_token_clone`). A loan of no token is refused with `Z_EINVAL`, as
/// [`z_cancellation_token_cancel`] refuses it, and a null pointer with `Z_ERR_NULL`.
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a live loaned token.
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_clone(
    dst: *mut z_owned_cancellation_token_t,
    src: *const z_loaned_cancellation_token_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        *dst = z_owned_cancellation_token_t::null_value();
        match token_raw(src) {
            Some(raw) => {
                // SAFETY: the handle's count, read and left held: `src` still owns it.
                let held = core::mem::ManuallyDrop::new(unsafe {
                    Strong::<CancellationToken>::from_raw(raw)
                });
                *dst = z_owned_cancellation_token_t {
                    handle: Strong::into_raw((*held).clone()),
                    _cnt: core::ptr::null_mut(),
                };
                Z_OK
            }
            None => crate::abi::vacant_code(src, crate::result::Z_EINVAL),
        }
    })
}

/// Let go of one token handle's count.
///
/// # Safety
/// `handle` is a live count `Strong::into_raw` gave up, given up by its owner.
pub(crate) unsafe fn release_token(handle: *mut c_void) {
    // SAFETY: the caller's: a live handle is a count, let go of once here.
    drop(unsafe { Strong::<CancellationToken>::from_raw(handle) });
}

crate::abi::impl_type_facts!(
    z_owned_cancellation_token_t,
    Some(release_token as unsafe fn(*mut c_void))
);

/// Release a token handle (pico `z_cancellation_token_drop`).
///
/// Lets go of THIS handle's count; the state survives while any clone holds one.
///
/// # Safety
/// `token` must be null or a valid moved token this crate produced.
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_drop(token: *mut z_moved_cancellation_token_t) {
    crate::abi::owned_row!(drop z_owned_cancellation_token_t, z_cancellation_token_drop);
    crate::abi::obj_drop(token.cast(), <z_owned_cancellation_token_t>::facts());
}

/// Borrow a token (pico `z_cancellation_token_loan`) — offset-0 identity.
///
/// # Safety
/// `token` must be null or a valid owned token.
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_loan(
    token: *const z_owned_cancellation_token_t,
) -> *const z_loaned_cancellation_token_t {
    token as *const z_loaned_cancellation_token_t
}

/// Mutably borrow a token (pico `z_cancellation_token_loan_mut`).
///
/// # Safety
/// As [`z_cancellation_token_loan`].
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_loan_mut(
    token: *mut z_owned_cancellation_token_t,
) -> *mut z_loaned_cancellation_token_t {
    token as *mut z_loaned_cancellation_token_t
}

/// Move-cast a token (pico `z_cancellation_token_move`).
///
/// # Safety
/// As [`z_cancellation_token_loan`].
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_move(
    token: *mut z_owned_cancellation_token_t,
) -> *mut z_moved_cancellation_token_t {
    token as *mut z_moved_cancellation_token_t
}

/// Take a token out of a moved wrapper (pico `z_cancellation_token_take`).
///
/// # Safety
/// Both pointers must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_take(
    dst: *mut z_owned_cancellation_token_t,
    src: *mut z_moved_cancellation_token_t,
) {
    crate::abi::owned_row!(take z_owned_cancellation_token_t, z_cancellation_token_take);
    crate::abi::obj_move(
        dst.cast(),
        src.cast(),
        <z_owned_cancellation_token_t>::facts(),
    );
}

/// Take the token a loan names into `dst`, leaving the loaned block null (pico
/// `z_cancellation_token_take_from_loaned`, which zenoh-pico declares and documents and defines in no
/// build).
///
/// # Safety
/// Each pointer is null or names a token's block, `dst`'s written whatever it held.
#[no_mangle]
pub unsafe extern "C" fn z_cancellation_token_take_from_loaned(
    dst: *mut z_owned_cancellation_token_t,
    src: *mut z_loaned_cancellation_token_t,
) -> ZResult {
    let size = usize::from(<z_owned_cancellation_token_t>::facts().size);
    // SAFETY: the caller's: the loaned form is the owned one's block.
    unsafe { crate::abi::take_loaned(dst.cast(), src.cast(), size) }
}

/// Zero an owned token (pico `z_internal_cancellation_token_null`).
///
/// # Safety
/// `token` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_cancellation_token_null(
    token: *mut z_owned_cancellation_token_t,
) {
    crate::abi::owned_row!(null z_owned_cancellation_token_t, z_internal_cancellation_token_null);
    crate::abi::obj_null(token.cast(), <z_owned_cancellation_token_t>::facts());
}

/// `true` iff the owned token holds a live state (pico
/// `z_internal_cancellation_token_check`).
///
/// # Safety
/// `token` must be null or a valid owned token.
#[no_mangle]
pub unsafe extern "C" fn z_internal_cancellation_token_check(
    token: *const z_owned_cancellation_token_t,
) -> bool {
    crate::abi::owned_row!(check z_owned_cancellation_token_t, z_internal_cancellation_token_check);
    crate::abi::obj_check(token.cast())
}

#[cfg(all(test, feature = "object-pool"))]
pub(crate) use pool_hold::pool_of_tokens_held;

/// The pool of tokens, held by one test at a time: the pool is the process's and libtest runs the
/// tests on threads of one process, so a test that fills it would refuse another's token, and one
/// that counts it would count another's. A thread that makes a token outside the hold is refused
/// it ([`new_token`]), so a test that does not take the hold fails by itself, whatever runs beside
/// it.
#[cfg(all(test, feature = "object-pool"))]
mod pool_hold {
    use core::cell::Cell;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    std::thread_local! {
        /// Whether this thread makes its tokens inside a hold.
        static HELD_HERE: Cell<bool> = const { Cell::new(false) };
    }

    /// The hold of the test that took it, on the thread that took it.
    pub(crate) struct PoolHeld(#[allow(dead_code)] MutexGuard<'static, ()>);

    /// Hold the pool until the value is dropped, waiting for the test that holds it.
    pub(crate) fn pool_of_tokens_held() -> PoolHeld {
        static HELD: Mutex<()> = Mutex::new(());
        let held = PoolHeld(HELD.lock().unwrap_or_else(PoisonError::into_inner));
        held.on_a_thread_of_the_test()();
        held
    }

    impl PoolHeld {
        /// What a thread the test starts calls first to make tokens inside the same hold. The test
        /// keeps the hold for as long as that thread is to be waited for.
        pub(crate) fn on_a_thread_of_the_test(&self) -> impl FnOnce() + Send + 'static {
            || HELD_HERE.set(true)
        }
    }

    impl Drop for PoolHeld {
        fn drop(&mut self) {
            HELD_HERE.set(false);
        }
    }

    pub(super) fn is_held_here() -> bool {
        HELD_HERE.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token and its clone are counts of one state: cancelling through the clone is seen through
    /// the original, and the clone asks the heap for nothing; a full heap refuses a new token with
    /// `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, its handle left null, where it would end the program.
    ///
    /// # Control
    ///
    /// The first token is made with room on the heap. A clone that boxes its count reds the clone
    /// under the refusing heap; a `new` that does not answer a refused box ends the test binary.
    #[test]
    fn a_token_and_its_clone_share_one_state_and_a_full_heap_refuses_a_new_one() {
        #[cfg(feature = "object-pool")]
        let _held = pool_of_tokens_held();
        let mut token = z_owned_cancellation_token_t::null_value();
        // SAFETY: a local handle.
        let made = unsafe { z_cancellation_token_new(&mut token) };
        assert_eq!(made, Z_OK, "CONTROL: a token is made with room on the heap");
        let mut copy = z_owned_cancellation_token_t::null_value();
        // SAFETY: a live token and a local handle.
        let cloned = crate::test_heap::refused(|| unsafe {
            z_cancellation_token_clone(&mut copy, z_cancellation_token_loan(&token))
        });
        assert_eq!(cloned, Z_OK, "a clone asks the heap for nothing");
        let none = z_owned_cancellation_token_t::null_value();
        let mut nothing = z_owned_cancellation_token_t::null_value();
        // SAFETY: a null token of this frame, and a null pointer, which the door refuses.
        let refused = unsafe {
            [
                z_cancellation_token_clone(&mut nothing, z_cancellation_token_loan(&none)),
                z_cancellation_token_clone(&mut nothing, core::ptr::null()),
            ]
        };
        assert_eq!(refused, [crate::result::Z_EINVAL, Z_ERR_NULL]);
        assert!(nothing.handle.is_null(), "a refused clone holds no token");
        // SAFETY: the clone is live.
        let cancelled =
            unsafe { z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut copy)) };
        assert_eq!(cancelled, Z_OK);
        // SAFETY: the original is live.
        let seen = unsafe { z_cancellation_token_is_cancelled(z_cancellation_token_loan(&token)) };
        assert!(seen, "the clone and the original are one state");

        // A pooled token asks the heap for nothing (`a_pooled_token_asks_the_heap_for_nothing`).
        #[cfg(not(feature = "object-pool"))]
        {
            let mut spare = z_owned_cancellation_token_t::null_value();
            // SAFETY: a local handle.
            let refused =
                crate::test_heap::refused(|| unsafe { z_cancellation_token_new(&mut spare) });
            assert_eq!(refused, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert!(
                spare.handle.is_null(),
                "a refused token leaves its handle null"
            );
        }

        // SAFETY: both handles are live, each let go of once.
        unsafe {
            z_cancellation_token_drop(z_cancellation_token_move(&mut copy));
            z_cancellation_token_drop(z_cancellation_token_move(&mut token));
        }
        assert!(token.handle.is_null() && copy.handle.is_null());
    }

    /// The clear pico's header reaches with what slot 0 of a token holds lets go of that handle's
    /// count and of no other, and a null is nothing to clear. Turned red by a clear that reads the
    /// handle as a place holding a count.
    #[test]
    fn the_headers_clear_lets_go_of_the_one_count_it_is_handed() {
        #[cfg(feature = "object-pool")]
        let _held = pool_of_tokens_held();
        let mut token = z_owned_cancellation_token_t::null_value();
        let mut copy = z_owned_cancellation_token_t::null_value();
        // SAFETY: every handle is this frame's, each live one let go of once.
        unsafe {
            assert_eq!(z_cancellation_token_new(&mut token), Z_OK);
            assert_eq!(
                z_cancellation_token_clone(&mut copy, z_cancellation_token_loan(&token)),
                Z_OK
            );
            let counted =
                core::mem::ManuallyDrop::new(Strong::<CancellationToken>::from_raw(token.handle));
            assert_eq!(Strong::strong_count(&counted), 2, "CONTROL");
            crate::header_internals::_z_cancellation_token_clear(copy.handle);
            assert_eq!(Strong::strong_count(&counted), 1);
            crate::header_internals::_z_cancellation_token_clear(core::ptr::null_mut());
            z_cancellation_token_drop(z_cancellation_token_move(&mut token));
        }
    }

    /// A token taken from its loan is the new owner's, a cancel through it seen by the clone made
    /// before, and the loaned block is null, so its own drop lets nothing go; a null source is
    /// refused with `dst` null. Turned red by a take that keeps the source's handle
    /// (`crate::abi::take_loaned`), which the two drops then let go of twice.
    #[test]
    fn a_token_taken_from_its_loan_moves_its_count() {
        #[cfg(feature = "object-pool")]
        let _held = pool_of_tokens_held();
        let mut token = z_owned_cancellation_token_t::null_value();
        let mut copy = z_owned_cancellation_token_t::null_value();
        let mut taken = z_owned_cancellation_token_t::null_value();
        // SAFETY: every handle is this frame's, each live one let go of once.
        unsafe {
            assert_eq!(z_cancellation_token_new(&mut token), Z_OK);
            assert_eq!(
                z_cancellation_token_clone(&mut copy, z_cancellation_token_loan(&token)),
                Z_OK
            );
            let code = z_cancellation_token_take_from_loaned(
                &mut taken,
                z_cancellation_token_loan_mut(&mut token),
            );
            assert_eq!(code, Z_OK);
            assert!(!z_internal_cancellation_token_check(&token));
            assert_eq!(
                z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut taken)),
                Z_OK
            );
            assert!(z_cancellation_token_is_cancelled(
                z_cancellation_token_loan(&copy)
            ));
            z_cancellation_token_drop(z_cancellation_token_move(&mut token));
            z_cancellation_token_drop(z_cancellation_token_move(&mut taken));
            assert_eq!(
                z_cancellation_token_take_from_loaned(&mut taken, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert!(!z_internal_cancellation_token_check(&taken));
            z_cancellation_token_drop(z_cancellation_token_move(&mut copy));
        }
    }

    /// A token is refused before the hold of its pool and after it, and made inside it. Turned red by
    /// a `new_token` that asks nothing of the hold, or a hold that outlives its drop.
    #[cfg(feature = "object-pool")]
    #[test]
    fn a_token_is_made_inside_the_hold_of_its_pool_alone() {
        fn made() -> ZResult {
            let mut token = z_owned_cancellation_token_t::null_value();
            // SAFETY: a local handle, let go of once where it was made.
            unsafe {
                let made = z_cancellation_token_new(&mut token);
                z_cancellation_token_drop(z_cancellation_token_move(&mut token));
                made
            }
        }
        assert_eq!(made(), Z_ERR_SYSTEM_OUT_OF_MEMORY, "no hold yet");
        let held = pool_of_tokens_held();
        assert_eq!(made(), Z_OK, "inside the hold");
        drop(held);
        assert_eq!(made(), Z_ERR_SYSTEM_OUT_OF_MEMORY, "the hold is over");
    }

    /// A token made with the heap refusing every allocation is made, cloned, cancelled and let go
    /// of in a slot of the pool of tokens, which its last count gives back. CONTROL: a token made
    /// first with the heap free, so the pools are reserved before the heap is refused. Turned red
    /// by a token boxed on the heap (`new_token`), or a slot its drop keeps (`give_back_token`).
    #[cfg(all(
        feature = "object-pool",
        any(feature = "query", feature = "liveliness-get")
    ))]
    #[test]
    fn a_pooled_token_asks_the_heap_for_nothing() {
        let _held = pool_of_tokens_held();
        let mut first = z_owned_cancellation_token_t::null_value();
        // SAFETY: a local handle.
        let made = unsafe { z_cancellation_token_new(&mut first) };
        assert_eq!(made, Z_OK, "CONTROL: a token with the heap free");
        let before = crate::process_pool::token_report().in_use;
        assert!(before >= 1, "CONTROL: the first token lies in the pool");
        let mut token = z_owned_cancellation_token_t::null_value();
        let mut copy = z_owned_cancellation_token_t::null_value();
        let (made, cloned, cancelled, seen) = crate::test_heap::refused(|| {
            // SAFETY: local handles, the clone of a live token, each let go of below.
            unsafe {
                let made = z_cancellation_token_new(&mut token);
                let cloned =
                    z_cancellation_token_clone(&mut copy, z_cancellation_token_loan(&token));
                let cancelled =
                    z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut copy));
                let seen = z_cancellation_token_is_cancelled(z_cancellation_token_loan(&token));
                (made, cloned, cancelled, seen)
            }
        });
        assert_eq!((made, cloned, cancelled, seen), (Z_OK, Z_OK, Z_OK, true));
        assert_eq!(
            crate::process_pool::token_report().in_use,
            before + 1,
            "one slot for the token and its clone"
        );
        crate::test_heap::refused(|| {
            // SAFETY: both handles are live, each let go of once.
            unsafe {
                z_cancellation_token_drop(z_cancellation_token_move(&mut copy));
                z_cancellation_token_drop(z_cancellation_token_move(&mut token));
            }
        });
        assert_eq!(
            crate::process_pool::token_report().in_use,
            before,
            "the last count gives the slot back"
        );
        // SAFETY: a live handle, let go of once.
        unsafe { z_cancellation_token_drop(z_cancellation_token_move(&mut first)) };
    }

    /// The pool of tokens holds as many as its slots and refuses the next with
    /// `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, the handle left null and the refusal counted; a token let go
    /// of makes room for the next. Turned red by a refusal answered as another code or leaving a
    /// handle (`z_cancellation_token_new`), or a slot not given back (`give_back_token`).
    #[cfg(all(
        feature = "object-pool",
        any(feature = "query", feature = "liveliness-get")
    ))]
    #[test]
    fn a_full_pool_of_tokens_refuses_the_next_with_out_of_memory() {
        let _held = pool_of_tokens_held();
        let mut first = z_owned_cancellation_token_t::null_value();
        // SAFETY: a local handle.
        assert_eq!(
            unsafe { z_cancellation_token_new(&mut first) },
            Z_OK,
            "CONTROL: the pools are reserved and hold a token"
        );
        let report = crate::process_pool::token_report();
        assert!(report.slots >= report.in_use && report.in_use >= 1);
        let mut held = std::vec::Vec::new();
        for _ in report.in_use..report.slots {
            let mut token = z_owned_cancellation_token_t::null_value();
            // SAFETY: a local handle.
            assert_eq!(unsafe { z_cancellation_token_new(&mut token) }, Z_OK);
            held.push(token);
        }
        let full = crate::process_pool::token_report();
        assert_eq!(full.in_use, full.slots, "every slot holds a token");
        let mut past = z_owned_cancellation_token_t::null_value();
        // SAFETY: a local handle.
        let refused = unsafe { z_cancellation_token_new(&mut past) };
        assert_eq!(refused, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(
            past.handle.is_null(),
            "a refused token leaves its handle null"
        );
        assert_eq!(
            crate::process_pool::token_report().refused,
            full.refused + 1,
            "counted as the pool's refusal"
        );
        // SAFETY: a live handle, let go of once.
        unsafe { z_cancellation_token_drop(z_cancellation_token_move(&mut first)) };
        let mut again = z_owned_cancellation_token_t::null_value();
        // SAFETY: a local handle.
        assert_eq!(
            unsafe { z_cancellation_token_new(&mut again) },
            Z_OK,
            "a slot let go of is taken again"
        );
        held.push(again);
        for mut token in held {
            // SAFETY: each handle is live, let go of once.
            unsafe { z_cancellation_token_drop(z_cancellation_token_move(&mut token)) };
        }
        assert_eq!(
            crate::process_pool::token_report().in_use,
            report.in_use - 1,
            "every token made here went back"
        );
    }
}
