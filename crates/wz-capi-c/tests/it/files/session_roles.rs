// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The ROLES of a session: which endpoints a config states decides whether `z_open` answers and
//! what the session does, driven through the exported `z_*` symbols as a C program would.
//!
//! The expectations were measured on the real `libzenohc.so` (see
//! `wz-integration-tests/tests/zenoh_c_open_roles_twice_and_diff.rs`, which diffs the same rows
//! against it); this file holds them where no oracle is needed, so a lane without one still
//! reads them.
//!
//! Every leg turns multicast scouting OFF, which is the half of the rows both libraries answer
//! the same way: with it on and no endpoint, the real library opens a session that finds others
//! through the group, and this ABI refuses the open instead, which the last leg states.

#![cfg(feature = "peer")]

use crate::opened::Opened;
use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(feature = "router-node")]
use wz_capi_c::abi::{
    z_loaned_querier_t, z_loaned_query_t, z_loaned_reply_t, z_moved_closure_query_t,
    z_moved_closure_reply_t, z_owned_closure_query_t, z_owned_closure_reply_t,
    z_owned_liveliness_token_t, z_owned_publisher_t, z_owned_querier_t, z_owned_queryable_t,
};
use wz_capi_c::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_moved_config_t,
    z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t,
    z_owned_subscriber_t, z_view_keyexpr_t,
};
#[cfg(feature = "router-node")]
use wz_capi_c::abi::{z_moved_keyexpr_t, z_owned_keyexpr_t};
use wz_capi_c::bytes::z_bytes_copy_from_str;
#[cfg(all(feature = "router-node", not(feature = "zenoh-c-no-unstable-api")))]
use wz_capi_c::cancellation::{
    z_cancellation_token_cancel, z_cancellation_token_clone, z_cancellation_token_drop,
    z_cancellation_token_loan, z_cancellation_token_loan_mut, z_cancellation_token_new,
    z_moved_cancellation_token_t, z_owned_cancellation_token_t,
};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
#[cfg(feature = "router-node")]
use wz_capi_c::get::{z_closure_reply, z_get};
#[cfg(all(feature = "router-node", not(feature = "zenoh-c-no-unstable-api")))]
use wz_capi_c::get::{z_get_options_default, z_get_options_t};
#[cfg(feature = "router-node")]
use wz_capi_c::keyexpr::{
    z_declare_keyexpr, z_keyexpr_equals, z_keyexpr_loan, z_undeclare_keyexpr,
};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
#[cfg(feature = "router-node")]
use wz_capi_c::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_get,
    z_liveliness_subscriber_options_t, z_liveliness_undeclare_token,
};
#[cfg(feature = "router-node")]
use wz_capi_c::matching::{
    z_closure_matching_status, z_matching_status_t, z_moved_closure_matching_status_t,
    z_owned_closure_matching_status_t, z_owned_matching_listener_t,
    z_publisher_declare_background_matching_listener, z_publisher_declare_matching_listener,
    z_publisher_get_matching_status, z_querier_declare_matching_listener,
    z_querier_get_matching_status, z_undeclare_matching_listener,
};
#[cfg(all(feature = "router-node", not(feature = "zenoh-c-no-unstable-api")))]
use wz_capi_c::publisher::z_publisher_id;
#[cfg(feature = "router-node")]
use wz_capi_c::publisher::{
    z_declare_publisher, z_publisher_delete, z_publisher_keyexpr, z_publisher_loan,
    z_publisher_put, z_undeclare_publisher,
};
use wz_capi_c::put::z_put;
#[cfg(all(feature = "router-node", not(feature = "zenoh-c-no-unstable-api")))]
use wz_capi_c::querier::z_querier_id;
#[cfg(feature = "router-node")]
use wz_capi_c::querier::{
    z_declare_querier, z_querier_get, z_querier_keyexpr, z_querier_loan, z_undeclare_querier,
};
#[cfg(feature = "router-node")]
use wz_capi_c::query::{
    z_closure_query, z_declare_queryable, z_query_reply, z_undeclare_queryable,
};
// The test that reads what a node does not carry: the provider of a session opened with shared
// memory off.
#[cfg(feature = "router-node")]
use wz_capi_c::result::Z_ESESSION_CLOSED;
#[cfg(all(
    feature = "router-node",
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
use wz_capi_c::result::Z_EUNAVAILABLE;
use wz_capi_c::result::{Z_EINVAL, Z_ENETWORK, Z_OK};
#[cfg(feature = "router-node")]
use wz_capi_c::session::z_session_is_closed;
use wz_capi_c::session::{z_close, z_open, z_session_loan, z_session_loan_mut};
#[cfg(feature = "router-node")]
use wz_capi_c::sub::z_undeclare_subscriber;
use wz_capi_c::sub::{z_closure_sample, z_declare_subscriber};
#[cfg(feature = "router-node")]
use wz_capi_c::timestamp::{
    z_timestamp_id, z_timestamp_new, z_timestamp_ntp64_time, z_timestamp_t,
};
#[cfg(feature = "router-node")]
use wz_capi_c::zid::z_info_zid;
use wz_host_test_support::free_port;

const KEYEXPR: &str = "wz/session-roles/demo";

/// The key the config stores multicast scouting under.
const SCOUTING: (&str, &str) = ("scouting/multicast/enabled", "false");

/// Open with `entries` inserted as json5 values, returning the result code and the session (in
/// its gravestone state when the code is not `Z_OK`).
unsafe fn open_with(entries: &[(&str, String)]) -> (i8, Opened) {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        let key = CString::new(*key).unwrap();
        let value = CString::new(value.as_str()).unwrap();
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(
        &mut session,
        (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
        std::ptr::null(),
    );
    (rc, Opened::new(session))
}

/// A config of the given mode with scouting off, plus the endpoints stated.
fn stated(mode: &str, listen: Option<u16>, connect: Option<u16>) -> Vec<(&'static str, String)> {
    let mut entries = vec![
        (SCOUTING.0, SCOUTING.1.to_owned()),
        ("mode", format!("\"{mode}\"")),
    ];
    if let Some(port) = listen {
        entries.push(("listen/endpoints", endpoint(port)));
    }
    if let Some(port) = connect {
        entries.push(("connect/endpoints", endpoint(port)));
    }
    entries
}

fn endpoint(port: u16) -> String {
    format!("[\"tcp/127.0.0.1:{port}\"]")
}

unsafe fn close_session(mut session: Opened) {
    let _ = z_close(z_session_loan_mut(&mut *session), std::ptr::null_mut());
    drop(session);
}

struct CountCtx {
    hits: Arc<AtomicUsize>,
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    (*(ctx as *const CountCtx))
        .hits
        .fetch_add(1, Ordering::SeqCst);
}

/// Declare a subscriber on [`KEYEXPR`] that counts its samples. The returned context must
/// outlive `session` and be freed by the caller after it closes.
unsafe fn count_samples(session: &z_owned_session_t) -> (Arc<AtomicUsize>, *mut CountCtx) {
    let hits = Arc::new(AtomicUsize::new(0));
    let ctx = Box::into_raw(Box::new(CountCtx { hits: hits.clone() }));
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, Some(on_sample), None, ctx.cast());
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut sub,
            z_view_keyexpr_loan(&view),
            (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    (hits, ctx)
}

unsafe fn put_once(session: &z_owned_session_t) {
    assert_eq!(put_rc(session), Z_OK);
}

/// What a `z_put` of one small payload answers.
unsafe fn put_rc(session: &z_owned_session_t) -> i8 {
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    let text = CString::new("roles").unwrap();
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&view),
        (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
        std::ptr::null_mut(),
    )
}

/// Put from `publisher` every 50 ms until a sample is counted, for up to 10 s.
unsafe fn put_until_it_arrives(publisher: &z_owned_session_t, hits: &Arc<AtomicUsize>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while hits.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        put_once(publisher);
        std::thread::sleep(Duration::from_millis(50));
    }
    hits.load(Ordering::SeqCst) > 0
}

/// Put exactly `n` samples from `publisher`, then wait until `hits` has counted `n` (up to 5 s)
/// and for a further quiet window, so a sample that arrives twice is counted twice. Returns the
/// count.
unsafe fn put_exactly(publisher: &z_owned_session_t, hits: &Arc<AtomicUsize>, n: usize) -> usize {
    hits.store(0, Ordering::SeqCst);
    for _ in 0..n {
        put_once(publisher);
        std::thread::sleep(Duration::from_millis(20));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while hits.load(Ordering::SeqCst) < n && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(400));
    hits.load(Ordering::SeqCst)
}

/// A peer or router that states no endpoint to dial opens, alone, and a sample it publishes reaches
/// its own subscriber. Before this a config like that was refused, though zenoh starts one.
///
/// What it LISTENS on is not the claim, and the two roles differ in it (R3071): a peer that says
/// nothing binds `tcp/[::]:0` and takes the kernel's port, and a router would bind the fixed
/// `tcp/[::]:7447`, a port a second router or a running daemon on the host holds. The router's row
/// STATES an empty `listen/endpoints`, which is what "nothing to listen on" means to the real
/// library and keeps this row off a port it does not own. A session hears its own puts only where
/// the build carries `local-subscriber`. The cooperative engine starts a router with nothing to
/// open under its `listen-in-background` policy alone, as zenoh's does; a build without that
/// policy ends the open, as zenoh-pico's does (the test below).
#[cfg(feature = "local-subscriber")]
#[test]
fn a_peer_or_router_with_no_endpoint_opens_alone_and_hears_itself() {
    // A build without the router node refuses a router
    // (`a_router_is_refused_by_a_build_without_the_router_node`).
    let modes: &[&str] = if cfg!(all(
        feature = "router-node",
        any(feature = "engine-tokio", feature = "listen-in-background")
    )) {
        &["peer", "router"]
    } else {
        &["peer"]
    };
    for &mode in modes {
        let mut config = stated(mode, None, None);
        if mode == "router" {
            config.push(("listen/endpoints", String::from("[]")));
        }
        // SAFETY: fresh config and session.
        let (rc, session) = unsafe { open_with(&config) };
        assert_eq!(rc, Z_OK, "a {mode} with no endpoint opens");
        // SAFETY: the session is live; `ctx` is freed after it closes.
        let (hits, ctx) = unsafe { count_samples(&session) };
        // SAFETY: the session is live.
        assert!(
            unsafe { put_until_it_arrives(&session, &hits) },
            "a {mode} that opened alone did not deliver to its own subscriber"
        );
        // SAFETY: the session is live and owned here.
        unsafe {
            close_session(session);
            drop(Box::from_raw(ctx));
        }
    }
}

/// A router with nothing to listen on, dial or scout, in a cooperative build without the
/// `listen-in-background` policy, ends its open with `Z_ENETWORK`, as zenoh-pico's open fails when
/// it is left with nothing to open (`vendor/zenoh-pico/src/net/session.c` @
/// `_Z_ERROR("Failed to establish primary transport via listen or connect locators");`): it is not
/// opened as a router no node can reach. Turned red by an open that starts it alone without the
/// policy.
#[cfg(all(
    feature = "router-node",
    not(feature = "engine-tokio"),
    not(feature = "listen-in-background")
))]
#[test]
fn a_router_with_nothing_to_open_ends_its_open_without_listen_in_background() {
    let mut config = stated("router", None, None);
    config.push(("listen/endpoints", String::from("[]")));
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&config) };
    // SAFETY: a gravestone drops as a no-op, a live session closes.
    unsafe { close_session(session) };
    assert_eq!(rc, Z_ENETWORK, "a router with nothing to open");
}

/// A build without `router-node` has no router to open: `mode: "router"` is refused as a role the
/// build does not carry (`Z_EINVAL`), and is not opened as a session that announces the role and
/// forwards nothing. Only a cooperative build lacks the node: the tokio engine runs it alone. A
/// peer of the same document opens. Turned red by a router's open that returns `Z_OK`.
#[cfg(not(feature = "router-node"))]
#[test]
fn a_router_is_refused_by_a_build_without_the_router_node() {
    let mut router = stated("router", Some(free_port()), None);
    // A router stamps by default, which a build without a clock refuses first.
    router.push(("timestamping/enabled", String::from("false")));
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&router) };
    assert_eq!(rc, Z_EINVAL, "a router of a build without the router node");
    // SAFETY: a gravestone, which drops as a no-op.
    unsafe { close_session(session) };
    // CONTROL: the same document as a peer's opens.
    let mut peer = stated("peer", Some(free_port()), None);
    peer.push(("timestamping/enabled", String::from("false")));
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&peer) };
    assert_eq!(rc, Z_OK, "a peer of the same build");
    // SAFETY: a live session this test opened.
    unsafe { close_session(session) };
}

/// A router opened through the C ABI in a build with `router-node` forwards: of two clients that
/// dial it and cannot reach each other, what one puts reaches the subscriber of the other. The
/// registry of faces joins no two of the faces it holds, so a router that was one would deliver
/// nothing.
#[cfg(feature = "router-node")]
#[test]
fn a_router_opened_through_the_c_abi_forwards_between_its_clients() {
    let port_router = free_port();
    // SAFETY: fresh configs and sessions.
    let (rc, router) = unsafe { open_with(&stated("router", Some(port_router), None)) };
    assert_eq!(rc, Z_OK, "the router opens");
    let (rc, subscriber_client) = unsafe { open_with(&stated("client", None, Some(port_router))) };
    assert_eq!(rc, Z_OK, "a client dials the router");
    let (rc, putter_client) = unsafe { open_with(&stated("client", None, Some(port_router))) };
    assert_eq!(rc, Z_OK, "another client dials the router");
    // SAFETY: the sessions are live; the context is freed after them.
    unsafe {
        let (hits, ctx) = count_samples(&subscriber_client);
        assert!(
            put_until_it_arrives(&putter_client, &hits),
            "what one client put never reached the other through the router"
        );
        close_session(putter_client);
        close_session(subscriber_client);
        close_session(router);
        drop(Box::from_raw(ctx));
    }
}

/// A router that states an empty `listen/endpoints` and dials a peer opens, and the peer it dials
/// attaches: what the peer puts reaches the router's subscriber. Nothing to listen on leaves the
/// router its dial role alone, as zenoh's router opens on no listener and connects to the peers it
/// is told of (`zenoh/src/net/runtime/orchestrator.rs` @ `self.connect_peers(&peers, false).await?;`).
/// Runs on both engines, the tokio node the control. Turned red by an open that refuses a router
/// with no listener while it has an endpoint to dial, or by a dial that does not join the face.
#[cfg(feature = "router-node")]
#[test]
fn a_router_with_nothing_to_listen_on_opens_and_the_peer_it_dials_attaches() {
    let port_peer = free_port();
    // SAFETY: fresh configs and sessions.
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), None)) };
    assert_eq!(rc, Z_OK, "the peer opens on its listener");
    let mut router = stated("router", None, Some(port_peer));
    router.push(("listen/endpoints", String::from("[]")));
    // SAFETY: a fresh config and session.
    let (rc, router) = unsafe { open_with(&router) };
    assert_eq!(
        rc, Z_OK,
        "a router with nothing to listen on that dials a peer opens"
    );
    // SAFETY: the sessions are live; the context is freed after them.
    unsafe {
        let (hits, ctx) = count_samples(&router);
        assert!(
            put_until_it_arrives(&peer, &hits),
            "what the peer put never reached the router that dialled it"
        );
        close_session(router);
        close_session(peer);
        drop(Box::from_raw(ctx));
    }
}

/// On the cooperative engine the session is the router, and a router asked to aggregate the
/// session's declarations opens through the C ABI and keeps them, as a peer does: its router hosts
/// each aggregate as one subscriber. The CONTROL is the same router without the key.
#[cfg(all(feature = "router-node", feature = "os-host"))]
#[test]
fn a_cooperative_router_asked_to_aggregate_opens_as_a_peer_does() {
    let aggregation = r#"{ subscribers: ["wz/session-roles/**"] }"#;
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&stated("router", Some(free_port()), None)) };
    assert_eq!(rc, Z_OK, "CONTROL: the same router without the key opens");
    // SAFETY: a live session this test opened.
    unsafe { close_session(session) };
    let mut router = stated("router", Some(free_port()), None);
    router.push(("aggregation", aggregation.to_owned()));
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&router) };
    assert_eq!(rc, Z_OK, "a router asked to aggregate its declarations");
    // SAFETY: a live session this test opened.
    unsafe { close_session(session) };
    let mut peer = stated("peer", Some(free_port()), None);
    peer.push(("aggregation", aggregation.to_owned()));
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&peer) };
    assert_eq!(rc, Z_OK, "a peer asked to aggregate its declarations");
    // SAFETY: a live session this test opened.
    unsafe { close_session(session) };
}

/// A client fails its open when it has nothing to dial, whether or not it states a listener:
/// zenoh's `start_client` bails once scouting is off and no peer is stated.
#[test]
fn a_client_with_nothing_to_dial_fails_its_open_listener_or_not() {
    // SAFETY: fresh configs and sessions.
    let (bare, a) = unsafe { open_with(&stated("client", None, None)) };
    let (listening, b) = unsafe { open_with(&stated("client", Some(free_port()), None)) };
    assert_eq!(bare, Z_ENETWORK, "a client with no endpoint");
    assert_eq!(listening, Z_ENETWORK, "a client with only a listener");
    // SAFETY: two gravestones, which drop as no-ops.
    unsafe {
        close_session(a);
        close_session(b);
    }
}

/// A south kept apart by subregions is placed by a node, and a build without `router-node` opens
/// the registry of faces alone and holds none: the open of a peer is refused by the key (a
/// router's is refused by its role first, as the test above holds), and a document that states
/// the preset (or no `gateway` at all) opens as before.
#[cfg(not(feature = "router-node"))]
#[test]
fn a_gateway_south_of_subregions_is_refused_and_the_preset_is_not() {
    let subregions = r#"{ south: [ { filters: [ { modes: ["peer"] } ] } ] }"#;
    let mut entries = stated("peer", Some(free_port()), None);
    entries.push(("gateway", subregions.to_owned()));
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&entries) };
    assert_eq!(rc, Z_EINVAL, "a peer that partitions its south");
    // SAFETY: a gravestone, which drops as a no-op.
    unsafe { close_session(session) };
    let mut preset = stated("peer", Some(free_port()), None);
    preset.push(("gateway", r#"{ south: "auto" }"#.to_owned()));
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&preset) };
    assert_eq!(rc, Z_OK, "the preset places a remote by its role alone");
    // SAFETY: a live session this test opened.
    unsafe { close_session(session) };
}

/// The resource snapshot of a node counts the messages its faces received: the node a peer dials
/// reads the handshake of that peer, as the registry's session does.
///
/// The only test of this executable that polls, because the sampler is the process's: the first
/// poll takes a snapshot and a second one finds none due until the period has passed.
#[cfg(all(feature = "router-node", feature = "resource-snapshot"))]
#[test]
fn a_node_counts_the_messages_its_faces_received_for_a_snapshot() {
    use wz_capi_c::snapshot::{
        wz_capi_c_snapshot_poll, wz_capi_c_snapshot_read, wz_capi_c_snapshot_size,
    };
    use wz_session_core::caps::{SNAPSHOT_HISTOGRAM_BUCKETS, SNAPSHOT_PERIOD_MS};
    use wz_session_core::resource_snapshot::Snapshot;

    let port = free_port();
    let mut node_entries = stated("router", Some(port), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["peer"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions, each loaned for one call and closed at the end.
    unsafe {
        let (rc, node) = open_with(&node_entries);
        assert_eq!(
            rc, Z_OK,
            "a router that partitions its south opens as a node"
        );
        // The dialler's open returns once the node has answered its handshake, which the node's
        // face counted when it received it.
        let (rc, dialler) = open_with(&stated("peer", None, Some(port)));
        assert_eq!(rc, Z_OK, "a peer dials the node");

        let read_latest = || {
            let mut bytes = vec![0u8; wz_capi_c_snapshot_size()];
            let mut length = 0usize;
            assert_eq!(
                wz_capi_c_snapshot_read(bytes.as_mut_ptr(), bytes.len(), &mut length),
                Z_OK
            );
            Snapshot::<SNAPSHOT_HISTOGRAM_BUCKETS>::from_bytes(&bytes[..length])
                .expect("the record decodes")
        };
        assert_eq!(
            wz_capi_c_snapshot_poll(z_session_loan(&*node)),
            1,
            "the first poll of a node takes a snapshot"
        );
        let mut snapshot = read_latest();
        // The node holds the face only after it has sent its answer, as upstream's acceptor puts
        // the transport in its table after its OpenAck (`io/zenoh-transport/src/unicast/manager.rs`
        // @ `guard.insert(config.zid, t.clone());`), so the dialler's open can return while the
        // node's view holds no face yet: snapshots follow a period apart until it does.
        let deadline = Instant::now() + Duration::from_secs(10);
        while snapshot.messages < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(SNAPSHOT_PERIOD_MS as u64 + 100));
            assert_eq!(
                wz_capi_c_snapshot_poll(z_session_loan(&*node)),
                1,
                "a period after the last, a poll takes a snapshot"
            );
            snapshot = read_latest();
        }
        assert!(
            snapshot.messages >= 2,
            "the node's face received the dialler's handshake and the snapshot counted it: \
             {snapshot:?}"
        );

        // The face goes. What it received was counted and stays counted: the router keeps a
        // ledger of the faces that are gone, and a count that fell when its face went would read
        // as a node that received fewer messages than it had. No door of the node says when the
        // face is gone (the peers enumeration is a registry's), so three snapshots follow the
        // close, a period apart, and the node's own face loop has long dealt with it by the first.
        close_session(dialler);
        let mut before = snapshot.messages;
        for round in 1..=3 {
            std::thread::sleep(Duration::from_millis(SNAPSHOT_PERIOD_MS as u64 + 100));
            assert_eq!(
                wz_capi_c_snapshot_poll(z_session_loan(&*node)),
                1,
                "a period after the last, a poll takes a snapshot (round {round})"
            );
            let after = read_latest().messages;
            assert!(
                after >= before,
                "the messages a node counted fell from {before} to {after} after the face that \
                 sent them went (round {round})"
            );
            before = after;
        }
        close_session(node);
    }
}

/// A build with `router-node` opens a config that keeps its south apart as the node that places a
/// remote by it, and the handle of that session is answered where the node carries the operation
/// (the id, the closing) and by `Z_EUNAVAILABLE` where it does not yet: a `z_put` through it is
/// neither a put that vanishes nor a handle taken for one that is not there (`Z_ENULL`).
///
/// A client that is told no router scouts for one, which no node carries, so it is still refused
/// by the key; the preset opens as it did.
#[cfg(feature = "router-node")]
#[test]
fn a_gateway_south_of_subregions_opens_a_node_that_carries_little_yet() {
    let subregions = r#"{ south: [ { filters: [ { modes: ["peer"] } ] } ] }"#;
    for mode in ["peer", "router"] {
        let mut entries = stated(mode, Some(free_port()), None);
        entries.push(("gateway", subregions.to_owned()));
        // SAFETY: a fresh config and session.
        let (rc, mut session) = unsafe { open_with(&entries) };
        assert_eq!(
            rc, Z_OK,
            "a {mode} that partitions its south opens as a node"
        );
        // SAFETY: a live session this test opened, loaned for each call.
        unsafe {
            let id = z_info_zid(z_session_loan(&*session));
            assert!(
                id.id.iter().any(|byte| *byte != 0),
                "the node has its own id ({mode})"
            );
            assert!(!z_session_is_closed(z_session_loan(&*session)));
            assert_eq!(
                z_close(z_session_loan_mut(&mut *session), std::ptr::null_mut()),
                Z_OK
            );
            assert!(
                z_session_is_closed(z_session_loan(&*session)),
                "closed ({mode})"
            );
            close_session(session);
        }
    }
    // A client that is told no router: it scouts for one, and no node carries that.
    let client = vec![
        ("mode", String::from("\"client\"")),
        ("gateway", subregions.to_owned()),
    ];
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&client) };
    assert_eq!(
        rc, Z_EINVAL,
        "a client that scouts and partitions its south"
    );
    // SAFETY: a gravestone, which drops as a no-op.
    unsafe { close_session(session) };
    let mut preset = stated("peer", Some(free_port()), None);
    preset.push(("gateway", r#"{ south: "auto" }"#.to_owned()));
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe { open_with(&preset) };
    assert_eq!(rc, Z_OK, "the preset places a remote by its role alone");
    // SAFETY: a live session this test opened.
    unsafe {
        assert_eq!(
            put_rc(&session),
            Z_OK,
            "the registry of faces carries the put"
        );
        close_session(session);
    }
}

/// A node opened through the C ABI puts and subscribes: a registry peer that dials it hears what
/// the node puts, and the node's subscriber hears what that peer puts.
#[cfg(feature = "router-node")]
#[test]
fn a_node_opened_through_the_c_abi_puts_and_subscribes() {
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    // SAFETY: both sessions are live; the contexts are freed after them.
    let ((hits_node, ctx_node), (hits_peer, ctx_peer)) =
        unsafe { (count_samples(&node), count_samples(&peer)) };
    // SAFETY: both sessions are live.
    unsafe {
        assert!(
            put_until_it_arrives(&node, &hits_peer),
            "what the node put never reached the peer"
        );
        assert!(
            put_until_it_arrives(&peer, &hits_node),
            "what the peer put never reached the node's subscriber"
        );
    }
    // SAFETY: both sessions are live and owned here; the contexts are freed after them.
    unsafe {
        close_session(node);
        close_session(peer);
        drop(Box::from_raw(ctx_node));
        drop(Box::from_raw(ctx_peer));
    }
}

/// A node stamps a timestamp with the session's own id and the wall clock, and a key declared on
/// it is the key it names: a put by the declared key reaches a registry peer that dials the node
/// and subscribes to that key, and undeclaring it is no error.
#[cfg(feature = "router-node")]
#[test]
fn a_node_stamps_a_timestamp_and_declares_a_key() {
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    // SAFETY: both sessions are live; the context is freed after them.
    let (hits_peer, ctx_peer) = unsafe { count_samples(&peer) };
    // SAFETY: the node is live, and every handle below is this test's own.
    unsafe {
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        assert_eq!(z_timestamp_new(&mut stamp, z_session_loan(&*node)), Z_OK);
        assert_eq!(
            z_timestamp_id(&stamp).id,
            z_info_zid(z_session_loan(&*node)).id,
            "the stamp names the node that minted it"
        );
        // The wall clock, as the registry's stamp: seconds since 1970 in the high half.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after 1970")
            .as_secs();
        let seconds = z_timestamp_ntp64_time(&stamp) >> 32;
        assert!(
            seconds.abs_diff(now) <= 5,
            "the stamp reads the wall clock: {seconds} against {now}"
        );

        let ke = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
        let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_declare_keyexpr(
                z_session_loan(&*node),
                &mut declared,
                z_view_keyexpr_loan(&view)
            ),
            Z_OK
        );
        assert!(
            z_keyexpr_equals(z_keyexpr_loan(&declared), z_view_keyexpr_loan(&view)),
            "the declared key is the key it names"
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while hits_peer.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            let text = CString::new("declared").unwrap();
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
            assert_eq!(
                z_put(
                    z_session_loan(&*node),
                    z_keyexpr_loan(&declared),
                    (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            hits_peer.load(Ordering::SeqCst) > 0,
            "a put by the declared key never reached the peer"
        );
        assert_eq!(
            z_undeclare_keyexpr(
                z_session_loan(&*node),
                (&mut declared as *mut z_owned_keyexpr_t).cast::<z_moved_keyexpr_t>()
            ),
            Z_OK
        );
    }
    // SAFETY: both sessions are live and owned here; the context is freed after them.
    unsafe {
        close_session(node);
        close_session(peer);
        drop(Box::from_raw(ctx_peer));
    }
}

/// A publisher declared on a node publishes as the node does: a registry peer that dials it hears
/// what the publisher puts, the publisher answers its key and an id of the node's session, a delete
/// goes out, and the publisher is let go.
#[cfg(feature = "router-node")]
#[test]
fn a_publisher_declared_on_a_node_publishes() {
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    // SAFETY: both sessions are live; the context is freed after them.
    let (hits_peer, ctx_peer) = unsafe { count_samples(&peer) };
    // SAFETY: the node is live.
    unsafe {
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*node),
                &mut publisher,
                z_view_keyexpr_loan(&view),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a publisher is declared on the node"
        );
        let loaned = z_publisher_loan(&publisher);
        assert!(
            z_keyexpr_equals(z_publisher_keyexpr(loaned), z_view_keyexpr_loan(&view)),
            "the publisher answers its key"
        );
        // `z_publisher_id` is unstable API, which a build may leave out.
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        {
            let id = z_publisher_id(loaned);
            assert_eq!(
                id.zid.id,
                z_info_zid(z_session_loan(&*node)).id,
                "the publisher is an entity of the node's session"
            );
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while hits_peer.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            let text = CString::new("publisher").unwrap();
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
            assert_eq!(
                z_publisher_put(
                    loaned,
                    (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            hits_peer.load(Ordering::SeqCst) > 0,
            "what the node's publisher put never reached the peer"
        );
        assert_eq!(z_publisher_delete(loaned, std::ptr::null_mut()), Z_OK);
        assert_eq!(
            z_undeclare_publisher((&mut publisher as *mut z_owned_publisher_t).cast()),
            Z_OK
        );
        close_session(node);
        close_session(peer);
        drop(Box::from_raw(ctx_peer));
    }
}

/// The queryable handler of the node tests: count the query and answer it once.
#[cfg(feature = "router-node")]
unsafe extern "C" fn on_query_answer(query: *mut z_loaned_query_t, ctx: *mut c_void) {
    (*(ctx as *const CountCtx))
        .hits
        .fetch_add(1, Ordering::SeqCst);
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    if z_view_keyexpr_from_str(&mut view, ke.as_ptr()) != Z_OK {
        return;
    }
    let body = CString::new("answer").unwrap();
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    if z_bytes_copy_from_str(&mut payload, body.as_ptr()) != Z_OK {
        return;
    }
    let _ = z_query_reply(
        query,
        z_view_keyexpr_loan(&view),
        (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
        std::ptr::null_mut(),
    );
}

/// The reply handler of the node tests: count the reply.
#[cfg(feature = "router-node")]
unsafe extern "C" fn on_reply_hit(_reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
    (*(ctx as *const CountCtx))
        .hits
        .fetch_add(1, Ordering::SeqCst);
}

/// Declare a queryable on [`KEYEXPR`] that counts the queries it is handed and answers each.
#[cfg(feature = "router-node")]
unsafe fn declare_answering(
    session: &z_owned_session_t,
) -> (z_owned_queryable_t, Arc<AtomicUsize>, *mut CountCtx) {
    let hits = Arc::new(AtomicUsize::new(0));
    let ctx = Box::into_raw(Box::new(CountCtx { hits: hits.clone() }));
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    z_closure_query(&mut closure, Some(on_query_answer), None, ctx.cast());
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    assert_eq!(
        z_declare_queryable(
            z_session_loan(session),
            &mut queryable,
            z_view_keyexpr_loan(&view),
            (&mut closure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK,
        "a queryable is declared"
    );
    (queryable, hits, ctx)
}

/// Ask [`KEYEXPR`] from `asker` until a reply has been counted (up to ten seconds), and say
/// whether one was. The context the replies are counted through is freed by the caller.
#[cfg(feature = "router-node")]
unsafe fn get_until_replied(asker: &z_owned_session_t) -> bool {
    let replies = Arc::new(AtomicUsize::new(0));
    let ctx = Box::into_raw(Box::new(CountCtx {
        hits: replies.clone(),
    }));
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    let deadline = Instant::now() + Duration::from_secs(10);
    while replies.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        z_closure_reply(&mut closure, Some(on_reply_hit), None, ctx.cast());
        assert_eq!(
            z_get(
                z_session_loan(asker),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let replied = replies.load(Ordering::SeqCst) > 0;
    // The closure of the last get may still be held by a query under way; its context is
    // leaked rather than freed under it.
    replied
}

/// Ask [`KEYEXPR`] through `querier` until a reply has been counted (up to ten seconds), and say
/// whether one was.
#[cfg(feature = "router-node")]
unsafe fn querier_get_until_replied(querier: *const z_loaned_querier_t) -> bool {
    let replies = Arc::new(AtomicUsize::new(0));
    // Leaked rather than freed under a get that may still be under way.
    let ctx = Box::into_raw(Box::new(CountCtx {
        hits: replies.clone(),
    }));
    let deadline = Instant::now() + Duration::from_secs(10);
    while replies.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        z_closure_reply(&mut closure, Some(on_reply_hit), None, ctx.cast());
        assert_eq!(
            z_querier_get(
                querier,
                std::ptr::null(),
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    replies.load(Ordering::SeqCst) > 0
}

/// Ask the liveliness of [`KEYEXPR`] from `asker` until a token has been counted (up to ten
/// seconds), and say whether one was.
#[cfg(feature = "router-node")]
unsafe fn liveliness_get_until_replied(asker: &z_owned_session_t) -> bool {
    let replies = Arc::new(AtomicUsize::new(0));
    // Leaked rather than freed under a get that may still be under way.
    let ctx = Box::into_raw(Box::new(CountCtx {
        hits: replies.clone(),
    }));
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    let deadline = Instant::now() + Duration::from_secs(10);
    while replies.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        z_closure_reply(&mut closure, Some(on_reply_hit), None, ctx.cast());
        assert_eq!(
            z_liveliness_get(
                z_session_loan(asker),
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    replies.load(Ordering::SeqCst) > 0
}

/// Declare a liveliness token on [`KEYEXPR`].
#[cfg(feature = "router-node")]
unsafe fn declare_token(session: &z_owned_session_t) -> z_owned_liveliness_token_t {
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
    assert_eq!(
        z_liveliness_declare_token(
            z_session_loan(session),
            &mut token,
            z_view_keyexpr_loan(&view),
            std::ptr::null(),
        ),
        Z_OK,
        "a token is declared"
    );
    token
}

/// What the subscriber of the shared-memory test counts: the samples it is handed, and those whose
/// payload is a chunk of shared memory.
#[cfg(all(
    feature = "router-node",
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
struct ShmCtx {
    seen: Arc<AtomicUsize>,
    in_shm: Arc<AtomicUsize>,
}

#[cfg(all(
    feature = "router-node",
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
unsafe extern "C" fn on_sample_shm(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const ShmCtx);
    ctx.seen.fetch_add(1, Ordering::SeqCst);
    let mut loaned: *const wz_capi_c::shm::z_loaned_shm_t = std::ptr::null();
    if wz_capi_c::shm::z_bytes_as_loaned_shm(
        wz_capi_c::sample::z_sample_payload(sample),
        &mut loaned,
    ) == Z_OK
    {
        ctx.in_shm.fetch_add(1, Ordering::SeqCst);
    }
}

/// A put whose payload is a chunk of shared memory, made on a node, reaches a registry peer that
/// dials it as a chunk of shared memory (the descriptor crossed, not a copy of the bytes), which
/// is what the registry's put does for a face that negotiated shared memory.
#[cfg(all(
    feature = "router-node",
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
#[test]
fn a_put_of_shared_memory_on_a_node_reaches_a_peer_as_shared_memory() {
    use wz_capi_c::shm::{
        z_buf_layout_alloc_result_t, z_bytes_from_shm_mut, z_moved_shm_mut_t,
        z_moved_shm_provider_t, z_owned_shm_provider_t, z_shm_mut_data_mut, z_shm_mut_loan_mut,
        z_shm_provider_alloc, z_shm_provider_default_new, z_shm_provider_drop, z_shm_provider_loan,
        ZC_BUF_LAYOUT_ALLOC_STATUS_OK,
    };
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    // SAFETY: both sessions are live; the contexts are leaked or freed after them.
    unsafe {
        let seen = Arc::new(AtomicUsize::new(0));
        let in_shm = Arc::new(AtomicUsize::new(0));
        let ctx = Box::into_raw(Box::new(ShmCtx {
            seen: seen.clone(),
            in_shm: in_shm.clone(),
        }));
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        z_closure_sample(&mut closure, Some(on_sample_shm), None, ctx.cast());
        let ke = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*peer),
                &mut sub,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );

        let mut provider: z_owned_shm_provider_t = std::mem::zeroed();
        assert_eq!(z_shm_provider_default_new(&mut provider, 1 << 16), Z_OK);
        let deadline = Instant::now() + Duration::from_secs(10);
        while in_shm.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            let mut alloc: z_buf_layout_alloc_result_t = std::mem::zeroed();
            z_shm_provider_alloc(&mut alloc, z_shm_provider_loan(&provider), 5);
            assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
            std::ptr::copy_nonoverlapping(
                b"chunk".as_ptr(),
                z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
                5,
            );
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(
                z_bytes_from_shm_mut(
                    &mut payload,
                    (&mut alloc.buf as *mut wz_capi_c::shm::z_owned_shm_mut_t)
                        .cast::<z_moved_shm_mut_t>(),
                ),
                Z_OK
            );
            assert_eq!(
                z_put(
                    z_session_loan(&*node),
                    z_view_keyexpr_loan(&view),
                    (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            seen.load(Ordering::SeqCst) > 0,
            "what the node put never reached the peer"
        );
        assert!(
            in_shm.load(Ordering::SeqCst) > 0,
            "the peer was handed the bytes of the put and not the chunk of shared memory"
        );
        z_shm_provider_drop(
            (&mut provider as *mut z_owned_shm_provider_t).cast::<z_moved_shm_provider_t>(),
        );
        close_session(node);
        close_session(peer);
    }
}

/// A node has a shared-memory provider of its own, as the registry has: `z_obtain_shm_provider`
/// answers ready (it waits for the build), a chunk allocated from that provider and put by the
/// node reaches a registry peer as a chunk of shared memory, and a session opened with shared
/// memory off says the provider is disabled.
#[cfg(all(
    feature = "router-node",
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
#[test]
fn a_node_obtains_its_own_shared_memory_provider() {
    use wz_capi_c::shm::{
        z_buf_layout_alloc_result_t, z_bytes_from_shm_mut, z_moved_shared_shm_provider_t,
        z_moved_shm_mut_t, z_obtain_shm_provider, z_owned_shared_shm_provider_t,
        z_shared_shm_provider_drop, z_shared_shm_provider_loan, z_shared_shm_provider_loan_as,
        z_shm_mut_data_mut, z_shm_mut_loan_mut, z_shm_provider_alloc, z_shm_provider_state,
        ZC_BUF_LAYOUT_ALLOC_STATUS_OK, Z_SHM_PROVIDER_STATE_DISABLED, Z_SHM_PROVIDER_STATE_READY,
    };
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    let mut off_entries = stated("peer", Some(free_port()), None);
    off_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    off_entries.push(("transport/shared_memory/enabled", "false".to_owned()));
    // SAFETY: a fresh config and session.
    let (rc, off) = unsafe { open_with(&off_entries) };
    assert_eq!(rc, Z_OK, "a node with shared memory off opens");
    // SAFETY: the sessions are live; the context is leaked rather than freed under a delivery.
    unsafe {
        let mut state: z_shm_provider_state = -1;
        let mut obtained: z_owned_shared_shm_provider_t = std::mem::zeroed();
        assert_eq!(
            z_obtain_shm_provider(z_session_loan(&*off), true, &mut obtained, &mut state),
            Z_EUNAVAILABLE
        );
        assert_eq!(
            state, Z_SHM_PROVIDER_STATE_DISABLED,
            "shared memory off is a provider that is disabled"
        );

        let seen = Arc::new(AtomicUsize::new(0));
        let in_shm = Arc::new(AtomicUsize::new(0));
        let ctx = Box::into_raw(Box::new(ShmCtx {
            seen: seen.clone(),
            in_shm: in_shm.clone(),
        }));
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        z_closure_sample(&mut closure, Some(on_sample_shm), None, ctx.cast());
        let ke = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*peer),
                &mut sub,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );

        assert_eq!(
            z_obtain_shm_provider(z_session_loan(&*node), true, &mut obtained, &mut state),
            Z_OK
        );
        assert_eq!(
            state, Z_SHM_PROVIDER_STATE_READY,
            "the node's provider is ready"
        );
        let provider = z_shm_provider_loan_of(&obtained);
        let deadline = Instant::now() + Duration::from_secs(10);
        while in_shm.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            let mut alloc: z_buf_layout_alloc_result_t = std::mem::zeroed();
            z_shm_provider_alloc(&mut alloc, provider, 5);
            assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
            std::ptr::copy_nonoverlapping(
                b"chunk".as_ptr(),
                z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
                5,
            );
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(
                z_bytes_from_shm_mut(
                    &mut payload,
                    (&mut alloc.buf as *mut wz_capi_c::shm::z_owned_shm_mut_t)
                        .cast::<z_moved_shm_mut_t>(),
                ),
                Z_OK
            );
            assert_eq!(
                z_put(
                    z_session_loan(&*node),
                    z_view_keyexpr_loan(&view),
                    (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            in_shm.load(Ordering::SeqCst) > 0,
            "a chunk of the node's own provider did not reach the peer as shared memory"
        );
        z_shared_shm_provider_drop(
            (&mut obtained as *mut z_owned_shared_shm_provider_t)
                .cast::<z_moved_shared_shm_provider_t>(),
        );
        close_session(node);
        close_session(peer);
        close_session(off);
    }

    /// The provider an owned shared provider is, loaned for an allocation.
    unsafe fn z_shm_provider_loan_of(
        owned: &z_owned_shared_shm_provider_t,
    ) -> *const wz_capi_c::shm::z_loaned_shm_provider_t {
        z_shared_shm_provider_loan_as(z_shared_shm_provider_loan(owned))
    }
}

/// A queryable handler that holds the query for a few seconds before it answers, so that a get on
/// it stays under way long enough to be cancelled.
#[cfg(all(feature = "router-node", not(feature = "zenoh-c-no-unstable-api")))]
unsafe extern "C" fn on_query_slowly(query: *mut z_loaned_query_t, ctx: *mut c_void) {
    (*(ctx as *const CountCtx))
        .hits
        .fetch_add(1, Ordering::SeqCst);
    std::thread::sleep(Duration::from_secs(4));
    let _ = query;
}

/// The drop handler of a get's closure: the get is over.
#[cfg(all(feature = "router-node", not(feature = "zenoh-c-no-unstable-api")))]
unsafe extern "C" fn on_get_over(ctx: *mut c_void) {
    (*(ctx as *const CountCtx))
        .hits
        .fetch_add(1, Ordering::SeqCst);
}

/// A get on a node is ended by the token it was made with: a registry peer's queryable holds the
/// query for four seconds, and the cancel of the token ends the get at once, with the closure's
/// `drop(context)` run before the cancel returns.
#[cfg(all(feature = "router-node", not(feature = "zenoh-c-no-unstable-api")))]
#[test]
fn a_get_on_a_node_is_ended_by_its_cancellation_token() {
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    // SAFETY: both sessions are live; the contexts are leaked or freed after them.
    unsafe {
        // The peer's queryable holds each query for four seconds.
        let handled = Arc::new(AtomicUsize::new(0));
        let handled_ctx = Box::into_raw(Box::new(CountCtx {
            hits: handled.clone(),
        }));
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut closure: z_owned_closure_query_t = std::mem::zeroed();
        z_closure_query(
            &mut closure,
            Some(on_query_slowly),
            None,
            handled_ctx.cast(),
        );
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*peer),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        // The node asks only once it knows the queryable, or the query would end at once for
        // want of one.
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                z_session_loan(&*node),
                &mut querier,
                z_view_keyexpr_loan(&view),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        assert!(
            eventually(|| {
                let mut status: z_matching_status_t = std::mem::zeroed();
                assert_eq!(
                    z_querier_get_matching_status(z_querier_loan(&querier), &mut status),
                    Z_OK
                );
                status.matching
            }),
            "the node never learned of the peer's queryable"
        );

        // The get takes the token it is handed; the program keeps a clone, which shares the flag,
        // to cancel by.
        let mut token: z_owned_cancellation_token_t = std::mem::zeroed();
        assert_eq!(z_cancellation_token_new(&mut token), Z_OK);
        let mut kept: z_owned_cancellation_token_t = std::mem::zeroed();
        z_cancellation_token_clone(&mut kept, z_cancellation_token_loan(&token));
        let over = Arc::new(AtomicUsize::new(0));
        let over_ctx = Box::into_raw(Box::new(CountCtx { hits: over.clone() }));
        let mut reply_closure: z_owned_closure_reply_t = std::mem::zeroed();
        z_closure_reply(
            &mut reply_closure,
            Some(on_reply_hit),
            Some(on_get_over),
            over_ctx.cast(),
        );
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.cancellation_token = (&mut token as *mut z_owned_cancellation_token_t)
            .cast::<z_moved_cancellation_token_t>();
        assert_eq!(
            z_get(
                z_session_loan(&*node),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                (&mut reply_closure as *mut z_owned_closure_reply_t)
                    .cast::<z_moved_closure_reply_t>(),
                &mut options,
            ),
            Z_OK
        );
        assert!(
            eventually(|| handled.load(Ordering::SeqCst) > 0),
            "the peer's queryable never held the query"
        );
        assert_eq!(over.load(Ordering::SeqCst), 0, "the get is still under way");

        let started = Instant::now();
        assert_eq!(
            z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut kept)),
            Z_OK
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the cancel waited for the query to run out ({:?})",
            started.elapsed()
        );
        assert_eq!(
            over.load(Ordering::SeqCst),
            1,
            "the get's closure was not let go of by the cancel"
        );

        z_cancellation_token_drop((&mut kept as *mut z_owned_cancellation_token_t).cast());
        assert_eq!(
            z_undeclare_querier((&mut querier as *mut z_owned_querier_t).cast()),
            Z_OK
        );
        assert_eq!(
            z_undeclare_queryable((&mut queryable as *mut z_owned_queryable_t).cast()),
            Z_OK
        );
        close_session(node);
        close_session(peer);
        drop(Box::from_raw(over_ctx));
    }
}

/// A get on a closed node is refused as upstream refuses a query on a closed session,
/// `Z_ESESSION_CLOSED`, and its closure is let go of within the call. The CONTROL is the same get
/// on the node while it is open, which is taken and ends with its closure let go of. Turned red
/// by the node engine's get asking on a closed node, or a door that answers its refusal `Z_OK`.
#[cfg(feature = "router-node")]
#[test]
fn a_get_on_a_closed_node_is_refused_and_its_closure_let_go_of() {
    let mut node_entries = stated("peer", Some(free_port()), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: a fresh config and session.
    let (rc, mut node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let over = Arc::new(AtomicUsize::new(0));
    let over_ctx = Box::into_raw(Box::new(CountCtx { hits: over.clone() }));
    // SAFETY: the node is live until it is dropped below; `over_ctx` is freed after it.
    unsafe {
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let get = |node: &z_owned_session_t| {
            let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
            z_closure_reply(
                &mut closure,
                Some(on_reply_hit),
                Some(on_get_over_counted),
                over_ctx.cast(),
            );
            z_get(
                z_session_loan(node),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(get(&node), Z_OK, "CONTROL: taken");
        assert!(
            eventually(|| over.load(Ordering::SeqCst) == 1),
            "CONTROL: the taken get ends"
        );
        assert_eq!(
            z_close(z_session_loan_mut(&mut *node), std::ptr::null_mut()),
            Z_OK
        );
        assert_eq!(get(&node), Z_ESESSION_CLOSED, "a closed node");
        assert_eq!(over.load(Ordering::SeqCst), 2, "let go of within the call");
        drop(node);
        drop(Box::from_raw(over_ctx));
    }
}

/// The drop handler of a get's closure, in a build that may lack the unstable ABI.
#[cfg(feature = "router-node")]
unsafe extern "C" fn on_get_over_counted(ctx: *mut c_void) {
    (*(ctx as *const CountCtx))
        .hits
        .fetch_add(1, Ordering::SeqCst);
}

/// A queryable's hold of the query it is handed: it does not return until the test releases it.
#[cfg(feature = "router-node")]
struct HoldCtx {
    hits: AtomicUsize,
    released: std::sync::Mutex<bool>,
    release: std::sync::Condvar,
    /// Set once the handler stopped holding, released or past its bound.
    let_go: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "router-node")]
impl HoldCtx {
    fn new() -> Self {
        Self {
            hits: AtomicUsize::new(0),
            released: std::sync::Mutex::new(false),
            release: std::sync::Condvar::new(),
            let_go: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.release.notify_all();
    }
}

/// A queryable handler that holds the query until the test releases it, answering nothing. The
/// bound only keeps a broken run from hanging; no claim reads it.
#[cfg(feature = "router-node")]
unsafe extern "C" fn on_query_held(_query: *mut z_loaned_query_t, ctx: *mut c_void) {
    let hold = &*(ctx as *const HoldCtx);
    hold.hits.fetch_add(1, Ordering::SeqCst);
    let released = hold.released.lock().unwrap();
    let _released = hold
        .release
        .wait_timeout_while(released, Duration::from_secs(60), |released| !*released)
        .unwrap();
    hold.let_go.store(true, Ordering::SeqCst);
}

/// Open an asker, a node or a registry peer, and a registry peer that dials it, which holds a
/// queryable on [`KEYEXPR`] calling `on_query` with `ctx`; and declare a querier on the asker
/// that has learned of the queryable.
#[cfg(feature = "router-node")]
unsafe fn asker_and_answering_peer(
    node_asks: bool,
    on_query: unsafe extern "C" fn(*mut z_loaned_query_t, *mut c_void),
    ctx: *mut c_void,
) -> (Opened, Opened, z_owned_queryable_t, z_owned_querier_t) {
    let (port_asker, port_peer) = (free_port(), free_port());
    let mut asker_entries = stated("peer", Some(port_asker), None);
    if node_asks {
        asker_entries.push((
            "gateway",
            r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
        ));
    }
    let (rc, asker) = open_with(&asker_entries);
    assert_eq!(rc, Z_OK, "the asker opens (node: {node_asks})");
    let (rc, peer) = open_with(&stated("peer", Some(port_peer), Some(port_asker)));
    assert_eq!(rc, Z_OK, "a registry peer dials the asker");
    let key = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    z_closure_query(&mut closure, Some(on_query), None, ctx);
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    assert_eq!(
        z_declare_queryable(
            z_session_loan(&*peer),
            &mut queryable,
            z_view_keyexpr_loan(&view),
            (&mut closure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    let mut querier: z_owned_querier_t = std::mem::zeroed();
    assert_eq!(
        z_declare_querier(
            z_session_loan(&*asker),
            &mut querier,
            z_view_keyexpr_loan(&view),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    assert!(
        eventually(|| {
            let mut status: z_matching_status_t = std::mem::zeroed();
            assert_eq!(
                z_querier_get_matching_status(z_querier_loan(&querier), &mut status),
                Z_OK
            );
            status.matching
        }),
        "the asker never learned of the peer's queryable (node: {node_asks})"
    );
    (asker, peer, queryable, querier)
}

/// A querier's undeclaration ends the gets it asked that are still pending, as upstream's removes
/// its querier's pending queries: the peer's queryable holds the query until the test releases
/// it, which it does only after the undeclaration has returned, so a get ended by the
/// undeclaration is let go of while the query is still held, for a querier of a node and one of
/// a registry peer alike. The CONTROL is the get still under way, its closure held, once the
/// queryable holds its query. Turned red by a querier get not asked for its querier
/// (`querier::owner_of`), or an undeclaration that ends none of its gets; one that waited for the
/// query instead would find it held, and return only once the handler gave up its hold.
#[cfg(feature = "router-node")]
#[test]
fn a_queriers_undeclaration_ends_the_gets_it_asked() {
    for node_asks in [true, false] {
        let hold: &'static HoldCtx = Box::leak(Box::new(HoldCtx::new()));
        let over = Arc::new(AtomicUsize::new(0));
        let over_ctx = Box::into_raw(Box::new(CountCtx { hits: over.clone() }));
        // SAFETY: the sessions are live until closed below; `hold` is leaked, so it outlives the
        // queryable's handler, and `over_ctx` is freed after both sessions closed.
        unsafe {
            let (asker, peer, mut queryable, mut querier) = asker_and_answering_peer(
                node_asks,
                on_query_held,
                core::ptr::from_ref(hold).cast_mut().cast(),
            );
            let mut reply_closure: z_owned_closure_reply_t = std::mem::zeroed();
            z_closure_reply(
                &mut reply_closure,
                Some(on_reply_hit),
                Some(on_get_over_counted),
                over_ctx.cast(),
            );
            assert_eq!(
                z_querier_get(
                    z_querier_loan(&querier),
                    std::ptr::null(),
                    (&mut reply_closure as *mut z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            assert!(
                eventually(|| hold.hits.load(Ordering::SeqCst) > 0),
                "the peer's queryable never held the query (node: {node_asks})"
            );
            assert_eq!(
                over.load(Ordering::SeqCst),
                0,
                "CONTROL: the get is still under way (node: {node_asks})"
            );

            assert_eq!(
                z_undeclare_querier((&mut querier as *mut z_owned_querier_t).cast()),
                Z_OK
            );
            assert!(
                !hold.let_go.load(Ordering::SeqCst),
                "the undeclaration returned only once the query was let go of (node: {node_asks})"
            );
            assert_eq!(
                over.load(Ordering::SeqCst),
                1,
                "the get's closure was not let go of by the undeclaration (node: {node_asks})"
            );

            hold.release();
            assert_eq!(
                z_undeclare_queryable((&mut queryable as *mut z_owned_queryable_t).cast()),
                Z_OK
            );
            close_session(asker);
            close_session(peer);
            drop(Box::from_raw(over_ctx));
        }
    }
}

/// What a reply handler that undeclares its own get's querier is handed.
#[cfg(feature = "router-node")]
struct UndeclareCtx {
    querier: *mut z_owned_querier_t,
    /// Set by the handler once its undeclaration returned.
    returned: std::sync::atomic::AtomicBool,
    over: AtomicUsize,
}

/// A reply handler that undeclares the querier whose get it answers, once, and marks its return.
#[cfg(feature = "router-node")]
unsafe extern "C" fn on_reply_undeclare(_reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const UndeclareCtx);
    if ctx.returned.load(Ordering::SeqCst) {
        return;
    }
    let _ = z_undeclare_querier(ctx.querier.cast());
    ctx.returned.store(true, Ordering::SeqCst);
}

#[cfg(feature = "router-node")]
unsafe extern "C" fn on_undeclare_over(ctx: *mut c_void) {
    (*(ctx as *const UndeclareCtx))
        .over
        .fetch_add(1, Ordering::SeqCst);
}

/// A querier undeclared from inside a reply of one of its own gets ends that get without waiting
/// for the call it is made from: the undeclaration waits for no call of its gets on a thread that
/// delivers for the querier's session, where the call waited for is its own caller, and the get's
/// closure is let go of once that call returns. For a querier of a node and one of a registry
/// peer alike. Turned red by an undeclaration that waits on its own reply's call (the engine's
/// `delivers_here` reading another thread's mark, or none), which never returns: the handler's
/// return is never marked and the closure never let go of.
#[cfg(feature = "router-node")]
#[test]
fn a_querier_undeclared_inside_its_own_gets_reply_ends_the_get_without_waiting_on_itself() {
    for node_asks in [true, false] {
        // SAFETY: the sessions are live until closed below; the querier's slot and the reply's
        // context are leaked, so a handler still blocked in a red run cannot read a freed one.
        unsafe {
            let answered = Box::into_raw(Box::new(CountCtx {
                hits: Arc::new(AtomicUsize::new(0)),
            }));
            let (asker, peer, mut queryable, querier) =
                asker_and_answering_peer(node_asks, on_query_answer, answered.cast());
            let querier = Box::into_raw(Box::new(querier));
            let ctx: &'static UndeclareCtx = Box::leak(Box::new(UndeclareCtx {
                querier,
                returned: std::sync::atomic::AtomicBool::new(false),
                over: AtomicUsize::new(0),
            }));
            let mut reply_closure: z_owned_closure_reply_t = std::mem::zeroed();
            z_closure_reply(
                &mut reply_closure,
                Some(on_reply_undeclare),
                Some(on_undeclare_over),
                core::ptr::from_ref(ctx).cast_mut().cast(),
            );
            assert_eq!(
                z_querier_get(
                    z_querier_loan(&*querier),
                    std::ptr::null(),
                    (&mut reply_closure as *mut z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            assert!(
                eventually(|| ctx.returned.load(Ordering::SeqCst)),
                "the undeclaration inside the reply never returned (node: {node_asks})"
            );
            assert!(
                eventually(|| ctx.over.load(Ordering::SeqCst) == 1),
                "the get's closure was never let go of (node: {node_asks})"
            );

            assert_eq!(
                z_undeclare_queryable((&mut queryable as *mut z_owned_queryable_t).cast()),
                Z_OK
            );
            close_session(asker);
            close_session(peer);
            drop(Box::from_raw(answered));
        }
    }
}

/// A node opened through the C ABI takes part in liveliness: its liveliness get finds the token
/// of a registry peer, its liveliness subscriber hears that token (with history), and the peer's
/// liveliness get finds the token of the node.
#[cfg(feature = "router-node")]
#[test]
fn a_node_opened_through_the_c_abi_takes_part_in_liveliness() {
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    // SAFETY: both sessions are live; the contexts are freed after them.
    unsafe {
        let mut peer_token = declare_token(&peer);
        assert!(
            liveliness_get_until_replied(&node),
            "the node's liveliness get never found the token of the peer"
        );
        // A subscriber that asks for the history is told the token that is already alive.
        let heard = Arc::new(AtomicUsize::new(0));
        let heard_ctx = Box::into_raw(Box::new(CountCtx {
            hits: heard.clone(),
        }));
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        z_closure_sample(&mut closure, Some(on_sample), None, heard_ctx.cast());
        let ke = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
        let mut options = z_liveliness_subscriber_options_t { history: true };
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&*node),
                &mut subscriber,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                &mut options,
            ),
            Z_OK,
            "a liveliness subscriber is declared on the node"
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while heard.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            heard.load(Ordering::SeqCst) > 0,
            "the node's liveliness subscriber never heard the token of the peer"
        );
        let mut node_token = declare_token(&node);
        assert!(
            liveliness_get_until_replied(&peer),
            "the peer's liveliness get never found the token of the node"
        );
        assert_eq!(
            z_liveliness_undeclare_token(
                (&mut node_token as *mut z_owned_liveliness_token_t).cast()
            ),
            Z_OK
        );
        assert_eq!(
            z_liveliness_undeclare_token(
                (&mut peer_token as *mut z_owned_liveliness_token_t).cast()
            ),
            Z_OK
        );
        assert_eq!(
            z_undeclare_subscriber((&mut subscriber as *mut z_owned_subscriber_t).cast()),
            Z_OK
        );
        close_session(node);
        close_session(peer);
        drop(Box::from_raw(heard_ctx));
    }
}

/// The matching handler of the node tests: count each time a status says something matches.
#[cfg(feature = "router-node")]
unsafe extern "C" fn on_matching(status: *const z_matching_status_t, ctx: *mut c_void) {
    if (*status).matching {
        (*(ctx as *const CountCtx))
            .hits
            .fetch_add(1, Ordering::SeqCst);
    }
}

/// Declare an owned matching listener through `declare`, counting the statuses that say something
/// matches. The context is leaked rather than freed under a delivery that may still be under way.
#[cfg(feature = "router-node")]
unsafe fn count_matching(
    declare: impl FnOnce(*mut z_owned_matching_listener_t, *mut z_moved_closure_matching_status_t) -> i8,
) -> (z_owned_matching_listener_t, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let ctx = Box::into_raw(Box::new(CountCtx { hits: hits.clone() }));
    let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
    z_closure_matching_status(&mut closure, Some(on_matching), None, ctx.cast());
    let mut listener: z_owned_matching_listener_t = std::mem::zeroed();
    assert_eq!(
        declare(
            &mut listener,
            (&mut closure as *mut z_owned_closure_matching_status_t)
                .cast::<z_moved_closure_matching_status_t>(),
        ),
        Z_OK,
        "a matching listener is declared"
    );
    (listener, hits)
}

/// Wait up to ten seconds for `check` to hold, and say whether it did.
#[cfg(feature = "router-node")]
fn eventually(check: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    check()
}

/// The matching of a node's publisher and querier: a registry peer that dials the node holds a
/// subscriber and a queryable on the key, and the node's publisher and querier on that key say
/// that something matches, by status and by listener (owned and background), while a publisher on
/// another key does not.
#[cfg(feature = "router-node")]
#[test]
fn the_matching_of_a_node_publisher_and_querier_reads_the_peer() {
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    // SAFETY: both sessions are live; the contexts are freed after them.
    unsafe {
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let other = CString::new("wz/session-roles/elsewhere").unwrap();
        let mut other_view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut other_view, other.as_ptr()),
            Z_OK
        );

        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        let mut elsewhere: z_owned_publisher_t = std::mem::zeroed();
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*node),
                &mut publisher,
                z_view_keyexpr_loan(&view),
                std::ptr::null_mut()
            ),
            Z_OK
        );
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*node),
                &mut elsewhere,
                z_view_keyexpr_loan(&other_view),
                std::ptr::null_mut()
            ),
            Z_OK
        );
        assert_eq!(
            z_declare_querier(
                z_session_loan(&*node),
                &mut querier,
                z_view_keyexpr_loan(&view),
                std::ptr::null_mut()
            ),
            Z_OK
        );
        let publisher_loaned = z_publisher_loan(&publisher);
        let elsewhere_loaned = z_publisher_loan(&elsewhere);
        let querier_loaned = z_querier_loan(&querier);

        // Listeners declared before the peer holds anything are told when it does.
        let (mut on_publisher, publisher_told) = count_matching(|listener, closure| {
            z_publisher_declare_matching_listener(publisher_loaned, listener, closure)
        });
        let (mut on_querier, querier_told) = count_matching(|listener, closure| {
            z_querier_declare_matching_listener(querier_loaned, listener, closure)
        });
        let background_told = Arc::new(AtomicUsize::new(0));
        let background_ctx = Box::into_raw(Box::new(CountCtx {
            hits: background_told.clone(),
        }));
        let mut background: z_owned_closure_matching_status_t = std::mem::zeroed();
        z_closure_matching_status(
            &mut background,
            Some(on_matching),
            None,
            background_ctx.cast(),
        );
        assert_eq!(
            z_publisher_declare_background_matching_listener(
                publisher_loaned,
                (&mut background as *mut z_owned_closure_matching_status_t)
                    .cast::<z_moved_closure_matching_status_t>(),
            ),
            Z_OK
        );

        let (_subscription_hits, subscription_ctx) = count_samples(&peer);
        let (mut peer_queryable, _handled, peer_ctx) = declare_answering(&peer);

        let status_of = |loaned| {
            let mut status: z_matching_status_t = std::mem::zeroed();
            assert_eq!(z_publisher_get_matching_status(loaned, &mut status), Z_OK);
            status.matching
        };
        assert!(
            eventually(|| status_of(publisher_loaned)),
            "the status of the node's publisher never said the peer's subscriber matches"
        );
        assert!(
            eventually(|| {
                let mut status: z_matching_status_t = std::mem::zeroed();
                assert_eq!(
                    z_querier_get_matching_status(querier_loaned, &mut status),
                    Z_OK
                );
                status.matching
            }),
            "the status of the node's querier never said the peer's queryable matches"
        );
        assert!(
            eventually(|| publisher_told.load(Ordering::SeqCst) > 0),
            "the owned listener of the node's publisher was never told"
        );
        assert!(
            eventually(|| querier_told.load(Ordering::SeqCst) > 0),
            "the owned listener of the node's querier was never told"
        );
        assert!(
            eventually(|| background_told.load(Ordering::SeqCst) > 0),
            "the background listener of the node's publisher was never told"
        );
        assert!(
            !status_of(elsewhere_loaned),
            "a publisher on a key nothing subscribes to does not match"
        );

        // Listeners declared after the peer's subscriber and queryable reached the node are told
        // by their declaration that something matches: a node's watch begins on what the router's
        // tables already hold, and its declaration returns once the handler has been told so.
        let (mut late_publisher, late_publisher_told) = count_matching(|listener, closure| {
            z_publisher_declare_matching_listener(publisher_loaned, listener, closure)
        });
        let (mut late_querier, late_querier_told) = count_matching(|listener, closure| {
            z_querier_declare_matching_listener(querier_loaned, listener, closure)
        });
        assert_eq!(
            late_publisher_told.load(Ordering::SeqCst),
            1,
            "a publisher's listener declared after the peer's subscriber was not told at once"
        );
        assert_eq!(
            late_querier_told.load(Ordering::SeqCst),
            1,
            "a querier's listener declared after the peer's queryable was not told at once"
        );
        assert_eq!(
            z_undeclare_matching_listener(
                (&mut late_publisher as *mut z_owned_matching_listener_t).cast()
            ),
            Z_OK
        );
        assert_eq!(
            z_undeclare_matching_listener(
                (&mut late_querier as *mut z_owned_matching_listener_t).cast()
            ),
            Z_OK
        );

        assert_eq!(
            z_undeclare_matching_listener(
                (&mut on_publisher as *mut z_owned_matching_listener_t).cast()
            ),
            Z_OK
        );
        assert_eq!(
            z_undeclare_matching_listener(
                (&mut on_querier as *mut z_owned_matching_listener_t).cast()
            ),
            Z_OK
        );
        assert_eq!(
            z_undeclare_publisher((&mut publisher as *mut z_owned_publisher_t).cast()),
            Z_OK
        );
        assert_eq!(
            z_undeclare_publisher((&mut elsewhere as *mut z_owned_publisher_t).cast()),
            Z_OK
        );
        assert_eq!(
            z_undeclare_querier((&mut querier as *mut z_owned_querier_t).cast()),
            Z_OK
        );
        assert_eq!(
            z_undeclare_queryable((&mut peer_queryable as *mut z_owned_queryable_t).cast()),
            Z_OK
        );
        close_session(node);
        close_session(peer);
        drop(Box::from_raw(peer_ctx));
        drop(Box::from_raw(subscription_ctx));
    }
}

/// Declare a subscriber on [`KEYEXPR`] that counts its samples, and hand back its handle so the
/// caller can undeclare it. The context must outlive `session` and be freed by the caller.
#[cfg(feature = "router-node")]
unsafe fn declare_counting_subscriber(
    session: &z_owned_session_t,
) -> (z_owned_subscriber_t, *mut CountCtx) {
    let ctx = Box::into_raw(Box::new(CountCtx {
        hits: Arc::new(AtomicUsize::new(0)),
    }));
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, Some(on_sample), None, ctx.cast());
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut sub,
            z_view_keyexpr_loan(&view),
            (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
    (sub, ctx)
}

/// Whether `check` stays false for a whole second.
#[cfg(feature = "router-node")]
fn stays_false(check: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if check() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// The matching status of a CLIENT's publisher, polled with NO matching listener declared, reads
/// what the router tells the client: false while nothing subscribes, true once another client of
/// the router subscribes to the key, whether the subscriber came after the publisher or before
/// it, and false again once the subscriber goes.
///
/// A client hears of a subscriber only through an Interest it holds, and upstream's publisher
/// sends one at its declaration (`zenoh/src/api/session.rs` @ `fn declare_publisher_inner`). A
/// publisher that asked only when a matching listener was declared polled false for ever.
#[cfg(feature = "router-node")]
#[test]
fn a_client_publisher_with_no_listener_polls_the_subscribers_the_router_holds() {
    let port_router = free_port();
    // SAFETY: fresh configs and sessions.
    let (rc, router) = unsafe { open_with(&stated("router", Some(port_router), None)) };
    assert_eq!(rc, Z_OK, "the router opens");
    let (rc, publishing) = unsafe { open_with(&stated("client", None, Some(port_router))) };
    assert_eq!(rc, Z_OK, "the publishing client dials the router");
    let (rc, subscribing) = unsafe { open_with(&stated("client", None, Some(port_router))) };
    assert_eq!(rc, Z_OK, "the subscribing client dials the router");
    // SAFETY: the sessions are live; the context is freed after them.
    unsafe {
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let declare = |publisher: &mut z_owned_publisher_t| {
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&*publishing),
                    publisher,
                    z_view_keyexpr_loan(&view),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
        };
        let matching = |publisher: &z_owned_publisher_t| {
            let mut status: z_matching_status_t = std::mem::zeroed();
            assert_eq!(
                z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status),
                Z_OK
            );
            status.matching
        };

        // The publisher comes first, and nothing subscribes yet.
        let mut first: z_owned_publisher_t = std::mem::zeroed();
        declare(&mut first);
        assert!(
            stays_false(|| matching(&first)),
            "a publisher matched while nothing subscribed to its key"
        );
        // A subscriber declared AFTER the publisher.
        let (mut subscriber, ctx) = declare_counting_subscriber(&subscribing);
        assert!(
            eventually(|| matching(&first)),
            "the status of a listener-less client publisher never saw a subscriber declared \
             after it"
        );
        assert_eq!(
            z_undeclare_publisher((&mut first as *mut z_owned_publisher_t).cast()),
            Z_OK
        );
        // A publisher declared while the subscriber already stands, with no other publisher on
        // the key holding a question it could ride.
        let mut second: z_owned_publisher_t = std::mem::zeroed();
        declare(&mut second);
        assert!(
            eventually(|| matching(&second)),
            "the status of a listener-less client publisher never saw a subscriber declared \
             before it"
        );
        // The subscriber goes.
        assert_eq!(
            z_undeclare_subscriber((&mut subscriber as *mut z_owned_subscriber_t).cast()),
            Z_OK
        );
        assert!(
            eventually(|| !matching(&second)),
            "the status of a listener-less client publisher still matched after the subscriber \
             went"
        );
        assert_eq!(
            z_undeclare_publisher((&mut second as *mut z_owned_publisher_t).cast()),
            Z_OK
        );
        close_session(subscribing);
        close_session(publishing);
        close_session(router);
        drop(Box::from_raw(ctx));
    }
}

// wz-proves: none -- a wz router and wz clients only; no foreign implementation runs.
//
/// A subscriber that goes AFTER the only publisher that asked for it is still retracted from the
/// publishing client, so a publisher declared later on the key does not match it.
///
/// The router declared the subscriber to the client for the first publisher's interest, and the
/// client keeps that declaration once the publisher ends its interest, as upstream's client
/// does. The router must keep its record of what it declared to the client past the end of that
/// interest, as upstream's broker hat does, or the subscriber's withdrawal finds nothing to
/// retract and the client matches the gone subscriber for ever. The pauses pin the order in
/// which that shows: the end of the first publisher's interest reaches the router, then the
/// withdrawal, and only then does the second publisher ask. Asked earlier, its answer would
/// re-declare the subscriber under the same id and hide the fault.
#[cfg(feature = "router-node")]
#[test]
fn a_subscriber_that_goes_after_the_publisher_that_asked_is_retracted_from_the_client() {
    let port_router = free_port();
    // SAFETY: fresh configs and sessions.
    let (rc, router) = unsafe { open_with(&stated("router", Some(port_router), None)) };
    assert_eq!(rc, Z_OK, "the router opens");
    let (rc, publishing) = unsafe { open_with(&stated("client", None, Some(port_router))) };
    assert_eq!(rc, Z_OK, "the publishing client dials the router");
    let (rc, subscribing) = unsafe { open_with(&stated("client", None, Some(port_router))) };
    assert_eq!(rc, Z_OK, "the subscribing client dials the router");
    // SAFETY: the sessions are live; the context is freed after them.
    unsafe {
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let declare = |publisher: &mut z_owned_publisher_t| {
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&*publishing),
                    publisher,
                    z_view_keyexpr_loan(&view),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
        };
        let matching = |publisher: &z_owned_publisher_t| {
            let mut status: z_matching_status_t = std::mem::zeroed();
            assert_eq!(
                z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status),
                Z_OK
            );
            status.matching
        };

        let mut first: z_owned_publisher_t = std::mem::zeroed();
        declare(&mut first);
        let (mut subscriber, ctx) = declare_counting_subscriber(&subscribing);
        assert!(
            eventually(|| matching(&first)),
            "the first publisher never saw the subscriber declared after it"
        );
        // The first publisher ends its interest, and the router reads the end.
        assert_eq!(
            z_undeclare_publisher((&mut first as *mut z_owned_publisher_t).cast()),
            Z_OK
        );
        std::thread::sleep(Duration::from_millis(500));
        // The subscriber goes while no publisher of the client asks, and its retraction reaches
        // the client.
        assert_eq!(
            z_undeclare_subscriber((&mut subscriber as *mut z_owned_subscriber_t).cast()),
            Z_OK
        );
        std::thread::sleep(Duration::from_millis(500));
        // A publisher declared now asks a router that holds no subscriber on the key.
        let mut second: z_owned_publisher_t = std::mem::zeroed();
        declare(&mut second);
        assert!(
            eventually(|| !matching(&second)),
            "a publisher declared after the subscriber went still matched it: the router never \
             retracted the subscriber it declared for an interest that had ended"
        );
        assert_eq!(
            z_undeclare_publisher((&mut second as *mut z_owned_publisher_t).cast()),
            Z_OK
        );
        close_session(subscribing);
        close_session(publishing);
        close_session(router);
        drop(Box::from_raw(ctx));
    }
}

/// A querier declared on a node asks as the node does: the queryable of a registry peer that dials
/// the node answers its gets, and the querier answers its key and an id of the node's session.
#[cfg(feature = "router-node")]
#[test]
fn a_querier_declared_on_a_node_asks() {
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    // SAFETY: both sessions are live; the context is freed after them.
    unsafe {
        let (mut peer_queryable, peer_handled, peer_ctx) = declare_answering(&peer);
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                z_session_loan(&*node),
                &mut querier,
                z_view_keyexpr_loan(&view),
                std::ptr::null_mut(),
            ),
            Z_OK,
            "a querier is declared on the node"
        );
        let loaned = z_querier_loan(&querier);
        assert!(
            z_keyexpr_equals(z_querier_keyexpr(loaned), z_view_keyexpr_loan(&view)),
            "the querier answers its key"
        );
        // `z_querier_id` is unstable API, which a build may leave out.
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        assert_eq!(
            z_querier_id(loaned).zid.id,
            z_info_zid(z_session_loan(&*node)).id,
            "the querier is an entity of the node's session"
        );
        assert!(
            querier_get_until_replied(loaned),
            "what the node's querier asked was never answered by the peer's queryable"
        );
        assert!(peer_handled.load(Ordering::SeqCst) > 0);
        assert_eq!(
            z_undeclare_querier((&mut querier as *mut z_owned_querier_t).cast()),
            Z_OK
        );
        assert_eq!(
            z_undeclare_queryable((&mut peer_queryable as *mut z_owned_queryable_t).cast()),
            Z_OK
        );
        close_session(node);
        close_session(peer);
        drop(Box::from_raw(peer_ctx));
    }
}

/// A node opened through the C ABI answers and asks: a registry peer that dials it gets a reply
/// to a `z_get` from the node's queryable, and the node's `z_get` is answered by the queryable
/// of that peer.
#[cfg(feature = "router-node")]
#[test]
fn a_node_opened_through_the_c_abi_answers_and_asks() {
    let (port_node, port_peer) = (free_port(), free_port());
    let mut node_entries = stated("peer", Some(port_node), None);
    node_entries.push((
        "gateway",
        r#"{ south: [ { filters: [ { modes: ["client"] } ] } ] }"#.to_owned(),
    ));
    // SAFETY: fresh configs and sessions.
    let (rc, node) = unsafe { open_with(&node_entries) };
    assert_eq!(rc, Z_OK, "the node opens");
    let (rc, peer) = unsafe { open_with(&stated("peer", Some(port_peer), Some(port_node))) };
    assert_eq!(rc, Z_OK, "a registry peer dials the node");
    // SAFETY: both sessions are live; the contexts are freed after them.
    unsafe {
        let (mut node_queryable, node_handled, node_ctx) = declare_answering(&node);
        assert!(
            get_until_replied(&peer),
            "the peer's get was never answered by the node's queryable"
        );
        assert!(node_handled.load(Ordering::SeqCst) > 0);
        // The node's own queryable is let go before the node asks, so that what answers the
        // node's get is the queryable of the peer and not its own.
        assert_eq!(
            z_undeclare_queryable((&mut node_queryable as *mut z_owned_queryable_t).cast()),
            Z_OK
        );
        let (mut peer_queryable, peer_handled, peer_ctx) = declare_answering(&peer);
        assert!(
            get_until_replied(&node),
            "the node's get was never answered by the peer's queryable"
        );
        assert!(peer_handled.load(Ordering::SeqCst) > 0);
        assert_eq!(
            z_undeclare_queryable((&mut peer_queryable as *mut z_owned_queryable_t).cast()),
            Z_OK
        );
        close_session(node);
        close_session(peer);
        drop(Box::from_raw(node_ctx));
        drop(Box::from_raw(peer_ctx));
    }
}

/// A group no other test or node on this host scouts on, so a session that scouts here meets
/// nobody it was not started to meet. ONE PER TEST: a peer answers a Scout now (R3071), so two
/// tests of this file that shared a group found each other when they ran in parallel, and the one
/// that expected to find nobody opened.
const PEER_GROUP: &str = "\"224.0.0.231:7479\"";
/// The group of the client that finds nobody; see [`PEER_GROUP`].
const CLIENT_GROUP: &str = "\"224.0.0.231:7478\"";

/// With multicast scouting ON (zenoh's default) and no endpoint, a peer opens: it scouts the group
/// for the open's start window, finds nobody, and is a session alone, as the real library's is
/// (measured: `open=0` after the scouting delay). It was refused for want of scouting.
#[test]
fn a_peer_that_scouts_and_finds_nobody_opens_after_its_scouting_delay() {
    let started = Instant::now();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/address", String::from(PEER_GROUP)),
            // 1200 and not a value near zenoh's default of 500: the lower bound below is what
            // tells the key from the default, so the two have to be far enough apart that a
            // node which ignored the key cannot meet it.
            ("scouting/delay", String::from("1200")),
        ])
    };
    let waited = started.elapsed();
    assert_eq!(
        rc, Z_OK,
        "a peer with nothing to dial and nobody to find opens"
    );
    assert!(
        waited >= Duration::from_millis(1100),
        "the open returned after {waited:?}, before its 1200 ms scouting delay (the default is \
         500 ms): it did not wait for anyone, or did not read the key"
    );
    // SAFETY: the session is live; `ctx` is freed after it closes.
    let (hits, ctx) = unsafe { count_samples(&session) };
    // SAFETY: the session is live.
    assert!(
        unsafe { put_until_it_arrives(&session, &hits) },
        "a peer alone did not deliver to its own subscriber"
    );
    // SAFETY: the session is live and owned here.
    unsafe {
        close_session(session);
        drop(Box::from_raw(ctx));
    }
}

/// A client with nothing to dial scouts for the first node it can open to, and fails its open
/// when `scouting/timeout` passes with none (measured on the real library: `-4` after the
/// timeout, 3 s by default).
#[test]
fn a_client_that_scouts_and_finds_nobody_fails_after_its_timeout() {
    let started = Instant::now();
    // SAFETY: fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("scouting/multicast/address", String::from(CLIENT_GROUP)),
            ("scouting/timeout", String::from("400")),
        ])
    };
    let waited = started.elapsed();
    assert_eq!(rc, Z_ENETWORK);
    // The upper bound is the key's proof: zenoh's default is 3000 ms, so a node that ignored
    // `scouting/timeout` gives up at about 3 s and misses 1500 ms, with room either side for a
    // loaded host.
    assert!(
        waited >= Duration::from_millis(350) && waited < Duration::from_millis(1500),
        "the search was bounded by 400 ms (the default is 3000 ms) and the open gave up after \
         {waited:?}"
    );
    // SAFETY: a gravestone drops as a no-op.
    unsafe { close_session(session) };
}

/// A client stated with a listener binds it and serves nothing on it: a sample published by a
/// peer that dialled the client never reaches the client, while the node the client dialled does.
/// The positive leg comes first so the negative one is not a subscription that never worked.
#[test]
fn a_client_listener_is_bound_and_serves_nobody() {
    let (x_port, c_port) = (free_port(), free_port());
    // SAFETY: fresh configs and sessions; `x` is the node the client dials.
    let (rc, x) = unsafe { open_with(&stated("peer", Some(x_port), None)) };
    assert_eq!(rc, Z_OK);
    let (rc, client) = unsafe { open_with(&stated("client", Some(c_port), Some(x_port))) };
    assert_eq!(rc, Z_OK, "a client stated with both opens");
    // SAFETY: the client is live; `ctx` is freed after it closes.
    let (hits, ctx) = unsafe { count_samples(&client) };
    // SAFETY: `x` is live.
    assert!(
        unsafe { put_until_it_arrives(&x, &hits) },
        "the node the client dialled never reached it, so the leg below proves nothing"
    );

    // A peer dials the CLIENT's listener, and publishes.
    let (rc, z) = unsafe { open_with(&stated("peer", None, Some(c_port))) };
    assert_eq!(rc, Z_OK);
    // Let the peer's dial settle, so a sample it publishes has a link to ride if there is one.
    std::thread::sleep(Duration::from_millis(600));
    hits.store(0, Ordering::SeqCst);
    for _ in 0..30 {
        // SAFETY: `z` is live.
        unsafe { put_once(&z) };
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "a peer that dialled a client's listener reached the client: the listener served a \
         session, which the client's routing does not"
    );
    // SAFETY: the sessions are live and owned here; `ctx` is freed after its session.
    unsafe {
        close_session(z);
        close_session(client);
        close_session(x);
        drop(Box::from_raw(ctx));
    }
}

/// Two peers that each listen on their own port and dial the other's keep ONE link: a sample
/// either publishes arrives once at the other. Two faces to one node delivered every sample
/// twice (measured: 30 duplicates in six seconds); the real library keeps one transport per zid.
#[test]
fn two_peers_that_dial_each_other_keep_one_link() {
    let (port_a, port_b) = (free_port(), free_port());
    // SAFETY: fresh configs and sessions.
    let (rc, a) = unsafe { open_with(&stated("peer", Some(port_a), Some(port_b))) };
    assert_eq!(rc, Z_OK);
    let (rc, b) = unsafe { open_with(&stated("peer", Some(port_b), Some(port_a))) };
    assert_eq!(rc, Z_OK);
    // SAFETY: both sessions are live; the contexts are freed after them.
    let ((hits_a, ctx_a), (hits_b, ctx_b)) = unsafe { (count_samples(&a), count_samples(&b)) };
    // SAFETY: both sessions are live.
    unsafe {
        assert!(put_until_it_arrives(&a, &hits_b), "a never reached b");
        assert!(put_until_it_arrives(&b, &hits_a), "b never reached a");
    }
    // A refused duplicate dial retries on the connect schedule; let it come and go, so the
    // window below measures the links the two peers settled on.
    std::thread::sleep(Duration::from_millis(1500));
    // SAFETY: both sessions are live.
    let (at_b, at_a) = unsafe { (put_exactly(&a, &hits_b, 10), put_exactly(&b, &hits_a, 10)) };
    assert_eq!(at_b, 10, "ten samples from a arrived at b this many times");
    assert_eq!(at_a, 10, "ten samples from b arrived at a this many times");
    // SAFETY: both sessions are live and owned here; the contexts are freed after them.
    unsafe {
        close_session(a);
        close_session(b);
        drop(Box::from_raw(ctx_a));
        drop(Box::from_raw(ctx_b));
    }
}
