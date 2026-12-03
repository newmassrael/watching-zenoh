// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's Interest on a face the session took off its port, asked as zenoh-pico's client asks
//! the node it dials for the write filter of a publisher or a querier
//! (`vendor/zenoh-pico/src/net/filtering.c` @ `z_result_t _z_write_filter_create(`): the key
//! declared in a batch of its own, then, in the next, an Interest for the subscribers or the
//! queryables on that key's id, current and future, restricted, aggregated and with the key
//! expressions, the key named by the sender's mapping with no suffix. The client sends its puts
//! and its queries only once the answer has opened its filter, so a listener that leaves the
//! Interest unanswered never hears them. The client is a stand-in that dials the listener over a
//! stream of the simulated world (`Sim::tcp_stand_in_dialling`), and the listener is handed to the
//! world, so every step is a turn of it, under each seed of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{SessionEngine, SubscriberSink, WireKey};
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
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

/// The host a client session of the engine itself dials from, beside the stand-in's.
#[cfg(all(feature = "interest-answer", feature = "queryable"))]
const CLIENT_HOST_COOP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));

/// The id zenoh-pico's client gives the first key it declares, in its own space.
const FILTER_KEY_ID: ExprId = 1;

/// The key of the client's publisher, which its write filter asks about.
const FILTER_KEY: &str = "demo/foreign/pub";

/// The Interest of the client's write filter: the first id its session gives one, the open having
/// spent none.
const FILTER_INTEREST: u64 = 2;

/// The policies of a listener whose links answer their peers' Interests (the `interest-answer`
/// policy on, which upstream leaves off), or `None` where the build's domain holds only off.
#[cfg(feature = "interest-answer")]
fn answering() -> Option<SessionPolicy> {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .ok()?;
    Some(policy)
}

/// A listener of the world handed to it, opened under `policy`, holding a subscriber on
/// `demo/**` that counts what it hears on [`FILTER_KEY`], and a client stand-in that dialled it,
/// once the listener holds the client's face and the world rests. `declare` declares what else
/// the listener holds first.
fn a_client_dials_the_listener(
    sim: &Sim,
    policy: SessionPolicy,
    declare: impl FnOnce(&HandedSession),
) -> (HandedSession, StandIn, Arc<AtomicUsize>) {
    let listener = sim.open_handed_under(
        SESSION_HOST,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![format!("tcp/{LISTENER_AT}")],
            initial_interest: true,
            ..client_config()
        },
        policy,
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
    declare(&listener);
    let client = sim.tcp_stand_in_dialling(CLIENT_HOST, LISTENER_AT, 0xc1, WhatAmI::Client);
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    sim.turns_to_rest();
    (listener, client, heard)
}

/// The client declares `key` as [`FILTER_KEY_ID`] and then asks Interest `interest` for the
/// declarations of `kinds` on it, each in a batch of its own, as zenoh-pico's client does. The
/// CONTROL is the client before it asks: nothing has answered the Interest.
fn the_client_asks(
    sim: &Sim,
    client: &StandIn,
    key: &'static str,
    interest: u64,
    kinds: InterestKinds,
) {
    assert!(
        !client.seen(|s| s.interest_finals.contains(&interest)),
        "CONTROL: nothing answers an Interest the client has not asked"
    );
    client.send(Command::DeclareKeyexpr(FILTER_KEY_ID, key));
    sim.turns_to_rest();
    client.send(Command::AskAggregated(interest, FILTER_KEY_ID, kinds));
}

/// A listener built with `interest-answer`, under the policy of that name on, answers the
/// client's write filter: the subscriber on `demo/**`, which the filter's key falls under,
/// declared in answer to Interest 2, and the `DeclareFinal` of Interest 2. The client's put after
/// it is heard, as zenoh-pico's publisher's is once its filter opens. Turned red by an Interest
/// that names its key by the sender's mapping resolved in the receiver's, an aggregated Interest
/// answered with nothing, or a link that drops its peer's Interest under the policy on
/// (`lent_interest`).
#[cfg(feature = "interest-answer")]
#[test]
fn a_listener_answers_the_interest_of_a_pico_clients_write_filter() {
    let Some(policy) = answering() else {
        return;
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, client, heard) = a_client_dials_the_listener(&sim, policy, |_| {});
        the_client_asks(
            &sim,
            &client,
            FILTER_KEY,
            FILTER_INTEREST,
            InterestKinds::SUBSCRIBERS,
        );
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

/// A listener built with `interest-answer`, under the policy of that name on, answers the
/// Interest of a querier's write filter on
/// `demo/listener/a` with one declaration under the Interest's key, stamped with its id and not
/// complete, as the one queryable it holds there (`demo/listener/**`) is not, then its
/// `DeclareFinal`: a BEST_MATCHING querier matches the listener, an ALL_COMPLETE one does not.
/// Turned red by an answer to the subscribers' Interest alone (a queryables Interest answered
/// with nothing, not even its `DeclareFinal`), an answer that loses its completeness, or one
/// that declares each matching queryable under its own key for an aggregated Interest.
#[cfg(all(feature = "interest-answer", feature = "queryable"))]
#[test]
fn a_listener_answers_the_interest_of_a_pico_clients_querier() {
    use wz_capi_port::{QueryHolder, QueryableSink};
    use wz_session_core::query_sink::{QueryView, ReplyOut};
    const QUERIER_INTEREST: u64 = 3;
    let Some(policy) = answering() else {
        return;
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, client, _heard) = a_client_dials_the_listener(&sim, policy, |listener| {
            listener
                .declare_entity_on_wire(
                    "demo/listener/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::EntityOrder::Queryable {
                        complete: false,
                        history: false,
                        allowed_origin: Locality::Any,
                        sink: QueryableSink::shared(
                            |_query: &dyn QueryView,
                             _out: &mut dyn ReplyOut,
                             _holder: &dyn QueryHolder| {},
                        ),
                    },
                )
                .expect("the listener declares its queryable");
        });
        the_client_asks(
            &sim,
            &client,
            "demo/listener/a",
            QUERIER_INTEREST,
            InterestKinds::QUERYABLES,
        );
        sim.turns_until("the DeclareFinal of the querier's Interest", || {
            client.seen(|s| s.interest_finals.contains(&QUERIER_INTEREST))
        });
        let answers: Vec<bool> = client.seen(|s| {
            s.queryable_answers
                .iter()
                .filter(|(interest, _)| *interest == QUERIER_INTEREST)
                .map(|(_, complete)| *complete)
                .collect()
        });
        assert_eq!(
            answers,
            [false],
            "one declaration answers the aggregated Interest, and it is not complete"
        );
    });
}

/// A coop client's two queriers on `demo/listener/a`, one counting any queryable and one only a
/// complete one, against a coop listener that holds an incomplete queryable on
/// `demo/listener/**`: each querier's write filter asks its aggregated Interest of the listener,
/// whose answer opens the filter that counts any queryable, and leaves the one that requires a
/// complete queryable shut. The filters and their matching listeners are declared before the
/// world turns again, so the answers reach a client whose listeners already wait for them. The
/// matching listener of the open filter is told it matches once, and the other is told nothing.
/// Turned red by an answer that makes the client's table lose the queryable, or that tells a
/// listener a status it then takes back.
#[cfg(all(feature = "interest-answer", feature = "queryable"))]
#[test]
fn a_coop_clients_queriers_match_a_coop_listeners_queryable_as_its_completeness_says() {
    use wz_capi_port::{FilterPlane, QueryHolder, QueryableSink};
    use wz_session_core::declare_form::InterestAsk;
    use wz_session_core::query_sink::{QueryView, ReplyOut};
    const CLIENT_KEY: &str = "demo/listener/a";
    let Some(policy) = answering() else {
        return;
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, _stand_in, _heard) =
            a_client_dials_the_listener(&sim, policy, |listener| {
                listener
                    .declare_entity_on_wire(
                        "demo/listener/**",
                        WireKey::literal(),
                        None,
                        wz_capi_port::EntityOrder::Queryable {
                            complete: false,
                            history: false,
                            allowed_origin: Locality::Any,
                            sink: QueryableSink::shared(
                                |_query: &dyn QueryView,
                                 _out: &mut dyn ReplyOut,
                                 _holder: &dyn QueryHolder| {},
                            ),
                        },
                    )
                    .expect("the listener declares its queryable");
            });
        let client = sim.open_handed(
            CLIENT_HOST_COOP,
            CoopConfig {
                endpoints: vec![format!("tcp/{LISTENER_AT}")],
                zid: config_zid(0xc2),
                ..client_config()
            },
        );
        let ask = || {
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(CLIENT_KEY),
                aggregate: true,
            })
        };
        let mut filters = Vec::new();
        let mut told = Vec::new();
        for complete_required in [true, false] {
            let filter = client
                .declare_write_filter(
                    FilterPlane::Queryables { complete_required },
                    CLIENT_KEY,
                    &WireKey::literal(),
                    ask(),
                    false,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            let (sink, log) = super::heard();
            client
                .declare_filter_matching_listener(filter, sink)
                .expect("a filter takes a listener");
            filters.push(filter);
            told.push(log);
        }
        sim.turns_until("the querier that counts any queryable to match", || {
            *told[1].lock().unwrap() == [true]
        });
        sim.turns_to_rest();
        assert_eq!(
            *told[1].lock().unwrap(),
            [true],
            "told it matches once, and kept"
        );
        assert!(
            !client.write_filter_active(filters[1]),
            "its filter is open"
        );
        assert!(
            told[0].lock().unwrap().is_empty(),
            "the querier that requires a complete queryable is told nothing"
        );
        assert!(
            client.write_filter_active(filters[0]),
            "and its filter stays shut"
        );
    });
}

/// A listener whose links answer no Interest answers the same Interest with nothing, as
/// zenoh-pico's unicast session answers none: one built without `interest-answer`, as the
/// zenoh-pico preset builds a peer, or with it under the session's policy of that name off, the
/// default. No `DeclareFinal` and no declaration name Interest 2. The CONTROL is the client's put
/// after the Interest, which the listener hears, so the Interest was read and not lost on the way.
/// Turned red by an answer that reaches a link that answers none.
#[test]
fn a_listener_that_answers_no_interest_leaves_a_pico_clients_filter_unanswered() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, client, heard) =
            a_client_dials_the_listener(&sim, SessionPolicy::defaults(), |_| {});
        the_client_asks(
            &sim,
            &client,
            FILTER_KEY,
            FILTER_INTEREST,
            InterestKinds::SUBSCRIBERS,
        );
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
