// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A `z_open` that scouts for its node opens to the node that answered and to no other: the
//! engine's walk looks the node up as its first dial, and each link to the locators its Hello names
//! is dialled for its zid, so a link another node answers at closes at the InitAck, as zenoh opens a link to a node it found
//! (`zenoh/src/net/runtime/orchestrator.rs` @
//! `match manager.open_transport_unicast_with_zid(endpoint, zid).await {`).
//!
//! The Hello is the test's own, sent from a socket of the scouting group in answer to the open's
//! Scout, so it can name a node other than the one listening at its locator. The group's locator
//! names the loopback interface (`#iface=lo`), where the test's socket joins it, so the Scout
//! reaches it whatever route the host gives the group; a host whose loopback carries no multicast
//! is refused by name before anything is asked. Only with `scout`: a `scout-mcu` window leaves by
//! the stack's route, whatever interface the locator names, as zenoh-pico's link does where it has
//! no interface iterator.
#![cfg(feature = "link-tcp")]
#![cfg(feature = "link-udp")]
#![cfg(all(feature = "scout", target_os = "linux", feature = "peer"))]

use std::ffi::{c_void, CString};
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wz_capi_pico::scout::{Z_CONFIG_MULTICAST_LOCATOR_KEY, Z_CONFIG_SCOUTING_TIMEOUT_KEY};
use wz_capi_pico::zid::{
    z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid, z_info_routers_zid, z_info_zid,
};
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_move, zp_config_insert,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

use super::scout_group::{group_at, group_socket, hello, Answering, S_MID_SCOUT};

/// The scouting group of the test, one no other test of the crate scouts on.
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 226);

/// A config of `entries`, opened: the session, or the code `z_open` returned.
unsafe fn open_with(entries: &[(u8, &str)]) -> Result<z_owned_session_t, i8> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        let value = CString::new(*value).unwrap();
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    match z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) {
        Z_OK => Ok(session),
        code => Err(code),
    }
}

/// A socket of the group at `port` that answers the first Scout it reads with `hello`, sent to
/// the socket that asked; whether one came.
fn answer_one_scout(port: u16, hello: Vec<u8>) -> JoinHandle<bool> {
    let socket = group_socket(GROUP, port, Duration::from_secs(5));
    std::thread::spawn(move || {
        let mut buffer = [0u8; 1024];
        while let Ok((read, asker)) = socket.recv_from(&mut buffer) {
            if read != 0 && buffer[0] & 0x1f == S_MID_SCOUT {
                return socket.send_to(&hello, asker).is_ok();
            }
        }
        false
    })
}

/// A client that scouts opens to the node whose Hello named the listener's locator, and not to
/// one whose Hello names another node there (the CONTROL, the right node, read first). Turned red
/// by a found node's zid left off its dial (`dialled_for` handed no `found_node`), or an open
/// that looks nothing up (`DialFrom::Listed` for a config that names no locator).
#[test]
fn a_scouted_open_dials_the_node_that_answered_and_no_other() {
    let _program = crate::programs::admit();
    let listen = format!("tcp/127.0.0.1:{}", free_port());
    let port = free_port();
    let group = group_at(GROUP, port);
    unsafe {
        let mut listener =
            open_with(&[(Z_CONFIG_MODE_KEY, "peer"), (Z_CONFIG_LISTEN_KEY, &listen)])
                .expect("the listener opens");
        let id = z_info_zid(z_session_loan(&listener)).id;
        let wire = &id[..=id.iter().rposition(|byte| *byte != 0).unwrap_or(0)];
        let mut other = wire.to_vec();
        other[0] ^= 0xff;
        let looked_up = |node: &[u8]| {
            let answering = answer_one_scout(port, hello(node, &listen));
            let opened = open_with(&[
                (Z_CONFIG_MULTICAST_LOCATOR_KEY, &group),
                (Z_CONFIG_SCOUTING_TIMEOUT_KEY, "2000"),
            ]);
            assert!(
                answering.join().expect("the answer"),
                "a Scout was answered"
            );
            opened
        };
        let mut found = looked_up(wire).expect("CONTROL: the node that answered is opened to");
        z_session_drop(z_session_move(&mut found));
        assert!(
            looked_up(&other).is_err(),
            "a node other than the one listening there is not opened to"
        );
        z_session_drop(z_session_move(&mut listener));
    }
}

unsafe extern "C" fn keep_zid(id: *const z_id_t, context: *mut c_void) {
    let seen = &*(context as *const Mutex<Vec<[u8; 16]>>);
    seen.lock().expect("the zids").push((*id).id);
}

/// The zids of the nodes `session` holds a link to: the peers and the routers it lists
/// (`z_info_peers_zid`, `z_info_routers_zid`), a client's links being its routers.
unsafe fn peers_of(session: &z_owned_session_t) -> Vec<[u8; 16]> {
    let seen = Mutex::new(Vec::new());
    for list in [z_info_peers_zid, z_info_routers_zid] {
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_zid(
                &mut closure,
                Some(keep_zid),
                None,
                &seen as *const Mutex<Vec<[u8; 16]>> as *mut c_void,
            ),
            Z_OK
        );
        let _ = list(z_session_loan(session), z_closure_zid_move(&mut closure));
    }
    seen.into_inner().expect("the zids")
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

/// A peer that listens on a port of its own: the session, its zid and its zid's wire form.
unsafe fn listening_peer() -> (z_owned_session_t, [u8; 16], Vec<u8>, String) {
    let listen = format!("tcp/127.0.0.1:{}", free_port());
    let session = open_with(&[(Z_CONFIG_MODE_KEY, "peer"), (Z_CONFIG_LISTEN_KEY, &listen)])
        .expect("the listener opens");
    let id = z_info_zid(z_session_loan(&session)).id;
    let wire = id[..=id.iter().rposition(|byte| *byte != 0).unwrap_or(0)].to_vec();
    (session, id, wire, listen)
}

/// A client that looked its node up and lost it looks it up again, as zenoh-pico's reopen runs its
/// whole open again, and opens to the node that answers then: no Scout leaves while its node is up
/// (the CONTROL), and once that node is gone a Scout does and the next node is opened to. Turned
/// red by a walk that dials the lost node's locators again without a look (`rest_when_lost`, the
/// `lookup-after-loss` policy read as off for this ABI), or a look that never ends in a dial.
#[test]
fn a_lost_node_is_looked_up_again_and_the_one_that_answers_then_opened_to() {
    let _program = crate::programs::admit();
    let port = free_port();
    let group = group_at(GROUP, port);
    let answering = Answering::on(GROUP, port);
    unsafe {
        let (mut first, first_id, first_wire, first_at) = listening_peer();
        answering.answer_with(hello(&first_wire, &first_at));
        let mut client = open_with(&[
            (Z_CONFIG_MULTICAST_LOCATOR_KEY, &group),
            (Z_CONFIG_SCOUTING_TIMEOUT_KEY, "2000"),
        ])
        .expect("the client opens to the node that answered");
        assert!(
            waited(Duration::from_secs(5), || peers_of(&client) == [first_id]),
            "the client holds the first node"
        );
        let looked = answering.scouts();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(
            answering.scouts(),
            looked,
            "CONTROL: no Scout leaves while the node is up"
        );
        let (mut next, next_id, next_wire, next_at) = listening_peer();
        answering.answer_with(hello(&next_wire, &next_at));
        z_session_drop(z_session_move(&mut first));
        assert!(
            waited(Duration::from_secs(10), || peers_of(&client) == [next_id]),
            "the client opens to the node that answers after the loss"
        );
        assert!(answering.scouts() > looked, "the node was looked up again");
        z_session_drop(z_session_move(&mut client));
        z_session_drop(z_session_move(&mut next));
    }
}
