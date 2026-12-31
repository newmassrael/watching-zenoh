// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Sessions over the host's named FIFOs: one listens on a `unixpipe/` base path and others dial
//! it, the host's links composed with `unixpipe/` links as `host_unixpipe` composes them for every
//! ABI (placed in `PipePlace`, wrapped by `with_unixpipe`). Each session is driven as a
//! program of its build drives it (`Driven`). Linux only: the modes are read back against the umask the kernel
//! states in `/proc/self/status`.

use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_runtime_posix::host;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::driven::Driven;
use super::{client_config, config_zid, host_links, HostLinks, LOOPBACK};
use crate::host_unixpipe::{with_unixpipe, PipePlace, WithUnixpipe};
use crate::{ComposedLinks, CoopConfig, EngineHold, OpenError, Session};

/// The place of the host's sockets with a link's FIFOs beside them.
type Place = PipePlace<<HostLinks as ComposedLinks>::Place>;

/// The host's links placed in [`Place`], with `unixpipe/` links beside them.
type Links = WithUnixpipe<<HostLinks as ComposedLinks>::PlacedIn<Place>>;

type Engine = Session<Links, host::Clock>;

/// A session of [`Engine`] as a program of the build drives it.
type Stepped = Driven<Engine>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The open of a session over the host's links and its named FIFOs, under `config`.
fn open_on(config: crate::tests::Stated) -> Result<EngineHold<Engine>, OpenError> {
    let policy = crate::engine::resolve_policy(&config);
    let links = host_links(LOOPBACK, host::TcpDial::DEFAULT)
        .waited_by_owner()
        .placed_in::<Place>();
    Engine::open_stated_under(
        with_unixpipe(links).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
}

/// A base path no other test of this process uses, short enough that its FIFOs' names fit the row
/// a locator is held in.
fn base_path() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("/tmp/wzcu{}-{n}", std::process::id())
}

/// The count and the last size of what a subscriber of one key heard.
type Heard = (Arc<AtomicUsize>, Arc<AtomicUsize>);

/// A peer that listens on `locator`, and what its subscriber of each of `keys` heard.
fn listener_on(locator: String, keys: &[&'static str]) -> (Stepped, Vec<Heard>) {
    let listener = Driven::open(move || {
        open_on(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .listen(vec![locator]),
        )
        .expect("the listener opens on its base path")
    });
    let heard = keys
        .iter()
        .map(|&key| {
            let (count, size) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let (counted, sized) = (count.clone(), size.clone());
            listener.call(move |engine| {
                engine
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                                sized.store(sample.payload.len(), Ordering::SeqCst);
                                counted.fetch_add(1, Ordering::SeqCst);
                            }),
                        ),
                    )
                    .expect("the listener declares the subscriber");
            });
            (count, size)
        })
        .collect();
    (listener, heard)
}

/// A client that dials `locator`.
fn dialler_to(locator: String, zid: u8) -> Stepped {
    Driven::open(move || {
        open_on(
            client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(zid),
                    ..asks
                })
                .dial(vec![locator]),
        )
        .expect("the dialler reaches the listener over its FIFOs")
    })
}

/// Put `payload` on `key` from `dialler` until `heard` counts one.
fn put_until_heard(
    dialler: &Stepped,
    key: &'static str,
    payload: &'static [u8],
    heard: &AtomicUsize,
) {
    let stalled = Instant::now() + STALL;
    while heard.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < stalled,
            "STALL: no put on {key} reached the listener"
        );
        dialler.call(move |engine| {
            let remote = PublishOptions::put().with_locality(Locality::Remote);
            engine
                .publish_on_wire_all(key, &WireKey::literal(), payload, &remote)
                .expect("a put the link carries");
        });
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The permission bits of the node at `path`.
fn mode_of(path: &str) -> u32 {
    std::fs::metadata(path)
        .expect("the node is there")
        .permissions()
        .mode()
        & 0o777
}

/// The process's umask, as the kernel states it.
fn umask() -> u32 {
    let status = std::fs::read_to_string("/proc/self/status").expect("the process's status");
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("Umask:"))
        .expect("the kernel states the umask");
    u32::from_str_radix(line.trim(), 8).expect("an octal umask")
}

/// Two clients of one listener each get a pair of their own and both reach it, each put arriving
/// whole. Turned red by links that are not placed beside the FIFOs (the unixpipe links'
/// `SessionLinks` does not hold, and this does not compile), by a stack without them (the
/// listener's open fails), or by a listener that serves one dial and not the next.
#[test]
fn two_clients_of_one_listener_each_reach_it_over_their_own_fifos() {
    let base = base_path();
    let (_listener, heard) =
        listener_on(format!("unixpipe/{base}"), &["demo/pipe/a", "demo/pipe/b"]);
    let first = dialler_to(format!("unixpipe/{base}"), 0xc1);
    let second = dialler_to(format!("unixpipe/{base}"), 0xc2);
    put_until_heard(&first, "demo/pipe/a", b"first", &heard[0].0);
    put_until_heard(&second, "demo/pipe/b", b"second!", &heard[1].0);
    assert_eq!(
        heard[0].1.load(Ordering::SeqCst),
        5,
        "the first put arrived whole"
    );
    assert_eq!(
        heard[1].1.load(Ordering::SeqCst),
        7,
        "the second put arrived whole"
    );
}

/// The FIFOs a link makes are its owner's alone unless its locator states a mode, and the mode a
/// locator states (`file_mask=511`, upstream's `0o777`) is the one they are made with, less the
/// process's umask as every `mkfifo` is. Turned red by a default wider than the owner's, or a
/// stated mode that does not reach `mkfifo`.
#[test]
fn a_listeners_fifo_is_owner_only_unless_its_locator_states_a_mode() {
    let base = base_path();
    let (listener, _) = listener_on(format!("unixpipe/{base}"), &[]);
    assert_eq!(mode_of(&format!("{base}_uplink")), 0o600 & !umask());
    drop(listener);

    let base = base_path();
    let (_listener, _) = listener_on(format!("unixpipe/{base}#file_mask=511"), &[]);
    assert_eq!(mode_of(&format!("{base}_uplink")), 0o777 & !umask());
}

/// A `unixpipe/` listener's read waits for input past a look between the puts of a client: its port,
/// answering no invitation, is asked once a wait finds one on its request FIFO. Turned red by a
/// unixpipe port asked at every step (`UnixpipeListener::asked_when_ready` false), which owes
/// the session a look at each step and bounds every read's wait at a look.
#[cfg(feature = "threads")]
#[test]
fn a_unixpipe_listener_s_read_waits_past_a_look_between_puts() {
    const KEY: &str = "demo/pipe/kept";
    let base = base_path();
    let listener = Driven::open(|| {
        open_on(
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
                .listen(vec![format!("unixpipe/{base}")]),
        )
        .expect("the listener opens on its base path")
    });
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
    let dialler = Driven::open(|| {
        open_on(
            client_config()
                .with(|config| CoopConfig {
                    lease_ms: 60_000,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc1),
                    ..asks
                })
                .dial(vec![format!("unixpipe/{base}")]),
        )
        .expect("the dialler reaches the listener over its FIFOs")
    });
    put_until_heard(&dialler, KEY, b"first", &heard);
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let kept_before = listener.takes.waits_past_look.load(Ordering::SeqCst);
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
    let kept = listener.takes.waits_past_look.load(Ordering::SeqCst) - kept_before;
    assert!(
        kept > 0,
        "the listener's read waited past a look between puts"
    );
}
