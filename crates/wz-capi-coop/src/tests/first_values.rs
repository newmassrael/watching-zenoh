// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a listener hears of publishers that write from the moment they are declared, while the
//! session tells its declarations one at a time (the `declaration-sync-pacing` policy): each
//! publisher's write filter asks its peer an Interest in a turn of its own, so for some turns a
//! filter has asked nothing yet, or has no answer, while another's is answered. A value that a
//! filter holds back then is answered as sent and heard by nobody. A querier's filter asks and is
//! answered so too, and one that shuts again beside a queryable that stands asks it nothing more.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{FilterId, FilterPlane, QueryableSink, SessionApi, SubscriberSink, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::limits::SessionLimits;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{
    DeclarationSyncFinalInBurst, DeclarationSyncPacing, InitialPushRemote, InterestAnswer,
    InterestFuture, SessionPolicy,
};
use wz_session_core::query_sink::QueryRef;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::declaration_pace::{snapshots, INTERVAL_MS};
use super::sim::{each_seed, HandedSession, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::{CoopConfig, InitialFinal};

/// Where the listener takes its peers.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the publishers' session dials from.
const DIALLER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The publishers' keys, each under the listener's one subscriber.
const KEYS: [&str; 5] = [
    "demo/door/0",
    "demo/door/1",
    "demo/door/2",
    "demo/door/3",
    "demo/door/4",
];

/// How many values each publisher writes, one every [`PUT_EVERY_MS`]: past the turn that asks the
/// last publisher's Interest.
const VALUES: u8 = 200;
const PUT_EVERY_MS: u64 = 2;

/// The publisher and the number of each value heard.
type Heard = Arc<Mutex<Vec<(u8, u8)>>>;

/// A session on `host` in `role` that tells its declarations at the pace of `policy` and `limits`,
/// dialling or taking its peers at [`LISTENER_AT`].
fn open(
    sim: &Sim,
    host: IpAddr,
    role: WhatAmI,
    (policy, limits): (SessionPolicy, SessionLimits),
) -> HandedSession {
    let listens = host == SESSION_HOST;
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: role,
            initial_final: InitialFinal::EVERY_PEER_LINK,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(if listens { 0xa1 } else { 0xc1 }),
            ..asks
        })
        .under(limits);
    let at = vec![format!("tcp/{LISTENER_AT}")];
    let config = if listens {
        config.listen(at)
    } else {
        config.dial(at)
    };
    // The dialler's program is back from its open before the link is up, so what it declares first
    // waits for the link and leaves in the turns that tell a new peer everything.
    sim.hand(sim.open_ip_begun_on(host, config, policy))
}

/// Subscribe `session` to `key`, what it hears kept in `heard`.
fn subscribe(session: &HandedSession, key: &str, heard: Heard) {
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    heard
                        .lock()
                        .unwrap()
                        .push((sample.payload[0], sample.payload[1]));
                }),
            ),
        )
        .expect("a session with ids left declares");
}

/// The runs of numbers without a gap heard of `publisher`: the first and the last of each.
fn runs(heard: &[(u8, u8)], publisher: u8) -> Vec<(u8, u8)> {
    let mut runs: Vec<(u8, u8)> = Vec::new();
    for number in heard
        .iter()
        .filter(|(of, _)| *of == publisher)
        .map(|&(_, number)| number)
    {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == number => *last = number,
            _ => runs.push((number, number)),
        }
    }
    runs
}

/// Declare on `session` the write filter of an entity on `key`, held by `holds`, that `plane` counts
/// for. A client asks for an aggregated answer and a peer of peers alone asks nothing, as
/// zenoh-pico's publishers and queriers do.
fn filter_on(
    session: &HandedSession,
    role: WhatAmI,
    plane: FilterPlane,
    key: &'static str,
    mapping_id: wz_session_core::wire_id::ExprId,
) -> FilterId {
    let ask = (role == WhatAmI::Client).then_some(InterestAsk {
        mapping_id,
        suffix: None,
        aggregate: true,
    });
    session
        .declare_write_filter(
            plane,
            key,
            &WireKey::aliased(mapping_id, None),
            ask,
            Locality::Any,
            None,
        )
        .expect("a row is free")
        .id
}

/// The policies and limits of both sessions: a pace of one declaration a turn, a listener that
/// answers its peers' Interests and pushes what it declares as `push` says.
fn stated(push: InitialPushRemote) -> (SessionPolicy, SessionLimits) {
    let (mut policy, limits) =
        snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off);
    let kept = "a test build keeps each value of the policy";
    policy
        .select_interest_answer(InterestAnswer::On)
        .expect(kept);
    policy
        .select_interest_future(InterestFuture::On)
        .expect(kept);
    policy.select_initial_push_remote(push).expect(kept);
    (policy, limits)
}

/// Five publishers and five queriers of a session in `role` write and ask from their declaration on
/// to a listener that answers its peers' Interests and pushes what it declares as `push` says,
/// `others` subscribers declared before the one that hears them and the queryable.
fn every_value_is_heard(role: WhatAmI, push: InitialPushRemote, others: usize) {
    if !ReplayPacing::REACHABLE {
        return;
    }
    let (policy, limits) = stated(push);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = open(&sim, SESSION_HOST, WhatAmI::Peer, (policy, limits));
        for at in 0..others {
            subscribe(&listener, &format!("demo/other/{at}"), Heard::default());
        }
        let heard = Heard::default();
        subscribe(&listener, "demo/door/*", Arc::clone(&heard));
        listener
            .declare_entity_on_wire(
                "demo/door/*",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    QueryableSink::shared(
                        |_query: &QueryRef<'_>,
                         _row: wz_capi_port::QueryRow,
                         _queryable: wz_capi_port::QblId| {},
                    ),
                ),
            )
            .expect("a session with ids left declares");
        let dialler = open(&sim, DIALLER_HOST, role, (policy, limits));
        let mut holds = Vec::new();
        let (publishers, queriers): (Vec<FilterId>, Vec<FilterId>) = KEYS
            .iter()
            .map(|key| {
                let hold = dialler
                    .acquire_keyexpr(key)
                    .expect("a session with ids left declares");
                let mapping_id = crate::tests::held_mapping(&hold);
                holds.push(hold);
                let filter = |plane| filter_on(&dialler, role, plane, key, mapping_id);
                (
                    filter(FilterPlane::Subscribers),
                    filter(FilterPlane::Queryables {
                        complete_required: false,
                    }),
                )
            })
            .unzip();
        let params = wz_session_core::publish_options::PublishOptions::put()
            .plain_put_params()
            .expect("a plain put");
        // The value each publisher was first matched before, a status and not what is let through.
        let mut matched = [None; KEYS.len()];
        // The values before which each querier was matched, and whether it asked its peer before.
        let mut asks = [false; KEYS.len()];
        let mut asked: [Vec<u8>; KEYS.len()] = Default::default();
        for number in 1..=VALUES {
            for (at, &filter) in queriers.iter().enumerate() {
                let held = dialler.holds_back(filter);
                asks[at] |= !held;
                assert!(
                    !(asks[at] && held),
                    "{role:?} {push:?} after {others} others, seed {seed:#x}: querier {at} asks \
                     nobody before value {number}, matched before {:?}",
                    asked[at]
                );
                if !dialler.write_filter_active(filter) {
                    asked[at].push(number);
                }
            }
            for (at, &filter) in publishers.iter().enumerate() {
                if matched[at].is_none() && !dialler.write_filter_active(filter) {
                    matched[at] = Some(number);
                }
                let _ = dialler.put_plain_filtered(filter, &[at as u8, number], &params);
            }
            for _ in 0..PUT_EVERY_MS {
                sim.turns_to_rest();
                sim.advance_ms(1);
            }
        }
        sim.turns_to_rest();
        for hold in holds {
            hold.release(&*dialler);
        }
        let what = format!("{role:?} {push:?} after {others} others, seed {seed:#x}");
        // Pushed the listener's declarations, the publishers are matched together by the one of
        // them that meets their keys.
        let pushed = role == WhatAmI::Peer || push == InitialPushRemote::AnyRole;
        if !pushed {
            let turn = (INTERVAL_MS / PUT_EVERY_MS) as u8;
            assert!(
                matched
                    .windows(2)
                    .all(|pair| pair[1] >= pair[0].map(|at| at + turn)),
                "CONTROL: {what}: each publisher's own Interest is answered in a turn of its own: \
                 {matched:?}"
            );
        }
        for (at, matched) in asked.iter().enumerate() {
            assert!(
                matched.last() == Some(&VALUES)
                    && matched.windows(2).all(|pair| pair[1] == pair[0] + 1),
                "{what}: querier {at} stays matched once it was: {matched:?}"
            );
        }
        let heard = heard.lock().unwrap();
        for (at, matched) in matched.into_iter().enumerate() {
            let runs = runs(&heard, at as u8);
            assert!(
                matches!(runs[..], [(first, VALUES)] if pushed || Some(first) < matched),
                "{what}: publisher {at}, matched before {matched:?}, was heard in {runs:?}, {} held back",
                dialler.held_back_puts()
            );
        }
    });
}

/// Every value of each publisher declared one after another on a link long up, whose peer told all it
/// holds, is heard from the first put on, made as the declaration returns: of the first of them, and
/// of one declared when those before it have their answers and write on. To a listener that pushes to
/// any remote and to one that pushes to a peer alone, from a client and from a peer. Turned red by a
/// filter that reads its peer by equality from another's answer on (`Peers::declares_asked`), or one
/// shut by the end of a push that told it nothing (`Replays::start_link_replay`).
#[test]
fn a_publisher_declared_on_a_link_long_up_loses_no_value() {
    const SETTLED_MS: u64 = 1000;
    const EACH: u8 = 20;
    if !ReplayPacing::REACHABLE {
        return;
    }
    let params = wz_session_core::publish_options::PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    for role in [WhatAmI::Client, WhatAmI::Peer] {
        for push in [
            InitialPushRemote::AnyRole,
            InitialPushRemote::NorthBoundPeer,
        ] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let listener = open(&sim, SESSION_HOST, WhatAmI::Peer, stated(push));
                let heard = Heard::default();
                subscribe(&listener, "demo/door/*", Arc::clone(&heard));
                let dialler = open(&sim, DIALLER_HOST, role, stated(push));
                for _ in 0..SETTLED_MS / INTERVAL_MS {
                    sim.turns_to_rest();
                    sim.advance_ms(INTERVAL_MS);
                }
                let mut publishers = Vec::new();
                let mut holds = Vec::new();
                for key in KEYS {
                    let hold = dialler
                        .acquire_keyexpr(key)
                        .expect("a session with ids left declares");
                    let mapping_id = crate::tests::held_mapping(&hold);
                    holds.push(hold);
                    let plane = FilterPlane::Subscribers;
                    publishers.push((filter_on(&dialler, role, plane, key, mapping_id), 0));
                    for _ in 0..EACH {
                        for (at, (filter, number)) in publishers.iter_mut().enumerate() {
                            *number += 1;
                            let value = [at as u8, *number];
                            let _ = dialler.put_plain_filtered(*filter, &value, &params);
                        }
                        for _ in 0..PUT_EVERY_MS {
                            sim.turns_to_rest();
                            sim.advance_ms(1);
                        }
                    }
                }
                sim.turns_to_rest();
                for hold in holds {
                    hold.release(&*dialler);
                }
                let heard = heard.lock().unwrap();
                for (at, (_, last)) in publishers.into_iter().enumerate() {
                    assert_eq!(
                        runs(&heard, at as u8),
                        [(1, last)],
                        "{role:?} {push:?}, seed {seed:#x}: publisher {at}, {} held back",
                        dialler.held_back_puts()
                    );
                }
            });
        }
    }
}

/// Every value of five publishers of a client is heard from the first heard on, and each of its five
/// queriers asks on once it asked, though each one's Interest leaves in a turn of its own and is
/// answered after the values began. The listener is one that pushes to any remote, as zenoh-pico's
/// peer, and one that pushes to a peer alone, each with what they match declared first and behind
/// others. The CONTROL is that the publishers a listener pushes nothing are matched one turn after
/// another. Turned red by a listener that ends for a client the declarations it told it none of
/// (`Replays::start_link_replay`), or by a filter read by equality from another's answer on
/// (`Peers::declares_asked`).
#[test]
fn a_clients_publishers_lose_no_value_while_their_interests_leave_one_at_a_time() {
    for push in [
        InitialPushRemote::AnyRole,
        InitialPushRemote::NorthBoundPeer,
    ] {
        for others in [0, 20] {
            every_value_is_heard(WhatAmI::Client, push, others);
        }
    }
}

/// Every value of five publishers of a peer is heard from the first heard on, and each of its five
/// queriers asks on once it asked: their filters ask nothing and are told by the end of what the
/// listener pushes. Turned red by a filter that holds back before that end, or by an end told ahead of
/// the listener's declarations.
#[test]
fn a_peers_publishers_lose_no_value_while_the_listener_pushes_one_declaration_at_a_time() {
    for others in [0, 20] {
        every_value_is_heard(WhatAmI::Peer, InitialPushRemote::NorthBoundPeer, others);
    }
}
