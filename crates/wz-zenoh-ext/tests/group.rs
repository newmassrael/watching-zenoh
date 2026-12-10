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
// src/group.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial derivative
// and a modified one: what is here are this crate's own tests of that file's names and of the
// behaviour it documents; upstream has no test of its group, and none of them is upstream's.

//! The group of this crate between two peers over a loopback link: each sees the other join, the
//! view, its size and its leader agree on both, a member that leaves is told as its lease runs out,
//! and the ids upstream refuses are refused in its words.

#![cfg(feature = "unstable")]

// One module, so a leg of a feature form names these tests by their path
// (`scripts/lib/nondefault_test_legs.toml`).
mod members {
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    use futures::executor::block_on;
    use wz_host_test_support::unbound_unautoselected;
    use zenoh::{Config, Session, Wait};
    use zenoh_ext::group::{Group, GroupEvent, Member};

    /// How long a test waits for what the other member tells: a guard against a hang, by which no
    /// outcome is judged.
    const WAIT: Duration = Duration::from_secs(20);

    /// A short lease, so a member heard of by its beacon alone is asked for its record within a few
    /// seconds and one that left runs out as soon.
    const LEASE: Duration = Duration::from_secs(2);

    /// A peer that looks for nobody, listening on `listen` or dialling `connect`.
    fn peer(listen: Option<u16>, connect: Option<u16>) -> Arc<Session> {
        let endpoints = |port: Option<u16>| {
            port.map(|port| format!("\"tcp/127.0.0.1:{port}\""))
                .unwrap_or_default()
        };
        let config = Config::from_json5(&format!(
            r#"{{ mode: "peer",
              listen: {{ endpoints: [{}] }},
              connect: {{ endpoints: [{}] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#,
            endpoints(listen),
            endpoints(connect),
        ))
        .expect("a configuration zenoh reads");
        Arc::new(zenoh::open(config).wait().expect("the peer opens"))
    }

    /// `mid` joining `group` on `session` with the short lease.
    fn joined(session: &Arc<Session>, group: &str, mid: &str) -> Group {
        let member = Member::new(mid).expect("a member id").lease(LEASE);
        block_on(Group::join(session.clone(), group, member)).expect("the member joins")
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

    /// Two peers on one link that join one group each see the other: the view of each holds both,
    /// its size is two, the member of the greater id leads on both, and the first is told the
    /// second's join with its record. The CONTROL is each member alone in its view before the other
    /// joins. Turned red by a member whose record is not served or not asked for (the views never reach
    /// two), or by a view that leaves its own member out.
    #[test]
    fn two_members_of_a_group_see_each_other_and_the_greater_id_leads() {
        let port = unbound_unautoselected();
        let (first, second) = (peer(Some(port), None), peer(None, Some(port)));
        let a = joined(&first, "lab/group/view", "a");
        assert_eq!(ids(&a), ["a"], "CONTROL: a member alone");
        assert_eq!(a.group_id(), "lab/group/view");
        assert_eq!(a.local_member_id(), "a");
        let events = block_on(a.subscribe());

        let b = joined(&second, "lab/group/view", "b");
        for (group, name) in [(&a, "a"), (&b, "b")] {
            assert!(
                block_on(group.wait_for_view_size(2, WAIT)),
                "{name} sees two members"
            );
            assert_eq!(ids(group), ["a", "b"], "{name}'s view");
            assert_eq!(block_on(group.size()), 2, "{name}'s size");
            assert_eq!(
                block_on(group.leader()).id().as_str(),
                "b",
                "{name}'s leader"
            );
        }
        match events.recv_timeout(WAIT) {
            Ok(GroupEvent::Join(joined)) => assert_eq!(joined.member.id().as_str(), "b"),
            other => panic!("a is told b's join, not {other:?}"),
        }
    }

    /// A member whose group is dropped is told to the other as a lease that ran out, as upstream's
    /// group, whose drop sends no leave, tells it, and the view goes back to one. Turned red by a drop
    /// that leaves the member's beacon running (the lease never runs out), or a watchdog that tells
    /// nothing.
    #[test]
    fn a_member_that_leaves_is_told_as_its_lease_running_out() {
        let port = unbound_unautoselected();
        let (first, second) = (peer(Some(port), None), peer(None, Some(port)));
        let a = joined(&first, "lab/group/leave", "a");
        let b = joined(&second, "lab/group/leave", "b");
        assert!(block_on(a.wait_for_view_size(2, WAIT)), "a sees b");
        let events = block_on(a.subscribe());
        drop(b);
        let deadline = Instant::now() + WAIT;
        loop {
            let left = events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("a is told b went");
            if let GroupEvent::LeaseExpired(expired) = left {
                assert_eq!(expired.mid.as_str(), "b");
                break;
            }
        }
        assert_eq!(ids(&a), ["a"]);
        assert_eq!(block_on(a.size()), 1);
    }

    /// A member id and a group id that hold a wildcard are refused in upstream's words, and a group
    /// id that is no key expression is refused before anything is declared. The CONTROL is the same
    /// ids without the wildcard, which join.
    #[test]
    fn a_member_or_a_group_named_by_a_wildcard_is_refused_in_upstreams_words() {
        let session = peer(None, None);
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
    }
}
