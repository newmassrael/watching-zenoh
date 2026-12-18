// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reply a get's callback is lent and the error a program keeps of one: the loaned reply and
//! error, the reply closure, and the owned error with the doors that null, check, loan, move,
//! take, copy, read and drop it.
//!
//! Every build has them. zenoh-pico defines the reply closure and the owned error outside its
//! `Z_FEATURE_QUERY` (`vendor/zenoh-pico/src/api/api.c` @
//! `_Z_OWNED_FUNCTIONS_CLOSURE_IMPL(closure_reply, _z_closure_reply_callback_t, z_closure_drop_callback_t)`,
//! `vendor/zenoh-pico/src/api/api.c` @ `_Z_OWNED_FUNCTIONS_VALUE_IMPL(_z_value_t, reply_err,`), so a
//! program that names one links against a library that asks no query. In a build without gets
//! nothing makes a reply or an error, so an error a program names reads as none and copies as none.
//! What a reply holds and what makes one are the get's
#![cfg_attr(feature = "query", doc = "([`crate::get`]).")]
#![cfg_attr(
    not(feature = "query"),
    doc = "(`crate::get`, a module of the builds with `query`)."
)]

use core::ffi::c_void;

use crate::abi::z_loaned_bytes_t;
use crate::ffi::guard_val;
use crate::pubsub::z_closure_drop_callback_t;
#[cfg(not(feature = "query"))]
use crate::pubsub::z_loaned_sample_t;
use crate::result::ZResult;

#[cfg(feature = "query")]
use crate::get::reply_err_sample;

/// The sample of the error behind a loaned error reply in a build without gets: none, as of a
/// pointer that names no error, since nothing there makes one.
///
/// # Safety
/// None of its own: it reads nothing. `unsafe` as the get's reading is.
#[cfg(not(feature = "query"))]
unsafe fn reply_err_sample(_err: *const z_loaned_reply_err_t) -> Option<*const z_loaned_sample_t> {
    None
}

/// What lets go of an error reply a program kept: the get's, as a kept reply's.
#[cfg(feature = "query")]
const LET_GO: Option<unsafe fn(*mut c_void)> = Some(crate::get::free_reply_marshal);
/// Nothing, in a build without gets: no error reply is ever kept there.
#[cfg(not(feature = "query"))]
const LET_GO: Option<unsafe fn(*mut c_void)> = None;

/// The copy of the loaned error reply at `src` into the owned one at `dst`: the one body every door
/// that keeps a loaned element goes through (`crate::abi::element_copy_into`), over the get's copy
/// of a reply, as the reply and its error lend the one marshal.
///
/// # Safety
/// `dst` is null or writable storage; `src` is null or a live loaned error reply.
#[cfg(feature = "query")]
#[inline]
unsafe fn copy_reply_err(
    dst: *mut z_owned_reply_err_t,
    src: *const z_loaned_reply_err_t,
) -> ZResult {
    crate::abi::element_copy_into(
        dst.cast(),
        src.cast(),
        <z_owned_reply_err_t>::facts(),
        <crate::get::z_owned_reply_t>::keep_copy,
    )
}

/// The copy of a loaned error reply in a build without gets: `dst` nulled and no copy
/// (`crate::abi::element_copy_none`), as of a loaned error that names none, since nothing there
/// makes one.
///
/// # Safety
/// `dst` is null or writable storage.
#[cfg(not(feature = "query"))]
#[inline]
unsafe fn copy_reply_err(
    dst: *mut z_owned_reply_err_t,
    src: *const z_loaned_reply_err_t,
) -> ZResult {
    crate::abi::element_copy_none(
        dst.cast(),
        src.cast(),
        <z_owned_reply_err_t>::facts(),
        crate::result::Z_EINVAL,
    )
}

/// What the loan of a null owned error reply lends: zenoh-pico's null value is an empty value its
/// loan lends as any other (`vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @
/// `return &obj->_val;`), whose payload is empty and whose encoding is the default. Its words are
/// a null payload, which reads as empty, and the payload its readers lend.
#[repr(transparent)]
struct EmptyError(z_loaned_bytes_t);

// SAFETY: its words are null and no door writes them, so a thread reading them sees what every
// other does.
unsafe impl Sync for EmptyError {}

static EMPTY_ERROR: EmptyError = EmptyError(z_loaned_bytes_t {
    handle: core::ptr::null_mut(),
    _pad: [core::ptr::null_mut(); 3],
});

/// The address of [`EMPTY_ERROR`], as a loaned error reply.
fn empty_error() -> *mut z_loaned_reply_err_t {
    core::ptr::from_ref(&EMPTY_ERROR)
        .cast_mut()
        .cast::<z_loaned_reply_err_t>()
}

/// The error the owned error reply at `err` lends: its marshal, [`EMPTY_ERROR`] for a null one,
/// none for no object.
///
/// # Safety
/// `err` must be null or a valid owned reply error.
unsafe fn lend(err: *const z_owned_reply_err_t) -> *mut z_loaned_reply_err_t {
    if err.is_null() {
        return core::ptr::null_mut();
    }
    let handle = (*err).handle;
    if handle.is_null() {
        empty_error()
    } else {
        handle.cast()
    }
}

// --- opaque loaned reply ---------------------------------------------------

/// Opaque loaned reply (pico `z_loaned_reply_t`). The C callback holds only a
/// pointer and passes it back to the accessors, so this stays opaque rather
/// than reproducing pico's concrete `_z_reply_t` layout — the model
/// `z_loaned_sample_t` / `z_loaned_query_t` already use.
#[repr(C)]
pub struct z_loaned_reply_t {
    _opaque: [u8; 0],
}

/// Opaque loaned reply error (pico `z_loaned_reply_err_t`), what `z_reply_err`
/// hands back.
#[repr(C)]
pub struct z_loaned_reply_err_t {
    _opaque: [u8; 0],
}

// --- C closure types -------------------------------------------------------

/// pico `z_closure_reply_callback_t`: `void call(z_loaned_reply_t*, void*)`
/// (`session/session.h:159`, aliased at `api/types.h:743`).
///
/// The reply pointer is NON-const, unlike the query plane's — pico's own example
/// signs it `void reply_handler(z_loaned_reply_t *reply, void *ctx)`
/// (`examples/unix/c11/z_get.c:35`). The accessors still take `const`, so the
/// mutability is nominal, but the callback typedef must match or a C compiler
/// rejects the assignment.
pub type z_closure_reply_callback_t =
    Option<unsafe extern "C" fn(*mut z_loaned_reply_t, *mut c_void)>;

/// Owned reply closure (pico `z_owned_closure_reply_t`, 24 B:
/// `{ context, call, drop }` in that field order — `api/types.h:745-749`).
#[repr(C)]
pub struct z_owned_closure_reply_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_reply_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Loaned reply closure (pico `z_loaned_closure_reply_t`), same layout.
#[repr(C)]
pub struct z_loaned_closure_reply_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_reply_callback_t,
    pub(crate) drop: z_closure_drop_callback_t,
}

/// Moved reply closure (pico `z_moved_closure_reply_t`).
#[repr(C)]
pub struct z_moved_closure_reply_t {
    pub(crate) _this: z_owned_closure_reply_t,
}

// Read by a get, which takes the program's closure from where it moved it.
#[cfg(any(test, feature = "query"))]
impl z_owned_closure_reply_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

// --- closure_reply exports -------------------------------------------------

crate::abi::impl_closure_doors!(
    z_owned_closure_reply_t,
    z_loaned_closure_reply_t,
    z_moved_closure_reply_t,
    z_closure_reply_callback_t,
    *mut z_loaned_reply_t,
    z_closure_reply,
    z_closure_reply_call,
    z_internal_closure_reply_null,
    z_internal_closure_reply_check,
    z_closure_reply_loan,
    z_closure_reply_move
);

/// Take an owned reply closure out of `src` into `dst` (pico
/// `z_closure_reply_take`).
#[no_mangle]
pub unsafe extern "C" fn z_closure_reply_take(
    dst: *mut z_owned_closure_reply_t,
    src: *mut z_moved_closure_reply_t,
) {
    crate::abi::owned_row!(
        take z_owned_closure_reply_t, z_closure_reply_take, facts || crate::abi::CLOSURE
    );
    crate::abi::obj_move(dst.cast(), src.cast(), crate::abi::CLOSURE);
}

/// Drop an owned reply closure that was never handed to a get (pico
/// `z_closure_reply_drop`): run the C `drop(context)` and null the struct.
#[no_mangle]
pub unsafe extern "C" fn z_closure_reply_drop(closure: *mut z_moved_closure_reply_t) {
    crate::abi::owned_row!(
        drop z_owned_closure_reply_t, z_closure_reply_drop, facts || crate::abi::CLOSURE
    );
    crate::abi::closure_drop(closure.cast());
}

/// Borrow an error reply's payload — the error blob (pico
/// `z_reply_err_payload`): the payload of the reply's sample, which holds the error's as it holds
/// its encoding.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_payload(
    reply_err: *const z_loaned_reply_err_t,
) -> *const z_loaned_bytes_t {
    guard_val(|| {
        if reply_err == empty_error().cast_const() {
            return core::ptr::from_ref(&EMPTY_ERROR.0);
        }
        match reply_err_sample(reply_err) {
            Some(sample) => crate::pubsub::z_sample_payload(sample),
            None => core::ptr::null(),
        }
    })
}

// --- the owned error reply ------------------------------------------------
//
// `z_owned_reply_err_t` is 72 B measured against zenoh-pico's own headers.

/// What a `z_owned_reply_err_t` takes: pico's 72 B on a 64-bit host, and on a 32-bit one the
/// handle alone, which is never more than pico's struct there (`crate::abi::element_bytes`).
pub(crate) const REPLY_ERR_BYTES: usize = crate::abi::element_bytes(72);

/// pico `z_owned_reply_err_t` — `{ _z_value_t _val }`, 72 B measured on a 64-bit host.
///
/// The handle model, as everywhere else in this crate: this crate's boxed
/// marshal in slot 0, inert padding to upstream's size. The padding is what a
/// C program stack-allocates, so its width is ABI even though nothing reads it.
#[repr(C)]
pub struct z_owned_reply_err_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [u8; REPLY_ERR_BYTES - core::mem::size_of::<*mut c_void>()],
}

/// Moved reply error (pico `z_moved_reply_err_t`).
#[repr(C)]
pub struct z_moved_reply_err_t {
    _this: z_owned_reply_err_t,
}

const _: () = {
    assert!(core::mem::size_of::<z_owned_reply_err_t>() == REPLY_ERR_BYTES);
};

/// The ENCODING of an error reply's value (pico `z_reply_err_encoding`).
///
/// Reads through the SAME `ReplyMarshal` both producers point at — see
/// [`z_reply_err_loan`] for why the owned form loans its POINTEE rather than
/// itself, which is what makes one accessor serve both. The encoding lives on
/// the marshal's sample half because that is where the reply body's E-flag is
/// decoded, so this and `z_sample_encoding` read one field rather than two.
///
/// # Safety
/// `reply_err` must be null or a live loaned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_encoding(
    reply_err: *const z_loaned_reply_err_t,
) -> *const crate::encoding::z_loaned_encoding_t {
    guard_val(|| {
        if reply_err == empty_error().cast_const() {
            return crate::encoding::z_encoding_loan_default();
        }
        match reply_err_sample(reply_err) {
            Some(sample) => crate::pubsub::z_sample_encoding(sample),
            None => core::ptr::null(),
        }
    })
}

/// An owned error reply of a loaned one (pico `z_reply_err_clone`): a copy of one lent to a
/// callback, one owner more of one kept already (`clone_reply_marshal`), a null one of the empty
/// error a null owned one lends.
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a live loaned reply
/// error handed to a callback.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_clone(
    dst: *mut z_owned_reply_err_t,
    src: *const z_loaned_reply_err_t,
) -> ZResult {
    // The WHOLE marshal, not just the error blob: the owned value answers `z_reply_err_payload`
    // AND `z_reply_err_encoding` after the callback frame is gone, and both read the marshal.
    // The reply and its error lend the one marshal, so the reply's keep keeps either.
    if src != empty_error().cast_const() {
        return copy_reply_err(dst, src);
    }
    // A copy of the empty error is a null one, as zenoh-pico's copy of an empty value is empty.
    if dst.is_null() {
        return crate::result::Z_ERR_NULL;
    }
    crate::abi::obj_null(dst.cast(), <z_owned_reply_err_t>::facts());
    crate::result::Z_OK
}

/// Borrow an owned reply error (pico `z_reply_err_loan`).
///
/// Hands back the POINTEE — the boxed `ReplyMarshal` — not the owned struct's
/// own address, which is the same shape `z_reply_loan` and `z_sample_loan` take
/// (`impl_boxed_element!`). It is load-bearing rather than stylistic: the OTHER
/// producer of a `z_loaned_reply_err_t` is `z_reply_err(reply)`, which hands
/// back the dispatcher's marshal, and an accessor cannot tell two different
/// pointee types apart behind one C pointer type. Loaning the pointee makes
/// both producers yield a `ReplyMarshal`, so `z_reply_err_payload` and
/// `z_reply_err_encoding` are ONE reader each rather than two arms that could
/// disagree — or, worse, one arm reading a `bool` field as a pointer.
///
/// A null owned error lends the empty error, whose payload is empty and whose encoding is the
/// default, as zenoh-pico lends its null value.
///
/// # Safety
/// `err` must be null or a valid owned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_loan(
    err: *const z_owned_reply_err_t,
) -> *const z_loaned_reply_err_t {
    guard_val(|| lend(err).cast_const())
}

/// Mutably borrow an owned reply error (pico `z_reply_err_loan_mut`).
///
/// # Safety
/// As [`z_reply_err_loan`].
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_loan_mut(
    err: *mut z_owned_reply_err_t,
) -> *mut z_loaned_reply_err_t {
    guard_val(|| lend(err))
}

/// Move-cast an owned reply error (pico `z_reply_err_move`).
///
/// # Safety
/// As [`z_reply_err_loan`].
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_move(
    err: *mut z_owned_reply_err_t,
) -> *mut z_moved_reply_err_t {
    err as *mut z_moved_reply_err_t
}

/// Take an owned reply error out of a moved wrapper (pico
/// `z_reply_err_take`).
///
/// # Safety
/// Both pointers must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_take(
    dst: *mut z_owned_reply_err_t,
    src: *mut z_moved_reply_err_t,
) {
    crate::abi::owned_row!(take z_owned_reply_err_t, z_reply_err_take);
    crate::abi::obj_move(dst.cast(), src.cast(), <z_owned_reply_err_t>::facts());
}

crate::abi::impl_type_facts!(z_owned_reply_err_t, LET_GO);

/// Release an owned reply error (pico `z_reply_err_drop`).
///
/// # Safety
/// `err` must be null or a valid moved reply error this crate produced.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_drop(err: *mut z_moved_reply_err_t) {
    crate::abi::owned_row!(drop z_owned_reply_err_t, z_reply_err_drop);
    crate::abi::obj_drop(err.cast(), <z_owned_reply_err_t>::facts());
}

/// Escape a borrowed reply error into an owned one (pico
/// `z_reply_err_take_from_loaned`).
///
/// A copy of an error lent to a callback, as `z_sample_take_from_loaned` makes and for the same
/// reason: the loaned form is a dispatcher-owned marshal still borrowed by the frame around the
/// callback. Of an error kept already, one owner more of it, which leaves `src` as it was.
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a live loaned reply
/// error.
#[no_mangle]
pub unsafe extern "C" fn z_reply_err_take_from_loaned(
    dst: *mut z_owned_reply_err_t,
    src: *mut z_loaned_reply_err_t,
) -> ZResult {
    z_reply_err_clone(dst, src as *const z_loaned_reply_err_t)
}

/// Zero an owned reply error (pico `z_internal_reply_err_null`).
///
/// # Safety
/// `err` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_reply_err_null(err: *mut z_owned_reply_err_t) {
    crate::abi::owned_row!(null z_owned_reply_err_t, z_internal_reply_err_null);
    crate::abi::obj_null(err.cast(), <z_owned_reply_err_t>::facts());
}

/// `true` iff the owned reply error holds a live value (pico
/// `z_internal_reply_err_check`).
///
/// # Safety
/// `err` must be null or a valid owned reply error.
#[no_mangle]
pub unsafe extern "C" fn z_internal_reply_err_check(err: *const z_owned_reply_err_t) -> bool {
    crate::abi::owned_row!(check z_owned_reply_err_t, z_internal_reply_err_check);
    crate::abi::obj_check(err.cast())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::{Z_ERR_NULL, Z_OK};

    /// A reply closure is made, moved, called and dropped in a build without gets as in one with them, its context let
    /// go of once. Turned red by a door of the family such a build leaves out, or by a take that
    /// leaves the source holding the context.
    #[test]
    fn a_reply_closure_has_its_family_in_every_build() {
        #[derive(Default)]
        struct Seen {
            calls: usize,
            drops: usize,
        }
        unsafe extern "C" fn call(event: *mut z_loaned_reply_t, context: *mut c_void) {
            assert!(event.is_null());
            // SAFETY: the context is the test's `Seen`, live for every call.
            unsafe { (*context.cast::<Seen>()).calls += 1 };
        }
        unsafe extern "C" fn drop(context: *mut c_void) {
            // SAFETY: as `call`'s.
            unsafe { (*context.cast::<Seen>()).drops += 1 };
        }
        let mut seen = Seen::default();
        let mut closure = z_owned_closure_reply_t::null_value();
        let mut taken = z_owned_closure_reply_t::null_value();
        // SAFETY: the closures are this frame's, and `seen` outlives their last call.
        unsafe {
            z_internal_closure_reply_null(&mut closure);
            assert!(!z_internal_closure_reply_check(&closure));
            let context = core::ptr::addr_of_mut!(seen).cast::<c_void>();
            assert_eq!(
                z_closure_reply(&mut closure, Some(call), Some(drop), context),
                Z_OK
            );
            assert!(z_internal_closure_reply_check(&closure));
            z_closure_reply_take(&mut taken, z_closure_reply_move(&mut closure));
            assert!(!z_internal_closure_reply_check(&closure));
            z_closure_reply_call(z_closure_reply_loan(&taken), core::ptr::null_mut());
            z_closure_reply_drop(z_closure_reply_move(&mut closure));
            z_closure_reply_drop(z_closure_reply_move(&mut taken));
        }
        assert_eq!((seen.calls, seen.drops), (1, 1));
    }

    /// A null owned error reply lends an empty error in every build, as zenoh-pico's null value is
    /// an empty value its loan lends (`vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @
    /// `return &obj->_val;`): its payload is empty and its encoding the default, and a copy or a
    /// take of it is `Z_OK` and leaves a null owned error, as zenoh-pico copies an empty value
    /// (`vendor/zenoh-pico/src/protocol/core.c` @ `z_result_t _z_value_copy(`). Turned red by a
    /// loan of a null error that lends none, or by a copy of the empty error that refuses it.
    #[test]
    fn a_null_error_reply_lends_an_empty_error_in_every_build() {
        // SAFETY: the owned errors are this frame's, nulled before any door reads them; the empty
        // error their loans lend is only read.
        unsafe {
            let mut err: z_owned_reply_err_t = core::mem::zeroed();
            z_internal_reply_err_null(&mut err);
            assert!(!z_internal_reply_err_check(&err));
            let lent = z_reply_err_loan(&err);
            assert!(!lent.is_null());
            assert_eq!(z_reply_err_loan_mut(&mut err).cast_const(), lent);
            assert!(z_reply_err_loan(core::ptr::null()).is_null());
            let payload = z_reply_err_payload(lent);
            assert!(!payload.is_null());
            assert_eq!(crate::bytes::z_bytes_len(payload), 0);
            assert!(crate::encoding::z_encoding_equals(
                z_reply_err_encoding(lent),
                crate::encoding::z_encoding_loan_default()
            ));
            let mut copy: z_owned_reply_err_t = core::mem::zeroed();
            assert_eq!(z_reply_err_clone(&mut copy, lent), Z_OK);
            assert!(!z_internal_reply_err_check(&copy));
            assert_eq!(
                z_reply_err_take_from_loaned(&mut copy, z_reply_err_loan_mut(&mut err)),
                Z_OK
            );
            assert!(!z_internal_reply_err_check(&copy));
            assert_eq!(z_reply_err_clone(&mut copy, core::ptr::null()), Z_ERR_NULL);
            z_reply_err_take(&mut copy, z_reply_err_move(&mut err));
            z_reply_err_drop(z_reply_err_move(&mut copy));
            assert!(!z_internal_reply_err_check(&copy));
        }
    }

    /// In a build without gets a pointer a program hands the error's readers and its copy names no
    /// error, whatever it points at, as nothing there makes one: it reads as none and copies as
    /// `Z_EINVAL`, the copy left none. Turned red by a reader or a copy of that build that answers
    /// anything else.
    #[cfg(not(feature = "query"))]
    #[test]
    fn any_error_reply_reads_and_copies_as_none_in_a_build_without_gets() {
        let bytes = [0xA5_u8; 128];
        let err = bytes.as_ptr().cast::<z_loaned_reply_err_t>();
        // SAFETY: `err` names no error of this build, which no door reads through; `copy` is this
        // frame's.
        unsafe {
            assert!(z_reply_err_payload(err).is_null());
            assert!(z_reply_err_encoding(err).is_null());
            let mut copy: z_owned_reply_err_t = core::mem::zeroed();
            assert_eq!(z_reply_err_clone(&mut copy, err), crate::result::Z_EINVAL);
            assert!(!z_internal_reply_err_check(&copy));
        }
    }
}
