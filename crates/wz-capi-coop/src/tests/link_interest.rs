// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's Interest on a face the session took off its port, asked as zenoh-pico's client asks
//! the node it dials for the write filter of a publisher (`vendor/zenoh-pico/src/net/filtering.c`
//! @ `z_result_t _z_write_filter_create(`): the key declared in a batch of its own, then, in the
//! next, Interest 2 for the subscribers on that key's id, current and future, restricted, aggregated
//! and with the key expressions, the key named by the sender's mapping with no suffix. The client
//! sends its puts only once the answer has opened its filter, so a listener that leaves the Interest
//! unanswered never hears them. The client is a stand-in that dials the listener over a stream of
//! the simulated world (`Sim::tcp_stand_in_dialling`), and the listener is handed to the world, so
//! every step is a turn of it, under each seed of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{SessionEngine, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleView;
use wz_session_core::wire_id::ExprId;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, Sim, StandIn, SESSION_HOST};
use super::{client_config, config_zid, Command};
use crate::CoopConfig;

/// Where the listener takes its peers.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the client dials from.
const CLIENT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The id zenoh-pico's client gives the first key it declares, in its own space.
const FILTER_KEY_ID: ExprId = 1;

/// The key of the client's publisher, which its write filter asks about.
const FILTER_KEY: &str = "demo/foreign/pub";

/// The Interest of the client's write filter: the first id its session gives one, the open having
/// spent none.
const FILTER_INTEREST: u64 = 2;

/// A listener of the world handed to it, holding a subscriber on `demo/**` that counts what it
/// hears, and a client stand-in that dialled it, once the listener holds the client's face and
/// the world rests; then the client declares its key and asks its write filter's Interest, each
/// in a batch of its own.
fn a_client_asks_its_filters_interest(sim: &Sim) -> (HandedSession, StandIn, Arc<AtomicUsize>) {
    let listener = sim.open_handed(
        SESSION_HOST,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![format!("tcp/{LISTENER_AT}")],
            initial_interest: true,
            ..client_config()
        },
    );
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &dyn SampleView| {
                    if sample.keyexpr() == FILTER_KEY {
                        count.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            },
        )
        .expect("the listener declares its subscriber");
    let client = sim.tcp_stand_in_dialling(CLIENT_HOST, LISTENER_AT, 0xc1, WhatAmI::Client);
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    sim.turns_to_rest();
    assert!(
        !client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST)),
        "CONTROL: nothing answers an Interest the client has not asked"
    );
    client.send(Command::DeclareKeyexpr(FILTER_KEY_ID, FILTER_KEY));
    sim.turns_to_rest();
    client.send(Command::AskSubscribersAggregated(
        FILTER_INTEREST,
        FILTER_KEY_ID,
    ));
    (listener, client, heard)
}

/// A listener built with `interest-answer` answers the client's write filter: the subscriber on
/// `demo/**`, which the filter's key falls under, declared in answer to Interest 2, and the
/// `DeclareFinal` of Interest 2. The client's put after it is heard, as zenoh-pico's publisher's
/// is once its filter opens. Turned red by an Interest that names its key by the sender's mapping
/// resolved in the receiver's, an aggregated Interest answered with nothing, or a link of a build
/// with the feature that drops its peer's Interest (`lent_interest`).
#[cfg(feature = "interest-answer")]
#[test]
fn a_listener_answers_the_interest_of_a_pico_clients_write_filter() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, client, heard) = a_client_asks_its_filters_interest(&sim);
        sim.turns_until("the DeclareFinal of the filter's Interest", || {
            client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST))
        });
        assert!(
            client.seen(|s| s.subscriber_answers.contains(&FILTER_INTEREST)),
            "the subscriber on demo/** is declared in answer to the filter's Interest"
        );
        client.push(FILTER_KEY, b"from-pico");
        sim.turns_until("the client's put", || heard.load(Ordering::SeqCst) == 1);
    });
}

/// A listener built without `interest-answer`, as the zenoh-pico preset builds a peer, answers the
/// same Interest with nothing, as zenoh-pico's unicast session answers none: no `DeclareFinal` and
/// no declaration name Interest 2. The CONTROL is the client's put after the Interest, which the
/// listener hears, so the Interest was read and not lost on the way. Turned red by an answer that
/// reaches a link of a build without the feature.
#[cfg(not(feature = "interest-answer"))]
#[test]
fn a_listener_without_the_answer_leaves_a_pico_clients_filter_unanswered() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, client, heard) = a_client_asks_its_filters_interest(&sim);
        client.push(FILTER_KEY, b"from-pico");
        sim.turns_until("CONTROL: the client's put", || {
            heard.load(Ordering::SeqCst) == 1
        });
        sim.turns_to_rest();
        assert!(
            !client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST)),
            "no DeclareFinal answers the filter's Interest"
        );
        assert!(
            !client.seen(|s| s.subscriber_answers.contains(&FILTER_INTEREST)),
            "no declaration answers it"
        );
    });
}
