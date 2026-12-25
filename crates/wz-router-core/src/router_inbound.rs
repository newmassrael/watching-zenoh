// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an engine hands a router: the faces it holds, as they come and go, and each read of a
//! face's link; and what it asks of the router for them: whether a face is refused, whether a face
//! must stop reading, when to tick and which of two links to one node to keep.
//!
//! The engine builds the face the router sends through ([`FaceIo`]) from the session it holds and
//! calls the router through this trait, which names no engine type: the wake a gated face waits
//! on is the engine's own ([`RouterEngine::Wake`]).
//!
//! Left to the engine's side of the seam, because no second engine has them yet: the group
//! faces' ingress, the authentication a node's sessions are opened with, and the report of a
//! stopped loop.

use alloc::string::String;
use alloc::sync::Arc;
use core::ops::Deref;
use core::time::Duration;

use wz_session_core::driver_loop::EventSink;
use wz_session_core::link_admission::{LinkAdmission, SecondLink};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::region_partition::SouthPartition;

use crate::face::FaceId;
use crate::face_io::FaceIo;
use crate::face_marks::FaceMark;
use crate::router_engine::RouterEngine;

/// The wake of the engine an inbound router runs on.
pub type WakeOf<R> = <<R as RouterInbound>::Engine as RouterEngine>::Wake;

/// The gate of one face, held by the engine that waits at it: the engine's wake, among the marks of
/// the face's seat, which stand as long as the gate does whether or not the router still holds the
/// face. The seat may be another face's by then, whose gate rings the same wake: a wake says that
/// the gate is worth another look, and [`RouterInbound::read_gate`] says whose it is.
pub struct SourceGate<W>(FaceMark<W>);

impl<W> SourceGate<W> {
    /// The gate of the face whose marks are `marks`.
    pub fn new(marks: FaceMark<W>) -> Self {
        Self(marks)
    }

    /// The gate as what holds the wake, for an engine whose own seam names no type of the
    /// router's.
    pub fn into_kept(self) -> Arc<dyn AsRef<W> + Send + Sync>
    where
        W: Send + Sync + 'static,
    {
        Arc::new(self)
    }
}

impl<W> Deref for SourceGate<W> {
    type Target = W;

    fn deref(&self) -> &W {
        self.0.gate()
    }
}

impl<W> AsRef<W> for SourceGate<W> {
    fn as_ref(&self) -> &W {
        self
    }
}

/// A router as the engine that holds its faces calls it.
///
/// A router keys its topology on the peer's zid, so it holds at most one face to a node: an engine
/// drops a second face to a node it holds before the face is registered, and asks
/// [`judge_second_link`](Self::judge_second_link) which of the two links to keep.
pub trait RouterInbound {
    /// The face the router sends through, built by the engine from the session it holds.
    type Face: FaceIo;

    /// The engine the router runs on.
    type Engine: RouterEngine;

    /// Face `id` came up and is held: from now on the router routes to it through `face`.
    fn register(&self, id: FaceId, face: &Self::Face);

    /// Face `id`'s peer said `said` to the engine before the router held the face, what it
    /// declared and what it asked: the router holds it from now on, read as the first messages of
    /// the face's link, and the engine keeps none of it. Called once the face is registered,
    /// before anything else of its link is read.
    fn adopt(&self, id: FaceId, said: &[NetworkMessage]);

    /// Face `id` left: nothing is sent to it once this has returned.
    fn deregister(&self, id: FaceId);

    /// A further link to the node behind face `primary` joined its session as `joined`: what
    /// arrives on it is routed as `primary`'s, and acknowledged through `face`, the joined link's
    /// own.
    fn register_joined(&self, joined: FaceId, primary: FaceId, face: &Self::Face);

    /// The joined link `joined` left its session.
    fn deregister_joined(&self, joined: FaceId);

    /// Why the router refuses the session behind `face` before it is held, or `None` when it
    /// places it.
    fn refuses_face(&self, face: &Self::Face) -> Option<String>;

    /// One read of face `id`'s link: `read` is handed, once, the hand every record and event of
    /// the unit goes to, wrapped around `host`, the engine's own.
    fn read_unit(
        &self,
        id: FaceId,
        host: &mut dyn EventSink,
        read: &mut dyn FnMut(&mut dyn EventSink),
    );

    /// How often the engine calls [`tick`](Self::tick). Read once, when the engine starts.
    fn tick_period(&self) -> Duration;

    /// The router's time-driven work: the coalesced recomputes, the sweeps of what timed out.
    fn tick(&self);

    /// The gate face `id` waits at while it must not read, or `None` when it may read on.
    /// Asked after each event the face's read dispatched.
    fn read_gate(&self, id: FaceId) -> Option<SourceGate<WakeOf<Self>>>;

    /// The wake the router raises when a link it holds messages for has room; the engine calls
    /// [`woken`](Self::woken) when it is raised.
    fn wake_signal(&self) -> Arc<WakeOf<Self>>;

    /// A link the router holds messages for has room: it sends what it holds.
    fn woken(&self);

    /// Of two links to one node, the one to keep: `held_dialled` and `new_dialled` say whether
    /// this node dialled the held face's link and the new one.
    fn judge_second_link(
        &self,
        held_dialled: bool,
        new_dialled: bool,
        remote_zid: &[u8],
    ) -> SecondLink;

    /// The node's registry of links, asked by each link's handshake before either end declares
    /// anything over it.
    fn link_admission(&self) -> Arc<dyn LinkAdmission>;

    /// Ask face `id` to close, because a link that replaces it came up. `false` when the router
    /// holds no such face.
    fn close_face(&self, id: FaceId) -> bool;

    /// How the node's south is partitioned, which every session the engine opens announces on its
    /// Open. Read once, when the engine starts.
    fn south_partition(&self) -> SouthPartition;
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::face_marks::MarkRun;

    /// The gate an engine waits at is the wake the router rings, and stands after the router let
    /// the face go. Turned red by a gate that copies the wake, or that borrows it.
    #[test]
    fn a_gate_is_the_routers_wake_and_outlives_the_face() {
        let seats = MarkRun::new(1, || AtomicBool::new(false));
        let face = seats.of(0);
        let gate = SourceGate::new(face.clone());
        let _next = face.leave();
        face.gate().store(true, Ordering::SeqCst);
        drop((face, seats));
        assert!(gate.load(Ordering::SeqCst), "through the gate");
        let kept = gate.into_kept();
        assert!((*kept).as_ref().load(Ordering::SeqCst), "and what keeps it");
    }
}
