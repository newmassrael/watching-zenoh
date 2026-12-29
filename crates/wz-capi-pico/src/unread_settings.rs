// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a config states and the session it opens does not read, told to the library's log, once an
//! open, past the reading of the config: the members of its document, its keys, the policies and
//! the limits no code of this library reads, the TLS keys an endpoint states and its link is not
//! made of, and a mode its listen locator overrides. No code of an open changes for any of it.
//!
//! Names alone are written, never a value, which may be a secret.

#[cfg(feature = "config-limits")]
use wz_session_core::locator_grammar::{split_byte, split_once_byte};

use crate::config::{
    ConfigState, ADD_TIMESTAMP_KEY, MULTICAST_LOCATOR_KEY, MULTICAST_SCOUTING_KEY,
    SCOUTING_TIMEOUT_KEY, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY,
    Z_CONFIG_SESSION_ZID_KEY,
};
use crate::session::{names_no_link, OpenConfig, OpenReading, ReadEndpoints};
use crate::told_names::tell as tell_names;

/// pico `Z_CONFIG_SCOUTING_WHAT_KEY`, which a build without scouting has no name of.
const SCOUTING_WHAT_KEY: u8 = 0x48;

/// The policies a config may state and no code of this library reads: those of a node that routes,
/// those another ABI's engine reads, and those of a machine this build leaves out.
#[cfg(feature = "config-policy")]
const NO_READER_POLICIES: &[&str] = &[
    "subscriber-overload",
    "routing-face-drive",
    "routing-table-sharing",
    "router-declared-key",
    "tls-material-at-link",
    // Read as the build decides it: every reader of an endpoint's text takes the one rule.
    "endpoint-pair-rule",
    #[cfg(not(feature = "supervision"))]
    "supervision-after-expiry",
];

/// The limits of a session a config may state and no code of this library reads, as
/// [`NO_READER_POLICIES`].
#[cfg(any(feature = "config-document", feature = "config-limits"))]
const NO_READER_LIMITS: &[&str] = &[
    "ROUTER_MAX_SUBSCRIBERS",
    "ROUTER_MAX_QUERYABLES",
    "ROUTER_MAX_TOKENS",
    "ROUTER_MAX_INTERESTS",
    "MAX_MULTICAST_REPLIES",
    #[cfg(not(feature = "keyexpr-declare-on-interest"))]
    "MAX_INBOUND_KEY_INTERESTS",
    #[cfg(not(feature = "tx-expiry-run"))]
    "TX_EXPIRY_CLOSE_AFTER",
    #[cfg(not(feature = "commit-rows"))]
    "OPEN_COMMITTED_ROWS",
];

/// The limits of the process's runtime its document may state and no code of this library reads, as
/// [`NO_READER_POLICIES`].
#[cfg(feature = "config-document")]
const NO_READER_RUNTIME_LIMITS: &[&str] = &[
    // Each read as the build states it.
    "MAX_LOCATOR_LEN",
    "MAX_STATIC_CONNECT",
    #[cfg(not(feature = "resource-snapshot"))]
    "SNAPSHOT_PERIOD_MS",
    #[cfg(not(feature = "resource-snapshot"))]
    "SNAPSHOT_HISTOGRAM_BUCKETS",
    #[cfg(not(feature = "supervision"))]
    "SUPERVISION_CHECKPOINTS",
    #[cfg(not(feature = "e2e-supervision"))]
    "E2E_SUPERVISED_STREAMS",
    #[cfg(not(feature = "serialize-quota"))]
    "SERIALIZE_QUOTA_BYTES",
    #[cfg(not(feature = "event-ring"))]
    "EVENT_RING_SLOTS",
    #[cfg(not(feature = "clock-source"))]
    "CLOCK_SOURCES",
    #[cfg(not(feature = "message-catalog"))]
    "MESSAGE_CATALOG_ENTRIES",
    #[cfg(not(feature = "message-catalog"))]
    "CATALOG_REPLAY_DEPTH_MAX",
];

/// A config as its open read it, for the judgement of its keys.
struct Read<'r, 'cfg> {
    cfg: &'r ConfigState,
    open: &'r OpenConfig<'cfg>,
    /// What a build with a TLS link judges its keys by.
    #[cfg(any(
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic"
    ))]
    endpoints: &'r ReadEndpoints<'cfg>,
    /// Whether the open scouts for its node.
    scouts: bool,
}

impl<'r, 'cfg> Read<'r, 'cfg> {
    /// Whether the session reads the value held under `key`, one the open took.
    fn reads(&self, key: u8) -> bool {
        match key {
            Z_CONFIG_MODE_KEY
            | Z_CONFIG_CONNECT_KEY
            | Z_CONFIG_LISTEN_KEY
            | Z_CONFIG_SESSION_ZID_KEY
            | ADD_TIMESTAMP_KEY => true,
            // An open that states one of the two is refused, and an empty one states none.
            crate::protections::USER_KEY | crate::protections::PASSWORD_KEY => true,
            // A session that names a link scouts for none, which is what `false` asks.
            MULTICAST_SCOUTING_KEY => {
                names_no_link(self.cfg, self.open) || self.cfg.get(key) == Some("false")
            }
            MULTICAST_LOCATOR_KEY | SCOUTING_TIMEOUT_KEY | SCOUTING_WHAT_KEY => self.scouts,
            crate::config::Z_CONFIG_CONNECT_TIMEOUT_KEY
            | crate::config::Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY => {
                self.scouts || self.open.dials() != 0
            }
            crate::config::Z_CONFIG_LISTEN_TIMEOUT_KEY
            | crate::config::Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY => self.open.listen.is_some(),
            #[cfg(any(
                feature = "tls-mbedtls",
                feature = "transport-link-tls",
                feature = "transport-link-quic"
            ))]
            crate::config::Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY
                ..=crate::config::Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY => {
                crate::tls_config::reads_session_key(self.cfg, self.open, self.endpoints, key)
            }
            #[cfg(feature = "config-limits")]
            crate::config_limits::ZEXT_CONFIG_LIMITS_KEY => true,
            _ => false,
        }
    }

    /// The keys that hold a value the session does not read, once a value.
    fn unread_keys<'s>(&'s self) -> impl Iterator<Item = u8> + Clone + use<'s, 'r, 'cfg> {
        self.cfg.entries.keys().filter(|key| !self.reads(*key))
    }

    /// Whether the config states a mode its listen locator overrides, a session that listens being
    /// a peer whatever its mode says (`crate::session::open_config`).
    fn is_peer_for_its_listener(&self) -> bool {
        let mode = self.cfg.get(Z_CONFIG_MODE_KEY);
        self.open.listen.is_some() && mode.is_some_and(|mode| mode != "peer")
    }
}

/// Tell the log what `cfg`, read by its open as `reading`, states and the session does not read.
// Out of line: what it judges by is let go before the open reads on.
#[inline(never)]
pub(crate) fn tell(cfg: &ConfigState, reading: &OpenReading<'_, '_>) {
    #[cfg(feature = "config-document")]
    crate::protections::unread(cfg, reading.open)
        .tell("z_open: the config's document states what this session does not read: ");
    let read = Read {
        cfg,
        open: reading.open,
        #[cfg(any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "transport-link-quic"
        ))]
        endpoints: reading.endpoints,
        scouts: reading.scouts,
    };
    let keys = read.unread_keys();
    tell_names(
        "z_open: the config holds keys this session does not read: ",
        keys.clone().count(),
        &|nth, out| {
            keys.clone()
                .nth(nth)
                .map_or(Ok(()), |key| write!(out, "{key:#04X}"))
        },
    );
    if read.is_peer_for_its_listener() {
        wz_session_core::diag_warn!(
            "z_open: the config listens, so the session is a peer, whatever Z_CONFIG_MODE_KEY says"
        );
    }
    #[cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]
    crate::tls_config::tell_unread_endpoint_keys(cfg, reading.open, reading.endpoints);
    #[cfg(feature = "config-policy")]
    tell_each(
        "z_open: the config states policies this build has not: ",
        cfg.policies.stated_policies(),
        NO_READER_POLICIES,
    );
    #[cfg(feature = "config-document")]
    tell_each(
        "z_open: the config's document states limits this build has not: ",
        cfg.policies.stated_limits(),
        NO_READER_LIMITS,
    );
    #[cfg(feature = "config-limits")]
    tell_each(
        "z_open: ZEXT_CONFIG_LIMITS_KEY states limits this build has not: ",
        // The key's text was judged as it was inserted, so each item is a name and its count.
        split_byte(
            cfg.get(crate::config_limits::ZEXT_CONFIG_LIMITS_KEY)
                .unwrap_or_default(),
            b',',
        )
        .filter_map(|item| split_once_byte(item, b'=').map(|(name, _)| name.trim_ascii())),
        NO_READER_LIMITS,
    );
}

/// Tell the log the limits `stated` of the process's runtime that no code of this library reads.
#[cfg(feature = "config-document")]
pub(crate) fn tell_runtime_limits(stated: &[wz_session_core::policy_document::LimitStatement<'_>]) {
    tell_each(
        "the runtime's document states limits this build has not: ",
        stated.iter().map(|statement| statement.limit),
        NO_READER_RUNTIME_LIMITS,
    );
}

/// Tell the log those of `stated` that `unread` names: they are what `before` says.
#[cfg(any(feature = "config-policy", feature = "config-limits"))]
fn tell_each<'n>(
    before: &str,
    stated: impl Iterator<Item = &'n str> + Clone,
    unread: &'static [&'static str],
) {
    let names = stated.filter(|name| unread.contains(name));
    tell_names(before, names.clone().count(), &|nth, out| {
        out.write_str(names.clone().nth(nth).unwrap_or_default())
    });
}

/// Tell the log that `door` was handed the attributes of a thread, which it does not read: the
/// library starts its threads as `zext_session_task_set_attributes` states.
#[cfg(feature = "multi-thread")]
#[cold]
pub(crate) fn tell_task_attributes(door: &str) {
    wz_session_core::diag_warn!("{door}: the task attributes it is handed are not read");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_OK;
    use alloc::vec::Vec;

    fn config(keys: &[(u8, &str)]) -> ConfigState {
        let mut cfg = ConfigState::default();
        for (key, value) in keys {
            assert_eq!(cfg.insert(*key, value), Z_OK, "{key:#x}={value}");
        }
        cfg
    }

    /// The keys of `cfg` its session does not read, and whether its listener overrides its mode.
    fn told(cfg: &ConfigState) -> (Vec<u8>, bool) {
        let open = crate::session::open_config(cfg).expect("a mode pico reads");
        let mut endpoints = ReadEndpoints::unread();
        endpoints.fill(&open, None, false);
        let read = Read {
            cfg,
            open: &open,
            #[cfg(any(
                feature = "tls-mbedtls",
                feature = "transport-link-tls",
                feature = "transport-link-quic"
            ))]
            endpoints: &endpoints,
            scouts: names_no_link(cfg, &open) && cfg.get(MULTICAST_SCOUTING_KEY) != Some("false"),
        };
        let mut keys: Vec<u8> = read.unread_keys().collect();
        keys.sort_unstable();
        (keys, read.is_peer_for_its_listener())
    }

    const TCP: &str = "tcp/127.0.0.1:7447";
    const DIAL: (u8, &str) = (Z_CONFIG_CONNECT_KEY, TCP);

    /// Every number a config may hold, stated beside a `tcp/` dial, is read by the session or is one
    /// of the unread: those of an open that scouts, of a listener, of TLS, and every number nobody
    /// names. Turned red by a key taken for read that no reader of such a session reads, or by one
    /// told of that is read.
    #[test]
    fn each_key_a_dial_does_not_read_is_told() {
        for key in 0x40..=0x5F {
            let value = match key {
                Z_CONFIG_MODE_KEY => "client",
                Z_CONFIG_CONNECT_KEY => TCP,
                Z_CONFIG_LISTEN_KEY => continue,
                // Those an open refuses unless empty.
                0x43 | 0x44 => "",
                _ => "1",
            };
            let read = match key {
                0x40..=0x44 | 0x49 | 0x4A | 0x57 | 0x58 => true,
                _ => false,
            };
            let expected: &[u8] = if read { &[] } else { &[key] };
            assert_eq!(told(&config(&[DIAL, (key, value)])).0, expected, "{key:#x}");
        }
    }

    /// The keys of scouting are read where the open scouts, and stating it off is heard whatever the
    /// config names. Turned red by a scout's keys told of where it reads them, or by an asked
    /// silence told as unread.
    #[test]
    fn the_keys_of_scouting_are_read_by_an_open_that_scouts() {
        let scouting = [
            (MULTICAST_SCOUTING_KEY, "true"),
            (MULTICAST_LOCATOR_KEY, "udp/224.0.0.224:7446"),
            (SCOUTING_TIMEOUT_KEY, "1000"),
            (SCOUTING_WHAT_KEY, "3"),
        ];
        assert!(told(&config(&scouting)).0.is_empty(), "it scouts");
        let mut named = Vec::from(scouting);
        named.push(DIAL);
        assert_eq!(told(&config(&named)).0, [0x45, 0x46, 0x47, 0x48]);
        let off = (MULTICAST_SCOUTING_KEY, "false");
        assert!(told(&config(&[DIAL, off])).0.is_empty(), "as asked");
        assert_eq!(told(&config(&[off, scouting[2]])).0, [0x47]);
    }

    /// A listener overrides a mode that is not a peer's, whichever it is, and none stated is none
    /// overridden. Turned red by a client turned peer in silence.
    #[cfg(feature = "peer")]
    #[test]
    fn a_mode_its_listener_overrides_is_told() {
        let listen = (Z_CONFIG_LISTEN_KEY, TCP);
        for (mode, overridden) in [("client", true), ("peer", false)] {
            let cfg = config(&[listen, (Z_CONFIG_MODE_KEY, mode)]);
            assert_eq!(told(&cfg).1, overridden, "{mode}");
            let dials = config(&[DIAL, (Z_CONFIG_MODE_KEY, mode)]);
            assert!(!told(&dials).1, "{mode}: it listens on nothing");
        }
        assert!(!told(&config(&[listen])).1, "no mode is stated");
        assert_eq!(
            told(&config(&[
                listen,
                (0x57, "1"),
                (0x58, "true"),
                (0x59, "1"),
                (0x5A, "true")
            ]))
            .0,
            [0x57, 0x58],
            "a listener reads its own two"
        );
    }

    /// Each limit and each policy of a table is one of the build's, so a name that moved is told of
    /// no more in silence. Turned red by a name written as the declaration does not.
    #[cfg(feature = "config-document")]
    #[test]
    fn each_name_no_code_reads_is_one_of_the_builds() {
        use wz_session_core::limits::{RUNTIME_LIMITS, SESSION_LIMITS};
        use wz_session_core::policy::POLICIES;
        // A build that leaves a policy's code out has no row of it.
        for id in NO_READER_POLICIES {
            let declared = POLICIES.iter().any(|entry| entry.id() == *id);
            let carried = *id != "tls-material-at-link" || cfg!(feature = "tls-material-at-link");
            assert!(declared || !carried, "{id}");
        }
        for id in NO_READER_LIMITS {
            assert!(SESSION_LIMITS.iter().any(|entry| entry.id() == *id), "{id}");
        }
        for id in NO_READER_RUNTIME_LIMITS {
            assert!(RUNTIME_LIMITS.iter().any(|entry| entry.id() == *id), "{id}");
        }
    }

    /// The TLS keys, the session's and an endpoint's.
    #[cfg(feature = "tls-mbedtls")]
    mod tls {
        use super::*;

        const TLS: &str = "tls/127.0.0.1:7447";
        /// Every TLS key of a session, none of whose files is read.
        const ALL: [(u8, &str); 12] = [
            (0x4B, "/r"),
            (0x4C, "Ug=="),
            (0x4D, "/lk"),
            (0x4E, "Ug=="),
            (0x4F, "/lc"),
            (0x50, "Ug=="),
            (0x51, "true"),
            (0x52, "/ck"),
            (0x53, "Ug=="),
            (0x54, "/cc"),
            (0x55, "Ug=="),
            (0x56, "true"),
        ];

        fn with(endpoint: (u8, &str), keys: &[(u8, &str)]) -> ConfigState {
            let mut all = Vec::from(keys);
            all.push(endpoint);
            config(&all)
        }

        /// A dial reads the roots, mutual TLS, the server's name and a client's pair under mutual
        /// TLS alone; a listener its own pair; a path beside its base64 form is read by none, but
        /// the roots', which are both read. Turned red by a certificate held for nothing in silence.
        #[test]
        fn a_key_of_the_other_end_and_a_path_beside_its_base64_are_told() {
            let dial = (Z_CONFIG_CONNECT_KEY, TLS);
            assert_eq!(
                told(&with(dial, &ALL)).0,
                [0x4D, 0x4E, 0x4F, 0x50, 0x52, 0x54]
            );
            let paths = [(0x52, "/ck"), (0x54, "/cc")];
            assert_eq!(told(&with(dial, &paths)).0, [0x52, 0x54], "no mutual TLS");
            let mutual = [paths[0], paths[1], (0x51, "true")];
            assert!(told(&with(dial, &mutual)).0.is_empty(), "under it");
            #[cfg(feature = "peer")]
            assert_eq!(
                told(&with((Z_CONFIG_LISTEN_KEY, TLS), &ALL)).0,
                [0x4D, 0x4F, 0x52, 0x53, 0x54, 0x55, 0x56]
            );
        }

        /// A key every endpoint states itself is read of none of the session's. Turned red by a key
        /// judged by the ends alone.
        #[test]
        fn a_key_the_endpoint_states_itself_is_not_read_of_the_session() {
            let own = "tls/127.0.0.1:7447#root_ca_certificate=/own";
            let keys = [(0x4B, "/r"), (0x51, "false")];
            assert_eq!(
                told(&with((Z_CONFIG_CONNECT_KEY, own), &keys)).0,
                [0x4B],
                "the other is merged"
            );
        }

        /// `enable_mtls` beside an endpoint of a pre-shared key asks for a certificate no link of the
        /// session asks its peer for. Turned red by a key judged read of a link made without it.
        #[cfg(feature = "link-tls-psk")]
        #[test]
        fn mutual_tls_beside_a_pre_shared_key_is_told() {
            let psk = "tls/127.0.0.1:7447#psk=000102030405060708090a0b0c0d0e0f;psk_identity=n";
            assert_eq!(
                told(&with((Z_CONFIG_CONNECT_KEY, psk), &[(0x51, "true")])).0,
                [0x51]
            );
        }
    }
}
