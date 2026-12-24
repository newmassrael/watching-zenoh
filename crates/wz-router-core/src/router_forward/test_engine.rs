// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the router's own tests run it on: the host's engine with a side of the tests' own
//! ([`TestLocks`]), and the calls an engine makes with a session's actions ([`SessionFaces`]),
//! which the router takes as its faces.

use core::time::Duration;
use std::io;
#[cfg(any(
    feature = "access-downsampling",
    feature = "routing-interest-pending-gc"
))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::host_router::{HostDial, HostRouter, HostSide};
use crate::router_engine::RouterEngine;
use crate::router_inbound::{FaceGate, RouterInbound};
use crate::router_locks::LockCell;
use crate::session_face::SessionFace;
use crate::tables_hold::TablesHold;
use crate::tick::RouterClock;
use wz_runtime_core::TimeSource;
use wz_session_core::driver_loop::EventSink;
use wz_session_core::link::SessionRuntime;
use wz_session_core::region_partition::SouthPartition;
use wz_session_core::session_actions::SessionLinkActions;

use super::{FaceId, FaceRouter, Tables};

/// The test side of the host's router engine: sessions of the standard library's locks and threads
/// ([`TestRuntime`](super::test_session::TestRuntime)), a send offloaded to a thread of its own, a
/// group's publications on a channel, and the process's shared memory.
pub(crate) enum TestHost {}

impl HostSide for TestHost {
    type Runtime = super::test_session::TestRuntime;
    type OffloadRefused = io::Error;
    #[cfg(feature = "router-multicast-faces")]
    type GroupTx = std::sync::mpsc::Sender<wz_session_core::owned_send::OwnedSend>;

    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), io::Error> {
        #[cfg(feature = "transport-fragmentation")]
        let send = match KeptOffloads::keep(send) {
            Some(send) => send,
            None => return Ok(()),
        };
        std::thread::Builder::new()
            .name(String::from("wz-test-offload"))
            .spawn(send)
            .map(drop)
    }

    #[cfg(feature = "router-multicast-faces")]
    fn group_push(
        tx: &std::sync::mpsc::Sender<wz_session_core::owned_send::OwnedSend>,
        send: wz_session_core::owned_send::OwnedSend,
    ) -> bool {
        tx.send(send).is_ok()
    }

    #[cfg(feature = "transport-shm")]
    fn shm_resolver() -> Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        Arc::new(wz_shm_host::shm_reader::ShmReaderResolver::global())
    }
}

/// A send the router offloaded and a test keeps.
#[cfg(feature = "transport-fragmentation")]
type Offload = Box<dyn FnOnce() + Send>;

#[cfg(feature = "transport-fragmentation")]
thread_local! {
    static KEPT_OFFLOADS: core::cell::RefCell<Option<Vec<Offload>>> =
        const { core::cell::RefCell::new(None) };
}

/// While it lives, the sends this thread offloads are kept for the test to run, in place of a
/// thread that runs each: what the router did before a send went, and after, is then decided by
/// the test and not by the scheduler.
#[cfg(feature = "transport-fragmentation")]
pub(crate) struct KeptOffloads(());

#[cfg(feature = "transport-fragmentation")]
impl KeptOffloads {
    pub(crate) fn begin() -> Self {
        KEPT_OFFLOADS.set(Some(Vec::new()));
        Self(())
    }

    /// `send` kept, or handed back where nothing keeps it.
    fn keep<F: FnOnce() + Send + 'static>(send: F) -> Option<F> {
        KEPT_OFFLOADS.with_borrow_mut(|kept| match kept {
            Some(kept) => {
                kept.push(Box::new(send));
                None
            }
            None => Some(send),
        })
    }

    /// Run what was kept, in the order it was offloaded: how many sends that was.
    pub(crate) fn run(&self) -> usize {
        let sends = KEPT_OFFLOADS
            .with_borrow_mut(|kept| kept.as_mut().map(std::mem::take).unwrap_or_default());
        let ran = sends.len();
        sends.into_iter().for_each(|send| send());
        ran
    }
}

#[cfg(feature = "transport-fragmentation")]
impl Drop for KeptOffloads {
    fn drop(&mut self) {
        drop(KEPT_OFFLOADS.take());
    }
}

/// The engine the router's tests run it on: the host's ([`HostRouter`]), so what a test sees is
/// what the router does over the engine a host runs it on, and not what one engine's locks add.
pub(crate) type TestLocks = HostRouter<TestHost>;

/// A node the router names to dial.
pub(crate) type Dial = HostDial;

/// The host's monotonic clock as a router's ([`RouterClock`]), from the instant it is made: the
/// clock of the tests that let time pass as it passes.
pub(crate) fn host_clock() -> RouterClock {
    let origin = std::time::Instant::now();
    Arc::new(move || u64::try_from(origin.elapsed().as_micros()).unwrap_or(u64::MAX))
}

/// A router's clock that reads `offset`, which the test moves, from an origin of zero.
pub(crate) fn clock_at(offset: Arc<LockCell<TestLocks, Duration>>) -> RouterClock {
    Arc::new(move || u64::try_from(offset.get().as_micros()).unwrap_or(u64::MAX))
}

/// A router's clock the test moves, and the hand that moves it: it reads the microseconds the hand
/// holds, and stands until the test sets them. Read only by the tests of a rate and of a pending
/// interest's deadline, each under its own feature.
#[cfg(any(
    feature = "access-downsampling",
    feature = "routing-interest-pending-gc"
))]
pub(crate) fn scripted_clock() -> (RouterClock, Arc<AtomicU64>) {
    let hand = Arc::new(AtomicU64::new(0));
    let read = Arc::clone(&hand);
    (Arc::new(move || read.load(Ordering::SeqCst)), hand)
}

/// The calls an engine makes of the router with a session's actions, which the router holds as
/// the session's face: what the tests drive a router through.
pub(crate) trait SessionFaces {
    /// The runtime of the sessions.
    type Runtime: SessionRuntime;
    /// The clock of the sessions.
    type Time: TimeSource;
    /// The engine the router runs on.
    type Engine: RouterEngine;

    /// A session's link registered as face `id`.
    fn register(&self, id: FaceId, actions: &Arc<SessionLinkActions<Self::Runtime, Self::Time>>);
    /// Face `id` gone.
    fn deregister(&self, id: FaceId);
    /// A link joined to face `primary` as `joined`.
    #[cfg(wz_close_ingress)]
    fn register_joined(
        &self,
        joined: FaceId,
        primary: FaceId,
        actions: &Arc<SessionLinkActions<Self::Runtime, Self::Time>>,
    );
    /// The joined link `joined` gone.
    #[cfg(wz_close_ingress)]
    fn deregister_joined(&self, joined: FaceId);
    /// Why the router refuses the session, if it does.
    fn refuses_face(
        &self,
        actions: &Arc<SessionLinkActions<Self::Runtime, Self::Time>>,
    ) -> Option<String>;
    /// Face `id`'s link read: `read` walks what the link holds into the sink it is handed.
    fn read_unit(
        &self,
        id: FaceId,
        host: &mut dyn EventSink,
        read: &mut dyn FnMut(&mut dyn EventSink),
    );
    /// The router's periodic work.
    fn tick(&self);
    /// The wake face `id`'s read waits on, while it is held.
    fn read_gate(&self, id: FaceId) -> Option<FaceGate<<Self::Engine as RouterEngine>::Wake>>;
    /// What wakes the engine's loop.
    fn wake_signal(&self) -> Option<Arc<<Self::Engine as RouterEngine>::Wake>>;
    /// The engine's loop was woken.
    fn woken(&self);
    /// Whether the router holds at most one face per peer zid.
    fn dedups_faces_by_zid(&self) -> bool;
    /// The second link to a peer, judged.
    fn judge_second_link(
        &self,
        held_dialled: bool,
        new_dialled: bool,
        remote_zid: &[u8],
    ) -> Option<wz_session_core::link_admission::SecondLink>;
    /// The partition the router's south faces are placed in.
    fn south_partition(&self) -> SouthPartition;
}

impl<R, T, L, C> SessionFaces for FaceRouter<SessionFace<R, T>, L, C>
where
    R: SessionRuntime + 'static,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync,
    L: RouterEngine,
    C: TablesHold<Tables<SessionFace<R, T>, L>>,
{
    type Runtime = R;
    type Time = T;
    type Engine = L;

    fn register(&self, id: FaceId, actions: &Arc<SessionLinkActions<Self::Runtime, Self::Time>>) {
        RouterInbound::register(self, id, &SessionFace::new(Arc::clone(actions)));
    }

    fn deregister(&self, id: FaceId) {
        RouterInbound::deregister(self, id);
    }

    #[cfg(wz_close_ingress)]
    fn register_joined(
        &self,
        joined: FaceId,
        primary: FaceId,
        actions: &Arc<SessionLinkActions<Self::Runtime, Self::Time>>,
    ) {
        RouterInbound::register_joined(
            self,
            joined,
            primary,
            &SessionFace::new(Arc::clone(actions)),
        );
    }

    #[cfg(wz_close_ingress)]
    fn deregister_joined(&self, joined: FaceId) {
        RouterInbound::deregister_joined(self, joined);
    }

    fn refuses_face(
        &self,
        actions: &Arc<SessionLinkActions<Self::Runtime, Self::Time>>,
    ) -> Option<String> {
        RouterInbound::refuses_face(self, &SessionFace::new(Arc::clone(actions)))
    }

    fn read_unit(
        &self,
        id: FaceId,
        host: &mut dyn EventSink,
        read: &mut dyn FnMut(&mut dyn EventSink),
    ) {
        RouterInbound::read_unit(self, id, host, read);
    }

    fn tick(&self) {
        RouterInbound::tick(self);
    }

    fn read_gate(&self, id: FaceId) -> Option<FaceGate<L::Wake>> {
        RouterInbound::read_gate(self, id)
    }

    fn wake_signal(&self) -> Option<Arc<L::Wake>> {
        Some(RouterInbound::wake_signal(self))
    }

    fn woken(&self) {
        RouterInbound::woken(self);
    }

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

    fn south_partition(&self) -> SouthPartition {
        RouterInbound::south_partition(self)
    }
}
