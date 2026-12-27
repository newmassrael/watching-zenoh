// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The resource snapshot a session's admin space answers at `zext/@/<zid>/snapshot`
//! (`wz_session_core::wz_root::snapshot_key`): the machine's CPU use and the process's threads as
//! the host says them, and the messages the session's links and groups received.
//!
//! A GET that finds the period of the node's runtime limits (`SNAPSHOT_PERIOD_MS`) passed takes
//! the snapshot it is answered with, and one inside the period is answered with the latest, so no
//! task of the node samples for a document nobody reads. What the messages counted only grows, so
//! a reader that subtracts two documents reads the same window however few samples lie between.

use alloc::string::String;
use alloc::sync::Arc;

use wz_host_sync::Mutex;
use wz_node_time::observation::snapshot::{sampler, with_events_dropped};
use wz_platform::host_load::{HostLoad, HostLoadReader};
use wz_session_core::limits::RuntimeLimits;
use wz_session_core::resource_snapshot::{BuildMessageReading, BuildSampler, ResourceReading};

/// The snapshots of one session, shared by the clones of its admin space.
#[derive(Clone)]
pub(super) struct NodeSnapshot(Arc<Mutex<Held>>);

struct Held {
    sampler: BuildSampler,
    load: HostLoadReader,
}

impl core::fmt::Debug for NodeSnapshot {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("NodeSnapshot")
    }
}

impl NodeSnapshot {
    /// No snapshot yet, on the period of `limits`. The host's load is read once here, so the CPU
    /// use of the first snapshot is the use since the session opened.
    pub(super) fn new(limits: &RuntimeLimits) -> Self {
        let mut load = HostLoadReader::new();
        let _ = load.read();
        Self(Arc::new(Mutex::new(Held {
            sampler: sampler(limits),
            load,
        })))
    }

    /// The document of the snapshot at `now_us`, a microsecond of the session's clock: the one
    /// taken now of what `load` and `messages` read, when one is due, and the latest otherwise.
    /// `messages` is read with nothing of the snapshot held, as it waits for the session.
    pub(super) fn document_at(
        &self,
        now_us: u32,
        load: impl FnOnce(&mut HostLoadReader) -> HostLoad,
        messages: impl FnOnce() -> BuildMessageReading,
    ) -> Option<String> {
        let load = {
            let mut held = self.0.lock();
            held.sampler.is_due(now_us).then(|| load(&mut held.load))
        };
        let read = load.map(|load| {
            let reading = ResourceReading {
                cpu_permille: load.cpu_permille,
                // The host keeps no count of what its allocator handed out.
                heap: None,
                tasks: load.threads,
                events_dropped: None,
            };
            (with_events_dropped(reading), messages())
        });
        let mut held = self.0.lock();
        // Another GET may have taken this period's while the messages were read.
        if let Some((reading, messages)) = read.filter(|_| held.sampler.is_due(now_us)) {
            held.sampler.take(now_us, reading, messages);
        }
        let mut document = String::new();
        held.sampler.latest()?.write_json(&mut document);
        Some(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOAD: HostLoad = HostLoad {
        cpu_permille: Some(250),
        threads: Some(7),
    };

    /// A reading of `messages` messages and no interval.
    fn received(messages: u64) -> BuildMessageReading {
        BuildMessageReading {
            messages,
            ..BuildMessageReading::empty()
        }
    }

    /// The first GET takes a snapshot of what the host and the links read, one inside the period
    /// is answered with it and reads neither, and one at the period takes the next. Turned red by
    /// a snapshot taken at every GET, by one never taken again, or by a part the host said that
    /// the document leaves out.
    #[test]
    fn a_get_takes_the_snapshot_that_is_due_and_reads_the_latest_inside_the_period() {
        let limits = RuntimeLimits::BUILD;
        let period_us = limits.snapshot_period_ms() as u32 * 1000;
        let snapshot = NodeSnapshot::new(&limits);
        let first = snapshot
            .document_at(5, |_| LOAD, || received(3))
            .expect("the first GET takes one");
        assert!(
            first.starts_with("{\"version\":1,\"sequence\":0,"),
            "{first}"
        );
        assert!(first.contains("\"heap\":null,"), "{first}");
        for said in ["\"cpu_permille\":250,", "\"tasks\":7,", "\"messages\":3,"] {
            assert!(first.contains(said), "{said}: {first}");
        }
        let inside = snapshot.document_at(
            4 + period_us,
            |_| unreachable!("no snapshot is due"),
            || unreachable!("no snapshot is due"),
        );
        assert_eq!(inside.as_ref(), Some(&first));
        let next = snapshot
            .document_at(5 + period_us, |_| LOAD, || received(9))
            .expect("one was taken");
        assert!(next.contains("\"sequence\":1,"), "{next}");
        assert!(next.contains("\"messages\":9,"), "{next}");
    }

    /// A GET whose period another GET took the snapshot of while it read the messages is answered
    /// with that one and takes none of its own. Turned red by a take that does not ask again.
    #[test]
    fn two_gets_of_one_period_take_one_snapshot() {
        let snapshot = NodeSnapshot::new(&RuntimeLimits::BUILD);
        let mut between = None;
        let answered = snapshot.document_at(
            5,
            |_| LOAD,
            || {
                between = snapshot.document_at(5, |_| LOAD, || received(3));
                received(4)
            },
        );
        assert!(between.is_some(), "CONTROL: the other GET took one");
        assert_eq!(answered, between);
    }
}
