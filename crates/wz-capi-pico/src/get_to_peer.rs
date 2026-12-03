// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_get_to_peer`: a get addressed to one node by its zenoh id (policy `targeted-query`).
//!
//! A door wz has and zenoh-pico does not, so it is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers). It takes what `z_get` takes and the id of
//! the node the get is for, and asks it on the one link that reaches that node: not on any other
//! link, not of the session's own queryables, not of a multicast group. A node the session has no
//! link to is not asked and the get is not widened to the others; it completes with no reply.
//! The id names a node, not a link or a queryable (`wz_session_core::peer_target`).
//!
//! The policy is the session's, as its open resolved it, and off unless the build states it
//! (`WZ_POLICY_TARGETED_QUERY`). Off, the door refuses with `ZEXT_ERR_POLICY_OFF` and sends
//! nothing, as the zenoh-c ABI's `wz_capi_c_get_ext` refuses a target; an id of no bytes is
//! `Z_ERR_INVALID`. On, both engines ask the one link: the tokio engine's fan and the cooperative
//! engine's walk of its faces, whose `get-to-peer` this feature selects; an engine that cannot
//! address a get to one node answers `ZEXT_ERR_UNSUPPORTED` and asks no link. The callback and the
//! moved parts of the options are consumed on every path, a refusal included, as `z_get` consumes
//! them; on a refusal the callback's `drop(context)` runs before the door returns, which is the
//! get reported over with no reply.

#[cfg(feature = "get-to-peer")]
use core::ffi::c_char;

#[cfg(feature = "get-to-peer")]
use wz_session_core::peer_target::{self, PeerTargetError};
#[cfg(any(
    feature = "get-to-peer",
    all(
        feature = "query",
        any(
            feature = "e2e-sender",
            feature = "e2e-receiver",
            feature = "e2e-supervision",
            feature = "instance-key",
            feature = "message-catalog",
            feature = "replay-cache"
        )
    )
))]
use wz_session_core::policy::SessionPolicy;
use wz_session_core::policy::TargetedQuery;
use wz_session_core::policy_binding::PolicyValue;

#[cfg(feature = "get-to-peer")]
use crate::abi::z_loaned_keyexpr_t;
#[cfg(feature = "get-to-peer")]
use crate::get::{get_door, z_get_options_t, z_moved_closure_reply_t, GetFrom};
#[cfg(feature = "get-to-peer")]
use crate::prelude::Vec;
#[cfg(feature = "get-to-peer")]
use crate::result::{ZResult, ZEXT_ERR_POLICY_OFF, Z_ERR_INVALID, Z_ERR_NULL};
#[cfg(feature = "get-to-peer")]
use crate::session::z_loaned_session_t;
#[cfg(feature = "get-to-peer")]
use crate::zid::{z_id_t, Z_ID_SIZE};

/// The bytes a link names its node by: the id with its trailing zero bytes cut, as the wire
/// carries it and a face records it, so a padded `z_id_t` and a short wire id match. An id of no
/// non-zero byte has none.
#[cfg(feature = "get-to-peer")]
fn wire_bytes(id: &[u8; Z_ID_SIZE]) -> Vec<u8> {
    let mut bytes = id.as_slice();
    while let [kept @ .., 0] = bytes {
        bytes = kept;
    }
    bytes.to_vec()
}

/// Whether the build's domain allows the `targeted-query` policy on: whether any session's
/// snapshot can admit a target. A build that allows only off keeps neither the read of the
/// snapshot nor the addressed path of a get (`get::issue_get`).
pub(crate) const TARGETED_IN_DOMAIN: bool =
    <TargetedQuery as PolicyValue>::DOMAIN.contains_index(TargetedQuery::On as usize);

/// Whether `policy`, the snapshot of the session a get is asked on, admits a target.
#[cfg(any(
    feature = "get-to-peer",
    all(
        feature = "query",
        any(
            feature = "e2e-sender",
            feature = "e2e-receiver",
            feature = "e2e-supervision",
            feature = "instance-key",
            feature = "message-catalog",
            feature = "replay-cache"
        )
    )
))]
pub(crate) fn targeted_by(policy: &SessionPolicy) -> bool {
    TARGETED_IN_DOMAIN && policy.targeted_query()
}

/// The node `peer` names, admitted by a session whose `targeted-query` policy is `enabled`, or
/// the code the door answers: `Z_ERR_NULL` for no id, `ZEXT_ERR_POLICY_OFF` with the policy
/// off, `Z_ERR_INVALID` for an id that names no node.
#[cfg(feature = "get-to-peer")]
fn addressed(peer: Option<&z_id_t>, enabled: bool) -> Result<Option<Vec<u8>>, ZResult> {
    let Some(peer) = peer else {
        return Err(Z_ERR_NULL);
    };
    let zid = wire_bytes(&peer.id);
    match peer_target::admit(Some(&zid), enabled) {
        Ok(()) => Ok(Some(zid)),
        Err(PeerTargetError::PolicyOff) => Err(ZEXT_ERR_POLICY_OFF),
        Err(PeerTargetError::Empty | PeerTargetError::TooLong(_)) => Err(Z_ERR_INVALID),
    }
}

/// The node `peer` names, admitted by the `targeted-query` policy of the session `zs` names, or
/// the code the door answers: [`addressed`]'s, and `Z_ERR_NULL` for no session, as `z_get`
/// answers a null session. One reading for every door that addresses a get.
///
/// # Safety
/// `zs` is null or a live loan.
#[cfg(feature = "get-to-peer")]
pub(crate) unsafe fn target_of(
    zs: *const z_loaned_session_t,
    peer: Option<&z_id_t>,
) -> Result<Option<Vec<u8>>, ZResult> {
    // The target is admitted by the snapshot of the session it is asked on; with no session
    // there is no snapshot.
    match crate::session::session_handle(zs) {
        Some(handle) => addressed(peer, targeted_by(&handle.ext.policy)),
        None => Err(Z_ERR_NULL),
    }
}

/// `z_get`, addressed to the node `peer` names (see the module doc). `ZEXT_ERR_POLICY_OFF` on a
/// session whose `targeted-query` policy is off, `Z_ERR_INVALID` for an all-zero id, `Z_ERR_NULL`
/// for a null `peer` or session, and `ZEXT_ERR_UNSUPPORTED` from an engine that cannot address
/// a get; each sends nothing. Otherwise what `z_get` answers.
///
/// # Safety
/// As `z_get`; `peer` must be null or point to a readable `z_id_t`.
#[cfg(feature = "get-to-peer")]
#[no_mangle]
pub unsafe extern "C" fn zext_get_to_peer(
    zs: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    parameters: *const c_char,
    callback: *mut z_moved_closure_reply_t,
    options: *mut z_get_options_t,
    peer: *const z_id_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let len = crate::abi::c_str_len(parameters);
        let target = target_of(zs, peer.as_ref());
        get_door(
            GetFrom::Session {
                zs,
                keyexpr,
                options,
                addressed: target,
                links: crate::door_links::DoorLinks::NONE,
            },
            parameters,
            len,
            callback,
        )
    })
}

#[cfg(all(test, feature = "get-to-peer"))]
mod tests {
    use super::*;

    fn id(bytes: &[u8]) -> z_id_t {
        let mut id = [0u8; Z_ID_SIZE];
        id[..bytes.len()].copy_from_slice(bytes);
        z_id_t { id }
    }

    #[test]
    fn a_node_is_named_by_its_id_without_the_trailing_zero_bytes() {
        assert_eq!(
            wire_bytes(&id(&[0xc7, 0x00, 0x11]).id),
            vec![0xc7, 0x00, 0x11]
        );
        assert_eq!(wire_bytes(&id(&[0x5a; 16]).id), vec![0x5a; 16]);
        assert_eq!(wire_bytes(&id(&[]).id), Vec::<u8>::new());
    }

    #[test]
    fn a_target_is_admitted_only_with_the_policy_on_and_a_node_named() {
        let node = id(&[0xc7, 0xd1]);
        assert_eq!(addressed(Some(&node), true), Ok(Some(vec![0xc7, 0xd1])));
        assert_eq!(
            addressed(Some(&node), false),
            Err(ZEXT_ERR_POLICY_OFF),
            "with the policy off a node is refused by name, not asked"
        );
        assert_eq!(
            addressed(Some(&id(&[])), true),
            Err(Z_ERR_INVALID),
            "an all-zero id names no node"
        );
        assert_eq!(addressed(None, true), Err(Z_ERR_NULL));
        assert_eq!(addressed(None, false), Err(Z_ERR_NULL));
    }

    /// A target is admitted by the snapshot of the session it is asked on and not by the build:
    /// in a build that allows both values, the snapshot that selects `on` admits one and the one
    /// that selects `off` does not, whatever the build's default is.
    #[test]
    fn a_target_is_admitted_by_the_snapshot_of_its_session() {
        let mut on = SessionPolicy::defaults();
        let mut off = SessionPolicy::defaults();
        let on_allowed = on.select_targeted_query(TargetedQuery::On).is_ok();
        let off_allowed = off.select_targeted_query(TargetedQuery::Off).is_ok();
        assert_eq!(on_allowed, TARGETED_IN_DOMAIN, "the fold is the domain's");
        if on_allowed {
            assert!(targeted_by(&on), "a snapshot with the policy on admits");
        }
        if off_allowed {
            assert!(!targeted_by(&off), "a snapshot with the policy off refuses");
        }
    }
}
