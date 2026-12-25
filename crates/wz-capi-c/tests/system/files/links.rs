// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links a session opens on the host, by the scheme of an endpoint, and the socket options it
//! gives them. The links with material or a device of their own are files beside this one.

use wz_capi_c::result::Z_ENETWORK;
#[cfg(any(feature = "config-verdict", feature = "transport_ws"))]
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::z_internal_session_check;

use crate::session::{a_put_crosses, dialled, dialling, listening, port_of};

/// A peer that listens on `endpoint`, whose port the host chooses, is reached by a client that dials
/// it there, whose put arrives whole.
fn a_put_crosses_the_link_of(scheme: &str, metadata: &str) {
    let peer = listening(&format!("{scheme}/127.0.0.1:0{metadata}"), &[]);
    let at = format!("{scheme}/127.0.0.1:{}{metadata}", port_of(&peer));
    a_put_crosses(&dialled(&at, &[]), &peer, "wz/links/ip", 9);
}

/// Turned red by an open that lists no listener, or one that answers without a link.
#[test]
fn a_client_reaches_a_peer_over_tcp() {
    a_put_crosses_the_link_of("tcp", "");
}

/// A client whose one endpoint refuses its dial, of zenoh's default document besides, is a session
/// that could not be established: the engine dialled it and reached nothing. Turned red by a build
/// whose links hold less than the document's batch (the open is refused before it dials, with
/// another code), and by an open that answers without a link.
#[test]
fn a_client_whose_endpoint_refuses_it_opens_nothing() {
    let dead = wz_host_test_support::refusing_port();
    let (code, refused) = dialling(&format!("tcp/{}", dead.addr()), &[]);
    assert_eq!(code, Z_ENETWORK);
    // SAFETY: the session the open wrote.
    assert!(!unsafe { z_internal_session_check(&*refused) });
}

/// Turned red by a build whose `link-udp` leaves the host's links without their datagram links,
/// whose dial of a `udp/` locator is refused.
#[cfg(feature = "link-udp")]
#[test]
fn a_client_reaches_a_peer_over_udp() {
    a_put_crosses_the_link_of("udp", "");
}

/// The peer listens on and the client dials an endpoint that names the loopback device
/// (`#iface=lo`): under zenoh-c's `udp-interface-bind`, `device`, each socket is bound to that device,
/// as zenoh's UDP link binds it, and the put still arrives. Turned red by an open that refuses the
/// key, or a socket bound where the loopback does not reach.
#[cfg(all(feature = "link-udp", target_os = "linux"))]
#[test]
fn a_client_reaches_a_peer_over_udp_through_a_named_device() {
    use wz_session_core::policy::{Original, UdpInterfaceBind};
    assert_eq!(
        UdpInterfaceBind::of_original(Original::ZenohC),
        UdpInterfaceBind::Device
    );
    a_put_crosses_the_link_of("udp", "#iface=lo");
}

/// The sockets of a `tcp/` and a `udp/` link are placed as their endpoints state, read back from the
/// kernel: the peer's port on the device it names, the client's socket at the address it binds by,
/// each with its mark, and a put crosses between them. Turned red by a library whose links are
/// built without `link-socket-place`, which refuses the keys as zenoh's does not.
#[cfg(target_os = "linux")]
#[test]
fn the_sockets_of_a_link_are_placed_as_their_endpoints_state() {
    use wz_host_test_support::socket_place::{of_datagram_port, of_dial_to, of_listener};

    let schemes: &[&str] = &[
        "tcp",
        #[cfg(feature = "link-udp")]
        "udp",
    ];
    for scheme in schemes {
        let peer = listening(&format!("{scheme}/127.0.0.1:0#iface=lo;dscp=0x28"), &[]);
        let port = port_of(&peer);
        let held = match *scheme {
            "tcp" => of_listener(port),
            _ => of_datagram_port(port),
        };
        assert_eq!((held.device.as_str(), held.class), ("lo", 0x28), "{scheme}");
        let at = format!("{scheme}/127.0.0.1:{port}#bind=127.0.0.2:0;dscp=0x50");
        let client = dialled(&at, &[]);
        let held = of_dial_to(port);
        assert_eq!((held.device.as_str(), held.class), ("", 0x50), "{scheme}");
        assert_eq!(held.local.ip().octets(), [127, 0, 0, 2], "{scheme}");
        a_put_crosses(&client, &peer, "wz/links/placed", 9);
    }
}

/// The WebSocket upgrade and its framing carry the session over the host's TCP. Turned red by links
/// built without the WebSocket stack (the `ws/` endpoint is a scheme the stack does not carry and
/// neither open answers `Z_OK`), or by framing that drops or alters what it carries. The host is
/// named and not numbered at both ends: a name refused, to listen on or to dial, before the
/// network's resolver is asked turns it red too.
#[cfg(feature = "transport_ws")]
#[test]
fn a_client_reaches_a_peer_over_ws() {
    let peer = listening("ws/localhost:0", &[]);
    let at = format!("ws/localhost:{}", port_of(&peer));
    a_put_crosses(&dialled(&at, &[]), &peer, "wz/links/ws", 9);
}

/// A plain `tcp/` client at a `ws/` listener's port opens nothing: the listener reads a WebSocket
/// upgrade, which a session's first message is not. Beside it, the CONTROL: a `ws/` client at the
/// same port opens, so the refusal is the upgrade's and not the listener's absence. Turned red by a
/// listener that reads a session over the bare stream.
#[cfg(feature = "transport_ws")]
#[test]
fn a_plain_tcp_client_does_not_open_with_a_ws_listener() {
    let peer = listening("ws/127.0.0.1:0", &[]);
    let port = port_of(&peer);
    let (code, refused) = dialling(&format!("tcp/127.0.0.1:{port}"), &[]);
    assert_ne!(code, Z_OK, "a plain tcp/ client opened with a ws/ listener");
    // SAFETY: the session the open wrote.
    assert!(!unsafe { z_internal_session_check(&*refused) });
    dialled(&format!("ws/127.0.0.1:{port}"), &[]);
}

/// A `unixsock-stream/` listener is reached at its path, and once its session is gone a client at
/// that path opens nothing. Turned red by host links without the Unix-domain stream links beside
/// them, which refuse the endpoint by its scheme, or by a session that leaves its listener behind.
#[cfg(all(feature = "transport_unixsock-stream", unix))]
#[test]
fn a_client_reaches_a_peer_over_a_unix_socket_until_it_closes() {
    let place = tempfile::tempdir().expect("a directory of the test's own");
    let path = place.path().join("peer.sock");
    let endpoint = format!("unixsock-stream/{}", path.to_str().expect("a UTF-8 path"));
    let peer = listening(&endpoint, &[]);
    a_put_crosses(&dialled(&endpoint, &[]), &peer, "wz/links/unixsock", 9);
    drop(peer);
    let (code, _refused) = dialling(&endpoint, &[]);
    assert_eq!(code, Z_ENETWORK, "nothing listens at the path");
}

/// A put crosses a `vsock/` link over the kernel's loopback transport (`vsock_loopback`), without
/// which this fails by its name. Turned red by host links without the vsock links beside them, which
/// refuse the endpoint by its scheme, or by a listener the peer's open cannot bind.
#[cfg(all(feature = "transport_vsock", target_os = "linux"))]
#[test]
fn a_client_reaches_a_peer_over_vsock() {
    use crate::session::locator_of;

    let peer = listening("vsock/VMADDR_CID_LOCAL:VMADDR_PORT_ANY", &[]);
    let at = locator_of(&peer);
    a_put_crosses(&dialled(&at, &[]), &peer, "wz/links/vsock", 9);
}

/// A peer's listener socket is given the buffers the config states for `tcp/` links, and an
/// endpoint's own `#config` is laid over them key by key, each read back from the kernel against a
/// socket asked for the same sizes; a peer that states none keeps the kernel's own (the CONTROL).
/// Turned red by the host's dial made without the plan's layer (`tcp_dial` handed
/// `StreamBuffers::NONE` in `open_planned`).
#[cfg(target_os = "linux")]
#[test]
fn a_peers_listener_takes_the_configs_buffers_under_its_endpoints() {
    use wz_host_test_support::socket_buffers::{asked, of_listener};

    let listened = |own: &str, stated: &[(&str, String)]| {
        let peer = listening(&format!("tcp/127.0.0.1:0{own}"), stated);
        of_listener(port_of(&peer))
    };
    let stated = asked(8192, 16384);
    assert_ne!(
        listened("", &[]).receive,
        stated.receive,
        "CONTROL: the kernel's own buffer differs"
    );
    let config = [
        ("transport/link/tcp/so_sndbuf", "8192".to_owned()),
        ("transport/link/tcp/so_rcvbuf", "16384".to_owned()),
    ];
    assert_eq!(listened("", &config), stated);
    assert_eq!(
        listened("#so_rcvbuf=32768", &config),
        asked(8192, 32768),
        "the endpoint's own over the config's"
    );
}

/// The scheme door answers for the links the sessions open: a scheme is listed exactly where the
/// build has its links, and a peer that listens on one that needs no material opens exactly then.
/// The rest are opened by the files that hold their material. Turned red by a door that reads
/// another engine's schemes, or a list spelled apart from the links the build gives the engine.
#[cfg(feature = "config-verdict")]
#[test]
fn the_scheme_door_lists_what_the_sessions_links_open() {
    use crate::session::open;
    use wz_capi_c::config_verdict::{
        wz_capi_c_config_link_scheme, wz_capi_c_config_link_scheme_count,
    };

    let listed: Vec<String> = (0..wz_capi_c_config_link_scheme_count())
        .map(|index| {
            // SAFETY: an index the count bounds; the name is a static NUL-terminated string.
            unsafe { std::ffi::CStr::from_ptr(wz_capi_c_config_link_scheme(index)) }
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    for (scheme, carried) in [
        (
            "unixsock-stream",
            cfg!(all(feature = "transport_unixsock-stream", not(windows))),
        ),
        ("tls", cfg!(feature = "transport_tls")),
        ("quic", cfg!(feature = "transport_quic")),
        ("serial", cfg!(feature = "transport_serial")),
        (
            "vsock",
            cfg!(all(feature = "transport_vsock", target_os = "linux")),
        ),
    ] {
        let named = listed.iter().any(|one| one == scheme);
        assert_eq!(named, carried, "{scheme} in {listed:?}");
    }
    let place = tempfile::tempdir().expect("a directory of the test's own");
    let pipe = format!("{}/pipe", place.path().to_str().expect("a UTF-8 path"));
    for (scheme, at, carried) in [
        ("tcp", "127.0.0.1:0", true),
        ("udp", "127.0.0.1:0", cfg!(feature = "link-udp")),
        ("ws", "127.0.0.1:0", cfg!(feature = "transport_ws")),
        (
            "unixpipe",
            pipe.as_str(),
            cfg!(all(feature = "transport_unixpipe", unix)),
        ),
    ] {
        let named = listed.iter().any(|one| one == scheme);
        assert_eq!(named, carried, "{scheme} in {listed:?}");
        let (code, _session) = open(&[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("[\"{scheme}/{at}\"]")),
        ]);
        assert_eq!(code == Z_OK, carried, "{scheme}: {code}");
    }
}
