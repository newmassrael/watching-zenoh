// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y242 — FOREIGN-INTEROP Put CONGESTION + EXPRESS: a watching-zenoh
//! publisher emits a `Put` carrying a non-default qos byte (congestion
//! `Block` + `express` set), and a real zenoh-pico `z_sub_attachment` CLI
//! decodes it and prints `with congestion: 1` + `with express: 1`.
//!
//! ## The gap this closes (the named R311y240 follow-up)
//!
//! The Push outer QoS ext packs three sub-fields into ONE byte: priority
//! (low 3 bits) + congestion-control (bit 3, `nodrop`) + express (bit 4).
//! R311y240 (`wz_priority_to_pico_zsub`) proved the PRIORITY sub-field
//! wz->pico via pico's `z_sample_priority`, but left congestion + express
//! unproven. That round's scope note deferred them with the claim
//! "congestion has no per-sample getter; express is a batching-only
//! effect" — a claim that is FALSE on direct read of the vendor pin:
//! `zenoh-pico/include/zenoh-pico/api/primitives.h` declares BOTH
//! `z_sample_congestion_control` (line ~2255) and `z_sample_express`
//! (line ~2266), and `src/api/api.c` implements them as
//! `_z_n_qos_get_congestion_control(sample->qos)` /
//! `_z_n_qos_get_express(sample->qos)` — reading the SAME `sample->qos`
//! byte that y240 already proved is wire-populated. So both sub-fields
//! ARE foreign-observable; this test closes the remaining two.
//!
//! ## Scope — R311y312: the WHOLE qos byte, i.e. the whole `pubsub-qos` atom
//!
//! wz emits the whole packed byte in one ext (`build_push_outer_extensions`
//! writes `q.raw` — no sub-field masking), so all three sub-fields ride the
//! wire together. This test needs NO send-path change; it only sets the bits
//! and reads them back through pico's public getters.
//!
//! R311y312 widened the scope from "congestion + express" to all three, and
//! this file's proof claims below moved from the three per-field atoms onto
//! `pubsub-qos`. Two reasons, both structural:
//!
//! 1. R311y307 MERGED the three former per-field features into the single
//!    `pubsub-qos` atom, because one byte behind one gate is one compile unit.
//!    The three survive only as elidable cargo ALIASES with zero cfg sites of
//!    their own, so a proof claimed against them binds to no gated code. (This
//!    doc used to say the ext was "gated on `any(pubsub-priority /
//!    pubsub-congestion-control / pubsub-express)`" — that was the pre-y307
//!    union the merge dissolved, left stale here.)
//! 2. Partial claims never aggregate (`full = set(proven_full)`;
//!    `partial = proven_partial - full`), so splitting the byte's proof across
//!    two tests capped `pubsub-qos` at `partial` permanently. Asserting all
//!    three sub-fields in ONE test is what makes the claim FULL — and it is
//!    honest exactly because they share one byte: witnessing that byte
//!    round-trip through pico IS witnessing the atom.
//!
//! Note the honest limit, unchanged: this witnesses the express BIT's foreign
//! decode, NOT express's batching-flush SEMANTICS (a sender-side tx behaviour
//! with no receiver-observable proxy) — that effect is the independent
//! `transport-batching` axis.
//!
//! ## Why `RealTime`(1) + `Block`(1) + `express`(1) and not the default
//!
//! pico's default sample qos is `_Z_N_QOS_DEFAULT._val = 5`
//! (`src/protocol/definitions/network.c` 22) = priority `Data`(5), congestion
//! `DROP`(0), express `false`(0). `z_sample_congestion_control` returns
//! `Z_CONGESTION_CONTROL_BLOCK = 1` / `Z_CONGESTION_CONTROL_DROP = 0`
//! (`api/constants.h`), and `z_sample_express` returns the bit-4 boolean. If
//! wz DROPPED the qos byte on the wire, pico would decode the default and
//! print `with congestion: 0` + `with express: 0`. wz's
//! `build_push_outer_extensions` SUPPRESSES the ext when the byte equals
//! `QosLevel::DEFAULT` (0x05); `QosLevel::from_parts(RealTime, Block, true)`
//! packs to 0x19 (`1 | 1<<3 | 1<<4`), which is != DEFAULT, so the ext IS
//! emitted and pico decodes priority `1` + congestion `1` + express `1`. All
//! three genuinely discriminate "propagated" from "dropped", which would print
//! the defaults `5` / `0` / `0`.
//!
//! R311y314 — this section said `from_parts(Data, Block, true)` packing to
//! `0x1D`, and closed by calling this "the same discriminating shape AS the y240
//! priority witness". Both went stale the moment R311y312 promoted the publish to
//! `RealTime`: the byte is 0x19, and this test no longer RESEMBLES the y240
//! witness, it SUBSUMES it. y312 rewrote the `## Scope` section 24 lines above --
//! where it even called out an identically stale union claim as "left stale here"
//! -- and did not re-read the rest of its own module doc.
//!
//! ## The witness
//!
//! `scripts/build-zenoh-pico-cli.sh` build-time-patches `z_sub_attachment.c`
//! to print `with priority:` / `with congestion:` / `with express:` (the same
//! in-place patch y240 introduced, extended to all three getters; documented
//! in THIRD_PARTY.md, reverted on exit by the shared trap). The qos byte is
//! set by the publisher's priority, congestion control and express, which the
//! zenoh API carries onto every Push of the publisher.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, and
//! pico's `z_sub_attachment` is a client dialled into it, started again until it subscribes
//! (`coop_peer_to_pico_sub`). The peer declares its publisher, waits until the publisher matches
//! pico's subscriber, and makes one Put on the real-time band, under
//! `Block`, express; what is waited for after it is the `with priority: 1`, `with congestion: 1`
//! and `with express: 1` lines.

use std::time::Duration;

use zenoh::qos::{CongestionControl, Priority};
use zenoh::Wait;

use super::coop_peer_to_pico_sub::{peer_and_pico_subscriber, publisher_matching};

const PUBLISH_KEYEXPR: &str = "demo/qos";
const SUB_KEYEXPR: &str = "demo/**";
const PAYLOAD: &str = "qos-metadata-hello-from-wz";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: pubsub-qos wz->pico
// wz-proves: pubsub-put wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_sub_attachment); Layer E runs via --ignored"]
fn wz_put_congestion_express_decoded_by_pico_zsub_attachment() {
    let (peer, mut pico) = peer_and_pico_subscriber(SUB_KEYEXPR);
    // `RealTime`(1) is the discriminating priority, for the reason
    // wz_priority_to_pico_zsub.rs states: `Data`(5) is pico's own default, so it
    // would print 5 whether or not propagation works. One byte carries all three
    // sub-fields, so witnessing 0x01|0x08|0x10 through pico witnesses the atom.
    let publisher = peer
        .declare_publisher(PUBLISH_KEYEXPR)
        .priority(Priority::RealTime)
        .congestion_control(CongestionControl::Block)
        .express(true)
        .wait()
        .expect("the wz peer declares its publisher");
    publisher_matching(&publisher, STALL);
    publisher
        .put(PAYLOAD)
        .wait()
        .expect("the qos-metadata put is sent");

    let received_witness = ">> [Subscriber] Received";
    // congestion `Block` = 1, express = 1; a dropped qos byte would print the
    // default `0`/`0`, so the exact lines discriminate propagated from dropped.
    let priority_witness = "with priority: 1";
    let congestion_witness = "with congestion: 1";
    let express_witness = "with express: 1";
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's RealTime+Block+express Put (a dropped qos byte would print the \
         defaults 'with priority: 5' + 'with congestion: 0' + 'with express: 0')",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(PAYLOAD)
                && captured.contains(priority_witness)
                && captured.contains(congestion_witness)
                && captured.contains(express_witness)
        },
    ) {
        panic!("wz->pico Put-congestion/express interop FAILED.\n{msg}");
    }
}
