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
use wz_session_core::limits::SessionLimits;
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
#[cfg(feature = "interest-answer")]
use wz_session_core::{caps, limit_binding::Quota};

#[cfg(feature = "interest-answer")]
use super::sim::IpEngine;
use super::sim::{each_seed, HandedSession, Sim, StandIn, SESSION_HOST};
use super::{client_config, config_zid, Command};
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
use super::{sim::STAND_IN_AT, CatchAll};
use crate::CoopConfig;

/// Where the listener takes its peers.
pub(super) const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the client dials from.
pub(super) const CLIENT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The host a peer dials the listener from, beside the client.
#[cfg(feature = "interest-answer")]
const PEER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));

/// The host a client session of the engine itself dials from, beside the stand-in's.
#[cfg(feature = "interest-answer")]
const CLIENT_HOST_COOP: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));

/// The id zenoh-pico's client gives the first key it declares, in its own space.
#[cfg(any(
    feature = "push",
    all(feature = "interest-answer", feature = "queryable")
))]
const FILTER_KEY_ID: ExprId = 1;

/// The key of the client's publisher, which its write filter asks about.
pub(super) const FILTER_KEY: &str = "demo/foreign/pub";

/// The Interest of the client's write filter: the first id its session gives one, the open having
/// spent none.
#[cfg(feature = "push")]
pub(super) const FILTER_INTEREST: u64 = 2;

/// The policies of a listener whose links answer their peers' Interests (the `interest-answer`
/// policy on, which upstream leaves off).
#[cfg(feature = "interest-answer")]
pub(super) fn answering() -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    policy
}

/// A listener of the world handed to it, opened under `policy`, holding a subscriber on
/// `demo/**` that counts what it hears on [`FILTER_KEY`], and a client stand-in that dialled it,
/// once the listener holds the client's face and the world rests. `declare` declares what else
/// the listener holds first. One that answers its links' Interests ends no push to a client, as
/// zenoh's peer, so the client is told a subscriber only as it asks.
fn a_client_dials_the_listener(
    sim: &Sim,
    policy: SessionPolicy,
    declare: impl FnOnce(&HandedSession),
) -> (HandedSession, StandIn, Arc<AtomicUsize>) {
    a_client_dials_the_listener_of(sim, policy, SessionLimits::defaults(), declare)
}

/// [`a_client_dials_the_listener`], the listener opened under `limits`.
fn a_client_dials_the_listener_of(
    sim: &Sim,
    policy: SessionPolicy,
    limits: SessionLimits,
    declare: impl FnOnce(&HandedSession),
) -> (HandedSession, StandIn, Arc<AtomicUsize>) {
    let ends_a_push = if policy.interest_answer() {
        crate::InitialFinal::NO_LINK
    } else {
        crate::InitialFinal::EVERY_PEER_LINK
    };
    a_client_dials_the_listener_that(sim, policy, limits, ends_a_push, declare)
}

/// [`a_client_dials_the_listener_of`], the listener ending the push of what it declared to the links
/// `initial_final` says.
fn a_client_dials_the_listener_that(
    sim: &Sim,
    policy: SessionPolicy,
    limits: SessionLimits,
    initial_final: crate::InitialFinal,
    declare: impl FnOnce(&HandedSession),
) -> (HandedSession, StandIn, Arc<AtomicUsize>) {
    let listener = sim.open_handed_under(
        SESSION_HOST,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                initial_final,
                max_faces: limits
                    .max_faces()
                    .most()
                    .map_or(config.max_faces, |most| config.max_faces.min(most)),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{LISTENER_AT}")])
            .under(limits),
        policy,
    );
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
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
pub(super) fn the_client_asks(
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
                    wz_capi_port::ListenerAsk::queryable(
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

/// zenoh-pico in peer mode answers no Interest on a unicast link
/// (`vendor/zenoh-pico/src/session/interest.c` @ `return _Z_RES_OK;  // Nothing to do on unicast`):
/// it pushes what it declared as it accepts the link instead, each declaration stamped with
/// interest id 0 and the push closed by the Final of that id. A matching listener counts what the
/// peer declared once, whether the listener was declared before the declaration arrived or after,
/// and whether it came as that push or on its own. The CONTROL is the listener declared first,
/// told nothing before the peer declares. Turned red by a listener that reads no table of its
/// faces as it is declared, or a declaration stamped with an interest nobody asked passed over.
#[cfg(all(
    feature = "key-matching-listener",
    feature = "push",
    feature = "declare"
))]
#[test]
fn a_matching_listener_counts_what_a_pico_peer_pushes_on_accept() {
    const KEY: &str = "demo/pushed/a";
    each_seed(|seed| {
        for (listens_first, stamped) in [(false, true), (true, true), (false, false), (true, false)]
        {
            let case = format!("listens first {listens_first}, stamped {stamped}");
            let sim = Sim::new(seed);
            let (listener, peer, _heard) =
                a_client_dials_the_listener(&sim, SessionPolicy::defaults(), |_| {});
            let listen = || {
                let (sink, log) = super::heard();
                listener
                    .declare_matching_listener(
                        wz_capi_port::FilterPlane::Subscribers,
                        KEY,
                        sink,
                        false,
                    )
                    .expect("a session with rows left declares");
                log
            };
            let before = listens_first.then(&listen);
            if let Some(log) = &before {
                assert!(log.lock().unwrap().is_empty(), "CONTROL: {case}");
            }
            if stamped {
                peer.send(Command::AnswerSubscriber(0, 1, "demo/pushed/**"));
                peer.send(Command::FinishInitial);
            } else {
                peer.send(Command::DeclareSubscriber(1, "demo/pushed/**"));
            }
            sim.turns_to_rest();
            let log = before.unwrap_or_else(&listen);
            assert_eq!(*log.lock().unwrap(), [true], "{case}");
        }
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
                        wz_capi_port::ListenerAsk::queryable(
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
            client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc2),
                    ..asks
                })
                .dial(vec![format!("tcp/{LISTENER_AT}")]),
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

/// What zenoh-pico's client was told for a publisher or a querier it undeclared goes with the entities it
/// was told for, though it declared the publisher again, or another stands beside it on that key: it
/// holds the declaration on (`vendor/zenoh-pico/src/session/interest.c` @
/// `_z_declare_data_slist_clone(zn->_remote_declares);`), and a publisher declared after reads it there.
/// The one declared again is answered by the id the client holds, so none is held that nothing takes
/// back, and nothing is taken back while an entity stands, which would shut a filter for as long as its
/// answer is on its way. The CONTROL is what it holds while the entity stands. Turned red by a row let
/// go of with what it told, by an answer under an id of its own (`InterestSide::keep`), or by the end of
/// one publisher that takes back what another was told.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn what_a_client_was_told_goes_with_the_entity_whatever_it_undeclared() {
    #[derive(Clone, Copy, Debug)]
    enum Scene {
        Gone,
        Again,
        FirstOfTwo,
        SecondOfTwo,
    }
    use Scene::{Again, FirstOfTwo, Gone, SecondOfTwo};
    const FIRST: u64 = 2;
    const SECOND: u64 = 3;
    const LAST: u64 = 5;
    each_seed(|seed| {
        for (kind, on, scene) in [AskedKind::Subscriber, AskedKind::Queryable]
            .into_iter()
            .flat_map(|kind| ["live/a", "live/*"].map(|on| (kind, on)))
            .flat_map(|(kind, on)| {
                [Gone, Again, FirstOfTwo, SecondOfTwo].map(|scene| (kind, on, scene))
            })
        {
            let case = format!("seed {seed:#x}, {kind:?} on {on}, {scene:?}");
            let sim = Sim::new(seed);
            let (listener, client, _heard) = a_client_dials_the_listener(&sim, answering(), |_| {});
            let ask = |id| {
                let ask = InterestAsk {
                    future: true,
                    aggregate: true,
                    ..kind.ask()
                };
                client.send(Command::Ask(id, ask, "live/a"));
                sim.turns_to_rest();
            };
            let end = |id| {
                client.send(Command::EndInterest(id));
                sim.turns_to_rest();
            };
            let ids = || {
                let mut ids: Vec<u64> = kind.told(&client).iter().map(|(_, id)| *id).collect();
                ids.sort_unstable();
                ids.dedup();
                ids
            };
            ask(FIRST);
            if matches!(scene, FirstOfTwo | SecondOfTwo) {
                ask(SECOND);
            }
            let row = kind.declare(&listener, on);
            sim.turns_to_rest();
            let before = ids();
            assert!(!before.is_empty(), "CONTROL: {case}");
            end(if matches!(scene, SecondOfTwo) {
                SECOND
            } else {
                FIRST
            });
            if matches!(scene, Again) {
                ask(LAST);
                assert!(kind
                    .told(&client)
                    .iter()
                    .any(|(asked, _)| *asked == Some(LAST)));
            }
            assert_eq!(ids(), before, "{case}: by the ids it holds");
            assert_eq!(
                kind.gone(&client),
                [] as [u64; 0],
                "{case}: while it stands"
            );
            listener.undeclare_entity(row);
            sim.turns_to_rest();
            let mut gone = kind.gone(&client);
            gone.sort_unstable();
            assert_eq!(gone, before, "{case}: each once");
        }
    });
}

/// A client that undeclares its publishers and declares others on other keys, more of them than its
/// listener keeps Interests of, is answered each and told its end, whatever stands of the ended ones: the
/// oldest is given up as its place is wanted, its declaration taken back, and the publisher declared
/// again on the key of one that stands is answered by what stands. The CONTROL is the declarations held
/// while the listener has places. Turned red by an ended Interest that keeps a place from one asked
/// (`TableViewMut::end_one_for`), by one given up whose declaration stands on, or by one given up for
/// the key it stands for.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn an_ended_interest_gives_its_place_up_with_what_it_told() {
    const ASKED: u64 = KEPT + 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut row = None;
        let (listener, client, _heard) =
            a_client_dials_the_listener_of(&sim, answering(), keeping_few(), |held| {
                row = Some(subscribe(held, "fleet/**"));
            });
        let ask = |id, at| {
            client.send(Command::Ask(
                id,
                of_subscribers(true, true, true),
                publisher_key(at),
            ));
            sim.turns_to_rest();
        };
        for at in 0..ASKED {
            ask(at + 1, at);
            let answered = told(&client, Some(at + 1));
            assert_eq!(answered.len(), 1, "seed {seed:#x}: {at}");
            assert_eq!(answered[0].1, whole(publisher_key(at)));
            client.send(Command::EndInterest(at + 1));
            sim.turns_to_rest();
            assert_eq!(
                held_by(&client).len() as u64,
                (at + 1).min(KEPT),
                "CONTROL: seed {seed:#x}: {at}"
            );
        }
        let gone = client.seen(|s| s.undeclared_subscribers.clone());
        ask(ASKED + 1, ASKED - KEPT);
        assert_eq!(client.seen(|s| s.undeclared_subscribers.clone()), gone);
        listener.undeclare_entity(row.expect("declared"));
        sim.turns_to_rest();
        assert_eq!(held_by(&client).len(), 0, "seed {seed:#x}: gone with it");
    });
}

/// A client that asks as zenoh's publishers and queriers do, each entity by itself and its Interest
/// ended as it goes (`zenoh/src/api/session.rs` @
/// `InterestOptions::KEYEXPRS + InterestOptions::SUBSCRIBERS,`), is told the end of each subscriber it was
/// told as that goes, though no Interest of its asks for it by then: the one that stood before the
/// Interest and the one declared since alike, once, an Interest of its asked meanwhile or not. One
/// declared after the Interest ended is told it not. The queryable it was told goes so too. The
/// CONTROL is what it holds while the Interest stands. Turned red by an Interest's end that leaves nothing
/// of what it told (`Unasked::Ended`), or by one that goes on being told.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn a_subscriber_told_for_a_plain_interest_goes_from_the_client_past_its_end() {
    const ENDED: u64 = 21;
    const BESIDE: u64 = 22;
    const NEXT: u64 = 23;
    const QUERIER: u64 = 24;
    each_seed(|seed| {
        for (beside, again) in [(false, false), (true, false), (false, true)] {
            let case = format!("seed {seed:#x}, another beside it {beside}, again {again}");
            let sim = Sim::new(seed);
            let mut rows = Vec::new();
            let (listener, client, _heard) =
                a_client_dials_the_listener(&sim, answering(), |held| {
                    rows.push(subscribe(held, "live/a"));
                });
            let ask = |id, of, key| {
                let ask = InterestAsk {
                    kinds: InterestKinds::KEYEXPRS | of,
                    ..of_subscribers(true, true, false)
                };
                client.send(Command::Ask(id, ask, key));
                sim.turns_to_rest();
            };
            let end = |id| {
                client.send(Command::EndInterest(id));
                sim.turns_to_rest();
            };
            let held = || held_by(&client).into_keys().collect::<Vec<_>>();
            ask(ENDED, InterestKinds::SUBSCRIBERS, "live/a");
            if beside {
                ask(BESIDE, InterestKinds::SUBSCRIBERS, "live/*");
            }
            rows.push(subscribe(&listener, "live/**"));
            sim.turns_to_rest();
            let ids: Vec<u64> = rows.iter().map(|row| wire_id(&listener, *row)).collect();
            assert_eq!(held(), ids, "CONTROL: {case}");
            end(ENDED);
            if again {
                ask(NEXT, InterestKinds::SUBSCRIBERS, "live/a");
            }
            assert_eq!(held(), ids, "{case}: while they stand");
            assert_eq!(client.seen(|s| s.undeclared_subscribers.len()), 0, "{case}");
            for row in rows {
                listener.undeclare_entity(row);
                sim.turns_to_rest();
            }
            assert_eq!(held(), [] as [u64; 0], "{case}: gone with them");
            for id in [BESIDE, NEXT] {
                end(id);
            }
            let later = subscribe(&listener, "live/a");
            sim.turns_to_rest();
            assert_eq!(held(), [] as [u64; 0], "{case}: asked for by none");
            listener.undeclare_entity(later);
            sim.turns_to_rest();
            assert_eq!(held(), [] as [u64; 0], "{case}");

            ask(QUERIER, InterestKinds::QUERYABLES, "live/a");
            let row = hold_queryable(&listener, "live/**");
            let id = wire_id(&listener, row);
            sim.turns_to_rest();
            end(QUERIER);
            assert_eq!(
                client.seen(|s| s.undeclared_queryables.clone()),
                [] as [u64; 0]
            );
            listener.undeclare_entity(row);
            sim.turns_to_rest();
            assert_eq!(client.seen(|s| s.undeclared_queryables.clone()), [id]);
        }
    });
}

/// What an asker that says no end of its Interest was told goes with the entities it stood for, each
/// once: zenoh-pico's peer beside a router asks its other peers too, plain
/// (`vendor/zenoh-pico/src/net/filtering.c` @
/// `// Add additional flags when in peer mode and connected to a router`), and tells them no end
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `// Build the declare message to send on the wire (only needed in client mode or multicast transport)`);
/// a client whose publisher or querier stands told none yet; and a router that dials the session asks it
/// nothing (`zenoh/src/net/routing/hat/broker/interests.rs` @ `impl HatInterestTrait for Hat {`). The CONTROL is what each was told while the
/// entities stood. Turned red by a declaration that nothing takes back, or taken back twice.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn what_an_asker_that_says_no_end_was_told_goes_once_with_the_entities() {
    const ASKED: u64 = 21;
    each_seed(|seed| {
        for (whatami, kind) in [
            (WhatAmI::Client, AskedKind::Subscriber),
            (WhatAmI::Client, AskedKind::Queryable),
            (WhatAmI::Peer, AskedKind::Subscriber),
            (WhatAmI::Peer, AskedKind::Queryable),
            (WhatAmI::Router, AskedKind::Subscriber),
            (WhatAmI::Router, AskedKind::Queryable),
        ] {
            let case = format!("seed {seed:#x}, {whatami:?} {kind:?}");
            let sim = Sim::new(seed);
            let (listener, client, _heard) = a_client_dials_the_listener(&sim, answering(), |_| {});
            let of_a_client = whatami == WhatAmI::Client;
            let asker = if of_a_client {
                client
            } else {
                let to = LISTENER_AT;
                let peer = sim.tcp_stand_in_dialling(CLIENT_HOST_COOP, to, 0xc3, whatami);
                sim.turns_until("its face", || listener.faces_up() == 2);
                peer
            };
            let first = kind.declare(&listener, "live/a");
            sim.turns_to_rest();
            let ask = InterestAsk {
                future: true,
                aggregate: of_a_client,
                ..kind.ask()
            };
            let asks = whatami != WhatAmI::Router;
            if asks {
                asker.send(Command::Ask(ASKED, ask, "live/a"));
                sim.turns_to_rest();
            }
            let rows = [first, kind.declare(&listener, "live/**")];
            let own = rows.map(|row| wire_id(&listener, row));
            sim.turns_to_rest();
            let answered: Vec<u64> = (kind.told(&asker).iter())
                .filter(|(asked, _)| *asked == Some(ASKED))
                .map(|(_, id)| *id)
                .collect();
            assert_eq!(answered.len(), usize::from(asks), "CONTROL: {case}");
            assert_eq!(answered.contains(&own[0]), asks && !of_a_client, "{case}");
            assert_eq!(kind.gone(&asker), [] as [u64; 0], "CONTROL: {case}");
            for row in rows {
                listener.undeclare_entity(row);
            }
            sim.turns_to_rest();
            // A queryable's own declaration is told every link, beside what answers for it.
            let itself = !of_a_client || matches!(kind, AskedKind::Queryable);
            let mut held = if itself { own.to_vec() } else { vec![] };
            held.extend(answered.iter().filter(|_| of_a_client));
            held.sort_unstable();
            let mut gone = kind.gone(&asker);
            gone.sort_unstable();
            assert_eq!(gone, held, "{case}: each once");
        }
    });
}

/// A client whose link takes one message at a time, whatever the order in which subscribers come and
/// go, room comes and the client ends its Interest or asks it again under another id: no end reaches it of
/// a declaration it does not hold; once the link has room it holds what the Interest that stands asks for,
/// each subscriber that meets it or the one declaration for them all, and of one it ended none whose
/// subscriber went; and nothing once none stands. Every sequence of five steps, of a plain Interest and of
/// an AGGREGATE one. Turned red by a subscriber told for an ended Interest (`Itself::Ended`), by one whose
/// end is told it alone there, by an ended row told of one that came after the last it stood for went, or
/// by one that goes with its Interest (`InterestSide::end`).
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness",
    feature = "push"
))]
#[test]
fn a_client_that_ends_its_interest_holds_nothing_that_went_whatever_the_order() {
    const STEPS: u32 = 5;
    const ENTITIES: [&str; 2] = ["fleet/**", "fleet/0"];
    // Come or go of each of the entities, room for one write, and the Interest's end or its asking.
    const CHOICES: u32 = 4;
    const ROOM: usize = ENTITIES.len();
    // A link whose room is withheld is stepped for as long as it is, so the world never rests.
    const TURNS: usize = 8;
    for aggregate in [false, true] {
        for sequence in 0..CHOICES.pow(STEPS) {
            let steps: Vec<u32> = (0..STEPS)
                .map(|at| sequence / CHOICES.pow(at) % CHOICES)
                .collect();
            // The room comes in the end whatever the last step was.
            if steps.last() == Some(&(ROOM as u32)) {
                continue;
            }
            let case = format!("{steps:?}, aggregate {aggregate}");
            let sim = Sim::new(0x5eed_0001);
            let mut standing: [Option<EntityRow>; ENTITIES.len()] = [None; ENTITIES.len()];
            let (listener, client, _heard) =
                a_client_dials_the_listener(&sim, answering(), |held| {
                    standing[0] = Some(subscribe(held, ENTITIES[0]));
                });
            let ask = |id| {
                let ask = of_subscribers(true, true, aggregate);
                client.send(Command::Ask(id, ask, publisher_key(0)));
            };
            let (mut id, mut asked) = (1, true);
            ask(id);
            sim.turns_to_rest();
            let at = sim
                .dialled_from(CLIENT_HOST, LISTENER_AT)
                .expect("the client dialled");
            sim.withhold_room(at);
            for step in steps {
                match step as usize {
                    entity if entity < ENTITIES.len() => match standing[entity].take() {
                        Some(row) => {
                            listener.undeclare_entity(row);
                        }
                        None => standing[entity] = Some(subscribe(&listener, ENTITIES[entity])),
                    },
                    ROOM => super::sim::room_for_one_write(at),
                    _ if asked => {
                        client.send(Command::EndInterest(id));
                        asked = false;
                    }
                    _ => {
                        id += 1;
                        ask(id);
                        asked = true;
                    }
                }
                (0..TURNS).for_each(|_| sim.turn());
            }
            sim.give_room(at);
            sim.turns_to_rest();
            // That no end comes of a declaration not held is `held_by`'s to say.
            let held = held_by(&client);
            let mut ids: Vec<u64> = (standing.iter().flatten())
                .map(|row| wire_id(&listener, *row))
                .collect();
            ids.sort_unstable();
            if aggregate {
                let one = usize::from(!ids.is_empty());
                assert!(held.len() <= one, "{case}: {held:?}");
                assert!(!asked || held.len() == one, "{case}: {held:?}");
            } else {
                assert!(held.keys().all(|id| ids.contains(id)), "{case}: {held:?}");
                assert!(!asked || held.len() == ids.len(), "{case}: {held:?}");
            }
            standing.into_iter().flatten().for_each(|row| {
                listener.undeclare_entity(row);
            });
            sim.turns_to_rest();
            assert_eq!(held_by(&client).len(), 0, "{case}: gone with them");
        }
    }
}

/// What a coop listener tells a coop client of a subscriber goes from the client with that
/// subscriber, though the publisher whose Interest it was told for went first: a publisher declared
/// after has no match. The subscriber is on a wider key, declared before the publisher or after it, and
/// the listener ends its first push or not. The CONTROL is the match while the subscriber stands, of
/// the first publisher and of one declared as it went. So of a querier and a queryable. Turned red by a declaration made for an
/// aggregated Interest that no message takes back once the Interest ended.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn what_a_listener_told_for_an_ended_interest_goes_with_its_subscriber() {
    use wz_capi_port::FilterPlane;
    const PUBLISHED: &str = "late/a";
    each_seed(|seed| {
        for ends in [
            crate::InitialFinal::NO_LINK,
            crate::InitialFinal::EVERY_PEER_LINK,
        ] {
            let kinds = [AskedKind::Subscriber, AskedKind::Queryable];
            for (first, kind) in [false, true]
                .iter()
                .flat_map(|first| kinds.map(|k| (*first, k)))
            {
                let case = format!("seed {seed:#x}, {ends:?}, {kind:?} first {first}");
                let sim = Sim::new(seed);
                let limits = SessionLimits::defaults();
                let (listener, _stand_in, _heard) =
                    a_client_dials_the_listener_that(&sim, answering(), limits, ends, |_| {});
                let client = sim.open_handed(
                    CLIENT_HOST_COOP,
                    client_config()
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xc2),
                            ..asks
                        })
                        .dial(vec![format!("tcp/{LISTENER_AT}")]),
                );
                let publisher = || {
                    let ask = wz_session_core::declare_form::InterestAsk {
                        mapping_id: 0,
                        suffix: Some(PUBLISHED),
                        aggregate: true,
                    };
                    let plane = match kind {
                        AskedKind::Queryable => FilterPlane::Queryables {
                            complete_required: false,
                        },
                        _ => FilterPlane::Subscribers,
                    };
                    let wire = WireKey::literal();
                    let filter = client
                        .declare_write_filter(
                            plane,
                            PUBLISHED,
                            &wire,
                            Some(ask),
                            Locality::Remote,
                            None,
                        )
                        .expect("a session with ids left declares")
                        .id;
                    sim.turns_to_rest();
                    filter
                };
                let matches = |filter| !client.write_filter_active(filter);
                let early = first.then(|| kind.declare(&listener, "late/**"));
                let went_first = publisher();
                let row = early.unwrap_or_else(|| kind.declare(&listener, "late/**"));
                sim.turns_to_rest();
                assert!(matches(went_first), "CONTROL: {case}");
                client.undeclare_write_filter(went_first);
                let beside = publisher();
                assert!(matches(beside), "CONTROL: {case}");
                client.undeclare_write_filter(beside);
                sim.turns_to_rest();
                let stands = publisher();
                assert!(matches(stands), "CONTROL: {case}");
                listener.undeclare_entity(row);
                sim.turns_to_rest();
                assert!(!matches(stands), "{case}: the one that stands");
                assert!(!matches(publisher()), "{case}");
            }
        }
    });
}

/// A coop client's publishers, as many as its session holds at most, against a coop listener's
/// subscribers, one to each publisher or one for them all, declared before or after them: every
/// write filter opens, is shut again by the subscribers' ends, and opens for the ones that come
/// after. The filter of one more publisher than a listener told to keep fewer Interests keeps is open
/// from its answer on, whatever stands. Turned red as `every_publisher_of_a_client_hears_of_its_subscriber_however_many_it_has` is,
/// and by a client that counts a declaration of an id it holds as another one.
#[cfg(feature = "interest-answer")]
#[test]
fn every_publisher_of_a_coop_client_matches_a_coop_listeners_subscriber() {
    use wz_capi_port::FilterPlane;
    use wz_session_core::declare_form::InterestAsk;
    each_seed(|seed| {
        let most = (caps::MAX_PUBLISHERS as u64).min(PUBLISHERS[3]);
        let every_kept = [PUBLISHERS[1], PUBLISHERS[2], most];
        let cases = every_kept
            .into_iter()
            .chain([KEPT])
            .filter(|many| *many <= MOST_KEPT)
            .flat_map(|publishers| [(publishers, false, false), (publishers, true, false)])
            .chain([(KEPT + 1, false, true), (KEPT + 1, true, true)]);
        for (publishers, wide, past) in cases {
            if !wide && publishers > SUBSCRIBERS {
                continue;
            }
            let limits = if past {
                keeping_few()
            } else {
                SessionLimits::defaults()
            };
            for first in [false, true] {
                let case = format!(
                    "seed {seed:#x}: {publishers} publishers, the subscribers first {first}, one \
                     for all {wide}, past the rows {past}"
                );
                let sim = Sim::new(seed);
                let mut rows = Vec::new();
                let (listener, _stand_in, _heard) =
                    a_client_dials_the_listener_of(&sim, answering(), limits, |listener| {
                        if first {
                            rows = hears_each(listener, publishers, wide);
                        }
                    });
                let client = sim.open_handed(
                    CLIENT_HOST_COOP,
                    client_config()
                        .asking(|asks| crate::OpenAsks {
                            zid: config_zid(0xc2),
                            ..asks
                        })
                        .dial(vec![format!("tcp/{LISTENER_AT}")]),
                );
                let filters: Vec<_> = (0..publishers)
                    .map(|at| {
                        client
                            .declare_write_filter(
                                FilterPlane::Subscribers,
                                publisher_key(at),
                                &WireKey::literal(),
                                Some(InterestAsk {
                                    mapping_id: 0,
                                    suffix: Some(publisher_key(at)),
                                    aggregate: true,
                                }),
                                Locality::Remote,
                                None,
                            )
                            .expect("a session with ids left declares")
                            .id
                    })
                    .collect();
                let open = || {
                    filters
                        .iter()
                        .filter(|filter| !client.write_filter_active(**filter))
                        .count()
                };
                sim.turns_to_rest();
                let unkept = usize::from(past);
                if !first {
                    assert_eq!(open(), unkept, "CONTROL: {case}");
                    rows = hears_each(&listener, publishers, wide);
                    sim.turns_to_rest();
                }
                assert_eq!(open(), filters.len(), "{case}");
                for row in rows {
                    listener.undeclare_entity(row);
                }
                sim.turns_to_rest();
                assert_eq!(open(), unkept, "{case}: the subscribers gone");
                hears_each(&listener, publishers, wide);
                sim.turns_to_rest();
                assert_eq!(open(), filters.len(), "{case}: the subscribers come again");
            }
        }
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
                        wz_capi_port::ListenerAsk::token(()),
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
fn subscribe(listener: &IpEngine, key: &str) -> EntityRow {
    subscribe_from(listener, key, Locality::Any)
}

/// [`subscribe`], taking what `origin` admits.
#[cfg(feature = "interest-answer")]
fn subscribe_from(listener: &IpEngine, key: &str, origin: Locality) -> EntityRow {
    listener
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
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

/// A client whose link's push is ended is told every subscriber the listener holds, each once and
/// ahead of that end, whatever it asked, and one that comes or goes later by one message; an
/// AGGREGATE Interest it asks beside them is answered by its own declaration. The CONTROL is the
/// listener that ends no push, whose client is told none before it asks. Turned red by a client told
/// the end of declarations it was told none of (`Replays::start_link_replay`), or by a retraction
/// with its declaration ahead (`Itself::InPart`).
#[cfg(feature = "interest-answer")]
#[test]
fn a_client_sent_the_end_of_a_push_is_told_every_subscriber_before_it() {
    const ASKED: u64 = 12;
    each_seed(|seed| {
        for ends in [false, true] {
            let sim = Sim::new(seed);
            let ends_a_push = if ends {
                crate::InitialFinal::EVERY_PEER_LINK
            } else {
                crate::InitialFinal::NO_LINK
            };
            let mut stood = None;
            let (listener, client, _heard) = a_client_dials_the_listener_that(
                &sim,
                answering(),
                SessionLimits::defaults(),
                ends_a_push,
                |listener| stood = Some(subscribe(listener, "live/a")),
            );
            let (subscribers, finals) =
                client.seen(|s| (s.subscribers.len(), s.initial_finals.clone()));
            if !ends {
                assert_eq!((subscribers, finals.len()), (0, 0), "CONTROL");
                continue;
            }
            assert_eq!(subscribers, 2, "the listener's own and the one beside it");
            assert_eq!(
                finals,
                [client.seen(|s| s.declares)],
                "ended behind them all"
            );
            client.send(Command::Ask(
                ASKED,
                of_subscribers(true, true, true),
                "live/*",
            ));
            sim.turns_to_rest();
            let answered = told(&client, Some(ASKED));
            assert_eq!(answered.len(), 1);
            assert_eq!(answered[0].1, whole("live/*"));
            let later = subscribe(&listener, "live/b");
            sim.turns_to_rest();
            assert_eq!(client.seen(|s| s.subscribers.len()), 4, "itself, once");
            listener.undeclare_entity(later);
            listener.undeclare_entity(stood.expect("declared"));
            sim.turns_to_rest();
            assert_eq!(
                client.seen(|s| s.subscribers.len()),
                4,
                "none declared again"
            );
            let gone = client.seen(|s| s.undeclared_subscribers.clone());
            assert_eq!(
                gone.len(),
                3,
                "each itself, and the aggregate they stood for"
            );
            assert!(gone.contains(&answered[0].0));
        }
    });
}

/// The first query of a client is answered as long after its link came up whether the listener
/// holds no subscriber the client asked nothing of or eight: the answer waits for the end of the
/// push (`Replays::holds_chains`), and what the client is told unasked ahead of that end takes none
/// of the turns the push is paced by. Turned red by such a subscriber counted into a turn
/// (`Itself::Unasked`).
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn a_clients_first_answer_waits_for_no_subscriber_it_is_told_unasked() {
    use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing};
    if !wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
        return;
    }
    let (mut policy, limits) = super::declaration_pace::snapshots(
        DeclarationSyncPacing::On,
        DeclarationSyncFinalInBurst::Off,
    );
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    let answered_after_ms = |seed, others: u64| {
        let sim = Sim::new(seed);
        let (_listener, client, _heard) = a_client_dials_the_listener_that(
            &sim,
            policy,
            limits,
            crate::InitialFinal::EVERY_PEER_LINK,
            |listener| {
                for at in 0..others {
                    subscribe(listener, publisher_key(at));
                }
                for key in ["live/asked", "live/b", "live/c", "live/d"] {
                    hold_queryable(listener, key);
                }
            },
        );
        client.send(Command::Query(1, "live/asked"));
        let mut waited_ms = 0;
        sim.turns_to_rest();
        while client.seen(|s| s.answers.is_empty()) {
            assert!(waited_ms < 1000, "the query is answered");
            sim.advance_ms(1);
            waited_ms += 1;
            sim.turns_to_rest();
        }
        let told = [told(&client, Some(0)), told(&client, None)].concat();
        assert_eq!(told.len() as u64, others + 1, "each told ahead of the end");
        waited_ms
    };
    each_seed(|seed| {
        let alone = answered_after_ms(seed, 0);
        assert!(alone > 0, "CONTROL: the answer waits for the push");
        assert_eq!(answered_after_ms(seed, 8), alone, "seed {seed:#x}");
    });
}

/// A client whose link takes one message at a time, whatever the order in which the entities its
/// Interests ask for come and go, room comes and an Interest is asked: no end reaches it of a
/// declaration it does not hold, at which zenoh-pico's closes its session
/// (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`), and once the link has
/// room it holds one aggregated declaration for each Interest an entity that stands meets, and each
/// queryable itself, and each subscriber where it was sent the end of the push, and nothing else.
/// One that asks its Interest plain holds each subscriber that stands itself, where it asks for
/// the ones held too, and otherwise each declared since. Every sequence of five steps, of the
/// subscribers and of the queryables. Turned red by a retraction told past a message its link did
/// not take (`replay::tell_asked`), by an answer told for an entity that went before its face was
/// told it and never ended (`Replay::unsettled`), and by one that names a subscriber gone while it
/// waited (`LinkAnswer::end`); and, of the plain ones, by the end of a subscriber that stood before
/// the Interest (`InboundSubInterest::itself`), or of one gone before its answer came to it
/// (`Itself::InPart`).
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness",
    feature = "push"
))]
#[test]
fn a_client_whose_link_takes_a_message_at_a_time_holds_what_stands_whatever_the_order() {
    const STEPS: u32 = 5;
    const ENTITIES: [&str; 2] = ["fleet/**", "fleet/0"];
    // Come or go of each of the entities, room for one write, and the late Interest's asking.
    const CHOICES: u32 = 4;
    const ROOM: usize = ENTITIES.len();
    // A link whose room is withheld is stepped for as long as it is, so the world never rests.
    const TURNS: usize = 8;
    let (subscribers, queryables) = (AskedKind::Subscriber, AskedKind::Queryable);
    // Of a client sent the end of the push, which is told every subscriber itself too, and of one
    // told what it asks alone, by an AGGREGATE Interest or by a plain one, the late one alone, in
    // the ones held and in what comes later or in the latter.
    for (kind, ended, current, aggregate) in [
        (subscribers, false, true, true),
        (subscribers, true, true, true),
        (queryables, false, true, true),
        (subscribers, false, true, false),
        (subscribers, false, false, false),
    ] {
        let asked_first = if aggregate { 2 } else { 0 };
        let interests = asked_first + 1;
        let initial_final = if ended {
            crate::InitialFinal::EVERY_PEER_LINK
        } else {
            crate::InitialFinal::NO_LINK
        };
        let told_itself = matches!(kind, AskedKind::Queryable) || ended || !aggregate;
        for sequence in 0..CHOICES.pow(STEPS) {
            let steps: Vec<u32> = (0..STEPS)
                .map(|at| sequence / CHOICES.pow(at) % CHOICES)
                .collect();
            // The room comes in the end whatever the last step was, and an Interest is asked once.
            if steps.last() == Some(&(ROOM as u32))
                || steps.iter().filter(|step| **step == CHOICES - 1).count() > 1
            {
                continue;
            }
            let case = format!("{kind:?} {steps:?}, {ended} {current} {aggregate}");
            let sim = Sim::new(0x5eed_0001);
            let (listener, client, _heard) = a_client_dials_the_listener_that(
                &sim,
                answering(),
                SessionLimits::defaults(),
                initial_final,
                |_| {},
            );
            // The subscriber every listener here holds, which meets none of the Interests.
            let before: Vec<u64> = held_by(&client).into_keys().collect();
            let ask = |at: u64| {
                let ask = InterestAsk {
                    current,
                    future: true,
                    aggregate,
                    ..kind.ask()
                };
                client.send(Command::Ask(at + 1, ask, publisher_key(at)));
            };
            (0..asked_first).for_each(ask);
            sim.turns_to_rest();
            let at = sim
                .dialled_from(CLIENT_HOST, LISTENER_AT)
                .expect("the client dialled");
            sim.withhold_room(at);
            // Its row, its id, and whether the Interest asks for it.
            let mut standing: [Option<(wz_capi_port::EntityRow, u64, bool)>; ENTITIES.len()] =
                [None; ENTITIES.len()];
            let mut late = false;
            for step in steps {
                match step as usize {
                    entity if entity < ENTITIES.len() => match standing[entity].take() {
                        Some((row, ..)) => {
                            listener.undeclare_entity(row);
                        }
                        None => {
                            let row = kind.declare(&listener, ENTITIES[entity]);
                            let told = current || late;
                            standing[entity] = Some((row, wire_id(&listener, row), told));
                        }
                    },
                    ROOM => super::sim::room_for_one_write(at),
                    _ if !late => {
                        late = true;
                        ask(asked_first);
                    }
                    _ => {}
                }
                (0..TURNS).for_each(|_| sim.turn());
            }
            sim.give_room(at);
            if !late {
                ask(asked_first);
            }
            if current {
                sim.turns_until("every Interest answered", || {
                    client.seen(|s| (1..=interests).all(|id| s.interest_finals.contains(&id)))
                });
            }
            sim.turns_to_rest();
            let mut held = std::collections::BTreeSet::new();
            for (declared, id) in client.seen(|s| match kind {
                AskedKind::Queryable => s.queryable_changes.clone(),
                _ => s.subscriber_changes.clone(),
            }) {
                if declared {
                    held.insert(id);
                } else {
                    assert!(held.remove(&id), "{case}: the end of {id}, not held");
                }
            }
            for id in before {
                assert!(held.remove(&id) || matches!(kind, AskedKind::Queryable));
            }
            if told_itself {
                for (_, id, told) in standing.iter().flatten() {
                    assert_eq!(held.remove(id), *told, "{case}: {id} is told itself");
                }
            }
            let met = match standing {
                _ if !aggregate => 0,
                [Some(_), _] => interests as usize,
                [None, Some(_)] => 1,
                [None, None] => 0,
            };
            assert_eq!(held.len(), met, "{case}: {held:?}");
        }
    }
}

/// The queriers of a client past the Interests its listener keeps are each answered as the kept ones
/// are, by one declaration under an id of its own, though two queryables meet them all, and where
/// none stands yet, one that is not complete: a client reads an aggregated answer by its own key, so
/// a queryable told on its wider key, then or later, leaves its querier asking nobody. Nothing tells
/// one past them of a complete queryable that comes later on a wider key, so the log says once that
/// queriers miss it. The CONTROL is the queriers whose Interests are kept, answered with none where
/// none stands, of which the log says nothing. Turned red by an answer by queryable, by one id for
/// each Interest no row holds, by one with nothing where none stands
/// (`SubscriberPeer::read_link_interest_as`), or by a log that says nothing of a querier's.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn a_querier_past_the_interests_kept_is_answered_as_the_kept_ones_are() {
    const QUERIERS: u64 = KEPT + 3;
    let limits = keeping_few();
    let said = usize::from(wz_session_core::dropped::DroppedLog::WRITES);
    super::warnings::keep();
    each_seed(|seed| {
        for stand in [true, false] {
            let sim = Sim::new(seed);
            let (_listener, client, _heard) =
                a_client_dials_the_listener_of(&sim, answering(), limits, |listener| {
                    if stand {
                        hold_queryable(listener, "fleet/*");
                        hold_queryable(listener, "fleet/**");
                    }
                });
            for (asked, unkept) in [(0..KEPT, 0), (KEPT..QUERIERS, said)] {
                let asked_to = asked.end;
                for at in asked {
                    let ask = InterestAsk {
                        kinds: InterestKinds::QUERYABLES,
                        ..of_subscribers(true, true, true)
                    };
                    client.send(Command::Ask(at + 1, ask, publisher_key(at)));
                }
                sim.turns_until("the DeclareFinal of every querier's Interest", || {
                    client.seen(|s| (1..=asked_to).all(|id| s.interest_finals.contains(&id)))
                });
                assert_eq!(told_of_unkept(), unkept, "of {asked_to}, stand {stand}");
            }
            let told = client.seen(|s| s.queryables_told.clone());
            let answers: Vec<_> = told
                .iter()
                .filter(|(asked, _)| asked.is_some_and(|asked| asked != 0))
                .collect();
            let asked: Vec<u64> = answers.iter().filter_map(|(asked, _)| *asked).collect();
            let from = if stand { 1 } else { KEPT + 1 };
            let one_each: Vec<u64> = (from..=QUERIERS).collect();
            assert_eq!(asked, one_each, "one to each, stand {stand}");
            let ids: std::collections::BTreeSet<u64> = answers.iter().map(|(_, id)| *id).collect();
            assert_eq!(ids.len(), one_each.len(), "seed {seed:#x}: {answers:?}");
            assert!(!ids.contains(&0));
            assert!(
                client.seen(|s| s.queryable_answers.iter().all(|(_, complete)| !complete)),
                "none is complete, stand {stand}"
            );
        }
    });
}

/// Each AGGREGATE Interest of a client's queriers is answered by an id of its own, as a peer holds
/// one queryable under an id, and by that id the client is told what its answer became: complete
/// once a complete queryable includes the Interest's key and no longer once that one went, its end
/// after the last queryable that met it went, its declaration again at the next one, and nothing
/// once the Interest ended. The CONTROL is the querier whose key the complete queryable does not
/// meet, told nothing of it. Turned red by answers that share an id (`LinkAnswer::end`), or by a
/// queryable told as itself alone (`tell_queryables`).
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn each_querier_of_a_client_is_answered_by_an_id_of_its_own_and_told_its_changes_by_it() {
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::QueryRef;

    const ASKED: [(u64, &str); 2] = [(13, "live/a"), (15, "live/b")];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut stood = Vec::new();
        let (listener, client, _heard) = a_client_dials_the_listener(&sim, answering(), |held| {
            // Two on one key, so the first to go leaves every answer as it is.
            stood.extend([
                hold_queryable(held, "live/*"),
                hold_queryable(held, "live/*"),
            ]);
        });
        for (interest, key) in ASKED {
            let ask = InterestAsk {
                kinds: InterestKinds::QUERYABLES,
                ..of_subscribers(true, true, true)
            };
            client.send(Command::Ask(interest, ask, key));
        }
        sim.turns_to_rest();
        assert_eq!(
            client.seen(|s| s.queryable_answers.clone()),
            ASKED.map(|(interest, _)| (interest, false)),
        );
        let ids = ASKED.map(|(interest, _)| {
            let told = client.seen(|s| s.queryables_told.clone());
            let mut answers = told.iter().filter(|(asked, _)| *asked == Some(interest));
            answers.next().expect("answered").1
        });
        assert!(ids[0] != 0 && ids[1] != 0 && ids[0] != ids[1], "{ids:?}");
        // How often the client was told each answer's declaration unasked, and whether its end.
        let words = || {
            client.seen(|s| {
                (
                    ids.map(|id| {
                        s.queryables_told
                            .iter()
                            .filter(|told| **told == (None, id))
                            .count()
                    }),
                    ids.map(|id| s.undeclared_queryables.contains(&id)),
                )
            })
        };
        assert_eq!(words(), ([0, 0], [false, false]));
        let whole = listener
            .declare_entity_on_wire(
                "live/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    true,
                    false,
                    QueryableSink::shared(
                        |_query: &QueryRef<'_>,
                         _row: wz_capi_port::QueryRow,
                         _queryable: wz_capi_port::QblId| {},
                    ),
                ),
            )
            .expect("the listener declares its queryable")
            .id;
        sim.turns_to_rest();
        assert_eq!(words(), ([1, 0], [false, false]), "complete now");
        listener.undeclare_entity(whole);
        sim.turns_to_rest();
        assert_eq!(words(), ([2, 0], [false, false]), "and no longer");
        listener.undeclare_entity(stood[0]);
        sim.turns_to_rest();
        assert_eq!(
            words(),
            ([2, 0], [false, false]),
            "another on its key stands"
        );
        listener.undeclare_entity(stood[1]);
        sim.turns_to_rest();
        assert_eq!(words(), ([2, 0], [true, true]), "the last one went");
        let next = hold_queryable(&listener, "live/**");
        sim.turns_to_rest();
        assert_eq!(words(), ([3, 1], [true, true]), "and one came");
        listener.undeclare_entity(next);
        client.send(Command::EndInterest(ASKED[0].0));
        sim.turns_to_rest();
        hold_queryable(&listener, "live/**");
        sim.turns_to_rest();
        assert_eq!(words(), ([3, 2], [true, true]), "the first Interest ended");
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

/// How many publishers a client declares: as many as a listener keeps rows of for each peer, one
/// past them, and many.
#[cfg(feature = "interest-answer")]
const PUBLISHERS: [u64; 4] = [KEPT, KEPT + 1, 40, 300];

/// The Interests of a peer a listener keeps rows of whatever its other peers ask, and the most one
/// opened under [`keeping_few`] keeps.
#[cfg(feature = "interest-answer")]
const KEPT: u64 = wz_session_core::row_pool::OWN_ROWS as u64;

/// The most Interests of one peer a listener that states nothing keeps, where no other peer asks: the
/// build's bound where its block is the host's pages, and else what a face's own table holds.
#[cfg(feature = "interest-answer")]
const MOST_KEPT: u64 = if cfg!(feature = "host-pages") {
    caps::MAX_INBOUND_SUB_INTERESTS as u64
} else {
    caps::INLINE_SUB_INTERESTS as u64
};

/// The limits of a listener that keeps [`KEPT`] Interests of a peer.
#[cfg(feature = "interest-answer")]
fn keeping_few() -> SessionLimits {
    super::entity_tables::lowered(|limits| {
        limits.select_max_inbound_sub_interests(Quota::at_most(KEPT as usize))
    })
}

/// The most subscribers a test declares one to a publisher: more publishers are heard by one on
/// all their keys.
#[cfg(feature = "interest-answer")]
const SUBSCRIBERS: u64 = 40;

/// The key of the client's publisher `at`, whose write filter asks Interest `at + 1`.
#[cfg(feature = "interest-answer")]
fn publisher_key(at: u64) -> &'static str {
    Box::leak(format!("fleet/{at}").into_boxed_str())
}

/// The write filter of each of `publishers` publishers of `client` asks its Interest, as
/// zenoh-pico's client asks one: current, future and aggregated. Each is answered to its end.
#[cfg(feature = "interest-answer")]
fn the_publishers_ask(sim: &Sim, client: &StandIn, publishers: u64) {
    for at in 0..publishers {
        client.send(Command::Ask(
            at + 1,
            of_subscribers(true, true, true),
            publisher_key(at),
        ));
    }
    sim.turns_until("the DeclareFinal of every filter's Interest", || {
        client.seen(|s| (1..=publishers).all(|id| s.interest_finals.contains(&id)))
    });
    sim.turns_to_rest();
}

/// The subscribers `client` holds of the listener, by id, as a zenoh client keeps them: a
/// declaration of an id it holds takes the place of the one before. A retraction names one it
/// holds, which zenoh-pico's client ends its session where it does not
/// (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`).
#[cfg(feature = "interest-answer")]
fn held_by(client: &StandIn) -> std::collections::BTreeMap<u64, String> {
    client.seen(|s| {
        let mut told = s.subscribers_told.iter();
        let mut held = std::collections::BTreeMap::new();
        for (declared, id) in &s.subscriber_changes {
            if *declared {
                let (_, told_id, key) = told.next().expect("each declaration is told once");
                assert_eq!(told_id, id, "in the order they arrived in");
                held.insert(*id, key.clone().expect("a key named whole"));
            } else {
                assert!(
                    held.remove(id).is_some(),
                    "a retraction of {id}, which the client was not told"
                );
            }
        }
        held
    })
}

/// The publishers of `publishers` whose write filter is open over what `client` holds: an
/// aggregated Interest of zenoh-pico's is met by a declaration on its own key and by none on a key
/// that takes it in (`vendor/zenoh-pico/src/session/interest.c` @
/// `bool is_matching = _z_session_interest_is_aggregate(_Z_RC_IN_VAL(intr))`).
#[cfg(feature = "interest-answer")]
fn open_filters(client: &StandIn, publishers: u64) -> Vec<u64> {
    let held = held_by(client);
    let keys: std::collections::BTreeSet<&str> = held.values().map(String::as_str).collect();
    (0..publishers)
        .filter(|at| keys.contains(publisher_key(*at)))
        .collect()
}

/// The subscribers a listener holds for `publishers` publishers: one on all their keys where
/// `wide`, or else one to each.
#[cfg(feature = "interest-answer")]
fn hears_each(listener: &IpEngine, publishers: u64, wide: bool) -> Vec<EntityRow> {
    if wide {
        return vec![subscribe(listener, "fleet/*")];
    }
    (0..publishers)
        .map(|at| subscribe(listener, publisher_key(at)))
        .collect()
}

/// Every publisher of a client is told of the subscriber that hears it, however many it has, one
/// subscriber hears them all or each its own, and whichever of the two came first: its filter is open
/// over what the client holds by id. It stays open while either of two subscribers is left, the
/// wider or the narrower, is shut by the end of both, each retraction of a declaration the client was
/// told, and opens again for the ones that come after. The CONTROL is a client before any
/// subscriber: every filter shut. Turned red by a listener that keeps fewer Interests of a peer than
/// it asks, which a subscriber on a wider key then opens no filter of, or by a retraction kept from
/// a client that was told the declaration.
#[cfg(feature = "interest-answer")]
#[test]
fn every_publisher_of_a_client_hears_of_its_subscriber_however_many_it_has() {
    each_seed(|seed| {
        for publishers in PUBLISHERS.into_iter().filter(|many| *many <= MOST_KEPT) {
            for wide in [false, true] {
                if !wide && publishers > SUBSCRIBERS {
                    continue;
                }
                for first in [false, true] {
                    let case = format!(
                        "seed {seed:#x}: {publishers} publishers, the subscribers first {first}, \
                         one for all {wide}"
                    );
                    let every: Vec<u64> = (0..publishers).collect();
                    let sim = Sim::new(seed);
                    let mut rows = Vec::new();
                    let (listener, client, _heard) =
                        a_client_dials_the_listener(&sim, answering(), |listener| {
                            if first {
                                rows = hears_each(listener, publishers, wide);
                            }
                        });
                    assert_eq!(
                        open_filters(&client, publishers),
                        [0_u64; 0],
                        "CONTROL: {case}"
                    );
                    the_publishers_ask(&sim, &client, publishers);
                    if !first {
                        rows = hears_each(&listener, publishers, wide);
                        sim.turns_to_rest();
                    }
                    assert_eq!(open_filters(&client, publishers), every, "{case}");
                    let other = subscribe(&listener, "fleet/**");
                    sim.turns_to_rest();
                    for row in rows {
                        listener.undeclare_entity(row);
                    }
                    sim.turns_to_rest();
                    assert_eq!(
                        open_filters(&client, publishers),
                        every,
                        "{case}: one subscriber left"
                    );
                    listener.undeclare_entity(other);
                    sim.turns_to_rest();
                    assert_eq!(
                        open_filters(&client, publishers),
                        [0_u64; 0],
                        "{case}: the subscribers gone"
                    );
                    hears_each(&listener, publishers, wide);
                    sim.turns_to_rest();
                    assert_eq!(
                        open_filters(&client, publishers),
                        every,
                        "{case}: the subscribers come again"
                    );
                    let other = subscribe(&listener, "fleet/**");
                    sim.turns_to_rest();
                    listener.undeclare_entity(other);
                    sim.turns_to_rest();
                    assert_eq!(
                        open_filters(&client, publishers),
                        every,
                        "{case}: the wider one gone"
                    );
                }
            }
        }
    });
}

/// A thousand publishers of one client are each heard by one subscriber on all their keys, which
/// came before them or after, shut by its end and opened by the next. Turned red by a bound of the
/// Interests kept of a peer below what a client of many publishers asks.
#[cfg(feature = "interest-answer")]
#[test]
fn a_thousand_publishers_of_a_client_hear_of_one_subscriber() {
    const MANY: u64 = 1000;
    if MOST_KEPT < MANY {
        // The build keeps fewer of a peer.
        return;
    }
    let every: Vec<u64> = (0..MANY).collect();
    for first in [false, true] {
        let sim = Sim::new(0x5eed_1000);
        let mut rows = Vec::new();
        let (listener, client, _heard) =
            a_client_dials_the_listener(&sim, answering(), |listener| {
                if first {
                    rows = hears_each(listener, MANY, true);
                }
            });
        the_publishers_ask(&sim, &client, MANY);
        if !first {
            rows = hears_each(&listener, MANY, true);
            sim.turns_to_rest();
        }
        assert_eq!(open_filters(&client, MANY), every, "first {first}");
        for row in rows {
            listener.undeclare_entity(row);
        }
        sim.turns_to_rest();
        assert_eq!(open_filters(&client, MANY), [0_u64; 0], "first {first}");
        hears_each(&listener, MANY, true);
        sim.turns_to_rest();
        assert_eq!(open_filters(&client, MANY), every, "first {first}: again");
    }
}

/// The warnings of an Interest no row was found for that this thread wrote since it last asked,
/// checked to name the limits it was past and what a publisher and a querier past them go without.
#[cfg(all(
    feature = "interest-answer",
    any(feature = "query", all(feature = "queryable", feature = "liveliness"))
))]
fn told_of_unkept() -> usize {
    let told: Vec<String> = super::warnings::take()
        .into_iter()
        .filter(|line| line.contains("kept no row of a peer's Interest"))
        .collect();
    for line in &told {
        for named in [
            "link to ",
            "(MAX_INBOUND_SUB_INTERESTS, ",
            " SESSION_MAX_INBOUND_SUB_INTERESTS, ",
            "puts may go unheard, queriers miss complete queryables",
        ] {
            assert!(line.contains(named), "{line}");
        }
    }
    told.len()
}

/// A client with one publisher more than its listener is told to keep the Interests of has that
/// publisher's filter open from its answer on, so it sends to a subscriber on a wider key that comes
/// later, stood as it asked or comes after another went, though no declaration on its key could tell
/// it of one; and the log says once that a row was refused, however many Interests more it asks. The
/// publishers kept are told as subscribers come and go. The CONTROL is the client whose Interests are
/// all kept, of which the log says nothing. Turned red by a log that says nothing of the first, or
/// says each, and by an aggregated Interest past those kept answered by what stands alone
/// (`AggregateBy::Open`).
#[cfg(all(feature = "interest-answer", feature = "query"))]
#[test]
fn a_listener_that_keeps_fewer_interests_than_asked_says_so_once() {
    let limits = keeping_few();
    let said = usize::from(wz_session_core::dropped::DroppedLog::WRITES);
    super::warnings::keep();
    each_seed(|seed| {
        for (publishers, unkept) in [(KEPT, 0), (KEPT + 1, said), (KEPT + 4, said)] {
            for first in [false, true] {
                let case = format!("seed {seed:#x}: {publishers} publishers, first {first}");
                let sim = Sim::new(seed);
                let mut rows = Vec::new();
                let (listener, client, _heard) =
                    a_client_dials_the_listener_of(&sim, answering(), limits, |listener| {
                        if first {
                            rows = hears_each(listener, publishers, true);
                        }
                    });
                assert_eq!(told_of_unkept(), 0, "CONTROL: {case}");
                the_publishers_ask(&sim, &client, publishers);
                assert_eq!(told_of_unkept(), unkept, "{case}");
                let every: Vec<u64> = (0..publishers).collect();
                let past: Vec<u64> = (KEPT..publishers).collect();
                if !first {
                    assert_eq!(
                        open_filters(&client, publishers),
                        past,
                        "{case}: none stands"
                    );
                    rows = hears_each(&listener, publishers, true);
                    sim.turns_to_rest();
                }
                assert_eq!(open_filters(&client, publishers), every, "{case}");
                for row in rows {
                    listener.undeclare_entity(row);
                }
                sim.turns_to_rest();
                assert_eq!(open_filters(&client, publishers), past, "{case}: it went");
                hears_each(&listener, publishers, true);
                sim.turns_to_rest();
                assert_eq!(open_filters(&client, publishers), every, "{case}: again");
                assert_eq!(told_of_unkept(), 0, "{case}: no more is said");
            }
        }
    });
}

/// A client that asks more Interests than the session has rows for leaves every other client the
/// rows kept for it: each publisher of the second is told as one subscriber on all their keys comes,
/// though the first took all it may of the rows the peers share, some of whose publishers are left
/// without one, their filters open before it. Turned red by a pool whose rows past those kept for each peer are any peer's to the last.
#[cfg(feature = "interest-answer")]
#[test]
fn a_client_that_asks_many_leaves_the_others_the_rows_they_are_kept() {
    const SESSION: u64 = 200;
    const MANY: u64 = SESSION + 1;
    let mut limits = SessionLimits::defaults();
    if !wz_session_core::peer_tables::SHARES_ROWS
        || MOST_KEPT < MANY
        || limits
            .select_session_max_inbound_sub_interests(Quota::at_most(SESSION as usize))
            // The rows kept for each face are less than the session's, so some are left to share.
            .and_then(|()| limits.select_max_faces(Quota::at_most(4)))
            .is_err()
    {
        // Each face keeps its rows itself, or the build keeps few of a peer.
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, many, _heard) =
            a_client_dials_the_listener_of(&sim, answering(), limits, |_| {});
        let few = sim.tcp_stand_in_dialling(PEER_HOST, LISTENER_AT, 0xc3, WhatAmI::Client);
        sim.turns_until("the listener to hold the second face", || {
            listener.faces_up() == 2
        });
        the_publishers_ask(&sim, &many, MANY);
        the_publishers_ask(&sim, &few, KEPT);
        assert_eq!(open_filters(&few, KEPT), [0_u64; 0], "seed {seed:#x}: kept");
        let kept = MANY - open_filters(&many, MANY).len() as u64;
        assert!(
            (KEPT + 1..=SESSION - KEPT).contains(&kept),
            "CONTROL: seed {seed:#x}: {kept} of the first's"
        );
        hears_each(&listener, MANY, true);
        sim.turns_to_rest();
        for (client, asked) in [(&few, KEPT), (&many, MANY)] {
            let every: Vec<u64> = (0..asked).collect();
            assert_eq!(open_filters(client, asked), every, "seed {seed:#x}");
        }
    });
}

/// A client whose Interests the listener keeps each is told a subscriber only where one of them asks
/// for it; so is one with an aggregated Interest more than the listener keeps, which is answered under
/// its own key; and one with a plain Interest more is told every subscriber from then on, one none of
/// its Interests asks for too, and each one's end. A subscriber that stood before, which nothing told
/// the client of, is told ahead of its end, so the client knows what ended. The CONTROL is the client
/// whose Interests are all kept. Turned red by a client told less than it asked for, by the end of a
/// subscriber it was never told of, or by one told every subscriber for a publisher past the rows.
#[cfg(feature = "interest-answer")]
#[test]
fn a_client_that_asks_more_than_is_kept_is_told_every_subscriber() {
    let limits = keeping_few();
    each_seed(|seed| {
        for (asked, aggregate) in [
            (KEPT, false),
            (KEPT, true),
            (KEPT + 1, false),
            (KEPT + 1, true),
        ] {
            let case = format!("seed {seed:#x}: {asked} Interests, aggregated {aggregate}");
            let every = asked > KEPT && !aggregate;
            let sim = Sim::new(seed);
            let mut before = None;
            let (listener, client, _heard) =
                a_client_dials_the_listener_of(&sim, answering(), limits, |listener| {
                    before = Some(subscribe(listener, "other/before"));
                });
            for at in 0..asked {
                client.send(Command::Ask(
                    at + 1,
                    of_subscribers(true, true, aggregate),
                    publisher_key(at),
                ));
            }
            sim.turns_until("the DeclareFinal of every Interest", || {
                client.seen(|s| (1..=asked).all(|id| s.interest_finals.contains(&id)))
            });
            sim.turns_to_rest();
            let held = || held_by(&client).into_values().collect::<Vec<String>>();
            let own: Vec<String> = (KEPT..asked)
                .filter(|_| aggregate)
                .map(|at| publisher_key(at).to_owned())
                .collect();
            assert_eq!(held(), own, "CONTROL: {case}: none other asked for");
            let after = subscribe(&listener, "other/after");
            sim.turns_to_rest();
            let told = every.then(|| String::from("other/after"));
            let expected: Vec<String> = own.iter().cloned().chain(told).collect();
            assert_eq!(held(), expected, "{case}");
            for row in before.into_iter().chain([after]) {
                listener.undeclare_entity(row);
            }
            sim.turns_to_rest();
            assert_eq!(held(), own, "{case}: both gone");
            assert_eq!(
                client.seen(|s| s.undeclared_subscribers.len()),
                if every { 2 } else { 0 },
                "{case}: the end of each it was told of"
            );
        }
    });
}

/// A token the session declares on `key`, named whole: its row.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
fn hold_token(session: &IpEngine, key: &str) -> EntityRow {
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::token(()),
        )
        .expect("the session declares the token")
        .id
}

/// The id the wire names the entity `row` by.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
fn wire_id(session: &IpEngine, row: EntityRow) -> u64 {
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
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa2),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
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

/// A kind of entity a peer's Interest asks for, of the tests that ask for each.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[derive(Clone, Copy, Debug)]
pub(super) enum AskedKind {
    Subscriber,
    Queryable,
    Token,
}

#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
impl AskedKind {
    pub(super) const EACH: [Self; 3] = [Self::Subscriber, Self::Queryable, Self::Token];

    /// A CURRENT Interest for the entities of this kind, each declared alone.
    pub(super) fn ask(self) -> InterestAsk {
        InterestAsk {
            kinds: match self {
                Self::Subscriber => InterestKinds::SUBSCRIBERS,
                Self::Queryable => InterestKinds::QUERYABLES,
                Self::Token => InterestKinds::TOKENS,
            },
            current: true,
            future: false,
            aggregate: false,
        }
    }

    /// Declare one on `key`, named whole, in `session`: its row.
    pub(super) fn declare(self, session: &IpEngine, key: &str) -> EntityRow {
        match self {
            Self::Subscriber => subscribe(session, key),
            Self::Queryable => hold_queryable(session, key),
            Self::Token => hold_token(session, key),
        }
    }

    /// Each declaration of one `peer` was told: the Interest it answers and its id, in the order
    /// they arrived.
    pub(super) fn told(self, peer: &StandIn) -> Vec<(Option<u64>, u64)> {
        peer.seen(|s| match self {
            Self::Subscriber => s
                .subscribers_told
                .iter()
                .map(|(asked, id, _)| (*asked, *id))
                .collect(),
            Self::Queryable => s.queryables_told.clone(),
            Self::Token => s.tokens_told.clone(),
        })
    }

    /// The id of each one `peer` was told went, in the order the retractions arrived.
    pub(super) fn gone(self, peer: &StandIn) -> Vec<u64> {
        peer.seen(|s| match self {
            Self::Subscriber => s.undeclared_subscribers.clone(),
            Self::Queryable => s.undeclared_queryables.clone(),
            Self::Token => s.undeclared_tokens.clone(),
        })
    }
}

/// A peer that asks for the entities of a kind while the session still tells it, a declaration a
/// turn, what the session declared before the link came up hears the end of one its answer named,
/// though that one went before its own turn came; and it is declared each before an answer names
/// it, as zenoh-pico hands an answer to the Interest that asked alone and its other filters read
/// the declarations of the link's coming up. Of each kind an Interest asks for. The CONTROL is the
/// one told in the first turn, whose end the peer hears too. Turned red by an answer written while
/// the face is owed declarations (`DirectSink::tell_before_answer`): the tables hold what the
/// answer alone named as told to nobody, so no end of it is sent and the peer keeps it for as long
/// as the link stands. The initial Final ends the declarations before the answer, in a turn of its
/// own or not, and comes once.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn an_entity_an_interests_answer_named_is_retracted_though_its_turn_never_came() {
    use wz_session_core::policy::{
        DeclarationSyncFinalInBurst, DeclarationSyncPacing, InterestAnswer,
    };

    const ASKED: u64 = 7;
    const KEYS: [&str; 8] = [
        "live/a", "live/b", "live/c", "live/d", "live/e", "live/f", "live/g", "live/h",
    ];
    const LAST: usize = KEYS.len() - 1;
    if !wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
        // Everything is told as the link comes up.
        return;
    }
    let told_and_ended = |seed: u64, kind: AskedKind, final_in_burst| {
        let sim = Sim::new(seed);
        let (mut policy, limits) =
            super::declaration_pace::snapshots(DeclarationSyncPacing::On, final_in_burst);
        policy
            .select_interest_answer(InterestAnswer::On)
            .expect("a build carrying interest-answer admits it on");
        let listener = sim.open_handed_under(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{LISTENER_AT}")])
                .under(limits),
            policy,
        );
        let rows = KEYS.map(|key| kind.declare(&listener, key));
        let ids = rows.map(|row| wire_id(&listener, row));
        let peer = sim.tcp_stand_in_dialling(PEER_HOST, LISTENER_AT, 0xc5, WhatAmI::Peer);
        sim.turns_until("the first told", || !kind.told(&peer).is_empty());
        sim.turns_to_rest();
        assert_eq!(
            kind.told(&peer)
                .into_iter()
                .map(|(_, id)| id)
                .collect::<Vec<_>>(),
            [ids[0]],
            "CONTROL: one {kind:?} a turn"
        );
        peer.send(Command::Ask(ASKED, kind.ask(), "live/*"));
        sim.turns_to_rest();
        let finals = || peer.seen(|s| s.interest_finals.clone());
        let ends = [wz_session_core::extbound::INITIAL_INTEREST_ID, ASKED];
        assert_eq!(
            (finals(), kind.told(&peer).len()),
            (vec![], 1),
            "{kind:?}, {final_in_burst:?}: the answer waits for the turns before it"
        );
        for gone in [rows[0], rows[LAST]] {
            listener.undeclare_entity(gone);
        }
        for _ in 0..2 * KEYS.len() {
            sim.advance_ms(super::declaration_pace::INTERVAL_MS);
            sim.turns_to_rest();
        }
        assert_eq!(finals(), ends, "{kind:?}, {final_in_burst:?}: each once");
        let (told, retracted) = (kind.told(&peer), kind.gone(&peer));
        assert!(
            retracted.contains(&ids[0]),
            "CONTROL: a {kind:?} told in its turn"
        );
        for (id, key) in ids.into_iter().zip(KEYS) {
            let first = told.iter().find(|(_, told)| *told == id);
            let stands = key != KEYS[0] && key != KEYS[LAST];
            assert!(
                first.is_some() || !stands,
                "{kind:?} {key} stands, and its peer is told of it"
            );
            assert_ne!(
                first,
                Some(&(Some(ASKED), id)),
                "{kind:?} {key}: declared to the peer before an answer names it"
            );
            assert_eq!(
                retracted.contains(&id),
                first.is_some() && !stands,
                "{kind:?} {key}: its end is told where the peer was told of it, and there alone"
            );
        }
    };
    each_seed(|seed| {
        for kind in AskedKind::EACH {
            for final_in_burst in [
                DeclarationSyncFinalInBurst::Off,
                DeclarationSyncFinalInBurst::On,
            ] {
                told_and_ended(seed, kind, final_in_burst);
            }
        }
    });
}

/// How many entities of each kind the session of [`RepliesInTurns`] declares, on `live/<n>`.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
const OF_EACH: usize = 100;

/// How many declarations a turn of [`RepliesInTurns`]'s pace tells.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
const A_TURN: usize = 25;

/// The turns that tell all [`RepliesInTurns`] declares, and those that answer for one kind of it.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
const TOLD_IN: usize = AskedKind::EACH.len() * OF_EACH / A_TURN;
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
const ANSWERED_IN: usize = OF_EACH / A_TURN;

/// How the peer of [`RepliesInTurns`] is linked.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkedOver {
    Datagrams,
    Stream,
}

/// A session that declared [`OF_EACH`] entities of each kind while it had no link, and the peer
/// its next link came up to, which was told the first turn of them.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
struct RepliesInTurns<'s> {
    sim: &'s Sim,
    over: LinkedOver,
    engine: crate::EngineHold<IpEngine>,
    peer: StandIn,
    /// The rows of each kind, in the order declared.
    rows: [Vec<EntityRow>; 3],
}

#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
impl<'s> RepliesInTurns<'s> {
    fn begun(
        sim: &'s Sim,
        over: LinkedOver,
        pacing: wz_session_core::policy::DeclarationSyncPacing,
    ) -> Self {
        use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing};
        let (mut policy, mut limits) =
            super::declaration_pace::snapshots(pacing, DeclarationSyncFinalInBurst::Off);
        policy
            .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
            .expect("a build carrying interest-answer admits it on");
        if pacing == DeclarationSyncPacing::On {
            limits
                .select_declaration_sync_burst_messages(A_TURN)
                .expect("a test build takes the burst");
        }
        let config = match over {
            LinkedOver::Datagrams => sim.config(),
            LinkedOver::Stream => client_config().dial(vec![format!("tcp/{STAND_IN_AT}")]),
        };
        let first = Self::peer(sim, over);
        let engine = sim
            .open_ip_keyed(
                SESSION_HOST,
                config
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                        redial_ms: core::num::NonZeroU64::new(50),
                        open_timeout_ms: 300,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xa1),
                        ..asks
                    })
                    .under(limits),
                policy,
                crate::OpenKeyIds::none(),
            )
            .expect("the session opens");
        let mut begun = Self {
            sim,
            over,
            engine,
            peer: first,
            rows: Default::default(),
        };
        begun.lose_link();
        begun.rows = AskedKind::EACH.map(|kind| {
            (0..OF_EACH)
                .map(|n| kind.declare(&begun.engine, &format!("live/{n}")))
                .collect()
        });
        begun.link_again();
        begun
    }

    fn peer(sim: &Sim, over: LinkedOver) -> StandIn {
        match over {
            LinkedOver::Datagrams => {
                sim.stand_in_announcing(STAND_IN_AT, 0xc5, WhatAmI::Peer, CatchAll::None)
            }
            LinkedOver::Stream => {
                sim.tcp_stand_in_announcing(STAND_IN_AT, 0xc5, WhatAmI::Peer, CatchAll::None)
            }
        }
    }

    /// Have the peer close its link, and the session read that it did.
    fn lose_link(&self) {
        use wz_capi_port::PeerLists;
        self.peer.send(Command::Close);
        self.sim
            .reads_until(&self.engine, "the link to be lost", || {
                self.engine.peer_identities().is_empty()
            });
    }

    /// Have the session dial a peer that starts anew, and tell it all that it tells with no time
    /// passed.
    fn link_again(&mut self) {
        use wz_capi_port::PeerLists;
        self.peer = Self::peer(self.sim, self.over);
        self.sim
            .steps_with_time(&self.engine, 1, "the link to be dialled again", || {
                !self.engine.peer_identities().is_empty()
            });
        self.sim.rest(&self.engine);
    }

    fn ask(&self, id: u64, kind: AskedKind) {
        self.peer.send(Command::Ask(id, kind.ask(), "live/*"));
        self.sim.rest(&self.engine);
    }

    /// How many declarations the peer was told, answers among them.
    fn declared(&self) -> usize {
        AskedKind::EACH
            .map(|kind| kind.told(&self.peer).len())
            .iter()
            .sum()
    }

    fn finals(&self) -> Vec<u64> {
        self.peer.seen(|s| s.interest_finals.clone())
    }

    /// Let the pace's interval pass: how many declarations the peer was told in it, and in how many
    /// datagrams.
    fn turn(&self) -> (usize, usize) {
        let sent = || (self.declared(), self.sim.addressed_to(STAND_IN_AT));
        let before = sent();
        self.sim.advance_ms(super::declaration_pace::INTERVAL_MS);
        self.sim.rest(&self.engine);
        // The step after the replay's last turn, due as that one was, begins the answer.
        self.sim.rest(&self.engine);
        let after = sent();
        (after.0 - before.0, after.1 - before.1)
    }

    /// The ids of the entities of `kind` that answered the Interest `asked`.
    fn answered(&self, kind: AskedKind, asked: u64) -> Vec<u64> {
        let told = kind.told(&self.peer).into_iter();
        told.filter(|(interest, _)| *interest == Some(asked))
            .map(|(_, id)| id)
            .collect()
    }

    /// The ids of the entities of `kind` the session declares now, in the order declared.
    fn ids(&self, kind: AskedKind) -> Vec<u64> {
        let rows = &self.rows[kind as usize];
        rows.iter().map(|row| wire_id(&self.engine, *row)).collect()
    }
}

/// A peer that asks for the tokens as soon as its link came up, amid the paced telling of what the
/// session declared before it, is told the rest of it, the initial Final, the answer and the
/// answer's Final, in that order and all at the pace: each turn a burst of declarations, in two
/// datagrams at most, over a link of datagrams or of a stream. A peer whose room for what comes is
/// a few datagrams, as a program's that sleeps between its reads, loses none. The CONTROL is that
/// the first turn told a burst and the Interest came before the second. Turned red by an Interest
/// that takes the pace off what is left (`Replays::owe_at_once`), an answer written in one turn
/// (`AnswerTurn`), or a paced turn whose declarations leave one by one (`Replays::walk_owed`).
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn an_interest_asked_amid_a_paced_replay_is_answered_behind_it_at_its_pace() {
    use wz_session_core::policy::DeclarationSyncPacing;

    const ASKED: u64 = 7;
    const INITIAL: u64 = wz_session_core::extbound::INITIAL_INTEREST_ID;
    if !wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        for over in [LinkedOver::Datagrams, LinkedOver::Stream] {
            let sim = Sim::new(seed);
            let told = RepliesInTurns::begun(&sim, over, DeclarationSyncPacing::On);
            let case = format!("seed {seed:#x}, {over:?}");
            assert_eq!(told.declared(), A_TURN, "CONTROL: {case}: the first turn");
            told.ask(ASKED, AskedKind::Token);
            assert_eq!(told.declared(), A_TURN, "{case}: no turn is taken early");
            for turn in 2..=TOLD_IN + ANSWERED_IN {
                let (declared, datagrams) = told.turn();
                assert_eq!(declared, A_TURN, "{case}: turn {turn}");
                assert!(datagrams <= 2, "{case}: turn {turn} in {datagrams}");
                let answered = turn.saturating_sub(TOLD_IN) * A_TURN;
                assert_eq!(
                    told.answered(AskedKind::Token, ASKED).len(),
                    answered,
                    "{case}: turn {turn}: the answer behind every declaration owed"
                );
                let finals = match turn {
                    turn if turn < TOLD_IN => vec![],
                    turn if turn < TOLD_IN + ANSWERED_IN => vec![INITIAL],
                    _ => vec![INITIAL, ASKED],
                };
                assert_eq!(told.finals(), finals, "{case}: turn {turn}");
            }
            assert_eq!(
                told.answered(AskedKind::Token, ASKED),
                told.ids(AskedKind::Token),
                "{case}"
            );
            assert_eq!(told.turn().0, 0, "{case}: nothing more is told");
            assert_eq!(told.finals(), [INITIAL, ASKED], "{case}: each once");
        }
    });
}

/// Three Interests asked together amid the paced replay are answered one behind the other, each
/// whole, in the order asked and at the pace. A token that goes amid the answer is answered where
/// the answer had reached it and not past that, its end told once either way; one declared amid it
/// is told once, as itself. Turned red by an Interest whose answer begins before an earlier one's
/// ended, or an answer that goes on from another place than it stopped at.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn interests_asked_together_are_answered_in_turn_as_entities_come_and_go() {
    use wz_session_core::policy::DeclarationSyncPacing;

    if !wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
        return;
    }
    let asks = [
        (7, AskedKind::Token),
        (8, AskedKind::Subscriber),
        (9, AskedKind::Queryable),
    ];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let told = RepliesInTurns::begun(&sim, LinkedOver::Datagrams, DeclarationSyncPacing::On);
        let mut tokens = told.ids(AskedKind::Token);
        for (asked, kind) in asks {
            told.ask(asked, kind);
        }
        // Into the first turn of the first answer.
        for _ in 1..=TOLD_IN {
            let _ = told.turn();
        }
        assert_eq!(
            told.answered(AskedKind::Token, 7),
            tokens[..A_TURN],
            "CONTROL: seed {seed:#x}"
        );
        let last = OF_EACH - 1;
        let rows = &told.rows[AskedKind::Token as usize];
        let gone = [tokens[0], tokens[last]];
        for row in [rows[0], rows[last]] {
            told.engine.undeclare_entity(row);
        }
        let come = wire_id(&told.engine, hold_token(&told.engine, "live/come"));
        let mut turns = 0;
        while told.finals().len() <= asks.len() {
            let (declared, datagrams) = told.turn();
            assert!(
                declared <= A_TURN + 1,
                "seed {seed:#x}: {declared} in a turn"
            );
            assert!(datagrams <= 3, "seed {seed:#x}: {datagrams} datagrams");
            turns += 1;
            assert!(turns < 4 * ANSWERED_IN, "seed {seed:#x}: each answer ends");
        }
        assert_eq!(told.finals(), [0, 7, 8, 9], "seed {seed:#x}");
        tokens.pop();
        assert_eq!(told.answered(AskedKind::Token, 7), tokens, "seed {seed:#x}");
        for (asked, kind) in &asks[1..] {
            assert_eq!(
                told.answered(*kind, *asked),
                told.ids(*kind),
                "seed {seed:#x}: {kind:?}"
            );
        }
        assert_eq!(AskedKind::Token.gone(&told.peer), gone, "seed {seed:#x}");
        let of_it = AskedKind::Token.told(&told.peer).into_iter();
        assert_eq!(
            of_it.filter(|(_, id)| *id == come).collect::<Vec<_>>(),
            [(None, come)],
            "seed {seed:#x}: told as itself"
        );
    });
}

/// A link lost amid a paced answer takes the answer with it: the next link's peer is told every
/// declaration again and answered nothing it did not ask, and its own Interest is answered whole.
/// Turned red by an answer or its turn kept past the link it was asked on.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn a_link_lost_amid_a_paced_answer_leaves_the_next_none_of_it() {
    use wz_session_core::policy::DeclarationSyncPacing;

    if !wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        for over in [LinkedOver::Datagrams, LinkedOver::Stream] {
            let sim = Sim::new(seed);
            let mut told = RepliesInTurns::begun(&sim, over, DeclarationSyncPacing::On);
            told.ask(7, AskedKind::Token);
            for _ in 1..=TOLD_IN {
                let _ = told.turn();
            }
            assert_eq!(
                told.answered(AskedKind::Token, 7).len(),
                A_TURN,
                "CONTROL: seed {seed:#x}, {over:?}: amid it"
            );
            told.lose_link();
            told.link_again();
            told.ask(8, AskedKind::Queryable);
            for _ in 1..TOLD_IN + ANSWERED_IN {
                assert_eq!(told.turn().0, A_TURN, "seed {seed:#x}, {over:?}");
            }
            assert_eq!(told.finals(), [0, 8], "seed {seed:#x}, {over:?}");
            assert_eq!(
                told.answered(AskedKind::Queryable, 8),
                told.ids(AskedKind::Queryable),
                "seed {seed:#x}, {over:?}"
            );
            assert_eq!(
                told.answered(AskedKind::Token, 7),
                [] as [u64; 0],
                "seed {seed:#x}"
            );
        }
    });
}

/// With no pace the replay and an answer behind it leave as they are asked, in as few datagrams as
/// hold them. The CONTROL of the paced ones: what gathers a turn is what gathers the whole.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn an_unpaced_replay_and_its_answer_leave_at_once_in_a_few_datagrams() {
    use wz_session_core::policy::DeclarationSyncPacing;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let told = RepliesInTurns::begun(&sim, LinkedOver::Datagrams, DeclarationSyncPacing::Off);
        let every = AskedKind::EACH.len() * OF_EACH;
        assert_eq!(told.declared(), every, "seed {seed:#x}");
        let before = sim.addressed_to(STAND_IN_AT);
        told.ask(7, AskedKind::Token);
        assert_eq!(told.declared(), every + OF_EACH, "seed {seed:#x}");
        assert_eq!(told.finals(), [0, 7], "seed {seed:#x}");
        let datagrams = sim.addressed_to(STAND_IN_AT) - before;
        assert!(datagrams <= 6, "seed {seed:#x}: {datagrams} datagrams");
    });
}

/// A paced turn whose datagram the session's socket lost, full or not, is told again and no other:
/// the peer is told each declaration once and the initial Final once, behind them, the last turn's
/// among what may be lost. CONTROL: the turn told the peer nothing. Turned red by a turn's
/// declarations held as told though their frame is lost, by one that has the whole replay told
/// again (`Turned::untell`), or by a Final that is not owed again.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness",
    feature = "push",
    feature = "query",
    feature = "threads",
    feature = "udp-listen"
))]
#[test]
fn a_paced_turn_whose_datagram_is_lost_is_told_again_alone() {
    use wz_session_core::policy::DeclarationSyncPacing;

    // ENOBUFS, as Linux numbers it.
    const NO_ROOM: i32 = 105;
    // Longer than a keep-alive, shorter than a turn.
    const PAST: usize = 100;
    if !wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        for lost in [2, TOLD_IN] {
            let sim = Sim::new(seed);
            let told =
                RepliesInTurns::begun(&sim, LinkedOver::Datagrams, DeclarationSyncPacing::On);
            for _ in 2..lost {
                assert_eq!(told.turn().0, A_TURN, "seed {seed:#x}");
            }
            sim.refuse_next_datagram_of(SESSION_HOST, PAST, NO_ROOM);
            assert_eq!(told.turn().0, 0, "CONTROL: seed {seed:#x}: turn {lost}");
            for _ in lost..=TOLD_IN + 2 {
                let _ = told.turn();
            }
            for kind in AskedKind::EACH {
                let heard: Vec<u64> = kind.told(&told.peer).iter().map(|(_, id)| *id).collect();
                assert_eq!(
                    heard,
                    told.ids(kind),
                    "seed {seed:#x}: {kind:?}, turn {lost}"
                );
            }
            assert_eq!(told.finals(), [0], "seed {seed:#x}: turn {lost}");
        }
    });
}

/// A put made while a link still owes its peer tokens goes behind them all and behind nothing else:
/// amid a paced replay the tokens leave as the put is made, with no time passed, and the rest of the
/// declarations keep their turns; so where the socket loses the first of them, and where it lost the
/// whole of a replay that is not paced. One that may be dropped waits no longer than its wait. The
/// CONTROLs are that the peer knew no token before the put, and that a turn with no put tells its
/// burst alone. Turned red by a put that no token is asked ahead for (`Replays::ask_first`), which
/// waits the replay out or goes before them, by tokens told ahead of their turns where no put met
/// them, or by a link that lets its sends go as it loses what it was told (`Replays::tokens_left_at`).
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "push",
    feature = "query",
    feature = "threads",
    feature = "udp-listen",
    wz_tokens_first
))]
#[test]
fn a_put_amid_a_replay_goes_behind_its_tokens_and_behind_nothing_else() {
    use std::collections::BTreeSet;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::policy::DeclarationSyncPacing;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    // ENOBUFS, as Linux numbers it.
    const NO_ROOM: i32 = 105;
    // Longer than a keep-alive and shorter than a token; longer than a token and shorter than a
    // frame of many.
    const PAST_A_BEACON: usize = 10;
    const PAST_ONE: usize = 100;
    // What a put that may be dropped waits at most.
    const DROP_WAIT_MS: u64 = 10;
    let mut cases = Vec::new();
    for congestion in [CongestionControl::Block, CongestionControl::Drop] {
        if wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
            cases.push((
                DeclarationSyncPacing::On,
                LinkedOver::Stream,
                congestion,
                false,
            ));
            cases.push((
                DeclarationSyncPacing::On,
                LinkedOver::Datagrams,
                congestion,
                false,
            ));
            cases.push((
                DeclarationSyncPacing::On,
                LinkedOver::Datagrams,
                congestion,
                true,
            ));
        }
        cases.push((
            DeclarationSyncPacing::Off,
            LinkedOver::Datagrams,
            congestion,
            true,
        ));
    }
    each_seed(|seed| {
        for &(pacing, over, congestion, lost) in &cases {
            let case = format!("seed {seed:#x}: {pacing:?}, {over:?}, {congestion:?}, lost {lost}");
            let paced = pacing == DeclarationSyncPacing::On;
            let sim = Sim::new(seed);
            let mut told = RepliesInTurns::begun(&sim, over, pacing);
            if paced {
                assert_eq!(told.turn().0, A_TURN, "CONTROL: {case}");
                if lost {
                    sim.refuse_next_datagram_of(SESSION_HOST, PAST_A_BEACON, NO_ROOM);
                }
            } else {
                told.lose_link();
                sim.refuse_datagrams_of(SESSION_HOST, PAST_ONE, (0, usize::MAX), NO_ROOM);
                told.link_again();
            }
            told.peer.send(Command::DeclareSubscriber(1, "car/speed"));
            sim.rest(&told.engine);
            assert_eq!(
                AskedKind::Token.told(&told.peer),
                [],
                "CONTROL: {case}: no token told"
            );
            let before = told.declared();
            let clock = sim.clock();
            let at_us = clock.now_us();
            let _ = told.engine.publish_on_wire_all(
                "car/speed",
                &WireKey::literal(),
                b"live",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(congestion),
            );
            let waited_ms = (clock.now_us() - at_us) / 1_000;
            if !lost {
                assert_eq!(waited_ms, 0, "{case}");
            } else if congestion == CongestionControl::Drop {
                assert!(waited_ms <= DROP_WAIT_MS, "{case}: waited {waited_ms} ms");
            }
            sim.rest(&told.engine);
            let (changes, heard) = told
                .peer
                .seen(|seen| (seen.entity_changes.clone(), seen.samples.len()));
            assert!(
                heard == 1 || (lost && congestion == CongestionControl::Drop),
                "{case}: {heard} heard"
            );
            let tokens = changes.iter().filter(|(kind, _)| *kind == "token");
            assert!(
                tokens.clone().all(|(_, puts)| *puts == 0),
                "{case}: a token behind the put"
            );
            if heard == 1 {
                let known: BTreeSet<u64> = AskedKind::Token
                    .told(&told.peer)
                    .into_iter()
                    .map(|(_, id)| id)
                    .collect();
                assert_eq!(known.len(), OF_EACH, "{case}: each token before the put");
            }
            if paced && !lost {
                assert_eq!(
                    told.declared(),
                    before + OF_EACH,
                    "{case}: the tokens alone"
                );
                for turn in 0..TOLD_IN {
                    assert!(told.turn().0 <= A_TURN, "{case}: turn {turn}");
                }
                for kind in AskedKind::EACH {
                    let heard: Vec<u64> = kind
                        .told(&told.peer)
                        .into_iter()
                        .map(|(_, id)| id)
                        .collect();
                    assert_eq!(
                        heard,
                        told.ids(kind),
                        "{case}: {kind:?} once each, in order"
                    );
                }
                assert_eq!(told.finals(), [0], "{case}");
            }
        }
    });
}

/// Two Interests asked while the replay goes on are answered in what its last turn leaves of its
/// burst, and the second in what the first leaves of its own: no interval tells more than a burst,
/// and none less while something is owed. Turned red by an answer that begins a turn of its own
/// (`Replays::answer_turn`), which tells two bursts at one instant, or one that waits out a turn that
/// was not spent.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn an_answer_takes_what_the_turn_before_it_left_of_its_burst() {
    use wz_session_core::policy::DeclarationSyncPacing;

    // Of the last kind told, none of them told yet.
    const GONE: usize = 5;
    if !wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        for over in [LinkedOver::Datagrams, LinkedOver::Stream] {
            let sim = Sim::new(seed);
            let mut told = RepliesInTurns::begun(&sim, over, DeclarationSyncPacing::On);
            let case = format!("seed {seed:#x}, {over:?}");
            let tokens = &mut told.rows[AskedKind::Token as usize];
            for row in tokens.split_off(OF_EACH - GONE) {
                told.engine.undeclare_entity(row);
            }
            told.ask(7, AskedKind::Token);
            told.ask(8, AskedKind::Subscriber);
            let mut left = (TOLD_IN - 1) * A_TURN - GONE + 2 * OF_EACH - GONE;
            while left > 0 {
                let (declared, datagrams) = told.turn();
                assert_eq!(declared, left.min(A_TURN), "{case}: {left} left");
                assert!(datagrams <= 4, "{case}: {datagrams} datagrams");
                left -= declared;
            }
            assert_eq!(told.finals(), [0, 7, 8], "{case}");
            for (asked, kind) in [(7, AskedKind::Token), (8, AskedKind::Subscriber)] {
                assert_eq!(
                    told.answered(kind, asked),
                    told.ids(kind),
                    "{case}: {kind:?}"
                );
            }
        }
    });
}

/// Have a session of this engine under `limits` and `policy` ask a paced one, a burst of [`A_TURN`]
/// every interval, for its tokens as soon as it is up: how many it had as its get ended, within the
/// time the turns take, the replay's and then the answer's; how many the paced one holds; how many
/// intervals passed; and how many links it dialled.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness",
    feature = "liveliness-get"
))]
fn gets_the_tokens_of_a_paced_session(
    seed: u64,
    policy: SessionPolicy,
    limits: SessionLimits,
) -> (usize, usize, usize, usize) {
    use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing};

    let held = caps::MAX_LOCAL_TOKENS.min(1000);
    let (mut paced, mut pace) = super::declaration_pace::snapshots(
        DeclarationSyncPacing::On,
        DeclarationSyncFinalInBurst::Off,
    );
    paced
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    pace.select_declaration_sync_burst_messages(A_TURN)
        .expect("a test build takes the burst");
    let sim = Sim::new(seed);
    // The end of the replay is what settles it for the asker, which asks for no declarations.
    let ends = crate::InitialFinal::EVERY_PEER_LINK;
    let (_listener, _stand_in, _heard) =
        a_client_dials_the_listener_that(&sim, paced, pace, ends, |listener| {
            for n in 0..held {
                let _ = hold_token(listener, &format!("live/{n}"));
            }
        });
    let client = sim.open_handed_under(
        CLIENT_HOST_COOP,
        client_config()
            .with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc2),
                ..asks
            })
            .dial(vec![format!("tcp/{LISTENER_AT}")])
            .under(limits),
        policy,
    );
    let (issued, leg) = super::snapshot::ask(&client, "live/*", 10_000, None);
    assert_eq!(issued, Ok(1), "one leg: the listener");
    let mut turns = 0;
    sim.turns_to_rest();
    while !leg.lock().ended {
        assert!(
            turns <= 2 * held.div_ceil(A_TURN),
            "seed {seed:#x}: {turns} turns, {} heard",
            super::snapshot::keys(&leg).len()
        );
        // By halves, so a time shorter than an interval is over before the interval's burst is due,
        // whichever end the world steps first.
        for _ in 0..2 {
            sim.advance_ms(super::declaration_pace::INTERVAL_MS / 2);
            sim.turns_to_rest();
        }
        turns += 1;
    }
    let had = super::snapshot::keys(&leg).len();
    // Past what a lost link waits before it is dialled again.
    sim.advance_ms(60);
    sim.turns_to_rest();
    let dialled = sim.dialled(CLIENT_HOST_COOP, LISTENER_AT).begun;
    (had, held, turns, dialled)
}

/// A session of this engine that asks a paced one for its tokens as soon as it is up has them all
/// within the time the turns take: the replay's and then the answer's, whatever it was told of them
/// before. Turned red by an answer whose turns come later than the pace has them, or one that waits
/// for something the asker never sends.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness",
    feature = "liveliness-get"
))]
#[test]
fn a_liveliness_get_of_a_paced_session_ends_as_its_last_turn_does() {
    if !wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
        return;
    }
    each_seed(|seed| {
        let (policy, limits) = (SessionPolicy::defaults(), SessionLimits::defaults());
        let (had, held, _, dialled) = gets_the_tokens_of_a_paced_session(seed, policy, limits);
        assert_eq!((had, dialled), (held, 1), "seed {seed:#x}");
    });
}

/// A session that loses a link whose peer's first declarations make no progress in
/// DECLARATION_SYNC_FINAL_TIMEOUT_MS keeps the link of a paced peer through its replay and its answer,
/// under the time a build takes by default and under one of three intervals, which the turns together
/// outlast: each turn is progress. The CONTROL is a time shorter than an interval, which loses the
/// link amid the replay. Turned red by an interval of the pace that tells nothing
/// while something is owed, or by a time counted from the link's coming up.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness",
    feature = "liveliness-get",
    feature = "declaration-sync-lose-link"
))]
#[test]
fn a_paced_replay_and_its_answer_outlast_no_sync_timeout() {
    use wz_session_core::policy::DeclarationSyncTimeout;

    if !wz_session_core::replay_pacing::ReplayPacing::REACHABLE {
        return;
    }
    let mut policy = SessionPolicy::defaults();
    policy
        .select_declaration_sync_timeout(DeclarationSyncTimeout::LoseLink)
        .expect("a build with declaration-sync-lose-link allows both values");
    let interval_ms = super::declaration_pace::INTERVAL_MS as usize;
    let within = |wait_ms: usize| {
        let mut limits = SessionLimits::defaults();
        limits
            .select_declaration_sync_final_timeout_ms(wait_ms)
            .expect("a test build's domain holds every wait");
        limits
    };
    each_seed(|seed| {
        for limits in [SessionLimits::defaults(), within(3 * interval_ms)] {
            let (had, held, turns, dialled) =
                gets_the_tokens_of_a_paced_session(seed, policy, limits);
            assert_eq!((had, dialled), (held, 1), "seed {seed:#x}");
            assert!(turns > 3, "CONTROL: seed {seed:#x}: {turns} intervals");
        }
        let (_, _, _, dialled) =
            gets_the_tokens_of_a_paced_session(seed, policy, within(interval_ms / 2));
        assert!(dialled > 1, "CONTROL: seed {seed:#x}: the link was lost");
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

/// A queryable the session declares on `key`, named whole, which answers nothing: its row.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
fn hold_queryable(session: &IpEngine, key: &str) -> EntityRow {
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::QueryRef;
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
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
        .expect("the session declares the queryable")
        .id
}

/// A liveliness subscriber the session declares on `key`, named whole, with no history: its row.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
fn watch_tokens(session: &IpEngine, key: &str) -> EntityRow {
    use wz_session_core::declare::liveliness_sample::LivelinessSample;
    let sink = wz_capi_port::LivelinessSink::shared(|_sample: LivelinessSample<'_>| {});
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink),
        )
        .expect("the session declares the liveliness subscriber")
        .id
}

/// A write filter of the session that asks for the subscribers on `key`, named whole: its row.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
fn ask_for_subscribers(session: &IpEngine, key: &str) -> wz_capi_port::FilterId {
    session
        .declare_write_filter(
            wz_capi_port::FilterPlane::Subscribers,
            key,
            &WireKey::literal(),
            Some(wz_session_core::declare_form::InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("the session declares the write filter")
        .id
}

/// The kinds of entity the tests of the order of kinds declare, mixed, in the order declared.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
const MIXED: [&str; 5] = [
    "token",
    "queryable",
    "subscriber",
    "queryable",
    "subscriber",
];

/// Declare an entity of each kind of [`MIXED`], in its order, each on a key of its own under
/// `mixed/`.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
fn declare_mixed(session: &HandedSession) {
    for (at, kind) in MIXED.into_iter().enumerate() {
        let key = format!("mixed/{at}");
        let _row = match kind {
            "token" => hold_token(session, &key),
            "queryable" => hold_queryable(session, &key),
            _ => subscribe(session, &key),
        };
    }
}

/// A CURRENT Interest for the subscribers, the queryables and the tokens on a key is answered one
/// kind after another, whatever order the session declared them in: every subscriber, then every
/// queryable, then the token, then the Interest's `DeclareFinal`, as zenoh-pico answers one
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `ret = _z_interest_send_decl_queryable(zn, id, NULL, restr_key_opt);`). Turned red by an
/// answer that walks the one table of entities in its slot order, the order declared
/// (`told_pass` read by no step of `SessionTables::next_declared`). One for some of the kinds is
/// answered with those alone, whole or as an AGGREGATE, which is told once for each kind asked.
/// Turned red by a kind the answer's walk reads though it was not asked for (`answer_link`).
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn a_current_interest_is_answered_by_the_kinds_it_asks_one_after_another_as_zenoh_pico_answers_it()
{
    let kinds = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES | InterestKinds::TOKENS;
    let asks: [(InterestKinds, bool, &[&str]); 6] = [
        (
            kinds,
            false,
            &[
                "subscriber",
                "subscriber",
                "queryable",
                "queryable",
                "token",
                "final",
            ],
        ),
        (InterestKinds::TOKENS, false, &["token", "final"]),
        (
            InterestKinds::QUERYABLES,
            false,
            &["queryable", "queryable", "final"],
        ),
        (
            InterestKinds::SUBSCRIBERS | InterestKinds::TOKENS,
            false,
            &["subscriber", "subscriber", "token", "final"],
        ),
        (kinds, true, &["subscriber", "queryable", "token", "final"]),
        (InterestKinds::QUERYABLES, true, &["queryable", "final"]),
    ];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let asker = sim.tcp_stand_in_announcing(STAND_IN_AT, 0xc6, WhatAmI::Peer, CatchAll::None);
        let session = sim.open_handed_under(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa4),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            answering(),
        );
        sim.turns_until("the session to hold the asker's face", || {
            session.faces_up() == 1
        });
        declare_mixed(&session);
        sim.turns_to_rest();
        for (asked, (kinds, aggregate, answered)) in (7u64..).zip(asks) {
            let ask = InterestAsk {
                kinds,
                current: true,
                future: false,
                aggregate,
            };
            let before = asker.seen(|s| s.declaration_order.len());
            asker.send(Command::Ask(asked, ask, "mixed/*"));
            sim.turns_until("the DeclareFinal of the Interest", || {
                asker.seen(|s| s.interest_finals.contains(&asked))
            });
            assert_eq!(
                asker.seen(|s| s.declaration_order[before..].to_vec()),
                answered,
                "the kinds of the answer to {kinds:?}, an AGGREGATE {aggregate}, in the order they \
                 reached the wire"
            );
        }
    });
}

/// A peer that dials a session is pushed what the session declared one kind after another,
/// whatever order the session declared them in: every subscriber, then every queryable, then the
/// token, then the push's `DeclareFinal`, as zenoh-pico pushes them to a new peer
/// (`vendor/zenoh-pico/src/session/interest.c` @
/// `_Z_RETURN_IF_ERR(_z_interest_send_decl_queryable(zn, 0, peer, NULL));`), by the one walk an
/// Interest's answer takes. What the session asks its peer goes before all of them, though declared
/// last: the peer sends to a subscriber as soon as it reads it, and the tokens the session asked for
/// before that it hears of first. Turned red by a push that walks the one table of entities in its slot
/// order, the order declared (`told_pass` read by no step of `SessionTables::next_declared`), or by
/// one that tells an ask after what the session offers.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn a_new_peer_is_pushed_the_declarations_one_kind_after_another_as_zenoh_pico_pushes_them() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = sim.open_handed_under(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa3),
                    ..asks
                })
                .listen(vec![format!("tcp/{LISTENER_AT}")]),
            SessionPolicy::defaults(),
        );
        declare_mixed(&listener);
        let _tokens = watch_tokens(&listener, "mixed/*");
        let _filter = ask_for_subscribers(&listener, "mixed/*");
        let peer = sim.tcp_stand_in_dialling(PEER_HOST, LISTENER_AT, 0xc5, WhatAmI::Peer);
        sim.turns_until("the DeclareFinal of the push", || {
            peer.seen(|s| !s.initial_finals.is_empty())
        });
        let pushed: Vec<&str> = peer.seen(|s| {
            s.declaration_order
                .iter()
                .copied()
                .filter(|kind| *kind != "keyexpr")
                .collect()
        });
        assert_eq!(
            pushed,
            [
                "subscriber",
                "subscriber",
                "queryable",
                "queryable",
                "token",
                "final"
            ],
            "the kinds of the push, in the order they reached the wire"
        );
        assert_eq!(
            peer.seen(|s| s.declares_before_interests.clone()),
            [0, 0],
            "how many declarations came before each ask"
        );
    });
}

/// A client that asks for the tokens and declares its subscriber in one frame, as a node whose link
/// came up tells both, hears of the listener's token before what the listener's program puts as it
/// is told of that subscriber, whichever way the listener answers an Interest asked again. Where the
/// link has no room as the frame comes, so the answer is owed still, a blocking put of that program
/// ends, whatever its answer, with the link standing: the read that owes the answer is the one the
/// program holds. The answer goes as the room comes, and a put then. Turned red by
/// a subscriber's declaration read before the answers its frame put off are written
/// (`DirectSink::on_declare`), or by a put that waits for an answer its own read owes.
#[cfg(all(
    feature = "interest-answer",
    feature = "liveliness",
    feature = "push",
    feature = "remote-declaration-watch"
))]
#[test]
fn an_asked_for_token_goes_before_a_put_made_as_the_subscriber_behind_its_ask_is_read() {
    use crate::EngineHold;
    use wz_capi_port::DeclWatchSink;
    use wz_session_core::decl_watch::{DeclPlane, DeclWatchEvent, DeclWatchKey};
    use wz_session_core::policy::RepeatedCurrentInterest;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    const LIVE: &str = "pub/live";
    const ASKED: u64 = 31;
    // Whether the link has no room as the frame comes, but once the put made then ended.
    for (value, room_late) in [
        RepeatedCurrentInterest::AnswerEach,
        RepeatedCurrentInterest::AnswerOnce,
    ]
    .into_iter()
    .flat_map(|value| [false, cfg!(wz_send_waits)].map(|late| (value, late)))
    {
        each_seed(|seed| {
            let case = format!("{value:?}, room late {room_late}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let mut policy = answering();
            policy
                .select_repeated_current_interest(value)
                .expect("a test build admits either value");
            let config = client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{LISTENER_AT}")]);
            let listener = sim.open_handed_under(SESSION_HOST, config, policy);
            hold_token(&listener, "alive/pub");
            let client = sim.tcp_stand_in_dialling_with(
                CLIENT_HOST,
                LISTENER_AT,
                0xc1,
                WhatAmI::Peer,
                CatchAll::Held,
            );
            sim.turns_until("the listener to hold the client's face", || {
                listener.faces_up() == 1
            });
            sim.turns_to_rest();
            let told_before = client.seen(|s| s.entity_changes.len());
            let put = Arc::new(std::sync::Mutex::new(None));
            let (session, answer) = (EngineHold::downgrade(listener.holder()), put.clone());
            listener
                .declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey {
                        keyexpr: Some(LIVE),
                    },
                    DeclWatchSink::Shared(Arc::new(move |event: DeclWatchEvent<'_>| {
                        if let (DeclWatchEvent::Declared { .. }, Some(session)) =
                            (event, session.upgrade())
                        {
                            let sent = session.publish_on_wire_all(
                                LIVE,
                                &WireKey::literal(),
                                b"live",
                                &PublishOptions::put()
                                    .with_locality(Locality::Remote)
                                    .with_congestion_control(CongestionControl::Block),
                            );
                            *answer.lock().unwrap() = Some(sent);
                        }
                    })),
                )
                .expect("a watch of the subscribers");
            let at = sim
                .dialled_from(CLIENT_HOST, LISTENER_AT)
                .expect("the client dialled");
            if room_late {
                sim.withhold_room(at);
            }
            let ask = InterestAsk {
                kinds: InterestKinds::TOKENS,
                current: true,
                future: true,
                aggregate: false,
            };
            client.send(Command::AskThenSubscribe(ASKED, ask, "alive/**", 9, LIVE));
            sim.turns_until(&format!("{case}: the put's end"), || {
                put.lock().unwrap().is_some()
            });
            assert_eq!(listener.faces_up(), 1, "{case}: the link stands");
            sim.give_room(at);
            sim.turns_until(&format!("{case}: the answer's end"), || {
                client.seen(|s| s.interest_finals.contains(&ASKED))
            });
            if room_late {
                let later = listener.publish_on_wire_all(
                    LIVE,
                    &WireKey::literal(),
                    b"later",
                    &PublishOptions::put().with_locality(Locality::Remote),
                );
                later.expect("a put the link carries");
            }
            sim.turns_until(&format!("{case}: a put"), || {
                client.seen(|s| !s.samples.is_empty())
            });
            let puts_before = client.seen(|s| {
                let mut told = s.entity_changes[told_before..].iter();
                told.find(|(kind, _)| *kind == "token").map(|told| told.1)
            });
            assert_eq!(puts_before, Some(0), "{case}: the puts before the token");
        });
    }
}

/// What the checker searches of a listener's read that comes to its client's Interest while a send
/// of another thread holds the place of the client's face (`wz_host_sync::model`).
#[cfg(all(
    feature = "interest-answer",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "model",
    debug_assertions,
    wz_place_waits
))]
mod searches {
    use super::super::sim::{every_schedule, IpEngine};
    use super::*;
    use crate::EngineHold;
    use wz_host_sync::{model::scope, Parker};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::driver_loop::RecordKind;

    /// More than a tick of the KeepAlives of a listener whose lease is 3 s, within its peer's lease.
    #[cfg(wz_send_lock)]
    const TICK_MS: u64 = 1_100;

    /// More reads than the listener needs to answer the Interest.
    const READS: usize = 256;

    /// A listener that answers its peers' Interests, read by the test, and the client that dialled
    /// it, once the listener holds the client's face and the world rests.
    fn a_listener_and_its_client(sim: &Sim) -> (EngineHold<IpEngine>, StandIn) {
        a_listener_and(sim, WhatAmI::Client, 10_000, 60_000)
    }

    /// [`a_listener_and_its_client`] whose dialler is of the role `role`, whose read sleeps
    /// for at most `idle_wait_ms` and whose lease is `lease_ms`.
    fn a_listener_and(
        sim: &Sim,
        role: WhatAmI,
        idle_wait_ms: u32,
        lease_ms: u64,
    ) -> (EngineHold<IpEngine>, StandIn) {
        let listener = a_listener(sim, idle_wait_ms, lease_ms);
        let client = {
            let turned = sim.beside(&listener);
            let client = sim.tcp_stand_in_dialling(CLIENT_HOST, LISTENER_AT, 0xc1, role);
            sim.turns_until("the listener to hold the client's face", || {
                listener.faces_up() == 1
            });
            sim.turns_to_rest();
            drop(turned);
            client
        };
        (listener, client)
    }

    /// The listener of [`a_listener_and`], which no peer dialled yet.
    fn a_listener(sim: &Sim, idle_wait_ms: u32, lease_ms: u64) -> EngineHold<IpEngine> {
        sim.open_ip_keyed(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                    idle_wait_ms,
                    lease_ms,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{LISTENER_AT}")]),
            answering(),
            crate::OpenKeyIds::none(),
        )
        .expect("the listener opens")
    }

    /// A put of another thread beside the turns that bring a peer's link up on a session that holds a
    /// token, in every order they meet in, reaches the peer behind the token wherever it reaches it:
    /// the face is shown to that thread as the look lets go of the session, and the token is told by
    /// a take made later. The put sleeps until the listener wrote its first message. The CONTROL is
    /// that among the schedules the put reached the peer and that it missed it. Turned red by a link
    /// shown with its sends let go before its token was told, and by a put refused where it finds
    /// them held.
    #[cfg(wz_tokens_first)]
    #[test]
    fn a_put_that_meets_a_new_link_stands_behind_the_token_the_session_holds() {
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::qos::CongestionControl;

        const TOKEN: &str = "alive/pub";
        let met: Arc<[AtomicUsize; 2]> = Arc::default();
        let counted = met.clone();
        every_schedule(move |sim| {
            let listener = a_listener(sim, 10_000, 60_000);
            hold_token(&listener, TOKEN);
            sim.record_writes_from(SESSION_HOST);
            let spoke = Arc::new(Parker::new());
            sim.beside_stream_writes({
                let spoke = spoke.clone();
                move || {
                    if !super::super::sim::recorded_beside().is_empty() {
                        spoke.unpark();
                    }
                }
            });
            let engine: &IpEngine = &listener;
            let _turned = sim.beside(&listener);
            let _peer = scope(|threads| {
                let putting = threads.spawn(move || {
                    spoke.park();
                    engine.publish_on_wire_all(
                        "pub/live",
                        &WireKey::literal(),
                        b"beside",
                        &PublishOptions::put()
                            .with_locality(Locality::Remote)
                            .with_congestion_control(CongestionControl::Block),
                    )
                });
                let peer = sim.tcp_stand_in_dialling_with(
                    CLIENT_HOST,
                    LISTENER_AT,
                    0xc1,
                    WhatAmI::Peer,
                    CatchAll::Held,
                );
                sim.turns_until("the listener to hold the peer's face", || {
                    listener.faces_up() == 1
                });
                putting.join().expect("no link refuses the put");
                peer
            });
            sim.turns_to_rest();
            let written = sim.recorded_writes();
            let at = |bytes: &[u8]| {
                let mut windows = written[0].windows(bytes.len());
                windows.position(|window| window == bytes)
            };
            let token = at(TOKEN.as_bytes()).expect("the peer is told the token");
            let put = at(b"beside");
            counted[usize::from(put.is_some())].fetch_add(1, Ordering::SeqCst);
            assert!(
                put.is_none_or(|put| token < put),
                "the put at byte {put:?} overtook the token at {token}"
            );
        });
        for (met, which) in met.iter().zip(["missed", "reached"]) {
            assert!(
                met.load(Ordering::SeqCst) > 0,
                "CONTROL: a schedule's put {which} the peer"
            );
        }
    }

    /// Read `engine` until `done`, fewer than [`READS`] of the reads awake: one whose wait spent its
    /// bound of the world's clock sleeps on the checker's too, so the other threads have that time.
    fn reads_until(sim: &Sim, engine: &IpEngine, what: &str, done: impl Fn() -> bool) {
        let mut awake = 0;
        while !done() {
            let from_us = sim.clock().now_us();
            let _ = wz_capi_port::SessionDrive::read(engine, false);
            if sim.clock().now_us() == from_us {
                awake += 1;
                assert!(awake < READS, "{what}");
            } else {
                wz_host_sync::sleep_us(1);
            }
        }
    }

    /// The read takes the Interest, waits on nothing for the place, and is woken to answer by the
    /// let go of the thread that holds it, whenever that comes: before the read looks at the face,
    /// between its step and its wait's look, or while it sleeps in the wait. The world's clock
    /// stands from the ask to the client's `DeclareFinal`: a let go that woke no read would leave
    /// the wait to spend the listener's bound of 10 s before the read steps the face again.
    /// CONTROL: a schedule in which the read came to rest with the Interest taken and unanswered,
    /// and one in which the place was let go of before it. Turned red by a let go that wakes no
    /// read (`FaceSite::tell_reader_if_held` not asked by `Session::waits_holder`, or its tell not
    /// carried out by the holder), by a wake lost where it comes before the wait looks, or, as a
    /// deadlock, by a read that waits for the place.
    #[test]
    fn a_place_let_go_of_wakes_the_read_that_owes_its_client_an_answer() {
        let (slept, met_free) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (seen_slept, seen_free) = (slept.clone(), met_free.clone());
        every_schedule(move |sim| {
            let (listener, client) = a_listener_and_its_client(sim);
            let answered = || client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST));
            sim.spend_idle_waits();
            let (held, let_go, gone) = (Parker::new(), Parker::new(), Arc::new(Parker::new()));
            let rested = Arc::new(AtomicUsize::new(0));
            let engine: &IpEngine = &listener;
            scope(|threads| {
                let holding = threads.spawn(|| {
                    engine
                        .holding_the_send_place_of(0, || {
                            held.unpark();
                            let_go.park();
                        })
                        .expect("the client's face holds its link at the first place");
                    gone.unpark();
                });
                held.park();
                the_client_asks(
                    sim,
                    &client,
                    FILTER_KEY,
                    FILTER_INTEREST,
                    InterestKinds::SUBSCRIBERS,
                );
                let asked_us = sim.clock().now_us();
                // The holder lets go at any point of the reads from here, and by the read's first
                // wait at rest with the Interest taken, which waits for it.
                let counted = listener.clone();
                let taken = move || {
                    counted.takes.record_entries[RecordKind::Interest as usize]
                        .load(Ordering::SeqCst)
                };
                let before = taken();
                let (came, resting) = (gone.clone(), rested.clone());
                sim.beside_idle_wait(
                    move || taken() > before,
                    move || {
                        resting.fetch_add(1, Ordering::SeqCst);
                        came.park();
                    },
                );
                let_go.unpark();
                let mut reads = 0;
                while !answered() {
                    assert!(reads < READS, "the answer heard by the client");
                    let _ = wz_capi_port::SessionDrive::read(engine, false);
                    reads += 1;
                }
                assert_eq!(
                    sim.clock().now_us(),
                    asked_us,
                    "the read answered with no wait's bound spent"
                );
                holding.join();
            });
            let met = if rested.load(Ordering::SeqCst) > 0 {
                &seen_slept
            } else {
                &seen_free
            };
            met.fetch_add(1, Ordering::SeqCst);
        });
        assert!(
            slept.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the read slept behind the held place"
        );
        assert!(
            met_free.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the place was let go of before the read slept"
        );
    }

    /// A declaration the program makes while another send holds the place of a peer's face is left
    /// owed to the face, whose link has room: the read waits for the holder and not for that room,
    /// sleeps meanwhile, and is woken by the let go with none of its wait's bound spent; the
    /// declaration reaches the peer. CONTROL: a schedule in which the read came to rest with the
    /// declaration owed. Turned red by a debt told as a wait for room alone (`Session::waits_holder` answering
    /// false): each wait then ends at once on the link's room, and the read turns `READS` times
    /// without the holder running. Not where the faces share the session's send lock, which such a
    /// declaration waits for, owed to no face.
    #[cfg(not(wz_send_lock))]
    #[test]
    fn a_read_that_owes_a_declaration_sleeps_behind_the_send_that_holds_its_face() {
        a_declaration_owed_behind(|engine, held, let_go| {
            engine
                .holding_the_send_place_of(0, || {
                    held.unpark();
                    let_go.park();
                })
                .expect("the peer's face holds its link at the first place");
        });
    }

    /// The same of a hold the program keeps from one of its calls to the next
    /// (`SessionDrive::hold_transmit`), whose let go is a call of its own: the declaration another
    /// thread makes in between reaches the peer. Turned red by a let go that gives the place back
    /// without paying what it was owed (`TransmitKept::let_go`).
    #[cfg(wz_transmit_hold)]
    #[test]
    fn a_declaration_made_while_the_program_keeps_its_links_held_reaches_the_peer() {
        a_declaration_owed_behind(|engine, held, let_go| {
            let hold = |take| wz_capi_port::SessionDrive::hold_transmit(engine, take, 0);
            assert_eq!(hold(true), Ok(()), "no send holds a link before it");
            held.unpark();
            let_go.park();
            assert_eq!(hold(false), Ok(()));
        });
    }

    /// The search of a declaration made while `hold` keeps the place of the peer's face, which it
    /// says by its first parker and lets go of once its second is told.
    #[cfg(not(wz_send_lock))]
    fn a_declaration_owed_behind(
        hold: impl Fn(&IpEngine, &Parker, &Parker) + Send + Sync + 'static,
    ) {
        use std::sync::atomic::AtomicU64;

        let slept = Arc::new(AtomicUsize::new(0));
        let seen_slept = slept.clone();
        every_schedule(move |sim| {
            // A sleep past the peer's lease would take the link the declaration is owed on.
            let (listener, peer) = a_listener_and(sim, WhatAmI::Peer, 100, 60_000);
            sim.spend_idle_waits();
            let before = peer.seen(|s| s.subscribers.len());
            let (held, let_go) = (Parker::new(), Parker::new());
            let (gone, over) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
            let rested = Arc::new(AtomicUsize::new(0));
            let rested_us = Arc::new(AtomicU64::new(0));
            let engine: &IpEngine = &listener;
            scope(|threads| {
                let holding = threads.spawn(|| {
                    hold(engine, &held, &let_go);
                    over.unpark();
                });
                held.park();
                let declaring = threads.spawn(|| {
                    engine
                        .declare_entity_on_wire(
                            "demo/owed",
                            WireKey::literal(),
                            None,
                            wz_capi_port::ListenerAsk::subscriber(
                                Locality::Remote,
                                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                            ),
                        )
                        .expect("the session declares the subscriber");
                    gone.unpark();
                });
                while !engine.told_owes(0) {
                    wz_host_sync::yield_now();
                }
                // The read's first wait at rest once it was told of the holder lets both sends end:
                // the holder's, which wakes the read once the place is free again, and the
                // declaration's own, which may take the place before that wake.
                let owing = listener.clone();
                let (came, woke, resting) = (gone.clone(), over.clone(), rested.clone());
                let (clock, rests_at) = (sim.clock(), rested_us.clone());
                sim.beside_idle_wait(
                    move || owing.face_waits_for_place(0),
                    move || {
                        rests_at.store(clock.now_us(), Ordering::SeqCst);
                        resting.fetch_add(1, Ordering::SeqCst);
                        came.park();
                        woke.park();
                    },
                );
                let_go.unpark();
                reads_until(sim, engine, "a read that owes sleeps", || {
                    !engine.told_owes(0)
                });
                if rested.load(Ordering::SeqCst) > 0 {
                    assert_eq!(
                        sim.clock().now_us(),
                        rested_us.load(Ordering::SeqCst),
                        "the read that slept behind the hold spent no bound"
                    );
                }
                holding.join();
                declaring.join();
            });
            assert_eq!(listener.faces_up(), 1, "CONTROL: the peer's link stands");
            let _turned = sim.beside(&listener);
            sim.turns_until("the peer to hear the declaration", || {
                peer.seen(|s| s.subscribers.len()) > before
            });
            seen_slept.fetch_add(rested.load(Ordering::SeqCst), Ordering::SeqCst);
        });
        assert!(
            slept.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the read slept behind the held place"
        );
    }

    /// The Final of a query a read hands out while another send holds the place of the asking
    /// client's face is left owed to the face, whose link has room: the read's send of it finds
    /// the place held (`Session::send_owed_at`), the read sleeps, and the let go wakes it with none
    /// of its wait's bound spent; the Final reaches the client once. CONTROL: a schedule in which
    /// the read came to rest with the Final owed, having tried to send it. Turned red by an answer
    /// told as a wait for room alone (`Session::waits_holder` answering false): each wait then ends
    /// at once on the link's room, and the read turns `READS` times without the holder running.
    #[cfg(wz_owes_answers)]
    #[test]
    fn a_read_that_owes_an_answer_sleeps_behind_the_send_that_holds_its_face() {
        const ASKED: wz_session_core::wire_id::RequestId = 9;
        let slept = Arc::new(AtomicUsize::new(0));
        let seen_slept = slept.clone();
        every_schedule(move |sim| {
            let (listener, client) = a_listener_and_its_client(sim);
            {
                let _turned = sim.beside(&listener);
                super::super::queryable::declare(&listener, "demo/asked", |_, _, _| {});
                sim.turns_to_rest();
            }
            sim.spend_idle_waits();
            let finals = || client.seen(|s| s.answer_ids.iter().filter(|id| **id == ASKED).count());
            let (held, let_go, gone) = (Parker::new(), Parker::new(), Arc::new(Parker::new()));
            let rested = Arc::new(AtomicUsize::new(0));
            let engine: &IpEngine = &listener;
            scope(|threads| {
                let holding = threads.spawn(|| {
                    engine
                        .holding_the_send_place_of(0, || {
                            held.unpark();
                            let_go.park();
                        })
                        .expect("the client's face holds its link at the first place");
                    gone.unpark();
                });
                held.park();
                client.send(Command::Query(ASKED, "demo/asked"));
                let asked_us = sim.clock().now_us();
                let tried = engine.takes.owed_place_waits.load(Ordering::SeqCst);
                let owing = listener.clone();
                let (came, resting) = (gone.clone(), rested.clone());
                sim.beside_idle_wait(
                    move || {
                        owing.takes.owed_place_waits.load(Ordering::SeqCst) > tried
                            && owing.face_waits_for_place(0)
                    },
                    move || {
                        resting.fetch_add(1, Ordering::SeqCst);
                        came.park();
                    },
                );
                let_go.unpark();
                let mut reads = 0;
                while finals() == 0 {
                    assert!(reads < READS, "the Final heard by the client");
                    let _ = wz_capi_port::SessionDrive::read(engine, false);
                    reads += 1;
                }
                assert_eq!(
                    sim.clock().now_us(),
                    asked_us,
                    "the read sent the Final with no wait's bound spent"
                );
                holding.join();
            });
            assert_eq!(finals(), 1, "the Final leaves once");
            seen_slept.fetch_add(rested.load(Ordering::SeqCst), Ordering::SeqCst);
        });
        assert!(
            slept.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the read slept behind the held place"
        );
    }

    /// Another thread declares a subscriber on each of `keys`, one after the other, beside `reads`,
    /// reads of the listener on the search's own thread, and joins it: the peer hears each
    /// declaration, whatever of the link the read held as it came to write it.
    fn a_declaration_beside(
        sim: &Sim,
        listener: &EngineHold<IpEngine>,
        peer: &StandIn,
        keys: &[&str],
        reads: impl FnOnce(&IpEngine),
    ) {
        let engine: &IpEngine = listener;
        let before = peer.seen(|s| s.subscribers.len());
        scope(|threads| {
            let declaring = threads.spawn(|| {
                for key in keys {
                    engine
                        .declare_entity_on_wire(
                            key,
                            WireKey::literal(),
                            None,
                            wz_capi_port::ListenerAsk::subscriber(
                                Locality::Remote,
                                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                            ),
                        )
                        .expect("the session declares the subscriber");
                }
            });
            reads(engine);
            declaring.join();
        });
        assert_eq!(listener.faces_up(), 1, "CONTROL: the peer's link stands");
        let _turned = sim.beside(listener);
        sim.turns_until("the peer to hear each declaration", || {
            peer.seen(|s| s.subscribers.len()) >= before + keys.len()
        });
    }

    /// The program declares two subscribers while the read answers the peer's Interest: the peer
    /// hears all three. Turned red, where the faces share the session's send lock, by a read that
    /// takes the face's place without that lock: a declaration, which holds the lock, finds the
    /// place held, and is written to the peer by nobody. The first declaration may leave the answer
    /// owed, so the second comes as the read asks what it waits for (`Session::waits_holder`,
    /// turned red by a try of the place there); the answer itself is `DirectSink::answer_under_place`'s.
    #[test]
    fn a_declaration_made_while_the_read_answers_an_interest_reaches_the_peer() {
        every_schedule(|sim| {
            let (listener, peer) = a_listener_and(sim, WhatAmI::Peer, 100, 60_000);
            sim.spend_idle_waits();
            the_client_asks(
                sim,
                &peer,
                FILTER_KEY,
                FILTER_INTEREST,
                InterestKinds::SUBSCRIBERS,
            );
            a_declaration_beside(
                sim,
                &listener,
                &peer,
                &["demo/first", "demo/second"],
                |engine| {
                    reads_until(sim, engine, "the answer heard by the peer", || {
                        peer.seen(|s| s.interest_finals.contains(&FILTER_INTEREST))
                    });
                },
            );
        });
    }

    /// The program declares a subscriber while the read sends the KeepAlive the link is due: the
    /// peer hears the declaration. Turned red by a read's step that takes the face's place without
    /// the session's send lock (`DirectSink::sends`), so of the form whose faces share that lock.
    #[cfg(wz_send_lock)]
    #[test]
    fn a_declaration_made_while_the_read_sends_a_keep_alive_reaches_the_peer() {
        let at_once = Arc::new(AtomicUsize::new(0));
        let seen_at_once = at_once.clone();
        every_schedule(move |sim| {
            let (listener, peer) = a_listener_and(sim, WhatAmI::Peer, 100, 3_000);
            sim.spend_idle_waits();
            {
                // The tick the handshake spoke in ends, so the next ends silent and is sent for.
                let _turned = sim.beside(&listener);
                sim.advance_ms(TICK_MS);
                sim.turns_to_rest();
            }
            sim.advance_ms(TICK_MS);
            let due_us = sim.clock().now_us();
            a_declaration_beside(sim, &listener, &peer, &["demo/beside"], |engine| {
                let sent = || engine.takes.keep_alives.load(Ordering::SeqCst);
                let before = sent();
                reads_until(sim, engine, "the KeepAlive sent by the read", || {
                    sent() > before
                });
                if sim.clock().now_us() == due_us {
                    seen_at_once.fetch_add(1, Ordering::SeqCst);
                }
            });
        });
        assert!(
            at_once.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the read finds the KeepAlive due and sends it"
        );
    }

    /// A link's Interest is answered under the hold the program's sends on that link are written
    /// under, whichever locks the form gives the face: the messages of both go into one conduit,
    /// which has no lock of its own. Another thread puts while the read comes to the Interest and
    /// answers it. CONTROL: the client hears the answer and the put in every schedule, and the
    /// search met an answer heard before the put returned and one heard after. Turned red by an
    /// answer written under the session's lock alone, whose puts are written once it is let go of
    /// (`LinkWriter::of` giving leave where another send holds the place): the lockset check of a
    /// debug build fails the second thread's take.
    #[test]
    fn a_links_interest_is_answered_under_the_hold_its_links_puts_are_written_under() {
        let (before, after) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (seen_before, seen_after) = (before.clone(), after.clone());
        every_schedule(move |sim| {
            let (listener, client) = a_listener_and_its_client(sim);
            let engine: &IpEngine = &listener;
            let answered = || client.seen(|s| s.interest_finals.contains(&FILTER_INTEREST));
            sim.spend_idle_waits();
            the_client_asks(
                sim,
                &client,
                FILTER_KEY,
                FILTER_INTEREST,
                InterestKinds::SUBSCRIBERS,
            );
            let gone = Arc::new(Parker::new());
            let returned = AtomicUsize::new(0);
            scope(|threads| {
                let putting = threads.spawn(|| {
                    super::super::listen::put(engine, "demo/beside", b"x");
                    returned.fetch_add(1, Ordering::SeqCst);
                    gone.unpark();
                });
                // A read at rest behind the put's hold waits for the put, which lets it go.
                let counted = listener.clone();
                let taken = move || {
                    counted.takes.record_entries[RecordKind::Interest as usize]
                        .load(Ordering::SeqCst)
                };
                let (asked, came) = (taken(), gone.clone());
                sim.beside_idle_wait(move || taken() > asked, move || came.park());
                let mut reads = 0;
                while !answered() {
                    assert!(reads < READS, "the answer heard by the client");
                    let _ = wz_capi_port::SessionDrive::read(engine, false);
                    reads += 1;
                }
                let met = if returned.load(Ordering::SeqCst) == 0 {
                    &seen_before
                } else {
                    &seen_after
                };
                met.fetch_add(1, Ordering::SeqCst);
                putting.join();
            });
            sim.turns_until("the client to hear the put", || {
                client.seen(|s| s.pushes) == 1
            });
        });
        assert!(
            before.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the Interest was answered before the put returned"
        );
        assert!(
            after.load(Ordering::SeqCst) > 0,
            "CONTROL: a schedule in which the put returned before the Interest was answered"
        );
    }
}

/// A peer that asks for what the session declared and then says nothing is told all of it, and the
/// Final of its Interest, by a program that only spins its session, in no more spins and no more
/// sleep however many are owed a turn: with no pace all of it is one, and a session that paces its
/// transfer sleeps from turn to turn, those it tells the declarations in and those it answers in,
/// and spins no more than each takes. Asked of the paced one once the first is told, and of one that
/// told it whole. The CONTROL is what the peer was told before the question. Turned red by a step
/// that writes one declaration and then waits for input, which such a peer never sends, or by an
/// answer that waits for its turn as for its link's room, which a link with room ends at once.
#[cfg(all(
    feature = "interest-answer",
    feature = "queryable",
    feature = "liveliness"
))]
#[test]
fn a_silent_peer_is_answered_in_as_many_spins_however_much_it_is_owed() {
    use wz_session_core::policy::{
        DeclarationSyncFinalInBurst, DeclarationSyncPacing, InterestAnswer,
    };

    const ASKED: u64 = 7;
    let most = caps::MAX_LOCAL_TOKENS.min(200);
    let kind = AskedKind::Token;
    each_seed(|seed| {
        let mut late = Vec::new();
        for owed in [most.min(40), most] {
            for (pacing, final_in_burst) in [
                (DeclarationSyncPacing::Off, DeclarationSyncFinalInBurst::Off),
                (DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off),
                (DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::On),
            ] {
                if pacing == DeclarationSyncPacing::On
                    && !wz_session_core::replay_pacing::ReplayPacing::REACHABLE
                {
                    continue;
                }
                for future in [false, true] {
                    let case = format!(
                        "{owed} owed, pacing {pacing:?}, final in burst {final_in_burst:?}, \
                         future {future}"
                    );
                    let sim = Sim::new(seed);
                    let (mut policy, limits) =
                        super::declaration_pace::snapshots(pacing, final_in_burst);
                    policy
                        .select_interest_answer(InterestAnswer::On)
                        .expect("a build carrying interest-answer admits it on");
                    let listener = sim
                        .open_ip_keyed(
                            SESSION_HOST,
                            client_config()
                                .with(|config| CoopConfig {
                                    whatami: WhatAmI::Peer,
                                    initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                                    ..config
                                })
                                .asking(|asks| crate::OpenAsks {
                                    zid: config_zid(0xa1),
                                    ..asks
                                })
                                .listen(vec![format!("tcp/{LISTENER_AT}")])
                                .under(limits),
                            policy,
                            crate::OpenKeyIds::none(),
                        )
                        .expect("the session opens");
                    for n in 0..owed {
                        let _ = kind.declare(&listener, &format!("live/{n}"));
                    }
                    let peer =
                        sim.tcp_stand_in_dialling(PEER_HOST, LISTENER_AT, 0xc5, WhatAmI::Peer);
                    let ask = InterestAsk {
                        future,
                        ..kind.ask()
                    };
                    // Spun alone from the link's coming up, as the program does all along.
                    while kind.told(&peer).is_empty() {
                        assert!(wz_capi_port::SessionDrive::spin_once(&*listener), "{case}");
                        sim.turn();
                    }
                    let paced = pacing == DeclarationSyncPacing::On;
                    assert_eq!(
                        kind.told(&peer).len(),
                        if paced { 1 } else { owed },
                        "CONTROL: {case}: one a turn, or all at once"
                    );
                    peer.send(Command::Ask(ASKED, ask, "live/*"));
                    let answered = || peer.seen(|s| s.interest_finals.contains(&ASKED));
                    // The declarations and the answers, one a turn, and an end that takes a turn.
                    let turns = if paced { 2 * owed + 1 } else { 1 };
                    let _ = sim.take_waits();
                    let mut spins = 0;
                    let mut slept_us = 0;
                    while !answered() && spins < 8 * turns + 20 {
                        assert!(wz_capi_port::SessionDrive::spin_once(&*listener), "{case}");
                        sim.turn();
                        let waited_us: u64 = sim.take_waits().into_iter().sum();
                        // The question ends the first spin's wait; nothing ends a later one's.
                        if spins > 0 {
                            slept_us += waited_us;
                            sim.advance_ms(waited_us / 1_000);
                        }
                        spins += 1;
                    }
                    let ids: std::collections::BTreeSet<u64> = kind
                        .told(&peer)
                        .iter()
                        .filter(|(asked, _)| *asked != Some(ASKED))
                        .map(|(_, id)| *id)
                        .collect();
                    assert_eq!(
                        ids.len(),
                        owed,
                        "{case}: each is declared apart from the answer that names it"
                    );
                    if !answered()
                        || spins > 3 * turns
                        || slept_us
                            > (turns as u64 + 1) * 1_000 * super::declaration_pace::INTERVAL_MS
                    {
                        late.push(format!("{case}: {spins} spins, slept {slept_us} us"));
                    }
                }
            }
        }
        assert!(late.is_empty(), "late answers:\n{}", late.join("\n"));
    });
}
