// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the advanced doors answer a call the session refused, beside what the plain doors they are
//! made of answer the same call: zenoh-pico's advanced put, delete and declarations return the
//! plain ones' codes as they are (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
//! `return _z_publisher_put_impl(z_publisher_loan(&pub->_publisher), payload, &opt.put_options, pub->_cache);`),
//! so a program tells a link that is not up from a closed session and from a message that cannot
//! be sent. Sessions of the simulated world (`crate::sim_world`), driven by the test.

use core::ffi::c_void;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
use crate::advanced::{
    ze_advanced_publisher_delete, ze_advanced_publisher_drop, ze_advanced_publisher_loan,
    ze_advanced_publisher_move, ze_advanced_publisher_options_default,
    ze_advanced_publisher_options_t, ze_advanced_publisher_put,
    ze_advanced_subscriber_declare_sample_miss_listener, ze_advanced_subscriber_drop,
    ze_advanced_subscriber_loan, ze_advanced_subscriber_move, ze_closure_miss,
    ze_closure_miss_move, ze_declare_advanced_publisher, ze_declare_advanced_subscriber,
    ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t, ze_owned_closure_miss_t,
    ze_owned_sample_miss_listener_t, ze_sample_miss_listener_drop, ze_sample_miss_listener_move,
};
use crate::result::{Z_ERR_CANCELLED, Z_ERR_SESSION_CLOSED, Z_ERR_TRANSPORT_TX_FAILED};
use crate::session::{engine_held, session_handle};
use crate::sim_world::{Node, World};
use crate::{
    z_closure_sample, z_closure_sample_move, z_declare_publisher, z_declare_subscriber,
    z_loaned_sample_t, z_owned_closure_sample_t, z_owned_publisher_t, z_owned_subscriber_t,
    z_publisher_delete, z_publisher_drop, z_publisher_loan, z_publisher_move, z_publisher_put,
    z_session_loan, z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, ZResult, Z_OK,
};

/// A plain publisher and an advanced one of `demo/a` on one session.
struct Both {
    plain: z_owned_publisher_t,
    advanced: ze_owned_advanced_publisher_t,
}

/// What the plain door and the advanced one answered, in that order.
type Answers = (ZResult, ZResult);

/// Declare a plain publisher and an advanced one of `demo/a` on `node`'s session, the advanced
/// one detected by its token, and what each declaration answered.
fn declare(node: &Node) -> (Both, Answers) {
    // SAFETY: every pointer is to a live value of this frame or the node's session; each owned
    // block starts null, which a refused declaration leaves it.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        let session = z_session_loan(node.place());
        let mut both = Both {
            plain: core::mem::zeroed(),
            advanced: core::mem::zeroed(),
        };
        let plain = z_declare_publisher(
            session,
            &mut both.plain,
            z_view_keyexpr_loan(&key),
            core::ptr::null(),
        );
        let mut options = core::mem::MaybeUninit::<ze_advanced_publisher_options_t>::zeroed();
        ze_advanced_publisher_options_default(options.as_mut_ptr());
        let mut options = options.assume_init();
        options.publisher_detection = true;
        let advanced = ze_declare_advanced_publisher(
            session,
            &mut both.advanced,
            z_view_keyexpr_loan(&key),
            &options,
        );
        (both, (plain, advanced))
    }
}

impl Both {
    /// A put of `payload` by each, its bytes described where they lie, and what each answered.
    fn put(&self, payload: &[u8]) -> Answers {
        let described = || {
            let mut owned = z_owned_bytes_t::null_value();
            // SAFETY: a null payload of this frame, and bytes that stand until the puts return,
            // which keep none of them: neither publisher keeps a cache.
            let code = unsafe {
                crate::platform::z_bytes_from_static_buf(
                    &mut owned,
                    payload.as_ptr(),
                    payload.len(),
                )
            };
            assert_eq!(code, Z_OK);
            z_moved_bytes_t { _this: owned }
        };
        // SAFETY: live publishers of the caller's, and payloads of this frame moved once each;
        // null options are the defaults.
        unsafe {
            (
                z_publisher_put(
                    z_publisher_loan(&self.plain),
                    &mut described(),
                    core::ptr::null(),
                ),
                ze_advanced_publisher_put(
                    ze_advanced_publisher_loan(&self.advanced),
                    &mut described(),
                    core::ptr::null_mut(),
                ),
            )
        }
    }

    /// A delete by each, and what each answered.
    fn delete(&self) -> Answers {
        // SAFETY: live publishers of the caller's; null options are the defaults.
        unsafe {
            (
                z_publisher_delete(z_publisher_loan(&self.plain), core::ptr::null()),
                ze_advanced_publisher_delete(
                    ze_advanced_publisher_loan(&self.advanced),
                    core::ptr::null(),
                ),
            )
        }
    }

    fn let_go(mut self) {
        // SAFETY: each is owned here, live or null, and let go of once.
        unsafe {
            z_publisher_drop(z_publisher_move(&mut self.plain));
            ze_advanced_publisher_drop(ze_advanced_publisher_move(&mut self.advanced));
        }
    }
}

unsafe extern "C" fn count_sample(_sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the counter `subscribe` hands, which outlives its subscriber.
    unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A subscriber of `demo/a` on `node`'s session, counting what it hears into `heard`, which
/// stands until the subscriber is let go of.
fn subscribe(node: &Node, heard: &AtomicUsize) -> z_owned_subscriber_t {
    // SAFETY: every pointer is to a live value of this frame or the node's session; each owned
    // block starts null.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        let context = core::ptr::from_ref(heard).cast_mut().cast::<c_void>();
        assert_eq!(
            z_closure_sample(&mut closure, Some(count_sample), None, context),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(node.place()),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        subscriber
    }
}

/// How many links of `node`'s session are up.
fn faces_up(node: &Node) -> usize {
    // SAFETY: a session of the world's, whose handle stands while the test holds the node.
    unsafe { session_handle(z_session_loan(node.place())) }
        .map_or(0, |handle| engine_held(handle).faces_up())
}

/// The CONTROL of a refusal: once the world rests, a put of each publisher is taken and heard, so
/// each one's write filter lets a put through. `heard` counts those two alone.
fn both_heard(world: &World, both: &Both, heard: &AtomicUsize) {
    world.turns_to_rest();
    assert_eq!(both.put(b"v"), (Z_OK, Z_OK));
    world.turns_to_rest();
    assert_eq!(heard.load(Ordering::SeqCst), 2, "CONTROL: a put of each");
}

/// An advanced put and an advanced delete answer what the plain publisher's answer: refused for
/// want of a transport (`Z_ERR_TRANSPORT_TX_FAILED`) while the dial of a session the
/// application drives is under way, taken once the link is up (the CONTROL), and refused as closed
/// (`Z_ERR_SESSION_CLOSED`) once the session is. An advanced declaration on the closed session
/// answers what the plain one answers too. Turned red by an advanced write or declaration that
/// answers one code for every refusal (`advanced_block::send_on_advanced`, `Block::begin`).
#[test]
fn an_advanced_call_answers_what_the_plain_one_answers_around_its_link() {
    let world = World::new();
    let listening = world.listening();
    let heard = AtomicUsize::new(0);
    let mut subscriber = subscribe(&listening, &heard);
    let mut driven = world.driven();
    let (both, declared) = declare(&driven);
    assert_eq!(declared, (Z_OK, Z_OK), "a declaration waits for the link");

    let unlinked = (Z_ERR_TRANSPORT_TX_FAILED, Z_ERR_TRANSPORT_TX_FAILED);
    assert_eq!(both.put(b"v"), unlinked, "a put before the link is up");
    assert_eq!(both.delete(), unlinked, "a delete before the link is up");

    world.turns_until("the driven session's link to come up", || {
        faces_up(&driven) == 1
    });
    both_heard(&world, &both, &heard);
    assert_eq!(both.delete(), (Z_OK, Z_OK));

    assert_eq!(world.close(&mut driven), Z_OK);
    let closed = (Z_ERR_SESSION_CLOSED, Z_ERR_SESSION_CLOSED);
    assert_eq!(both.put(b"v"), closed, "a put once the session is closed");
    assert_eq!(both.delete(), closed, "a delete once the session is closed");
    let (late, refused) = declare(&driven);
    assert_eq!(refused, closed, "a declaration once the session is closed");
    late.let_go();
    both.let_go();
    // SAFETY: the subscriber declared above, let go of once, before its counter.
    unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
    world.end([driven, listening]);
}

/// A put of a payload no message can carry, past the 32-bit length the protocol writes, is the
/// failed send of the plain publisher and of the advanced one, and nothing of it is heard:
/// zenoh-pico's write tells any failure of its send, its encoding's too, so
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &msg, reliability, cong_ctrl, NULL) != _Z_RES_OK) {`). The CONTROL is the
/// put of one byte, heard of both, that shows the write filter lets the put through. Turned red by
/// an advanced put that answers a payload past its capacity as another cause than the plain one's
/// (`pubsub::publish_code`), or as sent.
// The payload's pages come zeroed from the system and none is written, where the test build's own
// allocator would write each; its length is refused before a byte of it is read. A 32-bit address
// space has no such slice.
#[cfg(target_pointer_width = "64")]
#[test]
fn an_advanced_put_past_what_a_message_carries_answers_the_failed_send() {
    use std::alloc::{GlobalAlloc, Layout, System};

    let world = World::new();
    let listening = world.listening();
    let heard = AtomicUsize::new(0);
    let mut subscriber = subscribe(&listening, &heard);
    let driven = world.driven();
    let (both, declared) = declare(&driven);
    assert_eq!(declared, (Z_OK, Z_OK));
    world.turns_until("the driven session's link to come up", || {
        faces_up(&driven) == 1
    });
    both_heard(&world, &both, &heard);
    let layout = Layout::array::<u8>(u32::MAX as usize + 1).expect("a layout of 4 GiB");
    // SAFETY: the layout is not of size zero.
    let pages = unsafe { System.alloc_zeroed(layout) };
    assert!(!pages.is_null(), "4 GiB of address space");
    // SAFETY: the block just taken, zeroed, read through this borrow alone until it is given back.
    let payload = unsafe { core::slice::from_raw_parts(pages, layout.size()) };
    let unsent = (Z_ERR_TRANSPORT_TX_FAILED, Z_ERR_TRANSPORT_TX_FAILED);
    assert_eq!(both.put(payload), unsent);
    // SAFETY: the block taken above under this layout, which nothing reads any more.
    unsafe { System.dealloc(pages, layout) };
    world.turns_to_rest();
    assert_eq!(heard.load(Ordering::SeqCst), 2, "nothing of it was sent");

    both.let_go();
    // SAFETY: the subscriber declared above, let go of once, before its counter.
    unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
    world.end([driven, listening]);
}

unsafe extern "C" fn count_drop(context: *mut c_void) {
    // SAFETY: the counter the test hands the closure, which outlives it.
    unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A miss listener asked of an advanced subscriber whose session closed is refused as cancelled,
/// its closure let go of, as zenoh-pico refuses one of a subscriber whose close began
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @ `return Z_ERR_CANCELLED;`). The CONTROL is
/// one declared while the session is open. Turned red by `declare_miss_row` naming another cause.
#[test]
fn a_miss_listener_of_a_closed_sessions_subscriber_is_refused_as_cancelled() {
    let world = World::new();
    let mut listening = world.listening();
    let drops = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame or the node's session; each owned
    // block starts null and is let go of once.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
            Z_OK
        );
        let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_subscriber(
                z_session_loan(listening.place()),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                core::ptr::null_mut(),
            ),
            Z_OK
        );
        let listen = |listener: &mut ze_owned_sample_miss_listener_t| {
            let mut closure: ze_owned_closure_miss_t = core::mem::zeroed();
            let context = core::ptr::from_ref(&drops).cast_mut().cast::<c_void>();
            assert_eq!(
                ze_closure_miss(&mut closure, None, Some(count_drop), context),
                Z_OK
            );
            ze_advanced_subscriber_declare_sample_miss_listener(
                ze_advanced_subscriber_loan(&subscriber),
                listener,
                ze_closure_miss_move(&mut closure),
            )
        };
        let mut open: ze_owned_sample_miss_listener_t = core::mem::zeroed();
        assert_eq!(listen(&mut open), Z_OK, "CONTROL: the session is open");
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert_eq!(world.close(&mut listening), Z_OK);
        let before = drops.load(Ordering::SeqCst);
        let mut late: ze_owned_sample_miss_listener_t = core::mem::zeroed();
        assert_eq!(listen(&mut late), Z_ERR_CANCELLED);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            before + 1,
            "the refused listener's closure was let go of"
        );
        ze_sample_miss_listener_drop(ze_sample_miss_listener_move(&mut open));
        ze_advanced_subscriber_drop(ze_advanced_subscriber_move(&mut subscriber));
    }
    world.end([listening]);
}
