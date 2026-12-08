// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP REPLY SOURCE_INFO: a watching-zenoh QUERYABLE answers a query with a Reply
//! carrying a non-default `source_info` (zid `[0xF0,0x0D]`, eid 90, sn 91), and a real
//! zenoh-pico `z_get` CLI decodes it from the reply sample and prints
//! `with reply source_info eid: 90 sn: 91`.
//!
//! ## The carrier
//!
//! A Reply body IS a Put push-body (zenoh-pico `_z_reply_encode` -> `_z_push_body_encode`), so
//! it carries the same source_info body ext (`ENC_ZBUF | 0x01`) a Put does, and pico decodes it
//! into the reply SAMPLE, read back by the same `z_sample_source_info` getter the Put carrier
//! uses (a reply reaches `z_get`'s reply handler as a `z_loaned_sample_t`). That getter is
//! UNSTABLE-gated (`primitives.h`); the CLI build sets `-DZ_FEATURE_UNSTABLE_API=ON`, and the
//! z_get patch prints the line under `#ifdef Z_FEATURE_UNSTABLE_API`.
//!
//! ## Why these values discriminate
//!
//! `z_sample_source_info` returns NULL when the replier set none, and the patched z_get handler
//! prints only inside `if (wz_rsi != NULL)`. A dropped reply source_info prints NO
//! `with reply source_info` line, so the wait stalls and the leg fails. eid 90 != sn 91
//! discriminates field ordering; the values are distinct from the Put (66/153) and Query (77/88)
//! legs, proving the REPLY carrier specifically.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback
//! (`coop_peer_to_pico`). It declares its queryable BEFORE pico's `z_get` is started, so the
//! one query `z_get` sends when its session opens (it has no `-n`) finds it; `z_get` is
//! started again until it says it sends its query. What is waited for after that is the reply
//! line and the `with reply source_info` line.

use std::time::Duration;

use zenoh::sample::SourceInfo;
use zenoh::session::{EntityGlobalId, ZenohId};
use zenoh::Wait;

use super::coop_peer_to_pico::{listening_peer, pico_client, QUERYING};

const QUERY_KEYEXPR: &str = "demo/key";
const QABL_KEYEXPR: &str = "demo/**";
const REPLY_PAYLOAD: &str = "reply-from-wz-queryable";
const SRC_EID: u32 = 90;
const SRC_SN: u32 = 91;
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(15);

// wz-proves: query-reply wz->pico
// wz-proves: pubsub-source-info wz->pico partial
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_get); Layer E runs via --ignored"]
fn wz_reply_source_info_decoded_by_pico_z_get() {
    let (peer, endpoint) = listening_peer();
    let _queryable = peer
        .declare_queryable(QABL_KEYEXPR)
        .callback(|query| {
            let zid = ZenohId::try_from(&[0xF0_u8, 0x0D][..]).expect("a two-byte zid");
            query
                .reply(query.key_expr().clone(), REPLY_PAYLOAD)
                .source_info(SourceInfo::new(EntityGlobalId::new(zid, SRC_EID), SRC_SN))
                .wait()
                .expect("the sourced reply is sent");
        })
        .wait()
        .expect("the wz peer declares its queryable");
    let mut pico = pico_client("z_get", QUERY_KEYEXPR, &endpoint, QUERYING);

    let received_witness = ">> Received";
    // eid 90 + sn 91; a dropped reply source_info prints NO `with reply source_info` line (the
    // handler guards on `z_sample_source_info != NULL`).
    let source_info_witness = format!("with reply source_info eid: {SRC_EID} sn: {SRC_SN}");
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's reply source_info (a dropped reply source_info would print NO \
         'with reply source_info' line)",
        |captured| captured.contains(received_witness) && captured.contains(&source_info_witness),
    ) {
        panic!("wz->pico reply-source_info interop FAILED.\n{msg}");
    }
}
