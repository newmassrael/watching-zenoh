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

use crate::entity_handle::{tell_entity, told_code};
use crate::result::{ZResult, Z_ERR_NULL};
use crate::session::{session_handle, z_loaned_session_t, EngineHold};
use wz_capi_port::{EntityRow, RedeclareRefusal};

/// What the three entity doors ask of the engine (`crate::entity_handle::tell_entity`, one body
/// for the three kinds and the door that tells one ahead): the entity told again.
fn told_again(engine: &EngineHold, row: EntityRow) -> Result<usize, RedeclareRefusal> {
    wz_capi_port::SessionApi::redeclare_entity(&**engine, row)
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
    crate::ffi::guarded(|| unsafe { tell_entity(subscriber.cast(), told_again) })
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
    crate::ffi::guarded(|| unsafe { tell_entity(queryable.cast(), told_again) })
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
    crate::ffi::guarded(|| unsafe { tell_entity(token.cast(), told_again) })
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
        told_code(wz_capi_port::SessionApi::redeclare(
            crate::session::engine_ref(handle),
        ))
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
        use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_ERR_ENTITY_UNKNOWN, Z_ERR_SESSION_CLOSED};
        assert_eq!(told_code(Ok(0)), 0);
        assert_eq!(told_code(Ok(3)), 3);
        assert_eq!(
            told_code(Err(RedeclareRefusal::Closed)),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            told_code(Err(RedeclareRefusal::Unsupported)),
            ZEXT_ERR_UNSUPPORTED
        );
        assert_eq!(
            told_code(Err(RedeclareRefusal::Undeclared)),
            Z_ERR_ENTITY_UNKNOWN
        );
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
