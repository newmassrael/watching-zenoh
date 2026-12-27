// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session tells and lists of its transports and their links, through the doors, on
//! sessions of this library that meet in the simulated world (`crate::sim_world`): a listener is
//! told a peer that comes and goes once each way, by the peer's own id, and the enumerations name
//! that peer while it stands and nobody before or after.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use super::pair::{listens, LISTENERS};
use crate::abi::{z_owned_session_t, z_owned_string_t, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT};
use crate::events::{
    z_closure_link, z_closure_link_event, z_closure_transport, z_closure_transport_event,
    z_declare_link_events_listener, z_declare_transport_events_listener, z_info_links,
    z_info_transports, z_internal_link_events_listener_check,
    z_internal_transport_events_listener_check, z_link_dst, z_link_event_kind, z_link_event_link,
    z_link_is_streamed, z_link_zid, z_loaned_link_event_t, z_loaned_link_t,
    z_loaned_transport_event_t, z_loaned_transport_t, z_moved_closure_link_event_t,
    z_moved_closure_link_t, z_moved_closure_transport_event_t, z_moved_closure_transport_t,
    z_moved_link_events_listener_t, z_moved_transport_events_listener_t,
    z_owned_closure_link_event_t, z_owned_closure_link_t, z_owned_closure_transport_event_t,
    z_owned_closure_transport_t, z_owned_link_events_listener_t,
    z_owned_transport_events_listener_t, z_transport_event_kind, z_transport_event_transport,
    z_transport_events_listener_options_t, z_transport_is_multicast, z_transport_zid,
    z_undeclare_link_events_listener, z_undeclare_transport_events_listener,
};
use crate::result::Z_OK;
use crate::session::z_session_loan;
use crate::sim_world::{Node, World};
use crate::string::{z_string_data, z_string_drop, z_string_len, z_string_loan};
use crate::zid::{
    z_closure_zid, z_id_t, z_info_peers_zid, z_info_routers_zid, z_info_zid, z_moved_closure_zid_t,
    z_owned_closure_zid_t,
};

/// The id of a session, as the doors give it.
type Zid = [u8; 16];

/// How often a session was named, and the id it was named by last.
#[derive(Default)]
struct Named {
    times: AtomicUsize,
    last: Mutex<Option<Zid>>,
}

impl Named {
    fn name(&self, zid: Zid) {
        self.times.fetch_add(1, SeqCst);
        *self.last.lock().unwrap() = Some(zid);
    }

    fn read(&self) -> (usize, Option<Zid>) {
        (self.times.load(SeqCst), *self.last.lock().unwrap())
    }
}

/// What a closure of transports or of links was told: of a listener's events, by their kind; of
/// an enumeration, every one listed as one that came.
#[derive(Default)]
struct Told {
    came: Named,
    went: Named,
    multicast: AtomicUsize,
    unstreamed: AtomicUsize,
    /// Where the last link leads.
    dst: Mutex<Option<String>>,
    /// How often the closure's `drop(context)` ran.
    let_go: AtomicUsize,
}

/// A closure's context, which lives as long as the test's process.
fn told() -> &'static Told {
    Box::leak(Box::default())
}

fn context(told: &'static Told) -> *mut c_void {
    (told as *const Told).cast_mut().cast()
}

impl Told {
    /// # Safety
    /// `transport` is the door's, live for the call.
    unsafe fn transport(&self, into: &Named, transport: *const z_loaned_transport_t) {
        // SAFETY: the caller's.
        unsafe {
            into.name(z_transport_zid(transport).id);
            if z_transport_is_multicast(transport) {
                self.multicast.fetch_add(1, SeqCst);
            }
        }
    }

    /// # Safety
    /// `link` is the door's, live for the call.
    unsafe fn link(&self, into: &Named, link: *const z_loaned_link_t) {
        // SAFETY: the caller's; the string is a local, read before it is dropped.
        unsafe {
            into.name(z_link_zid(link).id);
            if !z_link_is_streamed(link) {
                self.unstreamed.fetch_add(1, SeqCst);
            }
            let mut dst: z_owned_string_t = std::mem::zeroed();
            z_link_dst(link, &mut dst);
            let text = z_string_loan(&dst);
            let bytes =
                std::slice::from_raw_parts(z_string_data(text).cast::<u8>(), z_string_len(text));
            *self.dst.lock().unwrap() = Some(String::from_utf8_lossy(bytes).into_owned());
            z_string_drop((&mut dst as *mut z_owned_string_t).cast());
        }
    }

    /// The side an event of `kind` is told on.
    fn side(&self, kind: crate::abi::z_sample_kind_t) -> &Named {
        match kind {
            Z_SAMPLE_KIND_PUT => &self.came,
            Z_SAMPLE_KIND_DELETE => &self.went,
            other => panic!("an event of the kind {other}"),
        }
    }
}

unsafe extern "C" fn on_transport_event(
    event: *mut z_loaned_transport_event_t,
    context: *mut c_void,
) {
    // SAFETY: the context is a leaked `Told`; the event is the door's, live for this call.
    unsafe {
        let told = &*(context as *const Told);
        told.transport(
            told.side(z_transport_event_kind(event)),
            z_transport_event_transport(event),
        );
    }
}

unsafe extern "C" fn on_link_event(event: *mut z_loaned_link_event_t, context: *mut c_void) {
    // SAFETY: as `on_transport_event`.
    unsafe {
        let told = &*(context as *const Told);
        told.link(
            told.side(z_link_event_kind(event)),
            z_link_event_link(event),
        );
    }
}

unsafe extern "C" fn on_transport(transport: *mut z_loaned_transport_t, context: *mut c_void) {
    // SAFETY: as `on_transport_event`.
    unsafe {
        let told = &*(context as *const Told);
        told.transport(&told.came, transport);
    }
}

unsafe extern "C" fn on_link(link: *mut z_loaned_link_t, context: *mut c_void) {
    // SAFETY: as `on_transport_event`.
    unsafe {
        let told = &*(context as *const Told);
        told.link(&told.came, link);
    }
}

unsafe extern "C" fn on_zid(zid: *const z_id_t, context: *mut c_void) {
    // SAFETY: as `on_transport_event`.
    unsafe { (*(context as *const Told)).came.name((*zid).id) }
}

/// A listener of `session`'s transports, telling `told` those that stand already where `history`.
fn listen_transports(
    session: &z_owned_session_t,
    told: &'static Told,
    history: bool,
) -> z_owned_transport_events_listener_t {
    // SAFETY: the closure and the listener are locals handed on; the context is 'static.
    unsafe {
        let mut closure: z_owned_closure_transport_event_t = std::mem::zeroed();
        z_closure_transport_event(
            &mut closure,
            Some(on_transport_event),
            Some(on_let_go),
            context(told),
        );
        let mut listener: z_owned_transport_events_listener_t = std::mem::zeroed();
        assert_eq!(
            z_declare_transport_events_listener(
                z_session_loan(session),
                &mut listener,
                (&mut closure as *mut z_owned_closure_transport_event_t)
                    .cast::<z_moved_closure_transport_event_t>(),
                &z_transport_events_listener_options_t { history },
            ),
            Z_OK
        );
        assert!(
            z_internal_transport_events_listener_check(&listener),
            "a declared listener reads as one"
        );
        listener
    }
}

/// The `drop(context)` of a listener's closure.
unsafe extern "C" fn on_let_go(context: *mut c_void) {
    // SAFETY: the context is a `Told` of the test's, which is never freed.
    unsafe { &*(context as *const Told) }
        .let_go
        .fetch_add(1, SeqCst);
}

/// A listener of `session`'s links, telling `told` none that stands already.
fn listen_links(
    session: &z_owned_session_t,
    told: &'static Told,
) -> z_owned_link_events_listener_t {
    // SAFETY: as `listen_transports`; null options are the defaults.
    unsafe {
        let mut closure: z_owned_closure_link_event_t = std::mem::zeroed();
        z_closure_link_event(
            &mut closure,
            Some(on_link_event),
            Some(on_let_go),
            context(told),
        );
        let mut listener: z_owned_link_events_listener_t = std::mem::zeroed();
        assert_eq!(
            z_declare_link_events_listener(
                z_session_loan(session),
                &mut listener,
                (&mut closure as *mut z_owned_closure_link_event_t)
                    .cast::<z_moved_closure_link_event_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        assert!(
            z_internal_link_events_listener_check(&listener),
            "a declared listener reads as one"
        );
        listener
    }
}

fn undeclare_transports(mut listener: z_owned_transport_events_listener_t) {
    // SAFETY: the listener is a live one of the test's.
    let undeclared = unsafe {
        z_undeclare_transport_events_listener(
            (&mut listener as *mut z_owned_transport_events_listener_t)
                .cast::<z_moved_transport_events_listener_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

fn undeclare_links(mut listener: z_owned_link_events_listener_t) {
    // SAFETY: the listener is a live one of the test's.
    let undeclared = unsafe {
        z_undeclare_link_events_listener(
            (&mut listener as *mut z_owned_link_events_listener_t)
                .cast::<z_moved_link_events_listener_t>(),
        )
    };
    assert_eq!(undeclared, Z_OK);
}

/// What a session lists by each of its doors: its transports, its links, and the ids of its peers
/// and of its routers.
struct Lists {
    transports: &'static Told,
    links: &'static Told,
    peers: &'static Told,
    routers: &'static Told,
}

fn lists(session: &z_owned_session_t) -> Lists {
    let lists = Lists {
        transports: told(),
        links: told(),
        peers: told(),
        routers: told(),
    };
    // SAFETY: each closure is a local handed on; its context is 'static; null options are the
    // defaults.
    unsafe {
        let session = z_session_loan(session);
        let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
        z_closure_transport(
            &mut closure,
            Some(on_transport),
            None,
            context(lists.transports),
        );
        assert_eq!(
            z_info_transports(
                session,
                (&mut closure as *mut z_owned_closure_transport_t)
                    .cast::<z_moved_closure_transport_t>()
            ),
            Z_OK
        );
        let mut closure: z_owned_closure_link_t = std::mem::zeroed();
        z_closure_link(&mut closure, Some(on_link), None, context(lists.links));
        assert_eq!(
            z_info_links(
                session,
                (&mut closure as *mut z_owned_closure_link_t).cast::<z_moved_closure_link_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
        z_closure_zid(&mut closure, Some(on_zid), None, context(lists.peers));
        assert_eq!(
            z_info_peers_zid(
                session,
                (&mut closure as *mut z_owned_closure_zid_t).cast::<z_moved_closure_zid_t>()
            ),
            Z_OK
        );
        let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
        z_closure_zid(&mut closure, Some(on_zid), None, context(lists.routers));
        assert_eq!(
            z_info_routers_zid(
                session,
                (&mut closure as *mut z_owned_closure_zid_t).cast::<z_moved_closure_zid_t>()
            ),
            Z_OK
        );
    }
    lists
}

/// A peer that dials the listener of `world`, up and at rest, and its id.
fn dials(world: &Arc<World>) -> (Node, Zid) {
    let listen = ("listen/endpoints", format!("[\"{}\"]", World::locator(1)));
    dials_as(world, "peer", Some(listen))
}

/// A session of `mode` that dials the listener of `world`, up and at rest, and its id.
fn dials_as(world: &Arc<World>, mode: &str, listen: Option<(&'static str, String)>) -> (Node, Zid) {
    let mut entries = vec![
        ("mode", format!("\"{mode}\"")),
        ("connect/endpoints", format!("[\"{}\"]", World::locator(0))),
    ];
    entries.extend(listen);
    let dialler = world.opened(&entries, "the session that dials opens");
    world.turns_to_rest();
    // SAFETY: the session is a live one of the test's.
    let zid = unsafe { z_info_zid(z_session_loan(&*dialler)) }.id;
    assert_ne!(zid, Zid::default(), "a session has an id");
    (dialler, zid)
}

/// A peer that dials is told once to the listener's transport listener and once to its link
/// listener, and so is its leaving, each by the peer's id; the transport is no group's, and the
/// link is a stream that leads to the address the peer dialled from. Turned red by a face told to
/// no sink, told twice, or told as it goes by anything but the face that went.
#[test]
fn a_peer_that_comes_and_goes_is_told_once_each_way() {
    for &(which, gateway) in LISTENERS {
        let world = World::new();
        let listener = listens(&world, gateway);
        let (transports, links) = (told(), told());
        let of_transports = listen_transports(&listener, transports, false);
        let of_links = listen_links(&listener, links);

        let (mut peer, zid) = dials(&world);
        for told in [transports, links] {
            assert_eq!(told.came.read(), (1, Some(zid)), "{which}: the peer came");
            assert_eq!(told.went.read(), (0, None), "{which}: nobody left yet");
        }
        assert_eq!(
            links.dst.lock().unwrap().as_deref(),
            Some("tcp/192.0.2.11:7447"),
            "{which}: the address the world gives the first stream accepted"
        );

        assert_eq!(world.close(&mut peer), Z_OK);
        world.turns_to_rest();
        for told in [transports, links] {
            assert_eq!(
                told.came.read(),
                (1, Some(zid)),
                "{which}: nobody came since"
            );
            assert_eq!(told.went.read(), (1, Some(zid)), "{which}: the peer left");
        }
        assert_eq!(transports.multicast.load(SeqCst), 0, "{which}");
        assert_eq!(links.unstreamed.load(SeqCst), 0, "{which}");

        undeclare_transports(of_transports);
        undeclare_links(of_links);
        world.end([listener, peer]);
    }
}

/// A listener's closure stands while the listener does and is let go of once, by the undeclaration,
/// so a program that frees its context in the closure's `drop` is told when it may. Turned red by a
/// listener that keeps its closure's three words and no owner of them, whose `drop` nothing runs.
#[test]
fn an_undeclared_listener_lets_its_closure_go_once() {
    let world = World::new();
    let session = listens(&world, None);
    let (transports, links) = (told(), told());
    let of_transports = listen_transports(&session, transports, false);
    let of_links = listen_links(&session, links);
    world.turns_to_rest();
    let let_go = || (transports.let_go.load(SeqCst), links.let_go.load(SeqCst));
    assert_eq!(let_go(), (0, 0), "both listeners stand");
    undeclare_transports(of_transports);
    assert_eq!(let_go(), (1, 0), "the transports' listener is gone");
    undeclare_links(of_links);
    assert_eq!(let_go(), (1, 1), "the links' listener is gone");
    world.end([session]);
    assert_eq!(let_go(), (1, 1), "let go of once");
}

/// A listener declared with its history is told the standing transport within the declaration, and
/// one declared without it is told nothing of that transport. Turned red by a history no declare
/// replays, or by one replayed to a listener that asked for none.
#[test]
fn a_listener_with_history_is_told_the_standing_transport_at_once() {
    let world = World::new();
    let listener = listens(&world, None);
    let (peer, zid) = dials(&world);
    let (with_history, without) = (told(), told());
    let first = listen_transports(&listener, with_history, true);
    let second = listen_transports(&listener, without, false);
    assert_eq!(with_history.came.read(), (1, Some(zid)), "told at once");
    world.turns_to_rest();
    assert_eq!(with_history.came.read(), (1, Some(zid)), "told once");
    assert_eq!(without.came.read(), (0, None), "asked for no history");
    undeclare_transports(first);
    undeclare_transports(second);
    world.end([peer, listener]);
}

/// The listener's transports, links and peers list the peer that dialled it, once each, while it
/// stands, and nobody before it came and after it left; its routers list nobody, since a peer is
/// none. Turned red by a door that reads no face, one that lists a face that went, or a peer
/// listed as a router.
#[test]
fn a_session_lists_the_peer_that_stands_and_nobody_else() {
    for &(which, gateway) in LISTENERS {
        let world = World::new();
        let listener = listens(&world, gateway);
        let nobody = |when: &str| {
            let listed = lists(&listener);
            for told in [
                listed.transports,
                listed.links,
                listed.peers,
                listed.routers,
            ] {
                assert_eq!(told.came.read(), (0, None), "{which}: {when}");
            }
        };
        nobody("before the peer came");
        let (mut peer, zid) = dials(&world);
        let listed = lists(&listener);
        for told in [listed.transports, listed.links, listed.peers] {
            assert_eq!(told.came.read(), (1, Some(zid)), "{which}");
        }
        assert_eq!(listed.routers.came.read(), (0, None), "{which}");
        assert_eq!(world.close(&mut peer), Z_OK);
        world.turns_to_rest();
        nobody("after the peer left");
        world.end([listener, peer]);
    }
}

/// A client that dialled the listener is a transport of it and in neither its peers nor its
/// routers. Turned red by a peers' list of every node that is no router.
#[test]
fn a_client_is_listed_as_a_transport_and_as_no_peer() {
    for &(which, gateway) in LISTENERS {
        let world = World::new();
        let listener = listens(&world, gateway);
        let (client, zid) = dials_as(&world, "client", None);
        let listed = lists(&listener);
        assert_eq!(listed.transports.came.read(), (1, Some(zid)), "{which}");
        for told in [listed.peers, listed.routers] {
            assert_eq!(told.came.read(), (0, None), "{which}");
        }
        world.end([listener, client]);
    }
}

/// A link that joins a transport that stands is a link event alone, as upstream tells a link added to
/// a transport (`zenoh/src/api/connectivity.rs` @
/// `fn new_link(&self, link: zenoh_link::Link) {`): of a peer that dials it at two endpoints, where
/// both take two links to a node, the listener is told two links and one transport, and as the peer
/// closes two links gone and one transport. Turned red by a joined link told to no link listener (one
/// link), or to the transport listener as a transport of its own (two).
#[cfg(feature = "transport_multilink")]
#[test]
fn a_link_that_joins_a_transport_is_a_link_event_and_no_transport_event() {
    let world = World::new();
    let both = format!("[\"{}\", \"{}\"]", World::locator(0), World::locator(1));
    let peer = |role: &'static str, what: &str| {
        world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                (role, both.clone()),
                ("transport/unicast/max_links", "2".to_owned()),
            ],
            what,
        )
    };
    let listener = peer("listen/endpoints", "the peer that listens twice opens");
    let (transports, links) = (told(), told());
    let of_transports = listen_transports(&listener, transports, false);
    let of_links = listen_links(&listener, links);

    let mut dialler = peer("connect/endpoints", "the peer that dials twice opens");
    world.turns_to_rest();
    // SAFETY: the session is a live one of the test's.
    let zid = unsafe { z_info_zid(z_session_loan(&*dialler)) }.id;
    assert_eq!(links.came.read(), (2, Some(zid)));
    assert_eq!(transports.came.read(), (1, Some(zid)));

    assert_eq!(world.close(&mut dialler), Z_OK);
    world.turns_to_rest();
    assert_eq!(links.went.read(), (2, Some(zid)));
    assert_eq!(transports.went.read(), (1, Some(zid)));

    undeclare_transports(of_transports);
    undeclare_links(of_links);
    world.end([listener, dialler]);
}
