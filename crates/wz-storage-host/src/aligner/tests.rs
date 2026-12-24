// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use std::time::Instant;

use wz_storage::replica_exchange::discovery_keyexpr;
use wz_storage::storage_backend::MemoryStorage;

use super::*;
use crate::replication::tests::{config, storage_holding};
use crate::replication::DigestPublisher;
use crate::tests::{open_peer, open_peer_pair};

/// The value `state` holds under `key`.
fn held(state: &SharedState<MemoryStorage>, key: &str) -> Option<Vec<u8>> {
    state
        .with(|st| st.get_newest(Some(key)))
        .expect("the memory backend reads")
        .map(|stored| stored.payload)
}

/// Turned red by any leg of the exchange that does not reach the next: the digest that is not
/// published or not read, the pull that is not started or not answered, the reply that does not
/// land in the storage.
#[test]
fn two_replicas_converge_through_the_digest_and_the_aligner() {
    let (a, b) = open_peer_pair();
    let config = config();
    let state_a = storage_holding(&[("demo/a", b"from a")], &session_zid(&a));
    let _answers =
        AlignerService::declare(&a, Arc::clone(&state_a), config.clone()).expect("a answers");
    let _publisher =
        DigestPublisher::spawn(&a, Arc::clone(&state_a), config.clone()).expect("a publishes");
    let state_b = storage_holding(&[], &session_zid(&b));
    let _aligner =
        DigestAligner::declare(&b, Arc::clone(&state_b), config.clone()).expect("b aligns");

    let deadline = Instant::now() + Duration::from_secs(20);
    while held(&state_b, "demo/a").as_deref() != Some(&b"from a"[..]) {
        assert!(Instant::now() < deadline, "b never pulled what a holds");
        std::thread::sleep(Duration::from_millis(25));
    }
    let hot_upper = config.classify(wall_clock_ntp64()).0;
    assert_eq!(
        state_a.with(|st| st.replication_digest(&config, hot_upper)),
        state_b.with(|st| st.replication_digest(&config, hot_upper))
    );
}

/// Turned red by a pull that does not follow a discovery to the replica it found, or does not
/// land every entry the replica answers with. The pull is repeated until the peer's aligner is
/// declared to the asking session; a pull lands nothing twice.
#[test]
fn a_discovery_pull_brings_everything_its_peer_holds() {
    let (a, b) = open_peer_pair();
    let config = config();
    let state_a = storage_holding(
        &[("demo/a", b"first"), ("demo/b/c", b"second")],
        &session_zid(&a),
    );
    let _answers =
        AlignerService::declare(&a, Arc::clone(&state_a), config.clone()).expect("a answers");
    let state_b = storage_holding(&[], &session_zid(&b));

    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        query_replica_aligner(
            &b,
            Arc::clone(&state_b),
            config.clone(),
            discovery_keyexpr(&config),
            AlignmentQuery::Discovery,
        )
        .expect("the host starts a thread")
        .join()
        .expect("the pull does not panic");
        if held(&state_b, "demo/a").is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "no pull reached a's aligner");
    }
    assert_eq!(held(&state_b, "demo/a").as_deref(), Some(&b"first"[..]));
    assert_eq!(held(&state_b, "demo/b/c").as_deref(), Some(&b"second"[..]));
}

/// Turned red by an aligner that answers its own session's queries. The discovery pull above,
/// across two sessions, is the control.
#[test]
fn an_aligner_answers_no_query_of_its_own_session() {
    let session = open_peer();
    let config = config();
    let state = storage_holding(&[("demo/a", b"1")], &session_zid(&session));
    let _answers = AlignerService::declare(&session, Arc::clone(&state), config.clone())
        .expect("the session answers");
    let empty = storage_holding(&[], &session_zid(&session));
    query_replica_aligner(
        &session,
        Arc::clone(&empty),
        config.clone(),
        discovery_keyexpr(&config),
        AlignmentQuery::Discovery,
    )
    .expect("the host starts a thread")
    .join()
    .expect("the pull does not panic");
    assert_eq!(held(&empty, "demo/a"), None);
}

/// Turned red by a queue that keeps two divergences of one peer, or loses another peer's.
#[test]
fn a_peer_that_diverges_again_is_pulled_once_by_its_latest() {
    let pending = Pending::default();
    pending.push("p", 1);
    pending.push("q", 2);
    pending.push("p", 3);
    assert_eq!(pending.next(), Some(("p".to_string(), 3)));
    assert_eq!(pending.next(), Some(("q".to_string(), 2)));
}

/// Turned red by a stop that does not end the wait, keeps what waited, or takes more.
#[cfg(feature = "model")]
#[test]
fn a_stopped_queue_hands_out_nothing() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // With nothing pushed before it, the stop alone ends the wait.
    for pushed in [false, true] {
        let taken = Arc::new(AtomicUsize::new(0));
        let refused = Arc::new(AtomicUsize::new(0));
        let (took, found_stopped) = (Arc::clone(&taken), Arc::clone(&refused));
        wz_host_sync::model::check(move || {
            let pending = Arc::new(Pending::default());
            let first = Arc::new(Mutex::new(None));
            let waiting = {
                let (pending, first) = (Arc::clone(&pending), Arc::clone(&first));
                PULL.spawn(move || *first.lock() = Some(pending.next()))
                    .expect("the host starts a thread")
            };
            if pushed {
                pending.push("p", 1);
            }
            pending.stop();
            pending.push("q", 2);
            waiting.join().expect("the waiter does not panic");
            // The waiter took the first divergence before the stop, or found the queue stopped.
            match first.lock().take().expect("the wait ended") {
                Some(item) => {
                    assert_eq!((pushed, item), (true, ("p".to_string(), 1)));
                    took.fetch_add(1, Ordering::Relaxed);
                }
                None => {
                    found_stopped.fetch_add(1, Ordering::Relaxed);
                }
            }
            assert!(pending.stopped());
            assert_eq!(pending.next(), None);
        });
        assert_eq!(taken.load(Ordering::Relaxed) > 0, pushed);
        assert!(refused.load(Ordering::Relaxed) > 0);
    }
}

/// A dropped puller ends its thread, whether it waits for a divergence, has one to take or has not
/// begun. Turned red by a drop that leaves the thread waiting: the search finds a run in which
/// every thread left sleeps.
#[cfg(feature = "model")]
#[test]
fn a_dropped_puller_ends_its_thread() {
    for pushed in [false, true] {
        wz_host_sync::model::check(move || {
            let pending = Arc::new(Pending::default());
            let waiting = Arc::clone(&pending);
            let puller = Puller::spawn(
                Arc::clone(&pending),
                move || {
                    while waiting.next().is_some() {}
                },
            )
            .expect("the host starts a thread");
            if pushed {
                pending.push("p", 1);
            }
            drop(puller);
        });
    }
}

/// Turned red by a mode that maps onto another.
#[test]
fn each_consolidation_is_the_apis_of_the_same_name() {
    assert_eq!(
        consolidation_of(ConsolidationMode::None),
        zenoh::query::ConsolidationMode::None
    );
    assert_eq!(
        consolidation_of(ConsolidationMode::Monotonic),
        zenoh::query::ConsolidationMode::Monotonic
    );
    assert_eq!(
        consolidation_of(ConsolidationMode::Latest),
        zenoh::query::ConsolidationMode::Latest
    );
}
