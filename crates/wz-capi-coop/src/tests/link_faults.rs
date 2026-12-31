// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session does when the network fails one of its links under it, end to end: a listener
//! and a client that dials it, the engine at both ends over a stream of the simulated world
//! (`tests::sim`), each handed to the world, under each seed of its list. The world breaks a
//! port, fails a stream's writes while its reads go on, or hands a stream bytes no session wrote;
//! what is asserted is what each end then does to its faces, its links and its dials.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, DialCount, HandedSession, IpEngine, Sim, SESSION_HOST, STAND_IN_AT};
use super::{client_config, config_zid, CatchAll};
use crate::CoopConfig;

/// Where the listener takes its peers.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The host the client dials from.
const DIALLER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The key every put here is made on, which each end's subscriber matches.
const KEY: &str = "demo/fault/x";

/// A peer of the world that listens at [`LISTENER_AT`] and dials nothing, handed to the world.
fn listening(sim: &Sim) -> HandedSession {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec![format!("tcp/{LISTENER_AT}")]);
    sim.open_handed(SESSION_HOST, config)
}

/// A client of the world that dials the listener, handed to the world: it dials a lost link
/// again at once (`client_config`), and again 50 ms after a round no one answered, where without a
/// redial wait it would end with its link.
fn dialling(sim: &Sim) -> HandedSession {
    let config = client_config()
        .with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xc1),
            ..asks
        })
        .dial(vec![format!("tcp/{LISTENER_AT}")]);
    sim.open_handed(DIALLER_HOST, config)
}

/// A subscriber of `session` on every key here, and the payload of each sample it was handed, in
/// the order it was handed them.
fn hearing(session: &IpEngine) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let into = heard.clone();
    session
        .declare_entity_on_wire(
            "demo/fault/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// `session` puts `payload` on [`KEY`], to its peers alone, and what the put answered.
fn put(session: &IpEngine, payload: &[u8]) -> Result<(), wz_capi_port::FanoutError> {
    session
        .publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            payload,
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .map(|_| ())
}

/// Whether each end holds its one face.
fn both_up(listener: &IpEngine, client: &IpEngine) -> bool {
    listener.faces_up() == 1 && client.faces_up() == 1
}

/// A listener and a client of a world of `seed`, the client's link up and the world at rest,
/// each end's subscriber declared to the other before the link came up: the world, the listener
/// and what it heard, the client and what it heard, and where the client's stream is bound on its
/// host.
#[allow(clippy::type_complexity)]
fn linked(
    seed: u64,
) -> (
    Sim,
    (HandedSession, Arc<Mutex<Vec<Vec<u8>>>>),
    (HandedSession, Arc<Mutex<Vec<Vec<u8>>>>),
    SocketAddr,
) {
    let sim = Sim::new(seed);
    sim.record_writes_from(DIALLER_HOST);
    let listener = listening(&sim);
    let listener_heard = hearing(&listener);
    let client = dialling(&sim);
    let client_heard = hearing(&client);
    sim.turns_until("the client's link to come up", || {
        both_up(&listener, &client)
    });
    sim.turns_to_rest();
    let at = sim
        .dialled_from(DIALLER_HOST, LISTENER_AT)
        .expect("the client dialled the listener");
    (sim, (listener, listener_heard), (client, client_heard), at)
}

/// The payloads `heard` holds.
fn heard_of(heard: &Mutex<Vec<Vec<u8>>>) -> Vec<Vec<u8>> {
    heard.lock().unwrap().clone()
}

/// The clock of `sim` in milliseconds.
fn now_ms(sim: &Sim) -> u64 {
    sim.clock().now_us() / 1_000
}

/// Turn `sim` with the clock moving 100 ms a turn until three of the client's leases passed.
fn three_leases(sim: &Sim) {
    let until = now_ms(sim) + 3 * client_config().lease_ms;
    sim.turns_with_time(100, "three of the client's leases to pass", || {
        now_ms(sim) >= until
    });
}

/// What [`closes_in`] reads of a client's stream whose link was lost and could still be written to:
/// one Close as its last batch, or none in a build that owes its peer none
/// (`wz_session_core::close_reason::LEASE_EXPIRY_CLOSES`).
const LOSS_CLOSES: (usize, bool) = match wz_session_core::close_reason::LEASE_EXPIRY_CLOSES {
    true => (1, true),
    false => (0, false),
};

/// The Closes the batches of one stream `stream` carried, each batch behind its little-endian
/// length: how many batches opened with a Close, and whether the stream's last batch is one. A
/// Close is written in a batch of its own, as a transport message that is no network message's.
fn closes_in(stream: &[u8]) -> (usize, bool) {
    let closes = opened_by(stream, wz_codecs::wire_const::T_MID_CLOSE);
    (
        closes.iter().filter(|close| **close).count(),
        closes.last().is_some_and(|close| *close),
    )
}

/// Whether each batch of `stream`, behind its little-endian length, opens with a transport message
/// of `kind`.
fn opened_by(stream: &[u8], kind: u8) -> Vec<bool> {
    let mut opened = Vec::new();
    let mut at = 0;
    while let Some(head) = stream.get(at..at + 2) {
        let len = usize::from(u16::from_le_bytes([head[0], head[1]]));
        let batch = stream.get(at + 2..).unwrap_or_default();
        opened.push(batch.first().is_some_and(|&id| id & 0x1f == kind));
        at += 2 + len;
    }
    opened
}

/// A listener whose port breaks for good once it took a client keeps the client's face: the
/// face's link stays the one the client dialled, its lease is kept over three of the client's
/// leases on the moving clock, and a put after the loss is heard. The CONTROL is the put before
/// the loss, heard over the same link, and the port listening until it broke. Turned red by a
/// broken port whose loss ends the session or its faces (`LinkPlan::port_refused` of a port that broke),
/// or by a face whose lease is no longer kept once its port went.
#[test]
fn an_accepted_face_outlives_the_port_it_came_in_on() {
    each_seed(|seed| {
        let (sim, (listener, _), (client, heard), _) = linked(seed);
        assert_eq!(put(&listener, b"before"), Ok(()));
        sim.turns_until(
            "CONTROL: the client to hear the put before the loss",
            || heard_of(&heard).len() == 1,
        );
        assert_eq!(
            crate::tests::listened(&listener).len(),
            1,
            "CONTROL: seed {seed:#x}: the port listens"
        );
        sim.break_port_at(LISTENER_AT);
        sim.turns_until("the listener to let its broken port go", || {
            crate::tests::listened(&listener).is_empty()
        });
        three_leases(&sim);
        assert!(
            both_up(&listener, &client),
            "seed {seed:#x}: the accepted face and the client's link stand"
        );
        assert_eq!(
            sim.dialled(DIALLER_HOST, LISTENER_AT),
            DialCount {
                begun: 1,
                made: 1,
                after_made: 0
            },
            "seed {seed:#x}: the link was never dialled again"
        );
        assert_eq!(put(&listener, b"after"), Ok(()));
        sim.turns_until("the client to hear the put after the loss", || {
            heard_of(&heard).len() == 2
        });
        assert_eq!(
            heard_of(&heard),
            vec![b"before".to_vec(), b"after".to_vec()],
            "seed {seed:#x}"
        );
    });
}

/// A listener's port that breaks is listened on again, whatever its open was told of a port it cannot
/// listen on (here, to try once and to fail without it): the wait between two tries is the pace's
/// while another socket holds the address, and once it is let go the port listens and takes a node the
/// session did not know. The face it gave before stands all the while, a put each way heard, under the
/// `listen-in-background` policy and without it. CONTROL: the port listens until it broke, and not while
/// its address is held. Turned red by a broken port let go of (`LinkSupervisor::accept_at`), by one tried
/// for as long as the open's retry lasts, or by a refusal that ends the session of the face.
#[cfg(feature = "listen-in-background")]
#[test]
fn a_port_that_breaks_is_listened_on_again_and_takes_a_newcomer() {
    use wz_runtime_coop::stream_link::StreamDial;
    use wz_session_core::policy::ListenInBackground;

    const NEWCOMER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));
    for behind in [ListenInBackground::Off, ListenInBackground::On] {
        each_seed(|seed| {
            let at = format!("{behind:?}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let config = client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{LISTENER_AT}")]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_listen_in_background(behind)
                .expect("a build carrying listen-in-background admits both");
            let listener = sim.open_handed_under(SESSION_HOST, config, policy);
            let listener_heard = hearing(&listener);
            let client = dialling(&sim);
            let client_heard = hearing(&client);
            sim.turns_until("the client's link to come up", || {
                both_up(&listener, &client)
            });
            sim.turns_to_rest();
            let both_ways = |when: &str| {
                let was = [&listener_heard, &client_heard].map(|heard| heard_of(heard).len());
                assert_eq!(put(&listener, b"down"), Ok(()), "{at}: {when}");
                assert_eq!(put(&client, b"up"), Ok(()), "{at}: {when}");
                sim.turns_to_rest();
                assert_eq!(
                    [&listener_heard, &client_heard].map(|heard| heard_of(heard).len()),
                    was.map(|was| was + 1),
                    "{at}: {when}: a put each way"
                );
            };
            let ports = || crate::tests::listened(&listener).len();
            assert_eq!(ports(), 1, "CONTROL: {at}: the port listens");
            sim.break_port_at(LISTENER_AT);
            sim.turns_until("the listener to find its port broken", || ports() == 0);
            let holder = super::sim::SimTcpDial::on(SESSION_HOST)
                .listen(LISTENER_AT)
                .unwrap_or_else(|_| panic!("the broken port let its address go"));
            for _ in 0..3 {
                // No wait of the pace is longer, so a try is made in each.
                let until = now_ms(&sim) + 1_000;
                sim.turns_with_time(100, "a wait of the port to pass", || now_ms(&sim) >= until);
                assert_eq!(ports(), 0, "CONTROL: {at}: the address is held");
                both_ways("the port tried again");
            }
            drop(holder);
            sim.turns_with_time(100, "the port to be listened on again", || ports() == 1);
            both_ways("the port listening again");
            let newcomer = client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc2),
                    ..asks
                })
                .dial(vec![format!("tcp/{LISTENER_AT}")]);
            let newcomer = sim.open_handed(NEWCOMER_HOST, newcomer);
            sim.turns_until("the newcomer's link to come up", || {
                listener.faces_up() == 2 && newcomer.faces_up() == 1
            });
            both_ways("beside the newcomer");
            assert_eq!(
                sim.dialled(DIALLER_HOST, LISTENER_AT),
                DialCount {
                    begun: 1,
                    made: 1,
                    after_made: 0
                },
                "{at}: the first link was never dialled again"
            );
        });
    }
}

/// A face a listener took on its own TCP port stands, dialled once, and a put each way over it is
/// heard, all the while a port beside its own, held by another socket at the open, is refused, waited
/// for and tried again, and once it is listened on; the port listened on then takes a client of its
/// own. A port that breaks under its faces is
/// [`a_port_that_breaks_is_listened_on_again_and_takes_a_newcomer`]'s. CONTROL: the port beside is listened on only once its holder went. Turned red by
/// a refused port that ends the session it is to be listened on again for
/// (`LinkPlan::port_refused`), or by a listen again that lets the session's faces go.
#[cfg(feature = "listen-in-background")]
#[test]
fn an_accepted_face_stands_while_a_tcp_port_beside_its_own_is_listened_on_again() {
    use wz_runtime_coop::stream_link::StreamDial;
    use wz_session_core::policy::ListenInBackground;

    const BESIDE: SocketAddr = SocketAddr::new(SESSION_HOST, 7448);
    const NEWCOMER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let holder = super::sim::SimTcpDial::on(SESSION_HOST)
            .listen(BESIDE)
            .unwrap_or_else(|_| panic!("the port is free"));
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                persistence: crate::OpenPersistence {
                    listen: wz_session_core::link_life::OpenRetry::Endless,
                    listen_required: false,
                    ..crate::OpenPersistence::default()
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{LISTENER_AT}"), format!("tcp/{BESIDE}")]);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_listen_in_background(ListenInBackground::On)
            .expect("a build carrying listen-in-background admits it");
        let listener = sim.open_handed_under(SESSION_HOST, config, policy);
        let listener_heard = hearing(&listener);
        let client = dialling(&sim);
        let client_heard = hearing(&client);
        sim.turns_until("the client's link to come up", || {
            both_up(&listener, &client)
        });
        sim.turns_to_rest();
        let both_ways = |when: &str| {
            let was = [&listener_heard, &client_heard].map(|heard| heard_of(heard).len());
            assert_eq!(put(&listener, b"down"), Ok(()), "seed {seed:#x}: {when}");
            assert_eq!(put(&client, b"up"), Ok(()), "seed {seed:#x}: {when}");
            sim.turns_to_rest();
            assert_eq!(
                [&listener_heard, &client_heard].map(|heard| heard_of(heard).len()),
                was.map(|was| was + 1),
                "seed {seed:#x}: {when}: a put each way"
            );
        };
        let ports = || crate::tests::listened(&listener).len();
        assert_eq!(
            ports(),
            1,
            "CONTROL: seed {seed:#x}: the port beside is held"
        );
        both_ways("the port beside refused");
        for _ in 0..3 {
            // No wait of the pace is longer, so a try is made in each.
            let until = now_ms(&sim) + 1_000;
            sim.turns_with_time(100, "a wait of the port beside to pass", || {
                now_ms(&sim) >= until
            });
            assert_eq!(ports(), 1, "CONTROL: seed {seed:#x}: still held");
            both_ways("the port beside tried again");
        }
        drop(holder);
        sim.turns_with_time(100, "the port beside to be listened on", || ports() == 2);
        assert!(
            both_up(&listener, &client),
            "seed {seed:#x}: the face stands"
        );
        both_ways("the port beside listening");
        assert_eq!(
            sim.dialled(DIALLER_HOST, LISTENER_AT),
            DialCount {
                begun: 1,
                made: 1,
                after_made: 0
            },
            "seed {seed:#x}: the link was never dialled again"
        );
        let newcomer = client_config()
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc2),
                ..asks
            })
            .dial(vec![format!("tcp/{BESIDE}")]);
        let newcomer = sim.open_handed(NEWCOMER_HOST, newcomer);
        let newcomer_heard = hearing(&newcomer);
        sim.turns_until("the newcomer's link to come up", || {
            listener.faces_up() == 2 && newcomer.faces_up() == 1
        });
        sim.turns_to_rest();
        both_ways("beside the newcomer");
        assert_eq!(
            heard_of(&newcomer_heard),
            [b"down".to_vec()],
            "seed {seed:#x}: the newcomer hears the listener's put"
        );
    });
}

/// A client whose established link reads a batch that does not decode (a `Frame` with no head)
/// writes one Close on it, as the last batch of that link, lets the link go and dials it again at
/// once, as its reconnect says; the link dialled again writes no Close, and over three leases on
/// the moving clock nothing is dialled again. A put after it is heard. The CONTROL is the put
/// before the bad batch. Turned red by a framing error that ends the link with no Close or with
/// two, by a link that stays up past it, or by a dial that is made again and again.
#[test]
fn a_dialled_link_that_reads_a_framing_error_closes_once_and_is_dialled_again() {
    each_seed(|seed| {
        let (sim, (listener, _), (client, heard), at) = linked(seed);
        assert_eq!(put(&listener, b"before"), Ok(()));
        sim.turns_until(
            "CONTROL: the client to hear the put before the bad batch",
            || heard_of(&heard).len() == 1,
        );
        sim.write_into(at, &[1, 0, wz_codecs::wire_const::T_MID_FRAME]);
        sim.turns_until("the client to dial its link again", || {
            sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2 && both_up(&listener, &client)
        });
        sim.turns_to_rest();
        let streams = sim.recorded_writes();
        assert_eq!(streams.len(), 2, "seed {seed:#x}: two links dialled");
        assert_eq!(
            closes_in(&streams[0]),
            (1, true),
            "seed {seed:#x}: the link that read the bad batch ends with its one Close"
        );
        assert_eq!(
            closes_in(&streams[1]),
            (0, false),
            "seed {seed:#x}: the link dialled again wrote no Close"
        );
        three_leases(&sim);
        assert_eq!(
            sim.dialled(DIALLER_HOST, LISTENER_AT),
            DialCount {
                begun: 2,
                made: 2,
                after_made: 1
            },
            "seed {seed:#x}: dialled again once and no more"
        );
        assert!(both_up(&listener, &client), "seed {seed:#x}");
        assert_eq!(put(&listener, b"after"), Ok(()));
        sim.turns_until("the client to hear the put after the bad batch", || {
            heard_of(&heard).len() == 2
        });
    });
}

/// A reliable `Frame` of a put, a record whose id is of neither space (0x08 to 0x18) and a put ends the
/// link of the client that reads it: the first put is heard and the last is not, the link ends with no
/// Close, told as the peer's breach of the protocol and counted, and is dialled again. Both originals
/// end the link there: zenoh-pico's read of the frame fails at the record
/// (`src/protocol/codec/network.c` @
/// `_Z_INFO("Unknown message type received: %d", _Z_MID(*header));`), its dialled client alone with a
/// Close, and zenoh hands the first, ends the frame there and fails to read the id as a transport
/// message (`io/zenoh-transport/src/unicast/universal/rx.rs` @
/// `.map_err(|_| zerror!("{}: decoding error", link.link))?;`), with nothing on the wire. The CONTROL is
/// the same frame without the record, both puts heard and the link kept; and one with a record that is
/// cut short, which ends the link for the same cause and is dialled again as soon, with a Close. Turned
/// red by a record passed over with the rest of its frame (`network_message::pull::lend_next`), or by a
/// Close written for it (`drive::end_by`).
#[test]
fn a_record_of_neither_space_ends_its_link_behind_the_ones_before_it() {
    use wz_session_core::frame_encode::encode_frame_with_push;
    use wz_session_core::push_build::build_push_literal;
    let framed = |value: &[u8]| {
        let push = build_push_literal(KEY, value).expect("a put");
        encode_frame_with_push(0, push, true)
    };
    // The records of a frame follow its header and its number of one byte.
    let last = framed(b"last").split_off(2);
    each_seed(|seed| {
        // A Push of a key longer than the frame.
        const CUT: &[u8] = &[0x3D, 0x00, 0xFF, 0x7F];
        for (record, ends, closes) in [
            (&[][..], false, false),
            (CUT, true, true),
            (&[0x08, 0x01], true, false),
            (&[0x17], true, false),
            (&[0x18, 0x01], true, false),
        ] {
            let what = format!("seed {seed:#x}: {record:02x?}");
            let sim = Sim::new(seed);
            sim.record_writes_from(DIALLER_HOST);
            let _peer =
                sim.tcp_stand_in_announcing(STAND_IN_AT, 0xa1, WhatAmI::Peer, CatchAll::None);
            let config = client_config()
                .with(|config| CoopConfig {
                    redial_ms: core::num::NonZeroU64::new(50),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]);
            let client = sim.open_handed(DIALLER_HOST, config);
            let heard = hearing(&client);
            #[cfg(feature = "connectivity")]
            let departures = super::sim::departure_causes(&client);
            sim.turns_until("the client's link to come up", || client.faces_up() == 1);
            sim.turns_to_rest();
            let at = sim
                .dialled_from(DIALLER_HOST, STAND_IN_AT)
                .expect("the client dialled the peer");
            let batch = [&framed(b"first")[..], record, &last].concat();
            let unit = [&[batch.len() as u8, 0][..], &batch].concat();
            sim.write_into(at, &unit);
            sim.turns_to_rest();
            // The link is dialled again once its departure was told.
            sim.advance_ms(1);
            sim.turns_to_rest();
            let both = [b"first".to_vec(), b"last".to_vec()];
            assert_eq!(
                heard_of(&heard),
                both[..2 - usize::from(ends)],
                "{what}: the puts heard"
            );
            assert_eq!(
                sim.dialled(DIALLER_HOST, STAND_IN_AT).begun,
                1 + usize::from(ends),
                "{what}: dialled again for a link that ended"
            );
            assert_eq!(
                closes_in(&sim.recorded_writes()[0]),
                (usize::from(closes), closes),
                "{what}: the Close written"
            );
            #[cfg(feature = "connectivity")]
            {
                use wz_session_core::link::LinkCauseKind;
                let told = if cfg!(feature = "call-cause") {
                    LinkCauseKind::Protocol
                } else {
                    LinkCauseKind::Other
                };
                let kinds: Vec<_> = departures.lock().unwrap().iter().map(|c| c.kind).collect();
                assert_eq!(kinds, [told][..usize::from(ends)], "{what}: the cause told");
            }
            #[cfg(feature = "session-counts")]
            assert_eq!(
                wz_capi_port::SessionApi::session_counts(&*client)
                    .expect("an open session")
                    .links_lost,
                u64::from(ends),
                "{what}: the links lost"
            );
        }
    });
}

/// A client whose established link reads a length past any batch it takes ends the link at once, the
/// clock standing, with one Close as its last batch where its build owes one ([`LOSS_CLOSES`]), and
/// dials it again, whether the length comes alone or in one read behind a whole batch; a put after
/// it is heard. Turned red by a link that
/// says it holds no input where such a length lies behind a batch (`Behind::after`), whose end then
/// waits for the next thing that turns the session, and by one that takes no Close once it ended
/// on what it could not read (`StreamFlow::unwritable`).
#[test]
fn a_length_past_a_batch_ends_a_dialled_link_at_once_with_its_close() {
    const ALONE: &[u8] = &[0xff, 0xff];
    const BEHIND: &[u8] = &[1, 0, wz_codecs::wire_const::T_MID_KEEP_ALIVE, 0xff, 0xff];
    each_seed(|seed| {
        for bytes in [ALONE, BEHIND] {
            let (sim, (listener, heard), (client, _), at) = linked(seed);
            let since = sim.clock().now_us();
            sim.write_into(at, bytes);
            sim.turns_until("the client to dial its link again", || {
                sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2 && both_up(&listener, &client)
            });
            assert_eq!(
                sim.clock().now_us(),
                since,
                "seed {seed:#x}, {bytes:?}: the clock stood"
            );
            assert_eq!(
                closes_in(&sim.recorded_writes()[0]),
                LOSS_CLOSES,
                "seed {seed:#x}, {bytes:?}: the link ends with the Close its build owes"
            );
            assert_eq!(put(&client, b"after"), Ok(()));
            sim.turns_until("the listener to hear the put after the length", || {
                heard_of(&heard) == [b"after"]
            });
        }
    });
}

/// Under the `reliable-gap-reconnect` that ends a link at every jump, a client whose peer declares
/// still ends the link at a jump behind an old frame, and dials it again: the peer's first frame
/// has been, though it was dropped. The CONTROLs are the old frame alone and the jump alone, which
/// is the peer's first frame, numbered from where its own sending stood: each keeps the link.
/// Turned red by an old frame that leaves the next one passing for the first
/// (`drive::refuse_frame`).
#[test]
fn a_jump_behind_an_old_frame_ends_the_link_of_a_peer_that_declares_still() {
    use wz_codecs::wire_const::{FLAG_T_FRAME_R, T_MID_FRAME};
    use wz_session_core::policy::ReliableGapReconnect;
    const FRAME: u8 = T_MID_FRAME | FLAG_T_FRAME_R;
    // The peer's Open announces 0: the number before it, and one that leaves it out.
    const OLD: &[u8] = &[5, 0, FRAME, 0xff, 0xff, 0xff, 0x7f];
    const JUMP: &[u8] = &[2, 0, FRAME, 1];
    each_seed(|seed| {
        for (frames, dials) in [(&[OLD][..], 1), (&[JUMP], 1), (&[OLD, JUMP], 2)] {
            let sim = Sim::new(seed);
            let _peer =
                sim.tcp_stand_in_announcing(STAND_IN_AT, 0xa1, WhatAmI::Peer, CatchAll::None);
            let config = client_config()
                .with(|config| CoopConfig {
                    redial_ms: core::num::NonZeroU64::new(50),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]);
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_reliable_gap_reconnect(ReliableGapReconnect::Always)
                .expect("a test build carries every value");
            let client = sim.open_handed_under(DIALLER_HOST, config, policy);
            sim.turns_until("the client's link to come up", || client.faces_up() == 1);
            sim.turns_to_rest();
            let at = sim
                .dialled_from(DIALLER_HOST, STAND_IN_AT)
                .expect("the client dialled the peer");
            for frame in frames {
                sim.write_into(at, frame);
                sim.turns_to_rest();
            }
            assert_eq!(
                sim.dialled(DIALLER_HOST, STAND_IN_AT).begun,
                dials,
                "seed {seed:#x}: {} frames, the first {:?}",
                frames.len(),
                frames[0]
            );
        }
    });
}

/// A peer that ends its link at every loss keeps it past a long put its sender cut for want of
/// room, and hears each long put after it whole: a put longer than the link's lane is first
/// offered without a wait and put down, then sent waiting for room, and the number left out to tell
/// the peer of the cut is left out once. CONTROL: the first put began its chain and ended before
/// its last fragment. Turned red by a number taken as a chain is offered, which the chain that
/// leaves then leaves out beside its own (`PlaceState::chain`).
#[test]
fn a_peer_that_ends_its_link_at_a_loss_hears_the_long_puts_behind_one_cut_for_room() {
    use wz_codecs::wire_const::T_MID_FRAGMENT;
    use wz_session_core::policy::{ReliableGapReconnect, SessionPolicy};
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::session_init_params::TxQueueConf;
    const LONG: usize = 3_500;
    let long_put = |session: &IpEngine, of: u8, full: CongestionControl| {
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(full);
        session
            .publish_on_wire_all(KEY, &WireKey::literal(), &[of; LONG], &options)
            .map(|_| ())
    };
    let ends_at_a_loss = |config: &crate::tests::Stated| -> SessionPolicy {
        let mut policy = crate::engine::resolve_policy(config);
        policy
            .select_reliable_gap_reconnect(ReliableGapReconnect::Always)
            .expect("a test build carries every value");
        policy
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(DIALLER_HOST);
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{LISTENER_AT}")]);
        let policy = ends_at_a_loss(&config);
        let listener = sim.open_handed_under(SESSION_HOST, config, policy);
        let heard = hearing(&listener);
        let config = client_config()
            .with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                tx_queue: TxQueueConf {
                    sizes: [2; Priority::NUM],
                    ..config.tx_queue
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![format!("tcp/{LISTENER_AT}")]);
        let client = sim.open_handed(DIALLER_HOST, config);
        sim.turns_until("the client's link to come up", || {
            both_up(&listener, &client)
        });
        sim.turns_to_rest();

        let fragments = || {
            opened_by(&sim.recorded_writes()[0], T_MID_FRAGMENT)
                .iter()
                .filter(|fragment| **fragment)
                .count()
        };
        assert_eq!(long_put(&client, b'0', CongestionControl::Block), Ok(()));
        sim.turns_to_rest();
        assert_eq!(heard_of(&heard).len(), 1, "CONTROL: a long put is heard");
        let whole = fragments();

        sim.withhold_room(LISTENER_AT);
        // A send that ends in its call leaves no fragment with a link whose stream takes none: the
        // chain begins with the one write the stream takes.
        #[cfg(wz_in_place)]
        super::sim::room_for_one_write(LISTENER_AT);
        let _ = long_put(&client, b'c', CongestionControl::Drop);
        sim.give_room(LISTENER_AT);
        sim.turns_to_rest();
        let begun = fragments() - whole;
        assert!(begun > 0 && begun < whole, "CONTROL: {begun} of {whole}");
        assert_eq!(heard_of(&heard).len(), 1, "CONTROL: one was cut");

        for of in *b"123" {
            assert_eq!(long_put(&client, of, CongestionControl::Block), Ok(()));
            sim.turns_to_rest();
        }
        let heard: Vec<(u8, usize)> = heard_of(&heard)
            .iter()
            .map(|payload| (payload[0], payload.len()))
            .collect();
        assert_eq!(
            (heard, sim.dialled(DIALLER_HOST, LISTENER_AT).made),
            (b"0123".iter().map(|of| (*of, LONG)).collect(), 1),
            "seed {seed:#x}: each heard whole, over the one link"
        );
    });
}

/// A client whose peer ends its sending half and reads on tells the peer its end: one Close is the
/// link's last batch where its build owes one ([`LOSS_CLOSES`]), the clock standing, and the client
/// dials again. Turned red
/// by a link that takes no Close once it read its peer's end (`StreamFlow::refuses`).
#[test]
fn a_link_whose_peer_ends_its_sending_half_ends_with_its_close() {
    each_seed(|seed| {
        let (sim, (listener, _), (client, _), at) = linked(seed);
        let since = sim.clock().now_us();
        sim.end_sends_to(at);
        sim.turns_until("the client to dial its link again", || {
            sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2 && both_up(&listener, &client)
        });
        assert_eq!(sim.clock().now_us(), since, "seed {seed:#x}: no wait");
        assert_eq!(
            closes_in(&sim.recorded_writes()[0]),
            LOSS_CLOSES,
            "seed {seed:#x}: the link ends with the Close its build owes"
        );
    });
}

/// A client in Closing whose peer read its Close and let the link go loses the link at once: the
/// end of its stream is the link's loss, which ends Closing beside its own wait, and the clock
/// does not move for it. A framing error leaves the established session for Closing, its Close
/// written. The CONTROL is that one Close. Turned red by a Closing that waits out its closing wait
/// over a link whose peer is gone.
#[test]
fn a_closing_link_whose_peer_let_it_go_is_lost_with_the_clock_standing() {
    each_seed(|seed| {
        // Both ends held for the test: one dropped closes, and a closed client dials nothing.
        let (sim, _listener, _client, at) = linked(seed);
        let since = now_ms(&sim);
        sim.write_into(at, &[1, 0, wz_codecs::wire_const::T_MID_FRAME]);
        sim.turns_until("the client's link to be lost and dialled again", || {
            sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2
        });
        assert_eq!(
            now_ms(&sim),
            since,
            "seed {seed:#x}: the closing link was lost with no wait"
        );
        assert_eq!(
            closes_in(&sim.recorded_writes()[0]),
            (1, true),
            "CONTROL seed {seed:#x}: the link that read the bad batch wrote its Close"
        );
    });
}

/// A client whose link's writes fail while its reads go on loses the link without waiting for a
/// lease to run out, and dials it again at once, as its reconnect says: the link ends once its
/// receive finds nothing more queued, and its close, which can deliver nothing more, lingers for
/// nothing. A put after it reaches the listener; the put whose write failed does not. Turned red by
/// a failed write that leaves the face up until its lease, or the peer's, ends
/// (`StreamFlow::receive`, `StreamFlow::owes_write_if_free`), or by a close that lingers over a
/// stream that failed (`StreamFlow::close_turn`).
#[test]
fn a_link_whose_writes_fail_while_it_reads_goes_down_at_once_and_is_dialled_again() {
    each_seed(|seed| {
        let (sim, (listener, heard), (client, _), at) = linked(seed);
        let since = now_ms(&sim);
        sim.fail_writes_of(at);
        let _ = put(&client, b"lost");
        sim.turns_with_time(100, "the client to dial its link again", || {
            sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2 && both_up(&listener, &client)
        });
        let took_ms = now_ms(&sim) - since;
        assert!(
            took_ms < client_config().lease_ms,
            "seed {seed:#x}: the link was dialled again {took_ms} ms after its write failed, \
             a lease or more"
        );
        sim.turns_to_rest();
        assert_eq!(put(&client, b"after"), Ok(()));
        sim.turns_until("the listener to hear the put after the loss", || {
            heard_of(&heard).iter().any(|payload| payload == b"after")
        });
        assert_eq!(
            heard_of(&heard),
            vec![b"after".to_vec()],
            "seed {seed:#x}: the put whose write failed is not heard"
        );
    });
}

/// A put the program's batch window holds when the client's link drops is lost with it: the link
/// dialled again does not carry it, and the put after the window stops is the only one the
/// listener hears. The CONTROL is the window holding the put unwritten while the link stands.
#[test]
fn a_put_a_window_holds_when_its_link_drops_is_lost_with_the_link() {
    use wz_capi_port::BatchStep;
    each_seed(|seed| {
        let (sim, (listener, heard), (client, _), at) = linked(seed);
        assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
        assert_eq!(put(&client, b"held"), Ok(()));
        sim.turns_to_rest();
        assert!(
            heard_of(&heard).is_empty(),
            "CONTROL: seed {seed:#x}: the window holds the put unwritten"
        );
        #[cfg(feature = "session-counts")]
        let lost = wz_capi_port::SessionApi::session_counts(&*client)
            .expect("an open session reads its counts")
            .messages_lost;
        sim.end_stream_at(at);
        sim.turns_until("the client to dial its link again", || {
            sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2 && both_up(&listener, &client)
        });
        let _ = client.batch_all(BatchStep::Stop);
        sim.turns_to_rest();
        #[cfg(feature = "session-counts")]
        assert_eq!(
            wz_capi_port::SessionApi::session_counts(&*client)
                .expect("an open session reads its counts")
                .messages_lost
                - lost,
            1,
            "seed {seed:#x}: the held put counted lost"
        );
        assert_eq!(put(&client, b"after"), Ok(()));
        sim.turns_until("the listener to hear the put after the window", || {
            !heard_of(&heard).is_empty()
        });
        sim.turns_to_rest();
        assert_eq!(
            heard_of(&heard),
            vec![b"after".to_vec()],
            "seed {seed:#x}: the held put is not carried by the link dialled again"
        );
    });
}

/// Every message the client's link took and its stream did not is counted lost once as the link
/// ends, whatever its put was answered and wherever the link held it: in the batch a window holds
/// open, or in a frame handed over that the stream had no room for, which the session counts among
/// its frames too. The peer hears none of them. The puts stop at the first refused, whose wait is
/// within the lease, so the link ends by its stream's end and not by its silence. The CONTROL is a
/// put answered as sent that is not counted while the link stands. Turned red by a link that ends
/// with frames it has not written and counts none of them (`LinkTx::count_unwritten`).
#[cfg(feature = "link-facts")]
#[test]
fn what_a_full_link_held_as_it_ended_is_counted_lost() {
    use wz_capi_port::BatchStep;
    /// More puts than the link holds frames of.
    const PUTS: u64 = 8;
    // The messages the client's face lost over every life of its link.
    let lost = |side: &IpEngine| {
        let (_, _, facts) = side.face_link_facts_at(0).expect("the client's link is up");
        let of_link = facts.messages_lost_every_life.expect("the face counts");
        #[cfg(feature = "session-counts")]
        assert_eq!(
            wz_capi_port::SessionApi::session_counts(side)
                .expect("an open session reads its counts")
                .messages_lost,
            of_link,
            "one count, asked at two places"
        );
        of_link
    };
    // The frames of every link of the session, whose own count goes with it.
    #[cfg(feature = "session-counts")]
    let frames = |side: &IpEngine| {
        wz_capi_port::SessionApi::session_counts(side)
            .expect("an open session reads its counts")
            .frames_lost
    };
    for window in [false, true] {
        for bytes in [8, 300] {
            each_seed(|seed| {
                let case = format!("seed {seed:#x}: window {window}, {bytes} bytes");
                let (sim, (listener, heard), (client, _), at) = linked(seed);
                let before = lost(&client);
                if window {
                    assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
                }
                sim.withhold_room(LISTENER_AT);
                let sent = (0..PUTS)
                    .take_while(|_| put(&client, &vec![0x5a; bytes]).is_ok())
                    .count() as u64;
                let refused = u64::from(sent < PUTS);
                let standing = lost(&client);
                #[cfg(feature = "session-counts")]
                let frames_standing = frames(&client);
                assert!(sent > 0, "CONTROL: {case}: none taken");
                assert_eq!(standing - before, refused, "CONTROL: {case}: {sent} sent");
                sim.end_stream_at(at);
                sim.turns_until("the client to dial its link again", || {
                    sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2
                });
                sim.give_room(LISTENER_AT);
                sim.turns_until("the link to come up again", || both_up(&listener, &client));
                if window {
                    let _ = client.batch_all(BatchStep::Stop);
                }
                sim.turns_to_rest();
                assert!(heard_of(&heard).is_empty(), "CONTROL: {case}");
                let ended = lost(&client);
                assert_eq!(ended - before, sent + refused, "{case}: {sent} sent");
                #[cfg(feature = "session-counts")]
                assert!(
                    window || frames(&client) > frames_standing,
                    "{case}: the frame held is counted"
                );
            });
        }
    }
}

/// A frame is counted lost once as its link ends, and only one that carried a message: each of the
/// ways a stream fails under one put of one frame counts that frame and its message, the put taken or
/// refused, and one that fails with nothing put counts neither, though the session writes its Close
/// to it. Turned red by a frame counted as its send is refused and again as the link lets go of it,
/// or by a frame of the session's own (a Close, a KeepAlive) counted among them
/// (`TransportTx::told`).
#[cfg(feature = "session-counts")]
#[test]
fn a_frame_lost_with_its_link_is_counted_once() {
    #[derive(Clone, Copy, Debug)]
    enum Fails {
        /// The stream takes nothing of the put, and ends.
        Full,
        /// The stream ended before the put, which the session has not read yet.
        Ended,
        /// The stream fails the write of the put.
        Writes,
    }
    let mut wrong = Vec::new();
    for fails in [Fails::Full, Fails::Ended, Fails::Writes] {
        for puts in [1, 0] {
            let (sim, (listener, _), (client, _), at) =
                linked(wz_host_test_support::seeds::SEEDS[0]);
            let counted = || {
                let counts = wz_capi_port::SessionApi::session_counts(&*client)
                    .expect("an open session reads its counts");
                (counts.frames_lost, counts.messages_lost)
            };
            let before = counted();
            match fails {
                Fails::Full => sim.withhold_room(LISTENER_AT),
                Fails::Ended => sim.end_stream_at(at),
                Fails::Writes => sim.fail_writes_of(at),
            }
            let took = (0..puts).filter(|_| put(&client, b"lost").is_ok()).count();
            if !matches!(fails, Fails::Ended) {
                sim.end_stream_at(at);
            }
            sim.turns_until("the client to dial its link again", || {
                sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2
            });
            sim.give_room(LISTENER_AT);
            sim.turns_until("the link to come up again", || both_up(&listener, &client));
            sim.turns_to_rest();
            let after = counted();
            let lost = (after.0 - before.0, after.1 - before.1);
            if lost != (puts, puts) {
                wrong.push((fails, puts, took, lost));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "how, puts, taken, (frames, messages): {wrong:?}"
    );
}

/// Every reply the client made to a query whose peer reads nothing is counted lost once, over the
/// lives of its face, by the time the link that ended comes up again: those it was told went, which
/// the session or the link held, and those it was refused, whose program can make them no more. So
/// it is whether the query ended behind them or the program keeps it past the link, and what it lets
/// go of then counts nothing again. The CONTROL is a reply of each kind, and that no refused one is
/// counted while the link stands and may still take it. Turned red by a refused reply that waits for
/// its query's Final to leave (`FinalHolds::refused_lost_with`), by one no Final's walk counts, or by
/// one counted at both.
#[cfg(all(wz_owes_answers, feature = "query", feature = "link-facts"))]
#[test]
fn the_replies_refused_on_a_link_that_ends_are_counted_lost_once() {
    use super::queryable::{declare, reply_own};
    /// More replies than the session and the link hold.
    const REPLIES: u8 = 64;
    const ASKED: &str = "demo/ask/x";
    let lost = |side: &IpEngine| {
        messages_lost(side)
            .and_then(|(_, every_life)| every_life)
            .expect("the client's link is up")
    };
    for keeps in [false, true] {
        each_seed(|seed| {
            let case = format!("seed {seed:#x}, kept {keeps}");
            let (sim, (listener, _), (client, _), at) = linked(seed);
            let told = Arc::new(Mutex::new((Vec::new(), None)));
            let into = told.clone();
            declare(client.holder(), ASKED, move |engine, query, row| {
                let kept = keeps
                    .then(|| engine.keep_query(row).expect("room to keep the query"))
                    .flatten();
                let made: Vec<_> = (0..REPLIES)
                    .map(|number| reply_own(engine, query, row, &[number; 100]).is_ok())
                    .collect();
                *into.lock().unwrap() = (made, kept);
            });
            sim.turns_to_rest();
            let before = lost(&client);
            sim.withhold_room(LISTENER_AT);
            let mut ask = wz_session_core::query_options::QueryOptions::get();
            ask.timeout_ms = 60_000;
            let wire = WireKey::literal();
            let order =
                wz_capi_port::GetOrder::plain(ASKED, &wire, wz_capi_port::GetOf::Query(ask.ask()));
            let reply = wz_capi_port::ReplyCallback::shared(|_| ());
            listener
                .issue_get(&order, None, reply)
                .expect("a get the link carries");
            sim.turns_until("the callback to return", || {
                !told.lock().unwrap().0.is_empty()
            });
            let (made, kept) = core::mem::take(&mut *told.lock().unwrap());
            let went = made.iter().filter(|went| **went).count();
            assert!(went > 0 && went < made.len(), "CONTROL: {case}: {went}");
            assert!(
                lost(&client) - before < u64::from(REPLIES),
                "CONTROL: {case}: some may be made again"
            );
            sim.end_stream_at(at);
            sim.turns_until("the client to dial its link again", || {
                sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2
            });
            sim.give_room(LISTENER_AT);
            sim.turns_until("the link to come up again", || both_up(&listener, &client));
            sim.turns_to_rest();
            let ended = lost(&client) - before;
            if let Some(row) = kept {
                client.release_query(row);
                sim.turns_to_rest();
            }
            let let_go = lost(&client) - before;
            // The Final of an answer whose link stood as it ended is one message more.
            let all = u64::from(REPLIES) + u64::from(!keeps);
            assert_eq!(ended, all, "{case}: {went} went");
            assert_eq!(let_go, all, "{case}: nothing twice");
        });
    }
}

/// The replies a program was refused on several queries it had kept, outside every callback, are each
/// counted lost once as the link ends, whether it let go of the queries before, whose Finals then wait
/// behind one another for the link's room, or after. The CONTROL is a refused reply of each query.
/// Turned red by the count of the one query whose Final came to its turn
/// (`FinalHolds::refused_lost_with`).
#[cfg(all(wz_owes_answers, feature = "query", feature = "link-facts"))]
#[test]
fn the_replies_refused_of_several_kept_queries_are_counted_lost_once() {
    use super::queryable::{declare, reply_kept};
    const REPLIES: u8 = 64;
    const ASKS: usize = 3;
    const ASKED: &str = "demo/ask/x";
    let lost = |side: &IpEngine| {
        messages_lost(side)
            .and_then(|(_, every_life)| every_life)
            .expect("the client's link is up")
    };
    for lets_go_first in [false, true] {
        each_seed(|seed| {
            let case = format!("seed {seed:#x}, let go first {lets_go_first}");
            let (sim, (listener, _), (client, _), at) = linked(seed);
            let rows = Arc::new(Mutex::new(Vec::new()));
            let into = rows.clone();
            declare(client.holder(), ASKED, move |engine, _query, row| {
                let kept = engine.keep_query(row).expect("room to keep the query");
                into.lock().unwrap().extend(kept);
            });
            sim.turns_to_rest();
            for _ in 0..ASKS {
                let mut ask = wz_session_core::query_options::QueryOptions::get();
                ask.timeout_ms = 60_000;
                let wire = WireKey::literal();
                let of = wz_capi_port::GetOf::Query(ask.ask());
                let order = wz_capi_port::GetOrder::plain(ASKED, &wire, of);
                listener
                    .issue_get(&order, None, wz_capi_port::ReplyCallback::shared(|_| ()))
                    .expect("a get the link carries");
            }
            sim.turns_until("each query to be kept", || {
                rows.lock().unwrap().len() == ASKS
            });
            let rows = core::mem::take(&mut *rows.lock().unwrap());
            sim.turns_to_rest();
            let before = lost(&client);
            sim.withhold_room(LISTENER_AT);
            for row in &rows {
                let went = (0..REPLIES)
                    .filter(|number| reply_kept(&client, *row, ASKED, &[*number; 100]).is_ok())
                    .count();
                assert!(went < usize::from(REPLIES), "CONTROL: {case}: {went}");
            }
            if lets_go_first {
                rows.iter().for_each(|row| client.release_query(*row));
            }
            sim.end_stream_at(at);
            sim.turns_until("the client to dial its link again", || {
                sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2
            });
            sim.give_room(LISTENER_AT);
            sim.turns_until("the link to come up again", || both_up(&listener, &client));
            sim.turns_to_rest();
            let ended = lost(&client) - before;
            if !lets_go_first {
                rows.iter().for_each(|row| client.release_query(*row));
                sim.turns_to_rest();
            }
            let let_go = lost(&client) - before;
            // The Final of each let go of while the link stood is one message more.
            let each = u64::from(REPLIES) + u64::from(lets_go_first);
            let all = each * ASKS as u64;
            assert_eq!((ended, let_go), (all, all), "{case}");
        });
    }
}

/// A declaration the client's link took and its stream did not is counted lost once as the link ends,
/// and its peer hears it all the same: the link dialled again tells it anew. The CONTROL is that none
/// is counted while the link stands. Turned red by a link that ends with frames it has not written and
/// counts none of them (`LinkTx::count_unwritten`).
#[cfg(feature = "link-facts")]
#[test]
fn a_declaration_a_full_link_held_is_counted_lost_and_told_again() {
    const LATE: &str = "demo/late";
    let lost = |side: &IpEngine| {
        messages_lost(side)
            .and_then(|(_, every_life)| every_life)
            .expect("the client's link is up")
    };
    each_seed(|seed| {
        let (sim, (listener, _), (client, _), at) = linked(seed);
        let before = lost(&client);
        sim.withhold_room(LISTENER_AT);
        let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let into = heard.clone();
        client
            .declare_entity_on_wire(
                LATE,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.payload.to_vec());
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        assert_eq!(lost(&client), before, "CONTROL: seed {seed:#x}");
        sim.end_stream_at(at);
        sim.turns_until("the client to dial its link again", || {
            sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2
        });
        sim.give_room(LISTENER_AT);
        sim.turns_until("the link to come up again", || both_up(&listener, &client));
        sim.turns_to_rest();
        assert_eq!(lost(&client) - before, 1, "seed {seed:#x}");
        listener
            .publish_on_wire_all(
                LATE,
                &WireKey::literal(),
                b"late",
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        sim.turns_until("the client to hear the put", || {
            !heard_of(&heard).is_empty()
        });
        assert_eq!(heard_of(&heard), [b"late"], "seed {seed:#x}");
    });
}

/// What `side` says of its one link: the messages it lost in its current life, and over every
/// life of its face.
#[cfg(feature = "link-facts")]
fn messages_lost(side: &IpEngine) -> Option<(Option<u64>, Option<u64>)> {
    side.face_link_facts_at(0).map(|(_, _, facts)| {
        (
            facts.messages_lost_this_life,
            facts.messages_lost_every_life,
        )
    })
}

/// The client's face counts the messages it lost over every life of its link, where each life's
/// own count starts again at zero: the put a batch window held when the first link dropped is
/// counted once and stays counted after the link is lost and dialled again twice, while the third
/// life counts none of its own. The listener's face is one accepted link, whose one life is its
/// whole count. The CONTROL is the first life before the drop, which lost nothing. Turned red by a
/// face's count read from its link's life alone (`EngineState::face_link_facts_at`), or a face
/// that is not handed what each link it lets go of lost (`LinkSupervisor::link_in`,
/// `PeerLink::life_lost`).
#[cfg(feature = "link-facts")]
#[test]
fn a_dialled_face_counts_what_it_lost_over_every_life_of_its_link() {
    use wz_capi_port::BatchStep;
    each_seed(|seed| {
        let (sim, (listener, _), (client, _), at) = linked(seed);
        assert_eq!(
            messages_lost(&client),
            Some((Some(0), Some(0))),
            "CONTROL: seed {seed:#x}: the first life lost nothing"
        );
        assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
        assert_eq!(put(&client, b"held"), Ok(()));
        sim.turns_to_rest();
        sim.end_stream_at(at);
        sim.turns_until("the client to dial its link again", || {
            sim.dialled(DIALLER_HOST, LISTENER_AT).made == 2 && both_up(&listener, &client)
        });
        let _ = client.batch_all(BatchStep::Stop);
        sim.turns_to_rest();
        assert_eq!(
            messages_lost(&client).and_then(|(_, every)| every),
            Some(1),
            "seed {seed:#x}: the held put counted once over the face's lives"
        );

        let again = sim
            .dialled_from(DIALLER_HOST, LISTENER_AT)
            .expect("the client dialled the listener again");
        sim.end_stream_at(again);
        sim.turns_until("the client to dial its link a third time", || {
            sim.dialled(DIALLER_HOST, LISTENER_AT).made == 3 && both_up(&listener, &client)
        });
        sim.turns_to_rest();
        assert_eq!(
            messages_lost(&client),
            Some((Some(0), Some(1))),
            "seed {seed:#x}: the third life lost none of its own, and the face's count goes on"
        );
        assert_eq!(
            messages_lost(&listener),
            Some((Some(0), Some(0))),
            "seed {seed:#x}: the accepted face's one life is its whole count"
        );
    });
}

/// What the session's links lost since the open is told whole while a link stands, as the program is
/// told that a link ended, and after: a listener, which dials nothing again, still reads what its ended
/// link lost, a client counts each life of the link it dials again once, and neither count ever falls.
/// The CONTROL is the count of the life a link is in, which starts again. Turned red by an ended link
/// that takes its count with it (`LinkSupervisor::link_in`), by one counted beside its next life, and by
/// one kept after its end is told.
#[cfg(all(feature = "session-counts", feature = "connectivity"))]
#[test]
fn what_ended_links_lost_stays_in_the_count_since_the_open() {
    use wz_capi_port::{BatchStep, EngineHolder, SessionApi, SessionDrive};
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
    type Holder = crate::EngineHold<IpEngine>;
    let counts = |side: &IpEngine| {
        let since_open =
            SessionApi::session_counts(side).expect("an open session reads its counts");
        (
            SessionApi::session_link_counts(side).messages_lost_this_life,
            since_open.messages_lost,
        )
    };
    each_seed(|seed| {
        let (sim, (listener, _), (client, _), _) = linked(seed);
        // What each side's count was as it was told of each link's end.
        let told = [&listener, &client].map(|side| {
            let told: Arc<Mutex<Vec<u64>>> = Arc::default();
            let into = Arc::clone(&told);
            let session = <Holder as EngineHolder>::downgrade(side.holder());
            SessionApi::watch_faces(
                &**side,
                FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
                    if kind.is_arrival() {
                        return;
                    }
                    let engine = <Holder as EngineHolder>::upgrade(&session)
                        .expect("the session stands while it tells");
                    let counts =
                        SessionApi::session_counts(&*engine).expect("a session that tells is open");
                    into.lock().unwrap().push(counts.messages_lost);
                })),
            )
            .expect("an open session watches its faces");
            told
        });
        assert_eq!([counts(&listener), counts(&client)], [(0, 0); 2]);
        for life in 1..=2 {
            for side in [&listener, &client] {
                assert_eq!(side.batch_all(BatchStep::Start), 1, "the link's window");
                assert_eq!(put(side, b"held"), Ok(()));
            }
            sim.turns_to_rest();
            let at = sim
                .dialled_from(DIALLER_HOST, LISTENER_AT)
                .expect("the client dialled the listener");
            sim.end_stream_at(at);
            sim.turns_with_time(10, "the client to dial its link again", || {
                sim.dialled(DIALLER_HOST, LISTENER_AT).made == life as usize + 1
                    && both_up(&listener, &client)
            });
            sim.turns_to_rest();
            assert_eq!(
                [counts(&listener), counts(&client)],
                [(0, life); 2],
                "seed {seed:#x}, life {life}"
            );
            for side in [&listener, &client] {
                let _ = side.batch_all(BatchStep::Stop);
            }
            sim.turns_to_rest();
        }
        for told in told {
            assert_eq!(*told.lock().unwrap(), [1, 2], "seed {seed:#x}");
        }
        SessionDrive::close(&*client);
        sim.turns_until("the listener to lose the link", || listener.faces_up() == 0);
        assert_eq!(counts(&listener), (0, 2), "seed {seed:#x}: no link left");
    });
}

/// A put too long for a batch, made while the program's batch window holds a put before it, is
/// heard after that put and before the put made after it: the receiver hands them in the order
/// they were sent. The CONTROL is the window holding the first put unwritten.
#[test]
fn a_chain_of_fragments_behind_a_held_batch_is_heard_in_the_order_it_was_sent() {
    use wz_capi_port::BatchStep;
    each_seed(|seed| {
        let (sim, (listener, heard), (client, _), _) = linked(seed);
        let long = vec![0x5a; 2 * usize::from(client_config().batch_size) + 100];
        assert_eq!(client.batch_all(BatchStep::Start), 1, "the link's window");
        assert_eq!(put(&client, b"first"), Ok(()));
        sim.turns_to_rest();
        assert!(
            heard_of(&heard).is_empty(),
            "CONTROL: seed {seed:#x}: the window holds the first put unwritten"
        );
        assert_eq!(put(&client, &long), Ok(()));
        assert_eq!(put(&client, b"third"), Ok(()));
        assert_eq!(client.batch_all(BatchStep::Stop), 1);
        sim.turns_until("the listener to hear the three puts", || {
            heard_of(&heard).len() == 3
        });
        assert!(both_up(&listener, &client), "seed {seed:#x}");
        assert_eq!(
            heard_of(&heard),
            vec![b"first".to_vec(), long.clone(), b"third".to_vec()],
            "seed {seed:#x}"
        );
    });
}
