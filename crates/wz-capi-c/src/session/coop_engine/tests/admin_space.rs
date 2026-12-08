// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The runtime admin space a peer's config enables, on the cooperative engine: what a peer's root
//! lists, who may read and write it, and the refusal of a build without the queryable, which
//! cannot answer it. The non-default test legs of this crate filter on this module's path, so a
//! test added here is run by them whatever it is called.

use super::*;

/// A peer whose config enables the admin space answers a client's get of its root with
/// upstream's document, listing the client among its sessions and the endpoint it listens on
/// among its locators, and a get of its `linkstate` with a graph. Turned red by an open that
/// declares no admin space, a root that lists no face, or a peer answered as a client.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
#[test]
fn a_peers_admin_space_lists_the_sessions_it_stands_on() {
    use crate::abi::z_moved_session_t;

    let locator = format!("tcp/127.0.0.1:{}", wz_host_test_support::free_port());
    let endpoint = format!("[\"{locator}\"]");
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let (code, mut peer) = open_stating(&[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", endpoint.clone()),
            ("adminspace/enabled", "true".to_owned()),
        ]);
        assert_eq!(code, Z_OK, "the peer listens with its admin space");
        let (code, mut client) = open_stating(&[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", endpoint),
        ]);
        assert_eq!(code, Z_OK, "the client reaches the peer");
        let root = format!("@/{}/peer", zid_text(&peer));
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut answered = texts_of_get(&client, &root);
        while answered.is_empty() && std::time::Instant::now() < stall {
            answered = texts_of_get(&client, &root);
        }
        assert_eq!(answered.len(), 1, "one document at the root: {answered:?}");
        let document = &answered[0];
        assert!(
            document.contains(&format!("\"peer\":\"{}\"", zid_text(&client))),
            "{document}"
        );
        assert!(document.contains("\"whatami\":\"client\""), "{document}");
        assert!(document.contains(&format!("\"{locator}\"")), "{document}");
        assert!(
            document.contains(&format!("\"zid\":\"{}\"", zid_text(&peer))),
            "{document}"
        );
        let graphs = texts_of_get(&client, &format!("{root}/linkstate/**"));
        assert_eq!(graphs.len(), 1, "{graphs:?}");
        assert!(graphs[0].starts_with("graph {"), "{graphs:?}");
        z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
        z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}

/// A queryable a client declares to a peer is listed under the peer's `queryable` leg, sourced
/// from the client among the clients and from the peer itself among the peers, as upstream's
/// peer lists what its client region sources. Turned red by a leg that lists no entity, a
/// source filed in another bucket, or a peer that does not name itself.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
#[test]
fn a_peers_admin_space_lists_a_clients_queryable() {
    use crate::abi::{
        z_moved_queryable_t, z_moved_session_t, z_owned_queryable_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    static ANSWERS: usize = 1;
    let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let (code, mut peer) = open_stating(&[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", endpoint.clone()),
            ("adminspace/enabled", "true".to_owned()),
        ]);
        assert_eq!(code, Z_OK, "the peer listens with its admin space");
        let (code, mut client) = open_stating(&[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", endpoint),
        ]);
        assert_eq!(code, Z_OK, "the client reaches the peer");
        let key = CString::new("wz/coop/admin/entity").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut at_client = answer_on(&client, z_view_keyexpr_loan(&view), &ANSWERS);
        let leg = format!("@/{}/peer/queryable/wz/coop/admin/**", zid_text(&peer));
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut answered = texts_of_get(&client, &leg);
        while answered.is_empty() && std::time::Instant::now() < stall {
            answered = texts_of_get(&client, &leg);
        }
        assert_eq!(
            answered,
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
        z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
        z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}

/// A peer whose admin space may not be read answers its root with nothing, and so does one
/// whose config leaves it off, while an ordinary queryable of each answers the same client.
/// Turned red by a space that answers past its permission, or one declared when not enabled.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
#[test]
fn an_admin_space_not_read_or_not_enabled_answers_nothing() {
    use crate::abi::{
        z_moved_closure_reply_t, z_moved_queryable_t, z_moved_session_t, z_owned_closure_reply_t,
        z_owned_queryable_t, z_view_keyexpr_t,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    static ANSWERS: usize = 3;
    let refused = [
        ("adminspace/enabled", "true".to_owned()),
        ("adminspace/permissions/read", "false".to_owned()),
    ];
    for stated in [&refused[..], &[]] {
        let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
        let answered: &'static Answered = Box::leak(Box::default());
        // SAFETY: every handle is a local of the test's, used on this thread and dropped by
        // move.
        unsafe {
            let mut entries = stated.to_vec();
            entries.push(("mode", "\"peer\"".to_owned()));
            entries.push(("listen/endpoints", endpoint.clone()));
            let (code, mut peer) = open_stating(&entries);
            assert_eq!(code, Z_OK, "the peer listens: {stated:?}");
            let (code, mut client) = open_stating(&[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ]);
            assert_eq!(code, Z_OK, "the client reaches the peer");
            // The control: the peer answers this client's gets.
            let key = CString::new("wz/coop/admin/control").unwrap();
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut at_peer = answer_on(&peer, z_view_keyexpr_loan(&view), &ANSWERS);
            assert!(
                ask_until_answered(answered, || {
                    let mut closure = reply_closure(answered);
                    let mut options: crate::get::z_get_options_t = std::mem::zeroed();
                    crate::get::z_get_options_default(&mut options);
                    options.timeout_ms = GET_TIMEOUT_MS;
                    crate::get::z_get(
                        z_session_loan(&client),
                        z_view_keyexpr_loan(&view),
                        std::ptr::null(),
                        (&mut closure as *mut z_owned_closure_reply_t)
                            .cast::<z_moved_closure_reply_t>(),
                        &mut options,
                    )
                }),
                "the peer answers the client: {stated:?}"
            );
            let root = format!("@/{}/peer/**", zid_text(&peer));
            assert_eq!(
                texts_of_get(&client, &root),
                Vec::<String>::new(),
                "{stated:?}"
            );
            assert_eq!(
                crate::query::z_undeclare_queryable(
                    (&mut at_peer as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
                ),
                Z_OK
            );
            z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
            z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
        }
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
    use crate::abi::z_moved_session_t;

    let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let (code, mut peer) = open_stating(&[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", endpoint.clone()),
            ("adminspace/enabled", "true".to_owned()),
            ("adminspace/permissions/write", "true".to_owned()),
            ("metadata", METADATA_BEFORE.to_owned()),
        ]);
        assert_eq!(code, Z_OK, "the peer listens with a writable admin space");
        let (code, mut client) = open_stating(&[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", endpoint),
        ]);
        assert_eq!(code, Z_OK, "the client reaches the peer");
        let root = format!("@/{}/peer", zid_text(&peer));
        let written = format!("\"metadata\":{METADATA_AFTER}");
        let stall = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut answered = Vec::new();
        while std::time::Instant::now() < stall {
            assert_eq!(
                put_text(&client, &format!("{root}/config/no_such/key"), "1"),
                Z_OK
            );
            assert_eq!(
                put_text(&client, &format!("{root}/config/metadata"), METADATA_AFTER),
                Z_OK
            );
            answered = texts_of_get(&client, &root);
            if answered.iter().any(|document| document.contains(&written)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            answered.iter().any(|document| document.contains(&written)),
            "{answered:?}"
        );
        let config = texts_of_get(&client, &format!("{root}/config"));
        assert_eq!(config.len(), 1, "{config:?}");
        assert!(config[0].contains(&written), "{config:?}");
        assert!(!config[0].contains("no_such"), "{config:?}");
        z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
        z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}

/// A peer whose config leaves its admin space's write off takes no put under its
/// `config/**`: a put on an ordinary key, sent after it on the same link, is heard by the
/// peer's subscriber, and the root still reports the metadata the open stated. Turned red by a
/// write taken without the permission.
#[cfg(all(feature = "query", feature = "queryable", feature = "peer"))]
#[test]
fn a_peers_admin_space_takes_no_config_write_without_the_permission() {
    use crate::abi::{z_moved_session_t, z_moved_subscriber_t, z_view_keyexpr_t};
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    let endpoint = format!("[\"tcp/127.0.0.1:{}\"]", wz_host_test_support::free_port());
    let heard: &'static Heard = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move;
    // the context is 'static.
    unsafe {
        let (code, mut peer) = open_stating(&[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", endpoint.clone()),
            ("adminspace/enabled", "true".to_owned()),
            ("metadata", METADATA_BEFORE.to_owned()),
        ]);
        assert_eq!(code, Z_OK, "the peer listens with its admin space");
        let (code, mut client) = open_stating(&[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", endpoint),
        ]);
        assert_eq!(code, Z_OK, "the client reaches the peer");
        let after = "wz/coop/admin/after";
        let key = CString::new(after).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut at_peer = subscribe(&peer, z_view_keyexpr_loan(&view), heard);
        let root = format!("@/{}/peer", zid_text(&peer));
        assert!(
            send_until_heard(heard, || {
                let code = put_text(&client, &format!("{root}/config/metadata"), METADATA_AFTER);
                if code != Z_OK {
                    return code;
                }
                put_text(&client, after, "x")
            }),
            "the put after the write reached the peer"
        );
        let answered = texts_of_get(&client, &root);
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
        z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
        z_session_drop((&mut peer as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}

/// A build without the queryable refuses a config that enables the admin space, as a setting
/// it cannot honour, and opens one that leaves it off. Turned red by an open that runs without
/// the admin space it was asked for.
#[cfg(not(feature = "queryable"))]
#[test]
fn a_build_without_the_queryable_refuses_an_enabled_admin_space() {
    let dead = wz_host_test_support::refusing_port();
    let client = |stated: &[(&str, String)]| {
        let mut entries = stated.to_vec();
        entries.push(("mode", "\"client\"".to_owned()));
        entries.push(("connect/endpoints", format!("[\"tcp/{}\"]", dead.addr())));
        // SAFETY: the session is a local handed on by move.
        unsafe {
            let (code, mut session) = open_stating(&entries);
            z_session_drop(
                (&mut session as *mut z_owned_session_t).cast::<crate::abi::z_moved_session_t>(),
            );
            code
        }
    };
    assert_eq!(
        client(&[("adminspace/enabled", "true".to_owned())]),
        Z_EINVAL
    );
    // The control: the same client, its admin space off, is refused only by its endpoint.
    assert_eq!(
        client(&[("adminspace/enabled", "false".to_owned())]),
        Z_ENETWORK
    );
}
