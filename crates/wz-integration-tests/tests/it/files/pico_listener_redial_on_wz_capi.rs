// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session that dials a real zenoh-pico peer listener, loses its stream and dials it again
//! carries both ways once the new link is up, whichever of the two links the listener learns of
//! first.
//!
//! ## Why the order matters
//!
//! A zenoh-pico listener takes every link that ends its handshake as a peer of its own, with no
//! look at the zid it already holds (`vendor/zenoh-pico/src/transport/peer.c` @
//! `z_result_t _z_transport_peer_unicast_add(`), so a dialler that dials again before the
//! listener has read the old link's end is held twice for a while. The listener drops a peer when
//! its read finds the stream closed (`vendor/zenoh-pico/src/transport/unicast/read.c` @
//! `return _Z_UNICAST_PEER_READ_STATUS_SOCKET_CLOSED;`) or when its lease runs out
//! (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
//! `_Z_INFO("Deleting peer because it has expired after %zums", ztu->_common._lease);`); a read
//! that fails otherwise is read again later (`vendor/zenoh-pico/src/transport/unicast/read.c` @
//! `return _Z_UNICAST_PEER_READ_STATUS_PENDING_DATA;`). Which of the two comes first is the
//! host's: a stream ended by a reset reads as closed after its first error on one host and as an
//! error on every read on another, which leaves the old peer to the lease.
//!
//! The relay of `pico_link_harness` makes each order on this host. `BothEnds` closes both ends
//! of the stream, so the listener reads the end before the dialler is back. `DiallerEnd` closes
//! only the dialler's end and leaves the listener's open and silent, so the listener holds the old
//! link beside the new one until its lease ends it; `DiallerReset` does the same with a reset in
//! place of the end, which fails the dialler's next send as well as its read. `SendFail` closes
//! nothing and loses what the dialler sends: its sends fail to arrive, the listener's still reach
//! it, and the old link ends when the listener's lease of the dialler does.
//!
//! The same faults are put between a wz listener and each dialler, the zenoh-pico client and a wz
//! client: a wz listener whose `link-takeover` is `keep-held`, the default, holds the old link as
//! zenoh-pico's does, and owes the dialler the same recovery.
//!
//! ## The control
//!
//! zenoh-pico's own client opens a lost session again by itself
//! (`vendor/zenoh-pico/src/net/session.c` @
//! `_z_fut_fn_result_t _z_client_reopen_task_fn(void *ztc_arg, _z_executor_t *executor) {`), so it
//! is the dialler of the control, against the same listener under the same cuts; a zenoh-pico peer
//! does not dial a lost peer again (`vendor/zenoh-pico/src/transport/manager.c` @
//! `peer->_state = _Z_PENDING_PEER_STATE_DONE;`) and has no run of its own here. wz's dialler is
//! a client for the same reason: under its `reconnect` policy's default, `as-mode`, a client dials
//! a lost endpoint again at once and every `reconnect-interval-ms`, as zenoh-pico's client, and a
//! peer, as zenoh-pico's peer, never. A control that fails says the harness or the host cannot
//! carry the measurement, and nothing about wz.
//!
//! A red of the subject means: the dialler never dialled again; no sample crossed within
//! `REDIAL_WITHIN` of the cut; a sample put once the link carried again was lost; samples out of
//! order or twice.

use std::path::Path;
use std::time::{Duration, Instant};

use super::pico_link_harness::{
    expect_match, last_number, need, settle, warm_up, Probe, Probes, Report, StreamProxy,
};

/// Samples put before the cut, while the link is down, and once it carries again, and how far
/// apart.
const BEFORE_CUT: u64 = 50;
const DURING_CUT: u64 = 20;
const AFTER_REDIAL: u64 = 100;
const INTERVAL_US: u64 = 10_000;

/// How long the dialler has to dial again and carry a sample after the cut: past the listener's
/// lease of ten seconds, which ends the old peer under `Cut::DiallerEnd` and `Cut::DiallerReset`
/// and the old link under `Cut::SendFail`.
const REDIAL_WITHIN: Duration = Duration::from_secs(45);

/// Which end of the stream the cut closes.
#[derive(Clone, Copy, Debug)]
enum Cut {
    /// Both: the listener reads the old link's end before the dialler dials again.
    BothEnds,
    /// The dialler's alone: the listener holds the old link beside the new one until its lease
    /// ends it.
    DiallerEnd,
    /// The dialler's alone, reset: as `DiallerEnd`, the dialler reading a reset in place of the
    /// end and failing its next send.
    DiallerReset,
    /// Neither: what the dialler sends is lost and what the listener sends reaches it, until the
    /// listener's lease of the dialler ends the old link.
    SendFail,
}

/// Every fault a run puts on the stream.
const CUTS: [Cut; 4] = [
    Cut::BothEnds,
    Cut::DiallerEnd,
    Cut::DiallerReset,
    Cut::SendFail,
];

/// What one run across a cut stream measured.
#[derive(Debug, Default)]
struct Crossed {
    run: String,
    accepted_before_cut: usize,
    accepted_after: usize,
    /// From the cut until a sample crossed the relay again.
    carried_again_after_ms: u64,
    /// The number of the first reliable sample put once the link carried again.
    after_from: u64,
    rel_sent: u64,
    report: Report,
}

/// The dialler, the library it is built on and the mode it opens in.
#[derive(Clone, Copy)]
struct Dialler<'a> {
    exe: &'a Path,
    library: &'a str,
    mode: &'a str,
}

/// The listener, a peer, and the library it is built on.
#[derive(Clone, Copy)]
struct Listener<'a> {
    exe: &'a Path,
    library: &'a str,
}

/// A peer of `listener` that listens and `dialler`, which dials it through the relay, one of
/// them publishing and the other subscribing (`dialler_publishes`); the relay faults the stream
/// as `cut` says while reliable samples flow, and once the dialler has dialled again and a sample
/// crosses, the rest are put.
fn crossed_run(
    listener: Listener<'_>,
    dialler: Dialler<'_>,
    dialler_publishes: bool,
    cut: Cut,
) -> Result<Crossed, String> {
    let run = format!(
        "{} {} dialling a {} listener, {} at the dialler, {cut:?}",
        dialler.library,
        dialler.mode,
        listener.library,
        if dialler_publishes {
            "publishing"
        } else {
            "subscribing"
        }
    );
    let (listening_role, dialling_role) = if dialler_publishes {
        ("sub", "pub")
    } else {
        ("pub", "sub")
    };
    let port = wz_host_test_support::free_port();
    let listening = Probe::spawn(
        listener.exe,
        &[
            listening_role,
            "peer",
            "listen",
            &format!("tcp/127.0.0.1:{port}"),
        ],
        format!("{run}: the listener"),
    )?;
    let proxy = StreamProxy::start(port);
    let dialling = Probe::spawn(
        dialler.exe,
        &[
            dialling_role,
            dialler.mode,
            "connect",
            &format!("tcp/127.0.0.1:{}", proxy.port),
        ],
        format!("{run}: the dialler"),
    )?;
    let (mut publisher, mut sub) = if dialler_publishes {
        (dialling, listening)
    } else {
        (listening, dialling)
    };
    expect_match(&mut publisher, "rel", &run)?;
    expect_match(&mut publisher, "be", &run)?;
    warm_up(&mut publisher, &mut sub, "rel", |r| r.rel.received >= 1)?;
    let paced = |count: u64| Duration::from_micros(count * INTERVAL_US) + Duration::from_secs(30);
    publisher.ask(
        &format!("put rel {BEFORE_CUT} {INTERVAL_US}"),
        "put rel",
        paced(BEFORE_CUT),
    )?;
    let accepted_before_cut = proxy.accepted();
    let be_before = sub.report()?.be.received;
    match cut {
        Cut::BothEnds => proxy.cut(),
        Cut::DiallerEnd => proxy.cut_dialler_ends(),
        Cut::DiallerReset => proxy.reset_dialler_ends(),
        Cut::SendFail => proxy.lose_dialler_sends(),
    }
    let cut_at = Instant::now();
    publisher.ask(
        &format!("put rel {DURING_CUT} {INTERVAL_US}"),
        "put rel",
        paced(DURING_CUT),
    )?;
    // The link carries again once a best-effort put crosses it.
    loop {
        publisher.ask("put be 1 0", "put be", Duration::from_secs(10))?;
        std::thread::sleep(Duration::from_millis(500));
        if proxy.accepted() > accepted_before_cut && sub.report()?.be.received > be_before {
            break;
        }
        if cut_at.elapsed() > REDIAL_WITHIN {
            return Err(format!(
                "{run}: no sample crossed again within {REDIAL_WITHIN:?} of the cut (the relay \
                 carried {} connection(s), {accepted_before_cut} before the cut)",
                proxy.accepted()
            ));
        }
    }
    let carried_again_after_ms = u64::try_from(cut_at.elapsed().as_millis()).unwrap_or(u64::MAX);
    expect_match(&mut publisher, "rel", &run)?;
    let after = publisher.ask(
        &format!("put rel {AFTER_REDIAL} {INTERVAL_US}"),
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
    let outcome = Crossed {
        run,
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

/// Each way a run across the cut departs from what the dialler's new link owes.
fn crossed_findings(o: &Crossed) -> Vec<String> {
    let rel = &o.report.rel;
    let mut found = Vec::new();
    if o.accepted_after <= o.accepted_before_cut {
        found.push("the dialler never dialled the relay again after the cut".to_owned());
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
    found
}

/// Every run of `dialler` against `listener`, each cut and each direction, as one line per
/// departure.
fn departures(listener: Listener<'_>, dialler: Dialler<'_>) -> Vec<String> {
    let mut found = Vec::new();
    for cut in CUTS {
        for dialler_publishes in [true, false] {
            match crossed_run(listener, dialler, dialler_publishes, cut) {
                Ok(outcome) => {
                    println!("{outcome:#?}");
                    found.extend(
                        crossed_findings(&outcome)
                            .into_iter()
                            .map(|f| format!("{}: {f}", outcome.run)),
                    );
                }
                Err(e) => found.push(e),
            }
        }
    }
    found
}

/// A wz client that dials a zenoh-pico peer listener, loses its stream and dials it again carries
/// every sample put once the new link is up, both ways, whether the listener read the old link's
/// end first or holds it until its lease ends it: on the real zenoh-pico client first, then on wz.
// wz-proves: none -- the dial again it witnesses is the cooperative engine's own, which no
// feature gates; `session-reconnect`'s code, the declaration cache, is not in the drop-in
#[test]
#[ignore = "runs real zenoh-pico and wz processes through a relay that cuts the stream; Layer S \
            runs via --ignored"]
fn a_client_that_dials_a_pico_listener_again_carries_both_ways_whichever_end_it_reads_first() {
    let probes = Probes::build();
    let pico = Listener {
        exe: &probes.pico,
        library: "zenoh-pico",
    };
    control(&probes, pico);
    let subject = departures(pico, wz_client(&probes));
    assert!(
        subject.is_empty(),
        "a wz client departed across a cut and re-dialled stream to a zenoh-pico listener:\n{}",
        subject.join("\n")
    );
}

/// The zenoh-pico client that dials a zenoh-pico listener under every cut: what qualifies the
/// host and the harness. A departure fails the test with nothing said of wz.
fn control(probes: &Probes, pico: Listener<'_>) {
    let control = departures(
        pico,
        Dialler {
            exe: &probes.pico,
            library: "zenoh-pico",
            mode: "client",
        },
    );
    assert!(
        control.is_empty(),
        "CONTROL: the real zenoh-pico client departed, so this host or the harness cannot carry \
         the measurement and nothing is said about wz:\n{}",
        control.join("\n")
    );
}

/// The wz client that dials: the mode whose default dials a lost endpoint again.
fn wz_client(probes: &Probes) -> Dialler<'_> {
    Dialler {
        exe: &probes.wz,
        library: "wz",
        mode: "client",
    }
}

/// A wz peer listener whose dialler loses its stream under each cut and dials it again carries
/// every sample put once the new link is up, both ways, to the zenoh-pico client and to a wz
/// client: the zenoh-pico client against a zenoh-pico listener first, the CONTROL, then each
/// dialler against wz.
// wz-proves: none -- the wz listener holds and drops links as the cooperative engine always
// does; `session-reconnect`'s code, the declaration cache, is not in the drop-in
#[test]
#[ignore = "runs real zenoh-pico and wz processes through a relay that faults the stream; Layer S \
            runs via --ignored"]
fn a_wz_listener_carries_both_ways_again_after_each_fault_on_its_diallers_stream() {
    let probes = Probes::build();
    control(
        &probes,
        Listener {
            exe: &probes.pico,
            library: "zenoh-pico",
        },
    );
    let wz = Listener {
        exe: &probes.wz,
        library: "wz",
    };
    let mut subject = departures(
        wz,
        Dialler {
            exe: &probes.pico,
            library: "zenoh-pico",
            mode: "client",
        },
    );
    subject.extend(departures(wz, wz_client(&probes)));
    assert!(
        subject.is_empty(),
        "a dialler departed across a faulted and re-dialled stream to a wz listener:\n{}",
        subject.join("\n")
    );
}
