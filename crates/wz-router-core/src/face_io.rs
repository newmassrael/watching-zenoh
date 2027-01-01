// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A face as the router reads and writes it: the session at the other end of the face, as a type
//! the router is generic over, so the router's tables name no engine. What a face says about its
//! peer (the zid, the role, the bound, the region and the link's subject), the sends a route makes,
//! and the few orders a router gives a session (leave the link's writes to its writer, close it for
//! capacity or for a replacement, stop its keepalives) are each one method here.
//!
//! Each engine implements the trait for a face handle of its own and instantiates the router with
//! it, so a call is resolved when the router is compiled: no table holds a trait object, and an
//! engine whose handle is a word holds no heap allocation per face
//! (docs/design/tokio-engine-exit.md, step T1 (b)). The handle is cloned wherever the router keeps a face, so it is a cheap copy of a
//! reference to the session, never the session itself. A method under a feature is the session
//! core's under the feature of the same name.

use alloc::string::String;
use alloc::sync::Arc;
use core::time::Duration;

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
use wz_session_core::session_zid::SessionZid;
use wz_session_core::tx_deadline::TxExpiry;

/// Whether the router offers a face the same message again once its link has room, and from which
/// lane of what it holds for the face: what an engine whose send place keeps a chain of fragments
/// cut for want of room (`tx-kept-chain`) keeps it by, so the message goes on from the fragment its
/// link stopped at. Begun again at each room, a message longer than the room its link makes at once
/// would send its first fragment for ever and never arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// Once: a message its sender sends another way, or drops, where it finds no room.
    Once,
    /// Again, ahead of all else of the data lane.
    DataAgain,
    /// Again, ahead of all else of the control lane.
    ControlAgain,
}

impl Offer {
    /// The name the offer is sent under (`SessionLinkActions::set_chain_sender`), zero for one that
    /// does not come back: a lane's, past those of the sends of answers and past the one after them,
    /// which is left to the engine. It names every message of the lane
    /// (`tx_deadline::MANY_MESSAGES`), as the one offered next may be another where the first was let
    /// go of.
    pub const fn chain_sender(self) -> u64 {
        const LANES: u64 = (u32::MAX as u64) << 32;
        match self {
            Self::Once => 0,
            Self::DataAgain => LANES | 1,
            Self::ControlAgain => LANES | 2,
        }
    }
}

/// The session at the other end of a router face, as the router reads and writes it.
pub trait FaceIo: Clone + Send + Sync + 'static {
    /// The peer's zid as its INIT carried it, `None` before the INIT exchange named it.
    fn peer_zid(&self) -> Option<SessionZid>;

    /// The peer's role in its 2-bit INIT wire form, `None` before the INIT exchange named it.
    fn peer_whatami_wire(&self) -> Option<u8>;

    /// The peer's zid when the key of the face's link proved it, `None` for a zid it only claims.
    fn verified_peer_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]>;

    /// The size of a request id the face's link agreed on.
    fn request_id_bits(&self) -> wz_session_core::wire_id::RequestIdBits;

    /// The bound the peer announced in its Open, if any.
    fn peer_remote_bound(&self) -> Option<Bound>;

    /// The region the peer announced in its Open, if any.
    fn peer_region(&self) -> Option<RegionName>;

    /// Hands `read` the subject of the face's link (its interfaces and certificate name), `None`
    /// when the link names none, and hands back what `read` answers.
    fn with_link_subject<X>(&self, read: impl FnOnce(Option<&LinkSubject>) -> X) -> X;

    /// The name the peer authenticated as, for an access rule's `usernames`; `None` when the
    /// handshake carried none, as always in a build without `session-extauth`.
    fn acl_username(&self) -> Option<String>;

    /// The face as a watcher of the faces reads it, `None` while it is half open.
    fn face_snapshot(&self) -> Option<FaceSnapshot>;

    /// The row of link `at` of the face, its ends' names kept in `names`: `Err` with the face's
    /// count of links when it has no link `at`, `None` while the face is half open.
    fn face_link_row_at(
        &self,
        at: usize,
        names: &mut EndNames,
    ) -> Option<Result<FaceLinkRow, usize>>;

    /// Sends `msg` on the face, waiting for room on its link as the session's queue allows.
    fn send_network_message_qos(
        &self,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), SendWireError>;

    /// Sends `msg` on the face if its link has room now, and hands back why it did not. A face may
    /// begin a chain here for an `offer` that comes again, and keep the rest of it for that:
    /// [`Unsent::NoRoom`] then, and [`Unsent::Chain`] of a face that begins none.
    fn try_send_network_message_qos(
        &self,
        msg: &NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        offer: Offer,
    ) -> Result<(), Unsent>;

    /// [`Self::try_send_network_message_qos`] of a put or a query of the node's own session, which its
    /// publisher comes back with (`router_forward::local_publish`) and the router does
    /// not: a face whose publisher makes every such send itself, with no table held, sends none of
    /// it here and answers [`Unsent::NoRoom`].
    fn try_send_own(
        &self,
        msg: &NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), Unsent> {
        self.try_send_network_message_qos(msg, reliable, express, priority, Offer::Once)
    }

    /// [`Self::try_send_network_message_qos`] of an encoded Push.
    fn try_send_encoded_push_qos(
        &self,
        push: SplicedPush<'_>,
        reliable: bool,
        express: bool,
        priority: Priority,
        offer: Offer,
    ) -> Result<(), UnsentShared>;

    /// Holds the answers sent on the face from here to [`Self::release_replies`], where its session
    /// sends the replies of a queryable with their `Final`
    /// (`SessionLinkActions::hold_replies`), and says whether this call raised the hold. Nothing else sent on the face waits for them.
    fn hold_replies(&self) -> bool;

    /// Ends the hold [`Self::hold_replies`] raised on the face, and sends what it held.
    fn release_replies(&self);

    /// Asks the face's link to call `waker` when it has room again (`None` stops asking).
    fn watch_link_room(&self, waker: Option<Arc<dyn Fn() + Send + Sync>>);

    /// How long a peer that takes nothing of what it is sent is waited for before its session is
    /// closed.
    fn wait_before_close(&self) -> Duration;

    /// For how long the face's peer took nothing of what it was sent, by `now_us` of the router's
    /// clock, asked while the router holds something the link has no room for. `None` where the
    /// session counts nothing of it: the age of what is held stands for it.
    fn peer_rested(&self, now_us: u64) -> Option<Duration> {
        let _ = now_us;
        None
    }

    /// Counts one message the full link refused, and closes the session when the run of them
    /// says it is kept no longer.
    fn settle_blocking_expiry(&self) -> TxExpiry;

    /// Leaves every write on the face's link to the link's own writer.
    fn link_writer_only(&self);

    /// Stops the session's keepalives.
    fn stop_keepalives(&self);

    /// Closes the session because the node can no longer serve it.
    fn close_for_capacity(&self);

    /// Closes the session because a second link to the same node replaces it.
    fn close_for_replacement(&self);

    /// Gives back the link's place in its node's admission.
    fn release_link_admission(&self);

    /// Hands `charge` the session's transport counters, which an interceptor's drop is charged
    /// to; a face whose session is gone charges nothing. Lent rather than returned: an engine
    /// that reaches its session through the face's send place has no reference to hand out past
    /// the time it holds that place.
    #[cfg(feature = "transport-stats")]
    fn with_transport_stats(
        &self,
        charge: impl FnOnce(&wz_session_core::stats::TransportStats) + Send,
    );

    /// What the session's receive path has counted.
    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading;

    /// What the face's link knows of the key ids every node of the deployment shares, as the
    /// engine that made the link installed it before the link carried anything; `None` while the
    /// face holds no link.
    #[cfg(feature = "shared-key-ids")]
    fn link_keys(&self) -> Option<wz_session_core::shared_key_ids::LinkKeys>;

    /// Tells the face's link that the peer named a key by `id`, a number of its own it was not heard
    /// to declare, on its `reliable` channel or not: how its ids are read from there on, `None` where
    /// it showed nothing by it (`SessionLinkActions::hear_number`).
    #[cfg(feature = "shared-key-ids")]
    fn hear_number(
        &self,
        id: wz_session_core::wire_id::ExprId,
        reliable: bool,
    ) -> Option<wz_session_core::driver_loop::KeyTableReading>;

    /// Tells the face's link that the peer declared `key` under `id`: as [`Self::hear_number`]
    /// (`SessionLinkActions::hear_key_declared`).
    #[cfg(feature = "shared-key-ids")]
    fn hear_key_declared(
        &self,
        id: wz_session_core::wire_id::ExprId,
        key: &str,
    ) -> Option<wz_session_core::driver_loop::KeyTableReading>;

    /// How the face's peer's ids of the build's key table are read, as its link's handshake left
    /// it (`SessionLinkActions::key_table_reading`): the router holds a face only once its
    /// handshake is done, so it reads it once, as the face registers. Ungated: a router built
    /// beside a session core given the table announces it on every face, and reads what it agreed.
    fn key_table_reading(&self) -> wz_session_core::driver_loop::KeyTableReading;

    /// Whether the session negotiated shared memory.
    #[cfg(feature = "transport-shm")]
    fn is_shm(&self) -> bool;

    /// Whether the peer reads shared memory of `protocol`.
    #[cfg(feature = "transport-shm")]
    fn shm_admits(&self, protocol: u32) -> bool;

    /// Sends `msg`, with the shared-memory slices of its payload mapped through `holds` for what
    /// the peer can read: `Ok(false)` when the message was dropped.
    #[cfg(feature = "transport-shm")]
    fn send_network_message_relayed(
        &self,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        holds: &dyn wz_session_core::extshm::ShmRelayHolds,
    ) -> Result<bool, SendWireError>;

    /// Maps the shared-memory slices of `msg`'s payload as [`Self::send_network_message_relayed`]
    /// does, for a send made later: the references it took for the descriptors, to commit once the
    /// link took the message. `None` when the message is not to be sent.
    #[cfg(feature = "transport-shm")]
    fn map_relayed(
        &self,
        msg: &mut NetworkMessage,
        holds: &dyn wz_session_core::extshm::ShmRelayHolds,
    ) -> Option<alloc::vec::Vec<alloc::boxed::Box<dyn wz_session_core::extshm::ShmReservation>>>;

    /// Acknowledges one shared-memory slice of priority band `band` the face's link received.
    #[cfg(feature = "session-extshm")]
    fn acknowledge_shm_slice(&self, band: usize);

    /// The session as the lifecycle close query orders it closed.
    #[cfg(wz_close_ingress)]
    fn session_target(&self) -> &dyn wz_session_core::lifecycle_query::SessionTarget;

    /// The session as one admin `sessions[]` row, with the identity and the link weight the
    /// router filed it under.
    #[cfg(feature = "adminspace-core")]
    fn admin_session(
        &self,
        peer_zid_hex: String,
        whatami: Option<String>,
        weight: Option<AdminLinkWeight>,
    ) -> AdminSession;
}

/// The admin space's types [`FaceIo::admin_session`] is written in, and the row trait of a
/// session's actions, for an engine that reaches the admin crate only through the router.
#[cfg(feature = "adminspace-core")]
pub use wz_admin::adminspace::{AdminLinkWeight, AdminSession, SessionAdminRow};
