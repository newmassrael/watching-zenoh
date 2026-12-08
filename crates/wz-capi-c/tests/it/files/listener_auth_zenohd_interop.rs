// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The C ABI's authentication doors judged against a REAL zenohd, which wz did not write: the
//! credential or the key comes from upstream's own initiator, or the verdict is upstream's own
//! responder's, so a defect shared by wz's two ends cannot pass.
//!
//! A C listener whose config names a usrpwd dictionary:
//!
//!   1. admits a zenohd that holds the right password: it becomes one of the listener's routers,
//!      which is also the control that this zenohd reaches this listener at all;
//!   2. refuses a zenohd whose ONLY difference is the password, after the right one was admitted,
//!      over a window several times what the control needed;
//!   3. answers as a zenohd listener given the SAME dictionary file answers, for the right
//!      password, the wrong one and none at all; the zenohd listener goes first and is the
//!      positive control that the dictionary has an effect.
//!
//! A C client whose config states a credential presents it to a zenohd listener holding the
//! dictionary: the right one opens and zenohd logs the session, a wrong one or none does not.
//!
//! With `auth_pubkey`, a node that states an RSA identity uses it on both sides, as upstream's
//! does. A C listener admits no zenohd, presenting a key or none, which is what a zenohd listener
//! with an identity answers too: the set of peer keys a node builds from its config is empty
//! upstream (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs`
//! @ `fn from_config`, which reads no file of known keys). A C client presents its key to a
//! zenohd listener: zenohd decodes it and refuses it at that empty set, where a client stating no
//! identity is refused for presenting none, each read off the line zenohd logs.
//!
//! `#[ignore]` (binary-dep e2e): needs `target/zenohd/zenohd` (set `WZ_ZENOHD_BIN` or run
//! `scripts/build-zenohd.sh`). Run via Layer Z / `--ignored`, on each engine. This file is in
//! wz-capi-c for the reason `redial_zenohd_interop` is: wz-capi-c is not a dependency of
//! `wz-integration-tests`.

#![cfg(feature = "peer")]

use crate::opened::Opened;
use std::ffi::{c_void, CString};
use std::io::Write as _;
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use wz_capi_c::abi::{z_moved_config_t, z_owned_config_t, z_owned_session_t};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::{z_close, z_open, z_session_loan, z_session_loan_mut};
use wz_capi_c::zid::{
    z_closure_zid, z_id_t, z_info_routers_zid, z_moved_closure_zid_t, z_owned_closure_zid_t,
};
use wz_host_test_support::free_port;

// The reference router, held to the pinned version (open-debt item 635).
use wz_codegen_build::zenohd_binary;

const USER: &str = "alice";
const PASSWORD: &str = "interop-secret";
/// A password the dictionary does not hold for `USER`.
const WRONG_PASSWORD: &str = "definitely-the-wrong-password";

/// What a zenohd logs, at debug, for every session it opens
/// (`io/zenoh-transport/src/unicast/manager.rs` @ `"New transport opened between {} and {}`).
const ZENOHD_SESSION_OPENED: &str = "New transport opened between";

/// What a zenohd with an RSA identity logs, at error, for a peer whose key it decoded and does not
/// hold (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs`
/// @ `bail!("{S} Unauthorized PubKey.");`).
#[cfg(feature = "auth_pubkey")]
const ZENOHD_KEY_REFUSED: &str = "Unauthorized PubKey";

/// What the same zenohd logs for a peer that presented no key
/// (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs`
/// @ `.ok_or_else(|| zerror!("{S} Missing PubKey extension."))?;`).
#[cfg(feature = "auth_pubkey")]
const ZENOHD_KEY_MISSING: &str = "Missing PubKey extension";

/// How long the control gets to become one of the listener's routers.
const ADMIT_BUDGET: Duration = Duration::from_secs(30);

/// How long a refused zenohd is watched: several times what the control has measured to need on
/// this machine, so a refusal is not a peer that was merely slow.
const REFUSE_WINDOW: Duration = Duration::from_secs(8);

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The `--cfg` entries of a usrpwd initiator that authenticates as `USER` with `password`.
fn usrpwd(password: &str) -> Vec<String> {
    vec![
        format!("transport/auth/usrpwd/user:\"{USER}\""),
        format!("transport/auth/usrpwd/password:\"{password}\""),
    ]
}

/// A zenohd that dials `target` with the `--cfg` entries `auth` (none: no authentication).
fn spawn_zenohd_dialling(target: u16, auth: &[String]) -> ChildGuard {
    let own = free_port();
    let mut command = Command::new(zenohd_binary());
    command
        .arg("-l")
        .arg(format!("tcp/127.0.0.1:{own}"))
        .arg("-e")
        .arg(format!("tcp/127.0.0.1:{target}"))
        .arg("--no-multicast-scouting")
        .arg("--rest-http-port")
        .arg("none");
    for entry in auth {
        command.arg("--cfg").arg(entry);
    }
    let child = command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("zenohd spawns");
    let mut guard = ChildGuard(child);
    let deadline = Instant::now() + ADMIT_BUDGET;
    // Its own listener accepting means the process is up and has read its config.
    loop {
        if TcpStream::connect(("127.0.0.1", own)).is_ok() {
            return guard;
        }
        if let Ok(Some(status)) = guard.0.try_wait() {
            panic!("zenohd exited before it was up: {status}");
        }
        assert!(
            Instant::now() < deadline,
            "zenohd was not up in {ADMIT_BUDGET:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A zenohd that listens on `port` with the `--cfg` entries `auth`, with its log captured so
/// the sessions it opens and the peers it refuses can be counted.
struct ZenohdListener {
    _guard: ChildGuard,
    log: tempfile::NamedTempFile,
}

impl ZenohdListener {
    fn spawn(port: u16, auth: &[String]) -> Self {
        let log = tempfile::NamedTempFile::new().expect("a capture file");
        // One open file description for both streams, so the two do not overwrite each other.
        let out = log.reopen().expect("open the capture for writing");
        let err = out.try_clone().expect("dup the capture");
        let mut command = Command::new(zenohd_binary());
        command
            .arg("-l")
            .arg(format!("tcp/127.0.0.1:{port}"))
            .arg("--no-multicast-scouting")
            .arg("--rest-http-port")
            .arg("none");
        for entry in auth {
            command.arg("--cfg").arg(entry);
        }
        let child = command
            .env("RUST_LOG", "z=debug")
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .spawn()
            .expect("zenohd spawns");
        let mut guard = ChildGuard(child);
        let deadline = Instant::now() + ADMIT_BUDGET;
        // Its listener accepting means the process is up and has read its config.
        loop {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Self { _guard: guard, log };
            }
            if let Ok(Some(status)) = guard.0.try_wait() {
                panic!("the zenohd listener exited before it was up: {status}");
            }
            assert!(
                Instant::now() < deadline,
                "the zenohd listener was not up in {ADMIT_BUDGET:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// How many lines this zenohd has logged that hold `needle`.
    fn logged(&self, needle: &str) -> usize {
        std::fs::read_to_string(self.log.path())
            .unwrap_or_default()
            .matches(needle)
            .count()
    }

    /// How many sessions this zenohd has logged opening.
    fn sessions_opened(&self) -> usize {
        self.logged(ZENOHD_SESSION_OPENED)
    }

    /// Wait until this zenohd has logged `needle` more than `before` times, up to `budget`;
    /// whether it did.
    fn logs_past(&self, needle: &str, before: usize, budget: Duration) -> bool {
        let deadline = Instant::now() + budget;
        while Instant::now() < deadline {
            if self.logged(needle) > before {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    /// Wait until this zenohd has opened more than `before` sessions, up to `budget`; whether it
    /// did.
    fn a_session_opens_past(&self, before: usize, budget: Duration) -> bool {
        self.logs_past(ZENOHD_SESSION_OPENED, before, budget)
    }
}

/// A session of a config of `entries`, and what its open returned.
unsafe fn open_with(entries: &[(&str, String)]) -> (i8, Opened) {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        let k = CString::new(*key).unwrap();
        let v = CString::new(value.as_str()).unwrap();
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), k.as_ptr(), v.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(
        &mut session,
        (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
        std::ptr::null(),
    );
    (rc, Opened::new(session))
}

/// A C listener on `port` with the extra config `entries`.
unsafe fn open_listener_stating(port: u16, entries: &[(&'static str, String)]) -> Opened {
    let mut all = vec![
        ("scouting/multicast/enabled", String::from("false")),
        ("mode", String::from("\"router\"")),
        ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
    ];
    all.extend_from_slice(entries);
    let (rc, session) = open_with(&all);
    assert_eq!(rc, Z_OK, "the listener opens");
    session
}

/// A C listener whose config names a dictionary with `USER:PASSWORD`, on `port`.
unsafe fn open_listener(port: u16, dictionary: &str) -> Opened {
    open_listener_stating(
        port,
        &[(
            "transport/auth/usrpwd/dictionary_file",
            // Quoted and escaped, so a path with backslashes is a valid JSON5 string.
            format!("{dictionary:?}"),
        )],
    )
}

/// A C client config that dials `port` with the extra `entries`, giving up after three seconds
/// rather than retrying for as long as the test runs.
fn client_entries(port: u16, entries: &[(&'static str, String)]) -> Vec<(&'static str, String)> {
    let mut all = vec![
        ("scouting/multicast/enabled", "false".to_owned()),
        ("mode", "\"client\"".to_owned()),
        ("connect/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ("connect/timeout_ms", "3000".to_owned()),
    ];
    all.extend_from_slice(entries);
    all
}

unsafe fn close_session(mut session: Opened) {
    let _ = z_close(z_session_loan_mut(&mut *session), std::ptr::null_mut());
    drop(session);
}

unsafe extern "C" fn count_zid(_zid: *const z_id_t, ctx: *mut c_void) {
    (*(ctx as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// How many routers the session holds a link to right now.
unsafe fn routers_held(session: &z_owned_session_t) -> usize {
    let count = AtomicUsize::new(0);
    let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
    z_closure_zid(
        &mut closure,
        Some(count_zid),
        None,
        (&count as *const AtomicUsize).cast_mut().cast(),
    );
    let rc = z_info_routers_zid(
        z_session_loan(session),
        (&mut closure as *mut z_owned_closure_zid_t).cast::<z_moved_closure_zid_t>(),
    );
    assert_eq!(rc, Z_OK);
    count.load(Ordering::SeqCst)
}

/// Wait until `session` holds a router, up to `budget`; whether it did.
unsafe fn a_router_arrives(session: &z_owned_session_t, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if routers_held(session) >= 1 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Wait until `session` holds no router, up to `budget`; whether it got there.
unsafe fn the_routers_go(session: &z_owned_session_t, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    loop {
        if routers_held(session) == 0 {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn dictionary_file() -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().expect("a temp file");
    writeln!(file, "{USER}:{PASSWORD}").expect("write the dictionary");
    file
}

#[test]
#[ignore = "binary-dep e2e (zenohd, usrpwd initiator); Layer Z runs via --ignored"]
fn a_stock_zenohd_with_the_right_credential_becomes_a_router_of_a_c_listener() {
    let dictionary = dictionary_file();
    let port = free_port();
    // SAFETY: a fresh config and session.
    let listener = unsafe { open_listener(port, dictionary.path().to_str().expect("utf-8")) };
    let _zenohd = spawn_zenohd_dialling(port, &usrpwd(PASSWORD));
    // SAFETY: the listener is live.
    let admitted = unsafe { a_router_arrives(&listener, ADMIT_BUDGET) };
    // SAFETY: the listener is live and owned here.
    unsafe { close_session(listener) };
    assert!(
        admitted,
        "a zenohd presenting the dictionary's credential never became a router of the C listener"
    );
}

#[test]
#[ignore = "binary-dep e2e (zenohd, usrpwd initiator); Layer Z runs via --ignored"]
fn a_stock_zenohd_with_the_wrong_password_never_becomes_a_router_of_a_c_listener() {
    let dictionary = dictionary_file();
    let port = free_port();
    // SAFETY: a fresh config and session.
    let listener = unsafe { open_listener(port, dictionary.path().to_str().expect("utf-8")) };

    // The control, on this listener: the right password is admitted, so the refusal below is
    // the password and not a zenohd that cannot reach this listener.
    let good = spawn_zenohd_dialling(port, &usrpwd(PASSWORD));
    // SAFETY: the listener is live.
    let control = unsafe { a_router_arrives(&listener, ADMIT_BUDGET) };
    drop(good);
    assert!(
        control,
        "the control (right password) never became a router, so the refusal proves nothing"
    );
    // Let the control's link go before the refused one is watched, so a router held over from it
    // is not read as the refused peer's.
    // SAFETY: the listener is live.
    let gone = unsafe { the_routers_go(&listener, ADMIT_BUDGET) };
    assert!(
        gone,
        "the control's link was still held after its zenohd was killed"
    );

    let _bad = spawn_zenohd_dialling(port, &usrpwd(WRONG_PASSWORD));
    // SAFETY: the listener is live.
    let admitted = unsafe { a_router_arrives(&listener, REFUSE_WINDOW) };
    // SAFETY: the listener is live and owned here.
    unsafe { close_session(listener) };
    assert!(
        !admitted,
        "a zenohd presenting the wrong password became a router of a listener that names a \
         dictionary"
    );
}

/// One dictionary FILE, handed to a zenohd listener and then to a C listener, and the same three
/// stock dialers at each: the right password, the wrong one, and no authentication at all (the
/// case a missing check lets through, and the one an attacker tries first).
///
/// The zenohd listener goes first and is the POSITIVE CONTROL: it must open a session for the
/// right password and none for the other two over the refusal window, or it shows no effect of
/// the dictionary and the C listener's answer would be compared with nothing. The C listener is
/// then held to the same three answers, read where a C program reads them.
#[test]
#[ignore = "binary-dep e2e (zenohd, usrpwd initiator and responder); Layer Z runs via --ignored"]
fn one_dictionary_admits_and_refuses_the_same_zenohds_at_a_zenohd_and_at_a_c_listener() {
    let dictionary = dictionary_file();
    let path = dictionary.path().to_str().expect("utf-8");
    let refused: [(&str, Vec<String>); 2] = [
        ("the wrong password", usrpwd(WRONG_PASSWORD)),
        ("no authentication", Vec::new()),
    ];

    let port = free_port();
    let upstream = ZenohdListener::spawn(
        port,
        // Quoted and escaped, so a path with backslashes is a valid JSON5 string.
        &[format!("transport/auth/usrpwd/dictionary_file:{path:?}")],
    );
    let good = spawn_zenohd_dialling(port, &usrpwd(PASSWORD));
    let upstream_admits = upstream.a_session_opens_past(0, ADMIT_BUDGET);
    drop(good);
    assert!(
        upstream_admits,
        "the zenohd listener opened no session for the dictionary's own credential, so this \
         zenohd cannot adjudicate the C listener's"
    );
    for (what, auth) in &refused {
        let before = upstream.sessions_opened();
        let bad = spawn_zenohd_dialling(port, auth);
        let upstream_refuses = !upstream.a_session_opens_past(before, REFUSE_WINDOW);
        drop(bad);
        assert!(
            upstream_refuses,
            "the zenohd listener opened a session for {what}, so it shows no effect of the \
             dictionary and cannot adjudicate the C listener's"
        );
    }
    drop(upstream);

    let port = free_port();
    // SAFETY: a fresh config and session.
    let listener = unsafe { open_listener(port, path) };
    let good = spawn_zenohd_dialling(port, &usrpwd(PASSWORD));
    // SAFETY: the listener is live.
    let wz_admits = unsafe { a_router_arrives(&listener, ADMIT_BUDGET) };
    drop(good);
    // SAFETY: the listener is live.
    let gone = unsafe { the_routers_go(&listener, ADMIT_BUDGET) };
    let mut admitted_by_wz = Vec::new();
    for (what, auth) in &refused {
        let bad = spawn_zenohd_dialling(port, auth);
        // SAFETY: the listener is live.
        if unsafe { a_router_arrives(&listener, REFUSE_WINDOW) } {
            admitted_by_wz.push(*what);
        }
        drop(bad);
        // SAFETY: the listener is live.
        unsafe { the_routers_go(&listener, ADMIT_BUDGET) };
    }
    // SAFETY: the listener is live and owned here.
    unsafe { close_session(listener) };
    assert!(
        wz_admits,
        "the zenohd listener admitted the dictionary's credential and the C listener given the \
         same file did not"
    );
    assert!(
        gone,
        "the right password's link was still held after its zenohd was killed"
    );
    assert!(
        admitted_by_wz.is_empty(),
        "the zenohd listener refused {admitted_by_wz:?} and the C listener given the same file \
         admitted it"
    );
}

/// The credential a C client's own config states is what it presents when it dials, judged by a
/// zenohd listener holding the dictionary: the right user and password open and zenohd logs the
/// session; a wrong password, or no credential, opens nothing on either side. The first is the
/// control for the other two: it shows this zenohd admits this client at all.
#[test]
#[ignore = "binary-dep e2e (zenohd, usrpwd responder); Layer Z runs via --ignored"]
fn a_c_client_presents_the_credential_its_config_states_to_a_stock_zenohd() {
    let dictionary = dictionary_file();
    let path = dictionary.path().to_str().expect("utf-8");
    let port = free_port();
    let upstream = ZenohdListener::spawn(
        port,
        &[format!("transport/auth/usrpwd/dictionary_file:{path:?}")],
    );
    let credential = |password: &str| {
        vec![
            ("transport/auth/usrpwd/user", format!("\"{USER}\"")),
            ("transport/auth/usrpwd/password", format!("\"{password}\"")),
        ]
    };

    // SAFETY: a fresh config and session.
    let (rc, good) = unsafe { open_with(&client_entries(port, &credential(PASSWORD))) };
    let upstream_admits = upstream.a_session_opens_past(0, ADMIT_BUDGET);
    // SAFETY: a gravestone drops as a no-op, a live session closes.
    unsafe { close_session(good) };
    assert_eq!(
        rc, Z_OK,
        "a client stating the right user and password was not admitted by a zenohd holding them"
    );
    assert!(
        upstream_admits,
        "the client's open returned Z_OK and the zenohd it dialled logged no session"
    );

    for (what, entries) in [
        ("the wrong password", credential(WRONG_PASSWORD)),
        ("no credential", Vec::new()),
    ] {
        let before = upstream.sessions_opened();
        // SAFETY: a fresh config and session.
        let (rc, bad) = unsafe { open_with(&client_entries(port, &entries)) };
        // SAFETY: a gravestone drops as a no-op, a live session closes.
        unsafe { close_session(bad) };
        assert_ne!(rc, Z_OK, "a client stating {what} opened against a zenohd");
        assert_eq!(
            upstream.sessions_opened(),
            before,
            "the zenohd opened a session for a client stating {what}"
        );
    }
}

/// A fresh RSA identity as the two inline PEM texts a config carries, public first. 512 bits keeps
/// the key's prime search short; no leg below reaches the step that encrypts under a key, since
/// every node refuses the peer's key at the lookup before it.
#[cfg(feature = "auth_pubkey")]
fn pubkey_identity() -> (String, String) {
    use wz_auth::pubkey::generate_keypair;
    use wz_auth::pubkey::rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};
    use wz_auth::pubkey::rsa::RsaPublicKey;

    let key = generate_keypair(512).expect("a 512-bit test key");
    let public = RsaPublicKey::from(&key)
        .to_pkcs1_pem(LineEnding::LF)
        .expect("public PEM");
    let private = key
        .to_pkcs1_pem(LineEnding::LF)
        .expect("private PEM")
        .to_string();
    (public, private)
}

/// The two C config entries that state an identity inline. `{:?}` writes each PEM as a JSON5
/// string with its line breaks escaped.
#[cfg(feature = "auth_pubkey")]
fn pubkey_entries((public, private): &(String, String)) -> [(&'static str, String); 2] {
    [
        (
            "transport/auth/pubkey/public_key_pem",
            format!("{public:?}"),
        ),
        (
            "transport/auth/pubkey/private_key_pem",
            format!("{private:?}"),
        ),
    ]
}

/// The same identity as a zenohd's `--cfg` entries.
#[cfg(feature = "auth_pubkey")]
fn pubkey_cfg(identity: &(String, String)) -> Vec<String> {
    pubkey_entries(identity)
        .iter()
        .map(|(key, value)| format!("{key}:{value}"))
        .collect()
}

/// A listener that states a pubkey identity admits no peer, whether the peer presents a key or
/// none, and upstream's is the reference: a zenohd listener with an identity goes first and logs
/// each refusal for its reason (the key decoded and not held, no key presented), which is also
/// what shows the two dialers reach a listener. The C listener is then held to the same answers,
/// beside a control of the plain dialer admitted by a C listener stating no identity, so its
/// refusals are the identity's and not the dialler's.
#[cfg(feature = "auth_pubkey")]
#[test]
#[ignore = "binary-dep e2e (zenohd, pubkey initiator and responder); Layer Z runs via --ignored"]
fn a_c_listener_with_a_pubkey_identity_admits_no_stock_zenohd_as_a_zenohd_listener_does() {
    let dialers: [(&str, &str, Vec<String>); 2] = [
        (
            "presenting a key",
            ZENOHD_KEY_REFUSED,
            pubkey_cfg(&pubkey_identity()),
        ),
        ("presenting none", ZENOHD_KEY_MISSING, Vec::new()),
    ];

    let port = free_port();
    let upstream = ZenohdListener::spawn(port, &pubkey_cfg(&pubkey_identity()));
    for (what, reason, auth) in &dialers {
        let before = upstream.logged(reason);
        let opened = upstream.sessions_opened();
        let dialer = spawn_zenohd_dialling(port, auth);
        let refused_for_it = upstream.logs_past(reason, before, ADMIT_BUDGET);
        drop(dialer);
        assert!(
            refused_for_it,
            "the zenohd listener with an identity never logged {reason:?} for a zenohd {what}, so \
             it cannot adjudicate the C listener's answer"
        );
        assert_eq!(
            upstream.sessions_opened(),
            opened,
            "the zenohd listener with an identity opened a session for a zenohd {what}"
        );
    }
    drop(upstream);

    let control_port = free_port();
    // SAFETY: a fresh config and session.
    let control = unsafe { open_listener_stating(control_port, &[]) };
    let plain = spawn_zenohd_dialling(control_port, &[]);
    // SAFETY: the control is live.
    let control_admits = unsafe { a_router_arrives(&control, ADMIT_BUDGET) };
    drop(plain);
    // SAFETY: the control is live and owned here.
    unsafe { close_session(control) };
    assert!(
        control_admits,
        "a plain zenohd never became a router of a C listener stating no identity, so the \
         refusals below prove nothing"
    );

    let port = free_port();
    // SAFETY: a fresh config and session.
    let listener = unsafe { open_listener_stating(port, &pubkey_entries(&pubkey_identity())) };
    let mut admitted_by_wz = Vec::new();
    for (what, _, auth) in &dialers {
        let dialer = spawn_zenohd_dialling(port, auth);
        // SAFETY: the listener is live.
        if unsafe { a_router_arrives(&listener, REFUSE_WINDOW) } {
            admitted_by_wz.push(*what);
        }
        drop(dialer);
        // SAFETY: the listener is live.
        unsafe { the_routers_go(&listener, ADMIT_BUDGET) };
    }
    // SAFETY: the listener is live and owned here.
    unsafe { close_session(listener) };
    assert!(
        admitted_by_wz.is_empty(),
        "a zenohd listener with an identity refused a zenohd {admitted_by_wz:?} and a C listener \
         with one admitted it"
    );
}

/// A C client that states a pubkey identity presents it when it dials. The judge is a zenohd
/// listener with an identity of its own: it decodes the key the client presents and refuses it at
/// its empty set of peer keys, logging that reason, while a client stating no identity is refused
/// for presenting none. Neither opens, as upstream's own client would not; the line zenohd logs
/// is what tells the two apart.
#[cfg(feature = "auth_pubkey")]
#[test]
#[ignore = "binary-dep e2e (zenohd, pubkey responder); Layer Z runs via --ignored"]
fn a_c_client_presents_the_pubkey_identity_its_config_states_to_a_stock_zenohd() {
    let port = free_port();
    let upstream = ZenohdListener::spawn(port, &pubkey_cfg(&pubkey_identity()));
    for (what, reason, entries) in [
        (
            "stating an identity",
            ZENOHD_KEY_REFUSED,
            pubkey_entries(&pubkey_identity()).to_vec(),
        ),
        ("stating none", ZENOHD_KEY_MISSING, Vec::new()),
    ] {
        let before = upstream.logged(reason);
        // SAFETY: a fresh config and session.
        let (rc, client) = unsafe { open_with(&client_entries(port, &entries)) };
        // SAFETY: a gravestone drops as a no-op, a live session closes.
        unsafe { close_session(client) };
        let judged = upstream.logs_past(reason, before, ADMIT_BUDGET);
        assert_ne!(
            rc, Z_OK,
            "a client {what} opened against a zenohd whose set of peer keys is empty"
        );
        assert!(
            judged,
            "the zenohd never logged {reason:?} for a client {what}"
        );
    }
}
