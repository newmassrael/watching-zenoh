// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router role over each link of the host a node listens on: a node (`CoopConfig::node`)
//! that listens on one endpoint holds the two clients that dial it as faces of its router, and a
//! put one client sends reaches the other's subscriber. Neither client holds a link to the other,
//! so the put is heard only when the listener of that link gave the router both faces. Over
//! `tcp/`, `udp/` (`udp-listen`), `unixsock-stream/` and `quic/`, streamed and of datagrams
//! alone (`quic`, `quic-datagram`). Each session is stepped by its read task, as an ABI's is.

use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_runtime_posix::host;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid};
use crate::{CoopConfig, CoopLinks, EngineHold, Session};

/// The key the put between the clients is routed on.
const KEY: &str = "demo/links/routed";

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// A session over the links `L` of the host.
type Over<L> = Session<L, host::Clock>;

/// A session whose read task is running, closed when it is let go of.
struct Stepped<L: CoopLinks + 'static>(EngineHold<Over<L>>);

impl<L: CoopLinks + 'static> Stepped<L> {
    fn new(engine: EngineHold<Over<L>>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }
}

impl<L: CoopLinks + 'static> Deref for Stepped<L> {
    type Target = Over<L>;

    fn deref(&self) -> &Over<L> {
        &self.0
    }
}

impl<L: CoopLinks + 'static> Drop for Stepped<L> {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
    }
}

/// The configuration of a router node that listens on `listen` and dials nothing.
fn node_config(listen: &str) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Router,
            lease_ms: 60_000,
            node: Some(crate::NodeAsk {
                south: wz_session_core::region_partition::SouthPartition::Auto,
                timestamping: wz_node_time::node_clock::TimestampingEnabled::default(),
                runtime_limits: wz_session_core::limits::RuntimeLimits::BUILD,
                drop_future_timestamp: false,
                interest_timeout: None,
                link_weights: Default::default(),
            }),
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(vec![listen.to_owned()])
}

/// The configuration of the client `id` that dials `node`.
fn client_of(id: u8, node: &str) -> crate::tests::Stated {
    client_config()
        .with(|config| CoopConfig {
            lease_ms: 60_000,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(id),
            ..asks
        })
        .dial(vec![node.to_owned()])
}

/// A node that listens on `listen` and two clients that dial it, each opened by `open`: the
/// node holds both clients as faces, its router holds both, and a put of the one client is heard
/// by the other's subscriber. The clients dial `dial`, or the endpoint the node bound where none
/// is given, which is answered.
fn a_node_routes_between_two_faces_over<L: CoopLinks + 'static>(
    open: impl Fn(crate::tests::Stated) -> EngineHold<Over<L>>,
    listen: &str,
    dial: Option<&str>,
) -> String {
    let node = Stepped::new(open(node_config(listen)));
    let bound = crate::tests::listened(&node)
        .pop()
        .expect("one port is bound");
    let dialled = dial.unwrap_or(&bound);
    let sender = Stepped::new(open(client_of(0xb2, dialled)));
    let hearer = Stepped::new(open(client_of(0xc3, dialled)));
    let stalled = Instant::now() + STALL;
    while node.faces_up() < 2 {
        assert!(
            Instant::now() < stalled,
            "STALL: the node holds {} of its two clients",
            node.faces_up()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let heard: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let into = heard.clone();
    hearer
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the client declares the subscriber");
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let stalled = Instant::now() + STALL;
    // Each put a while after the last: the node routes it once the subscriber's declaration has
    // reached it, and a link that is not reliable may lose one.
    while !heard.lock().unwrap().iter().any(|got| got == b"routed") {
        assert!(
            Instant::now() < stalled,
            "STALL: the put was not routed to the other client"
        );
        sender
            .publish_on_wire_all(KEY, &WireKey::literal(), b"routed", &remote)
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(node.links_routed(), 2, "the node's router holds both faces");
    bound
}

/// A node that listens on `tcp/` holds two clients and routes between them: the CONTROL of the
/// links below, the stream listener every host build has. Turned red by a node whose router is
/// handed no face of a listener's link (`Session::hold_in_router`).
#[test]
fn a_node_on_tcp_holds_two_clients_and_routes_between_them() {
    let bound = a_node_routes_between_two_faces_over(super::open_with, "tcp/127.0.0.1:0", None);
    assert!(bound.starts_with("tcp/127.0.0.1:"), "{bound}");
}

/// A node that listens on `udp/` holds two clients, told apart by the address each datagram came
/// from, and routes between them. Turned red by a `udp/` listener that gives its socket's peers
/// one face, or whose peers' faces the router is not handed.
#[cfg(feature = "udp-listen")]
#[test]
fn a_node_on_udp_holds_two_clients_and_routes_between_them() {
    let bound = a_node_routes_between_two_faces_over(super::open_with, "udp/127.0.0.1:0", None);
    assert!(bound.starts_with("udp/127.0.0.1:"), "{bound}");
}

/// The node over the host's `unixsock-stream/` links, composed as an ABI composes them.
#[cfg(unix)]
mod unixsock {
    use wz_runtime_posix::host;
    use wz_runtime_posix::sock_stream::PosixSockStream;
    use wz_runtime_posix::unixsock::{PosixUnixsockLinks, PosixUnixsockOpen};

    use super::super::{host_links, HostLinks, LOOPBACK};
    use super::{a_node_routes_between_two_faces_over, Over};
    use crate::{ComposedLinks, EngineHold};

    /// The place of the host's sockets with a family's socket beside them.
    type Place =
        crate::OneOf<<HostLinks as ComposedLinks>::Place, crate::OneStream<PosixSockStream>>;

    /// The host's links placed in [`Place`], with `unixsock-stream/` links beside them.
    type Links =
        PosixUnixsockLinks<<HostLinks as ComposedLinks>::PlacedIn<Place>, crate::LinkCount>;

    /// The open of a session over the host's links and their Unix-domain stream links.
    fn open_on(config: crate::tests::Stated) -> EngineHold<Over<Links>> {
        let policy = crate::engine::resolve_policy(&config);
        let links = host_links(LOOPBACK, host::TcpDial::DEFAULT)
            .waited_by_owner()
            .placed_in::<Place>();
        let links = PosixUnixsockLinks::<()>::new((), PosixUnixsockOpen)
            .counted_by::<crate::LinkCount, _>(links)
            .waited_by_owner();
        Over::<Links>::open_stated_under(links, host::Clock, host::Entropy, config, policy)
            .expect("the session opens")
    }

    /// A node that listens on a `unixsock-stream/` path holds the two clients that dial the path
    /// and routes between them. Turned red by a path's listener that takes one connection, or
    /// whose connections' faces the router is not handed.
    #[test]
    fn a_node_on_a_unixsock_path_holds_two_clients_and_routes_between_them() {
        let path = format!("/tmp/wzrl{}.sock", std::process::id());
        let _ = std::fs::remove_file(&path);
        let locator = format!("unixsock-stream/{path}");
        a_node_routes_between_two_faces_over(open_on, &locator, Some(&locator));
        let _ = std::fs::remove_file(&path);
    }
}

/// The node over the host's QUIC connections, composed as an ABI composes them, under one TLS
/// block for the node and its clients.
#[cfg(feature = "quic")]
mod quic {
    use std::net::Ipv4Addr;

    use wz_platform::tls_material::CapiTlsConfig;
    use wz_runtime_posix::host;

    use super::super::{host_links, tls_material, HostLinks};
    use super::{a_node_routes_between_two_faces_over, Over};
    use crate::quic::{quic_tls, QuicConnection, QuicHost, QuicLinks};
    use crate::{ComposedLinks, EngineHold};

    /// The place of the host's sockets with a QUIC connection beside them.
    type Place = crate::OneOf<
        <HostLinks as ComposedLinks>::Place,
        crate::OneStream<QuicConnection<host::UdpSocket>>,
    >;

    /// The host's links placed in [`Place`], with `quic/` links beside them.
    type Links = QuicLinks<
        <HostLinks as ComposedLinks>::PlacedIn<Place>,
        QuicHost<host::UdpSocket>,
        crate::LinkCount,
    >;

    /// The open of a session over the host's links and its QUIC connections, under the TLS of
    /// `material`.
    fn open_on(config: crate::tests::Stated, material: &CapiTlsConfig) -> EngineHold<Over<Links>> {
        let policy = crate::engine::resolve_policy(&config);
        let links = host_links(Ipv4Addr::LOCALHOST, host::TcpDial::DEFAULT)
            .waited_by_owner()
            .placed_in::<Place>();
        let host = QuicHost::new((), quic_tls(material).expect("the config's TLS"));
        let links = QuicLinks::new((), host)
            .counted_by::<crate::LinkCount, _>(links)
            .waited_by_owner();
        Over::<Links>::open_stated_under(links, host::Clock, host::Entropy, config, policy)
            .expect("the session opens")
    }

    /// A node that listens on `quic/127.0.0.1:0` with `metadata` after it, and two clients that
    /// dial the endpoint it bound, which is answered.
    fn a_node_routes_between_two_faces_at(metadata: &str) -> String {
        let material = tls_material();
        a_node_routes_between_two_faces_over(
            |config| open_on(config, &material),
            &format!("quic/127.0.0.1:0{metadata}"),
            None,
        )
    }

    /// A node that listens on the streamed `quic/` link holds two clients, each a connection of
    /// the one endpoint, and routes between them. Turned red by an endpoint that takes one
    /// connection, or whose connections' faces the router is not handed.
    #[test]
    fn a_node_on_streamed_quic_holds_two_clients_and_routes_between_them() {
        let bound = a_node_routes_between_two_faces_at("");
        assert!(bound.starts_with("quic/127.0.0.1:"), "{bound}");
        assert!(!bound.contains("rel="), "{bound}");
    }

    /// A node that listens on a link of QUIC datagrams alone (`rel=0`) holds two clients and
    /// routes between them, the put carried on datagrams both ways. Turned red as the streamed
    /// link's test is, or by a listener that binds a streamed link for `rel=0`.
    #[cfg(feature = "quic-datagram")]
    #[test]
    fn a_node_on_quic_datagrams_holds_two_clients_and_routes_between_them() {
        let bound = a_node_routes_between_two_faces_at("?rel=0");
        assert!(bound.starts_with("quic/127.0.0.1:"), "{bound}");
        assert!(bound.ends_with("?rel=0"), "{bound}");
    }
}
