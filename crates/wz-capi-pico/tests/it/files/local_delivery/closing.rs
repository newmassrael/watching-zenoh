// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A close that waits for its session's threads under one deadline (`zext_close` with
//! `ZEXT_CLOSE_STAY_CLOSING` and a `timeout_ms`) while a call of the session's own queryable runs on
//! a thread of the test's own: what it refuses, what the closing session refuses, the one deadline
//! its calls share, and the call that finishes it. The session's own read task runs too, so the
//! close ends a thread of the library's in each.

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;

use super::threads::open_alone;
use super::{get, key, payload, Seen};
use wz_capi_pico::get::{z_closure_reply, z_closure_reply_move, z_get, z_owned_closure_reply_t};
use wz_capi_pico::open_declared::{
    zext_close, zext_close_options_default, zext_close_options_t, ZEXT_CLOSE_PENDING_END,
    ZEXT_CLOSE_PENDING_REFUSE_KEPT, ZEXT_CLOSE_STAY_CLOSING, ZEXT_CLOSE_WAIT_FOREVER,
};
use wz_capi_pico::query::{
    z_closure_query, z_closure_query_move, z_declare_background_queryable, z_loaned_query_t,
    z_owned_closure_query_t, z_owned_query_t, z_query_clone, z_query_drop, z_query_move,
};
use wz_capi_pico::result::{
    ZEXT_ERR_BUSY, ZEXT_ERR_CLOSE_PENDING, ZEXT_ERR_SESSION_CLOSING, Z_ERR_SESSION_CLOSED,
    Z_ERR_TRANSPORT_NOT_AVAILABLE,
};
use wz_capi_pico::{
    z_bytes_move, z_declare_publisher, z_owned_publisher_t, z_owned_session_t, z_put,
    z_session_drop, z_session_is_closed, z_session_loan, z_session_loan_mut, z_session_move,
    z_view_keyexpr_loan, Z_OK,
};

/// No code answered yet: none a door answers.
const UNASKED: i8 = 1;

/// What the queryable's call does, and what it saw.
struct Call {
    /// The session, whose close the call asks where `closes`.
    session: AtomicUsize,
    closes: AtomicBool,
    /// Whether the call waits to be let go.
    waits: AtomicBool,
    /// Whether it keeps its query, as it returns.
    keeps: AtomicBool,
    entered: AtomicUsize,
    drops: AtomicUsize,
    /// What the close and the keep it asked answered.
    closed: AtomicI8,
    kept: AtomicI8,
    query: Mutex<Option<usize>>,
}

impl Call {
    /// A call for the rest of the test process, whose queryable may outlive the test's frame.
    fn leaked() -> &'static Self {
        Box::leak(Box::new(Self {
            session: AtomicUsize::new(0),
            closes: AtomicBool::new(false),
            waits: AtomicBool::new(false),
            keeps: AtomicBool::new(false),
            entered: AtomicUsize::new(0),
            drops: AtomicUsize::new(0),
            closed: AtomicI8::new(UNASKED),
            kept: AtomicI8::new(UNASKED),
            query: Mutex::new(None),
        }))
    }

    /// Let go of the query the call kept.
    unsafe fn release(&self) {
        let kept = self.query.lock().unwrap().take().expect("a query is kept");
        let mut kept = Box::from_raw(kept as *mut z_owned_query_t);
        z_query_drop(z_query_move(&mut *kept));
    }
}

unsafe extern "C" fn answer(query: *const z_loaned_query_t, ctx: *mut c_void) {
    let call = &*(ctx as *const Call);
    call.entered.fetch_add(1, Ordering::SeqCst);
    if call.closes.load(Ordering::SeqCst) {
        let session = &mut *(call.session.load(Ordering::SeqCst) as *mut z_owned_session_t);
        // The shortest wait: a close that went on here would wait for this call.
        let code = close(session, ZEXT_CLOSE_PENDING_END, 1);
        call.closed.store(code, Ordering::SeqCst);
    }
    while call.waits.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    if call.keeps.load(Ordering::SeqCst) {
        let mut kept: Box<z_owned_query_t> = Box::new(std::mem::zeroed());
        let code = z_query_clone(&mut *kept, query);
        call.kept.store(code, Ordering::SeqCst);
        if code == Z_OK {
            *call.query.lock().unwrap() = Some(Box::into_raw(kept) as usize);
        }
    }
}

unsafe extern "C" fn dropped(ctx: *mut c_void) {
    (*(ctx as *const Call)).drops.fetch_add(1, Ordering::SeqCst);
}

/// `zext_close` of `session` that leaves it closing, refused for what `pending` says and waiting
/// `timeout_ms` for its threads.
unsafe fn close(session: &mut z_owned_session_t, pending: u32, timeout_ms: u32) -> i8 {
    let mut ext: zext_close_options_t = std::mem::zeroed();
    ext.struct_size = std::mem::size_of::<zext_close_options_t>();
    zext_close_options_default(&mut ext);
    ext.on_failure = ZEXT_CLOSE_STAY_CLOSING;
    ext.pending = pending;
    ext.timeout_ms = timeout_ms;
    zext_close(z_session_loan_mut(session), std::ptr::null(), &ext)
}

/// What a put on `keyexpr` of `session` answers.
unsafe fn put(session: &z_owned_session_t, keyexpr: &CStr) -> i8 {
    let ke = key(keyexpr);
    let mut bytes = payload(c"w");
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut bytes),
        std::ptr::null(),
    )
}

/// The session a test closes, a background queryable on `keyexpr` whose call is [`answer`] into
/// what is handed back beside it. Boxed, so its address is the one the call is told.
unsafe fn answering(keyexpr: &CStr) -> (Box<z_owned_session_t>, &'static Call) {
    let session = Box::new(open_alone());
    let call = Call::leaked();
    call.session.store(
        std::ptr::from_ref::<z_owned_session_t>(&session) as usize,
        Ordering::SeqCst,
    );
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(answer),
            Some(dropped),
            std::ptr::from_ref(call).cast_mut().cast(),
        ),
        Z_OK
    );
    let ke = key(keyexpr);
    assert_eq!(
        z_declare_background_queryable(
            z_session_loan(&*session),
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    (session, call)
}

/// Wait until `reached` answers `true`.
fn wait_until(what: &str, reached: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !reached() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// What a close of `session` with no bound of its own answers while a callback of the session
/// still runs: asked on a thread of its own, so one that waits for the callback fails the test.
unsafe fn close_at_once(session: &mut z_owned_session_t) -> i8 {
    let answered: &'static AtomicI8 = Box::leak(Box::new(AtomicI8::new(UNASKED)));
    let at = std::ptr::from_mut(session) as usize;
    let asked = std::thread::spawn(move || {
        // SAFETY: the test keeps the session until it joined this thread.
        let session = unsafe { &mut *(at as *mut z_owned_session_t) };
        // SAFETY: as above.
        let code = unsafe { close(session, ZEXT_CLOSE_PENDING_END, ZEXT_CLOSE_WAIT_FOREVER) };
        answered.store(code, Ordering::SeqCst);
    });
    wait_until("the close answers while the callback runs", || {
        answered.load(Ordering::SeqCst) != UNASKED
    });
    asked.join().unwrap();
    answered.load(Ordering::SeqCst)
}

/// Another thread gets on `keyexpr` of `session`, whose queryable is in its waiting call on that
/// thread as this returns.
unsafe fn held_in_its_call(
    session: &z_owned_session_t,
    keyexpr: &'static CStr,
    call: &'static Call,
) -> JoinHandle<()> {
    call.waits.store(true, Ordering::SeqCst);
    let at = std::ptr::from_ref(session) as usize;
    let from = std::thread::spawn(move || {
        let replied: &'static Seen = Box::leak(Box::default());
        // SAFETY: the test keeps the session until it joined this thread.
        unsafe { get(&*(at as *const z_owned_session_t), keyexpr, replied) };
    });
    wait_until("the get reaches the queryable", || {
        call.entered.load(Ordering::SeqCst) > 0
    });
    from
}

/// A close that waits for its session's threads, asked from a callback of the session's own, is
/// `ZEXT_ERR_BUSY` with nothing done: the session is open after it and takes a put, which is the
/// CONTROL. One told to refuse for a kept query, asked while the program keeps one, is
/// `ZEXT_ERR_CLOSE_PENDING` with the session left closing, as a close under
/// `ZEXT_CLOSE_STAY_CLOSING` leaves it at what is still owed, and its runs not ended: the query
/// let go of, the close asked again closes it. Turned red by a close that marks the session from a
/// callback, one that waits for the callback it is asked from, or a refusal for a kept query that
/// leaves the session open.
#[test]
fn a_close_refused_from_a_callback_does_nothing_and_one_owed_leaves_the_session_closing() {
    let _program = crate::programs::admit();
    let keyexpr = c"demo/local/closing/refused";
    // SAFETY: the session, its box and what its call is told outlive every use here.
    unsafe {
        let (mut session, call) = answering(keyexpr);
        let replied: &'static Seen = Box::leak(Box::default());

        call.closes.store(true, Ordering::SeqCst);
        get(&session, keyexpr, replied);
        assert_eq!(call.closed.load(Ordering::SeqCst), ZEXT_ERR_BUSY);
        assert_eq!(put(&session, keyexpr), Z_OK, "open after the callback's");

        call.closes.store(false, Ordering::SeqCst);
        call.keeps.store(true, Ordering::SeqCst);
        get(&session, keyexpr, replied);
        assert_eq!(
            call.kept.load(Ordering::SeqCst),
            Z_OK,
            "CONTROL: a kept query"
        );
        assert_eq!(
            close(&mut session, ZEXT_CLOSE_PENDING_REFUSE_KEPT, 1),
            ZEXT_ERR_CLOSE_PENDING
        );
        assert_eq!(
            put(&session, keyexpr),
            Z_ERR_TRANSPORT_NOT_AVAILABLE,
            "closing with the query kept"
        );
        assert!(!z_session_is_closed(z_session_loan(&*session)));

        call.release();
        assert_eq!(
            close(
                &mut session,
                ZEXT_CLOSE_PENDING_REFUSE_KEPT,
                ZEXT_CLOSE_WAIT_FOREVER
            ),
            Z_OK
        );
        assert!(z_session_is_closed(z_session_loan(&*session)));
        assert_eq!(call.drops.load(Ordering::SeqCst), 1);
        z_session_drop(z_session_move(&mut *session));
    }
}

/// A close whose deadline passes under a callback still running leaves the session closing: a put,
/// a get, whose closure is dropped, a declaration and a keep of the query under answer are refused
/// as on a closed session, each by its door's code for one, and nothing of the session is let go
/// of. A later call shares the deadline, so one that would wait for ever answers at once while the
/// callback runs, and the one after it returned closes the session. Turned red by a later call that sets a deadline of its
/// own, which never returns here, by a closing session that takes new work, or by a close that
/// lets the queryable go under its call.
#[test]
fn a_close_past_its_deadline_keeps_the_session_closing_until_a_later_one_ends_it() {
    let _program = crate::programs::admit();
    let keyexpr = c"demo/local/closing/late";
    // SAFETY: as in the test above; the getting thread is joined before the session goes.
    unsafe {
        let (mut session, call) = answering(keyexpr);
        let from = held_in_its_call(&session, keyexpr, call);
        assert_eq!(
            close(&mut session, ZEXT_CLOSE_PENDING_END, 20),
            ZEXT_ERR_SESSION_CLOSING
        );
        assert_eq!(put(&session, keyexpr), Z_ERR_TRANSPORT_NOT_AVAILABLE);
        let ke = key(keyexpr);
        let mut reply: z_owned_closure_reply_t = std::mem::zeroed();
        assert_eq!(
            z_closure_reply(
                &mut reply,
                None,
                Some(dropped),
                std::ptr::from_ref(call).cast_mut().cast(),
            ),
            Z_OK
        );
        assert_eq!(
            z_get(
                z_session_loan(&*session),
                z_view_keyexpr_loan(&ke),
                c"".as_ptr(),
                z_closure_reply_move(&mut reply),
                std::ptr::null_mut(),
            ),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(call.drops.load(Ordering::SeqCst), 1, "the get's closure");
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*session),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                std::ptr::null(),
            ),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            close_at_once(&mut session),
            ZEXT_ERR_SESSION_CLOSING,
            "the first call's deadline, not this one's"
        );
        assert!(!z_session_is_closed(z_session_loan(&*session)));
        assert_eq!(call.drops.load(Ordering::SeqCst), 1, "the queryable held");

        call.keeps.store(true, Ordering::SeqCst);
        call.waits.store(false, Ordering::SeqCst);
        from.join().unwrap();
        assert_eq!(call.kept.load(Ordering::SeqCst), Z_ERR_SESSION_CLOSED);
        assert_eq!(close(&mut session, ZEXT_CLOSE_PENDING_END, 1), Z_OK);
        assert!(z_session_is_closed(z_session_loan(&*session)));
        assert_eq!(
            call.drops.load(Ordering::SeqCst),
            2,
            "the queryable's closure"
        );
        z_session_drop(z_session_move(&mut *session));
    }
}

/// While one call of the close waits for a callback, another asked on this thread is
/// `ZEXT_ERR_BUSY` and waits for nothing, and the first closes the session once the callback
/// returned. Turned red by a second call that joins the first one's wait, which never ends while
/// the callback waits for this thread.
#[test]
fn a_close_asked_again_while_one_waits_is_refused_at_once() {
    let _program = crate::programs::admit();
    let keyexpr = c"demo/local/closing/twice";
    // SAFETY: as in the first test; both threads are joined before the session goes.
    unsafe {
        let (mut session, call) = answering(keyexpr);
        let from = held_in_its_call(&session, keyexpr, call);
        let at = std::ptr::from_mut::<z_owned_session_t>(&mut session) as usize;
        let first = std::thread::spawn(move || {
            close(
                &mut *(at as *mut z_owned_session_t),
                ZEXT_CLOSE_PENDING_END,
                ZEXT_CLOSE_WAIT_FOREVER,
            )
        });
        wait_until("the first close leaves the session closing", || {
            put(&session, keyexpr) == Z_ERR_TRANSPORT_NOT_AVAILABLE
        });
        assert_eq!(close_at_once(&mut session), ZEXT_ERR_BUSY);
        call.waits.store(false, Ordering::SeqCst);
        assert_eq!(first.join().unwrap(), Z_OK);
        from.join().unwrap();
        assert!(z_session_is_closed(z_session_loan(&*session)));
        z_session_drop(z_session_move(&mut *session));
    }
}
