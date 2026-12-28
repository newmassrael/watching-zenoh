// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a link still owed the end of its declarations (the `DeclareFinal` of the initial interest)
//! carries of a message longer than one batch: no fragment of it, until that end left. A peer may
//! end the link on a fragment that comes before the end, and asks again as it dials again, so one
//! such message would keep the two apart for as long as it is answered.
//!
//! The declarations are told at a pace (`declaration-sync-pacing`), so there is a time between the
//! first of them and the end. A put that fits a frame goes on meanwhile; a longer one waits as one
//! its link has no room for, on that link alone, and is answered as it ends: sent once it left,
//! dropped or refused where its wait ran out first. A question asked meanwhile is handed to its
//! queryable once the end left, as the length of an answer is not known before it is made.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list, on the test's
//! one thread, in the forms with threads and without them: a send that waits has no reader beside it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{FanoutError, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::fragment_pacing::is_fragment;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::queryable::{declare, reply_own};
use super::sim::{each_seed, SetClock, Sim, SimIpLinks, StandIn, SESSION_HOST, STAND_IN_AT};
use super::{client_config, config_zid, CatchAll, Command, Stated, ROUTER_ZID};
use crate::{CoopConfig, CoopLinks, EngineHold, InitialFinal, Session};

/// Where the peer whose link comes up late listens.
const LATE_AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7447);
/// The interval between two declarations told to a new link.
const INTERVAL_MS: u64 = 10;
/// How long a blocking message waits for its link's room in all.
const CLOSE_WAIT_US: u64 = 2_000_000;
/// How long a droppable one does: less than fifteen subscribers take to be told.
const DROP_WAIT_US: u64 = 20_000;
/// The queryable whose answer is longer than a batch.
const HISTORY: &str = "demo/history";
const LIVE: &str = "demo/live";
/// A payload of some batches, short enough for a stand-in to rejoin, and longer than the session
/// holds of an answer its link has no room for.
const LONG: usize = 3_000;

/// What a session declared and who listens as the late peer's link comes up.
struct Scene {
    subscribers: usize,
    /// The interval between two declarations told to a new link.
    interval_ms: u64,
    /// The late peer is the session's only one: no link takes what its link does not.
    alone: bool,
    /// How long a droppable message waits for its link's room.
    drop_wait_us: u64,
}

/// [`Scene`] of `subscribers` subscribers at the pace of the tests, beside a peer told whole.
fn scene(subscribers: usize) -> Scene {
    Scene {
        subscribers,
        interval_ms: INTERVAL_MS,
        alone: false,
        drop_wait_us: DROP_WAIT_US,
    }
}

/// A session that holds a queryable and a scene's subscribers, told to one peer whole and to a
/// second at one declaration a turn, the first of them told.
struct Late<L: CoopLinks + 'static> {
    sim: Sim,
    told: Option<StandIn>,
    late: StandIn,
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
            drop_wait_us,
        } = scene;
        let sim = Sim::new(seed);
        let peer = |at, zid| {
            let peer = WhatAmI::Peer;
            if scheme == "udp" {
                sim.stand_in_announcing(at, zid, peer, CatchAll::Held)
            } else {
                sim.tcp_stand_in_announcing(at, zid, peer, CatchAll::Held)
            }
        };
        let told = (!alone).then(|| peer(STAND_IN_AT, ROUTER_ZID));
        let late = peer(LATE_AT, 0xc9);
        let config = {
            let config = client_config().with(|config| CoopConfig {
                zid: config_zid(0xbd),
                whatami: WhatAmI::Peer,
                initial_final: InitialFinal::EVERY_PEER_LINK,
                tx_queue: TxQueueConf {
                    wait_before_drop_us: drop_wait_us,
                    wait_before_close_us: CLOSE_WAIT_US,
                    expiry_keeps_session: true,
                    batching: false,
                    ..TxQueueConf::pico_of_snapshot(
                        &SessionPolicy::defaults(),
                        &wz_session_core::limits::SessionLimits::BUILD,
                    )
                },
                ..config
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
        for n in 0..subscribers {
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
        }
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
        Self {
            sim,
            told,
            late,
            engine,
            declared: subscribers + 1,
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

    /// Whether the late peer was told the end.
    fn ended(&self) -> bool {
        self.late.seen(|seen| seen.initial_finals.len()) == 1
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
        let mut left = streams.last().expect("the late link's stream").as_slice();
        let mut batches = Vec::new();
        while let [low, high, rest @ ..] = left {
            let (batch, rest) = rest.split_at(usize::from(u16::from_le_bytes([*low, *high])));
            batches.push(if is_fragment(batch) {
                Batch::Fragment
            } else if batch.last() == Some(&D_FINAL) {
                Batch::End
            } else {
                Batch::Frame
            });
            left = rest;
        }
        batches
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
/// ended, telling them itself in their turns, and then goes whole to the late peer; the other
/// peer's link, told long since, takes it with no wait, and the next put of the same key goes behind
/// it. So it does behind many declarations, and with a question asked before it, which is answered
/// after the end too. Turned red by a put answered as sent and lost, by one that sleeps with no one
/// to end what it waits for (`Session::passes_until_room`), by one that waits on both links, or by a
/// fragment before the end.
#[test]
fn a_long_blocking_put_goes_whole_behind_the_end() {
    each_seed(|seed| {
        for (subscribers, asks) in [(2, false), (100, false), (15, true)] {
            let world = late(seed, scene(subscribers));
            if asks {
                world.late.send(Command::Query(7, HISTORY));
                world.sim.rest(&world.engine);
            }
            let started = world.sim.clock().now_us();
            let long = vec![b'p'; LONG];
            let block = CongestionControl::Block;
            assert_eq!(world.put(&long, block), Ok(0), "seed {seed:#x}");
            let took_us = world.sim.clock().now_us() - started;
            let paced_us = (world.declared as u64 - 1) * INTERVAL_MS * 1_000;
            assert!(
                (paced_us - INTERVAL_MS * 1_000..paced_us + CLOSE_WAIT_US / 4).contains(&took_us),
                "seed {seed:#x}: {took_us} us of {paced_us}"
            );
            assert_eq!(world.put(b"next", block), Ok(0), "seed {seed:#x}");
            world.sim.rest(&world.engine);
            world.judged();
            let puts = [long, b"next".to_vec()];
            assert!(world.heard(&puts, &puts), "seed {seed:#x}");
            let answers: &[&str] = if asks {
                &["reply", "reply", "final"]
            } else {
                &[]
            };
            assert_eq!(world.answers(), answers, "seed {seed:#x}");
        }
    });
}

/// A droppable put longer than a batch waits its own wait for the end and no longer: past it the
/// link that owes the end drops it, counted, and told to its caller where no other link took it, as
/// a drop is (`SendWait::answer`); one whose wait outlasts the declarations goes whole behind their
/// end. The other peer hears it either way. Turned red by one answered as sent that no peer hears,
/// or by one dropped with time left.
#[test]
fn a_long_droppable_put_amid_the_declarations_waits_its_own_wait() {
    each_seed(|seed| {
        for (alone, outlasts) in [(false, false), (true, false), (false, true), (true, true)] {
            let drop_wait_us = if outlasts {
                CLOSE_WAIT_US
            } else {
                DROP_WAIT_US
            };
            let world = late(
                seed,
                Scene {
                    alone,
                    drop_wait_us,
                    ..scene(15)
                },
            );
            let case = format!("seed {seed:#x}: alone {alone}, outlasts {outlasts}");
            let long = vec![b'd'; LONG];
            #[cfg(feature = "transport-stats")]
            let before = world.engine.transport_stats().tx.n_dropped;
            let told = if alone && !outlasts {
                Err(FanoutError::HeldConduit)
            } else {
                Ok(0)
            };
            let put = world.put(&long, CongestionControl::Drop);
            assert_eq!(put, told, "{case}");
            #[cfg(feature = "transport-stats")]
            assert_eq!(
                world.engine.transport_stats().tx.n_dropped - before,
                usize::from(!outlasts),
                "{case}"
            );
            if !outlasts {
                world.to_the_end();
            }
            world.sim.rest(&world.engine);
            world.judged();
            let puts = [long];
            let late = if outlasts { &puts[..] } else { &[] };
            assert!(world.heard(late, &puts), "{case}");
        }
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

/// Where the end never comes a long blocking put waits its own wait and no longer. It is answered
/// as one its link had no room for where no other link took it: the late peer hears nothing of it,
/// and the links stand. Turned red by a hold that outlasts the put's deadline.
#[test]
fn a_long_blocking_put_is_answered_at_its_deadline_where_the_end_never_leaves() {
    each_seed(|seed| {
        for alone in [false, true] {
            let world = late(
                seed,
                Scene {
                    alone,
                    interval_ms: 3_600_000,
                    ..scene(2)
                },
            );
            let long = vec![b'n'; LONG];
            let started = world.sim.clock().now_us();
            let answer = world.put(&long, CongestionControl::Block);
            let took_us = world.sim.clock().now_us() - started;
            assert_eq!(answer.is_err(), alone, "seed {seed:#x}: {answer:?}");
            assert!(
                (CLOSE_WAIT_US / 2..=CLOSE_WAIT_US + 10_000).contains(&took_us),
                "seed {seed:#x}: {took_us} us"
            );
            world.sim.rest(&world.engine);
            assert!(!world.ended(), "CONTROL: seed {seed:#x}");
            world.judged();
            assert!(world.heard(&[], &[long]), "seed {seed:#x}");
        }
    });
}
