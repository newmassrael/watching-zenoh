// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Pushes of one publisher on one link, known by their bytes and handed as a run
//! (`engine::repeats`): what is heard is what a read of each Push hands, whatever changes between
//! two of them. The changes are the ones a Push kept stands on:
//!
//! | what changes | the test |
//! |---|---|
//! | a subscriber on the key declared, or undeclared | `the_pushes_of_a_run_are_heard_as_each_read_apart` |
//! | the key the peer's id names | the same |
//! | a Push that says more than the last, or another key's between | the same |
//! | a row gone while a run is on it | `a_subscriber_undeclared_during_a_run_is_called_no_more` |
//! | the session closed | `a_session_closed_hands_no_push_of_a_run` |
//! | the link | `listen_host::a_new_links_pushes_are_read_by_its_own_declarations` |
//! | the key gate | `SessionTables::set_key_gate`'s own, which tells every reader of the rows |

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::{open, until, CatchAll, Command, Engine, Router};

/// What the subscribers of a test heard, in order: the subscriber, the key and the payload.
type Heard = Arc<Mutex<Vec<(u8, String, Vec<u8>)>>>;

/// Declare subscriber `name` on `key`, which puts what it hears in `heard`.
fn hear(engine: &Engine, heard: &Heard, name: u8, key: &str) -> wz_capi_port::EntityRow {
    let into = heard.clone();
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push((
                        name,
                        sample.keyexpr.to_owned(),
                        sample.payload.to_vec(),
                    ));
                }),
            ),
        )
        .expect("the session declares the subscriber")
        .id
}

/// The Pushes handed as repeats.
fn repeats(engine: &Engine) -> usize {
    engine.takes.repeats.load(Ordering::SeqCst)
}

/// Everything heard of one course of Pushes and changes between them, and how many of its Pushes
/// were handed as repeats, with a read that keeps Pushes or one that keeps none.
fn heard_of_a_course(keeps: bool) -> (Vec<(u8, String, Vec<u8>)>, usize) {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    engine.takes.repeats_off.store(!keeps, Ordering::SeqCst);
    let heard = Heard::default();
    let mut all = 0;
    let mut send = |command: Command, more: usize| {
        router.send(command);
        all += more;
        until(&engine, "the samples", || {
            heard.lock().unwrap().len() >= all
        });
        assert_eq!(heard.lock().unwrap().len(), all, "each heard once");
    };
    let first = hear(&engine, &heard, b'a', "demo/**");
    // Payloads of every length on one key, one a frame and many in one.
    send(Command::Push("demo/x", b"one"), 1);
    send(Command::Push("demo/x", b"three"), 1);
    send(Command::Push("demo/x", &[9; 300]), 1);
    send(Command::PushBatch("demo/x", 20), 20);
    // Another subscriber on the key comes and goes.
    let second = hear(&engine, &heard, b'b', "demo/x");
    send(Command::Push("demo/x", b"two"), 2);
    send(Command::PushBatch("demo/x", 5), 10);
    let _ = engine.undeclare_entity(second);
    send(Command::Push("demo/x", b"alone"), 1);
    send(Command::PushBatch("demo/x", 5), 5);
    // Another key's Pushes between them, and a Push with a time of its own.
    for _ in 0..3 {
        send(Command::Push("demo/y", b"y"), 1);
        send(Command::Push("demo/x", b"x"), 1);
    }
    send(Command::PushStamped("demo/x", b"stamped"), 1);
    send(Command::Push("demo/x", b"plain"), 1);
    // The peer's id names one key, none, and then another.
    send(
        Command::DeclarePushKeepAlivePush(7, "demo/l", b"1", b"2"),
        2,
    );
    send(Command::PushAliasThenUndeclare(7, b"3"), 1);
    send(
        Command::DeclarePushKeepAlivePush(7, "demo/m", b"4", b"5"),
        2,
    );
    // The subscriber the Pushes reach goes, and they reach another, whose own Push tells that
    // those before it were read.
    let _ = engine.undeclare_entity(first);
    hear(&engine, &heard, b'c', "demo/end");
    send(Command::Push("demo/x", b"none"), 0);
    send(Command::PushBatch("demo/x", 3), 0);
    send(Command::Push("demo/end", b"end"), 1);
    send(Command::Push("demo/end", b"end"), 1);
    let heard = heard.lock().unwrap().clone();
    (heard, repeats(&engine))
}

/// What the subscribers hear of a course of Pushes is the same whether a link's read knows the
/// Pushes that repeat one it kept by their bytes or reads each: their keys, their payloads and
/// their order, as subscribers come and go, as the peer's id names another key, and as Pushes on
/// other keys and with times of their own come between. The CONTROL is that the read that keeps
/// Pushes handed repeats and the other none. Turned red by a Push kept past a row written or
/// withdrawn (`RowsMoved`), past a record that is no Push (`PushRepeats::forget`), or known by
/// fewer bytes than those before its payload's length.
#[test]
fn the_pushes_of_a_run_are_heard_as_each_read_apart() {
    let (each, none) = heard_of_a_course(false);
    assert_eq!(
        none, 0,
        "CONTROL: a read that keeps no Push hands no repeat"
    );
    let (runs, some) = heard_of_a_course(true);
    assert_eq!(runs, each);
    assert!(some >= 30, "CONTROL: {some} repeats of the Pushes sent");
    let ends: Vec<_> = each.iter().filter(|(name, ..)| *name == b'c').collect();
    assert_eq!(
        ends.len(),
        2,
        "CONTROL: the last subscriber hears its own two"
    );
}

/// The first Push on a key is read and kept, and each one after it, in its frame or a later one,
/// is handed as a repeat. Turned red by a Push kept only for the frame that carried it, by a read
/// that asks what it knows of a frame's first record alone, or by a read that forgets what it
/// keeps at a record of another kind it passes over.
#[test]
fn each_push_after_the_first_on_a_key_is_handed_as_a_repeat() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let heard = Heard::default();
    hear(&engine, &heard, b'a', "demo/**");
    let count = || heard.lock().unwrap().len();
    router.send(Command::Push("demo/x", b"v"));
    until(&engine, "the first", || count() == 1);
    assert_eq!(repeats(&engine), 0, "the first is read");
    router.send(Command::PushBatch("demo/x", 16));
    until(&engine, "a frame of them", || count() == 17);
    assert_eq!(repeats(&engine), 16, "each of the frame is a repeat");
    router.send(Command::Push("demo/x", b"v"));
    until(&engine, "the last", || count() == 18);
    assert_eq!(repeats(&engine), 17, "and one of a frame of its own");
}

/// A key two subscribers hear is kept for neither: each Push on it is read. Turned red by a Push
/// kept with the first of its calls.
#[test]
fn a_push_two_subscribers_hear_is_read_each_time() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let heard = Heard::default();
    hear(&engine, &heard, b'a', "demo/**");
    hear(&engine, &heard, b'b', "demo/x");
    router.send(Command::PushBatch("demo/x", 8));
    until(&engine, "the samples", || heard.lock().unwrap().len() == 16);
    assert_eq!(repeats(&engine), 0);
}

/// A subscriber undeclared by its own callback, in the middle of a frame's Pushes handed to it as
/// a run, is called no more: the Push after it finds its row gone. Turned red by a run that asks
/// the count of the rows once a frame, and by an undeclaration that waits for the run it is made
/// in.
#[test]
fn a_subscriber_undeclared_during_a_run_is_called_no_more() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let calls = Arc::new(AtomicUsize::new(0));
    let row = Arc::new(Mutex::new(None));
    let session = crate::EngineHold::downgrade(&engine);
    let (into, at) = (calls.clone(), row.clone());
    let id = engine
        .declare_entity_on_wire(
            "demo/x",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    if into.fetch_add(1, Ordering::SeqCst) + 1 == 4 {
                        let engine = session.upgrade().expect("the session is open");
                        let id = at.lock().unwrap().take().expect("the row's id");
                        let _ = engine.undeclare_entity(id);
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber")
        .id;
    *row.lock().unwrap() = Some(id);
    let heard = Heard::default();
    hear(&engine, &heard, b'e', "demo/end");
    router.send(Command::PushBatch("demo/x", 10));
    router.send(Command::Push("demo/end", b"end"));
    until(&engine, "the last Push", || {
        !heard.lock().unwrap().is_empty()
    });
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert!(repeats(&engine) >= 1, "CONTROL: a run was handed");
}

/// Subscribers declared and undeclared over and over on another thread, while a run of Pushes is
/// handed to a steady one: each Push is heard by the steady one once, in order, and no call of a
/// churned one begins after its undeclaration returned. The CONTROL is that churned ones were
/// handed samples, and that repeats were. Turned red by a call begun on a row with the count of
/// the rows not asked under the session (`Session::begin_repeat`), or by a run that calls a row
/// after the count moved.
#[test]
fn a_run_calls_no_subscriber_after_its_undeclaration_returned() {
    const BATCHES: usize = 60;
    const BATCH: u8 = 20;
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let heard = Heard::default();
    hear(&engine, &heard, b'a', "demo/a");
    let (late, calls) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (late, calls) = (Arc::new(late), Arc::new(calls));
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let engine: &Engine = &engine;
        let (stop, late, calls) = (&stop, &late, &calls);
        scope.spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let gone = Arc::new(AtomicBool::new(false));
                let (seen, calls, late) = (gone.clone(), calls.clone(), late.clone());
                let row = engine
                    .declare_entity_on_wire(
                        "demo/b",
                        WireKey::literal(),
                        None,
                        wz_capi_port::EntityOrder::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |_: &SampleRef<'_>| {
                                calls.fetch_add(1, Ordering::SeqCst);
                                if seen.load(Ordering::SeqCst) {
                                    late.fetch_add(1, Ordering::SeqCst);
                                }
                            }),
                        ),
                    )
                    .expect("the session declares a churned subscriber")
                    .id;
                std::thread::sleep(std::time::Duration::from_micros(300));
                let _ = engine.undeclare_entity(row);
                gone.store(true, Ordering::SeqCst);
            }
        });
        for batch in 1..=BATCHES {
            router.send(Command::PushBatch("demo/b", BATCH));
            router.send(Command::PushBatch("demo/a", BATCH));
            let all = batch * usize::from(BATCH);
            let began = std::time::Instant::now();
            while heard.lock().unwrap().len() < all {
                if began.elapsed() > std::time::Duration::from_secs(10) {
                    stop.store(true, Ordering::SeqCst);
                    panic!("timed out waiting for batch {batch}");
                }
                let _ = SessionDrive::read(engine, false);
            }
        }
        stop.store(true, Ordering::SeqCst);
    });
    let payloads: Vec<Vec<u8>> = heard
        .lock()
        .unwrap()
        .iter()
        .map(|(_, _, payload)| payload.clone())
        .collect();
    let sent: Vec<Vec<u8>> = (0..BATCHES)
        .flat_map(|_| (0..BATCH).map(|index| vec![index]))
        .collect();
    assert_eq!(payloads, sent, "each heard once, in order");
    assert_eq!(
        late.load(Ordering::SeqCst),
        0,
        "a call after its undeclaration"
    );
    assert!(
        calls.load(Ordering::SeqCst) > 0,
        "CONTROL: churned ones heard"
    );
    assert!(repeats(&engine) > 0, "CONTROL: runs were handed");
}

/// A session a callback closes in the middle of a frame hands none of the Pushes after it. Turned
/// red by a run that does not ask whether the session stands.
#[test]
fn a_session_closed_hands_no_push_of_a_run() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let calls = Arc::new(AtomicUsize::new(0));
    let session = crate::EngineHold::downgrade(&engine);
    let into = calls.clone();
    engine
        .declare_entity_on_wire(
            "demo/x",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    if into.fetch_add(1, Ordering::SeqCst) + 1 == 4 {
                        let engine = session.upgrade().expect("the session is open");
                        SessionDrive::close(&*engine);
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber");
    router.send(Command::PushBatch("demo/x", 10));
    until(&engine, "the Push that closes", || {
        calls.load(Ordering::SeqCst) >= 4
    });
    let _ = SessionDrive::read(&*engine, false);
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert!(repeats(&engine) >= 1, "CONTROL: a run was handed");
}
