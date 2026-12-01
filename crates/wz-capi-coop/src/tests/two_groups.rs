// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One session in two multicast groups, over a transport the program supplies: each group is a
//! link of its own, opened with its own locator, and what one group's members send reaches the
//! session through that group's link alone. The program's stack here is an in-memory network of
//! groups: a datagram sent on a member's group link is handed to every other member joined to the
//! same group, and to no member of another, as a host that reports where a datagram was sent
//! hands it in. Every session is stepped by its read task.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use wz_capi_port::group::{GroupDeclarations, GroupJoin};
use wz_capi_port::{PeerLists, SessionDrive, SessionEngine, SubscriberSink, WireKey};
use wz_runtime_posix::{PosixClock, PosixEntropy};
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport};
use wz_session_core::link_restriction::LinkSlot;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleView;
use wz_session_core::WhatAmI;

use super::group_stack::{profile, source, Engine, Table};
use super::{client_config, config_zid};
use crate::tests::app_links;
use crate::EngineHold;
use crate::{CoopConfig, EndpointAt, OpenError, Refusal};

/// The first group.
const FIRST: &str = "udp/239.7.7.1:7451#iface=lan7";
/// The second group, on a port of its own.
const SECOND: &str = "udp/239.7.7.2:7452#iface=lan7";

/// The group a locator names: its text before the config span.
fn group_of(locator: &str) -> String {
    locator.split('#').next().unwrap_or(locator).to_owned()
}

/// One group link a member's stack opened.
struct Joined {
    member: u8,
    group: String,
    locator: String,
    link: LinkHandle,
    transport: Weak<AppTransport>,
}

/// The groups as the members' stacks share them.
#[derive(Default)]
struct Groups {
    joined: Mutex<Vec<Joined>>,
}

impl Groups {
    /// The locators `member`'s stack was asked to join, in the order it was asked.
    fn opened_by(&self, member: u8) -> Vec<String> {
        self.joined
            .lock()
            .unwrap()
            .iter()
            .filter(|joined| joined.member == member)
            .map(|joined| joined.locator.clone())
            .collect()
    }
}

/// One member's stack: it joins any group it is asked to, and hands what its session sends on a
/// group link to every other member of that group, from [`source`].
struct Stack {
    groups: Arc<Groups>,
    member: u8,
    transport: Arc<Mutex<Weak<AppTransport>>>,
}

impl AppPort for Stack {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        if kind != AppLinkKind::Group {
            return ProgramOpen::Refused;
        }
        let transport = self.transport.lock().unwrap().clone();
        self.groups.joined.lock().unwrap().push(Joined {
            member: self.member,
            group: group_of(locator),
            locator: locator.to_owned(),
            link,
            transport,
        });
        ProgramOpen::Up
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let others: Vec<(LinkHandle, Arc<AppTransport>)> = {
            let joined = self.groups.joined.lock().unwrap();
            let Some(group) = joined
                .iter()
                .find(|j| j.member == self.member && j.link == link)
                .map(|j| j.group.clone())
            else {
                return ProgramSend::Closed;
            };
            joined
                .iter()
                .filter(|j| j.member != self.member && j.group == group)
                .filter_map(|j| Some((j.link, j.transport.upgrade()?)))
                .collect()
        };
        let from = source(self.member);
        for (link, transport) in others {
            // A member that cannot take it now drops it, as a group socket does.
            let _ = transport.received(link, bytes, Some(from.as_str()));
        }
        ProgramSend::Wrote(bytes.len())
    }

    fn close(&self, link: LinkHandle) {
        self.groups
            .joined
            .lock()
            .unwrap()
            .retain(|j| !(j.member == self.member && j.link == link));
    }
}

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
fn member_config(member: u8, endpoints: &[&str]) -> CoopConfig {
    CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(member),
        groups: endpoints
            .iter()
            .enumerate()
            .map(|(index, endpoint)| join(endpoint, index))
            .collect(),
        ..client_config()
    }
}

/// Open a session for `member` over a stack of `groups`.
fn open_member(
    groups: &Arc<Groups>,
    member: u8,
    config: CoopConfig,
) -> Result<EngineHold<Engine>, OpenError> {
    let own = Arc::new(Mutex::new(Weak::new()));
    let transport = Arc::new(AppTransport::new(
        Box::new(Table(Mutex::new(AppLinkTable::new()))),
        Box::new(Stack {
            groups: Arc::clone(groups),
            member,
            transport: Arc::clone(&own),
        }),
    ));
    *own.lock().unwrap() = Arc::downgrade(&transport);
    let links = app_links(SessionTransport::new(transport, &config.limits));
    Engine::open(links, PosixClock, PosixEntropy, config)
}

/// Open `member` in `endpoints` and start its read task.
fn started(groups: &Arc<Groups>, member: u8, endpoints: &[&str]) -> EngineHold<Engine> {
    let engine = open_member(groups, member, member_config(member, endpoints))
        .expect("the member joins its groups");
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    engine
}

/// Wait, for at most five seconds, until `done`.
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The zids `engine` lists as members of its groups, sorted, one entry per group a member is
/// listed in.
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
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &dyn SampleView| {
                    into.lock().unwrap().push(sample.payload().to_vec());
                }),
            },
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
fn a_session_in_two_groups_exchanges_with_each_and_carries_nothing_between_them() {
    let groups = Arc::new(Groups::default());
    let both = started(&groups, 1, &[FIRST, SECOND]);
    let first = started(&groups, 2, &[FIRST]);
    let second = started(&groups, 3, &[SECOND]);
    eventually("each session to list the members of its groups", || {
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
    eventually("each put to reach the members of its group", || {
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

/// Each group of a session is a link of its own on the program's transport, opened with its own
/// locator in the order the session names its groups, and what is handed in on one link reaches
/// that group's session alone: a member of the first group is listed once by a session in both.
/// Red when one link carries both groups, or a datagram handed in on one link is dispatched to
/// every group of the session.
#[test]
fn each_group_is_a_link_of_its_own_and_its_datagrams_reach_its_session_alone() {
    let groups = Arc::new(Groups::default());
    let both = started(&groups, 1, &[FIRST, SECOND]);
    assert_eq!(
        groups.opened_by(1),
        [FIRST.to_owned(), SECOND.to_owned()],
        "one group link a group, each opened with its own locator"
    );
    let first = started(&groups, 2, &[FIRST]);
    eventually(
        "the session in both to list the first group's member",
        || !members(&both).is_empty(),
    );
    // A few beacons more: a datagram dispatched to both groups would list the member twice.
    std::thread::sleep(Duration::from_millis(3 * profile().join_interval_ms));
    assert_eq!(members(&both), [zid(2)], "listed once, by its own group");
    for engine in [&first, &both] {
        SessionDrive::close(&**engine);
    }
}

/// Two groups of a session on one port are refused at the open, by the later group's row, before
/// the program's stack is asked to join either: a datagram on that port could not be told to be
/// one group's and not the other's. The CONTROL is the same two groups on two ports, joined both.
/// Red when the open joins the groups as they come.
#[test]
fn two_groups_on_one_port_are_refused_before_either_is_joined() {
    let groups = Arc::new(Groups::default());
    let same_port = "udp/239.7.7.3:7451#iface=lan7";
    match open_member(&groups, 1, member_config(1, &[FIRST, SECOND, same_port])) {
        Err(OpenError::Group(refused)) => {
            assert_eq!(refused.endpoint, EndpointAt::Group(2));
            assert_eq!(refused.why, Refusal::GroupPortShared { with: 0 });
        }
        Err(other) => panic!("refused as {other:?}"),
        Ok(_) => panic!("opened with two groups on one port"),
    }
    assert!(groups.opened_by(1).is_empty(), "the stack was not asked");
    let control = open_member(&groups, 1, member_config(1, &[FIRST, SECOND]))
        .expect("CONTROL: two groups on two ports");
    assert_eq!(groups.opened_by(1).len(), 2);
    SessionDrive::close(&*control);
}

/// A group whose profile admits one member admits the first whose JOIN it reads and turns the
/// second away, while the session's other group, which states no cap, admits both of its own.
/// Red when a group's cap is read off another group's profile, or not read.
#[test]
fn a_groups_member_cap_is_its_own() {
    let groups = Arc::new(Groups::default());
    let mut config = member_config(1, &[FIRST, SECOND]);
    if let Some(first) = config.groups.first_mut() {
        first.profile.max_sessions = Some(1);
    }
    let capped = open_member(&groups, 1, config).expect("the capped session joins");
    SessionDrive::start_read_task(&*capped).expect("the read task starts");
    let members_of = [
        started(&groups, 2, &[FIRST]),
        started(&groups, 3, &[FIRST]),
        started(&groups, 4, &[SECOND]),
        started(&groups, 5, &[SECOND]),
    ];
    eventually("every member to list the capped session", || {
        members_of
            .iter()
            .all(|engine| members(engine).contains(&zid(1)))
    });
    // A few beacons more, so the turned-away member's JOINs have been read and refused.
    std::thread::sleep(Duration::from_millis(3 * profile().join_interval_ms));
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
