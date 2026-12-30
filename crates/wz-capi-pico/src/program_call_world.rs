// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The functions of a session a program calls from inside its own transport's send, in the simulated
//! world (`crate::sim_world`): none waits there for the send to return, whose frames hold what each
//! would take. One that sends, declares, asks or closes is refused, a step is refused as one made
//! inside a step, and an undeclaration leaves its entity to the session's next step
//! (`zext/transport.h`, THREADS). One table holds every such function, read inside a put's send and
//! inside a KeepAlive's, on a session its application drives and on one the library does.

use core::ffi::c_void;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t, z_owned_keyexpr_t};
use crate::keyexpr::{z_declare_keyexpr, z_keyexpr_drop, z_keyexpr_move};
use crate::pubsub::{
    z_declare_publisher, z_delete, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
    z_publisher_put, z_undeclare_subscriber,
};
use crate::result::{ZResult, ZEXT_ERR_STEP_REENTERED, Z_ERR_TRANSPORT_TX_FAILED, Z_OK};
use crate::session::{
    engine_held, session_handle, z_session_is_closed, zp_batch_start, zp_batch_stop,
};
use crate::session_step::zext_session_step;
use crate::sim_world::{Node, World};
use crate::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_reply, z_closure_reply_move,
    z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_get, z_loaned_reply_t,
    z_loaned_sample_t, z_loaned_session_t, z_owned_closure_reply_t, z_owned_closure_sample_t,
    z_owned_session_t, z_owned_subscriber_t, z_publisher_drop, z_put, z_session_loan,
    z_session_loan_mut, z_subscriber_drop, z_subscriber_move,
};

/// The key every call names.
const KEY: &str = "demo/inside";

fn key() -> z_loaned_keyexpr_t {
    z_loaned_keyexpr_t::borrowed(KEY.as_ptr(), KEY.len())
}

/// A put of a byte on `zs`, with the default options.
unsafe fn put(zs: *const z_loaned_session_t) -> ZResult {
    let mut bytes = payload();
    z_put(zs, &key(), z_bytes_move(&mut bytes), core::ptr::null())
}

/// A payload of one byte, moved into the call that takes it.
unsafe fn payload() -> z_owned_bytes_t {
    let mut payload: z_owned_bytes_t = core::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
    payload
}

/// A subscriber's callback, which no sample of the test reaches.
unsafe extern "C" fn no_sample(_sample: *const z_loaned_sample_t, _context: *mut c_void) {}

/// A get's callback, which no reply reaches: nothing answers the key.
unsafe extern "C" fn no_reply(_reply: *mut z_loaned_reply_t, _context: *mut c_void) {}

/// A closure's drop: each counted.
unsafe extern "C" fn count_drop(context: *mut c_void) {
    (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
}

/// Declare a subscriber of [`KEY`] on `zs` into `subscriber`, its closure's drop counted in
/// `dropped`, which outlives it.
unsafe fn subscribe(
    zs: *const z_loaned_session_t,
    subscriber: &mut z_owned_subscriber_t,
    dropped: &AtomicUsize,
) -> ZResult {
    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(no_sample),
            Some(count_drop),
            core::ptr::from_ref(dropped).cast_mut().cast(),
        ),
        Z_OK
    );
    z_declare_subscriber(
        zs,
        subscriber,
        &key(),
        z_closure_sample_move(&mut closure),
        core::ptr::null(),
    )
}

/// What the program's functions are called on: the session, and what was declared on it before.
struct Held {
    session: *const z_owned_session_t,
    publisher: z_owned_publisher_t,
    subscriber: z_owned_subscriber_t,
    #[cfg(feature = "token-state")]
    token: crate::liveliness::z_owned_liveliness_token_t,
    /// The drops of the closures made inside the send, and of the subscriber's.
    dropped_inside: AtomicUsize,
    dropped: AtomicUsize,
}

/// [`Held`], reached inside the send: the test's frame holds it until every call has returned.
#[derive(Clone, Copy)]
struct AtHeld(*mut Held);

// SAFETY: the send is made on the test's thread, which reads the values after it.
unsafe impl Send for AtHeld {}

impl AtHeld {
    fn get(self) -> *mut Held {
        self.0
    }
}

/// A step that waits for nothing, by its name among the answers.
const STEP_OF_NO_WAIT: &str = "zext_session_step of no wait";

/// Each function by its name, and what it answered.
#[derive(Default)]
struct Answers {
    answered: Vec<(&'static str, ZResult)>,
    /// The functions refused as a send that failed whose record tells another cause than the state
    /// the session is in, by that cause.
    #[cfg(feature = "call-cause")]
    told_otherwise: Vec<(&'static str, wz_session_core::link::LinkCauseKind)>,
}

impl Answers {
    /// The function `name` answered `code`, the last the thread called.
    fn push(&mut self, (name, code): (&'static str, ZResult)) {
        self.answered.push((name, code));
        #[cfg(feature = "call-cause")]
        if code == Z_ERR_TRANSPORT_TX_FAILED {
            let why = crate::call_cause::last().why;
            if why != crate::call_cause::Why::of(wz_session_core::link::LinkCauseKind::WrongState) {
                self.told_otherwise.push((name, why.kind));
            }
        }
    }
}

/// What each function answered on `held`'s session.
unsafe fn calls(held: *mut Held) -> Answers {
    let zs = z_session_loan((*held).session);
    let dropped = &(*held).dropped_inside;
    let mut answers = Answers::default();
    answers.push(("z_put", put(zs)));
    answers.push(("z_delete", z_delete(zs, &key(), core::ptr::null())));
    answers.push(("zp_batch_start", zp_batch_start(zs)));
    answers.push(("zp_batch_stop", zp_batch_stop(zs)));
    let mut bytes = payload();
    answers.push((
        "z_publisher_put",
        z_publisher_put(
            z_publisher_loan(&raw const (*held).publisher),
            z_bytes_move(&mut bytes),
            core::ptr::null(),
        ),
    ));
    let mut declared: z_owned_keyexpr_t = core::mem::zeroed();
    answers.push((
        "z_declare_keyexpr",
        z_declare_keyexpr(zs, &mut declared, &key()),
    ));
    z_keyexpr_drop(z_keyexpr_move(&mut declared));
    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
    answers.push((
        "z_declare_publisher",
        z_declare_publisher(zs, &mut publisher, &key(), core::ptr::null()),
    ));
    z_publisher_drop(z_publisher_move(&mut publisher));
    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
    answers.push((
        "z_declare_subscriber",
        subscribe(zs, &mut subscriber, dropped),
    ));
    z_subscriber_drop(z_subscriber_move(&mut subscriber));
    let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(no_reply),
            Some(count_drop),
            core::ptr::from_ref(dropped).cast_mut().cast(),
        ),
        Z_OK
    );
    answers.push((
        "z_get",
        z_get(
            zs,
            &key(),
            c"".as_ptr(),
            z_closure_reply_move(&mut closure),
            core::ptr::null_mut(),
        ),
    ));
    answers.push((
        "zext_session_step",
        zext_session_step(zs, 1, core::ptr::null_mut()),
    ));
    answers.push((
        STEP_OF_NO_WAIT,
        zext_session_step(zs, 0, core::ptr::null_mut()),
    ));
    #[cfg(feature = "token-state")]
    answers.push(("zext_liveliness_token_get_state", token_state(held)));
    answers
}

/// What the state of `held`'s token is answered with, its phase read where the answer is a state.
#[cfg(feature = "token-state")]
unsafe fn token_state(held: *mut Held) -> ZResult {
    use crate::token_state::{
        zext_liveliness_token_get_state, zext_liveliness_token_state_t, ZEXT_TOKEN_CLOSED,
    };
    let mut state: zext_liveliness_token_state_t = core::mem::zeroed();
    state.struct_size = core::mem::size_of::<zext_liveliness_token_state_t>();
    state.phase = ZEXT_TOKEN_CLOSED;
    let token = crate::liveliness::z_liveliness_token_loan(&raw const (*held).token);
    let answered = zext_liveliness_token_get_state(token, &mut state);
    assert_eq!(state.phase == ZEXT_TOKEN_CLOSED, answered != Z_OK);
    answered
}

/// A close of `session` that is refused while the session owes its program anything.
#[cfg(feature = "open-declared")]
unsafe fn close_of_no_wait(session: *mut z_owned_session_t) -> ZResult {
    use crate::open_declared::{zext_close, zext_close_options_t, ZEXT_CLOSE_PENDING_REFUSE};
    let ext = zext_close_options_t {
        struct_size: size_of::<zext_close_options_t>(),
        pending: ZEXT_CLOSE_PENDING_REFUSE,
        ..core::mem::zeroed()
    };
    zext_close(z_session_loan_mut(session), core::ptr::null(), &ext)
}

/// How many links of `node`'s session are up.
fn faces_up(node: &Node) -> usize {
    // SAFETY: a session of the world's, whose handle stands while the test holds the node.
    unsafe { session_handle(z_session_loan(node.place())) }
        .map_or(0, |handle| engine_held(handle).faces_up())
}

/// Every function of the table is refused inside a send of the session's own, by a put or by a
/// KeepAlive, on a session the application drives or the library does; the undeclared subscriber's
/// closure is dropped by the session's next steps and not inside the send; and the session is open
/// after it. CONTROL: each function is taken once the send returned. Turned red, or hung, by a door
/// that waits for a lock of the session's there, and by one that names the session closed.
#[test]
fn a_function_called_inside_the_transports_own_send_waits_for_nothing() {
    for driven in [true, false] {
        for by_put in [true, false] {
            let what = format!("application-driven {driven}, inside a put {by_put}");
            let world = World::new();
            let listening = world.listening();
            let node = if driven {
                world.driven()
            } else {
                world.dialling()
            };
            world.turns_until("the session's link to come up", || faces_up(&node) == 1);
            // SAFETY: a session of the world's, which stands while the test holds the node.
            let zs = unsafe { z_session_loan(node.place()) };
            // SAFETY: owned values that start null; the session is the world's, and the counts lie
            // in a place that stands until every closure was let go of.
            let held = unsafe {
                let held = Box::into_raw(Box::new(Held {
                    session: node.place(),
                    publisher: core::mem::zeroed(),
                    subscriber: core::mem::zeroed(),
                    #[cfg(feature = "token-state")]
                    token: core::mem::zeroed(),
                    dropped_inside: AtomicUsize::new(0),
                    dropped: AtomicUsize::new(0),
                }));
                assert_eq!(
                    z_declare_publisher(zs, &raw mut (*held).publisher, &key(), core::ptr::null()),
                    Z_OK
                );
                assert_eq!(
                    subscribe(zs, &mut (*held).subscriber, &(*held).dropped),
                    Z_OK
                );
                #[cfg(feature = "token-state")]
                assert_eq!(
                    crate::liveliness::z_liveliness_declare_token(
                        zs,
                        &raw mut (*held).token,
                        &key(),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                AtHeld(held)
            };
            world.turns_to_rest();

            type Told = (Answers, bool, usize);
            let told: Arc<Mutex<Option<Told>>> = Arc::default();
            let into = Arc::clone(&told);
            world.call_inside_next_send(&node, move || {
                let held = held.get();
                // SAFETY: the test's values, reached by this call alone until it returns.
                unsafe {
                    let mut answers = calls(held);
                    let session = (*held).session;
                    answers.push((
                        "z_undeclare_subscriber",
                        z_undeclare_subscriber(z_subscriber_move(&raw mut (*held).subscriber)),
                    ));
                    #[cfg(feature = "open-declared")]
                    answers.push(("zext_close", close_of_no_wait(session.cast_mut())));
                    answers.push((
                        "z_close",
                        z_close(z_session_loan_mut(session.cast_mut()), core::ptr::null()),
                    ));
                    *into.lock().unwrap() = Some((
                        answers,
                        z_session_is_closed(z_session_loan(session)),
                        (*held).dropped.load(Ordering::SeqCst),
                    ));
                }
            });
            if by_put {
                // SAFETY: the world's session.
                assert_eq!(unsafe { put(zs) }, Z_OK, "{what}: the put the send is of");
            } else {
                world.turns_until("a KeepAlive of the session's", || {
                    told.lock().unwrap().is_some()
                });
            }
            let (answers, closed, dropped) =
                told.lock().unwrap().take().expect("the send was made");
            #[cfg(feature = "call-cause")]
            assert_eq!(
                answers.told_otherwise,
                [],
                "{what}: a refusal tells the state"
            );
            for (name, code) in answers.answered {
                // One with nothing to do waits for nothing, and does nothing.
                if name == STEP_OF_NO_WAIT && !driven && code == Z_OK {
                    continue;
                }
                let refused = match name {
                    "zext_session_step" | STEP_OF_NO_WAIT => ZEXT_ERR_STEP_REENTERED,
                    _ => Z_ERR_TRANSPORT_TX_FAILED,
                };
                assert_eq!(code, refused, "{name}: {what}");
            }
            assert!(!closed, "{what}: the session is open");
            assert_eq!(dropped, 0, "{what}: the closure waits for a step");
            // SAFETY: as above, the send done.
            unsafe {
                assert_eq!(
                    (*held.get()).dropped_inside.load(Ordering::SeqCst),
                    2,
                    "{what}: a refused call lets its closure go"
                );
                world.turns_until("the undeclared subscriber's closure to be dropped", || {
                    (*held.get()).dropped.load(Ordering::SeqCst) == 1
                });
                for (name, code) in calls(held.get()).answered {
                    assert_eq!(code, Z_OK, "CONTROL: {name}: {what}");
                }
                z_publisher_drop(z_publisher_move(&raw mut (*held.get()).publisher));
                #[cfg(feature = "token-state")]
                crate::liveliness::z_liveliness_token_drop(
                    crate::liveliness::z_liveliness_token_move(&raw mut (*held.get()).token),
                );
                world.end([node, listening]);
                assert_eq!(
                    (*held.get()).dropped_inside.load(Ordering::SeqCst),
                    4,
                    "{what}"
                );
                drop(Box::from_raw(held.get()));
            }
        }
    }
}
