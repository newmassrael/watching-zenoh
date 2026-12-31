// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that names its keys by a number it never said the key of, and what a session hears of it.

use wz_capi_port::ListenerAsk;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::reask::key_ask;
use wz_session_core::wire_id::ExprId;
use wz_session_core_test_support as fx;

use super::*;

/// The number a stand-in gives a key of its own, in no dictionary of a session here.
pub(super) const NUMBER: ExprId = 7;

/// The payload of a sample and the key it came on.
pub(super) type Samples = Arc<Mutex<Vec<(String, u8)>>>;

/// A subscriber of `engine` on `demo/**`, and what it is handed.
pub(super) fn hears(engine: &IpEngine) -> Samples {
    let heard = Samples::default();
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let said = (sample.keyexpr.to_owned(), sample.payload[0]);
                    into.lock().unwrap().push(said);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// What `heard` holds, taken out of it.
pub(super) fn taken(heard: &Samples) -> Vec<(String, u8)> {
    core::mem::take(&mut *heard.lock().unwrap())
}

/// A stand-in's messages that name their key by [`NUMBER`], of each kind that does.
pub(super) fn by_number(kind: &str) -> NetworkMessage {
    let key = wz_session_core::wire_key::WireKey::from_parts(NUMBER, None).expect("an id");
    let declare = |declare| NetworkMessage::Declare(Box::new(fx::stamped(declare)));
    match kind {
        "push" => NetworkMessage::Push(Box::new(
            wz_session_core::push_build::build_push_aliased(NUMBER, None, &[1]).expect("a put"),
        )),
        "request" => NetworkMessage::Request(Box::new(
            wz_session_core::request_build::build_request_query(9, key).expect("a query"),
        )),
        "subscriber" => declare(fx::declare(fx::decl_subscriber(1, NUMBER, None))),
        "queryable" => declare(fx::declare(fx::decl_queryable(1, NUMBER, None))),
        _ => declare(fx::declare(fx::decl_token(1, NUMBER, None))),
    }
}

/// `peer`, which answers no Interest, sends `message`.
pub(super) fn says(sim: &Sim, engine: &IpEngine, peer: &StandIn, message: NetworkMessage) {
    peer.send(Command::Say(Box::new(message)));
    sim.rest(engine);
}

/// The clock moves by `ms`, the world resting after each step of it.
pub(super) fn passes(sim: &Sim, engine: &IpEngine, ms: u64) {
    const STEP_MS: u64 = 250;
    for _ in 0..ms / STEP_MS {
        sim.advance_ms(STEP_MS);
        sim.rest(engine);
    }
}

/// How often `peer` was asked for the key of `number`.
pub(super) fn asked(peer: &StandIn, number: ExprId) -> usize {
    peer.seen(|seen| {
        let ids = seen.interest_ids.iter();
        ids.filter(|id| **id == key_ask(number)).count()
    })
}

/// A session that dialled the peer of [`STAND_IN_AT`] as `whatami`, the peer answering no Interest.
pub(super) fn dialled_a_silent(
    sim: &Sim,
    gap: ReliableGapReconnect,
    whatami: WhatAmI,
) -> (EngineHold<IpEngine>, StandIn) {
    let peer = silent_at(sim);
    let config = client_config()
        .with(|config| crate::CoopConfig { whatami, ..config })
        .dial(vec![format!("udp/{STAND_IN_AT}")]);
    let engine = sim.open_ip_under(config, policy_of(gap));
    sim.rest(&engine);
    (engine, peer)
}

/// The peer [`dialled_a_silent`] dials.
pub(super) fn silent_at(sim: &Sim) -> StandIn {
    let peer = sim.stand_in_announcing(STAND_IN_AT, 0xc1, WhatAmI::Peer, CatchAll::None);
    peer.send(Command::MuteInterests);
    peer
}
