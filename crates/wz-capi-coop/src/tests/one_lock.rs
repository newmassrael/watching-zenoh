// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one-lock form (`wz_one_lock`): a read task beside the program's calls with no face's locks
//! to hold a link's values under. The read holds the session's lock for each step of a link and
//! lets it go only while it hands a record out, so a step waits for whoever holds the session, and
//! a callback finds the session free.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SessionEngine, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::sink::SampleView;

use super::{open, until, CatchAll, Command, Engine, Router};
use crate::{EngineHandle, EngineHold};

/// Wait on the test's thread, with the read task stepping the session, until `done`, for at
/// most five seconds.
fn until_seen(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A Push the router sends while the test's thread holds the session's lock is not read: the read
/// task's step of the link waits for the session, and takes the Push once the lock is let go.
/// The CONTROL is the same Push reaching the subscriber after. Turned red by a step of the link
/// in this form that reads its input without the session's lock (`CoopEngine::walk_pump`).
#[test]
fn a_links_step_in_the_one_lock_form_waits_for_the_session() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let got = Arc::new(AtomicUsize::new(0));
    let into = got.clone();
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |_: &dyn SampleView| {
                    into.fetch_add(1, Ordering::SeqCst);
                }),
            },
        )
        .expect("the session declares the subscriber");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    SessionDrive::start_read_task(&*engine).expect("a read task");
    let reads = || engine.takes.pump_reads.load(Ordering::SeqCst);
    let before = engine.with_session_held(|| {
        let before = reads();
        router.send(Command::Push("demo/held", b"v"));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            reads(),
            before,
            "no step read the link while the session was held"
        );
        assert_eq!(got.load(Ordering::SeqCst), 0, "nothing was handed out");
        before
    });
    until_seen("CONTROL: the push once the session is let go", || {
        got.load(Ordering::SeqCst) == 1
    });
    assert!(
        reads() > before,
        "the step that handed it out read the link"
    );
    router.send(Command::Close);
    SessionDrive::close(&*engine);
}

/// A subscriber's callback on the read task puts on its own session, and the put is sent: the read
/// lets the session's lock go while it hands a record out, and takes it again once the callback
/// returns. The CONTROL is the router receiving the put. Turned red by a read that holds the
/// session's lock across a record's callbacks (`DirectSink::let_go`), where the put would wait
/// for the lock its own thread holds.
#[test]
fn a_callback_in_the_one_lock_form_finds_the_session_free() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let watched: Arc<OnceLock<EngineHandle<Engine>>> = Arc::default();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let (watched, sent) = (watched.clone(), sent.clone());
        SubscriberSink::shared(move |_: &dyn SampleView| {
            let Some(engine) = watched.get().and_then(EngineHandle::upgrade) else {
                return;
            };
            let put = engine.publish_on_wire_all(
                "demo/out",
                &WireKey::literal(),
                b"out",
                &PublishOptions::put().with_locality(Locality::Remote),
            );
            sent.lock().unwrap().push(put.is_ok());
        })
    };
    let _ = watched.set(EngineHold::downgrade(&engine));
    engine
        .declare_entity_on_wire(
            "demo/in/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink,
            },
        )
        .expect("the session declares the subscriber");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    SessionDrive::start_read_task(&*engine).expect("a read task");
    router.send(Command::Push("demo/in/a", b"in"));
    until_seen("the callback's put to return", || {
        !sent.lock().unwrap().is_empty()
    });
    assert_eq!(*sent.lock().unwrap(), [true], "the put was taken");
    until_seen("CONTROL: the router to receive the put", || {
        router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/out"))
    });
    router.send(Command::Close);
    SessionDrive::close(&*engine);
}
