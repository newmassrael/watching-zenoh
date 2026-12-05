// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tokio engine's side of the router's inbound seam: its accept loop calls the router through
//! [`FaceForwarder`], and this adapter builds the face the router sends through ([`TokioFace`])
//! from the session the loop holds and hands each call to [`RouterInbound`]. What the seam leaves
//! to the engine (the group faces' ingress, the authentication the sessions are opened with, the
//! report of a stopped loop) is answered here.

use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "router-multicast-faces")]
use wz_session_core::driver_loop::MulticastPeerId;
use wz_session_core::driver_loop::{EventSink, IterationEvent};
#[cfg(feature = "router-multicast-faces")]
use wz_session_core::qos::Priority;
use wz_session_core::region_partition::SouthPartition;
#[cfg(feature = "router-multicast-faces")]
use wz_session_core::wire::{PushOwned, RequestOwned};

use wz_router_core::router_inbound::RouterInbound;

#[cfg(feature = "router-multicast-faces")]
use super::local_publish;
use super::{RouterForwarder, TokioFace};
use crate::accept_loop::{FaceForwarder, FaceId};
use crate::session_glue::SessionLinkActions;
#[cfg(feature = "session-extauth")]
use crate::sync::PlainLocks;

impl FaceForwarder for RouterForwarder {
    fn register(&self, id: FaceId, actions: &Arc<SessionLinkActions>) {
        RouterInbound::register(self, id, &TokioFace::new(Arc::clone(actions)));
    }

    fn deregister(&self, id: FaceId) {
        RouterInbound::deregister(self, id);
    }

    fn tick_period(&self) -> Option<Duration> {
        Some(RouterInbound::tick_period(self))
    }

    fn tick(&self) {
        RouterInbound::tick(self);
    }

    /// The routing tables' lock: the face loop writes them (a face coming up, the tick) and
    /// every face's thread reads them, so a loop stopped on them is told by who holds them and
    /// how long the oldest writer has waited.
    fn liveness_probe(&self) -> Option<crate::liveness::Probe> {
        let tables = Arc::clone(&self.tables);
        Some(Arc::new(move || tables.contention_text()))
    }

    fn read_gate(&self, id: FaceId) -> Option<Arc<tokio::sync::Notify>> {
        RouterInbound::read_gate(self, id)
    }

    fn wake_signal(&self) -> Option<Arc<tokio::sync::Notify>> {
        Some(RouterInbound::wake_signal(self))
    }

    fn woken(&self) {
        RouterInbound::woken(self);
    }

    /// `true`: both meshes key the self-edge on the peer zid (a
    /// [`LinkstateNetwork`](crate::linkstate_routes::LinkstateNetwork) property), so the router
    /// must hold AT MOST ONE face per zid: two faces to one peer would give a net two links for
    /// one zid, and either teardown's `remove_link` (keyed on zid) would prune the still-live
    /// peer. The loop enforces it by dropping a redundant second face at establishment (zenoh's
    /// one-transport-per-zid). A Client face without a surfaced zid is simply never deduped.
    fn dedups_faces_by_zid(&self) -> bool {
        true
    }

    fn judge_second_link(
        &self,
        held_dialled: bool,
        new_dialled: bool,
        remote_zid: &[u8],
    ) -> Option<wz_session_core::link_admission::SecondLink> {
        Some(RouterInbound::judge_second_link(
            self,
            held_dialled,
            new_dialled,
            remote_zid,
        ))
    }

    fn link_admission(&self) -> Option<Arc<dyn wz_session_core::link_admission::LinkAdmission>> {
        Some(RouterInbound::link_admission(self))
    }

    fn close_face(&self, id: FaceId) -> bool {
        RouterInbound::close_face(self, id)
    }

    fn register_joined(
        &self,
        joined_id: FaceId,
        primary_id: FaceId,
        actions: &Arc<SessionLinkActions>,
    ) {
        RouterInbound::register_joined(
            self,
            joined_id,
            primary_id,
            &TokioFace::new(Arc::clone(actions)),
        );
    }

    fn deregister_joined(&self, joined_id: FaceId) {
        RouterInbound::deregister_joined(self, joined_id);
    }

    fn refuses_face(&self, actions: &Arc<SessionLinkActions>) -> Option<String> {
        RouterInbound::refuses_face(self, &TokioFace::new(Arc::clone(actions)))
    }

    fn south_partition(&self) -> SouthPartition {
        RouterInbound::south_partition(self)
    }

    #[cfg(feature = "session-extauth")]
    fn session_auth(&self) -> Option<crate::accept_loop::SessionAuth> {
        <PlainLocks as wz_session_core::plane_lock::RwLockFamily>::read(
            &self.session_auth,
            |session_auth| session_auth.clone(),
        )
    }

    #[cfg(feature = "router-multicast-faces")]
    fn route_mcast_ingress(
        &self,
        priority: Priority,
        reliable: bool,
        push: &PushOwned,
        from: Option<&MulticastPeerId>,
    ) {
        // The subscribers of the node's own session are handed what the group brought once the
        // tables are let go, as a face's frame does: a callback may declare. Declared before
        // the tables are taken, so that it ends after they are let go.
        // The Push the group brought is routed as upstream's decoder made it, with exactly the
        // extensions it declares, as a face's frame is ([`FrameRun`](super::FrameRun)).
        let decoded = wz_session_core::network_message::push_as_routed(push);
        let push = decoded.as_ref().unwrap_or(push);
        let deliveries = local_publish::DeliveryScope::enter(self);
        self.on_tables()
            .route_mcast_ingress(priority, reliable, push, from);
        deliveries.finish();
    }

    #[cfg(feature = "router-multicast-faces")]
    fn route_mcast_ingress_request(
        &self,
        reliable: bool,
        request: &RequestOwned,
        from: Option<&MulticastPeerId>,
    ) {
        // The queryables of the node's own session are called once the tables are let go, as
        // for a face's frame. Declared before the tables are taken, so that it ends after.
        // As the Push above: the Request as upstream's decoder made it.
        let decoded = wz_session_core::network_message::request_as_routed(request);
        let request = decoded.as_ref().unwrap_or(request);
        let deliveries = local_publish::DeliveryScope::enter(self);
        self.on_tables()
            .route_mcast_ingress_request(reliable, request, from, &deliveries);
        deliveries.finish();
    }

    #[cfg(feature = "router-multicast-faces")]
    fn set_mcast_group_members(&self, members: &[Vec<u8>]) {
        self.on_tables().set_mcast_group_members(members)
    }

    #[cfg(feature = "router-multicast-faces")]
    fn set_mcast_group_subs(&self, subs: &[String]) {
        self.on_tables_mut().set_mcast_group_subs(subs)
    }

    // A frame's records reach the router through the face's read (`Self::read_unit`); no event
    // carries one.
    fn forward(&self, _id: FaceId, _event: IterationEvent<'_, '_>) {}

    fn read_unit(
        &self,
        id: FaceId,
        host: &mut dyn EventSink,
        read: &mut dyn FnMut(&mut dyn EventSink),
    ) {
        RouterInbound::read_unit(self, id, host, read);
    }
}
