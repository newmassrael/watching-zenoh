// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tokens on a key with a chunk that begins with `@`, which no wildcard stands for: such a key is asked
//! for by a datagram of its own, which the group may lose alone. The node answers as zenoh-pico's do
//! (`vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_interest(`): what it is
//! asked for, and nothing where it is asked to say its own again.

use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::wireexpr_resolve::id_and_suffix;

use super::*;

const APART: &str = "demo/@one/held";
const FRESH: &str = "demo/@one/fresh";

/// The key each of the session's Interests since the last time they were read names its tokens by, with
/// its id.
fn asked_on(world: &Hears) -> Vec<(u64, String)> {
    let (mut named, mut on) = (Vec::new(), Vec::new());
    let said = world.network.datagrams.lock().unwrap();
    for (_, datagram) in &said[world.read..] {
        walk_datagram(datagram, |message| match message {
            Some(NetworkMessage::Declare(declare)) => {
                if let DeclareVariantIn::CodecZenohDeclKexpr(of) = &declare.body {
                    if let (0, Some(key)) = id_and_suffix(&of.keyexpr.body) {
                        named.push((of.id, key.to_owned()));
                    }
                }
            }
            Some(NetworkMessage::Interest(asked)) => {
                let body = wz_session_core::interest_build::interest_body(&asked.header_c_or_f);
                let Some(number) = body.as_ref().and_then(|body| {
                    let key = body.keyexpr.as_option()?;
                    Some(u64::from(id_and_suffix(&key.body).0))
                }) else {
                    return;
                };
                let key = named.iter().rfind(|(id, _)| *id == number);
                let (_, key) = key.expect("a number the datagram declared ahead");
                on.push((asked.interest_id, key.clone()));
            }
            _ => {}
        });
    }
    on
}

/// The node goes on for `ms`, and answers what it is asked but for the next `lost` of the asks on a key
/// apart, whose datagrams the group loses: how many were made.
fn goes_on_as_pico(world: &mut Hears, node: &mut Living, ms: u64, lost: &mut usize) -> usize {
    goes_on_losing(world, node, ms, |_, apart| {
        let loses = apart && *lost > 0;
        *lost -= usize::from(loses);
        loses
    })
}

/// The same, where the group loses each ask that `loses` is true of, which is told whether it is on a key
/// apart.
fn goes_on_losing(
    world: &mut Hears,
    node: &mut Living,
    ms: u64,
    mut loses: impl FnMut(Ask, bool) -> bool,
) -> usize {
    let mut apart = 0;
    for ms in 1..=ms {
        world.passes_heard(1);
        if ms % BEACON_MS == 0 {
            node.beacons(world);
        }
        let on = asked_on(world);
        for ask in world.takes_asked() {
            let key = on.iter().find(|on| on.0 == ask.id).map(|on| on.1.as_str());
            let of_apart = key.is_some_and(|key| key.contains('@'));
            apart += usize::from(of_apart);
            if loses(ask, of_apart) {
                continue;
            }
            if ask.again {
                continue;
            }
            let holds = node.holds.clone().into_iter().filter(|_| ask.tokens);
            for held in holds.filter(|(_, held)| match key {
                Some(key) if of_apart => key == *held,
                _ => !held.contains('@'),
            }) {
                node.says(world, true, |sn| token(sn, held, Some(ask.id)));
            }
            node.says(world, true, |sn| ends(sn, ask.id));
        }
    }
    apart
}

/// A session that hears the tokens of [`WATCHED`] and those of each of two keys apart, and a node that holds
/// `held`, all of it told and asked for no more.
fn settled_apart(held: &[(u64, &'static str)]) -> (Hears, Living) {
    settled_in(Hears::opens_deaf(LEASE_MS), held)
}

/// The same in `world`, whose session hears none yet.
fn settled_in(world: Hears, held: &[(u64, &'static str)]) -> (Hears, Living) {
    let mut world = [WATCHED, APART, FRESH]
        .into_iter()
        .fold(world, |world, key| world.watches_on(key, true));
    world.passes(1_500);
    let mut node = Living::begins(&world, NODE, OLD_AT, false);
    for _ in 0..10 {
        node.says(&world, true, |sn| ends(sn, OTHERS));
    }
    for &held in held {
        node.declares(&world, held, true);
    }
    goes_on_as_pico(&mut world, &mut node, 3 * LEASE_MS, &mut 0);
    let told = world.takes_told();
    assert_eq!(told.len(), held.len(), "CONTROL: each once: {told:?}");
    goes_on_as_pico(&mut world, &mut node, LEASE_MS, &mut 0);
    assert_eq!(world.takes_told(), [], "CONTROL: nothing more is told");
    (world, node)
}

/// A token that stands on a key apart is told nothing of where something of its node was missed and the
/// group loses the ask on that key, and not the one on every other: the end of the answer to this one is no
/// end of what the first was to be answered with. The CONTROLs are that the key was asked for, and that the
/// node was asked for it once more. Turned red by the end of one ask read as the end of each made with it
/// (`GroupNotes::answer_ended`).
#[test]
fn a_token_whose_ask_alone_is_lost_is_not_told_gone() {
    let (mut world, mut node) = settled_apart(&[(1, APART), (2, OLD)]);
    node.next += 1;
    let mut lost = 1;
    let asked = goes_on_as_pico(&mut world, &mut node, 3 * LEASE_MS, &mut lost);
    assert_eq!(lost, 0, "CONTROL: the ask on the key was made");
    assert_eq!(world.takes_told(), []);
    assert!(asked > 2, "CONTROL: the two keys, and again: {asked}");
    SessionDrive::close(&*world.session);
}

/// A token on a key apart whose first word the group lost, and then the ask for it, is told in the end: the
/// ask it lost is made again, as its answer did not end. The CONTROL is that token told where no ask is
/// lost. Turned red by the end of the other ask read as the end of both (`GroupNotes::answer_ended`).
#[test]
fn a_token_lost_with_the_ask_for_it_is_told_in_the_end() {
    for loses in [0, 1, 2] {
        let (mut world, mut node) = settled_apart(&[(1, APART), (2, OLD)]);
        node.declares(&world, (3, FRESH), false);
        let mut lost = loses;
        goes_on_as_pico(&mut world, &mut node, 3 * LEASE_MS, &mut lost);
        assert_eq!(lost, 0, "CONTROL: {loses} asks on the keys were made");
        assert_eq!(
            kinds(&world.takes_told()),
            [(Put, FRESH)],
            "{loses} asks lost"
        );
        SessionDrive::close(&*world.session);
    }
}

/// A node whose one token is on a key apart is known by its answer to that ask to answer whole, so what it
/// took back unheard is told gone by the end of its next. Turned red by a token that names the ask on a key
/// apart taken for one in answer to another's (`GroupNotes::answers_ask`).
#[test]
fn a_node_that_holds_a_token_apart_alone_is_known_to_answer() {
    let (mut world, mut node) = settled_apart(&[(1, APART)]);
    node.next += 1;
    goes_on_as_pico(&mut world, &mut node, LEASE_MS, &mut 0);
    assert_eq!(world.takes_told(), [], "CONTROL: it stands, and is said so");
    node.takes_back(&world, 1, false);
    goes_on_as_pico(&mut world, &mut node, 3 * LEASE_MS, &mut 0);
    assert_eq!(kinds(&world.takes_told()), [(Delete, APART)]);
    SessionDrive::close(&*world.session);
}

/// A subscriber its node took back unheard is told gone by the answers to the asks that are for it, though
/// the group loses every ask for the tokens on the keys apart, which the same turns make ahead of them. The
/// CONTROL is one on a key apart that stands, and whose own asks are lost: the end of the others tells
/// nothing of it. Turned red by the end of what the members subscribe to read as one only where the asks
/// for their tokens ended too, or the ask on its own key did not (`GroupNotes::answer_ended`).
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push"
))]
#[test]
fn a_subscriber_is_told_gone_by_the_asks_for_it_alone() {
    const PLAIN: &str = "demo/plain/held";
    for (key, stands) in [(PLAIN, false), (APART, false), (APART, true)] {
        let case = format!("{key}, stands {stands}");
        let (mut world, mut node) = settled_apart(&[(1, APART), (2, OLD)]);
        world.watches_subscribers(key);
        node.says(&world, true, |sn| {
            says(sn, Kind::Subscriber, (3, key), None)
        });
        let told = world.takes_told();
        assert_eq!(kinds(&told), [(Put, key)], "CONTROL: {case}");
        // What it says next goes unheard: the end of its subscriber, where that no longer stands.
        node.next += 1;
        let mut lost = 0;
        goes_on_losing(&mut world, &mut node, 3 * LEASE_MS, |ask, apart| {
            let loses = apart && ask.tokens != stands;
            lost += usize::from(loses);
            loses
        });
        assert!(lost > 0, "CONTROL: {case}: the asks were made");
        let told = world.takes_told();
        let gone = [(Delete, key)];
        let expected: &[_] = if stands { &[] } else { &gone };
        assert_eq!(kinds(&told), expected, "{case}");
        SessionDrive::close(&*world.session);
    }
}

/// A session whose rules refuse it the ask on one of the keys apart waits for the answers to the others
/// alone: what the node took back unheard is told gone by the end of its answer. Turned red by an ask that
/// was not made taken for one made (`AskedApart::made`).
#[cfg(feature = "access-acl-multicast")]
#[test]
fn a_key_apart_the_rules_refuse_is_waited_for_by_none() {
    use wz_router_core::interceptor::AclMessage;
    use wz_session_core::policy::GovernMulticast;

    for (denied, held) in [(APART, FRESH), (FRESH, APART)] {
        let rules = crate::tests::group_rules::sending_none(
            denied,
            vec![AclMessage::LivelinessQuery, AclMessage::LivelinessToken],
        );
        let config = member_config(1, GROUP).with(|config| crate::CoopConfig {
            traffic_policy: Some(rules),
            ..config
        });
        let mut policy = SessionPolicy::defaults();
        policy
            .select_govern_multicast(GovernMulticast::On)
            .expect("a build carrying access-acl-multicast admits it on");
        let world = Hears::joins_under(config, LEASE_MS, policy);
        let (mut world, mut node) = settled_in(world, &[(1, held), (2, OLD)]);
        node.takes_back(&world, 2, false);
        let asked = goes_on_as_pico(&mut world, &mut node, LEASE_MS, &mut 0);
        assert_eq!(asked, 1, "CONTROL: {denied} is not asked for");
        assert_eq!(kinds(&world.takes_told()), [(Delete, OLD)], "{denied}");
        SessionDrive::close(&*world.session);
    }
}
