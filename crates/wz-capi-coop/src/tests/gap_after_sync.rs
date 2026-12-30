// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session that dials the stand-in under `reliable-gap-reconnect`'s `until-declarations-synced`:
//! a jump of the reliable channel of its datagram link ends the link neither before the stand-in
//! ended its initial declarations nor after, whatever the stand-in says it is. The cooperative
//! engine tells its session the peer's final of the initial interest as it hands the Declare
//! (`SessionLinkActions::note_peer_final_in`), which the gate of the next frame reads. The session
//! and the stand-in run in the simulated world, whose clock stands still, so the wait for a peer's
//! declarations runs out in no test and what the stand-in was told to send is read once the world
//! rests.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::{ReliableGapReconnect, SessionPolicy};
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT};
use super::{CatchAll, Command, ROUTER_ZID};
use crate::EngineHold;
use wz_session_core::WhatAmI;

/// The key the client's subscriber hears and the stand-in pushes on.
const KEY: &str = "demo/gap/sync";

/// The policies of the build's defaults with `reliable-gap-reconnect` at
/// `until-declarations-synced`. The test build keeps every value of a policy in its domain
/// (`policy-selection` among the crate's dev-dependencies).
fn until_synced() -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_reliable_gap_reconnect(ReliableGapReconnect::UntilDeclarationsSynced)
        .expect("the test build keeps every value of reliable-gap-reconnect in its domain");
    policy
}

/// A stand-in that says it is `whatami`.
fn stand_in(sim: &Sim, whatami: WhatAmI) -> StandIn {
    sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, whatami, CatchAll::Held)
}

/// A session that dials `router` under [`until_synced`], subscribed to [`KEY`], with the count of what its
/// subscriber heard: one push heard already, the CONTROL that the link carries the stand-in's
/// frames to the subscriber.
fn subscribed(sim: &Sim, router: &StandIn) -> (EngineHold<IpEngine>, Arc<AtomicUsize>) {
    let engine = sim
        .open_ip_keyed(
            SESSION_HOST,
            sim.config(),
            until_synced(),
            crate::OpenKeyIds::none(),
        )
        .expect("the session opens");
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    engine
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the client declares the subscriber");
    sim.rest(&engine);
    router.send(Command::Push(KEY, b"x"));
    sim.rest(&engine);
    assert_eq!(heard.load(Ordering::SeqCst), 1, "CONTROL: a push is heard");
    (engine, heard)
}

/// Once a peer ended its initial declarations, a jump of its reliable channel is taken as it
/// comes: the push past it is heard and the link stays. Turned red by an engine that tells its
/// session nothing of the peer's final (`direct::RecordActions::note_peer_final`), under which
/// `until-declarations-synced` ends the link at every jump.
#[test]
fn a_jump_after_a_peers_initial_declarations_keeps_the_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = stand_in(&sim, WhatAmI::Peer);
        let (engine, heard) = subscribed(&sim, &router);
        router.send(Command::FinishInitial);
        router.send(Command::Push(KEY, b"x"));
        sim.rest(&engine);
        assert_eq!(heard.load(Ordering::SeqCst), 2, "the push after the final");
        router.send(Command::SkipReliable);
        router.send(Command::Push(KEY, b"x"));
        sim.rest(&engine);
        assert_eq!(heard.load(Ordering::SeqCst), 3, "the push past the jump");
        assert_eq!(
            engine.faces_up(),
            1,
            "the link stays past a jump once the peer's declarations are settled"
        );
    });
}

/// While a peer that began its initial declarations has not ended them, a jump of a datagram
/// link's reliable channel ends no link either: the push past it is heard. A link that brings each
/// message once ends (`heard_to_end::a_jump_while_a_peer_declares_ends_a_streamed_link_alone`).
/// Turned red by a jump judged by the sync alone (`sn::on_gap`).
#[test]
fn a_jump_before_a_peers_initial_declarations_keeps_a_datagram_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = stand_in(&sim, WhatAmI::Peer);
        let (engine, heard) = subscribed(&sim, &router);
        router.send(Command::DeclareSubscriber(1, "demo/other"));
        router.send(Command::SkipReliable);
        router.send(Command::Push(KEY, b"x"));
        sim.rest(&engine);
        assert_eq!(heard.load(Ordering::SeqCst), 2, "the push past the jump");
        assert_eq!(engine.faces_up(), 1, "a datagram link stays past a jump");
    });
}

/// A link dialled to a router is settled from its start: a jump of the router's reliable channel,
/// with no final of its initial declarations, is taken as it comes and the link stays. Turned red
/// by a settle that reads no role of the peer (`SessionLinkActions::peer_declarations_settled`).
#[test]
fn a_jump_on_a_link_dialled_to_a_router_keeps_the_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = stand_in(&sim, WhatAmI::Router);
        let (engine, heard) = subscribed(&sim, &router);
        router.send(Command::SkipReliable);
        router.send(Command::Push(KEY, b"x"));
        sim.rest(&engine);
        assert_eq!(heard.load(Ordering::SeqCst), 2, "the push past the jump");
        assert_eq!(
            engine.faces_up(),
            1,
            "a link dialled to a router is settled from its start"
        );
    });
}
