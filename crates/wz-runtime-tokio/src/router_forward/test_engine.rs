// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the router's own tests run it on: an engine of the standard library's mutex, threads and
//! channels and a plain reader-writer lock ([`TestLocks`]), so that what a test sees is what the
//! router does over any engine and not what one engine's locks add, and the calls an engine makes
//! with a session's actions ([`SessionFaces`]), which the router takes as its faces.

use std::io;
use std::mem::MaybeUninit;
use std::ptr::NonNull;
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError};

use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::Duration;

use wz_router_core::router_engine::RouterEngine;
use wz_router_core::router_inbound::RouterInbound;
use wz_router_core::router_locks::RouterLocks;
use wz_router_core::session_face::SessionFace;
use wz_router_core::tables_hold::TablesHold;
use wz_runtime_core::TimeSource;
use wz_session_core::driver_loop::EventSink;
use wz_session_core::link::SessionRuntime;
use wz_session_core::plane_lock::{made_value, LockFamily, RwLockFamily};
use wz_session_core::region_partition::SouthPartition;
use wz_session_core::session_actions::SessionLinkActions;

use super::{FaceId, FaceRouter, Tables};

/// The standard library's mutex, threads and channels as a router's engine. A lock a panic left is
/// taken as it was left, as the engines' own locks are: the router's tests panic inside the tables
/// on purpose and then read what the next holder sees.
///
/// The reader-writer lock is not the standard library's: a reader of that one may wait behind a
/// writer that waits, which [`RouterLocks::read_guard`] rules out (a thread that holds a read
/// takes it again, and a step that keeps the writers out lets the readers in). A read here is
/// recursive, so it never queues behind a waiting writer; only
/// [`RouterLocks::read_behind_a_writer_waiting`] does.
#[derive(Clone, Copy, Debug)]
pub(crate) enum TestLocks {}

impl LockFamily for TestLocks {
    type Lock<T> = Mutex<T>;

    unsafe fn init_at<T>(
        place: NonNull<Mutex<T>>,
        make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: the caller hands a place for a lock, unwritten and not yet shared.
        unsafe { place.as_ptr().write(Mutex::new(made_value(make))) }
    }

    fn with<T, R>(lock: &Mutex<T>, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut lock.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl RwLockFamily for TestLocks {
    type RwLock<T> = RwLock<T>;

    unsafe fn init_rw_at<T>(
        place: NonNull<RwLock<T>>,
        make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: as for `init_at`.
        unsafe { place.as_ptr().write(RwLock::new(made_value(make))) }
    }

    fn read<T, R>(lock: &RwLock<T>, f: impl FnOnce(&T) -> R) -> R {
        f(&lock.read_recursive())
    }

    fn write<T, R>(lock: &RwLock<T>, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut lock.write())
    }
}

impl RouterLocks for TestLocks {
    type Guard<'a, T: 'a> = MutexGuard<'a, T>;
    type ReadGuard<'a, T: 'a> = RwLockReadGuard<'a, T>;
    type WriteGuard<'a, T: 'a> = RwLockWriteGuard<'a, T>;
    type Contention = &'static str;

    fn mutex<T>(value: T) -> Mutex<T> {
        Mutex::new(value)
    }

    fn rw_lock<T>(value: T) -> RwLock<T> {
        RwLock::new(value)
    }

    fn guard<'a, T: 'a>(lock: &'a Mutex<T>) -> MutexGuard<'a, T> {
        lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn try_with<T, R>(lock: &Mutex<T>, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        match lock.try_lock() {
            Ok(mut held) => Some(f(&mut held)),
            Err(TryLockError::Poisoned(poisoned)) => Some(f(&mut poisoned.into_inner())),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    fn is_held<T>(lock: &Mutex<T>) -> bool {
        matches!(lock.try_lock(), Err(TryLockError::WouldBlock))
    }

    fn read_guard<'a, T: 'a>(lock: &'a RwLock<T>) -> RwLockReadGuard<'a, T> {
        lock.read_recursive()
    }

    fn write_guard<'a, T: 'a>(lock: &'a RwLock<T>) -> RwLockWriteGuard<'a, T> {
        lock.write()
    }

    // No writer's wait is timed here, so this reader queues behind any writer that waits: a
    // thread that reads over and over must not keep a writer out for ever, and it holds no guard
    // that the writer could be waiting for.
    fn read_behind_a_writer_waiting<'a, T: 'a>(
        lock: &'a RwLock<T>,
        _longer_than: Duration,
    ) -> RwLockReadGuard<'a, T> {
        lock.read()
    }

    fn contention<T>(_lock: &RwLock<T>) -> &'static str {
        "unknown"
    }
}

/// A wake kept until it is taken: a flag and the condition its waiter waits on.
#[derive(Default)]
pub(crate) struct TestWake {
    woken: Mutex<bool>,
    changed: Condvar,
}

impl TestWake {
    /// Whether a wake came within `within`, taking it.
    pub(crate) fn take(&self, within: Duration) -> bool {
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut woken, _) = self
            .changed
            .wait_timeout_while(woken, within, |woken| !*woken)
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *woken)
    }
}

/// A node the router names to dial.
pub(crate) struct Dial {
    /// Its zid, as the wire carried it.
    pub(crate) zid: Vec<u8>,
    /// The locators it advertised.
    pub(crate) locators: Vec<String>,
}

impl RouterEngine for TestLocks {
    type Wake = TestWake;
    type DialQueue = mpsc::Sender<Dial>;
    type DialDrain = mpsc::Receiver<Dial>;
    type OffloadRefused = io::Error;
    #[cfg(feature = "router-multicast-faces")]
    type GroupTx = mpsc::Sender<wz_session_core::owned_send::OwnedSend>;
    type Runtime = super::test_session::TestRuntime;

    // No bound of its own, as a host engine stages what its configuration says.
    const REASSEMBLY_CHAIN_CAP: usize = usize::MAX;

    fn now() -> Duration {
        static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        EPOCH.get_or_init(std::time::Instant::now).elapsed()
    }

    #[cfg(feature = "transport-shm")]
    fn shm_resolver() -> Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        Arc::new(wz_shm_host::shm_reader::ShmReaderResolver::global())
    }

    #[cfg(feature = "router-multicast-faces")]
    fn group_push(
        tx: &mpsc::Sender<wz_session_core::owned_send::OwnedSend>,
        send: wz_session_core::owned_send::OwnedSend,
    ) -> bool {
        tx.send(send).is_ok()
    }

    #[cfg(feature = "transport-shm")]
    fn relay_holds(
        relay: &wz_router_core::shm_relay::ShmRelay<Self>,
    ) -> &dyn wz_session_core::extshm::ShmRelayHolds {
        relay
    }

    fn wake_new() -> TestWake {
        TestWake::default()
    }

    fn wake(wake: &TestWake) {
        *wake.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
        wake.changed.notify_all();
    }

    fn dial(queue: &mpsc::Sender<Dial>, zid: Vec<u8>, locators: Vec<String>) -> bool {
        queue.send(Dial { zid, locators }).is_ok()
    }

    fn dial_queue() -> (mpsc::Sender<Dial>, mpsc::Receiver<Dial>) {
        mpsc::channel()
    }

    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), io::Error> {
        std::thread::Builder::new()
            .name(String::from("wz-test-offload"))
            .spawn(send)
            .map(drop)
    }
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
    #[cfg(feature = "session-close-ingress")]
    fn register_joined(
        &self,
        joined: FaceId,
        primary: FaceId,
        actions: &Arc<SessionLinkActions<Self::Runtime, Self::Time>>,
    );
    /// The joined link `joined` gone.
    #[cfg(feature = "session-close-ingress")]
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
    fn read_gate(&self, id: FaceId) -> Option<Arc<<Self::Engine as RouterEngine>::Wake>>;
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

    #[cfg(feature = "session-close-ingress")]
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

    #[cfg(feature = "session-close-ingress")]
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

    fn read_gate(&self, id: FaceId) -> Option<Arc<L::Wake>> {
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
