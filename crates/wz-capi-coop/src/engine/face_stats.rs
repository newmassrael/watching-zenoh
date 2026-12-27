// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The registry of the session's transports that its admin space's metrics leg is written from
//! (`transport-stats`, `admin-space`): the stats registry a tokio node keeps
//! (`wz_runtime_tokio::node_stats`), kept here by the face table's places. A face whose link came
//! up opens a transport in it, labelled by the link's session as every host labels one
//! (`LinkActions::open_stats_transport`); a lost link closes it with its last counts; and a read
//! of the registry copies the counts of every link up in before it is handed out, retiring the
//! transports closed past the collection delay after the copy, as upstream collects at the end of
//! a collection.
//!
//! A group the session joined is a transport of its own there, with one more per member seen on
//! it (`RegisteredGroup`), from the partitions the group counts into (`GroupStats`): registered
//! at the first read that finds them, brought up to them at each read, and closed with the counts
//! they last held when the join ends.
//!
//! Who the node is, its zid, its role and its build, is not kept here: the admin space states it
//! as it answers (`StatsRegistry::reported_as`), so the document is headed by the names its root
//! gives.

use alloc::collections::BTreeMap;

#[cfg(feature = "group")]
use wz_session_core::stats_registry::{DepartedPeers, MulticastMetrics, RegisteredGroup};
use wz_session_core::stats_registry::{StatsRegistry, StatsTransportId, TransportMetrics};
use wz_session_core::WhatAmI;

/// The registry and the transport each place of the face table holds in it.
pub(super) struct FaceStats {
    registry: StatsRegistry,
    open: BTreeMap<usize, StatsTransportId>,
    /// The groups the session joined, by the place of each group's face.
    #[cfg(feature = "group")]
    groups: BTreeMap<usize, RegisteredGroup>,
}

impl FaceStats {
    /// A registry that holds no transport yet.
    pub(super) fn new() -> Self {
        Self {
            // Named by the admin space at each read: these names are never read.
            registry: StatsRegistry::new("", WhatAmI::Peer, ""),
            open: BTreeMap::new(),
            #[cfg(feature = "group")]
            groups: BTreeMap::new(),
        }
    }

    /// The groups' partitions as of `now_ms`, each with the place of its face: a group not
    /// registered yet is, and each is brought up to its counts and its members
    /// (`RegisteredGroup::sync`). Asked before [`Self::read`].
    #[cfg(feature = "group")]
    pub(super) fn groups_read(
        &mut self,
        groups: impl IntoIterator<Item = (usize, MulticastMetrics, DepartedPeers)>,
        now_ms: u64,
    ) {
        for (at, metrics, departed) in groups {
            let registered = self
                .groups
                .entry(at)
                .or_insert_with(|| RegisteredGroup::open(&mut self.registry, &metrics));
            registered.sync(&mut self.registry, &metrics, departed, now_ms);
        }
    }

    /// The join of the group whose face lies at `at` ended at `now_ms` with the partitions
    /// `last`: the group and its members are closed with them, and kept, marked disconnected,
    /// until a read past the collection delay retires them. A join no read found yet is
    /// registered to be closed, as a transport opened and closed between two reads is reported.
    #[cfg(feature = "group")]
    pub(super) fn group_closed(
        &mut self,
        at: usize,
        last: (MulticastMetrics, DepartedPeers),
        now_ms: u64,
    ) {
        let (last, departed) = last;
        let registered = match self.groups.remove(&at) {
            Some(registered) => registered,
            None => RegisteredGroup::open(&mut self.registry, &last),
        };
        registered.close(&mut self.registry, last, departed, now_ms);
    }

    /// The link of the place `at` came up at `now_ms`: `open` registers its transport, or
    /// registers none where the link's handshake named no peer. A transport the place still held,
    /// its link lost without being closed here, is closed first, so no place holds two.
    pub(super) fn opened(
        &mut self,
        at: usize,
        now_ms: u64,
        open: impl FnOnce(&mut StatsRegistry) -> Option<StatsTransportId>,
    ) {
        self.closed(at, None, now_ms);
        if let Some(transport) = open(&mut self.registry) {
            self.open.insert(at, transport);
        }
    }

    /// The session of the link of the place `at` ended at `now_ms`, its loss still to come: its
    /// transport is open no more from here on, and the place holds it until [`Self::closed`], which
    /// writes what the link counted last.
    pub(super) fn ended(&mut self, at: usize, now_ms: u64) {
        if let Some(&transport) = self.open.get(&at) {
            self.registry.close_transport(transport, now_ms);
        }
    }

    /// The link of the place `at` was lost at `now_ms`, having counted `last` when it went:
    /// its transport keeps those counts, marked disconnected, until a read past the collection
    /// delay retires it. `None` keeps the counts the last read copied, for a link whose counts
    /// could not be read as it went.
    pub(super) fn closed(&mut self, at: usize, last: Option<TransportMetrics>, now_ms: u64) {
        let Some(transport) = self.open.remove(&at) else {
            return;
        };
        if let Some(metrics) = last {
            self.registry.set_transport_metrics(transport, metrics);
        }
        self.registry.close_transport(transport, now_ms);
    }

    /// The transport each place holds, by the place: what the counts of a place's link are read for
    /// ([`Self::read`]).
    pub(super) fn open_transports(&self) -> BTreeMap<usize, StatsTransportId> {
        self.open.clone()
    }

    /// The registry as of `now_ms`, the counts in `counted` copied in, each into the transport it
    /// was read for ([`Self::open_transports`]) while the place still holds that one: what one read
    /// hands out. The transports closed past the collection delay are retired after
    /// the copy, so the read that crosses the delay still reports them and the next does not.
    pub(super) fn read(
        &mut self,
        counted: impl IntoIterator<Item = (usize, StatsTransportId, TransportMetrics)>,
        now_ms: u64,
    ) -> StatsRegistry {
        for (at, transport, metrics) in counted {
            if self.open.get(&at) == Some(&transport) {
                self.registry.set_transport_metrics(transport, metrics);
            }
        }
        let answer = self.registry.clone();
        self.registry.collect_garbage(now_ms);
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;
    use wz_session_core::stats_registry::{MetricsQuery, GARBAGE_COLLECTION_DELAY_MS};

    fn opened_gauge(registry: &StatsRegistry) -> String {
        let mut doc = String::new();
        registry
            .clone()
            .reported_as("a1b2", WhatAmI::Router, "v1")
            .encode_metrics(&mut doc, MetricsQuery::default());
        doc.lines()
            .find_map(|line| {
                line.strip_prefix(
                    r#"zenoh_transports_opened{local_id="a1b2",local_whatami="router"} "#,
                )
            })
            .map(String::from)
            .unwrap_or_else(|| panic!("no transports gauge:\n{doc}"))
    }

    fn register(zid: &str) -> impl FnOnce(&mut StatsRegistry) -> Option<StatsTransportId> + '_ {
        move |registry| Some(registry.open_unicast_transport(zid, WhatAmI::Peer, None))
    }

    /// A place's transport is counted while its link is up, listed after the link is lost until a
    /// read past the collection delay, the read that crosses it still holding it, and retired by
    /// the next. Turned red by a read that retires before it copies, a loss that drops the
    /// transport at once, or a read that never retires it.
    #[test]
    fn a_places_transport_is_counted_up_kept_lost_and_retired_after_the_delay() {
        let mut stats = FaceStats::new();
        stats.opened(0, 0, register("11"));
        stats.opened(1, 0, register("22"));
        assert_eq!(opened_gauge(&stats.read([], 0)), "2");

        stats.closed(0, None, 1_000);
        let closed = stats.read([], 1_000);
        assert_eq!(opened_gauge(&closed), "1");
        let crossing = stats.read([], 1_001 + GARBAGE_COLLECTION_DELAY_MS);
        assert_eq!(
            crossing, closed,
            "the read that crosses the delay still holds it"
        );
        let after = stats.read([], 1_002 + GARBAGE_COLLECTION_DELAY_MS);
        assert_ne!(after, crossing, "the read after the delay retired it");
        assert_eq!(opened_gauge(&after), "1");
    }

    /// The counts a read copies are the link's own, and a loss keeps the last counts it is handed
    /// (or the last copied, where it is handed none); a place whose handshake named no peer holds
    /// no transport. The CONTROL is the end of a place that holds none, which closes nothing.
    /// Turned red by counts copied into another place's transport, or a loss that drops its last
    /// counts.
    #[test]
    fn a_read_copies_each_places_counts_and_a_loss_keeps_its_last() {
        let mut stats = FaceStats::new();
        stats.opened(0, 0, register("11"));
        stats.opened(1, 0, |_| None);
        let mut counted = TransportMetrics::default();
        let slot = counted.open_link(wz_session_core::stats_registry::LinkLabels::new(
            "tcp/127.0.0.1:1",
            "tcp/127.0.0.1:2",
        ));
        counted.inc_bytes(wz_session_core::stats_registry::StatsDirection::Tx, slot, 7);
        let held = stats.open_transports();
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), [0]);
        let read = stats.read([(0, held[&0], counted.clone())], 0);
        let mut copied = StatsRegistry::new("", WhatAmI::Peer, "");
        let transport = copied.open_unicast_transport("11", WhatAmI::Peer, None);
        copied.set_transport_metrics(transport, counted.clone());
        assert_eq!(
            read, copied,
            "the one transport holds the counts of its place alone"
        );

        let mut last = counted;
        last.inc_bytes(wz_session_core::stats_registry::StatsDirection::Tx, slot, 5);
        stats.closed(0, Some(last.clone()), 10);
        copied.set_transport_metrics(transport, last);
        copied.close_transport(transport, 10);
        assert_eq!(
            stats.read([], 10),
            copied,
            "the loss keeps the counts it was handed"
        );
        stats.closed(1, None, 10);
        assert_eq!(
            stats.read([], 10),
            copied,
            "CONTROL: a place with no transport closes none"
        );
    }

    /// Counts read for a transport whose place holds another by the time they are copied are
    /// credited to neither: the lost one keeps its last, and the one opened since keeps its own.
    /// Turned red by counts copied by the place alone.
    #[test]
    fn counts_read_for_a_transport_lost_since_reach_neither_it_nor_the_next() {
        let mut stats = FaceStats::new();
        stats.opened(0, 0, register("11"));
        let held = stats.open_transports();
        let mut counted = TransportMetrics::default();
        let slot = counted.open_link(wz_session_core::stats_registry::LinkLabels::new(
            "tcp/127.0.0.1:1",
            "tcp/127.0.0.1:2",
        ));
        counted.inc_bytes(wz_session_core::stats_registry::StatsDirection::Tx, slot, 7);
        stats.closed(0, None, 5);
        stats.opened(0, 5, register("11"));

        let mut expected = StatsRegistry::new("", WhatAmI::Peer, "");
        let lost = expected.open_unicast_transport("11", WhatAmI::Peer, None);
        expected.close_transport(lost, 5);
        let _ = expected.open_unicast_transport("11", WhatAmI::Peer, None);
        assert_eq!(stats.read([(0, held[&0], counted)], 5), expected);
    }

    /// A place whose link comes up again with its transport still open, its loss never closed
    /// here, closes that transport before it opens the next, so the place holds one. Turned red
    /// by a second open that leaves the first transport counted as open.
    #[test]
    fn a_place_that_comes_up_again_closes_the_transport_it_held() {
        let mut stats = FaceStats::new();
        stats.opened(0, 0, register("11"));
        stats.opened(0, 5, register("11"));
        assert_eq!(opened_gauge(&stats.read([], 5)), "1");
    }

    /// A place whose session ended is no open transport from then on, before its loss comes, and
    /// the loss writes its last counts under the time the session ended. The CONTROL is a place
    /// that holds no transport, whose end closes none. Turned red by an end that waits for the
    /// loss, or that lets go of the transport the loss has counts for.
    #[test]
    fn a_place_whose_session_ended_is_closed_before_its_loss_brings_the_last_counts() {
        let mut stats = FaceStats::new();
        stats.opened(0, 0, register("11"));
        stats.ended(1, 3);
        assert_eq!(opened_gauge(&stats.read([], 3)), "1", "CONTROL");

        stats.ended(0, 5);
        assert_eq!(opened_gauge(&stats.read([], 5)), "0");

        let mut last = TransportMetrics::default();
        let slot = last.open_link(wz_session_core::stats_registry::LinkLabels::new(
            "tcp/127.0.0.1:1",
            "tcp/127.0.0.1:2",
        ));
        last.inc_bytes(wz_session_core::stats_registry::StatsDirection::Tx, slot, 7);
        stats.closed(0, Some(last.clone()), 9);
        let mut lost = StatsRegistry::new("", WhatAmI::Peer, "");
        let transport = lost.open_unicast_transport("11", WhatAmI::Peer, None);
        lost.set_transport_metrics(transport, last);
        lost.close_transport(transport, 5);
        assert_eq!(stats.read([], 9), lost);
    }

    /// A group the session joined is one transport of the registry from the first read that
    /// finds its partitions, however many reads find them, and its end closes it with the
    /// partitions it last held; a join that ended before any read found it is registered to be
    /// closed. The CONTROL is the second read, which leaves the registry as the first left it.
    /// Turned red by a group registered at every read, an end that leaves it open, or an end
    /// no read found that is dropped.
    #[cfg(feature = "group")]
    #[test]
    fn a_group_is_registered_at_its_first_read_and_closed_at_its_end() {
        use wz_session_core::stats_registry::{MulticastMetrics, RegisteredGroup};

        let mut metrics = MulticastMetrics::new("udp/192.0.2.1:7447", "udp/239.7.7.7:7447");
        metrics.sent(30, 1);
        let mut stats = FaceStats::new();
        stats.groups_read([(3, metrics.clone(), Vec::new())], 0);
        let first = stats.read([], 0);
        stats.groups_read([(3, metrics.clone(), Vec::new())], 0);
        assert_eq!(stats.read([], 0), first, "CONTROL: the second read");

        let mut expected = StatsRegistry::new("", WhatAmI::Peer, "");
        let mut group = RegisteredGroup::open(&mut expected, &metrics);
        group.sync(&mut expected, &metrics, Vec::new(), 0);
        assert_eq!(first, expected, "one transport for the group");

        metrics.sent(20, 1);
        stats.group_closed(3, (metrics.clone(), Vec::new()), 10);
        group.close(&mut expected, metrics.clone(), Vec::new(), 10);
        assert_eq!(stats.read([], 10), expected, "the end closes it");

        stats.group_closed(4, (metrics.clone(), Vec::new()), 10);
        RegisteredGroup::open(&mut expected, &metrics).close(
            &mut expected,
            metrics.clone(),
            Vec::new(),
            10,
        );
        assert_eq!(
            stats.read([], 10),
            expected,
            "an end no read found is registered to be closed"
        );
    }
}
