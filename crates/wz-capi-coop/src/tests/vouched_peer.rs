// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that announces no dictionary of key ids, on a link stated `shared`: another library's node,
//! which numbers keys itself and reads an id only as it was declared one, one of a fixed list of ids,
//! which reads no declaration, or a session of no dictionary. The deployment vouches that it holds
//! the session's (`LinkKeys::vouches`), and its own messages are read so until what it declares shows
//! otherwise (`LinkKeys::hear_key_declared`). Every message to it that names a key of the dictionary
//! names it by its id, behind one declaration of that id on the link (`LinkKeys::owes_entry`), so
//! each such peer reads it; any other key goes whole, and under no id the session declared. The peer
//! is the simulated world's stand-in (`tests::sim`), dialled by a session stepped on the test's
//! thread, so the scenes are the same in a build of one thread. The keys are synthetic.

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
use super::sim::{each_seed, room_again, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT};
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

/// The declaration a peer that announced no dictionary is sent before the first message that names
/// each of [`KEYS`]: the entry of the dictionary it is named by, and none for the key it goes whole by.
fn entries() -> [Option<(&'static str, Named)>; 3] {
    let entry = |id, key: &str| Some(("key", (id, Some(key.to_owned()))));
    [entry(41, "lab/rig/alpha"), entry(40, "lab/rig"), None]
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
/// of the entity, and the id and the text a key expression was declared by: none for a retraction
/// that names no key.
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
        V::CodecZenohDeclKexpr(key) => {
            let (_, text, _) = id_suffix_and_space_viewed(&key.keyexpr.body);
            (
                "key",
                (
                    ExprId::try_from(key.id).ok()?,
                    Some(text.unwrap_or("").to_owned()),
                ),
            )
        }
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

/// The dictionary the deployment shares.
fn dictionary() -> KeyIds {
    KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha"), (43, "lab/q")])
        .expect("a valid dictionary")
}

/// A session of the role `own` under `shared` holding the dictionary, and the peer of the role `role`
/// it dialled, which announces none but where the world's stand-ins hold one.
fn beside(sim: &Sim, own: WhatAmI, role: WhatAmI) -> (StandIn, EngineHold<IpEngine>) {
    let peer = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, role, CatchAll::None);
    (peer, dials(sim, own, sim.config()))
}

/// [`beside`] of a session of the peer role, over a stream.
fn beside_over_tcp(sim: &Sim, role: WhatAmI) -> (StandIn, EngineHold<IpEngine>) {
    let peer = sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, role, CatchAll::None);
    let config = sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]);
    (peer, dials(sim, WhatAmI::Peer, config))
}

/// The session of the role `own` that `config` opens under [`shared_policy`], its link up.
fn dials(sim: &Sim, own: WhatAmI, config: super::Stated) -> EngineHold<IpEngine> {
    let ids = OpenKeyIds::shared(dictionary());
    let config = config.with(|config| CoopConfig {
        whatami: own,
        ..config
    });
    let engine = sim
        .open_ip_keyed(SESSION_HOST, config, shared_policy(), ids)
        .expect("the session opens");
    sim.rest(&engine);
    engine
}

/// The defaults under `shared`, each retraction naming its key where the build has it.
fn shared_policy() -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_key_wire_form(KeyWireForm::Shared)
        .expect("a host build allows every value of the key-wire form");
    if retractions_name() {
        policy
            .select_retraction_naming(RetractionNaming::Declared)
            .expect("a value of the build's domain");
    }
    policy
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
    peer.seen(|seen| seen.names.clone())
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
    peer.seen(|seen| seen.names.clone())
}

/// What a peer reads in `names`, the keys the messages it was sent named: `by_list` of a node of the
/// fixed list, which reads no declaration, and by the ids it was declared otherwise. `None` for an
/// id it reads no key by, which zenoh drops the message for and zenoh-pico the link.
fn read_by(by_list: bool, names: &[(&'static str, Named)]) -> Vec<(&'static str, Option<String>)> {
    let list = dictionary();
    let mut declared = std::collections::BTreeMap::new();
    let mut read = Vec::new();
    for (kind, (id, rest)) in names {
        if *kind == "key" {
            declared.insert(*id, rest.clone().unwrap_or_default());
            continue;
        }
        let entry = match (id, by_list) {
            (0, _) => Some(String::new()),
            (id, true) => list.key_of(*id).map(str::to_owned),
            (id, false) => declared.get(id).cloned(),
        };
        read.push((
            *kind,
            entry.map(|entry| entry + rest.as_deref().unwrap_or("")),
        ));
    }
    read
}

/// Whether the scene's peer declares a key of its own under an id of the dictionary first, as a node
/// that numbers keys itself does, or never, as one that declares none.
const APART: [bool; 2] = [false, true];

/// Every message to a peer that announced no dictionary names a key of it by its id, one below an
/// entry by the entry and the rest, and any other whole, though the session declared each and the
/// program names it by that declaration; the entry is declared once, before the first message that
/// names a key by it, whatever its kind, and whether or not the peer numbers keys of its own. So a
/// peer that reads by what it was declared and one that reads by its list read each on its own key.
/// Turned red by an entry not declared first (`LinkKeys::owes_entry`), by one declared again
/// (`LinkKeys::told_entry`), or by a message that names its key as the session does whatever its
/// link's form.
#[test]
fn every_message_to_a_vouched_peer_names_its_key_by_an_entry_it_was_declared_or_whole() {
    let mut entities = vec!["subscriber", "queryable", "token"];
    if retractions_name() {
        entities.extend(["no subscriber", "no queryable", "no token"]);
    }
    let asks = ["interest", "interest", "interest", "query", "put"];
    each_seed(|seed| {
        let cases = ROLES.map(|role| APART.map(|apart| (role, apart)));
        for (role, apart) in cases.concat() {
            for ((key, named), entry) in KEYS.into_iter().zip(by_dictionary()).zip(entries()) {
                let what = format!("{key} to a {role:?}, apart: {apart} (seed {seed:#x})");
                let of = |kinds: &[&'static str]| {
                    let named = kinds.iter().map(|kind| (*kind, named.clone()));
                    entry.clone().into_iter().chain(named).collect::<Vec<_>>()
                };
                let told = entities_naming(&Sim::new(seed), role, key, apart);
                assert_eq!(told, of(&entities), "{what}");
                let asked = asks_naming(&Sim::new(seed), role, key, apart);
                assert_eq!(asked, of(&asks), "{what}");
                for (sent, kinds) in [(told, &entities[..]), (asked, &asks)] {
                    let of: Vec<_> = kinds.iter().map(|kind| (*kind, Some(key.into()))).collect();
                    for by_list in [false, true] {
                        assert_eq!(read_by(by_list, &sent), of, "{what}, by a list: {by_list}");
                    }
                }
            }
        }
    });
}

/// A peer that announced the session's dictionary is declared no entry of it, and reads each message
/// by its list; one that announced another is declared each key as upstream declares it, and reads
/// each by that. Turned red by an entry declared to a peer that holds it, or by an id of the
/// dictionary sent undeclared to one that holds another (`LinkKeys::form`).
#[test]
fn a_peer_that_announced_a_dictionary_is_told_no_entry_of_the_same_and_every_key_of_another() {
    let another = || KeyIds::new([(41, "lab/else"), (7, "lab/rig")]).expect("a valid dictionary");
    each_seed(|seed| {
        for role in ROLES {
            for same in [true, false] {
                for key in KEYS {
                    let what = format!("{key} to a {role:?}, the same: {same} (seed {seed:#x})");
                    let sim = || {
                        let sim = Sim::new(seed);
                        sim.stand_ins_hold(if same { dictionary() } else { another() });
                        sim
                    };
                    for sent in [
                        entities_naming(&sim(), role, key, false),
                        asks_naming(&sim(), role, key, false),
                    ] {
                        let read = read_by(same, &sent);
                        assert!(!read.is_empty(), "{what}");
                        for (kind, of) in read {
                            assert_eq!(of.as_deref(), Some(key), "a {kind}, {what}");
                        }
                        let entry = sent
                            .iter()
                            .find(|(kind, (id, _))| *kind == "key" && dictionary().reserves(*id));
                        assert_eq!(entry.is_some(), !same && key == KEYS[0], "{what}");
                    }
                }
            }
        }
    });
}

/// A link with no room when a subscriber is declared and a put is made is told, once it has some, the
/// entry before each message that names a key by it, once each: the subscriber is told late and the
/// put that may be dropped is dropped or goes whole. Turned red by an entry held as told whose frame
/// the link did not take (`SessionLinkActions::tell_entry`), or by a message that went ahead of it.
#[test]
fn a_link_with_no_room_for_an_entry_is_named_no_key_by_it() {
    each_seed(|seed| {
        for role in ROLES {
            let what = format!("a {role:?} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let (peer, engine) = beside_over_tcp(&sim, role);
            peer.send(Command::DeclareSubscriber(1, "lab/**"));
            sim.rest(&engine);
            let (held, id) = own_declaration(&engine, KEYS[0]);
            sim.withhold_room(STAND_IN_AT);
            let before = peer.seen(|seen| seen.names.len());
            let subscriber = SubscriberSink::shared(|_: &SampleRef<'_>| {});
            let ask = ListenerAsk::subscriber(Locality::Remote, subscriber);
            let _ = declared(&engine, KEYS[0], id, ask);
            let put = |key: &str| {
                let droppable = PublishOptions::put().with_locality(Locality::Remote);
                let _ = engine.publish_on_wire_all(key, &WireKey::literal(), b"value", &droppable);
            };
            put(KEYS[1]);
            let sent = peer.seen(|seen| seen.names.len());
            let control = (sent, engine.faces_up());
            assert_eq!(control, (before, 1), "CONTROL: {what}");
            room_again(STAND_IN_AT);
            sim.rest(&engine);
            put(KEYS[1]);
            put(KEYS[0]);
            sim.rest(&engine);
            let sent = peer.seen(|seen| seen.names[before..].to_vec());
            let count = |of: &str| sent.iter().filter(|(kind, _)| *kind == of).count();
            assert_eq!(
                (count("key"), count("subscriber")),
                (2, 1),
                "{what}: {sent:?}"
            );
            let last = by_dictionary();
            let last = [("put", last[1].clone()), ("put", last[0].clone())];
            assert_eq!(sent[sent.len() - 2..], last, "{what}");
            for (kind, key) in read_by(false, &sent) {
                let key = key.expect("a key the peer was declared");
                let of = if kind == "subscriber" {
                    &KEYS[..1]
                } else {
                    &KEYS[..2]
                };
                assert!(of.contains(&key.as_str()), "a {kind} on {key}, {what}");
            }
            held.release(&*engine);
        }
    });
}

/// The peer of each new link is declared an entry anew, before the subscriber the session tells it
/// again: the peer before it took what it was declared with it. Turned red by a link that keeps what
/// the peer of another was told (`LinkKeys::told_entry`).
#[test]
fn the_peer_of_a_new_link_is_declared_the_entry_again() {
    each_seed(|seed| {
        for role in ROLES {
            let sim = Sim::new(seed);
            let config = sim.config().dial(Vec::<String>::new());
            let config = config.with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            });
            let config = config.listen(vec![format!("tcp/{SESSION_HOST}:0")]);
            let ids = OpenKeyIds::shared(dictionary());
            let engine = sim
                .open_ip_keyed(SESSION_HOST, config, shared_policy(), ids)
                .expect("the session opens");
            let endpoint = crate::tests::listened(&engine).pop().expect("a port");
            let at = endpoint.strip_prefix("tcp/").and_then(|at| at.parse().ok());
            let at = at.expect("a TCP endpoint the world bound");
            let (held, id) = own_declaration(&engine, KEYS[0]);
            let subscriber = SubscriberSink::shared(|_: &SampleRef<'_>| {});
            let ask = ListenerAsk::subscriber(Locality::Any, subscriber);
            let _ = declared(&engine, KEYS[0], id, ask);
            for link in 0..3 {
                let host = STAND_IN_AT.ip();
                let peer = sim.tcp_stand_in_dialling(host, at, ROUTER_ZID, role);
                sim.rest(&engine);
                let [entry, ..] = entries();
                let expected = [entry.expect("an entry"), ("subscriber", (41, None))];
                let told = peer.seen(|seen| seen.names.clone());
                assert_eq!(told, expected, "link {link} to a {role:?} (seed {seed:#x})");
                drop(peer);
                sim.rest(&engine);
            }
            held.release(&*engine);
        }
    });
}

/// A query a vouched peer asks by the dictionary's id, alone or with a rest, is asked of the key it
/// names, and its reply names the key by the same id and rest; one asked by the whole key is replied
/// to so. Once the peer declares another key under an id of the dictionary a query it asks by an id
/// it did not declare is asked of nobody, and the reply to one by the whole key names it whole.
/// Turned red by a request of a silent peer read with no dictionary (`LinkKeys::reads_by_ids`), or
/// by a reply that mirrors an id of such a peer's own (`LinkKeys::note_request`).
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

/// The key expressions declared to the peer of the role `role`, and those it was told went, of a
/// session that declared each of [`KEYS`] and put on it by that declaration, and then took each
/// back. The peer announces the dictionary where `announces`, and with `apart` declared another key
/// under an id of it between the first two keys.
fn numbers_told(
    seed: u64,
    role: WhatAmI,
    announces: bool,
    apart: bool,
) -> (Vec<u64>, Vec<u64>, Vec<ExprId>) {
    let sim = Sim::new(seed);
    if announces {
        sim.stand_ins_hold(dictionary());
    }
    let (peer, engine) = beside(&sim, WhatAmI::Peer, role);
    peer.send(Command::DeclareSubscriber(1, "lab/**"));
    sim.rest(&engine);
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let mut held = Vec::new();
    for (at, key) in KEYS.into_iter().rev().enumerate() {
        if apart && at == 1 {
            numbers_its_own(&sim, &engine, &peer);
        }
        let (hold, id) = own_declaration(&engine, key);
        engine
            .publish_on_wire_all(key, &WireKey::aliased(id, None), b"value", &remote)
            .expect("a put the link carries");
        sim.rest(&engine);
        held.push((hold, id));
    }
    assert_eq!(
        peer.seen(|seen| seen.push_keys.len()),
        KEYS.len(),
        "each put arrived (seed {seed:#x})"
    );
    let ids = held.iter().map(|(_, id)| *id).collect();
    for (hold, _) in held {
        hold.release(&*engine);
        sim.rest(&engine);
    }
    let (told, gone) = peer.seen(|seen| (seen.keyexprs.clone(), seen.undeclared_keyexprs.clone()));
    (told, gone, ids)
}

/// A key a program declares is declared on its handle alone where the peer announced no dictionary:
/// the peer is declared the two entries the puts name their keys by, and no other number, before or
/// after it declares a key of its own, and is told none went, as an entry names its key while the
/// link stands. The CONTROL is the peer that announces the same dictionary, which is told the two
/// keys outside it and that they went. Turned red by a key outside the dictionary told a silent peer
/// (`LinkKeys::keys_told`), or by a retraction of one it was not told.
#[test]
fn a_vouched_peer_is_told_no_key_expression_but_the_entries_it_is_named_keys_by() {
    each_seed(|seed| {
        for role in ROLES {
            for apart in APART {
                let (told, gone, _) = numbers_told(seed, role, false, apart);
                let what = format!("a {role:?}, apart: {apart} (seed {seed:#x})");
                assert_eq!((told, gone), (vec![40, 41], Vec::new()), "{what}");
            }
            let (told, gone, ids) = numbers_told(seed, role, true, false);
            let outside: Vec<_> = ids[..2].iter().map(|id| u64::from(*id)).collect();
            assert_eq!((&told, &gone), (&outside, &outside), "CONTROL: a {role:?}");
        }
    });
}

/// A put through a publisher's filter, which keeps how its last put was written, names its key by
/// the dictionary to a vouched peer, the entry declared once before the first, and goes on so past
/// the peer's declaration of another key under an id of the dictionary: the entry is the session's
/// own number to that peer. Turned red by a put kept before its entry was told
/// (`SessionLinkActions::known_on_link`).
#[test]
fn a_put_kept_for_a_vouched_peer_names_an_entry_declared_once_before_it() {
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
            for apart in APART {
                if apart {
                    numbers_its_own(&sim, &engine, &peer);
                }
                assert_eq!(puts(), thrice(by_dictionary()), "seed {seed:#x}");
                let sent = peer.seen(|seen| seen.names.clone());
                let told = sent.iter().filter(|(kind, _)| *kind == "key");
                assert_eq!(told.count(), 2, "seed {seed:#x}");
                let read = read_by(false, &sent);
                assert!(read.iter().all(|(_, key)| key.is_some()), "seed {seed:#x}");
            }
            for held in held {
                held.release(&*engine);
            }
        }
    });
}
