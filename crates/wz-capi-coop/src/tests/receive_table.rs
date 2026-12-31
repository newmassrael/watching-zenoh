// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session does with a transport message its link's step does not take
//! (`wz_session_core::link_step`), read on the wire: a stream the test holds speaks the bytes of a
//! peer to a session that listens, or takes the dial of a session that dials, and the test reads
//! what the session writes back and what its application is handed. Every test runs in the
//! simulated world (`tests::sim`) under each seed of `SEEDS`.

use std::cell::RefCell;
use std::net::SocketAddr;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{QueryRow, QueryableSink, WireKey};
use wz_runtime_coop::stream_link::{StreamDial, StreamListen, StreamSocket};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::{EstablishmentFailure, HandshakeStrayMessage, SessionPolicy};
use wz_session_core::query_sink::QueryRef;
use wz_session_core::transport_refusal::{HandshakeLoss, LinkOpenError};

use super::get::{ask, remote_get};
use super::listen::{counting, host, init_ack_cookie, raw_dial, read_to_end, world_listener_under};
use super::sim::{each_seed, HandedSession, IpEngine, Sim, SimStream, SimTcpDial, SESSION_HOST};
use super::{client_config, config_zid};
use crate::{
    CoopConfig, EndpointAt, EndpointRefusal, OpenError, OpenPersistence, OpenRetry, Refusal,
};

/// A `Frame` of the peer's first number that carries a Put of `p1` on `seq/sub`.
const FRAME_PUSH: &[u8] = b"\x11\x00\x25\xe8\x07\x7d\x00\x07seq/sub\x01\x02p1";
/// A `Frame` of the peer's first number that carries a query on `seq/qbl`.
const FRAME_REQUEST: &[u8] = b"\x0f\x00\x25\xe8\x07\x7c\x01\x00\x07seq/qbl\x03";
/// A `Frame` of the peer's first number whose one record, the end of its declarations, is followed
/// by two bytes no record begins with.
const FRAME_UNREAD: &[u8] = b"\x08\x00\x25\xe8\x07\x3e\x00\x1a\xff\xff";
/// A KeepAlive.
const KEEP_ALIVE: &[u8] = b"\x01\x00\x04";
/// A batch that holds no message: the length of nothing.
const EMPTY_BATCH: &[u8] = b"\x00\x00";
/// The Close of a link alone with the reason INVALID.
const CLOSE_INVALID: &[u8] = b"\x02\x00\x03\x02";
/// The Close that ends a link of a node to itself, behind its batch's length: the reason 7.
const CLOSE_TO_SELF: &[u8] = b"\x02\x00\x03\x07";
/// The peer's zid, of sixteen bytes as it goes on the wire.
const PEER_ZID: [u8; 16] = *b"\xb2\x7e\x01\x49\xd3\xc6\x4f\x58\xa1\x90\x2b\x6c\x7d\x8e\x9f\xb1";

/// Both answers of `handshake-stray-message` that keep no message: the attempt ended, and the
/// message dropped.
const STRAY: [HandshakeStrayMessage; 2] =
    [HandshakeStrayMessage::Fail, HandshakeStrayMessage::Ignore];

/// `unit` behind the two bytes a stream gives its length.
fn batch(unit: &[u8]) -> Vec<u8> {
    let len = u16::try_from(unit.len()).expect("a message of the test is short");
    let mut bytes = len.to_le_bytes().to_vec();
    bytes.extend_from_slice(unit);
    bytes
}

/// An Init of the peer `zid`, its sizes the engine's own or fewer (a batch of `batch_size`), its
/// patch level 1: an InitSyn, or an InitAck that carries `cookie`.
fn init(zid: &[u8], batch_size: u16, cookie: Option<&[u8]>) -> Vec<u8> {
    let ack = if cookie.is_some() { 0x20 } else { 0 };
    let zid_len = u8::try_from(zid.len() - 1).expect("a zid of sixteen bytes at most");
    let mut unit = vec![0x80 | 0x40 | ack | 0x01, 0x09, (zid_len << 4) | 0x01];
    unit.extend_from_slice(zid);
    unit.push(0x0a);
    unit.extend_from_slice(&batch_size.to_le_bytes());
    if let Some(cookie) = cookie {
        unit.push(u8::try_from(cookie.len()).expect("a short cookie"));
        unit.extend_from_slice(cookie);
    }
    unit.extend_from_slice(&[0x27, 0x01]);
    batch(&unit)
}

/// An OpenSyn of the peer, its lease ten seconds and its first number 1000, that echoes `cookie`.
fn open_syn(cookie: &[u8]) -> Vec<u8> {
    let mut unit = vec![0x42, 0x0a, 0xe8, 0x07];
    unit.push(u8::try_from(cookie.len()).expect("a short cookie"));
    unit.extend_from_slice(cookie);
    batch(&unit)
}

/// The OpenAck that answers an OpenSyn: the lease and the first number of [`open_syn`].
fn open_ack() -> Vec<u8> {
    batch(&[0x62, 0x0a, 0xe8, 0x07])
}

/// The first of the batches `read` holds whole behind each other: its message, and what follows.
fn first_batch(read: &[u8]) -> Option<(&[u8], &[u8])> {
    let (len, rest) = read.split_first_chunk::<2>()?;
    rest.split_at_checked(usize::from(u16::from_le_bytes(*len)))
}

/// What follows the message of the id `mid` in the batches of `read`, or `None` where none came.
fn after(read: &[u8], mid: u8) -> Option<&[u8]> {
    let mut rest = read;
    while let Some((unit, next)) = first_batch(rest) {
        if unit.first().is_some_and(|header| header & 0x1f == mid) {
            return Some(next);
        }
        rest = next;
    }
    None
}

/// The policies of `config` with `stray` for a message out of its step, a failed establishment
/// told to its peer by its reason.
fn policies(config: &CoopConfig, stray: HandshakeStrayMessage) -> SessionPolicy {
    let mut policy = crate::engine::resolve_policy(config);
    policy
        .select_handshake_stray_message(stray)
        .expect("policy-selection keeps every value in the test build's domain");
    policy
        .select_establishment_failure(EstablishmentFailure::CloseWithReason)
        .expect("policy-selection keeps every value in the test build's domain");
    policy
}

/// What an application heard: its subscriber on `seq/sub` and its queryable on `seq/qbl`.
struct Heard {
    samples: Arc<AtomicUsize>,
    queries: Arc<AtomicUsize>,
}

impl Heard {
    /// The two entities declared of `session`.
    fn on(session: &IpEngine) -> Self {
        let queries = Arc::new(AtomicUsize::new(0));
        let asked = queries.clone();
        session
            .declare_entity_on_wire(
                "seq/qbl",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    QueryableSink::shared(
                        move |_: &QueryRef<'_>, _: QueryRow, _: wz_capi_port::QblId| {
                            asked.fetch_add(1, Ordering::SeqCst);
                        },
                    ),
                ),
            )
            .expect("the session declares the queryable");
        Self {
            samples: counting(session, "seq/sub"),
            queries,
        }
    }

    /// The samples and the queries handed to the application.
    fn counts(&self) -> (usize, usize) {
        (
            self.samples.load(Ordering::SeqCst),
            self.queries.load(Ordering::SeqCst),
        )
    }
}

/// A listener of the world under `stray` with the two entities of [`Heard`], and its endpoint.
fn listening(sim: &Sim, stray: HandshakeStrayMessage) -> (HandedSession, String, Heard) {
    let (listener, endpoint) =
        world_listener_under(sim, SESSION_HOST, |_| {}, |config| policies(config, stray));
    let heard = Heard::on(&listener);
    (sim.hand(listener), endpoint, heard)
}

/// Read what the session writes to `stream` into `read` until the message `mid` came.
fn read_until(sim: &Sim, stream: &SimStream, read: &mut Vec<u8>, mid: u8, what: &str) {
    sim.turns_until(what, || {
        read_to_end(stream, read);
        after(read, mid).is_some()
    });
}

/// The peer's half of a handshake with a listener over `stream`, from its InitSyn to the OpenAck:
/// what the listener wrote behind its OpenAck is left in `read`.
fn peer_opens(sim: &Sim, stream: &SimStream, read: &mut Vec<u8>) {
    write_all(stream, &init(&PEER_ZID, 2048, None));
    read_until(sim, stream, read, 0x01, "the listener's InitAck");
    let cookie = init_ack_cookie(read)
        .expect("an InitAck carries its cookie")
        .to_vec();
    write_all(stream, &open_syn(&cookie));
    read_until(sim, stream, read, 0x02, "the listener's OpenAck");
    let rest = after(read, 0x02).expect("the OpenAck came").to_vec();
    *read = rest;
}

/// Write `bytes` to `stream` whole.
fn write_all(stream: &SimStream, bytes: &[u8]) {
    assert_eq!(
        stream.write(bytes).expect("the stream stands"),
        bytes.len(),
        "written whole"
    );
}

/// A message that comes to a listener before its handshake is over reaches no callback, whichever
/// step the handshake is in (an InitSyn awaited, an OpenSyn awaited) and whichever message of those
/// no step takes it is: a Put, a query, a KeepAlive, and a batch that holds none. Under `fail` the
/// peer reads a Close with the reason INVALID and the stream's end, as upstream's acceptor ends the
/// attempt on any message but the one it waits for
/// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
/// `"Received invalid message instead of an InitSyn on {}: {:?}",`) and on a batch it reads no
/// message in (`io/zenoh-transport/src/unicast/link.rs` @
/// `.map_err(|_| zerror!("Decode error on link: {}", self))?;`); under `ignore` nothing is
/// written, the step goes on waiting, and the CONTROL is the same handshake gone on with: the
/// session comes up and the same Put reaches the subscriber. Turned red by a `Frame` read before
/// the session is open.
#[test]
fn a_message_before_a_listeners_session_is_open_reaches_no_callback() {
    each_seed(|seed| {
        for stray in STRAY {
            for (name, message) in [
                ("a Put", FRAME_PUSH),
                ("a query", FRAME_REQUEST),
                ("a KeepAlive", KEEP_ALIVE),
                ("no message", EMPTY_BATCH),
            ] {
                for opening in [false, true] {
                    let case = format!("seed {seed:#x} {stray:?} {name} opening {opening}");
                    let sim = Sim::new(seed);
                    let (listener, endpoint, heard) = listening(&sim, stray);
                    let stream = raw_dial(&endpoint, 3);
                    let mut read = Vec::new();
                    if opening {
                        write_all(&stream, &init(&PEER_ZID, 2048, None));
                        read_until(&sim, &stream, &mut read, 0x01, "the listener's InitAck");
                    }
                    let cookie = init_ack_cookie(&read).map(<[u8]>::to_vec);
                    write_all(&stream, message);
                    if stray == HandshakeStrayMessage::Fail {
                        sim.turns_with_time(10, "the listener to end the attempt", || {
                            read_to_end(&stream, &mut read)
                        });
                        assert_eq!(heard.counts(), (0, 0), "{case}: nothing handed over");
                        let told = if opening {
                            after(&read, 0x01).expect("the InitAck came first")
                        } else {
                            &read
                        };
                        assert_eq!(told, CLOSE_INVALID, "{case}: what the peer reads");
                        assert_eq!(listener.faces_up(), 0, "{case}");
                        continue;
                    }
                    sim.turns_to_rest();
                    assert_eq!(heard.counts(), (0, 0), "{case}: nothing handed over");
                    assert!(!read_to_end(&stream, &mut read), "{case}: the link stands");
                    match cookie {
                        Some(cookie) => {
                            write_all(&stream, &open_syn(&cookie));
                            read_until(&sim, &stream, &mut read, 0x02, "the OpenAck");
                        }
                        None => peer_opens(&sim, &stream, &mut read),
                    }
                    write_all(&stream, FRAME_PUSH);
                    sim.turns_until("CONTROL: the Put of the open session", || {
                        heard.counts() == (1, 0)
                    });
                }
            }
        }
    });
}

/// A peer that takes the dial of a session and answers each of its messages with the bytes
/// `answers` holds for it, the first for the InitSyn and the second for the OpenSyn, writing the
/// rest behind the last answer. Turned by the world.
struct Answering {
    listener: super::sim::SimTcpListener,
    answers: Vec<Vec<u8>>,
    state: RefCell<Taken>,
}

/// What [`Answering`] took: its stream, what it read of it, whether the stream's end was read, how
/// many dials came, and how many answers it wrote.
#[derive(Default)]
struct Taken {
    stream: Option<SimStream>,
    read: Vec<u8>,
    ended: bool,
    dials: usize,
    answered: usize,
}

impl Answering {
    fn at(at: SocketAddr, answers: Vec<Vec<u8>>) -> Rc<Self> {
        Rc::new(Self {
            listener: SimTcpDial::on(at.ip())
                .listen(at)
                .expect("the port is free"),
            answers,
            state: RefCell::new(Taken::default()),
        })
    }

    /// One turn: take a dial, read it, and answer what came.
    fn turn(&self) {
        let mut state = self.state.borrow_mut();
        if let Some(stream) = self.listener.accepted().expect("the port listens") {
            *state = Taken {
                stream: Some(stream),
                dials: state.dials + 1,
                ..Taken::default()
            };
        }
        let state = &mut *state;
        let Some(stream) = &state.stream else {
            return;
        };
        state.ended |= read_to_end(stream, &mut state.read);
        for mid in [0x01, 0x02] {
            let due = usize::from(mid);
            if !state.ended && state.answered < due && after(&state.read, mid).is_some() {
                if let Some(answer) = self.answers.get(state.answered) {
                    write_all(stream, answer);
                    state.answered = due;
                }
            }
        }
    }
}

/// What a session that dials [`Answering`] with `answers` under `stray` came to once the world
/// rested: the session with what its application heard, the peer's side of it, and the hold of the
/// world's turns of that peer. The session is a client whose first link, to a listener that goes
/// once the entities are declared, is lost, so it dials the peer with its entities held.
fn dialling(
    sim: &Sim,
    stray: HandshakeStrayMessage,
    answers: Vec<Vec<u8>>,
) -> (HandedSession, Heard, Rc<Answering>, super::sim::Beside) {
    let (first, endpoint) =
        world_listener_under(sim, host(9), |_| {}, crate::engine::resolve_policy);
    let first = sim.hand(first);
    let config = client_config()
        .with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xc1),
            ..asks
        })
        .dial(vec![endpoint.clone()]);
    let policy = policies(&config, stray);
    let session = sim.open_handed_under(SESSION_HOST, config, policy);
    let heard = Heard::on(&session);
    drop(first);
    sim.turns_with_time(10, "the first link to go", || session.faces_up() == 0);
    let at: SocketAddr = endpoint
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let peer = Answering::at(at, answers);
    let turned = peer.clone();
    let beside = sim.beside_each_turn(move || turned.turn());
    (session, heard, peer, beside)
}

/// A message that answers a dialling session's InitSyn or OpenSyn in place of the answer its step
/// awaits reaches no callback: a Put, a query, a KeepAlive, and a batch that holds none. Under `fail` the peer reads a Close with
/// the reason INVALID and the stream's end, as upstream's initiator ends the attempt on any other
/// message (`io/zenoh-transport/src/unicast/establishment/open.rs` @
/// `"Received an invalid message in response to an InitSyn on {}: {:?}",`); under `ignore` the step
/// goes on waiting, and the CONTROL is the awaited answer behind the message: the session comes up
/// and the Put behind its OpenAck reaches the subscriber. Turned red by a `Frame` read before the
/// session is open.
#[test]
fn a_message_before_a_dialled_session_is_open_reaches_no_callback() {
    each_seed(|seed| {
        for stray in STRAY {
            for (name, message) in [
                ("a Put", FRAME_PUSH),
                ("a query", FRAME_REQUEST),
                ("a KeepAlive", KEEP_ALIVE),
                ("no message", EMPTY_BATCH),
            ] {
                for opening in [false, true] {
                    let case = format!("seed {seed:#x} {stray:?} {name} opening {opening}");
                    let sim = Sim::new(seed);
                    let init_ack = init(&PEER_ZID, 1024, Some(&[0x5a]));
                    let open = [&open_ack()[..], FRAME_PUSH].concat();
                    let answers = if opening {
                        vec![init_ack, [message, &open].concat()]
                    } else {
                        vec![[message, &init_ack].concat(), open]
                    };
                    let (session, heard, peer, _beside) = dialling(&sim, stray, answers);
                    if stray == HandshakeStrayMessage::Ignore {
                        sim.turns_with_time(10, "CONTROL: the Put of the open session", || {
                            heard.samples.load(Ordering::SeqCst) == 1
                        });
                        assert_eq!(heard.counts(), (1, 0), "{case}: the Put past the handshake");
                        assert_eq!(peer.state.borrow().dials, 1, "{case}: one dial");
                        continue;
                    }
                    sim.turns_with_time(10, "the session to end the attempt", || {
                        let state = peer.state.borrow();
                        state.ended || heard.counts() != (0, 0)
                    });
                    assert_eq!(heard.counts(), (0, 0), "{case}: nothing handed over");
                    assert_eq!(session.faces_up(), 0, "{case}");
                    let state = peer.state.borrow();
                    let last = if opening { 0x02 } else { 0x01 };
                    assert_eq!(
                        after(&state.read, last),
                        Some(CLOSE_INVALID),
                        "{case}: what the peer reads behind the session's last message"
                    );
                }
            }
        }
    });
}

/// `batch` with `more` behind its message, in the one batch.
fn with_more(batch: &[u8], more: &[u8]) -> Vec<u8> {
    let (_, unit) = batch.split_at(2);
    self::batch(&[unit, more].concat())
}

/// What lies behind a message of the handshake in its batch is passed over with it, whichever of
/// the four the message is: a byte no message begins with, and a `Frame` that carries a Put. Both
/// upstreams read one message of a batch at each step and let the rest go
/// (`io/zenoh-transport/src/unicast/link.rs` @ `pub async fn recv(&mut self)`,
/// `vendor/zenoh-pico/src/transport/common/rx.c` @
/// `ret = _z_transport_message_decode(&l_t_msg, &zbf);`). The session comes up, and the CONTROL is
/// the same `Frame` in a batch of its own behind the handshake: its Put is the one the application
/// is handed. Turned red by a read that goes on in the batch of a handshake's message.
#[test]
fn what_follows_a_handshake_message_in_its_batch_is_passed_over() {
    each_seed(|seed| {
        for (name, more) in [("a zero", &[0u8][..]), ("a Put", &FRAME_PUSH[2..])] {
            let case = format!("seed {seed:#x} {name}");
            let sim = Sim::new(seed);
            let (listener, endpoint, heard) = listening(&sim, HandshakeStrayMessage::Fail);
            let stream = raw_dial(&endpoint, 3);
            let mut read = Vec::new();
            write_all(&stream, &with_more(&init(&PEER_ZID, 2048, None), more));
            read_until(&sim, &stream, &mut read, 0x01, "the listener's InitAck");
            let cookie = init_ack_cookie(&read)
                .expect("an InitAck carries its cookie")
                .to_vec();
            write_all(&stream, &with_more(&open_syn(&cookie), more));
            read_until(&sim, &stream, &mut read, 0x02, "the listener's OpenAck");
            sim.turns_to_rest();
            assert_eq!(heard.counts(), (0, 0), "{case}: nothing handed over");
            assert_eq!(listener.faces_up(), 1, "{case}: the listener's link");
            write_all(&stream, FRAME_PUSH);
            sim.turns_until("CONTROL: the Put in its own batch", || {
                heard.counts() == (1, 0)
            });

            let sim = Sim::new(seed);
            let answers = vec![
                with_more(&init(&PEER_ZID, 1024, Some(&[0x5a])), more),
                [&with_more(&open_ack(), more)[..], FRAME_PUSH].concat(),
            ];
            let (_session, heard, peer, _beside) =
                dialling(&sim, HandshakeStrayMessage::Fail, answers);
            sim.turns_with_time(10, "CONTROL: the Put of the dialled session", || {
                heard.counts() != (0, 0)
            });
            sim.turns_to_rest();
            assert_eq!(heard.counts(), (1, 0), "{case}: one Put of the dialled");
            assert_eq!(peer.state.borrow().dials, 1, "{case}: one dial");
        }
    });
}

/// The InitAck `ack` with a sequence-number resolution wider than the session's.
fn wider(mut ack: Vec<u8>) -> Vec<u8> {
    // Behind the batch's length, the header, the version, the role and the zid of sixteen bytes.
    const RESOLUTIONS: usize = 2 + 3 + 16;
    assert_eq!(ack[RESOLUTIONS], 0x0a, "the byte of both resolutions");
    ack[RESOLUTIONS] = 0x0b;
    ack
}

/// The InitAck `ack` with a patch level above the session's.
fn newer(mut ack: Vec<u8>) -> Vec<u8> {
    *ack.last_mut().expect("the patch level ends the InitAck") = 2;
    ack
}

/// The InitAcks of the peer that take more than the InitSyn offered: a sequence-number resolution
/// wider than the session's, and a patch level above it.
fn wider_init_acks() -> [(&'static str, Vec<u8>); 2] {
    let ack = init(&PEER_ZID, 1024, Some(&[0x5a]));
    [
        ("a wider resolution", wider(ack.clone())),
        ("a higher patch", newer(ack)),
    ]
}

/// An InitAck that takes more than the InitSyn offered ends the attempt over a stream under either
/// value of the policy, as zenoh-pico ends it
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `// Any of the size parameters in the InitAck must be less or equal than the one in the InitSyn,`):
/// the answer to the one InitSyn came, and a stream brings no other. The InitAck behind it, which
/// takes no more than was offered, is not read. Turned red by an attempt that waits on under
/// `ignore` for an answer that cannot come.
#[test]
fn an_init_ack_wider_than_the_offer_ends_the_attempt_over_a_stream() {
    each_seed(|seed| {
        for stray in STRAY {
            for (name, wider) in wider_init_acks() {
                let case = format!("seed {seed:#x} {stray:?} {name}");
                let sim = Sim::new(seed);
                let answers = vec![[wider, init(&PEER_ZID, 1024, Some(&[0x5a]))].concat()];
                let (session, heard, peer, _beside) = dialling(&sim, stray, answers);
                sim.turns_with_time(10, "the session to end the attempt", || {
                    peer.state.borrow().ended
                });
                assert_eq!(session.faces_up(), 0, "{case}");
                assert_eq!(heard.counts(), (0, 0), "{case}");
                let state = peer.state.borrow();
                let behind = after(&state.read, 0x01).expect("the InitSyn came");
                assert!(after(behind, 0x03).is_some(), "{case}: a Close");
                assert!(after(behind, 0x02).is_none(), "{case}: no OpenSyn");
            }
        }
    });
}

/// An open whose handshake this end ended for what the peer answered is over at once, told which
/// answer it refused: the same node would answer a second dial the same, so the open does not wait
/// out its retry, as zenoh-pico's open tries no locator again that answered so
/// (`vendor/zenoh-pico/src/transport/manager.c` @
/// `bool _z_transport_open_error_is_retryable(z_result_t ret) {`). The CONTROL is an endpoint no
/// node listens at, which the same open dials until its retry is over. An InitAck past the offer is
/// refused so under `ignore` too, over a stream, and one past it in its patch and in more is told of
/// the patch, the last zenoh-pico's open refuses it for. Turned red by a handshake this end closed
/// that is dialled again, or told by its Close's reason alone, or by an answer that came and is waited for.
#[test]
fn an_open_this_end_refused_the_handshake_of_is_over_at_once() {
    each_seed(|seed| {
        let [(_, wide), (_, patched)] = wider_init_acks();
        for (name, stray, answer, end) in [
            (
                "a Put",
                HandshakeStrayMessage::Fail,
                Some(FRAME_PUSH.to_vec()),
                Refusal::HandshakeEnded(HandshakeLoss::MessageRefused),
            ),
            (
                "a wider InitAck",
                HandshakeStrayMessage::Fail,
                Some(wide.clone()),
                Refusal::HandshakeEnded(HandshakeLoss::SizesRefused),
            ),
            (
                "a wider InitAck",
                HandshakeStrayMessage::Ignore,
                Some(wide.clone()),
                Refusal::HandshakeEnded(HandshakeLoss::SizesRefused),
            ),
            (
                "a batch no session fits in",
                HandshakeStrayMessage::Fail,
                Some(init(&PEER_ZID, 0, Some(&[0x5a]))),
                Refusal::HandshakeEnded(HandshakeLoss::SizesRefused),
            ),
            (
                "an InitAck of a newer patch",
                HandshakeStrayMessage::Fail,
                Some(patched.clone()),
                Refusal::HandshakeEnded(HandshakeLoss::PatchRefused),
            ),
            (
                "an InitAck of a newer patch",
                HandshakeStrayMessage::Ignore,
                Some(patched),
                Refusal::HandshakeEnded(HandshakeLoss::PatchRefused),
            ),
            (
                "a wider InitAck of a newer patch",
                HandshakeStrayMessage::Fail,
                Some(newer(wide)),
                Refusal::HandshakeEnded(HandshakeLoss::PatchRefused),
            ),
            (
                "an InitAck of a newer patch in a batch no session fits in",
                HandshakeStrayMessage::Fail,
                Some(newer(init(&PEER_ZID, 0, Some(&[0x5a])))),
                Refusal::HandshakeEnded(HandshakeLoss::PatchRefused),
            ),
            (
                "CONTROL: nobody",
                HandshakeStrayMessage::Fail,
                None,
                Refusal::Link(LinkOpenError::Refused),
            ),
        ] {
            let case = format!("seed {seed:#x} {name} {stray:?}");
            let sim = Sim::new(seed);
            // The open waits inside its own call, so its waits move the clock.
            sim.spend_idle_waits();
            let at = SocketAddr::new(host(9), 7447);
            let peer = answer.map(|answer| Answering::at(at, vec![answer]));
            let _beside = peer
                .clone()
                .map(|peer| sim.beside_each_turn(move || peer.turn()));
            let config = client_config()
                .with(|config| CoopConfig {
                    persistence: OpenPersistence {
                        connect: OpenRetry::For { ms: 10_000 },
                        ..OpenPersistence::default()
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![format!("tcp/{at}")]);
            let policy = policies(&config, stray);
            let since = sim.clock().now_us();
            let refused = sim
                .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
                .err();
            let took_us = sim.clock().now_us() - since;
            assert_eq!(
                refused,
                Some(OpenError::Unreachable(EndpointRefusal::new(
                    EndpointAt::Dial(0),
                    end,
                ))),
                "{case}"
            );
            let Some(peer) = peer else {
                assert!(took_us >= 10_000_000, "{case}: {took_us}");
                continue;
            };
            assert_eq!(peer.state.borrow().dials, 1, "{case}: dialled once");
            assert!(
                took_us < 1_000_000,
                "{case}: over at once, not after {took_us}"
            );
        }
    });
}

/// Once a session closes a link itself, here for a batch it cannot read, nothing goes out on the
/// link behind the Close and nothing that comes in on it reaches the application: a get asked at
/// once finds no link to ask and is over at once, a put finds none either, and a Put the peer wrote
/// behind its batch is not handed over. The face is down with no time passed, the clock standing
/// still, and the link's stream ends within the time its Close is given. The CONTROL is the session
/// up before the batch, whose Put is handed over. Turned red by a send gate that stays open from
/// the Close to the link's end (`SessionLinkActions::close_here`), by a `Frame` read off a link
/// that is closing, or by a face that stands until its link's end (`stands_of`).
#[test]
fn a_link_its_session_closed_sends_and_takes_nothing() {
    each_seed(|seed| {
        for ahead in [false, true] {
            let case = format!("seed {seed:#x} a Put already behind the batch {ahead}");
            let sim = Sim::new(seed);
            let (listener, endpoint, heard) = listening(&sim, HandshakeStrayMessage::Fail);
            let stream = raw_dial(&endpoint, 3);
            let mut read = Vec::new();
            peer_opens(&sim, &stream, &mut read);
            sim.turns_until("the face to be up", || listener.faces_up() == 1);
            write_all(&stream, FRAME_PUSH);
            sim.turns_until("CONTROL: the Put of the open session", || {
                heard.counts() == (1, 0)
            });
            let mut unread = FRAME_UNREAD.to_vec();
            unread[3] += 1;
            let mut put = FRAME_PUSH.to_vec();
            put[3] += 2;
            if ahead {
                unread.extend_from_slice(&put);
            }
            write_all(&stream, &unread);
            read_until(&sim, &stream, &mut read, 0x03, "the session's Close");
            let (asked, leg) = ask(&listener, "seq/qry", &remote_get(), None);
            assert!(
                matches!(asked, Ok(0) | Err(_)),
                "{case}: a get asked of a closing link issues none: {asked:?}"
            );
            assert!(leg.lock().unwrap().ended, "{case}: the get is over at once");
            sim.turns_until("the session to be over, no time passed", || {
                listener.faces_up() == 0
            });
            if !ahead {
                write_all(&stream, &put);
            }
            let since = sim.clock().now_us();
            sim.turns_with_time(10, "the link's end", || read_to_end(&stream, &mut read));
            assert!(
                sim.clock().now_us() - since <= 200_000,
                "{case}: the link ends within the time its Close is given"
            );
            assert_eq!(
                after(&read, 0x03),
                Some(&[][..]),
                "{case}: nothing behind the Close"
            );
            assert_eq!(heard.counts(), (1, 0), "{case}: nothing handed over");
        }
    });
}

/// [`init`] with no sizes stated, its S flag clear.
fn init_unsized(zid: &[u8], cookie: Option<&[u8]>) -> Vec<u8> {
    let sized = init(zid, 0, cookie);
    let (_, unit) = sized.split_at(2);
    let sizes = 3 + zid.len();
    let mut unit = [&unit[..sizes], &unit[sizes + 3..]].concat();
    unit[0] &= !0x40;
    batch(&unit)
}

/// The length of the message of the id `mid` in the batches of `read`, or `None` where none came.
fn unit_len(read: &[u8], mid: u8) -> Option<usize> {
    let rest = after(read, mid)?;
    let mut read = read;
    loop {
        let (unit, next) = first_batch(read)?;
        if next.len() == rest.len() {
            return Some(unit.len());
        }
        read = next;
    }
}

/// A peer that states a batch no session fits in is refused at its Init, whichever side dialled and
/// whatever `handshake-stray-message` says: no InitAck and no OpenSyn answers it.
/// It is told within the batch it stated, a Close of two bytes with the reason INVALID, and a batch
/// that holds no Close is told by the link's end alone, whatever else its InitAck is refused for. A
/// stated 0 is such a batch: both upstreams take the stated size as it is
/// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `.min(init_syn.batch_size)`,
/// `vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `if (iam._body._init._batch_size <= param->_batch_size) {`). The CONTROLS are the smallest batch
/// the Open with no cookie fits in and an Init that states no size, each answered: the dialled side
/// with an OpenSyn whose cookie takes it past that batch, which bounds no message of the handshake,
/// as in zenoh (`io/zenoh-transport/src/unicast/establishment/open.rs` @ `mtu: link.get_mtu(),`).
/// Turned red by a 0 read as no size stated, by a Close longer than the batch, or by a bound that
/// counts the cookie of the InitAck.
#[test]
fn a_peer_whose_batch_holds_no_session_is_refused_at_its_init() {
    // The header, a lease of ten seconds, and a number of the ring of 32 bits.
    const LEAST: u16 = 1 + 1 + 4;
    // A cookie no Open that echoes it fits in that batch with, whatever its number takes.
    const COOKIE: [u8; 64] = [0x5a; 64];
    let told = |size: u16| if size < 2 { &b""[..] } else { CLOSE_INVALID };
    each_seed(|seed| {
        for stray in STRAY {
            for size in [
                Some(0),
                Some(1),
                Some(2),
                Some(LEAST - 1),
                Some(LEAST),
                None,
            ] {
                let case = format!("seed {seed:#x} {stray:?} listening, batch {size:?}");
                let sim = Sim::new(seed);
                let (listener, endpoint, _heard) = listening(&sim, stray);
                let stream = raw_dial(&endpoint, 3);
                let mut read = Vec::new();
                let syn = match size {
                    Some(size) => init(&PEER_ZID, size, None),
                    None => init_unsized(&PEER_ZID, None),
                };
                write_all(&stream, &syn);
                if let Some(size) = size.filter(|size| *size < LEAST) {
                    sim.turns_with_time(10, "the listener to refuse the peer", || {
                        read_to_end(&stream, &mut read) || after(&read, 0x01).is_some()
                    });
                    assert_eq!(read, told(size), "{case}: what the peer reads");
                    assert_eq!(listener.faces_up(), 0, "{case}");
                    continue;
                }
                read_until(&sim, &stream, &mut read, 0x01, "CONTROL: the InitAck");
                let cookie = init_ack_cookie(&read).expect("its cookie").to_vec();
                write_all(&stream, &open_syn(&cookie));
                read_until(&sim, &stream, &mut read, 0x02, "CONTROL: the OpenAck");
                let open = unit_len(&read, 0x02).expect("the OpenAck came");
                assert!(
                    open <= usize::from(size.unwrap_or(u16::MAX)),
                    "{case}: {open}"
                );
            }
            for size in [
                Some(0),
                Some(1),
                Some(2),
                Some(LEAST - 1),
                Some(LEAST),
                None,
            ] {
                let case = format!("seed {seed:#x} {stray:?} dialled, batch {size:?}");
                let sim = Sim::new(seed);
                let ack = match size {
                    Some(size) => init(&PEER_ZID, size, Some(&COOKIE)),
                    None => init_unsized(&PEER_ZID, Some(&COOKIE)),
                };
                let (_session, _heard, peer, _beside) = dialling(&sim, stray, vec![ack]);
                sim.turns_with_time(10, "the dial to be settled", || {
                    let state = peer.state.borrow();
                    state.ended || after(&state.read, 0x02).is_some()
                });
                let state = peer.state.borrow();
                let behind = after(&state.read, 0x01).expect("the InitSyn came");
                if let Some(size) = size.filter(|size| *size < LEAST) {
                    assert_eq!(behind, told(size), "{case}: what the peer reads");
                    continue;
                }
                let open = unit_len(behind, 0x02).expect("CONTROL: the OpenSyn");
                assert!(
                    open > COOKIE.len(),
                    "{case}: {open}, the cookie echoed whole"
                );
            }
            for (name, over_the_offer) in [("a wider", wider as fn(_) -> _), ("a newer", newer)] {
                let case = format!("seed {seed:#x} {stray:?} dialled, {name} InitAck of batch 1");
                let sim = Sim::new(seed);
                let ack = over_the_offer(init(&PEER_ZID, 1, Some(&[0x5a])));
                let (_session, _heard, peer, _beside) = dialling(&sim, stray, vec![ack]);
                sim.turns_with_time(10, "the dial to be settled", || peer.state.borrow().ended);
                let state = peer.state.borrow();
                let behind = after(&state.read, 0x01).expect("the InitSyn came");
                assert_eq!(behind, b"", "{case}: what the peer reads");
            }
        }
    });
}

/// An Init that carries the session's own zid is refused at the Init: the peer reads a Close and
/// the stream's end where an InitAck, or an OpenSyn, would answer it, whichever side dialled. A
/// session with itself holds no peer: upstream refuses one, once the Opens were exchanged
/// (`io/zenoh-transport/src/unicast/manager.rs` @ `Attempt to establish transport to itself`), and
/// for this reason (`io/zenoh-transport/src/unicast/manager.rs` @
/// `close::reason::CONNECTION_TO_SELF,`). The CONTROL is the same Init of another zid, answered.
/// Turned red by an Init admitted without its zid read against the node's.
#[test]
fn an_init_of_the_sessions_own_zid_is_refused() {
    each_seed(|seed| {
        for stray in STRAY {
            for (zid, own) in [([0xa1u8; 4], true), ([0xa2u8; 4], false)] {
                let case = format!("seed {seed:#x} {stray:?} zid {zid:02x?}");
                let sim = Sim::new(seed);
                let (listener, endpoint, _heard) = listening(&sim, stray);
                let stream = raw_dial(&endpoint, 3);
                let mut read = Vec::new();
                write_all(&stream, &init(&zid, 2048, None));
                if own {
                    sim.turns_with_time(10, "the listener to refuse itself", || {
                        read_to_end(&stream, &mut read) || after(&read, 0x01).is_some()
                    });
                    assert_eq!(read, CLOSE_TO_SELF, "{case}: what the peer reads");
                    assert_eq!(listener.faces_up(), 0, "{case}");
                } else {
                    read_until(&sim, &stream, &mut read, 0x01, "CONTROL: the InitAck");
                }
            }
            for (zid, own) in [([0xc1u8; 4], true), ([0xc2u8; 4], false)] {
                let case = format!("seed {seed:#x} {stray:?} dialled zid {zid:02x?}");
                let sim = Sim::new(seed);
                let (_session, _heard, peer, _beside) =
                    dialling(&sim, stray, vec![init(&zid, 1024, Some(&[0x5a]))]);
                sim.turns_with_time(10, "the dial to be settled", || {
                    let state = peer.state.borrow();
                    state.ended || after(&state.read, 0x02).is_some()
                });
                let state = peer.state.borrow();
                let behind = after(&state.read, 0x01).expect("the InitSyn came");
                if own {
                    assert_eq!(behind, CLOSE_TO_SELF, "{case}: what the peer reads");
                } else {
                    assert!(after(behind, 0x02).is_some(), "CONTROL: {case}");
                }
            }
        }
    });
}
