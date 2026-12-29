// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The hello and the hello closure a C program owns: their types, and the doors that null, check,
//! loan, move, take, copy and drop each.
//!
//! Every build has them. zenoh-pico declares and defines both families outside its
//! `Z_FEATURE_SCOUTING` (`include/zenoh-pico/api/primitives.h` @ `_Z_OWNED_FUNCTIONS_DEF(hello)`,
//! `src/api/api.c` @ `void z_closure_hello_call(`), so a program that names one links against a
//! library that does not scout, and the header this library has, which is zenoh-pico's, says so.
//! What a hello holds, how it is read and what makes one are the scout's
#![cfg_attr(
    any(feature = "scout", feature = "scout-mcu"),
    doc = "([`crate::scout`])."
)]
#![cfg_attr(
    not(any(feature = "scout", feature = "scout-mcu")),
    doc = "(`crate::scout`, a module of the builds with `scout` or `scout-mcu`)."
)]

use core::ffi::c_void;

use crate::pubsub::z_closure_drop_callback_t;
use crate::result::ZResult;
#[cfg(any(feature = "scout", feature = "scout-mcu"))]
use crate::scout::keep_hello;

// ---------------------------------------------------------------------------
// z_owned_hello_t
// ---------------------------------------------------------------------------

/// Owned hello (pico `z_owned_hello_t`, 56 B measured).
#[repr(C)]
pub struct z_owned_hello_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 6],
}

/// Loaned hello — identical layout, slot 0 is the same handle.
#[repr(C)]
pub struct z_loaned_hello_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 6],
}

/// Moved hello (pico `z_moved_hello_t`).
#[repr(C)]
pub struct z_moved_hello_t {
    pub(crate) _this: z_owned_hello_t,
}

#[cfg(test)]
impl z_owned_hello_t {
    pub(crate) fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 6],
        }
    }
}

/// What lets go of a hello a program kept: the scout's.
#[cfg(any(feature = "scout", feature = "scout-mcu"))]
const LET_GO: Option<unsafe fn(*mut c_void)> = Some(crate::scout::drop_kept);
/// Nothing, in a build that does not scout: no hello is ever made there.
#[cfg(not(any(feature = "scout", feature = "scout-mcu")))]
const LET_GO: Option<unsafe fn(*mut c_void)> = None;

crate::abi::impl_type_facts!(z_owned_hello_t, LET_GO);

/// The copy of the loaned hello at `src` into the owned one at `dst`: the one body every door
/// that keeps a loaned element goes through (`crate::abi::element_copy_into`), over the hello's
/// facts and the scout's `keep_hello`.
///
/// # Safety
/// `dst` is null or writable storage; `src` is null or a live loaned hello.
#[cfg(any(feature = "scout", feature = "scout-mcu"))]
#[inline]
unsafe fn copy_hello(dst: *mut z_owned_hello_t, src: *const z_loaned_hello_t) -> ZResult {
    crate::abi::element_copy_into(
        dst.cast(),
        src.cast(),
        <z_owned_hello_t>::facts(),
        keep_hello,
    )
}

/// The copy of a loaned hello in a build that does not scout: `dst` nulled and no copy
/// (`crate::abi::element_copy_none`), an empty hello copied as `keep_hello` copies one, since
/// nothing there makes another.
///
/// # Safety
/// `dst` is null or writable storage.
#[cfg(not(any(feature = "scout", feature = "scout-mcu")))]
#[inline]
unsafe fn copy_hello(dst: *mut z_owned_hello_t, src: *const z_loaned_hello_t) -> ZResult {
    crate::abi::element_copy_none(
        dst.cast(),
        src.cast(),
        <z_owned_hello_t>::facts(),
        crate::result::Z_OK,
    )
}

/// Null an owned hello (pico `z_internal_hello_null`).
///
/// # Safety
/// `hello` must point to writable storage.
#[no_mangle]
pub unsafe extern "C" fn z_internal_hello_null(hello: *mut z_owned_hello_t) {
    crate::abi::owned_row!(null z_owned_hello_t, z_internal_hello_null);
    crate::abi::obj_null(hello.cast(), <z_owned_hello_t>::facts());
}

/// Whether an owned hello holds a value (pico `z_internal_hello_check`).
///
/// # Safety
/// `hello` must be a live owned hello.
#[no_mangle]
pub unsafe extern "C" fn z_internal_hello_check(hello: *const z_owned_hello_t) -> bool {
    crate::abi::owned_row!(check z_owned_hello_t, z_internal_hello_check);
    crate::abi::obj_check(hello.cast())
}

/// Borrow an owned hello (pico `z_hello_loan`) — offset-0 identity.
///
/// # Safety
/// `hello` must be a live owned hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_loan(hello: *const z_owned_hello_t) -> *const z_loaned_hello_t {
    hello as *const z_loaned_hello_t
}

/// Mutably borrow an owned hello (pico `z_hello_loan_mut`).
///
/// # Safety
/// See [`z_hello_loan`].
#[no_mangle]
pub unsafe extern "C" fn z_hello_loan_mut(hello: *mut z_owned_hello_t) -> *mut z_loaned_hello_t {
    hello as *mut z_loaned_hello_t
}

/// Release an owned hello (pico `z_hello_drop`).
///
/// # Safety
/// `hello` must be a live moved hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_drop(hello: *mut z_moved_hello_t) {
    crate::abi::owned_row!(drop z_owned_hello_t, z_hello_drop);
    crate::abi::obj_drop(hello.cast(), <z_owned_hello_t>::facts());
}

/// Move an owned hello (pico `z_hello_move`) — offset-0 identity.
///
/// # Safety
/// `hello` must be a live owned hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_move(hello: *mut z_owned_hello_t) -> *mut z_moved_hello_t {
    hello as *mut z_moved_hello_t
}

/// Take an owned hello out of a moved wrapper (pico `z_hello_take`).
///
/// # Safety
/// Both pointers must be live and non-overlapping.
#[no_mangle]
pub unsafe extern "C" fn z_hello_take(dst: *mut z_owned_hello_t, src: *mut z_moved_hello_t) {
    crate::abi::owned_row!(take z_owned_hello_t, z_hello_take);
    crate::abi::obj_move(dst.cast(), src.cast(), <z_owned_hello_t>::facts());
}

/// Clone a loaned hello into owned storage (pico `z_hello_clone`), as `copy_hello` copies it.
/// `Z_ERR_NULL` for a null `dst`, or for a null `hello` with `dst`
/// left null; `Z_OK` and an empty hello for an empty one, as pico copies a hello of no locators; `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, `dst` null, when the pool of kept hellos has no free
/// slot, or the hello has more locators, or longer ones together, than a kept hello holds
/// (`KeptHello`).
///
/// # Safety
/// `hello` must be null or a live loaned hello; `dst` null or writable storage.
#[no_mangle]
pub unsafe extern "C" fn z_hello_clone(
    dst: *mut z_owned_hello_t,
    hello: *const z_loaned_hello_t,
) -> ZResult {
    crate::ffi::guarded(|| copy_hello(dst, hello))
}

/// Adopt a loaned hello into an owned one (pico `z_hello_take_from_loaned`): the copy
/// [`z_hello_clone`] makes, through the same body, and the source emptied once it is made, as
/// zenoh-pico's move leaves it. Copying rather than moving the handle: a loaned hello is the
/// delivery's own, still borrowed by the frame around the callback.
///
/// # Safety
/// `dst` must be null or writable; `src` must be null or a live loaned hello.
#[no_mangle]
pub unsafe extern "C" fn z_hello_take_from_loaned(
    dst: *mut z_owned_hello_t,
    src: *mut z_loaned_hello_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let rc = copy_hello(dst, src.cast_const());
        if rc == crate::result::Z_OK {
            (*src).handle = core::ptr::null_mut();
        }
        rc
    })
}

// ---------------------------------------------------------------------------
// z_owned_closure_hello_t
// ---------------------------------------------------------------------------

/// pico `z_closure_hello_callback_t`: `void call(z_loaned_hello_t*, void*)`.
pub type z_closure_hello_callback_t =
    Option<unsafe extern "C" fn(*mut z_loaned_hello_t, *mut c_void)>;

/// Owned hello closure (pico `z_owned_closure_hello_t`, 24 B measured).
///
/// Field ORDER is `{ context, call, drop }` and is written DIRECTLY by pico's
/// `z_closure` macro without ever calling into this library — so, exactly as
/// for the zid closure, a wrong order is invisible to the linker and caught
/// only by this module's offset pin.
#[repr(C)]
pub struct z_owned_closure_hello_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_hello_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned hello closure, same layout.
#[repr(C)]
pub struct z_loaned_closure_hello_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_hello_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved hello closure (pico `z_moved_closure_hello_t`).
#[repr(C)]
pub struct z_moved_closure_hello_t {
    pub(crate) _this: z_owned_closure_hello_t,
}

// Read by a scout, which takes the program's closure from where it moved it.
#[cfg(any(test, feature = "scout", feature = "scout-mcu"))]
impl z_owned_closure_hello_t {
    pub(crate) fn null_value() -> Self {
        Self {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

crate::abi::impl_closure_doors!(
    z_owned_closure_hello_t,
    z_loaned_closure_hello_t,
    z_moved_closure_hello_t,
    z_closure_hello_callback_t,
    *mut z_loaned_hello_t,
    z_closure_hello,
    z_closure_hello_call,
    z_internal_closure_hello_null,
    z_internal_closure_hello_check,
    z_closure_hello_loan,
    z_closure_hello_move
);

/// Release an owned hello closure (pico `z_closure_hello_drop`): run the
/// caller's `drop` on its context exactly once, then null the slot.
///
/// # Safety
/// `closure` must be a live moved hello closure.
#[no_mangle]
pub unsafe extern "C" fn z_closure_hello_drop(closure: *mut z_moved_closure_hello_t) {
    crate::abi::owned_row!(
        drop z_owned_closure_hello_t, z_closure_hello_drop, facts || crate::abi::CLOSURE
    );
    crate::abi::closure_drop(closure.cast());
}

/// Take an owned hello closure out of a moved wrapper (pico
/// `z_closure_hello_take`).
///
/// # Safety
/// Both pointers must be live and non-overlapping.
#[no_mangle]
pub unsafe extern "C" fn z_closure_hello_take(
    dst: *mut z_owned_closure_hello_t,
    src: *mut z_moved_closure_hello_t,
) {
    crate::abi::owned_row!(
        take z_owned_closure_hello_t, z_closure_hello_take, facts || crate::abi::CLOSURE
    );
    crate::abi::obj_move(dst.cast(), src.cast(), crate::abi::CLOSURE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::{Z_ERR_NULL, Z_OK};

    /// A program that owns a hello and scouts nothing has its whole family, in a build that scouts
    /// and in one that does not: a null hello is none, is copied as an empty one, and is moved,
    /// taken and dropped. Turned red by a door of the family that a build without `scout` leaves
    /// out, which then does not compile here.
    #[test]
    fn a_null_hello_has_its_family_in_every_build() {
        let mut hello = core::mem::MaybeUninit::<z_owned_hello_t>::uninit();
        // SAFETY: `hello` is writable storage the first call nulls, and every later call is handed
        // live blocks of this frame.
        unsafe {
            z_internal_hello_null(hello.as_mut_ptr());
            let mut hello = hello.assume_init();
            assert!(!z_internal_hello_check(&hello));
            let mut copy = z_owned_hello_t::null_value();
            assert_eq!(z_hello_clone(&mut copy, z_hello_loan(&hello)), Z_OK);
            assert_eq!(z_hello_clone(&mut copy, core::ptr::null()), Z_ERR_NULL);
            let loaned = z_hello_loan_mut(&mut hello);
            assert_eq!(z_hello_take_from_loaned(&mut copy, loaned), Z_OK);
            assert!(!z_internal_hello_check(&copy));
            z_hello_take(&mut copy, z_hello_move(&mut hello));
            z_hello_drop(z_hello_move(&mut copy));
            assert!(!z_internal_hello_check(&copy));
        }
    }

    /// A clone of an empty hello is `Z_OK` and an empty hello, as zenoh-pico copies a hello of no
    /// locators, and a null argument is still `Z_ERR_NULL`. Turned red by a copy that refuses an
    /// empty hello (`keep_hello`, `copy_hello`).
    #[test]
    fn a_clone_of_an_empty_hello_is_an_empty_hello() {
        let mut empty = z_owned_hello_t::null_value();
        let mut copy = z_owned_hello_t::null_value();
        // SAFETY: `empty` and `copy` are live blocks of this frame.
        unsafe {
            z_internal_hello_null(&mut empty);
            assert_eq!(z_hello_clone(&mut copy, z_hello_loan(&empty)), Z_OK);
            assert!(!z_internal_hello_check(&copy), "the copy is empty");
            assert_eq!(
                z_hello_clone(core::ptr::null_mut(), z_hello_loan(&empty)),
                Z_ERR_NULL
            );
            assert_eq!(z_hello_clone(&mut copy, core::ptr::null()), Z_ERR_NULL);
            z_hello_drop(z_hello_move(&mut copy));
        }
    }

    /// A take of an empty loaned hello is `Z_OK` and an empty hello, the source left empty, as
    /// zenoh-pico's move of one is; a null argument is still `Z_ERR_NULL`. Turned red by a take
    /// that refuses an empty hello.
    #[test]
    fn a_take_of_an_empty_hello_is_an_empty_hello() {
        let mut empty = z_owned_hello_t::null_value();
        let mut taken = z_owned_hello_t::null_value();
        // SAFETY: `empty` and `taken` are live blocks of this frame.
        unsafe {
            z_internal_hello_null(&mut empty);
            let loaned = z_hello_loan_mut(&mut empty);
            assert_eq!(z_hello_take_from_loaned(&mut taken, loaned), Z_OK);
            assert!(!z_internal_hello_check(&taken), "the hello taken is empty");
            assert!(!z_internal_hello_check(&empty), "and so is its source");
            let loaned = z_hello_loan_mut(&mut empty);
            assert_eq!(
                z_hello_take_from_loaned(core::ptr::null_mut(), loaned),
                Z_ERR_NULL
            );
            assert_eq!(
                z_hello_take_from_loaned(&mut taken, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            z_hello_drop(z_hello_move(&mut taken));
        }
    }

    /// A hello closure is made, moved, called and dropped in a build that does not scout as in one
    /// that does, its context let go of once. Turned red by a door of the family that a build
    /// without `scout` leaves out, or by a take that leaves the source holding the context.
    #[test]
    fn a_hello_closure_has_its_family_in_every_build() {
        #[derive(Default)]
        struct Seen {
            calls: usize,
            drops: usize,
        }
        unsafe extern "C" fn call(hello: *mut z_loaned_hello_t, context: *mut c_void) {
            assert!(hello.is_null());
            // SAFETY: the context is the test's `Seen`, live for every call.
            unsafe { (*context.cast::<Seen>()).calls += 1 };
        }
        unsafe extern "C" fn drop(context: *mut c_void) {
            // SAFETY: as `call`'s.
            unsafe { (*context.cast::<Seen>()).drops += 1 };
        }
        let mut seen = Seen::default();
        let mut closure = z_owned_closure_hello_t::null_value();
        let mut taken = z_owned_closure_hello_t::null_value();
        // SAFETY: the closures are this frame's, and `seen` outlives their last call.
        unsafe {
            z_internal_closure_hello_null(&mut closure);
            assert!(!z_internal_closure_hello_check(&closure));
            let context = core::ptr::addr_of_mut!(seen).cast::<c_void>();
            assert_eq!(
                z_closure_hello(&mut closure, Some(call), Some(drop), context),
                Z_OK
            );
            assert!(z_internal_closure_hello_check(&closure));
            z_closure_hello_take(&mut taken, z_closure_hello_move(&mut closure));
            assert!(!z_internal_closure_hello_check(&closure));
            z_closure_hello_call(z_closure_hello_loan(&taken), core::ptr::null_mut());
            z_closure_hello_drop(z_closure_hello_move(&mut closure));
            z_closure_hello_drop(z_closure_hello_move(&mut taken));
        }
        assert_eq!((seen.calls, seen.drops), (1, 1));
    }
}
