// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over a `unixsock-stream/` link of the host: one listens on a path and one dials
//! it, the host's links placed beside the family's socket and the Unix-domain stream links beside
//! them, as an ABI composes them (`PosixUnixsockLinks`), each session stepped by its read task.
//! What is read is how the listener's read waits while its port is open.

use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_runtime_posix::host;
use wz_runtime_posix::sock_stream::PosixSockStream;
use wz_runtime_posix::unixsock::{PosixUnixsockLinks, PosixUnixsockOpen};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, host_links, HostLinks, LOOPBACK};
use crate::{ComposedLinks, CoopConfig, EngineHold, Session};

/// The place of the host's sockets with a family's socket beside them.
type Place = crate::OneOf<<HostLinks as ComposedLinks>::Place, crate::OneStream<PosixSockStream>>;

/// The host's links placed in [`Place`], with `unixsock-stream/` links beside them.
type Links = PosixUnixsockLinks<<HostLinks as ComposedLinks>::PlacedIn<Place>, crate::LinkCount>;

type Engine = Session<Links, host::Clock>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The open of a session over the host's links and their Unix-domain stream links, under
/// `config`.
fn open_on(config: crate::tests::Stated) -> EngineHold<Engine> {
    let policy = crate::engine::resolve_policy(&config);
    let links = host_links(LOOPBACK, host::TcpDial::DEFAULT)
        .waited_by_owner()
        .placed_in::<Place>();
    let links = PosixUnixsockLinks::<()>::new((), PosixUnixsockOpen)
        .counted_by::<crate::LinkCount, _>(links)
        .waited_by_owner();
    Engine::open_stated_under(links, host::Clock, host::Entropy, config, policy)
        .expect("the session opens")
}

/// A session whose read task is running, closed when it is let go of.
struct Stepped(EngineHold<Engine>);

impl Stepped {
    fn new(engine: EngineHold<Engine>) -> Self {
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self(engine)
    }
}

impl Deref for Stepped {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.0
    }
}

impl Drop for Stepped {
    fn drop(&mut self) {
        SessionDrive::close(&*self.0);
    }
}

/// A `unixsock-stream/` listener's read waits for input past a look between the puts of a client: its
/// port is asked once a wait finds a connection on it. Turned red by a family's port asked at
/// every step (`SockStreamListener::asked_when_ready` false), which owes the session a look at
/// each step and bounds every read's wait at a look.
#[test]
fn a_unixsock_listener_s_read_waits_past_a_look_between_puts() {
    const KEY: &str = "demo/sock/kept";
    let path = format!("/tmp/wzcs{}.sock", std::process::id());
    let _ = std::fs::remove_file(&path);
    let locator = format!("unixsock-stream/{path}");
    let listener = Stepped::new(open_on(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                idle_wait_ms: 2_000,
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![locator.clone()]),
    ));
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the listener declares the subscriber");
    let client = Stepped::new(open_on(
        client_config()
            .with(|config| CoopConfig {
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xc1),
                ..asks
            })
            .dial(vec![locator]),
    ));
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let stalled = Instant::now() + STALL;
    while heard.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < stalled,
            "STALL: no put reached the listener"
        );
        client
            .publish_on_wire_all(KEY, &WireKey::literal(), b"first", &remote)
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(50));
    }
    let kept_before = listener.takes.waits_past_look.load(Ordering::SeqCst);
    for _ in 0..20 {
        let before = heard.load(Ordering::SeqCst);
        client
            .publish_on_wire_all(KEY, &WireKey::literal(), b"next", &remote)
            .expect("a put the link carries");
        let stalled = Instant::now() + STALL;
        while heard.load(Ordering::SeqCst) == before {
            assert!(Instant::now() < stalled, "STALL: a put was not heard");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let kept = listener.takes.waits_past_look.load(Ordering::SeqCst) - kept_before;
    assert!(
        kept > 0,
        "the listener's read waited past a look between puts"
    );
}
