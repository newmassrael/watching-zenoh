// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that dials two endpoints of one listener holds one transport to it, over one link, as
//! zenoh-c's session does: zenoh hands a link to a node it holds a transport to to that transport
//! (`io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`), which
//! refuses an inbound link past its one with MAX_LINKS where no multilink runs
//! (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `close::reason::MAX_LINKS`).
//! Where neither end asks for more than one link to a node (`transport/unicast/max_links` left at its
//! default), the second link is refused in its handshake and the first stays up at both ends; where
//! both ask for two, it joins the transport that stands.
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
/// `connect`), and the entries `and`.
fn peer(world: &std::sync::Arc<World>, role: &str, and: &super::pair::Entries) -> Node {
    let endpoints = format!("[\"{}\", \"{}\"]", World::locator(0), World::locator(1));
    let key = if role == "listen" {
        "listen/endpoints"
    } else {
        "connect/endpoints"
    };
    let mut entries = vec![("mode", "\"peer\"".to_owned()), (key, endpoints)];
    entries.extend_from_slice(and);
    world.opened(&entries, &format!("the peer that is to {role} opens"))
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

/// Two peers that each listen and each dial the other hold one transport to each other over one
/// link: the link of the second to open stands, and the dial the first makes again, refused once
/// while nobody listened there, is a second link to a node it holds. Turned red as the test below,
/// and by a pair that keeps both links, each of which hands on what the other's end puts.
#[cfg(feature = "time-base")]
#[test]
fn two_peers_that_dial_each_other_hold_one_transport() {
    let world = World::new();
    let at = |n: u16| format!("[\"{}\"]", World::locator(n));
    let peer = |listens: u16, dials: u16, what: &str| {
        world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", at(listens)),
                ("connect/endpoints", at(dials)),
            ],
            what,
        )
    };
    let first = peer(0, 1, "the first peer opens");
    world.turns_to_rest();
    assert_eq!(world.dials(1), 1, "refused: nobody listens there yet");
    let second = peer(1, 0, "the second peer opens");
    // Past the first's next dial, whose period starts at a second.
    world.run_ms(5_000);
    assert!(world.dials(1) >= 2, "CONTROL: the first dialled again");
    assert_eq!(world.streams().1, 1, "one stream stays up");
    // SAFETY: every handle is a session of the world's, used on this thread.
    unsafe {
        let first_zid = crate::zid::z_info_zid(z_session_loan(&*first)).id;
        let second_zid = crate::zid::z_info_zid(z_session_loan(&*second)).id;
        assert_eq!(
            (transports_of(&first), links_of(&first)),
            (vec![second_zid], vec![second_zid])
        );
        assert_eq!(
            (transports_of(&second), links_of(&second)),
            (vec![first_zid], vec![first_zid])
        );
        assert_eq!(crosses(&world, &first, &second, "wz/coop/crossed/one"), 1);
        assert_eq!(crosses(&world, &second, &first, "wz/coop/crossed/other"), 1);
    }
    world.end([second, first]);
}

/// A peer that dials both ports another peer listens on holds one transport to it over one link,
/// and the listener one to the dialler, and a put crosses each way. Both ports were dialled and
/// the listener took both streams, the second of which its handshake refused and closed. Turned
/// red by a session that makes a second face of it, which both ends then list as a second
/// transport and a second link to the same node, with both streams up.
#[test]
fn a_peer_that_dials_two_ports_of_one_listener_holds_one_transport_to_it() {
    let world = World::new();
    let listener = peer(&world, "listen", &[]);
    let dialler = peer(&world, "connect", &[]);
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

/// Two peers that both take two links to a node (`transport/unicast/max_links`), one of which dials
/// both ports of the other, hold one transport to each other over two links: both streams stay up,
/// each end lists the other twice as a link and once as a transport, and a put crosses once each way.
/// The CONTROL is the test above, whose two ends ask for no second link. Turned red by a build whose
/// engine does not carry the multilink extension, which refuses the open, by a second link that does
/// not join the transport its peer already has (a second transport, or one link), or by a put sent on
/// both links.
#[cfg(feature = "transport_multilink")]
#[test]
fn a_peer_that_dials_twice_holds_one_transport_over_two_links() {
    let two = [("transport/unicast/max_links", "2".to_owned())];
    let world = World::new();
    let listener = peer(&world, "listen", &two);
    let dialler = peer(&world, "connect", &two);
    world.turns_to_rest();
    assert_eq!(world.streams(), (2, 2), "both streams stay up");
    // SAFETY: every handle is a session of the world's, used on this thread.
    unsafe {
        let listener_zid = crate::zid::z_info_zid(z_session_loan(&*listener)).id;
        let dialler_zid = crate::zid::z_info_zid(z_session_loan(&*dialler)).id;
        assert_eq!(
            (transports_of(&listener), links_of(&listener)),
            (vec![dialler_zid], vec![dialler_zid; 2])
        );
        assert_eq!(
            (transports_of(&dialler), links_of(&dialler)),
            (vec![listener_zid], vec![listener_zid; 2])
        );
        assert_eq!(crosses(&world, &dialler, &listener, "wz/coop/links/up"), 1);
        assert_eq!(
            crosses(&world, &listener, &dialler, "wz/coop/links/down"),
            1
        );
    }
    world.end([dialler, listener]);
}
