// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The queryables of a session's history caches, from C (`zext.h`).
//!
//! An advanced publisher's cache and a replay publisher's answer through a queryable of their
//! own, a row of the session's queryables. A build that states `MAX_HISTORY_QUERYABLES` keeps
//! that many rows for them at each open, beside `MAX_QUERYABLES`: a cache's queryable takes one
//! while the session's share of them has one free, and otherwise a row of `MAX_QUERYABLES`, as
//! every cache's does where none is kept; an application's queryable never takes one. The share
//! is every kept row at the open; the door states it after the open, within the kept rows.

#[cfg(feature = "engine-tokio")]
use crate::result::ZEXT_ERR_UNSUPPORTED;
use crate::result::{ZResult, Z_ERR_NULL};
#[cfg(not(feature = "engine-tokio"))]
use crate::result::{Z_EINVAL, Z_ERR_SESSION_CLOSED, Z_OK};
use crate::session::{session_handle, z_loaned_session_t};
#[cfg(not(feature = "engine-tokio"))]
use wz_capi_coop::HistoryShareRefused;

/// State how many of the rows `session`'s open kept for history caches the caches take from now
/// on, `share` of them. A lower share keeps the caches declared; the next cache past it takes a
/// row of `MAX_QUERYABLES`, as an application's queryable does, and the kept rows it no longer
/// covers stay out of an application's reach. `Z_OK`; `Z_ERR_NULL` for a NULL session;
/// `Z_EINVAL` for a share past the rows kept, with nothing changed; `Z_ERR_SESSION_CLOSED` for a
/// closed session; `ZEXT_ERR_UNSUPPORTED` on the tokio engine, which keeps no row for caches.
///
/// # Safety
/// `session` is a loaned session of this library, or null.
#[no_mangle]
pub unsafe extern "C" fn zext_session_set_history_queryables(
    session: *const z_loaned_session_t,
    share: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        #[cfg(feature = "engine-tokio")]
        {
            let _ = (handle, share);
            ZEXT_ERR_UNSUPPORTED
        }
        #[cfg(not(feature = "engine-tokio"))]
        match handle.drive.share_history_queryables(share) {
            Ok(()) => Z_OK,
            Err(HistoryShareRefused::PastKept { .. }) => Z_EINVAL,
            Err(HistoryShareRefused::Closed) => Z_ERR_SESSION_CLOSED,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A NULL session is refused before anything is read. Turned red by a door that reads the
    /// session before it checks it.
    #[test]
    fn a_null_session_is_refused() {
        // SAFETY: a null session is the door's own refused case.
        assert_eq!(
            unsafe { zext_session_set_history_queryables(core::ptr::null(), 0) },
            Z_ERR_NULL
        );
    }
}
