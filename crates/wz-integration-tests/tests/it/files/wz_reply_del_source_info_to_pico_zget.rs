// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP REPLY-DELETE SOURCE_INFO: a watching-zenoh QUERYABLE answers a query with a
//! Delete-form Reply carrying a non-default `source_info` (zid `[0xDE,0x1E]`, eid 71, sn 17),
//! and a real zenoh-pico `z_get` CLI decodes it, printing `>> Received DELETE` (the reply
//! sample's kind) AND `with reply source_info eid: 71 sn: 17`.
//!
//! ## The carrier
//!
//! A Delete-form reply carries the same source_info body ext (`ENC_ZBUF | 0x01`) as the Put
//! form, and pico decodes it into a delete-kind `z_loaned_sample_t` read by the same
//! `z_sample_source_info` getter.
//!
//! ## What is (and is NOT) proven
//!
//! With this leg, source_info is foreign-proven on five carriers: Push-Put, Query, Reply-Put,
//! Push-Del and Reply-Del. ONE carrier remains, and it is NOT witnessable: wz can stamp an Err
//! reply's source_info and pico decodes it internally, but pico exposes NO getter for an Err
//! reply's source_info (`primitives.h` has only `z_reply_err_payload` /
//! `z_reply_err_encoding`), so it is foreign-non-observable, the boundary of what a foreign CLI
//! can observe and not an omission.
//!
//! ## Why the `>> Received DELETE` assertion (not just source_info)
//!
//! `z_sample_source_info` decodes identically for a Put or a Delete reply sample, so asserting
//! only the source_info line would pass even if the delete reply were sent as a Put, and would NOT
//! prove the DEL carrier. The stock z_get reply handler prints the sample kind
//! (`kind_to_str(z_sample_kind(sample))`, examples z_get.c), so a mis-sent Put
//! (`>> Received PUT`) fails this leg.
//!
//! ## Why these values discriminate
//!
//! `z_sample_source_info` returns NULL when the replier set none; the z_get patch prints the line
//! only inside `if (wz_rsi != NULL)`. eid 71 + sn 17 are distinct from the Put (66/153), Query
//! (77/88), Reply-Put (90/91) and Push-Del (44/55) legs, and eid 71 != sn 17 discriminates field
//! ordering.
//!
//! ## Harness shape
//!
//! The harness of `wz_reply_source_info_to_pico_zget.rs`, except that the queryable answers with
//! a Delete-form reply and the witness asserts `>> Received DELETE`.

use std::time::Duration;

use zenoh::sample::SourceInfo;
use zenoh::session::{EntityGlobalId, ZenohId};
use zenoh::Wait;

use super::coop_peer_to_pico::{listening_peer, pico_client, QUERYING};

const QUERY_KEYEXPR: &str = "demo/key";
const QABL_KEYEXPR: &str = "demo/**";
const SRC_EID: u32 = 71;
const SRC_SN: u32 = 17;
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

// wz-proves: query-reply wz->pico partial
// wz-proves: pubsub-source-info wz->pico partial
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_get); Layer E runs via --ignored"]
fn wz_reply_del_source_info_decoded_by_pico_z_get() {
    let (peer, endpoint) = listening_peer();
    let _queryable = peer
        .declare_queryable(QABL_KEYEXPR)
        .callback(|query| {
            let zid = ZenohId::try_from(&[0xDE_u8, 0x1E][..]).expect("a two-byte zid");
            query
                .reply_del(query.key_expr().clone())
                .source_info(SourceInfo::new(EntityGlobalId::new(zid, SRC_EID), SRC_SN))
                .wait()
                .expect("the sourced delete reply is sent");
        })
        .wait()
        .expect("the wz peer declares its queryable");
    let mut pico = pico_client("z_get", QUERY_KEYEXPR, &endpoint, QUERYING);

    let delete_witness = ">> Received DELETE";
    let source_info_witness = format!("with reply source_info eid: {SRC_EID} sn: {SRC_SN}");
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's sourced delete reply (a dropped source_info would print NO \
         'with reply source_info' line; a mis-sent Put would print '>> Received PUT')",
        |captured| captured.contains(delete_witness) && captured.contains(&source_info_witness),
    ) {
        panic!("wz->pico reply-del-source_info interop FAILED.\n{msg}");
    }
}
