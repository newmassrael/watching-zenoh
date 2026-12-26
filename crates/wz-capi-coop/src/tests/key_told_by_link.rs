// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session under `declared-key-announce` `at-first-match` whose writes go to the links whose peer
//! declared their key alone (`write-filter-scope` `link`), read off what reaches each peer
//! (`tests::sim`): a key told for a match is told to the links of the peers that declared one, and
//! to each other link as its peer does; a message names the key by its id on the links that were
//! told it alone. Every test runs under each seed of its list. The keys are synthetic.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{FilteredPut, KeyHold, SessionApi, SessionDrive, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::{
    DeclaredKeyAnnounce, DeclaredKeyRetire, RedeclaredKeyAnnounce, SessionPolicy, WriteFilterScope,
};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::WhatAmI;

use super::plain_put::way_with;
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
    let at = host(2);
    let listener = sim
        .open_ip_keyed(
            at,
            super::client_config()
                .with(|config| crate::CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: super::config_zid(0xa1),
                    ..config
                })
                .listen(vec![format!("tcp/{at}:0")]),
            policy,
            crate::OpenKeyIds::none(),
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
    let zid = 0xc0 | last;
    let node = sim.tcp_stand_in_dialling_with(host(last), to, zid, WhatAmI::Peer, CatchAll::None);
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
        assert_eq!(s.undeclared_pushes, [], "a put the peer cannot resolve");
        s.push_keys.clone()
    })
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
            [],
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
/// asked with the key whole, told no key and sent no put, until it declares a subscriber too.
/// CONTROL: under `at-declare` both peers are told the key. Turned red by an Interest that names the
/// key by an id its link was not told (`SessionTables::names_filter_on`), or one that goes whole or
/// in a frame of its own where the key was told.
#[cfg(all(feature = "shared-key-ids", feature = "query", feature = "queryable"))]
#[test]
fn a_publisher_whose_peer_stands_is_declared_as_at_declare_declares_it() {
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

/// A publisher declared where its one peer's subscriber stands asks that peer's declarations once,
/// its filter's verdict and its key told off the one answer, as under `at-declare`, whose verdict
/// asks them once too; one with no subscriber standing asks them once, and holds its key back. Turned
/// red by a key that asks for itself (`Offer::passes_over` with no answer handed it), or a verdict
/// that asks again what the declaration asked (`SessionTables::peers_declare`).
#[cfg(feature = "std")]
#[test]
fn a_publishers_declaration_asks_its_peer_once() {
    use crate::engine::FACES_ASKED;
    use wz_session_core::link_restriction::EntityLinks;
    let ran = |seed, scope, announce, subscribes| {
        let sim = Sim::new(seed);
        let mut policy = policy_of(announce);
        policy.select_write_filter_scope(scope).expect(EVERY);
        let (listener, to) = listening(&sim, policy);
        let peer = dials(&sim, &listener, to, 3, 1);
        declares(&sim, &listener, &peer, 1, subscribes);
        let before = FACES_ASKED.get();
        let filter = listener
            .declare_row(
                "lab/x",
                super::filter_key(None),
                EntityLinks::ANY,
                super::publisher_ask(super::levels_to(Locality::Remote), true),
            )
            .expect("a session with ids left declares")
            .0
            .row_id();
        let asked = FACES_ASKED.get() - before;
        let shut = listener.write_filter_active(filter);
        sim.rest(&listener);
        (asked, shut, told(&peer).0.len())
    };
    each_seed(|seed| {
        for scope in [WriteFilterScope::Session, WriteFilterScope::Link] {
            for (subscribes, shut) in [("lab/**", false), ("other/**", true)] {
                let there = ran(seed, scope, DeclaredKeyAnnounce::AtDeclare, subscribes);
                assert_eq!(there, (1, shut, 1), "at-declare, {scope:?}, {subscribes}");
                let here = ran(seed, scope, DeclaredKeyAnnounce::AtFirstMatch, subscribes);
                let keys = usize::from(!shut);
                assert_eq!(here, (1, shut, keys), "{scope:?}, a peer on {subscribes}");
            }
        }
    });
}

/// A get that goes to every link names its key by its id to the link that was told it and whole to
/// the other. Turned red by a get that reads whether a link owes the key and not whether it was told
/// it (`Replays::names_on`).
#[cfg(feature = "query")]
#[test]
fn a_get_names_the_key_on_each_link_as_it_was_told() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, to) = listening(&sim, policy_of(DeclaredKeyAnnounce::AtFirstMatch));
        let first = dials(&sim, &listener, to, 3, 1);
        let second = dials(&sim, &listener, to, 4, 2);
        let (_hold, id, wire) = held(&listener, "lab/x");
        declares(&sim, &listener, &first, 1, "lab/**");
        let issued = listener.issue_get(
            &wz_capi_port::GetOrder::plain(
                "lab/x",
                &wire,
                wz_capi_port::GetOf::Query(super::get::remote_get().ask()),
            ),
            None,
            wz_capi_port::ReplyCallback::shared(|_: &wz_session_core::reply_sink::ReplyRef<'_>| {}),
        );
        assert!(issued.is_ok());
        sim.rest(&listener);
        let asked = |peer: &StandIn| {
            peer.seen(|s| {
                assert_eq!(s.undeclared_requests, []);
                s.request_wire.clone()
            })
        };
        assert_eq!(asked(&first), [(id, None)]);
        assert_eq!(asked(&second), [whole()]);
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
