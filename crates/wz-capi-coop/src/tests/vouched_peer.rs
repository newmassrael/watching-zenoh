// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that announces no dictionary of key ids, on a link stated `shared`: the deployment vouches
//! that it holds the session's (`LinkKeys::vouches`), as another library's node of a fixed list of
//! ids does, which reads no declaration of an id. Every message that names a key, of whatever kind,
//! names one of the dictionary by its id and any other whole, and never by an id the session
//! declared; and the peer's own messages are read the same way. What the peer declares may show the
//! voucher wrong (`LinkKeys::hear_key_declared`), past which every key goes whole. The peer is the
//! simulated world's stand-in (`tests::sim`), dialled by a session stepped on the test's thread, so
//! the scenes are the same in a build of one thread. The keys are synthetic.

use std::sync::{Arc, Mutex};

use wz_capi_port::{
    EntityRow, FilterPlane, FilteredPut, GetOf, GetOrder, HeldDeclaration, KeyHold, LivelinessSink,
    OwnPrefix, PortCallbacks, ReplyCallback, SessionApi, SubscriberSink, WireKey,
};
use wz_codecs::declare::DeclareViewVariant;
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::link_restriction::EntityLinks;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{KeyWireForm, RetractionNaming, SessionPolicy};
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::session_tables::own_key::RowAsk;
use wz_session_core::session_tables::{KeyexprRef, ListenerAsk};
use wz_session_core::shared_key_ids::KeyIds;
use wz_session_core::sink::SampleRef;
use wz_session_core::wire_id::ExprId;
use wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed;
use wz_session_core::WhatAmI;

use super::get::remote_get;
use super::sim::{each_seed, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT};
use super::{answering, own_key, warnings, CatchAll, Command, ROUTER_ZID};
use crate::engine::BuiltCallback;
use crate::{CoopConfig, EngineHold, OpenKeyIds};

/// The roles such a node announces: a peer as it is, a client where it is configured so.
const ROLES: [WhatAmI; 2] = [WhatAmI::Peer, WhatAmI::Client];

/// A key of the dictionary, one below an entry of it, and one it does not cover.
const KEYS: [&str; 3] = ["lab/rig/alpha", "lab/rig/gamma", "lab/mark"];

/// A key as a message named it: an id, 0 for none, and the text after it.
type Named = (ExprId, Option<String>);

/// The key whole.
fn whole(key: &str) -> Named {
    (0, Some(key.to_owned()))
}

/// Each of [`KEYS`] as the dictionary names it: by its id, by the entry it lies below and the rest,
/// and whole.
fn by_dictionary() -> [Named; 3] {
    [
        (41, None),
        (40, Some("/gamma".to_owned())),
        whole("lab/mark"),
    ]
}

/// What a declaration or a retraction the stand-in was sent named its entity's key by, with the kind
/// of the entity: none for a key expression's, and for a retraction that names no key.
pub(super) fn named_by(body: &DeclareViewVariant<'_>) -> Option<(&'static str, Named)> {
    use wz_session_core::declare_ext_keyexpr::ExtKeyexpr;
    use DeclareViewVariant as V;
    let gone = |key: Option<ExtKeyexpr<'_>>| {
        let (id, rest) = key?.parts()?;
        let rest = Some(rest).filter(|rest| !rest.is_empty());
        Some((id, rest.map(str::to_owned)))
    };
    let of = |key: &wz_codecs::wireexpr::WireexprViewVariant<'_>| {
        let (id, rest, _) = id_suffix_and_space_viewed(key);
        (id, rest.map(str::to_owned))
    };
    Some(match body {
        V::CodecZenohDeclSubscriber(one) => ("subscriber", of(&one.keyexpr.body)),
        V::CodecZenohDeclQueryable(one) => ("queryable", of(&one.keyexpr.body)),
        V::CodecZenohDeclToken(one) => ("token", of(&one.keyexpr.body)),
        V::CodecZenohUndeclSubscriber(one) => {
            let key = one.wire_expr.as_option().map(ExtKeyexpr::kept);
            ("no subscriber", gone(key)?)
        }
        V::CodecZenohUndeclQueryable(one) => {
            let key = one.wire_expr.as_option().map(ExtKeyexpr::kept);
            ("no queryable", gone(key)?)
        }
        V::CodecZenohUndeclToken(one) => {
            let key = one.wire_expr.as_option().map(ExtKeyexpr::kept);
            ("no token", gone(key)?)
        }
        _ => return None,
    })
}

/// Whether the build lets a session's retractions name what they are handed (`retraction-naming`),
/// which one of any other build does not.
fn retractions_name() -> bool {
    <RetractionNaming as PolicyValue>::DOMAIN.contains(RetractionNaming::Declared)
}

/// A session of the role `own` under `shared` holding the dictionary, and the peer of the role `role`
/// it dialled, which announces none.
fn beside(sim: &Sim, own: WhatAmI, role: WhatAmI) -> (StandIn, EngineHold<IpEngine>) {
    let ids = [(40, "lab/rig"), (41, "lab/rig/alpha"), (43, "lab/q")];
    let mut policy = SessionPolicy::defaults();
    policy
        .select_key_wire_form(KeyWireForm::Shared)
        .expect("a host build allows every value of the key-wire form");
    if retractions_name() {
        policy
            .select_retraction_naming(RetractionNaming::Declared)
            .expect("a value of the build's domain");
    }
    let peer = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, role, CatchAll::None);
    let ids = OpenKeyIds::shared(KeyIds::new(ids).expect("a valid dictionary"));
    let config = sim.config().with(|config| CoopConfig {
        whatami: own,
        ..config
    });
    let engine = sim
        .open_ip_keyed(SESSION_HOST, config, policy, ids)
        .expect("the session opens");
    sim.rest(&engine);
    (peer, engine)
}

/// `peer` declares another key under an id of the dictionary.
fn numbers_its_own(sim: &Sim, engine: &IpEngine, peer: &StandIn) {
    peer.send(Command::DeclareKeyexpr(43, "lab/another"));
    sim.rest(engine);
}

/// `ask` declared on `key` by the session's own declaration `id` of it, as a program's declared key
/// names it.
fn declared(
    engine: &IpEngine,
    key: &str,
    id: ExprId,
    ask: ListenerAsk<BuiltCallback<PortCallbacks>>,
) -> EntityRow {
    let held = HeldDeclaration {
        declaration: KeyexprRef::by_id(id),
        prefix_len: key.len(),
    };
    engine
        .declare_row(
            key,
            own_key(OwnPrefix::NonWild, Some(held)),
            EntityLinks::ANY,
            RowAsk::Listener(&mut Some(ask)),
        )
        .expect("a session with ids left declares")
        .0
}

/// A key the session declared, as a program's declared key is, and the wire it names the key by:
/// that declaration.
fn own_declaration(engine: &IpEngine, key: &str) -> (KeyHold, ExprId) {
    let held = engine
        .acquire_keyexpr(key)
        .expect("a session with ids left declares");
    let id = crate::tests::held_mapping(&held);
    (held, id)
}

/// How the declarations of a subscriber, a queryable and a token on `key`, and then their
/// retractions, name it to a vouched peer of the role `role`, each named by the session's own
/// declaration of the key. With `apart`, the peer declared another key under an id of the dictionary
/// first.
fn entities_naming(sim: &Sim, role: WhatAmI, key: &str, apart: bool) -> Vec<(&'static str, Named)> {
    let (peer, engine) = beside(sim, WhatAmI::Peer, role);
    if apart {
        numbers_its_own(sim, &engine, &peer);
    }
    let (held, id) = own_declaration(&engine, key);
    let subscriber = SubscriberSink::shared(|_: &SampleRef<'_>| {});
    let queryable = answering(&engine, |_, _| {});
    let rows = [
        ListenerAsk::subscriber(Locality::Any, subscriber),
        ListenerAsk::queryable(Locality::Any, false, false, queryable),
        ListenerAsk::token(()),
    ]
    .map(|ask| {
        let row = declared(&engine, key, id, ask);
        sim.rest(&engine);
        row
    });
    for row in rows {
        engine.undeclare_entity(row);
        sim.rest(&engine);
    }
    held.release(&*engine);
    peer.seen(|seen| seen.entity_wire.clone())
}

/// How the Interests of a publisher, a liveliness subscriber and a liveliness get on `key`, a query
/// and a put name it to a vouched peer of the role `role`, as [`entities_naming`] of the
/// declarations. The session is a client, which asks its one link whatever its peer declared.
fn asks_naming(
    sim: &Sim,
    role: WhatAmI,
    key: &'static str,
    apart: bool,
) -> Vec<(&'static str, Named)> {
    let (peer, engine) = beside(sim, WhatAmI::Client, role);
    if apart {
        numbers_its_own(sim, &engine, &peer);
    }
    let (held, id) = own_declaration(&engine, key);
    let wire = WireKey::aliased(id, None);
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            &wire,
            Some(InterestAsk {
                mapping_id: id,
                suffix: None,
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares");
    let sink = LivelinessSink::shared(|_: LivelinessSample<'_>| {});
    let ask = ListenerAsk::liveliness_subscriber(false, sink);
    engine
        .declare_entity_on_wire(key, WireKey::aliased(id, None), None, ask)
        .expect("a row is free");
    for (what, of) in [
        ("the tokens", GetOf::tokens(5_000)),
        ("a query", GetOf::Query(remote_get().ask())),
    ] {
        let issued = engine.issue_get(
            &GetOrder::plain(key, &wire, of),
            None,
            ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
        );
        assert_eq!(issued, Ok(1), "{what} of a {role:?}: one leg, its face's");
    }
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    engine
        .publish_on_wire_all(key, &wire, b"value", &remote)
        .expect("a put the link carries");
    sim.rest(&engine);
    held.release(&*engine);
    let of = |kind: &'static str, keys: &[Named]| {
        let named = keys.iter().map(|key| (kind, key.clone()));
        named.collect::<Vec<_>>()
    };
    peer.seen(|seen| {
        [
            of("interest", &seen.interest_keys),
            of("query", &seen.request_wire),
            of("put", &seen.push_keys),
        ]
        .concat()
    })
}

/// Every message to a vouched peer that names a key names one of the dictionary by its id, one below
/// an entry by the entry and the rest, and any other whole, though the session declared each and the
/// program names it by that declaration, which such a peer may not read. Once the peer declares
/// another key under an id of the dictionary each names its key whole, the retractions too. Turned
/// red by a link that names keys as `declared` to a silent peer (`LinkKeys::form`), or by a message
/// that names its key as the session does whatever its link's form.
#[test]
fn every_message_to_a_vouched_peer_names_its_key_by_the_dictionary_or_whole() {
    let mut entities = vec!["subscriber", "queryable", "token"];
    if retractions_name() {
        entities.extend(["no subscriber", "no queryable", "no token"]);
    }
    let asks = ["interest", "interest", "interest", "query", "put"];
    each_seed(|seed| {
        let cases = ROLES.map(|role| [(role, false), (role, true)]);
        for (role, apart) in cases.concat() {
            let keys = match apart {
                false => by_dictionary(),
                true => KEYS.map(whole),
            };
            for (key, named) in KEYS.into_iter().zip(keys) {
                let what = format!("{key} to a {role:?}, apart: {apart} (seed {seed:#x})");
                let of = |kinds: &[&'static str]| {
                    let named = kinds.iter().map(|kind| (*kind, named.clone()));
                    named.collect::<Vec<_>>()
                };
                let sent = entities_naming(&Sim::new(seed), role, key, apart);
                assert_eq!(sent, of(&entities), "{what}");
                let sent = asks_naming(&Sim::new(seed), role, key, apart);
                assert_eq!(sent, of(&asks), "{what}");
            }
        }
    });
}

/// A query a vouched peer asks by the dictionary's id, alone or with a rest, is asked of the key it
/// names, and its reply names the key by the same id and rest; one asked by the whole key is replied
/// to so. Once the peer declares another key under an id of the dictionary a query it asks by an id
/// it did not declare is asked of nobody, and the reply to one by the whole key names it whole.
/// Turned red by a request of a silent peer read with no dictionary (`LinkKeys::reads_by_ids`), or
/// by a reply that names its key by an id to a peer known to number its own.
#[test]
fn a_vouched_peers_query_is_read_and_answered_by_the_dictionary() {
    each_seed(|seed| {
        let cases = ROLES.map(|role| [(role, false), (role, true)]);
        for (role, apart) in cases.concat() {
            let sim = Sim::new(seed);
            let (peer, engine) = beside(&sim, WhatAmI::Peer, role);
            let asked = Arc::new(Mutex::new(Vec::new()));
            let into = Arc::clone(&asked);
            let sink = answering(&engine, move |query, out| {
                into.lock().unwrap().push(query.keyexpr.to_owned());
                out.send(wz_session_core::query_sink::AnswerParts::keyed(
                    query.keyexpr,
                    b"answer",
                ))
                .expect("a reply on the query's own key");
            });
            engine
                .declare_entity_on_wire(
                    "lab/**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::queryable(Locality::Any, false, false, sink),
                )
                .expect("a row is free");
            if apart {
                numbers_its_own(&sim, &engine, &peer);
            }
            peer.send(Command::QueryById(7, 41, None));
            peer.send(Command::QueryById(8, 40, Some("/gamma")));
            peer.send(Command::Query(9, "lab/mark"));
            sim.rest(&engine);
            let mark = (0, Some("lab/mark".to_owned()), true);
            let (heard, replied) = match apart {
                false => (
                    &KEYS[..],
                    vec![
                        (41, None, false),
                        (40, Some("/gamma".to_owned()), false),
                        mark,
                    ],
                ),
                true => (&KEYS[2..], vec![mark]),
            };
            let what = format!("a {role:?}, apart: {apart} (seed {seed:#x})");
            assert_eq!(*asked.lock().unwrap(), heard, "{what}");
            assert_eq!(peer.seen(|seen| seen.reply_keys.clone()), replied, "{what}");
        }
    });
}

/// The links' own lines a session wrote, and the keys it heard, of a vouched peer of the role
/// `role` that declares `declared`, and puts by the dictionary's id 41, which it declared or not, by
/// its own id 90 and on a literal key.
fn heard_of(
    seed: u64,
    role: WhatAmI,
    declared: &[(ExprId, &'static str)],
) -> (Vec<String>, Vec<String>) {
    let sim = Sim::new(seed);
    let (peer, engine) = beside(&sim, WhatAmI::Peer, role);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&heard);
    let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
        into.lock().unwrap().push(sample.keyexpr.to_owned());
    });
    let ask = ListenerAsk::subscriber(Locality::Any, sink);
    engine
        .declare_entity_on_wire("lab/**", WireKey::literal(), None, ask)
        .expect("a row is free");
    warnings::keep();
    drop(warnings::take_of_links());
    for &(id, key) in declared {
        peer.send(Command::DeclareKeyexpr(id, key));
    }
    peer.send(Command::PushById(41, None, b"by the dictionary's"));
    peer.send(Command::PushById(90, None, b"by its own"));
    peer.push("lab/mark", b"mark");
    sim.rest(&engine);
    let heard = heard.lock().unwrap().clone();
    (warnings::take_of_links(), heard)
}

/// A peer vouched for by a link of `shared` is read by the dictionary until what it declares says
/// otherwise: another key declared under an id of the dictionary shows that it numbers keys of its
/// own, so from there on an id it did not declare names no key, and the link's log says so once,
/// however many it declares. The dictionary's own key declared under its id says nothing of the
/// kind, nor does a key declared under an id outside the dictionary, which a node of it gives the
/// keys it does not hold. Turned red by a declaration not weighed (`LinkKeys::hear_key_declared`), by
/// one weighed by its id alone (`KeyIds::names_another`), or by a face whose tables are not told
/// (`ControlParts::read_key_declared`).
#[test]
fn a_vouched_peer_is_read_by_the_dictionary_until_it_declares_another_key_under_an_id_of_it() {
    const DICTIONARYS: &str = "lab/rig/alpha";
    const OWN: &str = "lab/own";
    const MARK: &str = "lab/mark";
    each_seed(|seed| {
        for role in [WhatAmI::Peer, WhatAmI::Client, WhatAmI::Router] {
            for (declared, expected, lines) in [
                (&[][..], &[DICTIONARYS, MARK][..], 0),
                (&[(41, DICTIONARYS)], &[DICTIONARYS, MARK], 0),
                (&[(90, OWN)], &[DICTIONARYS, OWN, MARK], 0),
                (&[(90, OWN), (40, "lab/another")], &[OWN, MARK], 1),
                (
                    &[(40, "lab/another"), (43, "lab/another/too"), (90, OWN)],
                    &[OWN, MARK],
                    1,
                ),
                (&[(41, "lab/another")], &["lab/another", MARK], 1),
            ] {
                let what = format!("a {role:?} that declared {declared:?} (seed {seed:#x})");
                let (told, heard) = heard_of(seed, role, declared);
                assert_eq!(heard, expected, "{what}");
                // A put by an id that names no key is a line of its own, which is not counted.
                let told = told.iter().filter(|line| line.contains("a key of its own"));
                assert_eq!(told.count(), lines, "{what}");
            }
        }
    });
}

/// A put through a publisher's filter, which keeps how its last put was written, names its key by
/// the dictionary to a vouched peer, with no declaration ahead of it, and whole from the peer's
/// declaration of another key under an id of the dictionary on. Turned red by a put kept past that
/// declaration (`ControlParts::read_key_declared` marking nothing written).
#[test]
fn a_put_kept_for_a_vouched_peer_is_named_whole_once_the_peer_numbers_its_own() {
    each_seed(|seed| {
        for role in ROLES {
            let sim = Sim::new(seed);
            let (peer, engine) = beside(&sim, WhatAmI::Peer, role);
            peer.send(Command::DeclareSubscriber(1, "lab/**"));
            sim.rest(&engine);
            let held = KEYS.map(|key| {
                engine
                    .acquire_keyexpr(key)
                    .expect("a session with ids left declares")
            });
            let ids = [0, 1, 2].map(|at| crate::tests::held_mapping(&held[at]));
            let filters = [0, 1, 2].map(|at| {
                engine
                    .declare_write_filter(
                        FilterPlane::Subscribers,
                        KEYS[at],
                        &WireKey::aliased(ids[at], None),
                        None,
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares")
                    .id
            });
            sim.rest(&engine);
            let params = PublishOptions::put()
                .plain_put_params()
                .expect("a plain put");
            let puts = || {
                let before = peer.seen(|seen| seen.push_keys.len());
                for filter in filters {
                    for _ in 0..3 {
                        assert!(matches!(
                            engine.put_plain_filtered(filter, b"value", &params),
                            FilteredPut::Sent(Ok(_))
                        ));
                    }
                }
                sim.rest(&engine);
                peer.seen(|seen| seen.push_keys[before..].to_vec())
            };
            let thrice =
                |keys: [Named; 3]| keys.map(|key| [key.clone(), key.clone(), key]).concat();
            assert_eq!(puts(), thrice(by_dictionary()), "seed {seed:#x}");
            let told = || peer.seen(|seen| seen.keyexprs.contains(&u64::from(ids[0])));
            assert!(!told(), "a key of the dictionary is not declared");
            numbers_its_own(&sim, &engine, &peer);
            assert_eq!(puts(), thrice(KEYS.map(whole)), "seed {seed:#x}");
            assert!(!told(), "nor after");
            for held in held {
                held.release(&*engine);
            }
        }
    });
}
