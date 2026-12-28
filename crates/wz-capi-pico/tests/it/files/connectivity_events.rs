// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The CONNECTIVITY plane through its C exports, against a peer session.
//!
//! A C listener session is opened, transport and link listeners are declared on
//! it with the exported functions, and a second session dials in and leaves. What
//! the listeners are told, in what order, and what `z_info_transports` and
//! `z_info_links` say while the peer is there, is what a pico program sees.
//!
//! ## What each leg is here to catch
//!
//! - ORDER. pico tells a peer's arrival as a transport `PUT` and then a link
//!   `PUT`, and its departure as a link `DELETE` and then a transport `DELETE`.
//!   Both listeners write to ONE log, so the order is what the log says.
//! - VALUES. The link reports what pico's TCP link reports — a 65535-byte MTU,
//!   streamed, reliable — and not the batch size the two ends negotiated; the
//!   transport reports the peer's zid and its role as pico's bitmask.
//! - HISTORY. A listener declared with `history` is told the peers that are
//!   already connected, as `PUT`s, before anything else.
//! - FILTERS. A link listener and `z_info_links` can be narrowed to one
//!   transport, and the moved transport that narrows them is consumed — and one
//!   that holds nothing is refused with `_Z_ERR_INVALID`, with the closure
//!   released.
//! - OWNERSHIP. A refusal for want of a session leaves the closure with the
//!   caller (pico refuses before it takes it); an undeclare releases the
//!   closure's context before it returns.
//!
//! The real pico library is the oracle in `pico_connectivity_diff`, which runs
//! the same program against both.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "connectivity",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::abi::z_owned_string_t;
use wz_capi_pico::connectivity::{
    z_closure_link, z_closure_link_event, z_closure_link_event_move, z_closure_link_move,
    z_closure_transport, z_closure_transport_event, z_closure_transport_event_move,
    z_closure_transport_move, z_declare_link_events_listener, z_declare_transport_events_listener,
    z_info_links, z_info_links_options_default, z_info_links_options_t, z_info_transports,
    z_link_dst, z_link_event_kind, z_link_event_link, z_link_events_listener_move,
    z_link_events_listener_options_default, z_link_events_listener_options_t, z_link_is_reliable,
    z_link_is_streamed, z_link_mtu, z_link_src, z_link_zid, z_loaned_link_event_t, z_loaned_link_t,
    z_loaned_transport_event_t, z_loaned_transport_t, z_moved_transport_t,
    z_owned_closure_link_event_t, z_owned_closure_link_t, z_owned_closure_transport_event_t,
    z_owned_closure_transport_t, z_owned_link_events_listener_t,
    z_owned_transport_events_listener_t, z_owned_transport_t, z_transport_clone,
    z_transport_event_kind, z_transport_event_transport, z_transport_events_listener_move,
    z_transport_events_listener_options_default, z_transport_events_listener_options_t,
    z_transport_is_multicast, z_transport_is_qos, z_transport_is_shm, z_transport_move,
    z_transport_whatami, z_transport_zid, z_undeclare_link_events_listener,
    z_undeclare_transport_events_listener,
};
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_SESSION_CLOSED};
use wz_capi_pico::{
    z_config_default, z_owned_config_t, z_owned_session_t, z_session_loan, z_string_data,
    z_string_drop, z_string_len, z_string_loan, z_string_move, Z_OK, Z_SAMPLE_KIND_DELETE,
    Z_SAMPLE_KIND_PUT,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// pico's `Z_WHATAMI_CLIENT`.
const WHATAMI_CLIENT: u32 = 4;

/// What the C callbacks saw, in order, and how many contexts were released.
/// Leaked so a raw pointer to it can ride as the closures' `context`.
#[derive(Default)]
struct Sink {
    seen: Mutex<Vec<String>>,
    released: AtomicUsize,
}

fn sink() -> &'static Sink {
    Box::leak(Box::default())
}

fn ctx(sink: &'static Sink) -> *mut c_void {
    sink as *const Sink as *mut c_void
}

fn seen(sink: &Sink) -> Vec<String> {
    sink.seen.lock().unwrap().clone()
}

fn hex(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

fn kind_name(kind: i32) -> &'static str {
    if kind == Z_SAMPLE_KIND_PUT {
        "PUT"
    } else if kind == Z_SAMPLE_KIND_DELETE {
        "DEL"
    } else {
        "???"
    }
}

/// A link string through the exported accessor, as a C program reads it.
unsafe fn link_text(
    link: *const z_loaned_link_t,
    read: unsafe extern "C" fn(*const z_loaned_link_t, *mut z_owned_string_t) -> i8,
) -> String {
    let mut out: z_owned_string_t = std::mem::zeroed();
    assert_eq!(read(link, &mut out), Z_OK);
    let loaned = z_string_loan(&out);
    let bytes =
        std::slice::from_raw_parts(z_string_data(loaned) as *const u8, z_string_len(loaned));
    let text = String::from_utf8_lossy(bytes).into_owned();
    z_string_drop(z_string_move(&mut out));
    text
}

unsafe fn describe_transport(transport: *const z_loaned_transport_t) -> String {
    format!(
        "zid={} whatami={} qos={} multicast={} shm={}",
        hex(&z_transport_zid(transport).id),
        z_transport_whatami(transport),
        z_transport_is_qos(transport),
        z_transport_is_multicast(transport),
        z_transport_is_shm(transport),
    )
}

unsafe fn describe_link(link: *const z_loaned_link_t) -> String {
    format!(
        "zid={} src={} dst={} mtu={} streamed={} reliable={}",
        hex(&z_link_zid(link).id),
        link_text(link, z_link_src),
        link_text(link, z_link_dst),
        z_link_mtu(link),
        z_link_is_streamed(link),
        z_link_is_reliable(link),
    )
}

unsafe extern "C" fn on_transport_event(
    event: *mut z_loaned_transport_event_t,
    context: *mut c_void,
) {
    let sink = &*(context as *const Sink);
    let line = format!(
        "transport {} {}",
        kind_name(z_transport_event_kind(event)),
        describe_transport(z_transport_event_transport(event)),
    );
    sink.seen.lock().unwrap().push(line);
}

unsafe extern "C" fn on_link_event(event: *mut z_loaned_link_event_t, context: *mut c_void) {
    let sink = &*(context as *const Sink);
    let line = format!(
        "link {} {}",
        kind_name(z_link_event_kind(event)),
        describe_link(z_link_event_link(event)),
    );
    sink.seen.lock().unwrap().push(line);
}

unsafe extern "C" fn on_transport(transport: *mut z_loaned_transport_t, context: *mut c_void) {
    let sink = &*(context as *const Sink);
    sink.seen.lock().unwrap().push(format!(
        "listed transport {}",
        describe_transport(transport)
    ));
}

unsafe extern "C" fn on_link(link: *mut z_loaned_link_t, context: *mut c_void) {
    let sink = &*(context as *const Sink);
    sink.seen
        .lock()
        .unwrap()
        .push(format!("listed link {}", describe_link(link)));
}

unsafe extern "C" fn released(context: *mut c_void) {
    (*(context as *const Sink))
        .released
        .fetch_add(1, Ordering::SeqCst);
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// The listening session of `world`, on [`Streams::LOCATOR`].
///
/// # Safety
/// The returned session must be closed by the caller.
unsafe fn open_c_listener(world: &World, streams: &Arc<Streams>) -> Node {
    streams.open_listening(world, &mut config())
}

/// The peer: a CLIENT session that dials the listener, as a pico program's default config opens
/// one.
///
/// # Safety
/// The returned session must be closed by the caller.
#[cfg(feature = "link-tcp")]
unsafe fn open_peer(world: &World, streams: &Arc<Streams>) -> Node {
    streams.open_dialling(world, &mut config())
}

unsafe fn transport_listener(
    session: &z_owned_session_t,
    history: bool,
    sink: &'static Sink,
) -> z_owned_transport_events_listener_t {
    let mut closure: z_owned_closure_transport_event_t = std::mem::zeroed();
    z_closure_transport_event(
        &mut closure,
        Some(on_transport_event),
        Some(released),
        ctx(sink),
    );
    let mut options: z_transport_events_listener_options_t = std::mem::zeroed();
    z_transport_events_listener_options_default(&mut options);
    options.history = history;
    let mut listener: z_owned_transport_events_listener_t = std::mem::zeroed();
    assert_eq!(
        z_declare_transport_events_listener(
            z_session_loan(session),
            &mut listener,
            z_closure_transport_event_move(&mut closure),
            &options,
        ),
        Z_OK
    );
    listener
}

unsafe fn link_listener(
    session: &z_owned_session_t,
    history: bool,
    filter: *mut z_moved_transport_t,
    sink: &'static Sink,
) -> (i8, z_owned_link_events_listener_t) {
    let mut closure: z_owned_closure_link_event_t = std::mem::zeroed();
    z_closure_link_event(&mut closure, Some(on_link_event), Some(released), ctx(sink));
    let mut options: z_link_events_listener_options_t = std::mem::zeroed();
    z_link_events_listener_options_default(&mut options);
    options.history = history;
    options.transport = filter;
    let mut listener: z_owned_link_events_listener_t = std::mem::zeroed();
    let rc = z_declare_link_events_listener(
        z_session_loan(session),
        &mut listener,
        z_closure_link_event_move(&mut closure),
        &mut options,
    );
    (rc, listener)
}

/// An owned transport naming `zid`, cloned out of a loaned value the way a C
/// program clones one out of a callback.
unsafe fn transport_named(zid: [u8; 16]) -> z_owned_transport_t {
    let loaned = z_loaned_transport_t {
        zid: wz_capi_pico::zid::z_id_t { id: zid },
        whatami: WHATAMI_CLIENT,
        is_qos: false,
        is_multicast: false,
        is_shm: false,
    };
    let mut owned: z_owned_transport_t = std::mem::zeroed();
    assert_eq!(z_transport_clone(&mut owned, &loaned), Z_OK);
    owned
}

unsafe fn list_links(
    session: &z_owned_session_t,
    filter: *mut z_moved_transport_t,
    sink: &'static Sink,
) -> i8 {
    let mut closure: z_owned_closure_link_t = std::mem::zeroed();
    z_closure_link(&mut closure, Some(on_link), Some(released), ctx(sink));
    let mut options: z_info_links_options_t = std::mem::zeroed();
    z_info_links_options_default(&mut options);
    options.transport = filter;
    z_info_links(
        z_session_loan(session),
        z_closure_link_move(&mut closure),
        &mut options,
    )
}

unsafe fn list_transports(session: &z_owned_session_t, sink: &'static Sink) -> i8 {
    let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
    z_closure_transport(&mut closure, Some(on_transport), Some(released), ctx(sink));
    z_info_transports(
        z_session_loan(session),
        z_closure_transport_move(&mut closure),
    )
}

/// A peer arrives, is listed, and leaves; the listeners and the two listings
/// say what pico's do, in pico's order.
#[test]
#[cfg(feature = "link-tcp")]
fn a_peer_arriving_and_leaving_is_reported_the_way_pico_reports_it() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let listener_locator = Streams::LOCATOR.to_str().unwrap();

    let session = unsafe { open_c_listener(&world, &streams) };

    // Both listeners write to ONE log, so the order is what the log says. The
    // transport listener is declared FIRST: a watcher per listener would put it
    // ahead of the link listener on a departure as well.
    let live = sink();
    let transport_a = unsafe { transport_listener(&session, false, live) };
    let (rc, link_a) = unsafe { link_listener(&session, false, std::ptr::null_mut(), live) };
    assert_eq!(rc, Z_OK);

    // With nobody connected, the listings are empty.
    let empty = sink();
    unsafe {
        assert_eq!(list_transports(&session, empty), Z_OK);
        assert_eq!(list_links(&session, std::ptr::null_mut(), empty), Z_OK);
    }
    assert!(
        seen(empty).is_empty(),
        "nothing is connected yet: {:?}",
        seen(empty)
    );
    assert_eq!(
        empty.released.load(Ordering::SeqCst),
        2,
        "each listing consumes its closure"
    );

    // THE ARRIVAL.
    // SAFETY: the peer is closed and dropped once, at its departure below.
    let peer = unsafe { open_peer(&world, &streams) };
    let peer_zid = unsafe { wz_capi_pico::zid::z_info_zid(z_session_loan(&*peer)).id };
    let peer_hex = hex(&peer_zid);
    world.until("the arrival's transport and link events", || {
        seen(live).len() >= 2
    });
    let arrival = seen(live);
    assert_eq!(
        arrival[0],
        format!("transport PUT zid={peer_hex} whatami={WHATAMI_CLIENT} qos=false multicast=false shm=false"),
        "the transport comes first, reporting the peer's zid and role as pico's bitmask"
    );
    assert_eq!(
        arrival[1],
        format!(
            "link PUT zid={peer_hex} src={listener_locator} dst=tcp/192.0.2.11:7447 \
             mtu=65535 streamed=true reliable=true"
        ),
        "the link comes second and reports pico's TCP link (65535 B, streamed, reliable), \
         not the batch size the two ends negotiated"
    );
    assert_eq!(arrival.len(), 2, "nothing else on the arrival: {arrival:?}");

    // THE LISTINGS while the peer is there.
    let listed = sink();
    unsafe {
        assert_eq!(list_transports(&session, listed), Z_OK);
        assert_eq!(list_links(&session, std::ptr::null_mut(), listed), Z_OK);
    }
    let listed_lines = seen(listed);
    assert_eq!(
        listed_lines.len(),
        2,
        "one transport and one link: {listed_lines:?}"
    );
    assert_eq!(
        listed_lines[0],
        format!("listed transport zid={peer_hex} whatami={WHATAMI_CLIENT} qos=false multicast=false shm=false")
    );
    assert!(listed_lines[1].starts_with(&format!(
        "listed link zid={peer_hex} src={listener_locator}"
    )));

    // FILTERS. The link listing narrowed to the peer's transport still lists
    // its link, narrowed to another it lists nothing, and the moved transport
    // is consumed either way.
    let mut stranger = [0u8; 16];
    stranger[0] = 0xEE;
    let narrowed = sink();
    unsafe {
        let mut mine = transport_named(peer_zid);
        assert_eq!(
            list_links(&session, z_transport_move(&mut mine), narrowed),
            Z_OK
        );
        assert!(
            !wz_capi_pico::connectivity::z_internal_transport_check(&mine),
            "the moved transport is consumed"
        );
        let mut other = transport_named(stranger);
        assert_eq!(
            list_links(&session, z_transport_move(&mut other), narrowed),
            Z_OK
        );
    }
    assert_eq!(
        seen(narrowed).len(),
        1,
        "the peer's transport lists its link and a stranger's lists none: {:?}",
        seen(narrowed)
    );

    // A moved transport that holds nothing is refused, and the closure released.
    let refused = sink();
    unsafe {
        let mut nothing: z_owned_transport_t = std::mem::zeroed();
        assert_eq!(
            list_links(&session, z_transport_move(&mut nothing), refused),
            Z_EINVAL
        );
    }
    assert_eq!(
        refused.released.load(Ordering::SeqCst),
        1,
        "the closure is released on the refusal"
    );
    assert!(seen(refused).is_empty());

    // HISTORY. Declared now, the peer is already there, so it is replayed as
    // PUTs first — the transport and then its link.
    let replay = sink();
    let transport_b = unsafe { transport_listener(&session, true, replay) };
    let (rc, link_b) = unsafe { link_listener(&session, true, std::ptr::null_mut(), replay) };
    assert_eq!(rc, Z_OK);
    let replayed = seen(replay);
    assert_eq!(
        replayed.len(),
        2,
        "one transport and one link: {replayed:?}"
    );
    assert!(replayed[0].starts_with(&format!("transport PUT zid={peer_hex}")));
    assert!(replayed[1].starts_with(&format!("link PUT zid={peer_hex}")));

    // A link listener bound to a stranger's transport hears nothing of this peer.
    let deaf = sink();
    let (rc, link_c) = unsafe {
        let mut stranger_transport = transport_named(stranger);
        link_listener(
            &session,
            true,
            z_transport_move(&mut stranger_transport),
            deaf,
        )
    };
    assert_eq!(rc, Z_OK);
    assert!(
        seen(deaf).is_empty(),
        "a filter to another transport replays nothing"
    );

    // THE DEPARTURE: the link goes first and the transport after it, on every
    // listener.
    // SAFETY: the peer was opened above and is let go of once.
    world.close(peer);
    world.until("the departure's link and transport events", || {
        seen(live).len() >= 4
    });
    let departure = seen(live)[2..].to_vec();
    assert!(
        departure[0].starts_with(&format!("link DEL zid={peer_hex} src={listener_locator}")),
        "the link goes first: {departure:?}"
    );
    assert_eq!(
        departure[1],
        format!("transport DEL zid={peer_hex} whatami={WHATAMI_CLIENT} qos=false multicast=false shm=false"),
        "the transport goes after its link"
    );
    world.until("the history listeners' departure", || {
        seen(replay).len() >= 4
    });
    assert!(
        seen(replay)[2].starts_with("link DEL"),
        "{:?}",
        seen(replay)
    );
    assert!(
        seen(replay)[3].starts_with("transport DEL"),
        "{:?}",
        seen(replay)
    );
    assert!(
        seen(deaf).is_empty(),
        "the filtered listener still hears nothing"
    );

    // UNDECLARING releases each context before it returns, once.
    unsafe {
        let mut ta = transport_a;
        let mut la = link_a;
        assert_eq!(
            z_undeclare_transport_events_listener(z_transport_events_listener_move(&mut ta)),
            Z_OK
        );
        assert_eq!(
            z_undeclare_link_events_listener(z_link_events_listener_move(&mut la)),
            Z_OK
        );
        assert_eq!(
            live.released.load(Ordering::SeqCst),
            2,
            "both contexts released on undeclare"
        );
        // A second undeclare of a spent handle is a no-op.
        assert_eq!(
            z_undeclare_transport_events_listener(z_transport_events_listener_move(&mut ta)),
            Z_OK
        );
        assert_eq!(live.released.load(Ordering::SeqCst), 2);

        // The rest are let go of with the session.
        let (_keep_b, _keep_b2, _keep_c) = (transport_b, link_b, link_c);
        world.close(session);
    }
    assert_eq!(
        replay.released.load(Ordering::SeqCst),
        2,
        "the session's end releases what was left"
    );
    assert_eq!(deaf.released.load(Ordering::SeqCst), 1);
}

/// A dialled session lists its peer from before the OpenAck that the peer's open returns by, asked
/// here inside the send of it, and is told of the arrival as the link comes up, once. A link cut in
/// that send leaves the peer in no list, its arrival and its departure told once each. zenoh
/// holds its table of transports from before that send until the transport is in it
/// (`io/zenoh-transport/src/unicast/manager.rs` @ `guard.insert(config.zid, t.clone());`). Turned
/// red by a step that writes the OpenAck without `EventSink::opens`, a history that names a peer
/// before it is told, or an ended handshake that keeps what its link said.
#[test]
#[cfg(feature = "link-tcp")]
fn a_peer_is_listed_before_its_open_returns_and_told_once_it_stands() {
    /// The listener's second send of a handshake: the OpenAck, behind its InitAck.
    const OPEN_ACK: usize = 2;
    /// More steps of both ends than a handshake takes, two each way.
    const HANDSHAKE_STEPS: usize = 16;

    let _program = crate::programs::admit();
    for refused in [false, true] {
        let world = World::new();
        let streams = Streams::new();
        streams.record_next();
        // SAFETY: closed once, below.
        let session = unsafe { open_c_listener(&world, &streams) };
        let live = sink();
        // SAFETY: the open session above, which lets go of both at its close.
        let _transport = unsafe { transport_listener(&session, false, live) };
        // SAFETY: as above.
        let (rc, _link) = unsafe { link_listener(&session, false, std::ptr::null_mut(), live) };
        assert_eq!(rc, Z_OK);

        let (inside, history) = (sink(), sink());
        let at = core::ptr::from_ref::<z_owned_session_t>(&*session) as usize;
        let net = Arc::downgrade(&streams);
        let sends = AtomicUsize::new(0);
        streams.before_each_send(move |_| {
            if sends.fetch_add(1, Ordering::SeqCst) + 1 != OPEN_ACK {
                return;
            }
            // From another thread of the program: the session refuses its doors to the one inside
            // its transport's call.
            let asked = std::thread::spawn(move || {
                // SAFETY: the session is open and in its place for as long as it sends.
                unsafe {
                    let session = &*(at as *const z_owned_session_t);
                    assert_eq!(list_transports(session, inside), Z_OK);
                    assert_eq!(list_links(session, std::ptr::null_mut(), inside), Z_OK);
                    let _replayed = transport_listener(session, true, history);
                }
            });
            asked.join().expect("the thread asks");
            if refused {
                net.upgrade().expect("the test holds the streams").cut();
            }
        });

        // The open returns with its dial begun; the handshake is the turns'.
        // SAFETY: closed once, below.
        let peer = unsafe { open_peer(&world, &streams) };
        // SAFETY: the peer is open.
        let zid = unsafe { wz_capi_pico::zid::z_info_zid(z_session_loan(&*peer)).id };
        // Stepped by hand and not in turns: a client whose handshake is cut ends, and its step in
        // the turn the listener cuts it in would be refused.
        for _ in 0..HANDSHAKE_STEPS {
            if !seen(inside).is_empty() {
                break;
            }
            world.faces_up(&peer);
            world.faces_up(&session);
        }
        let named = |line: &String| line.contains(&format!("zid={}", hex(&zid)));
        let listed = seen(inside);
        assert_eq!(listed.len(), 2, "a transport and its link: {listed:?}");
        assert!(listed.iter().all(named), "{listed:?}");

        if refused {
            // The cut is read by the listener's next step.
            assert_eq!(world.faces_up(&session), 0, "no link came up");
            let after = sink();
            // SAFETY: the session is open.
            unsafe {
                assert_eq!(list_transports(&session, after), Z_OK);
                assert_eq!(list_links(&session, std::ptr::null_mut(), after), Z_OK);
            }
            assert!(seen(after).is_empty(), "still listed: {:?}", seen(after));
            // The listener learns of the cut from its link and not from the send, so the link it
            // had shaken hands on came and went: each is told, and told once.
            let told = seen(live);
            let kinds = ["transport PUT", "link PUT", "link DEL", "transport DEL"];
            assert_eq!(told.len(), kinds.len(), "{told:?}");
            assert!(
                told.iter()
                    .zip(kinds)
                    .all(|(line, kind)| line.starts_with(kind)),
                "{told:?}"
            );
            assert_eq!(seen(history).len(), 2, "{:?}", seen(history));
        } else {
            world.until("the arrival's events", || seen(live).len() >= 2);
            world.turn();
            assert_eq!(seen(live).len(), 2, "told once: {:?}", seen(live));
            assert!(seen(live).iter().all(named), "{:?}", seen(live));
            let told = seen(history);
            assert_eq!(told.len(), 1, "the watcher heard it as it came: {told:?}");
        }
        world.close(peer);
        world.close(session);
    }
}

/// A listener refused for want of a session, a NULL one or a closed one, takes its closure and
/// releases it once: the program moved it, and a function that accepts a moved value takes
/// ownership of it (`vendor/zenoh-pico/docs/concepts.rst` @
/// `it takes ownership of the passed object.`). pico returns from a NULL session before it reaches
/// the closure (`vendor/zenoh-pico/src/api/connectivity.c` @
/// `if (zs == NULL || _Z_RC_IS_NULL(zs)) {`), so a program that let the move stand leaks its
/// context there. Turned red by a door that reads its session before it takes the closure.
#[test]
fn a_listener_refused_for_want_of_a_session_releases_its_closure() {
    let _program = crate::programs::admit();
    unsafe {
        let refused = sink();
        let mut closure: z_owned_closure_transport_event_t = std::mem::zeroed();
        z_closure_transport_event(
            &mut closure,
            Some(on_transport_event),
            Some(released),
            ctx(refused),
        );
        let mut listener: z_owned_transport_events_listener_t = std::mem::zeroed();
        assert_eq!(
            z_declare_transport_events_listener(
                std::ptr::null(),
                &mut listener,
                z_closure_transport_event_move(&mut closure),
                std::ptr::null(),
            ),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            refused.released.load(Ordering::SeqCst),
            1,
            "a NULL session takes the closure and releases it"
        );
        assert!(
            !wz_capi_pico::connectivity::z_internal_closure_transport_event_check(&closure),
            "the closure moved is gone from its slot"
        );
        // The drop a program written for pico makes after the refusal finds a gravestone.
        wz_capi_pico::connectivity::z_closure_transport_event_drop(z_closure_transport_event_move(
            &mut closure,
        ));
        assert_eq!(refused.released.load(Ordering::SeqCst), 1);

        // A session that has been closed.
        let world = World::new();
        let streams = Streams::new();
        let mut session = open_c_listener(&world, &streams);
        world.close_keeping(&mut session);
        let taken = sink();
        let mut closure: z_owned_closure_transport_event_t = std::mem::zeroed();
        z_closure_transport_event(
            &mut closure,
            Some(on_transport_event),
            Some(released),
            ctx(taken),
        );
        let mut listener: z_owned_transport_events_listener_t = std::mem::zeroed();
        assert_eq!(
            z_declare_transport_events_listener(
                z_session_loan(&*session),
                &mut listener,
                z_closure_transport_event_move(&mut closure),
                std::ptr::null(),
            ),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            taken.released.load(Ordering::SeqCst),
            1,
            "a closed session takes the closure and releases it"
        );
        World::release(session);
    }
}
