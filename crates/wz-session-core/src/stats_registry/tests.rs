// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use alloc::string::ToString as _;

/// What the pinned `zenoh-stats` wrote for the event sequences in
/// `oracles/zenoh-stats-golden`, each block's samples sorted.
const GOLDEN: &str = include_str!("zenoh_stats.golden");

/// One scenario of the golden: its title line and its document.
fn golden_scenarios() -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    let mut rest = GOLDEN;
    while let Some(start) = rest.find("===== S") {
        let after = &rest[start + "===== ".len()..];
        let title_end = after.find('\n').expect("a scenario title ends its line");
        let title = &after[..title_end];
        let body_start = title_end + 1;
        let body_len = after[body_start..]
            .find("===== END\n")
            .expect("every scenario is closed by an END line");
        out.push((title, &after[body_start..body_start + body_len]));
        rest = &after[body_start + body_len..];
    }
    out
}

/// The same canonical form `zenoh_stats_golden.py` stores: every `#` line in
/// place, the sample lines between two of them sorted.
fn normalise(doc: &str) -> String {
    let mut out = String::new();
    let mut samples: Vec<&str> = Vec::new();
    let flush = |samples: &mut Vec<&str>, out: &mut String| {
        samples.sort_unstable();
        for line in samples.drain(..) {
            out.push_str(line);
            out.push('\n');
        }
    };
    for line in doc.lines() {
        if line.starts_with('#') {
            flush(&mut samples, &mut out);
            out.push_str(line);
            out.push('\n');
        } else {
            samples.push(line);
        }
    }
    flush(&mut samples, &mut out);
    out
}

/// The pin's per-key histograms close with `le="18446744073709553000.0"`
/// where every other histogram closes with `le="+Inf"`.
const PIN_PER_KEY_TOP_BUCKET: &str = "le=\"18446744073709553000.0\"";

/// Apply the ONE named divergence to a pin document and say how many lines it
/// touched.
///
/// Upstream's per-key histogram stores its top bound as `u64::MAX` and hands
/// `u64::MAX as f64` to the encoder
/// (`commons/zenoh-stats/src/keys.rs` @ `buckets.iter().map(|(b, c)| (*b as f64, *c)).collect(),`),
/// while the encoder writes `+Inf` only for `f64::MAX` — which the plain
/// histogram maps its top bound to deliberately
/// (`commons/zenoh-stats/src/histogram.rs` @ `fn bound_to_f64(b: u64) -> f64 {`)
/// and the per-key one does not. So the pin's per-key histograms have no `+Inf` bucket, which
/// OpenMetrics requires of every histogram. wz writes `+Inf`, as the plain
/// histogram does — the same stance R2414 took on the pin's stray byte after
/// `# EOF`: a defect that makes the document invalid is not fidelity.
fn apply_named_divergences(pin: &str) -> (String, usize) {
    let mut touched = 0;
    let mut out = String::new();
    for line in pin.lines() {
        if line.contains("_per_key_") && line.contains(PIN_PER_KEY_TOP_BUCKET) {
            out.push_str(&line.replace(PIN_PER_KEY_TOP_BUCKET, "le=\"+Inf\""));
            touched += 1;
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    (normalise(&out), touched)
}

/// The query a scenario title names, read by the same `key=value` words the
/// generator prints.
fn query_of(title: &str) -> MetricsQuery {
    let flag = |key: &str| -> bool {
        let needle = alloc::format!("{key}=");
        let at = title.find(&needle).expect("the title names every flag");
        title[at + needle.len()..].starts_with("true")
    };
    MetricsQuery {
        per_transport: flag("per_transport"),
        per_link: flag("per_link"),
        disconnected: flag("disconnected"),
        per_key: flag("per_key"),
    }
}

fn tcp_link() -> LinkLabels {
    LinkLabels::new("tcp/127.0.0.1:7447", "tcp/127.0.0.1:50000")
}

fn udp_link() -> LinkLabels {
    LinkLabels::new("udp/10.0.0.1:7447", "udp/10.0.0.2:7447")
}

/// S2's events: one unicast transport over one tcp link, every family touched.
fn s2() -> (StatsRegistry, StatsTransportId, LinkSlot) {
    let mut registry = StatsRegistry::new("a1b2", WhatAmI::Router, "v1");
    let transport = registry.open_unicast_transport("c3d4", WhatAmI::Peer, None);
    let link = registry
        .open_link(transport, tcp_link())
        .expect("just opened");
    let metrics = registry.transport_mut(transport).expect("just opened");
    metrics.inc_bytes(StatsDirection::Tx, link, 100);
    metrics.inc_bytes(StatsDirection::Rx, link, 50);
    metrics.inc_transport_message(StatsDirection::Tx, link, 2);
    for _ in 0..2 {
        metrics.inc_network_message(
            StatsDirection::Tx,
            link,
            Priority::Data,
            MessageLabel::Put,
            false,
        );
    }
    metrics.inc_network_message(
        StatsDirection::Rx,
        link,
        Priority::RealTime,
        MessageLabel::Put,
        false,
    );
    for size in [40, 2000] {
        metrics.observe_network_message_payload(
            StatsDirection::Tx,
            NetworkMessagePayloadLabels {
                space: StatSpace::User,
                priority: Priority::Data,
                message: MessageLabel::Put,
                shm: false,
            },
            size,
            [],
        );
    }
    metrics.observe_network_message_dropped_payload(
        StatsDirection::Rx,
        Priority::Data,
        MessageLabel::Put,
        None,
        ReasonLabel::AccessControl,
        5,
    );
    // Upstream's congestion drop is the LINK's, so it carries the protocol, but
    // it is recorded against the transport (no link partition).
    metrics.observe_network_message_dropped_payload(
        StatsDirection::Tx,
        Priority::Background,
        MessageLabel::Put,
        Some(link),
        ReasonLabel::Congestion,
        9,
    );
    registry.inc_resource_declared(ResourceLabel::Subscriber, LocalityLabel::Local);
    (registry, transport, link)
}

/// S3's events, continuing S2: a second transport over udp, then the first
/// one's link and the transport close.
fn s3() -> StatsRegistry {
    let (mut registry, first, first_link) = s2();
    let second = registry.open_unicast_transport("e5f6", WhatAmI::Client, Some("cn1"));
    let link = registry.open_link(second, udp_link()).expect("just opened");
    let metrics = registry.transport_mut(second).expect("just opened");
    metrics.inc_bytes(StatsDirection::Tx, link, 7);
    metrics.inc_network_message(
        StatsDirection::Tx,
        link,
        Priority::Data,
        MessageLabel::Put,
        false,
    );
    registry.close_link(first, first_link);
    registry.close_transport(first, 0);
    registry
}

/// S4's events: a multicast group and one peer seen on it.
fn s4() -> StatsRegistry {
    let mut registry = StatsRegistry::new("a1b2", WhatAmI::Peer, "v1");
    let group = registry.open_multicast_transport("udp/224.0.0.224:7446");
    let labels = LinkLabels::new("udp/10.0.0.1:7446", "udp/224.0.0.224:7446");
    let link = registry
        .open_link(group, labels.clone())
        .expect("just opened");
    registry
        .transport_mut(group)
        .expect("just opened")
        .inc_bytes(StatsDirection::Tx, link, 11);
    let peer = registry.open_multicast_peer("aa", WhatAmI::Peer, "udp/224.0.0.224:7446");
    let peer_link = registry.open_link(peer, labels).expect("just opened");
    registry
        .transport_mut(peer)
        .expect("just opened")
        .inc_bytes(StatsDirection::Rx, peer_link, 13);
    registry
}

/// S5's events: one payload matched by two configured keys.
fn s5() -> StatsRegistry {
    let mut registry = StatsRegistry::new("a1b2", WhatAmI::Router, "v1");
    let transport = registry.open_unicast_transport("c3d4", WhatAmI::Peer, None);
    let metrics = registry.transport_mut(transport).expect("just opened");
    // The keys a payload counts under are the configured ones, as upstream's are.
    metrics.set_key_filters(
        StatsKeyFilters::new(["a/**", "a/b"].map(String::from).to_vec())
            .expect("two keys are within the list's capacity"),
    );
    metrics.observe_network_message_payload(
        StatsDirection::Rx,
        NetworkMessagePayloadLabels {
            space: StatSpace::User,
            priority: Priority::Data,
            message: MessageLabel::Put,
            shm: false,
        },
        64,
        ["a/**", "a/b"],
    );
    registry
}

/// S6's events, recorded the way the multicast transport records them
/// (R2847): through [`MulticastMetrics`] ONLY, then registered as a group and
/// its one peer. What this pins is the attribution — which partition and
/// which link each count lands on — against the pin's own multicast code.
fn s6() -> StatsRegistry {
    let group = "udp/224.0.0.224:7446";
    let put = |len| {
        crate::stats::NetworkStatsClass::net(
            MessageLabel::Put,
            crate::stats::StatMessage::Put,
            StatSpace::User,
            len,
        )
    };
    let mut multicast = MulticastMetrics::new("udp/10.0.0.1:7446", group);
    multicast.sent(20, 1);
    multicast.sent_network_message(Priority::Data, &put(4));
    multicast.received_bytes(30);
    multicast.received_transport_messages(2);
    // zenoh's rendering of the one-byte zid `[0xaa]` is "aa", the pin's peer.
    multicast.peer_joined(&[0xaa], WhatAmI::Peer);
    multicast.received_network_message(&[0xaa], Priority::Data, &put(6));

    // Registered as a host that reads the group's partitions registers them.
    let mut registry = StatsRegistry::new("a1b2", WhatAmI::Peer, "v1");
    RegisteredGroup::open(&mut registry, &multicast).sync(&mut registry, &multicast, Vec::new(), 0);
    registry
}

/// A peer's partition on `multicast`, by zid.
fn peer_of(multicast: &MulticastMetrics, zid: &[u8]) -> TransportMetrics {
    multicast
        .peers()
        .find(|(of, _)| *of == zid)
        .map(|(_, peer)| peer.metrics().clone())
        .unwrap_or_else(|| panic!("{zid:?} is on the group"))
}

/// A group's registered copy follows its partitions read after read: each peer on it registered
/// the first time it is seen and once, a peer that left closed with what it last counted, one
/// that joined and left between two reads registered only to be closed, and the group's close
/// closing every peer still on it, their links closed. The CONTROL is the second read with no
/// change, which leaves the registry as the first left it. Turned red by a peer registered at
/// every read, a departure dropped instead of closed, or a close that leaves a peer open.
#[test]
fn a_registered_group_follows_its_peers_and_closes_with_them() {
    let group = "udp/224.0.0.224:7446";
    let mut multicast = MulticastMetrics::new("udp/10.0.0.1:7446", group);
    multicast.peer_joined(&[0xaa], WhatAmI::Peer);
    multicast.peer_joined(&[0xbb], WhatAmI::Router);
    multicast.received_bytes(30);
    let mut registry = StatsRegistry::new("a1b2", WhatAmI::Peer, "v1");
    let mut registered = RegisteredGroup::open(&mut registry, &multicast);
    registered.sync(&mut registry, &multicast, Vec::new(), 0);
    let first = registry.clone();
    registered.sync(&mut registry, &multicast, Vec::new(), 0);
    assert_eq!(registry, first, "CONTROL: a read with no change");

    let mut expected = StatsRegistry::new("a1b2", WhatAmI::Peer, "v1");
    let transport = expected.open_multicast_transport(group);
    let aa = expected.open_multicast_peer("aa", WhatAmI::Peer, group);
    let bb = expected.open_multicast_peer("bb", WhatAmI::Router, group);
    let cc = expected.open_multicast_peer("cc", WhatAmI::Client, group);

    let left = multicast.peer_left(&[0xaa]).expect("aa joined");
    multicast.peer_joined(&[0xcc], WhatAmI::Client);
    let passed = multicast.peer_left(&[0xcc]).expect("cc joined");
    registered.sync(
        &mut registry,
        &multicast,
        alloc::vec![
            (alloc::vec![0xaa], left.clone()),
            (alloc::vec![0xcc], passed.clone())
        ],
        10,
    );
    expected.set_transport_metrics(transport, multicast.transport().clone());
    expected.set_transport_metrics(bb, peer_of(&multicast, &[0xbb]));
    expected.set_transport_metrics(aa, left.metrics().clone());
    expected.close_transport(aa, 10);
    expected.set_transport_metrics(cc, passed.metrics().clone());
    expected.close_transport(cc, 10);
    assert_eq!(
        registry, expected,
        "the departures closed, the peer on the group kept"
    );

    registered.close(&mut registry, multicast.clone(), Vec::new(), 20);
    let mut last = multicast;
    last.close_links();
    expected.set_transport_metrics(transport, last.transport().clone());
    expected.set_transport_metrics(bb, peer_of(&last, &[0xbb]));
    expected.close_transport(bb, 20);
    expected.close_transport(transport, 20);
    assert_eq!(
        registry, expected,
        "the close closes the group and every peer on it"
    );
}

/// The wz twin of each generator scenario, by the title's leading word.
fn twin(title: &str) -> StatsRegistry {
    match title.split(' ').next().expect("a title has a first word") {
        "S1" => StatsRegistry::new("a1b2", WhatAmI::Router, "v1"),
        "S2" => s2().0,
        // S3 continues S2's registry; the pair is one event sequence.
        "S3" => s3(),
        "S4" => s4(),
        "S5" => s5(),
        "S6" => s6(),
        other => panic!("golden scenario {other} has no wz twin: add one beside the generator's"),
    }
}

/// THE PARITY WITNESS: for every scenario the pinned `zenoh-stats` was run on,
/// the same events on this registry write the same document — the same
/// descriptors in the same order, and the same samples in each block.
///
/// The population is the GOLDEN's scenario list, not a list here, and an empty
/// one fails: a golden that stopped yielding scenarios would otherwise pass by
/// comparing nothing.
#[test]
fn every_golden_scenario_is_written_as_the_pin_writes_it() {
    let scenarios = golden_scenarios();
    // R2847 — 7 -> 8: S6, the multicast transport's attribution.
    assert_eq!(
        scenarios.len(),
        8,
        "the golden's scenario count moved; a new scenario needs a wz twin and this pin moves with it"
    );
    let mut divergent_lines = 0;
    for (title, pin) in scenarios {
        let (expected, touched) = apply_named_divergences(pin);
        divergent_lines += touched;
        let mut ours = String::new();
        twin(title).encode_metrics(&mut ours, query_of(title));
        let ours = normalise(&ours);
        if ours != expected {
            let first = ours
                .lines()
                .zip(expected.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(ours.lines().count().min(expected.lines().count()));
            panic!(
                "scenario `{title}` differs from the pin at line {first}:\n  pin: {:?}\n  wz:  {:?}",
                expected.lines().nth(first),
                ours.lines().nth(first)
            );
        }
    }
    // The divergence is counted, not assumed: S5's two keys, each once in the
    // aggregate block and once in the per-transport block. If the pin ever
    // writes `+Inf` there, this count drops and the divergence is gone.
    assert_eq!(
        divergent_lines, 4,
        "the pin's per-key top bucket moved; re-read the per-key collection named on apply_named_divergences"
    );
}

/// A transport disconnected for more than the delay is RETIRED: its
/// transport-level counts join the aggregate with no transport labels, and
/// counts still held under one of its links are dropped, as upstream's
/// collection drops them. At exactly the delay it is not yet retired.
#[test]
fn a_retired_transport_keeps_its_transport_counts_and_loses_its_link_counts() {
    let mut registry = StatsRegistry::new("a1b2", WhatAmI::Router, "v1");
    let transport = registry.open_unicast_transport("c3d4", WhatAmI::Peer, None);
    let link = registry
        .open_link(transport, tcp_link())
        .expect("just opened");
    let metrics = registry.transport_mut(transport).expect("just opened");
    metrics.inc_bytes(StatsDirection::Tx, link, 100);
    metrics.observe_network_message_payload(
        StatsDirection::Tx,
        NetworkMessagePayloadLabels {
            space: StatSpace::User,
            priority: Priority::Data,
            message: MessageLabel::Put,
            shm: false,
        },
        40,
        [],
    );
    // The link is NOT closed first, so its byte count is still link-scoped.
    registry.close_transport(transport, 1_000);

    let query = MetricsQuery::default();
    let payload_sum = "zenoh_tx_network_message_payload_bytes_sum{local_id=\"a1b2\",local_whatami=\"router\",space=\"user\",priority=\"data\",message=\"put\",shm=\"false\"} 40.0";

    registry.collect_garbage(1_000 + GARBAGE_COLLECTION_DELAY_MS);
    let mut doc = String::new();
    registry.encode_metrics(&mut doc, query);
    assert!(
        !doc.contains(payload_sum),
        "at exactly the delay the transport is still disconnected-not-retired, so skipped:\n{doc}"
    );

    registry.collect_garbage(1_001 + GARBAGE_COLLECTION_DELAY_MS);
    let mut doc = String::new();
    registry.encode_metrics(&mut doc, query);
    assert!(
        doc.contains(payload_sum),
        "past the delay the transport-level payload count is retired INTO the aggregate:\n{doc}"
    );
    assert!(
        !doc.contains("zenoh_tx_bytes_total"),
        "a count still under a link when its transport is retired is dropped:\n{doc}"
    );
    assert!(
        !doc.contains("remote_zid=\"c3d4\""),
        "a retired transport has no partition of its own:\n{doc}"
    );
}

/// The four parameters with upstream's polarities: three default ON and are
/// turned off only by the literal `false`, one defaults OFF and is turned on
/// only by the literal `true`. A key given without a value (`Some("")`) changes
/// nothing.
#[test]
fn query_parameters_follow_upstreams_polarities() {
    assert_eq!(
        MetricsQuery::from_parameters(|_| None),
        MetricsQuery::default()
    );
    let bare = MetricsQuery::from_parameters(|_| Some(""));
    assert_eq!(bare, MetricsQuery::default());
    let all_false = MetricsQuery::from_parameters(|_| Some("false"));
    assert_eq!(
        all_false,
        MetricsQuery {
            per_transport: false,
            per_link: false,
            disconnected: false,
            per_key: false,
        }
    );
    let all_true = MetricsQuery::from_parameters(|_| Some("true"));
    assert_eq!(
        all_true,
        MetricsQuery {
            per_transport: true,
            per_link: true,
            disconnected: true,
            per_key: true,
        }
    );
}

/// A scheme upstream does not list is not a protocol: the label is the whole
/// remote locator, one series per remote end.
#[test]
fn an_unlisted_scheme_labels_the_series_with_the_whole_locator() {
    assert_eq!(tcp_link().protocol(), "tcp");
    assert_eq!(
        LinkLabels::new("unixsock-stream//tmp/a", "unixsock-stream//tmp/b").protocol(),
        "unixsock-stream"
    );
    let odd = LinkLabels::new("bt/00:11", "bt/22:33");
    assert_eq!(odd.protocol(), "bt/22:33");
}

/// Floats as `dtoa` spells them. Every expectation here was MEASURED from
/// `dtoa` 1.0.11 (the pin's `prometheus-client` dependency), including the
/// rounding of a value past 2^53.
///
/// ⚠ Not claimed: at `u64::MAX` the two disagree in the last digit — `dtoa`
/// wrote `18446744073709553000.0` where Rust's shortest round-trip writes
/// `…552000.0`. A payload sum of 18 exabytes is the only place that shows.
#[test]
fn integers_are_written_as_the_pins_float_encoder_writes_them() {
    let measured: [(u64, &str); 10] = [
        (0, "0.0"),
        (1, "1.0"),
        (2040, "2040.0"),
        (1 << 30, "1073741824.0"),
        (999_999_999_999_999, "999999999999999.0"),
        (9_999_999_999_999_999, "10000000000000000.0"),
        (12_345_678_901_234_567, "12345678901234568.0"),
        (100_000_000_000_000_000, "100000000000000000.0"),
        (1 << 53, "9007199254740992.0"),
        ((1 << 53) + 1, "9007199254740992.0"),
    ];
    for (value, spelled) in measured {
        assert_eq!(Float(value).to_string(), spelled, "{value}");
    }
}

/// A label value that would break the document is escaped; any other is
/// written as upstream writes it.
#[test]
fn label_values_are_escaped_only_where_the_format_requires() {
    let mut out = String::new();
    push_label_value("tcp/[::1]:7447", &mut out);
    assert_eq!(out, "tcp/[::1]:7447");
    let mut out = String::new();
    push_label_value("a\"b\\c\nd", &mut out);
    assert_eq!(out, "a\\\"b\\\\c\\nd");
}

/// A partition a session recorded on its own, handed in by
/// [`StatsRegistry::set_transport_metrics`], answers exactly as one recorded
/// through the registry: the link gauge is derived from what the partition
/// holds, so it follows an open and a close no registry call saw, and its
/// zero series survives the transport's retirement.
#[test]
fn a_partition_handed_in_counts_its_links_without_registry_events() {
    let mut registry = StatsRegistry::new("a1b2", WhatAmI::Router, "v1");
    let transport = registry.open_unicast_transport("c3d4", WhatAmI::Peer, None);

    let mut session_side = TransportMetrics::default();
    let link = session_side.open_link(tcp_link());
    session_side.inc_bytes(StatsDirection::Tx, link, 100);
    registry.set_transport_metrics(transport, session_side.clone());

    let gauge = |registry: &StatsRegistry| {
        let mut doc = String::new();
        registry.encode_metrics(&mut doc, MetricsQuery::default());
        doc.lines()
            .find(|line| line.starts_with("zenoh_links_opened{"))
            .map(String::from)
    };
    let open = "zenoh_links_opened{local_id=\"a1b2\",local_whatami=\"router\",protocol=\"tcp\"} 1";
    let closed =
        "zenoh_links_opened{local_id=\"a1b2\",local_whatami=\"router\",protocol=\"tcp\"} 0";
    assert_eq!(gauge(&registry).as_deref(), Some(open));

    session_side.close_all_links();
    registry.set_transport_metrics(transport, session_side);
    registry.close_transport(transport, 0);
    assert_eq!(gauge(&registry).as_deref(), Some(closed));

    registry.collect_garbage(GARBAGE_COLLECTION_DELAY_MS + 1);
    assert_eq!(
        gauge(&registry).as_deref(),
        Some(closed),
        "the series outlives the transport it was counted from"
    );
}

/// Closing a link folds its counts into the transport: the per-link block
/// loses the link while the aggregate and the per-transport partition keep the
/// count — S3's first transport shows the same with the transport closed too.
#[test]
fn closing_a_link_moves_its_counts_to_the_transport() {
    let mut registry = StatsRegistry::new("a1b2", WhatAmI::Router, "v1");
    let transport = registry.open_unicast_transport("c3d4", WhatAmI::Peer, None);
    let link = registry
        .open_link(transport, tcp_link())
        .expect("just opened");
    registry
        .transport_mut(transport)
        .expect("just opened")
        .inc_bytes(StatsDirection::Tx, link, 100);
    registry.close_link(transport, link);

    let mut doc = String::new();
    registry.encode_metrics(&mut doc, MetricsQuery::default());
    assert!(doc.contains(
        "zenoh_tx_bytes_total{local_id=\"a1b2\",local_whatami=\"router\",protocol=\"tcp\"} 100\n"
    ));
    assert!(doc.contains(",disconnected=\"false\"} 100\n"), "{doc}");
    assert!(
        !doc.contains("zenoh_tx_per_link_bytes"),
        "no link-scoped cell is left, so no per-link block is written:\n{doc}"
    );
    assert!(
        doc.contains(
            "zenoh_links_opened{local_id=\"a1b2\",local_whatami=\"router\",protocol=\"tcp\"} 0\n"
        ),
        "the gauge's series stays at zero rather than disappearing:\n{doc}"
    );
}

/// R2929 — a multicast message that found no room on the group's queue is a
/// congestion drop on the group's link: observed under the dropped-payload
/// family with the link's protocol, and not counted as a sent message.
#[test]
fn a_multicast_congestion_drop_is_observed_and_not_counted_sent() {
    let put = crate::stats::NetworkStatsClass::net(
        MessageLabel::Put,
        crate::stats::StatMessage::Put,
        StatSpace::User,
        7,
    );
    let mut multicast = MulticastMetrics::new("udp/10.0.0.1:7446", "udp/224.0.0.224:7446");
    multicast.dropped_network_message(Priority::Data, &put);

    let mut registry = StatsRegistry::new("a1b2", WhatAmI::Peer, "v1");
    let transport = registry.open_multicast_transport(multicast.group());
    registry.set_transport_metrics(transport, multicast.transport().clone());
    let mut doc = String::new();
    registry.encode_metrics(&mut doc, MetricsQuery::default());
    let dropped = doc
        .lines()
        .find(|l| {
            l.starts_with("zenoh_tx_network_message_dropped_payload_bytes_count{")
                && l.contains("reason=\"congestion\"")
        })
        .unwrap_or_else(|| panic!("no congestion drop series:\n{doc}"));
    assert!(dropped.contains("protocol=\"udp\""), "{dropped}");
    assert!(dropped.ends_with(" 1"), "{dropped}");
    // Every other tx network-message sample — the count, the per-transport
    // count, the payload histograms — stays empty.
    let sent: Vec<&str> = doc
        .lines()
        .filter(|l| {
            l.starts_with("zenoh_tx_network_message")
                && !l.starts_with("zenoh_tx_network_message_dropped")
        })
        .collect();
    assert!(
        sent.is_empty(),
        "a dropped message is not counted sent: {sent:?}"
    );
}

/// `stats/filters`: a filter list holds each key once and at most
/// `StatsKeyMatch::CAPACITY` keys, and matches a key expression against every
/// filter it intersects.
///
/// The expected names read `**` and `*` as wildcards; a build without them
/// reads both as literal chunks, so this holds only where both are built.
#[cfg(all(
    feature = "keyexpr-wildcard-single",
    feature = "keyexpr-wildcard-double"
))]
#[test]
fn a_filter_list_matches_every_key_its_message_meets() {
    let keys = |items: &[&str]| -> Vec<String> { items.iter().map(|s| s.to_string()).collect() };
    let filters = StatsKeyFilters::new(keys(&["a/**", "a/b", "z/*", "a/b"])).unwrap();
    assert_eq!(
        filters.keys(),
        ["a/**", "a/b", "z/*"],
        "a repeated key is one"
    );
    let names = |keyexpr: &str| -> Vec<String> {
        filters
            .names(filters.matching(keyexpr))
            .map(String::from)
            .collect()
    };
    assert_eq!(names("a/b"), ["a/**", "a/b"]);
    assert_eq!(names("a"), ["a/**"], "`**` meets the empty remainder");
    assert_eq!(
        names("a/*"),
        ["a/**", "a/b"],
        "a wildcard key meets every filter it intersects"
    );
    assert!(names("z/q/r").is_empty(), "`z/*` is one chunk");
    assert!(names("other").is_empty());
    assert!(StatsKeyFilters::default().matching("a/b").is_empty());

    let at_capacity: Vec<String> = (0..StatsKeyMatch::CAPACITY)
        .map(|i| alloc::format!("k/{i}"))
        .collect();
    assert!(StatsKeyFilters::new(at_capacity.clone()).is_ok());
    let mut over = at_capacity;
    over.push("k/over".to_string());
    assert_eq!(
        StatsKeyFilters::new(over),
        Err(StatsKeyFiltersError::TooMany {
            count: StatsKeyMatch::CAPACITY + 1
        })
    );
}

/// A classified payload counts under the keys its class matched, into the very
/// series S5 of the golden pins against the pin's encoder; a class matched
/// against no filter counts under none.
///
/// `a/b` meets `a/**` only where `**` is a wildcard.
#[cfg(feature = "keyexpr-wildcard-double")]
#[test]
fn a_classified_payload_counts_under_the_keys_its_class_matched() {
    let filters =
        StatsKeyFilters::new(["a/**", "a/b", "z/*"].map(|s| s.to_string()).to_vec()).unwrap();
    let put = crate::stats::NetworkStatsClass::net(
        MessageLabel::Put,
        crate::stats::StatMessage::Put,
        StatSpace::User,
        64,
    );

    let mut keyed = TransportMetrics::default();
    keyed.set_key_filters(filters.clone());
    let matched = put.with_keys(filters.matching("a/b"));
    keyed.observe_payload_class(
        StatsDirection::Rx,
        Priority::Data,
        MessageLabel::Put,
        false,
        &matched.payload.unwrap(),
    );
    let mut pinned = TransportMetrics::default();
    pinned.set_key_filters(filters.clone());
    pinned.observe_network_message_payload(
        StatsDirection::Rx,
        NetworkMessagePayloadLabels {
            space: StatSpace::User,
            priority: Priority::Data,
            message: MessageLabel::Put,
            shm: false,
        },
        64,
        ["a/**", "a/b"],
    );
    assert_eq!(keyed, pinned);

    let mut unmatched = TransportMetrics::default();
    unmatched.set_key_filters(filters);
    unmatched.observe_payload_class(
        StatsDirection::Rx,
        Priority::Data,
        MessageLabel::Put,
        false,
        &put.payload.unwrap(),
    );
    assert_ne!(
        unmatched, keyed,
        "CONTROL: the same payload unmatched counts under no key"
    );
}

/// Replacing the filter list drops the per-key series counted under the old
/// one and keeps the rest; setting the same list again drops nothing.
#[test]
fn a_new_filter_list_drops_the_per_key_series_of_the_old() {
    let filters = StatsKeyFilters::new(alloc::vec!["a/**".to_string()]).unwrap();
    let observe = |metrics: &mut TransportMetrics| {
        metrics.observe_network_message_payload(
            StatsDirection::Tx,
            NetworkMessagePayloadLabels {
                space: StatSpace::User,
                priority: Priority::Data,
                message: MessageLabel::Put,
                shm: false,
            },
            8,
            ["a/**"],
        );
    };
    let mut metrics = TransportMetrics::default();
    metrics.set_key_filters(filters.clone());
    observe(&mut metrics);
    let counted = metrics.clone();
    metrics.set_key_filters(filters);
    assert_eq!(metrics, counted, "the same list again keeps every series");

    metrics.set_key_filters(StatsKeyFilters::new(alloc::vec!["b/**".to_string()]).unwrap());
    let mut expected = TransportMetrics::default();
    expected.set_key_filters(StatsKeyFilters::new(alloc::vec!["b/**".to_string()]).unwrap());
    expected.observe_network_message_payload(
        StatsDirection::Tx,
        NetworkMessagePayloadLabels {
            space: StatSpace::User,
            priority: Priority::Data,
            message: MessageLabel::Put,
            shm: false,
        },
        8,
        [],
    );
    assert_eq!(
        metrics, expected,
        "the payload series stays, its per-key series under the old key goes"
    );
}

/// A payload label set's index runs in the order the labels compare, and names every label set
/// once: a table walked by index writes its series in the order a map keyed by the labels did.
/// Turned red by an axis nested out of field order in `NetworkMessagePayloadLabels::index`.
#[test]
fn a_payload_label_index_runs_in_label_order() {
    assert!(
        MessageLabel::ALL
            .iter()
            .enumerate()
            .all(|(at, message)| *message as usize == at),
        "a message kind's discriminant is its place in the list"
    );
    let all: Vec<NetworkMessagePayloadLabels> = (0..NetworkMessagePayloadLabels::COUNT)
        .map(|index| {
            NetworkMessagePayloadLabels::from_index(index)
                .expect("an index below the count names a label set")
        })
        .collect();
    assert!(
        all.windows(2).all(|pair| pair[0] < pair[1]),
        "the label sets by index ascend in label order"
    );
    for (index, labels) in all.iter().enumerate() {
        assert_eq!(labels.index(), index, "{labels:?}");
    }
    assert_eq!(
        NetworkMessagePayloadLabels::from_index(NetworkMessagePayloadLabels::COUNT),
        None,
        "past the count is no label set"
    );
}

/// A payload counted by the label-keyed reference: its labels, its size and the keys it is counted
/// under.
type PayloadEvent = (
    StatSpace,
    Priority,
    MessageLabel,
    bool,
    u64,
    &'static [&'static str],
);

/// The payload family kept at its label index and the per-key rows write the series a map keyed
/// by the labels wrote, in the same order and with the same values: payloads met out of label
/// order, over every axis, under two keys, under none, and under one key twice. A label set no
/// key counted held an empty per-key series there, which wrote no sample, and has none here. A
/// key takes its build's `STATS_KEY_SERIES` label sets in the order they meet it; the reference
/// refuses one past them as the rows do, so the test holds at any bound (the events give a key
/// three label sets). Turned red by an index out of label order, a per-key row counted under
/// another key, or a refusal the reference does not make.
#[test]
fn the_label_indexed_payload_families_export_what_label_keyed_maps_did() {
    let filters = StatsKeyFilters::new(["b/**", "a/**"].map(String::from).to_vec())
        .expect("two keys are within the list's capacity");
    let events: [PayloadEvent; 7] = [
        (
            StatSpace::User,
            Priority::Background,
            MessageLabel::ReplyErr,
            true,
            7,
            &["b/**"],
        ),
        (
            StatSpace::Admin,
            Priority::Control,
            MessageLabel::Put,
            false,
            0,
            &["a/**", "b/**"],
        ),
        (
            StatSpace::User,
            Priority::Data,
            MessageLabel::Put,
            false,
            2000,
            &["a/**"],
        ),
        (
            StatSpace::User,
            Priority::Data,
            MessageLabel::Put,
            false,
            40,
            &[],
        ),
        (
            StatSpace::Admin,
            Priority::RealTime,
            MessageLabel::Oam,
            true,
            1 << 20,
            &["b/**"],
        ),
        (
            StatSpace::User,
            Priority::Data,
            MessageLabel::Query,
            false,
            64,
            &[],
        ),
        (
            StatSpace::User,
            Priority::Data,
            MessageLabel::Put,
            false,
            64,
            &["a/**", "a/**"],
        ),
    ];
    for direction in StatsDirection::ALL {
        let mut metrics = TransportMetrics::default();
        metrics.set_key_filters(filters.clone());
        let mut payload: BTreeMap<NetworkMessagePayloadLabels, PayloadHistogram> = BTreeMap::new();
        let mut per_key: BTreeMap<NetworkMessagePayloadLabels, PerKeyHistogram> = BTreeMap::new();
        let mut claimed: BTreeMap<&str, BTreeSet<NetworkMessagePayloadLabels>> = BTreeMap::new();
        let mut refused = 0u64;
        for (space, priority, message, shm, size, keys) in events {
            let labels = NetworkMessagePayloadLabels {
                space,
                priority,
                message,
                shm,
            };
            metrics.observe_network_message_payload(
                direction,
                labels.clone(),
                size,
                keys.iter().copied(),
            );
            payload.entry(labels.clone()).or_default().observe(size);
            let mut held = Vec::new();
            for key in keys {
                let rows = claimed.entry(*key).or_default();
                if rows.contains(&labels) || rows.len() < caps::STATS_KEY_SERIES {
                    rows.insert(labels.clone());
                    held.push(*key);
                } else {
                    refused += 1;
                }
            }
            per_key.entry(labels).or_default().observe(held, size);
        }
        let ours: Vec<_> = payload_cells(&metrics, direction)
            .into_iter()
            .map(|(_, labels, histogram)| (labels, histogram))
            .collect();
        let theirs: Vec<_> = payload.into_iter().collect();
        assert_eq!(ours, theirs, "the payload family, {direction:?}");
        let ours: Vec<_> = payload_per_key_cells(&metrics, direction)
            .into_iter()
            .map(|(_, labels, per_key)| (labels, per_key))
            .collect();
        let theirs: Vec<_> = per_key
            .into_iter()
            .filter(|(_, per_key)| *per_key != PerKeyHistogram::default())
            .collect();
        assert_eq!(ours, theirs, "the per-key family, {direction:?}");
        assert_eq!(
            metrics.per_key_refused(direction),
            refused,
            "every key is in the list; only a label set past its key's rows is refused"
        );
    }
}

/// A key holds its build's `STATS_KEY_SERIES` label sets: a payload of one more is counted
/// under no key and counted as refused, while the payload family counts it, a label set the key
/// holds keeps counting and another key's rows stay its own. A key the list does not hold is
/// refused the same way, and a new list keeps the count refused. Turned red by a row lent past
/// its key's block (`PerKeyRows::observe`) or a refusal left uncounted.
#[test]
fn a_per_key_series_past_its_rows_is_counted_and_dropped() {
    let rows = caps::STATS_KEY_SERIES;
    let tx = StatsDirection::Tx;
    let mut metrics = TransportMetrics::default();
    metrics.set_key_filters(
        StatsKeyFilters::new(["a/**", "b/**"].map(String::from).to_vec())
            .expect("two keys are within the list's capacity"),
    );
    // One label set more than a key holds, where the family has that many.
    let label_sets: Vec<NetworkMessagePayloadLabels> = (0..=rows)
        .filter_map(NetworkMessagePayloadLabels::from_index)
        .collect();
    for labels in &label_sets {
        metrics.observe_network_message_payload(tx, labels.clone(), 1, ["a/**"]);
    }
    let mut refused = u64::from(label_sets.len() > rows);
    assert_eq!(
        metrics.per_key_refused(tx),
        refused,
        "the one past the rows"
    );
    let first = label_sets
        .first()
        .expect("the family has a label set")
        .clone();
    metrics.observe_network_message_payload(tx, first.clone(), 1, ["b/**"]);
    refused += u64::from(rows == 0);
    assert_eq!(
        metrics.per_key_refused(tx),
        refused,
        "another key's rows are its own"
    );
    metrics.observe_network_message_payload(tx, first.clone(), 1, ["a/**"]);
    refused += u64::from(rows == 0);
    assert_eq!(
        metrics.per_key_refused(tx),
        refused,
        "a held label set keeps counting"
    );
    metrics.observe_network_message_payload(tx, first, 1, ["z/**"]);
    refused += 1;
    assert_eq!(
        metrics.per_key_refused(tx),
        refused,
        "a key the list does not hold"
    );

    let under = |key: &str| {
        payload_per_key_cells(&metrics, tx)
            .iter()
            .filter(|(_, _, per_key)| per_key.keys.contains_key(key))
            .count()
    };
    assert_eq!(under("a/**"), rows.min(label_sets.len()));
    assert_eq!(under("b/**"), rows.min(1));
    assert_eq!(under("z/**"), 0);
    assert_eq!(
        payload_cells(&metrics, tx).len(),
        label_sets.len(),
        "CONTROL: the payload family counts every label set"
    );
    assert_eq!(
        metrics.per_key_refused(StatsDirection::Rx),
        0,
        "the other direction refused nothing"
    );

    metrics.set_key_filters(
        StatsKeyFilters::new(alloc::vec!["c/**".to_string()]).expect("one key is within capacity"),
    );
    assert_eq!(
        metrics.per_key_refused(tx),
        refused,
        "a new list keeps the count"
    );
    assert!(
        payload_per_key_cells(&metrics, tx).is_empty(),
        "a new list holds no series of the old"
    );
}

/// A link's network-message label set's index runs in the order the labels compare and names every
/// label set once: the link's counters walked by index write their series in the order a map keyed
/// by the labels did. Turned red by an axis nested out of field order in `LinkNetworkLabels::index`.
#[test]
fn a_link_label_index_runs_in_label_order() {
    let all: Vec<LinkNetworkLabels> = (0..LinkNetworkLabels::COUNT)
        .map(|index| {
            LinkNetworkLabels::from_index(index)
                .expect("an index below the count names a label set")
        })
        .collect();
    assert!(
        all.windows(2).all(|pair| pair[0] < pair[1]),
        "the label sets by index ascend in label order"
    );
    for (index, labels) in all.iter().enumerate() {
        assert_eq!(labels.index(), index, "{labels:?}");
    }
    assert_eq!(
        all.len(),
        PRIORITIES.len() * MessageLabel::ALL.len() * 2,
        "every band, kind and medium"
    );
    assert_eq!(
        LinkNetworkLabels::from_index(LinkNetworkLabels::COUNT),
        None,
        "past the count is no label set"
    );
}

/// A network message counted on a link: its direction and its labels but the link's protocol.
type LinkEvent = (StatsDirection, Priority, MessageLabel, bool);

/// The link's network-message counters kept at their label index write the series a map keyed by
/// the labels wrote, in the same order and with the same counts, in both directions: messages met
/// out of label order, over every axis, some twice. A label set counted nothing writes nothing.
/// Closing the link folds every count into the transport's cells under the link's protocol and
/// leaves no cell on the link, and a count asked of the closed link's slot counts nothing. Turned
/// red by a count read back under another label set (`LinkNetworkCounts::counted`) or a fold that
/// loses one (`LinkDirection::drain_into`).
#[test]
fn the_label_indexed_link_counters_export_what_label_keyed_maps_did() {
    use super::StatsDirection::{Rx, Tx};
    let events: [LinkEvent; 7] = [
        (Tx, Priority::Background, MessageLabel::Oam, true),
        (Tx, Priority::Control, MessageLabel::Put, false),
        (Rx, Priority::Data, MessageLabel::Query, false),
        (Tx, Priority::Data, MessageLabel::Put, false),
        (Tx, Priority::Background, MessageLabel::Oam, true),
        (Rx, Priority::RealTime, MessageLabel::ReplyErr, true),
        (Tx, Priority::Data, MessageLabel::Put, false),
    ];
    let mut metrics = TransportMetrics::default();
    let link = metrics.open_link(tcp_link());
    let mut reference: [BTreeMap<(Priority, MessageLabel, bool), u64>; 2] = Default::default();
    for (direction, priority, message, shm) in events {
        metrics.inc_network_message(direction, link, priority, message, shm);
        *direction
            .of_mut(&mut reference)
            .entry((priority, message, shm))
            .or_default() += 1;
    }
    let expected = |direction: StatsDirection| -> Vec<(NetworkMessageLabels, u64)> {
        direction
            .of(&reference)
            .iter()
            .map(|(&(priority, message, shm), &count)| {
                let labels = NetworkMessageLabels {
                    priority,
                    message,
                    shm,
                    protocol: "tcp".to_string(),
                };
                (labels, count)
            })
            .collect()
    };
    for direction in StatsDirection::ALL {
        let cells = network_message_cells(&metrics, direction);
        assert!(
            cells.iter().all(|(on, _, _)| on.is_some()),
            "an open link's counts are its own, {direction:?}"
        );
        let ours: Vec<_> = cells
            .into_iter()
            .map(|(_, labels, count)| (labels, count))
            .collect();
        assert_eq!(ours, expected(direction), "the open link, {direction:?}");
    }

    metrics.close_link(link);
    metrics.inc_network_message(Tx, link, Priority::Data, MessageLabel::Put, false);
    for direction in StatsDirection::ALL {
        let cells = network_message_cells(&metrics, direction);
        assert!(
            cells.iter().all(|(on, _, _)| on.is_none()),
            "a closed link keeps no cell, {direction:?}"
        );
        let ours: Vec<_> = cells
            .into_iter()
            .map(|(_, labels, count)| (labels, count))
            .collect();
        assert_eq!(
            ours,
            expected(direction),
            "the transport holds what the link counted, and the closed slot counted nothing, \
             {direction:?}"
        );
    }
}

/// A dropped payload counts in the series of its labels, the link's protocol among them: two
/// congestion drops on a link are one series, while a drop with the same band and kind that no
/// link carried is another, and so is one of another reason. Turned red by a series found without
/// its protocol or its reason compared
/// (`TransportMetrics::observe_network_message_dropped_payload`).
#[test]
fn a_dropped_payload_counts_in_the_series_of_its_labels() {
    let tx = StatsDirection::Tx;
    let mut metrics = TransportMetrics::default();
    let link = metrics.open_link(tcp_link());
    for size in [3, 5] {
        metrics.observe_network_message_dropped_payload(
            tx,
            Priority::Data,
            MessageLabel::Put,
            Some(link),
            ReasonLabel::Congestion,
            size,
        );
    }
    metrics.observe_network_message_dropped_payload(
        tx,
        Priority::Data,
        MessageLabel::Put,
        None,
        ReasonLabel::Congestion,
        7,
    );
    metrics.observe_network_message_dropped_payload(
        tx,
        Priority::Data,
        MessageLabel::Put,
        None,
        ReasonLabel::NoLink,
        11,
    );
    let series: Vec<(Option<String>, ReasonLabel, u64, u64)> = dropped_payload_cells(&metrics, tx)
        .into_iter()
        .map(|(_, labels, histogram)| {
            (
                labels.protocol,
                labels.reason,
                histogram.count(),
                histogram.sum(),
            )
        })
        .collect();
    assert_eq!(
        series,
        alloc::vec![
            (None, ReasonLabel::Congestion, 1, 7),
            (None, ReasonLabel::NoLink, 1, 11),
            (Some("tcp".to_string()), ReasonLabel::Congestion, 2, 8),
        ]
    );
    assert!(
        dropped_payload_cells(&metrics, StatsDirection::Rx).is_empty(),
        "CONTROL: the other direction dropped nothing"
    );
}

/// A slot kept in a word reads back as itself and none as none, each in a word of its own. Turned
/// red by a word of a slot that reads back as another, or by none and the first slot sharing a
/// word.
#[cfg(all(
    feature = "transport-stats",
    feature = "storage-profile",
    any(feature = "session-unicast", feature = "session-multicast")
))]
#[test]
fn a_slot_kept_in_a_word_reads_back_as_itself() {
    assert_eq!(LinkSlot::of_word(LinkSlot::word_of(None)), None);
    for index in [0usize, 1, 7, 1_048_576] {
        let slot = LinkSlot(index);
        assert_ne!(
            LinkSlot::word_of(Some(slot)),
            LinkSlot::word_of(None),
            "{index}"
        );
        assert_eq!(
            LinkSlot::of_word(LinkSlot::word_of(Some(slot))),
            Some(slot),
            "{index}"
        );
    }
}

/// A registry named only as it is read reports as one made under those names: the same
/// registry, and so the same document, every family headed by the stated zid, role and version.
/// The CONTROL is the document before the naming, which differs. Turned red by a naming that
/// leaves any of the three as the registry was made with.
#[test]
fn a_registry_reported_as_a_node_reads_as_one_made_as_it() {
    let mut made = StatsRegistry::new("a1b2", WhatAmI::Router, "v1");
    let mut unnamed = StatsRegistry::new("", WhatAmI::Peer, "");
    for registry in [&mut made, &mut unnamed] {
        let transport = registry.open_unicast_transport("c3d4", WhatAmI::Client, None);
        registry.close_transport(transport, 5);
    }
    let document = |registry: &StatsRegistry| {
        let mut doc = String::new();
        registry.encode_metrics(&mut doc, MetricsQuery::default());
        doc
    };
    assert_ne!(
        document(&unnamed),
        document(&made),
        "CONTROL: the names head the document"
    );
    let named = unnamed.reported_as("a1b2", WhatAmI::Router, "v1");
    assert_eq!(document(&named), document(&made));
    assert_eq!(named, made);
}

/// A link's close takes no memory: the fold of its protocol was made as its first link opened, so
/// with the heap refusing every allocation the close still folds the link's counts, which the
/// transport then reads under the protocol, its series at zero too. A second link of the protocol
/// makes no second fold, and no link closed writes no series of the transport's own (the
/// CONTROL). Turned red by a close that makes a series of its own (`LinkDirection::drain_into`),
/// which the refused heap aborts, or by a fold read before a link of it closed
/// (`TransportDirection::closed_folds`).
#[test]
fn a_links_close_folds_its_counts_with_nothing_of_the_heap() {
    use super::StatsDirection::{Rx, Tx};
    let mut metrics = TransportMetrics::default();
    let first = metrics.open_link(tcp_link());
    let second = metrics.open_link(LinkLabels::new("tcp/127.0.0.1:7447", "tcp/127.0.0.1:50001"));
    let other = metrics.open_link(udp_link());
    metrics.inc_bytes(Tx, first, 5);
    metrics.inc_transport_message(Rx, first, 2);
    metrics.inc_network_message(Tx, first, Priority::Data, MessageLabel::Put, false);
    metrics.inc_bytes(Tx, other, 9);
    for direction in StatsDirection::ALL {
        assert_eq!(
            direction.of(&metrics.directions).folds.len(),
            2,
            "one fold a protocol, {direction:?}"
        );
        assert!(
            bytes_cells(&metrics, direction)
                .iter()
                .all(|(on, _, _)| on.is_some()),
            "CONTROL: no link closed, {direction:?}"
        );
    }
    crate::test_heap::refused(|| metrics.close_link(first));
    let own_bytes = |metrics: &TransportMetrics, direction| -> Vec<(String, u64)> {
        bytes_cells(metrics, direction)
            .into_iter()
            .filter(|(on, _, _)| on.is_none())
            .map(|(_, labels, value)| (labels.protocol, value))
            .collect()
    };
    assert_eq!(own_bytes(&metrics, Tx), [("tcp".to_string(), 5)]);
    assert_eq!(
        own_bytes(&metrics, Rx),
        [("tcp".to_string(), 0)],
        "a folded series at zero too"
    );
    let own_messages: Vec<_> = transport_message_cells(&metrics, Rx)
        .into_iter()
        .filter(|(on, _, _)| on.is_none())
        .map(|(_, labels, value)| (labels.protocol, value))
        .collect();
    assert_eq!(own_messages, [("tcp".to_string(), 2)]);
    let own_network: Vec<_> = network_message_cells(&metrics, Tx)
        .into_iter()
        .filter(|(on, _, _)| on.is_none())
        .map(|(_, labels, value)| (labels.priority, labels.message, labels.protocol, value))
        .collect();
    assert_eq!(
        own_network,
        [(Priority::Data, MessageLabel::Put, "tcp".to_string(), 1)]
    );
    crate::test_heap::refused(|| metrics.close_link(second));
    assert_eq!(
        own_bytes(&metrics, Tx),
        [("tcp".to_string(), 5)],
        "a second link of the protocol folds into the same series"
    );
}
