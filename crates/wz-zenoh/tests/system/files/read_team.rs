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

use super::{listening, matched, opened, peer, reached_at};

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

/// What each of `asking` callbacks of a listener's got, each inside a put of a peer of its own: the
/// reply to a get of a queryable of one more peer, waited for in the callback, or the refusal of the
/// wait. The replies are sent once every get reached that peer and `refused` callbacks were refused,
/// so the others wait at once until then. Never answers where the waits leave no thread, or no
/// receive buffer, to read the link the replies come by.
/// `buffers` is how many receive buffers the listener's links share.
fn replies_waited_for_in_callbacks(
    asking: usize,
    refused: usize,
    buffers: usize,
) -> Vec<Result<String, String>> {
    const ASKED: &str = "lab/team/asked";
    const PUT: &str = "lab/team/asking";
    let _alone = the_receive_runtime_alone();
    let mut config = peer(&["tcp/127.0.0.1:0"], &[]);
    config
        .insert_json5(
            "zext/limits",
            &format!(r#"{{ "RX_POOL_BUFFERS": {buffers} }}"#),
        )
        .expect("a limit a session may lower");
    let listener = opened(config);
    let at = reached_at(&listener);
    let answerer = peer_of_its_own(&at);
    let queries = Arc::new(Mutex::new(Vec::new()));
    let _queryable = answerer
        .declare_queryable(ASKED)
        .callback({
            let queries = Arc::clone(&queries);
            move |query| queries.lock().expect("no test holds it").push(query)
        })
        .wait()
        .expect("declares");
    let querier = listener.declare_querier(ASKED).wait().expect("declares");
    until("the queryable reaching the listener", || {
        let status = querier.matching_status().wait();
        status.expect("a matching status").matching()
    });
    let (told, answered) = mpsc::channel();
    let _subscriber = listener
        .declare_subscriber(PUT)
        .callback({
            let (session, told) = (listener.clone(), Mutex::new(told));
            move |_| {
                // A bound no run comes to: the get ends answered, or the test does not.
                let get = session.get(ASKED).timeout(Duration::from_secs(3_600));
                let replies = get.wait().expect("asks");
                let got = replies.recv().map(|reply| {
                    let sample = reply.into_result().expect("a sample");
                    let text = sample.payload().try_to_string().expect("a text");
                    text.into_owned()
                });
                let told = told.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = told.send(got.map_err(|refused| refused.to_string()));
            }
        })
        .wait()
        .expect("declares");
    let peers: Vec<_> = (0..asking).map(|_| peer_of_its_own(&at)).collect();
    let publishers: Vec<_> = peers
        .iter()
        .map(|peer| peer.declare_publisher(PUT).wait().expect("declares"))
        .collect();
    publishers.iter().for_each(matched);
    for publisher in &publishers {
        publisher.put("go").wait().expect("puts");
    }
    let next = || until("a callback's get answering", || answered.try_recv().ok());
    let mut got: Vec<_> = (0..refused).map(|_| next()).collect();
    until("every callback's get reaching the queryable", || {
        queries.lock().expect("no callback holds it").len() == asking
    });
    for query in queries.lock().expect("no callback holds it").drain(..) {
        query.reply(ASKED, "answer").wait().expect("replies");
    }
    got.extend((refused..asking).map(|_| next()));
    got
}

/// Callbacks that wait for replies another link brings get them, as many at once as the receive
/// runtime has workers, and one more: as a callback of upstream's waits on the worker it runs on
/// (`zenoh/src/api/handlers/fifo.rs` @ `self.0.recv().map_err(Into::into)`), and further than
/// upstream's two workers go, whose third face nobody reads while two callbacks wait. Never answers
/// with a wait that keeps its worker's place in the runtime (`tokio::task::block_in_place` left out of
/// `wait_for`), or whose owner is not marked in a pool of fewer owners than faces.
#[test]
fn replies_waited_for_in_as_many_callbacks_as_there_are_workers_and_one_more_arrive() {
    for asking in 1..=3 {
        let got = replies_waited_for_in_callbacks(asking, 0, 4);
        assert_eq!(got, vec![Ok("answer".to_owned()); asking]);
    }
}

/// The callback whose wait would hold the last receive buffer the session's links share is refused,
/// told so and how many may wait, and the others get their replies: upstream's callbacks, past its two
/// workers, would all wait until their gets' timeouts. The number is the limit's the session states
/// (`RX_POOL_BUFFERS`). Never answers with a wait that is not refused, which leaves no buffer for the
/// replies' link.
#[cfg(unix)]
#[test]
fn the_callback_that_would_hold_the_last_receive_buffer_is_refused_its_wait() {
    let buffers = 4;
    let got = replies_waited_for_in_callbacks(buffers, 1, buffers);
    let (refused, answered) = got.split_first().expect("a callback a buffer");
    let refused = refused
        .as_ref()
        .expect_err("the first told is the refused one");
    assert!(
        refused.contains("the last receive buffer the session's links share")
            && refused.contains(&format!("{} of the session's callbacks", buffers - 1)),
        "{refused}"
    );
    assert_eq!(answered, vec![Ok("answer".to_owned()); buffers - 1]);
}

/// A reply waited for in the callback of the very link that would bring it never comes, and the get
/// ends at its timeout with zenoh's timeout reply, as upstream's, whose timeout runs on another runtime
/// than its receive (`zenoh/src/api/session.rs` @
/// `tracing::debug!("Timeout on query {}! Send error and close.", qid);`). CONTROL: the same get, asked
/// outside a callback, is answered. Never answers where the turns that end the gets wait for the
/// callback.
#[test]
fn a_reply_waited_for_in_its_own_links_callback_ends_at_the_gets_timeout() {
    let _alone = the_receive_runtime_alone();
    let (listener, at) = listening();
    let other = peer_of_its_own(&at);
    let _queryable = other
        .declare_queryable("lab/team/own")
        .callback(|query| {
            let _ = query.reply("lab/team/own", "answer").wait();
        })
        .wait()
        .expect("declares");
    let reply_of = |session: &Session, timeout: Duration| {
        let get = session.get("lab/team/own").timeout(timeout).wait();
        let replies = get.expect("asks");
        let reply = replies.recv().map_err(|error| error.to_string())?;
        let payload = match reply.result() {
            Ok(sample) => sample.payload(),
            Err(error) => error.payload(),
        };
        Ok::<_, String>(payload.try_to_string().expect("a text").into_owned())
    };
    let querier = listener.declare_querier("lab/team/own").wait();
    let querier = querier.expect("declares");
    until("the queryable reaching the listener", || {
        let status = querier.matching_status().wait();
        status.expect("a matching status").matching()
    });
    // A bound no run comes to: the answer ends it.
    let answered = reply_of(&listener, Duration::from_secs(3_600));
    assert_eq!(answered, Ok("answer".to_owned()), "CONTROL");
    let (told, answered) = mpsc::channel();
    let _subscriber = listener
        .declare_subscriber("lab/team/put")
        .callback({
            let (session, told) = (listener.clone(), Mutex::new(told));
            move |_| {
                let got = reply_of(&session, Duration::from_millis(300));
                let told = told.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = told.send(got);
            }
        })
        .wait()
        .expect("declares");
    let publisher = other.declare_publisher("lab/team/put").wait();
    let publisher = publisher.expect("declares");
    matched(&publisher);
    publisher.put("go").wait().expect("puts");
    let got = until("the get in the callback ending", || {
        answered.try_recv().ok()
    });
    assert_eq!(got, Ok("Timeout".to_owned()));
}

/// A reply longer than its link's socket holds, made in its query's callback, waits there for the
/// room its asker makes and reaches the get whole, as upstream's waits for a batch of its link's
/// queue. The socket holds less than one batch of the reply, so the link is out of room within it
/// however fast the asker reads. Turned red by such a reply refused for want of room
/// (`Session::reply_lacks_room`), of which the get hears an error alone.
#[test]
fn a_reply_longer_than_its_links_socket_made_in_a_callback_arrives_whole() {
    /// Several batches, each of which the socket holds a part of.
    const LONG: usize = 1_000_000;
    let key = "lab/team/long";
    let _alone = the_receive_runtime_alone();
    let mut config = peer(&["tcp/127.0.0.1:0"], &[]);
    config
        .insert_json5("transport/link/tcp/so_sndbuf", "16384")
        .expect("a key zenoh reads");
    let answers = opened(config);
    let asks = peer_of_its_own(&reached_at(&answers));
    let (told, answered) = mpsc::channel();
    let told = Mutex::new(told);
    let _queryable = answers
        .declare_queryable(key)
        .callback(move |query| {
            let reply = query.reply(key, vec![0x5A_u8; LONG]).wait();
            let told = told.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = told.send(reply.map_err(|refused| refused.to_string()));
        })
        .wait()
        .expect("declares");
    let querier = asks
        .declare_querier(key)
        // A bound no run comes to: the answer ends the get.
        .timeout(Duration::from_secs(3_600))
        .wait()
        .expect("declares");
    until("the queryable reaching the asker", || {
        let status = querier.matching_status().wait();
        status.expect("a matching status").matching()
    });
    let replies = querier.get().wait().expect("asks");
    let heard: Vec<_> = replies
        .iter()
        .map(|reply| match reply.into_result() {
            Ok(sample) => Ok(sample.payload().to_bytes() == vec![0x5A_u8; LONG]),
            Err(error) => Err(String::from_utf8_lossy(&error.payload().to_bytes()).into_owned()),
        })
        .collect();
    assert_eq!(answered.recv(), Ok(Ok(())), "what the callback was told");
    assert_eq!(heard, [Ok(true)], "the reply alone, whole");
}

/// A receive the program makes on a runtime of its own is made on its thread as it is, though that
/// thread may not leave its runtime's worker place (`tokio::task::block_in_place` panics on it): in a
/// runtime of one thread, and in the callback of a session's own put made inside a `LocalSet`, which
/// runs on the thread that puts. What each waits for is put by another thread once it is about to
/// wait. Turned red by a wait that leaves the worker's place on any thread but an owner's
/// (`wait_for`).
#[test]
fn a_receive_on_a_runtime_of_the_programs_waits_on_its_thread() {
    let session = opened(peer(&[], &[]));
    let waited = session
        .declare_subscriber("lab/program/waited")
        .wait()
        .expect("declares");
    let one = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    session
        .put("lab/program/waited", "one")
        .wait()
        .expect("puts");
    let heard = one.block_on(async { waited.recv().map(drop) });
    assert!(heard.is_ok(), "a runtime of one thread: {heard:?}");

    let (about, begun) = mpsc::channel::<()>();
    let (told, answered) = mpsc::channel();
    let _putting = session
        .declare_subscriber("lab/program/putting")
        .callback({
            let ends = Mutex::new((about, told));
            move |_| {
                let ends = ends.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = ends.0.send(());
                let got = waited.recv().map(drop).map_err(|error| error.to_string());
                let _ = ends.1.send((got, thread::current().id()));
            }
        })
        .wait()
        .expect("declares");
    let beside = thread::spawn({
        let session = session.clone();
        move || {
            begun.recv().expect("the callback is about to wait");
            session
                .put("lab/program/waited", "two")
                .wait()
                .expect("puts");
        }
    });
    let several = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .expect("a runtime");
    tokio::task::LocalSet::new().block_on(&several, async {
        session
            .put("lab/program/putting", "go")
            .wait()
            .expect("puts");
    });
    let (got, on) = answered.recv().expect("the callback ended with the put");
    assert_eq!(got, Ok(()));
    assert_eq!(on, thread::current().id(), "the thread that put");
    beside.join().expect("the other thread puts");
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

/// The workers of the receive runtime all asleep, so that the next input wakes one of them and the
/// others wait on nothing the host tells: counted asleep, which a worker is a moment before it
/// sleeps, and their threads asleep in the kernel's eyes.
#[cfg(target_os = "linux")]
fn the_receive_workers_asleep() {
    let workers = zenoh_runtime::ZRuntime::RX.metrics();
    let thread_asleep = |task: std::io::Result<std::fs::DirEntry>| {
        let read = |of: &str| std::fs::read_to_string(task.as_ref().ok()?.path().join(of)).ok();
        // A thread that ended meanwhile is none of the workers'.
        let (Some(name), Some(stat)) = (read("comm"), read("stat")) else {
            return true;
        };
        !name.starts_with("rx-")
            || stat
                .rsplit(") ")
                .next()
                .is_some_and(|of| of.starts_with('S'))
    };
    until("the workers of the receive runtime asleep", || {
        let counted = (0..workers.num_workers())
            .all(|worker| workers.worker_park_unpark_count(worker) % 2 == 1);
        counted
            && std::fs::read_dir("/proc/self/task")
                .expect("the process's threads")
                .all(thread_asleep)
    });
}

/// A subscriber of `of` that says each put of `by` on `key` it is called with, and that publisher.
fn heard(
    of: &Session,
    by: &Session,
    key: &'static str,
) -> (Subscriber<()>, Publisher<'static>, mpsc::Receiver<()>) {
    let (told, hears) = mpsc::channel();
    let subscriber = of
        .declare_subscriber(key)
        .callback(move |_| {
            let _ = told.send(());
        })
        .wait()
        .expect("declares");
    let publisher = by.declare_publisher(key).wait().expect("declares");
    matched(&publisher);
    (subscriber, publisher, hears)
}

/// A callback that blocks, and says nothing of it (`wait_for` is not called), keeps no other link's
/// message from its callback: the message comes while the first callback is inside, and that one is
/// let go only once the message was heard. The first is called as zenoh calls one, in a task of the
/// receive runtime woken by one input, so by the worker that waited for the runtime's input; tokio
/// wakes no other for one task, and nobody waits for the link's. Never answers with a receive
/// runtime nobody watches (`receive_watch::watch` left out of `start_turns`).
#[cfg(target_os = "linux")]
#[test]
fn a_callback_that_blocks_keeps_no_other_links_message() {
    let _alone = the_receive_runtime_alone();
    let (listener, at) = listening();
    let speaks = peer_of_its_own(&at);
    let (_subscriber, publisher, hears) = heard(&listener, &speaks, "lab/beside/heard");
    let [entered, release, left] = [(); 3].map(|()| Arc::new(AtomicBool::new(false)));
    let blocks = zenoh::handlers::Callback::from({
        let (entered, release) = (Arc::clone(&entered), Arc::clone(&release));
        let left = Arc::clone(&left);
        move |()| {
            entered.store(true, Ordering::SeqCst);
            until("the test letting its callback go on", || {
                release.load(Ordering::SeqCst)
            });
            left.store(true, Ordering::SeqCst);
        }
    });
    let (read, mut written) = std::os::unix::net::UnixStream::pair().expect("a pair");
    read.set_nonblocking(true).expect("a socket to wait on");
    drop(zenoh_runtime::ZRuntime::RX.spawn(async move {
        let read = tokio::net::UnixStream::from_std(read).expect("the runtime's reactor");
        read.readable().await.expect("input");
        blocks.call(());
    }));
    the_receive_workers_asleep();
    std::io::Write::write_all(&mut written, b"x").expect("a write on the pair");
    until("the callback that blocks", || {
        entered.load(Ordering::SeqCst)
    });
    publisher.put("go").wait().expect("puts");
    until("a link's message beside a callback that blocks", || {
        hears.try_recv().ok()
    });
    assert!(!left.load(Ordering::SeqCst), "the callback waits still");
    release.store(true, Ordering::SeqCst);
}

/// As many callbacks blocked as the receive runtime has workers, none of them saying so, leave no
/// worker to read a third session's message, and it is read once one of them returns, the other
/// blocked still. A program that waits in more callbacks than that waits by zenoh's own calls, which
/// give the worker's place to another thread
/// (`replies_waited_for_in_as_many_callbacks_as_there_are_workers_and_one_more_arrive`), or names
/// more workers (`ZENOH_RUNTIME`). Never answers with a runtime whose input is read by neither once
/// one returned.
#[test]
fn a_message_beside_as_many_blocked_callbacks_as_workers_is_heard_once_one_returns() {
    let _alone = the_receive_runtime_alone();
    let (listener, at) = listening();
    let [one, other, speaks] = [(); 3].map(|()| peer_of_its_own(&at));
    let (_subscriber, publisher, hears) = heard(&listener, &speaks, "lab/both/heard");
    let first = Blocked::in_a_callback(&listener, &one, "lab/both/one");
    let second = Blocked::in_a_callback(&listener, &other, "lab/both/other");
    let workers = zenoh_runtime::ZRuntime::RX.metrics();
    assert!(
        (0..workers.num_workers())
            .all(|worker| workers.worker_park_unpark_count(worker).is_multiple_of(2)),
        "CONTROL: each worker is awake, inside a callback that blocks"
    );
    publisher.put("go").wait().expect("puts");
    first.release.store(true, Ordering::SeqCst);
    until("the message, one callback blocked still", || {
        hears.try_recv().ok()
    });
    assert!(
        !second.left.load(Ordering::SeqCst),
        "the second callback waits still"
    );
    second.release.store(true, Ordering::SeqCst);
}
