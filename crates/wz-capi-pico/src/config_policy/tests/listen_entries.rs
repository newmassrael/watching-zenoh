// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The listen list of a build with `listen-set`: every unicast locator of `listen/endpoints` is
//! an address of the listen key, each followed by the binds of the `zext/listen-entries` object
//! that names it, and each address keeps the share of its entry. Every test reads what the build's
//! `MAX_LISTENS` admits, so a document of more addresses than it is refused in every build.

use super::Config;
use crate::config::Z_CONFIG_LISTEN_KEY;
use crate::result::{ZResult, Z_ERR_CONFIG_INVALID_VALUE, Z_OK};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use wz_session_core::caps;
use wz_session_core::listen_shares::ListenShare;

/// The listen addresses `config` holds, in the order the session binds them.
fn listens(config: &Config) -> Vec<String> {
    config
        .state()
        .values(Z_CONFIG_LISTEN_KEY)
        .iter()
        .map(String::from)
        .collect()
}

/// The share of each of the first `rows` addresses `config` holds.
fn shares(config: &Config, rows: usize) -> Vec<ListenShare> {
    (0..rows)
        .map(|row| config.state().listen_shares.share(row))
        .collect()
}

/// The most handshakes an entry may state, the build's `MAX_ACCEPT_PENDING`.
fn most() -> u16 {
    u16::try_from(caps::MAX_ACCEPT_PENDING).expect("a bound of handshakes a share holds")
}

fn share(entry: u8, accept_pending: u16) -> ListenShare {
    ListenShare {
        entry,
        accept_pending,
    }
}

/// What the door answers a document of `addresses` listen addresses that are otherwise taken.
fn admitted(addresses: usize) -> ZResult {
    if addresses <= caps::MAX_LISTENS {
        Z_OK
    } else {
        Z_ERR_CONFIG_INVALID_VALUE
    }
}

/// The listen list writes its unicast locators in its order, each followed by the binds of its
/// entry, and each address keeps its entry's share: an entry that states a budget shares it over
/// its addresses, one that states none takes from the session's; `zp_config_get` answers the
/// first. zenoh's form alone, two locators and no entry, writes both, each its own entry taking
/// from the session's. Turned red by a bind written apart from its entry (`listen_set`), a share
/// read off another row (`Written::listen_shares`), or the addresses kept out of their order.
#[test]
fn each_unicast_locator_is_written_then_its_entrys_binds() {
    let text = format!(
        r#"{{ mode: "peer",
        listen: {{ endpoints: ["tcp/192.0.2.1:7447", "udp/192.0.2.1:7447"] }},
        zext: {{ "listen-entries": [
            {{ endpoint: "udp/192.0.2.1:7447", binds: ["udp/192.0.2.2:7447"],
              "accept-pending": {} }},
        ] }} }}"#,
        most()
    );
    let mut config = Config::new();
    assert_eq!(config.document(&text), admitted(3));
    if admitted(3) == Z_OK {
        assert_eq!(
            listens(&config),
            [
                "tcp/192.0.2.1:7447",
                "udp/192.0.2.1:7447",
                "udp/192.0.2.2:7447"
            ]
        );
        assert_eq!(
            shares(&config, 4),
            [
                ListenShare::default(),
                share(1, most()),
                share(1, most()),
                ListenShare::default()
            ]
        );
        assert_eq!(
            config.state().get(Z_CONFIG_LISTEN_KEY),
            Some("tcp/192.0.2.1:7447"),
            "the key's one value is its first address"
        );
        let held = (listens(&config), shares(&config, 4));
        assert_eq!(config.document("{ zext: { version: 1 } }"), Z_OK);
        assert_eq!(
            (listens(&config), shares(&config, 4)),
            held,
            "an entry goes with the list, not with the member of the document"
        );
    }
    let zenohs = r#"{ listen: { endpoints: ["tcp/192.0.2.1:7447", "tcp/192.0.2.1:7448"] } }"#;
    let mut config = Config::new();
    assert_eq!(config.document(zenohs), admitted(2));
    if admitted(2) == Z_OK {
        assert_eq!(
            listens(&config),
            ["tcp/192.0.2.1:7447", "tcp/192.0.2.1:7448"]
        );
        assert!(
            !config.state().listen_shares.states_any(),
            "no entry states a budget"
        );
    }
}

/// `MAX_LISTENS` bounds the addresses, the locators of the list and every bind together: as
/// many are taken, one more is refused and the config keeps what it held. Turned red by a bound
/// that counts the locators alone, or a refusal that writes some of them.
#[test]
fn addresses_past_max_listens_are_refused_and_the_config_kept() {
    let locators = |count: usize, host: &str| {
        (0..count)
            .map(|at| format!("\"tcp/{host}:{}\"", 7000 + at))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let list = |count: usize| {
        format!(
            "{{ listen: {{ endpoints: [{}] }} }}",
            locators(count, "192.0.2.1")
        )
    };
    let mut config = Config::new();
    assert_eq!(config.document(&list(caps::MAX_LISTENS)), Z_OK);
    let held = listens(&config);
    assert_eq!(held.len(), caps::MAX_LISTENS);
    assert_eq!(
        config.document(&list(caps::MAX_LISTENS + 1)),
        Z_ERR_CONFIG_INVALID_VALUE
    );
    assert_eq!(listens(&config), held);
    let with_binds = |binds: usize| {
        format!(
            r#"{{ listen: {{ endpoints: ["tcp/192.0.2.9:7447"] }},
                zext: {{ "listen-entries": [ {{ endpoint: "tcp/192.0.2.9:7447",
                                                binds: [{}] }} ] }} }}"#,
            locators(binds, "192.0.2.2")
        )
    };
    assert_eq!(
        config.document(&with_binds(caps::MAX_LISTENS)),
        Z_ERR_CONFIG_INVALID_VALUE,
        "the endpoint and its binds count together"
    );
    assert_eq!(listens(&config), held);
    assert_eq!(
        config.document(&with_binds(caps::MAX_LISTENS - 1)),
        Z_OK,
        "the CONTROL: as many as the bound"
    );
    assert_eq!(listens(&config).len(), caps::MAX_LISTENS);
}

/// `zp_config_insert` of the listen key keeps the one value it inserts, in place of every
/// address a document wrote, and drops their entries' shares, as zenoh-pico's insert replaces
/// the key's value. Turned red by an insert that replaces one address of several
/// (`ConfigState::insert`) or keeps the shares.
#[test]
fn inserting_the_listen_key_replaces_every_address_and_its_share() {
    let text = format!(
        r#"{{ listen: {{ endpoints: ["tcp/192.0.2.1:7447"] }},
        zext: {{ "listen-entries": [ {{ endpoint: "tcp/192.0.2.1:7447", "accept-pending": {},
                                      binds: ["tcp/192.0.2.2:7447"] }} ] }} }}"#,
        most()
    );
    let mut config = Config::new();
    assert_eq!(config.document(&text), admitted(2));
    if admitted(2) == Z_OK {
        assert_eq!(shares(&config, 2), [share(0, most()), share(0, most())]);
    }
    assert_eq!(
        config.insert(Z_CONFIG_LISTEN_KEY, "tcp/192.0.2.9:7447"),
        Z_OK
    );
    assert_eq!(listens(&config), ["tcp/192.0.2.9:7447"]);
    assert!(!config.state().listen_shares.states_any());
}

/// Each listen list or entry the door does not take is refused with
/// `Z_ERR_CONFIG_INVALID_VALUE`, the value it answers every listen list it refuses, and the
/// config keeps its addresses and their shares: a bind of another scheme or that is a group, an
/// address twice, an entry that names no unicast locator of the list or one another names, an
/// entry with no listen list, a budget out of its range, and an object of another shape. A
/// runtime's document states no entry, which is a session's. The CONTROL is the document they
/// are refused beside. Turned red by a check of `listen_set` or `read_entries` left out.
#[test]
fn entries_the_door_does_not_take_are_refused_and_the_config_kept() {
    let control = format!(
        r#"{{ listen: {{ endpoints: ["tcp/192.0.2.1:7447"] }},
        zext: {{ "listen-entries": [ {{ endpoint: "tcp/192.0.2.1:7447", "accept-pending": {} }} ] }} }}"#,
        most()
    );
    let mut config = Config::new();
    assert_eq!(config.document(&control), Z_OK, "the CONTROL");
    assert_eq!(listens(&config), ["tcp/192.0.2.1:7447"]);
    assert_eq!(shares(&config, 1), [share(0, most())]);
    let entry = |list: &str, entries: &str| {
        format!(
            r#"{{ listen: {{ endpoints: [{list}] }}, zext: {{ "listen-entries": [{entries}] }} }}"#
        )
    };
    let tcp = r#""tcp/192.0.2.1:7447""#;
    let udp = r#""udp/192.0.2.1:7447""#;
    let past = caps::MAX_ACCEPT_PENDING + 1;
    for refused in [
        entry(
            tcp,
            r#"{ endpoint: "tcp/192.0.2.1:7447", binds: ["udp/192.0.2.2:7447"] }"#,
        ),
        entry(
            udp,
            r#"{ endpoint: "udp/192.0.2.1:7447", binds: ["udp/239.10.0.1:7450#iface=lo"] }"#,
        ),
        entry(
            tcp,
            r#"{ endpoint: "tcp/192.0.2.1:7447", binds: ["tcp/192.0.2.1:7447"] }"#,
        ),
        entry(
            r#""tcp/192.0.2.1:7447", "tcp/192.0.2.1:7447#so_rcvbuf=65536""#,
            "",
        ),
        entry(tcp, r#"{ endpoint: "tcp/192.0.2.9:7447" }"#),
        entry(
            tcp,
            r#"{ endpoint: "tcp/192.0.2.1:7447" }, { endpoint: "tcp/192.0.2.1:7447" }"#,
        ),
        entry(
            r#""udp/239.10.0.1:7450#iface=lo""#,
            r#"{ endpoint: "udp/239.10.0.1:7450#iface=lo" }"#,
        ),
        String::from(r#"{ zext: { "listen-entries": [ { endpoint: "tcp/192.0.2.1:7447" } ] } }"#),
        entry(
            tcp,
            r#"{ endpoint: "tcp/192.0.2.1:7447", "accept-pending": 0 }"#,
        ),
        entry(
            tcp,
            &format!(r#"{{ endpoint: "tcp/192.0.2.1:7447", "accept-pending": {past} }}"#),
        ),
        entry(
            tcp,
            r#"{ endpoint: "tcp/192.0.2.1:7447", "accept-pending": -1 }"#,
        ),
        entry(
            tcp,
            r#"{ endpoint: "tcp/192.0.2.1:7447", "accept-pending": "2" }"#,
        ),
        entry(tcp, r#"{ endpoint: "tcp/192.0.2.1:7447", colour: 1 }"#),
        entry(
            tcp,
            r#"{ endpoint: "tcp/192.0.2.1:7447", endpoint: "tcp/192.0.2.1:7447" }"#,
        ),
        entry(tcp, r#"{ binds: [] }"#),
        entry(tcp, r#"{ endpoint: 7447 }"#),
        entry(
            tcp,
            r#"{ endpoint: "tcp/192.0.2.1:7447", binds: "tcp/192.0.2.2:7447" }"#,
        ),
        entry(tcp, r#"{ endpoint: "tcp/192.0.2.1:7447", binds: [7447] }"#),
        String::from(r#"{ zext: { "listen-entries": {} } }"#),
        String::from(r#"{ zext: { "listen-entries": [], "listen-entries": [] } }"#),
    ] {
        assert_eq!(
            config.document(&refused),
            Z_ERR_CONFIG_INVALID_VALUE,
            "{refused}"
        );
        assert_eq!(listens(&config), ["tcp/192.0.2.1:7447"], "{refused}");
        assert_eq!(shares(&config, 1), [share(0, most())], "{refused}");
    }
    assert_eq!(
        super::super::runtime_limits_of(r#"{ zext: { "listen-entries": [] } }"#).err(),
        Some(Z_ERR_CONFIG_INVALID_VALUE),
        "a runtime's document states no entry of a session"
    );
    assert_eq!(
        config.document(&entry(tcp, "")),
        Z_OK,
        "a list of no entry states none"
    );
    assert!(!config.state().listen_shares.states_any());
}
