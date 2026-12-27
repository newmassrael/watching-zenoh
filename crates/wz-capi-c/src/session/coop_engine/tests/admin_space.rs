// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The runtime admin space a peer's config enables, on the cooperative engine: what a peer's root
//! lists, who may read and write it, and the refusal of a build without the queryable, which
//! cannot answer it. The sessions meet in the simulated world behind this ABI (`crate::sim_world`):
//! each over a transport the program supplies, driven by the application and stepped by the
//! world's turns, so each get, put and declaration is carried through before the next is read,
//! with no wait on a clock. The non-default test legs of this crate filter on this module's path,
//! so a test added here is run by them whatever it is called.

use super::*;
use crate::sim_world::World;

/// The texts the replies to one get of `key` on `session` carried, the world turned until the
/// get ended.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
unsafe fn texts_asked(world: &World, session: &z_owned_session_t, key: &str) -> Vec<String> {
    use std::sync::atomic::Ordering::SeqCst;

    // SAFETY: the session is the caller's, a session of the world.
    let texts = unsafe { ask_texts(session, key) };
    world.turns_until("the get ends", || texts.ended.load(SeqCst) > 0);
    assert_eq!(texts.ended.load(SeqCst), 1, "the get ended once");
    let answered = texts.texts.lock().unwrap().clone();
    answered
}

/// A peer of the world that listens on its first locator with `stated` beside, and a client that
/// dials it, the world turned until it rests: the client's link is up and what each declared at
/// its open has reached the other.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
fn peer_and_client(
    world: &std::sync::Arc<World>,
    stated: &[(&str, String)],
) -> (crate::sim_world::Node, crate::sim_world::Node) {
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let mut entries = stated.to_vec();
    entries.push(("mode", "\"peer\"".to_owned()));
    entries.push(("listen/endpoints", endpoint.clone()));
    let peer = world.opened(&entries, "the peer listens");
    let client = world.opened(
        &[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", endpoint),
        ],
        "the client dials the peer",
    );
    world.turns_to_rest();
    (peer, client)
}

/// A peer whose config enables the admin space answers a client's get of its root with
/// upstream's document, listing the client among its sessions and the endpoint it listens on
/// among its locators, and a get of its `linkstate` with a graph. Turned red by an open that
/// declares no admin space, a root that lists no face, or a peer answered as a client.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
#[test]
fn a_peers_admin_space_lists_the_sessions_it_stands_on() {
    let world = World::new();
    let (peer, client) = peer_and_client(&world, &[("adminspace/enabled", "true".to_owned())]);
    // SAFETY: every handle is a session of the world's, used on this thread.
    unsafe {
        let root = format!("@/{}/peer", zid_text(&peer));
        let answered = texts_asked(&world, &client, &root);
        assert_eq!(answered.len(), 1, "one document at the root: {answered:?}");
        let document = &answered[0];
        assert!(
            document.contains(&format!("\"peer\":\"{}\"", zid_text(&client))),
            "{document}"
        );
        assert!(document.contains("\"whatami\":\"client\""), "{document}");
        assert!(
            document.contains(&format!("\"{}\"", World::locator(0))),
            "{document}"
        );
        assert!(
            document.contains(&format!("\"zid\":\"{}\"", zid_text(&peer))),
            "{document}"
        );
        let graphs = texts_asked(&world, &client, &format!("{root}/linkstate/**"));
        assert_eq!(graphs.len(), 1, "{graphs:?}");
        assert!(graphs[0].starts_with("graph {"), "{graphs:?}");
    }
    world.end([client, peer]);
}

/// A peer built with the resource snapshot answers a client's get of `zext/@/<zid>/snapshot` with
/// one document, which counts the messages the peer received: a get past the sampling period
/// counts the get before it. One whose admin space may not be read answers nothing, as
/// one whose config leaves the space off. Turned red by a space that declares no queryable on the
/// key, a snapshot never taken again, one that answers past the permission, or a count of nothing.
#[cfg(all(
    feature = "query",
    feature = "queryable",
    feature = "peer",
    feature = "resource-snapshot",
    feature = "time-base"
))]
#[test]
fn a_peers_admin_space_answers_its_resource_snapshot_as_it_may_be_read() {
    // How many messages the snapshot of `document` counts.
    fn messages(document: &str) -> u64 {
        let (_, counted) = document
            .split_once("\"messages\":")
            .unwrap_or_else(|| panic!("a count of the messages: {document}"));
        let digits = counted.split(|c: char| !c.is_ascii_digit()).next();
        digits.unwrap().parse().unwrap()
    }

    let enabled = ("adminspace/enabled", "true".to_owned());
    let world = World::new();
    let (peer, client) = peer_and_client(&world, std::slice::from_ref(&enabled));
    // SAFETY: every handle is a session of the world's, used on this thread.
    unsafe {
        let key = format!("zext/@/{}/snapshot", zid_text(&peer));
        let first = texts_asked(&world, &client, &key);
        assert_eq!(first.len(), 1, "one document: {first:?}");
        assert!(first[0].starts_with("{\"version\":1,"), "{first:?}");
        assert!(first[0].contains("\"resource-snapshot\""), "{first:?}");
        let met = messages(&first[0]);
        assert!(met >= 2, "the client's handshake: {first:?}");
        let period = wz_session_core::caps::SNAPSHOT_PERIOD_MS as u64;
        world.run_ms(period);
        let next = texts_asked(&world, &client, &key);
        assert_eq!(next.len(), 1, "{next:?}");
        assert!(
            messages(&next[0]) > met,
            "the first get is counted: {next:?}"
        );
        assert!(next[0].contains("\"sequence\":1,"), "{next:?}");
    }
    world.end([client, peer]);

    let unread = [enabled, ("adminspace/permissions/read", "false".to_owned())];
    for stated in [&unread[..], &[]] {
        let world = World::new();
        let (peer, client) = peer_and_client(&world, stated);
        // SAFETY: as above.
        unsafe {
            let key = format!("zext/@/{}/snapshot", zid_text(&peer));
            assert_eq!(
                texts_asked(&world, &client, &key),
                Vec::<String>::new(),
                "{stated:?}"
            );
        }
        world.end([client, peer]);
    }
}

/// A queryable a client declares to a peer is listed under the peer's `queryable` leg, sourced
/// from the client among the clients and from the peer itself among the peers, as upstream's
/// peer lists what its client region sources. Turned red by a leg that lists no entity, a
/// source filed in another bucket, or a peer that does not name itself.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
#[test]
fn a_peers_admin_space_lists_a_clients_queryable() {
    use crate::abi::{z_moved_queryable_t, z_owned_queryable_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    static ANSWERS: usize = 1;
    let world = World::new();
    let (peer, client) = peer_and_client(&world, &[("adminspace/enabled", "true".to_owned())]);
    // SAFETY: every handle is a session of the world's or a local of the test's, used on this
    // thread and dropped by move.
    unsafe {
        let key = CString::new("wz/coop/admin/entity").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut at_client = answer_on(&client, z_view_keyexpr_loan(&view), &ANSWERS);
        world.turns_to_rest();
        let leg = format!("@/{}/peer/queryable/wz/coop/admin/**", zid_text(&peer));
        assert_eq!(
            texts_asked(&world, &client, &leg),
            vec![format!(
                "{{\"routers\":[],\"peers\":[\"{}\"],\"clients\":[\"{}\"]}}",
                zid_text(&peer),
                zid_text(&client)
            )]
        );
        assert_eq!(
            crate::query::z_undeclare_queryable(
                (&mut at_client as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );
    }
    world.end([client, peer]);
}

/// A peer whose admin space may not be read answers its root with nothing, and so does one
/// whose config leaves it off, while an ordinary queryable of each answers the same client.
/// Turned red by a space that answers past its permission, or one declared when not enabled.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
#[test]
fn an_admin_space_not_read_or_not_enabled_answers_nothing() {
    use crate::abi::{
        z_moved_closure_reply_t, z_moved_queryable_t, z_owned_closure_reply_t, z_owned_queryable_t,
        z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use std::sync::atomic::Ordering::SeqCst;

    static ANSWERS: usize = 3;
    let refused = [
        ("adminspace/enabled", "true".to_owned()),
        ("adminspace/permissions/read", "false".to_owned()),
    ];
    for stated in [&refused[..], &[]] {
        let world = World::new();
        let (peer, client) = peer_and_client(&world, stated);
        let answered: &'static Answered = Box::leak(Box::default());
        // SAFETY: every handle is a session of the world's or a local of the test's, used on
        // this thread and dropped by move; the context is 'static.
        unsafe {
            // The control: the peer answers this client's gets.
            let key = CString::new("wz/coop/admin/control").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut at_peer = answer_on(&peer, z_view_keyexpr_loan(&view), &ANSWERS);
            world.turns_to_rest();
            let mut closure = reply_closure(answered);
            let mut options: crate::get::z_get_options_t = std::mem::zeroed();
            crate::get::z_get_options_default(&mut options);
            options.timeout_ms = GET_TIMEOUT_MS;
            assert_eq!(
                crate::get::z_get(
                    z_session_loan(&*client),
                    z_view_keyexpr_loan(&view),
                    std::ptr::null(),
                    (&mut closure as *mut z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    &mut options,
                ),
                Z_OK
            );
            world.turns_until("the control's get ends", || answered.ended.load(SeqCst) > 0);
            assert_eq!(
                answered.replies.load(SeqCst),
                1,
                "the peer answers the client: {stated:?}"
            );
            let root = format!("@/{}/peer/**", zid_text(&peer));
            assert_eq!(
                texts_asked(&world, &client, &root),
                Vec::<String>::new(),
                "{stated:?}"
            );
            assert_eq!(
                crate::query::z_undeclare_queryable(
                    (&mut at_peer as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
        }
        world.end([client, peer]);
    }
}

/// Put the text `text` on `key` from `session`, and the code the put answered.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
unsafe fn put_text(session: &z_owned_session_t, key: &str, text: &str) -> ZResult {
    use crate::abi::{z_moved_bytes_t, z_owned_bytes_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    let key = CString::new(key).unwrap();
    let text = CString::new(text).unwrap();
    // SAFETY: the view and the payload are locals handed on; the session is the caller's.
    unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            crate::bytes::z_bytes_copy_from_str(&mut payload, text.as_ptr()),
            Z_OK
        );
        crate::put::z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&view),
            (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
            std::ptr::null_mut(),
        )
    }
}

/// The metadata a peer's admin space is opened with, and the one a client writes to it.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
const METADATA_BEFORE: &str = r#"{"name":"before"}"#;
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
const METADATA_AFTER: &str = r#"{"name":"after"}"#;

/// A peer whose config grants its admin space's write takes a client's put under its
/// `config/**`: the next get of its root reports the metadata written and its `config` leg
/// the document written, while a put of a key the reader does not know, sent before it, is
/// left out. Turned red by an open that declares no subscriber of the space's `config/**`, a
/// space that answers under its open's statement, or a write kept before the reader's verdict.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
#[test]
fn a_peers_admin_space_takes_a_config_write_it_permits() {
    let world = World::new();
    let (peer, client) = peer_and_client(
        &world,
        &[
            ("adminspace/enabled", "true".to_owned()),
            ("adminspace/permissions/write", "true".to_owned()),
            ("metadata", METADATA_BEFORE.to_owned()),
        ],
    );
    // SAFETY: every handle is a session of the world's, used on this thread.
    unsafe {
        let root = format!("@/{}/peer", zid_text(&peer));
        let written = format!("\"metadata\":{METADATA_AFTER}");
        assert_eq!(
            put_text(&client, &format!("{root}/config/no_such/key"), "1"),
            Z_OK
        );
        assert_eq!(
            put_text(&client, &format!("{root}/config/metadata"), METADATA_AFTER),
            Z_OK
        );
        world.turns_to_rest();
        let answered = texts_asked(&world, &client, &root);
        assert_eq!(answered.len(), 1, "{answered:?}");
        assert!(answered[0].contains(&written), "{answered:?}");
        let config = texts_asked(&world, &client, &format!("{root}/config"));
        assert_eq!(config.len(), 1, "{config:?}");
        assert!(config[0].contains(&written), "{config:?}");
        assert!(!config[0].contains("no_such"), "{config:?}");
    }
    world.end([client, peer]);
}

/// A peer whose config leaves its admin space's write off takes no put under its
/// `config/**`: a put on an ordinary key, sent after it on the same link, is heard by the
/// peer's subscriber, and the root still reports the metadata the open stated. Turned red by a
/// write taken without the permission.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
#[test]
fn a_peers_admin_space_takes_no_config_write_without_the_permission() {
    use crate::abi::{z_moved_subscriber_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use std::sync::atomic::Ordering::SeqCst;

    let world = World::new();
    let (peer, client) = peer_and_client(
        &world,
        &[
            ("adminspace/enabled", "true".to_owned()),
            ("metadata", METADATA_BEFORE.to_owned()),
        ],
    );
    let heard: &'static Heard = Box::leak(Box::default());
    // SAFETY: every handle is a session of the world's or a local of the test's, used on this
    // thread and dropped by move; the context is 'static.
    unsafe {
        let after = "wz/coop/admin/after";
        let key = CString::new(after).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut at_peer = subscribe(&peer, z_view_keyexpr_loan(&view), heard);
        world.turns_to_rest();
        let root = format!("@/{}/peer", zid_text(&peer));
        assert_eq!(
            put_text(&client, &format!("{root}/config/metadata"), METADATA_AFTER),
            Z_OK
        );
        assert_eq!(put_text(&client, after, "x"), Z_OK);
        world.turns_to_rest();
        assert_eq!(
            heard.samples.load(SeqCst),
            1,
            "the put after the write reached the peer"
        );
        let answered = texts_asked(&world, &client, &root);
        assert_eq!(answered.len(), 1, "{answered:?}");
        assert!(
            answered[0].contains(&format!("\"metadata\":{METADATA_BEFORE}")),
            "{answered:?}"
        );
        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut at_peer as *mut crate::abi::z_owned_subscriber_t)
                    .cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
    }
    world.end([client, peer]);
}

/// A build without the queryable refuses a config that enables the admin space, as a setting
/// it cannot honour, before anything is dialled, and opens one that leaves it off. Turned red by
/// an open that runs without the admin space it was asked for.
#[cfg(not(feature = "queryable"))]
#[test]
fn a_build_without_the_queryable_refuses_an_enabled_admin_space() {
    // The code a client of a world of its own answers, its admin space stated `enabled`.
    let client = |enabled: &str| {
        let world = World::new();
        let (code, session) = world.open(&[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", format!("[\"{}\"]", World::locator(0))),
            ("adminspace/enabled", enabled.to_owned()),
        ]);
        world.end([session]);
        code
    };
    assert_eq!(client("true"), Z_EINVAL);
    // The control: the same client, its admin space off, is refused only by its endpoint, which
    // no session of its world listens on.
    assert_eq!(client("false"), Z_ENETWORK);
}
