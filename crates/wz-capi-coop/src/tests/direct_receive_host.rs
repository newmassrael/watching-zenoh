// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A send on one host thread beside the read of a run of declarations on another.
//!
//! Two host threads are the subject: one reads the run and the other sleeps on the session's lock,
//! and what is judged is when the first lets the second in. The simulated world is bound to the one
//! thread that made it, so a wait on that lock has no turn of its own there; the module's row in
//! `docs/deterministic-tests/system-layer.tsv` says so. The link, the peer and the clock are the
//! simulated world's, and the host's clock is read by the guard of a wait that never comes alone.
//! The tests of the same run on one thread are in `tests::direct_receive`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::WireKey;
use wz_session_core::driver_loop::RecordKind;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;

use super::direct_receive::declares_backed_up;
use super::sim::{each_seed, Sim, STAND_IN_AT};
use super::CatchAll;
use crate::{CoopConfig, EngineHold};

/// A thread that comes to wait for the session in the middle of a run of declarations is let in at
/// the end of the Declare it came beside, with the rest of the run still to read: how long its put
/// waits is no matter of how many units the link holds. Sixty-four units are backed up, and the put
/// comes beside the eighth, a put that may be dropped and one that may not. The CONTROL is that the
/// run was read whole after it. Turned red by a Declare that keeps its hold whoever waits for it (`DirectSink::end_declare`,
/// `RawMutex::is_awaited`), or a droppable put that tries the session again beside the run in place
/// of waiting for it (`Session::live_to_publish`): the put then takes the session after the last
/// unit.
#[test]
fn a_put_beside_a_run_of_declarations_waits_for_no_more_than_one() {
    const UNITS: u32 = 64;
    const BESIDE: usize = 8;
    let puts = [CongestionControl::Drop, CongestionControl::Block];
    each_seed(|seed| {
        for congestion in puts {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::Held);
            let engine = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        zid: super::config_zid(0xd2),
                        ..config
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            sim.rest(&engine);
            let declared =
                || engine.takes.record_hands[RecordKind::Declare as usize].load(Ordering::SeqCst);
            let before = declared();
            declares_backed_up(&sim, &router, 1, UNITS);

            let (go, told) = std::sync::mpsc::channel::<()>();
            // The Declares whose end the read reached, each counted with the session held, and how
            // many there were as the next hold after the eighth's was made.
            let ended = Arc::new(AtomicUsize::new(0));
            let let_in: Arc<Mutex<Option<(std::thread::ThreadId, usize)>>> = Arc::default();
            let session = EngineHold::downgrade(&engine);
            *engine.takes.at_declares_end.lock().unwrap() = Some(Box::new({
                let (ended, let_in) = (ended.clone(), let_in.clone());
                move || {
                    if ended.fetch_add(1, Ordering::SeqCst) + 1 != BESIDE {
                        return;
                    }
                    let engine = session.upgrade().expect("the session stands");
                    *engine.takes.at_next_hold.lock().unwrap() = Some(Box::new({
                        let (ended, let_in) = (ended.clone(), let_in.clone());
                        move || {
                            let by = std::thread::current().id();
                            *let_in.lock().unwrap() = Some((by, ended.load(Ordering::SeqCst)));
                        }
                    }));
                    let _ = go.send(());
                    let until = Instant::now() + Duration::from_secs(10);
                    while !engine.lock_is_awaited() && Instant::now() < until {
                        std::thread::yield_now();
                    }
                }
            }));
            let putting: &super::sim::IpEngine = &engine;
            let by = std::thread::scope(|scope| {
                let put = scope.spawn(move || {
                    // Bounded, so a run that never reaches the eighth unit fails the test.
                    told.recv_timeout(Duration::from_secs(10))
                        .expect("the run reached its eighth unit");
                    let opts = PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(congestion);
                    putting
                        .publish_on_wire_all("demo/put", &WireKey::literal(), b"v", &opts)
                        .expect("the put is accepted");
                });
                let by = put.thread().id();
                sim.reads_until(&engine, "CONTROL: every declaration", || {
                    declared() - before == UNITS as usize
                });
                put.join().expect("the put returned");
                by
            });
            *engine.takes.at_declares_end.lock().unwrap() = None;
            assert_eq!(
                *let_in.lock().unwrap(),
                Some((by, BESIDE)),
                "who took the session next, and after how many of the run's units"
            );
            assert_eq!(
                ended.load(Ordering::SeqCst),
                UNITS as usize,
                "CONTROL: each unit of the run ended a Declare of a take"
            );
            sim.rest(&engine);
            assert_eq!(
                router.seen(|s| s
                    .samples
                    .iter()
                    .filter(|(key, _)| key == "demo/put")
                    .count()),
                1,
                "the router was sent the {congestion:?} put"
            );
        }
    });
}
