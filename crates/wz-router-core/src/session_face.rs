// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's bundle of link actions as the router holds it, behind its `Arc`, answering the
//! router's [`FaceIo`] by the bundle's own methods: the face of every engine whose sessions are
//! the session core's, over that engine's runtime and clock.

use alloc::string::String;
use alloc::sync::Arc;
use core::time::Duration;

use wz_runtime_core::TimeSource;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::encoded_push::SplicedPush;
use wz_session_core::extbound::Bound;
use wz_session_core::extregion::RegionName;
use wz_session_core::face::{EndNames, FaceLinkRow, FaceSnapshot};
use wz_session_core::link::{LinkSubject, SessionRuntime};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::Priority;
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_actions::{SessionLinkActions, Unsent, UnsentShared};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::tx_deadline::TxExpiry;

use crate::face_io::{FaceIo, Offer};

/// A session's link actions, shared with the engine's loops that drive the session.
pub struct SessionFace<R: SessionRuntime, T: TimeSource>(Arc<SessionLinkActions<R, T>>);

impl<R: SessionRuntime, T: TimeSource> SessionFace<R, T> {
    /// The face of the session `actions` belong to.
    pub fn new(actions: Arc<SessionLinkActions<R, T>>) -> Self {
        Self(actions)
    }

    /// The session's link actions.
    pub fn actions(&self) -> &Arc<SessionLinkActions<R, T>> {
        &self.0
    }
}

impl<R: SessionRuntime, T: TimeSource> Clone for SessionFace<R, T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<R: SessionRuntime, T: TimeSource> From<Arc<SessionLinkActions<R, T>>> for SessionFace<R, T> {
    fn from(actions: Arc<SessionLinkActions<R, T>>) -> Self {
        Self(actions)
    }
}

impl<R, T> FaceIo for SessionFace<R, T>
where
    R: SessionRuntime + 'static,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync,
{
    fn peer_zid(&self) -> Option<SessionZid> {
        self.0.peer_session_zid()
    }

    fn peer_whatami_wire(&self) -> Option<u8> {
        self.0.peer_whatami_wire()
    }

    fn verified_peer_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        self.0.verified_peer_zid()
    }

    fn request_id_bits(&self) -> wz_session_core::wire_id::RequestIdBits {
        self.0.request_id_bits()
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
        self.0.peer_acl_username()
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

    // Named by no lane: two threads send on this handle at once, and the name is the session's.
    fn try_send_network_message_qos(
        &self,
        msg: &NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        _offer: Offer,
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
        _offer: Offer,
    ) -> Result<(), UnsentShared> {
        self.0
            .try_send_encoded_push_qos(push, reliable, express, priority)
    }

    fn hold_replies(&self) -> bool {
        self.0.hold_replies()
    }

    fn release_replies(&self) {
        self.0.release_replies(true);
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
    fn with_transport_stats(
        &self,
        charge: impl FnOnce(&wz_session_core::stats::TransportStats) + Send,
    ) {
        charge(&self.0.tx.stats);
    }

    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.0.message_reading()
    }

    #[cfg(feature = "shared-key-ids")]
    fn link_keys(&self) -> Option<wz_session_core::shared_key_ids::LinkKeys> {
        Some(self.0.link_keys())
    }

    #[cfg(feature = "shared-key-ids")]
    fn hear_number(
        &self,
        id: wz_session_core::wire_id::ExprId,
        reliable: bool,
    ) -> Option<wz_session_core::driver_loop::KeyTableReading> {
        self.0.hear_number(id, reliable)
    }

    #[cfg(feature = "shared-key-ids")]
    fn hear_key_declared(
        &self,
        id: wz_session_core::wire_id::ExprId,
        key: &str,
    ) -> Option<wz_session_core::driver_loop::KeyTableReading> {
        self.0.hear_key_declared(id, key)
    }

    fn key_table_reading(&self) -> wz_session_core::driver_loop::KeyTableReading {
        self.0.key_table_reading()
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

    #[cfg(feature = "transport-shm")]
    fn map_relayed(
        &self,
        msg: &mut NetworkMessage,
        holds: &dyn wz_session_core::extshm::ShmRelayHolds,
    ) -> Option<alloc::vec::Vec<alloc::boxed::Box<dyn wz_session_core::extshm::ShmReservation>>>
    {
        self.0.map_relayed(msg, holds)
    }

    #[cfg(feature = "session-extshm")]
    fn acknowledge_shm_slice(&self, band: usize) {
        self.0.acknowledge_shm_slice(band);
    }

    #[cfg(wz_close_ingress)]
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
