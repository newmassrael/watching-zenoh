// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311dz — `ApplicationLayerObserver` migrated to
//! `wz-session-core::observer`. This file is the AP-side re-export shell:
//! it re-exports the public surface so consumers continue to write
//! `wz_runtime_tokio::observer::ApplicationLayerObserver` across the
//! reorg (`session.rs`, `wz-ap-demo`).
//!
//! The move was unblocked by R311dz-pre's `ResponseSink` IoC trait — the
//! observer's `dispatch_event_replying` / `dispatch` reply writer is generic over
//! `ResponseSink` rather than the concrete tokio `SessionLinkActions`, so
//! the bundle no longer depends on the tokio actions layer
//! (`session_glue`) and composes identically on the AP (tokio) and MCU
//! (lwIP) runtimes. Every per-domain registry it aggregates already lives
//! in wz-session-core (`pubsub` / `query` / `reply` / `declare` —
//! R311do..dy). The behavioural `#[cfg(test)] mod tests` block moved with
//! the struct (gated on `codec-push` next to the always-present
//! `codec-declare` module gate in wz-session-core; the C1g lane runs it).

pub use wz_session_core::observer::{ApplicationLayerObserver, HalfLock};

use std::cell::Cell;
use std::sync::Arc;
use wz_runtime_core::Runtime;
use wz_session_core::deferred_fire::{DeferredFireQueue, Origin};
use wz_session_core::limits::SessionLimits;
use wz_session_core::slot_observer::{SessionEntityIds, SlotObserver};

/// The lock the faces of one node share their application half behind
/// ([`ApplicationLayerObserver::sharing`]): a [`crate::sync::PlainMutex`], whose debug build
/// checks that every thread takes it after the face's observer it holds (`sync::lock_order`).
// SAFETY: `PlainMutex::with` runs its closure once, waiting for the lock, so `hold` runs `f` once.
unsafe impl HalfLock for crate::sync::PlainMutex<SlotObserver> {
    fn hold(&self, f: &mut dyn FnMut(&mut SlotObserver)) {
        self.with(|half| f(half));
    }
}

/// The application half the faces of one node share, and the one deferred queue it owns: every
/// face stages its fires on that queue, each staging window under the half's lock, and a drain from
/// any face takes its batch under the same lock, so the queue's order is the half's. What a
/// registration stages while its staging is open on its thread is kept for that registration,
/// which runs it on that thread, and no face's drain takes it.
pub struct SharedHalf<R: Runtime = crate::runtime_impl::TokioRuntime> {
    lock: Arc<dyn HalfLock>,
    fires: DeferredFireQueue<R>,
}

// Manual Clone: a derive would add the unwanted `R: Clone` bound.
impl<R: Runtime> Clone for SharedHalf<R> {
    fn clone(&self) -> Self {
        Self {
            lock: Arc::clone(&self.lock),
            fires: self.fires.clone(),
        }
    }
}

impl<R: Runtime> SharedHalf<R> {
    /// The lock the half is held behind, which each face's observer is opened over
    /// ([`ApplicationLayerObserver::sharing`]).
    pub fn lock(&self) -> Arc<dyn HalfLock> {
        Arc::clone(&self.lock)
    }

    /// The half's deferred queue, which a session over the half stages on and drains
    /// (`Session::over_shared_half`).
    pub fn fires(&self) -> &DeferredFireQueue<R> {
        &self.fires
    }

    /// Open upstream's `demux{zid}` and `register_subscriber` / `register_queryable` spans for
    /// every declaration the links of the node `zid` tell this half, where the build has them
    /// (`tracing-spans`). Called once by the node that made the half: every face registers what
    /// its link declares in the half, so the half's sinks open each declaration's spans once, and
    /// a face over the half opens none of its own.
    pub fn open_routing_spans(&self, zid: &[u8]) {
        #[cfg(all(
            feature = "tracing-spans",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        {
            let zid_hex = wz_session_core::zid_hex::zid_to_zenoh_hex(zid);
            self.lock
                .hold(&mut |half| crate::session_spans::open_on(half, &zid_hex));
        }
        #[cfg(not(all(
            feature = "tracing-spans",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        )))]
        let _ = zid;
    }
}

thread_local! {
    /// The registration this thread is staging for on a shared half's queue, if any
    /// (`session::RegistrationStaging`).
    static STAGING: Cell<Option<Origin>> = const { Cell::new(None) };
}

/// The numbers of the registrations' origins, one for each staging opened in the process.
#[cfg(any(feature = "transport-unicast", feature = "transport-multicast"))]
static NEXT_ORIGIN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Which call a stage on a shared half's queue is for: the registration this thread has open, or
/// none, which leaves the job to whichever face drains.
fn staging_origin() -> Option<Origin> {
    STAGING.with(Cell::get)
}

/// Open a registration's staging on this thread: until it is closed, what this thread stages on a
/// shared half's queue is that registration's. The registration's origin, and the one it was
/// opened inside of, which closing it puts back.
#[cfg(any(feature = "transport-unicast", feature = "transport-multicast"))]
pub(crate) fn open_staging() -> (Origin, Option<Origin>) {
    let origin = Origin::new(NEXT_ORIGIN.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    (
        origin,
        STAGING.with(|staging| staging.replace(Some(origin))),
    )
}

/// Close the registration's staging this thread has open, putting back the one it was opened
/// inside of ([`open_staging`]).
#[cfg(any(feature = "transport-unicast", feature = "transport-multicast"))]
pub(crate) fn close_staging(previous: Option<Origin>) {
    STAGING.with(|staging| staging.set(previous));
}

/// A new application half, nothing registered and nothing staged, for the faces of one node to be
/// opened over ([`ApplicationLayerObserver::sharing`], `Session::over_shared_half`).
pub fn shared_half() -> SharedHalf {
    SharedHalf {
        lock: Arc::new(crate::sync::PlainMutex::new(SlotObserver::new())),
        fires: DeferredFireQueue::with_origin(staging_origin),
    }
}

/// [`shared_half`], each of its tables held to `limits` and numbering what it declares from
/// `ids`: the half of a node whose creator resolved its limits, held to them once, where it is
/// made, and not again by each face opened over it, and whose subscribers and queryables are
/// declared under the ids the node numbers everything else by.
pub fn shared_half_limited(limits: &SessionLimits, ids: SessionEntityIds) -> SharedHalf {
    let mut half = SlotObserver::new();
    half.tables.number_from(ids);
    half.limit_to(limits);
    SharedHalf {
        lock: Arc::new(crate::sync::PlainMutex::new(half)),
        fires: DeferredFireQueue::with_origin(staging_origin),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two observers opened over one half made here hold one set of registrations, and one made
    /// alone holds its own. Red on a `shared_half` whose lock hands each caller a half of its own.
    #[test]
    fn faces_opened_over_one_shared_half_hold_one_registration() {
        let limits = wz_session_core::limits::SessionLimits::defaults();
        let half = shared_half();
        let mut first = ApplicationLayerObserver::sharing(half.lock(), &limits);
        let second = ApplicationLayerObserver::sharing(half.lock(), &limits);
        let alone = ApplicationLayerObserver::with_limits(&limits);
        first
            .with_app(|app| app.subscribers.register("demo/shared", |_| {}))
            .expect("a table of the build's bound has room");
        assert_eq!(second.read_app(|app| app.subscribers.len()), 1);
        assert_eq!(alone.read_app(|app| app.subscribers.len()), 0);
    }

    /// A half made to hold one subscription holds one, however a face opened over it is
    /// limited. Red on a `sharing` that holds the half to the face's limits again, or on a
    /// `shared_half_limited` that does not hold the half to its own.
    #[test]
    fn a_half_keeps_the_limits_it_was_made_with() {
        use wz_session_core::limit_binding::{LimitSpec, Quota};
        use wz_session_core::limits::MaxSubscriptions;

        // A build of one value has no bound to state apart from the face's.
        if MaxSubscriptions::DOMAIN.is_singleton() {
            return;
        }
        let mut limits = SessionLimits::defaults();
        limits
            .select_max_subscriptions(Quota::at_most(1))
            .expect("one is inside the domain");
        let half = shared_half_limited(&limits, SessionEntityIds::default());
        let mut face = ApplicationLayerObserver::sharing(half.lock(), &SessionLimits::defaults());
        face.with_app(|app| app.subscribers.register("demo/first", |_| {}))
            .expect("the half holds one subscription");
        assert!(
            face.with_app(|app| app.subscribers.register("demo/second", |_| {}))
                .is_err(),
            "the half refuses a second subscription"
        );
    }

    /// A half made with a node's count declares its subscribers and its queryables under the
    /// node's ids, one after the other, and leaves the count past both: the node's links and its
    /// half number from one space. Red on a `shared_half_limited` that leaves the half numbering
    /// from a count of its own, or on a half whose two tables number apart.
    #[cfg(feature = "query-queryable")]
    #[test]
    fn a_half_numbers_what_it_declares_from_the_count_it_was_made_with() {
        let limits = SessionLimits::defaults();
        let node = SessionEntityIds::default();
        node.hand_out_from(Some(40));
        let half = shared_half_limited(&limits, Arc::clone(&node));
        let mut face = ApplicationLayerObserver::sharing(half.lock(), &limits);
        let subscriber = face
            .with_app(|app| app.subscribers.register("demo/s", |_| {}))
            .expect("the half has room");
        let queryable = face
            .with_app(|app| app.queryables.register("demo/q", |_, _| {}))
            .expect("the half has room");
        assert_eq!((subscriber.entity_id(), queryable.entity_id()), (40, 41));
        assert_eq!(node.next(), Some(42), "both ids came from the node's count");
    }
}
