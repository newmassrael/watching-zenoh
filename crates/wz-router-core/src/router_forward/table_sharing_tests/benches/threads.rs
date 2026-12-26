// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the faces' threads and the writers of the router's tables cost each other while both run
//! (`docs/router-table-snapshots.md`, phase 0).
//!
//! MEASUREMENTS, run by name. Each prints its figures, and with them the population they are of (how
//! many Puts were sent, routed and given to each subscriber), and judges neither: figures whose
//! population does not hold measured something other than the sharing of the tables.
//!
//! The host's locks of a test build ask the model checker (`wz-host-sync`'s `model`) at each take
//! and release whether the calling thread is one of its runs: one read of a thread-local, which a
//! library a program links does not make and which these figures hold under both values of the
//! policy alike.

use super::*;
use std::sync::atomic::AtomicBool;

/// The publishers' threads, each a face forwarding Puts without pause.
const PUBLISHERS: u64 = 8;

/// The faces subscribed to what the publishers put: every Put is sent to each.
const FAN_OUT: u64 = 4;

/// The Puts of a window: it ends for every thread once one publisher has routed so many, so it is
/// an amount of work, and a slow host takes longer over it.
const PUTS_EACH: usize = 500_000;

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
    let alone = routed_while(&fwd, &publishers, &subscribers, None);
    let off_version_alone = fwd.tables.read().routes_asked_off_version();

    let (mut declarations, mut transitions) = (Waits::default(), Waits::default());
    let mut round = 0u64;
    let mut writer = || {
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
    };
    let together = routed_while(&fwd, &publishers, &subscribers, Some(&mut writer));

    // The structure is the build's value of the `routing-table-sharing` policy, so that one
    // instrument measures both values, each in a build that states it.
    println!(
        "table-sharing: structure={} publishers={PUBLISHERS} fan_out={FAN_OUT} \
         puts_each={PUTS_EACH} puts_routed_per_s={together:.0} with no writer {alone:.0}",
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

/// The Puts a second the `publishers` route to the `subscribers` over a window ([`PUTS_EACH`]), each
/// from a thread of its own without pause, while this thread calls `meanwhile`, where there is one,
/// again and again. Prints the population.
fn routed_while(
    fwd: &Arc<RouterForwarder>,
    publishers: &[FaceId],
    subscribers: &[Arc<CountingLinkDriver>],
    meanwhile: Option<&mut dyn FnMut()>,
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
    meanwhile: Option<&mut dyn FnMut()>,
) -> Routed {
    for sink in subscribers {
        sink.reset();
    }
    let seen_before = fwd.data_seen();
    let routing = Arc::new(AtomicBool::new(true));
    let began = Instant::now();
    let mut threads = Vec::new();
    for &id in publishers {
        let (fwd, routing) = (Arc::clone(fwd), Arc::clone(&routing));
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
                        if sent == PUTS_EACH {
                            routing.store(false, Ordering::Release);
                        }
                    }
                    (sent, thread_cpu_ns() - ran_before)
                })
                .expect("a publisher's thread starts"),
        );
    }
    if let Some(meanwhile) = meanwhile {
        while routing.load(Ordering::Acquire) {
            meanwhile();
        }
    }
    let (mut total, mut ran) = (0usize, 0u64);
    for thread in threads {
        let (sent, spent) = thread.join().expect("a publisher of the router finishes");
        total += sent;
        ran += spent;
    }
    let window = began.elapsed();
    let given: Vec<usize> = subscribers.iter().map(|sink| sink.frame_count()).collect();
    println!(
        "table-sharing: population puts_sent={total} routed={} given_to_each_subscriber={given:?}",
        fwd.data_seen() - seen_before,
    );
    Routed {
        puts_per_s: total as f64 / window.as_secs_f64(),
        cpu_ns_per_put: ran as f64 / total.max(1) as f64,
    }
}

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
        let routed = routed_while(&fwd, &publishers, &subscribers, None);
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
    let routed = routed_while(&fwd, &publishers, &subscribers, None);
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
        .map(|value| memos_on(value).expect("WZ_DRAFT_ROUTE_MEMOS names `off` and `on` alone"))
        .map(BusyScene::new)
        .collect();

    // `WZ_WRITER_WINDOWS` names the kinds to run, in order (all five by default), and
    // `WZ_WRITER_ROUNDS` how many times (3): a profile is taken of one kind at a time. The paced
    // writer keeps the declaring writer's last rate, or `WZ_WRITER_RATE` (20,000 a second) when
    // no declaring window ran before it.
    let kinds: Vec<(&str, Writer)> = std::env::var("WZ_WRITER_WINDOWS")
        .unwrap_or_else(|_| "none,declaring,declaring_elsewhere,unchanged_paced,unchanged".into())
        .split(',')
        .map(|name| Writer::named(name).expect("WZ_WRITER_WINDOWS names the five kinds alone"))
        .collect();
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
        for &(name, kind) in &kinds {
            for (scene, rate) in scenes.iter().zip(rates.iter_mut()) {
                match kind {
                    Writer::None => {
                        scene.window(name, None);
                    }
                    Writer::Declaring => {
                        *rate = scene.window(
                            name,
                            Some(&mut || {
                                let key = format!("demo/churn/{}", round % 64);
                                round += 1;
                                bring(&scene.fwd, WRITER_FACE, declare_sub(&key));
                                bring(&scene.fwd, WRITER_FACE, undeclare_sub(&key));
                            }),
                        );
                    }
                    Writer::DeclaringElsewhere => {
                        scene.window(
                            name,
                            Some(&mut || {
                                let key = format!("demo/churn/{}", round % 64);
                                round += 1;
                                bring(&scene.elsewhere, WRITER_FACE, declare_sub(&key));
                                bring(&scene.elsewhere, WRITER_FACE, undeclare_sub(&key));
                            }),
                        );
                    }
                    Writer::UnchangedPaced => {
                        let interval = Duration::from_secs_f64(1.0 / rate.max(1.0));
                        let mut next = Instant::now();
                        scene.window(
                            name,
                            Some(&mut || {
                                if Instant::now() >= next {
                                    next += interval;
                                    scene.fwd.tables.write().publish();
                                }
                            }),
                        );
                    }
                    Writer::Unchanged => {
                        scene.window(name, Some(&mut || scene.fwd.tables.write().publish()));
                    }
                }
            }
        }
    }
}

/// Whether the draft route memos are on, by the name of their value; none for another name.
fn memos_on(value: &str) -> Option<bool> {
    match value {
        "off" => Some(false),
        "on" => Some(true),
        _ => None,
    }
}

/// What writes beside the readers in a window of the busy-writer instrument.
#[derive(Clone, Copy)]
enum Writer {
    None,
    Declaring,
    DeclaringElsewhere,
    UnchangedPaced,
    Unchanged,
}

impl Writer {
    const NAMED: [(&'static str, Self); 5] = [
        ("none", Self::None),
        ("declaring", Self::Declaring),
        ("declaring_elsewhere", Self::DeclaringElsewhere),
        ("unchanged_paced", Self::UnchangedPaced),
        ("unchanged", Self::Unchanged),
    ];

    /// The kind of this name, with it; none for another name.
    fn named(name: &str) -> Option<(&'static str, Self)> {
        Self::NAMED.into_iter().find(|(named, _)| *named == name)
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
    fn window(&self, kind: &str, meanwhile: Option<&mut dyn FnMut()>) -> f64 {
        let off_version = || self.fwd.tables.read().routes_asked_off_version();
        let computes_before = self.fwd.client_route_computes();
        let off_version_before = off_version();
        let writes_before = self.fwd.tables.writes_published();
        let elsewhere_before = self.elsewhere.tables.writes_published();
        let began = Instant::now();
        let routed =
            routed_and_spent_while(&self.fwd, &self.publishers, &self.subscribers, meanwhile);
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
