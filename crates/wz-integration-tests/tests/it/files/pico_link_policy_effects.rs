// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session policies that act on a full, stalled or cut link do to a pico program, in
//! numbers: the measurement `docs/link-policy-effects.md` designs. It holds no verdict about wz; it
//! writes one JSON line per run, and `scripts/measure-link-policies.sh` builds a library per policy
//! row, runs this once per row and prints the table (`scripts/lib/link_policy_table.py`).
//!
//! ## The runs
//!
//! For each library, each mode and each scenario the run is repeated `WZ_LINK_POLICY_REPEATS`
//! times (3 when unset). The library to measure is `WZ_LINK_POLICY_CDYLIB`; with it unset only the
//! real zenoh-pico is measured, and with `WZ_LINK_POLICY_CONTROL=1` the real zenoh-pico is measured
//! beside it, as row P. `WZ_LINK_POLICY_ROW` names the row, `WZ_LINK_POLICY_OUT` is the JSON Lines
//! file each run is appended to (stdout only when unset), `WZ_LINK_POLICY_SCENARIOS` the scenarios
//! (`S0,S1,S2,S3,S4,S5` when unset) and `WZ_LINK_POLICY_SEED` the group relay's first seed (1
//! when unset; repeat `i` uses it plus `i`, the same for every row and library).
//!
//! A subscriber that listens and a publisher that dials it through the stream relay, as
//! `pico_link_qos_on_wz_capi` runs them: the subscriber is a peer, and in client mode the publisher
//! is a client of it, so no router stands between them. The publisher runs `block64` and `drop64`
//! (64 B, reliable, the two congestion controls) on threads of their own, one put a millisecond for
//! the scenario's length, while the relay puts the scenario's fault on the link:
//!
//! | scenario | fault | length |
//! |---|---|---|
//! | S0 | none | 4 s |
//! | S1 | the relay reads nothing from 1 s for 2 s | 6 s |
//! | S2 | the relay reads nothing from 1 s for 8 s | 12 s |
//! | S3 | the relay cuts both sockets at 2 s and carries the next dial | 8 s |
//! | S4 | peer mode: the publisher dials a second subscriber directly, and the relay to the first reads nothing from 1 s for 2 s | 5 s |
//! | S5 | peer mode: the group relay loses, delays and reorders the publisher's frames while `rel` and `be` run | 4 s |
//!
//! A client holds one transport and a group is joined in peer mode, so S4 and S5 have no client
//! run; each is recorded as skipped with that reason. After the runs end the subscribers are given
//! two seconds to settle, then each is read, and the publisher is asked its peers and makes three
//! blocking puts: the session was kept when it still has a peer (or a router) and all three
//! answered `Z_OK`.
//!
//! A run that cannot be set up (a probe that does not start, a stream that does not match within
//! 10 s) is recorded with its error and the measurement goes on. The only assertion is that the
//! control completed a run of every scenario when it was asked for: without that the harness
//! cannot carry the measurement, and nothing the other rows show can be read.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::pico_link_harness::{
    env_number, field, need, ControlProbe, GroupRelay, Probe, Probes, StreamProxy, DELAY_JITTER_US,
    DELAY_MIN_US, GROUP_OF_PUBLISHER, GROUP_OF_SUBSCRIBER,
};

/// The pace of every run: ten puts a millisecond on each stream, about 0.8 MB/s of 64-byte samples
/// with their framing, which fills the relay's receive buffer ([`RELAY_RECEIVE_BUFFER`]) and the
/// dialler's send buffer within a fraction of a second of a stall.
const RUN_INTERVAL_US: u64 = 100;

/// The relay's receive buffer, so that a stall fills the link within a fraction of a second (see
/// [`StreamProxy::start_with_receive_buffer`]).
const RELAY_RECEIVE_BUFFER: usize = 16 * 1024;

/// How long a stream may take to match its subscriber before the run is recorded as not set up.
const MATCH_WITHIN_MS: u64 = 10_000;

/// How long a run's thread may still be in a put once its length is over.
const JOIN_WITHIN_MS: u64 = 20_000;

/// How long the subscribers are given, after the runs end, for what is in flight to arrive.
const SETTLE: Duration = Duration::from_secs(2);

/// S3: after the cut, the subscriber is marked this much later, so a sample the cut left in its
/// socket is not read as the first one after the re-dial. A re-dial faster than this reads as this.
const MARK_AFTER_CUT: Duration = Duration::from_millis(20);

/// S3: how long, and how often, the publisher's peers are read for the session to come back.
const PEERS_BACK_WITHIN: Duration = Duration::from_secs(15);
const PEERS_POLL: Duration = Duration::from_millis(10);

/// The blocking puts that close a run, whose answers say whether the session was kept.
const FINAL_PUTS: u64 = 3;

/// S5: the fence each stream puts through the clear relay after the impairment, so a loss at the
/// tail is accounted as well.
const FENCE_SAMPLES: u64 = 5;
const FENCE_INTERVAL_US: u64 = 20_000;

/// The two streams of a stream scenario.
const STREAMS: [&str; 2] = ["block64", "drop64"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scenario {
    S0,
    S1,
    S2,
    S3,
    S4,
    S5,
}

impl Scenario {
    const ALL: [Self; 6] = [Self::S0, Self::S1, Self::S2, Self::S3, Self::S4, Self::S5];

    fn name(self) -> &'static str {
        match self {
            Self::S0 => "S0",
            Self::S1 => "S1",
            Self::S2 => "S2",
            Self::S3 => "S3",
            Self::S4 => "S4",
            Self::S5 => "S5",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// How long the streams run.
    fn length(self) -> Duration {
        Duration::from_millis(match self {
            Self::S0 | Self::S5 => 4_000,
            Self::S1 => 6_000,
            Self::S2 => 12_000,
            Self::S3 => 8_000,
            Self::S4 => 5_000,
        })
    }

    /// Why the scenario has no run in `mode`; `None` when it has one.
    fn skipped_in(self, mode: &str) -> Option<&'static str> {
        match (self, mode) {
            (Self::S4, "client") => Some(
                "a client session holds one transport, so the publisher cannot hold the second \
                 face S4 puts beside the stalled one",
            ),
            (Self::S5, "client") => {
                Some("the group relay joins members of a multicast group, which only a peer joins")
            }
            _ => None,
        }
    }
}

/// A value of the JSON line a run writes.
#[derive(Clone, Debug)]
enum Json {
    Null,
    Bool(bool),
    Int(i128),
    Str(String),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn obj<const N: usize>(fields: [(&str, Json); N]) -> Self {
        Self::Obj(
            fields
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }
}

impl From<u64> for Json {
    fn from(n: u64) -> Self {
        Self::Int(i128::from(n))
    }
}

impl From<i64> for Json {
    fn from(n: i64) -> Self {
        Self::Int(i128::from(n))
    }
}

impl From<bool> for Json {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}

impl From<&str> for Json {
    fn from(s: &str) -> Self {
        Self::Str(s.to_owned())
    }
}

impl From<String> for Json {
    fn from(s: String) -> Self {
        Self::Str(s)
    }
}

impl From<Option<u64>> for Json {
    fn from(n: Option<u64>) -> Self {
        n.map_or(Self::Null, Self::from)
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Int(n) => write!(f, "{n}"),
            Self::Str(s) => {
                f.write_str("\"")?;
                for c in s.chars() {
                    match c {
                        '"' => f.write_str("\\\"")?,
                        '\\' => f.write_str("\\\\")?,
                        '\n' => f.write_str("\\n")?,
                        c if u32::from(c) < 0x20 => write!(f, "\\u{:04x}", u32::from(c))?,
                        c => write!(f, "{c}")?,
                    }
                }
                f.write_str("\"")
            }
            Self::Obj(fields) => {
                f.write_str("{")?;
                for (i, (key, value)) in fields.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{}:{value}", Self::Str(key.clone()))?;
                }
                f.write_str("}")
            }
        }
    }
}

/// What one run of a stream thread of the publisher answered when it was joined.
#[derive(Debug)]
struct RunLine {
    sent: u64,
    ok: u64,
    err: u64,
    codes: String,
    p50_us: u64,
    p90_us: u64,
    p99_us: u64,
    max_us: u64,
    next: u64,
    /// The thread had ended; `false` when a put was still in the call at the join's timeout.
    done: bool,
}

impl RunLine {
    fn parse(line: &str) -> Result<Self, String> {
        let codes: String = need(line, "codes")?;
        Ok(Self {
            sent: need(line, "sent")?,
            ok: need(line, "ok")?,
            err: need(line, "err")?,
            codes: if codes == "none" {
                String::new()
            } else {
                codes
            },
            p50_us: need(line, "p50_us")?,
            p90_us: need(line, "p90_us")?,
            p99_us: need(line, "p99_us")?,
            max_us: need(line, "max_us")?,
            next: need(line, "next")?,
            done: need::<u8>(line, "done")? == 1,
        })
    }
}

/// What a subscriber's report says of one stream.
#[derive(Debug, Default)]
struct Tally {
    received: u64,
    /// The highest number received, -1 for none.
    last: i64,
    disorder: u64,
    duplicates: u64,
    /// Numbers missing from 0 to the highest received.
    lost: u64,
    overflow: u64,
    ranges: String,
}

impl Tally {
    fn of(lines: &[String], stream: &str) -> Result<Self, String> {
        let mut tally = Self {
            last: -1,
            ..Self::default()
        };
        let mut seen = 0;
        for line in lines {
            if line.starts_with(&format!("stream {stream} ")) {
                tally.received = need(line, "received")?;
                tally.last = need(line, "last")?;
                tally.disorder = need(line, "disorder")?;
                seen += 1;
            } else if line.starts_with(&format!("dup {stream} ")) {
                tally.duplicates = need(line, "duplicates")?;
                seen += 1;
            } else if line.starts_with(&format!("lost {stream} ")) {
                tally.lost = need(line, "count")?;
                tally.overflow = need(line, "overflow")?;
                let ranges = line.split_once(" ranges=").map_or("", |(_, ranges)| ranges);
                tally.ranges = if ranges == "none" {
                    String::new()
                } else {
                    ranges.to_owned()
                };
                seen += 1;
            }
        }
        if seen == 3 {
            Ok(tally)
        } else {
            Err(format!(
                "the subscriber's report has {seen} of the three lines of `{stream}`: {lines:?}"
            ))
        }
    }

    /// The numbers put after the highest one received: lost at the tail, where no later sample
    /// shows them missing.
    fn tail_lost(&self, next: u64) -> u64 {
        let after_last = u64::try_from(self.last + 1).unwrap_or(0);
        next.saturating_sub(after_last)
    }
}

/// One line of the report that carries `key=` after `prefix`.
fn report_value(lines: &[String], prefix: &str, key: &str) -> Result<u64, String> {
    lines
        .iter()
        .find(|line| line.starts_with(prefix))
        .ok_or_else(|| format!("the subscriber's report has no `{prefix}` line"))
        .and_then(|line| need(line, key))
}

/// The JSON a stream of a stream scenario records: its puts and what reached the subscriber.
fn stream_json(run: &RunLine, tally: &Tally) -> Json {
    Json::obj([
        ("sent", run.sent.into()),
        ("ok", run.ok.into()),
        ("err", run.err.into()),
        ("codes", run.codes.as_str().into()),
        ("p50_us", run.p50_us.into()),
        ("p90_us", run.p90_us.into()),
        ("p99_us", run.p99_us.into()),
        ("max_us", run.max_us.into()),
        ("next", run.next.into()),
        ("done", run.done.into()),
        ("delivered", tally.received.into()),
        ("lost", tally.lost.into()),
        ("lost_ranges", tally.ranges.as_str().into()),
        ("tail_lost", tally.tail_lost(run.next).into()),
        ("disorder", tally.disorder.into()),
        ("duplicates", tally.duplicates.into()),
        ("overflow", tally.overflow.into()),
    ])
}

fn tcp(port: u16) -> String {
    format!("tcp/127.0.0.1:{port}")
}

fn sleep_until(deadline: Instant) {
    if let Some(left) = deadline.checked_duration_since(Instant::now()) {
        std::thread::sleep(left);
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// The publisher's `stream` matches a subscriber within [`MATCH_WITHIN_MS`].
fn matched(publisher: &mut Probe, stream: &str) -> Result<(), String> {
    let line = publisher.ask(
        &format!("match {stream} {MATCH_WITHIN_MS}"),
        "match",
        Duration::from_millis(MATCH_WITHIN_MS + 5_000),
    )?;
    if line.ends_with(" 1") {
        Ok(())
    } else {
        Err(format!(
            "{}: the {stream} publisher did not match within {MATCH_WITHIN_MS} ms (`{line}`)",
            publisher.label
        ))
    }
}

/// The sessions the publisher holds now: its peers, and in client mode its routers too (a
/// client's session to the listening peer is counted there by zenoh-pico).
fn session_count(publisher: &mut Probe, mode: &str) -> Result<u64, String> {
    let line = publisher.ask("peers", "peers ", Duration::from_secs(20))?;
    let mut count: u64 = need(&line, "n")?;
    if mode == "client" {
        let line = publisher.wait_for("routers ", Duration::from_secs(5))?;
        count += need::<u64>(&line, "n")?;
    }
    Ok(count)
}

/// The clock every probe of this host reads, as the probe reads it now.
fn stamp(probe: &mut Probe) -> Result<u64, String> {
    let line = probe.ask("stamp", "stamp ", Duration::from_secs(5))?;
    need(&line, "us")
}

/// Start the publisher's thread for each of `streams`, for `length`.
fn start_runs(publisher: &mut Probe, streams: &[&str], length: Duration) -> Result<(), String> {
    for stream in streams {
        publisher.ask(
            &format!("run {stream} {} {RUN_INTERVAL_US}", millis(length)),
            &format!("running {stream} "),
            Duration::from_secs(5),
        )?;
    }
    Ok(())
}

fn join_run(publisher: &mut Probe, stream: &str) -> Result<RunLine, String> {
    let line = publisher.ask(
        &format!("join {stream} {JOIN_WITHIN_MS}"),
        &format!("run {stream} "),
        Duration::from_millis(JOIN_WITHIN_MS + 5_000),
    )?;
    RunLine::parse(&line)
}

/// The sessions the publisher holds after the run, and whether the session survived it: a peer
/// or a router left, and the closing blocking puts all answered `Z_OK`. A publisher whose run is
/// still in a put is asked nothing: it may hold the lock the question takes, and it was not kept.
fn session_kept(
    publisher: &mut Probe,
    mode: &str,
    runs_done: bool,
) -> Result<(Option<u64>, bool), String> {
    if !runs_done {
        return Ok((None, false));
    }
    let sessions = session_count(publisher, mode)?;
    let answered = publisher
        .ask(
            &format!("put block64 {FINAL_PUTS} {RUN_INTERVAL_US}"),
            "put block64 ",
            Duration::from_secs(20),
        )
        .ok()
        .and_then(|line| field::<u64>(&line, "ok"));
    Ok((Some(sessions), sessions > 0 && answered == Some(FINAL_PUTS)))
}

/// S3: what the cut did, read while the streams run on.
struct Cut {
    /// The subscriber's clock at the cut.
    at_us: u64,
    /// From the cut until the publisher held a session again, after it was seen to hold none.
    peers_back_ms: Option<u64>,
    /// The publisher was seen to hold no session after the cut.
    peers_dropped: bool,
}

fn cut_and_watch(
    proxy: &StreamProxy,
    sub: &mut Probe,
    publisher: &mut Probe,
    mode: &str,
) -> Result<Cut, String> {
    proxy.cut();
    let cut = Instant::now();
    let at_us = stamp(sub)?;
    std::thread::sleep(MARK_AFTER_CUT);
    sub.ask("mark", "mark ", Duration::from_secs(5))?;
    let mut peers_dropped = false;
    let mut peers_back_ms = None;
    while cut.elapsed() < PEERS_BACK_WITHIN {
        let sessions = session_count(publisher, mode)?;
        if sessions == 0 {
            peers_dropped = true;
        } else if peers_dropped {
            peers_back_ms = Some(millis(cut.elapsed()));
            break;
        }
        std::thread::sleep(PEERS_POLL);
    }
    Ok(Cut {
        at_us,
        peers_back_ms,
        peers_dropped,
    })
}

/// A run of S0 to S4: a subscriber behind the stream relay (and for S4 a second one the
/// publisher dials directly), and the two streams through the scenario's fault.
fn stream_run(
    exe: &Path,
    run: &str,
    mode: &str,
    scenario: Scenario,
) -> Result<Vec<(String, Json)>, String> {
    let sub_port = wz_runtime_tokio_test_support::free_port();
    let mut sub = Probe::spawn(
        exe,
        &["sub", "peer", "listen", &tcp(sub_port)],
        format!("{run} subscriber"),
    )?;
    let proxy = StreamProxy::start_with_receive_buffer(sub_port, Some(RELAY_RECEIVE_BUFFER));
    let mut endpoints = vec![tcp(proxy.port)];
    let mut second = None;
    if scenario == Scenario::S4 {
        let port = wz_runtime_tokio_test_support::free_port();
        second = Some(Probe::spawn(
            exe,
            &["sub", "peer", "listen", &tcp(port)],
            format!("{run} second subscriber"),
        )?);
        endpoints.push(tcp(port));
    }
    let mut args = vec!["pub", mode, "connect"];
    args.extend(endpoints.iter().map(String::as_str));
    let mut publisher = Probe::spawn(exe, &args, format!("{run} publisher"))?;
    if second.is_some() {
        let deadline = Instant::now() + Duration::from_millis(MATCH_WITHIN_MS);
        while session_count(&mut publisher, mode)? < 2 {
            if Instant::now() >= deadline {
                return Err(format!(
                    "{run}: the publisher did not hold both subscribers within {MATCH_WITHIN_MS} ms"
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    for stream in STREAMS {
        matched(&mut publisher, stream)?;
    }

    let length = scenario.length();
    start_runs(&mut publisher, &STREAMS, length)?;
    let start = Instant::now();
    let mut cut = None;
    match scenario {
        Scenario::S1 | Scenario::S4 => {
            sleep_until(start + Duration::from_secs(1));
            proxy.stall_for(Duration::from_secs(2));
        }
        Scenario::S2 => {
            sleep_until(start + Duration::from_secs(1));
            proxy.stall_for(Duration::from_secs(8));
        }
        Scenario::S3 => {
            sleep_until(start + Duration::from_secs(2));
            cut = Some(cut_and_watch(&proxy, &mut sub, &mut publisher, mode)?);
        }
        Scenario::S0 | Scenario::S5 => {}
    }
    sleep_until(start + length);
    let block = join_run(&mut publisher, "block64")?;
    let drop = join_run(&mut publisher, "drop64")?;
    std::thread::sleep(SETTLE);
    let lines = sub.report_lines()?;
    let second_lines = second.as_mut().map(Probe::report_lines).transpose()?;
    let (sessions, kept) = session_kept(&mut publisher, mode, block.done && drop.done)?;

    let mut fields = vec![
        (
            "block".to_owned(),
            stream_json(&block, &Tally::of(&lines, "block64")?),
        ),
        (
            "drop".to_owned(),
            stream_json(&drop, &Tally::of(&lines, "drop64")?),
        ),
        ("sessions_after".to_owned(), sessions.into()),
        ("session_kept".to_owned(), kept.into()),
    ];
    if let Some(cut) = cut {
        let first = report_value(&lines, "first_after_mark ", "us")?;
        let reconnect_ms = (first > 0).then(|| first.saturating_sub(cut.at_us) / 1_000);
        fields.push(("reconnect_ms".to_owned(), reconnect_ms.into()));
        fields.push(("peers_back_ms".to_owned(), cut.peers_back_ms.into()));
        fields.push(("peers_dropped".to_owned(), cut.peers_dropped.into()));
        fields.push((
            "relay_accepted".to_owned(),
            (proxy.accepted() as u64).into(),
        ));
    }
    if let Some(second_lines) = second_lines {
        let tally = Tally::of(&second_lines, "drop64")?;
        fields.push((
            "second_subscriber_drop64".to_owned(),
            Json::obj([
                ("delivered", tally.received.into()),
                ("lost", (tally.lost + tally.tail_lost(drop.next)).into()),
            ]),
        ));
    }
    publisher.quit();
    sub.quit();
    if let Some(probe) = second {
        probe.quit();
    }
    Ok(fields)
}

/// S5: a subscriber and a publisher each on a group of its own, joined by the group relay, which
/// impairs the publisher's frames while `rel` and `be` run; then a fence of each through the
/// clear relay, and the accounting `pico_link_qos_on_wz_capi` reads of a lossy group.
fn group_run(exe: &Path, run: &str, seed: u64) -> Result<Vec<(String, Json)>, String> {
    let port = wz_runtime_tokio_test_support::free_port;
    let publisher_group = SocketAddrV4::new(GROUP_OF_PUBLISHER, port());
    let subscriber_group = SocketAddrV4::new(GROUP_OF_SUBSCRIBER, port());
    let relay = GroupRelay::start(publisher_group, subscriber_group, seed);
    let mut sub = Probe::spawn(
        exe,
        &[
            "sub",
            "peer",
            "listen",
            &format!("udp/{subscriber_group}#iface=lo"),
        ],
        format!("{run} subscriber"),
    )?;
    let mut publisher = Probe::spawn(
        exe,
        &[
            "pub",
            "peer",
            "listen",
            &format!("udp/{publisher_group}#iface=lo"),
        ],
        format!("{run} publisher"),
    )?;
    for probe in [&mut sub, &mut publisher] {
        let line = probe.ask(
            &format!("peer {MATCH_WITHIN_MS}"),
            "peer",
            Duration::from_millis(MATCH_WITHIN_MS + 5_000),
        )?;
        if line != "peer 1" {
            return Err(format!(
                "{}: learned no member through the relay (`{line}`)",
                probe.label
            ));
        }
    }
    for stream in ["rel", "be"] {
        matched(&mut publisher, stream)?;
    }

    relay.impair(true);
    let length = Scenario::S5.length();
    start_runs(&mut publisher, &["rel", "be"], length)?;
    std::thread::sleep(length);
    let rel_run = join_run(&mut publisher, "rel")?;
    let be_run = join_run(&mut publisher, "be")?;
    relay.impair(false);
    // What the relay still holds is handed on before the fence, which would overtake it.
    std::thread::sleep(Duration::from_micros(DELAY_MIN_US + DELAY_JITTER_US) * 4);
    let mut next = BTreeMap::new();
    for stream in ["rel", "be"] {
        let line = publisher.ask(
            &format!("put {stream} {FENCE_SAMPLES} {FENCE_INTERVAL_US}"),
            &format!("put {stream} "),
            Duration::from_secs(30),
        )?;
        next.insert(stream, need::<u64>(&line, "next")?);
    }
    std::thread::sleep(SETTLE);
    let lines = sub.report_lines()?;
    let (sessions, kept) = session_kept(&mut publisher, "peer", rel_run.done && be_run.done)?;
    let missed = report_value(&lines, "missed ", "total")?;
    let miss_events = report_value(&lines, "missed ", "events")?;
    let accounting = |stream: &str, run: &RunLine| -> Result<Json, String> {
        let tally = Tally::of(&lines, stream)?;
        let sent = next.get(stream).copied().unwrap_or(run.next);
        Ok(Json::obj([
            ("sent", sent.into()),
            ("ok", run.ok.into()),
            ("err", run.err.into()),
            ("received", tally.received.into()),
            ("last", tally.last.into()),
            ("disorder", tally.disorder.into()),
            ("duplicates", tally.duplicates.into()),
            ("lost", (tally.lost + tally.tail_lost(sent)).into()),
            ("lost_ranges", tally.ranges.as_str().into()),
        ]))
    };
    let stats = relay.stats();
    let fields = vec![
        ("block".to_owned(), Json::Null),
        ("drop".to_owned(), Json::Null),
        ("sessions_after".to_owned(), sessions.into()),
        ("session_kept".to_owned(), kept.into()),
        ("seed".to_owned(), seed.into()),
        (
            "s5".to_owned(),
            Json::obj([
                ("rel", accounting("rel", &rel_run)?),
                ("be", accounting("be", &be_run)?),
                ("missed_reported", missed.into()),
                ("miss_events", miss_events.into()),
                (
                    "relay",
                    Json::obj([
                        ("impaired", stats.impaired.into()),
                        ("lost", stats.lost.into()),
                        ("reordered", stats.reordered.into()),
                        ("forwarded", stats.forwarded.into()),
                    ]),
                ),
            ]),
        ),
    ];
    publisher.quit();
    sub.quit();
    Ok(fields)
}

/// What the measurement is asked for, read from the environment.
struct Plan {
    row: String,
    out: Option<PathBuf>,
    repeats: u64,
    scenarios: Vec<Scenario>,
    control: bool,
    cdylib: Option<PathBuf>,
    seed: u64,
}

impl Plan {
    fn from_env() -> Self {
        let scenarios = match std::env::var("WZ_LINK_POLICY_SCENARIOS") {
            Ok(list) => list
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(|name| {
                    Scenario::parse(name).unwrap_or_else(|| {
                        panic!("WZ_LINK_POLICY_SCENARIOS names {name:?}, which is none of S0 to S5")
                    })
                })
                .collect(),
            Err(_) => Scenario::ALL.to_vec(),
        };
        Self {
            row: std::env::var("WZ_LINK_POLICY_ROW").unwrap_or_else(|_| "unnamed".to_owned()),
            out: std::env::var_os("WZ_LINK_POLICY_OUT").map(PathBuf::from),
            repeats: env_number("WZ_LINK_POLICY_REPEATS", 3).max(1),
            scenarios,
            control: std::env::var("WZ_LINK_POLICY_CONTROL").as_deref() == Ok("1"),
            cdylib: std::env::var_os("WZ_LINK_POLICY_CDYLIB").map(PathBuf::from),
            seed: env_number("WZ_LINK_POLICY_SEED", 1),
        }
    }

    /// Append one line to the output, and print it.
    fn write(&self, line: &str) {
        println!("link-policy: {line}");
        if let Some(out) = &self.out {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(out)
                .unwrap_or_else(|e| panic!("cannot open {}: {e}", out.display()));
            writeln!(file, "{line}")
                .unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
        }
    }
}

/// The runs a library makes for the plan, each written as it ends; the scenarios of which it
/// completed at least one run.
fn measure(plan: &Plan, exe: &Path, library: &str) -> Vec<Scenario> {
    let mut completed = Vec::new();
    for mode in ["client", "peer"] {
        for &scenario in &plan.scenarios {
            for repeat in 1..=plan.repeats {
                let run = format!(
                    "{} {library} {mode} {} #{repeat}",
                    plan.row,
                    scenario.name()
                );
                let mut fields = vec![
                    ("row".to_owned(), Json::from(plan.row.as_str())),
                    ("library".to_owned(), library.into()),
                    ("mode".to_owned(), mode.into()),
                    ("scenario".to_owned(), scenario.name().into()),
                    ("repeat".to_owned(), repeat.into()),
                ];
                if let Some(why) = scenario.skipped_in(mode) {
                    fields.push(("skipped".to_owned(), why.into()));
                    plan.write(&Json::Obj(fields).to_string());
                    break;
                }
                let started = Instant::now();
                let outcome = if scenario == Scenario::S5 {
                    group_run(exe, &run, plan.seed.wrapping_add(repeat - 1))
                } else {
                    stream_run(exe, &run, mode, scenario)
                };
                match outcome {
                    Ok(measured) => {
                        fields.extend(measured);
                        if !completed.contains(&scenario) {
                            completed.push(scenario);
                        }
                    }
                    Err(e) => fields.push(("error".to_owned(), e.into())),
                }
                fields.push(("took_ms".to_owned(), millis(started.elapsed()).into()));
                plan.write(&Json::Obj(fields).to_string());
            }
        }
    }
    completed
}

/// The link policies' effect on a pico program, one JSON line per run, for the table of
/// `docs/link-policy-effects.md`.
// wz-proves: none -- a measurement that records numbers and judges nothing of wz; both ends of
// every run use one library, so no exchange crosses implementations
#[test]
#[ignore = "a measurement, run by scripts/measure-link-policies.sh"]
fn link_policy_effects_measurement() {
    let plan = Plan::from_env();
    let probes = plan.cdylib.as_deref().map(Probes::build_with);
    let control = probes.is_none().then(ControlProbe::build);
    let mut libraries: Vec<(&str, &Path)> = Vec::new();
    if let Some(probes) = &probes {
        if plan.control {
            libraries.push(("zenoh-pico", probes.pico.as_path()));
        }
        libraries.push(("wz", probes.wz.as_path()));
    }
    if let Some(control) = &control {
        libraries.push(("zenoh-pico", control.pico.as_path()));
    }
    let mut control_completed = None;
    for (library, exe) in libraries {
        let completed = measure(&plan, exe, library);
        if library == "zenoh-pico" {
            control_completed = Some(completed);
        }
    }
    if plan.control {
        let completed = control_completed.unwrap_or_default();
        let missing: Vec<&str> = plan
            .scenarios
            .iter()
            .filter(|scenario| !completed.contains(scenario))
            .map(|scenario| scenario.name())
            .collect();
        assert!(
            missing.is_empty(),
            "CONTROL: the real zenoh-pico completed no run of {missing:?}, so this host or the \
             harness cannot carry the measurement and no row of it can be read"
        );
    }
}
