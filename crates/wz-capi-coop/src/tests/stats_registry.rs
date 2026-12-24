// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The registry of the session's transports its admin space's metrics leg is written from
//! (`Session::stats_registry`), kept over the simulated network (`tests::sim`): a link that comes
//! up opens a transport, counted under the `stats/filters` keys the config gives each link, a
//! lost link keeps what it counted until a read past the collection delay retires it, and a
//! session whose config keeps no registry reads none.

use wz_capi_port::{PeerLists, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::stats_registry::{
    MetricsQuery, StatsKeyFilters, StatsRegistry, TransportMetrics, GARBAGE_COLLECTION_DELAY_MS,
};
use wz_session_core::WhatAmI;

use super::sim::{Sim, SimEngine, StandIn, STAND_IN_AT};
use super::{CatchAll, Command};
use crate::{CoopConfig, SessionStats};

/// The seed every test here runs on: the session's and the stand-in's entropy.
const SEED: u64 = 0x5eed_57a7;

/// The key the session's links count payloads under.
const FILTER: &str = "demo/**";

/// What the session counts: its links under [`FILTER`], and the registry kept.
fn counted() -> Option<SessionStats> {
    Some(SessionStats {
        filters: StatsKeyFilters::new(vec![String::from(FILTER)]).expect("one filter"),
        registry: true,
    })
}

/// The document `registry` writes, the closed transports among it, named as an admin space
/// names its node.
fn document(registry: &StatsRegistry) -> String {
    written(registry, true)
}

/// The document `registry` writes, the closed transports among it where `disconnected` asks them.
fn written(registry: &StatsRegistry, disconnected: bool) -> String {
    let mut doc = String::new();
    registry
        .clone()
        .reported_as("a1b2", WhatAmI::Client, "v1")
        .encode_metrics(
            &mut doc,
            MetricsQuery {
                disconnected,
                ..MetricsQuery::default()
            },
        );
    doc
}

/// The count of each series of the payloads sent under `key`.
fn sent_under(doc: &str, key: &str) -> Vec<String> {
    let label = format!("key=\"{key}\"");
    doc.lines()
        .filter(|line| {
            line.starts_with("zenoh_tx_network_message_payload_per_key_bytes_count{")
                && line.contains(&label)
        })
        .filter_map(|line| line.rsplit(' ').next().map(String::from))
        .collect()
}

/// The transports the document counts as open.
fn opened(doc: &str) -> String {
    doc.lines()
        .find_map(|line| {
            line.strip_prefix(r#"zenoh_transports_opened{local_id="a1b2",local_whatami="client"} "#)
        })
        .map(String::from)
        .unwrap_or_else(|| panic!("no transports gauge:\n{doc}"))
}

fn put(engine: &SimEngine, key: &str) {
    engine
        .publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"counted",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
}

/// A session whose config keeps the registry counts its link as one open transport, and a put on
/// a key under its filter once under that filter, a put off it not at all; once the link's lease
/// runs out the transport is closed with what it counted, and a read past the collection delay
/// retires it, the read that crosses the delay still holding it. The CONTROL is the count before
/// any put, which is none. Turned red by a link that opens no transport, a filter the link is not
/// given, a loss that drops the transport's counts at once, or a read that retires before it
/// copies.
#[test]
fn a_links_transport_is_counted_under_its_filters_kept_lost_and_retired() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config().with(|config| CoopConfig {
        lease_ms: 600,
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        stats: counted(),
        ..config
    }));
    sim.steps_until(&engine, 10, "the link's transport to open", || {
        engine
            .stats_registry()
            .is_some_and(|registry| opened(&document(&registry)) == "1")
    });
    let before = document(&engine.stats_registry().expect("the registry is kept"));
    assert!(
        sent_under(&before, FILTER).iter().all(|count| count == "0"),
        "CONTROL: nothing sent yet:\n{before}"
    );

    put(&engine, "demo/b");
    put(&engine, "other/c");
    sim.steps_until(&engine, 10, "the stand-in to receive both puts", || {
        router.seen(|s| {
            ["demo/b", "other/c"]
                .iter()
                .all(|key| s.samples.iter().any(|(k, _)| k == key))
        })
    });
    let up = document(&engine.stats_registry().expect("the registry is kept"));
    let counts = sent_under(&up, FILTER);
    assert!(
        !counts.is_empty() && counts.iter().all(|count| count == "1"),
        "one put under the filter: {counts:?}\n{up}"
    );
    assert_eq!(opened(&up), "1", "{up}");

    router.freeze();
    sim.steps_with_time(&engine, 10, "the lease to run out", || {
        engine.peer_identities().is_empty()
    });
    // The face stands no more once its session ended, and its transport is open until its link is
    // let go of, within a keep-alive interval of the lease. A zenoh node's is too: its transport
    // is closed first
    // (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `*status_guard = TransportStatus::Closed;`)
    // and leaves the registry as the last hold of its statistics is dropped
    // (`commons/zenoh-stats/src/transport.rs` @ `self.registry.remove_transport(&self.transport)`).
    let ended_us = sim.clock().now_us();
    sim.steps_with_time(&engine, 10, "the ended link to be let go of", || {
        engine
            .stats_registry()
            .is_some_and(|registry| opened(&document(&registry)) == "0")
    });
    let waited_us = sim.clock().now_us() - ended_us;
    assert!(
        waited_us <= 600_000 / 3,
        "within a keep-alive interval: {waited_us}"
    );
    let lost = engine
        .stats_registry()
        .expect("the session outlives its link");
    let lost_doc = document(&lost);
    assert_eq!(opened(&lost_doc), "0", "{lost_doc}");
    assert_eq!(
        sent_under(&lost_doc, FILTER),
        counts,
        "the closed transport keeps what it counted:\n{lost_doc}"
    );
    assert!(lost_doc.contains(r#"disconnected="true""#), "{lost_doc}");

    sim.advance_ms(GARBAGE_COLLECTION_DELAY_MS + 1);
    let crossing = engine.stats_registry().expect("the registry is kept");
    assert_eq!(
        crossing, lost,
        "the read that crosses the delay still holds it"
    );
    let after = engine.stats_registry().expect("the registry is kept");
    assert_ne!(after, crossing, "the read after the delay retired it");
    assert!(
        !document(&after).contains(r#"disconnected="true""#),
        "{}",
        document(&after)
    );
}

/// The series of a session's link name what its handshake and its dial learned: the peer's zid and
/// role on the transport's, the address dialled on the link's, its protocol on the session's, where
/// the messages both ways, the two puts and their payloads' bytes are counted. Turned red by a
/// link whose endpoints or whose peer the partition is not given, or by a put counted off its
/// link's protocol.
#[test]
fn a_links_series_name_the_peer_and_the_address_it_reached() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config().with(|config| CoopConfig {
        stats: counted(),
        ..config
    }));
    put(&engine, "demo/b");
    put(&engine, "demo/b");
    sim.steps_until(&engine, 10, "the stand-in to receive both puts", || {
        router.seen(|s| s.samples.iter().filter(|(k, _)| k == "demo/b").count() == 2)
    });
    let doc = document(&engine.stats_registry().expect("the registry is kept"));
    let series = |name: &str, labels: &[&str]| -> u64 {
        let open = format!("{name}{{");
        let found: Vec<&str> = doc
            .lines()
            .filter(|line| line.starts_with(&open) && labels.iter().all(|l| line.contains(l)))
            .collect();
        let [line] = found.as_slice() else {
            panic!("one `{name}` of {labels:?}, not {found:?}:\n{doc}");
        };
        let count = line.rsplit(' ').next().expect("a count");
        count.trim_end_matches(".0").parse().expect("a number")
    };
    let peer = [r#"remote_zid="c3c3c3c3""#, r#"remote_whatami="router""#];
    assert!(series("zenoh_tx_per_transport_bytes_total", &peer) > 0);
    let at = format!("dst_locator=\"udp/{STAND_IN_AT}\"");
    assert!(series("zenoh_tx_per_link_bytes_total", &[&at]) > 0);
    let udp = r#"protocol="udp""#;
    for (name, least) in [
        ("zenoh_tx_bytes_total", 1),
        ("zenoh_rx_bytes_total", 1),
        ("zenoh_tx_transport_message_total", 3),
        ("zenoh_rx_transport_message_total", 2),
    ] {
        assert!(series(name, &[udp]) >= least, "{name}:\n{doc}");
    }
    let user_put = [r#"priority="data""#, r#"message="put""#, r#"shm="false""#];
    let on_link = [udp, user_put[0], user_put[1], user_put[2]];
    assert_eq!(series("zenoh_tx_network_message_total", &on_link), 2);
    let of_user = [r#"space="user""#, user_put[0], user_put[1], user_put[2]];
    assert_eq!(
        series("zenoh_tx_network_message_payload_bytes_sum", &of_user),
        2 * b"counted".len() as u64,
        "the payloads' own bytes:\n{doc}"
    );
}

/// A link dialled again after a loss counts from nothing, and the session's total keeps what the
/// lost link counted: one put on each link reads as one on the transport that is up and two in
/// all. The CONTROL is the read between the link's coming up again and its put, in which the new
/// transport counted none and the total is still one. Turned red by a link that counts into the
/// partition of the one before it, or by a loss that drops what the link counted.
#[test]
fn a_link_dialled_again_counts_from_nothing_beside_what_the_lost_one_counted() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config().with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        stats: counted(),
        ..config
    }));
    let heard = |router: &StandIn| router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/b"));
    let read = |disconnected| {
        let registry = engine.stats_registry().expect("the registry is kept");
        sent_under(&written(&registry, disconnected), FILTER)
    };
    let most = |counts: &[String]| {
        counts
            .iter()
            .map(|count| count.parse::<u64>().expect("a count"))
            .max()
    };
    put(&engine, "demo/b");
    sim.steps_until(&engine, 10, "the first router to receive the put", || {
        heard(&router)
    });
    let first = read(false);
    assert_eq!(most(&first), Some(1), "CONTROL: the first link's put");

    router.send(Command::Close);
    drop(router);
    sim.reads_until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    let router = sim.stand_in(CatchAll::Held);
    sim.steps_with_time(&engine, 1, "the link to be dialled again", || {
        !engine.peer_identities().is_empty()
    });
    assert_eq!(
        most(&read(false)).unwrap_or(0),
        0,
        "CONTROL: the new link has sent nothing"
    );
    assert_eq!(most(&read(true)), Some(1), "CONTROL: the lost link's put");

    put(&engine, "demo/b");
    sim.steps_until(&engine, 10, "the second router to receive the put", || {
        heard(&router)
    });
    assert_eq!(most(&read(false)), Some(1), "the new link's own put");
    assert_eq!(most(&read(true)), Some(2), "the puts of both links");
}

/// A session whose config keeps no registry reads none, and its link, which no read of one asks,
/// keeps no partition of one, while its wire counters count. The CONTROLS are the same session's
/// link, which is up and carried the put, and the partition of a session that keeps the registry,
/// which holds its link. Turned red by a registry kept for a session no admin space reads, or a
/// partition made for its link.
#[test]
fn a_session_that_keeps_no_registry_reads_none() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::Held);
    let engine = sim.open(sim.config().with(|config| CoopConfig {
        stats: Some(SessionStats {
            registry: false,
            ..counted().expect("counted")
        }),
        ..config
    }));
    put(&engine, "demo/b");
    sim.steps_until(&engine, 10, "the stand-in to receive the put", || {
        router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/b"))
    });
    assert!(
        !engine.peer_identities().is_empty(),
        "CONTROL: the link is up"
    );
    assert!(engine.stats_registry().is_none());
    assert_eq!(
        engine.link_partitions(),
        [TransportMetrics::default()],
        "the one link keeps no partition"
    );
    let sent = engine.transport_stats().tx;
    assert!(
        sent.n_msgs_total() > 0 && sent.bytes > 0,
        "the link's wire counters count: {sent:?}"
    );

    let kept = Sim::new(SEED);
    let _router = kept.stand_in(CatchAll::Held);
    let keeps = kept.open(kept.config().with(|config| CoopConfig {
        stats: counted(),
        ..config
    }));
    kept.steps_until(&keeps, 10, "the link to come up", || {
        !keeps.peer_identities().is_empty()
    });
    assert_ne!(
        keeps.link_partitions(),
        [TransportMetrics::default()],
        "CONTROL: a registry's link has its partition"
    );
}

/// The open links of each protocol the document counts.
#[cfg(all(wz_face_joins, feature = "connectivity"))]
fn links_opened(doc: &str, protocol: &str) -> String {
    let label = format!("protocol=\"{protocol}\"");
    doc.lines()
        .filter(|line| line.starts_with("zenoh_links_opened{") && line.contains(&label))
        .find_map(|line| line.rsplit(' ').next().map(String::from))
        .unwrap_or_else(|| panic!("no {protocol} links gauge:\n{doc}"))
}

/// A second link that joins a face, where both ends hold more than one link to a peer, is a link
/// of the face's one transport in the registry, as upstream adds a link to the transport it joins
/// (`io/zenoh-transport/src/unicast/manager.rs` @ `async fn init_existing_transport_unicast(`):
/// one transport, two links. The CONTROL is the read before the second dial, one transport of one
/// link. Turned red by a joined link that opens a transport of its own (two transports) or that the
/// face's transport does not hold (one link).
#[cfg(all(feature = "push", all(wz_face_joins, feature = "connectivity")))]
#[test]
fn a_link_that_joins_a_face_is_a_link_of_its_transport() {
    use super::multilink_offer::holding;
    use super::transport_mode::{dialler, listener};

    let sim = Sim::new(SEED);
    let (listener, endpoint) = listener(
        &sim,
        holding(2).with(|config| CoopConfig {
            stats: counted(),
            ..config
        }),
    );
    let client = dialler(&sim, &listener, &endpoint, holding(2));
    sim.turns_until("the client to hold the listener's face", || {
        client.faces_up() == 1
    });
    let one = document(&listener.stats_registry().expect("the registry is kept"));
    assert_eq!(
        (opened(&one), links_opened(&one, "tcp")),
        (String::from("1"), String::from("1")),
        "CONTROL: one link\n{one}"
    );

    client
        .attach_face(&endpoint)
        .expect("the second dial reaches the port");
    sim.turns_until("the second link to join at both ends", || {
        listener.joined_links() == 1 && client.joined_links() == 1
    });
    let two = document(&listener.stats_registry().expect("the registry is kept"));
    assert_eq!(
        (opened(&two), links_opened(&two, "tcp")),
        (String::from("1"), String::from("2")),
        "{two}"
    );
}
