// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publish addressed to a set of nodes (`publish-targets`): judged once under the take that
//! decides it, sent to the face of each node of the set or to none, and handed to the session's
//! own subscribers once where the set names the session's own node. A listener and the two clients
//! that dialled it, in the simulated world under each seed of its list.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{FanoutError, SessionApi, StatementNotHonoured, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::peer_target::{TargetNodes, MAX_PEER_ID_BYTES};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::session_init_params::SessionZid;
use wz_session_core::sink::SampleRef;

use super::config_zid;
use super::listen::{world_client, world_listener_under};
use super::sim::{each_seed, IpEngine, Sim, SESSION_HOST};

/// A subscriber on `key` of `session` that takes every locality, and how many samples it heard.
fn counting(session: &IpEngine, key: &'static str) -> Arc<AtomicUsize> {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// The id of `zid` as a set of nodes holds it, padded with zero bytes.
fn padded(zid: SessionZid) -> [u8; MAX_PEER_ID_BYTES] {
    let mut id = [0u8; MAX_PEER_ID_BYTES];
    id[..zid.as_slice().len()].copy_from_slice(zid.as_slice());
    id
}

/// What a put to `set` on `key` under `locality` answered.
fn put_to(
    session: &IpEngine,
    key: &str,
    set: &[[u8; MAX_PEER_ID_BYTES]],
    locality: Locality,
) -> Result<usize, FanoutError> {
    let nodes = TargetNodes::new(set).expect("a set of nodes");
    session.publish_on_wire_all(
        key,
        &WireKey::literal(),
        b"v",
        &PublishOptions::put()
            .with_locality(locality)
            .with_target_nodes(nodes),
    )
}

fn unreached() -> Result<usize, FanoutError> {
    Err(FanoutError::NotHonoured(
        StatementNotHonoured::NodesUnreached,
    ))
}

/// A listener puts to sets of the two clients that dialled it: to both, each hears it once; to a
/// client and a node no face reaches, neither hears it and the put answers `NodesUnreached`,
/// while the CONTROL, a plain put after it, is heard by both; to a client under a locality that
/// sends nothing on a link, or to the session's own node under one that keeps it from its own
/// subscribers, none hears it. Where the session hands its own samples to its own subscribers, a
/// set that names its own node beside a client is heard once by its own subscriber and once by
/// that client, and not by the other; a set of its own node alone is heard by its own subscriber
/// alone. Turned red by a set sent to the nodes it reaches and not refused whole
/// (`Session::reaches_every_node` dropped), a put sent to every face (`Reach::reaches_peer`
/// reading no set), or a session's own leg skipped or taken twice (`Session::takes_own_leg`).
#[test]
fn a_put_to_a_set_of_nodes_reaches_each_of_them_once_or_none() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| config.max_faces = 2,
            super::delivering_locally,
        );
        let listener = sim.hand(engine);
        let first = world_client(&sim, &endpoint, 3, 0xc1);
        let second = world_client(&sim, &endpoint, 4, 0xc2);
        let own = counting(&listener, "demo/set/**");
        let heard = [
            counting(&first, "demo/set/**"),
            counting(&second, "demo/set/**"),
        ];
        sim.turns_until("both faces", || listener.faces_up() == 2);
        sim.turns_to_rest();
        let counts = || {
            [
                own.load(Ordering::SeqCst),
                heard[0].load(Ordering::SeqCst),
                heard[1].load(Ordering::SeqCst),
            ]
        };
        let id = |byte| padded(config_zid(byte).expect("the config's id"));
        let (me, x, y) = (id(0xa1), id(0xc1), id(0xc2));
        let nobody = [0xee; MAX_PEER_ID_BYTES];

        assert!(put_to(&listener, "demo/set/both", &[x, y], Locality::Remote).is_ok());
        sim.turns_until("both clients to hear it", || counts() == [0, 1, 1]);
        sim.turns_to_rest();
        assert_eq!(counts(), [0, 1, 1], "each node of the set once");

        assert_eq!(
            put_to(&listener, "demo/set/none", &[x, nobody], Locality::Remote),
            unreached()
        );
        assert_eq!(
            put_to(&listener, "demo/set/none", &[x], Locality::SessionLocal),
            unreached(),
            "a locality that sends nothing on a link reaches no other node"
        );
        assert_eq!(
            put_to(&listener, "demo/set/none", &[me, x], Locality::Remote),
            unreached(),
            "a locality that keeps it from the session's own subscribers"
        );
        listener
            .publish_on_wire_all(
                "demo/set/after",
                &WireKey::literal(),
                b"v",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("CONTROL: a plain put the links carry");
        sim.turns_until("CONTROL: both clients to hear the plain put", || {
            counts() == [0, 2, 2]
        });
        sim.turns_to_rest();
        assert_eq!(counts(), [0, 2, 2], "nothing of a set refused whole");

        #[cfg(feature = "local-subscriber")]
        {
            assert!(put_to(&listener, "demo/set/own", &[me, x], Locality::Any).is_ok());
            assert_eq!(counts()[0], 1, "its own subscriber within the call, once");
            sim.turns_until("the client of the set to hear it", || counts() == [1, 3, 2]);
            sim.turns_to_rest();
            assert_eq!(counts(), [1, 3, 2], "the other client heard none");

            assert!(put_to(&listener, "demo/set/alone", &[me], Locality::Any).is_ok());
            sim.turns_to_rest();
            assert_eq!(
                counts(),
                [2, 3, 2],
                "its own node alone sends nothing on a link"
            );
        }
        #[cfg(not(feature = "local-subscriber"))]
        assert_eq!(
            put_to(&listener, "demo/set/alone", &[me], Locality::Any),
            unreached(),
            "a build that hands the session nothing of its own reaches no own node"
        );
    });
}
