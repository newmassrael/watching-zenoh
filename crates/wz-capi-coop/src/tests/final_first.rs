// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a link still owed the end of its declarations (the `DeclareFinal` of the initial interest)
//! carries of a message longer than one batch: no fragment of it, until that end left. A peer may
//! end the link on a fragment that comes before the end, and asks again as it dials again, so one
//! such message would keep the two apart for as long as it is answered.
//!
//! The declarations are told at a pace (`declaration-sync-pacing`), so there is a time between the
//! first of them and the end. A put that fits a frame goes on meanwhile; a longer one is kept for the
//! end where the build keeps any (`final_first::kept`), and else waits as one its link has no room for,
//! on that link alone, and goes once the end left. The wait of one that may
//! not be dropped counts from there, or from when the link took no more of the declarations; one that
//! may be waits its own from the call, and is dropped on that link past it. A question asked meanwhile is handed to its
//! queryable once the end left, as the length of an answer is not known before it is made.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list, on the test's
//! one thread, in the forms with threads and without them: a send that waits has no reader beside it.

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::num::NonZeroU64;
use std::rc::Rc;

use wz_capi_port::{FanoutError, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::fragment_pacing::is_fragment;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::session_init_params::{HeldDrop, TxQueueConf};
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::queryable::{declare, reply_own};
use super::sim::{
    beside_a_later_idle_wait, each_seed, room_for_one_write, SetClock, Sim, SimIpLinks, StandIn,
    SESSION_HOST, STAND_IN_AT,
};
use super::{client_config, config_zid, CatchAll, Command, Stated, ROUTER_ZID};
use crate::{CoopConfig, CoopLinks, EngineHold, InitialFinal, Session};

/// Where the peer whose link comes up late listens.
const LATE_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);
/// The interval between two declarations told to a new link.
const INTERVAL_MS: u64 = 10;
/// How long a blocking message waits for its link's room in all: less than a hundred subscribers
/// take to be told.
const CLOSE_WAIT_US: u64 = 500_000;
/// How long a droppable one does: less than three subscribers take to be told.
const DROP_WAIT_US: u64 = 20_000;
/// What a wait may end late by: a look or two of the send at its links.
const LOOK_US: u64 = 2_000;
/// The queryable whose answer is longer than a batch.
const HISTORY: &str = "demo/history";
const LIVE: &str = "demo/live";
/// A payload of some batches, short enough for a stand-in to rejoin, and longer than the session
/// holds of an answer its link has no room for.
const LONG: usize = 3_000;
/// The payload of a put that waits for the end of the declarations: one of [`LONG`] bytes is kept for
/// it where the build keeps any (`Session::keep_put`), and this one is longer than a link's store.
const WAITS: usize = if cfg!(wz_keeps_puts) { 70_000 } else { LONG };

// The puts kept for the end.
#[cfg(wz_keeps_puts)]
mod kept;

/// A payload of `len` bytes, each told from its neighbours.
fn payload(len: usize) -> Vec<u8> {
    (0..len).map(|at| (at % 251) as u8).collect()
}

/// What a session declared and who listens as the late peer's link comes up.
struct Scene {
    subscribers: usize,
    /// The interval between two declarations told to a new link.
    interval_ms: u64,
    /// The late peer is the session's only one: no link takes what its link does not.
    alone: bool,
    /// Whether the caller of a message dropped for want of room is told.
    held_drop: HeldDrop,
    /// How long a droppable message waits for its link's room.
    drop_wait_us: u64,
    /// Whether a link that took nothing of a blocking message for its whole wait stands.
    expiry_keeps: bool,
    /// The late peer is a client that asks for nothing, and how many subscribers more the session
    /// declares once its first declaration was told, amid those of the link's coming up, its link
    /// taking no more until it is given room: the client is told them ahead of the end all the same.
    #[cfg(feature = "interest-answer")]
    unasked: Option<usize>,
}

/// [`Scene`] of `subscribers` subscribers at the pace of the tests, beside a peer told whole.
fn scene(subscribers: usize) -> Scene {
    Scene {
        subscribers,
        interval_ms: INTERVAL_MS,
        alone: false,
        held_drop: HeldDrop::WaitThenTell,
        drop_wait_us: DROP_WAIT_US,
        expiry_keeps: true,
        #[cfg(feature = "interest-answer")]
        unasked: None,
    }
}

/// A session that holds a queryable and a scene's subscribers, told to one peer whole and to a
/// second at one declaration a turn, the first of them told.
struct Late<L: CoopLinks + 'static> {
    sim: Sim,
    told: Option<Rc<StandIn>>,
    late: Rc<StandIn>,
    /// The place of the late peer's face among the session's.
    #[cfg(feature = "link-facts")]
    late_place: usize,
    engine: EngineHold<Session<L, SetClock>>,
    /// How many declarations the late peer is told before the end.
    declared: usize,
}

/// [`Late`] over streams.
fn late(seed: u64, scene: Scene) -> Late<SimIpLinks> {
    Late::over("tcp", seed, scene, |sim, config| sim.open_ip(config))
}

impl<L: CoopLinks + 'static> Late<L> {
    /// The scene over the links of `scheme`, the session's as `open` opens it.
    fn over(
        scheme: &str,
        seed: u64,
        scene: Scene,
        open: impl FnOnce(&Sim, Stated) -> EngineHold<Session<L, SetClock>>,
    ) -> Self {
        let Scene {
            subscribers,
            interval_ms,
            alone,
            held_drop,
            drop_wait_us,
            expiry_keeps,
            #[cfg(feature = "interest-answer")]
            unasked,
        } = scene;
        #[cfg(not(feature = "interest-answer"))]
        let unasked = None::<usize>;
        let sim = Sim::new(seed);
        let peer = |at, zid| {
            let peer = match unasked {
                Some(_) if at == LATE_AT => WhatAmI::Client,
                _ => WhatAmI::Peer,
            };
            if scheme == "udp" {
                sim.stand_in_announcing(at, zid, peer, CatchAll::Held)
            } else {
                sim.tcp_stand_in_announcing(at, zid, peer, CatchAll::Held)
            }
        };
        let told = (!alone).then(|| Rc::new(peer(STAND_IN_AT, ROUTER_ZID)));
        let late = Rc::new(peer(LATE_AT, 0xc9));
        let config = {
            let config = client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    initial_final: InitialFinal::EVERY_PEER_LINK,
                    redial_ms: NonZeroU64::new(50),
                    // A lane holds one batch, as a link of the arena does whatever its queue says, so
                    // a link its peer takes nothing from has no room where it has lanes of its own
                    // (`link-pipeline`) too.
                    tx_queue: TxQueueConf {
                        sizes: [1; Priority::NUM],
                        wait_before_drop_us: drop_wait_us,
                        wait_before_close_us: CLOSE_WAIT_US,
                        expiry_keeps_session: expiry_keeps,
                        batching: false,
                        held_drop,
                        ..TxQueueConf::pico_of_snapshot(
                            &SessionPolicy::defaults(),
                            &wz_session_core::limits::SessionLimits::BUILD,
                        )
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xbd),
                    ..asks
                });
            if alone {
                config.listen(vec![format!("{scheme}/{SESSION_HOST}:0")])
            } else {
                config.dial(vec![format!("{scheme}/{STAND_IN_AT}")])
            }
        };
        let engine = open(&sim, config);
        declare(&engine, HISTORY, |engine, query, row| {
            for payload in [vec![b'h'; LONG], b"after".to_vec()] {
                reply_own(engine, query, row, &payload).expect("an answer taken, sent or held");
            }
        });
        // A turn of the late client's between its first declaration and the end.
        if unasked.is_some() {
            declare(&engine, "demo/second", |_, _, _| {});
        }
        let subscribe = |engine: &Session<L, SetClock>, n: usize| {
            let _ = engine
                .declare_entity_on_wire(
                    &format!("demo/s/{n}"),
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("a session with ids left declares");
        };
        (0..subscribers).for_each(|n| subscribe(&engine, n));
        sim.rest(&engine);
        engine
            .set_replay_pacing(ReplayPacing::new(1, interval_ms))
            .expect("CONTROL: a test build reaches a pace");
        sim.record_writes_from(SESSION_HOST);
        engine
            .attach_face(&format!("{scheme}/{LATE_AT}"))
            .expect("the late peer is dialled");
        sim.steps_until(&engine, 0, "the first declaration", || {
            late.seen(|seen| seen.declares) == 1
        });
        assert_eq!(late.seen(|seen| seen.initial_finals.len()), 0, "CONTROL");
        if let Some(unasked) = unasked {
            sim.withhold_room(LATE_AT);
            (subscribers..subscribers + unasked).for_each(|n| subscribe(&engine, n));
        }
        Self {
            sim,
            told,
            late,
            #[cfg(feature = "link-facts")]
            late_place: usize::from(!alone),
            engine,
            declared: subscribers + 1 + unasked.map_or(0, |unasked| unasked + 1),
        }
    }

    /// A put of `payload` that reaches the peers alone, whose sleeps between two looks spend the
    /// world's clock.
    fn put(&self, payload: &[u8], congestion: CongestionControl) -> Result<usize, FanoutError> {
        self.sim.spend_idle_waits();
        self.engine.publish_on_wire_all(
            LIVE,
            &WireKey::literal(),
            payload,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion),
        )
    }

    /// The world's clock at the first wait of the session's in which the peer told whole had heard
    /// `samples` puts, once there was one.
    fn told_at(&self, samples: usize) -> Rc<Cell<Option<u64>>> {
        let at = Rc::new(Cell::new(None));
        if let Some(told) = &self.told {
            let (told, clock, heard_at) = (told.clone(), self.sim.clock(), at.clone());
            self.sim.beside_idle_wait(
                move || told.seen(|seen| seen.samples.len()) >= samples,
                move || heard_at.set(Some(clock.now_us())),
            );
        }
        at
    }

    /// How many messages the session counts lost on the late link.
    #[cfg(feature = "link-facts")]
    fn lost(&self) -> Option<u64> {
        let (_, _, facts) = self.engine.face_link_facts_at(self.late_place)?;
        facts.messages_lost_this_life
    }

    /// Whether the late peer was told the end.
    fn ended(&self) -> bool {
        self.late.seen(|seen| seen.initial_finals.len()) == 1
    }

    /// The scene once the late peer was told whole and the link of the other, the one the session
    /// dials again, was lost and came back: that peer is the late one now, `declared` declarations
    /// told over its new link before the end, the first of them told.
    fn returned(self, seed: u64, declared: usize) -> Self {
        let world = self.link_back(declared);
        assert!(
            world.late.seen(|seen| seen.initial_finals.is_empty()),
            "CONTROL: seed {seed:#x}"
        );
        world
    }

    /// [`Self::returned`] at any pace: a peer told at once was told the end by then too.
    fn link_back(self, declared: usize) -> Self {
        let Self {
            sim,
            told,
            late,
            engine,
            ..
        } = self;
        sim.end_stream_at(STAND_IN_AT);
        drop(told);
        sim.steps_with_time(&engine, 1, "the dialled link to be lost", || {
            engine.faces_up() == 1
        });
        let back =
            sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::Held);
        sim.steps_with_time(&engine, 1, "the first declaration again", || {
            back.seen(|seen| seen.declares) >= 1
        });
        Self {
            sim,
            told: Some(late),
            late: Rc::new(back),
            #[cfg(feature = "link-facts")]
            late_place: 0,
            engine,
            declared,
        }
    }

    /// Step the session until the late peer was told the end, the clock moving.
    fn to_the_end(&self) {
        let what = "the end of the declarations";
        self.sim
            .steps_with_time(&self.engine, 1, what, || self.ended());
        self.sim.rest(&self.engine);
    }

    /// What each batch on the late link was, in the order they left: a fragment, or a frame and
    /// whether the end of the declarations closes it.
    fn batches(&self) -> Vec<Batch> {
        let streams = self.sim.recorded_writes();
        let late = streams.last().expect("the late link's stream");
        let kind = |batch: &[u8]| {
            if is_fragment(batch) {
                Batch::Fragment
            } else if batch.last() == Some(&D_FINAL) {
                Batch::End
            } else {
                Batch::Frame
            }
        };
        framed(late).into_iter().map(kind).collect()
    }

    /// The late peer ends its link on a fragment that came before the end of the declarations, as a
    /// peer that waits for that end may; one that got the end first keeps it.
    fn judged(&self) {
        let batches = self.batches();
        let early = |batch: &Batch| *batch != Batch::End;
        if batches
            .iter()
            .take_while(|batch| early(batch))
            .any(|batch| *batch == Batch::Fragment)
        {
            self.late.send(Command::Close);
        }
        self.sim.rest(&self.engine);
        assert_eq!(
            self.engine.faces_up(),
            1 + usize::from(self.told.is_some()),
            "a fragment left before the end: {batches:?}"
        );
        assert!(!SessionDrive::is_closed(&*self.engine));
    }

    /// The answers the late peer was sent, in their order.
    fn answers(&self) -> Vec<&'static str> {
        self.late.seen(|seen| seen.answers.clone())
    }

    /// Whether the late peer's link carried `payload` whole as `late` says, and the other peer's,
    /// where there is one, as `told` says: what is read of one longer than a stand-in rejoins.
    fn carries(&self, payload: &[u8], late: bool, told: bool) -> bool {
        let streams = self.sim.recorded_writes();
        let whole =
            |stream: &Vec<u8>, whole: bool| (carried(stream, payload) == payload.len()) == whole;
        let mut newest = streams.iter().rev();
        newest.next().is_some_and(|stream| whole(stream, late))
            && (self.told.is_none() || newest.next().is_some_and(|stream| whole(stream, told)))
    }

    /// Whether what the late peer heard of the program's puts is `late`, and the other peer, where
    /// there is one, `told`, each in its order.
    fn heard(&self, late: &[Vec<u8>], told: &[Vec<u8>]) -> bool {
        let heard = |peer: &StandIn, puts: &[Vec<u8>]| {
            peer.seen(|seen| {
                let live = seen.samples.iter().filter(|(key, _)| key == LIVE);
                live.map(|(_, payload)| payload).eq(puts)
            })
        };
        heard(&self.late, late) && self.told.as_ref().is_none_or(|peer| heard(peer, told))
    }
}

/// The batches a stream carried, each behind its length.
fn framed(mut left: &[u8]) -> Vec<&[u8]> {
    let mut batches = Vec::new();
    while let [low, high, rest @ ..] = left {
        let (batch, rest) = rest.split_at(usize::from(u16::from_le_bytes([*low, *high])));
        batches.push(batch);
        left = rest;
    }
    batches
}

/// How much of `payload`, from its first byte on and in its order, the fragments a stream carried
/// hold.
fn carried(stream: &[u8], payload: &[u8]) -> usize {
    let mut at = 0;
    for batch in framed(stream)
        .into_iter()
        .filter(|batch| is_fragment(batch))
    {
        let part = (1..batch.len()).find(|&from| payload[at..].starts_with(&batch[from..]));
        at += part.map_or(0, |from| batch.len() - from);
    }
    at
}

/// Give the streams to the late peer, whose room is withheld, room for one write at each look of the
/// session's until `late` was told the end, and keep in `given_at` when it was last given.
fn room_until_the_end(late: Rc<StandIn>, clock: SetClock, given_at: Rc<Cell<u64>>) {
    beside_a_later_idle_wait(
        || true,
        move || {
            if late.seen(|seen| seen.initial_finals.is_empty()) {
                room_for_one_write(LATE_AT);
                given_at.set(clock.now_us());
                room_until_the_end(late, clock, given_at);
            }
        },
    );
}

/// The header of a `DeclareFinal`, the last byte of the message, which nothing follows.
const D_FINAL: u8 = 0x1a;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Batch {
    Fragment,
    Frame,
    End,
}

/// A question asked amid the declarations whose answer is longer than a batch is answered behind
/// their end, whole and in the order the answers were made, and the peer keeps the link. The
/// CONTROLS are that the end did not leave before the question was read, and that the answer was a
/// chain. Turned red by a question handed to its queryable while its link owes the end
/// (`DirectSink::requests_wait`), whose answer goes before it in fragments, or finds no room and is
/// lost.
#[test]
fn a_long_answer_waits_for_the_end_of_the_declarations() {
    each_seed(|seed| {
        let world = late(seed, scene(15));
        world.late.send(Command::Query(7, HISTORY));
        world.sim.rest(&world.engine);
        assert!(!world.ended(), "CONTROL: asked amid the declarations");
        assert_eq!(world.answers(), [""; 0], "seed {seed:#x}: before the end");
        world.to_the_end();
        world.judged();
        let answers = ["reply", "reply", "final"];
        assert_eq!(world.answers(), answers, "seed {seed:#x}");
        let batches = world.batches();
        assert!(
            batches.contains(&Batch::Fragment),
            "CONTROL: seed {seed:#x}: the answer was a chain: {batches:?}"
        );
        assert_eq!(
            world.late.seen(|seen| seen.initial_finals.clone()),
            [world.declared + 1],
            "seed {seed:#x}: the end once, behind the last declaration"
        );
    });
}

/// A read that keeps questions for the end asks its links for nothing at once: it waits, as it does
/// for its next turn, whether it reads on or stopped past a batch of them, and each question is
/// answered with no time past the end. The CONTROL is that the read stopped only past more than one
/// question. Turned red by a read that comes back at once for what it keeps
/// (`Session::debts_left`), or by one no one wakes for it as the end leaves
/// (`Session::note_owing`).
#[test]
fn a_read_that_keeps_questions_for_the_end_waits_for_its_next_turn() {
    /// More questions than any batch of the build holds.
    const MOST: u32 = 8192;
    each_seed(|seed| {
        for stops in [false, true] {
            let world = late(seed, scene(2));
            world.late.send(Command::Query(1, HISTORY));
            world.sim.rest(&world.engine);
            let mut asked = 1;
            while stops && !world.engine.reads_stopped_for_room() {
                assert!(asked < MOST, "the read stops past a batch");
                asked += 1;
                world.late.send(Command::Query(asked, "demo/no/queryable"));
                world.sim.rest(&world.engine);
            }
            assert!(!stops || asked > 2, "CONTROL: seed {seed:#x}: {asked}");
            assert!(!world.ended(), "CONTROL: held amid the declarations");
            let _ = world.sim.take_waits();
            SessionDrive::step_once(&*world.engine, 5).expect("a session steps");
            let waits = world.sim.take_waits();
            assert!(
                waits.iter().all(|&bound_us| bound_us > 0),
                "seed {seed:#x}: a wait that ends at once: {waits:?}"
            );
            world.to_the_end();
            let mut answers = vec!["reply", "reply"];
            answers.resize(2 + asked as usize, "final");
            assert_eq!(
                world.answers(),
                answers,
                "seed {seed:#x}: with no time past"
            );
            assert_eq!(world.engine.queries_refused(), 0, "seed {seed:#x}");
            world.judged();
        }
    });
}

/// A put a peer sends behind a question that waits for the end of the declarations is heard after the
/// question, as it was sent. The CONTROL is that both came before the end. Turned red by a put handed
/// as it is read (`EventSink::stands_behind`).
#[test]
fn a_put_behind_a_question_that_waits_for_the_end_is_heard_after_it() {
    const FIRST: &str = "demo/first";
    each_seed(|seed| {
        let world = late(seed, scene(15));
        let heard: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>> = Default::default();
        let into = heard.clone();
        declare(&world.engine, FIRST, move |_, _, _| {
            into.lock().unwrap().push("question");
        });
        let into = heard.clone();
        let _ = world
            .engine
            .declare_entity_on_wire(
                LIVE,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Remote,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        into.lock().unwrap().push("put");
                    }),
                ),
            )
            .expect("a session with ids left declares");
        world.late.send(Command::Query(7, FIRST));
        world.late.send(Command::Push(LIVE, b"behind"));
        world.sim.rest(&world.engine);
        assert!(!world.ended(), "CONTROL: both amid the declarations");
        let before = heard.lock().unwrap().clone();
        assert_eq!(before, [""; 0], "seed {seed:#x}: before the end");
        world.to_the_end();
        let in_order = ["question", "put"];
        assert_eq!(*heard.lock().unwrap(), in_order, "seed {seed:#x}");
        assert_eq!(world.engine.queries_refused(), 0, "seed {seed:#x}");
    });
}

/// Over datagrams, whose session keeps no question, the read goes on amid the declarations, and a
/// question is left in its datagram until their end left, then answered whole. The CONTROL is that
/// the datagram behind it waits at the socket. Turned red by a read that stops with nothing asked
/// (`Session::reads_stop_for_room`), which would leave the peer's declarations to a full socket, or
/// by a question handed before the end (`DirectSink::leaves_request`).
#[test]
fn a_question_over_datagrams_waits_in_its_datagram_for_the_end() {
    each_seed(|seed| {
        let world = Late::over("udp", seed, scene(4), |sim, config| sim.open(config));
        world.late.send(Command::DeclareSubscriber(41, "demo/late"));
        world.sim.rest(&world.engine);
        let waiting = || world.sim.waiting_for_the_session();
        assert_eq!(waiting(), 0, "seed {seed:#x}: read amid the declarations");
        world.late.send(Command::Query(7, HISTORY));
        world.sim.rest(&world.engine);
        world.late.send(Command::Query(8, HISTORY));
        let mut steps = 0;
        let what = "steps with the read stopped";
        world.sim.steps_until(&world.engine, 0, what, || {
            steps += 1;
            steps > 20
        });
        assert!(!world.ended(), "CONTROL: asked amid the declarations");
        assert!(waiting() > 0, "CONTROL: seed {seed:#x}: the read stopped");
        assert_eq!(world.answers(), [""; 0], "seed {seed:#x}: before the end");
        world.to_the_end();
        let answers = ["reply", "reply", "final", "reply", "reply", "final"];
        assert_eq!(world.answers(), answers, "seed {seed:#x}");
        assert_eq!(world.engine.queries_refused(), 0, "seed {seed:#x}");
    });
}

/// A blocking put longer than a batch, made with no read beside it, waits until the declarations
/// ended, telling them itself in their turns, and then goes whole to the late peer, however long past
/// its own wait the declarations take; the other peer's
/// link, told long since, takes it at once, and the next put of the same key goes behind it. So it
/// does with a question asked before it, which is answered after the end too. No link counts it lost.
/// The CONTROL is that most of the scenes take longer to tell than the put's own wait. Turned red by
/// a put whose wait counts the time the declarations take (`Session::tells_on`), by one answered as
/// sent and lost, by one that sleeps with no one to end what it waits for
/// (`Session::passes_until_room`), by one that waits on both links, or by a fragment before the end.
#[test]
fn a_long_put_goes_whole_behind_the_end_however_long_it_takes() {
    each_seed(|seed| {
        // The last two take as long as three hundred subscribers do, which a build's table may not hold.
        let congestion = CongestionControl::Block;
        for (subscribers, interval_ms, asks, len) in [
            (2, INTERVAL_MS, false, WAITS),
            (15, INTERVAL_MS, true, WAITS),
            (16, INTERVAL_MS, false, WAITS),
            (30, INTERVAL_MS, false, 100_000),
            (100, 3 * INTERVAL_MS, false, WAITS),
            (100, 3 * INTERVAL_MS, false, 100_000),
        ] {
            let case = format!("seed {seed:#x}: {subscribers}, {len} B");
            let world = late(
                seed,
                Scene {
                    interval_ms,
                    ..scene(subscribers)
                },
            );
            if asks {
                world.late.send(Command::Query(7, HISTORY));
                world.sim.rest(&world.engine);
            }
            let started = world.sim.clock().now_us();
            let told_at = world.told_at(1);
            let long = payload(len);
            assert_eq!(world.put(&long, congestion), Ok(0), "{case}");
            let took_us = world.sim.clock().now_us() - started;
            let paced_us = (world.declared as u64 - 1) * interval_ms * 1_000;
            assert!(
                (paced_us - interval_ms * 1_000..paced_us + 2 * interval_ms * 1_000)
                    .contains(&took_us),
                "{case}: {took_us} us of {paced_us}"
            );
            let told_us = told_at.get().map(|at| at - started);
            assert!(
                len > LONG || told_us.is_some_and(|us| us <= INTERVAL_MS * 1_000),
                "{case}: the peer told whole hears it at once: {told_us:?}"
            );
            assert_eq!(world.put(b"next", congestion), Ok(0), "{case}");
            world.sim.rest(&world.engine);
            world.judged();
            for stream in &world.sim.recorded_writes() {
                assert_eq!(carried(stream, &long), len, "{case}: whole");
            }
            // A stand-in rejoins no message past its build's bound.
            let mut puts = vec![b"next".to_vec()];
            if len == LONG {
                puts.insert(0, long);
            }
            assert!(world.heard(&puts, &puts), "{case}");
            let answers: &[&str] = if asks {
                &["reply", "reply", "final"]
            } else {
                &[]
            };
            assert_eq!(world.answers(), answers, "{case}");
            #[cfg(feature = "link-facts")]
            assert_eq!(world.lost(), Some(0), "{case}");
        }
    });
}

/// Past the end a long blocking put waits its own wait for the link's room and no longer, counted
/// from the end: it is refused then, whatever another link took, and lost on the link, once, where
/// another took it and not where none did, as it is its caller's still. The late peer hears nothing of
/// it and the links stand. The CONTROL is that the end left. Turned red by a wait that begins before
/// the end, by one with no end past it, by a loss no link counts, or by one counted of a put its caller
/// keeps.
#[test]
fn a_long_blocking_put_waits_its_own_wait_for_room_past_the_end() {
    each_seed(|seed| {
        for alone in [false, true] {
            let case = format!("seed {seed:#x}: alone {alone}");
            let world = late(seed, Scene { alone, ..scene(80) });
            let given_at = Rc::new(Cell::new(0));
            world.sim.withhold_room(LATE_AT);
            room_until_the_end(world.late.clone(), world.sim.clock(), given_at.clone());
            // The end is handed to the link in the last declaration's turn, whose room that
            // declaration takes: a write more carries it.
            let ends_us = (world.declared as u64 - 1) * INTERVAL_MS * 1_000;
            let started = world.sim.clock().now_us();
            let after_us = INTERVAL_MS * 1_000 / 2;
            world
                .sim
                .room_for_one_write_at(LATE_AT, started + ends_us + after_us);
            let long = payload(WAITS);
            let answer = world.put(&long, CongestionControl::Block);
            let now_us = world.sim.clock().now_us();
            assert!(answer.is_err(), "{case}: {answer:?}");
            assert!(
                world.batches().contains(&Batch::End),
                "CONTROL: {case}: {} batches at {now_us}, given {}",
                world.batches().len(),
                given_at.get()
            );
            // The end left within a turn of the last room given.
            let past_us = now_us - given_at.get();
            // The rest of a peer is found begun a part of the wait late (`RESTS_READ`).
            let late_us = if cfg!(wz_peer_progress) {
                CLOSE_WAIT_US / 8
            } else {
                0
            };
            let most_us = CLOSE_WAIT_US + INTERVAL_MS * 1_000 + 2_000 + late_us;
            assert!(
                (CLOSE_WAIT_US - 2_000..=most_us).contains(&past_us),
                "{case}: {past_us} us past the end"
            );
            #[cfg(feature = "link-facts")]
            assert_eq!(world.lost(), Some(u64::from(!alone)), "{case}");
            world.sim.give_room(LATE_AT);
            world.sim.rest(&world.engine);
            world.judged();
            assert!(world.carries(&long, false, true), "{case}");
        }
    });
}

/// So a blocking one goes to a peer whose link was lost and came back, told again what it heard
/// before and what was declared since, queryables as subscribers: whole behind the end of the new
/// link, however long past the put's own wait. The CONTROL is that length.
/// Turned red by a wait that reads the first coming up of a link alone.
#[test]
fn a_long_put_goes_whole_behind_the_end_of_a_link_that_came_back() {
    const QUERYABLES: usize = 90;
    each_seed(|seed| {
        let case = format!("seed {seed:#x}");
        let world = late(seed, scene(2));
        world.to_the_end();
        for n in 0..QUERYABLES {
            declare(&world.engine, &format!("demo/q/{n}"), |_, _, _| {});
        }
        world.sim.rest(&world.engine);
        let declared = world.declared + QUERYABLES;
        let world = world.returned(seed, declared);
        let started = world.sim.clock().now_us();
        let long = payload(WAITS);
        assert_eq!(world.put(&long, CongestionControl::Block), Ok(0), "{case}");
        let took_us = world.sim.clock().now_us() - started;
        assert!(took_us > CLOSE_WAIT_US, "CONTROL: {case}: {took_us} us");
        world.sim.rest(&world.engine);
        world.judged();
        assert!(world.carries(&long, true, true), "{case}");
        #[cfg(feature = "link-facts")]
        assert_eq!(world.lost(), Some(0), "{case}");
    });
}

/// What holds a long put back from a peer whose link came back is the pace the declarations are told
/// at and nothing else: the caller of a blocking one stands for the turns left, a hundred at an
/// interval of 10 ms as at one of 1 ms, that of one that may be dropped for the put's own wait and no
/// longer, after which it is dropped on that link alone, but for one longer than any store of a build
/// that keeps puts for the end, whose wait counts from there, and neither for any time where they are
/// told at once. Turned red by a droppable put whose wait begins anew with each declaration told
/// (`SendWait::waits_out_declarations`), by a put that waits for more than the end
/// (`Session::rest_a_look`), by one no store keeps dropped amid the turns
/// (`SendWait::outlasts_declarations`), or by one that waits where nothing is paced.
#[test]
fn a_long_put_stands_for_the_turns_left_or_for_the_wait_of_a_drop() {
    const QUERYABLES: usize = 97;
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            for interval_ms in [Some(INTERVAL_MS), Some(1), None] {
                let case = format!("seed {seed:#x}: {congestion:?}, {interval_ms:?} ms");
                let world = late(seed, scene(2));
                world.to_the_end();
                for n in 0..QUERYABLES {
                    declare(&world.engine, &format!("demo/q/{n}"), |_, _, _| {});
                }
                world.sim.rest(&world.engine);
                world
                    .engine
                    .set_replay_pacing(interval_ms.and_then(|ms| ReplayPacing::new(1, ms)))
                    .expect("CONTROL: a test build reaches a pace");
                let declared = world.declared + QUERYABLES;
                let world = world.link_back(declared);
                let started = world.sim.clock().now_us();
                let long = payload(WAITS);
                assert_eq!(world.put(&long, congestion), Ok(0), "{case}");
                let took_us = world.sim.clock().now_us() - started;
                let turns_us = interval_ms.map_or(0, |ms| (declared as u64 - 1) * ms * 1_000);
                // One no store keeps waits its own wait from the end.
                let dropped = cfg!(not(wz_keeps_puts))
                    && congestion == CongestionControl::Drop
                    && turns_us > DROP_WAIT_US;
                let (least_us, most_us) = if dropped {
                    (DROP_WAIT_US, DROP_WAIT_US + LOOK_US)
                } else {
                    // The first turn is seen once it crossed the link, some steps after it was told.
                    let past_us = interval_ms.map_or(0, |ms| ms * 1_000 + LOOK_US);
                    (turns_us.saturating_sub(10_000), turns_us + past_us)
                };
                assert!(
                    (least_us..=most_us).contains(&took_us),
                    "{case}: {took_us} us for {turns_us} us of turns"
                );
                world.to_the_end();
                world.judged();
                assert!(world.carries(&long, !dropped, true), "{case}");
                #[cfg(feature = "link-facts")]
                assert_eq!(world.lost(), Some(u64::from(dropped)), "{case}");
            }
        }
    });
}

/// A long put that may be dropped waits its own wait amid the declarations and no longer, though the
/// link takes each of them: it is dropped then on that link alone, which counts it lost once, and
/// reaches the peer told whole at once; it goes on as sent, whether another link took it or not and
/// whatever its profile tells. With no wait stated it stands for no time, and one whose wait the end comes within
/// goes whole behind it, as every one does where the link keeps it for the end. The link stands, its
/// declarations go on in their turns, and a put after the end reaches both. Turned red by a wait that begins anew with each declaration told
/// (`SendWait::waits_out_declarations`), by a drop on every link, by one told to a peer's caller
/// (`Session::past_its_drop`), or by a loss no link counts.
#[test]
fn a_long_put_that_may_be_dropped_waits_its_own_wait_amid_the_declarations() {
    each_seed(|seed| {
        for held_drop in [HeldDrop::WaitThenTell, HeldDrop::WaitForRoom] {
            for alone in [false, true] {
                for (subscribers, drop_wait_us) in [(80, DROP_WAIT_US), (80, 0), (1, DROP_WAIT_US)]
                {
                    let case = format!(
                        "seed {seed:#x}: {held_drop:?}, alone {alone}, {subscribers}, \
                         {drop_wait_us} us"
                    );
                    let world = late(
                        seed,
                        Scene {
                            alone,
                            held_drop,
                            drop_wait_us,
                            ..scene(subscribers)
                        },
                    );
                    // One the link's store keeps waits for nothing.
                    let kept = cfg!(wz_keeps_puts);
                    let dropped = subscribers > 1 && !kept;
                    let started = world.sim.clock().now_us();
                    let told_at = world.told_at(1);
                    let long = payload(LONG);
                    let answer = world.put(&long, CongestionControl::Drop);
                    let took_us = world.sim.clock().now_us() - started;
                    let tells = dropped
                        && alone
                        && held_drop == HeldDrop::WaitThenTell
                        && cfg!(not(wz_peer_puts_go_on));
                    assert_eq!(answer.is_err(), tells, "{case}: {answer:?}");
                    if dropped {
                        let most_us = match drop_wait_us {
                            0 => 0,
                            wait_us => wait_us + LOOK_US,
                        };
                        assert!(
                            (drop_wait_us..=most_us).contains(&took_us),
                            "{case}: {took_us} us"
                        );
                        assert!(!world.ended(), "CONTROL: {case}: amid the declarations");
                    } else if kept {
                        assert_eq!(took_us, 0, "{case}");
                    } else {
                        assert!(took_us < drop_wait_us, "{case}: {took_us} us");
                    }
                    if !alone && !kept && drop_wait_us != 0 {
                        let told_us = told_at.get().map(|at| at - started);
                        assert!(
                            told_us.is_some_and(|us| us <= INTERVAL_MS * 1_000),
                            "{case}: the peer told whole hears it at once: {told_us:?}"
                        );
                    }
                    #[cfg(feature = "link-facts")]
                    assert_eq!(world.lost(), Some(u64::from(dropped)), "{case}");
                    world.to_the_end();
                    let next = b"next".to_vec();
                    assert_eq!(world.put(&next, CongestionControl::Drop), Ok(0), "{case}");
                    world.sim.rest(&world.engine);
                    world.judged();
                    let told = [long, next];
                    let late = if dropped { &told[1..] } else { &told[..] };
                    assert!(world.heard(late, &told), "{case}");
                }
            }
        }
    });
}

/// A blocking put waits for the end of declarations told further apart than its own wait, and its
/// link stands, though the session's rule is to end a link that takes nothing of a blocking message
/// for that long: each declaration is taken, and what comes between two is the session's own pace.
/// Turned red by a wait that counts the time between two turns (`Session::tells_on`).
#[test]
fn a_long_blocking_put_outlasts_turns_further_apart_than_its_own_wait() {
    /// More than [`CLOSE_WAIT_US`].
    const APART_MS: u64 = 800;
    each_seed(|seed| {
        let world = late(
            seed,
            Scene {
                interval_ms: APART_MS,
                expiry_keeps: false,
                ..scene(4)
            },
        );
        let started = world.sim.clock().now_us();
        let long = payload(WAITS);
        let answer = world.put(&long, CongestionControl::Block);
        assert_eq!(answer, Ok(0), "seed {seed:#x}");
        let took_us = world.sim.clock().now_us() - started;
        let turns_us = (world.declared as u64 - 1) * APART_MS * 1_000;
        assert!(
            (turns_us - 10_000..=turns_us + INTERVAL_MS * 1_000).contains(&took_us),
            "seed {seed:#x}: {took_us} us of {turns_us}"
        );
        world.sim.rest(&world.engine);
        world.judged();
        assert!(world.carries(&long, true, true), "seed {seed:#x}");
        #[cfg(feature = "link-facts")]
        assert_eq!(world.lost(), Some(0), "seed {seed:#x}");
    });
}

/// A blocking put goes whole behind the end to a peer that takes the declarations slower than they
/// are told, a write at a time, for longer than the put's own wait in all and less between two. The
/// CONTROL is that length. Turned red by a wait that sees neither the declaration told since it began
/// (`Session::tells_on`) nor that the peer took it (`PeerProgress::stands_at`): either one alone
/// begins the wait anew.
#[test]
fn a_long_blocking_put_waits_for_a_peer_that_takes_the_declarations_slowly() {
    /// Four turns of the replay: three find no room.
    const TAKES_EVERY_US: u64 = 4 * INTERVAL_MS * 1_000;
    each_seed(|seed| {
        let world = late(seed, scene(20));
        let started = world.sim.clock().now_us();
        world.sim.withhold_room(LATE_AT);
        let writes = world.declared as u64;
        for write in 1..=writes {
            let at_us = started + write * TAKES_EVERY_US;
            world.sim.room_for_one_write_at(LATE_AT, at_us);
        }
        world
            .sim
            .room_again_at(LATE_AT, started + (writes + 1) * TAKES_EVERY_US);
        let long = payload(WAITS);
        let answer = world.put(&long, CongestionControl::Block);
        assert_eq!(answer, Ok(0), "seed {seed:#x}");
        let took_us = world.sim.clock().now_us() - started;
        assert!(
            took_us > CLOSE_WAIT_US,
            "CONTROL: seed {seed:#x}: {took_us}"
        );
        world.sim.rest(&world.engine);
        world.judged();
        assert!(world.carries(&long, true, true), "seed {seed:#x}");
    });
}

/// So it waits where a read beside it told the late peer a declaration, and at its next turn found no
/// room, between two looks of the wait: the one told begins the put's wait anew, though the link
/// takes none by the time it is looked at, and the put goes whole once the rest of them left. The
/// CONTROLS are that the peer was told one beside the wait and that the room came back past the put's
/// own wait. The put is made a second into the world's clock, where its milliseconds are told from
/// its microseconds. Turned red by a wait that sees neither the declaration told since it began
/// (`Session::tells_on`) nor that the peer took it (`PeerProgress::stands_at`): either one alone
/// begins the wait anew.
#[cfg(feature = "threads")]
#[test]
fn a_long_blocking_put_waits_anew_from_a_declaration_a_read_told_beside_it() {
    const TOLD_US: u64 = CLOSE_WAIT_US - 100_000;
    const ROOM_AGAIN_US: u64 = CLOSE_WAIT_US + 300_000;
    each_seed(|seed| {
        let world = late(seed, scene(20));
        world.sim.withhold_room(LATE_AT);
        world.sim.advance_ms(1_000);
        let started = world.sim.clock().now_us();
        let told = Rc::new(Cell::new(0));
        let (clock, engine) = (world.sim.clock(), world.engine.clone());
        let (late_peer, told_beside) = (world.late.clone(), told.clone());
        let looks_at = clock.clone();
        beside_a_later_idle_wait(
            move || looks_at.now_us() >= started + TOLD_US,
            move || {
                let before = late_peer.seen(|seen| seen.declares);
                room_for_one_write(LATE_AT);
                for _ in 0..2 {
                    clock.advance_ms(INTERVAL_MS);
                    SessionDrive::step_once(&*engine, 0).expect("the session stands");
                }
                // The peer reads at the world's next turn.
                beside_a_later_idle_wait(
                    || true,
                    move || told_beside.set(late_peer.seen(|seen| seen.declares) - before),
                );
            },
        );
        world.sim.room_again_at(LATE_AT, started + ROOM_AGAIN_US);
        let long = payload(WAITS);
        let answer = world.put(&long, CongestionControl::Block);
        assert_eq!(answer, Ok(0), "seed {seed:#x}");
        assert_eq!(told.get(), 1, "CONTROL: seed {seed:#x}");
        let took_us = world.sim.clock().now_us() - started;
        assert!(
            took_us >= ROOM_AGAIN_US,
            "CONTROL: seed {seed:#x}: {took_us} us"
        );
        world.sim.rest(&world.engine);
        world.judged();
        assert!(world.carries(&long, true, true), "seed {seed:#x}");
        #[cfg(feature = "link-facts")]
        assert_eq!(world.lost(), Some(0), "seed {seed:#x}");
    });
}

/// So it waits for a client told subscribers it asked nothing of, which take none of the turns the
/// declarations are paced by (`Itself::Unasked`): each one its link takes is a declaration taken.
/// The CONTROL is that the wait outlasts the put's own. Turned red by a wait that does not see that the
/// peer took one (`PeerProgress::stands_at`), which ends the put amid them.
#[cfg(feature = "interest-answer")]
#[test]
fn a_long_blocking_put_waits_for_a_client_that_takes_what_it_asked_nothing_of_slowly() {
    const TAKES_EVERY_US: u64 = 4 * INTERVAL_MS * 1_000;
    const UNASKED: usize = 20;
    each_seed(|seed| {
        let scene = Scene {
            unasked: Some(UNASKED),
            ..scene(0)
        };
        let world = Late::over("tcp", seed, scene, |sim, config| {
            let mut policy = crate::engine::resolve_policy(&config);
            policy
                .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
                .expect("a build carrying interest-answer admits it on");
            sim.open_ip_under(config, policy)
        });
        let started = world.sim.clock().now_us();
        let writes = world.declared as u64;
        for write in 1..=writes {
            let at_us = started + write * TAKES_EVERY_US;
            world.sim.room_for_one_write_at(LATE_AT, at_us);
        }
        world
            .sim
            .room_again_at(LATE_AT, started + (writes + 1) * TAKES_EVERY_US);
        let long = payload(WAITS);
        let answer = world.put(&long, CongestionControl::Block);
        assert_eq!(answer, Ok(0), "seed {seed:#x}");
        let took_us = world.sim.clock().now_us() - started;
        assert!(
            took_us > CLOSE_WAIT_US,
            "CONTROL: seed {seed:#x}: {took_us}"
        );
        world.sim.rest(&world.engine);
        assert_eq!(
            world.late.seen(|seen| seen.subscribers.len()),
            UNASKED,
            "CONTROL: seed {seed:#x}: each told"
        );
        world.judged();
        assert!(world.carries(&long, true, true), "seed {seed:#x}");
    });
}

/// A put that fits a frame goes amid the declarations, with no time passed, whichever its congestion
/// control. Turned red by a hold of every message of a link that owes the end.
#[test]
fn a_put_of_one_frame_goes_amid_the_declarations() {
    each_seed(|seed| {
        let world = late(seed, scene(15));
        let started = world.sim.clock().now_us();
        for (payload, congestion) in [
            (b"block".as_slice(), CongestionControl::Block),
            (b"drop", CongestionControl::Drop),
        ] {
            assert_eq!(world.put(payload, congestion), Ok(0), "seed {seed:#x}");
        }
        world.sim.rest(&world.engine);
        assert_eq!(world.sim.clock().now_us(), started, "seed {seed:#x}");
        assert!(!world.ended(), "CONTROL: seed {seed:#x}");
        let puts = [b"block".to_vec(), b"drop".to_vec()];
        assert!(world.heard(&puts, &puts), "seed {seed:#x}");
        world.to_the_end();
        world.judged();
    });
}

/// A long blocking put to a peer that takes no more of the declarations waits its own wait from
/// there and no longer, and is answered as one its link had no room for, or as one taken in part
/// where another link took it: the late peer hears nothing of it, and the links stand. Turned red by a wait that never ends where
/// the end does not leave (`Replay::stalled_since_ms`).
#[test]
fn a_long_blocking_put_ends_at_its_own_wait_where_the_declarations_stop() {
    each_seed(|seed| {
        for alone in [false, true] {
            let world = late(
                seed,
                Scene {
                    alone,
                    ..scene(100)
                },
            );
            let long = payload(WAITS);
            let started = world.sim.clock().now_us();
            world.sim.withhold_room(LATE_AT);
            let answer = world.put(&long, CongestionControl::Block);
            let took_us = world.sim.clock().now_us() - started;
            assert_eq!(
                answer == Err(FanoutError::TookInPart),
                !alone,
                "seed {seed:#x}, alone {alone}: {answer:?}"
            );
            assert!(answer.is_err(), "seed {seed:#x}, alone {alone}: {answer:?}");
            assert!(
                (CLOSE_WAIT_US..=CLOSE_WAIT_US + 3 * INTERVAL_MS * 1_000).contains(&took_us),
                "seed {seed:#x}: {took_us} us"
            );
            assert!(!world.ended(), "CONTROL: seed {seed:#x}");
            world.sim.give_room(LATE_AT);
            world.to_the_end();
            world.judged();
            assert!(world.carries(&long, false, true), "seed {seed:#x}");
        }
    });
}

/// With no thread to read beside it, a put that waits longer for the end than a peer's lease sends
/// the other peers their KeepAlives, one an interval and none later by more than a look of the wait,
/// and they keep their links. The CONTROL is that the wait outlasts the lease. Turned red by a wait that
/// says nothing to them or looks at them late (`Session::keep_in_wait`).
#[cfg(not(feature = "threads"))]
#[test]
fn a_put_that_waits_for_the_end_keeps_the_other_links_alive() {
    /// The lease of the test's sessions (`client_config`).
    const LEASE_MS: u64 = 10_000;
    each_seed(|seed| {
        let world = late(
            seed,
            Scene {
                interval_ms: 150,
                ..scene(100)
            },
        );
        let started = world.sim.clock().now_us();
        let long = payload(WAITS);
        assert_eq!(world.put(&long, CongestionControl::Block), Ok(0));
        let took_ms = (world.sim.clock().now_us() - started) / 1_000;
        assert!(took_ms > LEASE_MS, "CONTROL: {took_ms} ms");
        world.sim.keeps_alive(0, started, LEASE_MS, 0);
        world.sim.rest(&world.engine);
        world.judged();
        assert!(world.carries(&long, true, true), "seed {seed:#x}");
    });
}

/// A link its statement gives a shorter lease than the session's is spoken to by its own while a put
/// waits for the end of another link's declarations. The CONTROLS are that the wait outlasts that
/// lease, and that the session's own would have left the link silent past it. Turned red by a wait
/// that paces the KeepAlives by the session's lease (`Session::keep_in_wait`).
#[cfg(feature = "link-settings")]
#[test]
fn a_put_that_waits_for_the_end_keeps_a_link_of_a_shorter_lease() {
    use wz_session_core::link_settings::{LinkSettings, LinkStatements};
    use wz_session_core::session_init_params::KeepAliveConf;
    const LEASE_MS: u64 = 1_000;
    let session_ms = client_config().lease_ms;
    assert!(
        KeepAliveConf::PICO.interval_ms(session_ms) > LEASE_MS,
        "CONTROL: {session_ms} ms"
    );
    each_seed(|seed| {
        let slow = Scene {
            interval_ms: 40,
            ..scene(100)
        };
        let world = Late::over("tcp", seed, slow, |sim, config| {
            let mut statements = LinkStatements::new();
            statements
                .state(
                    &format!("tcp/{STAND_IN_AT}"),
                    LinkSettings::default().with_lease_ms(Some(LEASE_MS)),
                )
                .expect("a lease a link may state");
            sim.open_ip_stating(config, statements)
        });
        let started = world.sim.clock().now_us();
        let long = payload(WAITS);
        assert_eq!(world.put(&long, CongestionControl::Block), Ok(0));
        let took_ms = (world.sim.clock().now_us() - started) / 1_000;
        assert!(took_ms > 3 * LEASE_MS, "CONTROL: {took_ms} ms");
        world.sim.keeps_alive(0, started, LEASE_MS, 0);
        world.sim.rest(&world.engine);
        world.judged();
        assert!(world.carries(&long, true, true), "seed {seed:#x}");
    });
}
