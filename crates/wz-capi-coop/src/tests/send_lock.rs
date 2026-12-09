// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The send-lock form (`wz_send_lock`): a read task steps the faces under the face's locks and every
//! face shares one send place, so each send made under the session's lock takes the session's send
//! lock before it, as zenoh-pico's sends take their transport's transmit lock, and the session's
//! lock is a lock of its own beside it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::{open, until, CatchAll, Router};

/// A subscriber whose callback does nothing.
fn quiet() -> wz_capi_port::EntityOrder {
    wz_capi_port::EntityOrder::subscriber(
        Locality::Any,
        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
    )
}

/// A declaration made on another thread while the test's thread holds the session's send lock
/// waits for it, and the session's own lock is free meanwhile: the holder takes it and lets it go.
/// Once the send lock is let go the declaration is made and the router sees it, the CONTROL that
/// the waiting thread was the declaration's. Turned red by an operation that does not take the
/// send lock before the session's (`Session::live_to_send`), whose declaration is made while the
/// lock is held; a send lock that is the session's lock hangs it, the holder's take never made.
#[test]
fn an_operation_waits_for_the_send_lock_and_the_session_lock_stays_free() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    engine
        .declare_entity_on_wire("demo/first", WireKey::literal(), None, quiet())
        .expect("the session declares the first subscriber");
    until(&engine, "the router to see the first subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    SessionDrive::start_read_task(&*engine).expect("a read task");
    let session = &*engine;
    let declared = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let declaring = session.holding_the_send_lock(|| {
            let declaring = scope.spawn(|| {
                let made = session
                    .declare_entity_on_wire("demo/second", WireKey::literal(), None, quiet())
                    .is_ok();
                declared.store(true, Ordering::SeqCst);
                made
            });
            std::thread::sleep(Duration::from_millis(300));
            assert!(
                !declared.load(Ordering::SeqCst),
                "the declaration waits for the send lock"
            );
            // The session's lock is taken under the send lock: a send lock that were the
            // session's lock would never let this return.
            let _ = session.services();
            declaring
        });
        assert!(
            declaring.join().expect("the declaring thread ends"),
            "the declaration is made once the send lock is let go"
        );
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !router.seen(|s| s.declares >= 2) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for CONTROL: the router to see the second subscriber"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    SessionDrive::close(&*engine);
}

/// How long a scenario of the send-lock form may run before the test calls it stalled: a guard
/// against a send lock taken again on its own thread or never let go, never a verdict of speed.
#[cfg(any(feature = "listen", all(feature = "group", feature = "app-transport")))]
const STALL: Duration = Duration::from_secs(30);

/// Run `scenario` on a thread of its own and wait for it at most [`STALL`]: a scenario that a
/// send lock held for ever stops fails the test by name rather than hanging it. A panic in the
/// scenario is the test's.
#[cfg(any(feature = "listen", all(feature = "group", feature = "app-transport")))]
fn within(what: &str, scenario: impl FnOnce() + Send + 'static) {
    use std::sync::mpsc::RecvTimeoutError;

    let (done, ended) = std::sync::mpsc::channel();
    let runner = std::thread::spawn(move || {
        scenario();
        let _ = done.send(());
    });
    match ended.recv_timeout(STALL) {
        Ok(()) => runner.join().expect("the scenario ends"),
        Err(RecvTimeoutError::Disconnected) => {
            if let Err(panic) = runner.join() {
                std::panic::resume_unwind(panic);
            }
        }
        Err(RecvTimeoutError::Timeout) => panic!("STALL: {what} did not end within {STALL:?}"),
    }
}

/// Wait until `done`, which the sessions' read tasks bring about, for at most ten seconds.
#[cfg(any(feature = "listen", all(feature = "group", feature = "app-transport")))]
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A listener's read and its program's puts in the send-lock form, over loopback.
#[cfg(feature = "listen")]
mod listener {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;

    use super::super::{client_config, config_zid, open_with, Engine};
    use super::{eventually, within};
    use crate::CoopConfig;

    /// How many samples `engine`'s subscriber on `key` heard.
    fn counting(engine: &Engine, key: &str) -> Arc<AtomicUsize> {
        let heard = Arc::new(AtomicUsize::new(0));
        let into = heard.clone();
        engine
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        into.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        heard
    }

    /// One put on `key` to the links' peers alone, whatever its outcome.
    fn put(engine: &Engine, key: &str) {
        let _ = engine.publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(Locality::Remote),
        );
    }

    /// A listener whose program puts without pause takes a peer that dials it, sends that peer its
    /// declarations and the puts, and hears the peer's: the read's take of the link
    /// (`take_link`), its look at the face and the replay that look carries out each take the
    /// send lock, beside the program's sends that take it before the session's lock. The CONTROL
    /// is each side hearing the other. Turned red, by name within the stall, by a path that takes
    /// the send lock again on the thread that holds it (`look` keeping it across `carry_look`),
    /// or by a hold of it never let go.
    #[test]
    fn a_listener_takes_and_answers_a_peer_while_its_program_puts() {
        within("a listener taking a peer while its program puts", || {
            let listener = open_with(CoopConfig {
                whatami: WhatAmI::Peer,
                zid: config_zid(0xb1),
                listen: vec!["tcp/127.0.0.1:0".to_owned()],
                ..client_config()
            });
            let endpoint = listener.listening().pop().expect("one port is bound");
            let heard_by_listener = counting(&listener, "demo/up/**");
            SessionDrive::start_read_task(&*listener).expect("the listener's read task");
            let stop = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !stop.load(Ordering::SeqCst) {
                        put(&listener, "demo/down/a");
                        std::thread::yield_now();
                    }
                });
                let client = open_with(CoopConfig {
                    endpoints: vec![endpoint],
                    zid: config_zid(0xb2),
                    ..client_config()
                });
                let heard_by_client = counting(&client, "demo/down/**");
                SessionDrive::start_read_task(&*client).expect("the client's read task");
                eventually("the listener's puts to reach the client", || {
                    heard_by_client.load(Ordering::SeqCst) > 0
                });
                eventually("CONTROL: the client's put to reach the listener", || {
                    put(&client, "demo/up/a");
                    heard_by_listener.load(Ordering::SeqCst) > 0
                });
                stop.store(true, Ordering::SeqCst);
                SessionDrive::close(&*client);
            });
            SessionDrive::close(&*listener);
        });
    }
}

/// Group members' reads and their programs' puts in the send-lock form, over an in-memory group.
#[cfg(all(feature = "group", feature = "app-transport"))]
mod group {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;

    use super::super::group_stack::{member_config, open_member, Engine, Network, GROUP};
    use super::{eventually, within};

    /// How many samples `engine`'s subscriber on `key` heard.
    fn counting(engine: &Engine, key: &str) -> Arc<AtomicUsize> {
        let heard = Arc::new(AtomicUsize::new(0));
        let into = heard.clone();
        engine
            .declare_entity_on_wire(
                key,
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        into.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the member declares the subscriber");
        heard
    }

    /// One put on `key` to the group alone, whatever its outcome.
    fn put(engine: &Engine, key: &str) {
        let _ = engine.publish_on_wire_all(
            key,
            &WireKey::literal(),
            b"v",
            &PublishOptions::put().with_locality(Locality::Remote),
        );
    }

    /// A member whose program puts without pause learns a member that joins after it, answers its
    /// JOIN and is heard by it, and hears it: the group's read (`group_look`), its answer to a
    /// member (`answer_member`) and every send on the group's row (`Session::group_row_place`)
    /// take the send lock beside the program's sends. The CONTROL is each member hearing the
    /// other. Turned red, by name within the stall, by a path that takes the send lock again on
    /// the thread that holds it, or by a hold of it never let go.
    #[test]
    fn a_member_answers_a_joining_member_while_its_program_puts() {
        within("a member answering a join while its program puts", || {
            let network = Arc::new(Network::default());
            let first = open_member(&network, 1, member_config(1, GROUP)).expect("the first joins");
            let heard_by_first = counting(&first, "demo/two/**");
            SessionDrive::start_read_task(&*first).expect("the first's read task");
            let stop = AtomicBool::new(false);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !stop.load(Ordering::SeqCst) {
                        put(&first, "demo/one/a");
                        std::thread::yield_now();
                    }
                });
                let second =
                    open_member(&network, 2, member_config(2, GROUP)).expect("the second joins");
                let heard_by_second = counting(&second, "demo/one/**");
                SessionDrive::start_read_task(&*second).expect("the second's read task");
                eventually("the first's puts to reach the second", || {
                    heard_by_second.load(Ordering::SeqCst) > 0
                });
                eventually("CONTROL: the second's put to reach the first", || {
                    put(&second, "demo/two/a");
                    heard_by_first.load(Ordering::SeqCst) > 0
                });
                stop.store(true, Ordering::SeqCst);
                SessionDrive::close(&*second);
            });
            SessionDrive::close(&*first);
        });
    }
}
