// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router role on the cooperative engine (`router`): `wz-router-core`'s router over the
//! session's faces, on the host's engine family (`host_router`), owned by the engine.
//!
//! A face is handed to the router as a handle on its row ([`CoopFace`]), and every call the router
//! makes of it lends the link's actions through the face's own send place, as a publish's leg is
//! written: a send waits for the place, a try that finds it held reads as no room, and a face whose
//! place holds no link reads as one whose transport is gone. What the router is handed of a face's
//! records is the read's to give it (step R7 of docs/design/t5-router-on-coop.md).

use super::*;
use alloc::sync::Arc;
use core::convert::Infallible;
use core::ptr::NonNull;
use core::time::Duration;

use wz_router_core::face::FaceId as RouterFaceId;
use wz_router_core::face_io::FaceIo;
use wz_router_core::host_router::{HostRouter, HostSide};
use wz_router_core::router_forward::FaceRouter;
use wz_router_core::router_inbound::RouterInbound;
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

/// What this engine names to run the router over the host's family: its sessions' runtime, a send
/// run where it is asked (no thread of the engine's waits for a link's room on the router's
/// behalf), and the build's bound of a rejoined message.
pub(super) struct CoopHost<L, C>(Infallible, core::marker::PhantomData<fn() -> (L, C)>);

impl<L: CoopLinks + 'static, C: ClockSource + 'static> HostSide for CoopHost<L, C> {
    type Runtime = LinkRuntime<C, SinkOf<L>>;
    type OffloadRefused = Infallible;

    // The build's ceiling of the message a session rejoins from fragments; a session's own
    // configuration may state less.
    const REASSEMBLY_CHAIN_CAP: usize = wz_session_core::caps::PICO_FRAG_MAX_BYTES;

    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), Infallible> {
        send();
        Ok(())
    }

    // No group of the engine is a face of its router yet (the group faces are T4's, section 2 of
    // docs/design/t5-router-on-coop.md): the handle has no value, so the router holds no group.
    #[cfg(wz_router_multicast_faces)]
    type GroupTx = Infallible;

    #[cfg(wz_router_multicast_faces)]
    fn group_push(tx: &Infallible, _: wz_session_core::owned_send::OwnedSend) -> bool {
        match *tx {}
    }

    // The process's reader, the one a session's shared memory reads through unless the program
    // hands it a storage of its own (`SessionShm::of_process`).
    #[cfg(all(wz_router_transport_shm, feature = "transport-shm"))]
    fn shm_resolver() -> Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        Arc::new(wz_shm_host::shm_reader::ShmReaderResolver::global())
    }

    #[cfg(all(wz_router_transport_shm, not(feature = "transport-shm")))]
    fn shm_resolver() -> Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        Arc::new(NoSharedMemory)
    }
}

/// The reader of a build whose sessions offer no shared memory (this crate's `transport-shm`
/// off): no face of it negotiates any, so a descriptor its router is handed names no segment this
/// node reads, and holds none.
#[cfg(all(wz_router_transport_shm, not(feature = "transport-shm")))]
struct NoSharedMemory;

#[cfg(all(wz_router_transport_shm, not(feature = "transport-shm")))]
impl wz_session_core::extshm::ShmResolver for NoSharedMemory {
    fn resolve(&self, _: &wz_session_core::extshm::ShmDescriptor) -> Option<Vec<u8>> {
        None
    }
}

/// The router of a session over `L`, its faces handles on the session's rows.
pub(super) type CoopRouter<L, C, Abi> = FaceRouter<CoopFace<L, C, Abi>, HostRouter<CoopHost<L, C>>>;

/// A face of the session as the router holds it: a handle on the face's row, which reaches the
/// face's link through the row's send place.
pub(super) struct CoopFace<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    NonNull<direct::DirectFace<L, C, Abi>>,
);

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> CoopFace<L, C, Abi> {
    /// The handle on `face`. Only the engine's router holds one (`CoopEngine::route_faces`): the
    /// engine declares the router before its rows, so every handle is dropped before the row it
    /// points to, and a row stays where it lies for the engine's life.
    fn of(face: &direct::DirectFace<L, C, Abi>) -> Self {
        shared_among_threads(face);
        Self(NonNull::from(face))
    }

    fn face(&self) -> &direct::DirectFace<L, C, Abi> {
        // SAFETY: the row outlives the handle where it lay when the handle was made (`Self::of`).
        unsafe { self.0.as_ref() }
    }

    /// `f` on the actions of the face's link, the place waited for; `None` while it holds none.
    fn read<U: Send>(&self, f: impl FnOnce(&LinkHandle<C, SinkOf<L>>) -> U + Send) -> Option<U> {
        self.face().lend_actions(f)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Clone
    for CoopFace<L, C, Abi>
{
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

/// What a handle is made of: a row that threads share (`CoopFace::of`), which the handle's `Send`
/// and `Sync` stand on.
fn shared_among_threads<T: Sync>(_: &T) {}

// SAFETY: a handle is a shared reference to its row in all but its lifetime, which the engine's
// field order bounds (`CoopFace::of`), and the row is `Sync` (`shared_among_threads`).
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Send
    for CoopFace<L, C, Abi>
{
}

// SAFETY: as for `Send`.
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Sync
    for CoopFace<L, C, Abi>
{
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> FaceIo
    for CoopFace<L, C, Abi>
{
    fn peer_zid(&self) -> Option<Vec<u8>> {
        self.read(|actions| actions.peer_zid()).flatten()
    }

    fn peer_whatami_wire(&self) -> Option<u8> {
        self.read(|actions| actions.peer_whatami_wire()).flatten()
    }

    fn verified_peer_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        self.read(|actions| actions.verified_peer_zid()).flatten()
    }

    fn peer_remote_bound(&self) -> Option<Bound> {
        self.read(|actions| actions.peer_remote_bound()).flatten()
    }

    fn peer_region(&self) -> Option<RegionName> {
        self.read(|actions| actions.peer_region()).flatten()
    }

    // The subject is copied out of the lend, which hands out nothing it does not own.
    fn with_link_subject<X>(&self, read: impl FnOnce(Option<&LinkSubject>) -> X) -> X {
        let subject = self
            .read(|actions| actions.with_link_subject(|subject| subject.cloned()))
            .flatten();
        read(subject.as_ref())
    }

    fn acl_username(&self) -> Option<String> {
        self.read(|actions| actions.peer_acl_username()).flatten()
    }

    fn face_snapshot(&self) -> Option<FaceSnapshot> {
        self.read(|actions| FaceSnapshot::of_actions(&**actions))
            .flatten()
    }

    fn face_link_row_at(
        &self,
        at: usize,
        names: &mut EndNames,
    ) -> Option<Result<FaceLinkRow, usize>> {
        self.read(|actions| FaceLinkRow::at_of_actions(&**actions, at, names))
            .flatten()
    }

    fn send_network_message_qos(
        &self,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), SendWireError> {
        self.read(|actions| actions.send_network_message_qos(msg, reliable, express, priority))
            .unwrap_or(Err(SendWireError::TransportUnavailable))
    }

    fn try_send_network_message_qos(
        &self,
        msg: &NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), Unsent> {
        match self.face().try_lend_actions(|actions| {
            actions.try_send_network_message_qos(msg, reliable, express, priority)
        }) {
            Lend::Lent(sent) => sent,
            Lend::Held => Err(Unsent::NoRoom),
            Lend::Empty => Err(Unsent::Failed(SendWireError::TransportUnavailable)),
        }
    }

    fn try_send_encoded_push_qos(
        &self,
        push: SplicedPush<'_>,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), UnsentShared> {
        match self.face().try_lend_actions(|actions| {
            actions.try_send_encoded_push_qos(push, reliable, express, priority)
        }) {
            Lend::Lent(sent) => sent,
            Lend::Held => Err(UnsentShared::NoRoom),
            Lend::Empty => Err(UnsentShared::Failed(SendWireError::TransportUnavailable)),
        }
    }

    fn watch_link_room(&self, waker: Option<Arc<dyn Fn() + Send + Sync>>) {
        let _ = self.read(|actions| actions.watch_link_room(waker));
    }

    fn wait_before_close(&self) -> Duration {
        self.read(|actions| actions.wait_before_close())
            .unwrap_or(Duration::ZERO)
    }

    // A face whose link is gone has no session left to close.
    fn settle_blocking_expiry(&self) -> TxExpiry {
        self.read(|actions| actions.settle_blocking_expiry())
            .unwrap_or(TxExpiry::Kept)
    }

    fn link_writer_only(&self) {
        let _ = self.read(|actions| actions.link_writer_only());
    }

    fn stop_keepalives(&self) {
        let _ = self.read(|actions| actions.stop_keepalives());
    }

    fn close_for_capacity(&self) {
        let _ = self.read(|actions| actions.close_for_capacity());
    }

    fn close_for_replacement(&self) {
        let _ = self.read(|actions| actions.close_for_replacement());
    }

    fn release_link_admission(&self) {
        let _ = self.read(|actions| actions.release_link_admission());
    }

    #[cfg(wz_router_transport_stats)]
    fn with_transport_stats(
        &self,
        charge: impl FnOnce(&wz_session_core::stats::TransportStats) + Send,
    ) {
        let _ = self.read(|actions| charge(&actions.tx.stats));
    }

    // A face whose link is gone has nothing left the router can read of what it counted.
    #[cfg(wz_router_resource_snapshot)]
    fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.read(|actions| actions.message_reading())
            .unwrap_or_default()
    }

    #[cfg(wz_router_transport_shm)]
    fn is_shm(&self) -> bool {
        self.read(|actions| actions.is_shm()).unwrap_or(false)
    }

    #[cfg(wz_router_transport_shm)]
    fn shm_admits(&self, protocol: u32) -> bool {
        self.read(|actions| actions.shm_admits(protocol))
            .unwrap_or(false)
    }

    #[cfg(wz_router_transport_shm)]
    fn send_network_message_relayed(
        &self,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        holds: &dyn wz_session_core::extshm::ShmRelayHolds,
    ) -> Result<bool, SendWireError> {
        self.read(|actions| {
            actions.send_network_message_relayed(msg, reliable, express, priority, holds)
        })
        .unwrap_or(Err(SendWireError::TransportUnavailable))
    }

    #[cfg(wz_router_session_extshm)]
    fn acknowledge_shm_slice(&self, band: usize) {
        let _ = self.read(|actions| actions.acknowledge_shm_slice(band));
    }

    // The handle is the target: each of its calls lends the session as every other call does.
    #[cfg(wz_router_close_ingress)]
    fn session_target(&self) -> &dyn wz_session_core::lifecycle_query::SessionTarget {
        self
    }

    #[cfg(wz_router_adminspace)]
    fn admin_session(
        &self,
        peer_zid_hex: String,
        whatami: Option<String>,
        weight: Option<wz_router_core::face_io::AdminLinkWeight>,
    ) -> wz_router_core::face_io::AdminSession {
        use wz_router_core::face_io::{AdminSession, SessionAdminRow};
        let mut filed = Some((peer_zid_hex, whatami, weight));
        let row = self
            .read(|actions| {
                let (peer_zid_hex, whatami, weight) = filed.take()?;
                Some(SessionAdminRow::admin_session(
                    &**actions,
                    peer_zid_hex,
                    whatami,
                    weight,
                ))
            })
            .flatten();
        // A face whose link is gone is filed under what the router knows of it, with no link.
        row.unwrap_or_else(|| {
            let (peer_zid_hex, whatami, weight) = filed.take().unwrap_or_default();
            AdminSession {
                peer_zid_hex,
                whatami,
                weight,
                ..AdminSession::default()
            }
        })
    }
}

/// The face as the lifecycle close query reads and orders it, through the session its link holds:
/// a face whose link is gone names no peer, so the query passes over it.
#[cfg(wz_router_close_ingress)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    wz_session_core::lifecycle_query::SessionTarget for CoopFace<L, C, Abi>
{
    fn peer_zid(&self) -> Option<Vec<u8>> {
        FaceIo::peer_zid(self)
    }

    fn close_ordered(&self) -> bool {
        self.read(|actions| {
            wz_session_core::lifecycle_query::SessionTarget::close_ordered(&**actions)
        })
        .unwrap_or(true)
    }

    fn order_close(&self) {
        let _ = self.read(|actions| {
            wz_session_core::lifecycle_query::SessionTarget::order_close(&**actions)
        });
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// Route between the session's faces: the engine's router, made at the first call as a router
    /// of the session's zid, holds each face whose link is up now, by its row. Answers how many it
    /// holds. A face that comes up later, and what each face reads, is handed to it by the read.
    pub fn route_faces(&self) -> usize {
        let router = self.router.get_or_init(|| {
            let zid = wz_capi_port::SessionApi::zid(self);
            CoopRouter::new(wz_routing_graph::Zid::from_slice(&zid))
        });
        let mut held = 0;
        for face in self.turned() {
            if face.lend_actions(|actions| actions.handshake_completed()) == Some(true) {
                RouterInbound::register(router, Self::router_face_id(face), &CoopFace::of(face));
                held += 1;
            }
        }
        held
    }

    /// The id the router holds `face` by: its row.
    fn router_face_id(face: &direct::DirectFace<L, C, Abi>) -> RouterFaceId {
        RouterFaceId(face.row() as u64)
    }

    /// Hand the router `messages` as one frame the face whose peer is the node `zid` read,
    /// through the router's read of that face, as the read will hand it a face's records:
    /// `false` when no face reaches the node or no router is made.
    #[cfg(test)]
    pub(crate) fn route_as_read(&self, zid: &[u8], messages: &[NetworkMessage]) -> bool {
        let Some(router) = self.router.get() else {
            return false;
        };
        let Some(face) = self.turned().find(|face| {
            face.lend_actions(|actions| actions.peer_zid())
                .flatten()
                .is_some_and(|peer| peer == zid)
        }) else {
            return false;
        };
        let batch: Vec<u8> = messages
            .iter()
            .flat_map(|message| {
                message
                    .encode_to_vec()
                    .expect("a message a test writes encodes")
            })
            .collect();
        let mut host = |_: wz_session_core::driver_loop::IterationEvent<'_, '_>| {};
        RouterInbound::read_unit(router, Self::router_face_id(face), &mut host, &mut |hand| {
            wz_session_core::driver_loop::lend_batch(
                wz_session_core::ext_admit::ChainRules::BUILD,
                &batch,
                true,
                0,
                Priority::DEFAULT,
                hand,
            )
            .expect("the frame walks");
        });
        true
    }
}
