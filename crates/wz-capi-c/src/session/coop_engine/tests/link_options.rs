// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's config asks of its links, on sessions of this library that meet in the simulated
//! world (`crate::sim_world`): the lean transport, a QoS band, compression, and the counts a build
//! keeps of what crossed.

use super::pair::{met, subscriber_of, undeclare_subscriber, Entries, Sender, Via};
use super::*;
use std::sync::atomic::Ordering::SeqCst;

use crate::sim_world::{Node, World};

const ON: &str = "wz/coop/link-options";

/// One put of `len` bytes that `from` makes, carried through once a subscriber of `to` is known to
/// it: the subscriber is handed it once, whole. `before` runs with nothing but the put to come.
fn carried(world: &World, from: &Node, to: &Node, len: usize, before: impl FnOnce()) {
    let heard: &'static Heard = Box::leak(Box::default());
    let subscriber = subscriber_of(to, ON, heard);
    world.turns_to_rest();
    before();
    let sender = Sender::new(from, Via::SessionPut, ON);
    sender.put(len);
    world.turns_to_rest();
    sender.end();
    assert_eq!(
        (heard.samples.load(SeqCst), heard.bytes.load(SeqCst)),
        (1, len)
    );
    undeclare_subscriber(subscriber);
}

/// The code of an open of a peer that listens at `endpoint` and states `more`.
fn listening_at(endpoint: &str, more: &Entries) -> ZResult {
    let world = World::new();
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", format!("[\"{endpoint}\"]")),
    ];
    entries.extend_from_slice(more);
    let (code, session) = world.open(&entries);
    world.end([session]);
    code
}

/// Two sessions whose documents ask for the lean transport (`transport/unicast/lowlatency`, QoS
/// off) open and carry a put each way, as zenoh-c's do, since upstream builds that transport into
/// every library; the CONTROL is the same document asking for QoS beside it, which zenoh refuses at
/// the open. Turned red by an engine built without the lean transport, which refuses the first open
/// by its mode.
#[test]
fn a_session_that_asks_for_the_lean_transport_opens() {
    let asking = |qos: &str| {
        [
            ("transport/unicast/qos/enabled", qos.to_owned()),
            ("transport/unicast/lowlatency", "true".to_owned()),
        ]
    };
    let (world, listener, dialler) = met(&asking("false"), &asking("false"));
    carried(&world, &dialler, &listener, 5, || ());
    carried(&world, &listener, &dialler, 5, || ());
    world.end([dialler, listener]);
    assert_eq!(
        listening_at(&World::locator(0), &asking("true")),
        Z_ENETWORK,
        "CONTROL"
    );
}

/// A session listening on an endpoint that states a QoS band and class opens, as upstream reads
/// both into the link's QoS state on every build, whatever the protocol
/// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs` @
/// `let metadata = endpoint.metadata();`). Turned red by a library whose engine does not carry an
/// endpoint's QoS metadata, which refuses the endpoint as one its links cannot honour.
#[test]
fn a_session_listening_on_an_endpoint_that_states_a_qos_band_opens() {
    let banded = format!("{}?prio=1-5;rel=1", World::locator(0));
    assert_eq!(listening_at(&banded, &[]), Z_OK);
}

/// The bytes a client's link wrote for one put of `len` bytes of a repeated byte, the two sessions
/// opened with `transport/unicast/compression/enabled` set to `compressed`.
#[cfg(feature = "transport_compression")]
fn wire_bytes_of_one_put(compressed: bool, len: usize) -> usize {
    let stated = [(
        "transport/unicast/compression/enabled",
        compressed.to_string(),
    )];
    let (world, listener, client) = met(&stated, &stated);
    carried(&world, &client, &listener, len, || world.tap(&client));
    let wrote = world.tapped().len();
    world.end([client, listener]);
    wrote
}

/// Two sessions whose config turns `transport/unicast/compression/enabled` on write a payload of
/// one repeated byte in far fewer bytes than the same pair with it off, the CONTROL, whose write
/// holds the whole payload. Turned red by a build whose engine does not carry the compression its
/// config asks for (the open is refused), by an open that leaves the document's compression out of
/// the engine's config (both write the payload whole), and by a link that offers compression and
/// writes its batches uncompressed.
#[cfg(feature = "transport_compression")]
#[test]
fn a_session_that_asks_for_compression_writes_a_repeated_payload_in_fewer_bytes() {
    // Half a batch, carried in one batch the peer reads whole.
    let len = wz_session_core::limits::SessionLimits::defaults().pico_unicast_batch_bytes() / 2;
    let plain = wire_bytes_of_one_put(false, len);
    assert!(
        plain >= len,
        "CONTROL: {plain} bytes written for a {len}-byte payload"
    );
    let compressed = wire_bytes_of_one_put(true, len);
    assert!(
        compressed * 4 < plain,
        "compressed {compressed} bytes against {plain} uncompressed for {len} bytes"
    );
}

/// A build with `stats` counts on the engine's links, as zenoh's transport does with its `stats`:
/// of one put, the client that makes it counts as sent what the peer counts as received, and no
/// less than its payload. Turned red by a build whose `stats` does not reach the engine's links, or
/// a count one of the two ends leaves out.
#[cfg(feature = "stats")]
#[test]
fn a_session_counts_what_its_links_sent_and_received() {
    const LEN: usize = 40;
    let (world, listener, client) = met(&[], &[]);
    let counted = || {
        let of = |session: &z_owned_session_t| {
            // SAFETY: a live session of the test's.
            let handle = unsafe { crate::session::session_handle(z_session_loan(session)) };
            handle
                .expect("an open session")
                .engine_ref()
                .transport_stats()
        };
        let (sent, received) = (of(&client).tx, of(&listener).rx);
        [(sent.t_msgs, sent.bytes), (received.t_msgs, received.bytes)]
    };
    let mut before = [(0, 0); 2];
    carried(&world, &client, &listener, LEN, || before = counted());
    let after = counted();
    let [sent, received] =
        [0, 1].map(|end| (after[end].0 - before[end].0, after[end].1 - before[end].1));
    assert_eq!(sent, received);
    assert!(sent.0 > 0 && sent.1 >= LEN, "{sent:?}");
    world.end([client, listener]);
}
