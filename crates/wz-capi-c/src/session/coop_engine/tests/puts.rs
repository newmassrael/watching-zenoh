// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session publishes through the doors and who hears it: puts and publishers, by a key's
//! text and by its declaration, between sessions of this library that meet in the simulated world
//! (`crate::sim_world`). A put is sent once the world rests, so every declaration it depends on has
//! arrived, and counted once the world rests again: each subscriber is handed exactly the samples the
//! test names, with no wait on a clock.

use super::pair::{
    across, on_key, publisher_of, subscriber_of, undeclare_publisher, undeclare_subscriber, Sender,
    BOTH_PATHS,
};
use super::*;
use crate::sim_world::World;
use std::sync::atomic::Ordering::SeqCst;

/// A publisher of `key` on `session`, with the options of its declaration.
unsafe fn publisher_on(
    session: &z_owned_session_t,
    key: *const crate::abi::z_loaned_keyexpr_t,
    options: *mut crate::publisher::z_publisher_options_t,
) -> crate::abi::z_owned_publisher_t {
    // SAFETY: the publisher is a local handed on; the session, the key and the options are the
    // caller's, live for the call.
    unsafe {
        let mut publisher: crate::abi::z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            crate::publisher::z_declare_publisher(
                z_session_loan(session),
                &mut publisher,
                key,
                options,
            ),
            Z_OK
        );
        publisher
    }
}

/// Whether `publisher`'s row keeps the plain way a put of it that brings nothing of its own
/// goes, once such a put was sent.
unsafe fn goes_plain(publisher: &crate::abi::z_owned_publisher_t) -> bool {
    // SAFETY: the publisher is the caller's, live for the call.
    let held = unsafe {
        crate::publisher::publisher_handle(crate::publisher::z_publisher_loan(publisher))
    };
    let state = held.expect("a declared publisher");
    let mut payload = payload_of(1);
    // SAFETY: the publisher is the caller's, live for the call; the payload is a local moved in.
    let put = unsafe {
        crate::publisher::z_publisher_put(
            crate::publisher::z_publisher_loan(publisher),
            (&mut payload as *mut crate::abi::z_owned_bytes_t)
                .cast::<crate::abi::z_moved_bytes_t>(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(put, Z_OK, "a put to no one is sent");
    state.keeps_plain()
}

/// A hub that listens and two leaves that each dial it and nothing else, the hub's config stating
/// `hub` besides; one leaf listens too, unless not `dialable`, and subscribes to `key`, the other
/// listens nowhere and puts on `key`. The hub forwards nothing between its peers, so the put arrives
/// only over a link the leaves have to each other, which the putting leaf dials once the hub's
/// gossip told it where the other is. How many dials the three made, of a locator somebody listens on or not, and how many
/// samples arrived of the one put.
#[cfg(all(feature = "gossip", feature = "time-base"))]
fn leaves_meet(key: &str, hub: &[(&str, String)], dialable: bool) -> (usize, usize) {
    use crate::abi::{z_moved_bytes_t, z_moved_subscriber_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    let world = World::new();
    let at = |n: u16| format!("[\"{}\"]", World::locator(n));
    let node = |listen: String, connect: Option<String>| {
        let mut entries = vec![
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", listen),
        ];
        entries.extend(connect.map(|connect| ("connect/endpoints", connect)));
        entries
    };
    let heard: &'static Heard = Box::leak(Box::default());
    let mut hub_entries = node(at(0), None);
    hub_entries.extend(hub.iter().cloned());
    let hub = world.opened(&hub_entries, "the hub listens");
    let listens = if dialable { at(1) } else { "[]".to_owned() };
    let listening = world.opened(
        &node(listens, Some(at(0))),
        "the subscribing leaf dials the hub",
    );
    let silent = world.opened(
        &node("[]".to_owned(), Some(at(0))),
        "the leaf that listens nowhere dials the hub",
    );
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let key = CString::new(key).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let mut subscriber = subscribe(&listening, ke, heard);
        // Past every delay a session gives its gossip and its dial of a node it was told of.
        world.run_ms(3_000);
        let mut payload = payload_of(3);
        assert_eq!(
            crate::put::z_put(
                z_session_loan(&*silent),
                ke,
                (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                    .cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
    }
    let met = (
        world.dials_in_all(),
        heard.samples.load(std::sync::atomic::Ordering::SeqCst),
    );
    world.end([silent, listening, hub]);
    met
}

/// The key of the puts that cross.
const CROSSING: &str = "wz/coop/crossing";

/// Two sessions that meet carry a publication each way through the doors, whichever of the two
/// ways a program sends by, each put handed to the other's subscriber once with its payload whole.
/// The engine on both ends is this one; the same doors against a different implementation are the
/// zenohd lane's. Turned red by a door that publishes or subscribes beside the port (a put that
/// reaches no face, a subscriber whose declaration is not sent).
#[test]
fn a_publication_crosses_two_sessions_of_the_engine_each_way() {
    across(|world, putting, hearing| {
        for via in BOTH_PATHS {
            let heard: &'static Heard = Box::leak(Box::default());
            let subscriber = subscriber_of(hearing, CROSSING, heard);
            let sender = Sender::new(putting, via, CROSSING);
            world.turns_to_rest();
            sender.put(5);
            world.turns_to_rest();
            assert_eq!(
                (heard.samples.load(SeqCst), heard.bytes.load(SeqCst)),
                (1, 5),
                "{via:?}"
            );
            sender.end();
            undeclare_subscriber(subscriber);
            world.turns_to_rest();
        }
    });
}

/// A key either of two sessions that meet declares is the key it names, and a put by it is handed
/// to the other's subscriber of that key's text. Turned red by a declaration the other session does
/// not read a put by.
#[test]
fn a_put_by_a_declared_key_crosses_two_sessions_each_way() {
    use crate::abi::{z_moved_keyexpr_t, z_owned_keyexpr_t};
    use crate::keyexpr::{
        z_declare_keyexpr, z_keyexpr_equals, z_keyexpr_loan, z_undeclare_keyexpr,
    };

    across(|world, putting, hearing| {
        let heard: &'static Heard = Box::leak(Box::default());
        let subscriber = subscriber_of(hearing, CROSSING, heard);
        // SAFETY: the declared key is a local the call overwrites, undeclared once by move; the
        // payload is a local moved in, and the session stands for the calls.
        unsafe {
            let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
            on_key(CROSSING, |ke| {
                assert_eq!(
                    z_declare_keyexpr(z_session_loan(putting), &mut declared, ke),
                    Z_OK
                );
                assert!(z_keyexpr_equals(z_keyexpr_loan(&declared), ke));
            });
            world.turns_to_rest();
            let mut payload = payload_of(7);
            assert_eq!(
                crate::put::z_put(
                    z_session_loan(putting),
                    z_keyexpr_loan(&declared),
                    (&mut payload as *mut crate::abi::z_owned_bytes_t)
                        .cast::<crate::abi::z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            world.turns_to_rest();
            assert_eq!(
                z_undeclare_keyexpr(
                    z_session_loan(putting),
                    (&mut declared as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>()
                ),
                Z_OK
            );
        }
        assert_eq!(
            (heard.samples.load(SeqCst), heard.bytes.load(SeqCst)),
            (1, 7)
        );
        undeclare_subscriber(subscriber);
    });
}

/// A subscriber declared by a key its session declared keeps that declaration: the program lets its
/// own hold of the key go, and a put of the other session on the key is still handed to it. Turned
/// red by an entity named by a declaration its row takes no hold of.
#[test]
fn a_subscriber_by_a_declared_key_hears_past_the_keys_undeclaration() {
    use crate::abi::{z_moved_keyexpr_t, z_owned_keyexpr_t};
    use crate::keyexpr::{z_declare_keyexpr, z_keyexpr_loan, z_undeclare_keyexpr};

    across(|world, putting, hearing| {
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: the declared key is a local the call overwrites, undeclared once by move, and
        // the session stands for the calls; the context is 'static.
        let subscriber = unsafe {
            let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
            on_key(CROSSING, |ke| {
                assert_eq!(
                    z_declare_keyexpr(z_session_loan(hearing), &mut declared, ke),
                    Z_OK
                );
            });
            let subscriber = subscribe(hearing, z_keyexpr_loan(&declared), heard);
            assert_eq!(
                z_undeclare_keyexpr(
                    z_session_loan(hearing),
                    (&mut declared as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>()
                ),
                Z_OK
            );
            subscriber
        };
        world.turns_to_rest();
        let sender = Sender::new(putting, BOTH_PATHS[0], CROSSING);
        world.turns_to_rest();
        sender.put(5);
        world.turns_to_rest();
        assert_eq!(
            (heard.samples.load(SeqCst), heard.bytes.load(SeqCst)),
            (1, 5)
        );
        sender.end();
        undeclare_subscriber(subscriber);
    });
}

/// A publisher names its key and, by its entity, the session it was declared on, and what it
/// deletes reaches the other session's subscriber as a DELETE. Turned red by a publisher that names
/// another session, or a delete sent as a put.
#[test]
fn a_publisher_names_its_key_and_its_session_and_what_it_deletes_is_told() {
    use crate::publisher::{z_publisher_delete, z_publisher_keyexpr, z_publisher_loan};

    type Kinds = std::sync::Mutex<Vec<bool>>;
    unsafe extern "C" fn note_kind(
        sample: *const crate::abi::z_loaned_sample_t,
        context: *mut std::ffi::c_void,
    ) {
        // SAFETY: the context is a leaked `Kinds` of the test's; the sample is live for the call.
        unsafe {
            let deleted = crate::sample::z_sample_kind(sample) == crate::abi::Z_SAMPLE_KIND_DELETE;
            (*context.cast::<Kinds>()).lock().unwrap().push(deleted);
        }
    }

    across(|world, putting, hearing| {
        let deletes: &'static Kinds = Box::leak(Box::default());
        let subscriber = on_key(CROSSING, |ke| {
            // SAFETY: the closure and the subscriber are locals handed on; the context is 'static,
            // and the session and the key stand for the call.
            unsafe {
                let mut closure: crate::abi::z_owned_closure_sample_t = std::mem::zeroed();
                crate::sub::z_closure_sample(
                    &mut closure,
                    Some(note_kind),
                    None,
                    (deletes as *const Kinds).cast_mut().cast(),
                );
                let mut subscriber: crate::abi::z_owned_subscriber_t = std::mem::zeroed();
                assert_eq!(
                    crate::sub::z_declare_subscriber(
                        z_session_loan(hearing),
                        &mut subscriber,
                        ke,
                        (&mut closure as *mut crate::abi::z_owned_closure_sample_t)
                            .cast::<crate::abi::z_moved_closure_sample_t>(),
                        std::ptr::null_mut(),
                    ),
                    Z_OK
                );
                subscriber
            }
        });
        let publisher = publisher_of(putting, CROSSING);
        world.turns_to_rest();
        // SAFETY: the publisher and its session are live; a null options pointer states none.
        unsafe {
            let loaned = z_publisher_loan(&publisher);
            assert!(on_key(CROSSING, |ke| crate::keyexpr::z_keyexpr_equals(
                z_publisher_keyexpr(loaned),
                ke
            )));
            #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
            assert_eq!(
                crate::publisher::z_publisher_id(loaned).zid.id,
                crate::zid::z_info_zid(z_session_loan(putting)).id
            );
            assert_eq!(z_publisher_delete(loaned, std::ptr::null_mut()), Z_OK);
        }
        world.turns_to_rest();
        assert_eq!(*deletes.lock().unwrap(), [true]);
        undeclare_publisher(publisher);
        undeclare_subscriber(subscriber);
    });
}

/// A publisher's put that brings nothing of its own goes the plain way its filter's row keeps,
/// whatever its key is named by and whether or not a subscriber was declared: zenoh's
/// publisher is held back by no filter. CONTROL: one a subscriber of its own session wants is
/// sent with the publisher's options and reaches it, and a publisher that writes to its own
/// session alone keeps no plain way. Turned red by a publisher that states no plain way or
/// leaves its filter holding (`publisher::declare_publisher_stated`), or by a bare put sent
/// the plain way past the session's own subscriber, or left unsent where it is not plain
/// (`PublisherState::put_bare`).
#[test]
fn a_publishers_bare_put_goes_the_plain_way_with_no_subscriber_declared() {
    use crate::abi::{
        z_moved_keyexpr_t, z_moved_publisher_t, z_owned_keyexpr_t, z_owned_publisher_t,
        z_view_keyexpr_t,
    };
    use crate::keyexpr::{
        z_declare_keyexpr, z_keyexpr_drop, z_keyexpr_loan, z_view_keyexpr_from_str,
        z_view_keyexpr_loan,
    };

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
            ],
            "the peer listens",
        );
        world.turns_to_rest();
        let key = CString::new("wz/coop/plain").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_declare_keyexpr(z_session_loan(&*peer), &mut declared, ke),
            Z_OK
        );

        let mut by_text = publisher_on(&peer, ke, std::ptr::null_mut());
        let mut by_id = publisher_on(&peer, z_keyexpr_loan(&declared), std::ptr::null_mut());
        assert!(goes_plain(&by_text), "no subscriber holds it back");
        assert!(goes_plain(&by_id), "on a key the caller declared");
        assert!(goes_plain(&by_text), "and again, from its plan");

        let mut options: crate::publisher::z_publisher_options_t = std::mem::zeroed();
        crate::publisher::z_publisher_options_default(&mut options);
        options.allowed_destination = crate::publisher::ZC_LOCALITY_SESSION_LOCAL;
        let mut own = publisher_on(&peer, ke, &mut options);
        assert!(!goes_plain(&own), "CONTROL: it asks no one");
        crate::publisher::z_undeclare_publisher(
            (&mut own as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>(),
        );

        #[cfg(feature = "local-subscriber")]
        {
            use crate::abi::{z_moved_subscriber_t, z_owned_subscriber_t};
            let heard: &'static Heard = Box::leak(Box::default());
            let mut subscriber = subscribe(&peer, ke, heard);
            world.turns_to_rest();
            assert_eq!(
                {
                    let mut payload = payload_of(4);
                    crate::publisher::z_publisher_put(
                        crate::publisher::z_publisher_loan(&by_text),
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<crate::abi::z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    )
                },
                Z_OK
            );
            world.turns_to_rest();
            assert_eq!(
                heard.samples.load(std::sync::atomic::Ordering::SeqCst),
                1,
                "its bare put reaches the session's own subscriber"
            );
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            assert!(goes_plain(&by_text), "its subscriber gone");
        }

        for publisher in [&mut by_text, &mut by_id] {
            assert_eq!(
                crate::publisher::z_undeclare_publisher(
                    (publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
                ),
                Z_OK
            );
        }
        z_keyexpr_drop((&mut declared as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>());
        world.end([peer]);
    }
}

/// A publisher of a session whose clock stamps what it publishes sends no plain put, which
/// carries no time. Turned red by `publisher::declare_publisher_stated` reading no clock.
#[cfg(feature = "timestamping")]
#[test]
fn a_stamping_sessions_publisher_sends_no_plain_put() {
    use crate::abi::{z_moved_publisher_t, z_owned_publisher_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint),
                ("timestamping/enabled", "true".to_owned()),
            ],
            "the peer listens",
        );
        world.turns_to_rest();
        let key = CString::new("wz/coop/stamped").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut publisher = publisher_on(&peer, z_view_keyexpr_loan(&view), std::ptr::null_mut());
        assert!(!goes_plain(&publisher), "its puts are stamped");
        crate::publisher::z_undeclare_publisher(
            (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>(),
        );
        world.end([peer]);
    }
}

/// THE CONTROL of the introduction below: the same three sessions with the hub's config
/// turning gossip off, or naming no kind of node its gossip tells, so nothing tells the publishing
/// leaf where the other is, and no sample of it arrives. Turned red by a path between the leaves
/// that is not gossip (a hub that forwards between its peers), or a hub that gossips whatever its
/// config says.
#[cfg(all(feature = "gossip", feature = "time-base"))]
#[test]
fn a_hub_told_not_to_gossip_introduces_no_one() {
    for (key, value) in [
        ("scouting/gossip/enabled", "false"),
        ("scouting/gossip/target", "{router:[],peer:[]}"),
    ] {
        assert_eq!(
            leaves_meet("wz/coop/gossip/hub-off", &[(key, value.to_owned())], true),
            (2, 0),
            "{key}: the two dials of the hub alone, and nothing put across it"
        );
    }
}

/// A leaf that listens nowhere is introduced to no one, though the hub gossips: it tells the hub of
/// no locator the other could dial. Turned red by a gossip that hands on where the hub took the
/// leaf's stream from, which nobody listens on.
#[cfg(all(feature = "gossip", feature = "time-base"))]
#[test]
fn a_leaf_that_listens_nowhere_is_introduced_to_no_one() {
    assert_eq!(
        leaves_meet("wz/coop/gossip/silent", &[], false),
        (2, 0),
        "the two dials of the hub alone, and nothing put across it"
    );
}

/// A gossip target that names clients fails the open, as zenoh's does (`"client" is not allowed as
/// gossip target`), and one that names routers and peers, or no one, does not. Turned red by a
/// target no open reads, or one refused whatever it names.
#[cfg(feature = "gossip")]
#[test]
fn a_gossip_target_that_names_clients_fails_the_open() {
    let world = World::new();
    for (target, code) in [
        (r#"{peer:["client"]}"#, crate::result::Z_ENETWORK),
        (
            r#"{router:["router"],peer:["router","client"]}"#,
            crate::result::Z_ENETWORK,
        ),
        (r#"{peer:["router","peer"]}"#, Z_OK),
        ("{peer:[]}", Z_OK),
    ] {
        let (opened, node) = world.open(&[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ("scouting/gossip/target", target.to_owned()),
        ]);
        assert_eq!(opened, code, "{target}");
        world.let_go([node]);
    }
    world.end([]);
}

/// A leaf that listens is introduced to one that does not by the hub both dialled, on this
/// engine: the hub tells the leaf that listens nowhere where the other listens, it dials it,
/// and what it puts the other hears. Turned red by a session whose gossip is not held under
/// its policy (`CoopConfig::gossip` left `None`), or whose told node is not dialled.
#[cfg(all(feature = "gossip", feature = "time-base"))]
#[test]
fn a_leaf_is_introduced_to_another_by_the_hub_both_dialled() {
    assert_eq!(
        leaves_meet("wz/coop/gossip/introduced", &[], true),
        (3, 1),
        "the leaf that listens nowhere dials the one that listens, and its put arrives"
    );
}

/// The session answers the bound its senders refuse by, which is none, and a put far past its
/// links' batch and past what the peer rejoins is answered as sent: the sender fragments it and
/// refuses nothing for its size, and the session carries the next put as before. Turned red by
/// a door that answers a bound the sender does not hold, or a sender that refuses a value for
/// its size.
#[test]
fn the_session_bounds_no_message_and_its_sender_refuses_none_for_size() {
    use crate::abi::{z_moved_bytes_t, z_moved_subscriber_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::limits::wz_capi_c_session_get_max_message_bytes;

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let heard: &'static Heard = Box::leak(Box::default());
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

        let mut bound = 7usize;
        assert_eq!(
            wz_capi_c_session_get_max_message_bytes(z_session_loan(&*client), &mut bound),
            Z_OK
        );
        assert_eq!(
            bound,
            usize::MAX,
            "the session refuses no message for its size"
        );

        let key = CString::new("wz/coop/weight").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let mut at_peer = subscribe(&peer, ke, heard);
        let put = |len: usize| {
            let mut payload = payload_of(len);
            crate::put::z_put(
                z_session_loan(&*client),
                ke,
                (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            )
        };
        world.turns_to_rest();
        assert_eq!(put(3), Z_OK);
        world.turns_to_rest();
        assert_eq!(
            heard.samples.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the client's put reached the peer"
        );
        let batch = wz_session_core::limits::SessionLimits::defaults().pico_unicast_batch_bytes();
        assert_eq!(
            put(3 * batch),
            Z_OK,
            "a value past the batch is sent, not refused"
        );
        // The long value is rejoined or let go of by now, before the count starts again.
        world.turns_to_rest();
        heard.samples.store(0, std::sync::atomic::Ordering::SeqCst);
        world.turns_to_rest();
        assert_eq!(put(5), Z_OK);
        world.turns_to_rest();
        assert_eq!(
            heard.samples.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the session carries the next put"
        );
        assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 5);

        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                    .cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
        world.end([client, peer]);
    }
}

/// A key declared on the client is published by its id and reaches the peer's subscriber,
/// and its undeclaration answers as zenoh-c's (`zenoh-c/src/keyexpr.rs` @
/// `tracing::debug!("Attempted to undeclare dropped keyexpr");`): `Z_OK` on the session that
/// declared it, `Z_EGENERIC` on another session and for a key that holds no declaration
/// (`zenoh/src/api/key_expr.rs` @ `Failed to undeclare {}, make sure`), `Z_EINVAL` for a
/// dropped key whatever the session, `Z_ENULL` with no key, the moved key gravestoned on every
/// path. Once the session is closed its own key answers `Z_EGENERIC`, as zenoh's undeclaration
/// asks the closed session for its primitives (`zenoh/src/api/session.rs` @
/// `trace!("undedeclare_prefix({expr_id})");`). Turned red by a declaration that binds no id,
/// an alias the peer cannot read, a hold given back to an engine that never took it, an
/// undeclaration that looks at the session before the key, or one a closed session answers
/// `Z_OK`.
#[test]
fn a_declared_key_is_published_by_its_id_and_undeclared_on_its_own_session() {
    use crate::abi::{
        z_moved_bytes_t, z_moved_keyexpr_t, z_moved_subscriber_t, z_owned_keyexpr_t,
        z_view_keyexpr_t,
    };
    use crate::keyexpr::{
        keyexpr_mapping, z_declare_keyexpr, z_internal_keyexpr_check, z_keyexpr_from_str,
        z_keyexpr_loan, z_undeclare_keyexpr, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    };

    let moved =
        |key: &mut z_owned_keyexpr_t| (key as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>();
    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let heard: &'static Heard = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ],
            "the peer listens",
        );
        let mut client = world.opened(
            &[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ],
            "the client reaches the peer",
        );
        world.turns_to_rest();

        let text = CString::new("wz/coop/declared").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
        let mut subscriber = subscribe(&peer, z_view_keyexpr_loan(&view), heard);

        let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_declare_keyexpr(
                z_session_loan(&*client),
                &mut declared,
                z_view_keyexpr_loan(&view)
            ),
            Z_OK
        );
        assert!(
            keyexpr_mapping(
                z_keyexpr_loan(&declared),
                crate::session::session_handle(z_session_loan(&*client))
                    .expect("an open session")
                    .engine_ref()
            )
            .is_some(),
            "the declaration binds an id"
        );
        let named = publisher_on(&client, z_keyexpr_loan(&declared), std::ptr::null_mut());
        world.turns_to_rest();
        assert_eq!(
            {
                let mut payload = payload_of(7);
                crate::put::z_put(
                    z_session_loan(&*client),
                    z_keyexpr_loan(&declared),
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            },
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            heard.samples.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "a put by the declared key reached the peer's subscriber"
        );
        assert_eq!(heard.bytes.load(std::sync::atomic::Ordering::SeqCst), 7);
        super::pair::undeclare_publisher(named);

        let mut elsewhere: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_declare_keyexpr(
                z_session_loan(&*client),
                &mut elsewhere,
                z_view_keyexpr_loan(&view)
            ),
            Z_OK
        );
        assert_eq!(
            z_undeclare_keyexpr(z_session_loan(&*peer), moved(&mut elsewhere)),
            crate::result::Z_EGENERIC,
            "a key another session declared"
        );
        assert!(!z_internal_keyexpr_check(&elsewhere), "a gravestone");
        assert_eq!(
            z_undeclare_keyexpr(z_session_loan(&*client), moved(&mut declared)),
            Z_OK
        );
        assert!(!z_internal_keyexpr_check(&declared), "a gravestone");

        let mut plain: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_keyexpr_from_str(&mut plain, text.as_ptr()), Z_OK);
        assert_eq!(
            z_undeclare_keyexpr(z_session_loan(&*client), moved(&mut plain)),
            crate::result::Z_EGENERIC,
            "a key no declaration made"
        );
        assert_eq!(
            z_undeclare_keyexpr(z_session_loan(&*client), moved(&mut declared)),
            crate::result::Z_EINVAL,
            "a dropped key"
        );
        assert_eq!(
            z_undeclare_keyexpr(z_session_loan(&*client), std::ptr::null_mut()),
            Z_ENULL
        );

        let missing: z_owned_session_t = std::mem::zeroed();
        let mut refused: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_declare_keyexpr(
                z_session_loan(&missing),
                &mut refused,
                z_view_keyexpr_loan(&view)
            ),
            Z_ENULL
        );
        assert!(!z_internal_keyexpr_check(&refused), "a gravestone");
        assert_eq!(
            z_undeclare_keyexpr(z_session_loan(&missing), moved(&mut refused)),
            crate::result::Z_EINVAL,
            "a dropped key, through no session: the key is read first"
        );

        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                    .cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );

        let mut kept: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_declare_keyexpr(
                z_session_loan(&*client),
                &mut kept,
                z_view_keyexpr_loan(&view)
            ),
            Z_OK
        );
        assert_eq!(world.close(&mut client), Z_OK);
        assert_eq!(
            z_undeclare_keyexpr(z_session_loan(&*client), moved(&mut kept)),
            crate::result::Z_EGENERIC,
            "the session's own key once the session is closed"
        );
        assert!(!z_internal_keyexpr_check(&kept), "a gravestone");
        world.end([client, peer]);
    }
}

/// A key declared on one session names nothing on another: a put on another session names it
/// by its text, as upstream names a key by its declaration only on the session that declared it
/// (`zenoh/src/api/key_expr.rs` @ `Some(d) if d.session == *session => WireExpr {`). The client
/// declares a key of its own first, numbered as the other session numbered the put's key, so a
/// put that carried the other session's id would name the client's own key at the peer. Turned
/// red by a put that names its key by another session's declaration (`KeyexprState::wire`).
#[test]
fn a_key_declared_on_another_session_is_put_by_its_text() {
    use crate::abi::{
        z_moved_bytes_t, z_moved_keyexpr_t, z_moved_subscriber_t, z_owned_keyexpr_t,
        z_view_keyexpr_t,
    };
    use crate::keyexpr::{
        keyexpr_mapping, z_declare_keyexpr, z_keyexpr_loan, z_undeclare_keyexpr,
        z_view_keyexpr_from_str, z_view_keyexpr_loan,
    };

    let moved =
        |key: &mut z_owned_keyexpr_t| (key as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>();
    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let apart = format!("[\"{}\"]", World::locator(1));
    let heard: &'static Heard = Box::leak(Box::default());
    let misnamed: &'static Heard = Box::leak(Box::default());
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
        let other = world.opened(
            &[("mode", "\"peer\"".to_owned()), ("listen/endpoints", apart)],
            "a session apart from both",
        );
        world.turns_to_rest();

        let key = CString::new("wz/coop/elsewhere").unwrap();
        let mine = CString::new("wz/coop/mine").unwrap();
        let mut key_view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key_view, key.as_ptr()), Z_OK);
        let mut mine_view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut mine_view, mine.as_ptr()), Z_OK);
        let mut subscriber = subscribe(&peer, z_view_keyexpr_loan(&key_view), heard);
        let mut wrong = subscribe(&peer, z_view_keyexpr_loan(&mine_view), misnamed);

        let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_declare_keyexpr(
                z_session_loan(&*other),
                &mut declared,
                z_view_keyexpr_loan(&key_view)
            ),
            Z_OK
        );
        let mut own: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_declare_keyexpr(
                z_session_loan(&*client),
                &mut own,
                z_view_keyexpr_loan(&mine_view)
            ),
            Z_OK
        );
        let other_engine = crate::session::session_handle(z_session_loan(&*other))
            .expect("an open session")
            .engine_ref();
        let client_engine = crate::session::session_handle(z_session_loan(&*client))
            .expect("an open session")
            .engine_ref();
        let other_id = keyexpr_mapping(z_keyexpr_loan(&declared), other_engine);
        assert!(
            other_id.is_some(),
            "the other session names the key by its declaration"
        );
        assert_eq!(
            keyexpr_mapping(z_keyexpr_loan(&own), client_engine),
            other_id,
            "CONTROL: the client numbers its own key as the other session numbered the put's"
        );
        assert_eq!(
            keyexpr_mapping(z_keyexpr_loan(&declared), client_engine),
            None,
            "the client names the other session's key by its text"
        );
        let named = publisher_on(&client, z_keyexpr_loan(&own), std::ptr::null_mut());
        world.turns_to_rest();
        assert_eq!(
            {
                let mut payload = payload_of(5);
                crate::put::z_put(
                    z_session_loan(&*client),
                    z_keyexpr_loan(&declared),
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                )
            },
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            heard.samples.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the put reached the subscriber of its key"
        );
        assert_eq!(
            misnamed.samples.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "no put named the client's own key"
        );

        assert_eq!(
            z_undeclare_keyexpr(z_session_loan(&*other), moved(&mut declared)),
            Z_OK
        );
        assert_eq!(
            z_undeclare_keyexpr(z_session_loan(&*client), moved(&mut own)),
            Z_OK
        );
        super::pair::undeclare_publisher(named);
        for entity in [&mut subscriber, &mut wrong] {
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (entity as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
        }
        world.end([client, other, peer]);
    }
}

/// A session's own put reaches its own subscriber inside the call, as zenoh-c's session
/// delivers it when the open states nothing, and reaches none when the open states the
/// `local-subscriber` policy off: both in this binary, the policy and not a build choosing.
/// Turned red by an engine whose filter plane leaves the session's own subscribers out (no
/// sample heard on the default open) or one that delivers past the policy (a sample heard on
/// the open that states it off).
#[cfg(feature = "local-subscriber")]
#[test]
fn a_sessions_own_put_reaches_its_own_subscriber_only_under_the_policy() {
    use crate::abi::{z_moved_bytes_t, z_moved_subscriber_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use std::sync::atomic::Ordering::SeqCst;

    let key = CString::new("wz/coop/own").unwrap();
    for (stated, delivered) in [
        (None, 1),
        (Some(r#"{ policies: { "local-subscriber": "off" } }"#), 0),
    ] {
        let world = World::new();
        let endpoint = format!("[\"{}\"]", World::locator(0));
        let mut entries = vec![
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", endpoint),
        ];
        if let Some(object) = stated {
            entries.push(("zext", object.to_owned()));
        }
        let heard: &'static Heard = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by
        // move.
        unsafe {
            let session = world.opened(&entries, &format!("{stated:?}"));
            world.turns_to_rest();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let ke = z_view_keyexpr_loan(&view);
            let mut subscriber = subscribe(&session, ke, heard);
            let mut payload = payload_of(7);
            assert_eq!(
                crate::put::z_put(
                    z_session_loan(&*session),
                    ke,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            assert_eq!(heard.samples.load(SeqCst), delivered, "{stated:?}");
            if delivered > 0 {
                assert_eq!(heard.bytes.load(SeqCst), 7);
            }
            assert_eq!(
                crate::sub::z_undeclare_subscriber(
                    (&mut subscriber as *mut crate::abi::z_owned_subscriber_t)
                        .cast::<z_moved_subscriber_t>()
                ),
                Z_OK
            );
            world.end([session]);
        }
    }
}

/// The document's `declared-key-announce` `at-first-match` holds a declared key and its publisher's
/// back until a peer subscribes to it, and under `write-filter-scope` `link` tells it on that
/// peer's link alone, the other's as it subscribes too. The puts of the publisher, which its filter
/// holds back on no link, name the key whole on both while one was not told it, and by its id after.
/// Told by how often the text of the key is in what the publishing session wrote at each step: the
/// declarations, the first subscriber, two puts, the second subscriber and a put. CONTROL: under
/// `session` the first match tells it on both links, and under `at-declare` it is told on both as it
/// is declared. Turned red by a document whose value does not reach the session's tables, or a key
/// told to a link whose peer declared nothing (`Offer::passes_over`).
#[test]
fn a_declared_key_is_told_on_the_link_of_a_peer_that_subscribed() {
    use crate::abi::z_owned_keyexpr_t;
    use crate::keyexpr::{z_declare_keyexpr, z_keyexpr_loan, z_undeclare_keyexpr};

    const KEY: &str = "wz/coop/told/by/match";
    for (announce, scope, told) in [
        ("at-first-match", "link", [0, 1, 4, 1, 0]),
        ("at-first-match", "session", [0, 2, 0, 0, 0]),
        ("at-declare", "link", [2, 0, 0, 0, 0]),
    ] {
        let world = World::new();
        let at = format!("[\"{}\"]", World::locator(0));
        let policies = format!(
            r#"{{ policies: {{ "key-declaration-demand": "every-link",
                "declared-key-announce": "{announce}", "write-filter-scope": "{scope}" }} }}"#
        );
        let listener = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", at.clone()),
                ("zext", policies),
            ],
            "the publishing peer listens under the stated policies",
        );
        let peers = [(); 2].map(|()| {
            world.opened(
                &[
                    ("mode", "\"peer\"".to_owned()),
                    ("listen/endpoints", "[]".to_owned()),
                    ("connect/endpoints", at.clone()),
                ],
                "a peer dials it",
            )
        });
        world.turns_to_rest();
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
        unsafe {
            world.tap(&listener);
            let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
            on_key(KEY, |ke| {
                assert_eq!(
                    z_declare_keyexpr(z_session_loan(&*listener), &mut declared, ke),
                    Z_OK
                );
            });
            let publisher =
                publisher_on(&listener, z_keyexpr_loan(&declared), std::ptr::null_mut());
            let named = || {
                world.turns_to_rest();
                let wrote = world.tapped();
                let texts = wrote.windows(KEY.len());
                texts.filter(|bytes| *bytes == KEY.as_bytes()).count()
            };
            let puts = || {
                let mut payload = payload_of(1);
                assert_eq!(
                    crate::publisher::z_publisher_put(
                        crate::publisher::z_publisher_loan(&publisher),
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<crate::abi::z_moved_bytes_t>(),
                        std::ptr::null_mut(),
                    ),
                    Z_OK
                );
            };
            let heard: [&'static Heard; 2] = [(); 2].map(|()| &*Box::leak(Box::default()));
            let declared_told = named();
            let first = subscriber_of(&peers[0], KEY, heard[0]);
            let first_told = named();
            puts();
            puts();
            let first_put = named();
            let second = subscriber_of(&peers[1], KEY, heard[1]);
            let second_told = named();
            puts();
            let both_put = named();
            assert_eq!(
                (
                    [declared_told, first_told, first_put, second_told, both_put],
                    heard.map(|heard| heard.samples.load(SeqCst)),
                ),
                (told, [3, 1]),
                "{announce}, {scope}"
            );
            undeclare_publisher(publisher);
            assert_eq!(
                z_undeclare_keyexpr(
                    z_session_loan(&*listener),
                    (&mut declared as *mut z_owned_keyexpr_t).cast()
                ),
                Z_OK
            );
            undeclare_subscriber(first);
            undeclare_subscriber(second);
        }
        let [one, other] = peers;
        world.end([one, other, listener]);
    }
}

/// A put by a key joined to a declared one reaches the subscriber of the whole key and no other: the
/// peer reads the declaration's id and the bytes of the key past what it covers. Turned red by a
/// joined key that keeps the declaration's text alone, or a key sent by the id with the rest left
/// out, either of which the peer hands to the shorter key's subscriber.
#[test]
fn a_put_by_a_key_joined_to_a_declared_one_reaches_the_whole_key() {
    use super::pair::{met, on_key, subscriber_of, undeclare_publisher, undeclare_subscriber};
    use crate::abi::{z_moved_bytes_t, z_moved_keyexpr_t, z_owned_bytes_t, z_owned_keyexpr_t};
    use crate::keyexpr::{
        keyexpr_mapping, z_declare_keyexpr, z_keyexpr_drop, z_keyexpr_join, z_keyexpr_loan,
    };
    use std::sync::atomic::Ordering::SeqCst;

    let (world, peer, client) = met(&[], &[]);
    let heard: &'static Heard = Box::leak(Box::default());
    let shorter: &'static Heard = Box::leak(Box::default());
    let whole = subscriber_of(&peer, "wz/coop/head/more/still", heard);
    let head = subscriber_of(&peer, "wz/coop/head", shorter);
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
        let mut joined: z_owned_keyexpr_t = std::mem::zeroed();
        on_key("wz/coop/head", |ke| {
            assert_eq!(
                z_declare_keyexpr(z_session_loan(&*client), &mut declared, ke),
                Z_OK
            );
        });
        on_key("more/still", |ke| {
            assert_eq!(
                z_keyexpr_join(&mut joined, z_keyexpr_loan(&declared), ke),
                Z_OK
            );
        });
        let engine = crate::session::session_handle(z_session_loan(&*client))
            .expect("an open session")
            .engine_ref();
        let id = keyexpr_mapping(z_keyexpr_loan(&declared), engine);
        assert!(id.is_some(), "the declaration binds an id");
        assert_eq!(
            keyexpr_mapping(z_keyexpr_loan(&joined), engine),
            id,
            "the joined key is named by the declaration"
        );
        let named = publisher_on(&client, z_keyexpr_loan(&declared), std::ptr::null_mut());
        world.turns_to_rest();
        let mut payload = payload_of(9);
        assert_eq!(
            crate::put::z_put(
                z_session_loan(&*client),
                z_keyexpr_loan(&joined),
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            (heard.samples.load(SeqCst), heard.bytes.load(SeqCst)),
            (1, 9),
            "the subscriber of the whole key is handed the put"
        );
        assert_eq!(
            shorter.samples.load(SeqCst),
            0,
            "no put named the declared key alone"
        );
        undeclare_publisher(named);
        for key in [&mut joined, &mut declared] {
            z_keyexpr_drop((key as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>());
        }
    }
    undeclare_subscriber(whole);
    undeclare_subscriber(head);
    world.end([client, peer]);
}

/// A delete the close overtakes, the session's or a publisher's, answers as one made on a closed
/// session does, and is never told apart from any other refusal, as zenoh-c's is not
/// (`zenoh-c/src/put.rs` @ `match del.wait() {`, `zenoh-c/src/publisher.rs` @
/// `if let Err(e) = del.wait() {`). CONTROL: a delete before the close is sent. Turned red by a
/// delete answered with the code a put is: the close that comes between the door's look at the
/// session and the engine's names the closed session.
#[test]
fn a_delete_the_close_overtakes_is_not_told_of_the_closed_session() {
    use wz_host_sync::model;

    let search = model::Search {
        preemptions: 1,
        ..model::Search::default()
    };
    model::check_with(search, || {
        let (world, mut session) = super::pair::alone();
        let publisher = publisher_of(&session, CROSSING);
        // SAFETY: the session and the publisher are open here, and stand until the world ends.
        let (lent, published) = unsafe {
            (
                z_session_loan(&*session) as usize,
                crate::publisher::z_publisher_loan(&publisher) as usize,
            )
        };
        let deletes = move || {
            // SAFETY: as above; the doors take a session another thread closes.
            unsafe {
                [
                    crate::publisher::z_publisher_delete(
                        published as *const crate::abi::z_loaned_publisher_t,
                        std::ptr::null_mut(),
                    ),
                    on_key(CROSSING, |ke| {
                        crate::put::z_delete(
                            lent as *const crate::abi::z_loaned_session_t,
                            ke,
                            std::ptr::null_mut(),
                        )
                    }),
                ]
            }
        };
        assert_eq!(deletes(), [Z_OK; 2], "CONTROL: an open session");
        model::scope(|scope| {
            let beside = scope.spawn(deletes);
            assert_eq!(world.close(&mut session), Z_OK);
            for told in beside.join() {
                assert!(
                    [Z_OK, crate::result::Z_EGENERIC].contains(&told),
                    "a delete beside the close answered {told}"
                );
            }
        });
        undeclare_publisher(publisher);
        world.end([session]);
    });
}

/// What a client answers once its one link is lost, to a put and a delete of its own and of its
/// publisher, is what `send-without-link` says: success under `accept`, the value this ABI opens at,
/// as zenoh-c's put is told nothing of a link that failed under it (`zenoh-c/src/put.rs` @
/// `Ok(_) => result::Z_OK,`), and a failed write under `refuse`. CONTROL: over the link each is
/// answered as sent under either. Turned red by a door that answers a lost link as success whatever
/// the session states, or by a publisher that keeps nothing of what its session states.
#[cfg(feature = "time-base")]
#[test]
fn a_write_after_the_one_link_was_lost_is_answered_as_the_session_states() {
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
        let client = world.opened(&entries, "the client dials the hub");
        world.turns_to_rest();
        let publisher = publisher_of(&client, CROSSING);
        world.turns_to_rest();
        let writes = || {
            on_key(CROSSING, |ke| {
                let mut payloads = [payload_of(1), payload_of(1)];
                let [own, published] = payloads.each_mut().map(|payload| {
                    std::ptr::from_mut(payload).cast::<crate::abi::z_moved_bytes_t>()
                });
                // SAFETY: the session and the publisher stand for the calls, and each payload is a
                // local moved in once.
                unsafe {
                    let session = z_session_loan(&*client);
                    let publisher = crate::publisher::z_publisher_loan(&publisher);
                    [
                        crate::put::z_put(session, ke, own, std::ptr::null_mut()),
                        crate::put::z_delete(session, ke, std::ptr::null_mut()),
                        crate::publisher::z_publisher_put(
                            publisher,
                            published,
                            std::ptr::null_mut(),
                        ),
                        crate::publisher::z_publisher_delete(publisher, std::ptr::null_mut()),
                    ]
                }
            })
        };
        assert_eq!(writes(), [Z_OK; 4], "CONTROL: {unsent:?}");
        world.turns_to_rest();
        world.let_go([hub]);
        world.turns_to_rest();
        assert_eq!(world.streams().1, 0, "CONTROL: the link is lost");
        assert_eq!(writes(), [told; 4], "{unsent:?}");
        undeclare_publisher(publisher);
        world.end([client]);
    }
}
