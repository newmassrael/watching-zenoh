// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a callback runs. A delivery a session makes to ITSELF (a put whose subscriber is in the
//! same session) runs inside the call that causes it, as zenoh-c runs it; one that ARRIVES from a
//! peer runs in the engine's own turn, after the call has returned. The second is the control: a
//! callback that runs inside the call proves nothing if every callback does.
//!
//! The real library's order for the same rows is diffed in
//! `wz-integration-tests/tests/zenoh_c_local_delivery_inline_twice_and_diff.rs`; the sessions here
//! meet in the simulated world (`crate::sim_world`), so a lane without that library reads them too.

use super::pair::{alone, met, on_key, undeclare_subscriber, Sender, Via};
use super::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::SeqCst};

use crate::abi::{
    z_loaned_sample_t, z_moved_closure_sample_t, z_owned_closure_sample_t, z_owned_subscriber_t,
};

const OUTER: &str = "wz/coop/delivery/outer";
const INNER: &str = "wz/coop/delivery/inner";

/// The order in which the marks of a test were passed: each holds the number of marks passed when
/// it was, its own included, and 0 while it was not.
#[derive(Default)]
struct Order {
    passed: AtomicUsize,
    outer_began: AtomicUsize,
    inner_ran: AtomicUsize,
    outer_ended: AtomicUsize,
    returned: AtomicUsize,
    /// The session the outer callback puts on, from inside itself, where one is set.
    session: AtomicPtr<z_owned_session_t>,
}

impl Order {
    fn mark(&self, mark: &AtomicUsize) {
        mark.store(self.passed.fetch_add(1, SeqCst) + 1, SeqCst);
    }

    /// The marks, in the order a delivery inside the call passes them.
    fn read(&self) -> [usize; 4] {
        [
            &self.outer_began,
            &self.inner_ran,
            &self.outer_ended,
            &self.returned,
        ]
        .map(|mark| mark.load(SeqCst))
    }
}

unsafe extern "C" fn outer(_sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context is a leaked `Order`; the session it names outlives its subscribers.
    let (order, session) = unsafe {
        let order = &*(context as *const Order);
        (order, order.session.load(SeqCst).as_ref())
    };
    order.mark(&order.outer_began);
    if let Some(session) = session {
        Sender::new(session, Via::SessionPut, INNER).put(1);
    }
    order.mark(&order.outer_ended);
}

unsafe extern "C" fn inner(_sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: as `outer`.
    let order = unsafe { &*(context as *const Order) };
    order.mark(&order.inner_ran);
}

/// A subscriber of `key` on `session` whose samples `call` is handed, with `order`.
fn subscriber_calling(
    session: &z_owned_session_t,
    key: &str,
    call: unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void),
    order: &'static Order,
) -> z_owned_subscriber_t {
    on_key(key, |ke| {
        // SAFETY: the closure and the subscriber are locals; the context is 'static, and the
        // session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(call),
                None,
                (order as *const Order).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    })
}

/// A put whose subscriber is in the same session has run its callback when `z_put` returns, and a
/// put made from inside that callback has run its own inside it. Turned red by a delivery to the
/// session's own subscriber left to a later turn, whose mark comes after the put's return.
#[test]
fn a_delivery_a_session_makes_to_itself_runs_inside_the_call() {
    let (world, session) = alone();
    let order: &'static Order = Box::leak(Box::default());
    order
        .session
        .store((&*session as *const z_owned_session_t).cast_mut(), SeqCst);
    let subscribers = [
        subscriber_calling(&session, OUTER, outer, order),
        subscriber_calling(&session, INNER, inner, order),
    ];
    Sender::new(&session, Via::SessionPut, OUTER).put(1);
    order.mark(&order.returned);
    world.turns_to_rest();
    assert_eq!(
        order.read(),
        [1, 2, 3, 4],
        "the outer callback begins, the inner one runs, the outer one ends, the put returns"
    );
    for subscriber in subscribers {
        undeclare_subscriber(subscriber);
    }
    world.end([session]);
}

/// The control: a put that crosses to a peer has run no callback when it returns, and runs the
/// peer's in the turns after it. Turned red by a callback that every put runs inside itself.
#[test]
fn a_delivery_that_arrives_from_a_peer_runs_after_the_call() {
    let (world, listener, dialler) = met(&[], &[]);
    let order: &'static Order = Box::leak(Box::default());
    let subscriber = subscriber_calling(&listener, OUTER, outer, order);
    world.turns_to_rest();
    Sender::new(&dialler, Via::SessionPut, OUTER).put(1);
    order.mark(&order.returned);
    assert_eq!(order.read(), [0, 0, 0, 1], "the put returned first");
    world.turns_to_rest();
    assert_eq!(
        order.read(),
        [2, 0, 3, 1],
        "the peer's turn ran the callback"
    );
    undeclare_subscriber(subscriber);
    world.end([dialler, listener]);
}
