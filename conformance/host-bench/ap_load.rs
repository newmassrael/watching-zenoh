// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The load program of the AP superiority matrix (docs/ap-superiority-matrix.md): the workloads
//! upstream's example programs do not drive, written against the zenoh API and built from this one
//! source against upstream zenoh and against wz-zenoh, so that both arms run the same program.
//! It is one of `WZ_PARITY_PROGRAMS` of `scripts/lib/z8_upstream_suite.py`, generated into the
//! examples package of each arm beside upstream's programs, and `scripts/host-bench/ap_matrix.py`
//! runs it.
//!
//! The first argument is the role; the session's arguments are upstream's (`CommonArgs`):
//!
//! * `flows-sink` subscribes to `ap/flows/**`, reports its delivery rate and echoes each probe
//!   on `ap/flows-echo`.
//! * `flows-drive` publishes on `--keys` keys `ap/flows/<i>` at mixed rates (every hundredth
//!   key back to back, every tenth of the others at 100 Hz, the rest at 10 Hz) and a probe every
//!   `--probe-us` on the paced keys in turn, and reports each probe's round trip. With
//!   `--paced-only` the keys published back to back are left out, so the probes ride a fixed
//!   offered load and their round trips are the router's, not the depth of a full queue.
//! * `query-serve` answers every query on `ap/query` with one reply of `--payload-size` bytes.
//! * `query-get` times `--samples` queries one at a time after `--warmup` seconds, then counts
//!   the queries it completes in `--window` seconds with `--inflight` of them outstanding.
//! * `churn-watch` subscribes to the liveliness tokens `ap/churn/**` and reports the rate at which
//!   tokens are dropped.
//! * `churn-declare` declares and undeclares a token on `ap/churn/<i % keys>` in a loop.
//!
//! What the runner reads is one line per figure, `ap <figure> <value>`, and `ap error <why>`
//! before a non-zero exit.

use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{sync_channel, RecvTimeoutError},
        Arc,
    },
    time::{Duration, Instant},
};

use clap::Parser;
use zenoh::{
    pubsub::Publisher,
    qos::CongestionControl,
    query::{ConsolidationMode, QueryTarget},
    sample::{Sample, SampleKind},
    Config, Session, Wait,
};
use zenoh_examples::CommonArgs;

/// The interval of a rate report: a window of a few seconds holds several of them.
const REPORT: Duration = Duration::from_millis(500);
/// The first byte of a probe; a load message starts with 0.
const PROBE: u8 = 1;

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    FlowsSink,
    FlowsDrive,
    QueryServe,
    QueryGet,
    ChurnWatch,
    ChurnDeclare,
}

#[derive(Parser, Debug)]
struct Args {
    /// The side of the workload this process plays.
    #[arg(value_enum)]
    role: Role,
    /// flows-drive, churn-declare: the number of keys.
    #[arg(long, default_value = "1000")]
    keys: usize,
    /// flows-drive, query-serve: the bytes of a load message or of a reply.
    #[arg(short, long, default_value = "8")]
    payload_size: usize,
    /// flows-drive: the microseconds between two probes.
    #[arg(long, default_value = "1000")]
    probe_us: u64,
    /// flows-drive: publish the paced keys alone, none back to back.
    #[arg(long)]
    paced_only: bool,
    /// query-get: the seconds of queries before the timed ones.
    #[arg(short, long, default_value = "1")]
    warmup: f64,
    /// query-get: the queries timed one at a time.
    #[arg(short = 'n', long, default_value = "10000")]
    samples: usize,
    /// query-get: the seconds of the rate phase, none when 0.
    #[arg(long, default_value = "10")]
    window: f64,
    /// query-get: the queries outstanding in the rate phase.
    #[arg(long, default_value = "16")]
    inflight: usize,
    /// query-get: the milliseconds a query may take.
    #[arg(long, default_value = "5000")]
    timeout_ms: u64,
    #[command(flatten)]
    common: CommonArgs,
}

fn main() {
    zenoh::init_log_from_env_or("error");
    let args = Args::parse();
    let session = zenoh::open(Config::from(&args.common))
        .wait()
        .unwrap_or_else(|e| fail(format!("the session did not open: {e}")));
    match args.role {
        Role::FlowsSink => flows_sink(&session),
        Role::FlowsDrive => flows_drive(&session, &args),
        Role::QueryServe => query_serve(&session, &args),
        Role::QueryGet => query_get(&session, &args),
        Role::ChurnWatch => churn_watch(&session),
        Role::ChurnDeclare => churn_declare(&session, &args),
    }
}

fn fail(why: String) -> ! {
    println!("ap error {why}");
    std::process::exit(1)
}

/// Prints the rate of `count` every REPORT, for ever.
fn report(figure: &str, count: &AtomicU64) -> ! {
    let mut last = Instant::now();
    let mut seen = count.load(Ordering::Relaxed);
    loop {
        std::thread::sleep(REPORT);
        let now = Instant::now();
        let total = count.load(Ordering::Relaxed);
        let rate = (total - seen) as f64 / (now - last).as_secs_f64();
        println!("ap {figure} {rate:.1}");
        last = now;
        seen = total;
    }
}

/// The nanoseconds since `epoch` a probe was sent at, or None for a load message.
fn probe_time(bytes: &[u8]) -> Option<u64> {
    match bytes {
        [PROBE, rest @ ..] if rest.len() == 8 => {
            let mut sent = [0u8; 8];
            sent.copy_from_slice(rest);
            Some(u64::from_le_bytes(sent))
        }
        _ => None,
    }
}

fn probe(epoch: Instant) -> Vec<u8> {
    let mut bytes = vec![PROBE];
    bytes.extend_from_slice(&(epoch.elapsed().as_nanos() as u64).to_le_bytes());
    bytes
}

fn put(publisher: &Publisher<'_>, payload: Vec<u8>) {
    if let Err(e) = publisher.put(payload).wait() {
        fail(format!("a put was refused: {e}"));
    }
}

fn flows_sink(session: &Session) {
    let count = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&count);
    // The echo is published from this thread, not from the callback, and a probe the queue has no
    // room for is dropped rather than waited for: a slow echo costs probes, never the delivery of
    // the load this process measures.
    let (probes, echoes) = sync_channel::<Vec<u8>>(4096);
    let _subscriber = session
        .declare_subscriber("ap/flows/**")
        .callback(move |sample: Sample| {
            counted.fetch_add(1, Ordering::Relaxed);
            let bytes = sample.payload().to_bytes();
            if probe_time(&bytes).is_some() {
                let _ = probes.try_send(bytes.into_owned());
            }
        })
        .wait()
        .unwrap_or_else(|e| fail(format!("the subscriber was refused: {e}")));
    let echo = session
        .declare_publisher("ap/flows-echo")
        .congestion_control(CongestionControl::Block)
        .wait()
        .unwrap_or_else(|e| fail(format!("the echo publisher was refused: {e}")));
    let mut last = Instant::now();
    let mut seen = 0u64;
    loop {
        let due = last + REPORT;
        match echoes.recv_timeout(due.saturating_duration_since(Instant::now())) {
            Ok(bytes) => put(&echo, bytes),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => fail("the subscriber ended".into()),
        }
        let now = Instant::now();
        if now >= due {
            let total = count.load(Ordering::Relaxed);
            let rate = (total - seen) as f64 / (now - last).as_secs_f64();
            println!("ap msgs_per_s {rate:.1}");
            last = now;
            seen = total;
        }
    }
}

fn flows_drive(session: &Session, args: &Args) {
    let epoch = Instant::now();
    let _echoes = session
        .declare_subscriber("ap/flows-echo")
        .callback(move |sample: Sample| {
            if let Some(sent) = probe_time(&sample.payload().to_bytes()) {
                let rtt = (epoch.elapsed().as_nanos() as u64).saturating_sub(sent);
                println!("ap rtt_us {:.3}", rtt as f64 / 1000.0);
            }
        })
        .wait()
        .unwrap_or_else(|e| fail(format!("the echo subscriber was refused: {e}")));
    let names: Vec<String> = (0..args.keys).map(|i| format!("ap/flows/{i}")).collect();
    let publishers: Vec<Publisher<'_>> = names
        .iter()
        .map(|name| {
            session
                .declare_publisher(name.as_str())
                .congestion_control(CongestionControl::Block)
                .wait()
                .unwrap_or_else(|e| fail(format!("the publisher of {name} was refused: {e}")))
        })
        .collect();
    // Every hundredth key back to back; of the others, every tenth each 10 ms and the rest each
    // 100 ms, their phases spread over the period so that a tick publishes a few keys, not all.
    let mut hot = Vec::new();
    let mut fast: Vec<Vec<usize>> = vec![Vec::new(); 10];
    let mut slow: Vec<Vec<usize>> = vec![Vec::new(); 100];
    let mut paced = Vec::new();
    for i in 0..args.keys {
        if i % 100 == 0 {
            if !args.paced_only {
                hot.push(i);
            }
        } else if i % 10 == 0 {
            fast[(i / 10) % 10].push(i);
            paced.push(i);
        } else {
            slow[i % 100].push(i);
            paced.push(i);
        }
    }
    if paced.is_empty() {
        fail(format!(
            "{} key(s) leave no paced key to probe on",
            args.keys
        ));
    }
    let load = vec![0u8; args.payload_size.max(1)];
    let tick = Duration::from_millis(1);
    let probe_every = Duration::from_micros(args.probe_us.max(1));
    let mut next_tick = Instant::now();
    let mut next_probe = next_tick;
    let mut ticks = 0usize;
    let mut probed = 0usize;
    let mut turn = 0usize;
    loop {
        let now = Instant::now();
        if now >= next_tick {
            for &i in fast[ticks % 10].iter().chain(&slow[ticks % 100]) {
                put(&publishers[i], load.clone());
            }
            ticks += 1;
            next_tick += tick;
        }
        if now >= next_probe {
            put(&publishers[paced[probed % paced.len()]], probe(epoch));
            probed += 1;
            next_probe += probe_every;
        }
        if hot.is_empty() {
            std::thread::sleep(
                next_tick
                    .min(next_probe)
                    .saturating_duration_since(Instant::now()),
            );
        } else {
            put(&publishers[hot[turn % hot.len()]], load.clone());
            turn += 1;
        }
    }
}

fn query_serve(session: &Session, args: &Args) {
    let payload = vec![0u8; args.payload_size];
    let queryable = session
        .declare_queryable("ap/query")
        .complete(true)
        .wait()
        .unwrap_or_else(|e| fail(format!("the queryable was refused: {e}")));
    while let Ok(query) = queryable.recv() {
        if let Err(e) = query.reply("ap/query", payload.clone()).wait() {
            fail(format!("a reply was refused: {e}"));
        }
    }
}

/// One query, waited for to its end: exactly one reply and no error is an answered query.
fn ask(session: &Session, timeout: Duration) {
    let replies = session
        .get("ap/query")
        .target(QueryTarget::BestMatching)
        .consolidation(ConsolidationMode::None)
        .timeout(timeout)
        .wait()
        .unwrap_or_else(|e| fail(format!("a query was refused: {e}")));
    let mut answered = 0usize;
    while let Ok(reply) = replies.recv() {
        if reply.result().is_err() {
            fail("a query was answered with an error".into());
        }
        answered += 1;
    }
    if answered != 1 {
        fail(format!("a query ended with {answered} replies, not 1"));
    }
}

fn query_get(session: &Session, args: &Args) {
    let timeout = Duration::from_millis(args.timeout_ms);
    let warmup = Duration::from_secs_f64(args.warmup);
    let start = Instant::now();
    while start.elapsed() < warmup {
        ask(session, timeout);
    }
    let mut samples = Vec::with_capacity(args.samples);
    for _ in 0..args.samples {
        let asked = Instant::now();
        ask(session, timeout);
        samples.push(asked.elapsed().as_nanos() as f64 / 1000.0);
    }
    // Printed after the timed loop, so that no write is inside a round trip.
    for rtt in &samples {
        println!("ap query_rtt_us {rtt:.3}");
    }
    if args.window <= 0.0 {
        return;
    }
    let window = Duration::from_secs_f64(args.window);
    let done = AtomicU64::new(0);
    let begin = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..args.inflight.max(1) {
            scope.spawn(|| {
                while begin.elapsed() < window {
                    ask(session, timeout);
                    done.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    let rate = done.load(Ordering::Relaxed) as f64 / begin.elapsed().as_secs_f64();
    println!("ap queries_per_s {rate:.1}");
}

fn churn_watch(session: &Session) {
    let dropped = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&dropped);
    let _subscriber = session
        .liveliness()
        .declare_subscriber("ap/churn/**")
        .callback(move |sample: Sample| {
            if matches!(sample.kind(), SampleKind::Delete) {
                counted.fetch_add(1, Ordering::Relaxed);
            }
        })
        .wait()
        .unwrap_or_else(|e| fail(format!("the liveliness subscriber was refused: {e}")));
    report("tokens_per_s", &dropped);
}

fn churn_declare(session: &Session, args: &Args) {
    let keys = args.keys.max(1);
    let names: Vec<String> = (0..keys).map(|i| format!("ap/churn/{i}")).collect();
    for name in names.iter().cycle() {
        let token = session
            .liveliness()
            .declare_token(name.as_str())
            .wait()
            .unwrap_or_else(|e| fail(format!("the token {name} was refused: {e}")));
        if let Err(e) = token.undeclare().wait() {
            fail(format!("the token {name} was not undeclared: {e}"));
        }
    }
}
