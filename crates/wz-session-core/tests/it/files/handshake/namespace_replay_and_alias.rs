// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session made in a namespace writes it before the keys of the declarations that leave beside the
//! egress every publish and query goes through: an alias's definition as it is declared, and a
//! declaration kept bare and told again to the next link.

use std::sync::Arc;

use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;
use wz_session_core::namespace::Namespace;
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_actions::MadeIn;
use wz_session_core::table_hasher::TableHasher;

use super::world::{
    fixture_session_init_params, LifecycleRecordingDriver, SessionLinkActions, SetClock,
};

/// An established session in the namespace `myns` over `driver`.
fn session_in_a_namespace(driver: &Arc<LifecycleRecordingDriver>) -> Arc<SessionLinkActions> {
    let namespace = Namespace::with_keys(
        OwnedNonWildKeyExpr::new("myns").expect("valid namespace"),
        TableHasher::from_seeds(1, 2),
    );
    let actions = SessionLinkActions::new_generic_made_in(
        driver.clone(),
        fixture_session_init_params(),
        SetClock::new(),
        MadeIn::new(Some(namespace)),
    )
    .expect("the heap has room");
    actions.enter_established();
    actions
}

/// Whether a message `driver` was handed holds `text`.
fn wrote(driver: &LifecycleRecordingDriver, text: &[u8]) -> bool {
    driver
        .snapshot()
        .sends
        .iter()
        .any(|(bytes, _)| bytes.windows(text.len()).any(|w| w == text))
}

/// An alias is defined at the peer under the key in the namespace: a put that names the alias alone
/// carries no key of its own, so one defined bare would publish outside the namespace. Turned red
/// by a definition that leaves with the bare key.
#[test]
fn an_alias_is_defined_under_the_sessions_namespace() {
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let actions = session_in_a_namespace(&driver);
    actions
        .send_declare_keyexpr(5, "zenoh/alias")
        .expect("declare keyexpr alias");
    assert!(wrote(&driver, b"myns/zenoh/alias"));
}

/// A declaration is kept as the application stated it, and told to the next link under the
/// namespace: a peer in the namespace would drop one told bare. Turned red by a replay that writes
/// the key it kept.
#[test]
fn a_kept_declaration_is_told_again_under_the_sessions_namespace() {
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let actions = session_in_a_namespace(&driver);
    // The entry is kept with nothing written, so what is on the wire is the replay's.
    actions
        .declare_subscriber_recorded(10, 0, Some("zenoh/sub"), || Ok::<(), SendWireError>(()))
        .expect("recording the declaration succeeds");
    assert!(!wrote(&driver, b"zenoh/sub"), "CONTROL: nothing told yet");
    let replayed = actions.replay_declarations().expect("replay succeeds");
    assert_eq!(replayed, 1, "exactly the one cached declaration replays");
    assert!(wrote(&driver, b"myns/zenoh/sub"));
}
