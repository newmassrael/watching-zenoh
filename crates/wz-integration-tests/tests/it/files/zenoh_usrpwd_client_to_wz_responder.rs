// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2631 — a STOCK zenoh usrpwd initiator authenticates to a wz RESPONDER, and
//! the name it authenticated as is the one wz's session holds.
//!
//! ## The direction nothing had run
//!
//! `usrpwd_zenohd_interop.rs` runs a real zenohd through this exchange, but in
//! both of its legs **wz dials**. That proves wz ENCODES an offer and an
//! `{user, hmac}` a canonical responder accepts. It says nothing about wz
//! DECODING them, and the two are not the same claim: a lenient decoder accepts
//! more than it would ever emit, so "zenohd accepts wz's bytes" and "wz accepts
//! zenoh's bytes" can each hold while the other fails.
//! `zenoh_auth_body_foreign_witness.rs` does read bytes a stock usrpwd client
//! wrote — but through the analyzer's DISSECTOR walkers, not the session kernel
//! that verifies the HMAC and records who connected.
//!
//! And the responder is where this atom's identity clause lives. Upstream
//! records the peer's username only on the ACCEPTING side
//! (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `auth_id: osyn_out.other_auth_id,`);
//! a dialer keeps `UsrPwdId(None)`. So "the authenticated identity leaves the
//! handshake" has a cross-implementation meaning only in this direction: a peer
//! wz did not write names itself, and wz's session ends up holding that name.
//!
//! ```text
//!   zenoh_z_get --cfg transport/auth/usrpwd/{user,password}  ──►  wz accept seam
//!       (stock zenoh client, INITIATOR)                    (UsrPwdMethod responder)
//! ```
//!
//! ## How wz's session is made to say the name
//!
//! wz is a peer on the cooperative engine (`zenoh::open`), listening, whose
//! `transport/auth/usrpwd/dictionary_file` holds the one user, and whose
//! `access_control` denies everything but the query, the reply and the
//! queryable declaration under `demo/usrpwd-responder/**` of a peer that
//! authenticated as ONE named user. The name the session holds for a link is
//! what that rule's `usernames` subject is matched against, so the query
//! reaching wz's queryable is the session saying which name it holds.
//!
//! ## Two legs, one difference each
//!
//! 1. The matching password reaches Established and the query of the stock
//!    client reaches wz's queryable under a rule naming the configured user;
//!    under the same rule naming ANOTHER user, the same client opens (it says it
//!    is sending its query, which it does only once its handshake completed) and
//!    wz's queryable hears nothing. The name, and nothing else, decides it.
//! 2. On the same responder configuration, a correct client is admitted first
//!    (the positive control, which also proves the client reaches wz at all), and
//!    then a client whose ONLY difference is the password fails its own open and
//!    asks wz nothing. Without the control, a refusal could be a client that never
//!    finished its InitSyn for an unrelated reason.
//!
//! `#[ignore]` binary-dep e2e: needs the core zenoh `z_get` example beside
//! zenohd (`scripts/build-zenohd.sh`, or `WZ_ZENOH_CORE_EXAMPLES_DIR`).
//!
//! ⚠ Both function names carry `zenoh_zget`, and that is load-bearing, not
//! style: Layer E's `--ignored` sweep builds only the pico CLI and wz-ap-demo, so
//! a `z_get` leg it selected would die on the helper's missing-oracle assert.
//! The token skips them out of E, and Layer Z — the lane `build-zenohd.sh`
//! provisions — runs this file under a count guard (R2358's arrangement for the
//! storage-history legs). This file was first committed saying "Layer E runs via
//! --ignored"; `layer_e_oracle_scope_gate.py` refused that before any push.

use std::io::Write;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tempfile::NamedTempFile;

use wz_integration_tests::common::{
    read_captured, zenoh_core_example_binary, ChildGuard, PortReservation,
};
use zenoh::{Config, Session, Wait};

const USER: &str = "alice";
const PASSWORD: &str = "alice-secret";
const SELECTOR: &str = "demo/usrpwd-responder/**";
const ANSWER_KEY: &str = "demo/usrpwd-responder/answer";
const ANSWER: &str = "answered-for-the-named-user";
/// `z_get -o`: long enough that the client is still alive while wz reads the
/// query.
const GET_TIMEOUT_MS: &str = "4000";
/// How long a client is given to open, ask and hear, or to fail its open.
const BUDGET: Duration = Duration::from_secs(15);
/// What the stock client prints once its open completed, before it asks.
const SENDING: &str = "Sending Query";

/// The credentials dictionary wz reads: `USER:PASSWORD`, one per line.
fn dictionary() -> NamedTempFile {
    let mut dict = NamedTempFile::new().expect("usrpwd credentials dictionary tempfile");
    writeln!(dict, "{USER}:{PASSWORD}").expect("write usrpwd dictionary entry");
    dict.flush().expect("flush usrpwd dictionary");
    dict
}

/// A wz peer on the cooperative engine listening on `port`, asking each link for a user of
/// `dictionary`, and serving the query of a peer only when it authenticated as `subject`:
/// everything else is denied.
fn responder(port: u16, dictionary: &NamedTempFile, subject: &str) -> Session {
    let config = format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ auth: {{ usrpwd: {{ dictionary_file: {:?} }} }} }},
              access_control: {{
                enabled: true,
                default_permission: "deny",
                rules: [ {{ id: "named", key_exprs: [{SELECTOR:?}],
                            messages: ["query", "reply", "declare_queryable"],
                            flows: ["ingress", "egress"], permission: "allow" }} ],
                subjects: [ {{ id: "user", usernames: [{subject:?}] }} ],
                policies: [ {{ rules: ["named"], subjects: ["user"] }} ] }} }}"#,
        dictionary.path().to_str().expect("a temp path in UTF-8"),
    );
    zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
        .wait()
        .expect("the wz responder opens")
}

/// Each query `session` answers, by its selector, once it is asked: a queryable on
/// [`SELECTOR`] that answers [`ANSWER`].
fn serve(session: &Session) -> (zenoh::query::Queryable<()>, Arc<Mutex<Vec<String>>>) {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let into = asked.clone();
    let queryable = session
        .declare_queryable(SELECTOR)
        .callback(move |query| {
            into.lock()
                .expect("the asked list")
                .push(query.selector().to_string());
            query
                .reply(ANSWER_KEY, ANSWER)
                .wait()
                .expect("the answer is sent");
        })
        .wait()
        .expect("the wz responder declares its queryable");
    (queryable, asked)
}

/// A stock `z_get` configured as a usrpwd initiator with `password`, dialling `port`, and the
/// file its output goes to.
fn spawn_usrpwd_zget(port: u16, password: &str) -> (ChildGuard, std::fs::File) {
    let capture = tempfile::tempfile().expect("tempfile for z_get's output");
    let mut cmd = Command::new(zenoh_core_example_binary("z_get"));
    cmd.args([
        "-s",
        SELECTOR,
        "-o",
        GET_TIMEOUT_MS,
        "-m",
        "client",
        "-e",
        &format!("tcp/127.0.0.1:{port}"),
        "--no-multicast-scouting",
        "--cfg",
    ]);
    cmd.arg(format!("transport/auth/usrpwd/user:\"{USER}\""));
    cmd.arg("--cfg");
    cmd.arg(format!("transport/auth/usrpwd/password:\"{password}\""));
    let guard = ChildGuard::wrap(
        "z_get (stock zenoh, usrpwd initiator)",
        cmd.stdout(Stdio::from(capture.try_clone().expect("dup stdout")))
            .stderr(Stdio::from(capture.try_clone().expect("dup stderr")))
            .spawn()
            .expect("spawn z_get"),
    );
    (guard, capture)
}

/// A port no other process holds, released for the responder to bind.
fn free_port() -> u16 {
    let reservation = PortReservation::pick();
    let port = reservation.port();
    drop(reservation);
    port
}

/// What a client run against a responder showed: what wz's queryable was asked, what the client
/// printed, and how it exited (`None` when it outlived the budget).
struct Run {
    asked: Vec<String>,
    printed: String,
    exit: Option<ExitStatus>,
}

/// Run one stock client presenting `password` against a responder naming `subject` in its rule,
/// until it exits or the budget runs out.
fn run_client(dictionary: &NamedTempFile, subject: &str, password: &str) -> Run {
    let port = free_port();
    let wz = responder(port, dictionary, subject);
    let (queryable, asked) = serve(&wz);
    let (mut client, mut capture) = spawn_usrpwd_zget(port, password);
    let deadline = Instant::now() + BUDGET;
    let exit = loop {
        if let Some(status) = client.child_mut().try_wait().expect("poll z_get") {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = client.child_mut().kill();
            let _ = client.child_mut().wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let printed = read_captured(&mut capture);
    drop(queryable);
    let _ = wz.close().wait();
    let asked = asked.lock().expect("the asked list").clone();
    Run {
        asked,
        printed,
        exit,
    }
}

// wz-proves: session-extauth zenoh->wz
// wz-proves: session-extauth wz->zenoh
// wz-proves: access-extauth-usrpwd zenoh->wz
#[test]
#[ignore = "binary-dep e2e (zenoh core example z_get, usrpwd); Layer Z runs via --ignored"]
fn a_stock_zenoh_zget_usrpwd_client_authenticates_to_wz_and_wz_holds_its_name() {
    let dict = dictionary();

    // The claim is about WHO, not only that a session opened: the rule naming the
    // configured user serves the query, so the name wz holds is that one.
    let named = run_client(&dict, USER, PASSWORD);
    assert!(
        named.exit.is_some_and(|status| status.success()),
        "the stock client did not complete its query against the wz responder ({:?}).\n\
         --- z_get ---\n{}",
        named.exit,
        named.printed
    );
    assert_eq!(
        named.asked.len(),
        1,
        "wz's session must serve the query of the peer that authenticated as '{USER}' under \
         a rule naming '{USER}'.\n--- z_get ---\n{}",
        named.printed
    );
    assert!(
        named.printed.contains(ANSWER),
        "the stock client must hear the answer wz sent it.\n--- z_get ---\n{}",
        named.printed
    );

    // The same client and dictionary; only the name the rule holds differs. The
    // client still opens -- the handshake is the dictionary's -- and wz's session
    // must serve it nothing, so the name it holds is not any name.
    let other = run_client(&dict, "bob", PASSWORD);
    assert!(
        other.printed.contains(SENDING),
        "the client must open against the responder whose rule names another user: the \
         handshake does not read the rule.\n--- z_get ---\n{}",
        other.printed
    );
    assert!(
        other.asked.is_empty(),
        "wz's session served a query under a rule naming 'bob' to a peer that \
         authenticated as '{USER}': {:?}",
        other.asked
    );
    assert!(
        !other.printed.contains(ANSWER),
        "the client heard an answer under a rule naming another user.\n--- z_get ---\n{}",
        other.printed
    );
}

// wz-proves: session-extauth zenoh->wz
// wz-proves: access-extauth-usrpwd zenoh->wz
#[test]
#[ignore = "binary-dep e2e (zenoh core example z_get, usrpwd); Layer Z runs via --ignored"]
fn a_stock_zenoh_zget_usrpwd_client_with_the_wrong_password_is_refused_by_wz() {
    let dict = dictionary();

    // Positive control, on the same responder configuration.
    let control = run_client(&dict, USER, PASSWORD);
    assert_eq!(
        control.asked.len(),
        1,
        "positive control: the right password is admitted and asks.\n--- z_get ---\n{}",
        control.printed
    );

    // The ONLY difference is the password. The stock client's own open must fail
    // -- it unwraps it -- and wz must have been asked nothing.
    let refused = run_client(&dict, USER, "definitely-the-wrong-password");
    assert!(
        refused.exit.is_some_and(|status| !status.success()),
        "the stock client presenting the wrong password did not fail its open within \
         {BUDGET:?} ({:?}).\n--- z_get ---\n{}",
        refused.exit,
        refused.printed
    );
    assert!(
        !refused.printed.contains(SENDING),
        "the client presenting the wrong password got past its open.\n--- z_get ---\n{}",
        refused.printed
    );
    assert!(
        refused.asked.is_empty(),
        "wz admitted a stock client presenting the wrong password: {:?}",
        refused.asked
    );
}
