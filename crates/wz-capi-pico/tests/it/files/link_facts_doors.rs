// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a session says of each of its links through the C doors (`zext_link_get_facts`,
//! `zext_session_get_links`), over loopback TCP on the build's engine: a peer that listens and a
//! client that dials it. Each end reads which side opened their link, both read it synced once
//! each told the other what it held, neither reads a frame or a message lost, and the counts follow the link
//! down when the client closes.

#![cfg(all(feature = "link-facts", feature = "peer"))]

use std::ffi::{c_void, CStr, CString};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use wz_capi_pico::connectivity::{
    z_closure_link, z_closure_link_move, z_info_links, z_loaned_link_t, z_owned_closure_link_t,
};
use wz_capi_pico::link_facts::{
    zext_link_facts_t, zext_link_get_facts, zext_session_get_links, zext_session_links_t,
    ZEXT_LINK_ROLE_ACCEPTED, ZEXT_LINK_ROLE_DIALLED,
};
use wz_capi_pico::result::{ZResult, Z_ERR_SESSION_CLOSED};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// How long a wait may take before the test calls the run stalled: a guard, never a verdict.
const STALL: Duration = Duration::from_secs(20);

unsafe fn open(entries: &[(u8, &CStr)]) -> Option<z_owned_session_t> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    (z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK).then_some(session)
}

unsafe fn drop_session(mut session: z_owned_session_t) {
    z_close(z_session_loan_mut(&mut session), std::ptr::null());
    z_session_drop(z_session_move(&mut session));
}

fn counts(session: &z_owned_session_t) -> (ZResult, zext_session_links_t) {
    let mut out = zext_session_links_t {
        struct_size: std::mem::size_of::<zext_session_links_t>(),
        reserved_size: [0; 8 - std::mem::size_of::<usize>()],
        dialled: 0,
        accepted: 0,
        dialled_synced: 0,
        accepted_synced: 0,
        lost_frames: u64::MAX,
        messages_lost_this_life: u64::MAX,
        links_lost: u64::MAX,
    };
    // SAFETY: a session of this test's and a local struct.
    let code = unsafe { zext_session_get_links(z_session_loan(session), &mut out) };
    (code, out)
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < deadline, "STALL: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What one walk of a session's links read, each link's answer and facts.
struct Read {
    session: *const z_owned_session_t,
    facts: Mutex<Vec<(ZResult, zext_link_facts_t)>>,
}

unsafe extern "C" fn read_link(link: *mut z_loaned_link_t, context: *mut c_void) {
    let read = &*context.cast::<Read>();
    let mut out = zext_link_facts_t {
        struct_size: std::mem::size_of::<zext_link_facts_t>(),
        reserved_size: [0; 8 - std::mem::size_of::<usize>()],
        role: 0xff,
        declarations_synced: false,
        reserved: [0; 6],
        lost_frames: 0xA5A5,
        messages_lost_this_life: 0xA5A5,
    };
    let code = zext_link_get_facts(z_session_loan(read.session), link, &mut out);
    read.facts.lock().unwrap().push((code, out));
}

/// The facts of each link of `session`, read inside `z_info_links` as a program does.
fn links_of(session: &z_owned_session_t) -> Vec<(ZResult, zext_link_facts_t)> {
    let read = Read {
        session: std::ptr::from_ref(session),
        facts: Mutex::new(Vec::new()),
    };
    // SAFETY: a local closure whose context outlives the walk, which consumes it.
    unsafe {
        let mut closure: z_owned_closure_link_t = std::mem::zeroed();
        assert_eq!(
            z_closure_link(
                &mut closure,
                Some(read_link),
                None,
                std::ptr::from_ref(&read).cast_mut().cast()
            ),
            Z_OK
        );
        assert_eq!(
            z_info_links(
                z_session_loan(session),
                z_closure_link_move(&mut closure),
                std::ptr::null_mut()
            ),
            Z_OK
        );
    }
    read.facts.into_inner().unwrap()
}

/// The listener reads its link accepted and the client its own dialled, each found by the value
/// `z_info_links` handed; both read synced once each told the other what it held (a peer and a
/// client end their declarations with no Final), and the counts agree with the walk. The client's
/// close takes the link off the listener's count, and its own doors refuse it as closed. Turned red
/// by an engine that answers the port's unstated facts (role 0, never synced).
#[test]
fn each_end_reads_which_side_opened_their_link_and_counts_it() {
    let _program = crate::programs::admit();
    let at = CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
    // SAFETY: local configs, consumed by the opens.
    let listener = unsafe { open(&[(Z_CONFIG_MODE_KEY, c"peer"), (Z_CONFIG_LISTEN_KEY, &at)]) }
        .expect("the listener opens");
    let mut client = None;
    until("the client to open", || {
        // SAFETY: a local config, consumed by the open.
        client = unsafe { open(&[(Z_CONFIG_MODE_KEY, c"client"), (Z_CONFIG_CONNECT_KEY, &at)]) };
        client.is_some()
    });
    let client = client.expect("opened");

    until("both ends to count their link synced", || {
        let (listener_code, listener_counts) = counts(&listener);
        let (client_code, client_counts) = counts(&client);
        listener_code == Z_OK
            && client_code == Z_OK
            && listener_counts.accepted_synced == 1
            && client_counts.dialled_synced == 1
    });
    let (_, listener_counts) = counts(&listener);
    assert_eq!(
        (listener_counts.accepted, listener_counts.dialled),
        (1, 0),
        "the listener accepted its one link"
    );
    let (_, client_counts) = counts(&client);
    assert_eq!(
        (client_counts.dialled, client_counts.accepted),
        (1, 0),
        "the client dialled its one link"
    );

    let accepted = links_of(&listener);
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].0, Z_OK);
    assert_eq!(accepted[0].1.role, ZEXT_LINK_ROLE_ACCEPTED);
    assert!(accepted[0].1.declarations_synced);
    let dialled = links_of(&client);
    assert_eq!(dialled.len(), 1);
    assert_eq!(dialled[0].0, Z_OK);
    assert_eq!(dialled[0].1.role, ZEXT_LINK_ROLE_DIALLED);
    assert!(dialled[0].1.declarations_synced);
    // Loopback writes every frame each end hands its link, and each end keeps the count.
    assert_eq!(
        accepted[0].1.lost_frames, 0,
        "the listener's link lost none"
    );
    assert_eq!(dialled[0].1.lost_frames, 0, "the client's link lost none");
    assert_eq!(counts(&listener).1.lost_frames, 0);
    assert_eq!(counts(&client).1.lost_frames, 0);
    assert_eq!(
        counts(&listener).1.links_lost,
        0,
        "CONTROL: no link went yet"
    );
    assert_eq!(
        (
            accepted[0].1.messages_lost_this_life,
            dialled[0].1.messages_lost_this_life,
            counts(&listener).1.messages_lost_this_life,
            counts(&client).1.messages_lost_this_life,
        ),
        (0, 0, 0, 0),
        "nor any message"
    );

    let mut client = client;
    // SAFETY: the client's session, open and owned here.
    unsafe { z_close(z_session_loan_mut(&mut client), std::ptr::null()) };
    assert_eq!(counts(&client).0, Z_ERR_SESSION_CLOSED);
    until("the listener to count no link", || {
        counts(&listener).1.accepted == 0
    });
    assert_eq!(counts(&listener).1.links_lost, 1, "the client's link went");
    // SAFETY: both sessions are owned here and let go of once.
    unsafe {
        drop_session(client);
        drop_session(listener);
    }
}
