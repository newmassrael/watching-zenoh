// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A subscription whose callback runs OFF the receive path (the receive delivery lane, one lane
//! per offloaded subscription).
//!
//! # What it is
//!
//! A [`declare_subscriber`](super::Session::declare_subscriber) callback runs on the drive loop. A
//! callback that is slow therefore holds up keepalive, lease and every other subscription of the
//! session. [`Session::declare_subscriber_offloaded`] takes the callback off the loop: the sink the
//! registry fires COPIES the sample into a bounded lane and returns, and a task of its own runs the
//! callbacks, in order, with no lock of the session held.
//!
//! # The copy is the point
//!
//! A received sample is a view over the link's receive buffer, and a reference that outlives the
//! call holds one of the link's receive slots. A slow callback holding those would hold the link's
//! receive pool, which is what taking it off the loop is for. So the sink copies the key, the
//! payload, the attachment and the encoding schema into the lane's byte area and keeps the small
//! fixed metadata beside it, and the receive buffer is free the moment the sink returns. The
//! consumer copies a sample out under the lane's own lock into a buffer it owns before it calls the
//! callback, because the callback must not run with that lock held (it may publish to a key its own
//! subscription matches, which comes back to this sink).
//!
//! # What this seam can and cannot say
//!
//! * The registry's sink returns nothing, so a refused sample is COUNTED here and not answered up the
//!   receive path: [`OffloadStats::dropped_reliable`] counts the samples that were sent reliably and
//!   lost to a full lane, which a deployment reads as an overload, and
//!   [`OffloadStats::dropped_best_effort`] the ones that asked for nothing more. Which counter a
//!   sample goes to is [`Overload::of`](wz_session_core::delivery_lane::Overload::of), the one
//!   function every host asks.
//! * The registry fires each matching sink separately, so the lane admits a sample once for each
//!   offloaded subscription it reaches and publishes it with one callback: the callback budget
//!   never binds before the event bound. This host holds ONE LANE PER OFFLOADED SUBSCRIPTION, so
//!   each has its own bounds and its own order; a lane for the whole session is a change to the
//!   session's state that this one does not need.
//! * A full lane does one of two things, and the subscription says which
//!   ([`SubscribeOptions::with_overload`], default the build's `subscriber-overload` policy).
//!   `reject` refuses the sample at the sink: the receive path is never held and the sample is
//!   lost and counted. `block` must not wait at the sink, which runs under the observer lock that
//!   the consumer's callback may be waiting for, so the sink HOLDS a copy outside the lane and
//!   returns, and the drain step the drive loop awaits after the lock is released admits the held
//!   samples in order and waits for room: the transport's own backpressure is the flow control, as
//!   it is for a buffered subscriber, and no sample is lost. A sample longer than the whole lane
//!   would wait for ever, so it is refused under either answer.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;
pub use wz_session_core::delivery_lane::copied::CopiedStats as OffloadStats;
use wz_session_core::delivery_lane::copied::{Admission, CopiedLane, LaneSample, SampleMeta};
use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::SubscriberOverload;
use wz_session_core::sink::SampleRef;

use super::buffered::{BufferedDrain, BufferedWork, RegisteredDrain};
use super::*;
use crate::sync::PlainMutex;

/// The lane of one offloaded subscription and what wakes its consumer. What the lane admits,
/// holds, refuses and takes out is the session core's ([`CopiedLane`]), as every engine's
/// offloaded subscription runs it; this host holds it under its lock and wakes a task.
pub struct OffloadLane {
    lane: PlainMutex<CopiedLane>,
    /// Wakes the consumer: a sample is published, or the lane is stopping.
    wake: Notify,
    /// Wakes the drain: the consumer finished a sample, so a held one may now fit.
    room: Notify,
}

impl OffloadLane {
    /// A lane held to the delivery-lane limits of `limits`, the snapshot of the session (or of
    /// the sessions) that feed it.
    fn new(limits: &SessionLimits) -> Self {
        Self {
            lane: PlainMutex::new(CopiedLane::new(limits)),
            wake: Notify::new(),
            room: Notify::new(),
        }
    }

    /// Copy `view` in and wake the consumer, or count why it was refused. Runs on the drive loop,
    /// under the observer lock, so it takes the lane's lock for the length of one copy and nothing
    /// else. A sample held under `block` is admitted by the drain, which the loop awaits once it
    /// has released the observer lock.
    fn admit(&self, view: &SampleRef<'_>, overload: SubscriberOverload) {
        if self.lane.with(|lane| lane.admit(view, overload)) == Admission::Admitted {
            self.wake.notify_one();
        }
    }

    /// Admit the held samples that now fit, in order, and wait for room for the one that does not.
    /// Returns when nothing is held, or the lane is stopping (what is held is then lost with it).
    ///
    /// Awaited by the drive loop after it has released the observer lock, so the wait holds up the
    /// loop and nothing else: the backpressure `block` is. It awaits only the room notification, and
    /// moves a sample in one step under the lane's lock, so a drain cancelled while it waits has
    /// taken nothing.
    async fn drain_held(&self) {
        loop {
            let (admitted, holds, stopping) = self
                .lane
                .with(|lane| (lane.admit_held(), lane.holds(), lane.is_stopping()));
            if admitted {
                self.wake.notify_one();
            }
            if !holds {
                return;
            }
            if stopping {
                self.lane.with(CopiedLane::lose_held);
                return;
            }
            self.room.notified().await;
        }
    }

    /// The sample at the head of the lane, copied out into `scratch`, and its record: `None` when no
    /// published sample is at the head.
    fn take_head(&self, scratch: &mut Vec<u8>) -> Option<SampleMeta> {
        self.lane.with(|lane| lane.take_head(scratch))
    }

    /// The callback for the head sample has run: its charges come back.
    fn complete(&self) {
        self.lane.with(CopiedLane::complete);
        // A sample that was held for room may fit now.
        self.room.notify_one();
    }

    fn stop(&self) {
        self.lane.with(CopiedLane::stop);
        self.wake.notify_one();
        self.room.notify_one();
    }

    fn is_stopped(&self) -> bool {
        self.lane.with(|lane| lane.is_stopped())
    }

    /// A snapshot of the lane.
    pub fn stats(&self) -> OffloadStats {
        self.lane.with(|lane| lane.stats())
    }
}

enum Slot<F> {
    At(F),
    /// The callback is running on the consumer: taken out so that it runs with the cell unlocked.
    Out,
    Dead,
}

/// The callback of one offloaded subscription, taken out to run and put back after, so that it may
/// undeclare its own subscription: the undeclare marks the slot dead and the put-back drops the
/// callback instead of bringing it back.
struct CallbackCell<F>(Mutex<Slot<F>>);

impl<F: FnMut(&SampleRef<'_>)> CallbackCell<F> {
    fn new(callback: F) -> Self {
        Self(Mutex::new(Slot::At(callback)))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Slot<F>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn kill(&self) {
        *self.lock() = Slot::Dead;
    }

    fn call(&self, view: &SampleRef<'_>) {
        // One guard for the whole take: a guard taken in the scrutinee lives to the end of the
        // `match`, and a second lock inside an arm would wait for it for ever.
        let taken = {
            let mut slot = self.lock();
            match std::mem::replace(&mut *slot, Slot::Out) {
                Slot::At(callback) => Some(callback),
                Slot::Out => None,
                Slot::Dead => {
                    *slot = Slot::Dead;
                    return;
                }
            }
        };
        let Some(mut callback) = taken else {
            return;
        };
        callback(view);
        let mut slot = self.lock();
        if !matches!(*slot, Slot::Dead) {
            *slot = Slot::At(callback);
        }
    }
}

impl BufferedDrain for OffloadLane {
    fn drain(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(self.drain_held())
    }
}

/// Stops the lane when the consumer ends, however it ends: a callback that panics ends the task, and
/// a lane nobody empties would fill and refuse without saying why.
struct StopOnDrop(Arc<OffloadLane>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}

async fn consume<F: FnMut(&SampleRef<'_>) + Send + 'static>(
    lane: Arc<OffloadLane>,
    cell: Arc<CallbackCell<F>>,
) {
    let _stop = StopOnDrop(lane.clone());
    let mut scratch: Vec<u8> = Vec::new();
    loop {
        while let Some(meta) = lane.take_head(&mut scratch) {
            let sample = LaneSample::of(&scratch, &meta);
            cell.call(&sample.record());
            lane.complete();
        }
        if lane.is_stopped() {
            return;
        }
        lane.wake.notified().await;
    }
}

/// Why [`Session::declare_subscriber_offloaded`] declared nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OffloadError {
    /// The subscription could not be declared; the reason is the plain subscriber's.
    Subscribe(SubscribeError),
    /// There is no tokio runtime to run the consumer on: the call is made off a runtime.
    NoRuntime,
}

/// A subscription whose callback runs on a task of its own, over a bounded lane.
///
/// Dropping it undeclares the subscription and ends the task: the callback does not run for a
/// sample that was waiting at that moment, as it does not for a sample after an undeclare.
pub struct OffloadedSubscriber<R: SessionRuntime = TokioRuntime> {
    subscriber: Option<Subscriber<R>>,
    lane: Arc<OffloadLane>,
    on_drop: Box<dyn Fn() + Send + Sync>,
}

impl<R: SessionRuntime> OffloadedSubscriber<R> {
    /// The subscription this callback is behind.
    pub fn subscriber(&self) -> &Subscriber<R> {
        self.subscriber.as_ref().expect("held until dropped")
    }

    /// A snapshot of the lane: what waits, what was refused and why.
    pub fn stats(&self) -> OffloadStats {
        self.lane.stats()
    }
}

impl<R: SessionRuntime> Drop for OffloadedSubscriber<R> {
    fn drop(&mut self) {
        // The subscription first, so that nothing fires into a lane that is being stopped and is
        // counted as refused for it.
        drop(self.subscriber.take());
        (self.on_drop)();
        self.lane.stop();
    }
}

/// Why [`DetachedOffload::spawn`] made nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetachedOffloadError {
    /// `block` was asked for. A held sample waits for a drain that a session's loop awaits, and a
    /// detached lane is fed from sinks on several sessions (or on none, for a delivery the session
    /// makes to itself on the caller's thread), so no loop owns that wait and the sample would be
    /// held for ever.
    BlockHasNoDrain,
}

/// A callback behind a lane of its own, fed by sinks the host places itself.
///
/// [`Session::declare_subscriber_offloaded`] places its one sink on one session and registers the
/// lane's drain on that session's loop. A host that fans one subscription over several sessions
/// (one for each face, the local plane, a joined group) places an [`OffloadFeed`] on each, and the
/// samples of all of them wait in this one lane in the order they were admitted, for one consumer.
/// It takes only the answers that never hold the receive path, `reject` and `keep-latest`
/// ([`DetachedOffloadError::BlockHasNoDrain`]).
///
/// Dropping it stops the lane and drops the callback; a sink that outlives it has its samples
/// refused as the lane's stopping refusals.
pub struct DetachedOffload {
    lane: Arc<OffloadLane>,
    overload: SubscriberOverload,
    on_drop: Box<dyn Fn() + Send + Sync>,
}

/// One sink of a [`DetachedOffload`], cloned for each place samples arrive.
#[derive(Clone)]
pub struct OffloadFeed {
    lane: Arc<OffloadLane>,
    overload: SubscriberOverload,
}

impl OffloadFeed {
    /// Copy `view` into the lane and wake the consumer, or count why it was refused. Never waits.
    pub fn admit(&self, view: &SampleRef<'_>) {
        self.lane.admit(view, self.overload);
    }
}

impl DetachedOffload {
    /// Start the consumer of a new lane on `runtime`; `callback` runs there for each admitted
    /// sample, in order, with no lock of a session held. The lane is held to the delivery-lane
    /// limits of `limits`, the snapshot of the session the subscription is declared on.
    pub fn spawn(
        runtime: &tokio::runtime::Handle,
        limits: &SessionLimits,
        overload: SubscriberOverload,
        callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
    ) -> Result<Self, DetachedOffloadError> {
        if overload == SubscriberOverload::Block {
            return Err(DetachedOffloadError::BlockHasNoDrain);
        }
        let lane = Arc::new(OffloadLane::new(limits));
        let cell = Arc::new(CallbackCell::new(callback));
        runtime.spawn(crate::runtime_pool::in_caller_span(consume(
            lane.clone(),
            cell.clone(),
        )));
        Ok(Self {
            lane,
            overload,
            on_drop: Box::new(move || cell.kill()),
        })
    }

    /// A sink that feeds this lane.
    pub fn feed(&self) -> OffloadFeed {
        OffloadFeed {
            lane: self.lane.clone(),
            overload: self.overload,
        }
    }

    /// What a full lane does: the answer it was started with.
    pub fn overload(&self) -> SubscriberOverload {
        self.overload
    }

    /// A snapshot of the lane: what waits, what was refused and why.
    pub fn stats(&self) -> OffloadStats {
        self.lane.stats()
    }
}

impl Drop for DetachedOffload {
    fn drop(&mut self) {
        (self.on_drop)();
        self.lane.stop();
    }
}

impl<R: SessionRuntime, T: TimeSource> Session<R, T, Unicast> {
    /// Declare a subscriber whose callback runs OFF the drive loop (the receive delivery lane).
    ///
    /// Each matching sample is copied into a lane of at most `DELIVERY_LANE_EVENTS` samples and
    /// `DELIVERY_LANE_BYTES` bytes, as the limits this session was opened with state them, and the
    /// callback runs on a task of its own, in order, with no lock of the session held, so it may
    /// declare, undeclare, publish or query.
    ///
    /// What a full lane does is `options`' [`SubscribeOptions::overload`]: under `reject` the sample
    /// is refused, counted by reason in [`OffloadedSubscriber::stats`] and lost, and the receive
    /// path is never held; under `block` the sample waits outside the lane and the drive loop waits
    /// for room, so nothing is lost and a slow callback slows the session instead. The drive loop
    /// awaits that wait on its own (`drive_session_until_terminal*` drain this session's buffered
    /// work every iteration); an embedder driving a loop of its own awaits
    /// [`Session::drain_buffered`].
    ///
    /// Call it on a tokio runtime: the consumer is a task.
    pub fn declare_subscriber_offloaded(
        &self,
        keyexpr: impl Into<String>,
        options: SubscribeOptions,
        callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
    ) -> Result<OffloadedSubscriber<R>, OffloadError>
    where
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
        <R as SessionRuntime>::IterationWork: BufferedWork,
    {
        let runtime = tokio::runtime::Handle::try_current().map_err(|_| OffloadError::NoRuntime)?;
        let lane = Arc::new(OffloadLane::new(&self.actions().params.limits));
        let cell = Arc::new(CallbackCell::new(callback));
        let overload = options.overload_by(self.policy());
        let sink_lane = lane.clone();
        let subscriber = self
            .declare_subscriber(keyexpr, options, move |view| {
                sink_lane.admit(view, overload)
            })
            .map_err(OffloadError::Subscribe)?;
        // Registered on the kernel, as a buffered subscription is, so the loop finds it unasked.
        // The registry holds it weakly: the lane the handle keeps is what keeps it alive.
        let drain: Arc<dyn BufferedDrain> = lane.clone();
        self.transport
            .core
            .iteration_work
            .register(&RegisteredDrain::of(drain));
        runtime.spawn(crate::runtime_pool::in_caller_span(consume(
            lane.clone(),
            cell.clone(),
        )));
        Ok(OffloadedSubscriber {
            subscriber: Some(subscriber),
            lane,
            on_drop: Box::new(move || cell.kill()),
        })
    }
}

#[cfg(test)]
mod detached_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};
    use wz_session_core::caps;
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::sample_kind::SampleKind;

    type Seen = Arc<Mutex<Vec<(u16, ThreadId)>>>;

    /// What a lane holds under the build's limits: a sample in each of its slots.
    const EVENTS: usize = caps::DELIVERY_LANE_EVENTS;

    /// Admit a reliable sample on key `k` whose payload is `n`, little-endian.
    fn admit_n(feed: &OffloadFeed, n: u16) {
        let payload = n.to_le_bytes();
        feed.admit(&SampleRef::new(
            "k",
            &payload,
            SampleKind::Put,
            Reliability::Reliable,
        ));
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime")
    }

    /// What the callback saw, and the gate its first call waits at.
    struct Gate {
        seen: Seen,
        entered: mpsc::Receiver<()>,
        release: mpsc::Sender<()>,
    }

    /// Start a lane whose callback records each payload and its thread, and whose FIRST call waits
    /// until the test releases it, so the lane fills behind a head that is being delivered.
    fn gated_lane(
        rt: &tokio::runtime::Runtime,
        overload: SubscriberOverload,
    ) -> (DetachedOffload, Gate) {
        gated_lane_under(rt, &SessionLimits::defaults(), overload)
    }

    /// `gated_lane`, with a lane held to `limits`.
    fn gated_lane_under(
        rt: &tokio::runtime::Runtime,
        limits: &SessionLimits,
        overload: SubscriberOverload,
    ) -> (DetachedOffload, Gate) {
        let seen: Seen = Arc::default();
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let record = seen.clone();
        let mut first = true;
        let offload = DetachedOffload::spawn(rt.handle(), limits, overload, move |view| {
            let mut payload = [0u8; 2];
            view.payload.copy_into(&mut payload);
            let n = u16::from_le_bytes(payload);
            record
                .lock()
                .unwrap()
                .push((n, std::thread::current().id()));
            if first {
                first = false;
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(10));
            }
        })
        .expect("a lane that does not block starts");
        (
            offload,
            Gate {
                seen,
                entered,
                release,
            },
        )
    }

    fn wait_for(seen: &Seen, count: usize) -> Vec<(u16, ThreadId)> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let now = seen.lock().unwrap().clone();
            if now.len() >= count || Instant::now() > deadline {
                return now;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    struct DropFlag(Arc<AtomicBool>);

    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// `block` is refused, and the callback it was given is dropped rather than kept.
    #[test]
    fn a_detached_lane_refuses_block_and_drops_the_callback() {
        let rt = runtime();
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = DropFlag(dropped.clone());
        let refused = DetachedOffload::spawn(
            rt.handle(),
            &SessionLimits::defaults(),
            SubscriberOverload::Block,
            move |_| {
                let _ = &flag;
            },
        );
        assert_eq!(refused.err(), Some(DetachedOffloadError::BlockHasNoDrain));
        assert!(
            dropped.load(Ordering::SeqCst),
            "the refused callback is not kept"
        );
    }

    /// Under `reject`, the lane holds `EVENTS` samples counting the one being delivered, refuses
    /// the rest by reason and as reliable losses, and the callback runs on the runtime's thread,
    /// in the order the samples were admitted.
    #[test]
    fn a_detached_lane_under_reject_refuses_past_its_events_and_delivers_off_the_caller() {
        let rt = runtime();
        let (offload, gate) = gated_lane(&rt, SubscriberOverload::Reject);
        let feed = offload.feed();
        admit_n(&feed, 0);
        gate.entered
            .recv_timeout(Duration::from_secs(10))
            .expect("the consumer took the first sample");
        let extra = 3u16;
        for n in 1..(EVENTS as u16 + extra) {
            admit_n(&feed, n);
        }
        let full = offload.stats();
        assert_eq!(full.lane.queued_events, EVENTS);
        assert_eq!(full.lane.refused.events_full, usize::from(extra));
        assert_eq!(full.dropped_reliable, usize::from(extra));
        assert_eq!(full.dropped_best_effort, 0);
        gate.release.send(()).unwrap();
        let seen = wait_for(&gate.seen, EVENTS);
        let order: Vec<u16> = seen.iter().map(|(n, _)| *n).collect();
        let expected: Vec<u16> = (0..EVENTS as u16).collect();
        assert_eq!(order, expected);
        let here = std::thread::current().id();
        assert!(seen.iter().all(|(_, thread)| *thread != here));
    }

    /// Under `keep-latest`, each sample past a full lane takes out the newest one queued behind
    /// the head, so the last sample admitted is the last one delivered.
    #[test]
    fn a_detached_lane_under_keep_latest_delivers_the_last_sample_admitted() {
        let rt = runtime();
        let (offload, gate) = gated_lane(&rt, SubscriberOverload::KeepLatest);
        let feed = offload.feed();
        admit_n(&feed, 0);
        gate.entered
            .recv_timeout(Duration::from_secs(10))
            .expect("the consumer took the first sample");
        let extra = 3u16;
        let last = EVENTS as u16 + extra - 1;
        for n in 1..=last {
            admit_n(&feed, n);
        }
        let full = offload.stats();
        assert_eq!(full.lane.evicted, usize::from(extra));
        assert_eq!(full.lane.refused.total, 0);
        assert_eq!(full.dropped_reliable, usize::from(extra));
        gate.release.send(()).unwrap();
        let seen = wait_for(&gate.seen, EVENTS);
        let order: Vec<u16> = seen.iter().map(|(n, _)| *n).collect();
        assert_eq!(order.len(), EVENTS);
        assert_eq!(order.last(), Some(&last));
        let kept: Vec<u16> = (0..EVENTS as u16 - 1).collect();
        assert_eq!(&order[..EVENTS - 1], kept.as_slice());
    }

    /// Dropping the handle stops the lane: a sink that outlives it is refused as stopping.
    #[test]
    fn a_feed_that_outlives_its_lane_is_refused_as_stopping() {
        let rt = runtime();
        let offload = DetachedOffload::spawn(
            rt.handle(),
            &SessionLimits::defaults(),
            SubscriberOverload::Reject,
            |_| {},
        )
        .expect("starts");
        let feed = offload.feed();
        drop(offload);
        admit_n(&feed, 7);
        assert_eq!(feed.lane.stats().lane.refused.stopping, 1);
    }

    /// The lane is held to the limits it is handed: the events, bytes and callback budget a
    /// snapshot states where the build lets a snapshot state them, and the build's values where it
    /// keeps its own.
    #[test]
    fn a_detached_lane_takes_the_delivery_lane_limits_it_is_handed() {
        let rt = runtime();
        let mut limits = SessionLimits::defaults();
        let events = limits
            .select_delivery_lane_events(Quota::at_most(2))
            .is_ok();
        let bytes = limits.select_delivery_lane_bytes(16).is_ok();
        let callbacks = limits
            .select_delivery_lane_callbacks(Quota::at_most(3))
            .is_ok();
        let offload =
            DetachedOffload::spawn(rt.handle(), &limits, SubscriberOverload::Reject, |_| {})
                .expect("starts");
        let lane = offload.stats().lane;
        let held_events = if events { 2 } else { EVENTS };
        assert_eq!(lane.event_capacity, held_events);
        let held_bytes = if bytes { 16 } else { caps::DELIVERY_LANE_BYTES };
        assert_eq!(lane.byte_capacity, held_bytes);
        let held_callbacks = if callbacks {
            3
        } else {
            caps::DELIVERY_LANE_CALLBACKS
        };
        assert_eq!(lane.callback_budget, held_callbacks);
    }

    /// A lane held to two events refuses the third sample while the first is being delivered, and
    /// the refusal leaves the two it holds in place.
    #[test]
    fn a_detached_lane_held_to_two_events_refuses_the_third() {
        let rt = runtime();
        let mut limits = SessionLimits::defaults();
        if limits
            .select_delivery_lane_events(Quota::at_most(2))
            .is_err()
        {
            // A build that keeps the build's value alone refuses the statement itself.
            return;
        }
        let (offload, gate) = gated_lane_under(&rt, &limits, SubscriberOverload::Reject);
        let feed = offload.feed();
        admit_n(&feed, 0);
        gate.entered
            .recv_timeout(Duration::from_secs(10))
            .expect("the consumer took the first sample");
        admit_n(&feed, 1);
        admit_n(&feed, 2);
        let full = offload.stats();
        assert_eq!(full.lane.queued_events, 2);
        assert_eq!(full.lane.refused.events_full, 1);
        assert_eq!(full.dropped_reliable, 1);
        gate.release.send(()).unwrap();
        let seen = wait_for(&gate.seen, 2);
        let order: Vec<u16> = seen.iter().map(|(n, _)| *n).collect();
        assert_eq!(order, vec![0, 1]);
    }
}
