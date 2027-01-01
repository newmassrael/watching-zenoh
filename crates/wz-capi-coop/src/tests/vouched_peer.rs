// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that announces no dictionary of key ids, on a link stated `shared`: another library's node,
//! which numbers keys itself and reads an id only as it was declared one, one of a fixed list of ids,
//! which reads no declaration, or a session of no dictionary. The deployment vouches that it holds
//! the session's (`LinkKeys::vouches`), and its own messages are read so until what it declares shows
//! otherwise (`LinkKeys::hear_key_declared`). Every message to it that names a key of the dictionary
//! names it by its id, behind one declaration of that id on the link (`LinkKeys::owes_entry`), so
//! each such peer reads it; any other key goes whole, and under no id the session declared. Over a
//! link that may lose that declaration every key goes whole (`LinkKeys::goes_whole`). One that names a
//! key by an id it never declared (`LinkKeys::hear_number`), or that the deployment states by its zid
//! to hold the dictionary (`LinkKeys::state_holder`), is named each by the id alone. The peer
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
#[cfg(feature = "interest-answer")]
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::link_restriction::EntityLinks;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{InterestAnswer, KeyWireForm, RetractionNaming, SessionPolicy};
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::reply_sink::ReplyRef;
#[cfg(feature = "interest-answer")]
use wz_session_core::session_actions::InterestAsk as PeerAsk;
use wz_session_core::session_tables::own_key::RowAsk;
use wz_session_core::session_tables::{KeyexprRef, ListenerAsk};
use wz_session_core::shared_key_ids::KeyIds;
#[cfg(feature = "group-key-form")]
use wz_session_core::shared_key_ids::{KeyIdsAtOpen, ListHolders};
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

/// What the link to the peer is: a stream, which brings each message once, or datagrams, which may
/// be lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    Stream,
    Datagrams,
}

const OVER: [Over; 2] = [Over::Stream, Over::Datagrams];

/// How each of [`KEYS`] goes `over` a link to a peer that announced no dictionary, and the entry
/// it is declared before the first message that names it.
fn to_a_silent_peer(over: Over) -> [(Named, Option<(&'static str, Named)>); 3] {
    match over {
        Over::Stream => {
            let ([alpha, gamma, mark], [first, second, none]) = (by_dictionary(), entries());
            [(alpha, first), (gamma, second), (mark, none)]
        }
        Over::Datagrams => KEYS.map(|key| (whole(key), None)),
    }
}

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
        let (_, id, rest) = key?.parts()?;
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
/// it dialled `over` a link, which announces none but where the world's stand-ins hold one.
fn beside(sim: &Sim, over: Over, own: WhatAmI, role: WhatAmI) -> (StandIn, EngineHold<IpEngine>) {
    beside_one(sim, over, (own, role), shared_policy(), Shows::Nothing)
}

/// The session of the role `own` that `config` opens under `policy`, its link up.
fn dials_under(
    sim: &Sim,
    own: WhatAmI,
    config: super::Stated,
    policy: SessionPolicy,
) -> EngineHold<IpEngine> {
    opens(sim, own, config, policy, OpenKeyIds::shared(dictionary()))
}

/// [`dials_under`] with `ids`.
fn opens(
    sim: &Sim,
    own: WhatAmI,
    config: super::Stated,
    policy: SessionPolicy,
    ids: OpenKeyIds,
) -> EngineHold<IpEngine> {
    let config = config.with(|config| CoopConfig {
        whatami: own,
        initial_final: crate::InitialFinal::EVERY_PEER_LINK,
        ..config
    });
    let engine = sim
        .open_ip_keyed(SESSION_HOST, config, policy, ids)
        .expect("the session opens");
    sim.rest(&engine);
    engine
}

/// What the scene's peer, which announced no dictionary, showed of one before the scene, or the
/// deployment states of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shows {
    Nothing,
    /// It declared a key of its own under an id of the dictionary.
    Apart,
    /// It named a key by an id of the dictionary that it declared no key by.
    Number,
    /// Nothing, and it is stated by its zid to hold the dictionary.
    #[cfg(feature = "group-key-form")]
    Stated,
}

impl Shows {
    /// Those that take the dictionary to be the peer's.
    const HOLDS: &'static [Self] = &[
        Self::Number,
        #[cfg(feature = "group-key-form")]
        Self::Stated,
    ];

    fn apart(apart: bool) -> Self {
        match apart {
            true => Self::Apart,
            false => Self::Nothing,
        }
    }

    /// The dictionary, and the stand-in's node stated to hold it where it is.
    fn ids(self) -> OpenKeyIds {
        #[cfg(feature = "group-key-form")]
        if self == Self::Stated {
            let node = crate::tests::params(WhatAmI::Peer, ROUTER_ZID).zid;
            let node = u128::from_le_bytes(node.to_padded());
            return OpenKeyIds::new(KeyIdsAtOpen {
                ids: Some(dictionary()),
                holders: ListHolders::new(vec![node]).expect("the heap has room"),
                ..KeyIdsAtOpen::default()
            });
        }
        OpenKeyIds::shared(dictionary())
    }
}

/// [`beside`] under `policy`, the peer having shown what `shows` says.
fn beside_one(
    sim: &Sim,
    over: Over,
    (own, role): (WhatAmI, WhatAmI),
    policy: SessionPolicy,
    shows: Shows,
) -> (StandIn, EngineHold<IpEngine>) {
    let (at, zid, holds) = (STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let (peer, config) = match over {
        Over::Stream => (
            sim.tcp_stand_in_announcing(at, zid, role, holds),
            sim.config().dial(vec![format!("tcp/{at}")]),
        ),
        Over::Datagrams => (sim.stand_in_announcing(at, zid, role, holds), sim.config()),
    };
    let engine = opens(sim, own, config, policy, shows.ids());
    match shows {
        Shows::Apart => numbers_its_own(sim, &engine, &peer),
        Shows::Number => {
            peer.send(Command::PushById(41, None, b"by the dictionary's"));
            sim.rest(&engine);
        }
        _ => {}
    }
    (peer, engine)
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
/// retractions, name it to a peer of the role `role` of a session of the role `own`, each named by
/// the session's own declaration of the key, the peer having shown what `shows` says first.
fn entities_naming(
    sim: &Sim,
    over: Over,
    nodes: (WhatAmI, WhatAmI),
    key: &str,
    shows: Shows,
) -> Vec<(&'static str, Named)> {
    let (peer, engine) = beside_one(sim, over, nodes, shared_policy(), shows);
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

/// How the Interests of a publisher, a querier, a liveliness subscriber and a liveliness get on
/// `key`, a query, the querier's and a put name it to a peer of the role `role` that declared a
/// queryable and a subscriber, as [`entities_naming`] of the declarations.
fn asks_naming(
    sim: &Sim,
    over: Over,
    (own, role): (WhatAmI, WhatAmI),
    key: &'static str,
    shows: Shows,
) -> Vec<(&'static str, Named)> {
    let (peer, engine) = beside_one(sim, over, (own, role), shared_policy(), shows);
    peer.send(Command::DeclareSubscriber(1, "lab/**"));
    peer.send(Command::DeclareQueryable(2, "lab/**", true));
    sim.rest(&engine);
    let (held, id) = own_declaration(&engine, key);
    let wire = WireKey::aliased(id, None);
    let queryables = FilterPlane::Queryables {
        complete_required: false,
    };
    let [_, querier] = [FilterPlane::Subscribers, queryables].map(|plane| {
        let ask = InterestAsk {
            mapping_id: id,
            suffix: None,
            aggregate: false,
        };
        engine
            .declare_write_filter(plane, key, &wire, Some(ask), Locality::Remote, None)
            .expect("a session with ids left declares")
            .id
    });
    let sink = LivelinessSink::shared(|_: LivelinessSample<'_>| {});
    let ask = ListenerAsk::liveliness_subscriber(false, sink);
    engine
        .declare_entity_on_wire(key, WireKey::aliased(id, None), None, ask)
        .expect("a row is free");
    sim.rest(&engine);
    // A peer asks a client for its tokens only where the client declared one.
    let tokens = usize::from((own, role) != (WhatAmI::Peer, WhatAmI::Client));
    for (what, of, filter, legs) in [
        ("the tokens", GetOf::tokens(5_000), None, tokens),
        ("a query", GetOf::Query(remote_get().ask()), None, 1),
        (
            "a querier's",
            GetOf::Query(remote_get().ask()),
            Some(querier),
            1,
        ),
    ] {
        let issued = engine.issue_get(
            &GetOrder {
                filter,
                ..GetOrder::plain(key, &wire, of)
            },
            None,
            ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
        );
        assert_eq!(issued, Ok(legs), "{what} of a {role:?}: its face's leg");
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

/// Every message over a stream to a peer that announced no dictionary names a key of it by its id, one
/// below an entry by the entry and the rest, and any other whole, though the session declared each and
/// the program names it by that declaration; the entry is declared once, before the first message
/// that names a key by it, whatever its kind, and whether or not the peer numbers keys of its own.
/// Over datagrams each goes whole, with no declaration, to a router too. So a peer that reads by what
/// it was declared and one that reads by its list read each on its own key.
/// Turned red by an entry not declared first (`LinkKeys::owes_entry`), by one declared again
/// (`LinkKeys::told_entry`), or by a message that names its key as the session does whatever its
/// link's form.
#[test]
fn every_message_to_a_vouched_peer_names_its_key_by_an_entry_it_was_declared_or_whole() {
    let mut entities = vec!["subscriber", "queryable", "token"];
    if retractions_name() {
        entities.extend(["no subscriber", "no queryable", "no token"]);
    }
    let asks = [
        "interest", "interest", "interest", "interest", "query", "query", "put",
    ];
    each_seed(|seed| {
        let cases = ROLES.map(|role| APART.map(|apart| OVER.map(|over| (role, apart, over))));
        let to_a_router = APART.map(|apart| (WhatAmI::Router, apart, Over::Datagrams));
        let cases = cases.concat().concat().into_iter().chain(to_a_router);
        for (role, apart, over) in cases {
            for (key, (named, entry)) in KEYS.into_iter().zip(to_a_silent_peer(over)) {
                let what = format!("{key} to a {role:?} over {over:?}, apart: {apart} ({seed:#x})");
                let of = |kinds: &[&'static str]| {
                    let named = kinds.iter().map(|kind| (*kind, named.clone()));
                    entry.clone().into_iter().chain(named).collect::<Vec<_>>()
                };
                let from = |own| (own, role);
                let shows = Shows::apart(apart);
                let told = entities_naming(&Sim::new(seed), over, from(WhatAmI::Peer), key, shows);
                assert_eq!(told, of(&entities), "{what}");
                let asked = asks_naming(&Sim::new(seed), over, from(WhatAmI::Client), key, shows);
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

/// Every message to a peer that announced no dictionary and showed that it holds the session's, by a
/// number it never declared or by its zid the deployment states, names a key of it by its id alone and
/// one below an entry by the entry and the rest, over a stream and over datagrams, and no key is
/// declared to it: it reads each by its list. A key outside goes whole. Turned red by an entry still
/// declared to such a peer (`LinkKeys::owes_entry`), by a key named whole to it over datagrams
/// (`LinkKeys::goes_whole`), or by a statement the link was not told (`EngineState::say_facts`).
#[test]
fn every_message_to_a_peer_that_showed_the_dictionary_names_its_key_by_the_bare_number() {
    each_seed(|seed| {
        let cases = ROLES.map(|role| OVER.map(|over| (role, over))).concat();
        for (role, over) in cases {
            for (&shows, (key, by_id)) in (Shows::HOLDS.iter()).flat_map(|shows| {
                KEYS.into_iter()
                    .zip(by_dictionary())
                    .map(move |of| (shows, of))
            }) {
                let what = format!("{key} to a {role:?} over {over:?}, {shows:?} ({seed:#x})");
                let sim = || Sim::new(seed);
                let peer = (WhatAmI::Peer, role);
                let sent = [
                    entities_naming(&sim(), over, peer, key, shows),
                    asks_naming(&sim(), over, (WhatAmI::Client, role), key, shows),
                    answers_naming(&sim(), over, peer, key, shows),
                ]
                .concat();
                for kind in ["subscriber", "queryable", "token", "query", "put", "reply"] {
                    assert!(sent.iter().any(|(of, _)| *of == kind), "{kind}, {what}");
                }
                for (kind, named) in &sent {
                    // The peer asked on the whole key, which its reply says again.
                    let asked = *kind == "reply" && *named == whole(key);
                    assert!(*named == by_id || asked, "a {kind} by {named:?}, {what}");
                }
                for (kind, of) in read_by(true, &sent) {
                    assert_eq!(of.as_deref(), Some(key), "a {kind}, {what}");
                }
            }
        }
    });
}

/// The end of what a session first tells a peer, the Final of Interest 0, leaves once to one that is
/// named keys by the bare number, over a stream and over datagrams, whichever showed that it holds the
/// dictionary: no key is declared before it, and a node that waits for it closes its link without it.
/// So does it to a stated peer that dials a session of a subscriber, behind the subscriber alone.
/// Turned red by a push that ends with the declarations of keys (`EngineState::start_link_replay`).
#[cfg(wz_initial_final)]
#[test]
fn the_end_of_what_is_first_told_leaves_to_a_peer_named_keys_by_the_bare_number() {
    let ends = |peer: &StandIn| peer.seen(|seen| (seen.initial_finals.len(), seen.keyexprs.len()));
    each_seed(|seed| {
        for over in OVER {
            for &shows in Shows::HOLDS {
                let sim = Sim::new(seed);
                let nodes = (WhatAmI::Peer, WhatAmI::Peer);
                let (peer, engine) = beside_one(&sim, over, nodes, shared_policy(), shows);
                let (held, id) = own_declaration(&engine, KEYS[0]);
                engine
                    .publish_on_wire_all(
                        KEYS[0],
                        &WireKey::aliased(id, None),
                        b"value",
                        &PublishOptions::put().with_locality(Locality::Remote),
                    )
                    .expect("a put the link carries");
                sim.rest(&engine);
                held.release(&*engine);
                let what = format!("over {over:?}, {shows:?} (seed {seed:#x})");
                assert_eq!(ends(&peer), (1, 0), "{what}");
            }
        }
        #[cfg(feature = "group-key-form")]
        {
            let sim = Sim::new(seed);
            let config = sim.config().dial(Vec::<String>::new());
            let config = config.listen(vec![format!("tcp/{SESSION_HOST}:0")]);
            let ids = Shows::Stated.ids();
            let engine = opens(&sim, WhatAmI::Peer, config, shared_policy(), ids);
            let endpoint = crate::tests::listened(&engine).pop().expect("a port");
            let at = endpoint.strip_prefix("tcp/").and_then(|at| at.parse().ok());
            let at = at.expect("a TCP endpoint the world bound");
            let (held, id) = own_declaration(&engine, KEYS[0]);
            let subscriber = SubscriberSink::shared(|_: &SampleRef<'_>| {});
            let ask = ListenerAsk::subscriber(Locality::Any, subscriber);
            let _ = declared(&engine, KEYS[0], id, ask);
            let host = STAND_IN_AT.ip();
            for link in 0..2 {
                let peer = sim.tcp_stand_in_dialling(host, at, ROUTER_ZID, WhatAmI::Peer);
                sim.rest(&engine);
                let what = format!("link {link} (seed {seed:#x})");
                assert_eq!(ends(&peer), (1, 0), "{what}");
                let told = peer.seen(|seen| seen.names.clone());
                assert_eq!(told, [("subscriber", (41, None))], "{what}");
                drop(peer);
                sim.rest(&engine);
            }
            held.release(&*engine);
        }
    });
}

/// What `peer` is sent as the session puts on [`KEYS`]' second: how each message names its key.
fn put_below_an_entry(sim: &Sim, engine: &IpEngine, peer: &StandIn) -> Vec<(&'static str, Named)> {
    let before = peer.seen(|seen| seen.names.len());
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    engine
        .publish_on_wire_all(KEYS[1], &WireKey::literal(), b"value", &remote)
        .expect("a put the link carries");
    sim.rest(engine);
    peer.seen(|seen| seen.names[before..].to_vec())
}

/// A peer that showed it holds the dictionary and then declares a key of its own under an id of it is
/// one that holds none from there on: a put to it goes behind its entry's declaration over a stream
/// and whole over datagrams, a number it did not declare is heard on no key, and the log says so once,
/// naming the peer, and that it was stated to hold it where it was. The message whose number showed
/// the dictionary is heard itself. The CONTROL is each put before. Turned red by a showing that
/// outweighs the declaration (`PeerList::holds`), by a message lost to what it showed
/// (`RecordsLent::shows_list`), or by a log that does not say which node it was.
#[test]
fn a_peer_that_showed_the_dictionary_is_told_the_entries_again_once_it_numbers_its_own() {
    each_seed(|seed| {
        for over in OVER {
            for &shows in Shows::HOLDS {
                let what = format!("over {over:?}, {shows:?} (seed {seed:#x})");
                let sim = Sim::new(seed);
                let nodes = (WhatAmI::Peer, WhatAmI::Peer);
                let (peer, engine) = beside_one(
                    &sim,
                    over,
                    nodes,
                    shared_policy(),
                    match shows {
                        Shows::Number => Shows::Nothing,
                        shows => shows,
                    },
                );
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
                peer.send(Command::PushById(41, None, b"the one that shows it"));
                sim.rest(&engine);
                assert_eq!(*heard.lock().unwrap(), [KEYS[0]], "{what}");
                let [_, by_id, _] = by_dictionary();
                let by_number = [("put", by_id.clone())];
                assert_eq!(
                    put_below_an_entry(&sim, &engine, &peer),
                    by_number,
                    "{what}"
                );
                assert!(warnings::take_of_links().is_empty(), "{what}");

                numbers_its_own(&sim, &engine, &peer);
                let [_, entry, _] = entries();
                let entry = entry.expect("an entry");
                let sent = put_below_an_entry(&sim, &engine, &peer);
                match over {
                    Over::Stream => assert_eq!(sent, [entry, ("put", by_id)], "{what}"),
                    Over::Datagrams => assert_eq!(sent, [("put", whole(KEYS[1]))], "{what}"),
                }
                let told = warnings::take_of_links();
                let told: Vec<_> = told
                    .iter()
                    .filter(|line| line.contains("a key of its own"))
                    .collect();
                assert_eq!(told.len(), 1, "{what}: {told:?}");
                let stated = told[0].contains("though it is stated to hold");
                assert_eq!(stated, shows != Shows::Number, "{what}: {told:?}");
                let zid = format!("{ROUTER_ZID:02x}").repeat(4);
                assert!(told[0].contains(&zid), "{what}: {told:?}");

                peer.send(Command::PushById(41, None, b"on no key"));
                sim.rest(&engine);
                assert_eq!(heard.lock().unwrap().len(), 1, "{what}");
            }
        }
    });
}

/// A router stated to hold the dictionary, and a peer stated so that announces another, are named keys
/// as if nothing was stated: declared over a stream and whole over datagrams. Turned red by a
/// statement that outweighs the role (`LinkKeys::names_by_ids`) or what the peer announced
/// (`PeerList::holds`).
#[cfg(feature = "group-key-form")]
#[test]
fn a_statement_moves_no_link_to_a_router_or_to_a_peer_of_another_dictionary() {
    let another = || KeyIds::new([(41, "lab/else"), (7, "lab/rig")]).expect("a valid dictionary");
    each_seed(|seed| {
        for over in OVER {
            for (role, says) in [(WhatAmI::Router, None), (WhatAmI::Peer, Some(another()))] {
                let naming = |shows| {
                    let sim = Sim::new(seed);
                    if let Some(ids) = says.clone() {
                        sim.stand_ins_hold(ids);
                    }
                    entities_naming(&sim, over, (WhatAmI::Peer, role), KEYS[0], shows)
                };
                let sent = naming(Shows::Stated);
                assert!(!sent.is_empty());
                let what = format!("a {role:?} over {over:?} (seed {seed:#x})");
                assert_eq!(sent, naming(Shows::Nothing), "{what}");
            }
        }
    });
}

/// The rules of a session's ingress judge the first message a peer names a key of the dictionary in
/// by a number it never declared by the key that number names: a put on one they deny is heard by
/// none, and the put behind it on another is. Turned red by a message judged before what its number
/// shows was heard (`DirectSink::admit`).
#[cfg(feature = "interceptors")]
#[test]
fn the_ingress_rules_judge_the_message_whose_number_shows_the_dictionary() {
    use wz_router_core::interceptor::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig, Permission,
        SubjectSelector,
    };
    let policy = |permission, default_permission| {
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission,
            rules: vec![AclRule {
                subject: SubjectSelector::Any,
                key_exprs: vec![KEYS[0].to_owned()],
                messages: vec![AclMessage::Put],
                flow: AclFlow::Ingress,
                permission,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        }))
    };
    use Permission::{Allow, Deny};
    each_seed(|seed| {
        for (permission, default, heard_is) in
            [(Deny, Allow, &KEYS[2..]), (Allow, Deny, &KEYS[..1])]
        {
            let sim = Sim::new(seed);
            let holds = CatchAll::None;
            let peer = sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, holds);
            let config = sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]);
            let config = config.with(|config| CoopConfig {
                traffic_policy: Some(policy(permission, default)),
                ..config
            });
            let engine = dials_under(&sim, WhatAmI::Peer, config, shared_policy());
            let heard = Arc::new(Mutex::new(Vec::new()));
            let into = Arc::clone(&heard);
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().push(sample.keyexpr.to_owned());
            });
            let ask = ListenerAsk::subscriber(Locality::Any, sink);
            engine
                .declare_entity_on_wire("lab/**", WireKey::literal(), None, ask)
                .expect("a row is free");
            peer.send(Command::PushById(41, None, b"judged"));
            peer.push(KEYS[2], b"mark");
            sim.rest(&engine);
            let what = format!("{permission:?} by {default:?} (seed {seed:#x})");
            assert_eq!(*heard.lock().unwrap(), heard_is, "{what}");
        }
    });
}

/// A peer that announced the session's dictionary is declared no entry of it, and reads each message
/// by its list, which names a key by its id over datagrams as over a stream; one that announced
/// another is declared each key as upstream declares it, and reads each by that, but over datagrams,
/// where each goes whole. Neither is declared a key over datagrams. Turned red by an entry declared to
/// a peer that holds it, or by an id of the dictionary sent undeclared to one that holds another
/// (`LinkKeys::naming`).
#[test]
fn a_peer_that_announced_a_dictionary_is_told_no_entry_of_the_same_and_every_key_of_another() {
    let another = || KeyIds::new([(41, "lab/else"), (7, "lab/rig")]).expect("a valid dictionary");
    each_seed(|seed| {
        for (role, over) in ROLES.map(|role| OVER.map(|over| (role, over))).concat() {
            for same in [true, false] {
                for (key, by_id) in KEYS.into_iter().zip(by_dictionary()) {
                    let what = format!("{key} to a {role:?} over {over:?}, {same} ({seed:#x})");
                    let sim = || {
                        let sim = Sim::new(seed);
                        sim.stand_ins_hold(if same { dictionary() } else { another() });
                        sim
                    };
                    for sent in [
                        entities_naming(&sim(), over, (WhatAmI::Peer, role), key, Shows::Nothing),
                        asks_naming(&sim(), over, (WhatAmI::Client, role), key, Shows::Nothing),
                    ] {
                        let read = read_by(same, &sent);
                        assert!(!read.is_empty(), "{what}");
                        for (kind, of) in read {
                            assert_eq!(of.as_deref(), Some(key), "a {kind}, {what}");
                        }
                        let entry = sent
                            .iter()
                            .find(|(kind, (id, _))| *kind == "key" && dictionary().reserves(*id));
                        let streams = over == Over::Stream;
                        let declares = !same && streams && key == KEYS[0];
                        assert_eq!(entry.is_some(), declares, "{what}");
                        let (keys, messages): (Vec<_>, Vec<_>) =
                            sent.iter().partition(|(kind, _)| *kind == "key");
                        assert!(keys.is_empty() || streams, "{what}: {sent:?}");
                        let as_named = |of: &Named| messages.iter().all(|(_, named)| named == of);
                        let expected = match (same, streams) {
                            (true, _) => as_named(&by_id),
                            (false, false) => as_named(&whole(key)),
                            (false, true) => true,
                        };
                        assert!(expected, "{what}: {sent:?}");
                    }
                }
            }
        }
    });
}

/// How the replies of a queryable, and the declarations that answer the peer's Interests where the
/// build answers them, name `key` to a peer of the role `role` of a session of the role `own`,
/// which declared the key.
fn answers_naming(
    sim: &Sim,
    over: Over,
    nodes: (WhatAmI, WhatAmI),
    key: &'static str,
    shows: Shows,
) -> Vec<(&'static str, Named)> {
    let mut policy = shared_policy();
    if answers_interests() {
        policy
            .select_interest_answer(InterestAnswer::On)
            .expect("a value of the build's domain");
    }
    let (peer, engine) = beside_one(sim, over, nodes, policy, shows);
    let (held, id) = own_declaration(&engine, key);
    let queryable = answering(&engine, |query, out| {
        let answer = wz_session_core::query_sink::AnswerParts::keyed(query.keyexpr, b"answer");
        out.send(answer).expect("a reply on the query's own key");
    });
    declared(
        &engine,
        key,
        id,
        ListenerAsk::queryable(Locality::Any, false, false, queryable),
    );
    declared(&engine, key, id, ListenerAsk::token(()));
    sim.rest(&engine);
    #[cfg(feature = "interest-answer")]
    for (id, kinds) in [(90, InterestKinds::QUERYABLES), (91, InterestKinds::TOKENS)] {
        let ask = PeerAsk {
            kinds,
            current: true,
            future: false,
            aggregate: false,
        };
        peer.send(Command::Ask(id, ask, "lab/**"));
        sim.rest(&engine);
    }
    peer.send(Command::Query(9, key));
    sim.rest(&engine);
    held.release(&*engine);
    peer.seen(|seen| {
        let replies = seen.reply_keys.iter();
        let replies = replies.map(|(id, rest, _)| ("reply", (*id, rest.clone())));
        seen.names.iter().cloned().chain(replies).collect()
    })
}

/// Over datagrams every kind of message that names a key names it whole, and no key is declared: to a
/// router, a peer and a client that announced no dictionary or another, from a client and from a
/// peer. The CONTROLs are the same messages to a peer of the same dictionary, each by its list, and
/// each kind is counted, so none is left out. Turned red, a line for each kind, by a kind that names
/// its key as the session does or by an id of the dictionary (`LinkKeys::goes_whole`).
#[test]
fn every_kind_of_message_over_datagrams_names_its_key_whole_to_a_peer_that_holds_no_list_of_ours() {
    let another = || KeyIds::new([(41, "lab/else"), (7, "lab/rig")]).expect("a valid dictionary");
    let mut kinds = std::collections::BTreeSet::from([
        "interest",
        "put",
        "query",
        "queryable",
        "reply",
        "subscriber",
        "token",
    ]);
    if retractions_name() {
        kinds.extend(["no subscriber", "no queryable", "no token"]);
    }
    let nodes = [
        (WhatAmI::Peer, WhatAmI::Router),
        (WhatAmI::Client, WhatAmI::Router),
        (WhatAmI::Peer, WhatAmI::Peer),
        (WhatAmI::Client, WhatAmI::Peer),
        (WhatAmI::Peer, WhatAmI::Client),
    ];
    let over = Over::Datagrams;
    each_seed(|seed| {
        let mut leaks = std::collections::BTreeSet::new();
        for (nodes, says) in nodes
            .map(|nodes| [None, Some(another()), Some(dictionary())].map(|says| (nodes, says)))
            .concat()
        {
            let same = nodes.1 != WhatAmI::Router && says == Some(dictionary());
            for (key, by_id) in KEYS.into_iter().zip(by_dictionary()) {
                let sim = || {
                    let sim = Sim::new(seed);
                    if let Some(ids) = says.clone() {
                        sim.stand_ins_hold(ids);
                    }
                    sim
                };
                let named = if same { by_id } else { whole(key) };
                let sent = [
                    entities_naming(&sim(), over, nodes, key, Shows::Nothing),
                    asks_naming(&sim(), over, nodes, key, Shows::Nothing),
                    answers_naming(&sim(), over, nodes, key, Shows::Nothing),
                ]
                .concat();
                let of: std::collections::BTreeSet<_> =
                    sent.iter().map(|(kind, _)| *kind).collect();
                // A peer asks a client no Interest: it is the client that asks.
                let unasked = (nodes == (WhatAmI::Peer, WhatAmI::Client)).then_some("interest");
                for missing in kinds.difference(&of).filter(|kind| Some(**kind) != unasked) {
                    leaks.insert(format!("{nodes:?} {says:?}: no {missing}"));
                }
                for (kind, by) in sent {
                    // The peer asked on the whole key, which its reply says again.
                    let asked = kind == "reply" && by == whole(key);
                    if by != named && !asked {
                        leaks.insert(format!("{nodes:?} {says:?}: a {kind} on {key} by {by:?}"));
                    }
                }
            }
        }
        let leaks: Vec<_> = leaks.into_iter().collect();
        assert!(leaks.is_empty(), "seed {seed:#x}:\n{}", leaks.join("\n"));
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
            let (peer, engine) = beside(&sim, Over::Stream, WhatAmI::Peer, role);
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

/// Under `shared`, a datagram lost to a peer that holds no dictionary of the session's costs it the
/// message it carried and no other, whatever its role: a key the program declared is named whole in
/// each message after it, which the peer reads on it. The peers are one that announced no dictionary,
/// one that announced another, and a router of each; the puts are the program's own by its declaration
/// and a publisher's, whose filter keeps how the last went. The CONTROL is the `declared` form, upstream's: the
/// datagram lost there is the key's declaration, and the peer reads no put by its id. Turned red by a
/// key declared over datagrams under `shared` (`LinkKeys::goes_whole`).
#[cfg(feature = "udp-listen")]
#[test]
fn a_datagram_lost_to_a_peer_costs_the_one_message_it_carried() {
    let forms = [KeyWireForm::Shared, KeyWireForm::Declared];
    let roles = [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client];
    each_seed(|seed| {
        let cases = roles.map(|role| forms.map(|form| [false, true].map(|of| (role, form, of))));
        let puts = [false, true].map(|kept| KEYS.map(|key| (key, kept)));
        for (role, form, announces) in cases.concat().concat() {
            for (key, kept) in puts.concat() {
                let what = format!(
                    "{key} to a {role:?} under {form:?}, {announces}, kept: {kept} ({seed:#x})"
                );
                let sim = Sim::new(seed);
                if announces {
                    let another = KeyIds::new([(41, "lab/else")]).expect("a valid dictionary");
                    sim.stand_ins_hold(another);
                }
                let peer = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, role, CatchAll::None);
                let mut policy = SessionPolicy::defaults();
                policy
                    .select_key_wire_form(form)
                    .expect("a host build allows every value of the key-wire form");
                let engine = dials_under(&sim, WhatAmI::Peer, sim.config(), policy);
                peer.send(Command::DeclareSubscriber(1, "lab/**"));
                sim.rest(&engine);
                let declared = form == KeyWireForm::Declared;
                if declared {
                    sim.lose_datagram(0);
                }
                let (held, id) = own_declaration(&engine, key);
                let named = WireKey::aliased(id, None);
                let filter = kept.then(|| {
                    let (plane, remote) = (FilterPlane::Subscribers, Locality::Remote);
                    engine
                        .declare_write_filter(plane, key, &named, None, remote, None)
                        .expect("a row is free")
                        .id
                });
                sim.rest(&engine);
                if !declared {
                    sim.lose_datagram(0);
                }
                let remote = PublishOptions::put().with_locality(Locality::Remote);
                let plain = PublishOptions::put()
                    .plain_put_params()
                    .expect("a plain put");
                for _ in 0..3 {
                    match filter {
                        Some(filter) => assert!(matches!(
                            engine.put_plain_filtered(filter, b"value", &plain),
                            FilteredPut::Sent(Ok(_))
                        )),
                        None => engine
                            .publish_on_wire_all(key, &named, b"value", &remote)
                            .map(drop)
                            .expect("a put the link carries"),
                    }
                    sim.rest(&engine);
                }
                let sent = peer.seen(|seen| seen.names.clone());
                let told = sent.iter().any(|(kind, _)| *kind == "key");
                assert!(!told, "{what}: {sent:?}");
                let mut read = read_by(false, &sent);
                read.retain(|(kind, _)| *kind == "put");
                let expected = match declared {
                    true => vec![("put", None); 3],
                    false => vec![("put", Some(key.to_owned())); 2],
                };
                assert_eq!(read, expected, "{what}: what came after the lost one");
                held.release(&*engine);
            }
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
/// to so. The first of them shows that the peer holds the dictionary, over datagrams too, where none
/// was lost before it. Once the peer declares another key under an id of the
/// dictionary a query it asks by an id it did not declare is asked of nobody, and is ended by its Final
/// alone over a stream, whose peer never declared it, and by an Err before it over datagrams, which
/// may have lost the declaration; the reply to one by the whole key names it whole. Turned red by a
/// request of a silent peer read with no dictionary (`LinkKeys::reads_by_ids`), or by a reply that mirrors an id of such a peer's own
/// (`LinkKeys::note_request`).
#[test]
fn a_vouched_peers_query_is_read_and_answered_by_the_dictionary() {
    each_seed(|seed| {
        let cases = ROLES.map(|role| APART.map(|apart| OVER.map(|over| (role, apart, over))));
        for (role, apart, over) in cases.concat().concat() {
            let sim = Sim::new(seed);
            let (peer, engine) = beside(&sim, over, WhatAmI::Peer, role);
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
            let (heard, replied) = match (apart, over) {
                (false, _) => (
                    &KEYS[..],
                    vec![
                        (41, None, false),
                        (40, Some("/gamma".to_owned()), false),
                        mark,
                    ],
                ),
                (true, Over::Stream) => (&KEYS[2..], vec![mark]),
                // An Err names no key.
                (true, Over::Datagrams) => {
                    (&KEYS[2..], vec![(0, None, true), (0, None, true), mark])
                }
            };
            let what = format!("a {role:?} over {over:?}, apart: {apart} (seed {seed:#x})");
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
    over: Over,
    role: WhatAmI,
    declared: &[(ExprId, &'static str)],
) -> (Vec<String>, Vec<String>) {
    let sim = Sim::new(seed);
    let (peer, engine) = beside(&sim, over, WhatAmI::Peer, role);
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
        let roles = [WhatAmI::Peer, WhatAmI::Client, WhatAmI::Router];
        for (role, over) in roles.map(|role| OVER.map(|over| (role, over))).concat() {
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
                let what =
                    format!("a {role:?} over {over:?} that declared {declared:?} ({seed:#x})");
                let (told, heard) = heard_of(seed, over, role, declared);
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
    over: Over,
    role: WhatAmI,
    announces: bool,
    apart: bool,
) -> (Vec<u64>, Vec<u64>, Vec<ExprId>) {
    let sim = Sim::new(seed);
    if announces {
        sim.stand_ins_hold(dictionary());
    }
    let (peer, engine) = beside(&sim, over, WhatAmI::Peer, role);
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
/// link stands; over datagrams it is declared none. The CONTROL is the peer that announces the same
/// dictionary, which is told the two keys outside it and that they went, over a stream alone. Turned red by a
/// key outside the dictionary told a silent peer (`LinkKeys::keys_told`), or by a retraction of one it
/// was not told.
#[test]
fn a_vouched_peer_is_told_no_key_expression_but_the_entries_it_is_named_keys_by() {
    each_seed(|seed| {
        for (role, over) in ROLES.map(|role| OVER.map(|over| (role, over))).concat() {
            for apart in APART {
                let (told, gone, _) = numbers_told(seed, over, role, false, apart);
                let what = format!("a {role:?} over {over:?}, apart: {apart} (seed {seed:#x})");
                let entries = match over {
                    Over::Stream => vec![40, 41],
                    Over::Datagrams => Vec::new(),
                };
                assert_eq!((told, gone), (entries, Vec::new()), "{what}");
            }
            let (told, gone, ids) = numbers_told(seed, over, role, true, false);
            let outside: Vec<_> = match over {
                Over::Stream => ids[..2].iter().map(|id| u64::from(*id)).collect(),
                Over::Datagrams => Vec::new(),
            };
            assert_eq!((&told, &gone), (&outside, &outside), "CONTROL: a {role:?}");
        }
    });
}

/// A put through a publisher's filter, which keeps how its last put was written, names its key by
/// the dictionary to a vouched peer, the entry declared once before the first, and goes on so past
/// the peer's declaration of another key under an id of the dictionary: the entry is the session's
/// own number to that peer. Over datagrams it names each key whole. Turned red by a put
/// kept before its entry was told (`SessionLinkActions::known_on_link`).
#[test]
fn a_put_kept_for_a_vouched_peer_names_an_entry_declared_once_before_it() {
    each_seed(|seed| {
        for (role, over) in ROLES.map(|role| OVER.map(|over| (role, over))).concat() {
            let sim = Sim::new(seed);
            let (peer, engine) = beside(&sim, over, WhatAmI::Peer, role);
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
                let named = to_a_silent_peer(over);
                let entries = named.iter().filter(|(_, entry)| entry.is_some()).count();
                let named = named.map(|(named, _)| named);
                assert_eq!(puts(), thrice(named), "{over:?} (seed {seed:#x})");
                let sent = peer.seen(|seen| seen.names.clone());
                let told = sent.iter().filter(|(kind, _)| *kind == "key");
                assert_eq!(told.count(), entries, "{over:?} (seed {seed:#x})");
                let read = read_by(false, &sent);
                assert!(read.iter().all(|(_, key)| key.is_some()), "seed {seed:#x}");
            }
            for held in held {
                held.release(&*engine);
            }
        }
    });
}

/// A key as the stand-in names it to the session: an id of the dictionary, of the session's space
/// (`ours`, `M=0`) or of the stand-in's own, in the storage the message it goes in holds.
fn by_number<S: wz_codecs::wireexpr::WireexprStorage>(
    ours: bool,
    id: ExprId,
) -> wz_codecs::wireexpr::WireexprOwnedVariant<S> {
    use wz_codecs::wireexpr::WireexprOwnedVariant;
    use wz_codecs::wireexpr_local::WireexprLocalOwned;
    use wz_codecs::wireexpr_nonlocal::WireexprNonlocalOwned;
    match ours {
        true => WireexprOwnedVariant::WireexprNonlocal(WireexprNonlocalOwned {
            id,
            ..Default::default()
        }),
        false => WireexprOwnedVariant::WireexprLocal(WireexprLocalOwned {
            id,
            ..Default::default()
        }),
    }
}

/// Whether the build lets a session answer its peer's Interests (`interest-answer`).
fn answers_interests() -> bool {
    <InterestAnswer as PolicyValue>::DOMAIN.contains(InterestAnswer::On)
}

/// What a peer did before it named keys by the ids of the dictionary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Before {
    Nothing,
    /// It declared another key under an id of the dictionary.
    DeclaredAKey,
    /// It declared a subscriber, a queryable and a token by an id of the dictionary, and no key.
    DeclaredByNumber,
    /// It declared a subscriber on a key of the dictionary in full.
    DeclaredInFull,
    /// Something it sent reliably did not come: a datagram of its was lost, or a frame of its on a
    /// stream is numbered past the one that was next.
    Lost,
}

/// A declaration by an id of the dictionary, the first word that shows that its peer holds it, moves what
/// the session reads off its tables though it is kept by nobody: the hold it is read under ends as one
/// that wrote, whichever kind it is and whether or not it answers an Interest. Turned red by a showing
/// left out of what the declaration moved (`RecordsLent::hear_number`), which the end of a hold let go
/// of as a read refuses.
#[test]
fn a_declaration_that_shows_the_dictionary_is_no_read() {
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core_test_support as fx;
    each_seed(|seed| {
        for (declare, kind) in [
            (fx::declare(fx::decl_subscriber(21, 41, None)), "subscriber"),
            (fx::declare(fx::decl_queryable(22, 41, None)), "queryable"),
            (fx::declare(fx::decl_token(23, 41, None)), "token"),
        ] {
            for unasked in [true, false] {
                let sim = Sim::new(seed);
                let role = WhatAmI::Peer;
                let peer =
                    sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, role, CatchAll::None);
                let config = sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]);
                let engine = dials_under(&sim, role, config, SessionPolicy::defaults());
                peer.send(Command::Silence);
                let heard = Arc::new(Mutex::new(Vec::new()));
                let into = Arc::clone(&heard);
                let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.keyexpr.to_owned());
                });
                let ask = ListenerAsk::subscriber(Locality::Any, sink);
                engine
                    .declare_entity_on_wire("lab/**", WireKey::literal(), None, ask)
                    .expect("a row is free");
                let says = |message| {
                    peer.send(Command::Say(Box::new(message)));
                    sim.rest(&engine);
                };
                let declare = match unasked {
                    true => declare.clone(),
                    false => fx::answering(declare.clone(), 0),
                };
                says(NetworkMessage::Declare(Box::new(fx::stamped(declare))));
                let mut push = wz_session_core::push_build::build_push_aliased(41, None, b"value")
                    .expect("a put by an id");
                push.keyexpr.body = by_number(false, 41);
                says(NetworkMessage::Push(Box::new(push)));
                let heard = heard.lock().unwrap();
                assert_eq!(heard[..], [KEYS[0]], "{kind}, {unasked} (seed {seed:#x})");
            }
        }
    });
}

/// What the session heard of the key of the dictionary's id 41, `lab/rig/alpha`, from a peer whose
/// messages of every kind name it by that id, of the session's space or of the peer's own: each
/// kind it read, with the key where the program is handed one. The peer announces the dictionary
/// `holds`, and did `before` first. The link is `over` the one or the other, and the
/// session names its keys under `policy`. Each message it named no key by it counted, but the
/// Interest, and the link's log said so.
fn heard_by_number(
    seed: u64,
    (over, mut policy): (Over, SessionPolicy),
    holds: Option<KeyIds>,
    before: Before,
    ours: bool,
) -> Vec<(&'static str, String)> {
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core_test_support as fx;
    const KEY: &str = KEYS[0];
    let sim = Sim::new(seed);
    if let Some(ids) = holds {
        sim.stand_ins_hold(ids);
    }
    if answers_interests() {
        policy
            .select_interest_answer(InterestAnswer::On)
            .expect("a value of the build's domain");
    }
    let (at, role) = (STAND_IN_AT, WhatAmI::Peer);
    let (peer, config) = match over {
        Over::Stream => (
            sim.tcp_stand_in_announcing(at, ROUTER_ZID, role, CatchAll::None),
            sim.config().dial(vec![format!("tcp/{at}")]),
        ),
        Over::Datagrams => (
            sim.stand_in_announcing(at, ROUTER_ZID, role, CatchAll::None),
            sim.config(),
        ),
    };
    let engine = dials_under(&sim, role, config, policy);
    warnings::keep();
    drop(warnings::take());
    match before {
        Before::Nothing | Before::DeclaredByNumber => {}
        Before::DeclaredAKey => numbers_its_own(&sim, &engine, &peer),
        Before::DeclaredInFull => {
            let whole = fx::decl_subscriber(21, 0, Some("lab/q"));
            let whole = fx::stamped(fx::declare(whole));
            let whole = NetworkMessage::Declare(Box::new(whole));
            peer.send(Command::Say(Box::new(whole)));
            sim.rest(&engine);
        }
        Before::Lost if over == Over::Stream => peer.send(Command::SkipReliable),
        Before::Lost => {
            #[cfg(feature = "udp-listen")]
            sim.lose_datagram(0);
            peer.send(Command::DeclareKeyexpr(90, "lab/lost"));
            sim.rest(&engine);
        }
    }
    peer.send(Command::MuteInterests);
    peer.send(Command::Silence);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = |kind: &'static str| {
        let into = Arc::clone(&heard);
        // A reply whose key reads as nothing is handed with none.
        move |key: &str| {
            if !key.is_empty() {
                into.lock().unwrap().push((kind, key.to_owned()));
            }
        }
    };
    let says = |message| {
        peer.send(Command::Say(Box::new(message)));
        sim.rest(&engine);
    };
    let declares = |declare| says(NetworkMessage::Declare(Box::new(fx::stamped(declare))));
    if before == Before::DeclaredByNumber {
        // As in answer to no Interest at all.
        for declare in [
            fx::declare(fx::decl_subscriber(21, 43, None)),
            fx::declare(fx::decl_queryable(22, 43, None)),
            fx::declare(fx::decl_token(23, 43, None)),
            fx::declare(fx::decl_final()),
        ] {
            declares(fx::answering(declare, 0));
        }
    }

    let planes = [
        (FilterPlane::Subscribers, "subscriber"),
        (
            FilterPlane::Queryables {
                complete_required: false,
            },
            "queryable",
        ),
    ];
    for (plane, kind) in planes {
        // One on the key and one beside it: a declaration whose key reads as nothing opens both.
        let filters = [KEY, "lab/beside"].map(|key| {
            engine
                .declare_write_filter(
                    plane,
                    key,
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id
        });
        let matches = || filters.map(|filter| !engine.write_filter_active(filter));
        assert_eq!(matches(), [false; 2], "CONTROL: no {kind} yet");
        declares(match (kind, ours) {
            ("subscriber", true) => fx::declare(fx::decl_subscriber_nonlocal(1, 41, None)),
            ("subscriber", false) => fx::declare(fx::decl_subscriber(1, 41, None)),
            (_, true) => fx::declare(fx::decl_queryable_nonlocal(1, 41, None)),
            (_, false) => fx::declare(fx::decl_queryable(1, 41, None)),
        });
        if matches() == [true, false] {
            hears(kind)(KEY);
        }
    }

    let gets = |of: GetOf<'_>, kind| {
        let hear = hears(kind);
        engine
            .issue_get(
                &GetOrder::plain(KEY, &WireKey::literal(), of),
                None,
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| hear(reply.keyexpr)),
            )
            .expect("a get the session issues")
    };
    assert_eq!(gets(GetOf::Query(remote_get().ask()), "reply"), 1);
    sim.rest(&engine);
    let rid = peer.seen(|seen| *seen.request_ids.last().expect("the query"));
    let key = wz_session_core::wire_key::WireKey::from_parts(41, None).expect("an id");
    let mut reply = wz_session_core::response_build::build_response_reply(rid, key, b"answer")
        .expect("a reply of a few bytes");
    reply.keyexpr.body = by_number(ours, 41);
    says(NetworkMessage::Response(Box::new(reply)));
    peer.send(Command::EndReplies(rid));
    sim.rest(&engine);

    assert_eq!(gets(GetOf::tokens(5_000), "token of a get"), 1);
    sim.rest(&engine);
    let interest = peer.seen(|seen| *seen.interest_ids.last().expect("the tokens' Interest"));
    let token = |id| match ours {
        true => fx::declare(fx::decl_token_nonlocal(id, 41, None)),
        false => fx::declare(fx::decl_token(id, 41, None)),
    };
    declares(fx::answering(token(6), interest));
    declares(fx::answering(fx::declare(fx::decl_final()), interest));

    let hear = hears("token");
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| hear(sample.keyexpr));
    let hear = hears("push");
    let subscriber = SubscriberSink::shared(move |sample: &SampleRef<'_>| hear(sample.keyexpr));
    let hear = hears("request");
    let queryable = answering(&engine, move |query, _| hear(query.keyexpr));
    for ask in [
        ListenerAsk::liveliness_subscriber(false, sink),
        ListenerAsk::subscriber(Locality::Any, subscriber),
        ListenerAsk::queryable(Locality::Any, false, false, queryable),
    ] {
        engine
            .declare_entity_on_wire("lab/**", WireKey::literal(), None, ask)
            .expect("a row is free");
    }
    declares(token(7));
    let mut push = wz_session_core::push_build::build_push_aliased(41, None, b"value")
        .expect("a put by an id");
    push.keyexpr.body = by_number(ours, 41);
    says(NetworkMessage::Push(Box::new(push)));
    let mut request =
        wz_session_core::request_build::build_request_query(9, key).expect("a query by an id");
    request.keyexpr.body = by_number(ours, 41);
    says(NetworkMessage::Request(Box::new(request)));

    // The tokens, as the entities of a peer's own Interest are told to it unasked.
    let mut heard = heard.lock().unwrap().clone();
    // Every kind but the last names its key once.
    let unread = KINDS.len() - 1 - heard.len();
    #[cfg(feature = "session-counts")]
    {
        let counts = SessionApi::session_counts(&*engine).expect("the session is open");
        assert_eq!(counts.unread_key_dropped, unread as u64, "{before:?}");
    }
    let told = warnings::take();
    let told = told.iter().filter(|line| line.contains("of number 41"));
    let told = told.count() != 0;
    assert_eq!(
        told,
        unread != 0 && wz_session_core::dropped::DroppedLog::WRITES,
        "{before:?}"
    );
    let of_program = ListenerAsk::token(());
    engine
        .declare_entity_on_wire(KEY, WireKey::literal(), None, of_program)
        .expect("a row is free");
    sim.rest(&engine);
    let told = || {
        peer.seen(|seen| {
            let named = seen.names.iter();
            named.filter(|(kind, _)| *kind == "token").count()
        })
    };
    let before = told();
    let mut asks = wz_session_core::interest_build::build_interest_liveliness_get(9, 41, None)
        .expect("an Interest by an id");
    let Some(wz_codecs::interest::InterestHeaderCOrF::C { body }) = &mut asks.header_c_or_f else {
        panic!("an Interest of what is declared now");
    };
    body.keyexpr = Some(wz_codecs::wireexpr::WireexprOwned {
        body: by_number(ours, 41),
    })
    .into();
    says(NetworkMessage::Interest(asks));
    if told() > before {
        heard.push(("interest", KEY.to_owned()));
    }
    heard
}

/// The kinds a message of a peer's names a key in, in the order [`heard_by_number`] says them; the
/// last a session reads where it answers Interests.
const KINDS: [&str; 8] = [
    "subscriber",
    "queryable",
    "reply",
    "token of a get",
    "token",
    "push",
    "request",
    "interest",
];

/// Those of [`KINDS`] that declare, or ask for declarations.
const DECLARING: [&str; 5] = [
    "subscriber",
    "queryable",
    "token of a get",
    "token",
    "interest",
];

/// An id of the session's own space is the session's own word for its key, so a message of any kind
/// that names one of the dictionary's by it is read on that key whatever the peer is: one that
/// announced no dictionary, before and after it declares another key under an id of it or an entity on a
/// key of it in full, one of the same dictionary and one of another. An id of the peer's space is read in the dictionary only
/// where the peer is taken to hold it, which one that announced none shows by the first it names a key
/// by; where a datagram of such a peer was lost before that, it is in what declares or asks for
/// declarations alone, as the declaration of the id a value names may be the one lost. Turned red by a
/// number that shows the dictionary past a loss (`LinkKeys::miss`), by a link that reads no id once its peer numbers
/// its own keys (`LinkKeys::dictionary_read`), or by one that reads the peer's then too
/// (`PeerHalf::reads_dictionary`).
#[test]
fn an_id_of_the_sessions_own_space_is_read_whatever_its_peer_numbers() {
    let another = || KeyIds::new([(41, "lab/else"), (7, "lab/rig")]).expect("a valid dictionary");
    each_seed(|seed| {
        for (holds, before, theirs) in [
            (None, Before::Nothing, &KINDS[..]),
            (None, Before::DeclaredByNumber, &KINDS),
            (None, Before::DeclaredInFull, &[]),
            (None, Before::Lost, &DECLARING),
            (None, Before::DeclaredAKey, &[]),
            (Some(dictionary()), Before::Nothing, &KINDS),
            (Some(dictionary()), Before::Lost, &KINDS),
            (Some(another()), Before::Nothing, &[]),
        ] {
            if before == Before::Lost && !cfg!(feature = "udp-listen") {
                continue;
            }
            for ours in [true, false] {
                let link = (Over::Datagrams, shared_policy());
                let heard = heard_by_number(seed, link, holds.clone(), before, ours);
                let read = if ours { &KINDS[..] } else { theirs };
                let expected: Vec<_> = read
                    .iter()
                    .filter(|kind| answers_interests() || **kind != "interest")
                    .map(|kind| (*kind, KEYS[0].to_owned()))
                    .collect();
                let what = format!("{before:?}, ours: {ours} (seed {seed:#x})");
                assert_eq!(heard, expected, "{what}, holds {}", holds.is_some());
            }
        }
    });
}

/// A session that was handed the dictionary and states no form of its keys hears a peer that announced
/// none by the numbers of it, in a message of every kind and over either kind of link: how a node names
/// what it sends says nothing of how it reads. A number the peer may have declared as a key of its own
/// names nothing: of one that declared another key under an id of the dictionary, and of one that left
/// out a number of its reliable messages before it named any, whatever carries them. Turned red by a
/// reading that asks for the form (`LinkKeys::may_hold`), or by one that goes on past the declaration or
/// the loss (`LinkKeys::dictionary_read`, `LinkKeys::miss`).
#[test]
fn a_session_that_states_no_form_reads_a_peer_by_the_dictionary_it_holds() {
    each_seed(|seed| {
        for (over, before, read) in [
            (Over::Stream, Before::Nothing, &KINDS[..]),
            (Over::Stream, Before::DeclaredByNumber, &KINDS),
            (Over::Stream, Before::DeclaredInFull, &KINDS),
            (Over::Stream, Before::DeclaredAKey, &[]),
            (Over::Stream, Before::Lost, &[]),
            (Over::Datagrams, Before::Nothing, &KINDS),
            (Over::Datagrams, Before::DeclaredByNumber, &KINDS),
            (Over::Datagrams, Before::DeclaredInFull, &KINDS),
            (Over::Datagrams, Before::DeclaredAKey, &[]),
            (Over::Datagrams, Before::Lost, &[]),
        ] {
            let datagram = (over, before) == (Over::Datagrams, Before::Lost);
            if datagram && !cfg!(feature = "udp-listen") {
                continue;
            }
            let link = (over, SessionPolicy::defaults());
            let heard = heard_by_number(seed, link, None, before, false);
            let expected: Vec<_> = read
                .iter()
                .filter(|kind| answers_interests() || **kind != "interest")
                .map(|kind| (*kind, KEYS[0].to_owned()))
                .collect();
            let what = format!("{over:?}, {before:?} (seed {seed:#x})");
            assert_eq!(heard, expected, "{what}");
        }
    });
}

/// A number of its reliable messages that a peer left out is a loss over a stream as over datagrams: it
/// may have declared a key of its own by it, so a put by an id it was not heard to declare names no key
/// of the dictionary from there on. It names one still where the deployment said that the peer holds the
/// dictionary, by the link's form or by its zid, and where a number showed it before the loss. The
/// CONTROLs are the put with no number left out, and the literal ones around it. Turned red by a loss
/// counted over a link of datagrams alone, or against the deployment's word (`LinkKeys::miss`).
#[test]
fn a_number_left_out_on_a_stream_leaves_a_silent_peers_ids_unread() {
    const NAMED: &str = "lab/rig/alpha";
    const BEFORE: &str = "lab/before";
    const AFTER: &str = "lab/mark";
    each_seed(|seed| {
        for (policy, shows, left_out, named) in [
            (SessionPolicy::defaults(), Shows::Nothing, false, true),
            (SessionPolicy::defaults(), Shows::Nothing, true, false),
            (SessionPolicy::defaults(), Shows::Number, true, true),
            #[cfg(feature = "group-key-form")]
            (SessionPolicy::defaults(), Shows::Stated, true, true),
            (shared_policy(), Shows::Nothing, true, true),
        ] {
            let what = format!(
                "{:?}, {shows:?}, left out: {left_out} (seed {seed:#x})",
                policy.key_wire_form()
            );
            let sim = Sim::new(seed);
            let roles = (WhatAmI::Peer, WhatAmI::Peer);
            let (peer, engine) = beside_one(&sim, Over::Stream, roles, policy, shows);
            let heard = Arc::new(Mutex::new(Vec::new()));
            let into = Arc::clone(&heard);
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().push(sample.keyexpr.to_owned());
            });
            let ask = ListenerAsk::subscriber(Locality::Any, sink);
            engine
                .declare_entity_on_wire("lab/**", WireKey::literal(), None, ask)
                .expect("a row is free");
            peer.push(BEFORE, b"before");
            if left_out {
                peer.send(Command::SkipReliable);
            }
            peer.send(Command::PushById(41, None, b"by a number"));
            peer.push(AFTER, b"after");
            sim.rest(&engine);
            let expected: &[&str] = match named {
                true => &[BEFORE, NAMED, AFTER],
                false => &[BEFORE, AFTER],
            };
            assert_eq!(*heard.lock().unwrap(), expected, "{what}");
        }
    });
}
