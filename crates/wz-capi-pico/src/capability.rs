// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_capability_present`: whether the library a program runs on was built with a capability
//! (rule D1 of `docs/design/zext-conventions.md`).
//!
//! A host program shipped once runs against libraries built with different features, so it asks
//! by a capability's stable id (`ZEXT_CAP_*` of `zext/version.h`, declared in every build)
//! before it calls a door of it, rather than finding the door missing. An image built for one
//! deployment knows its build at compile time, so the MCU presets leave this capability out.

use crate::version_info::zext_capability_t;

/// Each capability's id, as `zext/version.h` declares it, its name in the catalog
/// (`deploy/wz-config.toml`), which is this crate's feature of it, and whether this build has
/// it. An id is never reused or renumbered; a new capability takes the next number, and a retired
/// one (`RETIRED` in the tests) leaves its gap.
macro_rules! capabilities {
    ($($id:literal $name:tt)*) => {
        const CAPABILITIES: &[(zext_capability_t, &str, bool)] =
            &[$(($id, $name, cfg!(feature = $name)),)*];
    };
}

capabilities! {
    1 "link-udp"
    2 "scout"
    3 "peer"
    4 "multicast-transport"
    5 "multicast-declarations"
    6 "raweth-transport"
    7 "query"
    8 "queryable"
    9 "liveliness"
    10 "liveliness-get"
    11 "advanced"
    12 "advanced-source-retention"
    13 "advanced-node-clock"
    14 "advanced-time-grammar"
    15 "advanced-miss-self-retract"
    16 "scout-group-socket"
    17 "scout-rx-verdicts"
    18 "clock-source"
    19 "event-ring"
    20 "supervision"
    21 "resource-snapshot"
    22 "session-memory"
    23 "declarations-synced-event"
    24 "remote-declaration-watch"
    25 "gossip"
    26 "unstable-api"
    27 "connectivity"
    28 "link-event-cause"
    29 "link-facts"
    30 "admin-space"
    31 "local-subscriber"
    32 "local-queryable"
    33 "multi-thread"
    34 "session-step"
    35 "config-drive"
    36 "redeclare"
    37 "transmit-hold"
    38 "open-declared"
    39 "link-peer"
    40 "get-to-peer"
    41 "get-options"
    42 "callbacks-refused"
    43 "locality-check"
    44 "encoding-parts"
    45 "publication-options"
    46 "publisher-settings"
    47 "link-tls"
    48 "tls-mbedtls"
    49 "e2e-sender"
    50 "e2e-receiver"
    51 "e2e-sender-demux"
    52 "instance-key"
    53 "segment-sender"
    54 "e2e-supervision"
    55 "replay-cache"
    56 "message-catalog"
    57 "message-payload"
    58 "proto-text"
    59 "app-transport"
    60 "time-base"
    61 "object-pool"
    62 "object-pool-region"
    63 "placed-channels"
    64 "shared-key-ids"
    65 "link-settings"
    66 "switch-doors"
    67 "publish-retry"
    68 "keyexpr-on-links"
    69 "matching-links"
    70 "link-set-reads"
    71 "entity-link-table"
    72 "token-state"
    73 "key-set-closed"
    74 "config-policy"
    75 "conformance-digest"
    76 "capability-query"
    77 "config-document"
    78 "device-requires"
    80 "tx-expiry-run"
    81 "tx-fragment-credit"
    82 "tx-held-wait"
    84 "dial-in-flight"
    85 "dial-address-reader"
    86 "config-limits"
    87 "interest-future"
    88 "interest-answer"
    89 "multicast-locator-keys"
    90 "query-replies-with-final"
    91 "multicast-send-hold"
    92 "udp-listen"
    93 "link-admission"
    94 "accept-cookie"
    95 "face-send-places"
    96 "handshake-regions"
    97 "ext-body-rules"
    98 "outbound-key-canon"
    99 "scouting-ext-read-past"
    100 "advanced-number-after-time"
    101 "advanced-periodic-at-declare"
    102 "multicast-beside-unicast"
    103 "declaration-refusal-excludes"
    104 "testing-doors"
    105 "transfer-sender"
    106 "transfer-receiver"
    107 "concurrent-reads"
    108 "lease-expiry-close"
    109 "reassembly-router"
}

/// Whether this library was built with the capability `cap`; an id it does not know, 0
/// among them, answers false. In a build with `capability-query`.
#[no_mangle]
pub extern "C" fn zext_capability_present(cap: zext_capability_t) -> bool {
    CAPABILITIES
        .iter()
        .any(|&(id, _, built)| id == cap && built)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::version_info::{header_capabilities, VERSION_H};

    /// The ids of capabilities whose behaviour every build came to have, by name, as the header's
    /// list of retired ids states them.
    const RETIRED: &[(zext_capability_t, &str)] = &[(79, "tx-probe"), (83, "tx-stream-owed")];

    /// A retired id is in neither the table nor the header's constants, answers false as an id the
    /// library does not know, and is listed retired by the header. Turned red by a capability
    /// given a retired id, or a retired row or constant left in place.
    #[test]
    fn a_retired_id_is_never_given_again() {
        let declared = header_capabilities();
        for &(id, name) in RETIRED {
            assert!(
                CAPABILITIES.iter().all(|&(row, _, _)| row != id),
                "{name}: no row of the table"
            );
            assert!(
                declared.iter().all(|&(_, row)| row != id),
                "{name}: no constant of the header"
            );
            assert!(!zext_capability_present(id), "{name}: answers false");
            assert!(
                VERSION_H.contains(&format!(" *   {id}  {name}, revision ")),
                "{name}: the header lists it retired"
            );
        }
    }

    /// The table holds every id of the header under the same name, and nothing else. Turned red by
    /// an id of the header the table lacks, or a table row whose id the header gives another name.
    #[test]
    fn the_table_is_the_headers_ids() {
        let mut table: Vec<(String, zext_capability_t)> = CAPABILITIES
            .iter()
            .map(|&(id, name, _)| (name.to_uppercase().replace('-', "_"), id))
            .collect();
        let mut declared = header_capabilities();
        table.sort();
        declared.sort();
        assert_eq!(table, declared);
    }

    /// Each id answers whether its feature is in this build, this door's own among them; 0 and an
    /// id past the table answer false. Turned red by a door that answers true for an id it does
    /// not know, or by a row whose answer is not its feature's.
    #[test]
    fn each_id_answers_its_feature() {
        for &(id, name, built) in CAPABILITIES {
            assert_eq!(zext_capability_present(id), built, "{name}");
        }
        let own = CAPABILITIES
            .iter()
            .find(|&&(_, name, _)| name == "capability-query")
            .expect("the door's own capability has an id");
        assert!(zext_capability_present(own.0));
        assert!(!zext_capability_present(0));
        let past = CAPABILITIES.iter().map(|&(id, _, _)| id).max().unwrap_or(0) + 1;
        assert!(!zext_capability_present(past));
        assert!(!zext_capability_present(zext_capability_t::MAX));
    }
}
