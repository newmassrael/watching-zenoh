// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The functions of a session a program calls from inside its own transport's send, in the simulated
//! world (`crate::sim_world`): none waits there for the send to return, whose frames hold what each
//! would take (`wz_capi_c.h`, INSIDE A CALL). One that sends, declares, asks or closes answers
//! `Z_EGENERIC`, a step is refused as one made inside a step, and an undeclaration is carried out by
//! the session's next step.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::pair::{met, on_key, publisher_of, undeclare_publisher};
use super::*;
use crate::abi::{
    z_loaned_reply_t, z_loaned_sample_t, z_owned_bytes_t, z_owned_closure_reply_t,
    z_owned_closure_sample_t, z_owned_publisher_t, z_owned_subscriber_t,
};
use crate::result::{ZResult, WZ_CAPI_C_E_STEP_REENTERED, Z_EGENERIC, Z_OK};

/// The key every call names.
const KEY: &str = "wz/coop/inside";

/// The drops of the closures the calls hand over, and of the subscriber's declared before them.
static DROPPED_INSIDE: AtomicUsize = AtomicUsize::new(0);
static DROPPED: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn no_sample(_sample: *const z_loaned_sample_t, _context: *mut c_void) {}

unsafe extern "C" fn no_reply(_reply: *mut z_loaned_reply_t, _context: *mut c_void) {}

unsafe extern "C" fn count_drop(context: *mut c_void) {
    // SAFETY: one of the two counts above.
    unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A subscriber of [`KEY`] on `session`, its closure's drop counted in `dropped`.
unsafe fn declare(
    session: *const z_owned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    dropped: &'static AtomicUsize,
) -> ZResult {
    on_key(KEY, |key| {
        // SAFETY: the session stands, the closure is a local moved in and its context is 'static.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(no_sample),
                Some(count_drop),
                std::ptr::from_ref(dropped).cast_mut().cast(),
            );
            crate::sub::z_declare_subscriber(
                z_session_loan(session),
                subscriber,
                key,
                std::ptr::from_mut(&mut closure).cast(),
                std::ptr::null_mut(),
            )
        }
    })
}

/// Each function by its name, and what it answered on `session`, on which `publisher` is declared.
unsafe fn calls(
    session: *const z_owned_session_t,
    publisher: *const z_owned_publisher_t,
) -> Vec<(&'static str, ZResult)> {
    // SAFETY: the session and the publisher stand for the calls; every payload, closure and handle is
    // a local, moved in or dropped by move.
    unsafe {
        let zs = z_session_loan(session);
        let mut payload: z_owned_bytes_t = payload_of(1);
        let put = on_key(KEY, |key| {
            crate::put::z_put(
                zs,
                key,
                std::ptr::from_mut(&mut payload).cast(),
                std::ptr::null_mut(),
            )
        });
        let deleted = on_key(KEY, |key| {
            crate::put::z_delete(zs, key, std::ptr::null_mut())
        });
        let mut payload = payload_of(1);
        let published = crate::publisher::z_publisher_put(
            crate::publisher::z_publisher_loan(publisher),
            std::ptr::from_mut(&mut payload).cast(),
            std::ptr::null_mut(),
        );
        let publisher_deleted = crate::publisher::z_publisher_delete(
            crate::publisher::z_publisher_loan(publisher),
            std::ptr::null_mut(),
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let declared = declare(session, &mut subscriber, &DROPPED_INSIDE);
        crate::sub::z_subscriber_drop(std::ptr::from_mut(&mut subscriber).cast());
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        crate::get::z_closure_reply(
            &mut closure,
            Some(no_reply),
            Some(count_drop),
            std::ptr::from_ref(&DROPPED_INSIDE).cast_mut().cast(),
        );
        let asked = on_key(KEY, |key| {
            crate::get::z_get(
                zs,
                key,
                std::ptr::null(),
                std::ptr::from_mut(&mut closure).cast(),
                std::ptr::null_mut(),
            )
        });
        vec![
            ("z_put", put),
            ("z_delete", deleted),
            ("z_publisher_put", published),
            ("z_publisher_delete", publisher_deleted),
            ("z_declare_subscriber", declared),
            ("z_get", asked),
            (
                "wz_capi_c_session_step",
                crate::session_step::wz_capi_c_session_step(zs, 0, std::ptr::null_mut()),
            ),
        ]
    }
}

/// Every function of the table is refused inside the send of the session's own put; a subscriber
/// undeclared there keeps its closure until the session's next step; and the session is open after
/// it. CONTROL: each function is taken once the send returned. Turned red, or hung, by a door that
/// waits for a lock of the session's there, by a publisher whose refused put is answered as sent, and
/// by one that names the session closed.
#[test]
fn a_function_called_inside_the_transports_own_send_waits_for_nothing() {
    let (world, listener, dialler) = met(&[], &[]);
    let session = std::ptr::from_ref(&*dialler);
    let publisher = Box::new(publisher_of(&dialler, KEY));
    // SAFETY: a null handle the declaration writes.
    let mut subscriber: Box<z_owned_subscriber_t> = Box::new(unsafe { std::mem::zeroed() });
    // SAFETY: the session of the world's, and a local.
    assert_eq!(
        unsafe { declare(session, &mut *subscriber, &DROPPED) },
        Z_OK
    );
    world.turns_to_rest();

    type Told = (Vec<(&'static str, ZResult)>, bool, usize);
    let told: Arc<Mutex<Option<Told>>> = Arc::default();
    let into = Arc::clone(&told);
    let (at_session, at_publisher, at_subscriber) = (
        session as usize,
        std::ptr::from_ref(&*publisher) as usize,
        std::ptr::from_mut(&mut *subscriber) as usize,
    );
    world.calls_inside(&dialler, move || {
        let session = at_session as *const z_owned_session_t;
        // SAFETY: the test's session, publisher and subscriber, which its frame below holds still
        // until the send returns, on its own thread.
        unsafe {
            let mut answers = calls(session, at_publisher as *const z_owned_publisher_t);
            answers.push((
                "z_close",
                crate::session::z_close(
                    crate::session::z_session_loan_mut(session.cast_mut()),
                    std::ptr::null_mut(),
                ),
            ));
            assert_eq!(
                crate::sub::z_undeclare_subscriber((at_subscriber as *mut c_void).cast()),
                Z_OK,
                "zenoh-c's undeclaration names no failure"
            );
            *into.lock().unwrap() = Some((
                answers,
                crate::session::z_session_is_closed(z_session_loan(session)),
                DROPPED.load(Ordering::SeqCst),
            ));
        }
    });
    let mut payload = payload_of(1);
    let outer = on_key(KEY, |key| {
        // SAFETY: the session and the key stand for the call; the payload is a local moved in.
        unsafe {
            crate::put::z_put(
                z_session_loan(session),
                key,
                std::ptr::from_mut(&mut payload).cast(),
                std::ptr::null_mut(),
            )
        }
    });
    assert_eq!(outer, Z_OK, "the put the send is of");
    let (answers, closed, dropped) = told.lock().unwrap().take().expect("the send was made");
    for (name, code) in answers {
        let refused = match name {
            "wz_capi_c_session_step" => WZ_CAPI_C_E_STEP_REENTERED,
            _ => Z_EGENERIC,
        };
        assert_eq!(code, refused, "{name}");
    }
    assert!(!closed, "the session is open");
    assert_eq!(dropped, 0, "the closure waits for a step");
    assert_eq!(
        DROPPED_INSIDE.load(Ordering::SeqCst),
        2,
        "a refused call lets its closure go"
    );
    world.turns_until("the undeclared subscriber's closure to be dropped", || {
        DROPPED.load(Ordering::SeqCst) == 1
    });
    // SAFETY: as above, the send done.
    for (name, code) in unsafe { calls(session, &*publisher) } {
        assert_eq!(code, Z_OK, "CONTROL: {name}");
    }
    undeclare_publisher(*publisher);
    world.end([dialler, listener]);
    assert_eq!(DROPPED_INSIDE.load(Ordering::SeqCst), 4);
}
