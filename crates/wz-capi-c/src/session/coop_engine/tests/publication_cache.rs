// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh-ext's publication cache and querying subscriber through the doors, on sessions of this
//! library that meet in the simulated world (`crate::sim_world`).

use super::*;

use crate::sim_world::World;
use crate::zenoh_ext::{ze_internal_publication_cache_check, ze_owned_publication_cache_t};

/// A peer that listens, whose clock stamps what it publishes where `stamps`.
fn peer(world: &std::sync::Arc<World>, stamps: bool) -> crate::sim_world::Node {
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
    ];
    if stamps {
        entries.push(("timestamping", "{ enabled: { peer: true } }".to_owned()));
    }
    world.opened(&entries, "the peer listens")
}

/// A publication cache of `key`, of history `history`, declared on `session`: the code the door
/// answered and the handle it wrote.
fn publication_cache(
    session: &z_owned_session_t,
    key: &str,
    history: usize,
) -> (ZResult, ze_owned_publication_cache_t) {
    use crate::zenoh_ext::{
        ze_declare_publication_cache, ze_publication_cache_options_default,
        ze_publication_cache_options_t,
    };
    super::pair::on_key(key, |ke| {
        // SAFETY: the options and the handle are locals; the session and the key stand for the call.
        unsafe {
            let mut options = std::mem::MaybeUninit::<ze_publication_cache_options_t>::uninit();
            ze_publication_cache_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            options.history = history;
            let mut cache: ze_owned_publication_cache_t = std::mem::zeroed();
            let code =
                ze_declare_publication_cache(z_session_loan(session), &mut cache, ke, &mut options);
            (code, cache)
        }
    })
}

#[cfg(feature = "timestamping")]
fn undeclare_cache(mut cache: ze_owned_publication_cache_t) {
    // SAFETY: a cache the test declared, moved in.
    let undeclared = unsafe {
        crate::zenoh_ext::ze_undeclare_publication_cache(
            (&mut cache as *mut ze_owned_publication_cache_t)
                .cast::<crate::zenoh_ext::ze_moved_publication_cache_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

/// A publication cache answers a query's `_time` range by the stamps of its samples, so on this
/// engine, as upstream's (`zenoh-ext/src/publication_cache.rs` @
/// `if conf.session.hlc().is_none() {`), a session whose clock stamps nothing is refused one,
/// `Z_EGENERIC`, the handle left a gravestone; a build without `timestamping` has no session that
/// stamps. The CONTROL, in a build with it, is a session told to stamp, whose cache is declared.
/// Turned red by a cache declared over a session that stamps nothing, or the engine's clock read as
/// stamping whatever the config says.
#[test]
fn a_publication_cache_is_refused_a_session_that_stamps_nothing() {
    let world = World::new();
    let silent = peer(&world, false);
    let (code, cache) = publication_cache(&silent, "wz/coop/ext/refused", 1);
    assert_eq!(code, crate::result::Z_EGENERIC);
    // SAFETY: the handle the door wrote.
    assert!(!unsafe { ze_internal_publication_cache_check(&cache) });
    world.end([silent]);

    #[cfg(feature = "timestamping")]
    {
        let world = World::new();
        let stamping = peer(&world, true);
        let (code, cache) = publication_cache(&stamping, "wz/coop/ext/declared", 1);
        assert_eq!(code, Z_OK, "CONTROL: a session that stamps holds a cache");
        // SAFETY: as above.
        assert!(unsafe { ze_internal_publication_cache_check(&cache) });
        undeclare_cache(cache);
        world.end([stamping]);
    }
}

/// zenoh-ext's two families over this engine, end to end: a peer that stamps keeps what it
/// publishes in a publication cache, and a client's querying subscriber is handed that history at
/// its declaration, merged by timestamp (`crate::fetching`), then the peer's live puts, and the
/// history again when `ze_querying_subscriber_get` asks for it, as upstream's
/// (`zenoh-ext/src/querying_subscriber.rs` @ `pub struct QueryingSubscriberBuilder`). Each sample is
/// told apart by its length. Turned red by a cache that keeps nothing of its own session's puts (a
/// session-local subscriber the engine does not deliver to), a reply that loses its stamp or order,
/// or a get the subscriber does not merge.
#[cfg(all(feature = "local-subscriber", feature = "timestamping"))]
#[test]
fn a_querying_subscriber_is_handed_a_peers_cached_history_then_its_puts() {
    use super::pair::{on_key, Sender, Via};
    use crate::abi::{z_moved_closure_sample_t, z_owned_closure_sample_t};
    use crate::zenoh_ext::{
        ze_declare_querying_subscriber, ze_moved_querying_subscriber_t,
        ze_owned_querying_subscriber_t, ze_querying_subscriber_get, ze_querying_subscriber_loan,
        ze_undeclare_querying_subscriber,
    };

    const KEY: &str = "wz/coop/ext/history";
    let lengths: &'static Lengths = Box::leak(Box::default());
    let handed = || core::mem::take(&mut *lengths.0.lock().unwrap());
    let world = World::new();
    let peer = peer(&world, true);
    let (code, cache) = publication_cache(&peer, KEY, 3);
    assert_eq!(code, Z_OK, "the peer holds a cache");
    let sender = Sender::new(&peer, Via::SessionPut, KEY);
    for len in [1, 2, 3] {
        sender.put(len);
    }
    let client = world.opened(
        &[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", format!("[\"{}\"]", World::locator(0))),
        ],
        "the client dials the peer",
    );
    world.turns_to_rest();
    let mut subscriber = on_key(KEY, |ke| {
        // SAFETY: the closure and the subscriber are locals handed on; the session and the key
        // stand for the call, and the closure's context is 'static.
        unsafe {
            let mut closure = length_closure(lengths);
            let mut subscriber: ze_owned_querying_subscriber_t = std::mem::zeroed();
            assert_eq!(
                ze_declare_querying_subscriber(
                    z_session_loan(&*client),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    });
    world.turns_to_rest();
    assert_eq!(
        handed(),
        [1, 2, 3],
        "the history in the order it was stamped"
    );
    sender.put(10);
    world.turns_to_rest();
    assert_eq!(handed(), [10], "the live put");

    // The cache holds its last three puts, all of them handed back by a query that consolidates
    // none (the default, `Z_CONSOLIDATION_MODE_AUTO`, is upstream's latest per key).
    on_key(KEY, |ke| {
        // SAFETY: the options are a local the default writes whole; the subscriber and the key
        // stand for the call.
        unsafe {
            let mut options = std::mem::MaybeUninit::<crate::get::z_get_options_t>::uninit();
            crate::get::z_get_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            options.consolidation = crate::get::z_query_consolidation_none();
            assert_eq!(
                ze_querying_subscriber_get(
                    ze_querying_subscriber_loan(&subscriber),
                    ke,
                    &mut options
                ),
                Z_OK
            );
        }
    });
    world.turns_to_rest();
    assert_eq!(handed(), [2, 3, 10], "the history asked again");

    // SAFETY: a subscriber the test declared, moved in.
    let undeclared = unsafe {
        ze_undeclare_querying_subscriber(
            (&mut subscriber as *mut ze_owned_querying_subscriber_t)
                .cast::<ze_moved_querying_subscriber_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
    sender.end();
    undeclare_cache(cache);
    world.end([client, peer]);
}
