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
// the links of the cooperative engine the host gives beside its IP sockets;
// upstream has no file of them, and none of them is upstream's.

//! The links the host gives a session of the cooperative engine beside `tcp/` and `udp/`: `ws/`,
//! `serial/`, `unixpipe/`, `unixsock-stream/` and `vsock/`. Each carries a put each way where the
//! build has it, and an endpoint of its scheme is refused, to listen on and to dial alike, where the
//! build does not, as upstream refuses a locator of a link its build does not carry.

use zenoh::{Config, Wait};

use super::{opened, put_reaches, reached_at};

/// A node of `mode` that looks for nobody, listening on `listen` and dialling `connect`.
fn node(mode: &str, listen: &[&str], connect: &[&str]) -> Config {
    let mut config = super::peer(listen, connect);
    let mode = format!("{mode:?}");
    config.insert_json5("mode", &mode).expect("a mode");
    config
}

/// A put crosses each way between a peer that listens on `listened` and a client that dials
/// `dialled`, or, for none, the locator the peer says it is reached at.
fn carries(listened: &str, dialled: Option<&str>) {
    let listener = opened(node("peer", &[listened], &[]));
    let at = dialled.map_or_else(|| reached_at(&listener), str::to_owned);
    let dialler = opened(node("client", &[], &[&at]));
    for (from, to, payload) in [
        (&dialler, &listener, "the client's"),
        (&listener, &dialler, "the peer's"),
    ] {
        assert_eq!(put_reaches(from, to, payload), payload, "over {at}");
    }
    dialler.close().wait().expect("closes");
    listener.close().wait().expect("closes");
}

/// A peer that listens on `endpoint` and a client that dials it are each refused.
fn refused(endpoint: &str) {
    for config in [
        node("peer", &[endpoint], &[]),
        node("client", &[], &[endpoint]),
    ] {
        assert!(
            zenoh::open(config).wait().is_err(),
            "a build without the link opened a node of {endpoint}"
        );
    }
}

/// The CONTROL of the others: the same two nodes over `tcp/`. It is also where a build of every link
/// refuses an endpoint of a scheme no link has.
#[test]
fn a_put_crosses_a_tcp_link_each_way_and_no_link_has_an_unknown_scheme() {
    carries("tcp/127.0.0.1:0", None);
    refused("nosuch/127.0.0.1:0");
}

/// Turned red by links made without the WebSocket links (`made`'s `HostWs`), where no link carries
/// the scheme and the listener's open is refused; without the feature, by an open that drops the
/// endpoint it cannot carry and goes on.
#[test]
fn a_ws_link_carries_a_put_where_the_build_has_it() {
    #[cfg(feature = "transport_ws")]
    carries("ws/127.0.0.1:0", None);
    #[cfg(not(feature = "transport_ws"))]
    refused("ws/127.0.0.1:0");
}

/// The pair of named FIFOs is of a base of its own. Turned red as the `ws/` one is, by links made
/// without the host's FIFOs (`made`'s `with_unixpipe`).
#[test]
fn a_unixpipe_link_carries_a_put_where_the_build_has_it() {
    let base = std::env::temp_dir().join(format!("wz-zenoh-coop-pipe-{}", std::process::id()));
    let pipe = format!("unixpipe/{}", base.display());
    #[cfg(all(
        feature = "transport_unixpipe",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    carries(&pipe, Some(&pipe));
    #[cfg(not(all(
        feature = "transport_unixpipe",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    )))]
    refused(&pipe);
}

/// A peer's `unixpipe/` listener makes its request FIFO owner only where neither the document nor the
/// locator states a mode (the CONTROL), with the mode the document states for every unixpipe link
/// (`transport/link/unixpipe/file_access_mask`), and with the locator's own `file_mask` over the
/// document's, each less the process's umask as every `mkfifo` is. Turned red by links made without
/// the plan's mode (`made`'s `with_file_mask`), or by the document's mode laid over the locator's.
#[cfg(all(feature = "transport_unixpipe", target_os = "linux"))]
#[test]
fn a_unixpipe_listener_makes_its_fifo_with_the_documents_mode() {
    use std::os::unix::fs::PermissionsExt;

    let status = std::fs::read_to_string("/proc/self/status").expect("the process's status");
    let umask = status
        .lines()
        .find_map(|line| line.strip_prefix("Umask:"))
        .map(|mask| u32::from_str_radix(mask.trim(), 8).expect("an octal umask"))
        .expect("the kernel states the umask");
    let cases = [
        (None, "", 0o600),
        (Some(416), "", 0o640),
        (Some(416), "#file_mask=511", 0o777),
    ];
    for (n, (stated, suffix, mode)) in cases.into_iter().enumerate() {
        let base = std::env::temp_dir()
            .join(format!("wz-zenoh-coop-mask-{}-{n}", std::process::id()))
            .display()
            .to_string();
        let mut config = node("peer", &[&format!("unixpipe/{base}{suffix}")], &[]);
        if let Some(mask) = stated {
            let mask: u32 = mask;
            config
                .insert_json5(
                    "transport/link/unixpipe/file_access_mask",
                    &mask.to_string(),
                )
                .expect("a key zenoh reads");
        }
        let _peer = opened(config);
        let made = std::fs::metadata(format!("{base}_uplink"))
            .expect("the request FIFO is there")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            made,
            mode & !umask,
            "the document's {stated:?} and {suffix:?}"
        );
    }
}

/// The peer listens on one end's tty of a serial wire and the client dials the other's; a listener on a
/// path that is no tty opens no line and its open is refused. Turned red as the `ws/` one is, by links
/// made without the host's serial lines (`made`'s `with_serial`).
#[cfg(target_os = "linux")]
#[test]
fn a_serial_wire_carries_a_put_where_the_build_has_it() {
    let (_wire, listened, dialled) = super::serial_wire::Wire::new();
    let [listened, dialled] =
        [listened, dialled].map(|end| format!("serial/{end}#baudrate=115200"));
    #[cfg(feature = "transport_serial")]
    {
        carries(&listened, Some(&dialled));
        let none = node("peer", &["serial//dev/null#baudrate=115200"], &[]);
        let none = zenoh::open(none).wait();
        assert!(none.is_err(), "a line opened on what is no tty");
    }
    #[cfg(not(feature = "transport_serial"))]
    for end in [listened, dialled] {
        refused(&end);
    }
}

/// Turned red by links without the Unix-domain stream links beside them, which refuse the endpoint by
/// its scheme, or by a listener whose socket file the client cannot reach; without the feature, by a
/// build that binds the path, or opens a session that listens on nothing in its place.
#[cfg(unix)]
#[test]
fn a_unixsock_stream_link_carries_a_put_where_the_build_has_it() {
    // Short enough for the kernel's address, and this process's alone.
    let path = format!("/tmp/wz-zc-{}.sock", std::process::id());
    let endpoint = format!("unixsock-stream/{path}");
    #[cfg(feature = "transport_unixsock-stream")]
    {
        carries(&endpoint, Some(&endpoint));
        let _ = std::fs::remove_file(format!("{path}.lock"));
    }
    #[cfg(not(feature = "transport_unixsock-stream"))]
    {
        refused(&endpoint);
        assert!(
            std::fs::symlink_metadata(&path).is_err(),
            "no listener bound {path}"
        );
    }
}

/// A vsock port of this test process alone, on the machine's own context.
#[cfg(target_os = "linux")]
fn vsock_endpoint() -> String {
    let port = 41_000 + std::process::id() % 20_000;
    format!("vsock/VMADDR_CID_LOCAL:{port}")
}

/// It runs over the kernel's loopback transport, and a host without the module is told as one the
/// test did not run on, never as one it passed on. Turned red by links without the vsock links beside
/// them, which refuse the endpoint by its scheme.
#[cfg(all(feature = "transport_vsock", target_os = "linux"))]
#[test]
#[ignore = "needs the vsock_loopback kernel module; run by bx vsock-loopback"]
fn a_put_crosses_a_vsock_link_each_way() {
    let endpoint = vsock_endpoint();
    carries(&endpoint, Some(&endpoint));
}

/// The CONTROL is the build with the link (`a_put_crosses_a_vsock_link_each_way`). Turned red by a
/// build that opens a session over the endpoint without the feature.
#[cfg(all(not(feature = "transport_vsock"), target_os = "linux"))]
#[test]
fn a_build_without_vsock_refuses_a_vsock_endpoint() {
    refused(&vsock_endpoint());
}

/// A router the kernel gives its port tells its own subscribers of the one transport and the one link
/// another router's dial makes, and answers a get of each, on the keys of its admin space: the link
/// with the priorities and the reliability the dialled address stated, and the two ends of the
/// connection. The CONTROL is the space before the dial, which holds no transport. Turned red by a
/// transport or a link told twice or on another key than it is asked at, or by a field of either
/// document that is missing.
#[cfg(feature = "unstable")]
#[test]
fn a_router_tells_and_answers_the_transport_and_the_link_a_dial_made() {
    use wz_host_test_support::stall::until;

    let router = |listen: &[&str], connect: &[&str]| {
        let mut config = node("router", listen, connect);
        for (key, value) in [
            ("adminspace/enabled", "true"),
            ("adminspace/permissions/read", "true"),
            ("transport/unicast/qos/enabled", "true"),
        ] {
            config.insert_json5(key, value).expect("a key zenoh reads");
        }
        opened(config)
    };
    let read = |sample: &zenoh::sample::Sample| -> serde_json::Value {
        assert_eq!(
            sample.encoding(),
            &zenoh::bytes::Encoding::APPLICATION_JSON,
            "{sample:?}"
        );
        serde_json::from_slice(&sample.payload().to_bytes()).expect("a JSON document")
    };
    let listener = router(&["tcp/127.0.0.1:0"], &[]);
    let at = reached_at(&listener);
    let space = format!("@/{}/session", listener.zid());
    let answers = |key: String| -> Vec<zenoh::sample::Sample> {
        let replies = listener.get(key).wait().expect("asks");
        replies
            .iter()
            .map(|reply| reply.into_result().expect("a document"))
            .collect()
    };
    assert!(
        answers(format!("{space}/transport/unicast/**")).is_empty(),
        "CONTROL"
    );
    let transports = listener
        .declare_subscriber(format!("{space}/transport/unicast/*"))
        .wait()
        .expect("declares");
    let links = listener
        .declare_subscriber(format!("{space}/transport/unicast/**/link/*"))
        .wait()
        .expect("declares");

    let dialler = router(&[], &[&format!("{at}?rel=1;prio=1-7")]);
    let link = until("the link told", || links.try_recv().expect("it stands"));
    let transport = until("the transport told", || {
        transports.try_recv().expect("it stands")
    });
    let of_peer = format!("{space}/transport/unicast/{}", dialler.zid());
    assert_eq!(transport.key_expr().as_str(), of_peer);
    let of_link = link.key_expr().as_str().to_owned();
    assert!(
        of_link.starts_with(&format!("{of_peer}/link/")),
        "{of_link}"
    );

    for key in [&of_peer, &format!("{space}/transport/unicast/*")] {
        let [answered] = &answers(key.clone())[..] else {
            panic!("one transport is answered on {key}");
        };
        assert_eq!(answered.key_expr().as_str(), of_peer);
        assert_eq!(read(answered), read(&transport));
    }
    let said = read(&transport);
    assert_eq!(said["zid"], dialler.zid().to_string(), "{said}");
    assert_eq!(said["whatami"], "router", "{said}");
    assert_eq!(said["is_qos"], true, "{said}");

    for key in [&of_link, &format!("{of_peer}/link/**")] {
        let [answered] = &answers(key.clone())[..] else {
            panic!("one link is answered on {key}");
        };
        assert_eq!(answered.key_expr().as_str(), of_link);
        assert_eq!(read(answered), read(&link));
    }
    let said = read(&link);
    assert_eq!(said["src"], at, "{said}");
    let dst = said["dst"].as_str().expect("a locator");
    assert!(dst.starts_with("tcp/127.0.0.1:") && dst != at, "{said}");
    assert!(said["mtu"].is_number(), "{said}");
    assert_eq!(said["is_streamed"], true, "{said}");
    assert!(said["interfaces"].is_array(), "{said}");
    assert_eq!(said["priorities"]["start"], "RealTime", "{said}");
    assert_eq!(said["priorities"]["end"], "Background", "{said}");
    assert_eq!(said["reliability"], "Reliable", "{said}");
    assert_eq!(answers(format!("{space}/**")).len(), 2);

    for told in [&transports, &links] {
        assert!(told.try_recv().expect("it stands").is_none(), "told once");
    }
    transports.undeclare().wait().expect("undeclares");
    links.undeclare().wait().expect("undeclares");
    dialler.close().wait().expect("closes");
    listener.close().wait().expect("closes");
}
