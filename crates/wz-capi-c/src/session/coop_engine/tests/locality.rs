// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Who a send reaches, by the destination its caller allows and the origin a subscriber allows. A
//! session of this ABI is one session however many peers it has, so its own entity is handed a send
//! once, whether it has no face, one or two, and only where neither end says remote; the peers are
//! handed it unless the caller keeps it in the session.
//!
//! The sessions meet in the simulated world (`crate::sim_world`), and what was heard is read once
//! the world rests, so a count of zero is the send's and not the instant's.

use super::pair::{alone, met, on_key, subscriber_of, undeclare_subscriber};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;

use crate::abi::{
    z_loaned_query_t, z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_query_t,
    z_moved_closure_reply_t, z_moved_closure_sample_t, z_moved_queryable_t, z_owned_bytes_t,
    z_owned_closure_query_t, z_owned_closure_reply_t, z_owned_closure_sample_t,
    z_owned_queryable_t, z_owned_subscriber_t, Z_SAMPLE_KIND_DELETE,
};
use crate::publisher::{
    zc_locality_t, ZC_LOCALITY_ANY, ZC_LOCALITY_REMOTE, ZC_LOCALITY_SESSION_LOCAL,
};
use crate::sim_world::{Node, World};

const KEY: &str = "wz/coop/locality";

/// A session with `faces` peers that dialled it (none, one or two), and those peers.
fn session_with(faces: usize) -> (Arc<World>, Node, Vec<Node>) {
    if faces == 0 {
        let (world, session) = alone();
        return (world, session, Vec::new());
    }
    let (world, session, first) = met(&[], &[]);
    let mut peers = vec![first];
    for _ in 1..faces {
        peers.push(world.opened(&dialling(), "another peer opens"));
        world.turns_to_rest();
    }
    assert_eq!(world.streams().1, faces, "the session holds {faces} faces");
    (world, session, peers)
}

/// The config of a client that dials the session.
fn dialling() -> [(&'static str, String); 2] {
    [
        ("mode", "\"client\"".to_owned()),
        ("connect/endpoints", format!("[\"{}\"]", World::locator(0))),
    ]
}

/// A subscriber of [`KEY`] on `session` that hears what comes from `origin`.
fn subscriber_from(
    session: &z_owned_session_t,
    origin: zc_locality_t,
    heard: &'static Heard,
) -> z_owned_subscriber_t {
    on_key(KEY, |ke| {
        // SAFETY: the closure, the options and the subscriber are locals; the context is 'static,
        // and the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear),
                None,
                (heard as *const Heard).cast_mut().cast(),
            );
            let mut options = crate::sub::z_subscriber_options_t {
                allowed_origin: origin,
            };
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    &mut options,
                ),
                Z_OK
            );
            subscriber
        }
    })
}

/// A put on [`KEY`] to `destination`, or under null options where none is stated.
fn put_to(session: &z_owned_session_t, destination: Option<zc_locality_t>) {
    let mut payload = payload_of(1);
    let put = on_key(KEY, |ke| {
        // SAFETY: the options are a local the default writes whole; the payload is a local moved
        // in, and the session and the key stand for the call.
        unsafe {
            let mut options: crate::put::z_put_options_t = std::mem::zeroed();
            crate::put::z_put_options_default(&mut options);
            let options = match destination {
                Some(destination) => {
                    options.allowed_destination = destination;
                    std::ptr::from_mut(&mut options)
                }
                None => std::ptr::null_mut(),
            };
            crate::put::z_put(
                z_session_loan(session),
                ke,
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                options,
            )
        }
    });
    assert_eq!(put, Z_OK);
}

/// Every destination a put can state, against both origins a subscriber of the same session can,
/// on a session with no face, one and two. The session's own subscriber is handed the put once
/// where neither end says remote and never where one does; each peer's is handed it once unless the
/// put is kept in the session. The two rules are asserted of the same put, so a send that reached
/// nobody at all cannot pass for one withheld. Turned red by a delivery made once per face, one
/// that needs a face, an option either end leaves unread, or a put kept in the session that is
/// sent.
#[test]
fn a_put_reaches_whom_its_destination_and_the_subscribers_origin_allow() {
    for faces in 0..=2 {
        for destination in [
            None,
            Some(ZC_LOCALITY_ANY),
            Some(ZC_LOCALITY_REMOTE),
            Some(ZC_LOCALITY_SESSION_LOCAL),
        ] {
            for origin in [ZC_LOCALITY_ANY, ZC_LOCALITY_REMOTE] {
                let what = format!("{faces} faces, destination {destination:?}, origin {origin}");
                let (world, session, peers) = session_with(faces);
                let own: &'static Heard = Box::leak(Box::default());
                let mut subscribers = vec![subscriber_from(&session, origin, own)];
                let theirs: Vec<&'static Heard> = peers
                    .iter()
                    .map(|peer| {
                        let heard: &'static Heard = Box::leak(Box::default());
                        subscribers.push(subscriber_of(peer, KEY, heard));
                        heard
                    })
                    .collect();
                world.turns_to_rest();

                put_to(&session, destination);
                world.turns_to_rest();
                let local = destination != Some(ZC_LOCALITY_REMOTE) && origin == ZC_LOCALITY_ANY;
                assert_eq!(own.samples.load(SeqCst), usize::from(local), "own, {what}");
                let remote = destination != Some(ZC_LOCALITY_SESSION_LOCAL);
                for heard in theirs {
                    assert_eq!(
                        heard.samples.load(SeqCst),
                        usize::from(remote),
                        "a peer's, {what}"
                    );
                }

                subscribers.into_iter().for_each(undeclare_subscriber);
                world.end(std::iter::once(session).chain(peers));
            }
        }
    }
}

/// A subscriber declared while the session had no face keeps its origin when one joins: the
/// session's own put is still not handed to it, and the peer's is, which is the CONTROL that it is
/// declared on the face at all. Turned red by a face that is told of the subscriber without the
/// origin it was declared under, or is not told of it.
#[test]
fn a_subscriber_keeps_its_origin_when_a_face_joins_after_it() {
    let world = World::new();
    let session = world.opened(
        &[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
        ],
        "the session opens",
    );
    let heard: &'static Heard = Box::leak(Box::default());
    let subscriber = subscriber_from(&session, ZC_LOCALITY_REMOTE, heard);
    let peer = world.opened(&dialling(), "the peer opens");
    world.turns_to_rest();

    put_to(&session, None);
    world.turns_to_rest();
    assert_eq!(heard.samples.load(SeqCst), 0, "the session's own put");
    put_to(&peer, None);
    world.turns_to_rest();
    assert_eq!(heard.samples.load(SeqCst), 1, "CONTROL: the peer's put");
    undeclare_subscriber(subscriber);
    world.end([peer, session]);
}

/// Count the sample in `context` where it is a delete.
unsafe extern "C" fn count_delete(
    sample: *const z_loaned_sample_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked count of the test's; the sample is live for the call.
    unsafe {
        if crate::sample::z_sample_kind(sample) == Z_SAMPLE_KIND_DELETE {
            (*(context as *const AtomicUsize)).fetch_add(1, SeqCst);
        }
    }
}

/// A delete reaches the session's own subscriber once, as a delete; the put after it adds none,
/// which is the CONTROL that the kind is read. Turned red by a delete handed as a put, or one the
/// session keeps from its own subscriber.
#[test]
fn a_delete_reaches_the_sessions_own_subscriber_as_a_delete() {
    let (world, session) = alone();
    let deletes: &'static AtomicUsize = Box::leak(Box::default());
    let subscriber = on_key(KEY, |ke| {
        // SAFETY: the closure and the subscriber are locals; the context is 'static, and the
        // session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(count_delete),
                None,
                (deletes as *const AtomicUsize).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(&*session),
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
    let deleted = on_key(KEY, |ke| {
        // SAFETY: the options are a local the default writes whole; the session and the key stand
        // for the call.
        unsafe {
            let mut options: crate::put::z_delete_options_t = std::mem::zeroed();
            crate::put::z_delete_options_default(&mut options);
            assert_eq!(options.allowed_destination, ZC_LOCALITY_ANY);
            crate::put::z_delete(z_session_loan(&*session), ke, &mut options)
        }
    });
    assert_eq!(deleted, Z_OK);
    world.turns_to_rest();
    assert_eq!(deletes.load(SeqCst), 1);
    put_to(&session, None);
    world.turns_to_rest();
    assert_eq!(deletes.load(SeqCst), 1, "CONTROL: a put is no delete");
    undeclare_subscriber(subscriber);
    world.end([session]);
}

/// Count the query in `context`, then answer it on [`KEY`].
unsafe extern "C" fn count_and_answer(
    query: *mut z_loaned_query_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked count of the test's; the query is live for the call.
    unsafe { &*(context as *const AtomicUsize) }.fetch_add(1, SeqCst);
    let mut payload = payload_of(1);
    let replied = on_key(KEY, |ke| {
        // SAFETY: as above; the payload is a local moved in.
        unsafe {
            crate::query::z_query_reply(
                query,
                ke,
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            )
        }
    });
    assert_eq!(replied, Z_OK);
}

/// A queryable of [`KEY`] on `session` that counts what it is asked and answers it.
fn answering(session: &z_owned_session_t) -> (z_owned_queryable_t, &'static AtomicUsize) {
    let asked: &'static AtomicUsize = Box::leak(Box::default());
    let queryable = on_key(KEY, |ke| {
        // SAFETY: the closure and the queryable are locals; the context is 'static, and the
        // session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_query_t = std::mem::zeroed();
            crate::query::z_closure_query(
                &mut closure,
                Some(count_and_answer),
                None,
                (asked as *const AtomicUsize).cast_mut().cast(),
            );
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                crate::query::z_declare_queryable(
                    z_session_loan(session),
                    &mut queryable,
                    ke,
                    (&mut closure as *mut z_owned_closure_query_t)
                        .cast::<z_moved_closure_query_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            queryable
        }
    });
    (queryable, asked)
}

fn undeclare_queryable(mut queryable: z_owned_queryable_t) {
    // SAFETY: a queryable the test declared, moved in.
    let undeclared = unsafe {
        crate::query::z_undeclare_queryable(
            (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

/// A get on [`KEY`] to `destination`, brought to its end: how many replies it was handed.
fn replies_to(world: &World, session: &z_owned_session_t, destination: zc_locality_t) -> usize {
    let answered: &'static Answered = Box::leak(Box::default());
    let mut closure = reply_closure(answered);
    let asked = on_key(KEY, |ke| {
        // SAFETY: the options are a local the default writes whole; the closure is a local moved
        // in, and the session and the key stand for the call.
        unsafe {
            let mut options: crate::get::z_get_options_t = std::mem::zeroed();
            crate::get::z_get_options_default(&mut options);
            options.allowed_destination = destination;
            crate::get::z_get(
                z_session_loan(session),
                ke,
                std::ptr::null(),
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                &mut options,
            )
        }
    });
    assert_eq!(asked, Z_OK);
    world.turns_until("the get ends", || answered.ended.load(SeqCst) > 0);
    assert_eq!(answered.ended.load(SeqCst), 1, "and ends once");
    answered.replies.load(SeqCst)
}

/// The session's own queryable is asked once by the session's get though two faces stand, and the
/// get is handed its one reply. Turned red by a get that asks its own queryable once per face.
#[test]
fn a_get_asks_the_sessions_own_queryable_once_over_two_faces() {
    let (world, session, peers) = session_with(2);
    let (queryable, asked) = answering(&session);
    world.turns_to_rest();
    assert_eq!(replies_to(&world, &session, ZC_LOCALITY_ANY), 1);
    assert_eq!(asked.load(SeqCst), 1);
    undeclare_queryable(queryable);
    world.end(std::iter::once(session).chain(peers));
}

/// A get kept in the session is answered by the session's own queryable and never asked of the
/// peer's; one that says remote is asked of the peer's and not of its own. Each is the other's
/// CONTROL. Turned red by a get that leaves its destination unread, or that is sent though its
/// caller kept it in the session.
#[test]
fn a_get_is_asked_where_its_destination_says() {
    for (destination, here, there) in [
        (ZC_LOCALITY_SESSION_LOCAL, 1, 0),
        (ZC_LOCALITY_REMOTE, 0, 1),
    ] {
        let (world, session, peer) = met(&[], &[]);
        let (own, asked_here) = answering(&session);
        let (theirs, asked_there) = answering(&peer);
        world.turns_to_rest();
        assert_eq!(
            replies_to(&world, &session, destination),
            1,
            "destination {destination}"
        );
        assert_eq!(
            (asked_here.load(SeqCst), asked_there.load(SeqCst)),
            (here, there),
            "destination {destination}"
        );
        undeclare_queryable(own);
        undeclare_queryable(theirs);
        world.end([peer, session]);
    }
}

/// A session's own get reaches its own queryable as zenoh's does, which hands a get to the session's
/// queryables beside sending it (`zenoh/src/api/session.rs` @
/// `if destination != Locality::Remote {`), under the zenoh-c original's `local-queryable` policy,
/// which is on. The CONTROL is the same session and get with the policy off: the get ends with no
/// reply. Turned red by an engine that asks none of its own queryables, or asks them under the policy
/// off.
#[test]
fn a_sessions_own_get_reaches_its_own_queryable_only_under_the_policy() {
    for (stated, replies) in [
        (None, 1),
        (Some(r#"{ policies: { "local-queryable": "off" } }"#), 0),
    ] {
        let world = World::new();
        let mut entries = vec![
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
        ];
        entries.extend(stated.map(|object: &str| ("zext", object.to_owned())));
        let session = world.opened(&entries, "the session opens");
        let (queryable, asked) = answering(&session);
        world.turns_to_rest();
        assert_eq!(
            replies_to(&world, &session, ZC_LOCALITY_ANY),
            replies,
            "{stated:?}"
        );
        assert_eq!(asked.load(SeqCst), replies, "{stated:?}");
        undeclare_queryable(queryable);
        world.end([session]);
    }
}
