// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node's group as a face of its router, over a transport the program supplies: a node
//! (`CoopConfig::node`) that listens for a client and joins a group a member of its own joins
//! routes between them, every session stepped by the test's turns on the simulated world's clock
//! and entropy (`group_stack::Turns`), so a run is a function of its seed and the test's calls.
//! The client and the member hold no link to each other, so what each puts reaches the other only
//! through the node's router.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use wz_capi_port::group::GroupJoin;
use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::driver_loop::RecordKind;
use wz_session_core::link_restriction::LinkSlot;
use wz_session_core::locality::Locality;
use wz_session_core::program_storage::Loose;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::group_stack::{member_config, source, Turns, WorldMember, GROUP};
use super::{app_links, client_config, config_zid};
use crate::{CoopConfig, EndpointAt, EndpointRefusal, EngineHold, OpenError, Refusal};

type Engine = WorldMember;

/// The seed of every world here.
const SEED: u64 = 0x2e0_9a1c;

/// How many turns apart a wait sends its put or its get again.
const AGAIN_EVERY: usize = 10;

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
    #[cfg(feature = "key-matching-listener")]
    Gateway,
}

impl Side {
    /// The session's zid, and the host part of the address its group datagrams come from.
    fn id(self) -> u8 {
        match self {
            Self::Node => 0xa1,
            Self::Member => 0xb2,
            Self::Client => 0xc3,
            #[cfg(feature = "key-matching-listener")]
            Self::Gateway => 0xd4,
        }
    }
}

/// The program under the three sessions: each one's transport, the node's port, the link on the
/// other side each stream link carries its bytes to, and the group links, each datagram sent on
/// one handed to every other side's, from the sender's address, as a group socket hands it in.
#[derive(Default)]
struct Program {
    transports: Mutex<HashMap<Side, Loose<AppTransport>>>,
    port: Mutex<Option<LinkHandle>>,
    peers: Mutex<HashMap<(Side, LinkHandle), (Side, LinkHandle)>>,
    groups: Mutex<Vec<(Side, LinkHandle)>>,
    /// Each datagram a session sent on a group, with the session.
    #[cfg(feature = "group-key-form")]
    said: Mutex<Vec<(Side, Vec<u8>)>>,
}

impl Program {
    /// The transport of the session on `side`, while it lasts.
    fn transport(&self, side: Side) -> Option<TransportHold> {
        let transports = self.transports.lock().unwrap();
        let held = *transports.get(&side)?;
        // SAFETY: an entry names a transport whose storage stands (`End`'s drop removes it), and
        // the lock is held until the hold is made.
        unsafe { held.hold() }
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

impl Drop for End {
    fn drop(&mut self) {
        // The transport is going, its holds gone: no entry names it after this, though a test
        // failed under a lock.
        self.0
            .transports
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            // SAFETY: an entry names a transport whose storage stands: each other one's was
            // removed at its own drop, and this one's stands until this drop returns.
            .retain(|_, held| unsafe { held.is_held() });
    }
}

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
            #[cfg(feature = "group-key-form")]
            program.said.lock().unwrap().push((*side, bytes.to_vec()));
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

/// Open a session on `side` of `program` with `config`, its transport the program's, stepped by
/// each of `turns` from here.
fn open_on(
    turns: &Turns,
    program: &Arc<Program>,
    side: Side,
    config: crate::tests::Stated,
) -> Result<EngineHold<Engine>, OpenError> {
    let policy = crate::engine::resolve_policy(&config);
    open_under(turns, program, side, config, policy)
}

/// [`open_on`], the session running under `policy`.
fn open_under(
    turns: &Turns,
    program: &Arc<Program>,
    side: Side,
    config: crate::tests::Stated,
    policy: wz_session_core::policy::SessionPolicy,
) -> Result<EngineHold<Engine>, OpenError> {
    open_holding(
        turns,
        program,
        side,
        config,
        policy,
        crate::OpenKeyIds::none(),
    )
}

/// [`open_under`], the session holding `key_ids`.
fn open_holding(
    turns: &Turns,
    program: &Arc<Program>,
    side: Side,
    config: crate::tests::Stated,
    policy: wz_session_core::policy::SessionPolicy,
    key_ids: crate::OpenKeyIds,
) -> Result<EngineHold<Engine>, OpenError> {
    let transport = AppTransport::over_port(
        AppLinkTable::new(),
        End(Arc::clone(program), side),
        Some(crate::calling_thread),
    );
    program
        .transports
        .lock()
        .unwrap()
        .insert(side, TransportHold::loose(&transport));
    let links = app_links(SessionTransport::new(transport, &config.limits));
    turns.open_links_begun(links, config, policy, key_ids)
}

/// The join of `endpoint` in the slot `row`, as the member joins its group.
fn join(endpoint: &str, row: usize) -> GroupJoin {
    let mut join = member_config(Side::Member.id(), GROUP).groups.remove(0);
    join.endpoint = endpoint.to_owned();
    join.slot = LinkSlot::group(row);
    join
}

/// A router node that listens on [`AT`] and joins `groups`.
fn node_config(groups: Vec<GroupJoin>) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Router,
            lease_ms: 60_000,
            node: Some(crate::NodeAsk {
                south: wz_session_core::region_partition::SouthPartition::Auto,
                timestamping: wz_node_time::node_clock::TimestampingEnabled::default(),
                runtime_limits: wz_session_core::limits::RuntimeLimits::BUILD,
                drop_future_timestamp: false,
                interest_timeout: None,
                link_weights: Default::default(),
            }),
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(Side::Node.id()),
            ..asks
        })
        .joining(groups)
        .listen(vec![AT.to_owned()])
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
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the subscriber is declared");
    heard
}

/// Put `payload` on `key` from `engine` every [`AGAIN_EVERY`] turns of `turns` until `heard` holds
/// it, named stalled with `what`: the node routes the put once the declaration that draws it
/// reached it.
fn put_until_heard(
    turns: &Turns,
    engine: &Engine,
    key: &str,
    payload: &[u8],
    heard: &Heard,
    what: &str,
) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let mut turn = 0usize;
    turns.until(what, || {
        if heard.lock().unwrap().iter().any(|got| got == payload) {
            return true;
        }
        if turn.is_multiple_of(AGAIN_EVERY) {
            engine
                .publish_on_wire_all(key, &WireKey::literal(), payload, &remote)
                .expect("a put the transport carries");
        }
        turn += 1;
        false
    });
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
    let config = node_config(vec![join(GROUP, 0)]);
    let policy = crate::engine::resolve_policy(&config);
    routes_between_its_group_and_a_client(config, policy);
}

/// A node whose group's keys go by the list its members share routes between the group and a client
/// that holds none, as [`a_node_routes_between_its_group_and_a_client`]: the member's subscriber,
/// declared by a number, draws the client's put, and the member's put by a number reaches the client
/// under its key. What the node relays to the group it says whole, so the CONTROL is the one key whose
/// text no member said. Turned red by a router told what a member says before its numbers are read by
/// the list (`multicast_dispatch::MemberKeys`).
#[cfg(feature = "group-key-form")]
#[test]
fn a_node_routes_what_its_group_says_by_the_shared_list() {
    use wz_session_core::policy::{GroupKeyForm, SessionPolicy};
    use wz_session_core::shared_key_ids::KeyIds;
    let shared = |config: &crate::tests::Stated| -> SessionPolicy {
        let mut policy = crate::engine::resolve_policy(config);
        policy
            .select_group_key_form(GroupKeyForm::Shared)
            .expect("the test build's domain holds both");
        policy
    };
    let config = node_config(vec![join(GROUP, 0)]);
    let (node, member) = (
        shared(&config),
        shared(&member_config(Side::Member.id(), GROUP)),
    );
    let program = routes_between_its_group_holding(config, node, member, || {
        let list = [(1, "demo/grp/up"), (2, "demo/grp/down")];
        crate::OpenKeyIds::shared(KeyIds::new(list).expect("a valid list"))
    });
    let said = program.said.lock().unwrap();
    let carried = |by: Side, text: &[u8]| {
        said.iter().any(|(side, datagram)| {
            *side == by && datagram.windows(text.len()).any(|at| at == text)
        })
    };
    assert!(
        carried(Side::Node, b"demo/grp/down"),
        "CONTROL: what the router relays"
    );
    for key in [b"demo/grp/up".as_slice(), b"demo/grp/down"] {
        assert!(!carried(Side::Member, key), "the member's go by number");
    }
}

/// A peer whose document has it listen and join a group routes between the group and a client of
/// it, as a router does ([`a_node_routes_between_its_group_and_a_client`]): upstream's peer routes
/// by its role alone. Turned red by a group that keeps the peer the document opens from being a
/// node (`open_plan::opens_as_node`), whose client then hears that peer alone.
#[cfg(all(feature = "open-plan", feature = "interest-answer"))]
#[test]
fn a_peer_in_a_group_routes_between_it_and_a_client() {
    let document = format!(
        r#"{{ mode: "peer", listen: {{ endpoints: ["{AT}", "{GROUP}"] }}, scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }} }}"#
    );
    let planned = crate::open_plan::tests::opened(&document, Some("peer"), &[]);
    assert_eq!(planned.config.whatami, WhatAmI::Peer);
    let config = client_config()
        .with(|config| CoopConfig {
            lease_ms: 60_000,
            // What the rows of the build's own limits hold, as the program's other sessions do.
            batch_size: config.batch_size,
            idle_wait_ms: config.idle_wait_ms,
            ..planned.config
        })
        .asking(|_| crate::OpenAsks {
            zid: config_zid(Side::Node.id()),
            ..planned.asks
        })
        .joining(vec![join(GROUP, 0)])
        .listen(vec![AT.to_owned()]);
    routes_between_its_group_and_a_client(config, planned.policy);
}

/// A session opened with `config` under `policy`, which listens on [`AT`] and joins [`GROUP`], hands
/// a put of the group's member to a client of it and to its own subscriber, and the client's to the
/// member, none of them read as its session's own.
fn routes_between_its_group_and_a_client(
    config: crate::tests::Stated,
    policy: wz_session_core::policy::SessionPolicy,
) {
    let member = crate::engine::resolve_policy(&member_config(Side::Member.id(), GROUP));
    let _ = routes_between_its_group_holding(config, policy, member, crate::OpenKeyIds::none);
}

/// [`routes_between_its_group_and_a_client`], the node and the member of its group, which runs under
/// `of_member`, each holding `key_ids`.
fn routes_between_its_group_holding(
    config: crate::tests::Stated,
    policy: wz_session_core::policy::SessionPolicy,
    of_member: wz_session_core::policy::SessionPolicy,
    key_ids: impl Fn() -> crate::OpenKeyIds,
) -> Arc<Program> {
    let bridge = Bridge::open(config, policy, of_member, key_ids);
    let Bridge {
        turns,
        program,
        node,
        member,
        client,
    } = &bridge;
    let up_at_client = hear(client, "demo/grp/up");
    let up_at_node = hear(node, "demo/grp/up");
    let down_at_member = hear(member, "demo/grp/down");
    put_until_heard(
        turns,
        member,
        "demo/grp/up",
        b"up",
        &up_at_client,
        "the member's put did not reach the client",
    );
    put_until_heard(
        turns,
        client,
        "demo/grp/down",
        b"down",
        &down_at_member,
        "the client's put did not reach the member",
    );
    turns.until("the node's subscriber heard nothing of the group", || {
        !up_at_node.lock().unwrap().is_empty()
    });
    assert_eq!(
        node.takes.record_hands[RecordKind::Push as usize].load(Ordering::SeqCst),
        0,
        "every Push the node read was its router's to route"
    );
    Arc::clone(program)
}

/// A node, a member of its group and a client of it, each up with the node.
///
/// The sessions go before what they are stepped by, as the fields are dropped in order.
struct Bridge {
    client: EngineHold<Engine>,
    member: EngineHold<Engine>,
    node: EngineHold<Engine>,
    program: Arc<Program>,
    turns: Turns,
}

impl Bridge {
    /// A node of `config` under `policy` and a member under `of_member`, each holding `key_ids`, and
    /// a client.
    fn open(
        config: crate::tests::Stated,
        policy: wz_session_core::policy::SessionPolicy,
        of_member: wz_session_core::policy::SessionPolicy,
        key_ids: impl Fn() -> crate::OpenKeyIds,
    ) -> Self {
        let turns = Turns::new(SEED);
        let program = Arc::new(Program::default());
        let node = open_holding(&turns, &program, Side::Node, config, policy, key_ids())
            .expect("a node that joins one group opens");
        let member = open_holding(
            &turns,
            &program,
            Side::Member,
            member_config(Side::Member.id(), GROUP),
            of_member,
            key_ids(),
        )
        .expect("the member opens");
        let client = open_on(
            &turns,
            &program,
            Side::Client,
            client_config()
                .with(|config| CoopConfig {
                    lease_ms: 60_000,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(Side::Client.id()),
                    ..asks
                })
                .dial(vec![AT.to_owned()]),
        )
        .expect("the client opens");
        assert_eq!(
            program.groups_of(Side::Node),
            1,
            "the node joined its group"
        );
        turns.until("the link between the node and the client", || {
            node.faces_up() >= 1 && client.faces_up() >= 1
        });
        // A member that names keys by a list does once its opening passed.
        turns.passes(5_500);
        turns.for_ms(200);
        Self {
            turns,
            program,
            node,
            member,
            client,
        }
    }
}

/// A put a node's read routes to its group reaches the member once, at whichever of its reads of the clock
/// the node finds itself kept from running for longer than its lease: the JOIN that ends the silence goes
/// ahead of it, whoever sends that. The CONTROL is how many reads were tried. Turned red by a relay that
/// lets go of the group's sends ahead of that JOIN alone, which holds them anew (`GroupTx::relay`).
#[cfg(all(
    wz_group_beside,
    wz_keeps_between,
    feature = "keep-alive-after-send",
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "query-replies-with-final"
))]
#[test]
fn a_put_routed_as_a_silence_past_the_lease_ends_reaches_the_member() {
    const DOWN: &str = "demo/grp/down";
    let config = node_config(vec![join(GROUP, 0)]);
    let policy = crate::engine::resolve_policy(&config);
    let of_member = crate::engine::resolve_policy(&member_config(Side::Member.id(), GROUP));
    let bridge = Bridge::open(config, policy, of_member, crate::OpenKeyIds::none);
    let heard = hear(&bridge.member, DOWN);
    put_until_heard(
        &bridge.turns,
        &bridge.client,
        DOWN,
        b"0",
        &heard,
        "the client's put did not reach the member",
    );
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let (mut reads, mut wrong) = (0, Vec::new());
    loop {
        // The members met anew, and nothing under way.
        bridge.turns.for_ms(1_700);
        heard.lock().unwrap().clear();
        (bridge.client)
            .publish_on_wire_all(DOWN, &WireKey::literal(), b"1", &remote)
            .expect("a put the transport carries");
        let came = bridge.turns.turns_stalled(2, reads, 25_000);
        bridge.turns.for_ms(200);
        let heard = heard.lock().unwrap();
        if *heard != [b"1".to_vec()] {
            wrong.push((reads, heard.clone()));
        }
        if !came {
            break;
        }
        reads += 1;
    }
    assert!(reads > 10, "CONTROL: {reads}");
    assert!(wrong.is_empty(), "of {reads}: {wrong:?}");
}

/// What the router hands a group whose send place another send holds, for as long as its chain takes.
#[cfg(wz_read_leaves)]
mod behind_a_send {
    use wz_runtime_coop::sync::NoFaceWait;

    use super::*;

    const DOWN: &str = "demo/grp/down";

    fn put(engine: &Engine, value: &[u8]) {
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        engine
            .publish_on_wire_all(DOWN, &WireKey::literal(), value, &remote)
            .expect("a put the transport carries");
    }

    /// The bridge, and what its member hears on [`DOWN`], nothing yet of what the tests put.
    fn standing() -> (Bridge, Heard) {
        let config = node_config(vec![join(GROUP, 0)]);
        let policy = crate::engine::resolve_policy(&config);
        let of_member = crate::engine::resolve_policy(&member_config(Side::Member.id(), GROUP));
        let bridge = Bridge::open(config, policy, of_member, crate::OpenKeyIds::none);
        // A read of the library's: a send of a session the program steps never waits with the place
        // held, so that session's step waits for it.
        bridge.node.driven_by_the_library();
        let heard = hear(&bridge.member, DOWN);
        put_until_heard(
            &bridge.turns,
            &bridge.client,
            DOWN,
            b"0",
            &heard,
            "the client's put did not reach the member",
        );
        bridge.turns.for_ms(200);
        heard.lock().unwrap().clear();
        (bridge, heard)
    }

    /// The node's own put, and the client's, which the node's read routes, are handed to the group
    /// while another send holds its place, and the read goes on: it hands the node's subscriber each of
    /// the client's. The member hears them once the place is let go of, in their order and ahead of the
    /// next. The node's own put comes first, under the bar on a wait for a place, so a router that waits
    /// for it fails there and stops no test. Turned red by a router that waits for the place
    /// (`DirectFace::relay_to_group`), by a row nothing makes due once it is free, and by a later put
    /// that passes over the kept ones.
    #[test]
    fn a_put_routed_behind_a_send_stops_no_read_and_keeps_its_order() {
        let (bridge, at_member) = standing();
        let at_node = hear(&bridge.node, DOWN);
        bridge.turns.for_ms(200);
        let held = bridge.node.holding_the_group_place(|| {
            {
                let _bar = NoFaceWait::enter();
                put(&bridge.node, b"1");
            }
            let read = || {
                for value in [b"2", b"3"] {
                    put(&bridge.client, value);
                    bridge.turns.for_ms(200);
                }
            };
            // The reading thread is another than the one that sends.
            #[cfg(debug_assertions)]
            wz_runtime_coop::sync::RankHeld::on_another_thread(read);
            #[cfg(not(debug_assertions))]
            read();
            (
                at_node.lock().unwrap().clone(),
                at_member.lock().unwrap().clone(),
            )
        });
        let routed = [b"2", b"3"].map(|value| value.to_vec()).to_vec();
        assert_eq!(held, Some((routed, Vec::new())));
        put(&bridge.node, b"4");
        bridge.turns.for_ms(200);
        let all = [b"1", b"2", b"3", b"4"].map(|value| value.to_vec());
        assert_eq!(*at_member.lock().unwrap(), all);
    }

    /// A node that closes with a routed put kept behind a send says it ahead of its Close. Turned red by
    /// a close that leaves it unsaid.
    #[test]
    fn a_put_routed_behind_a_send_goes_ahead_of_the_close() {
        let (bridge, at_member) = standing();
        let held = bridge.node.holding_the_group_place(|| {
            let _bar = NoFaceWait::enter();
            put(&bridge.node, b"1");
        });
        assert!(held.is_some(), "the group has its place");
        SessionDrive::close(&*bridge.node);
        bridge.turns.for_ms(200);
        assert_eq!(*at_member.lock().unwrap(), [b"1".to_vec()]);
    }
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
            wz_capi_port::ListenerAsk::queryable(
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
    use wz_capi_port::{GetOf, ReplyCallback};
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyRef;

    let turns = Turns::new(SEED);
    let program = Arc::new(Program::default());
    let node = open_on(
        &turns,
        &program,
        Side::Node,
        node_config(vec![join(GROUP, 0)]),
    )
    .expect("a node that joins one group opens");
    let member = open_on(
        &turns,
        &program,
        Side::Member,
        member_config(Side::Member.id(), GROUP),
    )
    .expect("the member opens");
    let client = open_on(
        &turns,
        &program,
        Side::Client,
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(Side::Client.id()),
                ..asks
            })
            .dial(vec![AT.to_owned()]),
    )
    .expect("the client opens");
    turns.until("the link between the node and the client", || {
        node.faces_up() >= 1 && client.faces_up() >= 1
    });
    let at_client = asked(&client, "demo/grp/**");
    let at_node = asked(&node, "demo/grp/**");
    let mut opts = QueryOptions::get();
    opts.allowed_destination = Locality::Remote;
    opts.timeout_ms = 1_000;
    let mut turn = 0usize;
    turns.until("the member's query reached the client and the node", || {
        if at_client.load(Ordering::SeqCst) > 0 && at_node.load(Ordering::SeqCst) > 0 {
            return true;
        }
        // A get asked before the member has heard the node's join asks nobody, and is asked again.
        if turn.is_multiple_of(AGAIN_EVERY) {
            let _ = member.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/grp/ask",
                    &WireKey::literal(),
                    GetOf::Query(opts.ask()),
                ),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            );
        }
        turn += 1;
        false
    });
    assert_eq!(
        node.takes.record_hands[RecordKind::Request as usize].load(Ordering::SeqCst),
        0,
        "every Request the node read was its router's to route"
    );
}

/// A member heard before it had any publisher leaves, and comes back with one: its first value, sent ahead
/// of its token, waits at a node that routes its group for what the member keeps, and the older one goes
/// first. The router hands the sample on naming the member and when it came, as the session's own read of a
/// group does (`tests::group`). The CONTROL is the member's next value, which asks nothing. Turned red by a
/// sample the router is handed of no member's life.
#[cfg(all(feature = "advanced", feature = "query", feature = "queryable"))]
#[test]
fn a_member_that_comes_back_is_asked_for_what_it_keeps_at_a_node() {
    use std::sync::atomic::AtomicUsize;
    use wz_ext_pubsub::advanced_contract::AdvancedContract;
    use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
    use wz_ext_pubsub::advanced_subscriber::{
        AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig,
    };
    use wz_session_core::query_sink::{AnswerParts, ReplyMeta};
    use wz_session_core::sample::TimestampHint;

    let id = Side::Member.id();
    let stamp = move |v: u8| TimestampHint::new(u64::from(v) << 32, &[id; 4]).expect("a stamp");
    let puts = |member: &Engine, v: u8| {
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_timestamp(stamp(v));
        member
            .publish_on_wire_all("demo/data", &WireKey::literal(), &[v], &options)
            .expect("a put the group carries");
    };
    let turns = Turns::new(SEED);
    let program = Arc::new(Program::default());
    let node = node_config(vec![join(GROUP, 0)]);
    let node = open_on(&turns, &program, Side::Node, node).expect("the node opens");
    let heard: Heard = Arc::default();
    let into = Arc::clone(&heard);
    let options = AdvancedSubscriberOptions::default()
        .with_history(HistoryConfig::new().detect_late_publishers());
    let _subscriber = EngineSubscriber::declare(&node, "demo/data", options, move |sample| {
        sample.with_view(|view| into.lock().unwrap().push(view.payload.to_vec()));
    })
    .expect("the subscriber declares on the cooperative engine");
    turns.for_ms(200);
    let joins = || {
        let member = open_on(&turns, &program, Side::Member, member_config(id, GROUP))
            .expect("the member opens");
        // Long enough for each to have said its JOIN to the other.
        turns.for_ms(5_500);
        member
    };
    let first = joins();
    puts(&first, 1);
    turns.for_ms(200);
    assert_eq!(*heard.lock().unwrap(), [vec![1]], "CONTROL");
    SessionDrive::close(&*first);
    drop(first);
    turns.for_ms(200);

    let member = joins();
    let mut named = String::new();
    AdvancedContract::default().write_zid(&[id; 4], &mut named);
    let key = publisher_adv_ke("demo/data", &named, "uhlc", None);
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let answers = crate::tests::answering(&member, move |_query, out| {
        count.fetch_add(1, Ordering::SeqCst);
        let meta = ReplyMeta::new();
        out.send(AnswerParts::keyed_meta(
            "demo/data",
            &[2],
            meta.with_timestamp(Some(&stamp(2))),
        ))
        .expect("a reply the query accepts");
    });
    let cache = wz_capi_port::ListenerAsk::queryable(Locality::Remote, false, false, answers);
    let declares = |of| {
        member
            .declare_entity_on_wire(&key, WireKey::literal(), None, of)
            .expect("the member declares");
    };
    declares(cache);
    puts(&member, 3);
    turns.for_ms(500);
    assert_eq!(*heard.lock().unwrap(), [vec![1], vec![2], vec![3]]);
    declares(wz_capi_port::ListenerAsk::token(()));
    turns.for_ms(500);
    let before = asked.load(Ordering::SeqCst);
    puts(&member, 4);
    turns.for_ms(200);
    assert_eq!(heard.lock().unwrap().last(), Some(&vec![4]));
    assert_eq!(asked.load(Ordering::SeqCst), before, "CONTROL");
}

/// A token one of a group declared stands at each of the others until it is taken back, at a node that
/// routes the group and at a member that does not. Turned red by a token looked for among those the router
/// holds alone, which are its links', or among those of links (`Session::token_stands`).
#[cfg(all(feature = "advanced", feature = "query", feature = "liveliness"))]
#[test]
fn a_token_of_a_group_stands_until_it_is_taken_back() {
    use wz_capi_port::SessionApi;

    let turns = Turns::new(SEED);
    let program = Arc::new(Program::default());
    let node = node_config(vec![join(GROUP, 0)]);
    let node = open_on(&turns, &program, Side::Node, node).expect("the node opens");
    let config = member_config(Side::Member.id(), GROUP);
    let member = open_on(&turns, &program, Side::Member, config).expect("the member opens");
    // Long enough for each to have said its JOIN to the other.
    turns.for_ms(5_500);
    for (case, of, at) in [
        ("at the node", &member, &node),
        ("at the member", &node, &member),
    ] {
        let stands = || SessionApi::token_stands(&**at, "demo/*/alive");
        assert!(!stands(), "CONTROL, {case}");
        let token = of
            .declare_entity_on_wire(
                "demo/grp/alive",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .expect("the token is declared");
        turns.for_ms(200);
        assert!(stands(), "{case}");
        of.undeclare_entity(token.id);
        turns.for_ms(200);
        assert!(!stands(), "{case}: taken back");
    }
}

/// A peer's get whose leg on a link its egress rules deny, asked of its group besides, ends with the
/// member's answer, long before its deadline: the leg the gate answered at once is given back at
/// the issue, so the get does not wait for a Final from that link's face, which was sent nothing.
/// The CONTROL is a get on a key no rule denies, which reaches the client and the member. Turned
/// red by a gated leg not given back where the group is asked (`GetSend::told`,
/// `LegNotes::given_back`).
#[cfg(all(feature = "interceptors", feature = "query", feature = "queryable"))]
#[test]
fn a_peers_get_its_gate_answers_on_a_link_ends_with_its_groups_answer() {
    use std::sync::atomic::AtomicUsize;
    use wz_capi_port::{GetOf, ReplyCallback};
    use wz_router_core::interceptor::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig, Permission,
        SubjectSelector,
    };
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyRef;

    /// What a get saw: the key of each reply, and whether its callback is gone, which is when the
    /// get is over.
    #[derive(Default)]
    struct Seen {
        replies: Vec<String>,
        ended: bool,
    }

    /// Owned by the get's callback: the get is over when it is dropped.
    struct Ends(Arc<Mutex<Seen>>);

    impl Drop for Ends {
        fn drop(&mut self) {
            self.0.lock().unwrap().ended = true;
        }
    }

    let turns = Turns::new(SEED);
    let program = Arc::new(Program::default());
    let denying = InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
        default_permission: Permission::Allow,
        rules: vec![AclRule {
            subject: SubjectSelector::Any,
            key_exprs: vec!["demo/grp/secret".to_owned()],
            messages: vec![AclMessage::Query],
            flow: AclFlow::Egress,
            permission: Permission::Deny,
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
            usernames: Vec::new(),
            cert_common_names: Vec::new(),
        }],
    }));
    // A peer, not a node: its get is the session's own, its legs on the links the write's.
    let peer = open_on(
        &turns,
        &program,
        Side::Node,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                lease_ms: 60_000,
                traffic_policy: Some(denying),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(Side::Node.id()),
                ..asks
            })
            .joining(vec![join(GROUP, 0)])
            .listen(vec![AT.to_owned()]),
    )
    .expect("a peer that listens and joins one group opens");
    let member = open_on(
        &turns,
        &program,
        Side::Member,
        member_config(Side::Member.id(), GROUP),
    )
    .expect("the member opens");
    let client = open_on(
        &turns,
        &program,
        Side::Client,
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(Side::Client.id()),
                ..asks
            })
            .dial(vec![AT.to_owned()]),
    )
    .expect("the client opens");
    turns.until("the link between the peer and the client", || {
        peer.faces_up() >= 1 && client.faces_up() >= 1
    });
    let open_at_client = asked(&client, "demo/grp/open");
    let secret_at_client = asked(&client, "demo/grp/secret");
    let at_member = Arc::new(AtomicUsize::new(0));
    let into = Arc::clone(&at_member);
    member
        .declare_entity_on_wire(
            "demo/grp/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Remote,
                false,
                false,
                crate::tests::answering(&member, move |query, out| {
                    into.fetch_add(1, Ordering::SeqCst);
                    out.send(wz_session_core::query_sink::AnswerParts::keyed(
                        query.keyexpr,
                        b"r",
                    ))
                    .expect("a reply on the query's own key");
                }),
            ),
        )
        .expect("the member's queryable is declared");
    // A deadline past every wait here: a get that waits on a leg nobody answers stalls the turns.
    let ask = |keyexpr: &str| {
        let mut opts = QueryOptions::get();
        opts.allowed_destination = Locality::Remote;
        opts.timeout_ms = 600_000;
        let seen = Arc::new(Mutex::new(Seen::default()));
        let ends = Ends(Arc::clone(&seen));
        let issued = peer.issue_get(
            &wz_capi_port::GetOrder::plain(keyexpr, &WireKey::literal(), GetOf::Query(opts.ask())),
            None,
            ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                ends.0.lock().unwrap().replies.push(view.keyexpr.to_owned());
            }),
        );
        (issued, seen)
    };
    let mut turn = 0usize;
    turns.until(
        "CONTROL: the open get reached the client and the member",
        || {
            if open_at_client.load(Ordering::SeqCst) > 0 && at_member.load(Ordering::SeqCst) > 0 {
                return true;
            }
            // A get asked before the peer heard the client's queryable or the member's join asks
            // fewer legs, and is asked again.
            if turn.is_multiple_of(AGAIN_EVERY) {
                let _ = ask("demo/grp/open");
            }
            turn += 1;
            false
        },
    );

    let (issued, seen) = ask("demo/grp/secret");
    assert_eq!(
        issued,
        Ok(2),
        "two legs: the client's link, which its gate answered, and the group"
    );
    turns.until("the denied get to end with the member's answer", || {
        seen.lock().unwrap().ended
    });
    assert_eq!(seen.lock().unwrap().replies, ["demo/grp/secret"]);
    assert_eq!(
        secret_at_client.load(Ordering::SeqCst),
        0,
        "the client was sent no denied query"
    );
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

    let turns = Turns::new(SEED);
    let program = Arc::new(Program::default());
    let config = node_config(vec![join(GROUP, 0)]).with(|config| CoopConfig {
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
        ..config
    });
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_govern_multicast(wz_session_core::policy::GovernMulticast::On)
        .expect("a build carrying access-acl-multicast admits it on");
    let node = open_under(&turns, &program, Side::Node, config, policy)
        .expect("a node that governs its one group opens");
    let member = open_on(
        &turns,
        &program,
        Side::Member,
        member_config(Side::Member.id(), GROUP),
    )
    .expect("the member opens");
    let client = open_on(
        &turns,
        &program,
        Side::Client,
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(Side::Client.id()),
                ..asks
            })
            .dial(vec![AT.to_owned()]),
    )
    .expect("the client opens");
    turns.until("the link between the node and the client", || {
        node.faces_up() >= 1 && client.faces_up() >= 1
    });
    let up_at_client = hear(&client, "demo/grp/up/**");
    let down_at_member = hear(&member, "demo/grp/down/**");
    put_until_heard(
        &turns,
        &member,
        "demo/grp/up",
        b"up",
        &up_at_client,
        "the member's put, which no rule of the group's NIC denies, did not reach the client",
    );
    put_until_heard(
        &turns,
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
        &turns,
        &member,
        "demo/grp/up",
        b"up-after",
        &up_at_client,
        "the member's later put",
    );
    put_until_heard(
        &turns,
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

    let turns = Turns::new(SEED);
    let program = Arc::new(Program::default());
    let node = open_on(
        &turns,
        &program,
        Side::Node,
        node_config(vec![join(GROUP, 0)]),
    )
    .expect("a node that joins one group opens");
    let member = open_on(
        &turns,
        &program,
        Side::Member,
        member_config(Side::Member.id(), GROUP),
    )
    .expect("the member opens");
    let client = open_on(
        &turns,
        &program,
        Side::Client,
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(Side::Client.id()),
                ..asks
            })
            .dial(vec![AT.to_owned()]),
    )
    .expect("the client opens");
    turns.until("the link between the node and the client", || {
        node.faces_up() >= 1 && client.faces_up() >= 1
    });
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
    // The member subscribes only once the client's Interest stands at the node, so the node's
    // router learns the key after the Interest and owes it as a future declaration: the push
    // this test watches, which an Interest that arrives after the key never needs. A stepped
    // world carries a message across in a turn or two.
    turns.for_ms(100);
    assert!(
        !told.lock().unwrap().contains(&true),
        "CONTROL: nothing on the key is declared yet"
    );
    let _at_member = hear(&member, "demo/grp/sub/x");
    turns.until(
        "the node's router holds no key of its group's subscribers",
        || node.router_group_subs_peak() == Some(1),
    );
    turns.until("the client was not told of the member's subscriber", || {
        told.lock().unwrap().contains(&true)
    });
    assert_eq!(
        node.router_group_member_peak(),
        Some(0),
        "a peer of the group is no gateway of it"
    );
    let _gateway = open_on(
        &turns,
        &program,
        Side::Gateway,
        node_config(vec![join(GROUP, 0)])
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(Side::Gateway.id()),
                ..asks
            })
            .listen(Vec::<String>::new()),
    )
    .expect("a second node on the group opens");
    turns.until(
        "the node's router counts no second router on its group",
        || node.router_group_member_peak() == Some(1),
    );
}

/// A node that joins a second group is refused by the second's row before any group is joined:
/// its router holds one group as a face. The CONTROL is the same two groups taken by a peer, which
/// holds its groups beside one another. Turned red by a node's open that admits the second group
/// (`admit_node_groups`).
#[test]
fn a_node_that_joins_a_second_group_is_refused_by_its_row() {
    let turns = Turns::new(SEED);
    let program = Arc::new(Program::default());
    let refused = open_on(
        &turns,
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
    let peer = open_on(&turns, &program, Side::Member, peer).expect("a peer joins both groups");
    assert_eq!(program.groups_of(Side::Member), 2, "the peer joined both");
    SessionDrive::close(&*peer);
}

/// A node whose router holds its group refuses a put that asks what became of its sends, by name and
/// with nothing noted: the router sends the group its copy and no report names it. The CONTROL is
/// the same put asking nothing. Turned red by such a put taken with its group left out of the report
/// (`Session::routes_groups` not read in `Session::put_on_links`).
#[cfg(all(feature = "link-report", feature = "query"))]
#[test]
fn a_node_that_routes_its_group_refuses_a_report_of_a_puts_sends() {
    use wz_capi_port::{FanoutError, StatementNotHonoured};

    let turns = Turns::new(SEED);
    let program = Arc::new(Program::default());
    let node = open_on(
        &turns,
        &program,
        Side::Node,
        node_config(vec![join(GROUP, 0)]),
    )
    .expect("the node opens");
    let put = |options: &PublishOptions<'_>| {
        node.publish_on_wire_all("demo/grp/own", &WireKey::literal(), b"own", options)
    };
    let remote = || PublishOptions::put().with_locality(Locality::Remote);
    assert!(put(&remote()).is_ok(), "CONTROL: a put that asks nothing");
    let report = super::Reported::with_room(2);
    assert_eq!(
        put(&remote().with_link_report(&report)),
        Err(FanoutError::NotHonoured(StatementNotHonoured::LinkReport))
    );
    assert!(report.entries().is_empty(), "nothing noted");
    SessionDrive::close(&*node);
}

#[cfg(feature = "shared-key-ids")]
mod key_ids;
