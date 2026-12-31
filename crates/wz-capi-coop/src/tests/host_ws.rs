// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over a `ws/` link of the host's loopback: one listens and one dials the endpoint
//! it bound, the host's links with WebSocket links beside them as an ABI composes them
//! (`PosixWsLinks`), each session stepped by its read task, as an ABI's session is. What is read
//! is how the listener's read waits while its port is open.

use std::net::Ipv4Addr;
use std::ops::Deref;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_runtime_posix::host;
use wz_runtime_posix::ws::{PosixWsLinks, PosixWsOpen};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, host_links, HostLinks};
use crate::{CoopConfig, EngineHold, Session};

/// The host's links with `ws/` links over their TCP beside them.
type Links = PosixWsLinks<HostLinks, crate::LinkCount>;

type Engine = Session<Links, host::Clock>;

/// What a subscriber hears, each sample's key and payload.
type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The listener's wait bound: long, so a read that spends it is told from one woken at once.
const BOUND_MS: u32 = 2_000;

/// How many opening requests a listener answers at once.
const HANDSHAKES: usize = 4;

/// The open of a session over the host's links and their `ws/` links, under `config`.
fn open_on(config: crate::tests::Stated) -> EngineHold<Engine> {
    let policy = crate::engine::resolve_policy(&config);
    let links = host_links(Ipv4Addr::LOCALHOST, host::TcpDial::DEFAULT).waited_by_owner();
    let links = PosixWsLinks::<()>::new((), PosixWsOpen::DEFAULT, HANDSHAKES)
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

/// What a subscriber of `engine` on `pattern` hears, each sample's key and payload.
fn hear(engine: &Engine, pattern: &str) -> Heard {
    let heard: Heard = Arc::default();
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            pattern,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                }),
            ),
        )
        .expect("the session declares");
    heard
}

/// Put `payload` on `key` from `from` until `heard` holds it, each put a while after the last.
fn put_until_heard(from: &Engine, key: &str, payload: &[u8], heard: &Heard) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let stalled = Instant::now() + STALL;
    while !heard
        .lock()
        .unwrap()
        .iter()
        .any(|(at, got)| at == key && got == payload)
    {
        assert!(Instant::now() < stalled, "STALL: {key} was not heard");
        from.publish_on_wire_all(key, &WireKey::literal(), payload, &remote)
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A `ws/` listener's read waits for input past a look between the puts of a client: its port, with
/// no handshake under way, is asked once a wait finds a connection on it, and waited on by its
/// queue. Turned red by a WebSocket port asked at every step (`WsListener::asked_when_ready`
/// false), which owes the session a look at each step and bounds every read's wait at a look.
#[test]
fn a_ws_listener_s_read_waits_past_a_look_between_puts() {
    let listener = Stepped::new(open_on(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                idle_wait_ms: BOUND_MS,
                lease_ms: 60_000,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec!["ws/127.0.0.1:0".to_owned()]),
    ));
    let endpoint = crate::tests::listened(&listener)
        .pop()
        .expect("one port is bound");
    let at_lab = hear(&listener, "lab/**");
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
            .dial(vec![endpoint]),
    ));
    put_until_heard(&client, "lab/first", b"first", &at_lab);
    let kept_before = listener.takes.waits_past_look.load(Ordering::SeqCst);
    for n in 0u32..20 {
        put_until_heard(&client, "lab/n", &n.to_le_bytes(), &at_lab);
    }
    let kept = listener.takes.waits_past_look.load(Ordering::SeqCst) - kept_before;
    assert!(
        kept > 0,
        "the listener's read waited past a look between puts"
    );
}
