// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a session says of each of its links through the C doors (`zext_link_get_facts`,
//! `zext_session_get_links`), between sessions of the simulated world (`crate::world`) over
//! streams of the program's transport (`crate::streams`): a peer that listens and a client that
//! dials it. Every wait is a count of turns, so the outcome is the same on every host. Each end reads which side opened their link, both read it synced once
//! each told the other what it held, neither reads a frame or a message lost, and the counts follow the link
//! down when the client closes.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "link-facts",
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use wz_capi_pico::connectivity::{
    z_closure_link, z_closure_link_move, z_info_links, z_loaned_link_t, z_owned_closure_link_t,
};
use wz_capi_pico::link_facts::{
    zext_link_facts_t, zext_link_get_facts, zext_session_get_links, zext_session_links_t,
    SessionLinkCounts, ZEXT_COUNT_UNREAD, ZEXT_LINK_ROLE_ACCEPTED, ZEXT_LINK_ROLE_DIALLED,
};
use wz_capi_pico::result::{ZResult, Z_ERR_SESSION_CLOSED};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, z_owned_session_t, z_session_loan,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// A session of `world` in `mode`, whose `key` names the streams' locator.
unsafe fn open(world: &World, streams: &Arc<Streams>, mode: &CStr, key: u8) -> Node {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_MODE_KEY,
            mode.as_ptr()
        ),
        Z_OK
    );
    streams
        .open_with(world, &mut cfg, &[(key, Streams::LOCATOR)])
        .expect("a session of the world opens")
}

fn counts(session: &z_owned_session_t) -> (ZResult, SessionLinkCounts) {
    let mut out = zext_session_links_t {
        struct_size: std::mem::size_of::<zext_session_links_t>(),
        reserved_size: [0; 8 - std::mem::size_of::<usize>()],
        counts: SessionLinkCounts {
            dialled: 0,
            accepted: 0,
            dialled_synced: 0,
            accepted_synced: 0,
            frames_lost_this_life: u64::MAX,
            messages_lost_this_life: u64::MAX,
            framed_data_lost_this_life: u64::MAX,
        },
    };
    // SAFETY: a session of this test's and a local struct.
    let code = unsafe { zext_session_get_links(z_session_loan(session), &mut out) };
    (code, out.counts)
}

/// How many links `session` counts lost since it opened.
#[cfg(feature = "session-counts")]
fn links_lost(session: &z_owned_session_t) -> u64 {
    use wz_capi_pico::session_counts::{zext_session_counts_t, zext_session_get_counts};

    // SAFETY: zeros are a value of a struct of integers.
    let mut out: zext_session_counts_t = unsafe { std::mem::zeroed() };
    out.struct_size = std::mem::size_of::<zext_session_counts_t>();
    // SAFETY: a session of this test's and a local struct.
    let code = unsafe { zext_session_get_counts(z_session_loan(session), &mut out) };
    assert_eq!(code, Z_OK);
    out.counts.links_lost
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
        frames_lost_this_life: 0xA5A5,
        messages_lost_this_life: 0xA5A5,
        dispatch_dropped: 0xA5A5,
        messages_lost_every_life: 0xA5A5,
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
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: local configs, consumed by the opens.
    let listener = unsafe { open(&world, &streams, c"peer", Z_CONFIG_LISTEN_KEY) };
    // SAFETY: as above.
    let mut client = unsafe { open(&world, &streams, c"client", Z_CONFIG_CONNECT_KEY) };

    world.until("both ends to count their link synced", || {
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
    // The streams carry every frame each end hands its link, and each end keeps the count.
    assert_eq!(
        accepted[0].1.frames_lost_this_life, 0,
        "the listener's link lost none"
    );
    assert_eq!(
        dialled[0].1.frames_lost_this_life, 0,
        "the client's link lost none"
    );
    assert_eq!(counts(&listener).1.frames_lost_this_life, 0);
    assert_eq!(counts(&client).1.frames_lost_this_life, 0);
    #[cfg(feature = "session-counts")]
    assert_eq!(links_lost(&listener), 0, "CONTROL: no link went yet");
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
    let framed = if cfg!(feature = "link-loss-detail") {
        0
    } else {
        ZEXT_COUNT_UNREAD
    };
    assert_eq!(
        (
            counts(&listener).1.framed_data_lost_this_life,
            counts(&client).1.framed_data_lost_this_life,
        ),
        (framed, framed),
        "nor any data a frame had taken, where the build counts it"
    );
    assert_eq!(
        (
            accepted[0].1.messages_lost_every_life,
            dialled[0].1.messages_lost_every_life
        ),
        (0, 0),
        "nor any over every life of either link"
    );
    world.close_keeping(&mut client);
    assert_eq!(counts(&client).0, Z_ERR_SESSION_CLOSED);
    world.until("the listener to count no link", || {
        counts(&listener).1.accepted == 0
    });
    #[cfg(feature = "session-counts")]
    assert_eq!(links_lost(&listener), 1, "the client's link went");
    World::release(client);
    world.close(listener);
}
