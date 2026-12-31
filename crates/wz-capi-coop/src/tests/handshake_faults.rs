// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An open over datagrams on a network that loses a message of its handshake, or its repeat as well,
//! or carries one twice: it is made whichever of the four that is, and neither end is left with a
//! link more than it needs. An end that reads again what it answered says the same answer again and
//! begins nothing; an end whose answer is lost dials anew. So it is under every value the build admits
//! of the policies that say what an acceptor keeps and what it makes of a message out of its step. The
//! sessions run in the simulated world (`tests::sim`), read on the test's own thread.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionApi, SessionDrive};
use wz_runtime_coop::ClockSource;
use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
use wz_session_core::link_step::Message;
use wz_session_core::policy::{HandshakeCookie, HandshakeStrayMessage, LossClose, SessionPolicy};
use wz_session_core::WhatAmI;

use super::sim::{each_seed, Carried, IpEngine, SetClock, Sim, SESSION_HOST};
use super::{client_config, config_zid};
use crate::{CoopConfig, CoopLinks, EngineHold, OpenError, Session};

// The tag two ends know the messages of their link by; the world brings a datagram again where the
// build has a query.
#[cfg(all(
    feature = "datagram-close-tag",
    feature = "query",
    feature = "queryable"
))]
mod link_tag;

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

impl Fault {
    /// The most an open takes through it: each dial is given up a second after it, and the next is
    /// made a pause after that.
    const fn most_ms(self) -> u64 {
        match self {
            Fault::Lost(_, 1) => 1_200,
            Fault::Lost(..) => 3_200,
            Fault::None | Fault::Twice(_) => 0,
        }
    }
}

/// Each pair of what an acceptor makes of a message out of its step and of what it keeps of an accept
/// under way that the build admits, a session telling its peer of each link it lets go of where the
/// build admits that.
fn policies() -> Vec<SessionPolicy> {
    let strays = [
        HandshakeStrayMessage::Fail,
        HandshakeStrayMessage::Ignore,
        HandshakeStrayMessage::IgnoreAndReplay,
    ];
    let cookies = [HandshakeCookie::Stateless, HandshakeCookie::Fixed];
    strays
        .into_iter()
        .flat_map(|stray| cookies.map(|cookie| (stray, cookie)))
        .filter_map(|(stray, cookie)| {
            let mut policy = SessionPolicy::defaults();
            policy.select_handshake_stray_message(stray).ok()?;
            policy.select_handshake_cookie(cookie).ok()?;
            let _ = policy.select_loss_close(LossClose::EverySession);
            Some(policy)
        })
        .collect()
}

/// `policy` as a cell names it.
fn named(policy: &SessionPolicy) -> String {
    format!(
        "{:?} {:?}",
        policy.handshake_stray_message(),
        policy.handshake_cookie()
    )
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

/// Open the session `dial` makes to `listener`, which comes to one link at each end, the listener never
/// told of more than two at once nor of one after the open came to rest, however long both stand, in
/// no more than `most_ms`. What it came to instead, if not.
fn opens<L: CoopLinks + 'static, D: CoopLinks + 'static>(
    sim: &Sim,
    listener: &EngineHold<Session<L, SetClock>>,
    most_ms: u64,
    dial: impl FnOnce() -> Result<EngineHold<Session<D, SetClock>>, OpenError>,
) -> Result<(), String> {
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
    let engine = dial().map_err(|refused| format!("{refused:?}"))?;
    let spent_ms = (sim.clock().now_us() - from_us) / 1_000;
    if spent_ms > most_ms {
        return Err(format!("{spent_ms} ms"));
    }
    let _steps = sim.beside(&engine);
    sim.turns_to_rest();
    let rested = *told.lock().unwrap();
    if rested.up != 1 || rested.most > 2 {
        return Err(format!("{rested:?}"));
    }
    for _ in 0..50 {
        sim.advance_ms(100);
        sim.turns_to_rest();
    }
    let stood = *told.lock().unwrap();
    let up = (listener.faces_up(), engine.faces_up());
    if stood != rested || up != (1, 1) {
        return Err(format!("{rested:?}, then {stood:?}, {up:?} up"));
    }
    SessionDrive::close(&*engine);
    SessionDrive::close(&**listener);
    Ok(())
}

/// The `udp/` address the listener is dialled at.
const PORT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The session that listens on [`PORT`] under `policy`, `pending` handshakes of taken links
/// at once and `faces` links.
fn udp_listening(
    sim: &Sim,
    pending: usize,
    faces: usize,
    policy: SessionPolicy,
) -> EngineHold<IpEngine> {
    sim.open_ip_under(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                accept_pending: pending,
                max_faces: faces,
                ..config
            })
            .listen(vec![format!("udp/{PORT}")]),
        policy,
    )
}

/// The client on [`DIALLER`] that dials [`PORT`] under `policy`, its open given `within_ms`.
fn udp_dialling(
    sim: &Sim,
    policy: SessionPolicy,
    within_ms: u64,
) -> Result<EngineHold<IpEngine>, OpenError> {
    udp_dialling_as(sim, 0xc5, policy, within_ms)
}

/// [`udp_dialling`] of the node `zid`.
fn udp_dialling_as(
    sim: &Sim,
    zid: u8,
    policy: SessionPolicy,
    within_ms: u64,
) -> Result<EngineHold<IpEngine>, OpenError> {
    let config = client_config()
        .with(|config| CoopConfig {
            open_timeout_ms: within_ms,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(zid),
            ..asks
        })
        .dial(vec![format!("udp/{PORT}")]);
    sim.open_ip_keyed(DIALLER, config, policy, crate::OpenKeyIds::none())
}

/// The message a `udp/` datagram carries.
fn udp_message(_: SocketAddr, bytes: &[u8]) -> Message {
    Message::of_header(bytes.first().copied())
}

/// The message a `dtls/` record carries, which is sealed: the first sealed record each end sends since
/// the dialler's hello is its Init, the second its Open.
#[cfg(feature = "link-dtls")]
fn dtls_message() -> impl FnMut(SocketAddr, &[u8]) -> Message + Send + 'static {
    /// The content types of a record, and where a handshake record names its message.
    const HANDSHAKE_RECORD: u8 = 22;
    const DATA_RECORD: u8 = 23;
    const MESSAGE_AT: usize = 13;
    const CLIENT_HELLO: u8 = 1;
    let mut said = [0; 2];
    move |from, bytes| {
        let listens = from.ip() == super::psk_sessions::LISTENER;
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
    }
}

/// Whether the dialler is behind a relay: neither, then so.
fn relays() -> impl Iterator<Item = bool> {
    [false, true].into_iter()
}

/// A node of the test's own on one address, which says what it is told to and answers nothing.
struct Node {
    socket: super::sim::SimUdpSocket,
}

impl Node {
    /// The first of its zid's bytes, of each node a test runs.
    const ZID: u8 = 0xd1;
    const CLOSE: [u8; 2] = [0x23, 0x02];

    fn on(host: IpAddr) -> Self {
        Self {
            socket: super::sim::SimUdpSocket::bind(SocketAddr::new(host, 7449))
                .expect("a socket of the test's"),
        }
    }

    /// What the listener says once the node said `bytes` to it, the clock standing.
    fn says(&mut self, sim: &Sim, bytes: &[u8]) -> Vec<Vec<u8>> {
        use wz_runtime_coop::udp_link::DatagramSocket;
        self.socket.send_to(PORT, bytes).expect("it goes");
        for _ in 0..4 {
            sim.turns_to_rest();
        }
        let mut heard = Vec::new();
        let mut into = [0u8; 512];
        while let Ok(Some(got)) = self.socket.try_recv(&mut into) {
            heard.push(into[..got.len].to_vec());
        }
        heard
    }

    /// The InitSyn of the client `zid`.
    const fn init_syn(zid: u8) -> [u8; 7] {
        [0x01, 0x09, 0x32, zid, zid, zid, zid]
    }

    /// The cookie the one InitAck among `heard` carries, which is all that was heard: past its header,
    /// the version, the byte of its zid's length and its role, the zid, and, where its S flag is set,
    /// the resolutions and the batch size.
    fn cookie(heard: &[Vec<u8>]) -> Result<Vec<u8>, String> {
        let [ack] = heard else {
            return Err(format!("no one InitAck: {heard:02x?}"));
        };
        if Message::of_header(ack.first().copied()) != Message::InitAck {
            return Err(format!("no InitAck: {ack:02x?}"));
        }
        let sizes = if ack[0] & 0x40 != 0 { 3 } else { 0 };
        let at = 4 + usize::from(ack[2] >> 4) + sizes;
        Ok(ack[at + 1..][..usize::from(ack[at])].to_vec())
    }

    /// The OpenSyn that echoes `cookie`, its lease ten seconds and its first number 0.
    fn open_syn(cookie: &[u8]) -> Vec<u8> {
        let len = u8::try_from(cookie.len()).expect("a cookie below 0x80 bytes");
        [&[0x02, 0x90, 0x4e, 0x00, len], cookie].concat()
    }

    /// Open as `zid`, which the listener answers with an InitAck and then an OpenAck.
    fn opens(&mut self, sim: &Sim, zid: u8) -> Result<(), String> {
        let cookie = Self::cookie(&self.says(sim, &Self::init_syn(zid)))?;
        let heard = self.says(sim, &Self::open_syn(&cookie));
        let first = heard.first().and_then(|unit| unit.first().copied());
        if Message::of_header(first) != Message::OpenAck {
            return Err(format!("no OpenAck: {heard:02x?}"));
        }
        Ok(())
    }
}

/// A Close over `udp/` is answered by nothing, whatever of its sender's the listener holds: a handshake
/// under way, a link that stands, one that ended, nothing, or no room for a link; and the same
/// address opens at once behind it, whatever was closed.
#[test]
fn a_close_over_datagrams_is_answered_by_nothing() {
    /// What the listener holds of the node as it closes.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Held {
        Nothing,
        Handshake,
        Link,
        Ended,
        NoRoom,
    }
    let places = [
        Held::Nothing,
        Held::Handshake,
        Held::Link,
        Held::Ended,
        Held::NoRoom,
    ];
    let red = Mutex::new(Vec::new());
    for policy in policies() {
        for held in places {
            each_seed(|seed| {
                let run = || {
                    let sim = Sim::new(seed);
                    let faces = if held == Held::NoRoom { 1 } else { 4 };
                    let listener = udp_listening(&sim, 1, faces, policy);
                    let _steps = sim.beside(&listener);
                    let mut node = Node::on(DIALLER);
                    let mut other = Node::on(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)));
                    match held {
                        Held::Nothing => {}
                        Held::Handshake => {
                            let _ = Node::cookie(&node.says(&sim, &Node::init_syn(Node::ZID)))?;
                        }
                        Held::Link => node.opens(&sim, Node::ZID)?,
                        Held::Ended => {
                            node.opens(&sim, Node::ZID)?;
                            node.says(&sim, &Node::CLOSE);
                        }
                        Held::NoRoom => {
                            other.opens(&sim, Node::ZID + 1)?;
                            let told = node.says(&sim, &Node::init_syn(Node::ZID));
                            // Refused as the default of `link-refusal`, `fin`, has it.
                            if !told.is_empty() {
                                return Err(format!("CONTROL: refused by {told:02x?}"));
                            }
                        }
                    }
                    for _ in 0..2 {
                        let heard = node.says(&sim, &Node::CLOSE);
                        if !heard.is_empty() {
                            return Err(format!("answered by {heard:02x?}"));
                        }
                    }
                    if held == Held::NoRoom {
                        return Ok(());
                    }
                    if listener.faces_up() != 0 {
                        return Err("the link stands".to_owned());
                    }
                    node.opens(&sim, Node::ZID)
                };
                if let Err(why) = run() {
                    red.lock().unwrap().push(format!(
                        "seed {seed:#x}, {}, {held:?}: {why}",
                        named(&policy)
                    ));
                }
            });
        }
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// The same over `dtls/`: a listener whose peer closes the session sends it no record of data after.
#[cfg(feature = "link-dtls")]
#[test]
fn a_close_over_dtls_is_answered_by_nothing() {
    use super::psk_sessions::{dialling_under, listening_under, LISTENER};
    use std::sync::atomic::AtomicUsize;
    const DATA_RECORD: u8 = 23;
    for policy in policies() {
        each_seed(|seed| {
            let cell = format!("seed {seed:#x}, {}", named(&policy));
            let sim = Sim::new(seed);
            let (listener, endpoint) = listening_under(&sim, "dtls", policy);
            let _steps = sim.beside(&listener);
            let engine = dialling_under(&sim, SESSION_HOST, 0xc1, &endpoint, policy, OPEN_MS)
                .unwrap_or_else(|refused| panic!("{cell}: {refused:?}"));
            sim.turns_to_rest();
            assert_eq!(listener.faces_up(), 1, "CONTROL: {cell}");
            let said: Arc<[AtomicUsize; 2]> = Arc::default();
            let count = said.clone();
            sim.carry_by(move |from, bytes| {
                if bytes[0] == DATA_RECORD {
                    count[usize::from(from.ip() == LISTENER)].fetch_add(1, Ordering::SeqCst);
                }
                Carried::Once
            });
            SessionDrive::close(&*engine);
            for _ in 0..4 {
                sim.turns_to_rest();
            }
            let [closed, answered] = [0, 1].map(|at: usize| said[at].load(Ordering::SeqCst));
            assert_eq!(listener.faces_up(), 0, "{cell}");
            assert!(closed > 0, "CONTROL: {cell}");
            assert_eq!(answered, 0, "{cell}");
        });
    }
}

/// How long an open whose time no cell states is given.
const OPEN_MS: u64 = 10_000;

/// Over `udp/`, where the peer runs one handshake of a taken link at a time and where it runs as
/// many as the build admits, each new dial from a port of its own or all from the one address of a
/// relay between them.
#[test]
fn an_open_over_udp_is_made_whatever_its_network_does_to_one_message() {
    let red = Mutex::new(Vec::new());
    for policy in policies() {
        for pending in [1, client_config().accept_pending] {
            for (relayed, fault) in relays().flat_map(|relayed| faults().map(move |f| (relayed, f)))
            {
                each_seed(|seed| {
                    let cell = format!(
                        "seed {seed:#x}, {}, {pending} at once, relayed {relayed}, {fault:?}",
                        named(&policy)
                    );
                    let sim = Sim::new(seed);
                    let listener = udp_listening(&sim, pending, 4, policy);
                    set(&sim, fault, udp_message);
                    if relayed {
                        sim.relay(DIALLER, RELAY);
                    }
                    let opened = opens(&sim, &listener, fault.most_ms(), || {
                        udp_dialling(&sim, policy, OPEN_MS)
                    });
                    if let Err(why) = opened {
                        red.lock().unwrap().push(format!("{cell}: {why}"));
                    }
                });
            }
        }
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// The same over `dtls/`, whose records hide the messages.
#[cfg(feature = "link-dtls")]
#[test]
fn an_open_over_dtls_is_made_whatever_its_network_does_to_one_message() {
    use super::psk_sessions::{dialling_under, listening_under};
    let red = Mutex::new(Vec::new());
    for policy in policies() {
        for (relayed, fault) in relays().flat_map(|relayed| faults().map(move |f| (relayed, f))) {
            each_seed(|seed| {
                let cell = format!(
                    "seed {seed:#x}, {}, relayed {relayed}, {fault:?}",
                    named(&policy)
                );
                let sim = Sim::new(seed);
                let (listener, endpoint) = listening_under(&sim, "dtls", policy);
                set(&sim, fault, dtls_message());
                if relayed {
                    sim.relay(SESSION_HOST, RELAY);
                }
                let opened = opens(&sim, &listener, fault.most_ms(), || {
                    dialling_under(&sim, SESSION_HOST, 0xc1, &endpoint, policy, OPEN_MS)
                });
                if let Err(why) = opened {
                    red.lock().unwrap().push(format!("{cell}: {why}"));
                }
            });
        }
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// When a node whose first answer was lost asks again: well inside the second its peer waits for its
/// next message, as that second ends, and past it.
const ASKED_AGAIN_MS: [u64; 5] = [100, 500, 990, 1_000, 1_100];

/// Open a session to `listener` by a node whose InitSyn the network of `sim` brought and whose answer it
/// lost, with all that followed, and which asks again by the same InitSyn from the same address
/// `after_ms` later: it is answered then, the listener waiting for its next message still or not.
/// `dial` opens the node's session within the time it is given.
fn opens_asked_again<L: CoopLinks + 'static, D: CoopLinks + 'static>(
    sim: &Sim,
    listener: &EngineHold<Session<L, SetClock>>,
    after_ms: u64,
    read: impl FnMut(SocketAddr, &[u8]) -> Message + Send + 'static,
    dial: impl Fn(u64) -> Result<EngineHold<Session<D, SetClock>>, OpenError>,
) -> Result<(), String> {
    let dial = |_, within_ms| dial(within_ms);
    opens_behind_a_cut_one(sim, listener, Message::InitSyn, after_ms, read, dial)
}

/// Open a session to `listener` behind one whose `last` message the network of `sim` brought, nothing
/// after it from either end arriving for the `after_ms` that one was given. `dial` opens the first,
/// and then the second, within the time it is given.
fn opens_behind_a_cut_one<L: CoopLinks + 'static, D: CoopLinks + 'static>(
    sim: &Sim,
    listener: &EngineHold<Session<L, SetClock>>,
    last: Message,
    after_ms: u64,
    mut read: impl FnMut(SocketAddr, &[u8]) -> Message + Send + 'static,
    dial: impl Fn(Dialled, u64) -> Result<EngineHold<Session<D, SetClock>>, OpenError>,
) -> Result<(), String> {
    let mends = Arc::new(AtomicBool::new(false));
    let mended = mends.clone();
    let mut asked = false;
    sim.carry_by(move |from, bytes| {
        let message = read(from, bytes);
        if mended.load(Ordering::SeqCst) {
            Carried::Once
        } else if asked {
            Carried::Lost
        } else {
            asked = message == last;
            Carried::Once
        }
    });
    opens(sim, listener, after_ms, || {
        let cut = dial(Dialled::Cut, after_ms);
        assert!(cut.is_err(), "CONTROL: its answer was lost");
        mends.store(true, Ordering::SeqCst);
        dial(Dialled::Behind, OPEN_MS)
    })
}

/// Which session of [`opens_behind_a_cut_one`] is dialled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dialled {
    /// The one the network cuts off.
    Cut,
    /// The one after it.
    Behind,
}

/// A node that asks again over `udp/` by the InitSyn its peer answered, the answer lost, is answered
/// whenever it asks, whatever the peer keeps of the accept and makes of a message out of its step.
#[test]
fn an_init_said_again_over_udp_is_answered_whenever_it_comes() {
    let red = Mutex::new(Vec::new());
    for policy in policies() {
        for pending in [1, client_config().accept_pending] {
            for after_ms in ASKED_AGAIN_MS {
                each_seed(|seed| {
                    let cell = format!(
                        "seed {seed:#x}, {}, {pending} at once, after {after_ms} ms",
                        named(&policy)
                    );
                    let sim = Sim::new(seed);
                    let listener = udp_listening(&sim, pending, 4, policy);
                    sim.relay(DIALLER, RELAY);
                    let opened =
                        opens_asked_again(&sim, &listener, after_ms, udp_message, |within| {
                            udp_dialling(&sim, policy, within)
                        });
                    if let Err(why) = opened {
                        red.lock().unwrap().push(format!("{cell}: {why}"));
                    }
                });
            }
        }
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// The same over `dtls/`, where the node asks again behind a hello of its own.
#[cfg(feature = "link-dtls")]
#[test]
fn an_init_said_again_over_dtls_is_answered_whenever_it_comes() {
    use super::psk_sessions::{dialling_under, listening_under};
    let red = Mutex::new(Vec::new());
    for policy in policies() {
        for after_ms in ASKED_AGAIN_MS {
            each_seed(|seed| {
                let cell = format!("seed {seed:#x}, {}, after {after_ms} ms", named(&policy));
                let sim = Sim::new(seed);
                let (listener, endpoint) = listening_under(&sim, "dtls", policy);
                sim.relay(SESSION_HOST, RELAY);
                let opened =
                    opens_asked_again(&sim, &listener, after_ms, dtls_message(), |within| {
                        dialling_under(&sim, SESSION_HOST, 0xc1, &endpoint, policy, within)
                    });
                if let Err(why) = opened {
                    red.lock().unwrap().push(format!("{cell}: {why}"));
                }
            });
        }
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// The reasons of a Close that a peer answers a handshake with (`CloseReason`).
const UNSUPPORTED: u8 = 1;
const INVALID: u8 = 2;
const MAX_SESSIONS: u8 = 3;
const MAX_LINKS: u8 = 4;
const EXPIRED: u8 = 5;

/// The times, in milliseconds since, at which the dialler began a handshake.
type Tries = Arc<Mutex<Vec<u64>>>;

/// Have the network of `sim` bring none of the first `times` of the message `of` and answer each by a Close
/// of the reason `reason` in its peer's name, as a peer does to which a message of the handshake came
/// out of its step.
fn close_on(
    sim: &Sim,
    of: Message,
    times: usize,
    reason: u8,
    mut read: impl FnMut(SocketAddr, &[u8]) -> Message + Send + 'static,
) -> Tries {
    let (tries, clock) = (Tries::default(), sim.clock());
    let (begun, from_us) = (tries.clone(), clock.now_us());
    let mut done = 0;
    sim.carry_by(move |from, bytes| {
        let message = read(from, bytes);
        if message == Message::InitSyn {
            let at_ms = (clock.now_us() - from_us) / 1_000;
            begun.lock().unwrap().push(at_ms);
        }
        if message != of || done == times {
            return Carried::Once;
        }
        done += 1;
        Carried::Answered([0x03, reason])
    });
    tries
}

/// Whether the first of `tries` were made at `at_ms`, give or take what a pass takes.
fn began_at(tries: &Tries, at_ms: &[u64]) -> Result<(), String> {
    let tries = tries.lock().unwrap();
    let as_told = tries.len() >= at_ms.len()
        && (tries.iter().zip(at_ms)).all(|(got, want)| (*want..want + 50).contains(got));
    as_told
        .then_some(())
        .ok_or_else(|| format!("tried at {tries:?} ms, not at {at_ms:?}"))
}

/// Whether no two of `tries` begin within `least_ms` of each other.
fn apart(tries: &Tries, least_ms: u64) -> Result<(), String> {
    let tries = tries.lock().unwrap();
    let apart = tries.windows(2).all(|two| two[1] - two[0] >= least_ms);
    apart
        .then_some(())
        .ok_or_else(|| format!("tried at {tries:?} ms, some within {least_ms} ms"))
}

/// When the tries of an open whose peer closes each begin, one behind the other.
const TURNS_MS: [u64; 3] = [0, 1_000, 3_000];

/// How long an open that meets nothing but Closes is given: the third try's turn is its last.
const REFUSED_MS: u64 = 5_000;

/// A peer that closes a try of an open over `udp/`, at its Init or at its Open, as invalid was sent a
/// message it did not wait for then, by a network that brings one twice or late, and as expired let go of
/// a place whose time ran out: the open goes on, and dials again when that try's turn is over, until the
/// time it was given is.
#[test]
fn a_close_of_one_try_over_udp_leaves_the_open_its_time() {
    let red = Mutex::new(Vec::new());
    for policy in policies() {
        for (relayed, of) in relays()
            .flat_map(|relayed| [Message::InitSyn, Message::OpenSyn].map(|of| (relayed, of)))
        {
            for (reason, times) in [INVALID, EXPIRED]
                .into_iter()
                .flat_map(|reason| [1, 2, usize::MAX].map(|times| (reason, times)))
            {
                each_seed(|seed| {
                    let run = || {
                        let sim = Sim::new(seed);
                        let listener = udp_listening(&sim, 1, 4, policy);
                        if relayed {
                            sim.relay(DIALLER, RELAY);
                        }
                        let tries = close_on(&sim, of, times, reason, udp_message);
                        if times == usize::MAX {
                            let _steps = sim.beside(&listener);
                            sim.spend_idle_waits();
                            sim.waits_block();
                            let refused = udp_dialling(&sim, policy, REFUSED_MS).err();
                            let refused = format!("{:?}", refused.ok_or("it opened")?);
                            if !refused.contains("ClosedByPeer") {
                                return Err(format!("told {refused}"));
                            }
                            let spent_ms = sim.clock().now_us() / 1_000;
                            if spent_ms > REFUSED_MS {
                                return Err(format!("{spent_ms} ms"));
                            }
                            // The last turn is waited out too.
                            began_at(&tries, &TURNS_MS)?;
                            return apart(&tries, 1_000);
                        }
                        let turns = &TURNS_MS[..=times];
                        opens(&sim, &listener, turns[times] + 200, || {
                            udp_dialling(&sim, policy, OPEN_MS)
                        })?;
                        began_at(&tries, turns)
                    };
                    if let Err(why) = run() {
                        red.lock().unwrap().push(format!(
                            "seed {seed:#x}, {}, relayed {relayed}, reason {reason}, {of:?} times {times}: {why}",
                            named(&policy)
                        ));
                    }
                });
            }
        }
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// The same over `dtls/`, whose peer closes each try: the dialler states batches that hold no message of a
/// session, which a listener answers as invalid under `handshake-stray-message = fail`, and else passes
/// over, its place expiring a second later.
#[cfg(feature = "link-dtls")]
#[test]
fn a_close_of_one_try_over_dtls_leaves_the_open_its_time() {
    use super::psk_sessions::{dialling_in_batches_of, listening_under};
    for policy in policies() {
        each_seed(|seed| {
            let cell = format!("seed {seed:#x}, {}", named(&policy));
            let sim = Sim::new(seed);
            let (listener, endpoint) = listening_under(&sim, "dtls", policy);
            let _steps = sim.beside(&listener);
            sim.spend_idle_waits();
            sim.waits_block();
            // It answers none itself: the listener does.
            let tries = close_on(&sim, Message::Other, 0, INVALID, dtls_message());
            let from_us = sim.clock().now_us();
            let opened = dialling_in_batches_of(&sim, 4, &endpoint, policy, REFUSED_MS);
            assert!(opened.is_err(), "CONTROL: {cell}");
            let spent_ms = (sim.clock().now_us() - from_us) / 1_000;
            assert!(spent_ms <= REFUSED_MS, "{cell}: {spent_ms} ms");
            // Its link ends with the Close, so the last turn is dialled in, at waits of their own.
            if let Err(why) = began_at(&tries, &TURNS_MS).and_then(|()| apart(&tries, 100)) {
                panic!("{cell}: {why}, {:?} after {spent_ms} ms", opened.err());
            }
        });
    }
}

/// A node dialled again from the address of a try it still holds over `udp/` closes that one, as invalid
/// or as expired, and answers the new InitSyn right behind that Close, as zenoh does: the open takes
/// the answer in the try that asked for it, and is made in the turn after its last OpenSyn was lost.
#[test]
fn an_answer_behind_the_close_of_the_last_try_over_udp_opens() {
    let red = Mutex::new(Vec::new());
    for policy in policies() {
        for (reason, lost) in [INVALID, EXPIRED]
            .into_iter()
            .flat_map(|reason| [1, 2].map(|lost| (reason, lost)))
        {
            each_seed(|seed| {
                let cell = format!(
                    "seed {seed:#x}, {}, reason {reason}, {lost} lost",
                    named(&policy)
                );
                let sim = Sim::new(seed);
                let listener = udp_listening(&sim, 1, 4, policy);
                sim.relay(DIALLER, RELAY);
                let (tries, clock) = (Tries::default(), sim.clock());
                let begun = tries.clone();
                let from_us = clock.now_us();
                let mut opens_lost = 0;
                sim.carry_by(move |from, bytes| match udp_message(from, bytes) {
                    Message::InitSyn => {
                        let mut begun = begun.lock().unwrap();
                        begun.push((clock.now_us() - from_us) / 1_000);
                        if begun.len() == 1 {
                            Carried::Once
                        } else {
                            Carried::Behind([0x03, reason])
                        }
                    }
                    Message::OpenSyn if opens_lost < lost => {
                        opens_lost += 1;
                        Carried::Lost
                    }
                    _ => Carried::Once,
                });
                let turns = &TURNS_MS[..=lost];
                let opened = opens(&sim, &listener, turns[lost] + 200, || {
                    udp_dialling(&sim, policy, OPEN_MS)
                })
                .and_then(|()| began_at(&tries, turns))
                .and_then(|()| match tries.lock().unwrap().len() {
                    tried if tried == turns.len() => Ok(()),
                    tried => Err(format!("{tried} tries")),
                });
                if let Err(why) = opened {
                    red.lock().unwrap().push(format!("{cell}: {why}"));
                }
            });
        }
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// A peer that refuses the link for what no later try changes ends the open over `udp/` with its first
/// answer, whatever time is left.
#[test]
fn a_refusal_over_udp_ends_the_open_at_once() {
    for policy in policies() {
        for reason in [UNSUPPORTED, MAX_SESSIONS, MAX_LINKS] {
            each_seed(|seed| {
                let cell = format!("seed {seed:#x}, {}, reason {reason}", named(&policy));
                let sim = Sim::new(seed);
                sim.spend_idle_waits();
                sim.waits_block();
                let tries = close_on(&sim, Message::InitSyn, usize::MAX, reason, udp_message);
                assert!(udp_dialling(&sim, policy, OPEN_MS).is_err(), "{cell}");
                assert_eq!(*tries.lock().unwrap(), [0], "{cell}");
            });
        }
    }
}

/// The last message of a node that goes in the middle of its handshake that its peer heard, and what
/// the peer holds of it then: a link half open, and one that is up.
const CUT_AFTER: [Message; 2] = [Message::InitSyn, Message::OpenSyn];

/// A node that goes in the middle of its handshake over `udp/` holds up no other that dials from its
/// address: the peer lets go of the half-open link and opens the new node's at once. A link that is up
/// goes on beside the new one until that is, as the node may have restarted there or not.
#[test]
fn another_nodes_init_over_udp_ends_a_half_open_link_at_its_address() {
    let red = Mutex::new(Vec::new());
    for policy in policies() {
        for pending in [1, client_config().accept_pending] {
            for last in CUT_AFTER {
                each_seed(|seed| {
                    let cell = format!(
                        "seed {seed:#x}, {}, {pending} at once, cut after {last:?}",
                        named(&policy)
                    );
                    let sim = Sim::new(seed);
                    let listener = udp_listening(&sim, pending, 4, policy);
                    sim.relay(DIALLER, RELAY);
                    let opened = opens_behind_a_cut_one(
                        &sim,
                        &listener,
                        last,
                        100,
                        udp_message,
                        |of, ms| {
                            let zid = if of == Dialled::Cut { 0xc5 } else { 0xc6 };
                            udp_dialling_as(&sim, zid, policy, ms)
                        },
                    );
                    if let Err(why) = opened {
                        red.lock().unwrap().push(format!("{cell}: {why}"));
                    }
                });
            }
        }
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// The same over `dtls/`, where the new node's hello comes first.
#[cfg(feature = "link-dtls")]
#[test]
fn another_nodes_init_over_dtls_ends_a_half_open_link_at_its_address() {
    use super::psk_sessions::{dialling_under, listening_under};
    let red = Mutex::new(Vec::new());
    for policy in policies() {
        for last in CUT_AFTER {
            each_seed(|seed| {
                let cell = format!("seed {seed:#x}, {}, cut after {last:?}", named(&policy));
                let sim = Sim::new(seed);
                let (listener, endpoint) = listening_under(&sim, "dtls", policy);
                sim.relay(SESSION_HOST, RELAY);
                let opened =
                    opens_behind_a_cut_one(&sim, &listener, last, 100, dtls_message(), |of, ms| {
                        let zid = if of == Dialled::Cut { 0xc1 } else { 0xc2 };
                        dialling_under(&sim, SESSION_HOST, zid, &endpoint, policy, ms)
                    });
                if let Err(why) = opened {
                    red.lock().unwrap().push(format!("{cell}: {why}"));
                }
            });
        }
    }
    let red = red.into_inner().unwrap();
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// The listener ends a half-open link for another node's InitSyn with no word to its address, which is
/// that node's now: it is answered by the InitAck alone, and opens with every place the listener has for
/// handshakes and for links taken by the first.
#[test]
fn a_half_open_link_ends_for_another_nodes_init_with_no_word() {
    for policy in policies() {
        for faces in [1, 4] {
            each_seed(|seed| {
                let cell = format!("seed {seed:#x}, {}, {faces} links", named(&policy));
                let sim = Sim::new(seed);
                let listener = udp_listening(&sim, 1, faces, policy);
                let _steps = sim.beside(&listener);
                let mut node = Node::on(DIALLER);
                for zid in 0..3 {
                    let heard = node.says(&sim, &Node::init_syn(Node::ZID + zid));
                    Node::cookie(&heard).unwrap_or_else(|why| panic!("{cell}, node {zid}: {why}"));
                }
                node.opens(&sim, Node::ZID + 3)
                    .unwrap_or_else(|why| panic!("{cell}: {why}"));
                assert_eq!(listener.faces_up(), 1, "{cell}");
            });
        }
    }
}

/// A `dtls/` port whose flight to a new peer the network lost, the peer silent since, sends it again
/// a second after it by its own clock, whether or not it holds a link that stands, to a program that
/// reads it without waiting; and tells that program, at each read before, to read it again no later
/// than then. The peer's open is made with that flight.
#[cfg(feature = "link-dtls")]
#[test]
fn a_dtls_port_sends_a_lost_flight_again_by_its_clock_beside_a_link_that_stands() {
    use super::psk_sessions::{dialling_as, listening, LISTENER};
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    /// A handshake record, and the ServerHello that begins the port's flight in it.
    const HANDSHAKE_RECORD: u8 = 22;
    const MESSAGE_AT: usize = 13;
    const SERVER_HELLO: u8 = 2;
    /// The first wait of a DTLS retransmission (RFC 6347 section 4.2.4.1).
    const WAIT_US: u64 = 1_000_000;
    for beside in [false, true] {
        each_seed(|seed| {
            let cell = format!("seed {seed:#x}, a link stands {beside}");
            let sim = Sim::new(seed);
            let (listener, endpoint) = listening(&sim, "dtls");
            // When the flight was lost, 0 before; and how often it was sent.
            let lost_us = Arc::new(AtomicU64::new(0));
            let flights: Arc<Mutex<Vec<u64>>> = Arc::default();
            let latest_us = Rc::new(Cell::new(0));
            let clock = sim.clock();
            let (read, lost, latest) = (listener.clone(), lost_us.clone(), latest_us.clone());
            let sent = flights.clone();
            let steps = Arc::new(AtomicUsize::new(0));
            let stepped = steps.clone();
            let _turned = sim.beside_stepping(
                &listener,
                Rc::new(move || {
                    let mut due_ms = 0;
                    for _ in 0..8 {
                        match read.step_reported(0) {
                            Ok(report) => due_ms = report.next_due_ms,
                            Err(_) => return,
                        }
                        if due_ms != 0 {
                            break;
                        }
                    }
                    if lost.load(Ordering::SeqCst) != 0 && sent.lock().unwrap().len() == 1 {
                        stepped.fetch_add(1, Ordering::SeqCst);
                        let due_us = clock.now_us() + u64::from(due_ms) * 1_000;
                        latest.set(latest.get().max(due_us));
                    }
                }),
            );
            sim.spend_idle_waits();
            sim.waits_block();
            let standing = beside.then(|| {
                let standing = dialling_as(&sim, DIALLER, 0xc2, &endpoint)
                    .unwrap_or_else(|refused| panic!("{cell}: {refused:?}"));
                sim.turns_to_rest();
                standing
            });
            let stands = standing.as_ref().map(|engine| sim.beside(engine));
            let (clock, lost, sent) = (sim.clock(), lost_us.clone(), flights.clone());
            sim.carry_by(move |from, bytes| {
                let listens = from.ip() == LISTENER;
                if from.ip() == SESSION_HOST {
                    let silent = sent.lock().unwrap().len() == 1;
                    return if silent { Carried::Lost } else { Carried::Once };
                }
                if listens
                    && bytes[0] == HANDSHAKE_RECORD
                    && bytes.get(MESSAGE_AT) == Some(&SERVER_HELLO)
                {
                    let now_us = clock.now_us();
                    sent.lock().unwrap().push(now_us);
                    if sent.lock().unwrap().len() == 1 {
                        lost.store(now_us.max(1), Ordering::SeqCst);
                        return Carried::Lost;
                    }
                }
                Carried::Once
            });
            let opened = dialling_as(&sim, SESSION_HOST, 0xc1, &endpoint);
            let flights = flights.lock().unwrap().clone();
            assert!(
                flights.len() >= 2,
                "{cell}: {flights:?}, {:?}",
                opened.err()
            );
            let waited_us = flights[1] - flights[0];
            assert!(
                (WAIT_US..=WAIT_US + 10_000).contains(&waited_us),
                "{cell}: {waited_us} us"
            );
            assert!(steps.load(Ordering::SeqCst) > 0, "CONTROL: {cell}");
            assert!(
                latest_us.get() <= flights[0] + WAIT_US + 10_000,
                "{cell}: told to read again {} us after",
                latest_us.get() - flights[0]
            );
            let opened = opened.unwrap_or_else(|refused| panic!("{cell}: {refused:?}"));
            sim.turns_to_rest();
            assert_eq!(listener.faces_up(), 1 + usize::from(beside), "{cell}");
            drop(stands);
            for engine in standing.iter().chain([&opened, &listener]) {
                SessionDrive::close(&**engine);
            }
        });
    }
}
