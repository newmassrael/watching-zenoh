//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of
// what the host's stack binds a session's listeners on;
// upstream has no file of them, and none of them is upstream's.

//! What the host's stack gives a session of the cooperative engine that listens: the port it chose for
//! one named 0, the address of a host named by name, the buffers its socket is asked for, and the NICs
//! the address of a link sits on.

use wz_host_test_support::stall::until;
use zenoh::{Session, Wait};

use super::{listening, loopback_nics, matched, opened, peer, reached_at};

/// The ids of the peers `session` holds a transport to, once it holds one.
fn transports_of(session: &Session) -> Vec<String> {
    until("the session holding a transport", || {
        let transports = session.info().transports().wait();
        let ids: Vec<_> = transports.map(|held| held.zid().to_string()).collect();
        (!ids.is_empty()).then_some(ids)
    })
}

/// A port named 0 is reported by the port the stack chose, where a peer then dials the session, and
/// each lists the other among its transports. Turned red by an engine that reports no locator, or a
/// locator still naming port 0.
#[test]
fn a_port_named_0_is_reported_as_bound_and_dialled_there() {
    let (listener, bound) = listening();
    assert!(
        bound.starts_with("tcp/127.0.0.1:") && !bound.ends_with(":0"),
        "{bound}"
    );
    let dialler = opened(peer(&[], &[&bound]));
    assert_eq!(transports_of(&dialler), [listener.zid().to_string()]);
    assert_eq!(transports_of(&listener), [dialler.zid().to_string()]);
}

/// A peer listens on `tcp/localhost:0`, says the address and the port it was bound on, and another
/// that dials it there hears its put. Turned red by a listener that reads an address alone
/// (`TransportState::listen_row`), or one that says the name it was asked for and not its address.
#[test]
fn a_peer_that_listens_on_a_host_by_name_is_reached_where_it_says_it_is() {
    let listener = opened(peer(&["tcp/localhost:0"], &[]));
    let at = reached_at(&listener);
    assert!(!at.contains("localhost") && !at.ends_with(":0"), "{at}");
    let dialler = opened(peer(&[], &[&at]));
    let subscriber = dialler.declare_subscriber("lab/coop/named").wait();
    let subscriber = subscriber.expect("declares");
    let publisher = listener.declare_publisher("lab/coop/named").wait();
    let publisher = publisher.expect("declares");
    matched(&publisher);
    publisher.put("p").wait().expect("puts");
    let heard = subscriber.recv().expect("the subscriber stands");
    assert_eq!(heard.payload().to_bytes(), b"p".as_slice());
}

/// A name no host can have, its label past the 63 bytes of RFC 1035 section 2.3.4, refuses the open:
/// the host's resolver answers it itself and asks no server, whose answer or silence would be the
/// network's. Turned red by an endpoint passed over, which leaves a peer that listens nowhere.
#[test]
fn a_peer_told_to_listen_on_a_name_of_no_host_does_not_open() {
    let nowhere = format!("tcp/{}:0", "n".repeat(64));
    let opened = zenoh::open(peer(&[&nowhere], &[])).wait();
    assert!(opened.is_err(), "no host has the name");
}

/// A listener's socket is given the buffers the document states for `tcp/` links, and an endpoint's own
/// `#config` is laid over them key by key, each read back from the kernel against a socket set to the
/// same size directly; a peer that states none keeps the kernel's own (the CONTROL). Turned red by the
/// host's dial made without the plan's layer (`TcpDial::DEFAULT` in `host::links`), or by the layer laid
/// over the endpoint.
#[cfg(target_os = "linux")]
#[test]
fn a_listeners_socket_takes_the_documents_buffers_under_its_endpoints() {
    use wz_host_test_support::socket_buffers::{asked, of_listener};

    let listened = |endpoint: &str, document: &[(&str, &str)]| {
        let mut config = peer(&[&format!("tcp/127.0.0.1:0{endpoint}")], &[]);
        for (key, value) in document {
            config.insert_json5(key, value).expect("a key zenoh reads");
        }
        let session = opened(config);
        let at = reached_at(&session);
        let port = at.rsplit(':').next().and_then(|port| port.parse().ok());
        of_listener(port.unwrap_or_else(|| panic!("a port the kernel chose: {at}")))
    };
    let stated = asked(8192, 16384);
    assert_ne!(
        listened("", &[]).receive,
        stated.receive,
        "CONTROL: the kernel's own buffer differs"
    );
    const DOCUMENT: &[(&str, &str)] = &[
        ("transport/link/tcp/so_sndbuf", "8192"),
        ("transport/link/tcp/so_rcvbuf", "16384"),
    ];
    assert_eq!(listened("", DOCUMENT), stated);
    assert_eq!(
        listened("#so_rcvbuf=32768", DOCUMENT),
        asked(8192, 32768),
        "the endpoint's own over the document's"
    );
}

/// A session's sockets are placed as its endpoints state, read back from the kernel: the listener's on
/// the device it names, the dial's at the address it binds by, each with its mark; the put of a link
/// between them still arrives. Turned red by an open that refuses the keys, or one whose dial or
/// listener is not handed the endpoint they stand in.
#[cfg(target_os = "linux")]
#[test]
fn a_sessions_sockets_are_placed_as_its_endpoints_state() {
    use wz_host_test_support::socket_place::{of_dial_to, of_listener};

    let listener = opened(peer(&["tcp/127.0.0.1:0#iface=lo;dscp=0x28"], &[]));
    let at = reached_at(&listener);
    let port = at.rsplit(':').next().and_then(|port| port.parse().ok());
    let port = port.unwrap_or_else(|| panic!("a port the kernel chose: {at}"));
    let held = of_listener(port);
    assert_eq!((held.device.as_str(), held.class), ("lo", 0x28));
    let dialler = opened(peer(&[], &[&format!("{at}#bind=127.0.0.2:0;dscp=0x50")]));
    let subscriber = dialler.declare_subscriber("lab/coop/placed").wait();
    let subscriber = subscriber.expect("declares");
    let publisher = listener.declare_publisher("lab/coop/placed").wait();
    let publisher = publisher.expect("declares");
    matched(&publisher);
    let held = of_dial_to(port);
    assert_eq!((held.device.as_str(), held.class), ("", 0x50));
    assert_eq!(held.local.ip().octets(), [127, 0, 0, 2]);
    publisher.put("p").wait().expect("puts");
    let heard = subscriber.recv().expect("the subscriber stands");
    assert_eq!(heard.payload().to_bytes(), b"p".as_slice());
}

/// Each end of a link over loopback lists the NICs the host names for its loopback address, the names
/// its stack gave the link's local address when the link was made. Turned red by a link that keeps no
/// NIC of its making, listed as none (upstream's reading of a lookup that failed), or one that names
/// another NIC than its stack's.
#[test]
fn a_link_over_loopback_lists_the_nics_its_stack_names() {
    let (listener, at) = listening();
    let dialler = opened(peer(&[], &[&at]));
    for (end, session) in [("the dialler", &dialler), ("the listener", &listener)] {
        let listed = until("the session holding a link", || {
            let links = session.info().links().wait();
            let nics: Vec<Vec<String>> = links.map(|link| link.interfaces().to_vec()).collect();
            (!nics.is_empty()).then_some(nics)
        });
        assert_eq!(listed, [loopback_nics()], "{end}");
    }
}
