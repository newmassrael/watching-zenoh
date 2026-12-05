// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tokio engine's face as the router holds it: the engine's session bundle behind its `Arc`,
//! answering the router's [`FaceIo`] by the bundle's own methods.

use std::sync::Arc;
use std::time::Duration;

use wz_router_core::face_io::FaceIo;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::encoded_push::SplicedPush;
use wz_session_core::extbound::Bound;
use wz_session_core::extregion::RegionName;
use wz_session_core::face::{EndNames, FaceLinkRow, FaceSnapshot};
use wz_session_core::link::LinkSubject;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::Priority;
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_actions::{Unsent, UnsentShared};
use wz_session_core::tx_deadline::TxExpiry;

use crate::session_glue::SessionLinkActions;

/// A face of the tokio engine: its session's action bundle, shared with the drive loop that owns
/// the session. A clone is another reference to the same session.
#[derive(Clone)]
pub struct TokioFace(Arc<SessionLinkActions>);

impl TokioFace {
    /// The face of the session `actions`.
    pub fn new(actions: Arc<SessionLinkActions>) -> Self {
        Self(actions)
    }

    /// The session behind the face.
    pub fn actions(&self) -> &Arc<SessionLinkActions> {
        &self.0
    }
}

impl From<Arc<SessionLinkActions>> for TokioFace {
    fn from(actions: Arc<SessionLinkActions>) -> Self {
        Self(actions)
    }
}

impl FaceIo for TokioFace {
    fn peer_zid(&self) -> Option<Vec<u8>> {
        self.0.peer_zid()
    }

    fn peer_whatami_wire(&self) -> Option<u8> {
        self.0.peer_whatami_wire()
    }

    fn verified_peer_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        self.0.verified_peer_zid()
    }

    fn peer_remote_bound(&self) -> Option<Bound> {
        self.0.peer_remote_bound()
    }

    fn peer_region(&self) -> Option<RegionName> {
        self.0.peer_region()
    }

    fn with_link_subject<X>(&self, read: impl FnOnce(Option<&LinkSubject>) -> X) -> X {
        self.0.with_link_subject(read)
    }

    fn acl_username(&self) -> Option<String> {
        crate::peer_identity::peer_acl_username(&*self.0)
    }

    fn face_snapshot(&self) -> Option<FaceSnapshot> {
        FaceSnapshot::of_actions(&*self.0)
    }

    fn face_link_row_at(
        &self,
        at: usize,
        names: &mut EndNames,
    ) -> Option<Result<FaceLinkRow, usize>> {
        FaceLinkRow::at_of_actions(&*self.0, at, names)
    }

    fn send_network_message_qos(
        &self,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), SendWireError> {
        self.0
            .send_network_message_qos(msg, reliable, express, priority)
    }

    fn try_send_network_message_qos(
        &self,
        msg: &NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), Unsent> {
        self.0
            .try_send_network_message_qos(msg, reliable, express, priority)
    }

    fn try_send_encoded_push_qos(
        &self,
        push: SplicedPush<'_>,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), UnsentShared> {
        self.0
            .try_send_encoded_push_qos(push, reliable, express, priority)
    }

    fn watch_link_room(&self, waker: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.0.watch_link_room(waker);
    }

    fn wait_before_close(&self) -> Duration {
        self.0.wait_before_close()
    }

    fn settle_blocking_expiry(&self) -> TxExpiry {
        self.0.settle_blocking_expiry()
    }

    fn link_writer_only(&self) {
        self.0.link_writer_only();
    }

    fn stop_keepalives(&self) {
        self.0.stop_keepalives();
    }

    fn close_for_capacity(&self) {
        self.0.close_for_capacity();
    }

    fn close_for_replacement(&self) {
        self.0.close_for_replacement();
    }

    fn release_link_admission(&self) {
        self.0.release_link_admission();
    }

    #[cfg(feature = "transport-stats")]
    fn transport_stats(&self) -> &wz_session_core::stats::TransportStats {
        &self.0.tx.stats
    }

    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.0.message_reading()
    }

    #[cfg(feature = "transport-shm")]
    fn is_shm(&self) -> bool {
        self.0.is_shm()
    }

    #[cfg(feature = "transport-shm")]
    fn shm_admits(&self, protocol: u32) -> bool {
        self.0.shm_admits(protocol)
    }

    #[cfg(feature = "transport-shm")]
    fn send_network_message_relayed(
        &self,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        holds: &dyn wz_session_core::extshm::ShmRelayHolds,
    ) -> Result<bool, SendWireError> {
        self.0
            .send_network_message_relayed(msg, reliable, express, priority, holds)
    }

    #[cfg(feature = "session-extshm")]
    fn acknowledge_shm_slice(&self, band: usize) {
        self.0.acknowledge_shm_slice(band);
    }

    #[cfg(feature = "session-close-ingress")]
    fn session_target(&self) -> &dyn wz_session_core::lifecycle_query::SessionTarget {
        &*self.0
    }

    #[cfg(feature = "adminspace-core")]
    fn admin_session(
        &self,
        peer_zid_hex: String,
        whatami: Option<String>,
        weight: Option<wz_admin::adminspace::AdminLinkWeight>,
    ) -> wz_admin::adminspace::AdminSession {
        wz_admin::adminspace::SessionAdminRow::admin_session(
            &*self.0,
            peer_zid_hex,
            whatami,
            weight,
        )
    }
}
