// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program declares in the background, by every door that hands no handle back, on a session
//! of this library that stands alone in the simulated world (`crate::sim_world`): its session ends
//! it, or the entity it was declared on, and nothing of it keeps either.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use super::pair::{on_key, publisher_of, undeclare_publisher};
use super::*;
use crate::sim_world::{Node, World};

const KEY: &str = "wz/coop/background";

/// The context of one closure: how often its `drop(context)` ran.
fn drops() -> &'static AtomicUsize {
    Box::leak(Box::default())
}

unsafe extern "C" fn dropped(context: *mut c_void) {
    // SAFETY: a context of [`drops`].
    unsafe { &*context.cast_const().cast::<AtomicUsize>() }.fetch_add(1, SeqCst);
}

/// A closure made by its door, `$make`, whose drop `$drops` counts, moved into `$call`.
macro_rules! moved {
    ($make:path, $drops:expr, |$moved:ident| $call:expr) => {{
        let mut closure = std::mem::zeroed();
        $make(
            &mut closure,
            None,
            Some(dropped),
            std::ptr::from_ref::<AtomicUsize>($drops).cast_mut().cast(),
        );
        let $moved = std::ptr::from_mut(&mut closure).cast();
        $call
    }};
}

/// A door that declares on a session in the background a closure whose drop is counted.
type Door = unsafe fn(&z_owned_session_t, &'static AtomicUsize) -> ZResult;

unsafe fn subscriber(session: &z_owned_session_t, drops: &'static AtomicUsize) -> ZResult {
    // SAFETY: the closure is a local moved in; the session and the key stand for the call.
    on_key(KEY, |ke| unsafe {
        moved!(crate::sub::z_closure_sample, drops, |moved| {
            crate::sub::z_declare_background_subscriber(
                z_session_loan(session),
                ke,
                moved,
                std::ptr::null_mut(),
            )
        })
    })
}

#[cfg(feature = "queryable")]
unsafe fn queryable(session: &z_owned_session_t, drops: &'static AtomicUsize) -> ZResult {
    // SAFETY: as `subscriber`.
    on_key(KEY, |ke| unsafe {
        moved!(crate::query::z_closure_query, drops, |moved| {
            crate::query::z_declare_background_queryable(
                z_session_loan(session),
                ke,
                moved,
                std::ptr::null_mut(),
            )
        })
    })
}

#[cfg(feature = "liveliness")]
unsafe fn liveliness(session: &z_owned_session_t, drops: &'static AtomicUsize) -> ZResult {
    // SAFETY: as `subscriber`.
    on_key(KEY, |ke| unsafe {
        moved!(crate::sub::z_closure_sample, drops, |moved| {
            crate::liveliness::z_liveliness_declare_background_subscriber(
                z_session_loan(session),
                ke,
                moved,
                std::ptr::null_mut(),
            )
        })
    })
}

#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
unsafe fn link_events(session: &z_owned_session_t, drops: &'static AtomicUsize) -> ZResult {
    // SAFETY: as `subscriber`.
    unsafe {
        moved!(crate::events::z_closure_link_event, drops, |moved| {
            crate::events::z_declare_background_link_events_listener(
                z_session_loan(session),
                moved,
                std::ptr::null_mut(),
            )
        })
    }
}

#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
unsafe fn transport_events(session: &z_owned_session_t, drops: &'static AtomicUsize) -> ZResult {
    // SAFETY: as `subscriber`.
    unsafe {
        moved!(crate::events::z_closure_transport_event, drops, |moved| {
            crate::events::z_declare_background_transport_events_listener(
                z_session_loan(session),
                moved,
                std::ptr::null(),
            )
        })
    }
}

#[cfg(all(
    feature = "query",
    feature = "queryable",
    not(feature = "zenoh-c-no-unstable-api")
))]
unsafe fn querying(session: &z_owned_session_t, drops: &'static AtomicUsize) -> ZResult {
    // SAFETY: as `subscriber`.
    on_key(KEY, |ke| unsafe {
        moved!(crate::sub::z_closure_sample, drops, |moved| {
            crate::zenoh_ext::ze_declare_background_querying_subscriber(
                z_session_loan(session),
                ke,
                moved,
                std::ptr::null_mut(),
            )
        })
    })
}

#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
unsafe fn advanced(session: &z_owned_session_t, drops: &'static AtomicUsize) -> ZResult {
    // SAFETY: as `subscriber`.
    on_key(KEY, |ke| unsafe {
        moved!(crate::sub::z_closure_sample, drops, |moved| {
            crate::advanced::ze_declare_background_advanced_subscriber(
                z_session_loan(session),
                ke,
                moved,
                std::ptr::null_mut(),
            )
        })
    })
}

/// The detection of publishers, declared through an advanced subscriber that goes before it.
#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
unsafe fn detection(session: &z_owned_session_t, drops: &'static AtomicUsize) -> ZResult {
    use crate::advanced::*;
    let own = self::drops();
    // SAFETY: as `subscriber`; the advanced subscriber is a local, let go of once.
    on_key(KEY, |ke| unsafe {
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        let declared = moved!(crate::sub::z_closure_sample, own, |moved| {
            ze_declare_advanced_subscriber(
                z_session_loan(session),
                &mut subscriber,
                ke,
                moved,
                std::ptr::null_mut(),
            )
        });
        assert_eq!(declared, Z_OK);
        let code = moved!(crate::sub::z_closure_sample, drops, |moved| {
            ze_advanced_subscriber_detect_publishers_background(
                ze_advanced_subscriber_loan(&subscriber),
                moved,
                std::ptr::null_mut(),
            )
        });
        ze_advanced_subscriber_drop(std::ptr::from_mut(&mut subscriber).cast());
        assert_eq!(own.load(SeqCst), 1, "the advanced subscriber went");
        code
    })
}

/// Every door that declares on a session in the background a closure of the program's.
const DOORS: &[(&str, Door)] = &[
    ("a subscriber", subscriber),
    #[cfg(feature = "queryable")]
    ("a queryable", queryable),
    #[cfg(feature = "liveliness")]
    ("a liveliness subscriber", liveliness),
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    ("a link listener", link_events),
    #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
    ("a transport listener", transport_events),
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    ("a querying subscriber", querying),
    #[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
    ("an advanced subscriber", advanced),
    #[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
    ("a detection of publishers", detection),
];

/// What names the engine of `session` without keeping it.
fn reach(session: &z_owned_session_t) -> wz_capi_coop::EngineWeak<Engine> {
    // SAFETY: a live session of the test's.
    let handle = unsafe { crate::session::session_handle(z_session_loan(session)) }
        .expect("an open session");
    EngineHold::weak(&handle.engine())
}

/// Whether the last holder of the engine let go of it, which gives back what the session took.
fn gone(engine: &wz_capi_coop::EngineWeak<Engine>) -> bool {
    engine.hold().is_none()
}

/// A peer nobody dials whose clock stamps what it publishes, which a publication cache asks for.
fn stamping() -> (std::sync::Arc<World>, Node) {
    let world = World::new();
    let session = world.opened(
        &[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            #[cfg(feature = "timestamping")]
            ("timestamping", "{ enabled: { peer: true } }".to_owned()),
        ],
        "a peer nobody dials opens",
    );
    world.turns_to_rest();
    (world, session)
}

/// A declaration made in the background stands while its session does and goes with it: its closure
/// is dropped once, and the engine is let go of with everything it lay in. Turned red by a door whose
/// declaration keeps a count of the engine, which no program can give back, or retracts itself as
/// the door returns.
#[test]
fn a_background_declaration_ends_with_its_session() {
    let mut kept = Vec::new();
    for (name, declare) in DOORS {
        let (world, session) = stamping();
        let engine = reach(&session);
        let drops = drops();
        // SAFETY: the session is live, and the count is 'static.
        assert_eq!(unsafe { declare(&session, drops) }, Z_OK, "{name}");
        world.turns_to_rest();
        assert_eq!(
            drops.load(SeqCst),
            0,
            "{name} stands while its session does"
        );
        world.end([session]);
        assert_eq!(drops.load(SeqCst), 1, "{name}'s closure went, once");
        if !gone(&engine) {
            kept.push(*name);
        }
    }
    assert!(kept.is_empty(), "the session's engine is kept by {kept:?}");
}

/// As [`a_background_declaration_ends_with_its_session`], of a publication cache, which has no
/// closure of the program's: its subscriber and its queryable both go with the session.
#[cfg(all(
    feature = "timestamping",
    feature = "query",
    feature = "queryable",
    not(feature = "zenoh-c-no-unstable-api")
))]
#[test]
fn a_background_publication_cache_ends_with_its_session() {
    let (world, session) = stamping();
    let engine = reach(&session);
    let declared = on_key(KEY, |ke| {
        // SAFETY: the session and the key stand for the call; null options are the defaults.
        unsafe {
            crate::zenoh_ext::ze_declare_background_publication_cache(
                z_session_loan(&*session),
                ke,
                std::ptr::null_mut(),
            )
        }
    });
    assert_eq!(declared, Z_OK);
    world.turns_to_rest();
    world.end([session]);
    assert!(gone(&engine), "the cache keeps the session's engine");
}

/// The matching listeners declared in the background on one entity all stand until it goes, as
/// zenoh's do, which keeps the set of them with the entity
/// (`zenoh/src/api/publisher.rs` @ `let ids: Vec<Id> = zlock!(self.matching_listeners).drain().collect();`),
/// and go with it, once each, whichever plane the entity is of. Turned red by a second listener
/// that ends the first, or by one that outlives its entity.
#[test]
fn background_matching_listeners_end_with_their_entity() {
    let (world, session) = stamping();
    let engine = reach(&session);
    let stand = |declare: &dyn Fn(&'static AtomicUsize) -> ZResult, end: &dyn Fn(), name: &str| {
        let both = [drops(), drops()];
        for drops in both {
            assert_eq!(declare(drops), Z_OK, "{name}");
        }
        let read = || both.map(|drops| drops.load(SeqCst));
        assert_eq!(read(), [0, 0], "both stand beside their {name}");
        end();
        assert_eq!(read(), [1, 1], "and go with their {name}");
    };

    let publisher = publisher_of(&session, KEY);
    // SAFETY: the publisher is live until its end, which moves it in once; the closures are locals.
    unsafe {
        let loan = crate::publisher::z_publisher_loan(&publisher);
        stand(
            &|drops| {
                moved!(crate::matching::z_closure_matching_status, drops, |moved| {
                    crate::matching::z_publisher_declare_background_matching_listener(loan, moved)
                })
            },
            &|| undeclare_publisher(std::ptr::read(&publisher)),
            "publisher",
        );
    }

    // One that sends to its peers alone is answered by its own write filter, which the default's
    // is not: its listeners stand on that one.
    // SAFETY: as above, of options this frame wrote.
    unsafe {
        let mut options = std::mem::zeroed();
        crate::publisher::z_publisher_options_default(&mut options);
        options.allowed_destination = crate::publisher::ZC_LOCALITY_REMOTE;
        let publisher = super::pair::publisher_under(&session, KEY, &mut options);
        let loan = crate::publisher::z_publisher_loan(&publisher);
        stand(
            &|drops| {
                moved!(crate::matching::z_closure_matching_status, drops, |moved| {
                    crate::matching::z_publisher_declare_background_matching_listener(loan, moved)
                })
            },
            &|| undeclare_publisher(std::ptr::read(&publisher)),
            "publisher to its peers",
        );
    }

    #[cfg(all(feature = "query", feature = "queryable"))]
    {
        let querier = super::pair::querier_of(&session, KEY);
        // SAFETY: as above, of the querier.
        unsafe {
            let loan = crate::querier::z_querier_loan(&querier);
            stand(
                &|drops| {
                    moved!(crate::matching::z_closure_matching_status, drops, |moved| {
                        crate::querier::z_querier_declare_background_matching_listener(loan, moved)
                    })
                },
                &|| super::pair::undeclare_querier(std::ptr::read(&querier)),
                "querier",
            );
        }
    }

    #[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
    {
        use crate::advanced::*;
        // SAFETY: as above, of the advanced publisher; null options are the defaults.
        unsafe {
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            let declared = on_key(KEY, |ke| {
                ze_declare_advanced_publisher(
                    z_session_loan(&*session),
                    &mut publisher,
                    ke,
                    std::ptr::null_mut(),
                )
            });
            assert_eq!(declared, Z_OK);
            let loan = ze_advanced_publisher_loan(&publisher);
            stand(
                &|drops| {
                    moved!(crate::matching::z_closure_matching_status, drops, |moved| {
                        crate::matching::ze_advanced_publisher_declare_background_matching_listener(
                            loan, moved,
                        )
                    })
                },
                &|| {
                    let mut moved = std::ptr::read(&publisher);
                    ze_advanced_publisher_drop(std::ptr::from_mut(&mut moved).cast());
                },
                "advanced publisher",
            );
        }
    }
    world.end([session]);
    assert!(gone(&engine), "a listener keeps the session's engine");
}
