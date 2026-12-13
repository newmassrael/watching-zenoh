// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node's group as a face of its router, over a transport the program supplies: a node
//! (`CoopConfig::node`) that listens for a client and joins a group a member of its own joins
//! routes between them, each session stepped by its read task. The client and the member hold no
//! link to each other, so what each puts reaches the other only through the node's router.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use wz_capi_port::group::GroupJoin;
use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_runtime_posix::host;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport};
use wz_session_core::driver_loop::RecordKind;
use wz_session_core::link_restriction::LinkSlot;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::group_stack::{member_config, source, Table, GROUP};
use super::{app_links, client_config, config_zid, AppLinks};
use crate::{CoopConfig, EndpointAt, EndpointRefusal, EngineHold, OpenError, Refusal, Session};

type Engine = Session<AppLinks, host::Clock>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The locator the node listens on and the client dials: the program's, which no socket of the
/// host's serves.
const AT: &str = "tcp/192.0.2.9:7447";

/// A second group, on an address and a slot of its own.
const SECOND_GROUP: &str = "udp/239.7.7.8:7448#iface=lan7";

/// Which session's transport an end of the program serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Node,
    Client,
    Member,
    Gateway,
}

impl Side {
    /// The session's zid, and the host part of the address its group datagrams come from.
    fn id(self) -> u8 {
        match self {
            Self::Node => 0xa1,
            Self::Member => 0xb2,
            Self::Client => 0xc3,
            Self::Gateway => 0xd4,
        }
    }
}

/// The program under the three sessions: each one's transport, the node's port, the link on the
/// other side each stream link carries its bytes to, and the group links, each datagram sent on
/// one handed to every other side's, from the sender's address, as a group socket hands it in.
#[derive(Default)]
struct Program {
    transports: Mutex<HashMap<Side, Weak<AppTransport>>>,
    port: Mutex<Option<LinkHandle>>,
    peers: Mutex<HashMap<(Side, LinkHandle), (Side, LinkHandle)>>,
    groups: Mutex<Vec<(Side, LinkHandle)>>,
}

impl Program {
    /// The transport of the session on `side`, while it lasts.
    fn transport(&self, side: Side) -> Option<Arc<AppTransport>> {
        self.transports.lock().unwrap().get(&side)?.upgrade()
    }

    /// How many group links the session on `side` holds joined.
    fn groups_of(&self, side: Side) -> usize {
        self.groups
            .lock()
            .unwrap()
            .iter()
            .filter(|(joined, _)| *joined == side)
            .count()
    }
}

/// The program as one session's transport sees it.
struct End(Arc<Program>, Side);

impl AppPort for End {
    // The node's port is up at once; a dial is the node's accept, up at once too, and so is a
    // group's join.
    fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        let Self(program, side) = self;
        match (side, kind) {
            (Side::Node, AppLinkKind::StreamListen) => {
                *program.port.lock().unwrap() = Some(link);
                ProgramOpen::Up
            }
            (Side::Client, AppLinkKind::StreamDial) => {
                let port = *program.port.lock().unwrap();
                let (Some(port), Some(node)) = (port, program.transport(Side::Node)) else {
                    return ProgramOpen::Refused;
                };
                let Ok(accepted) = node.accepted(port, "tcp/198.51.100.3:50000") else {
                    return ProgramOpen::Refused;
                };
                let mut peers = program.peers.lock().unwrap();
                peers.insert((Side::Client, link), (Side::Node, accepted));
                peers.insert((Side::Node, accepted), (Side::Client, link));
                ProgramOpen::Up
            }
            (_, AppLinkKind::Group) => {
                program.groups.lock().unwrap().push((*side, link));
                ProgramOpen::Up
            }
            _ => ProgramOpen::Refused,
        }
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let Self(program, side) = self;
        let others: Option<Vec<(Side, LinkHandle)>> = {
            let groups = program.groups.lock().unwrap();
            groups.contains(&(*side, link)).then(|| {
                groups
                    .iter()
                    .filter(|(joined, _)| joined != side)
                    .copied()
                    .collect()
            })
        };
        if let Some(others) = others {
            let from = source(side.id());
            for (other, link) in others {
                if let Some(transport) = program.transport(other) {
                    // A member that cannot take it now drops it, as a group socket does.
                    let _ = transport.received(link, bytes, Some(from.as_str()));
                }
            }
            return ProgramSend::Wrote(bytes.len());
        }
        let peer = program.peers.lock().unwrap().get(&(*side, link)).copied();
        let Some((other, peer)) = peer else {
            return ProgramSend::Closed;
        };
        let Some(transport) = program.transport(other) else {
            return ProgramSend::Closed;
        };
        match transport.received(peer, bytes, None) {
            Ok(()) => ProgramSend::Wrote(bytes.len()),
            Err(_) => ProgramSend::Failed,
        }
    }

    fn close(&self, link: LinkHandle) {
        let Self(program, side) = self;
        program
            .groups
            .lock()
            .unwrap()
            .retain(|joined| *joined != (*side, link));
        let peer = program.peers.lock().unwrap().remove(&(*side, link));
        if let Some((other, peer)) = peer {
            if let Some(transport) = program.transport(other) {
                let _ = transport.event(peer, ProgramEvent::Closed);
            }
        }
    }
}

/// A session whose read task is running, closed when it is let go of.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }
}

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

/// Open a session on `side` of `program` with `config`, its transport the program's.
fn open_on(
    program: &Arc<Program>,
    side: Side,
    config: CoopConfig,
) -> Result<EngineHold<Engine>, OpenError> {
    let policy = crate::engine::resolve_policy(&config);
    open_under(program, side, config, policy)
}

/// [`open_on`], the session running under `policy`.
fn open_under(
    program: &Arc<Program>,
    side: Side,
    config: CoopConfig,
    policy: wz_session_core::policy::SessionPolicy,
) -> Result<EngineHold<Engine>, OpenError> {
    let transport = Arc::new(AppTransport::new(
        Box::new(Table(Mutex::new(AppLinkTable::new()))),
        Box::new(End(Arc::clone(program), side)),
    ));
    program
        .transports
        .lock()
        .unwrap()
        .insert(side, Arc::downgrade(&transport));
    let links = app_links(SessionTransport::new(transport, &config.limits)).waited_by_owner();
    Session::open_with_policy(links, host::Clock, host::Entropy, config, policy)
}

/// The join of `endpoint` in the slot `row`, as the member joins its group.
fn join(endpoint: &str, row: usize) -> GroupJoin {
    let mut join = member_config(Side::Member.id(), GROUP).groups.remove(0);
    join.endpoint = endpoint.to_owned();
    join.slot = LinkSlot::group(row);
    join
}

/// A router node that listens on [`AT`] and joins `groups`.
fn node_config(groups: Vec<GroupJoin>) -> CoopConfig {
    CoopConfig {
        whatami: WhatAmI::Router,
        zid: config_zid(Side::Node.id()),
        listen: vec![AT.to_owned()],
        groups,
        lease_ms: 60_000,
        node: Some(crate::NodeAsk {
            south: wz_session_core::region_partition::SouthPartition::Auto,
            timestamping: wz_node_time::node_clock::TimestampingEnabled::default(),
            runtime_limits: wz_session_core::limits::RuntimeLimits::BUILD,
            drop_future_timestamp: false,
        }),
        ..client_config()
    }
}

/// What a subscriber of a session heard, each payload in the order it was handed.
type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

/// Declare a subscriber of `engine` on `key`, of every locality: what it hears.
fn hear(engine: &Engine, key: &str) -> Heard {
    let heard: Heard = Arc::default();
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the subscriber is declared");
    heard
}

/// Put `payload` on `key` from `engine` every 50 ms until `heard` holds it, stalled past
/// [`STALL`] with `what`: the node routes the put once the declaration that draws it reached it.
fn put_until_heard(engine: &Engine, key: &str, payload: &[u8], heard: &Heard, what: &str) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let stalled = Instant::now() + STALL;
    while !heard.lock().unwrap().iter().any(|got| got == payload) {
        assert!(Instant::now() < stalled, "STALL: {what}");
        engine
            .publish_on_wire_all(key, &WireKey::literal(), payload, &remote)
            .expect("a put the transport carries");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A node holds its group as a face of its router: a member's put on the group reaches a client of
/// the node and the node's own subscriber, and a client's put reaches the member on the group. The
/// node's session hands no Push of its own, so its subscriber is handed what the group brought by
/// the router alone and not by the session's read of the group besides. Turned red by a node whose
/// router holds no group (`Session::route_groups`), by a group's read that hands its Pushes to
/// the session where the router routes them (`DirectSink::routes_group_record`), and by a group
/// that sends nothing the router routes to it (`DirectFace::relay_to_group`).
#[test]
fn a_node_routes_between_its_group_and_a_client() {
    let program = Arc::new(Program::default());
    let node = Stepped::new(
        open_on(&program, Side::Node, node_config(vec![join(GROUP, 0)]))
            .expect("a node that joins one group opens"),
    );
    let member = Stepped::new(
        open_on(
            &program,
            Side::Member,
            member_config(Side::Member.id(), GROUP),
        )
        .expect("the member opens"),
    );
    let client = Stepped::new(
        open_on(
            &program,
            Side::Client,
            CoopConfig {
                endpoints: vec![AT.to_owned()],
                zid: config_zid(Side::Client.id()),
                lease_ms: 60_000,
                ..client_config()
            },
        )
        .expect("the client opens"),
    );
    assert_eq!(
        program.groups_of(Side::Node),
        1,
        "the node joined its group"
    );
    let stalled = Instant::now() + STALL;
    while node.faces_up() < 1 {
        assert!(Instant::now() < stalled, "STALL: the node holds no client");
        std::thread::sleep(Duration::from_millis(5));
    }
    let up_at_client = hear(&client, "demo/grp/up");
    let up_at_node = hear(&node, "demo/grp/up");
    let down_at_member = hear(&member, "demo/grp/down");
    put_until_heard(
        &member,
        "demo/grp/up",
        b"up",
        &up_at_client,
        "the member's put did not reach the client",
    );
    put_until_heard(
        &client,
        "demo/grp/down",
        b"down",
        &down_at_member,
        "the client's put did not reach the member",
    );
    let stalled = Instant::now() + STALL;
    while up_at_node.lock().unwrap().is_empty() {
        assert!(
            Instant::now() < stalled,
            "STALL: the node's subscriber heard nothing of the group"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        node.takes.record_hands[RecordKind::Push as usize].load(Ordering::SeqCst),
        0,
        "every Push the node read was its router's to route"
    );
    drop(client);
    drop(member);
    drop(node);
}

/// Declare a queryable of `engine` on `key` that answers nothing: how many queries it was handed.
#[cfg(all(feature = "query", feature = "queryable"))]
fn asked(engine: &Engine, key: &str) -> Arc<std::sync::atomic::AtomicUsize> {
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let into = Arc::clone(&asked);
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::queryable(
                Locality::Any,
                false,
                false,
                // The row let go of unanswered ends the query with its Final.
                wz_capi_port::QueryableSink::shared(
                    move |_: &wz_session_core::query_sink::QueryRef<'_>,
                          _: wz_capi_port::QueryRow,
                          _: wz_capi_port::QblId| {
                        into.fetch_add(1, Ordering::SeqCst);
                    },
                ),
            ),
        )
        .expect("the queryable is declared");
    asked
}

/// A member's query on the group reaches a client's queryable and the node's own through the node's
/// router, which routes it as it routes what its multicast face brings in; the replies it draws
/// are the router's to drop, as the querier is a member no face of the router reaches. The node's
/// session hands no Request of its own, so its queryable is asked by the router alone. Turned red
/// by a group's read that hands a member's Request to the session where the router routes it
/// (`DirectSink::routes_group_record`).
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_members_query_reaches_a_client_through_the_node() {
    use wz_capi_port::{GetAsk, GetOf, ReplyCallback};
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyRef;

    let program = Arc::new(Program::default());
    let node = Stepped::new(
        open_on(&program, Side::Node, node_config(vec![join(GROUP, 0)]))
            .expect("a node that joins one group opens"),
    );
    let member = Stepped::new(
        open_on(
            &program,
            Side::Member,
            member_config(Side::Member.id(), GROUP),
        )
        .expect("the member opens"),
    );
    let client = Stepped::new(
        open_on(
            &program,
            Side::Client,
            CoopConfig {
                endpoints: vec![AT.to_owned()],
                zid: config_zid(Side::Client.id()),
                lease_ms: 60_000,
                ..client_config()
            },
        )
        .expect("the client opens"),
    );
    let stalled = Instant::now() + STALL;
    while node.faces_up() < 1 {
        assert!(Instant::now() < stalled, "STALL: the node holds no client");
        std::thread::sleep(Duration::from_millis(5));
    }
    let at_client = asked(&client, "demo/grp/**");
    let at_node = asked(&node, "demo/grp/**");
    let mut opts = QueryOptions::get();
    opts.allowed_destination = Locality::Remote;
    opts.timeout_ms = 1_000;
    let stalled = Instant::now() + STALL;
    while at_client.load(Ordering::SeqCst) == 0 || at_node.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < stalled,
            "STALL: the member's query reached the client {} times and the node {} times",
            at_client.load(Ordering::SeqCst),
            at_node.load(Ordering::SeqCst),
        );
        // A get asked before the member has heard the node's join asks nobody, and is asked again.
        let _ = member.get(
            GetAsk {
                keyexpr: "demo/grp/ask",
                wire: &WireKey::literal(),
                of: GetOf::Query(&opts.ask()),
            },
            None,
            ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        node.takes.record_hands[RecordKind::Request as usize].load(Ordering::SeqCst),
        0,
        "every Request the node read was its router's to route"
    );
    drop(client);
    drop(member);
    drop(node);
}

/// A rule of `flow` that denies a put on `key` to every face, narrowed to the links on the NIC
/// `iface`.
#[cfg(feature = "access-acl-multicast")]
fn denying_on(
    flow: wz_router_core::interceptor::AclFlow,
    key: &str,
    iface: &str,
) -> wz_router_core::interceptor::AclRule {
    use wz_router_core::interceptor::{AclMessage, AclRule, Permission, SubjectSelector};
    AclRule {
        subject: SubjectSelector::Any,
        key_exprs: vec![key.to_owned()],
        messages: vec![AclMessage::Put],
        flow,
        permission: Permission::Deny,
        link_protocols: Vec::new(),
        interfaces: vec![iface.to_owned()],
        usernames: Vec::new(),
        cert_common_names: Vec::new(),
    }
}

/// A node that governs its group (`govern-multicast`) judges what the group brings and what it
/// sends the group by its router's rules, the group's link the subject, read off the NIC the group
/// is joined on (`lan7`): a rule narrowed to that NIC denies, one narrowed to another NIC
/// (`eth9`) leaves the group alone, each way. Turned red by a router told no link of its group
/// (`Session::route_groups`), which holds every narrowed rule as one that may judge the group,
/// and by a node's open that refuses the policy beside a group.
#[cfg(feature = "access-acl-multicast")]
#[test]
fn a_node_that_governs_its_group_judges_it_by_the_groups_link() {
    use wz_router_core::interceptor::{
        AclConfig, AclFlow, AclPolicy, InterceptorConfig, Permission,
    };

    let program = Arc::new(Program::default());
    let config = CoopConfig {
        traffic_policy: Some(
            InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
                default_permission: Permission::Allow,
                rules: vec![
                    denying_on(AclFlow::Ingress, "demo/grp/up/**", "eth9"),
                    denying_on(AclFlow::Ingress, "demo/grp/up/secret", "lan7"),
                    denying_on(AclFlow::Egress, "demo/grp/down/**", "eth9"),
                    denying_on(AclFlow::Egress, "demo/grp/down/secret", "lan7"),
                ],
            })),
        ),
        ..node_config(vec![join(GROUP, 0)])
    };
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_govern_multicast(wz_session_core::policy::GovernMulticast::On)
        .expect("a build carrying access-acl-multicast admits it on");
    let node = Stepped::new(
        open_under(&program, Side::Node, config, policy)
            .expect("a node that governs its one group opens"),
    );
    let member = Stepped::new(
        open_on(
            &program,
            Side::Member,
            member_config(Side::Member.id(), GROUP),
        )
        .expect("the member opens"),
    );
    let client = Stepped::new(
        open_on(
            &program,
            Side::Client,
            CoopConfig {
                endpoints: vec![AT.to_owned()],
                zid: config_zid(Side::Client.id()),
                lease_ms: 60_000,
                ..client_config()
            },
        )
        .expect("the client opens"),
    );
    let stalled = Instant::now() + STALL;
    while node.faces_up() < 1 {
        assert!(Instant::now() < stalled, "STALL: the node holds no client");
        std::thread::sleep(Duration::from_millis(5));
    }
    let up_at_client = hear(&client, "demo/grp/up/**");
    let down_at_member = hear(&member, "demo/grp/down/**");
    put_until_heard(
        &member,
        "demo/grp/up",
        b"up",
        &up_at_client,
        "the member's put, which no rule of the group's NIC denies, did not reach the client",
    );
    put_until_heard(
        &client,
        "demo/grp/down",
        b"down",
        &down_at_member,
        "the client's put, which no rule of the group's NIC denies, did not reach the member",
    );
    // Each secret put is sent before a put the same way that is heard, on one path in order: once
    // the later one is heard, the secret one was judged.
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    member
        .publish_on_wire_all(
            "demo/grp/up/secret",
            &WireKey::literal(),
            b"up-secret",
            &remote,
        )
        .expect("a put the transport carries");
    client
        .publish_on_wire_all(
            "demo/grp/down/secret",
            &WireKey::literal(),
            b"down-secret",
            &remote,
        )
        .expect("a put the transport carries");
    put_until_heard(
        &member,
        "demo/grp/up",
        b"up-after",
        &up_at_client,
        "the member's later put",
    );
    put_until_heard(
        &client,
        "demo/grp/down",
        b"down-after",
        &down_at_member,
        "the client's later put",
    );
    assert!(
        !up_at_client
            .lock()
            .unwrap()
            .iter()
            .any(|got| got == b"up-secret"),
        "the ingress rule of the group's NIC denied the member's secret put"
    );
    assert!(
        !down_at_member
            .lock()
            .unwrap()
            .iter()
            .any(|got| got == b"down-secret"),
        "the egress rule of the group's NIC denied the client's secret put"
    );
    drop(client);
    drop(member);
    drop(node);
}

/// A node tells its router what its group's members declare and which of them are routers, as the
/// tokio engine's group loop does (`FaceRouter::set_mcast_group_subs`,
/// `FaceRouter::set_mcast_group_members`): a client that watches a key is told of the subscriber
/// a member of the group declared on it, through the node, and the router counts the other node on
/// the group among its gateways. Turned red by a node that tells its router neither
/// (`Session::tell_group_members`).
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_node_tells_its_router_its_groups_subscribers_and_routers() {
    use wz_capi_port::{FilterPlane, MatchingSink};

    let program = Arc::new(Program::default());
    let node = Stepped::new(
        open_on(&program, Side::Node, node_config(vec![join(GROUP, 0)]))
            .expect("a node that joins one group opens"),
    );
    let member = Stepped::new(
        open_on(
            &program,
            Side::Member,
            member_config(Side::Member.id(), GROUP),
        )
        .expect("the member opens"),
    );
    let client = Stepped::new(
        open_on(
            &program,
            Side::Client,
            CoopConfig {
                endpoints: vec![AT.to_owned()],
                zid: config_zid(Side::Client.id()),
                lease_ms: 60_000,
                ..client_config()
            },
        )
        .expect("the client opens"),
    );
    let stalled = Instant::now() + STALL;
    while node.faces_up() < 1 {
        assert!(Instant::now() < stalled, "STALL: the node holds no client");
        std::thread::sleep(Duration::from_millis(5));
    }
    let told = Arc::new(Mutex::new(Vec::<bool>::new()));
    let into = Arc::clone(&told);
    client
        .declare_matching_listener_in(
            FilterPlane::Subscribers,
            "demo/grp/sub/**",
            MatchingSink::shared(move |matching: bool| into.lock().unwrap().push(matching)),
            Locality::Remote,
        )
        .expect("the client declares the listener");
    let _at_member = hear(&member, "demo/grp/sub/x");
    let stalled = Instant::now() + STALL;
    while node.router_group_subs_peak() != Some(1) {
        assert!(
            Instant::now() < stalled,
            "STALL: the node's router holds {:?} keys of its group's subscribers",
            node.router_group_subs_peak()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let stalled = Instant::now() + STALL;
    while !told.lock().unwrap().contains(&true) {
        assert!(
            Instant::now() < stalled,
            "STALL: the client was not told of the member's subscriber"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        node.router_group_member_peak(),
        Some(0),
        "a peer of the group is no gateway of it"
    );
    let gateway = Stepped::new(
        open_on(
            &program,
            Side::Gateway,
            CoopConfig {
                listen: Vec::new(),
                zid: config_zid(Side::Gateway.id()),
                ..node_config(vec![join(GROUP, 0)])
            },
        )
        .expect("a second node on the group opens"),
    );
    let stalled = Instant::now() + STALL;
    while node.router_group_member_peak() != Some(1) {
        assert!(
            Instant::now() < stalled,
            "STALL: the node's router counts {:?} routers on its group",
            node.router_group_member_peak()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(gateway);
    drop(client);
    drop(member);
    drop(node);
}

/// A node that joins a second group is refused by the second's row before any group is joined:
/// its router holds one group as a face. The CONTROL is the same two groups taken by a peer, which
/// holds its groups beside one another. Turned red by a node's open that admits the second group
/// (`admit_node_groups`).
#[test]
fn a_node_that_joins_a_second_group_is_refused_by_its_row() {
    let program = Arc::new(Program::default());
    let refused = open_on(
        &program,
        Side::Node,
        node_config(vec![join(GROUP, 0), join(SECOND_GROUP, 1)]),
    )
    .err();
    assert_eq!(
        refused,
        Some(OpenError::Group(EndpointRefusal::new(
            EndpointAt::Group(1),
            Refusal::SecondGroup,
        )))
    );
    assert_eq!(program.groups_of(Side::Node), 0, "no group was joined");
    let mut peer = member_config(Side::Member.id(), GROUP);
    peer.groups.push(join(SECOND_GROUP, 1));
    let peer = open_on(&program, Side::Member, peer).expect("a peer joins both groups");
    assert_eq!(program.groups_of(Side::Member), 2, "the peer joined both");
    SessionDrive::close(&*peer);
}
