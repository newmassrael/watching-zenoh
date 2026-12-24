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
    #[cfg(feature = "transport_udp")]
    use std::sync::{mpsc, Mutex, PoisonError};
    #[cfg(feature = "transport_udp")]
    use std::time::{Duration, Instant};

    use zenoh_core::Wait;

    use crate::api::config::Config;

    /// How long the members of a group have to find each other, by the beacons each sends every
    /// `transport/multicast/join_interval` (2.5 s by default), and to hear a put: a guard against
    /// a hang, by which no outcome is judged.
    #[cfg(feature = "transport_udp")]
    const WAIT: Duration = Duration::from_secs(10);

    /// A group of the test's own on the host's loopback interface, whose port no other test is
    /// handed, so tests that run side by side hear none of each other's members. On the loopback
    /// the datagrams stay on the host, where a firewall that drops inbound multicast on a NIC
    /// never sees them.
    fn group() -> String {
        format!(
            "udp/224.0.0.233:{}#iface=127.0.0.1",
            wz_host_test_support::free_port()
        )
    }

    /// [`group()`], once the host is seen to deliver a datagram sent to that group on its loopback
    /// to a socket joined to it there, by the standard library's sockets alone: the CONTROL that
    /// tells a host that carries no multicast on its loopback from a session that joins nothing.
    /// A host that does not fails the test with what its sockets answered, rather than let a
    /// member's silence read as the engine's.
    #[cfg(feature = "transport_udp")]
    fn delivering_group() -> String {
        use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

        let endpoint = group();
        let address: SocketAddrV4 = endpoint
            .trim_start_matches("udp/")
            .split('#')
            .next()
            .and_then(|address| address.parse().ok())
            .expect("the group's address");
        let delivered = (|| -> std::io::Result<Vec<u8>> {
            let joined = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, address.port()))?;
            joined.join_multicast_v4(address.ip(), &Ipv4Addr::LOCALHOST)?;
            joined.set_read_timeout(Some(Duration::from_secs(2)))?;
            // Bound to the loopback's address, the datagram to the group leaves by the loopback.
            let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
            sender.send_to(b"control", address)?;
            let mut read = [0u8; 16];
            let (len, _) = joined.recv_from(&mut read)?;
            Ok(read[..len].to_vec())
        })();
        match delivered {
            Ok(read) if read == b"control" => endpoint,
            other => panic!(
                "CONTROL: this host does not deliver a datagram sent to {address} on its \
                 loopback to a socket joined there ({other:?}), so no member of a group on it \
                 can hear another"
            ),
        }
    }

    /// A TCP endpoint of the loopback no other test is handed.
    #[cfg(feature = "transport_udp")]
    fn tcp() -> String {
        format!("tcp/127.0.0.1:{}", wz_host_test_support::free_port())
    }

    /// A peer that listens on `listen` and dials `connect`, and looks for nobody by scouting.
    fn peer(listen: &[&str], connect: &[&str]) -> Config {
        let quoted = |endpoints: &[&str]| {
            endpoints
                .iter()
                .map(|endpoint| format!("{endpoint:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        Config::from_json5(&format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: [{}] }},
                  connect: {{ endpoints: [{}] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#,
            quoted(listen),
            quoted(connect)
        ))
        .expect("a configuration zenoh reads")
    }

    fn opened(listen: &[&str], connect: &[&str]) -> crate::Session {
        crate::open(peer(listen, connect))
            .wait()
            .expect("the peer opens")
    }

    /// Whether a put `from` makes on `key` reaches a subscriber `to` declares on it within
    /// [`WAIT`]. A member hears nothing of another before it has heard its beacon, so the put is
    /// made again each tenth of a second until one is heard.
    #[cfg(feature = "transport_udp")]
    fn heard(from: &crate::Session, to: &crate::Session, key: &str) -> bool {
        let (sender, received) = mpsc::channel();
        let sender = Mutex::new(sender);
        let _subscriber = to
            .declare_subscriber(key)
            .callback(move |sample| {
                let _ = sender
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .send(sample.payload().to_bytes().into_owned());
            })
            .wait()
            .expect("declares");
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            from.put(key, key).wait().expect("puts");
            if let Ok(payload) = received.recv_timeout(Duration::from_millis(100)) {
                return payload == key.as_bytes();
            }
        }
        false
    }

    /// Two peers that listen on one group hear each other's puts both ways, as two peers over a
    /// TCP link do, which is the CONTROL, run first by the same harness. Neither lists the other
    /// among its peers: zenoh lists the peers of its unicast transports alone
    /// (`zenoh/src/net/runtime/mod.rs` @ `.block_in_place(self.manager().get_transports_unicast())`),
    /// and a member is one of a multicast transport's. Turned red by links that join no group
    /// (`joined`), or a group table held to fixed rows below zenoh's default
    /// `transport/multicast/max_sessions` (`grow-with-peers`), either of which refuses the open,
    /// or by a peer list that counts a group's members.
    #[cfg(feature = "transport_udp")]
    #[test]
    fn two_members_of_a_group_hear_each_others_puts_as_two_peers_over_a_link_do() {
        let link = tcp();
        let listener = opened(&[&link], &[]);
        let dialler = opened(&[], &[&link]);
        assert!(
            heard(&dialler, &listener, "lab/group/control"),
            "CONTROL: a put over the link is heard"
        );
        dialler.close().wait().expect("closes");
        listener.close().wait().expect("closes");

        let group = delivering_group();
        let first = opened(&[&group], &[]);
        let second = opened(&[&group], &[]);
        assert!(
            heard(&first, &second, "lab/group/there"),
            "the second member hears the first"
        );
        assert!(
            heard(&second, &first, "lab/group/back"),
            "the first member hears the second"
        );
        for member in [&first, &second] {
            assert_eq!(
                member.info().peers_zid().wait().count(),
                0,
                "a member of a group is no peer of a unicast transport"
            );
        }
        second.close().wait().expect("closes");
        first.close().wait().expect("closes");
    }

    /// A peer told to dial a group is refused in upstream's words, and opens nothing, whether or
    /// not the build joins groups: zenoh's peer listens on a group and never dials one
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `bail!("Forbidden multicast endpoint in connect list!")`). The CONTROL is the same peer
    /// told to listen on a TCP endpoint, which opens. Turned red by an open that drops the group
    /// from the list to dial and opens.
    #[test]
    fn a_peer_told_to_dial_a_group_is_refused_in_upstreams_words() {
        let control = format!("tcp/127.0.0.1:{}", wz_host_test_support::free_port());
        opened(&[&control], &[])
            .close()
            .wait()
            .expect("CONTROL: opens and closes");
        let Err(refused) = crate::open(peer(&[], &[&group()])).wait() else {
            panic!("a peer told to dial a group opened");
        };
        assert!(
            refused
                .to_string()
                .contains("Forbidden multicast endpoint in connect list!"),
            "{refused}"
        );
    }

    /// A build without the UDP link has no socket to join a group on, and refuses an open that
    /// listens on one by name rather than open a session that never hears its members. The
    /// CONTROL is the same peer listening on a TCP endpoint, which opens. Turned red by a build
    /// that drops the group and opens.
    #[cfg(not(feature = "transport_udp"))]
    #[test]
    fn a_build_without_udp_refuses_a_listened_group_by_name() {
        let control = format!("tcp/127.0.0.1:{}", wz_host_test_support::free_port());
        opened(&[&control], &[])
            .close()
            .wait()
            .expect("CONTROL: opens and closes");
        let Err(refused) = crate::open(peer(&[&group()], &[])).wait() else {
            panic!("a build without udp opened a session listening on a group");
        };
        // The engine this crate asks for joins groups in every build; without the UDP link it has
        // no socket of the host's to join one by, and says so of the group's row.
        assert!(
            refused
                .to_string()
                .contains("endpoint: Group(0), why: Link(Unsupported)"),
            "{refused}"
        );
    }

    /// The transports of a session that has joined a group, a door of `unstable`.
    #[cfg(all(feature = "transport_udp", feature = "unstable"))]
    mod transports {
        use super::*;

        /// How long a member that closed has to leave: well within the lease its peers would
        /// otherwise drop it after (`transport/link/tx/lease`, 10 s by default), so a member that
        /// leaves by its lease alone is not taken for one that left by its Close.
        const LEFT: Duration = Duration::from_secs(5);

        /// Whether each transport `session` holds to `other` is a multicast one, in the order the
        /// session lists them.
        fn transports_to(session: &crate::Session, other: &crate::Session) -> Vec<bool> {
            session
                .info()
                .transports()
                .wait()
                .filter(|transport| *transport.zid() == other.zid())
                .map(|transport| transport.is_multicast())
                .collect()
        }

        /// Whether `holds` holds within `within`, asked every twentieth of a second.
        fn within(within: Duration, holds: impl Fn() -> bool) -> bool {
            let deadline = Instant::now() + within;
            loop {
                if holds() {
                    return true;
                }
                if Instant::now() > deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        /// A put of one datagram and one of many each reach the other member of a group joined on
        /// port 0, whose listener says the port it was given. The members hold each other as
        /// transports before either puts, so each put is made once. Turned red by a listener that
        /// says port 0, by a put whose fragments the other end does not put together, or by a
        /// member that reads a datagram into less than the group's batch.
        #[test]
        fn a_put_of_a_datagram_and_one_of_many_each_cross_a_group_of_a_given_port() {
            // The CONTROL alone: this host delivers on its loopback.
            let _ = delivering_group();
            let first = opened(&["udp/224.0.0.233:0#iface=127.0.0.1"], &[]);
            let given = first
                .info()
                .locators()
                .wait()
                .into_iter()
                .map(|locator| locator.to_string())
                .find(|locator| locator.starts_with("udp/224.0.0.233:"))
                .expect("the group it joined");
            let second = opened(&[&format!("{given}#iface=127.0.0.1")], &[]);
            assert!(
                within(WAIT, || transports_to(&first, &second) == [true]
                    && transports_to(&second, &first) == [true]),
                "the members hear each other on {given}"
            );
            for size in [1_024, 100_000] {
                let (sender, received) = mpsc::channel();
                let subscriber = first
                    .declare_subscriber("lab/group/sizes")
                    .callback(move |sample| {
                        let _ = sender.send(sample.payload().len());
                    })
                    .wait()
                    .expect("declares");
                second
                    .put("lab/group/sizes", vec![0u8; size])
                    .congestion_control(crate::qos::CongestionControl::Block)
                    .wait()
                    .expect("puts");
                assert_eq!(received.recv_timeout(WAIT).ok(), Some(size));
                subscriber.undeclare().wait().expect("undeclares");
            }
            second.close().wait().expect("closes");
            first.close().wait().expect("closes");
        }

        /// Each member of a group is a transport of the other, a multicast one, from when it has
        /// heard the other's beacon, and a member that closes is gone at once by the Close it
        /// sends on the group, as zenoh's members are
        /// (`zenoh/src/net/runtime/mod.rs` @ `.map(|ref peer| Transport::new(peer, true));`;
        /// `io/zenoh-transport/src/multicast/rx.rs` @ `self.del_peer(&locator, reason)?;`). The
        /// members listen on a TCP endpoint each beside the group, as zenoh's runtime holds both.
        /// The CONTROL, run first by the same harness, is a unicast transport between two peers
        /// over a TCP link, which comes and goes the same way. Turned red by a member that is no
        /// transport, a unicast one, one left after its Close, or an open refused for listening
        /// on a group beside a TCP endpoint.
        #[test]
        fn a_member_is_a_multicast_transport_from_its_beacon_until_its_close() {
            let link = tcp();
            let listener = opened(&[&link], &[]);
            let dialler = opened(&[], &[&link]);
            assert!(
                within(WAIT, || transports_to(&listener, &dialler) == [false]),
                "CONTROL: the dialler is a unicast transport of the listener"
            );
            dialler.close().wait().expect("closes");
            assert!(
                within(LEFT, || transports_to(&listener, &dialler).is_empty()),
                "CONTROL: the dialler is gone once it closed"
            );
            listener.close().wait().expect("closes");

            let group = delivering_group();
            let first = opened(&[&tcp(), &group], &[]);
            let second = opened(&[&tcp(), &group], &[]);
            assert!(
                within(WAIT, || transports_to(&first, &second) == [true]),
                "the second member is a multicast transport of the first"
            );
            assert!(
                within(WAIT, || transports_to(&second, &first) == [true]),
                "the first member is a multicast transport of the second"
            );
            second.close().wait().expect("closes");
            assert!(
                within(LEFT, || transports_to(&first, &second).is_empty()),
                "the second member left by its Close"
            );
            first.close().wait().expect("closes");
        }
    }
}
