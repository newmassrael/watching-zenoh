// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The node a get is addressed to by its zenoh id (policy `targeted-query`): what `zext_get`'s
//! and `zext_liveliness_get`'s `destination` name (`crate::get_end`), in a build with `get-to-peer`.
//!
//! A get addressed to a node is asked on the one link that reaches that node: not on any other
//! link, not of the session's own queryables, not of a multicast group. A node the session has no
//! link to is not asked and the get is not widened to the others; it completes with no reply,
//! unless the options name the groups' fallback (`ZEXT_GET_FALLBACK_GROUP`): then each multicast
//! group whose members include the node is asked, and that member's replies and Final alone are
//! taken (`wz_session_core::peer_target::NodeFallback`).
//! The id names a node, not a link or a queryable (`wz_session_core::peer_target`).
//!
//! A liveliness get is addressed the same way (`zext_liveliness_get`'s `destination`): the tokens
//! of that node alone are handed, the session's own where it names the session, and it has no
//! fallback, a group being asked for none.
//!
//! The policy is the session's, as its open resolved it, and off unless the build states it
//! (`WZ_POLICY_TARGETED_QUERY`). Off, the door refuses with `ZEXT_ERR_POLICY_OFF` and sends
//! nothing, as the zenoh-c ABI's `wz_capi_c_get_ext` refuses a target; an id of no bytes is
//! `Z_EINVAL`. On, both engines ask the one link: the tokio engine's fan and the cooperative
//! engine's walk of its faces, whose `get-to-peer` this feature selects; an engine that cannot
//! address a get to one node answers `ZEXT_ERR_UNSUPPORTED` and asks no link. The callback and the
//! moved parts of the options are consumed on every path, a refusal included, as `z_get` consumes
//! them; on a refusal the callback's `drop(context)` runs before the door returns, which is the
//! get reported over with no reply.

#[cfg(feature = "get-to-peer")]
use wz_session_core::peer_target::{self, PeerTargetError, TargetPolicy};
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
            feature = "replay-cache",
            feature = "transfer-endpoint"
        )
    )
))]
use wz_session_core::policy::SessionPolicy;
use wz_session_core::policy::TargetedQuery;
use wz_session_core::policy_binding::PolicyValue;

#[cfg(feature = "get-to-peer")]
use crate::result::{ZResult, ZEXT_ERR_POLICY_OFF, Z_EINVAL, Z_ERR_NULL};
#[cfg(feature = "get-to-peer")]
use crate::session::z_loaned_session_t;
#[cfg(feature = "get-to-peer")]
use crate::zid::{z_id_t, Z_ID_SIZE};
#[cfg(feature = "get-to-peer")]
use wz_session_core::session_zid::SessionZid;

/// The bytes a link names its node by: the id with its trailing zero bytes cut, as the wire
/// carries it and a face records it, so a padded `z_id_t` and a short wire id match. An id of no
/// non-zero byte has none.
#[cfg(feature = "get-to-peer")]
fn wire_bytes(id: &[u8; Z_ID_SIZE]) -> &[u8] {
    let mut bytes = id.as_slice();
    while let [kept @ .., 0] = bytes {
        bytes = kept;
    }
    bytes
}

/// Whether the build's domain allows the `targeted-query` policy on: whether any session's
/// snapshot can admit a target. A build that allows only off keeps neither the read of the
/// snapshot nor the addressed path of a get (`get::query_request`).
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
            feature = "replay-cache",
            feature = "transfer-endpoint"
        )
    )
))]
pub(crate) fn targeted_by(policy: &SessionPolicy) -> bool {
    TARGETED_IN_DOMAIN && policy.targeted_query()
}

/// The node `peer` names, admitted by a session whose `targeted-query` policy is `enabled`, or
/// the code the door answers: `Z_ERR_NULL` for no id, `ZEXT_ERR_POLICY_OFF` with the policy
/// off, `Z_EINVAL` for an id that names no node.
#[cfg(feature = "get-to-peer")]
fn addressed(peer: Option<&z_id_t>, enabled: bool) -> Result<Option<SessionZid>, ZResult> {
    let Some(peer) = peer else {
        return Err(Z_ERR_NULL);
    };
    let zid = wire_bytes(&peer.id);
    match peer_target::admit(Some(zid), enabled, TargetPolicy::Query) {
        // Cut at its last non-zero byte, an id of any byte is not all zero: a zid.
        Ok(()) => SessionZid::new(zid).map(Some).map_err(|_| Z_EINVAL),
        Err(PeerTargetError::PolicyOff(_)) => Err(ZEXT_ERR_POLICY_OFF),
        Err(PeerTargetError::Empty | PeerTargetError::TooLong(_)) => Err(Z_EINVAL),
    }
}

/// The node `peer` names, admitted by the `targeted-query` policy of the session `zs` names, or
/// the code the door answers: [`addressed`]'s, and `Z_ERR_NULL` for no session, as `z_get`
/// answers a null session.
///
/// # Safety
/// `zs` is null or a live loan.
#[cfg(feature = "get-to-peer")]
pub(crate) unsafe fn target_of(
    zs: *const z_loaned_session_t,
    peer: Option<&z_id_t>,
) -> Result<Option<SessionZid>, ZResult> {
    // The target is admitted by the snapshot of the session it is asked on; with no session
    // there is no snapshot.
    match crate::session::session_handle(zs) {
        Some(handle) => addressed(peer, targeted_by(&handle.ext.policy)),
        None => Err(Z_ERR_NULL),
    }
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
        assert_eq!(wire_bytes(&id(&[0xc7, 0x00, 0x11]).id), [0xc7, 0x00, 0x11]);
        assert_eq!(wire_bytes(&id(&[0x5a; 16]).id), [0x5a; 16]);
        assert!(wire_bytes(&id(&[]).id).is_empty());
    }

    #[test]
    fn a_target_is_admitted_only_with_the_policy_on_and_a_node_named() {
        let node = id(&[0xc7, 0xd1]);
        assert_eq!(
            addressed(Some(&node), true),
            Ok(Some(SessionZid::from([0xc7, 0xd1])))
        );
        assert_eq!(
            addressed(Some(&node), false),
            Err(ZEXT_ERR_POLICY_OFF),
            "with the policy off a node is refused by name, not asked"
        );
        assert_eq!(
            addressed(Some(&id(&[])), true),
            Err(Z_EINVAL),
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
