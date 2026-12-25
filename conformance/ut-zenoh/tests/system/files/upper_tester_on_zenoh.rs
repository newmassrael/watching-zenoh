// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the conformance suite's upper tester of zenoh's Rust API answers to every service primitive
//! above upstream zenoh, by the rows of [`super::upper_tester`].

use std::path::Path;

use super::upper_tester::holds;

/// What is refused is what the API has no place for, and what the protocol states no form of.
const ROWS: [(&str, &str); 38] = [
    ("SESSION-OPEN router", "Ok"),
    ("SESSION-OPEN client connect-to", "Ok"),
    ("SESSION-ZID", "Ok"),
    ("KEYEXPR-DECLARE", "Ok"),
    ("KEYEXPR-UNDECLARE", "Ok"),
    ("PUBLISHER-DECLARE priority congestion express", "Ok"),
    (
        "PUBLISHER-DECLARE priority 8",
        "InvalidArgument: priority: 8 is not a valid priority value. Admitted values are: [1-7].",
    ),
    ("PUBLISHER-PUT encoding attachment", "Ok"),
    (
        "PUBLISHER-PUT sample-timestamp",
        "Unsupported: sample-timestamp: the protocol states no form",
    ),
    ("PUBLISHER-DELETE attachment", "Ok"),
    ("PUBLISHER-DELETE", "Ok"),
    ("periodic-put", "Ok"),
    ("PUBLISHER-UNDECLARE", "Ok"),
    ("PUBLISHER-DECLARE reliability", "Ok"),
    (
        "SESSION-PUT encoding attachment priority congestion express",
        "Ok",
    ),
    (
        "SESSION-PUT priority 0",
        "InvalidArgument: priority: 0 is not a valid priority value. Admitted values are: [1-7].",
    ),
    ("SESSION-DELETE", "Ok"),
    ("SUBSCRIBER-DECLARE", "Ok"),
    ("SUBSCRIBER-UNDECLARE", "Ok"),
    ("SUBSCRIBER-DECLARE locality", "Ok"),
    ("QUERYABLE-DECLARE complete", "Ok"),
    ("QUERY-REPLY keyexpr", "Ok"),
    ("QUERY-END", "Ok"),
    (
        "QUERY-REPLY is-error keyexpr",
        "Unsupported: keyexpr: an error reply names none",
    ),
    ("QUERY-REPLY is-error", "Ok"),
    ("QUERYABLE-UNDECLARE", "Ok"),
    ("GET target consolidation query-timeout payload", "Ok"),
    ("TOKEN-DECLARE", "Ok"),
    ("TOKEN-UNDECLARE", "Ok"),
    ("SESSION-CLOSE", "Ok"),
    ("SESSION-CLOSE again", "UnknownHandle"),
    ("PUBLISHER-PUT after SESSION-CLOSE", "Failed"),
    ("SUBSCRIBER-UNDECLARE after SESSION-CLOSE", "Ok"),
    (
        "SUBSCRIBER-UNDECLARE of what the failure took",
        "UnknownHandle",
    ),
    ("KEYEXPR-UNDECLARE after SESSION-CLOSE", "Failed"),
    ("SESSION-OPEN peer listen-on port 0", "Ok"),
    ("SESSION-OPEN peer listen-on", "Ok"),
    ("reset", "Ok"),
];

#[test]
fn each_primitive_on_zenoh() {
    let program = Path::new(env!("CARGO_BIN_EXE_ut-zenoh"));
    holds("zenoh", program, ("zenoh", None), &ROWS);
}
