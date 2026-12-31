// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session under `declared-key-announce` `at-first-match`, read off what reaches its peers
//! (`tests::sim`): a publisher's key, a querier's and one the program only declared are told as a
//! peer first declares a subscriber or a queryable they reach, to every link, once, and a put or a
//! get before that names its key whole. The CONTROL is the same session under `at-declare`,
//! upstream's form, which tells each key as the program declares it. Every test runs under each
//! seed of its list. The keys are synthetic.

use wz_capi_port::{FilteredPut, SessionApi, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::{DeclaredKeyAnnounce, SessionPolicy};
use wz_session_core::publish_options::PublishOptions;

use super::plain_put::way_with;
use super::sim::{each_seed, Sim, StandIn};
use super::{CatchAll, Command, DoorPut};

/// The defaults, with `announce` as the session's `declared-key-announce`.
fn policy_of(announce: DeclaredKeyAnnounce) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_declared_key_announce(announce)
        .expect("a host build allows every value of the policy");
    policy
}

fn remote() -> PublishOptions<'static> {
    PublishOptions::put().with_locality(Locality::Remote)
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
            [] as [wz_session_core::wire_id::ExprId; 0],
            "a put the peer cannot resolve"
        );
        s.push_keys.clone()
    })
}

/// A publisher's key is told as the peer first declares a subscriber on it, not as the publisher is
/// declared nor for a subscriber on another key, once however many follow, and its puts name it from
/// then on, their plan's among them. Its undeclaration retracts it once. CONTROL: under `at-declare`
/// the key is told with no subscriber. Turned red by a write filter that tells its key whatever the
/// policy (`SessionTables::declare`'s `held_back`), a peer's declaration no held-back key is
/// read against (`SessionTables::held_back_reached`), a match no hold's end owes
/// (`Declarations::write_verdicts_at`), or a key told again for each subscriber.
#[test]
fn a_publishers_key_is_told_as_a_peer_first_declares_a_subscriber_on_it() {
    each_seed(|seed| {
        for announce in [
            DeclaredKeyAnnounce::AtDeclare,
            DeclaredKeyAnnounce::AtFirstMatch,
        ] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_under(sim.config(), policy_of(announce));
            let params = remote().plain_put_params().expect("a plain put");
            let (hold, filter) = way_with(&*engine, "lab/x", params, |filter| {
                router.send(Command::DeclareSubscriber(1, "other/**"));
                sim.rest(&engine);
                match announce {
                    DeclaredKeyAnnounce::AtFirstMatch => {
                        assert_eq!(told(&router).0, [] as [u64; 0])
                    }
                    _ => assert_eq!(told(&router).0.len(), 1, "CONTROL: told as it is declared"),
                }
                router.send(Command::DeclareSubscriber(2, "lab/**"));
                sim.reads_until(&engine, "the filter to open", || {
                    !engine.write_filter_active(filter)
                });
                sim.rest(&engine);
            });
            let id = crate::tests::held_mapping(&hold);
            let keys = vec![u64::from(id)];
            assert_eq!(told(&router).0, keys, "{announce:?}: told for the match");
            router.send(Command::DeclareSubscriber(3, "lab/x"));
            sim.rest(&engine);
            for _ in 0..3 {
                assert!(matches!(
                    engine.put_bare(filter, b"v"),
                    FilteredPut::Sent(Ok(_))
                ));
            }
            sim.rest(&engine);
            assert_eq!(named(&router), [const { None }; 3].map(|rest| (id, rest)));
            engine.undeclare_write_filter(filter);
            hold.release(&*engine);
            sim.rest(&engine);
            assert_eq!(told(&router), (keys.clone(), keys), "{announce:?}");
        }
    });
}

/// A key no peer's declaration reaches is never told: a put on it goes whole and its going sends
/// nothing. Turned red by a key the program declared told with no match
/// (`Declarations::tells_matched`), or a retraction of one no peer was told.
#[test]
fn a_key_no_peer_declares_on_is_never_told() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        router.send(Command::DeclareSubscriber(1, "other/**"));
        let engine = sim.open_under(sim.config(), policy_of(DeclaredKeyAnnounce::AtFirstMatch));
        sim.rest(&engine);
        let hold = engine
            .acquire_keyexpr("lab/x")
            .expect("a session with ids left declares");
        let wire = WireKey::aliased(crate::tests::held_mapping(&hold), None).at_row(hold.row());
        engine
            .publish_on_wire_all("lab/x", &wire, b"v", &remote())
            .expect("a put the link carries");
        hold.release(&*engine);
        sim.rest(&engine);
        assert_eq!(told(&router), (vec![], vec![]));
        assert_eq!(named(&router), [(0, Some("lab/x".to_owned()))]);
    });
}

/// A key declared once a peer's subscriber stands is told as it is declared, the program's own, which
/// begins the subscriber's key, and a publisher's: a put on a key it begins names it by its id.
/// Turned red by a declaration that reads no peer (`SessionTables::peers_meet`,
/// `Declarations::tells_matched`), or by a match that reads the held-back key alone and not those
/// beneath it (`KeyRule::Beneath`).
#[test]
fn a_key_declared_after_the_peers_subscriber_is_told_at_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_under(sim.config(), policy_of(DeclaredKeyAnnounce::AtFirstMatch));
        router.send(Command::DeclareSubscriber(1, "lab/a/b"));
        sim.rest(&engine);
        let begins = engine
            .acquire_keyexpr("lab")
            .expect("a session with ids left declares");
        let id = crate::tests::held_mapping(&begins);
        let wire = WireKey::aliased(id, Some("/a/b".to_owned())).at_row(begins.row());
        engine
            .publish_on_wire_all("lab/a/b", &wire, b"v", &remote())
            .expect("a put the link carries");
        sim.rest(&engine);
        assert_eq!(told(&router).0, [u64::from(id)]);
        assert_eq!(named(&router), [(id, Some("/a/b".to_owned()))]);

        let params = remote().plain_put_params().expect("a plain put");
        let (publishers, _) = way_with(&*engine, "lab/a/b", params, |_| ());
        sim.rest(&engine);
        let publishers = u64::from(crate::tests::held_mapping(&publishers));
        assert_eq!(told(&router).0, [u64::from(id), publishers]);
    });
}

/// A key the program holds with no publisher on it is told as a peer first declares a subscriber
/// beneath it. Turned red by held-back keys read by the write filters' rule alone
/// (`ObserverTables::watches_declared`).
#[test]
fn a_key_the_program_only_holds_is_told_for_a_subscriber_beneath_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_under(sim.config(), policy_of(DeclaredKeyAnnounce::AtFirstMatch));
        let hold = engine
            .acquire_keyexpr("lab")
            .expect("a session with ids left declares");
        sim.rest(&engine);
        assert_eq!(
            told(&router).0,
            [] as [u64; 0],
            "CONTROL: nobody reads it yet"
        );
        router.send(Command::DeclareSubscriber(1, "lab/a"));
        sim.rest(&engine);
        let id = u64::from(crate::tests::held_mapping(&hold));
        assert_eq!(told(&router).0, [id]);
    });
}

/// A querier's key is told as the peer declares a queryable on it. Turned red by a match that reads
/// the subscribers alone (`peer_reaches`).
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "local-queryable"
))]
#[test]
fn a_queriers_key_is_told_as_a_peer_declares_a_queryable_on_it() {
    use wz_capi_port::FilterPlane;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_under(sim.config(), policy_of(DeclaredKeyAnnounce::AtFirstMatch));
        let hold = engine
            .acquire_keyexpr("lab/q")
            .expect("a session with ids left declares");
        let id = crate::tests::held_mapping(&hold);
        engine
            .declare_write_filter(
                FilterPlane::Queryables {
                    complete_required: false,
                },
                "lab/q",
                &WireKey::aliased(id, None).at_row(hold.row()),
                Some(wz_session_core::declare_form::InterestAsk {
                    mapping_id: 0,
                    suffix: Some("lab/q"),
                    aggregate: false,
                }),
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares");
        sim.rest(&engine);
        assert_eq!(
            told(&router).0,
            [] as [u64; 0],
            "CONTROL: nothing answers it yet"
        );
        router.send(Command::DeclareQueryable(1, "lab/**", false));
        sim.rest(&engine);
        assert_eq!(told(&router).0, [u64::from(id)]);
    });
}

/// A match one peer gives a key tells it to every link, the one of a peer that declared nothing
/// among them, and to a link that comes up later. Turned red by a key told to the peer that declared
/// alone (`Declarations::tell_matched_keys`), or one a later link's replay passes over.
#[cfg(feature = "listen")]
#[test]
fn a_match_on_one_link_tells_the_key_to_every_link_and_to_a_later_one() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_session_core::WhatAmI;

    let host = |last| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    each_seed(move |seed| {
        let sim = Sim::new(seed);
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
                policy_of(DeclaredKeyAnnounce::AtFirstMatch),
                crate::OpenKeyIds::none(),
            )
            .expect("the session opens");
        let to: SocketAddr = crate::tests::listened(&listener)
            .pop()
            .expect("one port is bound")
            .trim_start_matches("tcp/")
            .parse()
            .expect("a tcp endpoint names an address");
        let dials = |last: u8, faces| {
            let zid = 0xc0 | last;
            let node =
                sim.tcp_stand_in_dialling_with(host(last), to, zid, WhatAmI::Peer, CatchAll::None);
            sim.reads_until(&listener, "CONTROL: the node's face", || {
                sim.turn();
                listener.faces_up() == faces
            });
            node
        };
        let (declares, silent) = (dials(3, 1), dials(4, 2));
        let hold = listener
            .acquire_keyexpr("lab/x")
            .expect("a session with ids left declares");
        sim.rest(&listener);
        assert_eq!((told(&declares).0, told(&silent).0), (vec![], vec![]));
        declares.send(Command::DeclareSubscriber(1, "lab/**"));
        let keys = vec![u64::from(crate::tests::held_mapping(&hold))];
        sim.reads_until(&listener, "both to be told the key", || {
            sim.turn();
            told(&declares).0 == keys && told(&silent).0 == keys
        });
        let later = dials(5, 3);
        sim.reads_until(&listener, "the later link to be told the key", || {
            sim.turn();
            told(&later).0 == keys
        });
        assert_eq!((told(&declares).0, told(&silent).0), (keys.clone(), keys));
    });
}

/// A matching listener's callback that puts as it is told the match names its key by the id told just
/// before it. Turned red by the listener told ahead of the key (`Session::tell_matching`).
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_put_from_the_matching_listeners_call_names_the_key() {
    use std::sync::Arc;
    use wz_capi_port::{FilterPlane, MatchingSink};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_under(sim.config(), policy_of(DeclaredKeyAnnounce::AtFirstMatch));
        let hold = engine
            .acquire_keyexpr("lab/x")
            .expect("a session with ids left declares");
        let id = crate::tests::held_mapping(&hold);
        let wire = Arc::new(WireKey::aliased(id, None).at_row(hold.row()));
        let puts = engine.clone();
        let listener = engine
            .declare_matching_listener(
                FilterPlane::Subscribers,
                "lab/x",
                MatchingSink::shared(move |matching| {
                    if matching {
                        puts.publish_on_wire_all("lab/x", &wire, b"v", &remote())
                            .expect("a put the link carries");
                    }
                }),
                false,
            )
            .expect("a session with rows left declares");
        sim.rest(&engine);
        router.send(Command::DeclareSubscriber(1, "lab/**"));
        sim.rest(&engine);
        assert_eq!(told(&router).0, [u64::from(id)]);
        assert_eq!(named(&router), [(id, None)]);
        // The sink holds the session, which the listener's going lets go of.
        engine.undeclare_matching_listener(listener);
    });
}

/// A session's read that takes the peer's declaration, beside another thread's puts, every schedule
/// of them run by the model checker in the simulated world of its first seed.
#[cfg(all(feature = "threads", feature = "model"))]
mod searches {
    use super::super::sim::every_schedule;
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use wz_capi_port::SessionDrive;
    use wz_host_sync::model::scope;
    use wz_session_core::qos::CongestionControl;

    /// More steps than the session needs to take the declaration that waits at its host.
    const STEPS: usize = 8;

    /// Puts of a publisher while the session's read tells its key for the peer's match: each names
    /// the key whole or by an id told before it, and one made once the key is told names it by its
    /// id. CONTROL: a schedule in which a put went whole between the filter's opening and the
    /// telling. Turned red by a key named by its id that no link was told
    /// (`Declarations::tell_matched_keys`), or by one told twice.
    #[test]
    fn a_put_beside_the_telling_names_a_told_key_and_by_its_id_after_it() {
        let whole = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&whole);
        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine =
                sim.open_ip_under(sim.config(), policy_of(DeclaredKeyAnnounce::AtFirstMatch));
            // Blocking, so that a put that meets the read's send waits for it and is not dropped.
            let params = remote()
                .with_congestion_control(CongestionControl::Block)
                .plain_put_params()
                .expect("a plain put");
            let (hold, filter) = way_with(&*engine, "lab/x", params, |_| ());
            sim.rest(&engine);
            router.send(Command::DeclareSubscriber(1, "lab/**"));
            sim.turns_to_rest();
            scope(|threads| {
                let reads = threads.spawn(|| {
                    for _ in 0..STEPS {
                        SessionDrive::step_once(&*engine, 0).expect("the session steps");
                    }
                });
                let puts = threads.spawn(|| {
                    for _ in 0..3 {
                        let _ = engine.put_bare(filter, b"beside");
                    }
                });
                reads.join();
                puts.join();
            });
            assert!(
                !engine.write_filter_active(filter),
                "CONTROL: the read took the declaration"
            );
            sim.rest(&engine);
            let beside = named(&router).len();
            assert!(matches!(
                engine.put_bare(filter, b"after"),
                FilteredPut::Sent(Ok(_))
            ));
            sim.rest(&engine);
            let id = crate::tests::held_mapping(&hold);
            assert_eq!(told(&router).0, [u64::from(id)], "told once");
            let named = named(&router);
            assert_eq!(named[beside..], [(id, None)], "a put after the telling");
            for put in &named[..beside] {
                if *put != (id, None) {
                    assert_eq!(*put, (0, Some("lab/x".to_owned())));
                    whole.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        assert!(
            seen.load(Ordering::Relaxed) > 0,
            "CONTROL: a put between the filter's opening and the telling"
        );
    }
}
