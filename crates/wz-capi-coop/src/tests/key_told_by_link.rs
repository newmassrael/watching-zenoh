// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session under `declared-key-announce` `at-first-match` whose writes go to the links whose peer
//! declared their key alone (`write-filter-scope` `link`), read off what reaches each peer
//! (`tests::sim`): a key told for a match is told to the links of the peers that declared one, and
//! to each other link as its peer does; a message names the key by its id on the links that were
//! told it alone. Every test runs under each seed of its list. The keys are synthetic.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{KeyHold, SessionApi, SessionDrive, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::{
    DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce, SessionPolicy, WriteFilterScope,
};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::wire_id::ExprId;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine, Sim, StandIn};
use super::{CatchAll, Command, DoorPut};
use crate::EngineHold;

const EVERY: &str = "the test build's domain holds every value";

/// The defaults under `announce`, each write sent to the links whose peer declared its key alone.
fn policy_of(announce: DeclaredKeyAnnounce) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy.select_declared_key_announce(announce).expect(EVERY);
    policy
        .select_write_filter_scope(WriteFilterScope::Link)
        .expect(EVERY);
    policy
}

fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// A peer that listens, under `policy`, and where.
fn listening(sim: &Sim, policy: SessionPolicy) -> (EngineHold<IpEngine>, SocketAddr) {
    listening_with(sim, policy, crate::OpenKeyIds::none())
}

/// [`listening`], the session handed the dictionary `key_ids` states.
fn listening_with(
    sim: &Sim,
    policy: SessionPolicy,
    key_ids: crate::OpenKeyIds,
) -> (EngineHold<IpEngine>, SocketAddr) {
    let at = host(2);
    let listener = sim
        .open_ip_keyed(
            at,
            super::client_config()
                .with(|config| crate::CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{at}:0")]),
            policy,
            key_ids,
        )
        .expect("the session opens");
    let to = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound")
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    (listener, to)
}

/// A peer on the host `10.0.0.last` that dialled `listener` at `to`, whose `faces`th face it is, up.
fn dials(
    sim: &Sim,
    listener: &EngineHold<IpEngine>,
    to: SocketAddr,
    last: u8,
    faces: usize,
) -> StandIn {
    dials_as(sim, listener, to, last, faces, WhatAmI::Peer)
}

/// [`dials`], the node announcing itself a `whatami`.
fn dials_as(
    sim: &Sim,
    listener: &EngineHold<IpEngine>,
    to: SocketAddr,
    last: u8,
    faces: usize,
    whatami: WhatAmI,
) -> StandIn {
    let zid = 0xc0 | last;
    let node = sim.tcp_stand_in_dialling_with(host(last), to, zid, whatami, CatchAll::None);
    sim.reads_until(listener, "CONTROL: the node's face", || {
        sim.turn();
        listener.faces_up() == faces
    });
    sim.rest(listener);
    node
}

/// Have `peer` declare the subscriber `id` on `key`, taken by `listener`.
fn declares(
    sim: &Sim,
    listener: &EngineHold<IpEngine>,
    peer: &StandIn,
    id: u32,
    key: &'static str,
) {
    peer.send(Command::DeclareSubscriber(id, key));
    sim.rest(listener);
}

/// The key expressions `peer` was told, and those it was told went, by their ids.
fn told(peer: &StandIn) -> (Vec<u64>, Vec<u64>) {
    peer.seen(|s| (s.keyexprs.clone(), s.undeclared_keyexprs.clone()))
}

/// How each put that reached `peer` named its key.
fn named(peer: &StandIn) -> Vec<(u16, Option<String>)> {
    peer.seen(|s| {
        assert_eq!(
            s.undeclared_pushes,
            [] as [ExprId; 0],
            "a put the peer cannot resolve"
        );
        s.push_keys.clone()
    })
}

/// How each Interest that reached `peer` named its key, where the world keeps it.
fn interests(peer: &StandIn) -> Vec<(u16, Option<String>)> {
    #[cfg(all(feature = "shared-key-ids", feature = "query", feature = "queryable"))]
    return peer.seen(|s| s.interest_keys.clone());
    #[cfg(not(all(feature = "shared-key-ids", feature = "query", feature = "queryable")))]
    {
        let _ = peer;
        Vec::new()
    }
}

/// How the last Interest that reached `peer` named its key.
#[cfg(all(feature = "shared-key-ids", feature = "query", feature = "queryable"))]
fn asked(peer: &StandIn) -> (u16, Option<String>) {
    peer.seen(|s| s.interest_keys.last().cloned().expect("an Interest"))
}

/// The program's hold of `key`, its id and how a put names it.
fn held(listener: &EngineHold<IpEngine>, key: &str) -> (KeyHold, u16, WireKey) {
    let hold = listener
        .acquire_keyexpr(key)
        .expect("a session with ids left declares");
    let id = crate::tests::held_mapping(&hold);
    let wire = WireKey::aliased(id, None).at_row(hold.row());
    (hold, id, wire)
}

/// A put of the program's on `lab/x`, named by `wire`, sent to every link.
fn puts(sim: &Sim, listener: &EngineHold<IpEngine>, wire: &WireKey) {
    let options = PublishOptions::put().with_locality(Locality::Remote);
    listener
        .publish_on_wire_all("lab/x", wire, b"v", &options)
        .expect("a put the links carry");
    sim.rest(listener);
}

/// Declare a publisher on `key`, its Interest asking for an aggregated answer as zenoh-pico's does:
/// its write filter.
pub(super) fn publishes(listener: &IpEngine, key: &str) -> wz_capi_port::FilterId {
    listener
        .declare_row(
            key,
            super::filter_key(None),
            wz_session_core::link_restriction::EntityLinks::ANY,
            wz_session_core::session_tables::own_key::RowAsk::WriteFilter(
                &mut super::publisher_ask(super::levels_to(Locality::Remote), true),
            ),
        )
        .expect("a session with ids left declares")
        .0
        .row_id()
}

fn whole() -> (u16, Option<String>) {
    (0, Some("lab/x".to_owned()))
}

/// A key is told to the link of the peer that declared a subscriber on it, once, to another as its
/// peer does, and to neither a silent one nor one that comes up later; a put that goes to every link
/// names it whole while one of them was not told it; its going is told the links that were. Turned
/// red by a key told to every link for one peer's match (`Offer::passes_over`), a second match no
/// link is told for (`Declarations::next_matched_key`), a link told again, or a put that names the
/// key by its id to a link that was not told it (`Replays::names_to`).
#[test]
fn a_key_is_told_to_the_links_whose_peer_declared_it_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, to) = listening(&sim, policy_of(DeclaredKeyAnnounce::AtFirstMatch));
        let first = dials(&sim, &listener, to, 3, 1);
        let second = dials(&sim, &listener, to, 4, 2);
        let (hold, id, wire) = held(&listener, "lab/x");
        let keys = vec![u64::from(id)];
        sim.rest(&listener);
        assert_eq!((told(&first).0, told(&second).0), (vec![], vec![]));
        puts(&sim, &listener, &wire);

        declares(&sim, &listener, &first, 1, "lab/**");
        assert_eq!((told(&first).0, told(&second).0), (keys.clone(), vec![]));
        puts(&sim, &listener, &wire);

        declares(&sim, &listener, &second, 1, "lab/x");
        assert_eq!(
            (told(&first).0, told(&second).0),
            (keys.clone(), keys.clone())
        );
        puts(&sim, &listener, &wire);
        for peer in [&first, &second] {
            assert_eq!(named(peer), [whole(), whole(), (id, None)]);
        }

        let later = dials(&sim, &listener, to, 5, 3);
        assert_eq!(
            told(&later).0,
            [] as [u64; 0],
            "a link that comes up later is told none"
        );
        puts(&sim, &listener, &wire);
        assert_eq!(named(&later), [whole()]);
        assert_eq!(
            named(&first).last(),
            Some(&whole()),
            "one form for every link"
        );

        hold.release(&*listener);
        sim.rest(&listener);
        assert_eq!(told(&first), (keys.clone(), keys.clone()));
        assert_eq!(told(&second), (keys.clone(), keys));
        assert_eq!(told(&later), (vec![], vec![]));
    });
}

/// The declaration of an entity of the session's own names its key by the key's declaration, so it
/// tells the key to the links that were not told it, and to no other again. Turned red by a key told
/// by match that an entity finds told (`DeclareRules`' `told_for`), or one told again to a link that
/// holds it.
#[test]
fn a_subscriber_of_the_session_tells_the_key_to_the_links_left() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, to) = listening(&sim, policy_of(DeclaredKeyAnnounce::AtFirstMatch));
        let first = dials(&sim, &listener, to, 3, 1);
        let second = dials(&sim, &listener, to, 4, 2);
        let (hold, id, wire) = held(&listener, "lab/x");
        let keys = vec![u64::from(id)];
        declares(&sim, &listener, &first, 1, "lab/**");
        assert_eq!((told(&first).0, told(&second).0), (keys.clone(), vec![]));
        listener
            .declare_entity_on_wire(
                "lab/x",
                WireKey::aliased(id, None).at_row(hold.row()),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Remote,
                    wz_capi_port::SubscriberSink::shared(|_| {}),
                ),
            )
            .expect("the session declares the subscriber");
        sim.rest(&listener);
        assert_eq!((told(&first).0, told(&second).0), (keys.clone(), keys));
        for peer in [&first, &second] {
            assert_eq!(peer.seen(|s| s.subscribers.len()), 1);
        }
        puts(&sim, &listener, &wire);
        assert_eq!(named(&second), [(id, None)]);
    });
}

/// Where a peer's subscriber stands already, a publisher's declaration sends its peer what
/// `at-declare` sends it, in as many frames, and its puts after it; a peer that declared nothing is
/// asked with the key whole, told no key and, its answer ended, sent no put, until it declares a
/// subscriber too.
/// CONTROL: under `at-declare` both peers are told the key. Turned red by an Interest that names the
/// key by an id its link was not told (`SessionTables::names_filter_on`), or one that goes whole or
/// in a frame of its own where the key was told.
#[cfg(all(feature = "shared-key-ids", feature = "query", feature = "queryable"))]
#[test]
fn a_publisher_whose_peer_stands_is_declared_as_at_declare_declares_it() {
    use super::plain_put::way_with;
    use wz_capi_port::FilteredPut;
    each_seed(|seed| {
        let ran = |announce| {
            let sim = Sim::new(seed);
            let (listener, to) = listening(&sim, policy_of(announce));
            let first = dials(&sim, &listener, to, 3, 1);
            let second = dials(&sim, &listener, to, 4, 2);
            declares(&sim, &listener, &first, 1, "lab/**");
            let params = PublishOptions::put()
                .with_locality(Locality::Remote)
                .plain_put_params()
                .expect("a plain put");
            let (hold, filter) = way_with(&*listener, "lab/x", params, |_| ());
            let id = crate::tests::held_mapping(&hold);
            let bare = || {
                for _ in 0..2 {
                    let put = listener.put_bare(filter, b"v");
                    assert!(matches!(put, FilteredPut::Sent(Ok(_))));
                }
                sim.rest(&listener);
            };
            // Each peer ends its answer, before which a put goes to one that declared nothing.
            sim.rest(&listener);
            bare();
            let sent = |peer: &StandIn| {
                peer.seen(|s| {
                    let kinds = s.declared_kinds.clone();
                    (kinds, s.interest_keys.clone(), s.push_sns.clone())
                })
            };
            let to_first = (told(&first), sent(&first), named(&first));
            assert_eq!(named(&second), [], "its peer declared nothing");
            let to_second = (told(&second).0, asked(&second));
            declares(&sim, &listener, &second, 1, "lab/x");
            assert_eq!(told(&second).0, [u64::from(id)]);
            bare();
            for peer in [&first, &second] {
                assert_eq!(
                    named(peer)[named(peer).len() - 2..],
                    [(id, None), (id, None)]
                );
            }
            (id, to_first, to_second)
        };
        let (id, first, second) = ran(DeclaredKeyAnnounce::AtFirstMatch);
        let (at_declare, first_there, second_there) = ran(DeclaredKeyAnnounce::AtDeclare);
        assert_eq!(id, at_declare);
        assert_eq!(first, first_there, "the peer whose subscriber stood");
        assert_eq!(first.1 .1.last(), Some(&(id, None)));
        assert_eq!(second, (vec![], whole()));
        assert_eq!(second_there, (vec![u64::from(id)], (id, None)), "CONTROL");
    });
}

/// A publisher declared where its one peer's subscriber stands, and asked for its filter's verdict,
/// asks that peer's declarations once, the verdict and its key told off the one answer, as under
/// `at-declare`, whose verdict asks them once too: a subscriber around the key opens the filter,
/// which the peer has not answered, whatever other filter it answered. It asks them a second time
/// only where the verdict's answer is no, and the key, which none meets, is held back. Turned red by
/// a key that asks for itself (`Offer::passes_over` with no answer handed it), a verdict that asks
/// again what the declaration asked (`SessionTables::peers_meet`), or a filter read by equality for
/// another one's answer (`Peers::declares_asked`).
#[cfg(feature = "std")]
#[test]
fn a_publishers_declaration_asks_its_peer_once() {
    use crate::engine::FACES_ASKED;
    let ran = |seed, scope, announce, subscribes, answers: bool| {
        let sim = Sim::new(seed);
        let mut policy = policy_of(announce);
        policy.select_write_filter_scope(scope).expect(EVERY);
        let (listener, to) = listening(&sim, policy);
        let peer = dials(&sim, &listener, to, 3, 1);
        if answers {
            // The peer answers this filter's Interest, whether or not the build's own peers answer.
            publishes(&listener, "lab/first");
            sim.rest(&listener);
            let asked = peer.seen(|s| s.interest_ids.last().copied());
            let interest = asked.expect("the filter's Interest");
            peer.send(Command::AnswerSubscriber(interest, 9, "lab/first"));
            sim.rest(&listener);
        }
        declares(&sim, &listener, &peer, 1, subscribes);
        let (keys, before) = (told(&peer).0.len(), FACES_ASKED.get());
        let filter = publishes(&listener, "lab/x");
        // The filter is judged for the first that asks.
        let shut = listener.write_filter_active(filter);
        let asked = FACES_ASKED.get() - before;
        sim.rest(&listener);
        (asked, shut, told(&peer).0.len() - keys)
    };
    each_seed(|seed| {
        for scope in [WriteFilterScope::Session, WriteFilterScope::Link] {
            for (subscribes, answers, shut, asks) in [
                ("lab/**", false, false, 1),
                ("lab/x", true, false, 1),
                ("lab/**", true, false, 1),
                ("other/**", true, true, 2),
            ] {
                let there = ran(
                    seed,
                    scope,
                    DeclaredKeyAnnounce::AtDeclare,
                    subscribes,
                    answers,
                );
                let case = format!("{scope:?}, {subscribes}, answers {answers}");
                assert_eq!(there, (1, shut, 1), "at-declare, {case}");
                let here = ran(
                    seed,
                    scope,
                    DeclaredKeyAnnounce::AtFirstMatch,
                    subscribes,
                    answers,
                );
                let keys = usize::from(subscribes != "other/**");
                assert_eq!(here, (asks, shut, keys), "{case}");
            }
        }
    });
}

/// What stands of the key a publisher is declared on before it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    /// Nothing: its declaration is the key's first.
    Nothing,
    /// Another publisher of the session holds it, told.
    Held,
    /// The dictionary each node was opened with names it.
    #[cfg(feature = "shared-key-ids")]
    InDictionary,
}

/// The id the dictionary names `lab/x` by.
#[cfg(feature = "shared-key-ids")]
const DICTIONARY_ID: u16 = 40;

/// The dictionary `before` states, `policy` naming the keys by it and each node of `sim` that is no
/// router holding it too.
fn key_ids(sim: &Sim, before: Before, policy: &mut SessionPolicy) -> crate::OpenKeyIds {
    #[cfg(feature = "shared-key-ids")]
    if before == Before::InDictionary {
        policy
            .select_key_wire_form(wz_session_core::policy::KeyWireForm::Shared)
            .expect(EVERY);
        let ids = wz_session_core::shared_key_ids::KeyIds::new([(DICTIONARY_ID, "lab/x")])
            .expect("a valid dictionary");
        sim.stand_ins_hold(ids.clone());
        return crate::OpenKeyIds::shared(ids);
    }
    let _ = (sim, before, policy);
    crate::OpenKeyIds::none()
}

/// Once a publisher is declared while a subscriber that meets its key stands, its peer holds the
/// key: told inside the declaration, before the session reads anything more, where it was not
/// told before; told nothing more by a session of `once` where another publisher holds it; and
/// told nothing at all where the dictionary both nodes hold names it, under either value of the
/// policy. Its puts name the key by its id in the session's own space, with no text, once the peer's
/// answer opens the filter, for a subscriber of the key itself and one of a key around it alike, as
/// its filter's Interest does (`SessionTables::names_filter_on`). All
/// of it as `at-declare` does, with the same ids in the same order, each time the publisher is let
/// go of and declared again, whatever the key's retraction and its telling again say. Turned red by
/// a key that waits for the answer its filter's Interest asks (`SessionTables::peers_meet`), or one
/// held again that the peer is told nothing of where `at-declare` tells it.
#[test]
fn a_key_with_a_match_is_told_inside_each_declaration_as_at_declare_tells_it() {
    const CYCLES: usize = 3;
    let ran = |seed, announce, scope, retire, again, subscribes, before| {
        let sim = Sim::new(seed);
        let mut policy = policy_of(announce);
        policy.select_write_filter_scope(scope).expect(EVERY);
        policy.select_declared_key_retire(retire).expect(EVERY);
        policy.select_redeclared_key_announce(again).expect(EVERY);
        let ids = key_ids(&sim, before, &mut policy);
        let (listener, to) = listening_with(&sim, policy, ids);
        let peer = dials(&sim, &listener, to, 3, 1);
        declares(&sim, &listener, &peer, 1, subscribes);
        if before == Before::Held {
            publishes(&listener, "lab/x");
            sim.rest(&listener);
        }
        (0..CYCLES)
            .map(|_| {
                let filter = publishes(&listener, "lab/x");
                for _ in 0..16 {
                    sim.turn();
                }
                let inside = told(&peer).0;
                sim.rest(&listener);
                let interest = peer.seen(|s| *s.interest_ids.last().expect("an Interest"));
                peer.send(Command::AnswerSubscriber(interest, 9, "lab/x"));
                sim.rest(&listener);
                for _ in 0..2 {
                    let _ = listener.put_bare(filter, b"v");
                }
                sim.rest(&listener);
                listener.undeclare_write_filter(filter);
                peer.send(Command::PushThenUndeclareSubscriber(9, "quiet/x", b"v"));
                sim.rest(&listener);
                let puts = peer.seen(|s| s.push_keys.clone());
                (inside, puts, told(&peer), interests(&peer))
            })
            .collect::<Vec<_>>()
    };
    let befores = [
        Before::Nothing,
        Before::Held,
        #[cfg(feature = "shared-key-ids")]
        Before::InDictionary,
    ];
    let check = |seed, scope, retire, again, subscribes, before| {
        let under = |announce| ran(seed, announce, scope, retire, again, subscribes, before);
        let here = under(DeclaredKeyAnnounce::AtFirstMatch);
        let case = format!("{scope:?}, {retire:?}, {again:?}, {subscribes}, {before:?}");
        assert_eq!(here, under(DeclaredKeyAnnounce::AtDeclare), "{case}");
        for (cycle, (inside, puts, ..)) in here.iter().enumerate() {
            let id = match before {
                #[cfg(feature = "shared-key-ids")]
                Before::InDictionary => {
                    assert!(inside.is_empty(), "{case}: told {inside:?}");
                    u64::from(DICTIONARY_ID)
                }
                _ => *inside.last().expect("told inside the declaration"),
            };
            assert_eq!(puts.len(), 2 * (cycle + 1), "{case}");
            assert!(
                puts[2 * cycle..]
                    .iter()
                    .all(|(put, rest)| u64::from(*put) == id && rest.is_none()),
                "{case}: a put named {puts:?}, told {inside:?}"
            );
        }
        if before == Before::Held && again == RedeclaredKeyAnnounce::Once {
            let told = here[CYCLES - 1].0.len();
            assert_eq!(told, 1, "{case}: the key held is told once");
        }
    };
    each_seed(|seed| {
        for scope in [WriteFilterScope::Session, WriteFilterScope::Link] {
            for retire in [DeclaredKeyRetire::AtUndeclare, DeclaredKeyRetire::AtClose] {
                for again in [RedeclaredKeyAnnounce::Once, RedeclaredKeyAnnounce::Again] {
                    for subscribes in ["lab/x", "lab/**"] {
                        for before in befores {
                            check(seed, scope, retire, again, subscribes, before);
                        }
                    }
                }
            }
        }
    });
}

/// A publisher on a key the dictionary of both nodes names asks its peer as often as under
/// `at-declare`, and tells it nothing, whether or not the peer's subscriber meets the key: there is
/// nothing to tell, so nothing is looked for. Turned red by a key of the dictionary made to wait for
/// a match no link is told of (`SessionTables::held_by_peers`).
#[cfg(all(feature = "std", feature = "shared-key-ids"))]
#[test]
fn a_key_of_the_dictionary_is_declared_with_no_look_for_a_match() {
    use crate::engine::FACES_ASKED;
    let ran = |seed, scope, announce, subscribes| {
        let sim = Sim::new(seed);
        let mut policy = policy_of(announce);
        policy.select_write_filter_scope(scope).expect(EVERY);
        let ids = key_ids(&sim, Before::InDictionary, &mut policy);
        let (listener, to) = listening_with(&sim, policy, ids);
        let peer = dials(&sim, &listener, to, 3, 1);
        // The final it answers this filter's Interest with makes the peer one that answers them.
        publishes(&listener, "lab/first");
        sim.rest(&listener);
        declares(&sim, &listener, &peer, 1, subscribes);
        let (keys, before) = (told(&peer).0, FACES_ASKED.get());
        publishes(&listener, "lab/x");
        let asked = FACES_ASKED.get() - before;
        sim.rest(&listener);
        assert_eq!(told(&peer).0, keys, "a key both hold is told to none");
        asked
    };
    each_seed(|seed| {
        for scope in [WriteFilterScope::Session, WriteFilterScope::Link] {
            for subscribes in ["lab/x", "lab/**", "other/**"] {
                let [here, there] = [
                    DeclaredKeyAnnounce::AtFirstMatch,
                    DeclaredKeyAnnounce::AtDeclare,
                ]
                .map(|announce| ran(seed, scope, announce, subscribes));
                assert_eq!(here, there, "{scope:?}, {subscribes}");
            }
        }
    });
}

/// A key the dictionary names waits for a match all the same where a peer that stands does not hold
/// the dictionary, as a router does not: that peer is told it as it declares what meets it, and not
/// before, and a peer that holds it never. The CONTROL is `at-declare`, which tells the router at the
/// declaration. Turned red by a session that asks one face alone whether it holds the dictionary
/// (`FacesStanding::all_share_ids`).
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_key_of_the_dictionary_waits_where_a_peer_does_not_hold_it() {
    let ran = |seed, scope, announce| {
        let sim = Sim::new(seed);
        let mut policy = policy_of(announce);
        policy.select_write_filter_scope(scope).expect(EVERY);
        let ids = key_ids(&sim, Before::InDictionary, &mut policy);
        let (listener, to) = listening_with(&sim, policy, ids);
        let peer = dials(&sim, &listener, to, 3, 1);
        let router = dials_as(&sim, &listener, to, 4, 2, WhatAmI::Router);
        publishes(&listener, "lab/x");
        sim.rest(&listener);
        let before = told(&router).0;
        declares(&sim, &listener, &router, 1, "lab/**");
        assert_eq!(
            told(&peer).0,
            [] as [u64; 0],
            "a peer that holds the dictionary"
        );
        (before, told(&router).0)
    };
    let id = vec![u64::from(DICTIONARY_ID)];
    each_seed(|seed| {
        for scope in [WriteFilterScope::Session, WriteFilterScope::Link] {
            let here = ran(seed, scope, DeclaredKeyAnnounce::AtFirstMatch);
            assert_eq!(here, (vec![], id.clone()), "{scope:?}");
            let there = ran(seed, scope, DeclaredKeyAnnounce::AtDeclare);
            assert_eq!(there, (id.clone(), id.clone()), "CONTROL: {scope:?}");
        }
    });
}

/// A publisher's Interest names its key by an id only on a link that holds it: the publisher's own
/// key, told by its declaration to the one link whose peer's subscriber stood, goes whole to the
/// other. CONTROL: under `at-declare` both links are told the key and asked by its id. Turned red by
/// an Interest that takes the key for told on a link its telling passed over
/// (`Declarations::tell_made`).
#[cfg(all(feature = "shared-key-ids", feature = "query", feature = "queryable"))]
#[test]
fn a_publishers_own_key_goes_whole_to_the_link_that_was_not_told_it() {
    let ran = |seed, announce| {
        let sim = Sim::new(seed);
        let (listener, to) = listening(&sim, policy_of(announce));
        let first = dials(&sim, &listener, to, 3, 1);
        let second = dials(&sim, &listener, to, 4, 2);
        declares(&sim, &listener, &first, 1, "lab/**");
        publishes(&listener, "lab/x");
        sim.rest(&listener);
        [first, second].map(|peer| (told(&peer).0.len(), asked(&peer).1))
    };
    each_seed(|seed| {
        let by_id = (1, None);
        assert_eq!(
            ran(seed, DeclaredKeyAnnounce::AtFirstMatch),
            [by_id.clone(), (0, whole().1)]
        );
        assert_eq!(
            ran(seed, DeclaredKeyAnnounce::AtDeclare),
            [by_id.clone(), by_id],
            "CONTROL"
        );
    });
}

/// Where a router stands beside a peer that holds the dictionary, a publisher on a key of the
/// dictionary that the program held first, and the router was told for its match, asks both by the
/// dictionary's id: the peer was told nothing and holds the id all the same. A router says what an
/// Interest asks for alone, so another publisher's asks for its subscriber. Turned red by an
/// Interest whose key goes as the tables name it and not as its link does (`send_interest`).
#[cfg(all(feature = "shared-key-ids", feature = "query", feature = "queryable"))]
#[test]
fn a_dictionarys_key_is_asked_for_by_its_id_where_its_peer_holds_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut policy = policy_of(DeclaredKeyAnnounce::AtFirstMatch);
        let ids = key_ids(&sim, Before::InDictionary, &mut policy);
        let (listener, to) = listening_with(&sim, policy, ids);
        let peer = dials(&sim, &listener, to, 3, 1);
        let router = dials_as(&sim, &listener, to, 4, 2, WhatAmI::Router);
        publishes(&listener, "lab/other");
        let (_hold, id, _) = held(&listener, "lab/x");
        assert_eq!(id, DICTIONARY_ID, "CONTROL: the dictionary's own id");
        sim.rest(&listener);
        let holds = || told(&router).0.contains(&u64::from(id));
        assert!(!holds(), "CONTROL: told for no match yet");
        declares(&sim, &listener, &router, 1, "lab/**");
        assert!(holds(), "CONTROL: told for its match");
        publishes(&listener, "lab/x");
        sim.rest(&listener);
        assert_eq!(told(&peer).0, [] as [u64; 0]);
        assert_eq!((asked(&peer), asked(&router)), ((id, None), (id, None)));
    });
}

/// A publisher's key of the dictionary, declared where each peer holds it, is told to a router that
/// comes up later as its link does, and asked for as there, as under `at-declare`. Turned red by
/// such a key left for the router to match (`SessionTables::declare_keyexpr_on`).
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_dictionarys_key_is_told_a_router_that_comes_up_later() {
    let ran = |seed, scope, announce| {
        let sim = Sim::new(seed);
        let mut policy = policy_of(announce);
        policy.select_write_filter_scope(scope).expect(EVERY);
        let ids = key_ids(&sim, Before::InDictionary, &mut policy);
        let (listener, to) = listening_with(&sim, policy, ids);
        let peer = dials(&sim, &listener, to, 3, 1);
        publishes(&listener, "lab/x");
        sim.rest(&listener);
        let router = dials_as(&sim, &listener, to, 4, 2, WhatAmI::Router);
        (told(&peer).0, told(&router).0, interests(&router))
    };
    each_seed(|seed| {
        for scope in [WriteFilterScope::Session, WriteFilterScope::Link] {
            let here = ran(seed, scope, DeclaredKeyAnnounce::AtFirstMatch);
            assert_eq!(
                here.0,
                [] as [u64; 0],
                "{scope:?}: a peer that holds the dictionary"
            );
            assert_eq!(here.1, [u64::from(DICTIONARY_ID)], "{scope:?}");
            let there = ran(seed, scope, DeclaredKeyAnnounce::AtDeclare);
            assert_eq!(here, there, "{scope:?}");
        }
    });
}

/// A group told the session's keys is told one with the first link whose peer matches it, and not
/// again as another link's peer does, nor as an entity of the session's own names it, whose
/// declaration alone goes there. CONTROL: under `at-declare` it is told the key as it is held.
/// Turned red by a group told a key once for each link (`Replays::announce`), or an entity's
/// declaration that takes every key for told to none before (`Legs::names_to_all`).
#[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
#[test]
fn a_group_is_told_a_key_once_with_the_first_link_that_matches() {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::world_group::{open_member_under, GROUP_AT};
    use wz_capi_port::group::GroupDeclarations;
    let second_at = SocketAddr::new(host(3), 7447);
    let ran = |seed, announce| {
        let sim = Sim::new(seed);
        // Peers, which declare what no Interest asked for.
        let [first, second] = [(STAND_IN_AT, 0xc3), (second_at, 0xc4)]
            .map(|(at, zid)| sim.stand_in_announcing(at, zid, WhatAmI::Peer, CatchAll::None));
        let engine = open_member_under(
            &sim,
            SESSION_HOST,
            0xa1,
            |config| {
                config.set_dial([format!("udp/{STAND_IN_AT}")]);
                config.groups[0].declarations = GroupDeclarations::Mapped;
            },
            |policy| {
                policy.select_declared_key_announce(announce).expect(EVERY);
                policy
                    .select_write_filter_scope(WriteFilterScope::Link)
                    .expect(EVERY);
            },
        );
        engine
            .attach_face(&format!("udp/{second_at}"))
            .expect("the second peer is dialled");
        sim.reads_until(&engine, "both links to be up", || engine.faces_up() == 2);
        sim.rest(&engine);
        let sent = |step: &dyn Fn()| {
            let before = sim.sent_to_group(GROUP_AT);
            step();
            sim.rest(&engine);
            sim.sent_to_group(GROUP_AT) - before
        };
        let hold = core::cell::RefCell::new(None);
        let steps = [
            sent(&|| *hold.borrow_mut() = engine.acquire_keyexpr("lab/x").ok()),
            sent(&|| first.send(Command::DeclareSubscriber(1, "lab/**"))),
            sent(&|| second.send(Command::DeclareSubscriber(1, "lab/x"))),
            sent(&|| {
                let hold = hold.borrow();
                let hold = hold.as_ref().expect("a session with ids left declares");
                let wire = WireKey::aliased(crate::tests::held_mapping(hold), None);
                let made = engine.declare_entity_on_wire(
                    "lab/x",
                    wire.at_row(hold.row()),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Remote,
                        wz_capi_port::SubscriberSink::shared(|_| {}),
                    ),
                );
                assert!(made.is_ok());
            }),
        ];
        assert_eq!((told(&first).0.len(), told(&second).0.len()), (1, 1));
        steps
    };
    each_seed(|seed| {
        assert_eq!(ran(seed, DeclaredKeyAnnounce::AtFirstMatch), [0, 1, 0, 1]);
        assert_eq!(
            ran(seed, DeclaredKeyAnnounce::AtDeclare),
            [1, 0, 0, 1],
            "CONTROL"
        );
    });
}

/// A get that goes to every link names its key whole while one of them was not told it, and by its
/// id once each was. Turned red by a get that reads whether a link owes the key and not whether it
/// was told it (`Replays::names_to`), or one that names a key told by match whole for good.
#[cfg(feature = "query")]
#[test]
fn a_get_names_the_key_by_its_id_once_each_link_was_told_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, to) = listening(&sim, policy_of(DeclaredKeyAnnounce::AtFirstMatch));
        let first = dials(&sim, &listener, to, 3, 1);
        let second = dials(&sim, &listener, to, 4, 2);
        let (_hold, id, wire) = held(&listener, "lab/x");
        declares(&sim, &listener, &first, 1, "lab/**");
        let asks = || {
            let issued = listener.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "lab/x",
                    &wire,
                    wz_capi_port::GetOf::Query(super::get::remote_get().ask()),
                ),
                None,
                wz_capi_port::ReplyCallback::shared(
                    |_: &wz_session_core::reply_sink::ReplyRef<'_>| {},
                ),
            );
            assert!(issued.is_ok());
            sim.rest(&listener);
        };
        asks();
        let asked = |peer: &StandIn| {
            peer.seen(|s| {
                assert_eq!(s.undeclared_requests, [] as [ExprId; 0]);
                s.request_wire.clone()
            })
        };
        assert_eq!(
            (asked(&first), asked(&second)),
            (vec![whole()], vec![whole()])
        );
        declares(&sim, &listener, &second, 1, "lab/x");
        asks();
        let both = vec![whole(), (id, None)];
        assert_eq!((asked(&first), asked(&second)), (both.clone(), both));
    });
}

/// Under `at-close` a key let go of stays with the link that was told it, whose peer is told nothing
/// as the program declares it again; a link whose peer declares a subscriber then is told it. Turned
/// red by a key held again that counts as told to every link (`SessionTables::declare_keyexpr_on`),
/// or one let go of that is retracted (`give_back_hold`).
#[test]
fn a_key_kept_to_the_close_is_told_to_the_links_left_as_they_match() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let mut policy = policy_of(DeclaredKeyAnnounce::AtFirstMatch);
        policy
            .select_declared_key_retire(DeclaredKeyRetire::AtClose)
            .expect(EVERY);
        policy
            .select_redeclared_key_announce(RedeclaredKeyAnnounce::Once)
            .expect(EVERY);
        let (listener, to) = listening(&sim, policy);
        let first = dials(&sim, &listener, to, 3, 1);
        let second = dials(&sim, &listener, to, 4, 2);
        let (hold, id, _) = held(&listener, "lab/x");
        let keys = vec![u64::from(id)];
        declares(&sim, &listener, &first, 1, "lab/**");
        hold.release(&*listener);
        sim.rest(&listener);
        assert_eq!(told(&first), (keys.clone(), vec![]), "kept to the close");
        let (_hold, again, wire) = held(&listener, "lab/x");
        sim.rest(&listener);
        assert_eq!(again, id);
        assert_eq!((told(&first).0, told(&second).0), (keys.clone(), vec![]));
        puts(&sim, &listener, &wire);
        assert_eq!(
            (named(&first), named(&second)),
            (vec![whole()], vec![whole()])
        );
        declares(&sim, &listener, &second, 1, "lab/x");
        assert_eq!((told(&first).0, told(&second).0), (keys.clone(), keys));
        puts(&sim, &listener, &wire);
        assert_eq!(named(&second).last(), Some(&(id, None)));
        SessionDrive::close(&*listener);
    });
}
