// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP unicast fragmentation, SENDER direction: a watching-zenoh publisher emits an
//! oversize `Put` that fragments into a `T_MID_FRAGMENT` chain on TX, and a real zenoh-pico
//! `z_sub` reassembles it into one byte-exact Sample.
//!
//! The reverse leg, a pico `z_put` fragment chain reassembled by wz, is
//! `wz_reassembles_pico_fragment_tx.rs`. This one proves wz's `T_MID_FRAGMENT` wire encoding
//! (fragment header, more-bit, SN) is reassemblable by zenoh-pico's defrag path
//! (`vendor/zenoh-pico/src/transport/unicast/rx.c`).
//!
//! ## Why batch_size = 64, and how fragmentation is proven
//!
//! The wz peer states `transport/link/tx/batch_size: 64`; zenoh-pico's default unicast batch is
//! 2048, so the two negotiate `min(64, 2048) = 64` and a 200-byte Put does not fit one batch.
//! pico's 2048-byte RX buffer would accept an unfragmented frame as well, so pico's reassembled
//! Sample alone cannot tell the two apart. The link runs through a counting relay
//! (`spawn_counting_relay`), and the leg holds what the peer sent once the handshake agreed the
//! batch: every batch at most 64 bytes, and at least two of them FRAGMENT messages. The InitAck
//! goes before the batch is agreed and carries a cookie wider than 64 bytes, so it is not held.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, and
//! pico's `z_sub` is a client dialled into it through the tap, started again until it declares
//! its subscriber (`coop_peer_to_pico`). The peer declares its publisher, waits until it
//! matches pico's subscriber, and puts the oversize payload once; what is waited for after it is
//! pico's received line with the full payload.

use std::time::Duration;

use wz_codecs::wire_const::T_MID_FRAGMENT;
use wz_integration_tests::common::frag_payload;
use wz_integration_tests::wire_tap::Side;
use zenoh::Wait;

use super::coop_peer_to_pico::{
    listening_peer_stating, pico_client, publisher_matching, relay_in_front_of, DECLARED,
};

// wz publishes on this leaf; pico subscribes the wildcard below so pico's receive-side
// literal-keyexpr (id=0 + suffix) resolver and local matcher fire.
const PUBLISH_KEYEXPR: &str = "demo/frag";
const SUB_KEYEXPR: &str = "demo/**";
/// The batch the peer states, below pico's 2048, so it is the one the link negotiates.
const BATCH_SIZE: usize = 64;
/// More than one batch of payload.
const PAYLOAD_LEN: usize = 200;
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: transport-fragmentation wz->pico partial
// wz-proves: pubsub-put wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_sub); Layer E runs via --ignored"]
fn wz_tx_fragmented_put_reassembled_by_pico_zsub() {
    let payload = frag_payload(PAYLOAD_LEN);
    let (peer, endpoint) = listening_peer_stating(&format!(
        "transport: {{ link: {{ tx: {{ batch_size: {BATCH_SIZE} }} }} }},"
    ));
    let (relay, through) = relay_in_front_of(&endpoint, T_MID_FRAGMENT);
    let mut pico = pico_client("z_sub", SUB_KEYEXPR, &through, DECLARED);
    let publisher = peer
        .declare_publisher(PUBLISH_KEYEXPR)
        .wait()
        .expect("the wz peer declares its publisher");
    publisher_matching(&publisher, STALL);
    publisher
        .put(payload.as_str())
        .wait()
        .expect("the oversize put is sent");

    let received_witness = ">> [Subscriber] Received";
    if let Err(msg) = pico.printed(
        STALL,
        &format!("to print the reassembled {PAYLOAD_LEN}B Put"),
        |captured| captured.contains(received_witness) && captured.contains(&payload),
    ) {
        panic!("wz->pico TX-fragmentation interop FAILED.\n{msg}");
    }
    let lengths = relay.session_batch_lengths(Side::FromListener);
    assert!(
        lengths.iter().all(|&length| length <= BATCH_SIZE),
        "the wz peer wrote a batch over the negotiated {BATCH_SIZE} B: {lengths:?}"
    );
    let fragments = relay.acceptor_to_dialer_count();
    assert!(
        fragments >= 2,
        "the {PAYLOAD_LEN}B Put must leave the wz peer as a multi-chunk FRAGMENT chain at batch \
         {BATCH_SIZE} (saw {fragments} fragment batches)"
    );
}
