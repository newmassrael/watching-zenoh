// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the doors that take a loaned entity answer once it is undeclared or dropped. Its block is
//! null then and the loan is still an address, so zenoh-pico's doors read it and answer a code of
//! their own (`vendor/zenoh-pico/src/api/api.c` @
//! `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&publisher->_zn);`): the closed
//! session for a write or a get, the generic error for a matching listener, the unknown entity for
//! what is asked of an advanced subscriber. A null pointer is another case: zenoh-pico reads
//! through it, and the library answers `Z_ERR_NULL`, except where zenoh-pico tells it itself.
//! Sessions of the simulated world (`crate::sim_world`), driven by the test.

use core::ffi::c_void;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
use crate::matching::{
    z_internal_matching_listener_check, z_moved_closure_matching_status_t,
    z_owned_closure_matching_status_t, z_owned_matching_listener_t,
    z_publisher_declare_background_matching_listener, z_publisher_declare_matching_listener,
};
use crate::result::Z_ERR_SESSION_CLOSED;
use crate::sim_world::{Node, World};
use crate::{
    z_closure_sample, z_closure_sample_move, z_declare_publisher, z_declare_subscriber,
    z_loaned_publisher_t, z_loaned_sample_t, z_owned_closure_sample_t, z_owned_publisher_t,
    z_owned_subscriber_t, z_publisher_delete, z_publisher_drop, z_publisher_loan, z_publisher_move,
    z_publisher_put, z_session_loan, z_subscriber_drop, z_subscriber_move, z_undeclare_publisher,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, ZResult, Z_ERR_GENERIC,
    Z_ERR_NULL, Z_OK,
};

/// The key every entity here is declared on.
fn key() -> z_view_keyexpr_t {
    // SAFETY: a zeroed view is null, and the text is static.
    unsafe {
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
        key
    }
}

/// A payload of the library's own bytes, which a call spends.
fn payload() -> z_moved_bytes_t {
    let mut owned = z_owned_bytes_t::null_value();
    // SAFETY: a null payload of this frame, and static bytes copied into it.
    let code = unsafe { crate::bytes::z_bytes_copy_from_buf(&mut owned, b"v".as_ptr(), 1) };
    assert_eq!(code, Z_OK);
    z_moved_bytes_t { _this: owned }
}

unsafe extern "C" fn count_sample(_sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: a counter of the test's, which outlives the subscriber it is handed to.
    unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn count_drop(context: *mut c_void) {
    // SAFETY: a counter of the test's, which outlives every closure over it.
    unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

fn context_of(count: &AtomicUsize) -> *mut c_void {
    core::ptr::from_ref(count).cast_mut().cast()
}

/// A publisher of the key on `node`'s session.
fn publisher(node: &Node) -> z_owned_publisher_t {
    // SAFETY: every pointer is to a live value of this frame or the node's session; the owned block
    // starts null.
    unsafe {
        let mut owned: z_owned_publisher_t = core::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(node.place()),
                &mut owned,
                z_view_keyexpr_loan(&key()),
                core::ptr::null(),
            ),
            Z_OK
        );
        owned
    }
}

/// A subscriber of the key on `node`'s session, counting what it hears into `heard`, which stands
/// until the subscriber is let go of.
fn subscriber(node: &Node, heard: &AtomicUsize) -> z_owned_subscriber_t {
    // SAFETY: as `publisher`'s.
    unsafe {
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(count_sample), None, context_of(heard)),
            Z_OK
        );
        let mut owned: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(node.place()),
                &mut owned,
                z_view_keyexpr_loan(&key()),
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        owned
    }
}

/// What each write door of a publisher answers for `loaned`, each put handed a payload of its own,
/// which it must spend whatever it answers.
///
/// # Safety
/// `loaned` is null or a publisher's block, live or null.
unsafe fn writes(loaned: *const z_loaned_publisher_t) -> Vec<(&'static str, ZResult)> {
    let mut put = payload();
    // SAFETY: the caller's loan, a payload of this frame, and null options, which are the defaults.
    let answers = unsafe {
        [
            (
                "z_publisher_put",
                z_publisher_put(loaned, &mut put, core::ptr::null()),
            ),
            (
                "z_publisher_delete",
                z_publisher_delete(loaned, core::ptr::null()),
            ),
        ]
    };
    assert!(put._this.handle.is_null(), "the put spends its payload");
    // SAFETY: the caller's loan.
    let zext = unsafe { zext_writes(loaned) };
    answers.into_iter().chain(zext).collect()
}

/// What each `zext` write door of a publisher answers for `loaned`, in a build that has them,
/// each put handed a payload of its own.
///
/// # Safety
/// As `writes`'s.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
unsafe fn zext_writes(loaned: *const z_loaned_publisher_t) -> [(&'static str, ZResult); 2] {
    use crate::publication::{zext_publisher_delete, zext_publisher_put};
    let mut put = payload();
    // SAFETY: as `writes`; null statements state nothing.
    let answers = unsafe {
        [
            (
                "zext_publisher_put",
                zext_publisher_put(loaned, &mut put, core::ptr::null(), core::ptr::null()),
            ),
            (
                "zext_publisher_delete",
                zext_publisher_delete(loaned, core::ptr::null(), core::ptr::null()),
            ),
        ]
    };
    assert!(put._this.handle.is_null(), "the put spends its payload");
    answers
}

/// `zext_publisher_put` of `payload` with nothing stated, in a build that has the door.
///
/// # Safety
/// `loaned` is a live publisher and `payload` null or a payload's place.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
unsafe fn zext_put_of(
    loaned: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
) -> Option<ZResult> {
    // SAFETY: the caller's; null statements state nothing.
    Some(unsafe {
        crate::publication::zext_publisher_put(
            loaned,
            payload,
            core::ptr::null(),
            core::ptr::null(),
        )
    })
}

/// A build without the door sends nothing by it, and lets go of `payload` as the door would.
///
/// # Safety
/// As its form in a build with the door.
#[cfg(not(any(feature = "publication-options", feature = "publish-retry")))]
unsafe fn zext_put_of(
    _loaned: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
) -> Option<ZResult> {
    // SAFETY: the caller's.
    unsafe { crate::bytes::z_bytes_drop(payload) };
    None
}

/// A build without the `zext` write doors has none to ask.
///
/// # Safety
/// None asked of the caller; unsafe as its form in a build with the doors.
#[cfg(not(any(feature = "publication-options", feature = "publish-retry")))]
unsafe fn zext_writes(_loaned: *const z_loaned_publisher_t) -> [(&'static str, ZResult); 0] {
    []
}

/// A way to let go of a publisher, and the words a failed assertion says it with.
type LetGo = (&'static str, unsafe fn(&mut z_owned_publisher_t));

/// That every write door answered `code`.
fn all_answer(answers: &[(&'static str, ZResult)], code: ZResult, when: &str) {
    for (door, answer) in answers {
        assert_eq!(*answer, code, "{door} {when}");
    }
}

/// Every write through an undeclared publisher and through a dropped one is refused as closed,
/// `Z_ERR_SESSION_CLOSED`, its payload spent and nothing sent; one through a null pointer is
/// `Z_ERR_NULL`. The CONTROL is the same doors while the publisher stands, each write heard.
/// Turned red by a write that answers a null block as a null pointer (`publisher_write`).
#[test]
fn a_write_through_a_publisher_let_go_of_is_refused_as_closed() {
    let world = World::new();
    let listening = world.listening();
    let heard = AtomicUsize::new(0);
    let mut hearing = subscriber(&listening, &heard);
    let dialling = world.dialling();
    let let_go: [LetGo; 2] = [
        ("once undeclared", |owned| {
            // SAFETY: a live publisher of the caller's, let go of once here.
            assert_eq!(
                unsafe { z_undeclare_publisher(z_publisher_move(owned)) },
                Z_OK
            );
        }),
        ("once dropped", |owned| {
            // SAFETY: as above.
            unsafe { z_publisher_drop(z_publisher_move(owned)) };
        }),
    ];
    for (when, let_go) in let_go {
        let mut owned = publisher(&dialling);
        world.turns_to_rest();
        let before = heard.load(Ordering::SeqCst);
        // SAFETY: the publisher stands until it is let go of below, and its block until the end.
        unsafe {
            let standing = writes(z_publisher_loan(&owned));
            all_answer(&standing, Z_OK, "CONTROL: while the publisher stands");
            world.turns_to_rest();
            let after = heard.load(Ordering::SeqCst);
            assert_eq!(after - before, standing.len(), "CONTROL: each is heard");

            let_go(&mut owned);
            all_answer(
                &writes(z_publisher_loan(&owned)),
                Z_ERR_SESSION_CLOSED,
                when,
            );
            world.turns_to_rest();
            assert_eq!(
                heard.load(Ordering::SeqCst),
                after,
                "nothing is sent {when}"
            );
        }
    }
    // SAFETY: a null loan, which every door refuses.
    all_answer(
        &unsafe { writes(core::ptr::null()) },
        Z_ERR_NULL,
        "for a null pointer",
    );
    // SAFETY: the subscriber declared above, let go of once, before its counter.
    unsafe { z_subscriber_drop(z_subscriber_move(&mut hearing)) };
    world.end([dialling, listening]);
}

unsafe extern "C" fn count_bytes(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: a live sample, and the test's counters, which outlive the subscriber.
    unsafe {
        let len = crate::bytes::z_bytes_len(crate::z_sample_payload(sample));
        let heard = &*context.cast::<[AtomicUsize; 2]>();
        heard[0].fetch_add(1, Ordering::SeqCst);
        heard[1].fetch_add(len, Ordering::SeqCst);
    }
}

/// Every put door of a publisher and of a session sends a null payload pointer, a null payload and
/// one an earlier put spent as a payload of no bytes, as zenoh-pico's does, with no options and with
/// the defaults alike: the cells `z_publisher_put 2 null`, `z_publisher_put 2 gravestone` and
/// `z_publisher_put 2 moved-from`. The CONTROL is a put of one byte by each. Turned red by
/// `publisher_write` refusing a put that holds no payload.
#[test]
fn a_put_of_no_payload_is_sent_as_one_of_no_bytes() {
    let world = World::new();
    let listening = world.listening();
    let heard = [AtomicUsize::new(0), AtomicUsize::new(0)];
    // SAFETY: every pointer is to a live value of this frame or a node's session; each owned block
    // starts null and is let go of once, the subscriber before its counters.
    unsafe {
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        let context = core::ptr::from_ref(&heard).cast_mut().cast();
        assert_eq!(
            z_closure_sample(&mut closure, Some(count_bytes), None, context),
            Z_OK
        );
        let mut hearing: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(listening.place()),
                &mut hearing,
                z_view_keyexpr_loan(&key()),
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        let dialling = world.dialling();
        let mut owned = publisher(&dialling);
        world.turns_to_rest();
        let loaned = z_publisher_loan(&owned);
        let mut stated: crate::z_publisher_put_options_t = core::mem::zeroed();
        crate::z_publisher_put_options_default(&mut stated);
        let mut session_stated: crate::z_put_options_t = core::mem::zeroed();
        crate::z_put_options_default(&mut session_stated);
        let sent = AtomicUsize::new(0);
        let every_door = |payload: &dyn Fn() -> *mut z_moved_bytes_t| {
            let session = z_session_loan(dialling.place());
            let at = key();
            let at = z_view_keyexpr_loan(&at);
            let answers = [
                Some(z_publisher_put(loaned, payload(), core::ptr::null())),
                Some(z_publisher_put(loaned, payload(), &stated)),
                Some(crate::z_put(session, at, payload(), core::ptr::null())),
                Some(crate::z_put(session, at, payload(), &session_stated)),
                zext_put_of(loaned, payload()),
            ];
            for answer in answers.into_iter().flatten() {
                assert_eq!(answer, Z_OK);
                sent.fetch_add(1, Ordering::SeqCst);
            }
        };
        let told = |at: usize| heard[at].load(Ordering::SeqCst);
        let place = core::cell::RefCell::new(payload());
        every_door(&|| {
            *place.borrow_mut() = payload();
            place.as_ptr()
        });
        world.turns_to_rest();
        let bytes = sent.load(Ordering::SeqCst);
        assert_eq!((told(0), told(1)), (bytes, bytes), "CONTROL: one byte each");

        assert!(place.borrow()._this.handle.is_null(), "the puts spent it");
        every_door(&|| place.as_ptr());
        every_door(&|| core::ptr::null_mut());
        *place.borrow_mut() = z_moved_bytes_t {
            _this: z_owned_bytes_t::null_value(),
        };
        every_door(&|| place.as_ptr());
        world.turns_to_rest();
        assert_eq!(
            (told(0), told(1)),
            (sent.load(Ordering::SeqCst), bytes),
            "each is heard, of no bytes"
        );
        z_publisher_drop(z_publisher_move(&mut owned));
        z_subscriber_drop(z_subscriber_move(&mut hearing));
        world.end([dialling, listening]);
    }
}

/// A publisher let go of once its session was closed is let go of at once, as zenoh-pico's drop
/// clears the publisher where it stands and waits for nothing
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_write_filter_clear(&pub->_filter);`). The
/// drop runs on a thread of its own, waited for within a bound, so one that never returns fails
/// the test. Turned red by an undeclaration after the close that waits for every row its table
/// still holds (`Session::undeclare_row`), which the close leaves a write filter's row in.
#[test]
fn a_publisher_let_go_of_after_its_session_closed_returns() {
    let (done, returned) = std::sync::mpsc::channel();
    // The world and its sessions are made, used and ended on the thread that runs the drop.
    let scenario = std::thread::spawn(move || {
        let world = World::new();
        let listening = world.listening();
        let mut dialling = world.dialling();
        let mut owned = publisher(&dialling);
        world.turns_to_rest();
        assert_eq!(world.close(&mut dialling), Z_OK);
        // SAFETY: the publisher declared above, let go of once, after its session's close.
        unsafe { z_publisher_drop(z_publisher_move(&mut owned)) };
        world.end([dialling, listening]);
        let _ = done.send(());
    });
    if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
        returned.recv_timeout(std::time::Duration::from_secs(10))
    {
        panic!("the drop of a closed session's publisher did not return within 10 s");
    }
    scenario.join().expect("the scenario's own assertions hold");
}

/// A matching closure that counts its drop into `drops`.
fn matching_closure(drops: &AtomicUsize) -> z_moved_closure_matching_status_t {
    z_moved_closure_matching_status_t {
        _this: z_owned_closure_matching_status_t {
            context: context_of(drops),
            call: None,
            drop: Some(count_drop),
        },
    }
}

/// What a declaration of a matching listener by `declare` answers, its closure let go of once and
/// no listener left in the handle it is given.
fn listened(
    declare: impl FnOnce(
        *mut z_owned_matching_listener_t,
        *mut z_moved_closure_matching_status_t,
    ) -> ZResult,
) -> ZResult {
    let drops = AtomicUsize::new(0);
    let mut closure = matching_closure(&drops);
    // SAFETY: an owned listener of zero bits is null.
    let mut listener: z_owned_matching_listener_t = unsafe { core::mem::zeroed() };
    let code = declare(&mut listener, &mut closure);
    assert_eq!(drops.load(Ordering::SeqCst), 1, "the closure is let go of");
    assert!(closure._this.drop.is_none(), "the moved closure is null");
    // SAFETY: the listener of this frame.
    assert!(
        !unsafe { z_internal_matching_listener_check(&listener) },
        "no listener is handed back"
    );
    code
}

/// A matching listener asked of an undeclared publisher is the generic error, zenoh-pico's for a
/// publisher it finds no open session by, in both forms; one asked of a null pointer is
/// `Z_ERR_NULL`. Turned red by a door that answers a null block as a null pointer
/// (`z_publisher_declare_matching_listener`).
#[test]
fn a_matching_listener_of_a_publisher_let_go_of_is_the_generic_error() {
    let world = World::new();
    let listening = world.listening();
    let mut owned = publisher(&listening);
    // SAFETY: the publisher is let go of once; its block, null from there on, outlives the calls.
    unsafe {
        assert_eq!(z_undeclare_publisher(z_publisher_move(&mut owned)), Z_OK);
        for (loaned, code) in [
            (z_publisher_loan(&owned), Z_ERR_GENERIC),
            (core::ptr::null(), Z_ERR_NULL),
        ] {
            assert_eq!(
                listened(|listener, closure| z_publisher_declare_matching_listener(
                    loaned, listener, closure
                )),
                code
            );
            assert_eq!(
                listened(
                    |_, closure| z_publisher_declare_background_matching_listener(loaned, closure)
                ),
                code,
                "in the background"
            );
        }
    }
    world.end([listening]);
}

/// A get through an undeclared querier is refused as closed, `Z_ERR_SESSION_CLOSED`, its closure
/// let go of and its payload spent, and a matching listener of it is the generic error; a null
/// pointer is `Z_ERR_NULL` to both. Turned red by a get or a listener that answers a null block as
/// a null pointer (`crate::querier::source_of`, `z_querier_declare_matching_listener`).
#[cfg(feature = "query")]
#[test]
fn a_get_through_a_querier_let_go_of_is_refused_as_closed() {
    use crate::get::{z_closure_reply, z_closure_reply_move, z_owned_closure_reply_t};
    use crate::querier::{
        z_declare_querier, z_loaned_querier_t, z_owned_querier_t,
        z_querier_declare_background_matching_listener, z_querier_declare_matching_listener,
        z_querier_get, z_querier_get_options_default, z_querier_get_options_t, z_querier_loan,
        z_querier_move, z_undeclare_querier,
    };

    let asked = |loaned: *const z_loaned_querier_t| {
        let drops = AtomicUsize::new(0);
        let mut asked_with = payload();
        // SAFETY: a null querier or one's block, and live values of this frame.
        let code = unsafe {
            let mut reply: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut reply, None, Some(count_drop), context_of(&drops)),
                Z_OK
            );
            let mut options = core::mem::MaybeUninit::<z_querier_get_options_t>::uninit();
            z_querier_get_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            options.payload = &mut asked_with;
            z_querier_get(
                loaned,
                c"".as_ptr(),
                z_closure_reply_move(&mut reply),
                &mut options,
            )
        };
        assert_eq!(drops.load(Ordering::SeqCst), 1, "the get is over");
        assert!(
            asked_with._this.handle.is_null(),
            "the get spends its payload"
        );
        code
    };

    let world = World::new();
    let listening = world.listening();
    // SAFETY: every pointer is to a live value of this frame or the node's session; the querier is
    // let go of once, and its block, null from there on, outlives the calls.
    unsafe {
        let mut owned: z_owned_querier_t = core::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                z_session_loan(listening.place()),
                &mut owned,
                z_view_keyexpr_loan(&key()),
                core::ptr::null_mut(),
            ),
            Z_OK
        );
        assert_eq!(z_undeclare_querier(z_querier_move(&mut owned)), Z_OK);
        for (loaned, refused, unheard) in [
            (z_querier_loan(&owned), Z_ERR_SESSION_CLOSED, Z_ERR_GENERIC),
            (core::ptr::null(), Z_ERR_NULL, Z_ERR_NULL),
        ] {
            assert_eq!(asked(loaned), refused);
            assert_eq!(
                listened(|listener, closure| z_querier_declare_matching_listener(
                    loaned, listener, closure
                )),
                unheard
            );
            assert_eq!(
                listened(|_, closure| z_querier_declare_background_matching_listener(
                    loaned, closure
                )),
                unheard,
                "in the background"
            );
        }
    }
    world.end([listening]);
}

/// The advanced doors' twins of the tests above.
#[cfg(feature = "advanced")]
mod advanced {
    use super::*;
    use crate::advanced::{
        ze_advanced_publisher_declare_background_matching_listener,
        ze_advanced_publisher_declare_matching_listener, ze_advanced_publisher_delete,
        ze_advanced_publisher_loan, ze_advanced_publisher_move, ze_advanced_publisher_put,
        ze_advanced_subscriber_declare_background_sample_miss_listener,
        ze_advanced_subscriber_declare_sample_miss_listener,
        ze_advanced_subscriber_detect_publishers,
        ze_advanced_subscriber_detect_publishers_background, ze_advanced_subscriber_loan,
        ze_advanced_subscriber_move, ze_closure_miss, ze_closure_miss_move,
        ze_declare_advanced_publisher, ze_declare_advanced_subscriber,
        ze_loaned_advanced_subscriber_t, ze_owned_advanced_publisher_t,
        ze_owned_advanced_subscriber_t, ze_owned_closure_miss_t, ze_owned_sample_miss_listener_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };
    use crate::result::Z_ERR_ENTITY_UNKNOWN;

    /// An advanced publisher let go of answers what a plain one does: a put, its payload spent, and
    /// a delete are refused as closed, as zenoh-pico's finds no open session to number them by
    /// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&publisher->_zn);`), and a
    /// matching listener is the generic error. Turned red by a door of the three that answers a
    /// null block as a null pointer.
    #[test]
    fn an_advanced_publisher_let_go_of_answers_as_a_plain_one() {
        let world = World::new();
        let listening = world.listening();
        // SAFETY: every pointer is to a live value of this frame or the node's session; the
        // publisher is let go of once, and its block, null from there on, outlives the calls.
        unsafe {
            let mut owned: ze_owned_advanced_publisher_t = core::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_publisher(
                    z_session_loan(listening.place()),
                    &mut owned,
                    z_view_keyexpr_loan(&key()),
                    core::ptr::null(),
                ),
                Z_OK
            );
            assert_eq!(
                ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut owned)),
                Z_OK
            );
            for (loaned, refused, unheard) in [
                (
                    ze_advanced_publisher_loan(&owned),
                    Z_ERR_SESSION_CLOSED,
                    Z_ERR_GENERIC,
                ),
                (core::ptr::null(), Z_ERR_NULL, Z_ERR_NULL),
            ] {
                let mut put = payload();
                assert_eq!(
                    ze_advanced_publisher_put(loaned, &mut put, core::ptr::null_mut()),
                    refused
                );
                assert!(put._this.handle.is_null(), "the put spends its payload");
                assert_eq!(
                    ze_advanced_publisher_delete(loaned, core::ptr::null()),
                    refused
                );
                assert_eq!(
                    listened(
                        |listener, closure| ze_advanced_publisher_declare_matching_listener(
                            loaned, listener, closure
                        )
                    ),
                    unheard
                );
                assert_eq!(
                    listened(|_, closure| {
                        ze_advanced_publisher_declare_background_matching_listener(loaned, closure)
                    }),
                    unheard,
                    "in the background"
                );
            }
        }
        world.end([listening]);
    }

    /// What is asked of an advanced subscriber let go of, and of a null pointer, is the unknown
    /// entity, zenoh-pico's for both (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    /// `if (subscriber == NULL || _Z_RC_IS_NULL(&subscriber->_state)) {`): a miss listener and the
    /// detection of publishers, with a handle and in the background, each closure let go of. Turned
    /// red by a door of the four that answers another code for either.
    #[test]
    fn what_is_asked_of_an_advanced_subscriber_let_go_of_is_of_an_unknown_entity() {
        let world = World::new();
        let listening = world.listening();
        // SAFETY: as above.
        unsafe {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                Z_OK
            );
            let mut owned: ze_owned_advanced_subscriber_t = core::mem::zeroed();
            assert_eq!(
                ze_declare_advanced_subscriber(
                    z_session_loan(listening.place()),
                    &mut owned,
                    z_view_keyexpr_loan(&key()),
                    z_closure_sample_move(&mut closure),
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            assert_eq!(
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut owned)),
                Z_OK
            );
            let asked = |loaned: *const ze_loaned_advanced_subscriber_t| {
                let drops = AtomicUsize::new(0);
                let miss = || {
                    let mut closure: ze_owned_closure_miss_t = core::mem::zeroed();
                    let context = context_of(&drops);
                    assert_eq!(
                        ze_closure_miss(&mut closure, None, Some(count_drop), context),
                        Z_OK
                    );
                    closure
                };
                let sample = || {
                    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                    let context = context_of(&drops);
                    assert_eq!(
                        z_closure_sample(&mut closure, None, Some(count_drop), context),
                        Z_OK
                    );
                    closure
                };
                let mut listener: ze_owned_sample_miss_listener_t = core::mem::zeroed();
                let mut detecting: z_owned_subscriber_t = core::mem::zeroed();
                let answers = [
                    ze_advanced_subscriber_declare_sample_miss_listener(
                        loaned,
                        &mut listener,
                        ze_closure_miss_move(&mut miss()),
                    ),
                    ze_advanced_subscriber_declare_background_sample_miss_listener(
                        loaned,
                        ze_closure_miss_move(&mut miss()),
                    ),
                    ze_advanced_subscriber_detect_publishers(
                        loaned,
                        &mut detecting,
                        z_closure_sample_move(&mut sample()),
                        core::ptr::null_mut(),
                    ),
                    ze_advanced_subscriber_detect_publishers_background(
                        loaned,
                        z_closure_sample_move(&mut sample()),
                        core::ptr::null_mut(),
                    ),
                ];
                assert_eq!(drops.load(Ordering::SeqCst), 4, "each closure is let go of");
                answers
            };
            let unknown = [Z_ERR_ENTITY_UNKNOWN; 4];
            assert_eq!(asked(ze_advanced_subscriber_loan(&owned)), unknown);
            assert_eq!(asked(core::ptr::null()), unknown, "a null pointer");
        }
        world.end([listening]);
    }
}
