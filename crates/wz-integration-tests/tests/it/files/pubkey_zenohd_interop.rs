// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R4c §5.16 — wz <-> zenohd PUBKEY auth WIRE interop, wz on the cooperative
//! engine. The cross-impl proof for the pubkey method, bounded by a zenoh UPSTREAM
//! limitation: this proves that a stock zenohd DECODES wz's pubkey InitSyn
//! (ZPublicKey = two LE ZBufs {n, e}) byte-for-byte, while documenting that stock
//! zenohd cannot complete a pubkey handshake with ANY client.
//!
//! ## Why no Established (the upstream limitation, direct-read confirmed)
//!
//! zenohd is launched with `transport/auth/pubkey` keys (a PKCS#1 keypair,
//! generated here with `openssl genrsa -traditional`), which per `pubkey.rs`
//! `recv_init_syn` makes auth MANDATORY. But `from_config` builds
//! `AuthPubKey::new`, whose `lookup` is `Some(HashSet::new())` — a Some(EMPTY)
//! set that REJECTS every key (`pubkey.rs:566-570`: `if !lookup.contains(key) {
//! bail!("Unauthorized PubKey") }`). `known_keys_file` is an unimplemented
//! `@TODO: populate lookup file`, and `disable_lookup()` (the only accept-any
//! path) is `pub(crate)` — unreachable from config. So stock zenohd admits NO
//! pubkey client; a success-path (Established) cross-impl is impossible upstream.
//! (The earlier "empty lookup accepts all" reading was wrong; direct-read of the
//! source is the arbiter.)
//!
//! ## What IS proven (the achievable interop)
//!
//! wz dials holding an identity of its own; zenohd DECODES the InitSyn ZPublicKey
//! and rejects only at the lookup, logging `PubKey extension - Recv InitSyn.
//! Unauthorized PubKey.` (the bail at `:569` is PAST the decode at `:561`) — NOT
//! a `Decoding error`. That single witness proves wz's pubkey wire is
//! canonical-router decodable. If a future zenoh implements `known_keys_file`, this
//! test should be promoted to assert Established (the wire already interoperates).
//!
//! ## The other direction DOES reach Established (R311y576)
//!
//! The heading above says "no Established". Read it as scoped to the direction it
//! describes: wz-initiator -> zenohd-responder. The reverse reaches Established
//! and is exercised here as of R311y576, because zenoh applies TWO rules to the
//! one `lookup` field. `recv_init_syn` bails on `!lookup.contains(..)`, so a
//! `Some(empty)` zenohd admits nobody who dials IT; `recv_init_ack` guards the
//! same test with `!lookup.is_empty()` (pubkey.rs:414-418), so the same zenohd
//! admits ANY responder IT dials. The reachable success path was always on this
//! side; until y576 nothing looked, and this file's own "impossible upstream"
//! sentence is why — a claim scoped to one direction, read as a claim about the
//! protocol. Both directions are now measured against the same real router. The
//! wz responder admits zenohd's key through `Session::add_pubkey` (`internal`),
//! the door upstream's own tests add a key through, as no document can name one.
//!
//! That leg is also the ANCHOR for wz's own initiator-side gate, added the same
//! round: the reference program, not a reading of its source, is what shows the
//! empty set means opposite things on the two sides.
//!
//! `#[ignore]` (binary-dep e2e): needs `target/zenohd/zenohd` (set
//! `WZ_ZENOHD_BIN` or run `scripts/build-zenohd.sh`) + `openssl` on PATH. Run via
//! Layer Z / `--ignored`.

use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use tempfile::NamedTempFile;

use wz_integration_tests::bounded::BoundedStatus as _;
use wz_integration_tests::common::{
    graceful_terminate, read_captured, wait_for_tcp_accept_alive, zenohd_binary, ChildGuard,
    PortReservation, ZENOHD_TCP_ACCEPT_BUDGET,
};
use zenoh::config::WhatAmI;
use zenoh::{Config, Session, Wait};

/// How long to wait for zenohd's startup dial to reach the wz listener. Generous
/// because it covers zenohd's whole boot, not just the connect.
const ZENOHD_DIAL_BUDGET: Duration = Duration::from_secs(30);

/// Generate a PKCS#1 RSA keypair with `openssl`, written to two
/// tempfiles: the private key (`BEGIN RSA PRIVATE KEY`) and the PKCS#1 public key
/// (`BEGIN RSA PUBLIC KEY`, via `-RSAPublicKey_out`) — the exact formats zenoh's
/// `RsaPrivateKey/RsaPublicKey::read_pkcs1_pem_file` expect, and the ones wz's configuration
/// reads. 2048 bits: the responder's key is the one its peer encrypts the challenge under, and
/// PKCS#1 v1.5 has to carry the whole decrypted block. Returns both tempfiles (kept alive;
/// dropping deletes the files a node reads).
fn generate_pkcs1_keypair() -> (NamedTempFile, NamedTempFile) {
    let priv_pem = NamedTempFile::new().expect("private-key tempfile");
    let pub_pem = NamedTempFile::new().expect("public-key tempfile");

    // `-traditional` forces the PKCS#1 `BEGIN RSA PRIVATE KEY` form: OpenSSL 3.0's
    // `genrsa` defaults to PKCS#8 (`BEGIN PRIVATE KEY`), which zenoh's
    // `from_pkcs1_pem` rejects ("unexpected PEM type label").
    // R311y606 — captured, not discarded. openssl reports WHY it refused on
    // stderr, and this assertion used to swallow it: "openssl genrsa failed"
    // is the same message for a missing binary, a bad flag and a full disk.
    let mut gen_out = tempfile::tempfile().expect("openssl genrsa capture");
    let gen = Command::new("openssl")
        .arg("genrsa")
        .arg("-traditional")
        .arg("-out")
        .arg(priv_pem.path())
        .arg("2048")
        .stdout(Stdio::from(gen_out.try_clone().expect("dup stdout handle")))
        .stderr(Stdio::from(gen_out.try_clone().expect("dup stderr handle")))
        .status_bounded()
        .expect("run openssl genrsa (is openssl on PATH?)");
    assert!(
        gen.success(),
        "openssl genrsa failed\n--- its stdout+stderr ---\n{}",
        read_captured(&mut gen_out)
    );

    let mut pub_out = tempfile::tempfile().expect("openssl rsa capture");
    let pubgen = Command::new("openssl")
        .arg("rsa")
        .arg("-in")
        .arg(priv_pem.path())
        .arg("-RSAPublicKey_out")
        .arg("-out")
        .arg(pub_pem.path())
        .stdout(Stdio::from(pub_out.try_clone().expect("dup stdout handle")))
        .stderr(Stdio::from(pub_out.try_clone().expect("dup stderr handle")))
        .status_bounded()
        .expect("run openssl rsa -RSAPublicKey_out");
    assert!(
        pubgen.success(),
        "openssl public-key extraction failed\n--- its stdout+stderr ---\n{}",
        read_captured(&mut pub_out)
    );

    (priv_pem, pub_pem)
}

/// Spawn a zenohd whose transport REQUIRES pubkey auth: a PKCS#1 keypair is
/// passed via `--cfg transport/auth/pubkey/{public,private}_key_file`. Per zenoh
/// `from_config`, BOTH a public and a private key are required to enable pubkey
/// (one alone bails). Blocks until the TCP listener accepts. Returns the process
/// guard plus the two key tempfiles (kept alive for zenohd's lifetime).
fn spawn_pubkey_zenohd(port: u16) -> (ChildGuard, NamedTempFile, NamedTempFile, std::fs::File) {
    let (priv_pem, pub_pem) = generate_pkcs1_keypair();

    // Capture zenohd's log (it writes tracing to stdout/stderr; both routed to
    // one tempfile). RUST_LOG=zenoh=trace surfaces the auth FSM's per-stage log,
    // and zenohd flushes its buffered log on graceful (SIGTERM) shutdown -- the
    // read happens after `graceful_terminate`.
    let log = tempfile::tempfile().expect("zenohd log tempfile");
    let out_writer = log.try_clone().expect("dup zenohd stdout");
    let err_writer = log.try_clone().expect("dup zenohd stderr");
    let mut command = Command::new(zenohd_binary());
    command
        .arg("-l")
        .arg(format!("tcp/127.0.0.1:{port}"))
        .arg("--no-multicast-scouting")
        .arg("--rest-http-port")
        .arg("none")
        .arg("--cfg")
        .arg(format!(
            "transport/auth/pubkey/public_key_file:\"{}\"",
            pub_pem.path().display()
        ))
        .arg("--cfg")
        .arg(format!(
            "transport/auth/pubkey/private_key_file:\"{}\"",
            priv_pem.path().display()
        ))
        .env("RUST_LOG", "zenoh=trace")
        .stdout(Stdio::from(out_writer))
        .stderr(Stdio::from(err_writer));
    let mut guard = ChildGuard::wrap(
        "zenohd (pubkey auth)",
        command.spawn().expect("spawn zenohd with pubkey auth"),
    );
    if let Err(e) = wait_for_tcp_accept_alive(guard.child_mut(), port, ZENOHD_TCP_ACCEPT_BUDGET) {
        panic!("zenohd (pubkey): {e}");
    }
    (guard, priv_pem, pub_pem, log)
}

/// The last `n` lines of a captured log, for a panic message.
fn log_tail(log: &str, n: usize) -> String {
    let lines: Vec<&str> = log.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Spawn a zenohd that DIALS `target_port` holding the identity whose PKCS#1 files are
/// `priv_pem` and `pub_pem` -- the reverse of [`spawn_pubkey_zenohd`]. The keys are made by
/// the caller, so the wz listener admits zenohd's key before zenohd's first dial. It still needs a
/// listener of its own (`listen_port`, a reserved free port) so it does not grab the default 7447
/// and collide with an unrelated router on this host.
fn spawn_dialling_pubkey_zenohd(
    target_port: u16,
    listen_port: u16,
    priv_pem: &NamedTempFile,
    pub_pem: &NamedTempFile,
) -> (ChildGuard, std::fs::File) {
    let log = tempfile::tempfile().expect("zenohd log tempfile");
    let out_writer = log.try_clone().expect("dup zenohd stdout");
    let err_writer = log.try_clone().expect("dup zenohd stderr");
    let mut command = Command::new(zenohd_binary());
    command
        .arg("-l")
        .arg(format!("tcp/127.0.0.1:{listen_port}"))
        // The dial: zenohd runs the pubkey OPEN (initiator) side against wz.
        .arg("-e")
        .arg(format!("tcp/127.0.0.1:{target_port}"))
        .arg("--no-multicast-scouting")
        .arg("--rest-http-port")
        .arg("none")
        .arg("--cfg")
        .arg(format!(
            "transport/auth/pubkey/public_key_file:\"{}\"",
            pub_pem.path().display()
        ))
        .arg("--cfg")
        .arg(format!(
            "transport/auth/pubkey/private_key_file:\"{}\"",
            priv_pem.path().display()
        ))
        // `zenoh=trace` alone does NOT reach the auth FSM: pubkey lives in the
        // `zenoh_transport` crate, a separate tracing target.
        .env("RUST_LOG", "zenoh=trace,zenoh_transport=trace")
        .stdout(Stdio::from(out_writer))
        .stderr(Stdio::from(err_writer));
    let guard = ChildGuard::wrap(
        "zenohd (pubkey auth, dialling)",
        command
            .spawn()
            .expect("spawn dialling zenohd with pubkey auth"),
    );
    (guard, log)
}

/// A wz client on the cooperative engine that dials zenohd on `port` holding the RSA identity
/// whose PKCS#1 files are `private` and `public`, as upstream's client reads one
/// (`transport/auth/pubkey/private_key_file`, `public_key_file`): the open's answer.
fn open_with_pubkey(
    port: u16,
    private: &NamedTempFile,
    public: &NamedTempFile,
) -> zenoh::Result<Session> {
    let config = format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ auth: {{ pubkey: {{ private_key_file: {:?}, public_key_file: {:?} }} }} }} }}"#,
        private.path().to_str().expect("a temp path in UTF-8"),
        public.path().to_str().expect("a temp path in UTF-8"),
    );
    zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads")).wait()
}

/// wz's pubkey InitSyn is DECODED by a stock zenohd (byte-level wire interop), and the handshake
/// is blocked SOLELY by a zenoh upstream limitation, not a wz defect. Stock zenohd cannot admit
/// ANY pubkey client: `from_config` builds `AuthPubKey::new`, whose `lookup` is `Some(empty)`
/// (which rejects every key), `known_keys_file` is an unimplemented `@TODO`, and
/// `disable_lookup()` (the only accept-any path) is `pub(crate)`, unreachable from config. So
/// the achievable proof is that the canonical router DECODES wz's exact pubkey wire and rejects
/// only at the lookup.
///
/// The witness is zenohd's own trace log: it logs `PubKey extension - Recv InitSyn. Unauthorized
/// PubKey.` (the reject is AFTER a successful ZPublicKey decode) and NOT a `Decoding error`
/// (which a malformed wire would produce). If a future zenoh implements `known_keys_file`, this
/// test should be promoted to assert an open session (the wire already interoperates).
// wz-proves: access-extauth-pubkey wz->zenohd partial
// wz-proves: session-extauth wz->zenohd partial
#[test]
#[ignore = "binary-dep e2e (zenohd router + openssl); set WZ_ZENOHD_BIN, run via Layer Z / --ignored"]
fn wz_pubkey_wire_decodes_on_zenohd_blocked_only_by_known_keys_todo() {
    let port_res = PortReservation::pick();
    let port = port_res.port();
    let (mut zenohd, _priv, _pub, mut zenohd_log) = spawn_pubkey_zenohd(port);
    drop(port_res);
    let (wz_private, wz_public) = generate_pkcs1_keypair();

    // Each open MUST fail, as stock zenohd rejects every pubkey client; the repeats clear the
    // cold-start window so at least one reaches zenohd's auth FSM (its buffered log is read
    // after SIGTERM, not mid-run).
    for _ in 1..=5 {
        assert!(
            open_with_pubkey(port, &wz_private, &wz_public).is_err(),
            "stock zenohd cannot admit a pubkey client (known_keys TODO), so the open must fail"
        );
        sleep(Duration::from_millis(150));
    }

    // SIGTERM so zenohd flushes its buffered log, then read it.
    graceful_terminate(zenohd.child_mut(), Duration::from_secs(2));
    sleep(Duration::from_millis(300));
    let log = read_captured(&mut zenohd_log);

    // zenohd logs `Unauthorized PubKey` ONLY after it has DECODED wz's InitSyn ZPublicKey (the
    // bail is past the decode), so this single positive witness proves wz's pubkey wire is
    // canonical-router decodable. A malformed wire would log a pubkey `Decoding error` and never
    // reach the lookup.
    assert!(
        log.contains("Unauthorized PubKey"),
        "expected zenohd to decode wz's pubkey InitSyn and reject at its lookup \
         ('Unauthorized PubKey'); none seen: did the handshake reach zenohd's \
         auth FSM?\n--- zenohd log tail ---\n{}",
        log_tail(&log, 25)
    );
}

/// A wz peer on the cooperative engine listening on `port`, holding the identity whose PKCS#1
/// files are `private` and `public`.
fn listening_with_pubkey(port: u16, private: &NamedTempFile, public: &NamedTempFile) -> Session {
    let config = format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: ["tcp/127.0.0.1:{port}"] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ auth: {{ pubkey: {{ private_key_file: {:?}, public_key_file: {:?} }} }} }} }}"#,
        private.path().to_str().expect("a temp path in UTF-8"),
        public.path().to_str().expect("a temp path in UTF-8"),
    );
    zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
        .wait()
        .expect("a wz peer that holds an identity opens")
}

/// The OTHER direction, and the pubkey cross-impl that reaches an open transport: a stock zenohd
/// DIALS a wz pubkey responder and the mutual RSA challenge-response completes end to end.
///
/// zenohd's lookup is the same `Some(empty)` in both roles, but zenoh applies TWO rules to it:
/// `recv_init_syn` bails on `!lookup.contains(..)` (so it admits nobody who dials IT), while
/// `recv_init_ack` guards the same test with `!lookup.is_empty()` (so it admits ANY responder it
/// dials). The wz responder admits zenohd's key alone, added through `Session::add_pubkey`, the
/// door upstream's own tests add a key through; its document can name none, as upstream reads no
/// `known_keys_file`.
///
/// It is also the ANCHOR for wz's own initiator gate (`PubKeyLookup::admits_responder`), which
/// reproduces upstream's asymmetry rather than mirror the responder rule: if the empty set
/// rejected on the initiator side, this handshake could not complete, and no wz code is on that
/// side of it.
// wz-proves: access-extauth-pubkey zenohd->wz
// wz-proves: session-extauth zenohd->wz
// wz-proves: session-unicast-open zenohd->wz
// wz-proves: codec-init-body zenohd->wz
// wz-proves: codec-open-body zenohd->wz
// wz-proves: transport-link-tcp zenohd->wz
#[test]
#[ignore = "binary-dep e2e (zenohd router + openssl); set WZ_ZENOHD_BIN, run via Layer Z / --ignored"]
fn wz_pubkey_responder_completes_the_handshake_a_real_zenohd_dials() {
    let wz_reservation = PortReservation::pick();
    let wz_port = wz_reservation.port();
    drop(wz_reservation);
    let (wz_private, wz_public) = generate_pkcs1_keypair();
    let wz = listening_with_pubkey(wz_port, &wz_private, &wz_public);

    // zenohd's identity, admitted by the wz responder before zenohd first dials. Only this key:
    // a zenohd that presented another would be refused at wz's InitSyn.
    let (zenohd_private, zenohd_public) = generate_pkcs1_keypair();
    let zenohd_key =
        std::fs::read_to_string(zenohd_public.path()).expect("read zenohd's public key");
    wz.add_pubkey(&zenohd_key)
        .expect("the wz responder, which holds an identity, admits zenohd's key");

    let zenohd_listen = PortReservation::pick();
    let zenohd_listen_port = zenohd_listen.port();
    drop(zenohd_listen);
    let (mut zenohd, mut zenohd_log) =
        spawn_dialling_pubkey_zenohd(wz_port, zenohd_listen_port, &zenohd_private, &zenohd_public);

    // The wz peer holds a unicast transport to the router once the handshake completed.
    let deadline = Instant::now() + ZENOHD_DIAL_BUDGET;
    let opened = loop {
        let to_the_router =
            wz.info().transports().wait().any(|transport| {
                transport.whatami() == WhatAmI::Router && !transport.is_multicast()
            });
        if to_the_router || Instant::now() >= deadline {
            break to_the_router;
        }
        sleep(Duration::from_millis(50));
    };

    graceful_terminate(zenohd.child_mut(), Duration::from_secs(2));
    sleep(Duration::from_millis(300));
    let log = read_captured(&mut zenohd_log);

    assert!(
        opened,
        "wz's pubkey responder must hold a transport to a real zenohd initiator after the mutual \
         RSA challenge-response\n--- zenohd log tail ---\n{}",
        log_tail(&log, 40)
    );

    // NON-VACUITY, and the anchor, in one pair of assertions read off the REFERENCE program's own
    // log rather than off its source.
    //
    // POSITIVE: zenohd reached `Recv InitAck`, the stage that holds its initiator-side lookup
    // check. Without it, the transport above would only mean SOME handshake opened; this pins
    // that the four-message pubkey exchange is what opened it.
    assert!(
        log.contains("PubKey extension - Recv InitAck."),
        "zenohd must have run the pubkey INITIATOR FSM against wz; without this \
         stage the transport above proves only that a handshake opened\n\
         --- zenohd log tail ---\n{}",
        log_tail(&log, 40)
    );
    // NEGATIVE: and it did not reject at that stage. zenohd's lookup is `Some(empty)`, so a
    // `contains` test without the `!is_empty()` guard would have bailed here exactly as it does
    // in the accept direction the test above measures.
    assert!(
        !log.contains("Unauthorized PubKey"),
        "zenohd's initiator side must NOT reject wz's responder key: its lookup \
         is Some(empty) and `recv_init_ack` exempts the empty set. Seeing this \
         string means the empty-set rule is NOT asymmetric and wz's \
         `admits_responder` is wrong\n--- zenohd log tail ---\n{}",
        log_tail(&log, 40)
    );
    wz.close().wait().expect("the wz peer closes");
}
