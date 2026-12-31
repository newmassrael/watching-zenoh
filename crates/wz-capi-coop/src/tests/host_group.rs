// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sessions that join one multicast group over the host's own sockets: the host's links given the
//! host's joiner (`HostGroups`), and the same group face the program's transport carries. The
//! members learn each other from their JOINs alone and a put crosses the group. The group is a
//! real one, so the test needs a multicast route on the host, as every group test of the host's
//! sockets does.
//!
//! The system layer (`docs/deterministic-tests.md` section 4): the host's group membership is the
//! subject. Each put is made once, after the event that makes it valid was seen (the sender's
//! write filter opened by the receiver's subscriber), and its arrival is waited for.

use std::net::UdpSocket;
use std::sync::{Arc, Mutex};

use crate::tests::host_links;
use crate::EngineHold;
use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
#[cfg(feature = "threads")]
use wz_capi_port::SessionDrive;
use wz_capi_port::{FilterPlane, PeerLists, SubscriberSink, WireKey};
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
use wz_host_test_support::free_port;
use wz_host_test_support::stall::until;
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::stream_link::NoDial;
use wz_runtime_posix::host;
use wz_session_core::locality::Locality;
#[cfg(target_os = "linux")]
use wz_session_core::multicast_params::GroupJoinRule;
use wz_session_core::policy::{MulticastLoopback, SessionPolicy};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

#[cfg(not(feature = "threads"))]
use super::one_thread::OwnThread;
use super::{client_config, config_zid};
use crate::host_group::HostGroups;
use crate::{CoopConfig, Session};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

/// The host's links, joining groups on the host's sockets, counted as the engine counts the links
/// it opens over and held as its form holds them (`host_links` hands them so), and waited for by
/// their owner.
type Links =
    IpLinks<host::UdpSocket, host::TcpDial, NoDial, HostGroups<host::UdpSocket>, crate::LinkCount>;

/// [`Links`] as the engine reads them: one closed type, the group's driver its added kind.
type ClosedLinks =
    <<Links as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<host::Entropy>;

type Engine = Session<ClosedLinks, host::Clock>;

/// The group a session joins over the host's sockets is the host's own transport, held by value:
/// the links name it as their group (`SessionLinks::Group`), and so do the links closed over the
/// group's driver, whose added kind drives that same type. Turned red, by not compiling, by links
/// or a closed set whose group is boxed behind the transport's table.
#[test]
fn the_hosts_group_is_held_as_its_own_type() {
    use core::marker::PhantomData;
    use wz_runtime_coop::group_transport::GroupLent;
    use wz_runtime_coop::session_drive::SessionLinks;
    use wz_runtime_posix::multicast::HostGroupTransport;

    fn same<T>(_: PhantomData<T>, _: PhantomData<T>) {}

    same(
        PhantomData::<<Links as SessionLinks<crate::LinkCount>>::Group>,
        PhantomData::<HostGroupTransport<host::UdpSocket, GroupLent<crate::LinkCount>>>,
    );
    same(
        PhantomData::<<ClosedLinks as SessionLinks<crate::LinkCount>>::Group>,
        PhantomData::<HostGroupTransport<host::UdpSocket, GroupLent<crate::LinkCount>>>,
    );
}

/// What every member's beacon advertises: zenoh-pico's terms, beaconed often so the members
/// learn each other within the test.
fn profile() -> GroupProfile {
    GroupProfile {
        lease_ms: 10_000,
        join_interval_ms: 100,
        max_sessions: None,
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 0x02,
        batch_size: 2_048,
        is_qos: false,
        compression: false,
    }
}

/// A peer of id `member` that dials nothing and joins `endpoint`, under `policy`, on the host's
/// sockets.
fn open_member(member: u8, endpoint: &str, policy: SessionPolicy) -> EngineHold<Engine> {
    open_member_with(member, endpoint, policy, |_| {})
}

/// [`open_member`], its config tuned by `tune` before the open.
fn open_member_with(
    member: u8,
    endpoint: &str,
    policy: SessionPolicy,
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> EngineHold<Engine> {
    let mut config = member_config_of(member, endpoint);
    tune(&mut config);
    Engine::open_stated_under(
        member_links(&policy),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
    .expect("the member joins the group on the host's sockets")
}

/// The config of a peer of id `member` that dials nothing and joins `endpoint`.
fn member_config_of(member: u8, endpoint: &str) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(member),
            ..asks
        })
        .joining(vec![GroupJoin {
            endpoint: endpoint.to_owned(),
            profile: profile(),
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        }])
}

/// The host's links of a session that joins groups under `policy`.
fn member_links(policy: &SessionPolicy) -> ClosedLinks {
    host_links([0, 0, 0, 0], host::TcpDial::DEFAULT)
        .waited_by_owner()
        .with_groups(HostGroups::<host::UdpSocket>::of_policy(policy))
        .closed()
        .drawing()
}

/// A peer on the loopback's all-hosts group on port 0, pinned to the loopback by its name, as the
/// Rust API's session tests name one, opens under zenoh-pico's group terms and under each of
/// zenoh's but its cap of sessions: zenoh's rule of the JOIN, its QoS lanes, its group batch and
/// the subscribers it announces on the group. zenoh's cap of 1000 members opens where the
/// member table grows past its fixed rows (`grow-with-peers`) or has as many of its own
/// (`host-pages`); a build that holds a group to its rows refuses a cap one above them by its name
/// before the group is joined. The CONTROL is zenoh-pico's terms. Turned red by a group whose first step ends its session under any of the terms, by a
/// cap above the rows held to them where the table grows, or by a refusal of the cap that names
/// another reason (the link that did not open, as a session the table never brought up reads).
#[cfg(target_os = "linux")]
#[test]
fn a_peer_on_the_loopback_group_opens_under_picos_terms_and_zenohs() {
    let open = |profile: GroupProfile, declarations, policy: SessionPolicy| {
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(1),
                ..asks
            })
            .joining(vec![GroupJoin {
                endpoint: "udp/224.0.0.1:0#iface=lo".to_owned(),
                profile,
                is_shm: false,
                declarations,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                loopback: None,
            }]);
        let links = host_links([0, 0, 0, 0], host::TcpDial::DEFAULT)
            .waited_by_owner()
            .with_groups(HostGroups::<host::UdpSocket>::of_policy(&policy))
            .closed()
            .drawing();
        Engine::open_stated_under(links, host::Clock, host::Entropy, config, policy)
            .map(|member| wz_capi_port::SessionDrive::close(&*member))
    };
    let pico = profile();
    let defaults = SessionPolicy::defaults();
    // zenoh's rule of the JOIN is the snapshot's, in a build whose domain holds it.
    let mut zenohs = defaults;
    if zenohs.select_group_join_rule(GroupJoinRule::Zenoh).is_ok() {
        assert_eq!(
            open(pico, GroupDeclarations::Entities, zenohs),
            Ok(()),
            "zenoh's JOIN"
        );
    }
    let terms = [
        ("CONTROL: zenoh-pico's", pico, GroupDeclarations::Entities),
        (
            "QoS lanes",
            GroupProfile {
                is_qos: true,
                ..pico
            },
            GroupDeclarations::Entities,
        ),
        (
            "zenoh's batch",
            GroupProfile {
                batch_size: 8_192,
                ..pico
            },
            GroupDeclarations::Entities,
        ),
        (
            "subscribers announced",
            pico,
            GroupDeclarations::Subscribers,
        ),
    ];
    let refused: Vec<_> = terms
        .into_iter()
        .filter_map(|(named, profile, declarations)| {
            open(profile, declarations, defaults)
                .err()
                .map(|why| format!("{named}: {why:?}"))
        })
        .collect();
    assert!(refused.is_empty(), "refused under {refused:?}");
    let capped = |members| GroupProfile {
        max_sessions: Some(members),
        ..pico
    };
    let grows = <crate::PeerGrowth as wz_session_core::table_growth::TableGrowth>::GROWS;
    let rows = crate::arena::GROUP_MEMBERS;
    let refused = || {
        crate::OpenError::Group(crate::EndpointRefusal::new(
            crate::EndpointAt::Group(0),
            crate::Refusal::GroupCapBeyondTable { rows: rows as u32 },
        ))
    };
    for members in [1_000, rows, rows + 1] {
        assert_eq!(
            open(capped(members), GroupDeclarations::Entities, defaults),
            if grows || members <= rows {
                Ok(())
            } else {
                Err(refused())
            },
            "a cap of {members} opens where the member table grows or has as many of its {rows} \
             rows, and is refused by its name and the rows it has where it does not"
        );
    }
}

/// A peer on the loopback's all-hosts group on port 0 lists the group among its locators by the
/// group's address and the port the host gave its socket, with none of the endpoint's keys, as
/// upstream lists a multicast transport's locator beside its ports; a peer that listens and joins
/// no group lists no group. Turned red by a list that leaves the joined groups out, or names one
/// by its endpoint as written (port 0, `#iface=`).
#[cfg(all(
    target_os = "linux",
    any(
        feature = "host-locators",
        all(feature = "admin-space", feature = "listen")
    )
))]
#[test]
fn a_peer_lists_the_group_it_joined_by_the_port_its_socket_was_given() {
    let policy = SessionPolicy::defaults();
    let open = |tune: &dyn Fn(&mut crate::tests::Stated)| {
        let mut config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(1),
                ..asks
            });
        tune(&mut config);
        let links = host_links([0, 0, 0, 0], host::TcpDial::DEFAULT)
            .waited_by_owner()
            .with_groups(HostGroups::<host::UdpSocket>::of_policy(&policy))
            .closed()
            .drawing();
        Engine::open_stated_under(links, host::Clock, host::Entropy, config, policy)
            .expect("the peer opens")
    };
    let groups_of = |engine: &Engine| -> Vec<String> {
        engine
            .listen_locators()
            .into_iter()
            .filter(|locator| locator.starts_with("udp/"))
            .collect()
    };

    let member = open(&|config| {
        config.groups = vec![GroupJoin {
            endpoint: "udp/224.0.0.1:0#iface=lo".to_owned(),
            profile: profile(),
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        }];
    });
    let listed = groups_of(&member);
    wz_capi_port::SessionDrive::close(&*member);
    let [group] = listed.as_slice() else {
        panic!("one group listed: {listed:?}");
    };
    let port: u16 = group
        .strip_prefix("udp/224.0.0.1:")
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("the group's address and a port alone: {group}"));
    assert_ne!(port, 0, "the port the host gave the group's socket");

    let listener = open(&|config| config.set_listen(vec!["tcp/127.0.0.1:0".to_owned()]));
    let listed = groups_of(&listener);
    wz_capi_port::SessionDrive::close(&*listener);
    assert!(listed.is_empty(), "a peer in no group lists {listed:?}");
}

/// A peer whose config keeps the registry its admin space reads counts the group it joined on the
/// host's sockets as a transport of the registry, its one link labelled UDP, as upstream opens a
/// multicast transport of one link (`io/zenoh-transport/src/multicast/transport.rs` @
/// `.multicast_transport_stats(config.link.link.get_dst().to_string());`). The CONTROL is the
/// same peer listening in no group, which counts no transport. Turned red by a join whose group
/// the registry does not hold (`EngineState::join_group`, `Session::stats_registry`) or a group
/// transport that tells no address its datagrams leave from (`GroupTransport::source_addr`).
/// The CONTROL listens, so the test runs where the build listens.
#[cfg(all(
    target_os = "linux",
    feature = "listen",
    feature = "transport-stats",
    feature = "admin-space"
))]
#[test]
fn a_peer_counts_the_group_it_joined_in_its_registry() {
    use wz_session_core::stats_registry::MetricsQuery;

    let policy = SessionPolicy::defaults();
    let open = |tune: &dyn Fn(&mut crate::tests::Stated)| {
        let mut config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                stats: Some(crate::SessionStats {
                    filters: Default::default(),
                    registry: true,
                }),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(1),
                ..asks
            });
        tune(&mut config);
        let links = host_links([0, 0, 0, 0], host::TcpDial::DEFAULT)
            .waited_by_owner()
            .with_groups(HostGroups::<host::UdpSocket>::of_policy(&policy))
            .closed()
            .drawing();
        Engine::open_stated_under(links, host::Clock, host::Entropy, config, policy)
            .expect("the peer opens")
    };
    // The registry's open transports, and its open links of UDP, as its document counts them.
    let counted = |engine: &Engine| -> (String, Option<String>) {
        let mut doc = String::new();
        engine
            .stats_registry()
            .expect("the registry is kept")
            .reported_as("a1b2", WhatAmI::Peer, "v1")
            .encode_metrics(&mut doc, MetricsQuery::default());
        let gauge = |name: &str, label: &str| {
            doc.lines()
                .filter(|line| line.starts_with(name) && line.contains(label))
                .find_map(|line| line.rsplit(' ').next().map(String::from))
        };
        (
            gauge("zenoh_transports_opened{", "")
                .unwrap_or_else(|| panic!("no transports gauge:\n{doc}")),
            gauge("zenoh_links_opened{", "protocol=\"udp\""),
        )
    };

    // A peer with nothing to open is refused; this one listens, which opens no transport.
    let alone = open(&|config| config.set_listen(vec!["tcp/127.0.0.1:0".to_owned()]));
    let none = counted(&alone);
    wz_capi_port::SessionDrive::close(&*alone);
    assert_eq!(none, (String::from("0"), None), "CONTROL: in no group");

    let member = open(&|config| {
        config.groups = vec![GroupJoin {
            endpoint: "udp/224.0.0.1:0#iface=lo".to_owned(),
            profile: profile(),
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        }];
    });
    let joined = counted(&member);
    wz_capi_port::SessionDrive::close(&*member);
    assert_eq!(joined, (String::from("1"), Some(String::from("1"))));
}

/// A group in memory that names the addresses its datagrams go to and leave from, so the registry
/// counts it, whose carrier a test drops and whose link a test refuses, over the clock the test
/// moves.
#[cfg(all(feature = "transport-stats", feature = "admin-space"))]
mod counted_when_lost {
    use super::*;
    use std::net::{Ipv4Addr, SocketAddr};
    use std::sync::atomic::{AtomicBool, Ordering};

    use wz_runtime_coop::group_transport::{
        GroupBuffer, GroupHalves, GroupJoiner, GroupOptions, GroupReceive, GroupSocket,
        GroupTransport, JoinedGroup, OverGroup, RxBytes, SplitGroup,
    };
    use wz_runtime_coop::udp_link::DatagramSocket;
    use wz_session_core::group_locator::GroupLocator;
    use wz_session_core::stats_registry::{MetricsQuery, StatsRegistry};
    use wz_session_core::transport_refusal::LinkOpenError;

    #[cfg(wz_links_lent)]
    use crate::tests::redial_heap::longest_taken;
    use crate::tests::redial_heap::uncounted;
    use crate::tests::sim::{SeededEntropy, Sim};

    /// How long after its loss the group is joined again, in milliseconds.
    const REJOIN_MS: u16 = 10_000;

    /// The half that sends, with what its link is refused as, where a test refuses it.
    struct Sender(Arc<AtomicBool>, Option<LinkOpenError>);

    impl GroupTransport for Sender {
        fn open(&mut self) -> bool {
            true
        }
        fn close(&mut self) {}
        fn service(&self) {}
        fn carrier_up(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
        fn send_to_group(&mut self, _datagram: &[u8]) {}
        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
        fn group_addr(&self) -> Option<SocketAddr> {
            Some(SocketAddr::from((Ipv4Addr::new(239, 7, 7, 7), 7447)))
        }
        fn source_addr(&self) -> Option<SocketAddr> {
            Some(SocketAddr::from((Ipv4Addr::new(192, 0, 2, 1), 7447)))
        }
    }

    struct Receiver(Arc<AtomicBool>);

    impl GroupReceive for Receiver {
        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
        fn failed(&self) -> bool {
            !self.0.load(Ordering::SeqCst)
        }
        fn close(&mut self) {}
    }

    /// Its link is over a socket of its own bound on the loopback, which no other reads.
    impl GroupSocket<host::UdpSocket> for Sender {
        fn open_link<O: OverGroup<host::UdpSocket>>(self, over: O) -> Result<(), LinkOpenError> {
            if let Some(refused) = self.1 {
                return Err(refused);
            }
            let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
            let socket = host::UdpSocket::bind(at).map_err(|_| LinkOpenError::Refused)?;
            let group = socket.local();
            over.stack(socket, group)
        }
    }

    impl SplitGroup for Sender {
        type Receive = Receiver;
    }

    /// Joins every group, and keeps the carrier of each join in the order they were made, the link
    /// of a join made while the second field states a refusal refused as it states. Each join
    /// reads the port the session's rows kept of the group (the third field, in the order of the
    /// joins), and a first join keeps [`GIVEN_PORT`] there, as a host gives a group of port 0.
    #[derive(Clone, Default)]
    struct InMemory(
        Arc<Mutex<Vec<Arc<AtomicBool>>>>,
        Arc<Mutex<Option<LinkOpenError>>>,
        Arc<Mutex<Vec<Option<u16>>>>,
    );

    /// The port a first join of [`InMemory`] keeps.
    const GIVEN_PORT: u16 = 40_404;

    impl<L: RxBytes> GroupJoiner<L> for InMemory {
        type Transport = Sender;

        fn join(
            &self,
            _group: &GroupLocator,
            _options: GroupOptions,
            _rx: GroupBuffer<L>,
            joined: &JoinedGroup<'_>,
        ) -> Result<GroupHalves<Sender>, LinkOpenError> {
            let carrier = uncounted(|| {
                let kept = joined
                    .port_of(wz_runtime_coop::group_transport::GroupsApart::ByNothing)
                    .expect("one group, on no other's port");
                if kept.is_none() {
                    joined.keep(GIVEN_PORT);
                }
                self.2.lock().unwrap().push(kept);
                let carrier = Arc::new(AtomicBool::new(true));
                self.0.lock().unwrap().push(Arc::clone(&carrier));
                carrier
            });
            Ok(GroupHalves {
                transport: Sender(Arc::clone(&carrier), *self.1.lock().unwrap()),
                receive: Receiver(carrier),
            })
        }
    }

    type InMemoryLinks = <<IpLinks<
        host::UdpSocket,
        host::TcpDial,
        NoDial,
        InMemory,
        crate::LinkCount,
    > as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<SeededEntropy>;

    type Member = EngineHold<Session<InMemoryLinks, crate::tests::sim::SetClock>>;

    /// A peer whose one transport is its group, joined by `joins`, keeping its registry.
    fn member(sim: &Sim, joins: &InMemory) -> Result<Member, crate::OpenError> {
        member_counting(
            sim,
            joins,
            Some(crate::SessionStats {
                filters: Default::default(),
                registry: true,
            }),
        )
    }

    /// [`member`], counting what `stats` asks for.
    fn member_counting(
        sim: &Sim,
        joins: &InMemory,
        stats: Option<crate::SessionStats>,
    ) -> Result<Member, crate::OpenError> {
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                stats,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(1),
                ..asks
            })
            .under(crate::tests::rejoined_after(usize::from(REJOIN_MS)))
            .joining(vec![GroupJoin {
                endpoint: "udp/239.7.7.7:7447#iface=lan7".to_owned(),
                profile: profile(),
                is_shm: false,
                declarations: GroupDeclarations::Entities,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                loopback: None,
            }]);
        let links: InMemoryLinks = host_links([0, 0, 0, 0], host::TcpDial::DEFAULT)
            .waited_by_owner()
            .with_groups(joins.clone())
            .closed()
            .drawing();
        Session::open_stated_under(
            links,
            sim.clock(),
            sim.entropy(),
            config,
            SessionPolicy::defaults(),
        )
    }

    /// A join whose link is refused after the stack joined the group refuses the open by the
    /// group's row, with why, and lets go of both halves of the stack's join. The CONTROL is the
    /// same open whose link is not refused, which holds both. Turned red by a refused join kept in
    /// the group's row (`GroupFaces::join_group`), or refused as anything but the group's link.
    #[test]
    fn a_join_whose_link_is_refused_lets_the_stacks_join_go() {
        let refusing = InMemory::default();
        *refusing.1.lock().unwrap() = Some(LinkOpenError::NoMemory);
        let Err(crate::OpenError::Group(refused)) = member(&Sim::new(0x5eed_9058), &refusing)
        else {
            panic!("the open is refused by its group");
        };
        assert_eq!(refused.endpoint, crate::EndpointAt::Group(0), "{refused}");
        assert_eq!(refused.why, crate::Refusal::Link(LinkOpenError::NoMemory));
        let holders = |joins: &InMemory| {
            let joins = joins.0.lock().unwrap();
            joins.iter().map(Arc::strong_count).collect::<Vec<_>>()
        };
        assert_eq!(holders(&refusing), [1], "joined once, and no half is held");

        let joins = InMemory::default();
        let held = member(&Sim::new(0x5eed_9058), &joins).expect("CONTROL: the member joins");
        assert!(holders(&joins)[0] > 1, "CONTROL: a join held is held here");
        wz_capi_port::SessionDrive::close(&*held);
    }

    /// A group lost and joined again takes no buffer of the heap: its frames are written in the ring
    /// the open laid out for its link, which the join before gave back, as a link dialled again
    /// writes in its own. A build whose links keep a cookie's key or a chain of extensions on the
    /// heap takes those few bytes for each link, so a block is told from a buffer by its length. The
    /// CONTROL is that the group was joined a second time while the count ran. Turned red by a join
    /// that makes a buffer, a link's record or a member table of its own. The session keeps no
    /// registry, which makes a partition for each transport.
    #[cfg(wz_links_lent)]
    #[test]
    fn a_group_joined_again_takes_no_buffer_of_the_heap() {
        let sim = Sim::new(0x5eed_9059);
        let joins = InMemory::default();
        let member = member_counting(&sim, &joins, None).expect("the member joins in memory");
        let step = || {
            uncounted(|| sim.advance_ms(50));
            wz_capi_port::SessionDrive::step_once(&*member, 0).expect("the session goes on");
        };
        step();
        assert_eq!(joins.0.lock().unwrap().len(), 1, "CONTROL: joined once");
        joins.0.lock().unwrap()[0].store(false, Ordering::SeqCst);
        let longest = longest_taken(|| {
            for _ in 0..4 {
                step();
            }
        });
        assert_eq!(joins.0.lock().unwrap().len(), 2, "CONTROL: joined again");
        assert!(
            longest < 64,
            "the join made again takes {longest} bytes in one"
        );
        wz_capi_port::SessionDrive::close(&*member);
    }

    /// A group lost and joined again is handed the port its first join kept in the session's row
    /// of the group, and the first join is handed none; a build whose joiners keep no port
    /// (no `group-port-kept`, no program's transport) hands each join none. The CONTROL is that
    /// the group was joined a second time. Turned red by a row that keeps no port (`Groups::joined_at`), a join handed
    /// another row's port or none, or a keep the first join's port is not read back from.
    #[test]
    fn a_group_joined_again_is_handed_the_port_its_row_kept() {
        let sim = Sim::new(0x5eed_905a);
        let joins = InMemory::default();
        let member = member_counting(&sim, &joins, None).expect("the member joins in memory");
        let step = || {
            sim.advance_ms(50);
            wz_capi_port::SessionDrive::step_once(&*member, 0).expect("the session goes on");
        };
        step();
        assert_eq!(
            *joins.2.lock().unwrap(),
            [None],
            "the first join finds none"
        );
        joins.0.lock().unwrap()[0].store(false, Ordering::SeqCst);
        for _ in 0..4 {
            step();
        }
        assert_eq!(joins.0.lock().unwrap().len(), 2, "CONTROL: joined again");
        // A build whose joiners keep no port holds none in its rows, and hands each join none.
        let again =
            cfg!(any(feature = "group-port-kept", feature = "app-transport")).then_some(GIVEN_PORT);
        assert_eq!(
            *joins.2.lock().unwrap(),
            [None, again],
            "the join again is handed the port the first kept"
        );
        wz_capi_port::SessionDrive::close(&*member);
    }

    /// The transports `registry` counts as open, and whether it keeps one marked disconnected.
    fn counted(registry: StatsRegistry) -> (String, bool) {
        let mut doc = String::new();
        registry
            .reported_as("a1b2", WhatAmI::Peer, "v1")
            .encode_metrics(
                &mut doc,
                MetricsQuery {
                    disconnected: true,
                    ..MetricsQuery::default()
                },
            );
        let open = doc
            .lines()
            .filter(|line| line.starts_with("zenoh_transports_opened{"))
            .find_map(|line| line.rsplit(' ').next().map(String::from))
            .unwrap_or_else(|| panic!("no transports gauge:\n{doc}"));
        (open, doc.contains(r#"disconnected="true""#))
    }

    /// A lost group is no open transport of the registry from the read of its end until the group
    /// is joined again, however often the registry is read meanwhile, and is one again after. The
    /// join made at once on the loss is refused here, so the group is joined again at its own wait.
    /// The CONTROLs are the group counted while it is up, and the lost join kept marked disconnected,
    /// which says its end was read. Turned red by a read of the registry that takes the counts of
    /// an ended join its row still holds (`Session::stats_registry`), which registers it again.
    #[test]
    fn a_lost_group_is_no_open_transport_until_it_is_joined_again() {
        let sim = Sim::new(0x5eed_9057);
        let joins = InMemory::default();
        let member = member(&sim, &joins).expect("the member joins the group in memory");
        let read = || counted(member.stats_registry().expect("the registry is kept"));
        let step = |ms: u64| {
            for _ in 0..4 {
                sim.advance_ms(ms);
                wz_capi_port::SessionDrive::step_once(&*member, 0).expect("the session goes on");
            }
        };
        step(50);
        assert_eq!(read(), (String::from("1"), false), "CONTROL: the group up");

        *joins.1.lock().unwrap() = Some(LinkOpenError::Refused);
        joins.0.lock().unwrap()[0].store(false, Ordering::SeqCst);
        step(50);
        for nth in ["first", "second"] {
            assert_eq!(
                read(),
                (String::from("0"), true),
                "the {nth} read after the loss"
            );
        }
        assert_eq!(joins.0.lock().unwrap().len(), 2, "tried at once, refused");

        *joins.1.lock().unwrap() = None;
        step(u64::from(REJOIN_MS) / 2);
        assert_eq!(joins.0.lock().unwrap().len(), 3, "joined again");
        assert_eq!(read().0, "1", "the group joined again is counted");
        wz_capi_port::SessionDrive::close(&*member);
    }
}

/// A write filter of `session` on `keyexpr`, which opens once a peer's subscriber to it is
/// known to the session: the event after which a put of the session on it is sent to that peer.
fn subscriber_filter(session: &Engine, keyexpr: &str) -> wz_capi_port::FilterId {
    session
        .declare_write_filter(
            FilterPlane::Subscribers,
            keyexpr,
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares a filter")
        .id
}

/// Two sessions of this host join one group on the host's sockets, learn each other by their
/// JOINs, and a put of the first reaches the second's subscriber over the group. Closing the
/// second tells the group it leaves, which the first hears before any lease runs out.
#[cfg(feature = "threads")]
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn two_members_on_the_hosts_sockets_learn_each_other_and_a_put_crosses_the_group() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            two_members_on_the_hosts_sockets_learn_each_other_and_a_put_crosses_the_group
        ),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // A port no other group of this host is on: the members share it, the group's port.
    let port = UdpSocket::bind("0.0.0.0:0")
        .and_then(|probe| probe.local_addr())
        .expect("a free port")
        .port();
    let endpoint = format!("udp/239.255.77.12:{port}#iface=lo");
    // Each member hears the other on this one host: the loopback a build lets a session select,
    // the host's own setting otherwise (on, on the hosts that run the test).
    let mut policy = SessionPolicy::defaults();
    let _ = policy.select_multicast_loopback(MulticastLoopback::On);
    let first = open_member(1, &endpoint, policy);
    let second = open_member(2, &endpoint, policy);
    SessionDrive::start_read_task(&*first).expect("the first's read task starts");
    SessionDrive::start_read_task(&*second).expect("the second's read task starts");
    until("each member to list the other", || {
        first.group_member_zids() == [vec![2u8; 4]] && second.group_member_zids() == [vec![1u8; 4]]
    });

    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = Arc::clone(&heard);
    second
        .declare_entity_on_wire(
            "demo/host-group/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                let into = Arc::clone(&into);
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                })
            }),
        )
        .expect("a session with ids left declares");
    let filter = subscriber_filter(&first, "demo/host-group/a");
    until("the second's subscriber to open the first's filter", || {
        !first.write_filter_active(filter)
    });
    // A put dropped for a step of the member's read task holding the group's conduit is put again.
    until("the put to be sent", || {
        match first.publish_on_wire_all(
            "demo/host-group/a",
            &WireKey::literal(),
            b"over-the-hosts-group",
            &PublishOptions::put().with_locality(Locality::Remote),
        ) {
            Ok(_) => true,
            Err(wz_capi_port::FanoutError::HeldConduit) => false,
            Err(other) => panic!("a put the group carries: {other:?}"),
        }
    });
    until("the put of the first to reach the second", || {
        heard
            .lock()
            .unwrap()
            .iter()
            .any(|payload| payload == b"over-the-hosts-group")
    });
    first.undeclare_write_filter(filter);

    SessionDrive::close(&*second);
    until("the first member to lose the second", || {
        first.group_member_zids().is_empty()
    });
    SessionDrive::close(&*first);
}

/// A get one member asks of the host's group is answered by the other's queryable and ended by its
/// Final, which a build whose every send ends in its call sends with no row of it kept. A reply
/// whose schema is past the protocol's `u8` length comes as the Err in its place where the member
/// answers one so (`unwritable-reply` = `answer-err`), the Final after it. The CONTROL is the reply
/// with a schema of that length, which comes whole. The gets' timeout is past the wait for their
/// end, so it ends none of them. Turned red by a Final or an Err in a reply's place not sent on the
/// group (`GroupTx::final_taken`, `GroupTx::reply`).
#[cfg(all(feature = "threads", feature = "query", feature = "queryable"))]
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn a_get_on_the_hosts_group_is_answered_and_ended_by_the_other_member() {
    use wz_capi_port::ReplyCallback;
    use wz_session_core::policy::UnwritableReply;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::query_sink::AnswerParts;
    use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
    use wz_session_core::reply_stage::ReplyParts;

    /// What a get was handed, its callback gone when it is over.
    type Got = Arc<Mutex<Vec<(ReplyKind, Vec<u8>)>>>;

    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_get_on_the_hosts_group_is_answered_and_ended_by_the_other_member),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let port = UdpSocket::bind("0.0.0.0:0")
        .and_then(|probe| probe.local_addr())
        .expect("a free port")
        .port();
    // Pinned, as a build of zenoh-pico's domain joins no group whose endpoint names no interface.
    let endpoint = format!("udp/239.255.77.17:{port}#iface=lo");
    let mut policy = SessionPolicy::defaults();
    let _ = policy.select_multicast_loopback(MulticastLoopback::On);
    let first = open_member(1, &endpoint, policy);
    policy
        .select_unwritable_reply(UnwritableReply::AnswerErr)
        .expect("policy-selection keeps every value in the test build's domain");
    let second = open_member(2, &endpoint, policy);
    SessionDrive::start_read_task(&*first).expect("the first's read task starts");
    SessionDrive::start_read_task(&*second).expect("the second's read task starts");
    for (keyexpr, schema) in [("demo/host-group/fits", 255), ("demo/host-group/past", 256)] {
        let schema = "s".repeat(schema);
        second
            .declare_entity_on_wire(
                keyexpr,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    crate::tests::answering(&second, move |query, out| {
                        out.send(AnswerParts::keyed_encoded_parts(
                            query.keyexpr,
                            b"answer",
                            (5 << 1) | 1,
                            Some(&schema),
                        ))
                        .expect("a reply on the query's own key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
    }
    until("each member to list the other", || {
        first.group_member_zids() == [vec![2u8; 4]] && second.group_member_zids() == [vec![1u8; 4]]
    });
    let answer_to = |keyexpr: &str| {
        let got = Got::default();
        let into = Arc::clone(&got);
        let mut opts = QueryOptions::get();
        opts.allowed_destination = Locality::Remote;
        opts.timeout_ms = 60_000;
        let issued = first.issue_get(
            &wz_capi_port::GetOrder::plain(
                keyexpr,
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(opts.ask()),
            ),
            None,
            ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                into.lock()
                    .unwrap()
                    .push((view.kind, view.payload.to_vec()));
            }),
        );
        assert_eq!(issued, Ok(1), "one leg: the group");
        until("the get to end", || Arc::strong_count(&got) == 1);
        let replies = std::mem::take(&mut *got.lock().unwrap());
        replies
    };
    assert_eq!(
        answer_to("demo/host-group/fits"),
        [(ReplyKind::Put, b"answer".to_vec())],
        "CONTROL: a schema the wire carries"
    );
    assert_eq!(
        answer_to("demo/host-group/past"),
        [(ReplyKind::Err, ReplyParts::UNWRITABLE_PAYLOAD.to_vec())],
        "the Err in the reply's place"
    );
    SessionDrive::close(&*second);
    SessionDrive::close(&*first);
}

/// A subscriber a member declares is announced on the host's group, as zenoh-pico declares its
/// entities over a multicast transport (`GroupDeclarations::Entities`), and retracted from it when
/// it is undeclared: the other member's write filter, which counts what its peers declared, opens
/// on the announcement and shuts on the retraction. The CONTROL is the filter before any
/// declaration. Turned red by a retraction the groups are not told (`Replays::retract`'s groups),
/// which leaves the filter open, or by an announcement they are not told
/// (`Replays::announce`), which never opens it.
#[cfg(feature = "threads")]
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn a_members_subscriber_is_announced_on_the_hosts_group_and_retracted_from_it() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_members_subscriber_is_announced_on_the_hosts_group_and_retracted_from_it),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let port = UdpSocket::bind("0.0.0.0:0")
        .and_then(|probe| probe.local_addr())
        .expect("a free port")
        .port();
    let endpoint = format!("udp/239.255.77.15:{port}#iface=lo");
    let mut policy = SessionPolicy::defaults();
    let _ = policy.select_multicast_loopback(MulticastLoopback::On);
    let first = open_member(1, &endpoint, policy);
    let second = open_member(2, &endpoint, policy);
    SessionDrive::start_read_task(&*first).expect("the first's read task starts");
    SessionDrive::start_read_task(&*second).expect("the second's read task starts");
    until("each member to list the other", || {
        first.group_member_zids() == [vec![2u8; 4]] && second.group_member_zids() == [vec![1u8; 4]]
    });

    let filter = subscriber_filter(&first, "demo/host-group/x");
    assert!(
        first.write_filter_active(filter),
        "CONTROL: no member holds a subscriber yet"
    );
    let subscriber = second
        .declare_entity_on_wire(
            "demo/host-group/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("a session with ids left declares")
        .id;
    until("the announcement to open the first's filter", || {
        !first.write_filter_active(filter)
    });
    second.undeclare_entity(subscriber);
    until("the retraction to shut the first's filter", || {
        first.write_filter_active(filter)
    });
    first.undeclare_write_filter(filter);
    SessionDrive::close(&*second);
    SessionDrive::close(&*first);
}

/// What one session's subscriber on `demo/same-port/**` heard.
#[cfg(all(feature = "threads", feature = "group-shared-port"))]
type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

/// Two groups on one port no other group of this host is on, on the interface the host's tests
/// name (`WZ_TEST_GROUP_IFACE`), the loopback otherwise.
#[cfg(all(feature = "threads", feature = "group-shared-port"))]
fn groups_on_one_port() -> (String, String) {
    let port = UdpSocket::bind("0.0.0.0:0")
        .and_then(|probe| probe.local_addr())
        .expect("a free port")
        .port();
    let iface = std::env::var("WZ_TEST_GROUP_IFACE").unwrap_or_else(|_| "lo".to_owned());
    (
        format!("udp/239.255.77.51:{port}#iface={iface}"),
        format!("udp/239.255.77.52:{port}#iface={iface}"),
    )
}

/// The members `engine` lists, in order.
#[cfg(all(feature = "threads", feature = "group-shared-port"))]
fn sorted_members(engine: &Engine) -> Vec<Vec<u8>> {
    let mut zids = engine.group_member_zids();
    zids.sort();
    zids
}

/// A subscriber of `engine` on `demo/same-port/**`, and what it hears.
#[cfg(all(feature = "threads", feature = "group-shared-port"))]
fn subscribe_same_port(engine: &Engine) -> Heard {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            "demo/same-port/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("a session with ids left declares");
    heard
}

/// A put of `engine` on `key`, made once a member's subscriber opened its filter, the event that
/// makes it valid: a put the filter lets out goes to every group the session is in.
#[cfg(all(feature = "threads", feature = "group-shared-port"))]
fn put_same_port(engine: &Engine, key: &str, payload: &[u8]) {
    let filter = subscriber_filter(engine, key);
    until("a member's subscriber to open the put's filter", || {
        !engine.write_filter_active(filter)
    });
    engine
        .publish_on_wire_all(
            key,
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the groups carry");
    engine.undeclare_write_filter(filter);
}

/// Whether `heard` holds `payload`.
#[cfg(all(feature = "threads", feature = "group-shared-port"))]
fn holds(heard: &Heard, payload: &[u8]) -> bool {
    heard.lock().unwrap().iter().any(|p| p == payload)
}

/// Test 3 of the session-groups design over the host's sockets: a session in two groups on ONE
/// port, beside a member of each, exchanges with each and carries nothing between them, each of
/// its links keeping its own group's datagrams by the address they were sent to. The open admits
/// the two groups because these links tell them apart (`HostGroups::groups_apart`). Red
/// when a link reads the other group's datagrams, which the host hands it (Linux), or when the open
/// refuses links that tell groups apart. Its CONTROL is the next test.
#[cfg(all(feature = "threads", feature = "group-shared-port"))]
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn a_session_in_two_groups_on_one_port_reads_each_groups_datagrams_alone() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_session_in_two_groups_on_one_port_reads_each_groups_datagrams_alone),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (first, second) = groups_on_one_port();
    let mut policy = SessionPolicy::defaults();
    let _ = policy.select_multicast_loopback(MulticastLoopback::On);
    let both = open_member_with(1, &first, policy, |config| {
        let mut second_join = config.groups[0].clone();
        second_join.endpoint = second.clone();
        config.groups.push(second_join);
    });
    let in_first = open_member(2, &first, policy);
    let in_second = open_member(3, &second, policy);
    for engine in [&both, &in_first, &in_second] {
        SessionDrive::start_read_task(&**engine).expect("the read task starts");
    }
    until("each session to list the members of its groups", || {
        sorted_members(&both) == [vec![2u8; 4], vec![3u8; 4]]
            && sorted_members(&in_first) == [vec![1u8; 4]]
            && sorted_members(&in_second) == [vec![1u8; 4]]
    });
    let (at_both, at_first, at_second) = (
        subscribe_same_port(&both),
        subscribe_same_port(&in_first),
        subscribe_same_port(&in_second),
    );
    put_same_port(&both, "demo/same-port/both", b"from-both");
    put_same_port(&in_first, "demo/same-port/first", b"from-first");
    put_same_port(&in_second, "demo/same-port/second", b"from-second");
    until("each put to reach the members of its group", || {
        holds(&at_first, b"from-both")
            && holds(&at_second, b"from-both")
            && holds(&at_both, b"from-first")
            && holds(&at_both, b"from-second")
    });
    assert!(
        !holds(&at_first, b"from-second"),
        "the first group's member read the second's"
    );
    assert!(
        !holds(&at_second, b"from-first"),
        "the second group's member read the first's"
    );
    assert_eq!(
        sorted_members(&in_first),
        [vec![1u8; 4]],
        "the first lists no member of the second"
    );
    assert_eq!(
        sorted_members(&in_second),
        [vec![1u8; 4]],
        "the second lists no member of the first"
    );
    for engine in [&in_second, &in_first, &both] {
        SessionDrive::close(&**engine);
    }
}

/// The CONTROL of the test above: the same port, groups and members, with the session in the first
/// group alone. It and the first group's member learn each other and a put crosses both ways, so
/// this host carries a group on that port and the harness reaches a verdict; it asserts nothing of
/// the second group. Turned red by a host or harness that carries no group, which would leave a
/// red of the test above saying nothing of the split by destination.
#[cfg(all(feature = "threads", feature = "group-shared-port"))]
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn control_a_session_in_one_group_on_the_shared_port_exchanges_with_its_member() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(control_a_session_in_one_group_on_the_shared_port_exchanges_with_its_member),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (first, second) = groups_on_one_port();
    let mut policy = SessionPolicy::defaults();
    let _ = policy.select_multicast_loopback(MulticastLoopback::On);
    let alone = open_member(1, &first, policy);
    let in_first = open_member(2, &first, policy);
    let in_second = open_member(3, &second, policy);
    for engine in [&alone, &in_first, &in_second] {
        SessionDrive::start_read_task(&**engine).expect("the read task starts");
    }
    until(
        "the session and the first group's member to list each other",
        || {
            sorted_members(&alone).contains(&vec![2u8; 4])
                && sorted_members(&in_first).contains(&vec![1u8; 4])
        },
    );
    let (at_alone, at_first) = (subscribe_same_port(&alone), subscribe_same_port(&in_first));
    put_same_port(&alone, "demo/same-port/alone", b"from-alone");
    put_same_port(&in_first, "demo/same-port/first", b"from-first");
    until("each put to reach the other", || {
        holds(&at_first, b"from-alone") && holds(&at_alone, b"from-first")
    });
    for engine in [&in_second, &in_first, &alone] {
        SessionDrive::close(&**engine);
    }
}

/// A session in two groups, each pinned to an interface of its own, sends to each group on that
/// interface and hears it there alone. Two sessions join the first group on the loopback and the
/// second on the other device, two join the same groups on the interfaces the other way round: each
/// lists the one that joined as it did, and hears that one's put once for each group. The absence is
/// read past a put of its own pair, which the host queued behind the other pair's on the same
/// sockets. The CONTROL is that put, heard on both groups. A group on an interface the host has not
/// is refused at the open. Turned red by a group sent to or joined on the system's interface, or by
/// a socket that keeps a datagram of its group which another interface brought.
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn each_group_of_a_session_is_sent_and_heard_on_its_own_interface_alone() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(each_group_of_a_session_is_sent_and_heard_on_its_own_interface_alone),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    groups_keep_to_their_interfaces(["239.255.77.61", "239.255.77.62"], ["lo", "wzhost0"]);
    one_group_is_heard_on_each_of_two_interfaces("239.255.77.64", ["lo", "wzhost0"]);

    let mut policy = SessionPolicy::defaults();
    let _ = policy.select_multicast_loopback(MulticastLoopback::On);
    let config = member_config_of(5, "udp/239.255.77.63:0#iface=wzabsentif0");
    assert!(
        Engine::open_stated_under(
            member_links(&policy),
            host::Clock,
            host::Entropy,
            config,
            policy
        )
        .is_err(),
        "a group on an interface the host has not is refused at the open"
    );
}

/// The same of IPv6 groups, which the host hands every socket that joined the group's address,
/// whichever interface brought the datagram (Linux, `inet6_mc_check`): the two devices of the
/// network each carry multicast of the family. Turned red by a link that reads its joined socket
/// without the interface each datagram arrived on.
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn each_ipv6_group_of_a_session_is_heard_on_its_own_interface_alone() {
    if enter_network(
        "scouting-interfaces",
        &libtest_name!(each_ipv6_group_of_a_session_is_heard_on_its_own_interface_alone),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    groups_keep_to_their_interfaces(
        ["[ff05::7a:7761]", "[ff05::7a:7762]"],
        ["wzhost0", "wzbare0"],
    );
    one_group_is_heard_on_each_of_two_interfaces("[ff05::7a:7764]", ["wzhost0", "wzbare0"]);
}

/// A session of `member` in each of `endpoints`, its read task running, whose sockets loop back.
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
fn member_of_each(member: u8, endpoints: &[String]) -> EngineHold<Engine> {
    let mut policy = SessionPolicy::defaults();
    let _ = policy.select_multicast_loopback(MulticastLoopback::On);
    let [first, others @ ..] = endpoints else {
        panic!("a session of no group");
    };
    let engine = open_member_with(member, first, policy, |config| {
        for (after, endpoint) in others.iter().enumerate() {
            let join = GroupJoin {
                endpoint: endpoint.clone(),
                slot: wz_session_core::link_restriction::LinkSlot::group(after + 1),
                ..config.groups[0].clone()
            };
            config.groups.push(join);
        }
    });
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    engine
}

/// One session joins `group` on one port on each of `devices`, and a member stands on each device
/// alone: the session lists each member in one of its groups and hears each one's put once, and
/// neither member lists the other. The puts are read past a second of each, behind the first on the
/// same sockets.
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
fn one_group_is_heard_on_each_of_two_interfaces(group: &str, devices: [&str; 2]) {
    let port = free_port();
    let on = devices.map(|device| format!("udp/{group}:{port}#iface={device}"));
    let both = member_of_each(1, &on);
    let alone = [member_of_each(2, &on[..1]), member_of_each(3, &on[1..])];
    let sorted = |engine: &Engine| {
        let mut zids = engine.group_member_zids();
        zids.sort();
        zids
    };
    until("the session to list the member on each device", || {
        sorted(&both) == [vec![2u8; 4], vec![3u8; 4]]
            && alone.iter().all(|member| sorted(member) == [vec![1u8; 4]])
    });
    for member in [2u8, 3] {
        assert_eq!(both.groups_holding(&[member; 4]), 1, "member {member}");
    }
    let heard = subscribe_on_groups(&both);
    for (member, payloads) in alone.iter().zip([[b"on-0", b"at-0"], [b"on-1", b"at-1"]]) {
        for payload in payloads {
            put_on_groups(member, payload);
        }
        until("the member's second put", || {
            heard
                .lock()
                .unwrap()
                .iter()
                .any(|heard| heard == payloads[1])
        });
        let heard = heard.lock().unwrap();
        for payload in payloads {
            assert_eq!(
                heard.iter().filter(|heard| *heard == payload).count(),
                1,
                "a put heard by the group of another interface: {heard:?}"
            );
        }
    }
    for engine in alone.iter().chain([&both]) {
        SessionDrive::close(&**engine);
    }
}

/// Two pairs of sessions in the two `groups`, one pair on `devices` in their order and one on them
/// the other way round: each hears its own pair alone, on both groups, the two groups on a port
/// each and then on one they share.
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
fn groups_keep_to_their_interfaces(groups: [&str; 2], devices: [&str; 2]) {
    let [first_port, second_port, shared] = [(); 3].map(|()| free_port());
    for ports in [[first_port, second_port], [shared; 2]] {
        groups_on_ports_keep_to_their_interfaces(groups, ports, devices);
    }
}

/// [`groups_keep_to_their_interfaces`], each group on its port of `ports`.
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
fn groups_on_ports_keep_to_their_interfaces(
    groups: [&str; 2],
    [first_port, second_port]: [u16; 2],
    devices: [&str; 2],
) {
    let on = |first: &str, second: &str| {
        [
            format!("udp/{}:{first_port}#iface={first}", groups[0]),
            format!("udp/{}:{second_port}#iface={second}", groups[1]),
        ]
    };
    let (straight, crossed) = (on(devices[0], devices[1]), on(devices[1], devices[0]));
    let sessions = [
        member_of_each(1, &straight),
        member_of_each(2, &straight),
        member_of_each(3, &crossed),
        member_of_each(4, &crossed),
    ];
    let [straight_put, straight_hears, crossed_put, crossed_hears] = &sessions;
    let listed = |engine: &Engine, member: u8| {
        engine.group_member_zids().contains(&vec![member; 4])
            && engine.groups_holding(&[member; 4]) == 2
    };
    until("each session to hear its pair in both groups", || {
        listed(straight_put, 2)
            && listed(straight_hears, 1)
            && listed(crossed_put, 4)
            && listed(crossed_hears, 3)
    });
    let heard = [straight_hears, crossed_hears].map(|engine| subscribe_on_groups(engine));
    let hears = |heard: &GroupHeard, payload: &[u8]| {
        let heard = heard.lock().unwrap();
        heard.iter().filter(|heard| *heard == payload).count()
    };
    put_on_groups(straight_put, b"straight");
    until("the straight pair's put on both groups", || {
        hears(&heard[0], b"straight") == 2
    });
    put_on_groups(crossed_put, b"crossed");
    until("the crossed pair's put on both groups", || {
        hears(&heard[1], b"crossed") == 2
    });
    put_on_groups(straight_put, b"after");
    until("a put of the straight pair after it", || {
        hears(&heard[0], b"after") == 2
    });
    assert_eq!(
        hears(&heard[1], b"straight"),
        0,
        "a put heard on an interface its group was not sent on"
    );
    assert_eq!(
        hears(&heard[0], b"crossed"),
        0,
        "a put heard on an interface its group was not sent on"
    );
    let mut members = [1u8, 2, 3, 4]
        .iter()
        .zip(&sessions)
        .map(|(own, engine)| (*own, engine.group_member_zids()))
        .collect::<Vec<_>>();
    members.sort();
    assert_eq!(
        members,
        [(1u8, 2u8), (2, 1), (3, 4), (4, 3)].map(|(own, pair)| (own, vec![vec![pair; 4]])),
        "a session heard on an interface its group was not joined on"
    );
    for engine in &sessions {
        SessionDrive::close(&**engine);
    }
}

/// What a subscriber on `demo/interfaces` heard.
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
type GroupHeard = Arc<Mutex<Vec<Vec<u8>>>>;

/// A subscriber of `engine` on `demo/interfaces`, and what it hears.
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
fn subscribe_on_groups(engine: &Engine) -> GroupHeard {
    let heard = GroupHeard::default();
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            "demo/interfaces",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("a session with ids left declares");
    heard
}

/// A put of `engine` on `demo/interfaces`, for its peers alone.
#[cfg(all(
    feature = "threads",
    feature = "multicast-beside-unicast",
    target_os = "linux"
))]
fn put_on_groups(engine: &Engine, payload: &[u8]) {
    engine
        .publish_on_wire_all(
            "demo/interfaces",
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the groups carry");
}

/// The same two members in the form of one thread, each opened, called and read on a thread of its
/// own ([`OwnThread`]): their own reads beacon and take the JOINs, a put of the first reaches the
/// second's subscriber over the group, and the second, closed, tells the group it leaves.
#[cfg(not(feature = "threads"))]
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn two_members_of_one_thread_on_the_hosts_sockets_learn_each_other() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(two_members_of_one_thread_on_the_hosts_sockets_learn_each_other),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let port = UdpSocket::bind("0.0.0.0:0")
        .and_then(|probe| probe.local_addr())
        .expect("a free port")
        .port();
    let endpoint = format!("udp/239.255.77.13:{port}#iface=lo");
    let mut policy = SessionPolicy::defaults();
    let _ = policy.select_multicast_loopback(MulticastLoopback::On);
    let member = |id: u8| {
        let endpoint = endpoint.clone();
        OwnThread::open(move || open_member(id, &endpoint, policy))
    };
    let first = member(1);
    let second = member(2);
    until("each member to list the other", || {
        first.call(|engine| engine.group_member_zids()) == [vec![2u8; 4]]
            && second.call(|engine| engine.group_member_zids()) == [vec![1u8; 4]]
    });

    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = Arc::clone(&heard);
    second.call(move |engine| {
        engine
            .declare_entity_on_wire(
                "demo/host-group/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload.to_vec());
                    }),
                ),
            )
            .expect("a session with ids left declares");
    });
    let filter = first.call(|engine| subscriber_filter(engine, "demo/host-group/a"));
    until("the second's subscriber to open the first's filter", || {
        !first.call(move |engine| engine.write_filter_active(filter))
    });
    first.call(move |engine| {
        engine
            .publish_on_wire_all(
                "demo/host-group/a",
                &WireKey::literal(),
                b"over-the-hosts-group",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the group carries");
        engine.undeclare_write_filter(filter);
    });
    until("the put of the first to reach the second", || {
        heard
            .lock()
            .unwrap()
            .iter()
            .any(|payload| payload == b"over-the-hosts-group")
    });

    drop(second);
    until("the first member to lose the second", || {
        first.call(|engine| engine.group_member_zids()).is_empty()
    });
}

/// [`a_members_subscriber_is_announced_on_the_hosts_group_and_retracted_from_it`] in the form of
/// one thread, each member opened, called and read on a thread of its own ([`OwnThread`]): the form
/// that tells each change as it is made, keeping nothing of what a peer was told. The CONTROL is
/// the filter before any declaration. Turned red by a retraction the groups are not told
/// (`Replays::retract`'s groups), which leaves the filter open.
#[cfg(not(feature = "threads"))]
#[test]
#[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
fn a_members_subscriber_is_announced_on_the_hosts_group_and_retracted_from_it_on_one_thread() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            a_members_subscriber_is_announced_on_the_hosts_group_and_retracted_from_it_on_one_thread
        ),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let port = UdpSocket::bind("0.0.0.0:0")
        .and_then(|probe| probe.local_addr())
        .expect("a free port")
        .port();
    let endpoint = format!("udp/239.255.77.16:{port}#iface=lo");
    let mut policy = SessionPolicy::defaults();
    let _ = policy.select_multicast_loopback(MulticastLoopback::On);
    let member = |id: u8| {
        let endpoint = endpoint.clone();
        OwnThread::open(move || open_member(id, &endpoint, policy))
    };
    let first = member(1);
    let second = member(2);
    until("each member to list the other", || {
        first.call(|engine| engine.group_member_zids()) == [vec![2u8; 4]]
            && second.call(|engine| engine.group_member_zids()) == [vec![1u8; 4]]
    });

    let filter = first.call(|engine| subscriber_filter(engine, "demo/host-group/x"));
    assert!(
        first.call(move |engine| engine.write_filter_active(filter)),
        "CONTROL: no member holds a subscriber yet"
    );
    let subscriber = second.call(|engine| {
        engine
            .declare_entity_on_wire(
                "demo/host-group/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares")
            .id
    });
    until("the announcement to open the first's filter", || {
        !first.call(move |engine| engine.write_filter_active(filter))
    });
    second.call(move |engine| {
        engine.undeclare_entity(subscriber);
    });
    until("the retraction to shut the first's filter", || {
        first.call(move |engine| engine.write_filter_active(filter))
    });
    first.call(move |engine| engine.undeclare_write_filter(filter));
}

/// A lone member's group's row, joined on the loopback, goes to a thread of the read team once its
/// session runs, as an up face does, so the seat turns it no more and hands out nothing the group
/// brings. Kept with the seat (the test's word, as a row whose session ended is), its owner gives
/// it back at its next turn and the seat turns it; let go, the seat gives it again. CONTROL: a
/// session with one reader gives no row, and turns its group's row itself. Turned red by a group's
/// row the seat turns where it lies (`RowWalk::gives`), an owner that keeps a row
/// that may not go to it (the group arm of `Session::own_pass`), or a seat that turns a row
/// an owner holds.
#[cfg(all(wz_owners, target_os = "linux"))]
#[test]
fn a_joined_groups_row_goes_to_an_owner_and_back_to_the_seat() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_session_core::policy::ConcurrentReads;

    let endpoint = "udp/224.0.0.1:0#iface=lo";
    let tune = |config: &mut crate::tests::Stated| config.lease_ms = 60_000;
    // A pool of the test's own: an owner of the process's that holds the row would hold the
    // faces of the tests that run beside this one.
    let pool = || {
        let pool = Box::leak(Box::new(crate::engine::owners::OwnerPool::new()));
        pool.name(core::num::NonZeroUsize::new(1))
            .expect("the build holds that many owners");
        &*pool
    };
    let alone = open_member_with(1, endpoint, SessionPolicy::defaults(), tune);
    alone.use_pool(pool());
    SessionDrive::start_read_task(&*alone).expect("the read task starts");
    until("CONTROL: the lone reader turns its group's row", || {
        alone.takes.group_row_turns.load(SeqCst) > 2
    });
    assert_eq!(
        alone.takes.faces_owned.load(SeqCst),
        0,
        "CONTROL: a session with one reader gives no row"
    );
    SessionDrive::close(&*alone);

    let mut policy = SessionPolicy::defaults();
    policy
        .select_concurrent_reads(ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    let team = open_member_with(2, endpoint, policy, tune);
    team.use_pool(pool());
    SessionDrive::start_read_task(&*team).expect("the read task starts");
    until("the group's row given to an owner", || {
        team.takes.faces_owned.load(SeqCst) >= 1
    });
    let passes = team.takes.owner_passes.load(SeqCst);
    until("the owner to turn the row", || {
        team.takes.owner_passes.load(SeqCst) > passes + 1
    });
    team.takes.groups_kept.store(true, SeqCst);
    until("the owner to give the row back", || {
        team.takes.owned_given_back.load(SeqCst) >= 1
    });
    let turns = team.takes.group_row_turns.load(SeqCst);
    until("the seat to turn the row", || {
        team.takes.group_row_turns.load(SeqCst) > turns + 1
    });
    assert_eq!(
        team.takes.faces_owned.load(SeqCst),
        1,
        "the seat keeps the row it is told to keep"
    );
    team.takes.groups_kept.store(false, SeqCst);
    until("the seat to give the row again", || {
        team.takes.faces_owned.load(SeqCst) >= 2
    });
    SessionDrive::close(&*team);
}

/// An owner whose turn of a group read to its bound turns that group again at once, whether or not
/// the wait between finds its entry ready: a receive half may hold the next datagram already, one
/// a posted receive completed with, and no wait tells of it. The set here tells of nothing, so the
/// datagrams past the bound are read only where the owner owes the group that turn. The CONTROLs
/// are the turns before any datagram and after the last, which leave the owner a wait and turn
/// the group no more. Turned red by an owner that waits out its bound on a group read to its own
/// (`Session::own_pass` not asking `GroupPump::read_to_bound`), and by one that only shortens
/// that wait and then turns what the wait found alone.
#[cfg(all(wz_owners, target_os = "linux"))]
#[test]
fn an_owner_turns_a_group_read_to_its_bound_again_whatever_its_wait_found() {
    use crate::engine::owners::{OwnedRun, PooledSession, RowOwner};
    use std::sync::atomic::Ordering::SeqCst;
    use wz_runtime_coop::session_drive::{AnySet, ReadySet, WaitOn};
    use wz_session_core::policy::ConcurrentReads;

    const BOUND: usize = wz_session_core::caps::GROUP_READS_PER_MOVE;
    const PAST: usize = 3;
    const MEMBER: usize = 0;
    // No read task was started, so the session's run of them is its first.
    const RUN: usize = 0;

    /// A set whose waits find nothing.
    struct Silent;
    impl ReadySet for Silent {
        fn hold(&self, _on: WaitOn, _key: usize, _room: bool) -> bool {
            true
        }
        fn let_go(&self, _on: WaitOn) {}
        fn wake(&self) {}
        fn wait(&self, _keys: &mut [usize], _timeout_ms: u32) -> usize {
            0
        }
    }

    let port = UdpSocket::bind("0.0.0.0:0")
        .and_then(|probe| probe.local_addr())
        .expect("a free port")
        .port();
    let mut policy = SessionPolicy::defaults();
    policy
        .select_concurrent_reads(ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    let endpoint = format!("udp/224.0.0.1:{port}#iface=lo");
    // No due of the group's own falls inside the test, so each turn is the owner's word.
    let engine = open_member_with(1, &endpoint, policy, |config| {
        config.lease_ms = 240_000;
        for group in &mut config.groups {
            group.profile.lease_ms = 240_000;
            group.profile.join_interval_ms = 60_000;
        }
    });
    let mut mine = OwnedRun {
        faces: engine.groups_to_own(),
        ..OwnedRun::default()
    };
    assert_eq!(
        mine.faces.len(),
        1,
        "the one group's row may go to an owner"
    );
    let at = mine.faces[0].at;
    PooledSession::owners(&*engine).give(at, RowOwner::new(MEMBER, RUN));
    let turns = || engine.takes.group_row_turns.load(SeqCst);
    let units = || engine.takes.group_walk_units.load(SeqCst);
    let mut pass = |came: &[usize]| {
        let pass = PooledSession::own_pass(
            &*engine,
            MEMBER,
            RUN,
            0,
            &mut mine,
            came,
            &AnySet::try_new(Silent).expect("the heap has room"),
        );
        assert!(pass.gone.none(), "the row stays the owner's");
        pass.wait_ms.expect("the session runs")
    };

    let before = turns();
    assert_ne!(
        pass(&[]),
        0,
        "CONTROL: a quiet group leaves the owner a wait"
    );
    assert_eq!(turns() - before, 1, "CONTROL: its first turn");
    assert_ne!(pass(&[]), 0);
    assert_eq!(turns() - before, 1, "CONTROL: none after it");

    let sender = UdpSocket::bind("127.0.0.1:0").expect("a sender on the loopback");
    let read = units();
    for _ in 0..BOUND + PAST {
        // A keep-alive of no member, which a step reads whole and tells nobody of.
        sender
            .send_to(&[0x04], ("224.0.0.1", port))
            .expect("a datagram to the group");
    }
    assert_eq!(pass(&[at]), 0, "read to its bound, waited for by nothing");
    assert_eq!(units() - read, BOUND);
    assert_ne!(pass(&[]), 0, "the rest read, the owner may wait");
    assert_eq!(units() - read, BOUND + PAST, "the rest read with no wait");
    let after = turns();
    assert_ne!(pass(&[]), 0);
    assert_eq!(turns(), after, "CONTROL: a drained group is turned no more");
    SessionDrive::close(&*engine);
}

/// A step bounded at nothing reads all its group holds, past the reads of one pass, in every build that
/// holds a group: it has no time to wait in the group's receive, whose run reads one datagram after
/// each wait. The CONTROLs are the step before the datagrams and the one after, which read none.
/// Turned red by a read that waits in the receive for no time (`Session::seat_wait` awaiting a group
/// with nothing left to wait), or by a step of one pass (`Session::read_what_is_there`).
#[cfg(target_os = "linux")]
#[test]
fn a_step_bounded_at_nothing_reads_all_its_group_holds() {
    use std::sync::atomic::Ordering::SeqCst;

    const HELD: usize = 2 * wz_session_core::caps::GROUP_READS_PER_MOVE + 1;

    let port = UdpSocket::bind("0.0.0.0:0")
        .and_then(|probe| probe.local_addr())
        .expect("a free port")
        .port();
    let endpoint = format!("udp/224.0.0.1:{port}#iface=lo");
    // No JOIN of the group's own falls inside the test.
    let engine = open_member_with(1, &endpoint, SessionPolicy::defaults(), |config| {
        config.lease_ms = 240_000;
        for group in &mut config.groups {
            group.profile.lease_ms = 240_000;
            group.profile.join_interval_ms = 60_000;
        }
    });
    let read_by_a_step = || {
        let before = engine.takes.group_walk_units.load(SeqCst);
        wz_capi_port::SessionDrive::step_once(&*engine, 0).expect("no read task steps a member");
        engine.takes.group_walk_units.load(SeqCst) - before
    };
    // The JOIN the open sent comes back to a socket whose group loops back what it sends.
    for _ in 0..4 {
        read_by_a_step();
    }
    assert_eq!(read_by_a_step(), 0, "CONTROL: a group that sent nothing");
    let sender = UdpSocket::bind("127.0.0.1:0").expect("a sender on the loopback");
    for _ in 0..HELD {
        // A keep-alive of no member, which a step reads whole and tells nobody of.
        sender
            .send_to(&[0x04], ("224.0.0.1", port))
            .expect("a datagram to the group");
    }
    assert_eq!(read_by_a_step(), HELD, "one step reads all of it");
    assert_eq!(read_by_a_step(), 0, "CONTROL: nothing is left");
    wz_capi_port::SessionDrive::close(&*engine);
}

/// A row's mark holds its run's low bits alone (`owners::RUN_MARKS`), so a row given to the same
/// owner as many runs later reads by its mark as the earlier run's. An owner of the earlier run
/// does not take it for its own: its compare reads the engine's run in full, and its pass, made
/// after the engine moved on, turns nothing. CONTROL: the mark alone reads the later row as the
/// earlier run's, and the owner of the later run turns it. Turned red by an owner's compare that
/// reads the mark alone (`Session::owns_now` not asking `run_over`).
#[cfg(all(wz_owners, target_os = "linux"))]
#[test]
fn a_row_given_as_many_runs_later_as_its_mark_tells_apart_is_not_the_earlier_runs() {
    use crate::engine::owners::{OwnedRun, PooledSession, RowOwner, RUN_MARKS};
    use std::sync::atomic::Ordering::SeqCst;
    use wz_runtime_coop::session_drive::{AnySet, ReadySet, WaitOn};
    use wz_session_core::policy::ConcurrentReads;

    const MEMBER: usize = 0;
    // No read task was started, so the session's run of them is its first.
    const RUN: usize = 0;
    const LATER: usize = RUN + RUN_MARKS;

    /// A set whose waits find nothing.
    struct Silent;
    impl ReadySet for Silent {
        fn hold(&self, _on: WaitOn, _key: usize, _room: bool) -> bool {
            true
        }
        fn let_go(&self, _on: WaitOn) {}
        fn wake(&self) {}
        fn wait(&self, _keys: &mut [usize], _timeout_ms: u32) -> usize {
            0
        }
    }

    let port = UdpSocket::bind("0.0.0.0:0")
        .and_then(|probe| probe.local_addr())
        .expect("a free port")
        .port();
    let mut policy = SessionPolicy::defaults();
    policy
        .select_concurrent_reads(ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    let endpoint = format!("udp/224.0.0.1:{port}#iface=lo");
    let engine = open_member_with(1, &endpoint, policy, |config| {
        config.lease_ms = 240_000;
        for group in &mut config.groups {
            group.profile.lease_ms = 240_000;
            group.profile.join_interval_ms = 60_000;
        }
    });
    let faces = engine.groups_to_own();
    assert_eq!(faces.len(), 1, "the one group's row may go to an owner");
    let at = faces[0].at;
    let owners = PooledSession::owners(&*engine);
    owners.give(at, RowOwner::new(MEMBER, RUN));
    assert!(
        engine.owns_now(at, MEMBER, RUN),
        "CONTROL: the row is the run's"
    );

    engine.move_run_to(LATER);
    owners.give(at, RowOwner::new(MEMBER, LATER));
    assert!(
        owners.owns(at, MEMBER, RUN),
        "CONTROL: the mark alone reads the later row as the earlier run's"
    );
    assert!(
        !engine.owns_now(at, MEMBER, RUN),
        "not the earlier run's row"
    );
    assert!(engine.owns_now(at, MEMBER, LATER), "the later run's row");

    let turns = || engine.takes.group_row_turns.load(SeqCst);
    let before = turns();
    let mut earlier = OwnedRun {
        faces: faces.clone(),
        ..OwnedRun::default()
    };
    let pass = PooledSession::own_pass(
        &*engine,
        MEMBER,
        RUN,
        0,
        &mut earlier,
        &[at],
        &AnySet::try_new(Silent).expect("the heap has room"),
    );
    assert!(pass.wait_ms.is_none(), "the earlier run is over");
    assert_eq!(
        turns(),
        before,
        "the row is not turned as the earlier run's"
    );
    let mut later = OwnedRun {
        faces,
        ..OwnedRun::default()
    };
    let pass = PooledSession::own_pass(
        &*engine,
        MEMBER,
        LATER,
        0,
        &mut later,
        &[at],
        &AnySet::try_new(Silent).expect("the heap has room"),
    );
    assert!(pass.wait_ms.is_some(), "CONTROL: the later run goes on");
    assert_eq!(
        turns() - before,
        1,
        "CONTROL: the later run's owner turns it"
    );
    SessionDrive::close(&*engine);
}

/// Several groups under one path: a session that joins two groups on the loopback, both bundled
/// under the path `groups`, gives both groups' rows to that path's task and none to the pool,
/// as a path of a listener's port or of dialled endpoints holds their links. CONTROL: the same
/// session with no path gives the rows to the pool. Turned red by a group's row placed with no
/// path (`PathTaskTable::place` given the group's endpoint), or a path task that takes one group of
/// its path alone.
#[cfg(all(
    wz_owners,
    target_os = "linux",
    feature = "link-tasks",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_path_holds_the_rows_of_the_several_groups_it_bundles() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_session_core::link_settings::{LinkSettings, LinkStatements, PathTasks};
    use wz_session_core::policy::ConcurrentReads;

    let endpoints = ["udp/224.0.0.1:0#iface=lo", "udp/224.0.0.2:0#iface=lo"];
    let mut policy = SessionPolicy::defaults();
    policy
        .select_concurrent_reads(ConcurrentReads::On)
        .expect("a build carrying concurrent-reads admits it on");
    // A pool of the test's own, so what it reads of the owners is this session's alone.
    let pool = || {
        let pool = Box::leak(Box::new(crate::engine::owners::OwnerPool::new()));
        pool.name(core::num::NonZeroUsize::new(2))
            .expect("the build holds that many owners");
        &*pool
    };
    let config = |member: u8| {
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(member),
                ..asks
            })
            .joining(
                endpoints
                    .iter()
                    .enumerate()
                    .map(|(row, endpoint)| GroupJoin {
                        endpoint: (*endpoint).to_owned(),
                        profile: profile(),
                        is_shm: false,
                        declarations: GroupDeclarations::Entities,
                        slot: wz_session_core::link_restriction::LinkSlot::group(row),
                        loopback: None,
                    }),
            )
    };
    let links = || {
        host_links([0, 0, 0, 0], host::TcpDial::DEFAULT)
            .waited_by_owner()
            .with_groups(HostGroups::<host::UdpSocket>::of_policy(&policy))
            .closed()
            .drawing()
    };

    let plain = Engine::open_stated_under(links(), host::Clock, host::Entropy, config(1), policy)
        .expect("CONTROL: the member joins both groups");
    plain.use_pool(pool());
    SessionDrive::start_read_task(&*plain).expect("the read task starts");
    until("CONTROL: both groups' rows given to the pool", || {
        plain.takes.faces_owned.load(SeqCst) >= 2
    });
    // A session's own lease task is no path's.
    let tasks = |session: &Engine| {
        let doors = 0..session.path_task_count();
        doors
            .filter(|door| session.path_task_name(*door) != Some(c"lease"))
            .count()
    };
    assert_eq!(tasks(&plain), 0, "CONTROL: no path, no task");
    SessionDrive::close(&*plain);

    let mut statements = LinkStatements::new();
    statements
        .state_path(
            "groups",
            &endpoints,
            LinkSettings::default(),
            PathTasks {
                receive: true,
                ..PathTasks::NONE
            },
        )
        .expect("a path of the two groups");
    let pathed = Engine::open_made_in(
        links(),
        host::Clock,
        host::Entropy,
        config(2).stating(statements),
        policy,
        crate::OpenKeyIds::none(),
        crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        },
    )
    .expect("the member joins both groups on a path");
    pathed.use_pool(pool());
    SessionDrive::start_read_task(&*pathed).expect("the read task starts");
    assert_eq!(tasks(&pathed), 1);
    let seen = || {
        (
            pathed.rows_of_path_task(0),
            pathed.takes.faces_owned.load(SeqCst),
            pathed.owners_holding(),
            pathed.path_task_thread(0) != 0,
        )
    };
    until("the path task to run with a row of each group", || {
        let (rows, _, _, runs) = seen();
        rows >= 2 && runs
    });
    assert_eq!(
        seen(),
        (2, 0, 0, true),
        "both groups' rows held by the running path task, none given to the pool"
    );
    SessionDrive::close(&*pathed);
}
