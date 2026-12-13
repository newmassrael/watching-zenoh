// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2745 (open-debt item 665) — the `adminspace-read` permit is re-read on
//! every GET, witnessed on ONE session.
//!
//! ## The gap this closes, and why it is not the test next door
//!
//! `wz_storage_host_adminspace_read_permit_flips_over_the_wire` already drives
//! GRANT -> REVOKE -> RE-GRANT against this host with three pico `z_get`s and
//! two `z_put`s, and it is a real witness — of PER-CONNECTION liveness. A
//! stock pico `z_get` is a one-shot process, so each of those GETs arrives on
//! its own connection, and a host that resolved the permit once per connection
//! would answer all three exactly the same way.
//!
//! R2374 MEASURED that rather than arguing it: freezing the permit beside
//! `get_cfg` — precisely the defect the atom's residual names — left all three
//! of that lane's tests GREEN. The residual has been exactly the distance
//! between per-connection and per-GET ever since, and it is not academic here:
//! this host multi-accepts and serves many GETs on one client session, so a
//! per-connection resolve is the frozen permit again, scoped to a session.
//!
//! The instrument was missing, not the property. `wz-e2e-admin-probe` (R2745)
//! is that instrument: it DIALS, holds ONE session, and runs an ordered
//! GET -> PUT -> GET script on it.
//!
//! ## What makes this a per-GET witness
//!
//! One probe PROCESS, one session, one connection, and the permit revoked
//! between the two GETs on it. A host that captured the permit at setup
//! answers both GETs the same way; a host that re-read it at CONNECTION setup
//! also answers both the same way, because there is only one connection here
//! and it predates the revoke. Only a host that re-reads it per REQUEST can
//! answer the second GET differently — which is the whole of the distinction
//! the residual names.
//!
//! ## The population, not just the absence
//!
//! The first GET is the population: it must answer with at least one reply. An
//! absence asserted without it is satisfied by a host that answers nothing at
//! all — a session that never reached the admin surface, a selector that
//! matched nothing, a probe whose reply plane was compiled out. The test reads
//! BOTH counts off the probe's own `replies=` lines.
//!
//! ## Why the probe's count and not its verdict
//!
//! The probe reports `replies=<n>` and knows nothing about permits. What
//! `n == 0` MEANS on this host is this file's reading, which keeps the
//! instrument reusable for the peer and router-hat hosts that make the same
//! live-slice claim.
//!
//! ## On both engines
//!
//! The tokio storage host's permit is written from outside by wz's own `admin-read` key. The
//! cooperative engine's (`--coop-engine`) is not: its admin space is the zenoh crate's, whose
//! configuration takes a write of a key under `plugins/` alone, as upstream's does
//! (`zenoh/src/api/config.rs` @ `fn ensure_config_key_is_dynamically_writable`), so a client granted
//! the write permission cannot grant itself the read one. Its form drives the same script with
//! upstream's key and witnesses the other half: the write is refused by name, and the session that
//! made it, and one opened after the refusal, are served as before. That the node reads the permit
//! at each query is `wz-zenoh`'s `a_node_reads_its_read_permission_at_each_get_of_one_session`,
//! which moves the permit inside the process.

use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use wz_integration_tests::common::{
    assert_demo_binary_newer_than_sources, config_write_refusal, graceful_terminate, read_captured,
    wait_for_capture_alive, wait_for_substring, wz_e2e_admin_probe_binary, ChildGuard, DemoRun,
    PortReservation, COOP_RUN, TOKIO_RUN,
};

/// How long the probe's whole script may take. Generous against the host's
/// readiness and the two round trips; the probe bounds each STEP itself and
/// says so in its log, so a timeout here is a process that never finished
/// rather than a step that hung silently.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(30);

// NO cross-impl proof marker here, and its ABSENCE is the correct statement
// rather than an omission: both ends of this fixture are wz, so the file spawns
// and links no foreign implementation and Layer A4 refuses it a marker of any
// kind — including the `none` form, which is for a file that COULD adjudicate
// and declines to. This one could not. That is the whole shape of the thing:
// the property is that the permit is re-read per GET, only a client issuing two
// GETs on ONE session separates that from per-connection, and every foreign
// client this tree can drive is one-shot. The atom's foreign witnesses are
// untouched and still carry their own markers in Layers E6g, E6i and E7g.
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features adminspace-config-hotreload,adminspace-read,adminspace-write + wz-e2e-admin-probe); Layer E6j runs via --ignored"]
fn wz_storage_host_admin_read_permit_is_resolved_per_get_not_per_connection() {
    let mut host = Host::permissive(TOKIO_RUN);
    let root = host.root.clone();

    // ── ONE probe process: GET, revoke, GET. All three on one session. ──
    let (mut probe, script) = host.probed(&[
        ("--get", format!("{root}/**")),
        ("--put", format!("{root}/config/admin-read=false")),
        ("--get", format!("{root}/**")),
    ]);

    // The host must have APPLIED the revoke. Read from the host rather than
    // inferred from the probe's PUT succeeding: a Push that left the probe and
    // a permit that moved are different facts, and only the second one makes
    // the second GET's count mean anything.
    let h_after = match wait_for_substring(
        &mut host.log,
        // R2864 — the library handler's line since R2860 (`admin_space.rs`).
        "adminspace config-write: read permit set to false",
        Duration::from_secs(10),
    ) {
        Ok(c) => c,
        Err(c) => panic!(
            "the host never applied the admin-read revoke the probe PUT\n--- host ---\n{c}\n\
             --- probe ---\n{script}"
        ),
    };

    let first = step_reply_count(&script, 1);
    let third = step_reply_count(&script, 3);

    graceful_terminate(probe.child_mut(), Duration::from_secs(5));
    graceful_terminate(host.child.child_mut(), Duration::from_secs(5));

    // THE POPULATION. Without this the absence below is satisfied by a probe
    // that reached nothing.
    assert!(
        first >= 1,
        "the permissive host must serve its admin surface to the probe's FIRST GET, \
         or the second GET's absence is asserted against nothing\n--- probe ---\n{script}\n\
         --- host ---\n{h_after}"
    );
    // THE WITNESS. Same session, same connection, permit revoked in between.
    assert_eq!(
        third, 0,
        "a GET issued AFTER the wire revoked the permit, ON THE SAME SESSION as the \
         first, must be denied. A non-zero count here is the permit being resolved \
         once per CONNECTION (or once per process) rather than per request — the \
         distinction open-debt item 665 exists for, and the one a one-shot pico \
         client cannot see.\n--- probe ---\n{script}\n--- host ---\n{h_after}"
    );
}

/// The cooperative engine's storage host, granted the write permission, refuses a client's write of
/// its read permission as upstream does and goes on serving: the session that wrote it, and a
/// session a second probe opens beside it once the refusal is logged. Turned red by a node that
/// applies the write, one that drops it without the refusal, or one that refuses the second probe.
#[test]
#[ignore = "binary-dep e2e (wz-ap-demo --features engine-coop,zenoh-config + wz-e2e-admin-probe); Layer E6j runs via --ignored"]
fn wz_storage_host_serves_a_session_whose_write_of_the_read_permit_it_refused_coop_engine() {
    const PERMIT: &str = "adminspace/permissions/read";
    let mut host = Host::permissive(COOP_RUN);
    let root = host.root.clone();

    let (mut probe, script) = host.probed(&[
        ("--get", format!("{root}/**")),
        ("--put", format!("{root}/config/{PERMIT}=false")),
        ("--get", format!("{root}/**")),
    ]);
    let refusal = config_write_refusal(&root, PERMIT, "false");
    if let Err(c) = wait_for_substring(&mut host.log, &refusal, Duration::from_secs(10)) {
        panic!(
            "the node never said it refused the write\n--- expected ---\n{refusal}\n\
             --- host ---\n{c}\n--- probe ---\n{script}"
        );
    }
    // The write is judged by now, so a permit it moved would deny this GET. The first probe still
    // holds its session: the two are two nodes to the host.
    let (mut later, after) = host.probed(&[("--get", format!("{root}/**"))]);
    let log = read_captured(&mut host.log);

    graceful_terminate(later.child_mut(), Duration::from_secs(5));
    graceful_terminate(probe.child_mut(), Duration::from_secs(5));
    graceful_terminate(host.child.child_mut(), Duration::from_secs(5));

    for (said, step) in [(&script, 1), (&script, 3), (&after, 1)] {
        assert!(
            step_reply_count(said, step) >= 1,
            "the node's read permission is what its document states, so it serves each GET\n\
             --- probe ---\n{said}\n--- host ---\n{log}"
        );
    }
}

/// A storage host of one leg, granted the write permission and serving its admin space.
struct Host {
    child: ChildGuard,
    /// What it logs.
    log: File,
    addr: String,
    /// Its admin root, `@/<zid>/<whatami>`.
    root: String,
}

impl Host {
    /// Start `run`'s storage host with both permissions granted and wait until it serves. It
    /// starts PERMISSIVE (no `--no-admin-read`): the write from outside comes mid-session, which is
    /// the event the second GET must see.
    fn permissive(run: DemoRun) -> Self {
        let demo = (run.demo)();
        // The host must be the build that parses `--config-write-permit` and
        // compiles both gates in; an older binary would ignore the flag, refuse
        // the PUT, and the failure would read as "the permit never moved" rather
        // than "the binary is stale".
        assert_demo_binary_newer_than_sources(&demo);
        let port_res = PortReservation::pick();
        let addr = format!("127.0.0.1:{}", port_res.port());
        let mut log = tempfile::tempfile().expect("tempfile for storage-host stderr");
        let writer = log.try_clone().expect("dup storage-host stderr handle");
        let mut child = ChildGuard::wrap(
            "wz-ap-demo storage host (--storage-host --config-write-permit)",
            run.command(&demo)
                .arg("--storage-host")
                .arg(&addr)
                .arg("--config-write-permit")
                .env("RUST_LOG", "info")
                .stdout(Stdio::null())
                .stderr(Stdio::from(writer))
                .spawn()
                .expect("spawn wz-ap-demo storage host"),
        );
        let (said, root) = wait_for_capture_alive(
            child.child_mut(),
            &mut log,
            Duration::from_secs(5),
            "the storage host's admin space",
            |said| {
                let (_, rest) = said.split_once("adminspace config GET at ")?;
                let (key, _) = rest.split_once('\n')?;
                Some((
                    said.to_owned(),
                    key.trim().strip_suffix("/config")?.to_owned(),
                ))
            },
        )
        .unwrap_or_else(|why| panic!("{why}"));
        // Both gates ACTIVE and in the state this test needs, asserted rather than
        // assumed: with `adminspace-read` compiled out the permit line reads
        // `= true` whatever happens, and the revoke below would prove nothing.
        assert!(
            said.contains("adminspace read permit = true"),
            "this host must START permissive\n--- host ---\n{said}"
        );
        assert!(
            said.contains("adminspace write permit = true"),
            "--config-write-permit must grant the write gate; without it the PUT is \
             refused for another reason\n--- host ---\n{said}"
        );
        drop(port_res);
        Self {
            child,
            log,
            addr,
            root,
        }
    }

    /// Run a probe's `steps` on one session of its own to their end: the probe, which holds that
    /// session until it is dropped, and what it logged. A probe that ends before its script does,
    /// its session refused for one, or that gives its script up, fails the test there with what it
    /// said.
    fn probed(&mut self, steps: &[(&str, String)]) -> (ChildGuard, String) {
        let mut log = tempfile::tempfile().expect("tempfile for probe stderr");
        let writer = log.try_clone().expect("dup probe stderr handle");
        let mut probe = ChildGuard::wrap(
            "wz-e2e-admin-probe (its steps on one session)",
            probe_command(&wz_e2e_admin_probe_binary(), &self.addr, steps)
                .stdout(Stdio::null())
                .stderr(Stdio::from(writer))
                .spawn()
                .expect("spawn wz-e2e-admin-probe"),
        );
        let complete = format!("SCRIPT COMPLETE steps={}", steps.len());
        let ended = wait_for_capture_alive(
            probe.child_mut(),
            &mut log,
            SCRIPT_TIMEOUT,
            "the end of the probe's script",
            |said| {
                if said.contains(&complete) {
                    return Some(Ok(said.to_owned()));
                }
                said.contains("SCRIPT ABORTED")
                    .then(|| Err(format!("the probe gave its script up\n{said}")))
            },
        );
        match ended {
            Ok(Ok(said)) => (probe, said),
            Ok(Err(why)) | Err(why) => {
                panic!("{why}\n--- host ---\n{}", read_captured(&mut self.log))
            }
        }
    }
}

/// The command of a probe at `binary` that runs `steps`, in their order, against `addr`.
fn probe_command(binary: &Path, addr: &str, steps: &[(&str, String)]) -> Command {
    let mut command = Command::new(binary);
    command.arg("--connect").arg(addr).env("RUST_LOG", "info");
    for (flag, value) in steps {
        command.arg(flag).arg(value);
    }
    command
}

/// The `replies=<n>` the probe printed for a given step.
///
/// PANICS rather than defaulting when the line is absent: a missing step line
/// means the script did not run that step, and reading that as `0` would turn
/// "the probe never asked" into "the host denied" — the same verdict from the
/// opposite cause, which is the failure mode this whole file is about.
fn step_reply_count(captured: &str, step: usize) -> usize {
    let needle = format!("STEP {step} GET ");
    let line = captured
        .lines()
        .rfind(|l| l.contains(&needle) && l.contains("FINAL replies="))
        .unwrap_or_else(|| {
            panic!("the probe logged no FINAL for step {step}\n--- probe ---\n{captured}")
        });
    line.rsplit_once("replies=")
        .map(|(_, n)| n.trim())
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or_else(|| panic!("unparseable reply count in {line:?}"))
}
