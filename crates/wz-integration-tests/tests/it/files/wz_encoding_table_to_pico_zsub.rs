// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y260 — FOREIGN-INTEROP the WHOLE 53-entry ENCODING TABLE: a watching-zenoh
//! publisher emits one `Put` per predefined encoding id (0..=52), and a real
//! zenoh-pico `z_sub_attachment` CLI decodes each one and prints the MIME string
//! its OWN table maps that id to. Every id is checked against wz's table, so a
//! single-entry divergence between the two implementations fails the test.
//!
//! ## The gap this closes
//!
//! R311y207 (`wz_encoding_to_pico_zsub`) proved exactly ONE id — `text/plain`
//! (4) — which established that the `encoding` field crosses the wire at all.
//! It left the TABLE unproven: 52 other ids, each a separate opportunity for wz
//! and zenoh-pico to disagree about what a number means. A mismatch there is
//! silent and nasty — the payload arrives intact and is labelled as the wrong
//! media type, so a `application/cbor` sample decodes as, say, `application/cdr`
//! in the foreign consumer.
//!
//! wz's table is `wz_session_core::encoding::mime_for_id` (ids 0..=52, dense);
//! zenoh-pico's is the array in `vendor/zenoh-pico/src/api/encoding.c` behind
//! `Z_FEATURE_ENCODING_VALUES = 1`. This test makes the two tables meet on a
//! real socket, through a third: the zenoh API names an encoding by its MIME,
//! so each sample is published as the API's encoding of `mime_for_id(id)`, and the
//! id on the wire is the one the API's table gives that MIME. A disagreement of
//! that table with wz's prints as a mismatch as one with pico's does. wz's own table is the expected-value SSOT here — the test never
//! restates it, so it cannot drift from the implementation it checks.
//!
//! ## Why the witness is per-id and not a set
//!
//! `z_sub_attachment` prints, for each sample, two CONSECUTIVE lines
//! (`vendor/zenoh-pico/examples/unix/c11/z_sub_attachment.c:59,61`):
//!
//! ```text
//! >> [Subscriber] Received ('demo/enc': 'enc-13')
//!     with encoding: application/protobuf
//! ```
//!
//! so tagging each Put's PAYLOAD with its id correlates the id to the MIME pico
//! resolved for it. Merely asserting that the SET of printed MIMEs equals the set
//! of wz's 53 would pass a table PERMUTATION (wz id 4 -> "text/plain" while pico
//! id 4 -> "application/json", with 5 swapped the other way). The pairing closes
//! that.
//!
//! ## What is (and is NOT) proven — do NOT read this as "encoding exhausted"
//!
//! - The 52 non-default ids are DISCRIMINATING witnesses: had wz dropped or
//!   mis-encoded the encoding field, pico would print the default `zenoh/bytes`
//!   instead of the expected MIME.
//! - Id 0 (`zenoh/bytes`, the `encoding-empty` atom) is NOT discriminating on its
//!   own: pico prints `zenoh/bytes` both when wz sends id 0 explicitly and when
//!   the encoding field is absent entirely. The other 52 ids in the same session
//!   prove the field is transmitted, but the id-0 line alone cannot tell the two
//!   apart. Hence `encoding-empty` is claimed `partial`.
//! - The SCHEMA sub-field (`id << 1 | 1`, then the schema bytes) is NOT exercised
//!   here in the wz->pico direction; it is proven only pico->wz, by
//!   `pico_pub_attachment_to_wz_sub`. That is why `pubsub-encoding wz->pico` stays
//!   `partial` rather than being promoted by this test.
//! - `encoding-mime` is likewise `partial`, NOT full. That atom is the whole MIME
//!   subsystem — `mime_for_id` AND `id_for_mime` AND `encoding_from_mime` /
//!   `encoding_to_mime` (the `"mime;schema"` parse) AND the `ID_CUSTOM` (0xFFFF)
//!   fallback for an unknown MIME. This test witnesses exactly one of those, in one
//!   direction: the id -> MIME half of the table. The same absence of the schema path
//!   that keeps `pubsub-encoding` partial keeps this one partial too.
//! - The five per-family atoms (`encoding-utf8` / `-json` / `-cbor` / `-protobuf` /
//!   `-bytes`) ARE full, but only because the sweep publishes the encoding each of
//!   their NAMED CONSTANTS (`NAMED_ENCODINGS`) names, not a hand-built id: the
//!   constant's id goes through wz's table to the MIME published, which pico's line
//!   is held to as spelled out beside the constant. Each atom's inventory entry
//!   defines it as its `EncodingHint::<NAME>` const; a sweep that never touched those
//!   consts would keep passing if one of them were re-pointed at the wrong id, while
//!   every caller silently mislabelled its payload. The claim has to bind to the code
//!   the atom IS.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, and
//! pico's `z_sub_attachment` is a client dialled into it, started again until it subscribes
//! (`coop_peer_to_pico_sub`). The peer declares its publisher, waits until the publisher matches
//! pico's subscriber, and publishes the sweep once: all 53 ids AND
//! the 6 named constants. The leg completes when every (payload, MIME) pair has been observed
//! with none disagreeing.

use std::time::Duration;

use wz_session_core::encoding::mime_for_id;
use wz_session_core::sample::EncodingHint;
use zenoh::bytes::Encoding;
use zenoh::Wait;

use super::coop_peer_to_pico_sub::{peer_and_pico_subscriber, publisher_matching};

const PUBLISH_KEYEXPR: &str = "demo/enc";
const SUB_KEYEXPR: &str = "demo/**";
/// The predefined-id range of the zenoh encoding table. wz's `mime_for_id` is the
/// SSOT for the mapping; this is only its extent.
const LAST_PREDEFINED_ID: u16 = 52;
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The NAMED encoding constants, each paired with the MIME string it promises.
///
/// This table is what binds the per-family claims (`encoding-json`, `encoding-cbor`,
/// ...) to the code those atoms are actually DEFINED as: each atom's inventory entry
/// names its `EncodingHint::<NAME>` const, not a bare number. Publishing `id << 1` by
/// hand would prove the table while leaving the constants unwitnessed -- flip
/// `ID_APPLICATION_JSON` from 5 to 6 and a hand-built sweep still passes, while every
/// caller of `EncodingHint::APPLICATION_JSON` silently mislabels its payload as
/// `text/json`. So the constants themselves go on the wire, and the MIME each one is
/// expected to mean is spelled out here rather than looked up from the same table the
/// other half of this test is checking.
const NAMED_ENCODINGS: &[(EncodingHint, &str)] = &[
    (EncodingHint::ZENOH_BYTES, "zenoh/bytes"), // encoding-empty
    (
        EncodingHint::APPLICATION_OCTET_STREAM,
        "application/octet-stream",
    ), // encoding-bytes
    (EncodingHint::TEXT_PLAIN, "text/plain"),   // encoding-utf8
    (EncodingHint::APPLICATION_JSON, "application/json"), // encoding-json
    (EncodingHint::APPLICATION_CBOR, "application/cbor"), // encoding-cbor
    (EncodingHint::APPLICATION_PROTOBUF, "application/protobuf"), // encoding-protobuf
];

/// Payload that tags a sample with the encoding id it was published under, so
/// pico's `Received (...)` line and its following `with encoding:` line can be
/// paired back to the id under test.
fn payload_for(id: u16) -> String {
    format!("enc-{id}")
}

/// Payload tag for the named-constant sweep, kept disjoint from `payload_for`.
fn named_payload_for(index: usize) -> String {
    format!("named-{index}")
}

/// Pair pico's two-line-per-sample output back into (payload, mime).
///
/// `z_sub_attachment` prints `>> [Subscriber] Received ('<key>': '<value>')` and
/// then `    with encoding: <mime>` for the SAME sample, so the mime belongs to
/// the payload on the line immediately above it.
fn observed_pairs(captured: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut last_payload: Option<String> = None;
    // pico is still appending while we read, so the final line may be a TORN fragment
    // (`    with encoding: application/js`). Parsing it would yield a truncated MIME and
    // trip the mismatch branch -- surfacing a transient short read as the alarming
    // "wz and zenoh-pico DISAGREE on the encoding table". Only whole lines are evidence.
    let whole = match captured.rfind('\n') {
        Some(i) => &captured[..=i],
        None => "",
    };
    for line in whole.lines() {
        if let Some(rest) = line.split_once("Received ('") {
            last_payload = rest
                .1
                .split_once("': '")
                .and_then(|(_, v)| v.split_once("')"))
                .map(|(v, _)| v.to_string());
            continue;
        }
        if let Some((_, mime)) = line.split_once("with encoding: ") {
            if let Some(p) = last_payload.take() {
                out.push((p, mime.trim().to_string()));
            }
        }
    }
    out
}

/// The zenoh API's encoding of the MIME wz's table gives the predefined `id`.
fn encoding_of_id(id: u16) -> Encoding {
    Encoding::from(mime_for_id(id).expect("wz table is dense over 0..=52"))
}

/// The encoding a named constant names: its id, without the schema bit of the packed
/// wire value, through wz's table, so a constant re-pointed at another id publishes
/// that id's MIME and pico's line disagrees with the one spelled out beside it.
fn encoding_of_hint(hint: &EncodingHint) -> Encoding {
    let id = u16::try_from(hint.packed_id >> 1).expect("a named constant is a predefined id");
    encoding_of_id(id)
}

// wz-proves: encoding-mime wz->pico partial
// wz-proves: encoding-utf8 wz->pico
// wz-proves: encoding-json wz->pico
// wz-proves: encoding-cbor wz->pico
// wz-proves: encoding-protobuf wz->pico
// wz-proves: encoding-bytes wz->pico
// wz-proves: encoding-empty wz->pico partial
// wz-proves: pubsub-encoding wz->pico partial
// wz-proves: pubsub-put wz->pico
// wz-proves: codec-push wz->pico
// wz-proves: codec-frame wz->pico
// wz-proves: keyexpr-literal wz->pico
// wz-proves: session-unicast-accept wz->pico
// wz-proves: transport-link-tcp wz->pico
// wz-proves: transport-unicast wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_sub_attachment); Layer E runs via --ignored"]
fn wz_full_encoding_table_decoded_by_pico_zsub_attachment() {
    let (peer, mut pico) = peer_and_pico_subscriber(SUB_KEYEXPR);
    let publisher = peer
        .declare_publisher(PUBLISH_KEYEXPR)
        .wait()
        .expect("the wz peer declares its publisher");
    publisher_matching(&publisher, STALL);

    // Expected (payload, mime) across BOTH sweeps:
    //   - the whole table:      id           -> mime_for_id(id)   (the 53-entry table)
    //   - the named constants:  EncodingHint -> the MIME it promises (the atoms' code)
    let mut expected: Vec<(String, &'static str)> = (0..=LAST_PREDEFINED_ID)
        .map(|id| {
            (
                payload_for(id),
                mime_for_id(id).expect("wz table is dense over 0..=52"),
            )
        })
        .collect();
    expected.extend(
        NAMED_ENCODINGS
            .iter()
            .enumerate()
            .map(|(i, (_, mime))| (named_payload_for(i), *mime)),
    );

    // Both sweeps are published once: pico's subscriber matches and the link is a
    // stream, so every Put reaches it, and what is waited for below is pico's lines.
    for id in 0..=LAST_PREDEFINED_ID {
        publisher
            .put(payload_for(id))
            .encoding(encoding_of_id(id))
            .wait()
            .expect("the encoded put is sent");
    }
    for (i, (hint, _)) in NAMED_ENCODINGS.iter().enumerate() {
        publisher
            .put(named_payload_for(i))
            .encoding(encoding_of_hint(hint))
            .wait()
            .expect("the named-constant put is sent");
    }

    let check = |captured: &str| {
        let pairs = observed_pairs(captured);
        let mut missing = Vec::new();
        let mut mismatched = Vec::new();
        for (want_payload, want_mime) in &expected {
            match pairs.iter().find(|(p, _)| p == want_payload) {
                None => missing.push(want_payload.clone()),
                Some((_, got)) if got != want_mime => {
                    mismatched.push((want_payload.clone(), *want_mime, got.clone()));
                }
                Some(_) => {}
            }
        }
        (missing, mismatched)
    };
    // `observed_pairs` reads whole lines only, so a pair it found is the pair pico
    // printed, and a disagreement is final when it is first seen: the wait ends on
    // either, and the verdict is read from the lines it ended on.
    let captured = pico
        .printed(STALL, "to decode every sample of the sweep", |captured| {
            let (missing, mismatched) = check(captured);
            missing.is_empty() || !mismatched.is_empty()
        })
        .unwrap_or_else(|stalled| {
            let (missing, _) = check(&pico.captured());
            panic!(
                "pico decoded {} of the {} expected samples; missing {missing:?}\n{stalled}",
                expected.len() - missing.len(),
                expected.len(),
            )
        });
    let (_, mismatched) = check(&captured);
    // A real cross-impl fidelity divergence: the payload arrives intact but the
    // foreign decoder labels it a different media type.
    assert!(
        mismatched.is_empty(),
        "wz and zenoh-pico DISAGREE on the encoding table for {} sample(s):\n{}",
        mismatched.len(),
        mismatched
            .iter()
            .map(|(p, want, got)| format!("  {p}: wz says {want}, pico decoded {got}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
