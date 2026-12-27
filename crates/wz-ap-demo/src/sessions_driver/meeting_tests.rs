// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The roles of a driver on two sessions that meet: one that listens and one that dials it, each
//! playing the roles a document would give it, on each engine this build has.
//!
//! No meeting touches the host. The tokio engine's two sessions hold the ends of a link in memory
//! and wait on a paused clock, which moves only when nothing else can run; the cooperative
//! engine's are nodes of the simulated world, under each seed of the run. What is judged is what
//! the two said, in the words the process says it in, once the meeting is over.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, LocalSet};
use wz::runtime_tokio::runtime_impl::TokioTime;
use wz::runtime_tokio::session_fsm_unicast::SessionFsmUnicastEvent as Event;
use wz::runtime_tokio::session_glue::{
    new_session_actions, new_session_engine, BoxedLinkDriver, CloseWait, LinkSendOutcome, WhatAmI,
};
use wz::runtime_tokio::{LinkDriver, LinkEvent, LostCause, Reliability, RxFrame, TxFrame};
use wz_runtime_tokio_test_support::zenoh_interop_session_init_params;

use super::DriverEntry;
use crate::sessions::read_sessions_document;
use crate::sessions_run::{serve_link, SessionLines};

/// How often the network of a meeting is given a turn, in the time of the meeting.
const TURN: Duration = Duration::from_millis(10);

/// How long the listening session stays once the dialling one was told to stop, in turns.
const PARTING: u32 = 50;

/// What two sessions that meet are to do.
struct Meeting<'a> {
    /// The roles of the session that listens, as the `driver` list of a document holds them.
    listening: &'a str,
    /// The roles of the session that dials.
    dialling: &'a str,
    /// How long the dialling session stays.
    stay: Duration,
    /// From when on, if ever, the network carries nothing and tells neither end so.
    silent_from: Option<Duration>,
}

impl<'a> Meeting<'a> {
    /// A meeting long enough for every case of this file: the roles that must follow what the
    /// other session declares wait for it with `after_ms`, a tenth of a second at most.
    fn of(listening: &'a str, dialling: &'a str) -> Self {
        Meeting {
            listening,
            dialling,
            stay: Duration::from_secs(2),
            silent_from: None,
        }
    }
}

/// The roles a document's `driver` list of `text` is read into.
fn roles(text: &str) -> Vec<DriverEntry> {
    let document = format!(
        r#"{{ sessions: [ {{ name: "a", mode: "client", transport: "unicast",
            connect: {{ endpoints: ["tcp/192.0.2.1:7447"] }}, driver: [ {text} ] }} ] }}"#
    );
    match read_sessions_document(&document) {
        Ok(plan) => plan.sessions[0].driver.clone(),
        Err(refused) => panic!("{text}: {refused:?}"),
    }
}

/// What one session of a meeting said, in order.
#[derive(Clone, Default)]
struct Said(Arc<Mutex<Vec<String>>>);

impl Said {
    fn push(&self, line: &str) {
        self.0
            .lock()
            .expect("no line was half said")
            .push(line.into());
    }

    /// The place its lines go, as session `name`.
    fn lines(&self, name: &str) -> SessionLines {
        let said = self.clone();
        SessionLines::handed_to(name, move |line| said.push(line))
    }

    /// The lines that contain `what`.
    fn those(&self, what: &str) -> Vec<String> {
        let all = self.0.lock().expect("no line was half said");
        all.iter().filter(|l| l.contains(what)).cloned().collect()
    }

    /// Where the first line that contains `what` stands.
    #[track_caller]
    fn at(&self, what: &str) -> usize {
        let all = self.0.lock().expect("no line was half said");
        match all.iter().position(|l| l.contains(what)) {
            Some(at) => at,
            None => panic!("never said {what:?}"),
        }
    }

    /// Exactly `count` lines contain `what`.
    #[track_caller]
    fn said(&self, count: usize, what: &str) {
        assert_eq!(self.those(what).len(), count, "{what:?}");
    }
}

/// The line the transcript of each session holds where the dialling one was told to stop.
const PARTED: &str = "the dialling session is told to stop";

/// A meeting that is over.
struct Met {
    listening: Said,
    dialling: Said,
}

/// Hold `meeting` in a time that moves only while every task waits. `start` starts the two
/// sessions, the listening one first, each to end once its receiver reads `true`; `turn` gives
/// the network a turn, `silence` has it carry nothing from then on, and `part` closes the
/// dialling session once its roles ended, on a thread that is in no runtime.
fn hold(
    meeting: &Meeting<'_>,
    turn: impl Fn(),
    silence: impl Fn(),
    part: impl FnOnce(),
    start: impl FnOnce([watch::Receiver<bool>; 2], [&Said; 2]) -> [JoinHandle<()>; 2],
) -> Met {
    let met = Met {
        listening: Said::default(),
        dialling: Said::default(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime of this thread");
    let stay = turns(meeting.stay);
    let silent_from = meeting.silent_from.map(turns);
    let tasks = LocalSet::new();
    let (stop_listening, listening) = tasks.block_on(&runtime, async {
        tokio::time::pause();
        let (stop_listening, listening_stops) = watch::channel(false);
        let (stop_dialling, dialling_stops) = watch::channel(false);
        let [listening, dialling] = start(
            [listening_stops, dialling_stops],
            [&met.listening, &met.dialling],
        );
        for at in 0..stay {
            if silent_from == Some(at) {
                silence();
            }
            turn();
            tokio::time::sleep(TURN).await;
        }
        met.listening.push(PARTED);
        met.dialling.push(PARTED);
        let _ = stop_dialling.send(true);
        dialling.await.expect("the dialling session ended");
        (stop_listening, listening)
    });
    part();
    tasks.block_on(&runtime, async {
        for _ in 0..PARTING {
            turn();
            tokio::time::sleep(TURN).await;
        }
        let _ = stop_listening.send(true);
        listening.await.expect("the listening session ended");
    });
    met
}

fn turns(of: Duration) -> u32 {
    u32::try_from(of.as_millis() / TURN.as_millis()).expect("a meeting is short")
}

/// Hold `meeting` on each engine of this build and hand each to `judge`. A judgement that fails
/// is told with the engine and with everything the two sessions said.
fn on_each_engine(meeting: &Meeting<'_>, judge: impl Fn(&Met)) {
    judged("the tokio engine", &on_tokio(meeting), &judge);
    #[cfg(feature = "engine-coop")]
    wz_runtime_tokio_test_support::seeds::each_seed(|seed| {
        judged("the cooperative engine", &on_coop(seed, meeting), &judge);
    });
}

fn judged(engine: &str, met: &Met, judge: impl Fn(&Met)) {
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| judge(met)));
    if let Err(failure) = failed {
        let mut all = String::new();
        for (who, said) in [("listening", &met.listening), ("dialling", &met.dialling)] {
            let _ = writeln!(all, "--- the {who} session ---");
            for line in said.those("") {
                let _ = writeln!(all, "{line}");
            }
        }
        eprintln!("on {engine}\n{all}");
        std::panic::resume_unwind(failure);
    }
}

/// The writing half of one end of a link in memory: what it is handed the other end reads, whole
/// and in order.
struct Writes {
    to: mpsc::UnboundedSender<Vec<u8>>,
    silent: Arc<AtomicBool>,
}

impl BoxedLinkDriver for Writes {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        if !self.silent.load(Ordering::Relaxed) {
            // An end that is gone reads nothing, as the peer of a socket that closed does not.
            let _ = self.to.send(bytes.to_vec());
        }
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _wait: CloseWait) {}
}

/// The reading half of one end: lost once the other end's writing half is gone.
struct Reads {
    from: mpsc::UnboundedReceiver<Vec<u8>>,
    silent: Arc<AtomicBool>,
}

impl LinkDriver for Reads {
    async fn open(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    async fn send(&mut self, _: &TxFrame<'_>, _: Reliability) -> std::io::Result<()> {
        Ok(())
    }
    async fn close(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    async fn poll_event(&mut self) -> LinkEvent {
        match self.from.recv().await {
            Some(bytes) => LinkEvent::Rx(RxFrame::new(bytes)),
            None if self.silent.load(Ordering::Relaxed) => std::future::pending().await,
            None => LinkEvent::Lost {
                cause: LostCause::PeerClosed,
            },
        }
    }
}

/// The two ends of a link in memory.
fn link(silent: &Arc<AtomicBool>) -> [(Writes, Reads); 2] {
    let (to_far, from_near) = mpsc::unbounded_channel();
    let (to_near, from_far) = mpsc::unbounded_channel();
    [(to_far, from_far), (to_near, from_near)].map(|(to, from)| {
        let silent = Arc::clone(silent);
        let writes = Writes {
            to,
            silent: Arc::clone(&silent),
        };
        (writes, Reads { from, silent })
    })
}

/// `meeting` between two sessions of the tokio engine over a link in memory. The listening one's
/// roles start with the link it accepted, as a listening session of the process starts them.
fn on_tokio(meeting: &Meeting<'_>) -> Met {
    let silent = Arc::new(AtomicBool::new(false));
    let [accepted, dialled] = link(&silent);
    let (listening, dialling) = (roles(meeting.listening), roles(meeting.dialling));
    hold(
        meeting,
        || {},
        || silent.store(true, Ordering::Relaxed),
        || {},
        |[listening_stops, dialling_stops], [heard, spoke]| {
            [
                tokio::task::spawn_local(serve_end(
                    heard.lines("inbound"),
                    accepted,
                    (WhatAmI::Peer, 0xA1),
                    &[Event::InboundStart],
                    listening,
                    listening_stops,
                )),
                tokio::task::spawn_local(serve_end(
                    spoke.lines("out"),
                    dialled,
                    (WhatAmI::Client, 0xB2),
                    &[Event::OutboundStart, Event::LinkOpened],
                    dialling,
                    dialling_stops,
                )),
            ]
        },
    )
}

/// One session of the tokio engine over an end of the link, from its first event to its end.
async fn serve_end(
    lines: SessionLines,
    (writes, mut reads): (Writes, Reads),
    (whatami, zid): (WhatAmI, u8),
    begins: &'static [Event],
    driver: Vec<DriverEntry>,
    mut stop: watch::Receiver<bool>,
) {
    let clock = TokioTime::new();
    let params = zenoh_interop_session_init_params(whatami, [zid; 4]);
    let actions = new_session_actions(Arc::new(writes), params, clock).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    for event in begins {
        engine.process_event(*event);
    }
    serve_link(
        &lines,
        (&actions, &mut engine),
        &mut reads,
        clock,
        &driver,
        &mut stop,
    )
    .await;
}

/// `meeting` between two nodes of a world of `seed`, each opened from the configuration the run
/// makes of a document's session and followed as the run follows it.
#[cfg(feature = "engine-coop")]
fn on_coop(seed: u64, meeting: &Meeting<'_>) -> Met {
    use crate::sessions::Mode;
    use crate::sessions_coop::{config_of, watch_nodes, Link, Reach};
    use std::rc::Rc;
    use wz::zenoh_family::zenoh::test_support::World;

    let world = World::seeded(seed);
    let endpoint = World::locator(0);
    let open = |link: Link<'_>, mode: Mode, zid: &str| {
        let config = config_of(link, mode, zid, None).expect("configures");
        world.open(config).expect("opens")
    };
    let listens = Link::Listens {
        endpoint: &endpoint,
        max_sessions: 1,
    };
    // Held here to their end: a node closes as it is dropped, which a runtime of one thread cannot
    // wait for.
    let listener = Rc::new(open(listens, Mode::Peer, "a1"));
    let endpoints = [endpoint.clone()];
    let dialler = Rc::new(open(Link::Dials(&endpoints), Mode::Client, "b2"));
    let served = [Rc::clone(&listener), Rc::clone(&dialler)];
    let (listening, dialling) = (roles(meeting.listening), roles(meeting.dialling));
    hold(
        meeting,
        || world.turns_to_rest(),
        || world.fall_silent(),
        move || drop(dialler),
        |[listening_stops, dialling_stops], [heard, spoke]| {
            let (heard, spoke) = (heard.lines("inbound"), spoke.lines("out"));
            let [listener, dialler] = served;
            [
                tokio::task::spawn_local(async move {
                    watch_nodes(
                        &heard,
                        &listener,
                        &listening,
                        Reach::Accepts,
                        listening_stops,
                    )
                    .await;
                }),
                tokio::task::spawn_local(async move {
                    watch_nodes(&spoke, &dialler, &dialling, Reach::Dials, dialling_stops).await;
                }),
            ]
        },
    )
}

/// A session that listens holds a subscriber and a queryable, and one that dials it publishes,
/// puts, deletes and asks: each role says what it did, and what the listening session received is
/// what the dialling one sent, in its order. Turned red by a role that does not reach the session
/// it runs on, or one that says something else of what it did.
#[test]
fn the_roles_of_two_sessions_meet() {
    let meeting = Meeting::of(
        r#"{ role: "subscribe", key: "demo/in/**" },
           { role: "answer", key: "demo/q", reply: "pong" }"#,
        r#"{ role: "publish", key: "demo/in/tick", payload: "hi", period_ms: 20, count: 3,
             after_ms: 100 },
           { role: "put", key: "demo/in/once", payload: "abc", after_ms: 100 },
           { role: "delete", key: "demo/in/once", after_ms: 130 },
           { role: "get", key: "demo/q", timeout_ms: 5000, after_ms: 100 }"#,
    );
    on_each_engine(&meeting, |met| {
        let dialling = &met.dialling;
        dialling.said(
            3,
            "session out: DRIVER publish sent key=demo/in/tick bytes=2",
        );
        dialling.said(1, "DRIVER publish done key=demo/in/tick count=3");
        dialling.said(1, "DRIVER put sent key=demo/in/once bytes=3");
        dialling.said(1, "DRIVER delete sent key=demo/in/once bytes=0");
        dialling.said(1, "DRIVER get reply key=demo/q kind=Put bytes=4");
        dialling.said(1, "DRIVER get final");

        let listening = &met.listening;
        listening.said(
            3,
            "session inbound: DRIVER subscribe sample key=demo/in/tick kind=Put bytes=2",
        );
        listening.said(1, "DRIVER answer replied key=demo/q bytes=4");
        let once = listening.those("DRIVER subscribe sample key=demo/in/once");
        assert_eq!(once.len(), 2, "one put and one delete");
        assert!(once[0].ends_with("kind=Put bytes=3"));
        assert!(once[1].ends_with("kind=Del bytes=0"));
    });
}

/// The workload a driver plays reaches the other session: a stream at a rate written as a decimal
/// with a made payload, and a replay of hex and text samples with a mutation, each received once
/// at the length it was sent with.
#[test]
fn a_rate_stream_and_a_replay_reach_the_listener() {
    let meeting = Meeting::of(
        r#"{ role: "subscribe", key: "demo/w/**" }"#,
        r#"{ role: "publish", key: "demo/w/tick", rate_per_s: 50, payload_bytes: 16,
             fill: "counter", count: 4, after_ms: 100 },
           { role: "replay", gap_ms: 50, after_ms: 100, samples: [
               { key: "demo/w/a", hex: "00ff10" },
               { key: "demo/w/b", text: "beta", mutation: { kind: "flip_bit", at_bit: 0 } },
               { key: "demo/w/c", text: "gamma", mutation: { kind: "truncate", keep: 2 } },
           ] }"#,
    );
    on_each_engine(&meeting, |met| {
        met.dialling
            .said(4, "DRIVER publish sent key=demo/w/tick bytes=16");
        met.dialling.said(
            1,
            "DRIVER publish done key=demo/w/tick count=4 late_max_us=",
        );
        met.dialling
            .said(1, "DRIVER replay plan emissions=3 total_ms=100");
        met.dialling.said(
            1,
            "DRIVER replay emission 1 delay_ms=50 source=declared mutated=true",
        );
        met.dialling.said(1, "DRIVER replay done emissions=3");
        for (count, key, bytes) in [
            (4, "demo/w/tick", 16),
            (1, "demo/w/a", 3),
            (1, "demo/w/b", 4),
            (1, "demo/w/c", 2),
        ] {
            met.listening.said(
                count,
                &format!("DRIVER subscribe sample key={key} kind=Put bytes={bytes}"),
            );
        }
    });
}

/// The arrival processes of a stream reach the other session in full: a Poisson stream from a
/// seed and a stream of bursts, each its count of sends at its length. A gap shorter than the
/// timer can hit is sent late, never dropped, so the count is the plan's.
#[test]
fn a_poisson_and_a_burst_stream_reach_the_listener() {
    let meeting = Meeting::of(
        r#"{ role: "subscribe", key: "demo/a/**" }"#,
        r#"{ role: "publish", key: "demo/a/poisson", rate_per_s: 50, arrivals: "poisson",
             arrival_seed: 7, payload_bytes: 8, count: 5, after_ms: 100 },
           { role: "publish", key: "demo/a/burst", period_ms: 100, arrivals: "burst",
             burst: 3, payload: "b", count: 6, after_ms: 100 }"#,
    );
    on_each_engine(&meeting, |met| {
        for (count, key, bytes) in [(5, "demo/a/poisson", 8), (6, "demo/a/burst", 1)] {
            met.dialling.said(
                1,
                &format!("DRIVER publish done key={key} count={count} late_max_us="),
            );
            met.listening.said(
                count,
                &format!("DRIVER subscribe sample key={key} kind=Put bytes={bytes}"),
            );
        }
    });
}

/// A question to a session that says nothing more ends at its own deadline, with one error reply,
/// as upstream's does: a reply of any other kind would be the other session's. Turned red by a
/// session of the process whose timed-out questions nothing sweeps, which never ends it.
#[test]
fn a_question_to_a_silent_peer_ends_at_its_deadline() {
    let meeting = Meeting {
        silent_from: Some(Duration::from_millis(100)),
        ..Meeting::of(
            r#"{ role: "answer", key: "demo/q", reply: "pong" }"#,
            r#"{ role: "get", key: "demo/q", timeout_ms: 600, after_ms: 110 }"#,
        )
    };
    on_each_engine(&meeting, |met| {
        met.listening.said(0, "DRIVER answer replied");
        met.dialling.said(1, "DRIVER get asked key=demo/q");
        met.dialling.said(1, "DRIVER get final");
        met.dialling.said(1, "DRIVER get reply");
        met.dialling.said(1, "kind=Err");
        assert!(met.dialling.at("DRIVER get final") < met.dialling.at(PARTED));
    });
}

/// A session that holds a token is seen by the other's liveliness subscriber as soon as the token
/// is declared, and the same subscriber sees it go away once the session closes, not before.
#[test]
fn a_token_is_seen_to_appear_and_to_go_away_by_a_liveliness_subscriber() {
    let meeting = Meeting::of(
        r#"{ role: "liveliness_subscribe", key: "demo/alive/**" }"#,
        r#"{ role: "liveliness_token", key: "demo/alive/a", after_ms: 100 }"#,
    );
    on_each_engine(&meeting, |met| {
        met.dialling
            .said(1, "DRIVER liveliness_token declared key=demo/alive/a");
        let heard = &met.listening;
        heard.said(
            1,
            "DRIVER liveliness_subscribe declared key=demo/alive/** history=false",
        );
        heard.said(2, "DRIVER liveliness_subscribe sample key=demo/alive/a");
        let appeared = heard.at("sample key=demo/alive/a kind=Put");
        let gone = heard.at("sample key=demo/alive/a kind=Del");
        let parted = heard.at(PARTED);
        assert!(appeared < parted && parted < gone);
    });
}

/// A subscriber that asks for history sees a token that was declared before the subscriber was.
#[test]
fn a_subscriber_with_history_sees_a_token_that_was_alive_before_it() {
    let meeting = Meeting::of(
        r#"{ role: "liveliness_subscribe", key: "demo/alive/**", history: true, after_ms: 100 }"#,
        r#"{ role: "liveliness_token", key: "demo/alive/h" }"#,
    );
    on_each_engine(&meeting, |met| {
        met.dialling
            .said(1, "DRIVER liveliness_token declared key=demo/alive/h");
        met.listening.said(
            1,
            "DRIVER liveliness_subscribe declared key=demo/alive/** history=true",
        );
        met.listening.said(
            1,
            "DRIVER liveliness_subscribe sample key=demo/alive/h kind=Put",
        );
    });
}

/// A session that asks which tokens are alive is answered with the one the other holds, and then
/// the answer ends.
#[test]
fn a_liveliness_get_is_answered_with_the_token_the_listener_holds() {
    let meeting = Meeting::of(
        r#"{ role: "liveliness_token", key: "demo/alive/g" }"#,
        r#"{ role: "liveliness_get", key: "demo/alive/*", timeout_ms: 5000, after_ms: 100 }"#,
    );
    on_each_engine(&meeting, |met| {
        met.listening
            .said(1, "DRIVER liveliness_token declared key=demo/alive/g");
        let asked = &met.dialling;
        asked.said(1, "DRIVER liveliness_get asked key=demo/alive/*");
        asked.said(1, "DRIVER liveliness_get reply key=demo/alive/g");
        asked.said(1, "DRIVER liveliness_get final");
        assert!(asked.at("DRIVER liveliness_get reply") < asked.at("DRIVER liveliness_get final"));
    });
}

/// A declared querier asks twice, and the queryable of the other session answers: a reply and a
/// final for each question.
#[test]
fn a_declared_querier_asks_through_its_handle_and_the_peer_answers() {
    let meeting = Meeting::of(
        r#"{ role: "answer", key: "demo/q", reply: "pong" }"#,
        r#"{ role: "query", key: "demo/q", period_ms: 300, count: 2, timeout_ms: 5000,
             after_ms: 100 }"#,
    );
    on_each_engine(&meeting, |met| {
        let asked = &met.dialling;
        asked.said(1, "DRIVER query declared key=demo/q");
        asked.said(1, "DRIVER query asked key=demo/q n=1");
        asked.said(1, "DRIVER query asked key=demo/q n=2");
        asked.said(2, "DRIVER query reply key=demo/q kind=Put bytes=4");
        asked.said(1, "DRIVER query final n=1");
        asked.said(1, "DRIVER query final n=2");
        asked.said(1, "DRIVER query done key=demo/q count=2");
        met.listening
            .said(2, "DRIVER answer replied key=demo/q bytes=4");
    });
}

/// A closed loop (`think_ms`): each question is asked after the final of the one before it, which
/// is what an asker that waits for its answer does.
#[test]
fn a_closed_loop_asks_each_question_after_the_last_ones_final() {
    let meeting = Meeting::of(
        r#"{ role: "answer", key: "demo/c", reply: "pong" }"#,
        r#"{ role: "query", key: "demo/c", think_ms: 0, count: 3, timeout_ms: 5000,
             after_ms: 100 }"#,
    );
    on_each_engine(&meeting, |met| {
        met.dialling.said(1, "DRIVER query done key=demo/c count=3");
        met.dialling.said(0, "DRIVER query lost final");
        let turns: Vec<String> = met
            .dialling
            .those("DRIVER query ")
            .iter()
            .filter_map(|l| l.split("DRIVER query ").nth(1))
            .filter(|l| l.starts_with("asked ") || l.starts_with("final "))
            .map(str::to_owned)
            .collect();
        assert_eq!(
            turns,
            [
                "asked key=demo/c n=1",
                "final n=1",
                "asked key=demo/c n=2",
                "final n=2",
                "asked key=demo/c n=3",
                "final n=3",
            ]
        );
    });
}

/// A forwarder republishes on its target key what the other session puts and deletes, a put as a
/// put and a delete as a delete.
#[test]
fn a_forwarder_republishes_puts_and_deletes_on_its_target_key() {
    let meeting = Meeting::of(
        r#"{ role: "subscribe", key: "b/x" },
           { role: "put", key: "a/1", payload: "abc", after_ms: 100 },
           { role: "delete", key: "a/1", after_ms: 130 }"#,
        r#"{ role: "forward", key: "a/**", to: "b/x" }"#,
    );
    on_each_engine(&meeting, |met| {
        met.dialling
            .said(1, "DRIVER forward declared key=a/** to=b/x");
        met.dialling.said(
            1,
            "DRIVER forward forwarded from=a/1 to=b/x kind=Put bytes=3",
        );
        met.dialling.said(
            1,
            "DRIVER forward forwarded from=a/1 to=b/x kind=Del bytes=0",
        );
        // The listening session's own subscriber is on `b/x` alone.
        let back = met.listening.those("DRIVER subscribe sample");
        assert_eq!(back.len(), 2, "the put and the delete, forwarded");
        assert!(back[0].ends_with("key=b/x kind=Put bytes=3"));
        assert!(back[1].ends_with("key=b/x kind=Del bytes=0"));
    });
}

/// A buffered subscriber drains on its own period: every sample the other session puts is said
/// once, and the `pulled` counts add up to the puts.
#[track_caller]
fn every_put_is_pulled(met: &Met, puts: usize) {
    met.dialling
        .said(1, &format!("DRIVER publish done key=p/x count={puts}"));
    let pulls = &met.listening;
    pulls.said(1, "DRIVER pull declared key=p/** capacity=4");
    pulls.said(puts, "DRIVER pull sample key=p/x kind=Put bytes=2");
    let pulled: usize = pulls
        .those("DRIVER pull pulled n=")
        .iter()
        .filter_map(|l| l.split("DRIVER pull pulled n=").nth(1))
        .map(|n| n.parse::<usize>().expect("a count"))
        .sum();
    assert_eq!(pulled, puts);
}

#[test]
fn a_pulled_subscriber_prints_every_sample_and_the_counts_add_up() {
    let meeting = Meeting::of(
        r#"{ role: "pull", key: "p/**", period_ms: 100, capacity: 4 }"#,
        r#"{ role: "publish", key: "p/x", payload: "hi", period_ms: 10, count: 4,
             after_ms: 100 }"#,
    );
    on_each_engine(&meeting, |met| every_put_is_pulled(met, 4));
}

/// More puts between two pulls than the queue holds: the tokio session's drive loop waits at its
/// drain until the role takes some out, and drops nothing. Turned red by a queue that drops the
/// surplus. The cooperative engine's full queue holds the thread that delivers, which in a world
/// is the one that would drain it.
#[test]
fn a_full_queue_holds_the_tokio_session_back_and_drops_nothing() {
    let meeting = Meeting::of(
        r#"{ role: "pull", key: "p/**", period_ms: 100, capacity: 4 }"#,
        r#"{ role: "publish", key: "p/x", payload: "hi", period_ms: 10, count: 6,
             after_ms: 100 }"#,
    );
    let met = on_tokio(&meeting);
    judged("the tokio engine", &met, |met| every_put_is_pulled(met, 6));
}

/// A subscriber that joins after the puts is given what the publisher's cache kept of them, three
/// of five, and finds the publisher by the token it declares unasked.
#[cfg(feature = "advanced")]
#[test]
fn a_late_subscriber_is_given_the_cached_history() {
    let meeting = Meeting::of(
        r#"{ role: "advanced_publish", key: "demo/adv/tick", payload: "hi", period_ms: 10,
             count: 5, cache: 3 }"#,
        r#"{ role: "advanced_subscribe", key: "demo/adv/tick", history: 3, after_ms: 200 },
           { role: "liveliness_get", key: "demo/adv/tick/@adv/pub/**", after_ms: 200 }"#,
    );
    on_each_engine(&meeting, |met| {
        met.listening.said(
            1,
            "DRIVER advanced_publish declared key=demo/adv/tick cache=3 heartbeat_ms=none",
        );
        met.listening
            .said(5, "DRIVER advanced_publish sent key=demo/adv/tick bytes=2");
        met.listening
            .said(1, "DRIVER advanced_publish done key=demo/adv/tick count=5");
        met.dialling.said(
            1,
            "DRIVER advanced_subscribe declared key=demo/adv/tick history=3 recovery=none \
             history_age_ms=none periodic_ms=none heartbeat_channel_live=false",
        );
        met.dialling.said(
            3,
            "DRIVER advanced_subscribe sample key=demo/adv/tick kind=Put bytes=2",
        );
        met.dialling
            .said(1, "DRIVER liveliness_get reply key=demo/adv/tick/@adv/pub/");
    });
}

/// A session that views a group reports the member the other session joins it with, and the view
/// that member makes. Turned red by a role that joins another group or as another member, or by a
/// size that is reached and not said.
#[cfg(feature = "group")]
#[test]
fn a_viewer_sees_the_member_another_session_joins() {
    let meeting = Meeting::of(
        r#"{ role: "group_view", group: "drv/g", member_id: "viewer", size: 2,
             timeout_ms: 1500 }"#,
        r#"{ role: "group_member", group: "drv/g", member_id: "member-b", lease_ms: 60000,
             after_ms: 100 }"#,
    );
    on_each_engine(&meeting, |met| {
        met.dialling
            .said(1, "DRIVER group_member joined group=drv/g member=member-b");
        met.listening
            .said(1, "DRIVER group_view joined group=drv/g member=viewer");
        met.listening
            .said(1, "DRIVER group_view event kind=Join member=member-b");
        met.listening
            .said(1, "DRIVER group_view view size=2 members=member-b,viewer");
        met.listening
            .said(1, "DRIVER group_view view reached size=2");
        met.listening.said(0, "DRIVER group_view view timed out");
    });
}

/// A view no member brings to the size it waits for is said once to have stayed short, with what
/// it holds, and a role that joins a group whose id is no plain key says so and joins none.
#[cfg(feature = "group")]
#[test]
fn a_view_that_stays_short_and_a_join_that_is_refused_are_said() {
    let meeting = Meeting::of(
        r#"{ role: "group_view", group: "drv/g", member_id: "viewer", size: 2,
             timeout_ms: 300 }"#,
        r#"{ role: "group_member", group: "drv/*", member_id: "member-b" }"#,
    );
    on_each_engine(&meeting, |met| {
        met.dialling
            .said(1, "DRIVER group_member refused group=drv/*: ");
        met.dialling.said(0, "DRIVER group_member joined");
        met.listening
            .said(1, "DRIVER group_view view timed out size=2 have=1");
        met.listening.said(0, "DRIVER group_view view reached");
    });
}

/// The run says each node a listening session accepts and, once it is gone, that it is, and a
/// dialling session that lost its node ends by itself. Turned red by a node said twice, one whose
/// end is not said, or a dialling session that stays without the node it reached.
#[cfg(feature = "engine-coop")]
#[test]
fn a_cooperative_session_says_the_nodes_it_reaches_come_and_go() {
    let quiet = r#"{ role: "liveliness_token", key: "demo/alive" }"#;
    let parting = Meeting::of(quiet, quiet);
    let lost = Meeting {
        silent_from: Some(Duration::from_millis(100)),
        ..Meeting::of(quiet, quiet)
    };
    wz_runtime_tokio_test_support::seeds::each_seed(|seed| {
        judged("a dialler that closes", &on_coop(seed, &parting), |met| {
            met.listening.said(2, "session inbound: accepted b2");
            let accepted = met.listening.at("session inbound: accepted b2");
            let gone = met
                .listening
                .at("session inbound: accepted b2 ended (it is gone)");
            let parted = met.listening.at(PARTED);
            assert!(accepted < parted && parted < gone);
            met.dialling.said(0, "ended");
        });
        judged(
            "a network that falls silent",
            &on_coop(seed, &lost),
            |met| {
                met.listening
                    .said(1, "session inbound: accepted b2 ended (it is gone)");
                let ended = met
                    .dialling
                    .at("session out: ended (the node it reached is gone)");
                assert!(ended < met.dialling.at(PARTED));
            },
        );
    });
}
