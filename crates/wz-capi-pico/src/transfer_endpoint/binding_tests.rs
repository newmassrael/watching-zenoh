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

use super::binding::{binding_options, BINDING_DEFAULTS};
use super::tests::{message, take_text, PLACE_BYTES, PROTOCOL, TARGET};
use super::{
    zext_loaned_transfer_endpoint_t, zext_owned_transfer_endpoint_t,
    zext_transfer_binding_options_default, zext_transfer_binding_options_t,
    zext_transfer_endpoint_bind, zext_transfer_endpoint_drive, zext_transfer_endpoint_drop,
    zext_transfer_endpoint_event_t, zext_transfer_endpoint_get_next_due,
    zext_transfer_endpoint_give_back, zext_transfer_endpoint_loan, zext_transfer_endpoint_move,
    zext_transfer_endpoint_new_in, zext_transfer_endpoint_next_event,
    zext_transfer_endpoint_next_put, zext_transfer_endpoint_node_gone,
    zext_transfer_endpoint_options_t, zext_transfer_endpoint_poll, zext_transfer_endpoint_receive,
    zext_transfer_endpoint_send, zext_transfer_endpoint_settle, zext_transfer_endpoint_shape_t,
    zext_transfer_put_t, zext_transfer_recipient_t, ZEXT_TRANSFER_END_GONE, ZEXT_TRANSFER_END_SENT,
    ZEXT_TRANSFER_END_STALLED, ZEXT_TRANSFER_EVENT_FAILED, ZEXT_TRANSFER_EVENT_OVER,
    ZEXT_TRANSFER_EVENT_RECEIVED, ZEXT_TRANSFER_EVENT_RECEIVER_ENDED, ZEXT_TRANSFER_FAILURE_GONE,
    ZEXT_TRANSFER_PUT_SENT,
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
    z_bytes_copy_from_buf, z_bytes_copy_from_str, z_loaned_config_t, z_owned_session_t, z_put,
    z_session_loan, zp_config_insert,
};

const CONTROL: &CStr = c"demo/transfer/control";
const PIECES: &CStr = c"demo/transfer/pieces";
const READY: &CStr = c"demo/transfer/ready";
const STREAM: &CStr = c"demo/transfer/stream";

/// The binding's options are defaulted and read no further than the program's `struct_size`, a
/// reserved byte set refused. Turned red by a default that writes the whole struct whatever its
/// size, or a reading that leaves a reserved byte unread.
#[test]
fn the_binding_options_are_the_programs_size() {
    let defaults = zext_transfer_binding_options_t::default();
    crate::sized_options::the_default_writes_no_further_than_its_size(
        BINDING_DEFAULTS,
        &defaults,
        |a, b| a == b,
        // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
        |at| unsafe { zext_transfer_binding_options_default(at) },
    );
    crate::sized_in::the_size_rule_holds::<zext_transfer_binding_options_t>(
        &defaults,
        Z_OK,
        // SAFETY: the rule's buffers hold their `struct_size` bytes.
        |at| unsafe { binding_options(at) }.map_or_else(|code| code, |_| Z_OK),
    );
}

/// What an endpoint of these tests is made of: its protocol, the key of each of its channels, and
/// how long a piece and the longest message it receives are.
struct Kind {
    protocol: &'static str,
    keys: &'static [&'static CStr],
    piece_bytes: u32,
    place_bytes: usize,
}

/// The protocol of the doors' tests: a message offered, answered and ended, its pieces put to
/// its receiver's node.
const ASKED: Kind = Kind {
    protocol: PROTOCOL,
    keys: &[CONTROL, PIECES],
    piece_bytes: 10,
    place_bytes: PLACE_BYTES,
};

/// A protocol of pieces alone, put to the key: what comes of its receiver is what comes of the
/// puts.
const STREAMED: Kind = Kind {
    protocol: concat!(
        r#"{"name":"streamed","transfer":{"layouts":{"part":{"record":[{"name":"id","bytes":1},"#,
        r#"{"name":"bytes","bytes":4},{"name":"from","bytes":4}]}},"#,
        r#""channels":{"parts":{"layout":"part","classes":{"#,
        r#""piece":{"roles":{"id":"id","total":"bytes","offset":"from"}}}}}}}"#,
        "\0"
    ),
    keys: &[STREAM],
    piece_bytes: 1_024,
    place_bytes: 1 << 20,
};

/// [`STREAMED`], its pieces in the order they arrive and the last of them saying so, with no length
/// of the message stated.
const ARRIVED: Kind = Kind {
    protocol: concat!(
        r#"{"name":"arrived","transfer":{"layouts":{"part":{"record":[{"name":"id","bytes":1},"#,
        r#"{"name":"end","bytes":1}]}},"channels":{"parts":{"layout":"part","classes":{"#,
        r#""piece":{"roles":{"id":"id","last":"end"}}}}},"pieces":{"order":"arrival"}}}"#,
        "\0"
    ),
    keys: &[STREAM],
    piece_bytes: 1_024,
    place_bytes: 1 << 20,
};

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
    fn zext_internal_sim_world_driven(world: *const c_void) -> *mut z_owned_session_t;
    fn zext_internal_sim_world_listening_driven(world: *const c_void) -> *mut z_owned_session_t;
    fn zext_internal_sim_world_cap_sends(world: *const c_void, most: usize);
    fn zext_internal_sim_world_advance_ms(world: *const c_void, ms: u64);
    fn zext_internal_sim_world_stop_reading(
        world: *const c_void,
        session: *mut z_owned_session_t,
        takes: usize,
    );
    fn zext_internal_sim_world_read_again(world: *const c_void);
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

    /// Have the links take at most `most` bytes a turn.
    fn cap_sends(&self, most: usize) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_cap_sends(self.0, most) }
    }

    /// Have the program of `session` read nothing of its link from here on.
    fn stop_reading(&self, session: *mut z_owned_session_t) {
        // SAFETY: a live world and a dialling session it handed out.
        unsafe { zext_internal_sim_world_stop_reading(self.0, session, 0) }
    }

    /// Have every program read its links again.
    fn read_again(&self) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_read_again(self.0) }
    }

    fn advance_ms(&self, ms: u64) {
        // SAFETY: a live world.
        unsafe { zext_internal_sim_world_advance_ms(self.0, ms) }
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
    /// Whether the session is a peer whatever the world opens it as.
    peer: bool,
}

/// State in `config` the `limits` of its session, a C string.
#[cfg(feature = "config-limits")]
unsafe fn state_limits(config: *mut z_loaned_config_t, limits: &str) {
    assert_eq!(
        zp_config_insert(
            config,
            crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
            limits.as_ptr().cast(),
        ),
        Z_OK
    );
}

/// See the form of this function with `config-limits`: a build no config states a limit in opens
/// every session at its own, which hold as many subscribers as these tests declare.
#[cfg(not(feature = "config-limits"))]
unsafe fn state_limits(_config: *mut z_loaned_config_t, _limits: &str) {}

unsafe extern "C-unwind" fn state(context: *mut c_void, config: *mut z_loaned_config_t) {
    let statement = &*context.cast_const().cast::<Statement>();
    state_limits(config, &statement.limits);
    assert_eq!(
        zext_config_set_policy(
            config,
            c"targeted-publication".as_ptr(),
            statement.targeted.as_ptr()
        ),
        Z_OK
    );
    // The binding's own subscribers are the session's, and are handed its puts.
    #[cfg(feature = "local-subscriber")]
    assert_eq!(
        zext_config_set_policy(config, c"local-subscriber".as_ptr(), c"on".as_ptr()),
        Z_OK
    );
    if statement.peer {
        assert_eq!(
            zp_config_insert(config, crate::Z_CONFIG_MODE_KEY, c"peer".as_ptr()),
            Z_OK
        );
    }
}

/// A session of `world`, listening or dialling the listener, its `targeted-publication`
/// stated `targeted`, with room for `subscriptions` subscribers.
fn open(
    world: &Sim,
    listening: bool,
    targeted: &'static CStr,
    subscriptions: u8,
) -> *mut z_owned_session_t {
    open_as(world, listening, targeted, subscriptions, false)
}

/// [`open`], the session a peer where `peer`.
fn open_as(
    world: &Sim,
    listening: bool,
    targeted: &'static CStr,
    subscriptions: u8,
    peer: bool,
) -> *mut z_owned_session_t {
    let opens = if listening {
        zext_internal_sim_world_listening
    } else {
        zext_internal_sim_world_dialling
    };
    open_by(world, opens, targeted, subscriptions, peer)
}

/// [`open_as`], the session the one `opens` answers.
fn open_by(
    world: &Sim,
    opens: unsafe extern "C-unwind" fn(*const c_void) -> *mut z_owned_session_t,
    targeted: &'static CStr,
    subscriptions: u8,
    peer: bool,
) -> *mut z_owned_session_t {
    let mut statement = Statement {
        limits: alloc::format!("MAX_SUBSCRIPTIONS={subscriptions}\0"),
        targeted,
        peer,
    };
    // SAFETY: a live world, and a statement that stands until the open it is read in returns.
    unsafe {
        zext_internal_sim_world_configure_next_open(
            world.0,
            state,
            core::ptr::from_mut(&mut statement).cast(),
        );
        opens(world.0)
    }
}

/// An endpoint of the test protocol known by `me`, receiving one message at once.
unsafe fn endpoint(me: u64, storage: &mut [u8]) -> zext_owned_transfer_endpoint_t {
    endpoint_of(&ASKED, me, storage)
}

/// [`endpoint`] of `kind`.
unsafe fn endpoint_of(kind: &Kind, me: u64, storage: &mut [u8]) -> zext_owned_transfer_endpoint_t {
    let shape = zext_transfer_endpoint_shape_t {
        messages: 1,
        receivers: 1,
        places: 1,
        place_bytes: kind.place_bytes,
        ..zext_transfer_endpoint_shape_t::default()
    };
    let options = zext_transfer_endpoint_options_t {
        me,
        piece_bytes: kind.piece_bytes,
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
            kind.protocol.as_ptr().cast(),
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
        Self::of(&ASKED, world, session, me)
    }

    /// [`Self::bound`], its endpoint of `kind`.
    unsafe fn of(kind: &Kind, world: &Sim, session: *mut z_owned_session_t, me: u64) -> Self {
        let mut storage = vec![0u8; kind.place_bytes];
        let this = endpoint_of(kind, me, &mut storage);
        let keys: Vec<*const c_char> = kind.keys.iter().map(|key| key.as_ptr()).collect();
        let options = zext_transfer_binding_options_t {
            time_base: zext_internal_sim_world_time_base(world.0),
            ..zext_transfer_binding_options_t::default()
        };
        let (code, said) = bind(&this, z_session_loan(session), &keys, &options);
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

/// A view of `key`.
unsafe fn view_of(key: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = core::mem::zeroed();
    let key = key.to_bytes();
    assert_eq!(
        z_view_keyexpr_from_substr(&mut view, key.as_ptr().cast(), key.len()),
        Z_OK
    );
    view
}

/// A subscriber of `session` on `key` that counts in `count` what it is handed.
unsafe fn counts(
    session: *const z_loaned_session_t,
    key: &CStr,
    count: &AtomicUsize,
) -> z_owned_subscriber_t {
    calls(session, key, heard, core::ptr::from_ref(count).cast())
}

/// A subscriber of `session` on `key` that hands each sample to `call` with `context`.
unsafe fn calls(
    session: *const z_loaned_session_t,
    key: &CStr,
    call: unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void),
    context: *const c_void,
) -> z_owned_subscriber_t {
    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
    z_closure_sample(&mut closure, Some(call), None, context.cast_mut());
    let view = view_of(key);
    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            session,
            &mut subscriber,
            z_view_keyexpr_loan(&view),
            z_closure_sample_move(&mut closure),
            core::ptr::null(),
        ),
        Z_OK
    );
    subscriber
}

/// A put of the program's own to `key`: its code.
unsafe fn put_plain(session: *const z_loaned_session_t, key: &CStr) -> ZResult {
    put_bytes(session, key, b"x")
}

/// [`put_plain`] of `bytes`.
unsafe fn put_bytes(session: *const z_loaned_session_t, key: &CStr, bytes: &[u8]) -> ZResult {
    let view = view_of(key);
    let mut payload: z_owned_bytes_t = core::mem::zeroed();
    let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
    assert_eq!(copied, Z_OK);
    z_put(
        session,
        z_view_keyexpr_loan(&view),
        crate::bytes::z_bytes_move(&mut payload),
        core::ptr::null(),
    )
}

/// Wait until `from`'s puts reach `to`: a subscriber `to` declares after its binding's is
/// heard, and the link carries declarations in order, so `from` knows the binding's too.
unsafe fn ready(world: &Sim, from: &End, to: &End) {
    let count = AtomicUsize::new(0);
    let mut subscriber = counts(z_session_loan(to.session), READY, &count);
    world.turns_until(c"the link", || {
        put_plain(z_session_loan(from.session), READY);
        count.load(Ordering::SeqCst) > 0
    });
    z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
}

/// A bind is refused each allocation it asks for by the code of a full heap, with no reason told and
/// the endpoint bound to nothing, so the next one with room binds it. Turned red by an allocation
/// that ends the program when it is refused, or by a refused bind that leaves the endpoint bound.
#[test]
fn a_full_heap_is_answered_by_the_bind_of_an_endpoint() {
    let world = Sim::new();
    let session = open(&world, true, c"on", 4);
    let keys: Vec<*const c_char> = ASKED.keys.iter().map(|key| key.as_ptr()).collect();
    // SAFETY: each endpoint goes before its storage and before the session, and the session before
    // the world; the time base is the world's, which outlives them.
    unsafe {
        let options = zext_transfer_binding_options_t {
            time_base: zext_internal_sim_world_time_base(world.0),
            ..zext_transfer_binding_options_t::default()
        };
        let made = crate::test_heap::each_refused(|given| {
            let mut storage = vec![0u8; PLACE_BYTES];
            let mut this = endpoint(1, &mut storage);
            let ((code, said), reached) = {
                let mut refusal: z_owned_string_t = core::mem::zeroed();
                let (code, reached) = crate::test_heap::refused_at(given, || {
                    zext_transfer_endpoint_bind(
                        zext_transfer_endpoint_loan(&this),
                        z_session_loan(session),
                        keys.as_ptr(),
                        keys.len(),
                        &options,
                        &mut refusal,
                    )
                });
                ((code, take_text(&mut refusal)), reached)
            };
            assert!(said.is_empty(), "{said}");
            if code != Z_OK {
                let again = bind(&this, z_session_loan(session), &keys, &options);
                assert_eq!(again, (Z_OK, String::new()), "allocation {given}");
            }
            zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut this));
            (code, reached)
        });
        assert!(made > 0, "CONTROL: a binding is made on the heap");
    }
    world.end(&[session]);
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

/// How many answers to an offer a subscriber heard: those that take it and those that do not.
#[derive(Default)]
struct Heard {
    /// Samples that are no message of the protocol.
    others: AtomicUsize,
    taken: AtomicUsize,
    busy: AtomicUsize,
}

impl Heard {
    fn both(&self) -> [usize; 2] {
        [&self.taken, &self.busy].map(|count| count.load(Ordering::SeqCst))
    }
}

/// Count in the [`Heard`] at `context` a sample that answers an offer of the test protocol.
unsafe extern "C" fn hears_answer(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let heard = &*context.cast_const().cast::<Heard>();
    let payload = super::port::payload(sample).unwrap_or_default();
    // The kind is the first byte, and the word the one before the two of the time.
    match (payload.first(), payload.get(13)) {
        (Some(2), Some(1)) => heard.taken.fetch_add(1, Ordering::SeqCst),
        (Some(2), Some(2)) => heard.busy.fetch_add(1, Ordering::SeqCst),
        _ => heard.others.fetch_add(1, Ordering::SeqCst),
    };
}

/// An offer of the test protocol of the transfer `id` of 50 bytes, from 1 to 2.
fn offer(id: u8) -> [u8; 16] {
    [1, 0, id, 0, 1, 0, 2, 0, TARGET as u8, 0, 0, 0, 50, 0, 0, 0]
}

/// A bound receiver of one place answers every offer it hears between two of its drives, those past
/// the room for answers from the callback that hears them, and the message it is receiving
/// meanwhile comes whole: its offer is taken, and each of the flood told the receiver is busy.
#[test]
fn a_flood_of_offers_breaks_no_message_a_bound_receiver_is_receiving() {
    const OFFERS: usize = 150;
    let world = Sim::new();
    let heard = Heard::default();
    // SAFETY: every endpoint, subscriber and session is let go of before the world ends, and
    // `heard` outlives the subscriber.
    unsafe {
        let sender = End::bound(&world, open(&world, true, c"on", 4), 1);
        // Its program drives it, so its puts wait for no room, and are put again at the drives.
        let driven = zext_internal_sim_world_driven;
        let receiver = End::bound(&world, open_by(&world, driven, c"on", 4, false), 2);
        ready(&world, &sender, &receiver);
        let own = z_session_loan(sender.session);
        let mut subscriber = calls(
            own,
            CONTROL,
            hears_answer,
            core::ptr::from_ref(&heard).cast(),
        );
        world.turns_until(c"the answers' way", || {
            put_bytes(z_session_loan(receiver.session), CONTROL, b"x");
            heard.others.load(Ordering::SeqCst) > 0
        });
        let whole = message(50);
        sender.send(&whole, &receiver);
        sender.drive();
        world.turns_until(c"the offer taken", || {
            receiver.drive();
            heard.both() == [1, 0]
        });
        let mut offered = 0;
        world.turns_until(c"answers past the room", || {
            // Few a turn, so that no put waits for the room the world's next turn makes.
            for n in (offered..OFFERS).take(5) {
                // An id of the protocol has 4 bits, and the message sent has the first.
                assert_eq!(put_bytes(own, CONTROL, &offer(2 + (n % 14) as u8)), Z_OK);
            }
            offered = OFFERS.min(offered + 5);
            if offered > OFFERS / 2 {
                sender.drive();
            }
            heard.both()[1] >= 40 && offered == OFFERS
        });
        // The link keeps the order, so every offer was heard while the message had the place.
        ready(&world, &sender, &receiver);
        let (mut received, mut over) = (Vec::new(), false);
        world.turns_until(c"every answer and the message", || {
            sender.drive();
            receiver.drive();
            for (event, bytes) in receiver.events() {
                if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                    received.push(bytes);
                }
            }
            let mut events = sender.events().into_iter();
            over |= events.any(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_OVER);
            over && heard.both().iter().sum::<usize>() > OFFERS
        });
        assert_eq!(heard.both(), [1, OFFERS]);
        assert_eq!(received, [whole]);
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        sender.end(&world);
        receiver.end(&world);
    }
}

/// A session driven by the application sends messages of pieces alone to a listening one: the two
/// ends bound, the sender's puts heard.
unsafe fn streaming(world: &Sim) -> (End, End) {
    let receiver = End::of(&STREAMED, world, open(world, true, c"on", 4), 2);
    let sender = End::of(&STREAMED, world, zext_internal_sim_world_driven(world.0), 1);
    ready(world, &sender, &receiver);
    (sender, receiver)
}

/// How `end`'s receivers ended since the last read.
fn receiver_ends(end: &End) -> Vec<u8> {
    end.events()
        .into_iter()
        .filter(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
        .map(|(event, _)| event.end)
        .collect()
}

/// A message longer than its link holds, sent on a session the application drives, whose puts wait
/// for no room, is received whole: the piece the link had no room for is put again at the drives
/// that follow. The CONTROL is that one drive did not put it all. Turned red by a put refused for
/// want of room read as one no link reaches, whose receiver is given up at the first full link.
#[test]
fn a_bound_message_past_its_links_room_is_put_over_the_drives_that_follow() {
    let world = Sim::new();
    // SAFETY: every endpoint and session is let go of before the world ends.
    unsafe {
        let (sender, receiver) = streaming(&world);
        let whole = message(STREAMED.place_bytes);
        world.cap_sends(16 * 1_024);
        sender.send_to(&whole, z_id_t { id: [0; 16] });
        sender.drive();
        assert_eq!(receiver_ends(&sender), [], "CONTROL: more than one drive");
        let mut received = Vec::new();
        let mut ends = Vec::new();
        world.turns_until(c"the message moved", || {
            sender.drive();
            receiver.drive();
            ends.extend(receiver_ends(&sender));
            received.extend(
                receiver
                    .events()
                    .into_iter()
                    .filter(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_RECEIVED)
                    .map(|(_, bytes)| bytes),
            );
            !received.is_empty() || ends.iter().any(|end| *end != ZEXT_TRANSFER_END_SENT)
        });
        assert_eq!(ends, [ZEXT_TRANSFER_END_SENT]);
        assert!(received == [whole], "the message, received once and whole");
        sender.end(&world);
        receiver.end(&world);
    }
}

/// What each of two receivers came to: the messages it was handed whole, and the bytes that had
/// come of each it gave up.
#[derive(Debug, Default, PartialEq, Eq)]
struct Came {
    handed: Vec<Vec<u8>>,
    failed: Vec<(u8, u64)>,
}

/// The bytes of a message that outlasts what a link holds and the turns one is unread for.
const LONG: usize = 256 * 1_024;

/// Until when the second of two receivers' programs reads nothing of its link.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unread {
    /// It reads all along.
    Never,
    /// The first turns.
    Turns(u32),
    /// The sender is told how the message came out.
    Told,
}

/// The message `whole`, in `kind`'s pieces put to the key, moves to two receivers over a link each: what each
/// came to, and what the sender was told. The second's program reads nothing of its link as
/// `unread` says. The sender's session states its `targeted-publication` as `targeted`, and is
/// driven by its program, so a put waits for no room.
fn moved_over_two_links(
    kind: &Kind,
    whole: &[u8],
    targeted: &'static CStr,
    unread: Unread,
) -> ([Came; 2], Vec<u8>) {
    /// The most bytes a link takes a turn, so the message outlasts the unread ones.
    const TURN_BYTES: usize = 16 * 1_024;
    /// The times the scene is looked at before it is over as it stands: two a turn of the world.
    const MOST_TURNS: u32 = 1_900;
    // SAFETY: every endpoint and session is let go of before the world ends.
    unsafe {
        let world = Sim::new();
        let mut statement = Statement {
            limits: String::from("MAX_SUBSCRIPTIONS=4\0"),
            targeted,
            peer: false,
        };
        zext_internal_sim_world_configure_next_open(
            world.0,
            state,
            core::ptr::from_mut(&mut statement).cast(),
        );
        let session = zext_internal_sim_world_listening_driven(world.0);
        let sender = End::of(kind, &world, session, 1);
        let ends = [2, 3].map(|me| End::of(kind, &world, open(&world, false, c"on", 4), me));
        for end in &ends {
            ready(&world, &sender, end);
        }
        world.cap_sends(TURN_BYTES);
        if unread != Unread::Never {
            world.stop_reading(ends[1].session);
        }
        sender.send_to(whole, z_id_t { id: [0; 16] });
        let mut turns = 0;
        let mut told = Vec::new();
        let mut came = [Came::default(), Came::default()];
        world.turns_until(c"each receiver's message over", || {
            turns += 1;
            sender.drive();
            told.extend(receiver_ends(&sender));
            let reads = match unread {
                Unread::Never => false,
                Unread::Turns(unread) => turns == unread,
                Unread::Told => !told.is_empty(),
            };
            if reads {
                world.read_again();
            }
            // A node that reads is waited for, and one that does not is given up in time.
            if unread == Unread::Told || !told.is_empty() {
                world.advance_ms(50);
            }
            for (came, end) in came.iter_mut().zip(&ends) {
                end.drive();
                for (event, bytes) in end.events() {
                    match event.kind {
                        ZEXT_TRANSFER_EVENT_FAILED => {
                            came.failed.push((event.failure, event.bytes))
                        }
                        ZEXT_TRANSFER_EVENT_RECEIVED => came.handed.push(bytes),
                        _ => {}
                    }
                }
            }
            let over = |came: &Came| !came.handed.is_empty() || !came.failed.is_empty();
            turns >= MOST_TURNS || (!told.is_empty() && came.iter().all(over))
        });
        sender.end(&world);
        for end in ends {
            end.end(&world);
        }
        (came, told)
    }
}

/// How many bytes each receiver was handed as a message, of `whole` alone.
fn lengths(came: &[Came; 2], whole: &[u8]) -> [Vec<usize>; 2] {
    came.each_ref().map(|came| {
        let whole = |handed: &Vec<u8>| handed == whole;
        assert!(
            came.handed.iter().all(whole),
            "nothing but the whole message is handed on"
        );
        came.handed.iter().map(Vec::len).collect()
    })
}

/// CONTROL of the tests below: with both links read, the message reaches both receivers whole, of
/// either kind.
#[test]
fn a_message_put_to_the_key_reaches_both_receivers() {
    for kind in [&STREAMED, &ARRIVED] {
        for targeted in [c"on", c"off"] {
            let whole = message(LONG);
            let (came, told) = moved_over_two_links(kind, &whole, targeted, Unread::Never);
            let each = [vec![whole.len()], vec![whole.len()]];
            assert_eq!(lengths(&came, &whole), each, "{targeted:?}");
            assert_eq!(told, [ZEXT_TRANSFER_END_SENT]);
        }
    }
}

/// A piece put to the key that one of two links had no room for is put again to the node that
/// missed it: both receivers have the message, whether its pieces say their place or not, and
/// whether a program of the session may name a node or not. Turned red by a put some links took read
/// as one all of them did, or, with the policy off, by the policy asked of that put.
#[test]
fn a_piece_one_of_two_links_had_no_room_for_reaches_both_receivers() {
    for kind in [&STREAMED, &ARRIVED] {
        for targeted in [c"on", c"off"] {
            let whole = message(LONG);
            let (came, told) = moved_over_two_links(kind, &whole, targeted, Unread::Turns(8));
            let each = [vec![whole.len()], vec![whole.len()]];
            assert_eq!(lengths(&came, &whole), each, "{targeted:?}");
            assert_eq!(told, [ZEXT_TRANSFER_END_SENT]);
        }
    }
}

/// A node whose link has no room for a piece for the stall time is given up: it is handed nothing,
/// though it reads again after, the other has the message, and the sender is told, whether a program
/// of the session may name a node or not. Turned red by the pieces that follow put to it, or, with
/// the policy off, by the policy asked of that put.
#[test]
fn a_node_that_reads_nothing_is_handed_nothing_and_is_told_of() {
    for kind in [&STREAMED, &ARRIVED] {
        for targeted in [c"on", c"off"] {
            let whole = message(LONG);
            let (came, told) = moved_over_two_links(kind, &whole, targeted, Unread::Told);
            let first = [vec![whole.len()], vec![]];
            assert_eq!(lengths(&came, &whole), first, "{targeted:?}");
            assert_eq!(told, [ZEXT_TRANSFER_END_STALLED]);
        }
    }
}

/// A receiver on a link that never has room is given up as stalled once `stall_ms` passed with
/// none of its puts taken, and not before. Turned red by a put refused for want of room read as
/// one no link reaches.
#[test]
fn a_bound_receiver_whose_link_never_has_room_ends_stalled() {
    let world = Sim::new();
    // SAFETY: every endpoint and session is let go of before the world ends.
    unsafe {
        let (sender, receiver) = streaming(&world);
        let whole = message(STREAMED.place_bytes);
        world.cap_sends(0);
        sender.send_to(&whole, z_id_t { id: [0; 16] });
        let mut waited_ms = 0;
        let mut ends = Vec::new();
        world.turns_until(c"the receiver given up", || {
            sender.drive();
            ends.extend(receiver_ends(&sender));
            if ends.is_empty() {
                world.advance_ms(100);
                waited_ms += 100;
            }
            !ends.is_empty()
        });
        assert_eq!(ends, [ZEXT_TRANSFER_END_STALLED]);
        assert_eq!(
            waited_ms,
            zext_transfer_endpoint_options_t::default().stall_ms,
            "given up as the option says"
        );
        sender.end(&world);
        receiver.end(&world);
    }
}

/// What a put came to, as its report and its links' say: taken for a link that was there is sent,
/// no room on a link that is up is put later, and no link, or a refusal no wait ends, is
/// unreachable. A refused put's outcome is one for a full link and for none, and a taken one's one
/// for a link and for a subscriber of the session's own alone: its links' reports tell them apart.
#[test]
fn a_put_is_settled_by_what_its_reports_say() {
    use super::port::came_of;
    use crate::publication::{
        ZEXT_SEND_DROPPED, ZEXT_SEND_HELD_BACK, ZEXT_SEND_NO_ROUTE, ZEXT_SEND_PARTIAL,
        ZEXT_SEND_REFUSED, ZEXT_SEND_SENT,
    };
    use wz_app_frame::transfer_endpoint::Outcome;
    for (outcome, linked, no_room, came) in [
        (ZEXT_SEND_SENT, true, false, Outcome::Sent),
        (ZEXT_SEND_SENT, true, true, Outcome::Sent),
        (ZEXT_SEND_SENT, false, false, Outcome::Unreachable),
        (ZEXT_SEND_HELD_BACK, true, false, Outcome::Sent),
        (ZEXT_SEND_PARTIAL, true, true, Outcome::Sent),
        (ZEXT_SEND_DROPPED, false, false, Outcome::Later),
        (ZEXT_SEND_DROPPED, true, true, Outcome::Later),
        (ZEXT_SEND_REFUSED, true, true, Outcome::Later),
        (ZEXT_SEND_REFUSED, true, false, Outcome::Unreachable),
        (ZEXT_SEND_NO_ROUTE, false, false, Outcome::Unreachable),
        (u8::MAX, true, false, Outcome::Unreachable),
    ] {
        assert_eq!(
            came_of(outcome, linked, no_room),
            came,
            "{outcome} {linked} {no_room}"
        );
    }
}

/// A receiver no link reaches is given up as gone at the drive that finds none, with no time
/// passed.
#[test]
fn a_bound_receiver_no_link_is_up_for_ends_gone_at_once() {
    let world = Sim::new();
    // SAFETY: every endpoint and session is let go of before the world ends.
    unsafe {
        let (sender, receiver) = streaming(&world);
        assert_eq!(world.close(receiver.session), Z_OK);
        world.turns_until(c"the link lost", || {
            put_plain(z_session_loan(sender.session), READY) != Z_OK
        });
        let whole = message(50);
        sender.send_to(&whole, z_id_t { id: [0; 16] });
        sender.drive();
        assert_eq!(receiver_ends(&sender), [ZEXT_TRANSFER_END_GONE]);
        sender.end(&world);
        receiver.end(&world);
    }
}

/// Whether `session` accepts a put to the test's own key with no link left to make it for: one put
/// while its link is ending fails as that link's.
unsafe fn has_no_link(session: *const z_loaned_session_t) -> bool {
    use crate::link_report::zext_link_report_t;
    use crate::publication::{zext_put, zext_put_options_t};
    let view = view_of(READY);
    let mut payload: z_owned_bytes_t = core::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
    let mut links: zext_link_report_t = core::mem::zeroed();
    links.struct_size = core::mem::size_of::<zext_link_report_t>();
    let options = zext_put_options_t {
        link_report: &mut links,
        ..zext_put_options_t::default()
    };
    let code = zext_put(
        session,
        z_view_keyexpr_loan(&view),
        crate::bytes::z_bytes_move(&mut payload),
        core::ptr::null(),
        &options,
    );
    code == Z_OK && links.count == 0 && links.past_capacity == 0
}

/// A receiver of a peer whose only link ended is given up as gone at the drive that finds none,
/// with no time passed, whichever end of the link the peer had: the peer's put is accepted with no
/// link, which is no send. Turned red by a put no link took reported as sent
/// (`WriteStatements::sent`), whose receiver ends as sent to.
#[test]
fn a_bound_receiver_of_a_peer_whose_only_link_ended_ends_gone_at_once() {
    for sender_listens in [true, false] {
        let world = Sim::new();
        // SAFETY: every endpoint and session is let go of before the world ends.
        unsafe {
            let first = open_as(&world, true, c"on", 4, true);
            let second = open_as(&world, false, c"on", 4, true);
            let (from, to) = match sender_listens {
                true => (first, second),
                false => (second, first),
            };
            let sender = End::of(&STREAMED, &world, from, 1);
            let receiver = End::of(&STREAMED, &world, to, 2);
            ready(&world, &sender, &receiver);
            assert_eq!(world.close(receiver.session), Z_OK);
            world.turns_until(c"the link lost", || {
                has_no_link(z_session_loan(sender.session))
            });
            let whole = message(50);
            sender.send_to(&whole, z_id_t { id: [0; 16] });
            sender.drive();
            assert_eq!(
                receiver_ends(&sender),
                [ZEXT_TRANSFER_END_GONE],
                "the sender listens: {sender_listens}"
            );
            sender.end(&world);
            receiver.end(&world);
        }
    }
}

/// What a bound endpoint sends is for other nodes: a subscriber the program has on the endpoint's
/// key hears none of it, where its session hands the program's own puts to it before the endpoint
/// is bound and after, and a receiver no link reaches is gone, whichever of the session's own
/// subscribers could have taken the puts. Turned red by an endpoint's put stated for any
/// destination, or judged by the subscribers that took it.
#[cfg(feature = "locality-options-sub")]
#[test]
fn what_a_bound_endpoint_sends_no_subscriber_of_its_own_session_hears() {
    for linked in [true, false] {
        let world = Sim::new();
        let count = AtomicUsize::new(0);
        // SAFETY: every endpoint, subscriber and session is let go of before the world ends.
        unsafe {
            let from = open_as(&world, true, c"on", 4, true);
            let to = open_as(&world, false, c"on", 4, true);
            let own = z_session_loan(from);
            let mut subscriber = counts(own, STREAM, &count);
            assert_eq!(put_plain(own, STREAM), Z_OK);
            assert_eq!(count.load(Ordering::SeqCst), 1, "CONTROL: its own put");
            let sender = End::of(&STREAMED, &world, from, 1);
            let receiver = End::of(&STREAMED, &world, to, 2);
            ready(&world, &sender, &receiver);
            if !linked {
                assert_eq!(world.close(receiver.session), Z_OK);
                world.turns_until(c"the link lost", || has_no_link(own));
            }
            let whole = message(50);
            sender.send_to(&whole, z_id_t { id: [0; 16] });
            sender.drive();
            let end = match linked {
                true => ZEXT_TRANSFER_END_SENT,
                false => ZEXT_TRANSFER_END_GONE,
            };
            assert_eq!(receiver_ends(&sender), [end], "linked: {linked}");
            assert_eq!(count.load(Ordering::SeqCst), 1, "linked: {linked}");
            assert_eq!(put_plain(own, STREAM), Z_OK);
            assert_eq!(count.load(Ordering::SeqCst), 2, "CONTROL: its own put");
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            sender.end(&world);
            receiver.end(&world);
        }
    }
}

/// An endpoint bound to the session a sample was put from takes none of it, whether another
/// endpoint of the session put it or the program did, and takes the same bytes of another node.
/// Turned red by a binding that receives its session's own samples, or none at all.
#[test]
fn a_bound_endpoint_takes_a_node_s_sample_and_none_of_its_own_session_s() {
    // The piece that is a whole message of one byte.
    const WHOLE: [u8; 10] = [9, 0, 0, 0, 1, 0, 0, 0, 0, 7];
    let world = Sim::new();
    let count = AtomicUsize::new(0);
    // SAFETY: every endpoint, subscriber and session is let go of before the world ends.
    unsafe {
        let from = open_as(&world, true, c"on", 4, true);
        let to = open_as(&world, false, c"on", 4, true);
        let own = z_session_loan(from);
        let mut subscriber = counts(own, STREAM, &count);
        let receiver = End::of(&STREAMED, &world, from, 1);
        let mut beside = End::of(&STREAMED, &world, from, 3);
        let other = End::of(&STREAMED, &world, to, 2);
        ready(&world, &other, &receiver);

        // The endpoint reads the message where it lies until it is over.
        let whole = message(50);
        beside.send_to(&whole, z_id_t { id: [0; 16] });
        beside.drive();
        assert_eq!(receiver_ends(&beside), [ZEXT_TRANSFER_END_SENT]);
        assert_eq!(put_bytes(own, STREAM, &WHOLE), Z_OK);
        #[cfg(feature = "local-subscriber")]
        assert_eq!(count.load(Ordering::SeqCst), 1, "CONTROL: its own put");
        assert!(receiver.events().is_empty(), "nothing of its own session");

        assert_eq!(put_bytes(z_session_loan(to), STREAM, &WHOLE), Z_OK);
        let mut received = Vec::new();
        world.turns_until(c"the other node's message", || {
            received.extend(receiver.events());
            !received.is_empty()
        });
        let [(event, bytes)] = &received[..] else {
            panic!("one event, not {}", received.len());
        };
        assert_eq!(event.kind, ZEXT_TRANSFER_EVENT_RECEIVED);
        assert_eq!(bytes[..], [7], "the other node's, whole");

        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut beside.this));
        receiver.end(&world);
        other.end(&world);
    }
}

/// The drive that puts an offer on a link says when the endpoint is next to be driven: once
/// the time its answer is awaited is past, so a program that sleeps for as long wakes to an offer
/// nobody answered. CONTROL: nothing waited before the message was sent.
#[test]
fn a_bound_offer_on_a_link_is_awaited_for_its_answer_time() {
    let world = Sim::new();
    // SAFETY: every endpoint and session is let go of before the world ends.
    unsafe {
        let sender = End::bound(&world, open(&world, true, c"on", 4), 1);
        let receiver = End::bound(&world, open(&world, false, c"on", 4), 2);
        ready(&world, &sender, &receiver);
        let next_ms = || {
            let mut next_ms = 0u64;
            assert_eq!(
                zext_transfer_endpoint_drive(sender.loan(), &mut next_ms),
                Z_OK
            );
            next_ms
        };
        assert_eq!(next_ms(), u64::MAX, "CONTROL: nothing waits");
        let whole = message(50);
        sender.send(&whole, &receiver);
        let answer_ms = zext_transfer_endpoint_options_t::default().answer_ms;
        assert_eq!(next_ms(), u64::from(answer_ms));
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
