// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sessions over links of a pre-shared key in the simulated world, `dtls/` over its datagrams and
//! `tls/` over its streams: the network is never shown the key or what the sessions say, a dial of
//! another key or another name meets no listener, and over a network that loses, repeats and
//! disorders datagrams a session of a `dtls/` link hears each put at most once and lives on. The
//! network and the clock are the world's, so a run is a function of its seed.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_platform::tls_material::{
    CapiTlsConfig, EndpointTls, PskMaterial, SessionTls, TlsPsk, TlsRole,
};
use wz_runtime_coop::group_transport::NoGroups;
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::stream_link::NoDial;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, SeededEntropy, SetClock, Sim, SimTcpDial, SimUdpSocket, SESSION_HOST};
use super::{client_config, config_zid};
use crate::tls::dtls::{with_dtls, DtlsCalls, DtlsSockets, HostDtls, WithDtls};
use crate::tls::{own_keys, HostTls, HostTlsError, MbedTls};
use crate::{ComposedLinks, CoopConfig, EngineHold, OpenError, Session};

/// The world's IP links with `tls/` links over the secure channel of the build beside them.
type Streams = <<<IpLinks<SimUdpSocket, SimTcpDial, NoDial, NoGroups, crate::LinkCount> as ComposedLinks>::WithTls<
    HostTls<SimTcpDial, SetClock>,
> as ComposedLinks>::Closed as ComposedLinks>::Drawing<SeededEntropy>;

/// The place of their sockets with those of a `dtls/` link beside them.
type Place = crate::OneOf<<Streams as ComposedLinks>::Place, DtlsSockets<SimUdpSocket, SetClock>>;

type Links = WithDtls<<Streams as ComposedLinks>::PlacedIn<Place>, SimUdpSocket, SetClock>;

pub(super) type Engine = Session<Links, SetClock>;

/// What a subscriber heard: each sample's key and payload.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// The host the listeners are on.
pub(super) const LISTENER: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7));

const KEY: &[u8] = b"0123456789abcdef0123456789abcdef";
const OTHER_KEY: &[u8] = b"fedcba9876543210fedcba9876543210";
const NAME: &[u8] = b"wz-node";

/// The two links of a pre-shared key.
const SEALED: [&str; 2] = ["dtls", "tls"];

/// The session `config` opens on `host`, each of its endpoints of the key `key` named `name`.
fn open(
    sim: &Sim,
    host: IpAddr,
    config: super::Stated,
    own: (&[u8], &[u8]),
) -> Result<EngineHold<Engine>, OpenError> {
    let policy = crate::engine::resolve_policy(&config);
    open_under(sim, host, config, policy, own)
}

/// [`open`] under `policy`.
fn open_under(
    sim: &Sim,
    host: IpAddr,
    config: super::Stated,
    policy: SessionPolicy,
    (key, name): (&[u8], &[u8]),
) -> Result<EngineHold<Engine>, OpenError> {
    let own = |role, endpoints: &[String]| -> Vec<EndpointTls> {
        endpoints
            .iter()
            .enumerate()
            .filter(|(_, endpoint)| SEALED.iter().any(|scheme| endpoint.starts_with(scheme)))
            .map(|(row, endpoint)| EndpointTls {
                role,
                row,
                endpoint: endpoint.clone(),
                tls: CapiTlsConfig {
                    psk: PskMaterial::of(TlsPsk {
                        key: key.to_vec().into(),
                        identity: name.to_vec(),
                        takes_tls12: false,
                    }),
                    ..CapiTlsConfig::default()
                },
                dials: true,
                handshake_timeout_ms: None,
            })
            .collect()
    };
    let tls = SessionTls {
        session: CapiTlsConfig::default(),
        endpoints: [
            own(TlsRole::Dial, config.dials()),
            own(TlsRole::Listen, config.listens()),
        ]
        .into_iter()
        .flatten()
        .collect(),
        ..SessionTls::default()
    };
    let streams = HostTls::from_session(SimTcpDial::on(host), &tls, 10_000, &sim.clock())
        .unwrap_or_else(|_| panic!("the session's tls/ keys"));
    let datagrams = HostDtls::from_session((), host, &tls, sim.clock(), DtlsCalls::every())
        .unwrap_or_else(|_| panic!("the session's dtls/ keys"));
    let links = IpLinks::new(host, SimTcpDial::on(host))
        .counted_by::<crate::LinkCount>()
        .with_tls(streams)
        .closed()
        .waited_by_owner()
        .drawing()
        .placed_in::<Place>();
    let links = with_dtls(links, datagrams).waited_by_owner();
    sim.open_over(links, host, config, policy, crate::OpenKeyIds::none())
}

/// A session on [`LISTENER`] that listens on a port of `scheme` the system picks, and the endpoint
/// it bound.
pub(super) fn listening(sim: &Sim, scheme: &str) -> (EngineHold<Engine>, String) {
    listening_under(sim, scheme, SessionPolicy::defaults())
}

/// [`listening`] under `policy`.
pub(super) fn listening_under(
    sim: &Sim,
    scheme: &str,
    policy: SessionPolicy,
) -> (EngineHold<Engine>, String) {
    listening_for(sim, scheme, policy, client_config().max_faces)
}

/// [`listening_under`] of a session that holds at most `max_faces` links.
fn listening_for(
    sim: &Sim,
    scheme: &str,
    policy: SessionPolicy,
    max_faces: usize,
) -> (EngineHold<Engine>, String) {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            lease_ms: 60_000,
            max_faces,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec![format!("{scheme}/{LISTENER}:0")]);
    let engine = open_under(sim, LISTENER, config, policy, (KEY, NAME))
        .unwrap_or_else(|refused| panic!("the {scheme}/ listener opens: {refused:?}"));
    let bound = super::listened(&engine).pop().expect("one port is bound");
    (engine, bound)
}

/// A client that dials `endpoint` with the key and the name `own`.
fn dialling(
    sim: &Sim,
    endpoint: &str,
    own: (&[u8], &[u8]),
) -> Result<EngineHold<Engine>, OpenError> {
    open(sim, SESSION_HOST, dials(0xc1, endpoint), own)
}

/// A client of the node `zid` on `host` that dials `endpoint` with the listener's key and name.
pub(super) fn dialling_as(
    sim: &Sim,
    host: IpAddr,
    zid: u8,
    endpoint: &str,
) -> Result<EngineHold<Engine>, OpenError> {
    open(sim, host, dials(zid, endpoint), (KEY, NAME))
}

/// [`dialling_as`] under `policy`, its open given `within_ms`.
#[cfg(feature = "connectivity")]
pub(super) fn dialling_under(
    sim: &Sim,
    host: IpAddr,
    zid: u8,
    endpoint: &str,
    policy: SessionPolicy,
    within_ms: u64,
) -> Result<EngineHold<Engine>, OpenError> {
    let config = dials(zid, endpoint).with(|config| CoopConfig {
        open_timeout_ms: within_ms,
        ..config
    });
    open_under(sim, host, config, policy, (KEY, NAME))
}

/// [`dialling_under`] on [`SESSION_HOST`] of a node that states batches of `batch` bytes.
#[cfg(feature = "connectivity")]
pub(super) fn dialling_in_batches_of(
    sim: &Sim,
    batch: u16,
    endpoint: &str,
    policy: SessionPolicy,
    within_ms: u64,
) -> Result<EngineHold<Engine>, OpenError> {
    let config = dials(0xc1, endpoint).with(|config| CoopConfig {
        open_timeout_ms: within_ms,
        batch_size: batch,
        ..config
    });
    open_under(sim, SESSION_HOST, config, policy, (KEY, NAME))
}

/// The config of a client of the node `zid` that dials `endpoint`.
fn dials(zid: u8, endpoint: &str) -> super::Stated {
    client_config()
        .with(|config| CoopConfig {
            lease_ms: 60_000,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(zid),
            ..asks
        })
        .dial(vec![endpoint.to_owned()])
}

/// What a subscriber of `engine` on `pattern` hears.
fn hear(engine: &Engine, pattern: &str) -> Heard {
    let heard = Heard::default();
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

fn put(from: &Engine, key: &str, payload: &[u8]) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    from.publish_on_wire_all(key, &WireKey::literal(), payload, &remote)
        .expect("a put the link carries");
}

/// The payloads `heard` holds, in the order they were heard.
fn payloads(heard: &Heard) -> Vec<Vec<u8>> {
    let heard = heard.lock().unwrap();
    heard.iter().map(|(_, payload)| payload.clone()).collect()
}

/// The payload of put `n`.
fn numbered(n: u16) -> Vec<u8> {
    n.to_be_bytes().to_vec()
}

/// Whether `bytes` hold `part` somewhere.
fn hold(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|at| at == part)
}

const SAID: &[u8] = b"what one session says to the other";
const SAID_ON: &str = "lab/said";

/// What the network carried from the host `from` while two sessions opened over a link of
/// `scheme` and each put [`SAID`] to the other, which heard it: each stream and each datagram.
fn carried_from(seed: u64, scheme: &str, from: IpAddr) -> Vec<Vec<u8>> {
    let sim = Sim::new(seed);
    sim.keep_datagrams();
    sim.record_writes_from(from);
    let (listener, endpoint) = listening(&sim, scheme);
    let at_listener = hear(&listener, "lab/**");
    let _listens = sim.beside(&listener);
    let client = dialling(&sim, &endpoint, (KEY, NAME))
        .unwrap_or_else(|refused| panic!("the {scheme}/ dial opens: {refused:?}"));
    let at_client = hear(&client, "lab/**");
    let _steps = sim.beside(&client);
    sim.turns_to_rest();
    for (by, heard) in [(&client, &at_listener), (&listener, &at_client)] {
        put(by, SAID_ON, SAID);
        sim.turns_until("the put to be heard", || payloads(heard) == [SAID]);
    }
    let datagrams = sim.kept_datagrams();
    let datagrams = datagrams.into_iter().filter(|sent| sent.from.ip() == from);
    let mut carried = sim.recorded_writes();
    carried.extend(datagrams.map(|sent| sent.bytes));
    carried
}

/// Neither end of a `dtls/` or a `tls/` link shows the network its key, as its bytes or as the hex
/// an endpoint states it by, nor the key expression or the payload of a put. CONTROL: the dial's
/// hello or key exchange names the key in the clear, and the same sessions over `udp/` and `tcp/`
/// show the put. Turned red by a link carried by the host's own `udp/` or `tcp/` one, or a name
/// told that holds the key.
#[test]
fn neither_the_key_nor_a_put_is_shown_to_the_network() {
    let hex = |upper: bool| -> Vec<u8> {
        let digits = KEY.iter().map(|byte| match upper {
            true => format!("{byte:02X}"),
            false => format!("{byte:02x}"),
        });
        digits.collect::<String>().into_bytes()
    };
    let hidden = [
        KEY.to_vec(),
        hex(false),
        hex(true),
        SAID.to_vec(),
        SAID_ON.as_bytes().to_vec(),
    ];
    each_seed(|seed| {
        for from in [SESSION_HOST, LISTENER] {
            for scheme in SEALED {
                let carried = carried_from(seed, scheme, from);
                assert!(!carried.is_empty(), "{scheme} from {from}");
                for (which, secret) in hidden.iter().enumerate() {
                    assert!(
                        !carried.iter().any(|bytes| hold(bytes, secret)),
                        "{scheme} from {from} shows secret {which}"
                    );
                }
                if from == SESSION_HOST {
                    assert!(
                        carried.iter().any(|bytes| hold(bytes, NAME)),
                        "CONTROL: the {scheme}/ dial names its key"
                    );
                }
            }
            for scheme in ["udp", "tcp"] {
                let carried = carried_from(seed, scheme, from);
                for shown in [SAID, SAID_ON.as_bytes()] {
                    assert!(
                        carried.iter().any(|bytes| hold(bytes, shown)),
                        "CONTROL: {scheme} from {from}"
                    );
                }
            }
        }
    });
}

/// A dial of the listener's key by another name, and one of another key by the listener's name,
/// open no session over either link, and the listener holds no face of them. CONTROL: a dial of the
/// listener's own key and name opens. Turned red by a listener that takes a key by its bytes alone or a
/// name without its key.
#[test]
fn a_dial_of_another_name_or_another_key_opens_no_session() {
    each_seed(|seed| {
        for scheme in SEALED {
            let sim = Sim::new(seed);
            // A `dtls/` listener answers a key that is not its own with nothing, so the dial ends
            // where its budget does.
            sim.spend_idle_waits();
            let (listener, endpoint) = listening(&sim, scheme);
            let _listens = sim.beside(&listener);
            for other in [(KEY, &b"wz-other"[..]), (OTHER_KEY, NAME)] {
                let opened = dialling(&sim, &endpoint, other);
                assert!(
                    matches!(opened, Err(OpenError::Unreachable(_))),
                    "{scheme}: {:?}",
                    opened.err()
                );
                assert_eq!(listener.faces_up(), 0, "{scheme}");
            }
            let own = dialling(&sim, &endpoint, (KEY, NAME));
            assert!(own.is_ok(), "CONTROL: {scheme}: {:?}", own.err());
        }
    });
}

/// What a dial of the key and the name `own` meets at a `dtls/` listener that refuses it: the kind
/// and the length of each datagram the listener sent, and how long the open took, in milliseconds.
fn refused_dtls_dial(seed: u64, own: (&[u8], &[u8])) -> (Vec<(u8, usize)>, u64) {
    let sim = Sim::new(seed);
    sim.keep_datagrams();
    sim.spend_idle_waits();
    let (listener, endpoint) = listening(&sim, "dtls");
    let _listens = sim.beside(&listener);
    let began_us = sim.clock().now_us();
    assert!(dialling(&sim, &endpoint, own).is_err());
    let took_ms = (sim.clock().now_us() - began_us) / 1_000;
    let sent = sim.kept_datagrams();
    let sent = sent.iter().filter(|sent| sent.from.ip() == LISTENER);
    let shape = sent.map(|sent| (sent.bytes[0], sent.bytes.len()));
    (shape.collect(), took_ms)
}

/// A dial of a name the `dtls/` listener does not know ends as one of another key does: the
/// listener sends the same datagrams, none of them an alert (RFC 6347 section 4.1.2.7), and the
/// dial waits as long, so nothing tells a stranger which names there are. Turned red by a listener
/// that says it knows no such name (`psk_named` in `wz-tls-mbedtls`'s `csrc/wz_tls.c`).
#[test]
fn a_dtls_dial_of_an_unknown_name_ends_as_one_of_another_key_does() {
    const ALERT: u8 = 21;
    each_seed(|seed| {
        let another_key = refused_dtls_dial(seed, (OTHER_KEY, NAME));
        let answers = &another_key.0;
        assert!(!answers.is_empty(), "CONTROL: the listener's own flight");
        assert!(
            answers.iter().all(|(kind, _)| *kind != ALERT),
            "{answers:?}"
        );
        assert_eq!(refused_dtls_dial(seed, (KEY, b"wz-nodf")), another_key);
    });
}

/// A full `dtls/` listener that refuses a node under `fin` says nothing inside the secure channel:
/// the channel stands before the listener reads the node's first message, so what is left to say is
/// the channel's own end (RFC 6347 section 4.1, an alert), which the node reads as its link's, as
/// over `tls/`. The node's open fails within the time it was given, and one made once there is room
/// is done. The CONTROL is `close-with-reason`, whose Close goes as a record of data ahead of that
/// end. Turned red by a `fin` refusal that writes on a datagram link (`close_unplaced`), or a
/// refused link whose channel ends with nothing said of it.
#[test]
fn a_full_dtls_listener_under_fin_says_only_that_the_channel_ends() {
    use wz_session_core::policy::LinkRefusal;

    const ALERT: u8 = 21;
    const DATA: u8 = 23;
    const REFUSED: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));
    each_seed(|seed| {
        for (value, closes) in [
            (LinkRefusal::Fin, false),
            (LinkRefusal::CloseWithReason, true),
        ] {
            let sim = Sim::new(seed);
            sim.spend_idle_waits();
            let mut policy = SessionPolicy::defaults();
            policy
                .select_link_refusal(value)
                .expect("a test build's domain keeps every value");
            let (listener, endpoint) = listening_for(&sim, "dtls", policy, 1);
            let _listens = sim.beside(&listener);
            let held = dialling(&sim, &endpoint, (KEY, NAME))
                .unwrap_or_else(|refused| panic!("{value:?}: the first node: {refused:?}"));
            sim.keep_datagrams();
            let refused = dialling_as(&sim, REFUSED, 0xc2, &endpoint);
            assert!(
                matches!(refused, Err(OpenError::Unreachable(_))),
                "{value:?}: {:?}",
                refused.err()
            );
            let kept = sim.kept_datagrams();
            let told: Vec<u8> = kept
                .iter()
                .filter(|sent| sent.from.ip() == LISTENER && sent.to.ip() == REFUSED)
                .map(|sent| sent.bytes[0])
                .collect();
            assert!(
                told.contains(&ALERT),
                "{value:?}: the end is told: {told:?}"
            );
            assert_eq!(told.contains(&DATA), closes, "{value:?}: {told:?}");
            assert_eq!(listener.faces_up(), 1, "{value:?}: the first node's face");
            drop(held);
            let taken = dialling_as(&sim, REFUSED, 0xc2, &endpoint);
            assert!(taken.is_ok(), "{value:?}: with room: {:?}", taken.err());
        }
    });
}

/// How many puts a test of a faulty network sends each way.
const PUTS: u16 = 48;

/// Over a network that delivers every datagram twice, the handshakes' among them, a client opens
/// its session and each end hears each put of the other once, in the order they were put. Turned
/// red by a handshake that ends at a datagram it was given before, or records whose repeats are
/// opened again.
#[test]
fn over_a_network_that_repeats_every_datagram_each_put_is_heard_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.double_datagrams();
        let (listener, endpoint) = listening(&sim, "dtls");
        let at_listener = hear(&listener, "lab/**");
        let _listens = sim.beside(&listener);
        let client = dialling(&sim, &endpoint, (KEY, NAME))
            .unwrap_or_else(|refused| panic!("the dial opens: {refused:?}"));
        let at_client = hear(&client, "lab/**");
        let _steps = sim.beside(&client);
        sim.turns_to_rest();
        for n in 0..PUTS {
            put(&client, "lab/up", &numbered(n));
            put(&listener, "lab/down", &numbered(n));
            sim.turns_to_rest();
        }
        let all: Vec<_> = (0..PUTS).map(numbered).collect();
        assert_eq!(payloads(&at_listener), all);
        assert_eq!(payloads(&at_client), all);
        assert_eq!(listener.faces_up(), 1);
    });
}

/// Every datagram two sessions sent each other, their handshake's among them, sent again to both
/// ends once the puts are heard makes neither hear anything, ends neither session, and leaves the
/// link carrying puts both ways. Turned red by a port that begins a session anew at an old hello, or
/// by records opened a second time.
#[test]
fn what_two_sessions_said_sent_again_is_heard_by_neither() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.keep_datagrams();
        let (listener, endpoint) = listening(&sim, "dtls");
        let at_listener = hear(&listener, "lab/**");
        let _listens = sim.beside(&listener);
        let client = dialling(&sim, &endpoint, (KEY, NAME))
            .unwrap_or_else(|refused| panic!("the dial opens: {refused:?}"));
        let at_client = hear(&client, "lab/**");
        let _steps = sim.beside(&client);
        sim.turns_to_rest();
        put(&client, "lab/up", &numbered(1));
        put(&listener, "lab/down", &numbered(1));
        sim.turns_to_rest();

        let said = sim.kept_datagrams();
        assert!(said.len() > 2, "CONTROL: the handshake and the puts");
        for datagram in &said {
            sim.arrive_again(datagram);
            sim.turns_to_rest();
        }
        assert_eq!(payloads(&at_listener), [numbered(1)]);
        assert_eq!(payloads(&at_client), [numbered(1)]);

        put(&client, "lab/up", &numbered(2));
        put(&listener, "lab/down", &numbered(2));
        sim.turns_to_rest();
        assert_eq!(payloads(&at_listener), [numbered(1), numbered(2)]);
        assert_eq!(payloads(&at_client), [numbered(1), numbered(2)]);
        assert_eq!(listener.faces_up(), 1);
        assert!(!SessionDrive::is_closed(&*client));
    });
}

/// Over a network that loses, repeats and disorders datagrams, what each end hears of the other's puts
/// is in the order they were put with none twice, and the sessions live: once the network
/// is whole again each hears a put of the other. CONTROL: over the seeds the network took some put.
/// Turned red by a record opened twice or one that came late handed up, or a session ended by a
/// record it cannot open.
#[test]
fn over_a_network_that_loses_repeats_and_disorders_each_put_is_heard_at_most_once() {
    let taken = Mutex::new(0usize);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listening(&sim, "dtls");
        let at_listener = hear(&listener, "lab/**");
        let _listens = sim.beside(&listener);
        let client = dialling(&sim, &endpoint, (KEY, NAME))
            .unwrap_or_else(|refused| panic!("the dial opens: {refused:?}"));
        let at_client = hear(&client, "lab/**");
        let _steps = sim.beside(&client);
        sim.turns_to_rest();

        sim.double_datagrams();
        sim.disorder();
        for n in 0..PUTS {
            put(&client, "lab/up", &numbered(n));
            put(&listener, "lab/down", &numbered(n));
            // Several puts are queued at each end at once, which one can arrive ahead of.
            if n % 4 == 3 {
                sim.turns_to_rest();
            }
        }
        for heard in [&at_listener, &at_client] {
            let heard = payloads(heard);
            assert!(
                heard.windows(2).all(|two| two[0] < two[1]),
                "in the order they were put, none twice: {heard:?}"
            );
            assert!(!heard.is_empty());
            *taken.lock().unwrap() += usize::from(PUTS) - heard.len();
        }

        sim.settle_datagrams();
        put(&client, "lab/up", &numbered(PUTS));
        put(&listener, "lab/down", &numbered(PUTS));
        sim.turns_to_rest();
        for heard in [&at_listener, &at_client] {
            assert_eq!(payloads(heard).last(), Some(&numbered(PUTS)));
        }
        assert_eq!(listener.faces_up(), 1);
    });
    assert!(taken.into_inner().unwrap() > 0, "CONTROL");
}

/// The host of a peer that says its hellos to a `dtls/` port and nothing after them.
#[cfg(all(feature = "std", feature = "udp-listen"))]
const SILENT: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));

/// How long the library first waits before it sends a flight again, in milliseconds.
#[cfg(all(feature = "std", feature = "udp-listen"))]
const FLIGHT_AGAIN_MS: u64 = 1_000;

/// The run of the tests of a flight sent again: how long after the listener's flight to a peer that
/// fell silent mid-handshake it sent the flight again, in milliseconds of the clock, which the
/// waits of its reads alone move. The listener holds the link of another peer, at rest. `linked`: the
/// silent peer's hellos are taken by the read of that link, no pass told of the port
/// (`Takes::ports_kept_out`).
#[cfg(all(feature = "std", feature = "udp-listen"))]
fn flight_sent_again_after(seed: u64, linked: bool) -> u64 {
    use std::net::SocketAddr;
    use std::sync::atomic::Ordering;

    use wz_runtime_coop::dtls_link::DtlsOpen;
    use wz_runtime_coop::stream_link::DialPeer;
    use wz_runtime_coop::udp_link::DatagramSocket;

    let sim = Sim::new(seed);
    sim.keep_datagrams();
    let (listener, endpoint) = listening(&sim, "dtls");
    let _client = {
        let _listens = sim.beside(&listener);
        let client = dialling(&sim, &endpoint, (KEY, NAME))
            .unwrap_or_else(|refused| panic!("the dial opens: {refused:?}"));
        let _steps = sim.beside(&client);
        sim.turns_to_rest();
        client
    };
    let told = || {
        let sent = sim.kept_datagrams();
        sent.iter()
            .filter(|sent| sent.from.ip() == LISTENER && sent.to.ip() == SILENT)
            .count()
    };
    let at: SocketAddr = endpoint
        .strip_prefix("dtls/")
        .and_then(|at| at.parse().ok())
        .expect("the port's address");
    let tls = SessionTls {
        session: CapiTlsConfig::default(),
        endpoints: vec![EndpointTls {
            role: TlsRole::Dial,
            row: 0,
            endpoint: endpoint.clone(),
            tls: CapiTlsConfig {
                psk: PskMaterial::of(TlsPsk {
                    key: KEY.to_vec().into(),
                    identity: NAME.to_vec(),
                    takes_tls12: false,
                }),
                ..CapiTlsConfig::default()
            },
            dials: true,
            handshake_timeout_ms: None,
        }],
        ..SessionTls::default()
    };
    let dialler = HostDtls::<SimUdpSocket, SetClock>::from_session(
        (),
        SILENT,
        &tls,
        sim.clock(),
        DtlsCalls::every(),
    )
    .unwrap_or_else(|_| panic!("the silent peer's key"));
    // The entries of the listener's wait lie as reads at rest leave them.
    for _ in 0..4 {
        let _ = SessionDrive::read(&*listener, false);
    }
    listener
        .takes
        .ports_kept_out
        .store(linked, Ordering::SeqCst);
    let silent = dialler
        .dial(at, DialPeer::in_row(&endpoint, 0))
        .unwrap_or_else(|_| panic!("the silent peer's dial begins"));
    sim.reads_until(&listener, "the cookie request", || told() > 0);
    let asked = told();
    assert!(
        matches!(silent.sealed(), Ok(false)),
        "the hello again, with its cookie"
    );
    sim.reads_until(&listener, "the port's flight", || told() > asked);
    let _ = SessionDrive::read(&*listener, false);
    listener.takes.ports_kept_out.store(false, Ordering::SeqCst);
    let flight = told();
    let left_us = sim.clock().now_us();
    sim.spend_idle_waits();
    sim.reads_until(&listener, "the flight sent again", || told() > flight);
    (sim.clock().now_us() - left_us) / 1_000
}

/// A `dtls/` port sends a lost flight again as its timer falls due to a read that waits, though the
/// peer it handshakes with says nothing and the session's other link is at rest; whether the wait
/// found the port for the peer's hellos, or the read of the other link took them off the one socket
/// the two share and no wait found the port. Turned red by a wait that keeps the entries put before
/// the handshake began (`SessionWaits::KEPT`), whose bound knows no timer of the port's stack: by a
/// link's read that asks the port nothing (`UdpPort::pump`, `DatagramSocket::began_timer`).
#[cfg(all(feature = "std", feature = "udp-listen"))]
#[test]
fn a_dtls_port_sends_a_lost_flight_again_to_a_read_that_waits() {
    for linked in [false, true] {
        each_seed(|seed| {
            let after = flight_sent_again_after(seed, linked);
            assert_eq!(after, FLIGHT_AGAIN_MS, "linked {linked}, seed {seed:#x}");
        });
    }
}

/// A step takes all its link holds, however far past what one pass of the rows takes, and returns,
/// whatever the link carries its batches in and whichever end dialled it: a program that steps its
/// session once in a while would lose to a full socket of datagrams what a step left there. A step of
/// no wait takes a socket's worth, and more for as long as a millisecond, and its report says at once that the next one is due
/// where the link may hold more, and not where it was read to its end. Where the peer is always ahead,
/// a value put for each one heard, a step returns all the same, one with a time within that time and
/// the callback it ends in, one of no time a millisecond past what it takes at least, and both ends keep their link past three leases, though the callbacks of a
/// step of no time outlast a KeepAlive's interval. Turned red by a link of datagrams that says after
/// each that it holds no more (`Behind::PartMore`), by a step of one pass
/// (`Session::read_what_is_there`), by one that goes on for as long as its peer sends, by a run of
/// units that reads on whatever the clock (`LinkSession::take_input_now`), or by a report that waits
/// for the input a link holds. Run under each seed of `SEEDS`.
#[test]
fn a_step_takes_all_its_link_holds_within_its_time() {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

    /// More than one pass takes of a link, within what a step of no time takes.
    const HELD: u16 = 100;
    /// More than a step of no time takes where its callbacks take that millisecond for less.
    const FLOODED: u16 = 700;
    /// What a step of no time takes at most: a socket's worth, and the rest of the pass.
    const MOST: usize = 256 + 32;
    const LEASE_MS: u64 = 10_000;
    /// How long a callback runs of which a socket's worth takes more than a millisecond, and one of
    /// which more than that takes less.
    const LONG_US: u64 = 10;
    const SHORT_US: u64 = 1;
    /// How long a callback of the peer that is always ahead runs, and a step that has a time.
    const CALL_US: u64 = 20_000;
    const STEP_MS: u32 = 50;
    const {
        assert!(HELD as usize > 2 * 32 && (HELD as usize) < 256 && FLOODED as usize > 2 * MOST);
        assert!(256 * CALL_US > LEASE_MS * 1_000 / 4);
        assert!(256 * LONG_US > 1_000 && FLOODED as u64 * SHORT_US < 1_000);
        assert!(256 * SHORT_US < 1_000);
    }
    const KEY: &str = "demo/held";

    each_seed(|seed| {
        for scheme in ["udp", "dtls", "tcp", "tls"] {
            for dialled in [true, false] {
                let case = format!("seed {seed:#x}, {scheme}, the end that dialled: {dialled}");
                let sim = Sim::new(seed);
                let (listener, endpoint) = listening(&sim, scheme);
                let turned = sim.beside(&listener);
                let config = dials(0xc1, &endpoint).with(|config| CoopConfig {
                    lease_ms: LEASE_MS,
                    ..config
                });
                let dialler = open(&sim, SESSION_HOST, config, (self::KEY, NAME))
                    .unwrap_or_else(|refused| panic!("{case}: {refused:?}"));
                sim.turns_until("the listener to hold the link", || listener.faces_up() == 1);
                let (own, peer) = match dialled {
                    true => (&dialler, &listener),
                    false => (&listener, &dialler),
                };
                let dialler_turned = sim.beside(&dialler);
                let heard: Arc<Mutex<Vec<u16>>> = Arc::default();
                // How long each callback runs, and the peer's next value put in it, where one is.
                let call_us: Arc<AtomicU64> = Arc::default();
                let is_ahead: Arc<AtomicBool> = Arc::default();
                let (into, runs, clock) = (heard.clone(), call_us.clone(), sim.clock());
                let puts = is_ahead.clone();
                let ahead = EngineHold::downgrade(peer);
                own.declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock()
                                .unwrap()
                                .push(u16::from_be_bytes(sample.payload.try_into().unwrap()));
                            clock.advance_us(runs.load(Relaxed));
                            if puts.load(Relaxed) {
                                let peer = ahead.upgrade().expect("the peer stands");
                                let _ = SessionDrive::step_once(&*peer, 0);
                                put(&peer, KEY, &numbered(0));
                            }
                        }),
                    ),
                )
                .expect("the session declares");
                sim.turns_to_rest();
                // The test's thread alone steps both from here on.
                drop((turned, dialler_turned));
                let step = |most_ms: u32| {
                    let report = own.step_reported(most_ms);
                    report.unwrap_or_else(|refused| panic!("{case}: {refused:?}"))
                };
                let count = || heard.lock().unwrap().len();

                for value in 0..HELD {
                    put(peer, KEY, &numbered(value));
                }
                let report = step(0);
                let first = core::mem::take(&mut *heard.lock().unwrap());
                assert_eq!(first, (0..HELD).collect::<Vec<_>>(), "{case}: one step");
                assert_ne!(report.next_due_ms, 0, "{case}: the link holds no more");

                call_us.store(SHORT_US, Relaxed);
                for value in 0..FLOODED {
                    put(peer, KEY, &numbered(value));
                }
                assert_ne!(step(0).next_due_ms, 0, "{case}: the link holds no more");
                let all = core::mem::take(&mut *heard.lock().unwrap());
                assert_eq!(all, (0..FLOODED).collect::<Vec<_>>(), "{case}: one step");

                call_us.store(LONG_US, Relaxed);
                for value in 0..FLOODED {
                    put(peer, KEY, &numbered(value));
                }
                let mut before = 0;
                while step(0).next_due_ms == 0 {
                    let took = count() - before;
                    assert!((256..=MOST).contains(&took), "{case}: {took} in a step");
                    before += took;
                }
                let all = core::mem::take(&mut *heard.lock().unwrap());
                assert_eq!(
                    all,
                    (0..FLOODED).collect::<Vec<_>>(),
                    "{case}: told of the rest"
                );

                call_us.store(SHORT_US, Relaxed);
                is_ahead.store(true, Relaxed);
                put(peer, KEY, &numbered(0));
                let began_us = sim.clock().now_us();
                let report = step(0);
                let took_us = sim.clock().now_us() - began_us;
                // The millisecond is counted from the first pass's end, and a pass begun in it is ended:
                // each a run of the link, and one more of what a port sorted to it meanwhile.
                assert!(took_us <= 1_000 + 4 * 32 * SHORT_US, "{case}: {took_us} us");
                if scheme != "tcp" {
                    assert!(took_us >= 1_000, "{case}: {took_us} us");
                    assert_eq!(report.next_due_ms, 0, "{case}: the peer is ahead");
                }

                call_us.store(CALL_US, Relaxed);
                let began_us = sim.clock().now_us();
                let report = step(STEP_MS);
                let took_us = sim.clock().now_us() - began_us;
                let bound_us = u64::from(STEP_MS) * 1_000 + CALL_US;
                assert!(took_us <= bound_us, "{case}: {took_us} us");
                // A stream read short held nothing behind it when it was read, so what came since is the
                // next step's to find; of datagrams and records nothing says so but a read that finds none.
                if scheme != "tcp" {
                    assert_eq!(report.next_due_ms, 0, "{case}: the peer is ahead");
                }
                while sim.clock().now_us() - began_us < 3 * LEASE_MS * 1_000 {
                    let before = count();
                    step(0);
                    assert!((1..=MOST).contains(&(count() - before)), "{case}");
                    assert_eq!((own.faces_up(), peer.faces_up()), (1, 1), "{case}: heard");
                }
                is_ahead.store(false, Relaxed);
                call_us.store(0, Relaxed);
                SessionDrive::close(&**own);
                SessionDrive::close(&**peer);
            }
        }
    });
}

/// A caller that hands no maker of pre-shared keys makes no channel of a key: a config that states
/// one is refused, never met with a certificate's. The same config with the makers of the build is
/// made. Turned red by a channel that makes the key itself.
#[test]
fn a_caller_without_the_pre_shared_keys_makes_no_channel_of_one() {
    let sim = Sim::new(1);
    let tls = SessionTls {
        session: CapiTlsConfig {
            psk: PskMaterial::of(TlsPsk {
                key: KEY.to_vec().into(),
                identity: NAME.to_vec(),
                takes_tls12: false,
            }),
            ..CapiTlsConfig::default()
        },
        ..SessionTls::default()
    };
    let made = |keys| {
        let mut place = core::mem::MaybeUninit::<HostTls<SimTcpDial, SetClock>>::uninit();
        let made = HostTls::from_session_in(
            SimTcpDial::on(LISTENER),
            &tls,
            keys,
            10_000,
            &sim.clock(),
            &mut place,
        );
        if made.is_ok() {
            // SAFETY: written whole where the maker answered `Ok`, and read by nothing after.
            unsafe { place.assume_init_drop() };
        }
        made
    };
    assert!(matches!(made(None), Err(HostTlsError::Config(_))));
    assert!(made(own_keys::<MbedTls>()).is_ok());
}
