// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publish addressed to one node that falls back to its groups (`publish-fallback`), over a
//! program of the test's own that carries both a stream one session dials to another's listener
//! and the multicast groups the sessions join: the node's face and the node's groups are then two
//! paths to one node, and the tests read which one a publish takes, that the node takes it once,
//! and that it takes the publishes in the order they were made. Each session is stepped by its
//! read task.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use wz_capi_port::group::{GroupDeclarations, GroupJoin};
use wz_capi_port::{PeerLists, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_posix::host;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{
    AppPort, AppTransport, LockedCall, SessionTransport, TableLock,
};
use wz_session_core::link_restriction::LinkSlot;
use wz_session_core::locality::Locality;
use wz_session_core::peer_target::NodeFallback;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::group_stack::profile;
use super::{app_links, client_config, config_zid, AppLinks};
use crate::{CoopConfig, EngineHold, Session};

type Engine = Session<AppLinks, host::Clock>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The locator the node listens on and the sender dials: the program's, which no socket serves.
const AT: &str = "tcp/192.0.2.9:7447";
/// The first group.
const FIRST: &str = "udp/239.7.7.1:7451#iface=lan7";
/// The second group, on a port of its own.
const SECOND: &str = "udp/239.7.7.2:7452#iface=lan7";
/// The key every publish here is made on, and the key every subscriber here declares.
const KEY: &str = "demo/fallback/seq";

/// The session that publishes.
const SENDER: u8 = 1;
/// The node the publishes are addressed to.
const NODE: u8 = 2;
/// A member of the first group alone.
const OF_FIRST: u8 = 3;
/// A member of the second group alone.
const OF_SECOND: u8 = 4;

/// The program's table of links, behind a lock of the test's own.
struct Table(Mutex<AppLinkTable>);

impl TableLock for Table {
    fn lock_with(&self, f: &mut dyn FnMut(&mut AppLinkTable) -> LockedCall) -> LockedCall {
        f(&mut self.0.lock().unwrap())
    }
}

/// The program between the sessions: each one's transport, the listener's port, the link on the
/// other side each stream link carries its bytes to, and the group links each member joined.
#[derive(Default)]
struct Net {
    transports: Mutex<HashMap<u8, Weak<AppTransport>>>,
    port: Mutex<Option<(u8, LinkHandle)>>,
    streams: Mutex<HashMap<(u8, LinkHandle), (u8, LinkHandle)>>,
    /// Each group link: its member, the group its locator names, and its handle.
    groups: Mutex<Vec<(u8, String, LinkHandle)>>,
}

impl Net {
    fn transport(&self, member: u8) -> Option<Arc<AppTransport>> {
        self.transports.lock().unwrap().get(&member)?.upgrade()
    }

    /// Cut every stream: each end is told its link closed, and the sessions' faces on them go.
    fn cut_streams(&self) {
        let ends: Vec<_> = self.streams.lock().unwrap().drain().collect();
        for ((member, link), _) in ends {
            if let Some(transport) = self.transport(member) {
                let _ = transport.event(link, ProgramEvent::Closed);
            }
        }
    }
}

/// The group a locator names: its text before the config span.
fn group_of(locator: &str) -> String {
    locator.split('#').next().unwrap_or(locator).to_owned()
}

/// The address the datagrams of `member` come from.
fn source(member: u8) -> String {
    format!("udp/192.0.2.{member}:7447")
}

/// The program as one member's transport sees it.
struct End(Arc<Net>, u8);

impl AppPort for End {
    // The listener's port is up at once, a dial is the listener's accept, up at once too, and a
    // group is joined at once.
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        let Self(net, member) = self;
        match kind {
            AppLinkKind::StreamListen => {
                *net.port.lock().unwrap() = Some((*member, link));
                ProgramOpen::Up
            }
            AppLinkKind::StreamDial => {
                let port = *net.port.lock().unwrap();
                let Some((listening, port)) = port else {
                    return ProgramOpen::Refused;
                };
                let Some(listener) = net.transport(listening) else {
                    return ProgramOpen::Refused;
                };
                let Ok(accepted) = listener.accepted(port, "tcp/198.51.100.3:50000") else {
                    return ProgramOpen::Refused;
                };
                let mut streams = net.streams.lock().unwrap();
                streams.insert((*member, link), (listening, accepted));
                streams.insert((listening, accepted), (*member, link));
                ProgramOpen::Up
            }
            AppLinkKind::Group => {
                net.groups
                    .lock()
                    .unwrap()
                    .push((*member, group_of(locator), link));
                ProgramOpen::Up
            }
            _ => ProgramOpen::Refused,
        }
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let Self(net, member) = self;
        let group = net
            .groups
            .lock()
            .unwrap()
            .iter()
            .find(|(of, _, at)| of == member && *at == link)
            .map(|(_, group, _)| group.clone());
        if let Some(group) = group {
            let others: Vec<(u8, LinkHandle)> = net
                .groups
                .lock()
                .unwrap()
                .iter()
                .filter(|(of, named, _)| of != member && *named == group)
                .map(|(of, _, at)| (*of, *at))
                .collect();
            let from = source(*member);
            for (other, at) in others {
                if let Some(transport) = net.transport(other) {
                    // A member that cannot take it now drops it, as a group socket does.
                    let _ = transport.received(at, bytes, Some(from.as_str()));
                }
            }
            return ProgramSend::Wrote(bytes.len());
        }
        let peer = net.streams.lock().unwrap().get(&(*member, link)).copied();
        let Some((other, at)) = peer else {
            return ProgramSend::Closed;
        };
        let Some(transport) = net.transport(other) else {
            return ProgramSend::Closed;
        };
        match transport.received(at, bytes, None) {
            Ok(()) => ProgramSend::Wrote(bytes.len()),
            Err(_) => ProgramSend::Failed,
        }
    }

    fn close(&self, link: LinkHandle) {
        let Self(net, member) = self;
        net.groups
            .lock()
            .unwrap()
            .retain(|(of, _, at)| !(of == member && *at == link));
        let peer = net.streams.lock().unwrap().remove(&(*member, link));
        if let Some((other, at)) = peer {
            net.streams.lock().unwrap().remove(&(other, at));
            if let Some(transport) = net.transport(other) {
                let _ = transport.event(at, ProgramEvent::Closed);
            }
        }
    }
}

/// A session whose read task is running, closed when it is let go of.
struct Stepped(EngineHold<Engine>);

impl Deref for Stepped {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.0
    }
}

impl Drop for Stepped {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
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

/// A peer's config for `member` that listens on `listen`, dials `dial` and joins `groups`, in
/// order, and dials nothing again once a link is gone.
fn config(member: u8, listen: &[&str], dial: &[&str], groups: &[&str]) -> CoopConfig {
    CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(member),
        listen: listen.iter().map(|at| (*at).to_owned()).collect(),
        endpoints: dial.iter().map(|at| (*at).to_owned()).collect(),
        groups: groups
            .iter()
            .enumerate()
            .map(|(index, endpoint)| join(endpoint, index))
            .collect(),
        lease_ms: 60_000,
        redial_ms: None,
        ..client_config()
    }
}

/// The session of `member` on `net`, opened with `config` and stepped by its read task.
fn open(net: &Arc<Net>, member: u8, config: CoopConfig) -> Stepped {
    let transport = Arc::new(AppTransport::new(
        Box::new(Table(Mutex::new(AppLinkTable::new()))),
        Box::new(End(Arc::clone(net), member)),
    ));
    net.transports
        .lock()
        .unwrap()
        .insert(member, Arc::downgrade(&transport));
    let links = app_links(SessionTransport::new(transport, &config.limits)).waited_by_owner();
    let engine = Session::open(links, host::Clock, host::Entropy, config)
        .expect("the session opens over the program's transport");
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    Stepped(engine)
}

/// Wait until `done`, or call the run stalled.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let stalled = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < stalled, "STALL: waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A subscriber of `engine` on [`KEY`] and the payloads it heard, in the order it heard them.
fn subscribe(engine: &Engine) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("a session with ids left declares");
    heard
}

/// The options of a publish addressed to [`NODE`], falling back as `fallback` says.
fn to_node<'a>(fallback: NodeFallback) -> PublishOptions<'a> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_target_peer(SessionZid::from([NODE; 4]))
        .with_node_fallback(fallback)
}

/// Publish `count` payloads, `tag` and their number, from `engine` with `opts`, one after
/// another with no wait between them: the payloads, in the order they were made.
fn publish_run(
    engine: &Engine,
    opts: &PublishOptions<'_>,
    tag: &str,
    count: usize,
) -> Vec<Vec<u8>> {
    (0..count)
        .map(|n| {
            let payload = format!("{tag}-{n}").into_bytes();
            let _ = engine.publish_on_wire_all(KEY, &WireKey::literal(), &payload, opts);
            payload
        })
        .collect()
}

/// What `heard` holds, taken out of it.
fn take(heard: &Arc<Mutex<Vec<Vec<u8>>>>) -> Vec<Vec<u8>> {
    std::mem::take(&mut *heard.lock().unwrap())
}

/// Whether `engine` lists `member` as the peer of a face.
fn has_face_to(engine: &Engine, member: u8) -> bool {
    engine
        .peer_identities()
        .iter()
        .any(|(zid, _)| *zid == vec![member; 4])
}

/// How many of `engine`'s groups list `member`.
fn groups_listing(engine: &Engine, member: u8) -> usize {
    engine
        .group_member_zids()
        .iter()
        .filter(|zid| **zid == vec![member; 4])
        .count()
}

/// The sessions of a test here, each heard on [`KEY`] but the sender: the node, which listens and
/// joins both groups; a member of each group alone; and the sender, which dials the node and joins
/// both groups, the first first. Closed in that order, the sender first.
struct World {
    sender: Stepped,
    _of_second: Stepped,
    _of_first: Stepped,
    _node: Stepped,
    at_node: Arc<Mutex<Vec<Vec<u8>>>>,
    at_first: Arc<Mutex<Vec<Vec<u8>>>>,
    at_second: Arc<Mutex<Vec<Vec<u8>>>>,
    net: Arc<Net>,
}

/// The [`World`] of a test, once the sender's face to the node is up and the sender lists the
/// node in both groups and the other member of each.
fn world() -> World {
    let net = Arc::new(Net::default());
    let node = open(&net, NODE, config(NODE, &[AT], &[], &[FIRST, SECOND]));
    let of_first = open(&net, OF_FIRST, config(OF_FIRST, &[], &[], &[FIRST]));
    let of_second = open(&net, OF_SECOND, config(OF_SECOND, &[], &[], &[SECOND]));
    let sender = open(&net, SENDER, config(SENDER, &[], &[AT], &[FIRST, SECOND]));
    let at_node = subscribe(&node);
    let at_first = subscribe(&of_first);
    let at_second = subscribe(&of_second);
    until(
        "the sender's face to the node and both groups' members",
        || {
            has_face_to(&sender, NODE)
                && groups_listing(&sender, NODE) == 2
                && groups_listing(&sender, OF_FIRST) == 1
                && groups_listing(&sender, OF_SECOND) == 1
        },
    );
    World {
        sender,
        _of_second: of_second,
        _of_first: of_first,
        _node: node,
        at_node,
        at_first,
        at_second,
        net,
    }
}

impl World {
    /// Cut the sender's stream to the node, and wait until the sender holds no face to it.
    fn cut(&self) {
        self.net.cut_streams();
        until("the sender to lose its face to the node", || {
            !has_face_to(&self.sender, NODE)
        });
    }
}

/// A run of publishes addressed to a node, falling back to its groups, made one after another:
/// while a face to the node is up they all go to that face and none to a group, and once no face
/// reaches it they all go to one group, the first the session joined of those that hold the node,
/// and to no other; either way the node takes each publish once, and in the order they were made.
/// The other members of the group taken hear the publishes too, as a group's datagram reaches
/// every member, and the member of the group not taken hears none. The CONTROLs are the publishes
/// with no fallback once no face reaches the node, which reach nobody, and a member of the first
/// group that heard the group's run, which shows the group carried it to every member.
/// Turned red by a fallback that sends a group a copy beside an up face (the node hears a run
/// twice), by one sent to every group that holds the node (the node hears the group run twice,
/// the second group's member hears it), by one that picks the group by the order of a walk rather
/// than the lowest place, or by a run taken out of order.
#[test]
fn a_publish_to_a_node_takes_its_face_else_one_group_and_reaches_it_once_in_order() {
    const RUN: usize = 8;
    let world = world();

    // The face is up: the run goes to it alone.
    let made = publish_run(&world.sender, &to_node(NodeFallback::Groups), "face", RUN);
    until("the node to hear the run on its face", || {
        world.at_node.lock().unwrap().len() >= RUN
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        take(&world.at_node),
        made,
        "once each, in order, on the face"
    );
    assert!(take(&world.at_first).is_empty(), "no group was sent a copy");
    assert!(
        take(&world.at_second).is_empty(),
        "no group was sent a copy"
    );

    world.cut();

    // CONTROL: no face and no fallback, no node.
    publish_run(&world.sender, &to_node(NodeFallback::Nothing), "none", RUN);
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        take(&world.at_node).is_empty(),
        "CONTROL: no fallback reaches nobody"
    );
    assert!(
        take(&world.at_first).is_empty(),
        "CONTROL: no group was sent it"
    );

    // No face: the run goes to the first group, which holds the node, and to no other.
    let made = publish_run(&world.sender, &to_node(NodeFallback::Groups), "group", RUN);
    until("the first group's member to hear the run", || {
        world.at_first.lock().unwrap().len() >= RUN
    });
    until("the node to hear the run on a group", || {
        world.at_node.lock().unwrap().len() >= RUN
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        take(&world.at_node),
        made,
        "once each, in order, on one group"
    );
    assert_eq!(
        take(&world.at_first),
        made,
        "CONTROL: the group taken carried the run to its every member"
    );
    assert!(
        take(&world.at_second).is_empty(),
        "the second group was sent no copy"
    );
}

/// A report of a publish's sends, each entry's slot, node and outcome, in the order the engine
/// noted them.
#[cfg(feature = "link-report")]
#[derive(Debug, Default)]
struct Noted(Mutex<Vec<NotedSend>>);

/// One entry of a [`Noted`] report: the link's slot, the node at its far end and the outcome.
#[cfg(feature = "link-report")]
type NotedSend = (
    Option<LinkSlot>,
    Option<SessionZid>,
    wz_session_core::link_report::LinkOutcome,
);

#[cfg(feature = "link-report")]
impl wz_session_core::link_report::LinkReport for Noted {
    fn note(
        &self,
        slot: Option<LinkSlot>,
        node: Option<&SessionZid>,
        outcome: wz_session_core::link_report::LinkOutcome,
    ) -> Option<usize> {
        let mut entries = self.0.lock().unwrap();
        entries.push((slot, node.copied(), outcome));
        Some(entries.len() - 1)
    }

    fn settle(&self, entry: usize, outcome: wz_session_core::link_report::LinkOutcome) {
        if let Some(noted) = self.0.lock().unwrap().get_mut(entry) {
            noted.2 = outcome;
        }
    }
}

/// A publish addressed to a node, falling back to its groups, reports the one send it made: while
/// the face to the node is up, that face, by the node its peer announced, sent and no group; once
/// no face reaches the node, the one group it was sent on, by no node, sent. Turned red by a write
/// whose take notes no face (`note_reached`), by a face's leg that never settles the entry it was
/// noted under (left dropped), or by a group's leg that notes nothing (`note_group`).
#[cfg(feature = "link-report")]
#[test]
fn a_publish_to_a_node_reports_its_face_else_its_one_group() {
    use wz_session_core::link_report::LinkOutcome;
    let world = world();
    let node = SessionZid::from([NODE; 4]);

    let on_face = Noted::default();
    world
        .sender
        .publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            b"face",
            &to_node(NodeFallback::Groups).with_link_report(&on_face),
        )
        .expect("a publish the face carries");
    let noted = on_face.0.lock().unwrap().clone();
    assert_eq!(noted.len(), 1, "the face alone: {noted:?}");
    assert_eq!((noted[0].1, noted[0].2), (Some(node), LinkOutcome::Sent));

    world.cut();
    let on_group = Noted::default();
    world
        .sender
        .publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            b"group",
            &to_node(NodeFallback::Groups).with_link_report(&on_group),
        )
        .expect("a publish the group carries");
    let noted = on_group.0.lock().unwrap().clone();
    assert_eq!(noted.len(), 1, "one group alone: {noted:?}");
    assert_eq!((noted[0].1, noted[0].2), (None, LinkOutcome::Sent));
    until("the node to hear it on the group", || {
        world.at_node.lock().unwrap().iter().any(|p| p == b"group")
    });
}
