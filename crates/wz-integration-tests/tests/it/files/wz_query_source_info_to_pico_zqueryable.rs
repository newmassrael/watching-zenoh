// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP QUERY SOURCE_INFO: a watching-zenoh querier sends a GET carrying a non-default
//! `source_info` (zid `[0xBE,0xEF]`, eid 77, sn 88), and a real zenoh-pico `z_queryable` CLI
//! decodes it in its query handler and prints `with query source_info eid: 77 sn: 88`.
//!
//! ## The carrier
//!
//! source_info rides the QUERY (Request) body under the same body ext as the Put carrier
//! (`ENC_ZBUF | 0x01`), a DISTINCT wire carrier decoded by a DISTINCT pico getter
//! (`z_query_source_info`, not `z_sample_source_info`). pico's Request decoder reads the body
//! ext into the query, and `z_query_source_info` (`primitives.h`) returns it, NULL when the
//! querier set none. Unlike the Put carrier's getter, `z_query_source_info`,
//! `z_source_info_id` and `z_source_info_sn` are declared outside the
//! `Z_FEATURE_UNSTABLE_API` block, so the z_queryable patch prints the source_info line with
//! NO `#ifdef` guard.
//!
//! ## Why these values discriminate
//!
//! `z_query_source_info` returns NULL when the querier set no source_info, and the patched
//! handler prints only inside `if (wz_qsi != NULL)`. A dropped source_info prints NO
//! `with query source_info` line, so the wait stalls and the leg fails. eid 77 + sn 88 (distinct
//! from the Put carrier's 66/153) prove the VLE fields round-trip on the query carrier
//! specifically.
//!
//! ## Harness shape
//!
//! The harness of `wz_query_value_to_pico_zqueryable.rs`, except that the get states a source
//! info instead of a value and the witness is the handler's `with query source_info` line.

use std::time::Duration;

use zenoh::sample::SourceInfo;
use zenoh::session::{EntityGlobalId, ZenohId};
use zenoh::Wait;

use super::coop_peer_to_pico::{listening_peer, pico_client, querier_matching, DECLARED};

const QUERY_KEYEXPR: &str = "demo/key";
const QABL_KEYEXPR: &str = "demo/**";
const SRC_EID: u32 = 77;
const SRC_SN: u32 = 88;
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: query-source-info wz->pico
// wz-proves: query-get wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_queryable); Layer E runs via --ignored"]
fn wz_query_source_info_decoded_by_pico_z_queryable() {
    let (peer, endpoint) = listening_peer();
    let mut pico = pico_client("z_queryable", QABL_KEYEXPR, &endpoint, DECLARED);
    let querier = peer
        .declare_querier(QUERY_KEYEXPR)
        .wait()
        .expect("the wz peer declares its querier");
    querier_matching(&querier, STALL);
    let zid = ZenohId::try_from(&[0xBE_u8, 0xEF][..]).expect("a two-byte zid");
    let _replies = querier
        .get()
        .source_info(SourceInfo::new(EntityGlobalId::new(zid, SRC_EID), SRC_SN))
        .wait()
        .expect("the sourced get is sent");

    let query_received_witness = ">> [Queryable handler] Received Query";
    let source_info_witness = format!("with query source_info eid: {SRC_EID} sn: {SRC_SN}");
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's query source_info (a dropped source_info would print NO \
         'with query source_info' line)",
        |captured| {
            captured.contains(query_received_witness) && captured.contains(&source_info_witness)
        },
    ) {
        panic!("wz->pico query-source_info interop FAILED.\n{msg}");
    }
}
