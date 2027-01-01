// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Bound endpoints of this library over sessions of the simulated world behind it
//! (`crate::sim_world`), each over a transport the program supplies and stepped by the world's
//! turns. The binding is the body both C ABIs compile; these are its zenoh-c ABI's doors, on the
//! host's clock.

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::port::{outcome_of, watch_closed, PutLinks};
use super::tests::{take_text, PLACE_BYTES, PROTOCOL, TARGET};
use super::*;
use crate::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_moved_subscriber_t,
    z_owned_bytes_t, z_owned_closure_sample_t, z_owned_subscriber_t, z_view_keyexpr_t,
};
use crate::bytes::z_bytes_copy_from_buf;
use crate::keyexpr::{z_view_keyexpr_from_substr, z_view_keyexpr_loan};
use crate::result::{
    WZ_CAPI_C_E_FULL, WZ_CAPI_C_E_NOT_FOUND, WZ_CAPI_C_E_POLICY_OFF, Z_EINVAL, Z_ENULL, Z_EPARSE,
    Z_OK,
};
use crate::session::z_session_loan;
use crate::sim_world::{Node, World};
use crate::sub::{z_closure_sample, z_declare_subscriber, z_undeclare_subscriber};
use crate::zid::z_info_zid;
use wz_app_frame::transfer_endpoint::Outcome;
use wz_capi_port::FanoutError;
use wz_host_test_support::heap_count::refused_at;

const CONTROL: &CStr = c"demo/transfer/control";
const PIECES: &CStr = c"demo/transfer/pieces";
const READY: &CStr = c"demo/transfer/ready";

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

/// A peer of `world` on its first locator, listening or dialling it, its `targeted-publication`
/// stated `targeted`.
fn peer(world: &Arc<World>, listening: bool, targeted: &str) -> Node {
    session(world, "peer", listening, targeted)
}

/// [`peer`] in `mode`.
fn session(world: &Arc<World>, mode: &str, listening: bool, targeted: &str) -> Node {
    let key = if listening {
        "listen/endpoints"
    } else {
        "connect/endpoints"
    };
    world.opened(
        &[
            ("mode", format!("\"{mode}\"")),
            (key, format!("[\"{}\"]", World::locator(0))),
            (
                "zext/policies/targeted-publication",
                format!("\"{targeted}\""),
            ),
        ],
        &format!("the {mode} that listens: {listening}, targeted-publication {targeted}"),
    )
}

/// An endpoint of the test protocol known by `me`, receiving one message at once.
unsafe fn endpoint(me: u64, storage: &mut [u8]) -> wz_capi_c_owned_transfer_endpoint_t {
    endpoint_of(&ASKED, me, storage)
}

/// [`endpoint`] of `kind`.
unsafe fn endpoint_of(
    kind: &Kind,
    me: u64,
    storage: &mut [u8],
) -> wz_capi_c_owned_transfer_endpoint_t {
    let shape = wz_capi_c_transfer_endpoint_shape_t {
        messages: 1,
        receivers: 1,
        places: 1,
        place_bytes: kind.place_bytes,
        ..wz_capi_c_transfer_endpoint_shape_t::default()
    };
    let options = wz_capi_c_transfer_endpoint_options_t {
        me,
        piece_bytes: kind.piece_bytes,
        continues: 1,
        ..wz_capi_c_transfer_endpoint_options_t::default()
    };
    let mut this: wz_capi_c_owned_transfer_endpoint_t = core::mem::zeroed();
    assert_eq!(
        wz_capi_c_transfer_endpoint_new_in(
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
    this: &wz_capi_c_owned_transfer_endpoint_t,
    session: *const crate::abi::z_loaned_session_t,
    keys: &[*const c_char],
    options: &wz_capi_c_transfer_binding_options_t,
) -> (ZResult, String) {
    let mut refusal = crate::string::null_string();
    let code = wz_capi_c_transfer_endpoint_bind(
        wz_capi_c_transfer_endpoint_loan(this),
        session,
        keys.as_ptr(),
        keys.len(),
        options,
        &mut refusal,
    );
    (code, take_text(&mut refusal))
}

/// The default binding options, as the door fills them.
fn defaults() -> wz_capi_c_transfer_binding_options_t {
    let mut options = wz_capi_c_transfer_binding_options_t::default();
    // SAFETY: a local of this build's size.
    unsafe { wz_capi_c_transfer_binding_options_default(&mut options) };
    options
}

/// A node of the world with an endpoint bound to its session, on the host's clock where its test
/// names none.
struct End {
    node: Node,
    this: wz_capi_c_owned_transfer_endpoint_t,
    _storage: Vec<u8>,
}

impl End {
    unsafe fn bound(node: Node, me: u64) -> Self {
        Self::of(&ASKED, node, me, &defaults())
    }

    /// [`Self::bound`], its endpoint of `kind` and bound with `options`.
    unsafe fn of(
        kind: &Kind,
        node: Node,
        me: u64,
        options: &wz_capi_c_transfer_binding_options_t,
    ) -> Self {
        let mut storage = vec![0u8; kind.place_bytes];
        let this = endpoint_of(kind, me, &mut storage);
        let keys: Vec<*const c_char> = kind.keys.iter().map(|key| key.as_ptr()).collect();
        let (code, said) = bind(&this, z_session_loan(&*node), &keys, options);
        assert_eq!(code, Z_OK, "{said}");
        Self {
            node,
            this,
            _storage: storage,
        }
    }

    fn loan(&self) -> *const wz_capi_c_loaned_transfer_endpoint_t {
        // SAFETY: a cast of a live endpoint of this frame's.
        unsafe { wz_capi_c_transfer_endpoint_loan(&self.this) }
    }

    fn drive(&self) {
        // SAFETY: a live bound endpoint.
        assert_eq!(
            unsafe { wz_capi_c_transfer_endpoint_drive(self.loan(), core::ptr::null_mut()) },
            Z_OK
        );
    }

    /// Every event since the last read, each message received given back.
    fn events(&self) -> Vec<(wz_capi_c_transfer_endpoint_event_t, Vec<u8>)> {
        let mut events = Vec::new();
        loop {
            let mut event = wz_capi_c_transfer_endpoint_event_t::default();
            // SAFETY: a live endpoint and a local event of this build's size.
            let code = unsafe { wz_capi_c_transfer_endpoint_next_event(self.loan(), &mut event) };
            if code != Z_OK {
                assert_eq!(code, WZ_CAPI_C_E_NOT_FOUND);
                return events;
            }
            let mut whole = Vec::new();
            if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                // SAFETY: the message lies in the storage until it is given back, below.
                whole = unsafe { bytes_arg(event.whole, event.whole_len) }.to_vec();
                // SAFETY: as above.
                assert_eq!(
                    unsafe { wz_capi_c_transfer_endpoint_give_back(self.loan(), event.place, 0) },
                    Z_OK
                );
            }
            events.push((event, whole));
        }
    }

    fn zid(&self) -> z_id_t {
        // SAFETY: a live session of the world's.
        unsafe { z_info_zid(z_session_loan(&*self.node)) }
    }

    /// Send `whole` to the endpoint of `to`, known as 2.
    fn send(&self, whole: &[u8], to: &End) {
        self.send_to(whole, to.zid());
    }

    /// Send `whole` to the endpoint known as 2, at `node`.
    fn send_to(&self, whole: &[u8], node: z_id_t) {
        let recipients = [wz_capi_c_transfer_recipient_t { number: 2, node }];
        // SAFETY: a live endpoint, the message left as it is until the test ends, and a local
        // list.
        let code = unsafe {
            wz_capi_c_transfer_endpoint_send(
                self.loan(),
                whole.as_ptr(),
                whole.len(),
                TARGET,
                recipients.as_ptr(),
                recipients.len(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_OK);
    }

    /// Drop the endpoint, which undoes its binding; the session, for the world to end.
    fn unbind(mut self) -> Node {
        // SAFETY: the endpoint of this frame's, dropped once.
        unsafe {
            wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut self.this))
        };
        self.node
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

/// A subscriber of `node` on `key` that counts in `count` what it is handed.
unsafe fn counts(node: &Node, key: &CStr, count: &AtomicUsize) -> z_owned_subscriber_t {
    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
    z_closure_sample(
        &mut closure,
        Some(heard),
        None,
        core::ptr::from_ref(count).cast_mut().cast(),
    );
    let view = view_of(key);
    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(&**node),
            &mut subscriber,
            z_view_keyexpr_loan(&view),
            core::ptr::from_mut(&mut closure).cast::<z_moved_closure_sample_t>(),
            core::ptr::null_mut(),
        ),
        Z_OK
    );
    subscriber
}

/// A put of the program's own to `key` through `node`.
unsafe fn put_plain(node: &Node, key: &CStr) {
    let view = view_of(key);
    let mut payload: z_owned_bytes_t = core::mem::zeroed();
    assert_eq!(z_bytes_copy_from_buf(&mut payload, b"x".as_ptr(), 1), Z_OK);
    crate::put::z_put(
        z_session_loan(&**node),
        z_view_keyexpr_loan(&view),
        core::ptr::from_mut(&mut payload).cast::<z_moved_bytes_t>(),
        core::ptr::null_mut(),
    );
}

/// Wait until `from`'s puts reach `to` and `from` knows what `to` declared, its binding's
/// subscribers among it. A put is heard before that too: it goes on a link whose peer's declarations
/// were not read yet, and a node routes by what it read alone, so the world is brought to rest after.
unsafe fn ready(world: &World, from: &End, to: &End) {
    let count = AtomicUsize::new(0);
    let mut subscriber = counts(&to.node, READY, &count);
    world.turns_until("the link", || {
        put_plain(&from.node, READY);
        count.load(Ordering::SeqCst) > 0
    });
    world.turns_to_rest();
    z_undeclare_subscriber(core::ptr::from_mut(&mut subscriber).cast::<z_moved_subscriber_t>());
}

/// A message the test sends: 50 bytes, each its own index.
fn message() -> Vec<u8> {
    (0..50u8).collect()
}

/// `door`, handed a refusal's slot, refuses by `code` and tells why; with each allocation it asks
/// for refused alone it tells no reason, and answers that code or that there is no memory.
fn each_refused_of_a_refusal(code: ZResult, door: impl Fn(*mut z_owned_string_t) -> ZResult) {
    for given in 0.. {
        let mut refusal = crate::string::null_string();
        let (answer, reached) = refused_at(given, || door(&mut refusal));
        // SAFETY: a local slot, null or holding a string the door made.
        let said = unsafe { take_text(&mut refusal) };
        if !reached {
            assert_eq!(answer, code);
            assert!(!said.is_empty() && given > 0);
            return;
        }
        assert!(
            answer == code || answer == WZ_CAPI_C_E_FULL,
            "{given}: {answer}"
        );
        assert!(said.is_empty(), "{given}: {said}");
    }
}

/// A full heap leaves an endpoint's refusal untold, whether it is a sentence of the library's or
/// one made of what the program wrote: its code is answered, or that there is no memory. Turned
/// red by a copy of the reason that ends the program.
#[test]
fn a_refusal_a_full_heap_cannot_tell_is_answered_by_its_code() {
    let mut storage = vec![0u8; PLACE_BYTES];
    let shape = wz_capi_c_transfer_endpoint_shape_t {
        messages: 1,
        receivers: 1,
        ..wz_capi_c_transfer_endpoint_shape_t::default()
    };
    let options = wz_capi_c_transfer_endpoint_options_t {
        me: 1,
        piece_bytes: 10,
        ..wz_capi_c_transfer_endpoint_options_t::default()
    };
    each_refused_of_a_refusal(Z_EPARSE, |refusal| {
        let mut made = wz_capi_c_owned_transfer_endpoint_t {
            handle: core::ptr::null_mut(),
        };
        // SAFETY: locals that outlive the call, which makes no endpoint.
        unsafe {
            wz_capi_c_transfer_endpoint_new_in(
                &mut made,
                core::ptr::null_mut(),
                0,
                &shape,
                c"{channels: 1}".as_ptr(),
                &options,
                refusal,
            )
        }
    });
    let world = World::new();
    let node = peer(&world, true, "on");
    // SAFETY: the endpoint is dropped before its session, and the session before the world ends.
    unsafe {
        let mut this = endpoint(1, &mut storage);
        let short = wz_capi_c_transfer_binding_options_t {
            struct_size: 1,
            ..defaults()
        };
        let keys = [CONTROL.as_ptr(), PIECES.as_ptr()];
        each_refused_of_a_refusal(Z_EINVAL, |refusal| {
            wz_capi_c_transfer_endpoint_bind(
                wz_capi_c_transfer_endpoint_loan(&this),
                z_session_loan(&*node),
                keys.as_ptr(),
                keys.len(),
                &short,
                refusal,
            )
        });
        wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut this));
    }
}

/// A watch of the transports that close, which a bound endpoint keeps, is refused by a full heap as
/// the binding is, and is made once there is room. Turned red by a watcher whose making ends the
/// program.
#[test]
fn a_full_heap_is_answered_by_the_watch_of_a_binding() {
    let world = World::new();
    let node = peer(&world, true, "on");
    // SAFETY: a live session of the world's.
    let session = unsafe { &*z_session_loan(&*node) };
    for given in 0.. {
        // SAFETY: as above.
        let (watch, reached) = refused_at(given, || unsafe { watch_closed(session, |_| {}) });
        match watch.err() {
            None if !reached => return assert!(given > 0, "a watch made of no memory"),
            None => {}
            Some(code) => assert_eq!((code, reached), (WZ_CAPI_C_E_FULL, true), "{given}"),
        }
    }
}

/// Two endpoints bound to the sessions of a link move a message of five pieces, the offer and
/// the word on the end put to the control key and every piece to the receiving node alone,
/// with no sample handed to either by the test: the receiver gets the message whole and the
/// sender hears it is over. Turned red by a sample that does not name the node at the far end of
/// its link (the receiver answers no one), a put that names no node or is sent to every one, or
/// a put the session took settled as another outcome.
#[test]
fn bound_endpoints_move_a_message_over_their_sessions() {
    a_bound_message_moves(End::zid, ["peer"; 2]);
}

/// The same with a receiver whose node the sender does not say: the answer comes from the node at
/// the far end of the link, where the pieces are put. Turned red by a sample that does not name
/// that node, or a zero node put to.
#[test]
fn a_bound_sender_learns_its_receiver_s_node() {
    a_bound_message_moves(|_| z_id_t { id: [0; 16] }, ["peer"; 2]);
}

/// The same between a listening peer and the client that made it a node, whose router hands the
/// peer's session each message of the client: the peer sends, then the client. Turned red by a
/// sample the router hands on with no word of its link, to which a bound endpoint is deaf.
#[cfg(feature = "router-node")]
#[test]
fn bound_endpoints_move_a_message_between_a_node_and_its_client() {
    for modes in [["peer", "client"], ["client", "peer"]] {
        a_bound_message_moves(End::zid, modes);
    }
}

/// A message moves between two bound endpoints, its receiver said to be at `node` of it, between
/// sessions of the modes `from` and `to`: one that is no client listens, the sender where neither
/// is one, and the other dials it.
fn a_bound_message_moves(node: fn(&End) -> z_id_t, [from, to]: [&str; 2]) {
    let world = World::new();
    // SAFETY: every endpoint is dropped before its session, and every session before the world
    // ends.
    unsafe {
        let sender = |world| End::bound(session(world, from, from != "client", "on"), 1);
        let receiver = |world| End::bound(session(world, to, from == "client", "on"), 2);
        // The one that listens is opened first.
        let (sender, receiver) = if from == "client" {
            let receiver = receiver(&world);
            (sender(&world), receiver)
        } else {
            (sender(&world), receiver(&world))
        };
        ready(&world, &sender, &receiver);
        let whole = message();
        sender.send_to(&whole, node(&receiver));
        let received = RefCell::new(Vec::new());
        let over = Cell::new(false);
        world.turns_until("the message moved", || {
            sender.drive();
            receiver.drive();
            for (event, bytes) in receiver.events() {
                if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                    received.borrow_mut().push(bytes);
                }
            }
            if sender
                .events()
                .iter()
                .any(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_OVER)
            {
                over.set(true);
            }
            !received.borrow().is_empty() && over.get()
        });
        assert_eq!(
            received.into_inner(),
            [whole],
            "the message, received once and whole"
        );
        world.end([sender.unbind(), receiver.unbind()]);
    }
}

/// The drive that puts an offer on a link says when the endpoint is next to be driven: within the
/// time its answer is awaited, so a program that sleeps for as long wakes to an offer nobody
/// answered. CONTROL: nothing waited before the message was sent.
#[test]
fn a_bound_offer_on_a_link_is_awaited_for_its_answer_time() {
    let world = World::new();
    // SAFETY: as in the test above.
    unsafe {
        let sender = End::bound(peer(&world, true, "on"), 1);
        let receiver = End::bound(peer(&world, false, "on"), 2);
        ready(&world, &sender, &receiver);
        let next_ms = || {
            let mut next_ms = 0u64;
            let code = wz_capi_c_transfer_endpoint_drive(sender.loan(), &mut next_ms);
            assert_eq!(code, Z_OK);
            next_ms
        };
        assert_eq!(next_ms(), u64::MAX, "CONTROL: nothing waits");
        let whole = message();
        sender.send(&whole, &receiver);
        let answer_ms = wz_capi_c_transfer_endpoint_options_t::default().answer_ms;
        let awaited = next_ms();
        assert!(
            (1..=u64::from(answer_ms)).contains(&awaited),
            "awaited {awaited} ms of {answer_ms}"
        );
        world.end([sender.unbind(), receiver.unbind()]);
    }
}

/// A transport closed ends the transfer with its node at once: a sender whose receiver's
/// session closes after the offer is told the receiver is gone, and a receiver holding an
/// offer whose sender's session closes fails the transfer as gone. Turned red by a binding
/// that listens to no transport, or takes an opened one for a closed one.
#[test]
fn a_closed_transport_ends_the_transfer_at_either_end() {
    // The receiver goes.
    let world = World::new();
    // SAFETY: as in the test above.
    unsafe {
        let sender = End::bound(peer(&world, true, "on"), 1);
        let mut receiver = End::bound(peer(&world, false, "on"), 2);
        ready(&world, &sender, &receiver);
        let whole = message();
        sender.send(&whole, &receiver);
        sender.drive();
        assert_eq!(world.close(&mut receiver.node), Z_OK);
        let ends = RefCell::new(Vec::new());
        world.turns_until("the receiver gone", || {
            ends.borrow_mut().extend(
                sender
                    .events()
                    .into_iter()
                    .filter(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
                    .map(|(event, _)| event.end),
            );
            !ends.borrow().is_empty()
        });
        assert_eq!(ends.into_inner(), [ZEXT_TRANSFER_END_GONE]);
        world.end([sender.unbind(), receiver.unbind()]);
    }

    // The sender goes.
    let world = World::new();
    // SAFETY: as above.
    unsafe {
        let mut sender = End::bound(peer(&world, true, "on"), 1);
        let receiver = End::bound(peer(&world, false, "on"), 2);
        ready(&world, &sender, &receiver);
        let whole = message();
        sender.send(&whole, &receiver);
        sender.drive();
        world.turns_until("the offer received", || {
            let mut due = 0u64;
            wz_capi_c_transfer_endpoint_get_next_due(receiver.loan(), &mut due) == Z_OK
        });
        assert_eq!(world.close(&mut sender.node), Z_OK);
        let failures = RefCell::new(Vec::new());
        world.turns_until("the sender gone", || {
            failures.borrow_mut().extend(
                receiver
                    .events()
                    .into_iter()
                    .filter(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_FAILED)
                    .map(|(event, _)| event.failure),
            );
            !failures.borrow().is_empty()
        });
        assert_eq!(failures.into_inner(), [ZEXT_TRANSFER_FAILURE_GONE]);
        world.end([sender.unbind(), receiver.unbind()]);
    }
}

/// A binding is refused what it cannot carry, nothing declared: a null endpoint or session, a
/// count of keys that is not the protocol's channels, a key with a wildcard, a reserved byte,
/// a protocol that puts to one node on a session whose `targeted-publication` is off, and an
/// endpoint bound already. An unbound endpoint is not driven, and a bound one is not handed
/// samples, puts or the time, while what is left to the program still answers; dropped, it is
/// unbound, and another endpoint binds on the session. The CONTROL is the same binding on the
/// session that admits it, taken.
#[test]
fn a_binding_is_refused_what_it_cannot_carry() {
    let world = World::new();
    // SAFETY: every endpoint is dropped before its session, and every session before the world
    // ends.
    unsafe {
        let on = peer(&world, true, "on");
        let off = peer(&world, false, "off");
        let zs = z_session_loan(&*on);
        let keys = [CONTROL.as_ptr(), PIECES.as_ptr()];
        let defaults = defaults();
        let mut storage = vec![0u8; PLACE_BYTES];
        let mut this = endpoint(1, &mut storage);

        let gravestone: wz_capi_c_owned_transfer_endpoint_t = core::mem::zeroed();
        assert_eq!(bind(&gravestone, zs, &keys, &defaults).0, Z_ENULL);
        assert_eq!(bind(&this, core::ptr::null(), &keys, &defaults).0, Z_ENULL);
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
        assert_eq!(
            bind(&this, z_session_loan(&*off), &keys, &defaults).0,
            WZ_CAPI_C_E_POLICY_OFF
        );
        assert_eq!(
            wz_capi_c_transfer_endpoint_drive(
                wz_capi_c_transfer_endpoint_loan(&this),
                core::ptr::null_mut()
            ),
            Z_EINVAL,
            "an endpoint bound to no session is not driven"
        );

        // The CONTROL: the same binding, on the session that admits it.
        let (code, said) = bind(&this, zs, &keys, &defaults);
        assert_eq!(code, Z_OK, "{said}");
        let (code, said) = bind(&this, zs, &keys, &defaults);
        assert_eq!(code, Z_EINVAL);
        assert_eq!(said, "the endpoint is bound to a session already");

        let loan = wz_capi_c_transfer_endpoint_loan(&this);
        let node = z_id_t { id: [7; 16] };
        assert_eq!(
            wz_capi_c_transfer_endpoint_receive(loan, 0, [1u8].as_ptr(), 1, &node, 0),
            Z_EINVAL
        );
        assert_eq!(
            wz_capi_c_transfer_endpoint_node_gone(loan, &node, 0),
            Z_EINVAL
        );
        assert_eq!(wz_capi_c_transfer_endpoint_poll(loan, 0), Z_EINVAL);
        let mut put = wz_capi_c_transfer_put_t::default();
        assert_eq!(
            wz_capi_c_transfer_endpoint_next_put(loan, &mut put),
            Z_EINVAL
        );
        assert_eq!(
            wz_capi_c_transfer_endpoint_settle(loan, ZEXT_TRANSFER_PUT_SENT, 0),
            Z_EINVAL
        );
        let mut due = 0u64;
        assert_eq!(
            wz_capi_c_transfer_endpoint_get_next_due(loan, &mut due),
            WZ_CAPI_C_E_NOT_FOUND
        );
        let mut next_ms = 0u64;
        assert_eq!(wz_capi_c_transfer_endpoint_drive(loan, &mut next_ms), Z_OK);
        assert_eq!(next_ms, u64::MAX, "nothing waits");

        wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut this));
        let mut storage = vec![0u8; PLACE_BYTES];
        let mut again = endpoint(1, &mut storage);
        let (code, said) = bind(&again, zs, &keys, &defaults);
        assert_eq!(code, Z_OK, "{said}");
        wz_capi_c_transfer_endpoint_drop(wz_capi_c_transfer_endpoint_move(&mut again));
        world.end([on, off]);
    }
}

/// Whether no link of `node` is left.
unsafe fn has_no_peer(node: &Node) -> bool {
    let held = crate::session::session_handle(z_session_loan(&**node));
    let mut peers = 0;
    wz_capi_port::each_peer(held.expect("a live session").engine_ref(), |_| peers += 1);
    peers == 0
}

/// What a bound endpoint sends is for other nodes: a subscriber the program has on the endpoint's
/// key hears none of it, where its session hands the program's own puts to it before the endpoint
/// is bound and after. Turned red by an endpoint's put stated for any destination.
#[cfg(feature = "local-subscriber")]
#[test]
fn what_a_bound_endpoint_sends_no_subscriber_of_its_own_session_hears() {
    for linked in [true, false] {
        let world = World::new();
        let count = AtomicUsize::new(0);
        // SAFETY: as in the tests above.
        unsafe {
            let from = peer(&world, true, "on");
            let to = peer(&world, false, "on");
            let mut subscriber = counts(&from, CONTROL, &count);
            put_plain(&from, CONTROL);
            assert_eq!(count.load(Ordering::SeqCst), 1, "CONTROL: its own put");
            let sender = End::bound(from, 1);
            let mut receiver = End::bound(to, 2);
            ready(&world, &sender, &receiver);
            if !linked {
                assert_eq!(world.close(&mut receiver.node), Z_OK);
                world.turns_until("the link lost", || has_no_peer(&sender.node));
            }
            let whole = message();
            sender.send_to(&whole, z_id_t { id: [0; 16] });
            sender.drive();
            assert_eq!(count.load(Ordering::SeqCst), 1, "linked: {linked}");
            put_plain(&sender.node, CONTROL);
            assert_eq!(count.load(Ordering::SeqCst), 2, "CONTROL: its own put");
            z_undeclare_subscriber(
                core::ptr::from_mut(&mut subscriber).cast::<z_moved_subscriber_t>(),
            );
            world.end([sender.unbind(), receiver.unbind()]);
        }
    }
}

/// A receiver of a peer whose only link ended is given up as gone at the drive that finds none,
/// whichever end of the link the peer had: the session takes the put with no link to put it on,
/// which is no send. Turned red by every put the session took read as sent (`outcome_of`), whose
/// receiver is still awaited.
#[test]
fn a_bound_receiver_of_a_peer_whose_only_link_ended_ends_gone_at_once() {
    for sender_listens in [true, false] {
        let world = World::new();
        // SAFETY: as in the tests above.
        unsafe {
            let first = peer(&world, true, "on");
            let second = peer(&world, false, "on");
            let (from, to) = match sender_listens {
                true => (first, second),
                false => (second, first),
            };
            let sender = End::bound(from, 1);
            let mut receiver = End::bound(to, 2);
            ready(&world, &sender, &receiver);
            assert_eq!(world.close(&mut receiver.node), Z_OK);
            world.turns_until("the link lost", || has_no_peer(&sender.node));
            assert!(sender.events().is_empty(), "nothing sent yet");
            let whole = message();
            sender.send_to(&whole, z_id_t { id: [0; 16] });
            sender.drive();
            let ends: Vec<_> = sender
                .events()
                .into_iter()
                .filter(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
                .map(|(event, _)| event.end)
                .collect();
            assert_eq!(
                ends,
                [ZEXT_TRANSFER_END_GONE],
                "the sender listens: {sender_listens}"
            );
            world.end([sender.unbind(), receiver.unbind()]);
        }
    }
}

/// A message put to the key over a link to each of two receivers, on the world's time.
#[cfg(feature = "time-base")]
mod two_links {
    use super::*;

    /// A protocol of pieces alone, put to the key, that say their place.
    const STREAMED: Kind = Kind {
        protocol: concat!(
            r#"{"name":"streamed","transfer":{"layouts":{"part":{"record":["#,
            r#"{"name":"id","bytes":1},{"name":"bytes","bytes":4},{"name":"from","bytes":4}]}},"#,
            r#""channels":{"parts":{"layout":"part","classes":{"#,
            r#""piece":{"roles":{"id":"id","total":"bytes","offset":"from"}}}}}}}"#,
            "\0"
        ),
        keys: &[PIECES],
        piece_bytes: 1_024,
        place_bytes: 1 << 20,
    };

    /// [`STREAMED`], its pieces in the order they arrive and the last of them saying so, with no
    /// length of the message stated.
    const ARRIVED: Kind = Kind {
        protocol: concat!(
            r#"{"name":"arrived","transfer":{"layouts":{"part":{"record":["#,
            r#"{"name":"id","bytes":1},{"name":"end","bytes":1}]}},"#,
            r#""channels":{"parts":{"layout":"part","classes":{"#,
            r#""piece":{"roles":{"id":"id","last":"end"}}}}},"pieces":{"order":"arrival"}}}"#,
            "\0"
        ),
        ..STREAMED
    };

    /// The bytes of a message that outlasts what a link holds and the looks one is unread for.
    const LONG: usize = 256 * 1_024;

    /// The looks at the scene, a turn of the world between two, before it is over as it stands.
    const LOOKS: u32 = 1_000;

    /// Until when the second of the two receivers' programs reads nothing of its link.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Unread {
        /// It reads all along.
        Never,
        /// The first looks.
        Looks(u32),
        /// The sender is told how the message came out.
        Told,
    }

    /// The bytes of each message each of two receivers was handed, all of them `LONG` as sent, and
    /// what the sender was told: a message of `kind` put to the key, over a link to each. The
    /// sender's session states its `targeted-publication` as `targeted`.
    fn moved(kind: &Kind, targeted: &str, unread: Unread) -> ([Vec<usize>; 2], Vec<u8>) {
        let whole: Vec<u8> = (0..LONG).map(|at| (at % 251) as u8).collect();
        let world = World::new();
        let options = wz_capi_c_transfer_binding_options_t {
            time_base: world.time_base(),
            ..defaults()
        };
        let mut told = Vec::new();
        let mut handed = [Vec::new(), Vec::new()];
        let mut over = [false; 2];
        // SAFETY: every endpoint is dropped before its session, and every session before the
        // world ends.
        unsafe {
            let sender = End::of(kind, peer(&world, true, targeted), 1, &options);
            let ends = [2, 3].map(|me| End::of(kind, peer(&world, false, "on"), me, &options));
            for end in &ends {
                ready(&world, &sender, end);
            }
            if unread != Unread::Never {
                world.stop_reading(&ends[1].node);
            }
            sender.send_to(&whole, z_id_t { id: [0; 16] });
            for look in 1..=LOOKS {
                sender.drive();
                for (event, _) in sender.events() {
                    if event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED {
                        told.push(event.end);
                    }
                }
                let reads = match unread {
                    Unread::Never => false,
                    Unread::Looks(unread) => look == unread,
                    Unread::Told => !told.is_empty(),
                };
                if reads {
                    world.read_again();
                }
                // A node that reads is waited for, and one that does not is given up in time.
                if unread == Unread::Told || !told.is_empty() {
                    world.advance_ms(50);
                }
                for (at, end) in ends.iter().enumerate() {
                    end.drive();
                    for (event, bytes) in end.events() {
                        match event.kind {
                            ZEXT_TRANSFER_EVENT_FAILED => over[at] = true,
                            ZEXT_TRANSFER_EVENT_RECEIVED => {
                                assert!(bytes == whole, "a message with a hole is handed on");
                                handed[at].push(bytes.len());
                                over[at] = true;
                            }
                            _ => {}
                        }
                    }
                }
                if !told.is_empty() && over == [true; 2] {
                    break;
                }
                // The endpoint's next drive is due between two looks, which the world, moving its
                // time to what its sessions wait for, knows nothing of: the time is the scene's.
                world.turns(1);
            }
            let [first, second] = ends;
            world.end([sender.unbind(), first.unbind(), second.unbind()]);
        }
        (handed, told)
    }

    /// What `unread` comes to is `handed` and `told`, of either kind and with either word on
    /// whether a program of the sender's may name a node.
    fn comes_to(unread: Unread, handed: [&[usize]; 2], told: u8) {
        for (kind, named) in [(&STREAMED, "streamed"), (&ARRIVED, "arrived")] {
            for targeted in ["on", "off"] {
                let (each, said) = moved(kind, targeted, unread);
                let scene = format!("{named}, targeted-publication {targeted}, told {said:?}");
                assert_eq!(each, handed, "{scene}");
                assert_eq!(said, [told], "{scene}");
            }
        }
    }

    /// CONTROL of the tests below: with both links read, both receivers have the message.
    #[test]
    fn a_message_put_to_the_key_reaches_both_receivers() {
        comes_to(Unread::Never, [&[LONG], &[LONG]], ZEXT_TRANSFER_END_SENT);
    }

    /// A piece put to the key that one of two links had no room for is put again to the node that
    /// missed it. Turned red by a put some links took read as one all of them did, or, with the
    /// policy off, by a put the endpoint chose the node of (`alone`) asking it.
    #[test]
    fn a_piece_one_of_two_links_had_no_room_for_reaches_both_receivers() {
        comes_to(Unread::Looks(8), [&[LONG], &[LONG]], ZEXT_TRANSFER_END_SENT);
    }

    /// A node whose link has no room for a piece for the stall time is given up: it is handed
    /// nothing, though it reads again after, the other has the message, and the sender is told.
    /// Turned red by the pieces that follow put to it, or as the test above is.
    #[test]
    fn a_node_that_reads_nothing_is_handed_nothing_and_is_told_of() {
        comes_to(Unread::Told, [&[LONG], &[]], ZEXT_TRANSFER_END_STALLED);
    }
}

/// What came of a put, as the session's fan-out answered it and its links' report says: a put the
/// session took is sent where a link was there for it, one that found no room on a link that is
/// up is put later, and any other refusal is unreachable, as a put taken with no link there is,
/// subscribers of the session's own handed it or not: a binding hears none of its own session's. Turned red by a congestion drop read as sent
/// (the zenoh-c door answers both `Z_OK`), so a piece lost to congestion is never put again, by a
/// link found gone counted as there, or by one past those told apart left out.
#[test]
fn a_put_is_settled_by_what_the_fan_out_answered() {
    use wz_session_core::link_report::{LinkOutcome, LinkReport};
    let links = |noted: &[LinkOutcome]| {
        let links = PutLinks::empty().expect("room for a put's links");
        for link in noted {
            // Noted and settled, as the engine notes a put's links.
            let entry = links.note(None, None, LinkOutcome::Dropped);
            links.settle(entry.expect("an entry to settle"), *link);
        }
        links
    };
    let of = |noted: &[LinkOutcome], own| outcome_of(Ok(own), links(noted).linked());
    use LinkOutcome::{NoRoute, Sent};
    assert_eq!(of(&[], 0), Outcome::Unreachable);
    assert_eq!(of(&[], 2), Outcome::Unreachable, "its own took it alone");
    assert_eq!(of(&[Sent], 0), Outcome::Sent);
    assert_eq!(of(&[NoRoute], 0), Outcome::Unreachable);
    assert_eq!(of(&[NoRoute, Sent], 0), Outcome::Sent);
    let mut past = [NoRoute; 65];
    assert_eq!(of(&past[..64], 0), Outcome::Unreachable);
    past[64] = Sent;
    assert_eq!(of(&past, 0), Outcome::Sent, "one past those told apart");
    let outcome_of = |sent| outcome_of(sent, links(&[Sent]).linked());
    for full in [
        FanoutError::HeldConduit,
        FanoutError::RetrySpent,
        FanoutError::Expired,
        FanoutError::NoRoom,
        FanoutError::ComesBack,
        FanoutError::NotBegun,
    ] {
        assert_eq!(outcome_of(Err(full)), Outcome::Later);
    }
    for refused in [
        FanoutError::ExceedsCapacity,
        FanoutError::RetriedChain,
        FanoutError::NoPush,
        FanoutError::SessionClosed,
        FanoutError::LinkLost,
    ] {
        assert_eq!(outcome_of(Err(refused)), Outcome::Unreachable);
    }
    for in_part in [FanoutError::TookInPart, FanoutError::LostInPart] {
        assert_eq!(
            outcome_of(Err(in_part)),
            Outcome::Sent,
            "{in_part:?}: put again, the receivers that took it would be sent it twice"
        );
    }
}

/// What a wake of this test counts: its calls, and the runs of its drop.
#[derive(Default)]
struct Woken {
    calls: AtomicUsize,
    drops: AtomicUsize,
}

unsafe extern "C" fn on_wake(context: *mut c_void) {
    let woken = &*context.cast_const().cast::<Woken>();
    woken.calls.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_wake_drop(context: *mut c_void) {
    let woken = &*context.cast_const().cast::<Woken>();
    woken.drops.fetch_add(1, Ordering::SeqCst);
}

/// This ABI's binding options carry the wake to the body: a message moves with each side driven
/// only after its wake and its own send, and each wake's drop runs once as its endpoint goes.
/// Turned red by a door that drops the wake, or one that never makes it.
#[test]
fn a_bound_message_moves_with_each_side_driven_only_when_woken() {
    let world = World::new();
    let (sent, received_by) = (Woken::default(), Woken::default());
    let woken_by = |woken: &Woken| wz_capi_c_transfer_binding_options_t {
        wake: Some(on_wake),
        wake_drop: Some(on_wake_drop),
        wake_context: core::ptr::from_ref(woken).cast_mut().cast(),
        ..defaults()
    };
    // SAFETY: every endpoint and session is let go of before the world ends, and what the wakes
    // count in outlives them.
    unsafe {
        let sender = End::of(&ASKED, peer(&world, true, "on"), 1, &woken_by(&sent));
        let receiver = End::of(
            &ASKED,
            peer(&world, false, "on"),
            2,
            &woken_by(&received_by),
        );
        ready(&world, &sender, &receiver);
        let whole = message();
        sender.send(&whole, &receiver);
        sender.drive();
        let seen = [Cell::new(0), Cell::new(0)];
        let (received, over) = (RefCell::new(Vec::new()), Cell::new(false));
        world.turns_until("the message moved by the wakes", || {
            let calls = received_by.calls.load(Ordering::SeqCst);
            if calls != seen[1].get() {
                seen[1].set(calls);
                receiver.drive();
                for (event, bytes) in receiver.events() {
                    if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED {
                        received.borrow_mut().push(bytes);
                    }
                }
            }
            let calls = sent.calls.load(Ordering::SeqCst);
            if calls != seen[0].get() {
                seen[0].set(calls);
                sender.drive();
                let mut events = sender.events().into_iter();
                if events.any(|(event, _)| event.kind == ZEXT_TRANSFER_EVENT_OVER) {
                    over.set(true);
                }
            }
            over.get() && !received.borrow().is_empty()
        });
        assert_eq!(received.into_inner(), [whole]);
        world.end([sender.unbind(), receiver.unbind()]);
    }
    let drops = |woken: &Woken| woken.drops.load(Ordering::SeqCst);
    assert_eq!((drops(&sent), drops(&received_by)), (1, 1));
}
