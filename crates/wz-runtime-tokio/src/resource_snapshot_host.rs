// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A hosted node's resource snapshot: what the operating system answers, and the task that takes
//! a snapshot on the period (the sampled snapshot of the observation plane).
//!
//! The snapshot, its sampler and the message counter are `wz_session_core::resource_snapshot`'s
//! and carry no platform. This module is the hosted platform's half: [`HostResourceSource`] asks
//! the operating system for what a node can say about itself, and [`SnapshotService`] is the
//! sampler with a task that polls it, since a hosted node has tasks and the sampler holds none of
//! its own.
//!
//! # What the operating system is asked
//!
//! * The CPU use of the machine and the threads of this process, which are the node's tasks, as
//!   [`HostLoadReader`] reads them.
//! * The heap is not measured: the standard library keeps no count of what the allocator has
//!   handed out, and the snapshot says it was not measured and not that it is zero.
//!
//! A platform without `/proc` answers nothing, and every part of the snapshot says so.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

// The runtime's clock and not the standard one, so that the service and the sleep that paces its
// task read the same time, and a test that pauses the runtime's time pauses both.
use tokio::time::Instant;

use wz_platform::host_load::HostLoadReader;
use wz_session_core::limits::RuntimeLimits;
use wz_session_core::resource_snapshot::{
    BuildMessageReading, BuildSampler, ResourceReading, ResourceSource,
};

/// The message reading a node hands the service on each sample.
pub type NodeMessageReading = BuildMessageReading;

/// The hosted platform's [`ResourceSource`]: CPU use and threads as the host says them
/// ([`HostLoadReader`]), nothing else.
#[derive(Debug, Default)]
pub struct HostResourceSource {
    load: HostLoadReader,
}

impl HostResourceSource {
    /// A source with no earlier reading, so its first answer has no CPU use.
    pub fn new() -> Self {
        Self::default()
    }
}

impl ResourceSource for HostResourceSource {
    fn read(&mut self) -> ResourceReading {
        let load = self.load.read();
        ResourceReading {
            cpu_permille: load.cpu_permille,
            heap: None,
            tasks: load.threads,
            events_dropped: None,
        }
    }
}

/// The instruments of the observation plane this build has, as
/// [`feature_bits`](wz_session_core::resource_snapshot::feature_bits): the capabilities of the
/// declaration that this crate has a feature of the same name for.
fn build_features() -> u64 {
    wz_session_core::built_feature_bits!()
}

/// The sampler of a hosted node and what serves its latest snapshot.
///
/// A node starts one ([`Self::spawn`]) and gives it the message reading of its receive paths; the
/// admin space asks it for the latest snapshot as JSON ([`Self::latest_json`]). The node hands it
/// its runtime limits, whose `SNAPSHOT_PERIOD_MS` is the period it samples on.
pub struct SnapshotService {
    sampler: Mutex<BuildSampler>,
    origin: Instant,
    /// The log whose loss the snapshot states, which the service is told of and does not look up:
    /// a node with its own log hands it in ([`Self::with_event_log`]), and `new` takes the
    /// process's.
    #[cfg(feature = "event-ring")]
    events: Events,
}

/// The log whose loss a snapshot states.
#[cfg(feature = "event-ring")]
#[derive(Clone, Copy)]
enum Events {
    /// The process's, which its instruments hold while an ABI's first object has them open
    /// (`wz_node_time::instruments`).
    Process,
    /// A log of the node's own.
    Given(&'static wz_node_time::event_log::EventLog<'static>),
}

#[cfg(feature = "event-ring")]
impl Events {
    /// How many events the log refused, or `None` when there is no log: the process's
    /// instruments are not open, or were released. `None` says the snapshot has no log to count,
    /// which a count of `0`, a log that refused nothing, would hide.
    fn dropped(self) -> Option<u32> {
        match self {
            Self::Process => wz_node_time::instruments::with_log(|log| log.dropped()).ok(),
            Self::Given(log) => Some(log.dropped()),
        }
    }
}

impl SnapshotService {
    /// A service that has taken no snapshot, stating the loss of the process's event log and
    /// sampling on the period of `limits`, the runtime limits the node's creator resolved.
    pub fn new(limits: &RuntimeLimits) -> Arc<Self> {
        Arc::new(Self {
            sampler: Mutex::new(BuildSampler::of_limits(limits, build_features())),
            origin: Instant::now(),
            #[cfg(feature = "event-ring")]
            events: Events::Process,
        })
    }

    /// A service that states the loss of `events`, a log of the node's own, and samples on the
    /// period of `limits`.
    #[cfg(feature = "event-ring")]
    pub fn with_event_log(
        events: &'static wz_node_time::event_log::EventLog<'static>,
        limits: &RuntimeLimits,
    ) -> Arc<Self> {
        Arc::new(Self {
            sampler: Mutex::new(BuildSampler::of_limits(limits, build_features())),
            origin: Instant::now(),
            events: Events::Given(events),
        })
    }

    /// Microseconds since the service began, in the 32 bits the sampler compares.
    fn now_us(&self) -> u32 {
        self.origin.elapsed().as_micros() as u32
    }

    /// How long until a snapshot is due: nothing when one is, the whole period right after one.
    fn due_in(&self) -> Duration {
        let now = self.now_us();
        let until = self
            .sampler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .until_due_us(now);
        Duration::from_micros(u64::from(until))
    }

    /// Take a snapshot if one is due: `source` is asked for the platform's readings, and `messages`
    /// for what the node's receive paths have counted. Returns whether one was taken.
    ///
    /// The source is asked with no lock held, so a slow platform read never stalls a reader of
    /// the latest snapshot.
    pub fn poll(
        &self,
        source: &mut impl ResourceSource,
        messages: impl FnOnce() -> NodeMessageReading,
    ) -> bool {
        let now = self.now_us();
        if !self
            .sampler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_due(now)
        {
            return false;
        }
        #[cfg_attr(not(feature = "event-ring"), allow(unused_mut))]
        let mut reading = source.read();
        // The event ring's loss is the library's to state, not the platform's, as the C doors do;
        // with no log open the snapshot states none (`null`), not a loss of none.
        #[cfg(feature = "event-ring")]
        {
            reading.events_dropped = self.events.dropped();
        }
        let messages = messages();
        self.sampler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take(now, reading, messages);
        true
    }

    /// The latest snapshot as the JSON document of
    /// [`Snapshot::write_json`](wz_session_core::resource_snapshot::Snapshot::write_json), or
    /// `None` before the first.
    pub fn latest_json(&self) -> Option<String> {
        let sampler = self.sampler.lock().unwrap_or_else(PoisonError::into_inner);
        let mut text = String::new();
        sampler.latest()?.write_json(&mut text);
        Some(text)
    }

    /// Answer a GET for the snapshot document, as the admin space serves it under
    /// [`snapshot_key`](wz_admin::adminspace::snapshot_key): the latest snapshot as JSON to a
    /// GET that reaches the key when `read` permits, nothing before the first snapshot, and a
    /// denial when `read` is false. The host registers a queryable on that key and calls this from
    /// its handler with the admin read permit it already resolves for every admin leg.
    #[cfg(feature = "adminspace-core")]
    pub fn answer(
        &self,
        view: &wz_session_core::query_sink::QueryRef<'_>,
        out: &mut dyn wz_session_core::query_sink::ReplyOut,
        zid_hex: &str,
        read: bool,
    ) -> wz_admin::adminspace::AdminAnswerOutcome {
        wz_admin::adminspace::answer_snapshot_query(view, out, zid_hex, read, || self.latest_json())
    }

    /// Poll on the build's period from a task of its own, with the hosted platform's source: the
    /// task a hosted node has and the sampler does not. The first snapshot is taken at once.
    /// Dropping or aborting the handle stops it.
    ///
    /// The task runs on the `net` subsystem, beside the node's other periodic upkeep
    /// (`crate::periodic`): nothing the application calls waits on it, and the thread that starts
    /// it need not be inside a tokio runtime.
    pub fn spawn(
        self: &Arc<Self>,
        messages: impl Fn() -> NodeMessageReading + Send + 'static,
    ) -> tokio::task::JoinHandle<()> {
        self.spawn_on(crate::runtime_pool::WzRuntime::Net.handle(), messages)
    }

    /// [`Self::spawn`] on `runtime`: the task sleeps on that runtime's clock, so a test whose clock
    /// is paused hands its own runtime here, as tokio's paused clock is one runtime's.
    pub fn spawn_on(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
        messages: impl Fn() -> NodeMessageReading + Send + 'static,
    ) -> tokio::task::JoinHandle<()> {
        let service = Arc::clone(self);
        runtime.spawn(crate::runtime_pool::in_caller_span(async move {
            let mut source = HostResourceSource::new();
            loop {
                service.poll(&mut source, &messages);
                // Sleep exactly until the next sample is due, and not a fixed period: a timer of
                // the period ticks a little less than a period after a sample taken a little
                // after its tick, finds none due, and waits out another whole period, so the
                // node would sample every other tick. The pause is never shorter than a
                // millisecond, so a source that is slow cannot make this loop spin.
                tokio::time::sleep(service.due_in().max(Duration::from_millis(1))).await;
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::caps::SNAPSHOT_PERIOD_MS;
    use wz_session_core::resource_snapshot::HeapReading;

    struct Fixed(ResourceReading);

    impl ResourceSource for Fixed {
        fn read(&mut self) -> ResourceReading {
            self.0
        }
    }

    /// A nonzero loss, which no door or host had ever read: a log that refuses events under
    /// `drop-newest` says how many in the snapshot of the service that was handed it, and a
    /// service handed another log says that one's, so the count is the log's it is told of and not
    /// a process's.
    #[cfg(feature = "event-ring")]
    #[test]
    fn the_snapshot_states_the_loss_of_the_event_log_the_service_is_handed() {
        use wz_node_time::event_log::{EventLog, Slot};
        use wz_session_core::event_ring::FullPolicy;

        const SLOTS: usize = 8;
        let log = || -> &'static EventLog<'static> {
            let slots = (0..SLOTS).map(|_| Slot::new()).collect::<Vec<_>>().leak();
            Box::leak(Box::new(
                EventLog::new(slots, FullPolicy::DropNewest).expect("slots are lent"),
            ))
        };
        let full = log();
        for _ in 0..SLOTS + 3 {
            full.emit_at(0, 1, 0, &[]);
        }
        assert_eq!(
            full.dropped(),
            3,
            "the ring refused the three that did not fit"
        );
        let quiet = log();

        let mut source = Fixed(ResourceReading::default());
        for (log, dropped) in [(full, 3), (quiet, 0)] {
            let service = SnapshotService::with_event_log(log, &RuntimeLimits::BUILD);
            assert!(service.poll(&mut source, NodeMessageReading::empty));
            let json = service.latest_json().expect("a snapshot was taken");
            assert!(
                json.contains(&format!("\"events_dropped\":{dropped},")),
                "{json}"
            );
        }
    }

    /// A service of the process's log states no loss while the process's instruments are not open:
    /// `null`, no log to count, and not `0`, a log that refused nothing. No ABI of this test
    /// binary opens them. Turned red by a service that reads an absent log as one of no loss.
    #[cfg(feature = "event-ring")]
    #[test]
    fn a_service_of_the_process_log_states_no_loss_while_no_log_is_open() {
        assert_ne!(
            wz_node_time::instruments::standing(),
            wz_node_time::instruments::Standing::Open
        );
        let service = SnapshotService::new(&RuntimeLimits::BUILD);
        let mut source = Fixed(ResourceReading::default());
        assert!(service.poll(&mut source, NodeMessageReading::empty));
        let json = service.latest_json().expect("a snapshot was taken");
        assert!(json.contains("\"events_dropped\":null,"), "{json}");
    }

    // The paused clock stands still between the two polls, however long the test's thread is off
    // its processor.
    #[tokio::test(start_paused = true)]
    async fn the_service_takes_one_snapshot_per_period_and_serves_it_as_json() {
        let service = SnapshotService::new(&RuntimeLimits::BUILD);
        assert_eq!(service.latest_json(), None, "nothing before the first poll");
        let mut source = Fixed(ResourceReading {
            cpu_permille: Some(123),
            heap: Some(HeapReading {
                in_use: 7,
                high_water: 9,
            }),
            tasks: Some(4),
            events_dropped: None,
        });
        let mut messages = NodeMessageReading::empty();
        messages.messages = 5;
        let again = messages.clone();
        assert!(service.poll(&mut source, || messages));
        assert!(
            !service.poll(&mut source, || again),
            "a second poll at once finds none due"
        );
        let json = service.latest_json().expect("a snapshot was taken");
        for part in [
            "\"cpu_permille\":123",
            "\"tasks\":4",
            "\"heap\":{\"in_use\":7,\"high_water\":9}",
            "\"messages\":5",
            "\"resource-snapshot\"",
        ] {
            assert!(json.contains(part), "`{part}` is not in {json}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_task_takes_a_snapshot_at_once_and_serves_what_the_node_counted() {
        let service = SnapshotService::new(&RuntimeLimits::BUILD);
        // On this test's runtime, whose clock is the paused one the test advances.
        let handle = service.spawn_on(&tokio::runtime::Handle::current(), || {
            let mut reading = NodeMessageReading::empty();
            reading.messages = 42;
            reading
        });
        // The first tick of an interval is immediate; yield until the task has run.
        for _ in 0..50 {
            if service.latest_json().is_some() {
                break;
            }
            tokio::task::yield_now().await;
        }
        let json = service
            .latest_json()
            .expect("the task took the first snapshot");
        assert!(json.contains("\"messages\":42"), "{json}");
        assert!(json.contains("\"sequence\":0,"), "{json}");
        // One period on it takes the next, and the one after that a period later still: it
        // sleeps until a sample is due and does not tick on a fixed period that can fall just
        // short of the sampler's.
        for expected in 1..=2 {
            tokio::time::advance(Duration::from_millis(SNAPSHOT_PERIOD_MS as u64)).await;
            let wanted = format!("\"sequence\":{expected},");
            for _ in 0..50 {
                if service
                    .latest_json()
                    .is_some_and(|json| json.contains(&wanted))
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
            let json = service.latest_json().unwrap();
            assert!(
                json.contains(&wanted),
                "a period on, snapshot {expected} was taken: {json}"
            );
        }
        handle.abort();
    }

    /// `SNAPSHOT_PERIOD_MS` as the node's creator hands it: with nothing stated a service samples
    /// on the build's period, and one handed a stated period samples on that one, the next
    /// snapshot due that long after the last. A build that keeps the build's value alone refuses
    /// the statement itself.
    #[tokio::test(start_paused = true)]
    async fn the_service_samples_on_the_period_of_the_runtime_limits_it_is_handed() {
        use wz_session_core::limit_binding::LimitSpec;
        use wz_session_core::limits::SnapshotPeriodMs;

        let mut source = Fixed(ResourceReading::default());
        let build = SnapshotService::new(&RuntimeLimits::defaults());
        assert!(build.poll(&mut source, NodeMessageReading::empty));
        assert_eq!(
            build.due_in(),
            Duration::from_millis(SNAPSHOT_PERIOD_MS as u64)
        );

        let value = if SNAPSHOT_PERIOD_MS == 250 { 125 } else { 250 };
        let mut limits = RuntimeLimits::defaults();
        let stated = limits.select_snapshot_period_ms(value);
        if SnapshotPeriodMs::DOMAIN.is_singleton() {
            assert!(stated.is_err(), "a build of one value refuses another");
            return;
        }
        stated.expect("the period is inside the domain");
        let service = SnapshotService::new(&limits);
        assert!(service.poll(&mut source, NodeMessageReading::empty));
        assert_eq!(service.due_in(), Duration::from_millis(value as u64));
    }
}
