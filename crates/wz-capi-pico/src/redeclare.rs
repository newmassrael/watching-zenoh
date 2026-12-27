// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_session_redeclare`: tell the peers of a session everything it holds again.
//!
//! A door wz has and zenoh-pico does not, so it is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers), and part of the unstable surface: a
//! build without `unstable-api` carries none of it.
//!
//! A session tells a peer what it declared (its subscriptions, queryables, tokens and interests)
//! when the link to that peer comes up. A program that holds that a peer lost some of it (the
//! peer restarted behind a link that did not drop, or the program's own watch of the peer's
//! declarations says so) asks for the same telling again, over every link that is up, at the pace
//! the session states. Nothing the session holds changes: the entities keep their ids and their
//! routes, and the peer reads declarations it may already hold, which upstream's receive path
//! takes as the same declaration again.
//!
//! The same telling narrows to one entity (`zext_subscriber_redeclare`,
//! `zext_queryable_redeclare`, `zext_liveliness_token_redeclare`): the peer of every link that is
//! up and that the entity's links admit is told that entity's declaration again, under its id, for
//! a program that holds that a peer lost one entity rather than all of them.

use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_ERR_ENTITY_UNKNOWN, Z_ERR_NULL, Z_ERR_SESSION_CLOSED,
};
use crate::session::{session_handle, z_loaned_session_t};

/// The result code of a redeclare: the count of links whose peer is told again, or why none.
pub(crate) fn result_of(told: Result<usize, wz_capi_port::RedeclareRefusal>) -> ZResult {
    match told {
        Ok(links) => ZResult::try_from(links).unwrap_or(ZResult::MAX),
        Err(wz_capi_port::RedeclareRefusal::Closed) => Z_ERR_SESSION_CLOSED,
        Err(wz_capi_port::RedeclareRefusal::Unsupported) => ZEXT_ERR_UNSUPPORTED,
        Err(wz_capi_port::RedeclareRefusal::Undeclared) => Z_ERR_ENTITY_UNKNOWN,
    }
}

/// Tell the peers the declaration of the entity whose block `loaned` is again: one body for the
/// three kinds, each block holding the entity's handle (`crate::entity_handle::EntityHandle`).
/// `Z_ERR_NULL` for a null block, `Z_ERR_ENTITY_UNKNOWN` for one whose entity was undeclared
/// through its handle, and `Z_ERR_SESSION_CLOSED` for one whose session is gone.
///
/// # Safety
/// `loaned` is null or a live loaned subscriber, queryable or liveliness token of this library.
#[inline(never)]
unsafe fn redeclare_entity(loaned: *const core::ffi::c_void) -> ZResult {
    // SAFETY: the caller's.
    let Some(handle) = (unsafe { crate::entity_handle::entity_of(loaned) }) else {
        return crate::abi::vacant_code(loaned, Z_ERR_ENTITY_UNKNOWN);
    };
    let Some(engine) = handle.engine() else {
        return crate::result::Z_ERR_SESSION_CLOSED;
    };
    let told = wz_capi_port::SessionApi::redeclare_entity(&*engine, handle.row());
    crate::session::shut_or(&engine, result_of(told))
}

/// Tell the peer of every link of the subscriber's session that is up, and that the subscriber's
/// links admit, its declaration again, under its id. The number of links told (0 when none is
/// up), `Z_ERR_ENTITY_UNKNOWN` for a subscriber whose declaration no longer stands, and the codes of
/// [`zext_session_redeclare`] otherwise.
///
/// # Safety
/// `subscriber` is null or a live loaned subscriber of this library.
#[no_mangle]
pub unsafe extern "C" fn zext_subscriber_redeclare(
    subscriber: *const crate::pubsub::z_loaned_subscriber_t,
) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe { redeclare_entity(subscriber.cast()) })
}

/// [`zext_subscriber_redeclare`] for a queryable.
///
/// # Safety
/// `queryable` is null or a live loaned queryable of this library.
#[cfg(feature = "queryable")]
#[no_mangle]
pub unsafe extern "C" fn zext_queryable_redeclare(
    queryable: *const crate::query::z_loaned_queryable_t,
) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe { redeclare_entity(queryable.cast()) })
}

/// [`zext_subscriber_redeclare`] for a liveliness token.
///
/// # Safety
/// `token` is null or a live loaned liveliness token of this library.
#[cfg(feature = "liveliness")]
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_token_redeclare(
    token: *const crate::liveliness::z_loaned_liveliness_token_t,
) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe { redeclare_entity(token.cast()) })
}

/// Tell the peer of every link of `session` that is up everything the session holds again.
/// The number of links told (0 when none is up), `Z_ERR_SESSION_CLOSED` for a closed session,
/// `ZEXT_ERR_UNSUPPORTED` for a session whose engine keeps no record of its declarations, and
/// `Z_ERR_NULL` for a null session.
///
/// # Safety
/// `session` is a loaned session of this library, or null.
#[no_mangle]
pub unsafe extern "C" fn zext_session_redeclare(session: *const z_loaned_session_t) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        let engine = crate::session::engine_ref(handle);
        let told = wz_capi_port::SessionApi::redeclare(engine);
        crate::session::shut_or(engine, result_of(told))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A null session is refused before anything is read.
    #[test]
    fn a_null_session_is_refused() {
        // SAFETY: null is the case the door handles itself.
        assert_eq!(
            unsafe { zext_session_redeclare(core::ptr::null()) },
            Z_ERR_NULL
        );
    }

    /// Each answer of an engine has its own code, and a count of links is the count.
    #[test]
    fn each_answer_of_the_engine_has_its_code() {
        use wz_capi_port::RedeclareRefusal;
        assert_eq!(result_of(Ok(0)), 0);
        assert_eq!(result_of(Ok(3)), 3);
        assert_eq!(
            result_of(Err(RedeclareRefusal::Closed)),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            result_of(Err(RedeclareRefusal::Unsupported)),
            ZEXT_ERR_UNSUPPORTED
        );
        assert_eq!(
            result_of(Err(RedeclareRefusal::Undeclared)),
            Z_ERR_ENTITY_UNKNOWN
        );
    }

    /// The loan of an entity its undeclaration left vacant is an entity whose declaration no
    /// longer stands, for each kind. Turned red by a vacant block answered as a null one.
    #[test]
    fn an_undeclared_entity_is_unknown() {
        // SAFETY: a block of zero bits is what an undeclaration leaves.
        unsafe {
            let subscriber: crate::z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                zext_subscriber_redeclare(crate::z_subscriber_loan(&subscriber)),
                Z_ERR_ENTITY_UNKNOWN
            );
            #[cfg(feature = "queryable")]
            {
                let queryable: crate::z_owned_queryable_t = core::mem::zeroed();
                assert_eq!(
                    zext_queryable_redeclare(crate::z_queryable_loan(&queryable)),
                    Z_ERR_ENTITY_UNKNOWN
                );
            }
            #[cfg(feature = "liveliness")]
            {
                let token: crate::liveliness::z_owned_liveliness_token_t = core::mem::zeroed();
                assert_eq!(
                    zext_liveliness_token_redeclare(crate::liveliness::z_liveliness_token_loan(
                        &token
                    )),
                    Z_ERR_ENTITY_UNKNOWN
                );
            }
        }
    }

    /// A null entity of each kind is refused before anything is read.
    #[test]
    fn a_null_entity_is_refused() {
        // SAFETY: null is the case each door handles itself.
        unsafe {
            assert_eq!(zext_subscriber_redeclare(core::ptr::null()), Z_ERR_NULL);
            #[cfg(feature = "queryable")]
            assert_eq!(zext_queryable_redeclare(core::ptr::null()), Z_ERR_NULL);
            #[cfg(feature = "liveliness")]
            assert_eq!(
                zext_liveliness_token_redeclare(core::ptr::null()),
                Z_ERR_NULL
            );
        }
    }
}
