// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! wz <-> zenohd user-password authentication: a wz client on the cooperative engine authenticates
//! to a stock zenohd whose transport requires the method, over a real TCP link. The wire of the
//! method (the InitSyn's offer, the InitAck's nonce, the OpenSyn's user and HMAC-SHA3-256 over that
//! nonce, the OpenAck's answer) is verified by the canonical implementation, which owes wz nothing.
//!
//! zenohd is started with `transport/auth/usrpwd/dictionary_file`, which makes the method
//! mandatory on its acceptor: a client that presents no user is refused at establishment. The wz
//! client states its user and password with the keys upstream's client reads
//! (`transport/auth/usrpwd/user`, `transport/auth/usrpwd/password`).
//!
//! Two legs:
//!   1. [`wz_authenticates_to_usrpwd_zenohd_with_correct_credentials`]: wz with the matching user
//!      and password opens its session (the HMAC over zenohd's nonce verified on the router).
//!   2. [`wz_rejected_by_usrpwd_zenohd_with_wrong_credentials`]: on the same router, warmed by a
//!      correct open (the positive control), a wrong password does not open, and zenohd says why.
//!      Its acceptor logs the method's refusal at debug
//!      (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @
//!      `bail!("{S} Invalid password.");`, logged by the accept step,
//!      `io/zenoh-transport/src/unicast/establishment/accept.rs` @ `tracing::debug!("{}", e);`),
//!      which the control did not make it log: a refusal that happened before the method ran
//!      (a dial that failed, a handshake zenohd read as malformed) says something else.
//!
//! `#[ignore]` (binary-dep e2e): needs `target/zenohd/zenohd` (set `WZ_ZENOHD_BIN` or run
//! `scripts/build-zenohd.sh`). Run via Layer Z / `--ignored`. The correct open retries zenohd's
//! cold-start window, and the reject leg asserts only after the control proved the router warm.

use std::fs::File;
use std::io::Write;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use tempfile::NamedTempFile;

use wz_integration_tests::common::{
    read_captured, wait_for_tcp_accept_alive, zenohd_binary, ChildGuard, PortReservation,
    ZENOHD_TCP_ACCEPT_BUDGET,
};
use zenoh::{Config, Session, Wait};

const USER: &str = "testuser";
const PASSWORD: &str = "testpass";

/// What zenohd's acceptor logs when the method refuses an OpenSyn whose HMAC is not the user's.
const INVALID_PASSWORD: &str = "Invalid password";

/// A zenohd whose transport requires user-password authentication, its dictionary holding
/// `USER:PASSWORD`, listening on `port`, and the file its output goes to: its transport logs at
/// debug, which is where its acceptor says why it refused a link. Returns once the listener
/// accepts. The dictionary is kept alive with it: dropping it deletes the file zenohd reads.
fn spawn_usrpwd_zenohd(port: u16) -> (ChildGuard, NamedTempFile, File) {
    let mut dict = NamedTempFile::new().expect("usrpwd credentials dictionary tempfile");
    // One `user:password` (plaintext) per line.
    writeln!(dict, "{USER}:{PASSWORD}").expect("write usrpwd dictionary entry");
    dict.flush().expect("flush usrpwd dictionary");
    let capture = tempfile::tempfile().expect("tempfile for zenohd's output");
    let log = capture.try_clone().expect("dup the capture handle");

    let mut command = Command::new(zenohd_binary());
    command
        .arg("-l")
        .arg(format!("tcp/127.0.0.1:{port}"))
        .arg("--no-multicast-scouting")
        .arg("--rest-http-port")
        .arg("none")
        // The `--cfg KEY:VALUE` VALUE is JSON5, so the path is a quoted string.
        .arg("--cfg")
        .arg(format!(
            "transport/auth/usrpwd/dictionary_file:\"{}\"",
            dict.path().display()
        ))
        .env("RUST_LOG", "zenoh_transport=debug")
        .stdout(Stdio::from(capture.try_clone().expect("dup stdout")))
        .stderr(Stdio::from(capture));
    let mut guard = ChildGuard::wrap(
        "zenohd (usrpwd auth)",
        command.spawn().expect("spawn zenohd with usrpwd auth"),
    );
    if let Err(e) = wait_for_tcp_accept_alive(guard.child_mut(), port, ZENOHD_TCP_ACCEPT_BUDGET) {
        panic!("zenohd (usrpwd): {e}");
    }
    (guard, dict, log)
}

/// A wz client on the cooperative engine that dials zenohd on `port` presenting `user` and
/// `password`: the open's answer, which is an error when no link was established.
fn open_with_creds(port: u16, user: &str, password: &str) -> zenoh::Result<Session> {
    let config = format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ auth: {{ usrpwd: {{ user: "{user}", password: "{password}" }} }} }} }}"#
    );
    zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads")).wait()
}

/// Open with the correct credentials, retrying through zenohd's cold-start window: its listener
/// accepts before its handshake is ready. Panics if no open succeeds.
fn authenticate_until_ready(port: u16) -> Session {
    const ATTEMPTS: usize = 20;
    for attempt in 1..=ATTEMPTS {
        match open_with_creds(port, USER, PASSWORD) {
            Ok(session) => return session,
            Err(_) if attempt < ATTEMPTS => sleep(Duration::from_millis(100)),
            Err(e) => {
                panic!("wz never authenticated to the usrpwd zenohd with correct credentials: {e}")
            }
        }
    }
    unreachable!("the loop returns or panics")
}

// wz-proves: access-extauth-usrpwd wz->zenohd
// wz-proves: session-extauth wz->zenohd
// wz-proves: session-extauth zenohd->wz
// wz-proves: session-unicast-open wz->zenohd
// wz-proves: codec-init-body wz->zenohd
// wz-proves: codec-init-body zenohd->wz
// wz-proves: codec-open-body wz->zenohd
// wz-proves: codec-open-body zenohd->wz
// wz-proves: transport-link-tcp wz->zenohd
#[test]
#[ignore = "binary-dep e2e (zenohd router); set WZ_ZENOHD_BIN, run via Layer Z / --ignored"]
fn wz_authenticates_to_usrpwd_zenohd_with_correct_credentials() {
    let port_res = PortReservation::pick();
    let port = port_res.port();
    let (_zenohd, _dict, mut log) = spawn_usrpwd_zenohd(port);
    drop(port_res);

    // An open against a router on which the method is mandatory is wz's method verified there.
    let session = authenticate_until_ready(port);
    let said = read_captured(&mut log);
    assert!(
        !said.contains(INVALID_PASSWORD),
        "zenohd refused a password of the correct open\n--- zenohd ---\n{said}"
    );
    session.close().wait().expect("the client closes");
}

// wz-proves: access-extauth-usrpwd wz->zenohd
// wz-proves: session-extauth wz->zenohd
// wz-proves: session-extauth zenohd->wz
// wz-proves: session-unicast-open wz->zenohd
#[test]
#[ignore = "binary-dep e2e (zenohd router); set WZ_ZENOHD_BIN, run via Layer Z / --ignored"]
fn wz_rejected_by_usrpwd_zenohd_with_wrong_credentials() {
    let port_res = PortReservation::pick();
    let port = port_res.port();
    let (_zenohd, _dict, mut log) = spawn_usrpwd_zenohd(port);
    drop(port_res);

    // The positive control: the correct credentials open, which also proves the router warm, so
    // the refusal below is not a cold start.
    let control = authenticate_until_ready(port);
    control.close().wait().expect("the control closes");
    let before = read_captured(&mut log);
    assert!(
        !before.contains(INVALID_PASSWORD),
        "zenohd refused a password before the wrong one was sent\n--- zenohd ---\n{before}"
    );

    // The same router, the password the only difference from the control.
    let wrong = open_with_creds(port, USER, "definitely-the-wrong-password");
    assert!(
        wrong.is_err(),
        "a usrpwd zenohd must refuse a wrong password, but the wz client opened"
    );
    // zenohd's own reason, which only the method's check of the HMAC gives: a dial that never
    // reached it would be refused too, and would not say this.
    let said = read_captured(&mut log);
    assert!(
        said.contains(INVALID_PASSWORD),
        "the wrong password was refused, but zenohd did not say the password was invalid: the \
         refusal came before its method checked wz's HMAC\n--- zenohd ---\n{said}"
    );
}
