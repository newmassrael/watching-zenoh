// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that dials two endpoints of one listener holds one transport to it, over one link, as
//! zenoh-c's session does: zenoh hands a link to a node it holds a transport to to that transport
//! (`io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`), which
//! refuses an inbound link past its one with MAX_LINKS where no multilink runs
//! (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `close::reason::MAX_LINKS`).
//! Neither end asks for more than one link to a node (`transport/unicast/max_links` left at its
//! default), so the second link is refused in its handshake and the first stays up at both ends.

use std::ffi::CString;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::abi::{
    z_moved_bytes_t, z_moved_session_t, z_moved_subscriber_t, z_owned_bytes_t,
    z_owned_subscriber_t, z_view_keyexpr_t,
};
use crate::events::{
    z_closure_link, z_closure_transport, z_info_links, z_info_transports, z_moved_closure_link_t,
    z_moved_closure_transport_t, z_owned_closure_link_t, z_owned_closure_transport_t,
};
use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

type Listed = Mutex<Vec<[u8; 16]>>;

/// A peer of this engine stating `endpoints` under `role` (`listen` or `connect`).
unsafe fn peer(role: &str, endpoints: &[u16]) -> z_owned_session_t {
    let listed: Vec<String> = endpoints
        .iter()
        .map(|port| format!("\"tcp/127.0.0.1:{port}\""))
        .collect();
    // SAFETY: the session is handed back by move.
    unsafe {
        let (code, session) = open_stating(&[
            ("mode", "\"peer\"".to_owned()),
            (
                if role == "listen" {
                    "listen/endpoints"
                } else {
                    "connect/endpoints"
                },
                format!("[{}]", listed.join(", ")),
            ),
        ]);
        assert_eq!(code, Z_OK, "the peer that is to {role} opens");
        session
    }
}

/// The zid of the remote node of each link `session` lists.
unsafe fn links_of(session: &z_owned_session_t) -> Vec<[u8; 16]> {
    // SAFETY: the closure is a local handed on by move; its context is 'static.
    unsafe {
        let listed: &'static Listed = Box::leak(Box::default());
        let mut closure: z_owned_closure_link_t = std::mem::zeroed();
        z_closure_link(
            &mut closure,
            Some(list_link),
            None,
            (listed as *const Listed).cast_mut().cast(),
        );
        assert_eq!(
            z_info_links(
                z_session_loan(session),
                (&mut closure as *mut z_owned_closure_link_t).cast::<z_moved_closure_link_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        listed.lock().unwrap().clone()
    }
}

/// The zid of the remote node of each transport `session` lists.
unsafe fn transports_of(session: &z_owned_session_t) -> Vec<[u8; 16]> {
    // SAFETY: as `links_of`.
    unsafe {
        let listed: &'static Listed = Box::leak(Box::default());
        let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
        z_closure_transport(
            &mut closure,
            Some(list_transport),
            None,
            (listed as *const Listed).cast_mut().cast(),
        );
        assert_eq!(
            z_info_transports(
                z_session_loan(session),
                (&mut closure as *mut z_owned_closure_transport_t)
                    .cast::<z_moved_closure_transport_t>(),
            ),
            Z_OK
        );
        listed.lock().unwrap().clone()
    }
}

/// What `session` lists, its transports and its links, once a link is up and the list has not
/// changed for half a second, within a bound that only names a stall: the second link is dialled
/// after the first, and is refused or joins only once its handshake ends.
unsafe fn settled(session: &z_owned_session_t) -> (Vec<[u8; 16]>, Vec<[u8; 16]>) {
    // SAFETY: the session is the test's, live for this call.
    unsafe {
        assert!(
            within_stall(|| !links_of(session).is_empty()),
            "a link comes up"
        );
        let stall = Instant::now() + Duration::from_secs(5);
        let mut seen = (transports_of(session), links_of(session));
        let mut since = Instant::now();
        while Instant::now() < stall {
            std::thread::sleep(Duration::from_millis(50));
            let now = (transports_of(session), links_of(session));
            if now != seen {
                seen = now;
                since = Instant::now();
            } else if since.elapsed() >= Duration::from_millis(500) {
                break;
            }
        }
        seen
    }
}

/// A put on `key` that `from` makes reaches a subscriber of it on `to`.
unsafe fn crosses(from: &z_owned_session_t, to: &z_owned_session_t, key: &str) -> bool {
    // SAFETY: the subscriber and the payloads are locals handed on by move; `heard` is 'static.
    unsafe {
        let heard: &'static Heard = Box::leak(Box::default());
        let key = CString::new(key).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let mut subscriber = subscribe(to, ke, heard);
        let crossed = send_until_heard(heard, || {
            let mut payload = payload_of(5);
            crate::put::z_put(
                z_session_loan(from),
                ke,
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            )
        });
        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
        crossed
    }
}

/// A peer that dials both ports another peer listens on holds one transport to it over one link,
/// and the listener one to the dialler, and a put crosses each way. The second link is the one
/// refused: turned red by a session that makes a second face of it, which both ends then list as a
/// second transport and a second link to the same node.
#[test]
fn a_peer_that_dials_two_ports_of_one_listener_holds_one_transport_to_it() {
    let ports = [
        wz_runtime_tokio_test_support::free_port(),
        wz_runtime_tokio_test_support::free_port(),
    ];
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let mut listener = peer("listen", &ports);
        let mut dialler = peer("connect", &ports);
        let listener_zid = crate::zid::z_info_zid(z_session_loan(&listener)).id;
        let dialler_zid = crate::zid::z_info_zid(z_session_loan(&dialler)).id;

        assert_eq!(
            settled(&listener),
            (vec![dialler_zid], vec![dialler_zid]),
            "the listener holds one transport and one link, to the dialler"
        );
        assert_eq!(
            settled(&dialler),
            (vec![listener_zid], vec![listener_zid]),
            "the dialler holds one transport and one link, to the listener"
        );
        assert!(
            crosses(&dialler, &listener, "wz/coop/one-transport/up"),
            "the dialler's put reaches the listener"
        );
        assert!(
            crosses(&listener, &dialler, "wz/coop/one-transport/down"),
            "the listener's put reaches the dialler"
        );

        z_session_drop((&mut dialler as *mut z_owned_session_t).cast::<z_moved_session_t>());
        z_session_drop((&mut listener as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}
