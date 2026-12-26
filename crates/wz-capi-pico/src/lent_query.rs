// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The query a queryable's callback is lent: the loaned query, the query closure, and the doors
//! that read a loaned query's key, parameters, payload, encoding, attachment, source and the
//! replies it accepts.
//!
//! Every build has them. zenoh-pico defines the query closure and the readers outside its
//! `Z_FEATURE_QUERYABLE` (`vendor/zenoh-pico/src/api/api.c` @
//! `_Z_OWNED_FUNCTIONS_CLOSURE_IMPL(closure_query, _z_closure_query_callback_t, z_closure_drop_callback_t)`,
//! `vendor/zenoh-pico/src/api/api.c` @
//! `const z_loaned_keyexpr_t *z_query_keyexpr(const z_loaned_query_t *query)`), so a program that
//! names one links against a library that answers no query. In a build without queryables nothing
//! makes a query, so each reader answers as for a pointer that names none. What a query holds and
//! what makes one are the queryable's
#![cfg_attr(feature = "queryable", doc = "([`crate::query`]).")]
#![cfg_attr(
    not(feature = "queryable"),
    doc = "(`crate::query`, a module of the builds with `queryable`)."
)]

use core::ffi::c_void;

use crate::abi::{z_loaned_bytes_t, z_loaned_keyexpr_t, z_view_string_t};
use crate::ffi::guarded;
#[cfg(feature = "queryable")]
use crate::query::query_marshal;
#[cfg(feature = "queryable")]
use crate::reply_keyexpr::parameters_has_anyke;
use crate::reply_keyexpr::{
    z_reply_keyexpr_t, Z_REPLY_KEYEXPR_ANY, Z_REPLY_KEYEXPR_MATCHING_QUERY,
};
use crate::result::Z_OK;

/// What a reader of a loaned query reads of it in a build without queryables: nothing, as of a
/// pointer that names no query, since nothing there makes one.
#[cfg(not(feature = "queryable"))]
fn unmade<T>(_query: *const z_loaned_query_t) -> Option<T> {
    None
}

// --- opaque loaned query ---------------------------------------------------

/// Opaque loaned query (pico `z_loaned_query_t`). The C callback only holds a
/// pointer to it and passes it back to the accessors / `z_query_reply`, so this
/// stays opaque rather than reproducing pico's concrete `_z_query_t` layout —
/// the same model `z_loaned_sample_t` uses.
#[repr(C)]
pub struct z_loaned_query_t {
    _opaque: [u8; 0],
}

// --- C closure types -------------------------------------------------------

/// pico `z_closure_query_callback_t`: `void call(z_loaned_query_t*, void*)`.
pub type z_closure_query_callback_t =
    Option<unsafe extern "C" fn(*const z_loaned_query_t, *mut c_void)>;

/// Owned query closure (pico `z_owned_closure_query_t`, 24 B:
/// `{ context, call, drop }` in that field order —
/// `~/zenoh-pico/include/zenoh-pico/api/types.h:730-740`).
#[repr(C)]
pub struct z_owned_closure_query_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_query_callback_t,
    pub(crate) drop: crate::pubsub::z_closure_drop_callback_t,
}

/// Loaned query closure (pico `z_loaned_closure_query_t`), same layout.
#[repr(C)]
pub struct z_loaned_closure_query_t {
    pub(crate) context: *mut c_void,
    pub(crate) call: z_closure_query_callback_t,
    pub(crate) drop: crate::pubsub::z_closure_drop_callback_t,
}

/// Moved query closure (pico `z_moved_closure_query_t`).
#[repr(C)]
pub struct z_moved_closure_query_t {
    pub(crate) _this: z_owned_closure_query_t,
}

// Read by a queryable, which takes the program's closure from where it moved it.
#[cfg(any(test, feature = "queryable"))]
impl z_owned_closure_query_t {
    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        }
    }
}

// --- closure_query exports -------------------------------------------------

crate::abi::impl_closure_doors!(
    z_owned_closure_query_t,
    z_loaned_closure_query_t,
    z_moved_closure_query_t,
    z_closure_query_callback_t,
    *mut z_loaned_query_t,
    z_closure_query,
    z_closure_query_call,
    z_internal_closure_query_null,
    z_internal_closure_query_check,
    z_closure_query_loan,
    z_closure_query_move
);

/// Take an owned query closure out of `src` into `dst` (pico
/// `z_closure_query_take`).
#[no_mangle]
pub unsafe extern "C" fn z_closure_query_take(
    dst: *mut z_owned_closure_query_t,
    src: *mut z_moved_closure_query_t,
) {
    crate::abi::owned_row!(
        take z_owned_closure_query_t, z_closure_query_take, facts || crate::abi::CLOSURE
    );
    crate::abi::obj_move(dst.cast(), src.cast(), crate::abi::CLOSURE);
}

/// Drop an owned query closure that was never declared (pico
/// `z_closure_query_drop`): run the C `drop(context)` and null the struct.
#[no_mangle]
pub unsafe extern "C" fn z_closure_query_drop(closure: *mut z_moved_closure_query_t) {
    crate::abi::owned_row!(
        drop z_owned_closure_query_t, z_closure_query_drop, facts || crate::abi::CLOSURE
    );
    crate::abi::closure_drop(closure.cast());
}

// --- loaned-query accessors ------------------------------------------------

/// Borrow the query's keyexpr (pico `z_query_keyexpr`).
#[no_mangle]
pub unsafe extern "C" fn z_query_keyexpr(
    query: *const z_loaned_query_t,
) -> *const z_loaned_keyexpr_t {
    #[cfg(feature = "queryable")]
    let read =
        query_marshal(query).map(|marshal| &marshal.loaned_keyexpr as *const z_loaned_keyexpr_t);
    #[cfg(not(feature = "queryable"))]
    let read = unmade(query);
    read.unwrap_or(core::ptr::null())
}

/// Write the query's selector parameters into `parameters` as a view string
/// (pico `z_query_parameters`). A query with no parameters yields the null view, as pico's does,
/// whose null string names no byte.
#[no_mangle]
pub unsafe extern "C" fn z_query_parameters(
    query: *const z_loaned_query_t,
    parameters: *mut z_view_string_t,
) {
    let _ = guarded(|| {
        if parameters.is_null() {
            return Z_OK;
        }
        #[cfg(feature = "queryable")]
        let read: Option<(*const u8, usize)> = query_marshal(query).map(|marshal| {
            (
                marshal.parameter_bytes().as_ptr(),
                marshal.parameter_bytes().len(),
            )
        });
        #[cfg(not(feature = "queryable"))]
        let read: Option<(*const u8, usize)> = unmade(query);
        let (start, len) = read
            .filter(|(_, len)| *len != 0)
            .unwrap_or((core::ptr::null(), 0));
        (*parameters) = z_view_string_t {
            _start: start,
            _len: len,
            _pad: [0; 2],
        };
        Z_OK
    });
}

/// Borrow the query's value payload (pico `z_query_payload`). A payload-less
/// query yields a valid pointer to an EMPTY payload, never null; null is
/// reserved for an invalid `query` pointer.
///
/// This is pico's contract, read off its implementation:
/// `z_query_payload` is `return &_Z_RC_IN_VAL(query)->_value.payload`
/// (`vendor/zenoh-pico/src/api/api.c:476`) — an unconditional address-of, with
/// no presence check anywhere. The neighbouring `z_query_source_info` (:478-481)
/// DOES do `_z_source_info_check(info) ? info : NULL`, so pico's own getters are
/// asymmetric on purpose, and reading the shape off the wrong sibling is how
/// this diverged.
///
/// The divergence was not cosmetic. Real pico programs call this getter
/// unconditionally — `examples/unix/c11/z_queryable.c` does
/// `z_bytes_to_string(z_query_payload(query), &payload_string)` and only THEN
/// tests `z_string_len(...) > 0`. Returning null made `z_bytes_to_string` fail,
/// which leaves the caller's stack-allocated `z_owned_string_t` UNINITIALIZED,
/// and the very next line loans it: the upstream queryable example aborted on
/// a garbage handle the moment a real `z_get` reached it. An absent payload is
/// an empty payload, and the C side must be able to say so without a crash.
#[no_mangle]
pub unsafe extern "C" fn z_query_payload(
    query: *const z_loaned_query_t,
) -> *const z_loaned_bytes_t {
    #[cfg(feature = "queryable")]
    let read =
        query_marshal(query).map(|marshal| &marshal.loaned_payload as *const z_loaned_bytes_t);
    #[cfg(not(feature = "queryable"))]
    let read = unmade(query);
    read.unwrap_or(core::ptr::null())
}

/// Which replies this query accepts (pico `z_query_accepts_replies`,
/// `vendor/zenoh-pico/src/api/api.c` @ `_anyke ? Z_REPLY_KEYEXPR_ANY`): read from the
/// parameters as zenoh-pico reads them, the reading the session's responder judges a reply by
/// before `z_query_reply` answers `Z_ERR_KEYEXPR_NOT_MATCH`. Read on each call rather than
/// kept: a C queryable asks it seldom, and a kept flag is one more fact every copy of the query
/// carries. A null / spent query reports `MATCHING_QUERY`, the conservative answer (pico would
/// dereference and crash).
#[no_mangle]
pub unsafe extern "C" fn z_query_accepts_replies(
    query: *const z_loaned_query_t,
) -> z_reply_keyexpr_t {
    crate::ffi::guard_val(|| {
        #[cfg(feature = "queryable")]
        let read =
            query_marshal(query).map(|marshal| parameters_has_anyke(marshal.parameter_bytes()));
        #[cfg(not(feature = "queryable"))]
        let read = unmade(query);
        match read {
            Some(true) => Z_REPLY_KEYEXPR_ANY,
            _ => Z_REPLY_KEYEXPR_MATCHING_QUERY,
        }
    })
}

/// Borrow the query's attachment (pico `z_query_attachment`). An attachment-less
/// query yields a valid pointer to an EMPTY attachment, never null; null is
/// reserved for an invalid `query` pointer.
///
/// Same contract and same reasoning as [`z_query_payload`]: pico's getter is
/// `return &_Z_RC_IN_VAL(query)->_attachment` with no presence check
/// (`vendor/zenoh-pico/src/api/api.c:472`). Fixed together with its sibling
/// rather than only the one a running example happened to crash on — the two
/// had the identical shape, so a caller that reads the attachment
/// unconditionally would have hit the identical uninitialized-owned-struct
/// abort.
#[no_mangle]
pub unsafe extern "C" fn z_query_attachment(
    query: *const z_loaned_query_t,
) -> *const z_loaned_bytes_t {
    #[cfg(feature = "queryable")]
    let read =
        query_marshal(query).map(|marshal| &marshal.loaned_attachment as *const z_loaned_bytes_t);
    #[cfg(not(feature = "queryable"))]
    let read = unmade(query);
    read.unwrap_or(core::ptr::null())
}

/// The query's ENCODING (pico `z_query_encoding`): the DEFAULT encoding when the
/// query carried none.
///
/// pico's `_z_query_t` holds the encoding of the query's VALUE by value, the null
/// encoding when the query carried none, and its accessor answers that value's
/// address, never NULL (`vendor/zenoh-pico/src/api/api.c` @
/// `return &_Z_RC_IN_VAL(query)->_value.encoding;`).
#[no_mangle]
pub unsafe extern "C" fn z_query_encoding(
    query: *const z_loaned_query_t,
) -> *const crate::encoding::z_loaned_encoding_t {
    #[cfg(feature = "queryable")]
    let read = query_marshal(query).map(|marshal| {
        if marshal.loaned_encoding.held().is_none() {
            crate::encoding::z_encoding_loan_default()
        } else {
            &marshal.loaned_encoding as *const crate::encoding::z_loaned_encoding_t
        }
    });
    #[cfg(not(feature = "queryable"))]
    let read = unmade(query);
    read.unwrap_or(core::ptr::null())
}

/// Borrow a query's source info, or NULL when it carried none (pico
/// `z_query_source_info`).
///
/// NULL for absent is the contract, not an error path, exactly as on
/// [`crate::pubsub::z_sample_source_info`].
///
/// # Safety
/// `query` must be null or a live loaned query.
#[no_mangle]
pub unsafe extern "C" fn z_query_source_info(
    query: *const z_loaned_query_t,
) -> *const crate::pubsub::z_source_info_t {
    crate::ffi::guard_val(|| {
        #[cfg(feature = "queryable")]
        let read = query_marshal(query).and_then(|marshal| marshal.source_info.checked());
        #[cfg(not(feature = "queryable"))]
        let read: Option<&crate::pubsub::z_source_info_t> = unmade(query);
        read.map_or(core::ptr::null(), |info| {
            info as *const crate::pubsub::z_source_info_t
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A query closure is made, moved, called and dropped in a build without queryables as in one with them, its context let
    /// go of once. Turned red by a door of the family such a build leaves out, or by a take that
    /// leaves the source holding the context.
    #[test]
    fn a_query_closure_has_its_family_in_every_build() {
        #[derive(Default)]
        struct Seen {
            calls: usize,
            drops: usize,
        }
        unsafe extern "C" fn call(event: *const z_loaned_query_t, context: *mut c_void) {
            assert!(event.is_null());
            // SAFETY: the context is the test's `Seen`, live for every call.
            unsafe { (*context.cast::<Seen>()).calls += 1 };
        }
        unsafe extern "C" fn drop(context: *mut c_void) {
            // SAFETY: as `call`'s.
            unsafe { (*context.cast::<Seen>()).drops += 1 };
        }
        let mut seen = Seen::default();
        let mut closure = z_owned_closure_query_t::null_value();
        let mut taken = z_owned_closure_query_t::null_value();
        // SAFETY: the closures are this frame's, and `seen` outlives their last call.
        unsafe {
            z_internal_closure_query_null(&mut closure);
            assert!(!z_internal_closure_query_check(&closure));
            let context = core::ptr::addr_of_mut!(seen).cast::<c_void>();
            assert_eq!(
                z_closure_query(&mut closure, Some(call), Some(drop), context),
                Z_OK
            );
            assert!(z_internal_closure_query_check(&closure));
            z_closure_query_take(&mut taken, z_closure_query_move(&mut closure));
            assert!(!z_internal_closure_query_check(&closure));
            z_closure_query_call(z_closure_query_loan(&taken), core::ptr::null_mut());
            z_closure_query_drop(z_closure_query_move(&mut closure));
            z_closure_query_drop(z_closure_query_move(&mut taken));
        }
        assert_eq!((seen.calls, seen.drops), (1, 1));
    }

    /// Every reader answers a query pointer that names none as none: no key, payload, attachment,
    /// encoding or source, empty parameters, and the replies on the query's key alone.
    fn reads_as_none(query: *const z_loaned_query_t) {
        // SAFETY: the caller's: `query` names no query of this build, which no reader reads through.
        unsafe {
            assert!(z_query_keyexpr(query).is_null());
            assert!(z_query_payload(query).is_null());
            assert!(z_query_attachment(query).is_null());
            assert!(z_query_encoding(query).is_null());
            assert!(z_query_source_info(query).is_null());
            assert_eq!(
                z_query_accepts_replies(query),
                Z_REPLY_KEYEXPR_MATCHING_QUERY
            );
            let mut parameters = z_view_string_t {
                _start: b"x".as_ptr(),
                _len: 1,
                _pad: [0; 2],
            };
            z_query_parameters(query, &mut parameters);
            assert!(parameters._start.is_null());
            assert_eq!(parameters._len, 0);
        }
    }

    /// A null query is none to every reader, in a build without queryables as in one with them.
    /// Turned red by a reader such a build leaves out, or by one that reads through a null query.
    #[test]
    fn a_null_query_reads_as_none_in_every_build() {
        reads_as_none(core::ptr::null());
    }

    /// In a build without queryables a pointer a program hands a reader names no query, whatever
    /// it points at, as nothing there makes one. Turned red by a reader of that build that answers
    /// anything but none.
    #[cfg(not(feature = "queryable"))]
    #[test]
    fn any_query_reads_as_none_in_a_build_without_queryables() {
        let bytes = [0xA5_u8; 64];
        reads_as_none(bytes.as_ptr().cast::<z_loaned_query_t>());
    }
}
