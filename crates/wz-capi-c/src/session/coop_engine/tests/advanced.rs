// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The advanced publisher and subscriber through the doors, on sessions of this library that meet in
//! the simulated world (`crate::sim_world`): the cache's answers and the live samples are read once
//! the world rests, and a period passes in the world's time.

use super::matching::{listening, undeclare_listener};
use super::pair::{across, listens, on_key, undeclare_subscriber, LISTENERS};
#[cfg(feature = "local-subscriber")]
use super::pair::{met, subscriber_of};
#[cfg(feature = "router-node")]
use super::pair::{two_clients_of, SOUTH_OF_CLIENTS};
use super::*;
use crate::sim_world::World;

/// The key the advanced publishers and subscribers here are declared on.
const ON: &str = "wz/coop/advanced";

/// A query callback that counts the queries it is handed and answers none.
#[cfg(all(feature = "queryable", feature = "time-base"))]
unsafe extern "C" fn count_query(
    _query: *mut crate::abi::z_loaned_query_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked `Heard` of the test's.
    unsafe {
        (*(context as *const Heard))
            .samples
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// An advanced subscriber given a period asks the source it met again each period on this
/// engine: once its live sample names the publisher, the gets on the publisher's recovery key
/// keep coming, which a queryable of the peer beside the publisher's cache counts. The build
/// chooses how the jobs are run (`advanced-periodic-at-declare`: one job from the declaration,
/// else one for each source), and either asks each period. Turned red by a job the engine does
/// not run, or a subscriber whose declaration starts none.
#[cfg(all(feature = "queryable", feature = "time-base"))]
#[test]
fn an_advanced_subscriber_asks_the_source_it_met_each_period() {
    use crate::abi::{
        z_moved_closure_query_t, z_moved_closure_sample_t, z_moved_queryable_t,
        z_owned_closure_query_t, z_owned_closure_sample_t, z_owned_queryable_t, z_view_keyexpr_t,
    };
    use crate::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_options_default,
        ze_advanced_publisher_options_t, ze_advanced_publisher_put,
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_declare_advanced_publisher, ze_declare_advanced_subscriber,
        ze_moved_advanced_publisher_t, ze_moved_advanced_subscriber_t,
        ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use std::sync::atomic::Ordering::SeqCst;

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let live: &'static Lengths = Box::leak(Box::default());
    let asked: &'static Heard = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ],
            "the peer listens",
        );
        let client = world.opened(
            &[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ],
            "the client reaches the peer",
        );
        world.turns_to_rest();
        let key = CString::new("wz/coop/periodic").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let recovery = CString::new("wz/coop/periodic/@adv/**").unwrap();
        let mut recovery_view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut recovery_view, recovery.as_ptr()),
            Z_OK
        );

        let mut on_query: z_owned_closure_query_t = std::mem::zeroed();
        crate::query::z_closure_query(
            &mut on_query,
            Some(count_query),
            None,
            (asked as *const Heard).cast_mut().cast(),
        );
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            crate::query::z_declare_queryable(
                z_session_loan(&*peer),
                &mut queryable,
                z_view_keyexpr_loan(&recovery_view),
                (&mut on_query as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );

        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        options.sample_miss_detection.is_enabled = true;
        let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_publisher(z_session_loan(&*peer), &mut publisher, ke, &mut options),
            Z_OK
        );

        let mut sub_options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut sub_options);
        sub_options.recovery.is_enabled = true;
        sub_options.recovery.last_sample_miss_detection.is_enabled = true;
        sub_options
            .recovery
            .last_sample_miss_detection
            .periodic_queries_period_ms = 50;
        let mut closure = length_closure(live);
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_subscriber(
                z_session_loan(&*client),
                &mut subscriber,
                ke,
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                &mut sub_options,
            ),
            Z_OK,
            "a subscriber with periodic queries declares on this engine"
        );

        let loaned = ze_advanced_publisher_loan(&publisher);
        world.turns_to_rest();
        let mut payload = payload_of(2);
        assert_eq!(
            ze_advanced_publisher_put(
                loaned,
                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                    .cast::<crate::abi::z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            live.0.lock().unwrap().len(),
            1,
            "a live sample names the publisher to the subscriber"
        );
        let met = asked.samples.load(SeqCst);
        world.run_ms(4 * 50);
        assert!(
            (met + 3..=met + 5).contains(&asked.samples.load(SeqCst)),
            "the source it met is asked again each period: {} after {met}",
            asked.samples.load(SeqCst)
        );

        assert_eq!(
            ze_undeclare_advanced_subscriber(
                (&mut subscriber as *mut ze_owned_advanced_subscriber_t)
                    .cast::<ze_moved_advanced_subscriber_t>()
            ),
            Z_OK
        );
        assert_eq!(
            ze_undeclare_advanced_publisher(
                (&mut publisher as *mut ze_owned_advanced_publisher_t)
                    .cast::<ze_moved_advanced_publisher_t>()
            ),
            Z_OK
        );
        assert_eq!(
            crate::query::z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );
        world.end([client, peer]);
    }
}

/// An advanced publisher of [`ON`] on `session` with a cache of ten samples, that numbers what it
/// puts and states its token.
fn cached_publisher(session: &z_owned_session_t) -> crate::advanced::ze_owned_advanced_publisher_t {
    publisher_stating(session, |options| {
        options.cache.is_enabled = true;
        options.cache.max_samples = 10;
        options.sample_miss_detection.is_enabled = true;
        options.publisher_detection = true;
    })
}

/// An advanced publisher of [`ON`] on `session` with what `state` states over the defaults.
fn publisher_stating(
    session: &z_owned_session_t,
    state: impl FnOnce(&mut crate::advanced::ze_advanced_publisher_options_t),
) -> crate::advanced::ze_owned_advanced_publisher_t {
    use crate::advanced::{
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_declare_advanced_publisher, ze_owned_advanced_publisher_t,
    };
    on_key(ON, |ke| {
        // SAFETY: the options and the publisher are locals; the session and the key stand for the
        // call.
        unsafe {
            let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
            ze_advanced_publisher_options_default(&mut options);
            state(&mut options);
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    ke,
                    &mut options
                ),
                Z_OK,
                "a cache with miss detection declares on a session that does not stamp"
            );
            publisher
        }
    })
}

/// A put of `len` bytes by `publisher`.
fn put(publisher: &crate::advanced::ze_owned_advanced_publisher_t, len: usize) {
    assert_eq!(put_answer(publisher, len), Z_OK);
}

/// What a put of `len` bytes by `publisher` answers.
fn put_answer(
    publisher: &crate::advanced::ze_owned_advanced_publisher_t,
    len: usize,
) -> crate::result::ZResult {
    let mut payload = payload_of(len);
    // SAFETY: the publisher is live; the payload is a local moved in.
    unsafe {
        crate::advanced::ze_advanced_publisher_put(
            crate::advanced::ze_advanced_publisher_loan(publisher),
            (&mut payload as *mut crate::abi::z_owned_bytes_t)
                .cast::<crate::abi::z_moved_bytes_t>(),
            std::ptr::null_mut(),
        )
    }
}

/// What a client answers once its one link is lost, to a put and a delete of its advanced
/// publisher, is what `send-without-link` says, as it answers its own (`tests::puts`'
/// `a_write_after_the_one_link_was_lost_is_answered_as_the_session_states`): success under
/// `accept`, the value this ABI opens at, and a failed write under `refuse`. Once the session is
/// closed the put names it and the delete is refused, as zenoh-c answers the two
/// (`zenoh-c/src/advanced_publisher.rs` @
/// `Err(e) if e.downcast_ref::<SessionClosedError>().is_some() => result::Z_ESESSION_CLOSED,`).
/// CONTROL: over the link each is answered as sent under either. Turned red by a refusal of the
/// engine's that the advanced publisher answers as sent.
#[cfg(feature = "time-base")]
#[test]
fn an_advanced_publishers_sample_not_sent_is_answered_as_the_session_states() {
    use wz_session_core::policy::{Original, SendWithoutLink};

    let endpoint = || format!("[\"{}\"]", World::locator(0));
    let stated = [
        (None, true),
        (
            Some(SendWithoutLink::Accept),
            SendWithoutLink::MAY_ACCEPT_UNLINKED,
        ),
        (
            Some(SendWithoutLink::Refuse),
            SendWithoutLink::MAY_REFUSE_UNLINKED,
        ),
    ];
    for (unsent, _) in stated.into_iter().filter(|(_, built)| *built) {
        // A session that states none runs under this ABI's own value.
        let runs = unsent.unwrap_or(SendWithoutLink::of_original(Original::ZenohC));
        let told = match runs {
            SendWithoutLink::Accept => Z_OK,
            SendWithoutLink::Refuse => crate::result::Z_EGENERIC,
        };
        let world = World::new();
        let hub = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint()),
            ],
            "the hub listens",
        );
        let mut entries = vec![
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", endpoint()),
        ];
        entries.extend(unsent.map(|unsent| {
            (
                "zext/policies/send-without-link",
                format!("\"{}\"", unsent.id()),
            )
        }));
        let mut client = world.opened(&entries, "the client dials the hub");
        world.turns_to_rest();
        let publisher = publisher_stating(&client, |_| {});
        world.turns_to_rest();
        let writes = || {
            // SAFETY: the publisher stands for the call.
            let deleted = unsafe {
                crate::advanced::ze_advanced_publisher_delete(
                    crate::advanced::ze_advanced_publisher_loan(&publisher),
                    std::ptr::null_mut(),
                )
            };
            [put_answer(&publisher, 1), deleted]
        };
        assert_eq!(writes(), [Z_OK; 2], "CONTROL: {unsent:?}");
        world.turns_to_rest();
        world.let_go([hub]);
        world.turns_to_rest();
        assert_eq!(world.streams().1, 0, "CONTROL: the link is lost");
        assert_eq!(writes(), [told; 2], "{unsent:?}");
        assert_eq!(world.close(&mut client), Z_OK);
        assert_eq!(
            writes(),
            [crate::result::Z_ESESSION_CLOSED, crate::result::Z_EGENERIC],
            "{unsent:?}: a closed session"
        );
        undeclare_advanced(publisher);
        world.end([client]);
    }
}

fn undeclare_advanced(mut publisher: crate::advanced::ze_owned_advanced_publisher_t) {
    // SAFETY: a publisher the test declared, moved in.
    let undeclared = unsafe {
        crate::advanced::ze_undeclare_advanced_publisher(
            (&mut publisher as *mut crate::advanced::ze_owned_advanced_publisher_t)
                .cast::<crate::advanced::ze_moved_advanced_publisher_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

fn undeclare_advanced_subscriber(mut subscriber: crate::advanced::ze_owned_advanced_subscriber_t) {
    // SAFETY: a subscriber the test declared, moved in.
    let undeclared = unsafe {
        crate::advanced::ze_undeclare_advanced_subscriber(
            (&mut subscriber as *mut crate::advanced::ze_owned_advanced_subscriber_t)
                .cast::<crate::advanced::ze_moved_advanced_subscriber_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

/// An advanced subscriber of [`ON`] on a session, that asks for the history: the lengths of what
/// it is handed, and how many publishers it detected.
struct Late {
    subscriber: crate::advanced::ze_owned_advanced_subscriber_t,
    detector: crate::abi::z_owned_subscriber_t,
    handed: &'static Lengths,
    detected: &'static Heard,
}

impl Late {
    fn on(session: &z_owned_session_t) -> Self {
        use crate::abi::{
            z_moved_closure_sample_t, z_owned_closure_sample_t, z_owned_subscriber_t,
        };
        use crate::advanced::{
            ze_advanced_subscriber_detect_publishers, ze_advanced_subscriber_loan,
            ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
            ze_declare_advanced_subscriber, ze_owned_advanced_subscriber_t,
        };
        let handed: &'static Lengths = Box::leak(Box::default());
        let detected: &'static Heard = Box::leak(Box::default());
        // SAFETY: the options, the closures and the handles are locals; the session and the key
        // stand for the calls, and the closures' contexts are 'static.
        unsafe {
            let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut options);
            options.history.is_enabled = true;
            let mut closure = length_closure(handed);
            let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
            assert_eq!(
                on_key(ON, |ke| ze_declare_advanced_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    &mut options,
                )),
                Z_OK
            );
            let mut detection: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut detection,
                Some(hear),
                None,
                (detected as *const Heard).cast_mut().cast(),
            );
            let mut standing =
                crate::liveliness::z_liveliness_subscriber_options_t { history: true };
            let mut detector: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                ze_advanced_subscriber_detect_publishers(
                    ze_advanced_subscriber_loan(&subscriber),
                    &mut detector,
                    (&mut detection as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    &mut standing,
                ),
                Z_OK
            );
            Self {
                subscriber,
                detector,
                handed,
                detected,
            }
        }
    }

    fn handed(&self) -> Vec<usize> {
        self.handed.0.lock().unwrap().clone()
    }

    fn detected(&self) -> usize {
        self.detected
            .samples
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    fn undeclare(self) {
        undeclare_subscriber(self.detector);
        undeclare_advanced_subscriber(self.subscriber);
    }
}

/// An advanced publisher sends its puts and its deletes where the destination of its options
/// allows, and is matched by the subscribers there: those of its own session, of the session's
/// peers, or both. Turned red by a destination that is not read, or a matching that counts the
/// subscribers everywhere whatever it is.
#[cfg(feature = "local-subscriber")]
#[test]
fn an_advanced_publisher_sends_and_is_matched_where_its_options_allow() {
    use crate::publisher::{ZC_LOCALITY_ANY, ZC_LOCALITY_REMOTE, ZC_LOCALITY_SESSION_LOCAL};
    use std::sync::atomic::Ordering::SeqCst;

    for (destination, here, there) in [
        (ZC_LOCALITY_ANY, true, true),
        (ZC_LOCALITY_SESSION_LOCAL, true, false),
        (ZC_LOCALITY_REMOTE, false, true),
    ] {
        let (world, peer, client) = met(&[], &[]);
        let publisher = publisher_stating(&peer, |options| {
            options.publisher_options.allowed_destination = destination;
        });
        let matches = || {
            let mut status = crate::matching::z_matching_status_t { matching: false };
            // SAFETY: the publisher is live, and the status is a local.
            let read = unsafe {
                crate::matching::ze_advanced_publisher_get_matching_status(
                    crate::advanced::ze_advanced_publisher_loan(&publisher),
                    &mut status,
                )
            };
            assert_eq!(read, Z_OK);
            status.matching
        };
        let heard_here: &'static Heard = Box::leak(Box::default());
        let heard_there: &'static Heard = Box::leak(Box::default());

        let ours = subscriber_of(&peer, ON, heard_here);
        world.turns_to_rest();
        assert_eq!(matches(), here, "its own session's, to {destination}");
        let theirs = subscriber_of(&client, ON, heard_there);
        world.turns_to_rest();
        assert!(matches(), "both, to {destination}");

        put(&publisher, 3);
        // SAFETY: the publisher is live.
        let deleted = unsafe {
            crate::advanced::ze_advanced_publisher_delete(
                crate::advanced::ze_advanced_publisher_loan(&publisher),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(deleted, Z_OK);
        world.turns_to_rest();
        let told = |reached| if reached { 2 } else { 0 };
        assert_eq!(
            (
                heard_here.samples.load(SeqCst),
                heard_there.samples.load(SeqCst)
            ),
            (told(here), told(there)),
            "a put and a delete, to {destination}"
        );

        undeclare_subscriber(ours);
        world.turns_to_rest();
        assert_eq!(matches(), there, "the peer's, to {destination}");
        undeclare_subscriber(theirs);
        undeclare_advanced(publisher);
        world.end([client, peer]);
    }
}

/// An advanced subscriber is handed what comes from the origin its options allow, its own
/// session, the session's peers, or both, and one that names no origin of the enum is refused,
/// the gravestone left. Turned red by an origin that is not read.
#[cfg(feature = "local-subscriber")]
#[test]
fn an_advanced_subscriber_is_handed_what_its_allowed_origin_admits() {
    use crate::advanced::{
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_declare_advanced_subscriber, ze_owned_advanced_subscriber_t,
    };
    use crate::publisher::{
        zc_locality_t, ZC_LOCALITY_ANY, ZC_LOCALITY_REMOTE, ZC_LOCALITY_SESSION_LOCAL,
    };

    let from = |session: &z_owned_session_t, origin: zc_locality_t, handed: &'static Lengths| {
        on_key(ON, |ke| {
            // SAFETY: the options, the closure and the subscriber are locals; the session and the
            // key stand for the call, and the closure's context is 'static.
            unsafe {
                let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
                ze_advanced_subscriber_options_default(&mut options);
                options.subscriber_options.allowed_origin = origin;
                let mut closure = length_closure(handed);
                let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
                let answered = ze_declare_advanced_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&raw mut closure).cast(),
                    &mut options,
                );
                (answered, subscriber)
            }
        })
    };

    let cases: [(zc_locality_t, &[usize]); 3] = [
        (ZC_LOCALITY_ANY, &[1, 2]),
        (ZC_LOCALITY_SESSION_LOCAL, &[1]),
        (ZC_LOCALITY_REMOTE, &[2]),
    ];
    for (origin, admitted) in cases {
        let (world, peer, client) = met(&[], &[]);
        let handed: &'static Lengths = Box::leak(Box::default());
        let (answered, misnamed) = from(&peer, 9, handed);
        assert_eq!(answered, crate::result::Z_EINVAL);
        // SAFETY: a live local.
        let declared = unsafe { crate::advanced::ze_internal_advanced_subscriber_check(&misnamed) };
        assert!(!declared);

        let (answered, subscriber) = from(&peer, origin, handed);
        assert_eq!(answered, Z_OK);
        let ours = cached_publisher(&peer);
        let theirs = cached_publisher(&client);
        world.turns_to_rest();
        put(&ours, 1);
        world.turns_to_rest();
        put(&theirs, 2);
        world.turns_to_rest();
        assert_eq!(
            handed.0.lock().unwrap().as_slice(),
            admitted,
            "from {origin}"
        );

        undeclare_advanced(ours);
        undeclare_advanced(theirs);
        undeclare_advanced_subscriber(subscriber);
        world.end([client, peer]);
    }
}

/// Of two sessions that meet, whichever holds the advanced publisher: the samples it put before
/// the other's subscriber came are answered out of its cache by the subscriber's history get, in
/// order, and what it puts after, a delete with it, follows them live; the publisher matches the
/// subscriber, by its status and its listener, read off the write filter of the plain publisher it
/// sends through; the subscriber detects the publisher by its token; and the publisher's identity
/// is its session's. Turned red by a cache that answers nothing, a sample that is not numbered, a
/// matching read off nothing, or a token the publisher did not declare.
#[test]
fn an_advanced_publishers_cache_answers_a_late_subscriber_and_live_samples_follow() {
    across(|world, putting, asking| {
        let publisher = cached_publisher(putting);
        let loaned = || {
            // SAFETY: the publisher is live until the end of this run.
            unsafe { crate::advanced::ze_advanced_publisher_loan(&publisher) }
        };
        // SAFETY: the publisher and its session are live.
        let (named, session) = unsafe {
            (
                crate::advanced::ze_advanced_publisher_id(loaned()),
                crate::zid::z_info_zid(z_session_loan(putting)),
            )
        };
        assert_eq!(named.zid.id, session.id);
        for len in 1..=3 {
            put(&publisher, len);
        }
        let (listener, matched) = listening(|listener, closure| {
            // SAFETY: the publisher is live, and the two are the helper's locals.
            unsafe {
                crate::matching::ze_advanced_publisher_declare_matching_listener(
                    loaned(),
                    listener,
                    closure,
                )
            }
        });
        world.turns_to_rest();
        assert_eq!(matched(), 0, "nobody subscribes yet");

        let late = Late::on(asking);
        world.turns_to_rest();
        assert_eq!(late.handed(), [1, 2, 3], "the history");
        assert_eq!(late.detected(), 1, "the publisher's token");
        assert_eq!(matched(), 1, "the publisher's listener");
        let mut status = crate::matching::z_matching_status_t { matching: false };
        // SAFETY: the publisher is live, and the status is a local.
        let read = unsafe {
            crate::matching::ze_advanced_publisher_get_matching_status(loaned(), &mut status)
        };
        assert_eq!(read, Z_OK);
        assert!(status.matching, "the publisher's status");
        undeclare_listener(listener);

        put(&publisher, 4);
        // SAFETY: the publisher is live.
        let deleted = unsafe {
            crate::advanced::ze_advanced_publisher_delete(loaned(), std::ptr::null_mut())
        };
        assert_eq!(deleted, Z_OK);
        world.turns_to_rest();
        assert_eq!(late.handed(), [1, 2, 3, 4, 0], "live after it");

        late.undeclare();
        undeclare_advanced(publisher);
    });
}

/// A client's advanced publisher serves the peer that keeps it in its south and that peer's other
/// client alike: each is answered the history out of the first client's cache, the other client by
/// a query that crosses the peer, and handed what is put after. Turned red by a peer that routes no
/// query, or no sample, from one of its clients to the other.
#[cfg(feature = "router-node")]
#[test]
fn a_clients_advanced_publisher_serves_its_peer_and_the_peers_other_client() {
    let (world, node, [putting, other]) =
        two_clients_of(&[("gateway", SOUTH_OF_CLIENTS.to_owned())]);
    let publisher = cached_publisher(&putting);
    for len in 1..=3 {
        put(&publisher, len);
    }
    world.turns_to_rest();
    let late = [Late::on(&node), Late::on(&other)];
    world.turns_to_rest();
    put(&publisher, 4);
    world.turns_to_rest();
    for late in late {
        assert_eq!(late.handed(), [1, 2, 3, 4]);
        assert_eq!(late.detected(), 1);
        late.undeclare();
    }
    undeclare_advanced(publisher);
    world.end([other, putting, node]);
}

/// Two sessions opened alike number their first advanced publisher alike, as upstream takes an
/// entity's id from its runtime. Turned red by a counter every session of the process shares.
#[test]
fn an_advanced_publisher_takes_its_entity_id_from_its_own_session() {
    for &(which, gateway) in LISTENERS {
        let numbered = || {
            let world = World::new();
            let session = listens(&world, gateway);
            let publisher = cached_publisher(&session);
            // SAFETY: the publisher is live.
            let id = unsafe {
                crate::entity::z_entity_global_id_eid(&crate::advanced::ze_advanced_publisher_id(
                    crate::advanced::ze_advanced_publisher_loan(&publisher),
                ))
            };
            undeclare_advanced(publisher);
            world.end([session]);
            id
        };
        let id = numbered();
        assert_ne!(id, 0, "{which}");
        assert_eq!(numbered(), id, "{which}");
    }
}

/// An advanced publisher is refused before anything is declared, the gravestone left: on no
/// session (`Z_ENULL`), with a heartbeat of no period or of no named mode (`Z_EINVAL`), with a
/// cache of no samples (`Z_EGENERIC`, as upstream's), and with a cache that orders by time on a
/// session whose role does not stamp (`Z_EGENERIC`, as upstream's publisher on a node with no
/// clock); the same cache on a session that stamps is declared.
/// Turned red by a refusal that declares, or a clock read off anything but the session's.
#[cfg(feature = "timestamping")]
#[test]
fn an_advanced_publisher_is_refused_where_its_options_or_its_session_refuse_it() {
    use crate::abi::z_view_keyexpr_t;
    use crate::advanced::{
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_declare_advanced_publisher, ze_internal_advanced_publisher_check,
        ze_moved_advanced_publisher_t, ze_owned_advanced_publisher_t,
        ze_undeclare_advanced_publisher, ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    let key = CString::new("wz/coop/advanced/refused").unwrap();
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let declare = |session: *const crate::abi::z_loaned_session_t,
                       options: &mut ze_advanced_publisher_options_t| {
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            let code = ze_declare_advanced_publisher(session, &mut publisher, ke, options);
            let declared = ze_internal_advanced_publisher_check(&publisher);
            if declared {
                assert_eq!(
                    ze_undeclare_advanced_publisher(
                        (&mut publisher as *mut ze_owned_advanced_publisher_t)
                            .cast::<ze_moved_advanced_publisher_t>()
                    ),
                    Z_OK
                );
            }
            (code, declared)
        };
        let mut plain: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut plain);
        assert_eq!(declare(std::ptr::null(), &mut plain), (Z_ENULL, false));

        let mut no_period: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut no_period);
        no_period.sample_miss_detection.is_enabled = true;
        no_period.sample_miss_detection.heartbeat_mode =
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC;
        no_period.sample_miss_detection.heartbeat_period_ms = 0;
        let mut no_mode: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut no_mode);
        no_mode.sample_miss_detection.is_enabled = true;
        no_mode.sample_miss_detection.heartbeat_mode = 3;
        no_mode.sample_miss_detection.heartbeat_period_ms = 7;
        let mut by_time: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut by_time);
        by_time.cache.is_enabled = true;
        let mut of_none: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut of_none);
        of_none.cache.is_enabled = true;
        of_none.cache.max_samples = 0;

        for (stamps, cached) in [(false, crate::result::Z_EGENERIC), (true, Z_OK)] {
            let world = World::new();
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ];
            if stamps {
                entries.push(("timestamping", "{ enabled: { peer: true } }".to_owned()));
            }
            let session = world.opened(&entries, "the peer opens");
            let loaned = z_session_loan(&*session);
            assert_eq!(
                declare(loaned, &mut no_period),
                (crate::result::Z_EINVAL, false),
                "a heartbeat of no period, stamping {stamps}"
            );
            assert_eq!(
                declare(loaned, &mut no_mode),
                (crate::result::Z_EINVAL, false),
                "a heartbeat of no named mode, stamping {stamps}"
            );
            assert_eq!(
                declare(loaned, &mut of_none),
                (crate::result::Z_EGENERIC, false),
                "a cache of no samples, stamping {stamps}"
            );
            assert_eq!(
                declare(loaned, &mut by_time),
                (cached, cached == Z_OK),
                "a cache ordered by time, stamping {stamps}"
            );
            assert_eq!(declare(loaned, &mut plain), (Z_OK, true));
            world.end([session]);
        }
    }
}
