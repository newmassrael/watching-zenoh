// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a node takes of its faces by its `key-set` policy (`taken_keys`).

use super::policy_tests::{bring, client_of};
use super::test_session::TestRouter as RouterForwarder;
use super::*;
use wz_session_core::key_catalogue::KeyCatalogue;
use wz_session_core::policy::{KeySet, SessionPolicy};
use wz_session_core::wire_key::WireKey;

const TAKEN: &str = "lab/ks/in";
const OTHER: &str = "lab/ks/out";
/// A set of one key, [`TAKEN`], on which no entity is declared: a key's cells are one more than the
/// kinds an entity is of.
const SET: KeyCatalogue<'static> =
    match KeyCatalogue::try_new(TAKEN, &[TAKEN.len() as u32], &[0; 6], &[], &[]) {
        Ok(set) => set,
        Err(_) => panic!("the set is a table"),
    };
const HEARER: FaceId = FaceId(1);
const SENDER: FaceId = FaceId(2);

/// A router node under `key_set`, handed `set`.
fn node_taking(key_set: KeySet, set: Option<KeyCatalogue<'static>>) -> RouterForwarder {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_key_set(key_set)
        .expect("the build carries both values");
    let node = RouterForwarder::for_node(
        WhatAmI::Router,
        Zid::from_slice(&[0x05]),
        wz_node_time::node_clock::TimestampingEnabled::default(),
        &policy,
        &wz_session_core::limits::RuntimeLimits::BUILD,
    );
    match set {
        Some(set) => node.with_key_set(set),
        None => node,
    }
}

/// The nodes of these tests, each with whether it takes [`TAKEN`] and whether it takes [`OTHER`].
fn nodes() -> [(&'static str, RouterForwarder, bool, bool); 4] {
    [
        (
            "closed over the set",
            node_taking(KeySet::Closed, Some(SET)),
            true,
            false,
        ),
        (
            "closed over none",
            node_taking(KeySet::Closed, None),
            false,
            false,
        ),
        ("open", node_taking(KeySet::Open, None), true, true),
        (
            "open, its set asked of nothing",
            node_taking(KeySet::Open, Some(SET)),
            true,
            true,
        ),
    ]
}

/// A client's put is passed on to another where its key is one the node takes, and dropped and
/// counted where it is not. Turned red by a node that routes a sample whatever its set
/// (`OnTables::route_push`), one that keeps no set it is handed (`TakenKeys::hold`), or an open one
/// that judges by it.
#[test]
fn a_closed_node_passes_on_no_sample_outside_its_key_set() {
    for (which, node, takes, takes_other) in nodes() {
        let hearer = client_of(&node, HEARER, 0xA1);
        client_of(&node, SENDER, 0xC2);
        for (id, key) in [(1, TAKEN), (2, OTHER)] {
            let subscriber = LentDeclaration::Subscriber {
                id,
                mapping_id: 0,
                suffix: Some(key),
            };
            bring(&node, HEARER, subscriber);
        }
        for (key, taken) in [(TAKEN, takes), (OTHER, takes_other)] {
            hearer.reset();
            let before = node.dropped_outside_key_set();
            let put = wz_session_core::push_build::build_push_literal(key, b"v");
            let put = NetworkMessage::Push(Box::new(put.expect("a put")));
            route_frame_lent(&node, SENDER, &[put], true, Priority::DEFAULT);
            let dropped = node.dropped_outside_key_set() - before;
            let seen = (hearer.frame_count(), dropped);
            let expected = if taken { (1, 0) } else { (0, 1) };
            assert_eq!(seen, expected, "{which}: {key}");
        }
    }
}

/// A put on the own key of an advanced publisher on a key the node takes is passed on, and one of a
/// publisher on another key is dropped. Turned red by a node that looks the whole text up alone.
#[test]
fn a_closed_node_passes_on_what_a_publisher_of_its_keys_says_on_its_own() {
    for (which, node, takes, takes_other) in nodes() {
        let hearer = client_of(&node, HEARER, 0xA1);
        client_of(&node, SENDER, 0xC2);
        for (id, base, taken) in [(1, TAKEN, takes), (2, OTHER, takes_other)] {
            let key = format!("{base}/@adv/pub/2e/7/_");
            let subscriber = LentDeclaration::Subscriber {
                id,
                mapping_id: 0,
                suffix: Some(&key),
            };
            bring(&node, HEARER, subscriber);
            hearer.reset();
            let before = node.dropped_outside_key_set();
            let put = wz_session_core::push_build::build_push_literal(&key, b"v");
            let put = NetworkMessage::Push(Box::new(put.expect("a put")));
            route_frame_lent(&node, SENDER, &[put], true, Priority::DEFAULT);
            let dropped = node.dropped_outside_key_set() - before;
            let expected = if taken { (1, 0) } else { (0, 1) };
            assert_eq!((hearer.frame_count(), dropped), expected, "{which}: {key}");
        }
    }
}

/// What a face declares is held where its key meets a key the node takes, or one derived of it, of
/// each kind, and one that meets none is neither held nor counted as a message dropped. Turned red
/// by a node that holds every declaration (`TakenKeys::admits_declared`), or by one that looks the
/// whole text up alone.
#[test]
fn a_closed_node_holds_no_declaration_its_key_set_does_not_meet() {
    use wz_session_core::queryable_info::QueryableInfo;
    let derived = |key: &str| format!("{key}/@adv/pub/2e/7/_");
    for (which, node, takes, takes_other) in nodes() {
        client_of(&node, HEARER, 0xA1);
        let held = || {
            let tables = node.tables.read();
            #[cfg(feature = "routing-token-tables")]
            let tokens = tables.declarations_held(DeclKind::Token);
            #[cfg(not(feature = "routing-token-tables"))]
            let tokens = tables.declarations_held(DeclKind::Subscriber);
            [
                tables.declarations_held(DeclKind::Subscriber),
                tables.declarations_held(DeclKind::Queryable),
                tokens,
            ]
        };
        let mut stand = 0;
        for (id, (key, taken)) in (1..).zip([
            (TAKEN.to_owned(), takes),
            (derived(TAKEN), takes),
            ("lab/ks/i$*".to_owned(), takes),
            (OTHER.to_owned(), takes_other),
            (derived(OTHER), takes_other),
        ]) {
            let (mapping_id, suffix) = (0, Some(key.as_str()));
            let subscriber = LentDeclaration::Subscriber {
                id,
                mapping_id,
                suffix,
            };
            bring(&node, HEARER, subscriber);
            let queryable = LentDeclaration::Queryable {
                id,
                mapping_id,
                suffix,
                info: QueryableInfo::DEFAULT,
            };
            bring(&node, HEARER, queryable);
            #[cfg(feature = "routing-token-tables")]
            {
                let token = LentDeclaration::Token {
                    id,
                    mapping_id,
                    suffix,
                };
                bring(&node, HEARER, token);
            }
            stand += usize::from(taken);
            assert_eq!(held(), [stand; 3], "{which}: {key}");
        }
        assert_eq!(node.dropped_outside_key_set(), 0, "{which}");
    }
}

/// A reply is judged by its key as a sample is, and an error, which answers on none, is taken
/// whatever the key it names. Turned red by replies routed back unjudged, or errors judged
/// (`OnTables::forward_response`).
#[test]
fn a_closed_node_takes_no_reply_outside_its_key_set_and_every_error() {
    use wz_session_core::response_build::{build_response_err, build_response_reply};
    let named = |key| WireKey::literal(key).expect("a literal key");
    for (which, node, takes, takes_other) in nodes() {
        client_of(&node, HEARER, 0xA1);
        for (key, taken) in [(TAKEN, takes), (OTHER, takes_other)] {
            let reply = build_response_reply(7, named(key), b"r").expect("a reply");
            let error = build_response_err(7, named(key), b"e").expect("an error");
            for (response, dropped) in [(reply, usize::from(!taken)), (error, 0)] {
                let before = node.dropped_outside_key_set();
                let response = NetworkMessage::Response(Box::new(response));
                route_frame_lent(&node, HEARER, &[response], true, Priority::DEFAULT);
                let now = node.dropped_outside_key_set() - before;
                assert_eq!(now, dropped, "{which}: {key}");
            }
        }
    }
}
