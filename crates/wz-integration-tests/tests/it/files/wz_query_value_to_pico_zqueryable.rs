// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! FOREIGN-INTEROP QUERY VALUE: a watching-zenoh querier sends a GET carrying a non-default
//! VALUE (payload `"wz-query-value"` and a non-default encoding, the query body's value ext
//! 0x03), and a real zenoh-pico `z_queryable` CLI decodes it in its query handler and prints
//! `with value 'wz-query-value'`.
//!
//! ## Observation path
//!
//! The get's payload and encoding go onto the outbound Query body VALUE ext (`ENC_ZBUF | 0x03`).
//! pico's Request decoder reads the body ext id `0x03` into the query's
//! `_value = {encoding, payload}` (`_z_value_decode`), and the STOCK `z_queryable` example
//! handler prints `with value '<payload>'` via `z_bytes_to_string(z_query_payload(query), ..)`
//! (`vendor/zenoh-pico/examples/unix/c11/z_queryable.c`; the `z_string_len > 0` guard means a
//! dropped value prints NO `with value` line). No pico patch is needed: the payload print is
//! stock (the source_info patch of `build-zenoh-pico-cli.sh` only ADDS a line).
//!
//! ## Why the encoding FRAMING is exercised (its value is pinned elsewhere)
//!
//! The querier attaches a NON-DEFAULT encoding (`application/json`, id 5), so the value ext body
//! is `encoding(id 5) || payload`. pico's `_z_value_decode` reads the encoding (consuming its
//! VLE prefix) and takes the REMAINDER as the payload, so pico prints the correct
//! `with value 'wz-query-value'` only if it consumed the encoding prefix at exactly the right
//! BOUNDARY. This proves the encoding's FRAMING, not its numeric value: a same-length wrong id
//! would yield the identical payload and also pass. The exact encoding bytes are pinned by the
//! in-process layer3 byte-compare (`layer3_request.rs`), not by this foreign leg.
//!
//! ## Harness shape
//!
//! The wz end is a peer of the zenoh API on the cooperative engine, listening on loopback, and
//! pico's `z_queryable` is a client dialled into it, started again until it declares its
//! queryable (`coop_peer_to_pico`). The peer declares its querier, waits until the querier
//! matches pico's queryable, and sends one get; what is waited for after it is the handler's
//! received-query line and its `with value` line.

use std::time::Duration;

use zenoh::bytes::Encoding;
use zenoh::Wait;

use super::coop_peer_to_pico::{listening_peer, pico_client, querier_matching, DECLARED};

const QUERY_KEYEXPR: &str = "demo/key";
const QABL_KEYEXPR: &str = "demo/**";
// A distinct payload the pico z_queryable echoes into `with value '<..>'`; a dropped value
// prints NO `with value` line (the stock handler guards on a non-empty payload).
const QUERY_VALUE: &str = "wz-query-value";
/// How long a wait for pico may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(12);

// wz-proves: query-value wz->pico partial
// wz-proves: query-get wz->pico
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_queryable); Layer E runs via --ignored"]
fn wz_query_value_decoded_by_pico_z_queryable() {
    let (peer, endpoint) = listening_peer();
    let mut pico = pico_client("z_queryable", QABL_KEYEXPR, &endpoint, DECLARED);
    let querier = peer
        .declare_querier(QUERY_KEYEXPR)
        .wait()
        .expect("the wz peer declares its querier");
    querier_matching(&querier, STALL);
    // Non-default encoding (id 5, no schema): forces pico to consume a real encoding prefix
    // before the payload, so the payload print is correct only if that framing is right.
    let _replies = querier
        .get()
        .payload(QUERY_VALUE)
        .encoding(Encoding::APPLICATION_JSON)
        .wait()
        .expect("the value-bearing get is sent");

    let query_received_witness = ">> [Queryable handler] Received Query";
    let value_witness = format!("with value '{QUERY_VALUE}'");
    if let Err(msg) = pico.printed(
        STALL,
        "to decode wz's query value (a dropped value would print NO 'with value' line)",
        |captured| captured.contains(query_received_witness) && captured.contains(&value_witness),
    ) {
        panic!("wz->pico query-value interop FAILED.\n{msg}");
    }
}
