// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A host's locks, wake and dial queue as a router's engine ([`HostRouter`]): the host's mutex
//! and condition (`wz-host-sync`), the standard library's channel, and a reader-writer lock whose read is taken again
//! while a writer waits. An engine of a host runs the router over it and names, through
//! [`HostSide`], only what is its own: the runtime the node's link registry is kept on, the bound
//! of its reassembly, where a long send runs, and its groups and shared memory.
//!
//! A lock a panic left is taken as it was left: the tables a holder panicked inside are read by the
//! next holder as they are, as every engine's own locks give them.

use core::convert::Infallible;
use core::fmt;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
use core::time::Duration;
use std::sync::mpsc;

use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use wz_host_sync::{Condvar, Mutex, MutexGuard};
use wz_session_core::plane_lock::{made_value, LockFamily, RwLockFamily};

use crate::router_engine::RouterEngine;
use crate::router_locks::RouterLocks;

/// What a host engine names to run a router over [`HostRouter`]: what is the engine's own.
pub trait HostSide: 'static {
    /// The engine's runtime services ([`RouterEngine::Runtime`]).
    type Runtime: wz_runtime_core::Runtime;

    /// Why a send handed to [`offload`](Self::offload) could not be started.
    type OffloadRefused: fmt::Display;

    /// What the router sends a multicast group's publications through
    /// ([`RouterEngine::GroupTx`]).
    #[cfg(feature = "router-multicast-faces")]
    type GroupTx: Send + 'static;

    /// Run `send` off the routing thread, or on it ([`RouterEngine::offload`]).
    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), Self::OffloadRefused>;

    /// Put `send` on the group `tx` is the producer of ([`RouterEngine::group_push`]).
    #[cfg(feature = "router-multicast-faces")]
    fn group_push(tx: &Self::GroupTx, send: wz_session_core::owned_send::OwnedSend) -> bool;

    /// The engine's reader of the process's shared-memory segments
    /// ([`RouterEngine::shm_resolver`]).
    #[cfg(feature = "transport-shm")]
    fn shm_resolver() -> std::sync::Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync>;
}

/// The host's locks as a router family, and with a [`HostSide`] `S`, the router's engine. A
/// name that holds nothing: no value of it is ever made.
///
/// The reader-writer lock is not the standard library's: a reader of that one may wait behind a
/// writer that waits, which [`RouterLocks::read_guard`] rules out (a thread that holds a read
/// takes it again, and a step that keeps the writers out lets the readers in). A read here is
/// recursive, so it never queues behind a waiting writer; only
/// [`RouterLocks::read_behind_a_writer_waiting`] does.
pub struct HostRouter<S = ()>(Infallible, PhantomData<fn() -> S>);

impl<S> Clone for HostRouter<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for HostRouter<S> {}

impl<S> fmt::Debug for HostRouter<S> {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {}
    }
}

impl<S: 'static> LockFamily for HostRouter<S> {
    type Lock<T> = Mutex<T>;

    unsafe fn init_at<T>(
        place: NonNull<Mutex<T>>,
        make: impl FnOnce(&mut MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: the caller hands a place for a lock, unwritten and not yet shared.
        unsafe { place.as_ptr().write(Mutex::new(made_value(make))) }
    }

    fn with<T, R>(lock: &Mutex<T>, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut lock.lock())
    }
}

impl<S: 'static> RwLockFamily for HostRouter<S> {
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

impl<S: 'static> RouterLocks for HostRouter<S> {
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
        lock.lock()
    }

    fn try_with<T, R>(lock: &Mutex<T>, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        lock.try_lock().map(|mut held| f(&mut held))
    }

    fn is_held<T>(lock: &Mutex<T>) -> bool {
        lock.try_lock().is_none()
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

/// A wake kept until it is taken: a flag and the condition its waiter waits on, and what else
/// a wake tells where the engine's own wait is not that condition ([`Self::tell_also`]).
#[derive(Default)]
pub struct HostWake {
    woken: Mutex<bool>,
    changed: Condvar,
    also: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl HostWake {
    /// Whether a wake came within `within`, taking it.
    pub fn take(&self, within: Duration) -> bool {
        let woken = self.woken.lock();
        let (mut woken, _) = self
            .changed
            .wait_timeout_while(woken, within, |woken| !*woken);
        core::mem::take(&mut *woken)
    }

    /// Wake the one that waits, or, when none waits now, the next to wait, and tell what
    /// [`Self::tell_also`] was handed.
    pub fn wake(&self) {
        *self.woken.lock() = true;
        self.changed.notify_all();
        if let Some(tell) = self.also.get() {
            tell();
        }
    }

    /// Have every wake from now on call `tell` too, on the thread that wakes, after the flag is
    /// set: what an engine whose read waits on its own wait (not this condition) is told by. Like
    /// a link's room notice, `tell` must do no more than wake a task. `false`, with nothing
    /// changed, where a `tell` was handed before.
    pub fn tell_also(&self, tell: impl Fn() + Send + Sync + 'static) -> bool {
        self.also.set(Box::new(tell)).is_ok()
    }
}

/// A node the router names to dial.
pub struct HostDial {
    /// Its zid, as the wire carried it.
    pub zid: Vec<u8>,
    /// The locators it advertised.
    pub locators: Vec<String>,
}

/// Where the router puts the nodes it names to dial ([`RouterEngine::DialQueue`]): a channel the
/// engine drains, and the wake of an engine whose step waits on its router's wake, rung after each
/// node is queued. The router names a node while it reads a face, where nothing else wakes that
/// step, so a node queued without it would wait for whatever wakes the engine next.
pub struct HostDialQueue {
    tx: mpsc::Sender<HostDial>,
    wake: Option<std::sync::Arc<HostWake>>,
}

impl HostDialQueue {
    /// A queue into `tx` that rings `wake` after each node it is handed.
    pub fn waking(tx: mpsc::Sender<HostDial>, wake: std::sync::Arc<HostWake>) -> Self {
        Self {
            tx,
            wake: Some(wake),
        }
    }

    /// Queue `dial`, then ring the wake: `false`, with nothing rung, when the end that drains
    /// the queue is gone.
    pub fn send(&self, dial: HostDial) -> bool {
        if self.tx.send(dial).is_err() {
            return false;
        }
        if let Some(wake) = &self.wake {
            wake.wake();
        }
        true
    }
}

impl<S: HostSide> RouterEngine for HostRouter<S> {
    type Wake = HostWake;
    type DialQueue = HostDialQueue;
    type DialDrain = mpsc::Receiver<HostDial>;
    type OffloadRefused = S::OffloadRefused;
    #[cfg(feature = "router-multicast-faces")]
    type GroupTx = S::GroupTx;
    type Runtime = S::Runtime;

    #[cfg(feature = "transport-shm")]
    fn shm_resolver() -> std::sync::Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        S::shm_resolver()
    }

    #[cfg(feature = "router-multicast-faces")]
    fn group_push(tx: &S::GroupTx, send: wz_session_core::owned_send::OwnedSend) -> bool {
        S::group_push(tx, send)
    }

    #[cfg(feature = "transport-shm")]
    fn relay_holds(
        relay: &crate::shm_relay::ShmRelay<Self>,
    ) -> &dyn wz_session_core::extshm::ShmRelayHolds {
        relay
    }

    fn wake_new() -> HostWake {
        HostWake::default()
    }

    fn wake(wake: &HostWake) {
        wake.wake();
    }

    fn dial(queue: &HostDialQueue, zid: Vec<u8>, locators: Vec<String>) -> bool {
        queue.send(HostDial { zid, locators })
    }

    fn dial_queue() -> (HostDialQueue, mpsc::Receiver<HostDial>) {
        let (tx, rx) = mpsc::channel();
        (HostDialQueue { tx, wake: None }, rx)
    }

    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), S::OffloadRefused> {
        S::offload(send)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router_locks::LockCell;
    use std::format;

    /// A cell answers the value it was last given, a replace answers the one before it, and an
    /// update answers the value it made and leaves it there. Turned red by a cell method that
    /// writes another value than it is given or answers the wrong side of a replace.
    #[test]
    fn a_cell_answers_what_it_was_last_given() {
        let cell = LockCell::<HostRouter, u64>::new(3);
        assert_eq!(cell.get(), 3);
        cell.set(4);
        assert_eq!(cell.get(), 4);
        assert_eq!(
            cell.replace(9),
            4,
            "a replace answers the value it took the place of"
        );
        assert_eq!(cell.get(), 9);
        assert_eq!(cell.update(|value| value + 1), 10);
        assert_eq!(cell.get(), 10);
        assert_eq!(format!("{cell:?}"), "LockCell(10)");
    }

    /// A cell is shared by threads through the family's lock: every update of every thread is
    /// counted. Turned red by an update that reads and writes under two holds of the lock.
    #[test]
    fn the_updates_of_two_threads_are_each_counted() {
        let cell = LockCell::<HostRouter, u64>::new(0);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    for _ in 0..1000 {
                        cell.update(|value| value + 1);
                    }
                });
            }
        });
        assert_eq!(cell.get(), 2000);
    }

    /// Each hold of the family is of its kind, asked of the lock while it stands: a read, however
    /// it is taken, lets another reader in and no writer; a write lets neither in and the next
    /// read sees what it left; a held mutex reads as held and is not taken by a take that does not
    /// wait. The CONTROL is each lock with no one holding it. Turned red by a read that takes the
    /// lock alone, a write that shares it, or a mutex answered for as free while it is held.
    #[test]
    fn each_hold_of_the_family_is_of_its_kind() {
        type Host = HostRouter;
        let lock = Host::rw_lock(5u64);
        let lets_in = || {
            // Each guard is let go of before the next is asked for.
            let reader = lock.try_read_recursive().is_some();
            let writer = lock.try_write().is_some();
            (reader, writer)
        };
        assert_eq!(lets_in(), (true, true), "CONTROL: no one holds it");
        assert_eq!(
            Host::read(&lock, |value| (*value, lets_in())),
            (5, (true, false))
        );
        let read = Host::read_guard(&lock);
        assert_eq!((*read, lets_in()), (5, (true, false)));
        drop(read);
        let read = Host::read_behind_a_writer_waiting(&lock, Duration::ZERO);
        assert_eq!((*read, lets_in()), (5, (true, false)));
        drop(read);
        let mut write = Host::write_guard(&lock);
        *write += 1;
        assert_eq!(lets_in(), (false, false));
        drop(write);
        assert_eq!(
            Host::write(&lock, |value| {
                *value *= 3;
                lets_in()
            }),
            (false, false)
        );
        assert_eq!(Host::read(&lock, |value| *value), 18);

        let mutex = <Host as RouterLocks>::mutex(1u64);
        assert!(!Host::is_held(&mutex), "CONTROL: no one holds it");
        let mut held = Host::guard(&mutex);
        *held += 1;
        assert!(Host::is_held(&mutex));
        assert_eq!(Host::try_with(&mutex, |value| *value), None);
        drop(held);
        assert_eq!(Host::try_with(&mutex, |value| *value), Some(2));
        assert_eq!(Host::with(&mutex, |value| *value), 2);
    }

    /// A wake given before the wait is taken by it, and two wakes before one wait are taken as
    /// one. Turned red by a wake that is lost when no one waits, or counted.
    #[test]
    fn a_wake_is_kept_until_it_is_taken_once() {
        let wake = HostWake::default();
        assert!(!wake.take(Duration::ZERO), "CONTROL: no wake was given");
        wake.wake();
        wake.wake();
        assert!(wake.take(Duration::ZERO), "the wake given is taken");
        assert!(
            !wake.take(Duration::ZERO),
            "two wakes before a wait are taken as one"
        );
    }

    /// A wake tells what it was handed besides keeping itself for its waiter, every time, and a
    /// second hand is refused with the first kept. Turned red by a wake that tells nothing, tells
    /// before its flag is set (the waiter it rouses would find no wake), or a second hand that
    /// replaces the first.
    #[test]
    fn a_wake_tells_what_it_was_handed_after_its_flag_is_set() {
        let wake = std::sync::Arc::new(HostWake::default());
        let told = std::sync::Arc::new(Mutex::new(Vec::new()));
        let (seen, into) = (std::sync::Arc::downgrade(&wake), told.clone());
        assert!(wake.tell_also(move || {
            let flagged = seen.upgrade().is_some_and(|wake| *wake.woken.lock());
            into.lock().push(flagged);
        }));
        assert!(
            !wake.tell_also(|| unreachable!("a second hand is refused")),
            "a second hand is refused"
        );
        wake.wake();
        wake.wake();
        assert_eq!(*told.lock(), [true, true], "each wake told, flag set");
        assert!(
            wake.take(Duration::ZERO),
            "CONTROL: the wake is still kept for its waiter"
        );
    }

    /// A node queued on a waking queue is there to drain and rings the queue's wake; one queued
    /// once the draining end is gone is refused and rings nothing. The CONTROL is a queue with no
    /// wake, as `RouterEngine::dial_queue` makes one, which queues the node all the same. Turned red by a queue that
    /// rings before the node is there, rings for a refused one, or does not ring.
    #[test]
    fn a_node_queued_to_dial_rings_the_queues_wake() {
        let dial = |at: u8| HostDial {
            zid: vec![at],
            locators: vec![format!("tcp/10.0.0.{at}:7447")],
        };
        let wake = std::sync::Arc::new(HostWake::default());
        let (tx, rx) = mpsc::channel();
        let queue = HostDialQueue::waking(tx, std::sync::Arc::clone(&wake));
        assert!(!wake.take(Duration::ZERO), "CONTROL: nothing rang yet");
        assert!(queue.send(dial(2)));
        assert!(wake.take(Duration::ZERO), "the queued node rang the wake");
        assert_eq!(rx.try_recv().map(|queued| queued.zid), Ok(vec![2]));
        drop(rx);
        assert!(!queue.send(dial(3)), "the draining end is gone");
        assert!(!wake.take(Duration::ZERO), "a refused node rings nothing");

        let (tx, rx) = mpsc::channel();
        let plain = HostDialQueue { tx, wake: None };
        assert!(plain.send(dial(4)), "CONTROL: a queue with no wake queues");
        assert_eq!(rx.try_recv().map(|queued| queued.zid), Ok(vec![4]));
    }
}
