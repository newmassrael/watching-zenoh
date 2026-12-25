// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y240 — FOREIGN-INTEROP Put PRIORITY: a watching-zenoh publisher emits a
//! `Put` carrying a non-default qos priority (`RealTime` = 1), and a real
//! zenoh-pico `z_sub_attachment` CLI decodes it and prints `with priority: 1`.
//!
//! ## The gap this closes
//!
//! wz's Put-metadata WIRE propagation for the outer Push QoS ext (priority /
//! congestion-control / express, packed one byte) is built — `Session::publish`
//! routes a metadata-bearing publish through `push_metadata()` ->
//! `build_push_literal_with_meta` -> `build_push_outer_extensions`, which emits
//! the `_Z_MSG_EXT_ENC_ZINT | 0x01` QoS ext when the packed byte differs from
//! `QosLevel::DEFAULT` — and it is wz<->wz proven (the field
//! threading in publish_options.rs + the outer-ext unit tests in push_build.rs). But the byte had
//! NEVER been decoded by a foreign peer: encoding (y207), timestamp (y208) and
//! attachment (y209) each gained a wz->pico witness, while the qos byte had
//! none. This test closes the PRIORITY SUB-FIELD wz->pico gap.
//!
//! ## Scope — priority sub-field ONLY
//!
//! The QoS ext byte packs priority (low 3 bits) + congestion (bit 3) + express
//! (bit 4). `z_sample_priority` witnesses ONLY the priority sub-field. This
//! test does NOT prove congestion-control or express foreign-decode — those
//! ride the same byte and are witnessed separately by
//! `wz_qos_congestion_express_to_pico_zsub` (R311y242) via pico's public
//! `z_sample_congestion_control` / `z_sample_express` getters (both DO exist
//! and read the same `sample->qos` byte — do not repeat the earlier "no
//! congestion getter" mis-read). Do not read this single test as a full "qos
//! cross-impl proven" claim.
//!
//! ## Why `RealTime` (1) and not the default
//!
//! pico's default sample priority is `Z_PRIORITY_DATA` = 5
//! (`constants.h`, `_Z_N_QOS_DEFAULT._val = 5`). If wz DROPPED the priority on
//! the wire, pico would decode the default and print `with priority: 5`. A
//! `Data`(5) publish is doubly wrong: wz's `build_push_outer_extensions`
//! SUPPRESSES the ext when the byte equals `QosLevel::DEFAULT` (0x05), so pico
//! would print 5 whether or not propagation works — a tautology. `RealTime`(1)
//! is maximally distinct: wz's `Priority::wire_byte()` is 1:1 with pico's
//! `z_priority_t` (`RealTime = 1` on both), the emitted qos byte is 0x01, and
//! pico decodes `0x01 & 0x07 = 1`. So `with priority: 1` genuinely
//! discriminates "priority propagated" from "priority dropped" (which prints
//! the default 5), the same discriminating shape as the y207 encoding witness
//! (`text/plain` vs the fallback `zenoh/bytes`).
//!
//! ## The witness
//!
//! The stock `z_sub_attachment` does NOT print priority; `scripts/
//! build-zenoh-pico-cli.sh` build-time-patches it to add a
//! `printf("    with priority: %d\n", (int)z_sample_priority(sample))` line
//! (the 2nd wz-side in-place pico-example patch, alongside the z_put.c
//! BLOCK-congestion patch; documented in THIRD_PARTY.md, reverted on exit by
//! the shared trap). `pubsub-qos` is in every build of the cooperative engine the wz peer runs
//! on, so the send side encodes the byte.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, and
//! pico's `z_sub_attachment` is a client dialled into it, started again until it subscribes
//! (`coop_peer_to_pico`). The peer declares its publisher, waits until the publisher matches
//! pico's subscriber, and makes one Put on the real-time band;
//! what is waited for after it is the `with priority: 1` line.

use std::time::Duration;

use zenoh::qos::Priority;
use zenoh::Wait;

use super::coop_peer_to_pico::{peer_and_pico_subscriber, publisher_matching};

const PUBLISH_KEYEXPR: &str = "demo/prio";
const SUB_KEYEXPR: &str = "demo/**";
const PAYLOAD: &str = "prioritized-hello-from-wz";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// R311y312 — was `pubsub-priority`, which R311y307 demoted to an elidable cargo
// alias of `pubsub-qos` with zero cfg sites of its own; a proof must bind to the
// atom's own gated code, and the code this test drives is gated on `pubsub-qos`.
// `partial` is the honest strength: this test witnesses the priority bits (0-2)
// of the qos byte, not the nodrop (3) or express (4) bits. The FULL claim on the
// whole byte is wz_qos_congestion_express_to_pico_zsub, which asserts all three.
// wz-proves: pubsub-qos wz->pico partial
// wz-proves: pubsub-put wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_sub_attachment); Layer E runs via --ignored"]
fn wz_put_priority_decoded_by_pico_zsub_attachment() {
    let (peer, mut pico) = peer_and_pico_subscriber(SUB_KEYEXPR);
    let publisher = peer
        .declare_publisher(PUBLISH_KEYEXPR)
        .priority(Priority::RealTime)
        .wait()
        .expect("the wz peer declares its publisher");
    publisher_matching(&publisher, STALL);
    publisher
        .put(PAYLOAD)
        .wait()
        .expect("the prioritized put is sent");

    let received_witness = ">> [Subscriber] Received";
    // `RealTime` = 1; a dropped priority would print the default `5`, so the
    // exact `with priority: 1` line discriminates propagated from dropped.
    let priority_witness = "with priority: 1";
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's RealTime-priority Put (a dropped priority would print the default \
         'with priority: 5')",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(PAYLOAD)
                && captured.contains(priority_witness)
        },
    ) {
        panic!("wz->pico Put-priority interop FAILED.\n{msg}");
    }
}
