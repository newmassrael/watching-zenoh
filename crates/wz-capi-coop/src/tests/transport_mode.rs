// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The unicast transport a session's links offer (`CoopConfig::transport_mode`): the QoS
//! transport, a conduit for each priority, and the lean one, each network message bare behind its
//! length, run on a link whose two ends both offered the same one, as upstream's handshake settles
//! them (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs` @
//! `pub(crate) struct QoSFsm<'a> {`,
//! `io/zenoh-transport/src/unicast/establishment/ext/lowlatency.rs` @
//! `pub(crate) struct LowLatencyFsm<'a> {`), and a link whose ends
//! offered different ones runs the universal transport. A mode the build does not carry is
//! refused at the open.
//!
//! The links are the world's streams (`tests::sim`): a listener handed to the world and a client
//! that dials it, under each seed of its list. Each end reads what its stream carries in its own
//! framing, so two ends that framed the lean transport's batches apart would lose every put.

#[cfg(all(feature = "listen", feature = "connectivity"))]
use std::net::{IpAddr, Ipv4Addr};
#[cfg(all(feature = "listen", feature = "connectivity"))]
use std::sync::{Arc, Mutex};

#[cfg(all(feature = "listen", feature = "connectivity"))]
use wz_capi_port::{SubscriberSink, WireKey};
#[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
use wz_session_core::transport_mode::{TransportMode, UnsupportedCapability};
#[cfg(all(feature = "listen", feature = "connectivity"))]
use wz_session_core::{
    locality::Locality, publish_options::PublishOptions, qos::Priority, sink::SampleRef, WhatAmI,
};

use super::client_config;
use super::sim::{each_seed, Sim};
#[cfg(all(feature = "listen", feature = "connectivity"))]
use super::sim::{HandedSession, SESSION_HOST};
use crate::{CoopConfig, SessionTransport};

/// The client's config, offering `mode`.
fn offering(mode: Option<SessionTransport>) -> crate::tests::Stated {
    client_config().with(|config| CoopConfig {
        transport_mode: mode,
        ..config
    })
}

/// The universal transport, the field's `None`, is every build's: an open of a config that names
/// nothing to dial is refused for that, and for nothing of its transport. Turned red by an
/// admission that refuses it.
#[test]
fn every_build_admits_a_session_on_the_universal_transport() {
    each_seed(|seed| {
        assert!(matches!(
            Sim::new(seed).refusal_of(offering(None)),
            Some(crate::OpenError::NoEndpoint)
        ));
    });
}

/// What the open of `config` in `sim` was refused with for its transport mode.
#[cfg(any(feature = "transport-qos", feature = "transport-lowlatency"))]
fn refused_for_its_mode(sim: &Sim, config: crate::tests::Stated) -> Option<UnsupportedCapability> {
    match sim.refusal_of(config) {
        Some(crate::OpenError::TransportMode(unsupported)) => Some(unsupported),
        _ => None,
    }
}

/// A build with `transport-qos` admits a session that asks for the QoS transport or names the
/// universal one. Turned red by the admission's arm of the mode.
#[cfg(feature = "transport-qos")]
#[test]
fn a_build_with_the_qos_transport_admits_a_session_that_asks_for_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            refused_for_its_mode(&sim, offering(Some(TransportMode::Qos))),
            None
        );
        assert_eq!(
            refused_for_its_mode(&sim, offering(Some(TransportMode::Universal))),
            None
        );
    });
}

/// A build with `transport-qos` and without `transport-lowlatency` refuses a session that asks
/// for the lean transport, naming the feature that would carry it. Turned red by an admission arm
/// that lets the lean mode through without the feature.
#[cfg(all(feature = "transport-qos", not(feature = "transport-lowlatency")))]
#[test]
fn a_build_without_the_lean_transport_refuses_a_session_that_asks_for_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            refused_for_its_mode(&sim, offering(Some(TransportMode::LowLatency))),
            Some(UnsupportedCapability {
                capability: "TransportMode::LowLatency",
                feature: "transport-lowlatency",
            })
        );
    });
}

/// A build with `transport-lowlatency` admits a session that asks for the lean transport or names
/// the universal one. Turned red by the admission's arm of the mode.
#[cfg(feature = "transport-lowlatency")]
#[test]
fn a_build_with_the_lean_transport_admits_a_session_that_asks_for_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            refused_for_its_mode(&sim, offering(Some(TransportMode::LowLatency))),
            None
        );
        assert_eq!(
            refused_for_its_mode(&sim, offering(Some(TransportMode::Universal))),
            None
        );
    });
}

/// A build with `transport-lowlatency` and without `transport-qos` refuses a session that asks
/// for the QoS transport, naming the feature that would carry it. Turned red by an admission arm
/// that lets the QoS mode through without the feature.
#[cfg(all(feature = "transport-lowlatency", not(feature = "transport-qos")))]
#[test]
fn a_build_without_the_qos_transport_refuses_a_session_that_asks_for_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            refused_for_its_mode(&sim, offering(Some(TransportMode::Qos))),
            Some(UnsupportedCapability {
                capability: "TransportMode::Qos",
                feature: "transport-qos",
            })
        );
    });
}

/// A peer offering what `offers` does, listening on a port the world's stack picks on the
/// session's host, handed to the world, and the endpoint it is bound to.
#[cfg(all(feature = "listen", feature = "connectivity"))]
pub(super) fn listener(sim: &Sim, offers: crate::tests::Stated) -> (HandedSession, String) {
    let engine = sim.open_ip_on(
        SESSION_HOST,
        offers
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: super::config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{SESSION_HOST}:0")]),
    );
    let endpoint = crate::tests::listened(&engine)
        .pop()
        .expect("one port is bound");
    (sim.hand(engine), endpoint)
}

/// The open of a client of `config` that must reach a listener of `at_listener`, and whether the
/// listener then holds the client's face: what a refused handshake leaves at both ends.
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    any(feature = "auth-usrpwd", feature = "auth-pubkey")
))]
pub(super) fn dial_one_that_must_reach(
    seed: u64,
    at_listener: crate::tests::Stated,
    config: crate::tests::Stated,
) -> (bool, usize) {
    let sim = Sim::new(seed);
    let (listener, endpoint) = listener(&sim, at_listener);
    let config = config
        .with(|config| CoopConfig {
            persistence: crate::OpenPersistence {
                connect_required: true,
                ..crate::OpenPersistence::default()
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: super::config_zid(0xc1),
            ..asks
        })
        .dial(vec![endpoint]);
    let policy = crate::engine::resolve_policy(&config);
    let opened = sim
        .open_ip_keyed(
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)),
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .is_ok();
    (opened, listener.faces_up())
}

/// A client on another host of the world offering what `offers` does, dialling `endpoint`,
/// handed to the world once its face is up at `listener`.
#[cfg(all(feature = "listen", feature = "connectivity"))]
pub(super) fn dialler(
    sim: &Sim,
    listener: &HandedSession,
    endpoint: &str,
    offers: crate::tests::Stated,
) -> HandedSession {
    let client = sim.hand(
        sim.open_ip_on(
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)),
            offers
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xc1),
                    ..asks
                })
                .dial(vec![endpoint.to_owned()]),
        ),
    );
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == 1
    });
    client
}

/// A client reaches a listener when both advertise a batch shorter than the handshake: the
/// listener's InitAck with its cookie and the client's OpenSyn that echoes it are each sent and
/// read whole before the batch is negotiated. Turned red by a link of either side that frames or
/// reads a handshake message at the advertised batch.
#[cfg(all(feature = "listen", feature = "connectivity"))]
#[test]
fn a_client_reaches_a_listener_whose_batch_is_shorter_than_the_handshake() {
    let small = || {
        client_config().with(|config| CoopConfig {
            batch_size: 64,
            ..config
        })
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, small());
        let _client = dialler(&sim, &listener, &endpoint, small());
        assert_eq!(listener.faces_up(), 1);
    });
}

/// A listener and a client whose endpoints carry a `?metadata` key no reader here knows open to
/// each other, the key passed over at both ends as upstream's endpoint passes it over. Turned red
/// by a listen or a dial that refuses an endpoint for its span.
#[cfg(all(feature = "listen", feature = "connectivity"))]
#[test]
fn a_listener_and_a_client_open_on_endpoints_that_carry_a_metadata_key_none_reads() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip_on(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{SESSION_HOST}:0?meta=x")]),
        );
        let endpoint = crate::tests::listened(&engine)
            .pop()
            .expect("one port is bound");
        let listener = sim.hand(engine);
        let _client = dialler(
            &sim,
            &listener,
            &format!("{endpoint}?meta=x;other=1"),
            client_config(),
        );
        assert_eq!(listener.faces_up(), 1);
    });
}

/// Whether each face `engine` stands on runs the QoS transport, in the order it lists them.
#[cfg(all(feature = "listen", feature = "connectivity"))]
fn qos_of_faces(engine: &HandedSession) -> Vec<bool> {
    engine
        .face_snapshots()
        .iter()
        .map(|face| face.is_qos)
        .collect()
}

/// What a subscriber hears, each sample's key and payload.
#[cfg(all(feature = "listen", feature = "connectivity"))]
pub(super) type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// What a subscriber of `engine` on `pattern` hears, each sample's key and payload.
#[cfg(all(feature = "listen", feature = "connectivity"))]
pub(super) fn hear(engine: &HandedSession, pattern: &str) -> Heard {
    let heard: Heard = Arc::default();
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            pattern,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                }),
            ),
        )
        .expect("the session declares");
    heard
}

/// A listener offering what `at_listener` does and a client offering what `at_client` does
/// exchange puts both ways
/// over their link: from the client a put of the default priority, one of another and one of many
/// bytes, all three heard by the listener, and from the listener puts the client hears. Each end
/// reports the QoS transport on its face exactly when `qos` says the link runs it.
#[cfg(all(feature = "listen", feature = "connectivity"))]
pub(super) fn two_sessions_exchange_puts(
    at_listener: impl Fn() -> crate::tests::Stated,
    at_client: impl Fn() -> crate::tests::Stated,
    qos: bool,
) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, at_listener());
        let at_lab = hear(&listener, "lab/**");
        let client = dialler(&sim, &listener, &endpoint, at_client());
        let back = hear(&client, "back/**");
        assert_eq!(qos_of_faces(&listener), [qos], "the listener's face");
        assert_eq!(qos_of_faces(&client), [qos], "the client's face");
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        let many = vec![0x5Au8; 600];
        client
            .publish_on_wire_all("lab/rig", &WireKey::literal(), b"plain", &remote)
            .expect("a put of the default priority the link carries");
        client
            .publish_on_wire_all(
                "lab/rig",
                &WireKey::literal(),
                b"urgent",
                &remote.clone().with_priority(Priority::RealTime),
            )
            .expect("a put of another priority the link carries");
        client
            .publish_on_wire_all("lab/many", &WireKey::literal(), &many, &remote)
            .expect("a put of many bytes the link carries");
        sim.turns_until("the listener to hear the three puts", || {
            at_lab.lock().unwrap().len() == 3
        });
        let mut payloads: Vec<(String, Vec<u8>)> = at_lab.lock().unwrap().clone();
        // Two conduits are two streams of sequence numbers: the order the puts arrive in is the
        // link's, not the test's.
        payloads.sort();
        assert_eq!(
            payloads,
            [
                ("lab/many".to_owned(), many.clone()),
                ("lab/rig".to_owned(), b"plain".to_vec()),
                ("lab/rig".to_owned(), b"urgent".to_vec()),
            ]
        );
        // The listener learns of the client's subscriber over the link: it puts until the client
        // hears one.
        sim.turns_until("the client to hear the listener's put", || {
            let _ =
                listener.publish_on_wire_all("back/rig", &WireKey::literal(), b"reply", &remote);
            !back.lock().unwrap().is_empty()
        });
        assert!(back
            .lock()
            .unwrap()
            .iter()
            .all(|(key, payload)| key == "back/rig" && payload == b"reply"));
    });
}

/// The CONTROL of the tests of each transport: the same sessions and puts over the universal
/// transport, which every build carries.
#[cfg(all(feature = "listen", feature = "connectivity"))]
#[test]
fn two_sessions_on_the_universal_transport_exchange_puts() {
    two_sessions_exchange_puts(client_config, client_config, false);
}

/// Two sessions that both offer the QoS transport run it on their link, and a put of each priority
/// rides that priority's conduit to the other end. Turned red by a transport that does not stage
/// the session's offer on a link's actions.
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn two_sessions_that_offer_the_qos_transport_run_it_on_their_link() {
    two_sessions_exchange_puts(
        || offering(Some(TransportMode::Qos)),
        || offering(Some(TransportMode::Qos)),
        true,
    );
}

/// A link runs the QoS transport only when both ends offered it: a client that offers the
/// universal transport to a listener that offers QoS runs the universal one, at both ends, and
/// the puts go on. Turned red by a transport that reports the session's offer rather than what the
/// handshake settled.
#[cfg(all(
    feature = "transport-qos",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn a_link_runs_the_qos_transport_only_when_both_ends_offer_it() {
    two_sessions_exchange_puts(|| offering(Some(TransportMode::Qos)), client_config, false);
}

/// The encoding, the attachment and the time a put states reach the subscriber of the link's other
/// end as they were stated. Turned red by a put written without one of them
/// (`lent_push::BodyParts::of`), or a receive that reads one no longer.
#[cfg(all(feature = "push", feature = "listen", feature = "connectivity"))]
#[test]
fn a_puts_encoding_attachment_and_time_reach_the_other_ends_subscriber() {
    use wz_session_core::sample::{EncodingHint, TimestampHint};
    type Stated = (Option<EncodingHint>, Option<Vec<u8>>, Option<TimestampHint>);

    let encoding = EncodingHint {
        packed_id: 9,
        schema: Some(b"utf8".to_vec()),
    };
    let time = TimestampHint::new(0x0102_0304_0506_0708, &[0xAB]).expect("a named clock");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, client_config());
        let heard: Arc<Mutex<Vec<Stated>>> = Arc::default();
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
                            sample.encoding_hint(),
                            sample.attachment.map(<[u8]>::to_vec),
                            sample.timestamp_hint(),
                        ));
                    }),
                ),
            )
            .expect("the session declares");
        let client = dialler(&sim, &listener, &endpoint, client_config());
        let bare = PublishOptions::put().with_locality(Locality::Remote);
        let stated = bare
            .clone()
            .with_encoding(encoding.clone())
            .with_attachment(b"sealed")
            .with_timestamp(time.clone());
        for options in [&stated, &bare] {
            client
                .publish_on_wire_all("lab/rig", &WireKey::literal(), b"v", options)
                .expect("a put the link carries");
        }
        sim.turns_to_rest();
        assert_eq!(
            *heard.lock().unwrap(),
            [
                (
                    Some(encoding.clone()),
                    Some(b"sealed".to_vec()),
                    Some(time.clone())
                ),
                (None, None, None),
            ],
            "as each put stated them, the second none"
        );
    });
}

/// The priority the Frame that carries `payload` in `stream` names in its QoS extension, `None`
/// where it carries no extension: `stream` read as batches behind lengths of two bytes, the Frame
/// as its header, its number and its chain.
#[cfg(all(
    feature = "transport-qos",
    feature = "push",
    feature = "listen",
    feature = "connectivity"
))]
fn priority_of_the_frame_with(stream: &[u8], payload: &[u8]) -> Option<u8> {
    use wz_session_core::wire_const::{FLAG_T_Z, T_MID_FRAME};
    /// The QoS extension's header: id 1, a number, one a receiver may not pass over
    /// (`commons/zenoh-protocol/src/transport/frame.rs` @
    /// `pub type QoS = zextz64!(0x1, true);`), with none after it.
    const QOS_EXT: u8 = 0x31;
    let mut rest = stream;
    while let Some((head, tail)) = rest.split_at_checked(2) {
        let len = usize::from(u16::from_le_bytes([head[0], head[1]]));
        let (batch, tail) = tail.split_at_checked(len).expect("a batch is whole");
        rest = tail;
        if !batch.windows(payload.len()).any(|run| run == payload) {
            continue;
        }
        assert_eq!(batch[0] & 0x1f, T_MID_FRAME, "the put rides a Frame");
        if batch[0] & FLAG_T_Z == 0 {
            return None;
        }
        let number = batch[1..]
            .iter()
            .position(|byte| byte & 0x80 == 0)
            .expect("the number ends")
            + 1;
        let ext = &batch[1 + number..];
        assert_eq!(ext[0], QOS_EXT, "the chain is the QoS extension alone");
        return Some(ext[1] & 0x07);
    }
    panic!("no batch carries the payload");
}

/// A put of a priority of its own rides a Frame that names the priority where the link runs the
/// QoS transport, and one that names none where it does not, though the client asked for it: the
/// peer numbers a frame it is told nothing of on its one conduit. The CONTROLs are the link
/// neither end offered the QoS transport on and the one its client alone did. Turned red by a
/// frame written with no QoS extension on a QoS link, whose peer reads it on the conduit of the
/// default priority, or with one on a link that did not settle it.
#[cfg(all(
    feature = "transport-qos",
    feature = "push",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn a_puts_frame_names_its_priority_only_on_a_qos_link() {
    let qos = || offering(Some(TransportMode::Qos));
    let named = |seed, at_listener, at_client| {
        let sim = Sim::new(seed);
        sim.record_writes_from(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)));
        let (listener, endpoint) = listener(&sim, at_listener);
        let at_lab = hear(&listener, "lab/**");
        let client = dialler(&sim, &listener, &endpoint, at_client);
        client
            .publish_on_wire_all(
                "lab/rig",
                &WireKey::literal(),
                b"urgent",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_priority(Priority::RealTime),
            )
            .expect("a put the link carries");
        sim.turns_until("the listener to hear the put", || {
            !at_lab.lock().unwrap().is_empty()
        });
        let written = sim.recorded_writes();
        let [stream] = written.as_slice() else {
            panic!("the client dials one stream, recorded {}", written.len());
        };
        priority_of_the_frame_with(stream, b"urgent")
    };
    each_seed(|seed| {
        assert_eq!(
            named(seed, qos(), qos()),
            Some(Priority::RealTime as u8),
            "both ends offered the QoS transport"
        );
        assert_eq!(
            named(seed, client_config(), client_config()),
            None,
            "CONTROL: neither end did"
        );
        assert_eq!(
            named(seed, client_config(), qos()),
            None,
            "CONTROL: the client alone did"
        );
    });
}

/// The units of one direction of a stream a lean link's handshake leaves it: the first two behind a
/// length of two bytes, the Init and the Open of that direction, every one after behind a length
/// of four, little-endian, read to the stream's end. `None` when the bytes do not read so.
#[cfg(all(
    feature = "transport-lowlatency",
    feature = "listen",
    feature = "connectivity"
))]
fn units_after_a_lean_handshake(stream: &[u8]) -> Option<Vec<&[u8]>> {
    let mut rest = stream;
    let mut units = Vec::new();
    while !rest.is_empty() {
        let width = if units.len() < 2 { 2 } else { 4 };
        let (head, tail) = rest.split_at_checked(width)?;
        let len = head
            .iter()
            .rev()
            .fold(0usize, |len, byte| len << 8 | usize::from(*byte));
        let (unit, tail) = tail.split_at_checked(len)?;
        units.push(unit);
        rest = tail;
    }
    Some(units)
}

/// Whether `unit` holds `bytes`.
#[cfg(all(
    any(
        feature = "transport-lowlatency",
        all(feature = "transport-compression", not(feature = "tx-lend-only"))
    ),
    feature = "listen",
    feature = "connectivity"
))]
pub(super) fn holds(unit: &[u8], bytes: &[u8]) -> bool {
    unit.windows(bytes.len()).any(|window| window == bytes)
}

/// What the stream between a listener and a client each offering what `offers` does carried both
/// ways, read where the listener is bound, once the client put `payload` and the listener heard
/// it, and the listener put a sample the client heard.
#[cfg(all(
    any(
        feature = "transport-lowlatency",
        all(feature = "transport-compression", not(feature = "tx-lend-only"))
    ),
    feature = "listen",
    feature = "connectivity"
))]
pub(super) fn tapped_exchange(
    offers: impl Fn() -> crate::tests::Stated,
    payload: &[u8],
    seed: u64,
) -> super::sim::StreamTap {
    tapped_exchange_between(offers(), offers(), payload, seed)
}

/// [`tapped_exchange`] between a listener of `at_listener` and a client of `at_client`.
#[cfg(all(
    any(
        feature = "transport-lowlatency",
        all(feature = "transport-compression", not(feature = "tx-lend-only")),
        feature = "transport-multilink"
    ),
    feature = "listen",
    feature = "connectivity"
))]
pub(super) fn tapped_exchange_between(
    at_listener: crate::tests::Stated,
    at_client: crate::tests::Stated,
    payload: &[u8],
    seed: u64,
) -> super::sim::StreamTap {
    let sim = Sim::new(seed);
    let (listener, endpoint) = listener(&sim, at_listener);
    let at: std::net::SocketAddr = endpoint
        .strip_prefix("tcp/")
        .and_then(|at| at.parse().ok())
        .expect("the listener's address");
    sim.tap_streams_at(at);
    let at_lab = hear(&listener, "lab/**");
    let client = dialler(&sim, &listener, &endpoint, at_client);
    let back = hear(&client, "back/**");
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    client
        .publish_on_wire_all("lab/rig", &WireKey::literal(), payload, &remote)
        .expect("a put the link carries");
    sim.turns_until("the listener to hear the put", || {
        !at_lab.lock().unwrap().is_empty()
    });
    sim.turns_until("the client to hear the listener's put", || {
        let _ = listener.publish_on_wire_all("back/rig", &WireKey::literal(), b"reply", &remote);
        !back.lock().unwrap().is_empty()
    });
    sim.tapped()
}

/// On a link both ends of which offered the lean transport, every unit each end writes after its
/// handshake goes behind a length of four bytes: the stream the listener is bound at reads, both
/// ways, as two units of the handshake behind two bytes and then units behind four, the puts among
/// them. The CONTROL is the same exchange over the universal transport, whose stream does not read
/// so: the reading tells the two framings apart. Turned red by a receive that does not tell its
/// link the lean transport was established, after which both ends write the short length.
#[cfg(all(
    feature = "transport-lowlatency",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn a_lean_link_writes_each_unit_after_its_handshake_behind_a_length_of_four_bytes() {
    each_seed(|seed| {
        let lean = tapped_exchange(
            || offering(Some(TransportMode::LowLatency)),
            b"urgent",
            seed,
        );
        let towards = units_after_a_lean_handshake(&lean.towards)
            .expect("what the client wrote reads as the lean transport frames it");
        assert!(
            towards[2..].iter().any(|unit| holds(unit, b"urgent")),
            "the client's put is a unit behind four bytes"
        );
        let from = units_after_a_lean_handshake(&lean.from)
            .expect("what the listener wrote reads as the lean transport frames it");
        assert!(
            from[2..].iter().any(|unit| holds(unit, b"reply")),
            "the listener's put is a unit behind four bytes"
        );
        let universal = tapped_exchange(client_config, b"urgent", seed);
        assert_eq!(
            units_after_a_lean_handshake(&universal.towards),
            None,
            "CONTROL: the universal transport's stream does not read as the lean one's"
        );
        assert_eq!(
            units_after_a_lean_handshake(&universal.from),
            None,
            "CONTROL"
        );
    });
}

/// Two sessions that both offer the lean transport run it on their link: each end frames what it
/// writes after the handshake as the lean transport does, from the unit that established it, and
/// every put both ways reaches the other end. Turned red by an end that frames the lean
/// transport's batches apart from its peer, which loses every put.
#[cfg(all(
    feature = "transport-lowlatency",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn two_sessions_that_offer_the_lean_transport_exchange_puts_over_it() {
    two_sessions_exchange_puts(
        || offering(Some(TransportMode::LowLatency)),
        || offering(Some(TransportMode::LowLatency)),
        false,
    );
}

/// A link whose ends offered the lean transport at one end and the universal one at the other
/// runs the universal transport, and the puts go on. Turned red by an end that frames as the lean
/// transport when only its own session offered it.
#[cfg(all(
    feature = "transport-lowlatency",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn a_link_runs_the_lean_transport_only_when_both_ends_offer_it() {
    two_sessions_exchange_puts(
        || offering(Some(TransportMode::LowLatency)),
        client_config,
        false,
    );
}

/// A link whose ends offered the QoS transport and the lean one runs the universal transport, and
/// the puts go on. Turned red by an end that runs either when its peer offered the other.
#[cfg(all(
    feature = "transport-qos",
    feature = "transport-lowlatency",
    feature = "listen",
    feature = "connectivity"
))]
#[test]
fn a_link_whose_ends_offer_different_transports_runs_the_universal_one() {
    two_sessions_exchange_puts(
        || offering(Some(TransportMode::Qos)),
        || offering(Some(TransportMode::LowLatency)),
        false,
    );
}
