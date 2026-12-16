// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions whose program threads fill each other's links keep reading them: the session's
//! lock is never held across a wait for a face's send place, so a program thread that waits for
//! a place held by a send that waits for room holds nothing the read needs, and each read goes on
//! making the room the other side's send waits for. zenoh-pico's calls let go of the session's
//! lock before they send (`vendor/zenoh-pico/src/session/interest.c` @
//! `_z_session_mutex_unlock(zn);`), so its read task never waits behind a send.
//!
//! The sessions are a listener and a client over loopback, each stepped by its read task. Each
//! one's subscriber holds its read in the callback of the first sample of the fill until the
//! test lets it go, so both links fill and both program threads that put wait for room; a second
//! program thread on each side then changes its declarations, whose writes need the places those
//! puts hold.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, open_with, Engine};
use crate::{CoopConfig, EngineHold};

/// How long a wait for an event of the read tasks may take before the test calls the run
/// stalled: a guard against a hang, and the verdict of the guard itself, as a read that waits
/// behind a send never ends its wait.
const STALL: Duration = Duration::from_secs(20);
/// The puts each side's program makes, each of [`SIZE`] bytes: far more than two loopback
/// sockets and a session's queue hold, so each link fills. A put fits one of the build's batches,
/// so no form's fragmentation decides whether it is sent.
const PUTS: usize = 16_384;
const SIZE: usize = 1024;
/// The changes of its declarations each side's second program thread makes while the links are
/// full.
const CHANGES: usize = 8;
/// How long a count of puts made stands still before the test reads its putter as waiting for
/// room: the CONTROL that the link filled, never the verdict.
const STILL: Duration = Duration::from_millis(300);
/// The first byte of a put of the fill; a probe's is 0.
const FILL: u8 = 1;

/// A blocking put that reaches the session's peers alone.
fn blocking() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block)
}

/// What holds a read in its callback until the test lets it go.
#[derive(Default)]
struct Gate {
    entered: AtomicBool,
    open: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    /// Wait in the callback until the gate opens, or [`STALL`] passes.
    fn pass(&self) {
        self.entered.store(true, Ordering::SeqCst);
        let open = self.open.lock().unwrap();
        let _open = self
            .opened
            .wait_timeout_while(open, STALL, |open| !*open)
            .unwrap();
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }
}

/// A side of the test: its session, what its subscriber heard and the gate its read is held at.
struct Side {
    engine: EngineHold<Engine>,
    probes: Arc<AtomicUsize>,
    heard: Arc<AtomicUsize>,
    gate: Arc<Gate>,
}

impl Side {
    /// `engine`, its read task started, with a subscriber of `key` whose callback counts and
    /// holds the read at the first put of the fill.
    fn new(engine: EngineHold<Engine>, key: &'static str) -> Self {
        let (probes, heard, gate): (Arc<AtomicUsize>, Arc<AtomicUsize>, Arc<Gate>) =
            (Arc::default(), Arc::default(), Arc::default());
        let (probed, into, held) = (Arc::clone(&probes), Arc::clone(&heard), Arc::clone(&gate));
        engine
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        if sample.payload.to_vec().first() != Some(&FILL) {
                            probed.fetch_add(1, Ordering::SeqCst);
                            return;
                        }
                        if into.fetch_add(1, Ordering::SeqCst) == 0 {
                            held.pass();
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        Self {
            engine,
            probes,
            heard,
            gate,
        }
    }
}

impl Drop for Side {
    fn drop(&mut self) {
        self.gate.open();
        SessionDrive::close(&*self.engine);
    }
}

/// Wait until `done`; past [`STALL`] the run stalled, and the panic says `state`.
fn until(what: &str, mut done: impl FnMut() -> bool, state: impl Fn() -> String) {
    let stalled = Instant::now() + STALL;
    while !done() {
        assert!(
            Instant::now() < stalled,
            "STALL: waiting for {what}: {}",
            state()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A config whose blocking sends wait past [`STALL`] before their expiry settles them, and whose
/// keepalives stay quiet for the run. A fill's put is a chain of the build's batches.
fn tuned(config: CoopConfig) -> CoopConfig {
    CoopConfig {
        lease_ms: 120_000,
        tx_queue: TxQueueConf {
            wait_before_close_us: 60_000_000,
            expiry_keeps_session: false,
            ..TxQueueConf::pico_of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            )
        },
        ..config
    }
}

/// Probe `from` with puts on `key` until `to`'s subscriber heard one: its declaration reached
/// `from`, so the fill's puts are sent.
fn until_known(from: &Side, to: &Side, key: &str) {
    until(
        "a probe to be heard",
        || {
            let _ = from
                .engine
                .publish_on_wire_all(key, &WireKey::literal(), &[0], &blocking());
            std::thread::sleep(Duration::from_millis(5));
            to.probes.load(Ordering::SeqCst) > 0
        },
        String::new,
    );
}

/// Two sessions whose program threads fill each other's links with blocking puts, while each
/// read is held and then let go, and whose second program threads change their declarations
/// meanwhile, read every put of the other's and make every put and change of their own: no read
/// waits behind a program's send. CONTROL: each side's puts stood still short of their count
/// while its peer's read was held. Turned red by an order of the locks that waits for a face's
/// place with the session's lock held (the change's thread holds the lock behind the put that
/// waits for room, and each read waits for that lock: both stall to the bound).
#[test]
fn two_sessions_whose_programs_fill_each_others_links_keep_reading_them() {
    let listener = open_with(tuned(CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        ..client_config()
    }));
    let endpoint = listener.listening().pop().expect("one port is bound");
    let listener = Side::new(listener, "demo/mutual/l");
    let client = Side::new(
        open_with(tuned(CoopConfig {
            endpoints: vec![endpoint],
            zid: config_zid(0xc1),
            ..client_config()
        })),
        "demo/mutual/c",
    );
    until_known(&client, &listener, "demo/mutual/l");
    until_known(&listener, &client, "demo/mutual/c");
    let sides = [(&listener, "demo/mutual/c"), (&client, "demo/mutual/l")];
    let made: [AtomicUsize; 2] = Default::default();
    let refused: [AtomicUsize; 2] = Default::default();
    let changed: [AtomicUsize; 2] = Default::default();
    let state = || {
        format!(
            "puts made {:?}, refused {:?}, heard (listener, client) ({}, {}), changes {:?}",
            made.each_ref().map(|n| n.load(Ordering::SeqCst)),
            refused.each_ref().map(|n| n.load(Ordering::SeqCst)),
            listener.heard.load(Ordering::SeqCst),
            client.heard.load(Ordering::SeqCst),
            changed.each_ref().map(|n| n.load(Ordering::SeqCst)),
        )
    };
    std::thread::scope(|scope| {
        for (n, (side, to)) in sides.into_iter().enumerate() {
            let (made, refused) = (&made[n], &refused[n]);
            scope.spawn(move || {
                let mut payload = vec![0u8; SIZE];
                payload[0] = FILL;
                for _ in 0..PUTS {
                    let sent = side.engine.publish_on_wire_all(
                        to,
                        &WireKey::literal(),
                        &payload,
                        &blocking(),
                    );
                    match sent {
                        Ok(_) => made.fetch_add(1, Ordering::SeqCst),
                        Err(_) => refused.fetch_add(1, Ordering::SeqCst),
                    };
                }
            });
        }
        until(
            "each read to be held at the fill's first put",
            || {
                listener.gate.entered.load(Ordering::SeqCst)
                    && client.gate.entered.load(Ordering::SeqCst)
            },
            state,
        );
        // Each putter waits for room once its count stands still while the other's read is held.
        let mut last = [usize::MAX; 2];
        let mut since = Instant::now();
        until(
            "CONTROL: each side's puts to stand still",
            || {
                let now = made.each_ref().map(|n| n.load(Ordering::SeqCst));
                if now != last {
                    (last, since) = (now, Instant::now());
                }
                since.elapsed() >= STILL
            },
            state,
        );
        assert!(
            last.iter().all(|&n| n < PUTS),
            "CONTROL: each side's puts filled its link short of their count: {}",
            state()
        );
        for (n, (side, _)) in sides.into_iter().enumerate() {
            let changed = &changed[n];
            scope.spawn(move || {
                for _ in 0..CHANGES {
                    let row = side
                        .engine
                        .declare_entity_on_wire(
                            "demo/mutual/change",
                            WireKey::literal(),
                            None,
                            wz_capi_port::EntityOrder::subscriber(
                                Locality::Any,
                                SubscriberSink::shared(|_: &SampleRef<'_>| ()),
                            ),
                        )
                        .expect("the session declares the subscriber");
                    side.engine.undeclare_entity(row.id);
                    changed.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
        // Room for a change's thread to reach its wait before the reads go on; not a verdict.
        std::thread::sleep(Duration::from_millis(100));
        listener.gate.open();
        client.gate.open();
        until(
            "every put and change made and every put heard",
            || {
                made.iter()
                    .chain(&refused)
                    .map(|n| n.load(Ordering::SeqCst))
                    .sum::<usize>()
                    == 2 * PUTS
                    && changed.iter().all(|n| n.load(Ordering::SeqCst) == CHANGES)
                    && listener.heard.load(Ordering::SeqCst) == PUTS
                    && client.heard.load(Ordering::SeqCst) == PUTS
            },
            state,
        );
    });
    assert!(
        refused.iter().all(|n| n.load(Ordering::SeqCst) == 0),
        "a blocking put was refused: {}",
        state()
    );
    assert!(
        !SessionDrive::is_closed(&*listener.engine) && !SessionDrive::is_closed(&*client.engine),
        "a session closed: {}",
        state()
    );
}
