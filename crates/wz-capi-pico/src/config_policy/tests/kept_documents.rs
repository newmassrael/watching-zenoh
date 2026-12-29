// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A document whose dictionary a config holds is known by its text and stated again unread
//! (`crate::config_policy::kept`).

use super::{decidable, Config};
use crate::config_policy::{kept, PolicyStatements};
use crate::result::Z_OK;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use wz_host_test_support::{child_test, ran_alone};
use wz_session_core::policy::PROFILES;
use wz_session_core::shared_key_ids::KeyIds;

/// The policies a document may state at two values, each with both.
fn movable() -> Vec<(&'static str, &'static str, &'static str)> {
    decidable()
        .filter_map(|entry| {
            let mut allowed = entry.domain().iter();
            Some((entry.id(), allowed.next()?, allowed.next()?))
        })
        .collect()
}

/// A document of the dictionary `name` keys, and of `beside`, the members next to it.
fn stating(name: &str, beside: &str) -> String {
    format!(
        "{{ zext: {{ \"key-ids\": {{ dictionary: [ {{ id: 9, key: \"{name}/one\" }}, \
         {{ id: 4, key: \"{name}/two\" }} ] }}{beside} }} }}"
    )
}

/// A document that states a profile, two policies, a limit, a transport and an address beside the
/// dictionary `name` keys.
fn whole(name: &str) -> String {
    let movable = movable();
    let [(one, _, first), (two, _, second), ..] = movable.as_slice() else {
        panic!("CONTROL: the build lets a document state two policies");
    };
    let profile = PROFILES
        .iter()
        .find(|profile| profile.composes())
        .map(|profile| format!(", profile: \"{}\"", profile.id()))
        .unwrap_or_default();
    stating(
        name,
        &format!(
            "{profile}, policies: {{ \"{one}\": \"{first}\", \"{two}\": \"{second}\" }}, \
             limits: {{ MAX_SUBSCRIPTIONS: 1 }}, transport: \"system\", \
             \"owned-address\": \"192.0.2.7\""
        ),
    )
}

/// The dictionary `config` holds of its document.
fn ids_of(config: &Config) -> KeyIds {
    let held = config.state().policies.document_key_ids();
    held.ok()
        .and_then(|held| held.ids)
        .expect("the document states a dictionary")
}

/// A config that read `text` and whose dictionary is kept with it, and what `before`, stated of a
/// config by its doors, and what is kept state together. The process keeps one dictionary with its
/// document, so a test asks for it alone in its process ([`ran_alone`]).
fn known_again(text: &str, before: impl Fn(&mut Config)) -> (Config, Config) {
    known_again_as(text, text, before)
}

/// [`known_again`] of a config handed `other`, the document `text` written another way.
fn known_again_as(text: &str, other: &str, before: impl Fn(&mut Config)) -> (Config, Config) {
    let mut read = Config::new();
    assert_eq!(read.document(text), Z_OK);
    let mut again = Config::new();
    before(&mut again);
    assert!(
        kept::again(&mut again.state_mut().policies, other.as_bytes()).is_ok(),
        "a document read is not known again: {text}"
    );
    (read, again)
}

/// Whether `text` is known while `config`, which was handed it, stands. Asked alone in the
/// process, so an answer of none is the reader's own.
fn known_after(text: &str, config: impl Fn(&mut Config)) -> bool {
    let mut read = Config::new();
    config(&mut read);
    assert_eq!(read.document(text), Z_OK, "{text}");
    kept::again(&mut PolicyStatements::none(), text.as_bytes()).is_ok()
}

/// The config a kept document is stated of again opens under what one that read it does, holds the
/// same dictionary, and hands on the rest it states. Turned red by a statement `KeptDocument`
/// leaves out or `state` writes elsewhere.
#[test]
fn a_document_known_again_states_what_its_reading_did() {
    if ran_alone(child_test(
        "config_policy::tests::kept_documents::a_document_known_again_states_what_its_reading_did",
    )) {
        return;
    }
    let text = whole("kept/whole");
    let (read, again) = known_again(&text, |_| {});
    assert!(ids_of(&again).is(&ids_of(&read)));
    assert_eq!(again.resolved().policy, read.resolved().policy);
    assert_eq!(
        again.resolved().limits.session,
        read.resolved().limits.session
    );
    let (again, read) = (&again.state().policies, &read.state().policies);
    assert_eq!(again.document_owned_address(), Some([192, 0, 2, 7]));
    assert_eq!(again.document.said.transport, read.document.said.transport);
    assert!(again.document.said.transport.is_some());
    assert!(again.stated.document_states());
    assert!(!again.document.limits.is_empty());
}

/// What the doors of a config stated before its document stands over a document known again as it
/// stands over one read. Turned red by a kept policy, or the kept profile, stated over a door's.
#[test]
fn a_document_known_again_leaves_what_the_doors_state() {
    if ran_alone(child_test(
        "config_policy::tests::kept_documents::a_document_known_again_leaves_what_the_doors_state",
    )) {
        return;
    }
    let text = whole("kept/doors");
    let movable = movable();
    let [(policy, value, _), ..] = movable.as_slice() else {
        panic!("CONTROL: the build lets a config state a policy");
    };
    let profile = PROFILES.iter().rfind(|profile| profile.composes());
    let doors = |config: &mut Config| {
        assert_eq!(config.policy(policy, value), Z_OK);
        if let Some(profile) = profile {
            assert_eq!(config.profile(profile.id()), Z_OK);
        }
    };
    let (_held, again) = known_again(&text, doors);
    let mut read = Config::new();
    doors(&mut read);
    // One letter more, so it is read and not known.
    assert_eq!(read.document(&format!("{text} ")), Z_OK);
    assert_eq!(again.resolved().policy, read.resolved().policy);
    assert_eq!(
        again.resolved().limits.session,
        read.resolved().limits.session
    );
    assert_eq!(again.state().policies.stated.of_doors().len(), 1);
}

/// A document one letter apart from the kept one is no document known: it is read, and states its
/// own. Turned red by a document known by less than its whole text.
#[test]
fn a_document_one_letter_apart_is_read() {
    if ran_alone(child_test(
        "config_policy::tests::kept_documents::a_document_one_letter_apart_is_read",
    )) {
        return;
    }
    let text = stating("kept/apart", ", limits: { MAX_SUBSCRIPTIONS: 1 }");
    let apart = text.replace("MAX_SUBSCRIPTIONS: 1", "MAX_SUBSCRIPTIONS: 2");
    assert_eq!(apart.len(), text.len());
    let (held, _again) = known_again(&text, |_| {});
    let mut none = PolicyStatements::none();
    for other in [apart.as_str(), &text[..text.len() - 1], &format!("{text} ")] {
        assert!(kept::again(&mut none, other.as_bytes()).is_err(), "{other}");
    }
    assert!(none.holds_no_document());
    let mut read = Config::new();
    assert_eq!(read.document(&apart), Z_OK);
    assert_ne!(
        read.resolved().limits.session,
        held.resolved().limits.session
    );
}

/// A document kept by a config whose doors state another policy, or name a profile, states none of
/// that of the next config. Turned red by a snapshot kept as the doors left it.
#[test]
fn a_document_is_kept_without_what_the_doors_of_its_config_state() {
    if ran_alone(child_test("config_policy::tests::kept_documents::a_document_is_kept_without_what_the_doors_of_its_config_state")) {
        return;
    }
    let movable = movable();
    let [(stated, value, _), (door, other, own), ..] = movable.as_slice() else {
        panic!("CONTROL: the build lets a config state two policies");
    };
    let text = stating(
        "kept/alone",
        &format!(", policies: {{ \"{stated}\": \"{value}\" }}"),
    );
    // One letter more, so it is read and not known. Let go before the next is read: the process has
    // one place, and a dictionary beside it is kept with no document.
    let read = {
        let mut read = Config::new();
        assert_eq!(read.document(&format!("{text} ")), Z_OK);
        read.resolved().policy
    };
    for told in [own, other] {
        let mut first = Config::new();
        assert_eq!(first.policy(door, told), Z_OK);
        if let Some(profile) = PROFILES.iter().find(|profile| profile.composes()) {
            assert_eq!(first.profile(profile.id()), Z_OK);
        }
        assert_eq!(first.document(&text), Z_OK);
        let mut again = Config::new();
        assert!(
            kept::again(&mut again.state_mut().policies, text.as_bytes()).is_ok(),
            "kept beside {told}"
        );
        assert_eq!(again.resolved().policy, read);
        assert_eq!(again.state().policies.stated.of_doors().len(), 0);
    }
}

/// A document written after a byte order mark is known with the mark and without it, and one of two
/// marks, which no editor writes, is read each time. Turned red by a mark compared as text, or by more than
/// one passed over.
#[test]
fn a_document_is_known_past_its_byte_order_mark() {
    if ran_alone(child_test(
        "config_policy::tests::kept_documents::a_document_is_known_past_its_byte_order_mark",
    )) {
        return;
    }
    let text = stating("kept/mark", "");
    let marked = format!("\u{feff}{text}");
    // Each lets go before the next reads: the process has one place, and a config that held it while
    // another test's dictionary was the one last named would leave the next reading none to keep in.
    drop(known_again(&marked, |_| {}));
    let _held = known_again_as(&marked, &text, |_| {});
    let twice = format!("\u{feff}{marked}");
    assert!(kept::again(&mut PolicyStatements::none(), twice.as_bytes()).is_err());
}

/// A document that states what is not kept is read each time, as is one a door of its config
/// states a policy over: what is kept would leave the one out and state the other's value. Turned
/// red by either kept.
#[test]
fn a_document_that_states_what_is_not_kept_is_read_each_time() {
    if ran_alone(child_test("config_policy::tests::kept_documents::a_document_that_states_what_is_not_kept_is_read_each_time")) {
        return;
    }
    let links = r#"{ zext: { "key-ids": { dictionary: [ { id: 3, key: "kept/links" } ],
        links: [ { locator: "tcp/192.0.2.7:7447", form: "declared" } ] } } }"#;
    assert!(!known_after(links, |_| {}));
    let keys = r#"{ mode: "client", zext: { "key-ids": {
        dictionary: [ { id: 3, key: "kept/keys" } ] } } }"#;
    assert!(!known_after(keys, |_| {}));
    assert!(!known_after(
        "{ zext: { limits: { MAX_SUBSCRIPTIONS: 1 } } }",
        |_| {}
    ));
    let movable = movable();
    let [(policy, value, other), ..] = movable.as_slice() else {
        panic!("CONTROL: the build lets a config state a policy");
    };
    let over = stating(
        "kept/over",
        &format!(", policies: {{ \"{policy}\": \"{other}\" }}"),
    );
    assert!(!known_after(&over, |config| {
        assert_eq!(config.policy(policy, value), Z_OK);
    }));
}

/// A document whose dictionary is past what the config's own profile and limits admit is refused
/// where it is known as where it is read, and the config is left without it. Turned red by a
/// document known again and not judged.
#[test]
fn a_document_known_again_is_refused_as_its_reading_is() {
    if ran_alone(child_test(
        "config_policy::tests::kept_documents::a_document_known_again_is_refused_as_its_reading_is",
    )) {
        return;
    }
    let text = stating("kept/judged", ", limits: { MAX_SHARED_KEY_IDS: 2 }");
    let mut read = Config::new();
    if read.document(&text) != Z_OK {
        // A build that keeps the build's own bound takes no other.
        return;
    }
    // The place it may hold is the one the next reading reads into.
    drop(read);
    let narrow = text.replace("MAX_SHARED_KEY_IDS: 2", "MAX_SHARED_KEY_IDS: 1");
    let (_held, _again) = known_again(&text, |_| {});
    let mut refused = Config::new();
    assert_eq!(
        refused.document(&narrow),
        crate::result::Z_ERR_CONFIG_INVALID_VALUE
    );
    assert!(refused.state().policies.holds_no_document());
    let mut held = PolicyStatements::none();
    assert!(kept::again(&mut held, narrow.as_bytes()).is_err());
}
