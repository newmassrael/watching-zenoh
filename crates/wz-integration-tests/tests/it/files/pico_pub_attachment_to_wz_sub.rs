// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! REVERSE FOREIGN-INTEROP Put METADATA: a real zenoh-pico
//! `z_pub_attachment` client publishes a `Put` carrying all three body-metadata
//! dimensions at once, and a watching-zenoh subscriber DECODES each off the
//! delivered `Sample`. This is the reverse of the wz->pico legs (encoding,
//! timestamp, attachment): there wz is the emitter and pico the decoder; here
//! pico is the emitter and wz the decoder.
//!
//! ## What pico emits (z_pub_attachment.c:76-126)
//!
//! One `z_publisher_put` per iteration with:
//!   - attachment: a `ze_serializer` kv-sequence `[("source","C"),("index",N)]`
//!     (lines 109-117) — the exact wire form wz's `serialize_kv_attachment`
//!     produces, here decoded back by `deserialize_kv_attachment`.
//!   - encoding: `zenoh/string;utf8` (line 120). `zenoh/string` is pico
//!     encoding id 1 (`vendor/zenoh-pico/src/api/encoding.c:36`
//!     `ENCODING_CONSTANT_MACRO(ZENOH_STRING, ..., 1)`), and the wz wire form
//!     is `packed_id = id << 1 | schema_bit`, so a schema-bearing id-1 encoding
//!     is `packed_id = (1 << 1) | 1 = 3` with `schema = "utf8"`. This exercises
//!     wz's encoding-WITH-schema decode, which the schemaless text/plain of
//!     the wz->pico encoding leg does not.
//!   - timestamp: a real ntp64 from `z_timestamp_new` (lines 90-91,124). The
//!     value is pico's clock (non-deterministic), so the assertion is presence.
//!
//! Running with `-n 1` makes pico publish exactly once (idx=0, so the index
//! value is the deterministic "0") then close; by TCP ordering the wz peer reads
//! the Put before the close, so once pico has exited the count of delivered
//! samples is final.
//!
//! ## Why one test covers all three
//!
//! `z_pub_attachment` bundles attachment + encoding + timestamp on a single
//! Put, so one delivered `Sample` proves the whole reverse metadata track. The
//! wz-side field readback (impossible to get from a pico SUBSCRIBER, which is
//! why the wz->pico legs needed pico's stdout) is exactly what makes wz-as-
//! decoder assertable here.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback
//! (`coop_peer_to_pico`). It declares its subscriber BEFORE pico's `z_pub_attachment` is
//! started: pico's publisher arms a write filter (`_z_write_filter_create`) that suppresses
//! its Put until pico has seen a matching subscriber declaration, and its one-second sleep
//! before the Put is when its read task takes the peer's declaration in. Two preconditions,
//! each failing to no delivery rather than passing falsely: the subscriber names the IDENTICAL
//! literal key (pico's client filter matches by `_z_keyexpr_equals`, so a wildcard would not
//! open it), and pico is built multi-threaded (the CMake default), so its read task runs during
//! that sleep.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_session_core::attachment::deserialize_kv_attachment;
use zenoh::bytes::Encoding;
use zenoh::Wait;

use super::coop_peer_to_pico::{listening_peer, pico_client_with};

const KEYEXPR: &str = "demo/att";
/// The line `z_pub_attachment.c` prints once its session opened.
const OPENED: &str = "Declaring publisher for";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

/// Metadata decoded from the single delivered Sample.
#[derive(Default)]
struct CapturedMeta {
    keyexpr_ok: bool,
    attachment_pairs: Option<Vec<(Vec<u8>, Vec<u8>)>>,
    encoding: Option<Encoding>,
    timestamp_present: bool,
    fired: usize,
}

// wz-proves: pubsub-attachment pico->wz
// wz-proves: attachment-bytes pico->wz
// wz-proves: pubsub-encoding pico->wz partial
// wz-proves: pubsub-timestamp pico->wz partial
// wz-proves: pubsub-put pico->wz
// wz-proves: declare-subscriber wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_pub_attachment); Layer E runs via --ignored"]
fn wz_sub_decodes_pico_pub_attachment_metadata() {
    let (peer, endpoint) = listening_peer();
    let captured = Arc::new(Mutex::new(CapturedMeta::default()));
    let _subscriber = {
        let captured = captured.clone();
        peer.declare_subscriber(KEYEXPR)
            .callback(move |sample| {
                let mut c = captured.lock().unwrap();
                c.keyexpr_ok = sample.key_expr().as_str() == KEYEXPR;
                c.attachment_pairs = sample
                    .attachment()
                    .and_then(|attachment| deserialize_kv_attachment(&attachment.to_bytes()));
                c.encoding = Some(sample.encoding().clone());
                c.timestamp_present = sample.timestamp().is_some();
                c.fired += 1;
            })
            .wait()
            .expect("the wz peer declares the demo/att subscriber")
    };
    // ONE Put (`-n 1` -> idx=0), then close: pico declares a publisher, sleeps 1s, puts
    // (attachment + encoding + timestamp) and exits.
    let mut pico = pico_client_with("z_pub_attachment", KEYEXPR, &endpoint, &["-n", "1"], OPENED);
    let until = Instant::now() + STALL;
    while captured.lock().unwrap().fired == 0 {
        assert!(
            Instant::now() < until,
            "no sample of pico's z_pub_attachment reached the wz subscriber within {STALL:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        pico.ended(STALL),
        "pico z_pub_attachment did not exit after its one Put"
    );

    let c = captured.lock().unwrap();
    assert_eq!(
        c.fired, 1,
        "exactly one Sample delivered from pico's single (-n 1) Put"
    );
    assert!(
        c.keyexpr_ok,
        "the delivered Sample carries the published keyexpr"
    );
    assert_eq!(
        c.attachment_pairs.as_deref(),
        Some(
            &[
                (b"source".to_vec(), b"C".to_vec()),
                (b"index".to_vec(), b"0".to_vec())
            ][..]
        ),
        "wz deserialize_kv_attachment recovers pico's ze_serializer kv-pairs \
         [(source,C),(index,0)] (idx=0 from -n 1)"
    );
    assert_eq!(
        c.encoding,
        Some(Encoding::ZENOH_STRING.with_schema("utf8")),
        "zenoh/string (id 1) with the schema utf8 must decode off the wire as both"
    );
    assert!(
        c.timestamp_present,
        "pico's z_timestamp_new ntp64 must surface as Some on the delivered Sample"
    );
}
