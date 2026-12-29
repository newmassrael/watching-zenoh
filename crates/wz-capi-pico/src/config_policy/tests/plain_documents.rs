// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A document of no dictionary is known by the place of the config that read it
//! (`crate::config_policy::kept::in_place`).

use super::Config;
use crate::config::Z_CONFIG_SESSION_ZID_KEY;
use crate::config_policy::kept;
use crate::result::Z_OK;
use alloc::format;
use alloc::string::String;
use wz_host_test_support::{child_test, ran_alone};

/// The bytes of a value that reaches what a config of no value keeps, in whichever page: the end of
/// the second page past its place at the furthest.
const PAST_ANY: usize = 8192;

/// A document of no dictionary that states a limit, a transport and an address, `of` in a member's
/// place of its text so that no other test's is the same.
fn plain(of: &str) -> String {
    format!(
        "{{ zext: {{ limits: {{ MAX_SUBSCRIPTIONS: 1 }}, transport: \"system\", \
         \"owned-address\": \"192.0.2.7\" }} /* {of} */ }}"
    )
}

/// Runs `then` on a config that holds no document and lies where one that was handed `text` lay.
/// The process keeps one place and hands out the slot given back last, so a test asks for the next
/// config alone in its process ([`ran_alone`]).
fn after(text: &str, then: impl FnOnce(&mut Config)) {
    let mut read = Config::new();
    assert_eq!(read.document(text), Z_OK);
    drop(read);
    then(&mut Config::new());
}

/// The next config of the place states what the reading did. Turned red by a statement left out of
/// what is kept, or by a place the process does not name.
#[test]
fn the_next_config_of_the_place_knows_the_document() {
    if ran_alone(child_test(
        "config_policy::tests::plain_documents::the_next_config_of_the_place_knows_the_document",
    )) {
        return;
    }
    let text = plain("known");
    let mut read = Config::new();
    assert_eq!(read.document(&format!("{text} ")), Z_OK);
    after(&text, |again| {
        assert!(kept::in_place(again.state_mut(), text.as_bytes()));
        let (again, read) = (&*again, &read);
        assert_eq!(again.resolved().policy, read.resolved().policy);
        assert_eq!(
            again.resolved().limits.session,
            read.resolved().limits.session
        );
        let (again, read) = (&again.state().policies, &read.state().policies);
        assert_eq!(again.document_owned_address(), Some([192, 0, 2, 7]));
        assert_eq!(again.document.said.transport, read.document.said.transport);
        assert!(!again.document.limits.is_empty());
    });
}

/// What a document states of the session's gossip.
#[cfg(feature = "gossip")]
mod gossip {
    use super::*;

    /// A document that states how its session gossips is known with that. Turned red by a value of its
    /// own a document states and is not kept with.
    #[test]
    fn a_document_is_known_with_how_its_session_gossips() {
        if ran_alone(child_test("config_policy::tests::plain_documents::gossip::a_document_is_known_with_how_its_session_gossips")) {
            return;
        }
        let text = "{ scouting: { gossip: { multihop: true } } /* kept with it */ }";
        after(text, |again| {
            assert!(kept::in_place(again.state_mut(), text.as_bytes()));
            let gossip = again.state().policies.document_gossip();
            assert_eq!(gossip.multihop, Some(true));
        });
    }
}

/// A text one letter apart is read, where the kept one is known. Turned red by a document known by
/// less than its whole text.
#[test]
fn a_text_one_letter_apart_is_not_known() {
    if ran_alone(child_test(
        "config_policy::tests::plain_documents::a_text_one_letter_apart_is_not_known",
    )) {
        return;
    }
    let text = plain("apart");
    let apart = plain("apary");
    after(&text, |again| {
        assert!(!kept::in_place(again.state_mut(), apart.as_bytes()));
        assert!(again.state().policies.holds_no_document());
        assert!(kept::in_place(again.state_mut(), text.as_bytes()));
    });
}

/// Values that reach what is kept end it, where fewer leave it. Turned red by an insert that writes
/// over a document the process still names.
#[test]
fn values_that_reach_the_document_end_it() {
    if ran_alone(child_test(
        "config_policy::tests::plain_documents::values_that_reach_the_document_end_it",
    )) {
        return;
    }
    // Two of unlike lengths: one that fills its page to the end leaves no value room before it.
    let texts = [plain("values"), plain(&"values ".repeat(12))];
    let insert = |config: &mut Config, bytes: usize| {
        let value = "7".repeat(bytes);
        let state = config.state_mut();
        assert_eq!(state.insert(Z_CONFIG_SESSION_ZID_KEY, &value), Z_OK);
    };
    // Whichever of the pools' slots a config lies in, one of the two leaves the value its room.
    let left = texts.iter().any(|text| {
        let mut read = Config::new();
        assert_eq!(read.document(text), Z_OK);
        insert(&mut read, 40);
        drop(read);
        kept::in_place(Config::new().state_mut(), text.as_bytes())
    });
    assert!(left);
    for text in texts.iter().cycle().take(64) {
        let mut read = Config::new();
        assert_eq!(read.document(text), Z_OK);
        insert(&mut read, PAST_ANY);
        assert!(!read.knows(text));
    }
}

/// A copy written over a place that keeps a document ends it where its values reach it. Turned red
/// by a copy that writes its values and leaves the place named.
#[test]
fn a_copy_over_the_place_ends_the_document() {
    if ran_alone(child_test(
        "config_policy::tests::plain_documents::a_copy_over_the_place_ends_the_document",
    )) {
        return;
    }
    let text = plain("copy");
    let mut wide = Config::new();
    let value = "7".repeat(PAST_ANY);
    let state = wide.state_mut();
    assert_eq!(state.insert(Z_CONFIG_SESSION_ZID_KEY, &value), Z_OK);
    for _ in 0..64 {
        let mut read = Config::new();
        assert_eq!(read.document(&text), Z_OK);
        drop(read);
        assert!(!wide.copied().knows(&text));
    }
}

/// A document past the room of what is kept, one of a config whose values leave it none, and one
/// that states a key of a config's is read each time. Turned red by any of them kept.
#[test]
fn a_document_that_is_not_kept_is_read_each_time() {
    if ran_alone(child_test(
        "config_policy::tests::plain_documents::a_document_that_is_not_kept_is_read_each_time",
    )) {
        return;
    }
    let long = plain(&"long ".repeat(400));
    let keys = r#"{ mode: "client", zext: { limits: { MAX_SUBSCRIPTIONS: 1 } } }"#;
    for text in [long.as_str(), keys] {
        let mut read = Config::new();
        assert_eq!(read.document(text), Z_OK);
        assert!(!read.knows(text), "{text}");
    }
    let text = plain("filled");
    let mut filled = Config::new();
    let value = "7".repeat(wz_session_core::caps::CONFIG_TEXT_BYTES - 64);
    let state = filled.state_mut();
    assert_eq!(state.insert(Z_CONFIG_SESSION_ZID_KEY, &value), Z_OK);
    assert_eq!(filled.document(&text), Z_OK);
    assert!(!filled.knows(&text));
}

/// A document that states a dictionary is kept with it and not with its config's place. Turned red
/// by one kept in both.
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_document_of_a_dictionary_is_not_kept_with_the_place() {
    if ran_alone(child_test("config_policy::tests::plain_documents::a_document_of_a_dictionary_is_not_kept_with_the_place")) {
        return;
    }
    let text = r#"{ zext: { "key-ids": { dictionary: [ { id: 3, key: "plain/dictionary" } ] } } }"#;
    let mut read = Config::new();
    assert_eq!(read.document(text), Z_OK);
    assert!(!read.knows(text));
}

impl Config {
    /// Whether `text` is kept with the config's place.
    fn knows(&mut self, text: &str) -> bool {
        // The document it holds is let go of first, as one known is stated of a config of none.
        let state = self.state_mut();
        state.policies.leave_document();
        kept::in_place(state, text.as_bytes())
    }

    /// A copy of the config in a place of its own.
    fn copied(&mut self) -> Config {
        let mut copy = super::z_owned_config_t::null_value();
        // SAFETY: a live config, and a live place for its copy.
        unsafe { crate::config::z_config_clone(&mut copy, self.loaned()) };
        Config(copy)
    }
}
