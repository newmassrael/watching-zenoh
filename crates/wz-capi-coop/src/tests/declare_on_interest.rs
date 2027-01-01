// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session under the `south-on-interest` value of `key-declaration-demand` (the
//! `keyexpr-declare-on-interest` capability), read off what reaches a node that dialled it
//! (`tests::sim`): a peer listening is told nothing of its key expressions until it names a key
//! by one, as zenoh tells a face (`zenoh/src/net/routing/dispatcher/resource.rs` @
//! `pub fn decl_key(res: &Arc<Resource>, face: &mut Arc<FaceState>) -> WireExpr<'static> {`); to
//! a client, a node it stands north of, it names the key whole until the client asks for key
//! expressions that match it, and by its declaration, told just before, once it did; to a router,
//! which stands north of it, it tells the declaration just before its first use whatever was
//! asked. The CONTROL is the same session under `every-link`, zenoh-pico's value, which tells
//! every link each key expression as it is made. Every test runs under each seed of its list.
//! The keys are synthetic.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{SessionApi, WireKey};
use wz_session_core::interest_build::InterestKinds;
use wz_session_core::locality::Locality;
#[cfg(feature = "interest-answer")]
use wz_session_core::policy::{EntityKeyDeclaration, InterestAnswer};
use wz_session_core::policy::{KeyDeclarationDemand, SessionPolicy};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::session_actions::InterestAsk;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine, Sim, StandIn};
use super::{client_config, config_zid, CatchAll, Command};
use crate::{CoopConfig, EngineHold};

/// The node that dials the listener.
const NODE: u8 = 0xc1;

/// The Interest the node asks with.
const ASKED: u64 = 9;

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// The defaults, with `demand` as the session's key-declaration-demand.
fn policy_of(demand: KeyDeclarationDemand) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_key_declaration_demand(demand)
        .expect("a build with keyexpr-declare-on-interest allows both values");
    policy
}

/// An Interest in the key expressions and the subscribers on a key, those that stand now and those
/// to come, as a zenoh session asks one for each publisher it declares
/// (`zenoh/src/api/session.rs` @ `options: InterestOptions::KEYEXPRS + InterestOptions::SUBSCRIBERS,`).
fn keys_and_subscribers() -> InterestAsk {
    InterestAsk {
        kinds: InterestKinds::KEYEXPRS | InterestKinds::SUBSCRIBERS,
        current: true,
        future: true,
        aggregate: false,
    }
}

/// A peer listening under `demand` and the node `whatami` that dialled it, its face up.
fn listening(
    sim: &Sim,
    demand: KeyDeclarationDemand,
    whatami: WhatAmI,
) -> (EngineHold<IpEngine>, StandIn) {
    let listener = listener_of(sim, policy_of(demand));
    let node = dialled_by(sim, &listener, whatami);
    (listener, node)
}

/// A peer listening under `policy`, which no node dialled yet.
fn listener_of(sim: &Sim, policy: SessionPolicy) -> EngineHold<IpEngine> {
    let at = host(2);
    sim.open_ip_keyed(
        at,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{at}:0")]),
        policy,
        crate::OpenKeyIds::none(),
    )
    .expect("the session opens")
}

/// The node `whatami` that dialled `listener`, whose first face it is, once that face is up.
fn dialled_by(sim: &Sim, listener: &EngineHold<IpEngine>, whatami: WhatAmI) -> StandIn {
    let endpoint = crate::tests::listened(listener)
        .pop()
        .expect("one port is bound");
    let to: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let node = sim.tcp_stand_in_dialling_with(host(3), to, NODE, whatami, CatchAll::Held);
    sim.reads_until(listener, "CONTROL: the node's face", || {
        sim.turn();
        listener.faces_up() == 1
    });
    node
}

fn remote() -> PublishOptions<'static> {
    PublishOptions::put().with_locality(Locality::Remote)
}

/// What the node `whatami` was sent by a listener under `demand`, with the ids of its two
/// declarations: the node first asks as `asks` says (its Interest, and whether it ends it before
/// the puts), then the listener declares `lab/unused` and `lab/used`, puts twice on `lab/used`
/// by its declaration, lets both go and puts a mark by its text, which reaches the node after
/// everything the link was sent before it. The node hears both puts on `lab/used` whatever the
/// value.
fn wire_under(
    seed: u64,
    demand: KeyDeclarationDemand,
    whatami: WhatAmI,
    asks: Option<(&'static str, bool)>,
) -> (Vec<(&'static str, u64)>, u64, u64) {
    let sim = Sim::new(seed);
    let (listener, node) = listening(&sim, demand, whatami);
    if let Some((key, ended)) = asks {
        node.send(Command::Ask(ASKED, keys_and_subscribers(), key));
        sim.rest(&listener);
        if ended {
            node.send(Command::EndInterest(ASKED));
            sim.rest(&listener);
        }
    }
    let unused = listener
        .acquire_keyexpr("lab/unused")
        .expect("a session with ids left declares");
    let used = listener
        .acquire_keyexpr("lab/used")
        .expect("a session with ids left declares");
    let (unused_id, used_id) = (
        u64::from(crate::tests::held_mapping(&unused)),
        u64::from(crate::tests::held_mapping(&used)),
    );
    let wire = WireKey::aliased(crate::tests::held_mapping(&used), None).at_row(used.row());
    for value in [b"one", b"two"] {
        listener
            .publish_on_wire_all("lab/used", &wire, value, &remote())
            .expect("a put the link carries");
    }
    used.release(&*listener);
    unused.release(&*listener);
    listener
        .publish_on_wire_all("lab/mark", &WireKey::literal(), b"mark", &remote())
        .expect("a put the link carries");
    sim.reads_until(&listener, "the node to hear the mark", || {
        sim.turn();
        node.seen(|s| s.samples.iter().any(|(key, _)| key == "lab/mark"))
    });
    assert_eq!(
        node.seen(|s| s
            .samples
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<Vec<_>>()),
        [
            ("lab/used".to_owned(), b"one".to_vec()),
            ("lab/used".to_owned(), b"two".to_vec()),
            ("lab/mark".to_owned(), b"mark".to_vec()),
        ],
        "the node resolves each put's key"
    );
    (node.seen(|s| s.on_use_wire.clone()), unused_id, used_id)
}

/// The order a link told `lab/used` just before its first use is sent the declarations and puts
/// of [`wire_under`] in.
fn told_on_use(used: u64) -> Vec<(&'static str, u64)> {
    vec![
        ("keyexpr", used),
        ("push", used),
        ("push", used),
        ("undeclare-keyexpr", used),
        ("push", 0),
    ]
}

/// Every key named whole: what a link told no key expression is sent of [`wire_under`].
const WHOLE: [(&str, u64); 3] = [("push", 0), ("push", 0), ("push", 0)];

/// A client that asked for no key expressions is told none and sent every key whole; one that
/// asked for key expressions that match none of the listener's is sent them whole as well. Turned
/// red by a link told a declaration when the session makes it (`tells_nothing`), or one told at
/// its first use where its peer asked for no key that matches it (`named_on_use`).
#[test]
fn a_peer_names_its_keys_whole_to_a_client_that_asked_for_none_of_them() {
    each_seed(|seed| {
        let (wire, _, _) = wire_under(
            seed,
            KeyDeclarationDemand::SouthOnInterest,
            WhatAmI::Client,
            None,
        );
        assert_eq!(wire, WHOLE, "a client that asked for nothing");
        let (wire, _, _) = wire_under(
            seed,
            KeyDeclarationDemand::SouthOnInterest,
            WhatAmI::Client,
            Some(("other/**", false)),
        );
        assert_eq!(wire, WHOLE, "a client that asked for other keys");
    });
}

/// A client that asked for key expressions matching `lab/used` is told it just before the first
/// put that names it, and never told `lab/unused`, which no message names; the retraction goes
/// where the declaration went. Turned red by an Interest the link does not keep
/// (`note_key_interest`), or a key told whole where it was asked for.
#[test]
fn a_peer_tells_a_client_a_key_it_asked_for_just_before_its_first_put() {
    each_seed(|seed| {
        let (wire, _, used) = wire_under(
            seed,
            KeyDeclarationDemand::SouthOnInterest,
            WhatAmI::Client,
            Some(("lab/**", false)),
        );
        assert_eq!(wire, told_on_use(used));
    });
}

/// A client that asks for key expressions once the link is up is told those the peer made before
/// it: under `zenoh`'s `entity-key-declaration` a subscriber declared by its key's text stands on
/// the declaration of that key's prefix, which the client is told just before the subscriber that
/// answers its Interest, and the put that follows names its key by the same one. CONTROL: under
/// `zenoh-pico`'s value, whose rule the entity's own door states, the subscriber is named as its
/// caller named it, whole. Turned red by an entity declared by its text with the policy not read
/// (`KeyStated::ruled` in `Session::declare_row_ruled`), or by an answer that names each
/// entity whole (`LinkAnswer::on_own_key`).
#[cfg(feature = "interest-answer")]
#[test]
fn a_client_that_asks_is_told_the_key_an_entity_was_declared_on_before_the_link() {
    each_seed(|seed| {
        for keys in [EntityKeyDeclaration::Zenoh, EntityKeyDeclaration::ZenohPico] {
            let mut policy = policy_of(KeyDeclarationDemand::SouthOnInterest);
            if policy.select_entity_key_declaration(keys).is_err() {
                continue;
            }
            // The peer tells the client what it asks for and nothing before, as zenoh's does.
            policy
                .select_interest_answer(InterestAnswer::On)
                .expect("a build with interest-answer allows both values");
            let sim = Sim::new(seed);
            let listener = listener_of(&sim, policy);
            listener
                .declare_entity_on_wire(
                    "lab/used/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        wz_capi_port::SubscriberSink::shared(
                            |_: &wz_session_core::sink::SampleRef<'_>| {},
                        ),
                    ),
                )
                .expect("an open session declares a subscriber");
            let used = listener
                .acquire_keyexpr("lab/used")
                .expect("a session with ids left declares");
            let id = u64::from(crate::tests::held_mapping(&used));
            let node = dialled_by(&sim, &listener, WhatAmI::Client);
            node.send(Command::Ask(ASKED, keys_and_subscribers(), "lab/**"));
            sim.rest(&listener);
            let wire = WireKey::aliased(crate::tests::held_mapping(&used), None).at_row(used.row());
            listener
                .publish_on_wire_all("lab/used", &wire, b"one", &remote())
                .expect("a put the link carries");
            sim.reads_until(&listener, "the node to hear the put", || {
                sim.turn();
                node.seen(|s| s.samples.iter().any(|(key, _)| key == "lab/used"))
            });
            let own = keys == EntityKeyDeclaration::Zenoh;
            let named = [
                ("keyexpr", id),
                ("subscriber", if own { id } else { 0 }),
                ("push", id),
            ];
            let want = if own {
                named
            } else {
                [named[1], named[0], named[2]]
            };
            assert_eq!(node.seen(|s| s.on_use_wire.clone()), want, "{keys:?}");
            used.release(&*listener);
        }
    });
}

/// A subscriber of the session's own messages alone, which no peer is told of, declares no key
/// under `zenoh`'s `entity-key-declaration`, as upstream's session declares none for the queryables of
/// its own admin space (`zenoh/src/api/admin.rs` @ `Locality::SessionLocal,`). CONTROL: one that hears
/// the peers declares its key's prefix, and lets go of it as it ends. Turned red by the policy ruling
/// the key of an entity told to no peer (`Session::declare_entity_on_links`).
#[test]
fn an_entity_told_to_no_peer_declares_no_key() {
    each_seed(|seed| {
        let mut policy = policy_of(KeyDeclarationDemand::SouthOnInterest);
        if policy
            .select_entity_key_declaration(EntityKeyDeclaration::Zenoh)
            .is_err()
        {
            return;
        }
        let sim = Sim::new(seed);
        let listener = listener_of(&sim, policy);
        let declare = |origin| {
            let sink =
                wz_capi_port::SubscriberSink::shared(|_: &wz_session_core::sink::SampleRef<'_>| {});
            let ask = wz_capi_port::ListenerAsk::subscriber(origin, sink);
            listener
                .declare_entity_on_wire("lab/own/**", WireKey::literal(), None, ask)
                .expect("an open session declares a subscriber")
        };
        let keys = || -> Vec<String> {
            let declared = listener.keyexpr_declarations().into_iter();
            declared.map(|(_, key)| key).collect()
        };
        let _own = declare(Locality::SessionLocal);
        assert_eq!(keys(), [""; 0]);
        let heard = declare(Locality::Any);
        assert_eq!(keys(), ["lab/own"], "CONTROL");
        listener.undeclare_entity(heard.id);
        assert_eq!(keys(), [""; 0], "CONTROL");
    });
}

/// An Interest the client ended asks for nothing more: the keys go whole again. Turned red by an
/// Interest kept past its end.
#[test]
fn a_peer_names_its_keys_whole_to_a_client_whose_interest_ended() {
    each_seed(|seed| {
        let (wire, _, _) = wire_under(
            seed,
            KeyDeclarationDemand::SouthOnInterest,
            WhatAmI::Client,
            Some(("lab/**", true)),
        );
        assert_eq!(wire, WHOLE);
    });
}

/// A router stands north of a peer: it is told a key expression just before its first use, with
/// no Interest asked, and never one no message names. Turned red by a link to a node north of the
/// session gated on what it asked (`LinkEnds::stands_north`), or told every declaration as it is made.
#[test]
fn a_peer_tells_a_router_a_key_just_before_its_first_put_unasked() {
    each_seed(|seed| {
        let (wire, _, used) = wire_under(
            seed,
            KeyDeclarationDemand::SouthOnInterest,
            WhatAmI::Router,
            None,
        );
        assert_eq!(wire, told_on_use(used));
    });
}

/// CONTROL: under `every-link` a client that asked for nothing is told both declarations as the
/// session makes them, before any put, and both are retracted.
#[test]
fn every_link_tells_a_client_every_key_as_it_is_made() {
    each_seed(|seed| {
        let (wire, unused, used) =
            wire_under(seed, KeyDeclarationDemand::EveryLink, WhatAmI::Client, None);
        assert_eq!(
            wire,
            [
                ("keyexpr", unused),
                ("keyexpr", used),
                ("push", used),
                ("push", used),
                ("undeclare-keyexpr", used),
                ("undeclare-keyexpr", unused),
                ("push", 0),
            ]
        );
    });
}
