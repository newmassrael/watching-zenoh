// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use std::sync::mpsc;
use std::time::Duration;

use wz_session_core::sample::TimestampHint;
use wz_session_core::session_zid::SessionZid;
use wz_storage::replica_exchange::digest_keyexpr;
use wz_storage::storage_backend::MemoryStorage;
use wz_storage::storage_replication::{wire, zid_to_zenoh_hex};
use wz_storage::storage_service::Lock;
use wz_storage::storage_state::StorageState;

use super::*;
use crate::tests::{open_peer, open_peer_pair};

/// A replication of `demo/**` whose digest is published every 300 ms.
pub(crate) fn config() -> ReplicationConfig {
    ReplicationConfig::new("demo/**", None, 300, 3, 6, 30, 20)
}

/// A storage holding `entries`, each stamped now by `zid`'s clock.
pub(crate) fn storage_holding(
    entries: &[(&str, &[u8])],
    zid: &SessionZid,
) -> SharedState<MemoryStorage> {
    let state = Arc::new(Lock::new(
        StorageState::new(MemoryStorage::new()).expect("an empty memory backend lists"),
    ));
    state.with(|st| {
        for (key, value) in entries {
            st.process_put(
                Some(*key),
                value.to_vec(),
                None,
                TimestampHint::new(wall_clock_ntp64(), zid.as_slice()).expect("a zid is an id"),
            )
            .expect("the memory backend stores");
        }
    });
    state
}

/// Turned red by a replica named by anything but its session's zid: a peer would ask an aligner
/// no session declares.
#[test]
fn a_replica_is_named_by_its_sessions_zid() {
    let session = open_peer();
    assert_eq!(
        zid_to_zenoh_hex(session_zid(&session).as_slice()),
        session.zid().to_string()
    );
}

/// Turned red by a publisher that puts nothing, or puts on a key other than this replica's digest
/// key, or puts a payload that is no digest of the configuration.
#[test]
fn a_publisher_puts_its_digest_where_a_peer_hears_it() {
    let (a, b) = open_peer_pair();
    let config = config();
    let heard = b
        .declare_subscriber(digest_subscribe_keyexpr(&config))
        .wait()
        .expect("b subscribes");
    let state = storage_holding(&[("demo/a", b"1")], &session_zid(&a));
    let _publisher =
        DigestPublisher::spawn(&a, Arc::clone(&state), config.clone()).expect("a publishes");
    let sample = heard
        .recv_timeout(Duration::from_secs(10))
        .expect("the subscriber is open")
        .expect("a digest within ten seconds");
    assert_eq!(
        sample.key_expr().as_str(),
        digest_keyexpr(&config, session_zid(&a).as_slice())
    );
    let digest = wire::decode(&sample.payload().to_bytes()).expect("the payload is a digest");
    assert_eq!(digest.configuration_fingerprint(), config.fingerprint());
}

/// Turned red by a subscriber that does not compare a peer's digest with its storage, or reports
/// the divergence under another name than the peer's zid.
#[test]
fn a_subscriber_reports_the_peer_it_diverges_from() {
    let (a, b) = open_peer_pair();
    let config = config();
    let state_b = storage_holding(&[], &session_zid(&b));
    let (diverged, divergences) = mpsc::channel();
    let _subscriber =
        DigestSubscriber::declare(&b, Arc::clone(&state_b), config.clone(), move |peer, _| {
            let _ = diverged.send(peer.to_string());
        })
        .expect("b subscribes");
    let state_a = storage_holding(&[("demo/a", b"1")], &session_zid(&a));
    let _publisher = DigestPublisher::spawn(&a, Arc::clone(&state_a), config).expect("a publishes");
    let peer = divergences
        .recv_timeout(Duration::from_secs(10))
        .expect("a divergence within ten seconds");
    assert_eq!(peer, zid_to_zenoh_hex(session_zid(&a).as_slice()));
}

/// Turned red by a subscriber that hears its own session's digest. The session's own subscriber
/// hearing it first is the control: the digest was published, and reached the session.
#[test]
fn a_replica_does_not_compare_itself_with_itself() {
    let session = open_peer();
    let config = config();
    let heard = session
        .declare_subscriber(digest_subscribe_keyexpr(&config))
        .wait()
        .expect("the session subscribes");
    let empty = storage_holding(&[], &session_zid(&session));
    let (diverged, divergences) = mpsc::channel();
    let _subscriber = DigestSubscriber::declare(
        &session,
        Arc::clone(&empty),
        config.clone(),
        move |peer, _| {
            let _ = diverged.send(peer.to_string());
        },
    )
    .expect("the session subscribes");
    let full = storage_holding(&[("demo/a", b"1")], &session_zid(&session));
    let _publisher =
        DigestPublisher::spawn(&session, Arc::clone(&full), config).expect("it publishes");
    heard
        .recv_timeout(Duration::from_secs(10))
        .expect("the subscriber is open")
        .expect("a digest within ten seconds");
    assert!(divergences
        .recv_timeout(Duration::from_millis(600))
        .is_err());
}

/// Turned red by a publisher whose drop leaves its thread publishing.
#[test]
fn a_dropped_publisher_publishes_no_more() {
    let session = open_peer();
    let config = config();
    let heard = session
        .declare_subscriber(digest_subscribe_keyexpr(&config))
        .wait()
        .expect("the session subscribes");
    let state = storage_holding(&[("demo/a", b"1")], &session_zid(&session));
    let publisher =
        DigestPublisher::spawn(&session, Arc::clone(&state), config).expect("it publishes");
    heard
        .recv_timeout(Duration::from_secs(10))
        .expect("the subscriber is open")
        .expect("a digest within ten seconds");
    drop(publisher);
    std::thread::sleep(Duration::from_millis(100));
    while heard.try_recv().expect("the subscriber is open").is_some() {}
    // Three intervals, in which a running publisher puts at least twice.
    std::thread::sleep(Duration::from_millis(900));
    assert!(heard.try_recv().expect("the subscriber is open").is_none());
}
