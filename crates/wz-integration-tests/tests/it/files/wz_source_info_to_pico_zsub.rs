// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y243 — FOREIGN-INTEROP Put SOURCE_INFO: a watching-zenoh publisher
//! emits a `Put` carrying a non-default `source_info` (zid `[0xAB,0xCD]`,
//! eid 66, sn 153), and a real zenoh-pico `z_sub_attachment` CLI decodes it
//! and prints `with source_info eid: 66 sn: 153`.
//!
//! ## The gap this closes
//!
//! source_info was the last Put-body metadata slot with NO wz->pico witness:
//! encoding (y207), timestamp (y208), attachment (y209) and the QoS byte
//! (priority y240 / congestion+express y242) each gained a foreign witness,
//! while source_info's encode was pinned solely by the wz-internal unit test
//! `build_msg_put_with_meta_attaches_source_info_ext_and_sets_z_flag` — never
//! decoded by a foreign peer. This test closes it.
//!
//! ## Observation path (verified by direct read of vendor pin 3b3ab65)
//!
//! wz emits source_info as a body ext `ENC_ZBUF | 0x01`
//! (`source_info_ext.rs::encode_source_info_ext_entry`, header 0x41) whose
//! value bytes are `[(zid_len-1)<<4][zid][VLE eid][VLE sn]`. pico's
//! `_z_push_body_decode_extensions` decodes exactly that id at
//! `message.c:309-311` into `_body._put._commons._source_info`
//! (`_z_source_info_decode`, `message.c:196`: `(zidlen>>4)+1` then zid then
//! two `_z_zsize_decode`s — the byte-exact inverse of wz's encoder), the
//! subscription trigger copies it into the sample (`net/sample.c:31`
//! `dst->source_info = *source_info`), and `z_sample_source_info` returns it
//! (`api.c:1242`). That getter is gated on `Z_FEATURE_UNSTABLE_API`, which the
//! vendor build defaults OFF (`CMakeLists.txt:316`) — so
//! `scripts/build-zenoh-pico-cli.sh` now sets `-DZ_FEATURE_UNSTABLE_API=ON`
//! and prints the source_info line under `#ifdef Z_FEATURE_UNSTABLE_API`.
//!
//! ## Why these values discriminate
//!
//! `z_sample_source_info` returns NULL when the sender set no source_info
//! (`primitives.h:2239`), and the patched CLI prints the line only inside
//! `if (wz_si != NULL)`. So if wz DROPPED source_info the CLI would print NO
//! `with source_info` line at all and the test would time out — the exact
//! `eid: 66 sn: 153` line therefore discriminates "propagated" from "dropped",
//! and also proves the eid/sn VLE fields round-trip (a mis-encoded length or
//! swapped field would decode to different integers). eid 66 (0x42) + sn 153
//! (0x99) are arbitrary non-zero values distinct from any default.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, and
//! pico's `z_sub_attachment` is a client dialled into it, started again until it subscribes
//! (`coop_peer_to_pico_sub`). The peer declares its publisher, waits until the publisher matches
//! pico's subscriber, and makes one Put stating the source info; what
//! is waited for after it is the `with source_info` line.

use std::time::Duration;

use zenoh::sample::SourceInfo;
use zenoh::session::{EntityGlobalId, ZenohId};
use zenoh::Wait;

use super::coop_peer_to_pico_sub::{peer_and_pico_subscriber, publisher_matching};

const PUBLISH_KEYEXPR: &str = "demo/srcinfo";
const SUB_KEYEXPR: &str = "demo/**";
const PAYLOAD: &str = "source-info-hello-from-wz";
const SRC_EID: u32 = 66;
const SRC_SN: u32 = 153;
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: pubsub-source-info wz->pico partial
// wz-proves: pubsub-put wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_sub_attachment); Layer E runs via --ignored"]
fn wz_put_source_info_decoded_by_pico_zsub_attachment() {
    let (peer, mut pico) = peer_and_pico_subscriber(SUB_KEYEXPR);
    let publisher = peer
        .declare_publisher(PUBLISH_KEYEXPR)
        .wait()
        .expect("the wz peer declares its publisher");
    publisher_matching(&publisher, STALL);
    // zid [0xAB,0xCD] is arbitrary and not the peer's own: pico is the subscriber
    // here, so the send path encodes the source info verbatim.
    let zid = ZenohId::try_from(&[0xAB_u8, 0xCD][..]).expect("a two-byte zid");
    publisher
        .put(PAYLOAD)
        .source_info(SourceInfo::new(EntityGlobalId::new(zid, SRC_EID), SRC_SN))
        .wait()
        .expect("the source_info put is sent");

    let received_witness = ">> [Subscriber] Received";
    // eid 66 + sn 153; a dropped source_info would print NO `with source_info`
    // line (the CLI guards on `z_sample_source_info != NULL`), so the exact
    // line discriminates propagated from dropped AND proves the VLE fields.
    let source_info_witness = format!("with source_info eid: {SRC_EID} sn: {SRC_SN}");
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's source_info Put (a dropped source_info would print NO \
         'with source_info' line)",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(PAYLOAD)
                && captured.contains(&source_info_witness)
        },
    ) {
        panic!("wz->pico Put-source_info interop FAILED.\n{msg}");
    }
}
