// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions that hold one dictionary of key ids name a key by its id with no declaration
//! first: a put, a subscriber's declaration and a get, each by an id the other end was never
//! declared, reach that end over a stream of the simulated world (`tests::sim`). The CONTROL of
//! the put and of the declaration is the same id sent to a session that holds no dictionary, which
//! drops it as upstream does. Every test runs under each seed of its list: each session is handed
//! to the world and stepped by its turns, or, facing the world's stand-in, read on the test's
//! thread. The ids and keys are synthetic.

use std::sync::{Arc, Mutex};

#[cfg(feature = "push")]
use wz_capi_port::FilteredPut;
use wz_capi_port::{FilterPlane, ReplyCallback, SessionApi, SubscriberSink, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::limit_binding::Quota;
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{KeyWireForm, RetractionNaming, SessionPolicy};
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::session_tables::own_key::RowAsk;
use wz_session_core::session_tables::{KeyexprRef, ListenerAsk};
use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};
use wz_session_core::sink::SampleRef;
use wz_session_core::wire_id::ExprId;
use wz_session_core::WhatAmI;

use super::get::remote_get;
use super::listen::host;
use super::sim::{each_seed, HandedSession, IpEngine, Sim, SESSION_HOST, STAND_IN_AT};
#[cfg(feature = "push")]
use super::DoorPut;
use super::{client_config, config_zid, shared_dictionary_policy, CatchAll, Command, ROUTER_ZID};
use crate::EngineHold;
#[cfg(all(feature = "push", wz_prepared_puts))]
use crate::InitialFinal;
use crate::{CoopConfig, KeyWireFormRefused, OpenError, OpenKeyIds};

/// The dictionary both ends hold: a key, a key below it, and a prefix a get names a key under.
fn dictionary() -> KeyIds {
    KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha"), (43, "lab/q")])
        .expect("a valid dictionary")
}

/// The defaults, with `form` as the key-wire form.
fn policy_of(form: KeyWireForm) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_key_wire_form(form)
        .expect("a host build allows every value of the key-wire form");
    policy
}

/// The session `config` opens on the session's host of `sim`, holding `ids` under `policy`.
fn open_keyed(
    sim: &Sim,
    config: crate::tests::Stated,
    ids: Option<KeyIds>,
    policy: SessionPolicy,
) -> Result<EngineHold<IpEngine>, OpenError> {
    sim.open_ip_keyed(
        SESSION_HOST,
        config,
        policy,
        ids.map_or_else(OpenKeyIds::none, OpenKeyIds::shared),
    )
}

/// The endpoint every listener here is configured with: a `tcp/` port the world's stack picks on
/// the session's host. A link it takes is the one a form stated for this text names.
fn listen_at() -> String {
    format!("tcp/{SESSION_HOST}:0")
}

/// A peer listening on [`listen_at`], holding `ids`, handed to the world, with the endpoint it
/// is bound to.
fn listener(sim: &Sim, ids: Option<KeyIds>, form: KeyWireForm) -> (HandedSession, String) {
    listener_with(
        sim,
        ids.map_or_else(OpenKeyIds::none, OpenKeyIds::shared),
        form,
    )
}

/// [`listener`] opened with `key_ids`, which may state the form of its endpoint apart.
fn listener_with(sim: &Sim, key_ids: OpenKeyIds, form: KeyWireForm) -> (HandedSession, String) {
    listener_under(sim, key_ids, policy_of(form))
}

/// [`listener`] opened with `key_ids` under `policy`.
fn listener_under(
    sim: &Sim,
    key_ids: OpenKeyIds,
    policy: SessionPolicy,
) -> (HandedSession, String) {
    let engine = sim
        .open_ip_keyed(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xa1),
                    ..config
                })
                .listen(vec![listen_at()]),
            policy,
            key_ids,
        )
        .expect("the listener opens");
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    (sim.hand(engine), endpoint)
}

/// A client on the host `10.0.0.3` that dials `endpoint` holding the dictionary, under `shared`,
/// handed to the world once its face is up at `listener`.
fn dialler(sim: &Sim, listener: &HandedSession, endpoint: &str) -> HandedSession {
    dialler_with(
        sim,
        listener,
        endpoint,
        OpenKeyIds::shared(dictionary()),
        KeyWireForm::Shared,
    )
}

/// [`dialler`] opened with `key_ids` under `form`.
fn dialler_with(
    sim: &Sim,
    listener: &HandedSession,
    endpoint: &str,
    key_ids: OpenKeyIds,
    form: KeyWireForm,
) -> HandedSession {
    let client = sim.hand(
        sim.open_ip_keyed(
            host(3),
            client_config()
                .with(|config| CoopConfig {
                    zid: config_zid(0xc1),
                    ..config
                })
                .dial(vec![endpoint.to_owned()]),
            policy_of(form),
            key_ids,
        )
        .expect("the client opens"),
    );
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    client
}

/// A subscriber of `engine` on `pattern`, declared as `wire` names it, and the keys it hears.
fn hear(engine: &IpEngine, pattern: &str, wire: WireKey) -> Arc<Mutex<Vec<String>>> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            pattern,
            wire,
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                let into = into.clone();
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.keyexpr.to_owned());
                })
            }),
        )
        .expect("a session with ids left declares");
    heard
}

fn remote() -> PublishOptions<'static> {
    PublishOptions::put().with_locality(Locality::Remote)
}

#[test]
#[cfg(feature = "push")]
fn a_put_by_a_shared_id_reaches_a_session_that_holds_the_dictionary() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, Some(dictionary()), KeyWireForm::Shared);
        let heard = hear(&listener, "lab/**", WireKey::literal());
        let client = dialler(&sim, &listener, &endpoint);
        client
            .publish_on_wire_all(
                "lab/rig/alpha",
                &WireKey::aliased(41, None),
                b"one",
                &remote(),
            )
            .expect("a put the link carries");
        client
            .publish_on_wire_all(
                "lab/rig/gamma",
                &WireKey::aliased(40, Some("/gamma".to_owned())),
                b"two",
                &remote(),
            )
            .expect("a put the link carries");
        sim.turns_until("the listener to hear both puts", || {
            heard.lock().unwrap().len() == 2
        });
        assert_eq!(*heard.lock().unwrap(), ["lab/rig/alpha", "lab/rig/gamma"]);
    });
}

/// A put that names a key by the dictionary's id in the receiver's space, as a peer of one
/// dictionary may, is heard on a face the session took off its port. The CONTROL is the same put to
/// a session with no dictionary, which declared the id to nobody and hears the literal put after it
/// alone. Turned red by an id of the receiver's space read in the session's own declarations and
/// not in its dictionary.
#[test]
#[cfg(feature = "push")]
fn a_put_by_a_shared_id_of_the_receivers_space_is_heard_on_an_accepted_face() {
    each_seed(|seed| {
        for (ids, form, expected) in [
            (
                Some(dictionary()),
                KeyWireForm::Shared,
                &["lab/rig/alpha", "lab/mark"][..],
            ),
            (None, KeyWireForm::Declared, &["lab/mark"]),
        ] {
            let sim = Sim::new(seed);
            sim.stand_ins_hold(dictionary());
            let (listener, endpoint) = listener(&sim, ids, form);
            let heard = hear(&listener, "lab/**", WireKey::literal());
            let peer = stand_in_client(&sim, &listener, &endpoint, WhatAmI::Client);
            peer.send(Command::PushReceiverAlias(41, b"one"));
            peer.push("lab/mark", b"mark");
            sim.turns_until("the listener to hear the literal put", || {
                heard.lock().unwrap().iter().any(|key| key == "lab/mark")
            });
            assert_eq!(*heard.lock().unwrap(), expected);
        }
    });
}

/// An id its peer never declared names the dictionary's key where the peer's handshake announced
/// the same dictionary, whatever the link's form and the peer's role. Where it announced none, it
/// does so on a link of `shared` alone, by which the deployment vouches for a peer that does not
/// say what it holds: any other such peer numbers keys of its own and gives another key that id, so
/// one whose declaration was lost is not heard on a key it did not name. The CONTROL is the put on a
/// literal key after it, which every link hears. Turned red by a dictionary read of a peer nothing
/// vouches for, or not read of one that is vouched for or announced it, or by the peer's role
/// (`LinkKeys::reads_by_ids`), or by a face whose tables do not take the link's report
/// (`FaceRow::follow_link`).
#[test]
#[cfg(feature = "push")]
fn an_undeclared_id_names_the_dictionarys_key_where_the_peer_announced_it_or_is_vouched_for() {
    let forms = [
        KeyWireForm::Shared,
        KeyWireForm::Declared,
        KeyWireForm::Literal,
    ];
    let peers = [WhatAmI::Client, WhatAmI::Router]
        .map(|role| [(role, true), (role, false)])
        .concat();
    each_seed(|seed| {
        for (form, (role, announced)) in forms
            .into_iter()
            .flat_map(|form| peers.iter().map(move |peer| (form, *peer)))
        {
            let expected = match announced || form == KeyWireForm::Shared {
                true => &["lab/rig/alpha", "lab/mark"][..],
                false => &["lab/mark"],
            };
            let sim = Sim::new(seed);
            if announced {
                sim.stand_ins_hold(dictionary());
            }
            let (listener, endpoint) = listener(&sim, Some(dictionary()), form);
            let heard = hear(&listener, "lab/**", WireKey::literal());
            let peer = stand_in_client(&sim, &listener, &endpoint, role);
            peer.send(Command::PushById(41, None, b"undeclared"));
            peer.push("lab/mark", b"mark");
            sim.turns_until("the listener to hear the literal put", || {
                heard.lock().unwrap().iter().any(|key| key == "lab/mark")
            });
            assert_eq!(
                *heard.lock().unwrap(),
                expected,
                "a link under {form:?} to a {role:?}, announced: {announced} (seed {seed:#x})"
            );
        }
    });
}

/// The links' own lines a listener under `shared` wrote, and the keys it heard, of a peer of the
/// role `role` that announces no dictionary, declares `declared`, and puts by the dictionary's id
/// 41, which it declared or not, by its own id 90 and on a literal key.
#[cfg(feature = "push")]
fn heard_of_a_vouched_peer(
    seed: u64,
    role: WhatAmI,
    declared: &[(ExprId, &'static str)],
) -> (Vec<String>, Vec<String>) {
    use super::warnings;
    let sim = Sim::new(seed);
    let (listener, endpoint) = listener(&sim, Some(dictionary()), KeyWireForm::Shared);
    let heard = hear(&listener, "lab/**", WireKey::literal());
    let peer = stand_in_client(&sim, &listener, &endpoint, role);
    warnings::keep();
    drop(warnings::take_of_links());
    for &(id, key) in declared {
        peer.send(Command::DeclareKeyexpr(id, key));
    }
    peer.send(Command::PushById(41, None, b"by the dictionary's"));
    peer.send(Command::PushById(90, None, b"by its own"));
    peer.push("lab/mark", b"mark");
    sim.turns_until("the listener to hear the literal put", || {
        heard.lock().unwrap().iter().any(|key| key == "lab/mark")
    });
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
#[cfg(feature = "push")]
fn a_vouched_peer_is_read_by_the_dictionary_until_it_declares_another_key_under_an_id_of_it() {
    const DICTIONARYS: &str = "lab/rig/alpha";
    const OWN: &str = "lab/own";
    const MARK: &str = "lab/mark";
    each_seed(|seed| {
        for role in [WhatAmI::Client, WhatAmI::Router] {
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
                let (told, heard) = heard_of_a_vouched_peer(seed, role, declared);
                assert_eq!(heard, expected, "{what}");
                assert_eq!(told.len(), lines, "{told:?}, {what}");
                assert!(
                    told.iter().all(|line| line.contains("a key of its own")),
                    "{told:?}, {what}"
                );
            }
        }
    });
}

/// A link of `shared` to a peer that announces no dictionary names its keys as the deployment that
/// vouches for the peer says: a key of the dictionary by its id with no declaration ahead of it, one
/// below an entry by the entry and the rest, and one outside it whole, though the session numbered
/// it. Once the peer declares another key under an id of the dictionary every put goes whole, the
/// one through a filter that kept how its last put was written among them, as the peer was told no
/// key the ids name. Turned red by a link that names keys as `declared` to a silent peer
/// (`LinkKeys::form`), or by a put kept past the peer's declaration
/// (`ControlParts::read_key_declared` marking nothing written).
#[test]
#[cfg(feature = "push")]
fn a_vouched_peer_is_sent_the_dictionarys_ids_until_it_declares_another_key_under_one() {
    const KEYS: [&str; 3] = ["lab/rig/alpha", "lab/rig/gamma", "lab/mark"];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, Some(dictionary()), KeyWireForm::Shared);
        let peer = stand_in_client(&sim, &listener, &endpoint, WhatAmI::Client);
        peer.send(Command::DeclareSubscriber(1, "lab/**"));
        let held = KEYS.map(|key| {
            listener
                .acquire_keyexpr(key)
                .expect("a session with ids left declares")
        });
        let ids = [0, 1, 2].map(|at| crate::tests::held_mapping(&held[at]));
        let filters = [0, 1, 2].map(|at| {
            listener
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
        sim.turns_until("the peer's subscriber to open the filters", || {
            filters
                .iter()
                .all(|filter| !listener.write_filter_active(*filter))
        });
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        // Each key twice through its filter, the second as the first was kept, and once by its id.
        let puts = || {
            let before = peer.seen(|seen| seen.push_keys.len());
            for at in 0..KEYS.len() {
                for _ in 0..2 {
                    assert!(matches!(
                        listener.put_plain_filtered(filters[at], b"value", &params),
                        FilteredPut::Sent(Ok(_))
                    ));
                }
                listener
                    .publish_on_wire_all(
                        KEYS[at],
                        &WireKey::aliased(ids[at], None),
                        b"value",
                        &remote(),
                    )
                    .expect("a put the link carries");
            }
            sim.turns_until("the peer to be sent every put", || {
                peer.seen(|seen| seen.push_keys.len()) == before + 3 * KEYS.len()
            });
            peer.seen(|seen| seen.push_keys[before..].to_vec())
        };
        let thrice = |keys: [PutKey; 3]| keys.map(|key| [key.clone(), key.clone(), key]).concat();
        assert_eq!(
            puts(),
            thrice([
                (41, None),
                (40, Some("/gamma".to_owned())),
                put_whole("lab/mark")
            ]),
            "seed {seed:#x}"
        );
        let told = |id: ExprId| peer.seen(|seen| seen.keyexprs.contains(&u64::from(id)));
        assert_eq!(ids.map(told), [false, true, true], "only those outside it");
        peer.send(Command::DeclareKeyexpr(43, "lab/another"));
        sim.turns_to_rest();
        assert_eq!(puts(), thrice(KEYS.map(put_whole)), "seed {seed:#x}");
        assert!(!told(ids[0]), "no key of the dictionary is declared after");
        for held in held {
            held.release(&*listener);
        }
    });
}

/// What a client under `shared` writes on its link for a put of `value` on [`ASKED`] and one on a
/// key below an entry, each named by its text: the bytes past those of the handshake and what was
/// settled before, put by put. Its peer holds [`dictionary`] too.
#[cfg(feature = "push")]
fn written_for_two_puts(sim: &Sim) -> [Vec<u8>; 2] {
    let (listener, endpoint) = listener(sim, Some(dictionary()), KeyWireForm::Shared);
    let heard = hear(&listener, "lab/**", WireKey::literal());
    sim.record_writes_from(host(3));
    let client = dialler(sim, &listener, &endpoint);
    sim.turns_to_rest();
    let written = || sim.recorded_writes().concat();
    [ASKED, "lab/rig/gamma"].map(|key| {
        let (before, count) = (written().len(), heard.lock().unwrap().len());
        client
            .publish_on_wire_all(key, &WireKey::literal(), b"value", &remote())
            .expect("a put the link carries");
        sim.turns_until("the listener to hear the put", || {
            heard.lock().unwrap().len() > count
        });
        written().split_off(before)
    })
}

/// Between two nodes of one dictionary a put under `shared` is one frame of one message, its key
/// named by the dictionary's id, alone or with the rest of the key: nothing goes ahead of it, and
/// nothing of the key's text the id says goes with it. Turned red by a link that names keys as
/// `declared` to a peer that announced its dictionary (`LinkKeys::form`).
#[test]
#[cfg(feature = "push")]
fn a_put_between_two_nodes_of_one_dictionary_is_one_message_by_the_id() {
    /// A Push in the sender's space, whose key is an id alone, or an id and a rest.
    const BY_ID: u8 = 0x5d;
    const WITH_REST: u8 = 0x7d;
    const PUT: &[u8] = b"\x01\x05value";
    each_seed(|seed| {
        let [alone, below] = written_for_two_puts(&Sim::new(seed));
        let expected = [
            [&[BY_ID, 41][..], PUT].concat(),
            [&[WITH_REST, 40, 6][..], &b"/gamma"[..], PUT].concat(),
        ];
        for (written, push) in [alone, below].iter().zip(&expected) {
            // A stream frames each batch by its length in two bytes, and a Frame is its header and
            // its sequence number ahead of its messages.
            let [low, high, header, rest @ ..] = written.as_slice() else {
                panic!("a frame was written: {written:02x?} (seed {seed:#x})");
            };
            let batch = usize::from(u16::from_le_bytes([*low, *high]));
            assert_eq!(batch, written.len() - 2, "one batch: {written:02x?}");
            assert_eq!(header & 0x1f, 0x05, "a Frame: {written:02x?}");
            let sn = rest.iter().take_while(|byte| **byte & 0x80 != 0).count() + 1;
            assert_eq!(rest[sn..], push[..], "{written:02x?} (seed {seed:#x})");
        }
    });
}

/// The keys the listener under `listening` and the client under `dialling`, each holding its
/// dictionary, hear of each other's puts, each put on a key named by its text and then by the id
/// the putting node declared it under, and what the links' logs say.
#[cfg(feature = "push")]
fn heard_between(
    sim: &Sim,
    listening: (KeyIds, KeyWireForm),
    dialling: (KeyIds, KeyWireForm),
    puts: &[&str],
) -> ([Vec<String>; 2], Vec<String>) {
    use super::warnings;
    warnings::keep();
    drop(warnings::take_of_links());
    let (listener, endpoint) = listener(sim, Some(listening.0), listening.1);
    let client = dialler_with(
        sim,
        &listener,
        &endpoint,
        OpenKeyIds::shared(dialling.0),
        dialling.1,
    );
    let heard = [&listener, &client].map(|node| hear(node, "lab/**", WireKey::literal()));
    sim.turns_to_rest();
    for (node, heard_there) in [(&client, &heard[0]), (&listener, &heard[1])] {
        for key in puts {
            let held = node
                .acquire_keyexpr(key)
                .expect("a session with ids left declares");
            let id = crate::tests::held_mapping(&held);
            for wire in [WireKey::literal(), WireKey::aliased(id, None)] {
                node.publish_on_wire_all(key, &wire, b"value", &remote())
                    .expect("a put the link carries");
            }
            held.release(&**node);
        }
        node.publish_on_wire_all("lab/mark", &WireKey::literal(), b"mark", &remote())
            .expect("a put the link carries");
        sim.turns_until("the other node to hear the literal put", || {
            heard_there
                .lock()
                .unwrap()
                .iter()
                .any(|key| key == "lab/mark")
        });
    }
    let told = warnings::take_of_links();
    (heard.map(|heard| heard.lock().unwrap().clone()), told)
}

/// Two nodes under `shared` whose dictionaries differ, by one entry more on one or by one id that
/// names another key on each, hear each other's every put on the key it was put on: each reads off
/// the other's handshake that it holds another dictionary, and both name and read as `declared`
/// from there on, which each link's log says once. The CONTROL is the two of one dictionary, whose
/// logs say nothing. Turned red by a link that keeps its form past the peer's word
/// (`LinkKeys::form`), or by an id of the other's read in this node's (`LinkKeys::reads_by_ids`).
#[test]
#[cfg(feature = "push")]
fn two_nodes_of_two_dictionaries_hear_every_put_on_its_own_key() {
    const PUTS: [&str; 4] = [
        "lab/rig",
        "lab/rig/alpha",
        "lab/rig/beta",
        "lab/rig/beta/rest",
    ];
    let expected: Vec<&str> = PUTS
        .iter()
        .flat_map(|key| [*key, *key])
        .chain(["lab/mark"])
        .collect();
    let more = || {
        KeyIds::new([
            (40, "lab/rig"),
            (41, "lab/rig/alpha"),
            (42, "lab/rig/beta"),
            (43, "lab/q"),
        ])
        .expect("a valid dictionary")
    };
    let another = || {
        KeyIds::new([(40, "lab/rig"), (41, "lab/rig/beta"), (43, "lab/q")])
            .expect("a valid dictionary")
    };
    each_seed(|seed| {
        for (theirs, lines) in [(dictionary(), 0), (more(), 2), (another(), 2)] {
            let sim = Sim::new(seed);
            let count = theirs.len();
            let (heard, told) = heard_between(
                &sim,
                (dictionary(), KeyWireForm::Shared),
                (theirs, KeyWireForm::Shared),
                &PUTS,
            );
            for (heard, at) in heard.iter().zip(["listener", "client"]) {
                assert_eq!(
                    *heard, expected,
                    "at the {at}, the other of {count} entries (seed {seed:#x})"
                );
            }
            assert_eq!(told.len(), lines, "{told:?} (seed {seed:#x})");
            assert!(
                told.iter().all(|line| line.contains("another dictionary")),
                "{told:?}"
            );
        }
    });
}

/// A node under `declared` or `literal` that holds the dictionary its peer names keys by reads the
/// peer's ids in it, as the peer's handshake says that the two are the same. Turned red by a
/// dictionary read by the link's form alone (`LinkKeys::reads_by_ids`), or by a handshake that does
/// not announce it (`handshake_encode::InitCaps`).
#[test]
#[cfg(feature = "push")]
fn a_node_of_another_form_reads_the_ids_of_a_peer_of_its_own_dictionary() {
    const PUTS: [&str; 2] = ["lab/rig", "lab/rig/alpha"];
    each_seed(|seed| {
        for form in [KeyWireForm::Declared, KeyWireForm::Literal] {
            let sim = Sim::new(seed);
            let (heard, told) = heard_between(
                &sim,
                (dictionary(), form),
                (dictionary(), KeyWireForm::Shared),
                &PUTS,
            );
            for heard in &heard {
                assert_eq!(
                    *heard,
                    [PUTS[0], PUTS[0], PUTS[1], PUTS[1], "lab/mark"],
                    "{form:?} (seed {seed:#x})"
                );
            }
            assert_eq!(told, [""; 0], "{form:?} (seed {seed:#x})");
        }
    });
}

/// What the listener hears of a peer that declares `declared` under `id`, where there is one, then
/// puts by `id`, takes back what it declared under it and puts by it again in one frame, puts by it
/// alone and with a rest after it, and declares `lab/peer/again` under it and puts by it once more:
/// the keys in the order they came.
#[cfg(feature = "push")]
fn heard_past_an_undeclared_id(
    sim: &Sim,
    id: ExprId,
    declared: Option<&'static str>,
) -> Vec<String> {
    sim.stand_ins_hold(dictionary());
    let (listener, endpoint) = listener(sim, Some(dictionary()), KeyWireForm::Shared);
    let heard = hear(&listener, "lab/**", WireKey::literal());
    let peer = stand_in_client(sim, &listener, &endpoint, WhatAmI::Client);
    if let Some(key) = declared {
        peer.send(Command::DeclareKeyexpr(id, key));
    }
    peer.send(Command::PushAliasThenUndeclare(id, b"framed"));
    sim.turns_to_rest();
    peer.send(Command::PushById(id, None, b"alone"));
    peer.send(Command::PushById(id, Some("/rest"), b"rest"));
    peer.send(Command::DeclareKeyexpr(id, "lab/peer/again"));
    peer.send(Command::PushById(id, None, b"again"));
    peer.push("lab/mark", b"mark");
    sim.turns_until("the listener to hear the literal put", || {
        heard.lock().unwrap().iter().any(|key| key == "lab/mark")
    });
    let keys = heard.lock().unwrap().clone();
    keys
}

/// An id of the dictionary a peer takes back names the dictionary's key from there on, whatever
/// the peer had declared under it, its own key until then: the peer takes back its declaration and
/// not the dictionary, which every node keeps for its session. The CONTROL is an id the dictionary
/// does not name, whose puts are dropped once the peer takes it back. Turned red by a retraction
/// that hides the dictionary's entry, or by a key kept for the id past the declaration it was read
/// from.
#[test]
#[cfg(feature = "push")]
fn an_id_a_peer_takes_back_names_the_dictionarys_key_again() {
    each_seed(|seed| {
        const NAMED: &str = "lab/rig/alpha";
        const OWN: &str = "lab/peer/own";
        const AGAIN: [&str; 2] = ["lab/peer/again", "lab/mark"];
        for (declared, first) in [(None, NAMED), (Some(NAMED), NAMED), (Some(OWN), OWN)] {
            let expected = [&[first, NAMED, NAMED, "lab/rig/alpha/rest"][..], &AGAIN[..]].concat();
            assert_eq!(
                heard_past_an_undeclared_id(&Sim::new(seed), 41, declared),
                expected,
                "{declared:?} declared under the dictionary's id (seed {seed:#x})"
            );
        }
        assert_eq!(
            heard_past_an_undeclared_id(&Sim::new(seed), 7, Some(OWN)),
            [&[OWN][..], &AGAIN[..]].concat(),
            "CONTROL: an id the dictionary does not name (seed {seed:#x})"
        );
    });
}

/// A stand-in of the role `whatami` that dials `endpoint` from the host of [`dialler`], its face up
/// at `listener` and the world at rest.
fn stand_in_client(
    sim: &Sim,
    listener: &HandedSession,
    endpoint: &str,
    whatami: WhatAmI,
) -> super::sim::StandIn {
    let at = endpoint
        .strip_prefix("tcp/")
        .and_then(|at| at.parse().ok())
        .expect("a TCP endpoint the world bound");
    let peer = sim.tcp_stand_in_dialling(host(3), at, 0xc1, whatami);
    sim.turns_until("the listener to hold the stand-in's face", || {
        listener.faces_up() == 1
    });
    sim.turns_to_rest();
    peer
}

/// A session that holds no dictionary drops a put its peer names by an id it never declared, and
/// is sent none such by a node that holds one and states the link `declared`, though the node's
/// program names the key by the id: the key goes whole. Turned red by a link that names keys by the
/// dictionary to a peer nothing vouches for (`LinkKeys::form`), whose put is lost.
#[test]
#[cfg(feature = "push")]
fn a_session_without_the_dictionary_drops_a_put_by_a_shared_id() {
    each_seed(|seed| {
        for by_a_node in [false, true] {
            let sim = Sim::new(seed);
            let (listener, endpoint) = listener(&sim, None, KeyWireForm::Declared);
            let heard = hear(&listener, "lab/**", WireKey::literal());
            // The literal put after it on the same reliable link is the mark that the first has
            // arrived.
            if by_a_node {
                let client = dialler_with(
                    &sim,
                    &listener,
                    &endpoint,
                    OpenKeyIds::shared(dictionary()),
                    KeyWireForm::Declared,
                );
                let by_id = WireKey::aliased(41, None);
                for (key, wire) in [("lab/rig/alpha", by_id), ("lab/mark", WireKey::literal())] {
                    client
                        .publish_on_wire_all(key, &wire, b"value", &remote())
                        .expect("a put the link carries");
                }
                sim.turns_until("the listener to hear the literal put", || {
                    heard.lock().unwrap().iter().any(|key| key == "lab/mark")
                });
                assert_eq!(*heard.lock().unwrap(), ["lab/rig/alpha", "lab/mark"]);
                continue;
            }
            let peer = stand_in_client(&sim, &listener, &endpoint, WhatAmI::Client);
            peer.send(Command::PushById(41, None, b"one"));
            peer.push("lab/mark", b"mark");
            sim.turns_until("the listener to hear the literal put", || {
                !heard.lock().unwrap().is_empty()
            });
            assert_eq!(
                *heard.lock().unwrap(),
                ["lab/mark"],
                "an id the session was never declared, with no dictionary, names nothing"
            );
        }
    });
}

/// Which of the listener's write filters a subscriber a peer declares by the dictionary's id
/// opens: the one on its key, and the one on a key no subscriber declares. A second subscriber
/// declared as the literal after it, and the filter on its key, are the mark that the first has
/// arrived. The peer is a stand-in that announces no dictionary.
#[cfg(feature = "push")]
fn filters_a_subscriber_declared_by_id_opens(
    sim: &Sim,
    ids: Option<KeyIds>,
    form: KeyWireForm,
) -> (bool, bool) {
    let (listener, endpoint) = listener(sim, ids, form);
    let filter = |key: &str| {
        listener
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id
    };
    let (by_id, other) = (filter("lab/rig/alpha"), filter("lab/rig/undeclared"));
    let mark = filter("lab/mark");
    assert!(
        [by_id, other, mark].map(|id| listener.write_filter_active(id)) == [true; 3],
        "CONTROL: no peer has declared anything yet"
    );
    let peer = stand_in_client(sim, &listener, &endpoint, WhatAmI::Client);
    peer.send(Command::DeclareSubscriberById(41, 1));
    peer.send(Command::DeclareSubscriber(2, "lab/mark"));
    sim.turns_until("the literal declaration to count", || {
        !listener.write_filter_active(mark)
    });
    (
        !listener.write_filter_active(by_id),
        !listener.write_filter_active(other),
    )
}

#[test]
#[cfg(feature = "push")]
fn a_subscriber_declared_by_a_shared_id_counts_where_the_dictionary_is_held() {
    each_seed(|seed| {
        for announced in [true, false] {
            let sim = Sim::new(seed);
            if announced {
                sim.stand_ins_hold(dictionary());
            }
            assert_eq!(
                filters_a_subscriber_declared_by_id_opens(
                    &sim,
                    Some(dictionary()),
                    KeyWireForm::Shared
                ),
                (true, false),
                "the id names its key, and no other (announced: {announced}, seed {seed:#x})"
            );
        }
    });
}

/// Where the listener holds no dictionary, or its peer announced none and its link is not of
/// `shared`, the id names no key, and the
/// subscriber is one the peer's rows miss (`RemoteDeclPeer::misses`): every write filter opens, the
/// one on a key no subscriber declares too, so no put is lost to a declaration that does not
/// resolve.
#[test]
#[cfg(feature = "push")]
fn a_subscriber_declared_by_a_shared_id_opens_every_filter_where_no_dictionary_is_held() {
    each_seed(|seed| {
        for (ids, form) in [
            (None, KeyWireForm::Declared),
            (Some(dictionary()), KeyWireForm::Declared),
        ] {
            assert_eq!(
                filters_a_subscriber_declared_by_id_opens(&Sim::new(seed), ids, form),
                (true, true),
                "{form:?} (seed {seed:#x})"
            );
        }
    });
}

#[test]
fn a_get_by_a_shared_id_and_the_rest_is_answered_where_the_dictionary_is_held() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, Some(dictionary()), KeyWireForm::Shared);
        let client = dialler(&sim, &listener, &endpoint);
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let into = asked.clone();
        client
            .declare_entity_on_wire(
                "lab/q/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    crate::tests::answering(client.holder(), move |query, out| {
                        into.lock().unwrap().push(query.keyexpr.to_owned());
                        out.send(wz_session_core::query_sink::AnswerParts::keyed(
                            query.keyexpr,
                            b"answer",
                        ))
                        .expect("a reply on the query's own key");
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
        sim.turns_until("the listener to hear of the queryable", || {
            listener.peers_answering("lab/q/x") == 1
        });
        let replies = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
        let ended = Arc::new(Mutex::new(0usize));
        struct End(Arc<Mutex<usize>>);
        impl Drop for End {
            fn drop(&mut self) {
                *self.0.lock().unwrap() += 1;
            }
        }
        let end = End(ended.clone());
        let into = replies.clone();
        let issued = listener.issue_get(
            &wz_capi_port::GetOrder::plain(
                "lab/q/x",
                &WireKey::aliased(43, Some("/x".to_owned())),
                wz_capi_port::GetOf::Query(remote_get().ask()),
            ),
            None,
            ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                let _held = &end;
                into.lock()
                    .unwrap()
                    .push((view.keyexpr.to_owned(), view.payload.to_vec()));
            }),
        );
        assert_eq!(issued, Ok(1), "one leg for the one face");
        sim.turns_until("the leg to end", || *ended.lock().unwrap() == 1);
        assert_eq!(
            *asked.lock().unwrap(),
            ["lab/q/x"],
            "the queryable read the dictionary's prefix and the rest"
        );
        assert_eq!(
            *replies.lock().unwrap(),
            [("lab/q/x".to_owned(), b"answer".to_vec())]
        );
    });
}

/// A get's allocations counted: the session's first get's, as its tables are laid out at the open.
mod shared_get_allocations {
    use std::sync::atomic::AtomicUsize;

    use wz_session_core::shared_key_ids::{key_wire, KeyWire};

    use super::super::get::{count_end, ignore_reply};
    use super::super::redial_heap::{counted, FIRST_MESSAGE_BLOCKS};
    use super::*;

    /// The legs of the get that counts its allocations by a shared id, ended: a counter of its own,
    /// as the leg may end after its test returns.
    static SHARED_GET_ENDS: AtomicUsize = AtomicUsize::new(0);

    /// A get on a link of the shared form names its key by the dictionary's id and the rest of the
    /// key, the rest read where the key lies, so it is asked with no allocation but the batch a
    /// pipeline's link takes for its first message ([`FIRST_MESSAGE_BLOCKS`]). The CONTROL is the
    /// form the link names this key in: the dictionary's prefix and the rest, not the literal.
    ///
    /// Turned red by a key on the link that copies the rest (a `String` made of the choice's rest in
    /// the engine's `names_on_link`).
    #[test]
    fn a_get_by_a_shared_id_and_the_rest_allocates_nothing() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            assert_eq!(
                key_wire(KeyWireForm::Shared, &dictionary(), "lab/q/x", 0, false),
                KeyWire::Shared {
                    id: 43,
                    suffix: Some("/x")
                },
                "CONTROL: the link names the key by the dictionary's prefix and the rest"
            );
            let (listener, endpoint) = listener(&sim, Some(dictionary()), KeyWireForm::Shared);
            let client = dialler(&sim, &listener, &endpoint);
            client
                .declare_entity_on_wire(
                    "lab/q/**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::queryable(
                        Locality::Any,
                        false,
                        false,
                        crate::tests::answering(client.holder(), |_query, _out| {}),
                    ),
                )
                .expect("the engine has queryables in this build");
            sim.turns_until("the listener to hear of the queryable", || {
                listener.peers_answering("lab/q/x") == 1
            });
            let context = core::ptr::from_ref(&SHARED_GET_ENDS)
                .cast_mut()
                .cast::<core::ffi::c_void>();
            let opts = remote_get();
            let ask = || {
                listener.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        "lab/q/x",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(opts.ask()),
                    ),
                    None, // SAFETY: the counter is a static, which outlives every get.
                    unsafe { ReplyCallback::raw(ignore_reply, context, Some(count_end)) },
                )
            };
            let mut issued = Ok(0);
            let allocations = counted(|| issued = ask());
            assert_eq!(issued, Ok(1), "one leg for the one face");
            assert_eq!(
                allocations, FIRST_MESSAGE_BLOCKS,
                "a get by a shared id and the rest is asked with no allocation"
            );
        });
    }
}

#[test]
fn a_session_says_when_its_links_may_name_keys_their_own_way() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (shared, _) = listener(&sim, Some(dictionary()), KeyWireForm::Shared);
        assert!(shared.names_keys_by_link());
        let (literal, _) = listener(&sim, None, KeyWireForm::Literal);
        assert!(literal.names_keys_by_link());
        let (declared, _) = listener(&sim, None, KeyWireForm::Declared);
        assert!(
            !declared.names_keys_by_link(),
            "upstream's form with no dictionary names every key as the ABI does"
        );
        let stated = OpenKeyIds::new(KeyIdsAtOpen {
            ids: None,
            links: vec![(listen_at(), KeyWireForm::Literal)],
        });
        let (apart, _) = listener_with(&sim, stated, KeyWireForm::Declared);
        assert!(
            apart.names_keys_by_link(),
            "one link stated apart is enough"
        );
    });
}

/// The key of a put as its link carried it: an id, 0 for none, and the text after it.
#[cfg(feature = "push")]
type PutKey = (ExprId, Option<String>);

/// The key `key` put whole.
#[cfg(feature = "push")]
fn put_whole(key: &str) -> PutKey {
    (0, Some(key.to_owned()))
}

/// How a listener whose session form is `shared` names a put on `lab/rig/alpha`, which its ABI
/// names as `alpha` says, to a client that holds the dictionary too, when the listener's endpoint
/// is stated `endpoint_form` or not stated. A put on `lab/mark` follows, which no dictionary entry
/// covers and which every form sends whole.
#[cfg(feature = "push")]
fn alpha_from_a_shared_listener(
    sim: &Sim,
    endpoint_form: Option<KeyWireForm>,
    alpha: WireKey,
) -> PutKey {
    sim.stand_ins_hold(dictionary());
    let at_open = KeyIdsAtOpen {
        ids: Some(dictionary()),
        links: endpoint_form
            .map(|form| vec![(listen_at(), form)])
            .unwrap_or_default(),
    };
    let (listener, endpoint) = listener_with(sim, OpenKeyIds::new(at_open), KeyWireForm::Shared);
    let client = stand_in_client(sim, &listener, &endpoint, WhatAmI::Client);
    for (key, wire) in [("lab/rig/alpha", alpha), ("lab/mark", WireKey::literal())] {
        listener
            .publish_on_wire_all(key, &wire, b"value", &remote())
            .expect("a put the link carries");
    }
    sim.turns_until("the client to be sent both puts", || {
        client.seen(|seen| seen.push_keys.len()) == 2
    });
    let [first, last] = client.seen(|seen| [seen.push_keys[0].clone(), seen.push_keys[1].clone()]);
    assert_eq!(last, put_whole("lab/mark"), "CONTROL");
    first
}

#[test]
#[cfg(feature = "push")]
fn a_link_stated_literal_names_its_keys_whole_under_a_shared_session() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            alpha_from_a_shared_listener(&sim, Some(KeyWireForm::Literal), WireKey::literal()),
            put_whole("lab/rig/alpha")
        );
    });
}

#[test]
#[cfg(feature = "push")]
fn a_link_left_to_the_shared_session_names_its_keys_by_the_dictionary() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            alpha_from_a_shared_listener(&sim, None, WireKey::literal()),
            (41, None),
            "CONTROL: the shared form sends the dictionary's id"
        );
    });
}

/// A link stated `declared` sends what a build without the dictionary sends, so a key the ABI names
/// by the dictionary's id goes as the literal there.
#[test]
#[cfg(feature = "push")]
fn a_link_stated_declared_names_a_key_the_abi_named_by_a_shared_id_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            alpha_from_a_shared_listener(
                &sim,
                Some(KeyWireForm::Declared),
                WireKey::aliased(41, None)
            ),
            put_whole("lab/rig/alpha")
        );
    });
}

/// The CONTROL of [`a_link_stated_declared_names_a_key_the_abi_named_by_a_shared_id_whole`]: a
/// link left to the shared session sends the same key by the dictionary's id.
#[test]
#[cfg(feature = "push")]
fn a_link_left_to_the_shared_session_names_a_key_the_abi_named_by_a_shared_id_by_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            alpha_from_a_shared_listener(&sim, None, WireKey::aliased(41, None)),
            (41, None)
        );
    });
}

/// A plain put a write filter lets through names its key as the link's key-wire form says, as the
/// general publish does: a link stated `literal` is sent the whole key though the put names it by
/// the dictionary's id, which the client at the other end holds too. The CONTROL is the same put on
/// a link left to the shared session, which goes by the id, and the put on a key no entry covers,
/// which every form sends whole.
#[test]
#[cfg(feature = "push")]
fn a_filtered_plain_put_names_its_key_as_the_links_form_says() {
    let named_under = |seed, stated: Option<KeyWireForm>| {
        let sim = Sim::new(seed);
        sim.stand_ins_hold(dictionary());
        let at_open = KeyIdsAtOpen {
            ids: Some(dictionary()),
            links: stated
                .map(|form| vec![(listen_at(), form)])
                .unwrap_or_default(),
        };
        let (listener, endpoint) =
            listener_with(&sim, OpenKeyIds::new(at_open), KeyWireForm::Shared);
        let client = stand_in_client(&sim, &listener, &endpoint, WhatAmI::Client);
        client.send(Command::DeclareSubscriber(1, "lab/**"));
        // Each filter's row names its puts as its entity was declared: the first by the
        // dictionary's id, the second whole.
        let filters = [
            ("lab/rig/alpha", WireKey::aliased(41, None)),
            ("lab/mark", WireKey::literal()),
        ]
        .map(|(key, wire)| {
            let filter = listener
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    key,
                    &wire,
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            (key, filter)
        });
        sim.turns_until("the client's subscriber to open the filters", || {
            filters
                .iter()
                .all(|(_, filter)| !listener.write_filter_active(*filter))
        });
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        for (key, filter) in filters {
            assert!(
                matches!(
                    listener.put_plain_filtered(filter, b"value", &params),
                    FilteredPut::Sent(Ok(_))
                ),
                "{key} goes plain"
            );
        }
        sim.turns_until("the client to be sent both puts", || {
            client.seen(|seen| seen.push_keys.len()) == 2
        });
        client.seen(|seen| seen.push_keys.clone())
    };
    each_seed(|seed| {
        for (stated, alpha) in [
            (Some(KeyWireForm::Literal), put_whole("lab/rig/alpha")),
            (None, (41, None)),
        ] {
            assert_eq!(
                named_under(seed, stated),
                [alpha, put_whole("lab/mark")],
                "the endpoint stated {stated:?} (seed {seed:#x})"
            );
        }
    });
}

/// A link a session under `shared` dialled names a key as its endpoint is stated, to a peer that
/// holds the dictionary: whole under `declared`, as the ABI names it. The CONTROL is the link left
/// to the session, which names it by the id.
#[test]
#[cfg(feature = "push")]
fn a_dialled_link_stated_declared_keeps_the_abis_form_under_a_shared_session() {
    let dialled = format!("udp/{STAND_IN_AT}");
    each_seed(|seed| {
        for (stated, alpha) in [
            (Some(KeyWireForm::Declared), put_whole("lab/rig/alpha")),
            (None, (41, None)),
        ] {
            let sim = Sim::new(seed);
            sim.stand_ins_hold(dictionary());
            let peer =
                sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
            let at_open = KeyIdsAtOpen {
                ids: Some(dictionary()),
                links: stated
                    .map(|form| vec![(dialled.clone(), form)])
                    .unwrap_or_default(),
            };
            let engine = sim
                .open_ip_keyed(
                    SESSION_HOST,
                    client_config().dial(vec![dialled.clone()]),
                    policy_of(KeyWireForm::Shared),
                    OpenKeyIds::new(at_open),
                )
                .expect("the session opens");
            sim.reads_until(&engine, "the peer's link", || engine.faces_up() == 1);
            engine
                .publish_on_wire_all("lab/rig/alpha", &WireKey::literal(), b"value", &remote())
                .expect("a put the link carries");
            sim.reads_until(&engine, "the peer to be sent the put", || {
                peer.seen(|seen| !seen.push_keys.is_empty())
            });
            assert_eq!(
                peer.seen(|seen| seen.push_keys.clone()),
                [alpha],
                "the endpoint stated {stated:?} (seed {seed:#x})"
            );
        }
    });
}

#[test]
fn an_endpoint_stated_twice_is_refused_at_the_open() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let at_open = KeyIdsAtOpen {
            ids: Some(dictionary()),
            links: vec![
                (listen_at(), KeyWireForm::Literal),
                (listen_at(), KeyWireForm::Shared),
            ],
        };
        assert_eq!(
            sim.open_ip_keyed(
                SESSION_HOST,
                client_config(),
                policy_of(KeyWireForm::Declared),
                OpenKeyIds::new(at_open),
            )
            .err(),
            Some(OpenError::KeyWireForm(KeyWireFormRefused::LinkStatedTwice))
        );
        let shared_without = KeyIdsAtOpen {
            ids: None,
            links: vec![(listen_at(), KeyWireForm::Shared)],
        };
        assert_eq!(
            sim.open_ip_keyed(
                SESSION_HOST,
                client_config(),
                policy_of(KeyWireForm::Declared),
                OpenKeyIds::new(shared_without),
            )
            .err(),
            Some(OpenError::KeyWireForm(KeyWireFormRefused::NoDictionary)),
            "an endpoint stated shared needs the dictionary as the session does"
        );
    });
}

/// `liveliness-interest-keyexprs` = `omit` opens under every form the forms admit, as `ask` does: a
/// session at `declared`, one at `shared` with an endpoint stated `literal`, and one whose every
/// form is `shared` each go on (and fail for the endpoint the config does not name). Turned red by
/// an open that refuses `omit` where a link does not name keys by the dictionary.
#[test]
fn omitting_the_key_expressions_opens_under_every_form() {
    use wz_session_core::policy::LivelinessInterestKeyexprs;
    let under = |form: KeyWireForm, keyexprs: LivelinessInterestKeyexprs| {
        let mut policy = policy_of(form);
        policy
            .select_liveliness_interest_keyexprs(keyexprs)
            .expect("a host build allows every value");
        policy
    };
    let stated = |form: KeyWireForm| {
        OpenKeyIds::new(KeyIdsAtOpen {
            ids: Some(dictionary()),
            links: vec![(listen_at(), form)],
        })
    };
    let omit = LivelinessInterestKeyexprs::Omit;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let open = |policy: SessionPolicy, key_ids: OpenKeyIds| {
            sim.open_ip_keyed(SESSION_HOST, client_config(), policy, key_ids)
                .err()
        };
        let opened = Some(OpenError::NoEndpoint);
        assert_eq!(
            open(
                under(KeyWireForm::Declared, omit),
                OpenKeyIds::shared(dictionary())
            ),
            opened
        );
        assert_eq!(
            open(
                under(KeyWireForm::Shared, omit),
                stated(KeyWireForm::Literal)
            ),
            opened,
            "one endpoint stated apart that is not shared"
        );
        assert_eq!(
            open(
                under(KeyWireForm::Shared, omit),
                stated(KeyWireForm::Shared)
            ),
            Some(OpenError::NoEndpoint)
        );
        assert_eq!(
            open(
                under(KeyWireForm::Declared, LivelinessInterestKeyexprs::Ask),
                stated(KeyWireForm::Literal)
            ),
            Some(OpenError::NoEndpoint),
            "CONTROL: ask opens wherever the forms do"
        );
    });
}

/// How the reply to a query a peer asks by the dictionary's id 43 and the rest `/x` names its key
/// on the wire, when the session that answers is opened under `form`: the peer is a stand-in that
/// holds the dictionary too and records each Response as it arrived.
fn reply_key_under(
    sim: &Sim,
    form: KeyWireForm,
) -> Vec<(wz_session_core::wire_id::ExprId, Option<String>, bool)> {
    sim.stand_ins_hold(dictionary());
    let router = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
    let engine = open_keyed(sim, sim.config(), Some(dictionary()), policy_of(form))
        .expect("the session opens");
    engine
        .declare_entity_on_wire(
            "lab/q/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::queryable(
                Locality::Any,
                false,
                false,
                crate::tests::answering(&engine, move |query, out| {
                    out.send(wz_session_core::query_sink::AnswerParts::keyed(
                        query.keyexpr,
                        b"answer",
                    ))
                    .expect("a reply on the query's own key");
                }),
            ),
        )
        .expect("the engine has queryables in this build");
    router.send(Command::QueryById(9, 43, Some("/x")));
    sim.reads_until(&engine, "the peer to hear the reply", || {
        router.seen(|seen| seen.reply_keys.len()) == 1
    });
    router.seen(|seen| seen.reply_keys.clone())
}

#[test]
fn a_reply_to_a_query_by_a_shared_id_repeats_its_form_with_the_bit_turned() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            reply_key_under(&sim, KeyWireForm::Shared),
            [(43, Some("/x".to_owned()), false)]
        );
    });
}

#[test]
fn a_reply_under_the_declared_form_names_its_key_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            reply_key_under(&sim, KeyWireForm::Declared),
            [(0, Some("lab/q/x".to_owned()), true)],
            "CONTROL: the same query and reply under upstream's form"
        );
    });
}

/// What a link does of the shared key ids once it is made takes no memory of the heap, whatever
/// its peer asks: the queries it notes past the most it keeps, a reply named by one, the end of
/// each, and the declarations and retractions of the dictionary's keys it is not sent. Turned red
/// by a table of the noted queries or of the withheld declarations that grows.
#[test]
fn a_link_of_the_shared_form_takes_no_memory_once_it_is_made() {
    use wz_session_core::shared_key_ids::{LinkKeys, ReplyKey};
    let most = SessionLimits::defaults().link_noted_requests();
    let mut keys = LinkKeys::new(Some(dictionary()), KeyWireForm::Shared, most);
    let _ = keys.admit_peer_ids(dictionary().digest());
    let queries = u32::try_from(most + 3).expect("the build's rows fit in 32 bits");
    let (mut mirrored, mut withheld) = (0, 0);
    let allocations = super::redial_heap::counted(|| {
        for rid in 0..queries {
            keys.note_request(rid, 43, Some("/x"), true, false);
        }
        for rid in 0..queries {
            mirrored += usize::from(keys.reply_key(rid, "lab/q/x") != ReplyKey::Literal);
            keys.forget_request(rid);
        }
        for (id, key) in [(40, "lab/rig"), (41, "lab/rig/alpha"), (43, "lab/q")] {
            withheld += usize::from(keys.withholds_declaration(id, key, false));
            withheld += usize::from(keys.withholds_retraction(id, false));
        }
    });
    assert_eq!(allocations, 0, "no memory of the heap");
    assert_eq!(
        (mirrored, withheld),
        (most, 6),
        "CONTROL: the newest queries are kept and the dictionary's declarations withheld"
    );
}

/// The bytes of the heap a world of `seed` keeps past its end, whose one session was opened with
/// the ids `ids` makes and held one link: the one it dialled (`dials`) or the one its port took.
/// The world leaves some of its own work out of the count, so it is read against another's.
#[cfg(feature = "push")]
fn kept_past_a_session(seed: u64, dials: bool, ids: impl FnOnce() -> Option<KeyIds>) -> i64 {
    super::redial_heap::held_after(|| {
        let sim = Sim::new(seed);
        let router = dials.then(|| {
            sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None)
        });
        let config = match dials {
            true => sim.config(),
            false => client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xa1),
                    ..config
                })
                .listen(vec![listen_at()]),
        };
        let engine = open_keyed(&sim, config, ids(), policy_of(KeyWireForm::Declared))
            .expect("the session opens");
        let peer = (!dials).then(|| {
            let at = crate::tests::listened(&engine).pop().expect("a port");
            let at = at.trim_start_matches("tcp/").parse().expect("an address");
            sim.tcp_stand_in_dialling(host(3), at, 0xc1, WhatAmI::Client)
        });
        sim.reads_until(&engine, "CONTROL: the session's face", || {
            sim.turn();
            engine.faces_up() == 1
        });
        drop((engine, router, peer));
    })
}

/// A session opened with the key ids every node shares gives back every byte of the heap it took
/// as it goes, the dictionary's among them, whichever end its link came from, and so does the
/// next. The CONTROL is the session that holds none, past whose end the world keeps what it keeps
/// past the others'. Turned red by a face that keeps a hold of the dictionary its going does not
/// give back.
#[test]
#[cfg(feature = "push")]
fn a_session_gives_the_dictionary_back_as_it_goes() {
    each_seed(|seed| {
        let kept = [false, true].map(|dials| {
            // What the process and the thread keep from their first session on is no session's.
            let _ = kept_past_a_session(seed, dials, || Some(dictionary()));
            let control = kept_past_a_session(seed, dials, || None);
            [(); 2].map(|()| kept_past_a_session(seed, dials, || Some(dictionary())) - control)
        });
        assert_eq!(kept, [[0; 2]; 2], "seed {seed:#x}");
    });
}

#[test]
fn the_session_declares_no_other_key_expression_under_an_id_of_the_dictionary() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let held = KeyIds::new([(1, "lab/one"), (2, "lab/two")]).expect("valid");
        let (with, _) = listener(&sim, Some(held), KeyWireForm::Shared);
        let id = |hold: wz_capi_port::KeyHold| crate::tests::held_mapping(&hold);
        assert_eq!(with.acquire_keyexpr("lab/x").map(id), Ok(3));
        assert_eq!(with.acquire_keyexpr("lab/y").map(id), Ok(4));
        assert_eq!(
            with.acquire_keyexpr("lab/two").map(id),
            Ok(2),
            "but the key the dictionary numbers so"
        );
        let (without, _) = listener(&sim, None, KeyWireForm::Declared);
        assert_eq!(
            without.acquire_keyexpr("lab/x").map(id),
            Ok(1),
            "CONTROL: without a dictionary the first id is 1"
        );
    });
}

/// What an open declares into its session before the engine is made is declared by the dictionary
/// the session is opened with: a key of it under its id, and any other under none of its ids. The
/// CONTROL is the same session with no dictionary. Turned red by tables handed the dictionary once
/// the engine is made, which number the first keys as if there were none.
#[test]
fn a_key_declared_into_a_prepared_session_is_numbered_by_the_dictionary() {
    use super::own_key;
    use super::region::prepared_under;
    use crate::arena::{AllocatorMemory, AnyMemory};
    use wz_capi_port::OwnPrefix;
    use wz_session_core::link_restriction::EntityLinks;

    each_seed(|seed| {
        let ids_with = |ids: Option<KeyIds>| {
            let sim = Sim::new(seed);
            let prepared = prepared_under(
                &sim,
                AnyMemory::of(&AllocatorMemory),
                false,
                &SessionPolicy::defaults(),
                ids.map_or_else(OpenKeyIds::none, OpenKeyIds::shared),
            );
            // SAFETY: the holder is read through only once the engine is made.
            let engine = unsafe { prepared.first_holder() };
            for key in ["lab/x", "lab/two"] {
                let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
                let mut order = Some(ListenerAsk::subscriber(Locality::Any, sink));
                // SAFETY: the engine is made below.
                let declared = unsafe {
                    IpEngine::declare_prepared(
                        &engine,
                        IpEngine::prepared_rules(&engine),
                        key,
                        own_key(OwnPrefix::Whole, None),
                        EntityLinks::ANY,
                        RowAsk::Listener(&mut order),
                    )
                };
                assert!(declared.is_ok(), "{key}");
            }
            // SAFETY: what this session answered, handed once.
            unsafe { prepared.build_held(&engine) };
            let mut declared = engine.keyexpr_declarations();
            declared.sort_unstable();
            declared
        };
        let held = KeyIds::new([(1, "lab/one"), (2, "lab/two")]).expect("valid");
        let of = |rows: [(ExprId, &str); 2]| rows.map(|(id, key)| (id, key.to_owned()));
        assert_eq!(
            ids_with(Some(held)),
            of([(2, "lab/two"), (3, "lab/x")]),
            "seed {seed:#x}"
        );
        assert_eq!(
            ids_with(None),
            of([(1, "lab/x"), (2, "lab/two")]),
            "seed {seed:#x}: CONTROL"
        );
    });
}

#[test]
fn a_shared_form_without_a_dictionary_is_refused_before_anything_is_dialled() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            open_keyed(&sim, client_config(), None, policy_of(KeyWireForm::Shared)).err(),
            Some(OpenError::KeyWireForm(KeyWireFormRefused::NoDictionary))
        );
        // The other forms need no dictionary: the open goes on, and fails for the endpoint the
        // config does not name.
        for form in [KeyWireForm::Literal, KeyWireForm::Declared] {
            assert_eq!(
                open_keyed(&sim, client_config(), None, policy_of(form)).err(),
                Some(OpenError::NoEndpoint)
            );
        }
    });
}

/// The dictionary is held to the session's `MAX_SHARED_KEY_IDS` the config states: one entry past
/// it refuses the open before anything is dialled, and at it the open goes on (and fails for the
/// endpoint the config does not name).
#[test]
fn a_dictionary_over_the_configs_limit_is_refused_at_the_open() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let stated = |most: usize| {
            let mut config = client_config();
            config
                .limits
                .select_max_shared_key_ids(Quota::at_most(most))
                .map(|()| config)
        };
        let Ok(two) = stated(2) else {
            // A build that keeps the build's value alone states no other.
            return;
        };
        assert_eq!(
            open_keyed(
                &sim,
                two,
                Some(dictionary()),
                policy_of(KeyWireForm::Declared)
            )
            .err(),
            Some(OpenError::KeyIdsOverLimit {
                stated: 3,
                limit: 2
            })
        );
        let three = stated(3).expect("inside the domain");
        assert_eq!(
            open_keyed(
                &sim,
                three,
                Some(dictionary()),
                policy_of(KeyWireForm::Declared)
            )
            .err(),
            Some(OpenError::NoEndpoint)
        );
    });
}

/// The ids of the key expressions a stand-in that announces itself a peer and holds the dictionary
/// too, where `held` says so, is declared, then told went, by a session opened under `form` holding [`dictionary`] that holds a key of the
/// dictionary and then one outside it, and lets go of them in the same order. Answers the ids the
/// two holds were given and what the stand-in recorded, declared and retracted.
fn keyexprs_told_under(sim: &Sim, form: KeyWireForm, held: bool) -> ([u64; 2], Vec<u64>, Vec<u64>) {
    if held {
        sim.stand_ins_hold(dictionary());
    }
    let router = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
    let engine = open_keyed(sim, sim.config(), Some(dictionary()), policy_of(form))
        .expect("the session opens");
    let held = engine
        .acquire_keyexpr("lab/rig/alpha")
        .expect("a session with ids left declares");
    let outside = engine
        .acquire_keyexpr("lab/mark")
        .expect("a session with ids left declares");
    let ids = [
        crate::tests::held_mapping(&held),
        crate::tests::held_mapping(&outside),
    ]
    .map(u64::from);
    // The two go on one link in the order they were held, so the second's arrival is the first's.
    sim.reads_until(&engine, "the peer to be declared the key outside", || {
        router.seen(|seen| seen.keyexprs.contains(&ids[1]))
    });
    held.release(&*engine);
    outside.release(&*engine);
    sim.reads_until(&engine, "the peer to be told the key outside went", || {
        router.seen(|seen| seen.undeclared_keyexprs.contains(&ids[1]))
    });
    let (declared, retracted) =
        router.seen(|seen| (seen.keyexprs.clone(), seen.undeclared_keyexprs.clone()));
    (ids, declared, retracted)
}

/// Under `shared`, to a peer that announced the dictionary or announced none and is vouched for, a key
/// of it is named by its id alone and its declaration and retraction are not sent; a key outside it
/// is declared and retracted as upstream does. The CONTROL is the declared form, under which both
/// are. Turned red by a session that tells such a peer a key of the dictionary, or that it went
/// (`ToldFace::hears`).
#[test]
fn a_shared_link_declares_and_retracts_only_the_keys_outside_the_dictionary() {
    each_seed(|seed| {
        for holds in [true, false] {
            let ([held, outside], declared, retracted) =
                keyexprs_told_under(&Sim::new(seed), KeyWireForm::Shared, holds);
            assert_eq!(
                declared,
                [outside],
                "the dictionary's key ({held}) is not declared, announced: {holds}"
            );
            assert_eq!(retracted, [outside], "nor retracted, announced: {holds}");
        }
        let form = KeyWireForm::Declared;
        for holds in [true, false] {
            let ([held, outside], declared, retracted) =
                keyexprs_told_under(&Sim::new(seed), form, holds);
            assert_eq!(
                declared,
                [held, outside],
                "{form:?} to a peer that holds the dictionary: {holds}"
            );
            assert_eq!(retracted, [held, outside], "{form:?}, {holds}");
        }
    });
}

/// The key every Interest below asks about: an entry of the dictionary of its own (id 41).
const ASKED: &str = "lab/rig/alpha";

/// An id, and the rest of the key after it, as an Interest named its key on the wire.
type InterestKey = (ExprId, Option<String>);

/// How the Interest that `ask` makes names its key on the wire, from a session opened under
/// `form` (holding `ids`) to a stand-in that announces itself a peer and records each Interest
/// that names a key. `ask` is handed the engine and the id of the session's own declaration of
/// [`ASKED`], which it names the key by, as a pico ABI does for a declared key. Answers that id
/// and what the stand-in recorded.
fn interest_keys_under(
    sim: &Sim,
    ids: Option<KeyIds>,
    form: KeyWireForm,
    ask: impl FnOnce(&IpEngine, ExprId),
) -> (ExprId, Vec<InterestKey>) {
    if let Some(ids) = &ids {
        sim.stand_ins_hold(ids.clone());
    }
    let router = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
    let engine = open_keyed(sim, sim.config(), ids, policy_of(form)).expect("the session opens");
    let declared = crate::tests::held_mapping(
        &engine
            .acquire_keyexpr(ASKED)
            .expect("a session with ids left declares"),
    );
    ask(&engine, declared);
    sim.reads_until(&engine, "the peer to see the Interest", || {
        router.seen(|seen| seen.interest_keys.len()) == 1
    });
    (declared, router.seen(|seen| seen.interest_keys.clone()))
}

/// A write filter on [`ASKED`] that asks by the declaration `declared`, as a pico publisher asks.
fn filter_by(engine: &IpEngine, declared: ExprId) {
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            ASKED,
            &WireKey::aliased(declared, None),
            Some(InterestAsk {
                mapping_id: declared,
                suffix: None,
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares");
}

#[test]
fn a_write_filters_interest_on_a_literal_link_names_its_key_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_, keys) = interest_keys_under(&sim, None, KeyWireForm::Literal, filter_by);
        assert_eq!(keys, [(0, Some(ASKED.to_owned()))]);
    });
}

#[test]
fn a_write_filters_interest_on_a_shared_link_names_the_dictionary_id() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_, keys) =
            interest_keys_under(&sim, Some(dictionary()), KeyWireForm::Shared, filter_by);
        assert_eq!(keys, [(41, None)]);
    });
}

/// The id of the session's declaration a subscriber was made by, and how its declaration (`true`)
/// and its retraction (`false`) named its key on the wire, in the order they arrived.
type SubscriberWire = (ExprId, Vec<(bool, ExprId, Option<String>)>);

/// How a subscriber's declaration (`true`) and its retraction (`false`) name its key on the wire,
/// in the order they arrived, from a session opened under `form` (holding `ids`) that declares
/// it on [`ASKED`] by its own declaration of that key, as a pico ABI does, and then retracts it,
/// to a stand-in that announces itself a peer. Answers that declaration's id and what the stand-in
/// recorded. [`subscriber_named_by`] with the session's retractions naming what they are handed,
/// where the build keeps that value ([`names_what_it_is_handed`]), and no key where it does not.
fn subscriber_named_under(sim: &Sim, ids: Option<KeyIds>, form: KeyWireForm) -> SubscriberWire {
    let naming = if names_what_it_is_handed() {
        RetractionNaming::Declared
    } else {
        RetractionNaming::None
    };
    subscriber_named_by(sim, ids, form, naming)
}

/// Whether the build keeps `declared` of `retraction-naming`, a policy the build alone decides
/// (`WZ_POLICY_RETRACTION_NAMING_ALLOWS_DECLARED`, which the leg of this module states). Any other
/// build refuses it to a session's policy, and its sessions retract beside no key.
fn names_what_it_is_handed() -> bool {
    let kept = <RetractionNaming as PolicyValue>::DOMAIN.contains(RetractionNaming::Declared);
    assert_eq!(
        SessionPolicy::defaults()
            .select_retraction_naming(RetractionNaming::Declared)
            .is_ok(),
        kept,
        "a policy takes the values of the build's domain and no other"
    );
    kept
}

/// What [`subscriber_named_under`] reads of a subscriber whose key goes by `id` and `suffix` on its
/// link: its declaration beside that key and its retraction beside the same, or the declaration
/// alone where the build keeps no such value, as a retraction by the id alone names no key.
fn told_and_retracted(id: ExprId, suffix: Option<String>) -> Vec<(bool, ExprId, Option<String>)> {
    let mut wire = vec![(true, id, suffix.clone())];
    if names_what_it_is_handed() {
        wire.push((false, id, suffix));
    }
    wire
}

/// [`subscriber_named_under`] from a session whose retractions name what `naming` says
/// (`retraction-naming`), a value of the build's domain. A retraction that names no key leaves
/// no name in the record, though the stand-in was told it, which this waits for.
fn subscriber_named_by(
    sim: &Sim,
    ids: Option<KeyIds>,
    form: KeyWireForm,
    naming: RetractionNaming,
) -> SubscriberWire {
    if let Some(ids) = &ids {
        sim.stand_ins_hold(ids.clone());
    }
    let mut policy = policy_of(form);
    policy
        .select_retraction_naming(naming)
        .expect("a value of the build's domain");
    let router = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
    let engine = open_keyed(sim, sim.config(), ids, policy).expect("the session opens");
    let held = engine
        .acquire_keyexpr(ASKED)
        .expect("a session with ids left declares");
    let declared = crate::tests::held_mapping(&held);
    let row = engine
        .declare_row(
            ASKED,
            super::own_key(
                wz_capi_port::OwnPrefix::NonWild,
                Some(wz_capi_port::HeldDeclaration {
                    declaration: KeyexprRef::by_id(declared),
                    prefix_len: ASKED.len(),
                }),
            ),
            wz_session_core::link_restriction::EntityLinks::ANY,
            RowAsk::Listener(&mut Some(ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ))),
        )
        .expect("a session with ids left declares")
        .0;
    sim.reads_until(&engine, "the peer to be declared the subscriber", || {
        router.seen(|seen| seen.subscribers.len()) == 1
    });
    engine.undeclare_entity(row);
    sim.reads_until(&engine, "the peer to be told the subscriber went", || {
        router.seen(|seen| seen.undeclared_subscribers.len()) == 1
    });
    held.release(&*engine);
    (declared, router.seen(|seen| seen.subscriber_wire.clone()))
}

/// A link of the literal form names a subscriber's retraction whole, as it named its declaration:
/// the id of the session's declaration it was made by names nothing the peer reads as that key.
/// Turned red by a retraction that names the key as the session does whatever the link's form
/// (`replay::send_change`, `SessionLinkActions::retraction_on_link`).
#[test]
fn a_subscribers_retraction_on_a_literal_link_names_its_key_whole() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_, wire) = subscriber_named_under(&sim, None, KeyWireForm::Literal);
        assert_eq!(wire, told_and_retracted(0, Some(ASKED.to_owned())));
    });
}

/// A link of the shared form names a subscriber's retraction by the dictionary's id, as it named
/// its declaration: the session's declaration of the key was withheld from the peer, which holds
/// the dictionary, so its id names no key there. Turned red as the literal link's test is.
#[test]
fn a_subscribers_retraction_on_a_shared_link_names_the_dictionary_id() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_, wire) = subscriber_named_under(&sim, Some(dictionary()), KeyWireForm::Shared);
        assert_eq!(wire, told_and_retracted(41, None));
    });
}

/// A session under `retraction-naming` = `none`, upstream's, retracts a subscriber by its id
/// alone, though the declaring ABI handed the key: the peer reads no key and no declaration in it.
/// Turned red by a retraction that names the key it is handed whatever the session's value.
#[test]
fn under_none_a_subscribers_retraction_names_no_key() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (declared, wire) =
            subscriber_named_by(&sim, None, KeyWireForm::Declared, RetractionNaming::None);
        assert_eq!(wire, [(true, declared, None)]);
    });
}

/// The CONTROL: upstream's form names a subscriber's declaration and its retraction alike by the
/// session's own declaration of the key.
#[test]
fn a_subscribers_retraction_on_a_declared_link_names_the_declaration() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (declared, wire) = subscriber_named_under(&sim, None, KeyWireForm::Declared);
        assert_eq!(wire, told_and_retracted(declared, None));
    });
}

#[test]
fn a_write_filters_interest_on_a_declared_link_names_the_declaration() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (declared, keys) = interest_keys_under(&sim, None, KeyWireForm::Declared, filter_by);
        assert_eq!(
            keys,
            [(declared, None)],
            "CONTROL: upstream's form keeps the key as the ABI named it"
        );
    });
}

/// A liveliness subscriber on [`ASKED`], declared by the declaration `declared`.
#[cfg(feature = "liveliness")]
fn tokens_by(engine: &IpEngine, declared: ExprId) {
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    let sink = wz_capi_port::LivelinessSink::shared(|_: LivelinessSample<'_>| {});
    engine
        .declare_entity_on_wire(
            ASKED,
            WireKey::aliased(declared, None),
            None,
            wz_capi_port::ListenerAsk::liveliness_subscriber(false, sink),
        )
        .expect("the engine has liveliness");
}

#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscribers_interest_follows_the_links_form() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_, keys) = interest_keys_under(&sim, None, KeyWireForm::Literal, tokens_by);
        assert_eq!(keys, [(0, Some(ASKED.to_owned()))]);
        let (declared, keys) = interest_keys_under(&sim, None, KeyWireForm::Declared, tokens_by);
        assert_eq!(keys, [(declared, None)], "CONTROL: upstream's form");
    });
}

/// A liveliness get on [`ASKED`], asked by the declaration `declared`.
#[cfg(feature = "liveliness-get")]
fn alive_by(engine: &IpEngine, declared: ExprId) {
    let issued = engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            ASKED,
            &WireKey::aliased(declared, None),
            wz_capi_port::GetOf::tokens(5_000),
        ),
        None,
        ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
    );
    assert_eq!(issued, Ok(1), "one leg for the one face");
}

#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_gets_interest_follows_the_links_form() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_, keys) = interest_keys_under(&sim, None, KeyWireForm::Literal, alive_by);
        assert_eq!(keys, [(0, Some(ASKED.to_owned()))]);
        let (declared, keys) = interest_keys_under(&sim, None, KeyWireForm::Declared, alive_by);
        assert_eq!(keys, [(declared, None)], "CONTROL: upstream's form");
    });
}

/// The policy of [`policy_of`] for a session whose links answer their peers' Interests.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
fn answering(form: KeyWireForm) -> SessionPolicy {
    let mut policy = policy_of(form);
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    policy
}

/// What a listener holds to name its keys by the dictionary: its session form `shared`, and its
/// endpoint stated `form` where there is one.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
fn shared_but_at_the_endpoint(form: Option<KeyWireForm>) -> OpenKeyIds {
    OpenKeyIds::new(KeyIdsAtOpen {
        ids: Some(dictionary()),
        links: form
            .map(|form| vec![(listen_at(), form)])
            .unwrap_or_default(),
    })
}

/// The answer to a peer's CURRENT Interest names a key as its link's key-wire form says, for each
/// kind of entity, asked entity by entity and as an aggregate on the key: by the dictionary's id
/// on a link of the `shared` form, and whole where the listener's endpoint is stated `declared`. The CONTROL is a key outside the dictionary,
/// whole on both. Turned red by an answer that names each key whole whatever its link's form
/// (`replay::answer_link`), or by one that names it by the dictionary there.
#[cfg(all(feature = "interest-answer", feature = "liveliness"))]
#[test]
fn an_interests_answer_names_its_keys_as_the_links_form_says() {
    use super::link_interest::AskedKind;

    /// The Interest in each entity, and the one in the aggregate on [`ASKED`].
    const EACH: u64 = 7;
    const AGGREGATE: u64 = 8;
    const OUTSIDE: &str = "lab/mark";
    each_seed(|seed| {
        for (stated, alpha) in [
            (None, (41, None)),
            (Some(KeyWireForm::Declared), (0, Some(ASKED.to_owned()))),
        ] {
            for kind in AskedKind::EACH {
                let sim = Sim::new(seed);
                sim.stand_ins_hold(dictionary());
                let (listener, endpoint) = listener_under(
                    &sim,
                    shared_but_at_the_endpoint(stated),
                    answering(KeyWireForm::Shared),
                );
                kind.declare(&listener, ASKED);
                kind.declare(&listener, OUTSIDE);
                let at = endpoint
                    .strip_prefix("tcp/")
                    .and_then(|at| at.parse().ok())
                    .expect("the listener is bound to an address");
                let peer = sim.tcp_stand_in_dialling(host(3), at, 0xc5, WhatAmI::Peer);
                sim.turns_until("the listener to hold the peer's face", || {
                    listener.faces_up() == 1
                });
                // The peer sends nothing before it has read the listener's OpenAck.
                sim.turns_to_rest();
                let aggregate = wz_session_core::session_actions::InterestAsk {
                    aggregate: true,
                    ..kind.ask()
                };
                peer.send(Command::Ask(EACH, kind.ask(), "lab/**"));
                peer.send(Command::Ask(AGGREGATE, aggregate, ASKED));
                sim.turns_until("both answers to end", || {
                    peer.seen(|seen| {
                        [EACH, AGGREGATE]
                            .iter()
                            .all(|asked| seen.interest_finals.contains(asked))
                    })
                });
                let named = |asked: u64| {
                    peer.seen(|seen| {
                        seen.answer_keys
                            .iter()
                            .filter(|(interest, ..)| *interest == asked)
                            .map(|(_, _, id, rest)| (*id, rest.clone()))
                            .collect::<Vec<_>>()
                    })
                };
                assert_eq!(
                    named(EACH),
                    [alpha.clone(), (0, Some(OUTSIDE.to_owned()))],
                    "each {kind:?}, the endpoint stated {stated:?} (seed {seed:#x})"
                );
                assert_eq!(
                    named(AGGREGATE),
                    core::slice::from_ref(&alpha),
                    "the {kind:?} aggregate, the endpoint stated {stated:?} (seed {seed:#x})"
                );
            }
        }
    });
}

/// A client's liveliness get hears every token its peer holds, on a key of the dictionary, on one
/// below it and on one outside: from a listener whose answer names them by the dictionary the
/// client holds, and from one whose endpoint is stated `declared`, a client that holds no
/// dictionary. Turned red by an answer that names a key by the dictionary to a client without it,
/// or by a client that does not read the id its peer's answer names a key by.
#[cfg(all(
    feature = "interest-answer",
    feature = "liveliness",
    feature = "liveliness-get"
))]
#[test]
fn a_liveliness_get_hears_the_tokens_of_a_shared_peer_with_and_without_the_dictionary() {
    use super::link_interest::AskedKind;
    use super::snapshot::{ask, keys};

    const KEYS: [&str; 3] = ["lab/mark", ASKED, "lab/rig/alpha/x"];
    each_seed(|seed| {
        for (stated, held, form) in [
            (None, Some(dictionary()), KeyWireForm::Shared),
            (Some(KeyWireForm::Declared), None, KeyWireForm::Declared),
        ] {
            let sim = Sim::new(seed);
            let (listener, endpoint) = listener_under(
                &sim,
                shared_but_at_the_endpoint(stated),
                answering(KeyWireForm::Shared),
            );
            for key in KEYS {
                AskedKind::Token.declare(&listener, key);
            }
            let ids = held.map_or_else(OpenKeyIds::none, OpenKeyIds::shared);
            let client = dialler_with(&sim, &listener, &endpoint, ids, form);
            let (issued, leg) = ask(&client, "lab/**", 0, None);
            assert_eq!(issued, Ok(1), "one leg: the listener");
            sim.turns_until("the get to end", || leg.lock().unwrap().ended);
            assert_eq!(keys(&leg), KEYS, "a client under {form:?} (seed {seed:#x})");
        }
    });
}

/// A publisher's bare put on a session that holds the dictionary goes the plain way: where its one
/// link names the key whole by an id, the session's declaration under `declared` or the
/// dictionary's own for a key it lists under `shared`, the put is planned, and one a take kept is
/// written from the head; where the link names it by its text, as `literal` does and `shared` a key
/// outside the dictionary, or by an id and a rest, the put is written from its parts and is never
/// planned. The client hears
/// every put on its key either way. Turned red by a session with the dictionary that answers the
/// bare put `NotPlain`, by a plan told by the form and not by the id the link names the key by
/// (`Session::keep_plan`), or by a head or a plan that leaves a part of the key out.
#[test]
#[cfg(feature = "push")]
fn a_publishers_bare_put_is_planned_where_its_link_names_its_key_whole_by_an_id() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use std::sync::atomic::Ordering::SeqCst;
        for (stated, key, by_head) in [
            (KeyWireForm::Declared, "lab/p", true),
            (KeyWireForm::Literal, "lab/p", false),
            (KeyWireForm::Shared, "lab/p", false),
            (KeyWireForm::Shared, "lab/rig", true),
            (KeyWireForm::Shared, "lab/rig/beta", false),
        ] {
            let at_open = KeyIdsAtOpen {
                ids: Some(dictionary()),
                links: vec![(listen_at(), stated)],
            };
            let (listener, endpoint) =
                listener_with(&sim, OpenKeyIds::new(at_open), KeyWireForm::Declared);
            let (ids, form) = match stated {
                KeyWireForm::Shared => (OpenKeyIds::shared(dictionary()), KeyWireForm::Shared),
                _ => (OpenKeyIds::none(), KeyWireForm::Declared),
            };
            let client = dialler_with(&sim, &listener, &endpoint, ids, form);
            let heard = hear(&client, "lab/**", WireKey::literal());
            let hold = listener
                .acquire_keyexpr(key)
                .expect("a session with ids left declares");
            let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
            // Declared on the key's own declaration, which the filter's row names its puts by.
            let filter = listener
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    key,
                    &wire,
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            sim.turns_until("the client's subscriber to open the filter", || {
                !listener.write_filter_active(filter)
            });
            let params = PublishOptions::put()
                .plain_put_params()
                .expect("a plain put");
            listener.keep_write_filter_plain(
                filter,
                Some((
                    wz_session_core::publish_options::QosLevels::of_plain(&params),
                    wire.declared(),
                )),
            );
            let (plans, heads) = (
                listener.takes.plans.load(SeqCst),
                listener.takes.planned.load(SeqCst),
            );
            for _ in 0..4 {
                assert!(
                    matches!(listener.put_bare(filter, b"v"), FilteredPut::Sent(Ok(_))),
                    "the bare put goes plain"
                );
            }
            let (plans, heads) = (
                listener.takes.plans.load(SeqCst) - plans,
                listener.takes.planned.load(SeqCst) - heads,
            );
            if by_head {
                let kept = if cfg!(wz_prepared_puts) { 3 } else { 0 };
                assert_eq!(
                    heads, kept,
                    "{stated:?} {key}: every kept put goes from the head"
                );
                assert!(plans >= 1, "{stated:?} {key}: and from the plan");
            } else {
                assert_eq!(heads, 0, "{stated:?} {key}: the put's parts are sent");
                assert_eq!(plans, 0, "{stated:?} {key}: and no plan stands");
            }
            sim.turns_until("the client to hear every put", || {
                heard.lock().unwrap().len() == 4
            });
            assert!(heard.lock().unwrap().iter().all(|heard| heard == key));
        }
    });
}

/// A publisher of `listener` on `key`, declared on the key's own declaration, keeping the plain way
/// of a put with no options once `client`'s subscriber on `lab/**` opened its filter.
#[cfg(all(feature = "push", wz_prepared_puts))]
fn plain_publisher(
    sim: &Sim,
    listener: &HandedSession,
    key: &'static str,
) -> (wz_capi_port::KeyHold, wz_capi_port::FilterId) {
    let hold = listener
        .acquire_keyexpr(key)
        .expect("a session with ids left declares");
    let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
    let filter = listener
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            &wire,
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    sim.turns_until("the client's subscriber to open the filter", || {
        !listener.write_filter_active(filter)
    });
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    let levels = wz_session_core::publish_options::QosLevels::of_plain(&params);
    listener.keep_write_filter_plain(filter, Some((levels, wire.declared())));
    (hold, filter)
}

/// The second dialler of a listener, on the host `10.0.0.4`, holding the dictionary under
/// `shared`, once both faces are up: a peer that ends its first declarations, so the listener's
/// write filters hold back what it did not declare, where a client, which says no such end, is sent
/// every put.
#[cfg(all(feature = "push", wz_prepared_puts))]
fn second_dialler(sim: &Sim, listener: &HandedSession, endpoint: &str) -> HandedSession {
    let second = sim.hand(
        sim.open_ip_keyed(
            host(4),
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(0xc2),
                    initial_final: InitialFinal::EVERY_PEER_LINK,
                    ..config
                })
                .dial(vec![endpoint.to_owned()]),
            policy_of(KeyWireForm::Shared),
            OpenKeyIds::shared(dictionary()),
        )
        .expect("the peer opens"),
    );
    sim.turns_until("the listener to hold both faces", || {
        listener.faces_up() == 2
    });
    second
}

/// One bare put through `filter`, which goes plain, and how many links it asked how they name its
/// key.
#[cfg(all(feature = "push", wz_prepared_puts))]
fn links_asked_by_a_put(listener: &HandedSession, filter: wz_capi_port::FilterId) -> usize {
    let asked = listener.plan_links();
    assert!(
        matches!(listener.put_bare(filter, b"v"), FilteredPut::Sent(Ok(_))),
        "the bare put goes plain"
    );
    listener.plan_links() - asked
}

/// On a session that holds the dictionary and sends each put to the faces whose peers declared a
/// match alone (`write-filter-scope = link`), a publisher's put on a key the dictionary lists is
/// kept by the first and sent as it was kept from the second on, asking no link; the client that
/// subscribed hears each once and the peer that ended its declarations with no match none. Turned red by a plan that names the key as the
/// session does and not as its links do (`Session::keep_plan`), or a filtered put no take keeps
/// (`Session::decide_put`).
#[test]
#[cfg(all(feature = "push", wz_prepared_puts))]
fn a_filtered_put_on_a_dictionarys_key_is_kept_from_the_first() {
    use std::sync::atomic::Ordering::SeqCst;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut policy = policy_of(KeyWireForm::Shared);
        policy
            .select_write_filter_scope(wz_session_core::policy::WriteFilterScope::Link)
            .expect("the test build keeps every value of write-filter-scope in its domain");
        let ids = OpenKeyIds::shared(dictionary());
        let (listener, endpoint) = listener_under(&sim, ids, policy);
        let first = dialler(&sim, &listener, &endpoint);
        let second = second_dialler(&sim, &listener, &endpoint);
        let heard = hear(&first, "lab/**", WireKey::literal());
        let heard_second = hear(&second, "other/**", WireKey::literal());
        let (_hold, filter) = plain_publisher(&sim, &listener, "lab/rig");
        sim.turns_to_rest();
        assert_eq!(
            links_asked_by_a_put(&listener, filter),
            1,
            "the first asks the one link it goes to"
        );
        assert!(listener.prepared_stands(filter), "and is kept");
        let plans = listener.takes.plans.load(SeqCst);
        for _ in 0..3 {
            assert_eq!(links_asked_by_a_put(&listener, filter), 0);
        }
        assert_eq!(
            listener.takes.plans.load(SeqCst) - plans,
            3,
            "each put after it goes as it was kept"
        );
        sim.turns_until("the client to hear every put", || {
            heard.lock().unwrap().len() == 4
        });
        sim.turns_to_rest();
        assert!(heard.lock().unwrap().iter().all(|key| key == "lab/rig"));
        assert!(heard_second.lock().unwrap().is_empty());
    });
}

/// A put on a key its link names by an id and a rest is never kept, and only the first asks the link
/// so: how a link names a key stands as long as the link, so the puts after it ask none until a
/// link comes up, which the next asks again. The client hears every put. Turned red by a refusal
/// not remembered (`HeldPuts::name_apart`), or one that outlives the links it was read of
/// (`HeldPuts::forget_all`).
#[test]
#[cfg(all(feature = "push", wz_prepared_puts))]
fn a_put_no_link_names_by_one_id_asks_the_links_once() {
    const KEY: &str = "lab/rig/beta";
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let ids = OpenKeyIds::shared(dictionary());
        let (listener, endpoint) = listener_with(&sim, ids, KeyWireForm::Shared);
        let first = dialler(&sim, &listener, &endpoint);
        let heard = hear(&first, "lab/**", WireKey::literal());
        let (_hold, filter) = plain_publisher(&sim, &listener, KEY);
        sim.turns_to_rest();
        let asked = [0; 3].map(|_: usize| links_asked_by_a_put(&listener, filter));
        assert_eq!(asked, [1, 0, 0], "asked once");
        assert!(!listener.prepared_stands(filter), "and never kept");
        let _second = second_dialler(&sim, &listener, &endpoint);
        sim.turns_to_rest();
        let asked = [0; 2].map(|_: usize| links_asked_by_a_put(&listener, filter));
        assert_eq!(asked, [1, 0], "asked again once a link came up");
        sim.turns_until("the client to hear every put", || {
            heard.lock().unwrap().len() == 5
        });
        assert!(heard.lock().unwrap().iter().all(|key| key == KEY));
    });
}

/// A client that dials a listener whose publisher's puts are planned already hears the put after
/// it came up on the publisher's key, and so does the one there before it: a plan names the key as
/// the faces it was made for were told it, and the new one was told nothing. The puts are planned
/// again over both. Under `shared` the two need no telling, the CONTROL that both hear the key.
/// Turned red by a plan that stands as a face comes up (`Declarations::write_verdicts_at`), whose
/// put the new client reads as an id it does not hold and drops, or by one made while a face owes
/// its peer the declaration (`Session::keep_plan`).
#[test]
#[cfg(all(feature = "push", feature = "keyexpr-declare-on-use"))]
fn a_client_that_comes_up_after_a_plan_is_told_the_key_before_a_put_names_it() {
    const KEY: &str = "lab/rig";
    each_seed(|seed| {
        for form in [KeyWireForm::OnUse, KeyWireForm::Shared] {
            let sim = Sim::new(seed);
            let ids = || match form {
                KeyWireForm::Shared => OpenKeyIds::shared(dictionary()),
                _ => OpenKeyIds::none(),
            };
            let (listener, endpoint) = listener_with(&sim, ids(), form);
            let first = dialler_with(&sim, &listener, &endpoint, ids(), form);
            let heard_first = hear(&first, "lab/**", WireKey::literal());
            let hold = listener
                .acquire_keyexpr(KEY)
                .expect("a session with ids left declares");
            let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
            let filter = listener
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    KEY,
                    &wire,
                    None,
                    Locality::Remote,
                    None,
                )
                .expect("a session with ids left declares")
                .id;
            sim.turns_until("the client's subscriber to open the filter", || {
                !listener.write_filter_active(filter)
            });
            let params = PublishOptions::put()
                .plain_put_params()
                .expect("a plain put");
            listener.keep_write_filter_plain(
                filter,
                Some((
                    wz_session_core::publish_options::QosLevels::of_plain(&params),
                    wire.declared(),
                )),
            );
            let put = || {
                assert!(
                    matches!(listener.put_bare(filter, b"v"), FilteredPut::Sent(Ok(_))),
                    "{form:?}: the bare put goes plain"
                );
            };
            // The first of the two may tell the key, which only a put after it is planned past.
            put();
            put();
            assert!(listener.plan_state(filter).1, "CONTROL: {form:?}: planned");

            let second = sim.hand(
                sim.open_ip_keyed(
                    host(4),
                    client_config()
                        .with(|config| CoopConfig {
                            zid: config_zid(0xc2),
                            ..config
                        })
                        .dial(vec![endpoint.clone()]),
                    policy_of(form),
                    ids(),
                )
                .expect("the client opens"),
            );
            sim.turns_until("the listener to hold both faces", || {
                listener.faces_up() == 2
            });
            assert!(!listener.plan_state(filter).1, "{form:?}: forgotten");
            let heard_second = hear(&second, "lab/**", WireKey::literal());
            sim.turns_to_rest();
            put();
            put();
            assert!(listener.plan_state(filter).1, "{form:?}: planned over both");
            put();
            sim.turns_until("both clients to hear every put sent to them", || {
                heard_first.lock().unwrap().len() == 5 && heard_second.lock().unwrap().len() == 3
            });
            for heard in [&heard_first, &heard_second] {
                assert!(heard.lock().unwrap().iter().all(|heard| heard == KEY));
            }
        }
    });
}

/// The node the dialling session of the shared-dictionary tests runs on, as its config states it.
const DIALLER_ADDRESS: [u8; 4] = [10, 0, 0, 3];

/// A peer under `policy` listening on [`listen_at`] with no zid of its own, opened with `key_ids`,
/// handed to the world, with the endpoint it is bound to.
fn fixed_listener(
    sim: &Sim,
    policy: SessionPolicy,
    key_ids: OpenKeyIds,
) -> (HandedSession, String) {
    let engine = sim
        .open_ip_keyed(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: None,
                    ..config
                })
                .listen(vec![listen_at()]),
            policy,
            key_ids,
        )
        .expect("the listener opens");
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    (sim.hand(engine), endpoint)
}

/// A client under `policy` on [`DIALLER_ADDRESS`] that only dials `endpoint`, with no zid of its
/// own and that address as its own, holding `ids`, handed to the world once its face is up.
fn fixed_dialler(
    sim: &Sim,
    listener: &HandedSession,
    endpoint: &str,
    policy: SessionPolicy,
    ids: KeyIds,
) -> HandedSession {
    let client = sim.hand(
        sim.open_ip_keyed(
            host(3),
            client_config()
                .with(|config| CoopConfig {
                    zid: None,
                    owned_address: Some(DIALLER_ADDRESS),
                    ..config
                })
                .dial(vec![endpoint.to_owned()]),
            policy,
            OpenKeyIds::shared(ids),
        )
        .expect("the client opens"),
    );
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    client
}

/// Two nodes under [`shared_dictionary_policy`], each holding the dictionary and neither stating
/// a zid: the one that only dials opens on the zid its own address heads, its session replays its
/// declarations paced, and a put it names by the dictionary's id reaches the listener with no
/// declaration first. Turned red by a session whose zid, key wire or pace is not the one selected.
#[test]
#[cfg(feature = "push")]
fn two_nodes_of_one_dictionary_exchange_a_put_by_id_from_an_address_zid() {
    let policy = shared_dictionary_policy();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = fixed_listener(&sim, policy, OpenKeyIds::shared(dictionary()));
        let heard = hear(&listener, "lab/**", WireKey::literal());
        let client = fixed_dialler(&sim, &listener, &endpoint, policy, dictionary());
        assert_eq!(
            &wz_capi_port::SessionApi::zid(&*client)[..8],
            &[10, 0, 0, 3, 0, 0, 0, 0],
            "the own address, then no listener's ports"
        );
        let (pacing, held) = client.policy_in_force().expect("the session is open");
        assert_eq!(held, policy);
        assert!(pacing.is_some(), "the replay is paced");
        client
            .publish_on_wire_all(
                "lab/rig/alpha",
                &WireKey::aliased(41, None),
                b"one",
                &remote(),
            )
            .expect("a put the link carries");
        sim.turns_until("the listener to hear the put", || {
            !heard.lock().unwrap().is_empty()
        });
        assert_eq!(*heard.lock().unwrap(), ["lab/rig/alpha"]);
    });
}

/// What a client's query by the id 43, which the client never declared, is answered with by the
/// time everything the listener sent before a mark has reached the client: the listener holds no
/// dictionary, so it cannot run the query, and `listener_policy` says whether it answers it at once.
/// The client puts a mark after the query on the same reliable link; the listener answers it with a
/// mark of its own, which the client is sent after any final the listener sent first.
#[cfg(all(feature = "push", feature = "queryable"))]
fn answered_past_the_dictionary(sim: &Sim, listener_policy: SessionPolicy) -> Vec<&'static str> {
    let (listener, endpoint) = fixed_listener(sim, listener_policy, OpenKeyIds::none());
    let marks = hear(&listener, "lab/mark", WireKey::literal());
    let client = stand_in_client(sim, &listener, &endpoint, WhatAmI::Client);
    client.send(Command::QueryById(9, 43, None));
    client.push("lab/mark", b"mark");
    sim.turns_until("the listener to hear the mark", || {
        !marks.lock().unwrap().is_empty()
    });
    listener
        .publish_on_wire_all("lab/back", &WireKey::literal(), b"back", &remote())
        .expect("a put the link carries");
    sim.turns_until("the client to be sent the mark back", || {
        client.seen(|seen| !seen.push_keys.is_empty())
    });
    client.seen(|seen| seen.answers.clone())
}

/// Under `query-unanswerable-final = empty-final` a query on an id of a dictionary the listener does
/// not hold, which no declaration will ever resolve, is answered at once with a final and no
/// reply. The CONTROL is the same listener under `query-unanswerable-final = none`,
/// zenoh-pico's, whose asker is told nothing. Turned red by a listener that leaves the asker to its timeout.
#[test]
#[cfg(all(feature = "push", feature = "queryable"))]
fn a_query_on_an_id_outside_the_dictionary_ends_at_once() {
    use wz_session_core::policy::QueryUnanswerableFinal;
    let mut policy = shared_dictionary_policy();
    policy
        .select_key_wire_form(KeyWireForm::Declared)
        .expect("a host build allows every value of the key-wire form");
    let mut silent = policy;
    silent
        .select_query_unanswerable_final(QueryUnanswerableFinal::None)
        .expect("policy-selection keeps every value in the test build's domain");
    each_seed(|seed| {
        assert_eq!(
            answered_past_the_dictionary(&Sim::new(seed), silent),
            [""; 0],
            "CONTROL: a listener told to say nothing sends nothing back"
        );
        assert_eq!(
            answered_past_the_dictionary(&Sim::new(seed), policy),
            ["final"]
        );
    });
}
