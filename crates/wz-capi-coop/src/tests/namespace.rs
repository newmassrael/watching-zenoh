// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's routing namespace (`CoopConfig::namespace`): what the session originates on its
//! links goes out under the namespace, what a peer sends outside it is dropped, and the keys the
//! program names and reads stay bare, as upstream's `Namespace` and `ENamespace` decorate a
//! session's face (`zenoh/src/net/routing/namespace.rs` @
//! `pub(crate) struct ENamespace {`). The world's stand-in holds no namespace,
//! so what it records is the wire.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list, and what a
//! test finds absent it finds once the session rests (`Sim::rest`).

use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;
use wz_session_core::locality::Locality;
#[cfg(feature = "push")]
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, Sim, SimEngine};
use super::{CatchAll, Command};
use crate::{CoopConfig, EngineHold};

/// The world's config of a session under the namespace `myns`.
fn namespaced(sim: &Sim) -> crate::tests::Stated {
    sim.config().with(|config| CoopConfig {
        namespace: Some(OwnedNonWildKeyExpr::new("myns").expect("a namespace")),
        ..config
    })
}

/// Declare a subscriber on `keyexpr` that records the key of each sample it is handed.
fn subscribe(engine: &EngineHold<SimEngine>, keyexpr: &str) -> Arc<Mutex<Vec<String>>> {
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.keyexpr.to_owned());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// Put `payload` on `keyexpr` for the session's peers.
#[cfg(feature = "push")]
fn put(engine: &EngineHold<SimEngine>, keyexpr: &str, payload: &[u8]) {
    engine
        .publish_on_wire_all(
            keyexpr,
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
}

/// The keys of the samples the stand-in's catch-all subscriber heard.
fn heard_by(router: &super::sim::StandIn) -> Vec<String> {
    router.seen(|s| s.samples.iter().map(|(key, _)| key.clone()).collect())
}

/// A session under a namespace declares its subscriber and puts under it, and hands its
/// subscriber the samples under it with the namespace taken off; a sample outside the namespace,
/// which the subscriber's bare key would match, is dropped. Turned red by a link whose actions
/// carry no namespace (`LinkMaking::tell_made`), by a declaration or a put sent undecorated
/// (`SessionLinkActions::dispatch_written`, `LinkLeg::owned_push`), or by an ingress that
/// keeps what lies outside.
#[test]
#[cfg(feature = "push")]
fn a_namespaced_session_declares_and_puts_under_its_namespace_and_reads_its_keys_bare() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open(namespaced(&sim));
        let heard = subscribe(&engine, "demo/**");
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.subscriber_keys.clone()),
            ["myns/demo/**"],
            "the declaration names its key under the namespace"
        );

        router.send(Command::Push("demo/out", b"outside"));
        router.send(Command::Push("myns/demo/in", b"inside"));
        sim.reads_until(&engine, "the sample under the namespace", || {
            !heard.lock().unwrap().is_empty()
        });
        sim.rest(&engine);
        assert_eq!(
            *heard.lock().unwrap(),
            ["demo/in"],
            "the key bare, and the sample outside the namespace dropped"
        );

        put(&engine, "demo/b", b"put");
        sim.rest(&engine);
        assert_eq!(
            heard_by(&router),
            ["myns/demo/b"],
            "the put under the namespace"
        );
    });
}

/// A listener of the namespace `at_listener` and a client of `at_client` that dialled it, each
/// stating a batch of `batch_size`.
#[cfg(all(feature = "push", feature = "listen", feature = "connectivity"))]
fn two_within(
    sim: &Sim,
    at_listener: &str,
    at_client: &str,
    batch_size: u16,
) -> (super::sim::HandedSession, super::sim::HandedSession) {
    use super::transport_mode::{dialler, listener};
    let within = |name: &str| {
        super::client_config().with(|config| CoopConfig {
            namespace: Some(OwnedNonWildKeyExpr::new(name).expect("a namespace")),
            batch_size,
            ..config
        })
    };
    let (listener, endpoint) = listener(sim, within(at_listener));
    let client = dialler(sim, &listener, &endpoint, within(at_client));
    (listener, client)
}

/// The keys a listener of the namespace `at_listener` and a client of `at_client` that dials it
/// each hear of the other in the world of `seed`, once each subscribed to `demo/**`, each put one
/// sample under it, and the world rested.
#[cfg(all(feature = "push", feature = "listen", feature = "connectivity"))]
fn heard_across(seed: u64, at_listener: &str, at_client: &str) -> (Vec<String>, Vec<String>) {
    use super::transport_mode::{hear, Heard};
    let sim = Sim::new(seed);
    let batch = super::client_config().batch_size;
    let (listener, client) = two_within(&sim, at_listener, at_client, batch);
    let by_listener = hear(&listener, "demo/**");
    let by_client = hear(&client, "demo/**");
    sim.turns_to_rest();
    for (from, key) in [(&client, "demo/of_client"), (&listener, "demo/of_listener")] {
        from.publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"x",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    }
    sim.turns_to_rest();
    assert_eq!(
        (listener.faces_up(), client.faces_up()),
        (1, 1),
        "the link between the two stays up"
    );
    let keys = |heard: &Heard| {
        heard
            .lock()
            .unwrap()
            .iter()
            .map(|(key, _)| key.clone())
            .collect()
    };
    (keys(&by_listener), keys(&by_client))
}

/// Two linked sessions of different namespaces hear nothing of each other's puts, though each
/// names the same bare keys, whichever dialled. One namespace being the front of the other's text
/// makes them no less apart. The CONTROL is the same two sessions under one namespace, each of
/// which hears the other's put with the namespace taken off. Turned red by an ingress that takes
/// off a namespace without telling whether it is the session's own, or that tells it by its text
/// and not by its chunks.
#[test]
#[cfg(all(feature = "push", feature = "listen", feature = "connectivity"))]
fn two_sessions_of_different_namespaces_hear_nothing_of_each_other() {
    let none: (Vec<String>, Vec<String>) = Default::default();
    each_seed(|seed| {
        assert_eq!(heard_across(seed, "one", "two"), none);
        assert_eq!(heard_across(seed, "one", "one_more"), none);
        assert_eq!(heard_across(seed, "one_more", "one"), none);
        assert_eq!(
            heard_across(seed, "one", "one"),
            (
                vec!["demo/of_client".to_owned()],
                vec!["demo/of_listener".to_owned()]
            ),
            "CONTROL: one namespace"
        );
    });
}

/// A put longer than the link's batch, which crosses in fragments, reaches the subscriber of its
/// namespace whole and with the namespace taken off, as one in a single frame does. CONTROL: the
/// client's stream carried fragments. Turned red by a rejoined message whose records are handed
/// without the session's namespace asked of them (`drive`'s fragment arms).
#[test]
#[cfg(all(feature = "push", feature = "listen", feature = "connectivity"))]
fn a_put_cut_into_fragments_is_read_bare_under_its_namespace() {
    use std::net::{IpAddr, Ipv4Addr};
    use wz_session_core::wire_const::T_MID_FRAGMENT;

    const BATCH: u16 = 64;
    let payload: Vec<u8> = (0..200u8).collect();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)));
        let (listener, client) = two_within(&sim, "myns", "myns", BATCH);
        let heard = super::transport_mode::hear(&listener, "demo/**");
        client
            .publish_on_wire_all(
                "demo/frag",
                &WireKey::literal(),
                &payload,
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        sim.turns_to_rest();
        assert_eq!(
            *heard.lock().unwrap(),
            [("demo/frag".to_owned(), payload.clone())]
        );

        let written = sim.recorded_writes();
        let [stream] = written.as_slice() else {
            panic!("the client dials one stream, recorded {}", written.len());
        };
        let mut rest = stream.as_slice();
        let mut fragments = 0;
        while let Some((head, tail)) = rest.split_first_chunk::<2>() {
            let (batch, tail) = tail
                .split_at_checked(usize::from(u16::from_le_bytes(*head)))
                .expect("a batch is whole");
            fragments += usize::from(batch[0] & 0x1f == T_MID_FRAGMENT);
            rest = tail;
        }
        assert!(fragments > 1, "CONTROL: {fragments} fragments");
    });
}

/// A peer's subscriber matches what a session of the same namespace asks of its bare key, and not
/// what one of another namespace asks. CONTROL: nothing matches before the subscriber is declared.
/// Turned red by a declaration kept in the session's tables under the key the wire names, or by
/// one of another namespace kept at all.
#[test]
#[cfg(all(
    feature = "push",
    feature = "listen",
    feature = "connectivity",
    feature = "key-matching-listener"
))]
fn a_peers_subscriber_matches_under_the_same_namespace_alone() {
    use wz_capi_port::FilterPlane;

    each_seed(|seed| {
        for (at_listener, matches) in [("myns", true), ("other", false)] {
            let sim = Sim::new(seed);
            let batch = super::client_config().batch_size;
            let (listener, client) = two_within(&sim, at_listener, "myns", batch);
            let matched =
                || client.matching_status(FilterPlane::Subscribers, "demo/v", Locality::Remote);
            sim.turns_to_rest();
            assert_eq!(matched(), Some(false), "CONTROL: none is declared");
            let _heard = super::transport_mode::hear(&listener, "demo/v");
            sim.turns_to_rest();
            assert_eq!(matched(), Some(matches), "a subscriber of {at_listener}");
        }
    });
}

/// The namespace's keys are the two words the session's source gives once the open drew the keys
/// before them (its groups' member index, where its groups keep one), none drawn for the zid its
/// config states: its ingress hashes alike in every run of one seed. Turned red by keys drawn of
/// another source or at another place among the open's draws (`Session::assemble`).
#[test]
fn a_namespaces_keys_are_the_sessions_draws_after_its_member_keys() {
    use core::hash::BuildHasher as _;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let engine = sim.open(namespaced(&sim));
        let mut source = sim.entropy();
        #[cfg(all(feature = "group", feature = "grow-with-peers"))]
        let _member_keys =
            <crate::PeerGrowth as wz_session_core::table_growth::TableGrowth>::draw_index_keys(
                &mut source,
            )
            .expect("the seed gives");
        let expected =
            wz_session_core::table_hasher::TableHasher::draw(&mut source).expect("the seed gives");
        let namespace = engine
            .drawn_namespace()
            .expect("the config states a namespace");
        for id in [0u64, 8, 0x1234_5678] {
            assert_eq!(namespace.keys().hash_one(id), expected.hash_one(id));
        }
    });
}

/// The CONTROL of the namespace: a session with none declares, puts and reads its keys as it
/// names them in the same build. Turned red by a decoration applied where no namespace is
/// installed.
#[test]
#[cfg(feature = "push")]
fn a_session_with_no_namespace_sends_and_reads_its_keys_as_named() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open(sim.config());
        let heard = subscribe(&engine, "demo/**");
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.subscriber_keys.clone()), ["demo/**"]);

        router.send(Command::Push("demo/in", b"inside"));
        sim.reads_until(&engine, "the sample", || !heard.lock().unwrap().is_empty());
        assert_eq!(*heard.lock().unwrap(), ["demo/in"]);

        put(&engine, "demo/b", b"put");
        sim.rest(&engine);
        assert_eq!(heard_by(&router), ["demo/b"]);
    });
}

/// A get of a namespaced session asks under the namespace, and its reply, which the peer names
/// under it, reaches the get with the namespace taken off. Turned red by the owned request sent
/// undecorated (`SessionLinkActions::send_owned_get`): the stand-in's queryable, which answers
/// only under the namespace, would answer nothing.
#[cfg(feature = "query")]
#[test]
fn a_namespaced_get_asks_under_its_namespace_and_reads_its_reply_bare() {
    use wz_session_core::reply_sink::ReplyKind;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(namespaced(&sim));
        super::get::settle(
            &sim,
            &router,
            &engine,
            Command::Answer("myns/demo/g/**", b"r"),
        );
        let (issued, leg) = super::get::ask(&engine, "demo/g/a", &super::get::remote_get(), None);
        assert!(matches!(issued, Ok(1)), "one leg: the link's peer");
        sim.reads_until(&engine, "the leg to end", || leg.lock().unwrap().ended);
        assert_eq!(
            leg.lock().unwrap().replies,
            [(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())]
        );
        assert_eq!(router.seen(|s| s.request_keys.clone()), ["myns/demo/g/a"]);
    });
}

/// A namespaced session's queryable is asked a query the peer names under the namespace with the
/// namespace taken off, and its reply goes out under the namespace. Turned red by a reply sent
/// undecorated, or an ingress that hands the queryable the key as the wire names it.
#[cfg(feature = "queryable")]
#[test]
fn a_namespaced_queryable_reads_its_query_bare_and_replies_under_its_namespace() {
    use wz_capi_port::QueryableSink;
    use wz_session_core::query_sink::AnswerParts;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(namespaced(&sim));
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = asked.clone();
        let session = EngineHold::downgrade(&engine);
        engine
            .declare_entity_on_wire(
                "demo/q/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Remote,
                    false,
                    false,
                    QueryableSink::shared(move |query, row, _queryable| {
                        let key = query.keyexpr;
                        into.lock().unwrap().push(key.to_owned());
                        let engine = session.upgrade().expect("the session answering its query");
                        engine
                            .reply_query(
                                row,
                                key,
                                &(&AnswerParts::keyed(key, b"one")).into(),
                                wz_session_core::query_sink::ReplyFrom::default(),
                            )
                            .expect("a reply on the query's own key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.rest(&engine);
        router.send(Command::Query(7, "myns/demo/q/a"));
        sim.steps_until(&engine, 0, "the reply and the final", || {
            router.seen(|s| s.answers.len()) >= 2
        });
        assert_eq!(*asked.lock().unwrap(), ["demo/q/a"], "the query's key bare");
        assert_eq!(
            router.seen(|s| s.response_keys.clone()),
            ["myns/demo/q/a"],
            "the reply under the namespace"
        );
    });
}

/// A namespaced session's liveliness token is announced under the namespace. Turned red by a
/// token declaration sent undecorated.
#[cfg(feature = "liveliness")]
#[test]
fn a_namespaced_token_is_announced_under_its_namespace() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(namespaced(&sim));
        engine
            .declare_entity_on_wire(
                "demo/alive/a",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .expect("the engine has liveliness");
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s
                .tokens
                .iter()
                .map(|(_, key)| key.clone())
                .collect::<Vec<_>>()),
            ["myns/demo/alive/a"]
        );
    });
}

/// A session that would join a group under a namespace is refused before anything is bound or
/// joined: a group's sends are not decorated, so its keys would leave the namespace. The CONTROL,
/// in a build without groups, is the same config with no namespace, refused for the group alone.
/// Turned red by an open that admits the pair.
#[test]
fn a_namespace_on_a_session_that_joins_a_group_is_refused() {
    use crate::OpenError;
    use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};

    let joining = |namespace: Option<OwnedNonWildKeyExpr>| {
        super::client_config()
            .with(|config| CoopConfig {
                namespace,
                ..config
            })
            .joining(vec![GroupJoin {
                endpoint: "udp/239.7.7.7:7447#iface=lan7".to_owned(),
                profile: GroupProfile {
                    lease_ms: 10_000,
                    join_interval_ms: 2_500,
                    max_sessions: None,
                    seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                    req_id_res: 0x02,
                    batch_size: 2_048,
                    is_qos: false,
                    compression: false,
                },
                is_shm: false,
                declarations: GroupDeclarations::Entities,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                loopback: None,
            }])
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            sim.refusal_of(joining(Some(
                OwnedNonWildKeyExpr::new("myns").expect("a namespace")
            ))),
            Some(OpenError::GroupNamespace)
        );
        #[cfg(not(feature = "group"))]
        assert!(
            matches!(sim.refusal_of(joining(None)), Some(OpenError::Group(_))),
            "CONTROL: with no namespace the group alone is refused"
        );
    });
}

/// A session under a namespace that is handed key ids every node shares is refused before
/// anything is bound, whatever its key-wire form: the dictionary's ids are defined by no
/// declaration of the session's, so neither what it would send by an id nor what it would read
/// by one lies under the namespace. The CONTROL is the same open with the dictionary and no
/// namespace, and with the namespace and no dictionary: each ends as the open with neither does
/// (opened, or refused its listener in a build without `listen`). Turned red by an open that
/// admits the pair (`OpenKeyIds::holds_dictionary` in `Session::assemble`).
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_namespace_on_a_session_handed_shared_key_ids_is_refused() {
    use super::sim::SESSION_HOST;
    use crate::{OpenError, OpenKeyIds};
    use wz_session_core::policy::{KeyWireForm, SessionPolicy};
    use wz_session_core::shared_key_ids::KeyIds;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let open = |namespace: Option<OwnedNonWildKeyExpr>, form: KeyWireForm, ids: bool| {
            let mut policy = SessionPolicy::defaults();
            policy
                .select_key_wire_form(form)
                .expect("a host build allows every value of the key-wire form");
            let key_ids = if ids {
                OpenKeyIds::shared(Arc::new(
                    KeyIds::new([(40, "lab/rig")]).expect("a valid dictionary"),
                ))
            } else {
                OpenKeyIds::none()
            };
            sim.open_ip_keyed(
                SESSION_HOST,
                super::client_config()
                    .with(|config| CoopConfig {
                        namespace,
                        ..config
                    })
                    .listen(vec![format!("tcp/{SESSION_HOST}:0")]),
                policy,
                key_ids,
            )
            .err()
        };
        let myns = || Some(OwnedNonWildKeyExpr::new("myns").expect("a namespace"));
        let neither = open(None, KeyWireForm::Declared, false);
        for form in [KeyWireForm::Declared, KeyWireForm::Shared] {
            assert_eq!(
                open(myns(), form, true),
                Some(OpenError::NamespaceKeyIds),
                "{form:?}"
            );
            assert_eq!(
                open(None, form, true),
                neither,
                "CONTROL: {form:?}, the dictionary alone"
            );
        }
        assert_eq!(
            open(myns(), KeyWireForm::Declared, false),
            neither,
            "CONTROL: the namespace alone"
        );
    });
}
