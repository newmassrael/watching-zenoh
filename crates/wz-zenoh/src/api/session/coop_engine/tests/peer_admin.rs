//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of the admin space a
// peer of the cooperative engine answers; upstream has no file of them, and none of them is
// upstream's.

//! The runtime admin space of a peer of the cooperative engine: what it answers to itself and to a
//! peer it is linked to, under which permissions, and what is written through it. The sessions meet
//! in the simulated world (`crate::api::sim_world`), each test under each seed of the run, so a
//! space that answers nothing is read as one, and not as one that has not answered yet.

use std::sync::Arc;

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::queries::answers;
use crate::api::sim_world::{Node, World};

/// A peer listening on the world's first locator whose document states the admin space `enabled`
/// under the permissions `read` and `write`, and a name in its metadata.
pub(super) fn admin_peer(world: &Arc<World>, enabled: bool, read: bool, write: bool) -> Node {
    world.opened(
        &format!(
            r#"{{ mode: "peer", listen: {{ endpoints: ["{}"] }}, metadata: {{ name: "before" }},
                  adminspace: {{ enabled: {enabled},
                                 permissions: {{ read: {read}, write: {write} }} }} }}"#,
            World::locator(0)
        ),
        "a peer opens with its admin space stated",
    )
}

/// A peer that dials the world's first locator, the world at rest.
fn dialling(world: &Arc<World>) -> Node {
    let peer = world.opened(
        &format!(
            r#"{{ mode: "peer", connect: {{ endpoints: ["{}"] }} }}"#,
            World::locator(0)
        ),
        "a peer dials it",
    );
    world.turns_to_rest();
    peer
}

/// The JSON `peer`'s configuration holds at `key`.
pub(super) fn held(peer: &Node, key: &str) -> Option<String> {
    peer.0.config.lock().get_json(key).ok()
}

/// A peer whose document enables the admin space answers its root to itself and to a peer linked to
/// it, once each, with its zid, the locator it listens on, its `metadata` and the peer as its
/// session, and answers nothing under another role; the peer whose document does not state the
/// space answers none of it. Turned red by a space this engine does not declare, one declared under
/// another role, or one declared where the document does not enable it.
#[test]
fn a_peer_answers_its_admin_space_under_its_own_role() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let admin = admin_peer(&world, true, true, false);
        let other = dialling(&world);
        let (zid, other_zid) = (admin.zid().to_string(), other.zid().to_string());
        let at = World::locator(0);
        for asker in [&admin, &other] {
            let roots = answers(&world, asker, &format!("@/{zid}/peer"));
            let [root] = roots.as_slice() else {
                panic!("one root: {roots:?}");
            };
            for part in [
                zid.as_str(),
                at.as_str(),
                other_zid.as_str(),
                r#""name":"before""#,
                r#""sessions""#,
            ] {
                assert!(root.contains(part), "{part} in {root}");
            }
        }
        let elsewhere = answers(&world, &other, &format!("@/{zid}/router/**"));
        assert_eq!(elsewhere, [""; 0], "under another role");
        let unstated = answers(&world, &admin, &format!("@/{other_zid}/peer/**"));
        assert_eq!(unstated, [""; 0], "a document that does not enable it");
    });
}

/// A peer answers its admin space where its document enables it and grants the read permission, and
/// answers nothing where either is withheld. Turned red by a space answered without the
/// permission, or hosted where the document leaves it off.
#[test]
fn a_peer_answers_its_admin_space_only_enabled_and_readable() {
    each_seed(|seed| {
        for (enabled, read) in [(true, true), (true, false), (false, true)] {
            let world = World::seeded(seed);
            let admin = admin_peer(&world, enabled, read, true);
            let answered = answers(&world, &admin, &format!("@/{}/peer/**", admin.zid()));
            assert_eq!(
                !answered.is_empty(),
                enabled && read,
                "enabled {enabled}, read {read}: {answered:?}"
            );
        }
    });
}

/// The configuration of a peer is written through its admin space when its document grants the
/// write permission, by a key whose zid and role may be wildcards; the space's `config` leg reports
/// the document as written to a peer that asks, and a delete removes what a put wrote. A peer
/// granted no write is not changed. Turned red by a write applied without the permission, one not
/// applied with it, or a `config` leg that reports the document the open read rather than the one
/// the session holds.
#[test]
fn the_config_of_a_peer_is_written_through_its_admin_space() {
    each_seed(|seed| {
        for write in [true, false] {
            let world = World::seeded(seed);
            let admin = admin_peer(&world, true, true, write);
            let other = dialling(&world);
            let zid = admin.zid();
            let value = || held(&admin, "plugins/wild/value");
            let reported = || {
                let documents = answers(&world, &other, &format!("@/{zid}/peer/config"));
                assert_eq!(documents.len(), 1, "one document: {documents:?}");
                documents[0].contains("wild")
            };
            assert!(!reported(), "CONTROL: before the write");
            admin
                .put("@/*/peer/config/plugins/wild/value", "1")
                .wait()
                .expect("puts");
            world.turns_to_rest();
            assert_eq!(value(), write.then(|| "1".to_owned()), "write {write}");
            assert_eq!(reported(), write, "write {write}");
            admin
                .delete(format!("@/{zid}/*/config/plugins/wild"))
                .wait()
                .expect("deletes");
            world.turns_to_rest();
            assert_eq!(value(), None, "deleted");
        }
    });
}

/// A node reads its read permission at each get, on one session of one peer: granted, a get of the
/// admin space is answered; withdrawn in the node's configuration it is not; granted again, it is.
/// Turned red by a permission read once for the node or once for a session.
#[test]
fn a_node_reads_its_read_permission_at_each_get_of_one_session() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let admin = admin_peer(&world, true, true, true);
        let other = dialling(&world);
        let root = format!("@/{}/peer", admin.zid());
        for granted in [true, false, true] {
            admin
                .0
                .config
                .lock()
                .insert_json5("adminspace/permissions/read", &granted.to_string())
                .expect("a permission the document states");
            assert_eq!(!answers(&world, &other, &root).is_empty(), granted);
        }
    });
}

/// A node's read permission is not written through its admin space: where the document grants the
/// write permission and withholds the read one, a put of upstream's key of the read one changes
/// nothing, while a key under `plugins/` put after it is written. Turned red by a node that applies
/// the write, which would let a client that may write grant itself the read.
#[test]
fn the_read_permission_of_a_node_is_not_written_through_its_admin_space() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let admin = admin_peer(&world, true, false, true);
        let config = format!("@/{}/peer/config", admin.zid());
        for (key, value) in [
            ("adminspace/permissions/read", "true"),
            ("plugins/after/value", "1"),
        ] {
            admin
                .put(format!("{config}/{key}"), value)
                .wait()
                .expect("puts");
        }
        world.turns_to_rest();
        assert_eq!(held(&admin, "plugins/after/value").as_deref(), Some("1"));
        assert_eq!(
            held(&admin, "adminspace/permissions/read").as_deref(),
            Some("false")
        );
    });
}
