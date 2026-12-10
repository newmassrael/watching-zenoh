// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_query_get_request_id`: the id of the REQUEST a query came in, as its sender wrote it on
//! the link the query came over.
//!
//! A door wz has and zenoh-pico does not, declared in `zext.h`. zenoh-pico keeps the id inside its
//! query (`_z_query_t`) as the correlator its replies go back under and lets no program read it,
//! so a queryable that logs or traces what it answers has nothing to match a capture of the link
//! by. Every query this ABI marshals already carries the id (`QueryRef::rid`) and whether the
//! session asked it of itself (`QueryRef::is_local`), on both engines, so the door adds no byte
//! to any object. Off by default (capability `query-request-id`), as zenoh-pico has no such door.

use wz_session_core::wire_id::RequestId;

use crate::query::z_loaned_query_t;
use crate::result::{ZResult, ZEXT_ERR_NOT_FOUND, Z_ERR_NULL, Z_OK};

/// The answer of the door to a query whose marshal was found (`Some`, with the id of the REQUEST
/// it came in, `None` for a query the session asked of itself) or not (`None`), written to `out`
/// on `Z_OK` alone.
fn answer(carried: Option<Option<RequestId>>, out: *mut u32) -> ZResult {
    // SAFETY: the caller's contract: `out` is null or writable.
    let (Some(carried), Some(out)) = (carried, unsafe { out.as_mut() }) else {
        return Z_ERR_NULL;
    };
    match carried {
        Some(id) => {
            *out = id;
            Z_OK
        }
        None => ZEXT_ERR_NOT_FOUND,
    }
}

/// The id of the REQUEST `query` came in, written to `out`: `Z_OK`; `ZEXT_ERR_NOT_FOUND` for a
/// query the session asked of itself, which came in no REQUEST, `out` left as it was;
/// `Z_ERR_NULL` for a null `query` or `out`. A query kept past its callback keeps it. The id is
/// unique among the requests its sender has open on that link and no further, so a program that
/// keys on it keys on the link too (`zext_query_get_link_peer`).
///
/// # Safety
/// `query` is null or a loaned query of this library; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_query_get_request_id(
    query: *const z_loaned_query_t,
    out: *mut u32,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's: a loaned query of this library or null.
        let carried =
            unsafe { crate::query::query_marshal(query) }.map(|marshal| marshal.request_id());
        answer(carried, out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A query's id is written as the REQUEST carried it; every other answer leaves `out` as it
    /// was. Turned red by a local query answered with the session's own id, or by a refusal that
    /// writes `out`.
    #[test]
    fn each_answer_is_the_code_the_header_states() {
        let mut out = 0xEEEE_EEEE;
        assert_eq!(answer(Some(Some(0x0102_0304)), &mut out), Z_OK);
        assert_eq!(out, 0x0102_0304);

        let mut out = 0xEEEE_EEEE;
        assert_eq!(
            answer(Some(None), &mut out),
            ZEXT_ERR_NOT_FOUND,
            "a query of its own"
        );
        assert_eq!(out, 0xEEEE_EEEE);
        assert_eq!(answer(None, &mut out), Z_ERR_NULL, "no query");
        assert_eq!(out, 0xEEEE_EEEE);
        assert_eq!(
            answer(Some(Some(7)), core::ptr::null_mut()),
            Z_ERR_NULL,
            "no out"
        );
    }

    /// The door reads a null query as none.
    #[test]
    fn a_null_query_is_refused_as_null() {
        let mut out = 0u32;
        // SAFETY: a null query, and an `out` of this frame.
        assert_eq!(
            unsafe { zext_query_get_request_id(core::ptr::null(), &mut out) },
            Z_ERR_NULL
        );
    }
}
