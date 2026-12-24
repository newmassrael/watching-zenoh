// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one frame of a face costs the sharing of the router's tables: the declarations of a frame
//! are one write of them and its puts one read (`docs/router-table-snapshots.md`).
//!
//! And the instrument of that document (phase 0): what the faces' threads and the writers of the
//! tables cost each other while both run. A MEASUREMENT, run by name. It prints the figures and
//! asserts only the population behind them: every Put a publisher sent was routed once and reached
//! every subscriber, and every write the writer made returned. A run whose population failed measured
//! something other than the sharing of the tables, and fails instead of printing a number. What one
//! thread pays is measured in `benches`.
//!
//! The host's locks of a test build ask the model checker (`wz-host-sync`'s `model`) at each take
//! and release whether the calling thread is one of its runs: one read of a thread-local, which a
//! library a program links does not make and which these figures hold under both values of the
//! policy alike.

use super::test_engine::TestLocks;
use super::test_session::TestRouter as RouterForwarder;
use super::test_session::{SessionLinkActions, TestFace};
use super::*;
use crate::route_cache::TEST_KEYS;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;
use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
use wz_session_core::reliability::Reliability;

mod benches;

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A link that counts the frames it is handed and keeps none of them.
///
/// The instruments ask a face's link one question, how many frames it was given. A recorder that
/// keeps each frame's bytes answers it too, but it also allocates and keeps every frame, some 18
/// million of them in one window at a million and a half Puts a second to four subscribers, each
/// behind its subscriber's one lock. Over that recorder the Puts routed fell from window to window
/// and stayed fallen once every idle face had left; over this link they do not fall
/// (`docs/router-table-snapshots.md`, section 6.6). What the router does with a frame ends where
/// the link is handed it, so the link here does nothing else.
#[derive(Default)]
struct CountingLinkDriver {
    frames: AtomicUsize,
}

impl CountingLinkDriver {
    /// The frames handed over since the last [`reset`](Self::reset).
    fn frame_count(&self) -> usize {
        self.frames.load(Ordering::Acquire)
    }

    fn reset(&self) {
        self.frames.store(0, Ordering::Release);
    }
}

impl BoxedLinkDriver for CountingLinkDriver {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        self.frames.fetch_add(1, Ordering::AcqRel);
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
}

/// A client face whose remote is `peer`, and the count of what its link was given.
fn client(peer: Zid) -> (Arc<SessionLinkActions>, Arc<CountingLinkDriver>) {
    let sink = Arc::new(CountingLinkDriver::default());
    (
        super::egress_tests::established_face(sink.clone(), peer),
        sink,
    )
}

/// `message` brought by `face`, as the face's drive hands a frame to the router.
fn bring(fwd: &RouterForwarder, face: FaceId, message: NetworkMessage) {
    bring_frame(fwd, face, vec![message]);
}

/// `messages` brought by `face` in one frame, in their order.
fn bring_frame(fwd: &RouterForwarder, face: FaceId, messages: Vec<NetworkMessage>) {
    super::route_frame_lent(fwd, face, &messages, true, Priority::DEFAULT);
}

/// `messages` brought by `face` as its receive reads one frame: each record handed as it is read,
/// then the frame's end, through the read the router makes of the face's link
/// (`RouterInbound::read_unit`). Every frame's records reach the router so (`bring_frame`).
fn bring_records(fwd: &RouterForwarder, face: FaceId, messages: Vec<NetworkMessage>) {
    bring_frame(fwd, face, messages);
}

fn declare_sub(keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Declare(Box::new(
        wz_session_core::lent_control::LentDeclaration::Subscriber {
            id: 0,
            mapping_id: 0,
            suffix: Some(keyexpr),
        }
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .read_back()
        .expect("build declare"),
    ))
}

/// The publishers' threads, each a face forwarding Puts without pause.
const PUBLISHERS: u64 = 8;

/// The faces subscribed to what the publishers put: every Put is sent to each.
const FAN_OUT: u64 = 4;

/// How long the publishers and the writer run together.
const WINDOW: Duration = Duration::from_secs(3);

/// Every this many declarations, the writer also brings a face up and takes it down.
const TRANSITION_EVERY: u64 = 32;

fn undeclare_sub(keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Declare(Box::new(
        wz_session_core::lent_control::LentDeclaration::UndeclareSubscriber {
            id: 0,
            key: Some(wz_session_core::lent_control::LiteralKeyexpr::new(keyexpr).ext()),
        }
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .read_back()
        .expect("build undeclare"),
    ))
}

/// How long each write took, from the call to its return: the wait for the tables and the work.
#[derive(Default)]
struct Waits(Vec<Duration>);

impl Waits {
    fn time(&mut self, write: impl FnOnce()) {
        let began = Instant::now();
        write();
        self.0.push(began.elapsed());
    }

    /// The count, the median, the 99th percentile and the longest, in microseconds.
    fn line(&mut self) -> String {
        self.0.sort_unstable();
        let at = |q: usize| {
            let index = (self.0.len() * q / 100).min(self.0.len().saturating_sub(1));
            self.0.get(index).map_or(0, Duration::as_micros)
        };
        format!(
            "n={} p50={}us p99={}us max={}us",
            self.0.len(),
            at(50),
            at(99),
            self.0.last().map_or(0, Duration::as_micros)
        )
    }
}

/// The faces' threads route Puts to `FAN_OUT` subscribers without pause while one writer
/// declares and undeclares subscriptions of keys nobody puts to, and every `TRANSITION_EVERY`
/// declarations brings a face up and takes it down. Prints the Puts routed per second, with the
/// writer and in a window before it with none, and the writer's waits, by kind of write.
#[test]
#[ignore = "a measurement of how the router's tables are shared (docs/router-table-snapshots.md, \
            phase 0); run with --release --ignored --nocapture on a build host"]
fn the_faces_and_the_writers_of_the_tables_measured_together() {
    let fwd = Arc::new(RouterForwarder::new(zid(0x01)));
    let mut subscribers = Vec::new();
    for s in 0..FAN_OUT {
        let (actions, sink) = client(zid(0xC0 + s as u8));
        fwd.register(FaceId(s), &actions);
        bring(&fwd, FaceId(s), declare_sub("demo/data"));
        subscribers.push(sink);
    }
    let mut publishers = Vec::new();
    for p in 0..PUBLISHERS {
        let id = FaceId(100 + p);
        let (actions, _sink) = client(zid(0xA0 + p as u8));
        fwd.register(id, &actions);
        publishers.push(id);
    }
    let writer_face = FaceId(200);
    let (writer_actions, _writer_sink) = client(zid(0xE0));
    fwd.register(writer_face, &writer_actions);

    // The faces alone first: what a read costs under each value with no write to retire a route,
    // which the window with the writer cannot separate from what the writes cost the readers.
    let off_version_before = fwd.tables.read().routes_asked_off_version();
    let alone = routed_while(&fwd, &publishers, &subscribers, || {
        std::thread::sleep(Duration::from_millis(1))
    });
    let off_version_alone = fwd.tables.read().routes_asked_off_version();

    let (mut declarations, mut transitions) = (Waits::default(), Waits::default());
    let mut round = 0u64;
    let together = routed_while(&fwd, &publishers, &subscribers, || {
        let key = format!("demo/churn/{}", round % 64);
        declarations.time(|| bring(&fwd, writer_face, declare_sub(&key)));
        declarations.time(|| bring(&fwd, writer_face, undeclare_sub(&key)));
        if round.is_multiple_of(TRANSITION_EVERY) {
            let id = FaceId(1_000 + round);
            let (actions, _sink) = client(zid(0xF0));
            transitions.time(|| fwd.register(id, &actions));
            transitions.time(|| fwd.deregister(id));
        }
        round += 1;
    });

    // The structure is the build's value of the `routing-table-sharing` policy, so that one
    // instrument measures both values, each in a build that states it.
    println!(
        "table-sharing: structure={} publishers={PUBLISHERS} fan_out={FAN_OUT} \
         window={WINDOW:?} puts_routed_per_s={together:.0} with no writer {alone:.0}",
        fwd.table_sharing().id(),
    );
    println!("table-sharing: declarations {}", declarations.line());
    println!("table-sharing: face transitions {}", transitions.line());
    let off_version_together = fwd.tables.read().routes_asked_off_version();
    println!(
        "table-sharing: routes asked at a draft's inputs (asked, computed) with no writer {:?}, \
         with the writer {:?}",
        since(off_version_alone, off_version_before),
        since(off_version_together, off_version_alone),
    );
}

/// What a pair of counts `(asked, computed)` rose by from `was` to `now`.
fn since(now: (usize, usize), was: (usize, usize)) -> (usize, usize) {
    (now.0 - was.0, now.1 - was.1)
}

/// The Puts a second the `publishers` route to the `subscribers` for [`WINDOW`], each from a
/// thread of its own without pause, while this thread calls `meanwhile` again and again. Asserts
/// the population: every Put routed once and given to every subscriber.
fn routed_while(
    fwd: &Arc<RouterForwarder>,
    publishers: &[FaceId],
    subscribers: &[Arc<CountingLinkDriver>],
    meanwhile: impl FnMut(),
) -> f64 {
    routed_and_spent_while(fwd, publishers, subscribers, meanwhile).puts_per_s
}

/// What a window of [`routed_and_spent_while`] measured.
struct Routed {
    /// The Puts routed a second.
    puts_per_s: f64,
    /// The time the publishers' threads ran on a core, over the Puts they routed: what a Put
    /// cost the readers, whatever share of the host they were given. On a host other work also
    /// runs on, the Puts a second move with that work and this does not.
    cpu_ns_per_put: f64,
}

/// The time the calling thread has run on a core, in nanoseconds: the first field of its
/// `schedstat` (`Documentation/scheduler/sched-stats.rst`).
fn thread_cpu_ns() -> u64 {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat")
        .expect("the thread's schedstat (a Linux host)");
    stat.split_whitespace()
        .next()
        .and_then(|ns| ns.parse().ok())
        .expect("schedstat starts with the time run in nanoseconds")
}

/// [`routed_while`], with the time the publishers' threads ran on a core.
fn routed_and_spent_while(
    fwd: &Arc<RouterForwarder>,
    publishers: &[FaceId],
    subscribers: &[Arc<CountingLinkDriver>],
    mut meanwhile: impl FnMut(),
) -> Routed {
    for sink in subscribers {
        sink.reset();
    }
    let seen_before = fwd.data_seen();
    let routing = Arc::new(AtomicBool::new(true));
    let (done, finished) = std::sync::mpsc::channel();
    let mut threads = Vec::new();
    for &id in publishers {
        let (fwd, routing, done) = (Arc::clone(fwd), Arc::clone(&routing), done.clone());
        // Named, so that a profile of the run can be read for the readers alone
        // (`perf report --comm wz-publisher`).
        let publisher = std::thread::Builder::new().name("wz-publisher".into());
        threads.push(
            publisher
                .spawn(move || {
                    let mut sent = 0usize;
                    let ran_before = thread_cpu_ns();
                    while routing.load(Ordering::Acquire) {
                        let put =
                            wz_session_core::push_build::build_push_literal("demo/data", b"x")
                                .expect("build push");
                        bring(&fwd, id, NetworkMessage::Push(Box::new(put)));
                        sent += 1;
                    }
                    let ran = thread_cpu_ns() - ran_before;
                    done.send((sent, ran)).expect("the test is waiting");
                })
                .expect("a publisher's thread starts"),
        );
    }
    drop(done);

    let began = Instant::now();
    while began.elapsed() < WINDOW {
        meanwhile();
    }
    routing.store(false, Ordering::Release);
    let window = began.elapsed();

    let (mut total, mut ran) = (0usize, 0u64);
    for _ in publishers {
        let (sent, spent) = finished
            .recv_timeout(Duration::from_secs(60))
            .expect("every publisher finishes: one that does not is waiting for the tables");
        total += sent;
        ran += spent;
    }
    for thread in threads {
        thread.join().expect("a publisher of the router finishes");
    }
    assert_eq!(
        fwd.data_seen() - seen_before,
        total,
        "every Put was routed once"
    );
    for (s, sink) in subscribers.iter().enumerate() {
        assert_eq!(
            sink.frame_count(),
            total,
            "subscriber {s} was given every Put"
        );
    }
    Routed {
        puts_per_s: total as f64 / window.as_secs_f64(),
        cpu_ns_per_put: ran as f64 / total.max(1) as f64,
    }
}

/// How many client faces the admission instrument brings up, as many as the starved router of
/// the data-plane scaling tests admits.
const ADMITTED: u64 = 2048;

/// The admission instrument reports its writes in bands of this many faces.
const BAND: u64 = 256;

/// The phase 0 publishers and subscribers routing Puts with no writer, while idle client faces
/// are brought up between the windows, [`BAND`] at a time to [`ADMITTED`]. Every Put reads the
/// face map for the face it came from (`classify_inbound`) and the faces it goes to, so the Puts
/// routed per second against the faces up is what a lookup in the map costs a message as the map
/// grows: the read that the face map's form is chosen against (`docs/router-table-snapshots.md`,
/// section 6.6).
#[test]
#[ignore = "a measurement of what a message's reads of the face map cost as the faces grow \
            (docs/router-table-snapshots.md, section 6.6); run with --release --ignored \
            --nocapture on a build host"]
fn the_puts_routed_measured_against_the_faces_up() {
    let fwd = Arc::new(RouterForwarder::new(zid(0x01)));
    let mut subscribers = Vec::new();
    for s in 0..FAN_OUT {
        let (actions, sink) = client(zid(0xC0 + s as u8));
        fwd.register(FaceId(s), &actions);
        bring(&fwd, FaceId(s), declare_sub("demo/data"));
        subscribers.push(sink);
    }
    let mut publishers = Vec::new();
    for p in 0..PUBLISHERS {
        let id = FaceId(100 + p);
        let (actions, _sink) = client(zid(0xA0 + p as u8));
        fwd.register(id, &actions);
        publishers.push(id);
    }
    let structure = fwd.table_sharing().id();
    let mut held = Vec::new();
    for band in 0..=ADMITTED / BAND {
        let up = band * BAND;
        let routed = routed_while(&fwd, &publishers, &subscribers, || {
            std::thread::sleep(Duration::from_millis(1))
        });
        println!(
            "table-sharing: structure={structure} idle_faces={up} publishers={PUBLISHERS} \
             fan_out={FAN_OUT} puts_routed_per_s={routed:.0}"
        );
        if up == ADMITTED {
            break;
        }
        for i in up..up + BAND {
            let peer = Zid::from_slice(&(0x0010_0000 + i as u32).to_be_bytes());
            let (actions, sink) = client(peer);
            fwd.register(FaceId(10_000 + i), &actions);
            held.push((actions, sink));
        }
    }
    // The control: each band is also a later window, after millions more Puts were routed and
    // their frames recorded and let go. With every idle face gone, a rate back near the first
    // window's is the faces' doing; a rate that stays where the last band left it is the
    // sequence of windows', and the bands say nothing of the face map.
    for i in 0..ADMITTED {
        fwd.deregister(FaceId(10_000 + i));
    }
    drop(held);
    let routed = routed_while(&fwd, &publishers, &subscribers, || {
        std::thread::sleep(Duration::from_millis(1))
    });
    println!(
        "table-sharing: structure={structure} idle_faces=0 after_all_left publishers={PUBLISHERS} \
         fan_out={FAN_OUT} puts_routed_per_s={routed:.0}"
    );
}

/// What a writer's version costs the readers, apart from what its declaration does to the routes.
///
/// The phase 0 publishers and subscribers route Puts through windows of five kinds, in turn:
///
/// - `none`: no writer;
/// - `declaring`: a writer that declares and undeclares subscriptions of keys nobody puts to, as
///   in phase 0 but with no face coming up or going (a transition waits for a grace period);
/// - `declaring_elsewhere`: the same writer declaring into a second router that nobody routes
///   through, so that the readers share the host with the writer's work and not its tables;
/// - `unchanged_paced`: a writer that publishes versions which change nothing, at the rate the
///   declaring writer published in the window before, spinning between them so that it holds a
///   core as the declaring writer does;
/// - `unchanged`: the same writer without the pacing.
///
/// A version that changes nothing moves no input of a route, so what the readers lose under it is
/// what loading, holding and letting go of versions costs them, with the writer's own thread on
/// the host. What the declaring writer costs them beyond that, at the same rate of versions, is
/// what its declarations do: the path copies the versions are made of, and the routes and the
/// route caches they reach. The routes the readers computed in each window are counted beside it:
/// keys nobody puts to retire no route the Puts are served from, so the count is expected to stay
/// at zero, and a window where it does not measured something else. So are the routes asked at a
/// draft's inputs, and computed then: how often the writer routes through its own draft, with the
/// draft route memos off and on (section 6.9).
#[test]
#[ignore = "a measurement of what a busy writer's versions cost the readers \
            (docs/router-table-snapshots.md, section 6.7); run with --release --ignored \
            --nocapture on a build host"]
fn the_readers_under_a_busy_writer_measured_by_what_the_writes_change() {
    // `WZ_DRAFT_ROUTE_MEMOS` names the values of the draft route memos to measure
    // (docs/router-table-snapshots.md, section 6.9), `off` by default: `off,on` builds a scene of
    // each and runs each window kind in one, then in the other, so that the two values of one
    // kind are measured next to each other in time.
    let scenes: Vec<BusyScene> = std::env::var("WZ_DRAFT_ROUTE_MEMOS")
        .unwrap_or_else(|_| "off".into())
        .split(',')
        .map(|value| match value {
            "off" => BusyScene::new(false),
            "on" => BusyScene::new(true),
            other => panic!("WZ_DRAFT_ROUTE_MEMOS names {other:?}, which is neither off nor on"),
        })
        .collect();

    // `WZ_WRITER_WINDOWS` names the kinds to run, in order (all five by default), and
    // `WZ_WRITER_ROUNDS` how many times (3): a profile is taken of one kind at a time. The paced
    // writer keeps the declaring writer's last rate, or `WZ_WRITER_RATE` (20,000 a second) when
    // no declaring window ran before it.
    let kinds = std::env::var("WZ_WRITER_WINDOWS")
        .unwrap_or_else(|_| "none,declaring,declaring_elsewhere,unchanged_paced,unchanged".into());
    let rounds: usize = std::env::var("WZ_WRITER_ROUNDS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(3);
    let first_rate: f64 = std::env::var("WZ_WRITER_RATE")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(20_000.0);
    let mut rates = vec![first_rate; scenes.len()];
    let mut round = 0u64;
    for _ in 0..rounds {
        for kind in kinds.split(',') {
            for (scene, rate) in scenes.iter().zip(rates.iter_mut()) {
                match kind {
                    "none" => {
                        scene.window(kind, &mut || std::thread::sleep(Duration::from_millis(1)));
                    }
                    "declaring" => {
                        *rate = scene.window(kind, &mut || {
                            let key = format!("demo/churn/{}", round % 64);
                            round += 1;
                            bring(&scene.fwd, WRITER_FACE, declare_sub(&key));
                            bring(&scene.fwd, WRITER_FACE, undeclare_sub(&key));
                        });
                    }
                    "declaring_elsewhere" => {
                        scene.window(kind, &mut || {
                            let key = format!("demo/churn/{}", round % 64);
                            round += 1;
                            bring(&scene.elsewhere, WRITER_FACE, declare_sub(&key));
                            bring(&scene.elsewhere, WRITER_FACE, undeclare_sub(&key));
                        });
                    }
                    "unchanged_paced" => {
                        let interval = Duration::from_secs_f64(1.0 / rate.max(1.0));
                        let mut next = Instant::now();
                        scene.window(kind, &mut || {
                            if Instant::now() >= next {
                                next += interval;
                                scene.fwd.tables.write().publish();
                            }
                        });
                    }
                    "unchanged" => {
                        scene.window(kind, &mut || scene.fwd.tables.write().publish());
                    }
                    other => panic!("WZ_WRITER_WINDOWS names {other:?}, which is not a window"),
                }
            }
        }
    }
}

/// The face the busy writer declares on, in both routers of a [`BusyScene`].
const WRITER_FACE: FaceId = FaceId(200);

/// The routers of the busy-writer instrument for one value of the draft route memos: the routed
/// one, with the phase 0 publishers and subscribers and the writer's face, and one nobody routes
/// through, with the writer's face alone. The `declaring_elsewhere` writer does the declaring
/// writer's work in the second, so that the readers share the host with that work and not the
/// tables it writes.
struct BusyScene {
    fwd: Arc<RouterForwarder>,
    elsewhere: RouterForwarder,
    publishers: Vec<FaceId>,
    subscribers: Vec<Arc<CountingLinkDriver>>,
    draft_route_memos: bool,
    /// The faces' sessions, held for as long as the routers are.
    _faces: Vec<Arc<SessionLinkActions>>,
}

impl BusyScene {
    fn new(draft_route_memos: bool) -> Self {
        let fwd =
            Arc::new(RouterForwarder::new(zid(0x01)).with_draft_route_memos(draft_route_memos));
        let mut faces = Vec::new();
        let mut subscribers = Vec::new();
        for s in 0..FAN_OUT {
            let (actions, sink) = client(zid(0xC0 + s as u8));
            fwd.register(FaceId(s), &actions);
            bring(&fwd, FaceId(s), declare_sub("demo/data"));
            subscribers.push(sink);
            faces.push(actions);
        }
        let mut publishers = Vec::new();
        for p in 0..PUBLISHERS {
            let id = FaceId(100 + p);
            let (actions, _sink) = client(zid(0xA0 + p as u8));
            fwd.register(id, &actions);
            publishers.push(id);
            faces.push(actions);
        }
        let (writer, _writer_sink) = client(zid(0xE0));
        fwd.register(WRITER_FACE, &writer);
        let elsewhere = RouterForwarder::new(zid(0x02)).with_draft_route_memos(draft_route_memos);
        let (elsewhere_writer, _elsewhere_sink) = client(zid(0xE0));
        elsewhere.register(WRITER_FACE, &elsewhere_writer);
        faces.push(writer);
        faces.push(elsewhere_writer);
        Self {
            fwd,
            elsewhere,
            publishers,
            subscribers,
            draft_route_memos,
            _faces: faces,
        }
    }

    /// One window of `kind`: the Puts routed a second, the writes published a second (as the cell
    /// counts them: one message can be one write or several), the client routes computed in it,
    /// and the routes asked at a draft's inputs and computed then (section 6.9). Answers the writes
    /// published a second.
    fn window(&self, kind: &str, meanwhile: &mut dyn FnMut()) -> f64 {
        let off_version = || self.fwd.tables.read().routes_asked_off_version();
        let computes_before = self.fwd.client_route_computes();
        let off_version_before = off_version();
        let writes_before = self.fwd.tables.writes_published();
        let elsewhere_before = self.elsewhere.tables.writes_published();
        let began = Instant::now();
        let routed = routed_and_spent_while(
            &self.fwd,
            &self.publishers,
            &self.subscribers,
            &mut *meanwhile,
        );
        let seconds = began.elapsed().as_secs_f64();
        let writes_per_s = (self.fwd.tables.writes_published() - writes_before) as f64 / seconds;
        let elsewhere_per_s =
            (self.elsewhere.tables.writes_published() - elsewhere_before) as f64 / seconds;
        let computes = self.fwd.client_route_computes() - computes_before;
        let (asked, computed) = since(off_version(), off_version_before);
        println!(
            "readers-under-writer: structure={} draft_route_memos={} window={kind} \
             puts_routed_per_s={:.0} reader_cpu_ns_per_put={:.0} \
             writes_per_s={writes_per_s:.0} elsewhere_writes_per_s={elsewhere_per_s:.0} \
             client_route_computes={computes} routes_asked_off_version={asked} \
             routes_computed_off_version={computed}",
            self.fwd.table_sharing().id(),
            if self.draft_route_memos { "on" } else { "off" },
            routed.puts_per_s,
            routed.cpu_ns_per_put
        );
        writes_per_s
    }
}

/// The face that subscribes in the tests of a frame's writes.
const SUBSCRIBER: FaceId = FaceId(1);

/// The face that puts in the tests of a frame's writes.
const PUBLISHER: FaceId = FaceId(2);

/// A router with two client faces, [`SUBSCRIBER`] and [`PUBLISHER`]; the subscriber's link, and
/// both faces' sessions, which the test holds for as long as the router.
fn subscriber_and_publisher() -> (
    RouterForwarder,
    Arc<CountingLinkDriver>,
    [Arc<SessionLinkActions>; 2],
) {
    let fwd = RouterForwarder::new(zid(0x01));
    let (subscriber, sink) = client(zid(0xC1));
    let (publisher, _) = client(zid(0xC2));
    fwd.register(SUBSCRIBER, &subscriber);
    fwd.register(PUBLISHER, &publisher);
    (fwd, sink, [subscriber, publisher])
}

/// Declarations, withdrawals by id and a redeclaration, in an order whose result depends on it:
/// `demo/b` (id 2) and `demo/a` (id 4, declared again after id 1 withdrew it) stand at the end,
/// and `demo/c` came and went.
fn declarations_in_order() -> Vec<NetworkMessage> {
    let declare = |id: u64, keyexpr: &str| {
        NetworkMessage::Declare(Box::new(
            wz_session_core::lent_control::LentDeclaration::Subscriber {
                id,
                mapping_id: 0,
                suffix: Some(keyexpr),
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("build declare"),
        ))
    };
    let undeclare = |id: u64| {
        NetworkMessage::Declare(Box::new(
            wz_session_core::lent_control::LentDeclaration::UndeclareSubscriber { id, key: None }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back()
                .expect("a retraction"),
        ))
    };
    vec![
        declare(1, "demo/a"),
        declare(2, "demo/b"),
        undeclare(1),
        declare(3, "demo/c"),
        undeclare(3),
        declare(4, "demo/a"),
    ]
}

/// For each of `keys`, the frames a Put of it from [`PUBLISHER`] gives the subscriber's link.
fn delivered(fwd: &RouterForwarder, sink: &CountingLinkDriver, keys: &[&str]) -> Vec<usize> {
    keys.iter()
        .map(|key| {
            sink.reset();
            let put =
                wz_session_core::push_build::build_push_literal(key, b"x").expect("build push");
            bring(fwd, PUBLISHER, NetworkMessage::Push(Box::new(put)));
            sink.frame_count()
        })
        .collect()
}

/// The declarations of one frame leave the tables as the same declarations brought one frame
/// each do, withdrawals and a redeclaration among them, and are published once and not once each.
#[test]
fn a_frame_of_declarations_leaves_the_tables_as_one_frame_each_does_and_is_published_once() {
    const KEYS: [&str; 3] = ["demo/a", "demo/b", "demo/c"];

    let (one_each, one_each_sink, _one_each_faces) = subscriber_and_publisher();
    let before = one_each.tables.writes_published();
    for message in declarations_in_order() {
        bring(&one_each, SUBSCRIBER, message);
    }
    let one_each_writes = one_each.tables.writes_published() - before;

    let (one_frame, one_frame_sink, _one_frame_faces) = subscriber_and_publisher();
    let before = one_frame.tables.writes_published();
    bring_frame(&one_frame, SUBSCRIBER, declarations_in_order());
    let one_frame_writes = one_frame.tables.writes_published() - before;

    assert_eq!(
        one_each_writes, 6,
        "a frame of one declaration is one write"
    );
    assert_eq!(
        one_frame_writes, 1,
        "the declarations of one frame share one write, published once"
    );
    assert_eq!(
        one_each.client_subs_seen(),
        2,
        "demo/b and demo/a declared again stand"
    );
    assert_eq!(
        one_frame.client_subs_seen(),
        one_each.client_subs_seen(),
        "one frame holds what one frame each holds"
    );
    assert_eq!(
        delivered(&one_each, &one_each_sink, &KEYS),
        [1, 1, 0],
        "one frame each: demo/a and demo/b reach the subscriber, demo/c does not"
    );
    assert_eq!(
        delivered(&one_frame, &one_frame_sink, &KEYS),
        [1, 1, 0],
        "one frame: the same, so the frame's order was kept"
    );
}

/// A frame of more declarations than one write holds takes the tables once for each
/// [`TABLE_WRITES_PER_GUARD`] of them, and every declaration is taken.
#[test]
fn a_frame_of_more_declarations_than_a_write_holds_is_published_once_per_bound() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    let count = 2 * TABLE_WRITES_PER_GUARD + 1;
    let frame = (1..=count as u64)
        .map(|id| {
            NetworkMessage::Declare(Box::new(
                wz_session_core::lent_control::LentDeclaration::Subscriber {
                    id,
                    mapping_id: 0,
                    suffix: Some(format!("demo/bound/{id}").as_str()),
                }
                .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
                .read_back()
                .expect("build declare"),
            ))
        })
        .collect();
    let before = fwd.tables.writes_published();
    bring_frame(&fwd, SUBSCRIBER, frame);
    assert_eq!(
        fwd.tables.writes_published() - before,
        3,
        "two full writes and one for the declaration past them"
    );
    assert_eq!(
        fwd.client_subs_seen(),
        count,
        "every declaration of the frame was taken"
    );
}

/// A Put between declarations of one frame is routed by the declaration before it, which was
/// published first, and ends the write: the declaration after it takes the tables again.
#[test]
fn a_put_between_declarations_of_one_frame_is_routed_by_the_one_before_it() {
    let (fwd, sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    sink.reset();
    let alias = |id: wz_session_core::wire_id::ExprId, keyexpr: &str| {
        NetworkMessage::Declare(Box::new(
            wz_session_core::lent_control::LentDeclaration::Keyexpr {
                mapping_id: core::num::NonZero::new(id).expect("a keyexpr id"),
                suffix: keyexpr,
            }
            .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
            .read_back()
            .expect("kexpr"),
        ))
    };
    let put =
        wz_session_core::push_build::build_push_aliased(5, None, b"x").expect("build aliased push");
    let before = fwd.tables.writes_published();
    bring_frame(
        &fwd,
        PUBLISHER,
        vec![
            alias(5, "demo/a"),
            NetworkMessage::Push(Box::new(put)),
            alias(6, "demo/b"),
        ],
    );
    assert_eq!(
        sink.frame_count(),
        1,
        "the Put named the alias the frame declared before it, and reached the subscriber"
    );
    assert_eq!(
        fwd.tables.writes_published() - before,
        2,
        "the Put ended the first write, and the declaration after it took a second"
    );
}

/// A Put of `keyexpr` that the router may drop.
fn put_of(keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Push(Box::new(
        wz_session_core::push_build::build_push_literal(keyexpr, b"x").expect("build push"),
    ))
}

/// The Puts of one frame are routed under one read of the tables, and each reaches the subscriber.
/// Turned red by a frame that takes the tables again for each message it reads.
#[test]
fn the_puts_of_one_frame_are_routed_under_one_read_of_the_tables() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    let (reads, sent) = (fwd.frame_table_reads(), fwd.data_sent());
    bring_frame(&fwd, PUBLISHER, (0..5).map(|_| put_of("demo/a")).collect());
    assert_eq!(
        fwd.frame_table_reads() - reads,
        1,
        "the frame's five Puts share one read"
    );
    assert_eq!(
        fwd.data_sent() - sent,
        5,
        "every Put reached the subscriber"
    );
}

/// The Puts of one frame its receive hands a record at a time are routed under one read of the
/// tables, as a frame handed whole is, and each reaches the subscriber. Turned red by a run of the
/// tables that ends with each record and not with the frame (`FaceRead`).
#[test]
fn the_puts_of_one_frame_read_a_record_at_a_time_share_one_read_of_the_tables() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    let (reads, sent) = (fwd.frame_table_reads(), fwd.data_sent());
    bring_records(&fwd, PUBLISHER, (0..5).map(|_| put_of("demo/a")).collect());
    assert_eq!(
        fwd.frame_table_reads() - reads,
        1,
        "the frame's five Puts, read one at a time, share one read"
    );
    assert_eq!(
        fwd.data_sent() - sent,
        5,
        "every Put reached the subscriber"
    );
}

/// A declaration between the Puts of one frame ends the read: the Put after it is routed under a
/// read of its own, by the tables the declaration left. Turned red by a read kept across a write,
/// or by a Put routed by the tables from before the declaration.
#[test]
fn a_declaration_between_puts_of_one_frame_ends_the_read() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    let (reads, sent) = (fwd.frame_table_reads(), fwd.data_sent());
    let alias = NetworkMessage::Declare(Box::new(
        wz_session_core::lent_control::LentDeclaration::Keyexpr {
            mapping_id: core::num::NonZero::new(5).expect("a keyexpr id"),
            suffix: "demo/a",
        }
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .read_back()
        .expect("kexpr"),
    ));
    let aliased = NetworkMessage::Push(Box::new(
        wz_session_core::push_build::build_push_aliased(5, None, b"x").expect("aliased push"),
    ));
    bring_frame(
        &fwd,
        PUBLISHER,
        vec![put_of("demo/a"), alias, aliased, put_of("demo/a")],
    );
    assert_eq!(
        fwd.frame_table_reads() - reads,
        2,
        "one read before the declaration and one after it"
    );
    assert_eq!(
        fwd.data_sent() - sent,
        3,
        "every Put reached the subscriber, the aliased one by the alias the frame declared"
    );
}

/// A frame of more Puts than one read holds takes the tables once for each
/// [`TABLE_READS_PER_GUARD`] of them, and every Put is routed.
#[test]
fn a_frame_of_more_puts_than_a_read_holds_takes_the_tables_once_per_bound() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    bring(&fwd, SUBSCRIBER, declare_sub("demo/a"));
    let count = 2 * TABLE_READS_PER_GUARD + 1;
    let (reads, sent) = (fwd.frame_table_reads(), fwd.data_sent());
    bring_frame(
        &fwd,
        PUBLISHER,
        (0..count).map(|_| put_of("demo/a")).collect(),
    );
    assert_eq!(
        fwd.frame_table_reads() - reads,
        3,
        "two full reads and one for the Put past them"
    );
    assert_eq!(
        fwd.data_sent() - sent,
        count,
        "every Put of the frame was routed"
    );
}

/// A Put that a subscriber of the node's own session is handed ends the read, so that the call is
/// made before the next message of the frame is routed, as it was when each message took the
/// tables alone. Turned red by a run that keeps the read across a call it owes. A build that reads
/// no Put hands the subscriber none, so no call is owed.
#[cfg(feature = "pubsub-put")]
#[test]
fn a_put_owed_to_the_nodes_own_subscriber_ends_the_read() {
    let (fwd, _sink, _faces) = subscriber_and_publisher();
    let heard = Arc::new(AtomicUsize::new(0));
    let kept = Arc::clone(&heard);
    fwd.host_subscriber(
        test_entity_id(),
        "demo/own",
        Box::new(move |_view: &SampleRef<'_>| {
            kept.fetch_add(1, Ordering::AcqRel);
        }),
    );
    let reads = fwd.frame_table_reads();
    bring_frame(
        &fwd,
        PUBLISHER,
        (0..3).map(|_| put_of("demo/own")).collect(),
    );
    assert_eq!(
        heard.load(Ordering::Acquire),
        3,
        "the subscriber heard every Put"
    );
    assert_eq!(
        fwd.frame_table_reads() - reads,
        3,
        "each Put owed a call, which ended its read"
    );
}
