// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A storage on a wz peer of the zenoh API over the cooperative engine, written by one zenoh-pico
//! client and read by a later one, each a one-shot program with a session of its own: the storage
//! plane the cooperative storage host serves (`apfull_storage_plane_pico_interop.rs`, Layer E13c),
//! in process, so its legs need the pico CLI and no demo build.
//!
//! pico's `z_put` declares its key, puts on it, retracts it and drops its session at once
//! (`vendor/zenoh-pico/examples/unix/c11/z_put.c` @
//! `if (z_put(z_loan(s), z_loan(ke), z_move(payload), NULL) < 0) {`), so its put, the
//! retraction and the close reach the peer back to back with the end of the stream. A declaration or a replay the peer
//! writes the client in between finds the stream ended; the link must be left to its receive,
//! which reads the put before it ends the link, and not ended at that write.

use std::time::{Duration, Instant};

use wz_storage::storage_config::StorageConfig;
use wz_storage_host::{session_zid, HostedStorage, SessionHost};
use zenoh::{Session, Wait};

use super::coop_peer_to_pico::{listening_peer, pico_client, pico_client_with, QUERYING};

/// The storage's key, the key pico puts on, and the value it puts.
const MOUNT: &str = "demo/store/**";
const KEY: &str = "demo/store/k1";
const VALUE: &str = "value-written-by-pico";
/// How long a wait for pico may run before the leg names it stalled.
const STALL: Duration = Duration::from_secs(15);
/// The line `z_get.c` prints once its query ended, whatever answered it.
const FINAL: &str = "Received query final notification";
/// The line `z_put.c` prints once its session opened, as it puts.
const PUTTING: &str = "Putting Data";

/// A storage of [`MOUNT`] on the in-memory volume, hosted on `peer`.
fn host(peer: &Session) -> HostedStorage {
    HostedStorage::declare(
        &SessionHost::new(peer),
        &StorageConfig::new("pico", MOUNT, "memory"),
        session_zid(peer),
    )
    .expect("the peer hosts the storage")
}

/// What `peer`'s own get of [`MOUNT`] is answered, as keys and payloads.
fn held(peer: &Session) -> Vec<(String, String)> {
    let replies = peer
        .get(MOUNT)
        .timeout(Duration::from_secs(2))
        .wait()
        .expect("asks");
    let mut got = Vec::new();
    while let Ok(reply) = replies.recv() {
        if let Ok(sample) = reply.result() {
            got.push((
                sample.key_expr().as_str().to_owned(),
                String::from_utf8_lossy(&sample.payload().to_bytes()).into_owned(),
            ));
        }
    }
    got
}

/// What a one-shot pico `z_get` of `key` dialled into `endpoint` printed up to its query's end.
fn pico_reads(endpoint: &str, key: &str) -> String {
    let mut z_get = pico_client("z_get", key, endpoint, QUERYING);
    z_get
        .printed(STALL, "to end its query", |printed| printed.contains(FINAL))
        .unwrap_or_else(|why| panic!("{why}"))
}

/// A one-shot pico `z_put` of [`VALUE`] on [`KEY`] dialled into `endpoint`, run to its exit.
fn pico_puts(endpoint: &str) {
    let mut z_put = pico_client_with("z_put", KEY, endpoint, &["-v", VALUE], PUTTING);
    assert!(z_put.ended(STALL), "pico z_put did not exit after its put");
}

/// The CONTROL of the legs below: a value the peer put itself is answered to a pico get of the
/// mount and of the key, so a leg that reads nothing names the capture of pico's put, not the
/// answer.
// The storage sits on the in-memory volume (`host`), so the volume serves pico's get; `partial`
// because the volume is chosen in the process, not from the wire.
// wz-proves: storage-backend-memory-volume wz->pico partial
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_get); Layer E runs via --ignored"]
fn coop_storage_answers_a_pico_get_of_what_the_peer_put() {
    let (peer, endpoint) = listening_peer();
    let _storage = host(&peer);
    peer.put(KEY, VALUE).wait().expect("puts");
    let deadline = Instant::now() + STALL;
    while held(&peer).is_empty() {
        assert!(
            Instant::now() < deadline,
            "the peer's own put was never held"
        );
    }
    let wildcard = pico_reads(&endpoint, MOUNT);
    assert!(
        wildcard.contains(VALUE),
        "--- z_get {MOUNT} ---\n{wildcard}"
    );
    let exact = pico_reads(&endpoint, KEY);
    assert!(exact.contains(VALUE), "--- z_get {KEY} ---\n{exact}");
}

/// A pico client puts into the storage and closes at once; a later pico client reads it back, of
/// the mount and of the key. Turned red by a write to the closed client's link that ends the link
/// before its receive read the put (`Replays::tell_owed`, `Session::leg_refused`).
// wz-proves: storage-backend-memory-volume wz->pico partial
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_put, z_get); Layer E runs via --ignored"]
fn coop_storage_serves_a_pico_put_to_a_later_pico_get() {
    let (peer, endpoint) = listening_peer();
    let _storage = host(&peer);
    pico_puts(&endpoint);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut stored = held(&peer);
    while stored.is_empty() && Instant::now() < deadline {
        stored = held(&peer);
    }
    let wildcard = pico_reads(&endpoint, MOUNT);
    let exact = pico_reads(&endpoint, KEY);
    assert!(
        stored == [(KEY.to_owned(), VALUE.to_owned())]
            && wildcard.contains(VALUE)
            && exact.contains(VALUE),
        "the storage held {stored:?} of pico's put\n--- z_get {MOUNT} ---\n{wildcard}\n\
         --- z_get {KEY} ---\n{exact}"
    );
}

/// The same put heard by a plain subscriber of the peer, no storage: what the storage captures
/// is the peer's to deliver. Turned red as [`coop_storage_serves_a_pico_put_to_a_later_pico_get`]
/// is.
// wz-proves: pubsub-put pico->wz
#[test]
#[ignore = "binary-dep e2e (zenoh-pico CLI z_put); Layer E runs via --ignored"]
fn coop_peer_hears_a_pico_put_whose_client_closes_at_once() {
    let (peer, endpoint) = listening_peer();
    let subscriber = peer.declare_subscriber(MOUNT).wait().expect("declares");
    pico_puts(&endpoint);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut heard = None;
    while heard.is_none() && Instant::now() < deadline {
        heard = subscriber
            .try_recv()
            .expect("the subscriber's channel is open");
        std::thread::sleep(Duration::from_millis(20));
    }
    let heard = heard.map(|sample| {
        (
            sample.key_expr().as_str().to_owned(),
            sample.payload().to_bytes().into_owned(),
        )
    });
    assert_eq!(heard, Some((KEY.to_owned(), VALUE.as_bytes().to_vec())));
}
