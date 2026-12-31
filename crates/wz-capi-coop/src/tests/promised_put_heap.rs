// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a put sent under promises of its faces' room allocates: a put to a set of nodes
//! (`publish-targets`) and one to all of its faces or none (`atomic-tx`), from a listener to the
//! two nodes that dialled it. The put is made on the test's thread and counted apart from what the
//! stand-ins of the simulated world (`tests::sim`) do with it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::WireKey;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::SESSION_FIXED_STORAGE;
use wz_session_core::WhatAmI;

use super::redial_heap::{counted, FIRST_MESSAGE_BLOCKS};
use super::sim::{each_seed, IpEngine, Sim, StandIn};
use super::{client_config, config_zid, CatchAll, Command};
use crate::{CoopConfig, EngineHold};

/// The key the puts name.
const KEY: &str = "demo/heap/promised";

/// The payloads of the two puts of a run, one a frame carries each, which tell the puts apart.
const PLAIN: &[u8] = b"plain";
const BESIDE: &[u8] = b"with metadata";

/// The attachment that has a put written with its metadata's fields and not as a plain one.
const ATTACHMENT: &[u8] = b"beside";

/// The ids of the two nodes that dial the listener.
const NODES: [u8; 2] = [0xc1, 0xc2];

/// What the links of the two nodes take of the heap at each put of a run: the listener told the
/// nodes nothing before the first, so it is the first message each link sends.
const BY_THE_LINKS: [u64; 2] = [FIRST_MESSAGE_BLOCKS * NODES.len() as u64, 0];

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// A listener under `policy` and the two nodes that dialled it, their faces up and a subscriber of
/// each on [`KEY`] heard by the listener.
fn listening(sim: &Sim, policy: SessionPolicy) -> (EngineHold<IpEngine>, [StandIn; 2]) {
    let at = host(2);
    let listener = sim
        .open_ip_keyed(
            at,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{at}:0")]),
            policy,
            crate::OpenKeyIds::none(),
        )
        .expect("the session opens");
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let to: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let nodes = [(3, NODES[0]), (4, NODES[1])].map(|(last, zid)| {
        sim.tcp_stand_in_dialling_with(host(last), to, zid, WhatAmI::Client, CatchAll::Held)
    });
    sim.reads_until(&listener, "CONTROL: both faces", || {
        sim.turn();
        listener.faces_up() == 2
    });
    for node in &nodes {
        node.send(Command::DeclareSubscriber(1, KEY));
    }
    sim.rest(&listener);
    (listener, nodes)
}

/// The blocks of the heap each put of `stated` took: a plain one and one with an attachment, each
/// carried by one frame, the most a link whose ring holds one batch promises, and heard by both
/// nodes.
fn puts_counted(
    sim: &Sim,
    listener: &EngineHold<IpEngine>,
    nodes: &[StandIn; 2],
    stated: &PublishOptions<'_>,
) -> [u64; 2] {
    let plain = stated
        .clone()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block);
    let with_attachment = plain.clone().with_attachment(ATTACHMENT);
    [(PLAIN, &plain), (BESIDE, &with_attachment)].map(|(value, options)| {
        let mut sent = None;
        let blocks = counted(|| {
            sent = Some(listener.publish_on_wire_all(KEY, &WireKey::literal(), value, options));
        });
        assert_eq!(sent, Some(Ok(0)), "the put is sent");
        sim.rest(listener);
        for node in nodes {
            assert_eq!(
                node.seen(|seen| seen.samples.last().map(|(_, heard)| heard.clone())),
                Some(value.to_vec()),
                "CONTROL: a node hears the put of {} B",
                value.len()
            );
        }
        blocks
    })
}

/// A put to a set of nodes takes nothing of the heap where the build fixes a session's storage at
/// its open (`SESSION_FIXED_STORAGE`, as the C library's builds do): each face's promise is kept
/// in the publish's own rows, and its Push is written from the put's parts, one with metadata as a
/// plain one ([`BY_THE_LINKS`] is what a pipeline's links take of their own). CONTROL, in every
/// build: each put is heard by both nodes. Turned red by a promise that keeps an owned Push, or by
/// a row of the pass made of the heap.
#[cfg(feature = "publish-targets")]
#[test]
fn a_put_to_a_set_of_nodes_takes_nothing_of_the_heap() {
    use wz_session_core::peer_target::{TargetNodes, MAX_PEER_ID_BYTES};

    let set = NODES.map(|byte| {
        let mut id = [0u8; MAX_PEER_ID_BYTES];
        let zid = config_zid(byte).expect("the config's id");
        id[..zid.len()].copy_from_slice(&zid);
        id
    });
    let stated =
        PublishOptions::put().with_target_nodes(TargetNodes::new(&set).expect("a set of nodes"));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, nodes) = listening(&sim, SessionPolicy::defaults());
        let blocks = puts_counted(&sim, &listener, &nodes, &stated);
        if SESSION_FIXED_STORAGE {
            assert_eq!(
                blocks, BY_THE_LINKS,
                "a plain put and one with an attachment (seed {seed:#x})"
            );
        }
    });
}

/// A put to all of its faces or none takes nothing of the heap, as one to a set of nodes does.
/// Turned red as that one is.
#[cfg(wz_atomic_tx)]
#[test]
fn a_put_to_all_of_its_faces_or_none_takes_nothing_of_the_heap() {
    let stated = PublishOptions::put().with_atomic_tx();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut policy = SessionPolicy::defaults();
        policy
            .select_multi_route_atomic_tx(wz_session_core::policy::MultiRouteAtomicTx::On)
            .expect("the test build's domain holds every value");
        let (listener, nodes) = listening(&sim, policy);
        let blocks = puts_counted(&sim, &listener, &nodes, &stated);
        if SESSION_FIXED_STORAGE {
            assert_eq!(
                blocks, BY_THE_LINKS,
                "a plain put and one with an attachment (seed {seed:#x})"
            );
        }
    });
}
