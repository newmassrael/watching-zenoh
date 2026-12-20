// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two peers that each dial a third come to hold a link to each other through its gossip
//! (`gossip`, on the cooperative engine): the third tells each of the other, with the locator it
//! listens on, and each dials it. A document that turns gossip off, or that leaves its peers
//! nobody to dial, keeps the two apart.
//!
//! The three are sessions of the simulated world, each listening on a locator of the program's
//! transport of its own: the locator the hub gossips is one the other peer's dial reaches.
//!
//! ```text
//! cargo test -p wz-capi-pico --features gossip,config-document,object-pool,app-transport,time-base,session-step,config-drive --test wz_capi_pico_it files::coop_gossip_mesh::
//! ```
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "gossip",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_pico::zid::{z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_owned_config_t, z_session_loan, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// World time two sessions gossip should keep apart are watched for after the hub holds both:
/// many rounds of what gossip takes to bring two peers together.
const APART_MS: u64 = 1500;

/// A peer of `world` that listens on `listen` and dials `connect` when given one, under
/// `document` when given one.
unsafe fn peer(
    world: &World,
    streams: &Arc<Streams>,
    listen: &CStr,
    connect: Option<&CStr>,
    document: Option<&str>,
) -> Node {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let mode = CString::new("peer").unwrap();
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_MODE_KEY,
            mode.as_ptr()
        ),
        Z_OK
    );
    match document {
        #[cfg(feature = "config-document")]
        Some(document) => {
            let document = CString::new(document).unwrap();
            assert_eq!(
                wz_capi_pico::config_policy::zext_config_apply_document(
                    z_config_loan_mut(&mut cfg),
                    document.as_ptr()
                ),
                Z_OK
            );
        }
        #[cfg(not(feature = "config-document"))]
        Some(_) => panic!("a document needs the document door"),
        None => {}
    }
    let mut endpoints = vec![(Z_CONFIG_LISTEN_KEY, listen)];
    if let Some(connect) = connect {
        endpoints.push((Z_CONFIG_CONNECT_KEY, connect));
    }
    streams
        .open_with(world, &mut cfg, &endpoints)
        .unwrap_or_else(|refused| panic!("the peer on {listen:?} opens, it answered {refused}"))
}

unsafe extern "C" fn count_peer(_id: *const z_id_t, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// How many peers `session` lists (`z_info_peers_zid`).
fn peers(session: &Node) -> usize {
    let peers = AtomicUsize::new(0);
    // SAFETY: a live session, and a closure whose context outlives the call that runs it.
    unsafe {
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_zid(
                &mut closure,
                Some(count_peer),
                None,
                &peers as *const AtomicUsize as *mut c_void,
            ),
            Z_OK
        );
        let _ = z_info_peers_zid(z_session_loan(&**session), z_closure_zid_move(&mut closure));
    }
    peers.load(Ordering::SeqCst)
}

/// A hub that listens and two peers that each listen and dial it, all under `document`.
fn hub_and_two(
    world: &World,
    streams: &Arc<Streams>,
    document: Option<&str>,
) -> (Node, Node, Node) {
    let hub_at = Streams::LOCATOR;
    // SAFETY: each session is closed and let go of once, by the caller.
    unsafe {
        let hub = peer(world, streams, hub_at, None, document);
        let b = peer(world, streams, &Streams::at(7448), Some(hub_at), document);
        let c = peer(world, streams, &Streams::at(7449), Some(hub_at), document);
        (hub, b, c)
    }
}

#[test]
fn two_peers_that_each_dial_a_hub_come_to_hold_a_link_to_each_other() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let (hub, b, c) = hub_and_two(&world, &streams, None);
    world.until("CONTROL: the hub to hold both peers", || peers(&hub) >= 2);
    world.until("each peer to hold the hub and the other", || {
        peers(&b) >= 2 && peers(&c) >= 2
    });
    for session in [c, b, hub] {
        world.close(session);
    }
}

#[cfg(feature = "config-document")]
#[test]
fn two_peers_stay_apart_where_their_document_gives_gossip_nobody_to_dial() {
    let _program = crate::programs::admit();
    for document in [
        r#"{ scouting: { gossip: { enabled: false } } }"#,
        r#"{ scouting: { gossip: { autoconnect: { peer: [] } } } }"#,
    ] {
        let world = World::new();
        let streams = Streams::new();
        let (hub, b, c) = hub_and_two(&world, &streams, Some(document));
        world.until(
            &format!("CONTROL: the hub to hold both peers under {document}"),
            || peers(&hub) >= 2,
        );
        world.for_ms(APART_MS);
        assert_eq!(
            (peers(&b), peers(&c)),
            (1, 1),
            "under {document} each peer holds the hub alone"
        );
        for session in [c, b, hub] {
            world.close(session);
        }
    }
}
