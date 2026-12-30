// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a pico program's QoS settings do on a link that is full, measured on wz's pico drop-in
//! with the real zenoh-pico as the control.
//!
//! ## The harness, and why it sits on the system's sockets
//!
//! One C program (`PROBE_SRC`) is compiled twice from the same text: against the real
//! `libzenohpico.so` and against wz's `libwz_capi_pico.so`, both through the reference header arm.
//! A run starts two processes of one build, a subscriber that listens and a publisher that dials,
//! and the publisher's link goes through a relay in this test process. The relay is what injects
//! the fault, so the control and the subject see the same fault from the same code: a transport
//! the program supplies (`zext_transport_*`) is a wz door that zenoh-pico does not have, and a
//! fault injected there could not be given to the control at all.
//!
//! The control runs first in every test. A control that fails says the harness (or this host)
//! cannot carry the measurement, and nothing about wz; only a control that passes makes the
//! subject's verdict a statement about wz.
//!
//! ## Congestion control on a full stream
//!
//! zenoh defines the two strategies by what a message meets in a node whose queue is full:
//! `Drop` "may drop the message", `Block` "will wait for queue to progress"
//! (`commons/zenoh-protocol/src/core/mod.rs` @
//! `When transmitting a message in a node with a full queue, the node may drop the message.`).
//! A blocking message that finds no room within `wait_before_close` closes the transport
//! (`commons/zenoh-config/src/defaults.rs` @ `wait_before_close: 5000000,`), so every stall here
//! is released well inside five seconds.
//!
//! The relay stops reading what the publisher sends, so its socket and the relay's fill and the
//! link is full. The probe's filler thread then puts `Block` samples until one of them stays in
//! the call for 300 ms: the link is full and `Block` waits. While it waits the main thread puts
//! `Drop` samples for a second; each must return promptly and they must not all arrive. Then
//! the relay reads again, and every `Block` sample must arrive, in order.
//!
//! zenoh-pico implements `Drop` as a try-lock of the transmit mutex
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`), so a
//! dropping put returns at once while another thread is in a blocking send, and a client's
//! socket is a blocking one, so a blocking put waits in the send. That is the configuration in
//! which its congestion control holds, and the control runs it. A pico PEER takes the peers'
//! mutex unconditionally first (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `_z_transport_peer_mutex_lock(ztc);`) and makes its socket non-blocking
//! (`vendor/zenoh-pico/src/transport/manager.c` @
//! `_Z_SET_IF_OK(ret, _z_socket_set_blocking(_z_link_get_socket(zl), false));`), and a stream
//! write that takes part of a frame fails the send (`vendor/zenoh-pico/src/link/link.c` @
//! `if (link_is_streamed && wb != n) {`): on a full link a peer's `Block` does not wait. The
//! pico peer run is therefore printed as the reference of that limit and not held; wz is held to
//! the definition in both modes.
//!
//! A red of the subject means: `full` false, a `Block` put did not wait on a full link; a long
//! `Drop` put, a dropping put waited for the link; every `Drop` sample delivered, nothing was
//! dropped; a `Drop` put whose answer was neither `Z_OK` nor `_Z_ERR_TRANSPORT_TX_FAILED`, or a
//! count of `Z_OK` answers other than the count of samples delivered (in a peer, one below it), a put
//! did not tell its caller whether it sent the sample as zenoh-pico's client does, whose peer answers
//! `Z_OK` whatever its peers' writes came to; a `Block` sample missing, out of order
//! or failed, the waiting put did not deliver.
//!
//! ## Reliability on a lossy group and across a cut stream
//!
//! zenoh's transport does not retransmit. A frame's sequence number must follow the last one
//! taken, and any forward jump is taken (`io/zenoh-transport/src/common/seq_num.rs` @
//! `if (gap != 0) && ((gap & !(self.mask >> 1)) == 0) {`); a frame that does not follow is
//! dropped, on the reliable and the best-effort channel alike
//! (`io/zenoh-transport/src/multicast/rx.rs` @ `with invalid SN dropped`). Reliable delivery
//! rests on a reliable link, and what zenoh defines on a lossy one is that samples arrive in
//! order and never twice, and that a sample missed is reported: an advanced subscriber tells its
//! miss listener how many samples of a sequenced publisher it missed
//! (`zenoh-ext/src/advanced_subscriber.rs` @ `"Sample missed: missed {} samples from {:?}.",`),
//! as zenoh-pico's does (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
//! `__unsafe_ze_advanced_subscriber_trigger_miss_handler_callbacks(&states->_miss_handlers, &id,`).
//! Best effort is allowed to lose; it is held to order only.
//!
//! zenoh-pico has no UDP unicast listener (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c`
//! @ `static z_result_t _z_udp_posix_listen(`), so the datagram path between two of its sessions
//! is a multicast group. Each member joins a group of its own on the loopback interface and a
//! relay carries datagrams between the two groups, losing, delaying and so reordering only the
//! publisher's frames while it impairs; the joins pass untouched. Each stream is put through the
//! impairment and then a fence through the clear relay, and the subscriber must account for every
//! reliable sample from the first it received to the fence: received, or reported missed.
//!
//! A stream link that breaks takes its transport with it
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @
//! `tracing::debug!("RX task failed: {}", e);`): a session that dials again opens a new one,
//! and what the old one had not written is gone. zenoh defines the same here as on a lossy link,
//! and nothing put once the new transport carries may be lost. A zenoh-pico client opens a lost
//! session again by itself (`vendor/zenoh-pico/src/net/session.c` @
//! `_z_fut_fn_result_t _z_client_reopen_task_fn(void *ztc_arg, _z_executor_t *executor) {`); the
//! relay cuts both sockets of the stream mid-run and carries the next dial.
//!
//! Both are repeated, `WZ_LINK_QOS_REPEATS` times (3 when unset), and the rate at which a
//! departure reproduced is printed for each library; the group runs use the relay seeds
//! `WZ_LINK_QOS_SEED`, `WZ_LINK_QOS_SEED` + 1, and so on (the clock when unset), the same for
//! both libraries. A red of the subject means: a reliable or best-effort sample out of order or
//! twice; a reliable sample neither received nor reported missed; the fence or the samples after
//! the re-dial not delivered; the publisher not dialling again.
//!
//! The probe's environment is held to the reference header arm (`PicoHeaderArm::MultiThreaded`),
//! whose wz build is the crate's default one.

use std::net::SocketAddrV4;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::pico_link_harness::{
    env_number, expect_match, field, last_number, need, settle, warm_up, GroupRelay, Probe, Probes,
    RelayStats, Report, Rx, StreamProxy, DELAY_JITTER_US, DELAY_MIN_US, GROUP_OF_PUBLISHER,
    GROUP_OF_SUBSCRIBER,
};

/// How long a `Drop` put may take on a full link and still count as having returned. Upstream's
/// `wait_before_drop` is one millisecond; this leaves the scheduler a quarter of a second.
const DROP_RETURNS_WITHIN_US: u64 = 250_000;

/// How long the waiting `Block` put must have waited: it entered the call at least 300 ms before
/// the filler reported the link full, and the `Drop` phase that follows lasts `DROP_PHASE_MS`.
const BLOCK_WAITED_AT_LEAST_US: u64 = 1_000_000;

/// How long the publisher puts `Drop` samples while the link is full.
const DROP_PHASE_MS: u64 = 1_000;

/// The pause between two of those puts.
const DROP_INTERVAL_US: u64 = 1_000;

/// What one congestion run measured, on one library in one mode.
#[derive(Debug, Default)]
struct Congestion {
    run: String,
    /// The publisher is a peer, whose `Drop` puts go on past a full link.
    peer: bool,
    /// A `Block` put stayed in the call for 300 ms while the relay read nothing.
    full: bool,
    fill_after_ms: u64,
    drop_sent: u64,
    drop_ok: u64,
    /// The `Drop` puts that answered `_Z_ERR_TRANSPORT_TX_FAILED`.
    drop_tx_failed: u64,
    /// The first and the last answer of a `Drop` put that was neither `Z_OK` nor
    /// `_Z_ERR_TRANSPORT_TX_FAILED`, 0 for none.
    drop_other_codes: (i32, i32),
    drop_max_us: u64,
    /// `Drop` samples of the full-link phase that reached the subscriber.
    drop_delivered: u64,
    drop_disorder: u64,
    /// The filler ended once the link drained.
    unfilled: bool,
    block_ok: u64,
    block_err: u64,
    block_max_us: u64,
    block_next: u64,
    /// The filler's `Block` samples that reached the subscriber.
    block_delivered: u64,
    block_last: i64,
    block_disorder: u64,
}

/// A subscriber that listens and a publisher in `mode` that dials it through the relay; the
/// relay stops reading, the publisher fills the link with `Block` puts and puts `Drop` samples
/// while it is full, and the relay reads again.
fn congestion_run(exe: &Path, library: &str, mode: &str) -> Result<Congestion, String> {
    let run = format!("{library} {mode}");
    let sub_port = wz_host_test_support::free_port();
    let mut sub = Probe::spawn(
        exe,
        &[
            "sub",
            "peer",
            "listen",
            &format!("tcp/127.0.0.1:{sub_port}"),
        ],
        format!("{run} subscriber"),
    )?;
    let proxy = StreamProxy::start(sub_port);
    let mut publisher = Probe::spawn(
        exe,
        &[
            "pub",
            mode,
            "connect",
            &format!("tcp/127.0.0.1:{}", proxy.port),
        ],
        format!("{run} publisher"),
    )?;
    // Both publishers match before anything is put or the link is stalled: a zenoh-pico
    // publisher drops its puts silently until it does.
    expect_match(&mut publisher, "drop", &run)?;
    expect_match(&mut publisher, "block", &run)?;
    // A `Drop` put on an open link may still be dropped on a race for the transmit lock, so
    // each stream is put until one sample has crossed; what crossed is the baseline.
    warm_up(&mut publisher, &mut sub, "drop", |r| r.drop.received >= 1)
        .map_err(|e| format!("{run}: the open link did not carry a sample: {e}"))?;
    warm_up(&mut publisher, &mut sub, "block", |r| r.block.received >= 1)
        .map_err(|e| format!("{run}: the open link did not carry a sample: {e}"))?;
    let warm = sub.report()?;

    proxy.stall(true);
    let fill = publisher.ask("fill 10000", "fill", Duration::from_secs(20))?;
    publisher.send(&format!("drop {DROP_PHASE_MS} {DROP_INTERVAL_US}"))?;
    // The stall ends once the phase is over, or two seconds past its end when a `Drop` put does
    // not return: such a put then reports how long it waited instead of hanging the run.
    let early = publisher.wait_for("drop", Duration::from_millis(DROP_PHASE_MS + 2_000));
    proxy.stall(false);
    let dropped = match early {
        Ok(line) => line,
        Err(_) => publisher.wait_for("drop", Duration::from_secs(20))?,
    };
    let unfill = publisher.ask("unfill 15000", "unfill", Duration::from_secs(20))?;
    let block_next: u64 = need(&unfill, "next")?;
    let wanted_last = last_number(block_next);
    let report = settle(
        &mut sub,
        |r| r.block.last >= wanted_last,
        Duration::from_secs(20),
    )?;
    let outcome = Congestion {
        run,
        peer: mode == "peer",
        full: field::<u8>(&fill, "full") == Some(1),
        fill_after_ms: need(&fill, "after_ms")?,
        drop_sent: need(&dropped, "sent")?,
        drop_ok: need(&dropped, "ok")?,
        drop_tx_failed: need(&dropped, "tx_failed")?,
        drop_other_codes: (
            need(&dropped, "other_first")?,
            need(&dropped, "other_last")?,
        ),
        drop_max_us: need(&dropped, "max_us")?,
        drop_delivered: report.drop.received.saturating_sub(warm.drop.received),
        drop_disorder: report.drop.disorder,
        unfilled: field::<u8>(&unfill, "done") == Some(1),
        block_ok: need(&unfill, "ok")?,
        block_err: need(&unfill, "err")?,
        block_max_us: need(&unfill, "max_us")?,
        block_next,
        block_delivered: report.block.received.saturating_sub(warm.block.received),
        block_last: report.block.last,
        block_disorder: report.block.disorder,
    };
    publisher.quit();
    sub.quit();
    Ok(outcome)
}

/// Each way `o` departs from zenoh's definition of the two strategies on a full link.
fn congestion_findings(o: &Congestion) -> Vec<String> {
    let mut found = Vec::new();
    if !o.full {
        found.push(format!(
            "no Block put stayed in the call for 300 ms within {} ms of the relay stopping: \
             Block did not wait for the full link",
            o.fill_after_ms
        ));
    }
    if o.drop_sent == 0 {
        found.push("no Drop put was made while the link was full".to_owned());
    }
    if o.drop_max_us >= DROP_RETURNS_WITHIN_US {
        found.push(format!(
            "a Drop put took {} ms on the full link: it waited for room instead of dropping",
            o.drop_max_us / 1_000
        ));
    }
    if o.drop_sent > 0 && o.drop_delivered >= o.drop_sent {
        found.push(format!(
            "all {} Drop samples put while the link was full were delivered ({} puts answered \
             Z_OK): none was dropped",
            o.drop_sent, o.drop_ok
        ));
    }
    // A put tells its caller whether it sent the sample: zenoh-pico's answers
    // `_Z_ERR_TRANSPORT_TX_FAILED` for a send that failed (`vendor/zenoh-pico/src/net/primitives.c`
    // @ `if (_z_send_n_msg(zn, &msg, reliability, cong_ctrl, NULL) != _Z_RES_OK) {`), as its
    // dropping send fails on a held transmit lock (`vendor/zenoh-pico/src/transport/common/tx.c`
    // @ `_Z_INFO("Dropping zenoh message because of congestion control");`). Its peer reads none of the
    // writes to its peers (`vendor/zenoh-pico/src/transport/common/tx.c` @
    // `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`), so a peer's `Z_OK` says no
    // more than that no fewer were put than arrived.
    if o.drop_ok + o.drop_tx_failed != o.drop_sent {
        found.push(format!(
            "{} of {} Drop puts answered a code that is neither Z_OK nor \
             _Z_ERR_TRANSPORT_TX_FAILED (the first {}, the last {})",
            o.drop_sent.saturating_sub(o.drop_ok + o.drop_tx_failed),
            o.drop_sent,
            o.drop_other_codes.0,
            o.drop_other_codes.1
        ));
    }
    let told = if o.peer {
        o.drop_delivered <= o.drop_ok
    } else {
        o.drop_delivered == o.drop_ok
    };
    if !told {
        found.push(format!(
            "{} Drop samples reached the subscriber and {} puts answered Z_OK ({} answered \
             _Z_ERR_TRANSPORT_TX_FAILED): a put's answer did not say whether its sample was sent",
            o.drop_delivered, o.drop_ok, o.drop_tx_failed
        ));
    }
    if o.drop_disorder != 0 {
        found.push(format!(
            "{} Drop samples arrived out of order or twice",
            o.drop_disorder
        ));
    }
    if !o.unfilled {
        found.push("the filler's Block put never returned after the link drained".to_owned());
    }
    if o.block_err != 0 {
        found.push(format!("{} Block puts failed", o.block_err));
    }
    if o.block_max_us < BLOCK_WAITED_AT_LEAST_US {
        found.push(format!(
            "the longest Block put took {} ms: none waited out the full link",
            o.block_max_us / 1_000
        ));
    }
    if o.block_delivered != o.block_ok
        || o.block_last + 1 != i64::try_from(o.block_next).unwrap_or(i64::MAX)
    {
        found.push(format!(
            "{} of {} Block samples arrived, the last numbered {} of {}: a waiting put did \
             not deliver",
            o.block_delivered,
            o.block_ok,
            o.block_last,
            o.block_next.saturating_sub(1)
        ));
    }
    if o.block_disorder != 0 {
        found.push(format!(
            "{} Block samples arrived out of order or twice",
            o.block_disorder
        ));
    }
    found
}

fn assert_congestion_holds(o: &Congestion, role: &str) {
    let found = congestion_findings(o);
    assert!(
        found.is_empty(),
        "{role} ({}): congestion control departs from zenoh's definition on a full link:\n  {}\n{o:#?}",
        o.run,
        found.join("\n  ")
    );
}

/// The control: zenoh-pico in client mode, the configuration in which its congestion control
/// holds. A failure here is the harness's or the host's.
fn congestion_control_run(probes: &Probes) {
    let control = congestion_run(&probes.pico, "zenoh-pico", "client").unwrap_or_else(|e| {
        panic!(
            "CONTROL: the real zenoh-pico in client mode could not be measured, so this host or \
             the harness cannot carry the measurement and nothing is said about wz:\n{e}"
        )
    });
    println!("control: {control:#?}");
    assert_congestion_holds(
        &control,
        "CONTROL, the real zenoh-pico in client mode (a red here is the harness's or the \
         host's, not wz's)",
    );
}

/// A client's `Drop` returns and is not delivered on a full link, and its `Block` waits and
/// delivers: on the real zenoh-pico first, then on wz.
// wz-proves: none -- both ends of the subject run wz's library; the real zenoh-pico runs only
// as the control, against itself, so no exchange crosses implementations
#[test]
#[ignore = "runs real zenoh-pico and wz processes through a stalling relay; Layer S runs via \
            --ignored"]
fn link_qos_drop_and_block_on_a_full_stream_in_client_mode() {
    let probes = Probes::build();
    congestion_control_run(&probes);
    let subject = congestion_run(&probes.wz, "wz", "client").unwrap_or_else(|e| panic!("wz: {e}"));
    println!("subject: {subject:#?}");
    assert_congestion_holds(&subject, "wz");
}

/// A peer's `Drop` returns and is not delivered on a full link, and its `Block` waits and
/// delivers, on wz. The control is the client run of the real zenoh-pico, because a pico peer
/// does not hold the definition on a full link; that run is printed as the reference.
// wz-proves: none -- both ends of the subject run wz's library; the real zenoh-pico runs only
// as the control, against itself, so no exchange crosses implementations
#[test]
#[ignore = "runs real zenoh-pico and wz processes through a stalling relay; Layer S runs via \
            --ignored"]
fn link_qos_drop_and_block_on_a_full_stream_in_peer_mode() {
    let probes = Probes::build();
    congestion_control_run(&probes);
    match congestion_run(&probes.pico, "zenoh-pico", "peer") {
        Ok(reference) => println!(
            "reference, the real zenoh-pico in peer mode (not held): {:?}\n{reference:#?}",
            congestion_findings(&reference)
        ),
        Err(e) => println!("reference, the real zenoh-pico in peer mode (not held), ended: {e}"),
    }
    let subject = congestion_run(&probes.wz, "wz", "peer").unwrap_or_else(|e| panic!("wz: {e}"));
    println!("subject: {subject:#?}");
    assert_congestion_holds(&subject, "wz");
}

// ---------------------------------------------------------------------------------------------
// Reliability: a lossy, reordering group, and a stream cut in the middle.

/// How many samples of each stream go through the impaired relay, and how far apart; then the
/// fence, put through it unimpaired, so a loss at the tail is reported too.
const IMPAIRED_SAMPLES: u64 = 400;
const IMPAIRED_INTERVAL_US: u64 = 2_000;
const FENCE_SAMPLES: u64 = 5;
const FENCE_INTERVAL_US: u64 = 20_000;

/// The re-dial run: samples put before the cut, while the link is down, and once it carries
/// again, and how far apart.
const BEFORE_CUT: u64 = 150;
const DURING_CUT: u64 = 50;
const AFTER_REDIAL: u64 = 150;
const REDIAL_INTERVAL_US: u64 = 10_000;

/// How long the publisher has to dial again and carry a sample after the cut. zenoh-pico opens a
/// lost client session again at once and then once a second.
const REDIAL_WITHIN: Duration = Duration::from_secs(45);

/// How many times each library's run is repeated (`WZ_LINK_QOS_REPEATS`, 3 when unset).
fn repeats() -> u64 {
    env_number("WZ_LINK_QOS_REPEATS", 3).max(1)
}

/// The relay's first seed (`WZ_LINK_QOS_SEED`, the clock when unset); run `i` uses this plus `i`,
/// the same for both libraries.
fn first_seed() -> u64 {
    let clock = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            since.as_secs().rotate_left(32) ^ u64::from(since.subsec_nanos())
        });
    env_number("WZ_LINK_QOS_SEED", clock)
}

/// Each run of `runs`, the departures each showed, and the rate at which one reproduced. The
/// departures of the runs that showed one, each named with its run and its seed.
fn repeated<T: std::fmt::Debug>(
    who: &str,
    runs: u64,
    seed: u64,
    run: impl Fn(u64) -> Result<T, String>,
    findings: impl Fn(&T) -> Vec<String>,
) -> Vec<String> {
    let mut departed = Vec::new();
    for index in 0..runs {
        let run_seed = seed.wrapping_add(index);
        match run(run_seed) {
            Ok(outcome) => {
                let found = findings(&outcome);
                let verdict = if found.is_empty() { "held" } else { "departed" };
                println!(
                    "{who}, run {} of {runs}: {verdict}\n{outcome:#?}",
                    index + 1
                );
                if !found.is_empty() {
                    departed.push(format!(
                        "run {} (seed {run_seed}):\n    {}",
                        index + 1,
                        found.join("\n    ")
                    ));
                }
            }
            Err(e) => {
                println!("{who}, run {} of {runs}: could not be measured", index + 1);
                departed.push(format!(
                    "run {} (seed {run_seed}) could not be measured: {e}",
                    index + 1
                ));
            }
        }
    }
    let reproduced = departed.len() as u64;
    println!(
        "{who}: the definition held in {} of {runs} runs; a departure reproduced in \
         {reproduced} of {runs} ({}%)",
        runs - reproduced,
        reproduced * 100 / runs
    );
    departed
}

/// What one run over the impaired group measured.
#[derive(Debug, Default)]
struct Lossy {
    /// How many samples of each stream the publisher put, the first warm-up one included.
    rel_sent: u64,
    be_sent: u64,
    report: Report,
    relay: RelayStats,
}

/// A subscriber and a publisher, each on a group of its own, joined by the relay; a first sample
/// of each stream crosses it unimpaired, then each stream is put through the impairment, then a
/// fence of each through it unimpaired.
fn lossy_run(exe: &Path, library: &str, seed: u64) -> Result<Lossy, String> {
    let run = format!("{library}, relay seed {seed}");
    let port = wz_host_test_support::free_port;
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
    // A member learns another only from its join, carried here by the relay.
    for probe in [&mut sub, &mut publisher] {
        let line = probe.ask("peer 20000", "peer", Duration::from_secs(25))?;
        if line != "peer 1" {
            return Err(format!(
                "{}: learned no member through the relay (`{line}`)",
                probe.label
            ));
        }
    }
    warm_up(&mut publisher, &mut sub, "rel", |r| r.rel.received >= 1)?;
    warm_up(&mut publisher, &mut sub, "be", |r| r.be.received >= 1)?;

    relay.impair(true);
    let paced =
        Duration::from_micros(IMPAIRED_SAMPLES * IMPAIRED_INTERVAL_US) + Duration::from_secs(30);
    for stream in ["rel", "be"] {
        publisher.ask(
            &format!("put {stream} {IMPAIRED_SAMPLES} {IMPAIRED_INTERVAL_US}"),
            &format!("put {stream}"),
            paced,
        )?;
    }
    relay.impair(false);
    // What the relay still holds is handed on before the fence, which would overtake it.
    std::thread::sleep(Duration::from_micros(DELAY_MIN_US + DELAY_JITTER_US) * 4);
    let rel_fence = publisher.ask(
        &format!("put rel {FENCE_SAMPLES} {FENCE_INTERVAL_US}"),
        "put rel",
        Duration::from_secs(30),
    )?;
    let be_fence = publisher.ask(
        &format!("put be {FENCE_SAMPLES} {FENCE_INTERVAL_US}"),
        "put be",
        Duration::from_secs(30),
    )?;
    let rel_sent: u64 = need(&rel_fence, "next")?;
    let be_sent: u64 = need(&be_fence, "next")?;
    let (rel_last, be_last) = (last_number(rel_sent), last_number(be_sent));
    let report = settle(
        &mut sub,
        |r| r.rel.last >= rel_last && r.be.last >= be_last,
        Duration::from_secs(15),
    )?;
    let outcome = Lossy {
        rel_sent,
        be_sent,
        report,
        relay: relay.stats(),
    };
    publisher.quit();
    sub.quit();
    Ok(outcome)
}

/// Every reliable sample of the publisher's accounted for: received, or reported missed by the
/// advanced subscriber's listener, from the first one received to the last one put.
fn accounting_finding(rel: &Rx, missed: u64, miss_events: u64) -> Option<String> {
    let accounted = i64::try_from(rel.received + missed).unwrap_or(i64::MAX);
    (accounted != rel.span()).then(|| {
        format!(
            "{} reliable samples arrived (over {} gaps) and the miss listener reported {} in {} \
             calls, where {} were put from the first one received: {} were neither received \
             nor reported missed",
            rel.received,
            rel.gaps,
            missed,
            miss_events,
            rel.span(),
            rel.span() - accounted
        )
    })
}

/// Each way a lossy run departs from zenoh's definition of reliability on a datagram link.
fn lossy_findings(o: &Lossy) -> Vec<String> {
    let (rel, be, relay) = (&o.report.rel, &o.report.be, &o.relay);
    let mut found = Vec::new();
    if relay.lost == 0 || relay.reordered == 0 {
        found.push(format!(
            "the relay lost {} and reordered {} of the {} frames it impaired ({} datagrams handed \
             on): the run measured nothing",
            relay.lost, relay.reordered, relay.impaired, relay.forwarded
        ));
    }
    if rel.disorder != 0 {
        found.push(format!(
            "{} reliable samples arrived out of order or twice",
            rel.disorder
        ));
    }
    if rel.last != last_number(o.rel_sent) {
        found.push(format!(
            "the last reliable sample to arrive is numbered {} of {}: the fence put after the \
             impairment did not arrive",
            rel.last,
            last_number(o.rel_sent)
        ));
    }
    found.extend(accounting_finding(
        rel,
        o.report.missed,
        o.report.miss_events,
    ));
    if be.disorder != 0 {
        found.push(format!(
            "{} best-effort samples arrived out of order or twice",
            be.disorder
        ));
    }
    if be.last != last_number(o.be_sent) {
        found.push(format!(
            "the last best-effort sample to arrive is numbered {} of {}: the fence did not arrive",
            be.last,
            last_number(o.be_sent)
        ));
    }
    found
}

/// What one run across a cut stream measured.
#[derive(Debug, Default)]
struct Redial {
    accepted_before_cut: usize,
    accepted_after: usize,
    /// From the cut until a sample crossed the relay again.
    carried_again_after_ms: u64,
    /// The number of the first reliable sample put once the link carried again and the
    /// publisher matched the subscriber again.
    after_from: u64,
    rel_sent: u64,
    report: Report,
}

/// A client publisher that dials a listening subscriber through the relay puts reliable samples;
/// the relay cuts the stream in the middle and the publisher goes on putting while it is down;
/// once it has dialled again and a sample crosses, it puts the rest.
fn redial_run(exe: &Path, library: &str) -> Result<Redial, String> {
    let run = format!("{library} client");
    let sub_port = wz_host_test_support::free_port();
    let mut sub = Probe::spawn(
        exe,
        &[
            "sub",
            "peer",
            "listen",
            &format!("tcp/127.0.0.1:{sub_port}"),
        ],
        format!("{run} subscriber"),
    )?;
    let proxy = StreamProxy::start(sub_port);
    let mut publisher = Probe::spawn(
        exe,
        &[
            "pub",
            "client",
            "connect",
            &format!("tcp/127.0.0.1:{}", proxy.port),
        ],
        format!("{run} publisher"),
    )?;
    expect_match(&mut publisher, "rel", &run)?;
    expect_match(&mut publisher, "be", &run)?;
    warm_up(&mut publisher, &mut sub, "rel", |r| r.rel.received >= 1)?;
    let paced =
        |count: u64| Duration::from_micros(count * REDIAL_INTERVAL_US) + Duration::from_secs(30);
    publisher.ask(
        &format!("put rel {BEFORE_CUT} {REDIAL_INTERVAL_US}"),
        "put rel",
        paced(BEFORE_CUT),
    )?;
    let accepted_before_cut = proxy.accepted();
    let be_before = sub.report()?.be.received;
    proxy.cut();
    let cut_at = Instant::now();
    publisher.ask(
        &format!("put rel {DURING_CUT} {REDIAL_INTERVAL_US}"),
        "put rel",
        paced(DURING_CUT),
    )?;
    // The link carries again once a best-effort probe put now crosses it.
    loop {
        publisher.ask("put be 1 0", "put be", Duration::from_secs(10))?;
        std::thread::sleep(Duration::from_millis(500));
        if proxy.accepted() > accepted_before_cut && sub.report()?.be.received > be_before {
            break;
        }
        if cut_at.elapsed() > REDIAL_WITHIN {
            return Err(format!(
                "{run}: no sample crossed again within {REDIAL_WITHIN:?} of the cut (the relay \
                 carried {} connection(s))",
                proxy.accepted()
            ));
        }
    }
    let carried_again_after_ms = u64::try_from(cut_at.elapsed().as_millis()).unwrap_or(u64::MAX);
    expect_match(&mut publisher, "rel", &run)?;
    let after = publisher.ask(
        &format!("put rel {AFTER_REDIAL} {REDIAL_INTERVAL_US}"),
        "put rel",
        paced(AFTER_REDIAL),
    )?;
    let rel_sent: u64 = need(&after, "next")?;
    let rel_last = last_number(rel_sent);
    let report = settle(
        &mut sub,
        |r| r.rel.last >= rel_last,
        Duration::from_secs(20),
    )?;
    let outcome = Redial {
        accepted_before_cut,
        accepted_after: proxy.accepted(),
        carried_again_after_ms,
        after_from: rel_sent.saturating_sub(AFTER_REDIAL),
        rel_sent,
        report,
    };
    publisher.quit();
    sub.quit();
    Ok(outcome)
}

/// Each way a run across the cut departs from zenoh's definition of reliable delivery.
fn redial_findings(o: &Redial) -> Vec<String> {
    let rel = &o.report.rel;
    let mut found = Vec::new();
    if o.accepted_after <= o.accepted_before_cut {
        found.push("the publisher never dialled the relay again after the cut".to_owned());
    }
    if rel.disorder != 0 {
        found.push(format!(
            "{} reliable samples arrived out of order or twice across the cut",
            rel.disorder
        ));
    }
    if rel.last != last_number(o.rel_sent) {
        found.push(format!(
            "the last reliable sample to arrive is numbered {} of {}: delivery did not resume \
             after the re-dial ({} ms after the cut)",
            rel.last,
            last_number(o.rel_sent),
            o.carried_again_after_ms
        ));
    }
    let after_from = i64::try_from(o.after_from).unwrap_or(i64::MAX);
    if rel.last_gap_at > after_from {
        found.push(format!(
            "a reliable sample put after the link carried again was lost: the latest gap ends at \
             {}, the samples put after the re-dial start at {after_from}",
            rel.last_gap_at
        ));
    }
    found.extend(accounting_finding(
        rel,
        o.report.missed,
        o.report.miss_events,
    ));
    found
}

/// Reliable samples over a group whose relay loses, delays and reorders the publisher's frames
/// arrive in order and are each received or reported missed, and best-effort ones arrive in
/// order: on the real zenoh-pico first, then on wz, each repeated with the same relay seeds.
// wz-proves: none -- both ends of the subject run wz's library; the real zenoh-pico runs only
// as the control, against itself, so no exchange crosses implementations
#[test]
#[ignore = "runs real zenoh-pico and wz processes on two groups of the loopback interface \
            joined by an impairing relay; Layer S runs via --ignored"]
fn link_qos_reliable_samples_over_a_lossy_group_arrive_in_order_or_are_reported_missed() {
    let probes = Probes::build();
    let (runs, seed) = (repeats(), first_seed());
    println!(
        "relay seed {seed} (WZ_LINK_QOS_SEED={seed} replays the same faults), {runs} runs a \
         library (WZ_LINK_QOS_REPEATS)"
    );
    let control = repeated(
        "CONTROL, the real zenoh-pico",
        runs,
        seed,
        |run_seed| lossy_run(&probes.pico, "zenoh-pico", run_seed),
        lossy_findings,
    );
    assert!(
        control.is_empty(),
        "CONTROL: the real zenoh-pico departed in {} of {runs} runs, so this host or the harness \
         cannot carry the measurement and nothing is said about wz:\n{}",
        control.len(),
        control.join("\n")
    );
    let subject = repeated(
        "wz",
        runs,
        seed,
        |run_seed| lossy_run(&probes.wz, "wz", run_seed),
        lossy_findings,
    );
    assert!(
        subject.is_empty(),
        "wz departed from zenoh's reliability over a lossy, reordering group in {} of {runs} \
         runs:\n{}",
        subject.len(),
        subject.join("\n")
    );
}

/// A client's reliable samples across a stream that is cut and dialled again arrive in order and
/// never twice, each lost one is reported missed, and nothing put once the link carries again is
/// lost: on the real zenoh-pico first, then on wz, each repeated.
// wz-proves: none -- both ends of the subject run wz's library; the real zenoh-pico runs only
// as the control, against itself, so no exchange crosses implementations
#[test]
#[ignore = "runs real zenoh-pico and wz processes through a relay that cuts the stream; Layer S \
            runs via --ignored"]
fn link_qos_reliable_delivery_across_a_cut_and_redialled_stream() {
    let probes = Probes::build();
    let (runs, seed) = (repeats(), first_seed());
    let control = repeated(
        "CONTROL, the real zenoh-pico",
        runs,
        seed,
        |_| redial_run(&probes.pico, "zenoh-pico"),
        redial_findings,
    );
    assert!(
        control.is_empty(),
        "CONTROL: the real zenoh-pico departed in {} of {runs} runs, so this host or the harness \
         cannot carry the measurement and nothing is said about wz:\n{}",
        control.len(),
        control.join("\n")
    );
    let subject = repeated(
        "wz",
        runs,
        seed,
        |_| redial_run(&probes.wz, "wz"),
        redial_findings,
    );
    assert!(
        subject.is_empty(),
        "wz departed from zenoh's reliable delivery across a cut and re-dialled stream in {} of \
         {runs} runs:\n{}",
        subject.len(),
        subject.join("\n")
    );
}
