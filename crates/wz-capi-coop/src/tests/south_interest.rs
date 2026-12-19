// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session asks a node it stands north of for nothing: the Interest of a write filter and of a
//! liveliness subscriber, the Final that ends one and a liveliness snapshot go only to the links
//! of the nodes it does not stand north of (`SessionLinkActions::carries_interest`), as
//! upstream's peer asks only the faces whose remote holds it south, and a client sent an Interest
//! gives up (`zenoh/src/net/routing/hat/client/interests.rs` @
//! `unreachable!("south-bound client hat")`). A peer listens, handed to the simulated world, and a
//! client and a router dial it over streams of that world (`Sim::tcp_stand_in_dialling`). The
//! CONTROL of each test is the router, which the peer stands south of and asks each time. Every
//! test runs under each seed of its list. The keys are synthetic.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::WireKey;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, Sim, StandIn, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// Where the peer takes its links.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The client that dials the peer: its host and its zid.
const CLIENT: (IpAddr, u8, WhatAmI) = (
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)),
    0xc1,
    WhatAmI::Client,
);

/// The router that dials the peer: its host and its zid.
const ROUTER: (IpAddr, u8, WhatAmI) = (
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)),
    0xb1,
    WhatAmI::Router,
);

/// A peer listening at [`LISTENER_AT`] and a stand-in of each node of `dialling` that dialled
/// it, once the peer holds a face of each and the world rests.
fn dialled_by(sim: &Sim, dialling: &[(IpAddr, u8, WhatAmI)]) -> (HandedSession, Vec<StandIn>) {
    let listener = sim.open_handed(
        SESSION_HOST,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa1),
                ..config
            })
            .listen(vec![format!("tcp/{LISTENER_AT}")]),
    );
    let nodes: Vec<StandIn> = dialling
        .iter()
        .map(|&node| dial(sim, &listener, node))
        .collect();
    (listener, nodes)
}

/// A stand-in of the node `(host, zid, whatami)` that dialled `listener`, once the listener holds
/// its face and the world rests.
fn dial(
    sim: &Sim,
    listener: &HandedSession,
    (host, zid, whatami): (IpAddr, u8, WhatAmI),
) -> StandIn {
    let faces = listener.faces_up();
    let node = sim.tcp_stand_in_dialling(host, LISTENER_AT, zid, whatami);
    sim.turns_until("the peer to hold the node's face", || {
        listener.faces_up() == faces + 1
    });
    sim.turns_to_rest();
    node
}

/// A liveliness subscriber with no history is asked of the router, and its end told it, and of
/// the client neither: the client is sent no Interest at all. Turned red by `send_change` sending
/// a liveliness subscriber's Interest (`Delta::Ask`) or the Final of one (`Delta::InterestEnds`)
/// whatever the link's peer (`SessionLinkActions::carries_interest` not read).
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscriber_asks_no_client_nor_tells_it_the_end() {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, nodes) = dialled_by(&sim, &[CLIENT, ROUTER]);
        let (client, router) = (&nodes[0], &nodes[1]);
        let asked = router.seen(|s| s.interests);
        let row = listener
            .declare_entity_on_wire(
                "lab/alive/**",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(|_: LivelinessSample<'_>| {}),
                ),
            )
            .expect("the peer has liveliness")
            .id;
        sim.turns_until("CONTROL: the router to be asked", || {
            router.seen(|s| s.interests) == asked + 1
        });
        let _ = listener.undeclare_entity(row);
        sim.turns_until("CONTROL: the router to be told the Interest's end", || {
            router.seen(|s| s.interests) == asked + 2
        });
        sim.turns_to_rest();
        assert_eq!(
            client.seen(|s| s.interests),
            0,
            "the client is sent no Interest"
        );
    });
}

/// A publisher's write filter asks the router for its subscribers, and tells it the end, and the
/// client neither: the client is sent no Interest at all. Turned red by `send_change` sending a
/// write filter's Interest (`Delta::Interest`, `Delta::Filter` in a build with groups) or the
/// Final of one whatever the link's peer.
#[test]
fn a_write_filter_asks_no_client_nor_tells_it_the_end() {
    use wz_capi_port::FilterPlane;
    use wz_session_core::declare_form::InterestAsk;
    use wz_session_core::locality::Locality;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, nodes) = dialled_by(&sim, &[CLIENT, ROUTER]);
        let (client, router) = (&nodes[0], &nodes[1]);
        let asked = router.seen(|s| s.interests);
        let key = "lab/filtered";
        let filter = listener
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                Some(InterestAsk {
                    mapping_id: 0,
                    suffix: Some(key),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a row is free")
            .id;
        sim.turns_until("CONTROL: the router to be asked", || {
            router.seen(|s| s.interests) == asked + 1
        });
        listener.undeclare_write_filter(filter);
        sim.turns_until("CONTROL: the router to be told the Interest's end", || {
            router.seen(|s| s.interests) == asked + 2
        });
        sim.turns_to_rest();
        assert_eq!(
            client.seen(|s| s.interests),
            0,
            "the client is sent no Interest"
        );
    });
}

/// A liveliness snapshot asks the client nothing: asked while the client alone is linked, it is
/// over at once, with no leg and its callback let go; asked once the router is linked too, it is
/// asked of the router alone. Turned red by `SessionLinkActions::send_interest_liveliness_get`
/// sending to a link that does not carry it, or by `GetSend::told` counting such a link's face
/// as a leg issued.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_snapshot_asks_no_client() {
    use std::sync::Arc;
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::{DeadlineTold, ReplyRef};

    /// Ask a snapshot of the tokens on `lab/alive/**`: the legs it issued, and what its callback
    /// holds, which is let go of once the snapshot is over.
    fn snapshot(listener: &HandedSession) -> (Result<usize, wz_capi_port::Refusal>, Arc<()>) {
        let alive = Arc::new(());
        let held = alive.clone();
        let issued = listener.issue_get(
            &wz_capi_port::GetOrder::plain(
                "lab/alive/**",
                &WireKey::literal(),
                wz_capi_port::GetOf::Tokens {
                    timeout_ms: 0,
                    told: DeadlineTold::Reply,
                },
            ),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                let _ = &held;
            }),
        );
        (issued, alive)
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, nodes) = dialled_by(&sim, &[CLIENT]);
        let client = &nodes[0];
        let (issued, alive) = snapshot(&listener);
        assert_eq!(issued, Ok(0), "no leg: the client is not asked");
        sim.turns_until("the snapshot to be over", || Arc::strong_count(&alive) == 1);
        let router = dial(&sim, &listener, ROUTER);
        let asked = router.seen(|s| s.interests);
        let (issued, _alive) = snapshot(&listener);
        assert_eq!(issued, Ok(1), "CONTROL: one leg, the router's");
        sim.turns_until("CONTROL: the router to be asked", || {
            router.seen(|s| s.interests) == asked + 1
        });
        sim.turns_to_rest();
        assert_eq!(
            client.seen(|s| s.interests),
            0,
            "the client is sent no Interest"
        );
    });
}
