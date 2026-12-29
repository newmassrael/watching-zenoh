// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session that dials the stand-in under `reliable-gap-reconnect`'s `until-declarations-synced`:
//! a jump of the reliable channel ends a link that brings each message once while the peer has not
//! ended its declarations, and no datagram link; it is taken as it comes once the peer has, and
//! where the other end is a router, whose link is settled from its start. The cooperative engine
//! tells its session the peer's final of the initial interest as it hands the Declare
//! (`SessionLinkActions::note_peer_final_in`), which the gate of the next frame reads. A stand-in
//! the session dials runs over the host's links on a thread of its own, so its waits are of the wall
//! clock, each for the event the step before brought about; one that dials the session is the
//! simulated world's (`tests::sim`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{ReliableGapReconnect, SessionPolicy};
use wz_session_core::sink::SampleRef;

use super::sim::{IpEngine, Sim, StandIn, SESSION_HOST};
use super::{
    config, open_with_under, router_port, until, CatchAll, Command, Engine, Router, ROUTER_ZID,
};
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

/// The limits of the build's defaults with a wait for the peer's declarations no run outlasts, so
/// the sync of a peer that sent no end of it is not over by the host's clock.
fn sync_awaited() -> SessionLimits {
    let mut limits = SessionLimits::defaults();
    limits
        .select_declaration_sync_final_timeout_ms(u32::MAX as usize)
        .expect("a test build's domain holds every wait");
    limits
}

/// A stand-in that says it is `whatami`.
fn stand_in(whatami: WhatAmI) -> Router {
    Router::start_announcing(router_port(), ROUTER_ZID, whatami, CatchAll::Held)
}

/// A session that dials `router` under [`until_synced`], subscribed to [`KEY`], with the count of what its
/// subscriber heard: one push heard already, the CONTROL that the link carries the stand-in's
/// frames to the subscriber.
fn subscribed(router: &Router) -> (EngineHold<Engine>, Arc<AtomicUsize>) {
    let engine = open_with_under(config(router).under(sync_awaited()), until_synced());
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    let declares = router.seen(|seen| seen.declares);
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
    until(&engine, "the stand-in to see the subscriber", || {
        router.seen(|seen| seen.declares) > declares
    });
    router.send(Command::Push(KEY, b"x"));
    until(&engine, "CONTROL: a push heard", || {
        heard.load(Ordering::SeqCst) == 1
    });
    (engine, heard)
}

/// A session of `sim` that listens over `scheme` under [`until_synced`] and awaits the end of a
/// peer's sync for ever, and the stand-in of `whatami` that dialled it.
fn dialled_by(sim: &Sim, scheme: &str, whatami: WhatAmI) -> (EngineHold<IpEngine>, StandIn) {
    let listener = SocketAddr::new(SESSION_HOST, 7447);
    let config = super::client_config()
        .with(|config| crate::CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .listen(vec![format!("{scheme}/{listener}")])
        .under(sync_awaited());
    let engine = sim
        .open_ip_keyed(
            SESSION_HOST,
            config,
            until_synced(),
            crate::OpenKeyIds::none(),
        )
        .expect("the session opens");
    let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
    let peer = match scheme {
        "udp" => sim.udp_stand_in_dialling(host, listener, 0xc1, whatami),
        _ => sim.tcp_stand_in_dialling(host, listener, 0xc1, whatami),
    };
    sim.reads_until(&engine, "the stand-in's link", || {
        peer.established() && engine.faces_up() == 1
    });
    (engine, peer)
}

/// Once a peer ended its initial declarations, a jump of its reliable channel is taken as it
/// comes: the push past it is heard and the link stays. Turned red by an engine that tells its
/// session nothing of the peer's final (`direct::RecordActions::note_peer_final`), under which
/// `until-declarations-synced` ends the link at every jump.
#[test]
fn a_jump_after_a_peers_initial_declarations_keeps_the_link() {
    let router = stand_in(WhatAmI::Peer);
    let (engine, heard) = subscribed(&router);
    router.send(Command::FinishInitial);
    router.send(Command::Push(KEY, b"x"));
    until(&engine, "the push after the final", || {
        heard.load(Ordering::SeqCst) == 2
    });
    router.send(Command::SkipReliable);
    router.send(Command::Push(KEY, b"x"));
    until(&engine, "the push past the jump", || {
        heard.load(Ordering::SeqCst) == 3
    });
    assert_eq!(
        engine.faces_up(),
        1,
        "the link stays past a jump once the peer's declarations are settled"
    );
}

/// While a peer that began its initial declarations has not ended them, a jump of its reliable
/// channel ends the link where the link brings each message once, and the frame that showed it is
/// dropped with it: the value's other half, and the CONTROL that the stand-in's skip is a jump the
/// gate sees. A datagram link, whose jump is the network's, stays, and the push past the jump is
/// heard. Turned red by a jump judged by the sync alone (`sn::reacts_to_gap`).
#[test]
fn a_jump_before_a_peers_initial_declarations_ends_the_link() {
    let sim = Sim::new(7);
    for (scheme, stays) in [("tcp", false), ("udp", true)] {
        let (engine, peer) = dialled_by(&sim, scheme, WhatAmI::Peer);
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
            .expect("the session declares the subscriber");
        peer.send(Command::DeclareSubscriber(1, "demo/other"));
        peer.send(Command::SkipReliable);
        peer.send(Command::Push(KEY, b"x"));
        sim.rest(&engine);
        let stands = usize::from(stays);
        assert_eq!(
            (heard.load(Ordering::SeqCst), engine.faces_up()),
            (stands, stands),
            "over {scheme}: pushes heard past the jump and links up"
        );
        SessionDrive::close(&*engine);
    }
}

/// A link dialled to a router is settled from its start: a jump of the router's reliable channel,
/// with no final of its initial declarations, is taken as it comes and the link stays. Turned red
/// by a settle that reads no role of the peer (`SessionLinkActions::peer_declarations_settled`).
#[test]
fn a_jump_on_a_link_dialled_to_a_router_keeps_the_link() {
    let router = stand_in(WhatAmI::Router);
    let (engine, heard) = subscribed(&router);
    router.send(Command::SkipReliable);
    router.send(Command::Push(KEY, b"x"));
    until(&engine, "the push past the jump", || {
        heard.load(Ordering::SeqCst) == 2
    });
    assert_eq!(
        engine.faces_up(),
        1,
        "a link dialled to a router is settled from its start"
    );
}
