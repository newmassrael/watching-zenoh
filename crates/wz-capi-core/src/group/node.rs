// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A group a router node holds for the program that opened it.
//!
//! The registry joins one wz group for each face it holds and one for its local plane, and the
//! aggregate ([`GroupAggregate`]) takes their union, because each of those sessions sees only the
//! members its own link reaches. A node is one data plane: what it publishes reaches every face
//! and its own hosted subscribers, and what its faces publish reaches its hosted subscriber. So a
//! node joins ONE copy, over the port's engine (`wz_capi_port::SessionApi`, which the node is), as
//! any host that is one data plane joins one ([`HostedGroup`]), and the aggregate is the same one
//! with one source in its union.

use std::sync::Arc;

use wz_ext_pubsub::group::{GroupAggregate, HostedGroup};
use wz_session_core::group_membership::Member;

use crate::drive::RouterState;

/// Why a node could not join a group: an id that may not join, or a declaration the node refused.
pub use wz_ext_pubsub::group::HostedGroupError as NodeGroupError;

/// A group joined on a node: the member, the copy the node holds and the aggregate the C program
/// reads. Dropping it leaves the group.
pub struct NodeGroup(HostedGroup<Arc<wz_capi_port::PortEngine>>);

impl NodeGroup {
    /// Join `gid` as `member` on `node`, its events at `priority` ([`HostedGroup::join`]).
    pub fn join(
        node: &Arc<RouterState>,
        gid: String,
        member: Member,
        priority: wz_runtime_tokio::qos::Priority,
    ) -> Result<Self, NodeGroupError> {
        HostedGroup::join(node.as_engine(), gid, member, priority).map(Self)
    }

    /// The aggregate the C program reads the view, the leader and the events from.
    pub fn aggregate(&self) -> &Arc<GroupAggregate> {
        self.0.aggregate()
    }
}
