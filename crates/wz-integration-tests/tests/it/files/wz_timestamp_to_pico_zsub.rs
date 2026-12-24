// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y208 — FOREIGN-INTEROP Put TIMESTAMP: a watching-zenoh publisher emits a
//! `Put` carrying an explicit body timestamp, and a real zenoh-pico
//! `z_sub_attachment` CLI decodes it and prints `with timestamp: <ntp64>`.
//!
//! ## The gap this closes
//!
//! wz's Put timestamp reaches the wire via `Session::publish` ->
//! `build_push_literal_with_meta` -> `build_msg_put_with_meta`, which sets the
//! `MsgPut.timestamp` field (`gated_timestamp_field`, gated `pubsub-timestamp`)
//! AND the header T-flag `0x20` (`push_build.rs`), so a patched peer decodes it
//! off `header & 0x20`. This test proves a foreign peer reads
//! the timestamp; that wz reads it back is `wz-capi-coop`'s `tests::transport_mode`.
//!
//! ## Witness
//!
//! `z_sub_attachment` prints `with timestamp: <ntp64-u64>` ONLY when the
//! delivered sample carries a timestamp
//! (`vendor/zenoh-pico/examples/unix/c11/z_sub_attachment.c`:
//! `if (ts != NULL) printf(... z_timestamp_ntp64_time(ts))`). So the assertion
//! is a positive discriminator: a dropped timestamp prints no line and the
//! test fails loudly (no false-positive, self-detects a feature-drop).
//! `z_timestamp_ntp64_time` returns the raw ntp64 `time` word, which is exactly
//! the NTP64 time of the timestamp the put states, so pico prints its decimal verbatim.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, and
//! pico's `z_sub_attachment` is a client dialled into it, started again until it subscribes
//! (`coop_peer_to_pico`). The peer declares its publisher, waits until the publisher matches
//! pico's subscriber, and makes one Put stamped with `TS_TIME`; what
//! is waited for after it is the `with timestamp:` line.

use std::time::Duration;

use zenoh::time::{Timestamp, TimestampId, NTP64};
use zenoh::Wait;

use super::coop_peer_to_pico::{peer_and_pico_subscriber, publisher_matching};

const PUBLISH_KEYEXPR: &str = "demo/ts";
const SUB_KEYEXPR: &str = "demo/**";
const PAYLOAD: &str = "timestamped-hello-from-wz";
// A distinctive ntp64 `time` word; pico prints it verbatim in decimal.
const TS_TIME: u64 = 0x0102_0304_0506_0708;
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: pubsub-timestamp wz->pico
// wz-proves: time-ntp64 wz->pico partial
// wz-proves: pubsub-put wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_sub_attachment); Layer E runs via --ignored"]
fn wz_put_timestamp_decoded_by_pico_zsub_attachment() {
    let (peer, mut pico) = peer_and_pico_subscriber(SUB_KEYEXPR);
    let publisher = peer
        .declare_publisher(PUBLISH_KEYEXPR)
        .wait()
        .expect("the wz peer declares its publisher");
    publisher_matching(&publisher, STALL);
    let stamp = Timestamp::new(
        NTP64(TS_TIME),
        TimestampId::try_from(&[0xAB_u8][..]).expect("a one-byte timestamp id"),
    );
    publisher
        .put(PAYLOAD)
        .timestamp(stamp)
        .wait()
        .expect("the timestamped put is sent");

    let received_witness = ">> [Subscriber] Received";
    let timestamp_witness = format!("with timestamp: {TS_TIME}");
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's timestamped Put (a dropped timestamp prints no 'with timestamp' line)",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(PAYLOAD)
                && captured.contains(&timestamp_witness)
        },
    ) {
        panic!("wz->pico Put-timestamp interop FAILED.\n{msg}");
    }
}
