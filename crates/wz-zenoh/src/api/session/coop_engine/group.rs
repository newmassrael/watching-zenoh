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
// derivative and a modified one, a module of this crate's `session.rs`: the UDP groups a session
// of the cooperative engine joins where its document listens on them, as upstream's runtime
// listens on a multicast locator.

//! The UDP multicast groups a session of the cooperative engine joins: each group its
//! configuration lists in `listen/endpoints` is one transport to every member of the group, held
//! beside the session's unicast links, as zenoh's runtime holds the listener of a multicast
//! locator (`io/zenoh-transport/src/manager.rs` @ `self.add_listener_multicast(endpoint).await`).
//! The open plan reads the groups and their `transport/multicast` keys as upstream's reads them
//! (`OpenPlan::groups`); the host's links join each one on its own sockets
//! (`wz_capi_coop::host_group::HostGroups`), by the rules the tokio engine's group link is made
//! by, under the session's policies.
//!
//! The groups come with the UDP link (`transport_udp`), as upstream's multicast transport comes
//! with its UDP link: a build without it has no datagram socket to join one on, and its open
//! refuses a listened group by name.

use wz_session_core::policy::SessionPolicy;

use super::host;

/// The host's links, joining the groups a session listens on where the build carries UDP.
#[cfg(feature = "transport_udp")]
pub(super) type Joined = <host::Counted as wz_capi_coop::ComposedLinks>::WithGroups<
    wz_capi_coop::host_group::HostGroups<host::Multicast>,
>;
#[cfg(not(feature = "transport_udp"))]
pub(super) type Joined = host::Counted;

/// `links`, joining the groups a session listens on under `policy`, the session's own, where the
/// build carries UDP.
pub(super) fn joined(links: host::Counted, policy: &SessionPolicy) -> Joined {
    #[cfg(feature = "transport_udp")]
    let links = links
        .with_groups(wz_capi_coop::host_group::HostGroups::<host::Multicast>::of_policy(policy));
    #[cfg(not(feature = "transport_udp"))]
    let _ = policy;
    links
}

#[cfg(test)]
mod tests {
    use zenoh_core::Wait;

    use crate::api::config::Config;

    const GROUP: &str = r#"["udp/224.0.0.233:7447#iface=127.0.0.1"]"#;

    /// The refusal of a peer that looks for nobody and whose `end`, `listen` or `connect`, names
    /// [`GROUP`]; the same peer naming nothing opens (the CONTROL).
    fn refused(end: &str) -> String {
        let open = |endpoints: &str| {
            let config = Config::from_json5(&format!(
                r#"{{ mode: "peer", {end}: {{ endpoints: {endpoints} }},
                      scouting: {{ multicast: {{ enabled: false }} }} }}"#
            ));
            crate::open(config.expect("a configuration zenoh reads")).wait()
        };
        open("[]").expect("CONTROL: the same peer of no group opens");
        match open(GROUP) {
            Ok(_) => panic!("a peer whose {end} names a group opened"),
            Err(refused) => refused.to_string(),
        }
    }

    /// A peer told to dial a group is refused in upstream's words, and opens nothing, whether or not
    /// the build joins groups: zenoh's peer listens on a group and never dials one
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `bail!("Forbidden multicast endpoint in connect list!")`). Turned red by an open that drops the
    /// group from the list to dial and opens.
    #[test]
    fn a_peer_told_to_dial_a_group_is_refused_in_upstreams_words() {
        let refused = refused("connect");
        assert!(
            refused.contains("Forbidden multicast endpoint in connect list!"),
            "{refused}"
        );
    }

    /// A build without the UDP link has no socket to join a group on, and refuses an open that listens
    /// on one by name rather than open a session that never hears its members. Turned red by a build
    /// that drops the group and opens. What two members of a group hear of each other is the host's
    /// (`tests/system/files/group.rs`).
    #[cfg(not(feature = "transport_udp"))]
    #[test]
    fn a_build_without_udp_refuses_a_listened_group_by_name() {
        let refused = refused("listen");
        // The engine this crate asks for joins groups in every build; without the UDP link it has
        // no socket of the host's to join one by, and says so of the group's row.
        assert!(
            refused.contains("endpoint: Group(0), why: Link(Unsupported)"),
            "{refused}"
        );
    }
}
