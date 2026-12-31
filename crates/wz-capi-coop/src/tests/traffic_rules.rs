// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rate and size limits and the QoS overwrite of a session's traffic policy (`CoopConfig::traffic_policy`): a
//! rate limit admits one message of the keys it governs per interval on each face, its last
//! admitted instant the face's own, as upstream makes a downsampler for each transport
//! (`zenoh/src/net/routing/interceptor/downsampling.rs` @
//! `Box::new(DownsamplingInterceptor::new(`); a size limit refuses a message whose payload is
//! above it and passes one at it, in either direction
//! (`zenoh/src/net/routing/interceptor/low_pass.rs` @
//! `impl InterceptorTrait for LowPassInterceptor {`);
//! a QoS overwrite gives a message the QoS it names, received or sent
//! (`zenoh/src/net/routing/interceptor/qos_overwrite.rs` @ `if let Some(e) = self.overwrite.express {`).
//!
//! The links are the world's streams (`tests::sim`): a listener and the clients that dial it,
//! under each seed of its list.

#![cfg(all(feature = "listen", feature = "connectivity"))]

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use wz_capi_port::WireKey;
use wz_router_core::interceptor::{InterceptorConfig, InterceptorFlow};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

use super::sim::{each_seed, HandedSession, Sim};
#[cfg(any(feature = "access-downsampling", feature = "access-quota"))]
use super::transport_mode::hear;
use super::transport_mode::listener;
use super::{client_config, config_zid};
use crate::CoopConfig;

/// What a subscriber heard: each sample's key and payload.
#[cfg(any(feature = "access-downsampling", feature = "access-quota"))]
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// A client on host `10.0.0.host` whose zid is made of `byte`, stating `policy`, dialling
/// `endpoint`, handed to the world once `listener` holds `faces` faces.
fn client(
    sim: &Sim,
    listener: &HandedSession,
    endpoint: &str,
    (byte, host): (u8, u8),
    policy: Option<InterceptorConfig>,
    faces: usize,
) -> HandedSession {
    let client = sim.hand(
        sim.open_ip_on(
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, host)),
            client_config()
                .with(|config| CoopConfig {
                    traffic_policy: policy,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(byte),
                    ..asks
                })
                .dial(vec![endpoint.to_owned()]),
        ),
    );
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == faces
    });
    client
}

/// Put `payload` on `key` from `session` to its links.
fn put(session: &HandedSession, key: &str, payload: &[u8]) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    session
        .publish_on_wire_all(key, &WireKey::literal(), payload, &remote)
        .expect("a put the links carry");
}

/// The payloads `heard` holds on `key`, in the order heard.
#[cfg(any(feature = "access-downsampling", feature = "access-quota"))]
fn payloads_on(heard: &Heard, key: &str) -> Vec<Vec<u8>> {
    heard
        .lock()
        .unwrap()
        .iter()
        .filter(|(at, _)| at == key)
        .map(|(_, payload)| payload.clone())
        .collect()
}

/// Whether `heard` holds a sample on `key`.
#[cfg(any(feature = "access-downsampling", feature = "access-quota"))]
fn has_heard(heard: &Heard, key: &str) -> bool {
    heard.lock().unwrap().iter().any(|(at, _)| at == key)
}

#[cfg(feature = "access-downsampling")]
mod rate {
    use super::*;
    use core::time::Duration;
    use wz_router_core::interceptor_rules::downsampling::{DownsamplingMessage, DownsamplingRule};
    use wz_session_core::link::InterceptorLink;

    /// A policy that admits one put an hour on each key under `lab/rate/`, in the direction
    /// `flow`, on a face whose link speaks one of `link_protocols` (any, for none): no turn of
    /// the world reaches the hour, so every put after the first is inside the interval.
    fn one_put_an_hour(
        flow: InterceptorFlow,
        link_protocols: Vec<InterceptorLink>,
    ) -> InterceptorConfig {
        InterceptorConfig::default().with_downsampling(vec![DownsamplingRule {
            key_exprs: vec!["lab/rate/**".to_owned()],
            min_interval: Duration::from_secs(3600),
            messages: vec![DownsamplingMessage::Put],
            flows: vec![flow],
            link_protocols,
            interfaces: Vec::new(),
        }])
    }

    /// The payloads each of two clients hears on `lab/rate/a` of three puts a listener stating
    /// `policy` sends there, once both heard the put after them, which each link carries after
    /// the three, in its order.
    fn heard_of_a_listener_under(
        seed: u64,
        policy: Option<InterceptorConfig>,
    ) -> [Vec<Vec<u8>>; 2] {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(
            &sim,
            client_config().with(|config| CoopConfig {
                traffic_policy: policy,
                ..config
            }),
        );
        let first = client(&sim, &listener, &endpoint, (0xc1, 3), None, 1);
        let second = client(&sim, &listener, &endpoint, (0xc2, 4), None, 2);
        let heard = [hear(&first, "lab/**"), hear(&second, "lab/**")];
        // The listener learns of each client's subscriber over its link: it puts until both hear.
        sim.turns_until("both clients to hear the listener", || {
            put(&listener, "lab/open/ready", b"r");
            heard.iter().all(|heard| has_heard(heard, "lab/open/ready"))
        });
        for payload in [b"1", b"2", b"3"] {
            put(&listener, "lab/rate/a", payload);
        }
        put(&listener, "lab/open/end", b"e");
        sim.turns_until("both clients to hear the put after the three", || {
            heard.iter().all(|heard| has_heard(heard, "lab/open/end"))
        });
        heard.map(|heard| payloads_on(&heard, "lab/rate/a"))
    }

    /// Three puts inside one interval of an egress rate limit reach each of two faces once: the
    /// first, each face's link keeping its own instant. The CONTROL is the same puts from a
    /// listener that states no policy, which both clients hear three times. Turned red by a
    /// limit whose instant the session's links share (a chain built once for the session rather
    /// than in each link's gate, `egress::gate`), under which the second face hears none, or by
    /// a gate that leaves the rate limits out.
    #[test]
    fn two_faces_under_one_rate_limit_are_each_limited_on_their_own_on_the_way_out() {
        each_seed(|seed| {
            let all: Vec<Vec<u8>> = vec![b"1".to_vec(), b"2".to_vec(), b"3".to_vec()];
            assert_eq!(
                heard_of_a_listener_under(seed, None),
                [all.clone(), all],
                "CONTROL: no policy"
            );
            let first = vec![b"1".to_vec()];
            assert_eq!(
                heard_of_a_listener_under(
                    seed,
                    Some(one_put_an_hour(InterceptorFlow::Egress, Vec::new()))
                ),
                [first.clone(), first]
            );
        });
    }

    /// The payloads a listener stating `policy` hears on `lab/rate/a` of two puts there from
    /// each of two clients, once it heard each client's put after its two.
    fn heard_from_two_clients_under(seed: u64, policy: Option<InterceptorConfig>) -> Vec<Vec<u8>> {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(
            &sim,
            client_config().with(|config| CoopConfig {
                traffic_policy: policy,
                ..config
            }),
        );
        let heard = hear(&listener, "lab/**");
        let first = client(&sim, &listener, &endpoint, (0xc1, 3), None, 1);
        let second = client(&sim, &listener, &endpoint, (0xc2, 4), None, 2);
        for (session, name) in [(&first, b'a'), (&second, b'b')] {
            put(session, "lab/rate/a", &[name, b'1']);
            put(session, "lab/rate/a", &[name, b'2']);
            put(session, &format!("lab/open/{}", name as char), b"e");
        }
        sim.turns_until(
            "the listener to hear each client's put after its two",
            || has_heard(&heard, "lab/open/a") && has_heard(&heard, "lab/open/b"),
        );
        let mut payloads = payloads_on(&heard, "lab/rate/a");
        payloads.sort();
        payloads
    }

    /// Two puts inside one interval of an ingress rate limit from each of two faces are each
    /// handed once: the first of each face, each face keeping its own instant. The CONTROL is the
    /// same puts to a listener that states no policy, which hands all four. Turned red by a limit
    /// whose instant the session's faces share (`IngressRules::rate_admits` asking one chain),
    /// under which the second face's first put is dropped, or by a receive that asks no limit.
    #[test]
    fn two_faces_under_one_rate_limit_are_each_limited_on_their_own_on_the_way_in() {
        each_seed(|seed| {
            assert_eq!(
                heard_from_two_clients_under(seed, None),
                [b"a1", b"a2", b"b1", b"b2"],
                "CONTROL: no policy"
            );
            assert_eq!(
                heard_from_two_clients_under(
                    seed,
                    Some(one_put_an_hour(InterceptorFlow::Ingress, Vec::new()))
                ),
                [b"a1", b"b1"]
            );
        });
    }

    /// A rate limit that names a link protocol the face's link does not speak leaves the face
    /// unlimited; the CONTROL is the same limit naming the protocol it speaks, which limits it.
    /// Turned red by a face's chain that does not read its link's subject.
    #[test]
    fn a_rate_limit_naming_another_link_protocol_leaves_the_face_unlimited() {
        each_seed(|seed| {
            assert_eq!(
                heard_from_two_clients_under(
                    seed,
                    Some(one_put_an_hour(
                        InterceptorFlow::Ingress,
                        vec![InterceptorLink::Tcp]
                    ))
                ),
                [b"a1", b"b1"],
                "CONTROL: the protocol the links speak"
            );
            assert_eq!(
                heard_from_two_clients_under(
                    seed,
                    Some(one_put_an_hour(
                        InterceptorFlow::Ingress,
                        vec![InterceptorLink::Udp]
                    ))
                ),
                [b"a1", b"a2", b"b1", b"b2"]
            );
        });
    }
}

#[cfg(feature = "access-quota")]
mod size {
    use super::*;
    use wz_router_core::interceptor_rules::low_pass::{LowPassMessage, LowPassRule};

    /// A policy that refuses, in the direction `flow`, a put on a key under `lab/size/` whose
    /// payload is above four bytes.
    fn at_most_four_bytes(flow: InterceptorFlow) -> InterceptorConfig {
        InterceptorConfig::default().with_low_pass(vec![LowPassRule {
            key_exprs: vec!["lab/size/**".to_owned()],
            max_payload_size: 4,
            messages: vec![LowPassMessage::Put],
            flows: vec![flow],
            link_protocols: Vec::new(),
            interfaces: Vec::new(),
        }])
    }

    /// The payloads a listener stating `at_listener` hears on `lab/size/a` of a put of five bytes
    /// and one of four there from a client stating `at_client`, once it heard the put after them.
    fn heard_under(
        seed: u64,
        at_listener: Option<InterceptorConfig>,
        at_client: Option<InterceptorConfig>,
    ) -> Vec<Vec<u8>> {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(
            &sim,
            client_config().with(|config| CoopConfig {
                traffic_policy: at_listener,
                ..config
            }),
        );
        let heard = hear(&listener, "lab/**");
        let client = client(&sim, &listener, &endpoint, (0xc1, 3), at_client, 1);
        put(&client, "lab/size/a", b"12345");
        put(&client, "lab/size/a", b"1234");
        put(&client, "lab/open/end", b"e");
        sim.turns_until("the listener to hear the put after the two", || {
            has_heard(&heard, "lab/open/end")
        });
        payloads_on(&heard, "lab/size/a")
    }

    /// A put above a size limit is refused on the way in and on the way out, and one at the limit
    /// passes both. The CONTROL is the same puts under no policy, which are both heard. Turned red
    /// by a session's ingress rules or a link's gate that leave the size limits out.
    #[test]
    fn a_put_above_the_size_limit_is_refused_both_ways_and_one_at_it_passes() {
        each_seed(|seed| {
            assert_eq!(
                heard_under(seed, None, None),
                [b"12345".to_vec(), b"1234".to_vec()],
                "CONTROL: no policy"
            );
            assert_eq!(
                heard_under(
                    seed,
                    Some(at_most_four_bytes(InterceptorFlow::Ingress)),
                    None
                ),
                [b"1234".to_vec()],
                "on the way in"
            );
            assert_eq!(
                heard_under(
                    seed,
                    None,
                    Some(at_most_four_bytes(InterceptorFlow::Egress))
                ),
                [b"1234".to_vec()],
                "on the way out"
            );
        });
    }

    /// A publisher's plain put, which brings no options and is written by the shortest way the build
    /// has, is judged by the size limit on the way out as any other put is. The CONTROL is the same
    /// two puts under no policy, which are both heard. Turned red by a plain way that writes a link
    /// without asking its gate.
    #[test]
    fn a_publishers_plain_put_above_the_size_limit_is_refused_on_the_way_out() {
        use wz_capi_port::FilterPlane;

        for (policy, heard_of_it) in [
            (None, &[&b"12345"[..], b"1234"][..]),
            (
                Some(at_most_four_bytes(InterceptorFlow::Egress)),
                &[&b"1234"[..]][..],
            ),
        ] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let (listener, endpoint) = listener(&sim, client_config());
                let heard = hear(&listener, "lab/**");
                let client = client(&sim, &listener, &endpoint, (0xc1, 3), policy.clone(), 1);
                let filter = client
                    .declare_write_filter(
                        FilterPlane::Subscribers,
                        "lab/size/a",
                        &WireKey::literal(),
                        None,
                        Locality::Remote,
                        None,
                    )
                    .expect("a session with ids left declares")
                    .id;
                assert!(
                    client.lift_write_filter(filter),
                    "sent whatever is declared"
                );
                let plain = PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .plain_put_params()
                    .expect("a plain put");
                for payload in [&b"12345"[..], b"1234"] {
                    let _ = client.put_plain_filtered(filter, payload, &plain);
                }
                put(&client, "lab/open/end", b"e");
                sim.turns_until("the listener to hear the put after the two", || {
                    has_heard(&heard, "lab/open/end")
                });
                assert_eq!(payloads_on(&heard, "lab/size/a"), heard_of_it);
            });
        }
    }
}

#[cfg(feature = "access-qos-overwrite")]
mod qos {
    use super::*;
    use wz_capi_port::SubscriberSink;
    use wz_router_core::interceptor_rules::qos_overwrite::{
        PriorityUpdate, QosFilter, QosOverwriteMessage, QosOverwriteRule, QosOverwrites,
    };
    use wz_session_core::qos::Priority;
    use wz_session_core::sink::SampleRef;

    /// What a subscriber heard: each sample's key and the priority its QoS names, `None` for a
    /// sample that carried no QoS.
    type HeardBands = Arc<Mutex<Vec<(String, Option<Priority>)>>>;

    /// A policy that gives a put on a key under `lab/qos/`, in the direction `flow`, the
    /// real-time band.
    fn real_time(flow: InterceptorFlow) -> InterceptorConfig {
        InterceptorConfig::default().with_qos_overwrite(vec![QosOverwriteRule {
            zids: Vec::new(),
            interfaces: Vec::new(),
            link_protocols: Vec::new(),
            messages: vec![QosOverwriteMessage::Put],
            key_exprs: vec!["lab/qos/**".to_owned()],
            overwrite: QosOverwrites {
                priority: Some(PriorityUpdate::Set(Priority::RealTime)),
                ..QosOverwrites::default()
            },
            flows: vec![flow],
            filter: QosFilter::default(),
            payload_size: None,
        }])
    }

    /// The band of each sample a listener stating `at_listener` hears of a put on `lab/qos/a`
    /// and then one on `lab/open/a` from a client stating `at_client`, once it heard the second.
    fn bands_heard(
        seed: u64,
        at_listener: Option<InterceptorConfig>,
        at_client: Option<InterceptorConfig>,
    ) -> Vec<(String, Option<Priority>)> {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(
            &sim,
            client_config().with(|config| CoopConfig {
                traffic_policy: at_listener,
                ..config
            }),
        );
        let heard: HeardBands = Arc::default();
        let into = heard.clone();
        listener
            .declare_entity_on_wire(
                "lab/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push((
                            sample.keyexpr.to_owned(),
                            sample.qos.map(|qos| qos.priority()),
                        ));
                    }),
                ),
            )
            .expect("the session declares");
        let client = client(&sim, &listener, &endpoint, (0xc1, 3), at_client, 1);
        put(&client, "lab/qos/a", b"q");
        put(&client, "lab/open/a", b"o");
        sim.turns_until(
            "the listener to hear the put after the one overwritten",
            || {
                heard
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(key, _)| key == "lab/open/a")
            },
        );
        let bands = heard.lock().unwrap().clone();
        bands
    }

    /// A put the overwrite rules govern is heard on the real-time band, whether the listener's
    /// ingress rules or the client's egress rules give it, and the put beside it on a key no rule
    /// names is heard on the band it was sent on. The CONTROL is the same puts under no policy,
    /// neither of which is heard on the real-time band. Turned red by an ingress that hands a
    /// record it rewrites with its own QoS (`ingress::admission`), or by a gate that admits a
    /// put without the QoS it gives (`egress::verdict`), or a send that does not write it.
    #[test]
    fn a_put_the_overwrite_rules_govern_is_heard_on_the_band_they_give_both_ways() {
        each_seed(|seed| {
            let control = bands_heard(seed, None, None);
            let plain = control
                .iter()
                .find(|(key, _)| key == "lab/open/a")
                .expect("CONTROL: the put on lab/open/a is heard")
                .1;
            assert!(
                control
                    .iter()
                    .all(|(_, band)| *band != Some(Priority::RealTime)),
                "CONTROL: no policy, {control:?}"
            );
            for (bands, way) in [
                (
                    bands_heard(seed, Some(real_time(InterceptorFlow::Ingress)), None),
                    "on the way in",
                ),
                (
                    bands_heard(seed, None, Some(real_time(InterceptorFlow::Egress))),
                    "on the way out",
                ),
            ] {
                assert_eq!(
                    bands,
                    [
                        ("lab/qos/a".to_owned(), Some(Priority::RealTime)),
                        ("lab/open/a".to_owned(), plain),
                    ],
                    "{way}"
                );
            }
        });
    }
}
