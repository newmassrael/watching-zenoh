// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y207 — FOREIGN-INTEROP Put ENCODING: a watching-zenoh publisher emits a
//! `Put` carrying a non-default body encoding (`text/plain`), and a real
//! zenoh-pico `z_sub_attachment` CLI decodes + prints it as
//! `with encoding: text/plain`.
//!
//! ## The gap this closes
//!
//! wz's Put-metadata wire propagation (encoding / attachment / qos) is built —
//! `Session::publish` routes a metadata-bearing publish through
//! `build_push_literal_with_meta` -> `build_msg_put_with_meta` (encoding
//! field) and `build_body_extensions` (attachment ext) — but it had NEVER been
//! exercised against a non-wz decoder. Every existing wz->pico Put test sends a
//! bare value with the default encoding, so pico only ever decoded
//! `zenoh/bytes`. This test proves wz's `encoding` wire form (zenoh
//! `Encoding` = `VLE(id << 1 | schema_bit)` then optional schema) is decodable
//! by zenoh-pico's `_z_encoding_decode`.
//!
//! ## Why `text/plain` (packed_id 8) and z_sub_attachment
//!
//! wz's `EncodingHint.packed_id` IS the zenoh wire value `id << 1 | schema_bit`
//! (session/tests.rs: "text/plain = zenoh encoding id 4 -> wz packed_id 8").
//! `8 = 4 << 1`, no schema. zenoh-pico maps id 4 -> `"text/plain"`
//! (`vendor/zenoh-pico/src/api/encoding.c:39,94`,
//! `Z_FEATURE_ENCODING_VALUES = 1`). The stock `z_sub` prints only key+value;
//! `z_sub_attachment` additionally prints `with encoding: <mime>` for EVERY
//! sample (`vendor/zenoh-pico/examples/unix/c11/z_sub_attachment.c:61`), so it
//! is the witness. The assertion distinguishes "encoding propagated"
//! (`text/plain`) from "encoding dropped on the wire" (pico would print the
//! default `zenoh/bytes`).
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, and
//! pico's `z_sub_attachment` is a client dialled into it, started again until it subscribes
//! (`coop_peer_to_pico_sub`). The peer declares its publisher, waits until the publisher matches
//! pico's subscriber, and makes one Put of `text/plain`; what is
//! waited for after it is the `with encoding: text/plain` line. A dropped encoding surfaces as
//! the default `zenoh/bytes` in pico's output, so this leg also detects a feature dropped from
//! the engine's build.

use std::time::Duration;

use zenoh::bytes::Encoding;
use zenoh::Wait;

use super::coop_peer_to_pico_sub::{peer_and_pico_subscriber, publisher_matching};

const PUBLISH_KEYEXPR: &str = "demo/enc";
const SUB_KEYEXPR: &str = "demo/**";
const PAYLOAD: &str = "encoded-hello-from-wz";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: pubsub-encoding wz->pico partial
// wz-proves: pubsub-put wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_sub_attachment); Layer E runs via --ignored"]
fn wz_put_encoding_decoded_by_pico_zsub_attachment() {
    let (peer, mut pico) = peer_and_pico_subscriber(SUB_KEYEXPR);
    let publisher = peer
        .declare_publisher(PUBLISH_KEYEXPR)
        .wait()
        .expect("the wz peer declares its publisher");
    publisher_matching(&publisher, STALL);
    publisher
        .put(PAYLOAD)
        .encoding(Encoding::TEXT_PLAIN)
        .wait()
        .expect("the encoded put is sent");

    let received_witness = ">> [Subscriber] Received";
    let encoding_witness = "with encoding: text/plain";
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's text/plain Put (a dropped encoding would print the default \
         'with encoding: zenoh/bytes')",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(PAYLOAD)
                && captured.contains(encoding_witness)
        },
    ) {
        panic!("wz->pico Put-encoding interop FAILED.\n{msg}");
    }
}
