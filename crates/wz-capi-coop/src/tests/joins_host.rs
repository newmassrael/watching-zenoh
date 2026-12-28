// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The joins a teardown makes on a host thread while a step lets a place go on another: the
//! engine's join of the let-goes it owes, the cancellation of an owner's gets and the close, each
//! made on a thread no call runs on, return only once the end or the let-go a step hands out past
//! its row has run, and a join made from inside such an end returns at once.
//!
//! Two host threads are the subject: one steps the session while another joins, and the join is
//! judged by whether it returns while the step's hand-out is held. The simulated world is bound to
//! the one thread that made it, so these open on the host's links beside the router stand-in.
//! The tests of the same gets
//! and columns on one thread run in the simulated world (`tests::get`, `tests::column`).

use std::sync::atomic::Ordering;
use std::sync::Mutex;

#[cfg(all(feature = "advanced", feature = "ticker"))]
use std::sync::atomic::AtomicUsize;
#[cfg(feature = "query")]
use wz_capi_port::ReplyCallback;
#[cfg(all(feature = "advanced", feature = "ticker"))]
use wz_capi_port::SubscriberSink;
use wz_capi_port::{SessionDrive, WireKey};
#[cfg(all(feature = "advanced", feature = "ticker"))]
use wz_session_core::locality::Locality;
#[cfg(all(feature = "advanced", feature = "ticker"))]
use wz_session_core::sink::SampleRef;

#[cfg(all(feature = "advanced", feature = "ticker"))]
use super::column::leaked_column;
#[cfg(feature = "query")]
use super::get::{owner_reply, remote_get};
use super::CatchAll;
#[cfg(feature = "query")]
use super::Command;

/// A let-go that tells it began, waits for its release, then counts its run.
#[cfg(all(feature = "advanced", feature = "ticker"))]
struct SlowLetGo {
    entered: Mutex<std::sync::mpsc::Sender<()>>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
    runs: AtomicUsize,
}

/// [`SlowLetGo`]'s let-go.
#[cfg(all(feature = "advanced", feature = "ticker"))]
unsafe fn slow_let_go(at: *mut core::ffi::c_void) {
    // SAFETY: the node names a `SlowLetGo` the test leaked.
    let slow = unsafe { &*at.cast::<SlowLetGo>() };
    let _ = slow.entered.lock().unwrap().send(());
    let _ = slow
        .release
        .lock()
        .unwrap()
        .recv_timeout(std::time::Duration::from_secs(5));
    slow.runs.fetch_add(1, Ordering::SeqCst);
}

/// An owned job that ends itself at its first run, so its runner lets it go.
#[cfg(all(feature = "advanced", feature = "ticker"))]
unsafe fn ends_at_its_first_run(_owner: *mut core::ffi::c_void) -> bool {
    false
}

/// A column's place that a job it owns holds past the subscriber's row goes where the job's runner
/// lets the job go, on the thread that steps the session; the engine's join of its let-goes, made
/// on another thread as a teardown makes it after its retractions, returns once that let-go ran.
/// The CONTROL is the undeclaration of the row, which returns with the place standing. Turned red
/// by a join that waits for no let-go a runner owes (`Owing` not taken around the job's let-go,
/// or `join_let_gos` left to the port's answer).
#[cfg(all(feature = "advanced", feature = "ticker"))]
#[test]
fn the_join_of_the_let_goes_waits_for_a_place_a_jobs_runner_lets_go_on_another_thread() {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    let router = super::Router::start(CatchAll::None);
    let engine = super::open(&router);
    let (entered, inside) = channel::<()>();
    let (release, released) = channel::<()>();
    let slow: &'static SlowLetGo = Box::leak(Box::new(SlowLetGo {
        entered: Mutex::new(entered),
        release: Mutex::new(released),
        runs: AtomicUsize::new(0),
    }));
    // SAFETY: the let-go's place is leaked, and `slow_let_go` admits any thread.
    let life = unsafe {
        wz_capi_port::column::ColumnLife::new(
            slow_let_go,
            core::ptr::from_ref(slow)
                .cast_mut()
                .cast::<core::ffi::c_void>(),
        )
    };
    let life = core::ptr::NonNull::from(Box::leak(Box::new(life)));
    let row = engine
        .declare_entity_on_wire(
            "demo/joined/job/sub",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the session declares the subscriber")
        .id;
    let column = leaked_column();
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, column, life) }
        .expect("a subscriber of the session holds a column");
    // SAFETY: the run reads nothing of the owner, the column's place, which the job holds.
    let tick =
        unsafe { wz_capi_port::Tick::of_owner(ends_at_its_first_run, column.at().cast_mut()) };
    let id = wz_capi_port::Tickers::start_ticker(&*engine, 1, tick).expect("a job starts");
    engine.undeclare_entity(row);
    assert_eq!(
        slow.runs.load(Ordering::SeqCst),
        0,
        "CONTROL: the job holds the place past its row"
    );
    let stepping = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            while slow.runs.load(Ordering::SeqCst) == 0 {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    inside
        .recv_timeout(Duration::from_secs(5))
        .expect("the job's runner lets the place go");
    let (returned, joined) = channel::<usize>();
    let joining = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            wz_capi_port::Tickers::stop_ticker(&*engine, id);
            engine.join_let_gos();
            let _ = returned.send(slow.runs.load(Ordering::SeqCst));
        })
    };
    assert_eq!(
        joined.recv_timeout(Duration::from_millis(200)),
        Err(RecvTimeoutError::Timeout),
        "the join waits while the let-go runs on the runner's thread"
    );
    release.send(()).expect("the let-go waits for its release");
    assert_eq!(
        joined
            .recv_timeout(Duration::from_secs(5))
            .expect("the let-go's end woke the join"),
        1,
        "the place went before the join returned"
    );
    joining.join().expect("the join returns");
    stepping.join().expect("the step returns");
    SessionDrive::close(&*engine);
}

/// A get's end a step hands out on its own thread, past the get's row: tells it began, waits for
/// its release, then marks the end over. Leaked by its test, the owner of its get.
#[cfg(feature = "query")]
struct SlowEnd {
    entered: Mutex<std::sync::mpsc::Sender<()>>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
    over: std::sync::atomic::AtomicBool,
}

/// [`SlowEnd`]'s end.
#[cfg(feature = "query")]
unsafe fn slow_end(owner: *mut core::ffi::c_void, _tag: u64) {
    // SAFETY: the owner is a `SlowEnd` the test leaked.
    let end = unsafe { &*owner.cast::<SlowEnd>() };
    let _ = end.entered.lock().unwrap().send(());
    let _ = end
        .release
        .lock()
        .unwrap()
        .recv_timeout(std::time::Duration::from_secs(5));
    end.over.store(true, Ordering::SeqCst);
}

/// Have the host's `router` answer nothing from here on, and read `engine` until it does.
#[cfg(feature = "query")]
fn quiet(router: &super::Router, engine: &super::Engine) {
    router.send(Command::Silence);
    super::until(engine, "the router to settle", || {
        router.seen(|s| s.settled)
    });
}

/// Ask a get of the host's router stand-in, gone quiet, whose deadline ends it at once, owned by a
/// leaked [`SlowEnd`]; read the session on a thread of its own until a step hands the end out
/// there, then run `join` on a third thread and answer whether it waited for the end: not
/// returned while the end runs, and returned after it.
#[cfg(feature = "query")]
fn joins_an_end_handed_out_on_another_thread(join: fn(&super::Engine, *const core::ffi::c_void)) {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    let router = super::Router::start(CatchAll::None);
    let engine = super::open(&router);
    quiet(&router, &engine);
    let (entered, inside) = channel::<()>();
    let (release, released) = channel::<()>();
    let end: &'static SlowEnd = Box::leak(Box::new(SlowEnd {
        entered: Mutex::new(entered),
        release: Mutex::new(released),
        over: std::sync::atomic::AtomicBool::new(false),
    }));
    let owner = core::ptr::from_ref(end)
        .cast_mut()
        .cast::<core::ffi::c_void>();
    // SAFETY: the owner stands for the process, and neither function holds a lock the engine does.
    let callback = unsafe { ReplyCallback::of_owner(owner_reply, owner, 1, slow_end) };
    let mut opts = remote_get();
    opts.timeout_ms = 20;
    let issued = engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            "demo/g/slow",
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(wz_session_core::query_parts::QueryAsk {
                owner: Some(wz_capi_port::GetsOwner::of_place(owner)),
                ..opts.ask()
            }),
        ),
        None,
        callback,
    );
    assert_eq!(issued, Ok(1));
    let stepping = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            while !end.over.load(Ordering::SeqCst) {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    inside
        .recv_timeout(Duration::from_secs(5))
        .expect("a step hands the get's end out");
    let (returned, joined) = channel::<bool>();
    let joining = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            join(&engine, core::ptr::from_ref(end).cast());
            let _ = returned.send(end.over.load(Ordering::SeqCst));
        })
    };
    assert_eq!(
        joined.recv_timeout(Duration::from_millis(200)),
        Err(RecvTimeoutError::Timeout),
        "the join waits while the end runs past the get's row"
    );
    release.send(()).expect("the end waits for its release");
    assert!(
        joined
            .recv_timeout(Duration::from_secs(5))
            .expect("the end's return woke the join"),
        "the end was over before the join returned"
    );
    joining.join().expect("the join returns");
    stepping.join().expect("the step returns");
    SessionDrive::close(&*engine);
}

/// A cancellation of an owner's gets made on a thread no call runs on, while a step hands the end
/// of one of them out on another, past its row, returns after that end, as zenoh-pico's querier
/// undeclaration returns after its pending queries' drops: the row is gone, so only what the
/// hand-out owes holds the cancellation. Turned red by a hand-out that owes nothing for the end it
/// carries past the row (`Session::retire_gets_by`), or a cancellation that joins none
/// (`Session::cancel_gets_of` with no `join_owed`).
#[cfg(feature = "query")]
#[test]
fn a_cancellation_of_an_owners_gets_waits_for_an_end_handed_out_on_another_thread() {
    joins_an_end_handed_out_on_another_thread(|engine, owner| {
        wz_capi_port::SessionApi::cancel_gets_of(
            engine,
            wz_capi_port::GetsOwner::of_place(owner),
            true,
        )
    });
}

/// The close, made on a thread no call runs on while a step hands a get's end out on another past
/// its row, returns after that end, as it returns after every callback of the session. Turned red
/// by a close that joins nothing owed (`SessionDrive::close` with no `join_owed`).
#[cfg(feature = "query")]
#[test]
fn a_close_waits_for_a_gets_end_handed_out_on_another_thread() {
    joins_an_end_handed_out_on_another_thread(|engine, _| SessionDrive::close(engine));
}

/// The close, made while a get's callback runs for a reply on another thread and after the get's
/// deadline passed, returns once that call did and the get was told of its deadline and let go of, in
/// that order. Turned red by an end handed beside the call (`Session::retire_gets_by`), or by a close
/// that lets go of an ended get told nothing.
#[cfg(feature = "query")]
#[test]
fn a_close_beside_an_ended_gets_call_returns_after_the_end_is_told() {
    use std::sync::mpsc::channel;
    use std::sync::Arc;
    use std::time::Duration;
    use wz_session_core::reply_sink::ReplyRef;

    /// Tells the get's let-go as it drops.
    struct LetGo(Arc<Mutex<Vec<String>>>);
    impl Drop for LetGo {
        fn drop(&mut self) {
            self.0.lock().unwrap().push("let go".to_owned());
        }
    }

    let router = super::Router::start(CatchAll::None);
    let engine = super::open(&router);
    router.send(Command::Answer("demo/g/**", b"r"));
    super::until(&engine, "the router to settle", || {
        router.seen(|s| s.settled)
    });
    let (entered, inside) = channel::<()>();
    let (release, released) = channel::<()>();
    let (entered, released) = (Mutex::new(entered), Mutex::new(released));
    let told = Arc::new(Mutex::new(Vec::new()));
    let (seen, last) = (told.clone(), LetGo(told.clone()));
    let callback = ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
        let _ = &last;
        let payload = String::from_utf8_lossy(&reply.payload.to_vec()).into_owned();
        seen.lock().unwrap().push(format!("{payload} begins"));
        if payload == "r" {
            let _ = entered.lock().unwrap().send(());
            let _ = released
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5));
        }
        seen.lock().unwrap().push(format!("{payload} returns"));
    });
    let issued = engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            "demo/g/a",
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(remote_get().ask()),
        ),
        None,
        callback,
    );
    assert_eq!(issued, Ok(1));
    let stepping = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            while !SessionDrive::is_closed(&*engine) {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    inside
        .recv_timeout(Duration::from_secs(5))
        .expect("the reply is handed");
    engine.time_out_every_get();
    assert_eq!(
        *told.lock().unwrap(),
        ["r begins"],
        "nothing beside the call"
    );
    let closing = {
        let engine = engine.clone();
        std::thread::spawn(move || SessionDrive::close(&*engine))
    };
    while !SessionDrive::is_closed(&*engine) {
        std::thread::yield_now();
    }
    release.send(()).expect("the call waits for its release");
    closing.join().expect("the close returns");
    assert_eq!(
        *told.lock().unwrap(),
        [
            "r begins",
            "r returns",
            "Timeout begins",
            "Timeout returns",
            "let go"
        ]
    );
    stepping.join().expect("the step returns");
}

/// What a get's end of [`a_join_made_inside_a_gets_end_returns_at_once`] reaches: its engine,
/// and whether its joins returned.
#[cfg(feature = "query")]
struct JoinsInside {
    engine: std::sync::atomic::AtomicPtr<super::Engine>,
    joined: std::sync::atomic::AtomicBool,
}

/// [`JoinsInside`]'s end: the engine's joins, made from inside the end its own hand-out owes.
#[cfg(feature = "query")]
unsafe fn joins_inside(owner: *mut core::ffi::c_void, _tag: u64) {
    // SAFETY: the owner is a `JoinsInside` the test leaked, and its engine outlives the get.
    let inside = unsafe { &*owner.cast::<JoinsInside>() };
    // SAFETY: as above.
    let engine = unsafe { &*inside.engine.load(Ordering::SeqCst) };
    engine.join_let_gos();
    wz_capi_port::SessionApi::cancel_gets_of(
        engine,
        wz_capi_port::GetsOwner::of_place(owner),
        true,
    );
    inside.joined.store(true, Ordering::SeqCst);
}

/// A join made from inside a delivery returns at once, as D1.6's join does, though the delivery
/// owes the very let-go it would wait for: a get's end, handed out past its row, calls the
/// engine's join of its let-goes and the cancellation of its owner's gets, and both return. Turned
/// red by a join that waits on a thread that delivers (`Session::join` without its
/// `joins`), which waits for itself.
#[cfg(feature = "query")]
#[test]
fn a_join_made_inside_a_gets_end_returns_at_once() {
    use std::time::{Duration, Instant};

    let router = super::Router::start(CatchAll::None);
    let engine = super::open(&router);
    quiet(&router, &engine);
    let inside: &'static JoinsInside = Box::leak(Box::new(JoinsInside {
        engine: std::sync::atomic::AtomicPtr::new(
            core::ptr::from_ref::<super::Engine>(&engine).cast_mut(),
        ),
        joined: std::sync::atomic::AtomicBool::new(false),
    }));
    let owner = core::ptr::from_ref(inside)
        .cast_mut()
        .cast::<core::ffi::c_void>();
    // SAFETY: the owner stands for the process, and the end reaches the engine, which outlives it.
    let callback = unsafe { ReplyCallback::of_owner(owner_reply, owner, 1, joins_inside) };
    let mut opts = remote_get();
    opts.timeout_ms = 20;
    let issued = engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            "demo/g/inside",
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(wz_session_core::query_parts::QueryAsk {
                owner: Some(wz_capi_port::GetsOwner::of_place(owner)),
                ..opts.ask()
            }),
        ),
        None,
        callback,
    );
    assert_eq!(issued, Ok(1));
    // Read on a thread of its own, so a join that waits for itself fails the test, not hangs it.
    let stepping = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            while !inside.joined.load(Ordering::SeqCst) {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while !inside.joined.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        inside.joined.load(Ordering::SeqCst),
        "the joins made inside the end returned"
    );
    stepping.join().expect("the step returns");
    SessionDrive::close(&*engine);
}
