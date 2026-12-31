// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One session in two multicast groups, over a transport the program supplies: each group is a
//! link of its own, opened with its own locator, and what one group's members send reaches the
//! session through that group's link alone. The program's stacks are the port's in-memory groups
//! (`wz_capi_port::test_groups`), on the simulated world's clock and entropy. Every session is
//! stepped by the test's turns (`group_stack::Turns`).

use std::sync::{Arc, Mutex};

use wz_capi_port::group::{GroupDeclarations, GroupJoin};
use wz_capi_port::test_groups::Groups;
use wz_capi_port::{KnownNode, PeerLists, SessionDrive, SubscriberSink, WireKey};
use wz_session_core::app_transport::SessionTransport;
use wz_session_core::link_restriction::LinkSlot;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::group_stack::{profile, Turns, WorldMember as Engine};
use super::{client_config, config_zid};
use crate::tests::app_links;
use crate::EngineHold;
use crate::{CoopConfig, OpenError};

/// The seed of every world here.
const SEED: u64 = 0x2e0_9a0b;

/// The first group.
const FIRST: &str = "udp/239.7.7.1:7451#iface=lan7";
/// The second group, on a port of its own.
const SECOND: &str = "udp/239.7.7.2:7452#iface=lan7";

/// The join of `endpoint` as the session's group of place `index`.
fn join(endpoint: &str, index: usize) -> GroupJoin {
    GroupJoin {
        endpoint: endpoint.to_owned(),
        profile: profile(),
        is_shm: false,
        declarations: GroupDeclarations::Entities,
        slot: LinkSlot::group(index),
        loopback: None,
    }
}

/// A peer's config that dials nothing and joins `endpoints`, in order.
fn member_config(member: u8, endpoints: &[&str]) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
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
                .map(|(index, endpoint)| join(endpoint, index)),
        )
}

/// Open a session for `member` over a stack of `groups`, stepped by `turns`.
fn open_member(
    turns: &Turns,
    groups: &Arc<Groups>,
    member: u8,
    config: crate::tests::Stated,
) -> Result<EngineHold<Engine>, OpenError> {
    let links = app_links(SessionTransport::new(
        groups.transport(member),
        &config.limits,
    ));
    turns.open_links(links, config)
}

/// Open `member` in `endpoints`, stepped by `turns`.
fn started(
    turns: &Turns,
    groups: &Arc<Groups>,
    member: u8,
    endpoints: &[&str],
) -> EngineHold<Engine> {
    open_member(turns, groups, member, member_config(member, endpoints))
        .expect("the member joins its groups")
}

/// The zids `engine` lists as members of its groups, sorted, each once whatever groups hold it.
fn members(engine: &Engine) -> Vec<Vec<u8>> {
    let mut zids = engine.group_member_zids();
    zids.sort();
    zids
}

/// The zid of member `member`, as [`config_zid`] makes it.
fn zid(member: u8) -> Vec<u8> {
    vec![member; 4]
}

/// A subscriber of `engine` on `keyexpr` and what it heard.
fn subscribe(engine: &Engine, keyexpr: &str) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            keyexpr,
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

/// Put `payload` on `keyexpr` from `engine`, for its peers alone.
fn put(engine: &Engine, keyexpr: &str, payload: &[u8]) {
    engine
        .publish_on_wire_all(
            keyexpr,
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the groups carry");
}

/// Whether `heard` holds `payload`.
fn holds(heard: &Arc<Mutex<Vec<Vec<u8>>>>, payload: &[u8]) -> bool {
    heard.lock().unwrap().iter().any(|p| p == payload)
}

/// A session joined to two groups exchanges with the members of each: it lists the member of each
/// group, its put reaches both, and each member's put reaches it. The members of one group never
/// see the other's traffic, the session forwarding nothing between its groups: the CONTROL is that
/// the session itself heard both puts in the window in which neither member heard the other's.
/// Red when a session joins only its first group, or delivers one group's datagrams to another.
#[test]
#[cfg(feature = "push")]
fn a_session_in_two_groups_exchanges_with_each_and_carries_nothing_between_them() {
    let turns = Turns::new(SEED);
    let groups = Arc::new(Groups::default());
    let both = started(&turns, &groups, 1, &[FIRST, SECOND]);
    let first = started(&turns, &groups, 2, &[FIRST]);
    let second = started(&turns, &groups, 3, &[SECOND]);
    turns.until("each session to list the members of its groups", || {
        members(&both) == [zid(2), zid(3)]
            && members(&first) == [zid(1)]
            && members(&second) == [zid(1)]
    });

    let at_both = subscribe(&both, "demo/two/**");
    let at_first = subscribe(&first, "demo/two/**");
    let at_second = subscribe(&second, "demo/two/**");
    put(&both, "demo/two/both", b"from-both");
    put(&first, "demo/two/first", b"from-first");
    put(&second, "demo/two/second", b"from-second");
    turns.until("each put to reach the members of its group", || {
        holds(&at_first, b"from-both")
            && holds(&at_second, b"from-both")
            && holds(&at_both, b"from-first")
            && holds(&at_both, b"from-second")
    });
    assert!(
        !holds(&at_first, b"from-second"),
        "the first group's member heard the second group's put"
    );
    assert!(
        !holds(&at_second, b"from-first"),
        "the second group's member heard the first group's put"
    );
    assert_eq!(
        members(&first),
        [zid(1)],
        "the first lists no member of the second"
    );
    assert_eq!(
        members(&second),
        [zid(1)],
        "the second lists no member of the first"
    );

    for engine in [&second, &first, &both] {
        SessionDrive::close(&**engine);
    }
}

/// A group whose endpoint states a lease of a second and five keepalives in it, beside one that states
/// neither, is held by its member through quiet leases: nothing is sent but keepalives for five
/// seconds, and at every turn the member of each group lists the session. The CONTROL is the
/// session gone silent, which the member of the stated group loses within its lease and the other
/// still lists then. Turned red by keepalives paced by the session's lease on a group that stated a
/// shorter one, whose five are two of the stated leases apart (ten would be one apart, which the
/// member bears), or by the other group's member told that lease.
#[test]
#[cfg(feature = "link-times")]
fn a_member_holds_a_group_that_states_its_lease_and_keepalives_while_it_is_quiet() {
    use wz_session_core::link_settings::{LinkSettings, LinkStatements};

    const LEASE_MS: u64 = 1_000;
    let turns = Turns::new(SEED);
    let groups = Arc::new(Groups::default());
    let mut statements = LinkStatements::new();
    let stated = LinkSettings::default()
        .with_lease_ms(Some(LEASE_MS))
        .with_join_interval_ms(Some(60_000))
        .with_group_keep_alive(Some(5));
    statements
        .state(FIRST, stated)
        .expect("a lease, a beacon and a count");
    let config = member_config(1, &[FIRST, SECOND]).stating(statements);
    let both = open_member(&turns, &groups, 1, config).expect("the session joins its groups");
    let first = started(&turns, &groups, 2, &[FIRST]);
    let second = started(&turns, &groups, 3, &[SECOND]);
    let listed = || [&first, &second].map(|engine| members(engine) == [zid(1)]);
    turns.until("each member to list the session", || listed() == [true; 2]);
    for _ in 0..50 {
        turns.for_ms(LEASE_MS / 10);
        assert_eq!(
            listed(),
            [true; 2],
            "a quiet session its members still hear"
        );
    }
    groups.silence(1);
    turns.until("the stated group's member to lose the session", || {
        !listed()[0]
    });
    assert!(listed()[1], "CONTROL: the other group's lease stands");
    for engine in [&second, &first, &both] {
        SessionDrive::close(&**engine);
    }
}

/// A node heard in both groups is one node of the session's lists, listed once while either group
/// hears it: the group it is lost of first, the first the session joined or the second, leaves it
/// listed by the other, and the last takes it off. It is two sessions of one zid, one in each group,
/// so one group loses it alone; a third member stands in the second group throughout. The CONTROLs
/// are the groups that hold the node. Turned red by a walk that reads the members of each group in
/// turn, which lists the node twice (`wz_capi_port::SessionApi::next_group_member`).
#[test]
fn a_node_heard_in_two_groups_is_listed_once_until_both_lost_it() {
    const NODE: u8 = 0xc5;
    for lost_first in [0, 1] {
        let turns = Turns::new(SEED);
        let groups = Arc::new(Groups::default());
        let both = started(&turns, &groups, 1, &[FIRST, SECOND]);
        let halves = [(2, FIRST), (3, SECOND)].map(|(host, group)| {
            open_member(&turns, &groups, host, member_config(NODE, &[group]))
                .expect("the node joins the group")
        });
        let third = started(&turns, &groups, 4, &[SECOND]);
        let known = || {
            let mut nodes = Vec::new();
            wz_capi_port::each_known_node(&*both, |node| match node {
                KnownNode::GroupMember(zid) => nodes.push(zid.to_vec()),
                KnownNode::Peer(peer) => panic!("no link stands: {peer:?}"),
            });
            nodes.sort();
            nodes
        };
        turns.until(
            "both groups to hold the node, and the second the third",
            || both.groups_holding(&zid(NODE)) == 2 && both.groups_holding(&zid(4)) == 1,
        );
        assert_eq!(known(), [zid(4), zid(NODE)], "heard in both groups");
        assert_eq!(members(&both), [zid(4), zid(NODE)], "the members alone");
        for (lost, holding) in [(lost_first, 1), (1 - lost_first, 0)] {
            SessionDrive::close(&*halves[lost]);
            turns.until("a group to lose the node", || {
                both.groups_holding(&zid(NODE)) == holding
            });
            let listed = match holding {
                0 => vec![zid(4)],
                _ => vec![zid(4), zid(NODE)],
            };
            assert_eq!(known(), listed, "group {lost} lost it, {holding} left");
        }
        SessionDrive::close(&*third);
        SessionDrive::close(&*both);
    }
}

/// A read asked for one unit takes one datagram, whichever group brought it: what lies behind it
/// and in the other group is left to the reads after, and each put is heard once. CONTROL: a whole
/// read hears more than one of the same puts. Turned red by a group's step that reads to its bound
/// for such a read, by a second group read after the first gave it its datagram
/// (`Session::group_step`), or by a wait that goes on past a datagram (`DirectSink::reads_on`).
#[test]
#[cfg(all(feature = "push", not(feature = "threads")))]
fn a_read_of_one_unit_takes_one_datagram_of_both_groups() {
    use crate::ReadTook;
    const PUTS: u8 = 2;
    let turns = Turns::new(SEED);
    let groups = Arc::new(Groups::default());
    let both = started(&turns, &groups, 1, &[FIRST, SECOND]);
    let peers = [
        started(&turns, &groups, 2, &[FIRST]),
        started(&turns, &groups, 3, &[SECOND]),
    ];
    turns.until("each session to list the members of its groups", || {
        members(&both) == [zid(2), zid(3)] && peers.iter().all(|engine| members(engine) == [zid(1)])
    });
    let heard = subscribe(&both, "demo/one/**");
    for single in [true, false] {
        heard.lock().unwrap().clear();
        for (at, peer) in (0..).zip(&peers) {
            for n in 0..PUTS {
                put(peer, "demo/one/x", &[at * PUTS + n]);
            }
        }
        let mut most = 0;
        for read in 0.. {
            assert!(read < 64, "STALL: single {single}: reads that never end");
            let before = heard.lock().unwrap().len();
            let took = both.read_took(single).expect("the session reads");
            let handed = heard.lock().unwrap().len() - before;
            most = most.max(handed);
            if took != ReadTook::Input {
                assert_eq!(
                    handed, 0,
                    "single {single}: a read of nothing hands nothing"
                );
                break;
            }
        }
        assert_eq!(most == 1, single, "single {single}: {most} at most a read");
        let mut puts = heard.lock().unwrap().concat();
        puts.sort_unstable();
        assert_eq!(puts, [0, 1, 2, 3], "single {single}: each put heard once");
    }
    for engine in peers.iter().chain([&both]) {
        SessionDrive::close(&**engine);
    }
}

/// Each group of a session is a link of its own on the program's transport, opened with its own
/// locator in the order the session names its groups, and what is handed in on one link reaches
/// that group's session alone: a member of the first group is listed once by a session in both.
/// Red when one link carries both groups, or a datagram handed in on one link is dispatched to
/// every group of the session.
#[test]
fn each_group_is_a_link_of_its_own_and_its_datagrams_reach_its_session_alone() {
    let turns = Turns::new(SEED);
    let groups = Arc::new(Groups::default());
    let both = started(&turns, &groups, 1, &[FIRST, SECOND]);
    assert_eq!(
        groups.opened_by(1),
        [FIRST.to_owned(), SECOND.to_owned()],
        "one group link a group, each opened with its own locator"
    );
    let first = started(&turns, &groups, 2, &[FIRST]);
    turns.until(
        "the session in both to list the first group's member",
        || !members(&both).is_empty(),
    );
    // A few beacons more: a datagram dispatched to both groups would list the member twice.
    turns.for_ms(3 * profile().join_interval_ms);
    assert_eq!(members(&both), [zid(2)], "listed once, by its own group");
    for engine in [&first, &both] {
        SessionDrive::close(&**engine);
    }
}

/// A group whose profile admits one member admits the first whose JOIN it reads and turns the
/// second away, while the session's other group, which states no cap, admits both of its own.
/// Red when a group's cap is read off another group's profile, or not read.
#[test]
fn a_groups_member_cap_is_its_own() {
    let turns = Turns::new(SEED);
    let groups = Arc::new(Groups::default());
    let mut config = member_config(1, &[FIRST, SECOND]);
    if let Some(first) = config.groups.first_mut() {
        first.profile.max_sessions = Some(1);
    }
    let capped = open_member(&turns, &groups, 1, config).expect("the capped session joins");
    let members_of = [
        started(&turns, &groups, 2, &[FIRST]),
        started(&turns, &groups, 3, &[FIRST]),
        started(&turns, &groups, 4, &[SECOND]),
        started(&turns, &groups, 5, &[SECOND]),
    ];
    turns.until("every member to list the capped session", || {
        members_of
            .iter()
            .all(|engine| members(engine).contains(&zid(1)))
    });
    // A few beacons more, so the turned-away member's JOINs have been read and refused.
    turns.for_ms(3 * profile().join_interval_ms);
    let listed = members(&capped);
    let of_first = listed
        .iter()
        .filter(|z| **z == zid(2) || **z == zid(3))
        .count();
    assert_eq!(of_first, 1, "the capped group admits one: {listed:?}");
    assert!(
        listed.contains(&zid(4)) && listed.contains(&zid(5)),
        "the other group admits both of its own: {listed:?}"
    );
    for engine in &members_of {
        SessionDrive::close(&**engine);
    }
    SessionDrive::close(&*capped);
}
