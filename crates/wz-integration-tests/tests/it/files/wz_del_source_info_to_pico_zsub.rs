// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y246 — FOREIGN-INTEROP DELETE SOURCE_INFO: a watching-zenoh publisher
//! emits a `Delete` carrying a non-default `source_info` (zid `[0x11,0x22]`,
//! eid 44, sn 55), and a real zenoh-pico `z_sub_attachment` CLI decodes it and
//! prints `with kind: 1` (DELETE) + `with source_info eid: 44 sn: 55`.
//!
//! ## The gap this closes (the FOURTH source_info carrier — a whole-session catch)
//!
//! y243 proved source_info on the PUSH-PUT carrier, y244 on the QUERY body,
//! y245 on the REPLY-PUT body. The whole-session review of the y242→y245 batch
//! caught that the "source_info surface EXHAUSTED (Put/Query/Reply), only Err
//! remains" claim over-reached: the PUSH-DEL body is a fourth foreign-decodable
//! carrier those rounds missed. A Del is a genuinely distinct message type
//! (`_z_msg_del_t`, wire header `0x02`, NOT a Put), and it genuinely carries
//! source_info: wz's `build_msg_del_with_meta` emits the SAME
//! `encode_source_info_ext_entry` body ext (`ENC_ZBUF | 0x01`) on the Del, and
//! pico delivers the Delete as a delete-kind sample read back by the SAME
//! `z_sample_source_info` getter. This test closes the Push-Del carrier.
//!
//! ## What is (and is NOT) proven — do NOT read this as "exhausted"
//!
//! With y246, source_info is foreign-proven on FOUR carriers: Push-Put (y243),
//! Query (y244), Reply-Put (y245), Push-Del (y246). TWO source_info carriers
//! remain UNWITNESSED (per the y246 review — the "exhausted" instinct keeps
//! over-reaching by exactly one carrier, [[feedback-ledger-claims-conservative]]):
//!   - REPLY-DEL: a Delete-form reply. wz stamps it (`ResponseReplyBuilder`'s
//!     `CodecZenohMsgDel` arm, response_build.rs) and pico decodes it via the
//!     same `z_sample_source_info` on a delete-kind reply sample — but it is
//!     reachable only through the low-level builder (`ReplyOut::reply_del`
//!     takes no source_info), so no handler-level witness exists. By this
//!     test's own kind-matters rationale, reply-Del != reply-Put, so unproven.
//!   - ERR: wz CAN stamp Err source_info (`ResponseErrBuilder::source_info`)
//!     and pico DECODES it internally, but pico exposes NO per-sample getter
//!     for it (`primitives.h` has only `z_reply_err_payload` / `_encoding`), so
//!     it is foreign-NON-observable — nothing to witness, NOT "never stamped".
//!
//! ## Why the `with kind: 1` assertion (not just source_info)
//!
//! `z_sub_attachment` decodes source_info identically for a Put or a Delete
//! sample, so asserting only `with source_info eid: 44 sn: 55` would pass even
//! if wz's delete had a bug that sent a PUT — it would NOT
//! prove the DEL carrier. The z_sub_attachment patch therefore also prints
//! `with kind:` (`z_sample_kind`, stable API: 0=PUT / 1=DELETE); this test
//! asserts `with kind: 1`, so a mis-sent Put (`kind: 0`) fails, genuinely
//! proving the DEL send path + pico's delete-sample source_info delivery.
//!
//! ## Why these values discriminate
//!
//! `z_sample_source_info` returns NULL when the sender set none; the patched
//! CLI prints the line only inside `if (wz_si != NULL)`. A dropped Del
//! source_info prints no source_info line -> timeout -> panic. eid 44 + sn 55
//! are distinct from the Put(66/153) / Query(77/88) / Reply(90/91) witnesses,
//! and eid 44 != sn 55 discriminates field ordering.
//!
//! ## Harness shape
//!
//! The harness of `wz_source_info_to_pico_zsub.rs` (y243), except that the publisher makes one
//! Delete stating the source info and the witness adds the `with kind: 1` conjunct. No new pico
//! patch: the shared z_sub_attachment already prints `with kind:` + `with source_info` (the
//! y246 kind line + the y243 source_info line).

use std::time::Duration;

use zenoh::sample::SourceInfo;
use zenoh::session::{EntityGlobalId, ZenohId};
use zenoh::Wait;

use super::coop_peer_to_pico_sub::{peer_and_pico_subscriber, publisher_matching};

const PUBLISH_KEYEXPR: &str = "demo/del";
const SUB_KEYEXPR: &str = "demo/**";
const SRC_EID: u32 = 44;
const SRC_SN: u32 = 55;
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: pubsub-delete wz->pico
// wz-proves: pubsub-source-info wz->pico partial
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_sub_attachment); Layer E runs via --ignored"]
fn wz_del_source_info_decoded_by_pico_zsub_attachment() {
    let (peer, mut pico) = peer_and_pico_subscriber(SUB_KEYEXPR);
    let publisher = peer
        .declare_publisher(PUBLISH_KEYEXPR)
        .wait()
        .expect("the wz peer declares its publisher");
    publisher_matching(&publisher, STALL);
    // A Delete carries no payload (zenoh-pico `_z_n_msg_make_push_del`); the
    // source info rides the Del body ext.
    let zid = ZenohId::try_from(&[0x11_u8, 0x22][..]).expect("a two-byte zid");
    publisher
        .delete()
        .source_info(SourceInfo::new(EntityGlobalId::new(zid, SRC_EID), SRC_SN))
        .wait()
        .expect("the source_info delete is sent");

    let received_witness = ">> [Subscriber] Received";
    // kind 1 = DELETE (0 = PUT); a mis-sent Put would print `with kind: 0`.
    let kind_witness = "with kind: 1";
    // eid 44 + sn 55; a dropped source_info prints NO `with source_info` line.
    let source_info_witness = format!("with source_info eid: {SRC_EID} sn: {SRC_SN}");
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's source_info Delete (a dropped source_info would print NO \
         'with source_info' line; a mis-sent Put would print 'with kind: 0')",
        |captured| {
            captured.contains(received_witness)
                && captured.contains(kind_witness)
                && captured.contains(&source_info_witness)
        },
    ) {
        panic!("wz->pico Delete-source_info interop FAILED.\n{msg}");
    }
}
