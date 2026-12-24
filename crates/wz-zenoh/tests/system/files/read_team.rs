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
// a session's callbacks on the threads of the receive runtime;
// upstream has no file of them, and none of them is upstream's.

//! What a session of the cooperative engine does on the threads of the process's receive runtime: the
//! callbacks of two faces run at once, each on a thread of its own, a call made inside one answers
//! there, and what the program asks beside a callback that blocks is answered beside it. The threads
//! are the host's, so the sessions run on its sockets; what a call inside a callback answers, on one
//! thread, is read in the simulated world (`coop_engine::tests::callbacks`).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};
use std::time::Duration;

use wz_host_test_support::stall::until;
use zenoh::pubsub::{Publisher, Subscriber};
use zenoh::{Session, Wait};

use super::{listening, matched, opened, peer};

/// The process's receive runtime for one test whose callbacks wait, until the guard drops. Its
/// workers turn the faces of every session of the process, so a callback of another such test that
/// waits holds one of them, as on upstream's runtime of the same two workers: these tests take the
/// runtime in turn. CONTROL: the runtime has upstream's two workers whatever the host's CPUs, so two
/// callbacks run at once on a host of one CPU too. Turned red by a `ZENOH_RUNTIME` that names the
/// receive runtime otherwise, which these tests do not read.
fn the_receive_runtime_alone() -> MutexGuard<'static, ()> {
    static RUNTIME: Mutex<()> = Mutex::new(());
    // A test that failed holding it leaves nothing the next must not read.
    let alone = RUNTIME.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(
        zenoh_runtime::ZRuntime::RX.metrics().num_workers(),
        2,
        "CONTROL: the receive runtime's workers, upstream's default"
    );
    alone
}

/// A peer that dials `at`, read by a driver on a thread of its own and not by the receive runtime, as a
/// peer in another process is: it hears a close made inside the callbacks that hold every worker of that
/// runtime, and ends its links, which the close waits for.
#[cfg(all(feature = "program-driver", unix))]
fn peer_of_its_own(at: &str) -> Session {
    let (session, driver) = zenoh::open(peer(&[], &[at]))
        .for_driver()
        .wait()
        .expect("the session opens for a driver");
    thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(driver.drive());
    });
    session
}

/// A peer that dials `at`, in a build with no driver of the program's.
#[cfg(not(all(feature = "program-driver", unix)))]
fn peer_of_its_own(at: &str) -> Session {
    opened(peer(&[], &[at]))
}

/// The subscriber whose callbacks run, which one of them may take.
type Held = Mutex<Option<Subscriber<()>>>;

/// Run `act` inside the callbacks of two peers' puts that a listener reads, each callback going on
/// only once both are inside, so the two calls are made beside each other. Answers the listener and
/// what each call answered. Never answers where the two callbacks run in turn (a session read by one
/// thread, `engine-coop` without `wz-capi-coop/read-team`), or where a call waits for the thread it is
/// made on.
fn called_in_two_callbacks_at_once<A: Send + 'static>(
    act: impl Fn(&Session, &Held) -> A + Send + Sync + 'static,
) -> (Session, [A; 2]) {
    let _alone = the_receive_runtime_alone();
    let (listener, at) = listening();
    let peers = [(); 2].map(|()| peer_of_its_own(&at));
    let held: Arc<Held> = Arc::default();
    let (told, answered) = mpsc::channel::<(A, ThreadId)>();
    let told = Mutex::new(told);
    let inside = AtomicUsize::new(0);
    let subscriber = listener
        .declare_subscriber("lab/team/call")
        .callback({
            let (session, held) = (listener.clone(), Arc::clone(&held));
            move |_| {
                inside.fetch_add(1, Ordering::SeqCst);
                until("the callbacks of both peers' puts inside at once", || {
                    inside.load(Ordering::SeqCst) == 2
                });
                let answer = act(&session, &held);
                let told = told.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = told.send((answer, thread::current().id()));
            }
        })
        .wait()
        .expect("declares");
    *held.lock().expect("no callback holds it") = Some(subscriber);
    let publishers = peers
        .each_ref()
        .map(|peer| peer.declare_publisher("lab/team/call").wait());
    let publishers = publishers.map(|publisher| publisher.expect("declares"));
    publishers.iter().for_each(matched);
    for publisher in &publishers {
        publisher.put("go").wait().expect("puts");
    }
    let [one, other] = [(); 2].map(|()| {
        until("a call inside a callback answering", || {
            answered.try_recv().ok()
        })
    });
    assert_ne!(one.1, other.1, "each callback is on a thread of its own");
    (listener, [one.0, other.0])
}

/// The callbacks of two peers' puts run at once, each on a worker of the receive runtime, as
/// upstream runs each link's receive task there (`commons/zenoh-runtime/src/lib.rs` @
/// `#[param(worker_threads = 2)]`, the task spawned at
/// `io/zenoh-transport/src/unicast/universal/link.rs` @
/// `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`), and a close returns once the tasks have ended
/// the read. Turned red by an open that starts the engine's read task (`start_turns`), whose thread is
/// not the runtime's.
#[cfg(unix)]
#[test]
fn two_peers_callbacks_run_at_once_on_the_receive_runtime() {
    let (listener, threads) =
        called_in_two_callbacks_at_once(|_, _| thread::current().name().map(str::to_owned));
    for name in threads {
        let name = name.expect("the receive runtime names its threads");
        assert!(name.starts_with("rx-"), "a callback ran on {name}");
    }
    listener.close().wait().expect("closes");
    assert!(listener.is_closed());
}

/// A blocking receive of a get's replies inside a callback of the read team is refused by name, as it
/// is inside the one reader's. Turned red by a guard that the threads of the team do not take, where
/// the receive waits out the get.
#[test]
fn a_get_inside_a_read_teams_callback_is_refused_by_name() {
    let (_listener, answers) = called_in_two_callbacks_at_once(|session, _| {
        let replies = session
            .get("lab/team/nobody")
            .timeout(Duration::from_millis(300))
            .wait()
            .expect("asks");
        replies.recv().map(drop).map_err(|error| error.to_string())
    });
    for answer in answers {
        let refused = answer.expect_err("a blocking receive inside a callback is refused");
        assert!(
            refused.contains("inside a callback of the cooperative engine"),
            "{refused}"
        );
    }
}

/// The undeclaration of the subscriber whose callback runs, which one of the two callbacks makes,
/// returns. Never answers where it waits for the callback it is made in.
#[test]
fn an_undeclaration_inside_a_read_teams_callback_returns() {
    let (_listener, mut answers) = called_in_two_callbacks_at_once(|_, held| {
        let taken = held.lock().unwrap_or_else(PoisonError::into_inner).take();
        taken.map(|subscriber| subscriber.undeclare().wait().is_ok())
    });
    answers.sort();
    assert_eq!(answers, [None, Some(true)], "one callback undeclared");
}

/// The close of the session, which both callbacks make, returns, and the session is closed. Never
/// answers where a close from inside a callback is moved to another thread as any other close is: that
/// thread joins the one the callback waits on.
#[test]
fn a_close_inside_a_read_teams_callback_returns_and_closes_the_session() {
    let (listener, answers) =
        called_in_two_callbacks_at_once(|session, _| session.close().wait().is_ok());
    assert_eq!(answers, [true, true]);
    assert!(listener.is_closed(), "the session is closed");
}

/// A subscriber of `of` whose callback blocks, entered by a put of `by`.
struct Blocked {
    subscriber: Subscriber<()>,
    /// The other session's, whose put the callback was called with.
    publisher: Publisher<'static>,
    /// Lets the callback go on.
    release: Arc<AtomicBool>,
    /// Set as the callback returns.
    left: Arc<AtomicBool>,
}

impl Blocked {
    fn in_a_callback(of: &Session, by: &Session, key: &'static str) -> Self {
        let [entered, release, left] = [(); 3].map(|()| Arc::new(AtomicBool::new(false)));
        let subscriber = of
            .declare_subscriber(key)
            .callback({
                let (entered, release) = (Arc::clone(&entered), Arc::clone(&release));
                let left = Arc::clone(&left);
                move |_| {
                    entered.store(true, Ordering::SeqCst);
                    until("the test letting its callback go on", || {
                        release.load(Ordering::SeqCst)
                    });
                    left.store(true, Ordering::SeqCst);
                }
            })
            .wait()
            .expect("declares");
        let publisher = by.declare_publisher(key).wait().expect("declares");
        matched(&publisher);
        publisher.put("go").wait().expect("puts");
        until("the read entering the callback", || {
            entered.load(Ordering::SeqCst)
        });
        Self {
            subscriber,
            publisher,
            release,
            left,
        }
    }
}

/// A get asked while the session's one read is inside a callback that waits ends at its deadline with
/// zenoh's timeout reply, as upstream times a query out apart from its receive
/// (`zenoh/src/api/session.rs` @ `.spawn_with_rt(zenoh_runtime::ZRuntime::Net, {`): the turns of the
/// keep-alives beside the read end it. The peer holds every query it is asked, so only the deadline
/// ends a get. CONTROL: the same get with the read free, which ends the same way. Never answers under a
/// deadline only the read sweeps: the callback is let go once the get ended.
#[test]
fn a_get_ends_at_its_deadline_while_the_read_waits_in_a_callback() {
    let _alone = the_receive_runtime_alone();
    let (asker, at) = listening();
    let holder = opened(peer(&[], &[&at]));
    let held = Arc::new(Mutex::new(Vec::new()));
    let _queryable = holder
        .declare_queryable("lab/held/a")
        .callback({
            let held = Arc::clone(&held);
            move |query| held.lock().expect("no test holds it").push(query)
        })
        .wait()
        .expect("declares");
    let querier = asker
        .declare_querier("lab/held/a")
        .timeout(Duration::from_millis(300))
        .wait()
        .expect("declares");
    until("the queryable reaching the asker", || {
        let status = querier.matching_status().wait();
        status.expect("a matching status").matching()
    });
    let ends_timed_out = |what: &str| {
        let replies = querier.get().wait().expect("asks");
        let Ok(reply) = replies.recv() else {
            panic!("{what}: the get ended with no reply");
        };
        match reply.result() {
            Ok(_) => panic!("{what}: a sample, where the peer answers nothing"),
            Err(error) => assert_eq!(
                error.payload().try_to_string().ok().as_deref(),
                Some("Timeout"),
                "{what}"
            ),
        }
    };
    ends_timed_out("CONTROL, the read free");
    let blocked = Blocked::in_a_callback(&asker, &holder, "lab/wait");
    ends_timed_out("the read waiting in a callback");
    assert!(
        !blocked.left.load(Ordering::SeqCst),
        "the callback waits still"
    );
    blocked.release.store(true, Ordering::SeqCst);
    held.lock().expect("no callback holds it").clear();
}

/// An undeclaration from another thread returns while its subscriber's callback is blocked on the
/// read, and waits for that callback only where it is asked to, as upstream's does
/// (`zenoh/src/api/subscriber.rs` @ `if self.wait_callbacks {`, which is `false` unless
/// `wait_callbacks` is called). Never answers with an undeclaration that joins the row's call
/// (`SessionApi::undeclare_entity` in place of `undeclare_entity_detached`), since the callback is let
/// go once it returned; turned red by one that is asked to wait and returns before the callback did, which
/// has had the time a retraction takes to reach the other session.
#[test]
fn an_undeclaration_returns_beside_its_blocked_callback_unless_it_waits_for_callbacks() {
    let _alone = the_receive_runtime_alone();
    let (listener, at) = listening();
    let putter = opened(peer(&[], &[&at]));

    let blocked = Blocked::in_a_callback(&listener, &putter, "lab/undeclare/returns");
    blocked.subscriber.undeclare().wait().expect("undeclares");
    assert!(
        !blocked.left.load(Ordering::SeqCst),
        "the callback waits still"
    );
    blocked.release.store(true, Ordering::SeqCst);

    let blocked = Blocked::in_a_callback(&listener, &putter, "lab/undeclare/waits");
    let undeclaring = thread::spawn({
        let left = Arc::clone(&blocked.left);
        let undeclaration = blocked.subscriber.undeclare().wait_callbacks();
        move || {
            undeclaration.wait().expect("undeclares");
            left.load(Ordering::SeqCst)
        }
    });
    until("the undeclaration reaching the other session", || {
        let status = blocked.publisher.matching_status().wait();
        !status.expect("a matching status").matching()
    });
    blocked.release.store(true, Ordering::SeqCst);
    assert!(
        undeclaring.join().expect("the undeclaring thread ends"),
        "an undeclaration that waits for callbacks returned beside a blocked one"
    );
}
