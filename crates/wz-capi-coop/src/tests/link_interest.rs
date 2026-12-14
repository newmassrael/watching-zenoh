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

#[cfg(feature = "interest-answer")]
use wz_capi_port::EntityRow;
use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
#[cfg(feature = "interest-answer")]
use wz_session_core::session_actions::InterestAsk;
use wz_session_core::sink::SampleRef;
#[cfg(any(
    feature = "push",
    all(feature = "interest-answer", feature = "queryable")
))]
use wz_session_core::wire_id::ExprId;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, Sim, StandIn, SESSION_HOST};
use super::{client_config, config_zid, Command};
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
use super::{sim::STAND_IN_AT, CatchAll};
use crate::CoopConfig;

/// Where the listener takes its peers.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the client dials from.
const CLIENT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The host a peer dials the listener from, beside the client.
#[cfg(feature = "interest-answer")]
const PEER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));

/// The host a client session of the engine itself dials from, beside the stand-in's.
#[cfg(all(feature = "interest-answer", feature = "queryable"))]
const CLIENT_HOST_COOP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));

/// The id zenoh-pico's client gives the first key it declares, in its own space.
#[cfg(any(
    feature = "push",
    all(feature = "interest-answer", feature = "queryable")
))]
const FILTER_KEY_ID: ExprId = 1;

/// The key of the client's publisher, which its write filter asks about.
const FILTER_KEY: &str = "demo/foreign/pub";

/// The Interest of the client's write filter: the first id its session gives one, the open having
/// spent none.
#[cfg(feature = "push")]
const FILTER_INTEREST: u64 = 2;

/// The policies of a listener whose links answer their peers' Interests (the `interest-answer`
/// policy on, which upstream leaves off).
#[cfg(feature = "interest-answer")]
fn answering() -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    policy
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
            initial_final: crate::InitialFinal::EVERY_PEER_LINK,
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
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    if sample.keyexpr == FILTER_KEY {
                        count.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            ),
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
#[cfg(any(
    feature = "push",
    all(feature = "interest-answer", feature = "queryable")
))]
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
#[cfg(all(feature = "push", feature = "interest-answer"))]
#[test]
fn a_listener_answers_the_interest_of_a_pico_clients_write_filter() {
    let policy = answering();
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
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::QueryRef;
    const QUERIER_INTEREST: u64 = 3;
    let policy = answering();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, client, _heard) = a_client_dials_the_listener(&sim, policy, |listener| {
            listener
                .declare_entity_on_wire(
                    "demo/listener/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::EntityOrder::queryable(
                        Locality::Any,
                        false,
                        false,
                        QueryableSink::shared(
                            |_query: &QueryRef<'_>,
                             _row: wz_capi_port::QueryRow,
                             _queryable: wz_capi_port::QblId| {},
                        ),
                    ),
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
    use wz_capi_port::{FilterPlane, QueryableSink};
    use wz_session_core::declare_form::InterestAsk;
    use wz_session_core::query_sink::QueryRef;
    const CLIENT_KEY: &str = "demo/listener/a";
    let policy = answering();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, _stand_in, _heard) =
            a_client_dials_the_listener(&sim, policy, |listener| {
                listener
                    .declare_entity_on_wire(
                        "demo/listener/**",
                        WireKey::literal(),
                        None,
                        wz_capi_port::EntityOrder::queryable(
                            Locality::Any,
                            false,
                            false,
                            QueryableSink::shared(
                                |_query: &QueryRef<'_>,
                                 _row: wz_capi_port::QueryRow,
                                 _queryable: wz_capi_port::QblId| {},
                            ),
                        ),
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
                    Locality::Remote,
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
#[cfg(feature = "push")]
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

/// A listener whose links answer no Interest, and which holds a token, answers a client's tokens
/// Interest on the token's key with nothing, as zenoh-pico's unicast session answers none
/// (`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`): no
/// `DeclareFinal` names Interest 2. The CONTROL is the client's put after the Interest, which the
/// listener hears. Turned red by a token answer that reaches a link that answers none.
#[cfg(all(feature = "liveliness", feature = "push"))]
#[test]
fn a_listener_that_answers_no_interest_leaves_a_clients_tokens_interest_unanswered() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, client, heard) =
            a_client_dials_the_listener(&sim, SessionPolicy::defaults(), |listener| {
                listener
                    .declare_entity_on_wire(
                        FILTER_KEY,
                        WireKey::literal(),
                        None,
                        wz_capi_port::EntityOrder::token(),
                    )
                    .expect("the listener declares its token");
            });
        the_client_asks(
            &sim,
            &client,
            FILTER_KEY,
            FILTER_INTEREST,
            InterestKinds::TOKENS,
        );
        client.push(FILTER_KEY, b"from-pico");
        sim.turns_until("CONTROL: the client's put", || {
            heard.load(Ordering::SeqCst) == 1
        });
        sim.turns_to_rest();
        assert!(
            !client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST)),
            "no DeclareFinal answers the tokens Interest"
        );
    });
}

/// What an Interest of the subscribers asks: those that stand now (`current`), those to come
/// (`future`), answered by one declaration under its own key (`aggregate`).
#[cfg(feature = "interest-answer")]
fn of_subscribers(current: bool, future: bool, aggregate: bool) -> InterestAsk {
    InterestAsk {
        kinds: InterestKinds::SUBSCRIBERS,
        current,
        future,
        aggregate,
    }
}

/// A subscriber the listener declares on `key`, named whole, which hears nothing: its row.
#[cfg(feature = "interest-answer")]
fn subscribe(listener: &HandedSession, key: &str) -> EntityRow {
    subscribe_from(listener, key, Locality::Any)
}

/// [`subscribe`], taking what `origin` admits.
#[cfg(feature = "interest-answer")]
fn subscribe_from(listener: &HandedSession, key: &str, origin: Locality) -> EntityRow {
    listener
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                origin,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the listener declares the subscriber")
        .id
}

/// The subscriber declarations `stand_in` was told as Interest `interest` names (`None` for
/// those that answer none): each one's id and its key where it is named whole.
#[cfg(feature = "interest-answer")]
fn told(stand_in: &StandIn, interest: Option<u64>) -> Vec<(u64, Option<String>)> {
    stand_in.seen(|s| {
        s.subscribers_told
            .iter()
            .filter(|(answers, ..)| *answers == interest)
            .map(|(_, id, key)| (*id, key.clone()))
            .collect()
    })
}

/// The keys of [`told`], sorted, a declaration that names its key by a declaration's id as `None`.
#[cfg(feature = "interest-answer")]
fn told_keys(stand_in: &StandIn, interest: Option<u64>) -> Vec<Option<String>> {
    let mut keys: Vec<_> = told(stand_in, interest)
        .into_iter()
        .map(|(_, key)| key)
        .collect();
    keys.sort();
    keys
}

/// A key named whole, as [`told_keys`] lists it.
#[cfg(feature = "interest-answer")]
fn whole(key: &str) -> Option<String> {
    Some(key.to_owned())
}

/// A client's CURRENT Interest is answered in its own arm as it is read: each subscriber its key
/// meets, stamped with its id under its own key, then its `DeclareFinal`. The CONTROL is the same
/// Interest on a key no subscriber meets, answered by its `DeclareFinal` alone. Turned red by an
/// answer that waits for a later record or event of the link (a staged answer drained after it),
/// by a subscriber the key does not meet, or by a Final sent before the declarations or not at all.
#[cfg(feature = "interest-answer")]
#[test]
fn a_links_current_interest_is_answered_in_its_arm_with_its_final() {
    const ASKED: u64 = 5;
    const CONTROL: u64 = 6;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, client, _heard) =
            a_client_dials_the_listener(&sim, answering(), |listener| {
                for key in ["live/a", "live/b", "other/c"] {
                    subscribe(listener, key);
                }
            });
        client.send(Command::Ask(
            CONTROL,
            of_subscribers(true, false, false),
            "none/*",
        ));
        sim.turns_until(
            "CONTROL: the DeclareFinal of an Interest nothing meets",
            || client.seen(|s| s.interest_finals.contains(&CONTROL)),
        );
        assert!(
            told(&client, Some(CONTROL)).is_empty(),
            "CONTROL: an Interest no subscriber meets is answered by its Final alone"
        );
        client.send(Command::Ask(
            ASKED,
            of_subscribers(true, false, false),
            "live/*",
        ));
        sim.turns_until("the DeclareFinal of the Interest", || {
            client.seen(|s| s.interest_finals.contains(&ASKED))
        });
        assert_eq!(
            told_keys(&client, Some(ASKED)),
            [whole("live/a"), whole("live/b")],
            "each subscriber its key meets, stamped with its id, before its Final"
        );
    });
}

/// A subscriber that takes the session's own traffic alone answers no Interest, plain or
/// AGGREGATE: each ends with its `DeclareFinal` alone. The CONTROL is the same Interest once a
/// subscriber that hears a peer stands on the key, answered by it alone. Turned red by an answer
/// that reads no origin (`declared_value`, `any_matches`).
#[cfg(feature = "interest-answer")]
#[test]
fn a_subscriber_of_the_sessions_own_traffic_answers_no_interest() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _heard) =
            a_client_dials_the_listener(&sim, answering(), |listener| {
                subscribe_from(listener, "live/own", Locality::SessionLocal);
            });
        let ask = |id: u64, aggregate: bool| {
            client.send(Command::Ask(
                id,
                of_subscribers(true, false, aggregate),
                "live/*",
            ));
            sim.turns_until("the DeclareFinal of the Interest", || {
                client.seen(|s| s.interest_finals.contains(&id))
            });
            told_keys(&client, Some(id))
        };
        assert!(ask(5, false).is_empty(), "it answers no plain Interest");
        assert!(ask(6, true).is_empty(), "nor an AGGREGATE one");
        subscribe(&listener, "live/any");
        assert_eq!(ask(7, false), [whole("live/any")], "CONTROL");
        assert_eq!(ask(8, true), [whole("live/*")], "CONTROL");
    });
}

/// A client's AGGREGATE CURRENT Interest is answered by one declaration under its own key, by id 0,
/// where no row keeps it (CURRENT alone), and by the id its kept row took where it is FUTURE too,
/// which the row then holds as told: a subscriber declared later that it meets is told nothing
/// more. The CONTROL is the count of the listener's subscribers its key meets, two, answered by one.
/// Turned red by an aggregate answered subscriber by subscriber, under a subscriber's key, by an id
/// a kept row did not take, or by a kept aggregate told again.
#[cfg(feature = "interest-answer")]
#[test]
fn an_aggregate_current_interest_is_answered_under_its_own_key_by_id_zero() {
    const CURRENT: u64 = 7;
    const KEPT: u64 = 8;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _heard) =
            a_client_dials_the_listener(&sim, answering(), |listener| {
                for key in ["live/a", "live/b"] {
                    subscribe(listener, key);
                }
            });
        client.send(Command::Ask(
            CURRENT,
            of_subscribers(true, false, true),
            "live/*",
        ));
        sim.turns_until("the DeclareFinal of the CURRENT Interest", || {
            client.seen(|s| s.interest_finals.contains(&CURRENT))
        });
        assert_eq!(
            told(&client, Some(CURRENT)),
            [(0, whole("live/*"))],
            "one declaration under its own key by id 0"
        );
        client.send(Command::Ask(
            KEPT,
            of_subscribers(true, true, true),
            "live/**",
        ));
        sim.turns_until("the DeclareFinal of the FUTURE twin", || {
            client.seen(|s| s.interest_finals.contains(&KEPT))
        });
        let kept = told(&client, Some(KEPT));
        assert_eq!(kept.len(), 1, "one declaration answers the FUTURE twin");
        assert_eq!(kept[0].1, whole("live/**"), "under its own key");
        assert_ne!(kept[0].0, 0, "by the id its kept row took");
        let before = client.seen(|s| s.subscribers_told.len());
        subscribe(&listener, "live/c");
        sim.turns_to_rest();
        assert_eq!(
            client.seen(|s| s.subscribers_told.len()),
            before,
            "the aggregate the answer told is not told again"
        );
    });
}

/// A client's face is told a subscriber only where a FUTURE Interest it keeps asks for it, as the
/// declaration itself with no Interest's id; a peer's face beside it is told every subscriber. The
/// CONTROL is the peer's face, told both subscribers the listener declares. Turned red by a client
/// told a subscriber nothing it keeps asks for, one told it with the Interest's id, or a peer's
/// face filtered as a client's is.
#[cfg(feature = "interest-answer")]
#[test]
fn a_client_face_is_told_a_subscriber_only_where_a_kept_future_interest_asks_for_it() {
    const ASKED: u64 = 9;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _heard) = a_client_dials_the_listener(&sim, answering(), |_| {});
        let peer = sim.tcp_stand_in_dialling(PEER_HOST, LISTENER_AT, 0xc3, WhatAmI::Peer);
        sim.turns_until("the listener to hold the peer's face", || {
            listener.faces_up() == 2
        });
        client.send(Command::Ask(
            ASKED,
            of_subscribers(false, true, false),
            "live/**",
        ));
        sim.turns_to_rest();
        subscribe(&listener, "live/x");
        subscribe(&listener, "other/y");
        sim.turns_to_rest();
        let peers = told_keys(&peer, None);
        assert!(
            peers.contains(&whole("live/x")) && peers.contains(&whole("other/y")),
            "CONTROL: the peer's face is told every subscriber: {peers:?}"
        );
        assert_eq!(
            told_keys(&client, None),
            [whole("live/x")],
            "the client's face is told the one its Interest asks for"
        );
        assert!(
            told(&client, Some(ASKED)).is_empty(),
            "a FUTURE declaration names no Interest"
        );
    });
}

/// A client's AGGREGATE FUTURE Interest is told once, at the first subscriber that meets it, as
/// one declaration under its own key by the id its row took, and retracted by that id after the
/// last subscriber that met it went. The CONTROL is the second subscriber, which tells nothing
/// more. Turned red by an aggregate told for each subscriber, retracted while one still meets it,
/// or never retracted.
#[cfg(feature = "interest-answer")]
#[test]
fn an_aggregate_future_interest_is_told_once_and_retracted_after_the_last_match() {
    const ASKED: u64 = 10;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _heard) = a_client_dials_the_listener(&sim, answering(), |_| {});
        client.send(Command::Ask(
            ASKED,
            of_subscribers(false, true, true),
            "live/*",
        ));
        sim.turns_to_rest();
        let first = subscribe(&listener, "live/a");
        sim.turns_to_rest();
        let aggregate = told(&client, None);
        assert_eq!(aggregate.len(), 1, "told once, at the first subscriber");
        let (id, key) = aggregate[0].clone();
        assert_eq!(key, whole("live/*"), "under its own key");
        assert_ne!(id, 0, "by the id its row took");
        let second = subscribe(&listener, "live/b");
        sim.turns_to_rest();
        assert_eq!(
            told(&client, None).len(),
            1,
            "CONTROL: the second subscriber tells nothing more"
        );
        listener.undeclare_entity(first);
        sim.turns_to_rest();
        assert!(
            client.seen(|s| s.undeclared_subscribers.is_empty()),
            "not retracted while a subscriber still meets it"
        );
        listener.undeclare_entity(second);
        sim.turns_to_rest();
        assert_eq!(
            client.seen(|s| s.undeclared_subscribers.clone()),
            [id],
            "retracted by its id after the last that met it went"
        );
    });
}

/// An Interest's end retires what the client's face keeps of it: a subscriber declared after it is
/// not told to that face. The CONTROL is a subscriber declared while the Interest stood, told.
/// Turned red by an end that leaves the face's row of the Interest.
#[cfg(feature = "interest-answer")]
#[test]
fn an_interests_end_retires_what_the_face_keeps() {
    const ASKED: u64 = 11;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, client, _heard) = a_client_dials_the_listener(&sim, answering(), |_| {});
        client.send(Command::Ask(
            ASKED,
            of_subscribers(false, true, false),
            "live/**",
        ));
        sim.turns_to_rest();
        subscribe(&listener, "live/a");
        sim.turns_to_rest();
        assert_eq!(
            told_keys(&client, None),
            [whole("live/a")],
            "CONTROL: told while the Interest stood"
        );
        client.send(Command::EndInterest(ASKED));
        sim.turns_to_rest();
        subscribe(&listener, "live/b");
        sim.turns_to_rest();
        assert_eq!(
            told_keys(&client, None),
            [whole("live/a")],
            "a subscriber declared after its end is not told"
        );
    });
}

/// A token the session declares on `key`, named whole: its row.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
fn hold_token(session: &HandedSession, key: &str) -> EntityRow {
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::token(),
        )
        .expect("the session declares the token")
        .id
}

/// The id the wire names the entity `row` by.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
fn wire_id(session: &HandedSession, row: EntityRow) -> u64 {
    u64::from(session.entity_id_of(row).expect("the row stands"))
}

/// A peer the session dialled asks it, as a liveliness get does, for the tokens alive on one key
/// (CURRENT, tokens alone, not aggregated): the session answers with the token its key meets,
/// stamped with the Interest's id, and the Interest's `DeclareFinal`, and what it declares and
/// retracts after the answer reaches that peer as before it. The CONTROL is the two tokens told at
/// the link's coming up, before the Interest. Turned red by an answer that leaves a dialled face's
/// Interest unanswered or wedges the face's later sends, by a token the key does not meet, or by a
/// retraction or a declaration after the answer that the peer is not told.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
#[test]
fn a_dialled_peers_token_interest_is_answered_and_later_changes_reach_it() {
    const ASKED: u64 = 12;
    const ALIVE: &str = "demo/liveliness/alive";
    const READY: &str = "demo/liveliness/ready";
    let tokens = of_tokens();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let observer =
            sim.tcp_stand_in_announcing(STAND_IN_AT, 0xc4, WhatAmI::Peer, CatchAll::None);
        let owner = sim.open_handed_under(
            SESSION_HOST,
            CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xa2),
                endpoints: vec![format!("tcp/{STAND_IN_AT}")],
                initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                ..client_config()
            },
            answering(),
        );
        sim.turns_until("the owner to hold the observer's face", || {
            owner.faces_up() == 1
        });
        let alive = hold_token(&owner, ALIVE);
        let ready = hold_token(&owner, READY);
        let (alive_id, ready_id) = (wire_id(&owner, alive), wire_id(&owner, ready));
        let told = || observer.seen(|s| s.tokens_told.clone());
        sim.turns_until("CONTROL: the observer is told both tokens", || {
            let told = told();
            told.iter().any(|&(_, id)| id == alive_id) && told.iter().any(|&(_, id)| id == ready_id)
        });
        observer.send(Command::Ask(ASKED, tokens, ALIVE));
        sim.turns_until("the DeclareFinal of the token Interest", || {
            observer.seen(|s| s.interest_finals.contains(&ASKED))
        });
        let answered: Vec<u64> = told()
            .into_iter()
            .filter(|&(interest, _)| interest == Some(ASKED))
            .map(|(_, id)| id)
            .collect();
        assert_eq!(
            answered,
            [alive_id],
            "the token the Interest's key meets answers it, stamped with its id"
        );
        owner.undeclare_entity(alive);
        sim.turns_until("the retraction of the token after the answer", || {
            observer.seen(|s| s.undeclared_tokens.contains(&alive_id))
        });
        let before = told().len();
        let again = hold_token(&owner, ALIVE);
        let again_id = wire_id(&owner, again);
        sim.turns_until("the token declared again after the answer", || {
            told()[before..].contains(&(None, again_id))
        });
    });
}

/// What a liveliness get asks: the tokens alive now on its key, each declared alone.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
fn of_tokens() -> InterestAsk {
    InterestAsk {
        kinds: InterestKinds::TOKENS,
        current: true,
        future: false,
        aggregate: false,
    }
}

/// Where a test lets go of the place of the client's face it held while the listener read the
/// client's Interest (`a_held_place_let_go_answers_at_once`).
#[cfg(all(
    feature = "interest-answer",
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    debug_assertions,
    wz_face_places
))]
#[derive(Clone, Copy)]
enum LetGo {
    /// Inside the read's wait, once the wait looked and found nothing ready: the read asleep.
    WhileAsleep,
    /// At the turn of the world the read's wait makes, after the read's step and before the wait
    /// looks: the read on its way to sleep.
    BeforeTheLook,
}

/// A listener read by the test on its own thread, whose client's face's place another thread
/// holds while the read comes to the client's Interest, takes the Interest and waits on nothing
/// for the place; the holder lets go where `let_go` says, and the read is woken by that let go
/// and answers with no bound of a wait spent: the world's clock when the client heard the
/// `DeclareFinal` is its clock at the let go. Where the let go woke no read, the wait spends the
/// listener's bound of 10 s before the read steps the face again. Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "interest-answer",
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    debug_assertions,
    wz_face_places
))]
fn a_held_place_let_go_answers_at_once(let_go: LetGo) {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;
    use std::time::Duration;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::driver_loop::RecordKind;

    const READS: usize = 256;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = sim
            .open_ip_keyed(
                SESSION_HOST,
                CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xa1),
                    listen: vec![format!("tcp/{LISTENER_AT}")],
                    initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                    idle_wait_ms: 10_000,
                    lease_ms: 60_000,
                    ..client_config()
                },
                answering(),
                crate::OpenKeyIds::none(),
            )
            .expect("the listener opens");
        let client = {
            let turned = sim.beside(&listener);
            let client = sim.tcp_stand_in_dialling(CLIENT_HOST, LISTENER_AT, 0xc1, WhatAmI::Client);
            sim.turns_until("the listener to hold the client's face", || {
                listener.faces_up() == 1
            });
            sim.turns_to_rest();
            drop(turned);
            Rc::new(client)
        };
        sim.spend_idle_waits();
        let counted = listener.clone();
        let entries = move || {
            counted.takes.record_entries[RecordKind::Interest as usize].load(Ordering::SeqCst)
        };
        let before = entries();
        let (release, released) = mpsc::channel::<()>();
        let (gone_tx, gone) = mpsc::channel::<()>();
        let let_go_us = Rc::new(RefCell::new(None::<u64>));
        let answered_us = Rc::new(RefCell::new(None::<u64>));
        // Let go, note when on the world's clock, and watch for the answer at the first wait at
        // rest after it.
        let letting_go = {
            let (clock, let_go_us, answered_us, client) = (
                sim.clock(),
                let_go_us.clone(),
                answered_us.clone(),
                client.clone(),
            );
            move || {
                assert!(
                    !client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST)),
                    "CONTROL: no answer while the place is held"
                );
                release.send(()).expect("the holder waits to let go");
                gone.recv().expect("the holder let go");
                *let_go_us.borrow_mut() = Some(clock.now_us());
                let clock = clock.clone();
                super::sim::beside_a_later_idle_wait(
                    move || client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST)),
                    move || *answered_us.borrow_mut() = Some(clock.now_us()),
                );
            }
        };
        let engine: &super::sim::IpEngine = &listener;
        std::thread::scope(|scope| {
            let (held_tx, held) = mpsc::channel();
            scope.spawn(move || {
                engine
                    .holding_the_send_place_of(1, || {
                        held_tx.send(()).expect("the test waits for the hold");
                        // Let go of by the test, or past any bound a read waits for, so a read
                        // that waits for the place ends.
                        let _ = released.recv_timeout(Duration::from_secs(60));
                    })
                    .expect(
                        "the client's face holds its link at the first place past the dial role's",
                    );
                let _ = gone_tx.send(());
            });
            held.recv().expect("the holder holds the place");
            the_client_asks(
                &sim,
                &client,
                FILTER_KEY,
                FILTER_INTEREST,
                InterestKinds::SUBSCRIBERS,
            );
            let _turns = match let_go {
                LetGo::WhileAsleep => {
                    sim.beside_idle_wait(move || entries() > before, letting_go);
                    None
                }
                LetGo::BeforeTheLook => {
                    let once = RefCell::new(Some(letting_go));
                    Some(sim.beside_each_turn(move || {
                        if entries() > before {
                            if let Some(letting_go) = once.borrow_mut().take() {
                                letting_go();
                            }
                        }
                    }))
                }
            };
            let mut reads = 0;
            while answered_us.borrow().is_none() {
                assert!(reads < READS, "the answer heard by the client");
                let _ = wz_capi_port::SessionDrive::read(engine, false);
                reads += 1;
            }
        });
        let let_go_us = let_go_us
            .borrow()
            .expect("the place let go of inside a read");
        assert_eq!(
            *answered_us.borrow(),
            Some(let_go_us),
            "the read woken by the let go answered with no wait's bound spent"
        );
    });
}

/// [`a_held_place_let_go_answers_at_once`], the place let go of while the read sleeps in its wait,
/// the wait having looked and found nothing ready: only the let go's wake ends it. Turned red by
/// a let go that wakes no read (`FaceSite::tell_reader_or_next` not left by
/// `DirectSink::answer_under_place`, or not carried out by the holder), or a read that waits for the
/// place, which never reaches the wait the let go is made in.
#[cfg(all(
    feature = "interest-answer",
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    debug_assertions,
    wz_face_places
))]
#[test]
fn a_read_asleep_is_woken_to_answer_as_its_faces_place_is_let_go_of() {
    a_held_place_let_go_answers_at_once(LetGo::WhileAsleep);
}

/// [`a_held_place_let_go_answers_at_once`], the place let go of after the read's step left its tell
/// and before its wait looks: the wake made then is kept for the look. Turned red by a wake the
/// wait does not find (one made before the wait began and lost), after which the wait spends its
/// bound.
#[cfg(all(
    feature = "interest-answer",
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    debug_assertions,
    wz_face_places
))]
#[test]
fn a_place_let_go_of_before_the_reads_wait_looks_wakes_it_all_the_same() {
    a_held_place_let_go_answers_at_once(LetGo::BeforeTheLook);
}
