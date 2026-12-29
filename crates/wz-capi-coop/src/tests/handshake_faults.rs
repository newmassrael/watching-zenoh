// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An open over datagrams on a network that loses a message of its handshake, or its repeat as well,
//! or carries one twice: it is made whichever of the four that is, and neither end is left with a
//! link more than it needs. An end that reads again what it answered says the same answer again and
//! begins nothing; an end whose answer is lost dials anew. The sessions run in the simulated world
//! (`tests::sim`), read on the test's own thread.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionApi, SessionDrive};
use wz_runtime_coop::ClockSource;
use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
use wz_session_core::link_step::Message;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Carried, SetClock, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::{CoopConfig, CoopLinks, EngineHold, Session};

/// The four messages of a handshake, in their order.
const HANDSHAKE: [Message; 4] = [
    Message::InitSyn,
    Message::InitAck,
    Message::OpenSyn,
    Message::OpenAck,
];

/// The host of the end that dials `udp/`.
const DIALLER: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// The one address a relay gives what it carries.
const RELAY: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9)), 7);

/// What the network does to the handshakes it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    /// It loses the first so many of this message.
    Lost(Message, usize),
    /// It carries the first of this message twice.
    Twice(Message),
}

/// Every fault of the network: none, and each message lost once, lost twice and carried twice.
fn faults() -> impl Iterator<Item = Fault> {
    let each = HANDSHAKE.into_iter().flat_map(|message| {
        [
            Fault::Lost(message, 1),
            Fault::Lost(message, 2),
            Fault::Twice(message),
        ]
    });
    [Fault::None].into_iter().chain(each)
}

/// Have the network of `sim` do `fault` to the messages `read` names of the datagrams it carries.
fn set(
    sim: &Sim,
    fault: Fault,
    mut read: impl FnMut(SocketAddr, &[u8]) -> Message + Send + 'static,
) {
    let mut done = 0;
    sim.carry_by(move |from, bytes| {
        let message = read(from, bytes);
        let (of, times, carried) = match fault {
            Fault::None => return Carried::Once,
            Fault::Lost(of, times) => (of, times, Carried::Lost),
            Fault::Twice(of) => (of, 1, Carried::Twice),
        };
        if message != of || done == times {
            return Carried::Once;
        }
        done += 1;
        carried
    });
}

/// Open the session `dial` makes to `listener` through `fault`, and assert what it comes to: one
/// link at each end, the listener never told of more than two at once nor of one after the open came
/// to rest, however long both stand; and the time the open took.
fn opens<L: CoopLinks + 'static, D: CoopLinks + 'static>(
    sim: &Sim,
    listener: &EngineHold<Session<L, SetClock>>,
    fault: Fault,
    cell: &str,
    dial: impl FnOnce() -> EngineHold<Session<D, SetClock>>,
) {
    /// How many links the listener was told it has, the most of them at once, and how often it was
    /// told of one.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Told {
        up: usize,
        most: usize,
        times: usize,
    }
    let told: Arc<Mutex<Told>> = Arc::default();
    let into = Arc::clone(&told);
    SessionApi::watch_faces(
        &**listener,
        FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
            if !kind.of_face() {
                return;
            }
            let mut told = into.lock().unwrap();
            told.times += 1;
            if kind.is_arrival() {
                told.up += 1;
                told.most = told.most.max(told.up);
            } else {
                told.up -= 1;
            }
        })),
    )
    .expect("an open session watches its faces");
    // As its read task steps it: again at once while its step leaves it due now, which a step that
    // took a new link does, before the world is read for a rest.
    let read = listener.clone();
    let _turned = sim.beside_stepping(
        listener,
        Rc::new(move || {
            for _ in 0..8 {
                match read.step_reported(0) {
                    Ok(report) if report.next_due_ms == 0 => {}
                    _ => return,
                }
            }
        }),
    );
    sim.spend_idle_waits();
    sim.waits_block();
    let from_us = sim.clock().now_us();
    let engine = dial();
    let spent_ms = (sim.clock().now_us() - from_us) / 1_000;
    // Each dial is given up a second after it, and the next is made a pause after that.
    let most_ms = match fault {
        Fault::Lost(_, 1) => 1_200,
        Fault::Lost(..) => 3_200,
        Fault::None | Fault::Twice(_) => 0,
    };
    assert!(spent_ms <= most_ms, "{cell}: {spent_ms} ms");
    let _steps = sim.beside(&engine);
    sim.turns_to_rest();
    let rested = *told.lock().unwrap();
    assert!(rested.up == 1 && rested.most <= 2, "{cell}: {rested:?}");
    for _ in 0..50 {
        sim.advance_ms(100);
        sim.turns_to_rest();
    }
    assert_eq!(*told.lock().unwrap(), rested, "{cell}");
    assert_eq!(listener.faces_up(), 1, "{cell}");
    assert_eq!(engine.faces_up(), 1, "{cell}");
    SessionDrive::close(&*engine);
    SessionDrive::close(&**listener);
}

/// Over `udp/`, where the peer runs one handshake of a taken link at a time and where it runs as
/// many as the build admits, each new dial from a port of its own or all from the one address of a
/// relay between them.
#[test]
fn an_open_over_udp_is_made_whatever_its_network_does_to_one_message() {
    let at = SocketAddr::new(SESSION_HOST, 7447);
    for pending in [1, client_config().accept_pending] {
        for relayed in [false, true] {
            for fault in faults() {
                each_seed(|seed| {
                    let cell =
                        format!("seed {seed:#x}, {pending} at once, relayed {relayed}, {fault:?}");
                    let sim = Sim::new(seed);
                    let listener = sim.open_ip(
                        client_config()
                            .with(|config| CoopConfig {
                                whatami: WhatAmI::Peer,
                                accept_pending: pending,
                                ..config
                            })
                            .listen(vec![format!("udp/{at}")]),
                    );
                    set(&sim, fault, |_, bytes| {
                        Message::of_header(bytes.first().copied())
                    });
                    if relayed {
                        sim.relay(DIALLER, RELAY);
                    }
                    opens(&sim, &listener, fault, &cell, || {
                        let config = client_config().with(|config| CoopConfig {
                            zid: config_zid(0xc5),
                            ..config
                        });
                        sim.open_ip_on(DIALLER, config.dial(vec![format!("udp/{at}")]))
                    });
                });
            }
        }
    }
}

/// The same over `dtls/`, whose records hide the messages: the first sealed record each end sends
/// since the dialler's hello is its Init, the second its Open.
#[cfg(feature = "link-dtls")]
#[test]
fn an_open_over_dtls_is_made_whatever_its_network_does_to_one_message() {
    use super::psk_sessions::{dialling_its_own, listening, LISTENER};
    /// The content types of a record, and where a handshake record names its message.
    const HANDSHAKE_RECORD: u8 = 22;
    const DATA_RECORD: u8 = 23;
    const MESSAGE_AT: usize = 13;
    const CLIENT_HELLO: u8 = 1;
    for relayed in [false, true] {
        for fault in faults() {
            each_seed(|seed| {
                let cell = format!("seed {seed:#x}, relayed {relayed}, {fault:?}");
                let sim = Sim::new(seed);
                let (listener, endpoint) = listening(&sim, "dtls");
                let mut said = [0; 2];
                set(&sim, fault, move |from, bytes| {
                    let listens = from.ip() == LISTENER;
                    match (bytes[0], bytes.get(MESSAGE_AT)) {
                        (HANDSHAKE_RECORD, Some(&CLIENT_HELLO)) if !listens => said = [0; 2],
                        (DATA_RECORD, _) => {
                            let nth = &mut said[usize::from(listens)];
                            *nth += 1;
                            return match (listens, *nth) {
                                (false, 1) => Message::InitSyn,
                                (true, 1) => Message::InitAck,
                                (false, 2) => Message::OpenSyn,
                                (true, 2) => Message::OpenAck,
                                _ => Message::Other,
                            };
                        }
                        _ => {}
                    }
                    Message::Other
                });
                if relayed {
                    sim.relay(SESSION_HOST, RELAY);
                }
                opens(&sim, &listener, fault, &cell, || {
                    dialling_its_own(&sim, &endpoint)
                        .unwrap_or_else(|refused| panic!("{cell}: {refused:?}"))
                });
            });
        }
    }
}
