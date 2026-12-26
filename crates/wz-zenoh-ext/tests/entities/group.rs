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
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-ext 1.10.2, file
// src/group.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of that file's names
// and of the behaviour it documents; none of them is upstream's.

//! The group of this crate between two peers: each sees the other join, the view, its size and its
//! leader agree on both, a member that leaves is told as its lease runs out, and the ids upstream
//! refuses are refused in its words.

use std::{sync::Arc, time::Duration};

use futures::executor::block_on;
use wz_host_test_support::seeds::each_seed;
use wz_session_core::{
    group_membership::{encode_member, encode_net_event, GroupNetEvent, Member as Record},
    group_view::{event_keyexpr, member_keyexpr},
};
use zenoh::{
    test_support::{Node, World},
    Session, Wait,
};
use zenoh_ext::group::{Group, GroupEvent, Member};

use super::{alone, pair};

/// A short lease: the members' beacons and the lease of one that left are a few turns of the
/// world's time apart.
const LEASE: Duration = Duration::from_secs(2);

/// The session of `node` as a group takes it.
fn shared(node: &Node) -> Arc<Session> {
    let session: &Session = node;
    Arc::new(session.clone())
}

/// `mid` joining `group` on `node` with the short lease.
fn joined(node: &Node, group: &str, mid: &str) -> Group {
    let member = Member::new(mid).expect("a member id").lease(LEASE);
    block_on(Group::join(shared(node), group, member)).expect("the member joins")
}

/// The ids of `group`'s view, in id order.
fn ids(group: &Group) -> Vec<String> {
    let mut ids: Vec<String> = block_on(group.view())
        .iter()
        .map(|member| member.id().to_string())
        .collect();
    ids.sort();
    ids
}

/// Turn `world` until `group` counts `size` members. Members beacon inside the quiet a world
/// settles by, so a world with two of them never rests.
fn turns_until_size(world: &World, group: &Group, size: usize) {
    world.turns_until(&format!("a view of {size}"), || {
        block_on(group.size()) == size
    });
}

/// Two peers on one link that join one group each see the other: the view of each holds both,
/// its size is two, the member of the greater id leads on both, and the first is told the
/// second's join with its record. The CONTROL is each member alone in its view before the other
/// joins. Turned red by a member whose record is not served or not asked for (the views never reach
/// two), or by a view that leaves its own member out.
#[test]
fn two_members_of_a_group_see_each_other_and_the_greater_id_leads() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [first, second] = pair(&world);
        let a = joined(&first, "lab/group/view", "a");
        assert_eq!(ids(&a), ["a"], "CONTROL: a member alone");
        assert_eq!(a.group_id(), "lab/group/view");
        assert_eq!(a.local_member_id(), "a");
        let events = block_on(a.subscribe());

        let b = joined(&second, "lab/group/view", "b");
        for (group, name) in [(&a, "a"), (&b, "b")] {
            turns_until_size(&world, group, 2);
            assert_eq!(ids(group), ["a", "b"], "{name}'s view");
            assert_eq!(
                block_on(group.leader()).id().as_str(),
                "b",
                "{name}'s leader"
            );
            // A wait of no time answers what the view is.
            assert!(block_on(group.wait_for_view_size(2, Duration::ZERO)));
            assert!(!block_on(group.wait_for_view_size(3, Duration::ZERO)));
        }
        let joins: Vec<String> = events
            .try_iter()
            .filter_map(|event| match event {
                GroupEvent::Join(joined) => Some(joined.member.id().to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(joins, ["b"], "a is told b's join once");
    });
}

/// A member whose group is dropped is told to the other as a lease that ran out, as upstream's
/// group, whose drop sends no leave, tells it, and the view goes back to one. Turned red by a drop
/// that leaves the member's beacon running (the lease never runs out), or a watchdog that tells
/// nothing.
#[test]
fn a_member_that_leaves_is_told_as_its_lease_running_out() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [first, second] = pair(&world);
        let a = joined(&first, "lab/group/leave", "a");
        let b = joined(&second, "lab/group/leave", "b");
        turns_until_size(&world, &a, 2);
        let events = block_on(a.subscribe());
        drop(b);
        turns_until_size(&world, &a, 1);
        assert_eq!(ids(&a), ["a"]);
        let expired: Vec<String> = events
            .try_iter()
            .filter_map(|event| match event {
                GroupEvent::LeaseExpired(expired) => Some(expired.mid.to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(expired, ["b"], "a is told b went once");
    });
}

/// A member id and a group id that hold a wildcard are refused in upstream's words, and a group
/// id that is no key expression is refused before anything is declared. The CONTROL is the same
/// ids without the wildcard, which join.
#[test]
fn a_member_or_a_group_named_by_a_wildcard_is_refused_in_upstreams_words() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let node = alone(&world, true);
        let session = shared(&node);
        let member = Member::new("lab/member").expect("CONTROL: a plain member id");
        let refused = Member::new("lab/*").expect_err("a wild member id");
        assert!(
            refused
                .to_string()
                .starts_with("Member ID is not allowed to contain wildcards: lab/*"),
            "{refused}"
        );
        let refused = block_on(Group::join(session.clone(), "lab/**", member.clone()))
            .expect_err("a wild group id");
        assert!(
            refused
                .to_string()
                .starts_with("Group ID is not allowed to contain wildcards: lab/**"),
            "{refused}"
        );
        assert!(block_on(Group::join(session.clone(), "lab//group", member.clone())).is_err());
        let control =
            block_on(Group::join(session, "lab/group/ids", member)).expect("CONTROL: joins");
        assert_eq!(control.local_member_id(), "lab/member");
    });
}

/// A member heard of by its beacon alone is asked for its record, and every answer to that one key
/// reaches the view, not the newest of them. The CONTROL is the member alone in its view before the
/// beacon. Turned red by a question that lets its answers be consolidated: the view stays at two.
#[test]
fn every_answer_to_a_question_for_a_member_reaches_the_view() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [first, second] = pair(&world);
        let group = "lab/group/answers";
        let a = joined(&first, group, "a");
        let key = member_keyexpr(group, "ghost");
        let answered = key.clone();
        let _records = second
            .declare_queryable(key)
            .callback(move |query| {
                for mid in ["m1", "m2"] {
                    let record = Record::new(mid).lease(LEASE);
                    query
                        .reply(answered.as_str(), encode_member(&record))
                        .wait()
                        .expect("a record is answered");
                }
            })
            .wait()
            .expect("a queryable is declared");
        world.turns_to_rest();
        assert_eq!(ids(&a), ["a"], "CONTROL: a member alone");
        let beacon = encode_net_event(&GroupNetEvent::KeepAlive("ghost".into()));
        second
            .put(event_keyexpr(group), beacon)
            .wait()
            .expect("the beacon is sent");
        turns_until_size(&world, &a, 3);
        assert_eq!(ids(&a), ["a", "m1", "m2"]);
    });
}
