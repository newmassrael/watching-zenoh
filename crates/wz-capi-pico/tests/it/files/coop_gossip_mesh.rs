// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two peers that each dial a third come to hold a link to each other through its gossip
//! (`gossip`, on the cooperative engine): the third tells each of the other, with the locator it
//! listens on, and each dials it. A document that turns gossip off, or that leaves its peers
//! nobody to dial, keeps the two apart.
//!
//! ```text
//! cargo test -p wz-capi-pico --features gossip,config-document,object-pool --test it files::coop_gossip_mesh::
//! ```
#![cfg(all(feature = "os-host", feature = "gossip", feature = "multi-thread"))]

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use wz_capi_pico::zid::{z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_runtime_tokio_test_support::free_port;

/// How long the sessions are waited for to come to hold the links gossip makes.
const MET_WITHIN: Duration = Duration::from_secs(10);

/// How long two sessions gossip should keep apart are watched after the hub holds both.
const APART_FOR: Duration = Duration::from_millis(1500);

/// An open session, closed and let go of once, when dropped.
struct Session(z_owned_session_t);

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the handle is live: only an open that answered `Z_OK` makes one.
        unsafe {
            let _ = z_close(z_session_loan_mut(&mut self.0), std::ptr::null());
            z_session_drop(z_session_move(&mut self.0));
        }
    }
}

/// A peer that listens on `listen` and dials `connect` when given one, under `document` when
/// given one.
unsafe fn peer(listen: &str, connect: Option<&str>, document: Option<&str>) -> Session {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let mut insert = |key: u8, value: &str| {
        let value = CString::new(value).unwrap();
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), key, value.as_ptr()),
            Z_OK
        );
    };
    insert(Z_CONFIG_MODE_KEY, "peer");
    insert(Z_CONFIG_LISTEN_KEY, listen);
    if let Some(connect) = connect {
        insert(Z_CONFIG_CONNECT_KEY, connect);
    }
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
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    assert_eq!(rc, Z_OK, "the peer on {listen} opens");
    Session(session)
}

unsafe extern "C" fn count_peer(_id: *const z_id_t, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// How many peers `session` lists (`z_info_peers_zid`).
fn peers(session: &Session) -> usize {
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
        let _ = z_info_peers_zid(z_session_loan(&session.0), z_closure_zid_move(&mut closure));
    }
    peers.load(Ordering::SeqCst)
}

/// Whether `until` holds before `within` has passed.
fn waited(within: Duration, until: impl Fn() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < within {
        if until() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    until()
}

/// A hub that listens and two peers that each listen and dial it, all under `document`.
fn hub_and_two(document: Option<&str>) -> (Session, Session, Session) {
    let at = |port: u16| format!("tcp/127.0.0.1:{port}");
    let hub_at = at(free_port());
    // SAFETY: each session is let go of once, by its drop.
    unsafe {
        let hub = peer(&hub_at, None, document);
        let b = peer(&at(free_port()), Some(&hub_at), document);
        let c = peer(&at(free_port()), Some(&hub_at), document);
        (hub, b, c)
    }
}

#[test]
fn two_peers_that_each_dial_a_hub_come_to_hold_a_link_to_each_other() {
    let _program = crate::programs::admit();
    let (hub, b, c) = hub_and_two(None);
    assert!(
        waited(MET_WITHIN, || peers(&hub) >= 2),
        "CONTROL: the hub holds both peers, it lists {}",
        peers(&hub)
    );
    assert!(
        waited(MET_WITHIN, || peers(&b) >= 2 && peers(&c) >= 2),
        "each peer holds the hub and the other, they list {} and {}",
        peers(&b),
        peers(&c)
    );
}

#[cfg(feature = "config-document")]
#[test]
fn two_peers_stay_apart_where_their_document_gives_gossip_nobody_to_dial() {
    let _program = crate::programs::admit();
    for document in [
        r#"{ scouting: { gossip: { enabled: false } } }"#,
        r#"{ scouting: { gossip: { autoconnect: { peer: [] } } } }"#,
    ] {
        let (hub, b, c) = hub_and_two(Some(document));
        assert!(
            waited(MET_WITHIN, || peers(&hub) >= 2),
            "CONTROL: the hub holds both peers under {document}, it lists {}",
            peers(&hub)
        );
        std::thread::sleep(APART_FOR);
        assert_eq!(
            (peers(&b), peers(&c)),
            (1, 1),
            "under {document} each peer holds the hub alone"
        );
    }
}
