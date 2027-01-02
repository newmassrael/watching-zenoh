// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which faces a read of a listener takes where its reads lead and follow each other
//! (`Session::leaves_to_follower`), the program's reads with no read task beside them. What two
//! clients put lies unread in the listener's links before the first read, so the pass that finds it
//! owes both faces a turn whichever read leads it: one read alone takes both, and of two reads,
//! whose orders the model checker makes, each takes one where the other waits.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::ConcurrentReads;
use wz_session_core::sink::SampleRef;

use super::listen::{arrived, put};
use super::sim::{
    each_seed, host, world_listener_under, HandedSession, IpEngine, Sim, SESSION_HOST,
};
use super::{client_config, config_zid};
use crate::{CoopConfig, EngineHold};

const KEY: &str = "demo/reads/x";

/// The bound of the listener's waits: what a read with nothing to take waits for.
const WAIT_MS: u32 = 10;

/// A lease no wait of these tests comes near, so nothing but a put ends a wait of a read.
const LEASE_MS: u64 = 600_000;

/// A listener under the `concurrent-reads` policy with no read task, its subscriber on [`KEY`]
/// running `call`, and the two clients it holds a face of, at rest.
fn listener_of_two(
    sim: &Sim,
    call: impl Fn() + Send + Sync + 'static,
) -> (EngineHold<IpEngine>, [HandedSession; 2]) {
    let (listener, endpoint) = world_listener_under(
        sim,
        SESSION_HOST,
        |config| {
            config.max_faces = 2;
            config.idle_wait_ms = WAIT_MS;
            config.lease_ms = LEASE_MS;
        },
        |config| {
            let mut policy = crate::engine::resolve_policy(config);
            policy
                .select_concurrent_reads(ConcurrentReads::On)
                .expect("a build carrying concurrent-reads admits it on");
            policy
        },
    );
    listener
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| call()),
            ),
        )
        .expect("the listener declares the subscriber");
    let clients = arrived(sim, &listener, 2, || {
        [(3, 0xc1), (4, 0xc2)].map(|(last, id)| {
            sim.open_handed(
                host(last),
                client_config()
                    .with(|config| CoopConfig {
                        lease_ms: LEASE_MS,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(id),
                        ..asks
                    })
                    .dial(vec![endpoint.clone()]),
            )
        })
    });
    (listener, clients)
}

/// How many faces a pass of `listener` owed a turn and left to the read that leads next.
fn left_to_followers(listener: &IpEngine) -> usize {
    listener
        .takes
        .faces_left_to_followers
        .load(Ordering::SeqCst)
}

/// A read with none waiting for the reader's seat claims every face its pass owes a turn
/// (`Session::follows`): the read that hears one of the two puts hears both. Turned red by a pass
/// that leaves a face to a read when none waits for the seat.
#[test]
fn a_read_with_none_waiting_for_the_seat_claims_every_face_owed() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let heard = Arc::new(AtomicUsize::new(0));
        let count = heard.clone();
        let (listener, clients) = listener_of_two(&sim, move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        for client in &clients {
            put(client, KEY, b"v");
        }
        assert_eq!(
            heard.load(Ordering::SeqCst),
            0,
            "CONTROL: seed {seed:#x}: both puts lie unread"
        );
        sim.reads_until(&listener, "a put heard", || {
            heard.load(Ordering::SeqCst) > 0
        });
        assert_eq!(
            heard.load(Ordering::SeqCst),
            2,
            "seed {seed:#x}: one read heard both puts"
        );
        assert_eq!(left_to_followers(&listener), 0, "seed {seed:#x}");
    });
}

/// What the checker searches of two reads made at once (`wz_host_sync::model`): every order of one
/// preemption, and a sample of the others.
#[cfg(all(
    feature = "lease-beside-read",
    feature = "model",
    feature = "read-team"
))]
mod searches {
    use super::super::sim::{every_schedule, WorldOnThread};
    use super::*;
    use wz_capi_port::{SessionDrive, StepRefused};
    use wz_host_sync::model::scope;
    use wz_host_sync::Parker;

    /// How long a callback of these tests sleeps on the search's clock, which moves only once every
    /// other thread sleeps: past a wait of a read, so a read nothing keeps from a link takes what lies
    /// there within it, and one that waits for the callback does not.
    const CALL_MS: u64 = 3 * WAIT_MS as u64;

    /// The callbacks of the listener's subscriber.
    #[derive(Default)]
    struct Calls {
        inside: AtomicUsize,
        /// The callbacks entered while another ran.
        beside: AtomicUsize,
        heard: AtomicUsize,
        /// Unparked as each callback is entered.
        entered: Parker,
    }

    impl Calls {
        fn run(&self) {
            if self.inside.fetch_add(1, Ordering::SeqCst) > 0 {
                self.beside.fetch_add(1, Ordering::SeqCst);
            }
            self.entered.unpark();
            wz_host_sync::sleep_ms(CALL_MS);
            self.inside.fetch_sub(1, Ordering::SeqCst);
            self.heard.fetch_add(1, Ordering::SeqCst);
        }

        fn heard(&self) -> usize {
            self.heard.load(Ordering::SeqCst)
        }

        /// Whether a callback was entered while another ran.
        fn met(&self) -> bool {
            self.beside.load(Ordering::SeqCst) > 0
        }

        /// Read `listener` until both puts were heard, as a program's thread reads in a loop.
        fn read_until_both(&self, listener: &IpEngine) {
            while self.heard() < 2 {
                SessionDrive::read(listener, false).expect("the session stays open");
            }
        }
    }

    /// [`listener_of_two`], its subscriber's callbacks [`Calls`].
    fn called(sim: &Sim) -> (EngineHold<IpEngine>, [HandedSession; 2], Arc<Calls>) {
        let calls = Arc::new(Calls::default());
        let runs = calls.clone();
        let (listener, clients) = listener_of_two(sim, move || runs.run());
        (listener, clients, calls)
    }

    /// What holds in every order of two reads: each put heard once, and no face stepped by both.
    fn whole(listener: &IpEngine, calls: &Calls) {
        assert_eq!(calls.heard(), 2, "each put heard once");
        assert_eq!(
            listener.takes.rows_stepped_twice.load(Ordering::SeqCst),
            0,
            "no face stepped by two reads at once"
        );
    }

    /// Two faces are processed in parallel by two reads, as upstream's receive tasks of two links
    /// run apart: a read that leads a pass owing two faces a turn while another read waits for the
    /// seat claims one and leaves the other to that read, which leads the next pass as the first
    /// stands up and steps the second face while the first face's callback runs. In each order in
    /// which a pass left a face the two callbacks ran at once. CONTROL: the search met orders in
    /// which a pass left one, and orders in which one read took both and called in turn. Turned red
    /// by a pass that claims every face it owes while a read waits for the seat
    /// (`Session::follows`), which leaves none in any order, by a read that steps the faces it
    /// claimed while it sits in the seat (`Session::lead`), whose callback ends before the other
    /// read begins, or by a row lent to one read and not kept from the next (`LentSet`).
    #[test]
    fn a_face_left_to_the_read_that_waits_is_stepped_beside_the_first() {
        let (left, kept) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (seen_left, seen_kept) = (left.clone(), kept.clone());
        every_schedule(move |sim| {
            let (listener, clients, made) = called(sim);
            for client in &clients {
                put(client, KEY, b"v");
            }
            // Asleep on the search's clock: a read with nothing to take lets the other go on.
            sim.waits_sleep();
            let (session, calls, net): (&IpEngine, &Calls, _) = (&listener, &made, sim.world_net());
            scope(|threads| {
                let beside = threads.spawn(|| {
                    let _world = WorldOnThread::reading(net);
                    calls.read_until_both(session);
                });
                calls.read_until_both(session);
                beside.join();
            });
            whole(session, calls);
            let left_one = left_to_followers(&listener) > 0;
            assert_eq!(
                calls.met(),
                left_one,
                "the two callbacks ran at once, a face left to the other read {left_one}"
            );
            let seen = if left_one { &seen_left } else { &seen_kept };
            seen.fetch_add(1, Ordering::SeqCst);
            SessionDrive::close(&*listener);
        });
        assert!(
            left.load(Ordering::SeqCst) > 0,
            "CONTROL: an order in which a pass left a face to the read that waited"
        );
        assert!(
            kept.load(Ordering::SeqCst) > 0,
            "CONTROL: an order in which one read took both faces"
        );
    }

    /// How long a step of a program's may take beside another thread's read.
    const GIVEN_MS: u32 = WAIT_MS;

    /// Run `step` beside another thread's read, which sits in the seat of `listener` from before the step
    /// until `stands_up` returns on that read's thread.
    fn beside_a_read_in_the_seat(
        listener: &IpEngine,
        stands_up: impl FnOnce() + Send,
        step: impl FnOnce(),
    ) {
        let sat = Parker::new();
        scope(|threads| {
            threads.spawn(|| {
                listener.sit_as_reader(|| {
                    sat.unpark();
                    stands_up();
                });
            });
            sat.park();
            step();
        });
    }

    /// A step that finds another thread's read in the seat reads nothing once the time it was given is
    /// over, however long that read stays: here it stands up only once the step returned. Turned red, as
    /// a deadlock, by a wait for the seat that counts no time (`Session::wait_to_sit`).
    #[test]
    fn a_step_beside_a_long_read_returns_within_what_it_was_given() {
        every_schedule(|sim| {
            let (listener, _clients) = listener_of_two(sim, || {});
            let returned = Parker::new();
            beside_a_read_in_the_seat(
                &listener,
                || returned.park(),
                || {
                    assert_eq!(
                        SessionDrive::step_once(&*listener, GIVEN_MS),
                        Err(StepRefused::ReadUnderWay)
                    );
                    returned.unpark();
                },
            );
            SessionDrive::close(&*listener);
        });
    }

    /// A step that waited for the seat reads for what is left of its time, by the session's clock: its
    /// one wait on the links is asked for that. Turned red by a pass
    /// that waits on the links for the whole of it again (`Session::lead_read`).
    #[test]
    fn a_step_that_waited_for_the_seat_reads_for_what_is_left() {
        /// What the read in the seat takes of the step's time. The search's clock moves only once every
        /// other thread sleeps, so the step waits for the seat by the time the session's moves.
        const SEATED_MS: u64 = 6;
        every_schedule(|sim| {
            let (listener, _clients) = listener_of_two(sim, || {});
            sim.turns_to_rest();
            sim.take_asked_waits();
            let clock = sim.clock();
            beside_a_read_in_the_seat(
                &listener,
                || {
                    wz_host_sync::sleep_ms(SEATED_MS);
                    clock.advance_ms(SEATED_MS);
                },
                || {
                    SessionDrive::step_once(&*listener, GIVEN_MS).expect("the seat came free");
                },
            );
            let asked: Vec<u64> = sim
                .take_asked_waits()
                .into_iter()
                .map(|wait| wait.bound_us)
                .collect();
            assert_eq!(
                asked,
                [u64::from(GIVEN_MS) * 1_000 - SEATED_MS * 1_000],
                "the step's one wait on its links"
            );
            SessionDrive::close(&*listener);
        });
    }

    /// A put that comes on one link while the callback of another runs is heard beside that
    /// callback in every order of the two reads, wherever the second read stood as it came: at the
    /// seat, in its wait, or in a pass that found nothing. Turned red by a read that keeps the seat
    /// or a face it did not step past its pass (`Session::lead_read`), or a pass that waits on the
    /// row lent to the first read (`Session::pump_wait`).
    #[test]
    fn a_put_that_comes_beside_a_callback_is_heard_beside_it() {
        every_schedule(|sim| {
            let (listener, [first, second], made) = called(sim);
            put(&first, KEY, b"v");
            let (session, calls, net): (&IpEngine, &Calls, _) = (&listener, &made, sim.world_net());
            scope(|threads| {
                let reads = [net.clone(), net].map(|net| {
                    threads.spawn(move || {
                        let _world = WorldOnThread::reading(net);
                        calls.read_until_both(session);
                    })
                });
                calls.entered.park();
                put(&second, KEY, b"v");
                for read in reads {
                    read.join();
                }
            });
            whole(session, calls);
            assert!(
                calls.met(),
                "the second put waited for the first's callback"
            );
            SessionDrive::close(&*listener);
        });
    }
}
