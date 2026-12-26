// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use std::cell::{Cell, RefCell};

use wz_host_test_support::seeds::each_seed;
use wz_session_core::sample::TimestampHint;
use wz_session_core::session_zid::SessionZid;
use wz_storage::replica_exchange::digest_keyexpr;
use wz_storage::storage_backend::MemoryStorage;
use wz_storage::storage_replication::{wire, zid_to_zenoh_hex};
use zenoh::test_support::World;

use super::*;
use crate::tests::{open_peer, world};

/// The interval of [`config`], in milliseconds.
const INTERVAL_MS: u64 = 300;

/// How many sleeps a publisher makes until it put its first digest: to the interval's boundary, for
/// the propagation and for the jitter.
pub(crate) const SLEEPS_TO_A_DIGEST: usize = 3;

/// A cadence whose sleeps pass at once, on a clock that moves by them, until so many passed; the
/// next finds the publisher dropped.
pub(crate) struct Passing {
    left: Cell<usize>,
    now_ms: Cell<u64>,
    /// How long each sleep that passed was.
    slept_ms: RefCell<Vec<u64>>,
}

impl Passing {
    pub(crate) fn sleeps(count: usize) -> Self {
        Self {
            left: Cell::new(count),
            now_ms: Cell::new(0),
            slept_ms: RefCell::new(Vec::new()),
        }
    }
}

impl Cadence for Passing {
    fn sleep(&self, ms: u64) -> bool {
        let Some(left) = self.left.get().checked_sub(1) else {
            return false;
        };
        self.left.set(left);
        self.now_ms.set(self.now_ms.get() + ms);
        self.slept_ms.borrow_mut().push(ms);
        true
    }

    fn now_ns(&self) -> u64 {
        self.now_ms.get() * 1_000_000
    }
}

/// Publish the digest of `state` on `session` once, as the publisher's first cycle does.
pub(crate) fn publish_once(
    session: &Session,
    state: &SharedState<MemoryStorage>,
    config: &ReplicationConfig,
) {
    let cadence = Passing::sleeps(SLEEPS_TO_A_DIGEST);
    publish_cycles(session, &Arc::downgrade(state), config, &cadence);
}

/// A replication of `demo/**` whose digest is published every [`INTERVAL_MS`].
pub(crate) fn config() -> ReplicationConfig {
    ReplicationConfig::new("demo/**", None, INTERVAL_MS, 3, 6, 30, 20)
}

/// A storage holding `entries`, each stamped by `zid` long before any interval a digest names one
/// by one, so that what a digest says of them is the same whenever it is read.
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
                TimestampHint::new(10u64 << 32, zid.as_slice()).expect("a zid is an id"),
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
    let session = open_peer(&world());
    assert_eq!(
        zid_to_zenoh_hex(session_zid(&session).as_slice()),
        session.zid().to_string()
    );
}

/// Turned red by a publisher that puts nothing, or puts on a key other than this replica's digest
/// key, or puts a payload that is no digest of the configuration.
#[test]
fn a_publisher_puts_its_digest_where_a_peer_hears_it() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [a, b] = world.two_peers(["", ""]);
        let config = config();
        let heard = b
            .declare_subscriber(digest_subscribe_keyexpr(&config))
            .wait()
            .expect("b subscribes");
        world.turns_to_rest();
        let state = storage_holding(&[("demo/a", b"1")], &session_zid(&a));
        publish_once(&a, &state, &config);
        world.turns_to_rest();
        let sample = heard
            .try_recv()
            .expect("the subscriber is open")
            .expect("a digest");
        assert_eq!(
            sample.key_expr().as_str(),
            digest_keyexpr(&config, session_zid(&a).as_slice())
        );
        let digest = wire::decode(&sample.payload().to_bytes()).expect("the payload is a digest");
        assert_eq!(digest.configuration_fingerprint(), config.fingerprint());
    });
}

/// The zids of the peers a subscriber of `session` over `state` diverged from, as they come.
fn divergences_of(
    session: &Session,
    state: &SharedState<MemoryStorage>,
    config: &ReplicationConfig,
) -> (DigestSubscriber, Arc<Mutex<Vec<String>>>) {
    let diverged = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&diverged);
    let subscriber = DigestSubscriber::declare(
        session,
        Arc::clone(state),
        config.clone(),
        move |peer, _| {
            told.lock().expect("no panic").push(peer.to_string());
        },
    )
    .expect("the session subscribes");
    (subscriber, diverged)
}

/// Turned red by a subscriber that does not compare a peer's digest with its storage, or reports
/// the divergence under another name than the peer's zid.
#[test]
fn a_subscriber_reports_the_peer_it_diverges_from() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [a, b] = world.two_peers(["", ""]);
        let config = config();
        let state_b = storage_holding(&[], &session_zid(&b));
        let (_subscriber, diverged) = divergences_of(&b, &state_b, &config);
        world.turns_to_rest();
        let state_a = storage_holding(&[("demo/a", b"1")], &session_zid(&a));
        publish_once(&a, &state_a, &config);
        world.turns_to_rest();
        assert_eq!(
            *diverged.lock().expect("no panic"),
            [zid_to_zenoh_hex(session_zid(&a).as_slice())]
        );
    });
}

/// Turned red by a subscriber that hears its own session's digest. The session's own subscriber
/// hearing it is the control: the digest was published, and reached the session.
#[test]
fn a_replica_does_not_compare_itself_with_itself() {
    let world = world();
    let session = open_peer(&world);
    let config = config();
    let heard = session
        .declare_subscriber(digest_subscribe_keyexpr(&config))
        .wait()
        .expect("the session subscribes");
    let empty = storage_holding(&[], &session_zid(&session));
    let (_subscriber, diverged) = divergences_of(&session, &empty, &config);
    let full = storage_holding(&[("demo/a", b"1")], &session_zid(&session));
    publish_once(&session, &full, &config);
    world.turns_to_rest();
    assert!(
        heard.try_recv().expect("the subscriber is open").is_some(),
        "CONTROL: the digest reached the session"
    );
    assert!(diverged.lock().expect("no panic").is_empty());
}

/// The wall clock places the first cycle alone; from there each waits the configured propagation
/// delay, then the next draw of this replica's jitter, then the rest of its interval. Turned red by
/// a cycle that leaves out the propagation delay, draws another replica's jitter or aligns again.
#[test]
fn a_cycle_waits_its_propagation_and_its_replicas_jitter() {
    let world = world();
    let session = open_peer(&world);
    let config = config();
    let state = storage_holding(&[], &session_zid(&session));
    let cadence = Passing::sleeps(1 + 3 * 3);
    publish_cycles(&session, &Arc::downgrade(&state), &config, &cadence);

    let propagation = config.propagation_delay_ms();
    let mut draws = JitterSequence::for_replica(session_zid(&session).as_slice());
    let jitters = [(); 3].map(|()| config.publication_delay_ms(draws.next_draw()));
    assert!(
        propagation > 0 && jitters[0] != jitters[1],
        "CONTROL: a wait left out or drawn twice shows: {propagation}, {jitters:?}"
    );
    let cycles = jitters.map(|jitter| [propagation, jitter, INTERVAL_MS - propagation - jitter]);
    let slept = cadence.slept_ms.borrow();
    assert!(slept[0] <= INTERVAL_MS, "to the next boundary: {slept:?}");
    assert_eq!(slept[1..], *cycles.as_flattened());
}

/// A publisher dropped in any of its sleeps puts no more, its sleeps of a cycle are the interval
/// together, and it ends with its storage. Turned red by a sleep whose end the cycles do not heed,
/// by one of a cycle's lengths left out of the sleep that closes it, or by a publisher that holds
/// its storage.
#[test]
fn a_dropped_publisher_publishes_no_more() {
    let world = world();
    let session = open_peer(&world);
    let config = config();
    let heard = session
        .declare_subscriber(digest_subscribe_keyexpr(&config))
        .wait()
        .expect("the session subscribes");
    let state = storage_holding(&[("demo/a", b"1")], &session_zid(&session));
    let storage = Arc::downgrade(&state);
    let digests_heard = || {
        world.turns_to_rest();
        let mut count = 0;
        while heard.try_recv().expect("the subscriber is open").is_some() {
            count += 1;
        }
        count
    };
    // The propagation, the jitter and what is left of the interval, after the first alignment.
    for (sleeps, digests) in [0, 0, 0, 1, 1, 1, 2, 2].into_iter().enumerate() {
        let cadence = Passing::sleeps(sleeps);
        publish_cycles(&session, &storage, &config, &cadence);
        assert_eq!(digests_heard(), digests, "after {sleeps} sleeps");
        let slept = cadence.slept_ms.borrow();
        assert_eq!(slept.len(), sleeps);
        for cycle in slept.get(1..).unwrap_or_default().as_chunks::<3>().0 {
            assert_eq!(cycle.iter().sum::<u64>(), INTERVAL_MS, "{slept:?}");
        }
    }

    drop(state);
    let cadence = Passing::sleeps(usize::MAX);
    publish_cycles(&session, &storage, &config, &cadence);
    assert_eq!(digests_heard(), 0, "nothing is left to publish");
}
