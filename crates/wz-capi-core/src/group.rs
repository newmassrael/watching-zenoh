// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! R2932 — the group membership plane of a C session on the tokio engine: ONE zenoh-ext `Group`
//! as the C program sees it, the union (`wz_ext_pubsub::group::GroupAggregate`, whose module doc
//! says why there is one and how its events read across faces) over the wz groups the face
//! registry joins, one on each face and one on its local plane ([`FaceGroup`]). A router node
//! joins one copy over its own engine ([`NodeGroup`]).

use wz_ext_pubsub::group::Via;
use wz_runtime_tokio::group::Group;
use wz_runtime_tokio::runtime_impl::{TokioRuntime, TokioTime};

// A group a router node holds: one copy over the port's engine, in the same aggregate.
#[cfg(feature = "router-node")]
mod node;
#[cfg(feature = "router-node")]
pub use node::{NodeGroup, NodeGroupError};

// Re-exported for the ABI shims, which name these in their signatures.
pub use wz_ext_pubsub::group::{GroupAggregate, GroupEventSink, SubscribeRefused};
pub use wz_runtime_tokio::group::{GroupError, MemberLiveliness};
pub use wz_runtime_tokio::locality::Locality;

/// A C-level group id, keying the per-face wz groups one C join spawned.
pub type GroupId = u64;

/// One session's copy of a C group: the wz group and the task that forwards
/// its events into the aggregate. Dropping it leaves the group on that session
/// (RAII inside [`Group`]) and stops the forwarder.
pub(crate) struct FaceGroup {
    _group: Group<TokioRuntime, TokioTime>,
    forward: tokio::task::JoinHandle<()>,
    via: Via,
    agg: std::sync::Arc<GroupAggregate>,
}

impl Drop for FaceGroup {
    fn drop(&mut self) {
        self.forward.abort();
    }
}

/// Leave the group on a session that is GOING AWAY: drop the copy, then take
/// its contribution out of the union.
///
/// In that order, and the order is the point: the copy's forwarder may still
/// be carrying an event when the copy drops, and [`GroupAggregate::forget`]
/// retiring the token is what stops that event re-adding a member afterwards.
/// Runs C callbacks (the `LeaseExpired`s), so call it with no registry lock
/// held.
pub(crate) fn retire_copies(copies: impl IntoIterator<Item = FaceGroup>) {
    for copy in copies {
        let (agg, via) = (std::sync::Arc::clone(&copy.agg), copy.via);
        drop(copy);
        agg.forget(via);
    }
}

impl FaceGroup {
    /// Join `agg`'s group as its local member on `session`, forwarding every
    /// event heard there into `agg` under a freshly minted [`Via`].
    ///
    /// `locality` is the half this session serves — see
    /// [`wz_runtime_tokio::group::GroupOptions::event_locality`]. The unknown
    /// member recovery `get` is pinned to the same half, for the same reason.
    pub(crate) fn join(
        session: &wz_runtime_tokio::session::TokioSession,
        agg: &std::sync::Arc<GroupAggregate>,
        locality: Locality,
        priority: wz_runtime_tokio::qos::Priority,
    ) -> Result<Self, GroupError> {
        use wz_runtime_tokio::runtime_pool::WzRuntime;
        let options = wz_runtime_tokio::group::GroupOptions::new()
            .with_event_locality(locality)
            .with_get_locality(locality)
            .with_event_priority(priority);
        // `Group::join` refuses to run outside a runtime context, because its
        // keep-alive and watchdog once were bare `tokio::spawn`s. They now name
        // the APPLICATION subsystem, so that is the context entered here: it is
        // where they land whichever thread joins, and the C application thread
        // — where a C program joins — has no runtime of its own to offer.
        let _rt = WzRuntime::Application.handle().enter();
        let (group, mut events) = Group::join_with_events(
            session,
            agg.group_id().to_owned(),
            agg.local_member().clone(),
            options,
        )?;
        let keep = std::sync::Arc::clone(agg);
        let agg = std::sync::Arc::clone(agg);
        let via = Via::fresh();
        // The APPLICATION subsystem too: the forwarder consumes what the
        // keep-alive and watchdog produce, and it must not run on the C
        // application thread, which the `unsafe impl Sync` premise of every C
        // closure on these ABIs forbids.
        let forward = WzRuntime::Application.spawn(async move {
            while let Some(event) = events.recv().await {
                agg.apply(via, event);
            }
        });
        Ok(Self {
            _group: group,
            forward,
            via,
            agg: keep,
        })
    }
}
