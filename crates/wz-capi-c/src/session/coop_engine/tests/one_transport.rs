// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that dials two endpoints of one listener holds one transport to it, over one link, as
//! zenoh-c's session does: zenoh hands a link to a node it holds a transport to to that transport
//! (`io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`), which
//! refuses an inbound link past its one with MAX_LINKS where no multilink runs
//! (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `close::reason::MAX_LINKS`).
//! Neither end asks for more than one link to a node (`transport/unicast/max_links` left at its
//! default), so the second link is refused in its handshake and the first stays up at both ends.
//! The two peers meet in the simulated world behind this ABI (`crate::sim_world`), each over a
//! transport the program supplies, driven by the application and stepped by the world's turns, so
//! both handshakes are carried through before anything is read, with no wait on a clock.

use std::ffi::CString;
use std::sync::Mutex;

use super::*;
use crate::abi::{
    z_moved_bytes_t, z_moved_subscriber_t, z_owned_bytes_t, z_owned_subscriber_t, z_view_keyexpr_t,
};
use crate::events::{
    z_closure_link, z_closure_transport, z_info_links, z_info_transports, z_moved_closure_link_t,
    z_moved_closure_transport_t, z_owned_closure_link_t, z_owned_closure_transport_t,
};
use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use crate::sim_world::{Node, World};

type Listed = Mutex<Vec<[u8; 16]>>;

/// A peer of the world stating the world's first two locators under `role` (`listen` or
/// `connect`).
fn peer(world: &std::sync::Arc<World>, role: &str) -> Node {
    let endpoints = format!("[\"{}\", \"{}\"]", World::locator(0), World::locator(1));
    let key = if role == "listen" {
        "listen/endpoints"
    } else {
        "connect/endpoints"
    };
    world.opened(
        &[("mode", "\"peer\"".to_owned()), (key, endpoints)],
        &format!("the peer that is to {role} opens"),
    )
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

/// A put on `key` that `from` makes reaches a subscriber of it on `to` once: the subscriber's
/// declaration carried to `from` before the put is made, and the put carried before it is read.
unsafe fn crosses(
    world: &World,
    from: &z_owned_session_t,
    to: &z_owned_session_t,
    key: &str,
) -> usize {
    // SAFETY: the subscriber and the payloads are locals handed on by move; `heard` is 'static.
    unsafe {
        let heard: &'static Heard = Box::leak(Box::default());
        let key = CString::new(key).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let mut subscriber = subscribe(to, ke, heard);
        world.turns_to_rest();
        let mut payload = payload_of(5);
        assert_eq!(
            crate::put::z_put(
                z_session_loan(from),
                ke,
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
        heard.samples.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// A peer that dials both ports another peer listens on holds one transport to it over one link,
/// and the listener one to the dialler, and a put crosses each way. Both ports were dialled and
/// the listener took both streams, the second of which its handshake refused and closed. Turned
/// red by a session that makes a second face of it, which both ends then list as a second
/// transport and a second link to the same node, with both streams up.
#[test]
fn a_peer_that_dials_two_ports_of_one_listener_holds_one_transport_to_it() {
    let world = World::new();
    let listener = peer(&world, "listen");
    let dialler = peer(&world, "connect");
    world.turns_to_rest();
    // SAFETY: every handle is a session of the world's, used on this thread.
    unsafe {
        let listener_zid = crate::zid::z_info_zid(z_session_loan(&*listener)).id;
        let dialler_zid = crate::zid::z_info_zid(z_session_loan(&*dialler)).id;
        assert_eq!(
            world.streams(),
            (2, 1),
            "both ports were dialled, and one stream stays up"
        );
        assert_eq!(
            (transports_of(&listener), links_of(&listener)),
            (vec![dialler_zid], vec![dialler_zid]),
            "the listener holds one transport and one link, to the dialler"
        );
        assert_eq!(
            (transports_of(&dialler), links_of(&dialler)),
            (vec![listener_zid], vec![listener_zid]),
            "the dialler holds one transport and one link, to the listener"
        );
        assert_eq!(
            crosses(&world, &dialler, &listener, "wz/coop/one-transport/up"),
            1,
            "the dialler's put reaches the listener"
        );
        assert_eq!(
            crosses(&world, &listener, &dialler, "wz/coop/one-transport/down"),
            1,
            "the listener's put reaches the dialler"
        );
    }
    world.end([dialler, listener]);
}
