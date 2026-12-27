// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Bound endpoints of the pico ABI over sessions of the simulated world, reached as the binding
//! reaches the core: through its C surface (`zext_internal_sim_world_*`), on the world's time base.
//! The binding is the body both C ABIs compile (`binding`); these are its pico ABI's doors.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void, CStr};
use core::sync::atomic::{AtomicUsize, Ordering};

use super::tests::{message, take_text, PLACE_BYTES, PROTOCOL, TARGET};
use super::{
    zext_loaned_transfer_endpoint_t, zext_owned_transfer_endpoint_t,
    zext_transfer_binding_options_t, zext_transfer_endpoint_bind, zext_transfer_endpoint_drive,
    zext_transfer_endpoint_drop, zext_transfer_endpoint_event_t,
    zext_transfer_endpoint_get_next_due, zext_transfer_endpoint_give_back,
    zext_transfer_endpoint_loan, zext_transfer_endpoint_move, zext_transfer_endpoint_new_in,
    zext_transfer_endpoint_next_event, zext_transfer_endpoint_next_put,
    zext_transfer_endpoint_node_gone, zext_transfer_endpoint_options_t,
    zext_transfer_endpoint_poll, zext_transfer_endpoint_receive, zext_transfer_endpoint_send,
    zext_transfer_endpoint_settle, zext_transfer_endpoint_shape_t, zext_transfer_put_t,
    zext_transfer_recipient_t, ZEXT_TRANSFER_END_GONE, ZEXT_TRANSFER_EVENT_FAILED,
    ZEXT_TRANSFER_EVENT_OVER, ZEXT_TRANSFER_EVENT_RECEIVED, ZEXT_TRANSFER_EVENT_RECEIVER_ENDED,
    ZEXT_TRANSFER_FAILURE_GONE, ZEXT_TRANSFER_PUT_SENT,
};
use crate::abi::{z_owned_bytes_t, z_owned_string_t, z_view_keyexpr_t};
use crate::config_policy::zext_config_set_policy;
use crate::door_reads::TimeBaseLoan;
use crate::e2e::bytes_arg;
use crate::keyexpr::{z_view_keyexpr_from_substr, z_view_keyexpr_loan};
use crate::pubsub::{
    z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_loaned_sample_t,
    z_owned_closure_sample_t, z_owned_subscriber_t, z_subscriber_move, z_undeclare_subscriber,
};
use crate::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL,
    Z_OK,
};
use crate::session::z_loaned_session_t;
use crate::zid::{z_id_t, z_info_zid};
use crate::{
    z_bytes_copy_from_str, z_loaned_config_t, z_owned_session_t, z_put, z_session_loan,
    zp_config_insert,
};

const CONTROL: &CStr = c"demo/transfer/control";
const PIECES: &CStr = c"demo/transfer/pieces";
const READY: &CStr = c"demo/transfer/ready";

// The simulated world's C surface, declared as a C program that links the test build declares
// it: a world is a pointer only.
extern "C-unwind" {
    fn zext_internal_sim_world_new() -> *mut c_void;
    fn zext_internal_sim_world_drop(world: *mut c_void);
    fn zext_internal_sim_world_time_base(world: *const c_void) -> TimeBaseLoan;
    fn zext_internal_sim_world_configure_next_open(
        world: *const c_void,
        configure: unsafe extern "C-unwind" fn(*mut c_void, *mut z_loaned_config_t),
        context: *mut c_void,
    );
    fn zext_internal_sim_world_listening(world: *const c_void) -> *mut z_owned_session_t;
    fn zext_internal_sim_world_dialling(world: *const c_void) -> *mut z_owned_session_t;
    fn zext_internal_sim_world_turns_until(
        world: *const c_void,
        what: *const c_char,
        done: unsafe extern "C-unwind" fn(*mut c_void) -> bool,
        context: *mut c_void,
    );
    fn zext_internal_sim_world_close(
        world: *const c_void,
        session: *mut z_owned_session_t,
    ) -> ZResult;
    fn zext_internal_sim_world_end(
        world: *const c_void,
        sessions: *const *mut z_owned_session_t,
        count: usize,
    );
}

/// A world of the C surface, let go of with the test's frame.
struct Sim(*mut c_void);

impl Sim {
    fn new() -> Self {
        // SAFETY: a call of no argument, whose world `drop` lets go of.
        Self(unsafe { zext_internal_sim_world_new() })
    }

    /// Turn the world until `done` holds, failing the test as the world's turns do.
    fn turns_until<F: FnMut() -> bool>(&self, what: &CStr, mut done: F) {
        // SAFETY: a live world, a C string and the closure, lent for the call.
        unsafe {
            zext_internal_sim_world_turns_until(
                self.0,
                what.as_ptr(),
                holds::<F>,
                core::ptr::from_mut(&mut done).cast(),
            );
        }
    }

    fn close(&self, session: *mut z_owned_session_t) -> ZResult {
        // SAFETY: a live world and a session it handed out.
        unsafe { zext_internal_sim_world_close(self.0, session) }
    }

    /// Let go of `sessions`, then of the world's transports and time base.
    fn end(&self, sessions: &[*mut z_owned_session_t]) {
        // SAFETY: a live world and sessions it handed out, each let go of once, here.
        unsafe { zext_internal_sim_world_end(self.0, sessions.as_ptr(), sessions.len()) }
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        // SAFETY: the world `new` made, let go of once.
        unsafe { zext_internal_sim_world_drop(self.0) }
    }
}

/// Whether the closure `context` lends holds.
unsafe extern "C-unwind" fn holds<F: FnMut() -> bool>(context: *mut c_void) -> bool {
    (*context.cast::<F>())()
}

/// What the next open of a world states: its limits, a C string, and its
/// `targeted-publication`.
struct Statement {
    limits: String,
    targeted: &'static CStr,
}

unsafe extern "C-unwind" fn state(context: *mut c_void, config: *mut z_loaned_config_t) {
    let statement = &*context.cast_const().cast::<Statement>();
    assert_eq!(
        zp_config_insert(
            config,
            crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
            statement.limits.as_ptr().cast(),
        ),
        Z_OK
    );
    assert_eq!(
        zext_config_set_policy(
            config,
            c"targeted-publication".as_ptr(),
            statement.targeted.as_ptr()
        ),
        Z_OK
    );
}

/// A session of `world`, listening or dialling the listener, its `targeted-publication`
/// stated `targeted`, with room for `subscriptions` subscribers.
fn open(
    world: &Sim,
    listening: bool,
    targeted: &'static CStr,
    subscriptions: u8,
) -> *mut z_owned_session_t {
    let mut statement = Statement {
        limits: alloc::format!("MAX_SUBSCRIPTIONS={subscriptions}\0"),
        targeted,
    };
    // SAFETY: a live world, and a statement that stands until the open it is read in returns.
    unsafe {
        zext_internal_sim_world_configure_next_open(
            world.0,
            state,
            core::ptr::from_mut(&mut statement).cast(),
        );
        if listening {
            zext_internal_sim_world_listening(world.0)
        } else {
            zext_internal_sim_world_dialling(world.0)
        }
    }
}

/// An endpoint of the test protocol known by `me`, receiving one message at once.
unsafe fn endpoint(me: u64, storage: &mut [u8]) -> zext_owned_transfer_endpoint_t {
    let shape = zext_transfer_endpoint_shape_t {
        messages: 1,
        receivers: 1,
        places: 1,
        place_bytes: PLACE_BYTES,
        ..zext_transfer_endpoint_shape_t::default()
    };
    let options = zext_transfer_endpoint_options_t {
        me,
        piece_bytes: 10,
        continues: 1,
        ..zext_transfer_endpoint_options_t::default()
    };
    let mut this: zext_owned_transfer_endpoint_t = core::mem::zeroed();
    assert_eq!(
        zext_transfer_endpoint_new_in(
            &mut this,
            storage.as_mut_ptr(),
            storage.len(),
            &shape,
            PROTOCOL.as_ptr().cast(),
            &options,
            core::ptr::null_mut(),
        ),
        Z_OK
    );
    this
}

/// Bind `this` to `session` with `keys` and `options`: the code and the refusal.
unsafe fn bind(
    this: &zext_owned_transfer_endpoint_t,
    session: *const z_loaned_session_t,
    keys: &[*const c_char],
    options: &zext_transfer_binding_options_t,
) -> (ZResult, String) {
    let mut refusal: z_owned_string_t = core::mem::zeroed();
    let code = zext_transfer_endpoint_bind(
        zext_transfer_endpoint_loan(this),
        session,
        keys.as_ptr(),
        keys.len(),
        options,
        &mut refusal,
    );
    (code, take_text(&mut refusal))
}

/// A node of the world with an endpoint bound to its session on the world's time base.
struct End {
    session: *mut z_owned_session_t,
    this: zext_owned_transfer_endpoint_t,
    _storage: Vec<u8>,
}

impl End {
    unsafe fn bound(world: &Sim, session: *mut z_owned_session_t, me: u64) -> Self {
        let mut storage = vec![0u8; PLACE_BYTES];
        let this = endpoint(me, &mut storage);
        let options = zext_transfer_binding_options_t {
            time_base: zext_internal_sim_world_time_base(world.0),
            ..zext_transfer_binding_options_t::default()
        };
        let (code, said) = bind(
            &this,
            z_session_loan(session),
            &[CONTROL.as_ptr(), PIECES.as_ptr()],
            &options,
        );
        assert_eq!(code, Z_OK, "{said}");
        Self {
            session,
            this,
            _storage: storage,
        }
    }

    fn loan(&self) -> *const zext_loaned_transfer_endpoint_t {
        // SAFETY: a cast of a live endpoint of this frame's.
        unsafe { zext_transfer_endpoint_loan(&self.this) }
    }

    fn drive(&self) {
        // SAFETY: a live bound endpoint.
        assert_eq!(
            unsafe { zext_transfer_endpoint_drive(self.loan(), core::ptr::null_mut()) },
            Z_OK
        );
    }

    /// Every event since the last read, each message received given back.
    fn events(&self) -> Vec<(zext_transfer_endpoint_event_t, Vec<u8>)> {
        let mut events = Vec::new();
        loop {
            let mut event = zext_transfer_endpoint_event_t::default();
            // SAFETY: a live endpoint and a local event of this build's size.
            if unsafe { zext_transfer_endpoint_next_event(self.loan(), &mut event) } != Z_OK {
                return events;
            }
            let mut whole = Vec::new();
            if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                // SAFETY: the message lies in the storage until it is given back, below.
                whole = unsafe { bytes_arg(event.whole, event.whole_len) }.to_vec();
                // SAFETY: as above.
                assert_eq!(
                    unsafe { zext_transfer_endpoint_give_back(self.loan(), event.place, 0) },
                    Z_OK
                );
            }
            events.push((event, whole));
        }
    }

    fn zid(&self) -> z_id_t {
        // SAFETY: a live session of the world's.
        unsafe { z_info_zid(z_session_loan(self.session)) }
    }

    /// Send `whole` to the endpoint of `to`, known as 2.
    fn send(&self, whole: &[u8], to: &End) {
        self.send_to(whole, to.zid());
    }

    /// Send `whole` to the endpoint known as 2, at `node`.
    fn send_to(&self, whole: &[u8], node: z_id_t) {
        let recipients = [zext_transfer_recipient_t { number: 2, node }];
        // SAFETY: a live endpoint, the message left as it is until the test ends, and a local
        // list.
        let code = unsafe {
            zext_transfer_endpoint_send(
                self.loan(),
                whole.as_ptr(),
                whole.len(),
                TARGET,
                recipients.as_ptr(),
                recipients.len(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
    }

    /// Drop the endpoint, which undoes its binding, then the session.
    fn end(mut self, world: &Sim) {
        // SAFETY: the endpoint of this frame's, dropped once.
        unsafe { zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut self.this)) };
        world.end(&[self.session]);
    }
}

unsafe extern "C" fn heard(_: *const z_loaned_sample_t, context: *mut c_void) {
    (*context.cast_const().cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
}

/// Wait until `from`'s puts reach `to`: a subscriber `to` declares after its binding's is
/// heard, and the link carries declarations in order, so `from` knows the binding's too.
unsafe fn ready(world: &Sim, from: &End, to: &End) {
    let count = AtomicUsize::new(0);
    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
    z_closure_sample(
        &mut closure,
        Some(heard),
        None,
        core::ptr::from_ref(&count).cast_mut().cast(),
    );
    let mut view: z_view_keyexpr_t = core::mem::zeroed();
    let ready = READY.to_bytes();
    assert_eq!(
        z_view_keyexpr_from_substr(&mut view, ready.as_ptr().cast(), ready.len()),
        Z_OK
    );
    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(to.session),
            &mut subscriber,
            z_view_keyexpr_loan(&view),
            z_closure_sample_move(&mut closure),
            core::ptr::null(),
        ),
        Z_OK
    );
    world.turns_until(c"the link", || {
        let mut payload: z_owned_bytes_t = core::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
        z_put(
            z_session_loan(from.session),
            z_view_keyexpr_loan(&view),
            crate::bytes::z_bytes_move(&mut payload),
            core::ptr::null(),
        );
        count.load(Ordering::SeqCst) > 0
    });
    z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
}

/// Two endpoints bound to the sessions of a link move a message of five pieces, the offer and
/// the word on the end put to the control key and every piece to the receiving node alone,
/// with no sample handed to either by the test: the receiver gets the message whole and the
/// sender hears it is over. Turned red by a binding that hands a sample on from no node (the
/// receiver answers no one), puts a piece to the key or to no node, or settles a put wrongly.
#[test]
fn bound_endpoints_move_a_message_over_their_sessions() {
    a_bound_message_moves(End::zid);
}

/// The same with a receiver whose node the sender does not say: the answer comes from the node at
/// the far end of the link, where the pieces are put. Turned red by a binding that answers for the
/// session, or a zero node put to.
#[test]
fn a_bound_sender_learns_its_receiver_s_node() {
    a_bound_message_moves(|_| z_id_t { id: [0; 16] });
}

/// A message moves between two bound endpoints, its receiver said to be at `node` of it.
fn a_bound_message_moves(node: fn(&End) -> z_id_t) {
    let world = Sim::new();
    // SAFETY: every endpoint and session is let go of before the world ends.
    unsafe {
        let sender = End::bound(&world, open(&world, true, c"on", 4), 1);
        let receiver = End::bound(&world, open(&world, false, c"on", 4), 2);
        ready(&world, &sender, &receiver);
        let whole = message(50);
        sender.send_to(&whole, node(&receiver));
        let mut received = Vec::new();
        let mut over = false;
        world.turns_until(c"the message moved", || {
            sender.drive();
            receiver.drive();
            for (event, bytes) in receiver.events() {
                if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                    received.push(bytes);
                }
            }
            over |= sender
                .events()
                .iter()
                .any(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_OVER);
            !received.is_empty() && over
        });
        assert_eq!(received, [whole], "the message, received once and whole");
        sender.end(&world);
        receiver.end(&world);
    }
}

/// A transport closed ends the transfer with its node at once: a sender whose receiver's
/// session closes after the offer is told the receiver is gone, and a receiver holding an
/// offer whose sender's session closes fails the transfer as gone. Turned red by a binding
/// that listens to no transport, or takes an opened one for a closed one.
#[test]
fn a_closed_transport_ends_the_transfer_at_either_end() {
    // The receiver goes.
    let world = Sim::new();
    // SAFETY: every endpoint and session is let go of before the world ends.
    unsafe {
        let sender = End::bound(&world, open(&world, true, c"on", 4), 1);
        let receiver = End::bound(&world, open(&world, false, c"on", 4), 2);
        ready(&world, &sender, &receiver);
        let whole = message(50);
        sender.send(&whole, &receiver);
        sender.drive();
        assert_eq!(world.close(receiver.session), Z_OK);
        let mut ends = Vec::new();
        world.turns_until(c"the receiver gone", || {
            ends.extend(
                sender
                    .events()
                    .into_iter()
                    .filter(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
                    .map(|(event, _)| event.end),
            );
            !ends.is_empty()
        });
        assert_eq!(ends, [ZEXT_TRANSFER_END_GONE]);
        sender.end(&world);
        receiver.end(&world);
    }

    // The sender goes.
    let world = Sim::new();
    // SAFETY: as above.
    unsafe {
        let sender = End::bound(&world, open(&world, true, c"on", 4), 1);
        let receiver = End::bound(&world, open(&world, false, c"on", 4), 2);
        ready(&world, &sender, &receiver);
        let whole = message(50);
        sender.send(&whole, &receiver);
        sender.drive();
        let mut due = 0u64;
        world.turns_until(c"the offer received", || {
            zext_transfer_endpoint_get_next_due(receiver.loan(), &mut due) == Z_OK
        });
        assert_eq!(world.close(sender.session), Z_OK);
        let mut failures = Vec::new();
        world.turns_until(c"the sender gone", || {
            failures.extend(
                receiver
                    .events()
                    .into_iter()
                    .filter(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_FAILED)
                    .map(|(event, _)| event.failure),
            );
            !failures.is_empty()
        });
        assert_eq!(failures, [ZEXT_TRANSFER_FAILURE_GONE]);
        sender.end(&world);
        receiver.end(&world);
    }
}

/// A binding is refused what it cannot carry, nothing declared: a null endpoint or session, a
/// count of keys that is not the protocol's channels, a key with a wildcard, options short of
/// their struct, a reserved byte,
/// a protocol that puts to one node on a session whose `targeted-publication` is off, and an
/// endpoint bound already. An unbound endpoint is not driven, and a bound one is not handed
/// samples, puts or the time, while what is left to the program still answers. The drop undoes
/// the binding: a second endpoint binds in the two subscribers the session has room for, which
/// the first held. The CONTROL is the same binding on that session, taken.
#[test]
fn a_binding_is_refused_what_it_cannot_carry() {
    let world = Sim::new();
    // SAFETY: every endpoint and session is let go of before the world ends.
    unsafe {
        let on = open(&world, true, c"on", 2);
        let off = open(&world, false, c"off", 2);
        let zs = z_session_loan(on);
        let keys = [CONTROL.as_ptr(), PIECES.as_ptr()];
        let defaults = zext_transfer_binding_options_t::default();
        let mut storage = vec![0u8; PLACE_BYTES];
        let mut this = endpoint(1, &mut storage);

        let gravestone: zext_owned_transfer_endpoint_t = core::mem::zeroed();
        assert_eq!(bind(&gravestone, zs, &keys, &defaults).0, Z_ERR_NULL);
        assert_eq!(
            bind(&this, core::ptr::null(), &keys, &defaults).0,
            Z_ERR_NULL
        );
        let (code, said) = bind(&this, zs, &keys[..1], &defaults);
        assert_eq!(code, Z_EINVAL);
        assert_eq!(said, "the protocol has 2 channels, and 1 keys are named");
        let (code, said) = bind(
            &this,
            zs,
            &[CONTROL.as_ptr(), c"demo/*".as_ptr()],
            &defaults,
        );
        assert_eq!(code, Z_EINVAL);
        assert_eq!(
            said,
            "the key of channel 1 holds a wildcard, which no put names"
        );
        let short = zext_transfer_binding_options_t {
            struct_size: core::mem::size_of::<usize>(),
            ..defaults
        };
        let (code, said) = bind(&this, zs, &keys, &short);
        assert_eq!(code, Z_EINVAL);
        assert_eq!(said, "struct_size is short of the options");
        let reserved = zext_transfer_binding_options_t {
            reserved_tail: [1; 8 - core::mem::size_of::<usize>()],
            reserved_size: [1; 8 - core::mem::size_of::<usize>()],
            ..defaults
        };
        if core::mem::size_of::<usize>() < 8 {
            assert_eq!(bind(&this, zs, &keys, &reserved).0, ZEXT_ERR_UNSUPPORTED);
        }
        assert_eq!(
            bind(&this, z_session_loan(off), &keys, &defaults).0,
            ZEXT_ERR_POLICY_OFF
        );
        assert_eq!(
            zext_transfer_endpoint_drive(zext_transfer_endpoint_loan(&this), core::ptr::null_mut()),
            Z_EINVAL,
            "an endpoint bound to no session is not driven"
        );

        // The CONTROL: the same binding, on the session that admits it.
        let (code, said) = bind(&this, zs, &keys, &defaults);
        assert_eq!(code, Z_OK, "{said}");
        let (code, said) = bind(&this, zs, &keys, &defaults);
        assert_eq!(code, Z_EINVAL);
        assert_eq!(said, "the endpoint is bound to a session already");

        let loan = zext_transfer_endpoint_loan(&this);
        let node = z_id_t { id: [7; 16] };
        assert_eq!(
            zext_transfer_endpoint_receive(loan, 0, [1u8].as_ptr(), 1, &node, 0),
            Z_EINVAL
        );
        assert_eq!(zext_transfer_endpoint_node_gone(loan, &node, 0), Z_EINVAL);
        assert_eq!(zext_transfer_endpoint_poll(loan, 0), Z_EINVAL);
        let mut put = zext_transfer_put_t::default();
        assert_eq!(zext_transfer_endpoint_next_put(loan, &mut put), Z_EINVAL);
        assert_eq!(
            zext_transfer_endpoint_settle(loan, ZEXT_TRANSFER_PUT_SENT, 0),
            Z_EINVAL
        );
        let mut due = 0u64;
        assert_eq!(
            zext_transfer_endpoint_get_next_due(loan, &mut due),
            ZEXT_ERR_NOT_FOUND
        );
        let mut next_ms = 0u64;
        assert_eq!(zext_transfer_endpoint_drive(loan, &mut next_ms), Z_OK);
        assert_eq!(next_ms, u64::MAX, "nothing waits");

        zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut this));
        let mut storage = vec![0u8; PLACE_BYTES];
        let mut again = endpoint(1, &mut storage);
        let (code, said) = bind(&again, zs, &keys, &defaults);
        assert_eq!(code, Z_OK, "the drop gave the subscribers back: {said}");
        zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut again));
        world.end(&[on, off]);
    }
}
