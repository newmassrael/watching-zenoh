// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the node's own session writes under `write-filter-scope = off`: sent to every node a face
//! reaches, whatever that node declared.
//!
//! The policy is of a deployment whose nodes declare nothing, where a route found by declarations
//! reaches nobody. It says where the session's own puts, deletes and gets go and nothing of what
//! others send: a message a face brings is routed on by what was declared, as zenoh's router does.

use super::*;
use wz_session_core::policy::WriteFilterScope;

impl<T, F, L, C> OnTables<'_, T, F, L, C>
where
    T: std::ops::Deref<Target = Tables<F, L>>,
    F: FaceIo,
    L: RouterEngine,
    C: TablesHold<Tables<F, L>>,
{
    /// Whether what the node's own session writes goes to every node whatever it declared.
    pub(super) fn writes_to_every_node(&self) -> bool {
        self.policy.write_filter_scope() == WriteFilterScope::Off
    }

    /// The faces of `region` such a write goes to: every one, but in a region whose nodes pass a
    /// message on along a tree those the node's own tree goes on by, as the others would be sent
    /// it twice.
    fn every_face_of(&self, region: Region) -> Vec<FaceId> {
        let relayed = self
            .mesh_hat(region)
            .filter(|_| !self.tables.face_based(region))
            .map(|hat| hat.net.tree_children_of(&self.own_zid));
        self.tables
            .faces
            .of_tier(region)
            .filter(|(_, state)| {
                relayed.as_ref().is_none_or(|children| {
                    let peer = state.runtime.peer_zid;
                    peer.is_some_and(|peer| children.contains(&peer))
                })
            })
            .map(|(id, _)| id)
            .collect()
    }

    /// Send the session's own Push of `stamp` on `keyexpr` to every node: a client's face is sent
    /// it as a leaf is, a mesh's as what this node originates.
    pub(super) fn push_to_every_node(
        &self,
        egress: Egress,
        stamp: &ForwardStamp<'_, '_>,
        keyexpr: &str,
    ) {
        let mut carrier: Option<SharedCarrier<'_>> = None;
        for (region, _) in self.client_regions() {
            if self.tables.faces.of_tier(region).next().is_none() {
                continue;
            }
            if carrier.is_none() {
                let relay = stamp.for_relay(keyexpr, Rewrite::LEAF);
                carrier = relay.map(SharedCarrier::new);
            }
            let Some(carrier) = carrier.as_ref() else {
                return;
            };
            self.fan_out_tier_shared(
                region,
                egress.reliable,
                egress.priority,
                egress.express,
                carrier,
                |id, _| egress.held_back.admits(id),
            );
        }
        for region in self.mesh_regions_in_place() {
            let faces = self.every_face_of(region);
            if !faces.is_empty() {
                self.self_publish_into_tier(region, egress, stamp, keyexpr, &faces, |_| false);
            }
        }
    }

    /// Ask the session's own `request` on `keyexpr` of every node, each a branch of `fan`, and
    /// say how many it was sent to. The query's target is each node's to read among its own
    /// queryables: the node knows of none to choose between.
    pub(super) fn ask_every_node(
        &self,
        asked: &[FaceId],
        reliable: bool,
        request: &RequestOwned,
        keyexpr: &str,
        fan: &OpenQuery,
    ) -> usize {
        asked
            .iter()
            .map(|face| self.forward_request_to_face(*face, 0, reliable, request, keyexpr, fan))
            .sum()
    }

    /// Every face the session's own query is asked of under the policy, in no order.
    pub(super) fn every_face(&self) -> Vec<FaceId> {
        let clients = self.client_regions().map(|(region, _)| region);
        let regions = clients.chain(self.mesh_regions_in_place());
        regions
            .flat_map(|region| self.every_face_of(region))
            .collect()
    }
}
