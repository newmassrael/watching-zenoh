// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions over a `tls/` link of the host's loopback: one listens and one dials the endpoint
//! it bound, the host's links under the secure channel an ABI gives them (`with_tls`), each
//! session stepped by its read task, as an ABI's session is. What is read is how the listener's
//! read waits while its port is open.

use std::net::{Ipv4Addr, TcpStream};
use std::ops::Deref;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_platform::tls_material::CapiTlsConfig;
use wz_runtime_posix::stream::PosixTcpDial;
use wz_runtime_posix::{PosixClock, PosixEntropy};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, tls_material};
use crate::tls::HostTls;
use crate::{ComposedLinks, CoopConfig, CoopEngine, EngineHold};

/// The host's links with their `tls/` links over the secure channel of the build.
type Links = <<wz_runtime_posix::links::PosixLinks<crate::LinkCount> as ComposedLinks>::WithTls<
    HostTls<PosixTcpDial, PosixClock>,
> as ComposedLinks>::Closed;

type Engine = CoopEngine<Links, PosixClock>;

/// How long a wait for an event of the sessions may take before the test calls the run stalled: a
/// guard against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(20);

/// The listener's wait bound: long, so a read that spends it is told from one woken at once.
const BOUND_MS: u32 = 2_000;

/// The open of a session over the host's links and their `tls/` links, under `config` and the
/// TLS of `material`.
fn open_on(config: CoopConfig, material: &CapiTlsConfig) -> EngineHold<Engine> {
    let policy = crate::engine::resolve_policy(&config);
    let tls = HostTls::from_config(PosixTcpDial::DEFAULT, material, 10_000, &PosixClock)
        .unwrap_or_else(|_| panic!("the config's TLS"));
    let links =
        wz_runtime_posix::links::PosixLinks::new(Ipv4Addr::LOCALHOST, PosixTcpDial::DEFAULT)
            .counted_by::<crate::LinkCount>()
            .with_tls(tls)
            .closed()
            .waited_by_owner();
    Engine::open_with_policy(links, PosixClock, PosixEntropy, config, policy)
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
fn hear(engine: &Engine, pattern: &str) -> Arc<Mutex<Vec<(String, Vec<u8>)>>> {
    let heard: Arc<Mutex<Vec<(String, Vec<u8>)>>> = Arc::default();
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            pattern,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                }),
            },
        )
        .expect("the session declares");
    heard
}

/// Put `payload` on `key` from `from` until `heard` holds it, each put a while after the last.
fn put_until_heard(
    from: &Engine,
    key: &str,
    payload: &[u8],
    heard: &Mutex<Vec<(String, Vec<u8>)>>,
) {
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

/// A listener on `tls/127.0.0.1:0` whose read waits at most [`BOUND_MS`], the endpoint it
/// bound, a client that dialled it, and what the listener hears on `lab/**`, a first put heard.
fn listener_and_client(
    material: &CapiTlsConfig,
) -> (Stepped, String, Stepped, Arc<Mutex<Vec<(String, Vec<u8>)>>>) {
    let listener = Stepped::new(open_on(
        CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa1),
            listen: vec!["tls/127.0.0.1:0".to_owned()],
            idle_wait_ms: BOUND_MS,
            lease_ms: 60_000,
            ..client_config()
        },
        material,
    ));
    let endpoint = listener.listening().pop().expect("one port is bound");
    let at_lab = hear(&listener, "lab/**");
    let client = Stepped::new(open_on(
        CoopConfig {
            endpoints: vec![endpoint.clone()],
            zid: config_zid(0xc1),
            lease_ms: 60_000,
            ..client_config()
        },
        material,
    ));
    put_until_heard(&client, "lab/first", b"first", &at_lab);
    (listener, endpoint, client, at_lab)
}

/// The passes the listener's read gathered whole over `for_ms`.
fn gathers_over(listener: &Engine, for_ms: u64) -> usize {
    let from = listener.takes.pass_gathers.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(for_ms));
    listener.takes.pass_gathers.load(Ordering::SeqCst) - from
}

/// A `tls/` listener's read waits on the set it kept between the puts of a client, and gathers
/// almost no pass while nothing comes: its port, with no handshake under way, is asked once a
/// wait finds a connection on it, and waited on by its socket. Turned red by a secure port that
/// is asked at every step (`TlsListener::asked_when_ready` false, or not passed through
/// `StreamPort` or the ABI's timed listener), which owes the session a look at each step and
/// keeps every read off its kept set, or one that gives no wait (`TlsListener::input_wait`
/// none), which has the read look again each millisecond.
#[test]
fn a_tls_listener_s_read_waits_on_its_kept_set_between_puts() {
    let material = tls_material();
    let (listener, _endpoint, client, at_lab) = listener_and_client(&material);
    let idle = gathers_over(&listener, 500);
    let kept_before = listener.takes.kept_waits.load(Ordering::SeqCst);
    for n in 0u32..20 {
        put_until_heard(&client, "lab/n", &n.to_le_bytes(), &at_lab);
    }
    let kept = listener.takes.kept_waits.load(Ordering::SeqCst) - kept_before;
    assert!(
        kept > 0,
        "the listener's read waited on its kept set between puts"
    );
    assert!(
        idle < 50,
        "{idle} passes gathered in 500 ms with nothing coming"
    );
}

/// A handshake under way on a `tls/` port is waited on by its connection's socket: a peer that
/// connected and sent nothing has the listener's read wait for its records, not look again each
/// millisecond. Turned red by a pending handshake that gives no wait (`TlsListener::input_wait`
/// none while one is under way), with which the read gathers a pass a millisecond.
#[test]
fn a_tls_handshake_under_way_is_waited_on_by_its_socket() {
    let material = tls_material();
    let (listener, endpoint, _client, _at_lab) = listener_and_client(&material);
    let at = endpoint
        .strip_prefix("tls/")
        .and_then(|at| at.split('?').next())
        .expect("a tls/ endpoint");
    let silent = TcpStream::connect(at).expect("the port takes a connection");
    // The listener takes the connection off its port, and its handshake waits for the peer.
    std::thread::sleep(Duration::from_millis(200));
    let gathered = gathers_over(&listener, 500);
    drop(silent);
    assert!(
        gathered < 50,
        "{gathered} passes gathered in 500 ms with a handshake waiting for its peer"
    );
}
