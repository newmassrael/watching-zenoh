// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A session that SCOUTS: `z_open` of a config that states no endpoint and leaves multicast
//! scouting on, driven through the exported `z_*` symbols as a C program would.
//!
//! A node that is not told where to connect looks for peers and routers on the multicast group
//! and opens a session to the first it finds (a client) or to each it is willing to (a peer).
//! Most of the nodes to be found here are a bare responder (`scout_stand_in`), answering with the
//! locator of a wz listener, on a group of its own, so no node outside the test can answer: it
//! pins the finding half alone. The last two rows put a wz SESSION in its place, which answers
//! for itself (R3071), and one that is told not to.
//!
//! ## Which of these run where
//!
//! Every row but one needs a multicast datagram to be DELIVERED, so it is `#[ignore]`d and owned
//! by Layer M, as the runtime's own multicast e2e suites are: a hosted macOS runner denies a
//! spawned process the real interface and a hosted Windows one picks among three at the OS's
//! whim (`scripts/lib/platform_surface_matrix.py` and `multicast_host_roundtrip.rs` hold the
//! measurements), so a row that needs delivery proves nothing there, and a row that asserts that
//! nothing was found PASSES there for the wrong reason. R3070's first push ran them on both and
//! they failed. Two run everywhere, needing no delivery at all: a peer whose configured endpoint is
//! live, and the group `z_scout` reads off its config, whose result is the reading.
//!
//! The real library's rows for the same shapes are diffed in
//! `wz-integration-tests/tests/zenoh_c_scouting_twice_and_diff.rs`; this file holds the rows
//! where no oracle is needed, so a lane without one still reads them.

#![cfg(feature = "peer-scouting")]

use crate::opened::Opened;
use std::ffi::{c_void, CString};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_c::abi::{
    z_loaned_hello_t, z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_hello_t,
    z_moved_closure_sample_t, z_moved_config_t, z_owned_bytes_t, z_owned_closure_hello_t,
    z_owned_closure_sample_t, z_owned_config_t, z_owned_session_t, z_owned_subscriber_t,
    z_view_keyexpr_t,
};
use wz_capi_c::bytes::z_bytes_copy_from_str;
use wz_capi_c::config::{
    z_config_default, z_config_drop, z_config_loan_mut, zc_config_insert_json5,
};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::put::z_put;
use wz_capi_c::result::{Z_EGENERIC, Z_ENETWORK, Z_OK};
use wz_capi_c::scout::{z_closure_hello, z_scout, z_scout_options_t, Z_WHATAMI_PEER};
use wz_capi_c::session::{z_close, z_open, z_session_loan, z_session_loan_mut};
use wz_capi_c::sub::{z_closure_sample, z_declare_subscriber};
use wz_capi_c::zid::z_info_zid;
use wz_host_test_support::free_port;

use crate::scout_stand_in::Responder;
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

const KEYEXPR: &str = "wz/scouting-open/demo";

/// A group of this file's own: the one the default config scouts on is shared with every zenoh
/// node on the host, and these tests are to meet only the responder they start.
fn group(n: u16) -> (Ipv4Addr, u16, String) {
    (
        Ipv4Addr::new(224, 0, 0, 231),
        7480 + n,
        format!("\"224.0.0.231:{}\"", 7480 + n),
    )
}

/// Open with `entries` inserted as json5 values, returning the result code and the session.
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

unsafe fn put_until_it_arrives(publisher: &z_owned_session_t, hits: &Arc<AtomicUsize>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while hits.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        let ke = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
        let text = CString::new("found").unwrap();
        let mut payload: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
        assert_eq!(
            z_put(
                z_session_loan(publisher),
                z_view_keyexpr_loan(&view),
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    hits.load(Ordering::SeqCst) > 0
}

/// A peer that is told nothing finds the node that answers its Scout, opens a session to it,
/// and a sample the found node publishes reaches the peer: the open returns when the connection
/// is up and not after the whole scouting delay, which is what a scouted open is for.
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn a_peer_that_scouts_connects_to_the_node_that_answers() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_peer_that_scouts_connects_to_the_node_that_answers),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (group_ip, group_port, group_text) = group(1);
    let port = free_port();
    // SAFETY: fresh configs and sessions; `found` is the node the responder names.
    let (rc, found) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/enabled", String::from("false")),
            ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ])
    };
    assert_eq!(rc, Z_OK);
    // The zid the INIT carries is the one with its trailing zeros trimmed, which is what a
    // Hello names and what the dial checks the link it opened against.
    let padded = unsafe { z_info_zid(z_session_loan(&*found)) }.id;
    let wire_len = padded.iter().rposition(|b| *b != 0).map_or(1, |at| at + 1);
    let _responder = Responder::start(
        group_ip,
        group_port,
        padded[..wire_len].to_vec(),
        format!("tcp/127.0.0.1:{port}"),
    );

    let started = Instant::now();
    // SAFETY: a fresh config and session.
    let (rc, finder) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/address", group_text),
            ("scouting/delay", String::from("5000")),
        ])
    };
    let opened_in = started.elapsed();
    assert_eq!(rc, Z_OK);
    assert!(
        opened_in < Duration::from_secs(4),
        "the open waited its whole scouting delay ({opened_in:?}): it did not connect to the node \
         that answered"
    );
    // SAFETY: the finder is live; `ctx` is freed after it closes.
    let (hits, ctx) = unsafe { count_samples(&finder) };
    // SAFETY: `found` is live.
    assert!(
        unsafe { put_until_it_arrives(&found, &hits) },
        "a sample the found node published never reached the node that found it"
    );
    // SAFETY: both sessions are live and owned here; `ctx` is freed after its session.
    unsafe {
        close_session(finder);
        close_session(found);
        drop(Box::from_raw(ctx));
    }
}

/// A peer with an endpoint of its own whose connection is live opens at once, though it scouts:
/// its start window is its endpoints', and a scouting window beside it would make every such open
/// wait `scouting/delay` for a node nothing owes it. (Measured on the real library: 10 ms.)
#[test]
fn a_peer_with_a_live_endpoint_opens_at_once_though_it_scouts() {
    let (_, _, group_text) = group(5);
    let port = free_port();
    // SAFETY: fresh configs and sessions.
    let (rc, listener) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/enabled", String::from("false")),
            ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ])
    };
    assert_eq!(rc, Z_OK);
    let started = Instant::now();
    // SAFETY: a fresh config and session.
    let (rc, dialler) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/address", group_text),
            ("scouting/delay", String::from("3000")),
            ("connect/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ])
    };
    let opened_in = started.elapsed();
    assert_eq!(rc, Z_OK);
    assert!(
        opened_in < Duration::from_secs(2),
        "the open took {opened_in:?} with a live endpoint and a 3 s scouting delay: it waited \
         for a scouted node it was not owed"
    );
    // SAFETY: both sessions are live and owned here.
    unsafe {
        close_session(dialler);
        close_session(listener);
    }
}

/// A client that is told nothing finds the node that answers and holds a session to it.
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn a_client_that_scouts_connects_to_the_node_that_answers() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_client_that_scouts_connects_to_the_node_that_answers),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (group_ip, group_port, group_text) = group(2);
    let port = free_port();
    // SAFETY: fresh configs and sessions.
    let (rc, found) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/enabled", String::from("false")),
            ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ])
    };
    assert_eq!(rc, Z_OK);
    let padded = unsafe { z_info_zid(z_session_loan(&*found)) }.id;
    let wire_len = padded.iter().rposition(|b| *b != 0).map_or(1, |at| at + 1);
    let _responder = Responder::start(
        group_ip,
        group_port,
        padded[..wire_len].to_vec(),
        format!("tcp/127.0.0.1:{port}"),
    );

    // SAFETY: a fresh config and session.
    let (rc, finder) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("scouting/multicast/address", group_text),
        ])
    };
    assert_eq!(
        rc, Z_OK,
        "a client that scouts opens once it has found a node"
    );
    // SAFETY: the finder is live; `ctx` is freed after it closes.
    let (hits, ctx) = unsafe { count_samples(&finder) };
    // SAFETY: `found` is live.
    assert!(
        unsafe { put_until_it_arrives(&found, &hits) },
        "a sample the found node published never reached the client that found it"
    );
    // SAFETY: both sessions are live and owned here; `ctx` is freed after its session.
    unsafe {
        close_session(finder);
        close_session(found);
        drop(Box::from_raw(ctx));
    }
}

/// A link that opens to ANOTHER node than the one that answered is not the connection that was
/// wanted: the Hello names a zid, the dial checks the node it reached against it, and a client
/// whose only answer leads to a stranger does not hold a session to it. (Upstream's
/// `open_transport_unicast_with_zid`.)
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn a_client_does_not_hold_a_link_to_a_node_other_than_the_one_that_answered() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_client_does_not_hold_a_link_to_a_node_other_than_the_one_that_answered),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (group_ip, group_port, group_text) = group(4);
    let port = free_port();
    // SAFETY: fresh configs and sessions; `stranger` listens where the responder points.
    let (rc, stranger) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/enabled", String::from("false")),
            ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ])
    };
    assert_eq!(rc, Z_OK);
    // The Hello names a zid the listener does not have.
    let _responder = Responder::start(
        group_ip,
        group_port,
        vec![0x42; 8],
        format!("tcp/127.0.0.1:{port}"),
    );
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("scouting/multicast/address", group_text),
            ("scouting/timeout", String::from("1500")),
        ])
    };
    assert_eq!(
        rc, Z_ENETWORK,
        "the only node that answered was reached at a locator that holds a different node"
    );
    // SAFETY: a gravestone and a live session, both owned here.
    unsafe {
        close_session(session);
        close_session(stranger);
    }
}

/// A node that answers with a locator nothing listens at is not a node the client can open to:
/// the search goes on until its timeout and the open fails, as it does with no answer at all.
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn a_client_does_not_open_to_a_node_whose_locator_refuses() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_client_does_not_open_to_a_node_whose_locator_refuses),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (group_ip, group_port, group_text) = group(3);
    let dead = free_port();
    let _responder = Responder::start(
        group_ip,
        group_port,
        vec![0x7e; 8],
        format!("tcp/127.0.0.1:{dead}"),
    );
    // SAFETY: a fresh config and session.
    let (rc, session) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("scouting/multicast/address", group_text),
            ("scouting/timeout", String::from("1500")),
        ])
    };
    assert_eq!(rc, Z_ENETWORK);
    // SAFETY: a gravestone drops as a no-op.
    unsafe { close_session(session) };
}

/// A wz session is FOUND by one that scouts: it answers a Scout on its group with its own zid and
/// the locator its listener holds, a client that is told nothing opens to it, and a sample it
/// publishes reaches the client. The node being found is a session and not the runtime's stand-in,
/// so this is the answering half the stand-in rows cannot test.
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn a_wz_session_is_found_by_a_session_that_scouts() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_wz_session_is_found_by_a_session_that_scouts),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (_, _, group_text) = group(8);
    let port = free_port();
    // SAFETY: fresh configs and sessions.
    let (rc, found) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/address", group_text.clone()),
            ("scouting/delay", String::from("50")),
            ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ])
    };
    assert_eq!(rc, Z_OK);

    let started = Instant::now();
    // SAFETY: a fresh config and session.
    let (rc, finder) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("scouting/multicast/address", group_text),
            ("scouting/timeout", String::from("5000")),
        ])
    };
    let opened_in = started.elapsed();
    assert_eq!(
        rc, Z_OK,
        "a client that is told nothing found no node: the session that listens did not answer \
         its Scout ({opened_in:?})"
    );
    // SAFETY: the finder is live; `ctx` is freed after it closes.
    let (hits, ctx) = unsafe { count_samples(&finder) };
    // SAFETY: `found` is live.
    assert!(
        unsafe { put_until_it_arrives(&found, &hits) },
        "a sample the found session published never reached the client that found it"
    );
    // SAFETY: both sessions are live and owned here; `ctx` is freed after its session.
    unsafe {
        close_session(finder);
        close_session(found);
        drop(Box::from_raw(ctx));
    }
}

/// `scouting/multicast/enabled: false` takes a session off the multicast group altogether: the same
/// peer that is found when the key is left alone is NOT found with it, though it listens and its
/// group is the finder's.
///
/// The two arms share a group and a listener shape, and the first is the control: without it the
/// second would pass on a host where no multicast datagram is delivered at all. The key is the
/// only thing that differs between the peers.
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn a_wz_session_with_multicast_scouting_disabled_is_not_found_and_without_the_key_it_is() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(
            a_wz_session_with_multicast_scouting_disabled_is_not_found_and_without_the_key_it_is
        ),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (_, _, group_text) = group(12);
    for (enabled, expected) in [(None, Z_OK), (Some("false"), Z_ENETWORK)] {
        let port = free_port();
        let mut peer = vec![
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/address", group_text.clone()),
            ("scouting/delay", String::from("50")),
            ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ];
        if let Some(value) = enabled {
            peer.push(("scouting/multicast/enabled", String::from(value)));
        }
        // SAFETY: fresh configs and sessions.
        let (rc, found) = unsafe { open_with(&peer) };
        assert_eq!(rc, Z_OK, "the peer itself opens ({enabled:?})");
        // SAFETY: a fresh config and session.
        let (rc, finder) = unsafe {
            open_with(&[
                ("mode", String::from("\"client\"")),
                ("scouting/multicast/address", group_text.clone()),
                ("scouting/timeout", String::from("1500")),
            ])
        };
        assert_eq!(
            rc,
            expected,
            "a peer with `scouting/multicast/enabled` = {enabled:?} was {} by a client that \
             scouts its group",
            if expected == Z_OK {
                "not found"
            } else {
                "found"
            }
        );
        // SAFETY: the finder is a gravestone or live, and the peer is live; both owned here.
        unsafe {
            close_session(finder);
            close_session(found);
        }
    }
}

/// A session told not to answer (`scouting/multicast/listen: false`) is not found, though it
/// listens and its group is the finder's: the client searches its whole timeout and its open
/// fails, as it does with nobody on the group.
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn a_wz_session_told_not_to_answer_is_not_found() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_wz_session_told_not_to_answer_is_not_found),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (_, _, group_text) = group(9);
    let port = free_port();
    // SAFETY: fresh configs and sessions.
    let (rc, silent) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/address", group_text.clone()),
            ("scouting/multicast/listen", String::from("false")),
            ("scouting/delay", String::from("50")),
            ("listen/endpoints", format!("[\"tcp/127.0.0.1:{port}\"]")),
        ])
    };
    assert_eq!(rc, Z_OK);
    // SAFETY: a fresh config and session.
    let (rc, finder) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("scouting/multicast/address", group_text),
            ("scouting/timeout", String::from("1500")),
        ])
    };
    assert_eq!(
        rc, Z_ENETWORK,
        "a session told not to answer was found all the same"
    );
    // SAFETY: a gravestone and a live session, both owned here.
    unsafe {
        close_session(finder);
        close_session(silent);
    }
}

/// A peer that says nothing about `listen/endpoints` binds a listener of its own, as the real
/// library's peer binds `tcp/[::]:0`, and names it in its Hello: a client that is told nothing
/// finds it, dials what the Hello names, and a sample the peer publishes reaches the client.
/// Before R3071 such a peer answered and had nothing to dial.
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn a_wz_peer_that_states_no_listener_is_found_at_the_one_it_binds() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_wz_peer_that_states_no_listener_is_found_at_the_one_it_binds),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (_, _, group_text) = group(10);
    // SAFETY: fresh configs and sessions.
    let (rc, found) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/address", group_text.clone()),
            ("scouting/delay", String::from("50")),
        ])
    };
    assert_eq!(rc, Z_OK);
    // SAFETY: a fresh config and session.
    let (rc, finder) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("scouting/multicast/address", group_text),
            ("scouting/timeout", String::from("5000")),
        ])
    };
    assert_eq!(
        rc, Z_OK,
        "a client that is told nothing opened to no node: the peer that states no listener bound \
         none, or named none in its Hello"
    );
    // SAFETY: the finder is live; `ctx` is freed after it closes.
    let (hits, ctx) = unsafe { count_samples(&finder) };
    // SAFETY: `found` is live.
    assert!(
        unsafe { put_until_it_arrives(&found, &hits) },
        "a sample the found peer published never reached the client that dialled its own listener"
    );
    // SAFETY: both sessions are live and owned here; `ctx` is freed after its session.
    unsafe {
        close_session(finder);
        close_session(found);
        drop(Box::from_raw(ctx));
    }
}

/// A peer that STATES an empty `listen/endpoints` binds nothing, and the default does not come
/// back for it: it answers a Scout and names no locator, so a client that finds it has nothing to
/// dial and its open fails after its timeout. (The real library's peer does the same, measured:
/// its Hello carries `locators=[]`.)
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn a_wz_peer_that_states_an_empty_listener_list_has_nothing_to_dial() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_wz_peer_that_states_an_empty_listener_list_has_nothing_to_dial),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (_, _, group_text) = group(11);
    // SAFETY: fresh configs and sessions.
    let (rc, bare) = unsafe {
        open_with(&[
            ("mode", String::from("\"peer\"")),
            ("scouting/multicast/address", group_text.clone()),
            ("scouting/delay", String::from("50")),
            ("listen/endpoints", String::from("[]")),
        ])
    };
    assert_eq!(rc, Z_OK);
    // SAFETY: a fresh config and session.
    let (rc, finder) = unsafe {
        open_with(&[
            ("mode", String::from("\"client\"")),
            ("scouting/multicast/address", group_text),
            ("scouting/timeout", String::from("1500")),
        ])
    };
    assert_eq!(
        rc, Z_ENETWORK,
        "a peer that stated an empty listener list was dialled: the default came back for it"
    );
    // SAFETY: a gravestone and a live session, both owned here.
    unsafe {
        close_session(finder);
        close_session(bare);
    }
}

/// How many Hellos a `z_scout` callback was handed.
unsafe extern "C" fn count_hello(_hello: *mut z_loaned_hello_t, context: *mut c_void) {
    // SAFETY: the context is the test's counter, alive for the scout.
    unsafe { (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst) };
}

/// `z_scout` of a config whose `scouting/multicast/address` is `address`, for `budget_ms`,
/// counting into `hellos`: the scout's result code.
///
/// # Safety
/// `hellos` outlives the call.
unsafe fn scout_with_address(address: &str, budget_ms: u64, hellos: &AtomicUsize) -> i8 {
    // SAFETY: a zeroed owned config is the gravestone `z_config_default` overwrites.
    let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    assert_eq!(unsafe { z_config_default(&mut cfg) }, Z_OK);
    let key = CString::new("scouting/multicast/address").unwrap();
    let value = CString::new(address).unwrap();
    // SAFETY: a live config and two C strings.
    let rc = unsafe {
        zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr())
    };
    assert_eq!(rc, Z_OK, "the insert takes {address}");
    // SAFETY: a zeroed owned closure is the gravestone `z_closure_hello` overwrites.
    let mut callback: z_owned_closure_hello_t = unsafe { std::mem::zeroed() };
    let context = hellos as *const AtomicUsize as *mut c_void;
    // SAFETY: a writable slot; the context is the caller's counter.
    unsafe { z_closure_hello(&mut callback, Some(count_hello), None, context) };
    let options = z_scout_options_t {
        timeout_ms: budget_ms,
        what: Z_WHATAMI_PEER,
    };
    // SAFETY: the config and the closure are live and consumed here; the options are a local.
    unsafe {
        z_scout(
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            (&mut callback as *mut z_owned_closure_hello_t).cast::<z_moved_closure_hello_t>(),
            &options,
        )
    }
}

/// `z_scout` reads `scouting/multicast/address` as zenoh's config types it, a socket address
/// (`commons/zenoh-config/src/lib.rs` @ `address: Option<SocketAddr>,`), by the reader the open's
/// scouting reads it with: a group in that form is scouted on, and a zenoh-pico locator or a
/// group with no port is refused by the config's door, as zenoh-c's insert refuses a value its
/// typed config cannot hold, rather than scouted somewhere the config did not name. Needs no
/// delivery: the window may hear nothing, and its result is the reading.
#[test]
fn z_scout_reads_its_group_as_zenohs_socket_and_refuses_a_pico_locator() {
    let hellos = AtomicUsize::new(0);
    let (_, port, group_text) = group(13);
    // SAFETY: `hellos` outlives each scout.
    unsafe {
        assert_eq!(scout_with_address(&group_text, 100, &hellos), Z_OK);
    }
    for (address, why) in [
        (
            format!("\"udp/224.0.0.231:{port}\""),
            "a zenoh-pico locator is not zenoh's form of the key",
        ),
        (String::from("\"224.0.0.231\""), "a group with no port"),
    ] {
        // SAFETY: a zeroed owned config is the gravestone `z_config_default` overwrites.
        let mut cfg: z_owned_config_t = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        assert_eq!(unsafe { z_config_default(&mut cfg) }, Z_OK);
        let key = CString::new("scouting/multicast/address").unwrap();
        let value = CString::new(address).unwrap();
        // SAFETY: a live config and two C strings.
        let rc = unsafe {
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr())
        };
        assert_eq!(rc, Z_EGENERIC, "{why}");
        // SAFETY: the config is live and dropped once.
        unsafe { z_config_drop((&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>()) };
    }
}

/// `z_scout` finds the node answering on the group its config's `scouting/multicast/address`
/// names, and on that group alone no other node answers: what it hears is the group it read.
#[test]
#[ignore = "multicast loopback e2e; Layer M runs via --layer M / WZ_RUN_LAYER_M=1 --ignored"]
fn z_scout_finds_the_node_answering_on_the_group_its_config_names() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(z_scout_finds_the_node_answering_on_the_group_its_config_names),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let (group_ip, group_port, group_text) = group(14);
    let _responder = Responder::start(
        group_ip,
        group_port,
        vec![0x3c; 8],
        format!("tcp/127.0.0.1:{}", free_port()),
    );
    let hellos = AtomicUsize::new(0);
    // SAFETY: `hellos` outlives the scout.
    let rc = unsafe { scout_with_address(&group_text, 1000, &hellos) };
    assert_eq!(rc, Z_OK);
    assert!(
        hellos.load(Ordering::SeqCst) >= 1,
        "the responder on the configured group was not heard"
    );
}
