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
