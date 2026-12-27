// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The lease of a link -- how long it is held once its peer has gone quiet, when the two ends
//! advertised different leases, read off each original and off wz in that original's place. A
//! relay between the two ends stops carrying one side's bytes and times when the other side lets
//! the link go, which it does by closing its end. wz holds the link for the lease its peer said
//! under either interface, as zenoh does, and what zenoh-pico does there is judged a defect (the
//! cell `z_open 0 scene-dialled-lease` and the cell `z_open 0 scene-accepted-lease` of
//! `deploy/capi-pico-differential/cells.toml`). No lease is written here as the expected value:
//! zenoh-c's run is.
//!
//! Two scenes ask whose lease governs, one for each side of the handshake:
//!
//! - the dialler's side: a client dials a stock zenohd that advertises a lease longer than the
//!   client's own, and the relay stops carrying the router's bytes. zenoh holds the link for the
//!   router's lease (`io/zenoh-transport/src/unicast/establishment/open.rs` @
//!   `other_lease: open_ack.lease,`), zenoh-pico for the smaller of the two
//!   (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
//!   `param->_lease = (oam._body._open._lease < Z_TRANSPORT_LEASE) ? oam._body._open._lease : Z_TRANSPORT_LEASE;`);
//! - the acceptor's side: a peer listens and a real zenoh-c peer advertising a lease shorter than
//!   the listener's own dials it, and the relay stops carrying the dialler's bytes. zenoh holds the
//!   link for the dialler's lease (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
//!   `other_lease: open_syn.lease,`), zenoh-pico for its own.
//!
//! A third asks when the lease that governs a link has run out, both ends' being one: the dialler's
//! side again, the router's lease the smaller of the two, its bytes stopped a little past a whole
//! lease from the open. zenoh lets go a lease after the last bytes it read
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @ `lease_tracker.reset();`), zenoh-pico at
//! the second turn of its lease task past them (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
//! `return !peer->common._received;`), as the cell `z_open 0 scene-dead-peer` judges.
//!
//! ## The oracles are build products
//!
//! `libzenohpico.so` and the zenoh-c library are the `zenoh-pico` and `zenoh-c` test fixtures,
//! the router is the pinned zenohd and the dialler of the second scene a real zenoh-c peer, so the
//! row belongs to Layer C1cc.

use std::fs::File;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_host_test_support::RefusingPort;
use wz_integration_tests::bounded::{accept_before, BoundedOutput as _, CHILD_RUN_BOUND};
use wz_integration_tests::common::{
    baked_library_dir, compile_zenoh_c_example, read_captured, wz_capi_c_cdylib,
    wz_capi_pico_cdylib, zenoh_c_oracle, zenoh_c_shared_library, zenoh_pico_include_dirs,
    zenoh_pico_library_dir, zenohd_binary, ChildGuard,
};
use wz_integration_tests::two_libraries::{each_its_own, Answer, JudgedCell};

/// What the router of a dialler's scene advertises, how long the link speaks before its bytes stop,
/// and how long the scene then waits for the client to let go.
struct Quiet {
    router_lease_ms: u64,
    after: Duration,
    budget: Duration,
}

/// The first scene's: the router's lease is past the budget, so a client that holds the link for it
/// is still holding it when the budget ends. zenoh-pico judges its lease once a lease, so it lets go
/// within two of its own; the budget is past that.
const LONG_LEASE: Quiet = Quiet {
    router_lease_ms: 60_000,
    after: SETTLE,
    budget: Duration::from_secs(25),
};

/// The third scene's: the router's lease is short of either client's own, and it speaks four times
/// in each. The bytes stop past the first whole lease by more than the time between two of its
/// words, so zenoh-pico's turns at the second lease find it heard and those at the third let it go,
/// ten seconds after they stopped, where a client that counts from the last word lets go within six.
const SHORTER_LEASE: Quiet = Quiet {
    router_lease_ms: 6_000,
    after: Duration::from_millis(7_700),
    budget: Duration::from_secs(8),
};

/// How long the handshake's keepalives settle before a link's bytes stop.
const SETTLE: Duration = Duration::from_millis(500);

/// The lease the zenoh-c programs of both scenes state for themselves: shorter than zenoh-pico's
/// built-in one and than the router's.
const SHORT_LEASE_MS: u64 = 2_000;

/// How long the second scene waits for the listener to let go: past twice the dialler's lease and
/// short of zenoh-pico's own.
const ACCEPTOR_BUDGET: Duration = Duration::from_secs(6);

/// The pico program: `argv[1]` is `client` or `peer`, `argv[2]` `connect` or `listen`,
/// `argv[3]` the endpoint. It holds the session until it is killed.
const PICO_SRC: &str = r#"
#include <stdio.h>
#include <string.h>
#include <zenoh-pico.h>

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 4) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    zp_config_insert(z_loan_mut(config), Z_CONFIG_MODE_KEY, argv[1]);
    zp_config_insert(z_loan_mut(config),
                     strcmp(argv[2], "listen") == 0 ? Z_CONFIG_LISTEN_KEY : Z_CONFIG_CONNECT_KEY, argv[3]);
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("open failed\n");
        return 0;
    }
    printf("open\n");
    z_sleep_ms(60000);
    z_drop(z_move(s));
    return 0;
}
"#;

/// The zenoh-c program: the pico one's twin, with `argv[4]` the lease it states in milliseconds,
/// or `-` for its default.
const ZENOH_C_SRC: &str = r#"
#define _GNU_SOURCE
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include "zenoh.h"

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc < 5) {
        return 2;
    }
    z_owned_config_t config;
    z_config_default(&config);
    char buf[160];
    snprintf(buf, sizeof buf, "\"%s\"", argv[1]);
    zc_config_insert_json5(z_loan_mut(config), "mode", buf);
    zc_config_insert_json5(z_loan_mut(config), "scouting/multicast/enabled", "false");
    snprintf(buf, sizeof buf, "[\"%s\"]", argv[3]);
    if (strcmp(argv[2], "listen") == 0) {
        zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", buf);
    } else {
        zc_config_insert_json5(z_loan_mut(config), "listen/endpoints", "[]");
        zc_config_insert_json5(z_loan_mut(config), "connect/endpoints", buf);
    }
    if (strcmp(argv[4], "-") != 0) {
        zc_config_insert_json5(z_loan_mut(config), "transport/link/tx/lease", argv[4]);
    }
    z_owned_session_t s;
    if (z_open(&s, z_move(config), NULL) < 0) {
        printf("open failed\n");
        return 0;
    }
    printf("open\n");
    sleep(60);
    z_drop(z_move(s));
    return 0;
}
"#;

/// Compile the pico program against upstream's headers, linked to `libname` in `libdir`.
fn compile_pico(out_dir: &Path, libdir: &Path, libname: &str, arm: &str) -> PathBuf {
    let src = out_dir.join(format!("pico_lease_{arm}.c"));
    std::fs::write(&src, PICO_SRC).expect("write the pico source");
    let exe = out_dir.join(format!("pico_lease_{arm}"));
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let mut cmd = Command::new(&cc);
    cmd.arg(&src).arg("-DZENOH_LINUX");
    for inc in zenoh_pico_include_dirs() {
        cmd.arg(format!("-I{}", inc.display()));
    }
    cmd.arg("-o")
        .arg(&exe)
        .arg(format!("-L{}", libdir.display()))
        .arg(format!("-l{libname}"))
        .arg(baked_library_dir(libdir));
    let out = cmd.output_bounded().expect("spawn C compiler");
    assert!(
        out.status.success(),
        "{arm}: the pico program failed to build against {libname}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

/// Compile the zenoh-c program as `name` into `out_dir`, linked to `link` in `libdir`.
fn compile_zenoh_c(
    name: &str,
    out_dir: &Path,
    include: &Path,
    libdir: &Path,
    link: &str,
) -> PathBuf {
    let src = out_dir.join(format!("src_{name}"));
    std::fs::create_dir_all(&src).expect("source dir");
    std::fs::write(src.join(format!("{name}.c")), ZENOH_C_SRC).expect("write the zenoh-c source");
    let build = out_dir.join(format!("build_{name}"));
    std::fs::create_dir_all(&build).expect("build dir");
    compile_zenoh_c_example(name, &build, include, &src, libdir, link)
        .unwrap_or_else(|d| panic!("{name} does not link against {link}\n{d}"))
}

/// Wait until `capture` carries `needle`.
fn wait_for_line(capture: &mut File, needle: &str, budget: Duration, what: &str) {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if read_captured(capture).contains(needle) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!(
        "{what}: never printed {needle:?}:\n{}",
        read_captured(capture)
    );
}

/// A running program whose output is captured.
fn spawn(program: &Path, args: &[String], what: &str) -> (ChildGuard, File) {
    let capture = tempfile::tempfile().expect("a capture");
    let child = Command::new(program)
        .args(args)
        .stdout(capture.try_clone().expect("dup stdout handle"))
        .stderr(capture.try_clone().expect("dup stderr handle"))
        .spawn()
        .unwrap_or_else(|e| panic!("{what}: failed to run: {e}"));
    (ChildGuard::wrap(what.to_string(), child), capture)
}

/// Which end of the relayed link is timed: the other one is the end whose bytes stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Timed {
    Dialler,
    Listener,
}

/// A relay of one connection to `upstream` that drops the bytes of the end `timed` is not once
/// it is silenced, and stamps when the end `timed` closed its side.
struct SilencingRelay {
    port: u16,
    /// The relay's number, held for as long as the relay is: a redial past its one connection is
    /// refused, not answered by whatever took a number let go.
    _held: RefusingPort,
    silenced: Arc<AtomicBool>,
    closed_at: Arc<Mutex<Option<Instant>>>,
}

fn silencing_relay(upstream: u16, timed: Timed) -> SilencingRelay {
    let held = wz_host_test_support::refusing_port();
    let port = held.addr().port();
    let listener = held.listen();
    let silenced = Arc::new(AtomicBool::new(false));
    let closed_at = Arc::new(Mutex::new(None));
    let (silence, closed) = (Arc::clone(&silenced), Arc::clone(&closed_at));
    std::thread::spawn(move || {
        // The dialler is a program the test started, which can die before it dials.
        let Some(dialler) = accept_before(&listener, Instant::now() + CHILD_RUN_BOUND) else {
            return;
        };
        // One connection: a dialler that redials after letting go is refused.
        drop(listener);
        let Ok(router) = TcpStream::connect(("127.0.0.1", upstream)) else {
            return;
        };
        let (from_dialler, to_router) = (
            dialler.try_clone().expect("clone"),
            router.try_clone().expect("clone"),
        );
        let (dialler_quiets, listener_quiets) = match timed {
            Timed::Dialler => (None, Some(Arc::clone(&silence))),
            Timed::Listener => (Some(Arc::clone(&silence)), None),
        };
        let (dialler_closed, listener_closed) = match timed {
            Timed::Dialler => (Some(Arc::clone(&closed)), None),
            Timed::Listener => (None, Some(Arc::clone(&closed))),
        };
        let up = std::thread::spawn(move || {
            pump(from_dialler, to_router, dialler_quiets, dialler_closed)
        });
        pump(router, dialler, listener_quiets, listener_closed);
        let _ = up.join();
    });
    SilencingRelay {
        port,
        _held: held,
        silenced,
        closed_at,
    }
}

/// Carry `from`'s bytes to `to` until `from` ends, dropping them once `quiet` is set, and stamp
/// `ended` when `from` ends.
fn pump(
    mut from: TcpStream,
    mut to: TcpStream,
    quiet: Option<Arc<AtomicBool>>,
    ended: Option<Arc<Mutex<Option<Instant>>>>,
) {
    let mut buf = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if quiet.as_ref().is_some_and(|q| q.load(Ordering::Acquire)) {
                    continue;
                }
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    if let Some(ended) = ended {
        ended
            .lock()
            .expect("the stamp's lock")
            .get_or_insert_with(Instant::now);
    }
    let _ = to.shutdown(Shutdown::Write);
}

/// Whether the timed end let the link go within the budget once its peer went quiet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    LetGoWithin,
    StillHeld,
}

/// Silence the relay `after` the session over it came up and read whether the timed end let the link
/// go within `budget`.
fn time_the_quiet(relay: &SilencingRelay, after: Duration, budget: Duration) -> Held {
    std::thread::sleep(after);
    assert!(
        relay.closed_at.lock().expect("the stamp's lock").is_none(),
        "the timed end let go before its peer went quiet"
    );
    relay.silenced.store(true, Ordering::Release);
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if relay.closed_at.lock().expect("the stamp's lock").is_some() {
            return Held::LetGoWithin;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Held::StillHeld
}

/// A dialler's scene: `client` dials a stock zenohd advertising the lease `quiet` says, whose bytes
/// stop as it says; whether the client let go within its budget.
fn dialler_scene(client: &Path, args: &[&str], quiet: &Quiet, arm: &str) -> Held {
    let router_port = wz_host_test_support::free_port();
    let mut router = Command::new(zenohd_binary());
    router
        .arg("-l")
        .arg(format!("tcp/127.0.0.1:{router_port}"))
        .arg("--rest-http-port")
        .arg("none")
        .arg("--no-multicast-scouting")
        .arg("--cfg")
        .arg(format!("transport/link/tx/lease:{}", quiet.router_lease_ms))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _router = ChildGuard::wrap(
        format!("{arm} router"),
        router.spawn().expect("spawn zenohd"),
    );
    wait_for_port(router_port, &format!("{arm} router"));
    let relay = silencing_relay(router_port, Timed::Dialler);
    let mut argv: Vec<String> = vec!["client".into(), "connect".into()];
    argv.push(format!("tcp/127.0.0.1:{}", relay.port));
    argv.extend(args.iter().map(|a| a.to_string()));
    let (_client, mut out) = spawn(client, &argv, &format!("{arm} client"));
    wait_for_line(
        &mut out,
        "open\n",
        Duration::from_secs(15),
        &format!("{arm} client"),
    );
    time_the_quiet(&relay, quiet.after, quiet.budget)
}

/// The second scene: `listener` listens and a real zenoh-c peer stating `SHORT_LEASE_MS` dials
/// it, whose bytes stop; whether the listener let go within `ACCEPTOR_BUDGET`.
fn acceptor_scene(listener: &Path, args: &[&str], dialler: &Path, arm: &str) -> Held {
    let port = wz_host_test_support::free_port();
    let mut argv: Vec<String> = vec!["peer".into(), "listen".into()];
    argv.push(format!("tcp/127.0.0.1:{port}"));
    argv.extend(args.iter().map(|a| a.to_string()));
    let (_listener, mut out) = spawn(listener, &argv, &format!("{arm} listener"));
    wait_for_line(
        &mut out,
        "open\n",
        Duration::from_secs(15),
        &format!("{arm} listener"),
    );
    let relay = silencing_relay(port, Timed::Listener);
    let dial = [
        "peer".to_string(),
        "connect".to_string(),
        format!("tcp/127.0.0.1:{}", relay.port),
        SHORT_LEASE_MS.to_string(),
    ];
    let (_dialler, mut dialled) = spawn(dialler, &dial, &format!("{arm} dialler"));
    wait_for_line(
        &mut dialled,
        "open\n",
        Duration::from_secs(15),
        &format!("{arm} dialler"),
    );
    time_the_quiet(&relay, SETTLE, ACCEPTOR_BUDGET)
}

/// Wait until something listens on `port`.
fn wait_for_port(port: u16, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{what}: nothing listens on {port}");
}

/// The two session programs, each over its original and over wz in its place.
struct Programs {
    _dir: tempfile::TempDir,
    pico_reference: PathBuf,
    pico_wz: PathBuf,
    zc_reference: PathBuf,
    zc_wz: PathBuf,
}

/// Compile [`Programs`].
fn programs() -> Programs {
    let dir = tempfile::tempdir().expect("tempdir");
    let (zc_include, _libdir, _examples) = zenoh_c_oracle();
    let zc_libdir = zenoh_c_shared_library()
        .parent()
        .expect("libzenohc.so has a parent")
        .to_path_buf();
    let pico_lib = wz_capi_pico_cdylib();
    let pico_wz_libdir = pico_lib.parent().expect("cdylib has a parent");
    let capi_c_lib = wz_capi_c_cdylib();
    let capi_c_libdir = capi_c_lib.parent().expect("cdylib has a parent");
    let pico_reference = compile_pico(
        dir.path(),
        &zenoh_pico_library_dir(),
        "zenohpico",
        "reference",
    );
    let pico_wz = compile_pico(dir.path(), pico_wz_libdir, "wz_capi_pico", "wz");
    let zc_reference = compile_zenoh_c(
        "lease_reference",
        dir.path(),
        &zc_include,
        &zc_libdir,
        "zenohc",
    );
    let zc_wz = compile_zenoh_c(
        "lease_wz",
        dir.path(),
        &zc_include,
        capi_c_libdir,
        "wz_capi_c",
    );
    Programs {
        _dir: dir,
        pico_reference,
        pico_wz,
        zc_reference,
        zc_wz,
    }
}

/// Each wz arm holds a quiet peer's link for the lease the peer said, as zenoh-c does, on the side
/// that dialled and on the side that accepted. zenoh-pico's dialler lets go by its own shorter
/// lease, as the cell `z_open 0 scene-dialled-lease` judges, and its acceptor holds on by its own
/// longer one, as the cell `z_open 0 scene-accepted-lease` does. Turned red by a session that
/// holds a peer for its own lease on either side.
// wz-proves: none -- grades how long a quiet peer is held against both originals
#[test]
#[ignore = "cc-compiles a session program against both pico and both zenoh-c libraries and \
            times a quiet peer against a stock zenohd and a real zenoh-c peer; run by run-ci \
            Layer C1cc"]
fn a_quiet_peer_is_held_by_a_lease_it_did_not_say_on_zenoh_pico_alone_on_wz_and_on_the_original() {
    let Programs {
        _dir,
        pico_reference,
        pico_wz,
        zc_reference,
        zc_wz,
    } = programs();
    let short = SHORT_LEASE_MS.to_string();

    let pico = dialler_scene(&pico_reference, &[], &LONG_LEASE, "zenoh-pico dialler");
    let zenoh_c = dialler_scene(&zc_reference, &[&short], &LONG_LEASE, "zenoh-c dialler");
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-dialled-lease")],
        Answer {
            said: pico,
            own: Held::LetGoWithin,
        },
        Answer {
            said: dialler_scene(&pico_wz, &[], &LONG_LEASE, "wz pico dialler"),
            own: zenoh_c,
        },
    );
    assert_eq!(
        dialler_scene(&zc_wz, &[&short], &LONG_LEASE, "wz zenoh-c dialler"),
        zenoh_c,
        "wz under the zenoh-c interface held a quiet router otherwise than zenoh-c"
    );

    let pico = acceptor_scene(&pico_reference, &[], &zc_reference, "zenoh-pico listener");
    let zenoh_c = acceptor_scene(&zc_reference, &["-"], &zc_reference, "zenoh-c listener");
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-accepted-lease")],
        Answer {
            said: pico,
            own: Held::StillHeld,
        },
        Answer {
            said: acceptor_scene(&pico_wz, &[], &zc_reference, "wz pico listener"),
            own: zenoh_c,
        },
    );
    assert_eq!(
        acceptor_scene(&zc_wz, &["-"], &zc_reference, "wz zenoh-c listener"),
        zenoh_c,
        "wz under the zenoh-c interface held a quiet dialler otherwise than zenoh-c"
    );
}

/// A peer that dies is let go of a lease after its last word by each wz arm, as by zenoh-c, and by
/// zenoh-pico's client later than that, at a turn of its lease task, as the cell `z_open 0
/// scene-dead-peer` judges. Turned red by a session whose lease is judged a lease apart from its
/// open.
// wz-proves: none -- grades how late a dead peer is found against both originals
#[test]
#[ignore = "cc-compiles a session program against both pico and both zenoh-c libraries and \
            times a dead peer against a stock zenohd; run by run-ci Layer C1cc"]
fn a_dead_peer_is_found_late_on_zenoh_pico_alone_on_wz_and_on_the_original() {
    let Programs {
        _dir,
        pico_reference,
        pico_wz,
        zc_reference,
        zc_wz,
    } = programs();
    let pico = dialler_scene(
        &pico_reference,
        &[],
        &SHORTER_LEASE,
        "zenoh-pico dead router",
    );
    let zenoh_c = dialler_scene(&zc_reference, &["-"], &SHORTER_LEASE, "zenoh-c dead router");
    each_its_own(
        &[JudgedCell::named("z_open 0 scene-dead-peer")],
        Answer {
            said: pico,
            own: Held::StillHeld,
        },
        Answer {
            said: dialler_scene(&pico_wz, &[], &SHORTER_LEASE, "wz pico dead router"),
            own: zenoh_c,
        },
    );
    assert_eq!(
        zenoh_c,
        Held::LetGoWithin,
        "CONTROL: zenoh-c counts from the last word"
    );
    assert_eq!(
        dialler_scene(&zc_wz, &["-"], &SHORTER_LEASE, "wz zenoh-c dead router"),
        zenoh_c,
        "wz under the zenoh-c interface held a dead router otherwise than zenoh-c"
    );
}
