// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A subscriber whose callback runs off the receive path, as C doors (`rx-callback-offload`, the
//! receive delivery lane).
//!
//! ## What the door does
//!
//! [`wz_capi_c_declare_subscriber_offloaded`] is `z_declare_subscriber` with one more argument,
//! the answer a full lane gives. Every place a sample of the subscription arrives (each face, the
//! session's own puts, a joined group) copies it into ONE lane of `DELIVERY_LANE_EVENTS` samples
//! and `DELIVERY_LANE_BYTES` bytes and returns; the C callback runs on a thread of the
//! subscriber's own, one sample after another in the order they were admitted, with no lock of the
//! session held. A slow callback then holds up its own lane and nothing else: not the read task of
//! a session, not the drive thread of a face, not the thread that made a put, and not another
//! offloaded subscriber, which a thread shared by several would make it wait for. The lane is the
//! session core's ([`CopiedLane`]), the one every engine's offloaded subscription runs, so the door
//! is the same on either engine and names neither.
//!
//! ## The answers it takes, and the one it refuses
//!
//! `reject` refuses a sample the lane has no room for and counts it; `keep-latest` takes out the
//! newest samples queued behind the one being delivered until the new one fits. Neither ever holds
//! the receive path. `block` is refused with `Z_EUNAVAILABLE`: it makes the receive path wait for
//! room in a drain step that a session's drive loop awaits, and this ABI's subscription is fed by
//! several sessions and by puts on the caller's thread, so there is no one loop whose wait it
//! would be. A declaration that states nothing (NULL, or the `_default` statement) takes `reject`,
//! the answer every build of this door can give. `WZ_CAPI_C_OVERLOAD_BUILD` asks for the
//! `subscriber-overload` policy of the session's snapshot by name, and is refused on a session
//! whose policy is `block`.
//!
//! What the lane holds, refused and took out is read with
//! [`wz_capi_c_subscriber_offload_stats`]. Undeclaring the subscriber stops the lane and waits for
//! its thread, so the C `drop(context)` has run when the undeclare returns: a sample waiting at
//! that moment is not delivered, as a sample after an undeclare is not. An undeclare made from the
//! callback itself does not wait for its own thread, which ends when the callback returns.
//!
//! ## Its memory
//!
//! Everything the lane will ever hold is taken as the subscriber is declared: the bytes that wait
//! and those of the sample being delivered, the closure, and the thread's record. A heap with no
//! room for any of them refuses the declaration with `Z_EUNAVAILABLE`, and a sample delivered
//! takes no memory of the lane's.

use crate::abi::{
    z_loaned_keyexpr_t, z_loaned_session_t, z_loaned_subscriber_t, z_moved_closure_sample_t,
    z_owned_subscriber_t,
};
use crate::ffi::guarded;
use crate::result::{ZResult, Z_EINVAL, Z_ENULL, Z_OK};
use crate::session::session_handle;
use crate::sub::{declare_subscriber_delivered, offload_of, z_subscriber_options_t, Delivery};

use wz_host_sync::{Condvar, Mutex, MutexGuard, Thread, ThreadRole};

use wz_session_core::bounded::heap_box;
use wz_session_core::delivery_lane::copied::{Admission, CopiedLane, CopiedStats, LaneSample};
use wz_session_core::kept::Shared;
use wz_session_core::limits::SessionLimits;
use wz_session_core::link_restriction::LinkRestriction;
use wz_session_core::policy::{SessionPolicy, SubscriberOverload};
use wz_session_core::sink::SampleRef;

/// The `subscriber-overload` policy of the session, asked for by name: refused where that is
/// `block`.
pub const WZ_CAPI_C_OVERLOAD_BUILD: u8 = 0;
/// `block`: refused by this door (see the module note).
pub const WZ_CAPI_C_OVERLOAD_BLOCK: u8 = 1;
/// `reject`: a sample the lane has no room for is refused and counted. What a declaration that
/// states nothing takes.
pub const WZ_CAPI_C_OVERLOAD_REJECT: u8 = 2;
/// `keep-latest`: the newest samples queued behind the head are taken out until it fits.
pub const WZ_CAPI_C_OVERLOAD_KEEP_LATEST: u8 = 3;

/// What an offloaded subscriber declaration states beside the zenoh-c options.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct wz_capi_c_offload_options_t {
    /// One of the `WZ_CAPI_C_OVERLOAD_*` values.
    pub overload: u8,
}

/// A snapshot of an offloaded subscriber's lane.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct wz_capi_c_offload_stats_t {
    /// Samples in the lane, the one being delivered included.
    pub queued_events: u64,
    /// The `DELIVERY_LANE_EVENTS` limit.
    pub event_capacity: u64,
    /// Bytes charged for the samples in the lane.
    pub pending_bytes: u64,
    /// The `DELIVERY_LANE_BYTES` limit.
    pub byte_capacity: u64,
    /// Samples refused because every event slot was taken.
    pub refused_events_full: u64,
    /// Samples refused because their bytes did not fit.
    pub refused_bytes_full: u64,
    /// Samples refused because the lane was stopping.
    pub refused_stopping: u64,
    /// Samples admitted and taken out again for a newer one (`keep-latest`).
    pub evicted: u64,
    /// Samples sent reliably that were lost to the lane, refused or taken out.
    pub dropped_reliable: u64,
    /// Samples sent best-effort that were lost to the lane, refused or taken out.
    pub dropped_best_effort: u64,
    /// The answer the lane gives when it is full, as a `WZ_CAPI_C_OVERLOAD_*` value.
    pub overload: u8,
}

/// The answer a C value states under `policy`, the snapshot of the session the subscriber is
/// declared on, or `None` for a value that names none.
fn overload_of(value: u8, policy: &SessionPolicy) -> Option<SubscriberOverload> {
    match value {
        WZ_CAPI_C_OVERLOAD_BUILD => Some(policy.subscriber_overload()),
        WZ_CAPI_C_OVERLOAD_BLOCK => Some(SubscriberOverload::Block),
        WZ_CAPI_C_OVERLOAD_REJECT => Some(SubscriberOverload::Reject),
        WZ_CAPI_C_OVERLOAD_KEEP_LATEST => Some(SubscriberOverload::KeepLatest),
        _ => None,
    }
}

/// Whether a C value names an answer, whichever session it is asked of.
fn names_an_answer(value: u8) -> bool {
    matches!(
        value,
        WZ_CAPI_C_OVERLOAD_BUILD
            | WZ_CAPI_C_OVERLOAD_BLOCK
            | WZ_CAPI_C_OVERLOAD_REJECT
            | WZ_CAPI_C_OVERLOAD_KEEP_LATEST
    )
}

/// The C value of an answer.
fn overload_value(overload: SubscriberOverload) -> u8 {
    match wz_session_core::policy_binding::in_build(overload) {
        SubscriberOverload::Block => WZ_CAPI_C_OVERLOAD_BLOCK,
        SubscriberOverload::Reject => WZ_CAPI_C_OVERLOAD_REJECT,
        SubscriberOverload::KeepLatest => WZ_CAPI_C_OVERLOAD_KEEP_LATEST,
    }
}

fn wide(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// A lane and what wakes the thread that empties it.
struct WokenLane {
    lane: Mutex<CopiedLane>,
    /// Wakes the consumer: a sample is published, or the lane is stopping.
    wake: Condvar,
}

impl WokenLane {
    /// The lane, locked. Nothing panics while it holds the lock but the lane's own bounds checks,
    /// and a lane they stopped short is still one the stop and the stats may read.
    fn lock(&self) -> MutexGuard<'_, CopiedLane> {
        self.lane.lock()
    }

    fn stop(&self) {
        self.lock().stop();
        self.wake.notify_one();
    }
}

/// Stops the lane when the consumer ends, however it ends, so that a lane nobody empties refuses
/// as stopping instead of filling and refusing without saying why.
struct StopOnExit<'a>(&'a WokenLane);

impl Drop for StopOnExit<'_> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// What the thread of a lane works with: the callback, and the room each sample is copied out into
/// before it is called.
struct Consumer<F> {
    callback: F,
    /// As many bytes as the lane's area, the most one sample of it has, so a copy takes no memory.
    scratch: Vec<u8>,
}

/// Run the callback of `consumer` for each sample the lane admits, in order, with the lane
/// unlocked, until the lane is stopping. A sample still waiting then is not delivered, as one after
/// the undeclare is not.
fn consume<F: Fn(&SampleRef<'_>)>(shared: &WokenLane, consumer: &mut Consumer<F>) {
    let _stop = StopOnExit(shared);
    let Consumer { callback, scratch } = consumer;
    loop {
        let meta = {
            let mut lane = shared.lock();
            loop {
                if lane.is_stopping() {
                    return;
                }
                if let Some(meta) = lane.take_head(scratch) {
                    break meta;
                }
                lane = shared.wake.wait(lane);
            }
        };
        callback(&LaneSample::of(scratch, &meta).record());
        shared.lock().complete();
    }
}

/// The lane an offloaded subscriber's callback runs behind, and the thread that runs it: one for
/// each offloaded subscriber, as the module note says why. Dropping it stops the lane and waits
/// for the thread, which drops the callback as it ends.
pub(crate) struct SubscriberLane {
    shared: Shared<WokenLane>,
    overload: SubscriberOverload,
    consumer: Option<Thread>,
}

impl SubscriberLane {
    /// Start the thread of a new lane held to the delivery-lane limits of `limits`, the snapshot
    /// of the session the subscriber is declared on; `callback` runs there for each admitted
    /// sample. `None`, with the callback dropped, for `block` (see the module note), for a heap with
    /// no room for the lane, its callback or its thread, and for a host that starts no thread.
    pub(crate) fn spawn(
        limits: &SessionLimits,
        overload: SubscriberOverload,
        callback: impl Fn(&SampleRef<'_>) + Send + 'static,
    ) -> Option<Self> {
        if wz_session_core::policy_binding::in_build(overload) == SubscriberOverload::Block {
            return None;
        }
        let shared = Shared::try_boxed(WokenLane {
            lane: Mutex::new(CopiedLane::try_new(limits)?),
            wake: Condvar::new(),
        })
        .ok()?;
        let mut scratch = Vec::new();
        scratch
            .try_reserve_exact(limits.delivery_lane_bytes())
            .ok()?;
        // Boxed, as a thread's body is of a few words (`wz_host_sync::BODY_BYTES`) and a callback
        // of any size.
        let mut consumer = heap_box(|| Consumer { callback, scratch }).ok()?;
        let consumed = shared.clone();
        static OFFLOAD: ThreadRole = ThreadRole::new("zext-offload");
        let body = move || consume(&consumed, &mut consumer);
        let consumer = wz_host_sync::spawn_as(&OFFLOAD, body).ok()?;
        Some(Self {
            shared,
            overload,
            consumer: Some(consumer),
        })
    }

    /// The sink every place a sample arrives calls: it copies the sample in and wakes the thread,
    /// or counts why it was refused, and never waits for the callback.
    pub(crate) fn feed(&self) -> impl Fn(&SampleRef<'_>) + Send + Sync + 'static {
        let shared = self.shared.clone();
        let overload = self.overload;
        move |view: &SampleRef<'_>| {
            let admitted = shared.lock().admit(view, overload) == Admission::Admitted;
            if admitted {
                shared.wake.notify_one();
            }
        }
    }

    /// What a full lane does: the answer it was started with.
    pub(crate) fn overload(&self) -> SubscriberOverload {
        self.overload
    }

    /// A snapshot of the lane: what waits, what was refused and why.
    pub(crate) fn stats(&self) -> CopiedStats {
        self.shared.lock().stats()
    }
}

impl Drop for SubscriberLane {
    fn drop(&mut self) {
        self.shared.stop();
        if let Some(consumer) = self.consumer.take() {
            // Undeclared from its own callback, the thread cannot be waited for from inside it; it
            // ends, and drops the callback, when the callback returns.
            if consumer.id() != wz_host_sync::current_thread() {
                consumer.join();
            }
        }
    }
}

/// The statement of nothing, which NULL stands for too: `reject`, an answer this lane gives in
/// every build, where the build's own policy may be `block`, which it cannot.
const STATED_NOTHING: wz_capi_c_offload_options_t = wz_capi_c_offload_options_t {
    overload: WZ_CAPI_C_OVERLOAD_REJECT,
};

/// Write the statement of nothing: `reject`. NULL is no write.
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_offload_options_default(
    this_: *mut wz_capi_c_offload_options_t,
) {
    // SAFETY: the caller's contract.
    unsafe { crate::option_defaults::write_defaults(this_.cast(), OFFLOAD_DEFAULTS) };
}

/// The defaults [`wz_capi_c_offload_options_default`] writes: [`STATED_NOTHING`].
const OFFLOAD_DEFAULTS: crate::option_defaults::Defaults = crate::option_defaults::defaults!(
    wz_capi_c_offload_options_t,
    &[crate::option_defaults::preset!(
        wz_capi_c_offload_options_t,
        overload: u8 = STATED_NOTHING.overload
    )]
);

/// `z_declare_subscriber` whose callback runs off the receive path, behind a lane of its own, with
/// the answer `offload` states to a full lane (NULL for the default statement, `reject`). A value
/// that names no answer is `Z_EINVAL`; `block`, stated or asked of a session whose policy it is
/// (`WZ_CAPI_C_OVERLOAD_BUILD`), is `Z_EUNAVAILABLE`. A refused declaration leaves `subscriber` in
/// its gravestone state and has consumed `callback`, as `z_declare_subscriber` does on every path.
///
/// # Safety
/// As `z_declare_subscriber`; `offload` must be null or a valid statement.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_declare_subscriber_offloaded(
    session: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    key_expr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_subscriber_options_t,
    offload: *const wz_capi_c_offload_options_t,
) -> ZResult {
    // SAFETY: the caller's contract for `offload`.
    let stated = unsafe { offload.as_ref() }
        .copied()
        .unwrap_or(STATED_NOTHING)
        .overload;
    // Refusals go through the declaration's own refusal path, which consumes the closure. A value
    // that names no answer is refused whatever the session; the session's own policy is read off
    // its snapshot, and a session that is not there is the declaration's `Z_ENULL`.
    // SAFETY: the caller's contract for `session`.
    let held = unsafe { session_handle(session) };
    let (links, delivery) = match held.map(|held| overload_of(stated, held.session_policy())) {
        Some(Some(overload)) => (Ok(LinkRestriction::Any), Delivery::Offloaded(overload)),
        Some(None) => (Err(Z_EINVAL), Delivery::Inline),
        None if names_an_answer(stated) => (Err(Z_ENULL), Delivery::Inline),
        None => (Err(Z_EINVAL), Delivery::Inline),
    };
    // SAFETY: the caller's contract, delegated.
    unsafe {
        declare_subscriber_delivered(
            session, subscriber, key_expr, callback, options, links, delivery,
        )
    }
}

/// Write a snapshot of the lane of `subscriber` into `out`. `Z_ENULL` for a null argument or a
/// subscriber that is gone, `Z_EINVAL` for one that was not declared offloaded; `out` is left as
/// it was on either.
///
/// # Safety
/// `subscriber` must be null or a valid loaned subscriber; `out` null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_subscriber_offload_stats(
    subscriber: *const z_loaned_subscriber_t,
    out: *mut wz_capi_c_offload_stats_t,
) -> ZResult {
    guarded(|| {
        if subscriber.is_null() || out.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        if unsafe { (*subscriber).handle }.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let Some(lane) = (unsafe { offload_of(subscriber) }) else {
            return Z_EINVAL;
        };
        let stats = lane.stats();
        // SAFETY: the caller's contract.
        unsafe {
            *out = wz_capi_c_offload_stats_t {
                queued_events: wide(stats.lane.queued_events),
                event_capacity: wide(stats.lane.event_capacity),
                pending_bytes: wide(stats.lane.pending_bytes),
                byte_capacity: wide(stats.lane.byte_capacity),
                refused_events_full: wide(stats.lane.refused.events_full),
                refused_bytes_full: wide(stats.lane.refused.bytes_full),
                refused_stopping: wide(stats.lane.refused.stopping),
                evicted: wide(stats.lane.evicted),
                dropped_reliable: wide(stats.dropped_reliable),
                dropped_best_effort: wide(stats.dropped_best_effort),
                overload: overload_value(lane.overload()),
            }
        };
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;
    use std::thread::ThreadId;
    use wz_host_sync::model;
    use wz_session_core::limit_binding::Quota;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::sample_kind::SampleKind;

    /// The places of a test's lane, few enough that every order of its two threads is searched.
    const EVENTS: usize = 3;

    /// Limits whose lane holds [`EVENTS`] samples.
    fn limits() -> SessionLimits {
        let mut limits = SessionLimits::defaults();
        limits
            .select_delivery_lane_events(Quota::at_most(EVENTS))
            .expect("a lane of a few places");
        limits
    }

    /// A reliable sample on key `k` whose payload is `n`, little-endian, handed to `feed`.
    fn feed_n(feed: &impl Fn(&SampleRef<'_>), n: u16) {
        let payload = n.to_le_bytes();
        feed(&SampleRef::new(
            "k",
            &payload,
            SampleKind::Put,
            Reliability::Reliable,
        ));
    }

    /// Something one thread says once and another waits for.
    struct Told {
        said: Mutex<bool>,
        moved: Condvar,
    }

    impl Told {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                said: Mutex::new(false),
                moved: Condvar::new(),
            })
        }

        fn say(&self) {
            *self.said.lock() = true;
            self.moved.notify_all();
        }

        fn is_said(&self) -> bool {
            *self.said.lock()
        }

        fn wait(&self) {
            let mut said = self.said.lock();
            while !*said {
                said = self.moved.wait(said);
            }
        }
    }

    /// Says its word when dropped: held by a callback, it says the callback was dropped.
    struct SaysDropped(Arc<Told>);

    impl Drop for SaysDropped {
        fn drop(&mut self) {
            self.0.say();
        }
    }

    /// What a callback saw: each payload's number and the thread it ran on.
    struct Seen {
        calls: Mutex<Vec<(u16, ThreadId)>>,
        moved: Condvar,
    }

    impl Seen {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                calls: Mutex::new(Vec::new()),
                moved: Condvar::new(),
            })
        }

        /// Keep the call `view` made, on the thread it runs on: how many there were with it.
        fn keep(&self, view: &SampleRef<'_>) -> usize {
            let n = u16::from_le_bytes([view.payload[0], view.payload[1]]);
            let mut calls = self.calls.lock();
            calls.push((n, std::thread::current().id()));
            self.moved.notify_all();
            calls.len()
        }

        fn numbers(&self) -> Vec<u16> {
            self.calls.lock().iter().map(|(n, _)| *n).collect()
        }

        /// The numbers seen once there are `count` of them.
        fn once_there_are(&self, count: usize) -> Vec<u16> {
            let mut calls = self.calls.lock();
            while calls.len() < count {
                calls = self.moved.wait(calls);
            }
            calls.iter().map(|(n, _)| *n).collect()
        }
    }

    /// A lane under `overload` whose callback keeps what it sees, and whose FIRST call waits
    /// until `release` is said, so the lane fills behind a head that is being delivered.
    fn gated(overload: SubscriberOverload, release: &Arc<Told>) -> (SubscriberLane, Arc<Seen>) {
        let seen = Seen::new();
        let (kept, release) = (seen.clone(), release.clone());
        let lane = SubscriberLane::spawn(&limits(), overload, move |view| {
            if kept.keep(view) == 1 {
                release.wait();
            }
        })
        .expect("a lane that does not block starts");
        (lane, seen)
    }

    /// Under `reject`, the lane holds its events while its callback is busy with the head, refuses
    /// the rest by reason and as reliable losses without waiting for the callback, and delivers what
    /// it holds in order on a thread that is not the feeder's. Turned red by a feed that waits for
    /// the callback, or a callback run on the feeding thread, either of which waits for good.
    #[test]
    fn a_lane_refuses_past_its_events_and_runs_its_callback_on_its_own_thread() {
        model::check(|| {
            let release = Told::new();
            let (lane, seen) = gated(SubscriberOverload::Reject, &release);
            assert_eq!(lane.stats().lane.event_capacity, EVENTS);
            let feed = lane.feed();
            feed_n(&feed, 0);
            assert_eq!(seen.once_there_are(1), [0], "the thread took the head");
            for n in 1..5 {
                feed_n(&feed, n);
            }
            let full = lane.stats();
            assert_eq!(full.lane.queued_events, EVENTS);
            assert_eq!(full.lane.refused.events_full, 2);
            assert_eq!(full.dropped_reliable, 2);
            release.say();
            assert_eq!(seen.once_there_are(EVENTS), [0, 1, 2]);
            let here = std::thread::current().id();
            assert!(seen.calls.lock().iter().all(|(_, thread)| *thread != here));
            assert_eq!(lane.overload(), SubscriberOverload::Reject);
        });
    }

    /// Under `keep-latest`, each sample past a full lane takes out the newest one queued behind the
    /// head, so the last sample fed is the last delivered. Turned red by an eviction of the head.
    #[test]
    fn a_lane_under_keep_latest_delivers_the_last_sample_fed() {
        model::check(|| {
            let release = Told::new();
            let (lane, seen) = gated(SubscriberOverload::KeepLatest, &release);
            let feed = lane.feed();
            feed_n(&feed, 0);
            assert_eq!(seen.once_there_are(1), [0]);
            for n in 1..5 {
                feed_n(&feed, n);
            }
            assert_eq!(lane.stats().lane.evicted, 2);
            release.say();
            assert_eq!(seen.once_there_are(EVENTS), [0, 1, 4]);
        });
    }

    /// `block` starts nothing and drops the callback it was handed rather than keep it. Turned red
    /// by a lane started under `block`, whose held samples no drain of this ABI would admit.
    #[test]
    fn a_lane_under_block_is_not_started_and_drops_its_callback() {
        let dropped = Told::new();
        let says = SaysDropped(dropped.clone());
        let refused = SubscriberLane::spawn(&limits(), SubscriberOverload::Block, move |_| {
            let _ = &says;
        });
        assert!(refused.is_none());
        assert!(dropped.is_said());
    }

    /// Dropping the lane waits for its thread, which drops the callback, so the callback is gone
    /// when the drop returns; a feed that outlives the lane reaches no callback. Turned red by a
    /// drop that leaves the thread running.
    #[test]
    fn dropping_a_lane_waits_for_its_thread_and_drops_the_callback() {
        model::check(|| {
            let dropped = Told::new();
            let says = SaysDropped(dropped.clone());
            let seen = Seen::new();
            let kept = seen.clone();
            let lane = SubscriberLane::spawn(&limits(), SubscriberOverload::Reject, move |view| {
                let _ = &says;
                kept.keep(view);
            })
            .expect("starts");
            let feed = lane.feed();
            feed_n(&feed, 4);
            assert_eq!(seen.once_there_are(1), [4]);
            drop(lane);
            assert!(dropped.is_said(), "the drop waited for the thread");
            feed_n(&feed, 5);
            assert_eq!(seen.numbers(), [4]);
        });
    }

    /// A lane dropped from inside its own callback does not wait for its own thread: the drop
    /// returns, and the thread ends and drops the callback when the callback returns. Turned red by
    /// a drop that joins the thread it runs on, which waits for good.
    #[test]
    fn a_lane_dropped_from_its_own_callback_does_not_wait_for_itself() {
        model::check(|| {
            let (returned, dropped) = (Told::new(), Told::new());
            let says = SaysDropped(dropped.clone());
            let slot: Arc<Mutex<Option<SubscriberLane>>> = Arc::default();
            let (held, told) = (slot.clone(), returned.clone());
            let lane = SubscriberLane::spawn(&limits(), SubscriberOverload::Reject, move |_| {
                let _ = &says;
                let own = held.lock().take();
                drop(own);
                told.say();
            })
            .expect("starts");
            let feed = lane.feed();
            *slot.lock() = Some(lane);
            feed_n(&feed, 1);
            returned.wait();
            dropped.wait();
        });
    }

    /// Every C value maps to the answer it names, and back; a value past the last names none.
    #[test]
    fn each_overload_value_names_its_answer() {
        let defaults = SessionPolicy::defaults();
        assert_eq!(
            overload_of(WZ_CAPI_C_OVERLOAD_BUILD, &defaults),
            Some(defaults.subscriber_overload())
        );
        for (value, answer) in [
            (WZ_CAPI_C_OVERLOAD_BLOCK, SubscriberOverload::Block),
            (WZ_CAPI_C_OVERLOAD_REJECT, SubscriberOverload::Reject),
            (
                WZ_CAPI_C_OVERLOAD_KEEP_LATEST,
                SubscriberOverload::KeepLatest,
            ),
        ] {
            assert_eq!(overload_of(value, &defaults), Some(answer));
            assert_eq!(overload_value(answer), value);
            assert!(names_an_answer(value));
        }
        assert!(names_an_answer(WZ_CAPI_C_OVERLOAD_BUILD));
        assert_eq!(
            overload_of(WZ_CAPI_C_OVERLOAD_KEEP_LATEST + 1, &defaults),
            None
        );
        assert!(!names_an_answer(WZ_CAPI_C_OVERLOAD_KEEP_LATEST + 1));
    }

    /// The session's policy, asked for by name, is the policy of the snapshot the session holds
    /// and not the build's: each value the build's domain allows is answered as that value.
    #[test]
    fn the_policy_asked_for_by_name_is_the_snapshots() {
        for answer in [
            SubscriberOverload::Block,
            SubscriberOverload::Reject,
            SubscriberOverload::KeepLatest,
        ] {
            let mut handed = SessionPolicy::defaults();
            if handed.select_subscriber_overload(answer).is_err() {
                // The build's domain leaves the value out: no snapshot can hold it.
                continue;
            }
            assert_eq!(
                overload_of(WZ_CAPI_C_OVERLOAD_BUILD, &handed),
                Some(handed.subscriber_overload()),
                "{}",
                answer.id()
            );
            if !<SubscriberOverload as wz_session_core::policy_binding::PolicyValue>::DOMAIN
                .is_singleton()
            {
                assert_eq!(
                    overload_of(WZ_CAPI_C_OVERLOAD_BUILD, &handed),
                    Some(answer),
                    "{}",
                    answer.id()
                );
            }
        }
    }

    /// The default statement is `reject`, which every build takes, and NULL is no write.
    #[test]
    fn the_default_statement_is_reject() {
        let mut options = wz_capi_c_offload_options_t { overload: 9 };
        // SAFETY: a live local, and null.
        unsafe {
            wz_capi_c_offload_options_default(&mut options);
            wz_capi_c_offload_options_default(std::ptr::null_mut());
        }
        assert_eq!(options.overload, WZ_CAPI_C_OVERLOAD_REJECT);
        assert_eq!(
            overload_of(options.overload, &SessionPolicy::defaults()),
            Some(SubscriberOverload::Reject)
        );
    }

    /// A null subscriber or output is `Z_ENULL` and writes nothing.
    #[test]
    fn stats_of_nothing_is_null() {
        let mut out = wz_capi_c_offload_stats_t::default();
        // SAFETY: null arguments are the case under test.
        unsafe {
            assert_eq!(
                wz_capi_c_subscriber_offload_stats(std::ptr::null(), &mut out),
                Z_ENULL
            );
        }
        assert_eq!(out, wz_capi_c_offload_stats_t::default());
    }
}
