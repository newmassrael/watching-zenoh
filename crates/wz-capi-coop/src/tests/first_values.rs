// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! probe

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{FilterPlane, SessionApi, SubscriberSink, WireKey};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::policy::*;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{HandedSession, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
const DIALLER: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

fn subscribe(session: &HandedSession, key: &str, heard: Arc<Mutex<Vec<(u8, u8)>>>) {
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
        .expect("declares");
}

fn runs(heard: &[(u8, u8)], stream: u8) -> Vec<(u8, u8)> {
    let mut runs: Vec<(u8, u8)> = Vec::new();
    for n in heard.iter().filter(|h| h.0 == stream).map(|h| h.1) {
        match runs.last_mut() {
            Some(run) if run.1 + 1 == n => run.1 = n,
            _ => runs.push((n, n)),
        }
    }
    runs
}

#[test]
fn probe_first_values() {
    let pace = ReplayPacing::new(1, 10);
    for role in [WhatAmI::Client, WhatAmI::Peer] {
        for push in [
            InitialPushRemote::AnyRole,
            InitialPushRemote::NorthBoundPeer,
        ] {
            for paced in [false, true] {
                for others in [0usize, 20] {
                    let sim = Sim::new(7);
                    let mut policy = SessionPolicy::defaults();
                    policy.select_interest_answer(InterestAnswer::On).unwrap();
                    policy.select_interest_future(InterestFuture::On).unwrap();
                    policy.select_initial_push_remote(push).unwrap();
                    let listener = sim.open_handed_under(
                        SESSION_HOST,
                        client_config()
                            .with(|config| CoopConfig {
                                whatami: WhatAmI::Peer,
                                zid: config_zid(0xa1),
                                initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                                ..config
                            })
                            .listen(vec![format!("tcp/{LISTENER_AT}")]),
                        policy,
                    );
                    if paced {
                        listener.set_replay_pacing(pace).unwrap();
                    }
                    let heard: Arc<Mutex<Vec<(u8, u8)>>> = Arc::default();
                    for at in 0..others {
                        subscribe(&listener, &format!("demo/other/{at}"), Arc::default());
                    }
                    subscribe(&listener, "demo/door/*", Arc::clone(&heard));
                    let dialler = sim.open_handed_under(
                        DIALLER,
                        client_config()
                            .with(|config| CoopConfig {
                                whatami: role,
                                zid: config_zid(0xc1),
                                initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                                ..config
                            })
                            .dial(vec![format!("tcp/{LISTENER_AT}")]),
                        policy,
                    );
                    dialler.set_replay_pacing(pace).unwrap();
                    let keys: Vec<&'static str> = (0..5)
                        .map(|at| &*Box::leak(format!("demo/door/{at}").into_boxed_str()))
                        .collect();
                    let mut holds = Vec::new();
                    let filters: Vec<_> = keys
                        .iter()
                        .map(|key| {
                            let held = dialler.acquire_keyexpr(key).unwrap();
                            let id = crate::tests::held_mapping(&held);
                            holds.push(held);
                            dialler
                                .declare_write_filter(
                                    FilterPlane::Subscribers,
                                    key,
                                    &WireKey::aliased(id, None),
                                    (role == WhatAmI::Client).then_some(InterestAsk {
                                        mapping_id: id,
                                        suffix: None,
                                        aggregate: true,
                                    }),
                                    Locality::Any,
                                    None,
                                )
                                .unwrap()
                                .id
                        })
                        .collect();
                    let params = wz_session_core::publish_options::PublishOptions::put()
                        .plain_put_params()
                        .unwrap();
                    let mut turned = Vec::new();
                    let mut was = vec![None; 5];
                    for n in 1..=80u8 {
                        for (at, filter) in filters.iter().enumerate() {
                            let now = !dialler.write_filter_active(*filter);
                            if was[at] != Some(now) {
                                was[at] = Some(now);
                                turned.push((at, n, now));
                            }
                            let _ = dialler.put_plain_filtered(*filter, &[at as u8, n], &params);
                        }
                        for _ in 0..2 {
                            sim.turns_to_rest();
                            sim.advance_ms(1);
                        }
                    }
                    sim.turns_to_rest();
                    for hold in holds {
                        hold.release(&*dialler);
                    }
                    let heard: std::sync::MutexGuard<'_, Vec<(u8, u8)>> = heard.lock().unwrap();
                    println!("PROBE {role:?} {push:?} listener paced {paced} others {others}: held {} turned {turned:?}", dialler.held_back_puts());
                    for at in 0..5 {
                        println!("PROBE   {at}: {:?}", runs(&heard, at));
                    }
                }
            }
        }
    }
}
