// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node's group under a member that names keys by the dictionary of key ids
//! (`shared-key-ids`): kept apart from the rest of the node's group tests so that those run in
//! the form without the dictionary as well.

use std::sync::Arc;

use super::{
    hear, join, node_config, open_holding, open_on, put_until_heard, Program, Side, AT, SEED,
};
use crate::tests::group_stack::{member_config, Turns, GROUP};
use crate::tests::{client_config, config_zid};
use crate::CoopConfig;

/// A member under `shared` that holds the dictionary of key ids puts on a key the dictionary names
/// by an id, and a client hears it through a node that holds no dictionary: on a group a session
/// names a key whole or by its own declaration (`GroupDeclarations::names`), never by the
/// dictionary, so the node's group face keeps no key form and reads it. The CONTROL is the
/// dictionary, which names the key by its id, as the member's links would. Turned red by a group's
/// send that names a key by the dictionary (`GroupTx::publish`), which the node reads no id of.
#[test]
fn a_members_put_under_shared_reaches_a_client_through_a_node_without_the_dictionary() {
    use wz_session_core::policy::KeyWireForm;
    use wz_session_core::shared_key_ids::{KeyIds, KeyWire};

    const KEY: &str = "lab/rig/alpha";
    let ids = KeyIds::new([(40, "lab/rig"), (41, KEY)]).expect("a valid dictionary");
    assert_eq!(
        ids.shared_wire(KEY),
        KeyWire::Shared {
            id: 41,
            suffix: None
        },
        "CONTROL: a link under `shared` names the key by the dictionary's id"
    );
    let turns = Turns::new(SEED);
    let program = Arc::new(Program::default());
    let node = open_on(
        &turns,
        &program,
        Side::Node,
        node_config(vec![join(GROUP, 0)]),
    )
    .expect("a node that joins one group opens");
    let config = member_config(Side::Member.id(), GROUP);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_key_wire_form(KeyWireForm::Shared)
        .expect("a host build allows every value of the key-wire form");
    let member = open_holding(
        &turns,
        &program,
        Side::Member,
        config,
        policy,
        crate::OpenKeyIds::shared(ids),
    )
    .expect("a member under `shared` joins the group");
    let client = open_on(
        &turns,
        &program,
        Side::Client,
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(Side::Client.id()),
                ..asks
            })
            .dial(vec![AT.to_owned()]),
    )
    .expect("the client opens");
    turns.until("the link between the node and the client", || {
        node.faces_up() >= 1 && client.faces_up() >= 1
    });
    let at_client = hear(&client, "lab/rig/**");
    put_until_heard(
        &turns,
        &member,
        KEY,
        b"by-key-ids",
        &at_client,
        "the member's put under `shared`",
    );
}

/// The bytes of the heap a world keeps past its end, whose one session was opened with the ids
/// `ids` makes, joined a group and was stepped until it had beaconed.
fn kept_past_a_member(ids: impl FnOnce() -> crate::OpenKeyIds) -> i64 {
    crate::tests::redial_heap::held_after(|| {
        let turns = Turns::new(SEED);
        let program = Arc::new(Program::default());
        let config = member_config(Side::Member.id(), GROUP);
        let policy = crate::engine::resolve_policy(&config);
        let member = open_holding(&turns, &program, Side::Member, config, policy, ids())
            .expect("a member joins the group");
        turns.for_ms(100);
        drop(member);
    })
}

/// A session that joined a group, opened with the key ids every node shares, gives back every byte
/// of the heap it took as it goes, the dictionary's among them, and so does the next. The CONTROL
/// is the member that holds none, the first counted. Turned red by a group's face that keeps a hold
/// of the dictionary its going does not give back.
#[test]
fn a_member_gives_the_dictionary_back_as_it_goes() {
    use wz_session_core::shared_key_ids::KeyIds;

    let shared =
        || crate::OpenKeyIds::shared(KeyIds::new([(41, "lab/rig/alpha")]).expect("a dictionary"));
    // What the process and the thread keep from their first session on is no session's.
    let _ = kept_past_a_member(shared);
    let kept = [
        kept_past_a_member(crate::OpenKeyIds::none),
        kept_past_a_member(shared),
        kept_past_a_member(shared),
    ];
    assert_eq!(kept, [0; 3]);
}
