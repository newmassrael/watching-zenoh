// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zenoh`, the edges of two peers' exchanges over a TCP link on the cooperative engine:
//! sessions of upstream's crate (`up_zenoh`) and of wz's on the cooperative engine (`wz_zenoh`)
//! in one process, one listening and one dialling it on the loopback, for every pair of crates,
//! and what each does compared with what two upstream peers do.
//!
//! * A payload of a mebibyte, far above a batch, so it crosses in fragments and is rejoined: a put,
//!   the value of a get and its reply, each way.
//! * A subscriber slower than its publisher: under `CongestionControl::Block` the publisher is
//!   held back to the subscriber's pace and nothing is lost; under `Drop` (the CONTROL that the
//!   measure reads a publisher that is not held back) it runs ahead and loses what did not fit.
//!   What is compared is the category, whether the publisher ran ahead and whether anything was
//!   lost, not the times.
//! * A get's timeout and its consolidation: a queryable that holds the query and never answers
//!   ends the get by the get's timeout with upstream's `Timeout` error; and three replies on one
//!   key, sent out of the order of their timestamps, are handed as each of the four modes says.
//! * A get in flight when a session closes, the asker's own or the queryable's holding the query:
//!   whether the get ends at the close, and with what: wz's says a link lost, which upstream's does
//!   not.
//!
//! Each transcript is said in words that do not name the crates, so a line of the cooperative
//! engine's that differs from upstream's is a difference of behaviour, named by the line.
//!
//! The scenarios wait on declarations crossing the link and measure a publisher's pace, so the
//! tests of this binary take one lock.

#![cfg(target_os = "linux")]

use std::{
    net::{Ipv4Addr, TcpListener},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::Receiver,
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

static LOCK: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// How long one exchange is waited for: the declarations of the other session cross the link
/// first, so a put or a get is made again until it is handed over. A guard against a hang, by
/// which no outcome is judged.
const WAIT: Duration = Duration::from_secs(10);

/// The size of the large payload: a mebibyte, sixteen times zenoh's largest batch.
const LARGE: usize = 1 << 20;

/// The publications of the pace scenario: their number, their size (half a batch, so none is
/// fragmented) and how long the slow subscriber takes over each. Together they are twenty-five
/// mebibytes, several times what the sockets and the queues of either crate hold, so a blocking
/// publisher finishes only once the subscriber has read most of them. The subscriber's delay is
/// ten times the longest a dropping publisher waits for room before it drops (zenoh's
/// `congestion_control/drop/wait_before_drop`, a millisecond), so a dropping publisher finishes
/// while the subscriber has read a tenth.
const PACED: usize = 800;
const PACED_SIZE: usize = 32 * 1024;
const PACED_DELAY: Duration = Duration::from_millis(10);

/// The consolidation modes of a get, said in words that do not name the crates.
#[derive(Clone, Copy, Debug)]
enum Mode {
    None,
    Monotonic,
    Latest,
    Auto,
}

/// How a get ended: when its replies were handed in full, with what was handed, or still open
/// when it was given up on, with what was handed until then.
enum Ended {
    At(Instant, Vec<String>),
    Open(Vec<String>),
}

/// A get in flight: waited on for at most the duration given.
type Asked = Box<dyn FnOnce(Duration) -> Ended>;

/// A session of one of the two crates, as the scenarios drive it.
trait Peer {
    /// The number of peers the session counts.
    fn peers(&self) -> usize;
    /// Subscribe to `key`, and the payload of each sample.
    fn subscribe(&mut self, key: &str) -> Receiver<Vec<u8>>;
    /// Subscribe to `key` taking [`PACED_DELAY`] over each sample larger than a byte, and the
    /// number of those samples, and of the one-byte ones, handed so far.
    fn subscribe_slowly(&mut self, key: &str) -> (Arc<AtomicUsize>, Arc<AtomicUsize>);
    /// Put `body` on `key`, under `CongestionControl::Block` when `block`, else `Drop`.
    fn put(&self, key: &str, body: &[u8], block: bool);
    /// Answer the queries on `key` with `reply`, and the value of each query (empty for none).
    fn answer(&mut self, key: &str, reply: &[u8]) -> Receiver<Vec<u8>>;
    /// Answer each query on `key` with three replies on `key`, `second`, `first` and `third`,
    /// stamped by the session's clock in the order of their names.
    fn answer_out_of_order(&mut self, key: &str);
    /// Hold every query on `key` unanswered until the session closes, and tell each one held.
    fn hold_queries(&mut self, key: &str) -> Receiver<()>;
    /// Ask `key` with `value`, and the payload of the first reply if one comes within half a
    /// second.
    fn get(&self, key: &str, value: &[u8]) -> Option<Vec<u8>>;
    /// Ask `key` in `mode` with `timeout`, and the get, each reply said as its payload's text
    /// (`error <text>` for an error).
    fn ask(&self, key: &str, mode: Mode, timeout: Duration) -> Asked;
    /// Close the session.
    fn close(self: Box<Self>);
}

macro_rules! peer {
    ($name:ident, $z:ident) => {
        mod $name {
            use std::sync::{
                atomic::{AtomicUsize, Ordering},
                mpsc, Arc, Mutex,
            };
            use std::time::{Duration, Instant};

            use $z::{
                qos::CongestionControl,
                query::{ConsolidationMode, Query},
                Config, Session, Wait,
            };

            use super::{Asked, Ended, Mode};

            pub struct Node {
                session: Session,
                /// The subscribers, queryables and held queries the scenario made, kept to its end.
                held: Vec<Box<dyn std::any::Any>>,
            }

            /// A peer that listens on `listen` and dials `connect`, and scouts for nobody.
            pub fn open(listen: Option<&str>, connect: Option<&str>) -> Node {
                let endpoints = |endpoint: Option<&str>| match endpoint {
                    Some(endpoint) => format!(r#"["{endpoint}"]"#),
                    None => "[]".to_owned(),
                };
                let config = Config::from_json5(&format!(
                    r#"{{ mode: "peer",
                          listen: {{ endpoints: {} }},
                          connect: {{ endpoints: {} }},
                          scouting: {{ multicast: {{ enabled: false }} }} }}"#,
                    endpoints(listen),
                    endpoints(connect)
                ))
                .expect("a configuration zenoh reads");
                Node {
                    session: $z::open(config).wait().expect("opens"),
                    held: Vec::new(),
                }
            }

            fn sender<T: Send + 'static>() -> (Mutex<mpsc::Sender<T>>, mpsc::Receiver<T>) {
                let (sender, told) = mpsc::channel();
                (Mutex::new(sender), told)
            }

            fn text(bytes: &$z::bytes::ZBytes) -> String {
                String::from_utf8_lossy(&bytes.to_bytes()).into_owned()
            }

            impl super::Peer for Node {
                fn peers(&self) -> usize {
                    self.session.info().peers_zid().wait().count()
                }

                fn subscribe(&mut self, key: &str) -> mpsc::Receiver<Vec<u8>> {
                    let (sender, told) = sender();
                    let subscriber = self
                        .session
                        .declare_subscriber(key)
                        .callback(move |sample| {
                            let _ = sender
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .send(sample.payload().to_bytes().into_owned());
                        })
                        .wait()
                        .expect("declares");
                    self.held.push(Box::new(subscriber));
                    told
                }

                fn subscribe_slowly(&mut self, key: &str) -> (Arc<AtomicUsize>, Arc<AtomicUsize>) {
                    let (paced, probes) =
                        (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
                    let (counted, probed) = (Arc::clone(&paced), Arc::clone(&probes));
                    let subscriber = self
                        .session
                        .declare_subscriber(key)
                        .callback(move |sample| {
                            if sample.payload().len() > 1 {
                                std::thread::sleep(super::PACED_DELAY);
                                counted.fetch_add(1, Ordering::SeqCst);
                            } else {
                                probed.fetch_add(1, Ordering::SeqCst);
                            }
                        })
                        .wait()
                        .expect("declares");
                    self.held.push(Box::new(subscriber));
                    (paced, probes)
                }

                fn put(&self, key: &str, body: &[u8], block: bool) {
                    let control = if block {
                        CongestionControl::Block
                    } else {
                        CongestionControl::Drop
                    };
                    self.session
                        .put(key, body.to_vec())
                        .congestion_control(control)
                        .wait()
                        .expect("puts");
                }

                fn answer(&mut self, key: &str, reply: &[u8]) -> mpsc::Receiver<Vec<u8>> {
                    let (sender, told) = sender();
                    let (reply, reply_key) = (reply.to_vec(), key.to_owned());
                    let queryable = self
                        .session
                        .declare_queryable(key)
                        .callback(move |query| {
                            let value = query
                                .payload()
                                .map_or_else(Vec::new, |value| value.to_bytes().into_owned());
                            let _ = sender.lock().unwrap_or_else(|e| e.into_inner()).send(value);
                            // A reply that is refused is seen as a get that is never answered.
                            let _ = query.reply(reply_key.as_str(), reply.clone()).wait();
                        })
                        .wait()
                        .expect("declares");
                    self.held.push(Box::new(queryable));
                    told
                }

                fn answer_out_of_order(&mut self, key: &str) {
                    let (clock, reply_key) = (self.session.clone(), key.to_owned());
                    let queryable = self
                        .session
                        .declare_queryable(key)
                        .callback(move |query| {
                            let stamps: Vec<_> = (0..3).map(|_| clock.new_timestamp()).collect();
                            for (name, stamp) in [
                                ("second", stamps[1]),
                                ("first", stamps[0]),
                                ("third", stamps[2]),
                            ] {
                                let _ = query
                                    .reply(reply_key.as_str(), name)
                                    .timestamp(stamp)
                                    .wait();
                            }
                        })
                        .wait()
                        .expect("declares");
                    self.held.push(Box::new(queryable));
                }

                fn hold_queries(&mut self, key: &str) -> mpsc::Receiver<()> {
                    let (sender, told) = sender();
                    let holding: Arc<Mutex<Vec<Query>>> = Arc::default();
                    let kept = Arc::clone(&holding);
                    let queryable = self
                        .session
                        .declare_queryable(key)
                        .callback(move |query| {
                            kept.lock().unwrap_or_else(|e| e.into_inner()).push(query);
                            let _ = sender.lock().unwrap_or_else(|e| e.into_inner()).send(());
                        })
                        .wait()
                        .expect("declares");
                    self.held.push(Box::new(queryable));
                    self.held.push(Box::new(holding));
                    told
                }

                fn get(&self, key: &str, value: &[u8]) -> Option<Vec<u8>> {
                    let replies = self
                        .session
                        .get(key)
                        .payload(value.to_vec())
                        .wait()
                        .expect("asks");
                    let reply = replies
                        .recv_timeout(Duration::from_millis(500))
                        .ok()
                        .flatten()?;
                    reply
                        .result()
                        .ok()
                        .map(|sample| sample.payload().to_bytes().into_owned())
                }

                fn ask(&self, key: &str, mode: Mode, timeout: Duration) -> Asked {
                    let mode = match mode {
                        Mode::None => ConsolidationMode::None,
                        Mode::Monotonic => ConsolidationMode::Monotonic,
                        Mode::Latest => ConsolidationMode::Latest,
                        Mode::Auto => ConsolidationMode::Auto,
                    };
                    let replies = self
                        .session
                        .get(key)
                        .consolidation(mode)
                        .timeout(timeout)
                        .wait()
                        .expect("asks");
                    Box::new(move |within: Duration| {
                        let deadline = Instant::now() + within;
                        let mut seen = Vec::new();
                        loop {
                            match replies.recv_deadline(deadline) {
                                Ok(Some(reply)) => seen.push(match reply.result() {
                                    Ok(sample) => text(sample.payload()),
                                    Err(error) => format!("error {}", text(error.payload())),
                                }),
                                Ok(None) => return Ended::Open(seen),
                                Err(_) => return Ended::At(Instant::now(), seen),
                            }
                        }
                    })
                }

                fn close(self: Box<Self>) {
                    let Node { session, held } = *self;
                    session.close().wait().expect("closes");
                    drop(held);
                }
            }
        }
    };
}

peer!(up, up_zenoh);
peer!(wz, wz_zenoh);

/// The crate a session of the scenario is of.
#[derive(Clone, Copy, Debug)]
enum Crate {
    Up,
    Wz,
}

/// Every pair of crates, the listener first.
const PAIRS: [(Crate, Crate); 4] = [
    (Crate::Up, Crate::Up),
    (Crate::Up, Crate::Wz),
    (Crate::Wz, Crate::Up),
    (Crate::Wz, Crate::Wz),
];

/// A TCP port of the loopback nothing listens on, that the kernel never picks for a socket that
/// binds port 0, and that no call of this function gives twice (see
/// `../differential/tests/zenoh_api_session.rs`).
fn free_port() -> u16 {
    use std::sync::atomic::AtomicU16;
    static NEXT: AtomicU16 = AtomicU16::new(0);
    loop {
        let offset = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = 31_000 + ((std::process::id() % 4_000) as u16 + offset) % 9_000;
        if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok() {
            return port;
        }
    }
}

/// A peer of `listener` that listens on the loopback and a peer of `dialler` that dials it, once
/// each counts a peer; a guard of [`WAIT`] against a pair that never links, which the transcript
/// then says.
fn linked(listener: Crate, dialler: Crate) -> (Box<dyn Peer>, Box<dyn Peer>) {
    let endpoint = format!("tcp/127.0.0.1:{}", free_port());
    let open = |of: Crate, listen: Option<&str>, connect: Option<&str>| -> Box<dyn Peer> {
        match of {
            Crate::Up => Box::new(up::open(listen, connect)),
            Crate::Wz => Box::new(wz::open(listen, connect)),
        }
    };
    let listening = open(listener, Some(&endpoint), None);
    let dialling = open(dialler, None, Some(&endpoint));
    let deadline = Instant::now() + WAIT;
    while (listening.peers() == 0 || dialling.peers() == 0) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    (listening, dialling)
}

/// `act` again every tenth of a second until `told` is handed something, and what it was first
/// handed.
fn until_told<T>(mut act: impl FnMut(), told: &Receiver<T>) -> Option<T> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        act();
        if let Ok(seen) = told.recv_timeout(Duration::from_millis(100)) {
            return Some(seen);
        }
    }
    None
}

/// What `seen` is of `sent`, in words that do not name the crates.
fn handed(seen: Option<Vec<u8>>, sent: &[u8]) -> String {
    match seen {
        None => "never handed over".to_owned(),
        Some(bytes) if bytes == sent => "handed over whole".to_owned(),
        Some(bytes) => format!("{} other bytes", bytes.len()),
    }
}

/// Every pair of crates run through `transcript`: the upstream pair's first, held to `expected`,
/// then every other pair's held to it.
fn held_to_upstream(
    what: &str,
    expected: &[&str],
    transcript: impl Fn(Crate, Crate, &str) -> Vec<String>,
) {
    held_to(what, expected, |_| expected, transcript);
}

/// Every pair of crates run through `transcript`: the upstream pair's first, held to `upstream`,
/// then every other pair's, held to what `of_dialler` says of a pair with that dialler.
fn held_to<'a>(
    what: &str,
    upstream: &[&str],
    of_dialler: impl Fn(Crate) -> &'a [&'a str],
    transcript: impl Fn(Crate, Crate, &str) -> Vec<String>,
) {
    let reference = transcript(Crate::Up, Crate::Up, "up-up");
    assert_eq!(
        reference, upstream,
        "{what}: two upstream peers over a link"
    );
    for (listener, dialler) in &PAIRS[1..] {
        let tag = format!("{listener:?}-{dialler:?}").to_lowercase();
        assert_eq!(
            transcript(*listener, *dialler, &tag),
            of_dialler(*dialler),
            "{what}: {listener:?} listening, {dialler:?} dialling"
        );
    }
}

/// A listener and a dialler, linked; each way, what a put of [`LARGE`] bytes, the value of a get
/// of that size and its reply of that size were handed.
fn large(listener: Crate, dialler: Crate, tag: &str) -> Vec<String> {
    let (mut listening, mut dialling) = linked(listener, dialler);
    let mut out = Vec::new();
    for (way, from_listener) in [
        ("listener to dialler", true),
        ("dialler to listener", false),
    ] {
        let (sender, receiver) = if from_listener {
            (&mut listening, &mut dialling)
        } else {
            (&mut dialling, &mut listening)
        };
        let key = |what: &str| format!("diff/coop/large/{tag}/{}/{what}", u8::from(from_listener));
        let body: Vec<u8> = (0..LARGE).map(|i| (i % 251) as u8).collect();
        let reply: Vec<u8> = (0..LARGE).map(|i| (i % 241) as u8).collect();

        let put = key("put");
        let told = receiver.subscribe(&put);
        let seen = until_told(|| sender.put(&put, &body, true), &told);
        out.push(format!(
            "{way}, a put of a mebibyte: {}",
            handed(seen, &body)
        ));

        let asked = key("query");
        let values = receiver.answer(&asked, &reply);
        let mut replied = None;
        let value = until_told(
            || {
                if replied.is_none() {
                    replied = sender.get(&asked, &body);
                }
            },
            &values,
        );
        out.push(format!(
            "{way}, the value of a get of a mebibyte: {}",
            handed(value, &body)
        ));
        let deadline = Instant::now() + WAIT;
        while replied.is_none() && Instant::now() < deadline {
            replied = sender.get(&asked, &body);
        }
        out.push(format!(
            "{way}, its reply of a mebibyte: {}",
            handed(replied, &reply)
        ));
    }
    listening.close();
    dialling.close();
    out
}

const LARGE_LINES: [&str; 6] = [
    "listener to dialler, a put of a mebibyte: handed over whole",
    "listener to dialler, the value of a get of a mebibyte: handed over whole",
    "listener to dialler, its reply of a mebibyte: handed over whole",
    "dialler to listener, a put of a mebibyte: handed over whole",
    "dialler to listener, the value of a get of a mebibyte: handed over whole",
    "dialler to listener, its reply of a mebibyte: handed over whole",
];

#[test]
fn a_mebibyte_crosses_in_fragments_each_way_as_between_two_upstream_peers() {
    let _g = serial();
    held_to_upstream("a mebibyte", &LARGE_LINES, large);
}

/// A listener that publishes [`PACED`] puts as fast as it is let to a dialler whose subscriber
/// takes [`PACED_DELAY`] over each, under `Block` and then under `Drop`: whether the
/// publisher ran ahead (it finished while the subscriber had read less than a quarter) and whether
/// anything was lost.
fn paced(listener: Crate, dialler: Crate, tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (control, block) in [("Block", true), ("Drop", false)] {
        let (publishing, mut subscribing) = linked(listener, dialler);
        let key = format!("diff/coop/paced/{tag}/{control}");
        let (read, probes) = subscribing.subscribe_slowly(&key);
        let deadline = Instant::now() + WAIT;
        while probes.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            publishing.put(&key, b"p", true);
            std::thread::sleep(Duration::from_millis(100));
        }
        let body = vec![0x5a; PACED_SIZE];
        for _ in 0..PACED {
            publishing.put(&key, &body, block);
        }
        let when_done = read.load(Ordering::SeqCst);
        // Read until a second passes with nothing more handed, or the guard.
        let deadline = Instant::now() + WAIT * 3;
        let mut last = usize::MAX;
        while read.load(Ordering::SeqCst) != last && Instant::now() < deadline {
            last = read.load(Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(1));
        }
        let lost = PACED - read.load(Ordering::SeqCst);
        out.push(format!(
            "under {control}, the publisher {}",
            if when_done * 4 < PACED {
                "ran ahead of the subscriber"
            } else {
                "was held to the subscriber's pace"
            }
        ));
        out.push(format!(
            "under {control}, {}",
            if lost == 0 {
                "nothing was lost"
            } else {
                "some puts were lost"
            }
        ));
        publishing.close();
        subscribing.close();
    }
    out
}

const PACED_LINES: [&str; 4] = [
    "under Block, the publisher was held to the subscriber's pace",
    "under Block, nothing was lost",
    "under Drop, the publisher ran ahead of the subscriber",
    "under Drop, some puts were lost",
];

#[test]
fn a_slow_subscriber_holds_a_blocking_publisher_back_as_an_upstream_one_does() {
    let _g = serial();
    held_to_upstream("a slow subscriber", &PACED_LINES, paced);
}

/// When a get ended against `since`, in words that do not name the crates: within `early` of it,
/// within `late` of it, or not within `late`.
fn ended(asked: Asked, since: Instant, early: Duration, late: Duration) -> String {
    match asked(late + Duration::from_secs(1)) {
        Ended::At(at, seen) => {
            let after = at.saturating_duration_since(since);
            let when = if after < early {
                "early"
            } else if after <= late {
                "in time"
            } else {
                "late"
            };
            format!("ended {when}, handed [{}]", seen.join(", "))
        }
        Ended::Open(seen) => format!("never ended, handed [{}]", seen.join(", ")),
    }
}

/// A listener and a dialler, linked, the dialler asking the listener: a get of half a second's
/// timeout to a queryable that holds it, and a get in each consolidation mode to a queryable that
/// answers three replies on one key out of the order of their timestamps.
fn queries(listener: Crate, dialler: Crate, tag: &str) -> Vec<String> {
    let (mut answering, asking) = linked(listener, dialler);
    let mut out = Vec::new();

    let held = format!("diff/coop/queries/{tag}/held");
    let told = answering.hold_queries(&held);
    // The queryable's declaration crosses first: a get is made until the queryable holds one.
    let deadline = Instant::now() + WAIT;
    while told.try_recv().is_err() && Instant::now() < deadline {
        let _ =
            asking.ask(&held, Mode::None, Duration::from_millis(100))(Duration::from_millis(300));
    }
    let timeout = Duration::from_millis(500);
    let since = Instant::now();
    let asked = asking.ask(&held, Mode::None, timeout);
    out.push(format!(
        "a get of half a second to a queryable that holds it: {}",
        ended(asked, since, timeout * 4 / 5, timeout * 6)
    ));

    let three = format!("diff/coop/queries/{tag}/three");
    answering.answer_out_of_order(&three);
    let deadline = Instant::now() + WAIT;
    while asking.get(&three, b"").is_none() && Instant::now() < deadline {}
    for mode in [Mode::None, Mode::Monotonic, Mode::Latest, Mode::Auto] {
        let since = Instant::now();
        let asked = asking.ask(&three, mode, Duration::from_secs(5));
        out.push(format!(
            "consolidation {mode:?}: {}",
            ended(asked, since, Duration::ZERO, Duration::from_secs(5))
        ));
    }
    answering.close();
    asking.close();
    out
}

const QUERY_LINES: [&str; 5] = [
    "a get of half a second to a queryable that holds it: ended in time, handed [error Timeout]",
    "consolidation None: ended in time, handed [second, first, third]",
    "consolidation Monotonic: ended in time, handed [second, third]",
    "consolidation Latest: ended in time, handed [third]",
    "consolidation Auto: ended in time, handed [third]",
];

#[test]
fn a_gets_timeout_and_consolidation_modes_hand_what_upstreams_do() {
    let _g = serial();
    held_to_upstream("a timeout and the consolidations", &QUERY_LINES, queries);
}

/// A listener and a dialler, linked, the dialler asking the listener's queryable that holds the
/// query, with a timeout of ten seconds: how the get ends when the asker's session closes, and,
/// on a fresh pair, when the queryable's session closes.
fn closing(listener: Crate, dialler: Crate, tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    for asker_closes in [true, false] {
        let (mut answering, asking) = linked(listener, dialler);
        let key = format!("diff/coop/closing/{tag}/{}", u8::from(asker_closes));
        let told = answering.hold_queries(&key);
        let mut asked = None;
        let deadline = Instant::now() + WAIT;
        while asked.is_none() && Instant::now() < deadline {
            let get = asking.ask(&key, Mode::None, Duration::from_secs(10));
            if told.recv_timeout(Duration::from_millis(300)).is_ok() {
                asked = Some(get);
            }
        }
        let (closed, open, who) = if asker_closes {
            (asking, answering, "the asker's")
        } else {
            (answering, asking, "the queryable's")
        };
        let Some(asked) = asked else {
            out.push(format!("{who} session: the queryable was never asked"));
            closed.close();
            open.close();
            continue;
        };
        closed.close();
        let since = Instant::now();
        out.push(format!(
            "{who} session closed, the get {}",
            ended(asked, since, Duration::ZERO, Duration::from_secs(2))
        ));
        open.close();
    }
    out
}

const CLOSING_LINES: [&str; 2] = [
    "the asker's session closed, the get ended in time, handed []",
    "the queryable's session closed, the get ended in time, handed []",
];

/// [`CLOSING_LINES`] of an asker of wz's, whose get says that the link it was asked on went with the
/// answer's end owed.
const CLOSING_LINES_OF_WZ: [&str; 2] = [
    CLOSING_LINES[0],
    "the queryable's session closed, the get ended in time, handed [error Link lost]",
];

/// A get in flight ends at the close of either session, as upstream's does. Where the queryable's
/// closes, upstream's get ends as one answered whole does
/// (`zenoh/src/net/routing/dispatcher/queries.rs` @ `fn finalize_pending_queries(`), and wz's is
/// first told by an error that its link was lost, as both tell a deadline (`get-tells-cut-short`).
/// Turned red by a get that outlives the close, by one told of its own session's, or by a wz asker
/// told nothing.
#[test]
fn a_get_in_flight_ends_at_a_close_as_upstreams_does() {
    let _g = serial();
    let of_asker = |asker: Crate| match asker {
        Crate::Up => &CLOSING_LINES[..],
        Crate::Wz => &CLOSING_LINES_OF_WZ[..],
    };
    held_to("a get across a close", &CLOSING_LINES, of_asker, closing);
}
