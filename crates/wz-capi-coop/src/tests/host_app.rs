// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over the program's transport, each stepped by its read task, as an ABI's session
//! is: a program of the test's own carries each stream one session dials to the other's listener,
//! handing in on one side what the other sent, as a program hands its links in.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_runtime_posix::{PosixClock, PosixEntropy};
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramEvent, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{
    AppPort, AppTransport, LockedCall, SessionTransport, TableLock,
};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{app_links, client_config, config_zid, AppLinks};
use crate::{CoopConfig, CoopEngine, EngineHold};

type Engine = CoopEngine<AppLinks, PosixClock>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The locator the listener listens on and the dialler dials: the program's, which no socket of
/// the host's serves.
const AT: &str = "tcp/192.0.2.9:7447";

/// The program's table of links, behind a lock of the test's own.
struct Table(Mutex<AppLinkTable>);

impl TableLock for Table {
    fn lock_with(&self, f: &mut dyn FnMut(&mut AppLinkTable) -> LockedCall) -> LockedCall {
        f(&mut self.0.lock().unwrap())
    }
}

/// Which session's transport an end of the program serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Listener,
    Dialler,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Listener => Self::Dialler,
            Self::Dialler => Self::Listener,
        }
    }
}

/// The program between the two sessions: each one's transport, the listener's port, and the link
/// on the other side each stream link carries its bytes to.
#[derive(Default)]
struct Bridge {
    listener: OnceLock<Weak<AppTransport>>,
    dialler: OnceLock<Weak<AppTransport>>,
    port: Mutex<Option<LinkHandle>>,
    peers: Mutex<HashMap<(Side, LinkHandle), LinkHandle>>,
}

impl Bridge {
    /// The transport of the session on `side`, while it lasts.
    fn transport(&self, side: Side) -> Option<Arc<AppTransport>> {
        let held = match side {
            Side::Listener => &self.listener,
            Side::Dialler => &self.dialler,
        };
        held.get()?.upgrade()
    }

    /// The link on the other side that `link` of `side` carries its bytes to.
    fn peer(&self, side: Side, link: LinkHandle) -> Option<LinkHandle> {
        self.peers.lock().unwrap().get(&(side, link)).copied()
    }
}

/// The program as one session's transport sees it.
struct End(Arc<Bridge>, Side);

impl AppPort for End {
    // The listener's port is up at once; a dial is the listener's accept, up at once too.
    fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        let Self(bridge, side) = self;
        match (side, kind) {
            (Side::Listener, AppLinkKind::StreamListen) => {
                *bridge.port.lock().unwrap() = Some(link);
                ProgramOpen::Up
            }
            (Side::Dialler, AppLinkKind::StreamDial) => {
                let port = *bridge.port.lock().unwrap();
                let (Some(port), Some(listener)) = (port, bridge.transport(Side::Listener)) else {
                    return ProgramOpen::Refused;
                };
                let Ok(accepted) = listener.accepted(port, "tcp/198.51.100.3:50000") else {
                    return ProgramOpen::Refused;
                };
                let mut peers = bridge.peers.lock().unwrap();
                peers.insert((Side::Dialler, link), accepted);
                peers.insert((Side::Listener, accepted), link);
                ProgramOpen::Up
            }
            _ => ProgramOpen::Refused,
        }
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let Self(bridge, side) = self;
        let (Some(peer), Some(other)) = (bridge.peer(*side, link), bridge.transport(side.other()))
        else {
            return ProgramSend::Closed;
        };
        match other.received(peer, bytes, None) {
            Ok(()) => ProgramSend::Wrote(bytes.len()),
            Err(_) => ProgramSend::Failed,
        }
    }

    fn close(&self, link: LinkHandle) {
        let Self(bridge, side) = self;
        let peer = bridge.peers.lock().unwrap().remove(&(*side, link));
        if let (Some(peer), Some(other)) = (peer, bridge.transport(side.other())) {
            let _ = other.event(peer, ProgramEvent::Closed);
        }
    }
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

/// A session on `side` of `bridge` opened with `config`, its transport the bridge's, and the
/// transport, which the session's links hold.
fn open_on(bridge: &Arc<Bridge>, side: Side, config: CoopConfig) -> (Stepped, Arc<AppTransport>) {
    let transport = Arc::new(AppTransport::new(
        Box::new(Table(Mutex::new(AppLinkTable::new()))),
        Box::new(End(Arc::clone(bridge), side)),
    ));
    let held = match side {
        Side::Listener => &bridge.listener,
        Side::Dialler => &bridge.dialler,
    };
    assert!(
        held.set(Arc::downgrade(&transport)).is_ok(),
        "one session a side"
    );
    let links = app_links(SessionTransport::new(
        Arc::clone(&transport),
        &config.limits,
    ))
    .waited_by_owner();
    let engine = CoopEngine::open(links, PosixClock, PosixEntropy, config)
        .expect("the session opens over the program's transport");
    (Stepped::new(engine), transport)
}

/// A listener of the program's transport waits on the set it kept between the puts of a client:
/// its port is asked for a stream once a wait finds the program's accept, which wakes the wait,
/// so it owes the session no look at each step. CONTROL: each put was heard. Turned red by a
/// listener of the program's asked at every step (`AppStreamListener::asked_when_ready` false),
/// which keeps every read off its kept set.
#[test]
fn an_app_listener_s_read_waits_on_its_kept_set_between_puts() {
    const KEY: &str = "demo/app/kept";
    let bridge = Arc::new(Bridge::default());
    let (listener, _listening) = open_on(
        &bridge,
        Side::Listener,
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec![AT.to_owned()],
            idle_wait_ms: 2_000,
            lease_ms: 60_000,
            ..client_config()
        },
    );
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    listener
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            },
        )
        .expect("the listener declares the subscriber");
    let (dialler, _dialling) = open_on(
        &bridge,
        Side::Dialler,
        CoopConfig {
            endpoints: vec![AT.to_owned()],
            zid: config_zid(0xc1),
            lease_ms: 60_000,
            ..client_config()
        },
    );
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let stalled = Instant::now() + STALL;
    while heard.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < stalled,
            "STALL: no put reached the listener"
        );
        dialler
            .publish_on_wire_all(KEY, &WireKey::literal(), b"first", &remote)
            .expect("a put the link carries");
        std::thread::sleep(Duration::from_millis(50));
    }
    let kept_before = listener.takes.kept_waits.load(Ordering::SeqCst);
    for _ in 0..20 {
        let before = heard.load(Ordering::SeqCst);
        dialler
            .publish_on_wire_all(KEY, &WireKey::literal(), b"next", &remote)
            .expect("a put the link carries");
        let stalled = Instant::now() + STALL;
        while heard.load(Ordering::SeqCst) == before {
            assert!(Instant::now() < stalled, "STALL: a put was not heard");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let kept = listener.takes.kept_waits.load(Ordering::SeqCst) - kept_before;
    assert!(
        kept > 0,
        "the listener's read waited on its kept set between puts"
    );
    drop(dialler);
    drop(listener);
}
