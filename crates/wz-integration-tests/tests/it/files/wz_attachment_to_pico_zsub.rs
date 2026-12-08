// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y209 — FOREIGN-INTEROP Put ATTACHMENT: a watching-zenoh publisher emits
//! a `Put` whose attachment carries a `ze_serializer` kv-pair sequence, and a
//! real zenoh-pico `z_sub_attachment` CLI deserializes + prints it as
//! `with attachment:` followed by one `i: <key>, <value>` line per pair.
//!
//! ## The gap this closes
//!
//! wz's attachment WIRE ext (PUSH body ext `0x43`) was proven to carry an
//! OPAQUE blob end-to-end wz<->wz (`metadata_wire_e2e.rs`, R311y207) — but the
//! blob's INTERNAL structure had never been decoded by a foreign peer. pico's
//! `z_sub_attachment` does not treat the attachment as opaque: it runs
//! `ze_deserializer_deserialize_sequence_length` then a per-element
//! `ze_deserializer_deserialize_string` key/value loop
//! (`vendor/zenoh-pico/examples/unix/c11/z_sub_attachment.c:70-83`). A bare
//! opaque blob (`b"wz-meta-blob"`) mis-decodes there — pico reads the first
//! byte as a pair count. This test proves wz can emit the STRUCTURED payload
//! pico expects, via `wz_session_core::attachment::serialize_kv_attachment`
//! (the `VLE(count)` + per-string `VLE(len) bytes` form, byte-identical to
//! pico's `ze_serializer`), so pico decodes and prints the real key/value pairs.
//!
//! ## Why z_sub_attachment and this witness
//!
//! `z_sub_attachment` is the only stock pico CLI that reads + prints the
//! attachment (the plain `z_sub` ignores it). Its `print_attachment`
//! (z_sub_attachment.c:35-41) emits `     %zu: %.*s, %.*s` per pair, so a
//! two-pair blob surfaces as `0: alpha, uno` and `1: beta, dos`. Asserting
//! BOTH lines proves the sequence-length decode (count == 2) AND the
//! per-element string decode — a dropped or mis-serialized count would print
//! zero pairs (or garbage), not these exact lines.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, and
//! pico's `z_sub_attachment` is a client dialled into it, started again until it subscribes
//! (`coop_peer_to_pico_sub`). The peer declares its publisher, waits until the publisher matches
//! pico's subscriber, and makes one Put whose attachment is two kv
//! pairs; what is waited for after it is the `with attachment:` line and one line per pair. The
//! exact kv-pair wire bytes are locked by the `serialize_kv_attachment_*` unit tests in
//! `wz-session-core/src/attachment.rs`; this leg is the foreign decoder's proof, which those
//! cannot give (pico exposes no wz-side field readback).

use std::time::Duration;

use wz_session_core::attachment::serialize_kv_attachment;
use zenoh::Wait;

use super::coop_peer_to_pico_sub::{peer_and_pico_subscriber, publisher_matching};

const PUBLISH_KEYEXPR: &str = "demo/att";
const SUB_KEYEXPR: &str = "demo/**";
const PAYLOAD: &str = "attach-hello-from-wz";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: pubsub-attachment wz->pico
// wz-proves: attachment-bytes wz->pico
// wz-proves: pubsub-put wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_sub_attachment); Layer E runs via --ignored"]
fn wz_put_attachment_decoded_by_pico_zsub_attachment() {
    let (peer, mut pico) = peer_and_pico_subscriber(SUB_KEYEXPR);
    let publisher = peer
        .declare_publisher(PUBLISH_KEYEXPR)
        .wait()
        .expect("the wz peer declares its publisher");
    publisher_matching(&publisher, STALL);
    // The two kv-pairs wz serializes into the attachment; pico prints them as
    // `i: key, value`. Distinctive strings keep the substring witnesses
    // unambiguous.
    let attachment = serialize_kv_attachment(&[
        (b"alpha".as_slice(), b"uno".as_slice()),
        (b"beta".as_slice(), b"dos".as_slice()),
    ]);
    publisher
        .put(PAYLOAD)
        .attachment(attachment)
        .wait()
        .expect("the attachment put is sent");

    let received_witness = ">> [Subscriber] Received";
    let attachment_header_witness = "with attachment:";
    let pair0_witness = "0: alpha, uno";
    let pair1_witness = "1: beta, dos";
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's kv-attachment Put (a mis-serialized kv-sequence would print \
         no pairs or other ones)",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(PAYLOAD)
                && captured.contains(attachment_header_witness)
                && captured.contains(pair0_witness)
                && captured.contains(pair1_witness)
        },
    ) {
        panic!("wz->pico Put-attachment interop FAILED.\n{msg}");
    }
}
