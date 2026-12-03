// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_sample_get_link_peer`, `zext_query_get_link_peer`, `zext_reply_get_link_peer`: the node at the far
//! end of the link a message came over, as the link's handshake named it.
//!
//! Doors wz has and zenoh-pico does not, declared in `zext.h`. zenoh-pico's sample carries the
//! zid of its source only where the publisher stated it (`z_sample_source_info`), and a routed
//! message's source is not the node its link reaches; which link a message came over is said
//! nowhere. The engine that hands a message out knows the face it read it off and states the
//! face's peer on the message's view (`wz_session_core::link_peer`); the sample, the query and
//! the reply this ABI marshals keep it, and a clone keeps it with the rest.
//!
//! Off by default (capability `link-peer`): each message's view then keeps no room for it, so a
//! build that does not name it keeps zenoh-pico's object sizes. The cooperative engine names the
//! peer in the form that reads each record off its face; the form that hands messages out of the
//! session's round (`wz_capi_coop::LINK_PEER_CARRIED`) and the tokio engine, whose path of the C
//! library is to be removed (`docs/c-abi-engine-and-memory.md`, P5), answer the doors
//! `ZEXT_ERR_UNSUPPORTED`.

use wz_session_core::session_zid::SessionZid;

use crate::pubsub::z_loaned_sample_t;
use crate::result::{ZResult, ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_ERR_NULL, Z_OK};
use crate::zid::z_id_t;

/// Whether this build's engine names the node at the far end of each message's link.
#[cfg(not(feature = "engine-tokio"))]
pub(crate) const CARRIED: bool = wz_capi_coop::LINK_PEER_CARRIED;
/// Whether this build's engine names the node at the far end of each message's link.
#[cfg(feature = "engine-tokio")]
pub(crate) const CARRIED: bool = false;

/// The answer of a door to a message whose marshal was found (`Some`, with what the message
/// carried) or not (`None`), written to `out` on `Z_OK` alone: `Z_ERR_NULL` for no message or no
/// `out`, `ZEXT_ERR_UNSUPPORTED` from an engine that names no link's peer, `ZEXT_ERR_NOT_FOUND` for
/// a message that came over no link or whose link named no node.
fn answer(carried: Option<Option<SessionZid>>, out: *mut z_id_t, engine_names: bool) -> ZResult {
    // SAFETY: the caller's contract: `out` is null or writable.
    let (Some(carried), Some(out)) = (carried, unsafe { out.as_mut() }) else {
        return Z_ERR_NULL;
    };
    if !engine_names {
        return ZEXT_ERR_UNSUPPORTED;
    }
    match carried {
        Some(zid) => {
            *out = z_id_t::from_wire(zid.as_slice());
            Z_OK
        }
        None => ZEXT_ERR_NOT_FOUND,
    }
}

/// The node at the far end of the link `sample` came over, written to `out`: `Z_OK`;
/// `ZEXT_ERR_NOT_FOUND` for a sample of the session's own, one the program made, one recovered from a
/// cache and one whose link named no node, a group's among them, `out` left as it was;
/// `ZEXT_ERR_UNSUPPORTED` from an engine that names none; `Z_ERR_NULL` for a null `sample` or
/// `out`.
///
/// # Safety
/// `sample` is null or a loaned sample of this library; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_sample_get_link_peer(
    sample: *const z_loaned_sample_t,
    out: *mut z_id_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let carried = crate::pubsub::sample_marshal(sample).map(|marshal| marshal.link_peer());
        answer(carried, out, CARRIED)
    })
}

/// [`zext_sample_get_link_peer`] for a query a queryable was handed, or kept: `ZEXT_ERR_NOT_FOUND` for
/// a query of the session's own.
///
/// # Safety
/// `query` is null or a loaned query of this library; `out` is null or writable.
#[cfg(feature = "queryable")]
#[no_mangle]
pub unsafe extern "C" fn zext_query_get_link_peer(
    query: *const crate::query::z_loaned_query_t,
    out: *mut z_id_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let carried = crate::query::query_marshal(query).map(|marshal| marshal.link_peer());
        answer(carried, out, CARRIED)
    })
}

/// [`zext_sample_get_link_peer`] for a reply a get was handed, or kept, on either arm:
/// `ZEXT_ERR_NOT_FOUND` for a reply of the session's own queryable.
///
/// # Safety
/// `reply` is null or a loaned reply of this library; `out` is null or writable.
#[cfg(feature = "query")]
#[no_mangle]
pub unsafe extern "C" fn zext_reply_get_link_peer(
    reply: *const crate::get::z_loaned_reply_t,
    out: *mut z_id_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let carried = crate::get::reply_marshal(reply).map(|marshal| marshal.link_peer());
        answer(carried, out, CARRIED)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> SessionZid {
        SessionZid::new(&[0xc7, 0x00, 0x11]).expect("a zid")
    }

    /// A node the message carried is written as `z_id_t` lays it out, zero past its bytes; every
    /// other answer leaves `out` as it was. Turned red by a refusal that writes `out`, or by
    /// one mapped to another code, which a program reads as another case.
    #[test]
    fn each_answer_is_the_code_the_header_states() {
        let untouched = z_id_t { id: [0xee; 16] };
        let mut out = untouched;
        assert_eq!(answer(Some(Some(node())), &mut out, true), Z_OK);
        let mut expected = [0u8; 16];
        expected[..3].copy_from_slice(&[0xc7, 0x00, 0x11]);
        assert_eq!(out.id, expected);

        let mut out = untouched;
        assert_eq!(
            answer(Some(None), &mut out, true),
            ZEXT_ERR_NOT_FOUND,
            "a message of no link"
        );
        assert_eq!(out.id, untouched.id);
        assert_eq!(
            answer(Some(Some(node())), &mut out, false),
            ZEXT_ERR_UNSUPPORTED,
            "an engine that names no link's peer"
        );
        assert_eq!(out.id, untouched.id);
        assert_eq!(answer(None, &mut out, true), Z_ERR_NULL, "no message");
        assert_eq!(out.id, untouched.id);
        assert_eq!(
            answer(Some(Some(node())), core::ptr::null_mut(), true),
            Z_ERR_NULL,
            "no out"
        );
    }

    /// The doors read a null message as none.
    #[test]
    fn a_null_message_is_refused_as_null() {
        let mut out = z_id_t { id: [0; 16] };
        // SAFETY: a null sample, and an `out` of this frame.
        assert_eq!(
            unsafe { zext_sample_get_link_peer(core::ptr::null(), &mut out) },
            Z_ERR_NULL
        );
        #[cfg(feature = "queryable")]
        // SAFETY: as above, for a query.
        assert_eq!(
            unsafe { zext_query_get_link_peer(core::ptr::null(), &mut out) },
            Z_ERR_NULL
        );
        #[cfg(feature = "query")]
        // SAFETY: as above, for a reply.
        assert_eq!(
            unsafe { zext_reply_get_link_peer(core::ptr::null(), &mut out) },
            Z_ERR_NULL
        );
    }

    // The tokio engine names no link's peer, so its messages are answered unsupported rather than
    // as messages of no link.
    #[cfg(feature = "engine-tokio")]
    const _: () = assert!(!CARRIED);
}
